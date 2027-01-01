//! What speech engines make of an address or a crew, put right where the words around it leave no doubt:
//! "Hartford, Nain, Cross Street" is Hartford Lane, "Paramount again 723," Paramedic Engine 723. Only for reading; the transcript stays as it was heard.

use regex::{Captures, Regex};
use std::borrow::Cow;
use std::sync::LazyLock;

const SOUNDS_LIKE: &str = "Maine|Main|Nain|Mayne|Lain|Layne|Nane|Tera|Terra|Terran|Terrence|Terrance|Corp|Corps|Cork|Quart|Rowe";

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}
fn kind(heard: &str) -> &'static str {
    match heard.to_lowercase().as_str() {
        "tera" | "terra" | "terran" | "terrence" | "terrance" => "Terrace",
        "corp" | "corps" | "cork" | "quart" => "Court",
        "rowe" => "Road",
        _ => "Lane",
    }
}
/// "North Main" and "Old Main" are streets of their own.
fn is_main(name: &str, heard: &str) -> bool {
    heard.eq_ignore_ascii_case("main") && matches!(name.to_lowercase().as_str(), "north" | "south" | "east" | "west" | "old" | "upper" | "lower")
}

/// Only for what "paramedic engine" is known to turn into, so "paramedics to 120, Main Street" stays what it is.
fn medic(c: &Captures) -> String {
    let word = c.get(2).map_or("", |m| m.as_str()).to_lowercase();
    let is_garbled = !matches!(c[1].to_lowercase().as_str(), "paramedic" | "paramedics" | "parameter");
    let rig = match word.as_str() {
        "ambulance" | "tower" | "truck" | "squad" | "ladder" | "engine" => title(&word),
        "power" => "Tower".into(),
        "cain" | "caine" | "again" | "against" | "agent" | "iget" | "cdn" | "cadet" | "cronin" | "editing" | "naked" | "hidded" | "anton" | "anvile" => "Engine".into(),
        "" | "to" | "in" if is_garbled => "Engine".into(),
        _ => return c[0].into(),
    };
    format!("Paramedic {rig} {}{}", &c[3], &c[4])
}
fn title(w: &str) -> String {
    w[..1].to_uppercase() + &w[1..]
}

/// The hundred block read with a cross street: the best there is when the address itself has no number, one too many when it has.
fn block(c: &Captures, number: usize, before: &str) -> String {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"\b\d{3,5}\b[^.]{0,60}$"));
    let start = c.get(0).map_or(0, |m| m.start());
    if NUMBER.is_match(&before[..start]) { String::new() } else { c.get(number).map_or_else(String::new, |m| m.as_str().into()) }
}

