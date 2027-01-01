//! The simulated dispatch board: which incidents are open, who is on them, and where units are and go.
//! Rules decide; an optional [`Judge`] is asked only when two answers are about as likely.
//! Everything is kept in the database, so a restart picks up where it stopped. See docs/ARCHITECTURE.md.

mod board;
mod crew;
mod edits;
mod facts;
mod helper;
mod matching;
mod names;
mod place;
mod spoken;

pub use crew::CrewEdit;
pub use edits::IncidentEdit;
pub use spoken::channels_told;

/// "Ambulance 742" for a radio listed as "A742 OIC A2". None when the list doesn't name a unit.
pub fn unit_of_alias(alias: &str, prefixes: &[(String, String)]) -> Option<String> {
    names::from_alias(alias, prefixes).map(|(_, name)| name)
}

/// The row of a unit named in an older Scanner Map, made when there is none. None when the name isn't a unit's.
pub fn unit_row(tx: &rusqlite::Transaction, system: i64, name: &str, service: Service) -> Result<Option<i64>> {
    names::unit(name).map(|named| facts::unit_id(tx, system, &named, name, service)).transpose()
}

use anyhow::Result;
use board::{Board, News, is_working};
use facts::{Facts, Meant};
use matching::Verdict;
use rusqlite::params;
use sm_core::{Bus, Call, ConfigStore, Extraction, Incident, IncidentStatus, Priority, Service, UnitStatus, config, db::{self, Db}};
use std::sync::Arc;
use std::time::Duration;

const MINUTE: i64 = 60_000;
const JUDGE_WAIT: Duration = Duration::from_secs(20);
/// After the last unit clears, one may still be sent in its place.
const EMPTY_FOR: i64 = 3 * MINUTE;
/// One crew said it is clear and it stayed quiet this long: the others went too, without a word.
const REST_CLEAR: i64 = 10 * MINUTE;
/// Without news a unit's "transporting" stops meaning anything.
const STALE_STATUS: i64 = 180 * MINUTE;
/// Nobody drives this long inside one county: the unit arrived or was called off and it wasn't heard.
const STALE_ON_THE_WAY: i64 = 60 * MINUTE;

#[async_trait::async_trait]
pub trait Judge: Send + Sync {
    /// Which of the candidates the call belongs to, or None.
    async fn same_incident(&self, call: &str, candidates: &[String]) -> Result<Option<usize>>;
    /// Whether it can be asked for the help below. The board doesn't need any of it.
    fn is_ready(&self) -> bool {
        false
    }
    /// What happened, in a sentence or two.
    async fn note(&self, _incident: &str) -> Result<Option<String>> {
        Ok(None)
    }
    /// The call and the words in it that show an incident is over.
    async fn is_over(&self, _incident: &str) -> Result<Option<(i64, String)>> {
        Ok(None)
    }
    /// Whether two incidents are one event.
    async fn same_event(&self, _a: &str, _b: &str) -> Result<bool> {
        Ok(false)
    }
}

#[derive(Clone)]
pub struct Cad(Arc<Inner>);
struct Inner {
    db: Db,
    bus: Bus,
    cfg: ConfigStore,
    judge: Option<Arc<dyn Judge>>,
    /// One change at a time, in the order asked.
    lane: tokio::sync::Mutex<()>,
    asked: tokio::sync::Mutex<helper::Asked>,
}

/// The first look at a call: what it says, and which incident it seems to belong to.
struct Look {
    facts: Facts,
    verdict: Verdict,
    /// Descriptions for the judge, when it is unclear.
    candidates: Vec<String>,
}

impl Cad {
    pub fn new(db: Db, bus: Bus, cfg: ConfigStore, judge: Option<Arc<dyn Judge>>) -> Self {
        Self(Arc::new(Inner { db, bus, cfg, judge, lane: tokio::sync::Mutex::new(()), asked: Default::default() }))
    }

    /// Takes in one understood call. Returns the incident it belongs to, if any.
    pub async fn handle(&self, call: &Call, ex: &Extraction) -> Result<Option<i64>> {
        self.handle_at(call, ex, sm_core::now_ms()).await
    }

    /// [`handle`](Self::handle) with a given present, for replaying recorded traffic.
    pub async fn handle_at(&self, call: &Call, ex: &Extraction, now: i64) -> Result<Option<i64>> {
        self.take(call, ex, now, false).await
    }

    /// A call read long after it was made, put where it would have gone then.
    pub async fn handle_late(&self, call: &Call, ex: &Extraction) -> Result<Option<i64>> {
        self.take(call, ex, call.started_at, true).await
    }

