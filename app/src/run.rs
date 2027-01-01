//! Puts everything together and runs it until it's told to stop.

use crate::pipeline::{Parts, Pipeline};
use crate::{Options, console, demo, launcher, logging, sources, upkeep};
use anyhow::{Context, Result};
use sm_core::{Bus, now_ms};
use sm_server::{App, AppInner, update};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub async fn run(o: Options) -> Result<()> {
    sm_discord::choose_encryption(); // before a recorder is connected to, or Discord
    std::fs::create_dir_all(&o.data).with_context(|| format!("can't create {}", o.data.display()))?;
    let logs = logging::start(&o.data)?;
    update::tidy(&o.data);
    let restarting = match serve(&o, logs).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("{e:#}");
            console::finish();
            // Trying again won't free a port or repair a file, but a new version that fails must look like a crash.
            std::process::exit(if update::pending_file(&o.data).exists() { 1 } else { launcher::GIVE_UP });
        }
    };
    console::finish();
    if restarting {
        std::process::exit(launcher::RESTART);
    }
    Ok(())
}

async fn serve(o: &Options, logs: sm_server::LogStore) -> Result<bool> {
    let _only = lock(&o.data)?;
    if let Some(before) = sm_server::moving::finish(&o.data).context("the backup couldn't be put in place")? {
        tracing::info!("The backup is in place. What was here before is in {}", before.display());
    }
    let (cfg, db) = crate::open(&o.data)?;
    let port = o.port.unwrap_or(cfg.get().web.port);
    if port != cfg.get().web.port {
        cfg.update(|c| c.web.port = port)?;
    }
    if o.demo {
        demo::settings(&cfg)?;
    }
    let bus = Bus::default();
    let engines = sm_engine::Manager::new(&o.data, bus.clone());
    let remote = sm_engine::Remote::new(cfg.clone(), bus.clone(), port);
    let speech = sm_speech::Speech::new(cfg.clone(), engines.clone());
    let ai = sm_ai::Ai::new(cfg.clone(), engines.clone(), bus.clone());
    let geo = sm_geo::Geo::open(&o.data, cfg.clone(), db.clone(), bus.clone())?;
    let judge: Arc<dyn sm_cad::Judge> = Arc::new(AiJudge(ai.clone()));
    let cad = sm_cad::Cad::new(db.clone(), bus.clone(), cfg.clone(), Some(judge));
    let pipeline = Pipeline::new(Parts { cfg: cfg.clone(), db: db.clone(), bus: bus.clone(), speech: speech.clone(), ai: ai.clone(), geo: geo.clone(), cad: cad.clone() })?;

    let restart = CancellationToken::new();
    let app = App(Arc::new(AppInner {
        cfg: cfg.clone(), db: db.clone(), bus, engines: engines.clone(), remote: remote.clone(), speech, ai, geo, cad, hub: Arc::new(pipeline.clone()), logs,
        updates: update::Updater::new()?, started_at: now_ms(), demo: o.demo, setup_code: setup_code(&o.data)?, restart: restart.clone(),
        push: sm_server::push::Keys::open(&o.data)?, clips: (sm_server::clip::Key::open(&o.data)?, Default::default()), problems: Default::default(), air: Default::default(), on_air: Default::default(), recorders: Default::default(), checkup: Default::default(), moving: Default::default(), training: Default::default(), throttle: Default::default(), summary: Default::default(),
    }));

    let stop = CancellationToken::new();
    let unfinished = pipeline.unfinished().await?;
    let mut server = tokio::spawn(sm_server::serve(app.clone(), stop.clone()));
    // A port in use shows at once; anything after that is up and running.
    if let Ok(r) = tokio::time::timeout(Duration::from_millis(400), &mut server).await {
        return r?.map(|()| false);
    }
    if !unfinished.is_empty() {
        tracing::info!("Finishing {} calls from before", unfinished.len());
        pipeline.resume(unfinished);
    }
    remote.start(restart.clone());
    sources::start(app.clone(), pipeline.clone());
    upkeep::start(app.clone(), pipeline.clone());
    pipeline.discord.start(Arc::new(pipeline.clone()));
    let discord = pipeline.discord.clone();
    sm_server::push::start(app.clone())?;
    sm_server::problems::start(app.clone());
    sm_server::air::start(app.clone());
    sm_server::recorders::start(app.clone());
    if o.demo {
        tokio::spawn(demo::play(app.clone(), pipeline));
    }
    greet(&app, port, o).await?;
    let data = o.data.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(20)).await;
        update::confirm(&data);
    });

    let restarting = tokio::select! {
        () = restart.cancelled() => true,
        () = launcher::stop_signal() => false,
        () = lifeline_cut() => false,
        r = &mut server => { r??; false }
    };
    tracing::info!("{}", if restarting { "Restarting" } else { "Stopping" });
    restart.cancel(); // closes open web sockets
    discord.stop().await;
    stop.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(6), &mut server).await;
    let _ = tokio::time::timeout(Duration::from_secs(10), engines.stop_all()).await;
    Ok(restarting)
}

