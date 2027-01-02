//! Reading a transcript with rules only: instant, works without any AI, and the yardstick the AI's answer is checked against.

pub mod mend;
mod milestones;
mod places;
pub mod plates;
mod status;
mod text;
mod types;
mod units;
pub use status::{incident as outcome, is_head_count, is_leaving, is_staying, is_understood, only_says_clear};

use crate::ExtractRequest;
use regex::Regex;
use sm_core::{Extraction, LocationMention, Priority, Service, TalkgroupRole, UnitMention, UnitStatus};
use std::sync::LazyLock;
use text::Text;

pub(crate) use places::{FREEWAY, same_spot};
pub(crate) use status::frees_others;

/// Dispatch wording.
static SENDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:respond(?: (?:to|for|on))?\b|box alarm|box area|caller (?:states|advis|report)|report(?:ed|s|ing)? (?:of|a)\b|for (?:a|an|the) \w+|reference (?:a|the)|start (?:for|to)|units? (?:to|for)|call for service|priority (?:one|two|three|four|\d)|cross(?:es)? (?:street|of)|time ?out|complainant|on box)").expect("regex"));
/// "No more wreckers, 1200 Sample Freeway": told to everybody, and the opposite of sending one.
pub(crate) fn called_off(text: &str) -> bool {
    static OFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bno (?:more |other |further |additional )?(?:wreckers?|tow trucks?)\b|\b(?:wreckers?|tow trucks?) (?:is |are )?(?:not|no longer) needed").expect("regex"));
    OFF.is_match(text)
}
/// A unit talking about itself.
static SELF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:show (?:me|us)|i'?m|i'll|we'?re|we'll|we have|we got|i have|i got|be advised we|put (?:me|us)|we are|i am|my location|our location)\b").expect("regex"));
/// "701, put me out at 1200 Sample on fireworks": an officer who came upon it, or was sent by phone, and is there.
pub(crate) fn puts_self_out(text: &str) -> bool {
    out_at(text).is_some()
}
/// Where those words end.
fn out_at(text: &str) -> Option<usize> {
    static OUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:put|show|hold|mark) (?:me|us) (?:out|up)\b").expect("regex"));
    OUT.find(text).map(|m| m.end()).filter(|_| types::find(text).first().is_some_and(|k| k.name == types::FIREWORKS))
}
/// A station being tried out is read like a call, address and engine included.
static TRYOUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\btest(?:ing)?,? (?:of )?(?:your|the|our) (?:station )?(?:alert\w*|operating|paging|notification) (?:system|equipment)\b").expect("regex"));
static PRIORITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:priority|pri)[ -]?(one|two|three|four|1|2|3|4)\b|\b(echo|delta|charlie|bravo|alpha|omega)[ -](?:level|response)\b|\bcode[ -](three|3)\b").expect("regex"));
static UPGRADE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:mayday|second alarm|third alarm|upgrad(?:e|ing) (?:to|this|the)|emergency traffic)\b").expect("regex"));

fn spoken_priority(text: &str) -> Option<Priority> {
    if UPGRADE.is_match(text) {
        return Some(Priority::P1);
    }
    let c = PRIORITY.captures(text)?;
    let word = c.iter().skip(1).flatten().next()?.as_str().to_lowercase();
    if c.get(3).is_some() {
        return Some(Priority::P2);
    }
    Some(match word.as_str() { "one" | "1" | "echo" | "delta" => Priority::P1, "two" | "2" | "charlie" => Priority::P2, "three" | "3" | "bravo" => Priority::P3, _ => Priority::P4 })
}

/// "respond on 7 Alpha 1", "Proceed 7-A-1".
static LETTERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:respond(?:ing)?|response|responsive|proceed(?:s|ed|ing)?|switch|over)\W+(?:(?:on|to|over|now)\W+)*((\d)\W*(alpha|bravo|charlie|delta|echo|foxtrot|golf|hotel|[a-h])\W*(\d{1,2}))\b").expect("regex"));
/// "respond on Talkgroup 8 Charlie 1", also heard as "Tac Group H Charlie 1" and "8 ALS1".
static GROUPED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:talk|tac|tack|tag)\W*group\W+((\d|h)\W*(alpha|als|bravo|charlie|delta|echo|foxtrot|golf|hotel|[a-h])\W*(\d{1,2}))\b").expect("regex"));
/// "Tac 2", "Ops 3".
static NUMBERED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b((tac|tactical|ops|operations|channel|fireground)\W*(\d{1,2}[a-z]?))\b").expect("regex"));
/// Seriousness in the way ambulance calls are read out.
static CARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(als) ?-?(\d)?|([a-z]{0,2}bls ?\d?))\b").expect("regex"));

/// "Medic Local, 4200 Hartford Drive": the kind of response is read out first.
static CARE_FIRST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\W*(?:medic|ambulance|medical)\W+(?:local|response|call|emergency|assignment)\b").expect("regex"));

/// The same words in the middle of a transmission: the next call starts there.
static OPENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\W*(?:(?:medic|ambulance|medical|rescue)\W+local|(?:local|vocal) alarm)\b").expect("regex"));

/// "ALS1, Ambulance 726": somebody needs help, even when the reason wasn't understood.
pub(crate) const UNNAMED: types::Kind = types::Kind { name: "Medical call", category: "medical", priority: Priority::P3, service: Service::Ems };

/// "Local alarm, 4200 Hartford Drive": one engine goes to look. The reason that follows wasn't understood.
static LOCAL_FIRST: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\W*(?:local|vocal|wall|google|low) alarm\b").expect("regex"));
const LOCAL: types::Kind = types::Kind { name: "Local alarm", category: "alarm", priority: Priority::P3, service: Service::Fire };

/// Units were sent to a place, but what for wasn't understood at all.
pub(crate) const UNKNOWN: types::Kind = types::Kind { name: "Unknown call", category: "other", priority: Priority::P3, service: Service::Fire };

/// The channel units are sent to, and where it stands in the text. It looks much like a police unit.
pub(crate) fn channel(src: &str) -> Option<(String, std::ops::Range<usize>)> {
    if let Some(c) = GROUPED.captures(src).or_else(|| LETTERED.captures(src)) {
        let system = if c[2].eq_ignore_ascii_case("h") { "8" } else { &c[2] };
        let name = format!("{system}{}{}", c[3][..1].to_uppercase(), &c[4]);
        return Some((name, c.get(1)?.range()));
    }
    let c = NUMBERED.captures(src)?;
    let kind = match c[2].to_lowercase().as_str() { "tac" | "tactical" => "TAC", "ops" | "operations" => "OPS", "fireground" => "FIREGROUND", _ => "CHANNEL" };
    Some((format!("{kind} {}", c[3].to_uppercase()), c.get(1)?.range()))
}

