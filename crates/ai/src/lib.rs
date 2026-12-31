//! Understanding transcripts: rules that always work, and a language model on top when there is one.
//! See docs/ARCHITECTURE.md.

mod board;
mod check;
mod client;
mod engine;
mod prompt;
mod queue;
pub mod rules;

pub use queue::Prio;

use anyhow::{Result, bail};
use client::{Busy, Client, Kind, Prompt, Target};
use queue::Queue;
use serde::Serialize;
use serde_json::Value;
use sm_core::{Bus, ConfigStore, Event, Extraction, Priority, Service, TalkgroupRole, config};
use sm_engine::Manager;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Calls waiting per place at the model; beyond this new ones are read by rules, so the board stays live.
const MAX_WAITING: usize = 12;
const EXTRACT_TOKENS: u32 = 900;
const ANSWER_TOKENS: u32 = 900;
/// Waits after failures in a row, in seconds.
const COOL: &[u64] = &[5, 15, 30, 60, 120, 300];
/// How long a call waits for our own engine to start before the rules take it.
const START_WAIT: Duration = Duration::from_secs(15);
const TEST_WAIT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Default)]
pub struct ExtractRequest {
    pub transcript: String,
    pub tg_label: String,
    pub tg_name: String,
    pub service: Service,
    pub role: TalkgroupRole,
    pub area: String,
    pub radio_aliases: Vec<String>,
    pub tones: bool,
    pub local_time: String,
    /// "Structure fire at 8630 Fenton St (Engine 74, Medic 25)"
    pub open_incidents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryItem {
    pub priority: Priority,
    pub title: String,
    pub detail: String,
    /// The call it came from; always one of those given.
    pub call_id: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiStatus {
    /// "off" | "paused" | "ready" | "running" | "error"
    pub state: String,
    pub detail: String,
    pub provider: String,
    pub model: String,
    pub waiting: usize,
    pub running: usize,
    pub done: u64,
    pub failed: u64,
    pub avg_ms: u64,
    /// The main one and its backups, when there are any.
    pub sources: Vec<AiSource>,
}

/// How one of several is doing.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSource {
    pub name: String,
    /// "main" | "share" | "backup"
    pub role: &'static str,
    pub done: u64,
    pub avg_ms: u64,
    pub trouble: Option<String>,
}

/// One model that can be asked.
struct Source {
    cfg: config::Ai,
    name: String,
    role: &'static str,
}
/// The main one first, then the others in the order of the settings.
fn sources(cfg: &config::Ai) -> Vec<Source> {
    let mut all = vec![Source { cfg: config::Ai { backups: vec![], ..cfg.clone() }, name: "The main AI".into(), role: "main" }];
    for b in cfg.backups.iter().filter(|b| b.enabled && !matches!(b.provider.as_str(), "" | "off")) {
        // There is one engine of our own.
        if b.provider == "managed" && all.iter().any(|s| s.cfg.provider == "managed") {
            continue;
        }
        let place = || match b.provider.as_str() {
            "managed" => "This computer".to_string(),
            "anthropic" => "Claude".to_string(),
            _ => b.url.split("://").last().and_then(|u| u.split(['/', ':']).next()).filter(|h| !h.is_empty()).unwrap_or("The backup AI").to_string(),
        };
        let name = if b.name.trim().is_empty() { place() } else { b.name.trim().to_string() };
        all.push(Source { cfg: cfg.by(b), name, role: if b.share { "share" } else { "backup" } });
    }
    all
}
fn key(cfg: &config::Ai) -> String {
    format!("{}|{}|{}|{}|{}", cfg.provider, cfg.url, cfg.model, cfg.accel, cfg.api_key)
}

#[derive(Clone, Default)]
struct Health {
    running: usize,
    fails: usize,
    until: Option<Instant>,
    error: Option<String>,
    done: u64,
    failed: u64,
    avg_ms: f64,
}

#[derive(Clone)]
pub struct Ai(Arc<Inner>);
struct Inner {
    cfg: ConfigStore,
    engines: Manager,
    bus: Bus,
    client: Client,
    queue: Queue,
    /// By the settings the numbers belong to, so changed settings start with a clean slate.
    health: Mutex<HashMap<String, Health>>,
}

/// Counts a request as running until dropped.
struct Running(Ai, String);
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(h) = self.0.scores().get_mut(&self.1) {
            h.running = h.running.saturating_sub(1);
        }
    }
}

impl Ai {
    pub fn new(cfg: ConfigStore, engines: Manager, bus: Bus) -> Self {
        Self(Arc::new(Inner { cfg, engines, bus, client: Client::new(), queue: Queue::default(), health: Mutex::default() }))
    }

