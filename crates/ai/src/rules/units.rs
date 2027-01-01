//! Units by the names they are called on the air.

use super::text::Text;

/// Spoken type, and whether the bare word is common enough in other uses that it needs a number to count.
const TYPES: &[&str] = &[
    "engine", "medic", "ambulance", "ladder", "truck", "tower", "rescue", "squad", "battalion", "tanker", "tender", "brush", "hazmat", "paramedic", "quint", "aerial",
    "utility", "boat", "marine", "air", "helicopter", "trooper", "copter", "eagle", "guardian", "unit", "car", "adam", "chief", "division", "safety", "supervisor", "sergeant", "lieutenant", "captain", "district", "command", "ems", "evac", "medcom", "patrol", "sam", "k9", "wagon", "foam", "dive", "command", "duty", "county",
];
/// Police phonetic letters (both common alphabets). A letter word with a number is a callsign.
const LETTERS: &[&str] = &[
    "adam", "boy", "baker", "charles", "charlie", "david", "delta", "edward", "echo", "frank", "foxtrot", "george", "golf", "henry", "hotel", "ida", "india", "john", "juliet", "king",
    "kilo", "lincoln", "lima", "mary", "mike", "nora", "november", "ocean", "oscar", "paul", "papa", "queen", "quebec", "robert", "romeo", "sam", "sierra", "tom", "tango", "union", "uniform", "victor",
    "william", "whiskey", "xray", "yankee", "young", "zebra", "zulu", "alpha", "bravo",
];
const COMPOUND: &[(&str, &str)] = &[("rescue", "squad"), ("rescue", "engine"), ("battalion", "chief"), ("division", "chief"), ("duty", "officer"), ("duty", "chief"), ("tower", "ladder"), ("ladder", "truck"), ("medical", "supervisor"), ("ems", "supervisor"), ("paramedic", "engine"), ("air", "med"), ("safety", "officer"), ("shift", "supervisor"), ("canine", "unit")];

const CREWS: &[&str] = &["engine", "medic", "ambulance", "truck", "tower", "ladder", "squad", "paramedic", "quint"];

#[derive(Debug, Clone)]
pub struct Found {
    pub name: String,
    pub from: usize,
    pub to: usize,
}

fn title(words: &str) -> String {
    words.split(' ').map(|w| if matches!(w, "ems" | "k9") { w.to_uppercase() } else { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect()) }).collect::<Vec<_>>().join(" ")
}

/// Number of a unit: written digits as they stand ("74", "7 16"), spoken ones joined, at most four digits.
fn unit_number(t: &Text, i: usize) -> Option<(String, usize)> {
    let w = t.low(i);
    let bare = w.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if !bare.is_empty() && bare.bytes().all(|b| b.is_ascii_digit()) && w.len() - bare.len() <= 1 {
        if bare.len() > 4 {
            return None;
        }
        // "Engine 7-4", "Medic 7 1 6": single digits read one at a time.
        // "Ambulance 720s" is no S crew.
        let (mut n, mut at) = (w.strip_suffix('s').unwrap_or(w).to_uppercase(), i + 1);
        if bare.len() == 1 && w.len() == 1 {
            // "Ambulance 7-08"
            if t.toks[i].hyphen && t.low(at).len() == 2 && t.low(at).bytes().all(|b| b.is_ascii_digit()) {
                return Some((format!("{n}{}", t.low(at)), at + 1));
            }
            while n.len() < 4 && t.toks[at - 1].stop == 0 && t.low(at).len() == 1 && t.is_number(at) {
                n.push_str(t.low(at));
                at += 1;
            }
        } else if bare.len() <= 2 && t.toks[i].hyphen && t.low(at).len() == 1 && t.is_number(at) {
            n = format!("{n}-{}", t.low(at));
            at += 1;
        }
        return Some((n, at));
    }
    // Spoken numbers: the longest run that still looks like a unit, not a unit followed by an address.
    let (n, at) = t.number(i, 7)?;
    if n.len() <= 3 {
        return Some((n, at));
    }
    t.number(i, 3)
}

pub fn find(t: &Text) -> Vec<Found> {
    without_doors(t, with_doors(t))
}

/// "Unit 214, Building A", "Unit 214, Cross Street": a door, not a crew.
pub fn without_doors(t: &Text, found: Vec<Found>) -> Vec<Found> {
    found.into_iter().filter(|f| !(f.name.starts_with("Unit ") && is_door(t, f))).collect()
}

