//! A live link to Trunk Recorder Pro: calls as they end, with talkgroup and radio
//! names, and what is on the air. Reconnects by itself and picks up what it missed.

use crate::lenient::{audio_mime, integer, text};
use crate::talkgroups::{TalkgroupImport, TgRow};
use crate::line::{self, base_url};
use crate::trp_now::Now;
use crate::{Arrival, SourceState, SourceStatus, record, working};
use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt, stream};
use serde_json::Value;
use sm_core::air::Air;
use sm_core::config::TrpSource;
use sm_core::{IncomingCall, SourceKind, now_ms};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const NAME: &str = "Trunk Recorder Pro";
const PING_EVERY: Duration = Duration::from_secs(30);
const SILENCE_LIMIT: Duration = Duration::from_secs(100);
const MAX_WAIT: Duration = Duration::from_secs(60);
const AT_ONCE: usize = 4;
const REMEMBERED: usize = 5000;
/// A call that couldn't be fetched or stored is tried again this often, after this long and longer.
const MOST_TRIES: i64 = 3;
const AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });
const MAX_AUDIO_BYTES: usize = 64 * 1024 * 1024;
/// How far back to go on the first connection, and how much earlier than a break a call may have started.
const FIRST_CATCH_UP_MS: i64 = 15 * 60_000;
/// After a break, everything missed since then, up to this long.
const CATCH_UP_MS: i64 = 6 * 3_600_000;
/// When the recorder makes transcripts itself, how long a call waits for its own.
const TRANSCRIPT_WAIT: Duration = Duration::from_secs(12);

pub fn run_trp(src: TrpSource, air: Arc<Air>, tx: mpsc::Sender<Arrival>, tg: mpsc::Sender<TalkgroupImport>, status: impl Fn(SourceStatus) + Send + 'static) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut link = match Link::new(&src, air.clone(), tg) {
            Ok(l) => l,
            Err(e) => {
                status(SourceStatus { state: SourceState::Error, detail: format!("{e:#}"), last_call_at: None });
                return;
            }
        };
        let (jobs, queue) = mpsc::channel::<Value>(REMEMBERED);
        let (fetcher, later) = (link.fetcher.clone(), Later { jobs: jobs.clone(), forget: link.forget.clone() });
        // Calls are fetched a few at a time and handed on in order.
        let deliver = async move {
            let queue = stream::unfold(queue, |mut q| async { q.recv().await.map(|e| (e, q)) });
            let mut calls = std::pin::pin!(queue.map(|entry| async { (fetcher.call(&entry).await, entry) }).buffered(AT_ONCE));
            while let Some((call, entry)) = calls.next().await {
                let call = match call {
                    Ok(Some(c)) => c,
                    Ok(None) => continue,
                    Err(e) => {
                        tracing::warn!("a call's audio couldn't be fetched from Trunk Recorder Pro: {e:#}");
                        tokio::spawn(later.clone().again(entry));
                        continue;
                    }
                };
                let (arrival, answer) = Arrival::new(call);
                if tx.send(arrival).await.is_err() {
                    return;
                }
                let later = later.clone();
                tokio::spawn(async move {
                    if let Ok(false) = answer.await {
                        later.again(entry).await;
                    }
                });
            }
        };
        // Reports go through a channel, so `status` itself is only used from one place.
        let (say, mut said) = mpsc::unbounded_channel::<SourceStatus>();
        let report = async move {
            let mut last = None;
            while let Some(s) = said.recv().await {
                if last.as_ref() != Some(&s) {
                    status(s.clone());
                    last = Some(s);
                }
            }
        };
        let listen = async move {
            let mut failures = 0u32;
            loop {
                let connected = Instant::now();
                let error = match link.listen(&jobs, &say).await {
                    Ok(()) => return,
                    Err(e) => e,
                };
                link.air.gone(&link.name);
                failures = if connected.elapsed() > Duration::from_secs(60) { 1 } else { failures + 1 };
                let wait = Duration::from_secs(1 << failures.min(6)).min(MAX_WAIT);
                tracing::info!("Trunk Recorder Pro link: {error:#}; trying again in {} s", wait.as_secs());
                let _ = say.send(SourceStatus { state: SourceState::Error, detail: format!("{error:#}. Trying again."), last_call_at: link.last_call });
                tokio::time::sleep(wait).await;
            }
        };
        // Both end together when this task is stopped or nobody wants calls any more.
        tokio::select! { () = deliver => {}, () = listen => {}, () = report => {} }
    })
}