/// Where any channel is named: one transmission may send crews to several.
pub(crate) fn channel_ranges(src: &str) -> Vec<std::ops::Range<usize>> {
    GROUPED.captures_iter(src).chain(LETTERED.captures_iter(src)).filter_map(|c| c.get(1)).map(|m| m.range()).chain(channel(src).map(|c| c.1)).collect()
}

/// Advanced care means it can't be routine, whatever the kind usually is.
fn by_care(src: &str, usual: Option<Priority>) -> Option<Priority> {
    let Some(c) = CARE.captures(src) else { return usual };
    if c.get(3).is_some() {
        return Some(Priority::P3);
    }
    let least = if c.get(2).is_some_and(|n| n.as_str() == "2") { Priority::P1 } else { Priority::P2 };
    Some(usual.map_or(least, |u| u.min(least)))
}

pub(crate) fn usual_name(kind: &str) -> Option<&'static str> {
    types::usual_name(kind).map(|k| k.name)
}

/// What a call of this kind usually is, for kinds named by the AI.
pub(crate) fn usual_priority(kind: &str) -> Option<Priority> {
    types::find(kind).first().map(|k| k.priority)
}

fn has_point(m: &LocationMention) -> bool {
    m.house_number.is_some() || !m.cross_streets.is_empty() || m.place.is_some() || m.street.as_deref().is_some_and(sm_geo::words::has_number_inside)
}

pub fn extract(req: &ExtractRequest) -> Extraction {
    let mended = mend::mend(req.transcript.trim());
    // Police and others have callsigns of their own that may sound like it.
    let mended = if matches!(req.service, Service::Fire | Service::Ems) { std::borrow::Cow::Owned(mend::crews(&mended).into_owned()) } else { mended };
    let whole = mended.as_ref();
    if whole.is_empty() {
        return Extraction { by: "rules".into(), ..Default::default() };
    }
    let parts = split(whole, &req.area);
    // An address read out twice counts once, which hides where the next call starts; each part alone shows it.
    let parts = if parts.len() > 1 { parts.into_iter().flat_map(|p| split(p, &req.area)).collect() } else { parts };
    let mut parts = once_each(parts.into_iter().map(|p| one(p, req)).collect()).into_iter();
    let mut first = parts.next().unwrap_or_default();
    first.others = parts.collect();
    first
}

/// "4200 Hartford Drive, house fire, ... Special alarm, 4200 Hartford Drive, ...": more units for a call read out before.
fn once_each(parts: Vec<Extraction>) -> Vec<Extraction> {
    // With another place in it, it tells of something more.
    let is_again = |a: &Extraction, b: &Extraction| {
        let known = |m: &LocationMention| a.locations.iter().any(|l| l.house_number == m.house_number && same_spot(l, m));
        b.locations.iter().any(|m| m.house_number.is_some()) && b.locations.iter().all(known)
    };
    parts.into_iter().fold(vec![], |out: Vec<Extraction>, p| {
        let Some(at) = out.iter().position(|o| is_again(o, &p)) else { return out.into_iter().chain([p]).collect() };
        out.into_iter().enumerate().map(|(i, o)| if i == at { with_more(o, &p) } else { o }).collect()
    })
}

fn with_more(o: Extraction, more: &Extraction) -> Extraction {
    let units = more.units.iter().filter(|u| !o.units.iter().any(|x| x.name == u.name)).cloned().collect::<Vec<_>>();
    let told = more.milestones.iter().filter(|m| !o.milestones.contains(m)).cloned().collect::<Vec<_>>();
    let is_named = o.incident_type.as_deref().is_some_and(|t| ![UNKNOWN.name, UNNAMED.name, LOCAL.name].contains(&t));
    let said = if is_named || more.incident_type.is_none() { o.clone() } else { more.clone() };
    Extraction {
        units: o.units.into_iter().chain(units).collect(), milestones: o.milestones.into_iter().chain(told).collect(), is_new_dispatch: o.is_new_dispatch || more.is_new_dispatch,
        incident_type: said.incident_type, category: said.category, priority: said.priority, service: said.service, summary: said.summary, ..o
    }
}

