//! Removes what speech engines make up when there is only noise, and evens out
//! how they write numbers.

use crate::corrections;
use regex::Regex;
use std::sync::LazyLock;

/// Credits and sign-offs from the videos the engines learned from; never said on a radio.
const MADE_UP: &[&str] = &[
    "castingwords", "amara.org", "rev.com", "otter.ai", "subtitles by", "subtitled by", "captions by", "captioned by", "captioning by", "transcribed by", "transcription by", "transcript by",
    "thanks for watching", "thank you for watching", "thank you so much for watching", "please subscribe", "like and subscribe", "share, and subscribe", "share and subscribe", "please like, subscribe", "please like and subscribe", "subscribe to my", "see you in the next video", "see you next time", "translated by", "copyright",
];
/// Fine inside a call, but on their own in a long recording they are noise.
const FILLER: &[&str] = &["you", "thank you", "thanks", "bye", "bye bye", "okay", "so", "the", "oh", "hmm", "uh", "i'm sorry"];
/// Faster than any dispatcher.
const MAX_WORDS_PER_SECOND: f32 = 8.0;
const LOOP_REPEATS: usize = 4;

static NOISE_NOTE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\[[^\]]{0,40}\]|\([^)\d]{0,40}\)|\*[^*]{0,40}\*|[♪♫]+").ok());
static THOUSANDS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b(\d{1,2}),(\d{3})\b").ok());
static BLOCK: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b(\d+00)[.,]\s+[Bb]lock\b").ok());

/// "eleven oh fifteen Cross Maple Drive" is sometimes written "11-015 Cross Maple Drive".
static SPLIT_HOUSE: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b(\d{1,2})-(\d{3})( [A-Z][a-z]+)").ok());
/// "seven hundred one" is sometimes written "700-1".
static SPLIT_HUNDRED: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b(\d{1,2})00-(\d)\b").ok());

/// "Thirteen thousand one oh five Mapleton" comes as "13000 105 Mapleton", "ten eight fifteen" as "100815".
static THOUSAND_AND: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b(\d{1,2})000,? (\d{1,3})(,? [A-Z][a-z])").ok());
static TOO_LONG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\b([1-9]\d)0(\d{3})(,? [A-Z][a-z])").ok());

/// "One five four one oh Chrysler Drive" comes as "1-5-4-1-0 Chrysler Drive", "eighty four twenty four" as "84-24".
static SPELLED: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"\b(\d{1,2}(?:-\d{1,3}){1,4})(,?)((?: [A-Z0-9][\w.']*){1,4}? (?:Street|St|Avenue|Ave|Road|Rd|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Boulevard|Blvd|Parkway|Pkwy|Terrace|Ter|Way|Highway|Hwy|Circle|Cir)\b)").ok()
});

fn spelled_out(text: &str) -> String {
    let Some(p) = SPELLED.as_ref() else { return text.to_string() };
    p.replace_all(text, |c: &regex::Captures| {
        let digits = c[1].replace('-', "");
        // "10-4 Main Street" and "Ambulance 8-42, Main Street" are a radio code and a unit.
        let is_code = c[1].starts_with("10-") && c[1].len() < 6;
        if is_code || digits.len() > 5 || digits.len() < 3 || digits.len() == 3 && !c[2].is_empty() { c[0].to_string() } else { format!("{digits}{}{}", &c[2], &c[3]) }
    }).into_owned()
}

fn house_numbers(text: &str) -> String {
    let text = &spelled_out(text);
    let Some(p) = THOUSAND_AND.as_ref() else { return text.to_string() };
    let text = p.replace_all(text, |c: &regex::Captures| format!("{}{:0>3}{}", &c[1], &c[2], &c[3]));
    swap(&text, &TOO_LONG, "$1$2$3")
}

fn swap(text: &str, pattern: &Option<Regex>, with: &str) -> String {
    pattern.as_ref().map_or_else(|| text.to_string(), |p| p.replace_all(text, with).into_owned())
}

