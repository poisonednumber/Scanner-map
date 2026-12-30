//! The programs that record: finding one on this computer, trying a connection, and telling when a newer version is out.

use crate::auth::Setup;
use crate::settings::{client, outcome};
use crate::{ApiResult, App, S};
use anyhow::{Result, anyhow, ensure};
use axum::extract::State;
use axum::{Json, Router, routing::{get, post}};
use reqwest::StatusCode;
use semver::Version;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::air::{Level, RecorderHealth};
use sm_core::config::TrpSource;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::problems::{Problem, UPDATE};

struct Program {
    kind: &'static str,
    name: &'static str,
    repo: &'static str,
    page: &'static str,
}
const PROGRAMS: [Program; 2] = [
    Program { kind: "trunk_recorder_pro", name: "Trunk Recorder Pro", repo: "TrunkRecorder/trunk-recorder-pro", page: "https://github.com/TrunkRecorder/trunk-recorder-pro/releases/latest" },
    Program { kind: "sdrtrunk", name: "SDRTrunk", repo: "DSheirer/sdrtrunk", page: "https://github.com/DSheirer/sdrtrunk/releases/latest" },
];
/// Where they usually are.
const PORTS: [u16; 9] = [8080, 8081, 8082, 8083, 8084, 8085, 3000, 8443, 8000];
const LOOK_WITHIN: Duration = Duration::from_millis(1500);
const ASK_EVERY: Duration = Duration::from_secs(24 * 3600);
/// A recorder needs a moment to connect after a start; and what is added later should not wait for a day.
const LOOK_EVERY: Duration = Duration::from_secs(600);

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/test/source", post(test)).route("/api/sources/found", get(found))
}

#[derive(Deserialize)]
struct Asked {
    #[serde(default)]
    kind: String,
    #[serde(flatten)]
    source: TrpSource,
}
/// Asks a recorder what it is, and whether the token lets us in.
async fn test(State(app): S, _: Setup, Json(mut a): Json<Asked>) -> ApiResult<Value> {
    // From the list of connections the token comes back hidden.
    if a.source.token == sm_core::config::SECRET_MASK {
        let c = app.cfg.get();
        a.source.token = c.ingest.trunk_recorder_pro.iter().chain(&c.ingest.sdrtrunk).find(|s| s.url == a.source.url).map(|s| s.token.clone()).unwrap_or_default();
    }
    outcome(async move { if a.kind == "sdrtrunk" { sm_ingest::try_sdrtrunk(&a.source).await } else { try_trp(&a.source).await } }).await
}

async fn ask(base: &str, path: &str, token: &str) -> Result<reqwest::Response, reqwest::Error> {
    let mut r = client()?.get(format!("{}{path}", base.trim().trim_end_matches('/')));
    if !token.trim().is_empty() {
        r = r.bearer_auth(token.trim());
    }
    r.send().await
}
fn nobody(url: &str) -> anyhow::Error {
    anyhow!("Nothing answered at {url}. Check the address, and that the recorder allows connections from other computers.")
}

async fn try_trp(s: &TrpSource) -> Result<String> {
    let other = || anyhow!("Something answered, but it isn't Trunk Recorder Pro.");
    let v: Value = ask(&s.url, "/api/version", &s.token).await.map_err(|_| nobody(&s.url))?.json().await.map_err(|_| other())?;
    ensure!(v["app"] == "trunk-pro", other());
    Ok(format!("Found Trunk Recorder Pro {}.", v["version"].as_str().unwrap_or("")))
}

/// Recorders running on this computer, so nobody has to know an address.
async fn found(State(app): S, _: Setup) -> ApiResult<Value> {
    let http = reqwest::Client::builder().timeout(LOOK_WITHIN).redirect(reqwest::redirect::Policy::none()).build().map_err(anyhow::Error::from)?;
    let ours = app.cfg.get().web.port;
    let tries = PORTS.into_iter().filter(|p| *p != ours).map(|port| {
        let http = http.clone();
        async move {
            let url = format!("http://127.0.0.1:{port}");
            let get = async |path: &str| http.get(format!("{url}{path}")).send().await.ok();
            let r = get("/api/version").await?;
            if r.json::<Value>().await.is_ok_and(|v| v["app"] == "trunk-pro") {
                return Some(json!({ "kind": "trunk_recorder_pro", "url": url }));
            }
            // It lets nobody in without a token, but says so in its own way.
            let r = get("/api/v1/system").await.filter(|r| matches!(r.status(), StatusCode::OK | StatusCode::UNAUTHORIZED))?;
            let is = r.headers().get("content-type").and_then(|t| t.to_str().ok()).is_some_and(|t| t.contains("json"));
            is.then(|| json!({ "kind": "sdrtrunk", "url": url }))
        }
    });
    let list: Vec<Value> = futures_util::future::join_all(tries).await.into_iter().flatten().collect();
    Ok(Json(json!({ "found": list })))
}