/// Calls that didn't make it get another chance.
#[derive(Clone)]
struct Later {
    jobs: mpsc::Sender<Value>,
    forget: Arc<Mutex<Vec<String>>>,
}
impl Later {
    async fn again(self, mut entry: Value) {
        let tries = entry["tries"].as_i64().unwrap_or(0) + 1;
        if tries <= MOST_TRIES {
            entry["tries"] = tries.into();
            tokio::time::sleep(AGAIN * u32::try_from(tries).unwrap_or(1)).await;
            let _ = self.jobs.send(entry).await;
        } else if let Some(path) = text(entry.get("path")) {
            // The recorder's history may bring it back after the next break.
            self.forget.lock().unwrap_or_else(PoisonError::into_inner).push(path);
        }
    }
}

struct Link {
    /// As the settings have its address.
    name: String,
    air: Arc<Air>,
    base: String,
    token: String,
    tg: mpsc::Sender<TalkgroupImport>,
    fetcher: Fetcher,
    seen: HashSet<String>,
    order: VecDeque<String>,
    /// Seen, but never arrived.
    forget: Arc<Mutex<Vec<String>>>,
    last_call: Option<i64>,
    /// When the link last worked. What came before that isn't missing, it was here or was deleted.
    alive: Option<i64>,
}

impl Link {
    fn new(src: &TrpSource, air: Arc<Air>, tg: mpsc::Sender<TalkgroupImport>) -> Result<Self> {
        let base = base_url(&src.url, NAME, "http://192.168.1.20:3000")?.as_str().trim_end_matches('/').to_string();
        let token = src.token.trim().to_string();
        let http = reqwest::Client::builder().user_agent("scanner-map").connect_timeout(Duration::from_secs(10)).timeout(Duration::from_secs(60)).build()?;
        let fetcher = Fetcher { http, base: base.clone(), token: token.clone(), texts: Arc::default() };
        Ok(Self { name: src.url.clone(), air, base, token, tg, fetcher, seen: HashSet::new(), order: VecDeque::new(), forget: Arc::default(), last_call: None, alive: None })
    }

