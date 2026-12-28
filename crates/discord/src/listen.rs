//! Listen Live: one voice channel, one line of calls, played in the order they were made.
//! It leaves by itself when nobody is listening, and removes the channel when it made it.

use crate::rest::{Ask, Fail};
use crate::sign::{Sign, keep_name, keep_status, name};
use crate::voice::{Place, RATE};
use crate::{Discord, rooms};
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::{Call, now_ms};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

const MAX_QUEUE: usize = 50;
/// A call this old isn't live any more.
const STALE_MS: i64 = 10 * 60_000;
const TICK: Duration = Duration::from_millis(500);

/// What a session plays by itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    /// Everything that isn't muted.
    All,
    Only(Vec<(i64, i64)>),
    /// Nothing but what people press play on.
    Asked,
}
impl Want {
    fn fits(&self, c: &Call) -> bool {
        match self { Self::All => true, Self::Only(l) => l.contains(&(c.system_id, c.tgid)), Self::Asked => false }
    }
    /// Asking for more adds to what plays already.
    fn and(self, more: Self) -> Self {
        match (self, more) {
            (Self::Only(a), Self::Only(b)) => { let new: Vec<_> = b.into_iter().filter(|x| !a.contains(x)).collect(); Self::Only([a, new].concat()) }
            (old, Self::Asked) => old,
            (_, new) => new,
        }
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub channel: String,
    pub want: Want,
    pub waiting: usize,
}
type Told = oneshot::Sender<Result<(), String>>;

enum Msg {
    Call(Box<Call>),
    Play(Box<Call>),
    Start(String, bool, Want, String, Told),
    Stop(oneshot::Sender<()>),
    State(String, Option<String>),
    Server(String, String),
    Joined(u64, Result<(), String>),
    Done(u64),
    Connected(bool),
    Lost,
    Tidy,
}
pub struct Listen {
    tx: mpsc::UnboundedSender<Msg>,
    rx: Mutex<Option<mpsc::UnboundedReceiver<Msg>>>,
    view: Mutex<Option<View>>,
    /// Just made for someone, so not a leftover.
    fresh: Mutex<HashMap<String, Instant>>,
}
impl Default for Listen {
    fn default() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self { tx, rx: Mutex::new(Some(rx)), view: Mutex::default(), fresh: Mutex::default() }
    }
}

impl Listen {
    fn send(&self, m: Msg) {
        // Nobody reads it while the app is stopping.
        let _ = self.tx.send(m);
    }
    pub fn view(&self) -> Option<View> {
        self.view.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn wants(&self, c: &Call) -> bool {
        c.has_audio && !c.encrypted && self.view().is_some_and(|v| v.want.fits(c))
    }
    pub fn call(&self, c: Box<Call>) {
        self.send(Msg::Call(c));
    }
    pub fn play(&self, c: Box<Call>) {
        self.send(Msg::Play(c));
    }
    pub async fn start(&self, channel: String, made: bool, want: Want, name: String) -> Result<(), String> {
        let (tx, rx) = oneshot::channel();
        self.send(Msg::Start(channel, made, want, name, tx));
        rx.await.unwrap_or_else(|_| Err("Listening was stopped.".into()))
    }
    pub async fn stop(&self) {
        let (tx, rx) = oneshot::channel();
        self.send(Msg::Stop(tx));
        let _ = rx.await;
    }
    pub fn connected(&self, resumed: bool) {
        self.send(Msg::Connected(resumed));
    }
    pub fn lost(&self) {
        self.send(Msg::Lost);
    }
    pub fn tidy(&self) {
        self.send(Msg::Tidy);
    }
    pub fn voice(&self, kind: &str, v: &Value) {
        let text = |k: &str| v[k].as_str().map(str::to_string);
        if kind == "VOICE_STATE_UPDATE" {
            self.send(Msg::State(format!("{} {}", text("user_id").unwrap_or_default(), text("session_id").unwrap_or_default()), text("channel_id")));
        } else if let (Some(token), Some(endpoint)) = (text("token"), text("endpoint")) {
            self.send(Msg::Server(token, endpoint));
        }
    }
    pub fn reserve(&self, channel: &str) {
        self.fresh.lock().unwrap_or_else(|e| e.into_inner()).insert(channel.into(), Instant::now());
    }
    fn is_fresh(&self, channel: &str) -> bool {
        let mut f = self.fresh.lock().unwrap_or_else(|e| e.into_inner());
        f.retain(|_, t| t.elapsed() < Duration::from_secs(60));
        f.contains_key(channel)
    }
}

struct Live {
    channel: String,
    made: bool,
    want: Want,
    queue: VecDeque<Box<Call>>,
    session: Option<String>,
    server: Option<(String, String)>,
    joined: bool,
    /// Counts joins and calls, so late news of an earlier one is ignored.
    turn: u64,
    playing: Option<JoinHandle<()>>,
    sign: watch::Sender<Sign>,
    helpers: Vec<JoinHandle<()>>,
    told: Option<Told>,
    since: Instant,
    alone_since: Option<Instant>,
    anyone: bool,
    idle_since: Instant,
}
struct Host {
    me: Discord,
    live: Option<Live>,
    last_tidy: Instant,
}

pub async fn run(me: Discord) {
    let Some(mut rx) = me.0.listen.rx.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let mut h = Host { me, live: None, last_tidy: Instant::now() };
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            m = rx.recv() => match m { Some(m) => h.hear(m).await, None => return },
            _ = tick.tick() => h.look_around().await,
        }
        h.next();
        h.show();
    }
}

