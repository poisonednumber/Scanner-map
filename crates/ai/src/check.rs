//! Holds the model's answer against the transcript and joins it with what the rules read.
//! The model understands context; the rules quote exactly. Neither may add an address or a unit that wasn't said.

use crate::rules;
use regex::Regex;
use serde_json::Value;
use sm_core::{CATEGORIES, Extraction, IncidentStatus, LocationMention, Priority, UnitMention, UnitStatus};
use sm_geo::street::{kind_of, dir_of};
use sm_geo::words;
use std::{collections::HashSet, sync::LazyLock};

/// The words and numbers of a transcript.
struct Said {
    text: String,
    words: HashSet<String>,
    list: Vec<String>,
    numbers: HashSet<String>,
    /// As said, without spaces: "7alpha1".
    channels: Vec<String>,
    /// All but the named units are let go.
    frees_others: bool,
    /// Help isn't needed any more.
    called_off: bool,
}

fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase().replace(['\'', '’', ','], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

impl Said {
    fn new(transcript: &str) -> Self {
        let list = tokens(transcript);
        let mut numbers = HashSet::new();
        for i in 0..list.len() {
            // Every reading that starts here: "eighty six thirty" is 80, 86 and 8630.
            for end in i + 1..=(i + 8).min(list.len()) {
                if let Some((n, used)) = words::read_number(&list[i..end]) && used == end - i {
                    numbers.insert(n);
                }
            }
            numbers.insert(list[i].trim_end_matches(|c: char| c.is_alphabetic()).to_string());
        }
        Self { text: transcript.to_string(), frees_others: rules::frees_others(transcript), called_off: rules::called_off(transcript), words: list.iter().cloned().collect(), list, numbers, channels: rules::channel_ranges(transcript).into_iter().map(|c| tokens(&transcript[c]).concat()).collect() }
    }

    /// "Tommy Hill, figure 635 at 1353" ends with the dispatcher's own number and the time: nobody lives at 635.
    fn is_reference(&self, n: &str) -> bool {
        const NAMED: &[&str] = &["reference", "ref", "figure"];
        let is_time = |w: &String| w.len() == 4 && w.parse::<u16>().is_ok_and(|t| t / 100 <= 24 && t % 100 < 60);
        let mut at = self.list.iter().enumerate().filter(|(_, w)| *w == n).map(|(i, _)| i).peekable();
        n.len() <= 3 && at.peek().is_some() && at.all(|i| {
            let before = &self.list[i.saturating_sub(2)..i];
            let named = before.iter().any(|w| NAMED.contains(&w.as_str()));
            let timed = self.list.get(i + 1).is_some_and(|w| w == "at") && self.list.get(i + 2).is_some_and(is_time);
            // "Medic 56 at 1290 Main Street": there a street follows, after the time only more numbers or nothing.
            timed && (named || self.list.get(i + 3).is_none_or(|w| w.bytes().all(|b| b.is_ascii_digit())))
        })
    }

    fn number(&self, n: &str) -> bool {
        let n = n.trim();
        !n.is_empty() && (self.numbers.contains(n) || self.words.contains(&n.to_lowercase()))
    }

    /// Every word of a name was said, apart from street types and directions, which may be written differently.
    fn name(&self, name: &str) -> bool {
        let all = tokens(name);
        let core: Vec<&String> = all.iter().filter(|w| kind_of(w).is_none() && dir_of(w).is_none()).collect();
        let checked = if core.is_empty() { all.iter().collect() } else { core };
        !checked.is_empty() && checked.iter().all(|w| self.words.contains(*w) || self.number(w) || self.list.windows(2).any(|p| format!("{}{}", p[0], p[1]) == **w))
    }
}

fn text(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::trim).filter(|s| !s.is_empty() && !matches!(s.to_lowercase().as_str(), "none" | "null" | "n/a" | "unknown")).map(str::to_string)
}

/// A name for a call the model could only put in a group.
fn general(category: &str) -> &'static str {
    match category {
        "fire" => "Fire", "medical" => "Medical call", "crash" => "Crash", "violence" => "Assault or fight", "weapon" => "Person with a weapon", "theft" => "Theft", "disturbance" => "Disturbance",
        "suspicious" => "Suspicious activity", "traffic" => "Traffic problem", "alarm" => "Alarm", "rescue" => "Rescue", "hazmat" => "Hazardous material", "pursuit" => "Pursuit", "missing" => "Missing person",
        "welfare" => "Welfare check", "animal" => "Animal call", "utility" => "Utility problem", _ => "Service call",
    }
}

/// "Cross Street East West Highway" is sometimes answered as "Street East West Highway".
fn bare_street(s: &str) -> &str {
    let Some((first, rest)) = s.split_once(' ') else { return s };
    match first.to_lowercase().as_str() {
        "cross" if rest.to_lowercase().starts_with("street ") => bare_street(rest),
        "street" | "streets" if kind_of(&tokens(rest).concat()).is_none() => rest,
        _ => s,
    }
}

/// "East of Main, Adam Boy Charles 0001, gray sedan": a licence plate, spelled the way the police do, is no part of a place.
/// What comes before it stays.
fn without_plate(name: String) -> Option<String> {
    const SPELLED: &[&str] = &["adam", "boy", "charles", "charlie", "david", "edward", "frank", "george", "henry", "ida", "john", "king", "lincoln", "mary", "nora", "ocean", "paul", "queen", "robert", "sam", "tom", "union", "victor", "william", "x", "xray", "ray", "young", "zebra"];
    const LETTERS: usize = 3;
    let words: Vec<&str> = name.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|w| tokens(w).concat()).collect();
    let run = |from: usize| low[from..].iter().take_while(|w| SPELLED.contains(&w.as_str())).collect::<Vec<_>>();
    // "X ray" is one letter in two words. "King George Edward Drive" goes on with its type.
    let start = (0..low.len()).find(|i| {
        let run = run(*i);
        run.iter().filter(|w| *w.as_str() != *"x").count() >= LETTERS && low.get(i + run.len()).is_none_or(|w| w.bytes().all(|b| b.is_ascii_digit()))
    });
    let Some(start) = start else { return Some(name) };
    let rest = words[..start].join(" ");
    (low[..start].iter().any(|w| w.bytes().any(|b| b.is_ascii_alphabetic()))).then_some(rest)
}

