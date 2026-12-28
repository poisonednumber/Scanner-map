//! The public interface against a tiny made-up town, and (ignored) against the real services.

use sm_core::{Bus, Config, ConfigStore, Db, Event, GeoMethod, LocationMention, PlacementAlt, config::County};
use sm_geo::{Geo, GeoQuery, store::Store};

fn blob(points: &[(f64, f64)]) -> Vec<u8> {
    points.iter().flat_map(|p| [(p.0 * 1e6) as i32, (p.1 * 1e6) as i32]).flat_map(i32::to_le_bytes).collect()
}

fn setup() -> (tempfile::TempDir, ConfigStore, Bus, Geo) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ConfigStore::open(dir.path()).unwrap();
    cfg.update(|c: &mut Config| {
        c.site.counties = vec![County { fips: "24031".into(), name: "Montgomery County".into(), state: "MD".into(), bbox: [-77.6, 38.9, -76.8, 39.4] }];
        c.geo.online = vec![];
    }).unwrap();
    // Oak St runs east, Elm St north; they cross at 39.0,-77.0. A second Oak St is 9 km north.
    let store = Store::open(&dir.path().join("gazetteer.db")).unwrap();
    store.with(|c| {
        c.execute_batch("INSERT INTO roads(id,key,name,class,lat,lon,metres) VALUES(1,'a','Oak St',6,39,-77,1700),(2,'b','Elm St',6,39,-77,2200),(3,'c','Oakmont Ave',6,39.05,-77.05,900);
            INSERT INTO points(road_id,num,lat,lon,fips) VALUES(1,105,39.0001,-77.004,'24031'),(3,200,39.05,-77.05,'24031');
            INSERT INTO places(name,kind,lat,lon,fips) VALUES('Mercy Hospital','hospital',39.02,-77.02,'24031');
            INSERT INTO areas(fips,name,state,built_at,osm) VALUES('24031','Montgomery County','MD',1,1);")?;
        let oak = blob(&[(39.0, -77.01), (39.0, -76.99)]);
        c.execute("INSERT INTO lines(road_id,fips,geom) VALUES(1,'24031',?1),(2,'24031',?2)", (&oak, blob(&[(38.99, -77.0), (39.01, -77.0)])))?;
        c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) VALUES(1,'24031',0,100,298,?1),(1,'24031',1,101,299,?1)", [&oak])?;
        c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) VALUES(1,'24031',0,900,998,?1)", [blob(&[(39.08, -77.0), (39.08, -76.99)])])?;
        Ok(())
    }).unwrap();
    let bus = Bus::default();
    let geo = Geo::open(dir.path(), cfg.clone(), Db::open(&dir.path().join("t.db")).unwrap(), bus.clone()).unwrap();
    (dir, cfg, bus, geo)
}
fn query(m: LocationMention) -> GeoQuery {
    GeoQuery { mention: m, ..Default::default() }
}
fn address(n: &str, street: &str) -> LocationMention {
    LocationMention { text: format!("{n} {street}"), house_number: Some(n.into()), street: Some(street.into()), ..Default::default() }
}

#[tokio::test]
async fn numbers_sit_on_the_right_side_and_unknown_ones_are_not_pinned() {
    let (_d, cfg, _b, geo) = setup();
    let min = cfg.get().geo.min_confidence;
    let p = geo.resolve(&query(address("200", "Oak Street"))).await.unwrap().unwrap();
    assert_eq!(p.method, GeoMethod::AddressRange);
    assert!(p.lat > 39.0 && (p.lon + 77.0).abs() < 0.0005 && p.confidence > min, "even numbers are on the north side: {p:?}");
    assert_eq!(geo.resolve(&query(address("105", "Oak"))).await.unwrap().unwrap().method, GeoMethod::AddressPoint);
    let p = geo.resolve(&query(address("5500", "Oak Street"))).await.unwrap().unwrap();
    assert!(p.confidence < min && !p.reasons.is_empty(), "{p:?}");
    // The number exists only on a street that sounds alike.
    let p = geo.resolve(&query(address("200", "Maple Street"))).await.unwrap();
    assert!(p.is_none_or(|p| p.confidence < min));
}

#[tokio::test]
async fn a_bare_name_needs_to_be_the_name_and_clearly_heard() {
    let (_d, cfg, _b, geo) = setup();
    let min = cfg.get().geo.min_confidence;
    let named = |street: &str, heard| GeoQuery { heard, ..query(LocationMention { text: street.into(), street: Some(street.into()), ..Default::default() }) };
    let ask = async |q: GeoQuery| geo.resolve(&q).await.unwrap().unwrap().confidence;
    assert!(ask(named("Oakmont Avenue", None)).await >= min && ask(named("Oakmont Avenue", Some(0.8))).await >= min);
    assert!(ask(named("Oakmont Avenue", Some(0.4))).await < min, "mumbled");
    assert!(ask(named("Oakmont Highway", Some(0.9))).await < min, "the map has no such highway");
    // A mapped house number speaks for itself.
    assert!(ask(GeoQuery { heard: Some(0.4), ..query(address("105", "Oak Street")) }).await >= min);
    let place = |name: &str| query(LocationMention { text: name.into(), place: Some(name.into()), ..Default::default() });
    assert!(ask(place("Mercy Hospital")).await >= min);
}

