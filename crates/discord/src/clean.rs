//! Making room on the server, which holds 500 channels at most: what is there, which of it the bot has no use for any
//! more, and deleting what somebody chose from that list.

use crate::Discord;
use crate::naming::{is_picked, made_at, talkgroup_of};
use crate::rest::Fail;
use crate::rooms::{CATEGORY, Channel, Rooms, TEXT, VOICE, made_before};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use sm_core::{Talkgroup, config};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Discord counts categories too.
const PER_SERVER: usize = 500;
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub name: String,
    /// "text" | "voice" | "group"
    pub kind: &'static str,
    /// The category it's in.
    pub group: Option<String>,
    pub made: Option<i64>,
    /// None if nothing was ever written there.
    pub last_post: Option<i64>,
    /// Made by this bot, or the one before it, for a talkgroup. Only these are ever suggested.
    pub for_calls: bool,
    /// Why no more calls come here: "gone" | "unchosen" | "double" | "unknown"
    pub stale: Option<&'static str>,
    /// The bot posts other things there, so it stays.
    pub in_use: bool,
}
#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    pub used: usize,
    pub limit: usize,
    pub channels: Vec<Entry>,
}

/// What the bot posts besides calls, as long as that is on.
fn is_in_use(d: &config::Discord, c: &Channel) -> bool {
    let marked = |mark: &str| c.topic.contains(mark);
    d.incident_channel && marked("[sm:incidents]") || d.alerts_channel && marked("[sm:alerts]") || d.summary_channel && marked("[sm:summary]")
        || d.feeds.iter().any(|f| f.enabled && f.channel_id == c.id)
}
fn is_old_calls(c: &Channel) -> bool {
    made_before(c) && c.topic.starts_with("Transcriptions for ")
}

fn overview(d: &config::Discord, channels: &[Channel], talkgroups: &[Talkgroup]) -> Vec<Entry> {
    let known: HashMap<(i64, i64), &Talkgroup> = talkgroups.iter().map(|t| ((t.system_id, t.tgid), t)).collect();
    let mut served = HashSet::new();
    let mut stale: HashMap<&str, &'static str> = HashMap::new();
    // Of two for the same talkgroup, the one with the newest message stays.
    let mut newest: Vec<&Channel> = channels.iter().collect();
    newest.sort_by_key(|c| std::cmp::Reverse(c.last_message.as_deref().and_then(made_at)));
    for c in &newest {
        let Some(key) = talkgroup_of(c) else { continue };
        match known.get(&key) {
            None => _ = stale.insert(&c.id, "gone"),
            Some(t) if !is_picked(d, t, key.0, key.1) => _ = stale.insert(&c.id, "unchosen"),
            // Calls go to the first with their mark.
            Some(_) if !served.insert(key) => _ = stale.insert(&c.id, "double"),
            Some(_) => {}
        }
    }
    // A channel of the old bot is still taken over by the first call of a talkgroup with its name, one for each talkgroup.
    let mut waiting: HashMap<String, usize> = HashMap::new();
    for t in talkgroups.iter().filter(|t| !served.contains(&(t.system_id, t.tgid)) && is_picked(d, t, t.system_id, t.tgid)) {
        *waiting.entry(crate::text::slug(&if t.label.is_empty() { format!("tg {}", t.tgid) } else { t.label.clone() })).or_default() += 1;
    }
    for c in newest.iter().filter(|c| is_old_calls(c)) {
        match waiting.get_mut(&c.name) {
            Some(n) if *n > 0 => *n -= 1,
            Some(_) => _ = stale.insert(&c.id, "double"),
            None => _ = stale.insert(&c.id, "unknown"),
        }
    }
    channels.iter().map(|c| Entry {
        id: c.id.clone(), name: c.name.clone(), group: c.parent.clone(), made: made_at(&c.id), last_post: c.last_message.as_deref().and_then(made_at),
        kind: match c.kind { CATEGORY => "group", VOICE => "voice", _ => "text" },
        for_calls: c.kind == TEXT && (talkgroup_of(c).is_some() || is_old_calls(c)),
        // With no talkgroup channels at all, none is out of place.
        stale: stale.get(c.id.as_str()).copied().filter(|_| d.talkgroup_channels),
        in_use: is_in_use(d, c),
    }).collect()
}

