//! Calls that follow each other read as one conversation: a single message that grows, with one recording of all of it.

use crate::look::{self, Can};
use crate::rest::File;
use crate::text::{cut, escape, plain, slug, stamp};
use crate::Discord;
use bytes::Bytes;
use serde_json::{Value, json};
use sm_core::{Call, Priority, Tone, config};

/// Radio silence longer than this ends a conversation.
const PAUSE_MS: i64 = 15_000;
/// So an endless one still gets a new message now and then.
const LONGEST_MS: i64 = 10 * 60_000;
const MOST_CALLS: usize = 25;
const MOST_LETTERS: usize = 3700;
/// Name, time, length, link and signal above what someone said.
const HEAD_LETTERS: usize = 190;
const KBPS: u32 = 32;
/// Discord takes ten megabytes in one message.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// Speech to text is this unsure about when a piece starts.
const NEAR_MS: i64 = 400;

/// What a conversation keeps of a call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Said {
    pub call: i64,
    group: (i64, i64),
    label: String,
    start: i64,
    end: i64,
    audio: bool,
    priority: Option<Priority>,
    emergency: bool,
    signal: Option<i64>,
    turns: Vec<Turn>,
    place: Option<String>,
    incident: Option<i64>,
    /// For the detailed look.
    system: String,
    spot: (f64, f64),
    kind: Option<String>,
    tones: Vec<String>,
    keywords: Vec<String>,
}
#[derive(Debug, Clone, Default, PartialEq)]
struct Turn {
    /// "" when nobody knows who.
    who: String,
    text: String,
    at: i64,
    ms: i64,
}
impl Said {
    pub fn of(c: &Call) -> Self {
        Self {
            call: c.id, group: (c.system_id, c.tgid), label: plain(&c.tg_label, 60), start: c.started_at, end: c.started_at + c.duration_ms.max(0), audio: c.has_audio, priority: c.priority,
            emergency: c.emergency, signal: c.signal, turns: turns(c), place: c.placement.as_ref().map(|p| p.label.clone()).filter(|l| !l.is_empty()), incident: c.incident_id,
            system: plain(&c.system_name, 80), spot: c.placement.as_ref().map(|p| (p.lat, p.lon)).unwrap_or_default(),
            kind: c.incident_type.as_deref().map(str::trim).filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("other")).map(|t| escape(&cut(t, 80))),
            tones: c.tones.iter().take(4).map(tone).collect(), keywords: c.keywords.iter().filter(|k| !k.trim().is_empty()).take(8).map(|k| escape(&cut(k.trim(), 60))).collect(),
        }
    }
    /// Two links instead of one, and the words said again.
    fn detail_letters(&self) -> usize {
        let words = |l: &[String]| l.iter().map(|w| w.chars().count() + 10).sum::<usize>();
        self.place.as_ref().map_or(0, |_| 110) + self.kind.as_ref().map_or(0, |k| k.chars().count() + 8) + words(&self.tones) + 2 * words(&self.keywords)
    }
    fn letters(&self) -> usize {
        self.turns.iter().map(|t| t.who.chars().count() + t.text.chars().count() + HEAD_LETTERS).sum::<usize>() + self.place.as_ref().map_or(0, |p| p.chars().count() + 90) + self.label.chars().count() + self.detail_letters()
    }
}

/// "Station 16", "Two-tone 812 Hz + 1516 Hz".
fn tone(t: &Tone) -> String {
    let kind = match t.kind.as_str() { "two_tone" => "Two-tone", "hi_low" => "Warble", "pulsed" => "Pulsed tone", "long" => "Long tone", "dtmf" => "Touch tones", _ => "Tone" };
    let label = t.label.as_deref().map(str::trim).filter(|l| !l.is_empty());
    label.map_or_else(|| format!("{kind} {}", t.freqs_hz.iter().take(4).map(|f| format!("{f:.0} Hz")).collect::<Vec<_>>().join(" + ")).trim_end().to_string(), |l| escape(&cut(l, 60)))
}

