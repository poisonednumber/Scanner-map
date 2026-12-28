//! Reaching Scanner Map from anywhere, without opening a port on the router: through a Cloudflare tunnel,
//! which runs here as a program of its own, or through the Tailscale that is installed on this computer.

use crate::{FileRef, download};
use crate::process::{self, Group};
use crate::tailscale;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sm_core::{Bus, ConfigStore, Event, config::Remote as Want};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const JOB: &str = "remote";
const VERSION: &str = "2026.12.2";
const MAX_LOG_BYTES: u64 = 5_000_000;
/// A tunnel that isn't up by then won't come up by itself soon.
const SLOW: Duration = Duration::from_secs(60);

/// os, arch, file, size, SHA-256
#[rustfmt::skip]
const CLOUDFLARED: &[(&str, &str, &str, u64, &str)] = &[
    ("windows", "x86_64", "cloudflared-windows-amd64.exe", 56_006_800, "6957105acaf646bd45a85f651057bde93738a7124dc41d6324f8abfe530a7264"),
    // Windows on ARM runs the ordinary program.
    ("windows", "aarch64", "cloudflared-windows-amd64.exe", 56_006_800, "6957105acaf646bd45a85f651057bde93738a7124dc41d6324f8abfe530a7264"),
    ("linux", "x86_64", "cloudflared-linux-amd64", 40_733_367, "758796d8fdea3c095a6899865e50a7a80b99d12d63a6e0e881ac14dcb1da51c2"),
    ("linux", "aarch64", "cloudflared-linux-arm64", 38_129_246, "4dcab96c353485a9b7f3919c2762f2875560553469460c821a696b6f16e2d947"),
    ("macos", "x86_64", "cloudflared-darwin-amd64.tgz", 22_082_726, "f64432dc7b116f78f70853900cc2bb2fd8bc2d9b38acd704b23dcdce2cacfa97"),
    ("macos", "aarch64", "cloudflared-darwin-arm64.tgz", 20_120_113, "9a01239dc2fbdb1af4b7ea7230db612069ae2e6a2ca4466ee70e18b04b7156e3"),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    pub way: String,
    /// "off" | "working" | "action" (somebody has to do something) | "running" | "error"
    pub state: String,
    pub detail: String,
    /// The address people open.
    pub url: Option<String>,
    /// Where to do what `detail` asks for.
    pub link: Option<String>,
}

impl RemoteStatus {
    fn off() -> Self {
        Self { way: "off".into(), state: "off".into(), ..Default::default() }
    }
}

#[derive(Clone)]
pub struct Remote(Arc<Inner>);
struct Inner {
    cfg: ConfigStore,
    bus: Bus,
    dir: PathBuf,
    port: u16,
    http: reqwest::Client,
    group: Option<Group>,
    now: Mutex<(RemoteStatus, bool)>,
}

/// What was asked of Tailscale. It goes on by itself, also without us, so this is kept until it is taken back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Lent {
    port: u16,
    public: bool,
}

impl Remote {
    pub fn new(cfg: ConfigStore, bus: Bus, port: u16) -> Self {
        let dir = cfg.data_dir().join("remote");
        Self(Arc::new(Inner { cfg, bus, dir, port, http: download::client(), group: Group::new(), now: Mutex::new((RemoteStatus::off(), false)) }))
    }

    /// Follows the settings until `stop`.
    pub fn start(&self, stop: CancellationToken) {
        let me = self.clone();
        tokio::spawn(async move {
            let mut changes = me.0.cfg.watch();
            loop {
                let want = changes.borrow_and_update().remote.clone();
                tokio::select! {
                    () = me.hold(&want) => {}
                    () = async { while changes.changed().await.is_ok() && changes.borrow_and_update().remote == want {} } => {}
                    () = stop.cancelled() => return,
                }
            }
        });
    }

