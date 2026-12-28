//! A whole web page, selected and copied: menus, sites, frequencies, advertisements and all.
//!
//! RadioReference gives every talkgroup in decimal and in hex, side by side. A line counts only when the two agree,
//! which nothing else on the page does, so there's no need to select just the tables.

use super::{Parsed, TalkgroupImport, TgRow};
use std::collections::HashMap;

/// A row can be broken over a few lines by the badges in it.
const MAX_LINES_PER_ROW: usize = 4;
const MAX_HEADING: usize = 90;
/// Text of links and buttons beside a heading, copied along with it.
const BESIDE_HEADING: [&str; 3] = ["view talkgroup category details", "copy", "download"];
pub(super) const TAGS: [&str; 22] = [
    "law dispatch", "law tac", "law talk", "fire dispatch", "fire-tac", "fire-talk", "ems dispatch", "ems-tac", "ems-talk", "multi-dispatch", "multi-tac", "multi-talk",
    "public works", "interop", "emergency ops", "hospital", "corrections", "security", "transportation", "schools", "utilities", "other",
];

/// None when it isn't such a page.
pub(super) fn parse(text: &str) -> Option<Parsed> {
    let lines = joined(text.lines().map(cells).collect());
    let mut out = TalkgroupImport::default();
    let mut at = HashMap::new();
    // Where headings have their Copy button, other lone lines are only remarks.
    let marked = lines.iter().any(|l| as_heading(l).is_some_and(|h| h.1));
    let mut heading = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        i += 1;
        let Some((id, first)) = start(line) else {
            if let Some(name) = system_name(line, lines.get(i)) {
                out.system_name = name;
            } else if let Some((h, _)) = as_heading(line).filter(|h| h.1 || !marked) {
                heading = h;
            }
            continue;
        };
        let mut rest: Vec<&str> = line[first..].to_vec();
        for _ in 1..MAX_LINES_PER_ROW {
            let Some(next) = lines.get(i).filter(|n| words(&rest) < 2 && start(n).is_none()) else { break };
            rest.extend(next);
            i += 1;
        }
        let Some((label, name, tag, group)) = columns(&rest) else { continue };
        let row = TgRow::new(id, &label, &name, &tag, if group.is_empty() { &heading } else { &group });
        // The same number again: the later line counts, in the earlier one's place.
        let n = *at.entry(id).or_insert(out.talkgroups.len());
        if n == out.talkgroups.len() { out.talkgroups.push(row) } else { out.talkgroups[n] = row }
    }
    out.system_key = out.system_name.to_lowercase();
    (!out.talkgroups.is_empty()).then(|| Parsed { kind: "web_page".into(), systems: vec![out], notes: vec![] })
}

/// A live feed's badge can push the rest of its row to the next line: "4407", then "ONLINE", the hex form and so on.
fn joined(lines: Vec<Vec<&str>>) -> Vec<Vec<&str>> {
    let mut out: Vec<Vec<&str>> = Vec::with_capacity(lines.len());
    for line in lines {
        let rest = if line.first().is_some_and(|c| is_feed_badge(c)) { &line[1..] } else { &line[..] };
        if let (Some([number]), Some(hex)) = (out.last().map(Vec::as_slice), rest.first()) && start(&[number, hex]).is_some() {
            let mut whole = vec![*number];
            whole.extend(rest);
            out.pop();
            out.push(whole);
        } else {
            out.push(line);
        }
    }
    out
}
fn is_feed_badge(c: &str) -> bool {
    matches!(c.to_ascii_lowercase().as_str(), "online" | "offline" | "live")
}

/// Browsers put a tab between cells. Some phones only leave spaces.
fn cells(line: &str) -> Vec<&str> {
    if line.contains('\t') { line.split('\t').map(str::trim).collect() } else { line.split("  ").map(str::trim).filter(|c| !c.is_empty()).collect() }
}

/// The number and where the cells after its hex form begin.
fn start(row: &[&str]) -> Option<(i64, usize)> {
    let pair = |dec: &str, hex: &str| -> Option<i64> {
        // A live feed's badge sticks to the number: "4407Online".
        let digits = dec.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
        let badge = dec[digits.len()..].trim();
        let id: i64 = digits.parse().ok().filter(|i| *i > 0)?;
        ((badge.is_empty() || is_feed_badge(badge)) && i64::from_str_radix(hex, 16) == Ok(id)).then_some(id)
    };
    (0..row.len().saturating_sub(1).min(3)).find_map(|i| Some((pair(row[i], row[i + 1])?, i + 2)))
}

fn is_encryption_badge(c: &str) -> bool {
    matches!(c.to_ascii_lowercase().as_str(), "enc" | "encrypted" | "partial enc")
}
/// "D", "DE", "Te", also with the badge stuck to it: "TEnc".
fn is_mode(c: &str) -> bool {
    let c = c.to_ascii_uppercase();
    matches!(c.strip_suffix("ENC").unwrap_or(&c).trim(), "D" | "A" | "T" | "E" | "M" | "DE" | "TE" | "AE" | "ME" | "TD")
}
/// Cells with something to say: not empty, a badge or the mode.
fn words(row: &[&str]) -> usize {
    row.iter().filter(|c| !c.is_empty() && !is_encryption_badge(c) && !is_mode(c)).count()
}

