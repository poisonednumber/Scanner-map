//! How well calls were understood over a time: how sure the speech engine was, how places were found, and what
//! people and the AI checkup had to put right. Nobody knows what was really said, so none of it is a score.

use crate::auth::Viewer;
use crate::read::Hours;
use crate::{ApiResult, App};
use anyhow::Result;
use axum::{Json, extract::{Query, State}};
use rusqlite::{Connection, params};
use serde::Serialize;
use sm_core::{Placement, Segment, clarity};
use std::collections::{BTreeMap, HashMap};

/// Read side by side with the recordings: above this nearly all of it is right, below the lower one much is guessed.
const CLEAR: f64 = 0.75;
const ROUGH: f64 = 0.6;
/// A channel with fewer calls says nothing yet.
const ENOUGH_CALLS: u32 = 10;
const HARDEST: usize = 6;

#[derive(Default, Serialize, Clone, PartialEq, Debug)]
pub(crate) struct Speech {
    clear: u32,
    fair: u32,
    rough: u32,
}
impl Speech {
    fn add(&mut self, sure: f64) {
        *(if sure >= CLEAR { &mut self.clear } else if sure >= ROUGH { &mut self.fair } else { &mut self.rough }) += 1;
    }
    fn all(&self) -> u32 {
        self.clear + self.fair + self.rough
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Channel {
    label: String,
    system_id: i64,
    tgid: i64,
    #[serde(flatten)]
    speech: Speech,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Accuracy {
    speech: Speech,
    /// Calls with audio in which nobody could be understood.
    silent: i64,
    hardest: Vec<Channel>,
    pinned: u32,
    /// Too unsure for a pin; shown on the call instead.
    suggested: u32,
    /// Pins by how they were found: "address_point", "intersection", ...
    methods: BTreeMap<String, u32>,
    incidents: i64,
    incidents_placed: i64,
    texts_fixed: i64,
    pins_moved: i64,
    checkup: Checkup,
}
#[derive(Default, Serialize)]
pub(crate) struct Checkup {
    looked: i64,
    found: i64,
    applied: i64,
    dismissed: i64,
}

pub(crate) async fn accuracy(State(app): State<App>, _: Viewer, Query(h): Query<Hours>) -> ApiResult<Accuracy> {
    let (since, _) = h.span(24.0);
    Ok(Json(app.db.read_async(move |c| measure(c, since)).await?))
}

fn measure(c: &Connection, since: i64) -> Result<Accuracy> {
    let one = |sql: &str| -> Result<i64> { Ok(c.query_row(sql, [since], |r| r.get(0))?) };
    let mut out = Accuracy {
        silent: one("SELECT COUNT(*) FROM calls WHERE started_at>=?1 AND status='done' AND transcript=''")?,
        incidents: one("SELECT COUNT(*) FROM incidents WHERE opened_at>=?1 AND merged_into IS NULL")?,
        incidents_placed: one("SELECT COUNT(*) FROM incidents WHERE opened_at>=?1 AND merged_into IS NULL AND lat IS NOT NULL")?,
        texts_fixed: one("SELECT COUNT(*) FROM calls WHERE started_at>=?1 AND speech_engine='manual'")?,
        ..Accuracy::default()
    };
    out.checkup = c.query_row(
        "SELECT (SELECT COALESCE(SUM(looked),0) FROM checkups WHERE started_at>=?1), COUNT(*), COALESCE(SUM(state='applied'),0), COALESCE(SUM(state='dismissed'),0) FROM checkup_fixes WHERE at>=?1",
        [since], |r| Ok(Checkup { looked: r.get(0)?, found: r.get(1)?, applied: r.get(2)?, dismissed: r.get(3)? }))?;
    read_speech(c, since, &mut out)?;
    read_places(c, since, &mut out)?;
    Ok(out)
}

fn read_speech(c: &Connection, since: i64, out: &mut Accuracy) -> Result<()> {
    let mut channels: HashMap<(i64, i64), Speech> = HashMap::new();
    let mut q = c.prepare_cached("SELECT system_id,tgid,segments FROM calls WHERE started_at>=?1 AND transcript<>'' AND segments<>'[]'")?;
    let mut rows = q.query([since])?;
    while let Some(r) = rows.next()? {
        let segments: Vec<Segment> = serde_json::from_str(r.get_ref(2)?.as_str()?).unwrap_or_default();
        if let Some(sure) = clarity(&segments) {
            out.speech.add(sure);
            channels.entry((r.get(0)?, r.get(1)?)).or_default().add(sure);
        }
    }
    let share = |s: &Speech| f64::from(s.rough) / f64::from(s.all().max(1));
    let mut hardest: Vec<_> = channels.into_iter().filter(|(_, s)| s.all() >= ENOUGH_CALLS && s.rough > 0).collect();
    hardest.sort_by(|a, b| share(&b.1).total_cmp(&share(&a.1)).then(a.0.cmp(&b.0)));
    hardest.truncate(HARDEST);
    let mut label = c.prepare_cached("SELECT COALESCE((SELECT NULLIF(label,'') FROM talkgroups WHERE system_id=?1 AND tgid=?2),'TG '||?2)")?;
    for ((system_id, tgid), speech) in hardest {
        out.hardest.push(Channel { label: label.query_row(params![system_id, tgid], |r| r.get(0))?, system_id, tgid, speech });
    }
    Ok(())
}

fn read_places(c: &Connection, since: i64, out: &mut Accuracy) -> Result<()> {
    let mut q = c.prepare_cached("SELECT placement,lat IS NOT NULL FROM calls WHERE started_at>=?1 AND placement IS NOT NULL")?;
    let mut rows = q.query([since])?;
    while let Some(r) = rows.next()? {
        let Ok(p) = serde_json::from_str::<Placement>(r.get_ref(0)?.as_str()?) else { continue };
        if !r.get::<_, bool>(1)? {
            out.suggested += 1;
            continue;
        }
        out.pinned += 1;
        let method = p.method.to_string();
        out.pins_moved += i64::from(method == "manual");
        *out.methods.entry(method).or_default() += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_what_was_sure_and_what_was_put_right() {
        let dir = tempfile::tempdir().unwrap();
        let db = sm_core::Db::open(&dir.path().join("t.db")).unwrap();
        db.write(|tx| {
            tx.execute_batch("INSERT INTO systems(id,key,name) VALUES(1,'s','S'); INSERT INTO talkgroups(system_id,tgid,label) VALUES(1,1,'Good'),(1,2,'Noisy');
                INSERT INTO incidents(opened_at,updated_at,incident_type,lat,lon) VALUES(5,5,'Fire',1,1),(5,5,'Crash',NULL,NULL),(1,1,'Old',1,1);")?;
            let add = |tg: i64, at: i64, text: &str, sure: &str, engine: &str, place: Option<(&str, bool)>| -> Result<()> {
                let segments = if sure.is_empty() { "[]".into() } else { format!(r#"[{{"startMs":0,"endMs":1,"text":"{text}","radioId":null,"confidence":{sure}}}]"#) };
                let placement = place.map(|(m, _)| format!(r#"{{"lat":1,"lon":1,"confidence":0.9,"method":"{m}"}}"#));
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,transcript,segments,speech_engine,placement,lat) VALUES(1,?1,?2,5,'demo','done',?3,?4,?5,?6,?7)",
                    params![tg, at, text, segments, engine, placement, place.filter(|p| p.1).map(|_| 1.0)])?;
                Ok(())
            };
            for _ in 0..12 {
                add(1, 5, "Engine 5", "0.9", "w", None)?;
                add(2, 5, "Mumble", "0.4", "w", None)?;
            }
            add(1, 5, "At 5 Main St", "0.65", "w", Some(("address_point", true)))?;
            add(1, 5, "Main", "", "manual", Some(("manual", true)))?;
            add(1, 5, "Main", "0.9", "w", Some(("street", false)))?;
            add(1, 5, "", "", "w", None)?;
            add(1, 1, "Long ago", "0.1", "w", Some(("street", true)))
        }).unwrap();
        let a = db.read(|c| measure(c, 3)).unwrap();
        assert_eq!(a.speech, Speech { clear: 13, fair: 1, rough: 12 });
        assert_eq!((a.silent, a.texts_fixed, a.pins_moved, a.pinned, a.suggested), (1, 1, 1, 2, 1));
        assert_eq!((a.incidents, a.incidents_placed), (2, 1));
        assert_eq!(a.hardest.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Noisy"]);
        assert_eq!(a.methods.get("address_point"), Some(&1));
    }
}
