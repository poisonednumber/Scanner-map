//! Brings a Scanner Map 1.x or 2.0 folder over: calls, audio, talkgroups, recorder keys, keywords and settings.
//! The old folder is only read.
//!
//! Also what the mrlindstrom fork of 2.0 added: transcript fixes, radio names, who spoke when, the incident board, accounts,
//! any OpenAI-compatible AI server, and recordings in S3 or MinIO, which stay where they are.

use anyhow::{Context, Result, ensure};
use regex::Regex;
use rusqlite::{Connection, OpenFlags, params};
use sm_core::{ConfigStore, Db, SourceKind, config::S3, db, now_ms};
use sm_storage::BORROWED;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

const BATCH: usize = 2000;
const COPIERS: usize = 12;

#[derive(Default)]
struct Brought {
    calls: usize,
    audio: usize,
    talkgroups: usize,
    keys: usize,
    keeps_all_audio: bool,
    radios: usize,
    incidents: usize,
    accounts: usize,
    fixes: usize,
    borrowed: usize,
}

/// `tell` hears how far it is (0 to 1) and what to show.
pub fn import(cfg: &ConfigStore, db: &Db, folder: &Path, tell: &dyn Fn(f32, String)) -> Result<String> {
    let folder = folder.canonicalize().with_context(|| format!("{} doesn't exist", folder.display()))?;
    // Pointing at the database itself is as good.
    let folder = if folder.is_file() { folder.parent().map(Path::to_path_buf).unwrap_or(folder) } else { folder };
    let file = [folder.join("botdata.db"), folder.join("data/botdata.db")].into_iter().find(|p| p.is_file());
    let env = read_env(&folder.join(".env"));
    ensure!(file.is_some() || !env.is_empty(), "there's no older Scanner Map in {}", folder.display());
    let mut n = Brought::default();
    let new_here = cfg.get().storage == Default::default();
    if let Some(file) = file {
        let old = Connection::open_with_flags(&file, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        keywords(&old, db)?;
        let audio = env.get("LOCAL_AUDIO_DIR").map_or_else(|| folder.join("audio"), |d| folder.join(d));
        if !env.contains_key("AUDIO_RETENTION_DAYS") {
            // 2.0 never deleted audio by itself. With our usual limit, everything old would be gone after the first night.
            n.keeps_all_audio = cfg.update(|c| if c.storage == Default::default() { c.storage.audio_days = 0 })?.storage.audio_days == 0;
        }
        let from = From { audio, parked: folder.join(env.get("STORAGE_FALLBACK_DIR").map_or("audio/pending-upload", |d| d)), bucket: old_bucket(&env).is_some() };
        calls(&old, db, &from, &cfg.data_dir().join("audio"), &mut n, tell)?;
        // After the calls: they tell which system a talkgroup belongs to.
        n.talkgroups = talkgroups(&old, db)?;
        n.radios = radios(&old, db)?;
        choices(&env, db)?;
        summary_talkgroups(&env, db, cfg)?;
        n.incidents = crate::v2_board::incidents(&old, db, tell)?;
        n.accounts = accounts(&old, db)?;
    }
    let keys = env.get("API_KEY_FILE").map_or_else(|| folder.join("data/apikeys.json"), |f| folder.join(f));
    n.keys = api_keys(&keys, db)?;
    settings(&env, cfg)?;
    storage(&env, cfg, new_here)?;
    n.fixes = fixes(&folder, &env, cfg)?;
    let mut said = format!("Brought over {} calls ({} with audio), {} talkgroups, {} recorder keys and your settings.", n.calls, n.audio, n.talkgroups, n.keys);
    let more: Vec<String> = [(n.incidents, "incidents"), (n.radios, "radio names"), (n.fixes, "transcript fixes"), (n.accounts, "accounts")].iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
    if !more.is_empty() {
        said += &format!(" Also {}.", more.join(", "));
    }
    if n.borrowed > 0 {
        said += &format!(" {} recordings stay in the old bucket and play from there; nothing in it is ever changed or deleted.", n.borrowed);
    }
    if n.keeps_all_audio && n.audio > 0 {
        said += " Audio is kept for good, as before; Settings > Storage can change that.";
    }
    match counties(&env, cfg) {
        Ok(0) => {}
        Ok(n) => said += &format!(" The map covers {n} {}.", if n == 1 { "county" } else { "counties" }),
        Err(e) => said += &format!(" The counties couldn't be looked up ({e:#}); choose them in Settings."),
    }
    Ok(said)
}

/// Where 2.0 kept its recordings, when that was S3 or something like it.
fn old_bucket(env: &HashMap<String, String>) -> Option<S3> {
    let get = |k: &str| env.get(k).cloned().unwrap_or_default();
    let mode = get("STORAGE_MODE").to_lowercase();
    (REMOTE.contains(&mode.as_str()) && env.contains_key("S3_BUCKET_NAME")).then(|| S3 { endpoint: get("S3_ENDPOINT"), region: get("S3_REGION"), bucket: get("S3_BUCKET_NAME"), prefix: String::new(), access_key: get("S3_ACCESS_KEY_ID"), secret_key: get("S3_SECRET_ACCESS_KEY") })
}
const REMOTE: [&str; 4] = ["s3", "r2", "b2", "minio"];
/// New recordings go to the same bucket, but in a folder of their own, so neither program meets the other's files.
const OURS: &str = "scanner-map-3";

fn storage(env: &HashMap<String, String>, cfg: &ConfigStore, new_here: bool) -> Result<()> {
    let Some(old) = old_bucket(env) else { return Ok(()) };
    cfg.update(|c| {
        if c.storage.s3 == S3::default() && new_here {
            c.storage.s3 = S3 { prefix: OURS.into(), ..old.clone() };
            c.storage.place = "s3".into();
        }
        c.storage.old_s3 = old;
    }).map(drop)
}

/// "heard => correct" lines, only when there are none here yet.
fn fixes(folder: &Path, env: &HashMap<String, String>, cfg: &ConfigStore) -> Result<usize> {
    let own = env.get("TRANSCRIPT_CORRECTIONS_FILE").map_or_else(|| folder.join("data/transcript_corrections.txt"), |f| folder.join(f));
    let Some(text) = [own, folder.join("data/transcript_corrections.default.txt")].iter().find_map(|f| std::fs::read_to_string(f).ok()) else { return Ok(0) };
    let rules: Vec<String> = text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.starts_with('#') && l.contains("=>")).map(String::from).collect();
    if rules.is_empty() || !cfg.get().speech.corrections.is_empty() {
        return Ok(0);
    }
    let n = rules.len();
    cfg.update(|c| c.speech.corrections = rules)?;
    Ok(n)
}

/// The names of the counties are looked up at the Census, which knows their codes and outlines.
fn counties(env: &HashMap<String, String>, cfg: &ConfigStore) -> Result<usize> {
    let (Some(names), Some(state)) = (env.get("GEOCODING_TARGET_COUNTIES"), env.get("GEOCODING_STATE")) else { return Ok(0) };
    if cfg.get().has_site() {
        return Ok(0);
    }
    let names: Vec<String> = names.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
    // A thread of its own: whoever called may or may not be inside a runtime.
    let found = std::thread::scope(|s| s.spawn(|| -> Result<_> {
        let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(30)).build()?;
        tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(sm_geo::counties::named(&http, state, &names))
    }).join().unwrap_or_else(|_| Err(anyhow::anyhow!("the lookup failed"))))?;
    ensure!(!found.is_empty(), "the Census doesn't know {}", names.join(", "));
    let n = found.len();
    cfg.update(|c| if c.site.counties.is_empty() { c.site.counties = found })?;
    Ok(n)
}

