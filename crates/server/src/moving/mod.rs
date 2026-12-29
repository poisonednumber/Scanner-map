//! Backups, and moving to another computer with one.

mod pack;
mod parts;
mod swap;

pub use pack::{Manifest, write};
pub use parts::Parts;
pub use swap::{Moved, finish, open_for_calls};
pub(crate) use swap::{moved, settled};

use crate::auth::{Admin, Setup};
use crate::{ApiError, ApiResult, App, S};
use anyhow::{Context, Result};
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::{get, post}};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_core::{ConfigStore, Db, now_ms};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncWriteExt;

const UPLOAD: &str = "restore-upload.tmp";
const JOB: &str = "backup";
/// One made to be taken elsewhere. Not one of the daily ones, so those don't push it out.
const PICKED: &str = "scanner-map-to-move.zip";

/// How restoring is getting on. Asked for, not sent: during the first setup nobody is signed in to be sent anything.
#[derive(Clone, Default, Serialize)]
struct Progress {
    running: bool,
    label: String,
    fraction: f32,
    error: Option<String>,
}
#[derive(Default)]
pub struct Desk {
    restoring: Mutex<Progress>,
    saving: AtomicBool,
}
impl Desk {
    fn now(&self) -> Progress {
        self.restoring.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn set(&self, p: Progress) {
        *self.restoring.lock().unwrap_or_else(|e| e.into_inner()) = p;
    }
    /// False when one is running already.
    fn begin(&self, label: &str) -> bool {
        let mut p = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
        if p.running {
            return false;
        }
        *p = Progress { running: true, label: label.into(), ..Default::default() };
        true
    }
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/backup", post(backup))
        .route("/api/backup/latest", get(latest))
        .route("/api/backup/picked", get(picked).post(pick))
        .route("/api/restore", get(found).post(from_here))
        .route("/api/restore/upload", post(uploaded))
}

// ---------------------------------------------------------------- saving

/// Dated backups, newest first. Copies made before updates aren't among them.
pub fn backups(dir: &Path) -> Vec<PathBuf> {
    let stamp = |p: &Path| -> Option<u64> {
        let n = p.file_name()?.to_str()?.strip_prefix("scanner-map-")?;
        n.strip_suffix(".zip").or_else(|| n.strip_suffix(".db"))?.parse().ok()
    };
    let mut list: Vec<(u64, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| Some((stamp(&e.path())?, e.path()))).collect();
    list.sort_unstable_by(|a, b| b.cmp(a));
    list.into_iter().map(|(_, p)| p).collect()
}
/// All but the recordings, into `dir`.
pub fn save(cfg: &ConfigStore, db: &Db, dir: &Path) -> Result<PathBuf> {
    let to = dir.join(format!("scanner-map-{}.zip", now_ms() / 1000));
    write(cfg, db, Parts::WITHOUT_AUDIO, &to, &|_, _| {})?;
    Ok(to)
}

async fn backup(State(app): S, _: Admin) -> ApiResult<Value> {
    let (cfg, db, dir) = (app.cfg.clone(), app.db.clone(), crate::storage::store(&app).backup_folder());
    let (name, bytes) = tokio::task::spawn_blocking(move || {
        let path = save(&cfg, &db, &dir)?;
        anyhow::Ok((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), std::fs::metadata(&path)?.len()))
    }).await??;
    Ok(Json(json!({ "name": name, "bytes": bytes })))
}
/// A folder on another computer may be off; the usual one here will do then.
fn folders(app: &App) -> [PathBuf; 2] {
    [crate::storage::store(app).backup_folder(), app.cfg.data_dir().join("backups")]
}
async fn latest(State(app): S, _: Admin) -> Result<Response, ApiError> {
    let folders = folders(&app);
    let path = tokio::task::spawn_blocking(move || folders.iter().find_map(|f| backups(f).into_iter().next())).await?.ok_or_else(|| ApiError::not_found("backup"))?;
    download(&path).await
}
async fn picked(State(app): S, _: Admin) -> Result<Response, ApiError> {
    let folders = folders(&app);
    let path = tokio::task::spawn_blocking(move || folders.iter().map(|f| f.join(PICKED)).find(|p| p.is_file())).await?.ok_or_else(|| ApiError::not_found("backup"))?;
    download(&path).await
}
async fn download(path: &Path) -> Result<Response, ApiError> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    Ok(([(header::CONTENT_TYPE, "application/octet-stream".to_string()), (header::CONTENT_LENGTH, size.to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))],
        Body::from_stream(tokio_util::io::ReaderStream::new(file))).into_response())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pick {
    #[serde(flatten)]
    parts: Parts,
    /// Only says how much it would be.
    #[serde(default)]
    dry_run: bool,
}
/// With recordings it can take long, so this only starts it.
async fn pick(State(app): S, _: Admin, Json(p): Json<Pick>) -> ApiResult<Value> {
    let parts = p.parts.sensible();
    if p.dry_run {
        let since = parts.since.unwrap_or(0);
        let (calls, audio, bytes): (i64, i64, i64) = app.db.read_async(move |c| {
            Ok(c.query_row("SELECT COUNT(*),COUNT(audio_path) FILTER (WHERE audio_place NOT IN ('remote','borrowed')),COALESCE(SUM(audio_bytes) FILTER (WHERE audio_path IS NOT NULL AND audio_place NOT IN ('remote','borrowed')),0) FROM calls WHERE started_at>=?1", [since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
        }).await?;
        return Ok(Json(json!({ "calls": calls, "recordings": audio, "audioBytes": bytes })));
    }
    if parts.is_empty() {
        return Err(ApiError::bad("Choose something to put in it first."));
    }
    if app.moving.saving.swap(true, Ordering::AcqRel) {
        return Err(ApiError::bad("One is being made already."));
    }
    tokio::spawn(async move {
        let (a, to) = (app.clone(), crate::storage::store(&app).backup_folder().join(PICKED));
        let made = tokio::task::spawn_blocking(move || write(&a.cfg, &a.db, parts, &to, &|f, what| a.bus.progress(JOB, what, Some(f)))).await.map_err(anyhow::Error::from).flatten();
        app.moving.saving.store(false, Ordering::Release);
        let error = made.err().map(|e| format!("The backup couldn't be made: {e:#}"));
        app.bus.finished(JOB, "The backup is ready", error);
    });
    Ok(Json(json!({})))
}

// ---------------------------------------------------------------- restoring

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Lying {
    path: String,
    bytes: u64,
    #[serde(flatten)]
    holds: Manifest,
}
/// Backups in the places people put them, newest first.
fn lying_around(own: &[PathBuf]) -> Vec<Lying> {
    const MOST: usize = 8;
    let mut places: Vec<PathBuf> = sm_ingest::talkgroups::homes().into_iter().flat_map(|h| [h.join("Downloads"), h.join("Desktop"), h.join("Documents"), h]).chain(own.iter().cloned()).collect();
    if cfg!(windows) {
        // Sticks and other disks. A: and B: would make a floppy drive rattle.
        places.extend(('C'..='Z').map(|d| PathBuf::from(format!("{d}:\\"))));
    } else {
        places.extend(["/media", "/mnt", "/run/media", "/Volumes"].iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path())));
    }
    places.sort();
    places.dedup();
    let named = |p: &Path| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("scanner-map") && [".zip", ".db"].iter().any(|e| n.ends_with(e)));
    let mut list: Vec<Lying> = places.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().take(2000).map(|e| e.path()).filter(|p| named(p) && p.is_file()).collect::<Vec<_>>())
        .filter_map(|p| Some(Lying { bytes: p.metadata().ok()?.len(), holds: pack::look(&p)?, path: p.to_string_lossy().into_owned() })).collect();
    list.sort_by_key(|l| std::cmp::Reverse(l.holds.at));
    list.truncate(MOST);
    list
}
#[derive(Deserialize)]
struct Ask {
    /// Only how it's getting on, without searching the disks.
    #[serde(default)]
    progress: bool,
}
async fn found(State(app): S, _: Setup, Query(q): Query<Ask>) -> ApiResult<Value> {
    let own = folders(&app);
    let list = if q.progress { vec![] } else { tokio::task::spawn_blocking(move || lying_around(&own)).await? };
    Ok(Json(json!({ "found": list, "progress": app.moving.now() })))
}

