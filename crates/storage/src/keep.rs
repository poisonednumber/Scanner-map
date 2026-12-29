//! How long audio stays. The same rules for every place; starred calls keep theirs whatever happens.

use crate::gone::Gone;
use crate::{Store, folder, lock};
use anyhow::Result;
use rusqlite::{params, params_from_iter, types::Value};
use sm_core::config::Storage;
use std::path::PathBuf;

/// The call is being read: hands off its audio.
pub(crate) const BUSY: &str = "status IN ('received','transcribing','analyzing')";
const DAY_MS: i64 = 86_400_000;
/// Rows per transaction, so uploads never wait long behind a clean-up.
const BATCH: usize = 500;
/// A computer without free disk space stops working, and the database with it.
pub(crate) const FLOOR: u64 = 2 << 30;
/// Room is made a little before that.
const MARGIN: u64 = 256 << 20;
/// Files on the list of what's to be deleted; it's written anew each time.
const WAITING_MAX: usize = 5000;
/// Audio waiting for a place that's away takes no more than this.
const PARKED_MAX: i64 = 20 << 30;

/// (condition on calls `c` and talkgroups `t`, values): the days are over for this call.
fn too_old(s: &Storage, now: i64) -> Option<(String, Vec<Value>)> {
    let days = |d: u32| i64::from(d);
    let shortest = s.keep_rules.iter().map(|r| r.audio_days).chain([s.audio_days]).filter(|d| *d > 0).min()?;
    let mut args: Vec<Value> = vec![(now - days(shortest) * DAY_MS).into()];
    let mut whens = String::new();
    for r in &s.keep_rules {
        let mut fits = vec!["1".to_string()];
        if !r.service.is_empty() {
            fits.push("COALESCE(t.service,'other')=?".into());
            args.push(r.service.clone().into());
        }
        if !r.talkgroups.is_empty() {
            fits.push(format!("c.system_id||':'||c.tgid IN ({})", vec!["?"; r.talkgroups.len()].join(",")));
            args.extend(r.talkgroups.iter().map(|t| Value::from(t.trim().to_string())));
        }
        whens += &format!(" WHEN {} THEN {}", fits.join(" AND "), r.audio_days);
    }
    let kept = if whens.is_empty() { s.audio_days.to_string() } else { format!("CASE{whens} ELSE {} END", s.audio_days) };
    let incident = if s.keep_incident_audio { " AND c.incident_id IS NULL" } else { "" };
    args.push(now.into());
    // The first condition uses the index on time. 0 days is forever: it makes the sum NULL, which is never true.
    Some((format!("c.started_at<?{incident} AND c.started_at+NULLIF({kept},0)*{DAY_MS}<?"), args))
}

impl Store {
    /// Applies the rules now: old calls, old audio, the size limit, and deleted calls that can't come back any more.
    pub async fn clean(&self, now: i64) -> Result<()> {
        loop {
            // Others get their turn between batches.
            let _one = self.work.lock().await;
            let me = self.clone();
            let more = tokio::task::spawn_blocking(move || me.apply(now)).await??;
            self.sweep().await?;
            if !more {
                return Ok(());
            }
            if self.gone.len() > WAITING_MAX {
                tracing::warn!("{} old recordings can't be deleted now, because their place doesn't answer; the clean-up goes on later", self.gone.len());
                return Ok(());
            }
        }
    }
    /// One batch of each kind; true when there may be more.
    fn apply(&self, now: i64) -> Result<bool> {
        let s = self.settings();
        let mut more = self.empty_trash(now - DAY_MS)? == BATCH;
        if s.calls_days > 0 {
            more |= self.drop_calls(now - i64::from(s.calls_days) * DAY_MS)? == BATCH;
        }
        if let Some((filter, args)) = too_old(&s, now) {
            more |= self.drop_audio(&filter, &args, i64::MAX)?.0 == BATCH;
        }
        if s.max_audio_gb > 0 {
            // What was just deleted goes for good within a day; live calls don't pay for it.
            let over = self.live_bytes()? - (i64::from(s.max_audio_gb) << 30);
            more |= self.drop_oldest("1", over)?;
        }
        Ok(more)
    }
    fn live_bytes(&self) -> Result<i64> {
        self.db.read(|c| Ok(c.query_row("SELECT COALESCE(SUM(audio_bytes),0) FROM calls WHERE audio_path IS NOT NULL AND audio_place<>'borrowed'", [], |r| r.get(0))?))
    }

