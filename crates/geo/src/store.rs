//! `gazetteer.db`: streets, address ranges, address points, places, exits and towns for the covered counties.
//! Everything in it is downloaded data and can be rebuilt; what people corrected lives in the main database.

use crate::plane::{Pt, pack, unpack};
use crate::street::Name;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// Raised when the layout changes; the file is then rebuilt from the sources.
const VERSION: i64 = 1;
/// How street names are read. Raised when some maps have to be read again, which the old ones do until then.
const NAMES: i64 = 1;
/// Before streets like "200 N" were known, all four of a number became one highway: "# 200". More than this many of those are streets.
const GRID_TOWN: i64 = 40;
const SCHEMA: &str = "
CREATE TABLE areas (fips TEXT PRIMARY KEY, name TEXT NOT NULL, state TEXT NOT NULL, built_at INTEGER NOT NULL, osm INTEGER NOT NULL, note TEXT, outline BLOB);
CREATE TABLE roads (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, class INTEGER NOT NULL DEFAULT 9, lat REAL, lon REAL, metres REAL NOT NULL DEFAULT 0);
CREATE TABLE lines (road_id INTEGER NOT NULL, fips TEXT NOT NULL, geom BLOB NOT NULL);
CREATE INDEX lines_road ON lines(road_id);
CREATE TABLE ranges (road_id INTEGER NOT NULL, fips TEXT NOT NULL, side INTEGER NOT NULL, a INTEGER NOT NULL, b INTEGER NOT NULL, geom BLOB NOT NULL);
CREATE INDEX ranges_road ON ranges(road_id);
CREATE TABLE points (road_id INTEGER NOT NULL, num INTEGER NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, fips TEXT NOT NULL, PRIMARY KEY (road_id, num, lat, lon)) WITHOUT ROWID;
CREATE TABLE places (id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, address TEXT, fips TEXT NOT NULL);
CREATE TABLE exits (route TEXT NOT NULL, num TEXT NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, fips TEXT NOT NULL);
CREATE TABLE towns (name TEXT NOT NULL, lat REAL NOT NULL, lon REAL NOT NULL, outline BLOB, fips TEXT NOT NULL);
CREATE TABLE aliases (a INTEGER NOT NULL, b INTEGER NOT NULL, fips TEXT NOT NULL, PRIMARY KEY (a, b)) WITHOUT ROWID;
CREATE TABLE online (query TEXT PRIMARY KEY, answer TEXT NOT NULL, at INTEGER NOT NULL) WITHOUT ROWID;";

pub struct Store(Mutex<Connection>);

pub struct RangeRow {
    /// 0 left of the line's direction, 1 right.
    pub side: i64,
    pub a: i64,
    pub b: i64,
    pub line: Vec<Pt>,
}
pub struct Road {
    pub id: i64,
    pub label: String,
    pub name: Name,
    /// 1 motorway .. 9 unknown
    pub class: i64,
    /// A point about halfway along, and the length in metres.
    pub mid: Pt,
    pub metres: f64,
}
pub struct PlaceRow {
    pub name: String,
    /// The name prepared for comparing.
    pub key: crate::places::Key,
    pub kind: String,
    pub at: Pt,
    pub address: Option<String>,
}
pub struct Town {
    pub name: String,
    pub at: Pt,
    pub rings: Vec<Vec<Pt>>,
}
pub struct Exit {
    pub route: String,
    pub num: String,
    pub at: Pt,
}
/// What is kept in memory: names only, a few MB for a large county.
#[derive(Default)]
pub struct Index {
    pub roads: Vec<Road>,
    pub places: Vec<PlaceRow>,
    pub towns: Vec<Town>,
    pub exits: Vec<Exit>,
    pub aliases: HashMap<i64, Vec<i64>>,
    pub outlines: Vec<Vec<Vec<Pt>>>,
    /// The outlines' counties, in the same order: "Montgomery County".
    pub counties: Vec<String>,
}

