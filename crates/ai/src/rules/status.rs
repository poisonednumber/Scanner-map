//! What units say they are doing.

use super::text::Text;
use super::units::Found;
use regex::Regex;
use sm_core::{IncidentStatus, UnitMention, UnitStatus};
use std::sync::LazyLock;

use UnitStatus::{AtHospital, Available, Dispatched, EnRoute, OnScene, OutOfService, Transporting};

static TABLE: LazyLock<Vec<(Regex, UnitStatus)>> = LazyLock::new(|| {
    [
        (r"\b(?:arriv(?:ed|ing) (?:at )?(?:the )?(?:hospital|er\b|emergency room|\w+ (?:hospital|medical center))|at the hospital|at (?:[A-Z]\w+ ){1,3}(?:Hospital|Medical Center)|(?:be )?(?:out|arrived) at the (?i:er|emergency room)\b)", AtHospital),
        (r"(?i)\b(?:transport(?:ing)?\b|en ?route to (?:the )?(?:hospital|er\b|(?:\w+ ){1,4}(?:hospital|medical center))|to the hospital with|en ?route to (?:\w+,? ){1,3}?(?:with one|category|priority|eta))", Transporting),
        (r"(?i)\b(?:10-?7\b|out of service|off duty|end of (?:watch|tour))", OutOfService),
        (r"(?i)\b(?:on (?:the )?scene|on location|on ?site|arriv(?:ed|ing)|out with|10-?23\b|10-?97\b|10-?84\b|establishing command|side alpha|(?:has|have|assuming|assume|got) command|be out at|at patient'?s? side|patient contact)", OnScene),
        (r"(?i)\b(?:en ?route|responding|on (?:the|our|my) way|10-?76\b|show (?:me|us) (?:going|headed|responding)|headed (?:that way|over)|start(?:ing)? that way|i'?ll (?:take|handle) (?:it|that|the)|show (?:me|us) (?:on|with) (?:that|the) call)", EnRoute),
        (r"(?i)\b(?:in service|available|10-?8\b|10-?98\b|returning(?: to (?:station|quarters|service))?|go(?:ing)? (?:back )?in service|cancel+ed|can cancel|(?:cancel|disregard)\s*(?:[,.]|$)|you can (?:clear|return)|clear(?:ing)?(?: (?:the )?(?:scene|call|from))?|cleared|code 4,? clear)(?:\b|$|\s)", Available),
        (r"(?i)\brespond(?: (?:to|for|on))?\b|\bstart (?:for|to)\b|\bcopy (?:a |the |your )?call\b", Dispatched),
    ].into_iter().map(|(p, s)| (Regex::new(p).expect("status pattern"), s)).collect()
});
/// "Clear" and "available" in other senses.
static NOT_CLEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:that'?s clear|that is clear|all clear|you'?re clear|are you clear|clear (?:to|on|for|copy|the (?:channel|air|frequency)|channel|and)|loud and clear|crystal clear|clear(?:ing)? (?:the )?(?:road|lane|lanes|building|house|floor)|is (?:the )?\w+ available|(?:any|next|closest|other) (?:unit |units )?available|who'?s available|available (?:units?|for|to))").expect("regex"));
static NOT_THERE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:not|isn'?t|aren'?t|before|until|when|once|if|any units?|advise (?:when|on)|nobody|let me know (?:when|if)|who(?:'s| is)|how (?:long|far)|patient|suspect|subject|police|pd|caller|family|he|she|they|parties|p?d)(?: [\w']+){0,2}\s*$").expect("regex"));

struct Said {
    status: UnitStatus,
    at: usize,
}

/// "108 Lincoln Avenue", "Engine 108", "Box 107": a number that only looks like the code 10-8 or 10-7.
fn only_a_number(t: &Text, found: &[Found], from: usize, to: usize) -> bool {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:box|area|unit|apartment|apt|room|suite|number|building|block|route|channel)[ ,#-]*$").expect("regex"));
    static STREET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^,? (?:block of )?[A-Z][a-z]|^ block|^[-\d]|^,? \d").expect("regex"));
    t.src[from..to].bytes().all(|b| b.is_ascii_digit())
        && (STREET.is_match(&t.src[to..]) || NAMED.is_match(&t.src[..from]) || found.iter().any(|f| t.toks[f.from..f.to].iter().any(|k| k.start < to && from < k.end)))
}

