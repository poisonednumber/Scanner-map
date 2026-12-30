//! Which things a backup holds, and how a partial one is laid over what is there already.

use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// What goes into a backup. Settings and the small files beside them aren't in the database; all else is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Parts {
    pub settings: bool,
    /// People who can sign in, and the keys recorders send with.
    pub accounts: bool,
    /// Talkgroups, radio and unit names, and places corrected by hand.
    pub names: bool,
    /// Alert rules, and the phones that get them.
    pub alerts: bool,
    /// Calls with their transcripts, and incidents.
    pub calls: bool,
    pub audio: bool,
    /// Only calls from this time on (Unix ms).
    pub since: Option<i64>,
}
impl Default for Parts {
    fn default() -> Self {
        Self::WITHOUT_AUDIO
    }
}
impl Parts {
    pub const WITHOUT_AUDIO: Self = Self { settings: true, accounts: true, names: true, alerts: true, calls: true, audio: false, since: None };

    /// Calls mean nothing without their channels, nor recordings without their calls.
    pub fn sensible(self) -> Self {
        Self { names: self.names || self.calls, audio: self.audio && self.calls, since: self.since.filter(|_| self.calls), ..self }
    }
    pub fn is_empty(self) -> bool {
        !(self.settings || self.accounts || self.names || self.alerts || self.calls)
    }
    fn whole_database(self) -> bool {
        self.accounts && self.names && self.alerts && self.calls && self.since.is_none()
    }
    /// Every table comes along, so nothing of the present database has to stay.
    pub(super) fn replaces_all(self) -> bool {
        self.accounts && self.names && self.alerts && self.calls
    }
}

/// Children first.
const HISTORY: [&str; 12] = ["training", "checkup_fixes", "checkups", "shares", "trash", "alerts", "unit_track", "incident_units", "incident_events", "call_sources", "calls", "incidents"];
const NAMES: [&str; 5] = ["radios", "units", "talkgroups", "systems", "geo_fixes"];

fn open(db: &Path) -> Result<Connection> {
    let c = Connection::open(db)?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(c)
}

/// Takes out of a copy what isn't wanted.
pub(super) fn prune(copy: &Path, p: Parts) -> Result<()> {
    if p.whole_database() {
        return Ok(());
    }
    let mut c = open(copy)?;
    c.pragma_update(None, "foreign_keys", true)?;
    let tx = c.transaction()?;
    let wipe = |tables: &[&str]| tables.iter().try_for_each(|t| tx.execute(&format!("DELETE FROM {t}"), []).map(drop));
    if !p.calls {
        wipe(&HISTORY)?;
    } else if let Some(since) = p.since {
        tx.execute("DELETE FROM trash", [])?;
        tx.execute("DELETE FROM calls WHERE started_at<?1", [since])?;
        tx.execute("DELETE FROM incidents WHERE closed_at IS NOT NULL AND updated_at<?1", [since])?;
        tx.execute("DELETE FROM alerts WHERE at<?1", [since])?;
        tx.execute("DELETE FROM unit_track WHERE at<?1", [since])?;
    }
    if !p.names {
        wipe(&NAMES)?;
    }
    if !p.accounts {
        wipe(&["sessions", "users", "api_keys"])?;
    }
    if !p.alerts {
        wipe(&["alert_rules", "push_devices"])?;
    }
    tx.commit()?;
    // Deleted rows would still be in the file.
    Ok(c.execute_batch("VACUUM")?)
}

