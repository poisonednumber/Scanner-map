//! Links that show one call or incident, and nothing else, to someone without an account.

use crate::auth::{Admin, hash_key, random_token};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::Response;
use axum::{Json, Router, routing::{get, post}};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{db, now_ms};

const DAY_MS: i64 = 86_400_000;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/share", post(create))
        .route("/api/shared/{token}", get(shared))
        .route("/api/shared/{token}/audio/{call}", get(audio))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct New {
    call_id: Option<i64>,
    incident_id: Option<i64>,
    #[serde(default)]
    days: i64,
}
async fn create(State(app): S, _: Admin, headers: HeaderMap, Json(n): Json<New>) -> ApiResult<Value> {
    if n.call_id.is_some() == n.incident_id.is_some() {
        return Err(ApiError::bad("Share one call or one incident."));
    }
    let token = random_token("");
    let hash = hash_key(&token);
    let now = now_ms();
    let made = app.db.write_async(move |tx| {
        tx.execute("DELETE FROM shares WHERE expires_at<?1", [now])?;
        let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM calls WHERE id=?1) OR EXISTS(SELECT 1 FROM incidents WHERE id=?2)", params![n.call_id, n.incident_id], |r| r.get(0))?;
        if exists {
            tx.execute("INSERT INTO shares(token_hash,call_id,incident_id,created_at,expires_at) VALUES(?1,?2,?3,?4,?5)", params![hash, n.call_id, n.incident_id, now, now + n.days.clamp(1, 365) * DAY_MS])?;
        }
        Ok(exists)
    }).await?;
    if !made {
        return Err(ApiError::not_found("call"));
    }
    let public = app.cfg.get().web.public_url.trim_end_matches('/').to_string();
    // Without a public address, the one the admin is using now is the best guess.
    let text = |h: &str| headers.get(h).and_then(|v| v.to_str().ok()).map(str::to_string);
    let base = if public.is_empty() {
        let scheme = if text("x-forwarded-proto").is_some_and(|p| p.eq_ignore_ascii_case("https")) { "https" } else { "http" };
        text(header::HOST.as_str()).map(|h| format!("{scheme}://{h}")).unwrap_or_default()
    } else { public };
    Ok(Json(json!({ "url": format!("{base}/s/{token}") })))
}

struct Share {
    call: Option<i64>,
    incident: Option<i64>,
    expires_at: i64,
}
async fn find(app: &App, token: &str) -> Result<Share, ApiError> {
    let hash = hash_key(token);
    app.db.read_async(move |c| {
        Ok(c.query_row("SELECT call_id,incident_id,expires_at FROM shares WHERE token_hash=?1 AND expires_at>?2", params![hash, now_ms()],
            |r| Ok(Share { call: r.get(0)?, incident: r.get(1)?, expires_at: r.get(2)? })).optional()?)
    }).await?.ok_or_else(|| ApiError::new(axum::http::StatusCode::NOT_FOUND, "This link has expired or was never right."))
}

async fn shared(State(app): S, Path(token): Path<String>) -> ApiResult<Value> {
    let s = find(&app, &token).await?;
    let v = app.db.read_async(move |c| {
        let incident = match s.incident { Some(i) => db::incident(c, i)?, None => None };
        let calls = match s.incident { Some(i) => db::calls(c, "WHERE c.incident_id=?1 ORDER BY c.started_at LIMIT 500", &[&i])?, None => vec![] };
        let call = match s.call { Some(id) => db::call(c, id)?, None => None };
        Ok(json!({ "call": call, "incident": incident, "calls": calls, "expiresAt": s.expires_at }))
    }).await?;
    Ok(Json(v))
}

async fn audio(State(app): S, Path((token, call)): Path<(String, i64)>, headers: HeaderMap) -> Result<Response, ApiError> {
    let s = find(&app, &token).await?;
    let allowed = match s.incident {
        Some(i) => app.db.read_async(move |c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM calls WHERE id=?1 AND incident_id=?2)", [call, i], |r| r.get(0))?)).await?,
        None => s.call == Some(call),
    };
    if !allowed {
        return Err(ApiError::not_found("call"));
    }
    crate::read::audio_response(&app, call, false, &headers).await
}
