//! Splits a street name into comparable parts, whether spoken or from a map.

use crate::{grid, sound, words};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Street {
    /// The distinguishing words: "spring cypress", "16th".
    pub core: String,
    /// Canonical short type: "rd".
    pub kind: &'static str,
    /// Compass letters before or after the name: "nw".
    pub dir: &'static str,
    /// Numbered route: class and number. Class "" is any ("Route 29", "Highway 29", a bare "29").
    pub route: Option<(&'static str, String)>,
}

const KINDS: &[(&str, &[&str])] = &[
    ("st", &["street", "st"]), ("rd", &["road", "rd"]), ("dr", &["drive", "dr"]), ("ln", &["lane", "ln"]), ("ave", &["avenue", "ave", "av"]),
    ("blvd", &["boulevard", "blvd"]), ("pkwy", &["parkway", "pkwy", "pky"]), ("hwy", &["highway", "hwy"]), ("fwy", &["freeway", "fwy"]), ("ct", &["court", "ct"]),
    ("cir", &["circle", "cir"]), ("pl", &["place", "pl"]), ("trl", &["trail", "trl"]), ("way", &["way"]), ("loop", &["loop"]), ("ter", &["terrace", "ter", "terr"]),
    ("xing", &["crossing", "xing"]), ("sq", &["square", "sq"]), ("pt", &["point", "pt"]), ("bnd", &["bend", "bnd"]), ("cv", &["cove", "cv"]), ("run", &["run"]),
    ("row", &["row"]), ("path", &["path"]), ("pass", &["pass"]), ("pike", &["pike", "pke"]), ("tpke", &["turnpike", "tpke"]), ("aly", &["alley", "aly"]),
    ("expy", &["expressway", "expy"]), ("walk", &["walk"]), ("mews", &["mews"]), ("ridge", &["ridge", "rdg"]), ("gate", &["gate"]), ("glen", &["glen", "gln"]),
    ("hl", &["hill", "hl"]), ("vw", &["view", "vw"]), ("cres", &["crescent", "cres"]), ("plz", &["plaza", "plz"]), ("mnr", &["manor", "mnr"]), ("lndg", &["landing", "lndg"]),
    ("byp", &["bypass", "byp"]), ("cswy", &["causeway", "cswy"]), ("spur", &["spur"]), ("grn", &["green", "grn"]), ("est", &["estates", "ests"]),
];
const DIRS: &[(&str, &[&str])] = &[
    ("n", &["north", "n"]), ("s", &["south", "s"]), ("e", &["east", "e"]), ("w", &["west", "w"]), ("nw", &["northwest", "nw"]), ("ne", &["northeast", "ne"]),
    ("sw", &["southwest", "sw"]), ("se", &["southeast", "se"]),
];

fn lookup(table: &'static [(&'static str, &'static [&'static str])], w: &str) -> Option<&'static str> {
    table.iter().find(|(_, forms)| forms.contains(&w)).map(|(k, _)| *k)
}
/// Canonical street type for a word, spelled out or short.
pub fn kind_of(word: &str) -> Option<&'static str> {
    lookup(KINDS, word)
}
/// The same, forgiving a misspelling of the long ones: "bullevard".
fn kind_like(word: &str) -> Option<&'static str> {
    kind_of(word).or_else(|| KINDS.iter().find(|(_, f)| word.len() >= 6 && f[0].len() >= 6 && f[0].as_bytes()[0] == word.as_bytes()[0] && sound::spelled_alike(word, f[0]) >= 0.92).map(|(k, _)| *k))
}
/// Without those that are also words, directions or street types: IN, OR, OK, ME, HI, OH, ID, CO, NE, CT.
const STATES: &[(&str, &str)] = &[
    ("AL", "Alabama"), ("AK", "Alaska"), ("AZ", "Arizona"), ("AR", "Arkansas"), ("CA", "California"), ("DE", "Delaware"), ("FL", "Florida"), ("GA", "Georgia"), ("IL", "Illinois"), ("IA", "Iowa"), ("KS", "Kansas"), ("KY", "Kentucky"), ("LA", "Louisiana"),
    ("MD", "Maryland"), ("MA", "Massachusetts"), ("MI", "Michigan"), ("MN", "Minnesota"), ("MS", "Mississippi"), ("MO", "Missouri"), ("MT", "Montana"), ("NV", "Nevada"), ("NH", "New Hampshire"), ("NJ", "New Jersey"), ("NM", "New Mexico"), ("NY", "New York"),
    ("NC", "North Carolina"), ("ND", "North Dakota"), ("PA", "Pennsylvania"), ("RI", "Rhode Island"), ("SC", "South Carolina"), ("SD", "South Dakota"), ("TN", "Tennessee"), ("TX", "Texas"), ("UT", "Utah"), ("VT", "Vermont"), ("VA", "Virginia"), ("WA", "Washington"), ("WV", "West Virginia"), ("WI", "Wisconsin"), ("WY", "Wyoming"),
];

