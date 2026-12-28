//! Turns the downloads into gazetteer rows for one county.

use crate::counties::{self, Outline};
use crate::plane::{self, Pt};
use crate::shp::{Parts, ShapeFile};
use crate::store::{Store, pack_rings};
use crate::street::Street;
use crate::fetch;
use anyhow::{Context, Result};
use rusqlite::{Transaction, params};
use serde_json::Value;
use sm_core::config::County;
use std::collections::{HashMap, HashSet};

/// Map items this far outside the county line are kept: border roads and the far side of junctions.
const MARGIN_M: f64 = 800.0;
/// Road names no county uses any more.
pub const DROP_ORPHANS: &str = "DELETE FROM roads WHERE id NOT IN (SELECT road_id FROM lines) AND id NOT IN (SELECT road_id FROM ranges) AND id NOT IN (SELECT road_id FROM points);";

/// State-wide files, shared by the counties of one build.
#[derive(Default)]
pub struct StateFiles(HashMap<String, std::sync::Arc<(ShapeFile, ShapeFile)>>);

struct Osm {
    points: Vec<String>,
    places: Vec<Value>,
    roads: Vec<Value>,
}

pub fn road_key(s: &Street) -> String {
    match &s.route {
        Some((class, n)) => format!("#{class} {n}"),
        None => format!("{}|{}|{}", s.dir, s.core, s.kind),
    }
}

fn flip(parts: &Parts) -> Vec<Vec<Pt>> {
    parts.iter().map(|p| p.iter().map(|(x, y)| (*y, *x)).collect()).collect()
}

/// Downloads and stores one county. `step` reports 0..1 within this county.
pub async fn county(http: &reqwest::Client, store: &std::sync::Arc<Store>, c: &County, states: &mut StateFiles, step: &(dyn Fn(f32, &str) + Sync)) -> Result<()> {
    step(0.02, "Finding the county line");
    let outline = counties::outline(http, &c.fips).await?;
    step(0.08, "Downloading streets and house numbers");
    let (ranges, roads) = tokio::try_join!(fetch::tiger(http, "ADDRFEAT", &c.fips), fetch::tiger(http, "ROADS", &c.fips))?;
    let state = c.fips[..2].to_string();
    if !states.0.contains_key(&state) {
        step(0.25, "Downloading towns and landmarks");
        let (towns, marks) = tokio::try_join!(fetch::tiger(http, "PLACE", &state), fetch::tiger(http, "POINTLM", &state))?;
        let both = tokio::task::spawn_blocking(move || anyhow::Ok((ShapeFile::from_zip(towns)?, ShapeFile::from_zip(marks)?))).await??;
        states.0.insert(state.clone(), std::sync::Arc::new(both));
    }
    step(0.35, "Downloading places and buildings from OpenStreetMap");
    let osm = osm(http, outline.county.bbox).await;
    if let Err(e) = &osm {
        tracing::warn!("OpenStreetMap data for {} is unavailable, using Census data only: {e:#}", c.name);
    }
    step(0.65, "Building the street index");
    let (store, statewide) = (store.clone(), states.0[&state].clone());
    tokio::task::spawn_blocking(move || {
        let (ranges, roads) = (ShapeFile::from_zip(ranges)?, ShapeFile::from_zip(roads)?);
        store.with(|conn| {
            let tx = conn.transaction()?;
            write(&tx, &outline, &ranges, &roads, &statewide, osm.as_ref().ok())?;
            tx.execute("INSERT OR REPLACE INTO areas(fips,name,state,built_at,osm,note,outline) VALUES(?1,?2,?3,?4,?5,?6,?7)", params![
                outline.county.fips, outline.county.name, outline.county.state, sm_core::now_ms(), osm.is_ok(),
                osm.as_ref().err().map(|_| "OpenStreetMap couldn't be reached, so businesses and exact buildings are missing. Rebuild later to add them."),
                pack_rings(&outline.rings)])?;
            tx.commit()?;
            Ok(())
        })
    }).await??;
    step(1.0, "Done");
    Ok(())
}

