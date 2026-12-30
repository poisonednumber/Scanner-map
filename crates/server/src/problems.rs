//! What isn't working right now, found without anyone looking: shown at the top of every page for admins,
//! and sent to their phones when it lasts.

use crate::auth::Admin;
use crate::{ApiResult, App, S};
use anyhow::Result;
use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sm_core::{Event, now_ms};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const GB: u64 = 1 << 30;
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// A hiccup shorter than this isn't worth a warning.
const SHOWN_AFTER_MS: i64 = 45_000;
/// Long enough to restart a computer without everybody's phone buzzing.
const TOLD_AFTER_MS: i64 = 180_000;
/// Gone this long is over. Shorter is a restart or a flicker, and nobody needs two messages about that.
const OVER_AFTER_MS: i64 = 120_000;
/// Something that comes and goes is told once in this time.
const AGAIN_AFTER_MS: i64 = 3_600_000;

/// Bad reception comes and goes with the weather: shown on the website, but no reason to buzz a phone.
const SIGNAL: &str = "signal-";
/// A newer recorder: also nothing to buzz a phone for.
pub(crate) const UPDATE: &str = "update-";
fn quiet(key: &str) -> bool {
    key.starts_with(SIGNAL) || key.starts_with(UPDATE)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Problem {
    /// The same while it lasts, however the text changes.
    pub key: String,
    /// "error" | "warn" | "info"
    pub level: &'static str,
    pub text: String,
    pub fix: String,
    /// Where it can be put right.
    pub link: &'static str,
    pub since: i64,
}
impl Problem {
    pub fn new(key: impl Into<String>, level: &'static str, text: impl Into<String>, fix: &str, link: &'static str) -> Self {
        Self { key: key.into(), level, text: text.into(), fix: fix.into(), link, since: now_ms() }
    }
}

#[derive(Default)]
struct Inner {
    now: Vec<Problem>,
    /// Found by something that looks for itself, like the watch for silence.
    noted: BTreeMap<&'static str, Problem>,
    /// Computers that don't answer: "speech" or "ai", and the address.
    down: BTreeMap<&'static str, String>,
    told: Told,
}

/// What the admins' phones know. Kept on disk, so a restart doesn't tell it all again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Told {
    /// Not over yet.
    open: BTreeMap<String, Open>,
    at: BTreeMap<String, i64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Open {
    text: String,
    /// Not seen since.
    gone: Option<i64>,
}

#[derive(Default)]
pub struct Board(Mutex<Inner>);

impl Board {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// Adds what somebody else found, or takes it away.
    pub fn note(&self, key: &'static str, problem: Option<Problem>) {
        let mut b = self.lock();
        match problem {
            Some(p) => b.noted.insert(key, p),
            None => b.noted.remove(key),
        };
    }
    /// Takes the latest findings. Gives what to tell now, what is over (key and text), and whether the shown list changed.
    fn update(&self, found: Vec<Problem>, now: i64) -> (Vec<Problem>, Vec<(String, String)>, bool) {
        let mut b = self.lock();
        let before = std::mem::take(&mut b.now);
        b.now = found.into_iter().map(|p| {
            let since = before.iter().find(|o| o.key == p.key).map_or(now, |o| o.since);
            Problem { since, ..p }
        }).collect();
        let here: HashSet<String> = b.now.iter().map(|p| p.key.clone()).collect();
        for (key, open) in &mut b.told.open {
            open.gone = if here.contains(key) { None } else { open.gone.or(Some(now)) };
        }
        let over: Vec<(String, String)> = b.told.open.iter().filter(|(_, o)| o.gone.is_some_and(|t| now - t >= OVER_AFTER_MS)).map(|(k, o)| (k.clone(), o.text.clone())).collect();
        for (key, _) in &over {
            b.told.open.remove(key);
        }
        let tell: Vec<Problem> = b.now.iter()
            .filter(|p| p.level != "info" && now - p.since >= TOLD_AFTER_MS && !b.told.open.contains_key(&p.key) && b.told.at.get(&p.key).is_none_or(|t| now - t >= AGAIN_AFTER_MS))
            .cloned().collect();
        for p in &tell {
            b.told.open.insert(p.key.clone(), Open { text: p.text.clone(), gone: None });
            b.told.at.insert(p.key.clone(), now);
        }
        let keys = |l: &[Problem], at: i64| l.iter().filter(|p| at - p.since >= SHOWN_AFTER_MS).map(|p| p.key.clone()).collect::<Vec<_>>();
        let changed = keys(&before, now - LOOK_EVERY.as_millis() as i64) != keys(&b.now, now);
        (tell, over, changed)
    }
    fn load(&self, file: &Path) {
        if let Some(told) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            self.lock().told = told;
        }
    }
    fn save(&self, file: &Path) -> Result<()> {
        let told = serde_json::to_vec(&self.lock().told)?;
        let new = file.with_extension("new");
        std::fs::write(&new, told)?;
        Ok(std::fs::rename(new, file)?)
    }
    fn shown(&self, now: i64) -> Vec<Problem> {
        self.lock().now.iter().filter(|p| p.level != "info" && now - p.since >= SHOWN_AFTER_MS).cloned().collect()
    }
}

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/problems", get(list))
}
async fn list(State(app): S, _: Admin) -> ApiResult<Value> {
    Ok(Json(json!({ "problems": app.problems.shown(now_ms()), "channelsToMove": app.hub.discord_waiting() })))
}

