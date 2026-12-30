# Architecture

One program, no runtime to install. `scanner-map` receives calls, writes down what was said, works out
where and what, keeps a live CAD board, and serves the web interface it carries inside itself.

```
recorders -> ingest -> pipeline(app) -> audio -> speech -> ai(rules + LLM) -> geo -> cad -> db + bus -> web / alerts
```

| Crate | Owns | Must not |
|---|---|---|
| `core` | types, config, database, event bus | depend on another crate here |
| `audio` | decoding (wav/mp3/m4a), clean-up, tones, speaker splitting, waveform peaks | call ffmpeg |
| `engine` | hardware detection, engine/model catalog, verified downloads, child processes | know about calls |
| `storage` | where audio, transcript files and backups are kept, moving, shrinking and cleaning them up | decide what's worth recording |
| `speech` | transcription providers, hallucination filter, corrections | touch the database |
| `ingest` | understanding uploads, Trunk Recorder Pro and SDRTrunk 2 clients, folder watch, talkgroup import | write calls to the database |
| `geo` | local street data (`gazetteer.db`), resolving, online fallback, the saved background map (`offline-map.db`) | use a location nobody said |
| `ai` | LLM clients and queue, extraction (rules first, AI on top), summaries, questions | decide incidents |
| `cad` | incidents, units, tracks; the only writer of those tables | call the LLM directly except through a trait |
| `discord` | the bot: commands, posts, incident threads, Listen Live | decide incidents, delete channels it didn't make |
| `server` | HTTP, web socket, sign-in, updates | contain domain rules |
| `app` | pipeline, notifications, command line, services, 1.x and 2.0 import, demo | |
| `web` | the interface (Svelte + TypeScript), built into `web/dist` and embedded | |

## Rules
- **Never invent.** A location, unit or status not heard is not stored. Estimates are labelled as such.
- **Everything works without AI**, only less well. Rules run always; the LLM refines them.
- **Nothing blocks ingest.** An upload is answered once the call and audio are saved.
- Work survives a restart: calls with an unfinished status are picked up again.
- Times are Unix ms. JSON is camelCase. Errors shown to people say what to do.
- Secrets never reach logs or browsers.
- Code from the GPL projects we interoperate with (SDRTrunk, Trunk Recorder, TR Pro, Rdio Scanner) is not copied; only
  their wire formats are implemented. This project is MIT.

## Public surface of each crate (the contract between them)

