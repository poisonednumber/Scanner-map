//! Who is asking. Sessions are random tokens in an HttpOnly cookie, stored hashed.

use crate::{ApiError, ApiResult, App, S};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::{HeaderMap, StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::{get, post}};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sm_core::now_ms;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use tokio::sync::Semaphore;

const COOKIE: &str = "sm_session";
const DAY_MS: i64 = 86_400_000;
pub(crate) const MIN_PASSWORD: usize = 8;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/session", get(session)).route("/api/login", post(login)).route("/api/logout", post(logout)).route("/api/password", post(password))
}

#[derive(Debug, Clone, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub role: String,
}

/// May look at things. Nobody in particular when viewing is open to all.
pub struct Viewer(pub Option<User>);
/// Signed in, even where viewing is open to all.
pub struct Member;
/// May change things.
pub struct Admin(pub User);
/// An admin, or whoever is setting this up for the first time with the setup code.
pub struct Setup(pub Option<User>);

impl FromRequestParts<App> for Viewer {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        let user = current(app, &parts.headers).await?;
        if user.is_none() && app.cfg.get().web.access != "open" {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Sign in to see this."));
        }
        Ok(Self(user))
    }
}
impl FromRequestParts<App> for Member {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        current(app, &parts.headers).await?.map(|_| Self).ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Sign in to look up license plates."))
    }
}
impl FromRequestParts<App> for Admin {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        match current(app, &parts.headers).await? {
            Some(u) if u.role == "admin" => Ok(Self(u)),
            Some(_) => Err(ApiError::new(StatusCode::FORBIDDEN, "Only an admin can do this.")),
            None => Err(ApiError::new(StatusCode::UNAUTHORIZED, "Sign in as an admin to do this.")),
        }
    }
}
impl FromRequestParts<App> for Setup {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, ApiError> {
        if needs_admin(app).await? {
            if may_set_up(app, parts) {
                return Ok(Self(None));
            }
            return Err(ApiError::new(StatusCode::FORBIDDEN, "Enter the setup code first. It's in the window where Scanner Map runs, and in setup-code.txt in its data folder."));
        }
        Admin::from_request_parts(parts, app).await.map(|a| Self(Some(a.0)))
    }
}

/// Always by code, even on this very computer: behind some proxies strangers seem to connect from here too.
/// The page Scanner Map opens by itself brings the code along.
fn may_set_up(app: &App, parts: &Parts) -> bool {
    let given = parts.headers.get("x-setup-code").and_then(|h| h.to_str().ok()).unwrap_or_default();
    !given.is_empty() && app.throttle.allow("setup-code", 20) && same(given.trim(), &app.setup_code)
}

/// Compares hashes, so timing says nothing about where they differ.
fn same(a: &str, b: &str) -> bool {
    Sha256::digest(a) == Sha256::digest(b)
}

