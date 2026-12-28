//! The background map kept on this computer, and saving it. See [`sm_geo::offline`].

use crate::auth::{Admin, Setup, Viewer};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use sm_geo::offline::{Status, is_packed};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/map/offline", get(status).post(save).delete(delete))
        .route("/api/map/offline/{*path}", get(piece))
}

async fn status(State(app): S, _: Setup) -> ApiResult<Status> {
    Ok(Json(tokio::task::spawn_blocking(move || app.geo.offline().status(&app.geo.cover())).await.map_err(anyhow::Error::from)??))
}

/// One download, in the background; progress goes out as the "map" job. The map service wants each one started by a person,
/// so nothing else may call this.
async fn save(State(app): S, _: Setup) -> ApiResult<Value> {
    if app.cfg.get().site.counties.is_empty() {
        return Err(ApiError::bad("Choose the counties to cover first."));
    }
    if app.geo.offline().is_running() {
        return Err(ApiError::bad("The map is already being saved."));
    }
    tokio::spawn(async move {
        if let Err(e) = app.geo.save_map().await {
            tracing::warn!("Couldn't save the map: {e:#}");
        }
    });
    Ok(Json(json!({})))
}

async fn delete(State(app): S, _: Admin) -> ApiResult<Value> {
    if app.geo.offline().is_running() {
        return Err(ApiError::bad("The map is being saved right now. Try again when it's done."));
    }
    tokio::task::spawn_blocking(move || app.geo.offline().delete()).await.map_err(anyhow::Error::from)??;
    Ok(Json(json!({})))
}

/// One tile, style, symbol sheet or set of letters, by its address on the map server.
async fn piece(State(app): S, _: Viewer, Path(path): Path<String>) -> Result<Response, ApiError> {
    let kind = match path.rsplit_once('.').map(|(_, e)| e) { Some("pbf") => "application/x-protobuf", Some("png") => "image/png", _ => "application/json" };
    let data = tokio::task::spawn_blocking(move || app.geo.offline().piece(&path)).await.map_err(anyhow::Error::from)??.ok_or_else(|| ApiError::not_found("piece of the map"))?;
    let packed = is_packed(&data);
    let mut res = (StatusCode::OK, [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "private, max-age=3600")], data).into_response();
    if packed {
        res.headers_mut().insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("gzip"));
    }
    Ok(res)
}
