//! Locations as spoken: addresses, crossings, blocks, highways, named places.

use super::text::Text;
use super::units::Found;
use sm_core::LocationMention;
use sm_geo::grid;
use sm_geo::street::{dir_of, kind_of};
use sm_geo::words;

#[derive(Debug, Clone)]
pub struct Spot {
    pub mention: LocationMention,
    pub from: usize,
    pub to: usize,
    pub is_hospital: bool,
}

/// Types that are also everyday words; they need a number or a capitalised name in front.
const EVERYDAY: &[&str] = &["way", "run", "pass", "point", "court", "place", "square", "hill", "view", "gate", "green", "path", "ridge", "row", "walk", "circle", "trail", "bend", "loop", "landing", "manor", "glen", "spur", "crossing", "cove", "bypass", "plaza", "estates", "mews", "alley", "ct", "pt", "e", "s", "n", "w", "st", "ter", "sq", "terr", "pl"];
/// Never part of a street or place name.
const STOPS: &[&str] = &[
    "mhz", "khz", "megahertz", "at", "on", "the", "for", "to", "of", "and", "in", "near", "from", "a", "an", "is", "with", "by", "off", "respond", "responding", "response", "route", "scene", "block", "units", "unit", "dispatch",
    "box", "alarm", "caller", "cross", "between", "across", "behind", "against", "toward", "towards", "just", "right", "your", "my", "our", "his", "her", "their", "that", "this", "we", "im", "ill", "youre", "hes", "shes", "theyre", "be", "was", "are", "going",
    // Talk, as in "86, can you walk me through it": no street is called that.
    "you", "can", "could", "would", "should", "did", "does", "do", "dont", "didnt", "cant", "have", "has", "had", "were", "gonna", "gotta", "wanna", "please",
    "stop", "traffic", "past", "before", "after", "or", "as", "it", "its", "copy", "clear", "ok", "okay", "address", "location", "respond", "reference", "report", "fire", "crash", "accident", "hours", "again", "repeat", "show", "me", "out", "any", "every", "no", "into", "onto", "over", "under", "down", "up", "blocking", "medic", "engine", "priority", "code", "check", "en", "enroute", "arriving", "transport", "transporting", "male", "female", "year", "patient", "last", "seen", "vehicle", "one", "same", "side", "main_gate", "area", "proceed", "paramedic", "ambulance", "corner", "intersection", "northbound", "southbound", "eastbound", "westbound",
];
const PLACE_KINDS: &[&str] = &[
    "hospital", "school", "elementary", "mall", "park", "church", "library", "metro", "apartments", "hotel", "inn", "motel", "center", "centre", "university", "college", "plaza", "airport", "airpark", "stadium", "arena", "theater", "theatre", "museum", "temple", "mosque", "synagogue", "bank",
    "market", "pharmacy", "restaurant", "cafe", "gym", "clinic", "nursing", "shelter", "jail", "prison", "courthouse", "station", "garage", "marina", "lake", "campground", "cemetery", "towers", "condominiums", "village", "academy",
];
const BRANDS: &[&str] = &[
    "walmart", "target", "costco", "safeway", "giant", "kroger", "heb", "aldi", "wegmans", "publix", "cvs", "walgreens", "mcdonalds", "wendys", "starbucks", "chipotle", "wawa", "sheetz", "exxon", "shell", "chevron", "sunoco", "bp", "citgo", "texaco", "valero", "ihop", "dennys", "marriott", "hilton", "motel",
    "7eleven", "lowes", "ikea", "kohls", "macys", "popeyes", "subway", "dunkin", "kfc", "royal", "quiktrip", "buccees", "homedepot", "autozone",
];

/// "The outer loop" is a direction on a ring road, not a street.
fn is_way_round(w: &str) -> bool {
    matches!(w, "inner" | "outer")
}

fn is_stop(w: &str) -> bool {
    STOPS.contains(&w)
}

