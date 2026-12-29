//! What is to be deleted, written down first. A place that is away, or a crash, only delays it.
//!
//! Before anything goes, the database is asked whether a call (or one that can still be brought back) uses it.

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const YEAR_2000_MS: i64 = 946_684_800_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Gone {
    pub path: String,
    /// `audio_place` when it was dropped: a call that was only here costs no request elsewhere.
    pub place: String,
    /// Not before this time.
    #[serde(default)]
    pub after: i64,
}
impl Gone {
    pub(crate) fn now(path: impl Into<String>, place: impl Into<String>) -> Self {
        Self { path: path.into(), place: place.into(), after: 0 }
    }
}

pub(crate) struct List {
    file: PathBuf,
    items: Mutex<Vec<Gone>>,
}
impl List {
    pub(crate) fn open(data: &Path) -> Self {
        let file = data.join("audio-to-delete.json");
        let items = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { file, items: Mutex::new(items) }
    }
    /// Everything that gets deleted passes here, so this is where borrowed recordings are left out.
    pub(crate) fn add(&self, mut more: Vec<Gone>) -> Result<()> {
        more.retain(|g| g.place != crate::BORROWED);
        if more.is_empty() {
            return Ok(());
        }
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let next: Vec<Gone> = items.iter().cloned().chain(more).collect();
        self.save(&next)?;
        *items = next;
        Ok(())
    }
    pub(crate) fn due(&self, now: i64, most: usize) -> Vec<Gone> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|g| g.after <= now).take(most).cloned().collect()
    }
    pub(crate) fn finished(&self, done: &[Gone]) -> Result<()> {
        if done.is_empty() {
            return Ok(());
        }
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let next: Vec<Gone> = items.iter().filter(|g| !done.contains(g)).cloned().collect();
        self.save(&next)?;
        *items = next;
        Ok(())
    }
    /// Puts these behind the others, so one that can't be deleted now doesn't hold up the rest.
    pub(crate) fn later(&self, some: &[Gone], after: i64) {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let (tail, mut head): (Vec<Gone>, Vec<Gone>) = items.drain(..).partition(|g| some.contains(g));
        head.extend(tail.into_iter().map(|g| Gone { after, ..g }));
        *items = head;
    }
    fn save(&self, items: &[Gone]) -> Result<()> {
        crate::write_json(&self.file, &items)
    }
    pub(crate) fn len(&self) -> usize {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

/// Which of these does a call play, or a deleted one that can still come back?
pub(crate) fn in_use(c: &Connection, paths: &[String]) -> Result<HashSet<String>> {
    // Read once: a big purge leaves many thousands of rows, as JSON.
    let trash: HashSet<String> = c.prepare("SELECT json_extract(call,'$.audio_path') FROM trash")?.query_map([], |r| r.get::<_, Option<String>>(0))?.filter_map(|p| p.transpose()).collect::<rusqlite::Result<_>>()?;
    let mut used = HashSet::new();
    for path in paths {
        // Our file names start with the call's time, which has an index; the path doesn't.
        let at: Option<i64> = path.rsplit('/').next().and_then(|n| n.split('-').next()).and_then(|n| n.parse().ok()).filter(|at| *at > YEAR_2000_MS);
        let found = match at {
            Some(at) => c.prepare_cached("SELECT 1 FROM calls WHERE started_at=?1 AND audio_path=?2")?.exists(params![at, path])?,
            None => c.prepare_cached("SELECT 1 FROM calls WHERE audio_path=?1")?.exists([path])?,
        };
        if found || trash.contains(path) {
            used.insert(path.clone());
        }
    }
    Ok(used)
}
