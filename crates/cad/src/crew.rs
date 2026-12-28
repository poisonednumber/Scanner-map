//! Who is on an incident, put right by hand. What the radio says later goes on from there.

use crate::board::{Board, Target, is_working, words};
use crate::{Cad, change, facts, names};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use sm_core::{Incident, UnitStatus, now_ms};

const LONGEST_NAME: usize = 40;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CrewEdit {
    pub unit_id: Option<i64>,
    /// A unit that isn't known yet: "Engine 5", "E5".
    pub name: Option<String>,
    /// None when it's only added: then it was sent.
    pub status: Option<UnitStatus>,
    /// It was never here.
    pub remove: bool,
}

impl Cad {
    pub async fn crew(&self, incident: i64, e: CrewEdit, by: &str) -> Result<Incident> {
        let by = by.to_string();
        change(self, move |b| crew(b, incident, e, &by, now_ms())).await
    }
}

fn crew(b: &mut Board, id: i64, e: CrewEdit, by: &str, now: i64) -> Result<Incident> {
    let i = b.incident(id)?;
    let unit = match (e.unit_id, e.name.as_deref().map(str::trim)) {
        (Some(u), _) => u,
        (None, Some(name)) if !e.remove => named(b, &i, name)?,
        _ => bail!("Choose a unit first"),
    };
    let u = b.unit(unit)?;
    let is_here = u.incident_id == Some(id);
    b.unit_changed(unit);
    if e.remove {
        let gone = b.tx.execute("DELETE FROM incident_units WHERE incident_id=?1 AND unit_id=?2", params![id, unit])?;
        ensure!(gone > 0, "{} isn't on this incident", u.name);
        if is_here {
            b.tx.execute("UPDATE units SET incident_id=NULL,status='unknown',status_at=?1,dest_lat=NULL,dest_lon=NULL,dest_label=NULL WHERE id=?2", params![now, unit])?;
        }
        b.note(id, now, "note", format!("{by} took {} off", u.name), None)?;
        return b.incident(id);
    }
    let status = e.status.unwrap_or(UnitStatus::Dispatched);
    ensure!(status != UnitStatus::Unknown, "Choose what the unit is doing");
    // Something that is over: only its record changes, not what the unit does now.
    let over = i.closed_at;
    let done = if is_working(status) { over } else { Some(over.unwrap_or(now)) };
    record(b, id, unit, status, over.unwrap_or(now), done)?;
    let did = if i.units.iter().any(|x| x.unit_id == unit) { "set" } else { "added" };
    b.note(id, now, "unit", format!("{by} {did} {}: {}", u.name, words(status)), None)?;
    if over.is_none() {
        now_does(b, &i, &u, status, now)?;
    }
    b.progress(id, now, None)?;
    b.incident(id)
}

/// The unit as somebody typed it, on the radio system this incident is heard on.
fn named(b: &Board, i: &Incident, name: &str) -> Result<i64> {
    ensure!(name.chars().count() <= LONGEST_NAME, "That name is too long");
    let (known, name) = names::unit(name).map(|n| (n, name.to_string())).or_else(|| names::from_alias(name, &[])).context("Give the unit's name and number, such as Engine 5")?;
    let system: Option<i64> = b.tx.query_row("SELECT system_id FROM calls WHERE incident_id=?1 GROUP BY 1 ORDER BY COUNT(*) DESC LIMIT 1", [i.id], |r| r.get(0)).optional()?;
    facts::unit_id(b.tx, system.context("This incident has no calls, so it isn't known whose units these are")?, &known, &name, i.service)
}

fn record(b: &Board, id: i64, unit: i64, status: UnitStatus, at: i64, cleared: Option<i64>) -> Result<()> {
    b.tx.execute("INSERT OR IGNORE INTO incident_units(incident_id,unit_id,status,dispatched_at) VALUES(?1,?2,'dispatched',?3)", params![id, unit, at])?;
    // Set back to an earlier step, the later ones didn't happen.
    let sql = match status {
        UnitStatus::Dispatched => "dispatched_at=COALESCE(dispatched_at,?2),en_route_at=NULL,on_scene_at=NULL,transporting_at=NULL",
        UnitStatus::EnRoute => "en_route_at=COALESCE(en_route_at,?2),on_scene_at=NULL,transporting_at=NULL",
        UnitStatus::OnScene => "on_scene_at=COALESCE(on_scene_at,?2),transporting_at=NULL",
        UnitStatus::Transporting | UnitStatus::AtHospital => "transporting_at=COALESCE(transporting_at,?2)",
        _ => "dispatched_at=COALESCE(dispatched_at,?2)",
    };
    b.tx.execute(&format!("UPDATE incident_units SET {sql},status=?1,cleared_at=?3 WHERE incident_id=?4 AND unit_id=?5"), params![status.as_str(), at, cleared, id, unit])?;
    Ok(())
}

fn now_does(b: &mut Board, i: &Incident, u: &sm_core::Unit, status: UnitStatus, now: i64) -> Result<()> {
    if is_working(status) && u.incident_id.is_some_and(|on| on != i.id) {
        b.release(u, now, "sent to another call", None)?;
    }
    if !is_working(status) && u.incident_id.is_some_and(|on| on != i.id) {
        return Ok(());
    }
    b.tx.execute("UPDATE units SET status=?1,status_at=?2,incident_id=?3 WHERE id=?4", params![status.as_str(), now, is_working(status).then_some(i.id), u.id])?;
    let scene: Option<Target> = i.placement.as_ref().filter(|p| p.confidence >= b.min_confidence).map(Target::from);
    match (status, scene) {
        (UnitStatus::Dispatched | UnitStatus::EnRoute, scene) => b.head_for(u.id, scene.as_ref()),
        (UnitStatus::OnScene, Some(t)) => { b.head_for(u.id, None)?; b.locate(u.id, &t, "scene", now, None) }
        (UnitStatus::Transporting, _) => Ok(()),
        _ => b.head_for(u.id, None),
    }
}