/// "WI" and "WI Ave" for the street named after the state. Only in capitals, and with nothing but a type behind it.
pub fn state_street(said: &str) -> Option<String> {
    let mut parts = said.split_whitespace();
    let first = parts.next()?;
    let (_, name) = STATES.iter().find(|s| s.0 == first)?;
    let rest: Vec<&str> = parts.collect();
    let is_type = |w: &&str| { let w = w.to_lowercase(); let w = w.trim_end_matches('.'); kind_of(w).is_some() || dir_of(w).is_some() };
    rest.iter().all(is_type).then(|| [&[*name], &rest[..]].concat().join(" "))
}

/// A highway said by name. Nothing else is meant by it, least of all a shop called after it.
pub fn is_highway_name(said: &str) -> bool {
    let low = said.to_lowercase();
    matches!(low.split_whitespace().last(), Some("beltway" | "turnpike" | "expressway" | "freeway" | "interstate")) || Street::parse(said).route.is_some()
}

pub fn dir_of(word: &str) -> Option<&'static str> {
    lookup(DIRS, word)
}

/// "I- 270", "Interstate 270", "US Hwy 29", "Maryland Route 97", "State Rte 97", "FM 1960", "270".
fn route_of(words: &[String], bare_ok: bool) -> Option<(&'static str, String)> {
    let digits = |w: &str| {
        let d: String = w.chars().take_while(char::is_ascii_digit).collect();
        (!d.is_empty() && d.len() <= 4 && w.len() - d.len() <= 1).then(|| d.trim_start_matches('0').to_string())
    };
    let mut class: Option<&'static str> = None;
    for (i, w) in words.iter().enumerate() {
        match w.as_str() {
            "i" | "interstate" => class = Some("i"),
            "us" | "u" => class = Some("us"),
            "fm" | "rm" => class = Some("fm"),
            "farm" | "market" | "to" if words.iter().any(|w| w == "market") => class = Some("fm"),
            "co" | "county" | "cr" => class = Some("co"),
            "state" | "sr" | "sh" | "maryland" | "md" | "virginia" | "va" => class = Some("st"),
            "s" if class == Some("us") => {}
            "route" | "rte" | "rt" | "highway" | "hwy" | "road" | "rd" => class = class.or(Some("")),
            w if dir_of(w).is_some() || w == "the" || w == "old" && false => {}
            w => {
                // "i270", "us29", "md97" written together
                let split = w.find(|c: char| c.is_ascii_digit()).filter(|p| *p > 0);
                if let Some(p) = split {
                    let c = match &w[..p] { "i" => "i", "us" => "us", "md" | "va" | "sr" | "sh" | "st" => "st", "fm" => "fm", "cr" => "co", "rt" | "rte" => "", _ => return None };
                    return digits(&w[p..]).map(|d| (c, d));
                }
                let spoken = if words::is_number_word(w) { words::read_number(&words[i..]).map(|(d, _)| d) } else { digits(w) }?;
                if w.ends_with("th") || w.ends_with("st") && w.len() > 2 && w.as_bytes()[0].is_ascii_digit() {
                    return None;
                }
                let rest_ok = words[i + 1..].iter().all(|r| dir_of(r).is_some() || words::is_number_word(r) || matches!(r.as_str(), "road" | "rd" | "highway" | "hwy" | "business" | "bus"));
                return ((class.is_some() || bare_ok) && rest_ok).then(|| (class.unwrap_or(""), spoken));
            }
        }
    }
    None
}

