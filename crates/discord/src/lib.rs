//! Everything Scanner Map does on Discord: channels with calls, live incident messages, feeds, slash commands,
//! buttons and Listen Live. Handing something over never waits, so Discord can be slow or down without
//! holding up a call.

mod answers;
mod buttons;
mod clean;
mod commands;
mod digest;
mod feeds;
mod fix;
mod gateway;
mod groups;
mod naming;
mod organize;
mod incidents;
mod listen;
mod look;
mod map;
mod outbox;
mod query;
mod rest;
mod rooms;
mod setup;
mod sign;
mod state;
mod talk;
mod text;
mod voice;

pub use digest::Note;
pub use voice::{Place, Voice};

use anyhow::Result;
use bytes::Bytes;
use sm_core::{Bus, Call, ConfigStore, Db, Event, Priority, config, events::AlertHit, now_ms};
use sm_storage::examples::{Fix, Fixed};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

/// What the bot needs from the rest of the program.
#[async_trait::async_trait]
pub trait Host: Send + Sync {
    /// Someone says what was really said in a call.
    async fn fix(&self, fix: Fix) -> Result<Fixed>;
    /// The alert rules were changed in the database.
    fn rules_changed(&self);
    /// A call's recording and its file name, wherever it's kept.
    async fn audio(&self, call: i64) -> Option<(String, Bytes)>;
    /// Where anyone with the link hears these calls. None without a public address.
    fn clip(&self, calls: &[i64]) -> Option<String>;
}

pub struct Parts {
    pub cfg: ConfigStore,
    pub db: Db,
    pub bus: Bus,
    pub ai: sm_ai::Ai,
    pub cad: sm_cad::Cad,
}

/// How patient the bot is. Tests use shorter times.
#[derive(Debug, Clone)]
pub struct Pace {
    /// Between two looks at changed incidents.
    pub incidents: Duration,
    /// Nobody in the voice channel for this long: leave.
    pub alone: Duration,
    /// For Discord to let the bot into a voice channel.
    pub join: Duration,
    /// Between two changes of a voice channel's status.
    pub status: Duration,
    /// Silence before the status says so.
    pub lull: Duration,
    /// Two new names per channel within this time.
    pub names: Duration,
    /// An alert waits this long for its call to be posted, to link to it.
    pub posted: Duration,
}
impl Default for Pace {
    fn default() -> Self {
        let s = Duration::from_secs;
        Self { incidents: Duration::from_millis(2500), alone: s(60), join: s(15), status: s(1), lull: s(4), names: s(605), posted: s(8) }
    }
}

/// Rules look at a call at the same moment, so a few are enough.
const ALERTS_KNOWN: usize = 200;