/// "Inner loop 495, Hartford Road, Tillery Pike", "Northbound Interstate 270, B2, Route 28, Tillery Rd": a crash on a freeway is read out with
/// the two exits it is between, and those small words are the first to get lost. By itself a number is no freeway; which way round or which way along makes it one.
static FREEWAY: LazyLock<Regex> = LazyLock::new(|| {
    let kind = "(?:Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Highway|Hwy|Pike|Parkway|Pkwy|Street|St|Way|Turnpike)";
    let numbered = r"(?:(?:Interstate|Route|I|US)[ -]\d{1,3})";
    let street = format!(r"(?:{numbered}|(?:St\. )?(?:[A-Z][A-Za-z']+ ){{1,3}}{kind}\b)");
    let loose = format!(r"(?:{street}|\d{{2,3}}|(?:[A-Z][A-Za-z']+ ?){{1,3}}\b)");
    let round = r"(?:\b(?:[Ii]nner|[Oo]uter|[Pp]ower|[Cc]ooperative)[ -]?[Ll]oop|\b(?:[Ii]nter|[Ii]nner|[Oo]uter)(?:loop|loof|lo|no|lip)|\b(?:[Nn]orth|[Ss]outh|[Ee]ast|[Ww]est)bound)[,.]? (?:of )?(?:the )?";
    re(&format!(r"({round})?(\b(?:Interstate|I)[ -])?\b(\d{{2,3}})[,.]? (?:(?:and )?(?:between|B2|B-2),? ({loose})(?:,? and,? |, )({loose})|({street})(?:,? and,? |, )({street}))"))
});
fn freeway(c: &Captures, said: &str) -> String {
    let part = |i: usize| c.get(i).map_or("", |m| m.as_str().trim());
    let (a, b) = if c.get(4).is_some() { (part(4), part(5)) } else { (part(6), part(7)) };
    // "13000, I-11, Hartford Rd" is a house number that was corrected.
    let is_address = part(1).is_empty() && said[..c.get(0).map_or(0, |m| m.start())].trim_end_matches([' ', ',']).ends_with(|x: char| x.is_ascii_digit());
    if is_address || part(1).is_empty() && part(2).is_empty() || a == b || [a, b].iter().any(|s| s.starts_with("Cross ") || UNIT.is_match(s)) {
        return c[0].into();
    }
    let road = |s: &str| if s.bytes().all(|b| b.is_ascii_digit()) { format!("Route {s}") } else { s.to_string() };
    let class = if part(2).is_empty() { "Route " } else { "Interstate " };
    // "Northbound" stays out: beside a number it would be taken for the whole name.
    format!("{}{class}{} between {} and {}", if part(1).to_lowercase().contains("bound") { "" } else { "loop, " }, &c[3], road(a), road(b))
}
/// Whether "Carl" in "4200 Hartford Road, room 103, Carl Street, Tillery Drive" can be nothing but "Cross".
fn is_cross(address: &str, between: &str, word: &str) -> bool {
    static OTHER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(?:cross|and|at|to|near|from|between|street|st|avenue|ave|road|rd|drive|dr|lane|ln|court|ct)\b"));
    // "4200 Hartford Road, 4300 Elm Street" is a second address. "Room 103, Carl Street" is not.
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?:^|\b([a-z]+)\.?),? #?\d+,?$"));
    static FLAT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^(?:number|no|unit|room|apartment|apt|suite|floor|building|lot|bed|department)$"));
    let is_numbered = NUMBER.captures(between.trim_end()).is_some_and(|c| c.get(1).is_none_or(|w| !FLAT.is_match(w.as_str())));
    word != "Cross" && !address.contains(word) && !OTHER.is_match(between) && !is_numbered
}
/// Crews are read out right after the place.
static UNIT: LazyLock<Regex> = LazyLock::new(|| re(r"^(?:Ambulance|Engine|Paramedic|Medic|Truck|Rescue|Tower|Squad|Ladder|Battalion|Chief|Box|Respon\w+|Personal|Local)\b"));

/// "Ambient 742, proceed", "Amlon 742, Bravo", "Matic 731": the crews of a fire channel as speech engines write them. Any word that
/// starts like "ambulance" is one, but for those that are words people do say before a number.
pub fn crews(said: &str) -> Cow<'_, str> {
    const WORDS: &[&str] = &["american", "amtrak", "amoco", "amherst", "amber", "amy", "amen", "amanda", "among", "amid", "amazon", "amelia", "ambassador", "ambulance", "ambulances", "ambulatory"];
    static CREW: LazyLock<Regex> = LazyLock::new(|| re(r"(\b\d{4,5} )?\b(?:(A[Mm][A-Za-z']{2,10}|Emblem|Annual|Anvil|Antelope|Anneville|Analyst|Angulan(?:ce)?|Anilance|Abulance|Avalon)|(Matic|Madic|Madx|Medec|Medric|Medican|Medick)) (\d{3})([A-Z]?(?:[,.?]|$| (?:and|is|on|to|in|respond|proceed)))"));
    CREW.replace_all(said, |c: &Captures| {
        // "2600 Amherst 704" is some address.
        if c.get(1).is_some() || c.get(2).is_some_and(|w| WORDS.contains(&w.as_str().to_lowercase().as_str())) {
            return c[0].to_string();
        }
        format!("{} {}{}", if c.get(2).is_some() { "Ambulance" } else { "Medic" }, &c[4], &c[5])
    })
}

