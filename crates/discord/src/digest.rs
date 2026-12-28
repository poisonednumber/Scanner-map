//! The last hour at a glance, on one card: a sentence, then each thing that happened, worst first.

use crate::look::{Can, color};
use crate::query::{self, Stats};
use crate::text::{cut, escape, mentions, stamp, words};
use crate::{Discord, locked, rest, state};
use anyhow::Result;
use reqwest::Method;
use rusqlite::Connection;
use serde_json::{Value, json};
use sm_core::{Incident, Priority, config, db, now_ms};
use std::time::Duration;

const HOUR_MS: i64 = 3_600_000;
/// Discord takes 4096 in a card; the rest is for what's above and below.
const ROOM: usize = 3500;
const MOST_UNITS: usize = 8;
const CALM: u32 = 0x30A46C;

/// Something the AI found worth telling.
#[derive(Debug, Clone, Default)]
pub struct Note {
    pub priority: Priority,
    pub title: String,
    pub detail: String,
    pub call_id: Option<i64>,
}

#[derive(Debug, Clone)]
struct Story {
    priority: Priority,
    category: String,
    title: String,
    place: Option<String>,
    detail: String,
    units: Vec<String>,
    /// "En route", or "Over".
    status: String,
    at: i64,
    page: (&'static str, i64),
    /// The first call about it: number, talkgroup, whether it can be heard.
    call: Option<(i64, String, bool)>,
    incident: Option<i64>,
    /// How many more calls there were.
    related: i64,
    /// Only when it's sure where.
    spot: Option<(f64, f64)>,
    /// Links to the sound and to the message here on Discord.
    audio: Option<String>,
    message: Option<String>,
}
impl Story {
    fn of(c: &Connection, i: Incident, detail: String) -> Result<Self> {
        let first = db::calls(c, &format!("WHERE {} ORDER BY c.started_at LIMIT 1", db::calls_of("?1")), &[&i.id])?.pop();
        Ok(Self {
            priority: i.priority, category: i.category, title: i.incident_type, place: i.address, detail, status: if i.closed_at.is_some() { "Over".into() } else { words(i.status.as_str()) }, at: i.opened_at,
            units: i.units.into_iter().map(|u| u.name).collect(), page: ("incidents", i.id), call: first.map(|c| (c.id, c.tg_label, c.has_audio)), incident: Some(i.id), related: (i.call_count - 1).max(0),
            spot: i.placement.map(|p| (p.lat, p.lon)), audio: None, message: None,
        })
    }
    fn serious(&self) -> bool {
        matches!(self.priority, Priority::P1 | Priority::P2)
    }
    /// The old way: what and where, what happened, who went, and where to hear, read and see it.
    fn full(&self, can: &Can) -> String {
        let place = self.place.as_ref().map(|p| format!(" — {}", escape(&cut(p, 70)))).unwrap_or_default();
        let title = format!("**{}{place}**", escape(&cut(&self.title, 80)));
        let mut lines = vec![format!("{} {}", dot(self.priority), can.link(self.page.0, self.page.1).map_or_else(|| title.clone(), |l| format!("[{title}]({l})")))];
        if !self.detail.is_empty() {
            lines.push(escape(&cut(&self.detail, 320)));
        }
        let more = if self.units.len() > MOST_UNITS { format!(" +{}", self.units.len() - MOST_UNITS) } else { String::new() };
        let units = self.units.iter().take(MOST_UNITS).map(|u| escape(&cut(u, 40))).collect::<Vec<_>>().join(", ") + &more;
        let doing: Vec<String> = [("Status", &self.status), ("Units", &units)].into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| format!("**{k}:** {v}")).collect();
        if !doing.is_empty() {
            lines.push(doing.join(" · "));
        }
        let map = self.spot.map(|(lat, lon)| can.link(self.page.0, self.page.1).unwrap_or_else(|| format!("https://www.google.com/maps?q={lat:.5},{lon:.5}")));
        let link = |name: &str, to: Option<String>| to.map(|l| format!("[{name}]({l})"));
        let foot = [
            Some(stamp(self.at, "t")), self.call.as_ref().map(|c| escape(&cut(&c.1, 40))), link("▶️ Audio", self.audio.clone()), link("💬 Message", self.message.clone()), link("🗺️ Map", map),
            match self.related { 0 => None, 1 => Some("+1 related call".into()), n => Some(format!("+{n} related calls")) },
        ];
        lines.push(foot.into_iter().flatten().collect::<Vec<_>>().join(" · "));
        lines.join("\n")
    }
    /// One line; serious things get a second, small one.
    fn short(&self, can: &Can) -> String {
        let title = escape(&cut(&self.title, 80));
        let title = can.link(self.page.0, self.page.1).map_or_else(|| format!("**{title}**"), |l| format!("[**{title}**]({l})"));
        let place = self.place.as_ref().map(|p| format!(" · {}", escape(&cut(p, 70)))).unwrap_or_default();
        let mut out = format!("{} {title}{place} · {}", icon(&self.category), stamp(self.at, "R"));
        if !self.serious() {
            return out;
        }
        let units = match self.units.len() { 0 => None, 1 => Some("1 unit".to_string()), n => Some(format!("{n} units")) };
        let more: Vec<String> = [(!self.detail.is_empty()).then(|| escape(&cut(&self.detail, 130))), units, (self.status == "Over").then(|| "over".into())].into_iter().flatten().collect();
        if !more.is_empty() {
            out.push_str(&format!("\n-# {}", more.join(" · ")));
        }
        out
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Digest {
    at: i64,
    by_ai: bool,
    /// The hour in one sentence, by the AI.
    overview: String,
    stats: Stats,
    stories: Vec<Story>,
    /// "10:21 AM to 11:21 AM", where the radio is.
    span: String,
}

fn dot(p: Priority) -> &'static str {
    match p { Priority::P1 => "🔴", Priority::P2 => "🟠", Priority::P3 => "🟡", Priority::P4 => "⚪" }
}

fn icon(category: &str) -> &'static str {
    match category {
        "fire" => "🔥", "medical" => "🚑", "crash" => "🚗", "violence" | "weapon" => "⚠️", "theft" => "🔓", "alarm" => "🔔", "rescue" => "🛟", "hazmat" => "☣️",
        "pursuit" => "🚓", "missing" | "suspicious" => "🔎", "traffic" => "🚧", "welfare" => "🤝", "animal" => "🐾", "utility" => "⚡", "disturbance" => "📣", _ => "📻",
    }
}
/// What the AI told, with what's known about it; then anything serious it left out. Without the AI, the incidents themselves.
fn gather(c: &Connection, overview: String, notes: &[Note], by_ai: bool, now: i64, span: String) -> Result<Digest> {
    let since = now - HOUR_MS;
    let mut stories: Vec<Story> = vec![];
    let mut told: Vec<i64> = vec![];
    for n in notes {
        let Some(call) = n.call_id.map(|id| db::call(c, id)).transpose()?.flatten() else { continue };
        if let Some(i) = call.incident_id.map(|id| db::incident(c, id)).transpose()?.flatten() {
            if !told.contains(&i.id) {
                told.push(i.id);
                stories.push(Story::of(c, i, n.detail.clone())?);
            }
            continue;
        }
        let spot = call.placement.as_ref().map(|p| (p.lat, p.lon));
        let place = call.placement.as_ref().map(|p| p.label.clone()).filter(|l| !l.is_empty() && !n.title.contains(l.as_str()));
        stories.push(Story { priority: n.priority, category: call.category.unwrap_or_default(), title: n.title.clone(), place, detail: n.detail.clone(), units: vec![], status: String::new(), at: call.started_at, page: ("calls", call.id),
            call: Some((call.id, call.tg_label, call.has_audio)), incident: None, related: 0, spot, audio: None, message: None });
    }
    let least = if by_ai { "p2" } else { "p3" };
    for i in db::incidents(c, "WHERE i.updated_at>=?1 AND i.merged_into IS NULL AND i.priority<=?2 ORDER BY i.priority, i.updated_at DESC LIMIT 12", &[&since, &least])? {
        if !told.contains(&i.id) {
            let detail = i.summary.clone().unwrap_or_default();
            stories.push(Story::of(c, i, detail)?);
        }
    }
    stories.sort_by_key(|s| (s.priority.as_str(), -s.at));
    Ok(Digest { at: now, by_ai, overview, stats: query::stats(c, since)?, stories, span })
}