    /// Reads one transcript. Never fails: whatever goes wrong with the model, the rules' reading comes back.
    pub async fn extract(&self, req: &ExtractRequest) -> Extraction {
        self.read(req, Prio::Normal).await
    }
    /// The same for a call the AI missed, behind everything that comes in now. Still `missed` when it didn't get to it.
    pub async fn extract_late(&self, req: &ExtractRequest) -> Extraction {
        self.read(req, Prio::Low).await
    }
    /// How many of those to have in work: one place stays free, so a call that comes in now doesn't wait for one to end.
    pub fn late_at_once(&self) -> usize {
        self.places(&self.0.cfg.get().ai).saturating_sub(1).max(1)
    }

    async fn read(&self, req: &ExtractRequest, prio: Prio) -> Extraction {
        let tidy = |ex| check::without_ten_four(check::without_clock(ex, &req.transcript, &req.local_time), &req.transcript);
        let by_rules = tidy(rules::extract(req));
        let cfg = self.0.cfg.get();
        if rules::is_trivial(&by_rules, &req.transcript) {
            return by_rules;
        }
        // Off by choice misses nothing.
        let away = || matches!(self.unavailable(&self.0.cfg.get().ai), Some(Off::Paused | Off::Cooling));
        let slots = self.places(&cfg.ai);
        if self.unavailable(&cfg.ai).is_some() || self.0.queue.load().1 >= MAX_WAITING * slots {
            return Extraction { missed: away() || prio == Prio::Low, ..by_rules };
        }
        let (system, user) = (prompt::extract_system(), prompt::extract_user(req));
        match self.structured(&system, &user, &prompt::extract_schema(), prio, EXTRACT_TOKENS).await {
            Ok(v) => tidy(check::merge(&v, &req.transcript, by_rules)),
            Err(e) => {
                tracing::debug!("The rules read this call instead of the AI: {e:#}");
                // One odd answer would come again; a server that is gone comes back.
                Extraction { missed: away() || e.is::<Busy>(), ..by_rules }
            }
        }
    }

    /// Answers from the calls in `context` only, naming them as #123.
    pub async fn ask(&self, question: &str, context: &str) -> Result<String> {
        let context = self.fitting(context, false);
        let user = format!("<calls>\n{}\n</calls>\n\nQuestion: {}", prompt::plain(&context), question.trim());
        let answer = self.send(&prompt::ask_system(), &user, None, Prio::High, ANSWER_TOKENS).await?;
        Ok(only_given(&answer, &context))
    }

    /// The hour in one sentence, and what happened in it.
    pub async fn summarize(&self, lines: &str) -> Result<(String, Vec<SummaryItem>)> {
        if lines.trim().is_empty() {
            return Ok(Default::default());
        }
        let lines = self.fitting(lines, true);
        let v = self.structured(&prompt::summary_system(), &format!("<calls>\n{}\n</calls>", prompt::plain(&lines)), &prompt::summary_schema(), Prio::Low, ANSWER_TOKENS * 2).await?;
        let text = |i: &Value, k: &str, max: usize| only_given(i[k].as_str().unwrap_or("").trim(), &lines).chars().take(max).collect::<String>();
        let items: Vec<_> = v["items"].as_array().into_iter().flatten().filter_map(|i| {
            // An item that points at no given call can't be checked by the reader, so it isn't shown.
            let id = i["call"].as_i64().filter(|id| lines.contains(&format!("[#{id}]")))?;
            let title = text(i, "title", 120);
            (!title.is_empty()).then(|| SummaryItem { priority: i["priority"].as_str().and_then(Priority::parse).unwrap_or(Priority::P3), title, detail: text(i, "detail", 500), call_id: Some(id) })
        }).take(8).collect();
        // A sentence about nothing that can be checked says nothing.
        let overview = if items.is_empty() { String::new() } else { text(&v, "overview", 300) };
        Ok((overview, items))
    }

    /// Any other question with an answer of a fixed form.
    pub async fn json(&self, system: &str, user: &str, schema: Value, prio: Prio) -> Result<Value> {
        self.structured(system, user, &schema, prio, EXTRACT_TOKENS).await
    }