/// Text worth keeping, corrected; empty when nothing was really said.
pub fn clean(raw: &str, duration_ms: i64, rules: &[String]) -> String {
    let text = swap(raw, &NOISE_NOTE, " ");
    let text = sentences(&text).into_iter().filter(|s| {
        let lower = s.to_lowercase();
        !MADE_UP.iter().any(|p| lower.contains(p)) && s.chars().any(char::is_alphanumeric)
    }).collect::<Vec<_>>().join(" ");
    let words: Vec<&str> = text.split_whitespace().collect();
    let seconds = duration_ms.max(0) as f32 / 1000.0;
    if words.is_empty() || (duration_ms > 0 && words.len() as f32 > seconds * MAX_WORDS_PER_SECOND + 6.0) {
        return String::new();
    }
    let Some(words) = without_loops(&words) else { return String::new() };
    let text = words.join(" ");
    if seconds > 3.0 && FILLER.contains(&plain(&text).as_str()) {
        return String::new();
    }
    // "8,400. Block of" is one address.
    let text = swap(&swap(&text, &THOUSANDS, "$1$2"), &BLOCK, "$1 block");
    let text = swap(&swap(&text, &SPLIT_HUNDRED, "${1}0$2"), &SPLIT_HOUSE, "$1$2$3");
    let text = crate::addresses::put_right(&house_numbers(&text));
    corrections::apply(&text, rules)
}

/// "Paramedic Engine 7, 30, proceed" and "Ambulance 7 12" where every unit has three digits.
pub(crate) fn join_units(text: &str) -> String {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(engine|ambulance|medic|als|truck|tower|ladder|rescue squad|rescue|squad|battalion chief|chief|ems)\s+(\d)(?:,\s*|\s+|-)(\d{2})\b([^\w-]|$)").unwrap()
    });
    SPLIT.replace_all(text, "$1 $2$3$4").into_owned()
}

/// The same tidying for one part of a call already judged as a whole.
pub(crate) fn tidy(raw: &str, rules: &[String]) -> String {
    clean(raw, 0, rules)
}

fn sentences(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut current: Vec<&str> = vec![];
    for word in text.split_whitespace() {
        current.push(word);
        if word.ends_with(['.', '!', '?']) {
            out.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        out.push(current.join(" "));
    }
    out
}

/// Lower case, words only.
fn plain(text: &str) -> String {
    text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Collapses "the scene the scene the scene ..." to one. None when a loop is all there is.
fn without_loops<'a>(words: &[&'a str]) -> Option<Vec<&'a str>> {
    let keys: Vec<String> = words.iter().map(|w| plain(w)).collect();
    let mut out = vec![];
    let mut looped = 0;
    let mut i = 0;
    'outer: while i < words.len() {
        for len in 1..=8.min(words.len() - i) {
            let phrase = &keys[i..i + len];
            let repeats = 1 + keys[i + len..].chunks_exact(len).take_while(|c| *c == phrase).count();
            // People do repeat numbers and tones of voice; loops go on and on.
            let numeric = phrase.iter().all(|k| k.chars().all(|c| c.is_ascii_digit()));
            if repeats >= if numeric { LOOP_REPEATS * 2 } else { LOOP_REPEATS } {
                out.extend_from_slice(&words[i..i + len]);
                looped += len * (repeats - 1);
                i += len * repeats;
                continue 'outer;
            }
        }
        out.push(words[i]);
        i += 1;
    }
    (looped < 6 || out.len() > looped / 2).then_some(out)
}

/// Whether `text` is only a stretch of `prompt` read back.
pub(crate) fn echoes(text: &str, prompt: &str) -> bool {
    let (text, prompt) = (plain(text), plain(prompt));
    text.split(' ').count() >= 3 && !prompt.is_empty() && format!(" {prompt} ").contains(&format!(" {text} "))
}

