//! The AI goes over a time that has passed and suggests corrections. By hand unless a schedule is set.
//! Every suggestion says why, waits for a yes, and can be taken back.

mod change;
mod look;

use crate::auth::Admin;
use crate::{ApiError, ApiResult, App, S};
use anyhow::{Context, Result};
use axum::extract::{Query, State};
use axum::{Json, Router, routing::{get, post}};
use change::Change;
use look::{Found, Work};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::config::Checkup;
use sm_core::{Event, now_ms};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const JOB: &str = "checkup";
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// What came in just now is still being worked on.
const SETTLE_MS: i64 = 15 * 60_000;
/// Failures in a row that mean the AI is gone, not just confused.
const GIVE_UP: u32 = 4;
/// Made without asking, when that is switched on: only sure ones that change words or a pin.
const SURE_ENOUGH: f64 = 0.9;
const BY_ITSELF: &[&str] = &["type", "priority", "place"];
const PAGE: i64 = 200;

/// Whether one is running, and whether it was told to stop. The other lock keeps two decisions from crossing.
#[derive(Default)]
pub struct Desk {
    running: AtomicBool,
    stop: AtomicBool,
    deciding: tokio::sync::Mutex<()>,
    last_error: Mutex<Option<String>>,
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/checkup", get(overview).post(start))
        .route("/api/checkup/stop", post(stop))
        .route("/api/checkup/fixes", get(list))
        .route("/api/checkup/decide", post(decide))
}

/// Why the AI can't do this now.
fn unavailable(app: &App) -> Option<&'static str> {
    match app.ai.status().state.as_str() {
        "off" => Some("There is no AI set up. Choose one under Settings, AI."),
        "paused" => Some("The AI is paused. Switch it back on under Settings, AI."),
        _ => None,
    }
}

