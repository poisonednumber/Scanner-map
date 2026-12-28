//! Watches a folder for finished recordings: Trunk Recorder's (audio with a JSON
//! file beside it) and SDRTrunk's (everything in the file name).

use crate::lenient::{audio_mime, json};
use crate::{Arrival, SourceState, SourceStatus, record, working};
use bytes::Bytes;
use chrono::{DateTime, Local, LocalResult, NaiveDateTime, TimeZone};
use regex::Regex;
use sm_core::config::FolderSource;
use sm_core::{CallSource, IncomingCall, SourceKind};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const POLL: Duration = Duration::from_secs(2);
/// Audio without a description waits this long for one.
const JSON_WAIT: Duration = Duration::from_secs(10);
/// On starting, only calls from the last few minutes are taken; older ones were there before us.
const CATCH_UP: Duration = Duration::from_secs(15 * 60);
/// Imported files are deleted a little later, when their call is safely stored.
const DELETE_AFTER: Duration = Duration::from_secs(90);
const MAX_DEPTH: usize = 6;
/// Read from disk at once, so a folder full of recordings doesn't fill the memory.
const AT_ONCE: usize = 32;
/// A call that couldn't be stored comes again after this long, then twice as long, and so on.
const AGAIN: Duration = Duration::from_secs(10);
const MOST_TRIES: u32 = 6;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

pub fn run_folder(src: FolderSource, tx: mpsc::Sender<Arrival>, status: impl Fn(SourceStatus) + Send + 'static) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut watch = Watch::new(src);
        let mut last_call = None;
        let mut said: Option<SourceStatus> = None;
        loop {
            let mut more = false;
            let (back, result) = match tokio::task::spawn_blocking(move || {
                let r = watch.scan();
                (watch, r)
            }).await {
                Ok(done) => done,
                Err(_) => return,
            };
            watch = back;
            let now = match result {
                Ok(calls) => {
                    more = calls.len() >= AT_ONCE;
                    for (stem, call) in calls {
                        last_call = Some(call.started_at.max(last_call.unwrap_or(0)));
                        let (arrival, answer) = Arrival::new(call);
                        if tx.send(arrival).await.is_err() {
                            return;
                        }
                        watch.answered(stem, answer.await.ok());
                    }
                    working(last_call, if last_call.is_some() { "Watching for new recordings" } else { "Watching; no new recordings yet" })
                }
                Err(detail) => SourceStatus { state: SourceState::Error, detail, last_call_at: last_call },
            };
            if said.as_ref() != Some(&now) {
                status(now.clone());
                said = Some(now);
            }
            if !more {
                tokio::time::sleep(POLL).await;
            }
        }
    })
}

struct Watch {
    src: FolderSource,
    started: bool,
    /// Path without extension: Trunk Recorder writes a call as wav and m4a.
    done: HashSet<PathBuf>,
    /// Size at the last look, and since when it hasn't changed.
    growing: HashMap<PathBuf, (u64, Instant)>,
    to_delete: Vec<(Instant, PathBuf)>,
    /// Calls that couldn't be stored: how often, and when to try again.
    failed: HashMap<PathBuf, (u32, Instant)>,
    began: SystemTime,
}

struct Seen {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

impl Watch {
    fn new(src: FolderSource) -> Self {
        Self { src, started: false, done: HashSet::new(), growing: HashMap::new(), to_delete: vec![], failed: HashMap::new(), began: SystemTime::now() }
    }

    /// Recordings that are ready, by their name without the extension.
    fn scan(&mut self) -> Result<Vec<(PathBuf, IncomingCall)>, String> {
        let root = PathBuf::from(self.src.path.trim());
        if !root.is_dir() {
            return Err(format!("The folder {} doesn't exist or can't be opened. Check the path in Settings.", root.display()));
        }
        self.delete_old();
        let mut files = vec![];
        collect(&root, 0, &mut files);
        files.sort_by_key(|f| f.modified);
        let stems: HashSet<PathBuf> = files.iter().map(|f| f.path.with_extension("")).collect();
        // Forget what is gone, or the list grows forever.
        self.done.retain(|s| stems.contains(s));
        self.failed.retain(|s, _| stems.contains(s));
        self.growing.retain(|p, _| stems.contains(&p.with_extension("")));

        let mut calls = vec![];
        for f in files {
            let stem = f.path.with_extension("");
            if calls.len() >= AT_ONCE {
                break;
            }
            if self.done.contains(&stem) || self.failed.get(&stem).is_some_and(|f| f.1 > Instant::now()) {
                continue;
            }
            let old = self.began.duration_since(f.modified).is_ok_and(|age| age > CATCH_UP);
            if !self.started && old && !self.src.delete_after_import {
                self.done.insert(stem);
                continue;
            }
            let (size, since) = *self.growing.entry(f.path.clone()).and_modify(|g| if g.0 != f.size { *g = (f.size, Instant::now()) }).or_insert((f.size, Instant::now()));
            if size == 0 || since.elapsed() < POLL / 2 {
                continue;
            }
            if let Some(call) = self.read(&f.path, since.elapsed() > JSON_WAIT) {
                self.growing.remove(&f.path);
                self.done.insert(stem.clone());
                // One we can't read stays where it is, whatever the settings say.
                calls.extend(call.map(|c| (stem, c)));
            }
        }
        self.started = true;
        Ok(calls)
    }

