//! Every change to incidents, units and tracks. A `Board` lives for one transaction; what it changed is announced after the commit.

use crate::facts::{Facts, Meant};
use crate::matching::{self, Memory};
use crate::place::Match;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, Transaction, params};
use sm_core::{Bus, Event, Extraction, Incident, IncidentEvent, IncidentStatus, Placement, Priority, Service, TalkgroupRole, Unit, UnitStatus, db};

pub struct Board<'a> {
    pub tx: &'a Transaction<'a>,
    pub track: bool,
    pub min_confidence: f64,
    incidents: Vec<i64>,
    units: Vec<i64>,
    log: Vec<IncidentEvent>,
    removed: Vec<i64>,
}

/// What to tell everyone once the changes are stored.
#[derive(Default)]
pub struct News(Vec<Event>);
impl News {
    pub fn send(self, bus: &Bus) {
        self.0.into_iter().for_each(|e| bus.send(e));
    }
}

pub struct Target {
    lat: f64,
    lon: f64,
    label: String,
}
impl From<&Placement> for Target {
    fn from(p: &Placement) -> Self {
        Self { lat: p.lat, lon: p.lon, label: p.label.clone() }
    }
}

fn rank(s: UnitStatus) -> u8 {
    match s { UnitStatus::Dispatched => 1, UnitStatus::EnRoute => 2, UnitStatus::OnScene => 3, UnitStatus::Transporting => 4, UnitStatus::AtHospital => 5, _ => 0 }
}
pub fn is_working(s: UnitStatus) -> bool {
    rank(s) > 0
}
pub fn words(s: UnitStatus) -> &'static str {
    match s {
        UnitStatus::Dispatched => "sent", UnitStatus::EnRoute => "en route", UnitStatus::OnScene => "on scene", UnitStatus::Transporting => "transporting", UnitStatus::AtHospital => "at the hospital",
        UnitStatus::Available => "clear", UnitStatus::OutOfService => "out of service", UnitStatus::Unknown => "unknown",
    }
}

/// "9521, Evin Street, Cross Street, Linden Lane" the way people write it, for places the map doesn't know.
fn as_written(l: &sm_core::LocationMention) -> String {
    match (&l.house_number, &l.street, l.cross_streets.first()) {
        (Some(n), Some(s), _) => format!("{n}{} {s}", if l.is_block { " block of" } else { "" }),
        (None, Some(s), Some(x)) => format!("{s} and {x}"),
        (None, Some(s), None) => s.clone(),
        _ => l.text.clone(),
    }
}

/// Nobody is done with a call this soon after being sent to it.
const JUST_SENT: i64 = 30_000;

impl<'a> Board<'a> {
    pub fn new(tx: &'a Transaction<'a>, track: bool, min_confidence: f64) -> Self {
        Self { tx, track, min_confidence, incidents: vec![], units: vec![], log: vec![], removed: vec![] }
    }

    pub fn news(self) -> Result<News> {
        let mut out = vec![];
        for id in &self.incidents {
            if let Some(i) = db::incident(self.tx, *id)? {
                out.push(Event::IncidentUpdated(Box::new(i)));
            }
        }
        out.extend(self.log.into_iter().map(Event::IncidentLog));
        for id in &self.units {
            if let Some(u) = db::unit(self.tx, *id)? {
                out.push(Event::UnitUpdated(Box::new(u)));
            }
        }
        out.extend(self.removed.into_iter().map(|id| Event::IncidentRemoved { id }));
        Ok(News(out))
    }

    fn touched(list: &mut Vec<i64>, id: i64) {
        if !list.contains(&id) {
            list.push(id);
        }
    }
    pub fn changed(&mut self, incident: i64) {
        Self::touched(&mut self.incidents, incident);
    }
    pub fn unit_changed(&mut self, unit: i64) {
        Self::touched(&mut self.units, unit);
    }
    pub fn gone(&mut self, incident: i64) {
        self.incidents.retain(|i| *i != incident);
        self.removed.push(incident);
    }

