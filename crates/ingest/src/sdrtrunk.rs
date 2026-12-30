//! A live link to SDRTrunk 2 with its web server on: calls as they end, what is on the air and how its tuners are.
//! SDRTrunk only records what it is told to, so a call without a recording is put together from its live sound.

use crate::lenient::{audio_mime, integer, number, text};
use crate::line::{self, Ear, base_url};
use crate::{Arrival, SourceState, SourceStatus, record, working};
use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt, stream};
use serde_json::{Value, json};
use sm_core::air::{Air, Level, OnAir, Part, RecorderHealth, Trouble, VOICE_RATE, Voice};
use sm_core::config::TrpSource;
use sm_core::{CallSource, IncomingCall, SourceKind, now_ms};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const NAME: &str = "SDRTrunk";
const PING_EVERY: Duration = Duration::from_secs(30);
const SILENCE_LIMIT: Duration = Duration::from_secs(100);
const MAX_WAIT: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// How long a finished call waits for the end of its sound, and for the number its recording is asked for with.
const SETTLE: Duration = Duration::from_secs(3);
const AT_ONCE: usize = 4;
const MOST_TRIES: u32 = 3;
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
const REMEMBERED: usize = 5000;
const FIRST_CATCH_UP_MS: i64 = 15 * 60_000;
const CATCH_UP_MS: i64 = 6 * 3_600_000;
const PAGE: usize = 500;
const MOST_PAGES: usize = 10;
/// Nobody talks for longer without a break; a call whose end never came must not fill the memory.
const MOST_SAMPLES: usize = VOICE_RATE as usize * 60 * 30;
const CALLS: i64 = 1;
const SOUND: i64 = 2;
/// Version, kind, two spare bytes, subscription, call and place in it.
const FRAME_HEAD: usize = 20;
const FRAME_SOUND: [u8; 2] = [1, 2];

pub fn run_sdrtrunk(src: TrpSource, air: Arc<Air>, tx: mpsc::Sender<Arrival>, status: impl Fn(SourceStatus) + Send + Sync + 'static) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut link = match Link::new(&src, air) {
            Ok(l) => l,
            Err(e) => {
                status(SourceStatus { state: SourceState::Error, detail: format!("{e:#}"), last_call_at: None });
                return;
            }
        };
        let (jobs, queue) = mpsc::channel::<Job>(REMEMBERED);
        let web = link.web.clone();
        // Recordings are fetched a few at a time and handed on in order.
        let deliver = async move {
            let queue = stream::unfold(queue, |mut q| async { q.recv().await.map(|j| (j, q)) });
            let mut calls = std::pin::pin!(queue.map(|j| web.call(j)).buffered(AT_ONCE));
            while let Some(call) = calls.next().await {
                let Some(call) = call else { continue };
                if !hand_over(call, &tx).await {
                    return;
                }
            }
        };
        let listen = async move {
            let mut failures = 0u32;
            loop {
                let connected = Instant::now();
                let error = match link.listen(&jobs, &status).await {
                    Ok(()) => return,
                    Err(e) => e,
                };
                link.air.gone(&link.name);
                failures = if connected.elapsed() > Duration::from_secs(60) { 1 } else { failures + 1 };
                let wait = Duration::from_secs(1 << failures.min(6)).min(MAX_WAIT);
                tracing::info!("SDRTrunk link: {error:#}; trying again in {} s", wait.as_secs());
                status(SourceStatus { state: SourceState::Error, detail: format!("{error:#}. Trying again."), last_call_at: link.last_call });
                tokio::time::sleep(wait).await;
            }
        };
        tokio::select! { () = deliver => {}, () = listen => {} }
    })
}

