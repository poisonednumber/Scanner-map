//! Talkgroup lists: RadioReference and Trunk Recorder files, SDRTrunk playlists,
//! tables copied from a web page, and RadioReference's own service.

mod classify;
mod local;
mod playlist;
mod page;
pub mod radioreference;
mod table;
pub mod website;

pub use classify::classify;
pub use local::{Found, find_local, homes};

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use sm_core::{Service, TalkgroupRole};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TgRow {
    pub tgid: i64,
    pub label: String,
    pub name: String,
    pub tag: String,
    pub group: String,
    pub service: Service,
    pub role: TalkgroupRole,
    /// The county or town it covers, when the source says.
    pub area: String,
}

impl TgRow {
    /// Trimmed, with service and role worked out.
    pub(crate) fn new(tgid: i64, label: &str, name: &str, tag: &str, group: &str) -> Self {
        let clean = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let (label, name, tag, group) = (clean(label), clean(name), clean(tag), clean(group));
        let (service, role) = classify(&label, &name, &tag, &group);
        Self { tgid, area: classify::area(&group), label, name, tag, group, service, role }
    }
}

/// One system's names. An empty key means the source didn't say which system.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TalkgroupImport {
    pub system_key: String,
    pub system_name: String,
    pub talkgroups: Vec<TgRow>,
    /// Radio id and its name.
    pub radios: Vec<(i64, String)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Parsed {
    /// "web_page" | "sdrtrunk_playlist" | "radioreference_csv" | "trunk_recorder_csv" | "radio_names" | "table"
    pub kind: String,
    pub systems: Vec<TalkgroupImport>,
    /// What had to be worked out or put right, in plain words.
    pub notes: Vec<String>,
}

impl TalkgroupImport {
    /// "Hagerstown Police" on Washington County's system belongs to that county.
    pub(crate) fn fill_areas(&mut self) {
        let of_system = classify::area(&self.system_name);
        for t in self.talkgroups.iter_mut().filter(|t| t.area.is_empty()) {
            t.area.clone_from(&of_system);
        }
    }
}

/// Reads any supported list. `name` is the file's name or path, or anything for pasted text.
pub fn parse(bytes: &[u8], name: &str) -> Result<Parsed> {
    let text = match sheets(bytes) { Some(t) => t?, None => decode(bytes) };
    let start = text.trim_start();
    let parsed = if start.starts_with('<') {
        if text.contains("<playlist") { playlist::parse(&text)? } else { website::parse_saved(&text, name) }
    } else if let Some(p) = page::parse(&text) {
        p
    } else {
        let mut p = table::parse(&text, name);
        if let Some(system) = local::system_of(name, bytes) {
            for s in p.systems.iter_mut().filter(|s| s.system_key.is_empty()) {
                (s.system_key, s.system_name) = (system.clone(), system.clone());
            }
        }
        p
    };
    let mut parsed = parsed;
    for s in &mut parsed.systems {
        s.fill_areas();
    }
    if parsed.systems.iter().all(|s| s.talkgroups.is_empty() && s.radios.is_empty()) {
        if page::is_county_page(&text) {
            bail!("That's the county's page. On it, under Trunked Systems, click the name of your radio system, then copy that page.");
        }
        bail!("No talkgroups found. Each line needs a talkgroup number and a name. CSV and Excel files, SDRTrunk playlists and copied tables all work.");
    }
    Ok(parsed)
}

/// The sheets of an Excel or OpenOffice file as tab-separated text. None for anything else.
fn sheets(bytes: &[u8]) -> Option<Result<String>> {
    use calamine::Reader;
    if !bytes.starts_with(b"PK\x03\x04") && !bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return None;
    }
    let read = || -> Result<String> {
        let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes)).map_err(|_| anyhow::anyhow!("This spreadsheet can't be read. Save it as CSV and choose that file."))?;
        let mut out = String::new();
        for (_, sheet) in book.worksheets() {
            for row in sheet.rows() {
                let cells: Vec<String> = row.iter().map(|c| c.to_string().split_whitespace().collect::<Vec<_>>().join(" ")).collect();
                out.push_str(&cells.join("\t"));
                out.push('\n');
            }
        }
        Ok(out)
    };
    Some(read())
}

/// UTF-8, UTF-16 as saved by Excel, or old Windows text.
fn decode(bytes: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks::<2>().0.iter().map(|c| f(*c)).collect::<Vec<_>>());
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => {
            let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
            std::str::from_utf8(bytes).map_or_else(|_| bytes.iter().map(|b| char::from(*b)).collect(), String::from)
        }
    }
}