/// "You can place Tower 723 in service" names no Place, and "800 MHz" is no address. Nor is "hold me up on fireworks".
fn is_talk(name: &str) -> bool {
    let all = tokens(name);
    if matches!(all.iter().map(String::as_str).collect::<Vec<_>>()[..], ["fireworks" | "firework"]) {
        return true;
    }
    if matches!(all.last().map(String::as_str), Some("mhz" | "megahertz" | "khz")) {
        return true;
    }
    matches!(all.first().map(String::as_str), Some("you" | "we" | "i" | "they" | "he" | "she")) && matches!(all.get(1).map(String::as_str), Some("can" | "are" | "will" | "have" | "need" | "should" | "could" | "may" | "got" | "just"))
}

/// "University Blvd" when "University Blvd W" was said: there is an E too.
fn with_direction(street: String, said: &Said) -> String {
    let all = tokens(&street);
    if all.len() < 2 || all.iter().any(|w| dir_of(w).is_some()) || all.last().is_none_or(|w| kind_of(w).is_none()) {
        return street;
    }
    let next = said.list.windows(all.len() + 1).position(|w| w[..all.len()] == all[..]).map(|i| (&said.list[i + all.len()], said.list.get(i + all.len() + 1)));
    match next {
        Some((d, after)) if dir_of(d).is_some() && !after.is_some_and(|a| matches!(a.as_str(), "of" | "on" | "at" | "to" | "from" | "bound")) => format!("{street} {}", d.to_uppercase()),
        _ => street,
    }
}

/// "Unit Number 9" and "Unit 12" are both 12.
fn bare_unit(s: String) -> Option<String> {
    let rest: Vec<&str> = s.split_whitespace().skip_while(|w| matches!(w.to_lowercase().trim_end_matches(['.', '#']), "unit" | "number" | "no" | "apartment" | "apt" | "suite" | "room" | "")).collect();
    (!rest.is_empty()).then(|| rest.join(" "))
}

/// "On the highway between Hartford and Tillery Road": two exits of a road without its name, which may never meet each other.
fn is_stretch(m: &LocationMention, said: &Said) -> bool {
    let (Some(a), [b, ..]) = (&m.street, &m.cross_streets[..]) else { return false };
    let is_in = |name: &str, part: &[String]| tokens(name).iter().filter(|w| kind_of(w).is_none()).all(|w| part.contains(w));
    said.list.iter().enumerate().filter(|(i, w)| *w == "between" && said.list[i.saturating_sub(3)..*i].iter().any(|w| rules::FREEWAY.contains(&w.as_str())))
        .any(|(i, _)| { let ends = &said.list[i..(i + 10).min(said.list.len())]; is_in(a, ends) && is_in(b, ends) })
}

/// "1200 Sampleton fireworks": what it is about, read on from the street.
fn without_fireworks(name: String) -> String {
    match name.rsplit_once(' ') {
        Some((rest, last)) if matches!(tokens(last)[..], [ref w] if w == "fireworks" || w == "firework") => rest.trim_end_matches([',', ' ']).to_string(),
        _ => name,
    }
}

fn location(v: &Value, said: &Said) -> Option<LocationMention> {
    let mut street = text(v, "street").map(without_fireworks).map(|s| bare_street(&s).to_string()).filter(|s| said.name(s) && !is_talk(s)).and_then(without_plate).map(|s| with_direction(s, said));
    let named = text(v, "place");
    let mut place = named.clone().map(without_fireworks).filter(|s| said.name(s) && !is_talk(s)).and_then(without_plate);
    let was_longer = place.is_some() && place != named && named.is_some_and(|n| n.to_lowercase().contains("firework"));
    // "8630" at the place "Village Square Terrace" is an address.
    if street.is_none() && (was_longer || place.as_deref().and_then(|p| kind_of(tokens(p).last()?)).is_some()) && text(v, "house_number").is_some() {
        street = place.take();
    }
    let mut m = LocationMention {
        house_number: text(v, "house_number").filter(|n| said.number(n) && !said.is_reference(n)),
        cross_streets: v["cross_streets"].as_array().into_iter().flatten().filter_map(Value::as_str).flat_map(|s| s.split(" and ")).map(bare_street).filter(|s| said.name(s) && Some(*s) != street.as_deref()).take(2).map(str::to_string).collect(),
        city: text(v, "city").filter(|s| said.name(s)),
        unit: text(v, "unit").and_then(bare_unit).filter(|s| tokens(s).iter().all(|w| said.words.contains(w) || said.number(w))),
        is_block: v["block"].as_bool().unwrap_or(false) && said.words.contains("block"),
        street, place, ..Default::default()
    };
    if m.street.is_none() {
        // A number without its street is no place at all.
        m.house_number = None;
        m.street = (!m.cross_streets.is_empty()).then(|| m.cross_streets.remove(0));
    }
    // "Apartment 271 is where it's coming from": a door, of a building somebody else named.
    let is_door = |p: &str| matches!(&tokens(p)[..], [kind, rest @ ..] if matches!(kind.as_str(), "apartment" | "apt" | "unit" | "room" | "suite") && !rest.is_empty() && rest.iter().all(|w| w.len() == 1 || w.bytes().any(|b| b.is_ascii_digit())));
    if m.street.is_none() && m.place.as_deref().is_some_and(is_door) {
        return None;
    }
    if m.house_number.is_none() && m.place.is_none() && is_stretch(&m, said) {
        return None;
    }
    let number = m.house_number.clone().map(|n| n + if m.is_block { " block of " } else { " " }).unwrap_or_default();
    m.text = match (&m.street, &m.place) {
        (Some(s), _) if m.cross_streets.is_empty() => format!("{number}{s}"),
        (Some(s), _) => format!("{number}{s} and {}", m.cross_streets.join(" and ")),
        (None, Some(p)) => p.clone(),
        _ => return None,
    };
    Some(m)
}

fn units(v: &Value, said: &Said) -> Vec<UnitMention> {
    v["units"].as_array().into_iter().flatten().filter_map(|u| {
        let name = text(u, "name")?;
        // The rules' spelling, so one unit has one name; other names only if every word was said and it has a number.
        let name = rules::unit_names(&name).into_iter().next().unwrap_or(name);
        let has_number = name.bytes().any(|b| b.is_ascii_digit());
        // "Unit 304" may be a flat, and the rules know by the words around it.
        let is_door = name.starts_with("Unit ") && !rules::unit_names(&said.text).contains(&name);
        let ok = has_number && !is_door && is_unit(&name) && !rules::plates::holds(&said.text, &name) && !is_channel(&name, said) && name.len() <= 40 && tokens(&name).iter().all(|w| said.words.contains(w) || said.words.contains(&format!("{w}s")) || said.number(w) || w.bytes().all(|b| b.is_ascii_digit()) && spelled(w, said));
        let status = text(u, "status").and_then(|s| UnitStatus::parse(&s)).and_then(|s| if s == UnitStatus::EnRoute { on_the_way(said) } else { Some(s) })
            // The ones named beside "all other units can return" are those who stay.
            .filter(|s| *s != UnitStatus::Available || !said.frees_others);
        ok.then_some(UnitMention { name, status })
    }).collect()
}