fn one(src: &str, req: &ExtractRequest) -> Extraction {
    let t = Text::new(src);
    let with_doors = units::with_doors(&t);
    let mut spots = places::find(&t, &with_doors, &req.area);
    let mut found = units::without_doors(&t, with_doors);
    // "5270 Hartford, Unit 204": the apartment, read as part of the address.
    found.retain(|f| !spots.iter().any(|s| s.mention.unit.is_some() && (s.from..s.to).contains(&f.from)));
    // "701 Sampleton, put me out at ...": who and whom first, then the place.
    if let Some(at) = out_at(src) {
        spots.retain(|s| t.toks[s.from].start >= at);
    }
    let kinds = types::find(types::sent_out(src));
    // On a fire or EMS channel "engine" calls aren't police work, so prefer a kind of the channel's own service.
    let own = |k: &&types::Kind| match req.service { Service::Ems | Service::Fire => matches!(k.service, Service::Ems | Service::Fire), Service::Police => true, _ => true };
    let dispatcher = matches!(req.role, TalkgroupRole::Dispatch);
    // "Ambulance Local" and an address say enough, even when the crew's name was misheard.
    let named_care = CARE_FIRST.is_match(src) && spots.iter().any(|s| s.mention.house_number.is_some());
    let cared = dispatcher && (named_care || !found.is_empty() && (CARE.is_match(src) || CARE_FIRST.is_match(src))) || dispatcher && read_out(&t, &found, &spots, req.service) && only_care(&found);
    let plain = kinds.iter().find(own).or(kinds.first());
    let fire_alarm = types::find("fire alarm").into_iter().next();
    let is_fire = matches!(req.service, Service::Ems | Service::Fire);
    let plain = if is_fire && plain.is_some_and(|k| k.name == "Burglar alarm") && !types::is_for_police(src) { fire_alarm.as_ref() } else { plain };
    let short = if req.service == Service::Police && plain.is_none() { types::police_short(src) } else { None };
    let plain = short.as_ref().or(plain);
    // "House fire with reported entrapment" is a fire first; that somebody is trapped is told beside it.
    let burning = kinds.iter().find(|k| k.name == "Structure fire").filter(|_| plain.is_some_and(|p| p.name == types::TRAPPED));
    let plain = burning.or(plain);
    // "Sick person" and "service call" are said of much that has a better name.
    let is_vague = plain.is_none_or(|k| matches!(k.name, "Sick or injured person" | "Service call"));
    let heard = if dispatcher && is_vague && (cared || read_out(&t, &found, &spots, req.service)) { types::heard(src).filter(|h| plain.is_none_or(|p| h.priority < p.priority || p.name == "Service call" || h.name == "Fall")) } else { None };
    let kind = heard.as_ref().or(plain).or(cared.then_some(&UNNAMED)).or((dispatcher && read_out(&t, &found, &spots, req.service)).then_some(if LOCAL_FIRST.is_match(src) { &LOCAL } else { &UNKNOWN }));
    let talks_of_self = SELF.is_match(src);
    let sends = SENDS.is_match(src) || req.tones;
    let point = spots.iter().any(|s| has_point(&s.mention) && !s.is_hospital);
    let is_tryout = TRYOUT.is_match(src) && kind.is_none_or(|k| [UNKNOWN.name, UNNAMED.name, LOCAL.name].contains(&k.name));
    let is_new = !is_tryout && !called_off(src) && (kind.is_some() && !talks_of_self && (point && (dispatcher || sends) || dispatcher && sends && (!spots.is_empty() || !found.is_empty()))
        || dispatcher && req.tones && point && !talks_of_self || dispatcher && puts_self_out(src));
    let mut units = status::assign(&t, &found, is_new, matches!(req.service, Service::Fire | Service::Ems));
    // The hospital a patient goes to isn't where the incident is.
    let leaving = units.iter().any(|u| matches!(u.status, Some(UnitStatus::Transporting | UnitStatus::AtHospital)));
    if leaving && spots.iter().any(|s| !s.is_hospital) {
        spots.retain(|s| !s.is_hospital);
    }
    if units.len() == 1 && units[0].name.is_empty() && req.role == TalkgroupRole::Dispatch && is_new {
        units.clear();
    }
    // A stop is called in by the officer who is already there.
    let is_out = is_new && puts_self_out(src);
    if is_out || kind.is_some_and(|k| k.name == "Traffic stop") {
        units = units.into_iter().map(|u| UnitMention { status: if is_out { Some(UnitStatus::OnScene) } else { u.status.map(|s| if s == UnitStatus::Dispatched { UnitStatus::OnScene } else { s }) }, ..u }).collect();
    }
    join_place(&mut spots);
    let incident_status = status::incident(src).filter(|_| !is_new);
    let priority = spoken_priority(src).or_else(|| by_care(src, kind.map(|k| k.priority)));
    let milestones = if !is_new { milestones::find(src) } else if burning.is_some() { vec!["Someone reported trapped".to_string()] } else { vec![] };
    let locations: Vec<LocationMention> = spots.into_iter().map(|s| s.mention).collect();
    let summary = kind.map(|k| locations.first().map_or_else(|| k.name.to_string(), |l| format!("{} at {}", k.name, l.text)));
    Extraction {
        is_incident_related: kind.is_some() || incident_status.is_some() || !milestones.is_empty() || locations.iter().any(has_point) || units.iter().any(|u| u.status.is_some()),
        is_new_dispatch: is_new,
        incident_type: kind.map(|k| k.name.to_string()),
        category: kind.map(|k| k.category.to_string()),
        priority,
        service: kind.map(|k| k.service).filter(|s| *s != Service::Other).or(Some(req.service).filter(|s| *s != Service::Other)),
        locations, units, incident_status, milestones, summary, channel: channel(src).map(|c| c.0), others: vec![], placement: None, by: "rules".into(), missed: false,
    }
}

/// "First Floor Wellness Center" is a part of the building, not its name.
fn is_inside(place: &str) -> bool {
    static INSIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:the )?(?:(?:\d+(?:st|nd|rd|th)|first|second|third|fourth|fifth|ground|main|lower|upper|top) (?:floor|level|lobby)|lobby|room|suite|rear|basement)\b").expect("regex"));
    INSIDE.is_match(place)
}

/// "Blair High School for the seizure, 51 University Boulevard": one address and one name are the same spot.
fn join_place(spots: &mut Vec<places::Spot>) {
    let named: Vec<usize> = (0..spots.len()).filter(|i| spots[*i].mention.street.is_none() && !spots[*i].is_hospital).collect();
    let numbered: Vec<usize> = (0..spots.len()).filter(|i| spots[*i].mention.house_number.is_some()).collect();
    if let ([n], [a]) = (named[..].as_ref(), numbered[..].as_ref()) && spots[*a].mention.place.as_deref().is_none_or(is_inside) {
        spots[*a].mention.place = spots[*n].mention.place.clone();
        spots.remove(*n);
    }
}

/// "..., Box Area 25-18, 319 Tillery Lane": the box number ends one call and a house number starts the next, with no pause heard.
fn after_box(t: &Text, i: usize) -> bool {
    let house = t.toks.get(i + 1).is_some_and(|n| n.low.len() >= 3 && n.low.bytes().all(|b| b.is_ascii_digit())) && t.toks.get(i + 2).is_some_and(|w| w.cap && w.low.starts_with(|c: char| c.is_alphabetic()));
    house && t.toks[i].stop == 1 && (i.saturating_sub(4)..i).any(|k| t.low(k) == "box") && t.is_number(i)
}

/// "Box Area 2505, Engine 825, respond on Talk Group 8 Charlie 3, 319 Tillery Lane, Cross Street": where the box is read
/// before the units, the channel comes last, and what follows with a cross street of its own is the next call.
fn after_channel(src: &str, from: usize, to: usize) -> Option<usize> {
    let said = src.get(from..to)?;
    let end = GROUPED.find_iter(said).map(|m| m.end()).max()?;
    let before = said[..end].to_lowercase();
    let is_last = before.rfind("box").is_some_and(|b| !unit_names(&said[b..end]).is_empty());
    let next = src[from + end..].trim_start_matches([',', '.', ' ']);
    let low = next.to_lowercase();
    (is_last && !low.starts_with("box") && (low.contains("cross street") || low.contains("cross st"))).then(|| src.len() - next.len())
}

/// How far before the end of a dispatch "proceed 7A1, Box Area 25-18" can start, in words.
const TAIL: usize = 12;

/// Token `i` ends a dispatch read out in full: after the place come the units, then where they go.
fn dispatch_ends(t: &Text, found: &[units::Found], place_end: usize, i: usize) -> bool {
    let tail = (place_end.max(i.saturating_sub(TAIL))..=i).find(|k| matches!(t.low(*k), "respond" | "proceed" | "box"));
    tail.is_some_and(|k| found.iter().any(|f| f.from >= place_end && f.to <= k)) && !t.toks.get(i + 1).is_some_and(|n| n.low == "cross")
}

/// A fire or EMS dispatch in its usual order: a place, then units, then "proceed 7A1" or a box number.
/// An ambulance, alone or with an engine or a supervisor: nobody sends that to anything but a patient.
fn only_care(found: &[units::Found]) -> bool {
    let is = |f: &units::Found, kinds: &[&str]| kinds.iter().any(|k| f.name.starts_with(k));
    found.len() <= 4 && found.iter().any(|f| is(f, &["Ambulance", "Medic ", "Paramedic ", "ALS"])) && found.iter().any(|f| is(f, &["Ambulance", "Medic "])) && found.iter().all(|f| is(f, &["Ambulance", "Medic ", "Paramedic ", "ALS", "EMS", "Engine"]))
}

