use async_trait::async_trait;
use serde::Serialize;
use sm_core::{Bus, ConfigStore, Db, IncomingCall};
use std::collections::VecDeque;
use std::ops::Deref;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// Everything a request may need. Cheap to clone.
#[derive(Clone)]
pub struct App(pub Arc<AppInner>);

pub struct AppInner {
    pub cfg: ConfigStore,
    pub db: Db,
    pub bus: Bus,
    pub engines: sm_engine::Manager,
    pub remote: sm_engine::Remote,
    pub speech: sm_speech::Speech,
    pub ai: sm_ai::Ai,
    pub geo: sm_geo::Geo,
    pub cad: sm_cad::Cad,
    pub hub: Arc<dyn Hub>,
    pub logs: LogStore,
    pub updates: crate::update::Updater,
    pub started_at: i64,
    pub demo: bool,
    /// Lets another device do the first setup; printed on the console.
    pub setup_code: String,
    /// Ends the process so the launcher starts it again.
    pub restart: CancellationToken,
    /// Identity for alerts on phones and browsers.
    pub push: crate::push::Keys,
    /// Links to recordings on Discord.
    pub clips: (crate::clip::Key, crate::clip::Ready),
    pub problems: crate::problems::Board,
    /// What the recorders tell of this moment, and that with our names.
    pub air: Arc<sm_core::air::Air>,
    pub on_air: crate::air::Desk,
    pub recorders: crate::recorders::Newest,
    pub throttle: crate::auth::Throttle,
    pub checkup: crate::checkup::Desk,
    pub moving: crate::moving::Desk,
    pub training: crate::training::Desk,
    /// The AI's latest hourly summary, as /api/summary returns it.
    pub summary: Mutex<Option<serde_json::Value>>,
}

impl Deref for App {
    type Target = AppInner;
    fn deref(&self) -> &AppInner {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submitted {
    Stored(i64),
    Duplicate,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueStats {
    pub waiting: usize,
    pub oldest_s: i64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceView {
    pub name: String,
    pub kind: String,
    /// "live" | "idle" | "error" | "waiting"
    pub state: String,
    pub detail: String,
    pub last_call_at: Option<i64>,
    pub calls_hour: i64,
}

/// The pipeline, as the server sees it.
#[async_trait]
pub trait Hub: Send + Sync {
    /// Saves the call and queues it. Returns before it's transcribed.
    async fn submit(&self, call: IncomingCall) -> anyhow::Result<Submitted>;
    /// Reads a stored call again from the audio, or only its text.
    async fn redo(&self, id: i64, keep_transcript: bool) -> anyhow::Result<()>;
    /// Puts right what was said in a call, and learns from it when training is on.
    async fn fix(&self, fix: sm_storage::examples::Fix) -> anyhow::Result<sm_storage::examples::Fixed>;
    fn queue(&self) -> QueueStats;
    /// Connected recorders' own reports (TR Pro, folders), by address.
    fn source_states(&self) -> Vec<SourceView>;
    async fn test_channel(&self, channel: &sm_core::config::NotifyChannel) -> anyhow::Result<String>;
    async fn test_discord(&self, discord: &sm_core::config::Discord) -> anyhow::Result<String>;
    /// What can be chosen on the Discord page, and what's wrong there.
    async fn discord_info(&self) -> anyhow::Result<serde_json::Value>;
    /// What stops the Discord bot from doing its work.
    fn discord_problems(&self) -> Vec<String>;
    /// How many Discord channels wait for a yes or no before they move to another category.
    fn discord_waiting(&self) -> Option<usize>;
    /// What putting the talkgroup channels in order would change.
    async fn discord_plan(&self) -> anyhow::Result<serde_json::Value>;
    /// Does it for these channels. Progress comes as the job "discord".
    async fn organize_discord(&self, ids: Vec<String>) -> anyhow::Result<usize>;
    /// The answer: groups them by "area", "service", "area_service" or "system".
    fn group_discord_by(&self, by: &str) -> anyhow::Result<()>;
    /// Starts deleting these channels of the old bot. Progress comes as the job "discord".
    async fn remove_old_channels(&self, ids: Vec<String>) -> anyhow::Result<usize>;
    /// Every channel of the Discord server, and which of them the bot has no use for.
    async fn discord_channels(&self) -> anyhow::Result<serde_json::Value>;
    /// Deletes these. Says how many went and how many stayed. Progress comes as the job "discord".
    async fn delete_discord_channels(&self, ids: Vec<String>) -> anyhow::Result<(usize, usize)>;
    fn rules_changed(&self);
    /// Brings over a Scanner Map 1.x or 2.0 folder; says what came along.
    async fn import_v2(&self, folder: &std::path::Path) -> anyhow::Result<String>;
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine {
    pub at: i64,
    pub level: String,
    pub target: String,
    pub text: String,
}

/// The latest log lines, for the health page.
#[derive(Clone, Default)]
pub struct LogStore(Arc<(Mutex<VecDeque<LogLine>>, AtomicU64)>);

impl LogStore {
    const KEEP: usize = 2000;
    pub fn push(&self, line: LogLine) {
        if line.level == "error" {
            self.0.1.fetch_add(1, Ordering::Relaxed);
        }
        let mut q = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() == Self::KEEP {
            q.pop_front();
        }
        q.push_back(line);
    }
    /// Newest first; `level` keeps that level and worse.
    pub fn latest(&self, limit: usize, level: &str) -> Vec<LogLine> {
        let rank = |l: &str| match l { "error" => 0, "warn" => 1, "info" => 2, _ => 3 };
        let q = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        q.iter().rev().filter(|l| rank(&l.level) <= rank(level)).take(limit).cloned().collect()
    }
}
