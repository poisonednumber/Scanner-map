//! Realistic transmissions against what a person would write down.

use serde_json::Value;
use sm_ai::{ExtractRequest, rules};
use sm_core::{Extraction, Service, TalkgroupRole};

pub fn request(v: &Value) -> ExtractRequest {
    ExtractRequest {
        transcript: v["t"].as_str().unwrap().into(), area: "Montgomery County".into(),
        role: TalkgroupRole::parse(v["role"].as_str().unwrap()).unwrap(), service: Service::parse(v["service"].as_str().unwrap()).unwrap(), ..Default::default()
    }
}

/// What differs from the expected reading, in words.
pub fn differences(v: &Value, ex: &Extraction) -> Vec<String> {
    let mut bad = vec![];
    let mut check = |what: &str, want: String, got: String| if want != got { bad.push(format!("{what}: wanted {want}, got {got}")) };
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    check("category", s("cat"), ex.category.clone().unwrap_or_default());
    if let Some(n) = v["new"].as_bool() {
        check("new", n.to_string(), ex.is_new_dispatch.to_string());
    }
    let units: Vec<String> = ex.units.iter().map(|u| if s("units").contains(&format!("{}:?", u.name)) { format!("{}:?", u.name) } else { format!("{}:{}", u.name, u.status.map_or("-", |s| s.as_str())) }).collect();
    let sorted = |mut l: Vec<String>| { l.sort(); l.join(",") };
    check("units", sorted(s("units").split(',').filter(|u| !u.is_empty()).map(str::to_string).collect()), sorted(units));
    let loc = ex.locations.first().map(|l| match (&l.street, &l.place) {
        (None, Some(p)) | (Some(_), Some(p)) if s("loc").starts_with("place|") => format!("place|{p}|"),
        _ => format!("{}|{}|{}", l.house_number.clone().unwrap_or_default(), l.street.clone().unwrap_or_default(), l.cross_streets.join(";")),
    });
    if v.get("loc").is_some() {
        check("location", s("loc"), loc.unwrap_or_default());
    }
    check("others", v["others"].as_u64().unwrap_or(0).to_string(), ex.others.len().to_string());
    if !s("status").is_empty() {
        check("status", s("status"), ex.incident_status.map_or("-", |x| x.as_str()).into());
    }
    if !s("prio").is_empty() {
        check("priority", s("prio"), ex.priority.map_or("-", |x| x.as_str()).into());
    }
    bad
}

#[test]
fn reads_realistic_calls() {
    let mut wrong = 0;
    let mut n = 0;
    for line in include_str!("data/calls.jsonl").lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        let ex = rules::extract(&request(&v));
        n += 1;
        let mut bad = differences(&v, &ex);
        if v["type"].as_str() != ex.incident_type.as_deref() {
            bad.push(format!("type: wanted {}, got {:?}", v["type"], ex.incident_type));
        }
        if !bad.is_empty() {
            wrong += 1;
            println!("{}\n    {}", v["t"], bad.join("\n    "));
        }
    }
    assert_eq!(wrong, 0, "{wrong} of {n} calls read differently");
}

#[test]
fn addresses_read_in_pieces() {
    let first = |t: &str| {
        let req = ExtractRequest { transcript: t.into(), role: TalkgroupRole::Dispatch, ..Default::default() };
        let m = sm_ai::rules::extract(&req).locations.into_iter().find(|l| l.street.is_some()).unwrap_or_default();
        (m.house_number.unwrap_or_default(), m.street.unwrap_or_default(), m.cross_streets)
    };
    for (said, number, street, cross) in [
        ("14, 520, High Fern Road, cross street, High Fern Way, trouble breathing.", "14520", "High Fern Road", Some("High Fern Way")),
        ("Elm Apartments, 15, 610 Longmoor Dr, unit 4, sick person.", "15610", "Longmoor Dr", None),
        ("31005, 42 Birch Court, Cross St, Marlow Hall Dr, trouble breathing.", "3100542", "Birch Court", Some("Marlow Hall Dr")),
        ("Club Apartments, 14526, King, Thornwick Court, unit 3, sick person.", "14526", "King Thornwick Court", None),
        ("41, 16, Longmoor Dr, Cross Strait, Marlow Hall Dr, sick person.", "4116", "Longmoor Dr", Some("Marlow Hall Dr")),
        // These are what they say.
        ("Engine 15, 610 Longmoor Dr, sick person.", "610", "Longmoor Dr", None),
        ("Box 28, 11, 230 Longmoor Dr, sick person.", "230", "Longmoor Dr", None),
        ("24 Birch Court, sick person.", "24", "Birch Court", None),
    ] {
        assert_eq!(first(said), (number.into(), street.into(), cross.map(str::to_string).into_iter().collect::<Vec<_>>()), "{said}");
    }
}

/// Recordings start late and break off anywhere.
#[test]
fn a_call_that_breaks_off_anywhere_can_be_read() {
    let calls: Vec<Value> = include_str!("data/calls.jsonl").lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let mut said: Vec<String> = calls.iter().map(|v| v["t"].as_str().unwrap().to_string()).collect();
    for way in ["North", "South", "East", "West"] {
        said.extend(["13690 {} at 1647.", "Copy, 300 cell 200 {} and Logan.", "4500 {} and", "At 200 {} at the park.", "125 West 200 {} and Center Street."].map(|s| s.replace("{}", way)));
    }
    for s in &said {
        let words: Vec<&str> = s.split_whitespace().collect();
        for n in 0..=words.len() {
            for part in [&words[..n], &words[n..]] {
                rules::extract(&ExtractRequest { transcript: part.join(" "), role: TalkgroupRole::Dispatch, ..Default::default() });
            }
        }
    }
}
