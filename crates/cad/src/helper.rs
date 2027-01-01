//! Where an AI helps with the board: a plain note on each incident, closing the ones that are over, and finding
//! the ones listed twice. Everything works without it, and what a person set by hand is left alone.

use crate::board::Board;
use crate::matching::{self, Open};
use crate::place::metres;
use crate::{Cad, MINUTE, change, edits};
use anyhow::Result;
use rusqlite::{Connection, params};
use sm_core::{Incident, UnitStatus, db};
use std::collections::HashMap;

/// Let the crews finish talking before writing it up, but don't wait forever on a busy one.
const SETTLED: i64 = 20_000;
const NOTE_EVERY: i64 = 90_000;
const NOTE_LATEST: i64 = 3 * MINUTE;
/// Asked once it was quiet for half as long as it takes to close by itself, and never sooner than this.
/// On a real board nobody was heard on such an incident again; five minutes after the last word many were.
const QUIET: i64 = 10 * MINUTE;
/// Two listings of one event are opened about the same time and close together.
const OPENED_WITHIN: i64 = 30 * MINUTE;
const NEAR_M: f64 = 600.0;
/// Two addresses the map is sure of are two events when they are this far apart.
const APART_M: f64 = 1500.0;
const EXACT_M: f64 = 100.0;
/// Read out again this soon, a place the map could only guess at says nothing about how far apart they are.
const GUESSED_WITHIN: i64 = 10 * MINUTE;
/// A pair is looked at again when more was said, this often at most.
const PAIR_LOOKS: u8 = 3;
/// Questions of each kind in one round, so calls coming in never wait long.
const NOTES_AT_ONCE: usize = 3;
const OTHERS_AT_ONCE: usize = 2;
/// Calls told in one story: how it began, and the latest.
const FIRST: usize = 3;
const LAST: usize = 12;
const LONGEST: usize = 400;

/// What was asked already, so nothing is asked twice. Forgotten at a restart, which only costs a few questions.
#[derive(Default)]
pub(crate) struct Asked {
    /// Incident: calls it had, and when.
    notes: HashMap<i64, (i64, i64)>,
    /// Incident: when it was last heard.
    over: HashMap<i64, i64>,
    /// Two incidents: calls they had together, and how often.
    pairs: HashMap<(i64, i64), (i64, u8)>,
}

/// An open incident and everything said about it.
struct Told {
    open: Open,
    locked: Vec<String>,
    story: String,
    /// The calls that opened it. Several when others were merged into it.
    opened_by: Vec<i64>,
}
impl Told {
    fn is_by_hand(&self, field: &str) -> bool {
        self.locked.iter().any(|l| l == field)
    }
}

fn story(c: &Connection, o: &Open, now: i64) -> Result<String> {
    let i = &o.incident;
    let calls = db::calls(c, "WHERE c.incident_id=?1 AND length(c.transcript)>0 ORDER BY c.started_at, c.id", &[&i.id])?;
    let ago = |at: i64| (now - at).max(0) / MINUTE;
    let units: Vec<String> = i.units.iter().map(|u| format!("{} ({})", u.name, if u.cleared_at.is_some() { "clear" } else { crate::board::words(u.status) })).collect();
    let mut out = format!("Title: {} at {}. Opened {} min ago, last heard {} min ago. Units: {}.", i.incident_type, i.address.as_deref().unwrap_or("an unknown place"), ago(i.opened_at), ago(i.updated_at), if units.is_empty() { "none known".into() } else { units.join(", ") });
    let skipped = calls.len().saturating_sub(FIRST + LAST);
    for (n, call) in calls.iter().enumerate() {
        if skipped > 0 && n == FIRST {
            out.push_str(&format!("\n({skipped} calls left out)"));
        }
        if skipped > 0 && (FIRST..FIRST + skipped).contains(&n) {
            continue;
        }
        let said: String = call.transcript.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONGEST).collect();
        out.push_str(&format!("\n[#{}] {} min ago, {}: {said}", call.id, ago(call.started_at), call.tg_label));
    }
    Ok(out)
}

/// One call named both, each with a place of its own, or the map knows two addresses in different parts of town. Crews have much to say
/// about the next call while they are at the first, and read side by side the two look like one.
fn are_apart(a: &Told, b: &Told) -> bool {
    let (x, y) = (&a.open.memory.spot, &b.open.memory.spot);
    if x.misheard(y) || x.slip_of(y) || x.same_door(y) || x.same_name(y) {
        return false;
    }
    let is_exact = |s: &crate::place::Spot| s.number.is_some() && s.radius_m <= EXACT_M;
    let far = x.number != y.number && is_exact(x) && is_exact(y) && x.point.zip(y.point).is_some_and(|(p, q)| metres(p, q) > APART_M);
    far || a.opened_by.iter().any(|c| b.opened_by.contains(c))
}

