//! A pretend radio system: say something on a channel and the board hears it the way it would in real life,
//! read by the real rules.
#![allow(dead_code)]

use rusqlite::params;
use sm_ai::{ExtractRequest, rules};
use sm_cad::{Cad, Judge};
use sm_core::{Extraction, Bus, Call, ConfigStore, Event, GeoMethod, Incident, Placement, SourceKind, Unit, db::{self, Db}};
use std::cell::Cell;
use std::sync::Arc;
use tokio::sync::broadcast::Receiver;

pub const DISPATCH: i64 = 1;
pub const TAC: i64 = 2;
pub const POLICE: i64 = 3;
pub const CONSOLE: i64 = 9001;

/// What the map would answer.
const PLACES: &[(&str, f64, f64)] = &[
    ("8630 Fenton", 38.9960, -77.0247), ("12401 Georgia", 39.0590, -77.0500), ("Georgia Avenue and Colesville", 38.9943, -77.0263), ("4511 Walsh", 38.9790, -77.0900), ("Holy Cross Hospital", 39.0145, -77.0360),
    ("7101 Democracy", 39.0240, -77.1400), ("Veirs Mill Road at Randolph", 39.0570, -77.0750), ("900 Thayer", 38.9920, -77.0230), ("2210 Bel Pre", 39.0920, -77.0700), ("51 University", 39.0180, -77.0130), ("600 Hungerford", 39.0900, -77.1530), ("15 Oak", 39.1200, -77.2000),
    // One house, the second time as it is misheard.
    ("3120 Birchmont", 39.0500, -76.9300), ("3120 Perchman", 39.0500, -76.9300), ("312 Birchmont", 39.0500, -76.9300),
];

pub struct Radio {
    pub cad: Cad,
    pub db: Db,
    pub cfg: ConfigStore,
    pub bus: Bus,
    pub events: Receiver<Event>,
    pub t0: i64,
    /// The system that is heard now.
    system: Cell<i64>,
    judge: Option<Arc<dyn Judge>>,
    _dir: tempfile::TempDir,
}

impl Radio {
    pub fn new(judge: Option<Arc<dyn Judge>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cfg = ConfigStore::open(dir.path()).unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        let system = db.write(|tx| {
            let s = db::system_id(tx, "moco", "Montgomery", SourceKind::Demo)?;
            for (id, label, service, role) in [(DISPATCH, "FD Dispatch", "fire", "dispatch"), (TAC, "FD Tac 2", "fire", "tactical"), (POLICE, "PD Silver Spring", "police", "dispatch")] {
                tx.execute("INSERT INTO talkgroups(system_id,tgid,label,service,role) VALUES(?1,?2,?3,?4,?5)", params![s, id, label, service, role])?;
            }
            tx.execute("INSERT INTO radios(system_id,radio_id,is_console) VALUES(?1,?2,1)", params![s, CONSOLE])?;
            Ok(s)
        }).unwrap();
        let bus = Bus::default();
        let events = bus.subscribe();
        Self { cad: Cad::new(db.clone(), bus.clone(), cfg.clone(), judge.clone()), db, cfg, bus, events, t0: 1_760_000_000_000, system: Cell::new(system), judge, _dir: dir }
    }

    pub fn sql(&self, sql: &str) {
        self.db.write(|tx| Ok(tx.execute_batch(sql)?)).unwrap();
    }

    /// The next county, with the same channel numbers but its own names for them.
    pub fn neighbour(&self) -> i64 {
        self.db.write(|tx| {
            let s = db::system_id(tx, "next", "Next County", SourceKind::Demo)?;
            for (id, label, role) in [(DISPATCH, "NC Dispatch", "dispatch"), (TAC, "NC 8A1 Ops", "tactical")] {
                tx.execute("INSERT INTO talkgroups(system_id,tgid,label,service,role) VALUES(?1,?2,?3,'fire',?4)", params![s, id, label, role])?;
            }
            tx.execute("INSERT INTO radios(system_id,radio_id,is_console) VALUES(?1,?2,1)", params![s, CONSOLE])?;
            Ok(s)
        }).unwrap()
    }
    /// Listens to another system from now on. Returns the one before.
    pub fn tune(&self, system: i64) -> i64 {
        self.system.replace(system)
    }

    pub fn restart(&mut self) {
        self.cad = Cad::new(self.db.clone(), self.bus.clone(), self.cfg.clone(), self.judge.clone());
    }