/// Whether `text` goes on like the list of streets in the hint instead of like speech: "Hwy, New Hampshire Ave, Greenbelt Rd,".
pub(crate) fn copies_the_hint(text: &str) -> bool {
    const ROADS: &[&str] = &["hwy", "rd", "ave", "st", "dr", "ln", "blvd", "pkwy", "ct", "pl", "ter", "cir"];
    let parts: Vec<&str> = text.split([',', '.']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let last_word = |p: &str| p.rsplit(' ').next().unwrap_or_default().to_lowercase();
    let roads = parts.iter().filter(|p| ROADS.contains(&last_word(p).as_str()) && !p.contains(|c: char| c.is_ascii_digit())).count();
    let bare = parts.iter().any(|p| ROADS.contains(&p.to_lowercase().as_str()));
    bare || roads > 0 && text.trim_end().ends_with(',') || roads >= 4 && roads * 5 >= parts.len() * 4
}

/// Whether an address or a road may have been said, so that knowing the street names is worth a second listen.
pub(crate) fn names_a_place(text: &str) -> bool {
    static PLACE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(street|st|avenue|ave|road|rd|drive|dr|lane|ln|court|ct|place|pl|boulevard|blvd|parkway|pkwy|terrace|ter|way|highway|hwy|route|circle|cir|pike)\b|\b\d{3,5},? [a-z]{3}").unwrap()
    });
    PLACE.is_match(text)
}

/// Whether `hinted` is `plain` with some names spelled better, and not another text altogether.
pub(crate) fn only_touched_up(plain: &str, hinted: &str) -> bool {
    const SAME: f32 = 0.6;
    let words = |t: &str| -> Vec<String> {
        t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| match w {
            "street" => "st", "avenue" => "ave", "road" => "rd", "drive" => "dr", "lane" => "ln", "court" => "ct", "place" => "pl", "boulevard" => "blvd", "parkway" => "pkwy", "highway" => "hwy", _ => w,
        }.to_string()).collect()
    };
    let (a, b) = (words(plain), words(hinted));
    // The street names' favourite way in. Nobody says "Hwy" unheard.
    let highways = |w: &[String]| w.iter().filter(|w| *w == "hwy").count();
    if a.is_empty() || highways(&b) > highways(&a) || copies_the_hint(hinted) {
        return false;
    }
    // Longest run of words in the same order in both.
    let mut row = vec![0usize; b.len() + 1];
    for x in &a {
        let mut corner = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x == y { corner + 1 } else { above.max(row[j]) };
            corner = above;
        }
    }
    2.0 * row[b.len()] as f32 / (a.len() + b.len()) as f32 >= SAME
}

