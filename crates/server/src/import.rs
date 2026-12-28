//! Talkgroups from files, pasted tables, this computer's recorders and RadioReference.

use crate::auth::Setup;
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{DefaultBodyLimit, FromRequest, Multipart, Query, Request, State};
use axum::http::header;
use axum::{Json, Router, routing::{get, post}};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_core::{Db, SourceKind, db};
use sm_ingest::{TalkgroupImport, talkgroups};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

const FILE_LIMIT: usize = 32 * 1024 * 1024;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/import/found", get(found))
        .route("/api/import/preview", post(preview))
        .route("/api/import/apply", post(apply_route))
        .route("/api/import/online", get(online))
        .route("/api/import/rr", post(radio_reference))
        .route("/api/import/old", get(old_copies).post(bring_over))
        .layer(DefaultBodyLimit::max(FILE_LIMIT))
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct Applied {
    pub added: usize,
    pub updated: usize,
}

/// Stores talkgroups and radio names. What someone typed by hand is never overwritten.
/// `into` puts them in an existing system instead of the one they name.
pub async fn apply(db: &Db, import: TalkgroupImport, into: Option<i64>) -> anyhow::Result<Applied> {
    db.write_async(move |tx| {
        let system = match into {
            Some(id) => id,
            None => db::system_id(tx, &import.system_key, &import.system_name, SourceKind::Other)?,
        };
        let mut n = Applied::default();
        let mut origin = tx.prepare_cached("SELECT origin FROM talkgroups WHERE system_id=?1 AND tgid=?2")?;
        let mut put = tx.prepare_cached("INSERT INTO talkgroups(system_id,tgid,label,name,tag,grp,service,role,area,origin) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,'import')
            ON CONFLICT DO UPDATE SET label=excluded.label,name=excluded.name,tag=excluded.tag,grp=excluded.grp,service=excluded.service,role=excluded.role,
            area=CASE WHEN excluded.area='' THEN area ELSE excluded.area END,origin='import' WHERE origin<>'user' AND (label,name,tag,grp,origin)<>(excluded.label,excluded.name,excluded.tag,excluded.grp,'import')")?;
        for t in &import.talkgroups {
            let known: Option<String> = origin.query_row(params![system, t.tgid], |r| r.get(0)).optional()?;
            let changed = put.execute(params![system, t.tgid, t.label, t.name, t.tag, t.group, t.service.as_str(), t.role.as_str(), t.area])?;
            if known.is_none() { n.added += changed } else { n.updated += changed }
        }
        let mut radio = tx.prepare_cached("INSERT INTO radios(system_id,radio_id,alias,origin) VALUES(?1,?2,?3,'import') ON CONFLICT DO UPDATE SET alias=excluded.alias,origin='import' WHERE origin<>'user'")?;
        for (id, alias) in import.radios.iter().filter(|(_, a)| !a.trim().is_empty()) {
            radio.execute(params![system, id, alias.trim()])?;
        }
        Ok(n)
    }).await
}

async fn found(State(_): S, _: Setup) -> ApiResult<Value> {
    let list = tokio::task::spawn_blocking(talkgroups::find_local).await?;
    Ok(Json(json!({ "found": list })))
}

#[derive(Deserialize)]
struct Zip {
    zip: String,
}
/// The radio systems RadioReference lists for the county a ZIP code is in.
async fn online(State(_): S, _: Setup, Query(z): Query<Zip>) -> ApiResult<Value> {
    let area = talkgroups::website::area(&z.zip).await.map_err(|e| ApiError::bad(format!("{e:#}")))?;
    Ok(Json(serde_json::to_value(area)?))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Source {
    text: Option<String>,
    path: Option<String>,
    /// A system on RadioReference, from `/api/import/online`.
    sid: Option<i64>,
    system_id: Option<i64>,
    system_key: Option<String>,
    system_name: Option<String>,
    #[serde(skip)]
    file: Option<(String, Vec<u8>)>,
}

/// A form with a file, or JSON.
async fn source(req: Request) -> Result<Source, ApiError> {
    let form = req.headers().get(header::CONTENT_TYPE).and_then(|h| h.to_str().ok()).is_some_and(|t| t.starts_with("multipart/"));
    if !form {
        return Ok(Json::<Source>::from_request(req, &()).await.map_err(|e| ApiError::bad(e.body_text()))?.0);
    }
    let bad = |_| ApiError::bad("The file didn't arrive complete, or it's larger than 32 MB.");
    let mut m = Multipart::from_request(req, &()).await.map_err(|_| ApiError::bad("Choose a file first."))?;
    let mut s = Source::default();
    while let Some(part) = m.next_field().await.map_err(bad)? {
        let (name, file) = (part.name().unwrap_or_default().to_string(), part.file_name().unwrap_or("file").to_string());
        let data = part.bytes().await.map_err(bad)?;
        let text = || Some(String::from_utf8_lossy(&data).trim().to_string()).filter(|t| !t.is_empty());
        match name.as_str() {
            "file" => s.file = Some((file, data.to_vec())),
            "systemId" => s.system_id = text().and_then(|t| t.parse().ok()),
            "systemKey" => s.system_key = text(),
            "systemName" => s.system_name = text(),
            _ => {}
        }
    }
    Ok(s)
}

impl Source {
    async fn parse(&mut self) -> Result<talkgroups::Parsed, ApiError> {
        if let Some(sid) = self.sid.take() {
            let system = talkgroups::website::talkgroups(sid).await.map_err(|e| ApiError::bad(format!("{e:#}")))?;
            return Ok(talkgroups::Parsed { kind: "radioreference".into(), systems: vec![system], notes: vec![] });
        }
        let (name, bytes) = if let Some(f) = self.file.take() { f } else if let Some(t) = self.text.take() { ("pasted".to_string(), t.into_bytes()) } else if let Some(p) = self.path.take() {
            // Only files we found ourselves: this route must not read anything else on the computer.
            let wanted = PathBuf::from(&p);
            let list = tokio::task::spawn_blocking(talkgroups::find_local).await?;
            if !list.iter().any(|f| wanted.as_path() == std::path::Path::new(&f.path)) {
                return Err(ApiError::bad("That file isn't one of those found on this computer."));
            }
            let bytes = tokio::fs::read(&wanted).await.map_err(|e| ApiError::bad(format!("{p} can't be read: {e}")))?;
            (p, bytes)
        } else {
            return Err(ApiError::bad("Choose a file or paste a table first."));
        };
        tokio::task::spawn_blocking(move || talkgroups::parse(&bytes, &name)).await?.map_err(|e| ApiError::bad(format!("{e:#}")))
    }
}

async fn preview(State(app): S, _: Setup, req: Request) -> ApiResult<Value> {
    let parsed = source(req).await?.parse().await?;
    let ids: std::collections::HashSet<i64> = parsed.systems.iter().flat_map(|s| s.talkgroups.iter().map(|t| t.tgid)).collect();
    let mut v = shown(&parsed.kind, &parsed.systems);
    v["notes"] = json!(parsed.notes);
    if let Some((system, known, heard)) = app.db.read_async(move |c| best_match(c, &ids)).await? {
        v["match"] = json!({ "systemId": system, "known": known, "heard": heard });
    } else {
        // Calls came in, but this list has next to none of their talkgroups: likely another system's page.
        v["mismatch"] = app.db.read_async(|c| Ok(c.query_row("SELECT COUNT(*)>=3 FROM talkgroups WHERE last_call_at IS NOT NULL", [], |r| r.get::<_, bool>(0))?)).await?.into();
    }
    Ok(Json(v))
}

/// The radio system whose talkgroups, as heard so far, are mostly in this list: (id, in the list, heard).
fn best_match(c: &rusqlite::Connection, ids: &std::collections::HashSet<i64>) -> anyhow::Result<Option<(i64, usize, usize)>> {
    let heard: Vec<(i64, i64)> = c.prepare("SELECT system_id,tgid FROM talkgroups WHERE last_call_at IS NOT NULL")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut count = std::collections::BTreeMap::<i64, (usize, usize)>::new();
    for (system, tgid) in heard {
        let n = count.entry(system).or_default();
        n.0 += usize::from(ids.contains(&tgid));
        n.1 += 1;
    }
    Ok(count.into_iter().filter(|(_, (known, heard))| *known > 0 && known * 2 >= *heard).max_by_key(|(_, (known, _))| *known).map(|(s, (k, h))| (s, k, h)))
}

fn shown(kind: &str, systems: &[TalkgroupImport]) -> Value {
    let list: Vec<Value> = systems.iter().map(|s| json!({ "key": s.system_key, "name": s.system_name, "talkgroups": s.talkgroups, "radios": s.radios.len() })).collect();
    json!({ "kind": kind, "systems": list })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RrRequest {
    username: String,
    password: String,
    #[serde(default)]
    app_key: String,
    op: String,
    state_id: Option<i64>,
    county_id: Option<i64>,
    zip: Option<String>,
    sid: Option<i64>,
}
/// The person's own login goes to RadioReference and nowhere else, and isn't kept.
async fn radio_reference(State(_): S, _: Setup, Json(r): Json<RrRequest>) -> ApiResult<Value> {
    let fail = |e: anyhow::Error| ApiError::bad(format!("{e:#}"));
    let need = |v: Option<i64>| v.ok_or_else(|| ApiError::bad("Choose one from the list first."));
    let rr = talkgroups::radioreference::RadioReference::new(&r.username, &r.password, &r.app_key).map_err(fail)?;
    Ok(Json(match r.op.as_str() {
        "counties" => {
            let zip = match &r.zip { Some(z) => Some(rr.zip(z).await.map_err(fail)?), None => None };
            let state = match &zip { Some(z) => z.state_id, None => need(r.state_id)? };
            let mut list = rr.counties(state).await.map_err(fail)?;
            if let Some(z) = zip {
                list.retain(|c| c.id == z.county_id);
            }
            json!({ "counties": list })
        }
        "systems" => {
            let list: Vec<Value> = rr.systems(need(r.county_id)?).await.map_err(fail)?.into_iter().map(|s| json!({ "sid": s.sid, "name": s.name, "type": s.city })).collect();
            json!({ "systems": list })
        }
        "talkgroups" => shown("radioreference", &[rr.talkgroups(need(r.sid)?).await.map_err(fail)?]),
        _ => return Err(ApiError::bad("That request isn't known.")),
    }))
}

async fn apply_route(State(app): S, _: Setup, req: Request) -> ApiResult<Applied> {
    let mut s = source(req).await?;
    let mut systems = s.parse().await?.systems;
    // A file can hold several systems; the key says which one is meant.
    if let Some(key) = &s.system_key && systems.len() > 1 {
        systems.retain(|x| &x.system_key == key);
    }
    let mut total = Applied::default();
    for mut one in systems {
        if let Some(name) = &s.system_name {
            one.system_name.clone_from(name);
            if one.system_key.is_empty() {
                one.system_key.clone_from(name);
            }
        }
        if s.system_id.is_none() && one.system_key.trim().is_empty() {
            return Err(ApiError::bad("Choose which radio system these belong to."));
        }
        let n = apply(&app.db, one, s.system_id).await?;
        total = Applied { added: total.added + n.added, updated: total.updated + n.updated };
    }
    Ok(Json(total))
}

#[derive(Deserialize)]
struct Folder {
    folder: String,
}
async fn old_copies(State(_): S, _: Setup) -> ApiResult<Value> {
    Ok(Json(json!({ "found": tokio::task::spawn_blocking(crate::old::find).await? })))
}
static BRINGING: AtomicBool = AtomicBool::new(false);
/// A million calls take a while, so this only starts it. Progress comes as the job "import".
async fn bring_over(State(app): S, _: Setup, Json(f): Json<Folder>) -> ApiResult<Value> {
    let folder = PathBuf::from(f.folder.trim().trim_matches('"'));
    let at = folder.clone();
    if !tokio::task::spawn_blocking(move || crate::old::is_copy(&at)).await? {
        return Err(ApiError::bad("There's no older Scanner Map in that folder. It's the one with botdata.db in it."));
    }
    if BRINGING.swap(true, Ordering::AcqRel) {
        return Err(ApiError::bad("An import is running already."));
    }
    tokio::spawn(async move {
        match app.hub.import_v2(&folder).await {
            Ok(said) => tracing::info!("{said}"),
            Err(e) => tracing::warn!("The import stopped: {e:#}"),
        }
        BRINGING.store(false, Ordering::Release);
    });
    Ok(Json(json!({})))
}