/// Worth asking whether these two are one. Nothing here decides it.
fn could_be_one(a: &Open, b: &Open) -> bool {
    let (x, y) = (&a.incident, &b.incident);
    if (x.opened_at - y.opened_at).abs() > OPENED_WITHIN || a.memory.not_same.contains(&y.id) || b.memory.not_same.contains(&x.id) || !matching::akin((&x.incident_type, &x.category), (&y.incident_type, &y.category)) {
        return false;
    }
    let is_shared = |i: &Incident, name: &str| i.units.iter().any(|u| u.name == name);
    if x.units.iter().any(|u| is_shared(y, &u.name)) || a.memory.spot.misheard(&b.memory.spot) {
        return true;
    }
    // One of them has no place yet: they are candidates when the same channel spoke of both.
    let same_channel = || (x.category == y.category || a.memory.spot.same_name(&b.memory.spot)) && a.memory.channels.iter().any(|c| b.memory.channels.iter().any(|d| (c.0, c.1) == (d.0, d.1)));
    let (Some(p), Some(q)) = (&x.placement, &y.placement) else { return same_channel() };
    // Crews of their own on both make them two, and there are many of those on a busy channel.
    let is_guess = a.memory.spot.point.is_none() || b.memory.spot.point.is_none();
    let both_have_crews = !x.units.is_empty() && !y.units.is_empty();
    metres((p.lat, p.lon), (q.lat, q.lon)) < NEAR_M || is_guess && !both_have_crews && (x.opened_at - y.opened_at).abs() < GUESSED_WITHIN && same_channel()
}

