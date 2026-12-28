//! One name per unit, however it is said or written.

use sm_core::Service;

/// Spoken words, key prefix, service. Longer names first.
const KINDS: &[(&str, &str, Service)] = &[
    ("paramedic engine", "E", Service::Fire), ("rescue engine", "E", Service::Fire), ("rescue squad", "RS", Service::Fire), ("tower ladder", "TW", Service::Fire), ("ladder truck", "T", Service::Fire),
    ("battalion chief", "BC", Service::Fire), ("duty chief", "DC", Service::Fire), ("division chief", "DV", Service::Fire), ("medical supervisor", "EMS", Service::Ems), ("ems supervisor", "EMS", Service::Ems),
    ("engine", "E", Service::Fire), ("eng", "E", Service::Fire), ("truck", "T", Service::Fire), ("trk", "T", Service::Fire), ("ladder", "L", Service::Fire), ("tower", "TW", Service::Fire), ("quint", "Q", Service::Fire),
    ("rescue", "R", Service::Fire), ("squad", "SQ", Service::Fire), ("battalion", "BC", Service::Fire), ("chief", "CH", Service::Fire), ("tanker", "TK", Service::Fire), ("tender", "TK", Service::Fire), ("brush", "BR", Service::Fire),
    ("hazmat", "HM", Service::Fire), ("boat", "BT", Service::Fire), ("utility", "U", Service::Fire), ("safety", "SO", Service::Fire), ("medic", "M", Service::Ems), ("paramedic", "M", Service::Ems), ("ambulance", "AMB", Service::Ems), ("amb", "AMB", Service::Ems), ("ems", "EMS", Service::Ems), ("als", "ALS", Service::Ems),
];
/// Police phonetic words; the key keeps the letter: "C-34".
const LETTERS: &[(&str, char)] = &[
    ("adam", 'A'), ("alpha", 'A'), ("boy", 'B'), ("baker", 'B'), ("bravo", 'B'), ("charles", 'C'), ("charlie", 'C'), ("david", 'D'), ("delta", 'D'), ("edward", 'E'), ("echo", 'E'), ("frank", 'F'), ("foxtrot", 'F'), ("george", 'G'), ("golf", 'G'),
    ("henry", 'H'), ("hotel", 'H'), ("ida", 'I'), ("india", 'I'), ("john", 'J'), ("juliet", 'J'), ("king", 'K'), ("kilo", 'K'), ("lincoln", 'L'), ("lima", 'L'), ("mary", 'M'), ("mike", 'M'), ("nora", 'N'), ("november", 'N'), ("ocean", 'O'), ("oscar", 'O'),
    ("paul", 'P'), ("papa", 'P'), ("queen", 'Q'), ("quebec", 'Q'), ("robert", 'R'), ("romeo", 'R'), ("sam", 'S'), ("sierra", 'S'), ("tom", 'T'), ("tango", 'T'), ("union", 'U'), ("uniform", 'U'), ("victor", 'V'), ("william", 'W'), ("whiskey", 'W'), ("xray", 'X'), ("yankee", 'Y'), ("young", 'Y'), ("zebra", 'Z'), ("zulu", 'Z'),
];
/// Short forms used in radio lists only.
const SHORT: &[(&str, &str)] = &[("e", "E"), ("m", "M"), ("a", "AMB"), ("t", "T"), ("l", "L"), ("tw", "TW"), ("twr", "TW"), ("rs", "RS"), ("r", "R"), ("sq", "SQ"), ("bc", "BC"), ("pe", "E"), ("med", "M"), ("lad", "L"), ("bat", "BC"), ("batt", "BC"), ("hm", "HM"), ("br", "BR"), ("tk", "TK"), ("re", "E"), ("at", "TW")];

pub struct Named {
    pub key: String,
    pub service: Option<Service>,
}

fn number(w: &str) -> Option<String> {
    let n = w.trim_start_matches('0');
    (!w.is_empty() && w.len() <= 5 && w.as_bytes()[0].is_ascii_digit() && w.chars().all(|c| c.is_ascii_alphanumeric())).then(|| if n.is_empty() { "0".into() } else { n.to_uppercase() })
}

/// "Engine 74" -> E74, "Charlie 34" -> C-34, "3 Adam 12" -> 3-A-12. None without a number.
pub fn unit(name: &str) -> Option<Named> {
    let low = name.to_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let split = words.iter().rposition(|w| !w.as_bytes()[0].is_ascii_digit())?;
    let num: String = words[split + 1..].iter().filter_map(|w| number(w)).collect::<Vec<_>>().join("");
    if num.is_empty() || num.len() > 6 {
        return None;
    }
    let said = words[..=split].join(" ");
    if let Some((_, k, s)) = KINDS.iter().find(|(w, ..)| *w == said) {
        return Some(Named { key: format!("{k}{num}"), service: Some(*s) });
    }
    let letters: Option<Vec<String>> = words[..=split].iter().map(|w| LETTERS.iter().find(|(l, _)| l == w).map(|(_, c)| c.to_string()).or_else(|| number(w))).collect();
    if let Some(l) = letters {
        return Some(Named { key: format!("{}-{num}", l.join("-")), service: Some(Service::Police) });
    }
    let word: String = words[..=split].concat().chars().take(12).collect::<String>().to_uppercase();
    Some(Named { key: format!("{word}{num}"), service: None })
}

