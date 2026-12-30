//! What is on the air now, with our names for it, and listening to it as it is spoken.

use crate::auth::Viewer;
use crate::live::{may_watch, own_page, send};
use crate::{ApiError, ApiResult, App, S};
use anyhow::Result;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Json, Router, routing::get};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;
use sm_core::air::{Air, OnAir, Voice};
use sm_core::events::OnAirNow;
use sm_core::{Event, Service};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;

/// Recorders tell something new several times a second; nobody reads that fast.
const TELL_EVERY: Duration = Duration::from_millis(500);
/// After this much silence in a call another may be heard. People answer each other within it.
const GAP: Duration = Duration::from_millis(1500);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Two recorders notice a call within this time of each other.
const SAME_CALL_MS: i64 = 2000;
const CHECK_EVERY: Duration = Duration::from_secs(25);

#[derive(Default)]
pub struct Desk {
    now: Mutex<OnAirNow>,
    /// Channels heard so far: whose they are, and whether they are hidden.
    channels: Mutex<HashMap<(i64, i64), (Service, bool)>>,
}
fn open<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
impl Desk {
    pub(crate) fn now(&self) -> OnAirNow {
        open(&self.now).clone()
    }
}

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/on-air", get(now)).route("/api/ws/listen", get(upgrade))
}
async fn now(State(app): S, _: Viewer) -> ApiResult<OnAirNow> {
    Ok(Json(app.on_air.now()))
}

/// Keeps the picture current until the program ends.
pub fn start(app: App) {
    tokio::spawn(async move {
        loop {
            app.air.changed.notified().await;
            if let Err(e) = refresh(&app).await {
                tracing::warn!("What is on the air couldn't be named: {e:#}");
            }
            tokio::time::sleep(TELL_EVERY).await;
        }
    });
}

async fn refresh(app: &App) -> Result<()> {
    let (calls, systems) = app.air.now();
    let (now, ids, channels) = app.db.read_async(move |c| name(c, calls, systems)).await?;
    app.air.learn(ids);
    open(&app.on_air.channels).extend(channels);
    let mut held = open(&app.on_air.now);
    if *held != now {
        held.clone_from(&now);
        drop(held);
        app.bus.send(Event::OnAir(Box::new(now)));
    }
    Ok(())
}

