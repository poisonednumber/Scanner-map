//! One message per incident, kept current: in the incidents channel and in every feed it fits.
//! With a thread for its calls and changes, and private messages for whoever follows it.

use crate::outbox::{Item, To};
use crate::rest::{Answer, Ask, Fail, File};
use crate::state::{Posted, Saved};
use crate::text::{cut, escape, mentions, stamp};
use crate::{Discord, feeds, locked, look, map};
use bytes::Bytes;
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::{Incident, IncidentEvent, config, db, now_ms};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

/// Something older isn't news; it gets no message of its own any more.
const NEWS_MS: i64 = 6 * 3_600_000;
/// Discord lets old messages change only now and then. Such a one mustn't hold up the others; it's tried again later.
const EDIT: Duration = Duration::from_secs(12);
const PICTURE: &str = "map.png";
/// Discord puts a thread away when it's been quiet for this many minutes. A new line brings it back.
const QUIET_MIN: i64 = 60;
/// A server can have only 1000 threads open. This is Discord's number for "no more".
const TOO_MANY_THREADS: i64 = 160_006;
/// Discord's ids count from the start of 2015.
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

#[derive(Default)]
pub struct Board {
    changed: Mutex<BTreeSet<i64>>,
    all: std::sync::atomic::AtomicBool,
    /// Held while quiet threads are put away.
    tidying: Arc<tokio::sync::Mutex<()>>,
}
impl Board {
    pub fn changed(&self, id: i64) {
        locked(&self.changed).insert(id);
    }
    /// Some news was missed, or the settings changed: look at everything open.
    pub fn all(&self) {
        self.all.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

pub async fn run(me: Discord) {
    me.0.incidents.all();
    let mut tidied: Option<Instant> = None;
    loop {
        tokio::time::sleep(me.0.pace.incidents).await;
        if tidied.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            me.0.state.tidy(now_ms());
            tidied = Some(Instant::now());
        }
        if let Err(e) = me.catch_up().await {
            tracing::warn!("Discord's incident messages: {e:#}");
        }
    }
}

struct Place {
    /// In the state file: "12" or "12@channel".
    key: String,
    channel: Option<String>,
    roles: Vec<String>,
}

impl Discord {
    async fn catch_up(&self) -> anyhow::Result<()> {
        let b = &self.0.incidents;
        if b.all.swap(false, std::sync::atomic::Ordering::Relaxed) {
            let since = now_ms() - NEWS_MS;
            let open: Vec<i64> = self.0.db.read_async(move |c| Ok(c.prepare("SELECT id FROM incidents WHERE closed_at IS NULL AND updated_at>?1")?.query_map([since], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).await?;
            let shown: Vec<i64> = self.0.state.read(|s| s.messages.iter().filter(|(_, p)| !p.closed).filter_map(|(k, _)| Saved::incident(k)).collect());
            locked(&b.changed).extend(open.into_iter().chain(shown));
        }
        let ids = std::mem::take(&mut *locked(&b.changed));
        let Some(d) = self.settings() else { return Ok(()) };
        for id in ids {
            // Read now, not when it changed: ten changes while waiting become one.
            let found = self.0.db.read_async(move |c| {
                let tgs: Vec<String> = c.prepare_cached("SELECT DISTINCT system_id||':'||tgid FROM calls WHERE incident_id=?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
                Ok(db::incident(c, id)?.map(|i| (i, tgs)))
            }).await?;
            let r = match &found {
                Some((i, tgs)) => self.show_everywhere(&d, i, tgs).await,
                None => self.take_down(&d, id).await,
            };
            match r {
                Ok(()) => self.fine("incidents"),
                Err(e) => {
                    self.trouble("incidents", &format!("Incident messages: {e}"));
                    if e.passes() {
                        b.changed(id);
                    }
                }
            }
        }
        Ok(())
    }

    /// Where an incident belongs: places that fit now, and those where it's shown already.
    fn places(&self, d: &config::Discord, i: &Incident, tgs: &[String]) -> Vec<Place> {
        let mut all = vec![];
        if d.incident_channel {
            all.push(Place { key: i.id.to_string(), channel: None, roles: vec![] });
        }
        for f in d.feeds.iter().filter(|f| feeds::incident_fits(f, i, tgs) && crate::text::is_id(&f.channel_id)) {
            let key = format!("{}@{}", i.id, f.channel_id);
            let roles = self.pings_now(d, f);
            match all.iter_mut().find(|p| p.key == key) {
                // Two feeds into one channel make one message.
                Some(p) => p.roles.extend(roles.into_iter().filter(|r| !p.roles.contains(r)).collect::<Vec<_>>()),
                None => all.push(Place { key, channel: Some(f.channel_id.clone()), roles }),
            }
        }
        let known: Vec<(String, String)> = self.0.state.read(|s| s.messages.iter().filter(|(k, _)| Saved::incident(k) == Some(i.id)).map(|(k, p)| (k.clone(), p.channel.clone())).collect());
        for (key, channel) in known {
            if !all.iter().any(|p| p.key == key) {
                all.push(Place { key, channel: Some(channel), roles: vec![] });
            }
        }
        all
    }

    async fn show_everywhere(&self, d: &config::Discord, i: &Incident, tgs: &[String]) -> Result<(), Fail> {
        let mut picture = None;
        let mut result = Ok(());
        for p in self.places(d, i, tgs) {
            let shut = format!("incidents in {}", p.channel.as_deref().unwrap_or("the incidents channel"));
            match self.show(d, i, &p, &mut picture).await {
                Ok(()) => self.fine(&shut),
                // One closed channel doesn't keep the others from getting it.
                Err(e @ (Fail::Forbidden(..) | Fail::Gone)) => self.trouble(&shut, &format!("Incidents can't be posted in {}: {e}", p.channel.as_deref().and_then(|c| self.0.rooms.channel(c)).map_or("a channel".into(), |c| format!("#{}", c.name)))),
                Err(e) => result = Err(e),
            }
        }
        result
    }

    async fn show(&self, d: &config::Discord, i: &Incident, p: &Place, picture: &mut Option<Option<File>>) -> Result<(), Fail> {
        let old = self.0.state.read(|s| s.messages.get(&p.key).cloned());
        let closed = i.closed_at.is_some();
        if old.is_none() && (closed || now_ms() - i.updated_at > NEWS_MS) {
            return Ok(());
        }
        let place = i.placement.as_ref().filter(|x| d.map_images && self.is_sure(x)).map(|x| format!("{:.5},{:.5},{}", x.lat, x.lon, i.priority));
        // Closing keeps the picture that's there.
        let place = if closed { old.as_ref().and_then(|o| o.picture.as_ref().map(|p| p.1.clone())) } else { place };
        let kept = old.as_ref().and_then(|o| o.picture.clone()).filter(|(_, at)| Some(at) == place.as_ref());
        let mut file = None;
        if kept.is_none() && place.is_some() {
            if picture.is_none() {
                *picture = Some(self.incident_map(i).await);
            }
            file = picture.clone().flatten();
        }
        let shows = kept.is_some() || file.is_some();
        let can = self.can(d);
        let mut body = json!({ "content": "", "allowed_mentions": mentions(&[]), "embeds": [look::incident_card(i, &can, shows.then_some(PICTURE))], "components": look::incident_buttons(i, &can) });
        let looks = format!("{:x}", fingerprint(&format!("{body}{place:?}")));
        if old.as_ref().is_some_and(|o| o.looks == looks) {
            return Ok(());
        }
        // Every picture that stays has to be named, or it's removed.
        body["attachments"] = match &kept { Some((id, _)) => json!([{ "id": id }]), None if file.is_some() => json!([{ "id": 0, "filename": PICTURE }]), None => json!([]) };
        let files: Vec<File> = file.into_iter().collect();
        let mut sent: Option<(String, Answer)> = None;
        if let Some(o) = &old {
            let r = self.0.rest.send(&d.bot_token, Ask::new(Method::PATCH, format!("/channels/{}/messages/{}", o.channel, o.message)).body(&body).files(files.clone()).patience(EDIT)).await;
            if matches!(r, Err(Fail::Gone)) {
                // Someone deleted it. It comes back only while there's news.
                self.0.state.change(|s| s.messages.remove(&p.key));
                if closed {
                    return Ok(());
                }
                if kept.is_some() {
                    self.changed_again(i.id);
                    return Ok(());
                }
            } else {
                sent = Some((o.channel.clone(), r));
            }
        }
        let (channel, answer) = match sent {
            Some(s) => s,
            None => {
                let channel = match &p.channel { Some(c) => c.clone(), None => self.room(d, "sm:incidents", "incidents", "One message per incident, kept up to date", "Scanner Map").await? };
                if !p.roles.is_empty() {
                    body["content"] = p.roles.iter().filter_map(|r| look::ping(r)).collect::<Vec<_>>().join(" ").into();
                    body["allowed_mentions"] = mentions(&p.roles);
                }
                body["nonce"] = format!("i{:x}", fingerprint(&format!("{}{}{}", p.key, i.opened_at, looks))).into();
                body["enforce_nonce"] = true.into();
                let r = self.post(d, &channel, &body, files).await;
                if matches!(r, Err(Fail::Gone)) && p.channel.is_none() {
                    self.0.rooms.forget();
                    self.changed_again(i.id);
                    return Ok(());
                }
                (channel, r)
            }
        };
        let v = answer?;
        let id = |v: &Value| v["id"].as_str().map(str::to_string);
        let shown = place.zip(kept.map(|k| k.0).or_else(|| id(&v["attachments"][0])));
        let posted = Posted {
            channel, message: id(&v).or_else(|| old.as_ref().map(|o| o.message.clone())).unwrap_or_default(), thread: old.and_then(|o| o.thread),
            picture: shown.map(|(at, id)| (id, at)), looks, closed, at: now_ms(),
        };
        self.0.state.change(|s| s.messages.insert(p.key.clone(), posted));
        Ok(())
    }
    fn changed_again(&self, id: i64) {
        self.0.incidents.changed(id);
    }

    /// The incident was deleted here, so its messages go too.
    async fn take_down(&self, d: &config::Discord, id: i64) -> Result<(), Fail> {
        let all: Vec<(String, Posted)> = self.0.state.read(|s| s.messages.iter().filter(|(k, _)| Saved::incident(k) == Some(id)).map(|(k, p)| (k.clone(), p.clone())).collect());
        for (key, p) in all {
            match self.0.rest.send(&d.bot_token, Ask::new(Method::DELETE, format!("/channels/{}/messages/{}", p.channel, p.message))).await {
                Err(e) if e.passes() => return Err(e),
                _ => { self.0.state.change(|s| s.messages.remove(&key)); }
            }
        }
        self.0.state.unfollow(None, id);
        Ok(())
    }

    /// The thread under an incident's message. Fails with "later" until that message is there.
    pub(crate) async fn thread(&self, d: &config::Discord, id: i64) -> Result<String, Fail> {
        let key = id.to_string();
        let Some(p) = self.0.state.read(|s| s.messages.get(&key).cloned()) else {
            let open = self.0.db.read_async(move |c| Ok(db::incident(c, id)?.is_some_and(|i| i.closed_at.is_none() && now_ms() - i.updated_at < NEWS_MS))).await.unwrap_or(false);
            return Err(if open && d.incident_channel { Fail::Later(Duration::from_secs(1)) } else { Fail::Gone });
        };
        if let Some(t) = p.thread {
            return Ok(t);
        }
        let i = self.0.db.read_async(move |c| db::incident(c, id)).await.ok().flatten().ok_or(Fail::Gone)?;
        let name = crate::text::plain(&look::incident_title(&i), 95);
        let made = self.0.rest.post(&d.bot_token, format!("/channels/{}/messages/{}/threads", p.channel, p.message), &json!({ "name": name, "auto_archive_duration": QUIET_MIN })).await;
        let thread = match made {
            Ok(v) => v["id"].as_str().unwrap_or_default().to_string(),
            // There's one already (an answer got lost). It has the message's own number.
            Err(Fail::Refused(_, _, 160_004)) => p.message.clone(),
            Err(e @ Fail::Refused(_, _, TOO_MANY_THREADS)) => return Err(if self.make_room(d).await? { Fail::Later(Duration::from_secs(5)) } else { e }),
            Err(e) => return Err(e),
        };
        self.0.state.change(|s| if let Some(p) = s.messages.get_mut(&key) { p.thread = Some(thread.clone()) });
        Ok(thread)
    }

    /// Puts the bot's own quiet threads away, longest quiet first. Nothing in them is lost. False when there are none.
    async fn make_room(&self, d: &config::Discord) -> Result<bool, Fail> {
        let Ok(turn) = self.0.incidents.tidying.clone().try_lock_owned() else { return Ok(true) };
        self.load_rooms(d).await?;
        let v = self.0.rest.get(&d.bot_token, format!("/guilds/{}/threads/active", d.guild_id)).await?;
        let quiet = quiet_threads(&v, &self.0.rooms.me(), now_ms());
        if quiet.is_empty() {
            return Ok(false);
        }
        tracing::info!("Discord has no room for more threads, so {} quiet ones are put away", quiet.len());
        let (me, token) = (self.clone(), d.bot_token.clone());
        tokio::spawn(async move {
            let _turn = turn;
            for id in quiet {
                match me.0.rest.send(&token, Ask::new(Method::PATCH, format!("/channels/{id}")).body(&json!({ "archived": true }))).await {
                    Ok(_) | Err(Fail::Gone) => {}
                    Err(e) => return tracing::warn!("Discord: a quiet thread couldn't be put away: {e}"),
                }
            }
        });
        Ok(true)
    }

    /// A line in the incident's history: into its thread, and to its followers.
    pub(crate) fn log(&self, e: &IncidentEvent) {
        let Some(d) = self.settings() else { return };
        let icon = match e.kind.as_str() { "opened" | "reopened" => "🆕", "closed" => "✅", "priority" => "⚠️", "location" => "📍", "merged" => "🔗", "progress" => "✔️", "unit" => "🚒", _ => "•" };
        let line = format!("{} {icon} {}", stamp(e.at, "T"), escape(&cut(&e.text, 400)));
        if d.incident_threads && d.incident_channel {
            self.push(To::Thread(e.incident_id), Item { text: line.clone(), ..Default::default() });
        }
        let followers = self.0.state.followers(e.incident_id);
        if followers.is_empty() {
            return;
        }
        let buttons = look::row(vec![look::button(2, "Stop following", format!("unfollow:{}", e.incident_id))]);
        for channel in followers {
            self.push(To::Channel(channel), Item { text: format!("**Incident {}** {line}", e.incident_id), buttons: Some(buttons.clone()), ..Default::default() });
        }
        if e.kind == "closed" {
            self.0.state.unfollow(None, e.incident_id);
        }
    }

    /// Sure enough to put a pin there, by the same rule as the website.
    pub(crate) fn is_sure(&self, p: &sm_core::Placement) -> bool {
        p.confidence >= self.0.cfg.get().geo.min_confidence && (p.lat != 0.0 || p.lon != 0.0)
    }
    async fn incident_map(&self, i: &Incident) -> Option<File> {
        let p = i.placement.as_ref()?;
        self.picture(vec![map::Pin { lat: p.lat, lon: p.lon, color: look::color(Some(i.priority)), radius_m: p.radius_m, label: String::new() }]).await
    }
    pub(crate) async fn picture(&self, pins: Vec<map::Pin>) -> Option<File> {
        let path = self.0.cfg.data_dir().join("gazetteer.db");
        let drawn = tokio::task::spawn_blocking(move || map::draw(&path, &pins)).await;
        match drawn {
            Ok(Ok(png)) => png.map(|b| File { name: PICTURE.into(), data: Bytes::from(b) }),
            Ok(Err(e)) => { tracing::warn!("A map picture couldn't be drawn: {e:#}"); None }
            Err(_) => None,
        }
    }
}

/// The same for the same text, also after a restart.
pub fn fingerprint(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// From Discord's list of open threads: ours without a word for as long as it takes to be put away, longest quiet first.
fn quiet_threads(v: &Value, me: &str, now: i64) -> Vec<String> {
    let number = |v: &Value| v.as_str().and_then(|s| s.parse::<i64>().ok());
    let mut quiet: Vec<(i64, &str)> = v["threads"].as_array().into_iter().flatten().filter(|t| t["owner_id"].as_str() == Some(me)).filter_map(|t| {
        let last = number(&t["last_message_id"]).max(number(&t["id"]))?;
        Some(((last >> 22) + DISCORD_EPOCH_MS, t["id"].as_str()?))
    }).filter(|(at, _)| now - at > QUIET_MIN * 60_000).collect();
    quiet.sort_unstable();
    quiet.into_iter().map(|(_, id)| id.to_string()).collect()
}