/// A model takes "respond on Talk Group 8" for crews on their way. That is the dispatcher sending them.
fn on_the_way(said: &Said) -> Option<UnitStatus> {
    let any = |all: &[&str]| all.iter().any(|w| said.words.contains(*w));
    if any(&["responding", "route", "enroute", "way", "going", "heading", "headed", "coming", "rolling"]) || !any(&["respond", "proceed"]) { Some(UnitStatus::EnRoute) } else { Some(UnitStatus::Dispatched) }
}

/// A kind of unit we know, or one word and a number: departments have names of their own.
fn is_unit(name: &str) -> bool {
    const NOT: &[&str] = &["investigation", "signal", "boxer", "page", "bed", "floor", "suite", "service", "response", "respond", "responsive", "proceed", "proceeds", "box", "area", "apartment", "building", "room", "number", "route", "exit", "station", "priority", "als", "bls", "code", "case", "channel", "tac", "ops"];
    let all = tokens(name);
    let (digits, words): (Vec<&String>, Vec<&String>) = all.iter().partition(|w| w.bytes().all(|b| b.is_ascii_digit()));
    let is_other = words.len() == 1 && NOT.contains(&words[0].as_str());
    !is_other && !rules::unit_names(name).is_empty() || matches!((&digits[..], &words[..]), ([n], [w]) if n.len() <= 4 && w.len() > 2 && !NOT.contains(&w.as_str()))
}
/// "7 Alpha 1", or more of the digits read after it.
fn is_channel(name: &str, said: &Said) -> bool {
    said.channels.iter().any(|c| tokens(name).concat().starts_with(c.as_str()))
}

/// "741" said as "7 4 1" or "seven forty one".
fn spelled(n: &str, said: &Said) -> bool {
    let digits: Vec<String> = n.chars().map(String::from).collect();
    said.list.windows(digits.len()).any(|w| w == digits) || said.number(n)
}

/// "ALS1", "MLBLS routine", "Medic": the level of care or who goes, not what is wrong.
fn only_care(kind: &str) -> bool {
    let is_level = |w: &str| w.trim_end_matches(|c: char| c.is_ascii_digit()).strip_suffix("ls").is_some_and(|w| w.len() <= 3);
    tokens(kind).iter().all(|w| is_level(w) || w.bytes().all(|b| b.is_ascii_digit()) || matches!(w.as_str(), "routine" | "response" | "emergency" | "medic" | "medical" | "paramedic" | "local" | "level" | "proceeding" | "ambulance" | "engine" | "signal" | "stop" | "priority"))
}

/// "3-person BLS routine", "Injured local": the dispatcher's own line copied out, which names the kind of incident only in part.
fn is_copied(kind: &str) -> bool {
    let words = tokens(kind);
    words.iter().any(|w| matches!(w.trim_end_matches(|c: char| c.is_ascii_digit()), "als" | "bls" | "dls" | "pls" | "mlbls")) || words.last().is_some_and(|w| w == "routine" || w == "local")
}

