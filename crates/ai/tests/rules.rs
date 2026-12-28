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