    /// Tries settings that may not be saved yet, with a real transcript.
    pub async fn test(&self, cfg: &config::Ai) -> Result<String> {
        if cfg.provider == "off" {
            return Ok("The AI is off. Built-in rules read the calls.".into());
        }
        let start = Instant::now();
        let target = self.target(cfg, TEST_WAIT).await?;
        let loaded = start.elapsed();
        let target = Target { timeout: target.timeout.max(TEST_WAIT), ..target };
        let req = ExtractRequest { transcript: "Engine 74, Medic 25, respond to 8630 Fenton Street for the chest pain.".into(), tg_label: "FD Dispatch".into(), service: Service::Fire, role: TalkgroupRole::Dispatch, ..Default::default() };
        let (system, user, schema) = (prompt::extract_system(), prompt::extract_user(&req), prompt::extract_schema());
        let p = Prompt { system: &system, user: &user, schema: Some(&schema), max_tokens: EXTRACT_TOKENS };
        let v = client::json_in(&self.0.client.complete(&target, &p).await?)?;
        let first = &v["calls"][0];
        let number = first["locations"][0]["house_number"].as_str().unwrap_or("");
        if number != "8630" || first["category"] != "medical" {
            bail!("the model answers, but read a simple test call wrong. A larger or newer model will do better.");
        }
        Ok(format!("Works. {} read a test call in {:.1} s.", if cfg.model.is_empty() { "The model" } else { &cfg.model }, (start.elapsed() - loaded).as_secs_f32()))
    }

    pub fn status(&self) -> AiStatus {
        let cfg = &self.0.cfg.get().ai;
        let (running, waiting) = self.0.queue.load();
        let why = self.unavailable(cfg);
        let instead = self.standing_in();
        let all = sources(cfg);
        let h = self.score(cfg, |h| h.clone());
        let (state, detail) = match why {
            Some(Off::NotSet) => ("off", "Built-in rules read the calls".to_string()),
            Some(Off::Paused) => ("paused", "Built-in rules read the calls until you switch it back on".to_string()),
            Some(Off::Cooling) => ("error", format!("{}. Built-in rules read the calls; it tries again by itself.", h.error.as_deref().unwrap_or("The AI isn't answering"))),
            None => (if running > 0 { "running" } else { "ready" }, match instead {
                Some(name) => format!("{name} has taken over: {}", h.error.as_deref().unwrap_or("the main AI isn't answering")),
                None if h.done > 0 => format!("{}, {:.1} s per call", cfg.model, h.avg_ms / 1000.0),
                None => cfg.model.clone(),
            }),
        };
        let shares: Vec<AiSource> = all.iter().map(|s| {
            let h = self.score(&s.cfg, |h| h.clone());
            AiSource { name: s.name.clone(), role: s.role, done: h.done, avg_ms: h.avg_ms as u64, trouble: h.error.filter(|_| h.fails > 0) }
        }).collect();
        let (done, failed) = all.iter().map(|s| self.score(&s.cfg, |h| (h.done, h.failed))).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        AiStatus { state: state.into(), detail, provider: cfg.provider.clone(), model: cfg.model.clone(), waiting, running, done, failed, avg_ms: h.avg_ms as u64, sources: if shares.len() > 1 { shares } else { vec![] } }
    }

    /// Why the main model isn't used, from the first failure until it answers again.
    pub fn trouble(&self) -> Option<String> {
        let cfg = &self.0.cfg.get().ai;
        if off(cfg).is_some() {
            return None;
        }
        self.score(cfg, |h| h.error.clone().filter(|_| h.fails > 0))
    }

    /// Who does the work while the main one is down.
    pub fn standing_in(&self) -> Option<String> {
        let cfg = &self.0.cfg.get().ai;
        if off(cfg).is_some() || self.score(cfg, |h| h.fails == 0) {
            return None;
        }
        self.ready(cfg).into_iter().find(|s| s.role != "main").map(|s| s.name)
    }

    /// Forgets earlier failures of the main one, as when its computer is back.
    pub fn fresh_start(&self) {
        self.score(&self.0.cfg.get().ai, |h| {
            h.fails = 0;
            h.until = None;
            h.error = None;
        });
    }

    // ------------------------------------------------------------ inside

    fn scores(&self) -> MutexGuard<'_, HashMap<String, Health>> {
        self.0.health.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn score<T>(&self, cfg: &config::Ai, with: impl FnOnce(&mut Health) -> T) -> T {
        with(self.scores().entry(key(cfg)).or_default())
    }

    /// Whether a question would reach a model now.
    pub fn is_ready(&self) -> bool {
        self.unavailable(&self.0.cfg.get().ai).is_none()
    }

    fn unavailable(&self, cfg: &config::Ai) -> Option<Off> {
        off(cfg).or_else(|| self.ready(cfg).is_empty().then_some(Off::Cooling))
    }