/// Doors too: whoever looks for addresses must know that "Unit 412, Hartford Street" isn't number 412.
pub fn with_doors(t: &Text) -> Vec<Found> {
    let mut out: Vec<Found> = vec![];
    let mut i = 0;
    let channels = super::channel_ranges(t.src);
    let plates = super::plates::find(t.src);
    while i < t.toks.len() {
        // "respond on 7 Alpha 1" is a channel, "Box Area 321" a district.
        if channels.iter().any(|c| c.contains(&t.toks[i].start)) || i > 0 && t.low(i - 1) == "box" {
            i += 1;
            continue;
        }
        // Licence plates are read out in the same phonetic letters.
        if plates.iter().any(|p| p.at.contains(&t.toks[i].start)) {
            i += 1;
            continue;
        }
        if (i.saturating_sub(4)..i).any(|k| matches!(t.low(k), "tag" | "tags" | "plate" | "plates" | "registration" | "vin" | "license")) {
            i += 1;
            continue;
        }
        if let Some(f) = at(t, i) {
            i = f.to;
            // "Engines 74 and 81", "Medic 25, 31": the type carries over.
            let kind = t.low(f.from).to_string();
            let plural = kind.strip_suffix('s').filter(|k| TYPES.contains(k)).map(str::to_string);
            out.push(f);
            if let Some(kind) = plural {
                while let Some((n, to)) = [i, i + usize::from(matches!(t.low(i), "and" | "to"))].into_iter().find_map(|k| unit_number(t, k)).filter(|(n, _)| n.len() <= 3) {
                    out.push(Found { name: format!("{} {n}", title(&kind)), from: i, to });
                    i = to;
                }
            }
            continue;
        }
        i += 1;
    }
    // "Medic 25, 1545 Hartford Drive, Delta 6, Box Area 4": beside a crew and an address, how bad it is.
    let crew = |f: &Found| CREWS.iter().any(|c| f.name.to_lowercase().split(' ').any(|w| w == *c));
    let is_sent = out.iter().any(crew) && t.toks.windows(2).any(|w| matches!((w[0].low.as_str(), w[1].low.as_str()), ("cross", _) | ("box", "area")));
    out.retain(|f| !(is_sent && f.name.split_once(' ').is_some_and(|(w, n)| matches!(w, "Alpha" | "Bravo" | "Charlie" | "Delta" | "Echo" | "Omega") && n.len() <= 2)));
    out
}

/// "6100 Hartford Road, 4E, Unit 412", "the caller in Unit 302": a door, not a crew. So is "units 10-7", which is a code.
fn is_door(t: &Text, f: &Found) -> bool {
    const BEFORE: usize = 8;
    let after = t.low(f.to);
    if matches!(after, "cross" | "building" | "apartment" | "floor") || f.name.starts_with("Unit 10-") {
        return true;
    }
    if matches!(t.low(f.from), "units") || matches!(after, "responding" | "respond" | "en" | "enroute" | "clear" | "copy" | "direct" | "go") {
        return false;
    }
    let before = |k: usize| k.checked_sub(1).map_or("", |b| t.low(b));
    if matches!(before(f.from), "in" | "inside" | "from") {
        return true;
    }
    // A number that no crew, channel or code goes by, with a name behind it.
    (f.from.saturating_sub(BEFORE)..f.from).any(|k| {
        let w = t.low(k);
        let owner = before(k).trim_end_matches('s');
        (3..=5).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_digit())
            && !TYPES.contains(&owner) && !LETTERS.contains(&before(k)) && !matches!(owner, "box" | "area" | "group" | "signal" | "tag" | "at" | "time" | "post" | "route" | "case")
            && !matches!(t.low(k + 1), "hour" | "hours" | "time" | "block")
    })
}