fn statuses(t: &Text, found: &[Found]) -> Vec<Said> {
    let blocked: Vec<(usize, usize)> = NOT_CLEAR.find_iter(t.src).map(|m| (m.start(), m.end())).collect();
    let mut out: Vec<Said> = vec![];
    let mut spans: Vec<(usize, usize)> = vec![];
    for (re, status) in TABLE.iter() {
        for m in re.find_iter(t.src) {
            if spans.iter().any(|s| m.start() < s.1 && s.0 < m.end()) || *status == Available && blocked.iter().any(|b| m.start() < b.1 && b.0 < m.end()) || NOT_THERE.is_match(&t.src[..m.start()]) || only_a_number(t, found, m.start(), m.end()) {
                continue;
            }
            // Questions ask, they don't tell.
            let rest = &t.src[m.end()..];
            if rest.find(['.', '?', '!', ';']).is_some_and(|i| rest.as_bytes()[i] == b'?') {
                continue;
            }
            spans.push((m.start(), m.end()));
            out.push(Said { status: *status, at: m.start() });
        }
    }
    out.sort_by_key(|s| s.at);
    out
}

/// Units with what was said about each. When a status comes without any unit named, one mention with an
/// empty name stands for "whoever is talking"; the board works out who from the radio.
pub fn assign(t: &Text, found: &[Found], is_dispatch: bool) -> Vec<UnitMention> {
    let sentence = t.sentences();
    let sentence_at = |byte: usize| t.toks.iter().position(|k| k.end > byte).map_or(0, |i| sentence[i]);
    let mut units: Vec<(UnitMention, usize)> = vec![];
    for f in found {
        if !units.iter().any(|(u, _)| u.name == f.name) {
            units.push((UnitMention { name: f.name.clone(), status: None }, f.from));
        }
    }
    let said = statuses(t, found);
    for s in &said {
        if s.status == Dispatched && !is_dispatch {
            continue;
        }
        let here = sentence_at(s.at);
        let pos = |f: &Found| t.toks[f.from].start;
        let name_of = |list: Vec<&Found>| list.into_iter().map(|f| f.name.clone()).collect::<Vec<_>>();
        let last_before = said.iter().filter(|o| o.at < s.at && sentence_at(o.at) == here).map(|o| o.at).max().unwrap_or(0);
        let same: Vec<&Found> = found.iter().filter(|f| sentence[f.from] == here).collect();
        let mut who = name_of(same.iter().filter(|f| pos(f) < s.at && pos(f) >= last_before).copied().collect());
        if who.is_empty() {
            // "On scene, Medic 25", then "Engine 74. We're on scene."
            who = name_of(same.iter().filter(|f| pos(f) > s.at).copied().collect());
        }
        if who.is_empty() && here > 0 {
            who = name_of(found.iter().filter(|f| sentence[f.from] + 1 == here).collect());
        }
        if who.is_empty() && s.status == Dispatched {
            who = units.iter().map(|u| u.0.name.clone()).collect();
        }
        for name in &who {
            if let Some((u, _)) = units.iter_mut().find(|u| u.0.name == *name) {
                u.status = Some(s.status);
            }
        }
        if units.is_empty() && !is_dispatch && !OVER.is_match(t.src) {
            units.push((UnitMention { name: String::new(), status: Some(s.status) }, 0));
        }
    }
    // Being named in a dispatch is being sent.
    if is_dispatch {
        for (u, _) in &mut units {
            u.status = u.status.or(Some(Dispatched));
        }
    }
    units.into_iter().map(|u| u.0).collect()
}

static OVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:command (?:is )?terminat(?:ed|ing)|terminating command|cancel (?:all|the (?:call|assignment|box))|all units (?:can )?(?:clear|cancel|return|go in service)|(?:units|everyone) can clear|disregard (?:the|that) call|call is cancel+ed|scene is (?:clear|secure and clear)|incident (?:is )?(?:closed|terminated))\b").expect("regex"));
static CONTROLLED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:fire(?:'s| is)? (?:is )?(?:under control|knocked(?: down)?|out\b|extinguished)|under control|knock(?:ed)? ?down|bulk of (?:the )?fire|water on the fire|fire'?s out|code 4|code four|everything'?s? (?:is )?(?:secure|under control)|scene (?:is )?secure|one (?:in custody|detained)|in custody|(?:there(?:'?s| is| are) )?no (?:ems|medics?|medical|ambulance|fire department)(?: (?:is |are )?(?:needed|required|necessary)))\b").expect("regex"));

pub fn incident(text: &str) -> Option<IncidentStatus> {
    let live = |m: regex::Match| !NOT_YET.is_match(&text[..m.start()]);
    if OVER.find(text).is_some_and(live) {
        Some(IncidentStatus::Closed)
    } else if CONTROLLED.find(text).is_some_and(live) {
        Some(IncidentStatus::UnderControl)
    } else {
        None
    }
}
static NOT_YET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:not|isn'?t|until|once|when|before|nobody|no one|is|trying to get)(?: \w+)?\s*$").expect("regex"));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::units;

    fn read(s: &str, dispatch: bool) -> Vec<(String, &'static str)> {
        let t = Text::new(s);
        assign(&t, &units::find(&t), dispatch).into_iter().map(|u| (u.name, u.status.map_or("-", UnitStatus::as_str))).collect()
    }

    #[test]
    fn who_is_doing_what() {
        for (said, dispatch, want) in [
            ("Engine 74 on scene, Medic 25 responding", false, vec![("Engine 74", "on_scene"), ("Medic 25", "en_route")]),
            ("Medic 25 transporting to Holy Cross Hospital", false, vec![("Medic 25", "transporting")]),
            ("Medic 25 en route to Holy Cross Hospital with one", false, vec![("Medic 25", "transporting")]),
            ("Medic 25 is at Holy Cross Hospital", false, vec![("Medic 25", "at_hospital")]),
            ("Engine 74. We're on the scene, nothing showing.", false, vec![("Engine 74", "on_scene")]),
            ("Show me clear.", false, vec![("", "available")]),
            ("Charles 34, that's clear.", false, vec![("Charles 34", "-")]),
            ("Charles 34, are you clear?", false, vec![("Charles 34", "-")]),
            ("Charles 34 is 10-8", false, vec![("Charles 34", "available")]),
            ("Engine 74, Medic 25 respond to the chest pain", true, vec![("Engine 74", "dispatched"), ("Medic 25", "dispatched")]),
            ("Medic 25, police are not on scene yet", false, vec![("Medic 25", "-")]),
            ("Engine 74, any units available?", false, vec![("Engine 74", "-")]),
            ("Truck 12 and Engine 74 returning", false, vec![("Truck 12", "available"), ("Engine 74", "available")]),
            ("Copy.", false, vec![]),
        ] {
            assert_eq!(read(said, dispatch), want.into_iter().map(|(a, b)| (a.to_string(), b)).collect::<Vec<_>>(), "{said}");
        }
    }

    #[test]
    fn how_the_incident_goes() {
        assert_eq!(incident("fire is under control"), Some(IncidentStatus::UnderControl));
        assert_eq!(incident("fire is not under control"), None);
        assert_eq!(incident("command terminated, all units can clear"), Some(IncidentStatus::Closed));
        assert_eq!(incident("engine 74 on scene"), None);
        // The police may still come, so it isn't closed.
        for said in ["It's a dispute. There's no EMS needed.", "There is no EMS needed", "No medics are needed here"] {
            assert_eq!(incident(said), Some(IncidentStatus::UnderControl), "{said}");
        }
        for said in ["Is there EMS needed?", "Is there no EMS needed?", "No EMS on scene yet", "EMS needed at the front door"] {
            assert_eq!(incident(said), None, "{said}");
        }
    }
}