/// Noise now and then comes out in another language. A few accents are fine: names have them.
pub(crate) fn is_english(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic());
    let (all, accents, foreign) = letters.fold((0, 0, 0), |(a, x, f), c| (a + 1, x + usize::from(!c.is_ascii()), f + usize::from(c as u32 > 0x24F)));
    foreign * 3 <= all && (accents < 4 || accents * 10 <= all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(text: &str, ms: i64) -> String {
        clean(text, ms, &[])
    }

    #[test]
    fn made_up_text_goes_real_text_stays() {
        assert_eq!(c("Engine 5 on scene. Thanks for watching!", 5000), "Engine 5 on scene.");
        assert_eq!(c("Transcription by CastingWords", 5000), "");
        assert_eq!(c("Thank you.", 9000), "");
        assert_eq!(c("Thank you.", 1200), "Thank you.");
        assert_eq!(c("[BLANK_AUDIO] (static) ♪", 5000), "");
        assert_eq!(c("... . -", 3000), "");
        assert_eq!(c("Mayday, mayday, mayday. Engine 5, firefighter down.", 5000), "Mayday, mayday, mayday. Engine 5, firefighter down.");
        assert_eq!(c("Call back number (301) 555-0100.", 6000), "Call back number (301) 555-0100.");
    }

    #[test]
    fn a_list_of_streets_is_not_speech() {
        for made_up in ["Hwy,", "Georgia Ave,", "Rd, Greenbelt Rd, Watertown Rd,", "Hwy, Sixth Cotter, Greenbelt, South Carolina.", "Carthage Rd, Providence Ave, St. Croix Rd, New Island Ave."] {
            assert!(copies_the_hint(made_up), "{made_up}");
        }
        for said in ["Rescue local, Addison Rd and Baltic St. Personal Injury Accident BLS, Box Area 508", "10618 Fox Pond Dr, 10618 Fox Pond Dr,", "Georgia Ave.", "Engine 5, on scene,", "New Hampshire Ave, cross Powder Mill Rd, Cherry Hill Rd.", ""] {
            assert!(!copies_the_hint(said), "{said}");
        }
        assert_eq!(c("Thank you for watching! Please like, share, and subscribe!", 7000), "");
        assert_eq!(c("Please like, subscribe, and share!", 5000), "");
    }

    #[test]
    fn street_names_touch_up_but_never_replace() {
        assert!(names_a_place("You can use 5001 Franklin Drive.") && names_a_place("Out at 7300 Landover") && !names_a_place("David, see you. See you.") && !names_a_place("Copy, 203 is clear."));
        let t = only_touched_up;
        assert!(t("It'll be at the Salvation Army, 3310 Kenneworth Avenue. He's a male.", "It'll be at the Salvation Army, 3310 Kenilworth Ave. He's a male."));
        assert!(!t("Probably back of the church, 7610 Colton East Road.", "Pkwy Pkwy Church 7610 Colt Hwy Rd"));
        assert!(!t("Senator B, for a threat complaint at 5030 38th Avenue.", "Jennifer Hwy, B, for a threat complaint at 5030 38th Ave."));
        assert!(!t("Meet me on the road.", "Greenbelt Rd, Watertown Rd, Ager Rd, Riggs Rd.") && !t("", "Ager Rd"));
        assert!(t("Crash on Crain Highway at 214.", "Crash on Crain Hwy at 214."));
    }

    #[test]
    fn loops_and_impossible_speed() {
        assert_eq!(c(&"the scene ".repeat(30), 30_000), "");
        assert_eq!(c("Medic 7 is on the way, the way, the way, the way, the way.", 9000), "Medic 7 is on the way,");
        assert_eq!(c("Tag is 1 1 1 1 5", 5000), "Tag is 1 1 1 1 5");
        assert_eq!(c(&(0..60).map(|i| format!("w{i} ")).collect::<String>(), 2000), "");
        assert_eq!(c("", 0), "");
    }

    #[test]
    fn addresses_read_as_one() {
        assert_eq!(c("Box alarm. 8,400. Block of Colesville Road.", 6000), "Box alarm. 8400 block of Colesville Road.");
        assert_eq!(c("11-015 Cross Maple Drive, Cross Strait, Crown Point Court, 734", 9000), "11015 Cross Maple Drive, cross street, Crown Point Court, 734");
        assert_eq!(c("13,000 105, Mapleton Place. 19,000, 20, McFarland Drive. 100815 Meadow Hill Road", 9000), "13105, Mapleton Place. 19020, McFarland Drive. 10815 Meadow Hill Road");
        assert_eq!(c("Amul 712, Box Air 321. Chespain A-Less 1. PLS Routine", 9000), "Ambulance 712, Box Area 321. Chest pain ALS 1. BLS routine");
        assert_eq!(c("Engine 700-1, 10-4, 3500-3506 Main", 6000), "Engine 701, 10-4, 3500-3506 Main");
        assert_eq!(c("Go ahead. 1-5-4-1-0 Chrysler Drive. 63-05, Hillmar Drive. 84-24 Baltimore Avenue. 1-705 Sandy Beach Drive", 9000), "Go ahead. 15410 Chrysler Drive. 6305, Hillmar Drive. 8424 Baltimore Avenue. 1705 Sandy Beach Drive");
        for same in ["10-4 Main Street", "Ambulance 8-42, Main Street", "Call 3-0-1-5-5-5 on Main Street", "Unit 2-1 Main Street"] {
            assert_eq!(c(same, 9000), same);
        }
        assert_eq!(c("Engine 716, Georgia Avenue", 6000), "Engine 716, Georgia Avenue", "a unit number is never made a house number");
    }

    #[test]
    fn scripts() {
        assert!(is_english("José at Peñón, 5") && !is_english("Спасибо за просмотр") && is_english("123"));
        assert!(!is_english("Okay. Sveig er að því fæði. Við erum fónað."));
    }
}