    pub fn note(&mut self, incident: i64, at: i64, kind: &str, text: impl Into<String>, call: Option<i64>) -> Result<()> {
        let text = text.into();
        self.tx.execute("INSERT INTO incident_events(incident_id,at,kind,text,call_id) VALUES(?1,?2,?3,?4,?5)", params![incident, at, kind, text, call])?;
        self.log.push(IncidentEvent { id: self.tx.last_insert_rowid(), incident_id: incident, at, kind: kind.into(), text, call_id: call });
        self.changed(incident);
        Ok(())
    }

    pub fn incident(&self, id: i64) -> Result<Incident> {
        db::incident(self.tx, id)?.context("that incident doesn't exist any more")
    }
    pub fn unit(&self, id: i64) -> Result<Unit> {
        db::unit(self.tx, id)?.context("that unit doesn't exist any more")
    }
    pub fn locked(&self, id: i64) -> Result<Vec<String>> {
        let s: String = self.tx.query_row("SELECT locked FROM incidents WHERE id=?1", [id], |r| r.get(0))?;
        Ok(serde_json::from_str(&s).unwrap_or_default())
    }
    pub fn remember(&self, id: i64, m: &Memory) -> Result<()> {
        self.tx.execute("UPDATE incidents SET state=?1 WHERE id=?2", params![serde_json::to_string(m)?, id])?;
        Ok(())
    }

    // ------------------------------------------------------------ incidents

    pub fn open(&mut self, f: &Facts, ex: &Extraction) -> Result<i64> {
        let kind = ex.incident_type.clone().unwrap_or_else(|| "Unknown call".into());
        // Only a dispatcher makes something a matter of life and death.
        let priority = ex.priority.unwrap_or_default().max(if f.by_dispatcher { Priority::P1 } else { Priority::P2 });
        let address = f.pinned.as_ref().map(|p| p.label.clone()).or_else(|| ex.locations.first().map(as_written));
        self.tx.execute(
            "INSERT INTO incidents(opened_at,updated_at,incident_type,category,priority,status,service,address,lat,lon,placement,summary) VALUES(?1,?1,?2,?3,?4,'pending',?5,?6,?7,?8,?9,?10)",
            params![f.at, kind, ex.category.as_deref().unwrap_or("other"), priority.as_str(), f.service.as_str(), address, f.pinned.as_ref().map(|p| p.lat), f.pinned.as_ref().map(|p| p.lon), f.placement.as_ref().map(serde_json::to_string).transpose()?, ex.summary],
        )?;
        let id = self.tx.last_insert_rowid();
        let mut m = Memory { spot: f.spot.clone(), sent_at: f.at, sent_on: (f.system, f.tgid), told_at: f.at, ..Default::default() };
        m.touch(f, ex, |_| true);
        m.given = f.given.as_ref().map(|g| g.0);
        self.remember(id, &m)?;
        self.note(id, f.at, "opened", address.map_or(kind.clone(), |a| format!("{kind} at {a}")), Some(f.call))?;
        if let Some((_, name)) = &f.given {
            self.note(id, f.at, "note", format!("Units told to use {name}"), Some(f.call))?;
        }
        Ok(id)
    }