/// False when nobody wants calls any more. One that couldn't be stored comes again later.
async fn hand_over(call: IncomingCall, tx: &mpsc::Sender<Arrival>) -> bool {
    let (arrival, answer) = Arrival::new(call.clone());
    if tx.send(arrival).await.is_err() {
        return false;
    }
    let tx = tx.clone();
    tokio::spawn(async move {
        let mut answer = answer;
        for n in 1..=MOST_TRIES {
            if !matches!(answer.await, Ok(false)) {
                return;
            }
            tokio::time::sleep(AGAIN * n).await;
            let (arrival, next) = Arrival::new(call.clone());
            if tx.send(arrival).await.is_err() {
                return;
            }
            answer = next;
        }
    });
    true
}

/// A finished call on its way out.
struct Job {
    view: Value,
    talkers: Vec<CallSource>,
    heard: Vec<i16>,
}

/// A call from its start until it is handed on.
struct Talk {
    view: Value,
    talkers: Vec<CallSource>,
    ear: Option<Ear>,
    heard: Vec<i16>,
    sound_over: bool,
    ended: Option<Instant>,
}
impl Talk {
    fn new(view: Value) -> Self {
        let mut t = Self { view: Value::Null, talkers: vec![], ear: None, heard: vec![], sound_over: false, ended: None };
        t.update(view);
        t
    }
    fn update(&mut self, mut view: Value) {
        // Its number may have come on its own before.
        if view["id"].is_null() {
            view["id"] = self.view["id"].clone();
        }
        self.view = view;
        if let Some(s) = talker(&self.view)
            && self.talkers.last().is_none_or(|l| l.radio_id != s.radio_id)
        {
            let pos_ms = if self.talkers.is_empty() { 0 } else { (self.heard.len() as i64 * 1000 / i64::from(VOICE_RATE)).max(0) };
            self.talkers.push(CallSource { pos_ms, ..s });
        }
    }
    fn ready(&self) -> bool {
        self.ended.is_some_and(|at| at.elapsed() > SETTLE || (self.sound_over && (!playable(&self.view) || !self.view["id"].is_null())))
    }
}

fn playable(view: &Value) -> bool {
    view["audioAvailable"] == true
}
fn talker(view: &Value) -> Option<CallSource> {
    let radio_id = integer(view.pointer("/from/value")).filter(|r| *r > 0)?;
    Some(CallSource { radio_id, alias: text(view.pointer("/from/alias")).or_else(|| text(view.get("talkerAlias"))), ..Default::default() })
}
fn system(view: &Value) -> String {
    text(view.get("system")).unwrap_or_else(|| NAME.into())
}
/// The talkgroup, unless it is a call between two radios, encrypted, or another copy of a call.
fn talkgroup(view: &Value) -> Option<i64> {
    if view["encrypted"] == true || view["duplicate"] == true || matches!(view["type"].as_str(), Some("PRIVATE" | "TELEPHONE")) || view.pointer("/to/form").is_some_and(|f| f == "RADIO") {
        return None;
    }
    integer(view.pointer("/to/value")).filter(|t| *t > 0)
}

fn to_call(view: &Value, talkers: Vec<CallSource>) -> Option<IncomingCall> {
    let tgid = talkgroup(view)?;
    let patched: Value = view["patchedTalkgroups"].as_array().into_iter().flatten().map(|p| p["value"].clone()).collect();
    Some(IncomingCall {
        kind: SourceKind::Sdrtrunk,
        system_key: system(view),
        system_name: system(view),
        tgid,
        tg_label: text(view.pointer("/to/alias")),
        site: text(view.get("site")),
        started_at: integer(view.get("startMs")).filter(|t| *t > 0)?,
        duration_ms: integer(view.get("durationMs")).filter(|d| *d > 0),
        freq_hz: integer(view.get("frequency")).filter(|f| *f > 0),
        patches: record::patches(Some(&patched), tgid),
        sources: if talkers.is_empty() { talker(view).into_iter().collect() } else { talkers },
        ..Default::default()
    })
}

struct Link {
    /// As the settings have its address.
    name: String,
    air: Arc<Air>,
    web: Web,
    talks: HashMap<i64, Talk>,
    systems: BTreeSet<String>,
    seen: HashSet<String>,
    order: VecDeque<String>,
    last_call: Option<i64>,
    /// When the link last worked. What came before that isn't missing.
    alive: Option<i64>,
    run: u64,
    /// What it doesn't let us do.
    refused: Option<String>,
}

