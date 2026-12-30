//! How it's doing, and what to do about it if it isn't.

use crate::auth::{Admin, Setup};
use crate::{ApiResult, App, S, SourceView};
use axum::extract::{Query, State};
use axum::{Json, Router, routing::get};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{SourceKind, now_ms};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/logs", get(logs))
        .route("/api/sources", get(sources))
}

#[derive(Default)]
struct Counts {
    calls: i64,
    audio_bytes: i64,
    audio_files: i64,
    speech_ratio: Option<f64>,
    failed: i64,
    signal: Vec<crate::reception::Reception>,
}

async fn status(State(app): S, _: Setup) -> ApiResult<Value> {
    let hour = now_ms() - 3_600_000;
    let n = app.db.read_async(move |c| {
        let (calls, audio_bytes, audio_files) = c.query_row("SELECT COUNT(*),COALESCE(SUM(audio_bytes),0),COUNT(audio_path) FROM calls", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let speech_ratio = c.query_row("SELECT AVG(CAST(duration_ms AS REAL)/speech_ms) FROM (SELECT duration_ms,speech_ms FROM calls WHERE speech_ms>0 ORDER BY id DESC LIMIT 50)", [], |r| r.get(0))?;
        let failed = c.query_row("SELECT COUNT(*) FROM calls WHERE status='failed' AND received_at>?1", [hour], |r| r.get(0))?;
        Ok(Counts { calls, audio_bytes, audio_files, speech_ratio, failed, signal: crate::reception::lately(c, now_ms())? })
    }).await?;
    let cfg = app.cfg.get();
    let queue = app.hub.queue();
    let engines = app.engines.status();
    let ai = app.ai.status();
    let geo = app.geo.area_status();
    let free = fs4::available_space(app.cfg.data_dir()).unwrap_or(u64::MAX);
    let problems = crate::problems::find(&app).await?;

    let (state, detail) = match cfg.speech.provider.as_str() {
        "off" => ("off", "Transcription is off."),
        _ if n.failed > 0 || problems.iter().any(|p| p.key == "speech") => ("error", "Some calls couldn't be transcribed."),
        _ if queue.waiting > 0 => ("busy", "Working through calls."),
        _ => ("ready", "Up to date."),
    };
    let db_bytes: u64 = ["db", "db-wal"].iter().filter_map(|e| std::fs::metadata(app.db.path().with_extension(e)).ok()).map(|m| m.len()).sum();
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"), "uptimeS": (now_ms() - app.started_at) / 1000, "queue": queue,
        "speech": { "state": state, "detail": detail, "avgRatio": n.speech_ratio }, "ai": ai, "engines": engines, "geo": geo,
        "db": { "bytes": db_bytes, "calls": n.calls }, "audio": { "bytes": n.audio_bytes, "files": n.audio_files }, "disk": { "freeBytes": free }, "problems": problems, "signal": n.signal,
        "recorders": app.air.health().into_iter().map(|(name, health)| json!({ "name": name, "health": health })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct LogQuery {
    limit: Option<usize>,
    level: Option<String>,
}
async fn logs(State(app): S, _: Admin, Query(q): Query<LogQuery>) -> ApiResult<Value> {
    Ok(Json(json!({ "lines": app.logs.latest(q.limit.unwrap_or(200).min(2000), q.level.as_deref().unwrap_or("info")) })))
}

async fn sources(State(app): S, _: Setup) -> ApiResult<Value> {
    let hour = now_ms() - 3_600_000;
    let mut list = app.hub.source_states();
    // Recorders that upload to us have no connection to show, so what they sent tells.
    let linked = list.iter().any(|s| s.kind == "sdrtrunk");
    let uploads = app.db.read_async(move |c| {
        let mut q = c.prepare_cached("SELECT s.name,c.kind,MAX(c.received_at),SUM(c.received_at>?1) FROM calls c JOIN systems s ON s.id=c.system_id
            WHERE c.received_at>?1-604800000 AND c.kind NOT IN ('trunk_recorder_pro','folder') AND NOT (c.kind='sdrtrunk' AND ?2) GROUP BY s.id,c.kind ORDER BY 3 DESC")?;
        Ok(q.query_map(rusqlite::params![hour, linked], |r| {
            let (kind, last, n): (String, i64, i64) = (r.get(1)?, r.get(2)?, r.get(3)?);
            let live = now_ms() - last < 900_000;
            Ok(SourceView { name: r.get(0)?, state: if live { "live" } else { "idle" }.into(), detail: String::new(), last_call_at: Some(last), calls_hour: n,
                kind: SourceKind::parse(&kind).unwrap_or_default().as_str().into() })
        })?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    list.extend(uploads);
    Ok(Json(json!({ "sources": list, "uploadUrls": upload_urls(&app) })))
}

fn upload_urls(app: &App) -> Vec<String> {
    let web = app.cfg.get().web.clone();
    let mut urls = vec![format!("http://127.0.0.1:{}/api/call-upload", web.port)];
    if let Some(ip) = lan_address().filter(|_| web.bind != "127.0.0.1") {
        urls.insert(0, format!("http://{ip}:{}/api/call-upload", web.port));
    }
    if !web.public_url.is_empty() {
        urls.push(format!("{}/api/call-upload", web.public_url.trim_end_matches('/')));
    }
    urls
}
/// The address other devices here can use. "Connecting" a UDP socket only picks a route; nothing is sent.
pub fn lan_address() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    s.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}
