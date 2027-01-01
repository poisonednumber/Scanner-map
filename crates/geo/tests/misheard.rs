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
    (24, "FM 1960", 39.350, -77.300, &[2100, 2300]),
    (25, "6th St", 39.320, -77.020, &[23140, 23100, 1200, 210]),
    (26, "43rd Ct", 39.330, -77.060, &[7253]),
    (27, "2nd Ave", 39.310, -77.150, &[3560]),
    (28, "62nd Ave", 39.280, -77.080, &[3500]),
    (30, "6th Pl", 39.370, -77.200, &[1932]),
    (29, "1206th St", 39.290, -77.120, &[]),
    (16, "Harborside Head Hwy", 39.260, -77.200, &[7332]),
    (22, "Lanternhouse Road", 39.350, -77.100, &[19310]),
    (23, "Lantern House Rd", 39.3525, -77.100, &[19310]),
    (31, "Tarlborough Pike", 39.270, -77.270, &[5507]),
    (32, "Tarble Ct", 39.210, -77.110, &[12, 14]),
    (33, "Martin Luther King Jr Hwy", 39.230, -77.230, &[4417]),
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
        // The same number again, on the other side of town.
        c.execute("INSERT INTO lines(road_id,fips,geom) VALUES(24,'00001',?1)", [blob(&[(39.350, -77.101), (39.350, -77.099)])])?;
        c.execute("INSERT INTO points(road_id,num,lat,lon,fips) VALUES(24,2100,39.350,-77.100,'00001'),(24,2300,39.350,-77.100,'00001'),(24,2300,39.350,-77.325,'00001')", [])?;
        for (road, side, a, b) in RANGES {
            c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) SELECT road_id,fips,?2,?3,?4,geom FROM lines WHERE road_id=?1", (road, side, a, b))?;
        }
        // Another end of 6th Place, with its numbers but no buildings.
        c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) VALUES(30,'00001',0,19300,19318,?1)", [blob(&[(39.380, -77.021), (39.380, -77.019)])])?;
        // One long road north, met twice by each of two others.
        for (id, name, lines) in [(17, "Marigold Tpke", vec![vec![(39.40, -77.40), (39.50, -77.40)]]),
            (18, "Fernhollow Hwy", vec![vec![(39.41, -77.41), (39.41, -77.39)], vec![(39.415, -77.41), (39.415, -77.39)]]),
            (19, "Oakmeadow Hwy", vec![vec![(39.44, -77.41), (39.44, -77.39)], vec![(39.48, -77.41), (39.48, -77.39)]]),
            (20, "Quillfeather Blvd", vec![vec![(39.46, -77.41), (39.46, -77.39)]]),
            (21, "Hartwell Tillery Pkwy", vec![vec![(39.47, -77.41), (39.47, -77.39)]])] {
            c.execute("INSERT INTO roads(id,key,name,class,lat,lon,metres) VALUES(?1,?2,?2,3,39.45,-77.40,11000)", (id, name))?;
            for l in lines {
                c.execute("INSERT INTO lines(road_id,fips,geom) VALUES(?1,'00001',?2)", (id, blob(&l)))?;
            }
        }
        c.execute("INSERT INTO ranges(road_id,fips,side,a,b,geom) SELECT road_id,fips,1,4701,4799,geom FROM lines WHERE road_id=20", [])?;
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
async fn the_side_that_was_said_tells_two_numbers_apart() {
    let (_d, geo) = town();
    for (street, lon) in [("FM 1960 Road West", Some(-77.3)), ("west fm 1960", Some(-77.3)), ("fm 1960 east", Some(-77.1)), ("1960 road east", Some(-77.1)), ("FM 1960", None)] {
        let got = ask(&geo, "2100", street, None, vec![]).await.filter(|p| p.confidence >= MIN);
        assert_eq!(got.map(|p| (p.lon * 10.0).round() / 10.0), lon, "{street}");
    }
    // Two of them in the west, two kilometres apart.
    assert_eq!(pin(ask(&geo, "2300", "FM 1960 Road West", None, vec![]).await), None);
    assert!(pin(ask(&geo, "2300", "FM 1960 Road East", None, vec![]).await).is_some());
}

