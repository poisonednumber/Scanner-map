//! Misheard names in a made-up town: what's found, and above all what isn't pinned.

use sm_core::{Bus, Config, ConfigStore, Db, LocationMention, Placement};
use sm_geo::{Geo, GeoQuery, store::Store};

const MIN: f64 = 0.55;

fn blob(points: &[(f64, f64)]) -> Vec<u8> {
    points.iter().flat_map(|p| [(p.0 * 1e6) as i32, (p.1 * 1e6) as i32]).flat_map(i32::to_le_bytes).collect()
}

/// Short roads, each with its own spot. (id, name, lat, lon, mapped numbers)
const ROADS: &[(i64, &str, f64, f64, &[i64])] = &[
    (1, "Harbor Valley Rd", 39.000, -77.000, &[1420, 1422, 1430, 1440, 1450]),
    (2, "Tillery Ct", 39.001, -77.000, &[2]),
    (3, "Willowmere Blvd", 39.050, -77.050, &[7300, 7310, 7320, 7330]),
    (4, "Fairgreen Ct", 39.080, -77.080, &[15002, 15006, 15010, 15014, 15018]),
    (5, "Copper Forest Dr", 39.100, -77.100, &[5100, 5110, 5120]),
    (6, "Marigold Ln", 39.150, -77.150, &[310, 320]),
    (7, "Eastfern Ave", 39.200, -77.200, &[2401, 2405]),
    (13, "Fern Ave", 39.120, -77.020, &[10, 20]),
    (8, "King Thornwick Ct", 39.250, -77.250, &[17201, 17202, 17205]),
    (9, "Leopard Ct", 39.050, -77.250, &[3, 5]),
    (10, "Hazelburn Ct", 39.300, -77.300, &[6600, 6602]),
    (11, "Hazelburn Dr", 39.3005, -77.300, &[6700]),
    (12, "Hazelbern Dr", 39.180, -77.050, &[1100]),
    (14, "Quarrystone Cir", 39.220, -77.020, &[]),
    (15, "Orchardgate Dr", 39.151, -77.150, &[]),
];
/// Streets without mapped buildings, where only the numbers from one end to the other are known. (road, side, from, to)
const RANGES: &[(i64, i64, i64, i64)] = &[(14, 0, 20700, 20798), (14, 1, 20701, 20799), (15, 0, 19700, 19898), (15, 1, 19701, 19899)];

fn town() -> (tempfile::TempDir, Geo) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ConfigStore::open(dir.path()).unwrap();
    cfg.update(|c: &mut Config| { c.geo.online = vec![]; c.geo.min_confidence = MIN; }).unwrap();
    Store::open(&dir.path().join("gazetteer.db")).unwrap().with(|c| {
        c.execute_batch("INSERT INTO areas(fips,name,state,built_at,osm) VALUES('00001','Made Up County','MD',1,1); INSERT INTO towns(name,lat,lon,fips) VALUES('Harborside',39.0,-77.0,'00001');")?;
        for (id, name, lat, lon, numbers) in ROADS {
            c.execute("INSERT INTO roads(id,key,name,class,lat,lon,metres) VALUES(?1,?2,?2,6,?3,?4,200)", (id, name, lat, lon))?;
            c.execute("INSERT INTO lines(road_id,fips,geom) VALUES(?1,'00001',?2)", (id, blob(&[(*lat, lon - 0.001), (*lat, lon + 0.001)])))?;
            for (i, n) in numbers.iter().enumerate() {
                c.execute("INSERT INTO points(road_id,num,lat,lon,fips) VALUES(?1,?2,?3,?4,'00001')", (id, n, lat, lon + 0.0002 * i as f64))?;
            }
        }
        for (road, side, a, b) in RANGES {
            c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) SELECT road_id,fips,?2,?3,?4,geom FROM lines WHERE road_id=?1", (road, side, a, b))?;
        }
        Ok(())
    }).unwrap();
    let geo = Geo::open(dir.path(), cfg, Db::open(&dir.path().join("t.db")).unwrap(), Bus::default()).unwrap();
    (dir, geo)
}