type Named = (OnAirNow, HashMap<String, i64>, HashMap<(i64, i64), (Service, bool)>);
/// Our names for systems, channels and radios. Hidden channels are left out.
fn name(c: &rusqlite::Connection, calls: Vec<OnAir>, systems: BTreeSet<String>) -> Result<Named> {
    let (mut ids, mut names, mut channels) = (HashMap::new(), HashMap::new(), HashMap::new());
    for key in systems.into_iter().chain(calls.iter().map(|x| x.system_key.clone())) {
        if !ids.contains_key(&key) && let Some(id) = sm_core::db::known_system(c, &key)? {
            names.insert(id, c.query_row("SELECT name FROM systems WHERE id=?1", [id], |r| r.get::<_, String>(0))?);
            ids.insert(key, id);
        }
    }
    let mut channel = c.prepare_cached("SELECT label,service,muted FROM talkgroups WHERE system_id=?1 AND tgid=?2")?;
    let mut radio = c.prepare_cached("SELECT COALESCE(NULLIF(r.alias,''),u.name) FROM radios r LEFT JOIN units u ON u.id=r.unit_id WHERE r.system_id=?1 AND r.radio_id=?2")?;
    let mut out = vec![];
    for mut x in calls {
        x.system_id = ids.get(&x.system_key).copied();
        if let Some(id) = x.system_id {
            x.system_name.clone_from(&names[&id]);
            let known: Option<(String, String, bool)> = channel.query_row(params![id, x.tgid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
            if let Some((label, service, hidden)) = known {
                x.service = Service::parse(&service).unwrap_or_default();
                channels.insert((id, x.tgid), (x.service, hidden));
                if hidden {
                    continue;
                }
                if !label.is_empty() {
                    x.label = label;
                }
            }
            if let Some(name) = x.radio_id.map(|r| radio.query_row(params![id, r], |row| row.get::<_, Option<String>>(0)).optional()).transpose()?.flatten().flatten() {
                x.speaker = Some(name);
            }
        }
        if x.label.is_empty() {
            x.label = format!("Talkgroup {}", x.tgid);
        }
        out.push(x);
    }
    out.sort_by(|a, b| (a.started_at, &a.key).cmp(&(b.started_at, &b.key)));
    // Two recorders that hear one system tell of the same call twice.
    let mut seen: Vec<(i64, i64, i64)> = vec![];
    out.retain(|x| {
        let Some(id) = x.system_id else { return true };
        let again = seen.iter().any(|(s, t, at)| (*s, *t) == (id, x.tgid) && (x.started_at - at).abs() < SAME_CALL_MS);
        seen.push((id, x.tgid, x.started_at));
        !again
    });
    let live = ids.values().copied().collect::<BTreeSet<_>>().into_iter().collect();
    Ok((OnAirNow { calls: out, live }, ids, channels))
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Channel {
    system_id: i64,
    tgid: Option<i64>,
}
impl Channel {
    fn is(&self, system: i64, tgid: i64) -> bool {
        self.system_id == system && self.tgid.is_none_or(|t| t == tgid)
    }
}
/// What somebody wants to hear, the same choices as for finished calls.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Wish {
    hold: Option<Channel>,
    avoid: Vec<Channel>,
    only: Vec<Channel>,
    services: Vec<Service>,
    /// One call to leave out.
    skip: Option<String>,
}
impl Wish {
    fn takes(&self, system: i64, tgid: i64, service: Service) -> bool {
        if let Some(h) = &self.hold {
            return h.is(system, tgid);
        }
        if !self.only.is_empty() {
            return self.only.iter().any(|c| c.is(system, tgid));
        }
        (self.services.is_empty() || self.services.contains(&service)) && !self.avoid.iter().any(|c| c.is(system, tgid))
    }
}

/// One call at a time, like a scanner: it stays with a call until that falls silent.
#[derive(Default)]
struct Dial {
    wish: Wish,
    on: Option<(String, Instant)>,
}
impl Dial {
    /// Whether this is to be heard, and whether it is another call than before.
    fn hears(&mut self, v: &Voice, air: &Air, desk: &Desk) -> Option<bool> {
        let system = air.system_id(&v.system_key)?;
        let (service, hidden) = open(&desk.channels).get(&(system, v.tgid)).copied().unwrap_or_default();
        if hidden || self.wish.skip.as_ref() == Some(&v.key) || !self.wish.takes(system, v.tgid, service) {
            return None;
        }
        let same = match &self.on {
            Some((key, _)) if *key == v.key => true,
            Some((_, at)) if at.elapsed() < GAP => return None,
            _ => false,
        };
        self.on = Some((v.key.clone(), Instant::now()));
        Some(!same)
    }
    /// True once, when the call it was on fell silent.
    fn silent(&mut self) -> bool {
        self.on.take_if(|(_, at)| at.elapsed() >= GAP).is_some()
    }
}

async fn upgrade(State(app): S, _: Viewer, headers: HeaderMap, ws: WebSocketUpgrade) -> Result<Response, ApiError> {
    own_page(&headers)?;
    Ok(ws.on_upgrade(move |socket| run(app, headers, socket)))
}

async fn run(app: App, headers: HeaderMap, mut socket: WebSocket) {
    let air: Arc<Air> = app.air.clone();
    let mut ears = air.listen();
    let mut dial = Dial::default();
    // Nothing before the page has said what it wants.
    let mut ready = false;
    let mut look = tokio::time::interval(LOOK_EVERY);
    let mut check = tokio::time::interval(CHECK_EVERY);
    loop {
        let out = tokio::select! {
            voice = ears.voice.recv() => match voice {
                Ok(_) if !ready => continue,
                Ok(v) => {
                    let Some(new) = dial.hears(&v, &air, &app.on_air) else { continue };
                    if new {
                        let about = app.on_air.now().calls.into_iter().find(|c| c.key == v.key);
                        let told = json!({ "type": "call", "key": v.key, "systemId": air.system_id(&v.system_key), "tgid": v.tgid, "call": about });
                        if send(&mut socket, Message::Text(told.to_string().into())).await.is_err() { return }
                    }
                    Message::Binary(v.samples.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>().into())
                }
                // A slow line: carry on with what is said now.
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => return,
            },
            _ = look.tick() => {
                if !dial.silent() { continue }
                Message::Text(r#"{"type":"quiet"}"#.into())
            }
            _ = check.tick() => {
                if !may_watch(&app, &headers).await { return }
                Message::Ping(Default::default())
            }
            m = socket.recv() => match m {
                Some(Ok(Message::Text(t))) => {
                    let Ok(wish) = serde_json::from_str(&t) else { continue };
                    // A new wish counts right away, also in the middle of a call.
                    dial = Dial { wish, on: None };
                    ready = true;
                    continue
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                _ => continue,
            },
            () = app.restart.cancelled() => return,
        };
        if send(&mut socket, out).await.is_err() { return }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wish(v: serde_json::Value) -> Wish {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_wish_works_like_the_player() {
        let all = wish(json!({ "hold": null, "avoid": [{ "systemId": 1, "tgid": 5, "label": "x" }] }));
        assert!(all.takes(1, 6, Service::Fire) && !all.takes(1, 5, Service::Fire));
        assert!(wish(json!({ "hold": { "systemId": 1 }, "avoid": [{ "systemId": 1, "tgid": 5 }] })).takes(1, 5, Service::Fire));
        assert!(!wish(json!({ "services": ["fire"] })).takes(1, 5, Service::Police));
        assert!(!wish(json!({ "only": [{ "systemId": 1, "tgid": 5 }] })).takes(2, 5, Service::Police));
    }

    #[test]
    fn stays_with_one_call_until_it_is_silent_and_never_plays_a_hidden_one() {
        let (air, desk) = (Air::default(), Desk::default());
        air.learn([("north".to_string(), 1)].into());
        desk.channels.lock().unwrap().insert((1, 9), (Service::Fire, true));
        let say = |key: &str, tgid: i64| Voice { key: key.into(), system_key: "north".into(), tgid, samples: vec![0] };
        let mut dial = Dial::default();
        assert_eq!(dial.hears(&say("h", 9), &air, &desk), None);
        assert_eq!(dial.hears(&say("a", 5), &air, &desk), Some(true));
        assert_eq!((dial.hears(&say("b", 6), &air, &desk), dial.hears(&say("a", 5), &air, &desk)), (None, Some(false)));
        assert!(!dial.silent());
        dial.on = Some(("a".into(), Instant::now().checked_sub(GAP).unwrap()));
        assert_eq!(dial.hears(&say("b", 6), &air, &desk), Some(true));
        dial.on = Some(("b".into(), Instant::now().checked_sub(GAP).unwrap()));
        assert!(dial.silent() && !dial.silent());
    }

    #[test]
    fn calls_get_our_names_and_hidden_channels_stay_out() {
        let dir = tempfile::tempdir().unwrap();
        let db = sm_core::Db::open(&dir.path().join("t.db")).unwrap();
        db.write(|c| {
            c.execute_batch("INSERT INTO systems(id,key,name) VALUES(3,'north','North County');
                INSERT INTO talkgroups(system_id,tgid,label,service,muted) VALUES(3,1,'Fire Main','fire',0),(3,2,'Secret','police',1);
                INSERT INTO radios(system_id,radio_id,alias) VALUES(3,7,'E7');")?;
            Ok(())
        }).unwrap();
        let on = |system: &str, tgid: i64| OnAir { key: format!("k{tgid}"), system_key: system.into(), system_name: system.into(), tgid, radio_id: Some(7), ..Default::default() };
        let (now, ids, _) = db.read(|c| name(c, vec![on("North", 1), on("north", 1), on("North", 2), on("new", 4)], BTreeSet::new())).unwrap();
        assert_eq!(now.calls.iter().map(|c| (c.label.as_str(), c.system_name.as_str(), c.speaker.as_deref())).collect::<Vec<_>>(), [("Fire Main", "North County", Some("E7")), ("Talkgroup 4", "new", None)]);
        assert_eq!((now.live, ids["North"]), (vec![3], 3));
    }
}
