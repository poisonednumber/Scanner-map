//! Transcripts as plain files, one for each day, for reading and searching without Scanner Map.
//!
//! A day's file is always written anew from the database. That way a corrected transcript, a new talkgroup name
//! or a deleted call shows up there too.

use crate::{Store, lock, write_json};
use anyhow::{Context, Result};
use jiff::{Timestamp, ToSpan, civil::Date, tz::TimeZone};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sm_core::config::Config;
use sm_core::{Bus, Event, now_ms};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::broadcast::error::RecvError;

const DAY_MS: i64 = 86_400_000;
const QUIET: Duration = Duration::from_secs(5);
/// Writing a day takes no more than this share of the time, however busy it is.
const REST: u32 = 30;
const HEADER: &str = "id,date,time,system,talkgroup,channel,service,radio,seconds,priority,type,address,latitude,longitude,transcript";

fn zone(name: &str) -> TimeZone {
    TimeZone::get(name).unwrap_or_else(|_| TimeZone::system())
}
fn date(name: &str, ms: i64) -> Date {
    Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned(zone(name)).date()
}
fn start(name: &str, d: Date) -> i64 {
    d.to_zoned(zone(name)).map_or(0, |z| z.timestamp().as_millisecond())
}
/// The local midnight before this time.
pub fn day_start(name: &str, ms: i64) -> i64 {
    start(name, date(name, ms))
}

/// What still has to be written; kept on disk, so nothing is missed when the program ends.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Todo {
    /// Folder, format and time zone these files are for. When they change, everything is written again.
    settings: String,
    days: BTreeSet<Date>,
    /// Days in each big delete that can still be undone.
    trash: BTreeMap<i64, BTreeSet<Date>>,
}

pub struct Archive {
    store: Store,
    todo: Mutex<Todo>,
}

struct Line {
    id: i64,
    at: i64,
    system: String,
    tgid: i64,
    channel: String,
    service: String,
    radio: String,
    ms: i64,
    priority: String,
    kind: String,
    address: String,
    lat: Option<f64>,
    lon: Option<f64>,
    text: String,
}

