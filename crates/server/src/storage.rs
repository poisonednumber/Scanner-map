//! Where audio is kept: trying the settings, how much there is, and moving it.

use crate::auth::{Admin, Setup};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::State;
use axum::{Json, Router, routing::{get, post}};
use serde_json::{Value, json};
use sm_core::config::{Config, Storage};
use sm_core::now_ms;
use sm_storage::{Store, Usage};

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/test/storage", post(test)).route("/api/storage", get(usage)).route("/api/storage/move", post(start))
}

pub(crate) fn store(app: &App) -> Store {
    Store::of(&app.cfg, &app.db)
}

/// As every other test: the setup may use it before there's an admin.
async fn test(State(app): S, _: Setup, Json(s): Json<Storage>) -> ApiResult<Value> {
    let c = Config { storage: s, ..Default::default() }.unmasked(&app.cfg.get());
    crate::settings::outcome(store(&app).test(&c.storage)).await
}

async fn usage(State(app): S, _: Admin) -> ApiResult<Usage> {
    Ok(Json(store(&app).usage(now_ms()).await?))
}

async fn start(State(app): S, _: Admin) -> ApiResult<Value> {
    store(&app).start_move(app.bus.clone()).await.map_err(|e| ApiError::bad(format!("{e:#}")))?;
    Ok(Json(json!({})))
}