    /// What became of a call: only what is safely stored may be deleted.
    fn answered(&mut self, stem: PathBuf, kept: Option<bool>) {
        match kept {
            Some(true) => {
                self.failed.remove(&stem);
                if self.src.delete_after_import {
                    self.to_delete.push((Instant::now(), stem));
                }
            }
            Some(false) => {
                let tries = self.failed.get(&stem).map_or(0, |f| f.0) + 1;
                if tries < MOST_TRIES {
                    self.done.remove(&stem);
                    self.failed.insert(stem, (tries, Instant::now() + AGAIN * (1 << tries)));
                } else {
                    tracing::warn!("Gave up on a recording that couldn't be stored; it stays at {}", stem.display());
                }
            }
            None => {}
        }
    }

    /// None: not ready yet. Some(None): not a call we can use.
    fn read(&self, path: &Path, waited: bool) -> Option<Option<IncomingCall>> {
        let audio = Bytes::from(std::fs::read(path).ok()?);
        let file = path.file_name()?.to_string_lossy().into_owned();
        let mime = audio_mime(&audio, &file, "");
        let described = std::fs::read(path.with_extension("json")).ok();
        let call = match described {
            // Still being written when it doesn't parse.
            Some(bytes) => match json(&String::from_utf8_lossy(&bytes)) {
                Some(v) => record::to_call(&v, SourceKind::Folder, audio, mime),
                None if !waited => return None,
                None => None,
            },
            None => match from_name(&file, std::fs::metadata(path).and_then(|m| m.modified()).ok()) {
                Some(call) => Some(IncomingCall { audio, audio_mime: mime, ..call }),
                None if !waited => return None,
                None => None,
            },
        };
        if call.is_none() {
            tracing::warn!("skipped a recording without a description: {}", path.display());
        }
        Some(call.map(|mut c| {
            if let Some(name) = Some(self.src.system_name.trim()).filter(|n| !n.is_empty()) {
                (c.system_key, c.system_name) = (name.into(), name.into());
            }
            c
        }))
    }

    fn delete_old(&mut self) {
        self.to_delete.retain(|(at, stem)| {
            if at.elapsed() < DELETE_AFTER {
                return true;
            }
            delete(stem);
            false
        });
    }
}

/// Deletes a call's files. Trunk Recorder's names have dots in them, so the extension is added, not replaced.
fn delete(stem: &Path) {
    for ext in ["wav", "mp3", "m4a", "json"] {
        let mut file = stem.as_os_str().to_owned();
        file.push(".");
        file.push(ext);
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("An imported recording couldn't be deleted ({e}): {}", Path::new(&file).display());
        }
    }
}

/// When the clocks go back an hour comes twice; the file's own time tells which one it was.
fn which(time: LocalResult<DateTime<Local>>, written: Option<SystemTime>) -> Option<i64> {
    let ms = |t: DateTime<Local>| t.timestamp_millis();
    let LocalResult::Ambiguous(a, b) = time else { return time.earliest().map(ms) };
    let written = written.map(|w| ms(w.into()));
    Some(match written { Some(w) if (ms(b) - w).abs() < (ms(a) - w).abs() => ms(b), _ => ms(a) })
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<Seen>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
        if kind.is_dir() && depth < MAX_DEPTH {
            collect(&path, depth + 1, out);
        } else if kind.is_file() && path.extension().is_some_and(|x| ["wav", "mp3", "m4a"].iter().any(|k| x.eq_ignore_ascii_case(k))) {
            let Ok(meta) = e.metadata() else { continue };
            if meta.len() <= MAX_BYTES {
                out.push(Seen { path, size: meta.len(), modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) });
            }
        }
    }
}

