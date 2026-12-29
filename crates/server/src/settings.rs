//! Settings, alert rules, engines and the "does it work?" buttons.

use crate::auth::{Admin, Setup};
use crate::{ApiError, ApiResult, App, S};
use axum::extract::{Path, Query, State};
use axum::{Json, Router, routing::{get, post, put}};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::Config;
use sm_core::config::{Ai, Discord, NotifyChannel, Speech, TrpSource};
use sm_engine::EngineKind;
use std::time::Duration;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/config", get(config).put(set_config))
        .route("/api/hardware", get(hardware))
        .route("/api/engines", get(engines))
        .route("/api/engines/install", post(install))
        .route("/api/engines/{kind}/restart", post(restart_engine))
        .route("/api/test/speech", post(test_speech))
        .route("/api/test/ai", post(test_ai))
        .route("/api/test/discord", post(test_discord))
        .route("/api/discord/info", get(discord_info))
        .route("/api/discord/remove-old", post(remove_old_channels))
        .route("/api/discord/channels", get(all_channels))
        .route("/api/discord/delete-channels", post(delete_channels))
        .route("/api/discord/group-by", post(group_channels))
        .route("/api/discord/organize", get(plan_channels).post(organize_channels))
        .route("/api/test/notify", post(test_notify))
        .route("/api/test/source", post(test_source))
        .route("/api/ai/pause", post(pause_ai))
        .route("/api/ollama", get(ollama))
        .route("/api/alert-rules", get(rules).post(add_rule))
        .route("/api/alert-rules/{id}", put(set_rule).delete(remove_rule))
}

async fn config(State(app): S, _: Setup) -> ApiResult<Config> {
    Ok(Json(app.cfg.get().masked()))
}

async fn set_config(State(app): S, _: Setup, Json(new): Json<Config>) -> ApiResult<Config> {
    check(&new)?;
    let area_before = app.cfg.get().site.counties.clone();
    let saved = app.cfg.update(|c| {
        let complete = c.setup_complete;
        *c = new.unmasked(c);
        // Only the setup's own last step says it's finished.
        c.setup_complete = complete;
    })?;
    if saved.site.counties != area_before && !saved.site.counties.is_empty() {
        crate::setup::build_area(&app);
    }
    app.bus.send(sm_core::Event::StatusChanged);
    Ok(Json(saved.masked()))
}

#[derive(Deserialize)]
struct Pause {
    paused: bool,
}
async fn pause_ai(State(app): S, _: Admin, Json(p): Json<Pause>) -> ApiResult<Value> {
    app.cfg.update(|c| c.ai.paused = p.paused)?;
    app.bus.send(sm_core::Event::StatusChanged);
    Ok(Json(json!({ "paused": p.paused })))
}

fn check(c: &Config) -> Result<(), ApiError> {
    if c.web.port == 0 || c.web.upload_ports.contains(&0) {
        return Err(ApiError::bad("Ports are between 1 and 65535."));
    }
    if !matches!(c.web.access.as_str(), "open" | "login") {
        return Err(ApiError::bad("Access is open or login."));
    }
    if !crate::remote::WAYS.contains(&c.remote.way.as_str()) {
        return Err(ApiError::bad("There's no such way to connect."));
    }
    if !matches!(c.storage.audio_format.as_str(), "m4a" | "original") {
        return Err(ApiError::bad("Recordings are kept as m4a or original."));
    }
    if !matches!(c.notify.discord.audio.as_str(), "link" | "file" | "both" | "off") {
        return Err(ApiError::bad("Audio on Discord is link, file, both or off."));
    }
    is_grouping(&c.notify.discord.talkgroup_groups)?;
    are_channel_rules(&c.notify.discord.organize)?;
    if !matches!(c.cad.ai_duplicates.as_str(), "off" | "suggest" | "merge") {
        return Err(ApiError::bad("Choose what to do with incidents listed twice"));
    }
    if !matches!(c.checkup.schedule.as_str(), "off" | "daily" | "weekly") || c.checkup.hour > 23 {
        return Err(ApiError::bad("The AI checkup runs off, daily or weekly, at an hour from 0 to 23."));
    }
    if c.web.bind.parse::<std::net::IpAddr>().is_err() {
        return Err(ApiError::bad("The listening address should be an IP address; 0.0.0.0 means all of them."));
    }
    let urls = [&c.speech.url, &c.ai.url, &c.web.public_url, &c.web.map_style_url].into_iter().chain(c.ingest.trunk_recorder_pro.iter().map(|s| &s.url)).chain(c.notify.channels.iter().map(|n| &n.url)).chain(c.speech.helpers.iter().map(|h| &h.url)).chain(c.ai.backups.iter().map(|b| &b.url));
    for u in urls.filter(|u| !u.is_empty()) {
        if !reqwest::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host()) {
            return Err(ApiError::bad(format!("\"{u}\" isn't a web address. It should start with http:// or https://.")));
        }
    }
    Ok(())
}