impl Digest {
    /// "🔴 1 critical · 🟠 3 high · from 334 calls"
    fn counts(&self) -> String {
        let kinds = [(Priority::P1, "critical"), (Priority::P2, "high"), (Priority::P3, "medium"), (Priority::P4, "low")];
        let found = kinds.into_iter().map(|(p, name)| (p, name, self.stories.iter().filter(|s| s.priority == p).count())).filter(|(_, _, n)| *n > 0);
        found.map(|(p, name, n)| format!("{} **{n}** {name}", dot(p))).chain([format!("from {} calls", self.stats.calls)]).collect::<Vec<_>>().join(" · ")
    }
    pub(crate) fn card(&self, can: &Can) -> Value {
        let s = &self.stats;
        let some = |n: i64, one: &str| format!("**{n}** {one}{}", if n == 1 { "" } else { "s" });
        let mut parts = vec![];
        if !self.overview.is_empty() {
            parts.push(escape(&cut(&self.overview, 300)));
        } else if self.stories.is_empty() {
            parts.push("Quiet. Nothing that stands out.".into());
        }
        if !self.stories.is_empty() {
            let gap = if can.full { "\n\n" } else { "\n" };
            let mut shown: Vec<String> = vec![];
            let mut room = ROOM;
            for s in self.stories.iter().take(can.stories.max(1)) {
                let text = if can.full { s.full(can) } else { s.short(can) };
                let Some(left) = room.checked_sub(text.encode_utf16().count() + gap.len()) else { break };
                room = left;
                shown.push(text);
            }
            let more = self.stories.len() - shown.len();
            let more = if more > 0 { format!("\n-# and {more} more") } else { String::new() };
            if can.full {
                parts.push(self.counts());
            }
            parts.push(shown.join(gap) + &more);
        }
        parts.push(format!("-# {} · {} · **{}** open now", some(s.calls, "call"), some(s.incidents, "new incident"), s.open));
        let by = if self.by_ai { "Written by an AI, which can be wrong · " } else { "" };
        json!({
            "title": if self.span.is_empty() { "📻 The last hour".into() } else { format!("📻 The last hour ({})", self.span) }, "url": (!can.site.is_empty()).then(|| can.site.clone()), "description": parts.join("\n\n"),
            "color": self.stories.first().map_or(CALM, |w| color(Some(w.priority))),
            "footer": { "text": format!("{by}Updated") }, "timestamp": sm_core::clock::utc(self.at, "%Y-%m-%dT%H:%M:%SZ"),
        })
    }
}