fn read_out(t: &Text, found: &[units::Found], spots: &[places::Spot], service: Service) -> bool {
    let Some(place) = spots.iter().find(|s| has_point(&s.mention) && !s.is_hospital).filter(|_| matches!(service, Service::Fire | Service::Ems)) else { return false };
    let Some(unit) = found.iter().find(|f| f.from >= place.to) else { return false };
    (unit.to..t.toks.len()).any(|k| matches!(t.low(k), "respond" | "proceed" | "box"))
}

/// Cuts a transmission that reads out several calls. Only at a sentence end, and only when both
/// sides have their own place, and either their own kind of incident or the dispatcher's full pattern:
/// the kind is a word or two that is easily misheard, the pattern is not.
fn split<'a>(src: &'a str, area: &str) -> Vec<&'a str> {
    let t = Text::new(src);
    let found = units::find(&t);
    let spots: Vec<_> = places::find(&t, &units::with_doors(&t), area).into_iter().filter(|s| has_point(&s.mention) && !s.is_hospital).collect();
    let mut parts = vec![];
    let mut start = 0;
    for w in spots.windows(2) {
        // Sentence ends between the two places, latest useful one first: the second call's units come before its address.
        let cuts: Vec<usize> = (w[0].to.saturating_sub(1)..w[1].from).filter(|i| t.toks[*i].stop == 2 || after_box(&t, *i)).map(|i| t.toks.get(i + 1).map_or(src.len(), |x| x.start)).collect();
        let rest_end = spots.iter().find(|s| s.from > w[1].from).map_or(src.len(), |s| t.toks[s.from].start);
        let pattern = |cut: usize| t.toks.iter().rposition(|x| x.start < cut).is_some_and(|i| dispatch_ends(&t, &found, w[0].to, i));
        let kinds = |cut: usize| !types::find(&src[start..cut]).is_empty() && !types::find(&src[cut..rest_end]).is_empty();
        let sends = |text: &str| SENDS.is_match(text) || !unit_names(text).is_empty();
        // With the full pattern the next call may name a building and an address before its units.
        let is_same = w[0].mention.house_number == w[1].mention.house_number;
        let plain = |cut: &&usize| **cut > start && (OPENS.is_match(&src[**cut..]) && !is_same || pattern(**cut) && !unit_names(&src[**cut..]).is_empty());
        let likely = |cut: &&usize| **cut > start && kinds(**cut) && sends(&src[**cut..rest_end]);
        let spoken = after_channel(src, t.toks[w[0].from].start, t.toks[w[1].from].start).filter(|c| *c > start);
        if let Some(cut) = cuts.iter().find(plain).or_else(|| cuts.iter().find(likely)).copied().or(spoken) {
            parts.push(src[start..cut].trim());
            start = cut;
        }
    }
    parts.push(src[start..].trim());
    parts
}

/// True when there is nothing in the text worth asking an AI about.
pub(crate) fn is_trivial(ex: &Extraction, transcript: &str) -> bool {
    let words = transcript.split_whitespace().count();
    words < 4 || words < 12 && ex.incident_type.is_none() && ex.locations.is_empty() && ex.incident_status.is_none() && !transcript.bytes().any(|b| b.is_ascii_digit())
}

/// All units in a text, for checking an AI's list.
pub(crate) fn unit_names(text: &str) -> Vec<String> {
    units::find(&Text::new(text)).into_iter().map(|f| f.name).collect()
}

/// A mention standing for whoever is talking.
pub(crate) fn is_speaker(u: &UnitMention) -> bool {
    u.name.is_empty()
}

#[cfg(test)]
mod split_tests {
    use super::*;