/// Everything wrong at this moment.
pub(crate) async fn find(app: &App) -> Result<Vec<Problem>> {
    let hour = now_ms() - 3_600_000;
    let (failed, failure, any): (i64, Option<String>, bool) = app.db.read_async(move |c| {
        Ok(c.query_row("SELECT COUNT(*),MAX(fail_reason),EXISTS(SELECT 1 FROM calls) FROM calls WHERE status='failed' AND received_at>?1", [hour], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
    }).await?;
    let cfg = app.cfg.get();
    let queue = app.hub.queue();
    let mut out = vec![];

    let free = fs4::available_space(app.cfg.data_dir()).unwrap_or(u64::MAX);
    if free < 5 * GB {
        out.push(Problem::new("disk", if free < GB { "error" } else { "warn" }, format!("Only {:.1} GB of disk space is left.", free as f64 / GB as f64), "Keep audio for fewer days.", "/settings/storage"));
    }
    let down = app.problems.lock().down.clone();
    let start = "Check that the computer it runs on is on, and that its program is started.";
    if let Some(at) = down.get("speech") {
        out.push(Problem::new("speech", "error", format!("Speech to text on {at} doesn't answer. Calls are kept and written down later."), start, "/settings/speech"));
    } else if let Some(why) = app.speech.trouble() {
        out.push(Problem::new("speech", "error", format!("Speech to text isn't working: {why}"), "Press Test in Speech to text to see more.", "/settings/speech"));
    } else if failed > 0 {
        out.push(Problem::new("speech", "error", format!("{failed} calls in the last hour couldn't be transcribed: {}", failure.unwrap_or_default()), "Press Test in Speech to text to see more.", "/settings/speech"));
    }
    if queue.oldest_s > 300 && !out.iter().any(|p| p.key == "speech") {
        out.push(Problem::new("behind", "warn", format!("Transcription is {} minutes behind.", queue.oldest_s / 60), "Let more transcribers share the work, choose a smaller speech model, or switch off talkgroups you don't need.", "/settings/speech"));
    }
    let instead = app.ai.standing_in().map_or_else(|| "Built-in rules read the calls.".to_string(), |name| format!("{name} has taken over."));
    if let Some(at) = down.get("ai") {
        out.push(Problem::new("ai", "warn", format!("The AI on {at} doesn't answer. {instead}"), start, "/settings/ai"));
    } else if let Some(why) = app.ai.trouble() {
        out.push(Problem::new("ai", "warn", format!("The AI isn't working: {why}. {instead}"), "Press Test in AI to see more.", "/settings/ai"));
    }
    for (id, why) in app.geo.trouble() {
        let name = match id.as_str() { "locationiq" => "LocationIQ", "google" => "Google", "census" => "The Census map service", "nominatim" => "OpenStreetMap's address search", other => other };
        let (text, fix) = if ["401", "403", "REQUEST_DENIED"].iter().any(|s| why.contains(s)) {
            (format!("{name} doesn't accept the key."), "Enter a working key, or remove it. Addresses are still found with the street data here.")
        } else if ["429", "OVER_QUERY_LIMIT"].iter().any(|s| why.contains(s)) {
            (format!("{name} has reached its limit."), "It works again when the limit resets. Addresses are still found with the street data here.")
        } else {
            (format!("{name} isn't working: {why}"), "Addresses are still found with the street data here.")
        };
        out.push(Problem::new(format!("map-{id}"), "warn", text, fix, "/settings/places"));
    }
    if let Some(why) = app.remote.trouble() {
        out.push(Problem::new("remote", "warn", format!("Scanner Map can't be reached from outside: {why}"), "It works as usual at home.", "/settings/access"));
    }
    for (i, why) in app.hub.discord_problems().into_iter().enumerate() {
        out.push(Problem::new(format!("discord-{i}"), "warn", format!("Discord: {why}"), "", "/settings/discord"));
    }
    for w in app.db.read_async(|c| crate::reception::weak(c, now_ms())).await? {
        out.push(Problem::new(format!("{SIGNAL}{}", w.system), "warn", w.text, "Check the antenna and its cable, move it higher or near a window, or adjust the recorder's gain.", "/settings/sources"));
    }
    for s in app.hub.source_states().iter().filter(|s| s.state == "error") {
        out.push(Problem::new(format!("source-{}", s.name), "error", format!("{}: {}", s.name, s.detail), "Check that the recorder is running.", "/settings/sources"));
    }
    out.extend(crate::recorders::problems(&app.recorders, &app.air.health()));
    out.extend(app.problems.lock().noted.values().cloned());
    if cfg.setup_complete && !cfg.has_site() {
        out.push(Problem::new("area", "warn", "No area is chosen, so addresses can't be placed.", "Choose your counties.", "/settings/area"));
    }
    if cfg.setup_complete && !any {
        out.push(Problem::new("empty", "info", "No calls have arrived yet.", "Connect a recorder.", "/settings/sources"));
    }
    Ok(out)
}

/// The host and port behind an address. Nothing for one we can't check.
fn place(url: &str) -> Option<(String, u16)> {
    let u = reqwest::Url::parse(url.trim()).ok()?;
    Some((u.host_str()?.trim_matches(['[', ']']).to_string(), u.port_or_known_default()?))
}
async fn answers((host, port): &(String, u16)) -> bool {
    tokio::time::timeout(Duration::from_secs(5), tokio::net::TcpStream::connect((host.as_str(), *port))).await.is_ok_and(|r| r.is_ok())
}

/// Knocks on the computers doing the speech and AI work, so an outage shows before a call needs them.
async fn knock(app: &App) {
    let cfg = app.cfg.get();
    let speech = matches!(cfg.speech.provider.as_str(), "openai" | "whisper_server" | "icad").then(|| place(&cfg.speech.url)).flatten();
    let ai = (matches!(cfg.ai.provider.as_str(), "ollama" | "openai") && !cfg.ai.paused).then(|| place(&cfg.ai.url)).flatten();
    let check = async |at: Option<(String, u16)>| match at { Some(a) if !answers(&a).await => Some(a.0), _ => None };
    let (speech, ai) = tokio::join!(check(speech), check(ai));
    for (what, now) in [("speech", speech), ("ai", ai)] {
        let back = {
            let mut b = app.problems.lock();
            match now {
                Some(host) => { b.down.insert(what, host); false }
                None => b.down.remove(what).is_some(),
            }
        };
        // What failed while it was away says nothing any more.
        if back {
            if what == "ai" { app.ai.fresh_start() } else { app.speech.fresh_start() }
        }
    }
}

/// Someone who pauses the AI or switches it off knows it isn't back.
fn worth_telling(key: &str, ai: &sm_core::config::Ai) -> bool {
    if quiet(key) {
        return false;
    }
    key != "ai" || !(ai.paused || ai.provider == "none")
}

async fn look(app: &App) -> Result<()> {
    knock(app).await;
    let (tell, over, changed) = app.problems.update(find(app).await?, now_ms());
    for p in &tell {
        tracing::warn!("Needs attention: {}", p.text);
    }
    for (_, text) in &over {
        tracing::info!("Working again: {text}");
    }
    if (!tell.is_empty() || !over.is_empty()) && let Err(e) = app.problems.save(&file(app)) {
        tracing::warn!("Couldn't remember what was sent to phones: {e:#}");
    }
    if changed {
        app.bus.send(Event::StatusChanged);
    }
    if !app.cfg.get().notify.problems {
        return Ok(());
    }
    for p in tell.iter().filter(|p| !quiet(&p.key)) {
        crate::push::to_admins(app, "Scanner Map needs attention", format!("{} {}", p.text, p.fix).trim(), p.link, &p.key).await?;
    }
    let cfg = app.cfg.get();
    for (key, text) in over.iter().filter(|(k, _)| worth_telling(k, &cfg.ai)) {
        let (title, body) = match key.as_str() {
            "ai" => ("The AI is back", "It reads the calls again."),
            "speech" => ("Speech to text is back", "Calls are written down again."),
            _ => ("Working again", text.as_str()),
        };
        let body = if title == "Working again" { format!("This is over: {body}") } else { body.to_string() };
        crate::push::to_admins(app, title, &body, "/settings/health", key).await?;
    }
    Ok(())
}

fn file(app: &App) -> PathBuf {
    app.cfg.data_dir().join("told.json")
}

/// Looks again and again until the program ends.
pub fn start(app: App) {
    app.problems.load(&file(&app));
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            if let Err(e) = look(&app).await {
                tracing::warn!("Couldn't check for problems: {e:#}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(key: &str, text: &str) -> Problem {
        Problem::new(key, "warn", text, "", "/")
    }

    #[test]
    fn a_hiccup_is_quiet_and_an_outage_is_told_once_and_ended_once() {
        let b = Board::default();
        let s = 1000;
        assert!(b.update(vec![p("ai", "a")], 0).0.is_empty());
        assert!(b.shown(30 * s).is_empty());
        assert_eq!(b.shown(60 * s).len(), 1);
        let (tell, over, _) = b.update(vec![p("ai", "b")], 200 * s);
        assert_eq!((tell.len(), over.len(), tell[0].since), (1, 0, 0));
        assert!(b.update(vec![p("ai", "c")], 230 * s).0.is_empty(), "only once");
        assert!(b.update(vec![], 260 * s).1.is_empty(), "it may be a flicker");
        assert_eq!(b.update(vec![], 390 * s).1, [("ai".to_string(), "b".to_string())], "says when it's over");
        // It comes back soon after: shown, but no second alert within the hour.
        b.update(vec![p("ai", "a")], 420 * s);
        assert!(b.update(vec![p("ai", "a")], 720 * s).0.is_empty());
        b.update(vec![], 750 * s);
        assert!(b.update(vec![], 900 * s).1.is_empty(), "nothing told, nothing to end");
        b.update(vec![p("ai", "a")], 5000 * s);
        assert_eq!(b.update(vec![p("ai", "a")], 5300 * s).0.len(), 1);
    }

    #[test]
    fn pausing_the_ai_is_not_news() {
        let on = sm_core::config::Ai { provider: "openai".into(), ..Default::default() };
        assert!(worth_telling("ai", &on));
        assert!(!worth_telling("ai", &sm_core::config::Ai { paused: true, ..on.clone() }));
        assert!(!worth_telling("ai", &sm_core::config::Ai { provider: "none".into(), ..on }));
        assert!(!worth_telling("signal-1", &sm_core::config::Ai::default()));
        assert!(worth_telling("speech", &sm_core::config::Ai { paused: true, ..Default::default() }));
    }

    #[test]
    fn a_restart_tells_nobody_twice() {
        let (dir, s) = (tempfile::tempdir().unwrap(), 1000);
        let file = dir.path().join("told.json");
        let b = Board::default();
        b.update(vec![p("ai", "a")], 0);
        assert_eq!(b.update(vec![p("ai", "a")], 200 * s).0.len(), 1);
        b.save(&file).unwrap();
        // Hours of the same outage, with a restart in between.
        let b = Board::default();
        b.load(&file);
        b.update(vec![], 5000 * s);
        for t in 1..200 {
            let (tell, over, _) = b.update(vec![p("ai", "a")], (5000 + t * 30) * s);
            assert!(tell.is_empty() && over.is_empty(), "{t}");
        }
        b.update(vec![], 20_000 * s);
        assert_eq!(b.update(vec![], 20_200 * s).1.len(), 1, "and it still says when it's over");
    }

    #[test]
    fn the_shown_list_changes_when_something_lasts() {
        let b = Board::default();
        assert!(!b.update(vec![p("ai", "a")], 0).2);
        assert!(!b.update(vec![p("ai", "a")], 30_000).2);
        assert!(b.update(vec![p("ai", "a")], 60_000).2);
        assert!(!b.update(vec![p("ai", "a")], 90_000).2);
        assert!(b.update(vec![], 120_000).2);
    }

    #[tokio::test]
    async fn finds_out_who_answers() {
        assert_eq!(place("http://10.0.0.5:8178/key/inference"), Some(("10.0.0.5".into(), 8178)));
        assert_eq!(place("https://api.example.com/v1"), Some(("api.example.com".into(), 443)));
        assert_eq!(place(""), None);
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = ("127.0.0.1".to_string(), l.local_addr().unwrap().port());
        assert!(answers(&at).await);
        drop(l);
        assert!(!answers(&at).await);
    }
}