/// The newest versions, by program.
#[derive(Default)]
pub struct Newest(Mutex<BTreeMap<&'static str, String>>);

fn version(text: &str) -> Option<Version> {
    Version::parse(text.trim().trim_start_matches('v')).ok()
}

/// What the recorders themselves say is broken, and which could be newer.
pub(crate) fn problems(newest: &Newest, all: &[(String, RecorderHealth)]) -> Vec<Problem> {
    let newest = newest.0.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = vec![];
    for (name, h) in all {
        for t in h.troubles.iter().filter(|t| t.level == Level::Error) {
            out.push(Problem::new(format!("recorder-{name}-{}", t.key), "error", t.text.clone(), &t.fix, "/settings/health"));
        }
        let Some(p) = PROGRAMS.iter().find(|p| p.kind == h.program) else { continue };
        let Some(latest) = newest.get(p.kind) else { continue };
        if version(latest).zip(version(&h.version)).is_some_and(|(new, has)| new > has) {
            out.push(Problem::new(format!("{UPDATE}{name}-{latest}"), "warn", format!("{} {latest} is out. The recorder at {name} has {}.", p.name, h.version), "Update it when it suits you: calls are missed while it restarts.", p.page));
        }
    }
    out
}

/// Asks GitHub once a day, only about programs that are connected.
pub fn start(app: App) {
    tokio::spawn(async move {
        let mut asked: BTreeMap<&'static str, tokio::time::Instant> = BTreeMap::new();
        loop {
            tokio::time::sleep(if asked.is_empty() { Duration::from_secs(60) } else { LOOK_EVERY }).await;
            if !app.cfg.get().updates.check || app.demo {
                continue;
            }
            let here = app.air.health();
            for p in PROGRAMS.iter().filter(|p| here.iter().any(|(_, h)| h.program == p.kind)) {
                if asked.get(p.kind).is_some_and(|at| at.elapsed() < ASK_EVERY) {
                    continue;
                }
                asked.insert(p.kind, tokio::time::Instant::now());
                match latest(p.repo).await {
                    Ok(v) => { app.recorders.0.lock().unwrap_or_else(PoisonError::into_inner).insert(p.kind, v); }
                    Err(e) => tracing::info!("Couldn't ask for the newest {}: {e:#}", p.name),
                }
            }
        }
    });
}
/// Test versions are never the "latest" on GitHub.
async fn latest(repo: &str) -> Result<String> {
    let v: Value = client()?.get(format!("https://api.github.com/repos/{repo}/releases/latest")).header("accept", "application/vnd.github+json").send().await?.error_for_status()?.json().await?;
    let tag = v["tag_name"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    ensure!(version(&tag).is_some(), "it has no version number");
    Ok(tag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::air::Trouble;

    #[test]
    fn tells_of_newer_versions_and_real_faults_only() {
        let newest = Newest::default();
        newest.0.lock().unwrap().extend([("trunk_recorder_pro", "0.9.1".to_string()), ("sdrtrunk", "1.1.0".to_string())]);
        let has = |program: &str, version: &str, level| RecorderHealth { program: program.into(), version: version.into(), troubles: vec![Trouble { key: "x".into(), level, text: "Broken".into(), fix: String::new() }], ..Default::default() };
        let told = |h| problems(&newest, &[("http://pc:1".into(), h)]).into_iter().map(|p| p.text).collect::<Vec<_>>();
        assert_eq!(told(has("trunk_recorder_pro", "0.9.0", Level::Warn)), ["Trunk Recorder Pro 0.9.1 is out. The recorder at http://pc:1 has 0.9.0."]);
        assert_eq!(told(has("trunk_recorder_pro", "0.9.1", Level::Error)), ["Broken"]);
        assert!(told(has("sdrtrunk", "2.0.0-nightly", Level::Info)).is_empty(), "a test version of the next one");
        assert!(told(has("sdrtrunk", "development", Level::Info)).is_empty());
    }
}
