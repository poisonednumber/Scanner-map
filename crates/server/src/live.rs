//! The web socket: every event, as it happens.

use crate::auth::{Viewer, current};
use crate::{ApiError, App, S};
use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/ws", get(upgrade))
}

async fn upgrade(State(app): S, _: Viewer, headers: HeaderMap, ws: WebSocketUpgrade) -> Result<Response, ApiError> {
    // Browsers let any page open a socket here; only our own may.
    let text = |h: header::HeaderName| headers.get(h).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let (origin, host) = (text(header::ORIGIN), text(header::HOST));
    if !origin.is_empty() && origin.split_once("://").map(|(_, h)| h) != Some(host.as_str()) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Open the live feed from Scanner Map's own page."));
    }
    Ok(ws.on_upgrade(move |socket| run(app, headers, socket)))
}

async fn run(app: App, headers: HeaderMap, mut socket: WebSocket) {
    let mut events = app.bus.subscribe();
    let mut ping = tokio::time::interval(Duration::from_secs(25));
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(e) => {
                    let Ok(text) = serde_json::to_string(&e) else { continue };
                    if send(&mut socket, Message::Text(text.into())).await.is_err() { return }
                }
                // Too slow to keep up: closing makes the page reconnect and fetch everything afresh.
                Err(RecvError::Lagged(_) | RecvError::Closed) => return,
            },
            _ = ping.tick() => if !may_watch(&app, &headers).await || send(&mut socket, Message::Ping(Default::default())).await.is_err() { return },
            msg = socket.recv() => match msg { Some(Ok(Message::Close(_)) | Err(_)) | None => return, _ => {} },
            () = app.restart.cancelled() => return,
        }
    }
}

/// Someone signed out or removed in the meantime stops seeing things.
async fn may_watch(app: &App, headers: &HeaderMap) -> bool {
    app.cfg.get().web.access == "open" || matches!(current(app, headers).await, Ok(Some(_)))
}

async fn send(socket: &mut WebSocket, m: Message) -> Result<(), ()> {
    tokio::time::timeout(Duration::from_secs(10), socket.send(m)).await.map_err(drop)?.map_err(drop)
}