impl Host {
    async fn hear(&mut self, m: Msg) {
        match m {
            Msg::Call(c) => if let Some(l) = &mut self.live && l.want.fits(&c) { l.line_up(c) },
            Msg::Play(c) => if let Some(l) = &mut self.live { l.queue.push_front(c) },
            Msg::Start(channel, made, want, name, told) => self.start(channel, made, want, name, told).await,
            Msg::Stop(told) => { self.end(None).await; let _ = told.send(()); }
            Msg::State(who, channel) => self.state(&who, channel).await,
            Msg::Server(token, endpoint) => {
                if let Some(l) = &mut self.live { l.server = Some((token, endpoint)) }
                self.join();
            }
            Msg::Joined(turn, r) => self.joined(turn, r).await,
            Msg::Done(turn) => if let Some(l) = &mut self.live && l.turn == turn {
                l.playing = None;
                l.idle_since = Instant::now();
                l.sign.send_modify(|s| s.playing = None);
            },
            // A new session at Discord knows nothing of our voice channel.
            Msg::Connected(false) => if let Some(l) = &self.live { self.ask_for(Some(&l.channel)); },
            Msg::Connected(true) => {}
            Msg::Lost => self.end(None).await,
            Msg::Tidy => self.tidy(None).await,
        }
    }

    fn ask_for(&self, channel: Option<&str>) -> bool {
        let Some(d) = self.me.settings() else { return false };
        self.me.0.link.say(json!({ "op": 4, "d": { "guild_id": d.guild_id, "channel_id": channel, "self_mute": false, "self_deaf": true } }))
    }

    async fn start(&mut self, channel: String, made: bool, want: Want, name: String, told: Told) {
        if let Some(l) = self.live.as_mut().filter(|l| l.channel == channel) {
            l.want = l.want.clone().and(want);
            let idle = l.idle();
            l.sign.send_modify(|s| s.idle = idle);
            let _ = told.send(Ok(()));
            return;
        }
        if self.live.is_some() {
            self.end(None).await;
        }
        if !self.ask_for(Some(&channel)) {
            let _ = told.send(Err("The bot isn't connected to Discord right now. Try again in a minute.".into()));
            return;
        }
        let now = Instant::now();
        let mut l = Live {
            channel: channel.clone(), made, want, queue: VecDeque::new(), session: None, server: None, joined: false, turn: 0, playing: None,
            sign: watch::channel(Sign { playing: None, idle: String::new() }).0, helpers: vec![], told: Some(told), since: now, alone_since: None, anyone: false, idle_since: now,
        };
        let idle = l.idle();
        l.sign.send_modify(|s| s.idle = idle);
        l.helpers.push(tokio::spawn(keep_status(self.me.clone(), channel.clone(), l.sign.subscribe())));
        if made {
            l.helpers.push(tokio::spawn(keep_name(self.me.clone(), channel, name, l.sign.subscribe())));
        }
        self.live = Some(l);
    }

