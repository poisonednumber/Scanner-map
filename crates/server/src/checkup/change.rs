//! Making one fix, and taking it back. Nothing is overwritten that has changed since it was looked at.

use crate::App;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, Transaction, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sm_core::{Event, db, now_ms};

/// Who the board's log says did it.
pub(super) const BY: &str = "AI checkup";
const CHANGED: &str = "This was changed since it was looked at, so it was left alone";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(super) enum Change {
    Rows { edits: Vec<Edit> },
    /// Takes a call out of its incident.
    Move { call: i64, from: i64 },
    Merge { from: i64, into: i64 },
    Unit { id: i64 },
    /// To the trash, where they stay for a day.
    Calls { ids: Vec<i64> },
}
/// The same columns before and after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Edit {
    pub table: Table,
    pub id: i64,
    pub before: Map<String, Value>,
    pub after: Map<String, Value>,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Table {
    Calls,
    Incidents,
}
impl Table {
    fn name(self) -> &'static str {
        match self { Self::Calls => "calls", Self::Incidents => "incidents" }
    }
}
/// The only columns an edit may touch.
const COLUMNS: &[&str] = &["incident_type", "category", "priority", "summary", "lat", "lon", "placement", "address"];

fn to_sql(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer((*b).into()),
        Value::Number(n) => n.as_i64().map_or_else(|| Sql::Real(n.as_f64().unwrap_or_default()), Sql::Integer),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}
fn from_sql(v: Sql) -> Value {
    match v {
        Sql::Null | Sql::Blob(_) => Value::Null,
        Sql::Integer(i) => i.into(),
        Sql::Real(f) => json!(f),
        Sql::Text(s) => s.into(),
    }
}
/// Numbers may lose their last digit on the way through JSON.
fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) { (Some(a), Some(b)) => (a - b).abs() < 1e-9, _ => a == b }
}

/// Some columns of a row as they are now.
pub(super) fn columns(c: &Connection, table: Table, id: i64, names: &[&str]) -> Result<Map<String, Value>> {
    ensure!(names.iter().all(|n| COLUMNS.contains(n)), "that column can't be changed here");
    let row = c.query_row(&format!("SELECT {} FROM {} WHERE id=?1", names.join(","), table.name()), [id], |r| {
        names.iter().enumerate().map(|(i, n)| Ok(((*n).to_string(), from_sql(r.get(i)?)))).collect::<rusqlite::Result<Map<_, _>>>()
    }).optional()?;
    row.context("It doesn't exist any more")
}

fn write(tx: &Transaction, edits: &[Edit], back: bool) -> Result<()> {
    for e in edits {
        let (expect, set) = if back { (&e.after, &e.before) } else { (&e.before, &e.after) };
        let names: Vec<&str> = set.keys().map(String::as_str).collect();
        let now = columns(tx, e.table, e.id, &names)?;
        ensure!(names.iter().all(|n| same(&now[*n], &expect[*n])), CHANGED);
        let list = names.iter().map(|n| format!("{n}=?")).collect::<Vec<_>>().join(",");
        tx.execute(&format!("UPDATE {} SET {list} WHERE id=?", e.table.name()), params_from_iter(set.values().map(to_sql).chain([Sql::Integer(e.id)])))?;
        if e.table == Table::Incidents {
            note(tx, e.id, if back { "took back a change to this" } else { "corrected this" })?;
        }
    }
    Ok(())
}
fn note(tx: &Transaction, incident: i64, what: &str) -> Result<()> {
    tx.execute("INSERT INTO incident_events(incident_id,at,kind,text) VALUES(?1,?2,'note',?3)", params![incident, now_ms(), format!("{BY} {what}")])?;
    Ok(())
}

// ---------------------------------------------------------------- whole rows, for merges and units

