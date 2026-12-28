//! Online services, asked only when the local data has no good answer. Whatever they return has to be
//! the street and number that were said, inside the covered area.

use crate::plane::Pt;
use crate::resolve::Cand;
use crate::store::Store;
use crate::street::{self, Name};
use crate::{places, words};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sm_core::config::{Config, County};
use sm_core::{GeoMethod, LocationMention, now_ms};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

const DAY_MS: i64 = 86_400_000;
/// Unit numbers are shorter than this.
const LONGEST_UNIT: u32 = 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hit {
    pub lat: f64,
    pub lon: f64,
    pub number: Option<String>,
    pub road: Option<String>,
    pub name: Option<String>,
    pub label: String,
}

#[derive(Default)]
pub struct Online {
    /// Nominatim's and LocationIQ's free plans allow one request a second.
    turn: Mutex<Option<Instant>>,
}

impl Online {
    async fn wait_turn(&self) {
        let mut last = self.turn.lock().await;
        if let Some(t) = *last {
            tokio::time::sleep_until(t + Duration::from_millis(1100)).await;
        }
        *last = Some(Instant::now());
    }

    async fn ask(&self, http: &reqwest::Client, provider: &str, text: &str, cfg: &Config) -> Result<Vec<Hit>> {
        let bbox = cfg.site.counties.iter().fold([180.0f64, 90.0, -180.0, -90.0], |b, c| [b[0].min(c.bbox[0]), b[1].min(c.bbox[1]), b[2].max(c.bbox[2]), b[3].max(c.bbox[3])]);
        let s = |v: &Value| v.as_str().map(str::to_string);
        let num = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
        let get = |url: &'static str, args: Vec<(&'static str, String)>| {
            let req = http.get(url).query(&args).timeout(Duration::from_secs(12));
            async move {
                // Without the URL: it can carry a key.
                let res = req.send().await.map_err(reqwest::Error::without_url)?;
                if res.status() == reqwest::StatusCode::NOT_FOUND {
                    return Ok(Value::Null);
                }
                if !res.status().is_success() {
                    bail!("answered {}", res.status());
                }
                res.json::<Value>().await.map_err(|e| e.without_url().into())
            }
        };
        let hits = match provider {
            "census" => {
                let v = get("https://geocoding.geo.census.gov/geocoder/locations/onelineaddress", vec![("address", text.into()), ("benchmark", "Public_AR_Current".into()), ("format", "json".into())]).await?;
                v["result"]["addressMatches"].as_array().into_iter().flatten().filter_map(|m| {
                    let label = s(&m["matchedAddress"])?;
                    let (number, road) = crate::parse::split_number(label.split(',').next()?);
                    Some(Hit { lat: m["coordinates"]["y"].as_f64()?, lon: m["coordinates"]["x"].as_f64()?, number, road: Some(road), name: None, label })
                }).collect()
            }
            "nominatim" | "locationiq" => {
                self.wait_turn().await;
                let mut args = vec![("q", text.to_string()), ("format", "json".into()), ("addressdetails", "1".into()), ("limit", "8".into()), ("bounded", "1".into()), ("viewbox", format!("{},{},{},{}", bbox[0], bbox[3], bbox[2], bbox[1]))];
                let url = if provider == "nominatim" { "https://nominatim.openstreetmap.org/search" } else {
                    args.push(("key", cfg.geo.locationiq_key.clone()));
                    "https://us1.locationiq.com/v1/search"
                };
                get(url, args).await?.as_array().into_iter().flatten().filter_map(|m| {
                    let label = s(&m["display_name"])?;
                    let a = &m["address"];
                    Some(Hit { lat: num(&m["lat"])?, lon: num(&m["lon"])?, number: s(&a["house_number"]), road: s(&a["road"]), name: s(&m["name"]).filter(|n| !n.is_empty()).or_else(|| label.split(',').next().map(str::to_string)), label })
                }).collect()
            }
            "google" => {
                let v = get("https://maps.googleapis.com/maps/api/geocode/json", vec![("address", text.into()), ("key", cfg.geo.google_key.clone()), ("bounds", format!("{},{}|{},{}", bbox[1], bbox[0], bbox[3], bbox[2]))]).await?;
                if let Some(e) = v["status"].as_str().filter(|x| !matches!(*x, "OK" | "ZERO_RESULTS")) {
                    bail!("answered {e}");
                }
                v["results"].as_array().into_iter().flatten().filter_map(|m| {
                    let part = |t: &str| m["address_components"].as_array()?.iter().find(|c| c["types"].as_array().is_some_and(|x| x.iter().any(|y| y == t))).and_then(|c| s(&c["long_name"]));
                    let label = s(&m["formatted_address"])?;
                    Some(Hit { lat: m["geometry"]["location"]["lat"].as_f64()?, lon: m["geometry"]["location"]["lng"].as_f64()?, number: part("street_number"), road: part("route"), name: part("point_of_interest").or_else(|| part("establishment")).or_else(|| part("premise")), label })
                }).collect()
            }
            other => bail!("unknown map service “{other}”"),
        };
        Ok(hits)
    }

    /// Hits for the text, from the cache when asked before.
    pub async fn lookup(&self, http: &reqwest::Client, store: &Store, provider: &str, text: &str, cfg: &Config) -> Result<Vec<Hit>> {
        let key = format!("{provider}|{}", text.to_lowercase());
        if let Some(old) = store.online_cached(&key, now_ms() - 7 * DAY_MS)?.or(store.online_cached(&key, now_ms() - 90 * DAY_MS)?.filter(|a| a != "[]")) {
            return serde_json::from_str(&old).context("cache");
        }
        let hits = self.ask(http, provider, text, cfg).await?;
        store.cache_online(&key, &serde_json::to_string(&hits)?, now_ms())?;
        Ok(hits)
    }
}