    async fn take(&self, call: &Call, ex: &Extraction, now: i64, late: bool) -> Result<Option<i64>> {
        let cfg = self.0.cfg.get();
        // Redoing a call that is already on the board must not count its news twice.
        if !cfg.cad.enabled || call.incident_id.is_some() {
            return Ok(call.incident_id);
        }
        let _one = self.0.lane.lock().await;
        let fresh = now - call.started_at <= cfg.ingest.live_max_age_min.max(1) * MINUTE;
        let mut main = None;
        // Several calls read out in one transmission are handled one by one.
        for (n, part) in std::iter::once(ex).chain(&ex.others).enumerate() {
            let mut call = call.clone();
            if n > 0 {
                call.placement = part.placement.clone();
            }
            let id = self.one(call, part.clone(), cfg.clone(), When { fresh, late }, n == 0).await?;
            main = main.or(id);
        }
        Ok(main)
    }

    async fn one(&self, call: Call, mut ex: Extraction, cfg: Arc<config::Config>, when: When, link: bool) -> Result<Option<i64>> {
        // An AI may take "that's clear" for a unit that is done.
        if sm_ai::rules::is_understood(&call.transcript) {
            ex.units.iter_mut().filter(|u| u.status == Some(UnitStatus::Available)).for_each(|u| u.status = None);
        }
        let (c, x, conf) = (call.clone(), ex.clone(), cfg.clone());
        let look = self.0.db.write_async(move |tx| {
            let mut facts = facts::gather(tx, &c, &x, &conf)?;
            facts.service = board::service_of(facts.service, x.category.as_deref());
            let mut open = matching::open(tx)?;
            // Talk that names nothing can't be about something that hadn't happened yet. A dispatch can: the rules may have opened it from a later call.
            if when.late && !x.is_new_dispatch {
                open.retain(|o| o.incident.opened_at <= facts.at + MINUTE);
            }
            let verdict = matching::decide(tx, &open, &facts, &x)?;
            let candidates = match &verdict {
                Verdict::Unclear(ids, _) => ids.iter().filter_map(|id| open.iter().find(|o| o.incident.id == *id)).map(|o| o.describe(facts.at)).collect(),
                _ => vec![],
            };
            Ok(Look { facts, verdict, candidates })
        }).await?;
        let verdict = self.settle(&call, look.verdict, &look.candidates).await;
        let news = self.0.db.write_async(move |tx| {
            let mut b = Board::new(tx, cfg.cad.track_units, cfg.geo.min_confidence);
            let id = apply(&mut b, &look.facts, &ex, verdict, when.fresh)?;
            if let Some(id) = id.filter(|_| link) {
                tx.execute("UPDATE calls SET incident_id=?1 WHERE id=?2", params![id, look.facts.call])?;
            }
            Ok((id, b.news()?))
        }).await?;
        news.1.send(&self.0.bus);
        Ok(news.0)
    }

    async fn settle(&self, call: &Call, verdict: Verdict, candidates: &[String]) -> Verdict {
        let Verdict::Unclear(ids, otherwise) = verdict else { return verdict };
        let Some(judge) = &self.0.judge else { return *otherwise };
        let place = call.placement.as_ref().map(|p| format!(" [{}]", p.label)).unwrap_or_default();
        match tokio::time::timeout(JUDGE_WAIT, judge.same_incident(&format!("{}{place}: {}", call.tg_label, call.transcript), candidates)).await {
            Ok(Ok(Some(n))) if n < ids.len() => Verdict::One(ids[n]),
            // It looked and found no match.
            Ok(Ok(_)) => *otherwise,
            Ok(Err(e)) => {
                tracing::debug!("Nobody to ask about call {}: {e:#}", call.id);
                *otherwise
            }
            Err(_) => *otherwise,
        }
    }

