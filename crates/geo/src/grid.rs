//! Streets that are named by how far they are from the middle of town: "200 North", "W 200 N", "County Road 450 East".
//! Most of Utah is laid out like this, and much of the country in Indiana.
//! "125 West 200 North" is number 125, on the western half of 200 North.

use crate::street::{Street, dir_of};
use crate::words;
use regex::Regex;
use sm_core::LocationMention;
use std::sync::LazyLock;

/// Below this and off the fives it's more likely a highway and which way one goes on it: "270 north and 70 west".
const FIRST_STREET: u32 = 50;
const COUNTY_STEP: u32 = 25;
const FIRST_COUNTY_ROAD: u32 = 100;

const SIDE: &str = r"(north|south|east|west|[nsew])\b\.?";
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)\b(\d{{1,5}})\s*{SIDE}\s*,?\s*(\d{{2,5}})\s*{SIDE}")).expect("regex"));
static NUMBER_AND_SIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"(?i)^\s*(\d{{1,5}})\s*{SIDE}\s*$")).expect("regex"));

fn side(w: &str) -> Option<&'static str> {
    dir_of(w).filter(|d| d.len() == 1)
}
fn is_up_down(d: &str) -> bool {
    matches!(d, "n" | "s")
}
/// Could a street be called this? `n` as said.
pub fn is_street_number(n: &str) -> bool {
    n.parse::<u32>().is_ok_and(|n| n >= FIRST_STREET && n.is_multiple_of(5))
}
/// "West" of "West 200 North": numbers on a street that runs west to east go west or east.
pub fn is_across(a: &str, b: &str) -> bool {
    side(a).zip(side(b)).is_some_and(|(a, b)| is_up_down(a) != is_up_down(b))
}

/// The street these words name. `is_map`: a name from a map, where "200 N" can't be a highway going north.
pub(crate) fn street(w: &[String], is_map: bool) -> Option<Street> {
    let (half, rest) = match w.first().and_then(|f| side(f)) { Some(d) => (d, &w[1..]), None => ("", w) };
    let county = match rest { [a, b, ..] if a == "county" && matches!(b.as_str(), "road" | "rd") || a == "co" && b == "rd" => 2, [a, ..] if a == "cr" => 1, _ => 0 };
    let rest = &rest[county..];
    let to = rest.iter().position(|x| side(x).is_some())?;
    let number = if to == 1 && rest[0].bytes().all(|b| b.is_ascii_digit()) { rest[0].clone() } else { words::read_number(&rest[..to]).filter(|(_, used)| *used == to)?.0 };
    let toward = side(&rest[to])?;
    let ends = match &rest[to + 1..] { [] => true, [k] => matches!(k.as_str(), "street" | "st"), _ => false };
    let n: u32 = number.parse().ok().filter(|n| *n > 0)?;
    let sure = !half.is_empty() && is_up_down(half) != is_up_down(toward);
    let fits = match county { 0 => half.is_empty() || sure, _ => (half.is_empty() || sure) && n >= FIRST_COUNTY_ROAD && n.is_multiple_of(COUNTY_STEP) };
    (ends && fits && (is_map || sure)).then(|| Street { core: format!("{n} {toward}"), kind: "", dir: half, route: None })
}
/// A bare "200 North" can be this street as well as a highway.
pub(crate) fn maybe(said: &str) -> Option<Street> {
    street(&words::tokens(said), true)
}
pub(crate) fn is_grid(core: &str) -> bool {
    core.as_bytes().first().is_some_and(u8::is_ascii_digit) && core.split_once(' ').is_some_and(|(_, d)| side(d).is_some())
}

/// Typed text with an address like this in it: number, street, and what is left.
pub(crate) fn typed(text: &str) -> Option<(String, String, String)> {
    let c = ADDRESS.captures(text).filter(|c| is_across(&c[2].to_lowercase(), &c[4].to_lowercase()))?;
    let whole = c.get(0)?;
    Some((c[1].into(), format!("{} {} {}", &c[2], &c[3], &c[4]), format!("{} {}", &text[..whole.start()], &text[whole.end()..])))
}

/// The side belongs to the street, but whoever wrote this down put it with the number: "125 West" on "200 North".
pub(crate) fn tidy(m: &LocationMention) -> Option<LocationMention> {
    let street = m.street.as_deref()?;
    let on = maybe(street).filter(|s| s.dir.is_empty())?;
    let n = NUMBER_AND_SIDE.captures(m.house_number.as_deref()?)?;
    let toward = on.core.rsplit(' ').next()?;
    is_across(&n[2].to_lowercase(), toward).then(|| LocationMention { house_number: Some(n[1].into()), street: Some(format!("{} {street}", &n[2])), ..m.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_street_by_its_distance_from_the_middle() {
        let p = |s: &str, is_map| street(&words::tokens(s), is_map).map(|x| (x.core, x.dir));
        let grid = |core: &str, dir: &'static str| Some((core.to_string(), dir));
        for s in ["W 200 N", "West 200 North", "west two hundred north", "West 200 North Street"] {
            assert_eq!(p(s, false), grid("200 n", "w"), "{s}");
        }
        assert_eq!(p("200 N", true), grid("200 n", ""));
        assert_eq!(p("E Co Rd 450 S", true), grid("450 s", "e"));
        // On the radio this is a highway first of all.
        assert_eq!(p("270 north", false), None);
        for s in ["N 200 N", "County Road 12 North", "16th Street N", "North Main", "Route 200 N"] {
            assert_eq!(p(s, true), None, "{s}");
        }
        assert_eq!(typed("125 West, 200 North, Tooele").map(|t| (t.0, t.1)), Some(("125".into(), "West 200 North".into())));
        assert_eq!(typed("125 W. 200 N.").map(|t| t.1), Some("W 200 N".into()));
        assert!(typed("125 North 200 North").is_none() && typed("125 West Oak").is_none());
    }
}
