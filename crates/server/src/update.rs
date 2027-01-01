//! One-click updates from GitHub releases.
//!
//! A release carries one archive per platform plus `SHA256SUMS`, and `SHA256SUMS.minisig` when builds are signed.
//! Installing: download, verify, try the new program with `--version`, copy the database, swap the files, restart.
//! `pending.json` stays until the new version has run well for a while; if it doesn't, the launcher calls [`rollback`].

use crate::auth::Admin;
use crate::{ApiError, ApiResult, App, S};
use anyhow::{Context, Result, bail, ensure};
use axum::extract::State;
use axum::{Json, Router, routing::{get, post}};
use futures_util::StreamExt;
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sm_core::{Db, now_ms};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const RELEASES: &str = "https://api.github.com/repos/poisonednumber/Scanner-map/releases?per_page=30";
/// Set when official builds are made. A build that has it refuses anything not signed with it.
const PUBLIC_KEY: Option<&str> = option_env!("SM_UPDATE_PUBLIC_KEY");
const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;
const JOB: &str = "update";

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/update", get(state))
        .route("/api/update/check", post(check))
        .route("/api/update/install", post(install))
        .route("/api/restart", post(restart))
}

#[derive(Debug, Clone, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    published_at: Option<String>,
    assets: Vec<Asset>,
}
#[derive(Debug, Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub current: String,
    pub latest: Option<String>,
    pub available: bool,
    pub notes: Option<String>,
    /// ISO text, as GitHub gives it.
    pub published_at: Option<String>,
    pub size_bytes: Option<u64>,
    pub can_install: bool,
    pub reason: Option<String>,
    pub checked_at: Option<i64>,
}

#[derive(Clone)]
pub struct Updater(Arc<Inner>);
struct Inner {
    releases_url: String,
    exe: PathBuf,
    public_key: Option<String>,
    found: Mutex<Option<(i64, Option<Release>)>>,
    busy: tokio::sync::Mutex<()>,
}

impl Updater {
    pub fn new() -> Result<Self> {
        // For trying releases out before they're public; checks and signatures stay the same.
        let releases = std::env::var("SCANNER_MAP_RELEASES_URL").unwrap_or_else(|_| RELEASES.into());
        Ok(Self::with(&releases, exe_path()?, PUBLIC_KEY.map(str::to_string)))
    }
    pub fn with(releases_url: &str, exe: PathBuf, public_key: Option<String>) -> Self {
        Self(Arc::new(Inner { releases_url: releases_url.into(), exe, public_key, found: Mutex::default(), busy: Default::default() }))
    }

    /// Asks GitHub. Nothing about this installation is sent.
    pub async fn check(&self, beta: bool) -> Result<UpdateView> {
        let list: Vec<Release> = client(20)?.get(&self.0.releases_url).header("accept", "application/vnd.github+json").send().await
            .context("couldn't reach GitHub")?.error_for_status()?.json().await?;
        let newest = pick(list, &current(), beta, &asset_name());
        *self.0.found.lock().unwrap_or_else(|e| e.into_inner()) = Some((now_ms(), newest));
        Ok(self.view())
    }

    pub fn view(&self) -> UpdateView {
        let found = self.0.found.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let reason = blocked(&self.0.exe);
        let base = UpdateView { current: current().to_string(), can_install: reason.is_none(), reason, ..Default::default() };
        match found {
            None => base,
            Some((at, None)) => UpdateView { checked_at: Some(at), latest: Some(base.current.clone()), ..base },
            Some((at, Some(r))) => UpdateView {
                checked_at: Some(at), latest: Some(version(&r).map_or_else(|| r.tag_name.clone(), |v| v.to_string())), available: true,
                size_bytes: r.assets.iter().find(|a| a.name == asset_name()).map(|a| a.size), notes: r.body, published_at: r.published_at, ..base
            },
        }
    }