    /// One connection, until it breaks. Ok only when nobody wants calls any more.
    async fn listen(&mut self, jobs: &mpsc::Sender<Value>, say: &mpsc::UnboundedSender<SourceStatus>) -> Result<()> {
        let _ = say.send(SourceStatus { state: SourceState::Waiting, detail: "Connecting".into(), last_call_at: self.last_call });
        let (mut write, mut read) = line::connect(&self.base, "/api/ws", &self.token, NAME).await?.split();
        let mut now = Now::new(self.air.run());
        let mut listeners = self.air.listeners();
        let mut hearing = false;
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut heard = Instant::now();
        let mut version = String::new();
        loop {
            tokio::select! {
                message = read.next() => {
                    heard = Instant::now();
                    let message = message.context("The connection was closed")?.map_err(|e| line::explain(e, NAME))?;
                    // The history comes before the hello and still needs to know when the last link broke.
                    if !version.is_empty() {
                        self.alive = Some(now_ms());
                    }
                    match message {
                        Message::Text(t) => {
                            let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                            if v["type"] == "hello" {
                                version = text(v.get("version")).unwrap_or_default();
                                let _ = say.send(self.report(&version));
                                now.hello(&v);
                                self.look(&now);
                                hearing = *listeners.borrow_and_update() > 0;
                                if hearing {
                                    write.send(now.ask(true)).await.map_err(|e| line::explain(e, NAME))?;
                                }
                            } else if v["type"] == "status" {
                                now.status(&v);
                                self.air.set(&self.name, now.calls.clone(), now.systems.iter().cloned());
                            } else if !self.take(v, jobs).await? {
                                return Ok(());
                            } else if !version.is_empty() {
                                let _ = say.send(self.report(&version));
                            }
                        }
                        Message::Close(_) => bail!("Trunk Recorder Pro closed the connection"),
                        Message::Binary(b) => {
                            if let Some(voice) = now.voice(&b) {
                                self.air.say(voice);
                            }
                        }
                        _ => {}
                    }
                }
                Ok(()) = listeners.changed() => {
                    let wanted = *listeners.borrow_and_update() > 0;
                    if wanted != hearing && !version.is_empty() {
                        write.send(now.ask(wanted)).await.map_err(|e| line::explain(e, NAME))?;
                        hearing = wanted;
                    }
                }
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE_LIMIT {
                        bail!("The connection went silent");
                    }
                    write.send(Message::Ping(Bytes::new())).await.map_err(|e| line::explain(e, NAME))?;
                    if !version.is_empty() {
                        self.look(&now);
                        let _ = say.send(self.report(&version));
                    }
                }
            }
        }
    }

    /// Asks how its receivers are. A recorder without that door still tells the main things in its status.
    fn look(&self, now: &Now) {
        let (air, name, now, fetcher) = (self.air.clone(), self.name.clone(), now.health(), self.fetcher.clone());
        tokio::spawn(async move {
            let said = fetcher.problems().await.unwrap_or_default();
            air.set_health(&name, now.with(&said));
        });
    }

    fn report(&self, version: &str) -> SourceStatus {
        working(self.last_call, format!("Connected to Trunk Recorder Pro {version}"))
    }

    /// Handles one message. False when the receiving side is gone.
    async fn take(&mut self, v: Value, jobs: &mpsc::Sender<Value>) -> Result<bool> {
        let system = text(v.get("system")).unwrap_or_default();
        match v["type"].as_str().unwrap_or_default() {
            "concluded" => return Ok(self.queue(v["entry"].clone(), jobs).await),
            "history" => {
                let now = now_ms();
                let oldest = (self.alive.unwrap_or(now) - FIRST_CATCH_UP_MS).max(now - CATCH_UP_MS);
                // Newest first; the board wants them as they happened.
                for entry in v["entries"].as_array().into_iter().flatten().rev() {
                    if started(entry).is_some_and(|t| t >= oldest) && !self.queue(entry.clone(), jobs).await {
                        return Ok(false);
                    }
                }
            }
            "product" => self.fetcher.texts.add(&v),
            "talkgroups" => {
                let talkgroups = v["talkgroups"].as_array().into_iter().flatten().filter_map(|t| {
                    let id = integer(t.get("number")).filter(|n| *n > 0)?;
                    let get = |k| text(t.get(k)).unwrap_or_default();
                    let (label, name) = (get("alphaTag"), get("description"));
                    (!label.is_empty() || !name.is_empty()).then(|| TgRow::new(id, if label.is_empty() { &name } else { &label }, &name, &get("tag"), &get("category")))
                }).collect();
                return Ok(self.names(system, talkgroups, vec![]).await);
            }
            "unitNames" => {
                // A name may cover a pattern of ids; only plain ids are one radio.
                let radios = v["unitNames"].as_array().into_iter().flatten().filter_map(|u| Some((integer(u.get("unit"))?, text(u.get("name"))?))).collect();
                return Ok(self.names(system, vec![], radios).await);
            }
            "units" => return Ok(self.names(system, vec![], aliases(v["csv"].as_str().unwrap_or_default())).await),
            "unitAlias" => {
                let radios = integer(v.get("unit")).zip(text(v.get("alias"))).into_iter().collect();
                return Ok(self.names(system, vec![], radios).await);
            }
            _ => {}
        }
        Ok(true)
    }

    async fn names(&self, system: String, talkgroups: Vec<TgRow>, mut radios: Vec<(i64, String)>) -> bool {
        radios.retain(|(id, _)| *id > 0);
        if system.is_empty() || (talkgroups.is_empty() && radios.is_empty()) {
            return true;
        }
        self.tg.send(TalkgroupImport { system_key: system.clone(), system_name: system, talkgroups, radios }).await.is_ok()
    }

    async fn queue(&mut self, entry: Value, jobs: &mpsc::Sender<Value>) -> bool {
        let Some(path) = text(entry.get("path")) else { return true };
        for lost in self.forget.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
            self.seen.remove(&lost);
            self.order.retain(|p| *p != lost);
        }
        if !self.seen.insert(path.clone()) {
            return true;
        }
        self.order.push_back(path);
        if self.order.len() > REMEMBERED
            && let Some(oldest) = self.order.pop_front()
        {
            self.seen.remove(&oldest);
        }
        self.last_call = started(&entry).max(self.last_call);
        jobs.send(entry).await.is_ok()
    }
}

