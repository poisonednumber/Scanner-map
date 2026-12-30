//! Messages on their way out. Handing one over never waits; each channel has its own line, and what piles up
//! while Discord is slow or away is joined into fewer messages.

use crate::rest::{Answer, Ask, Fail, File};
use crate::talk::{self, Said};
use crate::text::{cut, is_id, mentions};
use crate::Discord;
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::{config, now_ms};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::Duration;
use tokio::time::Instant;

/// Room for the "not shown" line and the pings within Discord's 2000.
const MAX_TEXT: usize = 1800;
const MAX_CARDS: usize = 5;
/// All cards of a message together; Discord takes 6000.
const MAX_CARD_TEXT: usize = 5500;
const MAX_WAITING: usize = 60;
const TOO_OLD: Duration = Duration::from_secs(30 * 60);
/// What arrives within this goes together.
const GATHER: Duration = Duration::from_millis(1500);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// A channel that turned us away is left alone this long.
const SHUT: Duration = Duration::from_secs(300);
const PING_EVERY: Duration = Duration::from_secs(60);
/// A message this old is left as it is.
const TALK_OVER: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum To {
    Talkgroup(i64, i64),
    Alerts,
    Channel(String),
    /// The thread under an incident's message, made when first needed.
    Thread(i64),
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub text: String,
    pub card: Option<Value>,
    pub buttons: Option<Value>,
    /// A call, shown as part of a conversation. The rest is empty then.
    pub said: Option<Said>,
    pub roles: Vec<String>,
}
struct Waiting {
    item: Item,
    since: Instant,
}
#[derive(Default)]
struct Line {
    items: VecDeque<Waiting>,
    dropped: usize,
    pinged: Option<Instant>,
    shut_until: Option<Instant>,
    busy: bool,
}
/// The last message of a place, while it can still grow.
#[derive(Clone)]
struct Talk {
    channel: String,
    message: String,
    said: Vec<Said>,
    at: Instant,
}
#[derive(Default)]
pub struct Outbox {
    lines: Mutex<HashMap<To, Line>>,
    talks: Mutex<HashMap<To, Talk>>,
}

#[derive(Default)]
struct Batch {
    items: Vec<Item>,
    dropped: usize,
    oldest: Option<Instant>,
    roles: Vec<String>,
}

impl Outbox {
    fn lines(&self) -> std::sync::MutexGuard<'_, HashMap<To, Line>> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The message these calls carry on. Anything else said there since ends it.
    fn talk(&self, to: &To, next: &[Said]) -> Option<Talk> {
        let t = crate::locked(&self.talks).get(to).filter(|t| t.at.elapsed() < TALK_OVER).cloned()?;
        let mut all = t.said.clone();
        for s in next {
            if !talk::goes_on(&all, s) {
                return None;
            }
            all.push(s.clone());
        }
        Some(Talk { said: all, ..t })
    }
    fn remember(&self, to: &To, talk: Option<Talk>) {
        let mut talks = crate::locked(&self.talks);
        talks.retain(|_, t| t.at.elapsed() < TALK_OVER);
        match talk {
            Some(t) => { talks.insert(to.clone(), t); }
            None => { talks.remove(to); }
        }
    }
    /// True when someone has to start emptying this line.
    fn add(&self, to: &To, item: Item, now: Instant) -> bool {
        let mut lines = self.lines();
        let line = lines.entry(to.clone()).or_default();
        if line.shut_until.is_some_and(|t| t > now) {
            return false;
        }
        line.shut_until = None;
        line.items.push_back(Waiting { item, since: now });
        if line.items.len() > MAX_WAITING {
            line.items.pop_front();
            line.dropped += 1;
        }
        !std::mem::replace(&mut line.busy, true)
    }
    /// As much as fits one message. None: nothing left, and the line is closed.
    fn take(&self, to: &To, now: Instant) -> Option<Batch> {
        let mut lines = self.lines();
        let line = lines.get_mut(to)?;
        while line.items.front().is_some_and(|w| now - w.since > TOO_OLD) {
            line.items.pop_front();
            line.dropped += 1;
        }
        let mut b = Batch::default();
        let mut said: Vec<Said> = vec![];
        let (mut chars, mut cards, mut on_cards) = (0, 0, 0);
        while let Some(w) = line.items.front() {
            chars += w.item.text.chars().count() + 1;
            cards += usize::from(w.item.card.is_some());
            on_cards += w.item.card.as_ref().map_or(0, card_text);
            let fits = match &w.item.said {
                Some(s) => said.len() == b.items.len() && talk::goes_on(&said, s),
                None => said.is_empty() && chars <= MAX_TEXT && cards <= MAX_CARDS && on_cards <= MAX_CARD_TEXT,
            };
            if !b.items.is_empty() && !fits {
                break;
            }
            said.extend(w.item.said.clone());
            b.oldest.get_or_insert(w.since);
            b.items.extend(line.items.pop_front().map(|w| w.item));
        }
        if b.items.is_empty() {
            line.busy = false;
            // Kept while it holds something to remember.
            if line.pinged.is_none_or(|t| now - t > PING_EVERY) && line.shut_until.is_none() {
                lines.remove(to);
            }
            return None;
        }
        b.dropped = std::mem::take(&mut line.dropped);
        let mut roles: Vec<String> = b.items.iter().flat_map(|i| i.roles.clone()).collect();
        roles.sort();
        roles.dedup();
        if !roles.is_empty() && line.pinged.is_none_or(|t| now - t >= PING_EVERY) {
            line.pinged = Some(now);
            b.roles = roles;
        }
        Some(b)
    }
    fn shut(&self, to: &To, now: Instant) {
        let mut lines = self.lines();
        let line = lines.entry(to.clone()).or_default();
        line.items.clear();
        line.dropped = 0;
        line.shut_until = Some(now + SHUT);
    }
    pub fn reopen(&self) {
        self.lines().values_mut().for_each(|l| l.shut_until = None);
    }
    pub fn waiting(&self) -> usize {
        self.lines().values().map(|l| l.items.len()).sum()
    }
}

