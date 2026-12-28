//! Speech to text: the engine Scanner Map runs itself, or a service elsewhere,
//! then a filter for things nobody said and the person's own corrections.

mod addresses;
mod clean;
mod corrections;
mod pool;
mod remote;
mod turns;

pub use clean::clean;
pub use pool::Share;

use anyhow::{Context, Result, bail};
use remote::{Api, Failure, Heard};
use sm_audio::{Pcm, Span};
use sm_core::{ConfigStore, Transcript, config};
use sm_engine::{EngineKind, MOST_COPIES, Manager};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Whisper reads at most about 224 tokens of hint; names take a token per three letters or so.
const MAX_HINT_CHARS: usize = 580;
/// Compared on recorded dispatches: ten of eleven came out better, "Chess Payne" as "Chest pain". On working
/// channels it made as much worse as better, so it's only for dispatch.
/// With the channels units are really sent to, those are read right far more often: in 172 of 190 recordings instead of 38,
/// and rarer channels came out no worse.
fn fire_wording(channels: &[String]) -> String {
    let first = channels.first().map_or("Tac 2", String::as_str);
    let second = channels.get(1).map_or_else(String::new, |c| format!(", proceed on {c}"));
    format!("Chest pain, ALS1. Paramedic Engine 12, Ambulance 12, Bravo, respond on {first}, Box Area 12. Trouble breathing, ALS1{second}. Injured person from a fall, BLS routine")
}

/// This many calls waiting means the transcriber isn't keeping up.
const BEHIND: usize = 3;
const LEAST_WAIT_S: u32 = 1;
const MOST_WAIT_S: u32 = 600;

/// Counts while it lives, also when the call is given up on halfway.
struct Counted<'a>(&'a AtomicUsize);
impl<'a> Counted<'a> {
    fn new(n: &'a AtomicUsize) -> Self {
        n.fetch_add(1, Ordering::Relaxed);
        Self(n)
    }
}
impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpeechHint {
    /// Street, place and unit names likely to be heard, most likely first.
    pub vocabulary: Vec<String>,
    /// Units whose radios are talking, as they are said: "Ambulance 742".
    pub speakers: Vec<String>,
    /// A fire or ambulance dispatch channel, which has wording of its own.
    pub fire_dispatch: bool,
    /// Channels it sends units to, as they are said: "8 Alpha 1".
    pub channels: Vec<String>,
    /// Units here are numbered with three digits, so "Engine 7, 30" is one of them.
    pub three_digit_units: bool,
    /// Who talks when, from `sm_audio::align_sources`.
    pub spans: Vec<Span>,
}

type Gate = (usize, Arc<Semaphore>);

#[derive(Clone)]
pub struct Speech {
    cfg: ConfigStore,
    engines: Manager,
    http: reqwest::Client,
    /// How many at once, and the gate for that number.
    gate: Arc<Mutex<Gate>>,
    /// The same for those only there for busy times.
    spare_gate: Arc<Mutex<Gate>>,
    /// Calls waiting for their turn.
    waiting: Arc<AtomicUsize>,
    /// The settings it failed with and why, until a call works again.
    failed: Arc<Mutex<Option<(config::Speech, String)>>>,
    pool: pool::Pool,
}

/// Who can take a call.
enum Worker {
    /// As the settings say.
    Main,
    /// Another engine beside the first on this computer.
    Copy(usize),
    /// The second is true for one that only helps when calls have to wait.
    Helper(Box<config::Speech>, bool),
}
impl Worker {
    fn is_spare(&self) -> bool {
        matches!(self, Self::Helper(_, true))
    }
}
/// The gate for `want` at once, and whether that changed.
fn resized(gate: &Mutex<Gate>, want: usize) -> (Arc<Semaphore>, bool) {
    let mut gate = gate.lock().unwrap_or_else(PoisonError::into_inner);
    let is_new = gate.0 != want;
    if is_new {
        *gate = (want, Arc::new(Semaphore::new(want)));
    }
    (gate.1.clone(), is_new)
}
fn workers(cfg: &config::Speech) -> (Vec<Worker>, Vec<String>) {
    let copies = if cfg.provider == "managed" { (cfg.copies as usize).clamp(1, MOST_COPIES) } else { 1 };
    let main = if cfg.provider == "managed" { "This computer" } else { "The main one" };
    let mut all = vec![(Worker::Main, main.to_string())];
    all.extend((1..copies).map(|n| (Worker::Copy(n), format!("This computer, number {}", n + 1))));
    for h in cfg.helpers.iter().filter(|h| h.enabled && !h.url.trim().is_empty()) {
        let mut name = if h.name.trim().is_empty() { reqwest::Url::parse(&h.url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "Helper".into()) } else { h.name.trim().to_string() };
        while all.iter().any(|(_, n)| *n == name) {
            name.push_str(" (2)");
        }
        all.push((Worker::Helper(Box::new(cfg.by(h)), h.when == "behind"), name));
    }
    all.into_iter().unzip()
}

