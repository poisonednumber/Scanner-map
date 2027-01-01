//! SQLite access: one writer, several readers (WAL), schema versions, and the
//! queries more than one crate needs.

use crate::model::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, ToSql, params};
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Each entry upgrades from its index to index + 1. Append only.
const MIGRATIONS: &[&str] = &[include_str!("schema.sql"), include_str!("v2.sql"), include_str!("v3.sql"), include_str!("v4.sql"), include_str!("v5.sql"), include_str!("v6.sql"), include_str!("v7.sql"), include_str!("v8.sql"), include_str!("v9.sql"), include_str!("v10.sql"), include_str!("v11.sql")];
const MAX_IDLE_READERS: usize = 8;

#[derive(Clone)]
pub struct Db(Arc<Inner>);

struct Inner {
    path: PathBuf,
    writer: Mutex<Connection>,
    readers: Mutex<Vec<Connection>>,
}

fn tune(c: &Connection) -> rusqlite::Result<()> {
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-32000;")
}

impl Db {
    /// Opens and upgrades. The file is copied to `<name>.before-v<N>` before an upgrade.
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path).with_context(|| format!("can't open {}", path.display()))?;
        tune(&conn)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let version: usize = conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? as usize;
        ensure!(version <= MIGRATIONS.len(), "this database was made by a newer Scanner Map; update the app to open it");
        if version > 0 && version < MIGRATIONS.len() {
            let backup = path.with_extension(format!("before-v{}.db", MIGRATIONS.len()));
            if !backup.exists() {
                conn.execute("VACUUM INTO ?1", [backup.to_string_lossy()])?;
            }
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql).with_context(|| format!("database upgrade {} failed", i + 1))?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(Self(Arc::new(Inner { path: path.to_path_buf(), writer: Mutex::new(conn), readers: Mutex::new(vec![]) })))
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    /// Runs in a transaction on the only writing connection; an error rolls back.
    pub fn write<T>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T>) -> Result<T> {
        // A panic mid-write already rolled its transaction back, so the connection is still good.
        let mut conn = self.0.writer.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let out = f(&tx)?;
        tx.commit()?;
        Ok(out)
    }

    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let pooled = self.0.readers.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let conn = match pooled {
            Some(c) => c,
            None => {
                let c = Connection::open_with_flags(&self.0.path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
                tune(&c)?;
                c
            }
        };
        let out = f(&conn);
        let mut idle = self.0.readers.lock().unwrap_or_else(|e| e.into_inner());
        if idle.len() < MAX_IDLE_READERS {
            idle.push(conn);
        }
        out
    }

    /// `write` / `read` off the async threads. Use these from async code.
    pub async fn write_async<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Transaction) -> Result<T> + Send + 'static) -> Result<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.write(f)).await?
    }
    pub async fn read_async<T: Send + 'static>(&self, f: impl FnOnce(&Connection) -> Result<T> + Send + 'static) -> Result<T> {
        let db = self.clone();
        tokio::task::spawn_blocking(move || db.read(f)).await?
    }

    /// A consistent copy while running.
    pub fn backup_to(&self, to: &Path) -> Result<()> {
        self.read(|c| Ok(c.execute("VACUUM INTO ?1", [to.to_string_lossy()]).map(drop)?))
    }
}

// ---------------------------------------------------------------- shared row readers

