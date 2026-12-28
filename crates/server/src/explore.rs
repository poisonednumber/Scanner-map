//! Looking back: hot spots, playing a period again, and taking calls elsewhere.

use crate::auth::Viewer;
use crate::read::Hours;
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Query, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{Call, TrackPoint, UnitStatus, db, distance_m};
use std::collections::HashMap;

const SPOTS: usize = 12;
const SPOT_RADIUS_M: f64 = 400.0;
const REPLAY_MAX_MS: i64 = 7 * 86_400_000;
const EXPORT_MAX: i64 = 50_000;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/hotspots", get(hotspots)).route("/api/replay", get(replay)).route("/api/export", get(export)).route("/api/activity", get(activity)).route("/api/areas", get(areas)).route("/api/stations", get(stations))
}

struct Spot {
    lat: f64,
    lon: f64,
    at: i64,
    category: String,
    service: String,
    label: String,
}
fn top<'a>(all: impl Iterator<Item = &'a str>) -> String {
    let mut n: HashMap<&str, usize> = HashMap::new();
    all.filter(|s| !s.is_empty()).for_each(|s| *n.entry(s).or_default() += 1);
    // The name breaks ties, so the answer doesn't change between two looks.
    n.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))).map(|x| x.0.to_string()).unwrap_or_default()
}
/// "8630 Fenton St, Silver Spring" -> "Fenton St, Silver Spring", for a spot covering more than one house.
fn street(label: &str) -> &str {
    label.split_once(' ').filter(|(n, _)| n.starts_with(|c: char| c.is_ascii_digit())).map_or(label, |(_, rest)| rest)
}
/// The busiest places first. Calls count once, towards the busiest place near them.
fn spots(calls: &[Spot]) -> Vec<Value> {
    let cell = |s: &Spot| ((s.lat * 250.0).round() as i64, (s.lon * 250.0 * s.lat.to_radians().cos()).round() as i64);
    let mut cells: HashMap<(i64, i64), Vec<&Spot>> = HashMap::new();
    calls.iter().for_each(|s| cells.entry(cell(s)).or_default().push(s));
    let mut out = vec![];
    while out.len() < SPOTS {
        let Some((key, seed)) = cells.iter().max_by(|a, b| a.1.len().cmp(&b.1.len()).then(b.0.cmp(a.0))) else { break };
        let (key, n) = (*key, seed.len() as f64);
        let mid = (seed.iter().map(|s| s.lat).sum::<f64>() / n, seed.iter().map(|s| s.lon).sum::<f64>() / n);
        let mut here: Vec<&Spot> = vec![];
        for (dy, dx) in (-1..=1).flat_map(|y| (-1..=1).map(move |x| (y, x))) {
            if let Some(list) = cells.get_mut(&(key.0 + dy, key.1 + dx)) {
                here.extend(list.extract_if(.., |s| (dy, dx) == (0, 0) || distance_m(mid, (s.lat, s.lon)) < SPOT_RADIUS_M));
            }
        }
        cells.retain(|_, l| !l.is_empty());
        if here.len() < 2 {
            break;
        }
        let same = here.iter().all(|s| s.label == here[0].label);
        out.push(json!({ "lat": mid.0, "lon": mid.1, "calls": here.len(), "label": if same { here[0].label.clone() } else { top(here.iter().map(|s| street(&s.label))) },
            "topCategory": top(here.iter().map(|s| s.category.as_str())), "service": top(here.iter().map(|s| s.service.as_str())), "lastAt": here.iter().map(|s| s.at).max() }));
    }
    out.sort_by_key(|v| std::cmp::Reverse(v["calls"].as_u64()));
    out
}
async fn hotspots(State(app): S, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Value> {
    let (from, to) = h.span(168.0);
    let list = app.db.read_async(move |c| {
        let mut q = c.prepare_cached("SELECT c.lat,c.lon,c.started_at,COALESCE(c.category,''),COALESCE(t.service,'other'),COALESCE(json_extract(c.placement,'$.label'),'') FROM calls c
            LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE c.lat IS NOT NULL AND c.started_at>=?1 AND c.started_at<?2
            AND (?3 IS NULL OR c.category=?3) AND (?4 IS NULL OR t.service=?4) ORDER BY c.started_at DESC LIMIT 50000")?;
        let rows = q.query_map(params![from, to, h.category, h.service], |r| Ok(Spot { lat: r.get(0)?, lon: r.get(1)?, at: r.get(2)?, category: r.get(3)?, service: r.get(4)?, label: r.get(5)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(spots(&rows))
    }).await?;
    Ok(Json(json!({ "spots": list })))
}

#[derive(Deserialize)]
struct Period {
    from: i64,
    to: i64,
}
async fn replay(State(app): S, _: Viewer, Query(p): Query<Period>) -> ApiResult<Value> {
    if p.to <= p.from || p.to - p.from > REPLAY_MAX_MS {
        return Err(ApiError::bad("Choose a period of up to seven days."));
    }
    let v = app.db.read_async(move |c| {
        let mut calls = db::calls(c, "WHERE c.lat IS NOT NULL AND c.started_at>=?1 AND c.started_at<?2 ORDER BY c.started_at LIMIT 5000", &[&p.from, &p.to])?;
        calls.iter_mut().for_each(|c| c.segments.clear());
        let incidents = db::incidents(c, "WHERE i.merged_into IS NULL AND i.opened_at<?2 AND COALESCE(i.closed_at,i.updated_at)>=?1 ORDER BY i.opened_at LIMIT 1000", &[&p.from, &p.to])?;
        let units = db::units(c, "WHERE u.id IN (SELECT unit_id FROM unit_track WHERE at>=?1 AND at<?2) LIMIT 500", &[&p.from, &p.to])?;
        let mut q = c.prepare_cached("SELECT at,lat,lon,source,status,label,incident_id,call_id FROM unit_track WHERE unit_id=?1 AND at>=?2 AND at<?3 ORDER BY at LIMIT 2000")?;
        let mut tracks = vec![];
        for u in units {
            let points = q.query_map([u.id, p.from, p.to], |r| Ok(TrackPoint { at: r.get(0)?, lat: r.get(1)?, lon: r.get(2)?, source: r.get(3)?,
                status: UnitStatus::parse(&r.get::<_, String>(4)?).unwrap_or_default(), label: r.get(5)?, incident_id: r.get(6)?, call_id: r.get(7)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
            tracks.push(json!({ "unit": u, "points": points }));
        }
        Ok(json!({ "calls": calls, "incidents": incidents, "tracks": tracks }))
    }).await?;
    Ok(Json(v))
}

const MAX_STEPS: i64 = 1500;

#[derive(Deserialize)]
struct Steps {
    from: i64,
    to: i64,
    step: i64,
}
/// How many calls came in per step, with or without a place. Empty steps are left out.
async fn activity(State(app): S, _: Viewer, Query(p): Query<Steps>) -> ApiResult<Value> {
    if p.step < 1000 || p.to <= p.from || p.to.saturating_sub(p.from) / p.step > MAX_STEPS {
        return Err(ApiError::bad("Choose a shorter period or a longer step."));
    }
    let counts = app.db.read_async(move |c| {
        let mut q = c.prepare_cached("SELECT ?1+(started_at-?1)/?3*?3,COUNT(*),COUNT(lat) FROM calls WHERE started_at>=?1 AND started_at<?2 GROUP BY 1 ORDER BY 1")?;
        Ok(q.query_map([p.from, p.to, p.step], |r| Ok(json!({ "at": r.get::<_, i64>(0)?, "calls": r.get::<_, i64>(1)?, "mapped": r.get::<_, i64>(2)? })))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "step": p.step, "counts": counts })))
}

/// The outline each talkgroup belongs to, so the map can light it up while someone talks. Only those that belong to a talkgroup are sent.
async fn areas(State(app): S, _: Viewer) -> ApiResult<Value> {
    let groups = app.db.read_async(|c| {
        let mut q = c.prepare_cached("SELECT t.system_id,t.tgid,t.area,t.name||' '||t.label,s.name FROM talkgroups t JOIN systems s ON s.id=t.system_id WHERE t.last_call_at IS NOT NULL")?;
        Ok(q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, [r.get::<_, String>(2)?, r.get(3)?, r.get(4)?])))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    let geo = app.geo.clone();
    let v = tokio::task::spawn_blocking(move || {
        let all = geo.outlines();
        let mut used = std::collections::BTreeMap::new();
        let mut of = serde_json::Map::new();
        for (system, tgid, words) in groups {
            if let Some(i) = sm_geo::area_named(&all, &words.join(" ")) {
                let next = used.len();
                of.insert(format!("{system}:{tgid}"), (*used.entry(i).or_insert(next)).into());
            }
        }
        let mut list: Vec<(usize, usize)> = used.into_iter().map(|(i, n)| (n, i)).collect();
        list.sort_unstable();
        json!({ "areas": list.into_iter().map(|(_, i)| &all[i]).collect::<Vec<_>>(), "talkgroups": of })
    }).await?;
    Ok(Json(v))
}

/// Fire and police stations, for the map.
async fn stations(State(app): S, _: Viewer) -> ApiResult<Vec<sm_geo::Station>> {
    let geo = app.geo.clone();
    Ok(Json(tokio::task::spawn_blocking(move || geo.stations()).await?))
}

/// Who spoke, the way the web app names them.
fn speakers(c: &Call) -> String {
    let mut names: Vec<String> = c.sources.iter().filter(|s| s.radio_id > 0).map(|s| s.alias.clone().or_else(|| s.unit.clone()).unwrap_or_else(|| format!("Radio {}", s.radio_id))).collect();
    names.dedup();
    names.join("; ")
}
/// Quoted when needed. A leading `=` and the like would run as a formula in a spreadsheet, and this is text from the air.
fn cell(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{s}") } else { s.to_string() };
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s }
}
fn write_out(calls: &[Call], format: &str, time: impl Fn(i64) -> String) -> anyhow::Result<String> {
    let place = |c: &Call| c.placement.as_ref().map(|p| p.label.clone()).unwrap_or_default();
    Ok(match format {
        "json" => serde_json::to_string_pretty(calls)?,
        "geojson" => serde_json::to_string(&json!({ "type": "FeatureCollection", "features": calls.iter().filter_map(|c| c.placement.as_ref().map(|p| json!({
            "type": "Feature", "geometry": { "type": "Point", "coordinates": [p.lon, p.lat] },
            "properties": { "id": c.id, "time": time(c.started_at), "talkgroup": c.tg_label, "type": c.incident_type, "category": c.category, "priority": c.priority, "address": p.label, "confidence": p.confidence, "transcript": c.transcript },
        }))).collect::<Vec<_>>() }))?,
        "txt" => calls.iter().map(|c| {
            let who = Some(speakers(c)).filter(|s| !s.is_empty()).map(|s| format!(" ({s})")).unwrap_or_default();
            format!("{}  {}{who}\n{}\n\n", time(c.started_at), c.tg_label, if c.transcript.is_empty() { "(no transcript)" } else { &c.transcript })
        }).collect(),
        _ => {
            let mut out = "id,time,system,talkgroup,talkgroup_id,service,seconds,speakers,type,category,priority,address,lat,lon,transcript\r\n".to_string();
            for c in calls {
                // Numbers are ours, and a minus sign in front of a longitude has to stay a minus sign.
                let at = c.placement.as_ref().map_or((String::new(), String::new()), |p| (p.lat.to_string(), p.lon.to_string()));
                let row = [c.id.to_string(), time(c.started_at), cell(&c.system_name), cell(&c.tg_label), c.tgid.to_string(), c.service.as_str().into(), format!("{:.1}", c.duration_ms as f64 / 1000.0), cell(&speakers(c)),
                    cell(c.incident_type.as_deref().unwrap_or_default()), cell(c.category.as_deref().unwrap_or_default()), c.priority.map(|p| p.as_str().to_string()).unwrap_or_default(), cell(&place(c)), at.0, at.1, cell(&c.transcript)];
                out += &row.join(",");
                out += "\r\n";
            }
            out
        }
    })
}
async fn export(State(app): S, _: Viewer, RawQuery(q): RawQuery) -> Result<Response, ApiError> {
    if !app.throttle.allow("export", 6) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many exports at once. Wait a minute, then try again."));
    }
    let q = q.unwrap_or_default();
    let (f, _) = crate::read::call_filter(&q)?;
    let format = q.split('&').find_map(|p| p.strip_prefix("format=")).unwrap_or("csv").to_string();
    let (mime, ext) = match format.as_str() {
        "csv" => ("text/csv; charset=utf-8", "csv"),
        "json" => ("application/json", "json"),
        "geojson" => ("application/geo+json", "geojson"),
        "txt" => ("text/plain; charset=utf-8", "txt"),
        _ => return Err(ApiError::bad("Formats are csv, json, txt and geojson.")),
    };
    let zone = app.cfg.get().site.timezone.clone();
    let body = app.db.read_async(move |c| {
        let calls = db::calls(c, &format!("{} ORDER BY c.started_at, c.id LIMIT {EXPORT_MAX}", f.sql()), &f.args())?;
        write_out(&calls, &format, |at| sm_core::clock::local(&zone, at, "%Y-%m-%d %H:%M:%S"))
    }).await?;
    // Excel takes a file for UTF-8 only with this mark in front.
    let body = if ext == "csv" { format!("\u{feff}{body}") } else { body };
    Ok(([(header::CONTENT_TYPE, mime.to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"scanner-map-calls.{ext}\""))], body).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_places_are_found_and_named() {
        let s = |lat: f64, lon: f64, label: &str| Spot { lat, lon, at: 1, category: "medical".into(), service: "ems".into(), label: label.into() };
        let calls = [s(39.0, -77.0, "10 Main St"), s(39.0005, -77.0005, "20 Main St"), s(39.0021, -77.0, "31 Main St"), s(39.1, -77.1, "5 Oak Ave"), s(39.1, -77.1, "5 Oak Ave"), s(39.3, -77.3, "1 Alone Rd")];
        let v = spots(&calls);
        assert_eq!(v.iter().map(|x| (x["label"].as_str().unwrap(), x["calls"].as_u64().unwrap())).collect::<Vec<_>>(), [("Main St", 3), ("5 Oak Ave", 2)]);
    }

    #[test]
    fn exported_text_cannot_run_in_a_spreadsheet() {
        let c = Call { id: 1, transcript: "=HYPERLINK(\"http://x\",\"y\")".into(), sources: vec![
            sm_core::CallSource { radio_id: 7, alias: Some("E7".into()), ..Default::default() }, sm_core::CallSource { radio_id: 8, unit: Some("Medic 8".into()), ..Default::default() },
            sm_core::CallSource { radio_id: 9, ..Default::default() }, sm_core::CallSource::default()], placement: Some(sm_core::Placement { lat: 39.5, lon: -77.25, ..Default::default() }), ..Default::default() };
        let csv = write_out(std::slice::from_ref(&c), "csv", |_| "T".into()).unwrap();
        assert!(csv.contains("\"'=HYPERLINK(\"\"http://x\"\",\"\"y\"\")\"") && csv.contains(",39.5,-77.25,") && csv.contains("E7; Medic 8; Radio 9,"), "{csv}");
        assert!(write_out(&[c], "txt", |_| "T".into()).unwrap().starts_with("T   (E7; Medic 8; Radio 9)\n="));
    }
}