/// Alert words in bold, whole ones only. Both are escaped already.
fn bold(text: &str, words: &[String]) -> String {
    let low = text.to_ascii_lowercase();
    let ends = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let mut found: Vec<(usize, usize)> = words.iter().flat_map(|w| {
        let w = w.to_ascii_lowercase();
        low.match_indices(&w).map(|(at, m)| (at, at + m.len())).filter(|(a, b)| ends(low[..*a].chars().next_back()) && ends(low[*b..].chars().next())).collect::<Vec<_>>()
    }).collect();
    // The longest wins where they overlap, as in "fire" and "structure fire".
    found.sort_by_key(|(a, b)| (*a, std::cmp::Reverse(*b)));
    let (mut out, mut at) = (String::with_capacity(text.len() + 16), 0);
    for (a, b) in found {
        if a >= at {
            out.push_str(&text[at..a]);
            out.push_str(&format!("**{}**", &text[a..b]));
            at = b;
        }
    }
    out + &text[at..]
}

/// What the detailed look adds under a call: where and what, then why it stands out.
fn details(s: &Said, new_place: bool, can: &Can) -> Option<String> {
    let mut what: Vec<String> = vec![];
    if let Some(p) = s.place.as_deref().filter(|_| new_place) {
        what.push(format!("📍 [{}](https://www.google.com/maps/search/?api=1&query={:.6},{:.6})", escape(&cut(p, 100)), s.spot.0, s.spot.1));
        what.extend(can.link("calls", s.call).map(|l| format!("[🗺️ Map]({l})")));
    }
    what.extend(s.kind.as_ref().map(|k| format!("🏷️ {k}")));
    let mut why: Vec<String> = vec![];
    if !s.tones.is_empty() {
        why.push(format!("🔔 {}", s.tones.join(", ")));
    }
    if !s.keywords.is_empty() {
        why.push(format!("🔑 {}", s.keywords.join(", ")));
    }
    let lines: Vec<String> = [what, why].iter().filter(|l| !l.is_empty()).map(|l| l.join(" · ")).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}
/// The most telling thing in any of these calls.
fn telling(said: &[&Said]) -> u32 {
    let any = |f: fn(&Said) -> bool| said.iter().any(|s| f(s));
    if any(|s| s.emergency) { 0xDC2626 } else if any(|s| !s.tones.is_empty()) { 0xF97316 } else if any(|s| !s.keywords.is_empty()) { 0xEAB308 } else if any(|s| s.place.is_some()) { 0x3B82F6 } else { 0x22C55E }
}

fn turns(c: &Call) -> Vec<Turn> {
    let everyone = look::speakers(c);
    let whole = || vec![Turn { who: name(&everyone), text: escape(&cut(&c.transcript, 900)), at: c.started_at, ms: c.duration_ms.max(0) }];
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    // Pieces that don't add up to the words shown everywhere else are from before a correction.
    if everyone.len() < 2 || c.transcript.chars().count() > 900 || bare(&c.segments.iter().map(|s| s.text.as_str()).collect::<String>()) != bare(&c.transcript) {
        return whole();
    }
    let mut out: Vec<Turn> = vec![];
    for s in &c.segments {
        let mut who: Vec<String> = look::speaker_at(c, s.start_ms + NEAR_MS).into_iter().collect();
        // Several may have spoken inside one piece.
        for other in c.sources.iter().filter(|x| x.pos_ms > s.start_ms + NEAR_MS && x.pos_ms < s.end_ms - NEAR_MS).filter_map(look::speaker) {
            if !who.contains(&other) {
                who.push(other);
            }
        }
        let (who, text) = (name(&who), escape(s.text.trim()));
        match out.last_mut() {
            Some(last) if last.who == who => { last.text.push(' '); last.text.push_str(&text); }
            _ => out.push(Turn { who, text, at: c.started_at + s.start_ms, ms: 0 }),
        }
    }
    let ends: Vec<i64> = out.iter().skip(1).map(|t| t.at).chain([c.started_at + c.duration_ms]).collect();
    out.into_iter().zip(ends).map(|(t, end)| Turn { ms: (end - t.at).max(0), ..t }).collect()
}
fn name(all: &[String]) -> String {
    let more = if all.len() > 4 { format!(" +{}", all.len() - 4) } else { String::new() };
    all.iter().take(4).map(|s| escape(&cut(s, 40))).collect::<Vec<_>>().join(", ") + &more
}

