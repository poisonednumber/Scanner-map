//! Changes made by hand. What a person set stays set: those fields are locked for the rules.

use crate::board::Board;
use crate::place::metres;
use crate::{Cad, change, helper, matching, working};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::Deserialize;
use sm_core::{Call, Event, GeoMethod, Incident, IncidentStatus, Placement, Priority, db, now_ms};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IncidentEdit {
    pub incident_type: Option<String>,
    pub category: Option<String>,
    pub priority: Option<Priority>,
    pub status: Option<IncidentStatus>,
    pub address: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub summary: Option<String>,
    pub pinned: Option<bool>,
    pub close: Option<bool>,
    pub reopen: Option<bool>,
    /// Another incident that this one isn't the same as, whatever the AI thinks.
    pub not_same: Option<i64>,
}

/// Two pins this near each other were put there by the same words.
const SAME_PIN_M: f64 = 40.0;

fn is_same_pin(a: &Placement, b: &Placement) -> bool {
    metres((a.lat, a.lon), (b.lat, b.lon)) < SAME_PIN_M
}

fn text(s: Option<String>, max: usize, what: &str) -> Result<Option<String>> {
    let Some(s) = s.map(|s| s.trim().to_string()) else { return Ok(None) };
    ensure!(s.chars().count() <= max, "{what} is too long");
    Ok(Some(s))
}

impl Cad {
    pub async fn edit(&self, id: i64, e: IncidentEdit, by: &str) -> Result<Incident> {
        let by = by.to_string();
        let (incident, calls) = change(self, move |b| {
            let was = b.incident(id)?.placement;
            let moves = e.lat.is_some();
            let now = edit(b, id, e, &by, now_ms())?;
            let calls = if moves { follow(b, id, was.as_ref(), now.placement.as_ref())? } else { vec![] };
            Ok((now, calls))
        }).await?;
        self.tell(calls);
        Ok(incident)
    }

    /// Somebody moved a call's pin, or took it away. The incident it stood for goes with it, and so do
    /// the other calls that were put on the same wrong spot.
    pub async fn pin_moved(&self, call: i64, was: Option<Placement>, by: &str) -> Result<()> {
        let by = by.to_string();
        let calls = change(self, move |b| {
            let Some(c) = db::call(b.tx, call)? else { return Ok(vec![]) };
            let Some(id) = c.incident_id else { return Ok(vec![]) };
            let old = b.incident(id)?.placement;
            // A call about somewhere else, such as a hospital, says nothing about the scene.
            let is_its = old.as_ref().is_none_or(|o| was.as_ref().is_some_and(|w| is_same_pin(o, w)));
            if !is_its {
                return Ok(vec![]);
            }
            match &c.placement {
                Some(p) => { edit(b, id, IncidentEdit { lat: Some(p.lat), lon: Some(p.lon), address: Some(p.label.clone()), ..Default::default() }, &by, now_ms())?; }
                None if old.is_some() => unpin(b, id, &by, now_ms())?,
                None => {}
            }
            follow(b, id, was.as_ref(), c.placement.as_ref())
        }).await?;
        self.tell(calls);
        Ok(())
    }
    fn tell(&self, calls: Vec<Call>) {
        for c in calls {
            self.0.bus.send(Event::CallUpdated(Box::new(c)));
        }
    }

    /// Folds `from` into `into`: calls, units and history move over.
    pub async fn merge(&self, from: i64, into: i64, by: &str) -> Result<Incident> {
        let by = by.to_string();
        change(self, move |b| merge(b, from, into, &by, now_ms())).await
    }

    /// Puts a call with another incident, or with none.
    pub async fn move_call(&self, call: i64, to: Option<i64>, by: &str) -> Result<()> {
        let by = by.to_string();
        let moved = change(self, move |b| {
            let c = db::call(b.tx, call)?.context("that call doesn't exist any more")?;
            if c.incident_id == to {
                return Ok(c);
            }
            let now = now_ms();
            if let Some(to) = to {
                b.incident(to)?;
                b.tx.execute("UPDATE incidents SET updated_at=MAX(updated_at,?1) WHERE id=?2", params![c.started_at, to])?;
                b.note(to, now, "note", format!("{by} added a call from {}", c.tg_label), Some(call))?;
            }
            b.tx.execute("UPDATE calls SET incident_id=?1 WHERE id=?2", params![to, call])?;
            if let Some(old) = c.incident_id {
                b.note(old, now, "note", format!("{by} took out a call from {}", c.tg_label), Some(call))?;
            }
            db::call(b.tx, call)?.context("that call doesn't exist any more")
        }).await?;
        self.0.bus.send(Event::CallUpdated(Box::new(moved)));
        Ok(())
    }
}

