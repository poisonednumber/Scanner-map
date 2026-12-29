//! A call's way through: saved first, then heard, read, placed and handed to the CAD board.
//!
//! The database is the queue. A call has an unfinished status until everything is done, so a restart
//! picks up exactly where it stopped.

use crate::{alerts::Alerts, store};
use anyhow::{Context, Result};
use async_trait::async_trait;
use futures_util::{FutureExt, StreamExt, stream};
use sm_storage::examples::{Fix, Fixed};
use sm_audio::Pcm;
use sm_core::{Bus, Call, CallStatus, ConfigStore, Db, Event, Extraction, IncomingCall, Placement, Talkgroup, Transcript, config::NotifyChannel, db, now_ms};
use sm_geo::{GeoQuery, boxes};
use sm_server::{Hub, QueueStats, SourceView, Submitted};
use sm_speech::SpeechHint;
use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, atomic::{AtomicI64, Ordering}};
use std::time::Duration;
use tokio::sync::{Notify, Semaphore};

/// What became of a missed call.
enum Late {
    Read(Box<(Call, Talkgroup, Extraction, Option<Placement>)>),
    /// Deleted meanwhile.
    Gone,
    /// The AI didn't get to it.
    NotNow,
}

/// Calls in work at once. Speech and AI have their own, tighter limits.
const IN_WORK: usize = 16;
const MOST_PARKED: usize = 64;
/// How long the CAD board waits for an earlier call that is still being read.
const ORDER_WAIT: Duration = Duration::from_secs(25);
const SPEECH_RETRY_S: [u64; 4] = [5, 20, 60, 180];
const VOCABULARY: usize = 80;
/// Another recorder's copy is used when it has this many fewer bit errors in each 20 ms of voice. Less isn't audible.
const CLEARER_BY: f64 = 0.6;
/// Calls whose bit errors are remembered. A second copy comes within seconds.
const COMPARED: usize = 500;
/// A call the AI missed longer ago than this keeps the rules' reading, and the board hears only of the later ones.
const CATCH_UP_MS: i64 = 24 * 3_600_000;
const BOARD_CATCH_UP_MS: i64 = 2 * 3_600_000;
/// Live calls go first. When they leave no room for this long, the rest waits for a quieter time.
const LATE_WAIT: Duration = Duration::from_secs(180);

#[derive(Clone)]
pub struct Pipeline(Arc<Inner>);
pub struct Inner {
    pub cfg: ConfigStore,
    pub db: Db,
    pub bus: Bus,
    pub speech: sm_speech::Speech,
    pub ai: sm_ai::Ai,
    pub geo: sm_geo::Geo,
    pub cad: sm_cad::Cad,
    pub alerts: Alerts,
    pub discord: sm_discord::Discord,
    clips: sm_server::clip::Key,
    slots: Semaphore,
    /// Calls that wait for the speech engine keep their audio in memory, so only so many may do that outside of a slot.
    parked: Semaphore,
    line: Line,
    sources: Mutex<BTreeMap<String, SourceView>>,
    /// When the call was made that is being read again now, for the board's clock. 0 when none is.
    behind: AtomicI64,
    /// How often failed calls were taken up again.
    retried: Mutex<std::collections::HashMap<i64, u32>>,
    /// Bit errors of the newest calls.
    errors: Mutex<BTreeMap<i64, f64>>,
    busy: Busy,
    /// Serializes "is it a duplicate?" with the insert that follows.
    intake: tokio::sync::Mutex<()>,
}
impl Deref for Pipeline {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

pub struct Parts {
    pub cfg: ConfigStore,
    pub db: Db,
    pub bus: Bus,
    pub speech: sm_speech::Speech,
    pub ai: sm_ai::Ai,
    pub geo: sm_geo::Geo,
    pub cad: sm_cad::Cad,
}

/// A place among the calls being worked on, given up while waiting.
type Slot<'a> = Option<tokio::sync::SemaphorePermit<'a>>;

/// Why a call is being processed.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    New,
    /// Asked for by hand: no alerts, and the board only hears about it if it doesn't know the call yet.
    Redo { keep_text: bool },
}

impl Pipeline {
    pub fn new(p: Parts) -> Result<Self> {
        let alerts = Alerts::load(&p.db)?;
        let discord = sm_discord::Discord::new(sm_discord::Parts { cfg: p.cfg.clone(), db: p.db.clone(), bus: p.bus.clone(), ai: p.ai.clone(), cad: p.cad.clone() })?;
        let clips = sm_server::clip::Key::open(p.cfg.data_dir())?;
        Ok(Self(Arc::new(Inner {
            cfg: p.cfg, db: p.db, bus: p.bus, speech: p.speech, ai: p.ai, geo: p.geo, cad: p.cad, alerts, discord, clips,
            slots: Semaphore::new(IN_WORK), parked: Semaphore::new(MOST_PARKED), line: Line::default(), sources: Mutex::default(), intake: Default::default(), retried: Mutex::default(), errors: Mutex::default(), busy: Busy::default(), behind: AtomicI64::new(0),
        })))
    }