    /// A batch of the oldest, no more than this many bytes; audio of incidents only when there's nothing else.
    /// True when that wasn't enough and there's more.
    fn drop_oldest(&self, filter: &str, mut bytes: i64) -> Result<bool> {
        for which in ["c.incident_id IS NULL", "c.incident_id IS NOT NULL"] {
            if bytes <= 0 {
                break;
            }
            let (n, freed) = self.drop_audio(&format!("{which} AND {filter}"), &[], bytes)?;
            bytes -= freed;
            if n == BATCH {
                return Ok(bytes > 0);
            }
        }
        Ok(false)
    }
    /// One batch, at most until `enough` bytes. (calls, bytes)
    fn drop_audio(&self, filter: &str, args: &[Value], enough: i64) -> Result<(usize, i64)> {
        self.db.write(|tx| {
            let mut list: Vec<(i64, String, String, i64)> = tx.prepare(&format!("SELECT c.id,c.audio_path,c.audio_place,COALESCE(c.audio_bytes,0) FROM calls c LEFT JOIN talkgroups t ON t.system_id=c.system_id AND t.tgid=c.tgid
                WHERE c.audio_path IS NOT NULL AND c.audio_place<>'borrowed' AND c.starred=0 AND NOT c.{BUSY} AND {filter} ORDER BY c.started_at LIMIT {BATCH}"))?
                .query_map(params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
            let mut freed = 0;
            list.retain(|(.., n)| { let take = freed < enough; if take { freed += n; } take });
            self.forget_audio(tx, list.iter().map(|(id, path, place, _)| (*id, path.clone(), place.clone())).collect())?;
            Ok((list.len(), freed))
        })
    }
    /// On the list first: if the transaction fails, the list finds the files still in use and leaves them.
    fn forget_audio(&self, tx: &rusqlite::Transaction, list: Vec<(i64, String, String)>) -> Result<()> {
        let mut q = tx.prepare_cached("UPDATE calls SET audio_path=NULL,audio_bytes=NULL,audio_place='local' WHERE id=?1")?;
        for (id, ..) in &list {
            q.execute([id])?;
        }
        self.gone.add(list.into_iter().map(|(_, path, place)| Gone::now(path, place)).collect())
    }
    fn drop_calls(&self, before: i64) -> Result<usize> {
        self.db.write(|tx| {
            let list: Vec<(i64, Option<String>, String)> = tx.prepare_cached(&format!("SELECT id,audio_path,audio_place FROM calls WHERE starred=0 AND NOT {BUSY} AND started_at<?1 ORDER BY started_at LIMIT {BATCH}"))?
                .query_map([before], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            for (id, ..) in &list {
                tx.execute("DELETE FROM calls WHERE id=?1", params![id])?;
            }
            let n = list.len();
            self.gone.add(list.into_iter().filter_map(|(_, path, place)| Some(Gone::now(path?, place))).collect())?;
            Ok(n)
        })
    }
    /// Deleted calls stay a day so they can be brought back.
    fn empty_trash(&self, before: i64) -> Result<usize> {
        self.db.write(|tx| {
            let list: Vec<(i64, Option<String>, Option<String>)> = tx.prepare_cached(&format!("SELECT call_id,json_extract(call,'$.audio_path'),json_extract(call,'$.audio_place') FROM trash WHERE at<?1 LIMIT {BATCH}"))?
                .query_map([before], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            for (id, ..) in &list {
                tx.execute("DELETE FROM trash WHERE call_id=?1", [id])?;
            }
            let n = list.len();
            self.gone.add(list.into_iter().filter_map(|(_, path, place)| Some(Gone::now(path?, place.unwrap_or_else(|| "both".into())))).collect())?;
            Ok(n)
        })
    }

    /// Keeps the disks from filling up, also between the hourly clean-ups.
    pub(crate) async fn make_room(&self) -> Result<()> {
        let _one = self.work.lock().await;
        let me = self.clone();
        tokio::task::spawn_blocking(move || {
            let parked: i64 = me.db.read(|c| Ok(c.query_row("SELECT COALESCE(SUM(audio_bytes),0) FROM calls WHERE audio_place='parked' AND audio_path IS NOT NULL", [], |r| r.get(0))?))?;
            me.drop_oldest("c.audio_place='parked'", parked - PARKED_MAX).map(drop)
        }).await??;
        self.sweep().await?;
        let other = self.wanted().folder.filter(|f| *f != self.inbox);
        for root in std::iter::once(self.inbox.clone()).chain(other) {
            let me = self.clone();
            tokio::task::spawn_blocking(move || me.free_disk(root)).await??;
            self.sweep().await?;
        }
        Ok(())
    }
    /// Frees no more than what's missing, so a disk filled by something else doesn't cost every recording at once.
    fn free_disk(&self, root: PathBuf) -> Result<()> {
        let Some(free) = self.free(&root).filter(|f| *f < FLOOR + MARGIN) else { return Ok(()) };
        let mut need = (FLOOR + MARGIN - free) as i64;
        tracing::warn!("Only {} MB are free for {}; the oldest audio goes", free >> 20, root.display());
        for which in ["IS NULL", "IS NOT NULL"] {
            let mut last = (0, 0);
            while need > 0 {
                let list: Vec<(i64, i64, String, String)> = self.db.read(|c| Ok(c.prepare_cached(&format!("SELECT id,started_at,audio_path,audio_place FROM calls WHERE audio_path IS NOT NULL AND audio_place NOT IN ('remote','borrowed') AND starred=0
                    AND NOT {BUSY} AND incident_id {which} AND (started_at,id)>(?1,?2) ORDER BY started_at,id LIMIT {BATCH}"))?.query_map([last.0, last.1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?))?;
                let Some(end) = list.last() else { break };
                last = (end.1, end.0);
                let (mut gone, mut only_here) = (vec![], vec![]);
                for (id, _, path, place) in list {
                    if need <= 0 {
                        break;
                    }
                    let Ok((file, size)) = folder::find(&root, &path) else { continue };
                    if folder::has_other_names(&file) {
                        continue;
                    }
                    need -= size as i64;
                    if place == "both" { only_here.push((id, path)) } else { gone.push((id, path, place)) }
                }
                self.db.write(|tx| {
                    // The copy in the bucket stays.
                    for (id, _) in &only_here {
                        tx.execute("UPDATE calls SET audio_place='remote' WHERE id=?1", [id])?;
                    }
                    self.forget_audio(tx, gone)
                })?;
                only_here.iter().try_for_each(|(_, path)| folder::delete(&root, path))?;
            }
        }
        lock(&self.cache).clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{ConfigStore, Db, SourceKind, db, now_ms};

    #[tokio::test]
    async fn a_full_disk_costs_the_oldest_audio_and_no_more_than_needed() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        cfg.update(|c| c.storage.max_audio_gb = 0).unwrap();
        let store = Store::of(&cfg, &db);
        let mega = vec![0_u8; 1 << 20];
        for i in 1..=6_i64 {
            let rel = format!("2026/01/01/{i}-1-1-0000.wav");
            store.save(&rel, &mega).unwrap();
            db.write(|tx| {
                let s = db::system_id(tx, "s", "", SourceKind::Demo)?;
                tx.execute("INSERT OR IGNORE INTO incidents(id,opened_at,updated_at,incident_type) VALUES(1,1,1,'Fire')", [])?;
                Ok(tx.execute("INSERT INTO calls(id,system_id,tgid,started_at,received_at,kind,status,audio_path,audio_bytes,audio_place,starred,incident_id) VALUES(?1,?2,1,?1,1,'demo',?6,?3,1048576,?7,?4,?5)",
                    params![i, s, rel, i == 1, (i == 2).then_some(1), if i == 3 { "transcribing" } else { "done" }, if i == 5 { "both" } else { "local" }])?)
            }).unwrap();
        }
        let left = || db.read(|c| Ok(c.prepare("SELECT id||audio_place FROM calls WHERE audio_path IS NOT NULL ORDER BY id")?.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?)).unwrap().join(" ");
        *lock(&store.pretend_free) = Some(FLOOR + MARGIN - (2 << 20));
        store.make_room().await.unwrap();
        assert_eq!(left(), "1local 2local 3local 5remote 6local", "4 went, 5 has a copy in the bucket");
        *lock(&store.pretend_free) = Some(0);
        store.make_room().await.unwrap();
        assert_eq!(left(), "1local 3local 5remote", "never starred ones, nor one that's being read");
        assert!(now_ms() > 0 && store.inbox.join("2026/01/01/1-1-1-0000.wav").exists());
        // The size limit counts everything, whatever the disk says.
        assert!(!store.drop_oldest("1", store.live_bytes().unwrap() - (1 << 20)).unwrap());
        assert_eq!(left(), "1local 3local");
        // While 2.0 still has the same file, deleting ours would lose a recording and free nothing.
        db.write(|tx| Ok(tx.execute("UPDATE calls SET status='done' WHERE id=3", [])?)).unwrap();
        let theirs = dir.path().join("2.0.wav");
        std::fs::hard_link(store.inbox.join("2026/01/01/3-1-1-0000.wav"), &theirs).unwrap();
        store.make_room().await.unwrap();
        assert_eq!(left(), "1local 3local");
        std::fs::remove_file(&theirs).unwrap();
        store.make_room().await.unwrap();
        assert_eq!(left(), "1local");
    }

    /// cargo test --release -p sm-storage --lib -- --ignored --nocapture large
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "takes a while"]
    async fn measures_a_large_database() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, db) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        let (store, now) = (Store::of(&cfg, &db), now_ms());
        db.write(|tx| {
            let s = db::system_id(tx, "s", "", SourceKind::Demo)?;
            let mut q = tx.prepare("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,transcript,audio_path,audio_bytes) VALUES(?1,?2,?3,?3,'demo','done','Engine 5 on scene',?4,40000)")?;
            for i in 0..500_000_i64 {
                let at = now - i * 10_000;
                q.execute(params![s, i % 200, at, (i < 270_000).then(|| format!("2026/01/{:02}/{at}-1-1-0000.mp3", i / 10_000))])?;
            }
            Ok(())
        }).unwrap();
        // The last 20,000 of these are too old, and have files.
        for i in 250_000..270_000_i64 {
            store.save(&format!("2026/01/{:02}/{}-1-1-0000.mp3", i / 10_000, now - i * 10_000), b"x").unwrap();
        }
        cfg.update(|c| c.storage = Storage { audio_days: 29, keep_rules: vec![sm_core::config::KeepRule { service: "fire".into(), audio_days: 60, ..Default::default() }], ..Default::default() }).unwrap();
        let timed = |what: &str, start: std::time::Instant| println!("{what}: {} ms", start.elapsed().as_millis());
        let start = std::time::Instant::now();
        store.clean(now).await.unwrap();
        timed("cleaning up", start);
        let left: i64 = db.read(|c| Ok(c.query_row("SELECT COUNT(audio_path) FROM calls", [], |r| r.get(0))?)).unwrap();
        assert_eq!((left, store.gone.len()), (29 * 8640 + 1, 0));
        let start = std::time::Instant::now();
        store.clean(now).await.unwrap();
        timed("nothing to clean up", start);
        let start = std::time::Instant::now();
        store.usage(now).await.unwrap();
        timed("usage", start);
        let start = std::time::Instant::now();
        store.bring_parked().await.unwrap();
        timed("looking for parked audio", start);
        cfg.update(|c| c.storage.archive.enabled = true).unwrap();
        let start = std::time::Instant::now();
        crate::archive::Archive::new(store.clone()).write_due(now).await.unwrap();
        timed("all transcript files, 500,000 calls", start);
    }
}