async fn hardware(State(_): S, _: Setup) -> ApiResult<Value> {
    let hw = tokio::task::spawn_blocking(sm_engine::detect_hardware).await?;
    let recommendation = sm_engine::recommend(&hw);
    Ok(Json(json!({ "hardware": hw, "recommendation": recommendation, "catalog": sm_engine::catalog() })))
}
async fn engines(State(app): S, _: Setup) -> ApiResult<Value> {
    Ok(Json(json!({ "engines": app.engines.status(), "transcribers": app.speech.shares() })))
}

fn kind(k: &str) -> Result<EngineKind, ApiError> {
    match k {
        "speech" => Ok(EngineKind::Speech),
        "ai" => Ok(EngineKind::Ai),
        _ => Err(ApiError::bad("That engine isn't known.")),
    }
}

#[derive(Deserialize)]
struct Install {
    kind: String,
    model: String,
    accel: String,
}
/// Returns at once; progress comes over the web socket. Settings switch to the engine once it's ready.
async fn install(State(app): S, _: Setup, Json(i): Json<Install>) -> ApiResult<Value> {
    let k = kind(&i.kind)?;
    tokio::spawn(async move {
        if let Err(e) = app.engines.install(k, &i.model, &i.accel).await {
            tracing::error!("Couldn't install the {} engine: {e:#}", i.kind);
            return;
        }
        let saved = app.cfg.update(|c| match k {
            EngineKind::Speech => { c.speech.provider = "managed".into(); c.speech.model = i.model; c.speech.accel = i.accel; }
            EngineKind::Ai => { c.ai.provider = "managed".into(); c.ai.model = i.model; c.ai.accel = i.accel; }
        });
        if let Err(e) = saved {
            tracing::error!("The engine is installed, but the setting couldn't be saved: {e:#}");
        }
        app.bus.send(sm_core::Event::StatusChanged);
        // The first start on a graphics card takes a while; better now than with the first call.
        if k == EngineKind::Speech && let Err(e) = app.speech.test(&app.cfg.get().speech).await {
            tracing::error!("The speech engine is installed but doesn't work yet: {e:#}");
        }
    });
    Ok(Json(json!({})))
}
async fn restart_engine(State(app): S, _: Admin, Path(k): Path<String>) -> ApiResult<Value> {
    app.engines.stop(kind(&k)?).await;
    Ok(Json(json!({})))
}

/// A test that fails is still a good answer: `{ok:false, message}` says why.
pub(crate) async fn outcome(test: impl Future<Output = anyhow::Result<String>>) -> ApiResult<Value> {
    Ok(Json(match tokio::time::timeout(Duration::from_secs(120), test).await {
        Ok(Ok(m)) => json!({ "ok": true, "message": m }),
        Ok(Err(e)) => json!({ "ok": false, "message": format!("{e:#}") }),
        Err(_) => json!({ "ok": false, "message": "No answer after two minutes." }),
    }))
}