impl Street {
    pub fn parse(name: &str) -> Self {
        let mut w = words::ordinals(words::tokens(name));
        if w.first().is_some_and(|f| f == "the") && w.len() > 1 {
            w.remove(0);
        }
        // "Northbound Tillery Parkway": the way somebody drives is no part of the road's name.
        let is_way = |x: &String| matches!(x.as_str(), "northbound" | "southbound" | "eastbound" | "westbound");
        if !w.iter().all(is_way) {
            w.retain(|x| !is_way(x));
        }
        if let Some(s) = grid::street(&w, false) {
            return s;
        }
        if let Some(route) = route_of(&w, true) {
            let dir = w.iter().rev().find_map(|x| dir_of(x)).filter(|_| w.len() > 1).unwrap_or("");
            return Self { core: String::new(), kind: "", dir: if route.0 == "us" { "" } else { dir }, route: Some(route) };
        }
        let mut dir = "";
        // A lone compass word is a name ("North Ave"), so something must be left after taking it.
        let strip_front = w.len() > 2 || w.len() == 2 && kind_of(&w[1]).is_none();
        if strip_front && let Some(d) = dir_of(&w[0]) {
            dir = d;
            w.remove(0);
        }
        if w.len() > 1 && let Some(d) = dir_of(&w[w.len() - 1]) {
            dir = d;
            w.pop();
        }
        let mut kind = "";
        if w.len() > 1 && let Some(k) = kind_like(&w[w.len() - 1]) {
            kind = k;
            w.pop();
        }
        // Said as "MLK", and mapped with and without the "Jr".
        if w[0] == "mlk" {
            w.splice(..1, ["martin", "luther", "king"].map(String::from));
        }
        if w.len() == 4 && w.starts_with(&["martin".into(), "luther".into(), "king".into()]) && matches!(w[3].as_str(), "jr" | "junior") {
            w.pop();
        }
        // "16 Street" is 16th Street.
        if !kind.is_empty() && let [only] = &mut w[..] && let Ok(n) = only.parse::<u32>() {
            *only = words::suffixed(n);
        }
        for x in &mut w {
            let full = match x.as_str() { "saint" => "st", "mt" => "mount", "ft" => "fort", "ctr" => "center", "centre" => "center", "hts" => "heights", "spg" => "spring", "crk" => "creek", _ => continue };
            *x = full.into();
        }
        Self { core: w.join(" "), kind, dir, route: None }
    }

    /// A name as a map writes it, where "200 N" is a street and no highway.
    pub fn mapped(name: &str) -> Self {
        grid::maybe(name).unwrap_or_else(|| Self::parse(name))
    }

    pub fn is_empty(&self) -> bool {
        self.core.is_empty() && self.route.is_none()
    }
}

impl Street {
    /// "Aspen Hill" can be a hill or, with its type left off, Aspen Hill Road. This is the second reading.
    fn without_kind(&self, said: &str) -> Option<Self> {
        let last = words::tokens(said).pop().filter(|l| !self.kind.is_empty() && kind_of(l) == Some(self.kind) && !matches!(self.kind, "st" | "rd" | "dr" | "ave" | "ln" | "blvd" | "ct"))?;
        Some(Self { core: format!("{} {last}", self.core), kind: "", ..self.clone() })
    }
}

/// A name ready for repeated comparison.
#[derive(Debug, Clone)]
pub struct Name {
    pub street: Street,
    pub sound: Vec<u8>,
}
impl Name {
    /// Every way to read what was said.
    pub fn readings(said: &str) -> Vec<Self> {
        let first = Self::new(said);
        let second = first.street.without_kind(said).map(|street| Self { sound: sound::encode(&street.core), street });
        let third = grid::maybe(said).filter(|_| first.street.route.is_some()).map(|street| Self { sound: vec![], street });
        std::iter::once(first).chain(second).chain(third).collect()
    }
    /// "East Fern Avenue" as one word: Eastfern.
    pub fn glued(said: &str) -> Option<Self> {
        let w = words::tokens(said);
        matches!(w.first()?.as_str(), "north" | "south" | "east" | "west").then_some(())?;
        (w.len() > 2 || kind_of(w.get(1)?).is_none()).then(|| Self::new(&format!("{}{}", w[0], w[1..].join(" "))))
    }
    pub fn mapped(name: &str) -> Self {
        Self::of(Street::mapped(name))
    }
    pub fn new(name: &str) -> Self {
        Self::of(Street::parse(name))
    }
    fn of(street: Street) -> Self {
        // 200 North sounds like 200 South, and is another street.
        let sound = if grid::is_grid(&street.core) { vec![] } else { sound::encode(&street.core) };
        Self { street, sound }
    }
}

