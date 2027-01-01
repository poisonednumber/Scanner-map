//! Licence plates read out over the air: "Texas tag X-ray William Frank 2307". Read in the same letters as callsigns, so whatever
//! is part of one is no unit. web/src/lib/plates.ts reads them the same way to show them; both are held to tests/data/plates.json.

use regex::Regex;
use std::{ops::Range, sync::LazyLock};

const LETTERS: &[&str] = &[
    "adam", "alpha", "boy", "bobby", "baker", "bravo", "charles", "charlie", "david", "delta", "edward", "echo", "frank", "foxtrot", "george", "golf", "henry", "harry", "hotel", "ida", "india", "john", "juliet",
    "king", "kilo", "lincoln", "lima", "mary", "mike", "nora", "nancy", "november", "ocean", "oscar", "paul", "peter", "papa", "queen", "quebec", "robert", "romeo", "sam", "sierra", "tom", "tango", "union",
    "uniform", "victor", "william", "whiskey", "xray", "young", "yankee", "zebra", "zulu",
];
const DIGITS: &[&str] = &["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
/// Sides of a building and grades of a call are read out in these, never a plate by themselves.
const SIDES: &[&str] = &["alpha", "bravo", "charlie", "delta", "echo"];
const STATES: &[&str] = &[
    "alabama", "alaska", "arizona", "arkansas", "california", "colorado", "connecticut", "delaware", "florida", "georgia", "hawaii", "idaho", "illinois", "indiana", "iowa", "kansas", "kentucky", "louisiana",
    "maine", "maryland", "massachusetts", "michigan", "minnesota", "mississippi", "missouri", "montana", "nebraska", "nevada", "new hampshire", "new jersey", "new mexico", "new york", "north carolina",
    "north dakota", "ohio", "oklahoma", "oregon", "pennsylvania", "rhode island", "south carolina", "south dakota", "tennessee", "texas", "utah", "vermont", "virginia", "washington", "west virginia",
    "wisconsin", "wyoming", "dc", "d c", "district of columbia",
];
const TAGS: &[&str] = &["tag", "tags", "plate", "plates", "registration", "registrations"];
/// What "tag" is heard as after the name of a state.
const NEARLY_TAG: &[&str] = &["tagg", "tack", "tac", "tech", "type", "side"];
/// What "Maryland" is heard as in front of a tag.
const NEARLY_MARYLAND: &[&str] = &["marilyn", "merlin", "marlin", "merle", "merrill", "meryl", "myrtle"];
/// Words a number is heard as. They count where a number belongs: Maryland's plates start with one.
const NEARLY_DIGITS: &[(&str, &str)] = &[
    ("won", "1"), ("to", "2"), ("too", "2"), ("free", "3"), ("tree", "3"), ("for", "4"), ("ford", "4"), ("ate", "8"), ("hate", "8"), ("kate", "8"), ("non", "9"), ("night", "9"),
];
/// What is written right after one of these is the model: "Lexus GS 350".
const MAKES: &[&str] = &[
    "acura", "audi", "benz", "bmw", "buick", "cadillac", "chevrolet", "chevy", "dodge", "ford", "genesis", "gmc", "honda", "hyundai", "infiniti", "infinity",
    "jaguar", "kia", "lexus", "mazda", "mercedes", "nissan", "porsche", "subaru", "tesla", "toyota", "volkswagen", "volvo",
];
/// How many words after "tag" a plate may still start.
const NEAR: usize = 8;
const LONGEST: usize = 8;

/// Shapes no unit has: two letters or more with four digits, or three letters with three.
static PLAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:\d?[A-Z]{2}\d{4}|[A-Z]{3}\d{3,4}|\d[A-Z]{2}\d{3}[A-Z])$").expect("regex"));
/// Shapes that count once a tag or a state is named: longer numbers, California's "7ABC441" and New Jersey's "Z44VNR".
static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[A-Z]{2}\d{5}|\d{5}[A-Z]{2}|\d[A-Z]{3}\d{3}|[A-Z]\d{2}[A-Z]{3})$").expect("regex"));
static WITHOUT_DIGIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Z]{2}\d{4}$").expect("regex"));
/// "4471XRAYWilliam" and "5GeorgeYoung3308": all of it in one piece, with nothing else in it.
static GLUED: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"^(?:\d+|(?i:{}))+$", LETTERS.join("|"))).expect("regex"));
static GLUED_PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"\d+|(?i:{})", LETTERS.join("|"))).expect("regex"));
static MODEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[A-Z]{1,3}\d{2,3}[A-Z]{0,2}|\d{3}[A-Z]{1,2})$").expect("regex"));
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9]+").expect("regex"));
static ORDINAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+(?:st|nd|rd|th|s)$").expect("regex"));

