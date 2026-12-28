//! Whether two calls speak of the same spot.

use serde::{Deserialize, Serialize};
use sm_core::{LocationMention, Placement};

/// Points closer than this are one incident scene.
const SAME_M: f64 = 150.0;

/// What is known of a spot: the words, and the point when it could be placed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spot {
    pub number: Option<String>,
    /// Bare names, sorted: a crossing is the same either way round.
    pub streets: Vec<String>,
    pub place: Option<String>,
    pub apartment: Option<String>,
    /// The street the map suggested when it wasn't sure enough to pin: "Gloucester Road" may be Gloster Rd.
    pub guess: Option<String>,
    pub point: Option<(f64, f64)>,
    pub radius_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Same,
    Near,
    Unknown,
    Different,
}

const PLAIN: &[&str] = &[
    "street", "st", "avenue", "ave", "road", "rd", "drive", "dr", "lane", "ln", "court", "ct", "place", "pl", "boulevard", "blvd", "terrace", "ter", "circle", "cir", "way", "parkway", "pkwy", "highway", "hwy", "pike", "trail", "square", "sq",
    "north", "south", "east", "west", "n", "s", "e", "w", "northwest", "northeast", "southwest", "southeast", "nw", "ne", "sw", "se", "the", "route", "interstate", "us", "i", "md",
];

fn bare(s: &str) -> String {
    let low = s.to_lowercase().replace(['\'', '’'], "");
    let all: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let core: Vec<&str> = all.iter().copied().filter(|w| !PLAIN.contains(w)).collect();
    if core.is_empty() { all.join(" ") } else { core.join(" ") }
}

/// Equal, or one letter apart in a longer name.
fn alike(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 5 || a.len().abs_diff(b.len()) > 1 || a.iter().chain(&b).any(char::is_ascii_digit) {
        return false;
    }
    let same_start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let same_end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    same_start + same_end + 1 >= a.len().max(b.len())
}

/// One digit wrong, lost or added in a long number: "20511" for 10511, "15912" for 5912.
fn one_digit_off(a: &str, b: &str) -> bool {
    let (a, b) = if a.len() <= b.len() { (a.as_bytes(), b.as_bytes()) } else { (b.as_bytes(), a.as_bytes()) };
    if a.len() < 4 || b.len() - a.len() > 1 {
        return false;
    }
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count();
    start + end >= b.len() - 1
}

pub fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dy, dx) = ((a.0 - b.0) * 111_320.0, (a.1 - b.1) * 111_320.0 * a.0.to_radians().cos());
    dy.hypot(dx)
}

impl Spot {
    pub fn new(said: Option<&LocationMention>, pinned: Option<&Placement>) -> Self {
        let mut s = said.map(|m| {
            let mut streets: Vec<String> = m.street.iter().chain(&m.cross_streets).map(|x| bare(x)).collect();
            if m.house_number.is_some() {
                streets.truncate(1);
            }
            streets.sort();
            Self {
                number: m.house_number.as_ref().map(|n| n.chars().filter(char::is_ascii_digit).collect()), streets, place: m.place.as_deref().map(bare),
                apartment: m.unit.as_ref().map(|u| u.to_lowercase()), ..Default::default()
            }
        }).unwrap_or_default();
        if let Some(p) = pinned {
            s.point = Some((p.lat, p.lon));
            s.radius_m = p.radius_m;
        }
        s
    }

