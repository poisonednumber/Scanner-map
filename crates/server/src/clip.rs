//! Links to a recording alone, for people on Discord without an account here. A link plays the calls it was made for and nothing else.

use crate::{ApiError, App, S};
use anyhow::{Context, Result, ensure};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::{Router, routing::get};
use bytes::Bytes;
use hmac::{Hmac, Mac};
use rusqlite::OptionalExtension;
use sha2::Sha256;
use std::io::Write;

/// As many calls as one Discord message holds.
const MOST: usize = 25;
/// Letters of the signature: 128 bits, as safe as a random link.
const SIGNED: usize = 32;
/// Browsers ask for a recording in pieces; it's put together once.
const READY: usize = 12;

/// Signs links. Deleting `clips.key` ends all links given out before.
pub struct Key(Vec<u8>);

/// Recordings put together lately, newest last.
pub type Ready = std::sync::Mutex<Vec<(String, Bytes)>>;

impl Key {
    pub fn open(data: &std::path::Path) -> Result<Self> {
        let path = data.join("clips.key");
        if !path.exists() {
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).context("clips.key can't be written")?;
            #[cfg(unix)]
            file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            file.write_all(&rand::random::<[u8; 32]>())?;
        }
        let key = std::fs::read(&path).context("clips.key can't be read")?;
        ensure!(key.len() == 32, "clips.key is damaged; delete it to make a new one");
        Ok(Self(key))
    }
    fn mac(&self, ids: &str) -> Hmac<Sha256> {
        let mut m = Hmac::<Sha256>::new_from_slice(&self.0).expect("any length is fine");
        m.update(ids.as_bytes());
        m
    }
    fn fits(&self, ids: &str, signed: &str) -> bool {
        signed.len() == SIGNED && hex::decode(signed).is_ok_and(|s| self.mac(ids).verify_truncated_left(&s).is_ok())
    }
    /// The address where these calls play one after another. None without a public address.
    pub fn link(&self, public_url: &str, calls: &[i64]) -> Option<String> {
        let site = public_url.trim().trim_end_matches('/');
        if calls.is_empty() || calls.len() > MOST || !(site.starts_with("https://") || site.starts_with("http://")) {
            return None;
        }
        let ids = calls.iter().map(i64::to_string).collect::<Vec<_>>().join("-");
        let signed = hex::encode(self.mac(&ids).finalize().into_bytes());
        Some(format!("{site}/clip/{ids}/{}.m4a", &signed[..SIGNED]))
    }
}

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/clip/{ids}/{name}", get(clip))
}

async fn clip(State(app): S, Path((ids, name)): Path<(String, String)>, headers: HeaderMap) -> Result<Response, ApiError> {
    let wrong = || ApiError::new(StatusCode::NOT_FOUND, "This link isn't right.");
    if !name.strip_suffix(".m4a").is_some_and(|s| app.clips.0.fits(&ids, s)) {
        return Err(wrong());
    }
    let calls: Vec<i64> = ids.split('-').map(str::parse).collect::<Result<_, _>>().map_err(|_| wrong())?;
    let ready = |app: &App| app.clips.1.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(i, _)| *i == ids).map(|(_, b)| b.clone());
    let sound = match ready(&app) {
        Some(b) => b,
        None => {
            let b = together(&app, calls).await?;
            let mut all = app.clips.1.lock().unwrap_or_else(|e| e.into_inner());
            all.push((ids.clone(), b.clone()));
            if all.len() > READY {
                all.remove(0);
            }
            b
        }
    };
    crate::read::bytes_response(sound, "audio/mp4", &headers)
}

/// The calls whose recording is still kept, one after another.
async fn together(app: &App, calls: Vec<i64>) -> Result<Bytes, ApiError> {
    let files: Vec<(String, String)> = app.db.read_async(move |c| {
        let mut q = c.prepare_cached("SELECT audio_path,audio_place FROM calls WHERE id=?1 AND audio_path IS NOT NULL")?;
        Ok(calls.iter().map(|id| q.query_row([id], |r| Ok((r.get(0)?, r.get(1)?))).optional()).collect::<rusqlite::Result<Vec<_>>>()?.into_iter().flatten().collect())
    }).await?;
    let store = crate::storage::store(app);
    let mut parts = vec![];
    for (path, place) in files {
        match store.read(&path, &place).await {
            Ok(data) => parts.push((path, data)),
            Err(e) => tracing::warn!("{path} can't be read for a link on Discord: {e:#}"),
        }
    }
    let kbps = app.cfg.get().storage.compress_kbps;
    let made = tokio::task::spawn_blocking(move || {
        if let [(path, data)] = &parts[..] && path.ends_with(".m4a") {
            return Ok(Some(data.clone()));
        }
        sm_storage::together(&parts).map(|pcm| sm_storage::m4a(&pcm, kbps).map(Bytes::from)).transpose()
    }).await.context("making the recording stopped")??;
    made.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "This recording isn't kept any more."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_fits_only_its_own_calls_and_key() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let key = Key::open(a.path()).unwrap();
        let link = key.link("https://x.test/", &[12, 13]).unwrap();
        let signed = link.strip_prefix("https://x.test/clip/12-13/").unwrap().strip_suffix(".m4a").unwrap().to_string();
        assert!(key.fits("12-13", &signed) && Key::open(a.path()).unwrap().fits("12-13", &signed), "also after a restart");
        assert!(!key.fits("12-14", &signed) && !key.fits("12-13", &signed[..30]) && !key.fits("12-13", "") && !Key::open(b.path()).unwrap().fits("12-13", &signed));
        assert!(key.link("", &[1]).is_none() && key.link("https://x.test", &[]).is_none());
    }
}
