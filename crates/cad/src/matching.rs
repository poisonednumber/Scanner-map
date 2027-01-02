//! Which incident a call belongs to. Evidence is added up in points; only close calls go to the judge.

use crate::board::is_working;
use crate::facts::Facts;
use crate::place::{Match, Spot};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sm_core::{Extraction, Incident, Service, TalkgroupRole, UnitStatus};

const MINUTE: i64 = 60_000;
/// "Engine 74 responding" this soon after a dispatch answers it.
const ACK: i64 = 45_000;
/// Where crews come from home, one that was paged says it is going only minutes later.
const TURNS_OUT: i64 = 10 * MINUTE;
/// A radio that talked on an incident keeps belonging to it this long.
const RADIO_TIE: i64 = 60 * MINUTE;
/// After this long without a word about the incident, its radios alone don't bring it back: they have moved on.
const RADIO_LOST: i64 = 20 * MINUTE;
/// Even when what it says could be about anything.
const RADIO_SURE: i64 = 10 * MINUTE;
/// The same kind of thing on the same channel is read out again within this time.
const REREAD: i64 = 15 * MINUTE;
/// An officer asks for a call that has been waiting no longer than this.
const WAITING: i64 = 60 * MINUTE;
/// A call is offered with no more than the part of town, and its address read to whoever takes it, within this time.
const OFFERED: i64 = 3 * MINUTE;
/// The crew's own channel repeats a dispatch within this.
const READ_BACK: i64 = 5 * MINUTE;
/// Different kinds at one address this close together are usually one event.
const TURNED_INTO: i64 = 20 * MINUTE;
/// Two calls to the same long house number on different streets this close together are one, with a street heard wrong.
const SAME_NUMBER: i64 = 10 * MINUTE;
/// An incident that went quiet comes back when it is read out again within this time.
const REOPEN: i64 = 45 * MINUTE;
/// Its crew, still at work, brings it back within this time.
const SPEAKS_UP: i64 = 30 * MINUTE;
/// One called over on the radio comes back only this soon: whoever speaks later is on something else.
const CALLED_OVER: i64 = 10 * MINUTE;
/// And its units may still say "clear" this long after.
const LATE_CLEAR: i64 = 120 * MINUTE;
/// The same address with other units after this long without a word is as likely a new call.
const GONE_COLD: i64 = 15 * MINUTE;
/// A channel this many incidents were given lately is everybody's, not one incident's own.
const SHARED: i64 = 3;
const SHARED_FOR: i64 = 120 * MINUTE;
/// A channel units were told to use is theirs until nobody has spoken of the incident for this long.
const GIVEN: i64 = 20 * MINUTE;
/// Without being given to it, a channel is an incident's own for this long after somebody spoke of it there.
const ITS_CHANNEL: i64 = 10 * MINUTE;
/// Where units are also sent from, the next words are soon about something else.
const SENT_FROM: i64 = 4 * MINUTE;
/// Points needed to belong, and the lead over the runner-up.
const ENOUGH: f64 = 1.5;
const LEAD: f64 = 1.0;
/// A full address somewhere else outweighs one unit and its radio.
const ANOTHER_HOUSE: f64 = 4.0;

/// The matcher's memory of an incident, kept in the database so a restart loses nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    pub spot: Spot,
    /// When units were last sent, and on which channel.
    pub sent_at: i64,
    pub sent_on: (i64, i64),
    /// (system, talkgroup, last time)
    pub channels: Vec<(i64, i64, i64)>,
    /// (system, radio, last time)
    pub radios: Vec<(i64, i64, i64)>,
    /// The channel its units were told to use: (system, talkgroup).
    pub given: Option<(i64, i64)>,
    /// The note as the AI wrote it. Another one in its place is somebody else's.
    pub note: Option<String>,
    /// When somebody said they were clear while no unit was known to be on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleared_at: Option<i64>,
    /// When somebody last said something that can only be about it. Small talk of the same officers isn't.
    pub told_at: i64,
    /// An incident that is probably the same event, and those a person said are not.
    pub same: Option<i64>,
    pub not_same: Vec<i64>,
    /// Its number in an older Scanner Map, so bringing that over again doesn't double it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub v2: Option<i64>,
}

