//! Everything that happens by itself: closing quiet incidents, deleting old audio, backups, summaries, updates.

use crate::pipeline::Pipeline;
use anyhow::Result;
use serde_json::json;
use sm_core::{ConfigStore, Db, Event, now_ms};
use sm_server::{App, moving};
use sm_storage::{Store, archive::Archive};
use std::path::Path;

use std::time::Duration;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

pub fn start(app: App, p: Pipeline) {
    every(Duration::from_secs(20), p.clone(), |p| async move { p.cad.tick(p.board_time()).await });
    every(Duration::from_secs(20), p.clone(), |p| async move { p.catch_up().await });
    every(Duration::from_secs(20), p.clone(), |p| async move { p.cad.help(now_ms()).await });
    every(Duration::from_secs(5), app.db.clone(), |db| async move { sm_server::plates::read_new(&db).await });
    every(Duration::from_secs(600), p.clone(), |p| async move { retry_failed(&p).await });
    every(Duration::from_secs(3600), app.clone(), |a| async move {
        let files = Store::of(&a.cfg, &a.db);
        clean(&a.db, &files, a.cfg.get().storage.calls_days, now_ms()).await?;
        files.compress(now_ms()).await.map(drop)
    });
    let files = Store::of(&app.cfg, &app.db);
    tokio::spawn(files.clone().run(app.bus.clone()));
    tokio::spawn(Archive::new(files).run(app.bus.clone()));
    every(Duration::from_secs(900), app.clone(), |a| async move {
        let (cfg, db, chosen, own, keep) = (a.cfg.clone(), a.db.clone(), Store::of(&a.cfg, &a.db).backup_folder(), a.cfg.data_dir().join("backups"), a.cfg.get().storage.backups);
        tokio::task::spawn_blocking(move || backup_somewhere(&cfg, &db, &chosen, &own, keep)).await?
    });
    every(Duration::from_secs(6 * 3600), app.clone(), |a| async move {
        // New streets appear; the settings say how old the data may get.
        let status = a.geo.area_status();
        if a.cfg.get().has_site() && status.needs_build && !status.building { a.geo.build_area().await } else { Ok(()) }
    });
    every(Duration::from_secs(600), app.clone(), move |a| summarize(a, p.clone()));
    every(Duration::from_secs(300), app.clone(), listen_for_silence);
    every(Duration::from_secs(600), app.clone(), |a| async move {
        let hour = sm_core::clock::hour(&a.cfg.get().site.timezone, now_ms());
        sm_server::checkup::scheduled(&a, hour).await
    });
    every(Duration::from_secs(3600), app, |a| async move { update(&a).await });
}

/// Runs now and then again and again. A failure is logged and doesn't stop the next round.
fn every<T, F, Fut>(wait: Duration, with: T, job: F)
where
    T: Clone + Send + 'static,
    F: Fn(T) -> Fut + Send + 'static,
    Fut: Future<Output = Result<()>> + Send,
{
    tokio::spawn(async move {
        // Not all at once, and not while everything is still starting.
        tokio::time::sleep(Duration::from_secs(15).min(wait)).await;
        loop {
            if let Err(e) = job(with.clone()).await {
                tracing::warn!("Upkeep: {e:#}");
            }
            tokio::time::sleep(wait).await;
        }
    });
}

/// A recording that fails this often isn't waiting for the engine to come back.
const MOST_RETRIES: u32 = 3;