/// "Patient Transfer" and "Patient transfer" are one kind. Letters that stand for words stay.
fn sentence_case(kind: &str) -> String {
    let small = |w: &str| if w.chars().skip(1).any(char::is_uppercase) { w.to_string() } else { w.to_lowercase() };
    let all = kind.split(' ').map(small).collect::<Vec<_>>().join(" ");
    let mut c = all.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// "Drug", "Two vehicles", "9i", "Bowl alarm": words out of the text that don't say what happened.
fn says_nothing(kind: &str) -> bool {
    const PLAIN: &[&str] = &["one", "two", "three", "four", "vehicle", "vehicles", "car", "cars", "trouble", "problem", "call", "number", "male", "female", "juvenile", "juveniles", "suspect", "person", "subject", "drug", "drugs", "light", "electric", "red", "with", "a", "an", "the"];
    const ALONE: &[&str] = &["ems", "med", "start", "step", "check", "assist", "report", "residence", "citizen", "trucking"];
    let words = tokens(kind);
    let is_garbled = words.iter().all(|w| w.len() <= 3 && w.bytes().any(|b| b.is_ascii_digit()));
    is_garbled || words.iter().all(|w| PLAIN.contains(&w.as_str())) || matches!(&words[..], [w] if ALONE.contains(&w.as_str())) || matches!(&words[..], [_, last] if last == "alarm")
}

fn call(v: &Value, said: &Said) -> Extraction {
    let category = text(v, "category").filter(|c| CATEGORIES.contains(&c.as_str()));
    // "Emergency response" says how they go there, not what happened.
    let kind = text(v, "type").filter(|t| t.len() <= 60 && !only_care(t) && !t.to_lowercase().ends_with(" response") && !t.eq_ignore_ascii_case(category.as_deref().unwrap_or("")))
        .and_then(|t| rules::usual_name(&t).map(str::to_string).or(Some(t).filter(|t| !says_nothing(t) && !is_copied(t))));
    Extraction {
        is_incident_related: true,
        is_new_dispatch: v["new_dispatch"].as_bool().unwrap_or(false) && !said.called_off,
        incident_type: kind.or_else(|| category.as_deref().map(|c| general(c).to_string())).map(|t| sentence_case(&t)),
        category,
        priority: text(v, "priority").and_then(|p| Priority::parse(&p)),
        service: None,
        locations: v["locations"].as_array().into_iter().flatten().filter_map(|l| location(l, said)).take(4).collect(),
        units: units(v, said),
        incident_status: text(v, "outcome").and_then(|s| IncidentStatus::parse(&s)),
        // A number that wasn't said gives a made-up summary away.
        summary: text(v, "summary").filter(|s| s.len() <= 300 && tokens(s).iter().filter(|w| w.bytes().all(|b| b.is_ascii_digit())).all(|n| said.number(n) || spelled(n, said))),
        channel: None, milestones: vec![], others: vec![], placement: None, by: "ai".into(), missed: false,
    }
}

/// "Engine 716" is "Paramedic Engine 716".
fn same_unit(a: &str, b: &str) -> bool {
    let (a, b) = (tokens(a), tokens(b));
    a.ends_with(&b) || b.ends_with(&a)
}

/// "Ambulance 708" for "Ambulance 708B": a model often leaves the second crew's letter out.
fn without_crew(name: &str) -> Option<&str> {
    let rest = name.strip_suffix(['B', 'C', 'D'])?;
    rest.ends_with(|c: char| c.is_ascii_digit()).then_some(rest)
}

/// "10-4, Dana" is an answer, not number 104 on Dana. A street that says it is one stays, without the number.
pub fn without_ten_four(ex: Extraction, transcript: &str) -> Extraction {
    static TEN_FOUR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b10[- ]4\b").expect("regex"));
    const READ: &str = "104";
    if !TEN_FOUR.is_match(transcript) || tokens(&TEN_FOUR.replace_all(transcript, " ")).iter().any(|w| w == READ) {
        return ex;
    }
    let place = |l: LocationMention| {
        if l.house_number.as_deref() != Some(READ) {
            return Some(l);
        }
        let is_street = l.street.as_deref().is_some_and(|s| tokens(s).last().is_some_and(|w| kind_of(w).is_some()));
        let text = [READ, "10-4", "10 4"].iter().find_map(|n| l.text.trim_start().strip_prefix(n)).map_or(l.text.as_str(), str::trim_start).to_string();
        is_street.then_some(LocationMention { house_number: None, text, ..l })
    };
    let others = ex.others.into_iter().map(|o| without_ten_four(o, transcript)).collect();
    Extraction { locations: ex.locations.into_iter().filter_map(place).collect(), others, ..ex }
}

/// "Ambulance 5, priority 3, Maple Grove": a crew on its way to a hospital, which a model takes for a call there. One that
/// says what is wrong, or gives an address, is a call.
fn is_transport(ai: &Extraction, transcript: &str) -> bool {
    static LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bpriority,? (?:one|two|three|four|[1-4])\b").expect("regex"));
    let is_general = ai.category.as_deref() == Some("medical") && ai.incident_type.as_deref().is_none_or(|t| t == general("medical"));
    is_general && LEVEL.is_match(transcript) && ai.locations.iter().all(|l| l.house_number.is_none() && l.cross_streets.is_empty())
}

/// "That is clear. 1626 Spring Road and Elm for a minor accident", said at 16:26: dispatchers end with the time, and what
/// follows it is no house number. One that is read out again, or that starts a block, is meant as an address.
/// Past midnight some go on with 2419.
pub fn without_clock(ex: Extraction, transcript: &str, local_time: &str) -> Extraction {
    const DAY: i32 = 24 * 60;
    let minutes = |h: &str, m: &str| Some((h.parse::<i32>().ok()?, m.parse::<i32>().ok()?)).filter(|(h, m)| (0..=24).contains(h) && (0..60).contains(m)).map(|(h, m)| h * 60 + m);
    let Some(now) = local_time.split_whitespace().last().and_then(|t| t.split_once(':')).and_then(|(h, m)| minutes(h, m)) else { return ex };
    let said = tokens(transcript);
    let is_clock = |n: &str| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()) && said.iter().filter(|w| *w == n).count() == 1
        && minutes(&n[..2], &n[2..]).is_some_and(|t| { let off = (t - now).rem_euclid(DAY); off.min(DAY - off) <= 2 });
    let place = |l: LocationMention| {
        let Some(n) = l.house_number.clone().filter(|n| !l.is_block && is_clock(n)) else { return Some(l) };
        let text = l.text.trim_start().strip_prefix(&n).map_or(l.text.as_str(), str::trim_start).to_string();
        Some(LocationMention { house_number: None, text, ..l }).filter(|l| l.street.is_some() || l.place.is_some() || !l.cross_streets.is_empty())
    };
    let others = ex.others.into_iter().map(|o| without_clock(o, transcript, local_time)).collect();
    Extraction { locations: ex.locations.into_iter().filter_map(place).collect(), others, ..ex }
}

/// The rules quote exactly, so theirs come first; the model fills in what they lack and adds places they missed.
fn join_places(ai: Vec<LocationMention>, r: &[LocationMention]) -> Vec<LocationMention> {
    let mut out = r.to_vec();
    for m in ai {
        if let Some(x) = out.iter_mut().find(|x| rules::same_spot(x, &m)) {
            // "Capital Beltway, 17101, Hartford Lane": the number is the other street's.
            x.house_number = x.house_number.take().or(m.house_number.filter(|n| r.iter().all(|o| o.house_number.as_ref() != Some(n))));
            x.city = x.city.take().or(m.city);
            x.unit = x.unit.take().or(m.unit);
            x.place = x.place.take().or(m.place);
            if x.cross_streets.is_empty() {
                x.cross_streets = m.cross_streets;
            }
            continue;
        }
        // The same words cut up differently are not another place.
        let known = |s: &str| r.iter().any(|x| tokens(s).iter().filter(|w| kind_of(w).is_none()).all(|w| tokens(&x.text).contains(w)));
        let new = m.street.iter().chain(&m.place).all(|s| !known(s));
        if new && (r.is_empty() || m.house_number.is_some() && r.iter().all(|x| x.house_number.is_none())) {
            out.push(m);
        }
    }
    out
}