    async fn state(&mut self, who: &str, channel: Option<String>) {
        let Some((_, session)) = who.split_once(' ').filter(|(p, _)| *p == self.me.0.rooms.me()) else { return };
        let Some(l) = &mut self.live else { return };
        match channel {
            Some(c) => {
                let moved = c != l.channel;
                // Before the first join, news of an earlier channel can still arrive.
                if moved && !l.joined {
                    return;
                }
                l.session = Some(session.into());
                if moved {
                    // Someone dragged the bot elsewhere: that channel isn't ours to rename or delete.
                    l.channel.clone_from(&c);
                    l.made = false;
                    l.helpers.drain(..).for_each(|h| h.abort());
                    l.helpers.push(tokio::spawn(keep_status(self.me.clone(), c, l.sign.subscribe())));
                }
                if moved || !l.joined { self.join() }
            }
            None if l.joined => self.end(None).await,
            None => {}
        }
    }

    /// Once both halves of the address are known.
    fn join(&mut self) {
        let (Some(l), Some(d)) = (&mut self.live, self.me.settings()) else { return };
        let (Some(session), Some((token, endpoint))) = (l.session.clone(), l.server.clone()) else { return };
        let place = Place { guild: d.guild_id, channel: l.channel.clone(), me: self.me.0.rooms.me(), session, endpoint, token };
        l.turn += 1;
        l.playing.take().inspect(|p| p.abort());
        l.joined = false;
        let (me, turn) = (self.me.clone(), l.turn);
        l.helpers.push(tokio::spawn(async move {
            let r = me.0.voice.join(place).await.map_err(|e| format!("{e:#}"));
            me.0.listen.send(Msg::Joined(turn, r));
        }));
    }
    async fn joined(&mut self, turn: u64, r: Result<(), String>) {
        let Some(l) = self.live.as_mut().filter(|l| l.turn == turn) else { return };
        match r {
            Ok(()) => {
                l.joined = true;
                l.idle_since = Instant::now();
                self.me.fine("voice");
                if let Some(t) = l.told.take() { let _ = t.send(Ok(())); }
            }
            Err(e) => {
                self.me.trouble("voice", &format!("Couldn't join the voice channel: {e}"));
                self.end(Some(format!("Couldn't join the voice channel: {e}"))).await;
            }
        }
    }

    /// Starts the next call when it's time.
    fn next(&mut self) {
        let Some(l) = &mut self.live else { return };
        if !l.joined || l.playing.is_some() {
            return;
        }
        l.queue.retain(|c| now_ms() - c.started_at < STALE_MS || l.want == Want::Asked);
        let Some(call) = l.queue.pop_front() else { return };
        l.turn += 1;
        let (me, turn, sign) = (self.me.clone(), l.turn, l.sign.clone());
        l.playing = Some(tokio::spawn(async move {
            if let Err(e) = play(&me, Arc::new(*call), &sign).await {
                tracing::warn!("A call couldn't be played on Discord: {e:#}");
            }
            me.0.listen.send(Msg::Done(turn));
        }));
    }

    async fn look_around(&mut self) {
        if self.last_tidy.elapsed() > Duration::from_secs(60) {
            self.tidy(None).await;
        }
        let pace = &self.me.0.pace;
        let Some(l) = &mut self.live else { return };
        if !l.joined && l.told.is_some() && l.since.elapsed() > pace.join {
            return self.end(Some("Discord didn't let the bot into the voice channel. Check that it may see, join and speak in it.".into())).await;
        }
        if self.me.0.rooms.listeners(&l.channel) > 0 {
            l.anyone = true;
            l.alone_since = None;
        } else {
            let since = *l.alone_since.get_or_insert_with(Instant::now);
            // A channel just made gets longer, so people can find it.
            let patience = if l.anyone || !l.made { pace.alone } else { pace.alone * 3 };
            if since.elapsed() > patience {
                return self.end(None).await;
            }
        }
        if l.want == Want::Asked && l.joined && l.playing.is_none() && l.queue.is_empty() && l.idle_since.elapsed() > pace.alone {
            self.end(None).await;
        }
    }