async fn test_speech(State(app): S, _: Setup, Json(s): Json<Speech>) -> ApiResult<Value> {
    let c = Config { speech: s, ..Default::default() }.unmasked(&app.cfg.get());
    // A helper is tried by itself.
    let cfg = if c.speech.provider == "helper" { c.speech.helpers.first().map(|h| c.speech.by(h)).ok_or_else(|| ApiError::bad("Which one should be tried?"))? } else { c.speech };
    outcome(app.speech.test(&cfg)).await
}
async fn test_ai(State(app): S, _: Setup, Json(a): Json<Ai>) -> ApiResult<Value> {
    let c = Config { ai: a, ..Default::default() }.unmasked(&app.cfg.get());
    // A backup is tried by itself.
    let cfg = if c.ai.provider == "backup" { c.ai.backups.first().map(|b| c.ai.by(b)).ok_or_else(|| ApiError::bad("Which one should be tried?"))? } else { c.ai };
    outcome(app.ai.test(&cfg)).await
}
async fn test_discord(State(app): S, _: Setup, Json(d): Json<Discord>) -> ApiResult<Value> {
    let mut c = Config::default();
    c.notify.discord = d;
    let c = c.unmasked(&app.cfg.get());
    outcome(app.hub.test_discord(&c.notify.discord)).await
}
#[derive(Deserialize)]
struct ChannelIds {
    ids: Vec<String>,
}
/// Discord allows only a few a second, so this goes on by itself.
async fn remove_old_channels(State(app): S, _: Admin, Json(o): Json<ChannelIds>) -> ApiResult<Value> {
    tokio::spawn(async move {
        match app.hub.remove_old_channels(o.ids).await {
            Ok(n) => tracing::info!("{n} channels of the old Discord bot deleted"),
            Err(e) => tracing::warn!("Deleting old Discord channels stopped: {e:#}"),
        }
    });
    Ok(Json(json!({})))
}
async fn all_channels(State(app): S, _: Admin) -> ApiResult<Value> {
    app.hub.discord_channels().await.map(Json).map_err(|e| ApiError::bad(format!("{e:#}")))
}
async fn delete_channels(State(app): S, _: Admin, Json(o): Json<ChannelIds>) -> ApiResult<Value> {
    tokio::spawn(async move {
        match app.hub.delete_discord_channels(o.ids).await {
            Ok((n, stayed)) => tracing::info!("{n} Discord channels deleted, {stayed} couldn't be"),
            Err(e) => tracing::warn!("Deleting Discord channels stopped: {e:#}"),
        }
    });
    Ok(Json(json!({})))
}
#[derive(Deserialize)]
struct GroupBy {
    by: String,
}
async fn group_channels(State(app): S, _: Admin, Json(g): Json<GroupBy>) -> ApiResult<Value> {
    is_grouping(&g.by)?;
    app.hub.group_discord_by(&g.by)?;
    Ok(Json(json!({})))
}
async fn plan_channels(State(app): S, _: Admin) -> ApiResult<Value> {
    app.hub.discord_plan().await.map(Json).map_err(|e| ApiError::bad(format!("{e:#}")))
}
async fn organize_channels(State(app): S, _: Admin, Json(o): Json<ChannelIds>) -> ApiResult<Value> {
    tokio::spawn(async move {
        match app.hub.organize_discord(o.ids).await {
            Ok(n) => tracing::info!("{n} Discord channels organized"),
            Err(e) => tracing::warn!("Organizing Discord channels stopped: {e:#}"),
        }
    });
    Ok(Json(json!({})))
}
fn are_channel_rules(o: &sm_core::config::ChannelRules) -> Result<(), ApiError> {
    let is_known = matches!(o.pick.as_str(), "all" | "some") && matches!(o.names.as_str(), "label" | "name" | "number") && matches!(o.order.as_str(), "off" | "name" | "number" | "dispatch" | "service");
    if is_known && o.quiet_days <= 365 { Ok(()) } else { Err(ApiError::bad("That isn't a way Discord channels can be organized.")) }
}
fn is_grouping(by: &str) -> Result<(), ApiError> {
    if matches!(by, "area" | "service" | "area_service" | "system") { Ok(()) } else { Err(ApiError::bad("Discord channels are grouped by area, service, area_service or system.")) }
}
async fn discord_info(State(app): S, _: Admin) -> ApiResult<Value> {
    Ok(Json(app.hub.discord_info().await?))
}
async fn test_notify(State(app): S, _: Setup, Json(n): Json<NotifyChannel>) -> ApiResult<Value> {
    let mut c = Config::default();
    c.notify.channels.push(n);
    let c = c.unmasked(&app.cfg.get());
    outcome(app.hub.test_channel(&c.notify.channels[0])).await
}
/// Asks a Trunk Recorder Pro what it is.
async fn test_source(State(_): S, _: Setup, Json(s): Json<TrpSource>) -> ApiResult<Value> {
    outcome(async move {
        let url = format!("{}/api/version", s.url.trim_end_matches('/'));
        let v: Value = client()?.get(&url).send().await.map_err(|_| anyhow::anyhow!("Nothing answered at {}. Check the address, and that the recorder allows connections from other computers.", s.url))?
            .json().await.map_err(|_| anyhow::anyhow!("Something answered, but it isn't Trunk Recorder Pro."))?;
        anyhow::ensure!(v["app"] == "trunk-pro", "Something answered, but it isn't Trunk Recorder Pro.");
        Ok(format!("Found Trunk Recorder Pro {}.", v["version"].as_str().unwrap_or("")))
    }).await
}

