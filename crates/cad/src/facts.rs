//! What one call tells the board: who spoke, which units were meant, where, and whether it was the dispatcher.

use crate::names::{self, Named, Sort};
use crate::place::Spot;
use anyhow::Result;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use sm_ai::rules;
use sm_core::{Call, Extraction, IncidentStatus, Placement, Service, TalkgroupRole, UnitStatus, config};
use std::sync::LazyLock;

const HOUR: i64 = 3_600_000;
/// A learned radio-to-unit link is trusted this long after it was last confirmed: about a shift.
const LINK_LASTS: i64 = 12 * HOUR;
const LINK_MIN: f64 = 0.5;
/// How sure one is of a radio the list names, of one that named itself alone on the air, and of one that did in a conversation.
const LISTED: f64 = 0.95;
const SURE_AT_ONCE: f64 = 0.55;
const NOT_YET_SURE: f64 = 0.45;
const DOUBT_FADES: f64 = 0.03;
/// The busiest radio on a dispatch channel is the console when it is this far ahead of the next.
const CONSOLE_CALLS: i64 = 15;
const CONSOLE_LEAD: f64 = 2.5;

/// A nameless radio heard together with this many others is the dispatcher answering them.
const CONSOLE_PARTNERS: i64 = 6;
/// Fewer will do where the others have names: field radios are in the radio list, consoles often aren't.
const NAMED_PARTNERS: i64 = 3;

/// "Copy, Medic 25 on scene" is somebody repeating what a unit said.
static ECHO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\W*(?:copy|received|okay|ok|10-?4|roger|clear|thank|all right|alright)\b|\b(?:copy|received|10-?4|you'?re|you are|your|thank you)\W*$|\b(?:are you|can you|do you|you're|respond to|respond for)\b").expect("regex"));
/// A unit giving its own position.
static OWN_PLACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:i'?m|i am|we'?re|we are|i'?ll be|we'?ll be|show (?:me|us)|put (?:me|us)|my location|our location|i'?ve got|out with|i'?m out)\b").expect("regex"));
/// An ambulance only calls a hospital about somebody it brings there.
static BRINGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\brequest(?:ing)? (?:a |an )?(?:\w+ )?(?:notification|consult)|\blooking to consult|\bphysician for (?:a )?consult|\bnotification only|\b(?:to|into) your facility|\be?mrc,? (?:to )?e?mrc\b").expect("regex"));
/// "Okay, 742, 719, you've been placed in service": the dispatcher lets go of units by their numbers alone.
static LET_GO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)([^.?!]*?\b\d{2,4}\b[^.?!]*?)\byou(?:'ve| have|'re| are| can| may)?(?: all)?(?: been| be| now)? ?(?:placed |put |go |return |back )?(?:in|to) service\b").expect("regex"));
/// "719, are you in service?" and "advise when you are in service" let nobody go.
static ASKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:are you|if|when|once|advise|let (?:me|us) know|can you)\b").expect("regex"));
/// "All other units can return in service", "everybody else can pack up": those not named are done.
static REST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?:all|any)(?: of)?(?: the)? (?:other|remaining) (?:units?|companies|crews?|apparatus)|every(?:one|body) else|the (?:rest|remainder) of (?:the |your )?(?:units|companies|crews|box|assignment))(?:'s| is| are)? ?(?:can|may)? ?(?:now |all |be |go |get )*(?:return(?:ed|ing)?|clear(?:ed)?|cancel(?:led|ed)?|pack(?:ing)? up|go(?:ing)? home|(?:back )?in(?:to)? service|back in service|available)\b").expect("regex"));
/// "Send me the burglary on Oak Road", "Central still holding a fraud on Elm Street": a call the dispatcher has already.
static ASKS_FOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:send|give|re-?route|route|start|add|attach|assign) me (?:(?:to|on|for|with) )*(?:the|that|this|your|one of (?:the|those|your))\b|\bstill (?:holding|looking at|waiting (?:on|for))\b").expect("regex"));
static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{2,4}\b").expect("regex"));
static GOING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:en ?route|responding|headed|heading|on (?:my|our) way|going to|coming from)\b").expect("regex"));

#[derive(Debug, Clone)]
pub struct Meant {
    pub unit: i64,
    pub status: Option<UnitStatus>,
}

