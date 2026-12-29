//! What the bot knows about its server: channels, roles, itself, and who is in which voice channel.

use crate::Discord;
use crate::rest::{Answer, Ask, Fail, Rest};
use crate::text::{is_id, slug};
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::config;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub const TEXT: i64 = 0;
pub const VOICE: i64 = 2;
pub const CATEGORY: i64 = 4;
/// Announcement channels take messages like text channels do.
const NEWS: i64 = 5;
/// Discord allows 50 channels per category and 500 per server.
const PER_CATEGORY: usize = 50;

pub mod may {
    pub const ADMINISTRATOR: u64 = 1 << 3;
    pub const MANAGE_CHANNELS: u64 = 1 << 4;
    pub const MANAGE_GUILD: u64 = 1 << 5;
    pub const VIEW: u64 = 1 << 10;
    pub const SEND: u64 = 1 << 11;
    pub const EMBED: u64 = 1 << 14;
    pub const FILES: u64 = 1 << 15;
    pub const HISTORY: u64 = 1 << 16;
    pub const MENTION: u64 = 1 << 17;
    pub const CONNECT: u64 = 1 << 20;
    pub const SPEAK: u64 = 1 << 21;
    pub const THREADS: u64 = 1 << 35;
    pub const IN_THREADS: u64 = 1 << 38;
    pub const VOICE_STATUS: u64 = 1 << 48;
}

#[derive(Debug, Clone, Default)]
pub struct Channel {
    pub id: String,
    pub kind: i64,
    pub name: String,
    pub topic: String,
    pub parent: Option<String>,
    pub position: i64,
    /// The newest message when the channel was read; it isn't kept up to date.
    pub last_message: Option<String>,
    /// (role or person, allowed, denied)
    pub rules: Vec<(String, u64, u64)>,
}
#[derive(Debug, Clone, Default)]
pub struct Role {
    pub id: String,
    pub name: String,
    pub allows: u64,
    pub mentionable: bool,
    /// Belongs to a bot; not something to choose.
    pub managed: bool,
}
#[derive(Default)]
struct Known {
    guild: String,
    name: String,
    channels: Vec<Channel>,
    roles: Vec<Role>,
    /// The bot itself: its user id, name, and roles here.
    me: String,
    my_name: String,
    my_roles: Vec<String>,
    voices: HashMap<String, String>,
    bots: HashMap<String, bool>,
}
#[derive(Default)]
pub struct Rooms {
    known: Mutex<Known>,
    /// One at a time, or two calls would each create the same channel.
    pub(crate) making: tokio::sync::Mutex<()>,
}

fn bits(v: &Value) -> u64 {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64()).unwrap_or(0)
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}
fn list<T>(v: &Value, f: fn(&Value) -> Option<T>) -> Vec<T> {
    v.as_array().into_iter().flatten().filter_map(f).collect()
}
fn channel(v: &Value) -> Option<Channel> {
    let rules = v["permission_overwrites"].as_array().into_iter().flatten().map(|o| (text(&o["id"]), bits(&o["allow"]), bits(&o["deny"]))).collect();
    Some(Channel { id: v["id"].as_str()?.into(), kind: v["type"].as_i64()?, name: text(&v["name"]), topic: text(&v["topic"]), parent: v["parent_id"].as_str().map(Into::into), position: v["position"].as_i64().unwrap_or(0), last_message: v["last_message_id"].as_str().map(Into::into), rules })
}
fn role(v: &Value) -> Option<Role> {
    Some(Role { id: v["id"].as_str()?.into(), name: text(&v["name"]), allows: bits(&v["permissions"]), mentionable: v["mentionable"] == true, managed: v["managed"] == true })
}

