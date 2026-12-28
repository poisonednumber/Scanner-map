//! Deleting many calls at once, and taking it back for a day.

use crate::auth::Admin;
use crate::{ApiError, ApiResult, App, S};
use axum::extract::State;
use axum::{Json, Router, routing::{get, post}};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, ToSql, Transaction};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{Event, now_ms};

const UNDO_MS: i64 = 86_400_000;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/purge", get(latest).post(purge)).route("/api/purge/undo", post(undo))
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct What {
    dry_run: bool,
    from: Option<i64>,
    to: Option<i64>,
    tg: Vec<String>,
    service: Option<String>,
    category: Option<String>,
    keep_starred: Option<bool>,
}

/// Everything after "FROM calls c LEFT JOIN talkgroups t ...", with the values to bind.
fn filter(w: &What) -> Result<(String, Vec<Sql>), ApiError> {
    let (mut parts, mut args): (Vec<String>, Vec<Sql>) = (vec!["1".into()], vec![]);
    let mut add = |sql: &str, v: Sql| { parts.push(sql.into()); args.push(v); };
    w.from.into_iter().for_each(|v| add("c.started_at >= ?", v.into()));
    w.to.into_iter().for_each(|v| add("c.started_at < ?", v.into()));
    w.service.iter().filter(|s| !s.is_empty()).for_each(|v| add("COALESCE(t.service,'other') = ?", v.clone().into()));
    w.category.iter().filter(|s| !s.is_empty()).for_each(|v| add("c.category = ?", v.clone().into()));
    if w.keep_starred.unwrap_or(true) {
        parts.push("c.starred = 0".into());
    }
    if !w.tg.is_empty() {
        for tg in &w.tg {
            let (s, t) = crate::read::tg_pair(tg)?;
            args.extend([s.into(), t.into()]);
        }
        parts.push(format!("({})", vec!["(c.system_id = ? AND c.tgid = ?)"; w.tg.len()].join(" OR ")));
    }
    Ok((parts.join(" AND "), args))
}
fn refs(args: &[Sql]) -> Vec<&dyn ToSql> {
    args.iter().map(|a| a as &dyn ToSql).collect()
}

const FROM: &str = "FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE";

pub(crate) fn columns(c: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    c.prepare("SELECT name FROM pragma_table_info(?1)")?.query_map([table], |r| r.get(0))?.collect()
}
/// `json_object('a',x.a,'b',x.b)`: whole rows, whatever columns later versions add.
pub(crate) fn as_json(cols: &[String], alias: &str) -> String {
    format!("json_object({})", cols.iter().map(|c| format!("'{c}',{alias}.\"{c}\"")).collect::<Vec<_>>().join(","))
}

