//! Where audio, transcripts and backups are kept.
//!
//! A new recording always goes to the data folder first, so a call never waits for a NAS or for S3.
//! If the settings want it elsewhere it's 'parked', and one background job brings it there once the call
//! has been read. The same job moves everything after the settings change.

pub mod archive;
mod bucket;
mod compress;
pub mod examples;
mod m4a;
mod folder;
mod gone;
mod keep;
mod paths;
mod places;
mod settle;
#[cfg(feature = "testing")]
pub mod testing;
mod usage;

pub use compress::{mp3, together};
pub use m4a::m4a;
pub use paths::{is_safe, mime};
pub use usage::Usage;

use anyhow::Result;
use bucket::Bucket;
use bytes::Bytes;
use futures_util::{StreamExt, stream::BoxStream};
use places::{Known, Wanted, wanted};
use sm_core::{ConfigStore, Db, config::{S3, Storage}, now_ms};
use std::collections::{HashMap, VecDeque};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

/// A place that didn't answer is left alone this long, so pages and uploads don't wait for it one by one.
const AWAY: Duration = Duration::from_secs(20);
/// Windows itself takes up to a minute to notice that a share is gone.
const FOLDER_PATIENCE: Duration = Duration::from_secs(10);
/// Recordings from S3 up to this size are fetched whole and kept a while: a browser asks for one in several pieces.
const WHOLE: u64 = 8 << 20;
const CACHE: usize = 64 << 20;

/// `audio_place` of a recording in an older Scanner Map's bucket (`storage.old_s3`). That program may still use it, so it's
/// played from there and nothing else: no clean-up, move or deleted call ever touches the file.
pub const BORROWED: &str = "borrowed";

#[derive(Debug, Clone, thiserror::Error)]
pub enum Trouble {
    #[error("this call's audio isn't kept any more")]
    Missing,
    /// Try again later. The text is for the admin.
    #[error("{0}")]
    Away(String),
}

#[derive(Clone)]
pub struct Store(Arc<Inner>);
pub struct Inner {
    cfg: ConfigStore,
    db: Db,
    /// `audio` in the data folder: where everything starts.
    inbox: PathBuf,
    known: Mutex<Known>,
    clients: Mutex<HashMap<String, Bucket>>,
    away: Mutex<HashMap<String, (Instant, String)>>,
    cache: Mutex<VecDeque<(String, Bytes)>>,
    gone: gone::List,
    /// One at a time: moving, making smaller, deleting.
    work: tokio::sync::Mutex<()>,
    wake: tokio::sync::Notify,
    job: Mutex<Option<settle::Job>>,
    /// Pairs of places looked at lately: whether both are really the same one.
    same: Mutex<HashMap<(String, String), (Instant, bool)>>,
    #[cfg(test)]
    pretend_free: Mutex<Option<u64>>,
}
impl Deref for Store {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

/// One store per data folder, so everybody knows what's away and nobody works against another.
static OPEN: Mutex<Vec<(PathBuf, Weak<Inner>)>> = Mutex::new(vec![]);

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Written beside, then swapped in; only for the owner, as it may hold keys.
pub(crate) fn write_json(file: &Path, v: &impl serde::Serialize) -> Result<()> {
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(v)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(std::fs::rename(&tmp, file)?)
}

/// A recording that was found, ready to be read.
pub enum Audio {
    Memory(Bytes),
    File(PathBuf, u64),
    #[doc(hidden)]
    Remote(Remote, u64),
}
pub struct Remote(Bucket, String);

impl Audio {
    pub fn size(&self) -> u64 {
        match self {
            Self::Memory(b) => b.len() as u64,
            Self::File(_, n) | Self::Remote(_, n) => *n,
        }
    }
    pub async fn read(&self) -> Result<Bytes, Trouble> {
        match self {
            Self::Memory(b) => Ok(b.clone()),
            Self::File(p, _) => {
                let p = p.clone();
                tokio::task::spawn_blocking(move || folder::read(&p)).await.map_err(|e| Trouble::Away(e.to_string()))?
            }
            Self::Remote(r, _) => r.0.get(&r.1, u64::MAX).await?.1.ok_or(Trouble::Missing),
        }
    }
    /// `len` bytes from `start`; both must lie within the recording.
    pub async fn stream(&self, start: u64, len: u64) -> Result<BoxStream<'static, std::io::Result<Bytes>>, Trouble> {
        let gone = |e: std::io::Error| if e.kind() == std::io::ErrorKind::NotFound { Trouble::Missing } else { Trouble::Away(e.to_string()) };
        Ok(match self {
            Self::Memory(b) => {
                let end = (start + len).min(b.len() as u64) as usize;
                futures_util::stream::iter([Ok(b.slice((start as usize).min(end)..end))]).boxed()
            }
            Self::File(p, _) => {
                let mut f = tokio::fs::File::open(p).await.map_err(gone)?;
                f.seek(std::io::SeekFrom::Start(start)).await.map_err(gone)?;
                tokio_util::io::ReaderStream::new(f.take(len)).boxed()
            }
            Self::Remote(..) if len == 0 => futures_util::stream::empty().boxed(),
            Self::Remote(r, _) => r.0.range(&r.1, start, len).await?,
        })
    }
}