/// A channel the bot of version 1 or 2 made, told by the topics it wrote. "alerts" had none, so that counts only among others.
pub(crate) fn made_before(c: &Channel) -> bool {
    c.kind == TEXT && (c.topic.starts_with("Transcriptions for ") || c.name == "dispatch-summary" && c.topic.starts_with("AI-generated summary")) && !c.topic.contains("[sm:")
}
pub(crate) fn all_made_before(channels: &[Channel]) -> Vec<Channel> {
    let mut all: Vec<Channel> = channels.iter().filter(|c| made_before(c)).cloned().collect();
    if !all.is_empty() {
        all.extend(channels.iter().filter(|c| c.kind == TEXT && c.name == "alerts" && c.topic.is_empty()).cloned());
    }
    all
}

/// A channel the bot of version 1 or 2 made for the same thing. People keep their channels, and what's in them, when they move over.
fn from_before(c: &Channel, mark: &str, name: &str) -> bool {
    let name = crate::text::slug(name);
    c.kind == TEXT && if mark.starts_with("[sm:tg:") {
        c.name == name && c.topic.starts_with("Transcriptions for ")
    } else if mark == "[sm:alerts]" {
        c.name == name && c.topic.is_empty()
    } else {
        mark == "[sm:summary]" && c.name == "dispatch-summary" && c.topic.starts_with("AI-generated summary")
    }
}

impl Rooms {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn forget(&self) {
        self.known().guild.clear();
    }
    pub fn channels(&self) -> Vec<Channel> {
        self.known().channels.clone()
    }
    pub fn roles(&self) -> Vec<Role> {
        self.known().roles.clone()
    }
    pub fn channel(&self, id: &str) -> Option<Channel> {
        self.known().channels.iter().find(|c| c.id == id).cloned()
    }
    pub fn changed(&self, id: &str, name: Option<&str>, parent: Option<&str>) {
        if let Some(c) = self.known().channels.iter_mut().find(|c| c.id == id) {
            c.name = name.map_or_else(|| std::mem::take(&mut c.name), Into::into);
            c.parent = parent.map(Into::into).or_else(|| c.parent.take());
        }
    }
    pub fn placed(&self, places: &[(String, i64)]) {
        for c in &mut self.known().channels {
            if let Some((_, n)) = places.iter().find(|(id, _)| *id == c.id) {
                c.position = *n;
            }
        }
    }
    pub fn gone(&self, id: &str) {
        self.known().channels.retain(|c| c.id != id);
    }
    pub fn me(&self) -> String {
        self.known().me.clone()
    }
    pub fn names(&self) -> (String, String) {
        let k = self.known();
        (k.my_name.clone(), k.name.clone())
    }
    pub fn voice_of(&self, person: &str) -> Option<String> {
        self.known().voices.get(person).cloned()
    }
    /// People in a voice channel, bots not counted.
    pub fn listeners(&self, channel: &str) -> usize {
        let k = self.known();
        k.voices.iter().filter(|(p, c)| *c == channel && **p != k.me && !k.bots.get(*p).copied().unwrap_or(false)).count()
    }

