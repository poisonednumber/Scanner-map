//! Corrections by hand.

use crate::auth::{Admin, Viewer};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, State};
use axum::{Json, Router, routing::{patch, post}};
use axum::http::StatusCode;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{Call, Event, GeoMethod, Placement, PlacementAlt, Service, TalkgroupRole, db, now_ms};
use sm_storage::examples::{Fix, Fixed};

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/calls/{id}/place", post(place).delete(unplace))
        .route("/api/calls/{id}/star", post(star))
        .route("/api/calls/{id}/transcript", post(transcript))
        .route("/api/calls/{id}/redo", post(redo))
        .route("/api/calls/{id}/incident", post(move_call))
        .route("/api/calls/{id}", axum::routing::delete(remove))
        .route("/api/incidents/{id}", post(incident))
        .route("/api/incidents/{id}/merge", post(merge))
        .route("/api/incidents/{id}/units", post(crew))
        .route("/api/talkgroups", patch(talkgroups))
        .route("/api/systems/{id}", patch(system))
        .route("/api/radios", patch(radio))
        .route("/api/units/{id}", patch(unit).delete(remove_unit))
}

/// Runs a change on one call, then tells everyone.
async fn change_call(app: &App, id: i64, f: impl FnOnce(&rusqlite::Transaction) -> anyhow::Result<()> + Send + 'static) -> ApiResult<Call> {
    let call = app.db.write_async(move |tx| {
        f(tx)?;
        db::call(tx, id)
    }).await?.ok_or_else(|| ApiError::not_found("call"))?;
    app.bus.send(Event::CallUpdated(Box::new(call.clone())));
    Ok(Json(call))
}

#[derive(Deserialize)]
struct Place {
    lat: f64,
    lon: f64,
    label: String,
    #[serde(default)]
    remember: bool,
}
async fn place(State(app): S, Admin(user): Admin, Path(id): Path<i64>, Json(p): Json<Place>) -> ApiResult<Call> {
    if !(-90.0..=90.0).contains(&p.lat) || !(-180.0..=180.0).contains(&p.lon) {
        return Err(ApiError::bad("That point isn't on the map."));
    }
    let label: String = p.label.trim().chars().take(200).collect();
    if p.remember {
        // Remember the words that were heard, so the same ones land here next time.
        if let Some((heard, area, _)) = heard(&app, id).await? {
            app.geo.remember_fix(&heard, &area, &PlacementAlt { lat: p.lat, lon: p.lon, label: label.clone(), confidence: 1.0 })?;
        }
    } else {
        forget(&app, id).await?;
    }
    let placement = Placement {
        lat: p.lat, lon: p.lon, label, confidence: 1.0, radius_m: 10.0, method: GeoMethod::Manual, provider: "manual".into(),
        reasons: vec![format!("Placed by {}", user.username)], alternatives: vec![],
    };
    let text = serde_json::to_string(&placement)?;
    let was = pin(&app, id).await?;
    let call = change_call(&app, id, move |tx| Ok(tx.execute("UPDATE calls SET lat=?1,lon=?2,placement=?3 WHERE id=?4", params![p.lat, p.lon, text, id]).map(drop)?)).await?;
    app.cad.pin_moved(id, was, &user.username).await?;
    Ok(call)
}
/// Where a call's pin is now.
async fn pin(app: &App, id: i64) -> anyhow::Result<Option<Placement>> {
    Ok(app.db.read_async(move |c| db::call(c, id)).await?.and_then(|c| c.placement))
}
/// The words a call's place was read from, its channel's area, and who placed it.
async fn heard(app: &App, id: i64) -> anyhow::Result<Option<(String, String, Option<String>)>> {
    let found: Option<(Option<String>, String, Option<String>)> = app.db.read_async(move |c| {
        Ok(c.query_row("SELECT json_extract(c.extraction,'$.locations[0].text'),COALESCE(t.area,''),json_extract(c.placement,'$.provider') FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE c.id=?1",
            [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?)
    }).await?;
    Ok(found.and_then(|(h, area, by)| Some((h.filter(|h| !h.trim().is_empty())?, area, by))))
}
/// A pin that an earlier correction put there and somebody moves or removes: that correction was wrong here.
async fn forget(app: &App, id: i64) -> anyhow::Result<()> {
    if let Some((heard, area, Some(by))) = heard(app, id).await? && by == "correction" {
        app.geo.forget_fix(&heard, &area)?;
    }
    Ok(())
}
async fn unplace(State(app): S, Admin(user): Admin, Path(id): Path<i64>) -> ApiResult<Call> {
    forget(&app, id).await?;
    let was = pin(&app, id).await?;
    let call = change_call(&app, id, move |tx| Ok(tx.execute("UPDATE calls SET lat=NULL,lon=NULL,placement=NULL,extraction=json_remove(extraction,'$.missed') WHERE id=?1", [id]).map(drop)?)).await?;
    app.cad.pin_moved(id, was, &user.username).await?;
    Ok(call)
}

#[derive(Deserialize)]
struct Star {
    on: bool,
}
async fn star(State(app): S, _: Admin, Path(id): Path<i64>, Json(s): Json<Star>) -> ApiResult<Call> {
    change_call(&app, id, move |tx| Ok(tx.execute("UPDATE calls SET starred=?1 WHERE id=?2", params![s.on, id]).map(drop)?)).await
}

#[derive(Deserialize)]
struct Text {
    text: String,
}
async fn transcript(State(app): S, Viewer(user): Viewer, Path(id): Path<i64>, Json(t): Json<Text>) -> ApiResult<Value> {
    let user = user.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "Sign in to do this."))?;
    let sure = user.role == "admin";
    let training = app.cfg.get().speech.training.clone();
    if !sure && !(training.enabled && training.who == "everyone") {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "Only an admin can do this."));
    }
    if app.db.read_async(move |c| db::call(c, id)).await?.is_none() {
        return Err(ApiError::not_found("call"));
    }
    let text = t.text.trim().chars().take(20_000).collect();
    let said = match app.hub.fix(Fix { call: id, text, who: user.username, source: "web", sure }).await? {
        Fixed::Saved => "saved",
        Fixed::Learned => "learned",
        Fixed::Waiting => "waiting",
        Fixed::Settled => return Err(ApiError::bad("An admin has checked this one already.")),
        Fixed::Full => return Err(ApiError::bad("This one can't be learned from: it's longer than half a minute, its recording is gone, or too many fixes are waiting for an admin.")),
    };
    Ok(Json(json!({ "said": said })))
}
async fn redo(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    app.hub.redo(id, false).await?;
    Ok(Json(json!({})))
}

