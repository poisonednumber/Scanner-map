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
        (r"(?i)\b(?:in service|available|10-?8\b|10-?98\b|returning(?: to (?:station|quarters|service))?|return to (?:station|quarters|service)|go(?:ing)? (?:back )?in service|cancel+ed|can cancel|(?:cancel|disregard)\s*(?:[,.]|$)|you can (?:clear|return)|clear(?:ing)?(?: (?:the )?(?:scene|call|from))?|cleared|code 4,? clear)(?:\b|$|\s)", Available),
        (r"(?i)\brespond(?: (?:to|for|on))?\b|\bstart (?:for|to)\b|\bcopy (?:a |the |your )?call\b", Dispatched),
    ].into_iter().map(|(p, s)| (Regex::new(p).expect("status pattern"), s)).collect()
});
/// Most crews press a button when they arrive. What they do say gives it away all the same:
/// they are with the patient, describe the building, or wait around the corner. A dispatch may say the same of others.
static TELLING: LazyLock<Vec<(Regex, UnitStatus)>> = LazyLock::new(|| {
    [
        (r"(?i)\b(?:a\.?p\.?s\b|patient'?s? side\b|with (?:(?:the|a|our|your) )?patient\b|hold (?:me|us)\b[^.?!]{0,20}\brefusal|(?:one|two|three|four|five|\d{1,2})[- ]stor(?:y|ies)\b|nothing (?:showing|evident|visible)|investigating\b)", OnScene),
        (r"(?i)\bstag(?:ed|ing) (?:at|on|in|near|around|for|down)\b", EnRoute),
    ].into_iter().map(|(p, s)| (Regex::new(p).expect("status pattern"), s)).collect()
});
/// "Can you hold us on scene for refusal?" asks for something else.
static ASKS_ANYWAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bhold (?:me|us)\b").expect("regex"));
/// "Clear" and "available" in other senses.
static NOT_CLEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?:search|primary|secondary|airway|room|floor|basement|attic|roof|roadway|road|lanes?|line|building|house|structure|area|patient|channel)(?:'?s| is| are| has been)? (?:all )?clear(?:ed)?|that'?s clear|that is clear|all clear|you'?re clear|are you clear|clear (?:to|on|for|copy|the (?:channel|air|frequency)|channel|and)|loud and clear|crystal clear|clear(?:ing)? (?:the )?(?:road|lane|lanes|building|house|floor)|is (?:the )?\w+ available|(?:any|next|closest|other) (?:unit |units )?available|who'?s available|available (?:units?|for|to))").expect("regex"));
static NOT_THERE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:not|isn'?t|aren'?t|before|until|when|once|if|any units?|advise (?:when|on)|nobody|let me know (?:when|if)|who(?:'s| is)|how (?:long|far)|patient|suspect|subject|police|pd|caller|family|he|she|they|parties|p?d)(?: [\w']+){0,2}\s*$").expect("regex"));

