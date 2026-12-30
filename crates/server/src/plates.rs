//! Licence plates read out over the air: where each was heard before.
//! Looking one up takes an account: a page open to everybody mustn't tell strangers where a car has been.

use crate::auth::Member;
use crate::error::{ApiError, ApiResult};
use crate::state::App;
use anyhow::Result;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_ai::rules::plates;
use sm_core::{Db, db};
use std::collections::HashMap;

/// Calls read in one go, so that nothing else waits long for the database.
const BATCH: usize = 500;
/// Heard again this much later, it's another occasion and not the same stop.
const APART_MS: i64 = 6 * 3_600_000;
const SHOWN: usize = 100;
const MAX_ASKED: usize = 50;
/// Fewer letters than this match half the list.
const SHORTEST: usize = 3;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/plates", get(list)).route("/api/plates/{plate}", get(one))
}

/// Reads the calls that are new or were changed.
pub async fn read_new(db: &Db) -> Result<()> {
    // Mostly there is nothing to do, and looking doesn't hold up whoever wants to write.
    while db.read_async(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM plates_unread)", [], |r| r.get::<_, bool>(0))?)).await? {
        db.write_async(|tx| read_batch(tx)).await?;
        tokio::task::yield_now().await;
    }
    Ok(())
}
fn read_batch(tx: &Connection) -> Result<()> {
    let calls = tx.prepare_cached("SELECT u.call_id,c.transcript FROM plates_unread u JOIN calls c ON c.id=u.call_id ORDER BY 1 DESC LIMIT ?1")?
        .query_map([BATCH as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    for (id, said) in calls {
        tx.prepare_cached("DELETE FROM plates WHERE call_id=?1")?.execute([id])?;
        for p in plates::find(&said) {
            tx.prepare_cached("INSERT OR IGNORE INTO plates(call_id,plate,state) VALUES (?1,?2,?3)")?.execute(rusqlite::params![id, p.text, p.state])?;
        }
        tx.prepare_cached("DELETE FROM plates_unread WHERE call_id=?1")?.execute([id])?;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Heard {
    plate: String,
    state: Option<String>,
    calls: usize,
    /// Separate occasions.
    times: usize,
    first_at: i64,
    last_at: i64,
    /// Only when asked for certain plates: the latest incidents it was part of.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    incidents: Vec<Part>,
}
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Part {
    id: i64,
    incident_type: String,
    address: Option<String>,
    opened_at: i64,
}
fn incidents_of(c: &Connection, plate: &str) -> Result<Vec<Part>> {
    Ok(c.prepare_cached("SELECT DISTINCT i.id,i.incident_type,i.address,i.opened_at FROM plates p JOIN calls c ON c.id=p.call_id JOIN incidents i ON i.id=c.incident_id WHERE p.plate=?1 AND i.merged_into IS NULL ORDER BY i.opened_at DESC LIMIT 6")?
        .query_map([plate], |r| Ok(Part { id: r.get(0)?, incident_type: r.get(1)?, address: r.get(2)?, opened_at: r.get(3)? }))?.collect::<rusqlite::Result<_>>()?)
}

/// Every plate heard, the latest first.
pub(crate) fn heard(c: &Connection) -> Result<Vec<Heard>> {
    let mut by: HashMap<String, Heard> = HashMap::new();
    let mut q = c.prepare_cached("SELECT p.plate,p.state,c.started_at FROM plates p JOIN calls c ON c.id=p.call_id ORDER BY c.started_at")?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let (plate, state, at): (String, Option<String>, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let h = by.entry(plate.clone()).or_insert(Heard { plate, state: None, calls: 0, times: 0, first_at: at, last_at: at, incidents: vec![] });
        if h.calls == 0 || at - h.last_at > APART_MS {
            h.times += 1;
        }
        h.calls += 1;
        h.last_at = at;
        h.state = state.or(h.state.take());
    }
    let mut all: Vec<Heard> = by.into_values().collect();
    all.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| a.plate.cmp(&b.plate)));
    Ok(all)
}

/// The same but for one letter or digit: another, one more or one less. Radio speech is misheard about that often.
fn is_close(a: &str, b: &str) -> bool {
    let (a, b) = if a.len() <= b.len() { (a.as_bytes(), b.as_bytes()) } else { (b.as_bytes(), a.as_bytes()) };
    let same = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    match b.len() - a.len() {
        0 => same < a.len() && a[same + 1..] == b[same + 1..],
        1 => a[same..] == b[same + 1..],
        _ => false,
    }
}

pub(crate) fn matching(all: Vec<Heard>, typed: &str) -> Vec<Heard> {
    let want = plates::typed(typed);
    if want.len() < SHORTEST { vec![] } else { all.into_iter().filter(|h| h.plate.contains(&want)).collect() }
}

#[derive(Deserialize)]
struct Ask {
    q: Option<String>,
    /// Just these, with commas between.
    only: Option<String>,
    sort: Option<String>,
}
async fn list(State(app): State<App>, _: Member, Query(ask): Query<Ask>) -> ApiResult<Value> {
    if let Some(only) = ask.only {
        let only: Vec<String> = only.split(',').take(MAX_ASKED).map(plates::typed).collect();
        let found = app.db.read_async(move |c| {
            heard(c)?.into_iter().filter(|h| only.contains(&h.plate)).map(|h| Ok(Heard { incidents: incidents_of(c, &h.plate)?, ..h })).collect::<Result<Vec<_>>>()
        }).await?;
        return Ok(Json(json!({ "total": found.len(), "plates": found })));
    }
    let all = app.db.read_async(heard).await?;
    let mut found = match &ask.q {
        Some(q) if !q.trim().is_empty() => matching(all, q),
        _ => all,
    };
    if ask.sort.as_deref() == Some("often") {
        found.retain(|h| h.times > 1);
        found.sort_by_key(|h| std::cmp::Reverse((h.times, h.last_at)));
    }
    let total = found.len();
    found.truncate(SHOWN);
    Ok(Json(json!({ "plates": found, "total": total })))
}

async fn one(State(app): State<App>, _: Member, Path(plate): Path<String>) -> ApiResult<Value> {
    let plate = plates::typed(&plate);
    let v = app.db.read_async(move |c| {
        let all = heard(c)?;
        let similar: Vec<&Heard> = all.iter().filter(|h| is_close(&h.plate, &plate)).take(12).collect();
        let Some(h) = all.iter().find(|h| h.plate == plate) else { return Ok(None) };
        let calls = db::calls(c, &format!("WHERE c.id IN (SELECT call_id FROM plates WHERE plate=?1) ORDER BY c.started_at DESC LIMIT {SHOWN}"), &[&plate])?;
        let incidents = db::incidents(c, "WHERE i.merged_into IS NULL AND i.id IN (SELECT c.incident_id FROM plates p JOIN calls c ON c.id=p.call_id WHERE p.plate=?1) ORDER BY i.opened_at DESC LIMIT 50", &[&plate])?;
        Ok(Some(json!({ "heard": h, "similar": similar, "calls": calls, "incidents": incidents })))
    }).await?;
    v.map(Json).ok_or_else(|| ApiError::not_found("plate"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn open() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        db.write(|tx| Ok(tx.execute_batch("INSERT INTO systems(id,key,name,kind) VALUES (1,'a','A','generic')")?)).unwrap();
        (dir, db)
    }
    fn call(db: &Db, id: i64, at: i64, said: &str) {
        db.write(|tx| Ok(tx.execute("INSERT INTO calls(id,system_id,tgid,started_at,received_at,kind,transcript) VALUES (?1,1,1,?2,?2,'generic',?3)", rusqlite::params![id, at, said])?)).unwrap();
    }

    #[tokio::test]
    async fn a_plate_is_found_wherever_it_was_heard() {
        let (_dir, db) = open();
        call(&db, 1, 0, "Texas tag x ray william frank 4418");
        call(&db, 2, HOUR, "that comes back clear, x ray William Frank 4418");
        call(&db, 3, 30 * HOUR, "Tag X-ray, William, Frank, 4, 4, 1, 8 again");
        call(&db, 4, 31 * HOUR, "Tag x ray william sam 4418");
        call(&db, 5, 32 * HOUR, "Engine 7 on scene");
        read_new(&db).await.unwrap();
        let all = db.read(heard).unwrap();
        assert_eq!(all.iter().map(|h| (h.plate.as_str(), h.calls, h.times)).collect::<Vec<_>>(), [("XWS4418", 1, 1), ("XWF4418", 3, 2)]);
        assert_eq!(all[1].state.as_deref(), Some("texas"));
        assert!(is_close(&all[0].plate, &all[1].plate));
        assert_eq!(matching(all.clone(), "x-ray william f").len(), 1);
        assert_eq!(matching(all.clone(), "4418").len(), 2);
        assert!(matching(all, "4").is_empty());
    }

    #[tokio::test]
    async fn a_corrected_or_deleted_call_is_read_again() {
        let (_dir, db) = open();
        call(&db, 1, 0, "Tag Tom Nora William 4418");
        call(&db, 2, 0, "Tag Tom Nora William 4418");
        read_new(&db).await.unwrap();
        db.write(|tx| Ok(tx.execute_batch("UPDATE calls SET transcript='Tag Tom Nora Sam 4418' WHERE id=1; DELETE FROM calls WHERE id=2")?)).unwrap();
        read_new(&db).await.unwrap();
        assert_eq!(db.read(heard).unwrap().into_iter().map(|h| h.plate).collect::<Vec<_>>(), ["TNS4418"]);
    }

    #[tokio::test]
    async fn the_incidents_a_plate_was_part_of() {
        let (_dir, db) = open();
        call(&db, 1, 0, "Tag Tom Nora William 4418");
        call(&db, 2, HOUR, "Tag Tom Nora William 4418");
        read_new(&db).await.unwrap();
        db.write(|tx| Ok(tx.execute_batch("INSERT INTO incidents(id,opened_at,updated_at,incident_type,category,priority,status,service) VALUES (7,0,0,'Hit and run','traffic','p2','closed','police'); UPDATE calls SET incident_id=7")?)).unwrap();
        let of = db.read(|c| incidents_of(c, "TNW4418")).unwrap();
        assert_eq!(of.iter().map(|i| (i.id, i.incident_type.as_str())).collect::<Vec<_>>(), [(7, "Hit and run")]);
        assert!(db.read(|c| incidents_of(c, "TNW4419")).unwrap().is_empty());
    }

    #[test]
    fn one_letter_apart() {
        assert!(is_close("ABC1234", "ABD1234") && is_close("ABC123", "ABC1234") && is_close("1ABC123", "ABC123"));
        assert!(!is_close("ABC1234", "ABC1234") && !is_close("ABC1234", "ABD1235") && !is_close("ABC12", "ABC1234"));
    }
}