impl Cad {
    /// One round of help. Meant to be called every few seconds; does nothing without an AI.
    pub async fn help(&self, now: i64) -> Result<()> {
        let cfg = self.0.cfg.get();
        let (on, Some(judge)) = (&cfg.cad, &self.0.judge) else { return Ok(()) };
        if !on.enabled || !judge.is_ready() || !(on.ai_notes || on.ai_close || on.ai_duplicates != "off") {
            return Ok(());
        }
        let all: Vec<Told> = self.0.db.read_async(move |c| {
            matching::open(c)?.into_iter().map(|open| {
                let locked: String = c.query_row("SELECT locked FROM incidents WHERE id=?1", [open.incident.id], |r| r.get(0))?;
                let opened_by = c.prepare_cached("SELECT call_id FROM incident_events WHERE incident_id=?1 AND kind='opened' AND call_id IS NOT NULL")?.query_map([open.incident.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                Ok(Told { opened_by, story: story(c, &open, now)?, locked: serde_json::from_str(&locked).unwrap_or_default(), open })
            }).collect()
        }).await?;
        let mut asked = self.0.asked.lock().await;
        let is_open = |id: &i64| all.iter().any(|t| t.open.incident.id == *id);
        asked.notes.retain(|id, _| is_open(id));
        asked.over.retain(|id, _| is_open(id));
        asked.pairs.retain(|(a, b), _| is_open(a) && is_open(b));

        // An AI that doesn't answer is reported elsewhere. The next round tries again.
        let done = async {
            if on.ai_close {
                self.close_finished(judge.as_ref(), &all, &mut asked, now, on.idle_close_min).await?;
            }
            if on.ai_notes {
                self.write_notes(judge.as_ref(), &all, &mut asked, now).await?;
            }
            if on.ai_duplicates != "off" {
                self.find_twice(judge.as_ref(), &all, &mut asked, now, on.ai_duplicates == "merge").await?;
            }
            anyhow::Ok(())
        }.await;
        if let Err(e) = done {
            tracing::debug!("The AI couldn't help with the board: {e:#}");
        }
        Ok(())
    }

    async fn close_finished(&self, judge: &dyn crate::Judge, all: &[Told], asked: &mut Asked, now: i64, limits: [i64; 4]) -> Result<()> {
        let due = |t: &&Told| {
            let i = &t.open.incident;
            let wait = (limits[i.priority as usize] * MINUTE / 2).max(QUIET);
            let with_patient = i.units.iter().any(|u| u.cleared_at.is_none() && matches!(u.status, UnitStatus::Transporting | UnitStatus::AtHospital));
            i.call_count > 1 && !i.pinned && !with_patient && !t.is_by_hand("status") && now - i.updated_at >= wait && asked.over.get(&i.id) != Some(&i.updated_at)
        };
        let due: Vec<&Told> = all.iter().filter(due).take(OTHERS_AT_ONCE).collect();
        for t in due {
            let (id, heard) = (t.open.incident.id, t.open.incident.updated_at);
            let over = judge.is_over(&t.story).await?;
            asked.over.insert(id, heard);
            let Some((call, words)) = over else { continue };
            change(self, move |b| {
                // Something may have been said, or done by hand, while the AI was reading.
                let i = b.incident(id)?;
                if i.closed_at.is_none() && !i.pinned && i.updated_at == heard {
                    // "quiet", since it is a guess: late words from its crews still find it, and it can open again.
                    b.close(id, "quiet", &format!("AI: it sounded finished (“{words}”)"), now, Some(call))?;
                }
                Ok(())
            }).await?;
        }
        Ok(())
    }

    async fn write_notes(&self, judge: &dyn crate::Judge, all: &[Told], asked: &mut Asked, now: i64) -> Result<()> {
        let due = |t: &&Told| {
            let i = &t.open.incident;
            let (calls, at) = asked.notes.get(&i.id).copied().unwrap_or_default();
            let settled = now - i.updated_at >= SETTLED || at > 0 && now - at >= NOTE_LATEST;
            i.call_count > 1 && i.call_count != calls && now - at >= NOTE_EVERY && settled && !t.is_by_hand("summary")
        };
        let due: Vec<&Told> = all.iter().filter(due).take(NOTES_AT_ONCE).collect();
        for t in due {
            let (id, calls) = (t.open.incident.id, t.open.incident.call_count);
            let note = judge.note(&t.story).await?;
            asked.notes.insert(id, (calls, now));
            let Some(note) = note else { continue };
            change(self, move |b| {
                let is_by_hand = b.locked(id)?.iter().any(|l| l == "summary");
                if is_by_hand || b.incident(id)?.summary.as_ref() == Some(&note) {
                    return Ok(());
                }
                let mut m = matching::memory(b.tx, id)?;
                m.note = Some(note.clone());
                b.remember(id, &m)?;
                b.tx.execute("UPDATE incidents SET summary=?1 WHERE id=?2", params![note, id])?;
                b.changed(id);
                Ok(())
            }).await?;
        }
        Ok(())
    }

    async fn find_twice(&self, judge: &dyn crate::Judge, all: &[Told], asked: &mut Asked, now: i64, may_merge: bool) -> Result<()> {
        let mut due = vec![];
        for (n, x) in all.iter().enumerate() {
            for y in &all[n + 1..] {
                // The one opened first stays.
                let (a, b) = if x.open.incident.id < y.open.incident.id { (x, y) } else { (y, x) };
                let (i, j) = (&a.open.incident, &b.open.incident);
                let (calls, looks) = asked.pairs.get(&(i.id, j.id)).copied().unwrap_or_default();
                let is_known = a.open.memory.same == Some(j.id) || b.open.memory.same == Some(i.id);
                if !is_known && looks < PAIR_LOOKS && i.call_count + j.call_count != calls && could_be_one(&a.open, &b.open) && !are_apart(a, b) {
                    due.push((a, b, looks));
                }
            }
        }
        for (a, b, looks) in due.into_iter().take(OTHERS_AT_ONCE) {
            let (into, from) = (a.open.incident.id, b.open.incident.id);
            let same = judge.same_event(&a.story, &b.story).await?;
            asked.pairs.insert((into, from), (a.open.incident.call_count + b.open.incident.call_count, looks + 1));
            if !same {
                continue;
            }
            let untouched = [a, b].iter().all(|t| t.locked.is_empty() && !t.open.incident.pinned);
            change(self, move |b| {
                if b.incident(into)?.closed_at.is_some() || b.incident(from)?.closed_at.is_some() {
                    return Ok(());
                }
                if may_merge && untouched && b.locked(into)?.is_empty() && b.locked(from)?.is_empty() {
                    return edits::merge(b, from, into, "AI", now).map(drop);
                }
                suggest(b, into, from)
            }).await?;
        }
        Ok(())
    }
}

/// Both show that they may be one, until a person decides.
fn suggest(b: &mut Board, one: i64, other: i64) -> Result<()> {
    for (id, same) in [(one, other), (other, one)] {
        let mut m = matching::memory(b.tx, id)?;
        m.same = Some(same);
        b.remember(id, &m)?;
        b.changed(id);
    }
    Ok(())
}

/// A person says these are two events. It isn't asked again.
pub(crate) fn are_two(b: &mut Board, one: i64, other: i64) -> Result<()> {
    for (id, not) in [(one, other), (other, one)] {
        let mut m = matching::memory(b.tx, id)?;
        m.same = m.same.filter(|s| *s != not);
        if !m.not_same.contains(&not) {
            m.not_same.push(not);
        }
        b.remember(id, &m)?;
        b.changed(id);
    }
    Ok(())
}