/// "You can hold us ready", "Ambulance 742 ready, BLS": in many fire departments a crew that is done is "ready".
static READY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?P<held>(?:hold|call|show|put|mark)(?:ing)? (?:us|me|you|them|this unit) (?:(?:back|all) )?ready)|(?P<own>(?:we'?re|we are|i'?m|i am) ready)|(?P<bare>(?:(?:is|are|will be|'s) )?ready))\b").expect("regex"));
/// What such a crew adds: the kind of transport, or how it ended. "BLS" is often heard as "be less".
static READY_WITH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[\s,]*(?:(?:with|for|to|from|on|a|an|the|patient|pt) )*(?:[abdpv]\.?l\.?s\b|be (?:less|lost)\b|refus(?:al|ed)|good intent|lift assist|property damage|false (?:alarm|call)|no transport|public (?:assist|service)|service\b)(?:[\w ]{0,12}\btransport(?:ed)?\b)?").expect("regex"));
/// Nothing left to do. Without a word of this, "we're ready" may be about a hose.
static NOTHING_LEFT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:refus(?:al|ed|es)|good intent|lift assist|property damage|false alarm|malfunction\w*|nothing (?:found|evident|showing)|no (?:readings|odou?rs?|hazards?|transport|injur\w+|patients?|service|fire department)|cancel+ed|secured|public (?:assist|service)|police (?:matter|call)|pd matter|burnt food|unfounded|gone on arrival|\w+ removed)\b").expect("regex"));
/// At a fire, crews are ready for water, for the roof, for command.
static AT_WORK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:water|hose|line|ladder|command|division|side (?:alpha|bravo|charlie|delta)|ventilat\w+|attack|supply|charged?|hydrant|standpipe|roof|rehab)\b").expect("regex"));
/// "I'm ready, go ahead": for what somebody has to say.
static LISTENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^[\s.,]*(?:go ahead|when(?:ever)? you)|^[\s,]+(?:to|for|when)\b").expect("regex"));

/// Where crews say they are ready for the next call.
fn ready(t: &Text, found: &[Found]) -> Vec<(usize, usize)> {
    let is_named = |at: usize| found.iter().any(|f| {
        let end = t.toks[f.to - 1].end;
        end <= at && t.src[end..at].chars().all(|c| matches!(c, ' ' | ','))
    });
    READY.captures_iter(t.src).filter_map(|c| {
        let m = c.get(0)?;
        let after = &t.src[m.end()..];
        let with = READY_WITH.find(after).map(|w| w.end());
        let told = with.is_some();
        let done = c.name("held").is_some()
            || !LISTENS.is_match(after) && NOTHING_LEFT.is_match(t.src) && (c.name("own").is_some() || is_named(m.start()))
            || told && (c.name("own").is_some() || is_named(m.start()))
            || c.name("bare").is_some() && is_named(m.start()) && !LISTENS.is_match(after) && after.trim_start().chars().next().is_none_or(|x| !x.is_alphanumeric());
        (done && (told || !AT_WORK.is_match(t.src))).then_some((m.start(), m.end() + with.unwrap_or(0)))
    }).collect()
}

/// "All other units can return": said of those who aren't named.
static OTHERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?:other|remaining) (?:units?|companies|crews?|apparatus)|every(?:one|body) else|the (?:rest|remainder) of (?:the |your )?(?:units|companies|crews|box|assignment))(?: \w+){0,3}\s*$").expect("regex"));

/// Whether the last words before a status are about the others.
fn of_others(before: &str) -> bool {
    OTHERS.is_match(before)
}

/// Whether somebody lets all but the named ones go: "All other units can return in service."
pub fn frees_others(text: &str) -> bool {
    TABLE.iter().filter(|(_, s)| *s == Available).any(|(re, _)| re.find_iter(text).any(|m| of_others(&text[..m.start()])))
}

/// "No transport", "refused transport". And a dispatch to a hospital names where the call is, not where the unit is.
static NO_RIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:no|non|without|refus(?:ed|es|ing|al(?: of)?)|declin(?:ed|es|ing)|den(?:ied|ies|ying)|negative)[ -]+(?:any |the )?$").expect("regex"));

struct Said {
    status: UnitStatus,
    at: usize,
    /// Of the one unit in the call, however long ago it gave its name.
    of_only: bool,
}

/// "108 Lincoln Avenue", "Engine 108", "Box 107": a number that only looks like the code 10-8 or 10-7.
fn only_a_number(t: &Text, found: &[Found], from: usize, to: usize) -> bool {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:box|area|unit|apartment|apt|room|suite|number|building|block|route|channel)[ ,#-]*$").expect("regex"));
    static STREET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^,? (?:block of )?[A-Z][a-z]|^ block|^[-\d]|^,? \d").expect("regex"));
    t.src[from..to].bytes().all(|b| b.is_ascii_digit())
        && (STREET.is_match(&t.src[to..]) || NAMED.is_match(&t.src[..from]) || found.iter().any(|f| t.toks[f.from..f.to].iter().any(|k| k.start < to && from < k.end)))
}