pub fn mend(said: &str) -> Cow<'_, str> {
    static CUT: LazyLock<Regex> = LazyLock::new(|| re(r"\b(\d{1,3}), [Oo0](\d), ([A-Z][a-z])"));
    // "9014Hartford Road": written without the space.
    static GLUED: LazyLock<Regex> = LazyLock::new(|| re(r"\b(\d{3,5})([A-Z][a-z]{3,})"));
    // "Engine 2, pursuit 7 Alpha 1": nobody chases a radio channel, it was "proceed".
    static PROCEED: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bpursuit(,? (?:on |to )?(?:talk ?group|\d{1,2},? ?(?:alpha|bravo|charlie|delta)\b|\d{3},? box))"));
    // "1200 Hartford Road, Union 302, Cross Street": a flat.
    static UNION: LazyLock<Regex> = LazyLock::new(|| re(r"\bUnion,? ((?:No\. ?|Number )?\d{1,4} ?[A-Z]?,? Cross)\b"));
    static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| re(r"\b(\d{1,2})000, (\d{3}), ([A-Za-z])"));
    // "136, 18, Hartford Lane, Cross Street" is 13618, unless the numbers are a box area.
    static HALVES: LazyLock<Regex> = LazyLock::new(|| re(r"(\b[Aa]rea,? )?\b(\d{2,3}), (\d{2}), ((?:[A-Z][a-z']+,? ){1,3}[Cc]ross [Ss]t)"));
    static ANN: LazyLock<Regex> = LazyLock::new(|| re(r"\b(Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Highway|Hwy|Pike|Parkway|Pkwy), Ann, ([A-Z])"));
    // Two streets and nothing else for a place: where they meet.
    static CORNER: LazyLock<Regex> = LazyLock::new(|| {
        let street = r"((?:[A-Z][a-z]+ ){1,3}(?:Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Highway|Hwy|Pike|Parkway|Pkwy|Street|St|Way))";
        re(&format!(r"(^|(?:^|\. |, )(?:In the )?[Aa]rea (?:of )?|\. ){street}, {street}([,.])"))
    });
    static MEDIC: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\b(para(?:medi(?:[a-rt-z]\w*)?|met(?:ic|ric|er)|mount|manage|min|lytic|lympi\w+|nac|dec)),?(?: ([a-z]+))?,? (\d{3}|\d-?\d-?\d)([,.]|$| and\b| (?:respond|proceed))"));
    // "3640, Tillery Court, Ross Street, Elmgate Drive" and "4200, Hartford Drive, Street Marigold Way": what is left of "Cross Street".
    static ROSS: LazyLock<Regex> = LazyLock::new(|| re(r"\b(\d{3,5},? (?:[A-Z][A-Za-z']+ ){1,3}[A-Z][A-Za-z']+,) (?:Ross (?:Street|St\.?),?|Street,?) ((?:[A-Z][a-z']+ ){1,3}(?:Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Terrace|Way|Circle|Parkway|Pkwy)\b)"));
    // The same between two streets that both say what they are, or before a numbered one: "4200 Hartford Road, Number 3, Crosser Tillery Lane", "Ross Street, 51st Avenue".
    static HALF: LazyLock<Regex> = LazyLock::new(|| {
        let kind = "(?:Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Terrace|Way|Circle|Street|St|Highway|Hwy|Pike|Parkway|Pkwy|Turn)";
        let name = r"(?:[A-Z][A-Za-z']+ ){1,3}";
        let heard = r"(?:(?:Cross(?:y|er|ley|hut|hick|ring|roop|street|fit|Fit|t Street|t St\.?| Chute| Trip)|Crawford)|(?:Ross|Croft|Off|Prof|Proff|Crawl|Grass|Mme|Room Cross|South Cross|Frost|Crop|Corp|Crock|Rock|Crash|Crest|Christ|Crabbe|Crosby|Corral|Carrush|Crocourt|Grush|Cuff|Call|Carr) (?:Street|St\b\.?))";
        re(&format!(r"(\b\d{{2,5}},? (?:{name}|\d{{1,3}}(?:st|nd|rd|th) ){kind}\b\.?(?:,? (?:[Nn]umber|[Uu]nit|[Nn]o\.?|[Aa]partment),? [A-Z]?\d+(?: [A-Z]\b)?)?),? {heard},? ((?:{name}|\d{{1,3}}(?:st|nd|rd|th) ){kind}\b)"))
    });
    // Whatever it was heard as, "Carl Street" or "Craw St. of": one word and "Street" between a whole address and another
    // road is what is left of "Cross Street", also after the flat: "4200 Hartford Road, room 103, Carl St, Tillery Drive".
    static WORD: LazyLock<Regex> = LazyLock::new(|| {
        let kind = "(?:Avenue|Ave|Road|Rd|Boulevard|Blvd|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Terrace|Way|Circle|Street|St|Highway|Hwy|Pike|Parkway|Pkwy|Turn)";
        let road = format!(r"(?:[A-Z][A-Za-z']+ ){{1,3}}{kind}\b");
        re(&format!(r"(\b\d{{3,5}},? {road})\.?([^.]{{0,45}}?)[,.]? ([A-Z][a-z]+) (?:Street|Strait|St)\b\.?,?(?: of)?,? ({road})"))
    });
    static CROSS: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\bcross (?:street|st|3)\b"));
    // The street right before "Cross Street", after its number.
    static BEFORE: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(\d,? (?:[A-Z][A-Za-z']+ ){{0,2}})([A-Z][A-Za-z']+),? ({SOUNDS_LIKE})(,? [Cc]ross (?:[Ss]treet|[Ss]t|3)\b)")));
    // The cross street itself, up to the next pause; a block number may be read with it.
    static AFTER: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"([Cc]ross (?:[Ss]treet|[Ss]t|3)),? (\d{{3,5}}, )?((?:[A-Z][A-Za-z']+ ){{0,2}})([A-Z][A-Za-z']+),? ({SOUNDS_LIKE})([,.]|$)")));
    static THREE: LazyLock<Regex> = LazyLock::new(|| re(r"\bCross 3, (\d{3,5}, )?([A-Z][a-z])"));

    // "Boxer 812", "Vox Area 110", "Box Fair 334".
    static BOX: LazyLock<Regex> = LazyLock::new(|| re(r"\b(?:Box(?:er|ster|ca)|(?:Bot|Vox|Fox|Brock|Knox|Rock|Back|Black|Boss)[ -]Area|Box[ -]Fair),? (\d)"));

    let mut out = Cow::Borrowed(said);
    let mut apply = |r: &Regex, with: &dyn Fn(&Captures, &str) -> String| {
        if let Cow::Owned(s) = r.replace_all(&out, |c: &Captures| with(c, &out)) {
            out = Cow::Owned(s);
        }
    };
    apply(&GLUED, &|c, _| format!("{} {}", &c[1], &c[2]));
    apply(&PROCEED, &|c, _| format!("proceed{}", &c[1]));
    apply(&UNION, &|c, _| format!("Unit {}", &c[1]));
    apply(&BOX, &|c, _| format!("Box Area {}", &c[1]));
    apply(&ANN, &|c, _| format!("{} and {}", &c[1], &c[2]));
    apply(&CORNER, &|c, _| if c[2] == c[3] || c[3].starts_with("Cross ") { c[0].to_string() } else { format!("{}{} and {}{}", &c[1], &c[2], &c[3], &c[4]) });
    apply(&FREEWAY, &|c, said| freeway(c, said));
    apply(&MEDIC, &|c, _| medic(c));
    apply(&ROSS, &|c, _| format!("{} Cross Street, {}", &c[1], &c[2]));
    apply(&HALF, &|c, _| format!("{}, Cross Street, {}", &c[1], &c[2]));
    apply(&WORD, &|c, _| if is_cross(&c[1], &c[2], &c[3]) { format!("{}{}, Cross Street, {}", &c[1], &c[2], &c[4]) } else { c[0].to_string() });
    if !CROSS.is_match(said) && !WORD.is_match(said) && !ROSS.is_match(said) && !HALF.is_match(said) {
        return out;
    }
    // "52, O1, Hartford" is 5201. A box area is read the same way, but no name follows that.
    apply(&CUT, &|c, _| format!("{}0{}, {}", &c[1], &c[2], &c[3]));
    apply(&THOUSANDS, &|c, _| format!("{}{}, {}", &c[1], &c[2], &c[3]));
    apply(&HALVES, &|c, _| if c.get(1).is_some() { c[0].to_string() } else { format!("{}{}, {}", &c[2], &c[3], &c[4]) });
    apply(&BEFORE, &|c, _| if is_main(&c[2], &c[3]) { c[0].to_string() } else { format!("{}{} {}{}", &c[1], &c[2], kind(&c[3]), &c[4]) });
    apply(&AFTER, &|c, said| if is_main(&c[4], &c[5]) || &c[5] == "Maine" && c[0].contains(", Maine") && &c[6] != "," { c[0].to_string() } else { format!("Cross Street, {}{}{} {}{}", block(c, 2, said), &c[3], &c[4], kind(&c[5]), &c[6]) });
    apply(&THREE, &|c, said| format!("Cross Street, {}{}", block(c, 1, said), &c[2]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crew_by_any_name() {
        for (said, want) in [
            ("Ambient 742, proceed on 7 Alpha 1", "Ambulance 742, proceed on 7 Alpha 1"), ("Engine 712 and Amlon 742, Bravo, respond", "Engine 712 and Ambulance 742, Bravo, respond"), ("Matic 731 on scene", "Medic 731 on scene"), ("ALS1, Amlon 742, respond", "ALS1, Ambulance 742, respond"),
            ("Amtrak 742, copy", "Amtrak 742, copy"), ("2600 Amberly 704, respond", "2600 Amberly 704, respond"), ("the ambient 70 degrees", "the ambient 70 degrees"), ("Amos 42, copy", "Amos 42, copy"), ("Ambulance 742, copy", "Ambulance 742, copy"),
        ] {
            assert_eq!(crews(said), want, "{said}");
        }
    }

    #[test]
    fn only_where_there_is_no_doubt() {
        for (said, want) in [
            ("Local alarm, 12503, Hartford, Nain, Cross Street, 3000, Tillery, Nain, Investigation", "Local alarm, 12503, Hartford Lane, Cross Street, Tillery Lane, Investigation"),
            ("17000, 101, Hartford Drive, unit 7, cross street, Tillery Road", "17101, Hartford Drive, unit 7, cross street, Tillery Road"),
            ("Tillery North, Cross 3, 4400, Hartford, Maine, Investigation", "Tillery North, Cross Street, 4400, Hartford Lane, Investigation"),
            ("5203, Tillery North, Cross 3, 4400, Hartford, Maine, Investigation", "5203, Tillery North, Cross Street, Hartford Lane, Investigation"),
            ("Talk Group 8 Alpha 11, 136, 18, Hartford Turn, Cross Street, Tillery Way, Box", "Talk Group 8 Alpha 11, 13618, Hartford Turn, Cross Street, Tillery Way, Box"),
            ("Box Area 24, 18, Hartford Turn, Cross Street, Tillery Way", "Box Area 24, 18, Hartford Turn, Cross Street, Tillery Way"),
            ("Medic 725, Boxer 259, 1108. Vox Area 110, Box Fair 334", "Medic 725, Box Area 259, 1108. Box Area 110, Box Area 334"),
            ("Rock Area Road, the boxer was hurt", "Rock Area Road, the boxer was hurt"),
            ("Paramount again 723, Paramedi Cdn 841 and Ambulance 703", "Paramedic Engine 723, Paramedic Engine 841 and Ambulance 703"),
            ("Parametric Power 723, respond", "Paramedic Tower 723, respond"),
            ("Area of West Hartford Ave, Tillery Rd, injury collision", "Area of West Hartford Ave and Tillery Rd, injury collision"),
            ("Hartford Rd, Tillery Rd, assist", "Hartford Rd and Tillery Rd, assist"),
            ("Hartford Rd, Hartford Rd, copy", "Hartford Rd, Hartford Rd, copy"),
            ("12 Hartford Rd, Tillery Rd, copy", "12 Hartford Rd, Tillery Rd, copy"),
            ("3640, Tillery Court, Ross Street, Elmgate Drive, BLS", "3640, Tillery Court, Cross Street, Elmgate Drive, BLS"),
            ("4200, McHartford Drive, Street Marigold Way, BLS", "4200, McHartford Drive, Cross Street, Marigold Way, BLS"),
            ("4200 Ross Street, Tillery Drive", "4200 Ross Street, Tillery Drive"),
            ("4200, Hartford Avenue, Ross Street, 63rd Avenue, Box Area 12", "4200, Hartford Avenue, Cross Street, 63rd Avenue, Box Area 12"),
            ("319 Hartford Road, Number 3, Crosser Tillery Lane, BLS", "319 Hartford Road, Number 3, Cross Street, Tillery Lane, BLS"),
            ("4200, 63rd Avenue, Crossy Tillery Street, BLS", "4200, 63rd Avenue, Cross Street, Tillery Street, BLS"),
            ("4200 Hartford Road, Croft St, Tillery Drive", "4200 Hartford Road, Cross Street, Tillery Drive"),
            ("4200 Hartford Road, Number 3, Frost Street, Tillery Drive", "4200 Hartford Road, Number 3, Cross Street, Tillery Drive"),
            ("4200 Hartford Road, Call Street Tillery Court, BLS", "4200 Hartford Road, Cross Street, Tillery Court, BLS"),
            ("Hartford Road and Frost Street, Tillery Drive", "Hartford Road and Frost Street, Tillery Drive"),
            ("4200 Hartford Road, Room 103, Carl St, Tillery Drive, BLS", "4200 Hartford Road, Room 103, Cross Street, Tillery Drive, BLS"),
            ("4200 Hartford Road, 8th floor, Craw Street of Tillery Drive, BLS", "4200 Hartford Road, 8th floor, Cross Street, Tillery Drive, BLS"),
            ("4200 Hartford Road, 4300 Elm Street, Tillery Drive", "4200 Hartford Road, 4300 Elm Street, Tillery Drive"),
            ("4200 Hartford Road at Elm Street, Tillery Drive", "4200 Hartford Road at Elm Street, Tillery Drive"),
            ("4200 Hartford Road, number 3, Cross Street, Elm Street, Tillery Drive", "4200 Hartford Road, number 3, Cross Street, Elm Street, Tillery Drive"),
            ("4200 Hartford Road, Hartford Street, Tillery Drive", "4200 Hartford Road, Hartford Street, Tillery Drive"),
            ("4200 Hartford Road, Crosswood Drive", "4200 Hartford Road, Crosswood Drive"),
            ("4200 Crawford Drive, sick person", "4200 Crawford Drive, sick person"),
            ("Engine 74, Ross Street, Tillery Drive", "Engine 74, Ross Street, Tillery Drive"),
            ("Send paramedics to 120, Main Street", "Send paramedics to 120, Main Street"),
            ("Paramedic, male, 165, stable", "Paramedic, male, 165, stable"),
            ("4 Elm Street, Cross Street, Portland, Maine.", "4 Elm Street, Cross Street, Portland, Maine."),
            ("Paramedics to 120 Hartford Road", "Paramedics to 120 Hartford Road"),
            ("send a paramedic to 120 Hartford Road", "send a paramedic to 120 Hartford Road"),
            ("Paramount Drive 12, copy", "Paramount Drive 12, copy"),
            ("52, O1, Hartford Drive, Cross Street, Tillery Place, Box Area 31, 10", "5201, Hartford Drive, Cross Street, Tillery Place, Box Area 31, 10"),
            ("1418 Hartford Road, Cross Street, High Tillery Corp. Injured", "1418 Hartford Road, Cross Street, High Tillery Court. Injured"),
            ("Hartford Ave, Ann, Tillery Rd, BLS", "Hartford Ave and Tillery Rd, BLS"),
            ("120 North Main, Cross Street, East Main, sick person", "120 North Main, Cross Street, East Main, sick person"),
            ("120 Elm Street, Portland, Maine, Cross Street, Oak Street", "120 Elm Street, Portland, Maine, Cross Street, Oak Street"),
            ("St. Ann, Ann, copy", "St. Ann, Ann, copy"), ("Box Area 45, O5, Paramedic Ambulance 845", "Box Area 45, O5, Paramedic Ambulance 845"),
        ] {
            assert_eq!(mend(said), want);
        }
    }
}