/// Names of radios, as heard over the air or from the recorder's list.
fn radios(old: &Connection, db: &Db) -> Result<usize> {
    if columns(old, "radio_aliases")?.is_empty() {
        return Ok(0);
    }
    let rows: Vec<(String, i64, String)> = old.prepare("SELECT COALESCE(system,''),CAST(radio_id AS INTEGER),TRIM(alias) FROM radio_aliases WHERE TRIM(COALESCE(alias,''))<>'' AND CAST(radio_id AS INTEGER)>0")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    db.write(|tx| {
        let mut n = 0;
        for (sys, radio, alias) in &rows {
            let sys = system(tx, sys)?;
            n += tx.prepare_cached("INSERT INTO radios(system_id,radio_id,alias,origin) VALUES(?1,?2,?3,'import') ON CONFLICT DO UPDATE SET alias=excluded.alias,origin='import' WHERE origin='learned'")?.execute(params![sys, radio, alias])?;
        }
        Ok(n)
    })
}

/// Which talkgroups were written down, put on the map and followed on the board. 2.0 listed them in its settings;
/// here each talkgroup has its own switches. Left alone once somebody has used those.
fn choices(env: &HashMap<String, String>, db: &Db) -> Result<()> {
    let get = |k: &str| env.get(k).map(String::as_str).unwrap_or_default();
    let mode = get("TRANSCRIBE_MODE").to_lowercase();
    let lists = [
        ("transcribe", if matches!(mode.as_str(), "whitelist" | "blacklist") { get("TRANSCRIBE_TALK_GROUPS") } else { "" }, mode != "blacklist"),
        ("map", if get("ENABLE_MAPPED_TALK_GROUPS").eq_ignore_ascii_case("true") { get("MAPPED_TALK_GROUPS") } else { "" }, true),
        ("cad", if get("CAD_ENABLED").eq_ignore_ascii_case("true") { [get("CAD_TALK_GROUPS"), get("SUMMARY_TALK_GROUPS")].into_iter().find(|l| !l.is_empty()).unwrap_or_default() } else { "" }, true),
    ];
    db.write(|tx| {
        for (column, list, listed_is_on) in lists {
            let list = listed(list);
            let used: bool = tx.query_row(&format!("SELECT EXISTS(SELECT 1 FROM talkgroups WHERE {column}=0)"), [], |r| r.get(0))?;
            if list.is_empty() || used {
                continue;
            }
            let all: Vec<(i64, i64, String)> = tx.prepare("SELECT t.system_id,t.tgid,s.key FROM talkgroups t JOIN systems s ON s.id=t.system_id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            for (sys, tgid, key) in all {
                if is_listed(&list, &key, tgid) != listed_is_on {
                    tx.execute(&format!("UPDATE talkgroups SET {column}=0 WHERE system_id=?1 AND tgid=?2"), [sys, tgid])?;
                }
            }
        }
        // TALK_GROUP_3639=Montgomery County: where that channel is. Somebody wrote it by hand, so it beats the list.
        for (k, area) in env {
            if let Some(tgid) = k.strip_prefix("TALK_GROUP_").and_then(|t| t.parse::<i64>().ok()) {
                tx.execute("UPDATE talkgroups SET area=?1 WHERE tgid=?2 AND origin<>'user'", params![area, tgid])?;
            }
        }
        Ok(())
    })
}

/// The talkgroups the summary was limited to. Here a list has the number each system has in this database.
fn summary_talkgroups(env: &HashMap<String, String>, db: &Db, cfg: &ConfigStore) -> Result<()> {
    if !env.get("ENABLE_SUMMARY_TALK_GROUPS").is_some_and(|v| v.eq_ignore_ascii_case("true")) || !cfg.get().ai.summary_talkgroups.is_empty() {
        return Ok(());
    }
    let list = listed(env.get("SUMMARY_TALK_GROUPS").map(String::as_str).unwrap_or_default());
    let found: Vec<String> = db.read(|c| {
        let all: Vec<(i64, i64, String)> = c.prepare("SELECT t.system_id,t.tgid,s.key FROM talkgroups t JOIN systems s ON s.id=t.system_id ORDER BY 1,2")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(all.into_iter().filter(|(_, tgid, key)| is_listed(&list, key, *tgid)).map(|(sys, tgid, _)| format!("{sys}:{tgid}")).collect())
    })?;
    if !found.is_empty() {
        cfg.update(|c| c.ai.summary_talkgroups = found)?;
    }
    Ok(())
}
/// "711" is that number on every system, "txwarn:711" only there.
fn listed(list: &str) -> HashSet<String> {
    list.split(',').map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()).collect()
}
fn is_listed(list: &HashSet<String>, system: &str, tgid: i64) -> bool {
    list.contains(&tgid.to_string()) || list.contains(&format!("{}:{tgid}", system.to_lowercase()))
}

/// People sign in as before. Only "admin" could change things in 2.0. Where somebody runs this Scanner Map already,
/// that one only looks on: an old password shouldn't open the settings behind their back.
fn accounts(old: &Connection, db: &Db) -> Result<usize> {
    if !columns(old, "users")?.iter().any(|c| c == "salt") {
        return Ok(0);
    }
    let rows: Vec<(String, String, String)> = old.prepare("SELECT username,password_hash,salt FROM users WHERE username<>'' AND password_hash<>''")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    db.write(|tx| {
        let has_admin: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE role='admin')", [], |r| r.get(0))?;
        let mut n = 0;
        for (name, hash, salt) in &rows {
            n += tx.execute("INSERT OR IGNORE INTO users(username,password_hash,role,created_at) VALUES(?1,?2,?3,?4)", params![name.trim(), sm_server::hash_from_v2(salt, hash), if name == "admin" && !has_admin { "admin" } else { "viewer" }, now_ms()])?;
        }
        Ok(n)
    })
}

fn read_env(path: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| {
        let (k, v) = l.trim().split_once('=').filter(|(k, _)| !k.starts_with('#'))?;
        let v = v.trim();
        let quoted = v.len() > 1 && (v.starts_with('"') && v.ends_with('"') || v.starts_with('\'') && v.ends_with('\''));
        let v = if quoted { &v[1..v.len() - 1] } else { v.split(" #").next().unwrap_or(v).trim() };
        (!v.is_empty()).then(|| (k.trim().to_string(), v.to_string()))
    }).collect()
}