    /// Who can be asked now, best first: the least busy of those that share the work, then the backups in order.
    fn ready(&self, cfg: &config::Ai) -> Vec<Source> {
        let now = Instant::now();
        let mut all: Vec<(f32, Source)> = sources(cfg).into_iter().filter_map(|s| {
            let (rests, running) = self.score(&s.cfg, |h| (h.until.is_some_and(|u| u > now), h.running));
            let busy = if s.role == "backup" { f32::MAX } else { running as f32 / slots(&s.cfg) as f32 };
            (!rests).then_some((busy, s))
        }).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all.into_iter().map(|(_, s)| s).collect()
    }

    /// How many requests can run at once, with whoever is there.
    fn places(&self, cfg: &config::Ai) -> usize {
        let ready = self.ready(cfg);
        let team: usize = ready.iter().filter(|s| s.role != "backup").map(|s| slots(&s.cfg)).sum();
        if team > 0 { team } else { ready.first().map_or(1, |s| slots(&s.cfg)) }
    }

    async fn target(&self, cfg: &config::Ai, wait: Duration) -> Result<Target> {
        let kind = match cfg.provider.as_str() { "managed" => Kind::Local, "ollama" => Kind::Ollama, "openai" => Kind::OpenAi, "anthropic" => Kind::Anthropic, other => bail!("unknown AI provider \"{other}\"") };
        if cfg.model.is_empty() && kind != Kind::OpenAi {
            bail!("no AI model is chosen");
        }
        let (url, key) = if kind == Kind::Local { (engine::url(&self.0.engines, &cfg.model, &cfg.accel, wait).await?, String::new()) } else { (cfg.url.trim().to_string(), cfg.api_key.trim().to_string()) };
        if kind == Kind::Anthropic && key.is_empty() {
            bail!("Anthropic needs an API key");
        }
        Ok(Target { kind, url, key, model: cfg.model.clone(), context: cfg.context_tokens.clamp(2048, 200_000), timeout: Duration::from_secs(cfg.timeout_s.clamp(5, 600).into()) })
    }

    async fn structured(&self, system: &str, user: &str, schema: &Value, prio: Prio, max_tokens: u32) -> Result<Value> {
        // Repeating the form in words keeps servers without structured output on track.
        let system = format!("{system}\nAnswer with one JSON object of this form and nothing else:\n{}", outline(schema));
        let first = self.send(&system, user, Some(schema), prio, max_tokens).await?;
        match client::json_in(&first) {
            Ok(v) => Ok(v),
            Err(_) => client::json_in(&self.send(&system, user, Some(schema), prio, max_tokens).await?),
        }
    }

    async fn send(&self, system: &str, user: &str, schema: Option<&Value>, prio: Prio, max_tokens: u32) -> Result<String> {
        let cfg = self.0.cfg.get();
        let _turn = self.0.queue.turn(prio, self.places(&cfg.ai)).await;
        // Things may have changed while waiting in line.
        let cfg = self.0.cfg.get();
        match off(&cfg.ai) {
            Some(Off::Paused) => bail!("the AI is paused"),
            Some(_) => bail!("the AI is off"),
            None => {}
        }
        let mut why = None;
        for s in self.ready(&cfg.ai) {
            let start = Instant::now();
            let result = {
                self.score(&s.cfg, |h| h.running += 1);
                let _running = Running(self.clone(), key(&s.cfg));
                async {
                    let t = self.target(&s.cfg, START_WAIT).await?;
                    self.0.client.complete(&t, &Prompt { system, user, schema, max_tokens }).await
                }.await
            };
            self.note(&cfg.ai, &s, &result, start.elapsed());
            match result {
                Ok(text) => return Ok(text),
                Err(e) => { why.get_or_insert(e); }
            }
        }
        Err(why.unwrap_or_else(|| anyhow::anyhow!(self.score(&cfg.ai, |h| h.error.clone()).unwrap_or_else(|| "the AI isn't answering".into()))))
    }

