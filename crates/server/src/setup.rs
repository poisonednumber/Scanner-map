//! First run: the first account, the area, and "that's it".

use crate::auth::{Setup, User, hash_password, needs_admin, sign_in, valid_credentials};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::{Json, Router, routing::{get, post}};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::now_ms;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/setup/admin", post(admin))
        .route("/api/setup/finish", post(finish))
        .route("/api/geo/counties", get(counties))
        .route("/api/geo/zips", get(zips))
        .route("/api/geo/status", get(area))
        .route("/api/geo/build", post(build))
        .route("/api/geo/search", get(search))
}

#[derive(Deserialize)]
struct Account {
    username: String,
    password: String,
}
async fn admin(State(app): S, _: Setup, headers: HeaderMap, Json(a): Json<Account>) -> Result<Response, ApiError> {
    if !needs_admin(&app).await? {
        return Err(ApiError::bad("There's an admin already. Sign in, or add accounts in Settings > Users."));
    }
    valid_credentials(&a.username, &a.password)?;
    let username = a.username.trim().to_string();
    let name = username.clone();
    let id = app.db.write_async(move |tx| {
        // Two browsers at once: only the first makes an admin.
        if tx.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE role='admin')", [], |r| r.get::<_, bool>(0))? {
            return Ok(None);
        }
        tx.execute("INSERT INTO users(username,password_hash,role,created_at) VALUES(?1,?2,'admin',?3)", params![name, hash_password(&a.password)?, now_ms()])?;
        Ok(Some(tx.last_insert_rowid()))
    }).await?.ok_or_else(|| ApiError::bad("Someone else just created the admin account."))?;
    sign_in(&app, &headers, User { id, username, role: "admin".into() }).await
}
async fn finish(State(app): S, who: Setup) -> ApiResult<Value> {
    if who.0.is_none() {
        return Err(ApiError::bad("Create an account first."));
    }
    app.cfg.update(|c| c.setup_complete = true)?;
    crate::moving::settled(app.cfg.data_dir())?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Point {
    lat: f64,
    lon: f64,
}
async fn counties(State(app): S, _: Setup, Query(p): Query<Point>) -> ApiResult<Value> {
    let list = app.geo.counties_at(p.lat, p.lon).await.map_err(|e| ApiError::upstream(&e))?;
    Ok(Json(json!({ "counties": list })))
}
/// A ZIP code in each chosen county, for opening RadioReference's page of it.
async fn zips(State(app): S, _: Setup) -> ApiResult<Value> {
    const MOST: usize = 6;
    let site = app.cfg.get().site.clone();
    let http = crate::settings::client().map_err(|e| ApiError::upstream(&e.into()))?;
    let look = site.counties.iter().take(MOST).map(|c| {
        let http = &http;
        // An oddly shaped county can miss the middle of its own box, so a few more places are tried.
        let inside = [(0.5, 0.5), (0.5, 0.7), (0.5, 0.3), (0.7, 0.5), (0.3, 0.5)].map(|(up, across)| (c.bbox[1] + up * (c.bbox[3] - c.bbox[1]), c.bbox[0] + across * (c.bbox[2] - c.bbox[0])));
        async move {
            // The chosen spot itself where it's in this county.
            for (lat, lon) in std::iter::once((site.lat, site.lon)).chain(inside) {
                match zip_at(http, lat, lon, &c.fips).await {
                    Ok(Some(zip)) => return Some(json!({ "zip": zip, "county": c.name, "state": c.state })),
                    Ok(None) => {}
                    Err(e) => tracing::debug!("No ZIP code for {}: {e:#}", c.name),
                }
            }
            None
        }
    });
    let places: Vec<Value> = futures_util::future::join_all(look).await.into_iter().flatten().collect();
    Ok(Json(json!({ "places": places })))
}
/// None when the point isn't in that county, or has no ZIP code.
async fn zip_at(http: &reqwest::Client, lat: f64, lon: f64, fips: &str) -> anyhow::Result<Option<String>> {
    let args = [("x", lon.to_string()), ("y", lat.to_string()), ("benchmark", "Public_AR_Current".into()), ("vintage", "Current_Current".into()), ("layers", "all".into()), ("format", "json".into())];
    let v: Value = http.get("https://geocoding.geo.census.gov/geocoder/geographies/coordinates").query(&args).send().await?.error_for_status()?.json().await?;
    Ok(zip_in(&v["result"]["geographies"], fips))
}
fn zip_in(found: &Value, fips: &str) -> Option<String> {
    let first = |layer: &str| found.as_object()?.iter().find(|(k, _)| k.ends_with(layer))?.1[0]["GEOID"].as_str();
    (first("Counties")? == fips).then(|| first("ZIP Code Tabulation Areas").map(String::from))?
}

async fn area(State(app): S, _: Setup) -> ApiResult<Value> {
    let status = app.geo.area_status();
    let built = status.counties.iter().filter_map(|c| c.built_at).max();
    let mut v = serde_json::to_value(status)?;
    v["builtAt"] = built.into();
    Ok(Json(v))
}
async fn build(State(app): S, _: Setup) -> ApiResult<Value> {
    build_area(&app);
    Ok(Json(json!({})))
}
/// In the background; progress goes out as the "area" job.
pub(crate) fn build_area(app: &App) {
    let app = app.clone();
    tokio::spawn(async move {
        if let Err(e) = app.geo.build_area().await {
            tracing::error!("Couldn't get the local street data: {e:#}");
        }
        app.bus.send(sm_core::Event::StatusChanged);
    });
}
#[derive(Deserialize)]
struct Q {
    q: String,
}
async fn search(State(app): S, _: Setup, Query(q): Query<Q>) -> ApiResult<Value> {
    let places = app.geo.search(&q.q, true).await.map_err(|e| ApiError::upstream(&e))?;
    Ok(Json(json!({ "places": places })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zip_counts_only_in_its_county() {
        let v = json!({ "2020 Census ZIP Code Tabulation Areas": [{ "GEOID": "20850" }], "Counties": [{ "GEOID": "24031" }] });
        assert_eq!((zip_in(&v, "24031").as_deref(), zip_in(&v, "24033"), zip_in(&json!({}), "24031")), (Some("20850"), None, None));
    }
}