    /// Takes up what an earlier run left unfinished.
    pub fn resume(&self, ids: Vec<i64>) {
        for id in ids {
            self.start(id, Mode::New);
        }
    }
    /// What that is. Asked before calls can come in, as those are being worked on already.
    pub async fn unfinished(&self) -> Result<Vec<i64>> {
        self.db.read_async(|c| {
            Ok(c.prepare("SELECT id FROM calls WHERE status IN ('received','transcribing','analyzing') ORDER BY started_at")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        }).await
    }
    /// Of the calls that failed, up to `room` that weren't tried too often. Those that no longer count as failed are forgotten.
    pub fn worth_another(&self, failed: Vec<i64>, most: u32, room: usize) -> Vec<i64> {
        let mut tried = self.retried.lock().unwrap_or_else(|e| e.into_inner());
        tried.retain(|id, _| failed.contains(id));
        let again: Vec<i64> = failed.into_iter().filter(|id| tried.get(id).is_none_or(|n| *n < most)).take(room).collect();
        for id in &again {
            *tried.entry(*id).or_default() += 1;
        }
        again
    }
    /// Another go at a call that failed, as if it had just come in: whoever waits for its alert still gets it.
    pub async fn retry(&self, id: i64) -> Result<()> {
        if self.set_status(id, CallStatus::Received).await?.is_some() {
            self.start(id, Mode::New);
        }
        Ok(())
    }

    pub fn set_source(&self, view: SourceView) {
        let now = (view.state.clone(), view.detail.clone());
        let before = self.sources.lock().unwrap_or_else(|e| e.into_inner()).insert(view.name.clone(), view);
        // Every call moves the time of the last one; only a change of state is news.
        if before.is_none_or(|b| (b.state, b.detail) != now) {
            self.bus.send(Event::StatusChanged);
        }
    }
    pub fn clear_sources(&self) {
        self.sources.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn start(&self, id: i64, mode: Mode) {
        let (me, place) = (self.clone(), self.line.join());
        self.busy.begin(id);
        tokio::spawn(async move {
            me.work(id, mode, place).await;
            if me.busy.end(id) {
                me.read_again(id).await;
            }
        });
    }
    async fn work(&self, id: i64, mode: Mode, place: Ticket) {
        let Ok(slot) = self.slots.acquire().await else { return };
        if let Err(e) = caught(self.process(id, mode, &place, &mut Some(slot))).await {
            tracing::error!("Call {id} failed: {e:#}");
            if let Err(e) = self.finish_failed(id, mode, &e).await {
                tracing::error!("Couldn't record that: {e:#}");
            }
        }
    }
    /// A clearer recording came after the words were written down.
    async fn read_again(&self, id: i64) {
        let by_hand = self.db.read_async(move |c| Ok(c.query_row("SELECT COALESCE(speech_engine,'')='manual' FROM calls WHERE id=?1", [id], |r| r.get::<_, bool>(0))?)).await;
        // Deleted meanwhile, or somebody wrote the right words already.
        if by_hand.unwrap_or(true) {
            return;
        }
        if let Err(e) = Hub::redo(self, id, false).await {
            tracing::warn!("Call {id} keeps the words of its first recording: {e:#}");
        }
    }
    /// Uses this copy of a call we have when it came in clearer.
    async fn compare(&self, id: i64, copy: IncomingCall, duration: i64) -> Result<()> {
        let Some(errors) = copy.bit_errors.filter(|_| !copy.audio.is_empty() && !copy.encrypted) else { return Ok(()) };
        let before = self.errors.lock().unwrap_or_else(|e| e.into_inner()).get(&id).copied();
        if before.is_none_or(|b| b - errors < CLEARER_BY) {
            return Ok(());
        }
        let (files, db) = (sm_storage::Store::of(&self.cfg, &self.db), self.db.clone());
        let used = tokio::task::spawn_blocking(move || {
            let _open = sm_server::moving::open_for_calls().context("a backup is being restored; try again in a moment")?;
            store::use_clearer(&db, &files, id, &copy, duration)
        }).await??;
        if used {
            tracing::debug!("Call {id} now has a clearer recording from another recorder: {errors:.1} instead of {:.1} bit errors", before.unwrap_or_default());
            self.remember_errors(id, Some(errors));
            if !self.busy.again(id) {
                self.read_again(id).await;
            }
        }
        Ok(())
    }
    fn remember_errors(&self, id: i64, errors: Option<f64>) {
        let Some(errors) = errors else { return };
        let mut all = self.errors.lock().unwrap_or_else(|e| e.into_inner());
        all.insert(id, errors);
        while all.len() > COMPARED {
            all.pop_first();
        }
    }

    async fn finish_failed(&self, id: i64, mode: Mode, e: &anyhow::Error) -> Result<()> {
        let reason = format!("{e:#}");
        self.save(id, move |tx| Ok(tx.execute("UPDATE calls SET status='failed',fail_reason=?1 WHERE id=?2", rusqlite::params![reason, id]).map(drop)?)).await?;
        // Without words, tones and the emergency button still say something.
        let call = self.db.read_async(move |c| db::call(c, id)).await?;
        if let Some(call) = call.filter(|c| mode == Mode::New && self.is_fresh(c) && (c.emergency || !c.tones.is_empty())) {
            self.alerts.check(self, &call).await;
        }
        Ok(())
    }
    fn is_fresh(&self, call: &Call) -> bool {
        now_ms() - call.started_at < self.cfg.get().ingest.live_max_age_min * 60_000
    }

    async fn take(&self, call: IncomingCall) -> Result<Submitted> {
        let call = store::tidy(call, now_ms())?;
        let cfg = self.cfg.get();
        let (call, duration) = tokio::task::spawn_blocking(move || {
            let duration = call.duration_ms.filter(|d| *d > 0).or_else(|| {
                let pcm = sm_audio::decode(&call.audio, &call.audio_mime).ok()?;
                Some(pcm.samples.len() as i64 * 1000 / i64::from(pcm.rate.max(1)))
            }).unwrap_or(0);
            (call, duration)
        }).await?;
        let _one = self.intake.lock().await;
        let (files, window) = (sm_storage::Store::of(&self.cfg, &self.db), cfg.ingest.dedupe_window_ms);
        let (call, stored) = tokio::task::spawn_blocking({
            let db = self.db.clone();
            move || {
                // Held until the call is stored, so a restore can't copy the database in between.
                let _open = sm_server::moving::open_for_calls().context("a backup is being restored; try again in a moment")?;
                let stored = store::insert(&db, &files, &call, duration, window)?;
                anyhow::Ok((call, stored))
            }
        }).await??;
        let stored = match stored {
            store::Stored::New(c) => c,
            store::Stored::Known(id) => {
                // The recorder did its part either way.
                if let Err(e) = self.compare(id, call, duration).await {
                    tracing::warn!("Couldn't use the clearer copy of call {id}: {e:#}");
                }
                return Ok(Submitted::Duplicate);
            }
        };
        let id = stored.id;
        self.remember_errors(id, call.bit_errors);
        self.bus.send(Event::CallAdded(stored));
        self.start(id, Mode::New);
        Ok(Submitted::Stored(id))
    }

    /// Changes a call and tells everyone. None when it was deleted meanwhile.
    async fn save(&self, id: i64, f: impl FnOnce(&rusqlite::Transaction) -> Result<()> + Send + 'static) -> Result<Option<Call>> {
        let call = self.db.write_async(move |tx| {
            f(tx)?;
            db::call(tx, id)
        }).await?;
        if let Some(c) = &call {
            self.bus.send(Event::CallUpdated(Box::new(c.clone())));
        }
        Ok(call)
    }
    async fn set_status(&self, id: i64, status: CallStatus) -> Result<Option<Call>> {
        self.save(id, move |tx| Ok(tx.execute("UPDATE calls SET status=?1,fail_reason=NULL WHERE id=?2", rusqlite::params![status.as_str(), id]).map(drop)?)).await
    }

    async fn process<'a>(&'a self, id: i64, mode: Mode, place: &Ticket, slot: &mut Slot<'a>) -> Result<()> {
        let keep_text = matches!(mode, Mode::Redo { keep_text: true });
        let (tg, text) = loop {
            let Some((call, tg, audio)) = self.db.read_async(move |c| store::for_work(c, id)).await? else { return Ok(()) };
            if keep_text {
                break (tg, call.transcript);
            }
            let heard = self.listen(&call, &tg, audio, slot).await?;
            // A clearer copy that came meanwhile is listened to instead, before anything is made of the words.
            if self.busy.take_again(id) {
                continue;
            }
            let Some(text) = heard else { return self.set_status(id, CallStatus::Skipped).await.map(drop) };
            break (tg, text);
        };
        let Some(call) = self.set_status(id, CallStatus::Analyzing).await? else { return Ok(()) };
        if text.is_empty() && call.tones.is_empty() && !call.emergency {
            self.set_status(id, CallStatus::Done).await?;
            return Ok(());
        }
        let mut ex = self.ai.extract(&self.question(&call, &tg).await?).await;
        let placement = self.places(&call, &tg, &mut ex).await;
        let min = self.cfg.get().geo.min_confidence;
        let keywords = self.alerts.keywords_in(&call.transcript);
        let stored = ex.clone();
        let Some(call) = self.save(id, move |tx| store::understanding(tx, id, &stored, placement.as_ref(), min, &keywords)).await? else { return Ok(()) };

        // The board needs calls in the order they were made, whichever was read first.
        let fresh = self.is_fresh(&call);
        if fresh && tg.cad && self.cfg.get().cad.enabled && (mode == Mode::New || call.incident_id.is_none()) {
            place.wait(ORDER_WAIT).await;
            if let Err(e) = self.cad.handle(&call, &ex).await {
                tracing::error!("The board couldn't take call {id}: {e:#}");
            }
        }
        place.leave();
        let Some(call) = self.set_status(id, CallStatus::Done).await? else { return Ok(()) };
        if fresh && mode == Mode::New {
            self.alerts.check(self, &call).await;
            self.discord.call(&call);
        }
        // Moving files to another place can take a while; the next call doesn't wait for that.
        let files = sm_storage::Store::of(&self.cfg, &self.db);
        tokio::spawn(async move {
            if let Err(e) = files.compress_call(id).await {
                tracing::debug!("Call {id} keeps its recording for now: {e:#}");
            }
        });
        Ok(())
    }

    /// Where the call is, and each of the others read out in it.
    async fn places(&self, call: &Call, tg: &Talkgroup, ex: &mut Extraction) -> Option<Placement> {
        if !tg.map {
            return None;
        }
        let placement = self.locate(call, tg, ex).await;
        for part in &mut ex.others {
            part.placement = self.locate(call, tg, part).await;
        }
        placement
    }

    /// Calls that came in while the AI was paused or down are read again, oldest first, once it answers.
    pub async fn catch_up(&self) -> Result<()> {
        if !self.ai.is_ready() {
            return Ok(());
        }
        let now = now_ms();
        let missed = self.db.read_async(move |c| store::missed(c, now - CATCH_UP_MS)).await?;
        let (all, mut done, mut told) = (missed.len(), 0, false);
        // Several are read side by side, but they come out, and reach the board, in the order they were made.
        let ids: Vec<i64> = missed.iter().map(|(id, _)| *id).collect();
        let mut read = stream::iter(ids).map(|id| { let me = self.clone(); async move { caught(me.read_late(id)).await } }).buffered(self.ai.late_at_once()).boxed();
        for (n, (id, at)) in missed.into_iter().enumerate() {
            // The board's clock stands still at this call, or what is opened now would close before the next is read.
            self.behind.store(if now_ms() - at < BOARD_CATCH_UP_MS { at } else { 0 }, Ordering::Relaxed);
            let Some(late) = read.next().await else { break };
            let kept = match late {
                Ok(Late::Read(r)) => self.keep_late(*r).await.map(|()| true),
                Ok(Late::Gone) => Ok(true),
                Ok(Late::NotNow) => Ok(false),
                Err(e) => Err(e),
            };
            match kept {
                Ok(true) => done += 1,
                // It went away again; the rest waits.
                Ok(false) => break,
                Err(e) => {
                    tracing::warn!("Call {id} keeps the rules' reading: {e:#}");
                    if let Err(e) = self.save(id, move |tx| store::not_missed(tx, id)).await {
                        tracing::error!("Couldn't record that: {e:#}");
                        break;
                    }
                }
            }
            if done == 1 {
                tracing::info!("The AI is back and reads {all} calls it missed");
            }
            self.bus.progress("catchup", format!("The AI reads calls it missed: {} of {all}", n + 1), Some((n + 1) as f32 / all as f32));
            told = true;
        }
        self.behind.store(0, Ordering::Relaxed);
        if told {
            self.bus.finished("catchup", format!("The AI read {done} calls it missed"), None);
        }
        Ok(())
    }
    /// What time it is for the board: that of the calls it hears about.
    pub fn board_time(&self) -> i64 {
        match self.behind.load(Ordering::Relaxed) { 0 => now_ms(), at => at.min(now_ms()) }
    }

    async fn read_late(&self, id: i64) -> Result<Late> {
        let Some((call, tg, _)) = self.db.read_async(move |c| store::for_work(c, id)).await? else { return Ok(Late::Gone) };
        let question = self.question(&call, &tg).await?;
        let Ok(mut ex) = tokio::time::timeout(LATE_WAIT, self.ai.extract_late(&question)).await else { return Ok(Late::NotNow) };
        if ex.missed {
            return Ok(Late::NotNow);
        }
        let placement = self.places(&call, &tg, &mut ex).await;
        Ok(Late::Read(Box::new((call, tg, ex, placement))))
    }
    /// Nobody is alerted: it isn't news any more.
    async fn keep_late(&self, (call, tg, ex, placement): (Call, Talkgroup, Extraction, Option<Placement>)) -> Result<()> {
        let id = call.id;
        let (min, keywords, text, stored) = (self.cfg.get().geo.min_confidence, self.alerts.keywords_in(&call.transcript), call.transcript.clone(), ex.clone());
        let (ours, call) = self.db.write_async(move |tx| {
            let ours = store::is_as_read(tx, id, &text)?;
            if ours { store::understanding(tx, id, &stored, placement.as_ref(), min, &keywords)? } else { store::not_missed(tx, id)? }
            Ok((ours, db::call(tx, id)?))
        }).await?;
        let Some(mut call) = call else { return Ok(()) };
        if ours && tg.cad && self.cfg.get().cad.enabled && call.incident_id.is_none() && now_ms() - call.started_at < BOARD_CATCH_UP_MS {
            match self.cad.handle_late(&call, &ex).await {
                Ok(on) => call.incident_id = on,
                Err(e) => tracing::error!("The board couldn't take call {id}: {e:#}"),
            }
        }
        self.bus.send(Event::CallUpdated(Box::new(call)));
        Ok(())
    }

    /// Tones and words. None when this call isn't to be transcribed.
    async fn listen<'a>(&'a self, call: &Call, tg: &Talkgroup, audio: store::Audio, slot: &mut Slot<'a>) -> Result<Option<String>> {
        let id = call.id;
        if call.encrypted || !tg.transcribe {
            return Ok(None);
        }
        let Some(path) = audio.path else { return Ok(audio.upstream) };
        let cfg = self.cfg.get();
        let data = sm_storage::Store::of(&self.cfg, &self.db).read(&path, &audio.place).await.with_context(|| format!("can't read {path}"))?;
        let sources = call.sources.clone();
        let tones_cfg = cfg.tones.clone();
        let heard = tokio::task::spawn_blocking(move || {
            let pcm = sm_audio::decode(&data, &audio.mime)?;
            let tones = if tones_cfg.enabled { sm_audio::detect_tones(&pcm, &tones_cfg) } else { vec![] };
            let spans = sm_audio::align_sources(&pcm, &sources);
            let signal = sm_audio::has_signal(&pcm);
            anyhow::Ok((pcm, tones, spans, signal))
        }).await?.context("the audio can't be read")?;
        let (pcm, tones, spans, signal) = heard;
        let duration = (pcm.samples.len() as i64 * 1000) / i64::from(pcm.rate.max(1));
        let tones = serde_json::to_string(&tones)?;
        self.save(id, move |tx| Ok(tx.execute("UPDATE calls SET duration_ms=?1,tones=?2,status='transcribing' WHERE id=?3", rusqlite::params![duration, tones, id]).map(drop)?)).await?;
        if duration < cfg.ingest.min_duration_ms {
            return Ok(None);
        }
        if matches!(cfg.speech.provider.as_str(), "off" | "upstream") {
            return Ok(Some(audio.upstream.unwrap_or_default()));
        }
        if !signal {
            return Ok(Some(String::new()));
        }
        let fire_dispatch = tg.role == sm_core::TalkgroupRole::Dispatch && matches!(tg.service, sm_core::Service::Fire | sm_core::Service::Ems);
        let hint = SpeechHint {
            vocabulary: self.vocabulary(call, tg), speakers: self.speakers(call, tg), three_digit_units: self.three_digit_units(call.system_id), spans,
            fire_dispatch, channels: if fire_dispatch { self.channels_told(call) } else { vec![] },
        };
        let t = match (self.transcribe(&pcm, &hint, slot).await, audio.upstream) {
            (Ok(t), _) => t,
            // The recorder's own words are better than none.
            (Err(e), Some(theirs)) if !theirs.trim().is_empty() => {
                tracing::warn!("Using the recorder's transcript for call {id}: {e:#}");
                return Ok(Some(theirs));
            }
            (Err(e), _) => return Err(e),
        };
        let text = t.text.clone();
        self.save(id, move |tx| store::transcript(tx, id, &t)).await?;
        Ok(Some(text))
    }