/// Whether `next` carries on what was said so far.
pub fn goes_on(said: &[Said], next: &Said) -> bool {
    let (Some(start), Some(end)) = (said.iter().map(|s| s.start).min(), said.iter().map(|s| s.end).max()) else { return true };
    // Calls are written down side by side, so one can come out a little before its turn.
    next.start - end <= PAUSE_MS && start - next.end <= PAUSE_MS && next.end - start <= LONGEST_MS
        && said.len() < MOST_CALLS && said.iter().map(Said::letters).sum::<usize>() + next.letters() <= MOST_LETTERS
}

/// "📍 12 Main St", with a link when there's a website to open.
fn spot(place: &str, call: i64, can: &Can) -> String {
    let name = escape(&cut(place, 100));
    can.link("calls", call).map_or_else(|| format!("📍 {name}"), |l| format!("📍 [{name}]({l})"))
}

/// A line for each talker.
fn lines(said: &[&Said], several: bool, can: &Can) -> String {
    let mut lines: Vec<String> = vec![];
    let (mut group, mut place, mut speaker) = (None, None, "");
    for s in said {
        if several && group != Some(s.group) {
            lines.push(format!("-# {}", escape(&s.label)));
            speaker = "";
        }
        group = Some(s.group);
        for (n, Turn { who, text, .. }) in s.turns.iter().enumerate() {
            let alarm = if s.emergency && n == 0 { "🚨 " } else { "" };
            let heard = can.signal.note(s.signal).filter(|_| n == 0).map(|h| format!(" · {h}")).unwrap_or_default();
            match lines.last_mut() {
                Some(last) if !who.is_empty() && who == speaker && alarm.is_empty() && heard.is_empty() => { last.push(' '); last.push_str(text); }
                _ if who.is_empty() => lines.push(format!("{alarm}{text}{heard}")),
                _ => lines.push(format!("{alarm}**{who}**{heard}**:** {text}").replace("****", "")),
            }
            speaker = who;
        }
        if s.place.is_some() && s.place != place {
            place.clone_from(&s.place);
            lines.push(spot(s.place.as_deref().unwrap_or_default(), s.call, can));
            speaker = "";
        }
    }
    lines.join("\n")
}

/// Each talker apart: who, when, how long and a link to hear it, then the words.
fn blocks(said: &[&Said], several: bool, can: &Can, clip: Clip) -> String {
    #[derive(Default)]
    struct Block<'a> { group: Option<&'a str>, who: &'a str, alarm: bool, at: i64, ms: i64, calls: Vec<i64>, signal: Option<i64>, text: String, under: Option<String> }
    let mut all: Vec<Block> = vec![];
    let (mut group, mut place) = (None, None);
    for s in said {
        let new = several && group != Some(s.group);
        group = Some(s.group);
        for (n, t) in s.turns.iter().enumerate() {
            let first = n == 0;
            let alarm = s.emergency && first;
            let calls = if first && s.audio { vec![s.call] } else { vec![] };
            let text = if can.detailed { bold(&t.text, &s.keywords) } else { t.text.clone() };
            match all.last_mut() {
                Some(b) if !t.who.is_empty() && b.who == t.who && !alarm && b.under.is_none() && !(new && first) => {
                    b.text.push(' ');
                    b.text.push_str(&text);
                    b.ms += t.ms;
                    b.calls.extend(calls);
                    b.signal = [b.signal, s.signal].into_iter().flatten().min();
                }
                _ => all.push(Block { group: (new && first).then_some(s.label.as_str()), who: &t.who, alarm, at: t.at, ms: t.ms, calls, signal: s.signal, text, under: None }),
            }
        }
        let new_place = s.place.is_some() && s.place != place;
        if new_place {
            place.clone_from(&s.place);
        }
        let under = if can.detailed { details(s, new_place, can) } else { s.place.as_deref().filter(|_| new_place).map(|p| spot(p, s.call, can)) };
        if let Some(b) = all.last_mut().filter(|_| under.is_some()) {
            b.under = under;
        }
    }
    let show = |b: &Block| {
        let who = (!b.who.is_empty()).then(|| format!("**{}**", b.who));
        let time = can.times.then(|| stamp(b.at, "T"));
        let long = (can.times && b.ms >= 500).then(|| format!("{}s", (b.ms + 500) / 1000));
        let hear = if b.calls.is_empty() { None } else { clip(&b.calls).map(|l| format!("[▶️ Audio]({l})")) };
        let head: Vec<String> = [who, time, long, hear, can.signal.note(b.signal)].into_iter().flatten().collect();
        let head = format!("{}{}", if b.alarm { "🚨 " } else { "" }, head.join(" · "));
        let parts = [b.group.map(|g| format!("-# {}", escape(g))), (!head.is_empty()).then_some(head), Some(format!("> {}", b.text)), b.under.clone()];
        parts.into_iter().flatten().collect::<Vec<_>>().join("\n")
    };
    all.iter().map(show).collect::<Vec<_>>().join("\n\n")
}

