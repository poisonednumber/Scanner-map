//! A backup is unpacked and checked beside what's there while everything runs. At the next start, before anything is
//! opened, the two change places. What was there before is kept.

use super::parts::lay_over;
use super::pack::{self, CONFIG, DATABASE, Manifest, SMALL, computer};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sm_core::{ConfigStore, Db, now_ms};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock, RwLockReadGuard};

const WAITING: &str = "restore-pending";
const PLAN: &str = "plan.json";
const MOVED: &str = "moved.json";
const AUDIO: &str = "audio";
/// Belongs to the database that is replaced, so it must never meet the new one.
const LEFTOVER: [&str; 3] = ["scanner-map.db-wal", "scanner-map.db-shm", "audio-to-delete.json"];

static CLOSED: RwLock<bool> = RwLock::new(false);
/// To be held while a call is stored. None when no calls can come in just now: the database is about to be changed for
/// a copy that wouldn't have them.
pub fn open_for_calls() -> Option<RwLockReadGuard<'static, bool>> {
    Some(CLOSED.read().unwrap_or_else(PoisonError::into_inner)).filter(|closed| !**closed)
}
/// Waits for calls that are being stored.
fn close(on: bool) {
    *CLOSED.write().unwrap_or_else(PoisonError::into_inner) = on;
}

/// Kept until the short setup after a move is finished.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Moved {
    /// False when no settings came along, so the usual setup goes on.
    pub settings: bool,
    pub from: Manifest,
    /// The Discord bot was on and waits until the old computer is off.
    pub discord: bool,
    /// Folders of the old computer that this one doesn't have.
    pub missing: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    /// Names that come in.
    brings: Vec<String>,
    /// Names that go out, whether or not something replaces them.
    replaces: Vec<String>,
    /// Where the old ones go.
    before: String,
    /// There was nobody here yet, so nothing is worth keeping.
    fresh: bool,
}

/// Unpacks and checks `file`. Nothing in use is touched; the change happens at the next start.
pub(super) fn prepare(file: &Path, cfg: &ConfigStore, db: &Db, tell: &dyn Fn(f32, &str)) -> Result<Manifest> {
    let data = cfg.data_dir();
    let to = data.join(WAITING);
    clear(&to)?;
    std::fs::create_dir_all(&to)?;
    let done = prepare_in(&to, file, cfg, db, tell);
    if done.is_err() {
        close(false);
        let _ = clear(&to);
    }
    done
}
fn clear(dir: &Path) -> Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| format!("{} can't be emptied", dir.display())),
        _ => Ok(()),
    }
}
fn prepare_in(to: &Path, file: &Path, cfg: &ConfigStore, db: &Db, tell: &dyn Fn(f32, &str)) -> Result<Manifest> {
    let from = pack::unpack(file, to, tell)?;
    tell(1.0, "Checking");
    let settings = to.join(CONFIG).is_file();
    let audio = to.join(AUDIO).is_dir();
    let same_computer = settings && from.computer == computer() && Path::new(&from.folder) == cfg.data_dir();
    let mut moved = Moved { settings, from: from.clone(), ..Default::default() };
    if settings {
        let new = ConfigStore::open(to)?;
        let now = cfg.get();
        moved.discord = !same_computer && new.get().notify.discord.enabled;
        new.update(|c| {
            // This page has to come back where it is. Recorders may still know the old port, so it's listened on as well.
            let old = std::mem::replace(&mut c.web.port, now.web.port);
            c.web.upload_ports.retain(|p| *p != now.web.port);
            if old != now.web.port && !c.web.upload_ports.contains(&old) {
                c.web.upload_ports.push(old);
            }
            if !same_computer {
                c.notify.discord.enabled = false;
                // The old computer may still be answering at that address.
                c.remote.way = "off".into();
            }
            for folder in [&mut c.storage.audio_folder, &mut c.storage.backup_folder] {
                // Here again, one that can't be reached is a NAS that's off, not a folder of another computer.
                if !same_computer && !folder.is_empty() && !Path::new(folder).is_dir() {
                    moved.missing.push(std::mem::take(folder));
                }
            }
            // The recordings that came along are put in the usual place.
            if audio {
                c.storage.audio_folder.clear();
            }
        })?;
        if !same_computer {
            forget_folders(&to.join("storage-places.json"))?;
        }
    }
    check(&to.join(DATABASE), audio)?;
    let fresh: bool = db.read(|c| Ok(c.query_row("SELECT NOT EXISTS(SELECT 1 FROM users) AND NOT EXISTS(SELECT 1 FROM systems)", [], |r| r.get(0))?))?;
    if !fresh && !from.parts.replaces_all() {
        // Only some things come along, so the others stay as they are here.
        let (new, base) = (to.join("incoming.db"), to.join(DATABASE));
        std::fs::rename(&base, &new)?;
        // What came in from here on would be missing after the restart, so recorders are told to try again.
        close(true);
        db.backup_to(&base)?;
        lay_over(&base, &new, from.parts)?;
        std::fs::remove_file(&new)?;
        check(&base, audio)?;
    }
    // Back on the same computer nothing is different, and laid over a working one there's nothing to set up.
    let something_to_ask = if settings { !same_computer } else { fresh };
    if something_to_ask {
        std::fs::write(to.join(MOVED), serde_json::to_vec(&moved)?)?;
    }
    let small = || SMALL.iter().map(|s| (*s).to_string());
    let mut brings: Vec<String> = [DATABASE, CONFIG, MOVED, AUDIO].into_iter().map(String::from).chain(small()).collect();
    brings.retain(|n| to.join(n).exists());
    let mut replaces: Vec<String> = LEFTOVER.iter().map(|s| (*s).to_string()).collect();
    if settings {
        replaces.extend(small());
    }
    replaces.push(MOVED.into());
    replaces.extend(brings.iter().cloned());
    // Last, as this makes it count.
    let plan = Plan { brings, replaces, before: format!("before-restore-{}", now_ms() / 1000), fresh };
    std::fs::write(to.join("plan.tmp"), serde_json::to_vec(&plan)?)?;
    std::fs::rename(to.join("plan.tmp"), to.join(PLAN))?;
    Ok(from)
}
/// Opening brings an older database up to date, and refuses a newer one.
fn check(file: &Path, audio: bool) -> Result<()> {
    let db = Db::open(file)?;
    db.write(|tx| {
        let state: String = tx.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
        ensure!(state == "ok", "The backup is damaged: {state}");
        // Everybody signs in again; the old computer's cookies are nobody's business here.
        tx.execute("DELETE FROM sessions", [])?;
        if audio {
            tx.execute("UPDATE calls SET audio_place='local' WHERE audio_place NOT IN ('remote','borrowed')", [])?;
        }
        Ok(())
    })?;
    db.write(|tx| Ok(tx.execute_batch("PRAGMA optimize")?))?;
    drop(db);
    // Everything into the one file, so it can be moved on its own.
    let c = rusqlite::Connection::open(file)?;
    c.pragma_update_and_check(None, "journal_mode", "DELETE", |r| r.get::<_, String>(0))?;
    Ok(())
}
/// Folders that don't exist here would be waited for as if a NAS were off.
fn forget_folders(file: &Path) -> Result<()> {
    let Ok(text) = std::fs::read(file) else { return Ok(()) };
    let mut v: Value = serde_json::from_slice(&text)?;
    let here = |v: &Value| v.as_str().is_some_and(|p| Path::new(p).is_dir());
    for list in ["earlier_folders", "marked"] {
        if let Some(l) = v[list].as_array_mut() {
            l.retain(here);
        }
    }
    if !here(&v["folder"]) {
        v["folder"] = Value::Null;
    }
    Ok(std::fs::write(file, serde_json::to_vec(&v)?)?)
}