fn statuses(t: &Text, found: &[Found], is_dispatch: bool, is_fire: bool) -> Vec<Said> {
    let blocked: Vec<(usize, usize)> = NOT_CLEAR.find_iter(t.src).map(|m| (m.start(), m.end())).collect();
    let mut out: Vec<Said> = vec![];
    let mut spans: Vec<(usize, usize)> = vec![];
    // Police are ready to copy a number, not for the next call.
    for (from, to) in if is_fire && !is_dispatch { ready(t, found) } else { vec![] } {
        let is_asked = t.src[to..].find(['.', '?', '!', ';']).is_some_and(|i| t.src.as_bytes()[to + i] == b'?');
        if !is_asked && !NOT_THERE.is_match(&t.src[..from]) {
            spans.push((from, to));
            out.push(Said { status: Available, at: from, of_only: true });
        }
    }
    for (re, status) in TABLE.iter().chain(TELLING.iter().filter(|_| !is_dispatch)) {
        for m in re.find_iter(t.src) {
            if spans.iter().any(|s| m.start() < s.1 && s.0 < m.end()) || *status == Available && (blocked.iter().any(|b| m.start() < b.1 && b.0 < m.end()) || of_others(&t.src[..m.start()])) || NOT_THERE.is_match(&t.src[..m.start()]) || only_a_number(t, found, m.start(), m.end()) {
                continue;
            }
            // Questions ask, they don't tell. "We need a transport unit" asks too.
            let rest = &t.src[m.end()..];
            if *status == Transporting && rest.trim_start().to_lowercase().starts_with("unit") {
                continue;
            }
            let sentence = t.src[..m.start()].rfind(['.', '?', '!', ';']).map_or(0, |i| i + 1);
            if rest.find(['.', '?', '!', ';']).is_some_and(|i| rest.as_bytes()[i] == b'?') && !ASKS_ANYWAY.is_match(&t.src[sentence..m.end()]) {
                continue;
            }
            if *status == Transporting && NO_RIDE.is_match(&t.src[..m.start()]) || *status == AtHospital && is_dispatch {
                continue;
            }
            spans.push((m.start(), m.end()));
            out.push(Said { status: *status, at: m.start(), of_only: false });
        }
    }
    out.sort_by_key(|s| s.at);
    out
}

/// Units with what was said about each. When a status comes without any unit named, one mention with an
/// empty name stands for "whoever is talking"; the board works out who from the radio.
pub fn assign(t: &Text, found: &[Found], is_dispatch: bool, is_fire: bool) -> Vec<UnitMention> {
    let sentence = t.sentences();
    let sentence_at = |byte: usize| t.toks.iter().position(|k| k.end > byte).map_or(0, |i| sentence[i]);
    let mut units: Vec<(UnitMention, usize)> = vec![];
    for f in found {
        if !units.iter().any(|(u, _)| u.name == f.name) {
            units.push((UnitMention { name: f.name.clone(), status: None }, f.from));
        }
    }
    let said = statuses(t, found, is_dispatch, is_fire);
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
        if who.is_empty() {
            // "Engine 74 on scene, we're clear": still the one unit this sentence is about.
            who = name_of(same.iter().filter(|_| same.len() == 1).copied().collect());
        }
        if who.is_empty() && here > 0 {
            who = name_of(found.iter().filter(|f| sentence[f.from] + 1 == here).collect());
        }
        if who.is_empty() && s.status == Dispatched {
            who = units.iter().map(|u| u.0.name.clone()).collect();
        }
        if let ([(one, _)], true, true) = (&units[..], who.is_empty(), s.of_only) {
            who = vec![one.name.clone()];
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

static OVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:command,? (?:is )?terminat(?:ed|ing)|terminating command|cancel (?:all|the (?:call|assignment|box))|all units (?:can )?(?:clear|cancel|return|go in service)|(?:units|everyone) can clear|disregard (?:the|that) call|call is cancel+ed|scene is (?:clear|secure and clear)|incident (?:is )?(?:closed|terminated))\b").expect("regex"));
static CONTROLLED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:fire(?:'s| is)? (?:is )?(?:under control|knocked(?: down)?|out\b|extinguished)|under control|knock(?:ed)? ?down|bulk of (?:the )?fire|fire'?s out|code 4|code four|everything'?s? (?:is )?(?:secure|under control)|scene (?:is )?secure|one (?:in custody|detained)|in custody|(?:there(?:'?s| is| are) )?no (?:ems|medics?|medical|ambulance|fire department)(?: (?:is |are )?(?:needed|required|necessary)))\b").expect("regex"));