fn started(entry: &Value) -> Option<i64> {
    let r = entry.get("record")?;
    integer(r.get("start_time_ms")).or_else(|| integer(r.get("start_time")).map(|s| s * 1000))
}

/// Trunk Recorder's over-the-air list: id,alias,... without a header; the last line about a radio counts.
fn aliases(csv: &str) -> Vec<(i64, String)> {
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(csv.as_bytes());
    let newest: HashMap<i64, String> = reader.records().flatten().filter_map(|r| Some((r.get(0)?.trim().parse().ok()?, crate::lenient::filled(r.get(1)?)?))).collect();
    newest.into_iter().collect()
}

/// Transcripts made by the recorder's own plugins, which arrive after their call.
#[derive(Default)]
struct Texts {
    by_call: Mutex<HashMap<String, String>>,
    arrived: Notify,
    /// Seen at least one, so waiting for the next makes sense.
    expected: AtomicBool,
}

impl Texts {
    fn add(&self, product: &Value) {
        let (Some(id), Some(words)) = (text(product.get("transmission_id")), transcript(product)) else { return };
        self.expected.store(true, Ordering::Relaxed);
        let mut all = self.by_call.lock().unwrap_or_else(PoisonError::into_inner);
        // Unclaimed ones belong to calls long gone.
        if all.len() > 500 {
            all.clear();
        }
        all.insert(id, words);
        drop(all);
        self.arrived.notify_waiters();
    }

    async fn wait_for(&self, id: &str) -> Option<String> {
        if !self.expected.load(Ordering::Relaxed) {
            return None;
        }
        let look = async {
            loop {
                let mut arrived = std::pin::pin!(self.arrived.notified());
                // Listening before looking, so one arriving in between isn't missed.
                arrived.as_mut().enable();
                if let Some(t) = self.by_call.lock().unwrap_or_else(PoisonError::into_inner).remove(id) {
                    return t;
                }
                arrived.await;
            }
        };
        tokio::time::timeout(TRANSCRIPT_WAIT, look).await.ok()
    }
}

fn transcript(product: &Value) -> Option<String> {
    if product["kind"] == "transcript" { text(product.pointer("/data/text")) } else { None }
}

#[derive(Clone)]
struct Fetcher {
    http: reqwest::Client,
    base: String,
    token: String,
    texts: Arc<Texts>,
}

impl Fetcher {
    /// None when there is nothing in it for us; an error when it's worth another try.
    async fn call(&self, entry: &Value) -> Result<Option<IncomingCall>> {
        let (Some(path), Some(record)) = (text(entry.get("path")), entry.get("record")) else { return Ok(None) };
        let Some(mut call) = record::to_call(record, SourceKind::TrunkRecorderPro, Bytes::new(), String::new()) else { return Ok(None) };
        if record.get("short_name").and_then(Value::as_str).is_none_or(str::is_empty)
            && let Some(system) = path.split('/').next()
        {
            (call.system_key, call.system_name) = (system.into(), system.into());
        }
        if call.encrypted {
            return Ok(None);
        }
        let sent = entry["products"].as_array().into_iter().flatten().find_map(transcript);
        let id = text(record.get("transmission_id")).unwrap_or_default();
        let (audio, late) = tokio::join!(self.audio(&path), async { if sent.is_some() { None } else { self.texts.wait_for(&id).await } });
        let audio = audio?;
        call.audio_mime = audio_mime(&audio, "", "audio/wav");
        call.audio = audio;
        call.upstream_transcript = sent.or(late);
        Ok(Some(call))
    }

