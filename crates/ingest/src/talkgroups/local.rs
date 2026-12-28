//! Talkgroup lists already on this computer, where recorders keep them.

use super::parse;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Folders are only looked into, never searched to the bottom.
const MAX_ENTRIES: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub path: String,
    /// As in `Parsed::kind`.
    pub kind: String,
    /// The systems it is for, when known.
    pub system: String,
    /// How many talkgroups.
    pub count: usize,
}

pub fn find_local() -> Vec<Found> {
    find_in(&homes(), &["/etc/trunk-recorder", "/opt/trunk-recorder", "/usr/local/etc/trunk-recorder", "/app"].map(PathBuf::from))
}

/// Every person's folder: as a service, Scanner Map's own home is somewhere else.
pub fn homes() -> Vec<PathBuf> {
    let mut out: BTreeSet<PathBuf> = ["USERPROFILE", "HOME"].iter().filter_map(std::env::var_os).map(PathBuf::from).filter(|p| p.is_absolute()).collect();
    let shared = if cfg!(windows) { vec![PathBuf::from(format!("{}\\Users", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())))] } else if cfg!(target_os = "macos") { vec!["/Users".into()] } else { vec!["/home".into()] };
    if cfg!(target_os = "linux") {
        out.insert("/root".into());
    }
    for dir in shared {
        out.extend(entries(&dir).into_iter().filter(|p| p.is_dir()));
    }
    out.into_iter().collect()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_ENTRIES).map(|e| e.path()).collect()
}
fn lower_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn find_in(homes: &[PathBuf], recorders: &[PathBuf]) -> Vec<Found> {
    let mut files: BTreeSet<PathBuf> = BTreeSet::new();
    let mut folders: Vec<PathBuf> = recorders.to_vec();
    for home in homes {
        files.extend(entries(&home.join("SDRTrunk").join("playlist")).into_iter().filter(|p| lower_name(p).ends_with(".xml")));
        for place in [home.clone(), home.join("Desktop"), home.join("Documents")] {
            folders.extend(entries(&place).into_iter().filter(|p| {
                let n = lower_name(p);
                (n.contains("trunk") && !n.contains("sdrtrunk") || n.contains("scanner")) && p.is_dir()
            }));
        }
        files.extend(entries(&home.join("Downloads")).into_iter().filter(|p| is_list_name(p)));
    }
    for folder in folders {
        files.extend(entries(&folder).into_iter().filter(|p| is_list_name(p)));
        files.extend(configured(&folder).into_iter().map(|(file, _)| file));
    }
    files.iter().filter_map(|f| describe(f)).collect()
}

fn is_list_name(p: &Path) -> bool {
    let n = lower_name(p);
    n.ends_with(".csv") && ["talkgroup", "trs_tg", "chanlist"].iter().any(|w| n.contains(w))
}

fn read(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.len() <= MAX_FILE_BYTES).then(|| std::fs::read(path).ok()).flatten()
}

fn describe(path: &Path) -> Option<Found> {
    let shown = path.to_string_lossy().into_owned();
    let parsed = parse(&read(path)?, &shown).ok()?;
    let count = parsed.systems.iter().map(|s| s.talkgroups.len()).sum();
    let system = parsed.systems.iter().map(|s| s.system_name.as_str()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    (count > 0).then_some(Found { path: shown, kind: parsed.kind, system, count })
}

/// Talkgroup files named in a Trunk Recorder config, with the system each is for.
fn configured(folder: &Path) -> Vec<(PathBuf, String)> {
    let Some(config) = read(&folder.join("config.json")).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return vec![] };
    config.get("systems").and_then(Value::as_array).into_iter().flatten().filter_map(|s| {
        let file = s.get("talkgroupsFile")?.as_str().filter(|f| !f.is_empty())?;
        Some((folder.join(file), s.get("shortName")?.as_str()?.to_string()))
    }).collect()
}

/// The system a list belongs to, from the recorder config beside it. Only for a file that really is
/// on this computer: an uploaded file's name must not make us read anything.
pub(super) fn system_of(name: &str, bytes: &[u8]) -> Option<String> {
    let path = Path::new(name);
    if !path.is_absolute() || read(path)? != bytes {
        return None;
    }
    let folder = path.parent()?;
    let same = |p: &Path| p.canonicalize().ok().is_some_and(|p| path.canonicalize().ok() == Some(p));
    [Some(folder), folder.parent()].into_iter().flatten().flat_map(configured).find(|(file, _)| same(file)).map(|(_, system)| system)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_lists_and_their_systems() {
        let home = tempfile::tempdir().unwrap();
        let put = |p: &str, text: &str| {
            let p = home.path().join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        };
        put("SDRTrunk/playlist/default.xml", r#"<playlist><alias list="A" name="FD"><id type="talkgroup" value="1"/></alias></playlist>"#);
        put("trunk-recorder/config.json", r#"{"systems":[{"shortName":"moco","talkgroupsFile":"lists/moco.csv"},{"shortName":"none"}]}"#);
        put("trunk-recorder/lists/moco.csv", "101,65,D,FD Disp,Dispatch,Fire Dispatch,Fire\n102,66,D,FD Tac,Tac,Fire-Tac,Fire\n");
        put("Downloads/trs_tg_7.csv", "Decimal,Hex,Alpha Tag,Mode,Description,Tag,Category\n5,5,PD,D,Police,Law Dispatch,Law\n");
        put("Downloads/bank.csv", "1,secret\n");
        let mut found = find_in(&[home.path().to_path_buf()], &[]);
        found.sort_by_key(|f| f.count);
        assert_eq!(found.iter().map(|f| (f.kind.as_str(), f.system.as_str(), f.count)).collect::<Vec<_>>(), [("radioreference_csv", "", 1), ("sdrtrunk_playlist", "A", 1), ("trunk_recorder_csv", "moco", 2)]);
        assert_eq!(system_of("moco.csv", b""), None);
    }

    /// Shows what is on this computer: counts only.
    #[test]
    #[ignore = "reads this computer"]
    fn this_computer() {
        for f in find_local() {
            println!("{} {} talkgroups, systems: {}", f.kind, f.count, f.system);
        }
    }
}