impl Archive {
    pub fn new(store: Store) -> Self {
        let todo = std::fs::read(Self::file(&store)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { store, todo: Mutex::new(todo) }
    }
    fn file(s: &Store) -> PathBuf {
        s.cfg.data_dir().join("transcript-archive.json")
    }
    fn change(&self, f: impl FnOnce(&mut Todo)) -> Result<()> {
        let mut t = lock(&self.todo);
        let before = t.clone();
        f(&mut t);
        if *t == before { Ok(()) } else { write_json(&Self::file(&self.store), &*t) }
    }
    fn folder(&self, c: &Config) -> PathBuf {
        let set = c.storage.archive.folder.trim();
        if Path::new(set).is_absolute() { set.into() } else { self.store.cfg.data_dir().join("transcripts") }
    }

    /// Follows changes until the program ends.
    pub async fn run(self, bus: Bus) {
        let mut events = bus.subscribe();
        let (mut next, mut warned) = (tokio::time::Instant::now() + QUIET, false);
        loop {
            tokio::select! {
                e = events.recv() => match e {
                    Ok(e) => if let Err(e) = self.heard(e).await { tracing::warn!("Transcript files: {e:#}") },
                    // Some changes were missed: start over.
                    Err(RecvError::Lagged(_)) => { let _ = self.change(|t| t.settings.clear()); }
                    Err(RecvError::Closed) => return,
                },
                () = tokio::time::sleep_until(next) => {
                    let start = Instant::now();
                    match self.write_due(now_ms()).await {
                        Ok(()) => warned = false,
                        Err(e) => {
                            if !warned { tracing::warn!("Transcripts can't be written to files now, trying again: {e:#}"); }
                            warned = true;
                        }
                    }
                    next = tokio::time::Instant::now() + if warned { Duration::from_secs(60) } else { QUIET.max(start.elapsed() * REST) };
                }
            }
        }
    }
    async fn heard(&self, e: Event) -> Result<()> {
        let c = self.store.cfg.get();
        if !c.storage.archive.enabled {
            return Ok(());
        }
        let days: Vec<Date> = match e {
            Event::CallAdded(call) | Event::CallUpdated(call) => vec![date(&c.site.timezone, call.started_at)],
            // The call is gone, but its neighbours tell the day; two of them in case it was near midnight.
            Event::CallRemoved { id } => {
                let zone = c.site.timezone.clone();
                self.store.db.read_async(move |c| {
                    let near: Vec<i64> = c.prepare_cached("SELECT * FROM (SELECT started_at FROM calls WHERE id<?1 ORDER BY id DESC LIMIT 1) UNION ALL SELECT * FROM (SELECT started_at FROM calls WHERE id>?1 ORDER BY id LIMIT 1)")?
                        .query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                    Ok(near.into_iter().map(|at| date(&zone, at)).collect())
                }).await?
            }
            _ => return Ok(()),
        };
        self.change(|t| t.days.extend(days))
    }

    /// Writes every day that changed. A failure leaves the rest for the next time.
    pub async fn write_due(&self, now: i64) -> Result<()> {
        let c = self.store.cfg.get();
        let a = &c.storage.archive;
        if !a.enabled {
            return self.change(|t| *t = Todo::default());
        }
        let folder = self.folder(&c);
        let settings = format!("{} {} {}", folder.display(), a.format, c.site.timezone);
        if lock(&self.todo).settings != settings {
            let days = self.all_days(c.site.timezone.clone()).await?;
            self.change(|t| *t = Todo { settings, days, ..Todo::default() })?;
        }
        self.follow_trash(c.site.timezone.clone()).await?;
        let days: Vec<Date> = lock(&self.todo).days.iter().copied().collect();
        for d in days {
            // Taken off first: a change that arrives while it's written puts it back.
            self.change(|t| { t.days.remove(&d); })?;
            // Calls that old have been deleted by age. Their file is what's left of them.
            if c.storage.calls_days > 0 && start(&c.site.timezone, d) < now - i64::from(c.storage.calls_days) * DAY_MS {
                continue;
            }
            let (db, folder, c) = (self.store.db.clone(), folder.clone(), c.clone());
            if let Err(e) = tokio::task::spawn_blocking(move || write_day(&db, &folder, &c, d)).await? {
                self.change(|t| { t.days.insert(d); })?;
                return Err(e);
            }
        }
        Ok(())
    }
    /// A big delete sends no word about each call. Its days are written again, and once more when it's undone.
    async fn follow_trash(&self, zone: String) -> Result<()> {
        let known = lock(&self.todo).trash.clone();
        let now: BTreeMap<i64, BTreeSet<Date>> = self.store.db.read_async(move |c| {
            let batches: Vec<i64> = c.prepare_cached("SELECT DISTINCT batch FROM trash")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            batches.into_iter().map(|b| {
                if let Some(days) = known.get(&b) {
                    return Ok((b, days.clone()));
                }
                let at: Vec<i64> = c.prepare_cached("SELECT DISTINCT json_extract(call,'$.started_at')/900000*900000 FROM trash WHERE batch=?1")?.query_map([b], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                Ok((b, at.into_iter().map(|ms| date(&zone, ms)).collect()))
            }).collect()
        }).await?;
        self.change(|t| {
            let changed: Vec<Date> = now.iter().filter(|(b, _)| !t.trash.contains_key(b)).chain(t.trash.iter().filter(|(b, _)| !now.contains_key(b))).flat_map(|(_, d)| d.iter().copied()).collect();
            t.days.extend(changed);
            t.trash = now;
        })
    }
    async fn all_days(&self, zone: String) -> Result<BTreeSet<Date>> {
        self.store.db.read_async(move |c| {
            let quarter = 6 * 3_600_000;
            let at: Vec<i64> = c.prepare(&format!("SELECT DISTINCT started_at/{quarter} FROM calls WHERE transcript<>''"))?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            // Both ends, as a day may begin in between.
            Ok(at.into_iter().flat_map(|q| [q * quarter, (q + 1) * quarter - 1]).map(|ms| date(&zone, ms)).collect())
        }).await
    }
}

fn write_day(db: &sm_core::Db, folder: &Path, c: &Config, d: Date) -> Result<()> {
    let tz = &c.site.timezone;
    let lines = lines(db, start(tz, d), start(tz, d.checked_add(1.day())?))?;
    let format = match c.storage.archive.format.as_str() { "csv" => "csv", "jsonl" => "jsonl", _ => "txt" };
    let file = folder.join(format!("{d}.{format}"));
    if lines.is_empty() && !file.exists() {
        return Ok(());
    }
    let text = match format { "csv" => csv(&lines, tz), "jsonl" => jsonl(&lines, tz)?, _ => txt(&lines, tz) };
    if std::fs::read(&file).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    let tmp = file.with_extension(format!("{format}.tmp"));
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&tmp, &text)).and_then(|()| std::fs::rename(&tmp, &file)).with_context(|| format!("can't write {}; is it open in another program?", file.display()))
}

