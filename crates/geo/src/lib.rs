//! Turns spoken locations into points. Local street data answers almost everything in milliseconds and
//! offline; online services fill gaps. See docs/ARCHITECTURE.md.

mod aid;
mod around;
pub mod boxes;
pub mod build;
pub mod counties;
pub mod fetch;
pub mod grid;
pub mod offline;
mod online;
mod parse;
mod places;
mod plane;
mod resolve;
mod shp;
mod sound;
mod stations;
pub mod store;
pub mod street;
pub mod words;

pub use parse::mention as parse_mention;

use anyhow::{Context, Result, ensure};
use resolve::Resolver;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sm_core::config::County;
use sm_core::{Bus, ConfigStore, Db, GeoMethod, LocationMention, Placement, PlacementAlt, Service, now_ms};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};
pub use stations::Station;
use store::{Index, Store};

/// A second place that fits this well makes the first one a guess.
const TORN: f64 = 0.75;
/// A county built this recently is not downloaded again when another one is added or a build is resumed.
const FRESH_MS: i64 = 30 * 60_000;

#[derive(Debug, Clone, Default)]
pub struct GeoQuery {
    pub mention: LocationMention,
    pub transcript: String,
    pub area: String,
    pub service: Service,
    /// How sure the speech engine was of the words, 0..1.
    pub heard: Option<f64>,
    /// Places that make a nearby answer likelier: (lat, lon, weight 0..1).
    pub near: Vec<(f64, f64, f64)>,
    /// Earlier scenes of the units on this call.
    pub beat: Vec<(f64, f64)>,
    /// Earlier scenes in the box, grid or beat that was read with this address. See [`boxes`].
    pub boxed: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AreaStatus {
    pub counties: Vec<CountyStatus>,
    pub roads: usize,
    pub addresses: i64,
    pub places: usize,
    pub building: bool,
    /// Older than `geo.refresh_days`, or a configured county is missing.
    pub needs_build: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountyStatus {
    pub fips: String,
    pub name: String,
    pub state: String,
    pub built_at: Option<i64>,
    /// False when only Census data could be had.
    pub osm: bool,
    pub note: Option<String>,
}

#[derive(Clone)]
pub struct Geo(Arc<Inner>);
/// Seconds a build that was just asked for may take to begin.
const BUILD_STARTS_WITHIN: u32 = 5;
/// One slow answer is no reason to warn anybody.
const FAILS_THAT_COUNT: u32 = 3;

/// A map service that fails, and how often in a row.
struct Failing {
    times: u32,
    /// The keys it happened with.
    keys: [String; 2],
    why: String,
}

struct Inner {
    store: Arc<Store>,
    index: RwLock<Arc<Index>>,
    cfg: ConfigStore,
    db: Db,
    bus: Bus,
    http: reqwest::Client,
    online: online::Online,
    map: offline::Offline,
    failing: Mutex<BTreeMap<String, Failing>>,
    building: AtomicBool,
}

/// Clears the flag however the build ends.
struct Building<'a>(&'a AtomicBool);
impl Drop for Building<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// What a correction is good for: "Montgomery County" and "montgomery county " are one area.
fn fix_area(area: &str) -> String {
    area.trim().to_lowercase()
}
fn heard_key(text: &str) -> String {
    words::tokens(text).join(" ")
}

/// A county or town with its outline, for drawing.
#[derive(Debug, Clone, Serialize)]
pub struct Outlined {
    pub name: String,
    /// "county" or "town"
    pub kind: &'static str,
    /// Longitude first, as maps want it.
    pub rings: Vec<Vec<[f64; 2]>>,
}

/// Which of these a talkgroup's own words name: the longest name wins, so "North Bethesda" isn't "Bethesda",
/// and a town beats the county around it. With one county there is, everything else belongs to that.
pub fn area_named(areas: &[Outlined], words_of: &str) -> Option<usize> {
    let said = format!(" {} ", words::tokens(words_of).join(" "));
    let named = areas.iter().enumerate().filter(|(_, a)| said.contains(&format!(" {} ", heard_key(&a.name)))).max_by_key(|(_, a)| (a.kind == "town", a.name.len())).map(|(i, _)| i);
    let mut counties = areas.iter().enumerate().filter(|(_, a)| a.kind == "county");
    named.or_else(|| match (counties.next(), counties.next()) { (Some((i, _)), None) => Some(i), _ => None })
}

impl Geo {
    /// The outlines of the chosen counties and the towns in them.
    pub fn outlines(&self) -> Vec<Outlined> {
        let ix = self.index();
        let turned = |rings: &[Vec<(f64, f64)>]| rings.iter().map(|r| r.iter().map(|(lat, lon)| [*lon, *lat]).collect()).collect();
        let counties = ix.counties.iter().zip(&ix.outlines).map(|(n, r)| Outlined { name: n.clone(), kind: "county", rings: turned(r) });
        counties.chain(ix.towns.iter().filter(|t| !t.rings.is_empty()).map(|t| Outlined { name: t.name.clone(), kind: "town", rings: turned(&t.rings) })).collect()
    }