/// "Cancel all units except Engine 74", "can you advise if the scene is clear?" and "scene is clear, EMS can come in" end nothing.
fn is_for_all(text: &str, from: usize, to: usize) -> bool {
    static ASKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:if|whether|when|once|until|unless)\b").expect("regex"));
    static BUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:except|besides|other than|but)\b").expect("regex"));
    static SAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:ems|medics?|ambulance|fire|rescue|you|they) (?:can|may|is clear to|are clear to)\b[^.?!]*\b(?:in|enter|go|respond|proceed|up)\b|\bto (?:come in|enter)\b").expect("regex"));
    let end = |c: char| matches!(c, '.' | '?' | '!' | ';');
    let start = text[..from].rfind(end).map_or(0, |i| i + 1);
    let stop = text[to..].find(end).map_or(text.len(), |i| to + i);
    let is_question = text[stop..].starts_with('?');
    !is_question && !ASKS.is_match(&text[start..from]) && !BUT.is_match(&text[to..stop]) && !(text[from..to].to_lowercase().starts_with("scene") && SAFE.is_match(&text[to..]))
}

/// "Do we have the fire knocked down?", "let me know if it's under control": asked, not told.
static ASKED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:do (?:we|you)|did (?:we|you)|have you|are (?:we|you)|is (?:the|it|that)|if|let (?:me|us) know|advise when)\b[^.!?,]*$").expect("regex"));
/// "We have par", "looking for accountability": counting heads, which is done while a fire still burns.
static HEAD_COUNT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:pars?|accountability|head ?count)\b").expect("regex"));
/// What a crew says when there is nothing left for it to do.
static LEAVING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:(?:in|to) service|false alarm|accidental|disregard|cancel(?:l?ed)?|clear(?:ing)? (?:of |from )?the scene|we(?:'?re| are| were) (?:all )?clear)\b").expect("regex"));

static LATER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:not|isn'?t|aren'?t|until|once|when|before)\b[^.!?,]*$").expect("regex"));