#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    /// Where it stands in the text, in bytes.
    pub at: Range<usize>,
    /// As on the plate: "XWF2307".
    pub text: String,
    /// The state named along with it.
    pub state: Option<String>,
}

struct Word {
    low: String,
    at: Range<usize>,
}
#[derive(Clone)]
struct Piece {
    chars: String,
    at: Range<usize>,
    /// Words it took: two for "X ray".
    words: usize,
    /// A letter said as a word.
    is_word: bool,
    is_side: bool,
    is_mixed: bool,
}

fn piece_at(words: &[Word], i: usize) -> Option<Piece> {
    let w = &words[i];
    let next = words.get(i + 1);
    let low = w.low.as_str();
    let piece = |chars: String| Piece { chars, at: w.at.clone(), words: 1, is_word: false, is_side: SIDES.contains(&low), is_mixed: false };
    if let Some(ray) = next.filter(|n| low == "x" && n.low == "ray") {
        return Some(Piece { at: w.at.start..ray.at.end, words: 2, is_word: true, ..piece("X".into()) });
    }
    if LETTERS.contains(&low) {
        return Some(Piece { is_word: true, ..piece(low[..1].to_uppercase()) });
    }
    // "Occupied one time" comes right after many a plate.
    let is_times = next.is_some_and(|n| matches!(n.low.as_str(), "time" | "times"));
    if let Some(n) = DIGITS.iter().position(|d| *d == low) {
        return (!is_times).then(|| piece(n.to_string()));
    }
    if low.bytes().all(|b| b.is_ascii_digit()) {
        return (!is_times && low.len() <= 5).then(|| piece(low.into()));
    }
    if low.len() == 1 {
        return (!matches!(low, "a" | "i")).then(|| piece(low.to_uppercase()));
    }
    let is_mixed = low.len() <= 7 && low.bytes().any(|b| b.is_ascii_digit()) && !ORDINAL.is_match(low);
    is_mixed.then(|| Piece { is_mixed, ..piece(low.to_uppercase()) })
}

fn joined(p: &[Piece]) -> String {
    p.iter().map(|x| x.chars.as_str()).collect()
}
/// Spelled in words: "ALS708" and "SPO2 96" have the shape as well.
fn is_spelled(run: &[Piece]) -> bool {
    let words = || run.iter().filter(|x| x.is_word);
    words().count() >= 2 && words().any(|x| !x.is_side)
}
/// "Mary David, 1-0-2-9-3-5-5": three more digits or so after it make it a driver's licence. "10-4" is an answer.
fn goes_on(text: &str, words: &[Word], end: usize) -> bool {
    let from = words.partition_point(|w| w.at.start < end);
    let (mut digits, mut end) = (0, end);
    for w in &words[from..] {
        let gap = &text[end..w.at.start];
        let count = if DIGITS.contains(&w.low.as_str()) { 1 } else if w.low.bytes().all(|b| b.is_ascii_digit()) { w.low.len() } else { 0 };
        if gap.len() > 3 || !gap.chars().all(|c| c.is_whitespace() || c == ',' || c == '-') || count == 0 || digits == 0 && w.low == "10" {
            break;
        }
        digits += count;
        end = w.at.end;
    }
    digits >= 3
}
/// Any other stretch right after "tag", when it is all there is and mixes letters and digits.
fn is_cued(run: &[Piece]) -> bool {
    let s = joined(run);
    let letters = s.bytes().filter(u8::is_ascii_uppercase).count();
    (5..=7).contains(&s.len()) && s.len() - letters >= 2 && (letters >= 2 || run.iter().any(|x| x.is_mixed))
}