/// Letters of a card, as Discord counts them.
fn card_text(c: &Value) -> usize {
    [&c["title"], &c["description"], &c["footer"]["text"]].into_iter().filter_map(Value::as_str).map(|s| s.encode_utf16().count()).sum()
}

impl Batch {
    fn said(&self) -> Vec<Said> {
        self.items.iter().filter_map(|i| i.said.clone()).collect()
    }
    fn body(&self) -> Value {
        let mut parts: Vec<String> = vec![];
        if !self.roles.is_empty() {
            parts.push(self.roles.iter().map(|r| format!("<@&{r}>")).collect::<Vec<_>>().join(" "));
        }
        if self.dropped > 0 {
            parts.push(format!("-# {} earlier not shown", self.dropped));
        }
        parts.extend(self.items.iter().map(|i| i.text.clone()).filter(|t| !t.is_empty()));
        let cards: Vec<&Value> = self.items.iter().filter_map(|i| i.card.as_ref()).collect();
        // Buttons belong to one incident; joined messages only keep them when they all have the same.
        let buttons = self.items.first().and_then(|f| f.buttons.as_ref()).filter(|b| self.items.iter().all(|i| i.buttons.as_ref() == Some(b)));
        json!({
            "content": cut(&parts.join("\n"), 2000), "embeds": cards, "components": buttons.map_or(json!([]), Clone::clone),
            "allowed_mentions": mentions(&self.roles), "nonce": format!("{:x}{:08x}", now_ms(), rand::random::<u32>()), "enforce_nonce": true,
        })
    }
}

impl Discord {
    /// Never waits and never fails.
    pub(crate) fn push(&self, to: To, item: Item) {
        if self.0.outbox.add(&to, item, Instant::now()) {
            let me = self.clone();
            tokio::spawn(async move { me.empty(to).await });
        }
    }

    async fn empty(&self, to: To) {
        while let Some(batch) = self.0.outbox.take(&to, Instant::now()) {
            let Some(d) = self.settings() else { continue };
            if let Err(e) = self.deliver(&d, &to, &batch).await {
                self.0.outbox.shut(&to, Instant::now());
                self.trouble(&to.trouble_key(), &format!("{}: {e}", self.place(&to)));
            } else {
                self.fine(&to.trouble_key());
            }
            tokio::time::sleep(GATHER).await;
        }
    }
    fn place(&self, to: &To) -> String {
        match to {
            To::Talkgroup(s, t) => format!("The channel for talkgroup {t} of system {s}"),
            To::Alerts => "The alerts channel".into(),
            To::Thread(_) => "Threads for incidents".into(),
            To::Channel(id) => self.0.rooms.channel(id).map_or_else(|| format!("Channel {id}"), |c| format!("#{}", c.name)),
        }
    }