fn text<T: Default>(r: &Row, col: &str, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    Ok(r.get::<_, Option<String>>(col)?.and_then(|s| parse(&s)).unwrap_or_default())
}
fn json<T: DeserializeOwned + Default>(r: &Row, col: &str) -> rusqlite::Result<T> {
    Ok(r.get::<_, Option<String>>(col)?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

const CALL_SELECT: &str = "SELECT c.*, s.name AS system_name, COALESCE(NULLIF(t.label,''),'TG '||c.tgid) AS tg_label, COALESCE(t.name,'') AS tg_name,
  COALESCE(t.service,'other') AS tg_service, (SELECT json_group_array(json_object('radioId',q.radio_id,'posMs',q.pos_ms,'alias',q.alias,'unit',q.unit,'lat',q.lat,'lon',q.lon,
  'emergency',json(CASE q.emergency WHEN 1 THEN 'true' ELSE 'false' END))) FROM (SELECT cs.radio_id, cs.pos_ms, COALESCE(CASE WHEN r.origin<>'learned' THEN NULLIF(r.alias,'') END, cs.alias, NULLIF(r.alias,'')) AS alias,
  (SELECT u.name FROM units u WHERE u.id=r.unit_id AND r.unit_confidence>=0.5 AND r.is_console=0) AS unit, cs.lat, cs.lon, cs.emergency
  FROM call_sources cs LEFT JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id WHERE cs.call_id=c.id ORDER BY cs.seq) q) AS sources
  FROM calls c JOIN systems s ON s.id=c.system_id LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid ";

fn call_row(r: &Row) -> rusqlite::Result<Call> {
    Ok(Call {
        id: r.get("id")?, system_id: r.get("system_id")?, system_name: r.get("system_name")?, tgid: r.get("tgid")?, tg_label: r.get("tg_label")?,
        tg_name: r.get("tg_name")?, service: text(r, "tg_service", Service::parse)?, started_at: r.get("started_at")?, duration_ms: r.get("duration_ms")?,
        freq_hz: r.get("freq_hz")?, emergency: r.get("emergency")?, encrypted: r.get("encrypted")?, kind: text(r, "kind", SourceKind::parse)?,
        status: text(r, "status", CallStatus::parse)?, sources: json(r, "sources")?, patches: json(r, "patches")?, transcript: r.get("transcript")?,
        segments: json(r, "segments")?, tones: json(r, "tones")?, keywords: json(r, "keywords")?, incident_type: r.get("incident_type")?,
        category: r.get("category")?, priority: r.get::<_, Option<String>>("priority")?.and_then(|p| Priority::parse(&p)), summary: r.get("summary")?,
        placement: json(r, "placement")?, incident_id: r.get("incident_id")?, starred: r.get("starred")?,
        has_audio: r.get::<_, Option<String>>("audio_path")?.is_some(), signal: r.get("signal")?,
    })
}

/// Calls matching `filter`, which is everything after the FROM: "WHERE c.id=?1 ORDER BY ... LIMIT ...".
/// Aliases: c calls, s systems, t talkgroups. Never put user text in `filter`; bind it.
pub fn calls(conn: &Connection, filter: &str, args: &[&dyn ToSql]) -> Result<Vec<Call>> {
    let mut q = conn.prepare_cached(&format!("{CALL_SELECT}{filter}"))?;
    Ok(q.query_map(args, call_row)?.collect::<rusqlite::Result<_>>()?)
}
pub fn call(conn: &Connection, id: i64) -> Result<Option<Call>> {
    Ok(calls(conn, "WHERE c.id=?1", &[&id])?.pop())
}

/// Which calls, aliased `c`, are about an incident: those tied to it, and one that read out several incidents, this one among them.
pub fn calls_of(incident: &str) -> String {
    format!("(c.incident_id={incident} OR c.id IN (SELECT e.call_id FROM incident_events e WHERE e.incident_id={incident} AND e.kind='opened') AND json_array_length(c.extraction,'$.others')>0)")
}

/// Incidents matching `filter`, aliased `i`, with their units. Same rules as [`calls`].
pub fn incidents(conn: &Connection, filter: &str, args: &[&dyn ToSql]) -> Result<Vec<Incident>> {
    let mut q = conn.prepare_cached(&format!(
        "SELECT i.*, (SELECT COUNT(*) FROM calls c WHERE {on}) AS call_count,
         (SELECT json_group_array(DISTINCT COALESCE(NULLIF(t.label,''),'TG '||c.tgid)) FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE {on}) AS tgs,
         (SELECT MAX(e.at) FROM incident_events e WHERE e.incident_id=i.id AND e.kind='status') AS status_at,
         (SELECT json_group_array(e.text) FROM (SELECT text FROM incident_events WHERE incident_id=i.id AND kind='progress' ORDER BY at,id) e) AS progress,
         i.summary IS NOT NULL AND i.summary IS json_extract(i.state,'$.note') AS summary_by_ai,
         (SELECT o.id FROM incidents o WHERE o.id=json_extract(i.state,'$.same') AND o.merged_into IS NULL AND i.merged_into IS NULL) AS same_as
         FROM incidents i {filter}",
        on = calls_of("i.id")
    ))?;
    let mut units = conn.prepare_cached(
        "SELECT iu.*, u.name, u.service FROM incident_units iu JOIN units u ON u.id=iu.unit_id WHERE iu.incident_id=?1 ORDER BY COALESCE(iu.dispatched_at,iu.en_route_at,iu.on_scene_at)",
    )?;
    let mut list: Vec<Incident> = q.query_map(args, |r| {
        Ok(Incident {
            id: r.get("id")?, opened_at: r.get("opened_at")?, updated_at: r.get("updated_at")?, closed_at: r.get("closed_at")?, close_reason: r.get("close_reason")?,
            incident_type: r.get("incident_type")?, category: r.get("category")?, priority: text(r, "priority", Priority::parse)?,
            status: text(r, "status", IncidentStatus::parse)?, service: text(r, "service", Service::parse)?, address: r.get("address")?,
            placement: json(r, "placement")?, summary: r.get("summary")?, talkgroups: json(r, "tgs")?, call_count: r.get("call_count")?, units: vec![],
            pinned: r.get("pinned")?, status_at: r.get("status_at")?, progress: json(r, "progress")?,
            summary_by_ai: r.get("summary_by_ai")?, same_as: r.get("same_as")?,
        })
    })?.collect::<rusqlite::Result<_>>()?;
    for i in &mut list {
        i.units = units.query_map([i.id], |r| {
            Ok(IncidentUnit {
                unit_id: r.get("unit_id")?, name: r.get("name")?, service: text(r, "service", Service::parse)?, status: text(r, "status", UnitStatus::parse)?,
                dispatched_at: r.get("dispatched_at")?, en_route_at: r.get("en_route_at")?, on_scene_at: r.get("on_scene_at")?,
                transporting_at: r.get("transporting_at")?, cleared_at: r.get("cleared_at")?,
            })
        })?.collect::<rusqlite::Result<_>>()?;
    }
    Ok(list)
}
pub fn incident(conn: &Connection, id: i64) -> Result<Option<Incident>> {
    Ok(incidents(conn, "WHERE i.id=?1", &[&id])?.pop())
}

/// Units matching `filter`, aliased `u`.
pub fn units(conn: &Connection, filter: &str, args: &[&dyn ToSql]) -> Result<Vec<Unit>> {
    let mut q = conn.prepare_cached(&format!(
        "SELECT u.*, (SELECT json_group_array(r.radio_id) FROM radios r WHERE r.unit_id=u.id) AS radio_ids FROM units u {filter}"
    ))?;
    Ok(q.query_map(args, |r| {
        Ok(Unit {
            id: r.get("id")?, key: r.get("key")?, system_id: r.get("system_id")?, name: r.get("name")?, service: text(r, "service", Service::parse)?,
            status: text(r, "status", UnitStatus::parse)?, status_at: r.get("status_at")?, incident_id: r.get("incident_id")?, radio_ids: json(r, "radio_ids")?,
            lat: r.get("lat")?, lon: r.get("lon")?, loc_at: r.get("loc_at")?, loc_source: r.get("loc_source")?, dest_lat: r.get("dest_lat")?,
            dest_lon: r.get("dest_lon")?, dest_label: r.get("dest_label")?, last_heard_at: r.get("last_heard_at")?,
        })
    })?.collect::<rusqlite::Result<_>>()?)
}
pub fn unit(conn: &Connection, id: i64) -> Result<Option<Unit>> {
    Ok(units(conn, "WHERE u.id=?1", &[&id])?.pop())
}

/// Talkgroups matching `filter`, aliased `t`.
pub fn talkgroups(conn: &Connection, filter: &str, args: &[&dyn ToSql]) -> Result<Vec<Talkgroup>> {
    let since = crate::now_ms() - 86_400_000;
    let mut q = conn.prepare_cached(&format!(
        "SELECT t.*, (SELECT COUNT(*) FROM calls c WHERE c.system_id=t.system_id AND c.tgid=t.tgid AND c.started_at>{since}) AS calls_24h FROM talkgroups t {filter}"
    ))?;
    Ok(q.query_map(args, |r| {
        Ok(Talkgroup {
            system_id: r.get("system_id")?, tgid: r.get("tgid")?, label: r.get("label")?, name: r.get("name")?, tag: r.get("tag")?, group: r.get("grp")?,
            service: text(r, "service", Service::parse)?, role: text(r, "role", TalkgroupRole::parse)?, area: r.get("area")?, transcribe: r.get("transcribe")?,
            map: r.get("map")?, cad: r.get("cad")?, muted: r.get("muted")?, last_call_at: r.get("last_call_at")?, calls_24h: r.get("calls_24h")?,
        })
    })?.collect::<rusqlite::Result<_>>()?)
}
pub fn talkgroup(conn: &Connection, system_id: i64, tgid: i64) -> Result<Option<Talkgroup>> {
    Ok(talkgroups(conn, "WHERE t.system_id=?1 AND t.tgid=?2", &[&system_id, &tgid])?.pop())
}

/// The system's id, created on first sight.
pub fn system_id(conn: &Connection, key: &str, name: &str, kind: SourceKind) -> Result<i64> {
    if let Some(id) = known_system(conn, key)? {
        return Ok(id);
    }
    let key = key.trim().to_lowercase();
    let name = if name.trim().is_empty() { key.as_str() } else { name.trim() };
    conn.execute("INSERT INTO systems(key,name,kind) VALUES(?1,?2,?3)", params![key, name, kind.as_str()])?;
    Ok(conn.last_insert_rowid())
}

/// The system with this key. One program sends "North Com" where another, or a list, has "northcom", so without an exact
/// match the one that only differs in spaces and dashes is meant, when there is just one.
pub fn known_system(conn: &Connection, key: &str) -> Result<Option<i64>> {
    let key = key.trim().to_lowercase();
    if let Some(id) = conn.prepare_cached("SELECT id FROM systems WHERE key=?1")?.query_row([&key], |r| r.get(0)).optional()? {
        return Ok(Some(id));
    }
    let wanted = joined(&key);
    let all = conn.prepare_cached("SELECT id,key FROM systems")?.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let alike: Vec<i64> = all.into_iter().filter(|(_, k)| !wanted.is_empty() && joined(k) == wanted).map(|(id, _)| id).collect();
    Ok(if let [id] = alike[..] { Some(id) } else { None })
}
/// Without spaces, dashes and the like, except between numbers: "site 1-1" isn't "site 11".
fn joined(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut gap = false;
    for c in key.chars() {
        if c.is_whitespace() || matches!(c, '-' | '_' | '.') {
            gap = true;
            continue;
        }
        if gap && c.is_numeric() && out.chars().next_back().is_some_and(char::is_numeric) {
            out.push(' ');
        }
        gap = false;
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_is_known_however_its_name_is_spaced() {
        let (_d, db) = db();
        db.write(|tx| {
            let id = |key: &str| system_id(tx, key, "", SourceKind::Demo);
            let north = id("northcom")?;
            assert_eq!((id("North Com")?, id("north-com")?), (north, north));
            let one = id("Site 1-1")?;
            assert_eq!(id("site 1 1")?, one);
            assert_ne!(id("site 11")?, one, "another number");
            assert_ne!(id("txwarn")?, id("txwarn2")?);
            // Where both exist already, each keeps its own, and a third spelling isn't guessed.
            tx.execute("INSERT INTO systems(key,name) VALUES('north com','North Com')", [])?;
            assert_ne!(id("north com")?, id("northcom")?);
            assert_eq!(known_system(tx, "north_com")?, None);
            assert_eq!((known_system(tx, "")?, known_system(tx, " - ")?), (None, None));
            Ok(())
        }).unwrap();
    }

    fn db() -> (tempfile::TempDir, Db) {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        (dir, db)
    }

    #[test]
    fn reads_back_a_call_with_everything_joined() {
        let (_d, db) = db();
        let id = db.write(|tx| {
            let s = system_id(tx, "MoCo", "Montgomery", SourceKind::Demo)?;
            assert_eq!(s, system_id(tx, "moco ", "", SourceKind::Demo)?);
            tx.execute("INSERT INTO radios(system_id,radio_id,alias) VALUES(?1,7,'E716')", [s])?;
            tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,transcript) VALUES(?1,101,1000,1000,'demo','Engine 716 responding')", [s])?;
            let id = tx.last_insert_rowid();
            tx.execute("INSERT INTO call_sources(call_id,seq,system_id,radio_id,pos_ms,at) VALUES(?1,0,?2,7,250,1000)", [id, s])?;
            Ok(id)
        }).unwrap();
        let c = db.read(|c| call(c, id)).unwrap().unwrap();
        assert_eq!((c.tg_label.as_str(), c.sources[0].alias.as_deref(), c.sources[0].pos_ms, c.placement.is_none()), ("TG 101", Some("E716"), 250, true));
        db.write(|tx| Ok(tx.execute("UPDATE calls SET placement='{\"lat\":1.0,\"lon\":2.0,\"label\":\"Fenton St\"}' WHERE id=?1", [id])?)).unwrap();
        let hits = |q: &'static str| db.read(|c| calls(c, "WHERE c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?1)", &[&q])).unwrap().len();
        assert_eq!((hits("fenton"), hits("respond"), hits("ladder")), (1, 1, 0));
    }

    #[test]
    fn failed_writes_leave_nothing_behind() {
        let (_d, db) = db();
        let r: Result<()> = db.write(|tx| { system_id(tx, "x", "", SourceKind::Demo)?; anyhow::bail!("no") });
        assert!(r.is_err());
        assert_eq!(db.read(|c| Ok(c.query_row("SELECT COUNT(*) FROM systems", [], |r| r.get::<_, i64>(0))?)).unwrap(), 0);
    }
}
