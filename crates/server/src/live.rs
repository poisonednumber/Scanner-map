//! The web socket: every event, as it happens. `?for=app` gets only what a phone alerts about.

use crate::auth::{Viewer, current};
use crate::{ApiError, App, S};
use axum::Router;
use axum::extract::{Query, State};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use serde::Deserialize;
use sm_core::{Event, Priority};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// A phone in a pocket is woken by every message, so it gets fewer of them. Proxies drop a line that is silent for 100 seconds.
const APP_BEAT_S: u64 = 75;
const PING_S: u64 = 25;

#[derive(Deserialize)]
struct Feed {
    #[serde(default, rename = "for")]
    reader: String,
}

/// What an incident was last sent as: only a change in these matters to somebody who isn't looking.
type Told = (Priority, String, Option<(i64, i64)>, bool);
/// Leaves out what a phone in a pocket has no use for.
#[derive(Default)]
struct Pocket(HashMap<i64, Told>);
impl Pocket {
    fn wants(&mut self, e: &Event) -> bool {
        match e {
            Event::Alert(_) => true,
            Event::IncidentUpdated(i) => {
                // To about ten metres.
                let place = i.placement.as_ref().map(|p| ((p.lat * 1e4).round() as i64, (p.lon * 1e4).round() as i64));
                let now = (i.priority, i.incident_type.clone(), place, i.closed_at.is_some());
                if now.3 {
                    self.0.remove(&i.id);
                    return true;
                }
                self.0.insert(i.id, now.clone()) != Some(now)
            }
            Event::IncidentRemoved { id } => {
                self.0.remove(id);
                true
            }
            _ => false,
        }
    }
}

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/ws", get(upgrade))
}

async fn upgrade(State(app): S, _: Viewer, Query(feed): Query<Feed>, headers: HeaderMap, ws: WebSocketUpgrade) -> Result<Response, ApiError> {
    own_page(&headers)?;
    Ok(ws.on_upgrade(move |socket| run(app, headers, socket, feed.reader == "app")))
}

/// Browsers let any page open a socket here; only our own may.
pub(crate) fn own_page(headers: &HeaderMap) -> Result<(), ApiError> {
    let text = |h: header::HeaderName| headers.get(h).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let (origin, host) = (text(header::ORIGIN), text(header::HOST));
    if !origin.is_empty() && origin.split_once("://").map(|(_, h)| h) != Some(host.as_str()) {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Open the live feed from Scanner Map's own page."));
    }
    Ok(())
}

async fn run(app: App, headers: HeaderMap, mut socket: WebSocket, for_app: bool) {
    let mut events = app.bus.subscribe();
    // Who is talking changes all the time, so only a page that shows it is told.
    let mut air = false;
    let mut pocket = for_app.then(Pocket::default);
    let mut ping = tokio::time::interval(Duration::from_secs(if for_app { APP_BEAT_S } else { PING_S }));
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Ok(e) => {
                    if !air && matches!(e, Event::OnAir(_)) { continue }
                    if pocket.as_mut().is_some_and(|p| !p.wants(&e)) { continue }
                    let Ok(text) = serde_json::to_string(&e) else { continue };
                    if send(&mut socket, Message::Text(text.into())).await.is_err() { return }
                }
                // Too slow to keep up: closing makes the page reconnect and fetch everything afresh.
                Err(RecvError::Lagged(_) | RecvError::Closed) => return,
            },
            _ = ping.tick() => {
                // The app can't see pings, and has to know that the line still works.
                let beat = if for_app { Message::Text(r#"{"type":"beat"}"#.into()) } else { Message::Ping(Default::default()) };
                if !may_watch(&app, &headers).await || send(&mut socket, beat).await.is_err() { return }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(Message::Text(t))) if t.as_str() == "on-air" => {
                    air = true;
                    let Ok(text) = serde_json::to_string(&Event::OnAir(Box::new(app.on_air.now()))) else { continue };
                    if send(&mut socket, Message::Text(text.into())).await.is_err() { return }
                }
                Some(Ok(Message::Text(t))) if t.as_str() == "on-air off" => air = false,
                _ => {}
            },
            () = app.restart.cancelled() => return,
        }
    }
}

/// Someone signed out or removed in the meantime stops seeing things.
pub(crate) async fn may_watch(app: &App, headers: &HeaderMap) -> bool {
    app.cfg.get().web.access == "open" || matches!(current(app, headers).await, Ok(Some(_)))
}

pub(crate) async fn send(socket: &mut WebSocket, m: Message) -> Result<(), ()> {
    tokio::time::timeout(Duration::from_secs(10), socket.send(m)).await.map_err(drop)?.map_err(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{Incident, Placement};

    fn incident(change: impl FnOnce(&mut Incident)) -> Event {
        let mut i = Incident { id: 7, incident_type: "Crash".into(), priority: Priority::P2, ..Default::default() };
        change(&mut i);
        Event::IncidentUpdated(Box::new(i))
    }

    #[test]
    fn a_phone_hears_of_an_incident_only_when_something_that_matters_changed() {
        let mut p = Pocket::default();
        assert!(p.wants(&incident(|_| {})), "new");
        assert!(!p.wants(&incident(|i| i.call_count = 9)), "only another call");
        assert!(p.wants(&incident(|i| i.placement = Some(Placement { lat: 39.1, lon: -77.1, ..Default::default() }))), "now has a place");
        assert!(!p.wants(&incident(|i| i.placement = Some(Placement { lat: 39.100_001, lon: -77.1, ..Default::default() }))), "the same place");
        assert!(p.wants(&incident(|i| i.priority = Priority::P1)), "more serious");
        assert!(p.wants(&incident(|i| i.closed_at = Some(1))), "over");
        assert!(p.0.is_empty(), "nothing is kept about what is over");
    }

    #[test]
    fn a_phone_gets_alerts_but_not_every_call() {
        let mut p = Pocket::default();
        assert!(p.wants(&Event::Alert(Default::default())));
        assert!(!p.wants(&Event::CallAdded(Default::default())));
        assert!(!p.wants(&Event::StatusChanged));
    }
}