/// 0..1: is `real` the street that was said? The type and direction are judged separately.
pub fn likeness(said: &Name, real: &Name) -> f32 {
    match (&said.street.route, &real.street.route) {
        (Some((c1, n1)), Some((c2, n2))) => return if n1 == n2 && (c1.is_empty() || c2.is_empty() || c1 == c2) { 1.0 } else { 0.0 },
        (None, None) => {}
        _ => return 0.0,
    }
    core_likeness(&said.street.core, &said.sound, &real.street.core, &real.sound)
}

pub fn core_likeness(a: &str, sound_a: &[u8], b: &str, sound_b: &[u8]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    if a == b {
        return 1.0;
    }
    if grid::is_grid(a) || grid::is_grid(b) {
        return 0.0;
    }
    // Numbers in names are heard right or not at all: 11th is never 12th.
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    if digits(a) != digits(b) {
        return 0.0;
    }
    let (la, lb) = (sound_a.len() as f32, sound_b.len() as f32);
    if la.min(lb) / la.max(lb) < 0.55 {
        return 0.0;
    }
    let by_sound = sound::alike(sound_a, sound_b);
    if by_sound == 0.0 {
        return 0.0;
    }
    let mix = by_sound * 0.65 + sound::spelled_alike(a, b) * 0.35;
    let best = mix.max(by_sound * 0.96).min(0.985);
    // A short name has little to go on.
    if la.min(lb) < 4.0 { best - 0.06 } else { best }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_names() {
        let p = |s: &str| { let x = Street::parse(s); (x.core, x.kind, x.dir) };
        assert_eq!(p("East West Highway"), ("west".into(), "hwy", "e"));
        assert_eq!(p("Sixteenth Street Northwest"), ("16th".into(), "st", "nw"));
        assert_eq!(p("Democracy Bullevard"), ("democracy".into(), "blvd", ""));
        assert_eq!(p("16 Street"), ("16th".into(), "st", ""));
        assert_eq!(p("MLK"), ("martin luther king".into(), "", ""));
        assert_eq!(p("MLK Junior Highway"), p("Martin Luther King Jr Hwy"));
        assert_eq!(p("North Avenue"), ("north".into(), "ave", ""));
        assert_eq!(p("Blue Valley Dr"), ("blue valley".into(), "dr", ""));
        assert_eq!(p("The Parkway"), ("parkway".into(), "", ""));
        assert_eq!(p("Northbound, Tillery Valley Parkway"), p("Tillery Valley Parkway"));
        assert_eq!(p("Northbound"), ("northbound".into(), "", ""));
        for (s, want) in [("I- 270", ("i", "270")), ("Interstate 270", ("i", "270")), ("US Hwy 29", ("us", "29")), ("Route 29", ("", "29")), ("State Rte 97", ("st", "97")),
            ("Maryland 355", ("st", "355")), ("270", ("", "270")), ("FM 1960", ("fm", "1960")), ("Farm to Market Road 1960", ("fm", "1960")), ("two seventy", ("", "270")), ("270 north", ("", "270")), ("Northbound 95", ("", "95")), ("southbound I-270", ("i", "270"))] {
            let r = Street::parse(s).route;
            assert_eq!(r, Some((want.0, want.1.to_string())), "{s}");
        }
        assert_eq!(Street::parse("16th").route, None);
        assert_eq!(Street::parse("Maryland Avenue").route, None);
    }

    #[test]
    fn different_streets_are_not_alike() {
        let l = |a: &str, b: &str| likeness(&Name::new(a), &Name::new(b));
        assert!(l("Veers Mill Road", "Veirs Mill Rd") > 0.92);
        assert!(l("Tombo Parkway", "Tomball Pkwy") > 0.82, "{}", l("Tombo Parkway", "Tomball Pkwy"));
        assert!(l("Birkenridge Dr", "Woodbriar Dr") < 0.7);
        assert_eq!(l("Route 29", "US Hwy 29"), 1.0);
        assert_eq!(l("Interstate 29", "US Hwy 29"), 0.0);
        assert_eq!(l("11th St", "12th St"), 0.0);
    }
}