/// Moves the incident's calls that had the old pin to the new one, or takes their pin away.
fn follow(b: &Board, id: i64, was: Option<&Placement>, to: Option<&Placement>) -> Result<Vec<Call>> {
    let Some(was) = was else { return Ok(vec![]) };
    let ids: Vec<i64> = b.tx.prepare_cached("SELECT id FROM calls WHERE incident_id=?1 AND placement IS NOT NULL")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut moved = vec![];
    for call in ids {
        let had = db::call(b.tx, call)?.and_then(|c| c.placement);
        if !had.is_some_and(|p| is_same_pin(&p, was)) {
            continue;
        }
        b.tx.execute("UPDATE calls SET lat=?1,lon=?2,placement=?3 WHERE id=?4", params![to.map(|p| p.lat), to.map(|p| p.lon), to.map(serde_json::to_string).transpose()?, call])?;
        moved.extend(db::call(b.tx, call)?);
    }
    Ok(moved)
}

fn unpin(b: &mut Board, id: i64, by: &str, now: i64) -> Result<()> {
    b.tx.execute("UPDATE incidents SET lat=NULL,lon=NULL,placement=NULL WHERE id=?1", [id])?;
    let mut m = matching::memory(b.tx, id)?;
    m.spot.point = None;
    b.remember(id, &m)?;
    b.note(id, now, "location", format!("{by} took the pin away"), None)
}

fn edit(b: &mut Board, id: i64, e: IncidentEdit, by: &str, now: i64) -> Result<Incident> {
    let old = b.incident(id)?;
    let mut locked = b.locked(id)?;
    let mut lock = |field: &str| if !locked.iter().any(|l| l == field) { locked.push(field.to_string()) };
    let set = |b: &Board, col: &str, v: &dyn rusqlite::ToSql| b.tx.execute(&format!("UPDATE incidents SET {col}=?1 WHERE id=?2"), params![v, id]);
    let mut did = vec![];

    if let Some(t) = text(e.incident_type, 80, "The type")? {
        ensure!(!t.is_empty(), "The type can't be empty");
        set(b, "incident_type", &t)?;
        lock("incidentType");
        did.push(format!("type to {t}"));
    }
    if let Some(c) = e.category {
        ensure!(sm_core::CATEGORIES.contains(&c.as_str()), "That category doesn't exist");
        set(b, "category", &c)?;
        lock("incidentType");
    }
    if let Some(p) = e.priority {
        set(b, "priority", &p.as_str())?;
        lock("priority");
        did.push(format!("priority to {}", p.as_str().to_uppercase()));
    }
    if let Some(s) = text(e.summary, 1000, "The summary")? {
        set(b, "summary", &(!s.is_empty()).then_some(s))?;
        lock("summary");
        did.push("the summary".into());
    }
    if let Some(p) = e.pinned {
        set(b, "pinned", &p)?;
        did.push(if p { "it to stay open" } else { "it to close by itself" }.into());
    }
    let address = text(e.address, 200, "The address")?;
    if let (Some(lat), Some(lon)) = (e.lat, e.lon) {
        ensure!(lat.is_finite() && lon.is_finite() && lat.abs() <= 90.0 && lon.abs() <= 180.0, "That isn't a point on the map");
        let label = address.clone().filter(|a| !a.is_empty()).or(old.address.clone()).unwrap_or_else(|| format!("{lat:.5}, {lon:.5}"));
        let p = Placement { lat, lon, label, confidence: 1.0, method: GeoMethod::Manual, provider: "manual".into(), reasons: vec![format!("Set by {by}")], ..Default::default() };
        b.place(id, &p, now, None)?;
        let mut m = matching::memory(b.tx, id)?;
        m.spot.point = Some((lat, lon));
        m.spot.radius_m = 0.0;
        b.remember(id, &m)?;
        lock("address");
    } else {
        ensure!(e.lat.is_none() && e.lon.is_none(), "A point needs both numbers");
        if let Some(a) = address {
            set(b, "address", &(!a.is_empty()).then_some(&a))?;
            lock("address");
            did.push(format!("address to {a}"));
        }
    }
    let close = e.close == Some(true) || e.status == Some(IncidentStatus::Closed);
    if e.reopen == Some(true) && old.closed_at.is_some() {
        ensure!(old.close_reason.as_deref() != Some("merged"), "This was merged into another incident");
        b.reopen(id, now, &format!("Reopened by {by}"), None)?;
    }
    if let Some(s) = e.status.filter(|s| *s != IncidentStatus::Closed && *s != old.status) {
        ensure!(old.closed_at.is_none() || e.reopen == Some(true), "Reopen it first");
        b.set_status(id, s, now, None)?;
        lock("status");
    }
    if let Some(other) = e.not_same {
        b.incident(other)?;
        ensure!(other != id, "An incident is always the same as itself");
        helper::are_two(b, id, other)?;
    }
    if !did.is_empty() {
        b.note(id, now, "note", format!("{by} set {}", did.join(", ")), None)?;
    }
    b.tx.execute("UPDATE incidents SET locked=?1 WHERE id=?2", params![serde_json::to_string(&locked)?, id])?;
    if close && b.incident(id)?.closed_at.is_none() {
        b.close(id, "manual", &format!("Closed by {by}"), now, None)?;
    }
    b.changed(id);
    b.incident(id)
}

