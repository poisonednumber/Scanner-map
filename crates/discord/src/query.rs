//! Questions to the database, for commands and lists to choose from.

use anyhow::Result;
use rusqlite::Connection;
use sm_core::{Call, Incident, Priority, Service, Talkgroup, Unit, UnitStatus, db, now_ms};

pub const HOUR_MS: i64 = 3_600_000;
pub const PAGE: usize = 8;

fn like(words: &str) -> String {
    format!("%{}%", words.trim().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))
}
/// Every word has to be there; the last one may be unfinished.
fn fts(words: &str) -> Option<String> {
    let w: Vec<String> = words.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).take(12).map(|w| format!("\"{w}\"")).collect();
    (!w.is_empty()).then(|| format!("{}*", w.join(" ")))
}

pub fn incidents(c: &Connection, service: Option<Service>, max: Option<Priority>, closed_too: bool) -> Result<Vec<Incident>> {
    let since = now_ms() - 24 * HOUR_MS;
    let (s, p) = (service.map(Service::as_str), max.map(Priority::as_str));
    db::incidents(c, "WHERE (i.closed_at IS NULL OR (?3 AND i.opened_at>?4 AND COALESCE(i.close_reason,'')<>'merged')) AND (?1 IS NULL OR i.service=?1) AND (?2 IS NULL OR i.priority<=?2)
        ORDER BY i.closed_at IS NOT NULL, i.priority, i.updated_at DESC LIMIT 25", &[&s, &p, &closed_too, &since])
}
pub fn incident_calls(c: &Connection, id: i64) -> Result<Vec<Call>> {
    db::calls(c, "WHERE c.incident_id=?1 ORDER BY c.started_at DESC LIMIT 12", &[&id])
}

/// Units with something to tell: a known status, heard in the last hours. With the address of their incident.
pub fn units(c: &Connection, service: Option<Service>, status: Option<UnitStatus>) -> Result<Vec<(Unit, Option<String>)>> {
    let since = now_ms() - 12 * HOUR_MS;
    let (s, st) = (service.map(Service::as_str), status.map(UnitStatus::as_str));
    let list = db::units(c, "WHERE COALESCE(u.status_at,u.last_heard_at,0)>?3 AND (?1 IS NULL OR u.service=?1) AND (u.status=?2 OR (?2 IS NULL AND u.status<>'unknown'))
        ORDER BY u.incident_id IS NULL, u.status_at DESC LIMIT 60", &[&s, &st, &since])?;
    list.into_iter().map(|u| { let at = address(c, &u)?; Ok((u, at)) }).collect()
}
fn address(c: &Connection, u: &Unit) -> Result<Option<String>> {
    let Some(id) = u.incident_id else { return Ok(None) };
    Ok(db::incident(c, id)?.map(|i| i.address.unwrap_or(i.incident_type)))
}
pub struct UnitPage {
    pub unit: Unit,
    pub incident: Option<Incident>,
    /// Its radios, by the name shown everywhere: alias, else the number.
    pub radios: Vec<String>,
    pub calls: Vec<Call>,
}
/// `what`: the id from the list, or a name typed by hand.
pub fn unit(c: &Connection, what: &str) -> Result<Option<UnitPage>> {
    let id = what.strip_prefix("id:").and_then(crate::look::number);
    let name = what.trim();
    let found = match id { Some(id) => db::unit(c, id)?, None => db::units(c, "WHERE u.name=?1 COLLATE NOCASE OR u.key=?1 COLLATE NOCASE ORDER BY u.last_heard_at DESC LIMIT 1", &[&name])?.pop() };
    let Some(unit) = found else { return Ok(None) };
    let radios = c.prepare_cached("SELECT COALESCE(NULLIF(alias,''),'Radio '||radio_id) FROM radios WHERE unit_id=?1 ORDER BY last_heard_at DESC LIMIT 12")?.query_map([unit.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let calls = db::calls(c, "WHERE c.id IN (SELECT cs.call_id FROM call_sources cs JOIN radios r ON r.system_id=cs.system_id AND r.radio_id=cs.radio_id WHERE r.unit_id=?1 ORDER BY cs.at DESC LIMIT 5) ORDER BY c.started_at DESC", &[&unit.id])?;
    let incident = match unit.incident_id { Some(i) => db::incident(c, i)?, None => None };
    Ok(Some(UnitPage { unit, incident, radios, calls }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Search {
    pub words: String,
    pub since: i64,
    pub talkgroup: Option<(i64, i64)>,
}
/// One page, newest first, and whether there's more.
pub fn search(c: &Connection, s: &Search, page: usize) -> Result<(Vec<Call>, bool)> {
    let words = fts(&s.words);
    let (sys, tg) = s.talkgroup.unzip();
    let (limit, skip) = (PAGE as i64 + 1, (page * PAGE) as i64);
    if words.is_none() && s.talkgroup.is_none() {
        return Ok((vec![], false));
    }
    let mut list = db::calls(c, "WHERE c.started_at>=?1 AND (?2 IS NULL OR c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?2)) AND (?3 IS NULL OR (c.system_id=?3 AND c.tgid=?4))
        ORDER BY c.started_at DESC LIMIT ?5 OFFSET ?6", &[&s.since, &words, &sys, &tg, &limit, &skip])?;
    let more = list.len() > PAGE;
    list.truncate(PAGE);
    Ok((list, more))
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub calls: i64,
    pub minutes: i64,
    pub incidents: i64,
    pub open: i64,
    pub services: Vec<(String, i64)>,
    pub talkgroups: Vec<(String, i64)>,
    pub kinds: Vec<(String, i64)>,
}
pub fn stats(c: &Connection, since: i64) -> Result<Stats> {
    let pairs = |sql: &str| -> Result<Vec<(String, i64)>> { Ok(c.prepare_cached(sql)?.query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?) };
    let (calls, ms): (i64, i64) = c.query_row("SELECT COUNT(*),COALESCE(SUM(duration_ms),0) FROM calls WHERE started_at>=?1", [since], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(Stats {
        calls, minutes: ms / 60_000,
        incidents: c.query_row("SELECT COUNT(*) FROM incidents WHERE opened_at>=?1 AND COALESCE(close_reason,'')<>'merged'", [since], |r| r.get(0))?,
        open: c.query_row("SELECT COUNT(*) FROM incidents WHERE closed_at IS NULL", [], |r| r.get(0))?,
        services: pairs("SELECT COALESCE(t.service,'other'),COUNT(*) n FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE c.started_at>=?1 GROUP BY 1 ORDER BY n DESC")?,
        talkgroups: pairs("SELECT COALESCE(NULLIF(t.label,''),'TG '||c.tgid),COUNT(*) n FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid WHERE c.started_at>=?1 GROUP BY c.system_id,c.tgid ORDER BY n DESC LIMIT 6")?,
        kinds: pairs("SELECT incident_type,COUNT(*) n FROM incidents WHERE opened_at>=?1 AND COALESCE(close_reason,'')<>'merged' GROUP BY 1 ORDER BY n DESC LIMIT 6")?,
    })
}

/// (value, what's shown), for lists that fill in while typing.
pub type Options = Vec<(String, String)>;
pub fn talkgroups_like(c: &Connection, typed: &str) -> Result<Options> {
    let t = like(typed);
    let many: bool = c.query_row("SELECT COUNT(*)>1 FROM systems", [], |r| r.get(0))?;
    let sql = "SELECT t.system_id,t.tgid,COALESCE(NULLIF(t.label,''),'TG '||t.tgid),t.name,s.name FROM talkgroups t JOIN systems s ON s.id=t.system_id
        WHERE t.label LIKE ?1 ESCAPE '\\' OR t.name LIKE ?1 ESCAPE '\\' OR CAST(t.tgid AS TEXT) LIKE ?1 ESCAPE '\\' ORDER BY COALESCE(t.last_call_at,0) DESC LIMIT 25";
    Ok(c.prepare_cached(sql)?.query_map([t], |r| {
        let (label, name, system): (String, String, String) = (r.get(2)?, r.get(3)?, r.get(4)?);
        let name = if name.is_empty() || name == label { label } else { format!("{label} · {name}") };
        Ok((format!("{}:{}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?), if many { format!("{name} ({system})") } else { name }))
    })?.collect::<rusqlite::Result<_>>()?)
}
/// From the list ("1:101"), or a label or number typed by hand.
pub fn talkgroup(c: &Connection, what: &str) -> Result<Option<Talkgroup>> {
    if let Some((s, t)) = what.split_once(':').and_then(|(s, t)| crate::look::number(s).zip(crate::look::number(t))) {
        return db::talkgroup(c, s, t);
    }
    let what = what.trim();
    Ok(db::talkgroups(c, "WHERE t.label=?1 COLLATE NOCASE OR CAST(t.tgid AS TEXT)=?1 ORDER BY t.last_call_at DESC LIMIT 1", &[&what])?.pop())
}
pub fn units_like(c: &Connection, typed: &str) -> Result<Options> {
    let list = db::units(c, "WHERE u.name LIKE ?1 ESCAPE '\\' OR u.key LIKE ?1 ESCAPE '\\' ORDER BY COALESCE(u.last_heard_at,0) DESC LIMIT 25", &[&like(typed)])?;
    Ok(list.into_iter().map(|u| (format!("id:{}", u.id), format!("{} · {}", u.name, crate::text::words(u.status.as_str()).to_lowercase()))).collect())
}
pub fn incidents_like(c: &Connection, typed: &str) -> Result<Options> {
    let list = db::incidents(c, "WHERE i.closed_at IS NULL AND (i.incident_type LIKE ?1 ESCAPE '\\' OR i.address LIKE ?1 ESCAPE '\\') ORDER BY i.priority,i.updated_at DESC LIMIT 25", &[&like(typed)])?;
    Ok(list.into_iter().map(|i| (i.id.to_string(), crate::look::incident_title(&i))).collect())
}
pub fn rules_like(c: &Connection, typed: &str) -> Result<Options> {
    Ok(c.prepare_cached("SELECT id,name FROM alert_rules WHERE name LIKE ?1 ESCAPE '\\' ORDER BY name LIMIT 25")?.query_map([like(typed)], |r| Ok((format!("id:{}", r.get::<_, i64>(0)?), r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// Calls for a question to the AI: those with its words first, then the most serious and the latest, up to `budget` characters.
pub fn for_question(c: &Connection, question: &str, since: i64, budget: usize) -> Result<String> {
    let terms: Vec<String> = question.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).take(20).map(|w| format!("\"{w}\"")).collect();
    let mut picked = if terms.is_empty() { vec![] } else {
        db::calls(c, "WHERE c.started_at>=?1 AND c.id IN (SELECT rowid FROM calls_fts WHERE calls_fts MATCH ?2) ORDER BY c.started_at DESC LIMIT 60", &[&since, &terms.join(" OR ")])?
    };
    for more in db::calls(c, "WHERE c.started_at>=?1 AND c.transcript<>'' ORDER BY COALESCE(c.priority,'p9'), c.started_at DESC LIMIT 150", &[&since])? {
        if !picked.iter().any(|p| p.id == more.id) {
            picked.push(more);
        }
    }
    let (mut used, mut lines) = (0, vec![]);
    for p in picked {
        let place = p.placement.as_ref().map(|x| format!(" | {}", x.label)).unwrap_or_default();
        let line = format!("[#{}] {} min ago | {}{place} | {}", p.id, (now_ms() - p.started_at) / 60_000, p.tg_label, p.transcript);
        used += line.len();
        if used > budget {
            break;
        }
        lines.push((p.started_at, line));
    }
    lines.sort();
    Ok(lines.into_iter().map(|l| l.1).collect::<Vec<_>>().join("\n"))
}
