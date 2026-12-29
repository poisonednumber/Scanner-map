//! Brings each recording to where the settings want it: parked ones all day, all of them when asked.
//!
//! Always in this order: copy, check the copy, switch the call's row, delete the old copy. Stopped anywhere
//! in between, doing it again finishes the job, and at least one good copy exists throughout.

use crate::places::Wanted;
use crate::keep::{self, BUSY};
use crate::{Store, Trouble, bucket, folder, lock};
use anyhow::{Result, bail};
use bytes::Bytes;
use futures_util::StreamExt;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use sm_core::{Bus, config::S3};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BATCH: usize = 64;
const AT_ONCE: usize = 8;
const LOOK_EVERY: Duration = Duration::from_secs(5);
const ROOM_EVERY: Duration = Duration::from_secs(60);
/// How long an answer to "are these two the same place?" is good for.
const SAME_FOR: Duration = Duration::from_secs(60);
/// While a place is away.
const WAITS_S: [u64; 7] = [5, 10, 20, 40, 80, 160, 300];

/// A move of everything, kept on disk so a restart goes on with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Job {
    last: i64,
    up_to: i64,
    pub(crate) done: i64,
    pub(crate) total: i64,
    /// Calls whose audio wasn't found anywhere.
    missing: i64,
    /// Old copies that couldn't be deleted.
    left: i64,
    /// The settings it's for.
    to: String,
}
impl Job {
    fn file(data: &Path) -> PathBuf {
        data.join("storage-move.json")
    }
    pub(crate) fn load(data: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::file(data)).ok()?).ok()
    }
}

struct Row {
    id: i64,
    path: String,
    place: String,
}
struct Done {
    /// False when there's no audio to be found.
    found: bool,
    /// Old copies that are still there.
    left: bool,
}

/// A name that counts as a recording and that no recording has.
fn probe() -> String {
    format!("scanner-map-probe-{:016x}.wav", rand::random::<u64>())
}