impl Store {
    /// The store of this data folder; the same one every time.
    pub fn of(cfg: &ConfigStore, db: &Db) -> Self {
        let mut open = lock(&OPEN);
        open.retain(|(_, w)| w.strong_count() > 0);
        if let Some(s) = open.iter().find(|(p, _)| p == cfg.data_dir()).and_then(|(_, w)| w.upgrade()) {
            return Self(s);
        }
        let data = cfg.data_dir();
        let known = std::fs::read(data.join("storage-places.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // Looked for every few seconds, among perhaps a million calls.
        if let Err(e) = db.write(|tx| Ok(tx.execute_batch("CREATE INDEX IF NOT EXISTS calls_parked ON calls(id) WHERE audio_place='parked'")?)) {
            tracing::warn!("Couldn't prepare the database for storage: {e:#}");
        }
        let s = Arc::new(Inner {
            cfg: cfg.clone(), db: db.clone(), inbox: data.join("audio"), known: Mutex::new(known), clients: Mutex::default(), away: Mutex::default(), cache: Mutex::default(),
            gone: gone::List::open(data), work: tokio::sync::Mutex::default(), wake: tokio::sync::Notify::new(), job: Mutex::new(settle::Job::load(data)), same: Mutex::default(),
            #[cfg(test)]
            pretend_free: Mutex::default(),
        });
        open.push((data.to_path_buf(), Arc::downgrade(&s)));
        Self(s)
    }

    /// Saves a new recording here and now; returns its `audio_place`. Blocking, and quick.
    pub fn save(&self, rel: &str, data: &[u8]) -> Result<&'static str> {
        folder::write(&self.inbox, rel, data)?;
        Ok(self.first_place())
    }
    /// 'local' when new recordings are to stay in the data folder, else 'parked' until they've been brought away.
    pub fn first_place(&self) -> &'static str {
        let w = self.wanted();
        if w.bucket.is_none() && w.folder.as_ref() == Some(&self.inbox) { "local" } else { "parked" }
    }