impl Speech {
    pub fn new(cfg: ConfigStore, engines: Manager) -> Self {
        let http = reqwest::Client::builder().user_agent("scanner-map").connect_timeout(Duration::from_secs(10)).build().unwrap_or_default();
        Self { cfg, engines, http, gate: Arc::new(Mutex::new((0, Arc::new(Semaphore::new(1))))), spare_gate: Arc::new(Mutex::new((0, Arc::new(Semaphore::new(1))))), waiting: Arc::default(), failed: Arc::default(), pool: pool::Pool::default() }
    }

    /// Everyone who writes calls down, and how they are doing.
    pub fn shares(&self) -> Vec<Share> {
        self.pool.shares(&workers(&self.cfg.get().speech).1)
    }

    /// Why the latest call couldn't be written down. None once one works, or after a change of settings.
    pub fn trouble(&self) -> Option<String> {
        let failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        failed.as_ref().filter(|(with, _)| *with == self.cfg.get().speech).map(|(_, why)| why.clone())
    }
    /// Forgets the latest failure, as when its computer is back.
    pub fn fresh_start(&self) {
        *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// What was said. Empty text for a call without speech, and when transcription is
    /// off or left to the recorder (the caller has the recorder's own text).
    pub async fn transcribe(&self, pcm: &Pcm, hint: &SpeechHint) -> Result<Transcript> {
        let with = self.cfg.get().speech.clone();
        let result = self.write_down(pcm, hint).await;
        *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = result.as_ref().err().map(|e| (with, format!("{e:#}")));
        result
    }

    async fn write_down(&self, pcm: &Pcm, hint: &SpeechHint) -> Result<Transcript> {
        let cfg = self.cfg.get();
        let cfg = &cfg.speech;
        if matches!(cfg.provider.as_str(), "off" | "upstream") || !sm_audio::has_signal(pcm) {
            return Ok(Transcript { engine: cfg.provider.clone(), ..Transcript::default() });
        }
        let prompt = if cfg.use_vocabulary { prompt(&if hint.fire_dispatch { fire_wording(&hint.channels) } else { String::new() }, &cfg.extra_vocabulary, &hint.vocabulary) } else { String::new() };
        let naming = cfg.use_vocabulary.then(|| naming(&hint.speakers)).flatten();
        let (_turn, is_late) = self.turn(cfg).await?;
        let started = Instant::now();
        let done = |heard: &Heard, engine: String, prompt: &str| {
            let mut t = finish(heard, engine, cfg, prompt, pcm.duration_ms(), &hint.spans, started.elapsed().as_millis() as i64);
            if hint.three_digit_units {
                t.text = clean::join_units(&t.text);
                t.segments.iter_mut().for_each(|s| s.text = clean::join_units(&s.text));
            }
            t
        };
        if let Some(naming) = naming {
            let (heard, engine) = self.hear(cfg, pcm, &naming, false, is_late).await?;
            let named = done(&heard, engine, &naming);
            if !is_cut_short(&named.text, pcm.duration_ms()) {
                return Ok(named);
            }
            let plain = self.hear_plainly(cfg, pcm, hint, &prompt, is_late, &done).await?;
            return Ok(if words(&plain.text) * 2 > words(&named.text) * 3 { plain } else { named });
        }
        if !hint.fire_dispatch {
            return self.hear_plainly(cfg, pcm, hint, &prompt, is_late, &done).await;
        }
        let (heard, engine) = self.hear(cfg, pcm, &prompt, false, is_late).await?;
        let hinted = done(&heard, engine, &prompt);
        if prompt.is_empty() || !clean::copies_the_hint(&hinted.text) {
            return Ok(hinted);
        }
        // Weak audio with street names in front comes out as more street names. Without them it says what was heard, or nothing.
        let (heard, engine) = self.hear(cfg, pcm, "", false, is_late).await?;
        Ok(done(&heard, engine, ""))
    }

    /// Everyday talk is heard without street names in front: with them, "David, see you" came out as "David Hwy, Georgia Ave".
    /// Only a call that names a place is heard again with them, and they may touch up what was heard, not replace it.
    /// Of 62 recordings with a made-up highway in the text, none kept it.
    async fn hear_plainly(&self, cfg: &config::Speech, pcm: &Pcm, hint: &SpeechHint, prompt: &str, is_late: bool, done: &(impl Fn(&Heard, String, &str) -> Transcript + Sync)) -> Result<Transcript> {
        let own = if cfg.use_vocabulary { self::prompt("", &cfg.extra_vocabulary, &[]) } else { String::new() };
        let (heard, engine) = self.hear(cfg, pcm, &own, false, is_late).await?;
        let plain = done(&heard, engine, &own);
        // The second hearing gets a few more street names right. With calls piling up, all of them being on time matters more.
        let is_behind = self.waiting.load(Ordering::Relaxed) >= BEHIND;
        if is_behind || hint.vocabulary.is_empty() || prompt == own || !clean::names_a_place(&plain.text) {
            return Ok(plain);
        }
        let (heard, engine) = self.hear(cfg, pcm, prompt, false, is_late).await?;
        let hinted = done(&heard, engine, prompt);
        Ok(if clean::only_touched_up(&plain.text, &hinted.text) { hinted } else { plain })
    }

    /// Tries `cfg` as given, saved or not. One line for the setup page.
    pub async fn test(&self, cfg: &config::Speech) -> Result<String> {
        match cfg.provider.as_str() {
            "off" => return Ok("Transcription is off. Calls are kept without text.".into()),
            "upstream" => return Ok("Scanner Map uses the text your recorder sends with each call.".into()),
            _ => {}
        }
        let (_, engine) = self.hear(cfg, &hum(), "", true, false).await?;
        // The first answer includes loading and the graphics driver's one-time preparation; the second is what a call takes.
        let started = Instant::now();
        self.hear(cfg, &hum(), "", true, false).await?;
        let place = if cfg.provider == "managed" {
            self.engines.status().into_iter().find(|s| s.kind == EngineKind::Speech).map(|s| format!(" {}.", s.detail)).unwrap_or_default()
        } else {
            String::new()
        };
        Ok(format!("Working: {engine} answered in {:.1} seconds.{place}", started.elapsed().as_secs_f32()))
    }

    /// Waits until someone has time. True when it took so long that a spare transcriber takes the call.
    async fn turn(&self, cfg: &config::Speech) -> Result<(OwnedSemaphorePermit, bool)> {
        let _counted = Counted::new(&self.waiting);
        let gate = self.gate(cfg);
        let spare = workers(cfg).0.iter().filter(|w| w.is_spare()).count();
        if spare == 0 {
            return Ok((gate.acquire_owned().await.context("shutting down")?, false));
        }
        let (spare_gate, _) = resized(&self.spare_gate, spare * 2);
        let after = Duration::from_secs(u64::from(cfg.behind_after_s.clamp(LEAST_WAIT_S, MOST_WAIT_S)));
        let late = async {
            tokio::time::sleep(after).await;
            spare_gate.acquire_owned().await
        };
        tokio::select! {
            biased;
            turn = gate.acquire_owned() => Ok((turn.context("shutting down")?, false)),
            turn = late => Ok((turn.context("shutting down")?, true)),
        }
    }

    fn gate(&self, cfg: &config::Speech) -> Arc<Semaphore> {
        let want = match (cfg.concurrency, cfg.provider.as_str()) {
            // The engine works on one call at a time; a second waits ready beside it.
            (0, "managed" | "whisper_server") => 2,
            (0, _) => 4,
            (n, _) => n.min(32) as usize,
        };
        let (all, _) = workers(cfg);
        let want = want + (all.iter().filter(|w| !w.is_spare()).count() - 1) * 2;
        let (gate, is_new) = resized(&self.gate, want);
        if is_new {
            // Those no longer wanted shouldn't keep their memory.
            let (engines, copies) = (self.engines.clone(), all.iter().filter(|w| !matches!(w, Worker::Helper(..))).count());
            tokio::spawn(async move { engines.keep_copies(copies).await });
        }
        gate
    }

    async fn hear(&self, cfg: &config::Speech, pcm: &Pcm, prompt: &str, everything: bool, is_late: bool) -> Result<(Heard, String)> {
        let wav = sm_audio::to_wav(&sm_audio::for_speech(pcm));
        let seconds = pcm.duration_ms() as u64 / 1000;
        let (all, names) = workers(cfg);
        if everything || all.len() == 1 {
            return self.hear_main(cfg, wav, prompt, seconds, everything).await;
        }
        let spare: Vec<bool> = all.iter().map(Worker::is_spare).collect();
        let mut tried = vec![];
        // Copies wait for the first engine, which does the downloading and finds out what works here.
        if !self.engines.is_running(EngineKind::Speech) {
            tried.extend(all.iter().enumerate().filter(|(_, w)| matches!(w, Worker::Copy(_))).map(|(n, _)| n));
        }
        let mut why = None;
        while let Some(turn) = self.pool.pick(&names, &spare, is_late, &tried, pcm.duration_ms()) {
            let result = match &all[turn.who] {
                Worker::Main if cfg.provider == "managed" => self.hear_main(cfg, wav.clone(), prompt, seconds, false).await,
                Worker::Main => self.hear_once(cfg, wav.clone(), prompt, seconds).await,
                Worker::Copy(n) => self.hear_copy(cfg, *n, wav.clone(), prompt, seconds).await,
                Worker::Helper(h, _) => self.hear_once(h, wav.clone(), prompt, seconds).await,
            };
            match result {
                Ok(heard) => {
                    turn.worked();
                    return Ok(heard);
                }
                Err(e) => {
                    tracing::warn!("{} couldn't write a call down, another one gets it: {e:#}", names[turn.who]);
                    tried.push(turn.who);
                    turn.failed(format!("{e:#}"));
                    // What's wrong with the main one matters most.
                    if why.is_none() || tried.last() == Some(&0) {
                        why = Some(e);
                    }
                }
            }
        }
        Err(why.unwrap_or_else(|| anyhow::anyhow!("nobody is there to write calls down")))
    }

    /// Without waiting out an interruption: someone else can do it.
    async fn hear_once(&self, cfg: &config::Speech, wav: Vec<u8>, prompt: &str, seconds: u64) -> Result<(Heard, String)> {
        let api = Api::from_config(cfg)?;
        let heard = api.ask(&self.http, wav, prompt, Duration::from_secs(30 + seconds * 4)).await.map_err(Failure::reason)?;
        Ok((heard, api.name()))
    }
    async fn hear_copy(&self, cfg: &config::Speech, copy: usize, wav: Vec<u8>, prompt: &str, seconds: u64) -> Result<(Heard, String)> {
        let url = self.engines.ensure_copy(copy, &cfg.model, &cfg.accel).await?;
        let answer = Api::whisper(&url, "", &cfg.language)?.ask(&self.http, wav, prompt, Duration::from_secs(90 + seconds * 15)).await;
        if matches!(answer, Err(Failure::TimedOut)) {
            self.engines.restart_copy(copy).await;
        }
        Ok((answer.map_err(Failure::reason)?, self.engine_name()))
    }
    fn engine_name(&self) -> String {
        let model = self.engines.status().into_iter().find(|s| s.kind == EngineKind::Speech).map(|s| s.model).unwrap_or_default();
        format!("whisper {model}")
    }

    async fn hear_main(&self, cfg: &config::Speech, wav: Vec<u8>, prompt: &str, seconds: u64, everything: bool) -> Result<(Heard, String)> {
        if cfg.provider == "managed" {
            return self.hear_managed(cfg, wav, prompt, seconds, everything).await;
        }
        let mut api = Api::from_config(cfg)?;
        api.everything = everything;
        let wait = Duration::from_secs(60 + seconds * 4);
        let heard = api.ask_patiently(&self.http, wav, prompt, wait).await?;
        Ok((heard, api.name()))
    }

    async fn hear_managed(&self, cfg: &config::Speech, wav: Vec<u8>, prompt: &str, seconds: u64, everything: bool) -> Result<(Heard, String)> {
        // A call that arrives before the first set-up doesn't start a download nobody asked for.
        if !self.cfg.get().setup_complete && !self.engines.is_installed(EngineKind::Speech, &cfg.model, &cfg.accel).await {
            bail!("The speech engine isn't installed yet. Finish the setup to install it.");
        }
        // A slow processor needs up to a few times the length of the call, twice over when one waits.
        let wait = Duration::from_secs(90 + seconds * 15);
        let mut last = None;
        for _ in 0..3 {
            let url = self.engines.ensure_running(EngineKind::Speech, &cfg.model, &cfg.accel).await?;
            let mut api = Api::whisper(&url, "", &cfg.language)?;
            api.everything = everything;
            match api.ask(&self.http, wav.clone(), prompt, wait).await {
                Ok(heard) => return Ok((heard, self.engine_name())),
                Err(Failure::Final(e)) => return Err(e),
                Err(Failure::TimedOut) => {
                    tracing::warn!("the speech engine stopped answering, restarting it");
                    self.engines.restart(EngineKind::Speech).await;
                    last = Some(anyhow::anyhow!("the speech engine took too long"));
                }
                // Most likely it crashed; ensure_running notices and starts it again.
                Err(Failure::Retry(e, _)) => {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("the speech engine isn't answering")))
    }
}

/// Raw answer to stored transcript.
fn finish(heard: &Heard, engine: String, cfg: &config::Speech, prompt: &str, duration_ms: i64, spans: &[Span], took_ms: i64) -> Transcript {
    let kept: Vec<_> = heard.pieces.iter().filter(|p| p.is_speech() && (cfg.language != "en" || clean::is_english(&p.text))).cloned().collect();
    let kept = whole_words(kept);
    let raw = kept.iter().map(|p| p.text.trim()).collect::<Vec<_>>().join(" ");
    let mut text = clean(&raw, duration_ms, &cfg.corrections);
    // On noise the engine sometimes just reads the hint back.
    if clean::echoes(&text, prompt) {
        text.clear();
    }
    let segments = if text.is_empty() { vec![] } else { turns::split(&kept, spans, &cfg.corrections) };
    let letters: usize = kept.iter().map(|p| p.text.len()).sum();
    let confidence = kept.iter().map(|p| p.confidence * p.text.len() as f32).sum::<f32>() / letters.max(1) as f32;
    Transcript { confidence: (!text.is_empty()).then_some(confidence), text, raw, segments, engine, took_ms }
}

/// Engines sometimes end a part in the middle of a word: " Ch", "oking". Parts that start a new word start with a space.
fn whole_words(pieces: Vec<remote::Piece>) -> Vec<remote::Piece> {
    if !pieces.iter().any(|p| p.text.starts_with(' ')) {
        return pieces;
    }
    let mut out: Vec<remote::Piece> = vec![];
    for p in pieces {
        match out.last_mut() {
            Some(last) if !p.text.starts_with(char::is_whitespace) && !last.text.ends_with(char::is_whitespace) => {
                last.text.push_str(&p.text);
                last.end_ms = p.end_ms;
                last.confidence = last.confidence.min(p.confidence);
                last.words.extend(p.words);
            }
            _ => out.push(p),
        }
    }
    out
}

/// Written like a transcript, which is what the engine expects before the audio.
fn prompt(wording: &str, own: &[String], local: &[String]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = wording.to_string();
    for word in own.iter().chain(local).map(|w| w.trim()).filter(|w| !w.is_empty() && w.len() < 80) {
        if out.len() + word.len() + 2 > MAX_HINT_CHARS {
            break;
        }
        if seen.insert(word.to_lowercase()) {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(word);
        }
    }
    if !out.is_empty() {
        out.push('.');
    }
    out
}

/// Who is talking, written like the start of a conversation. Measured on 82 recordings of crews whose radios are known:
/// the full name came out right in 39 instead of 10. Street names beside it undo most of that, and putting the audio
/// of the call before in front didn't help.
fn naming(speakers: &[String]) -> Option<String> {
    let first = speakers.first()?;
    Some(format!("Dispatch, {}. Okay, {first}.", speakers.iter().take(MAX_SPEAKERS).cloned().collect::<Vec<_>>().join(". ")))
}
const MAX_SPEAKERS: usize = 4;

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}
/// A named speaker now and then makes the engine skip half of a long call.
fn is_cut_short(text: &str, duration_ms: i64) -> bool {
    duration_ms > 3000 && (words(text) as i64) * 1000 < duration_ms
}

/// Two seconds of a voice-like buzz, enough to make an engine do its work.
fn hum() -> Pcm {
    let samples = (0..32_000).map(|i| {
        let t = i as f32 / 16_000.0;
        (1..10).map(|h| (t * 140.0 * h as f32 * std::f32::consts::TAU).sin() / h as f32).sum::<f32>() * 0.2 * (t * 12.0).sin().abs()
    }).collect();
    Pcm { rate: 16_000, samples }
}

#[cfg(test)]
mod tests {
    use super::*;
    use remote::Piece;

