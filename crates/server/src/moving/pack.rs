//! One file that holds everything: calls, settings, keys and, if wanted, the recordings.

use super::parts::{Parts, prune};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use sm_core::{ConfigStore, Db, now_ms};
use sm_storage::Store;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const APP: &str = "scanner-map";
const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
pub(super) const DATABASE: &str = "scanner-map.db";
pub(super) const CONFIG: &str = "config.toml";
/// Next to the database and the settings. Street data isn't here: it's fetched again by itself.
pub(super) const SMALL: [&str; 4] = ["clips.key", "push.key", "discord.json", "storage-places.json"];
const AUDIO: &str = "audio/";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub app: String,
    pub format: u32,
    pub version: String,
    pub at: i64,
    /// Name shown at the top of the page.
    pub name: String,
    pub computer: String,
    pub folder: String,
    pub calls: i64,
    /// How many recordings are in it.
    pub audio: i64,
    pub parts: Parts,
}

pub(super) fn computer() -> String {
    ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|k| std::env::var(k).ok()).or_else(|| std::fs::read_to_string("/etc/hostname").ok()).unwrap_or_default().trim().into()
}
fn open_read_only(db: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?)
}

/// Written under another name first, so half a file never counts as one. Blocking; call it off the async threads.
pub fn write(cfg: &ConfigStore, db: &Db, parts: Parts, to: &Path, tell: &dyn Fn(f32, &str)) -> Result<()> {
    let folder = to.parent().context("that isn't a file name")?;
    std::fs::create_dir_all(folder).with_context(|| format!("{} can't be used", folder.display()))?;
    // The daily one may start while a large one is being made, so each has its own copy.
    static TURN: AtomicU32 = AtomicU32::new(0);
    let (tmp, copy) = (to.with_extension("tmp"), cfg.data_dir().join(format!("backup-copy-{}.tmp", TURN.fetch_add(1, Ordering::Relaxed) % 8)));
    let done = write_to(cfg, db, parts.sensible(), &tmp, &copy, tell).and_then(|()| Ok(std::fs::rename(&tmp, to)?));
    let _ = std::fs::remove_file(&copy);
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}
fn write_to(cfg: &ConfigStore, db: &Db, parts: Parts, tmp: &Path, copy: &Path, tell: &dyn Fn(f32, &str)) -> Result<()> {
    let _ = std::fs::remove_file(copy);
    tell(0.0, "Copying calls and settings");
    db.backup_to(copy)?;
    prune(copy, parts)?;
    let c = open_read_only(copy)?;
    // What lies in S3 stays there; the new computer reaches it as well.
    let audio: Vec<(String, String)> = if parts.audio { c.prepare("SELECT audio_path,audio_place FROM calls WHERE audio_path IS NOT NULL AND audio_place NOT IN ('remote','borrowed')")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()? } else { vec![] };
    let calls = c.query_row("SELECT COUNT(*) FROM calls", [], |r| r.get(0))?;
    drop(c);
    let data = cfg.data_dir();
    let m = Manifest {
        app: APP.into(), format: FORMAT, version: env!("CARGO_PKG_VERSION").into(), at: now_ms(), name: cfg.get().site.name.clone(), computer: computer(), folder: data.to_string_lossy().into(), calls, audio: audio.len() as i64, parts,
    };
    let mut z = ZipWriter::new(private(tmp)?);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated).large_file(true);
    z.start_file(MANIFEST, packed)?;
    z.write_all(&serde_json::to_vec_pretty(&m)?)?;
    for (name, file) in std::iter::once((DATABASE, copy.to_path_buf())).chain([CONFIG].into_iter().chain(SMALL).filter(|_| parts.settings).map(|n| (n, data.join(n)))) {
        match File::open(&file) {
            Ok(mut f) => {
                z.start_file(name, packed)?;
                std::io::copy(&mut f, &mut z)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && name != DATABASE => {}
            Err(e) => return Err(e).with_context(|| format!("{} can't be read", file.display())),
        }
    }
    let (store, plain) = (Store::of(cfg, db), SimpleFileOptions::default().compression_method(CompressionMethod::Stored));
    for (n, (path, place)) in audio.iter().enumerate() {
        if n % 50 == 0 {
            tell(n as f32 / audio.len() as f32, &format!("Adding recordings, {n} of {}", audio.len()));
        }
        // One that was deleted a moment ago isn't a reason to stop.
        match tokio::runtime::Handle::current().block_on(store.read(path, place)) {
            Ok(bytes) => {
                z.start_file(format!("{AUDIO}{path}"), plain)?;
                z.write_all(&bytes)?;
            }
            Err(sm_storage::Trouble::Missing) => {}
            Err(e) => return Err(e).context("some recordings can't be reached now"),
        }
    }
    z.finish()?.sync_all()?;
    Ok(())
}
/// Only for the owner, as it holds passwords and keys.
fn private(p: &Path) -> Result<File> {
    let f = File::create(p).with_context(|| format!("{} can't be written", p.display()))?;
    #[cfg(unix)]
    std::fs::set_permissions(p, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(f)
}

/// What a file holds, or None when it isn't one of ours.
pub(super) fn look(file: &Path) -> Option<Manifest> {
    if is_database(file) {
        let c = open_read_only(file).ok()?;
        let calls = c.query_row("SELECT COUNT(*) FROM calls WHERE tgid IS NOT NULL", [], |r| r.get(0)).ok()?;
        let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0)).ok()?;
        let at = file.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
        return (version > 0).then(|| Manifest { app: APP.into(), at, calls, parts: Parts { settings: false, ..Parts::WITHOUT_AUDIO }, ..Default::default() });
    }
    manifest(&mut ZipArchive::new(File::open(file).ok()?).ok()?).ok()
}
fn is_database(file: &Path) -> bool {
    let mut head = [0; 16];
    File::open(file).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head == b"SQLite format 3\0"
}
fn manifest(z: &mut ZipArchive<File>) -> Result<Manifest> {
    const MOST: u64 = 1 << 20;
    let mut text = String::new();
    z.by_name(MANIFEST).ok().context("This isn't a Scanner Map backup")?.take(MOST).read_to_string(&mut text)?;
    let m: Manifest = serde_json::from_str(&text).context("This isn't a Scanner Map backup")?;
    ensure!(m.app == APP, "This isn't a Scanner Map backup");
    ensure!(m.format <= FORMAT, "This backup was made by a newer Scanner Map. Update this one first");
    Ok(m)
}

