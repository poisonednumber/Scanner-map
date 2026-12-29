//! Help with setting up: the invite link, and saying plainly what's missing.

use crate::rest::{Fail, Rest};
use crate::rooms::{CATEGORY, Rooms, all_made_before, may};
use crate::text::is_id;
use crate::{Discord, locked};
use anyhow::{Result, bail, ensure};
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::config;
use std::time::Duration;

/// Only what the chosen features need, each with the name Discord shows.
pub fn needed(d: &config::Discord) -> Vec<(u64, &'static str)> {
    let rooms = d.talkgroup_channels || d.incident_channel || d.alerts_channel || d.summary_channel || d.voice;
    let all = [
        (true, may::VIEW, "View Channels"), (true, may::SEND, "Send Messages"), (true, may::EMBED, "Embed Links"), (true, may::HISTORY, "Read Message History"),
        (d.audio != "off" || d.map_images || d.commands, may::FILES, "Attach Files"),
        (rooms, may::MANAGE_CHANNELS, "Manage Channels"),
        (d.incident_threads && d.incident_channel, may::THREADS, "Create Public Threads"), (d.incident_threads && d.incident_channel, may::IN_THREADS, "Send Messages in Threads"),
        (d.voice, may::CONNECT, "Connect"), (d.voice, may::SPEAK, "Speak"), (d.voice, may::VOICE_STATUS, "Set Voice Channel Status"),
    ];
    all.into_iter().filter(|a| a.0).map(|a| (a.1, a.2)).collect()
}
pub fn invite(d: &config::Discord, app: &str) -> String {
    let bits = needed(d).iter().fold(0, |a, n| a | n.0);
    let guild = if is_id(&d.guild_id) { format!("&guild_id={}", d.guild_id) } else { String::new() };
    format!("https://discord.com/oauth2/authorize?client_id={app}&scope=bot+applications.commands&permissions={bits}{guild}")
}