pub(crate) fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder().timeout(Duration::from_secs(10)).user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION"))).build()
}

#[derive(Deserialize)]
struct OllamaQuery {
    url: Option<String>,
}
async fn ollama(State(_): S, _: Setup, Query(q): Query<OllamaQuery>) -> ApiResult<Value> {
    let base = q.url.filter(|u| !u.is_empty()).unwrap_or_else(|| "http://127.0.0.1:11434".into());
    let v: Value = async { client()?.get(format!("{}/api/tags", base.trim_end_matches('/'))).send().await?.error_for_status()?.json().await }
        .await.map_err(|_| ApiError::bad(format!("No Ollama answered at {base}.")))?;
    let models: Vec<&str> = v["models"].as_array().into_iter().flatten().filter_map(|m| m["name"].as_str()).collect();
    Ok(Json(json!({ "models": models })))
}

async fn rules(State(app): S, _: Admin) -> ApiResult<Value> {
    let rules = app.db.read_async(|c| {
        let mut q = c.prepare("SELECT id,name,enabled,rule FROM alert_rules ORDER BY name")?;
        let rows = q.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().map(|(id, name, enabled, rule)| {
            let mut v: Value = serde_json::from_str(&rule).unwrap_or_else(|_| json!({}));
            v["id"] = id.into();
            v["name"] = name.into();
            v["enabled"] = enabled.into();
            v
        }).collect::<Vec<_>>())
    }).await?;
    Ok(Json(json!({ "rules": rules })))
}
fn rule_parts(v: &Value) -> Result<(String, bool, String), ApiError> {
    let name = v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or_else(|| ApiError::bad("Give the alert a name."))?;
    if !v["match"].is_object() {
        return Err(ApiError::bad("Choose what the alert is for."));
    }
    Ok((name.into(), v["enabled"].as_bool().unwrap_or(true), v.to_string()))
}
async fn add_rule(State(app): S, _: Admin, Json(v): Json<Value>) -> ApiResult<Value> {
    let (name, enabled, rule) = rule_parts(&v)?;
    let id = app.db.write_async(move |tx| {
        tx.execute("INSERT INTO alert_rules(name,enabled,rule) VALUES(?1,?2,?3)", params![name, enabled, rule])?;
        Ok(tx.last_insert_rowid())
    }).await?;
    app.hub.rules_changed();
    Ok(Json(json!({ "id": id })))
}
async fn set_rule(State(app): S, _: Admin, Path(id): Path<i64>, Json(v): Json<Value>) -> ApiResult<Value> {
    let (name, enabled, rule) = rule_parts(&v)?;
    app.db.write_async(move |tx| Ok(tx.execute("UPDATE alert_rules SET name=?1,enabled=?2,rule=?3 WHERE id=?4", params![name, enabled, rule, id])?)).await?;
    app.hub.rules_changed();
    Ok(Json(json!({ "id": id })))
}
async fn remove_rule(State(app): S, _: Admin, Path(id): Path<i64>) -> ApiResult<Value> {
    app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM alert_rules WHERE id=?1", [id])?)).await?;
    app.hub.rules_changed();
    Ok(Json(json!({})))
}
