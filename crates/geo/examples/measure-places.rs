//! Scores the resolver: `measure-places <gazetteer.db> <cases.tsv> <truth.json> [online services...]`
use sm_core::{Bus, Config, ConfigStore, Db, LocationMention, config::County, distance_m};
use sm_geo::{Geo, GeoQuery};
use std::collections::HashMap;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let dir = tempfile::tempdir()?;
    std::fs::copy(&a[1], dir.path().join("gazetteer.db"))?;
    let cfg = ConfigStore::open(dir.path())?;
    let online = a[4..].to_vec();
    cfg.update(|c: &mut Config| {
        c.site.counties = vec![County { fips: "24031".into(), name: "Montgomery County".into(), state: "MD".into(), bbox: [-77.52768, 38.934343, -76.888505, 39.353502] }];
        c.geo.online = online;
        c.geo.locationiq_key = std::env::var("LOCATIONIQ_API_KEY").unwrap_or_default();
    })?;
    let geo = Geo::open(dir.path(), cfg.clone(), Db::open(&dir.path().join("t.db"))?, Bus::default())?;
    let truth: HashMap<String, Option<(f64, f64)>> = serde_json::from_str(&std::fs::read_to_string(&a[3])?)?;
    let (mut right, mut wrong, mut missed, mut quiet, mut false_pin, mut pos, mut neg) = (0, 0, 0, 0, 0, 0, 0);
    let mut times = vec![];
    for line in std::fs::read_to_string(&a[2])?.lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        let opt = |i: usize| f.get(i).map(|s| s.trim()).filter(|s| !s.is_empty()).map(str::to_string);
        let mention = LocationMention { text: f[1..6].join(" "), house_number: opt(1), street: opt(2), cross_streets: opt(3).map(|c| c.split(';').map(str::to_string).collect()).unwrap_or_default(), place: opt(4), city: opt(5), is_block: f[0] == "block", ..Default::default() };
        let want = opt(7).unwrap_or_default();
        let t = std::time::Instant::now();
        let got = geo.resolve(&GeoQuery { mention, ..Default::default() }).await?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        let pinned = got.as_ref().filter(|p| p.confidence >= cfg.get().geo.min_confidence);
        let said = f[1..6].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" | ");
        let show = got.as_ref().map(|p| format!("{} {:.2} {} {:?}", p.label, p.confidence, p.method, p.reasons)).unwrap_or("nothing".into());
        if want == "-" {
            neg += 1;
            if pinned.is_some() { false_pin += 1; println!("FALSE PIN  {said} -> {show}"); } else { quiet += 1; }
            continue;
        }
        let Some(Some(t)) = truth.get(&want) else { println!("no truth for {want} -> {show}"); continue };
        pos += 1;
        let d = got.as_ref().map(|p| distance_m((p.lat, p.lon), *t));
        // Blocks are 100 numbers long and parks and campuses are large.
        let ok = if f[0] == "block" || f[0] == "place" { 300.0 } else { 150.0 };
        match (pinned, d) {
            (Some(_), Some(d)) if d <= ok => right += 1,
            (Some(_), Some(d)) => { wrong += 1; println!("WRONG {d:6.0} m  {said} -> {show} ; wanted {want} {t:?}"); }
            _ => { missed += 1; println!("MISSED {:?} m  {said} -> {show}", d.map(|d| d.round())); }
        }
    }
    times.sort_by(f64::total_cmp);
    println!("real {pos}: right {right}, wrong {wrong}, missed {missed}; negatives {neg}: quiet {quiet}, false pins {false_pin}; ms median {:.1} p95 {:.1} max {:.1}", times[times.len() / 2], times[times.len() * 95 / 100], times[times.len() - 1]);
    Ok(())
}
