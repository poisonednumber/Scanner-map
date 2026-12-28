//! Splits a location written or spoken as plain text. Used for typed searches and for mentions that arrive unsplit.

use crate::{grid, street, words};
use regex::Regex;
use sm_core::LocationMention;
use std::sync::LazyLock;

static CROSS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+(?:and|at|near|off of|off|&|/|@|cross(?:es)? (?:street|of)|crosses)\s+").expect("regex"));
static BETWEEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+between\s+(.+?)\s+and\s+(.+)$").expect("regex"));
static BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*\bblock(?:\s+of)?\b\s*").expect("regex"));

fn tidy(s: &str) -> String {
    s.trim().trim_matches([',', '.', ';']).trim().to_string()
}
fn has_kind(s: &str) -> bool {
    let w = words::tokens(s);
    w.len() > 1 && w.last().is_some_and(|l| street::kind_of(l).is_some() || street::dir_of(l).is_some()) || street::Street::parse(s).route.is_some()
}

/// Number at the start, if any: ("8630", "Fenton Street").
pub fn split_number(s: &str) -> (Option<String>, String) {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let toks: Vec<String> = parts.iter().map(|p| p.trim_matches(',').to_lowercase()).collect();
    // "16th Street" and "Route 29" start with a name, not a house number. "Second Avenue" neither.
    let mut spoken = vec![];
    let mut owner = vec![];
    for (i, t) in toks.iter().enumerate() {
        for w in words::tokens(t) {
            spoken.push(w);
            owner.push(i);
        }
    }
    let Some((n, used)) = words::read_number(&spoken) else { return (None, s.trim().into()) };
    let next = if used < owner.len() { owner[used] } else { parts.len() };
    let rest = parts[next..].join(" ");
    if rest.is_empty() || next == 0 || used < owner.len() && owner[used - 1] == next {
        return (None, s.trim().into());
    }
    // "200 North" is a street too.
    if street::dir_of(rest.to_lowercase().trim_end_matches('.')).is_some() {
        return (None, s.trim().into());
    }
    // "One Hundred Eighth Street": the number belongs to the name when only the type is left.
    if street::kind_of(&rest.to_lowercase()).is_some() && rest.split_whitespace().count() == 1 {
        return (None, s.trim().into());
    }
    (Some(n), rest)
}

pub fn mention(text: &str) -> LocationMention {
    let mut m = LocationMention { text: text.trim().into(), ..Default::default() };
    let mut rest = text.trim().to_string();
    if let Some((number, street, left)) = grid::typed(&rest) {
        m.city = left.split(',').map(tidy).find(|b| b.len() > 3 && !b.bytes().any(|c| c.is_ascii_digit()));
        (m.house_number, m.street) = (Some(number), Some(street));
        return m;
    }
    // "…, Silver Spring, MD 20910"
    let bits: Vec<String> = rest.split(',').map(tidy).filter(|b| !b.is_empty()).collect();
    if bits.len() > 1 {
        m.city = bits[1..].iter().find(|b| b.len() > 3 && !b.bytes().any(|c| c.is_ascii_digit()) && !has_kind(b)).cloned();
        rest = bits[0].clone();
    }
    if let Some(b) = BLOCK.find(&rest) {
        m.is_block = true;
        rest = format!("{} {}", &rest[..b.start()], &rest[b.end()..]).trim().to_string();
    }
    if let Some(c) = BETWEEN.captures(&rest) {
        m.cross_streets = vec![tidy(&c[1]), tidy(&c[2])];
        rest = rest[..c.get(0).map_or(0, |x| x.start())].to_string();
    } else if let Some(c) = CROSS.find(&rest) {
        m.cross_streets = vec![tidy(&rest[c.end()..])];
        rest = rest[..c.start()].to_string();
    }
    let (number, name) = split_number(&rest);
    m.house_number = number;
    let name = tidy(&name);
    if m.house_number.is_some() || !m.cross_streets.is_empty() || has_kind(&name) {
        m.street = Some(name).filter(|n| !n.is_empty());
    } else {
        m.place = Some(name).filter(|n| !n.is_empty());
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_typed_and_spoken_locations() {
        let m = mention("8630 Fenton St, Silver Spring, MD 20910");
        assert_eq!((m.house_number.as_deref(), m.street.as_deref(), m.city.as_deref()), (Some("8630"), Some("Fenton St"), Some("Silver Spring")));
        let m = mention("eighty six thirty Fenton Street");
        assert_eq!((m.house_number.as_deref(), m.street.as_deref()), (Some("8630"), Some("Fenton Street")));
        let m = mention("Georgia Avenue and Colesville Road");
        assert_eq!((m.house_number, m.street.as_deref(), m.cross_streets), (None, Some("Georgia Avenue"), vec!["Colesville Road".to_string()]));
        let m = mention("8600 block of 16th Street");
        assert!(m.is_block && m.house_number.as_deref() == Some("8600") && m.street.as_deref() == Some("16th Street"));
        assert_eq!(mention("16th Street").street.as_deref(), Some("16th Street"));
        assert_eq!(mention("Holy Cross Hospital").place.as_deref(), Some("Holy Cross Hospital"));
        assert_eq!(mention("Wayne Avenue between Fenton Street and Georgia Avenue").cross_streets.len(), 2);
    }
}