/// "Fox 31, Fox 34, ...": departments have names of their own. Only when it opens the transmission, alone or in a row.
fn own_callsign(t: &Text, i: usize) -> bool {
    const OTHER: &[&str] = &["tac", "channel", "box", "route", "exit", "station", "apartment", "priority", "code", "number", "signal", "category", "building", "room", "floor", "zone", "beat", "level", "sector", "stage", "interstate", "highway", "maryland", "mile", "copy", "at", "about", "time", "its", "for", "and", "only", "case", "tag", "attention", "okay", "ok", "yeah", "yes", "received", "the", "on", "phase", "group", "door", "gate", "suite", "marker", "investigation", "page", "call", "service", "alarm", "bed",
        "you", "youre", "they", "theyre", "she", "shes", "hes", "were", "well", "thats", "from", "over", "under", "through", "after", "before", "until", "with", "how", "why", "what", "when", "where", "who", "try", "turn", "make", "clear", "straight", "negative", "affirmative", "order", "doing", "not", "are", "was", "have", "got", "more", "another", "last", "next", "both", "also", "just", "still", "here", "there", "that", "this",
        "january", "february", "march", "april", "june", "july", "august", "september", "october", "december", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let named = |k: usize| t.toks[k].cap && t.low(k).len() >= 3 && t.low(k).bytes().all(|b| b.is_ascii_lowercase()) && !OTHER.contains(&t.low(k)) && !t.is_number(k) && sm_geo::street::kind_of(t.low(k)).is_none()
        && t.low(k + 1).len() <= 3 && t.low(k + 1).bytes().all(|b| b.is_ascii_digit()) && t.toks.get(k + 1).is_some_and(|n| n.stop > 0);
    i.is_multiple_of(2) && i <= 6 && (0..=i).step_by(2).all(named)
}

/// "Ambulance 742, Bravo" is another crew than Ambulance 742. Only with three digits: elsewhere "Medic 25, Bravo" is how serious the call is.
fn second_crew(t: &Text, kind: &str, n: String, to: usize) -> (String, usize) {
    let letter = match t.low(to) { "bravo" => "B", "charlie" => "C", "delta" => "D", _ => return (n, to) };
    let crewed = matches!(kind, "ambulance" | "medic" | "als" | "engine" | "paramedic engine" | "rescue squad");
    let other = t.is_number(to + 1) || matches!(t.low(to + 1), "side" | "sector" | "division" | "level" | "shift" | "corner" | "exposure") || matches!(t.low(to + 1), "charlie" | "delta" | "alpha");
    if crewed && n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) && t.toks[to - 1].stop < 2 && !other { (n + letter, to + 1) } else { (n, to) }
}