/// Rows as JSON objects, whatever columns later versions add.
fn rows(c: &Connection, table: &str, filter: &str, id: i64) -> Result<Vec<Value>> {
    let cols = crate::purge::columns(c, table)?;
    let mut q = c.prepare(&format!("SELECT {} FROM {table} x WHERE {filter}", crate::purge::as_json(&cols, "x")))?;
    let list = q.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    list.iter().map(|t| Ok(serde_json::from_str(t)?)).collect()
}
fn put(tx: &Transaction, table: &str, list: &Value, verb: &str) -> Result<()> {
    let known = crate::purge::columns(tx, table)?;
    for row in list.as_array().into_iter().flatten().filter_map(Value::as_object) {
        let (names, values): (Vec<&str>, Vec<Sql>) = row.iter().filter(|(k, _)| known.contains(k)).map(|(k, v)| (k.as_str(), to_sql(v))).unzip();
        tx.execute(&format!("{verb} INTO {table}({}) VALUES({})", names.join(","), vec!["?"; names.len()].join(",")), params_from_iter(values))?;
    }
    Ok(())
}
fn ids(c: &Connection, sql: &str, id: i64) -> Result<Vec<i64>> {
    Ok(c.prepare(sql)?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// What has to be known to take a merge apart again.
fn before_merge(c: &Connection, from: i64, into: i64) -> Result<Value> {
    let get = |table, filter: &str, id| rows(c, table, filter, id);
    let incidents = [get("incidents", "id=?1", from)?, get("incidents", "id=?1", into)?].concat();
    let units = [get("incident_units", "incident_id=?1", from)?, get("incident_units", "incident_id=?1", into)?].concat();
    // Which of the two each unit was working on.
    let on = c.prepare("SELECT id,incident_id FROM units WHERE incident_id IN (?1,?2)")?.query_map([from, into], |r| Ok([r.get::<_, i64>(0)?, r.get(1)?]))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({
        "rows": incidents, "units": units, "on": on,
        "calls": ids(c, "SELECT id FROM calls WHERE incident_id=?1", from)?,
        "events": ids(c, "SELECT id FROM incident_events WHERE incident_id=?1", from)?,
    }))
}
fn unmerge(tx: &Transaction, from: i64, into: i64, was: &Value) -> Result<()> {
    let merged: Option<Option<i64>> = tx.query_row("SELECT merged_into FROM incidents WHERE id=?1", [from], |r| r.get(0)).optional()?;
    ensure!(merged == Some(Some(into)), CHANGED);
    let row = |id: i64| was["rows"].as_array().into_iter().flatten().find(|r| r["id"] == id).cloned().context("the record of this merge is damaged");
    // Written over rather than replaced: replacing a row would take what hangs on it along.
    for (id, row) in [(from, row(from)?), (into, row(into)?)] {
        let known = crate::purge::columns(tx, "incidents")?;
        let set: Vec<(&String, Sql)> = row.as_object().context("the record of this merge is damaged")?.iter().filter(|(k, _)| *k != "id" && known.contains(k)).map(|(k, v)| (k, to_sql(v))).collect();
        let list = set.iter().map(|(k, _)| format!("\"{k}\"=?")).collect::<Vec<_>>().join(",");
        tx.execute(&format!("UPDATE incidents SET {list} WHERE id=?"), params_from_iter(set.into_iter().map(|(_, v)| v).chain([Sql::Integer(id)])))?;
        tx.execute("DELETE FROM incident_units WHERE incident_id=?1", [id])?;
    }
    put(tx, "incident_units", &was["units"], "INSERT OR IGNORE")?;
    // Only units that stayed where the merge put them; the others went on to something else.
    tx.execute("UPDATE units SET incident_id=NULL WHERE incident_id=?1 AND id NOT IN (SELECT unit_id FROM incident_units WHERE incident_id=?1 AND cleared_at IS NULL)", [into])?;
    for pair in was["on"].as_array().into_iter().flatten() {
        tx.execute("UPDATE units SET incident_id=?1 WHERE id=?2 AND incident_id IS NULL AND EXISTS(SELECT 1 FROM incidents WHERE id=?1 AND closed_at IS NULL)", params![pair[1].as_i64(), pair[0].as_i64()])?;
    }
    for (table, key) in [("calls", "calls"), ("incident_events", "events")] {
        let mut back = tx.prepare(&format!("UPDATE {table} SET incident_id=?1 WHERE id=?2 AND incident_id=?3"))?;
        for id in was[key].as_array().into_iter().flatten().filter_map(Value::as_i64) {
            back.execute([from, id, into])?;
        }
    }
    tx.execute("DELETE FROM incident_events WHERE incident_id=?1 AND kind='merged' AND text LIKE ?2", params![into, format!("{BY} merged%")])?;
    note(tx, into, "took back a merge")
}

fn remove_unit(tx: &Transaction, id: i64) -> Result<Value> {
    let unit = rows(tx, "units", "id=?1", id)?;
    ensure!(!unit.is_empty(), "It doesn't exist any more");
    ensure!(unit[0]["incident_id"].is_null(), "This unit is on an open incident now, so it was left alone");
    let radios = tx.prepare("SELECT system_id,radio_id FROM radios WHERE unit_id=?1")?.query_map([id], |r| Ok([r.get::<_, i64>(0)?, r.get(1)?]))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let was = json!({ "units": unit, "on": rows(tx, "incident_units", "unit_id=?1", id)?, "track": rows(tx, "unit_track", "unit_id=?1", id)?, "radios": radios });
    tx.execute("DELETE FROM units WHERE id=?1", [id])?;
    Ok(was)
}
fn return_unit(tx: &Transaction, id: i64, was: &Value) -> Result<()> {
    let u = &was["units"][0];
    let again: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM units WHERE id=?1 OR (system_id=?2 AND key=?3))", params![id, u["system_id"].as_i64(), u["key"].as_str()], |r| r.get(0))?;
    ensure!(!again, "A unit by that name was heard again meanwhile, so there is nothing to bring back");
    put(tx, "units", &was["units"], "INSERT")?;
    // Incidents may be gone by now.
    for row in was["on"].as_array().into_iter().flatten() {
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM incidents WHERE id=?1)", [row["incident_id"].as_i64()], |r| r.get(0))? {
            put(tx, "incident_units", &json!([row]), "INSERT OR IGNORE")?;
        }
    }
    put(tx, "unit_track", &was["track"], "INSERT OR IGNORE")?;
    for r in was["radios"].as_array().into_iter().flatten() {
        tx.execute("UPDATE radios SET unit_id=?1 WHERE system_id=?2 AND radio_id=?3 AND unit_id IS NULL", params![id, r[0].as_i64(), r[1].as_i64()])?;
    }
    Ok(())
}