#[tokio::test]
async fn whole_text_is_split_and_corrections_win() {
    let (_d, _c, _b, geo) = setup();
    let m = |t: &str| query(LocationMention { text: t.into(), ..Default::default() });
    let p = geo.resolve(&m("Oak and Elm")).await.unwrap().unwrap();
    assert!(p.method == GeoMethod::Intersection && (p.lat - 39.0).abs() < 1e-4 && (p.lon + 77.0).abs() < 1e-4, "{p:?}");
    geo.remember_fix("Oak and Elm!", &PlacementAlt { lat: 39.5, lon: -77.5, label: "Fixed".into(), confidence: 1.0 }).unwrap();
    let p = geo.resolve(&m("oak AND elm")).await.unwrap().unwrap();
    assert_eq!((p.method, p.lat, p.confidence), (GeoMethod::Manual, 39.5, 1.0));
    assert!(geo.remember_fix(" ?", &PlacementAlt::default()).is_err());
    assert_eq!(geo.search("39.01, -77.02", false).await.unwrap()[0].lat, 39.01);
    assert!(geo.search("Mercy Hospital", false).await.unwrap()[0].label.starts_with("Mercy Hospital"));
    assert!(geo.search("x", false).await.unwrap().is_empty());
}

#[tokio::test]
async fn status_and_vocabulary() {
    let (_d, cfg, _b, geo) = setup();
    let s = geo.area_status();
    assert_eq!((s.roads, s.places, s.addresses, s.needs_build, s.building), (3, 1, 2, true, false));
    let v = geo.vocabulary(None, "", 3);
    assert!(v.len() == 3 && v.contains(&"Oak St".to_string()), "{v:?}");
    cfg.update(|c| c.site.counties.clear()).unwrap();
    assert!(geo.build_area().await.unwrap_err().to_string().contains("choose the counties"));
}

#[tokio::test]
#[ignore = "downloads real data"]
async fn finds_and_builds_a_real_county() {
    let (dir, cfg, bus, _) = setup();
    std::fs::create_dir(dir.path().join("x")).unwrap();
    let geo = Geo::open(&dir.path().join("x"), cfg.clone(), Db::open(&dir.path().join("x/t.db")).unwrap(), bus.clone()).unwrap();
    let found = geo.counties_at(39.0, -77.03).await.unwrap();
    println!("{:?}", found.iter().map(|c| format!("{} {} {}", c.fips, c.name, c.state)).collect::<Vec<_>>());
    assert!(found[0].fips == "24031" && found[0].state == "MD" && found.len() > 4);
    cfg.update(|c| c.site.counties = vec![found[0].clone(), found.iter().find(|c| c.fips == "11001").unwrap().clone()]).unwrap();
    let mut events = bus.subscribe();
    let first = geo.clone();
    let job = tokio::spawn(async move { first.build_area().await });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(geo.build_area().await.is_err(), "only one build at a time");
    job.await.unwrap().unwrap();
    let mut progress = 0;
    while let Ok(e) = events.try_recv() {
        progress += usize::from(matches!(e, Event::Progress { .. }));
    }
    let s = geo.area_status();
    println!("{progress} progress events, {s:?}");
    assert!(progress > 8 && !s.needs_build && s.roads > 10_000 && s.addresses > 300_000);
    let p = geo.resolve(&query(address("1600", "Pennsylvania Avenue Northwest"))).await.unwrap().unwrap();
    assert!(sm_core::distance_m((p.lat, p.lon), (38.8977, -77.0365)) < 300.0, "{p:?}");
    println!("{:?}", geo.vocabulary(Some((39.0, -77.03)), "Silver Spring", 40));
    // Dropping a county removes its data without downloading anything.
    cfg.update(|c| c.site.counties.truncate(1)).unwrap();
    geo.build_area().await.unwrap();
    assert!(geo.area_status().roads < s.roads);
}