/// Older databases lack some columns.
pub(crate) fn columns(c: &Connection, table: &str) -> Result<Vec<String>> {
    Ok(c.prepare("SELECT name FROM pragma_table_info(?1)")?.query_map([table], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
fn col<'a>(have: &[String], name: &'a str) -> &'a str {
    if have.iter().any(|h| h == name) { name } else { "NULL" }
}
pub(crate) fn system(tx: &Connection, name: &str) -> Result<i64> {
    let name = if name.trim().is_empty() { "Imported" } else { name.trim() };
    db::system_id(tx, name, name, SourceKind::Other)
}

fn talkgroups(old: &Connection, db: &Db) -> Result<usize> {
    let have = columns(old, "talk_groups")?;
    if have.is_empty() {
        return Ok(0);
    }
    let sql = format!("SELECT CAST(id AS INTEGER),COALESCE({},''),COALESCE({},''),COALESCE({},''),COALESCE({},''),COALESCE({},'') FROM talk_groups WHERE CAST(id AS INTEGER)>0",
        col(&have, "system"), col(&have, "alpha_tag"), col(&have, "description"), col(&have, "tag"), col(&have, "county"));
    type Row = (i64, String, String, String, String, String);
    let rows: Vec<Row> = old.prepare(&sql)?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
    db.write(|tx| {
        let busiest: Option<i64> = tx.query_row("SELECT system_id FROM calls GROUP BY 1 ORDER BY COUNT(*) DESC LIMIT 1", [], |r| r.get(0)).ok();
        let mut n = 0;
        for (tgid, sys, label, name, tag, county) in &rows {
            let (service, role) = sm_ingest::talkgroups::classify(label, name, tag, "");
            // Most 2.0 lists don't name the system: take the ones the talkgroup was heard on, or else the busiest.
            let mut targets: Vec<i64> = if sys.is_empty() {
                tx.prepare_cached("SELECT system_id FROM talkgroups WHERE tgid=?1 AND origin='learned'")?.query_map([tgid], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            } else { vec![system(tx, sys)?] };
            if targets.is_empty() {
                targets.push(match busiest { Some(b) => b, None => system(tx, "")? });
            }
            for t in targets {
                n += tx.execute("INSERT INTO talkgroups(system_id,tgid,label,name,tag,service,role,area,origin) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'import') ON CONFLICT DO UPDATE SET
                    label=excluded.label,name=excluded.name,tag=excluded.tag,service=excluded.service,role=excluded.role,area=excluded.area,origin='import' WHERE origin='learned'",
                    params![t, tgid, label.trim(), name.trim(), tag.trim(), service.as_str(), role.as_str(), county.trim()])?;
            }
        }
        Ok(n)
    })
}

fn keywords(old: &Connection, db: &Db) -> Result<()> {
    if columns(old, "global_keywords")?.is_empty() {
        return Ok(());
    }
    let words: Vec<String> = old.prepare("SELECT DISTINCT keyword FROM global_keywords WHERE keyword<>''")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    if words.is_empty() {
        return Ok(());
    }
    let rule = serde_json::json!({ "match": { "keywords": words }, "channels": [], "sound": true, "cooldownMin": 5 }).to_string();
    db.write(|tx| Ok(tx.execute("INSERT INTO alert_rules(name,enabled,rule) SELECT 'Keywords from before',1,?1 WHERE NOT EXISTS(SELECT 1 FROM alert_rules WHERE name='Keywords from before')", [rule])?)).map(drop)
}

/// Where the older one keeps recordings.
struct From {
    audio: PathBuf,
    /// Those that waited for the bucket to come back.
    parked: PathBuf,
    bucket: bool,
}

pub(crate) fn pin(lat: f64, lon: f64, label: &str) -> String {
    serde_json::json!({ "lat": lat, "lon": lon, "label": label, "confidence": 0.7, "radiusM": 100.0, "method": "online", "provider": "2.0", "reasons": ["Placed by the older Scanner Map"], "alternatives": [] }).to_string()
}

/// Who spoke when, as the fork kept it: [{"pos":1.16,"src":"1215263","tag":"HCC4 OP3"}], in seconds.
fn speakers(list: Option<&str>) -> Vec<(i64, i64, Option<String>)> {
    let list: Vec<serde_json::Value> = list.and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default();
    list.iter().filter_map(|s| {
        let radio = s["src"].as_i64().or_else(|| s["src"].as_str()?.trim().parse().ok()).filter(|r| *r > 0)?;
        let tag = s["tag"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from);
        Some((radio, (s["pos"].as_f64().unwrap_or(0.0).max(0.0) * 1000.0).round() as i64, tag))
    }).collect()
}

struct OldCall {
    id: i64,
    tgid: i64,
    system: String,
    at: i64,
    text: String,
    file: Option<String>,
    address: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
    category: Option<String>,
    summary: Option<String>,
    mode: Option<String>,
    speakers: Option<String>,
}

/// SDRTrunk's file names carry what 2.0 didn't store: "20250413_061358_Montgomery_County__MD_MCPD_A1_TO_6000_FROM_49.mp3",
/// where MCPD_A1 is the talkgroup's label. Everything that isn't a letter or digit became "_".
struct Names {
    pattern: Regex,
    labels: HashMap<i64, Vec<String>>,
}
impl Names {
    fn load(old: &Connection) -> Result<Self> {
        let mut labels: HashMap<i64, Vec<String>> = HashMap::new();
        if columns(old, "talk_groups")?.iter().any(|c| c == "alpha_tag") {
            let mut q = old.prepare("SELECT CAST(id AS INTEGER),COALESCE(alpha_tag,'') FROM talk_groups")?;
            for row in q.query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))? {
                let (id, label) = row?;
                labels.entry(id).or_default().push(label.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect());
            }
        }
        Ok(Self { pattern: Regex::new(r"(?:^|[/\\])\d{8}_\d{6}_?([^/\\]*?)_*TO_(\d+)(?:_FROM_(\d+))?")?, labels })
    }
    /// The system's name when it can be told from the label, and the radio.
    fn read(&self, file: &str) -> (Option<String>, Option<i64>) {
        let Some(m) = self.pattern.captures(file) else { return (None, None) };
        let label = m[2].parse().ok().and_then(|id: i64| self.labels.get(&id)).and_then(|l| l.iter().filter(|l| l.len() > 1).find_map(|l| m[1].strip_suffix(l.as_str())));
        let system = label.map(|s| s.trim_matches('_').replace("__", ", ").replace("_s_", "'s ").replace('_', " ")).filter(|s| !s.is_empty());
        (system, m.get(3).and_then(|r| r.as_str().parse().ok()).filter(|r| *r > 0))
    }
}

/// 2.0 let the AI choose its own words for a category.
pub(crate) fn category(old: &str) -> &'static str {
    const WORDS: &[(&str, &[&str])] = &[
        ("alarm", &["ALARM"]), ("fire", &["FIRE", "SMOKE"]), ("crash", &["COLLISION", "CRASH", "ACCIDENT"]), ("weapon", &["GUN", "SHOT", "SHOOTING", "WEAPON", "KNIFE", "ARMED"]),
        ("violence", &["ASSAULT", "ROBBERY", "FIGHT", "STAB", "DOMESTIC"]), ("medical", &["MEDICAL", "INJUR", "BREATH", "CARDIAC", "CONSCIOUS", "OVERDOSE", "SICK", "FALL", "STROKE", "SEIZURE", "CHEST", "BLEED", "AMBULANCE"]),
        ("theft", &["THEFT", "BURGLARY", "STOLEN", "LARCENY", "SHOPLIFT", "BREAK"]), ("missing", &["MISSING"]), ("pursuit", &["PURSUIT", "CHASE"]), ("hazmat", &["HAZMAT", "HAZARDOUS", "GAS LEAK"]),
        ("rescue", &["RESCUE"]), ("traffic", &["TRAFFIC", "VEHICLE", "ROAD"]), ("suspicious", &["SUSPICIOUS", "PROWLER", "TRESPASS"]), ("disturbance", &["DISTURB", "DISORDER", "NOISE"]),
        ("welfare", &["WELFARE", "CHECK"]), ("animal", &["ANIMAL", "DOG"]), ("utility", &["UTILITY", "WIRES", "POWER", "WATER"]),
    ];
    let old = old.to_uppercase();
    WORDS.iter().find(|(_, w)| w.iter().any(|w| old.contains(w))).map_or("other", |(c, _)| c)
}
/// "PERSON WITH A GUN" -> "Person with a gun"
pub(crate) fn sentence(s: &str) -> String {
    let lower = s.trim().to_lowercase();
    lower.chars().next().map(|c| c.to_uppercase().chain(lower.chars().skip(1)).collect()).unwrap_or_default()
}