async fn osm(http: &reqwest::Client, bbox: [f64; 4]) -> Result<Osm> {
    let places = "(nwr[\"name\"][~\"^(amenity|shop|leisure|tourism|office|healthcare|aeroway|railway|historic|emergency|public_transport)$\"~\".\"]({b});nwr[\"name\"][\"landuse\"~\"^(residential|retail|commercial|cemetery|industrial)$\"]({b});nwr[\"name\"][\"building\"]({b});nwr[!\"name\"][\"ref\"][\"amenity\"~\"^(fire_station|police)$\"]({b}););out center tags;";
    let roads = "(way[\"highway\"][\"ref\"]({b});way[\"highway\"][\"name\"]({b});node[\"highway\"=\"motorway_junction\"][\"ref\"]({b});node[\"place\"~\"^(town|city|village|suburb|neighbourhood|hamlet)$\"][\"name\"]({b}););out tags geom;";
    let json = |texts: Vec<String>| -> Result<Vec<Value>> {
        let (mut seen, mut all) = (HashSet::new(), vec![]);
        for t in texts {
            let mut v: Value = serde_json::from_str(&t).context("unreadable map data")?;
            for e in v["elements"].as_array_mut().map(std::mem::take).unwrap_or_default() {
                if seen.insert((e["type"].as_str().unwrap_or("").to_string(), e["id"].as_i64())) {
                    all.push(e);
                }
            }
        }
        Ok(all)
    };
    // One after another: the servers are free and shared.
    let points = fetch::overpass(http, "[out:csv(\"addr:housenumber\",\"addr:street\",::lat,::lon;false)][timeout:240];", "nwr[\"addr:housenumber\"][\"addr:street\"]({b});out center;", bbox).await?;
    let places = json(fetch::overpass(http, "[out:json][timeout:240];", places, bbox).await?)?;
    let roads = json(fetch::overpass(http, "[out:json][timeout:240];", roads, bbox).await?)?;
    Ok(Osm { points, places, roads })
}

/// Gives each distinct street one id, whatever way its name is written.
struct Roads<'a> {
    tx: &'a Transaction<'a>,
    ids: HashMap<String, i64>,
}
impl Roads<'_> {
    fn id(&mut self, name: &str, class: i64) -> Result<Option<i64>> {
        let s = Street::mapped(name);
        if s.is_empty() {
            return Ok(None);
        }
        let key = road_key(&s);
        if let Some(id) = self.ids.get(&key) {
            return Ok(Some(*id));
        }
        let label = match &s.route {
            Some(("i", n)) => format!("I-{n}"),
            Some(("us", n)) => format!("US {n}"),
            Some(("co", n)) => format!("County Rd {n}"),
            Some(("fm", n)) => format!("FM {n}"),
            Some((_, n)) => format!("Route {n}"),
            None => name.trim().to_string(),
        };
        self.tx.prepare_cached("INSERT INTO roads(key,name,class) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET class=MIN(class,excluded.class)")?.execute(params![key, label, class])?;
        let id = self.tx.prepare_cached("SELECT id FROM roads WHERE key=?1")?.query_row([&key], |r| r.get(0))?;
        self.ids.insert(key, id);
        Ok(Some(id))
    }
}

