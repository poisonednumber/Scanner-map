//! Finds copies of Scanner Map 1.x and 2.0 on this computer.

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use sm_ingest::talkgroups::homes;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const MAX_ENTRIES: usize = 500;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Copy {
    path: String,
    /// About: from the first and last number given out, as counting millions takes too long.
    calls: i64,
    /// Unix ms.
    last_call_at: Option<i64>,
}

fn database(folder: &Path) -> Option<PathBuf> {
    ["botdata.db", "data/botdata.db"].iter().map(|f| folder.join(f)).find(|p| p.is_file())
}
/// A folder of an older version, or its database.
pub(crate) fn is_copy(path: &Path) -> bool {
    path.is_file() && path.file_name().is_some_and(|n| n == "botdata.db") || database(path).is_some()
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().take(MAX_ENTRIES).map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

pub(crate) fn find() -> Vec<Copy> {
    let mut places: Vec<PathBuf> = homes().into_iter().flat_map(|h| ["Desktop", "Documents", "Downloads"].map(|d| h.join(d)).into_iter().chain([h])).collect();
    places.push(if cfg!(windows) { format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())).into() } else { "/opt".into() });
    find_in(&places)
}
fn find_in(places: &[PathBuf]) -> Vec<Copy> {
    let mut all: BTreeSet<PathBuf> = BTreeSet::new();
    for folder in places.iter().flat_map(|p| folders(p)) {
        // An unpacked download often holds a folder of the same name.
        if folder.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("scanner")) {
            all.extend(folders(&folder));
        }
        all.insert(folder);
    }
    let mut found: Vec<Copy> = all.iter().filter_map(|f| describe(f)).collect();
    found.sort_by_key(|c| std::cmp::Reverse(c.last_call_at));
    found
}
/// None for one without calls.
fn describe(folder: &Path) -> Option<Copy> {
    let c = Connection::open_with_flags(database(folder)?, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let (calls, last): (i64, Option<i64>) = c.query_row(
        "SELECT (SELECT MAX(id) FROM transcriptions)-(SELECT MIN(id) FROM transcriptions)+1,
         (SELECT CASE WHEN typeof(timestamp) IN ('integer','real') THEN CAST(timestamp AS INTEGER) ELSE CAST(strftime('%s',timestamp) AS INTEGER) END FROM transcriptions ORDER BY id DESC LIMIT 1)",
        [], |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get(1)?))).ok()?;
    // Some versions stored milliseconds.
    (calls > 0).then(|| Copy { path: folder.display().to_string(), calls, last_call_at: last.map(|t| if t > 100_000_000_000 { t } else { t * 1000 }) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_copies_with_calls() {
        let dir = tempfile::tempdir().unwrap();
        let make = |folder: &str, rows: &str| {
            let f = dir.path().join(folder);
            std::fs::create_dir_all(&f).unwrap();
            Connection::open(f.join("botdata.db")).unwrap().execute_batch(&format!("CREATE TABLE transcriptions(id INTEGER PRIMARY KEY,timestamp DATETIME);{rows}")).unwrap();
        };
        make("bot", "INSERT INTO transcriptions VALUES(5,1700000000),(7,1744747519);");
        make("Scanner-map-main/Scanner-map-main/data", "INSERT INTO transcriptions VALUES(1,'2025-01-01 00:00:00');");
        make("empty", "");
        std::fs::create_dir_all(dir.path().join("other")).unwrap();
        let found = find_in(&[dir.path().to_path_buf(), dir.path().join("missing")]);
        assert_eq!(found.iter().map(|c| (c.path.ends_with("bot"), c.calls, c.last_call_at)).collect::<Vec<_>>(), [(true, 3, Some(1_744_747_519_000)), (false, 1, Some(1_735_689_600_000))]);
        assert!(is_copy(&dir.path().join("bot/botdata.db")) && is_copy(&dir.path().join("bot")) && !is_copy(&dir.path().join("other")));
    }
}