/// A street ending at its type word: index range.
fn street_ending(t: &Text, k: usize, units: &[Found]) -> Option<(usize, usize)> {
    let everyday = EVERYDAY.contains(&t.low(k));
    if t.low(k) == "loop" && k > 0 && is_way_round(t.low(k - 1)) {
        return None;
    }
    // "In the local lane": part of a road, not a road.
    if t.low(k) == "lane" && !t.toks[k].cap && k > 0 && matches!(t.low(k - 1), "local" | "express" | "left" | "right" | "middle" | "center" | "fast" | "slow" | "travel" | "turn" | "one" | "two" | "hov") {
        return None;
    }
    let mut from = k;
    while from > 0 && k - from < 4 {
        let p = &t.toks[from - 1];
        // "11015 Cross Maple Drive": right after the number it's part of the name.
        if p.low == "cross" && p.cap && p.stop == 0 && from < k && from > 1 && t.is_number(from - 2) && t.toks[from - 2].stop == 0 {
            from -= 1;
            break;
        }
        // "Rescue Local Hartford Drive": what kind of alarm it is, not a name.
        if p.low == "local" && from < k {
            break;
        }
        // "Cross St. Hartford Court": the "St." belongs to "cross".
        if matches!(p.low.as_str(), "st" | "street") && from > 1 && t.low(from - 2) == "cross" {
            break;
        }
        // "Walk-In Circle": a small word inside a name written with hyphens.
        if from > 1 && p.low.len() == 2 && is_stop(&p.low) && t.toks[from - 2].hyphen && t.toks[from - 2].cap && t.low(from - 2).bytes().all(|b| b.is_ascii_lowercase()) {
            from -= 2;
            continue;
        }
        let age = p.low == "old" && from > 1 && matches!(t.low(from - 2), "year" | "years" | "month");
        if p.stop > 0 || age || is_stop(&p.low) || units.iter().any(|u| (u.from..u.to).contains(&(from - 1))) || p.low.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        // Spoken numbers belong to the address unless they are the name ("Second Avenue" is an ordinal, not a number word).
        if words::is_number_word(&p.low) {
            break;
        }
        from -= 1;
    }
    // "16th Street" has its digits in the name; "16 Street" too.
    if from == k && k > 0 && t.toks[k - 1].stop == 0 && t.low(k - 1).bytes().all(|b| b.is_ascii_digit()) && t.low(k - 1).len() <= 3 && !everyday {
        from = k - 1;
    }
    if from == k {
        return None;
    }
    let named = (from..k).any(|i| t.toks[i].cap && dir_of(t.low(i)).is_none()) || t.src.chars().all(|c| !c.is_uppercase());
    let numbered = from > 0 && t.is_number(from - 1) && t.toks[from - 1].stop < 2;
    if everyday && !(numbered || named && t.toks[k].cap) || !named && !numbered && k - from > 2 {
        return None;
    }
    // A trailing direction: "16th Street Northwest", and "University Blvd W," when nothing follows it at once.
    let letter = matches!(t.low(k + 1), "n" | "s" | "e" | "w") && t.toks[k + 1].stop > 0;
    let to = k + 1 + usize::from(t.toks[k].stop == 0 && dir_of(t.low(k + 1)).is_some_and(|d| d.len() == 2 || matches!(t.low(k + 1), "north" | "south" | "east" | "west") || letter) && t.toks[k + 1].cap);
    Some((from, to))
}

/// "Route 29", "I-270", "Interstate 270", "US 29", "Highway 6 west", "FM 1960", "270 northbound".
/// "FM 1960 Road West" and "1200 West FM 1960" keep their side: the numbers start over on the other one.
fn route(t: &Text, i: usize) -> Option<(usize, usize)> {
    let side = |k: usize| matches!(t.low(k), "north" | "south" | "east" | "west") && t.low(k + 1) != "of";
    let after_number = i > 0 && t.is_number(i - 1) && t.toks[i - 1].stop == 0;
    if after_number && side(i) && t.toks[i].stop == 0 && t.low(i + 1) == "fm" {
        return route_alone(t, i + 1).map(|(_, to)| (i, to));
    }
    let (from, to) = route_alone(t, i)?;
    if t.toks[to - 1].stop > 0 {
        return Some((from, to));
    }
    let is_road = matches!(t.low(to), "road" | "rd") && t.toks[to].stop == 0;
    let to = if is_road && side(to + 1) { to + 2 } else if after_number && t.low(i) == "fm" && side(to) { to + 1 } else { to };
    Some((from, to))
}
fn route_alone(t: &Text, i: usize) -> Option<(usize, usize)> {
    let w = t.low(i);
    let digits = |k: usize| t.toks.get(k).filter(|x| x.low.len() <= 4 && x.low.bytes().take(1).all(|b| b.is_ascii_digit()) && !x.low.ends_with("th")).is_some();
    let glued = w.find(|c: char| c.is_ascii_digit()).filter(|p| *p > 0 && matches!(&w[..*p], "i" | "us" | "md" | "va" | "sr" | "sh" | "fm" | "rt" | "tx"));
    if glued.is_some() && w.len() < 8 {
        return Some((i, i + 1));
    }
    // "Capital Beltway": which one it is belongs to the name.
    if w == "beltway" {
        let is_named = i > 0 && { let p = &t.toks[i - 1]; p.cap && p.stop == 0 && !is_stop(&p.low) && !is_way_round(&p.low) && p.low != "loop" && !p.low.bytes().any(|b| b.is_ascii_digit()) };
        return Some((i - usize::from(is_named), i + 1));
    }
    let lead = match w {
        "route" | "rte" | "interstate" | "highway" | "hwy" | "i" | "us" | "fm" | "maryland" | "md" => 1,
        "state" | "county" if matches!(t.low(i + 1), "route" | "highway" | "road") => 2,
        "farm" if t.words(i, i + 4) == "farm to market road" => 4,
        _ if digits(i) && t.low(i + 1).ends_with("bound") && t.toks[i].stop == 0 && w.len() >= 2 => return Some((i, i + 2)),
        _ if w.ends_with("bound") && w != "bound" && digits(i + 1) && t.low(i + 1).len() >= 2 && kind_of(t.low(i + 2)).is_none() => return Some((i, i + 2)),
        _ => return None,
    };
    if t.toks[i].stop > 0 {
        return None;
    }
    if digits(i + lead) {
        return Some((i, i + lead + 1));
    }
    t.number(i + lead, 4).filter(|(n, _)| n.len() >= 2).map(|(_, to)| (i, to))
}

