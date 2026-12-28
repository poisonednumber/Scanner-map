//! Teaching the speech model: the checked transcripts, and the trainer, which runs on a computer with a good graphics card and talks to
//! the routes under `/api/trainer` with a key of its own.

use crate::auth::Admin;
use crate::{ApiError, ApiResult, App, S, hash_key};
use anyhow::Context;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::{StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::{get, post, put}};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_core::{Event, now_ms};
use sm_engine::{Catalog, EngineKind, Trained, catalog};
use sm_storage::examples::{Fix, LONGEST_TEXT};
use std::io::Write;
use std::sync::Mutex;

/// Pieces of a model. Some tunnels refuse anything over 100 MB.
const PIECE: usize = 32 << 20;
const KEY_FILE: &str = "training.key";
/// Fewer can't be split into some to learn from and some to be tested with.
const LEAST: i64 = 50;
const PAGE: i64 = 30;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/training", get(overview))
        .route("/api/training/examples", get(examples))
        .route("/api/training/examples/{id}", post(decide).delete(forget))
        .route("/api/training/examples/{id}/audio", get(example_audio))
        .route("/api/training/kit", post(kit))
        .route("/api/engines/own", get(own).post(own_fetch).delete(own_remove))
        .route("/api/engines/own/{name}", put(own_piece))
        .route("/api/trainer/plan", get(plan))
        .route("/api/trainer/examples/{id}", get(trainer_audio))
        .route("/api/trainer/progress", post(progress))
        .route("/api/trainer/model/{name}", put(trainer_piece).post(trainer_done))
        .layer(DefaultBodyLimit::max(PIECE))
}

/// The trainer's latest word. Lost with a restart, which does the trainer no harm.
#[derive(Default)]
pub struct Desk(Mutex<Option<Run>>);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Run {
    at: i64,
    computer: String,
    /// What it's doing, in words.
    step: String,
    part: Option<f32>,
    done: bool,
    error: Option<String>,
    before: Option<f32>,
    after: Option<f32>,
    /// The new model's id, when it was good enough to be sent.
    model: Option<String>,
}

// ---------------------------------------------------------------- for the admin

async fn overview(State(app): S, _: Admin) -> ApiResult<Value> {
    let (ready, waiting, ms, changed): (i64, i64, i64, i64) = app.db.read_async(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FILTER (WHERE state='ready'),COUNT(*) FILTER (WHERE state='waiting'),COALESCE(SUM(duration_ms) FILTER (WHERE state='ready'),0),COUNT(*) FILTER (WHERE state='ready' AND text<>heard) FROM training",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?)
    }).await?;
    let run = app.training.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let base = base(&app, &catalog()).await;
    Ok(Json(json!({ "ready": ready, "waiting": waiting, "changed": changed, "minutes": ms / 60_000, "least": LEAST, "base": base, "run": run, "hasKit": key_file(&app).exists() })))
}

#[derive(Deserialize)]
struct Which {
    state: Option<String>,
    before: Option<i64>,
}
async fn examples(State(app): S, _: Admin, Query(q): Query<Which>) -> ApiResult<Value> {
    let state = if q.state.as_deref() == Some("waiting") { "waiting" } else { "ready" };
    let mut list: Vec<Value> = app.db.read_async(move |c| {
        Ok(c.prepare("SELECT id,call_id,at,label,duration_ms,heard,text,source,who FROM training WHERE state=?1 AND id<?2 ORDER BY id DESC LIMIT ?3")?
            .query_map(params![state, q.before.unwrap_or(i64::MAX), PAGE + 1], |r| {
                Ok(json!({ "id": r.get::<_, i64>(0)?, "callId": r.get::<_, i64>(1)?, "at": r.get::<_, i64>(2)?, "label": r.get::<_, String>(3)?, "durationMs": r.get::<_, i64>(4)?,
                    "heard": r.get::<_, String>(5)?, "text": r.get::<_, String>(6)?, "source": r.get::<_, String>(7)?, "who": r.get::<_, String>(8)? }))
            })?.collect::<rusqlite::Result<_>>()?)
    }).await?;
    let more = list.len() as i64 > PAGE;
    list.truncate(PAGE as usize);
    Ok(Json(json!({ "examples": list, "more": more })))
}

