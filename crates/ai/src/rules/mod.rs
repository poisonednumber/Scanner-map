//! Reading a transcript with rules only: instant, works without any AI, and the yardstick the AI's answer is checked against.

mod places;
mod status;
mod text;
mod types;
mod units;

use crate::ExtractRequest;
use regex::Regex;
use sm_core::{Extraction, LocationMention, Priority, Service, TalkgroupRole, UnitMention, UnitStatus};
use std::sync::LazyLock;
use text::Text;

pub(crate) use places::same_spot;

/// Dispatch wording.
static SENDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:respond(?: (?:to|for|on))?\b|box alarm|box area|caller (?:states|advis|report)|report(?:ed|s|ing)? (?:of|a)\b|for (?:a|an|the) \w+|reference (?:a|the)|start (?:for|to)|units? (?:to|for)|call for service|priority (?:one|two|three|four|\d)|cross(?:es)? (?:street|of)|time ?out|complainant|on box)").expect("regex"));
/// A unit talking about itself.
static SELF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:show (?:me|us)|i'?m|i'll|we'?re|we'll|we have|we got|i have|i got|be advised we|put (?:me|us)|we are|i am|my location|our location)\b").expect("regex"));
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
static CARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(als) ?-?(\d)?|(bls))\b").expect("regex"));

/// "ALS1, Ambulance 726": somebody needs help, even when the reason wasn't understood.
pub(crate) const UNNAMED: types::Kind = types::Kind { name: "Medical call", category: "medical", priority: Priority::P3, service: Service::Ems };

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

/// Advanced care means it can't be routine, whatever the kind usually is.
fn by_care(src: &str, usual: Option<Priority>) -> Option<Priority> {
    let Some(c) = CARE.captures(src) else { return usual };
    if c.get(3).is_some() {
        return Some(Priority::P3);
    }
    let least = if c.get(2).is_some_and(|n| n.as_str() == "2") { Priority::P1 } else { Priority::P2 };
    Some(usual.map_or(least, |u| u.min(least)))
}

/// What a call of this kind usually is, for kinds named by the AI.
pub(crate) fn usual_priority(kind: &str) -> Option<Priority> {
    types::find(kind).first().map(|k| k.priority)
}

fn has_point(m: &LocationMention) -> bool {
    m.house_number.is_some() || !m.cross_streets.is_empty() || m.place.is_some()
}

pub fn extract(req: &ExtractRequest) -> Extraction {
    let whole = req.transcript.trim();
    if whole.is_empty() {
        return Extraction { by: "rules".into(), ..Default::default() };
    }
    let mut parts = split(whole, &req.area).into_iter().map(|p| one(p, req));
    let mut first = parts.next().unwrap_or_default();
    first.others = parts.collect();
    first
}