/// Two copies on one folder would fight over calls.
pub fn lock(data: &Path) -> Result<std::fs::File> {
    let f = std::fs::File::options().create(true).truncate(false).write(true).open(data.join("running.lock"))?;
    f.try_lock().map_err(|_| anyhow::anyhow!("Scanner Map is already running with this data folder ({})", data.display()))?;
    Ok(f)
}

/// The launcher holds the other end of our standard input; it closes when the launcher is gone.
/// Started by hand, without a launcher, there's a terminal instead, and that says nothing.
async fn lifeline_cut() {
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return std::future::pending().await;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    // A plain thread: a blocked read would otherwise hold up the runtime's shutdown.
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        let _ = tx.send(());
    });
    let _ = rx.await;
}

/// Kept in a file until there's an admin, for when no window shows it, as with a service.
const SETUP_CODE: &str = "setup-code.txt";
fn setup_code(data: &Path) -> Result<String> {
    let file = data.join(SETUP_CODE);
    if let Some(code) = std::fs::read_to_string(&file).ok().map(|c| c.trim().to_string()).filter(|c| c.len() >= 8) {
        return Ok(code);
    }
    // Without characters that look alike.
    const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let code: String = (0..8).map(|_| char::from(LETTERS[rand::random_range(0..LETTERS.len())])).collect();
    std::fs::write(&file, &code)?;
    #[cfg(unix)]
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(code)
}

async fn greet(app: &App, port: u16, o: &Options) -> Result<()> {
    let here = format!("http://localhost:{port}");
    tracing::info!("Scanner Map {} is ready at {here}", env!("CARGO_PKG_VERSION"));
    if let Some(ip) = sm_server::status::lan_address() {
        tracing::info!("From other devices at home: http://{ip}:{port}");
    }
    let new: bool = app.db.read_async(|c| Ok(c.query_row("SELECT NOT EXISTS(SELECT 1 FROM users WHERE role='admin')", [], |r| r.get(0))?)).await?;
    if new {
        // Straight to the console: a log file or the health page shouldn't hold it.
        console::say(&format!("\n  Setup code: {}\n  The page that opens has it filled in; on another device, type it there.\n", app.setup_code));
    } else if let Err(e) = std::fs::remove_file(o.data.join(SETUP_CODE)) && e.kind() != std::io::ErrorKind::NotFound {
        tracing::warn!("Couldn't delete the used setup code: {e}");
    }
    // Without a window nobody can read the code, so then the page that has it matters most.
    if o.open_browser && (new || std::io::IsTerminal::is_terminal(&std::io::stderr())) {
        // After the #, so it never reaches a log.
        open(&if new { format!("{here}/#setup={}", app.setup_code) } else { here });
    }
    Ok(())
}
fn open(url: &str) {
    let (program, args): (&str, &[&str]) = if cfg!(windows) { ("rundll32", &["url.dll,FileProtocolHandler"]) } else if cfg!(target_os = "macos") { ("open", &[]) } else { ("xdg-open", &[]) };
    let _ = std::process::Command::new(program).args(args).arg(url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
}

/// Lets the board ask the AI when two incidents might be the same.
struct AiJudge(sm_ai::Ai);
#[async_trait::async_trait]
impl sm_cad::Judge for AiJudge {
    fn is_ready(&self) -> bool {
        self.0.is_ready()
    }
    async fn note(&self, incident: &str) -> Result<Option<String>> {
        self.0.incident_note(incident).await
    }
    async fn is_over(&self, incident: &str) -> Result<Option<(i64, String)>> {
        self.0.incident_over(incident).await
    }
    async fn same_event(&self, a: &str, b: &str) -> Result<bool> {
        self.0.same_event(a, b).await
    }
    async fn same_incident(&self, call: &str, candidates: &[String]) -> Result<Option<usize>> {
        let list: Vec<String> = candidates.iter().enumerate().map(|(i, c)| format!("{}. {c}", i + 1)).collect();
        let schema = serde_json::json!({ "type": "object", "properties": { "same": { "type": "integer", "minimum": 0, "maximum": candidates.len() } }, "required": ["same"], "additionalProperties": false });
        let system = "You match radio calls to open incidents for a dispatch board. Answer with the number of the incident the call belongs to, \
            or 0 when it is a different event or you aren't sure. Same kind of event at the same place, or the same units continuing it, is a match. A similar type at another place is not.";
        let v = self.0.json(system, &format!("Call:\n{call}\n\nOpen incidents:\n{}", list.join("\n")), schema, sm_ai::Prio::Normal).await?;
        Ok(v["same"].as_u64().and_then(|n| (n as usize).checked_sub(1)).filter(|i| *i < candidates.len()))
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn secure_web_sockets_fail_politely_instead_of_panicking() {
        if std::env::var_os("SM_NO_CHOICE").is_none() {
            sm_discord::choose_encryption();
        }
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap();
        tokio::spawn(async move { drop(l.accept().await) });
        assert!(tokio_tungstenite::connect_async(format!("wss://{at}/")).await.is_err());
    }
}