    /// Keeps the street of a placement that is only a suggestion.
    pub fn suggest(mut self, p: Option<&Placement>) -> Self {
        let street = p.and_then(|p| p.label.split(',').next()).map(|s| s.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' '));
        self.guess = street.map(bare).filter(|s| !s.is_empty());
        self
    }

    pub fn is_empty(&self) -> bool {
        self.streets.is_empty() && self.place.is_none() && self.point.is_none()
    }

    /// The same long house number, and one of the two streets was never found on the map: heard wrong, not somewhere else.
    pub fn misheard(&self, o: &Self) -> bool {
        let (Some(a), Some(b)) = (&self.number, &o.number) else { return false };
        let one_flat = match (&self.apartment, &o.apartment) { (Some(a), Some(b)) => a == b, _ => true };
        a == b && a.len() >= 4 && !a.ends_with("00") && one_flat && (self.point.is_none() || o.point.is_none())
    }

    pub fn compare(&self, o: &Self) -> Match {
        if self.is_empty() || o.is_empty() {
            return Match::Unknown;
        }
        // Two flats in one building are two calls.
        if let (Some(a), Some(b)) = (&self.apartment, &o.apartment) && a != b {
            return Match::Different;
        }
        let street = self.streets.len() == o.streets.len() && !self.streets.is_empty() && self.streets.iter().zip(&o.streets).all(|(a, b)| alike(a, b));
        let names = |s: &Self| s.streets.iter().chain(&s.guess).cloned().collect::<Vec<_>>();
        let shares = self.streets.iter().any(|a| o.streets.iter().any(|b| alike(a, b)));
        if let (Some(a), Some(b)) = (&self.number, &o.number) {
            if a == b && shares {
                return Match::Same;
            }
            // Next door on the same street is often the same event heard twice.
            let gap = a.parse::<i64>().unwrap_or(0).abs_diff(b.parse::<i64>().unwrap_or(0));
            let maybe = shares || names(self).iter().any(|a| names(o).iter().any(|b| alike(a, b)));
            return if shares && gap <= 40 || maybe && (a == b || one_digit_off(a, b)) { Match::Near } else { Match::Different };
        }
        if street && self.streets.len() > 1 && self.number.is_none() && o.number.is_none() {
            return Match::Same;
        }
        if let (Some(a), Some(b)) = (&self.place, &o.place) && alike(a, b) {
            return Match::Same;
        }
        if let (Some(a), Some(b)) = (self.point, o.point) {
            let d = metres(a, b);
            let vague = self.radius_m.max(o.radius_m);
            return if d <= SAME_M { if vague <= 400.0 { Match::Same } else { Match::Near } } else if d <= (SAME_M + vague).min(800.0) { Match::Near } else { Match::Different };
        }
        if shares { Match::Near } else { Match::Unknown }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spot(number: &str, street: &str, cross: &str) -> Spot {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Spot::new(Some(&LocationMention { house_number: some(number), street: some(street), cross_streets: some(cross).into_iter().collect(), ..Default::default() }), None)
    }

    #[test]
    fn spots() {
        for (a, b, want) in [
            (spot("8630", "Fenton Street", ""), spot("8630", "Fenton St", ""), Match::Same), (spot("8630", "Fenton Street", ""), spot("8630", "Fentin Street", "Wayne Avenue"), Match::Same),
            (spot("8630", "Fenton Street", ""), spot("8650", "Fenton Street", ""), Match::Near), (spot("8630", "Fenton Street", ""), spot("8630", "Georgia Avenue", ""), Match::Different),
            (spot("", "Georgia Avenue", "Colesville Road"), spot("", "Colesville", "Georgia"), Match::Same), (spot("", "Route 29", ""), spot("", "Route 28", ""), Match::Unknown),
            (spot("20511", "Cascade Police", ""), spot("10511", "Cascade Place", ""), Match::Different), (spot("20511", "Cascade", ""), spot("10511", "Cascade Place", ""), Match::Near),
            (Spot { guess: Some("gloster".into()), ..spot("15912", "Gloucester Road", "") }, spot("5912", "Gloster Rd", ""), Match::Near), (spot("863", "Fenton", ""), spot("963", "Fenton", ""), Match::Different),
            (spot("", "", ""), spot("8630", "Fenton", ""), Match::Unknown),
        ] {
            assert_eq!(a.compare(&b), want, "{a:?} {b:?}");
        }
    }
}
