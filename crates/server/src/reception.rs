//! Notices when a system comes in badly, from how much of each voice arrived whole.

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;

/// Below this, words go missing. The website and the Discord bot use the same line.
const POOR: f64 = 75.0;
/// This much below the day before means something changed, even when it is still good enough.
const DROP: f64 = 12.0;
/// Fewer calls say little about the reception.
const ENOUGH: i64 = 20;
const HOUR_MS: i64 = 3_600_000;
/// A call sent later than this isn't live any more.
const SENT_WITHIN_MS: i64 = HOUR_MS / 6;
const DAY_MS: i64 = 24 * HOUR_MS;

#[derive(Debug, PartialEq)]
pub(crate) struct Weak {
    pub system: i64,
    pub text: String,
}

/// How a system came in, in percent. Recorders that don't tell aren't listed.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reception {
    #[serde(skip)]
    system: i64,
    name: String,
    last_hour: Option<f64>,
    day_before: Option<f64>,
}

pub(crate) fn lately(c: &Connection, now: i64) -> Result<Vec<Reception>> {
    let mut st = c.prepare_cached(
        "SELECT s.id,s.name,
            COUNT(*) FILTER (WHERE c.started_at>?1), AVG(c.signal) FILTER (WHERE c.started_at>?1),
            COUNT(*) FILTER (WHERE c.started_at<=?1), AVG(c.signal) FILTER (WHERE c.started_at<=?1)
         FROM calls c JOIN systems s ON s.id=c.system_id WHERE c.started_at>?2 AND c.signal IS NOT NULL GROUP BY s.id ORDER BY s.id")?;
    let rows = st.query_map(params![now - HOUR_MS, now - DAY_MS], |r| {
        let enough = |calls: usize, average: usize| Ok::<_, rusqlite::Error>(r.get::<_, Option<f64>>(average)?.filter(|_| r.get::<_, i64>(calls).is_ok_and(|n| n >= ENOUGH)));
        Ok(Reception { system: r.get(0)?, name: r.get(1)?, last_hour: enough(2, 3)?, day_before: enough(4, 5)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How busy a system is right now and how it comes in.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Pace {
    id: i64,
    name: String,
    calls: i64,
    /// The average, and how many calls told it.
    signal: Option<f64>,
    told: i64,
    /// Its recorder says how calls come in, even when none came just now.
    tells: bool,
}

/// Every system heard in the last hour, with what came in over the last minutes. Counted by arrival, as calls are sent
/// only once they're over. Old recordings that are brought in don't count.
pub(crate) fn pace(c: &Connection, now: i64, minutes: i64) -> Result<Vec<Pace>> {
    let mut st = c.prepare_cached(
        "SELECT s.id,s.name,COUNT(*) FILTER (WHERE c.received_at>?1),AVG(c.signal) FILTER (WHERE c.received_at>?1),COUNT(c.signal) FILTER (WHERE c.received_at>?1),COUNT(c.signal)>0
         FROM calls c JOIN systems s ON s.id=c.system_id WHERE c.started_at>?2 GROUP BY s.id ORDER BY s.id")?;
    let rows = st.query_map(params![now - minutes.clamp(1, 60) * 60_000, now - HOUR_MS - SENT_WITHIN_MS], |r| {
        Ok(Pace { id: r.get(0)?, name: r.get(1)?, calls: r.get(2)?, signal: r.get(3)?, told: r.get(4)?, tells: r.get(5)? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Systems that came in badly over the last hour.
pub(crate) fn weak(c: &Connection, now: i64) -> Result<Vec<Weak>> {
    let mut out = vec![];
    for Reception { system, name, last_hour, day_before } in lately(c, now)? {
        let Some(lately) = last_hour else { continue };
        let text = match day_before {
            Some(b) if b - lately >= DROP => format!("{name} comes in worse than before: {lately:.0}% clear in the last hour, {b:.0}% the day before. Words may be missing."),
            _ if lately < POOR => format!("{name} has a poor signal: {lately:.0}% clear in the last hour. Words may be missing."),
            _ => continue,
        };
        out.push(Weak { system, text });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(lately: &[i64], before: &[i64]) -> Vec<String> {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE systems(id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE calls(system_id INTEGER, started_at INTEGER, signal INTEGER); INSERT INTO systems VALUES(1,'Hartford');").unwrap();
        let now = 10 * DAY_MS;
        for (at, signals) in [(now - HOUR_MS / 2, lately), (now - 5 * HOUR_MS, before), (now - 3 * DAY_MS, &[1; 50][..])] {
            for s in signals {
                c.execute("INSERT INTO calls VALUES(1,?1,?2)", params![at, s]).unwrap();
            }
        }
        weak(&c, now).unwrap().into_iter().map(|w| w.text).collect()
    }

    #[test]
    fn poor_or_suddenly_worse_is_told() {
        assert_eq!(told(&[60; 20], &[65; 20]), ["Hartford has a poor signal: 60% clear in the last hour. Words may be missing."]);
        assert_eq!(told(&[82; 20], &[99; 20]), ["Hartford comes in worse than before: 82% clear in the last hour, 99% the day before. Words may be missing."]);
        assert_eq!(told(&[60; 20], &[]).len(), 1, "a new system has no day before");
    }

    #[test]
    fn a_recorder_that_does_not_tell_is_left_alone() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE systems(id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE calls(system_id INTEGER, started_at INTEGER, signal INTEGER); INSERT INTO systems VALUES(1,'Hartford');").unwrap();
        for _ in 0..50 {
            c.execute("INSERT INTO calls VALUES(1,?1,NULL)", [10 * DAY_MS - 1]).unwrap();
        }
        assert!(weak(&c, 10 * DAY_MS).unwrap().is_empty());
        assert!(lately(&c, 10 * DAY_MS).unwrap().is_empty());
    }

    #[test]
    fn the_pace_counts_what_arrived_lately_for_each_system() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE systems(id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE calls(system_id INTEGER, started_at INTEGER, received_at INTEGER, signal INTEGER);
            INSERT INTO systems VALUES(1,'Hartford'),(2,'Tillery'),(3,'Silent');").unwrap();
        let now = 10 * DAY_MS;
        let s = 1000;
        // Two just now, one of them long; one a while ago; an old recording brought in just now; one that doesn't tell its signal.
        for (system, started, received, signal) in [(1, 90 * s, 5 * s, Some(80)), (1, 20 * s, 10 * s, Some(90)), (1, 400 * s, 390 * s, Some(10)), (1, DAY_MS, s, Some(1)), (2, 20 * s, 10 * s, None)] {
            c.execute("INSERT INTO calls VALUES(?1,?2,?3,?4)", params![system, now - started, now - received, signal]).unwrap();
        }
        let seen = |minutes| pace(&c, now, minutes).unwrap().into_iter().map(|p| (p.name, p.calls, p.signal, p.told, p.tells)).collect::<Vec<_>>();
        assert_eq!(seen(1), [("Hartford".into(), 2, Some(85.0), 2, true), ("Tillery".to_string(), 1, None, 0, false)]);
        assert_eq!(seen(15)[0], ("Hartford".into(), 3, Some(60.0), 3, true));
    }

    #[test]
    fn good_enough_or_too_few_calls_is_quiet() {
        assert!(told(&[78; 20], &[86; 20]).is_empty());
        assert!(told(&[10; 19], &[99; 20]).is_empty());
        assert!(told(&[82; 20], &[99; 5]).is_empty());
        assert!(told(&[], &[99; 20]).is_empty());
    }
}
