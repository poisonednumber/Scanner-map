//! Everything a viewer can look at.

use crate::auth::Viewer;
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::{get, post}};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{Call, db, now_ms};
use sm_storage::Trouble;

const HOUR_MS: i64 = 3_600_000;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/site", get(site))
        .route("/api/calls", get(calls))
        .route("/api/calls/{id}", get(call))
        .route("/api/calls/{id}/audio", get(audio))
        .route("/api/map", get(map))
        .route("/api/heat", get(heat))
        .route("/api/incidents", get(incidents))
        .route("/api/incidents/{id}", get(incident))
        .route("/api/units", get(units))
        .route("/api/units/{id}", get(unit))
        .route("/api/systems", get(systems))
        .route("/api/talkgroups", get(talkgroups))
        .route("/api/stats", get(stats))
        .route("/api/pace", get(pace))
        .route("/api/accuracy", get(crate::accuracy::accuracy))
        .route("/api/alerts", get(alerts))
        .route("/api/summary", get(summary))
        .route("/api/ask", post(ask))
        .route("/api/search", get(search))
}

async fn site(State(app): S, _: Viewer) -> ApiResult<Value> {
    let c = app.cfg.get();
    let (lat, lon, zoom) = view(&c.site);
    Ok(Json(json!({ "name": c.site.name, "lat": lat, "lon": lon, "zoom": zoom, "timezone": c.site.timezone,
        "mapStyleUrl": c.web.map_style_url, "counties": c.site.counties, "aiEnabled": c.ai.provider != "off" && !c.ai.paused,
        "defaultTheme": c.web.default_theme, "streams": c.web.streams, "pushKey": app.push.public(),
        "training": c.speech.training.enabled, "anyoneFixes": c.speech.training.enabled && c.speech.training.who == "everyone" })))
}

/// Where the map opens. Until someone sets that by hand, it shows the chosen counties.
fn view(s: &sm_core::config::Site) -> (f64, f64, f64) {
    let untouched = s.zoom <= sm_core::config::Site::default().zoom;
    let Some(area) = s.counties.iter().map(|c| c.bbox).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]).filter(|_| untouched) else { return (s.lat, s.lon, s.zoom) };
    let lat = (area[1] + area[3]) / 2.0;
    // A map 360 degrees wide is 512 px at zoom 0; this fits the area into roughly 700 px, and height counts for more away from the equator.
    let span = (area[2] - area[0]).max((area[3] - area[1]) / lat.to_radians().cos()).max(0.01);
    (lat, (area[0] + area[2]) / 2.0, ((360.0 / span * 700.0 / 512.0).log2() * 10.0).round() / 10.0)
}

/// Builds a WHERE clause; values are always bound, never pasted in.
#[derive(Default)]
pub(crate) struct Filter {
    parts: Vec<String>,
    args: Vec<Sql>,
}
impl Filter {
    /// `sql` uses `?` once for each value.
    fn add(&mut self, sql: &str, values: impl IntoIterator<Item = Sql>) {
        self.parts.push(format!("({sql})"));
        self.args.extend(values);
    }
    pub(crate) fn sql(&self) -> String {
        if self.parts.is_empty() { String::new() } else { format!("WHERE {}", self.parts.join(" AND ")) }
    }
    pub(crate) fn args(&self) -> Vec<&dyn ToSql> {
        self.args.iter().map(|a| a as &dyn ToSql).collect()
    }
}

