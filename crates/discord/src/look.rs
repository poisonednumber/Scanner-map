//! How calls, incidents and units look on Discord. Everything here is built from escaped text.

use crate::text::{cut, escape, is_id, plain, stamp, words};
use serde_json::{Value, json};
use sm_core::{Call, CallSource, Incident, Priority, Service, Unit, UnitStatus, config};

/// Plays the recording in the browser.
pub const LISTEN: &str = "🔊 Listen";
const GREY: u32 = 0x6B7280;

/// What the settings allow under a message.
#[derive(Debug, Clone, Default)]
pub struct Can {
    /// Address of the website, "" when nobody outside can open it.
    pub site: String,
    /// Buttons only do something while the bot is connected.
    pub buttons: bool,
    pub voice: bool,
    pub ask: bool,
    /// "Fix" under calls.
    pub fix: bool,
    /// Each talker apart, instead of a line each.
    pub spaced: bool,
    /// With the type of call, tones, alert words and a link to Google Maps, colored by the most telling of those, as 2.0 did.
    pub detailed: bool,
    pub times: bool,
    pub signal: Tell,
    /// The summary with details and links.
    pub full: bool,
    pub stories: usize,
}
/// When to say how well a call was heard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tell {
    #[default]
    Never,
    Poor,
    Always,
}
/// More isn't a glance any more, and doesn't fit.
const MOST_STORIES: u32 = 10;
/// Under these, words get lost.
const WEAK: i64 = 90;
const POOR: i64 = 75;
impl Can {
    pub fn new(d: &config::Discord, public_url: &str) -> Self {
        let site = public_url.trim().trim_end_matches('/');
        let site = if site.starts_with("https://") || site.starts_with("http://") { site.into() } else { String::new() };
        let signal = match d.signal_note.as_str() { "off" => Tell::Never, "always" => Tell::Always, _ => Tell::Poor };
        Self {
            site, buttons: d.commands || d.voice, voice: d.voice, ask: d.commands && d.ask_button, fix: false, spaced: d.message_style != "compact", detailed: d.message_style == "detailed", times: d.show_times, signal,
            full: d.summary_style != "short", stories: d.summary_stories.clamp(1, MOST_STORIES) as usize,
        }
    }
    pub fn link(&self, what: &str, id: i64) -> Option<String> {
        (!self.site.is_empty()).then(|| format!("{}/{what}/{id}", self.site))
    }
}
impl Tell {
    pub fn note(self, signal: Option<i64>) -> Option<String> {
        match signal? {
            _ if self == Self::Never => None,
            n if n < POOR => Some(format!("📶 poor signal ({n}%)")),
            n if n < WEAK => Some(format!("📶 weak signal ({n}%)")),
            n => (self == Self::Always).then(|| format!("📶 {n}%")),
        }
    }
}

pub fn service(s: Service) -> &'static str {
    match s { Service::Police => "Police", Service::Fire => "Fire", Service::Ems => "EMS", Service::PublicWorks => "Public works", Service::Other => "Other" }
}
pub fn color(p: Option<Priority>) -> u32 {
    match p { Some(Priority::P1) => 0xE5484D, Some(Priority::P2) => 0xF2A33A, Some(Priority::P3) => 0x3E9BDC, _ => 0x8A94A6 }
}
fn dot(s: UnitStatus) -> &'static str {
    match s {
        UnitStatus::Dispatched => "🟡", UnitStatus::EnRoute => "🔵", UnitStatus::OnScene => "🔴", UnitStatus::Transporting | UnitStatus::AtHospital => "🟣",
        UnitStatus::Available => "🟢", UnitStatus::OutOfService | UnitStatus::Unknown => "⚪",
    }
}

/// The best name there is; nothing when the site sends no radio ids. Not escaped yet.
pub fn speaker(s: &CallSource) -> Option<String> {
    let named = |n: &Option<String>| n.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    named(&s.alias).or_else(|| named(&s.unit)).or_else(|| (s.radio_id > 0).then(|| format!("Radio {}", s.radio_id)))
}
/// Who is talking `ms` into the call.
pub fn speaker_at(c: &Call, ms: i64) -> Option<String> {
    c.sources.iter().filter(|s| s.pos_ms <= ms).max_by_key(|s| s.pos_ms).or(c.sources.first()).and_then(speaker)
}
/// Everyone heard in a call, once each, in order.
pub fn speakers(c: &Call) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    for s in c.sources.iter().filter_map(speaker) {
        if !all.contains(&s) {
            all.push(s);
        }
    }
    all
}
fn who(c: &Call) -> String {
    let all = speakers(c);
    let more = if all.len() > 4 { format!(" +{}", all.len() - 4) } else { String::new() };
    if all.is_empty() { String::new() } else { format!("**{}{more}** ", all.iter().take(4).map(|s| escape(&cut(s, 40))).collect::<Vec<_>>().join(", ")) }
}