/// A state's name that ends right before word `end`, and where it starts.
fn state_ending(words: &[Word], end: usize) -> Option<(usize, String)> {
    let (i, name) = [3, 2, 1].into_iter().filter_map(|n| end.checked_sub(n)).map(|i| (i, words[i..end].iter().map(|w| w.low.as_str()).collect::<Vec<_>>().join(" "))).find(|(_, n)| STATES.contains(&n.as_str()))?;
    Some((i, if name == "d c" { "dc".into() } else { name }))
}
fn is_nearly_maryland(words: &[Word], i: usize) -> bool {
    NEARLY_MARYLAND.contains(&words[i].low.as_str())
}
fn is_tag(words: &[Word], k: usize) -> bool {
    let low = words[k].low.as_str();
    TAGS.contains(&low) || NEARLY_TAG.contains(&low) && k > 0 && (is_nearly_maryland(words, k - 1) || state_ending(words, k).is_some())
}
/// "tag" within a few words before; "Tag Group 8" is a channel, misheard.
fn cue(words: &[Word], i: usize) -> Option<usize> {
    let from = i.saturating_sub(NEAR);
    (from..i).rev().find(|&k| is_tag(words, k) && !(k + 1 < i && words[k + 1].low == "group"))
}

/// "Maryland tag" or "tag out of Maryland": the state named last before the plate.
fn state_before(words: &[Word], cue: usize, plate: usize) -> Option<String> {
    (cue.saturating_sub(3)..plate).rev().find_map(|i| {
        if is_nearly_maryland(words, i) && (i + 1 == cue || i + 1 == plate) {
            return Some("maryland".into());
        }
        state_ending(words, i + 1).map(|(_, s)| s)
    })
}
/// The state said right before the plate, with no "tag": "Maryland 8, Frank Paul, 4418".
fn state_right_before(words: &[Word], i: usize) -> Option<String> {
    if i > 0 && is_nearly_maryland(words, i - 1) { Some("maryland".into()) } else { state_ending(words, i).map(|(_, s)| s) }
}
/// The first digit of a Maryland plate, heard as a word: "Maryland registration, non-Frank David 4418".
/// With no state named, only where a sentence starts: "I gave it to Frank" is no number.
fn first_digit(text: &str, words: &[Word], i: usize, state: Option<&str>) -> Option<&'static str> {
    let w = words.get(i.checked_sub(1)?)?;
    let digit = NEARLY_DIGITS.iter().find(|(said, _)| *said == w.low)?.1;
    let is_beside = text[w.at.end..words[i].at.start].chars().all(|c| c.is_whitespace() || c == ',' || c == '-');
    let starts = || text[..w.at.start].trim_end().chars().next_back().is_none_or(|c| matches!(c, '.' | '?' | '!'));
    (is_beside && match state { Some(s) => s == "maryland", None => starts() }).then_some(digit)
}

/// A plate somebody types to look it up: "xwf 2307", or the way it's said.
pub fn typed(text: &str) -> String {
    let words = split(text);
    let mut out = String::new();
    let mut i = 0;
    while i < words.len() {
        let Some(p) = piece_at(&words, i) else { return text.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_uppercase() };
        i += p.words;
        out += &p.chars;
    }
    out
}

fn split(text: &str) -> Vec<Word> {
    WORD.find_iter(text).flat_map(|m| parts(m.as_str()).into_iter().map(move |p| Word { low: m.as_str()[p.clone()].to_lowercase(), at: m.start() + p.start..m.start() + p.end })).collect()
}
fn parts(word: &str) -> Vec<Range<usize>> {
    let parts: Vec<Range<usize>> = if GLUED.is_match(word) { GLUED_PART.find_iter(word).map(|p| p.range()).collect() } else { vec![] };
    // Without a number in it, capitals tell "TomNora" from a tomboy.
    let is_glued = parts.len() > 1 && (word.bytes().any(|b| b.is_ascii_digit()) || parts.iter().all(|p| word.as_bytes()[p.start].is_ascii_uppercase()));
    if is_glued { parts } else { std::iter::once(0..word.len()).collect() }
}