#[derive(Deserialize)]
struct Text {
    text: String,
}
/// Changes an example, or agrees to one that waits. The call gets the same words if it's still there.
async fn decide(State(app): S, _: Admin, Path(id): Path<i64>, Json(t): Json<Text>) -> ApiResult<Value> {
    let text: String = t.text.trim().chars().take(LONGEST_TEXT).collect();
    let words = text.clone();
    let found: Option<(i64, String, bool)> = app.db.write_async(move |tx| {
        tx.execute("UPDATE training SET text=?1,state='ready' WHERE id=?2", params![words, id])?;
        Ok(tx.query_row("SELECT call_id,who,EXISTS(SELECT 1 FROM calls WHERE id=call_id) FROM training WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?)
    }).await?;
    let (call, who, is_here) = found.ok_or_else(|| ApiError::not_found("example"))?;
    if is_here {
        app.hub.fix(Fix { call, text, who, source: "web", sure: true }).await?;
    }
    Ok(Json(json!({})))
}
async fn forget(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM training WHERE id=?1", [id])?)).await?;
    Ok(Json(json!({})))
}
async fn example_audio(State(app): S, _: Admin, Path(id): Path<i64>) -> Result<Response, ApiError> {
    sound(&app, id).await
}
async fn sound(app: &App, id: i64) -> Result<Response, ApiError> {
    let found: Option<(String, Vec<u8>)> = app.db.read_async(move |c| Ok(c.query_row("SELECT mime,audio FROM training WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)).await?;
    let (mime, audio) = found.ok_or_else(|| ApiError::not_found("example"))?;
    let mime = if mime.starts_with("audio/") { mime } else { "audio/mpeg".into() };
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "private, no-store".into())], audio).into_response())
}

// ---------------------------------------------------------------- models of one's own

async fn own(State(app): S, _: Admin) -> ApiResult<Value> {
    Ok(Json(json!({ "models": app.engines.own_models() })))
}
#[derive(Deserialize)]
struct Piece {
    at: u64,
    total: u64,
}
fn told(e: anyhow::Error) -> ApiError {
    ApiError::bad(format!("{e:#}"))
}
async fn own_piece(State(app): S, _: Admin, Path(name): Path<String>, Query(p): Query<Piece>, data: Bytes) -> ApiResult<Value> {
    Ok(Json(json!({ "id": app.engines.own_piece(&name, p.at, p.total, data).await.map_err(told)? })))
}
#[derive(Deserialize)]
struct Link {
    url: String,
}
async fn own_fetch(State(app): S, _: Admin, Json(l): Json<Link>) -> ApiResult<Value> {
    tokio::spawn(async move {
        if let Err(e) = app.engines.own_fetch(&l.url).await {
            tracing::warn!("A speech model couldn't be downloaded: {e:#}");
        }
        app.bus.send(Event::StatusChanged);
    });
    Ok(Json(json!({})))
}
#[derive(Deserialize)]
struct Id {
    id: String,
}
async fn own_remove(State(app): S, _: Admin, Json(m): Json<Id>) -> ApiResult<Value> {
    if app.cfg.get().speech.model == m.id {
        return Err(ApiError::bad("This model is in use. Choose another one first."));
    }
    app.engines.own_remove(&m.id).map_err(told)?;
    Ok(Json(json!({})))
}

// ---------------------------------------------------------------- the kit

fn key_file(app: &App) -> std::path::PathBuf {
    app.cfg.data_dir().join(KEY_FILE)
}
#[derive(Deserialize)]
struct Address {
    address: String,
}
/// What the trainer needs in one zip, with a new key. Kits given out before stop working.
async fn kit(State(app): S, _: Admin, Json(a): Json<Address>) -> Result<Response, ApiError> {
    if !app.cfg.get().speech.training.enabled {
        return Err(off());
    }
    let address = a.address.trim().trim_end_matches('/');
    if address.len() > 200 || !(address.starts_with("http://") || address.starts_with("https://")) || address.chars().any(char::is_whitespace) {
        return Err(ApiError::bad("The address has to start with http:// or https://."));
    }
    let key = hex::encode(rand::random::<[u8; 32]>());
    let zip = pack(address, &key)?;
    std::fs::write(key_file(&app), hash_key(&key)).context("training.key can't be written")?;
    Ok(([(header::CONTENT_TYPE, "application/zip"), (header::CONTENT_DISPOSITION, "attachment; filename=\"scanner-map-trainer.zip\""), (header::CACHE_CONTROL, "no-store")], zip).into_response())
}
fn pack(address: &str, key: &str) -> anyhow::Result<Vec<u8>> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let plain = zip::write::SimpleFileOptions::default();
    let place = serde_json::to_string_pretty(&json!({ "address": address, "key": key }))?;
    let files = [
        ("train.py", include_str!("../trainer/train.py").to_string(), 0o644),
        ("ggml.py", include_str!("../trainer/ggml.py").to_string(), 0o644),
        // cmd.exe reads batch files with other line ends wrongly.
        ("Train.bat", include_str!("../trainer/Train.bat").replace("\r\n", "\n").replace('\n', "\r\n"), 0o644),
        ("train.sh", include_str!("../trainer/train.sh").replace("\r\n", "\n"), 0o755),
        ("READ ME.txt", include_str!("../trainer/READ ME.txt").replace("\r\n", "\n").replace('\n', "\r\n"), 0o644),
        ("scanner-map.json", place, 0o600),
    ];
    for (name, text, mode) in files {
        zip.start_file(format!("scanner-map-trainer/{name}"), plain.unix_permissions(mode))?;
        zip.write_all(text.as_bytes())?;
    }
    Ok(zip.finish()?.into_inner())
}