```rust
// audio
pub struct Pcm { pub rate: u32, pub samples: Vec<f32> }         // mono, -1..1
pub fn decode(bytes: &[u8], mime_or_name: &str) -> Result<Pcm>;
pub fn for_speech(pcm: &Pcm) -> Pcm;                             // 16 kHz, high-passed, levelled
pub fn to_wav(pcm: &Pcm) -> Vec<u8>;                             // 16-bit
pub fn peaks(pcm: &Pcm, buckets: usize) -> Vec<u8>;              // 0..255, waveform
pub fn has_signal(pcm: &Pcm) -> bool;                            // false for silence / key-ups
pub fn detect_tones(pcm: &Pcm, cfg: &core::config::Tones) -> Vec<Tone>;
pub fn align_sources(pcm: &Pcm, sources: &[CallSource]) -> Vec<Span>; // speaker turns snapped to pauses
pub struct Span { pub start_ms: i64, pub end_ms: i64, pub radio_id: i64 }

// engine
pub fn detect_hardware() -> Hardware;                            // cpu, ram, gpus {vendor,name,vram_mb}, os, arch
pub fn recommend(hw: &Hardware) -> Recommendation;               // tiers with plain-language reasons, sizes, expected speed
pub fn catalog() -> Catalog;                                     // models & engine builds, pinned versions, SHA-256, sizes
impl Manager { pub fn new(data_dir: &Path, bus: Bus) -> Self;    // Clone
  pub async fn install(&self, kind: EngineKind, model: &str, accel: &str) -> Result<()>;  // resumes, verifies, reports Progress job "engine:speech" / "engine:ai"
  pub async fn ensure_running(&self, kind: EngineKind, model: &str, accel: &str) -> Result<String>; // base URL; restarts after a crash
  pub async fn stop(&self, kind: EngineKind); pub async fn stop_all(&self); pub fn status(&self) -> Vec<EngineStatus>; }
pub enum EngineKind { Speech, Ai }

// speech
impl Speech { pub fn new(cfg: ConfigStore, engines: Manager) -> Self;  // Clone; follows config changes
  pub async fn transcribe(&self, pcm: &Pcm, hint: &SpeechHint) -> Result<Transcript>;
  pub async fn test(&self, cfg: &core::config::Speech) -> Result<String>; }     // one line for the setup page
pub struct SpeechHint { pub vocabulary: Vec<String>, pub spans: Vec<audio::Span> }
pub fn clean(raw: &str, duration_ms: i64, rules: &[String]) -> String;

// ingest
pub struct UploadForm { pub fields: HashMap<String, String>, pub audio: Option<(String, Bytes)>, pub user_agent: String }
pub enum Upload { Test, Call(Box<IncomingCall>), Rejected(String) }
pub fn interpret_upload(form: UploadForm) -> Upload;             // key already checked by the server
pub fn run_trp(src: TrpSource, tx: mpsc::Sender<IncomingCall>, tg: mpsc::Sender<TalkgroupImport>, status: impl Fn(SourceStatus) + Send + 'static) -> JoinHandle<()>;
pub fn run_folder(src: FolderSource, tx: mpsc::Sender<IncomingCall>, status: ..) -> JoinHandle<()>;
pub mod talkgroups;   // parse(text|bytes, name) for RadioReference CSV, TR CSV, SDRTrunk playlist XML, pasted tables; find_local(); RadioReference API client
pub struct TalkgroupImport { pub system_key: String, pub system_name: String, pub talkgroups: Vec<TgRow>, pub radios: Vec<(i64, String)> }

// geo
impl Geo { pub fn open(data_dir: &Path, cfg: ConfigStore, db: Db, bus: Bus) -> Result<Self>;   // Clone
  pub async fn resolve(&self, q: &GeoQuery) -> Result<Option<Placement>>;
  pub async fn build_area(&self) -> Result<()>;                  // downloads for cfg.site.counties; Progress job "area"
  pub fn area_status(&self) -> AreaStatus;                       // roads, places, age, per county
  pub fn vocabulary(&self, near: Option<(f64, f64)>, area: &str, max: usize) -> Vec<String>;
  pub async fn search(&self, text: &str) -> Result<Vec<PlacementAlt>>;
  pub async fn counties_at(&self, lat: f64, lon: f64) -> Result<Vec<County>>;   // the one here first, then neighbours
  pub fn remember_fix(&self, heard: &str, to: &PlacementAlt) -> Result<()>; }
pub struct GeoQuery { pub mention: LocationMention, pub transcript: String, pub area: String, pub service: Service, pub near: Vec<(f64, f64, f64)> /* lat, lon, weight 0..1 */ }

// ai
impl Ai { pub fn new(cfg: ConfigStore, engines: Manager, bus: Bus) -> Self;    // Clone; one queue, priorities, backoff
  pub async fn extract(&self, req: &ExtractRequest) -> Extraction;             // never fails: falls back to rules
  pub async fn ask(&self, question: &str, context: &str) -> Result<String>;
  pub async fn summarize(&self, lines: &str) -> Result<(String, Vec<SummaryItem>)>;
  pub async fn json(&self, system: &str, user: &str, schema: Value, prio: Prio) -> Result<Value>;
  pub async fn test(&self, cfg: &core::config::Ai) -> Result<String>; pub fn status(&self) -> AiStatus; }
pub struct ExtractRequest { pub transcript: String, pub tg_label: String, pub tg_name: String, pub service: Service, pub role: TalkgroupRole, pub area: String, pub radio_aliases: Vec<String>, pub tones: bool, pub local_time: String, pub open_incidents: Vec<String> }
pub mod rules;   // pub fn extract(req: &ExtractRequest) -> Extraction; pure, no I/O

// cad
impl Cad { pub fn new(db: Db, bus: Bus, cfg: ConfigStore, judge: Option<Arc<dyn Judge>>) -> Self;  // Clone; calls handled in order
  pub async fn handle(&self, call: &Call, ex: &Extraction) -> Result<Option<i64>>;   // incident id; call already saved with placement
  pub async fn tick(&self, now: i64) -> Result<()>;                                  // idle closing, review
  // by hand, recorded in the log and locked against automation:
  pub async fn edit(&self, id: i64, edit: IncidentEdit, by: &str) -> Result<Incident>;
  pub async fn merge(&self, from: i64, into: i64, by: &str) -> Result<Incident>;
  pub async fn move_call(&self, call: i64, to: Option<i64>, by: &str) -> Result<()>; }
#[async_trait] pub trait Judge: Send + Sync { async fn same_incident(&self, call: &str, candidates: &[String]) -> Result<Option<usize>>; /* and with a model: */ fn is_ready(&self) -> bool; async fn note(..); async fn is_over(..); async fn same_event(..) }
// Cad::help(now), every 20 s: notes on incidents, closing those that sound finished, pointing out those listed twice. Optional; settings cad.aiNotes, aiClose, aiDuplicates.
```
Crates may add to this. Changing it means changing this file and telling the others.

## Teaching the speech model
Off until `speech.training.enabled`. A fix goes through `Hub::fix`: `sm_storage::examples` keeps what was heard, what was said and a copy of the recording in the table `training` (in the database, so backups have it and clean-up rules for calls don't touch it), then the transcript is changed and the call read again. Fixes by people who aren't admins wait.

Learning needs PyTorch, which Scanner Map doesn't ship. `crates/server/trainer` is a small Python program that is handed out as a kit and runs with [uv](https://docs.astral.sh/uv/) on any computer with an NVIDIA card. It trains LoRA layers on Whisper, stops when a watched part of the examples no longer gets better, and compares word errors before and after on a third part that it neither learned from nor watched. If the new model wins it's merged, written as ggml with the original file as the pattern (`ggml.py`) and sent back to `engines/models/own`. An admin decides whether to use it.