/// One call on one or two lines. `named`: say which talkgroup, for channels that hold several.
pub fn call_line(c: &Call, can: &Can, named: bool) -> String {
    let tg = if named { format!("`{}` ", plain(&c.tg_label, 40).replace('`', "'")) } else { String::new() };
    let said = if c.transcript.is_empty() { "*no words*".into() } else { escape(&cut(&c.transcript, 900)) };
    let alarm = if c.emergency { "🚨 " } else { "" };
    let place = c.placement.as_ref().filter(|p| !p.label.is_empty()).map(|p| format!("\n📍 {}", escape(&p.label))).unwrap_or_default();
    let link = can.link("calls", c.id).map(|l| format!(" · [open](<{l}>)")).unwrap_or_default();
    format!("{} {alarm}{tg}{}{said}{place}{link}", stamp(c.started_at, "T"), who(c))
}
pub fn call_card(c: &Call, can: &Can) -> Value {
    let kind = c.incident_type.as_ref().map(|t| format!("{} · ", escape(t))).unwrap_or_default();
    let mut fields = vec![json!({ "name": "When", "value": format!("{} ({})", stamp(c.started_at, "f"), stamp(c.started_at, "R")), "inline": true }), json!({ "name": "Length", "value": format!("{:.0} s", c.duration_ms as f64 / 1000.0), "inline": true })];
    if let Some(n) = c.signal {
        fields.push(json!({ "name": "Signal", "value": format!("{n}% clear"), "inline": true }));
    }
    let names = speakers(c);
    if !names.is_empty() {
        fields.push(json!({ "name": "Heard", "value": cut(&escape(&names.join(", ")), 1000) }));
    }
    if let Some(p) = c.placement.as_ref().filter(|p| !p.label.is_empty()) {
        fields.push(json!({ "name": "Where", "value": cut(&escape(&p.label), 1000) }));
    }
    json!({
        "title": cut(&format!("{kind}{}", escape(&c.tg_label)), 250), "url": can.link("calls", c.id), "color": color(c.priority), "fields": fields,
        "description": if c.transcript.is_empty() { "*No words in this call.*".into() } else { cut(&escape(&c.transcript), 3000) },
        "footer": { "text": format!("Call {} · {}", c.id, plain(&c.system_name, 80)) },
    })
}