impl Memory {
    /// Talk that names nothing may belong here, but must not make the next such talk belong as well.
    pub fn touch(&mut self, f: &Facts, ex: &Extraction, on_it: impl Fn(i64) -> bool) {
        if !f.units.iter().any(|u| on_it(u.unit)) && f.spot.is_empty() && !ex.is_incident_related && !ex.is_new_dispatch {
            return;
        }
        fn put(list: &mut Vec<(i64, i64, i64)>, a: i64, b: i64, at: i64) {
            list.retain(|x| (x.0, x.1) != (a, b));
            list.insert(0, (a, b, at));
            list.truncate(40);
        }
        put(&mut self.channels, f.system, f.tgid, f.at);
        for r in &f.radios {
            put(&mut self.radios, f.system, *r, f.at);
        }
    }
}

pub struct Open {
    pub incident: Incident,
    pub memory: Memory,
}

impl Open {
    fn has(&self, unit: i64) -> bool {
        self.incident.units.iter().any(|u| u.unit_id == unit && u.cleared_at.is_none())
    }
    /// For the judge.
    pub fn describe(&self, at: i64) -> String {
        let units: Vec<&str> = self.incident.units.iter().filter(|u| u.cleared_at.is_none()).map(|u| u.name.as_str()).collect();
        format!("{} at {}, opened {} min ago, units: {}. {}", self.incident.incident_type, self.incident.address.as_deref().unwrap_or("an unknown place"), (at - self.incident.opened_at) / MINUTE, if units.is_empty() { "none".into() } else { units.join(", ") }, self.incident.summary.as_deref().unwrap_or(""))
    }
}

pub enum Verdict {
    /// Belongs to this open incident.
    One(i64),
    /// A closed one that starts again.
    Again(i64),
    New,
    None,
    /// Could be one of these, best first; and what to do when nobody can say.
    Unclear(Vec<i64>, Box<Verdict>),
}