#[derive(Clone)]
pub struct Discord(Arc<Inner>);
struct Inner {
    cfg: ConfigStore,
    db: Db,
    bus: Bus,
    ai: sm_ai::Ai,
    cad: sm_cad::Cad,
    rest: rest::Rest,
    pace: Pace,
    voice: Box<dyn Voice>,
    host: OnceLock<Arc<dyn Host>>,
    state: state::Store,
    rooms: rooms::Rooms,
    outbox: outbox::Outbox,
    link: gateway::Link,
    listen: listen::Listen,
    incidents: incidents::Board,
    searches: Mutex<VecDeque<(u64, query::Search)>>,
    people: Mutex<HashMap<(String, &'static str), VecDeque<Instant>>>,
    summary: Mutex<Option<digest::Digest>>,
    /// The latest calls that were alerted about.
    alerted: Mutex<VecDeque<i64>>,
    /// What's wrong right now, in words for the settings page.
    problems: Mutex<BTreeMap<String, String>>,
    /// Channels that would move to another category, until somebody says yes or no.
    waiting: Mutex<Option<usize>>,
    /// Channels are moved, renamed and ordered by one at a time.
    organizing: tokio::sync::Mutex<()>,
}

/// With two TLS engines in one program (S3 brings a second), secure web sockets panic unless one is chosen.
/// Chosen already is fine.
pub fn choose_encryption() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Discord {
    pub fn new(p: Parts) -> Result<Self> {
        Self::at(p, rest::API, Box::new(voice::Radio::default()), Pace::default())
    }
    /// With another address for Discord and another voice, for tests.
    pub fn at(p: Parts, api: &str, voice: Box<dyn Voice>, pace: Pace) -> Result<Self> {
        let state = state::Store::open(&p.cfg.data_dir().join("discord.json"));
        Ok(Self(Arc::new(Inner {
            cfg: p.cfg, db: p.db, bus: p.bus, ai: p.ai, cad: p.cad, rest: rest::Rest::new(api)?, pace, voice, host: OnceLock::new(), state,
            rooms: Default::default(), outbox: Default::default(), link: Default::default(), listen: Default::default(), incidents: Default::default(),
            searches: Mutex::default(), people: Mutex::default(), summary: Mutex::default(), alerted: Mutex::default(), problems: Mutex::default(), waiting: Mutex::default(), organizing: Default::default(),
        })))
    }

    /// Starts the work in the background. Does nothing on Discord until it's switched on in the settings.
    pub fn start(&self, host: Arc<dyn Host>) {
        choose_encryption();
        if self.0.host.set(host).is_err() {
            return;
        }
        // Listening starts now, not when the task first runs, so nothing sent right after this is missed.
        let events = self.0.bus.subscribe();
        let me = || self.clone();
        tokio::spawn(hear(me(), events));
        tokio::spawn(listen::run(me()));
        tokio::spawn(gateway::run(me()));
        tokio::spawn(incidents::run(me()));
        tokio::spawn(changes(me()));
        tokio::spawn(organize::run(me()));
    }
    /// Leaves the voice channel, and removes it when the bot made it.
    pub async fn stop(&self) {
        if self.0.host.get().is_some() {
            let _ = tokio::time::timeout(Duration::from_secs(4), self.0.listen.stop()).await;
        }
    }

    fn settings(&self) -> Option<config::Discord> {
        Some(self.0.cfg.get().notify.discord.clone()).filter(|d| d.enabled && !d.bot_token.is_empty() && text::is_id(&d.guild_id))
    }
    fn can(&self, d: &config::Discord) -> look::Can {
        let cfg = self.0.cfg.get();
        look::Can { fix: d.commands && cfg.speech.training.enabled && cfg.speech.training.discord, ..look::Can::new(d, &cfg.web.public_url) }
    }
    /// What stops the bot from doing its work, while it's switched on.
    pub fn problems(&self) -> Vec<String> {
        if self.0.cfg.get().notify.discord.enabled { locked(&self.0.problems).values().cloned().collect() } else { vec![] }
    }
    fn trouble(&self, what: &str, why: &str) {
        let before = locked(&self.0.problems).insert(what.into(), why.into());
        if before.as_deref() != Some(why) {
            tracing::warn!("Discord: {why}");
        }
    }
    fn fine(&self, what: &str) {
        locked(&self.0.problems).remove(what);
    }
    /// Counts one use; false when this person did it too often.
    fn allow(&self, person: &str, what: &'static str, times: usize, within: Duration) -> bool {
        let mut all = locked(&self.0.people);
        if all.len() > 5000 {
            all.retain(|_, l| l.back().is_some_and(|t| t.elapsed() < Duration::from_secs(3600)));
        }
        let list = all.entry((person.into(), what)).or_default();
        while list.front().is_some_and(|t| t.elapsed() >= within) {
            list.pop_front();
        }
        if list.len() >= times {
            return false;
        }
        list.push_back(Instant::now());
        true
    }

    /// A call that was just transcribed. Returns at once.
    pub fn call(&self, call: &Call) {
        let Some(d) = self.settings().filter(|_| !call.transcript.is_empty()) else { return };
        let said = talk::Said::of(call);
        let item = |roles| outbox::Item { said: Some(said.clone()), roles, ..Default::default() };
        if d.talkgroup_channels && self.has_channel(&d, call.system_id, call.tgid) {
            self.push(outbox::To::Talkgroup(call.system_id, call.tgid), item(vec![]));
        }
        for f in d.feeds.iter().filter(|f| feeds::call_fits(f, call)) {
            self.push(outbox::To::Channel(f.channel_id.clone()), item(self.pings_now(&d, f)));
        }
        if let Some(i) = call.incident_id.filter(|_| d.incident_threads && d.incident_channel) {
            self.push(outbox::To::Thread(i), item(vec![]));
        }
    }
    fn pings_now(&self, d: &config::Discord, f: &config::DiscordFeed) -> Vec<String> {
        let now = sm_core::clock::local(&self.0.cfg.get().site.timezone, now_ms(), "%H:%M");
        if feeds::is_quiet(&f.quiet_hours, &now) { vec![] } else { self.pings(d, &f.ping_roles) }
    }

    fn alert(&self, a: &AlertHit, call: Option<Call>) {
        let Some(d) = self.settings().filter(|d| d.alerts_channel) else { return };
        let can = self.can(&d);
        if let Some(c) = call.as_ref().filter(|c| can.detailed && !c.transcript.is_empty()) {
            // Several rules with words in the same call would all say the same.
            if !c.keywords.is_empty() && !self.first_alert(c.id) {
                return;
            }
            let (me, a, c) = (self.clone(), a.clone(), c.clone());
            tokio::spawn(async move {
                let jump = me.posted(&d, &c).await;
                let card = talk::alert(&c, &a.title, a.at, jump.as_deref(), &can, &|calls| me.clip(&d, calls));
                me.push(outbox::To::Alerts, outbox::Item { card: Some(card), ..Default::default() });
            });
            return;
        }
        let urgent = call.is_some_and(|c| c.emergency || c.priority == Some(Priority::P1));
        let link = a.incident_id.and_then(|i| can.link("incidents", i)).or_else(|| a.call_id.and_then(|c| can.link("calls", c)));
        let card = serde_json::json!({ "title": text::cut(&text::escape(&a.title), 250), "description": text::cut(&text::escape(&a.body), 1000), "url": link,
            "color": if urgent { 0xE5484D } else { 0xF2A33A }, "footer": { "text": text::plain(&a.rule_name, 100) } });
        self.push(outbox::To::Alerts, outbox::Item { card: Some(card), ..Default::default() });
    }
    fn first_alert(&self, call: i64) -> bool {
        let mut told = locked(&self.0.alerted);
        if told.contains(&call) {
            return false;
        }
        told.push_back(call);
        if told.len() > ALERTS_KNOWN {
            told.pop_front();
        }
        true
    }
    /// Where a call is posted. An alert goes out first, so its call gets a moment to arrive.
    async fn posted(&self, d: &config::Discord, c: &Call) -> Option<String> {
        let will_be = d.talkgroup_channels && self.has_channel(d, c.system_id, c.tgid) || d.feeds.iter().any(|f| feeds::call_fits(f, c));
        let until = Instant::now() + if will_be { self.0.pace.posted } else { Duration::ZERO };
        loop {
            let at = self.0.state.message(&d.guild_id, Some(c.id), None);
            if at.is_some() || Instant::now() >= until {
                return at;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

async fn hear(me: Discord, mut events: tokio::sync::broadcast::Receiver<Event>) {
    loop {
        match events.recv().await {
            Ok(Event::CallAdded(c)) if me.0.listen.wants(&c) => {
                let (system, tgid) = (c.system_id, c.tgid);
                let muted = me.0.db.read_async(move |x| Ok(sm_core::db::talkgroup(x, system, tgid)?.is_some_and(|t| t.muted))).await.unwrap_or(false);
                if !muted {
                    me.0.listen.call(c);
                }
            }
            Ok(Event::IncidentUpdated(i)) => me.0.incidents.changed(i.id),
            Ok(Event::IncidentRemoved { id }) => me.0.incidents.changed(id),
            Ok(Event::IncidentLog(e)) => me.log(&e),
            Ok(Event::Alert(a)) => {
                let id = a.call_id;
                let call = me.0.db.read_async(move |c| Ok(match id { Some(id) => sm_core::db::call(c, id)?, None => None })).await.ok().flatten();
                me.alert(&a, call);
            }
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => me.0.incidents.all(),
            Err(RecvError::Closed) => return,
        }
    }
}

fn sort(me: &Discord) {
    let me = me.clone();
    tokio::spawn(async move { me.regroup().await; me.tidy().await });
}

/// New settings are a reason to try again what was refused.
async fn changes(me: Discord) {
    let mut settings = me.0.cfg.watch();
    let mut before = settings.borrow_and_update().notify.discord.clone();
    sort(&me);
    while settings.changed().await.is_ok() {
        let now = settings.borrow_and_update().notify.discord.clone();
        if now == before {
            continue;
        }
        if (&now.guild_id, &now.bot_token) != (&before.guild_id, &before.bot_token) {
            me.0.rooms.forget();
        }
        // Whoever changes it means it.
        if now.talkgroup_groups != before.talkgroup_groups {
            me.0.state.change(|s| s.agreed = groups::choice(&now));
        }
        before = now;
        me.0.rest.forgive();
        me.0.outbox.reopen();
        locked(&me.0.problems).retain(|k, _| k == "gateway" || k == "server");
        me.0.incidents.all();
        sort(&me);
    }
}