    #[test]
    fn names_the_speaker_and_notices_missing_words() {
        assert_eq!(naming(&[]), None);
        assert_eq!(naming(&["Ambulance 742".into(), "Engine 707".into()]).unwrap(), "Dispatch, Ambulance 742. Engine 707. Okay, Ambulance 742.");
        assert!(is_cut_short("On board I have a party", 20_000));
        assert!(!is_cut_short("Ambulance 742 on scene", 2_500) && !is_cut_short("Ambulance 742, Montgomery, we are clear", 6_000));
    }

    #[test]
    fn split_unit_numbers_are_joined() {
        let j = clean::join_units;
        assert_eq!(j("Paramedic Engine 7, 30, proceed 7, Alpha 1, Box Area 30, 18"), "Paramedic Engine 730, proceed 7, Alpha 1, Box Area 30, 18");
        assert_eq!(j("Ambulance 7 35. ALS 7-08"), "Ambulance 735. ALS 708");
        assert_eq!(j("Engine 7, 1200 Main Street. Engine 7, 10-28"), "Engine 7, 1200 Main Street. Engine 7, 10-28");
    }

    #[test]
    fn hint_is_short_and_own_words_come_first() {
        let many: Vec<String> = (0..300).map(|i| format!("Street Number {i}")).collect();
        let p = prompt("", &["Medic 740".into(), " ".into()], &[many, vec!["medic 740".into()]].concat());
        assert!(p.starts_with("Medic 740, Street Number 0,") && p.len() <= MAX_HINT_CHARS + 1 && p.ends_with('.'));
        assert_eq!(prompt("", &[], &[]), "");
        assert!(prompt(&fire_wording(&[]), &[], &["Main Street".into()]).ends_with("BLS routine, Main Street."));
        let told = fire_wording(&["8 Alpha 1".into(), "8 Charlie 1".into()]);
        assert!(told.contains("respond on 8 Alpha 1, Box") && told.contains("proceed on 8 Charlie 1.") && fire_wording(&[]).contains("respond on Tac 2, Box"));
    }

