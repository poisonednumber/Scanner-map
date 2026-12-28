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
const SHORT: &[(&str, &str)] = &[
    ("batt chief", "BC"), ("bat chief", "BC"), ("bn chief", "BC"), ("div chief", "DV"), ("dc", "DC"), ("rescue sq", "RS"), ("res sq", "RS"), ("res squad", "RS"), ("resq", "RS"), ("rsq", "RS"), ("sqd", "SQ"), ("rescue eng", "E"), ("res eng", "E"),
    ("paramedic ambulance", "AMB"), ("pa", "AMB"), ("ambo", "AMB"), ("res", "R"), ("resc", "R"), ("eg", "E"), ("mdc", "M"), ("ldr", "L"), ("tnk", "TK"), ("tkr", "TK"), ("tndr", "TK"), ("hazmat", "HM"), ("haz", "HM"), ("bn", "BC"), ("qt", "Q"),
    ("e", "E"), ("m", "M"), ("a", "AMB"), ("t", "T"), ("l", "L"), ("tw", "TW"), ("twr", "TW"), ("rs", "RS"), ("r", "R"), ("sq", "SQ"), ("bc", "BC"), ("pe", "E"), ("med", "M"), ("lad", "L"), ("bat", "BC"), ("batt", "BC"), ("hm", "HM"), ("br", "BR"), ("tk", "TK"), ("re", "E"), ("at", "TW"),
];
/// Letters alone beside these are a portable or a vehicle: "HYC P L002".
const POLICE: &[&str] = &["pd", "pol", "police", "so", "shf", "sheriff", "sp", "msp", "trooper", "park", "psd"];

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

/// The number in a radio's name: "851", "812B", "27" of "27OP". Not a serial number: "00301", "0394", "002".
fn listed_number(w: &str) -> Option<String> {
    let digits = w.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let (letters, zeros) = (&w[digits.len()..], digits.len() - digits.trim_start_matches('0').len());
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) || zeros > 1 || zeros == 1 && digits.len() == 4 {
        return None;
    }
    // A second crew has a letter from the start of the alphabet; P is a portable.
    let crew = if matches!(letters, "a" | "b" | "c" | "d" | "e") { letters } else { "" };
    number(&format!("{digits}{crew}"))
}

/// "Adam 12", "3 Charles 34": the whole name is a police callsign.
fn callsign(words: &[&str]) -> Option<(Named, String)> {
    let rest = match words { [n, rest @ ..] if n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()) => rest, _ => words };
    let [letters @ .., last] = rest else { return None };
    let spoken = (1..=2).contains(&letters.len()) && letters.iter().all(|w| LETTERS.iter().any(|(l, _)| l == w));
    if !spoken || last.len() > 3 || !last.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let name = words.iter().map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ");
    unit(&name).map(|n| (n, name))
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
    if let Some(found) = callsign(&words) {
        return Some(found);
    }
    let police = words.iter().any(|w| POLICE.contains(w));
    for i in 0..words.len().min(3) {
        for len in [2, 1] {
            let Some(num) = words.get(i + len).and_then(|w| listed_number(w)) else { continue };
            let said = words[i..i + len].join(" ");
            let full = KINDS.iter().find(|(w, ..)| *w == said).map(|(w, k, s)| (w.to_string(), k.to_string(), *s));
            let short = || SHORT.iter().find(|(w, _)| *w == said && !police).and_then(|(_, k)| KINDS.iter().rfind(|x| x.1 == *k).map(|(w, k, s)| (w.to_string(), k.to_string(), *s)));
            if let Some((w, k, s)) = full.or_else(short) {
                // "ENGINE 812 B" is another crew than Engine 812. Shorter numbers have shifts and officers behind them.
                let crew = words.get(i + len + 1).filter(|w| matches!(**w, "b" | "c") && num.len() == 3 && num.bytes().all(|b| b.is_ascii_digit())).map(|w| w.to_uppercase()).unwrap_or_default();
                let num = num + &crew;
                let w = if k == "E" { "engine".into() } else if k == "AMB" { "ambulance".into() } else if k == "M" { "medic".into() } else if k == "T" { "truck".into() } else if k == "TW" { "tower".into() } else if said.ends_with(" chief") && k == "BC" { "battalion chief".into() } else { w };
                let name = w.split(' ').map(|x| if matches!(x, "als" | "ems") { x.to_uppercase() } else { x[..1].to_uppercase() + &x[1..] }).collect::<Vec<_>>().join(" ");
                return Some((Named { key: format!("{k}{num}"), service: Some(s) }, format!("{name} {num}")));
            }
        }
    }
    None
}