// ---------------------------------------------------------------- doing it

/// Makes the change. Returns what it takes to undo it.
pub(super) async fn apply(app: &App, change: &Change) -> Result<Value> {
    let c = change.clone();
    let undo = match change {
        Change::Rows { .. } | Change::Unit { .. } | Change::Calls { .. } => app.db.write_async(move |tx| match c {
            Change::Rows { edits } => write(tx, &edits, false).map(|()| Value::Null),
            Change::Unit { id } => remove_unit(tx, id),
            Change::Calls { ids } => {
                // Starred or picked up by an incident since: those stay.
                let filter = format!("c.id IN ({}) AND c.starred=0 AND c.incident_id IS NULL", vec!["?"; ids.len()].join(","));
                let (batch, n) = crate::purge::to_trash(tx, &filter, &ids.into_iter().map(Sql::Integer).collect::<Vec<_>>(), now_ms())?;
                ensure!(n > 0, "These calls are gone already, or were starred");
                Ok(json!({ "batch": batch }))
            }
            Change::Move { .. } | Change::Merge { .. } => bail!("not a plain change"),
        }).await?,
        Change::Move { call, from } => {
            let (call, from) = (*call, *from);
            let there = app.db.read_async(move |c| Ok(c.query_row("SELECT incident_id FROM calls WHERE id=?1", [call], |r| r.get::<_, Option<i64>>(0)).optional()?.flatten())).await?;
            ensure!(there == Some(from), CHANGED);
            app.cad.move_call(call, None, BY).await?;
            Value::Null
        }
        Change::Merge { from, into } => {
            let (from, into) = (*from, *into);
            let was = app.db.read_async(move |c| {
                let open: i64 = c.query_row("SELECT COUNT(*) FROM incidents WHERE id IN (?1,?2) AND closed_at IS NOT NULL AND merged_into IS NULL", [from, into], |r| r.get(0))?;
                ensure!(open == 2, CHANGED);
                before_merge(c, from, into)
            }).await?;
            app.cad.merge(from, into, BY).await?;
            was
        }
    };
    tell(app, change).await?;
    Ok(undo)
}

pub(super) async fn undo(app: &App, change: &Change, was: Value) -> Result<()> {
    if let Change::Move { call, from } = change {
        let (call, from) = (*call, *from);
        let now = app.db.read_async(move |c| Ok(c.query_row("SELECT incident_id FROM calls WHERE id=?1", [call], |r| r.get::<_, Option<i64>>(0)).optional()?)).await?;
        ensure!(now == Some(None), CHANGED);
        return app.cad.move_call(call, Some(from), BY).await;
    }
    let c = change.clone();
    app.db.write_async(move |tx| match c {
        Change::Rows { edits } => write(tx, &edits, true),
        Change::Unit { id } => return_unit(tx, id, &was),
        Change::Merge { from, into } => unmerge(tx, from, into, &was),
        Change::Calls { .. } => {
            let n = crate::purge::restore(tx, was["batch"].as_i64().unwrap_or(-1))?;
            ensure!(n > 0, "Deleted calls can be brought back for a day, and that day is over");
            Ok(())
        }
        Change::Move { .. } => Ok(()),
    }).await?;
    tell(app, change).await
}

