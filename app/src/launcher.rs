//! The process people start. It keeps the real one running, restarts it when asked or after a crash,
//! and goes back to the previous version when an update doesn't work.
//!
//! The worker's standard input is a lifeline: when it closes, for whatever reason, the worker stops.

use crate::{Options, console::say};
use anyhow::{Context, Result, bail};
use sm_server::update;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The worker ends with this when it wants to be started again.
pub const RESTART: i32 = 75;
/// It ends with this when trying again can't help, such as a port in use.
pub const GIVE_UP: i32 = 76;
/// A new version gets this long to prove itself.
const PROVE_WITHIN: Duration = Duration::from_secs(15 * 60);
const QUICK_CRASH: Duration = Duration::from_secs(60);

static STOPPING: AtomicBool = AtomicBool::new(false);

pub fn run(o: &Options) -> Result<()> {
    // Resolved once: after an update this name holds the new version.
    let exe = std::env::current_exe()?;
    let signals = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
    signals.spawn(async {
        stop_signal().await;
        STOPPING.store(true, Ordering::SeqCst);
    });
    let mut crashes = 0;
    let mut first = true;
    loop {
        let started = Instant::now();
        // Only the worker that starts after an update is on trial, not the one that installed it, which has run for days.
        let trial = update::Trial::now(&o.data);
        let code = work(&exe, o, first && o.open_browser, trial.as_ref())?;
        first = false;
        if STOPPING.load(Ordering::SeqCst) || code == Some(0) {
            return Ok(());
        }
        if trial.is_some_and(|t| t.goes_on(&o.data)) && code != Some(RESTART) {
            match update::rollback(&o.data, &exe) {
                Ok(p) => say(&format!("Version {} didn't work, so {} is back.", p.to, p.from)),
                Err(e) => bail!("the update didn't work and couldn't be undone: {e:#}"),
            }
            continue;
        }
        match code {
            Some(RESTART) => crashes = 0,
            Some(GIVE_UP) => bail!("see the message above"),
            _ => {
                crashes = if started.elapsed() > QUICK_CRASH { 1 } else { crashes + 1 };
                if crashes > 5 {
                    bail!("it keeps crashing; the reason is in {}", o.data.join("logs").display());
                }
                let wait = 2u64.pow(crashes);
                say(&format!("Scanner Map ended unexpectedly. Starting it again in {wait} s."));
                std::thread::sleep(Duration::from_secs(wait));
            }
        }
    }
}

/// Runs the worker to its end and returns its exit code.
fn work(exe: &std::path::Path, o: &Options, open_browser: bool, trial: Option<&update::Trial>) -> Result<Option<i32>> {
    let mut c = Command::new(exe);
    c.arg("--data").arg(&o.data).stdin(Stdio::piped());
    if let Some(p) = o.port {
        c.arg("--port").arg(p.to_string());
    }
    if !open_browser {
        c.arg("--no-browser");
    }
    c.arg("work");
    if o.demo {
        c.arg("--demo");
    }
    let mut child = match c.spawn() {
        Ok(c) => c,
        // The new version may not even start.
        Err(_) if trial.is_some() => return Ok(None),
        Err(e) => return Err(e).context("couldn't start"),
    };
    let mut lifeline = child.stdin.take();
    let started = Instant::now();
    let mut stopping_since = None;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code());
        }
        if STOPPING.load(Ordering::SeqCst) {
            drop(lifeline.take());
            if stopping_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(25) {
                child.kill()?;
            }
        } else if started.elapsed() > PROVE_WITHIN && trial.is_some_and(|t| t.goes_on(&o.data)) {
            child.kill()?;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Ctrl+C, closing the window, shutdown, or a service manager's request.
pub async fn stop_signal() {
    #[cfg(windows)]
    {
        use tokio::signal::windows;
        let (Ok(mut close), Ok(mut down), Ok(mut brk)) = (windows::ctrl_close(), windows::ctrl_shutdown(), windows::ctrl_break()) else {
            let _ = tokio::signal::ctrl_c().await;
            return;
        };
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = close.recv() => {}, _ = down.recv() => {}, _ = brk.recv() => {} }
    }
    #[cfg(unix)]
    {
        let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) else {
            let _ = tokio::signal::ctrl_c().await;
            return;
        };
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
}