    /// Puts the new version in place. The caller restarts afterwards.
    pub async fn install(&self, data_dir: &Path, db: &Db, progress: impl Fn(&str, Option<f32>)) -> Result<()> {
        let _one = self.0.busy.try_lock().map_err(|_| anyhow::anyhow!("an update is already being installed"))?;
        if let Some(why) = blocked(&self.0.exe) {
            bail!(why);
        }
        let release = self.0.found.lock().unwrap_or_else(|e| e.into_inner()).clone().and_then(|f| f.1).context("there's no newer version; check again first")?;
        let to = version(&release).context("the release has no version")?;
        let dir = data_dir.join("update");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;

        let http = client(1800)?;
        let find = |name: &str| release.assets.iter().find(|a| a.name == name);
        let archive = find(&asset_name()).context("this release has nothing for this computer")?;
        let sums = small(&http, find("SHA256SUMS").context("the release has no checksums")?).await?;
        if let Some(key) = &self.0.public_key {
            let sig = small(&http, find("SHA256SUMS.minisig").context("the release isn't signed")?).await?;
            verify(key, &sums, &sig)?;
        }
        let expected = checksum(&sums, &archive.name).context("the checksums don't cover this file")?;
        let file = dir.join(&archive.name);
        let actual = download(&http, archive, &file, |f| progress("Downloading", Some(f * 0.85))).await?;
        ensure!(actual == expected, "the download is damaged or was changed; nothing was installed");

        progress("Checking", Some(0.88));
        // Beside the program, so putting it in place is only a rename.
        let staged = self.0.exe.with_extension("new");
        let (from, out, name) = (file.clone(), staged.clone(), self.0.exe.file_name().unwrap_or_default().to_string_lossy().into_owned());
        tokio::task::spawn_blocking(move || unpack(&from, &name, &out)).await??;
        if let Err(e) = try_run(&staged, &to).await {
            let _ = std::fs::remove_file(&staged);
            return Err(e);
        }

        progress("Saving a copy of the database", Some(0.92));
        let backup = data_dir.join("backups").join(format!("before-{to}.db"));
        std::fs::create_dir_all(data_dir.join("backups"))?;
        let _ = std::fs::remove_file(&backup);
        let (db, copy) = (db.clone(), backup.clone());
        tokio::task::spawn_blocking(move || db.backup_to(&copy)).await??;

        progress("Installing", Some(0.98));
        swap(data_dir, &self.0.exe, &staged, &Pending { from: current().to_string(), to: to.to_string(), backup, at: now_ms() })?;
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}

fn exe_path() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.canonicalize().map(simple).unwrap_or(exe))
}
/// Windows' `\\?\` form confuses other programs.
fn simple(p: PathBuf) -> PathBuf {
    p.to_str().and_then(|s| s.strip_prefix(r"\\?\")).filter(|s| !s.starts_with("UNC")).map(PathBuf::from).unwrap_or(p)
}
fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate version is valid")
}
fn version(r: &Release) -> Option<Version> {
    Version::parse(r.tag_name.trim_start_matches('v')).ok()
}
/// "scanner-map-windows-x64.zip"
pub fn asset_name() -> String {
    let arch = match std::env::consts::ARCH { "x86_64" => "x64", "aarch64" => "arm64", a => a };
    let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
    format!("scanner-map-{}-{arch}.{ext}", std::env::consts::OS)
}
fn pick(list: Vec<Release>, now: &Version, beta: bool, asset: &str) -> Option<Release> {
    // Whoever runs an early version is on that track already, and would otherwise never hear of the next one.
    let beta = beta || !now.pre.is_empty();
    list.into_iter()
        .filter(|r| !r.draft && (beta || !r.prerelease) && r.assets.iter().any(|a| a.name == asset))
        .filter_map(|r| Some((version(&r)?, r)))
        .filter(|(v, _)| v > now && (beta || v.pre.is_empty()))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|x| x.1)
}
fn blocked(exe: &Path) -> Option<String> {
    if std::env::var_os("SCANNER_MAP_DOCKER").is_some() {
        return Some("Scanner Map runs in Docker here. Update with: docker compose pull && docker compose up -d".into());
    }
    let probe = exe.with_extension("probe");
    let writable = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    (!writable).then(|| format!("Scanner Map may not write to {}. Run the installer again to update.", exe.parent().unwrap_or(exe).display()))
}
fn client(timeout_s: u64) -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(timeout_s))
        .user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION"))).build()?)
}
async fn small(http: &reqwest::Client, a: &Asset) -> Result<String> {
    ensure!(a.size < 100_000, "{} is larger than expected", a.name);
    Ok(http.get(&a.browser_download_url).send().await?.error_for_status()?.text().await?)
}
fn verify(key: &str, text: &str, signature: &str) -> Result<()> {
    let key = minisign_verify::PublicKey::from_base64(key).context("the built-in signing key isn't valid")?;
    let sig = minisign_verify::Signature::decode(signature).context("the release's signature can't be read")?;
    key.verify(text.as_bytes(), &sig, false).context("the release isn't signed by Scanner Map; nothing was installed")
}
fn checksum(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name && hash.len() == 64).then(|| hash.to_lowercase())
    })
}
async fn download(http: &reqwest::Client, a: &Asset, to: &Path, progress: impl Fn(f32)) -> Result<String> {
    ensure!(a.size <= MAX_DOWNLOAD, "the download is larger than expected");
    let res = http.get(&a.browser_download_url).send().await?.error_for_status()?;
    let (mut hash, mut done, mut told) = (Sha256::new(), 0u64, 0);
    let mut file = tokio::fs::File::create(to).await?;
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.context("the download was interrupted")?;
        done += chunk.len() as u64;
        ensure!(done <= MAX_DOWNLOAD, "the download is larger than expected");
        hash.update(&chunk);
        file.write_all(&chunk).await?;
        let percent = done * 100 / a.size.max(1);
        if percent != told {
            told = percent;
            progress((percent as f32 / 100.0).min(1.0));
        }
    }
    file.flush().await?;
    Ok(hex::encode(hash.finalize()))
}