    /// Takes a call into an incident: link, memory, and whatever it says that is better than what is known.
    pub fn join(&mut self, id: i64, f: &Facts, ex: &Extraction) -> Result<()> {
        let i = self.incident(id)?;
        let mut m = matching::memory(self.tx, id)?;
        if ex.is_new_dispatch && !m.channels.is_empty() && m.channels.iter().all(|c| c.0 != f.system) {
            let name: String = self.tx.query_row("SELECT name FROM systems WHERE id=?1", [f.system], |r| r.get(0))?;
            self.note(id, f.at, "note", format!("{name} sends units too"), Some(f.call))?;
        }
        let old_news = matching::moved_on(&i, &m, f, ex);
        if !old_news && matching::is_told(&i, &m, f, ex) {
            m.told_at = m.told_at.max(f.at);
        }
        m.touch(f, ex, |unit| i.units.iter().any(|u| u.unit_id == unit));
        if !old_news && i.units.is_empty() && i.service == Service::Police {
            let says = |s: fn(UnitStatus) -> bool| ex.units.iter().any(|u| u.status.is_some_and(s));
            if ex.is_new_dispatch || says(is_working) {
                m.cleared_at = None;
            } else if says(|s| s == UnitStatus::Available) {
                m.cleared_at = Some(f.at);
            }
        }
        let locked = self.locked(id)?;
        let free = |field: &str| !locked.iter().any(|l| l == field);
        if ex.is_new_dispatch {
            m.sent_at = m.sent_at.max(f.at);
            m.sent_on = (f.system, f.tgid);
        }
        if let Some((tg, name)) = f.given.as_ref().filter(|g| f.by_dispatcher && m.given != Some(g.0)) {
            m.given = Some(*tg);
            self.note(id, f.at, "note", format!("Units told to use {name}"), Some(f.call))?;
        }
        if !old_news {
            self.tx.execute("UPDATE incidents SET updated_at=MAX(updated_at,?1) WHERE id=?2", params![f.at, id])?;
        }
        self.changed(id);

        if let Some(p) = ex.priority.filter(|p| f.by_dispatcher && *p < i.priority && free("priority")) {
            self.tx.execute("UPDATE incidents SET priority=?1 WHERE id=?2", params![p.as_str(), id])?;
            self.note(id, f.at, "priority", format!("Raised to {}", p.as_str().to_uppercase()), Some(f.call))?;
        }
        // A new reading may know better what it is: "sick person" that turns out to be a cardiac arrest.
        let better = ex.is_new_dispatch && f.by_dispatcher && ex.category.is_some() && (i.category == "other" || ex.priority.is_some_and(|p| p < i.priority) && ex.category.as_deref() != Some("other"));
        if let Some(kind) = ex.incident_type.as_ref().filter(|k| better && **k != i.incident_type && free("incidentType")) {
            self.tx.execute("UPDATE incidents SET incident_type=?1,category=?2 WHERE id=?3", params![kind, ex.category, id])?;
            if free("summary") {
                self.tx.execute("UPDATE incidents SET summary=COALESCE(?1,summary) WHERE id=?2", params![ex.summary, id])?;
            }
            self.note(id, f.at, "note", format!("Now {kind}"), Some(f.call))?;
        }
        if i.summary.is_none() && ex.is_new_dispatch && free("summary") {
            self.tx.execute("UPDATE incidents SET summary=?1 WHERE id=?2", params![ex.summary, id])?;
        }
        // Where somebody is taken, or where one unit happens to be, is not where the incident is.
        let elsewhere = f.own_place && !ex.is_incident_related || f.units.iter().any(|u| matches!(u.status, Some(UnitStatus::Transporting | UnitStatus::AtHospital)));
        let known = i.placement.as_ref().filter(|p| p.confidence >= self.min_confidence).map(|p| p.confidence);
        // A street named in passing isn't where it is, when the dispatcher named another.
        let fits = ex.is_new_dispatch || m.spot.streets.is_empty() || matches!(f.spot.compare(&m.spot), Match::Same | Match::Near) || f.spot.misheard(&m.spot) || f.spot.streets.is_empty();
        if let Some(p) = f.pinned.as_ref().filter(|p| !elsewhere && fits && free("address") && known.is_none_or(|k| ex.is_new_dispatch && p.confidence > k + 0.1)) {
            self.place(id, p, f.at, Some(f.call))?;
            m.spot = if known.is_none() && !m.spot.is_empty() { crate::place::Spot { point: f.spot.point, radius_m: f.spot.radius_m, ..m.spot } } else { f.spot.clone() };
        }
        self.remember(id, &m)
    }