#[derive(Debug, Clone)]
pub struct Facts {
    pub call: i64,
    pub system: i64,
    pub tgid: i64,
    pub at: i64,
    pub role: TalkgroupRole,
    pub service: Service,
    pub units: Vec<Meant>,
    /// Radios that spoke, consoles left out.
    pub radios: Vec<i64>,
    pub by_dispatcher: bool,
    pub spot: Spot,
    /// The call's own point, only when sure enough to pin.
    pub pinned: Option<Placement>,
    pub placement: Option<Placement>,
    /// The one unit talking about itself, when that is certain.
    pub speaker: Option<i64>,
    /// Whoever isn't named in this call is done.
    pub rest_done: bool,
    /// How it stands by the very words that were said, whatever an AI made of them.
    pub outcome: Option<IncidentStatus>,
    pub head_count: bool,
    pub leaving: bool,
    pub staying: bool,
    /// "Clear" is the only word for it being over.
    pub only_clear: bool,
    /// The speaker wants a call that is known already.
    pub asks_for: bool,
    /// The speaker told us where it is.
    pub own_place: bool,
    pub gps: Vec<(i64, f64, f64)>,
    /// The channel units were sent to, (system, talkgroup), and its name.
    pub given: Option<((i64, i64), String)>,
}

pub fn gather(tx: &Transaction, call: &Call, ex: &Extraction, cfg: &config::Config) -> Result<Facts> {
    let role = sm_core::db::talkgroup(tx, call.system_id, call.tgid)?.map(|t| t.role).unwrap_or_default();
    let prefixes = &cfg.cad.agency_prefixes;
    let mut consoles = 0;
    let mut radios = vec![];
    for s in call.sources.iter().filter(|s| s.radio_id > 0) {
        if radios.contains(&s.radio_id) {
            continue;
        }
        if is_console(tx, call, s.radio_id, s.alias.as_deref(), role, ex.is_new_dispatch, prefixes)? {
            consoles += 1;
        } else if role != TalkgroupRole::Hospital || s.alias.as_deref().is_none_or(|a| names::from_alias(a, prefixes).is_some()) {
            // The hospital's own radio talks to every ambulance, so it says nothing about which incident this is.
            radios.push(s.radio_id);
        }
    }
    let by_dispatcher = consoles > 0 || ex.is_new_dispatch && role == TalkgroupRole::Dispatch;

    for s in &call.sources {
        learn_alias(tx, call, s.radio_id, s.alias.as_deref(), prefixes)?;
    }
    let mut units: Vec<Meant> = vec![];
    for u in ex.units.iter().filter(|u| !u.name.is_empty()) {
        let Some(named) = names::unit(&u.name) else { continue };
        let id = match talking_as(tx, call, &radios, &named)? { None => believed(tx, call, ex, &named, &u.name)?, own => own };
        let Some(id) = id else { continue };
        match units.iter_mut().find(|m| m.unit == id) {
            Some(m) => m.status = u.status.or(m.status),
            None => units.push(Meant { unit: id, status: u.status }),
        }
        tx.execute("UPDATE units SET last_heard_at=MAX(COALESCE(last_heard_at,0),?1) WHERE id=?2", params![call.started_at, id])?;
    }
    // One radio, one unit named, saying something about itself: that radio is that unit's.
    let echo = ECHO.is_match(&call.transcript);
    if let ([radio], 0, [one], false, false) = (radios[..].as_ref(), consoles, units[..].as_ref(), ex.is_new_dispatch, echo) && one.status.is_some_and(|s| s != UnitStatus::Dispatched) {
        learn(tx, call.system_id, *radio, one.unit, call.started_at, SURE_AT_ONCE)?;
    } else if consoles > 0 {
        for (radio, unit) in introduced(tx, call, ex, &radios)? {
            learn(tx, call.system_id, radio, unit, call.started_at, NOT_YET_SURE)?;
        }
    }
    let mut speaker = None;
    // One crew and the dispatcher answering it are still one crew.
    if let [radio] = radios[..] && (consoles == 0 || !ex.is_new_dispatch) {
        speaker = linked(tx, call.system_id, radio, call.started_at)?;
    }
    let unnamed = ex.units.iter().find(|u| u.name.is_empty()).and_then(|u| u.status);
    if let Some(id) = &speaker {
        tx.execute("UPDATE units SET last_heard_at=MAX(COALESCE(last_heard_at,0),?1) WHERE id=?2", params![call.started_at, id])?;
        if !units.iter().any(|m| m.unit == *id) {
            // "Show me clear": the radio tells who. When another unit is named, the speaker is only listening in.
            units.push(Meant { unit: *id, status: unnamed.filter(|_| units.is_empty()) });
        }
    }
    if by_dispatcher || consoles > 0 {
        for id in let_go(tx, call)? {
            match units.iter_mut().find(|m| m.unit == id) {
                Some(m) => m.status = Some(UnitStatus::Available),
                None => units.push(Meant { unit: id, status: Some(UnitStatus::Available) }),
            }
        }
    }
    if let [one] = &mut units[..] && one.status.is_none() && !ex.is_new_dispatch && (role == TalkgroupRole::Hospital || BRINGS.is_match(&call.transcript)) && carries(tx, one.unit)? {
        one.status = Some(UnitStatus::Transporting);
    }
    let speaker = speaker.or_else(|| (units.len() == 1 && consoles == 0 && !ex.is_new_dispatch && !echo).then(|| units[0].unit));

    let pinned = call.placement.clone().filter(|p| p.confidence >= cfg.geo.min_confidence);
    let moving = units.iter().any(|u| matches!(u.status, Some(UnitStatus::Transporting | UnitStatus::EnRoute | UnitStatus::AtHospital))) || GOING.is_match(&call.transcript);
    let mut gps = vec![];
    for s in &call.sources {
        if let (Some(lat), Some(lon)) = (s.lat, s.lon) && (lat != 0.0 || lon != 0.0) && let Some(u) = linked(tx, call.system_id, s.radio_id, call.started_at)? {
            gps.push((u, lat, lon));
        }
    }
    // The same crew has a row in each system it is heard on. On a call both work, it is one crew.
    for m in &mut units {
        m.unit = lent(tx, call.system_id, m.unit)?;
    }
    // Of several addresses heard, the one the map settled on.
    let on_map = pinned.as_ref().map(|p| p.label.chars().take_while(char::is_ascii_digit).collect::<String>()).filter(|n| !n.is_empty());
    let said = ex.locations.iter().find(|l| on_map.is_some() && l.house_number == on_map).or(ex.locations.first());
    let speaker = speaker.map(|u| lent(tx, call.system_id, u)).transpose()?;
    for g in &mut gps {
        g.0 = lent(tx, call.system_id, g.0)?;
    }
    let rest_done = REST.find_iter(&call.transcript).any(|m| {
        let (before, after) = (&call.transcript[..m.start()], &call.transcript[m.end()..]);
        let from = before.rfind(['.', '?', '!']).map_or(0, |i| i + 1);
        let is_question = after.find(['.', '?', '!']).is_some_and(|i| after.as_bytes()[i] == b'?');
        !is_question && !ASKS.is_match(&before[from..])
    });
    Ok(Facts {
        rest_done, outcome: rules::outcome(&call.transcript), head_count: rules::is_head_count(&call.transcript), leaving: rules::is_leaving(&call.transcript), staying: rules::is_staying(&call.transcript), only_clear: rules::only_says_clear(&call.transcript),
        call: call.id, system: call.system_id, tgid: call.tgid, at: call.started_at, role, service: ex.service.unwrap_or(call.service), units, radios, by_dispatcher,
        spot: Spot::new(said, pinned.as_ref()).suggest(call.placement.as_ref().filter(|_| pinned.is_none())), asks_for: ASKS_FOR.is_match(&call.transcript), own_place: speaker.is_some() && !moving && !ex.is_new_dispatch && OWN_PLACE.is_match(&call.transcript), pinned, placement: call.placement.clone(), speaker, gps, given: ex.channel.as_deref().map(|c| channel(tx, call, c)).transpose()?.flatten(),
    })
}