/// "200 North", as streets are called where they're counted from the middle of town: where it ends.
fn counted(t: &Text, i: usize) -> Option<usize> {
    let (n, to) = t.number(i, 5)?;
    (grid::is_street_number(&n) && t.toks[to - 1].stop == 0 && dir_of(t.low(to)).is_some_and(|d| d.len() == 1)).then_some(to + 1)
}
/// The street of "125 West 200 North", from its "West" on.
fn counted_address(t: &Text, i: usize) -> Option<usize> {
    let is_after_number = i > 0 && t.is_number(i - 1) && t.toks[i - 1].stop == 0 && t.toks[i].stop < 2;
    is_after_number.then(|| counted(t, i + 1)).flatten().filter(|to| grid::is_across(t.low(i), t.low(to - 1)))
}
/// "200 North and 400 West", "200 North and Center Street". By itself "270 north" is a highway and which way.
fn counted_crossing(t: &Text, i: usize, last: Option<&Way>, units: &[Found]) -> Option<usize> {
    const LEAST_DIGITS: usize = 3;
    let is_joined = |k: usize| matches!(t.low(k), "and" | "at") && t.toks[k - 1].stop < 2;
    let to = counted(t, i).filter(|_| i == 0 || !t.is_number(i - 1))?;
    let is_long = t.number(i, 5).is_some_and(|n| n.0.len() >= LEAST_DIGITS);
    let after = last.is_some_and(|w| i > 0 && w.to == i - 1 && is_joined(i - 1));
    let other = counted(t, to + 1).is_some_and(|e| grid::is_across(t.low(to - 1), t.low(e - 1)));
    let street = || (to + 2..(to + 6).min(t.toks.len())).any(|k| street_ending(t, k, units).is_some_and(|s| s.0 == to + 1));
    (is_long && (after || is_joined(to) && (other || street()))).then_some(to)
}

struct Way {
    from: usize,
    to: usize,
}