    /// Keeps up with what the gateway tells.
    pub fn hear(&self, kind: &str, v: &Value, guild: &str) {
        let here = |k: &str| v[k].as_str() == Some(guild);
        let mut k = self.known();
        match kind {
            "READY" => {
                k.me = text(&v["user"]["id"]);
                k.my_name = text(&v["user"]["username"]);
            }
            "GUILD_CREATE" if here("id") => {
                k.guild = guild.into();
                k.name = text(&v["name"]);
                k.channels = list(&v["channels"], channel);
                k.roles = list(&v["roles"], role);
                for m in v["members"].as_array().into_iter().flatten() {
                    let id = text(&m["user"]["id"]);
                    if id == k.me {
                        k.my_roles = list(&m["roles"], |r| r.as_str().map(Into::into));
                    }
                    k.bots.insert(id, m["user"]["bot"] == true);
                }
                k.voices = v["voice_states"].as_array().into_iter().flatten().filter_map(|s| Some((s["user_id"].as_str()?.into(), s["channel_id"].as_str()?.into()))).collect();
            }
            "CHANNEL_CREATE" | "CHANNEL_UPDATE" if here("guild_id") => {
                if let Some(c) = channel(v) {
                    k.channels.retain(|x| x.id != c.id);
                    k.channels.push(c);
                }
            }
            "CHANNEL_DELETE" if here("guild_id") => k.channels.retain(|c| Some(c.id.as_str()) != v["id"].as_str()),
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" if here("guild_id") => {
                if let Some(r) = role(&v["role"]) {
                    k.roles.retain(|x| x.id != r.id);
                    k.roles.push(r);
                }
            }
            "GUILD_ROLE_DELETE" if here("guild_id") => k.roles.retain(|r| Some(r.id.as_str()) != v["role_id"].as_str()),
            "GUILD_MEMBER_UPDATE" if here("guild_id") && v["user"]["id"].as_str() == Some(k.me.as_str()) => k.my_roles = list(&v["roles"], |r| r.as_str().map(Into::into)),
            "VOICE_STATE_UPDATE" if here("guild_id") => {
                let person = text(&v["user_id"]);
                if let Some(bot) = v["member"]["user"]["bot"].as_bool() {
                    k.bots.insert(person.clone(), bot);
                }
                match v["channel_id"].as_str() {
                    Some(c) => k.voices.insert(person, c.into()),
                    None => k.voices.remove(&person),
                };
            }
            _ => {}
        }
    }

    /// Reads the server over the web API, for when the gateway isn't in use or hasn't told yet.
    pub async fn load(&self, rest: &Rest, d: &config::Discord) -> Result<(), Fail> {
        if self.known().guild == d.guild_id {
            return Ok(());
        }
        let (t, g) = (d.bot_token.as_str(), d.guild_id.as_str());
        let me = rest.get(t, "/users/@me").await?;
        let id = text(&me["id"]);
        let (guild, channels, member) = tokio::try_join!(rest.get(t, format!("/guilds/{g}")), rest.get(t, format!("/guilds/{g}/channels")), rest.get(t, format!("/guilds/{g}/members/{id}")))?;
        let mut k = self.known();
        k.guild = g.into();
        k.name = text(&guild["name"]);
        k.roles = list(&guild["roles"], role);
        k.channels = list(&channels, channel);
        k.me = id;
        k.my_name = text(&me["username"]);
        k.my_roles = list(&member["roles"], |r| r.as_str().map(Into::into));
        Ok(())
    }

    /// What the bot may do in a channel, or in the server as a whole.
    pub fn allowed(&self, channel: Option<&str>) -> u64 {
        let k = self.known();
        let mine = |id: &str| id == k.guild || k.my_roles.iter().any(|r| r == id);
        let base = k.roles.iter().filter(|r| mine(&r.id)).fold(0, |a, r| a | r.allows);
        if base & may::ADMINISTRATOR != 0 {
            return u64::MAX;
        }
        let Some(c) = channel.and_then(|id| k.channels.iter().find(|c| c.id == id)) else { return base };
        // Discord's order: everyone, then all roles together, then the bot itself.
        let step = |now: u64, who: &dyn Fn(&str) -> bool| {
            let (allow, deny) = c.rules.iter().filter(|r| who(&r.0)).fold((0, 0), |(a, d), r| (a | r.1, d | r.2));
            (now & !deny) | allow
        };
        let after_everyone = step(base, &|id| id == k.guild);
        let after_roles = step(after_everyone, &|id| id != k.guild && mine(id));
        step(after_roles, &|id| id == k.me)
    }
}

impl Discord {
    pub(crate) async fn load_rooms(&self, d: &config::Discord) -> Result<(), Fail> {
        self.0.rooms.load(&self.0.rest, d).await
    }