/// Open pages follow along.
async fn tell(app: &App, change: &Change) -> Result<()> {
    let (mut calls, mut incidents, mut unit) = (vec![], vec![], None);
    match change {
        Change::Rows { edits } => edits.iter().for_each(|e| match e.table { Table::Calls => calls.push(e.id), Table::Incidents => incidents.push(e.id) }),
        Change::Merge { from, into } => incidents.extend([*from, *into]),
        Change::Unit { id } => unit = Some(*id),
        Change::Move { .. } | Change::Calls { .. } => {}
    }
    let events = app.db.read_async(move |c| {
        let mut out = vec![];
        for id in calls {
            out.extend(db::call(c, id)?.map(|x| Event::CallUpdated(Box::new(x))));
        }
        for id in incidents {
            out.extend(db::incident(c, id)?.map(|x| Event::IncidentUpdated(Box::new(x))));
        }
        if let Some(id) = unit {
            out.push(db::unit(c, id)?.map_or(Event::UnitRemoved { id }, |u| Event::UnitUpdated(Box::new(u))));
        }
        Ok(out)
    }).await?;
    events.into_iter().for_each(|e| app.bus.send(e));
    if matches!(change, Change::Calls { .. } | Change::Merge { .. }) {
        app.bus.send(Event::DataChanged);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{Bus, ConfigStore, Db, SourceKind};

    fn start() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let d = Db::open(&dir.path().join("t.db")).unwrap();
        d.write(|tx| {
            let s = db::system_id(tx, "a", "A", SourceKind::Demo)?;
            for (id, kind) in [(5, "Crash"), (6, "Injured person")] {
                tx.execute("INSERT INTO incidents(id,opened_at,updated_at,closed_at,close_reason,incident_type,status,address) VALUES(?1,?1,?1,?1,'quiet',?2,'closed','Fenton St')", params![id, kind])?;
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,incident_type,incident_id,lat,lon) VALUES(?1,1,?2,?2,'demo',?3,?2,38.99123456789012,-77.02345678901234)", params![s, id, kind])?;
                tx.execute("INSERT INTO units(id,system_id,key,name) VALUES(?1,?2,'E'||?1,'Engine '||?1)", params![id, s])?;
                tx.execute("INSERT INTO incident_units(incident_id,unit_id,status) VALUES(?1,?1,'on_scene')", [id])?;
                note(tx, id, "opened this")?;
            }
            Ok(())
        }).unwrap();
        (dir, d)
    }
    fn all(d: &Db) -> Vec<Value> {
        d.read(|c| Ok(["incidents", "incident_units", "calls", "units"].iter().map(|t| rows(c, t, "?1=?1", 1).unwrap().into()).collect())).unwrap()
    }

    #[test]
    fn a_correction_can_be_taken_back_but_never_undoes_what_a_person_did() {
        let (_dir, d) = start();
        let first = all(&d);
        let before = d.read(|c| columns(c, Table::Calls, 1, &["incident_type", "lat", "lon"])).unwrap();
        let after = json!({ "incident_type": "Fire", "lat": null, "lon": null }).as_object().unwrap().clone();
        let edits = [Edit { table: Table::Calls, id: 1, before, after }];
        d.write(|tx| write(tx, &edits, false)).unwrap();
        assert_ne!(all(&d), first);
        assert!(d.write(|tx| write(tx, &edits, false)).is_err(), "not twice");
        d.write(|tx| write(tx, &edits, true)).unwrap();
        assert_eq!(all(&d), first);
        d.write(|tx| write(tx, &edits, false)).unwrap();
        d.write(|tx| Ok(tx.execute("UPDATE calls SET incident_type='Gas leak' WHERE id=1", [])?)).unwrap();
        assert_eq!(d.write(|tx| write(tx, &edits, true)).unwrap_err().to_string(), CHANGED);
        assert!(d.read(|c| columns(c, Table::Calls, 1, &["starred"])).is_err());
    }

    #[tokio::test]
    async fn a_merge_comes_apart_again_as_it_was() {
        let (dir, d) = start();
        let first = all(&d);
        let cad = sm_cad::Cad::new(d.clone(), Bus::default(), ConfigStore::open(dir.path()).unwrap(), None);
        let was = d.read(|c| before_merge(c, 6, 5)).unwrap();
        cad.merge(6, 5, BY).await.unwrap();
        assert_ne!(all(&d), first);
        d.write(|tx| unmerge(tx, 6, 5, &was)).unwrap();
        assert_eq!(all(&d), first);
        assert_eq!(d.read(|c| ids(c, "SELECT incident_id FROM incident_events WHERE text LIKE '%opened this' AND ?1 ORDER BY id", 1)).unwrap(), [5, 6]);
        assert!(d.write(|tx| unmerge(tx, 6, 5, &was)).is_err());
    }

    #[test]
    fn a_unit_comes_back_with_its_history() {
        let (_dir, d) = start();
        let first = all(&d);
        let was = d.write(|tx| remove_unit(tx, 6)).unwrap();
        assert_ne!(all(&d), first);
        d.write(|tx| return_unit(tx, 6, &was)).unwrap();
        assert_eq!(all(&d), first);
        assert!(d.write(|tx| return_unit(tx, 6, &was)).is_err());
    }
}
