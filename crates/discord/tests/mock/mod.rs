//! A stand-in for Discord: the web API with its rate limits, and the gateway. Nothing here leaves this computer.
#![allow(dead_code)]

use async_trait::async_trait;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sm_audio::Pcm;
use sm_core::{Bus, Call, ConfigStore, Db, config, db, now_ms};
use sm_storage::examples::{Fix, Fixed};
use sm_discord::{Discord, Host, Pace, Parts, Place, Voice};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub const TOKEN: &str = "test.token.of-nobody";
pub const GUILD: &str = "100000";
pub const ME: &str = "900001";
pub const APP: &str = "910001";
pub const PERSON: &str = "500001";

#[derive(Debug, Clone)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub auth: Option<String>,
    pub body: Value,
    pub files: usize,
    pub status: u16,
    pub at: Instant,
}
impl Req {
    pub fn is(&self, method: &str, path: &str) -> bool {
        self.method == method && self.path == path
    }
}
pub enum Do {
    Say(Value),
    Close(u16),
    /// The line goes dead: nothing is answered any more.
    Freeze,
}
#[derive(Default)]
pub struct Rules {
    /// Answered instead of the real thing: (method, start of the path, status, body), used once each.
    pub once: VecDeque<(String, String, u16, Value)>,
    pub down: bool,
    pub no_guild: bool,
    /// It's in another server as well.
    pub two_guilds: bool,
    pub rights: u64,
    pub hidden: Vec<String>,
}
pub struct Mock {
    pub url: Mutex<String>,
    pub log: Mutex<Vec<Req>>,
    pub channels: Mutex<Vec<Value>>,
    pub messages: Mutex<HashMap<String, Value>>,
    pub rules: Mutex<Rules>,
    pub heard: Mutex<Vec<Value>>,
    pub beat_ms: AtomicU64,
    pub sockets: AtomicUsize,
    limits: Mutex<HashMap<String, VecDeque<Instant>>>,
    out: broadcast::Sender<Arc<Do>>,
    next: AtomicU64,
    seq: AtomicU64,
}

pub fn everything() -> u64 {
    [4, 10, 11, 14, 15, 16, 20, 21, 35, 38, 48].iter().fold(0, |a, b| a | 1 << b)
}

impl Mock {
    pub async fn start() -> Arc<Self> {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        let m = Arc::new(Self {
            url: Mutex::new(format!("http://{at}")), log: Mutex::default(), channels: Mutex::default(), messages: Mutex::default(),
            rules: Mutex::new(Rules { rights: everything(), ..Default::default() }), heard: Mutex::default(), beat_ms: AtomicU64::new(41_250), sockets: AtomicUsize::new(0),
            limits: Mutex::default(), out: broadcast::channel(4096).0, next: AtomicU64::new(1_000_000), seq: AtomicU64::new(0),
        });
        let app = axum::Router::new().fallback(any).with_state(m.clone());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        m
    }
    fn id(&self) -> String {
        self.next.fetch_add(1, Ordering::Relaxed).to_string()
    }
    pub fn say(&self, kind: &str, d: Value) {
        let s = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let _ = self.out.send(Arc::new(Do::Say(json!({ "op": 0, "s": s, "t": kind, "d": d }))));
    }
    pub fn tell(&self, d: Do) {
        let _ = self.out.send(Arc::new(d));
    }
    pub fn channel(&self, v: Value) {
        self.channels.lock().unwrap().push(v);
    }
    pub fn all(&self, f: impl Fn(&Req) -> bool) -> Vec<Req> {
        self.log.lock().unwrap().iter().filter(|r| f(r)).cloned().collect()
    }
    pub fn count(&self, f: impl Fn(&Req) -> bool) -> usize {
        self.all(f).len()
    }
    /// Waits for something to have happened, and gives it.
    pub async fn when(&self, what: &str, f: impl Fn(&Req) -> bool) -> Req {
        until(what, || self.all(&f).pop()).await
    }
    pub fn ops(&self, op: i64) -> Vec<Value> {
        self.heard.lock().unwrap().iter().filter(|v| v["op"] == op).cloned().collect()
    }
    fn guild(&self) -> Value {
        let r = self.rules.lock().unwrap();
        json!({ "id": GUILD, "name": "Test Server", "channels": *self.channels.lock().unwrap(), "voice_states": [],
            "roles": [{ "id": GUILD, "name": "@everyone", "permissions": "0" }, { "id": "300001", "name": "Scanner bot", "managed": true, "permissions": r.rights.to_string() }, { "id": "300002", "name": "Fire fans", "mentionable": true, "permissions": "0" }, { "id": "300003", "name": "Quiet role", "permissions": "0" }],
            "members": [{ "user": { "id": ME, "username": "scanner", "bot": true }, "roles": ["300001"] }] })
    }
    pub fn voice(&self, person: &str, channel: Option<&str>, bot: bool) {
        self.say("VOICE_STATE_UPDATE", json!({ "guild_id": GUILD, "user_id": person, "channel_id": channel, "session_id": "voice-1", "member": { "user": { "id": person, "bot": bot } } }));
    }