#[tokio::test]
async fn the_number_and_the_cross_street_find_a_garbled_name() {
    let (_d, geo) = town();
    assert_eq!(pin(ask(&geo, "1420", "Sorbor McValley Rd", Some("Tillery Court"), vec![]).await).as_deref(), Some("1420 Harbor Valley Rd"));
    // Both only roughly: a careful pin. A little less of each: none.
    let p = ask(&geo, "1420", "Barber Alley Road", Some("Pillory Court"), vec![]).await.unwrap();
    assert!(p.label.starts_with("1420 Harbor Valley Rd") && (MIN..0.7).contains(&p.confidence), "{p:?}");
    assert_eq!(pin(ask(&geo, "1420", "Sorbor McValley Rd", Some("Pillory Court"), vec![]).await), None);
    // The cross street is somewhere else, the number isn't there, or the name is nothing like it: never that house.
    for (n, street, cross) in [("1420", "Sorbor McValley Rd", "Marigold Lane"), ("1999", "Sorbor McValley Rd", "Tillery Court"), ("1420", "Pinckney Dr", "Tillery Court")] {
        let got = pin(ask(&geo, n, street, Some(cross), vec![]).await);
        assert!(got.as_deref().is_none_or(|l| !l.contains("Harbor Valley")), "{n} {street} x {cross}: {got:?}");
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
    let said = |city: &str, cross: Option<&str>| {
        let mention = LocationMention { text: "1420 Harbor Valley Rd".into(), house_number: Some("1420".into()), street: Some("Harbor Valley Rd".into()), city: Some(city.into()), cross_streets: cross.map(str::to_string).into_iter().collect(), ..Default::default() };
        let geo = &geo;
        async move { geo.resolve(&GeoQuery { mention, ..Default::default() }).await.unwrap().unwrap().confidence }
    };
    assert!(said("Bonanza", Some("Tillery Court")).await > 0.9);
    assert!(said("Bonanza", None).await < MIN, "nothing speaks against it being in another town");
    assert!((MIN..0.7).contains(&said("Bonanza", Some("Zumba Pickle")).await), "an address, a stray word and a cross street");
    assert!(said("Bonanza", Some("Marigold Lane")).await < MIN, "the cross street isn't there either");
    assert!(said("West", None).await > 0.9 && said("Street", None).await > 0.9);
}

#[tokio::test]
async fn an_interchange_is_one_place() {
    let (_d, geo) = town();
    let at = async |a: &str, b: &str| {
        let mention = LocationMention { text: format!("{a} and {b}"), street: Some(a.into()), cross_streets: vec![b.into()], ..Default::default() };
        geo.resolve(&GeoQuery { mention, ..Default::default() }).await.unwrap().unwrap()
    };
    let near = at("Northbound Marigold Turnpike", "Fernhollow Highway").await;
    assert!(near.confidence > 0.9 && (300.0..900.0).contains(&near.radius_m), "{near:?}");
    let far = at("Marigold Turnpike", "Oakmeadow Highway").await;
    assert!(far.confidence < 0.6, "they meet twice, kilometres apart: {far:?}");
}

#[tokio::test]
async fn a_box_area_does_not_undo_a_crossing_that_was_heard() {
    let (_d, geo) = town();
    let at = async |a: &str, b: &str| {
        let mention = LocationMention { text: format!("{a} and {b}"), street: Some(a.into()), cross_streets: vec![b.into()], ..Default::default() };
        pin(geo.resolve(&GeoQuery { mention, boxed: vec![(39.0, -77.0), (39.001, -77.0)], ..Default::default() }).await.unwrap())
    };
    assert_eq!(at("Marigold Turnpike", "Quillfeather Boulevard").await.as_deref(), Some("Marigold Tpke & Quillfeather Blvd"));
    // One was heard, and of all it meets only this one sounds like the other.
    assert!(at("Quill Father Boulevard", "Marigold Turnpike").await.is_some());
    assert_eq!(at("Killfetter Boulevard", "Mary Goal Turnpike").await, None, "neither was heard");
}

#[tokio::test]
async fn a_short_cross_street_stands_in_for_a_garbled_address() {
    let (_d, geo) = town();
    let p = ask(&geo, "8412", "Zumba Pickle Ave", Some("Leopard Court"), vec![]).await.unwrap();
    assert!(p.label.starts_with("Leopard Ct") && (MIN..0.7).contains(&p.confidence) && p.radius_m >= 150.0, "{p:?}");
    // One that only sounds alike, or runs on for miles, says nothing of a house.
    assert_eq!(pin(ask(&geo, "8412", "Zumba Pickle Ave", Some("Leotard Court"), vec![]).await), None);
    assert_eq!(pin(ask(&geo, "8412", "Zumba Pickle Ave", Some("Marigold Turnpike"), vec![]).await), None);
}

#[tokio::test]
async fn a_comma_in_the_name_of_a_road() {
    let (_d, geo) = town();
    let at = async |transcript: &str, a: &str| {
        let mention = LocationMention { text: format!("{a} and Marigold Turnpike"), street: Some(a.into()), cross_streets: vec!["Marigold Turnpike".into()], ..Default::default() };
        pin(geo.resolve(&GeoQuery { mention, transcript: transcript.into(), ..Default::default() }).await.unwrap())
    };
    assert_eq!(at("Northbound Hartwell, Tillery Parkway, after Marigold Turnpike.", "Tillery Parkway").await.as_deref(), Some("Hartwell Tillery Pkwy & Marigold Tpke"));
    // There is a street of the shorter name, so the word before the comma is its own.
    assert_eq!(at("Hartwell, Quillfeather Boulevard and Marigold Turnpike.", "Quillfeather Boulevard").await.as_deref(), Some("Quillfeather Blvd & Marigold Tpke"));
    assert_ne!(at("Engine 5, Tillery Parkway and Marigold Turnpike.", "Tillery Parkway").await.as_deref(), Some("Hartwell Tillery Pkwy & Marigold Tpke"), "only half of the name");
}

#[tokio::test]
async fn a_street_listed_twice_is_no_rival_of_itself() {
    let (_dir, geo) = town();
    let p = ask(&geo, "19310", "Lanternhouse Road", None, vec![]).await.unwrap();
    assert!(p.label == "19310 Lanternhouse Road" && p.confidence > 0.9, "{p:?}");
}

/// A handful of roads are pikes, so the type says which name was meant.
#[tokio::test]
async fn the_only_pike_that_sounds_like_it() {
    let (_dir, geo) = town();
    assert_eq!(pin(ask(&geo, "5507", "Tarble Pike", None, vec![]).await).as_deref(), Some("5507 Tarlborough Pike"));
    assert_eq!(pin(ask(&geo, "5507", "Zumbel Pike", None, vec![]).await), None, "sounds like none");
    assert_eq!(pin(ask(&geo, "12", "Tarble Court", None, vec![]).await).as_deref(), Some("12 Tarble Ct"));
}

#[tokio::test]
async fn a_street_known_by_its_letters() {
    let (_dir, geo) = town();
    for said in ["MLK", "MLK Junior Highway", "Martin Luther King Highway"] {
        assert_eq!(pin(ask(&geo, "4417", said, None, vec![]).await).as_deref(), Some("4417 Martin Luther King Jr Hwy"), "{said}");
    }
}

#[tokio::test]
async fn the_house_by_the_corner_is_no_rival_of_the_corner() {
    let (_dir, geo) = town();
    let p = ask(&geo, "4711", "Quillfallow Blvd", Some("Marigold Tpke"), vec![]).await;
    assert_eq!(pin(p).as_deref(), Some("Quillfeather Blvd & Marigold Tpke"));
}

#[tokio::test]
async fn a_town_in_the_name_of_a_road_was_not_said() {
    let (_d, geo) = town();
    let at = |transcript: &str| {
        let mention = LocationMention { text: "7332 Harborside Head Hwy".into(), house_number: Some("7332".into()), street: Some("Harborside Head Hwy".into()), city: Some("Harborside".into()), ..Default::default() };
        let (geo, transcript) = (&geo, transcript.to_string());
        async move { geo.resolve(&GeoQuery { mention, transcript, ..Default::default() }).await.unwrap().map_or(0.0, |p| p.confidence) }
    };
    assert!(at("Rescue Local, 7332, Harborside Head Hwy, Engine 821.").await > 0.9);
    assert!(at("7332 Harborside Head Hwy in Harborside, Engine 821.").await < 0.6, "the town was named as well, and is far away");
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

#[tokio::test]
async fn a_house_number_and_a_numbered_street_written_as_one() {
    let (_d, geo) = town();
    let at = |street: &'static str| {
        let (geo, mention) = (&geo, LocationMention { text: street.into(), street: Some(street.into()), ..Default::default() });
        async move { pin(geo.resolve(&GeoQuery { mention, transcript: format!("{street}, vandalism."), ..Default::default() }).await.unwrap()) }
    };
    assert_eq!(at("231406th Street").await.as_deref(), Some("23140 6th St"));
    assert_eq!(at("725343rd Court").await.as_deref(), Some("7253 43rd Ct"));
    // 23100 and 6th, added up.
    assert_eq!(at("23106th Street").await.as_deref(), Some("23100 6th St"));
    // Both 3560 2nd and 3500 62nd exist, and nothing tells which.
    assert_eq!(at("3562nd Avenue").await, None);
    // A real 1206th Street, though 1200 6th Street exists too.
    assert!(at("1206th Street").await.is_none_or(|l| l.starts_with("1206th St")));
    // 1932 on the one side of town, and 19320 right beside the last number that is known on the other.
    assert_eq!(at("19326th Place").await, None);
    // No such house.
    assert_eq!(at("990006th Street").await, None);
}