fn one(src: &str, req: &ExtractRequest) -> Extraction {
    let t = Text::new(src);
    let found = units::find(&t);
    let mut spots = places::find(&t, &found, &req.area);
    let kinds = types::find(src);
    // On a fire or EMS channel "engine" calls aren't police work, so prefer a kind of the channel's own service.
    let own = |k: &&types::Kind| match req.service { Service::Ems | Service::Fire => matches!(k.service, Service::Ems | Service::Fire), Service::Police => true, _ => true };
    let dispatcher = matches!(req.role, TalkgroupRole::Dispatch);
    let cared = dispatcher && !found.is_empty() && CARE.is_match(src);
    let kind = kinds.iter().find(own).or(kinds.first()).or(cared.then_some(&UNNAMED)).or((dispatcher && read_out(&t, &found, &spots, req.service)).then_some(&UNKNOWN));
    let talks_of_self = SELF.is_match(src);
    let sends = SENDS.is_match(src) || req.tones;
    let point = spots.iter().any(|s| has_point(&s.mention) && !s.is_hospital);
    let is_new = kind.is_some() && !talks_of_self && (point && (dispatcher || sends) || dispatcher && sends && (!spots.is_empty() || !found.is_empty()))
        || dispatcher && req.tones && point && !talks_of_self;
    let mut units = status::assign(&t, &found, is_new);
    // The hospital a patient goes to isn't where the incident is.
    let leaving = units.iter().any(|u| matches!(u.status, Some(UnitStatus::Transporting | UnitStatus::AtHospital)));
    if leaving && spots.iter().any(|s| !s.is_hospital) {
        spots.retain(|s| !s.is_hospital);
    }
    if units.len() == 1 && units[0].name.is_empty() && req.role == TalkgroupRole::Dispatch && is_new {
        units.clear();
    }
    // A stop is called in by the officer who is already there.
    if kind.is_some_and(|k| k.name == "Traffic stop") {
        units = units.into_iter().map(|u| UnitMention { status: u.status.map(|s| if s == UnitStatus::Dispatched { UnitStatus::OnScene } else { s }), ..u }).collect();
    }
    join_place(&mut spots);
    let incident_status = status::incident(src).filter(|_| !is_new);
    let priority = spoken_priority(src).or_else(|| by_care(src, kind.map(|k| k.priority)));
    let locations: Vec<LocationMention> = spots.into_iter().map(|s| s.mention).collect();
    let summary = kind.map(|k| locations.first().map_or_else(|| k.name.to_string(), |l| format!("{} at {}", k.name, l.text)));
    Extraction {
        is_incident_related: kind.is_some() || incident_status.is_some() || locations.iter().any(has_point) || units.iter().any(|u| u.status.is_some()),
        is_new_dispatch: is_new,
        incident_type: kind.map(|k| k.name.to_string()),
        category: kind.map(|k| k.category.to_string()),
        priority,
        service: kind.map(|k| k.service).filter(|s| *s != Service::Other).or(Some(req.service).filter(|s| *s != Service::Other)),
        locations, units, incident_status, summary, channel: channel(src).map(|c| c.0), others: vec![], placement: None, by: "rules".into(),
    }
}

/// "Blair High School for the seizure, 51 University Boulevard": one address and one name are the same spot.
fn join_place(spots: &mut Vec<places::Spot>) {
    let named: Vec<usize> = (0..spots.len()).filter(|i| spots[*i].mention.street.is_none() && !spots[*i].is_hospital).collect();
    let numbered: Vec<usize> = (0..spots.len()).filter(|i| spots[*i].mention.house_number.is_some()).collect();
    if let ([n], [a]) = (named[..].as_ref(), numbered[..].as_ref()) && spots[*a].mention.place.is_none() {
        spots[*a].mention.place = spots[*n].mention.place.clone();
        spots.remove(*n);
    }
}

/// "..., Box Area 25-18, 319 Tillery Lane": the box number ends one call and a house number starts the next, with no pause heard.
fn after_box(t: &Text, i: usize) -> bool {
    let house = t.toks.get(i + 1).is_some_and(|n| n.low.len() >= 3 && n.low.bytes().all(|b| b.is_ascii_digit())) && t.toks.get(i + 2).is_some_and(|w| w.cap && w.low.starts_with(|c: char| c.is_alphabetic()));
    house && t.toks[i].stop == 1 && (i.saturating_sub(4)..i).any(|k| t.low(k) == "box") && t.is_number(i)
}

/// How far before the end of a dispatch "proceed 7A1, Box Area 25-18" can start, in words.
const TAIL: usize = 12;

/// Token `i` ends a dispatch read out in full: after the place come the units, then where they go.
fn dispatch_ends(t: &Text, found: &[units::Found], place_end: usize, i: usize) -> bool {
    let tail = (place_end.max(i.saturating_sub(TAIL))..=i).find(|k| matches!(t.low(*k), "respond" | "proceed" | "box"));
    tail.is_some_and(|k| found.iter().any(|f| f.from >= place_end && f.to <= k)) && !t.toks.get(i + 1).is_some_and(|n| n.low == "cross")
}

