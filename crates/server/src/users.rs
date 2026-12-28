//! Accounts and recorder keys.

use crate::auth::{Admin, hash_key, hash_password, random_token, valid_credentials};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, State};
use axum::{Json, Router, routing::{get, patch}};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::now_ms;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/users", get(list).post(create))
        .route("/api/users/{id}", patch(change).delete(remove))
        .route("/api/sessions", get(sessions))
        .route("/api/sessions/{id}", axum::routing::delete(end_session))
        .route("/api/keys", get(keys).post(new_key))
        .route("/api/keys/{id}", patch(set_key).delete(remove_key))
}

async fn list(State(app): S, _: Admin) -> ApiResult<Value> {
    let users = app.db.read_async(|c| {
        let mut q = c.prepare("SELECT id,username,role,created_at,last_login_at,(SELECT MAX(last_seen_at) FROM sessions s WHERE s.user_id=u.id) FROM users u ORDER BY username")?;
        Ok(q.query_map([], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "username": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?,
            "createdAt": r.get::<_, i64>(3)?, "lastLoginAt": r.get::<_, Option<i64>>(4)?, "lastSeenAt": r.get::<_, Option<i64>>(5)? })))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "users": users })))
}

/// Sessions are named by the start of their hash, which can't be turned back into the cookie.
const SESSION_ID: usize = 16;

async fn sessions(State(app): S, _: Admin, headers: axum::http::HeaderMap) -> ApiResult<Value> {
    let own = crate::auth::own_session(&headers).unwrap_or_default();
    let list = app.db.read_async(move |c| {
        let mut q = c.prepare("SELECT s.token_hash,u.username,COALESCE(s.user_agent,''),s.created_at,s.last_seen_at FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.expires_at>?1 ORDER BY s.last_seen_at DESC LIMIT 500")?;
        Ok(q.query_map([now_ms()], |r| {
            let hash: String = r.get(0)?;
            Ok(json!({ "id": &hash[..SESSION_ID.min(hash.len())], "username": r.get::<_, String>(1)?, "userAgent": r.get::<_, String>(2)?, "createdAt": r.get::<_, i64>(3)?, "lastSeenAt": r.get::<_, i64>(4)?, "current": hash == own }))
        })?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "sessions": list })))
}
async fn end_session(State(app): S, _: Admin, Path(id): Path<String>) -> ApiResult<Value> {
    if id.len() != SESSION_ID {
        return Err(ApiError::not_found("session"));
    }
    app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM sessions WHERE substr(token_hash,1,?2)=?1", params![id, SESSION_ID as i64])?)).await?;
    Ok(Json(json!({})))
}

fn valid_role(role: &str) -> Result<(), ApiError> {
    if matches!(role, "admin" | "viewer") { Ok(()) } else { Err(ApiError::bad("A role is admin or viewer.")) }
}

#[derive(Deserialize)]
struct NewUser {
    username: String,
    password: String,
    role: String,
}
async fn create(State(app): S, _: Admin, Json(u): Json<NewUser>) -> ApiResult<Value> {
    valid_credentials(&u.username, &u.password)?;
    valid_role(&u.role)?;
    let id = app.db.write_async(move |tx| {
        let taken: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE username=?1)", [u.username.trim()], |r| r.get(0))?;
        if taken {
            return Ok(None);
        }
        tx.execute("INSERT INTO users(username,password_hash,role,created_at) VALUES(?1,?2,?3,?4)", params![u.username.trim(), hash_password(&u.password)?, u.role, now_ms()])?;
        Ok(Some(tx.last_insert_rowid()))
    }).await?;
    id.map(|id| Json(json!({ "id": id }))).ok_or_else(|| ApiError::bad("That name is taken."))
}

#[derive(Deserialize)]
struct ChangeUser {
    password: Option<String>,
    role: Option<String>,
}
async fn change(State(app): S, _: Admin, Path(id): Path<i64>, Json(u): Json<ChangeUser>) -> ApiResult<Value> {
    if let Some(p) = &u.password {
        valid_credentials("x", p)?;
    }
    if let Some(r) = &u.role {
        valid_role(r)?;
    }
    let ok = app.db.write_async(move |tx| {
        if u.role.as_deref().is_some_and(|r| r != "admin") && is_last_admin(tx, id)? {
            return Ok(false);
        }
        if let Some(p) = u.password {
            tx.execute("UPDATE users SET password_hash=?1 WHERE id=?2", params![hash_password(&p)?, id])?;
            tx.execute("DELETE FROM sessions WHERE user_id=?1", [id])?;
        }
        if let Some(role) = u.role {
            tx.execute("UPDATE users SET role=?1 WHERE id=?2", params![role, id])?;
        }
        Ok(true)
    }).await?;
    if ok { Ok(Json(json!({}))) } else { Err(ApiError::bad("There has to be at least one admin.")) }
}
async fn remove(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    let ok = app.db.write_async(move |tx| {
        if is_last_admin(tx, id)? {
            return Ok(false);
        }
        tx.execute("DELETE FROM users WHERE id=?1", [id])?;
        Ok(true)
    }).await?;
    if ok { Ok(Json(json!({}))) } else { Err(ApiError::bad("There has to be at least one admin.")) }
}
fn is_last_admin(c: &rusqlite::Connection, id: i64) -> anyhow::Result<bool> {
    Ok(c.query_row("SELECT (SELECT role FROM users WHERE id=?1) IS 'admin' AND (SELECT COUNT(*) FROM users WHERE role='admin')=1", [id], |r| r.get(0))?)
}

async fn keys(State(app): S, _: Admin) -> ApiResult<Value> {
    let keys = app.db.read_async(|c| {
        let mut q = c.prepare("SELECT id,name,hint,enabled,created_at,last_used_at,last_kind FROM api_keys ORDER BY id")?;
        Ok(q.query_map([], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "hint": r.get::<_, String>(2)?, "enabled": r.get::<_, bool>(3)?,
            "createdAt": r.get::<_, i64>(4)?, "lastUsedAt": r.get::<_, Option<i64>>(5)?, "lastKind": r.get::<_, Option<String>>(6)? })))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "keys": keys })))
}

#[derive(Deserialize)]
struct NewKey {
    name: String,
}
async fn new_key(State(app): S, _: Admin, Json(k): Json<NewKey>) -> ApiResult<Value> {
    let name: String = if k.name.trim().is_empty() { "Recorder".into() } else { k.name.trim().chars().take(60).collect() };
    // Short enough to type into a recorder by hand; 96 random bits is plenty.
    let key: String = random_token("sm-").chars().take(27).collect();
    let (hash, hint, stored) = (hash_key(&key), key[key.len() - 4..].to_string(), name.clone());
    let id = app.db.write_async(move |tx| {
        tx.execute("INSERT INTO api_keys(name,key_hash,hint,created_at) VALUES(?1,?2,?3,?4)", params![stored, hash, hint, now_ms()])?;
        Ok(tx.last_insert_rowid())
    }).await?;
    Ok(Json(json!({ "id": id, "name": name, "key": key })))
}

#[derive(Deserialize)]
struct SetKey {
    enabled: bool,
}
async fn set_key(State(app): S, _: Admin, Path(id): Path<i64>, Json(k): Json<SetKey>) -> ApiResult<Value> {
    app.db.write_async(move |tx| Ok(tx.execute("UPDATE api_keys SET enabled=?1 WHERE id=?2", params![k.enabled, id])?)).await?;
    Ok(Json(json!({})))
}
async fn remove_key(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM api_keys WHERE id=?1", [id])?)).await?;
    Ok(Json(json!({})))
}
