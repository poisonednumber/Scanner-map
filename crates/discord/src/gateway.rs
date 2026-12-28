//! The live connection: presses, commands and voice changes come in here. When it drops, it picks up where it
//! left off, so nothing pressed meanwhile is lost.

use crate::Discord;
use crate::rest::Fail;
use futures_util::{SinkExt, StreamExt, stream::{SplitSink, SplitStream}};
use serde_json::{Value, json};
use sm_core::config;
use std::sync::Mutex;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::{self, Message, protocol::{CloseFrame, frame::coding::CloseCode}};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// Channels and roles, and who is in which voice channel. Neither has to be switched on at Discord.
const INTENTS: u64 = 1 | 1 << 7;
const FIRST_PAUSE: Duration = Duration::from_secs(1);
const LONGEST_PAUSE: Duration = Duration::from_secs(120);
/// Any code but 1000 and 1001, which would end the session instead of keeping it for later.
const COMING_BACK: u16 = 4900;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Out = SplitSink<Socket, Message>;
type In = SplitStream<Socket>;

#[derive(Debug, Clone, Default)]
struct Session {
    id: String,
    url: String,
    seq: Option<i64>,
}
#[derive(Default)]
pub struct Link {
    /// Where to hand things for Discord while connected.
    out: Mutex<Option<mpsc::UnboundedSender<Value>>>,
}
impl Link {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<mpsc::UnboundedSender<Value>>> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn is_up(&self) -> bool {
        self.slot().is_some()
    }
    /// False when there's no connection.
    pub fn say(&self, v: Value) -> bool {
        self.slot().as_ref().is_some_and(|s| s.send(v).is_ok())
    }
}

enum End {
    /// Go on with the same session, or a new one when there's none.
    Again(Option<Session>),
    /// Trying again won't help until the settings change.
    Never(String),
    Settings,
}

fn wanted(me: &Discord) -> Option<config::Discord> {
    me.settings().filter(|d| d.commands || d.voice || me.0.state.read(|s| !s.made_voice.is_empty()))
}
/// Only these need a new connection when they change.
fn same(a: &config::Discord, b: &config::Discord) -> bool {
    (&a.bot_token, &a.guild_id) == (&b.bot_token, &b.guild_id)
}

pub async fn run(me: Discord) {
    let mut settings = me.0.cfg.watch();
    let mut session: Option<Session> = None;
    let mut pause = FIRST_PAUSE;
    loop {
        settings.borrow_and_update();
        let Some(d) = wanted(&me) else {
            session = None;
            if settings.changed().await.is_err() { return }
            continue;
        };
        let began = Instant::now();
        let end = connect(&me, &d, session.take(), &mut settings).await;
        *me.0.link.slot() = None;
        match end {
            End::Settings => {
                pause = FIRST_PAUSE;
                me.0.listen.lost();
            }
            End::Never(why) => {
                me.trouble("gateway", &why);
                me.0.listen.lost();
                // Whatever is changed, it's worth a new try.
                if settings.changed().await.is_err() { return }
                me.0.rest.forgive();
            }
            End::Again(s) => {
                session = s;
                if began.elapsed() > LONGEST_PAUSE {
                    pause = FIRST_PAUSE;
                }
                let spread = pause.mul_f64(rand::random_range(0.5..1.0));
                pause = (pause * 2).min(LONGEST_PAUSE);
                tokio::select! { () = sleep(spread) => {} r = settings.changed() => if r.is_err() { return } }
            }
        }
    }
}

