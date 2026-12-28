//! What each slash command answers.

use crate::commands::{Answer, Press, Reply, tell};
use crate::listen::Want;
use crate::look::{self, Can};
use crate::text::{cut, escape, plain, stamp, words};
use crate::{Discord, locked, map, query};
use serde_json::{Value, json};
use sm_core::{Call, Incident, Priority, Service, UnitStatus, config, db, now_ms};
use std::time::Duration;

const KEEP_SEARCHES: usize = 200;
const HOUR: Duration = Duration::from_secs(3600);

fn card(title: &str, text: String, color: u32) -> Value {
    json!({ "title": title, "description": text, "color": color })
}
fn pick_call(calls: &[Call]) -> Value {
    look::choice("pick:call", "Open a call", calls.iter().map(|c| (c.id.to_string(), format!("{} · {}", c.tg_label, look::speakers(c).join(", ")), c.transcript.clone())).collect())
}
fn hours(p: &Press, usual: f64) -> i64 {
    (p.number("hours").unwrap_or(usual).clamp(0.25, 8760.0) * query::HOUR_MS as f64) as i64
}

impl Discord {
    pub(crate) async fn command(&self, d: &config::Discord, p: &Press) -> Reply {
        let can = self.can(d);
        match p.data["name"].as_str().unwrap_or_default() {
            "map" => self.on_map(p, &can).await,
            "incidents" => self.list_incidents(p).await,
            "units" => self.list_units(p).await,
            "unit" => self.one_unit(p, &can).await,
            "search" => self.start_search(p, &can).await,
            "call" => self.show_call(p.number("number").unwrap_or(0.0) as i64, &can).await,
            "ask" => self.question(p, &can).await,
            "summary" => self.last_summary(),
            "stats" => self.numbers(p).await,
            "status" => self.health(p, d).await,
            "alert" => self.alerts(p).await,
            "listen" => self.listen_live(p).await,
            "stop" => self.stop_live(p).await,
            _ => tell("This command isn't known here any more. Restart Discord to refresh its list."),
        }
    }
    async fn read<T: Send + 'static>(&self, f: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static) -> anyhow::Result<T> {
        self.0.db.read_async(f).await
    }

    async fn on_map(&self, p: &Press, can: &Can) -> Reply {
        if let Some(i) = p.text("incident") {
            let Some(id) = look::number(&i) else { return tell("Choose an incident from the list that appears while typing.") };
            return self.show_incident(id, can).await;
        }
        let service = p.text("service").and_then(|s| Service::parse(&s));
        let mut list = self.read(move |c| query::incidents(c, service, None, false)).await?;
        list.retain(|i| i.placement.as_ref().is_some_and(|x| self.is_sure(x)));
        if list.is_empty() {
            return tell("Nothing open is on the map right now.");
        }
        let pins = list.iter().enumerate().filter_map(|(n, i)| i.placement.as_ref().map(|x| map::Pin { lat: x.lat, lon: x.lon, color: look::color(Some(i.priority)), radius_m: 0.0, label: (n + 1).to_string() })).collect();
        let file = self.picture(pins).await;
        let lines = look::fitting(list.iter().enumerate().map(|(n, i)| format!("`{}` {}", n + 1, look::incident_line(i))), 3900);
        let mut e = card("On the map now", lines, 0x3E9BDC);
        if !can.site.is_empty() {
            e["url"] = can.site.clone().into();
        }
        if let Some(f) = &file {
            e["image"] = json!({ "url": format!("attachment://{}", f.name) });
        }
        Ok(Answer { body: json!({ "embeds": [e], "components": self.pick_incident(&list) }), files: file.into_iter().collect() })
    }
    fn pick_incident(&self, list: &[Incident]) -> Value {
        look::choice("pick:inc", "Open an incident", list.iter().map(|i| (i.id.to_string(), look::incident_title(i), i.summary.clone().unwrap_or_default())).collect())
    }
    async fn list_incidents(&self, p: &Press) -> Reply {
        let (service, max, closed) = (p.text("service").and_then(|s| Service::parse(&s)), p.text("priority").and_then(|s| Priority::parse(&s)), p.yes("closed"));
        let list = self.read(move |c| query::incidents(c, service, max, closed)).await?;
        if list.is_empty() {
            return tell("No open incidents.");
        }
        let text = look::fitting(list.iter().map(look::incident_line), 3900);
        Ok(json!({ "embeds": [card("Incidents", text, look::color(list.first().map(|i| i.priority)))], "components": self.pick_incident(&list) }).into())
    }
    pub(crate) async fn show_incident(&self, id: i64, can: &Can) -> Reply {
        let Some(i) = self.read(move |c| db::incident(c, id)).await? else { return tell("That incident doesn't exist any more.") };
        let pin = i.placement.as_ref().filter(|x| self.is_sure(x)).map(|x| map::Pin { lat: x.lat, lon: x.lon, color: look::color(Some(i.priority)), radius_m: x.radius_m, label: String::new() });
        let file = match pin { Some(pin) => self.picture(vec![pin]).await, None => None };
        let e = look::incident_card(&i, can, file.as_ref().map(|f| f.name.as_str()));
        Ok(Answer { body: json!({ "embeds": [e], "components": look::incident_buttons(&i, can) }), files: file.into_iter().collect() })
    }

    async fn list_units(&self, p: &Press) -> Reply {
        let (service, status) = (p.text("service").and_then(|s| Service::parse(&s)), p.text("status").and_then(|s| UnitStatus::parse(&s)));
        let list = self.read(move |c| query::units(c, service, status)).await?;
        if list.is_empty() {
            return tell("No units with a known status in the last 12 hours.");
        }
        let text = look::fitting(list.iter().map(|(u, at)| look::unit_line(u, at.as_deref())), 3900);
        Ok(json!({ "embeds": [card("Units", text, 0x3E9BDC)] }).into())
    }
    async fn one_unit(&self, p: &Press, can: &Can) -> Reply {
        let name = p.text("name").unwrap_or_default();
        let Some(u) = self.read(move |c| query::unit(c, &name)).await? else { return tell("No unit has that name. Choose one from the list that appears while typing.") };
        let mut fields = vec![];
        let mut field = |name: &str, value: String| if !value.is_empty() { fields.push(json!({ "name": name, "value": cut(&value, 1020) })) };
        field("Incident", u.incident.as_ref().map(look::incident_line).unwrap_or_default());
        field("Heading to", u.unit.dest_label.as_ref().map(|l| escape(l)).unwrap_or_default());
        // How a place is known matters: nothing here is live GPS unless it says so.
        let how = match u.unit.loc_source.as_deref() { Some("gps") => "by GPS", Some("scene") => "on scene there", Some("spoken") => "as it said", Some("hospital") => "at the hospital", Some("station") => "its station", _ => "last known" };
        let spot = u.unit.lat.zip(u.unit.lon);
        field("Place", spot.map(|(la, lo)| format!("{la:.4}, {lo:.4} · {how}{}", u.unit.loc_at.map(|t| format!(", {}", stamp(t, "R"))).unwrap_or_default())).unwrap_or_default());
        field("Radios", escape(&u.radios.join(", ")));
        field("Last calls", look::fitting(u.calls.iter().map(|c| look::call_line(&Call { transcript: cut(&c.transcript, 150), placement: None, ..c.clone() }, can, true)), 1000));
        let file = match spot { Some((lat, lon)) => self.picture(vec![map::Pin { lat, lon, color: 0x3E9BDC, radius_m: 0.0, label: u.unit.name.clone() }]).await, None => None };
        let mut e = card(&cut(&escape(&u.unit.name), 200), look::unit_line(&u.unit, None), 0x3E9BDC);
        e["fields"] = fields.into();
        e["footer"] = json!({ "text": look::service(u.unit.service) });
        if let Some(f) = &file {
            e["image"] = json!({ "url": format!("attachment://{}", f.name) });
        }
        Ok(Answer { body: json!({ "embeds": [e], "components": pick_call(&u.calls) }), files: file.into_iter().collect() })
    }

    async fn start_search(&self, p: &Press, can: &Can) -> Reply {
        let words = p.text("words").unwrap_or_default();
        let talkgroup = match p.text("talkgroup") {
            Some(t) => match self.read(move |c| query::talkgroup(c, &t)).await? { Some(t) => Some((t.system_id, t.tgid)), None => return tell("No talkgroup has that name.") },
            None => None,
        };
        if words.is_empty() && talkgroup.is_none() {
            return tell("Say what to look for: some words, a talkgroup, or both.");
        }
        let since = p.number("hours").map_or(0, |_| now_ms() - hours(p, 24.0));
        let key = u64::from(rand::random::<u32>());
        {
            let mut all = locked(&self.0.searches);
            all.push_back((key, query::Search { words, since, talkgroup }));
            while all.len() > KEEP_SEARCHES {
                all.pop_front();
            }
        }
        self.search_page(key, 0, can).await
    }
    pub(crate) async fn search_page(&self, key: u64, page: usize, can: &Can) -> Reply {
        let Some(s) = locked(&self.0.searches).iter().find(|(k, _)| *k == key).map(|(_, s)| s.clone()) else { return tell("This search is too old. Start it again.") };
        let words = s.words.clone();
        let (list, more) = self.read(move |c| query::search(c, &s, page)).await?;
        if list.is_empty() {
            return tell("No calls found.");
        }
        let lines = look::fitting(list.iter().map(|c| format!("{} {}", stamp(c.started_at, "d"), look::call_line(&Call { transcript: cut(&c.transcript, 260), ..c.clone() }, can, true))), 3900);
        let title = if words.is_empty() { "Calls".into() } else { format!("Calls with {}", escape(&cut(&words, 100))) };
        let mut rows = pick_call(&list);
        let mut turn = vec![];
        if page > 0 { turn.push(look::button(2, "Newer", format!("find:{key}:{}", page - 1))) }
        if more { turn.push(look::button(2, "Older", format!("find:{key}:{}", page + 1))) }
        if let (Some(rows), Some(turn)) = (rows.as_array_mut(), look::row(turn).as_array()) {
            rows.extend(turn.iter().cloned());
        }
        let mut e = card(&title, lines, 0x3E9BDC);
        e["footer"] = json!({ "text": format!("Page {}", page + 1) });
        Ok(json!({ "embeds": [e], "components": rows }).into())
    }
    pub(crate) async fn show_call(&self, id: i64, can: &Can) -> Reply {
        let Some(c) = self.read(move |c| db::call(c, id)).await? else { return tell("There's no call with that number.") };
        let (listen, files) = if c.has_audio { 
            // Someone who asks for a call wants to hear it, whatever is posted by itself.
            let set = self.0.cfg.get().notify.discord.clone();
            let set = if set.audio == "off" { config::Discord { audio: "link".into(), ..set } } else { set };
            self.to_hear(&set, &c.tg_label, &[id]).await
        } else { (None, vec![]) };
        Ok(Answer { body: json!({ "embeds": [look::call_card(&c, can)], "components": look::call_buttons(&c, can, listen) }), files })
    }

    async fn question(&self, p: &Press, can: &Can) -> Reply {
        let ai = self.0.cfg.get().ai.clone();
        if ai.provider == "off" || ai.paused {
            return tell("Questions need the AI, which is off right now.");
        }
        let question = p.text("question").unwrap_or_default();
        if question.is_empty() {
            return tell("Type a question.");
        }
        if !self.allow(&p.person, "ask", 3, Duration::from_secs(60)) || !self.allow(&p.person, "ask today", 20, HOUR) {
            return tell("You asked a lot just now. Three questions a minute and twenty an hour is the limit.");
        }
        // Everyone together, so a busy server can't keep the AI from reading calls.
        if !self.allow("", "ask", 10, Duration::from_secs(60)) {
            return tell("Lots of questions right now. Try again in a minute.");
        }
        let (since, budget, q) = (now_ms() - hours(p, 8.0).min(72 * query::HOUR_MS), ai.context_tokens.clamp(2048, 65_536) as usize * 2, question.clone());
        let context = self.read(move |c| query::for_question(c, &q, since, budget)).await?;
        if context.is_empty() {
            return tell("No calls were transcribed in that time.");
        }
        let answer = match self.0.ai.ask(&question, &context).await {
            Ok(a) => a,
            Err(e) => { tracing::warn!("A question from Discord wasn't answered: {e:#}"); return tell("The AI didn't answer. Try again in a moment.") }
        };
        let mut ids: Vec<i64> = answer.split('#').skip(1).filter_map(|s| look::number(s.split(|c: char| !c.is_ascii_digit()).next()?)).filter(|i| context.contains(&format!("[#{i}]"))).collect();
        ids.dedup();
        ids.truncate(10);
        let calls: Vec<Call> = self.read(move |c| ids.iter().filter_map(|i| db::call(c, *i).transpose()).collect::<anyhow::Result<_>>()).await?;
        let mut text = cut(&escape(&answer), 3500);
        for c in &calls {
            if let Some(l) = can.link("calls", c.id) {
                text = text.replace(&format!("\\#{}", c.id), &format!("[\\#{}]({l})", c.id));
            }
        }
        let mut e = card(&cut(&escape(&question), 250), cut(&text, 4000), 0x3E9BDC);
        e["footer"] = json!({ "text": "Written by an AI from radio calls. It can be wrong." });
        Ok(json!({ "embeds": [e], "components": pick_call(&calls) }).into())
    }

    fn last_summary(&self) -> Reply {
        let can = self.can(&self.0.cfg.get().notify.discord);
        let Some(card) = self.summary_card(&can) else { return tell("There's no summary yet. One is written every ten minutes.") };
        Ok(json!({ "embeds": [card] }).into())
    }
    async fn numbers(&self, p: &Press) -> Reply {
        let span = hours(p, 24.0);
        let s = self.read(move |c| query::stats(c, now_ms() - span)).await?;
        let list = |l: &[(String, i64)], name: fn(&str) -> String| look::fitting(l.iter().map(|(k, n)| format!("{} · {n}", escape(&name(k)))), 1000);
        let mut fields = vec![
            json!({ "name": "Calls", "value": s.calls.to_string(), "inline": true }), json!({ "name": "Minutes of radio", "value": s.minutes.to_string(), "inline": true }),
            json!({ "name": "Incidents", "value": format!("{} · {} open now", s.incidents, s.open), "inline": true }),
        ];
        for (name, text) in [("Busiest talkgroups", list(&s.talkgroups, str::to_string)), ("Incidents by type", list(&s.kinds, str::to_string)), ("By service", list(&s.services, |k| Service::parse(k).map_or(k.into(), |s| look::service(s).into())))] {
            if !text.is_empty() {
                fields.push(json!({ "name": name, "value": text, "inline": true }));
            }
        }
        Ok(json!({ "embeds": [{ "title": format!("Last {} hours", span / query::HOUR_MS), "color": 0x3E9BDC, "fields": fields }] }).into())
    }
    async fn health(&self, p: &Press, d: &config::Discord) -> Reply {
        let (last, waiting): (Option<i64>, i64) = self.read(|c| Ok(c.query_row("SELECT (SELECT MAX(started_at) FROM calls),(SELECT COUNT(*) FROM calls WHERE status IN ('received','transcribing','analyzing'))", [], |r| Ok((r.get(0)?, r.get(1)?)))?)).await?;
        let cfg = self.0.cfg.get();
        let ai = if cfg.ai.provider == "off" { "off" } else if cfg.ai.paused { "paused" } else { "on" };
        let live = self.0.listen.view().map_or("nobody is listening".into(), |v| format!("<#{}> · {} listening · {} calls waiting", v.channel, self.0.rooms.listeners(&v.channel), v.waiting));
        let mut lines = vec![
            format!("**Last call** {}", last.map_or("none yet".into(), |t| stamp(t, "R"))), format!("**Waiting to be read** {waiting}"), format!("**AI** {ai}"),
            format!("**Messages waiting for Discord** {}", self.0.outbox.waiting()), format!("**Scanner Map** {}", env!("CARGO_PKG_VERSION")),
        ];
        if d.voice {
            lines.push(format!("**Listen live** {live}"));
        }
        let wrong: Vec<String> = locked(&self.0.problems).values().map(|w| format!("⚠️ {}", escape(w))).collect();
        // These can name private channels.
        if p.manager {
            lines.extend(wrong);
        }
        Ok(json!({ "embeds": [card("Status", look::fitting(lines.into_iter(), 3900), 0x3E9BDC)] }).into())
    }

    async fn alerts(&self, p: &Press) -> Reply {
        match p.part() {
            "add" => self.add_alert(p).await,
            "remove" => self.remove_alert(p).await,
            _ => {
                let list: Vec<(String, bool, String)> = self.read(|c| Ok(c.prepare("SELECT name,enabled,rule FROM alert_rules ORDER BY name LIMIT 100")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?)).await?;
                if list.is_empty() {
                    return tell("There are no alerts yet.");
                }
                let lines = list.iter().map(|(name, on, rule)| format!("{} **{}** {}", if *on { "🔔" } else { "🔕" }, escape(name), escape(&about(rule))));
                Ok(json!({ "embeds": [card("Alerts", look::fitting(lines, 3900), 0xF2A33A)] }).into())
            }
        }
    }
    async fn add_alert(&self, p: &Press) -> Reply {
        p.must_manage()?;
        let name = plain(&p.text("name").unwrap_or_default(), 80);
        if name.is_empty() {
            return tell("Give the alert a name.");
        }
        let keywords: Vec<String> = p.text("words").unwrap_or_default().split(',').map(str::trim).filter(|w| !w.is_empty()).take(30).map(|w| cut(w, 60)).collect();
        let talkgroup = match p.text("talkgroup") {
            Some(t) => match self.read(move |c| query::talkgroup(c, &t)).await? { Some(t) => Some(t), None => return tell("No talkgroup has that name.") },
            None => None,
        };
        let (service, max) = (p.text("service").and_then(|s| Service::parse(&s)), p.text("priority").and_then(|s| Priority::parse(&s)));
        if keywords.is_empty() && talkgroup.is_none() && service.is_none() && max.is_none() {
            return tell("Say what the alert is for: words, a talkgroup, a service or a priority.");
        }
        let when = json!({ "keywords": keywords, "categories": [], "maxPriority": max, "services": service.into_iter().collect::<Vec<_>>(), "talkgroups": talkgroup.iter().map(|t| json!({ "systemId": t.system_id, "tgid": t.tgid })).collect::<Vec<_>>(),
            "near": null, "toneOnly": false, "emergencyOnly": false, "units": [] });
        let rule = json!({ "name": name, "enabled": true, "match": when, "channels": [], "sound": true, "cooldownMin": 5 }).to_string();
        let said = about(&rule);
        let n = name.clone();
        let taken = self.0.db.write_async(move |tx| {
            if tx.query_row("SELECT EXISTS(SELECT 1 FROM alert_rules WHERE name=?1 COLLATE NOCASE)", [&n], |r| r.get(0))? {
                return Ok(true);
            }
            tx.execute("INSERT INTO alert_rules(name,enabled,rule) VALUES(?1,1,?2)", [&n, &rule])?;
            Ok(false)
        }).await?;
        if taken {
            return tell("There's an alert with that name already.");
        }
        self.rules_changed();
        Ok(format!("🔔 **{}** is on: {}.", escape(&name), escape(&said)).into())
    }
    async fn remove_alert(&self, p: &Press) -> Reply {
        p.must_manage()?;
        let name = p.text("name").unwrap_or_default();
        let id = name.strip_prefix("id:").and_then(look::number).unwrap_or(-1);
        let gone: Option<String> = self.0.db.write_async(move |tx| {
            use rusqlite::OptionalExtension;
            Ok(tx.query_row("DELETE FROM alert_rules WHERE id=?1 OR (?1=-1 AND name=?2 COLLATE NOCASE) RETURNING name", rusqlite::params![id, name], |r| r.get(0)).optional()?)
        }).await?;
        let Some(name) = gone else { return tell("There's no alert with that name.") };
        self.rules_changed();
        Ok(format!("The alert **{}** is deleted.", escape(&name)).into())
    }
    fn rules_changed(&self) {
        if let Some(h) = self.0.host.get() {
            h.rules_changed();
        }
    }

    async fn listen_live(&self, p: &Press) -> Reply {
        let want = if let Some(t) = p.text("talkgroup") {
            match self.read(move |c| query::talkgroup(c, &t)).await? { Some(t) => Want::Only(vec![(t.system_id, t.tgid)]), None => return tell("No talkgroup has that name.") }
        } else if let Some(s) = p.text("service").and_then(|s| Service::parse(&s)) {
            let list = self.read(move |c| Ok(db::talkgroups(c, "WHERE t.service=?1 AND t.muted=0", &[&s.as_str()])?.iter().map(|t| (t.system_id, t.tgid)).collect::<Vec<_>>())).await?;
            if list.is_empty() {
                return tell("No talkgroups belong to that service.");
            }
            Want::Only(list)
        } else {
            Want::All
        };
        let asked = p.text("channel").filter(|c| crate::text::is_id(c));
        let channel = self.go_live(p, asked, p.yes("new"), want).await?;
        Ok(format!("🔊 Live in <#{channel}>. It stops by itself when nobody is there.").into())
    }

    /// Into the channel asked for, else the person's own, else a new one.
    pub(crate) async fn go_live(&self, p: &Press, asked: Option<String>, new: bool, want: Want) -> Result<String, crate::commands::Oops> {
        let now = self.0.listen.view();
        let own = self.0.rooms.voice_of(&p.person);
        // Whoever only says "listen" joins what's running.
        let target = if new { None } else { asked.or(own).or_else(|| now.as_ref().map(|v| v.channel.clone())) };
        if let Some(v) = &now && target.as_ref() != Some(&v.channel) && !p.manager && self.0.rooms.listeners(&v.channel) > usize::from(self.0.rooms.voice_of(&p.person).as_ref() == Some(&v.channel)) {
            return tell(format!("Others are listening in <#{}>. Join them there, or ask a server manager to move the bot.", v.channel));
        }
        // Discord lets the bot into channels this person may not be allowed in.
        if let Some(c) = &target && !p.manager && now.as_ref().is_none_or(|v| v.channel != *c) && self.0.rooms.voice_of(&p.person).as_ref() != Some(c) {
            return tell(format!("Join <#{c}> first, then ask again."));
        }
        if !self.0.link.is_up() {
            return tell("The bot isn't connected to Discord right now. Try again in a minute.");
        }
        let (channel, made, name) = match target {
            Some(c) => {
                let made = self.0.state.read(|s| s.made_voice.contains(&c));
                let name = self.0.rooms.channel(&c).map(|c| c.name).unwrap_or_default();
                (c, made, name)
            }
            None => {
                let first = match &want { Want::Only(l) if l.len() == 1 => { let (s, t) = l[0]; self.read(move |c| db::talkgroup(c, s, t)).await?.map(|t| Call { tg_label: t.label, tgid: t.tgid, ..Default::default() }) } _ => None };
                let (id, name) = self.make_voice(first.as_ref()).await?;
                (id, true, name)
            }
        };
        match self.0.listen.start(channel.clone(), made, want, name).await { Ok(()) => Ok(channel), Err(e) => tell(e) }
    }
    async fn stop_live(&self, p: &Press) -> Reply {
        let Some(v) = self.0.listen.view() else { return tell("Nothing is playing.") };
        if !p.manager && self.0.rooms.voice_of(&p.person).as_ref() != Some(&v.channel) {
            return tell("Only people in that voice channel or server managers can stop it.");
        }
        self.0.listen.stop().await;
        Ok("Stopped.".to_string().into())
    }
}

/// An alert rule in words.
fn about(rule: &str) -> String {
    let v: Value = serde_json::from_str(rule).unwrap_or_default();
    let m = &v["match"];
    let list = |k: &str| m[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    let mut parts = vec![];
    let mut add = |name: &str, l: Vec<String>| if !l.is_empty() { parts.push(format!("{name} {}", cut(&l.join(", "), 120))) };
    add("words", list("keywords"));
    add("kinds", list("categories"));
    add("services", list("services").iter().map(|s| words(s)).collect());
    add("units", list("units"));
    add("talkgroups", m["talkgroups"].as_array().into_iter().flatten().map(|t| t["tgid"].to_string()).collect());
    add("up to", m["maxPriority"].as_str().map(str::to_uppercase).into_iter().collect());
    for (k, name) in [("near", "near a place"), ("toneOnly", "tones"), ("emergencyOnly", "emergencies")] {
        if m[k].is_object() || m[k] == true {
            parts.push(name.into());
        }
    }
    parts.join("; ")
}
