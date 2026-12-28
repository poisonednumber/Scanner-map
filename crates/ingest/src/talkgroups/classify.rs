//! Guesses who uses a talkgroup and what for, from its names.

use sm_core::{Service::{self, Ems, Fire, Other, Police, PublicWorks}, TalkgroupRole};

const FIRE: &[&str] = &["fire", "fd", "fireground", "firefighter", "firefighters", "vfd", "vfc", "bfc", "rescue", "hazmat"];
const EMS: &[&str] = &["ems", "ambulance", "ambulances", "ambo", "medic", "medics", "paramedic", "paramedics", "medevac", "medcom", "lifeflight"];
const POLICE: &[&str] = &["police", "pd", "law", "sheriff", "sheriffs", "patrol", "trooper", "troopers", "constable", "constables", "marshal", "marshals", "swat", "detective", "detectives", "corrections", "jail", "prison", "probation", "narcotics", "k9"];
const WORKS: &[&str] = &["works", "dpw", "utilities", "utility", "water", "sewer", "sanitation", "transportation", "transit", "bus", "buses", "roads", "streets", "highways", "dot", "snow", "maintenance", "refuse", "parking"];
const HOSPITAL: &[&str] = &["hospital", "hospitals", "hosp", "er", "medctr", "trauma"];
/// Where crews talk to a hospital's doctor, whatever the list's tag says.
const CONSULT: &[&str] = &["emrc", "consult", "consults", "cnslt", "medcall"];
const DISPATCH: &[&str] = &["dispatch", "disp", "dsp", "dispatcher", "dispatching", "paging", "alerting"];
const TACTICAL: &[&str] = &["tac", "tacs", "tactical", "ops", "op", "operations", "fireground", "fg", "command", "cmd", "incident", "scene", "event", "events", "swat"];
const TALK: &[&str] = &["talk", "talkaround", "ta", "car2car", "c2c", "chat", "admin"];

/// Lower-case words, with a trailing number split off: "Tac3" is "tac" and "3".
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).flat_map(|w| {
        let letters = w.trim_end_matches(|c: char| c.is_ascii_digit());
        // "K9" and "7C" are names, "Tac3" is a word and a number.
        if letters.len() >= 2 { [letters, &w[letters.len()..]] } else { [w, ""] }
    }).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

fn has(words: &[String], list: &[&str]) -> bool {
    words.iter().any(|w| list.contains(&w.as_str()))
}

/// Agencies' short names, such as HCSO or DCFD. Only looked for in the label.
fn abbreviation(label: &str) -> Service {
    label.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| (3..=6).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_uppercase())).map(|w| match &w[w.len() - 2..] {
        "FD" | "FR" => Fire,
        "PD" | "SO" | "SP" => Police,
        _ => Other,
    }).find(|s| *s != Other).unwrap_or(Other)
}

fn service_of(words: &[String]) -> Service {
    // "Fire/EMS Dispatch" goes with fire, which runs both in most places.
    if has(words, FIRE) {
        Fire
    } else if has(words, EMS) || has(words, HOSPITAL) {
        Ems
    } else if has(words, POLICE) {
        Police
    } else if has(words, WORKS) {
        PublicWorks
    } else {
        Other
    }
}

fn role_of(words: &[String]) -> TalkgroupRole {
    if has(words, HOSPITAL) {
        TalkgroupRole::Hospital
    } else if has(words, DISPATCH) {
        TalkgroupRole::Dispatch
    } else if has(words, TACTICAL) {
        TalkgroupRole::Tactical
    } else if has(words, TALK) {
        TalkgroupRole::Talkaround
    } else {
        TalkgroupRole::Other
    }
}

/// The tag is the most dependable, then the channel's own names, then its group.
pub fn classify(label: &str, name: &str, tag: &str, group: &str) -> (Service, TalkgroupRole) {
    let (tag, own, group) = (words(tag), words(&format!("{label} {name}")), words(group));
    let service = [service_of(&tag), service_of(&own), abbreviation(label), service_of(&group)].into_iter().find(|s| *s != Other).unwrap_or(Other);
    let consults = has(&own, CONSULT).then_some(TalkgroupRole::Hospital);
    let role = consults.into_iter().chain([role_of(&tag), role_of(&own)]).find(|r| *r != TalkgroupRole::Other).unwrap_or(TalkgroupRole::Other);
    (service, role)
}

/// "Montgomery County Fire" covers Montgomery County.
pub(crate) fn area(group: &str) -> String {
    let words: Vec<&str> = group.split_whitespace().collect();
    let is = |w: &str, list: &[&str]| list.iter().any(|x| w.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case(x));
    match words.iter().position(|w| is(w, &["county", "parish", "borough"])) {
        Some(at) if (1..=3).contains(&at) => words[..=at].join(" ").trim_matches(|c: char| !c.is_alphanumeric()).to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TalkgroupRole::{Dispatch, Hospital, Tactical, Talkaround};

    #[test]
    fn usual_names() {
        for (label, name, tag, group, want) in [
            ("7A Disp", "Fire Dispatch", "Fire Dispatch", "", (Fire, Dispatch)),
            ("MCPD 3D", "Silver Spring", "Law Dispatch", "", (Police, Dispatch)),
            ("FG Tac3", "Fireground 3", "Fire-Tac", "", (Fire, Tactical)),
            ("PG Talk", "", "Law Talk", "", (Police, Talkaround)),
            ("HCSO D4", "District 4", "", "", (Police, TalkgroupRole::Other)),
            ("DCFD 02 Main", "", "", "", (Fire, TalkgroupRole::Other)),
            ("UMC", "University Medical", "Hospital", "", (Ems, Hospital)),
            ("FD 8B7 Med A", "8B7 EMRC MED-A", "EMS-Tac", "", (Ems, Hospital)),
            ("EMS Ops 2", "", "Multi-Tac", "", (Ems, Tactical)),
            ("Hwy Patrol", "Highway Patrol Disp", "", "", (Police, Dispatch)),
            ("Plows", "Snow crews", "Public Works", "", (PublicWorks, TalkgroupRole::Other)),
            ("Ch 5", "", "", "Bexar County Fire", (Fire, TalkgroupRole::Other)),
            ("", "", "", "", (Other, TalkgroupRole::Other)),
        ] {
            assert_eq!(classify(label, name, tag, group), want, "{label} {name} {tag} {group}");
        }
    }

    #[test]
    fn areas() {
        assert_eq!((area("Montgomery County (MD) Fire"), area("Statewide"), area("County")), ("Montgomery County".into(), String::new(), String::new()));
    }
}
