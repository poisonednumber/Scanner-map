//! "heard => correct" rules.
//!
//! `{n}` stands for a number ("81", "5-4") and is carried over, a leading `^` ties a rule to
//! the start of a sentence, and `# ...` after a space is a note. Rules match whole words in any case;
//! where several fit, the longest wins, and replaced text isn't matched again.

use regex::{Regex, RegexBuilder};
use std::sync::{Arc, Mutex, PoisonError};

/// Radio phrases engines commonly get wrong everywhere. Everyone gets these, so nothing here may be a
/// name somewhere: no streets, no counties, and no "Animal 12", which is animal control in many places.
const EVERYWHERE: &[&str] = &["in route => en route", "enroute => en route", "on seen => on scene", "on the seen => on the scene", "ten four => 10-4", "cross strait => cross street", "cross straight => cross street", "e.m.s. => EMS",
    // How fire and ambulance dispatchers read out calls: ALS and BLS are the two levels of care.
    "a-list {n} => ALS {n}", "a-less {n} => ALS {n}", "ls{n} => ALS {n}", "total reading als => trouble breathing, ALS", "total reading a-list {n} => trouble breathing, ALS {n}", "trobe breathing => trouble breathing", "coal breathing => trouble breathing", "carbinec engine => paramedic engine",
    "decrease llc => decreased LOC", "decreased llc => decreased LOC", "decrease loc => decreased LOC", "decreased l.o.c => decreased LOC", "decrease lfc => decreased LOC", "decreased lfc => decreased LOC", "decrease lsc => decreased LOC", "decreased lsc => decreased LOC",
    "six-person => sick person", "six person bls => sick person, BLS", "six person vls => sick person, BLS", "6% bls => sick person, BLS", "safe person => sick person", "trooper person => sick person", "raging response => routine response", "rating response => routine response", "st. payne => chest pain", "hum fire alarm => home fire alarm",
    "pls routine => BLS routine", "vls routine => BLS routine", "dls routine => BLS routine", "chess payne => chest pain", "chess pain => chest pain", "chesspain => chest pain", "chespain => chest pain", "chespayne => chest pain",
    "paradevac engine => paramedic engine", "paradek engine => paramedic engine", "parametric engine => paramedic engine", "paramount engine => paramedic engine", "permitting engine => paramedic engine",
    "amel {n} => Ambulance {n}", "amul {n} => Ambulance {n}", "amulet {n} => Ambulance {n}", "amulam {n} => Ambulance {n}", "ambulam {n} => Ambulance {n}", "amalam {n} => Ambulance {n}", "amos {n} => Ambulance {n}", "amo {n} => Ambulance {n}", "ambulan {n} => Ambulance {n}", "ambulances {n} => Ambulance {n}", "paramedi engine => paramedic engine", "aml {n} => Ambulance {n}", "amiel {n} => Ambulance {n}", "amulance {n} => Ambulance {n}", "amulim {n} => Ambulance {n}", "ambulant {n} => Ambulance {n}", "ambuling {n} => Ambulance {n}",
    "permanent engine {n} => Paramedic Engine {n}", "express squad {n} => Rescue Squad {n}",
    "amblin {n} => Ambulance {n}", "amplen {n} => Ambulance {n}", "inculant {n} => Ambulance {n}", "amul and {n} => Ambulance {n}", "medix {n} => Medic {n}", "box air {n} => Box Area {n}",
    "ambulatory {n} => Ambulance {n}", "amoson {n} => Ambulance {n}", "ambulent {n} => Ambulance {n}", "amulant {n} => Ambulance {n}",
    "6th person bls => sick person, BLS", "6th person => sick person", "sixth person => sick person", "indra person => injured person", "injure person => injured person", "injury person => injured person", "interpress from a fall => injured person from a fall", "hbls => BLS", "als one => ALS 1", "custain als{n} => chest pain, ALS{n}", "fox area {n} => Box Area {n}", "book area {n} => Box Area {n}", "parabetic engine => paramedic engine", "equestrian engine => paramedic engine", "maddox {n} => Medic {n}",
    "interperson from a fall => injured person from a fall", "inter person from a fall => injured person from a fall", "interperson from all => injured person from a fall", "inter person from all => injured person from a fall",
    "interperson form of fall => injured person from a fall", "interpretive form of fall => injured person from a fall", "interpretation from a fall => injured person from a fall",
];

struct Rule {
    pattern: Regex,
    correct: String,
}

/// `loose` also takes hyphens between words and in numbers, as speech engines write both. Our own rules say exactly what they mean.
fn parse(line: &str, loose: bool) -> Option<Rule> {
    let line = line.split(" #").next().unwrap_or(line);
    let (heard, correct) = line.split_once("=>")?;
    let (heard, correct) = (heard.trim(), correct.trim());
    let (at_start, heard) = heard.strip_prefix('^').map_or((false, heard), |h| (true, h.trim()));
    if heard.is_empty() || heard.len() > 200 {
        return None;
    }
    let words: Vec<String> = heard.split_whitespace().map(|w| w.split("{n}").map(regex::escape).collect::<Vec<_>>().join(if loose { r"(\d+(?:-\d+)*)" } else { r"(\d+)" })).collect();
    let is_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '{' || c == '}');
    let edge = |on: bool| if on { r"\b" } else { "" };
    let start = if at_start { r"(?:^|[.!?]\s+)" } else { "" };
    let pattern = format!("{start}(?P<all>{}{}{})", edge(is_word(heard.chars().next())), words.join(if loose { r"(?:,?\s+|-)" } else { r",?\s+" }), edge(is_word(heard.chars().last())));
    Some(Rule { pattern: RegexBuilder::new(&pattern).case_insensitive(true).size_limit(1 << 20).build().ok()?, correct: correct.into() })
}