    /// Fire and police stations in the chosen counties.
    pub fn stations(&self) -> Vec<stations::Station> {
        stations::list(&self.index().places)
    }

    pub fn open(data_dir: &Path, cfg: ConfigStore, db: Db, bus: Bus) -> Result<Self> {
        let store = Arc::new(Store::open(&data_dir.join("gazetteer.db"))?);
        let index = RwLock::new(Arc::new(store.index()?));
        let map = offline::Offline::open(&data_dir.join("offline-map.db"), bus.clone()).context("offline-map.db can't be opened; delete it, and save the map again in Settings")?;
        Ok(Self(Arc::new(Inner { map, store, index, cfg, db, bus, http: fetch::client(), online: Default::default(), failing: Default::default(), building: AtomicBool::new(false) })))
    }

    /// The background map kept on this computer.
    pub fn offline(&self) -> &offline::Offline {
        &self.0.map
    }
    /// What that map has to cover: the chosen counties.
    pub fn cover(&self) -> offline::Cover {
        let (cfg, ix) = (self.0.cfg.get(), self.index());
        // Until every county has its outline, the boxes from setup count.
        let outlined = ix.outlines.len() >= cfg.site.counties.len() && ix.outlines.iter().all(|o| !o.is_empty());
        offline::Cover { boxes: cfg.site.counties.iter().map(|c| c.bbox).collect(), outlines: if outlined { ix.outlines.clone() } else { vec![] }, center: (cfg.site.lat, cfg.site.lon), busy: vec![] }
    }
    /// Saves the background map, or adds detail to it. Only for when a person asked for it; see [`offline`].
    pub async fn save_map(&self) -> Result<()> {
        self.0.map.save_when(async {
            // In setup the street data was asked for a moment ago, and brings the outlines along.
            for i in 0.. {
                let s = self.area_status();
                if !(s.building || (i < BUILD_STARTS_WITHIN && s.needs_build)) { break }
                self.0.bus.progress("map", "The map follows when the street data is here", None);
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
            let busy = self.0.db.read_async(|c| Ok(c.prepare("SELECT lat,lon FROM calls WHERE lat IS NOT NULL AND lon IS NOT NULL ORDER BY id DESC LIMIT 5000")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)).await;
            // Without them the map is saved from the middle outward.
            offline::Cover { busy: busy.inspect_err(|e| tracing::debug!("recent places: {e:#}")).unwrap_or_default(), ..self.cover() }
        }).await
    }

    fn index(&self) -> Arc<Index> {
        self.0.index.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Where the mention is. A result under `geo.min_confidence` is a suggestion, not a pin.
    pub async fn resolve(&self, q: &GeoQuery) -> Result<Option<Placement>> {
        let mut q = q.clone();
        let m = &q.mention;
        if m.street.is_none() && m.place.is_none() && m.cross_streets.is_empty() && !m.text.trim().is_empty() {
            q.mention = LocationMention { city: m.city.clone().or(None), ..parse::mention(&m.text) };
        }
        let min = self.0.cfg.get().geo.min_confidence;
        let me = self.clone();
        let local = {
            let q = q.clone();
            tokio::task::spawn_blocking(move || me.resolve_local(&q)).await??
        };
        if local.as_ref().is_some_and(|p| p.confidence >= min) {
            return Ok(local);
        }
        // Two places here fit equally well. A map service would just name one of them, which settles nothing.
        if local.as_ref().is_some_and(|p| p.alternatives.first().is_some_and(|a| a.confidence >= TORN)) {
            return Ok(local);
        }
        let online = self.resolve_online(&q).await?;
        Ok(match (local, online) {
            (Some(l), Some(mut o)) if o.confidence > l.confidence => {
                o.alternatives.push(PlacementAlt { lat: l.lat, lon: l.lon, label: l.label, confidence: l.confidence });
                Some(o)
            }
            (l, o) => l.or(o),
        })
    }

    fn resolve_local(&self, q: &GeoQuery) -> Result<Option<Placement>> {
        let key = heard_key(&q.mention.text);
        if !key.is_empty() {
            let fix = self.0.db.read(|c| Ok(c.query_row("SELECT label,lat,lon FROM geo_fixes WHERE heard=?1 AND area IN (?2,'') ORDER BY area='' LIMIT 1", [&key, &fix_area(&q.area)], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?))).optional()?))?;
            if let Some((label, lat, lon)) = fix {
                return Ok(Some(Placement { lat, lon, label, confidence: 1.0, radius_m: 20.0, method: GeoMethod::Manual, provider: "correction".into(), reasons: vec!["someone corrected this location before".into()], alternatives: vec![] }));
            }
        }
        let ix = self.index();
        let tidy = grid::tidy(&q.mention).map(|mention| GeoQuery { mention, ..q.clone() });
        let r = Resolver { ix: &ix, store: &self.0.store, q: tidy.as_ref().unwrap_or(q) };
        Ok(r.finish(r.run()?, "gazetteer"))
    }