async fn ask_in(geo: &Geo, number: &str, street: &str, boxed: Vec<(f64, f64)>) -> Option<Placement> {
    let mention = LocationMention { text: format!("{number} {street}"), house_number: Some(number.into()), street: Some(street.into()), ..Default::default() };
    geo.resolve(&GeoQuery { mention, boxed, ..Default::default() }).await.unwrap()
}
async fn ask(geo: &Geo, number: &str, street: &str, cross: Option<&str>, beat: Vec<(f64, f64)>) -> Option<Placement> {
    let mention = LocationMention { text: format!("{number} {street}"), house_number: Some(number.into()), street: Some(street.into()), cross_streets: cross.map(str::to_string).into_iter().collect(), ..Default::default() };
    geo.resolve(&GeoQuery { mention, beat, ..Default::default() }).await.unwrap()
}
fn pin(p: Option<Placement>) -> Option<String> {
    p.filter(|p| p.confidence >= MIN).map(|p| p.label)
}

#[tokio::test]
async fn the_number_and_the_cross_street_find_a_garbled_name() {
    let (_d, geo) = town();
    assert_eq!(pin(ask(&geo, "1420", "Sorbor McValley Rd", Some("Tillery Court"), vec![]).await).as_deref(), Some("1420 Harbor Valley Rd"));
    // The cross street is somewhere else, the number isn't there, or the name is nothing like it.
    for (n, street, cross) in [("1420", "Sorbor McValley Rd", "Marigold Lane"), ("1999", "Sorbor McValley Rd", "Tillery Court"), ("1420", "Pinckney Dr", "Tillery Court")] {
        assert_eq!(pin(ask(&geo, n, street, Some(cross), vec![]).await), None, "{n} {street} x {cross}");
    }
}

#[tokio::test]
async fn half_a_name_a_lost_zero_and_a_mixed_up_type() {
    let (_d, geo) = town();
    for (n, street, want) in [("7310", "Will", None), ("7310", "Willowm", Some("7310 Willowmere Blvd")), ("1506", "Fairgreen Court", Some("15006 Fairgreen Ct")), ("5110", "Copper Forest Road", Some("5110 Copper Forest Dr")), ("7999", "Willowm", None), ("1599", "Fairgreen Court", None)] {
        assert_eq!(pin(ask(&geo, n, street, None, vec![]).await).as_deref(), want, "{n} {street}");
    }
}

#[tokio::test]
async fn a_lost_zero_where_no_building_is_mapped() {
    let (_d, geo) = town();
    let (there, elsewhere) = (vec![(39.221, -77.021)], vec![(39.0, -77.0)]);
    for (n, beat, want) in [("2748", there.clone(), Some("20748 Quarrystone Cir")), ("2748", vec![], None), ("2748", elsewhere, None), ("2916", there.clone(), None), ("716", there, None)] {
        assert_eq!(pin(ask(&geo, n, "Quarrystone Circle", None, beat.clone()).await).as_deref(), want, "{n} {beat:?}");
    }
}

#[tokio::test]
async fn one_wrong_digit_needs_the_cross_street_to_agree() {
    let (_d, geo) = town();
    for (n, cross, want) in [("18731", Some("Marigold Lane"), Some("19731 Orchardgate Dr")), ("18731", None, None), ("18731", Some("Tillery Court"), None), ("18951", Some("Marigold Lane"), None)] {
        assert_eq!(pin(ask(&geo, n, "Orchardgate Drive", cross, vec![]).await).as_deref(), want, "{n} x {cross:?}");
    }
}

#[tokio::test]
async fn where_the_crews_usually_go_settles_a_doubtful_name() {
    let (_d, geo) = town();
    let sure = |p: Option<Placement>| p.map_or(0.0, |p| p.confidence);
    let (there, elsewhere) = (vec![(39.151, -77.151)], vec![(39.0, -77.0)]);
    let plain = sure(ask(&geo, "310", "Merrigo Ln", None, vec![]).await);
    assert!(sure(ask(&geo, "310", "Merrigo Ln", None, there.clone()).await) > plain, "{plain}");
    assert_eq!(sure(ask(&geo, "310", "Merrigo Ln", None, elsewhere).await), plain);
    // Not when the cross street that was said is far from there.
    assert_eq!(sure(ask(&geo, "310", "Merrigo Ln", Some("Tillery Court"), there).await), sure(ask(&geo, "310", "Merrigo Ln", Some("Tillery Court"), vec![]).await));
}

