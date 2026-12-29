//! Recordings on their way between folders and a bucket, with outages.

use futures_util::TryStreamExt;
use rusqlite::params;
use sm_core::config::{Archive, KeepRule, S3, Storage};
use sm_core::{Bus, ConfigStore, Db, Event, SourceKind, db, now_ms};
use sm_storage::testing::{BUCKET, FakeS3};
use sm_storage::{Store, Trouble};
use std::path::Path;
use std::time::Duration;

const DAY: i64 = 86_400_000;

struct Home {
    dir: tempfile::TempDir,
    cfg: ConfigStore,
    db: Db,
    store: Store,
}
impl Home {
    fn new(s: Storage) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cfg = ConfigStore::open(dir.path()).unwrap();
        cfg.update(|c| c.storage = s).unwrap();
        let db = Db::open(&dir.path().join("t.db")).unwrap();
        db.write(|tx| db::system_id(tx, "s", "County", SourceKind::Demo)).unwrap();
        let store = Store::of(&cfg, &db);
        Self { dir, cfg, db, store }
    }
    fn set(&self, f: impl FnOnce(&mut Storage)) {
        self.cfg.update(|c| f(&mut c.storage)).unwrap();
    }
    /// A finished call with audio, `age` days old.
    fn call(&self, tg: i64, age: i64, data: &[u8]) -> (i64, String) {
        let at = now_ms() - age * DAY;
        let rel = format!("{}/{at}-1-{tg}-{:04x}.wav", sm_core::clock::utc(at, "%Y/%m/%d"), rand::random::<u16>());
        let place = self.store.save(&rel, data).unwrap();
        let id = self.db.write(|tx| {
            tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,duration_ms,transcript,audio_path,audio_mime,audio_bytes,audio_place) VALUES(1,?1,?2,?2,'demo','done',5000,'Engine 5 on scene',?3,'audio/wav',?4,?5)",
                params![tg, at, rel, data.len() as i64, place])?;
            Ok(tx.last_insert_rowid())
        }).unwrap();
        (id, rel)
    }
    fn sql(&self, sql: &str) {
        self.db.write(|tx| Ok(tx.execute_batch(sql)?)).unwrap();
    }
    fn count(&self, sql: &str) -> i64 {
        self.db.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
    }
    fn place(&self, id: i64) -> String {
        self.db.read(|c| Ok(c.query_row("SELECT audio_place||CASE WHEN audio_path IS NULL THEN ' none' ELSE '' END FROM calls WHERE id=?1", [id], |r| r.get(0))?)).unwrap()
    }
    fn here(&self, rel: &str) -> bool {
        self.dir.path().join("audio").join(rel).exists()
    }
    async fn until(&self, what: &str, f: impl Fn(&Self) -> bool) {
        for _ in 0..1200 {
            if f(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{what} never happened");
    }
    async fn moved(&self) {
        let bus = Bus::default();
        let mut events = bus.subscribe();
        self.store.start_move(bus.clone()).await.unwrap();
        // A second one is refused, unless the first was over by then; so wait for as many ends as there were moves.
        let moves = if self.store.start_move(bus.clone()).await.is_ok() { 2 } else { 1 };
        for _ in 0..moves {
            let end = async { loop { if let Event::Progress { done: true, error, .. } = events.recv().await.unwrap() { return error; } } };
            assert_eq!(tokio::time::timeout(Duration::from_secs(60), end).await.unwrap(), None);
        }
    }
}
fn s3(f: &FakeS3, place: &str) -> Storage {
    Storage { place: place.into(), s3: f.settings(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_waits_here_while_s3_is_down_and_goes_there_when_it_returns() {
    let mut s = FakeS3::start();
    let h = Home::new(s3(&s, "s3"));
    s.stop();
    let (id, rel) = h.call(1, 0, b"0123456789");
    let run = tokio::spawn(h.store.clone().run(Bus::default()));
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!((h.place(id), h.here(&rel)), ("parked".into(), true));
    assert_eq!(&h.store.read(&rel, "parked").await.unwrap()[..], b"0123456789", "it plays meanwhile");
    s.restart();
    h.until("the upload", |h| h.place(id) == "remote" && !h.here(&rel)).await;
    assert_eq!(s.keys(), [format!("radio/{rel}")]);

    let a = h.store.open(&rel, "remote").await.unwrap();
    let part: Vec<u8> = a.stream(2, 3).await.unwrap().try_collect::<Vec<_>>().await.unwrap().concat();
    assert_eq!((a.size(), &part[..]), (10, &b"234"[..]));

    // A deleted call's audio goes from the bucket as well, even if that has to wait.
    s.stop();
    h.sql("DELETE FROM calls");
    h.store.delete(&rel, "remote").unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    s.restart();
    assert_eq!(s.keys().len(), 1);
    run.abort();
    let _ = run.await;
    // The list survives a restart, and so does nothing else.
    let Home { dir, cfg, db, store } = h;
    drop(store);
    let again = Store::of(&cfg, &db);
    again.clean(now_ms()).await.unwrap();
    assert!(s.keys().is_empty(), "{:?}", s.keys());
    drop(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn being_away_is_not_the_same_as_being_gone() {
    let mut s = FakeS3::start();
    let h = Home::new(s3(&s, "s3"));
    let big = vec![7_u8; 9 << 20];
    let (id, rel) = h.call(1, 0, &big);
    h.moved().await;
    assert_eq!(h.place(id), "remote");
    let a = h.store.open(&rel, "remote").await.unwrap();
    assert_eq!(a.stream(8 << 20, 1 << 20).await.unwrap().try_collect::<Vec<_>>().await.unwrap().concat().len(), 1 << 20, "too large for the memory, so read in parts");
    assert!(matches!(h.store.open("2026/01/01/1-1-1-0000.wav", "remote").await, Err(Trouble::Missing)));
    s.stop();
    assert!(matches!(h.store.open(&rel, "remote").await, Err(Trouble::Away(_))));
    // Moving waits instead of taking it for lost.
    h.set(|s| s.place = "local".into());
    h.store.start_move(Bus::default()).await.unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(h.place(id), "remote");
    s.restart();
    h.until("the way back", |h| h.place(id) == "local" && h.here(&rel)).await;
    assert_eq!(std::fs::read(h.dir.path().join("audio").join(&rel)).unwrap(), big);
    h.until("the bucket is empty", |_| s.keys().is_empty()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_goes_through_every_kind_of_place() {
    let s = FakeS3::start();
    let h = Home::new(Storage::default());
    let calls: Vec<_> = (0..150).map(|i| h.call(i + 1, i % 20, format!("audio {i}").as_bytes())).collect();
    // As an earlier version left it: only the default place.
    assert_eq!(h.count("SELECT COUNT(*) FROM calls WHERE audio_place='local'"), 150);
    let (one, two) = (h.dir.path().join("nas one"), h.dir.path().join("nas two"));
    let all_play = async |note: &str| for (i, (id, rel)) in calls.iter().enumerate() {
        assert_eq!(h.store.read(rel, &h.place(*id)).await.unwrap(), format!("audio {i}"), "{note}");
    };
    let files = |p: &Path| walk(p);
    h.set(|s| s.audio_folder = one.to_string_lossy().into());
    all_play("before the move, from the old place").await;
    h.moved().await;
    assert_eq!((files(&one), files(&h.dir.path().join("audio"))), (150, 0));
    h.set(|x| { x.audio_folder = two.to_string_lossy().into(); x.place = "both".into(); x.s3 = s.settings(); });
    all_play("a second folder").await;
    h.moved().await;
    assert_eq!((files(&one), files(&two), s.keys().len(), h.count("SELECT COUNT(*) FROM calls WHERE audio_place='both'")), (0, 150, 150, 150));
    // Another bucket path with the same service: the old one is read until the move is done.
    h.set(|x| { x.place = "s3".into(); x.s3.prefix = "elsewhere".into(); });
    h.moved().await;
    assert_eq!((files(&two), h.count("SELECT COUNT(*) FROM calls WHERE audio_place='remote'")), (0, 150));
    assert!(s.keys().iter().all(|k| k.starts_with("elsewhere/")) && s.keys().len() == 150);
    all_play("only in the bucket").await;
    h.set(|x| *x = Storage::default());
    h.moved().await;
    assert_eq!((files(&h.dir.path().join("audio")), s.keys().len()), (150, 0));
    all_play("home again").await;
}
#[tokio::test(flavor = "multi_thread")]
async fn another_name_for_the_same_place_deletes_nothing() {
    let h = Home::new(Storage::default());
    let old: Vec<_> = (0..5).map(|i| h.call(i + 1, 1, b"only copy")).collect();
    let same = h.dir.path().join("backups").join("..").join("audio");
    std::fs::create_dir_all(h.dir.path().join("backups")).unwrap();
    h.set(|s| s.audio_folder = same.to_string_lossy().into());
    // New calls take this way by themselves, old ones when asked.
    tokio::spawn(h.store.clone().run(Bus::default()));
    let new = h.call(9, 0, b"only copy");
    h.until("settling the new call", |h| h.place(new.0) == "local").await;
    h.moved().await;
    for (id, rel) in old.iter().chain([&new]) {
        assert_eq!(h.store.read(rel, &h.place(*id)).await.unwrap(), "only copy");
    }
    assert_eq!(walk(&h.dir.path().join("audio")), 6, "and the probes are gone");

    let s = FakeS3::start();
    h.set(|x| *x = s3(&s, "s3"));
    h.moved().await;
    assert_eq!(s.keys().len(), 6);
    h.set(|x| x.s3.endpoint = x.s3.endpoint.replace("127.0.0.1", "localhost"));
    h.moved().await;
    assert_eq!(s.keys().len(), 6, "another address of the same bucket");
}
/// Recordings below a folder.
fn walk(p: &Path) -> usize {
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { usize::from(sm_storage::is_safe(&e.file_name().to_string_lossy())) }).sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_move_goes_on_after_a_restart_and_after_new_settings() {
    let mut s = FakeS3::start();
    let h = Home::new(Storage::default());
    let calls: Vec<_> = (0..100).map(|i| h.call(i + 1, 1, b"abc")).collect();
    h.set(|x| *x = s3(&s, "s3"));
    s.stop();
    h.store.start_move(Bus::default()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(h.dir.path().join("storage-move.json").exists());
    let u = h.store.usage(now_ms()).await.unwrap();
    assert_eq!(u.job.map(|j| j.total), Some(100));
    s.restart();
    h.until("the move", |h| !h.dir.path().join("storage-move.json").exists()).await;
    assert_eq!((s.keys().len(), h.count("SELECT COUNT(*) FROM calls WHERE audio_place='remote'")), (100, 100));
    // As if it had stopped half-way: done again without harm.
    std::fs::write(h.dir.path().join("storage-move.json"), format!("{{\"last\":{},\"upTo\":100,\"done\":50,\"total\":100,\"missing\":0,\"left\":0,\"to\":\"other\"}}", calls[49].0)).unwrap();
    h.set(|x| x.place = "both".into());
    let Home { dir, cfg, db, store } = h;
    drop(store);
    let store = loop {
        // The first move's task may still hold the old one.
        let s = Store::of(&cfg, &db);
        if s.usage(now_ms()).await.unwrap().job.is_some() { break s; }
        drop(s);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let run = tokio::spawn(store.clone().run(Bus::default()));
    let h = Home { dir, cfg, db, store };
    h.until("the second move", |h| h.count("SELECT COUNT(*) FROM calls WHERE audio_place='both'") == 100).await;
    assert!(calls.iter().all(|(_, rel)| h.here(rel)));
    run.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_is_away_only_delays() {
    let h = Home::new(Storage::default());
    let nas = h.dir.path().join("nas");
    h.set(|s| s.audio_folder = nas.to_string_lossy().into());
    h.store.test(&h.cfg.get().storage).await.unwrap();
    let away = h.dir.path().join("unplugged");
    std::fs::rename(&nas, &away).unwrap();
    // What Linux shows when nothing is mounted.
    std::fs::create_dir(&nas).unwrap();
    let (id, rel) = h.call(1, 0, b"abc");
    let run = tokio::spawn(h.store.clone().run(Bus::default()));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!((h.place(id), h.here(&rel), std::fs::read_dir(&nas).unwrap().count()), ("parked".into(), true, 0), "nothing is written under a missing disk");
    std::fs::remove_dir(&nas).unwrap();
    std::fs::rename(&away, &nas).unwrap();
    h.until("the copy", |h| h.place(id) == "local" && !h.here(&rel) && nas.join(&rel).exists()).await;
    run.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_in_work_keep_their_audio_here() {
    let s = FakeS3::start();
    let h = Home::new(Storage { audio_format: "original".into(), compress_after_days: 1, audio_days: 1, ..s3(&s, "s3") });
    let (id, rel) = h.call(1, 5, &wav(5));
    h.sql("UPDATE calls SET status='transcribing'");
    let run = tokio::spawn(h.store.clone().run(Bus::default()));
    h.store.clean(now_ms()).await.unwrap();
    assert_eq!(h.store.compress(now_ms()).await.unwrap().0, 0);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(h.place(id) == "parked" && h.here(&rel) && s.keys().is_empty());
    run.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_decide_how_long_audio_stays() {
    let s = FakeS3::start();
    let rule = |service: &str, tgs: &[&str], audio_days| KeepRule { service: service.into(), talkgroups: tgs.iter().map(|t| (*t).to_string()).collect(), audio_days };
    let h = Home::new(Storage { audio_days: 10, keep_rules: vec![rule("", &["1:7"], 0), rule("fire", &[], 40), rule("", &["1:9", "1:8"], 2)], ..s3(&s, "s3") });
    h.sql("INSERT INTO talkgroups(system_id,tgid,service) VALUES(1,5,'fire'),(1,7,'fire'),(1,1,'police')");
    h.sql("INSERT INTO incidents(id,opened_at,updated_at,incident_type) VALUES(1,1,1,'Fire')");
    let calls = [(1, 9, true), (1, 11, false), (5, 39, true), (5, 41, false), (7, 400, true), (8, 1, true), (8, 3, false), (1, 50, true), (1, 60, true)].map(|(tg, age, stays)| (h.call(tg, age, b"abc"), stays));
    h.sql(&format!("UPDATE calls SET starred=1 WHERE id={}", calls[7].0.0));
    h.sql(&format!("UPDATE calls SET incident_id=1 WHERE id={}", calls[8].0.0));
    h.moved().await;
    h.store.clean(now_ms()).await.unwrap();
    for ((id, rel), stays) in &calls {
        assert_eq!((h.place(*id) == "remote", s.keys().contains(&format!("radio/{rel}"))), (*stays, *stays), "{rel}");
    }
    // Old calls go altogether, but not starred ones.
    h.set(|s| s.calls_days = 45);
    h.store.clean(now_ms()).await.unwrap();
    assert_eq!(h.count("SELECT COUNT(*) FROM calls WHERE started_at<strftime('%s','now')*1000-45*86400000.0"), 1);
}

/// The older program may still be running on the same bucket. Whatever happens here, its files stay.
#[tokio::test(flavor = "multi_thread")]
async fn borrowed_recordings_are_played_and_never_touched() {
    let (theirs, ours) = (FakeS3::start(), FakeS3::start());
    let h = Home::new(Storage { audio_days: 1, max_audio_gb: 1, old_s3: S3 { prefix: String::new(), ..theirs.settings() }, ..s3(&ours, "s3") });
    let keys: Vec<String> = (0..4).map(|i| format!("2026/09/20/14/20260920_14000{i}_txwarn_Disp_TO_711_FROM_7.m4a")).collect();
    for (i, k) in keys.iter().enumerate() {
        theirs.objects.lock().unwrap().insert(k.clone(), bytes::Bytes::from_static(b"old audio"));
        h.sql(&format!("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,duration_ms,audio_path,audio_mime,audio_bytes,audio_place) VALUES(1,711,{0},{0},'other','done',5000,'{k}','audio/mp4',2000000000,'borrowed')", now_ms() - (90 + i as i64) * DAY));
    }
    let (_, own) = h.call(1, 0, &wav(1));
    assert_eq!(&h.store.read(&keys[0], "borrowed").await.unwrap()[..], b"old audio");
    // Too old, too much, moved elsewhere, made smaller.
    h.store.clean(now_ms()).await.unwrap();
    h.moved().await;
    h.store.compress(now_ms()).await.unwrap();
    h.store.clean(now_ms()).await.unwrap();
    assert_eq!(h.count("SELECT COUNT(*) FROM calls WHERE audio_place='borrowed' AND audio_path IS NOT NULL"), 4);
    // One deleted by hand, the rest because calls themselves only stay so long.
    h.store.delete(&keys[0], "borrowed").unwrap();
    h.set(|s| s.calls_days = 30);
    h.store.clean(now_ms()).await.unwrap();
    assert_eq!(h.count("SELECT COUNT(*) FROM calls"), 1);
    assert_eq!(theirs.keys(), keys);
    assert!(ours.keys().iter().all(|k| k.starts_with("radio/")) && !ours.keys().is_empty(), "{own}");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_calls_keep_their_audio_for_a_day() {
    let h = Home::new(Storage { audio_days: 0, ..Default::default() });
    let (id, rel) = h.call(1, 3, b"abcd");
    let (_, other) = h.call(2, 3, b"abcd");
    let trash = |at: i64| format!("INSERT INTO trash(call_id,batch,at,call,sources) SELECT id,1,{at},json_object('started_at',started_at,'audio_path',audio_path,'audio_place',audio_place,'audio_bytes',audio_bytes),'[]' FROM calls WHERE id={id}; DELETE FROM calls WHERE id={id}");
    h.sql(&trash(now_ms() - DAY + 60_000));
    h.store.delete(&rel, "local").unwrap();
    h.store.clean(now_ms()).await.unwrap();
    let u = h.store.usage(now_ms()).await.unwrap();
    assert!(h.here(&rel) && u.local.files == 2 && u.local.bytes == 8 && u.per_day.iter().map(|d| d.bytes).sum::<i64>() == 8, "{u:?}");
    h.store.clean(now_ms() + 120_000).await.unwrap();
    assert!(!h.here(&rel) && h.here(&other));
    assert_eq!((h.count("SELECT COUNT(*) FROM trash"), h.store.usage(now_ms()).await.unwrap().local.files), (0, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn old_audio_gets_smaller_once() {
    let s = FakeS3::start();
    let h = Home::new(Storage { audio_days: 0, audio_format: "original".into(), compress_after_days: 7, ..s3(&s, "s3") });
    let (old, was) = h.call(1, 8, &wav(5));
    let (young, _) = h.call(1, 6, &wav(5));
    let (broken, _) = h.call(1, 9, &vec![1; 80_000]);
    h.moved().await;
    let (n, saved) = h.store.compress(now_ms()).await.unwrap();
    assert!(n == 1 && saved > 60_000, "{n} {saved}");
    let (rel, mime, bytes): (String, String, i64) = h.db.read(|c| Ok(c.query_row("SELECT audio_path,audio_mime,audio_bytes FROM calls WHERE id=?1", [old], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)).unwrap();
    assert!(rel.ends_with("-small.m4a") && mime == "audio/mp4" && (14_000..17_500).contains(&bytes));
    let play = h.store.read(&rel, &h.place(old)).await.unwrap();
    assert!((sm_audio::decode(&play, &mime).unwrap().duration_ms() - 5000).abs() < 250);
    assert!(h.store.exists(&was, "remote").await.unwrap(), "someone may be listening to it");
    assert_eq!(h.store.compress(now_ms()).await.unwrap().0, 0);
    h.moved().await;
    assert_eq!((h.place(old), h.place(young), h.place(broken)), ("remote".into(), "remote".into(), "remote".into()));
    assert!(s.keys().contains(&format!("radio/{rel}")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_half_finished_compression_leaves_the_call_whole() {
    let h = Home::new(Storage { audio_days: 0, audio_format: "original".into(), compress_after_days: 7, ..Default::default() });
    let (_, rel) = h.call(1, 8, &wav(5));
    // Stopped right after writing the new file: it's on the list, and the row still has the old name.
    let new = rel.replace(".wav", "-small.m4a");
    h.store.save(&new, b"x").unwrap();
    h.store.delete(&new, "both").unwrap();
    h.store.delete(&rel, "local").unwrap();
    h.store.clean(now_ms()).await.unwrap();
    assert!(h.here(&rel) && !h.here(&new));
}

#[tokio::test(flavor = "multi_thread")]
async fn testing_the_settings_says_what_is_wrong() {
    let mut s = FakeS3::start();
    let h = Home::new(Storage::default());
    let good = s3(&s, "s3");
    let said = h.store.test(&good).await.unwrap();
    assert!(said.contains(BUCKET) && s.keys().is_empty(), "{said}");
    let wrong = |f: &dyn Fn(&mut Storage)| { let mut x = good.clone(); f(&mut x); x };
    let fails = async |x: Storage| h.store.test(&x).await.unwrap_err().to_string();
    let no_bucket = fails(wrong(&|x| x.s3.bucket = "nope".into())).await;
    assert!(no_bucket.contains("no bucket called \"nope\""), "{no_bucket}");
    let key = fails(wrong(&|x| x.s3.access_key = "other".into())).await;
    assert!(key.contains("key") && !key.contains("made-up-secret"), "{key}");
    assert!(fails(wrong(&|x| x.s3.bucket = String::new())).await.contains("bucket's name"));
    assert!(fails(wrong(&|x| x.audio_folder = "audio".into())).await.contains("whole path"));
    s.stop();
    let down = fails(good.clone()).await;
    assert!(down.contains("Nothing answered"), "{down}");
}

#[tokio::test(flavor = "multi_thread")]
async fn transcript_files_follow_corrections() {
    let h = Home::new(Storage { archive: Archive { enabled: true, format: "csv".into(), ..Default::default() }, ..Default::default() });
    h.cfg.update(|c| c.site.timezone = "America/Detroit".into()).unwrap();
    let (id, _) = h.call(1, 0, b"a");
    let (old, _) = h.call(1, 40, b"a");
    h.sql(&format!("UPDATE calls SET transcript='=HYPERLINK(\"x\")' WHERE id={id}"));
    let bus = Bus::default();
    let run = tokio::spawn(sm_storage::archive::Archive::new(h.store.clone()).run(bus.clone()));
    let day = |age: i64, ext: &str| h.dir.path().join("transcripts").join(format!("{}.{ext}", sm_core::clock::local("America/Detroit", now_ms() - age * DAY, "%Y-%m-%d")));
    let text = |age: i64, ext: &str| std::fs::read_to_string(day(age, ext)).unwrap_or_default();
    h.until("the first files", |_| text(40, "csv").contains("Engine 5") && text(0, "csv").contains("HYPERLINK")).await;
    assert!(text(0, "csv").contains("\"'=HYPERLINK(\"\"x\"\")\""), "{}", text(0, "csv"));
    // A correction to an old call.
    h.sql(&format!("UPDATE calls SET transcript='Engine 7 on scene' WHERE id={old}"));
    let call = h.db.read(|c| db::call(c, old)).unwrap().unwrap();
    bus.send(Event::CallUpdated(Box::new(call)));
    h.until("the correction", |_| text(40, "csv").contains("Engine 7")).await;
    // By age deleted calls stay in the files; a changed format writes everything again.
    h.set(|s| s.calls_days = 30);
    h.store.clean(now_ms()).await.unwrap();
    h.set(|s| s.archive.format = "jsonl".into());
    h.until("the other format", |_| text(0, "jsonl").contains("\"transcript\":\"=HYPERLINK")).await;
    assert!(text(40, "csv").contains("Engine 7"));
    h.sql(&format!("DELETE FROM calls WHERE id={id}"));
    h.call(1, 0, b"b");
    bus.send(Event::CallRemoved { id });
    h.until("the deletion", |_| !text(0, "jsonl").contains("HYPERLINK") && text(0, "jsonl").contains("Engine 5")).await;

    // A big delete says nothing about single calls, and can be undone.
    let day_id = h.count("SELECT id FROM calls ORDER BY id DESC LIMIT 1");
    h.sql(&format!("INSERT INTO trash(call_id,batch,at,call,sources) SELECT id,1,1,json_object('started_at',started_at),'[]' FROM calls WHERE id={day_id}; UPDATE calls SET transcript='' WHERE id={day_id}"));
    h.until("the big delete", |_| !text(0, "jsonl").contains("Engine 5")).await;
    h.sql(&format!("DELETE FROM trash; UPDATE calls SET transcript='Engine 5 is back' WHERE id={day_id}"));
    h.until("the undo", |_| text(0, "jsonl").contains("is back")).await;
    run.abort();
}

fn wav(seconds: usize) -> Vec<u8> {
    let pcm = sm_audio::Pcm { rate: 8000, samples: (0..8000 * seconds).map(|i| (i as f32 * 0.3 + (i as f32 * 0.002).sin() * 5.0).sin() * 0.4).collect() };
    sm_audio::to_wav(&pcm)
}