/// Called at the start, before anything is opened. Returns where the old files went when there was something to do.
/// Safe to be cut off at any point: the next start carries on.
pub fn finish(data: &Path) -> Result<Option<PathBuf>> {
    // An upload that was cut off.
    let _ = std::fs::remove_file(data.join(super::UPLOAD));
    let from = data.join(WAITING);
    if !from.exists() {
        return Ok(None);
    }
    let Ok(text) = std::fs::read(from.join(PLAN)) else {
        // It was never complete.
        clear(&from)?;
        return Ok(None);
    };
    let plan: Plan = serde_json::from_slice(&text)?;
    let before = data.join(&plan.before);
    std::fs::create_dir_all(&before)?;
    for name in &plan.replaces {
        let (now, old) = (data.join(name), before.join(name));
        // With an old one there already, this one is the new one, from before the cut.
        if now.exists() && !old.exists() && (from.join(name).exists() || !plan.brings.contains(name)) {
            std::fs::rename(&now, &old).with_context(|| format!("{} is in use", now.display()))?;
        }
    }
    for name in &plan.brings {
        let new = from.join(name);
        if new.exists() {
            std::fs::rename(&new, data.join(name)).with_context(|| format!("{name} can't be put in place"))?;
        }
    }
    clear(&from)?;
    if plan.fresh {
        clear(&before)?;
        return Ok(None);
    }
    Ok(Some(before))
}