#[derive(Deserialize)]
struct File {
    path: String,
}
async fn from_here(State(app): S, _: Setup, Json(f): Json<File>) -> ApiResult<Value> {
    let path = PathBuf::from(f.path.trim().trim_matches('"'));
    if !path.is_absolute() || !tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file()) {
        return Err(ApiError::bad("There's no file at that place. Give the whole path of the backup."));
    }
    not_a_demo(&app)?;
    if !app.moving.begin("Starting") {
        return Err(ApiError::bad("A backup is being restored already."));
    }
    restore(app, path);
    Ok(Json(json!({})))
}
fn not_a_demo(app: &App) -> Result<(), ApiError> {
    if app.demo { Err(ApiError::bad("The demo can't take a backup. Start Scanner Map without it.")) } else { Ok(()) }
}
/// The file itself, of any size, straight to the disk.
async fn uploaded(State(app): S, _: Setup, body: Body) -> ApiResult<Value> {
    not_a_demo(&app)?;
    if !app.moving.begin("Receiving the file") {
        return Err(ApiError::bad("A backup is being restored already."));
    }
    let at = app.cfg.data_dir().join(UPLOAD);
    // On its own, or closing the page would drop this halfway and it would seem to be running for good.
    let arrived = tokio::spawn(async move {
        let r = receive(&at, body).await;
        if r.is_err() {
            let _ = tokio::fs::remove_file(&at).await;
            app.moving.set(Progress::default());
        } else {
            restore(app, at);
        }
        r
    });
    if let Err(e) = arrived.await? {
        return Err(ApiError::bad(format!("The file didn't arrive: {e:#}")));
    }
    Ok(Json(json!({})))
}
async fn receive(to: &Path, body: Body) -> Result<()> {
    let mut f = tokio::fs::File::create(to).await?;
    let mut parts = body.into_data_stream();
    while let Some(p) = parts.next().await {
        f.write_all(&p.context("the connection ended early")?).await.context("it can't be saved")?;
    }
    Ok(f.sync_all().await?)
}
fn restore(app: App, file: PathBuf) {
    tokio::spawn(async move {
        let (a, from) = (app.clone(), file.clone());
        let tell = move |fraction: f32, label: &str| a.moving.set(Progress { running: true, label: label.into(), fraction, error: None });
        let (cfg, db) = (app.cfg.clone(), app.db.clone());
        let r = tokio::task::spawn_blocking(move || swap::prepare(&from, &cfg, &db, &tell)).await.map_err(anyhow::Error::from).flatten();
        if file.file_name().is_some_and(|n| n == UPLOAD) {
            let _ = tokio::fs::remove_file(&file).await;
        }
        match r {
            Ok(m) => {
                tracing::info!("Restoring a backup with {} calls. Restarting", m.calls);
                app.moving.set(Progress { running: true, label: "Restarting".into(), fraction: 1.0, error: None });
                // Long enough for the page to see it.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                app.restart.cancel();
            }
            Err(e) => {
                tracing::warn!("The backup couldn't be restored: {e:#}");
                app.moving.set(Progress { error: Some(format!("{e:#}")), ..Default::default() });
            }
        }
    });
}
/// The command line's way. Nothing may be running on that data folder.
pub fn restore_now(cfg: ConfigStore, db: Db, file: &Path, tell: &dyn Fn(f32, &str)) -> Result<(Manifest, Option<PathBuf>)> {
    let data = cfg.data_dir().to_path_buf();
    let m = swap::prepare(file, &cfg, &db, tell)?;
    drop((cfg, db));
    Ok((m, finish(&data)?))
}