    fn channels_told(&self, call: &Call) -> Vec<String> {
        self.db.read(|c| sm_cad::channels_told(c, call.system_id, call.tgid)).unwrap_or_else(|e| {
            tracing::warn!("Can't look up the channels units are sent to: {e:#}");
            vec![]
        })
    }

    /// Whether nearly every unit heard on this system has a three-digit number.
    fn three_digit_units(&self, system: i64) -> bool {
        let share = self.db.read(|c| {
            Ok(c.query_row("SELECT COUNT(*), COALESCE(SUM(name GLOB '* [0-9][0-9][0-9]*'),0) FROM units WHERE system_id=?1 AND service IN ('fire','ems') AND name GLOB '*[0-9]*'", [system], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })?)
        });
        share.is_ok_and(|(all, three)| all >= 10 && three * 10 >= all * 8)
    }

    /// Crews the radio list names. A dispatcher reads out other units, so on dispatch channels only when crews alone are talking.
    /// Names learned by listening are left out: radios change hands, and the engine would go on hearing the old name.
    fn speakers(&self, call: &Call, tg: &Talkgroup) -> Vec<String> {
        let cfg = self.cfg.get();
        let is_crew = |s: &sm_core::CallSource| s.alias.as_deref().is_some_and(|a| sm_cad::unit_of_alias(a, &cfg.cad.agency_prefixes).is_some());
        if tg.role == sm_core::TalkgroupRole::Dispatch && !call.sources.iter().all(is_crew) {
            return vec![];
        }
        let mut out: Vec<String> = vec![];
        for name in call.sources.iter().filter_map(|s| sm_cad::unit_of_alias(s.alias.as_deref()?, &cfg.cad.agency_prefixes)) {
            if !out.contains(&name) {
                out.push(name);
            }
        }
        out
    }

    fn vocabulary(&self, call: &Call, tg: &Talkgroup) -> Vec<String> {
        let cfg = self.cfg.get();
        if !cfg.speech.use_vocabulary {
            return vec![];
        }
        let near = call.sources.iter().find_map(|s| Some((s.lat?, s.lon?)));
        let spoken = call.sources.iter().filter_map(|s| s.alias.clone());
        let mut all: Vec<String> = cfg.speech.extra_vocabulary.iter().cloned().chain(spoken).chain(self.geo.vocabulary(near, &tg.area, VOCABULARY)).collect();
        let mut seen = std::collections::HashSet::new();
        all.retain(|w| seen.insert(w.to_lowercase()));
        all
    }

    /// An engine that is starting, restarting or out of reach gets several chances.
    async fn transcribe<'a>(&'a self, pcm: &Pcm, hint: &SpeechHint, slot: &mut Slot<'a>) -> Result<Transcript> {
        let mut waits = SPEECH_RETRY_S.iter();
        loop {
            match self.speech.transcribe(pcm, hint).await {
                Ok(t) => return Ok(t),
                Err(e) => match waits.next() {
                    Some(s) => {
                        tracing::warn!("Transcription failed, trying again in {s} s: {e:#}");
                        // Calls that need no speech engine go on meanwhile.
                        let parked = self.parked.try_acquire().ok();
                        if parked.is_some() {
                            *slot = None;
                        }
                        tokio::time::sleep(Duration::from_secs(*s)).await;
                        if slot.is_none() {
                            *slot = Some(self.slots.acquire().await?);
                        }
                    }
                    None => return Err(e.context("transcription failed")),
                },
            }
        }
    }

    async fn question(&self, call: &Call, tg: &Talkgroup) -> Result<sm_ai::ExtractRequest> {
        let open = self.db.read_async({
            let (since, sys, tgid) = (now_ms() - 3 * 3_600_000, call.system_id, call.tgid);
            move |c| store::open_incidents(c, sys, tgid, since)
        }).await?;
        Ok(sm_ai::ExtractRequest {
            transcript: call.transcript.clone(), tg_label: call.tg_label.clone(), tg_name: call.tg_name.clone(), service: tg.service, role: tg.role, area: tg.area.clone(),
            radio_aliases: call.sources.iter().filter_map(|s| s.alias.clone()).collect(), tones: !call.tones.is_empty(),
            local_time: crate::clock::local(&self.cfg.get().site.timezone, call.started_at, "%a %H:%M"), open_incidents: open,
        })
    }

    /// The best answer among the places mentioned.
    async fn locate(&self, call: &Call, tg: &Talkgroup, ex: &Extraction) -> Option<Placement> {
        let (near, beat) = (self.nearby(call).await, self.beat(call, ex).await);
        let heard = sm_core::clarity(&call.segments);
        let mut best: Option<Placement> = None;
        let codes = boxes::codes(&call.transcript, crate::clock::minute(&self.cfg.get().site.timezone, call.started_at));
        for mention in ex.locations.iter().take(4) {
            let boxed = match boxes::code_for(&codes, &call.transcript, &mention.text) { Some(code) => self.boxed(call, code).await, None => vec![] };
            let q = GeoQuery { mention: mention.clone(), transcript: call.transcript.clone(), area: tg.area.clone(), service: tg.service, heard, near: near.clone(), beat: beat.clone(), boxed };
            match self.geo.resolve(&q).await {
                Ok(Some(p)) if best.as_ref().is_none_or(|b| p.confidence > b.confidence) => best = Some(p),
                Ok(_) => {}
                Err(e) => tracing::warn!("Couldn't place \"{}\": {e:#}", mention.text),
            }
        }
        best
    }

    /// Where the units on this call were sent before.
    async fn beat(&self, call: &Call, ex: &Extraction) -> Vec<(f64, f64)> {
        let (sys, at) = (call.system_id, call.started_at);
        let units: Vec<String> = ex.units.iter().map(|u| u.name.clone()).collect();
        self.db.read_async(move |c| store::earlier_scenes(c, sys, &units, at)).await.unwrap_or_else(|e| {
            tracing::warn!("Couldn't look up where these units go: {e:#}");
            vec![]
        })
    }

    /// Where earlier calls with the same box area were.
    async fn boxed(&self, call: &Call, code: &boxes::Code) -> Vec<(f64, f64)> {
        let (sys, at, code, zone) = (call.system_id, call.started_at, code.clone(), self.cfg.get().site.timezone.clone());
        self.db.read_async(move |c| store::boxed_scenes(c, sys, &code, at, |ms| crate::clock::minute(&zone, ms))).await.unwrap_or_else(|e| {
            tracing::warn!("Couldn't look up earlier calls in this box area: {e:#}");
            vec![]
        })
    }

    /// Points that make one of two equal streets likelier: radios with GPS, then what this channel is already working on.
    async fn nearby(&self, call: &Call) -> Vec<(f64, f64, f64)> {
        let mut near: Vec<(f64, f64, f64)> = call.sources.iter().filter_map(|s| Some((s.lat?, s.lon?, 0.9))).collect();
        let (sys, tg, since) = (call.system_id, call.tgid, now_ms() - 3_600_000);
        match self.db.read_async(move |c| store::working_points(c, sys, tg, since)).await {
            Ok(points) => near.extend(points),
            Err(e) => tracing::warn!("Couldn't look up nearby incidents: {e:#}"),
        }
        near
    }
}