impl Store {
    /// Works in the background until the program ends.
    pub async fn run(self, bus: Bus) {
        if lock(&self.job).is_some() {
            tokio::spawn(self.clone().move_all(bus));
        }
        let (mut failures, mut room, mut settings) = (0_usize, None::<Instant>, self.cfg.watch());
        loop {
            self.known(); // takes note of every change of settings
            let wait = match self.bring_parked().await {
                Ok(()) => {
                    if failures > 0 {
                        tracing::info!("The audio storage answers again; everything parked has been brought there");
                    }
                    failures = 0;
                    LOOK_EVERY
                }
                Err(e) => {
                    if failures == 0 {
                        tracing::warn!("New audio waits on this computer: {e:#}");
                    }
                    failures += 1;
                    Duration::from_secs(WAITS_S[(failures - 1).min(WAITS_S.len() - 1)])
                }
            };
            if let Err(e) = self.tidy(&mut room).await {
                tracing::warn!("Audio storage: {e:#}");
            }
            tokio::select! {
                () = self.wake.notified() => {}
                _ = settings.changed() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }
    async fn tidy(&self, room: &mut Option<Instant>) -> Result<()> {
        if room.is_none_or(|t| t.elapsed() > ROOM_EVERY) {
            *room = Some(Instant::now());
            self.make_room().await?;
        }
        let _one = self.work.lock().await;
        self.sweep().await
    }

    /// Only calls that have been read: until then their audio is needed here.
    pub(crate) async fn bring_parked(&self) -> Result<()> {
        // This is the attempt that finds out whether a place is back.
        lock(&self.away).clear();
        loop {
            let _one = self.work.lock().await;
            let rows = self.rows(format!("audio_place='parked' AND NOT {BUSY} ORDER BY id LIMIT {BATCH}"), vec![]).await?;
            if rows.is_empty() {
                return Ok(());
            }
            let results = self.settle_all(rows, false).await;
            for (row, r) in results {
                if !r?.found {
                    tracing::warn!("The audio of call {} isn't there any more ({})", row.id, row.path);
                    self.db.write_async(move |tx| Ok(tx.execute("UPDATE calls SET audio_place='local' WHERE id=?1 AND audio_path=?2", params![row.id, row.path])?)).await?;
                }
            }
        }
    }
    async fn rows(&self, filter: String, args: Vec<i64>) -> Result<Vec<Row>> {
        self.db.read_async(move |c| {
            let mut q = c.prepare_cached(&format!("SELECT id,audio_path,audio_place FROM calls WHERE audio_path IS NOT NULL AND audio_place<>'borrowed' AND {filter}"))?;
            Ok(q.query_map(rusqlite::params_from_iter(args), |r| Ok(Row { id: r.get(0)?, path: r.get(1)?, place: r.get(2)? }))?.collect::<rusqlite::Result<_>>()?)
        }).await
    }
    /// In the order they came.
    async fn settle_all(&self, rows: Vec<Row>, everywhere: bool) -> Vec<(Row, Result<Done>)> {
        futures_util::stream::iter(rows).map(|row| async move { let r = self.settle(&row, everywhere).await; (row, r) }).buffered(AT_ONCE).collect().await
    }

    /// `everywhere` also looks for old copies in places used before.
    async fn settle(&self, row: &Row, everywhere: bool) -> Result<Done> {
        let w = self.wanted();
        let mut data: Option<Bytes> = None;
        if let Some(f) = &w.folder && !self.in_folder(f, &row.path).await? {
            let Some(d) = self.fetch(row).await? else { return Ok(Done { found: false, left: false }) };
            self.write_to(f, &row.path, d.clone()).await?;
            data = Some(d);
        }
        if let Some(b) = &w.bucket && !self.in_bucket(b, row).await? {
            let d = match data { Some(d) => d, None => match self.fetch(row).await? { Some(d) => d, None => return Ok(Done { found: false, left: false }) } };
            self.with_bucket(b, |b| async move { b.put(&row.path, d).await }).await?;
        }
        let place = match (&w.folder, &w.bucket) { (_, None) => "local", (None, _) => "remote", _ => "both" };
        let (id, path) = (row.id, row.path.clone());
        let switched = self.db.write_async(move |tx| Ok(tx.execute("UPDATE calls SET audio_place=?1 WHERE id=?2 AND audio_path=?3", params![place, id, path])?)).await? > 0;
        if !switched {
            // Deleted meanwhile. The list knows whether it can still come back, and takes away what was just copied.
            self.delete(&row.path, "both")?;
            return Ok(Done { found: true, left: false });
        }
        Ok(Done { found: true, left: !self.clear_old(&w, &row.path, everywhere).await })
    }

    async fn fetch(&self, row: &Row) -> Result<Option<Bytes>> {
        match self.read(&row.path, &row.place).await {
            Ok(d) => Ok(Some(d)),
            Err(Trouble::Missing) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    async fn in_folder(&self, f: &Path, rel: &str) -> Result<bool, Trouble> {
        let r = rel.to_string();
        match self.with_folder(f, move |root| folder::find(root, &r)).await {
            Ok(_) => Ok(true),
            Err(Trouble::Missing) => Ok(false),
            Err(e) => Err(e),
        }
    }
    async fn in_bucket(&self, b: &S3, row: &Row) -> Result<bool, Trouble> {
        if !matches!(row.place.as_str(), "remote" | "both") {
            return Ok(false);
        }
        // The row doesn't say which bucket. With only one there's no question.
        if self.known().earlier_buckets.is_empty() {
            return Ok(true);
        }
        match self.with_bucket(b, |b| async move { b.size(&row.path).await }).await {
            Ok(_) => Ok(true),
            Err(Trouble::Missing) => Ok(false),
            Err(e) => Err(e),
        }
    }
    async fn write_to(&self, f: &Path, rel: &str, data: Bytes) -> Result<(), Trouble> {
        let need = keep::FLOOR + data.len() as u64;
        let (at, rel) = (f.to_path_buf(), rel.to_string());
        if self.free(&at).is_some_and(|free| free < need) {
            return Err(Trouble::Away(format!("{} is nearly full.", at.display())));
        }
        self.with_folder(f, move |root| folder::write_verified(root, &rel, &data)).await
    }

    /// True when no old copy is left.
    async fn clear_old(&self, w: &Wanted, rel: &str, everywhere: bool) -> bool {
        let known = self.known();
        let mut ok = true;
        for f in self.folders(&known).into_iter().filter(|f| w.folder.as_ref() != Some(f) && (everywhere || *f == self.inbox)) {
            if let Some(new) = &w.folder {
                match self.same_folder(new, &f).await {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(_) => { ok = false; continue; }
                }
            }
            let r = rel.to_string();
            ok &= self.with_folder(&f, move |root| folder::delete(root, &r)).await.is_ok();
        }
        if everywhere {
            for b in self.buckets(&known).iter().filter(|b| !w.bucket.as_ref().is_some_and(|x| bucket::same_place(x, b))) {
                if let Some(new) = &w.bucket {
                    match self.same_bucket(new, b).await {
                        Ok(true) => continue,
                        Ok(false) => {}
                        Err(_) => { ok = false; continue; }
                    }
                }
                ok &= self.with_bucket(b, |b| async move { b.delete(rel).await }).await.is_ok();
            }
        }
        ok
    }

    /// One folder can have several names: other capitals, a drive letter and a network path, a link. Deleting the "old"
    /// copy there would delete the only one, so a small file put in one is looked for in the other.
    async fn same_folder(&self, new: &Path, old: &Path) -> Result<bool, Trouble> {
        let pair = (new.to_string_lossy().into_owned(), old.to_string_lossy().into_owned());
        if let Some(known) = self.looked_at(&pair) {
            return Ok(known);
        }
        let name = probe();
        let put = name.clone();
        self.with_folder(new, move |root| folder::write(root, &put, b"probe")).await?;
        let look = name.clone();
        let seen = match self.with_folder(old, move |root| folder::find(root, &look)).await {
            Ok(_) => Ok(true),
            Err(Trouble::Missing) => Ok(false),
            Err(e) => Err(e),
        };
        self.with_folder(new, move |root| folder::delete(root, &name)).await?;
        self.looked(pair, seen?)
    }
    /// The same for S3, which can be reached by several addresses.
    async fn same_bucket(&self, new: &S3, old: &S3) -> Result<bool, Trouble> {
        let pair = (bucket::id(new), bucket::id(old));
        if let Some(known) = self.looked_at(&pair) {
            return Ok(known);
        }
        let name = &probe();
        self.with_bucket(new, |b| async move { b.put(name, Bytes::from_static(b"probe")).await }).await?;
        let seen = match self.with_bucket(old, |b| async move { b.size(name).await }).await {
            Ok(_) => Ok(true),
            Err(Trouble::Missing) => Ok(false),
            Err(e) => Err(e),
        };
        self.with_bucket(new, |b| async move { b.delete(name).await }).await?;
        self.looked(pair, seen?)
    }
    fn looked_at(&self, pair: &(String, String)) -> Option<bool> {
        lock(&self.same).get(pair).filter(|x| x.0.elapsed() < SAME_FOR).map(|x| x.1)
    }
    fn looked(&self, pair: (String, String), same: bool) -> Result<bool, Trouble> {
        lock(&self.same).insert(pair, (Instant::now(), same));
        Ok(same)
    }

    /// Starts bringing all existing audio to where the settings say.
    pub async fn start_move(&self, bus: Bus) -> Result<()> {
        let job = self.new_job().await?;
        {
            let mut slot = lock(&self.job);
            if slot.is_some() {
                bail!("Audio is being moved already.");
            }
            crate::write_json(&Job::file(self.cfg.data_dir()), &job)?;
            *slot = Some(job);
        }
        tokio::spawn(self.clone().move_all(bus));
        Ok(())
    }
    async fn new_job(&self) -> Result<Job> {
        self.known(); // takes note of the place used so far
        let (up_to, total) = self.db.read_async(|c| Ok(c.query_row("SELECT COALESCE(MAX(id),0),COUNT(*) FROM calls WHERE audio_path IS NOT NULL AND audio_place<>'borrowed'", [], |r| Ok((r.get(0)?, r.get(1)?)))?)).await?;
        Ok(Job { up_to, total, to: self.target(), ..Default::default() })
    }
    fn target(&self) -> String {
        let w = self.wanted();
        format!("{:?} {:?}", w.folder, w.bucket.as_ref().map(bucket::id))
    }

    async fn move_all(self, bus: Bus) {
        let mut failures = 0;
        loop {
            match self.move_some().await {
                Ok(Some(job)) => {
                    failures = 0;
                    bus.progress("storage", format!("Moving audio: {} of {}", job.done, job.total), Some(job.done as f32 / job.total.max(1) as f32));
                }
                Ok(None) => break,
                Err(e) => {
                    let wait = WAITS_S[failures.min(WAITS_S.len() - 1)];
                    failures += 1;
                    tracing::warn!("Moving audio waits {wait} s: {e:#}");
                    let at = lock(&self.job).as_ref().map(|j| j.done as f32 / j.total.max(1) as f32);
                    bus.progress("storage", format!("Waiting to go on moving audio. {e:#}"), at);
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    lock(&self.away).clear();
                }
            }
        }
        match self.finish_move().await {
            Ok(said) => bus.finished("storage", said, None),
            Err(e) => bus.finished("storage", "Moving audio", Some(format!("{e:#}"))),
        }
        bus.send(sm_core::Event::StatusChanged);
    }
    /// The next few; None when there are no more.
    async fn move_some(&self) -> Result<Option<Job>> {
        let Some(mut job) = lock(&self.job).clone() else { return Ok(None) };
        if job.to != self.target() {
            // Settings changed on the way: what was brought to the other place has to come along too.
            job = self.new_job().await?;
        }
        let _one = self.work.lock().await;
        let rows = self.rows(format!("id>?1 AND id<=?2 ORDER BY id LIMIT {BATCH}"), vec![job.last, job.up_to]).await?;
        if rows.is_empty() {
            return Ok(None);
        }
        let mut trouble = None;
        for (row, r) in self.settle_all(rows, true).await {
            match r {
                Ok(d) => {
                    job = Job { last: row.id, done: job.done + 1, missing: job.missing + i64::from(!d.found), left: job.left + i64::from(d.left), ..job };
                }
                // The rest of these is done again; that costs little and skips none.
                Err(e) => {
                    trouble = Some(e);
                    break;
                }
            }
        }
        crate::write_json(&Job::file(self.cfg.data_dir()), &job)?;
        *lock(&self.job) = Some(job.clone());
        trouble.map_or(Ok(Some(job)), Err)
    }
    async fn finish_move(&self) -> Result<String> {
        let job = lock(&self.job).clone().unwrap_or_default();
        let trash: bool = self.db.read_async(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM trash)", [], |r| r.get(0))?)).await?;
        // Deleted calls that can still be brought back have their audio where it was.
        if job.missing == 0 && job.left == 0 && !trash && self.gone.len() == 0 {
            self.remember(crate::places::Known::forget_earlier);
        }
        std::fs::remove_file(Job::file(self.cfg.data_dir()))?;
        *lock(&self.job) = None;
        let mut said = format!("{} recordings are where the settings want them.", job.done - job.missing);
        if job.missing > 0 {
            said += &format!(" {} weren't found anywhere.", job.missing);
        }
        if job.left > 0 {
            said += &format!(" {} old copies couldn't be deleted because their place didn't answer; start again when it's back.", job.left);
        }
        tracing::info!("Moving audio is finished: {said}");
        Ok(said)
    }
}