// ---------------------------------------------------------------- for the trainer

fn off() -> ApiError {
    ApiError::new(StatusCode::FORBIDDEN, "Training is switched off in Settings > Training.")
}
/// The trainer, known by the key in its kit. It gets at the examples and nothing else.
struct Trainer;
impl FromRequestParts<App> for Trainer {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        if !app.cfg.get().speech.training.enabled {
            return Err(off());
        }
        let given = parts.headers.get("x-training-key").and_then(|h| h.to_str().ok()).unwrap_or_default();
        let known = std::fs::read_to_string(key_file(app)).unwrap_or_default();
        // Hashes are compared, so timing says nothing about the key.
        if given.is_empty() || known.trim() != hash_key(given) {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "This training kit is an old one. Download a new one from Settings > Training."));
        }
        Ok(Self)
    }
}

/// The catalog's id of the model to start from.
async fn base(app: &App, all: &Catalog) -> String {
    let s = app.cfg.get().speech.clone();
    let is_known = |id: &str| all.model(EngineKind::Speech, id).is_some();
    if is_known(&s.training.base) {
        return s.training.base;
    }
    let now = app.engines.own_models().into_iter().find(|m| m.id == s.model).and_then(|m| m.trained).map_or(s.model, |t| t.base);
    if is_known(&now) {
        return now;
    }
    let suggested = sm_engine::recommend(&app.engines.hardware().await).choice(EngineKind::Speech).map(|c| c.model.clone());
    suggested.filter(|m| is_known(m)).unwrap_or_else(|| "large-v3-turbo-q5".into())
}

async fn plan(State(app): S, _: Trainer) -> ApiResult<Value> {
    let all = catalog();
    let base = base(&app, &all).await;
    let file = all.model(EngineKind::Speech, &base).and_then(|m| m.files.first()).context("the model isn't in the catalog")?;
    let list: Vec<Value> = app.db.read_async(|c| {
        Ok(c.prepare("SELECT id,at,duration_ms,heard,segments,text FROM training WHERE state='ready' ORDER BY id")?.query_map([], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "at": r.get::<_, i64>(1)?, "durationMs": r.get::<_, i64>(2)?, "heard": r.get::<_, String>(3)?,
                "segments": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or_default(), "text": r.get::<_, String>(5)? }))
        })?.collect::<rusqlite::Result<_>>()?)
    }).await?;
    let s = &app.cfg.get().speech;
    // The small files are the same model with rougher numbers; learning needs the exact ones.
    let source = format!("openai/whisper-{}", base.split("-q").next().unwrap_or(&base));
    Ok(Json(json!({ "base": base, "source": source, "ggml": file, "language": s.language, "effort": s.training.effort, "least": LEAST, "examples": list })))
}
async fn trainer_audio(State(app): S, _: Trainer, Path(id): Path<i64>) -> Result<Response, ApiError> {
    sound(&app, id).await
}
fn cut(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}
async fn progress(State(app): S, _: Trainer, Json(r): Json<Run>) -> ApiResult<Value> {
    let run = Run { at: now_ms(), computer: cut(&r.computer, 60), step: cut(&r.step, 200), error: r.error.map(|e| cut(&e, 600)), model: None, ..r };
    if run.done {
        app.bus.finished("training", &run.step, run.error.clone());
    } else {
        app.bus.progress("training", &run.step, run.part);
    }
    *app.training.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(run);
    Ok(Json(json!({})))
}
async fn trainer_piece(State(app): S, _: Trainer, Path(name): Path<String>, Query(p): Query<Piece>, data: Bytes) -> ApiResult<Value> {
    Ok(Json(json!({ "id": app.engines.own_piece(&name, p.at, p.total, data).await.map_err(told)? })))
}
/// The model is here; this says how good it is. Using it is up to the admin.
async fn trainer_done(State(app): S, _: Trainer, Path(name): Path<String>, Json(t): Json<Trained>) -> ApiResult<Value> {
    let id = format!("own/{name}");
    app.engines.own_note(&id, &t).map_err(told)?;
    let step = "A new model is ready".to_string();
    app.bus.finished("training", &step, None);
    *app.training.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Run { at: now_ms(), step, done: true, before: t.before, after: t.after, model: Some(id), ..Default::default() });
    app.bus.send(Event::StatusChanged);
    Ok(Json(json!({})))
}