/// Makes a link that plays these calls.
pub type Clip<'a> = &'a dyn Fn(&[i64]) -> Option<String>;

pub fn card(said: &[Said], can: &Can, clip: Clip) -> Value {
    let mut said: Vec<&Said> = said.iter().collect();
    said.sort_by_key(|s| (s.start, s.call));
    let Some(first) = said.first() else { return Value::Null };
    let mut groups: Vec<&Said> = vec![];
    for s in &said {
        if !groups.iter().any(|g| g.group == s.group) {
            groups.push(s);
        }
    }
    let several = groups.len() > 1;
    let text = if can.spaced { blocks(&said, several, can, clip) } else { lines(&said, several, can) };
    let ms: i64 = said.iter().map(|s| s.end - s.start).sum();
    let system = if can.detailed && !several && !first.system.is_empty() { format!("{} · ", first.system) } else { String::new() };
    let color = if can.detailed { telling(&said) } else { look::color(said.iter().filter_map(|s| s.priority).min_by_key(|p| p.as_str())) };
    let count = if said.len() == 1 { String::new() } else { format!("{} calls · ", said.len()) };
    json!({
        "title": cut(&groups.iter().map(|g| escape(&g.label)).collect::<Vec<_>>().join(" + "), 250), "url": can.link("calls", first.call),
        "description": cut(&text, 4090), "color": color,
        "footer": { "text": format!("{system}{count}{} s", (ms + 500) / 1000) }, "timestamp": sm_core::clock::utc(first.start, "%Y-%m-%dT%H:%M:%SZ"),
    })
}

