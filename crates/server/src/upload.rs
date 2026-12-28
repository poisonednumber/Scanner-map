//! Calls from recorders, in the form Rdio Scanner takes them. The wording of the replies matters:
//! SDRTrunk and others look for these exact phrases.

use crate::auth::hash_key;
use crate::{App, S, Submitted};
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequest, Multipart, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::{Router, routing::post};
use bytes::Bytes;
use rusqlite::{OptionalExtension, params};
use sm_core::now_ms;
use sm_ingest::{Upload, UploadForm};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::{Semaphore, SemaphorePermit};

/// An hour of uncompressed 8 kHz speech is under 60 MB.
const UPLOAD_LIMIT: usize = 64 * 1024 * 1024;
/// All uploads together hold at most this much, in KB, before their keys are known.
const WAITING_KB: usize = 512 * 1024;
static WAITING: Semaphore = Semaphore::const_new(WAITING_KB);
/// One address may hold this much of it, so somebody without a key can't keep the recorders out.
const ONE_CLIENT_KB: usize = WAITING_KB / 4;
static HELD: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Mutex::default);
const UPLOAD_TIME: Duration = Duration::from_secs(180);
const FIELD_LIMIT: usize = 1024 * 1024;
type Reply = (StatusCode, String);

pub(crate) fn routes() -> Router<App> {
    // SDRTrunk posts to the address exactly as typed, so the bare address works too.
    Router::new()
        .route("/api/call-upload", post(upload))
        .route("/api/trunk-recorder-call-upload", post(upload))
        .route("/", post(upload))
        .layer(DefaultBodyLimit::max(UPLOAD_LIMIT))
}

fn reply(status: StatusCode, text: impl Into<String>) -> Reply {
    (status, text.into())
}

async fn upload(State(app): S, headers: HeaderMap, req: Request) -> Reply {
    let who = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| crate::auth::client(c.0, &headers)).unwrap_or_default();
    let Ok(multipart) = Multipart::from_request(req, &()).await else {
        return reply(StatusCode::BAD_REQUEST, "Incomplete call data: expected a multipart form.");
    };
    let agent = headers.get(header::USER_AGENT).and_then(|h| h.to_str().ok()).unwrap_or_default().to_string();
    let (form, _room) = match tokio::time::timeout(UPLOAD_TIME, read_form(multipart, agent, Share { who, kb: 0 })).await {
        Ok(Ok(Some(f))) => f,
        // 5xx, so recorders keep the call and try again.
        Ok(Ok(None)) => return reply(StatusCode::SERVICE_UNAVAILABLE, "Busy; try again."),
        Err(_) => return reply(StatusCode::REQUEST_TIMEOUT, "Incomplete call data: it took too long to arrive."),
        Ok(Err(e)) => return reply(StatusCode::BAD_REQUEST, format!("Incomplete call data: {e}")),
    };
    let Some(key) = form.fields.get("key").filter(|k| !k.trim().is_empty()) else {
        return reply(StatusCode::UNAUTHORIZED, "Invalid API key.");
    };
    let key_id = match find_key(&app, key.trim()).await {
        Ok(Key::Known(id)) => id,
        Ok(Key::Busy) => return reply(StatusCode::SERVICE_UNAVAILABLE, "Busy; try again."),
        Ok(Key::Unknown) => return reply(StatusCode::UNAUTHORIZED, "Invalid API key."),
        Err(e) => {
            tracing::error!("Couldn't check a recorder's key: {e:#}");
            return reply(StatusCode::SERVICE_UNAVAILABLE, "Busy; try again.");
        }
    };
    match sm_ingest::interpret_upload(form) {
        Upload::Test => {
            touch_key(&app, key_id, None).await;
            reply(StatusCode::OK, "Incomplete call data: no talkgroup")
        }
        Upload::Rejected(why) => {
            tracing::warn!("Turned an upload away: {why}");
            reply(StatusCode::BAD_REQUEST, format!("Incomplete call data: {why}"))
        }
        Upload::Call(call) => {
            touch_key(&app, key_id, Some(call.kind.as_str())).await;
            match app.hub.submit(*call).await {
                Ok(Submitted::Stored(_)) => reply(StatusCode::OK, "Call imported successfully."),
                Ok(Submitted::Duplicate) => reply(StatusCode::OK, "duplicate call rejected"),
                // 5xx, so recorders keep the call and try again.
                Err(e) => {
                    tracing::error!("Couldn't store a call: {e:#}");
                    reply(StatusCode::INTERNAL_SERVER_ERROR, "The call couldn't be stored; try again.")
                }
            }
        }
    }
}