/// SDRTrunk: 20251225_170000MoCo_Site_T-Control__TO_101_FROM_7160101.mp3, in local time.
/// Trunk Recorder without its JSON: 101-1766700000_851012500.wav
fn from_name(file: &str, written: Option<SystemTime>) -> Option<IncomingCall> {
    static SDRTRUNK: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(\d{8}_\d{6})_?(.*?)_*TO_(\d+)(?:.*?FROM_(\d+))?").ok());
    static RECORDER: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^(\d+)-(\d{10})(?:\.\d+)?_(\d+)").ok());
    if let Some(m) = SDRTRUNK.as_ref()?.captures(file) {
        let time = NaiveDateTime::parse_from_str(&m[1], "%Y%m%d_%H%M%S").ok()?;
        let system = m[2].split('_').next().filter(|s| !s.is_empty()).unwrap_or("SDRTrunk").to_string();
        let radio = m.get(4).and_then(|r| r.as_str().parse().ok()).filter(|r| *r > 0);
        return Some(IncomingCall {
            kind: SourceKind::Folder, system_key: system.clone(), system_name: system, tgid: m[3].parse().ok().filter(|t| *t > 0)?,
            started_at: which(Local.from_local_datetime(&time), written)?,
            sources: radio.map(|radio_id| CallSource { radio_id, ..CallSource::default() }).into_iter().collect(), ..IncomingCall::default()
        });
    }
    let m = RECORDER.as_ref()?.captures(file)?;
    Some(IncomingCall {
        kind: SourceKind::Folder, system_key: "default".into(), system_name: "Radio system".into(), tgid: m[1].parse().ok().filter(|t| *t > 0)?,
        started_at: m[2].parse::<i64>().ok()? * 1000, freq_hz: m[3].parse().ok(), ..IncomingCall::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        let c = from_name("20251225_170000MoCo_Site-1_T-CC__TO_101_FROM_7160101.mp3", None).unwrap();
        assert_eq!((c.system_key.as_str(), c.tgid, c.sources[0].radio_id), ("MoCo", 101, 7_160_101));
        let c = from_name("101-1766700000_851012500.0-call_12.wav", None).unwrap();
        assert_eq!((c.tgid, c.started_at, c.freq_hz), (101, 1_766_700_000_000, Some(851_012_500)));
        assert!(from_name("holiday.mp3", None).is_none() && from_name("20259999_999999_TO_1.mp3", None).is_none());
    }

    #[tokio::test]
    async fn waits_for_files_to_finish() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("moco/2025/12/25");
        std::fs::create_dir_all(&folder).unwrap();
        let (tx, mut rx) = mpsc::channel(8);
        let (said_tx, said) = std::sync::mpsc::channel();
        let job = run_folder(FolderSource { enabled: true, path: dir.path().to_string_lossy().into(), system_name: String::new(), delete_after_import: false }, tx, move |s| { let _ = said_tx.send(s.state); });
        let wav = folder.join("101-1766700000_851012500.wav");
        std::fs::write(&wav, b"RIFF").unwrap();
        std::fs::write(wav.with_extension("json"), r#"{"talkgroup":101,"start_ti"#).unwrap();
        assert!(tokio::time::timeout(Duration::from_secs(4), rx.recv()).await.is_err(), "the description isn't finished");
        std::fs::write(&wav, b"RIFF....more").unwrap();
        std::fs::write(wav.with_extension("json"), r#"{"talkgroup":101,"start_time":1766700000,"short_name":"moco"}"#).unwrap();
        std::fs::write(wav.with_extension("m4a"), b"\0\0\0\x20ftyp").unwrap();
        let call = tokio::time::timeout(Duration::from_secs(8), rx.recv()).await.unwrap().unwrap();
        let Arrival { call, kept } = call;
        kept.send(true).unwrap();
        assert_eq!((call.tgid, call.system_key.as_str(), call.kind), (101, "moco", SourceKind::Folder));
        assert!(tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.is_err(), "one call, not one per file");
        job.abort();
        assert_eq!(said.try_iter().next(), Some(SourceState::Waiting));
    }

    #[test]
    fn only_what_is_stored_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        for n in ["101-1766700000_851012500.0-call_1.wav", "101-1766700000_851012500.0-call_1.json", "101-1766700000_851012500.0-call_2.wav", "101-1766700000_851012500.wav", "holiday.wav"] {
            std::fs::write(at(n), "RIFF").unwrap();
        }
        let mut w = Watch::new(FolderSource { enabled: true, path: dir.path().to_string_lossy().into(), delete_after_import: true, ..FolderSource::default() });
        let (one, two) = (at("101-1766700000_851012500.0-call_1"), at("101-1766700000_851012500.0-call_2"));
        w.done.extend([one.clone(), two.clone()]);
        w.answered(one.clone(), Some(true));
        w.answered(two.clone(), Some(false));
        assert_eq!(w.to_delete.iter().map(|d| &d.1).collect::<Vec<_>>(), [&one]);
        assert!(!w.done.contains(&two) && w.failed.contains_key(&two), "it comes again");
        delete(&one);
        let left: std::collections::BTreeSet<String> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left.into_iter().collect::<Vec<_>>(), ["101-1766700000_851012500.0-call_2.wav", "101-1766700000_851012500.wav", "holiday.wav"]);
    }

    #[test]
    fn an_hour_that_comes_twice() {
        let (a, b) = (Local.timestamp_millis_opt(1_000_000_000).unwrap(), Local.timestamp_millis_opt(1_003_600_000).unwrap());
        let written = |ms: u64| Some(SystemTime::UNIX_EPOCH + Duration::from_millis(ms));
        assert_eq!(which(LocalResult::Ambiguous(a, b), written(1_003_610_000)), Some(1_003_600_000));
        assert_eq!(which(LocalResult::Ambiguous(a, b), written(1_000_010_000)), Some(1_000_000_000));
        assert_eq!((which(LocalResult::Single(a), None), which(LocalResult::None, None)), (Some(1_000_000_000), None));
    }

    #[test]
    fn a_missing_folder_is_explained() {
        let mut w = Watch::new(FolderSource { path: "/no/such/folder".into(), ..FolderSource::default() });
        assert!(w.scan().unwrap_err().contains("doesn't exist"));
    }
}