fn streets(t: &Text, units: &[Found]) -> Vec<Way> {
    let mut out: Vec<Way> = vec![];
    let mut i = 0;
    while i < t.toks.len() {
        if units.iter().any(|u| (u.from..u.to).contains(&i)) {
            i += 1;
            continue;
        }
        if let Some(to) = counted_address(t, i).or_else(|| counted_crossing(t, i, out.last(), units)) {
            out.push(Way { from: i, to });
            i = to;
            continue;
        }
        if let Some((from, to)) = route(t, i) {
            out.push(Way { from, to });
            i = to;
            continue;
        }
        if let Some(to) = mlk(t, i) {
            out.push(Way { from: i, to });
            i = to;
            continue;
        }
        // "River Road": but "Hill Road" must end at Road, so a type followed by another type waits.
        let is_kind = kind_of(t.low(i)).is_some() && !t.toks[i].hyphen && !(t.toks[i].stop == 0 && kind_of(t.low(i + 1)).is_some() && t.toks.get(i + 1).is_some_and(|n| n.cap || !EVERYDAY.contains(&n.low.as_str())));
        if is_kind && let Some((mut from, to)) = street_ending(t, i, units) {
            from = from.max(out.last().map_or(0, |o| o.to));
            if from < i {
                out.push(Way { from, to });
                i = to;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// "MLK", "MLK Junior Highway": the one street everybody calls by its letters.
fn mlk(t: &Text, i: usize) -> Option<usize> {
    if t.low(i) != "mlk" || !t.toks[i].cap {
        return None;
    }
    let next = |to: usize, is: &dyn Fn(&str) -> bool| to + usize::from(t.toks[to - 1].stop == 0 && is(t.low(to)));
    let to = next(i + 1, &|w| matches!(w, "jr" | "junior"));
    Some(next(to, &|w| kind_of(w).is_some()))
}

/// A capitalised name without a type: "8630 Fenton", "Georgia and Colesville".
fn bare_name(t: &Text, i: usize, units: &[Found]) -> Option<usize> {
    let mut to = i;
    while to < t.toks.len() && to - i < 3 {
        let k = &t.toks[to];
        if !k.cap || is_stop(&k.low) || k.low.bytes().any(|b| b.is_ascii_digit()) || units.iter().any(|u| u.from == to) || k.low.len() < 3 || words::is_number_word(&k.low) || super::types::is_word(&k.low) {
            break;
        }
        to += 1;
        if k.stop > 0 {
            break;
        }
    }
    (to > i).then_some(to)
}

fn city_after(t: &Text, i: usize, area: &str) -> Option<(String, usize)> {
    let at = i + usize::from(matches!(t.low(i), "in"));
    let to = bare_name(t, at, &[])?;
    let said = t.quote(at, to);
    let ends = t.toks[to - 1].stop > 0 || to == t.toks.len() || matches!(t.low(to), "for" | "on" | "cross" | "engine" | "medic" | "units" | "reference");
    if said.to_lowercase().split(' ').any(|w| matches!(w, "floor" | "lobby" | "building" | "hallway" | "basement" | "entrance")) {
        return None;
    }
    let known = !area.is_empty() && area.to_lowercase().contains(&said.to_lowercase());
    // Without "in", only the channel's own area is safe to call a town.
    let before_cross = i > 0 && t.toks[i - 1].stop == 1 && t.low(to) == "cross";
    (known || at > i && ends || before_cross).then_some((said, to))
}

/// Reads backwards for the number before a street: (digits, start, is block).
fn number_before(t: &Text, street: usize, units: &[Found]) -> Option<(String, usize, bool)> {
    let mut end = street;
    let mut block = false;
    if end >= 1 && t.low(end - 1) == "of" {
        end -= 1;
    }
    if end >= 1 && t.low(end - 1) == "block" {
        end -= 1;
        block = true;
    } else {
        end = street;
    }
    let mut from = end;
    // "Charlie 4 8600 block of Hartford Road": the 4 is the crew's.
    let is_crew = |k: usize| units.iter().any(|u| (u.from..u.to).contains(&k));
    while from > 0 && t.is_number(from - 1) && (from == end || t.toks[from - 1].stop == 0 && !is_crew(from - 1)) {
        from -= 1;
    }
    // Whatever is left of a longer run ("Medic 25 8630") is cut by trying shorter tails first from the left.
    while from < end {
        if let Some((n, to)) = t.number(from, 6) && to == end && n.parse::<u32>().is_ok_and(|n| n > 0) {
            let last = &t.toks[end - 1];
            return (last.stop < 2).then(|| match first_part(t, from, &n) { Some(p) if !block => (format!("{p}{n}"), from - 1, block), _ => (n, from, block) });
        }
        from += 1;
    }
    if block && t.low(end.wrapping_sub(1)) == "unit" { Some(("1".into(), end - 1, true)) } else { None }
}

/// A number read with a pause in it: "14, 520 High Rd" is 14520, "41, 16 High Rd" is 4116, and "31005, 42 Elm Ct" was corrected on the way.
fn first_part<'a>(t: &'a Text, from: usize, rest: &str) -> Option<&'a str> {
    let k = from.checked_sub(1)?;
    let part = t.low(k);
    let is_alone = t.toks[k].stop == 1 && part.bytes().all(|b| b.is_ascii_digit()) && (k == 0 || t.toks[k - 1].stop > 0 && !t.is_number(k - 1));
    (is_alone && matches!((part.len(), rest.len()), (1..=2, 3) | (2, 2) | (4..=5, 2))).then_some(part)
}

/// "14520, King, Thornwick Court": a pause in the middle of the name.
fn first_word(t: &Text, street: usize) -> Option<(String, usize)> {
    let k = street.checked_sub(2)?;
    let w = &t.toks[k + 1];
    let is_name = w.cap && w.stop == 1 && w.low.len() > 2 && !is_stop(&w.low) && !w.low.bytes().any(|b| b.is_ascii_digit()) && !super::types::is_word(&w.low) && kind_of(&w.low).is_none();
    let number = t.low(k);
    (is_name && t.toks[k].stop == 1 && number.len() >= 3 && number.bytes().all(|b| b.is_ascii_digit()) && (k == 0 || t.toks[k - 1].stop > 0)).then(|| (number.into(), k))
}

/// Where the two streets from `i` on are said again as a pair.
fn read_twice(t: &Text, ways: &[Way], i: usize, units: &[Found]) -> Option<usize> {
    const NEAR: usize = 6;
    let same = |a: &Way, b: &Way| t.words(a.from, a.to) == t.words(b.from, b.to);
    let pair = |k: usize| ways.get(k + 1).is_some_and(|b| b.from == ways[k].to && number_before(t, ways[k].from, units).is_none());
    (i + 2..ways.len()).take(NEAR).find(|j| pair(i) && pair(*j) && same(&ways[i], &ways[*j]) && same(&ways[i + 1], &ways[j + 1]) && !same(&ways[i], &ways[i + 1]))
}

pub fn find(t: &Text, units: &[Found], area: &str) -> Vec<Spot> {
    let ways = streets(t, units);
    let mut out: Vec<Spot> = vec![];
    let mut used = vec![false; ways.len()];
    let name = |from: usize, to: usize| {
        // "125 West, 200 North": the pause isn't part of the name.
        let s = if counted_address(t, from) == Some(to) { t.quote(from, to).replace([',', '.'], "") } else { t.quote(from, to) };
        s.strip_suffix("bound").filter(|_| s.contains(' ')).and_then(|x| x.rsplit_once(' ')).map_or(s.clone(), |(a, _)| a.to_string())
    };
    for (i, w) in ways.iter().enumerate() {
        if used[i] {
            continue;
        }
        used[i] = true;
        // "... for the trouble breathing. Cross of Northwest Drive."
        let lead = t.words(w.from.saturating_sub(3), w.from);
        let crosses = ["cross", "cross of", "cross street", "cross streets", "cross street of", "cross street is", "cross is", "cross st", "cross strait", "cross straight"].iter().any(|c| lead.ends_with(c));
        if crosses && let Some(s) = out.last_mut().filter(|s| s.mention.house_number.is_some() && s.mention.cross_streets.is_empty()) {
            s.mention.cross_streets.push(name(w.from, w.to));
            continue;
        }
        let mut m = LocationMention { street: Some(name(w.from, w.to)), ..Default::default() };
        let (mut from, mut to) = (w.from, w.to);
        if let Some((n, at, block)) = number_before(t, w.from, units).filter(|(_, at, _)| !units.iter().any(|u| (u.from..u.to).contains(at))) {
            m.house_number = Some(n);
            m.is_block = block;
            from = at;
        } else if let Some((n, at)) = first_word(t, w.from).filter(|(_, at)| w.to - w.from == 2 && !units.iter().any(|u| (u.from..u.to).contains(at))) {
            m.street = Some(format!("{} {}", t.quote(at + 1, at + 2), name(w.from, w.to)));
            m.house_number = Some(n);
            from = at;
        }
        // Apartment, then town, then cross streets, in the order they are read.
        if let Some((unit, end)) = apartment(t, to) {
            m.unit = Some(unit);
            to = end;
        }
        // "Hartford Road in Tillery Lane" was "and": no street is in another.
        let in_street = (to == w.to && t.low(to) == "in" && t.toks[to - 1].stop == 0 && ways.iter().any(|x| x.from == to + 1)).then_some(to + 1);
        if let Some((city, end)) = city_after(t, to, area).filter(|_| in_street.is_none()) {
            m.city = Some(city);
            to = end;
        }
        let joins = |k: usize| -> Option<usize> {
            match t.low(k) {
                "and" | "at" | "near" | "off" if t.toks[k.saturating_sub(1)].stop < 2 => Some(k + 1),
                "cross" | "crosses" | "intersecting" => Some(k + 1 + usize::from(matches!(t.low(k + 1), "of" | "street" | "streets" | "st" | "strait" | "straight")) + usize::from(matches!(t.low(k + 2), "of" | "is" | "are"))),
                "between" => Some(k + 1),
                "in" if t.words(k, k + 4) == "in the area of" => Some(k + 4),
                _ => None,
            }
        };
        // "The outer loop before Exit Road": beside a highway these say where, elsewhere they're just talk.
        let has_no_number = m.house_number.is_none();
        let is_highway = route(t, w.to - 1).or_else(|| route(t, w.from)).is_some_and(|r| r.1 == w.to) || matches!(t.low(w.to - 1), "parkway" | "pkwy" | "freeway" | "expressway" | "turnpike" | "beltway");
        let beside = |k: usize| (is_highway && matches!(t.low(k), "before" | "past" | "after") && match t.toks[k - 1].stop {
            0 => ways.iter().any(|x| x.from == k + 1) || bare_name(t, k + 1, units).is_some(),
            // "Tillery Parkway, after Marigold Road": a pause, so only a whole street name.
            1 => ways.iter().any(|x| x.from == k + 1),
            _ => false,
        }).then_some(k + 1);
        // "Northbound Tillery Parkway, Marigold Road, crash": no house stands on a highway, so the next road is where on it.
        // A lone "Beltway" is too often something else that was misheard.
        let follows = |k: usize| (is_highway && has_no_number && t.low(w.from) != "beltway" && k == w.to && t.toks[k - 1].stop == 1 && ways.iter().any(|x| x.from == k && matches!(t.toks[x.to - 1].stop, 1 | 2))).then_some(k);
        // "63rd Avenue, Hartford Road. 63rd Avenue, Hartford Road.": a crossing, read twice.
        if m.house_number.is_none() && to == w.to && let Some(j) = read_twice(t, &ways, i, units) {
            m.cross_streets.push(name(ways[i + 1].from, ways[i + 1].to));
            used[i + 1..j + 2].fill(true);
            to = ways[i + 1].to;
        }
        while let Some(next) = joins(to).or_else(|| in_street.filter(|_| to == w.to)).or_else(|| beside(to)).or_else(|| follows(to)).or_else(|| heads(t, to).then(|| joins(to + 1)).flatten()) {
            let next = next + usize::from(t.low(next) == "the");
            if let Some(j) = (0..ways.len()).find(|j| !used[*j] && ways[*j].from == next && number_before(t, ways[*j].from, units).is_none()) {
                m.cross_streets.push(name(ways[j].from, ways[j].to));
                used[j] = true;
                to = ways[j].to;
            } else if let Some(end) = bare_name(t, next, units).filter(|_| m.house_number.is_none() || t.low(to) != "and") {
                m.cross_streets.push(t.quote(next, end));
                to = end;
            } else {
                break;
            }
            if m.cross_streets.len() == 2 {
                break;
            }
        }
        // "Georgia and Colesville Road": the first street lost its type.
        if m.house_number.is_none() && m.cross_streets.is_empty() && from >= 2 && matches!(t.low(from - 1), "and" | "at") && t.toks[from - 2].stop == 0 {
            let start = (from.saturating_sub(4)..from - 1).find(|s| bare_name(t, *s, units) == Some(from - 1));
            if let Some(s) = start {
                m.cross_streets.push(t.quote(s, from - 1));
                from = s;
            }
        }
        // Exits and mile markers sharpen a highway.
        if matches!(t.low(to), "exit" | "mile") || matches!(t.low(to), "at" | "near") && matches!(t.low(to + 1), "exit" | "mile" | "marker") {
            let k = to + usize::from(matches!(t.low(to), "at" | "near")) + 1 + usize::from(t.low(to + 1) == "marker" || t.low(to + 2) == "marker");
            if let Some((_, end)) = t.number(k, 4) {
                to = end;
            }
        }
        m.text = t.quote(from, to);
        out.push(Spot { mention: m, from, to, is_hospital: false });
    }
    bare_addresses(t, units, area, &mut out);
    bare_crossings(t, units, &mut out);
    named_places(t, units, &mut out);
    out.retain(|s| s.mention.house_number.is_some() || !ends_a_stretch(t, s.from));
    out.sort_by_key(|s| s.from);
    merge_repeats(out)
}

/// Words for a big road that don't say which one it is.
pub const FREEWAY: &[&str] = &["highway", "interstate", "freeway", "expressway", "beltway", "turnpike", "tollway", "thruway", "loop"];

/// "On the highway between Hartford and Tillery Road": two exits of a road without its name, which may never meet each other.
fn ends_a_stretch(t: &Text, from: usize) -> bool {
    (from.saturating_sub(4)..from).any(|k| t.low(k) == "between" && (k.saturating_sub(3)..k).any(|w| FREEWAY.contains(&t.low(w))) && (k..from).all(|w| t.toks[w].stop == 0))
}

/// "Apartment 204", "Unit number 12", "Unit No. 3" right after an address, and where it ends.
fn apartment(t: &Text, to: usize) -> Option<(String, usize)> {
    if !matches!(t.low(to), "apartment" | "apt" | "suite" | "unit" | "room" | "number" | "lot") || t.toks.get(to + 1).is_none() {
        return None;
    }
    let worded = t.low(to + 1) == "number" || t.low(to + 1).trim_end_matches('.') == "no" && t.number(to + 2, 6).is_some();
    let at = to + 1 + usize::from(worded && t.toks.get(to + 2).is_some());
    let end = t.number(at, 6).map_or(at + 1, |n| n.1);
    Some((t.quote(at, end), end))
}

fn is_cross_street(t: &Text, k: usize) -> bool {
    t.low(k) == "cross" && matches!(t.low(k + 1), "street" | "st")
}

/// "8370, Hartford Tumane, Number 322, Cross Street": only an address is read with a cross street, however its street was misheard.
fn before_cross(t: &Text, i: usize, units: &[Found]) -> bool {
    let Some(to) = bare_name(t, i, units) else { return false };
    let to = apartment(t, to).map_or(to, |a| a.1);
    is_cross_street(t, to) && !(i.saturating_sub(4)..i).any(|k| t.low(k) == "area")
}

fn taken(spots: &[Spot], i: usize) -> bool {
    spots.iter().any(|s| (s.from..s.to).contains(&i))
}

/// "8630 Fenton for the chest pain"
fn bare_addresses(t: &Text, units: &[Found], area: &str, out: &mut Vec<Spot>) {
    for i in 1..t.toks.len() {
        if taken(out, i) || t.toks[i - 1].stop > 1 || !t.is_number(i - 1) || taken(out, i - 1) || t.toks[i - 1].low.len() == 4 && t.toks[i - 1].stop == 1 && !before_cross(t, i, units) {
            continue;
        }
        let start_of_name = if t.low(i) == "block" { i + 1 + usize::from(t.low(i + 1) == "of") } else { i };
        let Some((n, from, block)) = number_before(t, start_of_name, units) else { continue };
        // "Box Area 201, Hartford": the number is the district's.
        let is_district = from > 1 && t.low(from - 1) == "area" && t.low(from - 2) == "box";
        if n.len() < 3 || is_district || units.iter().any(|u| (u.from..u.to).contains(&(i - 1))) {
            continue;
        }
        let Some(mut to) = state_name(t, start_of_name).or_else(|| bare_name(t, start_of_name, units)) else { continue };
        let ends = t.toks[to - 1].stop > 0 || to == t.toks.len() || matches!(t.low(to), "for" | "in" | "cross" | "apartment" | "at" | "and" | "on" | "reference" | "between");
        if !ends {
            continue;
        }
        let mut m = LocationMention { text: t.quote(from, to), house_number: Some(n), street: Some(t.quote(start_of_name, to)), is_block: block, ..Default::default() };
        m.city = city_after(t, to, area).map(|c| c.0);
        if let Some((unit, end)) = apartment(t, to) {
            m.unit = Some(unit);
            to = end;
        }
        // The cross street was read as a street of its own while this one was still unknown.
        if t.low(to) == "cross" {
            let next = to + 1 + usize::from(matches!(t.low(to + 1), "of" | "street" | "st"));
            if let Some(k) = out.iter().position(|s| s.from == next && s.mention.house_number.is_none() && s.mention.street.is_some()) {
                let cross = out.remove(k).mention;
                m.cross_streets.extend(cross.street.into_iter().chain(cross.cross_streets).take(2));
            }
        }
        out.push(Spot { mention: m, from, to, is_hospital: false });
    }
}

/// "7400 WI": the speech engine shortened the street named after a state. A licence plate is read the same way.
fn state_name(t: &Text, i: usize) -> Option<usize> {
    let ends = i + 1 == t.toks.len() || t.toks.get(i)?.stop > 0 || matches!(t.low(i + 1), "for" | "cross" | "apartment" | "at" | "and" | "between");
    let is_plate = (i.saturating_sub(10)..i).any(|k| matches!(t.low(k), "tag" | "tags" | "plate" | "plates" | "registration" | "license" | "licence"));
    (ends && !is_plate && sm_geo::street::state_street(&t.quote(i, i + 1)).is_some()).then_some(i + 1)
}

/// "Hartford Avenue, southbound and Pine Road": which way, in the middle of a crossing.
fn heads(t: &Text, k: usize) -> bool {
    matches!(t.low(k), "northbound" | "southbound" | "eastbound" | "westbound") && t.toks[k - 1].stop < 2 && t.toks[k].stop < 2
}

/// "at Georgia and Colesville"
fn bare_crossings(t: &Text, units: &[Found], out: &mut Vec<Spot>) {
    for i in 1..t.toks.len() {
        if !matches!(t.low(i - 1), "at" | "on" | "to" | "of" | "near" | "intersection" | "corner") || taken(out, i) {
            continue;
        }
        let Some(mid) = bare_name(t, i, units).filter(|m| matches!(t.low(*m), "and" | "at" | "from") && t.toks[*m - 1].stop == 0) else { continue };
        let Some(to) = bare_name(t, mid + 1, units).filter(|to| !taken(out, *to - 1)) else { continue };
        let m = LocationMention { text: t.quote(i, to), street: Some(t.quote(i, mid)), cross_streets: vec![t.quote(mid + 1, to)], ..Default::default() };
        out.push(Spot { mention: m, from: i, to, is_hospital: false });
    }
}

fn named_places(t: &Text, units: &[Found], out: &mut Vec<Spot>) {
    let mut i = 0;
    while i < t.toks.len() {
        let w = t.low(i);
        let brand = BRANDS.contains(&w) && t.toks[i].cap || t.words(i, i + 2) == "home depot" || t.words(i, i + 2) == "7 eleven";
        if taken(out, i) || !(brand || PLACE_KINDS.contains(&w)) {
            i += 1;
            continue;
        }
        let mut from = i;
        let mut to = i + 1 + usize::from(brand && matches!(t.low(i + 1), "depot" | "eleven" | "farms" | "inn"));
        while from > 0 && i - from < 5 {
            let p = &t.toks[from - 1];
            let joins = matches!(p.low.as_str(), "of" | "and") && from > 1 && t.toks[from - 2].cap && !brand;
            if p.stop > 0 || taken(out, from - 1) || units.iter().any(|u| (u.from..u.to).contains(&(from - 1))) || !(p.cap && (!is_stop(&p.low) || p.low == "cross") && !p.low.bytes().all(|b| b.is_ascii_digit()) || joins) || super::types::is_word(&p.low) {
                break;
            }
            from -= 1;
        }
        // The rest of the name: "Montgomery Blair High School", "White Oak Medical Center".
        while to < t.toks.len() && t.toks[to - 1].stop == 0 && (PLACE_KINDS.contains(&t.low(to)) || t.toks[to].cap && matches!(t.low(to), "medical" | "high" | "middle" | "home" | "shopping")) {
            to += 1;
        }
        let generic = !brand && (from == i || (from..i).all(|k| matches!(t.low(k), "high" | "middle" | "medical" | "fire" | "police" | "gas" | "bus" | "elementary" | "shopping" | "parking" | "the")));
        // "Station 19" is a firehouse, usually a box area.
        if generic || w == "station" && t.is_number(to) {
            i = to;
            continue;
        }
        let text = t.quote(from, to);
        let is_hospital = ["hospital", "medical center", "trauma center"].iter().any(|h| text.to_lowercase().contains(h));
        // A place read right after the address names the same spot.
        if let Some(s) = out.iter_mut().find(|s| s.mention.place.is_none() && s.mention.street.is_some() && (s.to..s.to + 3).contains(&from) && t.toks[s.to - 1].stop < 2 && !is_hospital) {
            s.mention.place = Some(text);
        } else if let Some(s) = out.iter_mut().find(|s| s.mention.place.is_none() && s.mention.street.is_some() && matches!(t.low(to), "at" | "on") && (to + 1..to + 3).contains(&s.from) && t.toks[to - 1].stop < 2 && !is_hospital) {
            s.mention.place = Some(text);
            s.from = from;
        } else {
            out.push(Spot { mention: LocationMention { text: text.clone(), place: Some(text), ..Default::default() }, from, to, is_hospital });
        }
        i = to;
    }
}

/// Dispatchers read the address twice; the fuller reading wins.
fn merge_repeats(spots: Vec<Spot>) -> Vec<Spot> {
    let mut out: Vec<Spot> = vec![];
    for s in spots {
        match out.iter_mut().find(|o| same_spot(&o.mention, &s.mention)) {
            Some(o) => {
                let (a, b) = (&mut o.mention, s.mention);
                a.house_number = a.house_number.take().or(b.house_number);
                a.city = a.city.take().or(b.city);
                a.unit = a.unit.take().or(b.unit);
                a.place = a.place.take().or(b.place);
                if a.cross_streets.is_empty() && b.cross_streets.iter().all(|c| Some(c) != a.street.as_ref()) {
                    a.cross_streets = b.cross_streets;
                }
            }
            None => out.push(s),
        }
    }
    out
}

pub fn same_spot(a: &LocationMention, b: &LocationMention) -> bool {
    let core = |s: &Option<String>| s.as_deref().map(|s| { let p = sm_geo::street::Street::parse(s); p.route.map_or(p.core, |r| r.1) });
    let number = |m: &LocationMention| m.house_number.as_deref().and_then(words::house_number);
    match (core(&a.street), core(&b.street)) {
        (Some(x), Some(y)) => x == y && (number(a) == number(b) || number(a).is_none() || number(b).is_none()),
        (None, None) => a.place.as_deref().map(str::to_lowercase) == b.place.as_deref().map(str::to_lowercase),
        _ => false,
    }
}