/// Another key the same unit may go by, and whether that one is the fuller name: a radio list's "Squad 814" is
/// the dispatcher's "Rescue Squad 814". Only with three digits: a city can have both a Squad 1 and a Rescue 1.
pub fn also(key: &str) -> Vec<(String, bool)> {
    let kind = key.trim_end_matches(|c: char| c.is_ascii_alphabetic()).trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &key[kind.len()..];
    if number.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len() < 3 {
        return vec![];
    }
    let others: &[(&str, bool)] = match kind { "SQ" => &[("RS", true)], "R" => &[("RS", true)], "RS" => &[("SQ", false), ("R", false)], "CH" => &[("BC", true)], "BC" => &[("CH", false)], _ => &[] };
    others.iter().map(|(k, fuller)| (format!("{k}{number}"), *fuller)).collect()
}

/// The same kind of unit with one digit wrong or lost: "Engine 81" for Engine 851.
pub fn nearly(said: &str, real: &str) -> bool {
    let part = |k: &str| { let at = k.find(|c: char| c.is_ascii_digit()).unwrap_or(k.len()); (k[..at].to_string(), k[at..].to_string()) };
    let ((a, x), (b, y)) = (part(said), part(real));
    let start = x.bytes().zip(y.bytes()).take_while(|(p, q)| p == q).count();
    let end = x.bytes().rev().zip(y.bytes().rev()).take_while(|(p, q)| p == q).count();
    a == b && y.len() >= 3 && (x.len() == y.len() || x.len() + 1 == y.len()) && start + end + 1 >= y.len()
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
        for (alias, want) in [("CCFD E74 PORT 1", Some(("E74", "Engine 74"))), ("MED25", Some(("M25", "Medic 25"))), ("Engine 74 Officer", Some(("E74", "Engine 74"))), ("A 725", Some(("AMB725", "Ambulance 725"))), ("J. Smith", None), ("Dispatch 1", None), ("7012345", None),
            ("BATT CHIEF 884", Some(("BC884", "Battalion Chief 884"))), ("RESCUE SQ 814", Some(("RS814", "Rescue Squad 814"))), ("SQ 814 OIC_N", Some(("SQ814", "Squad 814"))), ("ENGINE 812 B", Some(("E812B", "Engine 812B"))),
            ("PA 806 DR", Some(("AMB806", "Ambulance 806"))), ("PA 855 B OIC", Some(("AMB855B", "Ambulance 855B"))), ("A 811B DR", Some(("AMB811B", "Ambulance 811B"))), ("ALS708 OIC", Some(("ALS708", "ALS 708"))), ("RES ENG 849", Some(("E849", "Engine 849"))),
            ("AA FD RE27OP", Some(("E27", "Engine 27"))), ("E12-Capt", Some(("E12", "Engine 12"))), ("Engine 12 C", Some(("E12", "Engine 12"))), ("FD ENG05 MOB", Some(("E5", "Engine 5"))), ("Ladder-9", Some(("L9", "Ladder 9"))), ("DC700A P1", Some(("DC700A", "Duty Chief 700A"))),
            // Serial numbers, vehicles and portables.
            ("RES ENG M00301", None), ("CO AMB M31401", None), ("SPT VEH M52212", None), ("HYC P L002", None), ("POL V 5710", None), ("LAU P 4718", None), ("PD M12", None),
            ("Adam 12", Some(("A-12", "Adam 12"))), ("3-CHARLES-34", Some(("3-C-34", "3 Charles 34"))), ("Frank Miller 2", None), ("PD Baker 6", None)] {
            assert_eq!(from_alias(alias, &p).map(|(n, l)| (n.key, l)), want.map(|(k, l)| (k.to_string(), l.to_string())), "{alias}");
        }
        assert!(also("SQ814").contains(&("RS814".into(), true)) && also("SQ1").is_empty() && also("E814").is_empty());
        assert!(nearly("E81", "E851") && nearly("E951", "E851") && !nearly("E815", "E851") && !nearly("M81", "E851") && !nearly("E1", "E12"));
        assert_eq!(agency("CCFD E74", &p).as_deref(), Some("Cy-Creek FD"));
        assert!(is_console_alias("CAD 067 PSCC") && is_console_alias("7H1 PSCC-MED1") && !is_console_alias("A742 OIC A2") && is_console_alias("Fire Disp 2") && !is_console_alias("Engine 74"));
    }
}