fn write(tx: &Transaction, o: &Outline, ranges: &ShapeFile, lines: &ShapeFile, state: &(ShapeFile, ShapeFile), osm: Option<&Osm>) -> Result<()> {
    let fips = o.county.fips.as_str();
    for t in ["lines", "ranges", "points", "places", "exits", "towns", "aliases"] {
        tx.execute(&format!("DELETE FROM {t} WHERE fips=?1"), [fips])?;
    }
    let near = |p: Pt| p.0 > o.county.bbox[1] - 0.01 && p.0 < o.county.bbox[3] + 0.01 && plane::dist_to_area(p, &o.rings) < MARGIN_M;
    let mut roads = Roads { tx, ids: HashMap::new() };
    let mut fail = Ok(());
    let mut keep = |r: Result<()>| if fail.is_ok() { fail = r };

    lines.each(|i, parts| keep((|| {
        let class = match lines.table.get(i, "MTFCC") { "S1100" => 1, "S1200" => 3, "S1400" => 6, "S1630" => 7, "S1640" => 7, "S1740" => 8, _ => 9 };
        let Some(id) = roads.id(lines.table.get(i, "FULLNAME"), class)? else { return Ok(()) };
        for p in flip(&parts) {
            tx.prepare_cached("INSERT INTO lines(road_id,fips,geom) VALUES(?1,?2,?3)")?.execute(params![id, fips, plane::pack(&p)])?;
        }
        Ok(())
    })()));
    let have_lines: HashSet<i64> = roads.ids.values().copied().collect();

    ranges.each(|i, parts| keep((|| {
        let t = &ranges.table;
        let Some(id) = roads.id(t.get(i, "FULLNAME"), 9)? else { return Ok(()) };
        let Some(line) = flip(&parts).into_iter().next().filter(|l| l.len() > 1) else { return Ok(()) };
        let geom = plane::pack(&line);
        for (side, from, to) in [(0, "LFROMHN", "LTOHN"), (1, "RFROMHN", "RTOHN")] {
            // Hyphenated numbers (Queens: "86-30") are read out without the hyphen.
            let n = |f: &str| t.get(i, f).replace('-', "").parse::<i64>().ok();
            if let (Some(a), Some(b)) = (n(from), n(to)) {
                tx.prepare_cached("INSERT INTO ranges(road_id,fips,side,a,b,geom) VALUES(?1,?2,?3,?4,?5,?6)")?.execute(params![id, fips, side, a, b, geom])?;
            }
        }
        Ok(())
    })()));

    state.0.each(|i, parts| keep((|| {
        let (t, rings) = (&state.0.table, flip(&parts));
        let n = |f: &str| t.get(i, f).trim_start_matches('+').parse::<f64>().unwrap_or(0.0);
        let at = (n("INTPTLAT"), n("INTPTLON"));
        if near(at) || rings.iter().flatten().step_by(8).any(|p| near(*p)) {
            let rings: Vec<_> = rings.iter().map(|r| plane::simplify(r, 25.0)).collect();
            tx.execute("INSERT INTO towns(name,lat,lon,outline,fips) VALUES(?1,?2,?3,?4,?5)", params![t.get(i, "NAME"), at.0, at.1, pack_rings(&rings), fips])?;
        }
        Ok(())
    })()));
    if osm.is_none() {
        state.1.each(|i, parts| keep((|| {
            let (name, at) = (state.1.table.get(i, "FULLNAME"), (parts[0][0].1, parts[0][0].0));
            if !name.is_empty() && near(at) {
                let kind = match state.1.table.get(i, "MTFCC") { "K1231" => "hospital", "K2540" | "K2543" => "school", "K2193" => "fire_station", "K1236" | "K1237" => "prison", _ => "landmark" };
                place(tx, name, kind, at, None, fips)?;
            }
            Ok(())
        })()));
    }
    fail?;
    if let Some(osm) = osm {
        write_osm(tx, osm, fips, &near, &mut roads, &have_lines)?;
    }
    tx.execute_batch(DROP_ORPHANS)?;
    measure(tx)
}

fn place(tx: &Transaction, name: &str, kind: &str, at: Pt, address: Option<String>, fips: &str) -> Result<()> {
    tx.prepare_cached("INSERT INTO places(name,kind,lat,lon,address,fips) VALUES(?1,?2,?3,?4,?5,?6)")?.execute(params![name, kind, at.0, at.1, address, fips])?;
    Ok(())
}

fn write_osm(tx: &Transaction, osm: &Osm, fips: &str, near: &dyn Fn(Pt) -> bool, roads: &mut Roads, have_lines: &HashSet<i64>) -> Result<()> {
    // Outline tests are slow for half a million points, so they are answered per ~100 m cell.
    let mut cells: HashMap<(i32, i32), bool> = HashMap::new();
    let mut near_cell = |p: Pt| *cells.entry(((p.0 * 1000.0) as i32, (p.1 * 1000.0) as i32)).or_insert_with(|| near(p));
    for line in osm.points.iter().flat_map(|t| t.lines()) {
        let f: Vec<&str> = line.split('\t').collect();
        let [num, street, lat, lon] = f[..] else { continue };
        let (Ok(lat), Ok(lon)) = (lat.parse::<f64>(), lon.parse::<f64>()) else { continue };
        if !near_cell((lat, lon)) {
            continue;
        }
        if let Some(id) = roads.id(street, 9)? {
            // Rounded to about a metre, so units of one building collapse into one point.
            let r = |x: f64| (x * 1e5).round() / 1e5;
            for n in house_numbers(num) {
                tx.prepare_cached("INSERT OR IGNORE INTO points(road_id,num,lat,lon,fips) VALUES(?1,?2,?3,?4,?5)")?.execute(params![id, n, r(lat), r(lon), fips])?;
            }
        }
    }
    for e in &osm.places {
        let tag = |k: &str| e["tags"][k].as_str();
        let c = if e["type"] == "node" { e } else { &e["center"] };
        let (Some(name), Some(lat), Some(lon)) = (tag("name").map(String::from).or_else(|| by_number(&tag)), c["lat"].as_f64(), c["lon"].as_f64()) else { continue };
        let Some(kind) = kind_of(&tag) else { continue };
        if !near_cell((lat, lon)) {
            continue;
        }
        let address = tag("addr:street").map(|s| format!("{} {s}", tag("addr:housenumber").unwrap_or("")).trim().to_string());
        for n in [Some(name.as_str()), tag("alt_name"), tag("short_name"), tag("official_name"), tag("old_name")].into_iter().flatten().flat_map(|n| n.split(';')) {
            place(tx, n.trim(), kind, (lat, lon), address.clone(), fips)?;
        }
    }
    for e in &osm.roads {
        write_road(tx, e, fips, near, roads, have_lines)?;
    }
    Ok(())
}

