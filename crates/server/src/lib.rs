//! HTTP, web socket, sign-in and updates. See docs/API.md for every route.

mod accuracy;
pub mod air;
mod assets;
mod auth;
pub mod checkup;
pub mod moving;
pub mod clip;
mod edit;
mod error;
mod explore;
pub mod import;
mod live;
pub mod problems;
mod purge;
mod offline;
mod old;
pub mod push;
pub mod plates;
mod read;
mod reception;
pub mod recorders;
mod remote;
mod settings;
mod setup;
mod share;
mod state;
pub mod status;
mod storage;
pub mod training;
pub mod update;
mod upload;
mod users;

pub use auth::{hash_from_v2, hash_key, hash_password};
pub use error::{ApiError, ApiResult};
pub use state::{App, AppInner, Hub, LogLine, LogStore, QueueStats, SourceView, Submitted};

use anyhow::{Context, Result};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::{Router, routing::get};
use std::net::SocketAddr;
use tokio_util::sync::CancellationToken;

const JSON_LIMIT: usize = 4 * 1024 * 1024;

pub fn router(app: App) -> Router {
    let api = Router::new()
        .merge(read::routes())
        .merge(live::routes())
        .merge(air::routes())
        .merge(recorders::routes())
        .merge(moving::routes())
        .merge(auth::routes())
        .merge(users::routes())
        .merge(checkup::routes())
        .merge(edit::routes())
        .merge(explore::routes())
        .merge(problems::routes())
        .merge(offline::routes())
        .merge(plates::routes())
        .merge(purge::routes())
        .merge(push::routes())
        .merge(share::routes())
        .merge(clip::routes())
        .merge(remote::routes())
        .merge(settings::routes())
        .merge(setup::routes())
        .merge(status::routes())
        .merge(storage::routes())
        .merge(update::routes())
        .layer(DefaultBodyLimit::max(JSON_LIMIT))
        .merge(import::routes())
        .merge(training::routes())
        .layer(middleware::from_fn(same_site_only));
    uploads(app.clone())
        .merge(api.with_state(app))
        // Uploads take POST on this address, so the page has to be named too.
        .route("/", axum::routing::get(assets::serve))
        .fallback(assets::serve)
        .layer(middleware::from_fn(security_headers))
}

/// Only what recorders need, for the extra upload ports.
fn uploads(app: App) -> Router {
    upload::routes().route("/healthz", get(|| async { "ok" })).with_state(app)
}

/// Browsers can't add a custom header to a cross-site request without asking first,
/// so requiring one keeps other sites from acting with a visitor's cookie.
async fn same_site_only(req: Request, next: Next) -> Response {
    let changes = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if changes && !req.headers().contains_key("x-scanner-map") {
        return ApiError::new(StatusCode::FORBIDDEN, "This request needs the x-scanner-map header.").into_response();
    }
    next.run(req).await
}

async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    let set = |h: &mut axum::http::HeaderMap, k: &'static str, v: &'static str| { h.entry(k).or_insert(HeaderValue::from_static(v)); };
    set(h, "x-content-type-options", "nosniff");
    set(h, "referrer-policy", "strict-origin-when-cross-origin");
    set(h, "x-frame-options", "SAMEORIGIN");
    // Live streams come from whatever address the admin adds.
    // Map styles, tiles and glyphs may come from any https host the admin picks.
    set(h, "content-security-policy", "default-src 'self'; script-src 'self'; worker-src 'self' blob:; style-src 'self' 'unsafe-inline'; \
        img-src 'self' data: blob: https:; media-src 'self' blob: https: http:; font-src 'self' data:; connect-src 'self' https:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'");
    res
}

/// Serves until `stop`. Fails at once, with a useful message, when the main port is taken.
pub async fn serve(app: App, stop: CancellationToken) -> Result<()> {
    let web = app.cfg.get().web.clone();
    let listen = |port: u16| {
        let bind = web.bind.clone();
        async move { tokio::net::TcpListener::bind((bind.as_str(), port)).await }
    };
    let main = listen(web.port).await.with_context(|| format!("port {} is in use by another program; choose another with --port", web.port))?;
    for port in web.upload_ports.iter().copied().filter(|p| *p != web.port) {
        match listen(port).await {
            Ok(l) => {
                let (r, stop) = (uploads(app.clone()), stop.clone());
                tokio::spawn(async move { axum::serve(l, r).with_graceful_shutdown(stop.cancelled_owned()).await });
            }
            Err(e) => tracing::warn!("Upload port {port} isn't available: {e}"),
        }
    }
    let service = router(app).into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(main, service).with_graceful_shutdown(stop.clone().cancelled_owned());
    // Open web sockets would hold a graceful stop forever.
    tokio::select! {
        r = async { server.await } => r?,
        () = async { stop.cancelled().await; tokio::time::sleep(std::time::Duration::from_secs(3)).await } => {}
    }
    Ok(())
}

pub(crate) type S = State<App>;
