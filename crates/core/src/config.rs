//! Settings. One TOML file in the data folder, written by the interface; nobody
//! has to edit it by hand. Unknown keys are ignored and missing ones defaulted,
//! so old files keep loading after an update.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tokio::sync::watch;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub setup_complete: bool,
    pub site: Site,
    pub web: Web,
    pub remote: Remote,
    pub ingest: Ingest,
    pub speech: Speech,
    pub tones: Tones,
    pub ai: Ai,
    pub geo: Geo,
    pub cad: Cad,
    pub checkup: Checkup,
    pub storage: Storage,
    pub notify: Notify,
    pub updates: Updates,
}

/// How people get in from outside the home.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Remote {
    /// "off" | "cloudflare" | "quick" | "tailscale". Off also when somebody runs a tunnel or proxy of their own.
    pub way: String,
    /// Of a Cloudflare tunnel.
    pub token: String,
    /// Tailscale: for everybody, not just for one's own devices.
    pub public: bool,
}
impl Default for Remote {
    fn default() -> Self {
        Self { way: "off".into(), token: String::new(), public: false }
    }
}

/// The place this map covers. Asked once, first thing in setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Site {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
    /// IANA name, taken from the browser during setup.
    pub timezone: String,
    pub counties: Vec<County>,
}
impl Default for Site {
    fn default() -> Self {
        Self { name: "Scanner Map".into(), lat: 39.5, lon: -98.35, zoom: 4.0, timezone: "UTC".into(), counties: vec![] }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct County {
    /// Five-digit Census code: "24031".
    pub fips: String,
    pub name: String,
    /// "MD"
    pub state: String,
    /// [west, south, east, north]
    pub bbox: [f64; 4],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Web {
    /// "0.0.0.0" so recorders and phones on the network can reach it.
    pub bind: String,
    pub port: u16,
    /// Extra ports that take uploads only, for recorders set up for 2.0 (3306).
    pub upload_ports: Vec<u16>,
    /// Address used in links sent to Discord and elsewhere.
    pub public_url: String,
    /// "open": anyone may look, admins sign in to change things. "login": sign in to see anything.
    pub access: String,
    pub session_days: u32,
    /// Raster or vector style override; empty uses the built-in OpenFreeMap styles.
    pub map_style_url: String,
    /// Look for people who haven't chosen one; a theme id from the web app, or "auto".
    pub default_theme: String,
    /// Live radio streams offered on the Listen page.
    pub streams: Vec<Stream>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stream {
    pub name: String,
    /// An audio address, or a Broadcastify feed page.
    pub url: String,
}
impl Default for Web {
    fn default() -> Self {
        Self { bind: "0.0.0.0".into(), port: 3000, upload_ports: vec![], public_url: String::new(), access: "open".into(), session_days: 30, map_style_url: String::new(), default_theme: "auto".into(), streams: vec![] }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ingest {
    /// Trunk Recorder Pro recorders to connect to; nothing to set up on their side.
    pub trunk_recorder_pro: Vec<TrpSource>,
    /// SDRTrunk 2 with its web server on.
    pub sdrtrunk: Vec<TrpSource>,
    /// Folders to watch for audio with Trunk Recorder JSON beside it, or SDRTrunk file names.
    pub folders: Vec<FolderSource>,
    /// The same talkgroup within this time and nearly the same length is one call heard twice.
    pub dedupe_window_ms: i64,
    pub min_duration_ms: i64,
    /// Older calls are stored but don't alert or open incidents.
    pub live_max_age_min: i64,
}
impl Default for Ingest {
    fn default() -> Self {
        Self { trunk_recorder_pro: vec![], sdrtrunk: vec![], folders: vec![], dedupe_window_ms: 2500, min_duration_ms: 400, live_max_age_min: 10 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrpSource {
    pub enabled: bool,
    /// "http://192.168.1.20:8080"
    pub url: String,
    /// Access token, only when its sign-in is on.
    pub token: String,
}
impl Default for TrpSource {
    fn default() -> Self {
        Self { enabled: true, url: String::new(), token: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FolderSource {
    pub enabled: bool,
    pub path: String,
    /// Used when the files don't say.
    pub system_name: String,
    pub delete_after_import: bool,
}
impl Default for FolderSource {
    fn default() -> Self {
        Self { enabled: true, path: String::new(), system_name: String::new(), delete_after_import: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Speech {
    /// "managed" (engine we download and run), "openai" (any OpenAI-compatible API),
    /// "whisper_server" (whisper.cpp /inference elsewhere), "icad", "upstream" (recorder's own), "off"
    pub provider: String,
    /// Managed: model id from the engine catalog; empty picks the best for this hardware.
    pub model: String,
    /// Managed: "auto" | "cuda" | "vulkan" | "metal" | "cpu"
    pub accel: String,
    pub url: String,
    pub api_key: String,
    /// Remote model name.
    pub remote_model: String,
    pub language: String,
    /// Feed local street and unit names to the engine as hints.
    pub use_vocabulary: bool,
    pub extra_vocabulary: Vec<String>,
    /// "heard => correct" rules; `{n}` is a number, leading `^` is sentence start.
    pub corrections: Vec<String>,
    /// 0 picks for the hardware.
    pub concurrency: u32,
    /// Managed: how many of the engine run side by side here.
    pub copies: u32,
    /// Other computers or services that take part of the work.
    pub helpers: Vec<SpeechHelper>,
    /// Seconds a call may wait before helpers that are only there for busy times step in.
    pub behind_after_s: u32,
    pub training: Training,
}
/// Learning from transcripts people put right.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Training {
    /// Keeps fixes with their recordings, and lets the trainer in.
    pub enabled: bool,
    /// Who can fix a transcript: "managers", or "everyone" who is signed in or on the Discord server. Others' fixes wait for an admin.
    pub who: String,
    /// "Fix" under calls posted on Discord.
    pub discord: bool,
    /// The model to start from, by its id in the catalog. Empty: the one in use.
    pub base: String,
    /// "light", "normal" or "thorough": how long it learns.
    pub effort: String,
}
impl Default for Training {
    fn default() -> Self {
        Self { enabled: false, who: "managers".into(), discord: true, base: String::new(), effort: "normal".into() }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeechHelper {
    pub enabled: bool,
    /// "always", or "behind": only when calls have to wait, or the others are off.
    pub when: String,
    pub name: String,
    /// "whisper_server" | "openai" | "icad"
    pub provider: String,
    pub url: String,
    pub api_key: String,
    pub remote_model: String,
}
impl Default for SpeechHelper {
    fn default() -> Self {
        Self { enabled: true, when: "always".into(), name: String::new(), provider: "whisper_server".into(), url: String::new(), api_key: String::new(), remote_model: String::new() }
    }
}
impl Speech {
    /// The same settings, done by a helper.
    pub fn by(&self, h: &SpeechHelper) -> Self {
        Self { provider: h.provider.clone(), url: h.url.clone(), api_key: h.api_key.clone(), remote_model: h.remote_model.clone(), copies: 1, helpers: vec![], ..self.clone() }
    }
}
impl Default for Speech {
    fn default() -> Self {
        Self {
            provider: "managed".into(), model: String::new(), accel: "auto".into(), url: String::new(), api_key: String::new(),
            remote_model: String::new(), language: "en".into(), use_vocabulary: true, extra_vocabulary: vec![], corrections: vec![], concurrency: 0, copies: 1, helpers: vec![], behind_after_s: 15, training: Training::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tones {
    pub enabled: bool,
    /// Known pager tones, so a page reads "Station 16" instead of two numbers.
    pub known: Vec<KnownTone>,
}
impl Default for Tones {
    fn default() -> Self {
        Self { enabled: true, known: vec![] }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KnownTone {
    pub label: String,
    pub freqs_hz: Vec<f32>,
    pub tolerance_hz: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ai {
    /// "managed" (llama.cpp we download and run), "ollama", "openai" (any compatible API), "anthropic", "off" (rules only)
    pub provider: String,
    pub model: String,
    pub accel: String,
    pub url: String,
    pub api_key: String,
    pub context_tokens: u32,
    /// 0 picks: 1 for local, 4 for cloud.
    pub concurrency: u32,
    pub timeout_s: u32,
    pub paused: bool,
    /// The hourly summary covers only these talkgroups, as "system:number"; empty is all of them.
    pub summary_talkgroups: Vec<String>,
    /// Others that step in when this one is off, in this order, or share the work.
    pub backups: Vec<AiBackup>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiBackup {
    pub enabled: bool,
    pub name: String,
    /// As in `Ai`; "managed" only when the main one isn't.
    pub provider: String,
    pub url: String,
    pub api_key: String,
    pub model: String,
    /// Works alongside the main one, and not only when that is off.
    pub share: bool,
}
impl Default for AiBackup {
    fn default() -> Self {
        Self { enabled: true, name: String::new(), provider: "ollama".into(), url: String::new(), api_key: String::new(), model: String::new(), share: false }
    }
}
impl Ai {
    /// The same settings, done by a backup.
    pub fn by(&self, b: &AiBackup) -> Self {
        Self { provider: b.provider.clone(), url: b.url.clone(), api_key: b.api_key.clone(), model: b.model.clone(), accel: "auto".into(), concurrency: 0, backups: vec![], ..self.clone() }
    }
}
impl Default for Ai {
    fn default() -> Self {
        Self {
            provider: "off".into(), model: String::new(), accel: "auto".into(), url: String::new(), api_key: String::new(),
            context_tokens: 8192, concurrency: 0, timeout_s: 45, paused: false, summary_talkgroups: vec![], backups: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Geo {
    /// Online services tried, in order, when the local street data can't answer: "census", "nominatim", "locationiq", "google".
    pub online: Vec<String>,
    pub google_key: String,
    pub locationiq_key: String,
    pub min_confidence: f64,
    pub refresh_days: u32,
}
impl Default for Geo {
    fn default() -> Self {
        Self { online: vec!["census".into(), "nominatim".into()], google_key: String::new(), locationiq_key: String::new(), min_confidence: 0.55, refresh_days: 60 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cad {
    pub enabled: bool,
    /// Quiet minutes before an incident closes, P1 to P4.
    pub idle_close_min: [i64; 4],
    /// Radio alias prefix to agency: "CCFD" -> "Cy-Creek FD".
    pub agency_prefixes: Vec<(String, String)>,
    pub track_units: bool,
    /// With an AI: write what happened on each incident, and close those that are over.
    pub ai_notes: bool,
    pub ai_close: bool,
    /// Incidents listed twice: "off", "suggest" or "merge".
    pub ai_duplicates: String,
}
impl Default for Cad {
    fn default() -> Self {
        Self { enabled: true, idle_close_min: [60, 45, 30, 20], agency_prefixes: vec![], track_units: true, ai_notes: true, ai_close: true, ai_duplicates: "suggest".into() }
    }
}

/// The AI looking over what is stored and suggesting corrections.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Checkup {
    /// "off": only when asked. "daily" | "weekly": at `hour`, over the time since the last one.
    pub schedule: String,
    /// Local time, 0 to 23.
    pub hour: u8,
    pub calls: bool,
    pub incidents: bool,
    pub units: bool,
    /// Calls in which nothing was said.
    pub empty: bool,
    /// Make sure corrections right away instead of only suggesting them. Never deletes or merges.
    pub automatic: bool,
}
impl Default for Checkup {
    fn default() -> Self {
        Self { schedule: "off".into(), hour: 4, calls: true, incidents: true, units: true, empty: true, automatic: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Storage {
    /// 0 keeps forever.
    pub audio_days: u32,
    pub calls_days: u32,
    /// Oldest audio goes first above this; 0 is no limit.
    pub max_audio_gb: u32,
    /// Copies of the database kept in `backups`, one a day.
    pub backups: u32,
    /// Audio of calls that belong to an incident is kept as long as the call.
    pub keep_incident_audio: bool,
    /// Longer or shorter for some channels; the first rule that fits counts.
    pub keep_rules: Vec<KeepRule>,
    /// Another folder for audio, such as a NAS or a second disk. Empty: `audio` in the data folder.
    pub audio_folder: String,
    /// Another folder for backups. Empty: `backups` in the data folder.
    pub backup_folder: String,
    /// "local", "s3", or "both" (local first, with a copy in S3)
    pub place: String,
    pub s3: S3,
    /// Where an older Scanner Map keeps its recordings. Only ever read: nothing is put, moved or deleted there.
    pub old_s3: S3,
    /// "m4a": every recording is kept as M4A once it has been read; "original": as it arrived.
    pub audio_format: String,
    /// With "original": audio older than this becomes M4A after all; 0 never.
    pub compress_after_days: u32,
    pub compress_kbps: u32,
    pub archive: Archive,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct KeepRule {
    /// "police", "fire"...; empty is any.
    pub service: String,
    /// "system id:talkgroup"; empty is any.
    pub talkgroups: Vec<String>,
    /// 0 keeps forever.
    pub audio_days: u32,
}

/// Amazon S3 or anything that speaks it: MinIO, Backblaze B2, Cloudflare R2, Wasabi.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct S3 {
    /// Empty for Amazon.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key: String,
    pub secret_key: String,
}

/// Transcripts as plain files, a file per day, for reading and searching without Scanner Map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Archive {
    pub enabled: bool,
    /// Empty: `transcripts` in the data folder.
    pub folder: String,
    /// "txt" | "csv" | "jsonl"
    pub format: String,
}
impl Default for Archive {
    fn default() -> Self {
        Self { enabled: false, folder: String::new(), format: "txt".into() }
    }
}
impl Default for Storage {
    fn default() -> Self {
        Self {
            audio_days: 30, calls_days: 0, max_audio_gb: 0, backups: 7, keep_incident_audio: true, keep_rules: vec![], audio_folder: String::new(), backup_folder: String::new(),
            place: "local".into(), s3: S3::default(), old_s3: S3::default(), audio_format: "m4a".into(), compress_after_days: 0, compress_kbps: 24, archive: Archive::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notify {
    pub discord: Discord,
    pub channels: Vec<NotifyChannel>,
    /// Tell admins' phones when something stops working.
    pub problems: bool,
}
impl Default for Notify {
    fn default() -> Self {
        Self { discord: Discord::default(), channels: vec![], problems: true }
    }
}

/// Everything about the talkgroup channels on Discord besides their category.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChannelRules {
    /// "all" talkgroups get a channel, or only "some": those in `areas` and of `services` (empty is any, but not both), and `talkgroups`.
    pub pick: String,
    pub areas: Vec<String>,
    pub services: Vec<String>,
    /// "system:number"
    pub talkgroups: Vec<String>,
    /// "label" (short), "name" (full) or "number" (number, then label).
    pub names: String,
    /// A small picture of the service in front of the name.
    pub icons: bool,
    /// "off", "name", "number", "dispatch" (dispatch channels first) or "service" (police, fire, EMS, each with dispatch first).
    pub order: String,
    /// Categories kept at the top of the server, in this order, by name. Anybody's, not only the bot's.
    pub pinned: Vec<String>,
    /// Channels without a call for this many days are put aside until there is one. 0 is never.
    pub quiet_days: u32,
}
impl Default for ChannelRules {
    fn default() -> Self {
        Self { pick: "all".into(), areas: vec![], services: vec![], talkgroups: vec![], names: "label".into(), icons: false, order: "off".into(), pinned: vec![], quiet_days: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Discord {
    pub enabled: bool,
    pub bot_token: String,
    pub guild_id: String,
    /// Post every transcribed call to a channel per talkgroup, created as needed.
    pub talkgroup_channels: bool,
    /// What those channels are grouped by: "area" (the county, as versions 1 and 2 did), "service", "area_service" (both) or "system".
    pub talkgroup_groups: String,
    /// Which talkgroups get a channel, and how those are named and ordered.
    pub organize: ChannelRules,
    /// Keep one live message per open incident.
    pub incident_channel: bool,
    pub alerts_channel: bool,
    /// Rolling hourly summary written by the AI.
    pub summary_channel: bool,
    /// Slash commands (/map, /units, /search, /ask, /listen...) and buttons under messages.
    pub commands: bool,
    /// A thread under each incident with its calls and status changes.
    pub incident_threads: bool,
    /// How posted calls can be heard: "link" (to this website; the file when it has no public address), "file", "both" or "off".
    pub audio: String,
    /// How posted calls look: "spaced" (each talker apart), "detailed" (that, with the type, tones and alert words) or "compact" (a line each).
    pub message_style: String,
    /// When each talker spoke and for how long.
    pub show_times: bool,
    /// Tells when a call came in badly: "poor" (only then), "always" or "off".
    pub signal_note: String,
    /// "Ask AI" under posted calls.
    pub ask_button: bool,
    /// "full" (what happened, who went, links) or "short" (a line each).
    pub summary_style: String,
    /// At most this many things in the summary.
    pub summary_stories: u32,
    /// A small map picture on incidents and mapped calls.
    pub map_images: bool,
    /// Listen Live in a voice channel.
    pub voice: bool,
    /// Members with one of these roles may use commands that change things; server managers always may.
    pub manager_roles: Vec<String>,
    /// Extra channels that get only what fits.
    pub feeds: Vec<DiscordFeed>,
}

impl Default for Discord {
    fn default() -> Self {
        Self {
            enabled: false, bot_token: String::new(), guild_id: String::new(), talkgroup_channels: false, talkgroup_groups: "area".into(), organize: ChannelRules::default(), incident_channel: false, alerts_channel: false, summary_channel: false,
            commands: false, incident_threads: false, audio: "link".into(), map_images: false, voice: false, manager_roles: vec![], feeds: vec![],
            message_style: "spaced".into(), show_times: true, signal_note: "poor".into(), ask_button: true, summary_style: "full".into(), summary_stories: 6,
        }
    }
}
impl Discord {
    pub fn links_audio(&self) -> bool {
        matches!(self.audio.as_str(), "link" | "both")
    }
    pub fn sends_audio(&self) -> bool {
        matches!(self.audio.as_str(), "file" | "both")
    }
}

/// What goes to one Discord channel, and who is pinged there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiscordFeed {
    pub name: String,
    pub enabled: bool,
    pub channel_id: String,
    /// "calls" | "incidents" | "both"
    pub what: String,
    /// All of these have to fit; empty is any.
    pub services: Vec<String>,
    pub talkgroups: Vec<String>,
    pub keywords: Vec<String>,
    /// "p1".."p4": this or more urgent; empty is any.
    pub max_priority: String,
    /// Role ids to mention.
    pub ping_roles: Vec<String>,
    /// "22:00-07:00" local time without pings; empty is never.
    pub quiet_hours: String,
}

/// Anywhere an alert can go.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifyChannel {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// "discord_webhook" | "ntfy" | "pushover" | "telegram" | "slack" | "webhook"
    pub kind: String,
    pub url: String,
    pub token: String,
    /// Pushover user, Telegram chat.
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Updates {
    pub check: bool,
    /// Install by itself at night when no incident is open.
    pub automatic: bool,
    /// "stable" | "beta"
    pub channel: String,
}
impl Default for Updates {
    fn default() -> Self {
        Self { check: true, automatic: false, channel: "stable".into() }
    }
}

/// Placeholder sent to browsers in place of a stored secret, and ignored when sent back.
pub const SECRET_MASK: &str = "••••••••";

impl Config {
    fn secrets(&mut self) -> Vec<&mut String> {
        let mut all = vec![&mut self.speech.api_key, &mut self.ai.api_key, &mut self.geo.google_key, &mut self.geo.locationiq_key, &mut self.notify.discord.bot_token, &mut self.storage.s3.secret_key, &mut self.storage.old_s3.secret_key, &mut self.remote.token];
        all.extend(self.ingest.trunk_recorder_pro.iter_mut().chain(&mut self.ingest.sdrtrunk).map(|s| &mut s.token));
        all.extend(self.notify.channels.iter_mut().map(|c| &mut c.token));
        all.extend(self.speech.helpers.iter_mut().map(|h| &mut h.api_key));
        all.extend(self.ai.backups.iter_mut().map(|b| &mut b.api_key));
        all
    }

    /// Safe to send to an admin's browser.
    pub fn masked(&self) -> Self {
        let mut copy = self.clone();
        for s in copy.secrets().into_iter().filter(|s| !s.is_empty()) {
            *s = SECRET_MASK.into();
        }
        copy
    }

    /// Puts stored secrets back where the browser returned the mask.
    /// List entries are matched by identity, so reordering or deleting one never moves a secret to another.
    pub fn unmasked(mut self, stored: &Self) -> Self {
        fn restore(new: &mut String, old: Option<&String>) {
            if new == SECRET_MASK {
                *new = old.cloned().unwrap_or_default();
            }
        }
        restore(&mut self.speech.api_key, Some(&stored.speech.api_key));
        restore(&mut self.ai.api_key, Some(&stored.ai.api_key));
        restore(&mut self.geo.google_key, Some(&stored.geo.google_key));
        restore(&mut self.geo.locationiq_key, Some(&stored.geo.locationiq_key));
        restore(&mut self.notify.discord.bot_token, Some(&stored.notify.discord.bot_token));
        restore(&mut self.storage.s3.secret_key, Some(&stored.storage.s3.secret_key));
        restore(&mut self.storage.old_s3.secret_key, Some(&stored.storage.old_s3.secret_key));
        restore(&mut self.remote.token, Some(&stored.remote.token));
        for s in &mut self.ingest.trunk_recorder_pro {
            restore(&mut s.token, stored.ingest.trunk_recorder_pro.iter().find(|o| o.url == s.url).map(|o| &o.token));
        }
        for s in &mut self.ingest.sdrtrunk {
            restore(&mut s.token, stored.ingest.sdrtrunk.iter().find(|o| o.url == s.url).map(|o| &o.token));
        }
        for b in &mut self.ai.backups {
            restore(&mut b.api_key, stored.ai.backups.iter().find(|o| (&o.provider, &o.url) == (&b.provider, &b.url)).map(|o| &o.api_key));
        }
        for h in &mut self.speech.helpers {
            restore(&mut h.api_key, stored.speech.helpers.iter().find(|o| o.url == h.url).map(|o| &o.api_key));
        }
        for c in &mut self.notify.channels {
            restore(&mut c.token, stored.notify.channels.iter().find(|o| o.id == c.id).map(|o| &o.token));
        }
        self
    }

    pub fn has_site(&self) -> bool {
        !self.site.counties.is_empty()
    }
}

/// Holds the current settings and tells everyone when they change; nothing needs a restart
/// except the listening address.
#[derive(Clone)]
pub struct ConfigStore {
    path: Arc<PathBuf>,
    data_dir: Arc<PathBuf>,
    current: Arc<RwLock<Arc<Config>>>,
    changed: Arc<watch::Sender<Arc<Config>>>,
}

impl ConfigStore {
    pub fn open(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir).with_context(|| format!("can't create {}", data_dir.display()))?;
        let path = data_dir.join("config.toml");
        let config = match std::fs::read_to_string(&path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("{} isn't valid", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e).with_context(|| format!("can't read {}", path.display())),
        };
        let config = Arc::new(config);
        Ok(Self {
            path: Arc::new(path),
            data_dir: Arc::new(data_dir.to_path_buf()),
            current: Arc::new(RwLock::new(config.clone())),
            changed: Arc::new(watch::channel(config).0),
        })
    }

    pub fn get(&self) -> Arc<Config> {
        self.current.read().expect("config lock").clone()
    }
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
    pub fn watch(&self) -> watch::Receiver<Arc<Config>> {
        self.changed.subscribe()
    }

    /// Changes, saves, then publishes. The lock is held throughout, so two edits can't lose each other.
    pub fn update(&self, edit: impl FnOnce(&mut Config)) -> Result<Arc<Config>> {
        let mut slot = self.current.write().expect("config lock");
        let mut next = (**slot).clone();
        edit(&mut next);
        // Write beside, then swap in, so a crash never leaves half a file.
        let tmp = self.path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(&next)?)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &*self.path)?;
        let next = Arc::new(next);
        *slot = next.clone();
        self.changed.send_replace(next.clone());
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip_and_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open(dir.path()).unwrap();
        store.update(|c| { c.site.name = "Home".into(); c.cad.agency_prefixes.push(("CCFD".into(), "Cy-Creek".into())) }).unwrap();
        assert_eq!(ConfigStore::open(dir.path()).unwrap().get(), store.get());
        std::fs::write(dir.path().join("config.toml"), "future = 1\n[web]\nport = 81\n").unwrap();
        let c = ConfigStore::open(dir.path()).unwrap().get();
        assert_eq!((c.web.port, c.web.bind.as_str()), (81, "0.0.0.0"));
    }

    #[test]
    fn masked_secrets_come_back_to_the_right_entry() {
        let trp = |url: &str, token: &str| TrpSource { enabled: true, url: url.into(), token: token.into() };
        let mut stored = Config::default();
        stored.ai.api_key = "k".into();
        stored.storage.s3.secret_key = "s".into();
        stored.remote.token = "t".into();
        stored.ingest.trunk_recorder_pro = vec![trp("a", "ta"), trp("b", "tb")];
        stored.ingest.sdrtrunk = vec![trp("a", "tc")];
        let mut sent = stored.masked();
        assert!(["ta\"", "tc\""].iter().all(|t| !serde_json::to_string(&sent).unwrap().contains(t)));
        sent.ingest.trunk_recorder_pro.remove(0);
        let back = sent.unmasked(&stored);
        assert_eq!((&*back.ai.api_key, &*back.storage.s3.secret_key, &*back.remote.token), ("k", "s", "t"));
        assert_eq!(back.ingest.trunk_recorder_pro, vec![trp("b", "tb")]);
        assert_eq!(back.ingest.sdrtrunk, vec![trp("a", "tc")]);
    }
}