    /// Someone types a command or presses something; gives the answer they see.
    pub async fn ask(&self, who: Value, kind: u8, data: Value) -> Answered {
        let (id, token) = (self.id(), format!("reply-token-{}", self.id()));
        let mut v = json!({ "id": id, "token": token, "application_id": APP, "type": kind, "guild_id": GUILD, "channel_id": "200001", "data": data });
        for (k, x) in who.as_object().unwrap() { v[k] = x.clone(); }
        self.say("INTERACTION_CREATE", v);
        let first = self.when("a first answer", |r| r.path == format!("/interactions/{id}/{token}/callback")).await.body;
        let later = if matches!(first["type"].as_i64(), Some(5 | 6)) { Some(self.when("the answer", |r| r.path == format!("/webhooks/{APP}/{token}/messages/@original")).await) } else { None };
        Answered { first, later }
    }
    pub async fn command(&self, name: &str, options: Value) -> Answered {
        self.ask(member(), 2, json!({ "name": name, "options": options })).await
    }
    pub async fn press(&self, who: Value, id: &str, values: Value) -> Answered {
        self.ask(who, 3, json!({ "custom_id": id, "values": values })).await
    }
}
pub struct Answered {
    pub first: Value,
    pub later: Option<Req>,
}
impl Answered {
    pub fn body(&self) -> &Value {
        self.later.as_ref().map_or(&self.first["data"], |r| &r.body)
    }
    pub fn text(&self) -> String {
        self.body().to_string()
    }
    pub fn private(&self) -> bool {
        self.first["data"]["flags"] == 64
    }
    /// The first button or list whose id starts like this.
    pub fn button(&self, start: &str) -> String {
        let all = self.body()["components"].as_array().into_iter().flatten().flat_map(|r| r["components"].as_array().into_iter().flatten()).filter_map(|c| c["custom_id"].as_str());
        all.into_iter().find(|i| i.starts_with(start)).unwrap_or_else(|| panic!("no {start} in {}", self.text())).into()
    }
}
pub fn member() -> Value {
    json!({ "member": { "user": { "id": PERSON, "username": "alex" }, "roles": [], "permissions": "1024" } })
}
pub fn manager() -> Value {
    json!({ "member": { "user": { "id": "500009", "username": "boss" }, "roles": [], "permissions": "32" } })
}
pub fn text(name: &str, value: &str) -> Value {
    json!({ "name": name, "type": 3, "value": value })
}