    #[test]
    fn a_minor_and_a_local_come_with_their_address() {
        let kind = |said: &str| { let e = extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() }); (e.incident_type.unwrap_or_default(), e.is_new_dispatch) };
        for (said, want) in [
            ("249 for a minor 802 Oak Street", "Crash"), ("B for a minor 19-410 Sample Way Drive", "Crash"), ("Airline for a local 437 West Elm Street", "Burglar alarm"),
            ("Boy for local 15135 Sample Drive", "Burglar alarm"), ("1200 Sample Drive for a local alarm", "Burglar alarm"), ("Wilford check 1200 Sample Drive", "Welfare check"), ("B for an FGI 1200 Sample Drive", "Hit and run"), ("Clear, no more wreckers needed 1200 Sample Drive", ""),
            ("B for a minor 14 year old at 1200 Sample Drive", ""), ("Call the local 911 about 1200 Sample Drive", ""), ("Disturbance with a minor, 1200 Sample Drive", "Disturbance"),
        ] {
            assert_eq!(kind(said).0, want, "{said}");
        }
        assert!(kind("249 for a minor 802 Oak Street").1);
    }

    #[test]
    fn a_farm_road_keeps_its_side() {
        for (said, number, street) in [
            ("Welfare check, 2100 fm 1960 road west apartment number 12.", "2100", "fm 1960 road west"), ("Welfare check, 2100 FM 1960 Road East.", "2100", "FM 1960 Road East"),
            ("Family disturbance 2100 fm 1960 west", "2100", "fm 1960 west"), ("Disturbance, 2100 west fm 1960 road alpha bravo 3", "2100", "west fm 1960"),
            ("Family disturbance 2100 fm 1960 number 324", "2100", "fm 1960"), ("Disturbance, 2100 fm 1960 west of the store", "2100", "fm 1960"),
        ] {
            let e = extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() });
            assert!(e.locations.iter().any(|l| l.house_number.as_deref() == Some(number) && l.street.as_deref() == Some(street)), "{said}: {:?}", e.locations);
        }
    }

    #[test]
    fn addresses_said_short_or_right_behind_a_crew() {
        for (said, number, street) in [
            ("Disorderly at 4417 MLK, two males.", "4417", "MLK"), ("Call me out at 44-17-MLK.", "4417", "MLK"), ("Disorderly, 4417, MLK Junior Highway.", "4417", "MLK Junior Highway"), ("Trespassing at MLK and Hartford.", "", "MLK"),
            ("Charlie 4, Signal 18 Charlie 4 8600 block, Hartford Lane", "8600", "Hartford Lane"), ("Charlie 4 8660 Hartford Lane, loud music", "8660", "Hartford Lane"),
            ("Disorderly at 9014Hartford Road.", "9014", "Hartford Road"),
        ] {
            let ex = extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() });
            let l = ex.locations.first().cloned().unwrap_or_default();
            assert_eq!((l.house_number.as_deref().unwrap_or(""), l.street.as_deref().unwrap_or("")), (number, street), "{said}");
        }
    }

    #[test]
    fn a_channel_is_not_chased_and_a_flat_is_no_crew() {
        let read = |said: &str| {
            let ex = extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
            (ex.incident_type.unwrap_or_default(), ex.units.iter().map(|u| u.name.clone()).collect::<Vec<_>>().join("+"))
        };
        let want = |kind: &str, units: &str| (kind.to_string(), units.to_string());
        assert_eq!(read("1200 Hartford Drive, Cross Street, Tillery Road. Service Call, CEO Alarm. Engine 2, Pursuit 7 Alpha 1, Box Area 32-4."), want("Carbon monoxide alarm", "Engine 2"));
        assert_eq!(read("1200 Hartford Drive, fall, BLS, Ambulance 721, Pursuit 201, Box Area 37."), want("Fall", "Ambulance 721"));
        assert_eq!(read("1200 Hartford Ave, Union 302, Cross Street, Tillery St. Injured person from a fall, BLS. Ambulance 701, proceed 7 Alpha 1."), want("Fall", "Ambulance 701"));
        assert_eq!(read("Engine 2 is behind a vehicle pursuit on Hartford Road.").0, "Pursuit");
    }

    #[test]
    fn a_commercial_alarm_for_an_engine_is_a_fire_alarm() {
        let kind = |service: Service, said: &str| extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service, ..Default::default() }).incident_type.unwrap_or_default();
        assert_eq!(kind(Service::Fire, "Engine 2, commercial alarm, 1200 Sample Street, suite 200"), "Fire alarm");
        assert_eq!(kind(Service::Police, "Charles 45, commercial alarm, 1200 Sample Street"), "Burglar alarm");
        assert_eq!(kind(Service::Fire, "Engine 2, burglar alarm, 1200 Sample Street"), "Burglar alarm");
    }

    #[test]
    fn more_units_for_a_fire_read_out_before() {
        let t = "Talk Group 8 Alpha 7, 4200, Hartford Court, structure fire residential, Box Area 4301, Engine 816, Engine 820, respond on Talk Group 8 Alpha 7. Local Alarm, 319, Tillery Court, Cross Street, Tillery Drive, service call, water issue with electrical hazard, Box Area 4609, Engine 837, proceed on Talk Group 121. Talk Group 8 Alpha 7, Special Alarm, 4200, Hartford Court, structure fire residential with reported entrapment, ALS, Box Area 4301, Medic 804, respond on Talk Group 8 Alpha 7.";
        let ex = extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        let units = |e: &Extraction| e.units.iter().map(|u| u.name.clone()).collect::<Vec<_>>().join("+");
        assert_eq!((ex.incident_type.as_deref(), units(&ex).as_str(), ex.others.len()), (Some("Structure fire"), "Engine 816+Engine 820+Medic 804", 1));
        assert_eq!(ex.milestones, ["Someone reported trapped"]);
        let water = &ex.others[0];
        assert_eq!((water.incident_type.as_deref(), units(water).as_str(), water.locations.len()), (Some("Wires down"), "Engine 837", 1));
    }

    #[test]
    fn two_dispatches_in_one_breath() {
        let read = |t: &str| {
            let ex = extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
            std::iter::once(&ex).chain(&ex.others).map(|e| (e.locations[0].house_number.clone().unwrap_or_default(), e.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>().join("+"))).collect::<Vec<_>>()
        };
        let want = |a: &str, b: &str, c: &str, d: &str| vec![(a.to_string(), b.to_string()), (c.to_string(), d.to_string())];
        assert_eq!(read("100 Marigold Lane, Cross Street, Tanner Court, injured person from a fall, BLS routine response, Ambulance 715, proceed 7A1, Box Area 24-4. 108 Lincoln Ave, Cross Street, Center Avenue, sick person, BLS routine response, Ambulance 702, proceed 7A1, Box Area 26, 425."),
            want("100", "Ambulance 715", "108", "Ambulance 702"));
        assert_eq!(read("4200 Hartford Drive, Cross Street, Fairgreen Street, home fire alarm routine, Truck 725, proceed 7-Alpha-1, Box Area 25-18, 319 Tillery Lane, Cross Street, Ripley Lane, child locked in, Paramedic Engine 724, proceed 7-Alpha-1, Box Area 24-24."),
            want("4200", "Truck 725", "319", "Paramedic Engine 724"));
        // What's wrong with them was misheard, but the pattern is plain.
        assert_eq!(read("Maple Care Center, 19000 Hartford Road, Cross Street, Tillery Road, Sibber, BLS, routine response, Ambulance 708, proceed 7A1, Box Area 84. In the area of 13000 Lincoln Court, Cross Street, Lincoln Lane, inspection, Paramedic Engine 732, respond 7A1, Box Area 32, 37."),
            want("19000", "Ambulance 708", "13000", "Paramedic Engine 732"));
        // Both reasons are known, but the first call's crew comes after a sentence end.
        assert_eq!(read("100 Marigold Lane, Cross Street, Tanner Court. Pediatric trouble breathing, ALS1. Paramedic Engine 729, Ambulance 734, respond 7-1, Box Area 29-1. 4200 Hartford Road, Cross Street, Tillery Road, Cyclist struck, ALS1. Medic 713, respond 7-1, Box Area 13-11."),
            want("100", "Paramedic Engine 729+Ambulance 734", "4200", "Medic 713"));
        // Every call opens with the kind of response; the reasons were misheard and one crew too.
        assert_eq!(read("Local alarm, 4200, Hartford Drive, Cross Street, Tillery Lane, Box Area 3903, Engine 816, Proceed on, Talk Group 811. Ambulance Local, 319, Marigold Street, No. 101, Cross Street, Elmgate Drive, BLS1, Box Area 4201, Ambulance 842, Respond on, Talk Group 8, Charlie 1."),
            want("4200", "Engine 816", "319", "Ambulance 842"));
        // The channel is read last, and nothing marks where the next call starts.
        assert_eq!(read("Talk Group 8 Charlie 3, 4200, Hartford Place, Cross Street, Tillery Court, structure fire residential, Box Area 2505, Engine 825, Truck 829, respond on, Talk Group 8 Charlie 3, Talk Group 8 Alpha 11, 136, 18, Marigold Turn, Cross Street, Fairgreen Way, Inside Gasswick, Box Area 3909, Rescue Engine 818, respond on, Talk Group 8 Alpha 11,"),
            want("4200", "Engine 825+Truck 829", "13618", "Rescue Engine 818"));
        let three = "100 Marigold Lane, Cross Street, Tanner Court, Ambulance 716 on scene, sibber, ALS1. Paramedic Engine 716, respond 7A1, Box Area 16-9. In front of Aldi, 4200 South Hartford Avenue, Cross Street, Tillery Drive, sibber, ALS1. Medic 708, Paramedic Engine 708, respond 7A1, Box Area 8-6. Maple Apartments, 319 Lincoln Square Road, Cross Street, Ripley Drive, sibber, BLS, routine, Ambulance 715, Truck 715, proceed 7A1, Box Area 16-12.";
        assert_eq!(read(three).iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["Ambulance 716+Paramedic Engine 716", "Medic 708+Paramedic Engine 708", "Ambulance 715+Truck 715"]);
        // Not even whether it's medical was understood, but units were sent somewhere.
        let garbled = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        let ex = garbled("Maple Apartments, 4200 Hartford Drive, 2nd Floor, Cross Street, Tillery Boulevard, Butterfield, Engine 726, Tower 723, respond 7A1, Box Area 26-5.");
        assert_eq!((ex.is_new_dispatch, ex.incident_type.as_deref()), (true, Some("Unknown call")));
        for (heard, crews) in [("Sibber 825", vec![]), ("Ambience 825", vec!["Ambulance 825"])] {
            let ex = garbled(&format!("Ambulance Local, 4200, Hartford Drive, Cross Street, Tillery Road, Omega, Box Area 2502, {heard}, proceed on, Talk Group 8 Charlie 1. Talk Group 8 Charlie 1."));
            assert_eq!((ex.is_new_dispatch, ex.incident_type.as_deref(), ex.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>()), (true, Some("Medical call"), crews));
        }
        for nothing in ["Tower 751, disregard your alert.", "Engine 726, are you still at 4200 Hartford Drive?", "4200 Hartford Drive, Engine 726, received."] {
            assert!(!garbled(nothing).is_new_dispatch, "{nothing}");
        }
        // Trying out a station's bells is no call, unless something is named that did happen.
        assert!(!garbled("4200, Hartford Drive, Cross Street, Tillery Lane, Testing your alerting system, Box Area 2502, Engine 825, proceed on Talk Group 8 Alpha 1.").is_new_dispatch);
        assert!(garbled("4200, Hartford Drive, Cross Street, Tillery Lane, house fire while testing your alerting system, Box Area 2502, Engine 825, respond on Talk Group 8 Alpha 1.").is_new_dispatch);
        // One call, however it is cut up by pauses.
        for one in ["4200 Hartford Drive, injured person, Ambulance 715 respond. Cross street, Fairgreen Street. Box Area 25-18.", "Engine 725, respond to 4200 Hartford Drive. Again, 4200 Hartford Drive, house fire, Truck 725 respond."] {
            assert_eq!(read(one).len(), 1, "{one}");
        }
    }

    #[test]
    fn an_address_whose_street_was_misheard() {
        let run = |t: &str| {
            let ex = extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
            let l = ex.locations.first().cloned().unwrap_or_default();
            let units = ex.units.iter().map(|u| u.name.clone()).collect::<Vec<_>>().join("+");
            [l.house_number.unwrap_or_default(), l.street.unwrap_or_default(), l.unit.unwrap_or_default(), l.cross_streets.join("+"), units]
        };
        for (said, want) in [
            ("Medic, Local, 4200, Hartford Tumane, number 322, Cross Street, Tillery Road, Unconscious Person, Box Area 2501, Ambulance 825, respond on Talk Group 8 Charlie 1.", ["4200", "Hartford Tumane", "322", "Tillery Road", "Ambulance 825"]),
            ("Domestic, 4200 Hartford, Unit 204.", ["4200", "Hartford", "204", "", ""]),
            ("319, Walk-In Circle, Unit 12, Cross Street, Tillery Court, sick person, BLS, Ambulance 708, Box Area 83.", ["319", "Walk-In Circle", "12", "Tillery Court", "Ambulance 708"]),
            ("4200 Hartford Lane, Cross St. Tillery Court, sick person, BLS, Ambulance 725, Box Area 259.", ["4200", "Hartford Lane", "", "Tillery Court", "Ambulance 725"]),
            // The district's number and the word after it.
            ("Medic, Local, Unconscious Person, Box Area 201, Paramedic, Ambulance 802, respond on Talk Group 8 Alpha 1.", ["", "", "", "", "Ambulance 802"]),
        ] {
            assert_eq!(run(said), want.map(str::to_string), "{said}");
        }
    }

    #[test]
    fn a_house_number_is_no_radio_code() {
        let status = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).units[0].status;
        for t in ["108 Lincoln Avenue, sick person, Ambulance 702, Box Area 26.", "Sick person, 107 Main Street, Ambulance 702.", "Ambulance 702, sick person, 900 Thayer Avenue, Apartment 108."] {
            assert_eq!(status(t), Some(sm_core::UnitStatus::Dispatched), "{t}");
        }
        for t in ["Ambulance 702 is 10-8.", "Ambulance 702, 108."] {
            assert_eq!(status(t), Some(sm_core::UnitStatus::Available), "{t}");
        }
    }

    #[test]
    fn a_local_alarm_is_no_part_of_the_street() {
        let l = extract(&ExtractRequest { transcript: "Rescue Local Hartford Drive in the area of Elm Lane, personal injury accident, Engine 26.".into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
        assert_eq!((l[0].street.as_deref(), l[0].cross_streets.join("+").as_str()), (Some("Hartford Drive"), "Elm Lane"), "{l:?}");
    }

    #[test]
    fn thousands_written_in_pieces_are_one_house_number() {
        for (said, want) in [("Medic Local, 13,00012, Hartford Drive, Cross Street Elm Lane, unconscious person.", "13012"), ("512-512 Hartford Drive, sick person, Ambulance 702.", "512"), ("Medic Local, 1301213012, Hartford Drive, sick person.", "13012"), ("Lakeside Village, 19000 310 Hartford Drive, sick person, Ambulance 702.", "19310")] {
            let l = extract(&ExtractRequest { transcript: said.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
            assert_eq!((l[0].house_number.as_deref(), l[0].street.as_deref()), (Some(want), Some("Hartford Drive")), "{l:?}");
        }
    }

    #[test]
    fn streets_counted_from_the_middle_of_town() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
        for said in ["Engine 5, Ambulance 5, 125 West 200 North, chest pain.", "Medical, 125 West, 200 North, for the chest pain, Engine 5.", "Engine 5, one twenty five West two hundred North, chest pain."] {
            let l = run(said);
            assert_eq!((l[0].house_number.as_deref(), l[0].street.as_deref().map(str::to_lowercase).as_deref().map(|s| s.replace("two hundred", "200")), l.len()), (Some("125"), Some("west 200 north".into()), 1), "{said} {l:?}");
        }
        let l = run("Engine 5, 4500 S. 700 E., apartment 12, fall.");
        assert_eq!((l[0].house_number.as_deref(), l[0].street.as_deref(), l[0].unit.as_deref()), (Some("4500"), Some("S 700 E"), Some("12")), "{l:?}");
        let pair = |t: &str| run(t).iter().map(|l| (l.street.clone().unwrap_or_default(), l.cross_streets.join("+"))).collect::<Vec<_>>();
        assert_eq!(pair("Crash at 200 North and 400 West, Engine 5."), [("200 North".to_string(), "400 West".to_string())]);
        assert_eq!(pair("Crash, Hartford Road and 1300 East, Engine 5."), [("Hartford Road".to_string(), "1300 East".to_string())]);
        assert_eq!(pair("Crash, 1300 East and Hartford Road, Engine 5."), [("1300 East".to_string(), "Hartford Road".to_string())]);
        // A highway and which way, and a street with a side.
        assert!(run("Units, crash on 270 north, right shoulder.").iter().all(|l| l.street.as_deref() != Some("270 north")));
        let l = run("Engine 5, 4500 South Hartford Street, fall.");
        assert_eq!((l[0].house_number.as_deref(), l[0].street.as_deref()), (Some("4500"), Some("South Hartford Street")), "{l:?}");
    }

    #[test]
    fn a_street_shortened_to_its_state() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
        let l = run("Corner Grill at the Grand Hotel, 6200 WI, Cross St, Sample Ave, sick person, Ambulance 702.");
        let address = l.iter().find(|l| l.house_number.is_some()).expect("an address");
        assert_eq!((address.house_number.as_deref(), address.street.as_deref(), address.cross_streets.join("+").as_str()), (Some("6200"), Some("WI"), "Sample Ave"));
        assert!(l.iter().all(|l| l.street.as_deref() != Some("Sample Ave")), "{l:?}");
        for said in ["Tag is 4821 MD, check it for me.", "Copy, 4821 OK.", "He is 4821 in the back."] {
            assert!(run(said).is_empty(), "{said}");
        }
    }

    #[test]
    fn round_the_beltway() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
        let l = run("Hartford Avenue, Southbound and Tillery Rd, Personal Injury Accident, Engine 712 respond.");
        assert_eq!(l.iter().map(|l| (l.street.as_deref().unwrap_or(""), l.cross_streets.join("+"))).collect::<Vec<_>>(), [("Hartford Avenue", "Tillery Rd".to_string())]);
        assert_eq!(run("Inner loop of the Capital Beltway after Sample Avenue, crash, Ambulance 702.")[0].cross_streets, ["Sample Avenue"]);
        let l = run("Outer Loop of Capital Beltway before Sample Avenue, chest pain, Ambulance 702.");
        assert_eq!(l.iter().map(|l| (l.street.as_deref().unwrap_or(""), l.cross_streets.join("+"))).collect::<Vec<_>>(), [("Capital Beltway", "Sample Avenue".to_string())]);
        assert_eq!(run("Crash on the inner loop of the beltway, Ambulance 702.")[0].street.as_deref(), Some("beltway"));
        let l = run("Rescue Local, Northbound Hartford Tillery Parkway, after Sample Road, personal injury accident, Ambulance 702.");
        assert_eq!(l.iter().map(|l| (l.street.as_deref().unwrap_or(""), l.cross_streets.join("+"))).collect::<Vec<_>>(), [("Hartford Tillery Parkway", "Sample Road".to_string())]);
        for (said, crossing) in [("Rescue Local, Northbound Hartford Parkway, Sample Road, personal injury accident, Ambulance 702.", "Sample Road"), ("Crash on Hartford Parkway, 1200 Sample Road for the other one, Ambulance 702.", "")] {
            assert_eq!(run(said)[0].cross_streets.join("+"), crossing, "{said}");
        }
        let l = run("Beltway, Hartford Drive, vehicle registration, Ambulance 702.");
        assert!(l.iter().any(|l| l.street.as_deref() == Some("Hartford Drive")), "{l:?}");
        let l = run("Crash on Hartford Parkway, after that you can clear, Ambulance 702.");
        assert_eq!(l.iter().map(|l| l.cross_streets.len()).collect::<Vec<_>>(), [0], "just talk");
    }

    #[test]
    fn a_freeway_between_two_exits() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).locations;
        for (said, road, a, b) in [
            ("Inner loop of 495 between Hartford Pike, Tillery Ave, about a mile before Tillery on the left shoulder, crash, Truck 716.", "495", "Hartford Pike", "Tillery Ave"),
            ("Interno of 495 between Hartwell Plague, Tillery Ave, on the left shoulder, crash, Truck 716.", "495", "Hartwell Plague", "Tillery Ave"),
            ("Truck 716 responding, crash BLS Interloop, 495, Hartford Ave, Tillery Ave on the right shoulder.", "495", "Hartford Ave", "Tillery Ave"),
            ("Cooperative Loop, 495, Hartford Pike, and Old Tillery Rd. Left shoulder, crash, Ambulance 741.", "495", "Hartford Pike", "Old Tillery Rd"),
            ("Responding, crash. Power loop 495. St. Hartford Avenue and Tillery Avenue. Medic 741.", "495", "St. Hartford Avenue", "Tillery Avenue"),
            ("Northbound Interstate 270, B2, Route 28, Tillery Grove Rd, the local lane, crash, Ambulance 742.", "270", "Route 28", "Tillery Grove Rd"),
            ("Paramedic 732, northbound 270 and between 370 and West Tillery.", "270", "Route 370", "West Tillery"),
            ("Interstate 270, between Interstate 370 and Hartford Village Ave, in the local lanes, crash, Ambulance 742.", "270", "Interstate 370", "Hartford Village Ave"),
        ] {
            let l = run(said);
            assert_eq!(l.len(), 1, "{said} {l:?}");
            assert!(l[0].street.as_deref().is_some_and(|s| s.ends_with(road)) && l[0].text.contains("between"), "{said} {l:?}");
            assert_eq!(l[0].cross_streets, [a, b], "{said}");
        }
        // Without a freeway nothing is between anything, and a crew is no exit.
        for said in ["Ambulance 702, 495 Hartford Road, Tillery Lane, fall.", "Crash, Interstate 270, Hartford Road, Ambulance 742.", "Interstate 270, Hartford Road, Paramedic Engine Road, crash.", "13000, I-11, Hartford Rd, Tillery Rd, service call, Engine 721."] {
            assert!(run(said).iter().all(|l| l.cross_streets.len() < 2), "{said} {:?}", run(said));
        }
        assert_eq!(run("Inner loop of the Capital Beltway before Hartford, crash, Ambulance 702.")[0].cross_streets, ["Hartford"]);
    }

    #[test]
    fn a_crossing_without_an_and() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() }).locations;
        let pairs = |t: &str| run(t).iter().map(|l| (l.street.clone().unwrap_or_default(), l.cross_streets.join("+"))).collect::<Vec<_>>();
        assert_eq!(pairs("Baker 4, check on the welfare, 63rd Ave, Hartford Road, 63rd Ave, Hartford Road, a person in the street."), [("63rd Ave".to_string(), "Hartford Road".to_string())]);
        assert_eq!(pairs("Traffic stop, Hartford Road in Tillery Lane."), [("Hartford Road".to_string(), "Tillery Lane".to_string())]);
        // Said once, they may be two places.
        assert!(pairs("Baker 4 check Hartford Road, Tillery Lane.").iter().all(|p| p.1.is_empty()));
    }

    #[test]
    fn talk_is_no_street() {
        let run = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() });
        for said in ["86, can you walk me through it?", "Adam 12, did they pass?", "42, could you run him for me?", "17, do you have a view?"] {
            assert!(run(said).locations.is_empty(), "{said}");
        }
        assert_eq!(run("Respond to 86 Garden Walk for the fall.").locations.len(), 1);
    }

    #[test]
    fn the_flat_after_unit_number() {
        let ex = extract(&ExtractRequest { transcript: "2400 East West Highway, Unit Number 9, Cross Street Sunfield Drive, injured person from a fall, BLS routine, Ambulance 701.".into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        let l = &ex.locations[0];
        assert_eq!((l.house_number.as_deref(), l.street.as_deref(), l.unit.as_deref(), l.cross_streets.join("+").as_str()), (Some("2400"), Some("East West Highway"), Some("9"), "Sunfield Drive"));
    }

    #[test]
    fn what_an_ambulance_is_sent_for() {
        let kind = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() }).incident_type.unwrap_or_default();
        for (said, want) in [
            ("Medic Local, 4200 Hartford Drive, Cross Street, Tillery Lane, Delta Test Lane, Box Area 3110, Paramedic Engine 851, Ambulance 810C, respond on Tac Group 801.", "Chest pain"),
            ("Ambulance Local, 4200 Hartford Drive, Cross Street, Tillery Lane, BLS1, Box Area 502, Ambulance 838, respond on Talk Group 8 Alpha 1.", "Medical call"),
            ("Medic Local, 4200 Hartford Drive, Box Area 3110, Paramedic Ambulance, 841, respond on Tac Group 8 Alpha 1.", "Medical call"),
            ("Medic Local, 4200 Hartford Drive, Box Area 3110, Paramedic Engine 851, respond on Tac Group 8 Alpha 1.", "Medical call"),
            ("4200 Hartford Drive, Cross Street, Tillery Lane, Electric Reaction, ALS1. Paramedic Engine 851, Ambulance 810C, respond 7 Alpha 1.", "Allergic reaction"),
            ("Hartford Drive, Tillery Lane, percentage collision, BLS, Ambulance 838, respond 7 Alpha 1.", "Crash with injuries"),
            ("4200 Hartford Drive, Cross Street, Tillery Lane, DOA BLS, Engine 851, respond 7 Alpha 1.", "Person found dead"),
            // A truck or a chief along with it may be anything.
            ("4200 Hartford Drive, Cross Street, Tillery Lane, Butterfield, Ambulance 838, Truck 825, Battalion Chief 885, respond on Talk Group 8 Alpha 1.", "Unknown call"),
        ] {
            assert_eq!(kind(said), want, "{said}");
        }
    }

    #[test]
    fn a_report_number_is_no_cardiac_arrest() {
        let ex = extract(&ExtractRequest { transcript: "Adam 3. 300 DOA. Case number is given.".into(), role: TalkgroupRole::Dispatch, service: Service::Police, ..Default::default() });
        assert_eq!((ex.is_new_dispatch, ex.incident_type), (false, None));
    }

    #[test]
    fn misheard_reasons_and_buildings() {
        let read = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        for (said, want) in [
            ("4200 Hartford Drive, Cross Street, Tillery Lane, Jess Payne, ALS1, Medic 715, Truck 715, respond 7 Alpha 1, Box Area 1527.", "Chest pain"),
            ("4200, Hartford Court, Cross Street, Tillery Drive, Home Fire, Alarm, Routine Response, Paramedic Engine 730, Proceed 7, Alpha 1, Box Area 12.", "Fire alarm"),
            ("4200 Hartford Drive, Cross Street, Tillery Lane, just pain, ALS1, Paramedic Engine 733, Ambulance 733, respond 7 Alpha 1.", "Chest pain"),
            ("Rescue Local, Hartford Highway, and, Tillery Blvd, Personal In Reactivant, BLS, Box Area 4302, Ambulance 843, respond on Tac Group 8 Alpha 1.", "Crash with injuries"),
            ("4200 Hartford Drive, Cross Street, Tillery Lane, sick person, BLS, second person said so, Ambulance 733, respond 7 Alpha 1.", "Sick or injured person"),
        ] {
            assert_eq!(read(said).incident_type.as_deref(), Some(want), "{said}");
        }
        // Crews talking are not taken for a dispatch.
        assert_eq!(extract(&ExtractRequest { transcript: "Ambulance 733, it's one down by the door.".into(), role: TalkgroupRole::Tactical, service: Service::Fire, ..Default::default() }).incident_type, None);
        let ex = read("Lakeside Shelter, 4200 Hartford Street, First Floor Wellness Center, Cross Street, Tillery Court, Sick Person, ALS1, Medic 723, respond 7 Alpha 1, Box Area 2313.");
        assert_eq!((ex.locations.len(), ex.locations[0].house_number.as_deref(), ex.locations[0].place.as_deref()), (1, Some("4200"), Some("Lakeside Shelter")));
        let two = read("Ambulance Local, 4200 Hartford House Rd, No. 12, Cross Street Tillery Ave, Charlie CBA, Box Area 12, 1, Ambulance 812, Respond on, Talk Group 8, Alpha 1. Ambulance Local, 4, 06, Marigold Lane, Cross Street, Fairgreen Lane, Bravo Falls, Box Area 4603, Ambulance 836, respond on Talk Group 8 Alpha 1.");
        assert_eq!((two.incident_type.as_deref(), two.others.len(), two.others[0].incident_type.as_deref(), two.others[0].locations[0].house_number.as_deref()), (Some("Stroke"), 1, Some("Fall"), Some("406")));
    }

    #[test]
    fn a_unit_number_with_a_dash() {
        let ex = extract(&ExtractRequest { transcript: "19388 Montgomery Avenue, sick person, BLS. Ambulance 7-08, respond 7-1, Box Area 29.".into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        assert_eq!(ex.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Ambulance 708"]);
    }
}
