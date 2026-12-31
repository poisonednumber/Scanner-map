//! Turning points of an incident, as crews report them everywhere: the fire is knocked down, the search is clear.

use super::status::NOT_YET;
use regex::Regex;
use std::sync::LazyLock;

/// What to call it, and how it is said. In the order they usually happen.
const TABLE: &[(&str, &str)] = &[
    ("Smoke showing", r"smoke (?:is )?showing|showing smoke|(?:light|heavy|thick|black) smoke (?:in|from|on|throughout|coming)"),
    ("Fire showing", r"(?:fire|flames) (?:is |are )?(?:showing|through the roof|visible)|showing (?:fire|flames)|heavy fire"),
    ("Command established", r"(?:assum(?:e|ing)|establish(?:ed|ing)?|taking|has|have) (?:the )?command\b|command is (?:established|set up)"),
    ("Water on the fire", r"water on (?:the )?fire"),
    ("Fire knocked down", r"(?:fire|flames?|bulk of (?:it|the fire))(?:'s| is| has been| have been| are)? ?(?:\w+ )?knock(?:ed)?\b|knock(?:ed)? ?down|fire knock\b"),
    ("Fire is out", r"fire(?:'s| is| was)? (?:now |completely |already )?(?:out\b(?! of)|extinguished)"),
    ("Everyone is out", r"(?:all (?:the )?(?:residents|occupants|patients|parties|persons|people)|every(?:one|body))(?:'s| is| are| has been| have been)? (?:all )?(?:out(?: of (?:the|there))?\b|evacuated|accounted for)|(?:building|house)(?: is|'s| has been)? evacuated"),
    ("First search clear", r"primary(?: search)?(?: is|'s| was)? (?:negative|clear|complete[d]?|all clear)"),
    ("Second search clear", r"secondary(?: search)?(?: is|'s| was)? (?:negative|clear|complete[d]?|all clear)"),
    ("Fire didn't spread", r"\b(?:no|negative) (?:extensions?|fire extension)\b"),
    ("Utilities shut off", r"(?:gas|power|electric(?:ity)?|utilities|water)(?: is| are| has been| have been|'s)? (?:shut off|turned off|secured|cut off)"),
    ("Trapped person freed", r"(?:patient|driver|occupant|victim|person|party)(?:'s| is| has been| was)? (?:now )?(?:extricated|freed|out of the vehicle)|extrication (?:is )?complete"),
    (sm_core::CPR, r"\bcpr (?:is |was |has been )?(?:still |now )?(?:in progress|started|underway|being (?:done|performed|given))|(?:start(?:ed|ing)|doing|performing|beginning|began) (?:the |with )?(?:cpr|(?:chest )?compressions)\b"),
    ("Heartbeat is back", r"(?:we (?:have|got)|has|have|got|regained|with) (?:a )?(?:pulse(?:s)? back|rosc)\b"),
    ("Someone in custody", r"(?:one|two|three|\d|suspect|subject|male|female|him|her)(?:'s| is| are)? (?:\w+ )?(?:in custody|detained)"),
    ("Scene is safe", r"scene(?:'s| is)? (?:now )?(?:secure|safe)\b"),
    ("No medics needed", r"\bno (?:ems|medics?|ambulance) (?:is |are )?(?:needed|required|necessary)"),
];
static ALL: LazyLock<Vec<(Regex, &'static str, &'static str)>> = LazyLock::new(|| {
    TABLE.iter().map(|(name, said)| {
        let (said, unless) = said.split_once("(?! of)").map_or((said.to_string(), ""), |(a, b)| (format!("{a}{b}"), " of"));
        (Regex::new(&format!("(?i){said}")).expect("milestone pattern"), *name, unless)
    }).collect()
});
/// Asking isn't reporting, and neither is planning.
static ASKED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:is|are|do (?:you|we)|did|any|have you|if|let (?:me|us) know|need(?:s)? (?:to|a)|working on|advise|get|for|who has)\b[^.!?,]*$").expect("regex"));

/// "No sustained CPR in progress", "prepping to start CPR", "do you need somebody doing CPR". But "they are doing CPR" is no question.
static NO_CPR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:no|not|without|never|stop|stopped|before|to|if|unless)(?: \w+)?\s*$|(?:^|[.!?,]\s*)(?:is|are|do|does|did|can|any|who|need)\b[^.!?,]*$|\bneeds?\b[^.!?,]*$").expect("regex"));

pub fn find(text: &str) -> Vec<String> {
    let reported = |name: &str, start: usize, end: usize| {
        let question = text[end..].find(['.', '!', '?']).is_some_and(|i| text.as_bytes()[end + i] == b'?');
        !question && !NOT_YET.is_match(&text[..start]) && !if name == sm_core::CPR { &NO_CPR } else { &ASKED }.is_match(&text[..start])
    };
    ALL.iter().filter(|(re, name, unless)| re.find_iter(text).any(|m| reported(name, m.start(), m.end()) && (unless.is_empty() || !text[m.end()..].starts_with(unless)))).map(|(_, name, _)| (*name).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn as_crews_say_it() {
        for (said, want) in [
            ("We had a fire in the chimney. All visible flames have been knocked from the chimney.", vec!["Fire knocked down"]),
            ("Mark the fire under control. Primary is negative. Secondary is being conducted.", vec!["First search clear"]),
            ("Primary and secondary search complete, no extension.", vec!["Second search clear", "Fire didn't spread"]),
            ("Two story house, smoke showing from side alpha. Engine 74 has command.", vec!["Smoke showing", "Command established"]),
            ("I'm going to go ahead and assume command from you. All residents are out.", vec!["Command established", "Everyone is out"]),
            ("Fire's out, power has been shut off.", vec!["Fire is out", "Utilities shut off"]),
            ("We have one in custody, scene is secure.", vec!["Someone in custody", "Scene is safe"]),
            ("There's no EMS needed.", vec!["No medics needed"]),
            ("Medic 25, we have a pulse back.", vec!["Heartbeat is back"]),
            ("Engine 21 cpr in progress", vec![sm_core::CPR]), ("FD starting the cpr", vec![sm_core::CPR]), ("We've started compressions, send a supervisor.", vec![sm_core::CPR]),
            ("Is CPR in progress?", vec![]), ("CPR not in progress.", vec![]), ("No CPR in progress at this time.", vec![]), ("Do you need somebody doing CPR", vec![]), ("CPR training at the station", vec![]), ("No sustained CPR in progress.", vec![]), ("They're prepping to start CPR", vec![]), ("cpr has not been started yet", vec![]),
            ("185 cpr still in progress show ems and fire on location", vec![sm_core::CPR]), ("He is about 75. We now have CPR in progress.", vec![sm_core::CPR]), ("They are currently doing chest compressions.", vec![sm_core::CPR]),
            // Questions, plans and denials.
            ("Is the fire out?", vec![]), ("Is everyone out of the house?", vec![]), ("Let me know when the primary is complete.", vec![]), ("The fire is not out.", vec![]), ("Do we have anyone in custody?", vec![]),
            ("The fire is out of the attic.", vec![]), ("Medic 25 responding.", vec![]),
        ] {
            assert_eq!(find(said), want, "{said}");
        }
    }
}
