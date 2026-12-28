//! The channels units are sent to, as a dispatcher says them, so the speech engine knows what to listen for.

use anyhow::Result;
use rusqlite::{Connection, params};
use std::collections::HashMap;

/// So many of a channel's latest calls are looked at.
const LATEST: i64 = 400;
/// Heard fewer times, a channel may be a slip of the ear.
const LEAST: usize = 5;
/// The second one is only worth naming when it is said this often beside the first.
const SHARE: usize = 10;
const MOST: usize = 2;

/// "8A1" as "8 Alpha 1", "TAC 2" as "Tac 2".
fn aloud(name: &str) -> String {
    const LETTERS: [&str; 8] = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf", "Hotel"];
    let digits = name.len() - name.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (zone, rest) = name.split_at(digits);
    let letter = rest.bytes().next().map(|b| usize::from(b.wrapping_sub(b'A'))).and_then(|i| LETTERS.get(i));
    if let (false, Some(letter), true) = (zone.is_empty(), letter, rest.len() > 1 && rest[1..].bytes().all(|b| b.is_ascii_digit())) {
        return format!("{zone} {letter} {}", &rest[1..]);
    }
    name.split(' ').map(|w| w.chars().take(1).chain(w.to_lowercase().chars().skip(1)).collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// The channels this one most often sends units to, most often first. Only those the system really has:
/// what an engine mishears, or repeats from its hint, is on no list.
pub fn channels_told(c: &Connection, system: i64, tgid: i64) -> Result<Vec<String>> {
    let heard: Vec<(String, bool)> = c.prepare_cached("SELECT json_extract(extraction,'$.channel'),COALESCE(transcript,'') LIKE '%talk%group%' FROM (SELECT extraction,transcript FROM calls WHERE system_id=?1 AND tgid=?2 AND extraction IS NOT NULL ORDER BY started_at DESC LIMIT ?3) WHERE json_extract(extraction,'$.channel') IS NOT NULL")?
        .query_map(params![system, tgid, LATEST], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for (name, is_group) in &heard {
        let n = counts.entry(name).or_default();
        *n = (n.0 + 1, n.1 + usize::from(*is_group));
    }
    let words = |s: &str| format!(" {} ", s.to_uppercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let listed: Vec<String> = c.prepare_cached("SELECT label||' | '||name FROM talkgroups WHERE system_id=?1")?.query_map([system], |r| r.get::<_, String>(0))?.map(|l| l.map(|l| words(&l))).collect::<rusqlite::Result<_>>()?;
    let mut real: Vec<(&str, usize, usize)> = counts.into_iter().filter(|(name, n)| n.0 >= LEAST && listed.iter().any(|l| l.contains(&words(name)))).map(|(name, n)| (name, n.0, n.1)).collect();
    real.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let first = real.first().map_or(0, |r| r.1);
    Ok(real.into_iter().take_while(|r| r.1 * SHARE >= first).take(MOST).map(|(name, all, group)| if group * 2 > all { format!("Talk Group {}", aloud(name)) } else { aloud(name) }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{SourceKind, db::{self, Db}};

    #[test]
    fn channels_as_they_are_said() {
        for (name, said) in [("8A1", "8 Alpha 1"), ("7C11", "7 Charlie 11"), ("TAC 2", "Tac 2"), ("FIREGROUND 4", "Fireground 4")] {
            assert_eq!(aloud(name), said);
        }
    }

    #[test]
    fn learns_the_channels_a_system_has() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        let told = db.write(|tx| {
            let s = db::system_id(tx, "s", "Sample", SourceKind::Demo)?;
            for (id, label) in [(1, "FD Dispatch"), (2, "8A1 FD Ops"), (3, "8C1 FD Ops"), (4, "8A3 Fire")] {
                tx.execute("INSERT INTO talkgroups(system_id,tgid,label) VALUES(?1,?2,?3)", params![s, id, label])?;
            }
            let mut at = 0;
            // "TAC 2" is on no list, and 8A3 was heard too seldom.
            for (channel, times) in [("8A1", 9), ("8C1", 6), ("TAC 2", 20), ("8A3", 2)] {
                for _ in 0..times {
                    at += 1;
                    tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,transcript,extraction) VALUES(?1,1,?2,?2,'group','Respond on Talk Group',?3)", params![s, at, format!("{{\"channel\":\"{channel}\"}}")])?;
                }
            }
            Ok((channels_told(tx, s, 1)?, channels_told(tx, s, 2)?))
        }).unwrap();
        assert_eq!(told, (vec!["Talk Group 8 Alpha 1".to_string(), "Talk Group 8 Charlie 1".to_string()], vec![]));
    }
}
