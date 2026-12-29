//! The incident board of the 2.0 fork that had one: closed incidents with their units, log and calls.

use crate::v2::{category, columns, pin, sentence, system};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Value, json};
use sm_core::{Db, Priority, Service};
use std::collections::HashSet;

const BATCH: usize = 500;

/// The fork wrote seconds.
fn ms(v: &Value) -> Option<i64> {
    v.as_i64().filter(|t| *t > 0).map(|t| if t > 100_000_000_000 { t } else { t * 1000 })
}

/// Every one arrives closed: what was open then is long over, or is opened again by the next call about it.
pub fn incidents(old: &Connection, db: &Db, tell: &dyn Fn(f32, String)) -> Result<usize> {
    if columns(old, "cad_incidents")?.is_empty() {
        return Ok(0);
    }
    let known: HashSet<i64> = db.read(|c| Ok(c.prepare("SELECT json_extract(state,'$.v2') FROM incidents WHERE json_extract(state,'$.v2') IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))?;
    let total: i64 = old.query_row("SELECT COUNT(*) FROM cad_incidents", [], |r| r.get(0))?;
    let mut q = old.prepare("SELECT id,opened,updated,closed,COALESCE(priority,''),COALESCE(board,''),data FROM cad_incidents WHERE id>?1 AND COALESCE(dropped,0)=0 ORDER BY id LIMIT ?2")?;
    let (mut last, mut seen, mut brought) = (0, 0, 0);
    loop {
        let rows: Vec<Row> = q.query_map(params![last, BATCH as i64], |r| Ok(Row { id: r.get(0)?, opened: r.get(1)?, updated: r.get(2)?, closed: r.get(3)?, priority: r.get(4)?, board: r.get(5)?, data: r.get(6)? }))?.collect::<rusqlite::Result<_>>()?;
        let Some(end) = rows.last() else { return Ok(brought) };
        last = end.id;
        seen += rows.len();
        brought += db.write(|tx| {
            let mut n = 0;
            for row in rows.iter().filter(|r| !known.contains(&r.id)) {
                // One that can't be read is no reason to go without the others.
                let Ok(data) = serde_json::from_str::<Value>(&row.data) else { continue };
                if data["mergedInto"].is_null() {
                    one(old, tx, row, &data)?;
                    n += 1;
                }
            }
            Ok(n)
        })?;
        tell(seen as f32 / total.max(1) as f32, format!("Bringing over incidents: {seen} of {total}"));
    }
}

struct Row {
    id: i64,
    opened: i64,
    updated: i64,
    closed: Option<i64>,
    priority: String,
    board: String,
    data: String,
}

fn one(old: &Connection, tx: &Transaction, row: &Row, d: &Value) -> Result<()> {
    let at = |t: i64| ms(&t.into()).unwrap_or(0);
    let (opened, updated) = (at(row.opened), at(row.updated));
    let closed = row.closed.map_or(updated, at);
    let kind = d["type"].as_str().map(sentence).filter(|t| !t.is_empty()).unwrap_or_else(|| "Incident".into());
    let service = match row.board.as_str() { "law" => Service::Police, "fire" => Service::Fire, "ems" => Service::Ems, _ => Service::Other };
    let priority = Priority::parse(&row.priority.to_lowercase()).unwrap_or_default();
    let address = d["address"].as_str().map(str::trim).filter(|a| !a.is_empty());
    let place = d["lat"].as_f64().zip(d["lon"].as_f64());
    let reason = if d["closedBy"] == "radio" { "radio" } else { "quiet" };
    tx.prepare_cached("INSERT INTO incidents(opened_at,updated_at,closed_at,close_reason,incident_type,category,priority,status,service,address,lat,lon,placement,state) VALUES(?1,?2,?3,?4,?5,?6,?7,'closed',?8,?9,?10,?11,?12,?13)")?
        .execute(params![opened, updated, closed, reason, kind, category(&kind), priority.as_str(), service.as_str(), address, place.map(|p| p.0), place.map(|p| p.1), place.map(|(a, b)| pin(a, b, address.unwrap_or_default())), json!({ "v2": row.id }).to_string()])?;
    let id = tx.last_insert_rowid();

    let calls: Vec<Option<i64>> = d["calls"].as_array().into_iter().flatten().map(|c| c["id"].as_i64().map_or(Ok(None), |c| new_call(old, tx, c))).collect::<Result<_>>()?;
    for call in calls.iter().flatten() {
        tx.prepare_cached("UPDATE calls SET incident_id=?1 WHERE id=?2 AND incident_id IS NULL")?.execute([id, *call])?;
    }

    let events: Vec<(i64, &str)> = d["events"].as_array().into_iter().flatten().filter_map(|e| Some((ms(&e["at"])?, e["text"].as_str()?.trim()))).collect();
    let units: Vec<&Value> = d["units"].as_array().into_iter().flatten().map(|u| &u[1]).collect();
    let names: Vec<&str> = units.iter().filter_map(|u| u["name"].as_str()).collect();
    for (at, text) in &events {
        let (kind, text) = if let Some(t) = text.strip_prefix("opened: ") { ("opened", t.to_string()) }
            else if let Some(t) = text.strip_prefix("note: ") { ("note", t.to_string()) }
            else if let Some(t) = text.strip_prefix("status → ") { ("status", sentence(t)) }
            else if text.starts_with("closed") { ("closed", sentence(text)) }
            else if names.iter().any(|n| text.strip_prefix(n).is_some_and(|r| r.starts_with(' '))) { ("unit", (*text).to_string()) }
            else { ("note", (*text).to_string()) };
        let call = if kind == "opened" { calls.first().copied().flatten() } else { None };
        tx.prepare_cached("INSERT INTO incident_events(incident_id,at,kind,text,call_id) VALUES(?1,?2,?3,?4,?5)")?.execute(params![id, at, kind, text, call])?;
    }

    // Units belong to a radio system; the calls say which.
    let Some(sys) = d["calls"].as_array().into_iter().flatten().find_map(|c| c["tgKey"].as_str()?.rsplit_once(':').map(|(s, _)| s)) else { return Ok(()) };
    let sys = system(tx, sys)?;
    for u in units {
        // "Radio 1215191" isn't a unit, only a radio nobody could name.
        let Some(name) = u["name"].as_str().filter(|n| !n.starts_with("Radio ")) else { continue };
        let Some(unit) = sm_cad::unit_row(tx, sys, name, service)? else { continue };
        let when = |status: &str| events.iter().find(|(_, t)| t.strip_prefix(name).is_some_and(|r| r.trim_start() == status)).map(|e| e.0);
        let last = ms(&u["at"]).unwrap_or(opened);
        let was = u["status"].as_str().unwrap_or_default();
        let status = match was { "dispatched" => "dispatched", "en route" => "en_route", "on scene" => "on_scene", "transporting" => "transporting", _ => "available" };
        let or_last = |status: &str| when(status).or((was == status).then_some(last));
        tx.prepare_cached("INSERT OR IGNORE INTO incident_units(incident_id,unit_id,status,dispatched_at,en_route_at,on_scene_at,transporting_at,cleared_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?
            .execute(params![id, unit, status, or_last("dispatched"), or_last("en route"), or_last("on scene"), or_last("transporting"), or_last("clear").unwrap_or(closed)])?;
        if let Some(agency) = u["agency"].as_str().filter(|a| !a.is_empty()) {
            tx.prepare_cached("UPDATE units SET agency=?1 WHERE id=?2 AND agency IS NULL")?.execute(params![agency, unit])?;
        }
        tx.prepare_cached("UPDATE units SET last_heard_at=MAX(COALESCE(last_heard_at,0),?1) WHERE id=?2")?.execute([last, unit])?;
    }
    Ok(())
}

/// Calls have other numbers here; time, talkgroup and words find them again.
fn new_call(old: &Connection, tx: &Transaction, id: i64) -> Result<Option<i64>> {
    let was: Option<(i64, i64, String)> = old.prepare_cached("SELECT CAST(timestamp AS INTEGER),CAST(talk_group_id AS INTEGER),COALESCE(transcription,'') FROM transcriptions WHERE id=?1")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let Some((at, tgid, text)) = was else { return Ok(None) };
    Ok(tx.prepare_cached("SELECT id FROM calls WHERE started_at=?1 AND tgid=?2 AND transcript=?3 LIMIT 1")?.query_row(params![ms(&at.into()), tgid, text], |r| r.get(0)).optional()?)
}