impl Discord {
    /// Replaces the last summary, so its channel stays one message long. `by_ai`: whether the notes come from the AI, or it was off.
    pub async fn summary(&self, overview: &str, notes: &[Note], by_ai: bool) {
        let (overview, notes) = (overview.to_string(), notes.to_vec());
        let now = now_ms();
        let set = self.0.cfg.get();
        let clock = |ms| sm_core::clock::local(&set.site.timezone, ms, "%-I:%M %p");
        let span = format!("{} to {}", clock(now - HOUR_MS), clock(now));
        let digest = match self.0.db.read_async(move |c| gather(c, overview, &notes, by_ai, now, span)).await {
            Ok(mut d) => { self.link(&set.notify.discord, &mut d); d }
            Err(e) => return tracing::warn!("The Discord summary: {e:#}"),
        };
        *locked(&self.0.summary) = Some(digest.clone());
        let Some(d) = self.settings().filter(|d| d.summary_channel) else { return };
        match self.post_summary(&d, &digest).await {
            Ok(()) => self.fine("summary"),
            Err(e) => self.trouble("summary", &format!("The summary: {e}")),
        }
    }

    /// Where each thing can be heard and read.
    fn link(&self, d: &config::Discord, digest: &mut Digest) {
        for s in &mut digest.stories {
            let call = s.call.as_ref().map(|c| c.0);
            s.audio = s.call.as_ref().filter(|c| c.2).and_then(|c| self.clip(d, &[c.0]));
            s.message = self.0.state.message(&d.guild_id, call, s.incident);
        }
    }

    /// The last one, for the command.
    pub(crate) fn summary_card(&self, can: &Can) -> Option<Value> {
        Some(locked(&self.0.summary).as_ref()?.card(can))
    }