pub(crate) fn moved(data: &Path) -> Option<Moved> {
    serde_json::from_slice(&std::fs::read(data.join(MOVED)).ok()?).ok()
}
pub(crate) fn settled(data: &Path) -> Result<()> {
    match std::fs::remove_file(data.join(MOVED)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::parts::Parts;
    use sm_core::{SourceKind, db};

    fn computer_with(calls: usize) -> (tempfile::TempDir, ConfigStore, Db) {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join(DATABASE)).unwrap());
        cfg.update(|c| c.site.name = format!("With {calls}")).unwrap();
        db.write(|tx| {
            let s = db::system_id(tx, "a", "A", SourceKind::Demo)?;
            for i in 0..calls {
                let path = format!("2026/12/26/{i}.wav");
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,audio_path,audio_place) VALUES(?1,1,?2,1,'demo','done',?3,'local')", rusqlite::params![s, i as i64, path])?;
            }
            Ok(())
        }).unwrap();
        std::fs::create_dir_all(dir.path().join("audio/2026/12/26")).unwrap();
        for i in 0..calls {
            std::fs::write(dir.path().join(format!("audio/2026/12/26/{i}.wav")), format!("sound {i}")).unwrap();
        }
        (dir, cfg, db)
    }
    fn quiet(_: f32, _: &str) {}

    #[tokio::test(flavor = "multi_thread")]
    async fn everything_moves_and_the_old_is_kept() {
        let (a, cfg, db) = computer_with(3);
        cfg.update(|c| { c.notify.discord.enabled = true; c.web.port = 3123; c.storage.backup_folder = a.path().join("not here").to_string_lossy().into(); }).unwrap();
        std::fs::write(a.path().join("clips.key"), [7; 32]).unwrap();
        let file = a.path().join("all.zip");
        let to = file.clone();
        tokio::task::spawn_blocking(move || pack::write(&cfg, &db, Parts { audio: true, ..Default::default() }, &to, &quiet)).await.unwrap().unwrap();
        assert_eq!((pack::look(&file).unwrap().calls, pack::look(&file).unwrap().audio), (3, 3));

        let (b, cfg, db) = computer_with(1);
        std::fs::write(b.path().join("discord.json"), "{}").unwrap();
        prepare(&file, &cfg, &db, &quiet).unwrap();
        assert_eq!(cfg.get().site.name, "With 1", "not before the next start");
        drop((cfg, db));
        let before = finish(b.path()).unwrap().expect("something was replaced");
        let (cfg, db) = (ConfigStore::open(b.path()).unwrap(), Db::open(&b.path().join(DATABASE)).unwrap());
        let c = cfg.get();
        assert_eq!((c.site.name.as_str(), c.web.port, c.web.upload_ports.as_slice(), c.notify.discord.enabled), ("With 3", 3000, [3123].as_slice(), false));
        assert_eq!(db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM calls", [], |r| r.get::<_, i64>(0))?)).unwrap(), 3);
        assert_eq!(std::fs::read(b.path().join("audio/2026/12/26/2.wav")).unwrap(), b"sound 2");
        assert!(b.path().join("clips.key").exists() && !b.path().join("discord.json").exists() && !b.path().join(WAITING).exists());
        assert!(before.join(DATABASE).exists() && before.join("discord.json").exists() && before.join("audio/2026/12/26/0.wav").exists());
        let m = moved(b.path()).unwrap();
        assert!(m.discord && m.settings && m.missing.len() == 1);
        settled(b.path()).unwrap();
        assert!(moved(b.path()).is_none() && finish(b.path()).unwrap().is_none());
    }

    #[test]
    fn cut_off_halfway_it_carries_on() {
        let (a, _, db) = computer_with(2);
        let file = a.path().join("old.db");
        db.backup_to(&file).unwrap();
        let (b, cfg, now) = computer_with(1);
        prepare(&file, &cfg, &now, &quiet).unwrap();
        drop((cfg, now));
        // The old database went out and the new one came in, then the power failed.
        let plan: Plan = serde_json::from_slice(&std::fs::read(b.path().join(WAITING).join(PLAN)).unwrap()).unwrap();
        let before = b.path().join(&plan.before);
        std::fs::create_dir_all(&before).unwrap();
        std::fs::rename(b.path().join(DATABASE), before.join(DATABASE)).unwrap();
        std::fs::rename(b.path().join(WAITING).join(DATABASE), b.path().join(DATABASE)).unwrap();
        finish(b.path()).unwrap();
        let count = |p: &Path| Db::open(p).unwrap().read(|c| Ok(c.query_row("SELECT COUNT(*) FROM calls", [], |r| r.get::<_, i64>(0))?)).unwrap();
        assert_eq!((count(&b.path().join(DATABASE)), count(&before.join(DATABASE))), (2, 1));
        assert!(b.path().join(CONFIG).exists(), "an old backup holds no settings, so these stay");
        assert!(moved(b.path()).is_none(), "it was set up already");
    }

    #[test]
    fn other_files_change_nothing() {
        let (dir, cfg, db) = computer_with(1);
        let other = dir.path().join("x.zip");
        std::fs::write(&other, "PK nothing").unwrap();
        assert!(prepare(&other, &cfg, &db, &quiet).unwrap_err().to_string().contains("isn't a Scanner Map backup"));
        assert!(!dir.path().join(WAITING).exists());
        // Unpacking that was cut off is thrown away.
        std::fs::create_dir(dir.path().join(WAITING)).unwrap();
        assert!(finish(dir.path()).unwrap().is_none() && !dir.path().join(WAITING).exists());
    }
}