/// One call from both readers.
fn join(ai: Extraction, r: Extraction, transcript: &str) -> Extraction {
    let to_hospital = is_transport(&ai, transcript);
    let locations = join_places(ai.locations, &r.locations);
    let mut units: Vec<UnitMention> = r.units.iter().filter(|u| !rules::is_speaker(u) || ai.units.is_empty()).cloned().collect();
    for u in ai.units {
        // "Amlon 742" to the model is the rules' Ambulance 742.
        let usual = rules::mend::crews(&u.name);
        match units.iter_mut().find(|x| same_unit(&x.name, &usual) || without_crew(&x.name).is_some_and(|n| same_unit(n, &u.name))) {
            Some(x) => x.status = x.status.or(u.status),
            // "Village Square 11" is an address to the rules but a unit to a hasty model.
            None if !locations.iter().any(|l| tokens(&u.name).iter().filter(|w| !w.bytes().all(|b| b.is_ascii_digit())).any(|w| tokens(&l.text).contains(w))) => units.push(u),
            None => {}
        }
    }
    // "Put me out at" sounds to a model like somebody who is done.
    if r.is_new_dispatch && rules::puts_self_out(transcript) {
        units.iter_mut().for_each(|u| u.status = Some(UnitStatus::OnScene));
    }
    // The model may see a dispatch the rules missed, but only one that says what and where, with nobody already reporting from it.
    let reporting = units.iter().any(|u| rules::is_speaker(u) || u.status.is_some_and(|s| s != UnitStatus::Dispatched));
    let is_new = r.is_new_dispatch || ai.is_new_dispatch && !locations.is_empty() && !reporting && !to_hospital && (ai.incident_type.is_some() || r.incident_type.is_some());
    let is_unknown = r.incident_type.as_deref() == Some(rules::UNKNOWN.name);
    // A follow-up rarely says what the incident is; a model asked anyway makes something up.
    let ai_kind = (is_new && ai.category.as_deref() != Some("other")).then_some((ai.incident_type.clone(), ai.category.clone())).filter(|k| k.0.is_some() && k.1.is_some());
    let (incident_type, category): (Option<String>, Option<String>) = if r.category.is_some() && (ai_kind.is_none() || !r.incident_type.as_deref().is_some_and(|t| t == rules::UNNAMED.name || t == rules::UNKNOWN.name)) { (r.incident_type, r.category) } else { ai_kind.unwrap_or((ai.incident_type.filter(|_| is_new), None)) };
    // Not knowing the reason says nothing about how urgent it is.
    let urgency = r.priority.filter(|_| !is_unknown || incident_type.as_deref() == Some(rules::UNKNOWN.name));
    Extraction {
        is_incident_related: true, is_new_dispatch: is_new,
        category: category.or(is_new.then(|| "other".to_string())),
        // The model's idea of urgency changes from call to call; the usual one for the kind doesn't.
        priority: urgency.or_else(|| incident_type.as_deref().and_then(rules::usual_priority)).or(r.priority).or(ai.priority),
        channel: r.channel,
        milestones: r.milestones,
        service: r.service,
        incident_status: r.incident_status.or(ai.incident_status.filter(|_| !is_new)),
        summary: ai.summary.or(r.summary), incident_type,
        locations, units, others: vec![], placement: None, by: "ai".into(), missed: false,
    }
}