/// The unit a radio list calls this radio: "CCFD E74 PORT 1", "Engine 74 Officer", "MED25". Only clear ones.
pub fn from_alias(alias: &str, prefixes: &[(String, String)]) -> Option<(Named, String)> {
    let mut text = alias.trim().to_lowercase();
    for (p, _) in prefixes {
        if let Some(rest) = text.strip_prefix(&p.to_lowercase()).filter(|_| !p.is_empty()) {
            text = rest.trim_start_matches([' ', '-', '_', ':', '/']).to_string();
            break;
        }
    }
    // "E74" -> "e 74"
    let mut spaced = String::new();
    let mut last = ' ';
    for c in text.chars() {
        if c.is_ascii_digit() && last.is_ascii_alphabetic() {
            spaced.push(' ');
        }
        spaced.push(if c.is_alphanumeric() { c } else { ' ' });
        last = c;
    }
    let words: Vec<&str> = spaced.split_whitespace().collect();
    for i in 0..words.len().min(3) {
        for len in [2, 1] {
            let Some(num) = words.get(i + len).and_then(|w| number(w)).filter(|n| n.len() <= 4) else { continue };
            let said = words[i..i + len].join(" ");
            let full = KINDS.iter().find(|(w, ..)| *w == said).map(|(w, k, s)| (w.to_string(), k.to_string(), *s));
            let short = || SHORT.iter().find(|(w, _)| *w == said).and_then(|(_, k)| KINDS.iter().rfind(|x| x.1 == *k).map(|(w, k, s)| (w.to_string(), k.to_string(), *s)));
            if let Some((w, k, s)) = full.or_else(short) {
                let w = if k == "E" { "engine".into() } else if k == "AMB" { "ambulance".into() } else if k == "M" { "medic".into() } else if k == "T" { "truck".into() } else if k == "TW" { "tower".into() } else { w };
                let name = w.split(' ').map(|x| if matches!(x, "als" | "ems") { x.to_uppercase() } else { x[..1].to_uppercase() + &x[1..] }).collect::<Vec<_>>().join(" ");
                return Some((Named { key: format!("{k}{num}"), service: Some(s) }, format!("{name} {num}")));
            }
        }
    }
    None
}

pub fn agency(alias: &str, prefixes: &[(String, String)]) -> Option<String> {
    let a = alias.trim().to_lowercase();
    prefixes.iter().filter(|(p, _)| !p.is_empty()).find(|(p, _)| a.starts_with(&p.to_lowercase())).map(|(_, n)| n.clone())
}

/// What a name says about the unit, for telling misheard ones from real ones.
pub enum Sort {
    /// "Engine 74": a kind of unit everybody has.
    Usual { number: String },
    /// "Charles 34", "7 Alpha 1", squeezed: "C34", "7A1".
    Lettered { number: String, short: String },
    /// "Fox 31": some department's own word, or something misheard.
    Own { number: String, word: String },
}

pub fn sort(name: &str, key: &str) -> Sort {
    let number: String = key.chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
    if key.contains('-') {
        return Sort::Lettered { number, short: key.replace('-', "") };
    }
    let kind = key.trim_end_matches(|c: char| c.is_ascii_alphabetic()).trim_end_matches(|c: char| c.is_ascii_digit());
    let kind = if kind.is_empty() { key } else { kind };
    if KINDS.iter().any(|(_, k, _)| *k == kind) {
        let number = key[kind.len()..].trim_end_matches(|c: char| c.is_ascii_alphabetic()).to_string();
        return Sort::Usual { number };
    }
    Sort::Own { number, word: name.split_whitespace().next().unwrap_or_default().to_string() }
}

/// Keys the usual kinds of fire and ambulance units would have with this number.
pub fn usual_keys(number: &str) -> Vec<String> {
    let mut keys: Vec<String> = KINDS.iter().map(|(_, k, _)| format!("{k}{number}")).collect();
    keys.sort();
    keys.dedup();
    keys
}

pub fn is_console_alias(alias: &str) -> bool {
    alias.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| matches!(w, "dispatch" | "disp" | "dispatcher" | "console" | "control" | "comm" | "comms" | "psap" | "ecc" | "aecc" | "pscc" | "cad" | "eoc" | "communications"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_key_per_unit() {
        for (said, key) in [("Engine 74", "E74"), ("engine 074", "E74"), ("Paramedic Engine 716", "E716"), ("Charles 34", "C-34"), ("Charlie 34", "C-34"), ("3 Adam 12", "3-A-12"), ("Rescue Squad 742", "RS742"), ("Medic 7-4-1", "M741"), ("Fox 31", "FOX31"), ("Edward 74", "E-74"), ("Tom David 3", "T-D-3"), ("EMS 2", "EMS2")] {
            assert_eq!(unit(said).unwrap().key, key, "{said}");
        }
        assert!(unit("Command").is_none());
    }

    #[test]
    fn radio_lists() {
        let p = vec![("CCFD".to_string(), "Cy-Creek FD".to_string())];
        for (alias, want) in [("CCFD E74 PORT 1", Some(("E74", "Engine 74"))), ("MED25", Some(("M25", "Medic 25"))), ("Engine 74 Officer", Some(("E74", "Engine 74"))), ("A 725", Some(("AMB725", "Ambulance 725"))), ("J. Smith", None), ("Dispatch 1", None), ("7012345", None)] {
            assert_eq!(from_alias(alias, &p).map(|(n, l)| (n.key, l)), want.map(|(k, l)| (k.to_string(), l.to_string())), "{alias}");
        }
        assert_eq!(agency("CCFD E74", &p).as_deref(), Some("Cy-Creek FD"));
        assert!(is_console_alias("CAD 067 PSCC") && is_console_alias("7H1 PSCC-MED1") && !is_console_alias("A742 OIC A2") && is_console_alias("Fire Disp 2") && !is_console_alias("Engine 74"));
    }
}