    /// The channel carrying `mark` in its topic, made when it isn't there. The mark survives renaming and moving.
    pub(crate) async fn room(&self, d: &config::Discord, mark: &str, name: &str, about: &str, group: &str) -> Result<String, Fail> {
        self.room_called(d, mark, name, &slug(name), about, group).await
    }
    /// `name`: what the old bot would have called it; `called`: what a new one is called.
    pub(crate) async fn room_called(&self, d: &config::Discord, mark: &str, name: &str, called: &str, about: &str, group: &str) -> Result<String, Fail> {
        let mark = format!("[{mark}]");
        let find = || self.0.rooms.known().channels.iter().find(|c| c.kind == TEXT && c.topic.contains(&mark)).map(|c| c.id.clone());
        self.load_rooms(d).await?;
        if let Some(id) = find() {
            return Ok(id);
        }
        let _one = self.0.rooms.making.lock().await;
        self.load_rooms(d).await?;
        if let Some(id) = find() {
            return Ok(id);
        }
        let topic = format!("{} {mark}", crate::text::cut(&crate::text::plain(about, 900), 900));
        let old = self.0.rooms.known().channels.iter().find(|c| from_before(c, &mark, name)).map(|c| c.id.clone());
        if let Some(id) = old {
            match self.quick(d, Method::PATCH, format!("/channels/{id}"), &json!({ "topic": topic.trim() }), Duration::from_secs(20)).await {
                Ok(_) => {
                    if let Some(c) = self.0.rooms.known().channels.iter_mut().find(|c| c.id == id) {
                        c.topic = topic.trim().into();
                    }
                    return Ok(id);
                }
                // Not ours to change after all, so a new one is made.
                Err(Fail::Refused(..)) => {}
                Err(e) => return Err(e),
            }
        }
        let parent = self.group(d, group).await?;
        self.make(d, json!({ "name": called, "type": TEXT, "topic": topic.trim(), "parent_id": parent })).await
    }
    /// The same for a channel that exists already, one at a time with those being made.
    pub(crate) async fn group_to_move_to(&self, d: &config::Discord, name: &str) -> Result<String, Fail> {
        let _one = self.0.rooms.making.lock().await;
        self.group(d, name).await
    }
    /// "Fire", or "Fire 2" when that's full.
    async fn group(&self, d: &config::Discord, name: &str) -> Result<String, Fail> {
        for n in 1..=10 {
            let name = if n == 1 { name.to_string() } else { format!("{name} {n}") };
            let (found, inside) = {
                let k = self.0.rooms.known();
                let found = k.channels.iter().find(|c| c.kind == CATEGORY && c.name.eq_ignore_ascii_case(&name)).map(|c| c.id.clone());
                let inside = k.channels.iter().filter(|c| c.parent.is_some() && c.parent == found).count();
                (found, inside)
            };
            match found {
                Some(id) if inside < PER_CATEGORY => return Ok(id),
                Some(_) => {}
                None => return self.make(d, json!({ "name": name, "type": CATEGORY })).await,
            }
        }
        Err(Fail::Refused(400, "the server has no room for more channels".into(), 0))
    }
    pub(crate) async fn make(&self, d: &config::Discord, body: Value) -> Result<String, Fail> {
        let v = self.0.rest.post(&d.bot_token, format!("/guilds/{}/channels", d.guild_id), &body).await?;
        let Some(c) = channel(&v) else { return Err(Fail::Refused(200, "no channel in the answer".into(), 0)) };
        let mut k = self.0.rooms.known();
        k.channels.retain(|x| x.id != c.id);
        k.channels.push(c.clone());
        Ok(c.id)
    }