    async fn post_summary(&self, d: &config::Discord, digest: &Digest) -> Result<(), rest::Fail> {
        let channel = self.room(d, "sm:summary", "summary", "The last hour in short", "Scanner Map").await?;
        // No attachments: takes the map away that earlier versions put there.
        let body = json!({ "content": "", "allowed_mentions": mentions(&[]), "embeds": [digest.card(&self.can(d))], "components": [], "attachments": [] });
        if let Some(p) = self.0.state.read(|s| s.summary.clone()).filter(|p| p.channel == channel) {
            match self.quick(d, Method::PATCH, format!("/channels/{}/messages/{}", p.channel, p.message), &body, Duration::from_secs(60)).await {
                Err(rest::Fail::Gone) => {}
                r => return r.map(drop),
            }
        }
        let v = self.post(d, &channel, &body, vec![]).await.inspect_err(|e| if *e == rest::Fail::Gone { self.0.rooms.forget() })?;
        self.0.state.change(|s| s.summary = Some(state::Posted { channel, message: v["id"].as_str().unwrap_or_default().into(), at: now_ms(), ..Default::default() }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn story(p: Priority, title: &str) -> Story {
        Story { priority: p, category: "fire".into(), title: title.into(), place: Some("8630 Fenton St".into()), detail: "Smoke from the roof.".into(), units: vec!["Engine 5".into(), "Truck 12".into(), "Medic 1".into()], status: "En route".into(), at: HOUR_MS, page: ("incidents", 7),
            call: Some((9, "Fire Disp".into(), true)), incident: Some(7), related: 1, spot: Some((39.0, -77.0)), audio: Some("https://x.test/clip/9".into()), message: Some("https://discord.com/channels/1/2/3".into()) }
    }
    fn digest(overview: &str, stories: Vec<Story>) -> Digest {
        Digest { at: 2 * HOUR_MS, by_ai: true, overview: overview.into(), stats: Stats { calls: 13, incidents: 1, ..Default::default() }, stories, span: "1:00 PM to 2:00 PM".into() }
    }

    #[test]
    fn one_card_with_a_line_for_each_thing() {
        let can = Can { site: "https://x.test".into(), stories: 2, ..Default::default() };
        let extra = || story(Priority::P4, "Parked car");
        let card = digest("One house fire, else quiet.", vec![story(Priority::P1, "Structure fire"), story(Priority::P3, "Fire alarm"), extra(), extra()]).card(&can);
        assert_eq!(card["description"], "One house fire, else quiet.\n\n🔥 [**Structure fire**](https://x.test/incidents/7) · 8630 Fenton St · <t:3600:R>\n-# Smoke from the roof. · 3 units\n🔥 [**Fire alarm**](https://x.test/incidents/7) · 8630 Fenton St · <t:3600:R>\n-# and 2 more\n\n-# **13** calls · **1** new incident · **0** open now");
        assert_eq!(card["color"], color(Some(Priority::P1)));
    }

    #[test]
    fn the_full_one_tells_who_went_and_links_to_everything() {
        let can = Can { site: "https://x.test".into(), stories: 1, full: true, ..Default::default() };
        let card = digest("One house fire.", vec![story(Priority::P1, "Structure fire"), story(Priority::P3, "Fire alarm")]).card(&can);
        assert_eq!(card["title"], "📻 The last hour (1:00 PM to 2:00 PM)");
        assert_eq!(card["description"], "One house fire.\n\n🔴 **1** critical · 🟡 **1** medium · from 13 calls\n\n🔴 [**Structure fire — 8630 Fenton St**](https://x.test/incidents/7)\nSmoke from the roof.\n**Status:** En route · **Units:** Engine 5, Truck 12, Medic 1\n<t:3600:t> · Fire Disp · [▶️ Audio](https://x.test/clip/9) · [💬 Message](https://discord.com/channels/1/2/3) · [🗺️ Map](https://x.test/incidents/7) · +1 related call\n-# and 1 more\n\n-# **13** calls · **1** new incident · **0** open now");
        let bare = Story { units: vec![], status: String::new(), call: None, related: 0, audio: None, message: None, ..story(Priority::P2, "Crash") };
        assert_eq!(bare.full(&Can::default()), "🟠 **Crash — 8630 Fenton St**\nSmoke from the roof.\n<t:3600:t> · [🗺️ Map](https://www.google.com/maps?q=39.00000,-77.00000)");
    }

    #[test]
    fn a_quiet_hour_says_so() {
        let card = digest("", vec![]).card(&Can::default());
        assert!(card["description"].as_str().unwrap().starts_with("Quiet.") && card["color"] == CALM);
    }

    #[test]
    fn it_fits_and_cant_ping() {
        let nasty = "@everyone <@&300001> [a](http://b) *".repeat(30);
        let one = Story { title: nasty.clone(), detail: nasty.clone(), place: Some(nasty.clone()), ..story(Priority::P2, "") };
        for full in [false, true] {
            let card = digest(&nasty, vec![one.clone(); 10]).card(&Can { full, stories: 10, ..Default::default() });
            let words = card["description"].as_str().unwrap().encode_utf16().count();
            assert!((1500..4096).contains(&words), "{words}");
            let text = card.to_string();
            assert!(!text.contains("@everyone") && !text.contains("<@&") && !text.contains("](http://b"), "{text}");
        }
    }
}