    /// Finds a recording wherever it is. `place` is what the database says, and only sets the order:
    /// a call may be on its way from one place to another.
    pub async fn open(&self, rel: &str, place: &str) -> Result<Audio, Trouble> {
        if !is_safe(rel) {
            return Err(Trouble::Missing);
        }
        if let Ok((p, n)) = folder::find(&self.inbox, rel) {
            return Ok(Audio::File(p, n));
        }
        if let Some(b) = self.cached(rel) {
            return Ok(Audio::Memory(b));
        }
        if place == BORROWED {
            let old = self.settings().old_s3;
            return if old.bucket.trim().is_empty() { Err(Trouble::Missing) } else { self.in_buckets(&[old], rel).await };
        }
        let known = self.known();
        let (folders, buckets) = (self.folders(&known), self.buckets(&known));
        let mut away = None;
        // The likelier kind first. The other one is still asked: better a slow answer than a wrong "it's gone".
        for remote in [place == "remote", place != "remote"] {
            let found = if remote { self.in_buckets(&buckets, rel).await } else { self.in_folders(&folders[1..], rel).await };
            match found {
                Ok(a) => return Ok(a),
                Err(Trouble::Missing) => {}
                Err(e) => away = away.or(Some(e)),
            }
        }
        Err(away.unwrap_or(Trouble::Missing))
    }
    pub async fn read(&self, rel: &str, place: &str) -> Result<Bytes, Trouble> {
        match self.open(rel, place).await?.read().await {
            // It moved between finding and reading.
            Err(Trouble::Missing) => self.open(rel, place).await?.read().await,
            r => r,
        }
    }
    pub async fn exists(&self, rel: &str, place: &str) -> Result<bool, Trouble> {
        match self.open(rel, place).await {
            Ok(_) => Ok(true),
            Err(Trouble::Missing) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// For audio whose call was deleted: it goes everywhere, now or as soon as every place answers.
    pub fn delete(&self, rel: &str, place: &str) -> Result<()> {
        self.gone.add(vec![gone::Gone::now(rel, place)])?;
        self.wake.notify_one();
        Ok(())
    }

    /// For a recording that somebody may be reading at this moment: it goes in ten minutes.
    pub fn delete_later(&self, rel: &str, place: &str) -> Result<()> {
        self.gone.add(vec![gone::Gone { after: sm_core::now_ms() + compress::GRACE_MS, ..gone::Gone::now(rel, place) }])
    }

    async fn in_folders(&self, folders: &[PathBuf], rel: &str) -> Result<Audio, Trouble> {
        let mut away = None;
        for f in folders {
            let r = rel.to_string();
            match self.with_folder(f, move |root| folder::find(root, &r)).await {
                Ok((p, n)) => return Ok(Audio::File(p, n)),
                Err(Trouble::Missing) => {}
                Err(e) => away = away.or(Some(e)),
            }
        }
        Err(away.unwrap_or(Trouble::Missing))
    }
    async fn in_buckets(&self, buckets: &[S3], rel: &str) -> Result<Audio, Trouble> {
        let mut away = None;
        for set in buckets {
            match self.with_bucket(set, |b| async move { Ok((b.get(rel, WHOLE).await?, b)) }).await {
                Ok(((_, Some(data)), _)) => {
                    self.keep_in_memory(rel, &data);
                    return Ok(Audio::Memory(data));
                }
                Ok(((n, None), b)) => return Ok(Audio::Remote(Remote(b, rel.into()), n)),
                Err(Trouble::Missing) => {}
                Err(e) => away = away.or(Some(e)),
            }
        }
        Err(away.unwrap_or(Trouble::Missing))
    }

    fn cached(&self, rel: &str) -> Option<Bytes> {
        lock(&self.cache).iter().find(|(r, _)| r == rel).map(|(_, b)| b.clone())
    }
    fn keep_in_memory(&self, rel: &str, data: &Bytes) {
        let mut c = lock(&self.cache);
        c.retain(|(r, _)| r != rel);
        c.push_back((rel.into(), data.clone()));
        while c.iter().map(|(_, b)| b.len()).sum::<usize>() > CACHE {
            c.pop_front();
        }
    }

    /// Runs `f` on a folder that may be on another computer: not at all while it's away, and never for long.
    async fn with_folder<T: Send + 'static>(&self, root: &Path, f: impl FnOnce(&Path) -> Result<T, Trouble> + Send + 'static) -> Result<T, Trouble> {
        let own = root == self.inbox;
        let key = root.to_string_lossy().into_owned();
        self.answering(&key)?;
        let marked = own || lock(&self.known).is_marked(root);
        let at = root.to_path_buf();
        let work = tokio::task::spawn_blocking(move || {
            if !own {
                folder::check(&at, marked)?;
            }
            f(&at)
        });
        let r = match tokio::time::timeout(FOLDER_PATIENCE, work).await {
            Ok(r) => r.unwrap_or_else(|e| Err(Trouble::Away(e.to_string()))),
            Err(_) => Err(Trouble::Away(format!("{key} doesn't answer."))),
        };
        if !marked && !matches!(r, Err(Trouble::Away(_))) {
            self.remember(|k| k.mark(root));
        }
        self.note(&key, r)
    }
    async fn with_bucket<T, F: Future<Output = Result<T, Trouble>>>(&self, set: &S3, f: impl FnOnce(Bucket) -> F) -> Result<T, Trouble> {
        let key = serde_json::to_string(set).unwrap_or_default();
        self.answering(&key)?;
        let made = lock(&self.clients).get(&key).cloned();
        let b = match made {
            Some(b) => b,
            None => {
                let b = Bucket::new(set)?;
                lock(&self.clients).insert(key.clone(), b.clone());
                b
            }
        };
        self.note(&key, f(b).await)
    }
    fn answering(&self, key: &str) -> Result<(), Trouble> {
        match lock(&self.away).get(key) {
            Some((until, why)) if *until > Instant::now() => Err(Trouble::Away(why.clone())),
            _ => Ok(()),
        }
    }
    fn note<T>(&self, key: &str, r: Result<T, Trouble>) -> Result<T, Trouble> {
        let mut away = lock(&self.away);
        match &r {
            Err(Trouble::Away(why)) => { away.insert(key.into(), (Instant::now() + AWAY, why.clone())); }
            _ => { away.remove(key); }
        }
        r
    }

    fn settings(&self) -> Storage {
        self.cfg.get().storage.clone()
    }
    fn wanted(&self) -> Wanted {
        wanted(&self.settings(), &self.inbox)
    }
    /// Up to date with the settings.
    fn known(&self) -> Known {
        let s = self.settings();
        self.remember(|k| { k.follow(&s, &self.inbox); });
        lock(&self.known).clone()
    }
    fn remember(&self, change: impl FnOnce(&mut Known)) {
        let mut k = lock(&self.known);
        let before = k.clone();
        change(&mut k);
        if *k != before && let Err(e) = write_json(&self.cfg.data_dir().join("storage-places.json"), &*k) {
            tracing::error!("Couldn't save where audio is kept: {e:#}");
        }
    }
    fn free(&self, root: &Path) -> Option<u64> {
        #[cfg(test)]
        if let Some(n) = *lock(&self.pretend_free) {
            return Some(n);
        }
        folder::free(root)
    }

    /// Tries settings that needn't be saved yet: every place gets a small file written, read and deleted.
    pub async fn test(&self, s: &Storage) -> Result<String> {
        let mut said = vec![];
        let folder = s.audio_folder.trim();
        for (what, path) in [("audio folder", folder), ("backup folder", s.backup_folder.trim()), ("transcript folder", if s.archive.enabled { s.archive.folder.trim() } else { "" })] {
            if path.is_empty() {
                continue;
            }
            anyhow::ensure!(Path::new(path).is_absolute(), "The {what} needs a whole path, like D:\\Scanner or \\\\nas\\scanner.");
            let root = PathBuf::from(path);
            let (at, mark) = (root.clone(), what == "audio folder");
            let work = tokio::task::spawn_blocking(move || {
                folder::test(&at)?;
                if mark { folder::mark(&at)?; }
                Ok::<_, Trouble>(folder::free(&at))
            });
            let free = tokio::time::timeout(Duration::from_secs(45), work).await.map_err(|_| anyhow::anyhow!("{path} doesn't answer."))???;
            if mark {
                self.remember(|k| k.mark(&root));
            }
            lock(&self.away).remove(&*root.to_string_lossy());
            said.push(format!("The {what} works{}.", free.map_or_else(String::new, |f| format!(" and has {} GB free", f >> 30))));
        }
        if matches!(s.place.as_str(), "s3" | "both") {
            anyhow::ensure!(places::has_bucket(s), "Enter the bucket's name.");
            anyhow::ensure!(!s.s3.access_key.trim().is_empty() && !s.s3.secret_key.trim().is_empty(), "Enter the access key and the secret key.");
            let took = Bucket::new(&s.s3)?.test().await?;
            lock(&self.away).remove(&serde_json::to_string(&s.s3)?);
            said.push(format!("The bucket \"{}\" works; saving took {} ms.", s.s3.bucket.trim(), took.as_millis()));
        }
        self.wake.notify_one();
        Ok(if said.is_empty() { format!("Audio stays in {}.", self.inbox.display()) } else { said.join(" ") })
    }

    /// Where daily copies of the database go.
    pub fn backup_folder(&self) -> PathBuf {
        let set = self.settings().backup_folder;
        if Path::new(set.trim()).is_absolute() { set.trim().into() } else { self.cfg.data_dir().join("backups") }
    }

    /// Deletes what's due and used by no call. What can't be reached stays on the list.
    async fn sweep(&self) -> Result<()> {
        loop {
            let due = self.gone.due(now_ms(), 256);
            if due.is_empty() {
                return Ok(());
            }
            let paths: Vec<String> = due.iter().map(|g| g.path.clone()).collect();
            let used = self.db.read_async(move |c| gone::in_use(c, &paths)).await?;
            let results: Vec<(gone::Gone, bool)> = futures_util::stream::iter(due).map(|g| {
                let kept = used.contains(&g.path);
                async move { if kept { (g, true) } else { let ok = self.delete_now(&g).await; (g, ok) } }
            }).buffer_unordered(8).collect().await;
            let (done, stuck): (Vec<_>, Vec<_>) = results.into_iter().partition(|(_, ok)| *ok);
            self.gone.finished(&done.into_iter().map(|d| d.0).collect::<Vec<_>>())?;
            self.gone.later(&stuck.into_iter().map(|d| d.0).collect::<Vec<_>>(), now_ms() + 60_000);
        }
    }
    async fn delete_now(&self, g: &gone::Gone) -> bool {
        let known = self.known();
        lock(&self.cache).retain(|(r, _)| *r != g.path);
        let mut ok = true;
        for f in self.folders(&known) {
            let rel = g.path.clone();
            ok &= self.with_folder(&f, move |root| folder::delete(root, &rel)).await.is_ok();
        }
        // A call that was only ever here costs no request.
        for b in self.buckets(&known).iter().filter(|_| g.place != "local") {
            ok &= self.with_bucket(b, |b| async move { b.delete(&g.path).await }).await.is_ok();
        }
        ok
    }
    /// Every folder that may hold recordings, the data folder first.
    fn folders(&self, known: &Known) -> Vec<PathBuf> {
        let others = self.wanted().folder.into_iter().chain(known.earlier_folders.iter().cloned()).filter(|f| *f != self.inbox);
        std::iter::once(self.inbox.clone()).chain(others).collect()
    }
    /// Every bucket that may, the one in the settings first.
    fn buckets(&self, known: &Known) -> Vec<S3> {
        known.bucket().into_iter().chain(&known.earlier_buckets).cloned().collect()
    }
}