fn write_road(tx: &Transaction, e: &Value, fips: &str, near: &dyn Fn(Pt) -> bool, roads: &mut Roads, have_lines: &HashSet<i64>) -> Result<()> {
    let tag = |k: &str| e["tags"][k].as_str();
    if e["type"] == "node" {
        let (Some(lat), Some(lon)) = (e["lat"].as_f64(), e["lon"].as_f64()) else { return Ok(()) };
        if !near((lat, lon)) {
            return Ok(());
        }
        if let Some(num) = tag("ref").filter(|_| tag("highway") == Some("motorway_junction")) {
            for n in num.split(';') {
                tx.execute("INSERT INTO exits(route,num,lat,lon,fips) VALUES('',?1,?2,?3,?4)", params![n.trim().to_uppercase(), lat, lon, fips])?;
            }
        } else if let Some(name) = tag("name") {
            tx.execute("INSERT INTO towns(name,lat,lon,outline,fips) SELECT ?1,?2,?3,NULL,?4 WHERE NOT EXISTS (SELECT 1 FROM towns WHERE name=?1 AND fips=?4)", params![name, lat, lon, fips])?;
        }
        return Ok(());
    }
    let line: Vec<Pt> = e["geometry"].as_array().into_iter().flatten().filter_map(|p| Some((p["lat"].as_f64()?, p["lon"].as_f64()?))).collect();
    if line.len() < 2 || !near(line[line.len() / 2]) {
        return Ok(());
    }
    let class = match tag("highway").unwrap_or("").trim_end_matches("_link") { "motorway" => 1, "trunk" => 2, "primary" => 3, "secondary" => 4, "tertiary" => 5, "residential" | "unclassified" => 6, _ => 8 };
    let named = tag("name").map(|n| roads.id(n, class)).transpose()?.flatten();
    let mut others = vec![];
    for r in tag("ref").into_iter().flat_map(|r| r.split(';')) {
        if Street::parse(r).route.is_some() && let Some(id) = roads.id(r, class)? {
            others.push(id);
        }
    }
    let geom = plane::pack(&plane::simplify(&line, 2.0));
    for id in others.iter().copied().chain(named.filter(|n| !have_lines.contains(n))) {
        tx.prepare_cached("INSERT INTO lines(road_id,fips,geom) VALUES(?1,?2,?3)")?.execute(params![id, fips, geom])?;
    }
    for alt in ["alt_name", "old_name", "name:en"].iter().filter_map(|k| tag(k)).flat_map(|n| n.split(';')) {
        others.extend(roads.id(alt, 9)?.filter(|_| named.is_some()));
        if let Some(id) = roads.id(alt, 9)?.filter(|i| !have_lines.contains(i)) {
            tx.prepare_cached("INSERT INTO lines(road_id,fips,geom) VALUES(?1,?2,?3)")?.execute(params![id, fips, geom])?;
        }
    }
    if let Some(n) = named {
        for o in others.into_iter().filter(|o| *o != n) {
            tx.prepare_cached("INSERT OR IGNORE INTO aliases(a,b,fips) VALUES(?1,?2,?3)")?.execute(params![n.min(o), n.max(o), fips])?;
        }
    }
    Ok(())
}

/// Mapped buildings carry "8630", "12B", "9431,9433", "16115-16165" (a run) or "86-30" (one number, Queens style).
fn house_numbers(text: &str) -> Vec<i64> {
    let lead = |s: &str| s.trim().chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i64>().ok().filter(|n| (1..1_000_000).contains(n));
    text.trim_matches('"').split([',', ';']).flat_map(|part| match part.split_once('-') {
        Some((a, b)) => match (lead(a), lead(b)) {
            (Some(x), Some(y)) if y > x && y - x < 200 && a.trim().len() > 2 => vec![x, y],
            (Some(_), Some(_)) => lead(&part.replace('-', "")).into_iter().collect(),
            (x, _) => x.into_iter().collect(),
        },
        None => lead(part).into_iter().collect(),
    }).collect()
}