/// Lets the bot reach recordings wherever they're kept.
#[async_trait::async_trait]
impl sm_discord::Host for Pipeline {
    async fn fix(&self, fix: Fix) -> Result<Fixed> {
        Hub::fix(self, fix).await
    }
    fn clip(&self, calls: &[i64]) -> Option<String> {
        self.clips.link(&self.cfg.get().web.public_url, calls)
    }
    fn rules_changed(&self) {
        Hub::rules_changed(self);
    }
    async fn audio(&self, call: i64) -> Option<(String, bytes::Bytes)> {
        let (path, place): (String, String) = self.db.read_async(move |c| Ok(c.query_row("SELECT audio_path,audio_place FROM calls WHERE id=?1 AND audio_path IS NOT NULL", [call], |r| Ok((r.get(0)?, r.get(1)?)))?)).await.ok()?;
        match sm_storage::Store::of(&self.cfg, &self.db).read(&path, &place).await {
            Ok(data) => Some((path, data)),
            Err(e) => { tracing::warn!("The audio of call {call} can't be read for Discord: {e:#}"); None }
        }
    }
}

#[async_trait]
impl Hub for Pipeline {
    async fn submit(&self, call: IncomingCall) -> Result<Submitted> {
        // A recorder that hangs up halfway must not leave a stored call that nobody works on.
        let me = self.clone();
        tokio::spawn(async move { me.take(call).await }).await?
    }