    pub fn place(&mut self, id: i64, p: &Placement, at: i64, call: Option<i64>) -> Result<()> {
        self.tx.execute("UPDATE incidents SET address=?1,lat=?2,lon=?3,placement=?4 WHERE id=?5", params![p.label, p.lat, p.lon, serde_json::to_string(p)?, id])?;
        self.note(id, at, "location", format!("Placed at {}", p.label), call)?;
        // Units already there or on the way move with it.
        for u in self.incident(id)?.units.into_iter().filter(|u| u.cleared_at.is_none()) {
            match u.status {
                UnitStatus::OnScene => self.locate(u.unit_id, &p.into(), "scene", at, call)?,
                UnitStatus::Dispatched | UnitStatus::EnRoute => self.head_for(u.unit_id, Some(&p.into()))?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Follows the units; only goes forward by itself.
    pub fn progress(&mut self, id: i64, at: i64, call: Option<i64>) -> Result<()> {
        let i = self.incident(id)?;
        if i.closed_at.is_some() || self.locked(id)?.iter().any(|l| l == "status") {
            return Ok(());
        }
        let furthest = i.units.iter().map(|u| u.status).max_by_key(|s| rank(*s)).unwrap_or_default();
        let next = match rank(furthest) { 0 => i.status, 1 => IncidentStatus::Dispatched, 2 => IncidentStatus::EnRoute, _ => IncidentStatus::OnScene };
        if next > i.status {
            self.set_status(id, next, at, call)?;
        }
        Ok(())
    }

    pub fn set_status(&mut self, id: i64, s: IncidentStatus, at: i64, call: Option<i64>) -> Result<()> {
        self.tx.execute("UPDATE incidents SET status=?1 WHERE id=?2", params![s.as_str(), id])?;
        let text = match s { IncidentStatus::Pending => "Waiting for units", IncidentStatus::Dispatched => "Units sent", IncidentStatus::EnRoute => "Units en route", IncidentStatus::OnScene => "Units on scene", IncidentStatus::UnderControl => "Under control", IncidentStatus::Closed => "Closed" };
        self.note(id, at, "status", text, call)
    }

    /// Puts back in service who is on an incident without being named or heard in this call. Who takes a patient away goes on doing so.
    pub fn rest_is_done(&mut self, id: i64, f: &Facts) -> Result<()> {
        let stays = |unit: i64| f.speaker == Some(unit) || f.units.iter().any(|m| m.unit == unit);
        for u in self.incident(id)?.units.into_iter().filter(|u| u.cleared_at.is_none() && !stays(u.unit_id) && !matches!(u.status, UnitStatus::Transporting | UnitStatus::AtHospital)) {
            self.report(&Meant { unit: u.unit_id, status: Some(UnitStatus::Available) }, Some(id), false, f)?;
        }
        Ok(())
    }

    /// CPR needs no dispatcher to be urgent. "Sick person" is then a cardiac arrest; a crash stays a crash.
    fn life_and_death(&mut self, id: i64, f: &Facts) -> Result<()> {
        const KIND: &str = "Cardiac arrest";
        let (i, locked) = (self.incident(id)?, self.locked(id)?);
        let free = |field: &str| !locked.iter().any(|l| l == field);
        if i.priority > Priority::P1 && free("priority") {
            self.tx.execute("UPDATE incidents SET priority='p1' WHERE id=?1", [id])?;
            self.note(id, f.at, "priority", "Raised to P1", Some(f.call))?;
        }
        if matches!(i.category.as_str(), "medical" | "welfare" | "other") && i.incident_type != KIND && free("incidentType") {
            self.tx.execute("UPDATE incidents SET incident_type=?1,category='medical' WHERE id=?2", params![KIND, id])?;
            self.note(id, f.at, "note", format!("Now {KIND}"), Some(f.call))?;
        }
        Ok(())
    }

    /// Turning points, each once. Whoever reports one from the working channel is there.
    pub fn reported(&mut self, id: i64, f: &Facts, ex: &Extraction) -> Result<()> {
        let (i, milestones) = (self.incident(id)?, &ex.milestones);
        // On a busy channel "starting the CPR" without a name may belong to the call next to this one.
        let named = !ex.units.is_empty() && f.units.iter().any(|m| i.units.iter().any(|u| u.unit_id == m.unit && u.cleared_at.is_none()));
        let fits = named || matches!(i.category.as_str(), "medical" | "welfare");
        for m in milestones.iter().filter(|m| !i.progress.contains(m) && (fits || *m != sm_core::CPR)) {
            self.note(id, f.at, "progress", m.as_str(), Some(f.call))?;
            if m == sm_core::CPR {
                self.life_and_death(id, f)?;
            }
        }
        let Some(unit) = f.speaker.filter(|_| !milestones.is_empty() && !f.by_dispatcher && f.role == TalkgroupRole::Tactical) else { return Ok(()) };
        if self.unit(unit)?.incident_id == Some(id) {
            self.report(&Meant { unit, status: Some(UnitStatus::OnScene) }, Some(id), false, f)?;
        }
        Ok(())
    }

    pub fn close(&mut self, id: i64, reason: &str, text: &str, at: i64, call: Option<i64>) -> Result<()> {
        for u in self.incident(id)?.units.into_iter().filter(|u| u.cleared_at.is_none()) {
            self.tx.execute("UPDATE incident_units SET cleared_at=?1 WHERE incident_id=?2 AND unit_id=?3", params![at, id, u.unit_id])?;
            // One still taking somebody to hospital goes on doing so. After silence nobody knows.
            let left = if reason == "quiet" { UnitStatus::Unknown } else { UnitStatus::Available };
            let status = if matches!(u.status, UnitStatus::Transporting | UnitStatus::AtHospital) && reason != "quiet" { u.status } else { left };
            self.tx.execute("UPDATE units SET incident_id=NULL,status=?1,status_at=?2,dest_lat=CASE WHEN ?1='transporting' THEN dest_lat END,dest_lon=CASE WHEN ?1='transporting' THEN dest_lon END,dest_label=CASE WHEN ?1='transporting' THEN dest_label END WHERE id=?3 AND incident_id=?4", params![status.as_str(), at, u.unit_id, id])?;
            self.unit_changed(u.unit_id);
        }
        self.tx.execute("UPDATE incidents SET status='closed',closed_at=?1,close_reason=?2,updated_at=MAX(updated_at,?1) WHERE id=?3", params![at, reason, id])?;
        self.note(id, at, "closed", text, call)
    }

    pub fn reopen(&mut self, id: i64, at: i64, text: &str, call: Option<i64>) -> Result<()> {
        self.tx.execute("UPDATE incidents SET status='pending',closed_at=NULL,close_reason=NULL,merged_into=NULL,updated_at=MAX(updated_at,?1) WHERE id=?2", params![at, id])?;
        self.note(id, at, "reopened", text, call)
    }

    /// Opens one again that was called over too soon, with the crews that were still on it and haven't gone elsewhere since.
    pub fn resume(&mut self, id: i64, at: i64, text: &str, call: Option<i64>) -> Result<()> {
        let old = self.incident(id)?;
        self.reopen(id, at, text, call)?;
        for u in old.units.iter().filter(|u| u.cleared_at.is_some() && u.cleared_at == old.closed_at && matches!(u.status, UnitStatus::Dispatched | UnitStatus::EnRoute | UnitStatus::OnScene)) {
            if self.tx.execute("UPDATE units SET incident_id=?1,status=?2 WHERE id=?3 AND incident_id IS NULL AND status='available' AND status_at=?4", params![id, u.status.as_str(), u.unit_id, old.closed_at])? > 0 {
                self.tx.execute("UPDATE incident_units SET cleared_at=NULL WHERE incident_id=?1 AND unit_id=?2", params![id, u.unit_id])?;
                self.unit_changed(u.unit_id);
            }
        }
        self.progress(id, at, call)
    }

    // ------------------------------------------------------------ units

    /// The unit as this incident already lists it. Both counties name the crew one of them lends to the other.
    pub fn listed(&mut self, id: i64, unit: i64, f: &Facts) -> Result<i64> {
        let there: Option<i64> = self.tx.query_row("SELECT o.id FROM incident_units iu JOIN units o ON o.id=iu.unit_id JOIN units me ON me.key=o.key AND me.system_id<>o.system_id WHERE iu.incident_id=?1 AND iu.cleared_at IS NULL AND me.id=?2 AND NOT EXISTS(SELECT 1 FROM incident_units x WHERE x.incident_id=?1 AND x.unit_id=?2 AND x.cleared_at IS NULL)", params![id, unit], |r| r.get(0)).optional()?;
        let Some(there) = there else { return Ok(unit) };
        let own = self.unit(unit)?;
        if own.incident_id.is_some() {
            self.report(&Meant { unit, status: Some(UnitStatus::Available) }, None, false, f)?;
        }
        Ok(there)
    }

    /// Takes a unit off whatever it is on.
    pub fn release(&mut self, unit: &Unit, at: i64, why: &str, call: Option<i64>) -> Result<()> {
        let Some(id) = unit.incident_id else { return Ok(()) };
        self.tx.execute("UPDATE incident_units SET cleared_at=COALESCE(cleared_at,?1) WHERE incident_id=?2 AND unit_id=?3", params![at, id, unit.id])?;
        self.tx.execute("UPDATE units SET incident_id=NULL WHERE id=?1", [unit.id])?;
        self.note(id, at, "unit", format!("{} {why}", unit.name), call)
    }

    /// Nothing heard from a unit for too long: nobody knows what it does now.
    pub fn lose(&mut self, unit: i64, at: i64) -> Result<()> {
        let u = self.unit(unit)?;
        if let Some(id) = u.incident_id {
            self.tx.execute("UPDATE incident_units SET status='unknown' WHERE incident_id=?1 AND unit_id=?2", params![id, unit])?;
        }
        self.release(&u, at, "not heard from any more", None)?;
        self.tx.execute("UPDATE units SET status='unknown',status_at=?1,dest_lat=NULL,dest_lon=NULL,dest_label=NULL WHERE id=?2", params![at, unit])?;
        self.unit_changed(unit);
        Ok(())
    }

    /// One unit's news. `here` is the incident the call belongs to, used only for a unit that is free.
    pub fn report(&mut self, m: &Meant, here: Option<i64>, sent: bool, f: &Facts) -> Result<()> {
        let unit = self.unit(m.unit)?;
        self.unit_changed(unit.id);
        // Calls can finish out of order; old news changes nothing.
        if unit.status_at.is_some_and(|t| t > f.at) {
            return Ok(());
        }
        let status = m.status.or(sent.then_some(UnitStatus::Dispatched));
        let Some(status) = status.filter(|s| *s != UnitStatus::Unknown) else { return Ok(()) };
        let call = Some(f.call);
        // The end of the last call, heard just as the next one is read out.
        if status == UnitStatus::Available && unit.status == UnitStatus::Dispatched && unit.status_at.is_some_and(|t| f.at - t < JUST_SENT) {
            return Ok(());
        }
        if !is_working(status) {
            self.release(&unit, f.at, words(status), call)?;
            self.tx.execute("UPDATE incident_units SET status=?1 WHERE incident_id=?2 AND unit_id=?3", params![status.as_str(), unit.incident_id, unit.id])?;
            self.tx.execute("UPDATE units SET status=?1,status_at=?2,dest_lat=NULL,dest_lon=NULL,dest_label=NULL WHERE id=?3", params![status.as_str(), f.at, unit.id])?;
            return Ok(());
        }
        let incident = match (unit.incident_id, here) {
            (Some(on), Some(to)) if on != to && sent => {
                self.release(&unit, f.at, "sent to another call", call)?;
                Some(to)
            }
            (Some(on), _) => Some(on),
            (None, to) => to.filter(|_| unit.incident_id.is_none()),
        };
        let same = incident == unit.incident_id;
        // Reading a dispatch again doesn't send back a unit that has arrived.
        if same && incident.is_some() && rank(status) <= rank(unit.status) {
            return Ok(());
        }
        if let Some(id) = incident {
            let col = match status { UnitStatus::EnRoute => "en_route_at", UnitStatus::OnScene => "on_scene_at", UnitStatus::Transporting | UnitStatus::AtHospital => "transporting_at", _ => "dispatched_at" };
            self.tx.execute(&format!("INSERT INTO incident_units(incident_id,unit_id,status,{col}) VALUES(?1,?2,?3,?4) ON CONFLICT DO UPDATE SET status=?3,cleared_at=NULL,{col}=CASE WHEN cleared_at IS NULL THEN COALESCE({col},?4) ELSE ?4 END"), params![id, unit.id, status.as_str(), f.at])?;
            self.note(id, f.at, "unit", format!("{} {}", unit.name, words(status)), call)?;
        }
        self.tx.execute("UPDATE units SET status=?1,status_at=?2,incident_id=?3 WHERE id=?4", params![status.as_str(), f.at, incident, unit.id])?;
        self.whereabouts(&unit, status, incident, f)?;
        if let Some(id) = incident {
            self.progress(id, f.at, call)?;
        }
        Ok(())
    }

    /// Where a unit is or goes, only as far as somebody said so.
    fn whereabouts(&mut self, unit: &Unit, status: UnitStatus, incident: Option<i64>, f: &Facts) -> Result<()> {
        let scene = match incident {
            Some(id) => self.incident(id)?.placement.filter(|p| p.confidence >= self.min_confidence),
            None => None,
        };
        let said = f.pinned.as_ref().filter(|p| scene.as_ref().is_none_or(|s| crate::place::metres((s.lat, s.lon), (p.lat, p.lon)) > 150.0));
        match status {
            UnitStatus::Dispatched | UnitStatus::EnRoute => self.head_for(unit.id, scene.as_ref().map(Target::from).as_ref()),
            UnitStatus::OnScene => {
                self.head_for(unit.id, None)?;
                match &scene { Some(p) => self.locate(unit.id, &p.into(), "scene", f.at, Some(f.call)), None => Ok(()) }
            }
            UnitStatus::Transporting => self.head_for(unit.id, said.map(Target::from).as_ref()),
            UnitStatus::AtHospital => {
                let there = match (said, unit.dest_lat.zip(unit.dest_lon)) {
                    (Some(p), _) => Some(p.into()),
                    // "Arrived at the hospital": the one it was heading for.
                    (None, Some((lat, lon))) if unit.status == UnitStatus::Transporting => Some(Target { lat, lon, label: unit.dest_label.clone().unwrap_or_default() }),
                    _ => None,
                };
                self.head_for(unit.id, None)?;
                match there { Some(t) => self.locate(unit.id, &t, "hospital", f.at, Some(f.call)), None => Ok(()) }
            }
            _ => Ok(()),
        }
    }

    pub fn head_for(&mut self, unit: i64, to: Option<&Target>) -> Result<()> {
        if self.track {
            self.tx.execute("UPDATE units SET dest_lat=?1,dest_lon=?2,dest_label=?3 WHERE id=?4", params![to.map(|t| t.lat), to.map(|t| t.lon), to.map(|t| t.label.as_str()), unit])?;
            self.unit_changed(unit);
        }
        Ok(())
    }

    pub fn locate(&mut self, unit: i64, t: &Target, source: &str, at: i64, call: Option<i64>) -> Result<()> {
        if !self.track {
            return Ok(());
        }
        // A fresh GPS point beats anything inferred, and old news never beats newer.
        let newer: bool = self.tx.query_row("SELECT COALESCE(loc_at>?1 OR loc_source='gps' AND ?2<>'gps' AND loc_at>?1-120000,0) FROM units WHERE id=?3", params![at, source, unit], |r| r.get(0))?;
        if newer {
            return Ok(());
        }
        self.tx.execute("UPDATE units SET lat=?1,lon=?2,loc_at=?3,loc_source=?4 WHERE id=?5", params![t.lat, t.lon, at, source, unit])?;
        let last: Option<(f64, f64, String, String)> = self.tx.query_row("SELECT lat,lon,source,status FROM unit_track WHERE unit_id=?1 ORDER BY at DESC,id DESC LIMIT 1", [unit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        let u = self.unit(unit)?;
        // Standing still isn't a track.
        let moved = last.is_none_or(|(lat, lon, src, status)| crate::place::metres((lat, lon), (t.lat, t.lon)) > 25.0 || src != source || status != u.status.as_str());
        if moved {
            self.tx.execute("INSERT INTO unit_track(unit_id,at,lat,lon,source,status,label,incident_id,call_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![unit, at, t.lat, t.lon, source, u.status.as_str(), (!t.label.is_empty()).then_some(&t.label), u.incident_id, call])?;
        }
        self.unit_changed(unit);
        Ok(())
    }

    /// Positions given with the call itself.
    pub fn positions(&mut self, f: &Facts) -> Result<()> {
        for (unit, lat, lon) in &f.gps {
            self.locate(*unit, &Target { lat: *lat, lon: *lon, label: String::new() }, "gps", f.at, Some(f.call))?;
        }
        if let (true, Some(unit), Some(p)) = (f.own_place, f.speaker, &f.pinned) {
            self.locate(unit, &p.into(), "spoken", f.at, Some(f.call))?;
        }
        Ok(())
    }
}

/// The service of an incident opened from a mixed channel.
pub fn service_of(s: Service, category: Option<&str>) -> Service {
    match (s, category) {
        (Service::Other, Some("fire" | "alarm" | "rescue" | "hazmat")) => Service::Fire,
        (Service::Other, Some("medical")) => Service::Ems,
        (Service::Other, Some("violence" | "weapon" | "theft" | "disturbance" | "suspicious" | "traffic" | "pursuit" | "missing" | "welfare")) => Service::Police,
        (s, _) => s,
    }
}
