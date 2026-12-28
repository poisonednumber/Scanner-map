//! Dispatchers name the part of town: "Box Area 28-11", "Grid 412". Nobody has a map of those, but every address
//! that was certain teaches where one is, so the next misheard street there can be told from its sound-alikes.

use crate::plane::{self, Pt};
use regex::Regex;
use std::sync::LazyLock;

static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(box|grid|beat)(?:es)?(?:\s+(?:area|alarm|number))?\b[\s,.:]*(\d(?:[\d\s,\-]|\.\d)*)").expect("regex"));
/// More digits than this is a code with something else read into it.
const LONGEST: usize = 5;
/// The time read at the end is within this of the call's own, in minutes.
const CLOCK_OFF: i32 = 6;
/// Scenes of one box lie within this of its middle. A code heard wrong once doesn't.
const REACH_M: f64 = 4000.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Code {
    /// Where in the text it was said.
    pub at: usize,
    pub word: String,
    pub digits: String,
}

/// Every such code in a transcript. `minute` is the call's minute of the day: "Box Area 34, 17, 10" ends in the time.
pub fn codes(text: &str, minute: Option<i32>) -> Vec<Code> {
    NAMED.captures_iter(text).filter_map(|c| {
        let said = c.get(2)?.as_str();
        let all: String = said.chars().filter(char::is_ascii_digit).collect();
        let digits = without_time(&all, minute).to_string();
        let digits = if digits.len() <= LONGEST { digits } else { said.split(',').next()?.chars().filter(char::is_ascii_digit).collect() };
        (2..=LONGEST).contains(&digits.len()).then(|| Code { at: c.get(0).map_or(0, |m| m.start()), word: c[1].to_lowercase(), digits })
    }).collect()
}

fn without_time(digits: &str, minute: Option<i32>) -> &str {
    let Some((code, time)) = digits.len().checked_sub(4).filter(|n| *n >= 2).map(|n| digits.split_at(n)) else { return digits };
    let (Ok(h), Ok(m), Some(now)) = (time[..2].parse::<i32>(), time[2..].parse::<i32>(), minute) else { return digits };
    let off = (h * 60 + m - now).rem_euclid(1440);
    if h < 24 && m < 60 && off.min(1440 - off) <= CLOCK_OFF { code } else { digits }
}

/// The code that goes with a location: the first one read after it, or the only one there is.
pub fn code_for<'a>(codes: &'a [Code], text: &str, location: &str) -> Option<&'a Code> {
    match codes {
        [only] => Some(only),
        _ => { let from = text.find(location.trim()).filter(|_| !location.trim().is_empty())?; codes.iter().find(|c| c.at > from) }
    }
}

/// The scenes that agree on where a box is; none when they don't.
pub fn agreeing(scenes: Vec<Pt>) -> Vec<Pt> {
    let around = |p: Pt| scenes.iter().filter(|q| plane::dist(p, **q) < REACH_M).count();
    let Some(middle) = scenes.iter().copied().max_by_key(|p| around(*p)) else { return vec![] };
    if around(middle) * 3 < scenes.len() * 2 {
        return vec![];
    }
    scenes.into_iter().filter(|p| plane::dist(middle, *p) < REACH_M).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codes_however_they_are_written() {
        let one = |t: &str, m| codes(t, Some(m)).into_iter().map(|c| c.digits).collect::<Vec<_>>();
        for (said, minute) in [("Box Area 28-11, 1600.", 960), ("Box Area 2811, 16, 00", 961), ("box 28, 11.", 5), ("Box Area 28-11, 16-02.", 960), ("Box Area 2811, 60-51.", 960)] {
            assert_eq!(one(said, minute), ["2811"], "{said}");
        }
        assert_eq!(one("Box Area 34, 17, 10.", 1030), ["34"]);
        assert_eq!(one("Box Area 15, 12.", 912), ["1512"], "a code can look like the time");
        assert_eq!(one("Grid 412, box in the road, Box 7", 0), ["412"]);
        assert_eq!(codes("Box Area 12, 0001.", Some(1438))[0].digits, "12");
    }

    #[test]
    fn each_address_has_its_own_code() {
        let t = "12 Elm St, Box Area 11-1. 40 Oak Ave, Box Area 22-7.";
        let c = codes(t, None);
        assert_eq!(code_for(&c, t, "12 Elm St").unwrap().digits, "111");
        assert_eq!(code_for(&c, t, "40 Oak Ave").unwrap().digits, "227");
        assert_eq!(code_for(&c, t, "somewhere else"), None);
        assert_eq!(code_for(&c[..1], t, "somewhere else").unwrap().digits, "111");
    }

    #[test]
    fn one_wrong_scene_does_not_move_a_box() {
        let (a, b, c, far) = ((39.0, -77.0), (39.01, -77.0), (39.0, -77.01), (39.3, -77.3));
        assert_eq!(agreeing(vec![a, b, c, far]), [a, b, c]);
        assert!(agreeing(vec![a, far]).is_empty(), "nobody can tell which one is right");
        assert_eq!(agreeing(vec![a]), [a]);
        assert!(agreeing(vec![]).is_empty());
    }
}