pub fn pack_rings(rings: &[Vec<Pt>]) -> Vec<u8> {
    rings.iter().flat_map(|r| { let p = pack(r); (p.len() as u32).to_le_bytes().into_iter().chain(p).collect::<Vec<_>>() }).collect()
}
fn unpack_rings(mut b: &[u8]) -> Vec<Vec<Pt>> {
    let mut out = vec![];
    while b.len() >= 4 {
        let n = (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize).min(b.len() - 4);
        out.push(unpack(&b[4..4 + n]));
        b = &b[4 + n..];
    }
    out
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let open = || -> Result<Connection> {
            let c = Connection::open(path)?;
            c.busy_timeout(std::time::Duration::from_secs(10))?;
            c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-16000;")?;
            Ok(c)
        };
        let mut c = open()?;
        let version: i64 = c.pragma_query_value(None, "user_version", |r| r.get(0))?;
        if version != VERSION {
            if version != 0 {
                drop(c);
                for ext in ["", "-wal", "-shm"] {
                    let p = format!("{}{ext}", path.display());
                    if Path::new(&p).exists() {
                        std::fs::remove_file(p)?;
                    }
                }
                c = open()?;
            }
            let tx = c.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", VERSION)?;
            tx.commit()?;
        }
        let names: i64 = c.pragma_query_value(None, "application_id", |r| r.get(0))?;
        if names != NAMES {
            c.execute("UPDATE areas SET built_at=0 WHERE (SELECT COUNT(*) FROM roads WHERE key GLOB '# [0-9]*')>?1", [GRID_TOWN])?;
            c.pragma_update(None, "application_id", NAMES)?;
        }
        Ok(Self(Mutex::new(c)))
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn index(&self) -> Result<Index> {
        self.with(|c| {
            let mut ix = Index::default();
            let mut q = c.prepare("SELECT id,name,class,lat,lon,metres FROM roads")?;
            ix.roads = q.query_map([], |r| { let label: String = r.get(1)?; Ok(Road { id: r.get(0)?, name: Name::mapped(&label), label, class: r.get(2)?, mid: (r.get::<_, Option<f64>>(3)?.unwrap_or(0.0), r.get::<_, Option<f64>>(4)?.unwrap_or(0.0)), metres: r.get(5)? }) })?.collect::<rusqlite::Result<_>>()?;
            let mut q = c.prepare("SELECT name,kind,lat,lon,address FROM places")?;
            ix.places = q.query_map([], |r| { let (name, kind): (String, String) = (r.get(0)?, r.get(1)?); Ok(PlaceRow { key: crate::places::Key::new(&name, &kind), name, kind, at: (r.get(2)?, r.get(3)?), address: r.get(4)? }) })?.collect::<rusqlite::Result<_>>()?;
            let mut q = c.prepare("SELECT name,lat,lon,outline FROM towns")?;
            ix.towns = q.query_map([], |r| Ok(Town { name: r.get(0)?, at: (r.get(1)?, r.get(2)?), rings: r.get::<_, Option<Vec<u8>>>(3)?.map(|b| unpack_rings(&b)).unwrap_or_default() }))?.collect::<rusqlite::Result<_>>()?;
            let mut q = c.prepare("SELECT route,num,lat,lon FROM exits")?;
            ix.exits = q.query_map([], |r| Ok(Exit { route: r.get(0)?, num: r.get(1)?, at: (r.get(2)?, r.get(3)?) }))?.collect::<rusqlite::Result<_>>()?;
            let mut q = c.prepare("SELECT a,b FROM aliases")?;
            for pair in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
                let (a, b) = pair?;
                ix.aliases.entry(a).or_default().push(b);
                ix.aliases.entry(b).or_default().push(a);
            }
            let mut q = c.prepare("SELECT outline,name FROM areas WHERE outline IS NOT NULL ORDER BY fips")?;
            let areas = q.query_map([], |r| Ok((unpack_rings(&r.get::<_, Vec<u8>>(0)?), r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            (ix.outlines, ix.counties) = areas.into_iter().unzip();
            Ok(ix)
        })
    }

    pub fn ranges(&self, road: i64) -> Result<Vec<RangeRow>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT side,a,b,geom FROM ranges WHERE road_id=?1")?;
            Ok(q.query_map([road], |r| Ok(RangeRow { side: r.get(0)?, a: r.get(1)?, b: r.get(2)?, line: unpack(&r.get::<_, Vec<u8>>(3)?) }))?.collect::<rusqlite::Result<_>>()?)
        })
    }
    pub fn lines(&self, road: i64) -> Result<Vec<Vec<Pt>>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT geom FROM lines WHERE road_id=?1")?;
            Ok(q.query_map([road], |r| Ok(unpack(&r.get::<_, Vec<u8>>(0)?)))?.collect::<rusqlite::Result<_>>()?)
        })
    }
    pub fn points(&self, road: i64, num: i64) -> Result<Vec<Pt>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT lat,lon FROM points WHERE road_id=?1 AND num=?2")?;
            Ok(q.query_map([road, num], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Every mapped house number on a road.
    pub fn mapped(&self, road: i64) -> Result<Vec<(i64, Pt)>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT num,lat,lon FROM points WHERE road_id=?1")?;
            Ok(q.query_map([road], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Lowest and highest known house number on a road, and how many are known.
    pub fn numbers(&self, road: i64) -> Result<Option<(i64, i64, i64)>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT min(lo),max(hi),sum(n) FROM (SELECT min(num) lo,max(num) hi,count(*) n FROM points WHERE road_id=?1
                UNION ALL SELECT min(min(a,b)),max(max(a,b)),count(*)*2 FROM ranges WHERE road_id=?1)")?;
            Ok(q.query_row([road], |r| Ok(r.get::<_, Option<i64>>(0)?.zip(r.get::<_, Option<i64>>(1)?).zip(r.get::<_, Option<i64>>(2)?)))?.map(|((lo, hi), n)| (lo, hi, n)))
        })
    }

    /// The mapped buildings either side of a number that isn't mapped itself, on the same side of the street when known.
    #[allow(clippy::type_complexity)]
    pub fn beside(&self, road: i64, num: i64, reach: i64) -> Result<Option<((i64, Pt), (i64, Pt))>> {
        self.with(|c| {
            let mut q = c.prepare_cached("SELECT num,lat,lon FROM points WHERE road_id=?1 AND num BETWEEN ?2 AND ?3 ORDER BY num")?;
            let near: Vec<(i64, Pt)> = q.query_map([road, num - reach, num + reach], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?.collect::<rusqlite::Result<_>>()?;
            let pick = |parity: bool| {
                let ok = |n: i64| !parity || n % 2 == num % 2;
                let below = near.iter().rfind(|p| p.0 < num && ok(p.0))?;
                let above = near.iter().find(|p| p.0 > num && ok(p.0))?;
                Some((*below, *above))
            };
            Ok(pick(true).or_else(|| pick(false)))
        })
    }

    pub fn online_cached(&self, key: &str, newer_than: i64) -> Result<Option<String>> {
        self.with(|c| Ok(c.query_row("SELECT answer FROM online WHERE query=?1 AND at>?2", params![key, newer_than], |r| r.get(0)).optional()?))
    }
    pub fn cache_online(&self, key: &str, answer: &str, at: i64) -> Result<()> {
        self.with(|c| {
            c.execute("INSERT OR REPLACE INTO online(query,answer,at) VALUES(?1,?2,?3)", params![key, answer, at])?;
            Ok(())
        })
    }
}
