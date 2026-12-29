//! Which county a point is in, its outline, and its neighbours, from the Census TIGERweb service.

use crate::plane::{Pt, dist_to_area};
use anyhow::{Context, Result};
use serde_json::Value;
use sm_core::config::County;

const URL: &str = "https://tigerweb.geo.census.gov/arcgis/rest/services/TIGERweb/State_County/MapServer/1/query";
const STATES: &str = "01AL02AK04AZ05AR06CA08CO09CT10DE11DC12FL13GA15HI16ID17IL18IN19IA20KS21KY22LA23ME24MD25MA26MI27MN28MS29MO30MT31NE32NV33NH34NJ35NM36NY37NC38ND39OH40OK41OR42PA44RI45SC46SD47TN48TX49UT50VT51VA53WA54WV55WI56WY60AS66GU69MP72PR78VI";

pub fn state_of(fips: &str) -> &'static str {
    let code = fips.get(..2).unwrap_or("");
    (0..STATES.len() / 4).map(|i| &STATES[i * 4..i * 4 + 4]).find(|s| s[..2] == *code).map_or("", |s| &s[2..])
}

pub struct Outline {
    pub county: County,
    pub rings: Vec<Vec<Pt>>,
}

async fn query(http: &reqwest::Client, args: &[(&str, String)]) -> Result<Vec<Outline>> {
    let mut form = vec![("outFields", "GEOID,NAME".to_string()), ("returnGeometry", "true".into()), ("outSR", "4326".into()), ("f", "json".into())];
    form.extend(args.iter().cloned());
    let v: Value = http.post(URL).form(&form).send().await.context("the Census county service can't be reached")?.error_for_status()?.json().await?;
    let list = v["features"].as_array().context("the Census county service didn't answer as expected; try again in a minute")?;
    Ok(list.iter().filter_map(|f| {
        let fips = f["attributes"]["GEOID"].as_str()?.to_string();
        let rings: Vec<Vec<Pt>> = f["geometry"]["rings"].as_array()?.iter()
            .map(|r| r.as_array().into_iter().flatten().filter_map(|p| Some((p[1].as_f64()?, p[0].as_f64()?))).collect()).collect();
        let mut b = [180.0f64, 90.0, -180.0, -90.0];
        for (lat, lon) in rings.iter().flatten() {
            b = [b[0].min(*lon), b[1].min(*lat), b[2].max(*lon), b[3].max(*lat)];
        }
        Some(Outline { county: County { state: state_of(&fips).into(), name: f["attributes"]["NAME"].as_str()?.into(), fips, bbox: b }, rings })
    }).collect())
}

/// The county here first, then others within 40 km, nearest first.
pub async fn at(http: &reqwest::Client, lat: f64, lon: f64) -> Result<Vec<County>> {
    let mut found = query(http, &[
        ("geometry", format!("{lon},{lat}")), ("geometryType", "esriGeometryPoint".into()), ("inSR", "4326".into()), ("spatialRel", "esriSpatialRelIntersects".into()),
        ("distance", "40000".into()), ("units", "esriSRUnit_Meter".into()), ("maxAllowableOffset", "0.0005".into()),
    ]).await?;
    found.sort_by(|a, b| dist_to_area((lat, lon), &a.rings).total_cmp(&dist_to_area((lat, lon), &b.rings)));
    Ok(found.into_iter().map(|o| o.county).collect())
}

/// Counties by name, "Harris County", in a state, "TX". Those the Census doesn't know are left out.
pub async fn named(http: &reqwest::Client, state: &str, names: &[String]) -> Result<Vec<County>> {
    let code = (0..STATES.len() / 4).map(|i| &STATES[i * 4..i * 4 + 4]).find(|s| s[2..].eq_ignore_ascii_case(state.trim())).map(|s| &s[..2]).with_context(|| format!("'{state}' isn't a state"))?;
    let list: Vec<String> = names.iter().map(|n| n.trim()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_alphabetic() || " .'-".contains(c))).map(|n| format!("'{}'", n.to_uppercase().replace('\'', "''"))).collect();
    anyhow::ensure!(!list.is_empty(), "no county is named");
    let found = query(http, &[("where", format!("STATE='{code}' AND UPPER(NAME) IN ({})", list.join(","))), ("maxAllowableOffset", "0.0005".into())]).await?;
    let place = |c: &County| names.iter().position(|n| n.trim().eq_ignore_ascii_case(&c.name));
    let mut found: Vec<County> = found.into_iter().map(|o| o.county).collect();
    found.sort_by_key(place);
    Ok(found)
}

pub async fn outline(http: &reqwest::Client, fips: &str) -> Result<Outline> {
    anyhow::ensure!(fips.len() == 5 && fips.bytes().all(|b| b.is_ascii_digit()), "'{fips}' isn't a county code");
    query(http, &[("where", format!("GEOID='{fips}'")), ("maxAllowableOffset", "0.0003".into())]).await?.pop().with_context(|| format!("the Census has no county {fips}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn states() {
        assert_eq!((super::state_of("24031"), super::state_of("48201"), super::state_of("99")), ("MD", "TX", ""));
    }
}