/// Units on a call that the dispatcher puts back in service by number, where only one of them has it.
fn let_go(tx: &Transaction, call: &Call) -> Result<Vec<i64>> {
    let mut out = vec![];
    for said in LET_GO.captures_iter(&call.transcript) {
        let whole = said.get(0).map_or(0..0, |m| m.range());
        let is_question = call.transcript[whole.end..].find(['.', '?', '!']).is_some_and(|i| call.transcript.as_bytes()[whole.end + i] == b'?');
        if is_question || ASKS.is_match(&call.transcript[whole]) {
            continue;
        }
        for number in BARE.find_iter(&said[1]) {
            let mut busy = vec![];
            for key in names::usual_keys(number.as_str()) {
                busy.extend(tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key=?2 AND incident_id IS NOT NULL", params![call.system_id, key], |r| r.get::<_, i64>(0)).optional()?);
            }
            if let [one] = busy[..] && !out.contains(&one) {
                out.push(one);
            }
        }
    }
    Ok(out)
}

/// Engines and trucks don't take anybody to hospital; one of their crew riding along keeps the engine's radio.
fn carries(tx: &Transaction, unit: i64) -> Result<bool> {
    Ok(tx.query_row("SELECT service='ems' FROM units WHERE id=?1", [unit], |r| r.get(0))?)
}

/// The unit as the neighbours know it, while it is out on one of their incidents that this system works too.
fn lent(tx: &Transaction, system: i64, unit: i64) -> Result<i64> {
    let there: Vec<i64> = tx.prepare_cached("SELECT o.id FROM units me JOIN units o ON o.key=me.key AND o.system_id<>me.system_id JOIN incidents i ON i.id=o.incident_id
        WHERE me.id=?1 AND me.system_id=?2 AND me.incident_id IS NULL AND i.closed_at IS NULL AND EXISTS(SELECT 1 FROM json_each(i.state,'$.channels') c WHERE json_extract(c.value,'$[0]')=?2)")?
        .query_map([unit, system], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(match there[..] { [one] => one, _ => unit })
}

/// A channel nothing was heard on for this long isn't one crews are sent to, if another has the same name.
const IN_USE: i64 = 24 * HOUR;

/// The one talkgroup with this in its name: "7A1" in "7A1 Ops 1", "TAC 2" in "Fire Tac-2".
/// Crews helping the next county are told to use one of theirs; only a name like "8A1" is telling enough for that.
fn channel(tx: &Transaction, call: &Call, name: &str) -> Result<Option<((i64, i64), String)>> {
    let words = |s: &str| format!(" {} ", s.to_uppercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let want = words(name);
    let all: Vec<((i64, i64), String, String)> = tx.prepare_cached("SELECT system_id,tgid,label,name FROM talkgroups")?
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
    let (own, theirs): (Vec<_>, Vec<_>) = all.into_iter().filter(|(_, label, long)| words(label).contains(&want) || words(long).contains(&want)).partition(|t| t.0.0 == call.system_id);
    let telling = name.len() >= 3 && name.starts_with(|c: char| c.is_ascii_digit()) && name.contains(|c: char| c.is_ascii_alphabetic()) && name.chars().all(char::is_alphanumeric);
    let mut fits = if own.is_empty() && telling { theirs } else { own };
    // Lists keep names of channels long out of use: of several called "8A1 Ops 1", the one that is heard is meant.
    if fits.len() > 1 {
        let mut heard = tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM calls WHERE system_id=?1 AND tgid=?2 AND started_at>?3)")?;
        let is_heard = fits.iter().map(|t| Ok(heard.query_row(params![t.0.0, t.0.1, call.started_at - IN_USE], |r| r.get(0))?)).collect::<Result<Vec<bool>>>()?;
        fits = fits.into_iter().zip(is_heard).filter(|t| t.1).map(|t| t.0).collect();
    }
    Ok(match (fits.pop(), fits.pop()) {
        (Some((id, label, long)), None) => Some((id, if long.is_empty() { label } else { long })),
        _ => None,
    })
}

fn is_console(tx: &Transaction, call: &Call, radio: i64, alias: Option<&str>, role: TalkgroupRole, sends: bool, prefixes: &[(String, String)]) -> Result<bool> {
    // A radio named after a unit is that unit's, however much it talks.
    if alias.is_some_and(|a| names::from_alias(a, prefixes).is_some()) {
        tx.execute("UPDATE radios SET is_console=0 WHERE system_id=?1 AND radio_id=?2 AND is_console=1", params![call.system_id, radio])?;
        return Ok(false);
    }
    let known: Option<bool> = tx.query_row("SELECT is_console FROM radios WHERE system_id=?1 AND radio_id=?2", params![call.system_id, radio], |r| r.get(0)).optional()?;
    if known == Some(true) {
        return Ok(true);
    }
    let mut found = alias.is_some_and(names::is_console_alias);
    if !found && role == TalkgroupRole::Dispatch {
        let since = call.started_at - 6 * HOUR;
        // Sent units out before, alone on the recording.
        let sent: i64 = if sends { tx.query_row(
            "SELECT COUNT(*) FROM call_sources s JOIN calls c ON c.id=s.call_id WHERE s.system_id=?1 AND s.radio_id=?2 AND s.at>?3 AND c.id<>?4 AND json_extract(c.extraction,'$.isNewDispatch')=1 AND (SELECT COUNT(DISTINCT radio_id) FROM call_sources x WHERE x.call_id=c.id)=1",
            params![call.system_id, radio, since, call.id], |r| r.get(0))? } else { 0 };
        found = sent >= 2 || {
            let top: Vec<(i64, i64)> = tx.prepare_cached("SELECT s.radio_id,COUNT(DISTINCT s.call_id) n FROM call_sources s JOIN calls c ON c.id=s.call_id WHERE c.system_id=?1 AND c.tgid=?2 AND c.started_at>?3 AND s.radio_id>0 GROUP BY 1 ORDER BY 2 DESC LIMIT 2")?
                .query_map(params![call.system_id, call.tgid, since], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            top.first().is_some_and(|t| t.0 == radio && t.1 >= CONSOLE_CALLS && t.1 as f64 >= CONSOLE_LEAD * top.get(1).map_or(1, |s| s.1) as f64)
        };
    }
    if !found && alias.is_none_or(|a| a.trim().is_empty()) {
        let (all, named): (i64, i64) = tx.prepare_cached("SELECT COUNT(DISTINCT o.radio_id),COUNT(DISTINCT CASE WHEN o.alias<>'' THEN o.radio_id END) FROM call_sources s JOIN calls c ON c.id=s.call_id JOIN call_sources o ON o.call_id=s.call_id AND o.radio_id<>s.radio_id AND o.radio_id>0
            WHERE s.system_id=?1 AND s.radio_id=?2 AND c.started_at BETWEEN ?3 AND ?4 AND NOT EXISTS(SELECT 1 FROM radios r WHERE r.system_id=?1 AND r.radio_id=?2 AND r.unit_id IS NOT NULL)")?
            .query_row(params![call.system_id, radio, call.started_at - 6 * HOUR, call.started_at], |r| Ok((r.get(0)?, r.get(1)?)))?;
        found = all >= CONSOLE_PARTNERS || named >= NAMED_PARTNERS;
    }
    if found {
        tx.execute("INSERT INTO radios(system_id,radio_id,is_console) VALUES(?1,?2,1) ON CONFLICT DO UPDATE SET is_console=1,unit_id=NULL,unit_confidence=NULL", params![call.system_id, radio])?;
    }
    Ok(found)
}

/// A name counts for this long as heard before.
const HEARD_BEFORE: i64 = 7 * 24 * HOUR;
/// Units needed before their numbers show a style, and how many of them must share it.
const STYLE_UNITS: usize = 20;
const STYLE_SHARE: f64 = 0.85;

/// The unit a name stands for, or None when it was more likely misheard: "Animal 732", "Hotel 2" (a channel), "Ambulance 72" where all have three digits.
fn believed(tx: &Transaction, call: &Call, ex: &Extraction, named: &Named, name: &str) -> Result<Option<i64>> {
    let fire = matches!(call.service, Service::Fire | Service::Ems);
    let real = || unit_id(tx, call.system_id, named, name, call.service).map(Some);
    if let Some(engine) = said_short(tx, call.system_id, named, name)? {
        return Ok(Some(engine));
    }
    let number = match names::sort(name, &named.key) {
        Sort::Usual { number } => return if fire && odd_number(tx, call.system_id, &number)? { if let Some(guest) = guest(tx, call, ex, named, name)? { Ok(Some(guest)) } else { lost_digit(tx, call.system_id, &named.key, &number) } } else { real() },
        Sort::Lettered { .. } if !fire => return real(),
        Sort::Lettered { number, short } => {
            if is_channel(tx, call.system_id, &short)? {
                return Ok(None);
            }
            number
        }
        // "Unit 655" on a fire channel is an apartment.
        Sort::Own { word, .. } if fire && word.eq_ignore_ascii_case("unit") => return Ok(None),
        Sort::Own { number, word } => {
            if number.len() < 3 || !fire {
                return if heard_before(tx, call, ex, name, &word)? { real() } else { Ok(None) };
            }
            number
        }
    };
    // The word was misheard but the number may be right: "Omega 731" when Medic 731 is out on a call.
    let mut same: Vec<(i64, bool)> = vec![];
    for key in names::usual_keys(&number) {
        same.extend(tx.query_row("SELECT id,incident_id IS NOT NULL FROM units WHERE system_id=?1 AND key=?2", params![call.system_id, key], |r| Ok((r.get(0)?, r.get(1)?))).optional()?);
    }
    let busy: Vec<i64> = same.iter().filter(|s| s.1).map(|s| s.0).collect();
    match (&busy[..], &same[..]) {
        ([one], _) => Ok(Some(*one)),
        (_, []) if !odd_number(tx, call.system_id, &number)? && heard_before(tx, call, ex, name, name.split_whitespace().next().unwrap_or_default())? => real(),
        _ => Ok(None),
    }
}

/// "Paramedic 708" while Engine 708 is out on a call and nobody ever heard of a Medic 708: the paramedic engine.
fn said_short(tx: &Transaction, system: i64, named: &Named, name: &str) -> Result<Option<i64>> {
    let Some(number) = named.key.strip_prefix('M').filter(|_| name.to_lowercase().starts_with("paramedic ")) else { return Ok(None) };
    Ok(tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key='E'||?2 AND incident_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM units WHERE system_id=?1 AND key='M'||?2)", params![system, number], |r| r.get(0)).optional()?)
}

/// "Anne Arundel Engine 51" where our own have three digits: a neighbour's crew, with a number of its own.
/// Once it was sent, "Engine 51" is that crew until it is done.
fn guest(tx: &Transaction, call: &Call, ex: &Extraction, named: &Named, name: &str) -> Result<Option<i64>> {
    if ex.is_new_dispatch && is_neighbours(&call.transcript, name) {
        return unit_id(tx, call.system_id, named, name, call.service).map(Some);
    }
    Ok(tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key=?2 AND incident_id IS NOT NULL", params![call.system_id, named.key], |r| r.get(0)).optional()?)
}

/// Whether two names stand right before the unit, as a county's do. How it was spelled says little: "Anna Rundle Engine 51".
fn is_neighbours(transcript: &str, name: &str) -> bool {
    const OURS: &[&str] = &["box", "area", "talk", "group", "street", "st", "road", "rd", "avenue", "ave", "drive", "dr", "lane", "ln", "court", "ct", "place", "pl", "way", "terrace", "circle", "boulevard", "blvd", "alarm", "local", "response", "routine", "paramedic", "rescue", "respond", "command", "copy"];
    let is_name = |w: &str| w.starts_with(|c: char| c.is_ascii_uppercase()) && w.chars().all(|c| c.is_alphabetic() || matches!(c, '\'' | '’')) && !OURS.contains(&w.to_lowercase().as_str()) && names::unit(&format!("{w} 1")).is_none_or(|n| matches!(names::sort(w, &n.key), Sort::Own { .. }));
    let (text, name) = (transcript.to_ascii_lowercase(), name.to_ascii_lowercase());
    !name.is_empty() && text.match_indices(&name).any(|(at, _)| {
        let mut before = transcript[..at].rsplit(' ').skip(1);
        transcript[..at].ends_with(' ') && before.next().is_some_and(is_name) && before.next().is_some_and(is_name)
    })
}

/// "Ambulance 21" where units have three digits: the first was lost, and only one ambulance here ends in 21.
fn lost_digit(tx: &Transaction, system: i64, key: &str, number: &str) -> Result<Option<i64>> {
    let Some(kind) = key.strip_suffix(number).filter(|_| number.len() == 2) else { return Ok(None) };
    let fits: Vec<i64> = tx.prepare_cached("SELECT id FROM units WHERE system_id=?1 AND key GLOB ?2")?.query_map(params![system, format!("{kind}[0-9]{number}")], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(match fits[..] { [one] => Some(one), _ => None })
}

/// Whether the word was used for a unit before, or for another one in the same breath: "Fox 31, Fox 34".
fn heard_before(tx: &Transaction, call: &Call, ex: &Extraction, name: &str, word: &str) -> Result<bool> {
    let word: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
    if ex.units.iter().any(|u| u.name != name && u.name.split_whitespace().next() == Some(&word)) {
        return Ok(true);
    }
    Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM calls WHERE system_id=?1 AND started_at BETWEEN ?2 AND ?3 AND id<>?4 AND extraction LIKE ?5)",
        params![call.system_id, call.started_at - HEARD_BEFORE, call.started_at, call.id, format!("%\"name\":\"{word} %")], |r| r.get(0))?)
}

/// Whether nearly all fire and ambulance units here have numbers of another length.
fn odd_number(tx: &Transaction, system: i64, number: &str) -> Result<bool> {
    let keys: Vec<String> = tx.prepare_cached("SELECT key FROM units WHERE system_id=?1 AND service IN ('fire','ems')")?.query_map([system], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let lengths: Vec<usize> = keys.iter().filter_map(|k| match names::sort(k, k) { Sort::Usual { number } => Some(number.len()), _ => None }).collect();
    let alike = lengths.iter().filter(|l| **l == number.len()).count();
    Ok(lengths.len() >= STYLE_UNITS && (1..=4).any(|n| n != number.len() && lengths.iter().filter(|l| **l == n).count() as f64 >= STYLE_SHARE * lengths.len() as f64) && alike < lengths.len())
}

/// "7A1", or just "H2" of "7H2", with or without more digits read after it.
fn is_channel(tx: &Transaction, system: i64, short: &str) -> Result<bool> {
    let named: Vec<String> = tx.prepare_cached("SELECT label||' '||name FROM talkgroups WHERE system_id=?1")?.query_map([system], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let bare = |s: &str| s.trim_start_matches(|c: char| c.is_ascii_digit()).to_string();
    let lettered = |w: &str| { let b = bare(w); b.len() >= 2 && b.len() < w.len() && b.as_bytes()[0].is_ascii_alphabetic() && b[1..].bytes().all(|c| c.is_ascii_digit()) };
    Ok(named.iter().flat_map(|n| n.split(|c: char| !c.is_ascii_alphanumeric())).map(str::to_uppercase).filter(|w| lettered(w)).any(|w| short.starts_with(&w) || bare(short) == short && short.starts_with(&bare(&w))))
}

/// The crew whose radio is talking, when the name heard is nobody's and one digit away from it: "Engine 81" from Engine 851.
fn talking_as(tx: &Transaction, call: &Call, radios: &[i64], named: &Named) -> Result<Option<i64>> {
    if tx.query_row("SELECT 1 FROM units WHERE system_id=?1 AND key=?2", params![call.system_id, named.key], |_| Ok(())).optional()?.is_some() {
        return Ok(None);
    }
    let mut fits = vec![];
    for radio in radios {
        let Some(unit) = linked(tx, call.system_id, *radio, call.started_at)? else { continue };
        let key: String = tx.query_row("SELECT key FROM units WHERE id=?1", [unit], |r| r.get(0))?;
        if names::nearly(&named.key, &key) && !fits.contains(&unit) {
            fits.push(unit);
        }
    }
    Ok(match fits[..] { [one] => Some(one), _ => None })
}

/// Radios that opened with a unit's name in a conversation with the dispatcher: "Medic 832, on the scene."
/// It may be somebody calling that unit, so once isn't enough.
fn introduced(tx: &Transaction, call: &Call, ex: &Extraction, radios: &[i64]) -> Result<Vec<(i64, i64)>> {
    let plain = |s: &str| s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ") + " ";
    let mut out = vec![];
    for s in &call.segments {
        let Some(radio) = s.radio_id.filter(|r| radios.contains(r) && !out.iter().any(|(o, _)| o == r)) else { continue };
        let said = plain(&s.text);
        let named: Vec<_> = ex.units.iter().filter(|u| !u.name.is_empty() && said.contains(&plain(&u.name))).collect();
        let [one] = named[..] else { continue };
        let name = plain(&one.name);
        let of_itself = said == name || said.starts_with(&name) && one.status.is_some_and(|s| s != UnitStatus::Dispatched);
        if !of_itself || ECHO.is_match(&s.text) {
            continue;
        }
        let Some(key) = names::unit(&one.name).map(|n| n.key) else { continue };
        if let Some(unit) = tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key=?2", params![call.system_id, key], |r| r.get(0)).optional()? {
            out.push((radio, unit));
        }
    }
    Ok(out)
}

/// The unit's row, made on first mention.
pub(crate) fn unit_id(tx: &Transaction, system: i64, named: &Named, name: &str, service: Service) -> Result<i64> {
    for (key, fuller) in names::also(&named.key) {
        let Some(id) = tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key=?2", params![system, key], |r| r.get(0)).optional()? else { continue };
        if !fuller && tx.query_row("SELECT 1 FROM units WHERE system_id=?1 AND key=?2", params![system, named.key], |_| Ok(())).optional()?.is_some() {
            continue;
        }
        if !fuller {
            tx.execute("UPDATE units SET key=?1,name=?2 WHERE id=?3", params![named.key, name, id])?;
        }
        return Ok(id);
    }
    if let Some(id) = tx.query_row("SELECT id FROM units WHERE system_id=?1 AND key=?2", params![system, named.key], |r| r.get(0)).optional()? {
        return Ok(id);
    }
    tx.execute("INSERT INTO units(system_id,key,name,service) VALUES(?1,?2,?3,?4)", params![system, named.key, name, named.service.unwrap_or(service).as_str()])?;
    Ok(tx.last_insert_rowid())
}

/// Radio lists often name the unit outright.
fn learn_alias(tx: &Transaction, call: &Call, radio: i64, alias: Option<&str>, prefixes: &[(String, String)]) -> Result<()> {
    let Some(alias) = alias.filter(|_| radio > 0) else { return Ok(()) };
    let Some((named, name)) = names::from_alias(alias, prefixes) else { return Ok(()) };
    let id = unit_id(tx, call.system_id, &named, &name, call.service)?;
    // Radios change hands. One that calls itself another unit is that unit's until the shift is over, whatever the list says.
    let held: Option<(Option<i64>, Option<f64>, Option<i64>)> = tx.query_row("SELECT unit_id,unit_confidence,unit_seen_at FROM radios WHERE system_id=?1 AND radio_id=?2", params![call.system_id, radio], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let sure = match held {
        Some((Some(u), _, Some(seen))) if u != id && (0..LINK_LASTS).contains(&(call.started_at - seen)) => return Ok(()),
        // Doubt fades with every call that raises none.
        Some((Some(u), Some(c), Some(seen))) if u == id && call.started_at - seen < LINK_LASTS => (c + DOUBT_FADES).min(LISTED),
        _ => LISTED,
    };
    tx.execute("INSERT INTO radios(system_id,radio_id,alias,unit_id,unit_confidence,unit_seen_at) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT DO UPDATE SET unit_id=?4,unit_confidence=?5,unit_seen_at=?6", params![call.system_id, radio, alias, id, sure, call.started_at])?;
    if let Some(a) = names::agency(alias, prefixes) {
        tx.execute("UPDATE units SET agency=?1 WHERE id=?2 AND agency IS NULL", params![a, id])?;
    }
    Ok(())
}

/// Heard again as the same unit: surer. Heard as another: less sure, and in the end switched.
fn learn(tx: &Transaction, system: i64, radio: i64, unit: i64, at: i64, first: f64) -> Result<()> {
    let held: Option<(Option<i64>, Option<f64>, Option<i64>)> = tx.query_row("SELECT unit_id,unit_confidence,unit_seen_at FROM radios WHERE system_id=?1 AND radio_id=?2", params![system, radio], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
    let (now, sure) = match held {
        Some((Some(u), c, _)) if u == unit => (u, (c.unwrap_or(LINK_MIN) + 0.2).min(0.95)),
        Some((Some(u), c, seen)) if c.unwrap_or(0.0) > 0.65 && at - seen.unwrap_or(0) < LINK_LASTS => (u, c.unwrap_or(0.0) - 0.3),
        _ => (unit, first),
    };
    // A radio in doubt keeps its old "last confirmed" time.
    tx.execute("INSERT INTO radios(system_id,radio_id,unit_id,unit_confidence,unit_seen_at) VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO UPDATE SET unit_id=?3,unit_confidence=?4,unit_seen_at=CASE WHEN ?6 THEN ?5 ELSE unit_seen_at END",
        params![system, radio, now, sure, at, now == unit])?;
    Ok(())
}

fn linked(c: &Connection, system: i64, radio: i64, at: i64) -> Result<Option<i64>> {
    Ok(c.query_row("SELECT r.unit_id FROM radios r WHERE r.unit_id IS NOT NULL AND r.system_id=?1 AND r.radio_id=?2 AND r.is_console=0 AND r.unit_confidence>=?3 AND r.unit_seen_at>?4",
        params![system, radio, LINK_MIN, at - LINK_LASTS], |r| r.get(0)).optional()?)
}