/// An alert in the detailed look, as 2.0 sent it: the whole call, why it stands out, and the way to it in its own channel.
/// `title` is for alerts that aren't about words.
pub fn alert(c: &Call, title: &str, at: i64, jump: Option<&str>, can: &Can, clip: Clip) -> Value {
    let s = Said::of(c);
    let mut names: Vec<&str> = s.turns.iter().map(|t| t.who.as_str()).filter(|w| !w.is_empty()).collect();
    names.sort_unstable();
    names.dedup();
    let several = s.turns.len() > 1;
    let who = if several && names.len() > 1 { Some(format!("**{} radios**", names.len())) } else { names.first().map(|n| format!("**{n}**")) };
    let time = can.times.then(|| stamp(s.start, "T"));
    let long = (can.times && s.end - s.start >= 500).then(|| format!("{}s", (s.end - s.start + 500) / 1000));
    let hear = if s.audio { clip(&[s.call]).map(|l| format!("[▶️ Audio]({l})")) } else { None };
    let head = [s.emergency.then(|| "🚨 **EMERGENCY**".to_string()), who, time, long, hear, can.signal.note(s.signal)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let line = |t: &Turn| if several && !t.who.is_empty() { format!("> **{}**: {}", t.who, bold(&t.text, &s.keywords)) } else { format!("> {}", bold(&t.text, &s.keywords)) };
    let words = s.turns.iter().filter(|t| !t.text.is_empty()).map(line);
    let text = (!head.is_empty()).then_some(head).into_iter().chain(words).chain(details(&s, true, can)).collect::<Vec<_>>().join("\n");
    let jump_line = jump.map(|l| format!("\n\n[↗️ Jump to message]({l})")).unwrap_or_default();
    let why = if s.keywords.is_empty() { escape(title) } else { format!("🔑 {}", s.keywords.join(", ")) };
    json!({
        "title": cut(&format!("{why} · {}", escape(&s.label)), 250), "url": if jump.is_none() { can.link("calls", s.call) } else { None },
        "description": cut(&text, 3800) + &jump_line, "color": if s.emergency { 0xDC2626 } else { 0xFF0000 },
        "footer": { "text": s.system }, "timestamp": sm_core::clock::utc(at, "%Y-%m-%dT%H:%M:%SZ"),
    })
}

pub fn buttons(said: &[Said], can: &Can, listen: Option<String>) -> Value {
    let mut b: Vec<Value> = listen.map(|l| look::open(look::LISTEN, l)).into_iter().collect();
    let mut heard: Vec<&Said> = said.iter().filter(|s| s.audio).collect();
    heard.sort_by_key(|s| (s.start, s.call));
    if can.buttons && can.voice && !heard.is_empty() {
        b.push(look::button(2, "▶ Play in voice", look::naming("play", heard.iter().map(|s| s.call))));
    }
    if can.buttons && let Some(i) = said.iter().rev().find_map(|s| s.incident) {
        b.push(look::button(2, "Incident", format!("inc:{i}")));
    }
    if can.ask {
        b.push(look::button(2, "🤖 Ask AI", crate::commands::ASK.into()));
    }
    if can.buttons && can.site.is_empty() && let Some(s) = said.iter().rev().find(|s| s.place.is_some()) {
        b.push(look::button(2, "Map", format!("where:{}", s.call)));
    }
    if can.fix && !heard.is_empty() {
        b.push(crate::fix::button(&heard.iter().map(|s| s.call).collect::<Vec<_>>()));
    }
    look::row(b)
}

impl Discord {
    /// A link that plays these calls, when the settings want links.
    pub(crate) fn clip(&self, d: &config::Discord, calls: &[i64]) -> Option<String> {
        self.0.host.get().filter(|_| d.links_audio())?.clip(calls)
    }
    /// A link to all the calls after each other, the same as a file, or both, as the settings say.
    pub(crate) async fn recording(&self, d: &config::Discord, said: &[Said]) -> (Option<String>, Vec<File>) {
        let mut heard: Vec<&Said> = said.iter().filter(|s| s.audio).collect();
        heard.sort_by_key(|s| (s.start, s.call));
        let Some(first) = heard.first() else { return (None, vec![]) };
        self.to_hear(d, &first.label, &heard.iter().map(|s| s.call).collect::<Vec<_>>()).await
    }
    pub(crate) async fn to_hear(&self, d: &config::Discord, label: &str, calls: &[i64]) -> (Option<String>, Vec<File>) {
        let link = self.clip(d, calls);
        // Nobody could open a link to a website without a public address.
        let send = d.sends_audio() || d.links_audio() && link.is_none();
        (link, if send { self.file(label, calls).await.into_iter().collect() } else { vec![] })
    }
    async fn file(&self, label: &str, calls: &[i64]) -> Option<File> {
        let mut parts = vec![];
        for id in calls {
            parts.extend(self.0.host.get()?.audio(*id).await);
        }
        let made = tokio::task::spawn_blocking(move || sm_storage::together(&parts).map(|pcm| sm_storage::mp3(&pcm, KBPS)).transpose()).await.ok()?;
        match made {
            Ok(data) => data.filter(|d| d.len() <= MAX_BYTES).map(|d| File { name: format!("{}.mp3", slug(label)), data: Bytes::from(d) }),
            Err(e) => { tracing::warn!("A recording couldn't be made for Discord: {e:#}"); None }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Tell;
    use sm_core::{CallSource, Placement, Segment};

    fn call(id: i64, at_s: i64, who: &str, words: &str) -> Call {
        Call { id, system_id: 1, tgid: 101, tg_label: "Fire Disp".into(), started_at: at_s * 1000, duration_ms: 4000, transcript: words.into(), has_audio: true, sources: vec![CallSource { radio_id: 7, alias: Some(who.into()), ..Default::default() }], ..Default::default() }
    }

    #[test]
    fn it_goes_on_until_the_radio_is_quiet_for_a_while() {
        let a = [Said::of(&call(1, 100, "E5", "On scene."))];
        let next = |at| Said::of(&call(2, at, "E5", "x"));
        assert!(goes_on(&a, &next(119)) && !goes_on(&a, &next(120)), "fifteen seconds after the end");
        assert!(goes_on(&a, &next(95)) && !goes_on(&a, &next(50)), "written down before its turn");
        assert!(!goes_on(&a, &Said::of(&call(2, 101, "E5", &"x".repeat(5000)))) || Said::of(&call(2, 101, "E5", &"x".repeat(5000))).letters() < 1200);
        assert!(!goes_on(&vec![a[0].clone(); MOST_CALLS], &next(105)));
    }

    #[test]
    fn it_reads_as_a_conversation_in_the_order_it_was_said() {
        let placed = Call { placement: Some(Placement { label: "12 Main St".into(), ..Default::default() }), ..call(3, 112, "E5", "Going to twelve Main.") };
        let said: Vec<Said> = [call(2, 105, "Dispatch", "Copy, Engine 5."), call(1, 100, "E5", "On scene."), placed, call(4, 118, "E5", "Nothing showing.")].iter().map(Said::of).collect();
        let c = card(&said, &Can { site: "https://x.test".into(), ..Default::default() }, &|_| None);
        assert_eq!(c["description"], "**E5:** On scene.\n**Dispatch:** Copy, Engine 5.\n**E5:** Going to twelve Main.\n📍 [12 Main St](https://x.test/calls/3)\n**E5:** Nothing showing.");
        assert_eq!((&c["title"], &c["footer"]["text"]), (&json!("Fire Disp"), &json!("4 calls · 16 s")));
        let b = buttons(&said, &Can { buttons: true, voice: true, ..Default::default() }, Some("https://x.test/clip".into())).to_string();
        assert!(b.contains("play:1,2,3,4") && b.contains("where:3") && b.contains("https://x.test/clip"), "{b}");
    }

    const SPACED: Can = Can { site: String::new(), buttons: false, voice: false, ask: false, fix: false, spaced: true, detailed: false, times: true, signal: Tell::Poor, full: true, stories: 6 };
    fn hear(calls: &[i64]) -> Option<String> {
        Some(format!("https://x.test/clip/{}", calls.iter().map(i64::to_string).collect::<Vec<_>>().join("-")))
    }

    #[test]
    fn each_talker_stands_apart_with_time_length_and_sound() {
        let bad = Call { signal: Some(80), placement: Some(Placement { label: "12 Main St".into(), ..Default::default() }), ..call(3, 111, "Dispatch", "Copy.") };
        let good = |c: Call| Call { signal: Some(98), ..c };
        let said: Vec<Said> = [good(call(1, 100, "E5", "On scene.")), good(call(2, 105, "E5", "Nothing showing.")), bad, good(call(4, 116, "", "No name."))].iter().map(Said::of).collect();
        let c = card(&said, &SPACED, &hear);
        assert_eq!(c["description"], "**E5** · <t:100:T> · 8s · [▶️ Audio](https://x.test/clip/1-2)\n> On scene. Nothing showing.\n\n**Dispatch** · <t:111:T> · 4s · [▶️ Audio](https://x.test/clip/3) · 📶 weak signal (80%)\n> Copy.\n📍 12 Main St\n\n**Radio 7** · <t:116:T> · 4s · [▶️ Audio](https://x.test/clip/4)\n> No name.");
        let plain = card(&said[..1], &Can { times: false, signal: Tell::Always, ..SPACED }, &|_| None);
        assert_eq!(plain["description"], "**E5** · 📶 98%\n> On scene.");
        let compact = card(&said[2..3], &Can { signal: Tell::Poor, ..Default::default() }, &hear);
        assert_eq!(compact["description"], "**Dispatch** · 📶 weak signal (80%)**:** Copy.\n📍 12 Main St");
    }

    fn detailed(site: &str) -> Can {
        Can { detailed: true, site: site.into(), ..SPACED }
    }
    fn page(freqs: &[f32], label: Option<&str>) -> Tone {
        Tone { kind: "two_tone".into(), freqs_hz: freqs.into(), start_ms: 0, end_ms: 900, label: label.map(Into::into) }
    }

    #[test]
    fn the_detailed_look_says_where_what_and_why() {
        let can = detailed("https://x.test");
        let c = Call {
            system_name: "County".into(), incident_type: Some("Shots fired".into()), keywords: vec!["shots fired".into(), "fire".into()], tones: vec![page(&[812.4, 1516.0], None), page(&[600.0], Some("Station 16"))],
            placement: Some(Placement { label: "123 Main St".into(), lat: 30.1, lon: -95.5, ..Default::default() }), ..call(1, 100, "4D21", "Shots fired, 123 Main. No fires; Fire is coming.")
        };
        let one = card(&[Said::of(&c)], &can, &hear);
        assert_eq!(one["description"], "**4D21** · <t:100:T> · 4s · [▶️ Audio](https://x.test/clip/1)\n> **Shots fired**, 123 Main. No fires; **Fire** is coming.\n📍 [123 Main St](https://www.google.com/maps/search/?api=1&query=30.100000,-95.500000) · [🗺️ Map](https://x.test/calls/1) · 🏷️ Shots fired\n🔔 Two-tone 812 Hz + 1516 Hz, Station 16 · 🔑 shots fired, fire");
        assert_eq!((&one["color"], &one["footer"]["text"]), (&json!(0xF97316), &json!("County · 4 s")));
        // Nothing to add, nothing added; the same address isn't told twice.
        let again = Call { incident_type: Some("Other".into()), keywords: vec![], tones: vec![], ..Call { id: 2, started_at: 105_000, ..c.clone() } };
        let two = card(&[Said::of(&c), Said::of(&again)], &can, &|_| None);
        assert!(two["description"].as_str().unwrap().ends_with("\n\n**4D21** · <t:105:T> · 4s\n> Shots fired, 123 Main. No fires; Fire is coming."), "{two}");
        assert_eq!(card(&[Said::of(&call(3, 100, "E5", "Copy."))], &can, &|_| None)["color"], 0x22C55E);
        assert!(!card(&[Said::of(&c)], &SPACED, &|_| None).to_string().contains("🔑"), "the other looks stay as they were");
        let nasty = Call { keywords: vec!["@everyone [a](http://b)".into(), "é".into()], incident_type: Some("<@&300001>".into()), ..call(4, 100, "E5", "@everyone [a](http://b) café é") };
        let said = card(&[Said::of(&nasty)], &can, &|_| None).to_string();
        assert!(!said.contains("@everyone") && !said.contains("<@&") && !said.contains("](http://b") && said.contains("café **é**"), "{said}");
    }

    #[test]
    fn an_alert_shows_the_whole_call_and_the_way_to_it() {
        let can = Can { signal: Tell::Always, ..detailed("https://x.test") };
        let mut c = Call { system_name: "County".into(), keywords: vec!["sample mist".into()], ..call(1, 100, "E35", "We are at sample mist. Copy.") };
        c.sources.push(CallSource { radio_id: 8, pos_ms: 2000, alias: Some("Disp".into()), ..Default::default() });
        let piece = |a, b, t: &str| Segment { start_ms: a, end_ms: b, text: t.into(), ..Default::default() };
        c.segments = vec![piece(0, 1900, "We are at sample mist."), piece(2000, 4000, "Copy.")];
        let a = alert(&c, "Fire", 200_000, Some("https://discord.com/channels/1/2/3"), &can, &hear);
        assert_eq!(a["title"], "🔑 sample mist · Fire Disp");
        assert_eq!(a["description"], "**2 radios** · <t:100:T> · 4s · [▶️ Audio](https://x.test/clip/1)\n> **E35**: We are at **sample mist**.\n> **Disp**: Copy.\n🔑 sample mist\n\n[↗️ Jump to message](https://discord.com/channels/1/2/3)");
        assert_eq!((&a["footer"]["text"], &a["url"], &a["timestamp"]), (&json!("County"), &Value::Null, &json!("1970-01-01T00:03:20Z")));
        // An alert about something else than words, for a call that has no message of its own.
        let other = alert(&Call { emergency: true, ..call(2, 100, "E5", "Mayday.") }, "Emergency @everyone", 0, None, &can, &|_| None);
        assert_eq!((&other["description"], &other["url"], &other["color"]), (&json!("🚨 **EMERGENCY** · **E5** · <t:100:T> · 4s\n> Mayday."), &json!("https://x.test/calls/2"), &json!(0xDC2626)));
        assert!(other["title"].as_str().unwrap().ends_with(" · Fire Disp") && !other.to_string().contains("@everyone"));
        let long = alert(&Call { transcript: "word ".repeat(3000), keywords: vec!["word".into()], ..c }, "", 0, Some("https://discord.com/channels/1/2/3"), &can, &hear);
        assert!(long["description"].as_str().unwrap().ends_with("/1/2/3)") && long["description"].as_str().unwrap().encode_utf16().count() < 4096);
    }

    #[test]
    fn a_long_detailed_conversation_fits_whole_too() {
        let long = |_: &[i64]| Some(format!("https://a-long-name.example.com/clip/{}.m4a", "9".repeat(60)));
        let can = detailed("https://a-long-name.example.com");
        let mut said: Vec<Said> = vec![];
        for n in 0..100 {
            let next = Said::of(&Call { signal: Some(10), emergency: true, incident_type: Some("Motor vehicle incident".into()), keywords: vec!["word".into()], tones: vec![page(&[812.0, 1516.0], None)],
                placement: Some(Placement { label: format!("{n} Long Name Boulevard, Spring"), lat: 30.123_456, lon: -95.123_456, ..Default::default() }), ..call(n, 100 + n * 5, &format!("Engine {n}"), &"some word ".repeat(6)) });
            if goes_on(&said, &next) { said.push(next); }
        }
        let c = card(&said, &can, &long);
        let text = c["description"].as_str().unwrap();
        assert!(said.len() > 3 && !text.ends_with('…') && text.encode_utf16().count() < 4096, "{} calls, {}", said.len(), text.encode_utf16().count());
    }

    #[test]
    fn the_longest_conversation_still_fits_whole() {
        let long = |_: &[i64]| Some(format!("https://a-long-name.example.com/clip/{}.m4a", "9".repeat(60)));
        let mut said: Vec<Said> = vec![];
        for n in 0..100 {
            let next = Said::of(&Call { signal: Some(10), emergency: true, ..call(n, 100 + n * 5, &format!("Engine {n}"), &"word ".repeat(12)) });
            if goes_on(&said, &next) { said.push(next); }
        }
        let c = card(&said, &SPACED, &long);
        let text = c["description"].as_str().unwrap();
        assert!(said.len() > 8 && !text.ends_with('…') && text.encode_utf16().count() < 4096, "{} calls, {}", said.len(), text.len());
    }

    #[test]
    fn two_speakers_in_one_call_get_a_line_each_only_when_the_pieces_are_right() {
        let mut c = call(1, 100, "E5", "On scene. Copy.");
        c.sources.push(CallSource { radio_id: 8, pos_ms: 2000, alias: Some("Disp".into()), ..Default::default() });
        let piece = |a, b, t: &str| Segment { start_ms: a, end_ms: b, text: t.into(), ..Default::default() };
        c.segments = vec![piece(0, 1900, "On scene."), piece(2000, 4000, "Copy.")];
        let said = |c: &Call| turns(c).into_iter().map(|t| (t.who, t.text, t.at - c.started_at, t.ms)).collect::<Vec<_>>();
        assert_eq!(said(&c), [("E5".into(), "On scene.".to_string(), 0, 2000), ("Disp".into(), "Copy.".into(), 2000, 2000)]);
        c.transcript = "Corrected.".into();
        assert_eq!(said(&c), [("E5, Disp".into(), "Corrected.".to_string(), 0, 4000)]);
    }

    #[test]
    fn several_channels_are_told_apart_and_nothing_pings() {
        let nasty = "@everyone <@&300001> [a](http://b)";
        let mut b = call(2, 101, nasty, nasty);
        (b.tgid, b.tg_label) = (102, nasty.into());
        let c = card(&[Said::of(&call(1, 100, "", "No name.")), Said::of(&b)], &Can::default(), &|_| None);
        assert!(c["description"].as_str().unwrap().starts_with("-# Fire Disp\n"), "{c}");
        assert!(!c.to_string().contains("@everyone") && !c.to_string().contains("<@&") && !c.to_string().contains("](http://b"), "{c}");
    }
}
