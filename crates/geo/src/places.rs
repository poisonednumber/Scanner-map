//! Matching named places: schools, hospitals, shops, parks.

use crate::sound;
use crate::words;

/// Words that say what sort of place it is. A result must agree with the sort that was said.
const SORTS: &[&[&str]] = &[
    &["elementary"], &["middle", "junior"], &["high"], &["college", "university"],
    &["school", "elementary", "middle", "high", "academy", "montessori", "preschool"],
    &["hospital", "medical", "clinic", "urgent", "hospice"], &["park", "recreation", "playground", "field", "fields"],
    &["church", "chapel", "temple", "mosque", "synagogue", "cathedral", "parish", "worship", "place_of_worship"], &["library"], &["museum"],
    &["apartments", "apartment", "apts", "condominiums", "condominium", "towers"], &["hotel", "inn", "motel", "suites"], &["station", "metro"],
    &["mall", "plaza", "shopping", "center"], &["bank"], &["airport", "airpark"], &["pool", "aquatic"], &["cemetery"], &["garage", "parking"],
];
const PARKING: usize = SORTS.len() - 1;
/// Words that say little about which place is meant.
const VAGUE: &[&str] = &["healthcare", "health", "system", "memorial", "regional", "community", "lot", "house", "residence", "area", "scene", "front", "back", "side", "complex", "facility", "business", "intersection", "block", "rear", "home", "north", "south", "east", "west", "local", "main", "public"];
/// Said or left out without changing which place is meant.
const FILLER: &[&str] = &["the", "of", "and", "at", "in", "on", "a", "for", "inc", "llc", "building", "location", "store", "restaurant", "warehouse"];

fn tokens(name: &str) -> Vec<String> {
    let mut out = vec![];
    for w in words::ordinals(words::tokens(name)) {
        out.push(match w.as_str() { "saint" => "st".into(), "ctr" | "centre" => "center".into(), "mt" => "mount".into(), "hs" => "high".into(), "es" => "elementary".into(), "ms" => "middle".into(), "apts" | "apartment" => "apartments".into(), _ => w });
    }
    out
}
fn sorts(t: &[String]) -> Vec<usize> {
    (0..SORTS.len()).filter(|i| t.iter().any(|w| SORTS[*i].contains(&w.as_str()))).collect()
}

/// A spoken place name prepared for comparing with many.
pub struct Said {
    words: Vec<(String, Vec<u8>, f32)>,
    sorts: Vec<usize>,
    joined: Vec<u8>,
    pub distinctive: bool,
}

impl Said {
    pub fn new(name: &str) -> Self {
        let t = tokens(name);
        let sorts = sorts(&t);
        let words: Vec<_> = t.into_iter().filter(|w| !FILLER.contains(&w.as_str()))
            .map(|w| { let weight = weight(&w); (w.clone(), sound::encode(&w), weight) }).collect();
        let joined = sound::encode(&words.iter().map(|w| w.0.as_str()).collect::<String>());
        Self { distinctive: words.iter().any(|w| w.2 >= 1.0 && w.0.len() > 2), words, sorts, joined }
    }

    /// Every telling word that was said is in the name, spelled the same: "doctors community" for Doctors Community Hospital.
    pub fn is_within(&self, real: &Key) -> bool {
        self.words.iter().filter(|w| w.2 >= 1.0).all(|w| real.words.iter().any(|r| r.0.trim_end_matches('s') == w.0.trim_end_matches('s')))
    }

    /// 0..1: is this the place that was said?
    pub fn matches(&self, real: &Key) -> f32 {
        if self.words.is_empty() || real.words.is_empty() {
            return 0.0;
        }
        let (mut hit, mut total, mut used) = (0.0, 0.0, [false; MAX_WORDS]);
        for (w, s, weight) in &self.words {
            total += weight;
            let best = real.words.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(i, r)| (i, word_like(w, s, &r.0, &r.1))).max_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, like)) = best.filter(|b| b.1 >= 0.78) {
                used[i] = true;
                hit += weight * like;
            } else if *weight < 1.0 && real.sorts.iter().any(|x| SORTS[*x].contains(&w.as_str())) {
                // "Shady Grove Metro" for a station mapped as just "Shady Grove".
                hit += weight;
            }
        }
        if hit == 0.0 && (real.joined.len() as i32 - self.joined.len() as i32).abs() > 2 {
            return 0.0;
        }
        let extra: f32 = real.words.iter().zip(&used).filter(|(_, u)| !**u).map(|(w, _)| w.2).sum();
        // Missing a word that was said is worse than the map having more words.
        let mut score = hit / (total + extra * 0.28);
        if (real.joined.len() as i32 - self.joined.len() as i32).abs() <= 2 && real.joined.len() >= 5 {
            score = score.max(sound::alike(&self.joined, &real.joined) * 0.95);
        }
        if self.sorts.iter().any(|s| !real.sorts.contains(s)) {
            score *= 0.55;
        }
        // "Lewis Middle School" when only "Lewis Elementary" was said is another school.
        if self.sorts.iter().any(|s| *s < 3) && real.sorts.iter().any(|s| *s < 3 && !self.sorts.contains(s)) {
            score *= 0.55;
        }
        // "Hospital" means the hospital, not a doctors' building with "medical" in its name.
        if self.words.iter().any(|w| w.0 == "hospital") && !real.is_hospital {
            score *= 0.85;
        }
        // A garage or helipad named after the place isn't the place.
        if real.is_annex && !self.sorts.contains(&PARKING) {
            score *= 0.8;
        }
        score
    }
}

