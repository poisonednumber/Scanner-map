//! Comma or tab separated lists, with or without a header, from a file or pasted.

use super::page::TAGS;
use super::{Parsed, TalkgroupImport, TgRow};

/// Which column holds what.
#[derive(Debug, Clone, Copy, Default)]
struct Columns {
    id: Option<usize>,
    hex: Option<usize>,
    label: Option<usize>,
    name: Option<usize>,
    tag: Option<usize>,
    group: Option<usize>,
    mode: Option<usize>,
    /// The ids are radios, not talkgroups.
    radios: bool,
}

/// Likeliest first.
const DELIMITERS: [u8; 4] = *b"\t,;|";
/// Radio ids are 24 bits; anything larger is a phone number or a date.
const MAX_ID: i64 = 0xFF_FFFF;

/// Line by line, so one stray quote can't swallow the rest of the file.
fn rows(text: &str) -> Vec<Vec<String>> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let sample = &lines[..lines.len().min(50)];
    let count = |d: u8| sample.iter().filter(|l| l.contains(char::from(d))).count();
    let Some(delimiter) = DELIMITERS.into_iter().find(|d| count(*d) * 2 >= sample.len().max(1)) else {
        return lines.into_iter().map(loose).collect();
    };
    let read = |line: &str| -> Vec<String> {
        let quoted = delimiter != b'\t' && line.matches('"').count().is_multiple_of(2);
        let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).delimiter(delimiter).quoting(quoted).from_reader(line.as_bytes());
        let row = reader.records().flatten().next().unwrap_or_default();
        row.iter().map(|c| if quoted || delimiter == b'\t' { c.trim() } else { c.trim().trim_matches('"') }.to_string()).collect()
    };
    lines.into_iter().map(read).collect()
}

/// A line without separators: columns kept apart by spaces, or "101 - Fire Dispatch".
fn loose(line: &str) -> Vec<String> {
    let wide: Vec<String> = line.split("  ").map(str::trim).filter(|c| !c.is_empty()).map(String::from).collect();
    if wide.len() > 1 {
        return wide;
    }
    let line = line.trim();
    let end = line.find(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '-')).unwrap_or(line.len());
    let name = line[end..].trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '-'));
    if id_of(&line[..end]).is_some() && !name.is_empty() { vec![line[..end].into(), name.into()] } else { vec![line.into()] }
}

/// "101", also as spreadsheets and people write it: "101.0", "TG 101", "#101", "0x65".
fn id_of(cell: &str) -> Option<i64> {
    let c = cell.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    let c = ["tgid", "tg", "#"].iter().find_map(|p| c.strip_prefix(p)).unwrap_or(&c).trim_start_matches([' ', ':', '-']);
    let id = if let Some(h) = c.strip_prefix("0x") { i64::from_str_radix(h, 16).ok()? } else { c.strip_suffix(".0").unwrap_or(c).parse().ok()? };
    (1..=MAX_ID).contains(&id).then_some(id)
}

fn header(row: &[String]) -> Option<Columns> {
    let mut c = Columns::default();
    for (i, cell) in row.iter().enumerate() {
        let cell = cell.to_lowercase();
        let slot = match cell.trim() {
            "dec" | "decimal" | "tgid" | "talkgroup" | "talkgroup id" | "talk group" | "talk group id" | "talkgroup number" | "tg id" | "tg number" | "id" | "number" | "tg" | "value" => &mut c.id,
            "unit" | "unit id" | "unitid" | "radio" | "radio id" | "rid" => {
                c.radios = true;
                &mut c.id
            }
            "hex" => &mut c.hex,
            "alpha tag" | "alphatag" | "alpha_tag" | "alpha" | "label" | "alias" | "short name" | "display name" => &mut c.label,
            "description" | "name" | "desc" | "long name" | "full name" | "channel" | "channel name" => &mut c.name,
            "tag" | "service" | "service type" | "type" | "function" => &mut c.tag,
            "category" | "group" | "county" | "agency" | "department" => &mut c.group,
            "mode" => &mut c.mode,
            _ => continue,
        };
        slot.get_or_insert(i);
    }
    let known = [c.label, c.name, c.tag, c.mode, c.hex].iter().flatten().count();
    ((c.id.is_some() || c.hex.is_some()) && known > 0).then_some(c)
}