fn set(b: &Board, id: i64, column: &str, v: &dyn rusqlite::ToSql) -> Result<()> {
    b.tx.execute(&format!("UPDATE incidents SET {column}=?1 WHERE id=?2"), params![v, id])?;
    Ok(())
}

pub(crate) fn merge(b: &mut Board, from: i64, into: i64, by: &str, now: i64) -> Result<Incident> {
    ensure!(from != into, "An incident can't be merged with itself");
    let (a, z) = (b.incident(from)?, b.incident(into)?);
    ensure!(a.close_reason.as_deref() != Some("merged") && z.close_reason.as_deref() != Some("merged"), "One of these was merged already");
    b.tx.execute("UPDATE calls SET incident_id=?1 WHERE incident_id=?2", params![into, from])?;
    b.tx.execute("UPDATE incident_events SET incident_id=?1 WHERE incident_id=?2", params![into, from])?;
    let is_open = z.closed_at.is_none();
    for u in &a.units {
        // The earliest time of each step; still working if it is on either.
        b.tx.execute(
            "INSERT INTO incident_units(incident_id,unit_id,status,dispatched_at,en_route_at,on_scene_at,transporting_at,cleared_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT DO UPDATE SET dispatched_at=MIN(COALESCE(dispatched_at,excluded.dispatched_at),COALESCE(excluded.dispatched_at,dispatched_at)), en_route_at=MIN(COALESCE(en_route_at,excluded.en_route_at),COALESCE(excluded.en_route_at,en_route_at)),
             on_scene_at=MIN(COALESCE(on_scene_at,excluded.on_scene_at),COALESCE(excluded.on_scene_at,on_scene_at)), transporting_at=MIN(COALESCE(transporting_at,excluded.transporting_at),COALESCE(excluded.transporting_at,transporting_at)),
             status=CASE WHEN excluded.cleared_at IS NULL THEN excluded.status ELSE status END, cleared_at=CASE WHEN cleared_at IS NULL OR excluded.cleared_at IS NULL THEN NULL ELSE MAX(cleared_at,excluded.cleared_at) END",
            params![into, u.unit_id, u.status.as_str(), u.dispatched_at, u.en_route_at, u.on_scene_at, u.transporting_at, u.cleared_at.or((!is_open).then_some(now))])?;
        b.tx.execute("UPDATE units SET incident_id=?1 WHERE id=?2 AND incident_id=?3", params![is_open.then_some(into), u.unit_id, from])?;
        b.unit_changed(u.unit_id);
    }
    b.tx.execute("DELETE FROM incident_units WHERE incident_id=?1", [from])?;
    b.tx.execute("UPDATE incidents SET opened_at=MIN(opened_at,?1),updated_at=MAX(updated_at,?2) WHERE id=?3", params![a.opened_at, a.updated_at, into])?;
    // What was set by hand on either one stays set. Where both were, the one that remains counts.
    let (mut locked, theirs) = (b.locked(into)?, b.locked(from)?);
    if a.priority < z.priority && !locked.iter().any(|l| l == "priority") {
        set(b, into, "priority", &a.priority.as_str())?;
    }
    if a.pinned && !z.pinned {
        set(b, into, "pinned", &true)?;
    }
    let typed = locked.iter().any(|l| l == "address");
    let brings = theirs.iter().any(|l| l == "address") && !typed;
    if brings {
        locked.push("address".into());
        set(b, into, "locked", &serde_json::to_string(&locked)?)?;
        set(b, into, "address", &a.address)?;
    }
    if let Some(p) = a.placement.as_ref().filter(|p| !typed && (brings || z.placement.is_none()) && p.confidence >= b.min_confidence) {
        b.place(into, p, now, None)?;
    }
    let (old, mut m) = (matching::memory(b.tx, from)?, matching::memory(b.tx, into)?);
    m.channels.extend(old.channels);
    m.radios.extend(old.radios);
    if m.spot.is_empty() {
        m.spot = old.spot;
    }
    m.given = m.given.or(old.given);
    m.same = m.same.filter(|s| *s != from);
    m.sent_at = m.sent_at.max(old.sent_at);
    b.remember(into, &m)?;
    b.tx.execute("UPDATE incidents SET status='closed',closed_at=?1,close_reason='merged',merged_into=?2 WHERE id=?3", params![now, into, from])?;
    b.gone(from);
    b.note(into, now, "merged", format!("{by} merged {}{} into this", a.incident_type, a.address.map(|x| format!(" at {x}")).unwrap_or_default()), None)?;
    if is_open && a.units.iter().any(|u| u.cleared_at.is_none() && working(u.status)) {
        b.progress(into, now, None)?;
    }
    b.incident(into)
}