/// Puts what the file holds into `to`, which must be empty. Names that aren't ours are left out.
pub(super) fn unpack(file: &Path, to: &Path, tell: &dyn Fn(f32, &str)) -> Result<Manifest> {
    if is_database(file) {
        let m = look(file).context("This isn't a Scanner Map backup")?;
        tell(0.0, "Copying calls");
        std::fs::copy(file, to.join(DATABASE))?;
        return Ok(m);
    }
    let mut z = ZipArchive::new(File::open(file).with_context(|| format!("{} can't be opened", file.display()))?).ok().context("This isn't a Scanner Map backup, or it didn't arrive complete")?;
    let m = manifest(&mut z)?;
    let total = z.len();
    for i in 0..total {
        let mut f = z.by_index(i)?;
        let Ok(name) = f.name().map(|n| n.into_owned()) else { continue };
        let ours = [DATABASE, CONFIG].contains(&name.as_str()) || SMALL.contains(&name.as_str()) || name.strip_prefix(AUDIO).is_some_and(sm_storage::is_safe);
        if !ours {
            continue;
        }
        if i % 50 == 0 {
            tell(i as f32 / total as f32, "Unpacking");
        }
        let at = to.join(&name);
        if let Some(dir) = at.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::io::copy(&mut f, &mut private(&at)?).context("The file is damaged, or there isn't enough space")?;
    }
    if !to.join(DATABASE).is_file() {
        bail!("This backup has no calls and settings in it");
    }
    Ok(m)
}