async fn address(me: &Discord, d: &config::Discord) -> Result<String, End> {
    let v = match me.0.rest.get(&d.bot_token, "/gateway/bot").await {
        Ok(v) => v,
        Err(e @ (Fail::Token | Fail::Forbidden(..))) => return Err(End::Never(e.to_string())),
        Err(e) => {
            me.trouble("gateway", &format!("Not connected: {e}"));
            return Err(End::Again(None));
        }
    };
    // Discord resets a bot's token when it connects too often in a day, so wait instead.
    let limit = &v["session_start_limit"];
    if limit["remaining"].as_i64() == Some(0) {
        let wait = Duration::from_millis(limit["reset_after"].as_u64().unwrap_or(3_600_000).min(86_400_000));
        me.trouble("gateway", &format!("The bot connected too often today. The next try is in {} minutes.", wait.as_secs() / 60 + 1));
        sleep(wait).await;
    }
    v["url"].as_str().map(str::to_string).ok_or(End::Again(None))
}

async fn connect(me: &Discord, d: &config::Discord, session: Option<Session>, settings: &mut tokio::sync::watch::Receiver<std::sync::Arc<sm_core::Config>>) -> End {
    let url = match &session {
        Some(s) if !s.url.is_empty() => s.url.clone(),
        _ => match address(me, d).await { Ok(u) => u, Err(end) => return end },
    };
    let open = timeout(Duration::from_secs(20), tokio_tungstenite::connect_async(format!("{}/?v=10&encoding=json", url.trim_end_matches('/')))).await;
    let socket = match open {
        Ok(Ok((s, _))) => s,
        Ok(Err(e)) => { me.trouble("gateway", &format!("Not connected: {e}")); return End::Again(None) }
        Err(_) => { me.trouble("gateway", "Not connected: Discord doesn't answer"); return End::Again(None) }
    };
    let (mut out, mut input) = socket.split();
    let hello = timeout(Duration::from_secs(20), read(&mut input)).await;
    let Ok(Heard::Said(hello)) = hello else { return End::Again(session) };
    let beat = Duration::from_millis(hello["d"]["heartbeat_interval"].as_u64().unwrap_or(41_250).clamp(50, 120_000));
    let greeting = match &session {
        Some(s) => json!({ "op": 6, "d": { "token": d.bot_token, "session_id": s.id, "seq": s.seq } }),
        None => json!({ "op": 2, "d": { "token": d.bot_token, "intents": INTENTS, "properties": { "os": std::env::consts::OS, "browser": "scanner-map", "device": "scanner-map" },
            "presence": { "status": "online", "afk": false, "since": null, "activities": [{ "name": "the radio", "type": 2 }] } } }),
    };
    if send(&mut out, &greeting).await.is_err() {
        return End::Again(session);
    }
    Talk { me, d, out, input, session, beat }.run(settings).await
}

enum Heard {
    Said(Value),
    Closed(Option<u16>),
}
async fn read(input: &mut In) -> Heard {
    loop {
        match input.next().await {
            Some(Ok(Message::Text(t))) => match serde_json::from_str(&t) { Ok(v) => return Heard::Said(v), Err(_) => continue },
            Some(Ok(Message::Close(f))) => return Heard::Closed(f.map(|f| f.code.into())),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return Heard::Closed(None),
        }
    }
}
async fn send(out: &mut Out, v: &Value) -> Result<(), tungstenite::Error> {
    out.send(Message::text(v.to_string())).await
}