/// Words as typed become a prefix search; FTS operators in them mean nothing.
fn fts(q: &str) -> Option<String> {
    let words: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(|w| format!("\"{w}\"*")).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn page(limit: Option<i64>, default: i64) -> i64 {
    limit.unwrap_or(default).clamp(1, 500)
}

/// "1:101" is talkgroup 101 of system 1.
pub(crate) fn tg_pair(v: &str) -> Result<(i64, i64), ApiError> {
    v.split_once(':').and_then(|(s, t)| Some((s.parse().ok()?, t.parse().ok()?))).ok_or_else(|| ApiError::bad("tg should look like 1:101."))
}

pub(crate) fn call_filter(query: &str) -> Result<(Filter, i64), ApiError> {
    let mut f = Filter::default();
    let (mut limit, mut tgs, mut system, mut tgid) = (None, vec![], None, None);
    let pairs = reqwest::Url::parse(&format!("http://x/?{query}")).map_err(|_| ApiError::bad("That search address isn't valid."))?;
    for (k, v) in pairs.query_pairs().filter(|(_, v)| !v.is_empty()) {
        let num = || v.parse::<i64>().map_err(|_| ApiError::bad(format!("{k} should be a number.")));
        match &*k {
            "before" | "to" => f.add("c.started_at < ?", [num()?.into()]),
            "after" | "from" => f.add("c.started_at >= ?", [num()?.into()]),
            "limit" => limit = Some(num()?),
            "system" => system = Some(num()?),
            "tgid" => tgid = Some(num()?),
            "tg" => tgs.push(tg_pair(&v)?),
            "service" => f.add("t.service = ?", [v.to_string().into()]),
            "category" => f.add("c.category = ?", [v.to_string().into()]),
            "priority" => f.add("c.priority = ?", [v.to_string().into()]),
            "mapped" if v == "1" => f.add("c.lat IS NOT NULL", []),
            "starred" if v == "1" => f.add("c.starred = 1", []),
            "radio" => f.add("c.id IN (SELECT call_id FROM call_sources WHERE radio_id = ?)", [num()?.into()]),
            "unit" => f.add("c.id IN (SELECT cs.call_id FROM call_sources cs JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id WHERE r.unit_id = ?)", [num()?.into()]),
            "incident" => f.add(&db::calls_of(&num()?.to_string()), []),
            "q" => if let Some(q) = fts(&v) { f.add("c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?)", [q.into()]) },
            _ => {}
        }
    }
    if let Some(s) = system {
        f.add("c.system_id = ?", [s.into()]);
    }
    if let Some(t) = tgid {
        f.add("c.tgid = ?", [t.into()]);
    }
    if !tgs.is_empty() {
        let sql = vec!["(c.system_id = ? AND c.tgid = ?)"; tgs.len()].join(" OR ");
        f.add(&sql, tgs.into_iter().flat_map(|(s, t)| [s.into(), t.into()]));
    }
    Ok((f, page(limit, 50)))
}

async fn calls(State(app): S, _: Viewer, RawQuery(q): RawQuery) -> ApiResult<Value> {
    let (f, limit) = call_filter(&q.unwrap_or_default())?;
    let mut list = app.db.read_async(move |c| db::calls(c, &format!("{} ORDER BY c.started_at DESC, c.id DESC LIMIT {}", f.sql(), limit + 1), &f.args())).await?;
    let more = list.len() as i64 > limit;
    list.truncate(limit as usize);
    Ok(Json(json!({ "calls": list, "more": more })))
}

async fn call(State(app): S, _: Viewer, Path(id): Path<i64>) -> ApiResult<Value> {
    let found = app.db.read_async(move |c| {
        let Some(call) = db::call(c, id)? else { return Ok(None) };
        let extra = c.query_row("SELECT extraction,transcript_raw,audio_path,audio_mime,audio_place FROM calls WHERE id=?1", [id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?))
        })?;
        Ok(Some((call, extra)))
    }).await?;
    let Some((call, (extraction, raw, path, mime, place))) = found else { return Err(ApiError::not_found("call")) };
    // Without the audio, everything else about the call still shows.
    let data = match path {
        Some(p) => crate::storage::store(&app).read(&p, &place).await.ok(),
        None => None,
    };
    let peaks = match data {
        Some(data) => tokio::task::spawn_blocking(move || {
            let pcm = sm_audio::decode(&data, &mime.unwrap_or_default())?;
            anyhow::Ok(sm_audio::peaks(&pcm, 240))
        }).await?.unwrap_or_default(),
        None => vec![],
    };
    let mut v = serde_json::to_value(&call)?;
    v["extraction"] = extraction.and_then(|e| serde_json::from_str(&e).ok()).unwrap_or(Value::Null);
    v["transcriptRaw"] = raw.into();
    v["peaks"] = json!(peaks);
    v["audioUrl"] = if call.has_audio { format!("/api/calls/{id}/audio").into() } else { Value::Null };
    Ok(Json(v))
}

