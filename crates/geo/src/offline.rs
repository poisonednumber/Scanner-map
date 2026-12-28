//! `offline-map.db`: the background map of the covered counties, for when the internet is out.
//!
//! It comes from OpenFreeMap, whose terms allow this when a download has at most 3,000 tiles and 50 MB, uses at most
//! four requests at once, names the program, and is started by the user. So one call of [`Offline::save`] is one such
//! download and it only ever runs because somebody pressed a button. One press is meant to be enough: the whole area comes
//! first, then street detail where calls happen. What didn't fit can be added by pressing again.

use crate::plane::{self, Pt};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{StreamExt, stream};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sm_core::{Bus, now_ms};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

pub const HOME: &str = "https://tiles.openfreemap.org/";
/// A little under what is allowed, since the last few requests are already on their way when the limit is seen.
const MOST_REQUESTS: usize = 2_900;
const MOST_BYTES: u64 = 46_000_000;
const AT_ONCE: usize = 4;
const TRIES: u32 = 3;
/// The most detailed tiles there are. Closer views are drawn from these.
const DEEPEST: u8 = 14;
/// From this zoom on, tiles outside the counties' outlines are left out.
const FOLLOWS_OUTLINE: u8 = 10;
/// The two drawings the website uses, their symbols, and the letters of English and Western European names.
const DRAWINGS: [&str; 7] = ["styles/dark", "styles/bright", "planet", "sprites/ofm_f384/ofm.json", "sprites/ofm_f384/ofm.png", "sprites/ofm_f384/ofm@2x.json", "sprites/ofm_f384/ofm@2x.png"];
const FONTS: [&str; 3] = ["Noto Sans Regular", "Noto Sans Bold", "Noto Sans Italic"];
const LETTERS: [&str; 3] = ["0-255", "256-511", "8192-8447"];
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tiles (z INTEGER NOT NULL, x INTEGER NOT NULL, y INTEGER NOT NULL, at INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY (z, x, y));
CREATE TABLE IF NOT EXISTS files (name TEXT PRIMARY KEY, at INTEGER NOT NULL, data BLOB NOT NULL);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);";

type Tile = (u8, u32, u32);

/// What the map has to cover.
#[derive(Clone, Default)]
pub struct Cover {
    /// [west, south, east, north] of each county.
    pub boxes: Vec<[f64; 4]>,
    /// The counties' outlines, when the street data is there. Without them the boxes count.
    pub outlines: Vec<Vec<Vec<Pt>>>,
    /// Where calls were lately. The closest tiles are saved there first, and then around the center.
    pub busy: Vec<Pt>,
    pub center: Pt,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// Tiles the area has, tiles that are saved, and tiles the next download would get or renew.
    pub total: usize,
    pub saved: usize,
    pub due: usize,
    pub bytes: u64,
    /// Of the oldest tile.
    pub saved_at: Option<i64>,
    pub running: bool,
}

pub struct Offline {
    db: Mutex<Connection>,
    http: reqwest::Client,
    home: String,
    bus: Bus,
    running: AtomicBool,
}

struct Running<'a>(&'a AtomicBool);
impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// What one download has used up.
#[derive(Default)]
struct Spent {
    requests: usize,
    bytes: u64,
}
impl Spent {
    fn full(&self) -> bool {
        self.requests >= MOST_REQUESTS || self.bytes >= MOST_BYTES
    }
    fn add(&mut self, a: &Answer) {
        self.requests += a.requests;
        self.bytes += a.data.as_ref().map_or(0, |d| d.len() as u64);
    }
}
struct Answer {
    requests: usize,
    data: Result<Vec<u8>>,
}