    async fn problems(&self) -> Result<Value> {
        let mut request = self.http.get(format!("{}/api/v1/problems", self.base));
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        Ok(request.send().await?.error_for_status()?.json().await?)
    }

    async fn audio(&self, path: &str) -> Result<Bytes> {
        let mut last = anyhow!("not found");
        for attempt in 0..3u32 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(u64::from(attempt) * 2)).await;
            }
            for ext in ["wav", "m4a"] {
                match self.get(path, ext).await {
                    Ok(Some(b)) => return Ok(b),
                    Ok(None) => {}
                    Err(e) => last = e,
                }
            }
        }
        Err(last)
    }

    /// None when there is no such file.
    async fn get(&self, path: &str, ext: &str) -> Result<Option<Bytes>> {
        let mut url = reqwest::Url::parse(&format!("{}/calls/", self.base))?;
        let parts: Vec<&str> = path.split('/').collect();
        if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
            bail!("the recorder named an impossible path");
        }
        // Adding part by part escapes what needs it.
        let (file, folders) = parts.split_last().context("no path")?;
        url.path_segments_mut().map_err(|()| anyhow!("bad address"))?.pop_if_empty().extend(folders).push(&format!("{file}.{ext}"));
        let mut request = self.http.get(url);
        if !self.token.is_empty() {
            request = request.bearer_auth(&self.token);
        }
        let response = request.send().await.map_err(reqwest::Error::without_url)?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            bail!("it answered {}", response.status());
        }
        if response.content_length().is_some_and(|n| n > MAX_AUDIO_BYTES as u64) {
            bail!("the recording is too large");
        }
        let bytes = response.bytes().await.map_err(reqwest::Error::without_url)?;
        Ok((!bytes.is_empty()).then_some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn entry(n: i64, extra: Value) -> Value {
        let at = now_ms() - 60_000 + n * 1000;
        let mut record = json!({"talkgroup": 101, "start_time": at / 1000, "start_time_ms": at, "short_name": "moco", "transmission_id": format!("t{n}"), "srcList": [{"src": 7, "pos": 0, "lat": 39.1, "lon": -77.0}]});
        record.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json!({"path": format!("moco/2026/a b-{n}"), "record": record})
    }

    /// Plays Trunk Recorder Pro: each connection gets its next list of messages and is then dropped.
    async fn recorder(connections: Vec<Vec<Value>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut connections = connections.into_iter();
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut peeked = [0; 2048];
                let n = socket.peek(&mut peeked).await.unwrap();
                let head = String::from_utf8_lossy(&peeked[..n]).into_owned();
                let allowed = head.to_lowercase().contains("authorization: bearer secret");
                if head.starts_with("GET /api/ws") && allowed {
                    let messages = connections.next().unwrap_or_default();
                    tokio::spawn(async move {
                        let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                        for m in messages {
                            ws.send(Message::Text(m.to_string().into())).await.unwrap();
                        }
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    });
                } else {
                    let _ = socket.read(&mut peeked).await;
                    let reply = if !allowed { "HTTP/1.1 401 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" } else if head.starts_with("GET /calls/moco/2026/a%20b-") && head.contains(".wav ") { "HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\nRIFFdata" } else { "HTTP/1.1 404 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" };
                    let _ = socket.write_all(reply.as_bytes()).await;
                }
            }
        });
        address
    }

    #[tokio::test]
    async fn catches_up_without_repeating() {
        let old = json!({"start_time": 1, "start_time_ms": 1000});
        let first = vec![
            json!({"type": "talkgroups", "system": "moco", "talkgroups": [{"number": 101, "alphaTag": "7A", "description": "Fire Dispatch", "tag": "Fire Dispatch", "category": "Fire"}]}),
            json!({"type": "units", "system": "moco", "csv": "7,OLD,ota,1\n7,E716,ota,2\n8,,x\n"}),
            json!({"type": "history", "entries": [entry(2, json!({})), entry(1, json!({})), entry(0, old)], "dropped": []}),
            json!({"type": "hello", "version": "1.0"}),
            json!({"type": "product", "kind": "transcript", "transmission_id": "t4", "data": {"text": "Engine 716"}}),
            json!({"type": "concluded", "entry": entry(3, json!({"encrypted": 1}))}),
            json!({"type": "concluded", "entry": entry(4, json!({"encrypted": 1, "decrypted": 1}))}),
        ];
        let hour_ago = now_ms() - 3_600_000;
        let before = entry(9, json!({"start_time": hour_ago / 1000, "start_time_ms": hour_ago}));
        let second = vec![json!({"type": "history", "entries": [entry(5, json!({})), entry(4, json!({})), entry(2, json!({})), before], "dropped": []}), json!({"type": "hello", "version": "1.0"}),
            json!({"type": "product", "kind": "transcript", "transmission_id": "t5", "data": {"text": "Copy"}})];
        let url = recorder(vec![first, second]).await;
        let (tx, mut rx) = mpsc::channel(16);
        let (tg_tx, mut tgs) = mpsc::channel(16);
        let job = run_trp(TrpSource { enabled: true, url, token: "secret".into() }, Arc::default(), tx, tg_tx, |_| {});
        let mut got = vec![];
        for _ in 0..4 {
            let Arrival { call, kept } = tokio::time::timeout(Duration::from_secs(30), rx.recv()).await.unwrap().unwrap();
            kept.send(true).unwrap();
            got.push(call);
        }
        assert!(got.windows(2).all(|w| w[0].started_at < w[1].started_at), "in order");
        assert!(got.iter().all(|c| c.audio.as_ref() == b"RIFFdata" && c.audio_mime == "audio/wav" && c.sources[0].lat == Some(39.1)));
        assert_eq!(got[2..].iter().map(|c| c.upstream_transcript.as_deref()).collect::<Vec<_>>(), [Some("Engine 716"), Some("Copy")]);
        assert!(tokio::time::timeout(Duration::from_millis(1500), rx.recv()).await.is_err(), "nothing twice, nothing old");
        assert_eq!(tgs.recv().await.unwrap().talkgroups[0].label, "7A");
        assert_eq!(tgs.recv().await.unwrap().radios, [(7, "E716".to_string())]);
        job.abort();
    }

    #[tokio::test]
    async fn what_was_not_stored_comes_again() {
        let url = recorder(vec![vec![json!({"type": "hello", "version": "1.0"}), json!({"type": "concluded", "entry": entry(1, json!({}))})]]).await;
        let (tx, mut rx) = mpsc::channel(16);
        let (tg, _tgs) = mpsc::channel(16);
        let job = run_trp(TrpSource { enabled: true, url, token: "secret".into() }, Arc::default(), tx, tg, |_| {});
        let mut times = vec![];
        for kept in [false, true] {
            let a = tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap();
            times.push(a.call.started_at);
            a.kept.send(kept).unwrap();
        }
        assert_eq!(times[0], times[1]);
        assert!(tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.is_err(), "once stored, that's it");
        job.abort();
    }

    #[tokio::test]
    async fn says_what_is_wrong() {
        let url = recorder(vec![]).await;
        let run = |url: String| async move {
            let (tx, _rx) = mpsc::channel(1);
            let (tg, _tgs) = mpsc::channel(1);
            let (said_tx, mut said) = mpsc::unbounded_channel();
            let job = run_trp(TrpSource { enabled: true, url, token: String::new() }, Arc::default(), tx, tg, move |s| { let _ = said_tx.send(s); });
            loop {
                let s = tokio::time::timeout(Duration::from_secs(10), said.recv()).await.unwrap().unwrap();
                if s.state == SourceState::Error {
                    job.abort();
                    return s.detail;
                }
            }
        };
        assert!(run(url).await.contains("token"));
        assert!(run("ftp://x".into()).await.contains("address isn't valid"));
        assert!(run("127.0.0.1:9".into()).await.contains("Check that it is running"));
        assert_eq!(base_url("wss://host:1/api/ws/", NAME, "").unwrap().as_str(), "https://host:1/");
    }
}