    async fn fix(&self, fix: Fix) -> Result<Fixed> {
        let id = fix.call;
        let done = if self.cfg.get().speech.training.enabled { sm_storage::Store::of(&self.cfg, &self.db).learn(&fix).await? } else { Fixed::Saved };
        if !fix.sure {
            return Ok(done);
        }
        let changed = self.db.write_async(move |tx| Ok(tx.execute("UPDATE calls SET transcript=?1,segments='[]',speech_engine='manual' WHERE id=?2 AND transcript<>?1", rusqlite::params![fix.text, id])?)).await?;
        if changed > 0 {
            Hub::redo(self, id, true).await?;
        }
        Ok(done)
    }
    async fn redo(&self, id: i64, keep_transcript: bool) -> Result<()> {
        self.set_status(id, CallStatus::Received).await?.context("that call doesn't exist any more")?;
        self.start(id, Mode::Redo { keep_text: keep_transcript });
        Ok(())
    }

    fn queue(&self) -> QueueStats {
        let r = self.db.read(|c| Ok(c.query_row("SELECT COUNT(*),MIN(received_at) FROM calls WHERE status IN ('received','transcribing','analyzing')", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)))?));
        let (n, oldest) = r.unwrap_or_default();
        QueueStats { waiting: n as usize, oldest_s: oldest.map_or(0, |o| (now_ms() - o) / 1000) }
    }
    fn source_states(&self) -> Vec<SourceView> {
        self.sources.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect()
    }
    async fn test_channel(&self, channel: &NotifyChannel) -> Result<String> {
        crate::notify::send(channel, &crate::notify::Message { title: "Scanner Map test".into(), body: "Alerts will look like this.".into(), ..Default::default() }).await?;
        Ok("Sent. Check that it arrived.".into())
    }
    async fn test_discord(&self, discord: &sm_core::config::Discord) -> Result<String> {
        self.discord.test(discord).await
    }
    async fn discord_info(&self) -> Result<serde_json::Value> {
        self.discord.info().await
    }
    fn discord_problems(&self) -> Vec<String> {
        self.discord.problems()
    }
    fn discord_waiting(&self) -> Option<usize> {
        self.discord.waiting()
    }
    async fn discord_plan(&self) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(self.discord.plan().await?)?)
    }
    async fn organize_discord(&self, ids: Vec<String>) -> Result<usize> {
        let r = self.discord.organize(&ids, |n, of| self.bus.progress("discord", format!("Organizing channels: {n} of {of}"), Some(n as f32 / of.max(1) as f32))).await;
        self.bus.finished("discord", r.as_ref().map_or_else(|_| "Organizing stopped".into(), |n| format!("{n} channels organized")), r.as_ref().err().map(|e| format!("{e:#}")));
        r
    }
    fn group_discord_by(&self, by: &str) -> Result<()> {
        self.discord.group_by(by)
    }
    async fn remove_old_channels(&self, ids: Vec<String>) -> Result<usize> {
        let r = self.discord.remove_old(&ids, |n, of| self.bus.progress("discord", format!("Deleting old channels: {n} of {of}"), Some(n as f32 / of.max(1) as f32))).await;
        self.bus.finished("discord", r.as_ref().map_or_else(|_| "Deleting stopped".into(), |n| format!("{n} old channels deleted")), r.as_ref().err().map(|e| format!("{e:#}")));
        r
    }
    async fn discord_channels(&self) -> Result<serde_json::Value> {
        Ok(serde_json::to_value(self.discord.channels_overview().await?)?)
    }
    async fn delete_discord_channels(&self, ids: Vec<String>) -> Result<(usize, usize)> {
        let r = self.discord.delete_channels(&ids, |n, of| self.bus.progress("discord", format!("Deleting channels: {n} of {of}"), Some(n as f32 / of.max(1) as f32))).await;
        let said = |(n, stayed): &(usize, usize)| if *stayed > 0 { format!("{n} channels deleted; Discord kept {stayed}") } else { format!("{n} channels deleted") };
        self.bus.finished("discord", r.as_ref().map_or_else(|_| "Deleting stopped".into(), said), r.as_ref().err().map(|e| format!("{e:#}")));
        r
    }
    async fn import_v2(&self, folder: &std::path::Path) -> Result<String> {
        let (cfg, db, folder) = (self.cfg.clone(), self.db.clone(), folder.to_path_buf());
        let bus = self.bus.clone();
        let r = tokio::task::spawn_blocking(move || crate::v2::import(&cfg, &db, &folder, &|done, what| bus.progress("import", what, Some(done)))).await?;
        self.bus.finished("import", r.as_ref().map_or_else(|_| "The import stopped".into(), Clone::clone), r.as_ref().err().map(|e| format!("{e:#}")));
        let said = r?;
        self.rules_changed();
        self.bus.send(Event::DataChanged);
        Ok(said)
    }
    fn rules_changed(&self) {
        if let Err(e) = self.alerts.reload(&self.db) {
            tracing::error!("Couldn't read the alert rules: {e:#}");
        }
    }
}

