//! Installs, starts, watches and stops the engines.

use crate::catalog::{Build, Catalog, FileRef, catalog, voice_detector};
use crate::process::{Group, end_orphans, spawn, tail, trim};
use crate::{EngineKind, Hardware, detect_hardware, download, extract, recommend};
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sm_core::Bus;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use tokio::process::Child;
use tokio_util::sync::CancellationToken;

/// Large models on a slow disk, and a graphics driver's first-time set-up, take minutes.
const START_LIMIT: Duration = Duration::from_secs(420);
const MAX_WAIT: Duration = Duration::from_secs(300);
/// Running this long counts as healthy again.
const STEADY: Duration = Duration::from_secs(120);
const MAX_LOG_BYTES: u64 = 20_000_000;
const AI_CONTEXT: u32 = 16_384;
/// Speech engines side by side on one computer. More only get in each other's way.
pub const MOST_COPIES: usize = 4;

/// An engine, and which of several.
#[derive(Clone, Copy, PartialEq)]
struct Seat {
    kind: EngineKind,
    copy: usize,
}
impl From<EngineKind> for Seat {
    fn from(kind: EngineKind) -> Self {
        Self { kind, copy: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub kind: EngineKind,
    /// "off" | "installing" | "starting" | "running" | "error"
    pub state: String,
    /// What is happening, or what went wrong and what to do.
    pub detail: String,
    pub model: String,
    pub accel: String,
    pub version: String,
    pub restarts: u32,
    pub pid: Option<u32>,
}

#[derive(Clone)]
pub struct Manager(Arc<Inner>);

struct Inner {
    dir: PathBuf,
    bus: Bus,
    http: reqwest::Client,
    local: reqwest::Client,
    group: Option<Group>,
    speech: [Slot; MOST_COPIES],
    ai: Slot,
    hardware: OnceLock<Hardware>,
    closed: AtomicBool,
    /// One model of the person's own arrives at a time.
    own: tokio::sync::Mutex<()>,
}

struct Slot {
    gate: tokio::sync::Mutex<Lane>,
    status: Mutex<EngineStatus>,
    cancel: Mutex<CancellationToken>,
}

#[derive(Default)]
struct Lane {
    running: Option<Running>,
    failures: u32,
    retry_at: Option<Instant>,
    last_error: String,
    /// Builds that wouldn't start on this computer; not tried again until a restart.
    broken: HashSet<String>,
}

struct Running {
    child: Child,
    url: String,
    want: (String, String),
    since: Instant,
}

/// What a request comes down to on this computer.
struct Target {
    model_id: String,
    model: PathBuf,
    files: Vec<FileRef>,
    builds: Vec<Build>,
    /// A whisper-server the person installed, where no ready-made one exists.
    own_server: Option<PathBuf>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Slot {
    fn new(kind: EngineKind) -> Self {
        Self {
            gate: tokio::sync::Mutex::default(),
            status: Mutex::new(EngineStatus { kind, state: "off".into(), detail: String::new(), model: String::new(), accel: String::new(), version: String::new(), restarts: 0, pid: None }),
            cancel: Mutex::default(),
        }
    }
    fn set(&self, state: &str, detail: impl Into<String>) {
        let mut s = lock(&self.status);
        s.state = state.into();
        s.detail = detail.into();
        if state != "running" {
            s.pid = None;
        }
    }
}

impl Manager {
    pub fn new(data_dir: &Path, bus: Bus) -> Self {
        let local = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap_or_default();
        Self(Arc::new(Inner {
            dir: std::path::absolute(data_dir).unwrap_or_else(|_| data_dir.into()).join("engines"),
            bus, http: download::client(), local, group: Group::new(),
            speech: std::array::from_fn(|_| Slot::new(EngineKind::Speech)), ai: Slot::new(EngineKind::Ai),
            hardware: OnceLock::new(), closed: AtomicBool::new(false), own: Default::default(),
        }))
    }

    fn slot(&self, seat: impl Into<Seat>) -> &Slot {
        let seat = seat.into();
        match seat.kind {
            EngineKind::Speech => &self.0.speech[seat.copy.min(MOST_COPIES - 1)],
            EngineKind::Ai => &self.0.ai,
        }
    }
    fn bin(&self) -> PathBuf {
        self.0.dir.join("bin")
    }
    pub(crate) fn web(&self) -> (&reqwest::Client, &Bus) {
        (&self.0.http, &self.0.bus)
    }
    pub(crate) fn own_gate(&self) -> &tokio::sync::Mutex<()> {
        &self.0.own
    }
    pub(crate) fn models(&self) -> PathBuf {
        self.0.dir.join("models")
    }
    pub fn log_path(&self, kind: EngineKind) -> PathBuf {
        self.log_of(kind.into())
    }
    fn log_of(&self, seat: Seat) -> PathBuf {
        let number = if seat.copy == 0 { String::new() } else { format!("-{}", seat.copy + 1) };
        self.0.dir.join("logs").join(format!("{}{number}.log", seat.kind.as_str()))
    }

    /// This computer, looked at once.
    pub async fn hardware(&self) -> Hardware {
        if let Some(hw) = self.0.hardware.get() {
            return hw.clone();
        }
        let hw = tokio::task::spawn_blocking(detect_hardware).await.unwrap_or_default();
        self.0.hardware.get_or_init(|| hw).clone()
    }

    pub fn status(&self) -> Vec<EngineStatus> {
        EngineKind::ALL.iter().map(|k| lock(&self.slot(*k).status).clone()).collect()
    }

    /// Whether everything for this choice is on disk already.
    pub async fn is_installed(&self, kind: EngineKind, model: &str, accel: &str) -> bool {
        let Ok(target) = self.target(kind, model, accel).await else { return false };
        let engine = target.own_server.is_some() || target.builds.iter().any(|b| self.server(b).is_file());
        engine && target.files.iter().all(|f| download::is_complete(&self.models(), f))
    }

    async fn target(&self, kind: EngineKind, model: &str, accel: &str) -> Result<Target> {
        let hw = self.hardware().await;
        let catalog: Catalog = catalog();
        let suggestion = recommend(&hw);
        let choice = suggestion.choice(kind);
        // Settings can be moved to another computer without the model. Any transcripts are better than none.
        let own = if kind == EngineKind::Speech { self.own_file(model) } else { None };
        let is_gone = own.as_ref().is_some_and(|f| !f.is_file());
        if is_gone {
            tracing::warn!("The speech model {model} isn't on this computer; using the suggested one");
        }
        let model_id = if model.is_empty() || model == "auto" || is_gone {
            choice.map(|c| c.model.clone()).unwrap_or_else(|| if kind == EngineKind::Speech { "base.en".into() } else { "qwen3.5-2b".into() })
        } else {
            model.to_string()
        };
        // A small card may be left to the AI, or be too small: "auto" follows the recommendation.
        let accel = match accel {
            "" | "auto" => choice.map_or("auto", |c| c.accel.as_str()),
            other => other,
        };
        let builds = catalog.builds_for(kind, accel, &hw);
        let own_server = if kind == EngineKind::Speech && (builds.is_empty() || (accel != "cpu" && builds[0].accel == "cpu") || hw.os == "linux") { find_on_path("whisper-server") } else { None };
        if builds.is_empty() && own_server.is_none() {
            bail!(if hw.os == "macos" && kind == EngineKind::Speech {
                "There is no ready-made speech engine for Mac. Run \"brew install whisper-cpp\" and try again, or choose an online speech service."
            } else {
                "There is no ready-made engine for this kind of computer. Choose an online service instead."
            });
        }
        let (model_path, mut files) = match catalog.model(kind, &model_id) {
            Some(m) => (self.models().join(&m.files[0].name), m.files.clone()),
            None if own.as_ref().is_some_and(|f| f.is_file()) => (own.unwrap_or_default(), vec![]),
            // A model file anywhere on this computer.
            None if Path::new(&model_id).is_file() => (PathBuf::from(&model_id), vec![]),
            None => bail!("The model \"{model_id}\" isn't one Scanner Map knows. Pick one from the list in Settings."),
        };
        if kind == EngineKind::Speech {
            files.push(voice_detector());
        }
        Ok(Target { model_id, model: model_path, files, builds, own_server })
    }

    fn server(&self, build: &Build) -> PathBuf {
        let name = match build.kind {
            EngineKind::Speech => "whisper-server",
            EngineKind::Ai => "llama-server",
        };
        self.bin().join(&build.id).join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// Downloads and unpacks whatever is missing. Safe to call again after a failure.
    pub async fn install(&self, kind: EngineKind, model: &str, accel: &str) -> Result<()> {
        let slot = self.slot(kind);
        let cancel = lock(&slot.cancel).clone();
        let mut lane = slot.gate.lock().await;
        // Choosing again by hand gives builds that failed before another chance.
        *lane = Lane { running: lane.running.take(), ..Lane::default() };
        let was_running = lane.running.is_some();
        let work = async {
            let target = self.target(kind, model, accel).await?;
            self.fetch_all(kind, &target, target.builds.first().filter(|_| target.own_server.is_none())).await
        };
        let result = tokio::select! {
            r = work => r,
            () = cancel.cancelled() => Err(anyhow!("Stopped. Start it again to continue where it left off.")),
        };
        match &result {
            Ok(()) => slot.set(if was_running { "running" } else { "off" }, "Installed"),
            Err(e) => slot.set("error", format!("{e:#}")),
        }
        self.0.bus.finished(kind.job(), if result.is_ok() { "Ready" } else { "Not installed" }, result.as_ref().err().map(|e| format!("{e:#}")));
        result
    }

    /// Everything still missing for `target` with `build`, as one progress bar.
    async fn fetch_all(&self, kind: EngineKind, target: &Target, build: Option<&Build>) -> Result<()> {
        let slot = self.slot(kind);
        let staging = self.0.dir.join("downloads");
        let build = build.filter(|b| !self.server(b).is_file());
        let mut jobs: Vec<(PathBuf, &FileRef)> = build.iter().flat_map(|b| &b.files).map(|f| (staging.clone(), f)).collect();
        jobs.extend(target.files.iter().filter(|f| !download::is_complete(&self.models(), f)).map(|f| (self.models(), f)));
        if jobs.is_empty() {
            return Ok(());
        }
        let total: u64 = jobs.iter().map(|(_, f)| f.size_bytes).sum();
        let missing: u64 = jobs.iter().map(|(d, f)| f.size_bytes - download::have(d, f)).sum();
        // Engines take up to three times their download once unpacked.
        let unpacked = build.map_or(0, |b| b.size_bytes * 3);
        download::check_space(&self.0.dir, missing + unpacked)?;
        slot.set("installing", "Downloading");

        let last = Mutex::new((Instant::now(), 0u64));
        let mut finished = 0;
        for (dir, file) in &jobs {
            let what = if *dir == staging { "engine" } else { "model" };
            let report = |bytes: u64| {
                let now = finished + bytes;
                let mut last = lock(&last);
                if last.0.elapsed() < Duration::from_millis(300) && now < total {
                    return;
                }
                *last = (Instant::now(), now);
                let label = format!("Downloading {what}: {} of {}", size(now), size(total));
                slot.set("installing", label.clone());
                self.0.bus.progress(kind.job(), label, Some(now as f32 / total as f32));
            };
            download::fetch(&self.0.http, dir, file, report).await?;
            finished += file.size_bytes;
        }
        if let Some(build) = build {
            self.0.bus.progress(kind.job(), "Unpacking the engine", Some(1.0));
            slot.set("installing", "Unpacking the engine");
            self.unpack(build, &staging).await?;
        }
        Ok(())
    }

    async fn unpack(&self, build: &Build, staging: &Path) -> Result<()> {
        let archives: Vec<PathBuf> = build.files.iter().map(|f| staging.join(&f.name)).collect();
        let (work, done) = (self.bin().join(format!("{}.new", build.id)), self.bin().join(&build.id));
        let server = self.server(build);
        tokio::task::spawn_blocking(move || -> Result<()> {
            let _ = std::fs::remove_dir_all(&work);
            for a in &archives {
                extract::extract(a, &work)?;
            }
            let _ = std::fs::remove_dir_all(&done);
            // A virus scanner may hold a new file for a moment.
            let mut moved = std::fs::rename(&work, &done);
            for _ in 0..20 {
                if moved.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
                moved = std::fs::rename(&work, &done);
            }
            moved.context("couldn't put the engine in place; a virus scanner may be blocking it")?;
            anyhow::ensure!(server.is_file(), "the engine's program is missing after unpacking; a virus scanner may have removed it");
            for a in &archives {
                let _ = std::fs::remove_file(a);
            }
            Ok(())
        }).await?
    }

    /// The engine's address, starting (and if needed installing) it first.
    pub async fn ensure_running(&self, kind: EngineKind, model: &str, accel: &str) -> Result<String> {
        self.ensure(kind.into(), model, accel).await
    }
    /// Another speech engine beside the first, which has to run already: it did the downloading.
    pub async fn ensure_copy(&self, copy: usize, model: &str, accel: &str) -> Result<String> {
        if copy >= MOST_COPIES || !self.is_running(EngineKind::Speech) {
            bail!("the first speech engine isn't running yet");
        }
        self.ensure(Seat { kind: EngineKind::Speech, copy }, model, accel).await
    }
    pub fn is_running(&self, kind: EngineKind) -> bool {
        lock(&self.slot(kind).status).state == "running"
    }

    async fn ensure(&self, seat: Seat, model: &str, accel: &str) -> Result<String> {
        let kind = seat.kind;
        let slot = self.slot(seat);
        let cancel = lock(&slot.cancel).clone();
        let want = (model.to_string(), accel.to_string());
        let mut lane = slot.gate.lock().await;
        if self.0.closed.load(Ordering::Relaxed) || cancel.is_cancelled() {
            bail!("the engine is being stopped");
        }
        if let Some(run) = &mut lane.running {
            let alive = matches!(run.child.try_wait(), Ok(None));
            if alive && run.want == want {
                trim(&self.log_of(seat), MAX_LOG_BYTES);
                return Ok(run.url.clone());
            }
            let (since, same) = (run.since, run.want == want);
            if let Some(mut old) = lane.running.take() {
                let _ = old.child.kill().await;
            }
            if !alive {
                lock(&slot.status).restarts += 1;
                let end = last_line(&tail(&self.log_of(seat), 4000));
                tracing::warn!("the {} engine stopped by itself: {end}", kind.as_str());
                if since.elapsed() < STEADY {
                    note_failure(&mut lane, format!("it stopped by itself ({end})"));
                } else {
                    lane.failures = 0;
                }
            }
            if !same {
                *lane = Lane::default();
            }
        }
        if let Some(at) = lane.retry_at
            && let Some(wait) = at.checked_duration_since(Instant::now())
        {
            bail!("The {} engine isn't working: {}. Trying again in {} seconds.", kind.as_str(), lane.last_error, wait.as_secs() + 1);
        }

        let result = tokio::select! {
            r = self.start(seat, &want, &mut lane.broken) => r,
            () = cancel.cancelled() => Err(anyhow!("the engine is being stopped")),
        };
        match result {
            Ok(run) => {
                let url = run.url.clone();
                lane.running = Some(run);
                lane.retry_at = None;
                Ok(url)
            }
            Err(e) => {
                let text = format!("{e:#}");
                slot.set(if cancel.is_cancelled() { "off" } else { "error" }, text.clone());
                note_failure(&mut lane, text);
                Err(e)
            }
        }
    }

    async fn start(&self, seat: Seat, want: &(String, String), broken: &mut HashSet<String>) -> Result<Running> {
        let kind = seat.kind;
        let mut target = self.target(kind, &want.0, &want.1).await?;
        if seat.copy > 0 {
            // The same as the first. One on the processor beside one on the graphics card would only be in the way.
            let first = lock(&self.slot(kind).status).accel.clone();
            target.builds.retain(|b| b.accel == first);
        }
        let slot = self.slot(seat);
        let bin = self.bin();
        tokio::task::spawn_blocking(move || end_orphans(&bin)).await?;
        let mut trouble = None;
        if let Some(server) = &target.own_server {
            self.fetch_missing(kind, &target, None).await?;
            match self.launch(seat, server, &target, "auto").await {
                Ok(run) => return Ok(self.started(seat, run, want, &target, "own", "installed on this computer", None)),
                Err(e) => trouble = Some(e),
            }
        }
        for build in &target.builds {
            if broken.contains(&build.id) {
                continue;
            }
            self.fetch_missing(kind, &target, Some(build)).await?;
            let mut attempt = self.launch(seat, &self.server(build), &target, &build.accel).await;
            // One more try before giving up on the graphics card: another program may have been using it.
            if attempt.is_err() && build.accel != "cpu" {
                tokio::time::sleep(Duration::from_secs(2)).await;
                attempt = self.launch(seat, &self.server(build), &target, &build.accel).await;
            }
            match attempt {
                Ok(run) => {
                    self.remove_old_versions(build);
                    return Ok(self.started(seat, run, want, &target, &build.accel, &build.version, trouble.as_ref()));
                }
                Err(e) => {
                    tracing::warn!("{} didn't work here: {e:#}", build.id);
                    slot.set("starting", format!("The {} version didn't start, trying another", build.accel));
                    if build.accel != "cpu" {
                        broken.insert(build.id.clone());
                    }
                    trouble = Some(e);
                }
            }
        }
        Err(trouble.unwrap_or_else(|| anyhow!("no version of the engine starts on this computer")))
    }

    async fn fetch_missing(&self, kind: EngineKind, target: &Target, build: Option<&Build>) -> Result<()> {
        let complete = build.is_none_or(|b| self.server(b).is_file()) && target.files.iter().all(|f| download::is_complete(&self.models(), f));
        if complete {
            return Ok(());
        }
        let result = self.fetch_all(kind, target, build).await;
        self.0.bus.finished(kind.job(), if result.is_ok() { "Ready" } else { "Not installed" }, result.as_ref().err().map(|e| format!("{e:#}")));
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn started(&self, seat: Seat, (child, url): (Child, String), want: &(String, String), target: &Target, accel: &str, version: &str, trouble: Option<&anyhow::Error>) -> Running {
        let slot = self.slot(seat);
        let place = match accel {
            "cpu" => "Running on the processor",
            "own" => "Running your own whisper-server",
            _ => "Running on the graphics card",
        };
        let detail = trouble.map_or_else(|| place.to_string(), |e| if accel == "cpu" { format!("{place}, because the graphics card version didn't start. The log has the reason: {}", self.log_of(seat).display()) } else { tracing::info!("used another version of the engine because: {e:#}"); place.to_string() });
        slot.set("running", detail);
        let mut s = lock(&slot.status);
        (s.model, s.accel, s.version, s.pid) = (target.model_id.clone(), accel.into(), version.into(), child.id());
        Running { child, url, want: want.clone(), since: Instant::now() }
    }

    /// Starts one program and waits until it answers.
    async fn launch(&self, seat: Seat, server: &Path, target: &Target, accel: &str) -> Result<(Child, String)> {
        let kind = seat.kind;
        let slot = self.slot(seat);
        slot.set("starting", "Loading the model");
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let cores = self.hardware().await.cpu.cores;
        let mut args = arguments(kind, target, &self.models(), accel, port, cores);
        if kind == EngineKind::Ai && matches!(accel, "cuda" | "vulkan") {
            let card = self.hardware().await.gpus.first().map(|g| g.name.clone()).unwrap_or_default();
            let device = pick_device(&list_devices(server).await, &card).context("the engine can't use the graphics card")?;
            args.extend(["-dev".into(), device]);
        }
        let log = self.log_of(seat);
        let group = self.0.group.as_ref().context("Windows refused to create a process group")?;
        let mut child = spawn(server, &args, &log, group, &[])?;
        let url = format!("http://127.0.0.1:{port}");
        let started = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if let Some(status) = child.try_wait()? {
                bail!("the engine stopped while starting ({status}): {}", last_line(&tail(&log, 4000)));
            }
            if self.0.local.get(format!("{url}/health")).send().await.is_ok_and(|r| r.status().is_success()) {
                break;
            }
            if started.elapsed() > START_LIMIT {
                let _ = child.kill().await;
                bail!("the engine didn't answer within {} minutes", START_LIMIT.as_secs() / 60);
            }
        }
        if kind == EngineKind::Speech && accel == "cuda" && !tail(&log, MAX_LOG_BYTES).contains("CUDA0") {
            let _ = child.kill().await;
            bail!("the engine started but couldn't use the graphics card");
        }
        if accel != "cpu" {
            crate::process::release_memory(&child);
        }
        tracing::info!("{} engine ready in {:.1} s ({accel})", kind.as_str(), started.elapsed().as_secs_f32());
        Ok((child, url))
    }

    /// Earlier releases of the same engine, after the new one has proved itself.
    fn remove_old_versions(&self, build: &Build) {
        let engine = build.id.split('-').next().unwrap_or_default().to_string();
        let current = format!("{engine}-{}", build.version);
        for e in std::fs::read_dir(self.bin()).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(&format!("{engine}-")) && !name.starts_with(&current) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }

    /// Ends it now; the next use starts it afresh. For an engine that no longer answers.
    pub async fn restart(&self, kind: EngineKind) {
        self.stop_one(kind.into()).await;
        lock(&self.slot(kind).status).restarts += 1;
    }
    pub async fn restart_copy(&self, copy: usize) {
        self.stop_one(Seat { kind: EngineKind::Speech, copy }).await;
    }

    pub async fn stop(&self, kind: EngineKind) {
        self.stop_one(kind.into()).await;
        if kind == EngineKind::Speech {
            self.keep_copies(1).await;
        }
    }
    /// Ends the speech engines beyond this many.
    pub async fn keep_copies(&self, copies: usize) {
        for copy in copies.max(1)..MOST_COPIES {
            self.stop_one(Seat { kind: EngineKind::Speech, copy }).await;
        }
    }

    async fn stop_one(&self, seat: Seat) {
        let slot = self.slot(seat);
        // Interrupts a download or a start in progress, which hold the gate.
        std::mem::take(&mut *lock(&slot.cancel)).cancel();
        let mut lane = slot.gate.lock().await;
        if let Some(mut run) = lane.running.take() {
            let _ = run.child.kill().await;
        }
        *lane = Lane::default();
        slot.set("off", "");
    }

    /// For shutting down: nothing starts again afterwards.
    pub async fn stop_all(&self) {
        self.0.closed.store(true, Ordering::Relaxed);
        tokio::join!(self.stop(EngineKind::Speech), self.stop(EngineKind::Ai));
    }
}

fn note_failure(lane: &mut Lane, why: String) {
    lane.failures += 1;
    let wait = Duration::from_secs(1 << lane.failures.min(9)).min(MAX_WAIT);
    lane.retry_at = Some(Instant::now() + wait);
    lane.last_error = first_line(&why);
}

fn arguments(kind: EngineKind, target: &Target, models: &Path, accel: &str, port: u16, cores: usize) -> Vec<String> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let threads = if accel == "cpu" { cores.clamp(1, 8) } else { cores.clamp(1, 4) };
    let mut args = vec!["-m".into(), path(&target.model), "--host".into(), "127.0.0.1".into(), "--port".into(), port.to_string(), "-t".into(), threads.to_string()];
    match kind {
        EngineKind::Speech => {
            // -sns: no "[music]". Each request stands alone by default; "-mc 0" would also drop the vocabulary hint.
            args.extend(["-sns", "--vad", "-vt", "0.35", "-vp", "200", "-vm"].map(String::from));
            args.push(path(&models.join(voice_detector().name)));
            if accel == "cpu" {
                args.push("-ng".into());
            }
        }
        EngineKind::Ai => {
            args.extend(["-c".into(), AI_CONTEXT.to_string()]);
            args.extend(["-np", "1", "--no-webui", "--jinja", "--reasoning", "off", "--cache-ram", "1024", "--offline"].map(String::from));
            if accel == "cpu" {
                args.extend(["-dev", "none", "-ngl", "0"].map(String::from));
            }
        }
    }
    args
}

/// What `llama-server --list-devices` prints; empty when it can't run.
async fn list_devices(server: &Path) -> String {
    let mut command = tokio::process::Command::new(server);
    command.arg("--list-devices").stdin(std::process::Stdio::null()).kill_on_drop(true);
    if let Some(folder) = server.parent() {
        command.current_dir(folder);
        #[cfg(target_os = "linux")]
        command.env("LD_LIBRARY_PATH", folder);
    }
    #[cfg(windows)]
    command.creation_flags(crate::process::CREATE_NO_WINDOW);
    match tokio::time::timeout(Duration::from_secs(60), command.output()).await {
        Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
        _ => String::new(),
    }
}

/// The graphics card to use, from lines like "  Vulkan1: NVIDIA GeForce RTX 5090 (32187 MiB, 31419 MiB free)".
/// Graphics built into a processor are often listed first and claim half the computer's memory.
fn pick_device(listed: &str, card: &str) -> Option<String> {
    let devices = listed.lines().filter_map(|l| {
        let (id, rest) = l.trim().split_once(": ")?;
        let (name, memory) = rest.rsplit_once(" (")?;
        let memory: u64 = memory.split(' ').next()?.parse().ok()?;
        (id.starts_with("CUDA") || id.starts_with("Vulkan")).then_some((id, name, memory))
    });
    let built_in = |name: &str| ["UHD", "HD Graphics", "Iris", "Radeon(TM) Graphics", "Radeon Graphics", "llvmpipe"].iter().any(|w| name.contains(w));
    devices.max_by_key(|(_, name, memory)| (!card.is_empty() && name.contains(card), !built_in(name), *memory)).map(|(id, ..)| id.to_string())
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::var_os("PATH").unwrap_or_default();
    // Services on a Mac don't get Homebrew's folder in their PATH.
    std::env::split_paths(&path).chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]).map(|d| d.join(&file)).find(|p| p.is_absolute() && p.is_file())
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().chars().take(300).collect()
}
fn last_line(text: &str) -> String {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no message").chars().take(300).collect()
}
fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{} MB", bytes / 1_000_000) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn plain_answers_for_bad_choices() {
        let dir = tempfile::tempdir().unwrap();
        let m = Manager::new(dir.path(), Bus::default());
        let e = m.ensure_running(EngineKind::Speech, "nonsense", "cpu").await.unwrap_err().to_string();
        // A Mac without Homebrew's whisper-cpp has no speech engine to try the model with.
        let no_engine = cfg!(target_os = "macos") && e.contains("brew install whisper-cpp");
        assert!(no_engine || e.contains("isn't one Scanner Map knows"), "{e}");
        assert_eq!(m.status()[0].state, "error");
        let again = m.ensure_running(EngineKind::Speech, "nonsense", "cpu").await.unwrap_err().to_string();
        assert!(again.contains("Trying again in"), "{again}");
        assert!(!m.is_installed(EngineKind::Ai, "", "auto").await);
        m.stop_all().await;
        assert!(m.ensure_running(EngineKind::Speech, "", "cpu").await.is_err());
        assert_eq!(m.status()[0].state, "off");
    }

    #[test]
    fn picks_the_real_graphics_card() {
        let both = "Available devices:\n  Vulkan0: Intel(R) UHD Graphics 770 (16266 MiB, 15498 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 3050 (8187 MiB, 7419 MiB free)\n";
        assert_eq!(pick_device(both, "GeForce RTX 3050").as_deref(), Some("Vulkan1"));
        assert_eq!(pick_device(both, "AMD graphics").as_deref(), Some("Vulkan1"));
        assert_eq!(pick_device("Available devices:\n  (none)\n", "GeForce"), None);
    }

    #[test]
    fn waits_longer_each_time() {
        let mut lane = Lane::default();
        let mut waits = vec![];
        for _ in 0..12 {
            note_failure(&mut lane, "x".into());
            waits.push(lane.retry_at.unwrap().duration_since(Instant::now()).as_secs_f32().round() as u64);
        }
        assert!(waits[..4] == [2, 4, 8, 16] && waits[11] == 300, "{waits:?}");
    }
}