impl Link {
    fn new(src: &TrpSource, air: Arc<Air>) -> Result<Self> {
        let web = Web::new(src)?;
        Ok(Self { name: src.url.clone(), air, web, talks: HashMap::new(), systems: BTreeSet::new(), seen: HashSet::new(), order: VecDeque::new(), last_call: None, alive: None, run: 0, refused: None })
    }

    /// One connection, until it breaks. Ok only when nobody wants calls any more.
    async fn listen(&mut self, jobs: &mpsc::Sender<Job>, status: &impl Fn(SourceStatus)) -> Result<()> {
        status(SourceStatus { state: SourceState::Waiting, detail: "Connecting".into(), last_call_at: self.last_call });
        self.web.check().await?;
        let (mut write, mut read) = line::connect(&self.web.base, "/api/v1/ws", &self.web.token, NAME).await?.split();
        self.talks.clear();
        self.run = self.air.run();
        self.refused = None;
        for m in [json!({"op": "subscribe", "sub": CALLS, "topic": "calls", "params": {"progressIntervalMs": 0}}), json!({"op": "subscribe", "sub": SOUND, "topic": "audio.live"})] {
            write.send(Message::Text(m.to_string().into())).await.map_err(|e| line::explain(e, NAME))?;
        }
        if !self.catch_up(jobs).await {
            return Ok(());
        }
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut look = tokio::time::interval(LOOK_EVERY);
        let (mut heard, mut said) = (Instant::now(), None);
        loop {
            tokio::select! {
                message = read.next() => {
                    heard = Instant::now();
                    self.alive = Some(now_ms());
                    match message.context("The connection was closed")?.map_err(|e| line::explain(e, NAME))? {
                        Message::Text(t) => if let Ok(v) = serde_json::from_str::<Value>(&t) { self.take(&v)?; },
                        Message::Binary(b) => self.hear(&b),
                        Message::Close(_) => bail!("SDRTrunk closed the connection"),
                        _ => {}
                    }
                }
                _ = look.tick() => {
                    if !self.finish(jobs).await {
                        return Ok(());
                    }
                    let now = match &self.refused {
                        Some(why) => SourceStatus { state: SourceState::Error, detail: why.clone(), last_call_at: self.last_call },
                        None => working(self.last_call, "Connected to SDRTrunk"),
                    };
                    if said.as_ref() != Some(&now) {
                        status(now.clone());
                        said = Some(now);
                    }
                }
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE_LIMIT {
                        bail!("The connection went silent");
                    }
                    write.send(Message::Text(json!({"op": "ping"}).to_string().into())).await.map_err(|e| line::explain(e, NAME))?;
                    let (web, air, name) = (self.web.clone(), self.air.clone(), self.name.clone());
                    tokio::spawn(async move {
                        let (t, about) = tokio::join!(web.get("/tuners", &[]), web.get("/system", &[]));
                        // Not being allowed to see these is no fault.
                        let version = about.ok().and_then(|a| text(a.get("version"))).unwrap_or_default();
                        air.set_health(&name, RecorderHealth { program: "sdrtrunk".into(), version, ..tuners(&t.unwrap_or_default()) });
                    });
                }
            }
        }
    }

    fn take(&mut self, v: &Value) -> Result<()> {
        if v["op"] == "error" {
            let why = text(v.get("detail")).or_else(|| text(v.get("title"))).unwrap_or_default();
            let what = if v["sub"] == CALLS { "its calls" } else { "live audio" };
            self.refused = Some(if v["status"] == 403 { format!("This token may not use {what}. Give its account the role Listener") } else { format!("SDRTrunk refused {what}: {why}") });
            return Ok(());
        }
        let data = &v["data"];
        let key = integer(data.get("callKey")).or_else(|| integer(data.pointer("/call/callKey")));
        match data["type"].as_str().unwrap_or_default() {
            "call.snapshot" => for c in data["calls"].as_array().into_iter().flatten() {
                if let Some(key) = integer(c.get("callKey")) { self.update(key, c.clone()); }
            },
            "call.started" | "call.updated" => if let Some(key) = key { self.update(key, data["call"].clone()) },
            "call.ended" => if let Some(key) = key {
                self.update(key, data["call"].clone());
                if let Some(t) = self.talks.get_mut(&key) { t.ended = Some(Instant::now()); }
            },
            "call.stored" => if let Some(t) = key.and_then(|k| self.talks.get_mut(&k)) { t.view["id"] = data["id"].clone(); },
            "call.removed" => if let Some(key) = key { self.talks.remove(&key); },
            "audio.start" => if let Some(key) = key {
                if !self.talks.contains_key(&key) { self.update(key, data["call"].clone()); }
                if let Some(t) = self.talks.get_mut(&key) { t.ear = Ear::new(); }
            },
            "audio.end" => if let Some(t) = key.and_then(|k| self.talks.get_mut(&k)) { t.sound_over = true; },
            _ => return Ok(()),
        }
        self.show();
        Ok(())
    }

    fn update(&mut self, key: i64, view: Value) {
        self.systems.insert(system(&view));
        match self.talks.get_mut(&key) {
            Some(t) => t.update(view),
            None => { self.talks.insert(key, Talk::new(view)); }
        }
    }

    fn hear(&mut self, b: &[u8]) {
        if b.len() <= FRAME_HEAD || b[..2] != FRAME_SOUND {
            return;
        }
        let Ok(key) = b[8..16].try_into().map(i64::from_le_bytes) else { return };
        let Some(t) = self.talks.get_mut(&key) else { return };
        let mut samples = vec![];
        if t.ear.is_none() {
            t.ear = Ear::new();
        }
        if let Some(ear) = &mut t.ear {
            ear.hear(&b[FRAME_HEAD..], &mut samples);
        }
        if t.heard.len() < MOST_SAMPLES {
            t.heard.extend_from_slice(&samples);
        }
        if let Some(tgid) = talkgroup(&t.view).filter(|_| *self.air.listeners().borrow() > 0) {
            self.air.say(Voice { key: format!("{}-{key}", self.run), system_key: system(&t.view), tgid, samples });
        }
    }

    fn show(&self) {
        let mut calls: Vec<OnAir> = self.talks.iter().filter(|(_, t)| t.ended.is_none()).filter_map(|(key, t)| {
            let v = &t.view;
            Some(OnAir {
                key: format!("{}-{key}", self.run),
                system_key: system(v),
                system_name: system(v),
                tgid: talkgroup(v)?,
                label: text(v.pointer("/to/alias")).unwrap_or_default(),
                started_at: integer(v.get("startMs"))?,
                freq_hz: integer(v.get("frequency")).filter(|f| *f > 0),
                site: text(v.get("site")),
                radio_id: t.talkers.last().map(|s| s.radio_id),
                speaker: t.talkers.last().and_then(|s| s.alias.clone()),
                ..Default::default()
            })
        }).collect();
        calls.sort_by(|a, b| (a.started_at, &a.key).cmp(&(b.started_at, &b.key)));
        self.air.set(&self.name, calls, self.systems.iter().cloned());
    }

    /// Hands on what is complete.
    async fn finish(&mut self, jobs: &mpsc::Sender<Job>) -> bool {
        let mut done: Vec<Talk> = self.talks.extract_if(|_, t| t.ready()).map(|(_, t)| t).collect();
        done.sort_by_key(|t| integer(t.view.get("startMs")));
        for t in done {
            if !self.queue(Job { view: t.view, talkers: t.talkers, heard: t.heard }, jobs).await {
                return false;
            }
        }
        true
    }

    async fn queue(&mut self, job: Job, jobs: &mpsc::Sender<Job>) -> bool {
        let Some(tgid) = talkgroup(&job.view) else { return true };
        // Its list of earlier calls doesn't say the call keys, so they can't tell whether we had one.
        let id = format!("{}-{tgid}-{}", system(&job.view), job.view["startMs"]);
        if !self.seen.insert(id.clone()) {
            return true;
        }
        self.order.push_back(id);
        if self.order.len() > REMEMBERED && let Some(oldest) = self.order.pop_front() {
            self.seen.remove(&oldest);
        }
        self.last_call = integer(job.view.get("startMs")).max(self.last_call);
        jobs.send(job).await.is_ok()
    }

    /// Recorded calls from before the link. The ones it didn't record are gone.
    async fn catch_up(&mut self, jobs: &mpsc::Sender<Job>) -> bool {
        let now = now_ms();
        let since = (self.alive.unwrap_or(now) - FIRST_CATCH_UP_MS).max(now - CATCH_UP_MS);
        let mut missed = vec![];
        let mut cursor: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let mut query = vec![("since", since.to_string()), ("limit", PAGE.to_string())];
            query.extend(cursor.take().map(|c| ("cursor", c)));
            let page = match self.web.get("/calls", &query).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::info!("SDRTrunk's earlier calls couldn't be read: {e:#}");
                    break;
                }
            };
            missed.extend(page["items"].as_array().cloned().unwrap_or_default());
            cursor = text(page.get("nextCursor"));
            if cursor.is_none() {
                break;
            }
        }
        // Newest first; the board wants them as they happened.
        for view in missed.into_iter().rev() {
            self.systems.insert(system(&view));
            if playable(&view) && !self.queue(Job { view, talkers: vec![], heard: vec![] }, jobs).await {
                return false;
            }
        }
        self.show();
        true
    }
}