pub fn merge(answer: &Value, transcript: &str, r: Extraction) -> Extraction {
    let said = Said::new(transcript);
    let mut calls: Vec<Extraction> = answer["calls"].as_array().into_iter().flatten().take(6).map(|v| call(v, &said)).collect();
    if calls.is_empty() {
        // The model sees chatter. The rules stay right about units and clear statuses, but a type found in chatter is dropped.
        let keep = r.is_new_dispatch || r.incident_status.is_some() || !r.milestones.is_empty() || r.units.iter().any(|u| u.status.is_some());
        return if keep { Extraction { by: "ai".into(), ..r } } else { Extraction { is_incident_related: false, units: r.units, locations: r.locations, by: "ai".into(), ..Default::default() } };
    }
    let mut mine: Vec<Extraction> = std::iter::once(Extraction { others: vec![], ..r.clone() }).chain(r.others.iter().cloned()).collect();
    let first = calls.remove(0);
    // Separate calls only when each has a place of its own; otherwise the model split one story in two.
    let mut seen: Vec<LocationMention> = first.locations.clone();
    let extra: Vec<Extraction> = calls.into_iter().filter(|c| {
        let ok = !c.locations.is_empty() && c.incident_type.is_some() && !c.locations.iter().any(|l| seen.iter().any(|s| rules::same_spot(s, l)));
        seen.extend(c.locations.clone());
        ok
    }).collect();
    if extra.is_empty() && mine.len() == 1 {
        return join(first, mine.remove(0), transcript);
    }
    if extra.len() + 1 < mine.len() {
        return Extraction { by: "ai".into(), ..r };
    }
    // Pair each of the model's calls with the rules' reading of the same place; units go where the model put them.
    let mut pair = |c: Extraction| {
        let i = mine.iter().position(|m| m.locations.iter().any(|a| c.locations.iter().any(|b| rules::same_spot(a, b))));
        let r = i.map(|i| mine.remove(i)).unwrap_or_default();
        let single = Extraction { locations: r.locations.into_iter().filter(|a| c.locations.iter().any(|b| rules::same_spot(a, b))).collect(), units: r.units.into_iter().filter(|u| c.units.is_empty() || c.units.iter().any(|x| same_unit(&x.name, &u.name))).collect(), ..r };
        join(c, single, transcript)
    };
    // Among calls being sent out, one with crews and nobody reporting is sent out too, whatever the model made of it.
    let sends = r.is_new_dispatch || first.is_new_dispatch;
    let extra = extra.into_iter().map(|c| {
        let sent = sends && !c.units.is_empty() && c.units.iter().all(|u| u.status.is_none_or(|s| s == UnitStatus::Dispatched));
        Extraction { is_new_dispatch: c.is_new_dispatch || sent, ..c }
    });
    let mut out = pair(first);
    out.others = extra.map(&mut pair).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExtractRequest;
    use serde_json::json;
    use sm_core::{Service, TalkgroupRole};

    fn run(t: &str, answer: Value) -> Extraction {
        let r = rules::extract(&ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, service: Service::Fire, ..Default::default() });
        merge(&answer, t, r)
    }
    fn answer(loc: Value, units: Value) -> Value {
        json!({ "calls": [{ "new_dispatch": true, "type": "chest pain", "category": "medical", "priority": "p2", "locations": loc, "units": units, "outcome": "", "summary": "Chest pain at 99 Elm Street." }] })
    }

    #[test]
    fn made_up_addresses_and_units_are_dropped() {
        let e = run("Medic 25, chest pain, 8630 Fenton Street.", answer(json!([{ "house_number": "99", "street": "Elm Street" }, { "house_number": "8650", "street": "Fenton St" }]), json!([{ "name": "Engine 74", "status": "on_scene" }, { "name": "medic 25", "status": "" }])));
        assert_eq!(e.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Medic 25"]);
        assert_eq!(e.locations.len(), 1, "{:?}", e.locations);
        assert_eq!(e.locations[0].house_number.as_deref(), Some("8630"));
        assert_eq!(e.summary.as_deref(), Some("Chest pain at 8630 Fenton Street"));
        assert!(e.is_new_dispatch);
    }

    #[test]
    fn crews_told_to_respond_are_sent_not_on_their_way() {
        let t = "Ambulance Local, 4200 Hartford Street, Cross Street, Tillery Place, sick person, Ambulance 865, respond on Talk Group 8 Alpha 1. Medic Local, 319 Fairgreen Lane, Cross Street, Marigold Road, cardiac arrest, Engine 840, respond on Talk Group 8 Charlie 1.";
        let part = |new: bool, kind: &str, n: &str, street: &str, unit: &str, status: &str| json!({ "new_dispatch": new, "type": kind, "category": "medical", "priority": "p2", "locations": [{ "house_number": n, "street": street }], "units": [{ "name": unit, "status": status }], "outcome": "", "summary": "" });
        let e = run(t, json!({ "calls": [part(true, "sick person", "4200", "Hartford Street", "Ambulance 865", "dispatched"), part(false, "cardiac arrest", "319", "Fairgreen Lane", "Engine 840", "en_route")] }));
        assert_eq!((e.others.len(), e.others[0].is_new_dispatch, e.others[0].units[0].status), (1, true, Some(UnitStatus::Dispatched)), "{e:?}");
        let e = run("Engine 840 responding to 319 Fairgreen Lane.", json!({ "calls": [part(false, "", "319", "Fairgreen Lane", "Engine 840", "en_route")] }));
        assert_eq!(e.units[0].status, Some(UnitStatus::EnRoute));
    }

    #[test]
    fn the_ai_uses_our_names_and_urgency() {
        let says = |kind: &str, category: &str| json!({"calls":[{"new_dispatch":true,"type":kind,"category":category,"priority":"p3","locations":[{"text":"4200 Hartford Drive","house_number":"4200","street":"Hartford Drive"}],"units":[{"name":"Engine 740","status":"dispatched"}]}]});
        let t = "4200 Hartford Drive, Cross Street Tillery Road, Trudge Higher, Box Area 4, Engine 740, Truck 740, respond on 7 Alpha 1.";
        let e = run(t, says("High rise fire", "fire"));
        assert_eq!((e.incident_type.as_deref(), e.priority), (Some("Structure fire"), Some(Priority::P1)));
        assert!(!is_unit("Investigation 2") && !is_unit("Boxer 812") && is_unit("Engine 740"));
        let kind = |k: &str| run("4200 Hartford Drive, Cross Street Tillery Road, Omelette, MLBLS routine, Ambulance 740, respond on 7 Alpha 1.", says(k, "medical")).incident_type;
        assert_eq!((kind("MLBLS routine").as_deref(), kind("Abdominal pain").as_deref()), (Some("Medical call"), Some("Abdominal pain")));
    }

    #[test]
    fn a_misheard_crew_is_one_unit() {
        let said = "8630 Fenton Street, diabetic, ALS1, Amlon 742, respond on 7 Alpha 1.";
        let r = rules::extract(&ExtractRequest { transcript: said.into(), service: sm_core::Service::Fire, role: sm_core::TalkgroupRole::Dispatch, ..Default::default() });
        let e = merge(&answer(json!([{ "house_number": "8630", "street": "Fenton Street" }]), json!([{ "name": "Amlon 742", "status": "dispatched" }])), said, r);
        assert_eq!(e.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Ambulance 742"]);
    }

    #[test]
    fn a_second_crew_is_one_unit() {
        let e = run("8630 Fenton Street, diabetic, ALS1, ALS708, Ambulance 708, Bravo, respond.", answer(json!([{ "house_number": "8630", "street": "Fenton Street" }]), json!([{ "name": "ALS 708", "status": "dispatched" }, { "name": "Ambulance 708", "status": "dispatched" }])));
        assert_eq!(e.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["ALS 708", "Ambulance 708B"]);
    }

    #[test]
    fn answers_keep_only_the_names() {
        let e = run("2400 East West Highway, Unit Number 9, Cross Street Sunfield Drive, injured person from a fall, Ambulance 701.", answer(json!([{ "house_number": "2400", "street": "East West Highway", "cross_streets": ["Street Sunfield Drive"], "unit": "Unit Number 9" }]), json!([])));
        assert_eq!((e.locations[0].cross_streets.join("+").as_str(), e.locations[0].unit.as_deref()), ("Sunfield Drive", Some("9")));
        let e = run("990, University Blvd W, Cross St. Dawn Avenue, ALS1, Ambulance 716.", answer(json!([{ "house_number": "990", "street": "University Blvd" }]), json!([])));
        assert_eq!(e.locations[0].street.as_deref(), Some("University Blvd W"));
        let e = run("Paramedic engine 721, Montgomery, you can place tower 723 in service.", answer(json!([{ "street": "you can place" }]), json!([])));
        assert!(e.locations.is_empty(), "{:?}", e.locations);
        let e = run("Ambulance 733 on 800 MHz, looking to talk to Suburban.", answer(json!([{ "house_number": "800", "street": "MHz" }]), json!([])));
        assert!(e.locations.is_empty(), "{:?}", e.locations);
    }

    #[test]
    fn the_dispatchers_own_number_is_no_house() {
        for (said, number, street, want) in [
            ("That is clear. Audible holdup. Tommy Hill figure 635 at 1353.", "635", "Tommy Hill", None), ("This is the best on sample laurel drive 405 at 1344", "405", "sample laurel drive", None),
            ("Fraud, Sample Court, reference number 655 at 1202. 1202 1202", "655", "Sample Court", None), ("Meet the citizen at 1200 Sample Creek Drive, reference number 913 at 1220.", "1200", "Sample Creek Drive", Some("1200")),
            ("Suspicious person, 250 Sample Wood Drive reference 292 at 1332.", "250", "Sample Wood Drive", Some("250")), ("Fall, 405 at 1344 Elm Street", "1344", "Elm Street", Some("1344")),
            ("Alarm at 635 Tommy Hill, reference 635 at 1353.", "635", "Tommy Hill", Some("635")), ("Robbery, 635 Tommy Hill at 2 stores", "635", "Tommy Hill", Some("635")),
        ] {
            let e = run(said, answer(json!([{ "house_number": number, "street": street }]), json!([])));
            assert_eq!(e.locations.iter().find_map(|l| l.house_number.as_deref()), want, "{said} {:?}", e.locations);
        }
    }

    #[test]
    fn a_weapons_disturbance_is_more_urgent_than_a_disturbance() {
        let read = |said: &str| { let e = run(said, json!({ "calls": [{ "new_dispatch": true, "type": "Disturbance", "category": "disturbance", "priority": "p3", "locations": [{ "house_number": "1200", "street": "Sample Drive" }] }] })); (e.incident_type.unwrap_or_default(), e.priority) };
        assert_eq!(read("Weapons disturbance 1200 Sample Drive reference number 12."), ("Weapons disturbance".to_string(), Some(Priority::P2)));
        assert_eq!(read("Weapons disturbance 1200 Sample Drive, boyfriend has poured gasoline all over the house."), ("Threat to start a fire".to_string(), Some(Priority::P1)));
        assert_eq!(read("Disturbance 1200 Sample Drive."), ("Disturbance".to_string(), Some(Priority::P3)));
    }

    #[test]
    fn an_answer_is_no_house_number() {
        let read = |said: &str, street: &str| without_ten_four(run(said, answer(json!([{ "house_number": "104", "street": street }]), json!([]))), said).locations.into_iter().map(|l| (l.house_number, l.text)).collect::<Vec<_>>();
        assert_eq!(read("10-4, Bertram, good night.", "Bertram"), vec![]);
        assert_eq!(read("10-4 Sample Road, I'll head over.", "Sample Road"), vec![(None, "Sample Road".to_string())]);
        assert_eq!(read("10-4, 104 Sample Road.", "Sample Road")[0].0.as_deref(), Some("104"));
        assert_eq!(read("104 Sample Road.", "Sample Road")[0].0.as_deref(), Some("104"));
    }

    #[test]
    fn a_crew_on_its_way_to_a_hospital_is_no_new_call() {
        let new = |said: &str, kind: &str, at: Value| run(said, json!({ "calls": [{ "new_dispatch": true, "type": kind, "category": "medical", "priority": "p3", "locations": [at], "units": [] }] })).is_new_dispatch;
        let (hospital, house) = (json!({ "place": "Maple Grove" }), json!({ "house_number": "1200", "street": "Sample Drive" }));
        assert!(!new("Ambulance 5, Priority 3, Maple Grove.", "Medical call", hospital.clone()));
        assert!(new("Priority 1, Maple Grove, chest pain.", "Chest pain", hospital));
        assert!(new("Priority 1 at 1200 Sample Drive.", "Medical call", house));
    }

    #[test]
    fn the_time_is_no_house_number() {
        let number = |said: &str, n: &str, clock: &str| without_clock(run(said, answer(json!([{ "house_number": n, "street": "Sample Road" }]), json!([]))), said, clock).locations.into_iter().map(|l| (l.house_number, l.text.contains(n))).collect::<Vec<_>>();
        let (gone, kept) = (vec![(None, false)], |n: &str| vec![(Some(n.to_string()), true)]);
        assert_eq!(number("That is clear. 1626 Sample Road for a minor accident.", "1626", "Tue 16:26"), gone);
        assert_eq!(number("That is clear. 1626 Sample Road for a minor accident.", "1626", "Tue 16:28"), gone);
        assert_eq!(number("Minor accident, 2359 Sample Road.", "2359", "Wed 00:01"), gone);
        assert_eq!(number("Minor accident, 2419 Sample Road.", "2419", "Wed 00:19"), gone);
        assert_eq!(number("That is clear. 1626 Sample Road for a minor accident.", "1626", "Tue 16:40"), kept("1626"));
        assert_eq!(number("That is clear. 1626 Sample Road for a minor accident.", "1626", ""), kept("1626"));
        assert_eq!(number("Engine 2, 1626 Sample Road. Engine 2, 1626 Sample Road.", "1626", "Tue 16:26")[0].0.as_deref(), Some("1626"), "read out twice");
        assert_eq!(number("Engine 2, 16260 Sample Road.", "16260", "Tue 16:26"), kept("16260"));
    }

    #[test]
    fn calling_off_help_sends_nobody() {
        let new = |said: &str| run(said, serde_json::json!({ "calls": [{ "new_dispatch": true, "type": "Wrecker request", "category": "traffic", "locations": [{ "house_number": "1200", "street": "Sample Freeway" }] }] })).is_new_dispatch;
        assert!(!new("No more wreckers, Sample Freeway. No more wreckers, 1200 Sample Freeway."));
        assert!(!new("Two truckers, no wreckers needed, 1200 Sample Freeway, no wreckers needed"));
        assert!(new("Need a wrecker at 1200 Sample Freeway."));
    }

    #[test]
    fn an_apartment_alone_is_no_place() {
        let new = |said: &str, place: &str| { let e = run(said, answer(json!([{ "place": place }]), json!([]))); (e.locations.len(), e.is_new_dispatch) };
        assert_eq!(new("Frank 29, apartment 271 is going to be where the disturbance is coming from", "apartment 271"), (0, false));
        assert_eq!(new("Disturbance at the Room Store", "Room Store").0, 1);
    }

    #[test]
    fn a_licence_plate_is_no_street() {
        let street = |said: &str, number: &str, street: &str| run(said, answer(json!([{ "house_number": number, "street": street }]), json!([]))).locations.len();
        assert_eq!(street("1300 block, adam boy charles 0001, gray sedan", "1300", "adam boy charles"), 0);
        assert_eq!(street("Station 6 at david edward frank 0002", "0002", "david edward frank"), 0);
        assert_eq!(street("Main, x ray george henry 0003, black sedan", "0003", "x ray george henry"), 0);
        assert_eq!(street("ida john king 0004, black sedan", "0004", "ida john king"), 0);
        let e = run("700 block east of main, x ray lincoln mary 0005 x ray lincoln mary 0005 black sedan", answer(json!([{ "house_number": "700", "block": true, "street": "east of main x ray lincoln mary 0005 x ray lincoln mary 0005" }]), json!([])));
        assert_eq!(e.locations[0].street.as_deref(), Some("east of main"));
        assert_eq!(street("Welfare check, 1200 King George Edward Drive", "1200", "King George Edward Drive"), 1);
        assert_eq!(street("Welfare check, 1200 King Edward Drive", "1200", "King Edward Drive"), 1);
        assert_eq!(street("Welfare check, 1200 Robert King", "1200", "Robert King"), 1);
    }

    #[test]
    fn two_exits_of_a_highway_are_no_corner() {
        let corner = |t: &str| run(t, answer(json!([{ "street": "Hartford", "cross_streets": ["Tillery Ave"] }]), json!([]))).locations.len();
        assert_eq!(corner("All units on the collision on the highway between Hartford and Tillery Ave, go in service."), 0);
        assert_eq!(corner("Crash with injuries, Hartford and Tillery Ave, Engine 740."), 1);
    }

    #[test]
    fn spoken_numbers_count_as_said() {
        let e = run("Medic seven four one, chest pain, eighty six thirty Fenton.", answer(json!([{ "house_number": "8630", "street": "Fenton" }]), json!([{ "name": "Medic 741", "status": "dispatched" }])));
        assert_eq!((e.locations[0].house_number.as_deref(), e.units.len()), (Some("8630"), 1));
    }

    #[test]
    fn a_licence_plate_is_no_unit() {
        let says = json!({ "calls": [{ "new_dispatch": false, "units": [{ "name": "frank 4418", "status": "" }, { "name": "Henry 12", "status": "" }] }] });
        let e = run("Henry 12 is out on a white Kia, Texas tag x ray william frank 4418", says);
        assert_eq!(e.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Henry 12"]);
    }

    #[test]
    fn who_is_named_beside_all_other_units_stays() {
        let says = json!({ "calls": [{ "new_dispatch": false, "units": [{ "name": "Truck 843", "status": "available" }, { "name": "Battalion Chief 882", "status": "available" }] }] });
        let of = |t: &str| run(t, says.clone()).units.iter().map(|u| u.status).collect::<Vec<_>>();
        assert_eq!(of("Holding Truck 843 and Battalion Chief 882. All other units can return in service."), [None, None]);
        assert_eq!(of("Truck 843 and Battalion Chief 882 returning in service."), [Some(UnitStatus::Available); 2]);
    }

    #[test]
    fn a_stray_word_at_the_end_makes_no_shooting_of_a_wire() {
        let says = json!({ "calls": [{ "new_dispatch": true, "type": "Shooting", "category": "weapon", "priority": "p1", "locations": [{ "house_number": "2603", "street": "Meadowlark Terrace" }], "units": [{ "name": "Engine 834", "status": "dispatched" }] }] });
        let e = run("Local alarm, 2603, Meadowlark Terrace, for low-hanging wire, Box Area 3401, Engine 834, for shooting.", says.clone());
        assert_eq!((e.incident_type.as_deref(), e.priority), (Some("Wires down"), Some(Priority::P3)));
        let e = run("Ambulance local, 2603 Meadowlark Terrace, for a shooting, Box Area 3401, Engine 834.", says);
        assert_eq!((e.incident_type.as_deref(), e.priority), (Some("Shooting"), Some(Priority::P1)));
    }

    #[test]
    fn a_misheard_way_of_responding_names_no_incident() {
        let says = json!({ "calls": [{ "new_dispatch": true, "type": "Raging Response", "category": "medical", "locations": [{ "house_number": "2603", "street": "Meadowlark Terrace" }], "units": [{ "name": "Ambulance 740", "status": "dispatched" }] }] });
        let kind = |heard: &str| run(&format!("2603 Meadowlark Terrace, Cross Street Blueberry, {heard}, ALS1, Raging Response, Ambulance 740."), says.clone()).incident_type;
        assert!(!kind("Decrease LLC").unwrap().contains("Raging"));
        assert_eq!(kind("Decreased LOC").as_deref(), Some("Decreased consciousness"));
    }

    #[test]
    fn a_copied_line_is_no_name_and_capitals_make_no_second_one() {
        let kind = |k: &str, c: &str| call(&json!({ "type": k, "category": c }), &Said::new("")).incident_type.unwrap_or_default();
        for (ai, want) in [("Secretion BLS routine", "Medical call"), ("Ambulance Local", "Medical call"), ("Injured local", "Medical call"), ("Patient Transfer", "Patient transfer"), ("CDS complaint", "CDS complaint"), ("Routine Transport", "Routine transport"), ("Abdominal Pain", "Abdominal pain"), ("Fall Evaluation Routine", "Fall"), ("Trobal Breathing", "Trouble breathing")] {
            assert_eq!(kind(ai, "medical"), want, "{ai}");
        }
    }

    #[test]
    fn words_out_of_the_text_are_no_kind_of_call() {
        for kind in ["9i", "Number one male", "Juvenile", "Two vehicles", "Trouble", "Drug", "Bowl alarm", "Red electric light", "Med", "Ems", "Start"] {
            assert!(says_nothing(kind), "{kind}");
        }
        for kind in ["Fire alarm sounding", "Male on street with no clothes on", "Wellness check", "Loud party", "Citizen assist", "Forgery"] {
            assert!(!says_nothing(kind), "{kind}");
        }
    }

    #[test]
    fn a_house_number_stays_with_its_street() {
        let mention = |n: Option<&str>, s: &str| LocationMention { house_number: n.map(str::to_string), street: Some(s.into()), text: s.into(), ..Default::default() };
        let out = join_places(vec![mention(Some("4200"), "Capital Beltway")], &[mention(None, "Capital Beltway"), mention(Some("4200"), "Hartford Lane")]);
        assert_eq!(out[0].house_number, None);
    }

    #[test]
    fn chatter_stays_chatter() {
        let e = run("Yeah I will see you at lunch, there was an accident earlier.", json!({ "calls": [] }));
        assert!(!e.is_incident_related && e.incident_type.is_none());
    }

    #[test]
    fn nonsense_answers_leave_the_rules() {
        let e = run("Medic 25, chest pain, 8630 Fenton Street.", json!({ "calls": "x" }));
        assert_eq!(e.incident_type.as_deref(), Some("Chest pain"));
    }

    #[test]
    fn an_officer_put_out_on_fireworks_is_there() {
        let said = "701 Sampleton, put me out at 1200 Elmwood for firework";
        let r = rules::extract(&crate::ExtractRequest { transcript: said.into(), role: sm_core::TalkgroupRole::Dispatch, service: sm_core::Service::Police, ..Default::default() });
        let call = json!({ "calls": [{ "new_dispatch": false, "type": "", "category": "", "priority": "p3", "locations": [{ "house_number": "1200", "street": "Elmwood" }, { "street": "firework" }], "units": [{ "name": "701 Sampleton", "status": "available" }], "outcome": "closed", "summary": "" }] });
        let e = merge(&call, said, r);
        assert_eq!((e.is_new_dispatch, e.incident_type.as_deref(), e.incident_status), (true, Some("Fireworks"), None));
        assert_eq!(e.locations.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["1200 Elmwood"]);
        assert!(e.units.iter().all(|u| u.status == Some(UnitStatus::OnScene)), "{:?}", e.units);
        // The reason, read on from the street.
        let said = "show me out 1200 sampleton fireworks";
        let place = |v: Value| location(&v, &Said::new(said)).map(|l| l.text);
        for v in [json!({ "house_number": "1200", "place": "sampleton fireworks" }), json!({ "house_number": "1200", "street": "sampleton fireworks" })] {
            assert_eq!(place(v).as_deref(), Some("1200 sampleton"));
        }
    }
}