/// Puts what came along into `base`, a copy of the present database, and leaves the rest of it alone.
/// Both have the same version.
pub(super) fn lay_over(base: &Path, incoming: &Path, p: Parts) -> Result<()> {
    let mut c = open(base)?;
    c.pragma_update(None, "foreign_keys", false)?;
    c.execute("ATTACH ?1 AS b", [incoming.to_string_lossy()])?;
    let tx = c.transaction()?;
    let replace = |tables: &[&str]| -> Result<()> {
        for t in tables {
            tx.execute(&format!("DELETE FROM main.{t}"), [])?;
        }
        for t in tables.iter().rev() {
            let cols = columns(&tx, t)?.join(",");
            tx.execute(&format!("INSERT INTO main.{t}({cols}) SELECT {cols} FROM b.{t}"), [])?;
        }
        Ok(())
    };
    if p.calls {
        // Nothing goes with its call here, and what comes in puts itself on the list to be read.
        tx.execute_batch("DELETE FROM main.plates; DELETE FROM main.plates_unread")?;
        replace(&HISTORY)?;
        replace(&NAMES)?;
    } else if p.names {
        merge_names(&tx)?;
    }
    if p.accounts {
        replace(&["users", "api_keys"])?;
        tx.execute("DELETE FROM push_devices WHERE user_id IS NOT NULL AND user_id NOT IN (SELECT id FROM users)", [])?;
    }
    if p.alerts {
        replace(&["alert_rules"])?;
        // Phones signed up with the other computer's key, which is among the settings.
        if p.settings {
            replace(&["push_devices"])?;
            tx.execute("UPDATE push_devices SET user_id=NULL WHERE user_id NOT IN (SELECT id FROM users)", [])?;
        }
    }
    tx.execute("DELETE FROM sessions", [])?;
    ensure!(!tx.prepare("PRAGMA main.foreign_key_check")?.exists([])?, "The backup doesn't fit together with what is here");
    tx.commit()?;
    Ok(c.execute_batch("DETACH b")?)
}
fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    Ok(c.prepare("SELECT name FROM pragma_table_info(?1)")?.query_map(params![table], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
/// Calls stay as they are, so the systems keep their numbers here and the names find them by key.
fn merge_names(tx: &Connection) -> Result<()> {
    tx.execute("INSERT INTO main.systems(key,name,kind) SELECT key,name,kind FROM b.systems WHERE true ON CONFLICT(key) DO UPDATE SET name=excluded.name", [])?;
    for t in ["talkgroups", "radios"] {
        // Units are learned again; their numbers here are others.
        let cols: Vec<String> = columns(tx, t)?.into_iter().filter(|c| c != "system_id" && c != "unit_id").collect();
        let (names, values) = (cols.join(","), cols.iter().map(|c| format!("x.{c}")).collect::<Vec<_>>().join(","));
        tx.execute(&format!("INSERT OR REPLACE INTO main.{t}(system_id,{names}) SELECT m.id,{values} FROM b.{t} x JOIN b.systems s ON s.id=x.system_id JOIN main.systems m ON m.key=s.key"), [])?;
    }
    tx.execute("INSERT OR REPLACE INTO main.geo_fixes(heard,area,label,lat,lon,at) SELECT heard,area,label,lat,lon,at FROM b.geo_fixes", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{Db, SourceKind, db};

    fn filled(dir: &Path, name: &str, key: &str, user: &str) -> std::path::PathBuf {
        let file = dir.join(name);
        let d = Db::open(&file).unwrap();
        d.write(|tx| {
            // The same key has another number in each.
            if key == "b" {
                db::system_id(tx, "other", "Other", SourceKind::Demo)?;
            }
            let s = db::system_id(tx, "county", key, SourceKind::Demo)?;
            tx.execute("INSERT INTO users(username,password_hash,created_at) VALUES(?1,'x',1)", [user])?;
            tx.execute("INSERT INTO alert_rules(name,rule) VALUES(?1,'{}')", [key])?;
            tx.execute("INSERT INTO talkgroups(system_id,tgid,label) VALUES(?1,5,?2)", params![s, key])?;
            for at in [10, 20] {
                tx.execute("INSERT INTO calls(id,system_id,tgid,started_at,received_at,kind,transcript) VALUES(?4,?1,5,?2,1,'demo',?3)", params![s, at, format!("words {key}"), if key == "a" { at + 90 } else { at }])?;
            }
            // Calls that have been read already, with a number that no call coming in has.
            if key == "a" {
                tx.execute_batch("DELETE FROM plates_unread; INSERT INTO plates SELECT id,'TNW4418',NULL FROM calls")?;
            }
            Ok(())
        }).unwrap();
        d.write(|tx| Ok(tx.execute_batch("PRAGMA optimize")?)).unwrap();
        file
    }
    fn count(f: &Path, sql: &str) -> i64 {
        Connection::open(f).unwrap().query_row(&format!("SELECT COUNT(*) FROM {sql}"), [], |r| r.get(0)).unwrap()
    }
    const NONE: Parts = Parts { settings: false, accounts: false, names: false, alerts: false, calls: false, audio: false, since: None };

    #[test]
    fn only_what_was_picked_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let f = filled(dir.path(), "a.db", "a", "ann");
        prune(&f, Parts { names: true, ..NONE }).unwrap();
        assert_eq!((count(&f, "talkgroups"), count(&f, "calls"), count(&f, "users"), count(&f, "alert_rules")), (1, 0, 0, 0));
        let f = filled(dir.path(), "b.db", "a", "ann");
        prune(&f, Parts { since: Some(15), ..Parts::WITHOUT_AUDIO }).unwrap();
        assert_eq!((count(&f, "calls"), count(&f, "calls_fts WHERE calls_fts MATCH 'words'"), count(&f, "users")), (1, 1, 1));
        assert!(Parts { calls: true, ..NONE }.sensible().names && !Parts { audio: true, ..NONE }.sensible().audio);
    }

    #[test]
    fn the_rest_of_what_is_here_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (here, new) = (filled(dir.path(), "here.db", "a", "ann"), filled(dir.path(), "new.db", "b", "bob"));
        lay_over(&here, &new, Parts { names: true, ..NONE }).unwrap();
        assert_eq!((count(&here, "calls JOIN talkgroups t USING(system_id,tgid) WHERE t.label='b' AND transcript='words a'"), count(&here, "users WHERE username='ann'")), (2, 1), "new names for the calls that are here");
        lay_over(&here, &new, Parts { accounts: true, alerts: true, ..NONE }).unwrap();
        assert_eq!((count(&here, "users WHERE username='bob'"), count(&here, "users"), count(&here, "alert_rules WHERE name='b'"), count(&here, "calls WHERE transcript='words a'")), (1, 1, 1, 2));
        lay_over(&here, &new, Parts { calls: true, names: true, ..NONE }).unwrap();
        assert_eq!((count(&here, "calls WHERE transcript='words b'"), count(&here, "calls"), count(&here, "calls_fts WHERE calls_fts MATCH 'words'")), (2, 2, 2));
        assert_eq!((count(&here, "plates"), count(&here, "plates_unread JOIN calls ON id=call_id")), (0, 2), "plates are read again");
    }
}