fn tuners(v: &Value) -> RecorderHealth {
    let list = v.as_array().or_else(|| v["items"].as_array()).or_else(|| v["tuners"].as_array()).cloned().unwrap_or_default();
    let mut health = RecorderHealth::default();
    for t in list {
        let status = t["status"].as_str().unwrap_or_default();
        // Switched off or unplugged on purpose.
        if matches!(status, "DISABLED" | "REMOVED") {
            continue;
        }
        let name = text(t.get("name")).unwrap_or_else(|| "Tuner".into());
        let ok = status != "ERROR";
        let mhz = |k: &str| number(t.get(k)).filter(|h| *h > 0.0).map(|h| (h / 1e4).round() / 100.0);
        if !ok {
            let why = text(t.get("error")).map(|e| format!(": {e}")).unwrap_or_default();
            health.troubles.push(Trouble { key: format!("tuner-{}", text(t.get("key")).unwrap_or_default()), level: Level::Error, text: format!("The tuner {name} isn't working{why}."), fix: "Unplug it and plug it back in, or try another USB port.".into() });
        }
        let detail = [mhz("frequency").map(|m| format!("around {m} MHz")), mhz("sampleRate").map(|m| format!("{m} MHz wide"))].into_iter().flatten().collect::<Vec<_>>().join(", ");
        health.receivers.push(Part { name, ok, detail: if ok { detail } else { "Not working".into() } });
    }
    health
}