fn calls(old: &Connection, db: &Db, from: &From, to: &Path, n: &mut Brought, tell: &dyn Fn(f32, String)) -> Result<()> {
    let have = columns(old, "transcriptions")?;
    if have.is_empty() {
        return Ok(());
    }
    // Looked up once: the old table has no index, and it can hold gigabytes.
    let blobs: HashMap<i64, i64> = if columns(old, "audio_files")?.is_empty() { HashMap::new() } else {
        old.prepare("SELECT transcription_id,id FROM audio_files WHERE transcription_id IS NOT NULL")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?
    };
    let names = Names::load(old)?;
    let total: i64 = old.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get(0))?;
    let mut seen = 0;
    let sql = format!(
        "SELECT id,CAST(talk_group_id AS INTEGER),COALESCE({},''),CASE WHEN typeof(timestamp) IN ('integer','real') THEN CAST(timestamp AS INTEGER) ELSE COALESCE(CAST(strftime('%s',timestamp) AS INTEGER),CAST(timestamp AS INTEGER)) END,
         COALESCE(transcription,''),COALESCE({},audio_file_path),{},{},{},{},{},{},{} FROM transcriptions WHERE id>?1 AND CAST(talk_group_id AS INTEGER)>0 ORDER BY id LIMIT {BATCH}",
        col(&have, "system"), col(&have, "storage_key"), col(&have, "address"), col(&have, "lat"), col(&have, "lon"), col(&have, "category"), col(&have, "summary"), col(&have, "storage_mode"), col(&have, "src_list"));
    let mut q = old.prepare(&sql)?;
    let mut last = 0;
    loop {
        let rows: Vec<OldCall> = q.query_map([last], |r| {
            Ok(OldCall { id: r.get(0)?, tgid: r.get(1)?, system: r.get(2)?, at: r.get::<_, i64>(3)?, text: r.get(4)?, file: r.get(5)?, address: r.get(6)?, lat: r.get(7)?, lon: r.get(8)?, category: r.get(9)?, summary: r.get(10)?, mode: r.get(11)?, speakers: r.get(12)? })
        })?.collect::<rusqlite::Result<_>>()?;
        let Some(end) = rows.last() else { return Ok(()) };
        last = end.id;
        seen += rows.len();
        // Files first, outside the transaction, so recorders never wait for the disk.
        let mut new = vec![];
        for c in rows {
            // Some versions stored milliseconds.
            let at = if c.at > 100_000_000_000 { c.at } else { c.at * 1000 };
            let known = db.read(|r| Ok(r.query_row("SELECT EXISTS(SELECT 1 FROM calls WHERE tgid=?1 AND started_at=?2 AND transcript=?3)", params![c.tgid, at, c.text], |r| r.get::<_, bool>(0))?))?;
            if !known {
                let data = blobs.get(&c.id).and_then(|id| old.query_row("SELECT audio_data FROM audio_files WHERE id=?1", [id], |r| r.get::<_, Option<Vec<u8>>>(0)).ok().flatten());
                new.push((c, at, data));
            }
        }
        // Many small files: the disk answers several requests at once much faster than one after another.
        let each = new.len().div_ceil(COPIERS).max(1);
        let ready: Vec<(OldCall, i64, Option<Audio>)> = std::thread::scope(|s| {
            let mut groups = vec![];
            while !new.is_empty() {
                let part: Vec<_> = new.drain(..each.min(new.len())).collect();
                groups.push(s.spawn(move || part.into_iter().map(|(c, at, data)| { let a = bring_audio(&c, at, data, from, to)?; Ok((c, at, a)) }).collect::<Result<Vec<_>>>()));
            }
            groups.into_iter().map(|g| g.join().unwrap_or_else(|_| Err(anyhow::anyhow!("copying audio failed")))).collect::<Result<Vec<_>>>()
        })?.into_iter().flatten().collect();
        db.write(|tx| {
            for (c, at, audio) in &ready {
                let (named, radio) = c.file.as_deref().map(|f| names.read(f)).unwrap_or_default();
                let sys = system(tx, if c.system.trim().is_empty() { named.as_deref().unwrap_or_default() } else { &c.system })?;
                let old_category = c.category.as_deref().map(str::trim).filter(|x| !x.is_empty());
                let summary = c.summary.as_deref().map(str::trim).filter(|x| !x.is_empty());
                let place = c.lat.zip(c.lon).filter(|(a, b)| a.abs() > 0.01 || b.abs() > 0.01);
                let placement = place.map(|(lat, lon)| pin(lat, lon, c.address.as_deref().unwrap_or_default()));
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,kind,status,transcript,speech_engine,audio_path,audio_mime,audio_bytes,lat,lon,placement,category,incident_type,summary,duration_ms,audio_place) VALUES(?1,?2,?3,?3,'other','done',?4,'2.0',?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![sys, c.tgid, at, c.text, audio.as_ref().map(|a| &a.path), audio.as_ref().map(|a| mime(&a.path)), audio.as_ref().and_then(|a| a.bytes), place.map(|p| p.0), place.map(|p| p.1), placement, old_category.map(category), old_category.filter(|x| !x.eq_ignore_ascii_case("other")).map(sentence), summary, audio.as_ref().map_or(0, |a| a.ms), audio.as_ref().map_or("local", |a| a.place)])?;
                let id = tx.last_insert_rowid();
                let mut spoke = speakers(c.speakers.as_deref());
                if spoke.is_empty() {
                    spoke.extend(radio.map(|r| (r, 0, None)));
                }
                for (seq, (radio, pos, alias)) in spoke.iter().enumerate() {
                    tx.prepare_cached("INSERT INTO call_sources(call_id,seq,system_id,radio_id,pos_ms,alias,at) VALUES(?1,?2,?3,?4,?5,?6,?7)")?.execute(params![id, seq as i64, sys, radio, pos, alias, at + pos])?;
                    tx.prepare_cached("INSERT INTO radios(system_id,radio_id,last_heard_at,call_count) VALUES(?1,?2,?3,1) ON CONFLICT DO UPDATE SET last_heard_at=MAX(COALESCE(last_heard_at,0),excluded.last_heard_at),call_count=call_count+1")?.execute(params![sys, radio, at])?;
                }
                tx.execute("INSERT INTO talkgroups(system_id,tgid,last_call_at) VALUES(?1,?2,?3) ON CONFLICT DO UPDATE SET last_call_at=MAX(COALESCE(last_call_at,0),excluded.last_call_at)", params![sys, c.tgid, at])?;
            }
            Ok(())
        })?;
        n.calls += ready.len();
        n.audio += ready.iter().filter(|r| r.2.is_some()).count();
        n.borrowed += ready.iter().filter(|r| r.2.as_ref().is_some_and(|a| a.place == BORROWED)).count();
        tell(seen as f32 / total.max(1) as f32, format!("Bringing over calls: {seen} of {total}"));
    }
}
fn mime(name: &str) -> &'static str {
    if name.ends_with(".wav") { "audio/wav" } else if name.ends_with(".m4a") { "audio/mp4" } else { "audio/mpeg" }
}
struct Audio {
    path: String,
    /// Not known for one that stays in the old bucket: asking for millions would take days.
    bytes: Option<i64>,
    ms: i64,
    place: &'static str,
}
/// How long an MP3 plays, from its start alone: decoding hundreds of thousands of files would take hours.
/// Right for a constant bit rate, which SDRTrunk uses; 0 when it can't be told.
fn mp3_length_ms(head: &[u8], size: u64) -> i64 {
    let tag = if head.starts_with(b"ID3") && head.len() > 10 { 10 + head[6..10].iter().fold(0usize, |n, b| n << 7 | usize::from(b & 0x7f)) } else { 0 };
    let Some(&[a, b, c, _]) = head.get(tag..tag + 4) else { return 0 };
    // Sync word and layer III.
    if a != 0xff || b & 0xe6 != 0xe2 {
        return 0;
    }
    let kbps: &[u64; 16] = if b & 0x18 == 0x18 { &[0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0] } else { &[0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0] };
    match kbps[usize::from(c >> 4)] { 0 => 0, k => (size.saturating_sub(tag as u64) * 8 / k) as i64 }
}
/// Audio kept in S3 isn't fetched: the call says where it is, and it's played from there.
/// On the same disk the file gets a second name instead of a copy, which is instant and takes no space;
/// deleting it in one place leaves it in the other.
fn bring_audio(c: &OldCall, at: i64, blob: Option<Vec<u8>>, from: &From, to: &Path) -> Result<Option<Audio>> {
    let mode = c.mode.as_deref().unwrap_or_default();
    let waiting = mode == "pending";
    let in_bucket = || c.file.as_deref().filter(|f| from.bucket && sm_storage::is_safe(f)).map(|f| Audio { path: f.into(), bytes: None, ms: 0, place: BORROWED });
    if REMOTE.contains(&mode) && let Some(a) = in_bucket() {
        return Ok(Some(a));
    }
    let from_folder = if waiting { &from.parked } else { &from.audio };
    let source: Option<PathBuf> = c.file.as_ref().filter(|f| Path::new(f).components().all(|p| matches!(p, Component::Normal(_) | Component::CurDir))).map(|f| from_folder.join(f)).filter(|p| p.is_file());
    // Enough for the tags recorders write.
    let mut head = vec![0u8; 4096];
    let size = match (&source, &blob) {
        (Some(p), _) => {
            let mut f = std::fs::File::open(p)?;
            let n = std::io::Read::read(&mut f, &mut head)?;
            head[n..].fill(0);
            f.metadata()?.len()
        }
        (None, Some(b)) => {
            let n = b.len().min(head.len());
            head[..n].copy_from_slice(&b[..n]);
            b.len() as u64
        }
        (None, None) => 0,
    };
    if size == 0 {
        // One that waited may have been brought to the bucket by now.
        return Ok(if waiting { in_bucket() } else { None });
    }
    let ext = if head.starts_with(b"RIFF") { "wav" } else if &head[4..8] == b"ftyp" { "m4a" } else { "mp3" };
    let rel = format!("{}/{at}-v2-{}-{}.{ext}", crate::clock::utc(at, "%Y/%m/%d"), c.tgid, c.id);
    let path = to.join(&rel);
    std::fs::create_dir_all(path.parent().context("no folder")?)?;
    match (source, blob) {
        // Left over from an import that was stopped halfway.
        _ if path.is_file() && std::fs::metadata(&path)?.len() == size => {}
        (Some(p), _) => if std::fs::hard_link(&p, &path).is_err() { std::fs::copy(&p, &path).with_context(|| format!("can't copy {}", p.display()))?; },
        (None, Some(b)) => std::fs::write(&path, b)?,
        (None, None) => {}
    }
    let ms = if ext == "mp3" { mp3_length_ms(&head, size) } else { 0 };
    Ok(Some(Audio { path: rel, bytes: Some(size as i64), ms, place: "local" }))
}