pub fn usable(provider: &str, cfg: &Config) -> bool {
    match provider { "google" => !cfg.geo.google_key.is_empty(), "locationiq" => !cfg.geo.locationiq_key.is_empty(), _ => true }
}

/// What to ask for: only words that were said, plus the county's state so the search is in the right country corner.
pub fn question(m: &LocationMention, provider: &str, counties: &[County], area: &str) -> Option<String> {
    let c = counties.first()?;
    if calls_the_county(m, counties) {
        return None;
    }
    let what = match (&m.house_number, &m.street, &m.place) {
        (Some(n), Some(s), _) => format!("{} {s}", words::house_number(n)?),
        // The Census only knows addresses.
        (_, _, Some(p)) if provider != "census" => p.clone(),
        _ => return None,
    };
    let town = m.city.clone().or_else(|| Some(area.to_string()).filter(|a| !a.trim().is_empty())).unwrap_or_else(|| c.name.clone());
    Some(format!("{what}, {town}, {}", c.state))
}

/// "729 Fairfield" on Fairfield County's radio is unit 729 calling the county's dispatcher, not a house on Fairfield Avenue.
fn calls_the_county(m: &LocationMention, counties: &[County]) -> bool {
    let (Some(n), Some(street), true) = (m.house_number.as_deref().and_then(words::house_number), &m.street, m.cross_streets.is_empty()) else { return false };
    let said = street.trim().to_lowercase();
    n < LONGEST_UNIT && counties.iter().any(|c| { let name = c.name.to_lowercase(); said == name || name.strip_suffix(" county").or(name.strip_suffix(" parish")) == Some(said.as_str()) })
}

/// Turns an answer into a candidate if it is what was said.
pub fn check(h: &Hit, m: &LocationMention, provider: &str, covered: impl Fn(Pt) -> bool) -> Option<Cand> {
    let at = (h.lat, h.lon);
    if !covered(at) {
        return None;
    }
    let (score, radius, why) = if let (Some(n), Some(s)) = (&m.house_number, &m.street) {
        let same_number = h.number.as_deref().and_then(words::house_number) == words::house_number(n);
        let (said, real) = (Name::new(s), Name::mapped(h.road.as_deref()?));
        let like = street::likeness(&said, &real);
        let kinds = said.street.kind.is_empty() || real.street.kind.is_empty() || said.street.kind == real.street.kind;
        if !same_number || like < 0.88 || !kinds {
            return None;
        }
        (0.88 * f64::from(like), 60.0, format!("{provider} has this exact address"))
    } else {
        let p = m.place.as_deref()?;
        let like = places::Said::new(p).matches(&places::Key::new(h.name.as_deref()?, ""));
        if like < 0.85 {
            return None;
        }
        (0.8 * f64::from(like), 120.0, format!("{provider} knows a place by this name"))
    };
    let label = h.label.split(", ").take(3).collect::<Vec<_>>().join(", ");
    Some(Cand { at, label, score, radius, method: GeoMethod::Online, reasons: vec![why], alike: None, like: None, is_same_name: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_unit_calling_the_county_is_not_an_address() {
        let counties = [County { fips: "1".into(), name: "Fairfield County".into(), state: "OH".into(), bbox: [0.0; 4] }];
        let ask = |n: &str, street: &str, cross: &[&str]| question(&LocationMention { house_number: Some(n.into()), street: Some(street.into()), cross_streets: cross.iter().map(|c| c.to_string()).collect(), ..Default::default() }, "x", &counties, "");
        assert_eq!(ask("729", "Fairfield", &[]), None);
        assert!(ask("729", "Fairfield Avenue", &[]).is_some());
        assert!(ask("729", "Fairfield", &["Main Street"]).is_some());
        assert!(ask("7290", "Fairfield", &[]).is_some());
    }

    #[test]
    fn a_matching_number_on_another_street_is_refused() {
        let hit = |road: &str, number: &str| Hit { lat: 39.0, lon: -77.0, number: Some(number.into()), road: Some(road.into()), name: None, label: format!("{number} {road}") };
        let m = LocationMention { house_number: Some("3851".into()), street: Some("Birkenridge Dr".into()), ..Default::default() };
        assert!(check(&hit("Woodbriar Drive", "3851"), &m, "x", |_| true).is_none());
        assert!(check(&hit("Birkenridge Drive", "3853"), &m, "x", |_| true).is_none());
        assert!(check(&hit("Birkenridge Drive", "3851"), &m, "x", |_| false).is_none());
        assert!(check(&hit("Birkenridge Drive", "3851"), &m, "x", |_| true).is_some());
    }
}