    fn keep_score(&self, provider: &str, cfg: &sm_core::Config, error: Option<&anyhow::Error>) {
        let mut all = self.0.failing.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(e) = error else { all.remove(provider); return };
        let times = all.get(provider).map_or(0, |f| f.times) + 1;
        all.insert(provider.into(), Failing { times, keys: [cfg.geo.locationiq_key.clone(), cfg.geo.google_key.clone()], why: format!("{e:#}") });
    }
    /// Map services in use that failed several times in a row, and why. A changed key gets a new chance.
    pub fn trouble(&self) -> Vec<(String, String)> {
        let cfg = self.0.cfg.get();
        let keys = [cfg.geo.locationiq_key.clone(), cfg.geo.google_key.clone()];
        let all = self.0.failing.lock().unwrap_or_else(PoisonError::into_inner);
        all.iter().filter(|(p, f)| f.times >= FAILS_THAT_COUNT && f.keys == keys && cfg.geo.online.contains(p) && online::usable(p, &cfg)).map(|(p, f)| (p.clone(), f.why.clone())).collect()
    }

    async fn resolve_online(&self, q: &GeoQuery) -> Result<Option<Placement>> {
        let cfg = self.0.cfg.get();
        let ix = self.index();
        // Outlines when built, else the boxes from setup.
        let covered = |p: (f64, f64)| if ix.outlines.is_empty() {
            cfg.site.counties.iter().any(|c| p.1 >= c.bbox[0] && p.0 >= c.bbox[1] && p.1 <= c.bbox[2] && p.0 <= c.bbox[3])
        } else { ix.outlines.iter().any(|o| plane::dist_to_area(p, o) < 1000.0) };
        for provider in cfg.geo.online.iter().filter(|p| online::usable(p, &cfg)) {
            let Some(text) = online::question(&q.mention, provider, &cfg.site.counties, &q.area) else { continue };
            let answer = self.0.online.lookup(&self.0.http, &self.0.store, provider, &text, &cfg).await;
            self.keep_score(provider, &cfg, answer.as_ref().err());
            match answer {
                Ok(hits) => {
                    let mut found: Vec<_> = hits.iter().filter_map(|h| online::check(h, &q.mention, provider, covered)).collect();
                    found.sort_by(|a, b| b.score.total_cmp(&a.score));
                    let r = Resolver { ix: &ix, store: &self.0.store, q };
                    if let Some(p) = r.finish(found, provider) {
                        return Ok(Some(p));
                    }
                }
                // One service being down must not lose the call.
                Err(e) => tracing::warn!("map service {provider}: {e:#}"),
            }
        }
        Ok(None)
    }