/// Of the chosen ones, what may go: channels first, then categories that have nothing left in them.
fn to_delete(d: &config::Discord, channels: &[Channel], chosen: &HashSet<&str>) -> Vec<Channel> {
    let mut go: Vec<Channel> = channels.iter().filter(|c| c.kind != CATEGORY && chosen.contains(c.id.as_str()) && !is_in_use(d, c)).cloned().collect();
    let going: HashSet<String> = go.iter().map(|c| c.id.clone()).collect();
    go.extend(channels.iter().filter(|g| g.kind == CATEGORY && chosen.contains(g.id.as_str()))
        .filter(|g| channels.iter().filter(|c| c.parent.as_ref() == Some(&g.id)).all(|c| going.contains(&c.id))).cloned());
    go
}

impl Discord {
    /// The server as it is right now, not as the bot remembers it.
    async fn fresh_rooms(&self, d: &config::Discord) -> Result<Vec<Channel>> {
        ensure!(!d.bot_token.is_empty() && !d.guild_id.is_empty(), "Connect the Discord bot first");
        let now = Rooms::default();
        now.load(&self.0.rest, d).await?;
        Ok(now.channels())
    }
    pub async fn channels_overview(&self) -> Result<Overview> {
        let d = self.settings().context("Connect the Discord bot first")?;
        let mut all = self.fresh_rooms(&d).await?;
        all.sort_by_key(|c| (c.position, c.id.parse::<u64>().unwrap_or(0)));
        let talkgroups = self.0.db.read_async(|c| sm_core::db::talkgroups(c, "", &[])).await?;
        Ok(Overview { used: all.len(), limit: PER_SERVER, channels: overview(&d, &all, &talkgroups) })
    }
    /// Deletes these, with every message in them. One Discord won't let go doesn't keep the others.
    /// Returns how many went and how many stayed. `tell` hears how far it is.
    pub async fn delete_channels(&self, chosen: &[String], tell: impl Fn(usize, usize)) -> Result<(usize, usize)> {
        let d = self.settings().context("Connect the Discord bot first")?;
        // The hourly round is mostly done in a moment.
        let _one = tokio::time::timeout(PATIENCE, self.0.organizing.lock()).await.ok().context("Channels are being moved already")?;
        let all = self.fresh_rooms(&d).await?;
        let go = to_delete(&d, &all, &chosen.iter().map(String::as_str).collect());
        let mut stayed: HashSet<&str> = HashSet::new();
        let mut why = None;
        let mut done = 0;
        for (n, c) in go.iter().enumerate() {
            tell(n, go.len());
            // Its channel is still in it after all.
            if c.kind == CATEGORY && all.iter().any(|x| x.parent.as_ref() == Some(&c.id) && stayed.contains(x.id.as_str())) {
                stayed.insert(&c.id);
                continue;
            }
            match self.delete_now(&d, &c.id).await {
                Ok(()) => {
                    self.0.rooms.gone(&c.id);
                    done += 1;
                }
                Err(e @ (Fail::Refused(..) | Fail::Forbidden(..))) => {
                    tracing::warn!("Discord: #{} stays: {e}", c.name);
                    stayed.insert(&c.id);
                    why = Some(e);
                }
                Err(e) => return Err(anyhow::Error::from(e).context(format!("{done} of {} deleted", go.len()))),
            }
        }
        match why {
            Some(e) if done == 0 => Err(e.into()),
            _ => Ok((done, stayed.len())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: &str, kind: i64, name: &str, topic: &str, parent: Option<&str>) -> Channel {
        Channel { id: id.into(), kind, name: name.into(), topic: topic.into(), parent: parent.map(Into::into), ..Default::default() }
    }
    fn tg(system_id: i64, tgid: i64, label: &str) -> Talkgroup {
        Talkgroup { system_id, tgid, label: label.into(), ..Default::default() }
    }
    fn on() -> config::Discord {
        config::Discord { talkgroup_channels: true, summary_channel: true, ..Default::default() }
    }

    #[test]
    fn only_channels_no_call_goes_to_are_out_of_place() {
        let all = [
            at("1", TEXT, "renamed-by-me", "Fire [sm:tg:1:10]", None),
            at("2", TEXT, "fire-disp", "Fire [sm:tg:1:10]", None),
            at("3", TEXT, "ems", "EMS [sm:tg:3:20]", None),
            // Left by the old bot: one is still waited for, its twin and the unknown one aren't.
            at("4", TEXT, "pd-north", "Transcriptions for PD North", None),
            at("5", TEXT, "pd-north", "Transcriptions for PD North", None),
            at("6", TEXT, "pd-old-name", "Transcriptions for PD Old Name", None),
            // Its talkgroup has a channel already.
            at("7", TEXT, "fire-disp", "Transcriptions for Fire Disp", None),
            // Somebody's own, and the bot's other channel.
            at("8", TEXT, "crew-chat", "", None),
            at("9", TEXT, "summary", "The last hour in short [sm:summary]", None),
        ];
        let tgs = [tg(1, 10, "Fire Disp"), tg(1, 30, "PD North"), tg(2, 20, "EMS")];
        let told = |d: &config::Discord| overview(d, &all, &tgs).into_iter().map(|e| e.stale).collect::<Vec<_>>();
        assert_eq!(told(&on()), [None, Some("double"), Some("gone"), None, Some("double"), Some("unknown"), Some("unknown"), None, None]);
        let e = overview(&on(), &all, &tgs);
        assert!(e[..7].iter().all(|e| e.for_calls && !e.in_use) && !e[7].for_calls && !e[8].for_calls && e[8].in_use);
        assert!(told(&config::Discord { talkgroup_channels: false, ..on() }).iter().all(Option::is_none));
        let mut some = on();
        some.organize.pick = "some".into();
        some.organize.talkgroups = vec!["1:30".into()];
        assert_eq!(told(&some)[0], Some("unchosen"));
        assert_eq!(told(&some)[3], None);
    }

    #[test]
    fn only_what_was_chosen_goes_and_no_channel_loses_its_group() {
        let all = [
            at("g1", CATEGORY, "Fire", "", None), at("1", TEXT, "a", "", Some("g1")), at("2", TEXT, "b", "", Some("g1")),
            at("g2", CATEGORY, "Scanner Map", "", None), at("3", TEXT, "summary", "[sm:summary]", Some("g2")), at("4", TEXT, "c", "", Some("g2")),
            at("g3", CATEGORY, "Empty", "", None),
        ];
        let go = |d: &config::Discord, ids: &[&str]| to_delete(d, &all, &ids.iter().copied().collect()).into_iter().map(|c| c.id).collect::<Vec<_>>();
        assert_eq!(go(&on(), &["g1", "1", "2"]), ["1", "2", "g1"], "the group last");
        assert_eq!(go(&on(), &["g1", "1"]), ["1"], "something is still in it");
        assert_eq!(go(&on(), &["1", "2"]), ["1", "2"], "the group wasn't chosen");
        assert_eq!(go(&on(), &["g2", "3", "4"]), ["4"], "the summary is in use");
        assert_eq!(go(&config::Discord { summary_channel: false, ..on() }, &["g2", "3", "4"]), ["3", "4", "g2"]);
        assert_eq!(go(&on(), &["g3", "77"]), ["g3"], "not of this server");
        let mut d = on();
        d.feeds = vec![config::DiscordFeed { enabled: true, channel_id: "1".into(), ..Default::default() }];
        assert_eq!(go(&d, &["1", "2"]), ["2"]);
    }
}