/// A mistake in the program costs one call, which then counts as failed instead of being worked on forever.
async fn caught<T>(work: impl Future<Output = Result<T>>) -> Result<T> {
    std::panic::AssertUnwindSafe(work).catch_unwind().await.unwrap_or_else(|why| {
        let why = why.downcast_ref::<String>().map(String::as_str).or_else(|| why.downcast_ref::<&str>().copied()).unwrap_or("no reason given");
        anyhow::bail!("Scanner Map stumbled over this call, please report it: {why}")
    })
}

// ---------------------------------------------------------------- busy

/// Calls being worked on: by how many, and whether their recording was replaced since it was last read.
#[derive(Default)]
struct Busy(Mutex<std::collections::HashMap<i64, (u32, bool)>>);
impl Busy {
    fn all(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<i64, (u32, bool)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn begin(&self, id: i64) {
        self.all().entry(id).or_default().0 += 1;
    }
    /// Whether the call has to be read once more.
    fn end(&self, id: i64) -> bool {
        let mut all = self.all();
        let Some(w) = all.get_mut(&id) else { return false };
        w.0 = w.0.saturating_sub(1);
        if w.0 > 0 {
            return false;
        }
        all.remove(&id).is_some_and(|w| w.1)
    }
    /// The recording was replaced. False when nobody works on the call.
    fn again(&self, id: i64) -> bool {
        self.all().get_mut(&id).map(|w| w.1 = true).is_some()
    }
    fn take_again(&self, id: i64) -> bool {
        self.all().get_mut(&id).is_some_and(|w| std::mem::take(&mut w.1))
    }
}

// ---------------------------------------------------------------- order

/// Calls stand in line in the order they came; whoever is done with the board, or gone, no longer holds the others up.
#[derive(Clone, Default)]
struct Line(Arc<(Mutex<Queue>, Notify)>);
/// The next number to hand out, and those still in line.
type Queue = (u64, std::collections::BTreeSet<u64>);
struct Ticket {
    n: u64,
    line: Line,
}
impl Line {
    fn join(&self) -> Ticket {
        let mut l = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        l.0 += 1;
        let n = l.0;
        l.1.insert(n);
        Ticket { n, line: self.clone() }
    }
}
impl Ticket {
    async fn wait(&self, max: Duration) {
        let until = tokio::time::Instant::now() + max;
        loop {
            let changed = self.line.0.1.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.line.0.0.lock().unwrap_or_else(|e| e.into_inner()).1.first().is_none_or(|f| *f >= self.n) {
                return;
            }
            if tokio::time::timeout_at(until, changed).await.is_err() {
                return;
            }
        }
    }
    fn leave(&self) {
        self.line.0.0.lock().unwrap_or_else(|e| e.into_inner()).1.remove(&self.n);
        self.line.0.1.notify_waiters();
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        self.leave();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_recording_is_read_once_more_and_no_oftener() {
        let busy = Busy::default();
        assert!(!busy.again(1), "nobody works on it");
        busy.begin(1);
        assert!(busy.again(1) && busy.take_again(1) && !busy.take_again(1));
        assert!(!busy.end(1), "it was read again already");
        busy.begin(1);
        busy.begin(1);
        assert!(busy.again(1) && !busy.end(1) && busy.end(1), "the last one out takes care of it");
        assert!(busy.all().is_empty());
    }

    #[tokio::test]
    async fn a_mistake_in_the_program_fails_one_call_and_nothing_hangs() {
        assert!(caught(async { Ok(()) }).await.is_ok());
        assert_eq!(caught::<()>(async { anyhow::bail!("no words") }).await.unwrap_err().to_string(), "no words");
        let words: Vec<u8> = vec![];
        let why = caught(async { if words[4] == 0 { Ok(()) } else { anyhow::bail!("never") } }).await.unwrap_err().to_string();
        assert!(why.starts_with("Scanner Map stumbled over this call") && why.contains("index is 4"), "{why}");
    }

    #[tokio::test]
    async fn the_line_keeps_order_but_never_hangs() {
        let line = Line::default();
        let (a, b, c) = (line.join(), line.join(), line.join());
        a.wait(Duration::from_secs(5)).await;
        let start = std::time::Instant::now();
        b.wait(Duration::from_millis(50)).await;
        assert!(start.elapsed() >= Duration::from_millis(45), "b waits for a, but not forever");
        drop(b);
        let order = Arc::new(Mutex::new(vec![]));
        let (o, done) = (order.clone(), tokio::spawn(async move { c.wait(Duration::from_secs(5)).await; "c" }));
        o.lock().unwrap().push("a");
        a.leave();
        let last = done.await.unwrap();
        o.lock().unwrap().push(last);
        assert_eq!(*order.lock().unwrap(), ["a", "c"]);
    }
}
