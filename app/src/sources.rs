//! Recorders we connect to ourselves: Trunk Recorder Pro, SDRTrunk and watched folders. Follows the settings.

use crate::pipeline::Pipeline;
use sm_core::now_ms;
use sm_ingest::{Arrival, SourceStatus, TalkgroupImport};
use sm_server::{App, Hub, SourceView, Submitted, import};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub fn start(app: App, p: Pipeline) {
    let (calls_tx, calls) = mpsc::channel(64);
    let (tg_tx, tgs) = mpsc::channel(8);
    tokio::spawn(take_calls(p.clone(), calls));
    tokio::spawn(take_talkgroups(app.clone(), tgs));
    tokio::spawn(async move {
        let mut changes = app.cfg.watch();
        let mut running: Vec<JoinHandle<()>> = vec![];
        let mut last = None;
        loop {
            let now = changes.borrow_and_update().ingest.clone();
            if last.as_ref() != Some(&now) {
                running.drain(..).for_each(|h| h.abort());
                p.clear_sources();
                app.air.clear();
                running = connect(&app, &p, &now, &calls_tx, &tg_tx);
                last = Some(now);
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    });
}

fn connect(app: &App, p: &Pipeline, cfg: &sm_core::config::Ingest, calls: &mpsc::Sender<Arrival>, tgs: &mpsc::Sender<TalkgroupImport>) -> Vec<JoinHandle<()>> {
    let trp = cfg.trunk_recorder_pro.iter().filter(|s| s.enabled && !s.url.is_empty()).map(|s| {
        sm_ingest::run_trp(s.clone(), app.air.clone(), calls.clone(), tgs.clone(), reporter(p, s.url.clone(), "trunk_recorder_pro"))
    });
    let sdrtrunk = cfg.sdrtrunk.iter().filter(|s| s.enabled && !s.url.is_empty()).map(|s| {
        sm_ingest::run_sdrtrunk(s.clone(), app.air.clone(), calls.clone(), reporter(p, s.url.clone(), "sdrtrunk"))
    });
    let folders = cfg.folders.iter().filter(|f| f.enabled && !f.path.is_empty()).map(|f| {
        sm_ingest::run_folder(f.clone(), calls.clone(), reporter(p, f.path.clone(), "folder"))
    });
    trp.chain(sdrtrunk).chain(folders).collect()
}

/// Turns a source's reports into what the interface shows.
fn reporter(p: &Pipeline, name: String, kind: &'static str) -> impl Fn(SourceStatus) + Send + 'static {
    let p = p.clone();
    let times: Arc<Mutex<VecDeque<i64>>> = Arc::default();
    move |s| {
        let mut t = times.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = s.last_call_at && t.back() != Some(&at) {
            t.push_back(at);
        }
        while t.front().is_some_and(|at| *at < now_ms() - 3_600_000) {
            t.pop_front();
        }
        p.set_source(SourceView { name: name.clone(), kind: kind.into(), state: s.state.as_str().into(), detail: s.detail, last_call_at: s.last_call_at, calls_hour: t.len() as i64 });
    }
}

async fn take_calls(p: Pipeline, mut calls: mpsc::Receiver<Arrival>) {
    while let Some(Arrival { call, kept }) = calls.recv().await {
        let stored = match p.submit(call).await {
            Ok(Submitted::Stored(_) | Submitted::Duplicate) => true,
            Err(e) => {
                tracing::warn!("A call wasn't stored: {e:#}");
                false
            }
        };
        // Nobody listens any more when the settings changed meanwhile.
        let _ = kept.send(stored);
    }
}

async fn take_talkgroups(app: App, mut tgs: mpsc::Receiver<TalkgroupImport>) {
    while let Some(t) = tgs.recv().await {
        match import::apply(&app.db, t, None).await {
            Ok(n) if n.added + n.updated > 0 => tracing::info!("{} talkgroups added and {} updated from a recorder", n.added, n.updated),
            Ok(_) => {}
            Err(e) => tracing::warn!("Talkgroups from a recorder weren't stored: {e:#}"),
        }
    }
}