/// Rules as written, and ready to use.
type Kept = Option<(Vec<String>, Arc<Vec<Rule>>)>;

/// The rules seldom change, so the parsed ones are kept.
fn parsed(rules: &[String]) -> Arc<Vec<Rule>> {
    static LAST: Mutex<Kept> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((from, made)) = &*last
        && from == rules
    {
        return made.clone();
    }
    // The person's own come first, so they win over ours.
    let made = Arc::new(rules.iter().filter_map(|r| parse(r, true)).chain(EVERYWHERE.iter().filter_map(|r| parse(r, false))).collect::<Vec<_>>());
    *last = Some((rules.to_vec(), made.clone()));
    made
}

pub(crate) fn apply(text: &str, rules: &[String]) -> String {
    let rules = parsed(rules);
    let mut found: Vec<(usize, usize, String)> = vec![];
    for rule in rules.iter() {
        for m in rule.pattern.captures_iter(text) {
            let Some(all) = m.name("all") else { continue };
            let mut correct = rule.correct.clone();
            for number in m.iter().skip(2).flatten() {
                correct = correct.replacen("{n}", number.as_str(), 1);
            }
            if starts_sentence(&text[..all.start()]) {
                correct = capitalized(&correct);
            }
            found.push((all.start(), all.end(), correct));
        }
    }
    // Stable sort: equal lengths keep rule order.
    found.sort_by_key(|(a, b, _)| std::cmp::Reverse(b - a));
    let mut chosen: Vec<(usize, usize, String)> = vec![];
    for f in found {
        if chosen.iter().all(|c| f.1 <= c.0 || f.0 >= c.1) {
            chosen.push(f);
        }
    }
    chosen.sort_by_key(|c| c.0);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (a, b, correct) in chosen {
        out.push_str(&text[at..a]);
        out.push_str(&correct);
        at = b;
    }
    out.push_str(&text[at..]);
    out
}

fn starts_sentence(before: &str) -> bool {
    before.trim_end().chars().last().is_none_or(|c| ".!?".contains(c))
}
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fix(text: &str, rules: &[&str]) -> String {
        apply(text, &rules.iter().map(|r| r.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn whole_words_numbers_and_sentence_starts() {
        assert_eq!(fix("Reedy Drive, not Reedyville.", &["reedy => Reedie"]), "Reedie Drive, not Reedyville.");
        assert_eq!(fix("Medics 40 and medics 7", &["medics {n} => Medic {n}  # one crew"]), "Medic 40 and Medic 7");
        assert_eq!(fix("Psalm 5-4, Cypress-Wood", &["Psalm {n} => Sam {n}", "cypress wood => Cypresswood"]), "Sam 5-4, Cypresswood");
        assert_eq!(fix("e716 to a 7", &["E{n} => Engine {n}"]), "Engine 716 to a 7");
        assert_eq!(fix("Pain for 5. Pain for 6, pain for 7", &["^pain for => Paint Fork"]), "Paint Fork 5. Paint Fork 6, pain for 7");
        assert_eq!(fix("In route. Unit in route", &[]), "En route. Unit en route");
        assert_eq!(fix("Six-Person VLS Routine, Amos 742, Amul and 726", &[]), "Sick person BLS routine, Ambulance 742, Ambulance 726");
        assert_eq!(fix("Montgomery Avenue 742, Bravo. What hospital are you transporting to?", &["montgomery avenue {n} bravo => Montgomery, Ambulance {n} Bravo"]), "Montgomery, Ambulance 742 Bravo. What hospital are you transporting to?");
        for name in ["Animal 12 on scene", "Paramount 5", "Montgomery Avenue 742, Bravo"] {
            assert_eq!(fix(name, &[]), name, "a real name somewhere");
        }
        assert_eq!(fix("Okay, Permanent Engine 711.", &[]), "Okay, Paramedic Engine 711.");
        assert_eq!(fix("Express Squad 742, Bravo", &[]), "Rescue Squad 742, Bravo");
        assert_eq!(fix("8200 Montgomery Avenue, Engine 706", &[]), "8200 Montgomery Avenue, Engine 706");
        assert_eq!(fix("New Carlyle Pass Rd, 6th person BLS. Ambulan 7-08, respond 7-1, Fox Area 29", &[]), "New Carlyle Pass Rd, sick person, BLS. Ambulance 7-08, respond 7-1, Box Area 29");
    }

    #[test]
    fn longest_wins_and_results_stay_put() {
        assert_eq!(fix("a b c", &["a => b", "b => c", "a b => X"]), "X c");
        assert_eq!(fix("a", &["a => b", "b => c"]), "B");
        assert_eq!(fix("cost (", &["nonsense", "=> x", "( => paren", "x{n => y"]), "cost paren");
    }
}