    /// Keeps score, and gives a failing model a rest that grows with every failure.
    fn note(&self, cfg: &config::Ai, s: &Source, result: &Result<String>, took: Duration) {
        // Our own engine that takes work twice in a row without answering hangs; the next request starts it afresh.
        let hung = result.as_ref().err().and_then(|e| e.downcast_ref::<Busy>()).is_some_and(|b| b.hung);
        if hung && s.cfg.provider == "managed" && self.score(&s.cfg, |h| h.fails > 0) {
            tracing::warn!("The AI engine stopped answering, restarting it");
            let engines = self.0.engines.clone();
            tokio::spawn(async move { engines.restart(sm_engine::EngineKind::Ai).await });
        }
        let (was_down, is_down) = self.score(&s.cfg, |h| {
            let was_down = h.fails > 0;
            match result {
                Ok(_) => {
                    h.done += 1;
                    h.fails = 0;
                    h.until = None;
                    h.error = None;
                    let ms = took.as_millis() as f64;
                    h.avg_ms = if h.done == 1 { ms } else { h.avg_ms * 0.9 + ms * 0.1 };
                }
                Err(e) => {
                    h.failed += 1;
                    h.error = Some(format!("{e}"));
                    // One odd answer is no reason to stop; an unreachable server is.
                    if let Some(busy) = e.downcast_ref::<Busy>() {
                        h.until = Some(Instant::now() + busy.wait.unwrap_or(Duration::from_secs(COOL[h.fails.min(COOL.len() - 1)])));
                        h.fails += 1;
                    }
                }
            }
            (was_down, h.fails > 0)
        });
        if was_down == is_down {
            return;
        }
        match result {
            Err(e) if s.role == "main" => tracing::warn!("The AI isn't available, {} take over: {e}", if cfg.backups.iter().any(|b| b.enabled) { "the backups" } else { "rules" }),
            Err(e) => tracing::warn!("{} isn't available for AI work: {e}", s.name),
            Ok(_) => tracing::info!("{} is back", s.name),
        }
        // An engine of our own that only stood in gives its memory back.
        if s.role == "main" && result.is_ok() && s.cfg.provider != "managed" && cfg.backups.iter().any(|b| b.enabled && b.provider == "managed" && !b.share) {
            let engines = self.0.engines.clone();
            tokio::spawn(async move { engines.stop(sm_engine::EngineKind::Ai).await });
        }
        self.0.bus.send(Event::StatusChanged);
    }

    /// Whole lines that fit in the model's window beside the prompt and the answer. Dispatch talk is full of numbers and
    /// names: about 1.75 characters make a token, measured on real calls. Too much makes the server refuse it all.
    fn fitting(&self, lines: &str, keep_start: bool) -> String {
        let budget = (self.0.cfg.get().ai.context_tokens.max(2048) as usize - 1200).saturating_sub(ANSWER_TOKENS as usize).max(500) * 8 / 5;
        let mut used = 0;
        let mut fits = |l: &&str| { used += l.len() + 1; used <= budget };
        if keep_start { lines.lines().take_while(&mut fits).collect::<Vec<_>>().join("\n") } else {
            let mut kept: Vec<&str> = lines.lines().rev().take_while(&mut fits).collect();
            kept.reverse();
            kept.join("\n")
        }
    }
}

enum Off {
    NotSet,
    Paused,
    Cooling,
}

fn off(cfg: &config::Ai) -> Option<Off> {
    if matches!(cfg.provider.as_str(), "" | "off") { Some(Off::NotSet) } else { cfg.paused.then_some(Off::Paused) }
}

fn slots(cfg: &config::Ai) -> usize {
    match (cfg.concurrency, cfg.provider.as_str()) { (0, "openai") if client::at_home(&cfg.url) => 1, (0, "openai" | "anthropic") => 4, (0, _) => 1, (n, _) => n.min(32) as usize }
}

/// Takes out references to calls that weren't in the list.
fn only_given(text: &str, given: &str) -> String {
    static REF: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"[ ]?[\[(]?#(\d+)[\])]?").expect("regex"));
    REF.replace_all(text, |c: &regex::Captures| if given.contains(&format!("[#{}]", &c[1])) { c[0].to_string() } else { String::new() }).trim().to_string()
}

/// A schema as a short example: {"a": "text", "b": [..]}.
fn outline(s: &Value) -> String {
    if let Some(e) = s["enum"].as_array() {
        return e.iter().map(Value::to_string).collect::<Vec<_>>().join("|");
    }
    match s["type"].as_str() {
        Some("object") => format!("{{{}}}", s["properties"].as_object().into_iter().flatten().map(|(k, v)| format!("\"{k}\": {}", outline(v))).collect::<Vec<_>>().join(", ")),
        Some("array") => format!("[{}]", outline(&s["items"])),
        Some("boolean") => "true|false".into(),
        Some("integer" | "number") => "0".into(),
        _ => "\"\"".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_to_unknown_calls_go() {
        assert_eq!(only_given("A fire #12 and a crash (#99).", "[#12] x"), "A fire #12 and a crash.");
    }
}