fn is_mode(cell: &str) -> bool {
    matches!(cell.to_ascii_uppercase().as_str(), "D" | "A" | "T" | "E" | "M" | "DE" | "TE" | "AE" | "DM" | "TDMA" | "FDMA" | "DIGITAL" | "ANALOG")
}

/// Columns told apart by what's in them, whatever their order.
fn guess(rows: &[Vec<String>], file: &str) -> Columns {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let data: Vec<&Vec<String>> = rows.iter().filter(|r| r.iter().any(|c| id_of(c).is_some())).take(200).collect();
    let cell = |r: &Vec<String>, i: usize| r.get(i).cloned().unwrap_or_default();
    let mostly = |test: &dyn Fn(&Vec<String>) -> bool| data.iter().filter(|r| test(r)).count() * 2 > data.len();
    let file = file.to_lowercase();
    let radios = (file.contains("unit") || file.contains("radio")) && !file.contains("radioref");
    // The same number in decimal and in hex is the surest sign.
    let pair = (0..width).flat_map(|d| (0..width).map(move |h| (d, h))).find(|(d, h)| d != h && mostly(&|r| {
        let dec = id_of(&cell(r, *d));
        dec.is_some() && i64::from_str_radix(&cell(r, *h), 16).ok() == dec
    }));
    let different = |i: usize| {
        let all: Vec<i64> = data.iter().filter_map(|r| id_of(&cell(r, i))).collect();
        all.iter().collect::<std::collections::HashSet<_>>().len() * 5 >= all.len() * 4
    };
    let id = pair.map(|p| p.0).or_else(|| (0..width).find(|i| mostly(&|r| id_of(&cell(r, *i)).is_some()) && different(*i))).unwrap_or(0);
    let hex = pair.map(|p| p.1);
    let has_text = |c: &str| c.chars().any(char::is_alphabetic);
    let mut text: Vec<usize> = (0..width).filter(|i| *i != id && Some(*i) != hex && data.iter().any(|r| has_text(&cell(r, *i)))).collect();
    let mut take = |test: &dyn Fn(&str) -> bool| text.iter().position(|i| mostly(&|r| test(&cell(r, *i)))).map(|at| text.remove(at));
    let mode = take(&is_mode);
    let tag = take(&|c| TAGS.contains(&c.to_lowercase().as_str()));
    let mut text = text.into_iter();
    let (label, name) = (text.next(), text.next());
    // Without a column of known tags, the third one may still say what it's for.
    let (tag, group) = if tag.is_some() { (tag, text.next()) } else { (text.next(), text.next()) };
    Columns { id: Some(id), hex, label, name, tag, group, mode, radios }
}

/// A header can be wrong: people paste one list's columns under another's.
fn corrected(c: Columns, rows: &[Vec<String>]) -> (Columns, bool) {
    let mostly = |i: Option<usize>, test: &dyn Fn(&str) -> bool| i.is_some_and(|i| {
        let filled: Vec<&String> = rows.iter().take(300).filter(|r| header(r).is_none()).filter_map(|r| r.get(i)).filter(|c| !c.is_empty()).collect();
        filled.len() > 2 && filled.iter().filter(|c| test(c)).count() * 2 > filled.len()
    });
    if mostly(c.label, &is_mode) && !mostly(c.mode, &is_mode) {
        return (Columns { label: c.mode, mode: c.label, ..c }, true);
    }
    if c.id.is_some() && !mostly(c.id, &|x| id_of(x).is_some()) && c.hex.is_some() && !mostly(c.hex, &|x| i64::from_str_radix(x, 16).is_ok()) {
        let data: Vec<Vec<String>> = rows.iter().filter(|r| header(r).is_none()).cloned().collect();
        return (guess(&data, ""), true);
    }
    (c, false)
}