pub async fn until<T>(what: &str, f: impl Fn() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(t) = f() { return t }
        assert!(Instant::now() < end, "waited too long for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// ---------------------------------------------------------------- web API

async fn any(State(m): State<Arc<Mock>>, req: Request) -> Response {
    let (mut parts, body) = req.into_parts();
    let path = parts.uri.path().to_string();
    if path == "/gw/" {
        return match WebSocketUpgrade::from_request_parts(&mut parts, &m).await { Ok(w) => w.on_upgrade(move |s| gateway(m, s)), Err(e) => e.into_response() };
    }
    let auth = parts.headers.get("authorization").and_then(|a| a.to_str().ok()).map(str::to_string);
    let form = parts.headers.get("content-type").is_some_and(|t| t.to_str().unwrap_or("").starts_with("multipart"));
    let raw = to_bytes(Body::new(body), 50_000_000).await.unwrap_or_default();
    let (body, files) = read(&raw, form);
    let method = parts.method.to_string();
    if path == "/v1/chat/completions" {
        return axum::Json(json!({ "choices": [{ "message": { "role": "assistant", "content": "A fire on Main Street #1. @everyone" }, "finish_reason": "stop" }] })).into_response();
    }
    let (status, v, headers) = answer(&m, &method, &path, auth.as_deref(), &body, files);
    m.log.lock().unwrap().push(Req { method, path, auth, body, files, status, at: Instant::now() });
    let mut r = (StatusCode::from_u16(status).unwrap(), axum::Json(v)).into_response();
    for (k, v) in headers { r.headers_mut().insert(k, v.parse().unwrap()); }
    r
}
fn read(raw: &Bytes, form: bool) -> (Value, usize) {
    if !form {
        return (serde_json::from_slice(raw).unwrap_or(Value::Null), 0);
    }
    let all = String::from_utf8_lossy(raw);
    let json = all.split("name=\"payload_json\"\r\n\r\n").nth(1).and_then(|x| x.split("\r\n--").next()).unwrap_or("null");
    (serde_json::from_str(json).unwrap(), all.matches("name=\"files[").count())
}
type Said = (u16, Value, Vec<(&'static str, String)>);

/// Discord's limits as documented or known: 5 messages per 5 s and channel (2 s here, to test faster), 2 renames in ten minutes, 50 of anything a second.
fn limited(m: &Mock, method: &str, path: &str) -> Option<Said> {
    let now = Instant::now();
    let parts: Vec<&str> = path.split('/').collect();
    let mut all = m.limits.lock().unwrap();
    let mut over = |key: String, n: usize, within: Duration| -> (usize, Duration, bool) {
        let q = all.entry(key).or_default();
        while q.front().is_some_and(|t| now - *t >= within) { q.pop_front(); }
        let reset = q.front().map_or(within, |t| within - (now - *t));
        if q.len() >= n { return (0, reset, true) }
        q.push_back(now);
        (n - q.len(), reset, false)
    };
    let (_, reset, much) = over("all".into(), 50, Duration::from_secs(1));
    if much {
        return Some((429, json!({ "message": "slow", "retry_after": reset.as_secs_f64(), "global": true }), vec![("x-ratelimit-global", "true".into()), ("retry-after", "1".into())]));
    }
    let (key, n, within) = match (method, parts.as_slice()) {
        ("POST" | "PATCH", ["", "channels", c, "messages", ..]) => (format!("{method} messages {c}"), 5, Duration::from_secs(2)),
        ("PATCH", ["", "channels", c]) => (format!("rename {c}"), 2, Duration::from_secs(600)),
        _ => return None,
    };
    let bucket = format!("{method}-{}", key.split(' ').next().unwrap());
    let (left, reset, much) = over(key, n, within);
    let h = vec![("x-ratelimit-bucket", bucket), ("x-ratelimit-remaining", left.to_string()), ("x-ratelimit-reset-after", reset.as_secs_f64().to_string()), ("x-ratelimit-limit", n.to_string())];
    Some(if much { (429, json!({ "message": "slow", "retry_after": reset.as_secs_f64(), "global": false }), h) } else { (0, Value::Null, h) })
}

fn answer(m: &Mock, method: &str, path: &str, auth: Option<&str>, body: &Value, files: usize) -> Said {
    {
        let mut r = m.rules.lock().unwrap();
        if r.down { return (503, json!({}), vec![]) }
        if let Some(i) = r.once.iter().position(|o| o.0 == method && path.starts_with(&o.1)) {
            let o = r.once.remove(i).unwrap();
            return (o.2, o.3, vec![]);
        }
    }
    let open = path.starts_with("/interactions/") || path.starts_with("/webhooks/");
    if !open && auth != Some(&format!("Bot {TOKEN}")) {
        return (401, json!({ "message": "401: Unauthorized", "code": 0 }), vec![]);
    }
    let headers = if open { vec![] } else {
        match limited(m, method, path) { Some((429, v, h)) => return (429, v, h), Some((_, _, h)) => h, None => vec![] }
    };
    let (s, v) = route(m, method, path, body, files);
    (s, v, headers)
}
fn route(m: &Mock, method: &str, path: &str, body: &Value, files: usize) -> (u16, Value) {
    let gone = (404, json!({ "message": "Unknown", "code": 10003 }));
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    let refused = |c: &str| m.rules.lock().unwrap().hidden.iter().any(|h| h == c);
    match (method, parts.as_slice()) {
        ("GET", ["gateway", "bot"]) => (200, json!({ "url": format!("{}/gw", m.url.lock().unwrap().replace("http", "ws")), "session_start_limit": { "remaining": 900, "reset_after": 1000 } })),
        ("GET", ["users", "@me"]) => (200, json!({ "id": ME, "username": "scanner" })),
        ("GET", ["users", "@me", "guilds"]) => (200, if m.rules.lock().unwrap().two_guilds { json!([{ "id": GUILD }, { "id": "999999" }]) } else { json!([{ "id": GUILD }]) }),
        ("GET", ["oauth2", "applications", "@me"]) => (200, json!({ "id": APP })),
        ("GET", ["guilds", GUILD, ..]) if m.rules.lock().unwrap().no_guild => gone,
        ("GET", ["guilds", GUILD]) => (200, m.guild()),
        ("GET", ["guilds", GUILD, "channels"]) => (200, m.guild()["channels"].clone()),
        ("GET", ["guilds", GUILD, "members", ME]) => (200, m.guild()["members"][0].clone()),
        ("POST", ["guilds", GUILD, "channels"]) => {
            let mut c = body.clone();
            c["id"] = m.id().into();
            m.channel(c.clone());
            (201, c)
        }
        ("PUT", ["applications", APP, "guilds", GUILD, "commands"]) => (200, body.clone()),
        ("POST", ["users", "@me", "channels"]) => {
            let c = json!({ "id": "600001", "type": 1 });
            m.channel(c.clone());
            (200, c)
        }
        ("PATCH" | "DELETE", ["channels", c]) => {
            let mut all = m.channels.lock().unwrap();
            let Some(i) = all.iter().position(|x| x["id"] == *c) else { return gone };
            if method == "DELETE" { return (200, all.remove(i)) }
            for k in ["name", "topic", "parent_id", "archived"] { if !body[k].is_null() { all[i][k] = body[k].clone() } }
            (200, all[i].clone())
        }
        ("PATCH", ["guilds", GUILD, "channels"]) => {
            let mut all = m.channels.lock().unwrap();
            for p in body.as_array().unwrap() { all.iter_mut().find(|c| c["id"] == p["id"]).unwrap()["position"] = p["position"].clone(); }
            (204, Value::Null)
        }
        ("GET", ["guilds", GUILD, "threads", "active"]) => (200, json!({ "threads": m.channels.lock().unwrap().iter().filter(|c| c["type"] == 11 && c["archived"] != true).collect::<Vec<_>>() })),
        ("PUT", ["channels", _, "voice-status"]) => (204, Value::Null),
        ("POST", ["channels", c, "messages"]) => {
            if refused(c) { return (403, json!({ "message": "Missing Access", "code": 50001 })) }
            if !m.channels.lock().unwrap().iter().any(|x| x["id"] == *c) { return gone }
            let id = m.id();
            let attachments: Vec<Value> = (0..files).map(|_| json!({ "id": m.id() })).collect();
            let v = json!({ "id": id, "channel_id": c, "attachments": attachments, "content": body["content"], "embeds": body["embeds"], "components": body["components"] });
            m.messages.lock().unwrap().insert(id, v.clone());
            (200, v)
        }
        ("PATCH" | "DELETE", ["channels", _, "messages", id]) => {
            let mut all = m.messages.lock().unwrap();
            let Some(v) = all.get_mut(*id) else { return (404, json!({ "code": 10008 })) };
            if method == "DELETE" { return (204, all.remove(*id).unwrap()) }
            for k in ["content", "embeds", "components"] { v[k] = body[k].clone(); }
            // Files stay only when they're named.
            let named = body["attachments"].as_array().cloned().unwrap_or_default();
            v["attachments"] = named.into_iter().map(|a| if a["id"].is_string() { a } else { json!({ "id": m.id() }) }).collect();
            (200, v.clone())
        }
        ("POST", ["channels", _, "messages", id, "threads"]) => {
            m.channel(json!({ "id": id, "type": 11, "name": body["name"] }));
            (201, json!({ "id": id }))
        }
        ("POST", ["interactions", ..]) => (204, Value::Null),
        ("PATCH", ["webhooks", ..]) => (200, json!({ "id": m.id() })),
        _ => gone,
    }
}

// ---------------------------------------------------------------- gateway

async fn gateway(m: Arc<Mock>, mut ws: WebSocket) {
    let mut orders = m.out.subscribe();
    m.sockets.fetch_add(1, Ordering::Relaxed);
    let send = |v: Value| Message::Text(v.to_string().into());
    let _ = ws.send(send(json!({ "op": 10, "d": { "heartbeat_interval": m.beat_ms.load(Ordering::Relaxed) } }))).await;
    let mut frozen = false;
    loop {
        tokio::select! {
            o = orders.recv() => match o.as_deref() {
                Ok(Do::Say(v)) => { let _ = ws.send(send(v.clone())).await; }
                Ok(Do::Close(code)) => { let _ = ws.send(Message::Close(Some(CloseFrame { code: *code, reason: "".into() }))).await; return }
                Ok(Do::Freeze) => frozen = true,
                Err(_) => return,
            },
            r = ws.recv() => {
                let Some(Ok(Message::Text(t))) = r else { return };
                let v: Value = serde_json::from_str(&t).unwrap();
                m.heard.lock().unwrap().push(v.clone());
                if frozen { continue }
                let next = || m.seq.fetch_add(1, Ordering::Relaxed) + 1;
                match v["op"].as_i64() {
                    Some(1) => { let _ = ws.send(send(json!({ "op": 11 }))).await; }
                    Some(2) if v["d"]["token"] != TOKEN => { let _ = ws.send(Message::Close(Some(CloseFrame { code: 4004, reason: "".into() }))).await; return }
                    Some(2) => {
                        let url = format!("{}/gw", m.url.lock().unwrap().replace("http", "ws"));
                        let _ = ws.send(send(json!({ "op": 0, "s": next(), "t": "READY", "d": { "user": { "id": ME, "username": "scanner" }, "session_id": "session-1", "resume_gateway_url": url, "application": { "id": APP }, "guilds": [{ "id": GUILD, "unavailable": true }] } }))).await;
                        let _ = ws.send(send(json!({ "op": 0, "s": next(), "t": "GUILD_CREATE", "d": m.guild() }))).await;
                    }
                    Some(6) => { let _ = ws.send(send(json!({ "op": 0, "s": next(), "t": "RESUMED", "d": {} }))).await; }
                    Some(4) => if let Some(c) = v["d"]["channel_id"].as_str() {
                        let _ = ws.send(send(json!({ "op": 0, "s": next(), "t": "VOICE_STATE_UPDATE", "d": { "guild_id": GUILD, "user_id": ME, "channel_id": c, "session_id": "voice-me", "member": { "user": { "id": ME, "bot": true } } } }))).await;
                        let _ = ws.send(send(json!({ "op": 0, "s": next(), "t": "VOICE_SERVER_UPDATE", "d": { "guild_id": GUILD, "token": "voice-token", "endpoint": "voice.invalid" } }))).await;
                    },
                    _ => {}
                }
            }
        }
    }
}

// ---------------------------------------------------------------- the program around the bot

/// Notes what would have been played, taking as long as the sound lasts.
#[derive(Default, Clone)]
pub struct Ears(pub Arc<Mutex<Heard>>);
#[derive(Default)]
pub struct Heard {
    pub joined: Vec<Place>,
    pub played: Vec<(Instant, i64)>,
    pub left: usize,
}
#[async_trait]
impl Voice for Ears {
    async fn join(&self, p: Place) -> anyhow::Result<()> {
        self.0.lock().unwrap().joined.push(p);
        Ok(())
    }
    async fn play(&self, pcm: Pcm) -> anyhow::Result<()> {
        self.0.lock().unwrap().played.push((Instant::now(), pcm.duration_ms()));
        tokio::time::sleep(Duration::from_millis(pcm.duration_ms() as u64)).await;
        Ok(())
    }
    async fn leave(&self) {
        self.0.lock().unwrap().left += 1;
    }
}
struct Program {
    dir: std::path::PathBuf,
    rules: Arc<AtomicUsize>,
    public: Arc<AtomicBool>,
    fixes: Arc<Mutex<Vec<Fix>>>,
}
#[async_trait]
impl Host for Program {
    async fn fix(&self, fix: Fix) -> anyhow::Result<Fixed> {
        let sure = fix.sure;
        self.fixes.lock().unwrap().push(fix);
        Ok(if sure { Fixed::Learned } else { Fixed::Waiting })
    }
    fn rules_changed(&self) {
        self.rules.fetch_add(1, Ordering::Relaxed);
    }
    fn clip(&self, calls: &[i64]) -> Option<String> {
        self.public.load(Ordering::Relaxed).then(|| format!("https://radio.test/clip/{}", calls.iter().map(i64::to_string).collect::<Vec<_>>().join("-")))
    }
    async fn audio(&self, call: i64) -> Option<(String, Bytes)> {
        std::fs::read(self.dir.join(format!("{call}.wav"))).ok().map(|b| (format!("{call}.wav"), b.into()))
    }
}

pub struct World {
    pub mock: Arc<Mock>,
    pub bot: Discord,
    pub cfg: ConfigStore,
    pub db: Db,
    pub bus: Bus,
    pub cad: sm_cad::Cad,
    pub ears: Ears,
    pub rules: Arc<AtomicUsize>,
    /// The website has a public address.
    pub public: Arc<AtomicBool>,
    pub fixes: Arc<Mutex<Vec<Fix>>>,
    pub dir: tempfile::TempDir,
}
pub fn quick() -> Pace {
    let ms = Duration::from_millis;
    Pace { incidents: ms(60), alone: ms(700), join: ms(3000), status: ms(40), lull: ms(400), names: Duration::from_secs(600), posted: ms(3000) }
}
pub async fn world(edit: impl FnOnce(&mut config::Discord)) -> World {
    prepared(edit, |_| {}).await
}
/// `before` can put files in the data folder.
pub async fn prepared(edit: impl FnOnce(&mut config::Discord), before: impl FnOnce(&std::path::Path)) -> World {
    let dir = tempfile::tempdir().unwrap();
    before(dir.path());
    let mock = Mock::start().await;
    let cfg = ConfigStore::open(dir.path()).unwrap();
    let mut d = config::Discord { enabled: true, bot_token: TOKEN.into(), guild_id: GUILD.into(), ..Default::default() };
    edit(&mut d);
    cfg.update(|c| c.notify.discord = d).unwrap();
    let db = Db::open(&dir.path().join("t.db")).unwrap();
    db.write(|tx| {
        db::system_id(tx, "county", "County", Default::default())?;
        for (tg, label, name, service) in [(101, "Fire Disp", "Fire Dispatch", "fire"), (102, "PD North", "Police North", "police"), (103, "EMS Ops", "Ambulances", "ems")] {
            tx.execute("INSERT INTO talkgroups(system_id,tgid,label,name,service) VALUES(1,?1,?2,?3,?4)", rusqlite::params![tg, label, name, service])?;
        }
        Ok(())
    }).unwrap();
    let bus = Bus::default();
    let ai = sm_ai::Ai::new(cfg.clone(), sm_engine::Manager::new(dir.path(), bus.clone()), bus.clone());
    let cad = sm_cad::Cad::new(db.clone(), bus.clone(), cfg.clone(), None);
    let ears = Ears::default();
    let url = mock.url.lock().unwrap().clone();
    let bot = Discord::at(Parts { cfg: cfg.clone(), db: db.clone(), bus: bus.clone(), ai, cad: cad.clone() }, &url, Box::new(ears.clone()), quick()).unwrap();
    let (rules, public) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
    let fixes: Arc<Mutex<Vec<Fix>>> = Arc::default();
    bot.start(Arc::new(Program { dir: dir.path().into(), rules: rules.clone(), public: public.clone(), fixes: fixes.clone() }));
    World { mock, bot, cfg, db, bus, cad, ears, rules, public, fixes, dir }
}
impl World {
    pub async fn connected(self) -> Self {
        until("the connection", || (!self.mock.ops(2).is_empty()).then_some(())).await;
        self.mock.when("the command list", |r| r.method == "PUT" && r.path.ends_with("/commands")).await;
        self
    }
    pub fn call(&self, tgid: i64, text: &str) -> Call {
        self.call_of(tgid, text, 0, &[])
    }
    /// `sources`: (radio, from ms, alias).
    pub fn call_of(&self, tgid: i64, text: &str, sound_ms: i64, sources: &[(i64, i64, &str)]) -> Call {
        let now = now_ms();
        let id = self.db.write(|tx| {
            tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,duration_ms,kind,status,transcript,audio_path) VALUES(1,?1,?2,?2,?3,'demo','done',?4,?5)", rusqlite::params![tgid, now, sound_ms, text, (sound_ms > 0).then_some("x.wav")])?;
            let id = tx.last_insert_rowid();
            for (n, (radio, pos, alias)) in sources.iter().enumerate() {
                tx.execute("INSERT INTO call_sources(call_id,seq,system_id,radio_id,pos_ms,alias,at) VALUES(?1,?2,1,?3,?4,NULLIF(?5,''),?6)", rusqlite::params![id, n as i64, radio, pos, alias, now])?;
            }
            Ok(id)
        }).unwrap();
        if sound_ms > 0 {
            std::fs::write(self.dir.path().join(format!("{id}.wav")), sm_audio::to_wav(&Pcm { rate: 8000, samples: vec![0.1; (sound_ms * 8) as usize] })).unwrap();
        }
        self.db.read(|c| db::call(c, id)).unwrap().unwrap()
    }
    pub fn incident(&self, kind: &str, address: &str) -> i64 {
        let now = now_ms();
        let placement = json!({ "lat": 39.0, "lon": -77.0, "label": address, "confidence": 0.9, "radiusM": 20.0 }).to_string();
        let id = self.db.write(|tx| {
            tx.execute("INSERT INTO incidents(opened_at,updated_at,incident_type,priority,status,service,address,lat,lon,placement) VALUES(?1,?1,?2,'p2','dispatched','fire',?3,39.0,-77.0,?4)", rusqlite::params![now, kind, address, placement])?;
            Ok(tx.last_insert_rowid())
        }).unwrap();
        self.touch(id);
        id
    }
    pub fn touch(&self, id: i64) {
        if let Some(i) = self.db.read(|c| db::incident(c, id)).unwrap() {
            self.bus.send(sm_core::Event::IncidentUpdated(Box::new(i)));
        }
    }
    pub fn set(&self, sql: &str) {
        self.db.write(|tx| Ok(tx.execute(sql, [])?)).unwrap();
    }
}