/// What one address holds of the room for uploads.
struct Share {
    who: String,
    kb: usize,
}
impl Share {
    fn take(&mut self, kb: usize) -> bool {
        let mut all = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        let held = all.entry(self.who.clone()).or_default();
        if *held + kb > ONE_CLIENT_KB {
            return false;
        }
        *held += kb;
        self.kb += kb;
        true
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        let mut all = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        let left = all.get(&self.who).map_or(0, |h| h.saturating_sub(self.kb));
        if left == 0 {
            all.remove(&self.who);
        } else {
            all.insert(self.who.clone(), left);
        }
    }
}

/// None when too much is arriving at once.
async fn read_form(mut multipart: Multipart, user_agent: String, mut share: Share) -> anyhow::Result<Option<(UploadForm, SemaphorePermit<'static>)>> {
    let Ok(mut room) = WAITING.try_acquire_many(1) else { return Ok(None) };
    let mut fields = HashMap::new();
    let mut audio: Option<(String, Bytes)> = None;
    while let Some(mut part) = multipart.next_field().await? {
        let name = part.name().unwrap_or_default().to_string();
        let file = part.file_name().map(str::to_string);
        let mut data = vec![];
        while let Some(piece) = part.chunk().await? {
            let kb = piece.len().div_ceil(1024);
            if !share.take(kb) {
                return Ok(None);
            }
            let Ok(more) = WAITING.try_acquire_many(u32::try_from(kb)?) else { return Ok(None) };
            room.merge(more);
            data.extend_from_slice(&piece);
        }
        // Trunk Recorder's meta may come as a file part; only audio is audio.
        if file.is_some() && name != "meta" {
            audio = Some((file.unwrap_or_default(), Bytes::from(data)));
        } else if data.len() <= FIELD_LIMIT && fields.len() < 100 {
            fields.insert(name, String::from_utf8_lossy(&data).into_owned());
        }
    }
    Ok(Some((UploadForm { fields, audio, user_agent }, room)))
}

enum Key {
    Known(i64),
    Unknown,
    /// Too many slow checks this minute to tell.
    Busy,
}

/// Keys brought over from 2.0 are bcrypt hashes. They're slow to check, so one that matches is stored the fast way from then on.
async fn find_key(app: &App, key: &str) -> anyhow::Result<Key> {
    let (hash, key) = (hash_key(key), key.to_string());
    let (found, old) = app.db.read_async({
        let hash = hash.clone();
        move |c| {
            let found: Option<i64> = c.query_row("SELECT id FROM api_keys WHERE key_hash=?1 AND enabled=1", [&hash], |r| r.get(0)).optional()?;
            let mut q = c.prepare_cached("SELECT id,key_hash FROM api_keys WHERE enabled=1 AND key_hash LIKE '$2%'")?;
            let old: Vec<(i64, String)> = if found.is_some() { vec![] } else { q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()? };
            Ok((found, old))
        }
    }).await?;
    if let Some(id) = found {
        return Ok(Key::Known(id));
    }
    if old.is_empty() {
        return Ok(Key::Unknown);
    }
    if !app.throttle.allow("old-keys", 30) {
        return Ok(Key::Busy);
    }
    let matched = tokio::task::spawn_blocking(move || old.into_iter().find(|(_, h)| bcrypt::verify(&key, h).unwrap_or(false)).map(|(id, _)| id)).await?;
    if let Some(id) = matched {
        app.db.write_async(move |tx| Ok(tx.execute("UPDATE api_keys SET key_hash=?1 WHERE id=?2", params![hash, id])?)).await?;
    }
    Ok(matched.map_or(Key::Unknown, Key::Known))
}

async fn touch_key(app: &App, id: i64, kind: Option<&'static str>) {
    let r = app.db.write_async(move |tx| Ok(tx.execute("UPDATE api_keys SET last_used_at=?1, last_kind=COALESCE(?2,last_kind) WHERE id=?3", params![now_ms(), kind, id])?)).await;
    if let Err(e) = r {
        tracing::warn!("Couldn't note a key's use: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_takes_all_the_room() {
        let share = |who: &str| Share { who: who.into(), kb: 0 };
        let (mut a, mut b, mut other) = (share("a"), share("a"), share("b"));
        assert!(a.take(ONE_CLIENT_KB - 1) && !b.take(2) && other.take(2));
        drop(a);
        assert!(b.take(2));
    }
}