fn at(t: &Text, i: usize) -> Option<Found> {
    let w = t.low(i);
    let next = t.low(i + 1);
    let open = t.toks[i].stop == 0;
    // "ALS708" is a paramedic's car; "ALS1" only says how much care is needed.
    let car = w.strip_prefix("als").and_then(|n| if n.is_empty() && open { unit_number(t, i + 1) } else { Some((n.to_string(), i + 1)) });
    if let Some((n, to)) = car.filter(|(n, _)| n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit())) {
        let (n, to) = second_crew(t, "als", n, to);
        return Some(Found { name: format!("ALS {n}"), from: i, to });
    }
    // "3 Adam 12", "1-Charles-34"
    if t.is_number(i) && open && w.len() <= 5 && LETTERS.contains(&next) && let Some((n, to)) = unit_number(t, i + 2).filter(|_| t.toks[i + 1].stop == 0) {
        let (lead, _) = t.number(i, 2)?;
        return Some(Found { name: format!("{lead} {} {n}", title(next)), from: i, to });
    }
    if open && let Some((a, b)) = COMPOUND.iter().find(|(a, b)| *a == w && *b == next) {
        let name = title(&format!("{a} {b}"));
        if t.toks[i + 1].stop < 2 && let Some((n, to)) = unit_number(t, i + 2) {
            let (n, to) = second_crew(t, &format!("{a} {b}"), n, to);
            return Some(Found { name: format!("{name} {n}"), from: i, to });
        }
    }
    let single = w.strip_suffix('s').filter(|s| TYPES.contains(s) && *s != "charle").unwrap_or(w);
    // "Paramedic Ambulance, 841, respond": a pause, but nothing else has three digits and stands alone after such a word.
    let apart = t.toks[i].stop == 1 && matches!(w, "ambulance" | "engine" | "medic" | "truck" | "squad" | "chief") && next.len() == 3 && next.bytes().all(|b| b.is_ascii_digit()) && t.toks.get(i + 1).is_some_and(|n| n.stop > 0);
    if !(TYPES.contains(&single) || LETTERS.contains(&w) || own_callsign(t, i)) || !(open || apart) {
        return None;
    }
    // "Adam 12 alpha"? the letter is rare; "Tom David 3" is a two-letter callsign.
    if LETTERS.contains(&w) && LETTERS.contains(&next) && t.toks[i + 1].stop == 0 && let Some((n, to)) = unit_number(t, i + 2) {
        return Some(Found { name: format!("{} {} {n}", title(w), title(next)), from: i, to });
    }
    let (n, to) = unit_number(t, i + 1)?;
    let (n, to) = second_crew(t, single, n, to);
    // "Unit 204" after an address is an apartment; "car 2" in a crash; "delta 1" is a response level.
    let before = i.checked_sub(1).map_or("", |b| t.low(b));
    let after = if t.toks[to - 1].stop == 0 { t.low(to) } else { "" };
    if single == "unit" && i > 0 && t.toks[i - 1].stop < 2 && sm_geo::street::kind_of(before).is_some() || matches!(after, "year" | "years" | "vehicles" | "car" | "minutes" | "response" | "percent") || n.len() > 3 && LETTERS.contains(&w) && t.low(to).is_empty() && i == 0 {
        return None;
    }
    Some(Found { name: format!("{} {n}", title(single)), from: i, to })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(s: &str) -> Vec<String> {
        find(&Text::new(s)).into_iter().map(|f| f.name).collect()
    }

    #[test]
    fn units_as_spoken() {
        for (said, want) in [
            ("Engine 74, Medic 25, respond to 8630 Fenton Street", vec!["Engine 74", "Medic 25"]),
            ("engine seven sixteen and paramedic engine seven one six", vec!["Engine 716", "Paramedic Engine 716"]),
            ("Charles 34 show me clear", vec!["Charles 34"]),
            ("3 Adam 12, 3-Adam-12 see the man", vec!["3 Adam 12", "3 Adam 12"]),
            ("Engines 74 and 81, Truck 12", vec!["Engine 74", "Engine 81", "Truck 12"]),
            ("Rescue Squad 742 and Battalion Chief 704", vec!["Rescue Squad 742", "Battalion Chief 704"]),
            ("Medic 25 8630 Fenton Street", vec!["Medic 25"]),
            ("Medic 7-4-1 responding", vec!["Medic 741"]),
            ("Tom David three on scene", vec!["Tom David 3"]),
            ("a 45 year old male, unit block of Main", vec![]),
            ("8630 Fenton Street unit 204", vec![]),
            ("Fox 31, Fox 34, respond to Main Street", vec!["Fox 31", "Fox 34"]),
            ("EMS 2, copy", vec!["EMS 2"]),
            ("You're 25, copy", vec![]),
            ("How 16.", vec![]),
            ("June 4, copy.", vec![]),
            ("Exit 31, the ramp", vec![]),
            ("3380 S.W. B. Hartford, Unit 214, Building A, Cross St. Tillery Court", vec![]),
            ("6100 Hartford Road, 4E, Unit 4124", vec![]),
            ("15607 Hartford, Unit 304. Call the office", vec![]),
            ("Adam 3, 3906 Hartford Drive, in Unit 402", vec!["Adam 3"]),
            ("The caller in unit 207 heard it", vec![]),
            ("Hold all units 10-7", vec![]),
            ("Unit 102, Unit 102", vec!["Unit 102", "Unit 102"]),
            ("Medic 715, Unit 12 go ahead", vec!["Medic 715", "Unit 12"]),
            ("I think Hartford Unit 110 is on the call", vec!["Unit 110"]),
            ("4200 Hartford, Unit 5 responding", vec!["Unit 5"]),
            ("Mike is at the station", vec![]),
            ("Baker 9, on a white Kia, George Henry 0317, and Henry 12 is with me", vec!["Baker 9", "Henry 12"]),
            ("Tag on a black, let's see, x ray William Frank 4418", vec![]),
            ("Ambulance 703, Bravo, Response 7, Alpha 1, Box Air 321", vec!["Ambulance 703B"]),
            ("chest pain, ALS1, ALS708, Ambulance 708, Bravo, respond", vec!["ALS 708", "Ambulance 708B"]),
            ("Engine 723, nothing evident, Alpha Bravo Charlie. Engine 723, Bravo side", vec!["Engine 723", "Engine 723"]),
            ("Engine 735, proceed 7-Alpha-1-5-3", vec!["Engine 735"]),
            ("Engine 5, switch to Tac 2", vec!["Engine 5"]),
            ("Ambulance 742, Rescue Squad 742, Bravo Responding.", vec!["Ambulance 742", "Rescue Squad 742B"]),
            ("Rescue Squad 742, Bravo side of the house", vec!["Rescue Squad 742"]),
            ("Box Area 24, Ambulance 824, respond on Tac Group, H Charlie 1.", vec!["Ambulance 824"]),
            ("Paramedic Ambulance, 841, respond", vec!["Ambulance 841"]),
            ("Medic 25, 1545 Hartford Drive, Cross Street, Tillery Road, Delta 6, Box Area 4", vec!["Medic 25"]),
            ("Charlie 11 and Delta 6, meet at the cross street", vec!["Charlie 11", "Delta 6"]),
            ("Send an ambulance, 841 Main Street", vec![]),
            ("Ambulance 720s on scene", vec!["Ambulance 720"]),
            ("Ambulance 844, respond on Tac Group 8 ALS1.", vec!["Ambulance 844"]),
        ] {
            assert_eq!(names(said), want, "{said}");
        }
    }
}