pub(crate) fn to_trash(tx: &Transaction, filter: &str, args: &[Sql], now: i64) -> anyhow::Result<(i64, usize)> {
    let batch: i64 = tx.query_row("SELECT COALESCE(MAX(batch),0)+1 FROM trash", [], |r| r.get(0))?;
    let (calls, sources) = (as_json(&columns(tx, "calls")?, "c"), as_json(&columns(tx, "call_sources")?, "s"));
    let n = tx.execute(&format!("INSERT INTO trash(call_id,batch,at,call,sources) SELECT c.id,{batch},{now},{calls},
        (SELECT json_group_array({sources}) FROM call_sources s WHERE s.call_id=c.id) {FROM} {filter}"), refs(args).as_slice())?;
    tx.execute("DELETE FROM calls WHERE id IN (SELECT call_id FROM trash WHERE batch=?1)", [batch])?;
    Ok((batch, n))
}

pub(crate) fn restore(tx: &Transaction, batch: i64) -> anyhow::Result<usize> {
    let list = |cols: &[String]| cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(",");
    let (calls, sources) = (columns(tx, "calls")?, columns(tx, "call_sources")?);
    let from = |cols: &[String], json: &str| cols.iter().map(|c| match c.as_str() {
        // The incident may be gone by now.
        "incident_id" => format!("(SELECT id FROM incidents WHERE id=json_extract({json},'$.incident_id'))"),
        c => format!("json_extract({json},'$.\"{c}\"')"),
    }).collect::<Vec<_>>().join(",");
    let n = tx.execute(&format!("INSERT INTO calls({}) SELECT {} FROM trash WHERE batch=?1", list(&calls), from(&calls, "call")), [batch])?;
    tx.execute(&format!("INSERT INTO call_sources({}) SELECT {} FROM trash, json_each(trash.sources) e WHERE batch=?1", list(&sources), from(&sources, "e.value")), [batch])?;
    tx.execute("DELETE FROM trash WHERE batch=?1", [batch])?;
    Ok(n)
}

async fn purge(State(app): S, Admin(user): Admin, Json(w): Json<What>) -> ApiResult<Value> {
    let (filter, args) = filter(&w)?;
    let dry = w.dry_run;
    let (calls, bytes, batch) = app.db.write_async(move |tx| {
        let (n, bytes): (i64, i64) = tx.query_row(&format!("SELECT COUNT(*),COALESCE(SUM(c.audio_bytes),0) {FROM} {filter}"), refs(&args).as_slice(), |r| Ok((r.get(0)?, r.get(1)?)))?;
        let batch = if dry || n == 0 { None } else { Some(to_trash(tx, &filter, &args, now_ms())?.0) };
        Ok((n, bytes, batch))
    }).await?;
    if batch.is_some() {
        tracing::info!("{} deleted {calls} calls; this can be undone for a day", user.username);
        app.bus.send(Event::DataChanged);
    }
    Ok(Json(json!({ "calls": calls, "audioBytes": bytes, "batch": batch })))
}

async fn latest(State(app): S, _: Admin) -> ApiResult<Value> {
    let undo = app.db.read_async(|c| {
        Ok(c.query_row("SELECT batch,MIN(at),COUNT(*) FROM trash WHERE at>?1 GROUP BY batch ORDER BY batch DESC LIMIT 1", [now_ms() - UNDO_MS],
            |r| Ok(json!({ "batch": r.get::<_, i64>(0)?, "at": r.get::<_, i64>(1)?, "calls": r.get::<_, i64>(2)? }))).optional()?)
    }).await?;
    Ok(Json(json!({ "undo": undo })))
}

#[derive(Deserialize)]
struct Batch {
    batch: i64,
}
async fn undo(State(app): S, _: Admin, Json(b): Json<Batch>) -> ApiResult<Value> {
    let n = app.db.write_async(move |tx| restore(tx, b.batch)).await?;
    if n == 0 {
        return Err(ApiError::bad("These calls can't be brought back any more."));
    }
    app.bus.send(Event::DataChanged);
    Ok(Json(json!({ "calls": n })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{Db, SourceKind, db};

    #[test]
    fn purged_calls_come_back_whole() {
        let dir = tempfile::tempdir().unwrap();
        let d = Db::open(&dir.path().join("t.db")).unwrap();
        let all = || d.read(|c| db::calls(c, "ORDER BY c.id", &[])).unwrap().iter().map(|c| json!(c)).collect::<Vec<Value>>();
        d.write(|tx| {
            let s = db::system_id(tx, "a", "A", SourceKind::Demo)?;
            tx.execute("INSERT INTO incidents(id,opened_at,updated_at,incident_type) VALUES(5,1,1,'Fire')", [])?;
            for (tg, at, starred) in [(1, 100, 0), (1, 200, 1), (2, 300, 0)] {
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,transcript,tones,placement,lat,lon,incident_id,starred,audio_path,audio_bytes)
                    VALUES(?1,?2,?3,?3,'demo','He said \"help\" at Fenton','[{\"x\":1}]','{\"lat\":1.5,\"lon\":2.0,\"label\":\"Fenton St\"}',1.5,2.0,5,?4,'a/b.mp3',10)", rusqlite::params![s, tg, at, starred])?;
                tx.execute("INSERT INTO call_sources(call_id,seq,system_id,radio_id,pos_ms,alias,at) VALUES(?1,0,?2,7,0,'E7',1)", [tx.last_insert_rowid(), s])?;
            }
            Ok(())
        }).unwrap();
        let before = all();
        let (sql, args) = filter(&What { tg: vec!["1:1".into()], ..Default::default() }).unwrap();
        assert_eq!(d.write(|tx| to_trash(tx, &sql, &args, 1)).unwrap(), (1, 1), "the starred one stays");
        assert_eq!(all(), before[1..]);
        let (sql, args) = filter(&What { from: Some(250), keep_starred: Some(false), ..Default::default() }).unwrap();
        assert_eq!(d.write(|tx| to_trash(tx, &sql, &args, 1)).unwrap(), (2, 1));
        // A new call mustn't take a deleted one's number.
        d.write(|tx| Ok(tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind) VALUES(1,9,1,1,'demo')", [])?)).unwrap();
        assert_eq!(all().last().unwrap()["id"], 4);
        assert_eq!(d.write(|tx| restore(tx, 1)).unwrap() + d.write(|tx| restore(tx, 2)).unwrap(), 2);
        assert_eq!(all()[..3], before[..]);
        let found = |q: &'static str| d.read(|c| db::calls(c, "WHERE c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?1)", &[&q])).unwrap().len();
        assert_eq!(found("fenton"), 3, "and can be searched again");
        assert_eq!(d.write(|tx| restore(tx, 1)).unwrap(), 0);
    }
}
