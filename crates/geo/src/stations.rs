//! The fire and police stations of the area, each once, with the number the radio calls it by.

use crate::store::PlaceRow;
use regex::Regex;
use serde::Serialize;
use sm_core::distance_m;
use std::sync::LazyLock;

/// Closer than this, two entries are one building mapped twice; with the same number they may be further apart.
const SAME_BUILDING_M: f64 = 150.0;
const SAME_NUMBER_M: f64 = 400.0;
/// Two numbers this close together are two names for one station.
const SAME_SPOT_M: f64 = 30.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Station {
    /// "fire" | "police"
    pub kind: &'static str,
    pub name: String,
    /// "15", or "" when its name has none.
    pub number: String,
    pub address: Option<String>,
    pub lat: f64,
    pub lon: f64,
}

/// Some maps know the building only as a building.
static FIREHOUSE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:fire (?:station|department|company|house|hall)|firehouse|rescue (?:squad|station|company)|(?:ambulance|ems) station)\b").expect("firehouse pattern"));
static NO_STATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:training|academy|institute|museum|kennels?|evidence|impound|former|old (?:fire|police))\b").expect("other building pattern"));
/// In the order they count: the number after the word for a station, after its company, its district, and last one at the end.
static NUMBERS: LazyLock<Vec<Regex>> = LazyLock::new(|| [
    r"(?i)\b(?:station|sta|firehouse|fire house|hall)\.?\s*(?:company|co\.?|number|no\.?)?\s*#?\s*0*(\d{1,4})\b",
    r"(?i)\b(?:company|co|engine|squad|ladder|truck|battalion)\.?\s*(?:number|no\.?)?\s*#?\s*0*(\d{1,4})\b",
    r"(?i)\b(?:troop|barracks?)\s+([a-z]|\d{1,3})\b",
    r"(?i)\b(?:district|division|precinct|zone|area|sector)\s*(?:number|no\.?)?\s*#?\s*0*(\d{1,3}|[ivx]{1,5})\b",
    r"(?i)\b0*(\d{1,3})(?:st|nd|rd|th)\s+(?:district|division|precinct|zone|sector|ward)\b",
    r"(?:^|\s)#?0*(\d{1,4})$",
].iter().map(|s| Regex::new(s).expect("station number pattern")).collect());
const ROMAN: [&str; 13] = ["", "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII"];
/// Where a lone letter is a letter: "Troop I" isn't the first one.
const LETTERED: usize = 2;

fn number(name: &str) -> String {
    let Some((which, said)) = NUMBERS.iter().enumerate().find_map(|(i, r)| Some((i, r.captures(name)?[1].to_uppercase()))) else { return String::new() };
    match ROMAN.iter().position(|r| *r == said) { Some(n) if which != LETTERED => n.to_string(), _ => said }
}

fn kind(p: &PlaceRow) -> Option<&'static str> {
    if NO_STATION.is_match(&p.name) {
        return None;
    }
    match p.kind.as_str() {
        "fire_station" => Some("fire"),
        "police" => Some("police"),
        "building" | "ambulance_station" if FIREHOUSE.is_match(&p.name) => Some("fire"),
        _ => None,
    }
}

fn is_same(a: &Station, b: &Station) -> bool {
    let away = distance_m((a.lat, a.lon), (b.lat, b.lon));
    let alike = a.number.is_empty() || b.number.is_empty() || a.number.ends_with(&b.number) || b.number.ends_with(&a.number);
    a.kind == b.kind && (away < SAME_SPOT_M || away < SAME_BUILDING_M && alike || away < SAME_NUMBER_M && !a.number.is_empty() && a.number == b.number)
}

/// Every station once. Of several names for one, the numbered one stays, and the fuller of those.
pub(crate) fn list(places: &[PlaceRow]) -> Vec<Station> {
    let mut all: Vec<Station> = places.iter().filter_map(|p| Some(Station { kind: kind(p)?, number: number(&p.name), name: p.name.clone(), address: p.address.clone(), lat: p.at.0, lon: p.at.1 })).collect();
    all.sort_by_key(|s| (s.number.is_empty(), s.number.len(), std::cmp::Reverse(s.name.len())));
    let mut out: Vec<Station> = vec![];
    for s in all {
        match out.iter_mut().find(|x| is_same(x, &s)) {
            Some(x) => x.address = x.address.take().or(s.address),
            None => out.push(s),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::Key;

    fn row(name: &str, kind: &str, at: (f64, f64), address: Option<&str>) -> PlaceRow {
        PlaceRow { key: Key::new(name, kind), name: name.into(), kind: kind.into(), at, address: address.map(Into::into) }
    }

    #[test]
    fn numbers_as_maps_write_them() {
        for (name, want) in [
            ("Sampleton Fire Station 15", "15"), ("Sampleton Fire Station Company 20", "20"), ("Glen Fire Station No. 18", "18"), ("Station 26 - Sampleton", "26"), ("Harbor Fire Station 09", "9"), ("MCFRS Station 8", "8"),
            ("Engine Company 32", "32"), ("Rescue Squad (Rescue Company 1)", "1"), ("Hillside Fire Company 6", "6"), ("Firehouse #4", "4"), ("Fire Protection District 12 Station 3", "3"), ("Sample County 2", "2"),
            ("2nd District Police Station", "2"), ("Police Department Division VII - South", "7"), ("71st Precinct", "71"), ("State Police - Barrack N", "N"), ("State Police Troop I", "I"), ("Sampleton Police Department District 1", "1"),
            ("Sampleton Police Department", ""), ("District Heights Fire Department", ""), ("Wheatfield Rescue Squad", ""),
        ] {
            assert_eq!(number(name), want, "{name}");
        }
    }

    #[test]
    fn each_station_once() {
        let here = (40.0, -75.0);
        let list = list(&[
            row("Sampleton Volunteer Fire Department", "fire_station", here, Some("100 Example Rd")),
            row("Sampleton Fire Station 15", "fire_station", (40.0005, -75.0), None),
            row("Fire Station 815", "fire_station", (40.0005, -75.0), None),
            row("Sampleton Police Department", "police", here, None),
            row("Next Town Fire Station 7", "fire_station", (40.1, -75.0), None),
            row("Volunteer Rescue Squad Station 49", "building", (40.2, -75.0), None),
            // Nobody is sent out from these.
            row("Police Academy", "police", (40.3, -75.0), None), row("Fire Museum", "fire_station", (40.3, -75.0), None), row("Fire Station 1 Brewing", "pub", (40.3, -75.0), None),
        ]);
        let got: Vec<_> = list.iter().map(|s| (s.kind, s.number.as_str(), s.name.as_str(), s.address.as_deref())).collect();
        assert_eq!(got, [
            ("fire", "7", "Next Town Fire Station 7", None), ("fire", "49", "Volunteer Rescue Squad Station 49", None), ("fire", "15", "Sampleton Fire Station 15", Some("100 Example Rd")), ("police", "", "Sampleton Police Department", None),
        ]);
    }
}