/// The hashes come along, so recorders keep working without being touched.
fn api_keys(file: &Path, db: &Db) -> Result<usize> {
    let Ok(text) = std::fs::read_to_string(file) else { return Ok(0) };
    let list: Vec<serde_json::Value> = serde_json::from_str(&text).with_context(|| format!("{} can't be read", file.display()))?;
    db.write(|tx| {
        let mut n = 0;
        for k in list {
            let Some(hash) = k["key"].as_str().filter(|h| h.starts_with("$2")) else { continue };
            n += tx.execute("INSERT OR IGNORE INTO api_keys(name,key_hash,hint,enabled,created_at) VALUES(?1,?2,'2.0',?3,?4)",
                params![k["name"].as_str().unwrap_or("From before"), hash, !k["disabled"].as_bool().unwrap_or(false), now_ms()])?;
        }
        Ok(n)
    })
}

/// Where the website is reached from outside. 2.0 took it without "http://" too.
fn address(domain: &str) -> Option<String> {
    let a = domain.trim().trim_end_matches('/');
    let a = if a.contains("://") { a.to_string() } else { format!("http://{a}") };
    let host = a.split_once("://")?.1.split(['/', ':']).next()?;
    // An address that only works on the old computer is no use in a link.
    (!matches!(host, "" | "localhost" | "127.0.0.1")).then_some(a)
}

/// 2.0 had no choice about what its bot did, so it's all of that. The bot itself stays off: the old one may still be running.
fn as_before(d: &mut sm_core::config::Discord, sorted: bool) {
    (d.talkgroup_channels, d.alerts_channel, d.summary_channel, d.commands, d.voice, d.ask_button) = (true, true, true, true, true, true);
    // It told errors on the air whenever there were any.
    (d.audio, d.talkgroup_groups, d.signal_note, d.message_style) = ("link".into(), "area".into(), "always".into(), "detailed".into());
    if sorted {
        d.organize.order = "name".into();
    }
}