    #[test]
    fn noise_and_echoed_hints_give_nothing() {
        let piece = |text: &str, no_speech: f32, confidence: f32| Piece { text: text.into(), start_ms: 0, end_ms: 3000, no_speech, confidence, words: vec![] };
        let cfg = config::Speech::default();
        let run = |p: Vec<Piece>, prompt: &str| finish(&Heard { pieces: p }, "x".into(), &cfg, prompt, 4000, &[], 1);
        assert_eq!(run(vec![piece(" Georgia Avenue, Reedie Drive.", 0.1, 0.8)], "Medic, Georgia Avenue, Reedie Drive, Wheaton.").text, "");
        assert_eq!(run(vec![piece("Engine 5 responding.", 0.95, 0.2)], "").text, "");
        let split = run(vec![piece(" Cross Street, Good Barn Road, Ch", 0.1, 0.8), piece("oking, BLS routine", 0.1, 0.8), piece(".", 0.1, 0.8), piece(" 2236", 0.1, 0.8)], "");
        assert_eq!((split.text.as_str(), split.segments[0].text.as_str()), ("Cross Street, Good Barn Road, Choking, BLS routine. 2236", "Cross Street, Good Barn Road, Choking, BLS routine. 2236"));
        assert_eq!(run(vec![piece("字幕由", 0.1, 0.9)], "").text, "");
        let t = run(vec![piece(" Engine 5 in route to 8,400 block of Main Street.", 0.1, 0.8)], "Main Street.");
        assert_eq!(t.text, "Engine 5 en route to 8400 block of Main Street.");
        assert!(t.raw.contains("8,400") && t.segments.len() == 1 && t.confidence.is_some_and(|c| (c - 0.8).abs() < 0.01));
    }

    #[tokio::test]
    async fn quiet_or_switched_off_needs_no_engine() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        let speech = Speech::new(store.clone(), Manager::new(dir.path(), sm_core::Bus::default()));
        let silence = Pcm { rate: 8000, samples: vec![0.0; 16_000] };
        assert_eq!(speech.transcribe(&silence, &SpeechHint::default()).await.unwrap().text, "");
        let e = speech.transcribe(&hum(), &SpeechHint::default()).await.unwrap_err().to_string();
        assert!(e.contains("isn't installed yet"), "{e}");
        store.update(|c| c.speech.provider = "off".into()).unwrap();
        assert_eq!(speech.transcribe(&hum(), &SpeechHint::default()).await.unwrap().engine, "off");
    }
}