/// "We'll be out investigating, you can cancel the squad": one is let go, whoever speaks isn't done.
static STAYING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:we|i)(?:'?ll| will|'?re| are|'?m| am)? (?:going to )?(?:be )?(?:still )?(?:out )?(?:investigat(?:e|ing)|check(?:ing)? (?:it|this) out|remain(?:ing)?|stay(?:ing)?|standing by|on (?:the )?(?:scene|location))\b").expect("regex"));

/// "That is clear" is how many dispatchers and officers say "understood".
static UNDERSTOOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bthat(?:'?s| is)? clear(?:ed)?\b").expect("regex"));
static CLEAR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bclear(?:ed)?\b").expect("regex"));
/// What tells that a job is over, next to what crews say when they leave.
static ENDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:no (?:more |further )?(?:\w+ ){0,2}(?:needed|required|necessary)|no (?:more )?wreckers?|(?:you|they|units|everyone|everybody) can(?: all)? clear|(?:all|both|units)(?: \w+){0,3} clear|clear(?:ed)? (?:the|that|this) (?:scene|call)|back in|unfounded|gone on arrival|goa|false|nothing (?:found|there)|no ?(?:one|body) (?:there|found)|testing)\b").expect("regex"));

/// "Charles 34, that's clear, eyes on the vehicle": an answer, which says nothing about who is done.
pub fn is_understood(text: &str) -> bool {
    UNDERSTOOD.is_match(text) && !CLEAR.is_match(&UNDERSTOOD.replace_all(text, "")) && only_says_clear(text)
}
/// Whether "clear" is all there is to say that it is over. It may be one unit's own, or mean "understood".
pub fn only_says_clear(text: &str) -> bool {
    CLEAR.is_match(text) && !is_leaving(text) && !ENDS.is_match(&UNDERSTOOD.replace_all(text, ""))
}

pub fn is_staying(text: &str) -> bool {
    // "Were" is often how "we're" is written down, but not after another "we".
    STAYING.find_iter(text).any(|m| !LATER.is_match(&text[..m.start()]) && !text[..m.start()].trim_end().to_lowercase().ends_with("we"))
}
pub fn is_head_count(text: &str) -> bool {
    HEAD_COUNT.is_match(text)
}
pub fn is_leaving(text: &str) -> bool {
    LEAVING.find_iter(text).any(|m| !LATER.is_match(&text[..m.start()]) && !ASKED.is_match(&text[..m.start()]))
}

pub fn incident(text: &str) -> Option<IncidentStatus> {
    let live = |m: regex::Match| !NOT_YET.is_match(&text[..m.start()]);
    if OVER.find_iter(text).any(|m| live(m) && is_for_all(text, m.start(), m.end())) {
        Some(IncidentStatus::Closed)
    } else if CONTROLLED.find_iter(text).any(|m| {
        let is_question = text[m.end()..].find(['.', '!', '?']).is_some_and(|i| text.as_bytes()[m.end() + i] == b'?');
        live(m) && !is_question && !ASKED.is_match(&text[..m.start()])
    }) {
        Some(IncidentStatus::UnderControl)
    } else {
        None
    }
}
pub(super) static NOT_YET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:not|isn'?t|until|once|when|before|nobody|no one|is|trying to get)(?: \w+)?\s*$").expect("regex"));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::units;

    fn read(s: &str, dispatch: bool) -> Vec<(String, &'static str)> {
        let t = Text::new(s);
        assign(&t, &units::find(&t), dispatch, true).into_iter().map(|u| (u.name, u.status.map_or("-", UnitStatus::as_str))).collect()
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
            ("Engine 704, we're going to need a transport unit.", false, vec![("Engine 704", "-")]),
            ("Ambulance 742, APS.", false, vec![("Ambulance 742", "on_scene")]),
            ("Ambulance 733, that patient's side. Okay, Ambulance 733.", false, vec![("Ambulance 733", "on_scene")]),
            ("Medic 723 is with the patient.", false, vec![("Medic 723", "on_scene")]),
            ("Ambulance 742, can you hold us on scene for refusal?", false, vec![("Ambulance 742", "on_scene")]),
            ("Engine 74, two-story house, nothing evident.", false, vec![("Engine 74", "on_scene")]),
            ("Ambulance 741 is staging at the corner.", false, vec![("Ambulance 741", "en_route")]),
            ("Engine 74, what's your staging?", false, vec![("Engine 74", "-")]),
            ("Engine 74, primary search is clear.", false, vec![("Engine 74", "-")]),
            ("Medic 25, the airway is clear.", false, vec![("Medic 25", "-")]),
            ("Ambulance 742, no transport, we're in service.", false, vec![("Ambulance 742", "available")]),
            ("Ambulance 742, patient refused transport.", false, vec![("Ambulance 742", "-")]),
            ("Engine 74 on scene, we're clear.", false, vec![("Engine 74", "available")]),
            ("Engine 5, fire alarm at Holy Cross Hospital.", true, vec![("Engine 5", "dispatched")]),
            ("Engine 703 can return to service.", false, vec![("Engine 703", "available")]),
            ("Medic 25, respond with a patient in a three-story building", true, vec![("Medic 25", "dispatched")]),
        ] {
            assert_eq!(read(said, dispatch), want.into_iter().map(|(a, b)| (a.to_string(), b)).collect::<Vec<_>>(), "{said}");
        }
    }

    #[test]
    fn a_crew_that_is_ready_is_done() {
        for (said, want) in [
            ("Ambulance 742 communications, you can hold us ready. Patient refusal.", "available"),
            ("Ambulance 742, you can hold me ready, PD matter.", "available"),
            ("Ambulance 742 ready, BLS.", "available"),
            ("Ambulance 742 is ready to be less. Be less.", "available"),
            ("Ambulance 742 is ready with a refusal.", "available"),
            ("Engine 74. No odors, no readings. We're ready.", "available"),
            ("Engine 74 is ready.", "available"),
            ("Ambulance 742, you can hold us ready, patient refusal.", "available"),
            ("Ambulance 742, we're ready with the BLS transport.", "available"),
            ("Ambulance 742, can you hold us for a refusal?", "on_scene"),
            ("Engine 74, we're ready for water.", "-"),
            ("Engine 74, line is stretched, we're ready.", "-"),
            ("Engine 74 is ready, charge the line.", "-"),
            ("Engine 74, are you ready?", "-"),
            ("Engine 74, let me know when you're ready.", "-"),
            ("Engine 74, I'm ready, go ahead.", "-"),
            ("Engine 74, ready to copy.", "-"),
            ("Engine 74, let us know if they can hold us ready.", "-"),
            ("Ambulance 742, we're getting the patient ready for transport.", "-"),
        ] {
            assert_eq!(read(said, false)[0].1, want, "{said}");
        }
        let t = Text::new("Charles 34 is ready.");
        assert_eq!(assign(&t, &units::find(&t), false, false)[0].status, None);
    }

    #[test]
    fn counting_heads_and_leaving() {
        for said in ["Engine 74 has par.", "We have par complete, 1148.", "Can you set up accountability?"] {
            assert!(is_head_count(said) && !is_leaving(said) && incident(said).is_none(), "{said}");
        }
        assert!(!is_head_count("Engine 74, partial collapse, Park Street side"));
        for (said, want) in [("Engine 74 is back in service.", true), ("False alarm, we're clear.", true), ("Until we are in service", false), ("We are not in service yet", false), ("Let me know if you are clear of the scene", false), ("Engine 74, pull a second line.", false)] {
            assert_eq!(is_leaving(said), want, "{said}");
        }
    }

    #[test]
    fn clear_may_mean_understood() {
        for (said, understood, only) in [
            ("Charles 34, that's clear, eyes on the vehicle.", true, true), ("That is clear, 7101 mental health.", true, true), ("And that's cleared, reference 12 at 219.", true, true),
            ("That is clear. 56 is clear.", false, true), ("34, I'm clear, out at the house.", false, true),
            ("That is clear, Engine 74 is back in service.", false, false), ("Clear, no wreckers needed.", false, false), ("That's clear, no more wreckers.", false, false), ("You can clear, false.", false, false),
            ("Engine 74, you can clear the scene.", false, false), ("56 and 57 are both clear.", false, false), ("Both units are clear.", false, false), ("Engine 74 on scene.", false, false),
        ] {
            assert_eq!((is_understood(said), only_says_clear(said)), (understood, only), "{said}");
        }
    }

    #[test]
    fn who_stays() {
        for (said, want) in [
            ("Two vehicles, minor damage. We will be out investigating. You can cancel the squad.", true), ("We'll be remaining on scene.", true), ("I'm still on scene.", true), ("Were going to be out investigating.", true),
            ("No hazard found, engine 74 is back in service.", false), ("We were investigating, nothing found.", false), ("Until we are on scene, keep them coming.", false),
        ] {
            assert_eq!(is_staying(said), want, "{said}");
        }
    }

    #[test]
    fn how_the_incident_goes() {
        assert_eq!(incident("fire is under control"), Some(IncidentStatus::UnderControl));
        assert_eq!(incident("fire is not under control"), None);
        assert_eq!(incident("command terminated, all units can clear"), Some(IncidentStatus::Closed));
        assert_eq!(incident("Command, Terminated. All other units can return in service."), Some(IncidentStatus::Closed));
        assert_eq!(incident("engine 74 on scene"), None);
        for said in ["Cancel all units except Engine 74.", "Can you advise if the scene is clear?", "Charles 34, scene is clear, EMS can come in."] {
            assert_eq!(incident(said), None, "{said}");
        }
        assert_eq!(incident("Cancel all units. Engine 74, go ahead?"), Some(IncidentStatus::Closed));
        // The police may still come, so it isn't closed.
        for said in ["It's a dispute. There's no EMS needed.", "There is no EMS needed", "No medics are needed here"] {
            assert_eq!(incident(said), Some(IncidentStatus::UnderControl), "{said}");
        }
        // Water on it is a start, and asking isn't telling.
        for said in ["Command to Charlie, do we have any water on the fire yet? We have one line on the fire.", "We have water on the fire.", "Do we have the fire knocked down", "Let me know if it's under control", "Is the fire out?"] {
            assert_eq!(incident(said), None, "{said}");
        }
        for said in ["Is there EMS needed?", "Is there no EMS needed?", "No EMS on scene yet", "EMS needed at the front door"] {
            assert_eq!(incident(said), None, "{said}");
        }
    }
}