impl Offline {
    pub fn open(path: &Path, bus: Bus) -> Result<Self> {
        Self::at(path, bus.clone(), HOME).or_else(|e| {
            use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
            // Only a copy of what the map server has, so a damaged file is no reason not to start.
            if !e.downcast_ref::<rusqlite::Error>().and_then(|e| e.sqlite_error_code()).is_some_and(|c| matches!(c, DatabaseCorrupt | NotADatabase)) {
                return Err(e);
            }
            tracing::warn!("The saved map is damaged and starts empty; it can be saved again in Settings");
            for ext in ["", "-wal", "-shm"] {
                let file = std::path::PathBuf::from(format!("{}{ext}", path.display()));
                if file.exists() {
                    std::fs::remove_file(file)?;
                }
            }
            Self::at(path, bus, HOME)
        })
    }
    /// With another server, for tests.
    pub fn at(path: &Path, bus: Bus, home: &str) -> Result<Self> {
        let c = Connection::open(path)?;
        c.busy_timeout(Duration::from_secs(10))?;
        c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        c.execute_batch(SCHEMA)?;
        // Tiles are kept as they come, packed, so the client must not unpack them.
        let http = reqwest::Client::builder().user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION"), " (+https://github.com/poisonednumber/Scanner-map)"))
            .gzip(false).connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(60)).build()?;
        Ok(Self { db: Mutex::new(c), http, home: home.into(), bus, running: AtomicBool::new(false) })
    }

    fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        f(&mut self.db.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// A saved piece by its address on the map server, like "planet/20260101/14/4700/6250.pbf". The version doesn't matter.
    pub fn piece(&self, path: &str) -> Result<Option<Vec<u8>>> {
        self.with(|c| Ok(match tile_of(path) {
            Some((z, x, y)) => c.query_row("SELECT data FROM tiles WHERE z=?1 AND x=?2 AND y=?3", params![z, x, y], |r| r.get(0)).optional()?,
            None => c.query_row("SELECT data FROM files WHERE name=?1", [path], |r| r.get(0)).optional()?,
        }))
    }

    pub fn status(&self, cover: &Cover) -> Result<Status> {
        let want = plan(cover);
        let (have, since) = self.have()?;
        let of_plan: Vec<Option<&i64>> = want.iter().map(|t| have.get(t)).collect();
        Ok(Status {
            total: want.len(),
            saved: of_plan.iter().flatten().count(),
            due: of_plan.iter().filter(|at| at.is_none_or(|at| *at < since)).count(),
            bytes: self.with(|c| Ok(c.query_row("SELECT (SELECT COALESCE(SUM(LENGTH(data)),0) FROM tiles)+(SELECT COALESCE(SUM(LENGTH(data)),0) FROM files)", [], |r| r.get(0))?))?,
            saved_at: of_plan.iter().flatten().map(|at| **at).min(),
            running: self.running.load(Ordering::Acquire),
        })
    }

    /// Every saved tile and when, and the moment before which tiles are to be renewed.
    fn have(&self) -> Result<(HashMap<Tile, i64>, i64)> {
        self.with(|c| {
            let since = c.query_row("SELECT value FROM meta WHERE key='since'", [], |r| r.get(0)).optional()?.unwrap_or(0);
            let have = c.prepare_cached("SELECT z,x,y,at FROM tiles")?.query_map([], |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?), r.get(3)?)))?.collect::<rusqlite::Result<_>>()?;
            Ok((have, since))
        })
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    /// One download: the next part of the area, or when all of it is there, the first part again to renew it.
    /// Call it only because a person asked for it.
    pub async fn save(&self, cover: &Cover) -> Result<()> {
        self.save_when(async { cover.clone() }).await
    }
    /// The same, once it is known what to cover.
    pub async fn save_when(&self, cover: impl Future<Output = Cover>) -> Result<()> {
        ensure!(!self.running.swap(true, Ordering::AcqRel), "the map is already being saved");
        let _flag = Running(&self.running);
        let done = self.part(&cover.await).await;
        let label = match &done { Ok(true) => "The map is saved", Ok(false) => "The map is saved, with street detail for the busiest part", Err(_) => "The map couldn't be saved" };
        self.bus.finished("map", label, done.as_ref().err().map(|e| format!("{e:#}")));
        done.map(drop)
    }

    /// True when nothing is left.
    async fn part(&self, cover: &Cover) -> Result<bool> {
        let want = { let cover = cover.clone(); tokio::task::spawn_blocking(move || plan(&cover)).await? };
        ensure!(!want.is_empty(), "choose the counties to cover first");
        self.bus.progress("map", "Saving the map", Some(0.0));
        self.forget_outside(&want)?;
        let (have, mut since) = self.have()?;
        let due = |since: i64| want.iter().filter(|t| have.get(t).is_none_or(|at| *at < since)).copied().collect::<Vec<Tile>>();
        let mut todo = due(since);
        if todo.is_empty() {
            since = now_ms();
            self.with(|c| Ok(c.execute("INSERT INTO meta(key,value) VALUES('since',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [since])?))?;
            todo = due(since);
        }
        let mut spent = Spent::default();
        self.drawings(since, &mut spent).await?;
        let template = self.tile_address()?;
        let share = todo.len().min(MOST_REQUESTS);
        let mut left = todo.len();
        let mut queue = stream::iter(todo).map(|t| { let url = template.replace("{z}", &t.0.to_string()).replace("{x}", &t.1.to_string()).replace("{y}", &t.2.to_string()); async move { (t, self.fetch(&url).await) } });
        // Refilled by hand, so nothing more is asked for once the limit is reached.
        let mut flying = futures_util::stream::FuturesUnordered::new();
        loop {
            while flying.len() < AT_ONCE && !spent.full() && spent.requests + flying.len() < MOST_REQUESTS {
                let Some(next) = queue.next().await else { break };
                flying.push(next);
            }
            let Some(((z, x, y), answer)) = flying.next().await else { break };
            spent.add(&answer);
            let data = answer.data.context("the map server stopped answering; what was saved is kept, so try again later")?;
            self.with(|c| Ok(c.prepare_cached("INSERT INTO tiles(z,x,y,at,data) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(z,x,y) DO UPDATE SET at=excluded.at,data=excluded.data")?.execute(params![z, x, y, now_ms(), data])?))?;
            left -= 1;
            // Whichever limit is nearer says how far along it is.
            let done = (spent.requests as f32 / share as f32).max(spent.bytes as f32 / MOST_BYTES as f32);
            self.bus.progress("map", format!("Saving the map, {} MB", spent.bytes / 1_000_000), Some(done.min(1.0)));
        }
        Ok(left == 0)
    }

    /// Styles, symbols and letters. Few and small, so one after another.
    async fn drawings(&self, since: i64, spent: &mut Spent) -> Result<()> {
        let mut names: Vec<String> = DRAWINGS.map(String::from).to_vec();
        for font in FONTS {
            names.extend(LETTERS.map(|l| format!("fonts/{font}/{l}.pbf")));
        }
        for name in names {
            let at: Option<i64> = self.with(|c| Ok(c.query_row("SELECT at FROM files WHERE name=?1", [&name], |r| r.get(0)).optional()?))?;
            // The list of tiles names the newest version, and old versions go away.
            if name != "planet" && at.is_some_and(|at| at >= since) {
                continue;
            }
            let answer = self.fetch(&format!("{}{}", self.home, name.replace(' ', "%20"))).await;
            spent.add(&answer);
            let data = answer.data.context("the map server can't be reached; check the internet connection and try again")?;
            self.with(|c| Ok(c.execute("INSERT INTO files(name,at,data) VALUES(?1,?2,?3) ON CONFLICT(name) DO UPDATE SET at=excluded.at,data=excluded.data", params![name, now_ms(), data])?))?;
        }
        Ok(())
    }

    /// Where tiles are, from the map server's own description.
    fn tile_address(&self) -> Result<String> {
        let raw = self.piece("planet")?.unwrap_or_default();
        let v: serde_json::Value = serde_json::from_slice(&unpacked(raw)?).context("the map server sent something unexpected")?;
        let url = v["tiles"][0].as_str().unwrap_or_default();
        ensure!(url.starts_with(&self.home) && ["{z}", "{x}", "{y}"].iter().all(|p| url.contains(p)), "the map server sent something unexpected");
        Ok(url.into())
    }

    async fn fetch(&self, url: &str) -> Answer {
        let mut requests = 0;
        loop {
            requests += 1;
            match self.once(url).await {
                Ok(d) => return Answer { requests, data: Ok(d) },
                Err((again, e)) if !again || requests as u32 >= TRIES => return Answer { requests, data: Err(e) },
                Err(_) => tokio::time::sleep(Duration::from_secs(2 * requests as u64)).await,
            }
        }
    }
    /// On failure, whether asking again makes sense.
    async fn once(&self, url: &str) -> Result<Vec<u8>, (bool, anyhow::Error)> {
        let res = self.http.get(url).header("accept-encoding", "gzip").send().await.map_err(|e| (true, e.into()))?;
        match res.status().as_u16() {
            // Open sea has no tile.
            204 | 404 => return Ok(vec![]),
            200 => {}
            s => return Err((s >= 500, anyhow::anyhow!("the map server answered with {s}"))),
        }
        Ok(res.bytes().await.map_err(|e| (true, e.into()))?.to_vec())
    }

    /// Drops tiles of counties no longer covered.
    fn forget_outside(&self, want: &[Tile]) -> Result<()> {
        let keep: std::collections::HashSet<&Tile> = want.iter().collect();
        let (have, _) = self.have()?;
        self.with(|c| {
            let tx = c.transaction()?;
            for (z, x, y) in have.keys().filter(|t| !keep.contains(t)) {
                tx.prepare_cached("DELETE FROM tiles WHERE z=?1 AND x=?2 AND y=?3")?.execute(params![z, x, y])?;
            }
            Ok(tx.commit()?)
        })
    }

    pub fn delete(&self) -> Result<()> {
        if self.is_running() {
            bail!("the map is being saved right now");
        }
        self.with(|c| Ok(c.execute_batch("DELETE FROM tiles; DELETE FROM files; DELETE FROM meta; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?))
    }
}

/// Text files may come packed too.
pub fn is_packed(data: &[u8]) -> bool {
    data.starts_with(&[0x1f, 0x8b])
}
fn unpacked(data: Vec<u8>) -> Result<Vec<u8>> {
    if !is_packed(&data) {
        return Ok(data);
    }
    let mut out = vec![];
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&data[..]), &mut out)?;
    Ok(out)
}

fn tile_of(path: &str) -> Option<Tile> {
    let mut p = path.strip_prefix("planet/")?.strip_suffix(".pbf")?.split('/').skip(1);
    let t = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
    p.next().is_none().then_some(t)
}

/// The tile a point is on, at a zoom.
fn tile_at((lat, lon): Pt, z: u8) -> (u32, u32) {
    let n = f64::from(1u32 << z);
    let (x, y) = ((lon + 180.0) / 360.0 * n, (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n);
    (x.clamp(0.0, n - 1.0) as u32, y.clamp(0.0, n - 1.0) as u32)
}
fn corner((z, x, y): Tile) -> Pt {
    let n = f64::from(1u32 << z);
    ((std::f64::consts::PI * (1.0 - 2.0 * f64::from(y) / n)).sinh().atan().to_degrees(), f64::from(x) / n * 360.0 - 180.0)
}

/// Every tile of the area: the whole view first, then closer and closer, and the closest where most calls are.
fn plan(cover: &Cover) -> Vec<Tile> {
    let mut out = vec![];
    // Most tiles are nowhere near most outlines, and a box tells that faster.
    let around: Vec<[f64; 4]> = cover.outlines.iter().map(|o| o.iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)])).collect();
    for z in 0..=DEEPEST {
        let mut layer = std::collections::BTreeSet::new();
        let mut calls: HashMap<(u32, u32), usize> = HashMap::new();
        for p in cover.busy.iter().filter(|_| z == DEEPEST) {
            *calls.entry(tile_at(*p, z)).or_default() += 1;
        }
        for b in &cover.boxes {
            let ((x0, y0), (x1, y1)) = (tile_at((b[3], b[0]), z), tile_at((b[1], b[2]), z));
            layer.extend((x0..=x1).flat_map(|x| (y0..=y1).map(move |y| (z, x, y))));
        }
        let mut near: Vec<(usize, f64, Tile)> = layer.into_iter().filter_map(|t| {
            let (a, b) = (corner(t), corner((t.0, t.1 + 1, t.2 + 1)));
            let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let reach = plane::dist(a, b) / 2.0;
            let wanted = z < FOLLOWS_OUTLINE || cover.outlines.is_empty() || cover.outlines.iter().zip(&around).any(|(o, s)| b.0 <= s[2] && a.0 >= s[0] && b.1 >= s[1] && a.1 <= s[3] && plane::dist_to_area(middle, o) <= reach);
            wanted.then(|| (calls.get(&(t.1, t.2)).copied().unwrap_or(0), plane::dist(cover.center, middle), t))
        }).collect();
        near.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.total_cmp(&b.1)));
        out.extend(near.into_iter().map(|(_, _, t)| t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_goes_from_the_whole_view_to_the_streets_and_keeps_to_the_outline() {
        let boxes = vec![[-72.80, 41.70, -72.60, 41.85]];
        let whole = plan(&Cover { boxes: boxes.clone(), center: (41.77, -72.7), ..Default::default() });
        assert_eq!(whole[0], (0, 0, 0));
        assert!(whole.windows(2).all(|w| w[0].0 <= w[1].0), "zooms in order");
        let (x, y) = tile_at((41.77, -72.7), 14);
        assert!(whole.contains(&(14, x, y)));
        let first = whole.iter().find(|t| t.0 == 14).unwrap();
        assert!(first.1.abs_diff(x) <= 1 && first.2.abs_diff(y) <= 1, "the middle comes first");
        let busy = plan(&Cover { boxes: boxes.clone(), center: (41.77, -72.7), busy: vec![(41.84, -72.62); 3], ..Default::default() });
        let (x, y) = tile_at((41.84, -72.62), 14);
        assert_eq!(busy.iter().find(|t| t.0 == 14), Some(&(14, x, y)), "calls go before the middle");
        // Only the western half.
        let half = vec![vec![(41.70, -72.80), (41.85, -72.80), (41.85, -72.70), (41.70, -72.70), (41.70, -72.80)]];
        let less = plan(&Cover { boxes, outlines: vec![half], center: (41.77, -72.7), ..Default::default() });
        let close = |p: &[Tile]| p.iter().filter(|t| t.0 == 14).count();
        assert!(close(&less) < close(&whole) * 3 / 4 && close(&less) > 0);
        let (east, _) = tile_at((41.77, -72.61), 14);
        assert!(!less.iter().any(|t| t.0 == 14 && t.1 == east));
    }

    #[test]
    fn a_damaged_file_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.db");
        std::fs::write(&path, vec![b'x'; 8192]).unwrap();
        let m = Offline::open(&path, Bus::default()).unwrap();
        assert!(m.piece("planet").unwrap().is_none());
    }

    #[test]
    fn a_tile_is_found_whatever_version_it_is_asked_with() {
        assert_eq!(tile_of("planet/20260101_x/14/4700/6250.pbf"), Some((14, 4700, 6250)));
        for odd in ["planet", "planet/v/14/4700.pbf", "planet/v/14/1/2/3.pbf", "styles/dark", "planet/v/14/-1/2.pbf"] {
            assert_eq!(tile_of(odd), None, "{odd}");
        }
    }
}
