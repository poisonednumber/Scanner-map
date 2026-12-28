//! Choosing how Scanner Map is reached from outside.

use crate::auth::{Setup, needs_admin};
use crate::{ApiError, ApiResult, App, S};
use axum::{Json, Router, extract::State, routing::get};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const WAYS: [&str; 4] = ["off", "cloudflare", "quick", "tailscale"];

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/remote", get(state).post(choose))
}

async fn state(State(app): S, _: Setup) -> ApiResult<Value> {
    let c = app.cfg.get();
    let (web, remote) = (&c.web, &c.remote);
    Ok(Json(json!({
        "status": app.remote.status(), "public": remote.public, "hasToken": !remote.token.is_empty(),
        "port": web.port, "home": crate::status::lan_address().map(|ip| format!("http://{ip}:{}", web.port)), "publicUrl": web.public_url, "signIn": web.access == "login",
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    way: String,
    /// The token, or the whole command it came in. Empty keeps the one from before.
    #[serde(default)]
    token: String,
    /// Tailscale: open to everybody, not just to one's own devices.
    #[serde(default)]
    public: bool,
    /// Whether strangers have to sign in. Set together with the rest, so nothing is open for a moment.
    #[serde(default)]
    sign_in: Option<bool>,
}

async fn choose(State(app): S, _: Setup, Json(new): Json<Choice>) -> ApiResult<Value> {
    if !WAYS.contains(&new.way.as_str()) {
        return Err(ApiError::bad("There's no such way to connect."));
    }
    if new.way != "off" && needs_admin(&app).await? {
        return Err(ApiError::bad("Make your account first, so nobody else can."));
    }
    let token = if new.token.trim().is_empty() { app.cfg.get().remote.token.clone() } else {
        sm_engine::tunnel_token(&new.token).ok_or_else(|| ApiError::bad("That isn't a tunnel token. Copy the whole command Cloudflare shows and paste it here."))?
    };
    if new.way == "cloudflare" && token.is_empty() {
        return Err(ApiError::bad("Paste the token of your tunnel first."));
    }
    let before = app.remote.status().url;
    app.cfg.update(|c| {
        // Links shouldn't lead to an address that is about to go away.
        if c.remote.way != new.way && before.as_ref() == Some(&c.web.public_url) {
            c.web.public_url.clear();
        }
        if let Some(sign_in) = new.sign_in {
            c.web.access = if sign_in { "login" } else { "open" }.into();
        }
        c.remote = sm_core::config::Remote { way: new.way, token, public: new.public };
    })?;
    app.bus.send(sm_core::Event::StatusChanged);
    Ok(Json(json!({ "ok": true })))
}