async fn overview(State(app): S, _: Admin) -> ApiResult<Value> {
    let running = app.checkup.running.load(Ordering::Acquire);
    let (runs, open, applied) = app.db.read_async(move |c| {
        let runs = c.prepare("SELECT r.id,r.started_at,r.finished_at,r.from_at,r.to_at,r.scheduled,r.state,r.note,r.looked,(SELECT COUNT(*) FROM checkup_fixes f WHERE f.checkup_id=r.id) FROM checkups r ORDER BY r.id DESC LIMIT 6")?
            .query_map([], |r| Ok(json!({
                "id": r.get::<_, i64>(0)?, "startedAt": r.get::<_, i64>(1)?, "finishedAt": r.get::<_, Option<i64>>(2)?, "from": r.get::<_, i64>(3)?, "to": r.get::<_, i64>(4)?, "scheduled": r.get::<_, bool>(5)?,
                // One that says it is running after a restart isn't.
                "state": Some(r.get::<_, String>(6)?).filter(|s| running || s != "running").unwrap_or_else(|| "stopped".into()), "note": r.get::<_, Option<String>>(7)?, "looked": r.get::<_, i64>(8)?, "found": r.get::<_, i64>(9)?,
            })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let count = |state: &str| c.query_row("SELECT COUNT(*) FROM checkup_fixes WHERE state=?1", [state], |r| r.get::<_, i64>(0));
        Ok((runs, count("open")?, count("applied")?))
    }).await?;
    Ok(Json(json!({ "running": running, "unavailable": unavailable(&app), "runs": runs, "open": open, "applied": applied })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ask {
    from: i64,
    to: i64,
    #[serde(default)]
    dry_run: bool,
    calls: bool,
    incidents: bool,
    units: bool,
    empty: bool,
}
async fn start(State(app): S, _: Admin, Json(a): Json<Ask>) -> ApiResult<Value> {
    let to = a.to.min(now_ms() - SETTLE_MS);
    if a.from >= to {
        return Err(ApiError::bad("Choose a time that has passed. The last quarter of an hour is left out, as it's still being worked on."));
    }
    let what = Checkup { calls: a.calls, incidents: a.incidents, units: a.units, empty: a.empty, automatic: false, ..app.cfg.get().checkup.clone() };
    if a.dry_run {
        let w = app.db.read_async(move |c| look::gather(c, &what, a.from, to)).await?;
        let status = app.ai.status();
        return Ok(Json(json!({ "calls": w.calls.len(), "incidents": w.incidents.len(), "units": w.units.len(), "empty": w.empty.len(), "questions": w.questions(), "secondsEach": status.avg_ms as f64 / 1000.0 })));
    }
    if let Some(why) = unavailable(&app).filter(|_| a.calls || a.incidents || a.units) {
        return Err(ApiError::bad(why));
    }
    begin(&app, what, a.from, to, false).await?;
    Ok(Json(json!({})))
}
async fn stop(State(app): S, _: Admin) -> ApiResult<Value> {
    app.checkup.stop.store(true, Ordering::Release);
    Ok(Json(json!({})))
}

/// Clears the flag however it ends.
struct Running(App);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.checkup.running.store(false, Ordering::Release);
        self.0.bus.send(Event::StatusChanged);
    }
}

async fn begin(app: &App, what: Checkup, from: i64, to: i64, scheduled: bool) -> Result<(), ApiError> {
    if app.checkup.running.swap(true, Ordering::AcqRel) {
        return Err(ApiError::bad("A checkup is running already."));
    }
    let running = Running(app.clone());
    app.checkup.stop.store(false, Ordering::Release);
    *app.checkup.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let id = app.db.write_async(move |tx| {
        tx.execute("UPDATE checkups SET state='stopped' WHERE state='running'", [])?;
        tx.execute("INSERT INTO checkups(started_at,from_at,to_at,scheduled) VALUES(?1,?2,?3,?4)", params![now_ms(), from, to, scheduled])?;
        Ok(tx.last_insert_rowid())
    }).await?;
    tokio::spawn(async move {
        let app = running.0.clone();
        let result = go(&app, id, &what, from, to).await;
        let error = app.checkup.last_error.lock().unwrap_or_else(|e| e.into_inner()).take();
        let (state, note) = match &result {
            Ok(_) if app.checkup.stop.load(Ordering::Acquire) => ("stopped", None),
            Ok(_) => ("done", error.map(|e| format!("Some parts were skipped: {e}"))),
            Err(e) => ("failed", Some(format!("{e:#}"))),
        };
        let (said, failed) = (note.clone(), (state == "failed").then(|| note.clone().unwrap_or_default()));
        let stored = app.db.write_async(move |tx| Ok(tx.execute("UPDATE checkups SET state=?1,note=?2,finished_at=?3 WHERE id=?4", params![state, said, now_ms(), id])?)).await;
        if let Err(e) = stored {
            tracing::error!("The end of a checkup couldn't be saved: {e:#}");
        }
        let found = result.unwrap_or_default();
        tracing::info!("AI checkup {state}: {found} suggestions{}", note.map(|n| format!(" ({n})")).unwrap_or_default());
        drop(running);
        app.bus.finished(JOB, match found { 0 => "Checkup finished. Nothing to correct".into(), 1 => "Checkup finished with 1 suggestion".into(), n => format!("Checkup finished with {n} suggestions") }, failed);
    });
    Ok(())
}

/// Returns how many suggestions came of it.
async fn go(app: &App, id: i64, what: &Checkup, from: i64, to: i64) -> Result<usize> {
    let w: Work = app.db.read_async({ let what = what.clone(); move |c| look::gather(c, &what, from, to) }).await?;
    let zone = app.cfg.get().site.timezone.clone();
    let mut round = Round { app, id, of: w.questions(), asked: 0, found: 0, failures: 0, automatic: what.automatic };
    if let Some(f) = look::empty(&w.empty, to) {
        round.keep(vec![f], 0).await?;
    }
    for b in w.call_batches() {
        if !round.goes_on("Reading calls") { return Ok(round.found) }
        round.take(look::calls(app, b).await, b.len()).await?;
    }
    for b in w.incident_batches() {
        if !round.goes_on("Reading incidents") { return Ok(round.found) }
        round.take(look::incidents(app, b, &zone).await, b.len()).await?;
    }
    for b in w.unit_batches() {
        if !round.goes_on("Reading unit names") { return Ok(round.found) }
        round.take(look::units(app, b).await, b.len()).await?;
    }
    Ok(round.found)
}

struct Round<'a> {
    app: &'a App,
    id: i64,
    of: usize,
    asked: usize,
    found: usize,
    failures: u32,
    automatic: bool,
}
impl Round<'_> {
    fn goes_on(&mut self, doing: &str) -> bool {
        let found = match self.found { 0 => String::new(), 1 => ", 1 suggestion so far".into(), n => format!(", {n} suggestions so far") };
        self.app.bus.progress(JOB, format!("{doing}{found}"), Some(self.asked as f32 / self.of.max(1) as f32));
        self.asked += 1;
        !self.app.checkup.stop.load(Ordering::Acquire)
    }
    async fn take(&mut self, answer: Result<Vec<Found>>, looked: usize) -> Result<()> {
        match answer {
            Ok(list) => {
                self.failures = 0;
                self.keep(list, looked).await
            }
            Err(e) => {
                self.failures += 1;
                tracing::warn!("The AI checkup skipped a part: {e:#}");
                if self.failures >= GIVE_UP {
                    return Err(e.context("the AI stopped answering"));
                }
                *self.app.checkup.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{e:#}"));
                // It may only need a moment, such as after its computer woke up.
                tokio::time::sleep(std::time::Duration::from_secs(u64::from(self.failures) * 10)).await;
                Ok(())
            }
        }
    }
    async fn keep(&mut self, list: Vec<Found>, looked: usize) -> Result<()> {
        let id = self.id;
        let new = self.app.db.write_async(move |tx| {
            tx.execute("UPDATE checkups SET looked=looked+?1 WHERE id=?2", params![looked as i64, id])?;
            store(tx, id, &list)
        }).await?;
        self.found += new.len();
        for (fix, kind, sure) in new {
            if self.automatic && sure >= SURE_ENOUGH && BY_ITSELF.contains(&kind) && let Err(e) = apply(self.app, fix).await {
                tracing::debug!("Suggestion {fix} waits for a person: {e:#}");
            }
        }
        Ok(())
    }
}

/// Leaves out what was suggested before, whatever became of it.
fn store(tx: &Connection, checkup: i64, list: &[Found]) -> Result<Vec<(i64, &'static str, f64)>> {
    let mut new = vec![];
    for f in list {
        let n = tx.execute("INSERT INTO checkup_fixes(checkup_id,at,subject,kind,call_id,incident_id,title,was,becomes,reason,sure,change) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(subject) DO NOTHING",
            params![checkup, f.at, f.subject, f.kind, f.call, f.incident, f.title, f.was, f.becomes, f.reason, f.sure, serde_json::to_string(&f.change)?])?;
        if n > 0 {
            new.push((tx.last_insert_rowid(), f.kind, f.sure));
        }
    }
    Ok(new)
}

// ---------------------------------------------------------------- deciding

#[derive(Deserialize)]
struct Which {
    state: String,
    before: Option<i64>,
}
async fn list(State(app): S, _: Admin, Query(w): Query<Which>) -> ApiResult<Value> {
    let filter = match w.state.as_str() {
        "open" => "f.state='open'",
        "done" => "f.state<>'open'",
        _ => return Err(ApiError::bad("Ask for open or done ones.")),
    };
    let before = w.before.unwrap_or(i64::MAX);
    let mut fixes = app.db.read_async(move |c| {
        Ok(c.prepare(&format!("SELECT f.id,f.kind,f.call_id,f.incident_id,f.at,f.title,f.was,f.becomes,f.reason,f.sure,f.state,f.decided_at FROM checkup_fixes f WHERE {filter} AND f.id<?1 ORDER BY f.id DESC LIMIT ?2"))?
            .query_map([before, PAGE + 1], |r| Ok(json!({
                "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "callId": r.get::<_, Option<i64>>(2)?, "incidentId": r.get::<_, Option<i64>>(3)?, "at": r.get::<_, i64>(4)?, "title": r.get::<_, String>(5)?,
                "was": r.get::<_, String>(6)?, "becomes": r.get::<_, String>(7)?, "reason": r.get::<_, String>(8)?, "sure": r.get::<_, f64>(9)?, "state": r.get::<_, String>(10)?, "decidedAt": r.get::<_, Option<i64>>(11)?,
            })))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await?;
    let more = fixes.len() > PAGE as usize;
    fixes.truncate(PAGE as usize);
    Ok(Json(json!({ "fixes": fixes, "more": more })))
}

#[derive(Deserialize)]
struct Decision {
    ids: Vec<i64>,
    /// "apply" | "undo" | "dismiss"
    act: String,
}
async fn decide(State(app): S, Admin(user): Admin, Json(d): Json<Decision>) -> ApiResult<Value> {
    if d.ids.len() > PAGE as usize {
        return Err(ApiError::bad("That's too many at once."));
    }
    let (mut done, mut failed) = (vec![], vec![]);
    for id in d.ids {
        let r = match d.act.as_str() {
            "apply" => apply(&app, id).await,
            "undo" => undo(&app, id).await,
            "dismiss" => dismiss(&app, id).await,
            _ => return Err(ApiError::bad("That can't be done with a suggestion.")),
        };
        match r {
            Ok(()) => done.push(id),
            Err(e) => failed.push(json!({ "id": id, "error": format!("{e:#}") })),
        }
    }
    tracing::info!("{}: {} of {} checkup suggestions ({})", user.username, done.len(), done.len() + failed.len(), d.act);
    Ok(Json(json!({ "done": done, "failed": failed })))
}

async fn fix(app: &App, id: i64, state: &'static str) -> Result<(Change, Value)> {
    let (change, undo): (String, Option<String>) = app.db.read_async(move |c| {
        Ok(c.query_row("SELECT change,undo FROM checkup_fixes WHERE id=?1 AND state=?2", params![id, state], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
    }).await?.context("This was decided already")?;
    Ok((serde_json::from_str(&change)?, undo.map_or(Ok(Value::Null), |u| serde_json::from_str(&u))?))
}
async fn settle(app: &App, id: i64, state: &'static str, undo: Option<Value>) -> Result<()> {
    app.db.write_async(move |tx| Ok(tx.execute("UPDATE checkup_fixes SET state=?1,undo=?2,decided_at=?3 WHERE id=?4", params![state, undo.map(|u| u.to_string()), now_ms(), id])?)).await.map(drop)
}
async fn apply(app: &App, id: i64) -> Result<()> {
    let _one = app.checkup.deciding.lock().await;
    let (change, _) = fix(app, id, "open").await?;
    let undo = change::apply(app, &change).await?;
    settle(app, id, "applied", Some(undo)).await
}
async fn undo(app: &App, id: i64) -> Result<()> {
    let _one = app.checkup.deciding.lock().await;
    let (change, was) = fix(app, id, "applied").await?;
    change::undo(app, &change, was).await?;
    settle(app, id, "undone", None).await
}
async fn dismiss(app: &App, id: i64) -> Result<()> {
    let _one = app.checkup.deciding.lock().await;
    fix(app, id, "open").await?;
    settle(app, id, "dismissed", None).await
}

// ---------------------------------------------------------------- by itself

/// The time to look at when one is due: since the last one that finished, but not longer ago than two rounds.
fn due(schedule: &str, hour: u8, hour_now: u8, now: i64, last: Option<(i64, i64)>) -> Option<(i64, i64)> {
    let every = match schedule { "daily" => DAY_MS, "weekly" => 7 * DAY_MS, _ => return None };
    // Some slack, or a round that started late would push the next one a day further.
    if hour_now != hour || last.is_some_and(|(started, _)| now - started < every - 3 * HOUR_MS) {
        return None;
    }
    let to = now - SETTLE_MS;
    Some((last.map_or(to - every, |(_, until)| until.max(to - 2 * every)), to))
}

/// Called every few minutes. `hour` is the local one.
pub async fn scheduled(app: &App, hour: u8) -> Result<()> {
    let what = app.cfg.get().checkup.clone();
    if what.schedule == "off" || unavailable(app).is_some() || app.checkup.running.load(Ordering::Acquire) {
        return Ok(());
    }
    let last = app.db.read_async(|c| Ok(c.query_row("SELECT started_at,to_at FROM checkups WHERE scheduled=1 ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)).await?;
    let Some((from, to)) = due(&what.schedule, what.hour, hour, now_ms(), last) else { return Ok(()) };
    // Somebody starting one by hand at this very moment is fine too.
    let _ = begin(app, what, from, to, true).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::Db;

    #[test]
    fn it_runs_once_a_day_at_its_hour() {
        let now = 100 * DAY_MS;
        assert_eq!(due("off", 4, 4, now, None), None);
        assert_eq!(due("daily", 4, 3, now, None), None);
        assert_eq!(due("daily", 4, 4, now, None), Some((now - SETTLE_MS - DAY_MS, now - SETTLE_MS)));
        assert_eq!(due("daily", 4, 4, now, Some((now - HOUR_MS / 2, 1))), None, "not twice in that hour");
        assert_eq!(due("daily", 4, 4, now, Some((now - DAY_MS + HOUR_MS / 2, now - DAY_MS))), Some((now - DAY_MS, now - SETTLE_MS)), "from where the last one ended");
        assert_eq!(due("weekly", 4, 4, now, Some((now - DAY_MS, 1))), None);
        assert_eq!(due("weekly", 4, 4, now, Some((1, 1))).unwrap().0, now - SETTLE_MS - 14 * DAY_MS, "months off aren't caught up on");
    }

    #[test]
    fn nothing_is_suggested_twice() {
        let dir = tempfile::tempdir().unwrap();
        let d = Db::open(&dir.path().join("t.db")).unwrap();
        let f = look::empty(&[1, 2], 5).unwrap();
        d.write(|tx| {
            tx.execute("INSERT INTO checkups(started_at,from_at,to_at) VALUES(1,1,1)", [])?;
            assert_eq!(store(tx, 1, std::slice::from_ref(&f))?.len(), 1);
            tx.execute("UPDATE checkup_fixes SET state='dismissed'", [])?;
            assert_eq!(store(tx, 1, &[f])?.len(), 0);
            Ok(())
        }).unwrap();
    }
}
