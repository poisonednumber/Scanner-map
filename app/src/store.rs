//! What the pipeline writes to the database.

use anyhow::{Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use sm_core::{Call, Extraction, IncomingCall, Placement, Talkgroup, Transcript, db, now_ms};
use sm_storage::Store;

const DAY_MS: i64 = 86_400_000;
const YEAR_2000_MS: i64 = 946_684_800_000;

/// Refuses what can't be a call and repairs what can.
pub fn tidy(mut c: IncomingCall, now: i64) -> Result<IncomingCall> {
    ensure!(c.tgid > 0, "a call needs a talkgroup");
    ensure!(!c.audio.is_empty() || c.encrypted || c.upstream_transcript.is_some(), "the call has no audio");
    // A recorder with a wrong clock would otherwise put calls in the future for good.
    if !(YEAR_2000_MS..now + DAY_MS).contains(&c.started_at) {
        c.started_at = now;
    }
    if c.system_key.trim().is_empty() {
        c.system_key = "default".into();
    }
    c.sources.truncate(200);
    c.patches.truncate(100);
    for s in &mut c.sources {
        // Radios without a fix send zeros.
        if s.lat.zip(s.lon).is_none_or(|(a, b)| (a.abs() < 0.01 && b.abs() < 0.01) || a.abs() > 90.0 || b.abs() > 180.0) {
            (s.lat, s.lon) = (None, None);
        }
    }
    Ok(c)
}

/// Saves audio, then the call. None when it is stored already.
pub fn insert(db: &db::Db, files: &Store, c: &IncomingCall, duration: i64, window: i64) -> Result<Option<Call>> {
    let system = db.write(|tx| {
        adopt(tx, c)?;
        db::system_id(tx, &c.system_key, &c.system_name, c.kind)
    })?;
    if db.read(|conn| is_duplicate(conn, system, c, duration, window))? {
        return Ok(None);
    }
    let rel = if c.audio.is_empty() { None } else { Some(write_audio(files, system, c)?) };
    let (path, place) = rel.clone().unzip();
    let saved = db.write(|tx| {
        learn_talkgroup(tx, system, c)?;
        tx.execute(
            "INSERT INTO calls(system_id,tgid,started_at,duration_ms,received_at,freq_hz,emergency,encrypted,kind,site,patches,audio_path,audio_mime,audio_bytes,transcript,transcript_raw,speech_engine,audio_place,signal)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            params![system, c.tgid, c.started_at, duration, now_ms(), c.freq_hz, c.emergency || c.sources.iter().any(|s| s.emergency), c.encrypted, c.kind.as_str(), c.site,
                serde_json::to_string(&c.patches)?, path, c.audio_mime, c.audio.len() as i64, c.upstream_transcript.as_deref().unwrap_or_default(), c.upstream_transcript,
                c.upstream_transcript.as_ref().map(|_| "upstream"), place.unwrap_or("local"), c.signal],
        )?;
        let id = tx.last_insert_rowid();
        let mut src = tx.prepare_cached("INSERT INTO call_sources(call_id,seq,system_id,radio_id,pos_ms,alias,lat,lon,emergency,at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)")?;
        let mut radio = tx.prepare_cached("INSERT INTO radios(system_id,radio_id,alias,last_heard_at,call_count) VALUES(?1,?2,?3,?4,1) ON CONFLICT DO UPDATE SET
            alias=CASE WHEN origin='learned' THEN COALESCE(excluded.alias,alias) ELSE alias END, last_heard_at=MAX(COALESCE(last_heard_at,0),excluded.last_heard_at), call_count=call_count+1")?;
        for (i, s) in c.sources.iter().enumerate().filter(|(_, s)| s.radio_id > 0) {
            let alias = s.alias.as_deref().map(str::trim).filter(|a| !a.is_empty());
            src.execute(params![id, i as i64, system, s.radio_id, s.pos_ms, alias, s.lat, s.lon, s.emergency, c.started_at + s.pos_ms])?;
            radio.execute(params![system, s.radio_id, alias, c.started_at])?;
        }
        tx.execute("UPDATE systems SET last_call_at=MAX(COALESCE(last_call_at,0),?1) WHERE id=?2", params![c.started_at, system])?;
        db::call(tx, id)
    });
    if let (Err(_), Some((rel, place))) = (&saved, &rel) {
        files.delete(rel, place)?;
    }
    saved
}

/// Talkgroups are often imported before the first call, under whatever name the list had. When a new system shows up and
/// exactly one such list knows its talkgroup, that list is this system.
fn adopt(tx: &Connection, c: &IncomingCall) -> Result<()> {
    let key = c.system_key.trim().to_lowercase();
    if tx.query_row("SELECT EXISTS(SELECT 1 FROM systems WHERE key=?1)", [&key], |r| r.get(0))? {
        return Ok(());
    }
    let waiting: Vec<i64> = tx.prepare_cached("SELECT s.id FROM systems s JOIN talkgroups t ON t.system_id=s.id WHERE s.last_call_at IS NULL AND t.tgid=?1 AND t.origin<>'learned' LIMIT 2")?
        .query_map([c.tgid], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if let [id] = waiting[..] {
        tx.execute("UPDATE systems SET key=?1,kind=?2 WHERE id=?3", params![key, c.kind.as_str(), id])?;
    }
    Ok(())
}

/// Two receivers hearing one transmission: same or patched talkgroup, and the two overlap in time.
/// Overlap matters, because short separate calls can follow within a second of each other.
fn is_duplicate(conn: &Connection, system: i64, c: &IncomingCall, duration: i64, window: i64) -> Result<bool> {
    let mut q = conn.prepare_cached("SELECT tgid,started_at,duration_ms,patches FROM calls WHERE system_id=?1 AND started_at BETWEEN ?2 AND ?3")?;
    let near = q.query_map(params![system, c.started_at - window, c.started_at + window], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?;
    for row in near {
        let (tgid, at, len, patches) = row?;
        let patched = || c.patches.contains(&tgid) || serde_json::from_str::<Vec<i64>>(&patches).is_ok_and(|p| p.contains(&c.tgid));
        let apart = (at - c.started_at).abs();
        let shorter = len.min(duration).max(300);
        let alike = (len - duration).abs() <= 1000.max(len.max(duration) / 4);
        if (tgid == c.tgid || patched()) && alike && apart < shorter {
            return Ok(true);
        }
    }
    Ok(false)
}

/// (path, place)
fn write_audio(files: &Store, system: i64, c: &IncomingCall) -> Result<(String, &'static str)> {
    let day = crate::clock::utc(c.started_at, "%Y/%m/%d");
    let ext = match c.audio_mime.as_str() {
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "audio/aac" => "m4a",
        "audio/ogg" | "audio/opus" => "ogg",
        "audio/flac" => "flac",
        _ => "mp3",
    };
    let rel = format!("{day}/{}-{system}-{}-{:04x}.{ext}", c.started_at, c.tgid, rand::random::<u16>());
    let place = files.save(&rel, &c.audio)?;
    Ok((rel, place))
}

/// Names sent along with calls fill gaps but never replace what was imported or typed.
fn learn_talkgroup(tx: &Connection, system: i64, c: &IncomingCall) -> Result<()> {
    let clean = |s: &Option<String>| s.as_deref().map(str::trim).unwrap_or_default().to_string();
    let (label, name, tag, group) = (clean(&c.tg_label), clean(&c.tg_name), clean(&c.tg_tag), clean(&c.tg_group));
    let (service, role) = sm_ingest::talkgroups::classify(&label, &name, &tag, &group);
    tx.execute(
        "INSERT INTO talkgroups(system_id,tgid,label,name,tag,grp,service,role,last_call_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT DO UPDATE SET
         label=CASE WHEN (origin='learned' OR label='') AND excluded.label<>'' THEN excluded.label ELSE label END,
         name=CASE WHEN (origin='learned' OR name='') AND excluded.name<>'' THEN excluded.name ELSE name END,
         tag=CASE WHEN tag='' THEN excluded.tag ELSE tag END, grp=CASE WHEN grp='' THEN excluded.grp ELSE grp END,
         service=CASE WHEN origin<>'user' AND service='other' THEN excluded.service ELSE service END,
         role=CASE WHEN origin<>'user' AND role='other' THEN excluded.role ELSE role END,
         last_call_at=MAX(COALESCE(last_call_at,0),excluded.last_call_at)",
        params![system, c.tgid, label, name, tag, group, service.as_str(), role.as_str(), c.started_at],
    )?;
    Ok(())
}

pub struct Audio {
    pub path: Option<String>,
    pub place: String,
    pub mime: String,
    pub upstream: Option<String>,
}
pub fn for_work(c: &Connection, id: i64) -> Result<Option<(Call, Talkgroup, Audio)>> {
    let Some(call) = db::call(c, id)? else { return Ok(None) };
    let tg = db::talkgroup(c, call.system_id, call.tgid)?.unwrap_or(Talkgroup { transcribe: true, map: true, cad: true, ..Default::default() });
    let audio = c.query_row("SELECT audio_path,COALESCE(audio_mime,''),CASE speech_engine WHEN 'upstream' THEN transcript_raw END,audio_place FROM calls WHERE id=?1", [id], |r| {
        Ok(Audio { path: r.get(0)?, mime: r.get(1)?, upstream: r.get(2)?, place: r.get(3)? })
    })?;
    Ok(Some((call, tg, audio)))
}

pub fn transcript(tx: &Connection, id: i64, t: &Transcript) -> Result<()> {
    tx.execute("UPDATE calls SET transcript=?1,transcript_raw=?2,segments=?3,speech_engine=?4,speech_ms=?5 WHERE id=?6",
        params![t.text, t.raw, serde_json::to_string(&t.segments)?, t.engine, t.took_ms, id])?;
    Ok(())
}

pub fn understanding(tx: &Connection, id: i64, ex: &Extraction, p: Option<&Placement>, min_confidence: f64, keywords: &[String]) -> Result<()> {
    // A pin set by hand stays where it is.
    let manual: bool = tx.query_row("SELECT COALESCE(json_extract(placement,'$.method')='manual',0) FROM calls WHERE id=?1", [id], |r| r.get(0)).optional()?.unwrap_or(false);
    let main = ex.is_incident_related;
    tx.execute("UPDATE calls SET extraction=?1,incident_type=?2,category=?3,priority=?4,summary=?5,keywords=?6 WHERE id=?7",
        params![serde_json::to_string(ex)?, ex.incident_type, ex.category, ex.priority.filter(|_| main).map(|p| p.as_str()), ex.summary, serde_json::to_string(keywords)?, id])?;
    if !manual {
        let pin = p.filter(|p| p.confidence >= min_confidence);
        tx.execute("UPDATE calls SET lat=?1,lon=?2,placement=?3 WHERE id=?4", params![pin.map(|p| p.lat), pin.map(|p| p.lon), p.map(serde_json::to_string).transpose()?, id])?;
    }
    Ok(())
}

/// One line each, for the AI's context.
pub fn open_incidents(c: &Connection, system: i64, tgid: i64, since: i64) -> Result<Vec<String>> {
    let ids: Vec<i64> = c.prepare_cached("SELECT DISTINCT i.id FROM incidents i JOIN calls c ON c.incident_id=i.id WHERE i.closed_at IS NULL AND i.updated_at>?1 AND c.system_id=?2 AND c.tgid=?3 ORDER BY i.updated_at DESC LIMIT 6")?
        .query_map(params![since, system, tgid], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut out = vec![];
    for id in ids {
        if let Some(i) = db::incident(c, id)? {
            let units: Vec<&str> = i.units.iter().map(|u| u.name.as_str()).collect();
            out.push(format!("{} at {} ({})", i.incident_type, i.address.as_deref().unwrap_or("unknown location"), units.join(", ")));
        }
    }
    Ok(out)
}

pub fn working_points(c: &Connection, system: i64, tgid: i64, since: i64) -> Result<Vec<(f64, f64, f64)>> {
    Ok(c.prepare_cached("SELECT DISTINCT i.lat,i.lon FROM incidents i JOIN calls c ON c.incident_id=i.id WHERE i.closed_at IS NULL AND i.lat IS NOT NULL AND i.updated_at>?1 AND c.system_id=?2 AND c.tgid=?3 LIMIT 5")?
        .query_map(params![since, system, tgid], |r| Ok((r.get(0)?, r.get(1)?, 0.5)))?.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use sm_core::SourceKind;

    fn call(tgid: i64, at: i64) -> IncomingCall {
        IncomingCall { kind: SourceKind::Demo, system_key: "s".into(), tgid, started_at: at, audio: Bytes::from_static(b"x"), audio_mime: "audio/wav".into(), ..Default::default() }
    }

    fn files(dir: &tempfile::TempDir, db: &db::Db) -> Store {
        Store::of(&sm_core::ConfigStore::open(dir.path()).unwrap(), db)
    }

    #[test]
    fn keeps_quick_exchanges_and_drops_true_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open(&dir.path().join("t.db")).unwrap();
        let t = now_ms();
        let put = |c: IncomingCall, len: i64| insert(&db, &files(&dir, &db), &c, len, 2500).unwrap().is_some();
        assert!(put(call(1, t), 1000));
        assert!(put(call(1, t + 1500), 1000), "a short reply right after is another call");
        assert!(!put(call(1, t + 400), 1100), "a second site heard the same words");
        assert!(put(call(2, t), 1000), "another talkgroup is another call");
        let patched = IncomingCall { patches: vec![2], ..call(3, t + 100) };
        assert!(!put(patched, 1000), "patched talkgroups carry the same words");
        assert!(put(call(1, t + 100), 9000), "a much longer call isn't the same one");
        assert_eq!(std::fs::read_dir(dir.path().join("audio")).unwrap().flatten().filter(|e| e.path().is_dir()).count(), 1);
    }

    #[test]
    fn a_list_imported_first_becomes_the_recorders_system() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open(&dir.path().join("t.db")).unwrap();
        db.write(|tx| {
            let s = db::system_id(tx, "RadioReference list", "", SourceKind::Other)?;
            Ok(tx.execute("INSERT INTO talkgroups(system_id,tgid,label,origin) VALUES(?1,1,'Fire 1','import')", [s])?)
        }).unwrap();
        let c = insert(&db, &files(&dir, &db), &call(1, now_ms()), 1000, 0).unwrap().unwrap();
        assert_eq!(c.tg_label, "Fire 1");
        let other = IncomingCall { system_key: "second".into(), ..call(1, now_ms()) };
        assert_eq!(insert(&db, &files(&dir, &db), &other, 1000, 0).unwrap().unwrap().tg_label, "TG 1", "it has calls now, so it's taken");
    }

    #[test]
    fn repairs_clocks_and_zero_positions() {
        let now = now_ms();
        let bad = IncomingCall { sources: vec![sm_core::CallSource { radio_id: 5, lat: Some(0.0), lon: Some(0.0), ..Default::default() }], ..call(1, 0) };
        let c = tidy(bad, now).unwrap();
        assert_eq!((c.started_at, c.sources[0].lat), (now, None));
        assert!(tidy(call(0, now), now).is_err());
        assert!(tidy(IncomingCall { audio: Bytes::new(), ..call(1, now) }, now).is_err());
    }

    #[test]
    fn imported_names_win_over_learned_ones() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::Db::open(&dir.path().join("t.db")).unwrap();
        let named = |l: &str, at| IncomingCall { tg_label: Some(l.into()), ..call(1, at) };
        let label = || db.read(|c| Ok(db::talkgroup(c, 1, 1)?.unwrap().label)).unwrap();
        insert(&db, &files(&dir, &db), &named("A", now_ms()), 1000, 0).unwrap();
        insert(&db, &files(&dir, &db), &named("B", now_ms() + 9000), 1000, 0).unwrap();
        assert_eq!(label(), "B");
        db.write(|tx| Ok(tx.execute("UPDATE talkgroups SET label='Mine',origin='user'", [])?)).unwrap();
        insert(&db, &files(&dir, &db), &named("C", now_ms() + 20_000), 1000, 0).unwrap();
        assert_eq!(label(), "Mine");
    }
}