    /// Downloads and indexes the configured counties. Safe to call again: fresh counties are skipped.
    pub async fn build_area(&self) -> Result<()> {
        ensure!(!self.0.building.swap(true, Ordering::AcqRel), "the street data is already being built");
        let _flag = Building(&self.0.building);
        let result = self.build_all().await;
        self.0.bus.finished("area", if result.is_ok() { "Street data is ready" } else { "Street data couldn't be built" }, result.as_ref().err().map(|e| format!("{e:#}")));
        self.0.bus.send(sm_core::Event::StatusChanged);
        result
    }

    async fn build_all(&self) -> Result<()> {
        let counties = self.0.cfg.get().site.counties.clone();
        ensure!(!counties.is_empty(), "choose the counties to cover first");
        let mut states = build::StateFiles::default();
        let mut failed = vec![];
        for (i, c) in counties.iter().enumerate() {
            let fresh = self.0.store.with(|db| Ok(db.query_row("SELECT 1 FROM areas WHERE fips=?1 AND built_at>?2 AND osm=1", params![c.fips, now_ms() - FRESH_MS], |_| Ok(())).optional()?.is_some()))?;
            if fresh {
                continue;
            }
            let bus = &self.0.bus;
            let step = |f: f32, what: &str| bus.progress("area", format!("{}: {what}", c.name), Some((i as f32 + f) / counties.len() as f32));
            if let Err(e) = build::county(&self.0.http, &self.0.store, c, &mut states, &step).await {
                tracing::warn!("street data for {}: {e:#}", c.name);
                failed.push(format!("{}: {e:#}", c.name));
            }
            self.reload().await?;
        }
        self.forget_others(&counties)?;
        self.reload().await?;
        ensure!(failed.is_empty(), "{}", failed.join("; "));
        Ok(())
    }

    /// Drops counties no longer covered.
    fn forget_others(&self, keep: &[County]) -> Result<()> {
        self.0.store.with(|c| {
            let tx = c.transaction()?;
            let have: Vec<String> = tx.prepare("SELECT fips FROM areas")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            for f in have.iter().filter(|f| !keep.iter().any(|k| k.fips == **f)) {
                for t in ["areas", "lines", "ranges", "points", "places", "exits", "towns", "aliases"] {
                    tx.execute(&format!("DELETE FROM {t} WHERE fips=?1"), [f])?;
                }
            }
            tx.execute_batch(build::DROP_ORPHANS)?;
            tx.commit()?;
            Ok(())
        })
    }

    async fn reload(&self) -> Result<()> {
        let store = self.0.store.clone();
        let index = tokio::task::spawn_blocking(move || store.index()).await??;
        *self.0.index.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(index);
        Ok(())
    }

    pub fn area_status(&self) -> AreaStatus {
        let cfg = self.0.cfg.get();
        let built: Vec<CountyStatus> = self.0.store.with(|c| {
            let mut q = c.prepare_cached("SELECT fips,name,state,built_at,osm,note FROM areas")?;
            Ok(q.query_map([], |r| Ok(CountyStatus { fips: r.get(0)?, name: r.get(1)?, state: r.get(2)?, built_at: r.get(3)?, osm: r.get(4)?, note: r.get(5)? }))?.collect::<rusqlite::Result<_>>()?)
        }).unwrap_or_default();
        let counties: Vec<CountyStatus> = cfg.site.counties.iter().map(|c| built.iter().find(|b| b.fips == c.fips).cloned()
            .unwrap_or_else(|| CountyStatus { fips: c.fips.clone(), name: c.name.clone(), state: c.state.clone(), ..Default::default() })).collect();
        let oldest = now_ms() - i64::from(cfg.geo.refresh_days.max(1)) * 86_400_000;
        let ix = self.index();
        AreaStatus {
            needs_build: counties.iter().any(|c| c.built_at.is_none_or(|t| t < oldest)),
            roads: ix.roads.len(), places: ix.places.len(), building: self.0.building.load(Ordering::Acquire),
            addresses: self.0.store.with(|c| Ok(c.query_row("SELECT (SELECT COUNT(*) FROM points)", [], |r| r.get(0))?)).unwrap_or(0),
            counties,
        }
    }