const MAX_WORDS: usize = 12;

/// A mapped place's name, prepared once when the index is loaded.
pub struct Key {
    words: Vec<(String, Vec<u8>, f32)>,
    sorts: Vec<usize>,
    joined: Vec<u8>,
    is_annex: bool,
    is_hospital: bool,
}
impl Key {
    pub fn new(name: &str, kind: &str) -> Self {
        let all = tokens(name);
        let words: Vec<_> = all.iter().filter(|w| !FILLER.contains(&w.as_str())).take(MAX_WORDS).map(|w| (w.clone(), sound::encode(w), weight(w))).collect();
        let joined = sound::encode(&words.iter().map(|w| w.0.as_str()).collect::<String>());
        let is_annex = matches!(kind, "parking" | "helipad" | "heliport" | "bus_station") || all.iter().any(|w| matches!(w.as_str(), "heliport" | "helipad" | "parking" | "garage"));
        let with_kind: Vec<String> = all.into_iter().chain(kind.split('_').map(str::to_string)).collect();
        Self { sorts: sorts(&with_kind), words, joined, is_annex, is_hospital: kind == "hospital" }
    }
}

fn weight(w: &str) -> f32 {
    if SORTS.iter().any(|s| s.contains(&w)) || VAGUE.contains(&w) { 0.35 } else { 1.0 }
}
fn word_like(w: &str, s: &[u8], r: &str, e: &[u8]) -> f32 {
    if w == r {
        return 1.0;
    }
    if w.len() < 4 || r.len() < 4 || w.bytes().any(|b| b.is_ascii_digit()) || r.bytes().any(|b| b.is_ascii_digit()) {
        return 0.0;
    }
    if w.trim_end_matches('s') == r.trim_end_matches('s') {
        return 0.98;
    }
    if (e.len() as i32 - s.len() as i32).abs() > 2 {
        return 0.0;
    }
    sound::alike(s, e) * 0.6 + sound::spelled_alike(w, r) * 0.4
}

/// How likely a kind is to be what a dispatcher names, for breaking ties.
pub fn weight_of_kind(kind: &str, medical: bool) -> f32 {
    match kind {
        "hospital" if medical => 1.0,
        "hospital" | "fire_station" | "police" => 0.99,
        "school" | "college" | "university" | "nursing_home" | "station" | "mall" => 0.98,
        "park" | "apartments" | "hotel" | "library" | "place_of_worship" | "neighborhood" | "shop" | "retail" | "social_facility" => 0.96,
        "bus_station" | "parking" | "office" | "building" | "pitch" | "clinic" | "doctors" | "pharmacy" => 0.92,
        _ => 0.94,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_place_or_not() {
        let m = |said: &str, real: &str, kind: &str| Said::new(said).matches(&Key::new(real, kind));
        assert!(m("Holy Cross Hospital", "Holy Cross Hospital", "hospital") > 0.98);
        assert!(m("Holy Cross", "Holy Cross Hospital", "hospital") > 0.85);
        assert!(m("Montgomery Blair High", "Montgomery Blair High School", "school") > 0.9);
        assert!(m("Lewis Elementary", "Lewis Middle School", "school") < 0.6);
        assert!(m("Jesse Jones Park", "Jesse Jones Library", "library") < 0.6);
        assert!(m("Wheaton Regional Park", "Wheaton Library", "library") < 0.6);
        assert!(m("Shady Grove Metro", "Shady Grove", "station") > 0.95);
        assert!(m("Shady Grove Hospital", "Adventist HealthCare Shady Grove Medical Center", "hospital") > m("Shady Grove Hospital", "Shady Grove Adventist Hospital Heliport", "helipad"));
        assert!(!Said::new("the parking lot").distinctive);
        assert!(m("White Oak Medical Center", "Adventist HealthCare White Oak Medical Center", "hospital") > 0.75);
    }
}