struct Talk<'a> {
    me: &'a Discord,
    d: &'a config::Discord,
    out: Out,
    input: In,
    session: Option<Session>,
    beat: Duration,
}
impl Talk<'_> {
    async fn run(mut self, settings: &mut tokio::sync::watch::Receiver<std::sync::Arc<sm_core::Config>>) -> End {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut tx = Some(tx);
        let mut next_beat = Instant::now() + self.beat.mul_f64(rand::random_range(0.0..1.0));
        let mut answered = true;
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(next_beat) => {
                    // No answer to the last one: the line is dead even if nobody said so.
                    if !answered || self.heartbeat().await.is_err() {
                        return self.leave(COMING_BACK).await;
                    }
                    answered = false;
                    next_beat = Instant::now() + self.beat;
                }
                Some(v) = rx.recv() => if send(&mut self.out, &v).await.is_err() { return End::Again(self.session) },
                r = settings.changed() => {
                    if r.is_err() || wanted(self.me).is_none_or(|n| !same(&n, self.d)) {
                        self.leave(1000).await;
                        return End::Settings;
                    }
                    self.me.settle();
                }
                heard = read(&mut self.input) => {
                    let v = match heard { Heard::Said(v) => v, Heard::Closed(code) => return self.closed(code) };
                    if let Some(n) = v["s"].as_i64() && let Some(s) = &mut self.session {
                        s.seq = Some(n);
                    }
                    match v["op"].as_i64() {
                        Some(0) => {
                            self.event(&v);
                            if self.session.is_some() && matches!(v["t"].as_str(), Some("READY" | "RESUMED")) && let Some(tx) = tx.take() {
                                *self.me.0.link.slot() = Some(tx);
                                self.me.fine("gateway");
                                self.me.0.listen.connected(v["t"] == "RESUMED");
                            }
                        }
                        Some(1) => if self.heartbeat().await.is_err() { return End::Again(self.session) },
                        Some(7) => return self.leave(COMING_BACK).await,
                        Some(9) => {
                            let keep = v["d"] == true;
                            // Discord asks for a short wait before starting over.
                            sleep(self.beat.min(Duration::from_millis(rand::random_range(1000..5000)))).await;
                            if !keep { self.session = None; }
                            return self.leave(COMING_BACK).await;
                        }
                        Some(11) => answered = true,
                        _ => {}
                    }
                }
            }
        }
    }
    async fn heartbeat(&mut self) -> Result<(), tungstenite::Error> {
        let seq = self.session.as_ref().and_then(|s| s.seq);
        send(&mut self.out, &json!({ "op": 1, "d": seq })).await
    }
    async fn leave(mut self, code: u16) -> End {
        let bye = Message::Close(Some(CloseFrame { code: CloseCode::from(code), reason: "".into() }));
        let _ = timeout(Duration::from_secs(2), self.out.send(bye)).await;
        End::Again(self.session)
    }
    fn closed(self, code: Option<u16>) -> End {
        match code {
            Some(4004) => End::Never(Fail::Token.to_string()),
            Some(4010..=4012) => End::Never(format!("Discord ended the connection for good (code {}). An update of Scanner Map may be needed.", code.unwrap_or(0))),
            Some(4013 | 4014) => End::Never("Discord doesn't allow this bot to see channels or voice. Check \"Privileged Gateway Intents\" on the Bot page at discord.com/developers, then save the settings here again.".into()),
            // The session is over; anything else can go on.
            Some(4003 | 4007 | 4009) => End::Again(None),
            _ => End::Again(self.session),
        }
    }

    fn event(&mut self, v: &Value) {
        let (kind, data) = (v["t"].as_str().unwrap_or_default(), &v["d"]);
        if kind == "READY" {
            let text = |k: &str| data[k].as_str().unwrap_or_default().to_string();
            self.session = Some(Session { id: text("session_id"), url: text("resume_gateway_url"), seq: v["s"].as_i64() });
        }
        self.me.0.rooms.hear(kind, data, &self.d.guild_id);
        match kind {
            "READY" => {
                let here = data["guilds"].as_array().is_some_and(|g| g.iter().any(|g| g["id"].as_str() == Some(&self.d.guild_id)));
                if here { self.me.fine("server") } else { self.me.trouble("server", "The bot isn't in your server yet. Use the invite link in the settings.") }
                self.me.settle();
            }
            "GUILD_CREATE" if data["id"].as_str() == Some(&self.d.guild_id) => {
                self.me.fine("server");
                self.me.0.listen.tidy();
            }
            "INTERACTION_CREATE" => {
                let (me, data) = (self.me.clone(), data.clone());
                tokio::spawn(async move { me.interaction(data).await });
            }
            "VOICE_STATE_UPDATE" | "VOICE_SERVER_UPDATE" if data["guild_id"].as_str() == Some(&self.d.guild_id) => self.me.0.listen.voice(kind, data),
            _ => {}
        }
    }
}