pub(crate) async fn needs_admin(app: &App) -> Result<bool, ApiError> {
    Ok(app.db.read_async(|c| Ok(!c.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE role='admin')", [], |r| r.get::<_, bool>(0))?)).await?)
}

/// The caller's own session, by its stored hash.
pub(crate) fn own_session(headers: &HeaderMap) -> Option<String> {
    token(headers).map(|t| hash_key(&t))
}

fn token(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|h| h.to_str().ok()).flat_map(|h| h.split(';')).find_map(|p| {
        let (k, v) = p.trim().split_once('=')?;
        (k == COOKIE && !v.is_empty()).then(|| v.to_string())
    })
}

pub(crate) async fn current(app: &App, headers: &HeaderMap) -> Result<Option<User>, ApiError> {
    let Some(token) = token(headers) else { return Ok(None) };
    let hash = hash_key(&token);
    let found = app.db.read_async({
        let hash = hash.clone();
        move |c| {
            Ok(c.query_row(
                "SELECT u.id,u.username,u.role,s.last_seen_at FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=?1 AND s.expires_at>?2",
                params![hash, now_ms()],
                |r| Ok((User { id: r.get(0)?, username: r.get(1)?, role: r.get(2)? }, r.get::<_, i64>(3)?)),
            ).optional()?)
        }
    }).await?;
    let Some((user, seen)) = found else { return Ok(None) };
    if now_ms() - seen > 3_600_000 {
        let until = now_ms() + i64::from(app.cfg.get().web.session_days.max(1)) * DAY_MS;
        app.db.write_async(move |tx| Ok(tx.execute("UPDATE sessions SET last_seen_at=?1, expires_at=?2 WHERE token_hash=?3", params![now_ms(), until, hash])?)).await?;
    }
    Ok(Some(user))
}

/// SHA-256 is right for random keys; passwords use Argon2.
pub fn hash_key(key: &str) -> String {
    hex::encode(Sha256::digest(key.as_bytes()))
}
pub(crate) fn random_token(prefix: &str) -> String {
    format!("{prefix}{}", hex::encode(rand::random::<[u8; 32]>()))
}

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::encode_b64(&rand::random::<[u8; 16]>()).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(argon2::Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("{e}"))?.to_string())
}
/// How 2.0 kept a password. It's replaced by ours the first time that person signs in.
pub fn hash_from_v2(salt: &str, hash: &str) -> String {
    format!("{V2}{salt}${hash}")
}
const V2: &str = "$v2$";
/// PBKDF2 with SHA-512, 10,000 rounds and 64 bytes, which is exactly one block.
fn check_v2(password: &str, kept: &str) -> bool {
    use hmac::{Hmac, Mac};
    let Some((salt, want)) = kept.split_once('$').and_then(|(s, h)| Some((s, hex::decode(h).ok()?))) else { return false };
    let Ok(key) = Hmac::<sha2::Sha512>::new_from_slice(password.as_bytes()) else { return false };
    let round = |data: &[&[u8]]| { let mut m = key.clone(); data.iter().for_each(|d| m.update(d)); m.finalize().into_bytes() };
    let mut last = round(&[salt.as_bytes(), &[0, 0, 0, 1]]);
    let mut sum = last;
    for _ in 1..10_000 {
        last = round(&[&last]);
        sum.iter_mut().zip(&last).for_each(|(a, b)| *a ^= b);
    }
    want.len() == sum.len() && want.iter().zip(&sum).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}
fn check_password(password: &str, hash: &str) -> bool {
    if let Some(kept) = hash.strip_prefix(V2) {
        return check_v2(password, kept);
    }
    PasswordHash::new(hash).is_ok_and(|h| argon2::Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

pub(crate) fn valid_credentials(username: &str, password: &str) -> Result<(), ApiError> {
    if username.trim().is_empty() || username.len() > 64 {
        return Err(ApiError::bad("Choose a user name of up to 64 characters."));
    }
    if password.chars().count() < MIN_PASSWORD || password.len() > 512 {
        return Err(ApiError::bad(format!("Use a password of at least {MIN_PASSWORD} characters.")));
    }
    Ok(())
}

/// More different names than this in one minute is an attack.
const MAX_NAMES: usize = 20_000;

/// Counts attempts per name and minute.
#[derive(Default)]
pub struct Throttle(Mutex<(i64, HashMap<String, u32>)>);
impl Throttle {
    pub fn allow(&self, name: &str, per_minute: u32) -> bool {
        let minute = now_ms() / 60_000;
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if m.0 != minute {
            *m = (minute, HashMap::new());
        }
        if m.1.len() >= MAX_NAMES && !m.1.contains_key(name) {
            return false;
        }
        let n = m.1.entry(name.to_string()).or_default();
        *n += 1;
        *n <= per_minute
    }
}

/// Who is asking, for counting tries. A proxy on this computer says whom it speaks for: the last address in the list is
/// the one it saw itself. IPv6 homes get a whole network, so those count by network.
pub(crate) fn client(peer: SocketAddr, headers: &HeaderMap) -> String {
    let told = |h: &str| headers.get_all(h).iter().next_back().and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next()).and_then(|v| v.trim().parse::<IpAddr>().ok());
    let peer = peer.ip().to_canonical();
    let ip = if peer.is_loopback() { told("cf-connecting-ip").or_else(|| told("x-forwarded-for")).unwrap_or(peer) } else { peer };
    match ip.to_canonical() {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => a.segments()[..4].iter().map(|s| format!("{s:x}:")).collect(),
    }
}

fn cookie(headers: &HeaderMap, token: &str, max_age_s: i64) -> String {
    let https = headers.get("x-forwarded-proto").and_then(|h| h.to_str().ok()).is_some_and(|p| p.eq_ignore_ascii_case("https"));
    format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_s}{}", if https { "; Secure" } else { "" })
}