/// Tries an address and token before they are saved.
pub async fn try_sdrtrunk(src: &TrpSource) -> Result<String> {
    let web = Web::new(src)?;
    web.check().await?;
    let version = web.get("/system", &[]).await.ok().and_then(|v| text(v.get("version")));
    Ok(format!("Connected to SDRTrunk{}.", version.map(|v| format!(", version {v}")).unwrap_or_default()))
}

const RECORDING_AGAIN: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)];

#[derive(Clone)]
struct Web {
    http: reqwest::Client,
    base: String,
    token: String,
}
impl Web {
    fn new(src: &TrpSource) -> Result<Self> {
        let base = base_url(&src.url, NAME, "http://192.168.1.20:8080")?.as_str().trim_end_matches('/').to_string();
        let http = reqwest::Client::builder().user_agent("scanner-map").connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).build()?;
        Ok(Self { http, base, token: src.token.trim().to_string() })
    }

    /// Whether we are let in, and if not, what to do about it.
    async fn check(&self) -> Result<()> {
        let mut request = self.http.get(format!("{}/api/v1/calls?limit=1", self.base));
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        let r = request.send().await.map_err(|_| anyhow!("Couldn't reach SDRTrunk. Check that it is running with its web server on, and that the address is right"))?;
        let status = r.status().as_u16();
        let told: Value = r.json().await.unwrap_or_default();
        match status {
            200 if told["items"].is_array() => Ok(()),
            401 => bail!("SDRTrunk wants a token. Make one under Web Accounts in its settings and enter it here"),
            403 if told.to_string().to_lowercase().contains("password") => bail!("SDRTrunk knows this token, but its account still has the temporary password. Sign in once on SDRTrunk's web page with that account and choose a new password"),
            403 => bail!("SDRTrunk knows this token, but its account may not see calls. Give it the role Listener"),
            _ => bail!("Something answered at this address, but it isn't SDRTrunk 2 with its web server on"),
        }
    }

    async fn ask(&self, path: &str, query: &[(&str, String)]) -> Result<reqwest::Response> {
        let mut request = self.http.get(format!("{}/api/v1{path}", self.base)).query(query);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        Ok(request.send().await.map_err(reqwest::Error::without_url)?.error_for_status().map_err(reqwest::Error::without_url)?)
    }
    async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value> {
        Ok(self.ask(path, query).await?.json().await?)
    }
    async fn recording(&self, id: i64) -> Result<Bytes> {
        let b = self.ask(&format!("/calls/{id}/audio"), &[]).await?.bytes().await?;
        if b.is_empty() { Err(anyhow!("it is empty")) } else { Ok(b) }
    }

    /// None when there is nothing in it for us.
    async fn call(&self, job: Job) -> Option<IncomingCall> {
        /// Shorter is a click.
        const LEAST: usize = VOICE_RATE as usize / 5;
        let mut call = to_call(&job.view, job.talkers)?;
        if let Some(id) = integer(job.view.get("id")).filter(|_| playable(&job.view)) {
            let mut got = self.recording(id).await;
            // SDRTrunk may still be writing it.
            for wait in RECORDING_AGAIN {
                if got.is_ok() {
                    break;
                }
                tokio::time::sleep(wait).await;
                got = self.recording(id).await;
            }
            match got {
                Ok(b) => {
                    call.audio_mime = audio_mime(&b, "", "audio/mpeg");
                    call.audio = b;
                    return Some(call);
                }
                Err(e) => tracing::info!("a recording couldn't be fetched from SDRTrunk, so its live sound is used: {e:#}"),
            }
        }
        if job.heard.len() < LEAST {
            return None;
        }
        call.duration_ms = Some(job.heard.len() as i64 * 1000 / i64::from(VOICE_RATE));
        let samples = job.heard.iter().map(|s| f32::from(*s) / 32768.0).collect();
        call.audio = sm_audio::to_wav(&sm_audio::Pcm { samples, rate: VOICE_RATE }).into();
        call.audio_mime = "audio/wav".into();
        Some(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn view(key: i64, extra: Value) -> Value {
        let mut v = json!({"id": null, "callKey": key, "state": "ACTIVE", "type": "GROUP", "startMs": now_ms() - 5000 + key, "durationMs": 2000, "system": "Example County", "site": "North",
            "frequency": 771_731_250, "to": {"value": 101, "form": "TALKGROUP", "alias": "Fire Dispatch"}, "from": {"value": 7001, "form": "RADIO"}, "patchedTalkgroups": [], "encrypted": false, "duplicate": false, "recording": "NONE", "audioAvailable": false});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    }
    fn calls(data: Value) -> Message {
        Message::Text(json!({"op": "data", "sub": 1, "topic": "calls", "seq": 0, "data": data}).to_string().into())
    }
    fn sound(key: i64, packets: usize) -> Vec<Message> {
        let mut encoder = opus2::Encoder::new(8000, opus2::Channels::Mono, opus2::Application::Voip).unwrap();
        (0..packets).map(|n| {
            let packet = encoder.encode_vec(&[900i16; 160], 400).unwrap();
            Message::Binary([&[1u8, 2, 0, 0][..], &2i32.to_le_bytes(), &key.to_le_bytes(), &(n as i32).to_le_bytes(), &packet].concat().into())
        }).collect()
    }

    /// Plays SDRTrunk's web server: the live line gets `messages`, the rest is answered like the real one.
    async fn program(messages: Vec<Message>, earlier: Value) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (messages, earlier) = (messages.clone(), earlier.clone());
                tokio::spawn(async move {
                    let mut buf = [0; 4096];
                    let n = socket.peek(&mut buf).await.unwrap();
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let allowed = head.to_lowercase().contains("authorization: bearer secret");
                    if allowed && head.starts_with("GET /api/v1/ws") {
                        let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                        for topic in ["calls", "audio.live"] {
                            assert!(ws.next().await.unwrap().unwrap().to_text().unwrap().contains(topic));
                        }
                        for m in messages {
                            ws.send(m).await.unwrap();
                        }
                        while ws.next().await.is_some() {}
                        return;
                    }
                    let _ = socket.read(&mut buf).await;
                    let body = if !allowed { None } else if head.starts_with("GET /api/v1/calls/55/audio") { Some("ID3\u{4}song".to_string()) } else if head.starts_with("GET /api/v1/calls?") { Some(earlier.to_string()) }
                        else if head.starts_with("GET /api/v1/tuners") { Some(json!([{"key": "a", "name": "RTL", "status": "ERROR", "error": "USB"}]).to_string()) } else { None };
                    let reply = body.map_or("HTTP/1.1 401 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(), |b| format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()));
                    let _ = socket.write_all(reply.as_bytes()).await;
                });
            }
        });
        address
    }

    async fn next(rx: &mut mpsc::Receiver<Arrival>) -> IncomingCall {
        let a = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.expect("a call").unwrap();
        a.kept.send(true).unwrap();
        a.call
    }

    #[tokio::test]
    async fn a_call_comes_as_its_recording_or_put_together_from_live_sound() {
        let mut messages = vec![calls(json!({"type": "call.snapshot", "calls": []})), calls(json!({"type": "call.started", "call": view(1, json!({}))}))];
        messages.extend(sound(1, 50));
        messages.push(calls(json!({"type": "call.updated", "call": view(1, json!({"from": {"value": 7002, "alias": "E12"}, "patchedTalkgroups": [{"value": 102}]}))})));
        messages.extend(sound(1, 50));
        messages.push(calls(json!({"type": "call.ended", "call": view(1, json!({"state": "COMPLETE", "from": {"value": 7002, "alias": "E12"}, "patchedTalkgroups": [{"value": 102}]}))})));
        messages.push(calls(json!({"type": "audio.end", "callKey": 1})));
        // Recorded: its number comes on its own.
        messages.push(calls(json!({"type": "call.ended", "call": view(2, json!({"audioAvailable": true}))})));
        messages.push(calls(json!({"type": "audio.end", "callKey": 2})));
        messages.push(calls(json!({"type": "call.stored", "callKey": 2, "id": 55})));
        for skipped in [json!({"encrypted": true}), json!({"type": "PRIVATE"}), json!({"duplicate": true})] {
            messages.push(calls(json!({"type": "call.ended", "call": view(3, skipped)})));
        }
        messages.push(calls(json!({"type": "call.started", "call": view(4, json!({}))})));
        let earlier = json!({"items": [view(2, json!({"startMs": now_ms() - 60_000, "id": 55, "audioAvailable": true}))], "nextCursor": null});
        let url = program(messages, earlier).await;
        let air = Arc::new(Air::default());
        let (tx, mut rx) = mpsc::channel(16);
        let job = run_sdrtrunk(TrpSource { enabled: true, url: url.clone(), token: "secret".into() }, air.clone(), tx, |_| {});
        let c = next(&mut rx).await;
        assert_eq!((c.kind, c.audio_mime.as_str(), &c.audio[..3]), (SourceKind::Sdrtrunk, "audio/mpeg", &b"ID3"[..]), "from before");
        let c = next(&mut rx).await;
        assert_eq!((c.system_key.as_str(), c.tgid, c.tg_label.as_deref(), c.duration_ms, c.patches), ("Example County", 101, Some("Fire Dispatch"), Some(2000), vec![102]));
        assert_eq!(c.sources.iter().map(|s| (s.radio_id, s.pos_ms, s.alias.as_deref())).collect::<Vec<_>>(), [(7001, 0, None), (7002, 1000, Some("E12"))]);
        assert_eq!((c.audio_mime.as_str(), c.audio.len()), ("audio/wav", 44 + 32_000));
        assert_eq!(next(&mut rx).await.audio_mime, "audio/mpeg");
        assert!(tokio::time::timeout(Duration::from_secs(4), rx.recv()).await.is_err(), "nothing more");
        let (on, systems) = air.now();
        assert_eq!((on.len(), on[0].label.as_str(), systems.len()), (1, "Fire Dispatch", 1), "only the one still going");
        assert!(air.health()[0].1.troubles[0].text.contains("RTL isn't working: USB"));
        job.abort();
    }

    #[tokio::test]
    async fn a_call_we_had_does_not_come_again_after_a_lost_line() {
        let mut link = Link::new(&TrpSource { enabled: true, url: "http://pc:1".into(), token: String::new() }, Arc::default()).unwrap();
        let (jobs, mut got) = mpsc::channel(4);
        for v in [view(9, json!({"startMs": 5000})), view(0, json!({"startMs": 5000})), view(0, json!({"startMs": 9000}))] {
            assert!(link.queue(Job { view: v, talkers: vec![], heard: vec![] }, &jobs).await);
        }
        assert_eq!([got.recv().await.unwrap().view["startMs"].clone(), got.recv().await.unwrap().view["startMs"].clone()], [json!(5000), json!(9000)]);
        assert!(got.try_recv().is_err());
    }

    #[tokio::test]
    async fn live_sound_goes_to_whoever_listens() {
        let mut messages = vec![calls(json!({"type": "call.started", "call": view(1, json!({}))}))];
        messages.extend(sound(1, 5));
        let url = program(messages, json!({"items": []})).await;
        let air = Arc::new(Air::default());
        let mut ears = air.listen();
        let (tx, _rx) = mpsc::channel(16);
        let job = run_sdrtrunk(TrpSource { enabled: true, url, token: "secret".into() }, air.clone(), tx, |_| {});
        let v = tokio::time::timeout(Duration::from_secs(10), ears.voice.recv()).await.unwrap().unwrap();
        assert_eq!((v.tgid, v.samples.len(), v.system_key.as_str()), (101, 160, "Example County"));
        assert_eq!(air.now().0.first().map(|c| c.key.clone()), Some(v.key.clone()));
        job.abort();
    }

    #[tokio::test]
    async fn says_which_permission_is_missing() {
        let refused = Message::Text(json!({"op": "error", "sub": 2, "status": 403, "title": "Forbidden", "detail": "no"}).to_string().into());
        let url = program(vec![refused], json!({"items": []})).await;
        for (token, words) in [("secret", "Listener"), ("wrong", "wants a token")] {
            let (tx, _rx) = mpsc::channel(1);
            let (said_tx, mut said) = mpsc::unbounded_channel();
            let job = run_sdrtrunk(TrpSource { enabled: true, url: url.clone(), token: token.into() }, Arc::default(), tx, move |s| { let _ = said_tx.send(s); });
            let found = tokio::time::timeout(Duration::from_secs(10), async { loop { let s = said.recv().await.unwrap(); if s.state == SourceState::Error { return s.detail; } } }).await.unwrap();
            assert!(found.contains(words), "{found}");
            job.abort();
        }
    }
}