    async fn end(&mut self, why: Option<String>) {
        let Some(mut l) = self.live.take() else { return };
        l.playing.take().inspect(|p| p.abort());
        l.helpers.drain(..).for_each(|h| h.abort());
        if let Some(t) = l.told.take() {
            let _ = t.send(Err(why.unwrap_or_else(|| "Listening was stopped.".into())));
        }
        if !l.made && let Some(d) = self.me.settings() {
            // While still inside: from outside it takes another permission.
            let _ = self.me.quick(&d, Method::PUT, format!("/channels/{}/voice-status", l.channel), &json!({ "status": "" }), Duration::from_secs(2)).await;
        }
        self.me.0.voice.leave().await;
        self.ask_for(None);
        if l.made {
            self.tidy(Some(&l.channel)).await;
        }
    }

    /// Deletes voice channels the bot made that nobody uses. `now`: this one was just left.
    async fn tidy(&mut self, now: Option<&str>) {
        self.last_tidy = Instant::now();
        let made: Vec<String> = self.me.0.state.read(|s| s.made_voice.iter().cloned().collect());
        // Without a connection nobody knows who is inside.
        let Some(d) = self.me.settings().filter(|_| !made.is_empty() && self.me.0.link.is_up()) else { return };
        let used = self.live.as_ref().map(|l| l.channel.clone());
        for id in made {
            let waiting = now != Some(id.as_str()) && self.me.0.listen.is_fresh(&id);
            if used.as_ref() == Some(&id) || waiting || self.me.0.rooms.listeners(&id) > 0 {
                continue;
            }
            let gone = match self.me.0.rest.send(&d.bot_token, Ask::new(Method::DELETE, format!("/channels/{id}")).patience(Duration::from_secs(5))).await {
                Ok(_) | Err(Fail::Gone) => true,
                Err(e) => { tracing::warn!("A voice channel couldn't be removed: {e}"); false }
            };
            if gone {
                self.me.0.state.change(|s| s.made_voice.remove(&id));
            }
        }
    }

    fn show(&self) {
        let v = self.live.as_ref().map(|l| View { channel: l.channel.clone(), want: l.want.clone(), waiting: l.queue.len() });
        *self.me.0.listen.view.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }
}

impl Live {
    /// In the order they were made, even when they arrive differently.
    fn line_up(&mut self, c: Box<Call>) {
        let at = self.queue.iter().rposition(|q| q.started_at <= c.started_at).map_or(0, |i| i + 1);
        self.queue.insert(at, c);
        while self.queue.len() > MAX_QUEUE {
            self.queue.pop_front();
        }
    }
    fn idle(&self) -> String {
        match &self.want { Want::All => "Listening to everything".into(), Want::Only(l) => format!("Listening to {} talkgroup{}", l.len(), if l.len() == 1 { "" } else { "s" }), Want::Asked => "Playing what you choose".into() }
    }
}

async fn play(me: &Discord, call: Arc<Call>, sign: &watch::Sender<Sign>) -> anyhow::Result<()> {
    use anyhow::Context;
    let host = me.0.host.get().context("not started")?;
    let (name, data) = host.audio(call.id).await.context("its audio is gone")?;
    let pcm = tokio::task::spawn_blocking(move || sm_audio::decode(&data, &name).map(|p| sm_audio::resample(&p, RATE))).await??;
    sign.send_modify(|s| s.playing = Some((call, Instant::now())));
    me.0.voice.play(pcm).await
}
impl Discord {
    /// A voice channel of our own. Its id is kept first of all, so it's cleaned up whatever happens next.
    pub(crate) async fn make_voice(&self, first: Option<&Call>) -> Result<(String, String), Fail> {
        let d = self.settings().ok_or(Fail::Gone)?;
        let label = first.map_or_else(|| "Scanner live".into(), name);
        let id = self.make(&d, json!({ "name": label, "type": rooms::VOICE })).await?;
        self.0.listen.reserve(&id);
        self.0.state.change(|s| s.made_voice.insert(id.clone()));
        Ok((id, label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_for_more_adds_and_playing_one_changes_nothing() {
        let one = Want::Only(vec![(1, 5)]);
        assert_eq!(one.clone().and(Want::Only(vec![(1, 5), (1, 6)])), Want::Only(vec![(1, 5), (1, 6)]));
        assert_eq!(one.clone().and(Want::Asked), one);
        assert_eq!(one.and(Want::All), Want::All);
        assert!(!Want::Asked.fits(&Call::default()));
    }
}
