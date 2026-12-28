//! The only place that touches the engine manager: the address of our own model server.

use crate::client::Busy;
use anyhow::{Context, Result};
use sm_engine::{EngineKind, Manager};
use std::time::Duration;

/// Starts the engine if needed. Waits only so long: a first start may include a download, and that goes on by itself.
pub async fn url(engines: &Manager, model: &str, accel: &str, wait: Duration) -> Result<String> {
    let (engines, model, accel) = (engines.clone(), model.to_string(), accel.to_string());
    let start = tokio::spawn(async move { engines.ensure_running(EngineKind::Ai, &model, &accel).await });
    match tokio::time::timeout(wait, start).await {
        Ok(done) => done.context("starting the AI engine was interrupted")?.map_err(|e| anyhow::Error::new(Busy { wait: None, hung: false }).context(format!("the AI engine didn't start: {e:#}"))),
        Err(_) => Err(anyhow::Error::new(Busy { wait: Some(Duration::from_secs(10)), hung: false }).context("the AI engine is still starting")),
    }
}