/// A fire or EMS dispatch in its usual order: a place, then units, then "proceed 7A1" or a box number.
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
    let spots: Vec<_> = places::find(&t, &found, area).into_iter().filter(|s| has_point(&s.mention) && !s.is_hospital).collect();
    let mut parts = vec![];
    let mut start = 0;
    for w in spots.windows(2) {
        // Sentence ends between the two places, latest useful one first: the second call's units come before its address.
        let cuts = (w[0].to.saturating_sub(1)..w[1].from).filter(|i| t.toks[*i].stop == 2 || after_box(&t, *i)).map(|i| t.toks.get(i + 1).map_or(src.len(), |x| x.start));
        let rest_end = spots.iter().find(|s| s.from > w[1].from).map_or(src.len(), |s| t.toks[s.from].start);
        let pattern = |cut: usize| t.toks.iter().rposition(|x| x.start < cut).is_some_and(|i| dispatch_ends(&t, &found, w[0].to, i));
        let kinds = |cut: usize| !types::find(&src[start..cut]).is_empty() && !types::find(&src[cut..rest_end]).is_empty();
        let sends = |text: &str| SENDS.is_match(text) || !unit_names(text).is_empty();
        // With the full pattern the next call may name a building and an address before its units.
        let ok = |cut: &usize| *cut > start && (kinds(*cut) && sends(&src[*cut..rest_end]) || pattern(*cut) && !unit_names(&src[*cut..]).is_empty());
        if let Some(cut) = cuts.into_iter().find(ok) {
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
        let three = "100 Marigold Lane, Cross Street, Tanner Court, Ambulance 716 on scene, sibber, ALS1. Paramedic Engine 716, respond 7A1, Box Area 16-9. In front of Aldi, 4200 South Hartford Avenue, Cross Street, Tillery Drive, sibber, ALS1. Medic 708, Paramedic Engine 708, respond 7A1, Box Area 8-6. Maple Apartments, 319 Lincoln Square Road, Cross Street, Ripley Drive, sibber, BLS, routine, Ambulance 715, Truck 715, proceed 7A1, Box Area 16-12.";
        assert_eq!(read(three).iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["Ambulance 716+Paramedic Engine 716", "Medic 708+Paramedic Engine 708", "Ambulance 715+Truck 715"]);
        // Not even whether it's medical was understood, but units were sent somewhere.
        let garbled = |t: &str| extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        let ex = garbled("Maple Apartments, 4200 Hartford Drive, 2nd Floor, Cross Street, Tillery Boulevard, Butterfield, Engine 726, Tower 723, respond 7A1, Box Area 26-5.");
        assert_eq!((ex.is_new_dispatch, ex.incident_type.as_deref()), (true, Some("Unknown call")));
        for nothing in ["Tower 751, disregard your alert.", "Engine 726, are you still at 4200 Hartford Drive?", "4200 Hartford Drive, Engine 726, received."] {
            assert!(!garbled(nothing).is_new_dispatch, "{nothing}");
        }
        // One call, however it is cut up by pauses.
        for one in ["4200 Hartford Drive, injured person, Ambulance 715 respond. Cross street, Fairgreen Street. Box Area 25-18.", "Engine 725, respond to 4200 Hartford Drive. Again, 4200 Hartford Drive, house fire, Truck 725 respond."] {
            assert_eq!(read(one).len(), 1, "{one}");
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
    fn the_flat_after_unit_number() {
        let ex = extract(&ExtractRequest { transcript: "2400 East West Highway, Unit Number 9, Cross Street Sunfield Drive, injured person from a fall, BLS routine, Ambulance 701.".into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        let l = &ex.locations[0];
        assert_eq!((l.house_number.as_deref(), l.street.as_deref(), l.unit.as_deref(), l.cross_streets.join("+").as_str()), (Some("2400"), Some("East West Highway"), Some("9"), "Sunfield Drive"));
    }

    #[test]
    fn a_unit_number_with_a_dash() {
        let ex = extract(&ExtractRequest { transcript: "19388 Montgomery Avenue, sick person, BLS. Ambulance 7-08, respond 7-1, Box Area 29.".into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        assert_eq!(ex.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Ambulance 708"]);
    }
}