/// Everything that would keep these settings from working.
fn problems(d: &config::Discord, r: &Rooms) -> Vec<String> {
    let mut out = vec![];
    let lacking = |has: u64, need: &[(u64, &'static str)]| need.iter().filter(|n| has & n.0 == 0).map(|n| n.1).collect::<Vec<_>>().join(", ");
    let missing = lacking(r.allowed(None), &needed(d));
    if !missing.is_empty() {
        out.push(format!("The bot's role lacks: {missing}. Open the invite link again; that adds them."));
    }
    let roles = r.roles();
    for f in d.feeds.iter().filter(|f| f.enabled) {
        let name = if f.name.is_empty() { "A feed" } else { &f.name };
        match r.channel(&f.channel_id) {
            None => out.push(format!("{name}: its channel doesn't exist, or the bot can't see it.")),
            Some(c) => {
                let basic: Vec<_> = needed(d).into_iter().filter(|n| n.0 & (may::VIEW | may::SEND | may::EMBED | may::FILES) != 0).collect();
                let missing = lacking(r.allowed(Some(&c.id)), &basic);
                if !missing.is_empty() && missing != lacking(r.allowed(None), &basic) {
                    out.push(format!("{name}: in #{} the bot lacks: {missing}. Check that channel's own permissions.", c.name));
                }
            }
        }
        for id in &f.ping_roles {
            match roles.iter().find(|x| x.id == *id && *id != d.guild_id) {
                None => out.push(format!("{name}: a role to ping doesn't exist any more.")),
                Some(x) if !x.mentionable && r.allowed(None) & may::MENTION == 0 => out.push(format!("{name}: turn on \"Allow anyone to @mention this role\" for the role {}, or its pings stay silent.", x.name)),
                Some(_) => {}
            }
        }
    }
    out
}

struct Seen {
    app: String,
    bot: String,
    rooms: Rooms,
}
/// The bot and its server as these settings reach them, apart from the running bot.
async fn look(rest: &Rest, d: &config::Discord) -> Result<(String, String, Result<Seen, Fail>), Fail> {
    let me = rest.get(&d.bot_token, "/users/@me").await?;
    let (id, bot) = (me["id"].as_str().unwrap_or_default().to_string(), me["username"].as_str().unwrap_or("bot").to_string());
    // The same number as the bot's for all but the oldest bots.
    let app = rest.get(&d.bot_token, "/oauth2/applications/@me").await.ok().and_then(|a| a["id"].as_str().map(str::to_string)).unwrap_or(id);
    let rooms = Rooms::default();
    let seen = rooms.load(rest, d).await.map(|()| Seen { app: app.clone(), bot: bot.clone(), rooms });
    Ok((app, bot, seen))
}

impl Discord {
    /// Tries settings that needn't be saved yet. Says what's wrong in words that help.
    pub async fn test(&self, d: &config::Discord) -> Result<String> {
        ensure!(!d.bot_token.trim().is_empty(), "Enter the bot token first. It's on the Bot page of your app at discord.com/developers.");
        self.0.rest.forgive();
        let (app, bot, seen) = look(&self.0.rest, d).await?;
        let link = invite(d, &app);
        ensure!(!d.guild_id.is_empty(), "The token works ({bot}). Now enter the server ID: turn on Developer Mode in Discord's Advanced settings, then right-click the server and choose Copy Server ID.");
        ensure!(is_id(&d.guild_id), "That server ID isn't right; it's a long number.");
        let s = match seen {
            Ok(s) => s,
            Err(Fail::Gone | Fail::Forbidden(..)) => bail!("{bot} isn't in that server yet. Invite it: {link}"),
            Err(e) => return Err(e.into()),
        };
        let wrong = problems(d, &s.rooms);
        ensure!(wrong.is_empty(), "{}\nInvite link: {}", wrong.join("\n"), invite(d, &s.app));
        Ok(format!("{} is ready in {}.", s.bot, s.rooms.names().1))
    }

    /// Deletes channels the bot of version 1 or 2 made, and the groups that leaves empty. Of `chosen`, only those that really are such channels.
    /// `tell` hears how many are gone, of how many.
    pub async fn remove_old(&self, chosen: &[String], tell: impl Fn(usize, usize)) -> Result<usize> {
        let d = self.0.cfg.get().notify.discord.clone();
        let rooms = Rooms::default();
        rooms.load(&self.0.rest, &d).await?;
        let all = rooms.channels();
        let old: Vec<_> = all_made_before(&all).into_iter().filter(|c| chosen.contains(&c.id)).collect();
        let emptied: Vec<String> = all.iter().filter(|g| g.kind == CATEGORY).filter(|g| {
            let inside: Vec<&String> = all.iter().filter(|c| c.parent.as_ref() == Some(&g.id)).map(|c| &c.id).collect();
            !inside.is_empty() && inside.iter().all(|id| old.iter().any(|o| o.id == **id))
        }).map(|g| g.id.clone()).collect();
        for (n, c) in old.iter().enumerate() {
            tell(n, old.len());
            self.delete_channel(&d, &c.id).await?;
        }
        for group in &emptied {
            self.delete_channel(&d, group).await?;
        }
        // The running bot knows of what's gone only while it's connected.
        self.0.rooms.forget();
        Ok(old.len())
    }
    pub(crate) async fn delete_channel(&self, d: &config::Discord, id: &str) -> Result<()> {
        Ok(self.delete_now(d, id).await?)
    }
    pub(crate) async fn delete_now(&self, d: &config::Discord, id: &str) -> Result<(), Fail> {
        match self.quick(d, Method::DELETE, format!("/channels/{id}"), &Value::Null, Duration::from_secs(60)).await {
            Ok(_) | Err(Fail::Gone) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// The server the bot is in, when there's no doubt which.
    async fn only_server(&self, d: &config::Discord) -> Option<String> {
        let all = self.0.rest.get(&d.bot_token, "/users/@me/guilds").await.ok()?;
        let [one] = all.as_array()?.as_slice() else { return None };
        one["id"].as_str().filter(|id| is_id(id)).map(Into::into)
    }

    /// For the settings page: what can be chosen, and what's wrong.
    pub async fn info(&self) -> Result<Value> {
        let mut d = self.0.cfg.get().notify.discord.clone();
        let mut v = json!({ "ok": false, "bot": null, "guild": null, "inviteUrl": null, "channels": [], "roles": [], "voice": null, "problems": [], "old": [], "groups": [] });
        if d.bot_token.is_empty() {
            v["message"] = "Enter the bot token first.".into();
            v["problems"] = json!(["Enter the bot token first."]);
            return Ok(v);
        }
        if d.guild_id.is_empty() && let Some(only) = self.only_server(&d).await {
            // Versions 1 and 2 never asked for it either.
            self.0.cfg.update(|c| if c.notify.discord.bot_token == d.bot_token && c.notify.discord.guild_id.is_empty() { c.notify.discord.guild_id.clone_from(&only) })?;
            d.guild_id = only;
        }
        let mut wrong: Vec<String> = if d.enabled { locked(&self.0.problems).values().cloned().collect() } else { vec![] };
        match look(&self.0.rest, &d).await {
            Err(e) => wrong.push(e.to_string()),
            Ok((app, bot, seen)) => {
                v["inviteUrl"] = invite(&d, &app).into();
                v["bot"] = bot.into();
                match seen {
                    _ if !is_id(&d.guild_id) => wrong.push("Enter the server ID.".into()),
                    Err(Fail::Gone | Fail::Forbidden(..)) => wrong.push("The bot isn't in that server yet. Use the invite link.".into()),
                    Err(e) => wrong.push(e.to_string()),
                    Ok(s) => {
                        wrong.extend(problems(&d, &s.rooms));
                        v["guild"] = s.rooms.names().1.into();
                        let mut channels = s.rooms.channels();
                        v["old"] = all_made_before(&channels).iter().map(|c| json!({ "id": c.id, "name": c.name })).collect();
                        let mut groups: Vec<_> = channels.iter().filter(|c| c.kind == CATEGORY).collect();
                        groups.sort_by_key(|c| (c.position, c.id.parse::<u64>().unwrap_or(0)));
                        v["groups"] = groups.iter().map(|c| c.name.as_str()).collect();
                        channels.retain(|c| Self::takes_messages(c.kind) || c.kind == crate::rooms::VOICE);
                        channels.sort_by_key(|c| c.name.to_lowercase());
                        v["channels"] = channels.iter().map(|c| json!({ "id": c.id, "name": c.name, "kind": if c.kind == crate::rooms::VOICE { "voice" } else { "text" } })).collect();
                        v["roles"] = s.rooms.roles().iter().filter(|r| r.id != d.guild_id && !r.managed).map(|r| json!({ "id": r.id, "name": r.name })).collect();
                    }
                }
            }
        }
        if let Some(l) = self.0.listen.view() {
            v["voice"] = json!({ "channel": self.0.rooms.channel(&l.channel).map_or(l.channel.clone(), |c| c.name), "listening": self.0.rooms.listeners(&l.channel) });
        }
        wrong.dedup();
        v["ok"] = wrong.is_empty().into();
        v["message"] = wrong.join("\n").into();
        v["problems"] = wrong.into();
        Ok(v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invite_asks_only_for_what_is_used() {
        let bits = |d: &config::Discord| needed(d).iter().fold(0, |a, n| a | n.0);
        let plain = config::Discord { audio: "off".into(), ..Default::default() };
        assert_eq!(bits(&plain), may::VIEW | may::SEND | may::EMBED | may::HISTORY);
        let voice = config::Discord { voice: true, audio: "off".into(), guild_id: "100000".into(), ..Default::default() };
        assert_eq!(bits(&voice), bits(&plain) | may::MANAGE_CHANNELS | may::CONNECT | may::SPEAK | may::VOICE_STATUS);
        assert_eq!(bits(&config::Discord { incident_channel: true, incident_threads: true, ..Default::default() }) & may::ADMINISTRATOR, 0);
        assert!(invite(&voice, "42").contains("client_id=42&scope=bot+applications.commands&permissions=") && invite(&voice, "42").ends_with("&guild_id=100000"));
    }
}