/// Starts a session and answers with the cookie.
pub(crate) async fn sign_in(app: &App, headers: &HeaderMap, user: User) -> Result<Response, ApiError> {
    let token = random_token("");
    let days = i64::from(app.cfg.get().web.session_days.max(1));
    let agent: String = headers.get(header::USER_AGENT).and_then(|h| h.to_str().ok()).unwrap_or_default().chars().take(200).collect();
    let (hash, uid, now) = (hash_key(&token), user.id, now_ms());
    app.db.write_async(move |tx| {
        tx.execute("DELETE FROM sessions WHERE expires_at<?1", [now])?;
        tx.execute("INSERT INTO sessions(token_hash,user_id,created_at,expires_at,last_seen_at,user_agent) VALUES(?1,?2,?3,?4,?3,?5)", params![hash, uid, now, now + days * DAY_MS, agent])?;
        tx.execute("UPDATE users SET last_login_at=?1 WHERE id=?2", params![now, uid])?;
        Ok(())
    }).await?;
    Ok(([(header::SET_COOKIE, cookie(headers, &token, days * 86_400))], Json(json!({ "user": user }))).into_response())
}

async fn session(State(app): S, req: Request) -> ApiResult<Value> {
    let (parts, _) = req.into_parts();
    let user = current(&app, &parts.headers).await?;
    let needs_admin = needs_admin(&app).await?;
    let cfg = app.cfg.get();
    // Says things about the old computer, so not for everybody.
    let moved = if user.as_ref().is_some_and(|u| u.role == "admin") || (needs_admin && may_set_up(&app, &parts)) { crate::moving::moved(app.cfg.data_dir()) } else { None };
    Ok(Json(json!({
        "moved": moved, "user": user, "access": cfg.web.access, "setupComplete": cfg.setup_complete, "needsAdmin": needs_admin && !app.demo,
        "setupAllowed": needs_admin && may_set_up(&app, &parts), "version": env!("CARGO_PKG_VERSION"), "demo": app.demo,
    })))
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

/// Each check takes 19 MB on purpose.
static CHECKS: Semaphore = Semaphore::const_new(4);

async fn login(State(app): S, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Json(l): Json<Login>) -> Result<Response, ApiError> {
    if l.username.len() > 64 || l.password.len() > 512 {
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "That name and password don't match."));
    }
    // By address first, so someone guessing doesn't keep the real owner out. The last limit is for guessing from many addresses.
    let (who, name) = (client(peer, &headers), l.username.trim().to_lowercase());
    if !app.throttle.allow(&format!("login:{who}"), 20) || !app.throttle.allow(&format!("login:{who}:{name}"), 8) || !app.throttle.allow(&format!("login:{name}"), 200) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait a minute, then try again."));
    }
    let _turn = CHECKS.acquire().await.map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "Busy; try again."))?;
    let found = app.db.read_async(move |c| {
        let row = c.query_row("SELECT id,username,role,password_hash FROM users WHERE username=?1", [l.username.trim()], |r| {
            Ok((User { id: r.get(0)?, username: r.get(1)?, role: r.get(2)? }, r.get::<_, String>(3)?))
        }).optional()?;
        // Hash either way, so the time taken doesn't tell which names exist.
        Ok(match row {
            Some((user, hash)) => match check_password(&l.password, &hash) {
                true => Some((user, if hash.starts_with(V2) { Some((hash, hash_password(&l.password)?)) } else { None })),
                false => None,
            },
            None => { hash_password(&l.password)?; None }
        })
    }).await?;
    if let Some((user, Some((old, new)))) = &found {
        let (id, old, new) = (user.id, old.clone(), new.clone());
        app.db.write_async(move |tx| Ok(tx.execute("UPDATE users SET password_hash=?1 WHERE id=?2 AND password_hash=?3", params![new, id, old])?)).await?;
    }
    match found.map(|f| f.0) {
        Some(user) => sign_in(&app, &headers, user).await,
        None => Err(ApiError::new(StatusCode::UNAUTHORIZED, "That name and password don't match.")),
    }
}