#[derive(Deserialize)]
struct AudioQuery {
    download: Option<String>,
}

async fn audio(State(app): S, _: Viewer, Path(id): Path<i64>, Query(q): Query<AudioQuery>, headers: HeaderMap) -> Result<Response, ApiError> {
    audio_response(&app, id, q.download.is_some(), &headers).await
}

/// A call's audio, whole or the part asked for, from wherever it's kept: a browser never learns of a bucket. Whoever calls this has checked that the visitor may hear it.
pub(crate) async fn audio_response(app: &App, id: i64, download: bool, headers: &HeaderMap) -> Result<Response, ApiError> {
    type Row = (Option<String>, Option<String>, i64, i64, String);
    let row: Option<Row> = app.db.read_async(move |c| {
        Ok(c.query_row("SELECT audio_path,audio_mime,started_at,tgid,audio_place FROM calls WHERE id=?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?)
    }).await?;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "This call's audio isn't kept any more.");
    let trouble = |e: Trouble| match e {
        Trouble::Missing => gone(),
        Trouble::Away(why) => {
            tracing::warn!("The audio of call {id} can't be reached: {why}");
            ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "This call's audio can't be reached right now. Try again later.")
        }
    };
    let (path, mime, at, tgid, place) = row.ok_or_else(|| ApiError::not_found("call"))?;
    let path = path.ok_or_else(gone)?;
    let audio = crate::storage::store(app).open(&path, &place).await.map_err(trouble)?;
    let size = audio.size();
    let mime = mime.filter(|m| m.starts_with("audio/")).unwrap_or_else(|| "audio/mpeg".into());
    let mut out = vec![(header::CONTENT_TYPE, mime), (header::ACCEPT_RANGES, "bytes".into()), (header::CACHE_CONTROL, "private, max-age=86400".into())];
    // Making a recording smaller gives it another name: pieces of the two must not be put together.
    let tag = format!("\"{}\"", path.rsplit('/').next().unwrap_or_default());
    if download {
        let ext = path.rsplit('.').next().unwrap_or("mp3");
        out.push((header::CONTENT_DISPOSITION, format!("attachment; filename=\"call-{tgid}-{}.{ext}\"", at / 1000)));
    }
    let same = headers.get(header::IF_RANGE).is_none_or(|h| h.as_bytes() == tag.as_bytes());
    let range = headers.get(header::RANGE).filter(|_| same).and_then(|h| h.to_str().ok()).map(|r| byte_range(r, size));
    out.push((header::ETAG, tag));
    let (status, start, len) = match range {
        None | Some(Range::Whole) => (StatusCode::OK, 0, size),
        Some(Range::Part(a, b)) => {
            out.push((header::CONTENT_RANGE, format!("bytes {a}-{b}/{size}")));
            (StatusCode::PARTIAL_CONTENT, a, b - a + 1)
        }
        Some(Range::Bad) => return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response()),
    };
    out.push((header::CONTENT_LENGTH, len.to_string()));
    let mut res = (status, axum::body::Body::from_stream(audio.stream(start, len).await.map_err(trouble)?)).into_response();
    for (k, v) in out {
        res.headers_mut().insert(k, v.parse()?);
    }
    Ok(res)
}

