//! Alert rules: "tell me when...". Every condition that is filled in has to match; within one, any entry will do.

use crate::notify::{self, Message};
use crate::pipeline::Pipeline;
use anyhow::Result;
use rusqlite::params;
use serde::Deserialize;
use sm_core::events::AlertHit;
use sm_core::{Call, Db, Event, Priority, Service, distance_m, now_ms};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rule {
    #[serde(skip)]
    id: i64,
    #[serde(skip)]
    name: String,
    #[serde(rename = "match")]
    when: When,
    channels: Vec<String>,
    sound: bool,
    cooldown_min: i64,
}
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct When {
    keywords: Vec<String>,
    categories: Vec<String>,
    /// "p2" means P1 and P2.
    max_priority: Option<Priority>,
    services: Vec<Service>,
    talkgroups: Vec<Tg>,
    near: Option<Near>,
    tone_only: bool,
    emergency_only: bool,
    units: Vec<String>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tg {
    system_id: i64,
    tgid: i64,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Near {
    lat: f64,
    lon: f64,
    radius_m: f64,
}

/// Lower case, only letters and digits, single spaces, and a space at both ends so whole words match.
fn plain(s: &str) -> String {
    let words: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    format!(" {} ", words.join(" "))
}
fn says(text: &str, phrase: &str) -> bool {
    let p = plain(phrase);
    p.len() > 2 && text.contains(&p)
}

impl When {
    /// What matched, for the alert's title. None when it doesn't.
    fn matches(&self, call: &Call, unit_names: &[String]) -> Option<String> {
        let text = plain(&call.transcript);
        let mut why = vec![];
        let mut asked = false;
        let mut need = |wanted: bool, hit: Option<String>| -> bool {
            if wanted {
                asked = true;
                match hit {
                    Some(w) => why.push(w),
                    None => return false,
                }
            }
            true
        };
        let ok = need(!self.keywords.is_empty(), self.keywords.iter().find(|k| says(&text, k)).map(|k| format!("\"{k}\"")))
            && need(!self.categories.is_empty(), call.category.clone().filter(|c| self.categories.contains(c)))
            && need(self.max_priority.is_some(), call.priority.filter(|p| self.max_priority.is_some_and(|m| *p <= m)).map(|p| p.as_str().to_uppercase()))
            && need(!self.services.is_empty(), self.services.contains(&call.service).then(String::new))
            && need(!self.talkgroups.is_empty(), self.talkgroups.iter().any(|t| (t.system_id, t.tgid) == (call.system_id, call.tgid)).then(|| call.tg_label.clone()))
            && need(self.near.is_some(), self.near.as_ref().zip(call.placement.as_ref()).and_then(|(n, p)| {
                let d = distance_m((n.lat, n.lon), (p.lat, p.lon));
                (d <= n.radius_m).then(|| if d < 1000.0 { format!("{d:.0} m away") } else { format!("{:.1} km away", d / 1000.0) })
            }))
            && need(self.tone_only, (!call.tones.is_empty()).then(|| call.tones.iter().find_map(|t| t.label.clone()).unwrap_or_else(|| "tones".into())))
            && need(self.emergency_only, call.emergency.then(|| "emergency button".into()))
            && need(!self.units.is_empty(), self.units.iter().find(|u| says(&text, u) || unit_names.iter().any(|n| plain(n) == plain(u))).cloned());
        why.retain(|w| !w.is_empty());
        (ok && asked).then(|| why.join(", "))
    }
}

/// (rule, incident or 0) -> when it last went off.
type LastTold = HashMap<(i64, i64), i64>;

#[derive(Clone, Default)]
pub struct Alerts(Arc<(RwLock<Vec<Rule>>, Mutex<LastTold>)>);

impl Alerts {
    pub fn load(db: &Db) -> Result<Self> {
        let a = Self::default();
        a.reload(db)?;
        Ok(a)
    }
    pub fn reload(&self, db: &Db) -> Result<()> {
        let rules = db.read(|c| {
            let rows: Vec<(i64, String, String)> = c.prepare("SELECT id,name,rule FROM alert_rules WHERE enabled=1")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok(rows.into_iter().filter_map(|(id, name, rule)| match serde_json::from_str::<Rule>(&rule) {
                Ok(r) => Some(Rule { id, name, ..r }),
                Err(e) => { tracing::warn!("Alert rule \"{name}\" can't be read: {e}"); None }
            }).collect())
        })?;
        *self.0.0.write().unwrap_or_else(|e| e.into_inner()) = rules;
        Ok(())
    }
    fn rules(&self) -> Vec<Rule> {
        self.0.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Words to highlight in the transcript.
    pub fn keywords_in(&self, transcript: &str) -> Vec<String> {
        let text = plain(transcript);
        let mut found: Vec<String> = self.rules().iter().flat_map(|r| r.when.keywords.clone()).filter(|k| says(&text, k)).collect();
        found.sort();
        found.dedup();
        found
    }

    /// One alert per rule and incident within the cooldown, so a busy fire doesn't ring for every transmission.
    fn cooled(&self, rule: &Rule, incident: Option<i64>, now: i64) -> bool {
        let longest = self.rules().iter().map(|r| r.cooldown_min).max().unwrap_or(0).max(rule.cooldown_min).max(24 * 60) * 60_000;
        let mut last = self.0.1.lock().unwrap_or_else(|e| e.into_inner());
        last.retain(|_, at| now - *at < longest);
        let key = (rule.id, incident.unwrap_or(0));
        // Without a cooldown, an incident still alerts only once in ten minutes.
        let wait = if rule.cooldown_min > 0 { rule.cooldown_min } else if incident.is_some() { 10 } else { 0 } * 60_000;
        if last.get(&key).is_some_and(|at| now - at < wait) {
            return false;
        }
        last.insert(key, now);
        true
    }

    pub async fn check(&self, p: &Pipeline, call: &Call) {
        let rules = self.rules();
        if rules.is_empty() {
            return;
        }
        let (id, since) = (call.id, call.started_at);
        // A call that failed and is tried again doesn't ring twice for the same thing.
        let told = p.db.read_async(move |c| {
            Ok(c.prepare_cached("SELECT rule_id FROM alerts WHERE at>=?1 AND call_id=?2")?.query_map([since, id], |r| r.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
        }).await.unwrap_or_default();
        let units = p.db.read_async(move |c| {
            Ok(c.prepare_cached("SELECT DISTINCT u.name FROM call_sources cs JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id JOIN units u ON u.id=r.unit_id WHERE cs.call_id=?1")?
                .query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)
        }).await.unwrap_or_default();
        for rule in rules.into_iter().filter(|r| !told.contains(&r.id)) {
            let Some(why) = rule.when.matches(call, &units) else { continue };
            if self.cooled(&rule, call.incident_id, now_ms()) && let Err(e) = self.fire(p, &rule, call, &why).await {
                tracing::error!("Alert \"{}\" couldn't be raised: {e:#}", rule.name);
            }
        }
    }

    async fn fire(&self, p: &Pipeline, rule: &Rule, call: &Call, why: &str) -> Result<()> {
        let what = call.incident_type.clone().unwrap_or_else(|| call.tg_label.clone());
        let place = call.placement.as_ref().map(|x| format!(" at {}", x.label)).unwrap_or_default();
        let mut hit = AlertHit {
            at: now_ms(), rule_id: rule.id, rule_name: rule.name.clone(), title: format!("{what}{place}"), call_id: Some(call.id), incident_id: call.incident_id, sound: rule.sound,
            body: format!("{}: {}{}", call.tg_label, call.transcript, if why.is_empty() { String::new() } else { format!(" ({why})") }), ..Default::default()
        };
        let h = hit.clone();
        hit.id = p.db.write_async(move |tx| {
            tx.execute("INSERT INTO alerts(at,rule_id,rule_name,title,body,call_id,incident_id) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![h.at, h.rule_id, h.rule_name, h.title, h.body, h.call_id, h.incident_id])?;
            Ok(tx.last_insert_rowid())
        }).await?;
        p.bus.send(Event::Alert(hit.clone()));
        let cfg = p.cfg.get();
        let message = Message { title: hit.title, body: hit.body, urgent: call.priority == Some(Priority::P1) || call.emergency, link: link(&cfg.web.public_url, call), at: call.placement.as_ref().map(|x| (x.lat, x.lon)) };
        for c in cfg.notify.channels.iter().filter(|c| c.enabled && rule.channels.contains(&c.id)).cloned() {
            let m = message.clone();
            tokio::spawn(async move {
                if let Err(e) = notify::send(&c, &m).await {
                    tracing::warn!("Couldn't send an alert to {}: {e:#}", c.name);
                }
            });
        }
        Ok(())
    }
}

pub fn link(public_url: &str, call: &Call) -> Option<String> {
    let base = Some(public_url.trim_end_matches('/')).filter(|b| !b.is_empty())?;
    Some(match call.incident_id { Some(i) => format!("{base}/incidents/{i}"), None => format!("{base}/calls/{}", call.id) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::Placement;

    fn when(v: serde_json::Value) -> When {
        serde_json::from_value(v).unwrap()
    }
    fn call() -> Call {
        Call { transcript: "Engine 716, structure fire at 8630 Fenton St.".into(), category: Some("fire".into()), priority: Some(Priority::P1), service: Service::Fire, tgid: 101, system_id: 1,
            placement: Some(Placement { lat: 38.99, lon: -77.02, ..Default::default() }), ..Default::default() }
    }

    #[test]
    fn all_conditions_any_entry() {
        let c = call();
        let hit = |v| when(v).matches(&c, &["Medic 12".into()]);
        assert!(hit(serde_json::json!({})).is_none(), "an empty rule isn't a rule for everything");
        assert_eq!(hit(serde_json::json!({ "keywords": ["pursuit", "Structure Fire"] })).unwrap(), "\"Structure Fire\"");
        assert!(hit(serde_json::json!({ "keywords": ["fir"] })).is_none(), "whole words only");
        assert!(hit(serde_json::json!({ "keywords": ["fire"], "services": ["police"] })).is_none());
        assert!(hit(serde_json::json!({ "maxPriority": "p2", "services": ["fire"], "talkgroups": [{ "systemId": 1, "tgid": 101 }] })).is_some());
        assert!(hit(serde_json::json!({ "units": ["engine 716"] })).is_some());
        assert!(hit(serde_json::json!({ "units": ["medic 12"] })).is_some(), "heard by radio, not by name");
        assert!(hit(serde_json::json!({ "near": { "lat": 38.991, "lon": -77.02, "radiusM": 500 } })).unwrap().ends_with("m away"));
        assert!(hit(serde_json::json!({ "near": { "lat": 39.5, "lon": -77.02, "radiusM": 500 } })).is_none());
        assert!(hit(serde_json::json!({ "toneOnly": true, "keywords": ["fire"] })).is_none());
    }

    #[test]
    fn an_incident_rings_once() {
        let a = Alerts::default();
        let r = Rule { id: 1, ..Default::default() };
        assert!(a.cooled(&r, Some(5), 1_000_000));
        assert!(!a.cooled(&r, Some(5), 1_060_000));
        assert!(a.cooled(&r, Some(6), 1_060_000));
        assert!(a.cooled(&r, Some(5), 2_000_000));
        assert!(a.cooled(&r, None, 1) && a.cooled(&r, None, 2));
        let two_days = Rule { id: 2, cooldown_min: 48 * 60, ..Default::default() };
        assert!(a.cooled(&two_days, None, 0) && !a.cooled(&two_days, None, 25 * 3_600_000) && a.cooled(&two_days, None, 49 * 3_600_000));
    }
}