/// After an outage of the speech engine, today's failed calls get another chance as soon as others succeed.
async fn retry_failed(p: &Pipeline) -> Result<()> {
    let since = now_ms() - DAY_MS;
    let ids: Vec<i64> = p.db.read_async(move |c| {
        Ok(c.prepare("SELECT id FROM calls WHERE status='failed' AND fail_reason LIKE 'transcription failed%' AND received_at>?1
            AND id<(SELECT MAX(id) FROM calls WHERE status='done' AND speech_ms IS NOT NULL) ORDER BY id LIMIT 1000")?.query_map([since], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
    }).await?;
    for id in p.worth_another(ids, MOST_RETRIES, 50) {
        p.retry(id).await?;
    }
    Ok(())
}

/// How long no call has to come before it's odd: well beyond the longest pause of the last week. None while too little is known.
fn odd_silence(db: &rusqlite::Connection, now: i64) -> Result<Option<(i64, i64)>> {
    let (calls, last, longest): (i64, Option<i64>, Option<i64>) = db.query_row(
        "SELECT COUNT(*),MAX(at),MAX(gap) FROM (SELECT received_at at,received_at-LAG(received_at) OVER (ORDER BY received_at) gap FROM calls WHERE received_at>?1)",
        [now - 7 * DAY_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let Some(last) = last.filter(|_| calls >= 200) else { return Ok(None) };
    // An outage in the last week would make every pause look normal, so there's an upper end.
    Ok(Some((last, (longest.unwrap_or(0) * 3 / 2).clamp(HOUR_MS / 2, 6 * HOUR_MS))))
}

/// A recorder that crashed or an antenna that fell off makes no error, only silence.
async fn listen_for_silence(app: App) -> Result<()> {
    let now = now_ms();
    let quiet = app.db.read_async(move |c| odd_silence(c, now)).await?
        // After a start the recorder gets the same time to come back.
        .filter(|(last, limit)| now - (*last).max(app.started_at) >= *limit)
        .map(|(last, _)| {
            let text = format!("No calls for {:.1} hours, much longer than usual.", (now - last) as f64 / HOUR_MS as f64);
            sm_server::problems::Problem::new("silence", "error", text, "Check the recorder and its antenna.", "/settings/sources")
        });
    app.problems.note("silence", quiet);
    Ok(())
}

/// Audio and calls go by the store's rules; this adds what hangs on them.
async fn clean(db: &Db, files: &Store, calls_days: u32, now: i64) -> Result<()> {
    files.clean(now).await?;
    db.write_async(move |tx| {
        if calls_days > 0 {
            let before = now - i64::from(calls_days) * DAY_MS;
            tx.execute("DELETE FROM incidents WHERE closed_at<?1 AND id NOT IN (SELECT incident_id FROM calls WHERE incident_id IS NOT NULL)", [before])?;
            tx.execute("DELETE FROM alerts WHERE at<?1", [before])?;
        }
        tx.execute("DELETE FROM unit_track WHERE at<?1", [now - 90 * DAY_MS])?;
        Ok(tx.execute_batch("PRAGMA optimize")?)
    }).await
}

/// In the chosen folder, or in the data folder while that one is away: a copy next to the original beats none.
fn backup_somewhere(cfg: &ConfigStore, db: &Db, chosen: &Path, own: &Path, keep: u32) -> Result<()> {
    if chosen == own {
        return backup(cfg, db, own, keep);
    }
    // Saved here lately: that counts for today.
    if moving::backups(own).first().is_some_and(|p| is_fresh(p)) {
        return Ok(());
    }
    backup(cfg, db, chosen, keep).or_else(|e| {
        tracing::warn!("The backup folder can't be used, so today's backup goes to {}: {e:#}", own.display());
        backup(cfg, db, own, keep)
    })
}
fn is_fresh(p: &Path) -> bool {
    p.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|a| a < Duration::from_secs(23 * 3600))
}
/// One a day; the oldest beyond `keep` go.
fn backup(cfg: &ConfigStore, db: &Db, dir: &Path, keep: u32) -> Result<()> {
    if keep == 0 {
        return Ok(());
    }
    if moving::backups(dir).first().is_some_and(|p| is_fresh(p)) {
        return Ok(());
    }
    moving::save(cfg, db, dir)?;
    for old in moving::backups(dir).into_iter().skip(keep as usize) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

/// The last hour in the AI's words, for the overview and Discord.
async fn summarize(app: App, p: Pipeline) -> Result<()> {
    let cfg = app.cfg.get();
    if cfg.ai.provider == "off" || cfg.ai.paused {
        p.discord.summary("", &[], false).await;
        return Ok(());
    }
    let since = now_ms() - HOUR_MS;
    let only = cfg.ai.summary_talkgroups.clone();
    let calls = app.db.read_async(move |c| crate::store::for_summary(c, since, &only)).await?;
    let lines: Vec<String> = calls.iter().map(|c| {
        format!("[#{}] {} | {}{} | {}", c.id, crate::clock::local(&cfg.site.timezone, c.started_at, "%H:%M"), c.tg_label, c.placement.as_ref().map(|p| format!(" | {}", p.label)).unwrap_or_default(), c.transcript)
    }).collect();
    let (overview, items) = if lines.is_empty() { Default::default() } else {
        match p.ai.summarize(&lines.join("\n")).await {
            Ok(told) => told,
            Err(e) => {
                p.discord.summary("", &[], false).await;
                return Err(e);
            }
        }
    };
    let shown: Vec<_> = items.iter().map(|i| {
        let call = i.call_id.and_then(|id| calls.iter().find(|c| c.id == id));
        json!({ "priority": i.priority, "title": i.title, "detail": i.detail, "at": call.map(|c| c.started_at), "callId": call.map(|c| c.id), "incidentId": call.and_then(|c| c.incident_id) })
    }).collect();
    *app.summary.lock().unwrap_or_else(|e| e.into_inner()) = Some(json!({ "at": now_ms(), "ai": true, "overview": overview, "items": shown }));
    let notes: Vec<_> = items.into_iter().map(|i| sm_discord::Note { priority: i.priority, title: i.title, detail: i.detail, call_id: i.call_id }).collect();
    p.discord.summary(&overview, &notes, !notes.is_empty()).await;
    Ok(())
}

/// Looks for a new version now and then, and installs it at night if that's wanted.
async fn update(app: &App) -> Result<()> {
    let cfg = app.cfg.get();
    let view = app.updates.view();
    let due = view.checked_at.is_none_or(|at| now_ms() - at > 12 * HOUR_MS);
    if app.demo || !cfg.updates.check {
        return Ok(());
    }
    let view = if due {
        let v = app.updates.check(cfg.updates.channel == "beta").await?;
        app.bus.send(Event::StatusChanged);
        v
    } else { view };
    let night = (3..5).contains(&crate::clock::hour(&cfg.site.timezone, now_ms()));
    if cfg.updates.automatic && view.available && view.can_install && night {
        let busy: bool = app.db.read_async(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM incidents WHERE closed_at IS NULL AND priority IN ('p1','p2'))", [], |r| r.get(0))?)).await?;
        if !busy {
            sm_server::update::install_and_restart(app).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::db;

    #[tokio::test]
    async fn old_calls_go_with_their_audio_and_starred_stay() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (sm_core::ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        let (files, now) = (Store::of(&cfg, &db), now_ms());
        for (i, (age, starred)) in [(40, false), (40, true), (1, false)].into_iter().enumerate() {
            let rel = format!("{i}/a.wav");
            files.save(&rel, b"x").unwrap();
            db.write(|tx| {
                let s = db::system_id(tx, "s", "", Default::default())?;
                Ok(tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,audio_path,audio_bytes,starred) VALUES(?1,1,?2,?2,'demo','done',?3,1,?4)", rusqlite::params![s, now - age * DAY_MS, rel, starred])?)
            }).unwrap();
        }
        let left = |sql: &'static str| db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).unwrap();
        clean(&db, &files, 0, now).await.unwrap();
        assert_eq!((left("SELECT COUNT(audio_path) FROM calls"), left("SELECT COUNT(*) FROM calls")), (2, 3));
        assert!(!dir.path().join("audio/0").exists() && dir.path().join("audio/1/a.wav").exists());
        cfg.update(|c| c.storage.calls_days = 30).unwrap();
        clean(&db, &files, 30, now).await.unwrap();
        assert_eq!(left("SELECT COUNT(*) FROM calls"), 2);
    }

    #[test]
    fn silence_is_measured_against_the_last_week() {
        let dir = tempfile::tempdir().unwrap();
        let (db, now) = (Db::open(&dir.path().join("t.db")).unwrap(), 2_000_000_000_000);
        let add = |ago_min: &[i64]| db.write(|tx| {
            let s = db::system_id(tx, "s", "", Default::default())?;
            for a in ago_min {
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status) VALUES(?1,1,?2,?2,'demo','done')", rusqlite::params![s, now - a * 60_000])?;
            }
            Ok(())
        }).unwrap();
        let odd = || db.read(|c| odd_silence(c, now)).unwrap();
        add(&(10..100).collect::<Vec<_>>());
        assert_eq!(odd(), None, "too little to know what's usual");
        add(&(200..400).collect::<Vec<_>>());
        // The longest pause was 101 minutes, so half as much again is odd.
        assert_eq!(odd(), Some((now - 10 * 60_000, 101 * 90_000)));
        add(&(3000..3100).collect::<Vec<_>>());
        assert_eq!(odd().unwrap().1, 6 * HOUR_MS, "an outage doesn't stretch it for good");
    }

    #[test]
    fn a_missing_backup_folder_still_leaves_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        let (nas, own) = (dir.path().join("nas"), dir.path().join("backups"));
        std::fs::write(&nas, "not a folder").unwrap();
        let count = |d: &Path| moving::backups(d).len();
        backup_somewhere(&cfg, &db, &nas, &own, 2).unwrap();
        backup_somewhere(&cfg, &db, &nas, &own, 2).unwrap();
        assert_eq!(count(&own), 1);
        std::fs::remove_file(&nas).unwrap();
        std::fs::remove_dir_all(&own).unwrap();
        backup_somewhere(&cfg, &db, &nas, &own, 2).unwrap();
        assert_eq!((count(&nas), count(&own)), (1, 0));
    }

    #[test]
    fn one_backup_a_day() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        let to = dir.path().join("backups");
        backup(&cfg, &db, &to, 2).unwrap();
        backup(&cfg, &db, &to, 2).unwrap();
        assert_eq!(moving::backups(&to).len(), 1);
        assert!(moving::backups(&to)[0].extension().is_some_and(|e| e == "zip"));
    }
}