async fn remove(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    let audio = app.db.write_async(move |tx| {
        let audio: Option<(String, String)> = tx.query_row("SELECT audio_path,audio_place FROM calls WHERE id=?1 AND audio_path IS NOT NULL", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        tx.execute("DELETE FROM calls WHERE id=?1", [id])?;
        // Whoever deletes one call by hand wants all of it gone.
        tx.execute("DELETE FROM training WHERE call_id=?1", [id])?;
        Ok(audio)
    }).await?;
    if let Some((path, place)) = audio {
        crate::storage::store(&app).delete(&path, &place)?;
    }
    app.bus.send(Event::CallRemoved { id });
    Ok(Json(json!({})))
}

/// Where a typed address is, when the map is sure enough of it. The old pin only decides between equals.
async fn find(app: &App, said: &str, old: Option<Placement>) -> Option<(f64, f64)> {
    let q = sm_geo::GeoQuery {
        mention: sm_core::LocationMention { text: said.into(), ..Default::default() },
        near: old.iter().map(|p| (p.lat, p.lon, 0.5)).collect(),
        ..Default::default()
    };
    match app.geo.resolve(&q).await {
        Ok(p) => p.filter(|p| p.confidence >= app.cfg.get().geo.min_confidence).map(|p| (p.lat, p.lon)),
        Err(e) => {
            tracing::warn!("looking up a typed address: {e:#}");
            None
        }
    }
}
async fn incident(State(app): S, Admin(user): Admin, Path(id): Path<i64>, Json(mut e): Json<sm_cad::IncidentEdit>) -> ApiResult<sm_core::Incident> {
    // A corrected address moves the pin, not only the words.
    if let Some(said) = e.address.clone().filter(|a| e.lat.is_none() && e.lon.is_none() && !a.trim().is_empty() && a.chars().count() <= 200) {
        let old = app.db.read_async(move |c| db::incident(c, id)).await?.and_then(|i| i.placement);
        (e.lat, e.lon) = find(&app, said.trim(), old).await.unzip();
    }
    app.cad.edit(id, e, &user.username).await.map(Json).map_err(|e| ApiError::bad(format!("{e:#}")))
}
async fn crew(State(app): S, Admin(user): Admin, Path(id): Path<i64>, Json(e): Json<sm_cad::CrewEdit>) -> ApiResult<sm_core::Incident> {
    app.cad.crew(id, e, &user.username).await.map(Json).map_err(|e| ApiError::bad(format!("{e:#}")))
}
#[derive(Deserialize)]
struct Merge {
    into: i64,
}
async fn merge(State(app): S, Admin(user): Admin, Path(id): Path<i64>, Json(m): Json<Merge>) -> ApiResult<sm_core::Incident> {
    app.cad.merge(id, m.into, &user.username).await.map(Json).map_err(|e| ApiError::bad(format!("{e:#}")))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MoveCall {
    incident_id: Option<i64>,
}
async fn move_call(State(app): S, Admin(user): Admin, Path(id): Path<i64>, Json(m): Json<MoveCall>) -> ApiResult<Value> {
    app.cad.move_call(id, m.incident_id, &user.username).await.map_err(|e| ApiError::bad(format!("{e:#}")))?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TgKey {
    system_id: i64,
    tgid: i64,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct TgSet {
    label: Option<String>,
    name: Option<String>,
    service: Option<Service>,
    role: Option<TalkgroupRole>,
    area: Option<String>,
    transcribe: Option<bool>,
    map: Option<bool>,
    cad: Option<bool>,
    muted: Option<bool>,
}
#[derive(Deserialize)]
struct TgChange {
    items: Vec<TgKey>,
    set: TgSet,
}
async fn talkgroups(State(app): S, _: Admin, Json(t): Json<TgChange>) -> ApiResult<Value> {
    let n = app.db.write_async(move |tx| {
        let s = &t.set;
        let named = s.label.is_some() || s.name.is_some() || s.service.is_some() || s.role.is_some() || s.area.is_some();
        let mut q = tx.prepare("UPDATE talkgroups SET label=COALESCE(?1,label),name=COALESCE(?2,name),service=COALESCE(?3,service),role=COALESCE(?4,role),area=COALESCE(?5,area),
            transcribe=COALESCE(?6,transcribe),map=COALESCE(?7,map),cad=COALESCE(?8,cad),muted=COALESCE(?9,muted),origin=CASE WHEN ?10 THEN 'user' ELSE origin END WHERE system_id=?11 AND tgid=?12")?;
        let mut n = 0;
        for i in &t.items {
            n += q.execute(params![s.label, s.name, s.service.map(Service::as_str), s.role.map(TalkgroupRole::as_str), s.area, s.transcribe, s.map, s.cad, s.muted, named, i.system_id, i.tgid])?;
        }
        Ok(n)
    }).await?;
    Ok(Json(json!({ "updated": n })))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}
async fn system(State(app): S, _: Admin, Path(id): Path<i64>, Json(n): Json<Name>) -> ApiResult<Value> {
    let name = n.name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad("Give the system a name."));
    }
    app.db.write_async(move |tx| Ok(tx.execute("UPDATE systems SET name=?1 WHERE id=?2", params![name, id])?)).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Radio {
    system_id: i64,
    radio_id: i64,
    alias: String,
}
async fn radio(State(app): S, _: Admin, Json(r): Json<Radio>) -> ApiResult<Value> {
    app.db.write_async(move |tx| {
        let alias = Some(r.alias.trim()).filter(|a| !a.is_empty());
        // The old link to a unit was made under the old name.
        tx.execute("INSERT INTO radios(system_id,radio_id,alias,origin,last_heard_at) VALUES(?1,?2,?3,'user',?4)
            ON CONFLICT DO UPDATE SET alias=excluded.alias,origin='user',unit_id=NULL,unit_confidence=NULL", params![r.system_id, r.radio_id, alias, now_ms()])?;
        Ok(())
    }).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct UnitChange {
    name: Option<String>,
    service: Option<Service>,
}
/// For names that were misheard. One that is said again comes back.
async fn remove_unit(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    let touched = app.db.write_async(move |tx| {
        let on: Vec<i64> = tx.prepare("SELECT incident_id FROM incident_units WHERE unit_id=?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if tx.execute("DELETE FROM units WHERE id=?1", [id])? == 0 {
            return Ok(None);
        }
        let mut incidents = vec![];
        for i in on {
            incidents.extend(db::incident(tx, i)?);
        }
        Ok(Some(incidents))
    }).await?.ok_or_else(|| ApiError::not_found("unit"))?;
    app.bus.send(Event::UnitRemoved { id });
    for i in touched {
        app.bus.send(Event::IncidentUpdated(Box::new(i)));
    }
    Ok(Json(json!({})))
}
async fn unit(State(app): S, _: Admin, Path(id): Path<i64>, Json(u): Json<UnitChange>) -> ApiResult<sm_core::Unit> {
    let unit = app.db.write_async(move |tx| {
        let name = u.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        tx.execute("UPDATE units SET name=COALESCE(?1,name),service=COALESCE(?2,service) WHERE id=?3", params![name, u.service.map(Service::as_str), id])?;
        db::unit(tx, id)
    }).await?.ok_or_else(|| ApiError::not_found("unit"))?;
    app.bus.send(Event::UnitUpdated(Box::new(unit.clone())));
    Ok(Json(unit))
}