    pub fn status(&self) -> RemoteStatus {
        self.lock().0.clone()
    }
    /// Why nobody can get in from outside, once it has worked or can't work at all.
    pub fn trouble(&self) -> Option<String> {
        let now = self.lock();
        (now.0.state == "error" || now.0.state == "action" && now.1).then(|| now.0.detail.clone())
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, (RemoteStatus, bool)> {
        self.0.now.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn set(&self, new: RemoteStatus) {
        let mut now = self.lock();
        let same_way = now.0.way == new.way;
        now.1 = new.state == "running" || now.1 && same_way;
        if now.0 != new {
            if now.0.state != new.state {
                tracing::info!("From outside: {} {}", new.state, new.url.as_deref().unwrap_or(&new.detail));
            }
            now.0 = new;
            drop(now);
            self.0.bus.send(Event::StatusChanged);
        }
    }
    fn say(&self, want: &Want, state: &str, detail: impl Into<String>, link: Option<String>) {
        self.set(RemoteStatus { way: want.way.clone(), state: state.into(), detail: detail.into(), url: None, link });
    }
    fn up(&self, want: &Want, url: String, lasting: bool) {
        // Links in alerts lead to this address from now on, unless somebody chose another.
        if lasting && self.0.cfg.get().web.public_url.is_empty()
            && let Err(e) = self.0.cfg.update(|c| c.web.public_url.clone_from(&url))
        {
            tracing::warn!("couldn't keep the address: {e:#}");
        }
        self.set(RemoteStatus { way: want.way.clone(), state: "running".into(), url: Some(url), ..Default::default() });
    }

    /// Keeps the chosen way open. Ends only when it is dropped.
    async fn hold(&self, want: &Want) {
        while let Err(e) = self.take_back(want).await {
            self.say(want, "error", format!("Tailscale still has the old address open: {e:#}"), None);
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
        let mut pause = 5;
        loop {
            let began = Instant::now();
            let result = match want.way.as_str() {
                "cloudflare" | "quick" => self.tunnel(want).await,
                "tailscale" => self.tailscale(want).await,
                _ => {
                    self.set(RemoteStatus::off());
                    return std::future::pending().await;
                }
            };
            if let Err(e) = result {
                self.say(want, "error", format!("{e:#}"), None);
            }
            pause = if began.elapsed() > Duration::from_secs(600) { 5 } else { (pause * 2).min(300) };
            tokio::time::sleep(Duration::from_secs(pause)).await;
        }
    }

    // ---- Cloudflare

    async fn program(&self) -> Result<PathBuf> {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        let &(.., name, size_bytes, sha256) = CLOUDFLARED.iter().find(|c| c.0 == os && c.1 == arch).context("Cloudflare has no program for this computer")?;
        let home = self.0.dir.join(format!("cloudflared-{VERSION}"));
        let program = home.join(format!("cloudflared{}", std::env::consts::EXE_SUFFIX));
        if program.is_file() {
            return Ok(program);
        }
        let file = FileRef { name: name.into(), url: format!("https://github.com/cloudflare/cloudflared/releases/download/{VERSION}/{name}"), size_bytes, sha256: sha256.into() };
        download::check_space(&self.0.dir, size_bytes * 3)?;
        let got = download::fetch(&self.0.http, &self.0.dir.join("downloads"), &file, |n| self.0.bus.progress(JOB, "Getting Cloudflare's program", Some(n as f32 / size_bytes as f32))).await;
        self.0.bus.finished(JOB, "Ready", got.as_ref().err().map(|e| format!("{e:#}")));
        let (got, target) = (got?, program.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            std::fs::create_dir_all(&home)?;
            if got.extension().is_some_and(|e| e == "tgz") {
                crate::extract::extract(&got, &home)?;
            } else {
                let new = target.with_extension("new");
                std::fs::copy(&got, &new)?;
                std::fs::rename(&new, &target)?;
            }
            #[cfg(unix)]
            std::fs::set_permissions(&target, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
            std::fs::remove_file(&got)?;
            Ok(())
        }).await??;
        Ok(program)
    }

    async fn tunnel(&self, want: &Want) -> Result<()> {
        let quick = want.way == "quick";
        ensure!(quick || !want.token.is_empty(), "Paste the token of your tunnel first.");
        self.say(want, "working", "Getting ready", None);
        let program = self.program().await?;
        self.say(want, "working", "Connecting to Cloudflare", None);
        let home = self.0.dir.clone();
        tokio::task::spawn_blocking(move || process::end_orphans(&home)).await?;
        // Without a file of its own it would read the settings of another tunnel on this computer.
        let none = self.0.dir.join("no-settings.yml");
        std::fs::write(&none, "{}\n")?;
        // It tells how it is doing on a port of its own.
        let ear = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?;
        let mut args: Vec<String> = ["tunnel", "--no-autoupdate", "--config", &none.display().to_string(), "--metrics", &ear.to_string()].map(String::from).into();
        if quick {
            args.extend(["--url".into(), format!("http://127.0.0.1:{}", self.0.port)]);
        } else {
            args.push("run".into());
        }
        let log = self.0.dir.join("logs").join("cloudflared.log");
        // Not on the command line, where every program on this computer could read it.
        let env = if quick { vec![] } else { vec![("TUNNEL_TOKEN", want.token.as_str())] };
        let group = self.0.group.as_ref().context("couldn't prepare to run a program")?;
        let mut child = process::spawn(&program, &args, &log, group, &env)?;
        let (mut lost, mut gap) = (Instant::now(), 1);
        loop {
            tokio::time::sleep(Duration::from_secs(gap)).await;
            if let Ok(Some(_)) = child.try_wait() {
                bail!("{}", why(&process::tail(&log, 6000)));
            }
            process::trim(&log, MAX_LOG_BYTES);
            if self.ask(&format!("http://{ear}/ready")).await.is_none() {
                gap = 2;
                if lost.elapsed() > SLOW {
                    self.say(want, "error", "Cloudflare can't be reached. Check the internet connection, and that a firewall doesn't block it.", None);
                } else {
                    self.say(want, "working", "Connecting to Cloudflare", None);
                }
                continue;
            }
            lost = Instant::now();
            if quick {
                let host = self.ask(&format!("http://{ear}/quicktunnel")).await.and_then(|v| Some(v["hostname"].as_str()?.to_string())).filter(|h| !h.is_empty());
                match host {
                    Some(h) => self.up(want, format!("https://{h}"), false),
                    None => self.say(want, "working", "Waiting for an address", None),
                }
            } else {
                let routes = self.ask(&format!("http://{ear}/config")).await.unwrap_or_default();
                match address(&routes, self.0.port) {
                    Some(h) => self.up(want, format!("https://{h}"), true),
                    None => self.say(want, "action", format!("The tunnel is connected. Now give it an address: add a route to http://localhost:{}.", self.0.port), Some("https://dash.cloudflare.com/".into())),
                }
            }
            gap = if self.status().state == "running" { 15 } else { 3 };
        }
    }
    async fn ask(&self, url: &str) -> Option<Value> {
        let r = self.0.http.get(url).timeout(Duration::from_secs(5)).send().await.ok()?;
        if r.status().is_success() { r.json().await.ok() } else { None }
    }

    // ---- Tailscale

    fn lent(&self) -> Option<Lent> {
        serde_json::from_slice(&std::fs::read(self.0.dir.join("tailscale.json")).ok()?).ok()
    }
    /// Closes what was opened through Tailscale, unless it is still wanted just like that.
    async fn take_back(&self, want: &Want) -> Result<()> {
        let Some(lent) = self.lent() else { return Ok(()) };
        if want.way == "tailscale" && lent.public == want.public {
            return Ok(());
        }
        if let Some(cli) = tailscale::find() {
            // Somebody may have given that port to something else since.
            if tailscale::served(&cli).await?.proxy(lent.port).as_deref() == Some(&self.target()) {
                tailscale::close(&cli, lent.port).await?;
            }
        }
        std::fs::remove_file(self.0.dir.join("tailscale.json"))?;
        Ok(())
    }
    fn target(&self) -> String {
        format!("http://127.0.0.1:{}", self.0.port)
    }

    async fn tailscale(&self, want: &Want) -> Result<()> {
        self.say(want, "working", "Looking for Tailscale", None);
        let target = self.target();
        loop {
            let Some(cli) = tailscale::find() else {
                self.say(want, "action", "Install Tailscale on the computer that runs Scanner Map, and sign in.", Some("https://tailscale.com/download".into()));
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            };
            let host = match tailscale::state(&cli).await? {
                tailscale::State::On(host) => host,
                tailscale::State::SignIn(link) => {
                    self.say(want, "action", "Tailscale is installed. Now sign in to it on the computer that runs Scanner Map.", link);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                tailscale::State::Off => {
                    self.say(want, "action", "Tailscale is switched off on the computer that runs Scanner Map. Open it and connect.", None);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
            };
            let now = tailscale::served(&cli).await?;
            let port = now.port_for(&target, self.lent().map(|l| l.port)).context("Tailscale's three ports for this are all used by other programs on this computer.")?;
            if now.proxy(port).as_deref() != Some(&target) || now.public(port) != want.public {
                std::fs::create_dir_all(&self.0.dir)?;
                std::fs::write(self.0.dir.join("tailscale.json"), serde_json::to_vec(&Lent { port, public: want.public })?)?;
                tailscale::open(&cli, port, &target, want.public, |link| {
                    self.say(want, "action", if want.public { "Tailscale asks you to allow public addresses once." } else { "Tailscale asks you to allow web addresses once." }, Some(link));
                }).await?;
                let now = tailscale::served(&cli).await?;
                ensure!(now.proxy(port).as_deref() == Some(&target), "Tailscale didn't keep the address.");
                if !want.public && now.public(port) {
                    tailscale::close(&cli, port).await?;
                    bail!("Tailscale made the address public although only your own devices should reach it, so it was closed again.");
                }
                ensure!(now.public(port) == want.public, "Tailscale didn't make the address public. Check that Funnel is allowed for this computer.");
            }
            self.up(want, if port == 443 { format!("https://{host}") } else { format!("https://{host}:{port}") }, want.public);
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }
}

/// The first address of the tunnel that leads to `port` on this computer.
fn address(config: &Value, port: u16) -> Option<String> {
    config["config"]["ingress"].as_array()?.iter().find_map(|r| {
        let host = r["hostname"].as_str().filter(|h| !h.is_empty() && !h.contains('*'))?;
        let service = reqwest::Url::parse(r["service"].as_str()?).ok()?;
        (service.port_or_known_default() == Some(port)).then(|| host.to_string())
    })
}

/// The last thing cloudflared complained about, in words people understand where possible.
fn why(log: &str) -> String {
    let low = log.to_lowercase();
    if ["token is not valid", "invalid tunnel secret", "unauthorized"].iter().any(|s| low.contains(s)) {
        return "Cloudflare doesn't accept the token. Copy it again from your tunnel's page.".into();
    }
    if low.contains("tunnel not found") {
        return "This tunnel no longer exists at Cloudflare. Make a new one and paste its token.".into();
    }
    if low.contains("429") || low.contains("too many requests") {
        return "Cloudflare gives out no more quick links right now. It is tried again in a few minutes.".into();
    }
    let line = log.lines().rev().find(|l| l.contains(" ERR ") || l.contains("error") || l.contains("failed")).or_else(|| log.lines().rev().find(|l| !l.trim().is_empty()));
    format!("Cloudflare's program stopped: {}", line.unwrap_or("it said nothing").trim())
}

/// The token out of whatever was pasted: itself, or the whole command Cloudflare shows it in.
pub fn tunnel_token(pasted: &str) -> Option<String> {
    pasted.split(|c: char| c.is_whitespace() || "\"'`=".contains(c)).find(|w| w.starts_with("eyJ") && w.len() > 60 && w.chars().all(|c| c.is_ascii_alphanumeric() || "+/-_".contains(c))).map(|w| {
        // Its padding was split off above.
        format!("{w}{}", "=".repeat((4 - w.len() % 4) % 4))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_the_token_in_the_whole_command() {
        let token = format!("eyJ{}==", "hIjo1Zm9v".repeat(11));
        for text in [token.clone(), format!("cloudflared.exe service install {token}"), format!("  docker run cloudflare/cloudflared:latest tunnel --no-autoupdate run --token \"{token}\"\n"), format!("--token={token}")] {
            assert_eq!(tunnel_token(&text).as_deref(), Some(token.as_str()), "{text}");
        }
        assert_eq!(tunnel_token("eyJshort"), None);
        assert_eq!(tunnel_token("https://dash.cloudflare.com"), None);
    }

    #[test]
    fn finds_the_address_that_leads_here() {
        let c = json!({"version":3,"config":{"ingress":[{"hostname":"other.example.com","service":"http://localhost:8080"},{"hostname":"*.example.com","service":"http://localhost:3000"},{"hostname":"scanner.example.com","service":"http://localhost:3000"},{"service":"http_status:404"}]}});
        assert_eq!(address(&c, 3000).as_deref(), Some("scanner.example.com"));
        assert_eq!(address(&c, 3123), None);
        assert_eq!(address(&Value::Null, 3000), None);
    }

    #[test]
    fn says_what_is_wrong() {
        assert!(why("x INF Starting\nProvided Tunnel token is not valid.\n").contains("doesn't accept the token"));
        assert!(why("2026 INF hi\n2026 ERR no such host\n2026 INF bye").contains("no such host"));
    }

    #[tokio::test]
    async fn off_stays_off() {
        let d = tempfile::tempdir().unwrap();
        let bus = Bus::default();
        let mut heard = bus.subscribe();
        let r = Remote::new(ConfigStore::open(d.path()).unwrap(), bus, 3000);
        let stop = CancellationToken::new();
        r.start(stop.clone());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!((r.status().state.as_str(), r.trouble()), ("off", None));
        assert!(!d.path().join("remote").exists());
        assert!(heard.try_recv().is_err(), "nothing changed, so nobody is told");
        stop.cancel();
    }
}