    /// Local names worth telling the speech engine about, most useful first.
    pub fn vocabulary(&self, near: Option<(f64, f64)>, area: &str, max: usize) -> Vec<String> {
        let ix = self.index();
        let center = ix.towns.iter().find(|t| !area.is_empty() && area.to_lowercase().contains(&t.name.to_lowercase())).map(|t| t.at).or(near);
        let mut scored: Vec<(f64, &str)> = vec![];
        let closeness = |p: (f64, f64)| center.map_or(0.0, |c| 3.0 * (-plane::dist(c, p) / 4000.0).exp());
        for r in ix.roads.iter().filter(|r| r.name.street.route.is_none() && r.metres > 300.0 && r.class <= 7) {
            // Long roads are named most; ordinary words need no hint, but there is no telling them apart cheaply.
            scored.push(((r.metres / 1000.0).ln_1p() + (7 - r.class.min(7)) as f64 * 0.35 + closeness(r.mid), &r.label));
        }
        for t in &ix.towns {
            scored.push((2.2 + closeness(t.at) + if t.rings.is_empty() { 0.0 } else { 1.0 }, &t.name));
        }
        for p in ix.places.iter().filter(|p| p.kind == "hospital") {
            scored.push((3.0 + closeness(p.at), &p.name));
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut seen = std::collections::HashSet::new();
        scored.into_iter().filter(|(_, n)| seen.insert(n.to_lowercase())).take(max).map(|(_, n)| n.to_string()).collect()
    }

    /// For the search box: typed text, or "lat, lon".
    /// `online` may ask the online services too, some of which cost money.
    pub async fn search(&self, text: &str, online: bool) -> Result<Vec<PlacementAlt>> {
        let numbers: Vec<f64> = text.split([',', ' ']).filter(|s| !s.is_empty()).map_while(|s| s.parse().ok()).collect();
        if let [lat, lon] = numbers[..] && lat.abs() <= 90.0 && lon.abs() <= 180.0 && text.contains('.') {
            return Ok(vec![PlacementAlt { lat, lon, label: format!("{lat:.5}, {lon:.5}"), confidence: 1.0 }]);
        }
        if text.trim().len() < 3 {
            return Ok(vec![]);
        }
        let q = GeoQuery { mention: parse::mention(text), ..Default::default() };
        let mut out: Vec<PlacementAlt> = vec![];
        let found = if online { self.resolve(&q).await? } else {
            let me = self.clone();
            tokio::task::spawn_blocking(move || me.resolve_local(&q)).await??
        };
        if let Some(p) = found {
            out.push(PlacementAlt { lat: p.lat, lon: p.lon, label: p.label, confidence: p.confidence });
            out.extend(p.alternatives);
        }
        Ok(out)
    }

    pub async fn counties_at(&self, lat: f64, lon: f64) -> Result<Vec<County>> {
        counties::at(&self.0.http, lat, lon).await
    }

    /// The same words land here from now on, on channels of the same area.
    pub fn remember_fix(&self, heard: &str, area: &str, to: &PlacementAlt) -> Result<()> {
        let key = heard_key(heard);
        ensure!(!key.is_empty(), "there are no words to remember this location by");
        self.0.db.write(|tx| {
            tx.execute("INSERT INTO geo_fixes(heard,label,lat,lon,at,area) VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(heard,area) DO UPDATE SET label=excluded.label,lat=excluded.lat,lon=excluded.lon,at=excluded.at",
                params![key, to.label, to.lat, to.lon, now_ms(), fix_area(area)]).context("couldn't save the correction")?;
            Ok(())
        })
    }

    /// Takes back what was remembered for these words.
    pub fn forget_fix(&self, heard: &str, area: &str) -> Result<()> {
        self.0.db.write(|tx| {
            tx.execute("DELETE FROM geo_fixes WHERE heard=?1 AND area IN (?2,'')", params![heard_key(heard), fix_area(area)]).context("couldn't forget the correction")?;
            Ok(())
        })
    }
}