pub fn incident_title(i: &Incident) -> String {
    let at = i.address.as_ref().map(|a| format!(" at {a}")).unwrap_or_default();
    format!("{} {}{at}", i.priority.as_str().to_uppercase(), i.incident_type)
}
fn ended(i: &Incident) -> Option<&'static str> {
    i.closed_at?;
    Some(match i.close_reason.as_deref() { Some("merged") => "Joined with another incident", Some("quiet") => "Closed, nothing more was heard", _ => "Closed" })
}
/// `picture`: the attached map's file name.
fn standing(i: &Incident) -> String {
    let state = words(i.status.as_str());
    match i.status_at.filter(|_| i.status == sm_core::IncidentStatus::UnderControl) { Some(at) => format!("✅ **{state}** since {}", stamp(at, "t")), None => state }
}
pub fn incident_card(i: &Incident, can: &Can, picture: Option<&str>) -> Value {
    let mut fields = vec![
        json!({ "name": "Status", "value": ended(i).map_or_else(|| standing(i), str::to_string), "inline": true }),
        json!({ "name": "Opened", "value": stamp(i.opened_at, "R"), "inline": true }),
        json!({ "name": "Calls", "value": i.call_count.to_string(), "inline": true }),
    ];
    if !i.units.is_empty() {
        // Whoever left goes last, and out first when there's no room.
        let (gone, here): (Vec<_>, Vec<_>) = i.units.iter().partition(|u| u.cleared_at.is_some());
        let line = |u: &sm_core::IncidentUnit| if u.cleared_at.is_some() { format!("⚪ {} · cleared", escape(&u.name)) } else { format!("{} {} · {}", dot(u.status), escape(&u.name), words(u.status.as_str()).to_lowercase()) };
        fields.push(json!({ "name": "Units", "value": fitting(here.into_iter().chain(gone).map(line), 1000) }));
    }
    if !i.progress.is_empty() {
        fields.push(json!({ "name": "Reported so far", "value": fitting(i.progress.iter().map(|p| format!("✅ {}", escape(p))), 1000) }));
    }
    if !i.talkgroups.is_empty() {
        fields.push(json!({ "name": "Heard on", "value": cut(&escape(&i.talkgroups.join(", ")), 500) }));
    }
    let mark = if i.summary_by_ai { " *(AI)*" } else { "" };
    let note = i.summary.as_deref().map(|s| cut(&escape(s), 1500) + mark).unwrap_or_default();
    let mut card = json!({
        "title": cut(&escape(&incident_title(i)), 250), "url": can.link("incidents", i.id), "description": note,
        "color": if i.closed_at.is_some() { GREY } else { color(Some(i.priority)) }, "fields": fields, "footer": { "text": format!("Incident {}", i.id) },
    });
    if let Some(name) = picture {
        card["image"] = json!({ "url": format!("attachment://{name}") });
    }
    card
}
/// Whole lines only, and how many didn't fit.
pub fn fitting(lines: impl Iterator<Item = String>, max: usize) -> String {
    let all: Vec<String> = lines.collect();
    let mut out = String::new();
    for (n, l) in all.iter().enumerate() {
        if out.chars().count() + l.chars().count() + 12 > max {
            out.push_str(&format!("+{} more", all.len() - n));
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    out.trim_end().into()
}
pub fn incident_line(i: &Incident) -> String {
    let units = i.units.iter().filter(|u| u.cleared_at.is_none()).count();
    let state = ended(i).map_or_else(|| words(i.status.as_str()), str::to_string);
    format!("**{}** · {state} · {units} units · {}", escape(&cut(&incident_title(i), 150)), stamp(i.opened_at, "R"))
}
pub fn unit_line(u: &Unit, at: Option<&str>) -> String {
    let place = at.map(|a| format!(" · {}", escape(&cut(a, 80)))).unwrap_or_default();
    let since = u.status_at.map(|t| format!(" {}", stamp(t, "R"))).unwrap_or_default();
    format!("{} **{}** · {}{since}{place}", dot(u.status), escape(&u.name), words(u.status.as_str()).to_lowercase())
}

// ---------------------------------------------------------------- buttons

/// 1 blue, 2 grey, 3 green, 4 red.
pub fn button(style: u8, label: &str, id: String) -> Value {
    json!({ "type": 2, "style": style, "label": label, "custom_id": id })
}
/// A button's name for several calls. It holds 100 letters.
pub fn naming(what: &str, calls: impl Iterator<Item = i64>) -> String {
    let mut id = format!("{what}:");
    for c in calls {
        let more = if id.ends_with(':') { c.to_string() } else { format!(",{c}") };
        if id.len() + more.len() <= 100 {
            id.push_str(&more);
        }
    }
    id
}
pub fn open(label: &str, url: String) -> Value {
    json!({ "type": 2, "style": 5, "label": label, "url": url })
}
pub fn row(items: Vec<Value>) -> Value {
    if items.is_empty() { json!([]) } else { json!([{ "type": 1, "components": items }]) }
}
/// A list to choose from. `options`: (value, label, detail).
pub fn choice(id: &str, hint: &str, options: Vec<(String, String, String)>) -> Value {
    let options: Vec<Value> = options.into_iter().take(25).map(|(value, label, detail)| {
        let mut o = json!({ "value": value, "label": plain(&label, 95) });
        if !detail.is_empty() {
            o["description"] = plain(&detail, 95).into();
        }
        o
    }).collect();
    if options.is_empty() { json!([]) } else { json!([{ "type": 1, "components": [{ "type": 3, "custom_id": id, "placeholder": hint, "options": options }] }]) }
}
pub fn call_buttons(c: &Call, can: &Can, listen: Option<String>) -> Value {
    let mut b: Vec<Value> = listen.map(|l| open(LISTEN, l)).into_iter().collect();
    if can.buttons && can.voice && c.has_audio {
        b.push(button(2, "▶ Play in voice", format!("play:{}", c.id)));
    }
    if can.buttons && let Some(i) = c.incident_id {
        b.push(button(2, "Incident", format!("inc:{i}")));
    }
    if let Some(l) = can.link("calls", c.id) {
        b.push(open("Open on map", l));
    } else if can.buttons && c.placement.is_some() {
        b.push(button(2, "Map", format!("where:{}", c.id)));
    }
    if can.fix && c.has_audio {
        b.push(crate::fix::button(&[c.id]));
    }
    row(b)
}
pub fn incident_buttons(i: &Incident, can: &Can) -> Value {
    let mut b = vec![];
    if let Some(l) = can.link("incidents", i.id) {
        b.push(open("Open on map", l));
    } else if can.buttons && i.placement.is_some() {
        b.push(button(2, "Map", format!("map:{}", i.id)));
    }
    if can.buttons {
        b.push(button(2, "Calls", format!("calls:{}", i.id)));
        if i.closed_at.is_none() {
            b.push(button(1, "Follow", format!("follow:{}", i.id)));
            b.push(button(2, "Priority", format!("prio:{}", i.id)));
            b.push(button(4, "Close", format!("close:{}", i.id)));
        }
    }
    row(b)
}
/// The ids in a button's name, checked.
pub fn number(s: &str) -> Option<i64> {
    (s.len() < 19).then(|| s.parse().ok()).flatten().filter(|n| *n >= 0)
}
pub fn ping(role: &str) -> Option<String> {
    is_id(role).then(|| format!("<@&{role}>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(radio: i64, pos: i64, alias: Option<&str>, unit: Option<&str>) -> CallSource {
        CallSource { radio_id: radio, pos_ms: pos, alias: alias.map(Into::into), unit: unit.map(Into::into), ..Default::default() }
    }

    #[test]
    fn a_speaker_is_the_alias_then_the_unit_then_the_number_then_nobody() {
        assert_eq!(speaker(&src(7, 0, Some("E74 OIC"), Some("Engine 74"))).unwrap(), "E74 OIC");
        assert_eq!(speaker(&src(7, 0, Some(" "), Some("Engine 74"))).unwrap(), "Engine 74");
        assert_eq!(speaker(&src(7, 0, None, None)).unwrap(), "Radio 7");
        assert_eq!(speaker(&src(0, 0, None, None)), None);
        let c = Call { sources: vec![src(1, 0, None, None), src(2, 3000, Some("M7"), None), src(1, 6000, None, None)], ..Default::default() };
        let at: Vec<_> = [0, 2999, 3000, 7000].iter().map(|t| speaker_at(&c, *t).unwrap()).collect();
        assert_eq!(at, ["Radio 1", "Radio 1", "M7", "Radio 1"]);
        assert_eq!(speakers(&c), ["Radio 1", "M7"]);
        assert!(!call_line(&Call::default(), &Can::default(), false).contains("**"), "no radio ids, no name");
    }

    #[test]
    fn radio_text_cant_ping_or_format_anywhere() {
        let nasty = "<@&300001> @everyone **x** [a](http://b)";
        let c = Call { transcript: nasty.into(), tg_label: nasty.into(), sources: vec![src(1, 0, Some(nasty), None)], incident_type: Some(nasty.into()), ..Default::default() };
        let i = Incident { incident_type: nasty.into(), address: Some(nasty.into()), summary: Some(nasty.into()), units: vec![sm_core::IncidentUnit { name: nasty.into(), ..Default::default() }], talkgroups: vec![nasty.into()], ..Default::default() };
        let can = Can { site: "https://x.test".into(), buttons: true, voice: true, ..Default::default() };
        for t in [call_line(&c, &can, true), call_card(&c, &can).to_string(), incident_card(&i, &can, None).to_string(), incident_line(&i), incident_buttons(&i, &can).to_string()] {
            assert!(!t.contains("@everyone") && !t.contains("<@&") && !t.contains("](http://b"), "{t}");
        }
    }

    #[test]
    fn cards_stay_within_discords_limits() {
        let units = (0..80).map(|n| sm_core::IncidentUnit { name: format!("Engine Company {n}"), cleared_at: (n < 5).then_some(1), ..Default::default() }).collect();
        let i = Incident { incident_type: "x".repeat(900), summary: Some("y".repeat(9000)), units, ..Default::default() };
        let v = incident_card(&i, &Can::default(), Some("map.png"));
        assert!(v["title"].as_str().unwrap().chars().count() <= 256);
        let units = v["fields"][3]["value"].as_str().unwrap();
        assert!(units.chars().count() <= 1024 && units.contains("more") && !units.contains("cleared"), "{units}");
        assert!(v.to_string().chars().count() < 6000);
        assert_eq!(incident_buttons(&i, &Can::default()), json!([]), "without a connection no button would answer");
    }
}