/// Some stations are mapped with their number and no name.
fn by_number<'a>(tag: &dyn Fn(&str) -> Option<&'a str>) -> Option<String> {
    let what = match tag("amenity")? { "fire_station" => "Fire Station", "police" => "Police Station", _ => return None };
    tag("ref").map(|n| format!("{what} {n}"))
}

/// The most telling tag, or None for things nobody would be sent to.
fn kind_of<'a>(tag: &dyn Fn(&str) -> Option<&'a str>) -> Option<&'a str> {
    if let Some(a) = tag("amenity") {
        return (!matches!(a, "bench" | "waste_basket" | "parking_space" | "bicycle_parking" | "vending_machine" | "atm" | "letter_box" | "clock" | "fountain")).then_some(a);
    }
    for k in ["healthcare", "leisure", "tourism", "aeroway", "shop"] {
        if let Some(v) = tag(k) {
            return (!matches!(v, "artwork" | "information")).then_some(if k == "shop" { "shop" } else { v });
        }
    }
    if let Some(r) = tag("railway") {
        return matches!(r, "station" | "halt").then_some("station");
    }
    match tag("public_transport") {
        Some("station") => return Some("station"),
        Some(_) => return None,
        None => {}
    }
    if tag("office").is_some() {
        return Some("office");
    }
    if let Some(l) = tag("landuse") {
        return Some(if l == "residential" { "neighborhood" } else { l });
    }
    if let Some(b) = tag("building") {
        return Some(if matches!(b, "apartments" | "residential") { "apartments" } else { "building" });
    }
    tag("historic").and(Some("landmark"))
}

/// Length and a middle point per road, for vocabulary and street-only answers.
fn measure(tx: &Transaction) -> Result<()> {
    let mut sums: HashMap<i64, (f64, f64, Pt)> = HashMap::new();
    for sql in ["SELECT road_id,geom FROM lines", "SELECT road_id,geom FROM ranges WHERE road_id NOT IN (SELECT road_id FROM lines)"] {
        let mut q = tx.prepare(sql)?;
        for row in q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))? {
            let (id, geom) = row?;
            let line = plane::unpack(&geom);
            let len = plane::length(&line);
            let e = sums.entry(id).or_insert((0.0, -1.0, (0.0, 0.0)));
            e.0 += len;
            if len > e.1 {
                (e.1, e.2) = (len, line[line.len() / 2]);
            }
        }
    }
    for (id, (len, _, mid)) in sums {
        tx.prepare_cached("UPDATE roads SET metres=?2,lat=?3,lon=?4 WHERE id=?1")?.execute(params![id, len, mid.0, mid.1])?;
    }
    tx.execute("UPDATE roads SET (lat,lon)=(SELECT AVG(lat),AVG(lon) FROM points WHERE road_id=roads.id) WHERE lat IS NULL", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn house_numbers_as_mapped() {
        let h = super::house_numbers;
        assert_eq!((h("8630"), h("12B"), h("\"9431,9433,9435\""), h("16115-16165"), h("86-30"), h("x")), (vec![8630], vec![12], vec![9431, 9433, 9435], vec![16115, 16165], vec![8630], vec![]));
    }

    #[tokio::test]
    #[ignore = "downloads real data"]
    async fn census_alone_still_gives_a_useful_area() {
        let dead = std::net::SocketAddr::from(([127, 0, 0, 1], 9));
        let http = ["overpass-api.de", "overpass.kumi.systems", "overpass.private.coffee"].iter().fold(reqwest::Client::builder(), |b, h| b.resolve(h, dead)).build().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(crate::store::Store::open(&dir.path().join("g.db")).unwrap());
        let c = sm_core::config::County { fips: "24031".into(), name: "Montgomery".into(), ..Default::default() };
        super::county(&http, &store, &c, &mut Default::default(), &|_, _| ()).await.unwrap();
        let ix = store.index().unwrap();
        println!("{} roads, {} places, {} towns", ix.roads.len(), ix.places.len(), ix.towns.len());
        assert!(ix.roads.len() > 5000 && ix.places.len() > 100 && ix.towns.len() > 40);
    }
}