    /// Closes what is over. Called every few seconds.
    pub async fn tick(&self, now: i64) -> Result<()> {
        let _one = self.0.lane.lock().await;
        let cfg = self.0.cfg.get();
        let news = self.0.db.write_async(move |tx| {
            let mut b = Board::new(tx, cfg.cad.track_units, cfg.geo.min_confidence);
            let lost: Vec<i64> = tx.prepare_cached("SELECT id FROM units WHERE incident_id IS NOT NULL AND MAX(COALESCE(status_at,0),COALESCE(last_heard_at,0))<CASE WHEN status IN ('dispatched','en_route') THEN ?1 ELSE ?2 END")?
                .query_map([now - STALE_ON_THE_WAY, now - STALE_STATUS], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for u in lost {
                b.lose(u, now)?;
            }
            for mut i in db::incidents(tx, "WHERE i.closed_at IS NULL AND i.pinned=0", &[])? {
                let nobody_named = i.units.is_empty();
                // Being sent is what the dispatcher said. Many ambulances never speak where it can be heard. A big fire is worth the wait.
                let nobody_heard = i.service == Service::Ems && i.units.iter().filter(|u| u.cleared_at.is_none()).all(|u| u.status == UnitStatus::Dispatched);
                // Units that were clear before it was opened again say nothing about now.
                let again: Option<i64> = tx.query_row("SELECT MAX(at) FROM incident_events WHERE incident_id=?1 AND kind='reopened'", [i.id], |r| r.get(0))?;
                if let Some(again) = again {
                    i.units.retain(|u| u.cleared_at.is_none_or(|c| c > again));
                }
                let limit = cfg.cad.idle_close_min[match i.priority { Priority::P1 => 0, Priority::P2 => 1, Priority::P3 => 2, Priority::P4 => 3 }].max(1) * MINUTE;
                // With no unit known to be there, nobody can say it is over, so silence counts sooner. If one speaks up after all, it opens again.
                // Whoever is left takes a patient away: the scene is over, and the crew says little until it is free again.
                let mut left = i.units.iter().filter(|u| u.cleared_at.is_none()).peekable();
                let all_leaving = left.peek().is_some() && left.all(|u| matches!(u.status, UnitStatus::Transporting | UnitStatus::AtHospital));
                let limit = if nobody_named || nobody_heard || all_leaving { limit.min(cfg.cad.idle_close_min[2].max(1) * MINUTE) } else { limit };
                let done = !i.units.is_empty() && i.units.iter().all(|u| u.cleared_at.is_some_and(|c| now - c > EMPTY_FOR)) && now - i.updated_at > EMPTY_FOR;
                if done && i.units.iter().any(|u| u.status == UnitStatus::Unknown) {
                    b.close(i.id, "quiet", "Its units weren't heard from any more", now, None)?;
                } else if done {
                    b.close(i.id, "radio", "All units clear", now, None)?;
                } else if let Some(first) = rest_is_clear(&i, now) {
                    b.close(i.id, "quiet", &format!("{first} cleared and nothing more was heard, so the others are taken to be clear too"), now, None)?;
                } else if nobody_named && now - i.updated_at > REST_CLEAR && matching::memory(tx, i.id)?.cleared_at.is_some_and(|at| again.is_none_or(|a| at > a)) {
                    b.close(i.id, "quiet", "An officer cleared and nothing more was heard", now, None)?;
                } else if now - i.updated_at > limit {
                    b.close(i.id, "quiet", &format!("Nothing heard for {} minutes", (now - i.updated_at) / MINUTE), now, None)?;
                }
            }
            let stale: Vec<i64> = tx.prepare_cached("SELECT id FROM units WHERE incident_id IS NULL AND status IN ('dispatched','en_route','on_scene','transporting','at_hospital') AND COALESCE(status_at,0)<CASE WHEN status IN ('dispatched','en_route') THEN ?1 ELSE ?2 END")?
                .query_map([now - STALE_ON_THE_WAY, now - STALE_STATUS], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for u in stale {
                tx.execute("UPDATE units SET status='unknown',dest_lat=NULL,dest_lon=NULL,dest_label=NULL WHERE id=?1", [u])?;
                b.unit_changed(u);
            }
            b.news()
        }).await?;
        news.send(&self.0.bus);
        Ok(())
    }
}

/// The unit that said it was clear, when the silence since means the rest are too. One engine leaving a big fire
/// says little, but there the others go on talking. An ambulance may still have the patient.
fn rest_is_clear(i: &Incident, now: i64) -> Option<&str> {
    let said_so = i.units.iter().filter(|u| u.cleared_at.is_some() && matches!(u.status, UnitStatus::Available | UnitStatus::OutOfService)).max_by_key(|u| u.cleared_at)?;
    let with_patient = i.units.iter().any(|u| u.cleared_at.is_none() && u.service == Service::Ems);
    // Crews at a fire go inside and say nothing for a while.
    let at_work = i.category == "fire" && i.units.iter().filter(|u| u.cleared_at.is_none() && u.status == UnitStatus::OnScene).count() > 1;
    // "Show Squad 19 taking that for Engine 5": whoever joined since is there in its place.
    let joined = |u: &sm_core::IncidentUnit| [u.dispatched_at, u.en_route_at, u.on_scene_at].into_iter().flatten().min();
    let relieved = i.units.iter().any(|u| u.cleared_at.is_none() && joined(u).is_some_and(|at| Some(at) >= said_so.cleared_at));
    (!with_patient && !at_work && !relieved && now - i.updated_at > REST_CLEAR).then_some(said_so.name.as_str())
}

/// Carries out what was decided.
#[derive(Clone, Copy)]
struct When {
    /// Recent enough to open an incident.
    fresh: bool,
    /// Read after calls that were made later.
    late: bool,
}

fn apply(b: &mut Board, f: &Facts, ex: &Extraction, verdict: Verdict, fresh: bool) -> Result<Option<i64>> {
    let id = match verdict {
        Verdict::One(id) => {
            b.join(id, f, ex)?;
            Some(id)
        }
        Verdict::Again(id) if fresh => {
            b.reopen(id, f.at, "Read out again", Some(f.call))?;
            b.join(id, f, ex)?;
            Some(id)
        }
        Verdict::None if fresh && let Some(id) = matching::speaks_up(b.tx, f, ex)? => {
            b.reopen(id, f.at, "Heard from its crew", Some(f.call))?;
            b.join(id, f, ex)?;
            Some(id)
        }
        Verdict::None if fresh && let Some(id) = matching::still_going(b.tx, f, ex)? => {
            b.resume(id, f.at, "Still being worked", Some(f.call))?;
            b.join(id, f, ex)?;
            Some(id)
        }
        // An old recording may add to what is open, but doesn't put yesterday's fire on the map.
        Verdict::New if fresh => Some(b.open(f, ex)?),
        _ => {
            // "Clear" from a unit whose incident went quiet still belongs there.
            let last = f.units.iter().filter(|u| u.status.is_some_and(|s| !is_working(s))).find_map(|u| matching::was_on(b.tx, u.unit, f.at).transpose()).transpose()?;
            if let Some(id) = last {
                b.changed(id);
            }
            last
        }
    };
    let open = id.filter(|_| b.tx.query_row("SELECT closed_at IS NULL FROM incidents WHERE id=?1", params![id], |r| r.get(0)).unwrap_or(false));
    let sent = ex.is_new_dispatch && open.is_some();
    // "726 proceeding to ..., 742 to ..., 732 to ...": a dispatcher going through several incidents says nothing new about who is on this one.
    let roll_call = f.by_dispatcher && !ex.is_new_dispatch && f.units.len() > 2;
    for m in &f.units {
        let known = match open { Some(id) if sent => b.listed(id, m.unit, f)?, _ => m.unit };
        b.report(&Meant { unit: known, ..m.clone() }, open.filter(|_| !roll_call), sent, f)?;
    }
    if let Some(id) = open.filter(|_| f.rest_done && !sent) {
        b.rest_is_done(id, f)?;
    }
    b.positions(f)?;
    let Some(id) = open else { return Ok(id) };
    b.reported(id, f, ex)?;
    let locked = b.locked(id)?.iter().any(|l| l == "status");
    let i = b.incident(id)?;
    match ex.incident_status.filter(|s| is_meant(*s, &i, f)) {
        Some(IncidentStatus::UnderControl) if !locked && i.status < IncidentStatus::UnderControl => b.set_status(id, IncidentStatus::UnderControl, f.at, Some(f.call))?,
        Some(IncidentStatus::Closed) if !locked && !i.pinned => b.close(id, "radio", "Closed over the radio", f.at, Some(f.call))?,
        _ => {}
    }
    Ok(Some(id))
}

/// Whether the words bear out how an incident is said to stand. An AI is quick to call a fire over, and one taken off
/// the board while it burns is worse than one left on it a while: there, somebody has to have said so.
fn is_meant(s: IncidentStatus, i: &Incident, f: &Facts) -> bool {
    if f.outcome.is_some_and(|o| o >= s) {
        return true;
    }
    // "We'll be out investigating, you can cancel the squad" lets one go, not everybody.
    if s == IncidentStatus::Closed && (f.staying || !f.leaving && f.units.iter().any(|m| m.status == Some(UnitStatus::OnScene))) {
        return false;
    }
    // "That is clear" often only means "understood", and "I'm clear" is one unit's. When all of them are, it closes by itself.
    if s == IncidentStatus::Closed && f.only_clear {
        return false;
    }
    // One engine back in service is not the end of what others are still at.
    let last = || i.units.iter().filter(|u| u.cleared_at.is_none()).count() <= 1;
    !f.head_count && (i.category != "fire" || s == IncidentStatus::Closed && f.leaving && last())
}

/// Used by the edits: whether a unit still counts as working.
pub(crate) fn working(s: UnitStatus) -> bool {
    is_working(s)
}

pub(crate) async fn change<T: Send + 'static>(cad: &Cad, f: impl FnOnce(&mut Board) -> Result<T> + Send + 'static) -> Result<T> {
    let _one = cad.0.lane.lock().await;
    let cfg = cad.0.cfg.get();
    let (out, news): (T, News) = cad.0.db.write_async(move |tx| {
        let mut b = Board::new(tx, cfg.cad.track_units, cfg.geo.min_confidence);
        let out = f(&mut b)?;
        Ok((out, b.news()?))
    }).await?;
    news.send(&cad.0.bus);
    Ok(out)
}