fn lines(db: &sm_core::Db, from: i64, to: i64) -> Result<Vec<Line>> {
    db.read(|c| {
        let mut q = c.prepare_cached("SELECT c.id,c.started_at,s.name,c.tgid,COALESCE(NULLIF(t.label,''),'TG '||c.tgid),COALESCE(t.service,'other'),
            COALESCE((SELECT COALESCE(NULLIF(r.alias,''),NULLIF(cs.alias,''),cs.radio_id) FROM call_sources cs LEFT JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id WHERE cs.call_id=c.id ORDER BY cs.seq LIMIT 1),''),
            c.duration_ms,COALESCE(c.priority,''),COALESCE(c.incident_type,''),CASE WHEN c.lat IS NULL THEN '' ELSE COALESCE(json_extract(c.placement,'$.label'),'') END,c.lat,c.lon,c.transcript
            FROM calls c JOIN systems s ON s.id=c.system_id LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid
            WHERE c.started_at>=?1 AND c.started_at<?2 AND c.transcript<>'' ORDER BY c.started_at,c.id")?;
        let text = |r: &rusqlite::Row, i: usize| -> rusqlite::Result<String> {
            use rusqlite::types::ValueRef;
            Ok(match r.get_ref(i)? { ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(), ValueRef::Integer(n) => n.to_string(), _ => String::new() })
        };
        Ok(q.query_map(params![from, to], |r| Ok(Line {
            id: r.get(0)?, at: r.get(1)?, system: text(r, 2)?, tgid: r.get(3)?, channel: text(r, 4)?, service: text(r, 5)?, radio: text(r, 6)?, ms: r.get(7)?, priority: text(r, 8)?,
            kind: text(r, 9)?, address: text(r, 10)?, lat: r.get(11)?, lon: r.get(12)?, text: text(r, 13)?,
        }))?.collect::<rusqlite::Result<_>>()?)
    })
}

/// On one line: words from the radio mustn't look like another entry.
fn flat(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}
fn txt(lines: &[Line], tz: &str) -> String {
    let mut out = String::new();
    for l in lines {
        let notes: Vec<String> = [l.priority.to_uppercase(), flat(&l.kind), flat(&l.address)].into_iter().filter(|s| !s.is_empty()).collect();
        let radio = if l.radio.is_empty() { String::new() } else { format!(" | {}", flat(&l.radio)) };
        let notes = if notes.is_empty() { String::new() } else { format!(" [{}]", notes.join(", ")) };
        let _ = writeln!(out, "{} | {}{radio} | {}{notes}", sm_core::clock::local(tz, l.at, "%H:%M:%S"), flat(&l.channel), flat(&l.text));
    }
    out
}
fn csv(lines: &[Line], tz: &str) -> String {
    // With the mark, Excel reads it as UTF-8.
    let mut out = format!("\u{feff}{HEADER}\r\n");
    let number = |n: Option<f64>| n.map(|n| format!("{n:.6}")).unwrap_or_default();
    for l in lines {
        let words = [&l.system, &l.channel, &l.service, &l.radio, &l.priority, &l.kind, &l.address, &l.text].map(|s| cell(s));
        let [system, channel, service, radio, priority, kind, address, text] = words;
        let when = sm_core::clock::local(tz, l.at, "%Y-%m-%d,%H:%M:%S");
        let _ = write!(out, "{},{when},{system},{},{channel},{service},{radio},{:.1},{priority},{kind},{address},{},{},{text}\r\n", l.id, l.tgid, l.ms as f64 / 1000.0, number(l.lat), number(l.lon));
    }
    out
}
/// Spreadsheets run a cell that starts like a formula, and anyone with a radio or an upload key can put text here.
fn cell(s: &str) -> String {
    let s = flat(s);
    let formula = s.starts_with(['=', '+', '-', '@', '|', '%', '＝', '＋', '－', '＠']);
    format!("\"{}{}\"", if formula { "'" } else { "" }, s.replace('"', "\"\""))
}
fn jsonl(lines: &[Line], tz: &str) -> Result<String> {
    let mut out = String::new();
    for l in lines {
        let v = serde_json::json!({ "id": l.id, "at": l.at, "time": sm_core::clock::local(tz, l.at, "%Y-%m-%dT%H:%M:%S%:z"), "system": l.system, "tgid": l.tgid, "channel": l.channel, "service": l.service,
            "radio": l.radio, "durationMs": l.ms, "priority": l.priority, "type": l.kind, "address": l.address, "lat": l.lat, "lon": l.lon, "transcript": l.text });
        out += &serde_json::to_string(&v)?;
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_cannot_be_formulas() {
        for (from, to) in [("=1+1", "\"'=1+1\""), ("\t =cmd|x", "\"'=cmd|x\""), ("@SUM(A1)", "\"'@SUM(A1)\""), ("-5", "\"'-5\""), ("say \"hi\", 4", "\"say \"\"hi\"\", 4\""), ("a\r\n=b", "\"a =b\"")] {
            assert_eq!(cell(from), to);
        }
    }

    #[test]
    fn days_begin_at_local_midnight() {
        let tz = "America/Detroit";
        // 2026-03-08 has 23 hours there.
        let noon = 1_772_989_200_000;
        let d = date(tz, noon);
        assert_eq!(d.to_string(), "2026-03-08");
        assert_eq!(start(tz, d.checked_add(1.day()).unwrap()) - start(tz, d), 23 * 3_600_000);
        assert_eq!(day_start(tz, noon), start(tz, d));
    }
}