/// (alpha tag, description, tag, category), whichever side of the alpha tag the mode is on.
fn columns(row: &[&str]) -> Option<(String, String, String, String)> {
    let mut row: Vec<&str> = row.iter().copied().filter(|c| !is_encryption_badge(c)).collect();
    if let Some(mode) = row.iter().take(2).position(|c| is_mode(c)) {
        row.remove(mode);
    }
    if words(&row) == 0 {
        return None;
    }
    // A row broken by a badge starts its second half with an empty cell.
    if row.len() > 3 && row[0].is_empty() && row.last().is_some_and(|c| !c.is_empty()) {
        row.remove(0);
    }
    let cell = |i: usize| row.get(i).copied().unwrap_or_default().to_string();
    Some((if cell(0).is_empty() { cell(1) } else { cell(0) }, cell(1), cell(2), cell(3)))
}

fn system_name(row: &[&str], next: Option<&Vec<&str>>) -> Option<String> {
    let first = row.first()?.trim_end_matches(':');
    if !first.eq_ignore_ascii_case("system name") {
        return None;
    }
    let same_line = row.iter().skip(1).find(|c| !c.is_empty());
    same_line.or_else(|| next?.iter().find(|c| !c.is_empty())).map(|s| s.to_string())
}

/// The text, and whether a heading's button was copied with it.
fn as_heading(row: &[&str]) -> Option<(String, bool)> {
    let mut marked = row.iter().any(|c| BESIDE_HEADING.contains(&c.to_ascii_lowercase().as_str()));
    let mut filled = row.iter().filter(|c| !c.is_empty() && !BESIDE_HEADING.contains(&c.to_ascii_lowercase().as_str()));
    let (Some(only), None) = (filled.next(), filled.next()) else { return None };
    let mut h = only.trim();
    for extra in BESIDE_HEADING {
        let cut = h.len().saturating_sub(extra.len());
        if h.is_char_boundary(cut) && h[cut..].eq_ignore_ascii_case(extra) {
            h = h[..cut].trim_end();
            marked = true;
        }
    }
    (h.len() > 2 && h.len() <= MAX_HEADING && !TAGS.contains(&h.to_ascii_lowercase().as_str())).then(|| (h.to_string(), marked))
}

/// A county's page, which lists its radio systems but none of their talkgroups.
pub(super) fn is_county_page(text: &str) -> bool {
    text.contains("Trunked Systems") && text.contains("Entity Type")
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::Service;

    /// Laid out like a system's page, with made-up names.
    const PAGE: &str = "Skip to main content\n\nHome\nDatabase\nForums\nLogged in as someone, 2 messages\n\
        System Name:\tSample County Radio\nLocation:\tSampleton, XX\nSystem Type:\tProject 25 Phase II\nSystem ID:\tSysid: 1A5 WACN: BEE00\n\
        System Frequencies\nRFSS\tSite\tName\tCounty\tFreqs\n1 (1)\t001 (1)\tSimulcast\tSample\t851.0125c\t852.2375\n101\t102\tTower\t771.10625c\n\
        System Talkgroups\nView All Talkgroups\nCounty Fire and RescueCopy\nDEC\tHEX\tMode\tAlpha Tag\tDescription\tTag\n\
        101\t065\tD\tFD Disp 1\tDispatch North\tFire Dispatch\n4407Online\t1137\tT\tFD Tac 7\tFireground 7\tFire-Tac\n\
        Police\tView Talkgroup Category Details\nDEC\tHEX\tMode\tAlpha Tag\tDescription\tTag\n\
        201\t0c9\tDEnc\tPD Disp 3\tDistrict 3 Dispatch\tLaw Dispatch\n202\t0ca\tT\nENC\n\tPD Tac 3\tDistrict 3 Tactical\tLaw Tac\n203\tcb\tTE\t\tDetectives\tLaw Talk\n\
        About Us\tContact\nCopyright 2026\n";

    #[test]
    fn a_whole_page_gives_only_its_talkgroups() {
        let p = parse(PAGE).unwrap();
        let s = &p.systems[0];
        let t: Vec<_> = s.talkgroups.iter().map(|t| (t.tgid, t.label.as_str(), t.name.as_str(), t.tag.as_str(), t.group.as_str())).collect();
        assert_eq!(s.system_name, "Sample County Radio");
        assert_eq!(t, [
            (101, "FD Disp 1", "Dispatch North", "Fire Dispatch", "County Fire and Rescue"),
            (4407, "FD Tac 7", "Fireground 7", "Fire-Tac", "County Fire and Rescue"),
            (201, "PD Disp 3", "District 3 Dispatch", "Law Dispatch", "Police"),
            (202, "PD Tac 3", "District 3 Tactical", "Law Tac", "Police"),
            (203, "Detectives", "Detectives", "Law Talk", "Police"),
        ]);
        assert_eq!((s.talkgroups[0].service, s.talkgroups[2].service), (Service::Fire, Service::Police));
    }

    #[test]
    fn a_feed_badge_on_its_own_line() {
        let text = "Fire Copy \nAll units meet on 4408.\n4407\nONLINE\t1137\tD\tFD Disp\tFire/EMS Dispatch\tFire Dispatch\n4408\t1138\tD enc\tFD 2\tSecond\tFire-Tac\n453\nsomething\telse\n";
        let t = &parse(text).unwrap().systems[0].talkgroups;
        assert_eq!((t.len(), t[0].tgid, t[0].label.as_str(), t[0].group.as_str(), t[1].label.as_str()), (2, 4407, "FD Disp", "Fire", "FD 2"));
    }

    #[test]
    fn windows_line_ends_and_other_text() {
        assert_eq!(parse(&PAGE.replace('\n', "\r\n")).unwrap().systems[0].talkgroups.len(), 5);
        assert!(parse("Decimal,Hex,Alpha Tag\n101,65,A\n").is_none(), "files are read elsewhere");
        assert!(parse("").is_none() && parse("10\t20\t30\n1\t2\t3").is_none());
    }
}