async fn logout(State(app): S, headers: HeaderMap) -> Result<Response, ApiError> {
    if let Some(hash) = token(&headers).map(|t| hash_key(&t)) {
        app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM sessions WHERE token_hash=?1", [hash])?)).await?;
    }
    Ok(([(header::SET_COOKIE, cookie(&headers, "", 0))], Json(json!({}))).into_response())
}

#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    next: String,
}
async fn password(State(app): S, headers: HeaderMap, Json(p): Json<ChangePassword>) -> ApiResult<Value> {
    let user = current(&app, &headers).await?.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Sign in first."))?;
    valid_credentials(&user.username, &p.next)?;
    if !app.throttle.allow(&format!("password:{}", user.id), 8) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait a minute, then try again."));
    }
    let keep = token(&headers).map(|t| hash_key(&t));
    let ok = app.db.write_async(move |tx| {
        let hash: String = tx.query_row("SELECT password_hash FROM users WHERE id=?1", [user.id], |r| r.get(0))?;
        if !check_password(&p.current, &hash) {
            return Ok(false);
        }
        tx.execute("UPDATE users SET password_hash=?1 WHERE id=?2", params![hash_password(&p.next)?, user.id])?;
        tx.execute("DELETE FROM sessions WHERE user_id=?1 AND token_hash IS NOT ?2", params![user.id, keep])?;
        Ok(true)
    }).await?;
    if ok { Ok(Json(json!({}))) } else { Err(ApiError::bad("The current password isn't right.")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_from_v2_still_open_the_door() {
        // Node: crypto.pbkdf2Sync('correct horse', '00ff', 10000, 64, 'sha512').toString('hex')
        let kept = hash_from_v2("00ff", "bcfd387e8166aece5e5603e84c550e00d47f0dad9107dc82d02f2986cdfe9dd3ddbfd14e8f61b45144e08bb9f30b8b8c444f51cf8752dc86f5c7d70c8da3f052");
        assert!(check_password("correct horse", &kept));
        assert!(!check_password("correct horsf", &kept) && !check_password("", &kept) && !check_password("x", &hash_from_v2("00ff", "")));
    }

    #[test]
    fn tries_are_counted_by_who_makes_them() {
        let mut h = HeaderMap::new();
        h.append("x-forwarded-for", "1.1.1.1, 8.8.8.8".parse().unwrap());
        let from = |peer: &str, h: &HeaderMap| client(peer.parse().unwrap(), h);
        assert_eq!(from("127.0.0.1:9", &h), "8.8.8.8", "what the proxy saw, not what the visitor claims");
        assert_eq!(from("9.9.9.9:9", &h), "9.9.9.9", "only a proxy on this computer is believed");
        h.insert("cf-connecting-ip", "2001:db8:1:2:3::4".parse().unwrap());
        assert_eq!(from("[::1]:9", &h), "2001:db8:1:2:");
        assert_eq!(from("127.0.0.1:9", &HeaderMap::new()), "127.0.0.1");
    }

    #[test]
    fn a_flood_of_names_doesnt_fill_the_memory() {
        let t = Throttle::default();
        assert!(t.allow("me", 1) && !t.allow("me", 1));
        let ok = (0..MAX_NAMES + 50).filter(|n| t.allow(&n.to_string(), 5)).count();
        assert!(ok <= MAX_NAMES, "{ok}");
    }
}