#[tokio::test]
async fn a_number_and_a_name_said_in_pieces() {
    let (_d, geo) = town();
    for (n, street, want) in [("2401", "East Fern Ave", Some("2401 Eastfern Ave")), ("20", "East Fern Ave", Some("20 Fern Ave")), ("17202", "Bing Thornwick Court", Some("17202 King Thornwick Ct")), ("1500014", "Fairgreen Court", Some("15014 Fairgreen Ct")), ("1500899", "Fairgreen Court", None)] {
        let got = ask(&geo, n, street, None, vec![]).await;
        if want.is_some() { assert_eq!(pin(got).as_deref(), want, "{n} {street}") } else { assert!(got.is_none_or(|p| !p.label.starts_with("150")), "{n} {street}") }
    }
}

#[tokio::test]
async fn the_cross_street_beside_the_address_is_the_one_meant() {
    let (_d, geo) = town();
    assert_eq!(pin(ask(&geo, "6602", "Hazelborn Court", Some("Hazelbern Drive"), vec![]).await).as_deref(), Some("6602 Hazelburn Ct"));
}

#[tokio::test]
async fn a_misheard_cross_street_across_the_county_says_nothing() {
    let (_d, geo) = town();
    let far = ask(&geo, "17202", "King Thornwyck Court", Some("Hazelbirm Lane"), vec![]).await.unwrap();
    let none = ask(&geo, "17202", "King Thornwyck Court", None, vec![]).await.unwrap();
    assert!(far.label.starts_with("17202 King Thornwick") && far.confidence > none.confidence * 0.9, "{far:?} {none:?}");
}

#[tokio::test]
async fn a_word_that_is_no_town_does_not_undo_a_good_match() {
    let (_d, geo) = town();
    let at = |cross: Option<&str>| {
        let mention = LocationMention { text: "1420 Harbor Valley Rd".into(), house_number: Some("1420".into()), street: Some("Harbor Valley Rd".into()), city: Some("Bonanza".into()), cross_streets: cross.map(str::to_string).into_iter().collect(), ..Default::default() };
        let geo = &geo;
        async move { geo.resolve(&GeoQuery { mention, ..Default::default() }).await.unwrap().unwrap().confidence }
    };
    assert!(at(Some("Tillery Court")).await > 0.9);
    assert!(at(None).await < 0.6, "nothing speaks against it being in another town");
}

#[tokio::test]
async fn the_box_area_helps_and_is_never_needed() {
    let (_d, geo) = town();
    let sure = |p: Option<Placement>| p.map_or(0.0, |p| p.confidence);
    let (here, far) = (vec![(39.1005, -77.1005), (39.102, -77.101)], vec![(39.3, -77.3), (39.301, -77.3)]);
    let without = sure(ask_in(&geo, "5110", "Hopper Florist", vec![]).await);
    assert!(sure(ask_in(&geo, "5110", "Hopper Florist", here.clone()).await) > without, "{without}");
    // A name that was heard exactly stands, whatever the box says. One that only sounds alike becomes a suggestion.
    assert_eq!(pin(ask_in(&geo, "5110", "Copper Forest Drive", far.clone()).await).as_deref(), Some("5110 Copper Forest Dr"));
    assert!(pin(ask_in(&geo, "17202", "Bing Thornwick Court", vec![]).await).is_some());
    assert_eq!(pin(ask_in(&geo, "17202", "Bing Thornwick Court", here).await), None);
    // Systems that never read one out get the plain answer.
    assert_eq!(pin(ask_in(&geo, "5110", "Copper Forest Drive", vec![]).await).as_deref(), Some("5110 Copper Forest Dr"));
}