    /// Somebody speaks `s` seconds in. Returns the incident the board chose.
    pub async fn say(&self, s: i64, tgid: i64, radio: i64, text: &str) -> Option<i64> {
        self.say_with(s, tgid, radio, text, |_| {}).await
    }
    pub async fn say_with(&self, s: i64, tgid: i64, radio: i64, text: &str, edit: impl FnOnce(&mut Call)) -> Option<i64> {
        let at = self.t0 + s * 1000;
        self.say_late(at, at + 5000, tgid, radio, text, edit).await
    }
    pub async fn say_late(&self, at: i64, now: i64, tgid: i64, radio: i64, text: &str, edit: impl FnOnce(&mut Call)) -> Option<i64> {
        self.heard(at, Some(now), tgid, radio, text, edit).await
    }
    /// The AI gets to this one only after what was said later.
    pub async fn say_behind(&self, s: i64, tgid: i64, radio: i64, text: &str) -> Option<i64> {
        self.heard(self.t0 + s * 1000, None, tgid, radio, text, |_| {}).await
    }
    /// As an AI read it.
    pub async fn say_read(&self, s: i64, tgid: i64, radio: i64, text: &str, ex: Extraction) -> Option<i64> {
        let at = self.t0 + s * 1000;
        self.taken(at, Some(at + 5000), tgid, radio, text, ex, |_| {}).await
    }
    async fn heard(&self, at: i64, now: Option<i64>, tgid: i64, radio: i64, text: &str, edit: impl FnOnce(&mut Call)) -> Option<i64> {
        let tg = self.db.read(|c| db::talkgroup(c, self.system.get(), tgid)).unwrap().unwrap();
        let ex = rules::extract(&ExtractRequest { transcript: text.into(), service: tg.service, role: tg.role, ..Default::default() });
        self.taken(at, now, tgid, radio, text, ex, edit).await
    }
    #[allow(clippy::too_many_arguments)]
    async fn taken(&self, at: i64, now: Option<i64>, tgid: i64, radio: i64, text: &str, ex: Extraction, edit: impl FnOnce(&mut Call)) -> Option<i64> {
        let spot = ex.locations.iter().find_map(|l| PLACES.iter().find(|p| l.text.to_lowercase().contains(&p.0.to_lowercase())));
        let placement = spot.map(|p| Placement { lat: p.1, lon: p.2, label: p.0.into(), confidence: 0.9, radius_m: 20.0, method: GeoMethod::AddressPoint, ..Default::default() });
        let id = self.db.write(|tx| {
            tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,transcript,extraction,placement) VALUES(?1,?2,?3,?3,'demo',?4,?5,?6)",
                params![self.system.get(), tgid, at, text, serde_json::to_string(&ex)?, placement.as_ref().map(|p| serde_json::to_string(p).unwrap())])?;
            let id = tx.last_insert_rowid();
            if radio > 0 {
                tx.execute("INSERT INTO call_sources(call_id,seq,system_id,radio_id,at) VALUES(?1,0,?2,?3,?4)", params![id, self.system.get(), radio, at])?;
            }
            Ok(id)
        }).unwrap();
        let mut call = self.db.read(|c| db::call(c, id)).unwrap().unwrap();
        edit(&mut call);
        let got = match now { Some(now) => self.cad.handle_at(&call, &ex, now).await, None => self.cad.handle_late(&call, &ex).await }.unwrap();
        self.check(text);
        got
    }
    pub async fn wait_until(&self, s: i64) {
        self.cad.tick(self.t0 + s * 1000).await.unwrap();
        self.check("tick");
    }

    pub fn incident(&self, id: i64) -> Incident {
        self.db.read(|c| db::incident(c, id)).unwrap().unwrap()
    }
    pub fn open(&self) -> Vec<Incident> {
        self.db.read(|c| db::incidents(c, "WHERE i.closed_at IS NULL ORDER BY i.id", &[])).unwrap()
    }
    pub fn unit(&self, key: &str) -> Unit {
        self.db.read(|c| db::units(c, "WHERE u.key=?1", &[&key])).unwrap().pop().unwrap_or_else(|| panic!("no unit {key}"))
    }
    pub fn count(&self, sql: &str) -> i64 {
        self.db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
    }

    /// What must hold after anything at all.
    pub fn check(&self, after: &str) {
        for (what, sql) in [
            ("a unit working on two open incidents", "SELECT COUNT(*) FROM (SELECT u.unit_id FROM incident_units u JOIN incidents i ON i.id=u.incident_id WHERE i.closed_at IS NULL AND u.cleared_at IS NULL GROUP BY 1 HAVING COUNT(*)>1)"),
            ("a unit pointing at an incident it isn't on", "SELECT COUNT(*) FROM units n WHERE n.incident_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM incident_units u JOIN incidents i ON i.id=u.incident_id WHERE u.unit_id=n.id AND i.id=n.incident_id AND u.cleared_at IS NULL AND i.closed_at IS NULL)"),
            ("a unit on an incident that doesn't know it", "SELECT COUNT(*) FROM incident_units u JOIN incidents i ON i.id=u.incident_id JOIN units n ON n.id=u.unit_id WHERE i.closed_at IS NULL AND u.cleared_at IS NULL AND n.incident_id IS NOT i.id"),
            ("an available unit on an incident", "SELECT COUNT(*) FROM units WHERE incident_id IS NOT NULL AND status IN ('available','out_of_service','unknown')"),
            ("a closed incident without a reason", "SELECT COUNT(*) FROM incidents WHERE (closed_at IS NULL)<>(close_reason IS NULL) OR (closed_at IS NULL)=(status='closed')"),
            ("a location without a source", "SELECT COUNT(*) FROM units WHERE (lat IS NULL)<>(loc_source IS NULL)"),
            ("a destination for a unit going nowhere", "SELECT COUNT(*) FROM units WHERE dest_lat IS NOT NULL AND status NOT IN ('dispatched','en_route','transporting')"),
            ("an update before the opening", "SELECT COUNT(*) FROM incidents WHERE updated_at<opened_at"),
        ] {
            assert_eq!(self.count(sql), 0, "{what}, after: {after}");
        }
    }
}