pub fn find(text: &str) -> Vec<Plate> {
    let words = split(text);
    let mut out = vec![];
    let (mut i, mut after_one) = (0, None);
    while i < words.len() {
        let Some(first) = piece_at(&words, i) else { i += 1; continue };
        // "Signal 8, John Young 4418": asking for a plate to be looked up, not its first digit.
        if i > 0 && words[i - 1].low == "signal" && first.chars.bytes().all(|b| b.is_ascii_digit()) { i += 1; continue }
        let cue = cue(&words, i);
        let cued = cue.is_some();
        let named = state_right_before(&words, i);
        let joins = |gap: &str| gap.len() <= 3 && gap.chars().all(|c| c.is_whitespace() || c == ',' || c == '-' || (cued || named.is_some()) && c == '.');
        let mut next = i + first.words;
        let mut run = vec![first];
        while next < words.len() && let Some(p) = piece_at(&words, next).filter(|p| joins(&text[run[run.len() - 1].at.end..p.at.start])) {
            next += p.words;
            run.push(p);
        }
        let plain = (0..run.len()).find_map(|a| (a + 1..=run.len().min(a + LONGEST)).rev().find(|b| {
            let s = joined(&run[a..*b]);
            // "George Robert 4418, 5 George Robert 4418": the 5 begins the next one.
            let takes_next = run[*b - 1].chars.len() == 1 && !run[*b - 1].is_word && run.get(*b).is_some_and(|p| p.is_word);
            let fits = PLAIN.is_match(&s) || (cued || named.is_some()) && NAMED.is_match(&s) && !takes_next;
            fits && (cued || is_spelled(&run[a..*b]) && !goes_on(text, &words, run[*b - 1].at.end))
        }).map(|b| a..b));
        // Letters said as words are a plate even there: "a Lexus, Tom Nora Sam 350".
        let is_model = |r: &Range<usize>| r.start == 0 && i > 0 && MAKES.contains(&words[i - 1].low.as_str()) && MODEL.is_match(&joined(&run[r.clone()])) && !run[r.clone()].iter().any(|p| p.is_word);
        if let Some(r) = plain.or_else(|| (cued && after_one != Some(i) && is_cued(&run)).then_some(0..run.len())).filter(|r| !is_model(r)) {
            let start = words.partition_point(|w| w.at.start < run[r.start].at.start);
            let state = cue.and_then(|c| state_before(&words, c, start)).or(named.filter(|_| r.start == 0));
            let (mut from, mut plate) = (run[r.start].at.start, joined(&run[r.clone()]));
            if let Some(d) = Some(()).filter(|()| WITHOUT_DIGIT.is_match(&plate)).and_then(|()| first_digit(text, &words, start, state.as_deref().or(state_right_before(&words, start - usize::from(start > 0)).as_deref()))) {
                from = words[start - 1].at.start;
                plate.insert_str(0, d);
            }
            let end = run[r.end - 1].at.end;
            out.push(Plate { at: from..end, state, text: plate });
            // What follows without a pause may be the next one, or the same again.
            i = words.partition_point(|w| w.at.start < end);
            after_one = Some(i);
            continue;
        }
        i = next;
    }
    out
}

/// "frank 2307" of "x ray william frank 2307": every place these words stand together is in a plate.
pub fn holds(text: &str, name: &str) -> bool {
    let (all, part) = (split(text), split(name));
    let plates = find(text);
    if part.is_empty() || plates.is_empty() {
        return false;
    }
    let mut stands = all.windows(part.len()).filter(|w| w.iter().zip(&part).all(|(a, b)| a.low == b.low)).peekable();
    if stands.peek().is_some() {
        return stands.all(|w| plates.iter().any(|p| p.at.start <= w[0].at.start && w[w.len() - 1].at.end <= p.at.end));
    }
    // Written otherwise than it was said, "Henry 0317" for "Henry, 0 3 1 7": it is the end of the plate all the same.
    let short: Option<String> = (0..part.len()).map(|i| piece_at(&part, i).map(|p| p.chars)).collect();
    short.is_some_and(|s| s.len() >= 5 && plates.iter().any(|p| p.text.ends_with(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plates_as_read_out() {
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../tests/data/plates.json")).unwrap();
        for c in cases {
            let said = c["said"].as_str().unwrap();
            let want: Vec<String> = c["plates"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().replace(' ', "")).collect();
            let found = find(said);
            assert_eq!(found.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), want, "{said}");
            assert_eq!(found.first().and_then(|p| p.state.as_deref()), c["state"].as_str(), "{said}");
        }
    }

    #[test]
    fn plates_as_typed() {
        for (t, want) in [("xwf 4418", "XWF4418"), ("X-ray william Frank 4418", "XWF4418"), ("abc-1234", "ABC1234"), ("4HA5512", "4HA5512"), ("a 12", "A12"), ("", "")] {
            assert_eq!(typed(t), want);
        }
    }

    #[test]
    fn part_of_a_plate_is_no_unit() {
        let said = "17500 block on a white Kia, Texas tag x ray william frank 4418";
        assert!(holds(said, "frank 4418") && holds(said, "Frank 4418"));
        assert!(holds("registration one Henry Frank, 0 2 1 5", "Frank 0215"));
        assert!(!holds("Frank 4418 with a tag, x ray william frank 4418", "Frank 4418"), "it is named by itself too");
        assert!(!holds(said, "Medic 25") && !holds("Frank 12, copy", "Frank 12"));
    }
}