pub(super) fn parse(text: &str, file: &str) -> Parsed {
    let rows = rows(text);
    let found = rows.iter().take(30).find_map(|r| header(r));
    let mut notes = Vec::new();
    let mut columns = found.unwrap_or_else(|| guess(&rows, file));
    if found.is_some() {
        let (better, changed) = corrected(columns, &rows);
        columns = better;
        if changed {
            notes.push("The column titles didn't fit what's in the columns, so the contents were used.".to_string());
        }
    }
    let fixed = !notes.is_empty();
    let (mut skipped, mut example, mut repeated) = (0, String::new(), 0);
    let mut out = TalkgroupImport::default();
    // Between tables on a web page stand lines naming the next category.
    let mut heading = String::new();
    for row in &rows {
        if let Some(c) = header(row) {
            if !fixed {
                columns = c;
            }
            continue;
        }
        let cell = |i: Option<usize>| i.and_then(|i| row.get(i)).map_or("", String::as_str);
        let id = id_of(cell(columns.id)).or_else(|| if columns.id.is_none() || cell(columns.id).is_empty() { i64::from_str_radix(cell(columns.hex), 16).ok() } else { None });
        let Some(id) = id.filter(|i| *i > 0) else {
            let mut filled = row.iter().filter(|c| !c.is_empty());
            if let (Some(only), None) = (filled.next(), filled.next()) {
                heading.clone_from(only);
            } else if row.iter().any(|c| !c.is_empty()) {
                skipped += 1;
                if example.is_empty() {
                    example = row.join(", ").chars().take(60).collect();
                }
            }
            continue;
        };
        let (label, name) = (cell(columns.label), cell(columns.name));
        if label.is_empty() && name.is_empty() {
            skipped += 1;
            continue;
        }
        if columns.radios {
            out.radios.push((id, if label.is_empty() { name } else { label }.to_string()));
            continue;
        }
        let group = Some(cell(columns.group)).filter(|g| !g.is_empty()).unwrap_or(&heading);
        out.talkgroups.push(TgRow::new(id, if label.is_empty() { name } else { label }, name, cell(columns.tag), group));
    }
    // A later line about the same number replaces the earlier one.
    out.talkgroups.reverse();
    let mut seen = std::collections::HashSet::new();
    out.talkgroups.retain(|t| {
        let new = seen.insert(t.tgid);
        repeated += usize::from(!new);
        new
    });
    out.talkgroups.reverse();
    let lines = |n: usize| if n == 1 { "1 line".to_string() } else { format!("{n} lines") };
    if skipped > 0 {
        let such_as = if example.is_empty() { String::new() } else { format!(", such as \"{example}\"") };
        notes.push(format!("Left out {} without a number and a name{such_as}.", lines(skipped)));
    }
    if repeated > 0 {
        notes.push(format!("{} gave a number that's in the list again; the last one counts.", lines(repeated)));
    }
    let kind = match (columns.radios, columns.mode, columns.label) {
        (true, ..) => "radio_names",
        (_, Some(m), Some(l)) if text.contains(',') && !text.contains('\t') => if m < l { "trunk_recorder_csv" } else { "radioreference_csv" },
        _ => "table",
    };
    Parsed { kind: kind.into(), systems: vec![out], notes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{Service, TalkgroupRole};

    fn first(text: &str) -> (String, TgRow, usize) {
        let p = parse(text, "x.csv");
        let t = &p.systems[0].talkgroups;
        (p.kind.clone(), t[0].clone(), t.len())
    }

    #[test]
    fn both_csv_orders_with_and_without_header() {
        let rr = "101,65,MCFRS 7A,D,Fire Dispatch,Fire Dispatch,Montgomery County Fire\n201,c9,MCPD 3D,DE,\"Silver Spring, East\",Law Dispatch,Police\n";
        let tr = "101,65,D,MCFRS 7A,Fire Dispatch,Fire Dispatch,Montgomery County Fire,1\n201,c9,DE,MCPD 3D,\"Silver Spring, East\",Law Dispatch,Police,1\n";
        for (text, kind) in [
            (format!("Decimal,Hex,Alpha Tag,Mode,Description,Tag,Category\n{rr}"), "radioreference_csv"), (rr.to_string(), "radioreference_csv"),
            (format!("Decimal, Hex, Mode, Alpha Tag, Description, Tag, Category, Priority\r\n{tr}"), "trunk_recorder_csv"), (tr.to_string(), "trunk_recorder_csv"),
        ] {
            let (k, t, n) = first(&text);
            assert_eq!((k.as_str(), n), (kind, 2));
            assert_eq!((t.tgid, t.label.as_str(), t.name.as_str(), t.tag.as_str(), t.area.as_str()), (101, "MCFRS 7A", "Fire Dispatch", "Fire Dispatch", "Montgomery County"));
            assert_eq!((t.service, t.role), (Service::Fire, TalkgroupRole::Dispatch));
        }
    }

    #[test]
    fn pasted_from_a_web_page() {
        let text = "Montgomery County Fire/Rescue\nDEC\tHEX\tMode\tAlpha Tag\tDescription\tTag\n101\t065\tD\tMCFRS 7A\tDispatch\tFire Dispatch\n\nPolice\nDEC\tHEX\tMode\tAlpha Tag\tDescription\tTag\n201\t0c9\tDE\tMCPD \"3D\"\tSilver Spring\tLaw Dispatch\n";
        let p = parse(text, "pasted");
        let t = &p.systems[0].talkgroups;
        assert_eq!((p.kind.as_str(), t.len(), t[0].group.as_str(), t[1].group.as_str(), t[1].label.as_str()), ("table", 2, "Montgomery County Fire/Rescue", "Police", "MCPD \"3D\""));
    }

    /// (number, short name, full name, tag)
    fn all(text: &str) -> Vec<(i64, String, String, String)> {
        parse(text, "x.csv").systems.remove(0).talkgroups.into_iter().map(|t| (t.tgid, t.label, t.name, t.tag)).collect()
    }
    fn want() -> Vec<(i64, String, String, String)> {
        [(101, "FD Disp", "Fire Dispatch North", "Fire Dispatch"), (201, "PD 3", "District 3", "Law Dispatch"), (301, "Roads", "Snow crews", "Public Works")]
            .map(|(i, l, n, t)| (i, l.into(), n.into(), t.into())).to_vec()
    }

    #[test]
    fn any_column_order_and_number_style() {
        for text in [
            "FD Disp,Fire Dispatch North,101,Fire Dispatch\nPD 3,District 3,201,Law Dispatch\nRoads,Snow crews,301,Public Works",
            "Fire Dispatch;FD Disp;TG 101;Fire Dispatch North\nLaw Dispatch;PD 3;TG 201;District 3\nPublic Works;Roads;TG 301;Snow crews",
            "65,101,D,FD Disp,Fire Dispatch North,Fire Dispatch\nc9,201,D,PD 3,District 3,Law Dispatch\n12d,301,A,Roads,Snow crews,Public Works",
            "Short Name|TALKGROUP ID|Full Name|Type\nFD Disp|101.0|Fire Dispatch North|Fire Dispatch\nPD 3|201.0|District 3|Law Dispatch\nRoads|301.0|Snow crews|Public Works",
            // The titles of one list over the columns of another.
            "Decimal,Hex,Alpha Tag,Mode,Description,Tag\n101,65,D,FD Disp,Fire Dispatch North,Fire Dispatch\n201,c9,D,PD 3,District 3,Law Dispatch\n301,12d,A,Roads,Snow crews,Public Works",
        ] {
            assert_eq!(all(text), want(), "{text}");
        }
    }

    #[test]
    fn a_stray_quote_spoils_one_line_at_most() {
        let p = parse("Decimal,Alpha Tag,Description\n101,\"FD Disp,Main\n201,PD 3,\"East, West\"\nhello,there\n,Nameless,x\n301,Roads,Snow\n301,Roads 2,Snow\n", "x.csv");
        let t = &p.systems[0].talkgroups;
        assert_eq!(t.iter().map(|t| (t.tgid, t.label.as_str())).collect::<Vec<_>>(), [(101, "FD Disp"), (201, "PD 3"), (301, "Roads 2")]);
        assert_eq!(t[1].name, "East, West");
        assert_eq!((p.notes.len(), p.notes[0].contains("2 lines") && p.notes[0].contains("hello, there")), (2, true), "{:?}", p.notes);
    }

    #[test]
    fn plain_notes_without_columns() {
        for text in ["101 - Fire Main\n102: Fire Tac\n103 Medic 7\n", "101   Fire Main\n102   Fire Tac\n103   Medic 7\n"] {
            let t = all(text);
            assert_eq!(t.iter().map(|t| (t.0, t.1.as_str())).collect::<Vec<_>>(), [(101, "Fire Main"), (102, "Fire Tac"), (103, "Medic 7")]);
        }
    }

    #[test]
    fn radio_names_simple_lists_and_repeats() {
        let p = parse("7160101,E716\n7160102,T716\n", "UnitTags.csv");
        assert_eq!((p.kind.as_str(), p.systems[0].radios.clone()), ("radio_names", vec![(7_160_101, "E716".into()), (7_160_102, "T716".into())]));
        let (_, t, n) = first("55,Old\n55,Fire Main\n0,none\nabc,def\n");
        assert_eq!((t.label.as_str(), n), ("Fire Main", 1));
        assert!(parse("", "").systems[0].talkgroups.is_empty() && parse("hello\nworld", "").systems[0].talkgroups.is_empty());
    }
}