    /// A new message, or the last one again with these calls added.
    async fn shape(&self, d: &config::Discord, batch: &Batch, talk: Option<&Talk>) -> (Value, Vec<File>) {
        let mut body = batch.body();
        let new = batch.said();
        let said = talk.map_or(&new, |t| &t.said);
        if said.is_empty() {
            return (body, vec![]);
        }
        let can = self.can(d);
        body["embeds"] = json!([talk::card(said, &can, &|calls| self.clip(d, calls))]);
        let (listen, files) = self.recording(d, said).await;
        body["components"] = talk::buttons(said, &can, listen);
        // Replaces the recording that was there.
        body["attachments"] = files.iter().enumerate().map(|(id, f)| json!({ "id": id, "filename": f.name })).collect();
        (body, files)
    }

    /// Keeps at one message until it's there, it's too old, or Discord says no.
    async fn deliver(&self, d: &config::Discord, to: &To, batch: &Batch) -> Result<(), Fail> {
        let new = batch.said();
        // A changed message rings nobody, so whoever is to be pinged gets a new one.
        let mut talk = if new.is_empty() || !batch.roles.is_empty() { None } else { self.0.outbox.talk(to, &new) };
        let (mut body, mut files) = self.shape(d, batch, talk.as_ref()).await;
        let mut pause = Duration::from_secs(2);
        let mut remade = false;
        loop {
            let sent = match &talk {
                Some(t) => self.0.rest.send(&d.bot_token, Ask::new(Method::PATCH, format!("/channels/{}/messages/{}", t.channel, t.message)).body(&body).files(files.clone())).await.map(|v| (t.channel.clone(), v)),
                None => match self.address(d, to).await {
                    Ok(channel) => self.post(d, &channel, &body, files.clone()).await.map(|v| (channel, v)),
                    Err(e) => Err(e),
                },
            };
            match sent {
                Ok((channel, v)) => {
                    let said = talk.map_or(new, |t| t.said);
                    let message = v["id"].as_str().unwrap_or_default().to_string();
                    if is_id(&message) {
                        self.0.state.said(to, &channel, &message, said.iter().map(|s| s.call));
                    }
                    self.0.outbox.remember(to, (!said.is_empty() && is_id(&message)).then(|| Talk { channel, message, said, at: Instant::now() }));
                    return Ok(());
                }
                Err(Fail::Refused(413, ..)) if !files.is_empty() => {
                    files.clear();
                    body["attachments"] = json!([]);
                }
                // Someone deleted the message: what's new gets its own.
                Err(Fail::Gone) if talk.is_some() => {
                    talk = None;
                    (body, files) = self.shape(d, batch, None).await;
                }
                // A channel of ours was deleted: read the list again, which makes a new one.
                Err(Fail::Gone) if !remade && !matches!(to, To::Channel(_)) => {
                    remade = true;
                    match to {
                        To::Thread(i) => self.0.state.change(|s| if let Some(p) = s.messages.get_mut(&i.to_string()) { p.thread = None }),
                        _ => self.0.rooms.forget(),
                    }
                }
                // The incident's message is gone for good, and its thread with it.
                Err(Fail::Gone) if matches!(to, To::Thread(_)) => return Ok(()),
                Err(e) if e.passes() => {
                    if batch.oldest.is_some_and(|t| t.elapsed() > TOO_OLD) || self.settings().is_none() {
                        return Ok(());
                    }
                    let asked = if let Fail::Later(t) = e { t } else { Duration::ZERO };
                    tokio::time::sleep(pause.max(asked)).await;
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
                Err(e) => return Err(e),
            }
        }
    }
    pub(crate) async fn post(&self, d: &config::Discord, channel: &str, body: &Value, files: Vec<File>) -> Answer {
        self.0.rest.send(&d.bot_token, Ask::new(Method::POST, format!("/channels/{channel}/messages")).body(body).files(files)).await
    }

    async fn address(&self, d: &config::Discord, to: &To) -> Result<String, Fail> {
        match to {
            To::Channel(id) if is_id(id) => Ok(id.clone()),
            To::Channel(_) => Err(Fail::Gone),
            To::Alerts => self.room(d, "sm:alerts", "alerts", "Alerts from Scanner Map", "Scanner Map").await,
            To::Thread(i) => self.thread(d, *i).await,
            To::Talkgroup(system, tgid) => {
                let (s, t) = (*system, *tgid);
                let (tg, name) = self.talkgroup(s, t).await?;
                let (group, called) = (self.group_of(d, &tg, &name), crate::naming::channel(d, &tg, t));
                let label = if tg.label.is_empty() { format!("tg {t}") } else { tg.label };
                let id = self.room_called(d, &format!("sm:tg:{s}:{t}"), &label, &called, &format!("{} ({name})", tg.name), &group).await?;
                self.wake(d, &id, &group).await?;
                Ok(id)
            }
        }
    }

}

impl To {
    /// What a warning is filed under. Threads fail and recover together, and most never get another message to clear their own.
    fn trouble_key(&self) -> String {
        if let To::Thread(_) = self { "threads".into() } else { format!("{self:?}") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(n: usize) -> Item {
        Item { text: format!("call {n} {}", "x".repeat(100)), ..Default::default() }
    }

    #[test]
    fn a_flood_becomes_a_few_full_messages_and_says_what_is_missing() {
        let (o, to, now) = (Outbox::default(), To::Talkgroup(1, 2), Instant::now());
        let started = (0..500).filter(|n| o.add(&to, item(*n), now)).count();
        assert_eq!(started, 1, "one worker per channel");
        let mut sent = vec![];
        while let Some(b) = o.take(&to, now) {
            let body = b.body();
            assert!(body["content"].as_str().unwrap().chars().count() <= 2000);
            sent.push(b);
        }
        assert_eq!(sent.iter().map(|b| b.items.len()).sum::<usize>(), MAX_WAITING);
        assert_eq!(sent[0].dropped, 440);
        assert!(sent[0].body()["content"].as_str().unwrap().starts_with("-# 440 earlier not shown"));
        assert!(sent.len() <= 4, "{} messages", sent.len());
        assert!(o.lines().is_empty());
    }

    #[test]
    fn pings_come_once_a_minute_and_only_for_the_chosen_roles() {
        let (o, to, now) = (Outbox::default(), To::Alerts, Instant::now());
        let ping = || Item { text: "@everyone".into(), roles: vec!["300001".into()], ..Default::default() };
        o.add(&to, ping(), now);
        let first = o.take(&to, now).unwrap().body();
        assert_eq!(first["allowed_mentions"], json!({ "parse": [], "roles": ["300001"] }));
        assert!(first["content"].as_str().unwrap().starts_with("<@&300001>"));
        o.add(&to, ping(), now);
        assert_eq!(o.take(&to, now).unwrap().body()["allowed_mentions"]["roles"], json!([]));
        assert!(o.take(&to, now).is_none());
        o.add(&to, ping(), now + PING_EVERY);
        assert_eq!(o.take(&to, now + PING_EVERY).unwrap().roles.len(), 1);
    }

    #[test]
    fn long_alerts_are_spread_over_messages() {
        let (o, to, now) = (Outbox::default(), To::Alerts, Instant::now());
        for _ in 0..4 {
            o.add(&to, Item { card: Some(json!({ "title": "t", "description": "x".repeat(2000) })), ..Default::default() }, now);
        }
        let sizes: Vec<usize> = std::iter::from_fn(|| o.take(&to, now)).map(|b| b.items.len()).collect();
        assert_eq!(sizes, [2, 2]);
    }

    #[test]
    fn a_shut_channel_takes_nothing_until_it_reopens() {
        let (o, to, now) = (Outbox::default(), To::Alerts, Instant::now());
        o.shut(&to, now);
        assert!(!o.add(&to, item(1), now) && o.waiting() == 0);
        assert!(o.add(&to, item(1), now + SHUT) && o.waiting() == 1);
    }

    #[test]
    fn all_threads_share_one_warning() {
        assert_eq!(To::Thread(1).trouble_key(), To::Thread(2).trouble_key());
        assert_ne!(To::Talkgroup(1, 1).trouble_key(), To::Talkgroup(1, 2).trouble_key());
        assert_ne!(To::Alerts.trouble_key(), To::Thread(1).trouble_key());
    }
}