    /// Role ids that may be pinged: real ids, and never "everyone", whose id is the server's own.
    pub(crate) fn pings(&self, d: &config::Discord, roles: &[String]) -> Vec<String> {
        roles.iter().filter(|r| is_id(r) && **r != d.guild_id).take(10).cloned().collect()
    }
    pub(crate) async fn quick(&self, d: &config::Discord, method: Method, path: String, body: &Value, patience: Duration) -> Answer {
        self.0.rest.send(&d.bot_token, Ask::new(method, path).body(body).patience(patience)).await
    }
    pub(crate) fn takes_messages(kind: i64) -> bool {
        matches!(kind, TEXT | NEWS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rooms() -> Rooms {
        let r = Rooms::default();
        r.hear("READY", &json!({ "user": { "id": "900001", "username": "bot" } }), "100000");
        r.hear("GUILD_CREATE", &json!({ "id": "100000", "name": "Test", "channels": [
            { "id": "200001", "type": 0, "name": "open" },
            { "id": "200002", "type": 0, "name": "shut", "permission_overwrites": [{ "id": "100000", "allow": "0", "deny": may::VIEW.to_string() }] },
            { "id": "200003", "type": 0, "name": "for bots", "permission_overwrites": [{ "id": "100000", "allow": "0", "deny": may::VIEW.to_string() }, { "id": "300001", "allow": may::VIEW.to_string(), "deny": "0" }] },
        ], "roles": [{ "id": "100000", "name": "@everyone", "permissions": (may::VIEW | may::SEND).to_string() }, { "id": "300001", "name": "Bot", "permissions": "0" }],
            "members": [{ "user": { "id": "900001", "bot": true }, "roles": ["300001"] }, { "user": { "id": "500002", "bot": true }, "roles": [] }],
            "voice_states": [{ "user_id": "500001", "channel_id": "400001" }, { "user_id": "500002", "channel_id": "400001" }, { "user_id": "900001", "channel_id": "400001" }] }), "100000");
        r
    }

    #[test]
    fn channel_rules_are_applied_in_discords_order() {
        let r = rooms();
        assert_ne!(r.allowed(Some("200001")) & may::VIEW, 0);
        assert_eq!(r.allowed(Some("200002")) & may::VIEW, 0);
        assert_ne!(r.allowed(Some("200003")) & may::VIEW, 0);
    }

    #[test]
    fn channels_of_the_old_bot_are_known_again() {
        let c = |name: &str, topic: &str| channel(&json!({ "id": "200009", "type": 0, "name": name, "topic": topic })).unwrap();
        let old = c("mcfr-7a2-disp", "Transcriptions for mcfr 7a2 disp");
        assert!(from_before(&old, "[sm:tg:1:4005]", "MCFR 7A2 Disp"));
        assert!(!from_before(&old, "[sm:tg:1:4000]", "MCFR 7A1 Ops 1"));
        assert!(!from_before(&c("mcfr-7a2-disp", "Where the crew chats"), "[sm:tg:1:4005]", "MCFR 7A2 Disp"), "somebody's own channel");
        assert!(!from_before(&c("mcfr-7a2-disp", "7A2 Dispatch [sm:tg:2:4005]"), "[sm:tg:1:4005]", "MCFR 7A2 Disp"), "another system's");
        assert!(from_before(&c("alerts", ""), "[sm:alerts]", "alerts") && !from_before(&c("alerts", "Severe weather"), "[sm:alerts]", "alerts"));
        assert!(from_before(&c("dispatch-summary", "AI-generated summary of recent interesting transmissions"), "[sm:summary]", "summary"));
        assert!(!from_before(&c("incidents", ""), "[sm:incidents]", "incidents"));
    }

    #[test]
    fn only_people_count_as_listeners() {
        let r = rooms();
        assert_eq!(r.listeners("400001"), 1);
        r.hear("VOICE_STATE_UPDATE", &json!({ "guild_id": "100000", "user_id": "500001", "channel_id": null }), "100000");
        assert_eq!(r.listeners("400001"), 0);
        r.hear("VOICE_STATE_UPDATE", &json!({ "guild_id": "999999", "user_id": "500001", "channel_id": "400001" }), "100000");
        assert_eq!(r.listeners("400001"), 0, "another server's news isn't ours");
    }
}
