//! Whether two calls speak of the same spot.

use serde::{Deserialize, Serialize};
use sm_core::{LocationMention, Placement};

/// Points closer than this are one incident scene.
const SAME_M: f64 = 150.0;
/// A point vaguer than this doesn't say which house.
const SURE_M: f64 = 400.0;
/// Two sure points this far apart are two places, whatever they are called.
const ELSEWHERE_M: f64 = 1500.0;
/// Two points this close, both this exact, are one building.
const DOOR_M: f64 = 50.0;
/// The very same point of a big property.
const EXACT_M: f64 = 5.0;
/// House numbers this close on one street are neighbours.
const NEXT_DOOR: u64 = 40;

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
    // "Four oh five" for 4005.
    if a.len() == 3 && b.len() == 4 {
        return (1..3).any(|i| b[i] == b'0' && [&b[..i], &b[i + 1..]].concat() == a);
    }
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
                // "Unit no. 3" heard as "no" is no number at all.
                apartment: m.unit.as_ref().map(|u| u.to_lowercase()).filter(|u| u.len() == 1 || u.contains(|c: char| c.is_ascii_digit())), ..Default::default()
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
        // "531616" is 5316 with its end said twice.
        let stuttered = |long: &str, short: &str| long.len() >= 6 && long.starts_with(short) && short.ends_with(&long[short.len()..]);
        (a == b || stuttered(a, b) || stuttered(b, a)) && a.len().min(b.len()) >= 4 && !a.ends_with("00") && one_flat && (self.point.is_none() || o.point.is_none())
    }

    /// The same house number in one part of town, whatever was heard of the street.
    pub fn same_number_around(&self, o: &Self) -> bool {
        let number = self.number.as_ref().is_some_and(|n| n.len() >= 3 && !n.ends_with("00"));
        number && self.number == o.number && self.point.zip(o.point).is_some_and(|(a, b)| metres(a, b) <= ELSEWHERE_M)
    }

    /// The map found one house for both, however the words differ. Two flats somebody named are still two.
    pub fn same_door(&self, o: &Self) -> bool {
        let flats = matches!((&self.apartment, &o.apartment), (Some(a), Some(b)) if a != b);
        !flats && self.point.zip(o.point).is_some_and(|(a, b)| {
            let (apart, vague) = (metres(a, b), self.radius_m.max(o.radius_m));
            apart <= DOOR_M && vague <= DOOR_M || apart <= EXACT_M && vague <= SURE_M
        })
    }

    /// The same address with a slip in it, when it is read out a second time: "15 pound, 100" for 15100, 7811 for 7801, another flat.
    pub fn slip_of(&self, o: &Self) -> bool {
        let (Some(a), Some(b)) = (&self.number, &o.number) else { return false };
        let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
        let cut = !short.is_empty() && short.len() < long.len() && long.len() >= 4 && long.ends_with(short.as_str());
        let street = self.streets.iter().any(|x| o.streets.iter().any(|y| alike(x, y)));
        street && (cut || one_digit_off(a, b)) || self.same_building(o)
    }

    /// The same number on a street of the same name, wherever the map put each of them.
    pub fn same_words(&self, o: &Self) -> bool {
        let unplaced = |s: &Self| Self { point: None, ..s.clone() };
        self.number.is_some() && self.number == o.number && unplaced(self).compare(&unplaced(o)) == Match::Same
    }

    /// "The Tommy Hill store" and "Tommy Hill" read as a street: one name begins with all of the other, and one is a place.
    pub fn same_name(&self, o: &Self) -> bool {
        let begins = |long: &str, short: &str| short.contains(' ') && long.strip_prefix(short).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
        let either = |a: &str, b: &str| begins(a, b) || begins(b, a);
        let of = |s: &Self, o: &Self| s.place.as_deref().is_some_and(|p| o.streets.iter().chain(&o.place).any(|x| either(p, x)));
        of(self, o) || of(o, self)
    }

    /// "The structure fire on Sampleton" beside 1200 "Sample Ton" Lane: one names only the street of the other's address.
    /// Numbered roads are too long for that.
    pub fn on_its_street(&self, o: &Self) -> bool {
        const LONG: usize = 5;
        let only_street = |s: &Self| s.number.is_none() && s.place.is_none() && s.streets.len() == 1;
        let joined = |s: &str| s.replace(' ', "");
        let is_name = |s: &str| s.len() >= LONG && !s.bytes().any(|b| b.is_ascii_digit());
        let one = |a: &Self, b: &Self| only_street(a) && b.number.is_some() && b.streets.iter().any(|y| is_name(&joined(y)) && alike(&joined(&a.streets[0]), &joined(y)));
        one(self, o) || one(o, self)
    }

    /// "Eastside Sampleton, family disturbance": a beat or a part of town, until somebody takes the call and gets the address.
    /// The map may have put a pin on something of that name, which says little.
    pub fn is_area(&self) -> bool {
        self.number.is_none() && !self.is_empty() && (self.point.is_none() || self.streets.len() + usize::from(self.place.is_some()) == 1)
    }

    /// One building, whatever flat was heard.
    pub fn same_building(&self, o: &Self) -> bool {
        let whole = |s: &Self| Self { apartment: None, ..s.clone() };
        whole(self).compare(&whole(o)) == Match::Same
    }

    /// Neighbours on one street, by their numbers.
    pub fn next_door(&self, o: &Self) -> bool {
        let number = |s: &Self| s.number.as_ref().and_then(|n| n.parse::<u64>().ok());
        let near = number(self).zip(number(o)).is_some_and(|(a, b)| a.abs_diff(b) <= NEXT_DOOR);
        near && self.streets.iter().any(|a| o.streets.iter().any(|b| alike(a, b)))
    }

    pub fn compare(&self, o: &Self) -> Match {
        if self.is_empty() || o.is_empty() {
            return Match::Unknown;
        }
        // Two towns can each have a 100 Main Street, and a store has branches. A pin moved by hand (no radius) says nothing about that.
        if let (Some(a), Some(b)) = (self.point, o.point) && metres(a, b) > ELSEWHERE_M && self.radius_m.max(o.radius_m) <= SURE_M && self.radius_m.min(o.radius_m) > 0.0 {
            return Match::Different;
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
            // One of them was heard wrong, but the map knew which house was meant.
            if a == b && self.point.zip(o.point).is_some_and(|(x, y)| metres(x, y) <= SAME_M) && self.radius_m.max(o.radius_m) <= SURE_M {
                return Match::Same;
            }
            // Next door on the same street is often the same event heard twice.
            let gap = a.parse::<i64>().unwrap_or(0).abs_diff(b.parse::<i64>().unwrap_or(0));
            let maybe = shares || names(self).iter().any(|a| names(o).iter().any(|b| alike(a, b)));
            return if shares && gap <= NEXT_DOOR || maybe && (a == b || one_digit_off(a, b)) { Match::Near } else { Match::Different };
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
            return if d <= SAME_M { if vague <= SURE_M { Match::Same } else { Match::Near } } else if d <= (SAME_M + vague).min(800.0) { Match::Near } else { Match::Different };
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
            (spot("", "", ""), spot("8630", "Fenton", ""), Match::Unknown), (spot("305", "Fenton", ""), spot("3005", "Fenton", ""), Match::Near), (spot("305", "Fenton", ""), spot("3105", "Fenton", ""), Match::Different),
        ] {
            assert_eq!(a.compare(&b), want, "{a:?} {b:?}");
        }
        let (street, house) = (spot("", "Sampleton", ""), spot("1200", "Sample Ton Lane", ""));
        assert!(street.on_its_street(&house) && house.on_its_street(&street) && !house.on_its_street(&house));
        assert!(!spot("", "Oakmont", "").on_its_street(&house) && !spot("", "Sampleton", "Example Drive").on_its_street(&house) && !spot("", "1960", "").on_its_street(&spot("1200", "1960", "")));
        assert!(spot("531616", "Marigold", "").misheard(&spot("5316", "Tillery", "")), "the end of the number was said twice");
        assert!(!spot("531699", "Marigold", "").misheard(&spot("5316", "Tillery", "")) && !spot("53163", "Marigold", "").misheard(&spot("5316", "Tillery", "")));
        let at = |lat: f64| Spot { point: Some((lat, -77.0)), radius_m: 20.0, ..spot("100", "Main Street", "") };
        assert_eq!((at(39.0).compare(&at(39.3)), at(39.0).compare(&at(39.0001))), (Match::Different, Match::Same));
    }
}