/// Takes only the program out of the archive, by its file name, so paths inside can't matter.
fn unpack(archive: &Path, exe_name: &str, to: &Path) -> Result<()> {
    let wanted = if cfg!(windows) { "scanner-map.exe" } else { "scanner-map" };
    let is_it = |p: &Path| p.file_name().is_some_and(|n| n == wanted || n == exe_name);
    let file = std::fs::File::open(archive)?;
    let mut out = std::fs::File::create(to)?;
    let mut copy = |r: &mut dyn Read| -> Result<()> { std::io::copy(&mut r.take(MAX_DOWNLOAD), &mut out)?; Ok(()) };
    let mut found = false;
    if archive.extension().is_some_and(|e| e == "zip") {
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if entry.is_file() && entry.name().is_ok_and(|n| is_it(Path::new(&*n))) {
                copy(&mut entry)?;
                found = true;
                break;
            }
        }
    } else {
        for entry in tar::Archive::new(flate2::read::GzDecoder::new(file)).entries()? {
            let mut entry = entry?;
            if entry.header().entry_type().is_file() && is_it(&entry.path()?) {
                copy(&mut entry)?;
                found = true;
                break;
            }
        }
    }
    ensure!(found, "the release doesn't contain the program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Proves it starts on this computer, and that it is the version it claims to be.
async fn try_run(exe: &Path, expected: &Version) -> Result<()> {
    let out = tokio::time::timeout(Duration::from_secs(60), tokio::process::Command::new(exe).arg("--version").kill_on_drop(true).output()).await
        .context("the new version doesn't answer")?.context("the new version doesn't start on this computer")?;
    let text = String::from_utf8_lossy(&out.stdout);
    ensure!(out.status.success() && text.split_whitespace().last() == Some(&expected.to_string()), "the new version doesn't start on this computer");
    Ok(())
}

// ---------------------------------------------------------------- after the restart

#[derive(Debug, Serialize, Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
    pub backup: PathBuf,
    pub at: i64,
}
pub fn pending_file(data_dir: &Path) -> PathBuf {
    data_dir.join("update-pending.json")
}
/// An update that hasn't proven itself yet.
#[derive(PartialEq)]
pub struct Trial(Vec<u8>);
impl Trial {
    pub fn now(data_dir: &Path) -> Option<Self> {
        std::fs::read(pending_file(data_dir)).ok().map(Self)
    }
    /// Whether this very update is still unproven. One it has installed since is the next one's trial.
    pub fn goes_on(&self, data_dir: &Path) -> bool {
        Self::now(data_dir).is_some_and(|t| t == *self)
    }
}
fn old_exe(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}
/// Why the version before this one is back, for the program to log: the launcher has no log of its own.
fn undone_file(data_dir: &Path) -> PathBuf {
    data_dir.join("update-undone.json")
}
fn swap(data_dir: &Path, exe: &Path, staged: &Path, pending: &Pending) -> Result<()> {
    std::fs::write(pending_file(data_dir), serde_json::to_vec_pretty(pending)?)?;
    let done = exchange(exe, staged);
    if done.is_err() {
        // Left behind, it would make a later crash look like an update that doesn't work.
        let _ = std::fs::remove_file(pending_file(data_dir));
    }
    done
}
fn exchange(exe: &Path, staged: &Path) -> Result<()> {
    let old = old_exe(exe);
    // A running program can be renamed on every system, just not overwritten or, on Windows, deleted. After an
    // earlier update, the launcher is still running from the old one.
    if std::fs::remove_file(&old).is_err() && old.exists() {
        std::fs::rename(&old, exe.with_extension(format!("old-{}", now_ms()))).context("couldn't move the version before this one aside")?;
    }
    std::fs::rename(exe, &old).context("couldn't move the current version aside")?;
    if let Err(e) = std::fs::rename(staged, exe) {
        std::fs::rename(&old, exe).context("couldn't put the current version back")?;
        return Err(e).context("couldn't put the new version in place");
    }
    Ok(())
}
/// Clears up after earlier updates. Called once as the program starts.
pub fn tidy(data_dir: &Path) {
    if let Ok(exe) = exe_path() {
        tidy_beside(data_dir, &exe, &current().to_string());
    }
}
fn tidy_beside(data_dir: &Path, exe: &Path, now: &str) {
    let read = |p: &Path| std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Pending>(&b).ok());
    if let Some(p) = read(&undone_file(data_dir)) {
        tracing::warn!("The update to {} didn't work, so {} is back", p.to, p.from);
        let _ = std::fs::remove_file(undone_file(data_dir));
    }
    // For an update that was cut off before the new version was in place, there's nothing to go back from.
    if read(&pending_file(data_dir)).is_some_and(|p| p.to != now) {
        let _ = std::fs::remove_file(pending_file(data_dir));
    }
    let Some((folder, name)) = exe.parent().zip(exe.file_stem().and_then(|n| n.to_str())) else { return };
    for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if e.file_name().to_str().is_some_and(|n| n.starts_with(&format!("{name}.old-"))) {
            // Fails while it's still running; the next start tries again.
            let _ = std::fs::remove_file(e.path());
        }
    }
}
/// The new version works: keep it.
pub fn confirm(data_dir: &Path) {
    if std::fs::remove_file(pending_file(data_dir)).is_ok() {
        tracing::info!("Update finished; now running {}", env!("CARGO_PKG_VERSION"));
    }
}
/// The new version doesn't: put the old one and, if it was upgraded, its database back. Nothing may be running.
pub fn rollback(data_dir: &Path, exe: &Path) -> Result<Pending> {
    let pending: Pending = serde_json::from_slice(&std::fs::read(pending_file(data_dir))?)?;
    let old = old_exe(exe);
    ensure!(old.exists(), "the previous version isn't there any more");
    let failed = exe.with_extension("failed");
    let _ = std::fs::remove_file(&failed);
    std::fs::rename(exe, &failed)?;
    if let Err(e) = std::fs::rename(&old, exe) {
        std::fs::rename(&failed, exe)?;
        return Err(e.into());
    }
    let db = data_dir.join("scanner-map.db");
    if pending.backup.exists() && schema(&db).ok() != schema(&pending.backup).ok() {
        for ext in ["db", "db-wal", "db-shm"] {
            let from = data_dir.join(format!("scanner-map.{ext}"));
            if from.exists() {
                std::fs::rename(&from, data_dir.join(format!("scanner-map.after-{}.{ext}", pending.to)))?;
            }
        }
        std::fs::copy(&pending.backup, &db)?;
    }
    std::fs::rename(pending_file(data_dir), undone_file(data_dir))?;
    Ok(pending)
}
fn schema(db: &Path) -> Result<i64> {
    let c = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    Ok(c.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

// ---------------------------------------------------------------- routes

async fn state(State(app): S, _: Admin) -> ApiResult<UpdateView> {
    Ok(Json(app.updates.view()))
}
async fn check(State(app): S, _: Admin) -> ApiResult<UpdateView> {
    let beta = app.cfg.get().updates.channel == "beta";
    app.updates.check(beta).await.map(Json).map_err(|e| ApiError::upstream(&e))
}
async fn install(State(app): S, _: Admin) -> ApiResult<Value> {
    if !app.updates.view().available {
        return Err(ApiError::bad("You have the newest version."));
    }
    tokio::spawn(async move { install_and_restart(&app).await });
    Ok(Json(json!({})))
}
/// Used by the button and by automatic updates.
pub async fn install_and_restart(app: &App) {
    let bus = app.bus.clone();
    let done = app.updates.install(app.cfg.data_dir(), &app.db, |label, f| bus.progress(JOB, label, f)).await;
    match done {
        Ok(()) => {
            app.bus.finished(JOB, "Installed. Restarting", None);
            tokio::time::sleep(Duration::from_secs(1)).await;
            app.restart.cancel();
        }
        Err(e) => {
            tracing::error!("The update wasn't installed: {e:#}");
            app.bus.finished(JOB, "Not installed", Some(format!("{e:#}")));
        }
    }
}
async fn restart(State(app): S, _: Admin) -> ApiResult<Value> {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        app.restart.cancel();
    });
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, prerelease: bool, asset: &str) -> Release {
        Release { tag_name: tag.into(), body: None, draft: false, prerelease, published_at: None, assets: vec![Asset { name: asset.into(), browser_download_url: String::new(), size: 1 }] }
    }

    #[test]
    fn picks_the_newest_that_fits() {
        let now = Version::parse("3.1.0").unwrap();
        let list = || vec![release("v3.1.0", false, "a"), release("v3.10.0", false, "a"), release("v3.9.0", false, "a"), release("v4.0.0", false, "other"), release("v3.11.0-beta.1", true, "a"), release("junk", false, "a")];
        let tag = |beta| pick(list(), &now, beta, "a").map(|r| r.tag_name);
        assert_eq!((tag(false).as_deref(), tag(true).as_deref()), (Some("v3.10.0"), Some("v3.11.0-beta.1")));
        assert!(pick(vec![release("v2.0.0", false, "a")], &now, true, "a").is_none());
        let early = Version::parse("3.0.0-beta.1").unwrap();
        let next = |tags: &[&str]| pick(tags.iter().map(|t| release(t, false, "a")).collect(), &early, false, "a").map(|r| r.tag_name);
        assert_eq!(next(&["v3.0.0-beta.1", "v3.0.0-beta.2"]).as_deref(), Some("v3.0.0-beta.2"));
        assert_eq!(next(&["v3.0.0-beta.2", "v3.0.0"]).as_deref(), Some("v3.0.0"));
    }

    #[test]
    fn checksums() {
        let h = "A".repeat(64);
        let sums = format!("{h}  x.zip\n{} *y.zip\nbad  z.zip\n", "b".repeat(64));
        assert_eq!(checksum(&sums, "x.zip"), Some("a".repeat(64)));
        assert_eq!(checksum(&sums, "y.zip"), Some("b".repeat(64)));
        assert_eq!((checksum(&sums, "z.zip"), checksum(&sums, "q")), (None, None));
    }

    #[test]
    fn a_failed_update_goes_back_with_its_database() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let exe = data.join("scanner-map.exe");
        std::fs::write(&exe, "new").unwrap();
        std::fs::write(old_exe(&exe), "old").unwrap();
        let make = |p: &Path, v: i64| rusqlite::Connection::open(p).unwrap().pragma_update(None, "user_version", v).unwrap();
        let backup = data.join("b.db");
        make(&backup, 1);
        make(&data.join("scanner-map.db"), 2);
        std::fs::write(pending_file(data), serde_json::to_vec(&Pending { from: "3.0.0".into(), to: "3.1.0".into(), backup, at: 0 }).unwrap()).unwrap();
        rollback(data, &exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
        assert_eq!(schema(&data.join("scanner-map.db")).unwrap(), 1);
        assert_eq!(schema(&data.join("scanner-map.after-3.1.0.db")).unwrap(), 2);
        assert!(!pending_file(data).exists() && undone_file(data).exists());
        tidy_beside(data, &exe, "3.0.0");
        assert!(!undone_file(data).exists(), "said once");
    }

    fn pending(to: &str) -> Pending {
        Pending { from: "3.0.0".into(), to: to.into(), backup: PathBuf::new(), at: 0 }
    }

    /// The launcher still runs from the version before the one being replaced.
    #[test]
    fn a_second_update_gets_past_an_old_program_that_is_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let (data, exe) = (dir.path(), dir.path().join("scanner-map.exe"));
        let staged = exe.with_extension("new");
        std::fs::write(&exe, "two").unwrap();
        std::fs::write(&staged, "three").unwrap();
        // Something that can be renamed but not deleted as a file, on every system.
        std::fs::create_dir(old_exe(&exe)).unwrap();
        swap(data, &exe, &staged, &pending("3.2.0")).unwrap();
        let text = |p: &Path| std::fs::read_to_string(p).unwrap();
        assert_eq!((text(&exe).as_str(), text(&old_exe(&exe)).as_str()), ("three", "two"));
        assert!(pending_file(data).exists());
    }

    #[test]
    fn installing_the_next_update_is_not_failing_the_last() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let write = |to: &str| std::fs::write(pending_file(data), serde_json::to_string(&pending(to)).unwrap()).unwrap();
        assert!(Trial::now(data).is_none());
        write("3.0.1");
        let trial = Trial::now(data).unwrap();
        assert!(trial.goes_on(data));
        confirm(data);
        assert!(!trial.goes_on(data));
        write("3.0.2");
        assert!(!trial.goes_on(data), "3.0.1 worked, and put 3.0.2 in place");
    }

    #[test]
    fn an_update_that_fails_or_is_cut_off_leaves_no_marker() {
        let dir = tempfile::tempdir().unwrap();
        let (data, exe) = (dir.path(), dir.path().join("scanner-map.exe"));
        std::fs::write(&exe, "two").unwrap();
        assert!(swap(data, &exe, &exe.with_extension("new"), &pending("3.2.0")).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "two");
        assert!(!pending_file(data).exists());

        let mark = || std::fs::write(pending_file(data), serde_json::to_vec(&pending("3.2.0")).unwrap()).unwrap();
        mark();
        std::fs::write(exe.with_extension("old-5"), "zero").unwrap();
        tidy_beside(data, &exe, "3.1.0");
        assert!(!pending_file(data).exists() && !exe.with_extension("old-5").exists() && exe.exists());
        mark();
        tidy_beside(data, &exe, "3.2.0");
        assert!(pending_file(data).exists(), "this is the new one, still to prove itself");
    }
}