/// Sound held in memory, whole or the part asked for: iPhones play nothing that can't be had in parts.
pub(crate) fn bytes_response(data: bytes::Bytes, mime: &'static str, headers: &HeaderMap) -> Result<Response, ApiError> {
    let size = data.len() as u64;
    let range = headers.get(header::RANGE).and_then(|h| h.to_str().ok()).map(|r| byte_range(r, size));
    let fixed = [(header::CONTENT_TYPE, mime), (header::ACCEPT_RANGES, "bytes"), (header::CACHE_CONTROL, "private, max-age=86400")];
    Ok(match range {
        None | Some(Range::Whole) => (fixed, data).into_response(),
        Some(Range::Part(a, b)) => (StatusCode::PARTIAL_CONTENT, fixed, [(header::CONTENT_RANGE, format!("bytes {a}-{b}/{size}"))], data.slice(a as usize..=b as usize)).into_response(),
        Some(Range::Bad) => (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response(),
    })
}

#[derive(Debug, PartialEq)]
enum Range {
    Whole,
    Part(u64, u64),
    Bad,
}
/// One range only; several are answered with the whole file, as the standard allows.
fn byte_range(h: &str, size: u64) -> Range {
    let Some((a, b)) = h.strip_prefix("bytes=").filter(|r| !r.contains(',')).and_then(|r| r.split_once('-')) else { return Range::Whole };
    let last = size.saturating_sub(1);
    let (start, end) = match (a.trim().parse::<u64>(), b.trim().parse::<u64>()) {
        (Ok(a), Ok(b)) => (a, b.min(last)),
        (Ok(a), Err(_)) => (a, last),
        (Err(_), Ok(n)) if n > 0 => (size.saturating_sub(n), last),
        _ => return Range::Whole,
    };
    if start >= size || start > end { Range::Bad } else { Range::Part(start, end) }
}

#[derive(Deserialize)]
pub(crate) struct Hours {
    hours: Option<f64>,
    from: Option<i64>,
    to: Option<i64>,
    pub(crate) category: Option<String>,
    pub(crate) service: Option<String>,
    priority: Option<sm_core::Priority>,
}
impl Hours {
    /// The exact period when one is given, else the last hours.
    pub(crate) fn span(&self, default: f64) -> (i64, i64) {
        (self.from.unwrap_or_else(|| self.since(default)), self.to.unwrap_or(i64::MAX))
    }
    fn since(&self, default: f64) -> i64 {
        now_ms() - (self.hours.unwrap_or(default).clamp(0.1, 24.0 * 366.0) * HOUR_MS as f64) as i64
    }
}

async fn map(State(app): S, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Value> {
    let (from, to) = h.span(12.0);
    let list: Vec<Call> = app.db.read_async(move |c| {
        let mut l = db::calls(c, "WHERE c.lat IS NOT NULL AND c.started_at>=?1 AND c.started_at<?2 ORDER BY c.started_at DESC LIMIT 3000", &[&from, &to])?;
        l.iter_mut().for_each(|c| c.segments.clear());
        Ok(l)
    }).await?;
    Ok(Json(json!({ "calls": list })))
}

async fn heat(State(app): S, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Value> {
    let (from, to) = h.span(168.0);
    let points = app.db.read_async(move |c| {
        // Serious calls weigh more; a grid of about 100 m keeps the answer small.
        let mut q = c.prepare_cached("SELECT ROUND(c.lat,3), ROUND(c.lon,3), SUM(CASE c.priority WHEN 'p1' THEN 4 WHEN 'p2' THEN 2 ELSE 1 END) FROM calls c
            LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE c.lat IS NOT NULL AND c.started_at>=?1 AND c.started_at<?4
            AND (?2 IS NULL OR c.category=?2) AND (?3 IS NULL OR t.service=?3) AND (?5 IS NULL OR c.priority<=?5) GROUP BY 1,2 LIMIT 20000")?;
        Ok(q.query_map(params![from, h.category, h.service, to, h.priority.map(sm_core::Priority::as_str)], |r| Ok([r.get::<_, f64>(0)?, r.get(1)?, r.get(2)?]))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "points": points })))
}

#[derive(Deserialize)]
struct IncidentQuery {
    open: Option<String>,
    before: Option<i64>,
    limit: Option<i64>,
    q: Option<String>,
}
async fn incidents(State(app): S, _: Viewer, Query(q): Query<IncidentQuery>) -> ApiResult<Value> {
    let mut f = Filter::default();
    let limit = page(q.limit, 50);
    f.add("i.merged_into IS NULL", []);
    if q.open.as_deref() == Some("1") {
        f.add("i.closed_at IS NULL", []);
    }
    if let Some(b) = q.before {
        f.add("i.opened_at < ?", [b.into()]);
    }
    if let Some(text) = q.q.filter(|t| !t.trim().is_empty()) {
        let like = like(&text);
        f.add("i.incident_type LIKE ? ESCAPE '\\' OR i.address LIKE ? ESCAPE '\\' OR i.summary LIKE ? ESCAPE '\\'", [like.clone().into(), like.clone().into(), like.into()]);
    }
    let mut list = app.db.read_async(move |c| db::incidents(c, &format!("{} ORDER BY i.pinned DESC, i.opened_at DESC LIMIT {}", f.sql(), limit + 1), &f.args())).await?;
    let more = list.len() as i64 > limit;
    list.truncate(limit as usize);
    Ok(Json(json!({ "incidents": list, "more": more })))
}
fn like(text: &str) -> String {
    format!("%{}%", text.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}

async fn incident(State(app): S, _: Viewer, Path(id): Path<i64>) -> ApiResult<Value> {
    let v = app.db.read_async(move |c| {
        let Some(i) = db::incident(c, id)? else { return Ok(None) };
        let mut q = c.prepare_cached("SELECT id,incident_id,at,kind,text,call_id FROM incident_events WHERE incident_id=?1 ORDER BY at,id")?;
        let events = q.query_map([id], |r| Ok(sm_core::IncidentEvent { id: r.get(0)?, incident_id: r.get(1)?, at: r.get(2)?, kind: r.get(3)?, text: r.get(4)?, call_id: r.get(5)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(json!({ "incident": i, "events": events, "calls": db::calls(c, &format!("WHERE {} ORDER BY c.started_at LIMIT 500", db::calls_of("?1")), &[&id])? })))
    }).await?;
    v.map(Json).ok_or_else(|| ApiError::not_found("incident"))
}

#[derive(Deserialize)]
struct UnitQuery {
    active: Option<String>,
}
async fn units(State(app): S, _: Viewer, Query(q): Query<UnitQuery>) -> ApiResult<Value> {
    let since = if q.active.as_deref() == Some("1") { now_ms() - 12 * HOUR_MS } else { 0 };
    let list = app.db.read_async(move |c| db::units(c, "WHERE COALESCE(u.last_heard_at,0)>=?1 ORDER BY u.service,u.name LIMIT 2000", &[&since])).await?;
    Ok(Json(json!({ "units": list })))
}
async fn unit(State(app): S, _: Viewer, Path(id): Path<i64>) -> ApiResult<Value> {
    let v = app.db.read_async(move |c| {
        let Some(u) = db::unit(c, id)? else { return Ok(None) };
        let mut q = c.prepare_cached("SELECT at,lat,lon,source,status,label,incident_id,call_id FROM unit_track WHERE unit_id=?1 AND at>?2 ORDER BY at LIMIT 5000")?;
        let track = q.query_map([id, now_ms() - 7 * 24 * HOUR_MS], |r| {
            Ok(sm_core::TrackPoint { at: r.get(0)?, lat: r.get(1)?, lon: r.get(2)?, source: r.get(3)?,
                status: sm_core::UnitStatus::parse(&r.get::<_, String>(4)?).unwrap_or_default(), label: r.get(5)?, incident_id: r.get(6)?, call_id: r.get(7)? })
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        let incidents = db::incidents(c, "WHERE i.id IN (SELECT incident_id FROM incident_units WHERE unit_id=?1) ORDER BY i.opened_at DESC LIMIT 50", &[&id])?;
        let calls = db::calls(c, "WHERE c.id IN (SELECT cs.call_id FROM call_sources cs JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id WHERE r.unit_id=?1) ORDER BY c.started_at DESC LIMIT 50", &[&id])?;
        Ok(Some(json!({ "unit": u, "track": track, "incidents": incidents, "calls": calls })))
    }).await?;
    v.map(Json).ok_or_else(|| ApiError::not_found("unit"))
}

async fn systems(State(app): S, _: Viewer) -> ApiResult<Value> {
    let list = app.db.read_async(|c| {
        let mut q = c.prepare_cached("SELECT id,key,name,kind,last_call_at FROM systems ORDER BY name")?;
        Ok(q.query_map([], |r| Ok(sm_core::System { id: r.get(0)?, key: r.get(1)?, name: r.get(2)?, kind: sm_core::SourceKind::parse(&r.get::<_, String>(3)?).unwrap_or_default(), last_call_at: r.get(4)? }))?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "systems": list })))
}
async fn talkgroups(State(app): S, _: Viewer) -> ApiResult<Value> {
    let list = app.db.read_async(|c| db::talkgroups(c, "ORDER BY t.system_id,t.tgid", &[])).await?;
    Ok(Json(json!({ "talkgroups": list })))
}

async fn stats(State(app): S, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Value> {
    let since = h.since(24.0);
    let v = app.db.read_async(move |c| {
        let one = |sql: &str| -> anyhow::Result<i64> { Ok(c.query_row(sql, [since], |r| r.get(0))?) };
        let rows = |sql: &str, f: fn(&rusqlite::Row) -> rusqlite::Result<Value>| -> anyhow::Result<Vec<Value>> { Ok(c.prepare_cached(sql)?.query_map([since], f)?.collect::<rusqlite::Result<_>>()?) };
        Ok(json!({
            "calls": one("SELECT COUNT(*) FROM calls WHERE started_at>=?1")?,
            "mapped": one("SELECT COUNT(*) FROM calls WHERE started_at>=?1 AND lat IS NOT NULL")?,
            "transcribed": one("SELECT COUNT(*) FROM calls WHERE started_at>=?1 AND transcript<>''")?,
            "incidents": one("SELECT COUNT(*) FROM incidents WHERE opened_at>=?1 AND merged_into IS NULL")?,
            "activeUnits": one("SELECT COUNT(*) FROM units WHERE last_heard_at>=?1")?,
            "perHour": rows("SELECT started_at/3600000*3600000,COUNT(*),COUNT(lat) FROM calls WHERE started_at>=?1 GROUP BY 1 ORDER BY 1",
                |r| Ok(json!({ "at": r.get::<_, i64>(0)?, "calls": r.get::<_, i64>(1)?, "mapped": r.get::<_, i64>(2)? })))?,
            "topTalkgroups": rows("SELECT COALESCE(NULLIF(t.label,''),'TG '||c.tgid),COALESCE(t.service,'other'),COUNT(*) FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid
                WHERE c.started_at>=?1 GROUP BY c.system_id,c.tgid ORDER BY 3 DESC LIMIT 12", |r| Ok(json!({ "label": r.get::<_, String>(0)?, "service": r.get::<_, String>(1)?, "calls": r.get::<_, i64>(2)? })))?,
            "categories": rows("SELECT category,COUNT(*) FROM calls WHERE started_at>=?1 AND category IS NOT NULL GROUP BY 1 ORDER BY 2 DESC",
                |r| Ok(json!({ "category": r.get::<_, String>(0)?, "calls": r.get::<_, i64>(1)? })))?,
        }))
    }).await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Minutes {
    minutes: Option<i64>,
}
async fn pace(State(app): S, _: Viewer, Query(q): Query<Minutes>) -> ApiResult<Value> {
    let list = app.db.read_async(move |c| crate::reception::pace(c, now_ms(), q.minutes.unwrap_or(1))).await?;
    Ok(Json(json!({ "systems": list })))
}

#[derive(Deserialize)]
struct Limit {
    limit: Option<i64>,
}
async fn alerts(State(app): S, _: Viewer, Query(q): Query<Limit>) -> ApiResult<Value> {
    let list = app.db.read_async(move |c| {
        let mut s = c.prepare_cached("SELECT id,at,rule_id,rule_name,title,body,call_id,incident_id FROM alerts ORDER BY at DESC LIMIT ?1")?;
        Ok(s.query_map([page(q.limit, 50)], |r| Ok(sm_core::events::AlertHit { id: r.get(0)?, at: r.get(1)?, rule_id: r.get(2)?, rule_name: r.get(3)?, title: r.get(4)?, body: r.get(5)?,
            call_id: r.get(6)?, incident_id: r.get(7)?, sound: false }))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    Ok(Json(json!({ "alerts": list })))
}

/// The hour's incidents, worst first. Stored facts only, so it's instant and needs no AI.
fn summary_items(c: &Connection, since: i64, only: &[String]) -> anyhow::Result<Vec<Value>> {
    let heard_on = format!("EXISTS(SELECT 1 FROM calls c WHERE {} AND c.system_id||':'||c.tgid IN (SELECT value FROM json_each(?2)))", db::calls_of("i.id"));
    let list = db::incidents(c, &format!("WHERE i.updated_at>=?1 AND i.merged_into IS NULL AND i.priority<>'p4' AND (?2='[]' OR {heard_on}) ORDER BY i.priority, i.updated_at DESC LIMIT 12"), &[&since, &serde_json::to_string(only)?])?;
    list.into_iter().map(|i| {
        let call: Option<i64> = c.query_row(&format!("SELECT c.id FROM calls c WHERE {} ORDER BY c.started_at LIMIT 1", db::calls_of("?1")), [i.id], |r| r.get(0)).optional()?;
        let title = match &i.address { Some(a) => format!("{} at {a}", i.incident_type), None => i.incident_type.clone() };
        let units: Vec<&str> = i.units.iter().map(|u| u.name.as_str()).take(6).collect();
        let detail = i.summary.clone().unwrap_or_else(|| if units.is_empty() { format!("Heard on {}.", i.talkgroups.join(", ")) } else { format!("{} assigned.", units.join(", ")) });
        Ok(json!({ "priority": i.priority, "title": title, "detail": detail, "at": i.opened_at, "callId": call, "incidentId": i.id }))
    }).collect()
}
async fn summary(State(app): S, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Value> {
    if h.hours.unwrap_or(1.0) == 1.0 {
        let ready = app.summary.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(v) = ready.filter(|v| now_ms() - v["at"].as_i64().unwrap_or(0) < 20 * 60_000) {
            return Ok(Json(v));
        }
    }
    let since = h.since(1.0);
    let only = app.cfg.get().ai.summary_talkgroups.clone();
    let items = app.db.read_async(move |c| summary_items(c, since, &only)).await?;
    Ok(Json(json!({ "at": now_ms(), "ai": false, "items": items })))
}

#[derive(Deserialize)]
struct Ask {
    question: String,
    hours: Option<f64>,
}
async fn ask(State(app): S, Viewer(user): Viewer, Json(a): Json<Ask>) -> ApiResult<Value> {
    // An answer costs money or computing time.
    let Some(user) = user else { return Err(ApiError::new(StatusCode::UNAUTHORIZED, "Sign in to ask questions.")) };
    let question: String = a.question.trim().chars().take(500).collect();
    if question.is_empty() {
        return Err(ApiError::bad("Type a question first."));
    }
    if app.cfg.get().ai.provider == "off" {
        return Err(ApiError::bad("Questions need an AI. An admin can turn one on in Settings > AI."));
    }
    if !app.throttle.allow(&format!("ask:{}", user.id), 10) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Lots of questions right now. Try again in a minute."));
    }
    let since = now_ms() - (a.hours.unwrap_or(8.0).clamp(0.25, 72.0) * HOUR_MS as f64) as i64;
    let budget = app.cfg.get().ai.context_tokens.clamp(2048, 65_536) as usize * 2; // characters: about half the window
    let words = question.clone();
    let context = app.db.read_async(move |c| {
        // Calls matching the question's words first, then the most serious and the latest.
        let terms: Vec<String> = words.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).map(|w| format!("\"{w}\"")).collect();
        let mut picked = if terms.is_empty() { vec![] } else {
            db::calls(c, "WHERE c.started_at>=?1 AND c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?2) ORDER BY c.started_at DESC LIMIT 60", &[&since, &terms.join(" OR ")])?
        };
        for more in db::calls(c, "WHERE c.started_at>=?1 AND c.transcript<>'' ORDER BY COALESCE(c.priority,'p9'), c.started_at DESC LIMIT 150", &[&since])? {
            if !picked.iter().any(|p| p.id == more.id) {
                picked.push(more);
            }
        }
        let (mut used, mut lines) = (0, vec![]);
        for p in picked {
            let mins = (now_ms() - p.started_at) / 60_000;
            let place = p.placement.as_ref().map(|x| format!(" | {}", x.label)).unwrap_or_default();
            let line = format!("[#{}] {mins} min ago | {}{place} | {}", p.id, p.tg_label, p.transcript);
            used += line.len();
            if used > budget {
                break;
            }
            lines.push((p.started_at, line));
        }
        lines.sort();
        Ok(lines.into_iter().map(|l| l.1).collect::<Vec<_>>().join("\n"))
    }).await?;
    if context.is_empty() {
        return Ok(Json(json!({ "answer": "No calls were transcribed in that time.", "callIds": [] })));
    }
    let answer = app.ai.ask(&question, &context).await.map_err(|e| ApiError::upstream(&e))?;
    let ids: Vec<i64> = answer.split('#').skip(1).filter_map(|s| s.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).filter(|id| context.contains(&format!("[#{id}]"))).collect();
    let mut seen = std::collections::HashSet::new();
    Ok(Json(json!({ "answer": answer, "callIds": ids.into_iter().filter(|i| seen.insert(*i)).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
}
async fn search(State(app): S, Viewer(user): Viewer, Query(s): Query<SearchQuery>) -> ApiResult<Value> {
    let q: String = s.q.trim().chars().take(100).collect();
    if q.len() < 2 {
        return Ok(Json(json!({ "places": [], "calls": [], "incidents": [], "units": [], "talkgroups": [], "plates": [] })));
    }
    let (words, pattern) = (fts(&q), like(&q));
    let (typed, is_member) = (q.clone(), user.is_some());
    let found = app.db.read_async(move |c| {
        let calls = match words { Some(w) => db::calls(c, "WHERE c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?1) ORDER BY c.started_at DESC LIMIT 8", &[&w])?, None => vec![] };
        Ok((calls,
            db::incidents(c, "WHERE i.merged_into IS NULL AND (i.incident_type LIKE ?1 ESCAPE '\\' OR i.address LIKE ?1 ESCAPE '\\') ORDER BY i.opened_at DESC LIMIT 6", &[&pattern])?,
            db::units(c, "WHERE u.name LIKE ?1 ESCAPE '\\' OR u.key LIKE ?1 ESCAPE '\\' ORDER BY u.last_heard_at DESC LIMIT 6", &[&pattern])?,
            db::talkgroups(c, "WHERE t.label LIKE ?1 ESCAPE '\\' OR t.name LIKE ?1 ESCAPE '\\' OR CAST(t.tgid AS TEXT) LIKE ?1 ORDER BY t.last_call_at DESC LIMIT 8", &[&pattern])?,
            if is_member { crate::plates::matching(crate::plates::heard(c)?, &typed).into_iter().take(5).collect() } else { vec![] }))
    });
    let (found, places) = tokio::join!(found, app.geo.search(&q, user.is_some()));
    let (calls, incidents, units, talkgroups, plates) = found?;
    Ok(Json(json!({ "places": places.unwrap_or_default(), "calls": calls, "incidents": incidents, "units": units, "talkgroups": talkgroups, "plates": plates })))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_opens_on_the_chosen_counties() {
        let county = sm_core::config::County { bbox: [-77.5, 38.9, -76.9, 39.3], ..Default::default() };
        let mut s = sm_core::config::Site { counties: vec![county], ..Default::default() };
        let (lat, lon, zoom) = view(&s);
        assert!((lat - 39.1).abs() < 0.01 && (lon + 77.2).abs() < 0.01 && (9.0..10.5).contains(&zoom), "{lat} {lon} {zoom}");
        s.zoom = 13.0;
        assert_eq!(view(&s).2, 13.0);
    }

    #[test]
    fn ranges() {
        assert_eq!(byte_range("bytes=0-99", 1000), Range::Part(0, 99));
        assert_eq!(byte_range("bytes=900-", 1000), Range::Part(900, 999));
        assert_eq!(byte_range("bytes=-100", 1000), Range::Part(900, 999));
        assert_eq!(byte_range("bytes=0-5000", 1000), Range::Part(0, 999));
        assert_eq!(byte_range("bytes=1000-", 1000), Range::Bad);
        assert_eq!(byte_range("bytes=0-", 0), Range::Bad);
        assert_eq!(byte_range("bytes=1-2,5-6", 1000), Range::Whole);
    }

    #[test]
    fn typed_operators_are_only_words() {
        assert_eq!(fts("fire\" OR NEAR(x)").unwrap(), "\"fire\"* \"OR\"* \"NEAR\"* \"x\"*");
        assert_eq!(fts("  \"*( "), None);
        let (f, limit) = call_filter("tg=1:101&tg=2:7&q=a%27b&limit=9999&mapped=1").unwrap();
        assert_eq!((f.args.len(), limit), (5, 500));
        assert!(call_filter("before=x").is_err());
    }
}