/// Only fills in what hasn't been set up here yet.
fn settings(env: &HashMap<String, String>, cfg: &ConfigStore) -> Result<()> {
    let get = |k: &str| env.get(k).cloned();
    let num = |k: &str| env.get(k).and_then(|v| v.parse::<f64>().ok());
    cfg.update(|c| {
        let fill = |slot: &mut String, v: Option<String>| if let Some(v) = v.filter(|_| slot.is_empty()) { *slot = v };
        if c.site.counties.is_empty() && let (Some(lat), Some(lon)) = (num("MAP_CENTER_LAT"), num("MAP_CENTER_LON")) {
            (c.site.lat, c.site.lon, c.site.zoom) = (lat, lon, num("MAP_DEFAULT_ZOOM").unwrap_or(11.0));
        }
        if c.site.timezone == "UTC" && let Some(tz) = get("TIMEZONE") {
            c.site.timezone = tz;
        }
        if let Some(port) = num("BOT_PORT").map(|p| p as u16).filter(|p| *p > 0 && *p != c.web.port && !c.web.upload_ports.contains(p)) {
            c.web.upload_ports.push(port);
        }
        fill(&mut c.geo.google_key, get("GOOGLE_MAPS_API_KEY"));
        fill(&mut c.geo.locationiq_key, get("LOCATIONIQ_API_KEY"));
        if !c.geo.locationiq_key.is_empty() && !c.geo.online.iter().any(|o| o == "locationiq") {
            c.geo.online.push("locationiq".into());
        }
        fill(&mut c.web.public_url, get("PUBLIC_DOMAIN").and_then(|a| address(&a)));
        if !c.setup_complete && get("ENABLE_AUTH").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
            c.web.access = "login".into();
        }
        if c.notify.discord.bot_token.is_empty() && let Some(t) = get("DISCORD_TOKEN") {
            c.notify.discord.bot_token = t;
            as_before(&mut c.notify.discord, get("DISCORD_SORT_CHANNELS").is_none_or(|v| !v.eq_ignore_ascii_case("false")));
            if c.notify.discord.organize.pinned.is_empty() && let Some(list) = get("DISCORD_PINNED_CATEGORIES") {
                c.notify.discord.organize.pinned = list.split('|').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
            }
        }
        if c.ai.provider == "off" {
            match get("AI_PROVIDER").map(|p| p.to_lowercase()).as_deref() {
                Some("ollama") => { c.ai.provider = "ollama".into(); c.ai.url = get("OLLAMA_URL").unwrap_or_default(); c.ai.model = get("OLLAMA_MODEL").unwrap_or_default(); }
                // The address matters: without it the text of every call would go to OpenAI instead of the server at home.
                Some("openai") if env.contains_key("OPENAI_API_KEY") || env.contains_key("OPENAI_BASE_URL") => { c.ai.provider = "openai".into(); c.ai.url = get("OPENAI_BASE_URL").unwrap_or_default(); c.ai.api_key = get("OPENAI_API_KEY").unwrap_or_default(); c.ai.model = get("OPENAI_MODEL").unwrap_or_default(); }
                _ => {}
            }
            if let Some(n) = num(if c.ai.provider == "openai" { "OPENAI_NUM_CTX" } else { "OLLAMA_NUM_CTX" }).filter(|n| *n >= 2048.0 && c.ai.provider != "off") {
                c.ai.context_tokens = n as u32;
            }
            if let Some(n) = num("AI_MAX_CONCURRENT").filter(|n| *n >= 1.0 && c.ai.provider != "off") {
                c.ai.concurrency = n as u32;
            }
        }
        if get("TRANSCRIPTION_MODE").as_deref() == Some("icad") && !c.setup_complete && let Some(url) = get("ICAD_URL") {
            c.speech.provider = "icad".into();
            c.speech.url = url;
            c.speech.api_key = get("ICAD_API_KEY").unwrap_or_default();
            c.speech.remote_model = get("ICAD_PROFILE").unwrap_or_default();
            // Left empty, version 2 sent ten at once.
            c.speech.concurrency = num("MAX_CONCURRENT_TRANSCRIPTIONS").filter(|n| *n >= 1.0).map_or(10, |n| n as u32);
        }
        if c.cad.agency_prefixes.is_empty() && let Some(list) = get("CAD_AGENCY_PREFIXES") {
            // "CCFD=Cypress Creek FD|SFD=Spring FD"; the longest first, as the first that fits counts.
            c.cad.agency_prefixes = list.split('|').filter_map(|p| p.split_once('=')).map(|(p, n)| (p.trim().to_string(), n.trim().to_string())).filter(|(p, n)| !p.is_empty() && !n.is_empty()).collect();
            c.cad.agency_prefixes.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
        }
        if let Some(d) = num("AUDIO_RETENTION_DAYS") {
            c.storage.audio_days = d.max(0.0) as u32;
        }
    }).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_calls_are_sent_to_icad_at_once_as_before() {
        for (said, want) in [("", 10), ("6", 6), ("0", 10)] {
            let dir = tempfile::tempdir().unwrap();
            let cfg = ConfigStore::open(&dir.path().join("config.toml")).unwrap();
            let env = [("TRANSCRIPTION_MODE", "icad"), ("ICAD_URL", "http://10.0.0.5:9912"), ("MAX_CONCURRENT_TRANSCRIPTIONS", said)].map(|(k, v)| (k.to_string(), v.to_string())).into();
            settings(&env, &cfg).unwrap();
            let c = cfg.get();
            assert_eq!((c.speech.provider.as_str(), c.speech.concurrency), ("icad", want), "{said:?}");
        }
    }

    #[test]
    fn tells_a_recordings_length_from_its_start() {
        // As SDRTrunk writes them: a tag of 356 bytes in all, then 16 kbit/s MPEG-2.
        let mut head = vec![0u8; 400];
        head[..10].copy_from_slice(b"ID3\x03\0\0\0\0\x02\x5a");
        head[356..360].copy_from_slice(&[0xff, 0xf3, 0x28, 0xc4]);
        assert_eq!(mp3_length_ms(&head, 356 + 2160), 1080);
        assert_eq!((mp3_length_ms(b"ID3x", 4), mp3_length_ms(&[0; 400], 4000), mp3_length_ms(&[0xff, 0xfb, 0x90, 0], 16_000)), (0, 0, 1000));
    }

    /// The tables as version 1.0 made them: no kinds or summaries, and the audio inside the database.
    #[test]
    fn brings_version_1_over() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(".env"), "DISCORD_TOKEN=\nBOT_PORT=3306\nWEBSERVER_PORT=80\nAPI_KEY_FILE=data/apikeys.json\nGEOCODING_STATE=MD\n").unwrap();
        Connection::open(old.join("botdata.db")).unwrap().execute_batch("
            CREATE TABLE transcriptions(id INTEGER PRIMARY KEY AUTOINCREMENT,talk_group_id TEXT,timestamp DATETIME DEFAULT CURRENT_TIMESTAMP,transcription TEXT,audio_file_path TEXT,address TEXT,lat REAL,lon REAL);
            CREATE TABLE global_keywords(keyword TEXT UNIQUE,talk_group_id TEXT);
            CREATE TABLE talk_groups(id TEXT PRIMARY KEY,hex TEXT,alpha_tag TEXT,mode TEXT,description TEXT,tag TEXT,county TEXT);
            CREATE TABLE audio_files(id INTEGER PRIMARY KEY AUTOINCREMENT,transcription_id INTEGER,audio_data BLOB,created_at DATETIME DEFAULT CURRENT_TIMESTAMP);
            INSERT INTO talk_groups VALUES('4005','FA5','MCFR 7A2 Disp','D','Fire Dispatch','Fire Dispatch','Montgomery');
            INSERT INTO transcriptions(talk_group_id,timestamp,transcription,audio_file_path,address,lat,lon) VALUES('4005',1744747519,'House fire','20250415_200519_Montgomery_County__MD_MCFR_7A2_Disp_TO_4005_FROM_63.mp3','1 Main St',39.1,-77.1);
            INSERT INTO audio_files(transcription_id,audio_data) VALUES(1,X'49443303000000');").unwrap();
        let cfg = ConfigStore::open(&new).unwrap();
        let db = Db::open(&new.join("scanner-map.db")).unwrap();
        // The database itself does as well as its folder.
        let said = import(&cfg, &db, &old.join("botdata.db"), &|_, _| ()).unwrap();
        assert!(said.contains("1 calls (1 with audio), 1 talkgroups"), "{said}");
        let call = db.read(|c| db::calls(c, "", &[])).unwrap().remove(0);
        assert_eq!((call.system_name.as_str(), call.tg_label.as_str(), call.started_at, call.has_audio), ("Montgomery County, MD", "MCFR 7A2 Disp", 1_744_747_519_000, true));
        assert!(call.placement.is_some() && call.incident_type.is_none());
        assert_eq!(cfg.get().web.upload_ports, [3306]);
    }

    #[test]
    fn the_old_admin_only_looks_on_where_somebody_is_admin_already() {
        let dir = tempfile::tempdir().unwrap();
        let old = Connection::open_in_memory().unwrap();
        old.execute_batch("CREATE TABLE users(id INTEGER PRIMARY KEY,username TEXT,password_hash TEXT,salt TEXT); INSERT INTO users VALUES(1,'admin','ab','s1'),(2,'guest','cd','s2');").unwrap();
        for (there, want) in [("", "admin admin,guest viewer"), ("INSERT INTO users(username,password_hash,role,created_at) VALUES('pat','x','admin',1)", "pat admin,admin viewer,guest viewer"), ("INSERT INTO users(username,password_hash,role,created_at) VALUES('admin','x','admin',1)", "admin admin,guest viewer")] {
            let db = Db::open(&dir.path().join(format!("{}.db", there.len()))).unwrap();
            db.write(|tx| Ok(tx.execute_batch(there)?)).unwrap();
            accounts(&old, &db).unwrap();
            accounts(&old, &db).unwrap();
            let users: Vec<String> = db.read(|c| Ok(c.prepare("SELECT username||' '||role FROM users ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
            assert_eq!(users.join(","), want);
        }
    }

    /// Made up, but in the shape the fork writes.
    #[test]
    fn brings_the_forks_additions_too() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(old.join("data")).unwrap();
        std::fs::create_dir_all(old.join("audio/pending-upload/2026/12/01/10")).unwrap();
        std::fs::write(old.join("audio/pending-upload/2026/12/01/10/w.mp3"), "ID3x").unwrap();
        std::fs::write(old.join("data/transcript_corrections.txt"), "# How it works: heard => correct\n\nTombo => Tomball  # a road\n^Area {n} => Edward {n}\n").unwrap();
        std::fs::write(old.join(".env"), "STORAGE_MODE=minio\nS3_ENDPOINT=https://s3.example.net\nS3_REGION=us-south\nS3_BUCKET_NAME=calls\nS3_ACCESS_KEY_ID=id\nS3_SECRET_ACCESS_KEY=secret\nAI_PROVIDER=openai\nOPENAI_BASE_URL=http://localhost:1234/v1\nOPENAI_MODEL=gemma\nOPENAI_NUM_CTX=32768\nOLLAMA_NUM_CTX=4096\nCAD_ENABLED=true\nCAD_TALK_GROUPS=txwarn:711\nENABLE_MAPPED_TALK_GROUPS=true\nMAPPED_TALK_GROUPS=711,900\nCAD_AGENCY_PREFIXES=MCFD=Montgomery|SMCFD=South Montgomery\nENABLE_SUMMARY_TALK_GROUPS=true\nSUMMARY_TALK_GROUPS=711,txwarn:900,5\nDISCORD_TOKEN=t\nPUBLIC_DOMAIN=scanner.example.net/\nENABLE_AUTH=true\nDISCORD_PINNED_CATEGORIES='Admin|Hooks Airport'\nTALK_GROUP_900=Montgomery County\n").unwrap();
        let key = "2026/12/01/10/20261201_100000_txwarn_Disp_TO_711_FROM_1001.m4a";
        let board = serde_json::json!({ "type": "CPR in progress", "address": "431 Sample Rd", "lat": 30.0, "lon": -95.5, "closedBy": "radio", "mergedInto": null,
            "units": [["E74", { "name": "Engine 74", "status": "clear", "at": 1_796_120_300, "agency": "Spring FD" }], ["R1001", { "name": "Radio 1001", "status": "on scene", "at": 1_796_120_100, "agency": null }]],
            "calls": [{ "id": 1, "timestamp": 1_796_120_000, "tgKey": "txwarn:711" }],
            "events": [{ "at": 1_796_120_000, "text": "opened: CPR in progress at 431 Sample Rd" }, { "at": 1_796_120_010, "text": "Engine 74 dispatched" }, { "at": 1_796_120_200, "text": "Engine 74 on scene" }, { "at": 1_796_120_200, "text": "status → on scene" }, { "at": 1_796_120_300, "text": "closed on the radio" }] }).to_string();
        let c = Connection::open(old.join("botdata.db")).unwrap();
        c.execute_batch("CREATE TABLE transcriptions(id INTEGER PRIMARY KEY,talk_group_id TEXT,system TEXT,timestamp INTEGER,transcription TEXT,audio_file_path TEXT,address TEXT,lat REAL,lon REAL,category TEXT,storage_key TEXT,storage_mode TEXT,src_list TEXT);
            CREATE TABLE talk_groups(id TEXT,system TEXT,hex TEXT,alpha_tag TEXT,mode TEXT,description TEXT,tag TEXT,county TEXT);
            CREATE TABLE radio_aliases(system TEXT,radio_id TEXT,alias TEXT);
            CREATE TABLE users(id INTEGER PRIMARY KEY,username TEXT,password_hash TEXT,salt TEXT);
            CREATE TABLE cad_incidents(id INTEGER PRIMARY KEY,opened INTEGER,updated INTEGER,closed INTEGER,priority TEXT,status TEXT,board TEXT,minor INTEGER,dropped INTEGER,changed INTEGER,data TEXT);
            INSERT INTO talk_groups VALUES('711','txwarn','','Disp','D','Dispatch','Fire Dispatch',''),('900','txwarn','','Other','D','Other','Fire-Tac','County - Fire/EMS'),('711','moco','','Elsewhere','D','Else','Law Dispatch','');
            INSERT INTO radio_aliases VALUES('txwarn','1001','SFD E74'),('txwarn','1002','');
            INSERT INTO users VALUES(1,'admin','ab','s1'),(2,'guest','cd','s2');").unwrap();
        let mut put = c.prepare("INSERT INTO transcriptions(id,talk_group_id,system,timestamp,transcription,storage_key,storage_mode,src_list) VALUES(?1,?2,'txwarn',?3,?4,?5,?6,?7)").unwrap();
        put.execute(params![1, "711", 1_796_120_000, "Engine 74, CPR", key, "minio", r#"[{"pos":0,"src":"1001","tag":"SFD E74"},{"pos":1.16,"src":"1002"}]"#]).unwrap();
        put.execute(params![2, "900", 1_796_120_001, "gone", None::<String>, "minio", None::<String>]).unwrap();
        put.execute(params![3, "900", 1_796_120_002, "waited", "2026/12/01/10/w.mp3", "pending", None::<String>]).unwrap();
        put.execute(params![4, "900", 1_796_120_003, "bad", "../../secret.mp3", "minio", None::<String>]).unwrap();
        drop(put);
        let mut put = c.prepare("INSERT INTO cad_incidents VALUES(?1,1796120000,1796120300,1796120300,'P1','closed','fire',0,?2,0,?3)").unwrap();
        for (id, dropped, data) in [(1, 0, board.as_str()), (2, 1, board.as_str()), (3, 0, "{broken"), (4, 0, r#"{"mergedInto":1}"#)] {
            put.execute(params![id, dropped, data]).unwrap();
        }
        drop(put);
        drop(c);

        let cfg = ConfigStore::open(&new).unwrap();
        let db = Db::open(&new.join("scanner-map.db")).unwrap();
        let said = import(&cfg, &db, &old, &|_, _| ()).unwrap();
        assert!(said.contains("4 calls (2 with audio)") && said.contains("Also 1 incidents, 1 radio names, 2 transcript fixes, 2 accounts.") && said.contains("1 recordings stay in the old bucket"), "{said}");
        import(&cfg, &db, &old, &|_, _| ()).unwrap();

        let calls = db.read(|c| db::calls(c, "ORDER BY c.id", &[])).unwrap();
        assert_eq!(calls.iter().map(|c| c.has_audio).collect::<Vec<_>>(), [true, false, true, false]);
        assert_eq!(calls[0].sources.iter().map(|s| (s.radio_id, s.pos_ms, s.alias.as_deref())).collect::<Vec<_>>(), [(1001, 0, Some("SFD E74")), (1002, 1160, None)]);
        let places: Vec<(Option<String>, String)> = db.read(|c| Ok(c.prepare("SELECT audio_path,audio_place FROM calls ORDER BY id")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)).unwrap();
        assert_eq!((places[0].0.as_deref(), places[0].1.as_str(), places[2].1.as_str()), (Some(key), "borrowed", "local"));

        let all = db.read(|c| db::incidents(c, "", &[])).unwrap();
        assert_eq!(all.len(), 1, "dropped, broken and merged ones stay behind, and a second run adds nothing");
        let i = &all[0];
        assert_eq!((i.incident_type.as_str(), i.priority.as_str(), i.close_reason.as_deref(), i.closed_at, i.call_count), ("Cpr in progress", "p1", Some("radio"), Some(1_796_120_300_000), 1));
        assert_eq!(i.units.iter().map(|u| (u.name.as_str(), u.dispatched_at, u.on_scene_at, u.cleared_at)).collect::<Vec<_>>(), [("Engine 74", Some(1_796_120_010_000), Some(1_796_120_200_000), Some(1_796_120_300_000))]);

        let on: Vec<(String, i64, bool, bool, bool, String)> = db.read(|c| Ok(c.prepare("SELECT s.key,t.tgid,t.transcribe,t.map,t.cad,t.area FROM talkgroups t JOIN systems s ON s.id=t.system_id ORDER BY 1 DESC,2")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?)).unwrap();
        assert_eq!(on, [("txwarn".into(), 711, true, true, true, String::new()), ("txwarn".into(), 900, true, true, false, "Montgomery County".into()), ("moco".into(), 711, true, true, false, String::new())]);
        let users: Vec<String> = db.read(|c| Ok(c.prepare("SELECT username||' '||role FROM users ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
        assert_eq!(users, ["admin admin", "guest viewer"]);

        let c = cfg.get();
        assert_eq!((c.ai.provider.as_str(), c.ai.url.as_str(), c.ai.model.as_str(), c.ai.context_tokens), ("openai", "http://localhost:1234/v1", "gemma", 32768));
        assert_eq!((c.storage.old_s3.bucket.as_str(), c.storage.old_s3.prefix.as_str(), c.storage.s3.prefix.as_str(), c.storage.place.as_str(), c.storage.audio_days), ("calls", "", "scanner-map-3", "s3", 0));
        assert_eq!(c.speech.corrections, ["Tombo => Tomball  # a road", "^Area {n} => Edward {n}"]);
        assert_eq!(c.cad.agency_prefixes[0].0, "SMCFD");
        assert!(!c.notify.discord.enabled, "the old bot may still be running");
        assert_eq!(c.notify.discord.organize.pinned, ["Admin", "Hooks Airport"]);
        let d = &c.notify.discord;
        assert!(d.talkgroup_channels && d.alerts_channel && d.summary_channel && d.commands && d.voice && !d.incident_channel);
        assert_eq!((d.organize.order.as_str(), d.audio.as_str(), d.message_style.as_str()), ("name", "link", "detailed"));
        assert_eq!((c.web.public_url.as_str(), c.web.access.as_str()), ("http://scanner.example.net", "login"));
        assert_eq!((address("https://a.b/"), address("localhost:85"), address("")), (Some("https://a.b".into()), None, None));
        let summed: Vec<String> = db.read(|d| Ok(d.prepare("SELECT s.key||':'||t.tgid FROM talkgroups t JOIN systems s ON s.id=t.system_id WHERE t.system_id||':'||t.tgid IN (SELECT value FROM json_each(?1)) ORDER BY 1")?.query_map([serde_json::to_string(&c.ai.summary_talkgroups)?], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).unwrap();
        assert_eq!(summed, ["moco:711", "txwarn:711", "txwarn:900"]);
    }

    #[test]
    fn brings_everything_once_and_leaves_the_old_folder_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(old.join("data")).unwrap();
        std::fs::create_dir_all(old.join("audio/2026")).unwrap();
        std::fs::write(old.join("audio/2026/a.mp3"), "ID3x").unwrap();
        std::fs::write(old.join("data/apikeys.json"), r#"[{"key":"$2b$10$abc","name":"Home"},{"key":"plain"}]"#).unwrap();
        std::fs::write(old.join(".env"), "MAP_CENTER_LAT=39.1\nMAP_CENTER_LON=\"-77.1\" \n# X=1\nBOT_PORT=3306 # upload\nLOCATIONIQ_API_KEY=k\n").unwrap();
        let c = Connection::open(old.join("botdata.db")).unwrap();
        c.execute_batch("CREATE TABLE transcriptions(id INTEGER PRIMARY KEY,talk_group_id TEXT,timestamp DATETIME,transcription TEXT,audio_file_path TEXT,address TEXT,lat REAL,lon REAL,category TEXT,summary TEXT);
            CREATE TABLE audio_files(id INTEGER PRIMARY KEY,transcription_id INTEGER,audio_data BLOB);
            CREATE TABLE talk_groups(id TEXT,hex TEXT,alpha_tag TEXT,mode TEXT,description TEXT,tag TEXT,county TEXT);
            CREATE TABLE global_keywords(keyword TEXT,talk_group_id TEXT);
            INSERT INTO global_keywords VALUES('shooting',NULL);
            INSERT INTO talk_groups VALUES('101','65','Fire 1','D','Fire Dispatch','Fire Dispatch','MoCo');
            INSERT INTO transcriptions VALUES(1,'101',1735689600,'Engine 1','2026/a.mp3','1 Main St',39.0,-77.0,'PERSON WITH A GUN','Man with a gun'),(2,'101','2025-01-01 00:00:05','Two',NULL,NULL,NULL,NULL,NULL,NULL),(3,'7',1735689700,'x','../../secret',NULL,NULL,NULL,NULL,NULL),(4,'101',1735689800,'y','2025\\01\\20250413_061358_Prince_George_s_County__MD_Fire_1_TO_101_FROM_49.mp3',NULL,NULL,NULL,'OTHER',NULL);
            INSERT INTO audio_files(transcription_id,audio_data) VALUES(2,X'52494646');").unwrap();
        drop(c);
        let cfg = ConfigStore::open(&new).unwrap();
        let db = Db::open(&new.join("scanner-map.db")).unwrap();
        let said = import(&cfg, &db, &old, &|_, _| ()).unwrap();
        assert!(said.contains("4 calls (2 with audio), 2 talkgroups, 1 recorder keys"), "{said}");
        import(&cfg, &db, &old, &|_, _| ()).unwrap();
        let calls = db.read(|c| db::calls(c, "ORDER BY c.id", &[])).unwrap();
        assert_eq!(calls.len(), 4, "a second run adds nothing");
        assert_eq!((calls[0].started_at, calls[1].started_at, calls[0].tg_label.as_str()), (1_735_689_600_000, 1_735_689_605_000, "Fire 1"));
        assert_eq!(calls[0].placement.as_ref().unwrap().label, "1 Main St");
        assert_eq!((calls[0].category.as_deref(), calls[0].incident_type.as_deref(), calls[0].summary.as_deref()), (Some("weapon"), Some("Person with a gun"), Some("Man with a gun")));
        assert_eq!((calls[3].system_name.as_str(), calls[3].sources[0].radio_id, calls[3].tg_label.as_str(), calls[3].incident_type.as_deref()), ("Prince George's County, MD", 49, "Fire 1", None));
        let c = cfg.get();
        assert_eq!(c.storage.audio_days, 0, "nothing old is deleted the first night");
        assert_eq!((c.site.lon, c.web.upload_ports.as_slice(), c.geo.locationiq_key.as_str()), (-77.1, &[3306u16][..], "k"));
    }
}