pub fn load(c: &Connection, filter: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<Open>> {
    sm_core::db::incidents(c, filter, args)?.into_iter().map(|incident| Ok(Open { memory: memory(c, incident.id)?, incident })).collect()
}
pub fn open(c: &Connection) -> Result<Vec<Open>> {
    load(c, "WHERE i.closed_at IS NULL ORDER BY i.updated_at DESC LIMIT 300", &[])
}
pub fn memory(c: &Connection, id: i64) -> Result<Memory> {
    let s: Option<String> = c.query_row("SELECT state FROM incidents WHERE id=?1", [id], |r| r.get(0)).optional()?;
    Ok(s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

fn family(category: &str) -> &'static [&'static str] {
    match category {
        "fire" | "alarm" | "hazmat" | "utility" => &["fire"],
        "rescue" => &["fire", "crash", "hurt"],
        "crash" => &["crash", "hurt"],
        "traffic" => &["crash"],
        "medical" => &["hurt", "people"],
        "violence" | "weapon" => &["people", "hurt"],
        "disturbance" | "suspicious" | "theft" | "pursuit" | "welfare" | "missing" => &["people"],
        _ => &["fire", "crash", "hurt", "people"],
    }
}
/// A hold-up alarm is as much a robbery as an alarm, a burglar alarm as much a burglary.
fn is_police_alarm(kind: &str, category: &str) -> bool {
    let kind = kind.to_lowercase().replace(['-', ' '], "");
    category == "alarm" && ["holdup", "heldup", "panic", "duress", "burglar", "intrusion", "robbery"].iter().any(|w| kind.contains(w))
}
/// Like `related`, for (type, category).
pub fn akin(a: (&str, &str), b: (&str, &str)) -> bool {
    let people = |x: (&str, &str)| is_police_alarm(x.0, x.1) || family(x.1).contains(&"people");
    related(a.1, b.1) || (is_police_alarm(a.0, a.1) || is_police_alarm(b.0, b.1)) && people(a) && people(b)
}
/// Kinds that can be two sides of one event: a crash and an injury, a fight and a stabbing.
pub fn related(a: &str, b: &str) -> bool {
    a == b || family(a).iter().any(|f| family(b).contains(f))
}

/// Whether a call can start an incident at all.
fn can_open(f: &Facts, ex: &Extraction) -> bool {
    ex.is_new_dispatch && ex.incident_type.is_some() && f.role != TalkgroupRole::Hospital && (!f.spot.is_empty() || !f.units.is_empty())
}

pub fn decide(c: &Connection, open: &[Open], f: &Facts, ex: &Extraction) -> Result<Verdict> {
    if ex.is_new_dispatch { dispatch(c, open, f, ex) } else { Ok(follow_up(open, f, ex, everybodys(c, f)?)) }
}

fn dispatch(c: &Connection, open: &[Open], f: &Facts, ex: &Extraction) -> Result<Verdict> {
    let kind = ex.category.as_deref().unwrap_or("other");
    let otherwise = if can_open(f, ex) { Verdict::New } else { Verdict::None };
    let mut maybe = vec![];
    let mut read_back = vec![];
    for o in open {
        let i = &o.incident;
        let quiet = f.at - i.updated_at;
        let here = f.spot.compare(&o.memory.spot);
        let shared = f.units.iter().any(|u| o.has(u.unit));
        let same_kind = i.category == kind;
        let akin = akin((&i.incident_type, &i.category), (ex.incident_type.as_deref().unwrap_or_default(), kind));
        match here {
            Match::Same if same_kind && (shared || quiet < GONE_COLD || f.at - o.memory.sent_at < 2 * REREAD) => return Ok(Verdict::One(i.id)),
            Match::Same if akin && (shared || f.at - i.opened_at < TURNED_INTO) => return Ok(Verdict::One(i.id)),
            Match::Different if akin && f.at - i.opened_at < SAME_NUMBER && f.spot.misheard(&o.memory.spot) => return Ok(Verdict::One(i.id)),
            // Both counties send the same truck to 1290 Main Street: one fire, however many towns have a Main Street.
            Match::Different if same_kind && f.at - i.opened_at < SAME_NUMBER && f.spot.same_words(&o.memory.spot) && (shared || same_crew(c, f, i)?) => return Ok(Verdict::One(i.id)),
            // And 4409 on one channel is 4400 on the other, or the same number with the street heard wrong.
            Match::Near | Match::Different if akin && f.at - i.opened_at < SAME_NUMBER && (here == Match::Near || f.spot.same_number_around(&o.memory.spot)) && same_crew(c, f, i)? => return Ok(Verdict::One(i.id)),
            // More engines asked for "the structure fire on Sampleton", which was sent out with its house number.
            Match::Different | Match::Near | Match::Unknown if same_kind && kind == "fire" && f.at - i.opened_at < SAME_NUMBER && f.spot.on_its_street(&o.memory.spot) => return Ok(Verdict::One(i.id)),
            // The same crews to the same building: the flat was misheard once.
            Match::Different if same_kind && shared && f.at - i.opened_at < REREAD && f.spot.same_building(&o.memory.spot) => return Ok(Verdict::One(i.id)),
            // The crew's channel reads the building back, and another flat was heard.
            Match::Different if akin && f.role != TalkgroupRole::Dispatch && f.at - i.opened_at < READ_BACK && f.spot.same_building(&o.memory.spot) => read_back.push(i.id),
            // Crews repeating on their own channel what they were just sent to; the map couldn't tell where it is.
            Match::Different | Match::Near | Match::Unknown if shared && f.role != TalkgroupRole::Dispatch && f.pinned.is_none() && akin && f.at - i.opened_at < SAME_NUMBER => return Ok(Verdict::One(i.id)),
            Match::Same if shared => return Ok(Verdict::One(i.id)),
            Match::Same => maybe.push(i.id),
            Match::Near if same_kind && shared => return Ok(Verdict::One(i.id)),
            // Two houses don't catch fire side by side: the next alarm names the neighbour's.
            Match::Near if same_kind && kind == "fire" && quiet < REREAD && f.spot.next_door(&o.memory.spot) => return Ok(Verdict::One(i.id)),
            Match::Near if akin && quiet < REREAD => maybe.push(i.id),
            // Read again without the address, or with one that wasn't understood.
            Match::Unknown if same_kind && shared && quiet < REREAD => return Ok(Verdict::One(i.id)),
            Match::Unknown if same_kind && quiet < REREAD && f.spot.is_empty() && o.memory.sent_on == (f.system, f.tgid) => maybe.push(i.id),
            // "Send me the suspicious person on MK": very likely the one that waits, whatever was heard of the street.
            Match::Unknown | Match::Near if f.asks_for && same_kind && f.at - i.opened_at < WAITING && o.memory.sent_on == (f.system, f.tgid) => maybe.push(i.id),
            Match::Unknown | Match::Different if akin && f.at - i.opened_at < OFFERED && o.memory.sent_on == (f.system, f.tgid) && o.memory.spot.is_area() && f.spot.number.is_some() => maybe.push(i.id),
            // A shop by its name, then the same name as if it were a street.
            Match::Unknown if akin && f.at - i.opened_at < SAME_NUMBER && o.memory.sent_on == (f.system, f.tgid) && f.spot.same_name(&o.memory.spot) => maybe.push(i.id),
            _ => {}
        }
    }
    if let [one] = read_back[..] {
        return Ok(Verdict::One(one));
    }
    if !maybe.is_empty() {
        return Ok(Verdict::Unclear(maybe, Box::new(otherwise)));
    }
    let closed = load(c, "WHERE i.closed_at>?1 AND i.close_reason='quiet' ORDER BY i.closed_at DESC LIMIT 100", &[&(f.at - REOPEN)])?;
    // Calls nobody has taken yet are read out again now and then, long after they went quiet.
    // Not so on a fire or EMS channel: every dispatch there names a crew, and one without was only misheard.
    let sends_crews = sm_core::db::talkgroup(c, f.system, f.tgid)?.is_some_and(|t| matches!(t.service, Service::Fire | Service::Ems));
    let waits = |o: &Open| !sends_crews && o.incident.units.is_empty();
    let again = |o: &Open| f.spot.compare(&o.memory.spot) == Match::Same || waits(o) && ex.incident_type.as_ref() == Some(&o.incident.incident_type) && f.spot.misheard(&o.memory.spot);
    if let Some(o) = closed.iter().find(|o| o.incident.category == kind && (waits(o) || o.incident.closed_at.is_some_and(|c| f.at - c < GONE_COLD) || o.incident.units.iter().any(|u| f.units.iter().any(|m| m.unit == u.unit_id))) && again(o)) {
        return Ok(Verdict::Again(o.incident.id));
    }
    Ok(otherwise)
}

/// Whether a unit on this call is at work on that incident under its neighbours' listing: each system keeps its own.
fn same_crew(c: &Connection, f: &Facts, i: &Incident) -> Result<bool> {
    let mut q = c.prepare_cached("SELECT EXISTS(SELECT 1 FROM units me JOIN units o ON o.key=me.key WHERE me.id=?1 AND o.id=?2)")?;
    for (a, b) in f.units.iter().flat_map(|a| i.units.iter().filter(|b| b.cleared_at.is_none()).map(move |b| (a.unit, b.unit_id))) {
        if q.query_row([a, b], |r| r.get(0))? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn everybodys(c: &Connection, f: &Facts) -> Result<bool> {
    let n: i64 = c.query_row("SELECT COUNT(*) FROM incidents WHERE opened_at>?1 AND json_extract(state,'$.given[0]')=?2 AND json_extract(state,'$.given[1]')=?3", params![f.at - SHARED_FOR, f.system, f.tgid], |r| r.get(0))?;
    Ok(n >= SHARED)
}

fn follow_up(open: &[Open], f: &Facts, ex: &Extraction, shared: bool) -> Verdict {
    let leaving = f.units.iter().any(|u| matches!(u.status, Some(UnitStatus::Transporting | UnitStatus::AtHospital)));
    let mut scores: Vec<(f64, i64)> = open.iter().map(|o| (score(open, o, f, ex, leaving, shared), o.incident.id)).filter(|s| s.0 > 0.0).collect();
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    match scores[..] {
        [(best, id), ref rest @ ..] if best >= ENOUGH => {
            let close: Vec<i64> = rest.iter().take_while(|s| best - s.0 < LEAD && s.0 >= ENOUGH).map(|s| s.1).collect();
            if close.is_empty() { Verdict::One(id) } else { Verdict::Unclear(std::iter::once(id).chain(close).take(4).collect(), Box::new(Verdict::None)) }
        }
        _ => Verdict::None,
    }
}

fn score(open: &[Open], o: &Open, f: &Facts, ex: &Extraction, leaving: bool, shared: bool) -> f64 {
    let here = (f.system, f.tgid);
    let ours = f.units.iter().any(|u| o.has(u.unit));
    let place = match f.spot.compare(&o.memory.spot) {
        Match::Different if ours && f.spot.same_building(&o.memory.spot) => Match::Same,
        // Read out again on the working channel: the number may be garbled, the map still knew the house.
        Match::Different | Match::Near if f.spot.same_door(&o.memory.spot) => Match::Same,
        p => p,
    };
    // What another incident has word for word is no slip of this one.
    let exact = open.iter().any(|x| x.incident.id != o.incident.id && f.spot.compare(&x.memory.spot) == Match::Same);
    let mut s = 0.0;
    s += 3.0 * f.units.iter().filter(|u| o.has(u.unit)).count().min(3) as f64;
    if !leaving {
        s += match place { Match::Same => 4.0, Match::Different | Match::Near if f.at - o.incident.opened_at < SAME_NUMBER && !exact && (f.spot.misheard(&o.memory.spot) || f.spot.slip_of(&o.memory.spot)) => 3.0, Match::Near => 1.0, Match::Unknown => 0.0, Match::Different if f.spot.number.is_some() && o.memory.spot.number.is_some() => -ANOTHER_HOUSE, Match::Different => -2.0 };
    }
    let told = o.memory.told_at.max(o.incident.opened_at);
    let leaves = f.leaving || ex.units.iter().any(|u| u.status == Some(UnitStatus::Available));
    // Officers on their own channel talk all night, about one thing after another.
    let drifted = o.incident.service == Service::Police && f.at - told > RADIO_LOST && !ours && !leaves && !matches!(place, Match::Same | Match::Near);
    // Other crews talking among themselves, as on a channel for everybody.
    let strangers = !f.units.is_empty() && f.units.iter().all(|u| u.status.is_none() && !o.has(u.unit)) && o.incident.units.iter().any(|u| u.cleared_at.is_none());
    if !strangers && f.radios.iter().any(|r| o.memory.radios.iter().any(|x| (x.0, x.1) == (f.system, *r) && f.at - x.2 < RADIO_TIE)) {
        // On a channel everybody uses, a radio soon talks about something else.
        let own = f.radios.iter().filter(|r| o.memory.radios.iter().any(|x| (x.0, x.1) == (f.system, **r) && f.at - x.2 < RADIO_SURE)).count();
        let lost = drifted || f.at - o.incident.updated_at > RADIO_LOST && !ours && place != Match::Same;
        s += if lost { 0.5 } else if ex.is_incident_related && place != Match::Different || f.role == TalkgroupRole::Tactical || own * 2 > f.radios.len() { 2.0 } else { 1.0 };
    }
    // The first words after a dispatch are nearly always the answer to it; a unit busy elsewhere outweighs this.
    // It doesn't come with an address of its own.
    let another = !f.spot.streets.is_empty() && !matches!(place, Match::Same | Match::Near) && !f.spot.misheard(&o.memory.spot);
    // "That is clear, domestic, 405 at 1344" names its kind: not the information call read out since.
    let says = |x: &Open| ex.category.as_deref().is_some_and(|c| c != "other" && c == x.incident.category) && x.memory.sent_on == here && (0..SAME_NUMBER).contains(&(f.at - x.memory.sent_at));
    let another = another || !says(o) && (o.incident.category == "other" || !related(&o.incident.category, ex.category.as_deref().unwrap_or(&o.incident.category))) && open.iter().any(says);
    let just_sent = |x: &Open| x.memory.sent_on == here && (0..ACK).contains(&(f.at - x.memory.sent_at));
    if says(o) && !just_sent(o) && open.iter().any(|x| just_sent(x) && !says(x)) && open.iter().filter(|x| says(x)).count() == 1 {
        s += 1.5;
    }
    if !another && o.memory.sent_on == here && (0..ACK).contains(&(f.at - o.memory.sent_at)) && ex.is_incident_related {
        s += 1.5;
    }
    // "Engine 12 responding", minutes after the one call that named no crew and that nobody has answered yet.
    let goes = f.units.iter().any(|u| matches!(u.status, Some(UnitStatus::EnRoute | UnitStatus::OnScene))) && !f.units.iter().any(|u| open.iter().any(|x| x.has(u.unit)));
    let waits = |x: &Open| x.memory.sent_on == here && (ACK..TURNS_OUT).contains(&(f.at - x.memory.sent_at)) && matches!(x.incident.service, Service::Fire | Service::Ems) && x.incident.units.is_empty();
    if goes && !another && place != Match::Different && waits(o) && open.iter().filter(|x| waits(x)).count() == 1 {
        s += 1.5;
    }
    // A working channel given to one incident.
    if f.role != TalkgroupRole::Dispatch && f.role != TalkgroupRole::Hospital {
        let using = |x: &Open| {
            let given = x.memory.given == Some(here);
            let lasts = if given { GIVEN } else if x.memory.sent_on == here { SENT_FROM } else { ITS_CHANNEL };
            given && f.at - x.memory.sent_at < GIVEN || x.memory.channels.iter().any(|c| (c.0, c.1) == here && f.at - c.2 < lasts)
        };
        if !strangers && !drifted && using(o) && open.iter().filter(|x| using(x)).count() == 1 {
            s += if shared { 0.5 } else { 1.5 };
        }
    }
    if s > 0.0 && ex.category.as_deref() == Some(o.incident.category.as_str()) {
        s += 0.5;
    }
    s
}

/// Whether the words themselves are about this incident, whoever's radio they came from.
pub fn is_told(i: &Incident, m: &Memory, f: &Facts, ex: &Extraction) -> bool {
    let named = f.units.iter().any(|u| i.units.iter().any(|x| x.unit_id == u.unit && x.cleared_at.is_none()));
    let kind = i.category != "other" && ex.category.as_deref() == Some(i.category.as_str());
    ex.is_new_dispatch || named || kind || ex.incident_status.is_some() || matches!(f.spot.compare(&m.spot), Match::Same | Match::Near)
}

/// Officers go from one thing to the next without a word to the dispatcher. After a long silence, their names alone don't
/// keep the old one open; its address, its kind, or their leaving it does.
pub fn moved_on(i: &Incident, m: &Memory, f: &Facts, ex: &Extraction) -> bool {
    let is_told = matches!(f.spot.compare(&m.spot), Match::Same | Match::Near) || ex.category.as_deref() == Some(i.category.as_str());
    let leaves = f.units.iter().any(|u| u.status.is_some_and(|s| !matches!(s, UnitStatus::Dispatched | UnitStatus::EnRoute | UnitStatus::OnScene | UnitStatus::Unknown)));
    i.service == Service::Police && f.service == Service::Police && !ex.is_new_dispatch && f.at - i.updated_at > RADIO_LOST && !is_told && !leaves
}

/// A quietly closed incident whose crew turns out to be there still. Not when the crew has been sent elsewhere since.
pub fn speaks_up(c: &Connection, f: &Facts, ex: &Extraction) -> Result<Option<i64>> {
    if ex.is_new_dispatch {
        return Ok(None);
    }
    for u in f.units.iter().filter(|u| matches!(u.status, Some(UnitStatus::OnScene | UnitStatus::Transporting))) {
        let last: Option<(i64, bool)> = c.query_row("SELECT i.id,i.closed_at>?2 AND i.close_reason='quiet' AND i.merged_into IS NULL FROM incident_units x JOIN incidents i ON i.id=x.incident_id WHERE x.unit_id=?1 ORDER BY x.dispatched_at DESC,i.id DESC LIMIT 1", params![u.unit, f.at - SPEAKS_UP], |r| Ok((r.get(0)?, r.get::<_, Option<bool>>(1)?.unwrap_or(false)))).optional()?;
        if let Some((id, true)) = last && f.spot.compare(&memory(c, id)?.spot) != Match::Different {
            return Ok(Some(id));
        }
    }
    Ok(None)
}

/// An incident somebody called over on the radio, though it goes on: a crew that was still on it is at the scene, or, for a
/// fire, others arrive or report from the burning building on the channel it had to itself.
pub fn still_going(c: &Connection, f: &Facts, ex: &Extraction) -> Result<Option<i64>> {
    if ex.is_new_dispatch || ex.incident_status.is_some() || f.leaving {
        return Ok(None);
    }
    let closed = load(c, "WHERE i.closed_at<?1 AND i.closed_at>?2 AND i.close_reason='radio' AND i.merged_into IS NULL ORDER BY i.closed_at DESC", &[&f.at, &(f.at - CALLED_OVER)])?;
    let there: Vec<i64> = f.units.iter().filter(|u| u.status == Some(UnitStatus::OnScene)).map(|u| u.unit).collect();
    let fits = |o: &&Open| f.spot.compare(&o.memory.spot) != Match::Different;
    for unit in &there {
        let last: Option<i64> = c.query_row("SELECT incident_id FROM incident_units WHERE unit_id=?1 ORDER BY dispatched_at DESC,incident_id DESC LIMIT 1", [unit], |r| r.get(0)).optional()?;
        // One that had said it was clear before is on something else by now.
        if let Some(o) = closed.iter().filter(fits).find(|o| Some(o.incident.id) == last && o.incident.units.iter().any(|u| u.unit_id == *unit && u.cleared_at == o.incident.closed_at && is_working(u.status))) {
            return Ok(Some(o.incident.id));
        }
    }
    let busy = ex.milestones.iter().any(|m| ["Smoke showing", "Fire showing", "Water on the fire"].contains(&m.as_str()));
    if there.is_empty() && !busy || matches!(f.role, TalkgroupRole::Dispatch | TalkgroupRole::Hospital) || everybodys(c, f)? {
        return Ok(None);
    }
    let here = |m: &Memory| m.channels.iter().any(|x| (x.0, x.1) == (f.system, f.tgid) && f.at - x.2 < ITS_CHANNEL);
    if open(c)?.iter().any(|o| here(&o.memory)) {
        return Ok(None);
    }
    let mut own = closed.iter().filter(|o| here(&o.memory));
    Ok(match (own.next(), own.next()) { (Some(o), None) if o.incident.category == "fire" && fits(&o) => Some(o.incident.id), _ => None })
}

/// A quietly closed incident this unit was on lately: its "clear" still belongs there.
pub fn was_on(c: &Connection, unit: i64, at: i64) -> Result<Option<i64>> {
    Ok(c.query_row("SELECT i.id FROM incident_units u JOIN incidents i ON i.id=u.incident_id WHERE u.unit_id=?1 AND i.closed_at>?2 AND i.close_reason='quiet' ORDER BY i.closed_at DESC LIMIT 1", params![unit, at - LATE_CLEAR], |r| r.get(0)).optional()?)
}