/// Two real counties at once: the channel's own county wins, and nothing from elsewhere is pinned.
#[tokio::test]
#[ignore = "downloads real data"]
async fn two_real_counties_stay_apart_and_elsewhere_is_never_pinned() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ConfigStore::open(dir.path()).unwrap();
    let county = |fips: &str, name: &str, bbox| County { fips: fips.into(), name: name.into(), state: "MD".into(), bbox };
    cfg.update(|c: &mut Config| c.site.counties = vec![county("24031", "Montgomery County", [-77.5274, 38.9343, -76.8885, 39.3539]), county("24043", "Washington County", [-78.3634, 39.3243, -77.4591, 39.7230])]).unwrap();
    let min = cfg.get().geo.min_confidence;
    let geo = Geo::open(dir.path(), cfg.clone(), Db::open(&dir.path().join("t.db")).unwrap(), Bus::default()).unwrap();
    geo.build_area().await.unwrap();
    let store = Store::open(&dir.path().join("gazetteer.db")).unwrap();
    // Real house numbers mapped in one county, on a street whose namesake in the other county has that number too.
    let shared: Vec<(i64, String)> = store.with(|c| Ok(c.prepare(
        "SELECT p.num,r.name FROM points p JOIN roads r ON r.id=p.road_id JOIN ranges g ON g.road_id=r.id AND g.fips<>p.fips AND p.num BETWEEN MIN(g.a,g.b) AND MAX(g.a,g.b) AND g.a%2=p.num%2
         GROUP BY r.key ORDER BY p.num*7919%1000 LIMIT 150")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?)).unwrap();
    // The two counties hardly touch: Frederick County lies between them.
    let county_of = |p: &sm_core::Placement| if p.lon < -77.5 && p.lat > 39.3 { "Washington County" } else { "Montgomery County" };
    let (mut right, mut unsure, mut missed, mut wrong, mut unknown_pinned) = (0, 0, 0, vec![], vec![]);
    for (num, street) in &shared {
        for area in ["Montgomery County", "Washington County"] {
            let q = GeoQuery { area: area.into(), ..query(address(&num.to_string(), street)) };
            match geo.resolve(&q).await.unwrap() {
                Some(p) if p.confidence >= min => if county_of(&p) == area { right += 1 } else { wrong.push((area, *num, street.clone(), p.confidence)) },
                // Fair only when the county itself has that address twice.
                p => {
                    let twice = p.as_ref().is_some_and(|p| p.alternatives.first().is_some_and(|a| {
                        county_of(p) == area && county_of(&sm_core::Placement { lat: a.lat, lon: a.lon, ..Default::default() }) == area && a.confidence > 0.85
                    }));
                    println!("unsure in {area}: {num} {street} -> {:?}", p.map(|p| (p.label, p.confidence, p.alternatives.into_iter().take(2).map(|a| (a.label, a.confidence)).collect::<Vec<_>>())));
                    if twice { unsure += 1 } else { missed += 1 }
                }
            }
        }
        // A channel that doesn't say which county may only suggest.
        if let Some(p) = geo.resolve(&query(address(&num.to_string(), street))).await.unwrap().filter(|p| p.confidence >= min) {
            unknown_pinned.push((*num, street.clone(), p.confidence, p.provider, p.alternatives.first().map(|a| (a.label.clone(), a.confidence))));
        }
    }
    println!("{} streets in both counties: {right} right, {unsure} there twice, {missed} missed, wrong {wrong:?}; pinned without knowing the county: {} {:?}", shared.len(), unknown_pinned.len(), &unknown_pinned[..unknown_pinned.len().min(8)]);
    let mut far = vec![];
    for (n, street, city) in [("350", "Fifth Avenue", "New York"), ("1060", "West Addison Street", "Chicago"), ("4059", "Mount Lee Drive", "Los Angeles"), ("600", "Navarro Street", "San Antonio"), ("1901", "West Madison Street", "Chicago"), ("400", "Broad Street", "Seattle"), ("201", "South Longview Street", "Longview"), ("700", "Clark Avenue", "Saint Louis")] {
        for city in [Some(city.to_string()), None] {
            let named = city.is_some();
            if let Some(p) = geo.resolve(&query(LocationMention { city, ..address(n, street) })).await.unwrap() {
                let inside = p.lat > 38.9 && p.lat < 39.75 && p.lon > -78.4 && p.lon < -76.85;
                println!("{n} {street}: {} {:.2} inside={inside}", p.label, p.confidence);
                assert!(inside, "outside the area: {p:?}");
                // Without a city, a real house here with the same address is a fair answer.
                if p.confidence >= min && (named || !p.label.starts_with(n)) { far.push((street, p.label, p.confidence)); }
            }
        }
    }
    println!("addresses of other cities pinned here: {far:?}");
    assert!(shared.len() >= 20 && wrong.is_empty() && far.is_empty() && unknown_pinned.is_empty() && missed * 10 <= shared.len() * 2);
}

#[test]
fn a_talkgroup_lights_up_the_right_place() {
    let place = |name: &str, kind| sm_geo::Outlined { name: name.into(), kind, rings: vec![] };
    let all = [place("Montgomery", "county"), place("Bethesda", "town"), place("North Bethesda", "town")];
    assert_eq!(sm_geo::area_named(&all, "Bethesda Police Dispatch Montgomery County"), Some(1));
    assert_eq!(sm_geo::area_named(&all, "NORTH BETHESDA Fire"), Some(2));
    assert_eq!(sm_geo::area_named(&all, "7A Disp"), Some(0), "the only county there is");
    assert_eq!(sm_geo::area_named(&all[1..], "7A Disp"), None);
}
