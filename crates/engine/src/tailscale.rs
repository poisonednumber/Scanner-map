//! Talking to the Tailscale installed on this computer, through its own command.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};
use tokio::process::Command;

/// The only ports Tailscale gives out to the public.
const PORTS: [u16; 3] = [443, 8443, 10_000];
/// Somebody may have to sign in and press a button on a website meanwhile.
const PATIENCE: Duration = Duration::from_secs(900);

pub(crate) enum State {
    /// Connected, under this name.
    On(String),
    SignIn(Option<String>),
    Off,
}

pub(crate) fn find() -> Option<PathBuf> {
    let name = format!("tailscale{}", std::env::consts::EXE_SUFFIX);
    let mut places: Vec<PathBuf> = std::env::var_os("PATH").iter().flat_map(std::env::split_paths).filter(|p| p.is_absolute()).map(|p| p.join(&name)).collect();
    if cfg!(windows) {
        places.extend(std::env::var_os("ProgramFiles").map(|p| Path::new(&p).join("Tailscale").join(&name)));
    } else {
        places.extend(["/usr/bin/tailscale", "/usr/local/bin/tailscale", "/opt/homebrew/bin/tailscale", "/Applications/Tailscale.app/Contents/MacOS/Tailscale"].map(PathBuf::from));
    }
    places.into_iter().find(|p| p.is_file())
}

fn command(cli: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(cli);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // The Mac app is also its own command, when told so.
    c.env("TAILSCALE_BE_CLI", "1");
    #[cfg(windows)]
    c.creation_flags(crate::process::CREATE_NO_WINDOW);
    c
}
async fn run(cli: &Path, args: &[&str]) -> Result<String> {
    let out = tokio::time::timeout(Duration::from_secs(30), command(cli, args).output()).await.context("Tailscale doesn't answer")?.context("couldn't start Tailscale")?;
    if !out.status.success() {
        bail!("{}", complaint(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn complaint(said: &str) -> String {
    let said = said.trim();
    if said.contains("set --operator") {
        return "Tailscale only listens to the administrator here. Run this once on the computer that runs Scanner Map, with the user Scanner Map runs as: sudo tailscale set --operator=USER".into();
    }
    if said.to_lowercase().contains("access denied") {
        return "Tailscale doesn't let Scanner Map change this. It has to run as the person who is signed in to Tailscale, or as an administrator.".into();
    }
    if said.is_empty() { "Tailscale refused without saying why.".into() } else { format!("Tailscale says: {}", said.chars().take(300).collect::<String>()) }
}

pub(crate) async fn state(cli: &Path) -> Result<State> {
    // It ends with an error while it is off, and still tells its state.
    let out = tokio::time::timeout(Duration::from_secs(30), command(cli, &["status", "--json"]).output()).await.context("Tailscale doesn't answer")?.context("couldn't start Tailscale")?;
    match serde_json::from_slice::<Value>(&out.stdout) {
        Ok(v) => Ok(state_of(&v)),
        Err(_) => bail!("{}", complaint(&String::from_utf8_lossy(&out.stderr))),
    }
}
fn state_of(v: &Value) -> State {
    let name = v["Self"]["DNSName"].as_str().unwrap_or_default().trim_end_matches('.');
    match v["BackendState"].as_str().unwrap_or_default() {
        "Running" if !name.is_empty() => State::On(name.into()),
        "NeedsLogin" | "NeedsMachineAuth" => State::SignIn(v["AuthURL"].as_str().filter(|l| is_theirs(l)).map(String::from)),
        _ => State::Off,
    }
}

/// What Tailscale hands on right now, for every program on this computer.
pub(crate) struct Served(Value);
impl Served {
    fn web(&self, port: u16) -> Option<&Value> {
        let end = format!(":{port}");
        self.0["Web"].as_object()?.iter().find(|(k, _)| k.ends_with(&end)).map(|(_, v)| v)
    }
    pub(crate) fn proxy(&self, port: u16) -> Option<String> {
        Some(self.web(port)?["Handlers"]["/"]["Proxy"].as_str()?.trim_end_matches('/').to_string())
    }
    pub(crate) fn public(&self, port: u16) -> bool {
        let end = format!(":{port}");
        self.0["AllowFunnel"].as_object().is_some_and(|m| m.iter().any(|(k, v)| k.ends_with(&end) && v == &Value::Bool(true)))
    }
    /// One that already leads to us, else one nobody uses. Never one of another program.
    pub(crate) fn port_for(&self, target: &str, before: Option<u16>) -> Option<u16> {
        let ours = PORTS.into_iter().filter(|p| self.proxy(*p).as_deref() == Some(target));
        let free = before.into_iter().chain(PORTS).filter(|p| self.0["TCP"].get(p.to_string()).is_none() && self.web(*p).is_none());
        ours.chain(free).next()
    }
}
pub(crate) async fn served(cli: &Path) -> Result<Served> {
    let text = run(cli, &["serve", "status", "--json"]).await?;
    Ok(Served(if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).context("Tailscale's answer makes no sense")? }))
}

fn is_theirs(link: &str) -> bool {
    link.starts_with("https://login.tailscale.com/")
}
async fn listen(from: impl AsyncRead + Unpin, ask: &(impl Fn(String) + Sync)) -> String {
    let (mut lines, mut said) = (BufReader::new(from.take(100_000)).lines(), String::new());
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(link) = line.split_whitespace().find(|w| is_theirs(w)) {
            ask(link.to_string());
        }
        said.push_str(&line);
        said.push('\n');
    }
    said
}
/// Hands `target` on. The first time, Tailscale shows a link where its owner has to allow that, and waits.
pub(crate) async fn open(cli: &Path, port: u16, target: &str, public: bool, ask: impl Fn(String) + Sync) -> Result<()> {
    let https = format!("--https={port}");
    let mut child = command(cli, &[if public { "funnel" } else { "serve" }, "--bg", "--yes", &https, target]).spawn().context("couldn't start Tailscale")?;
    let (out, err) = (child.stdout.take().context("no output")?, child.stderr.take().context("no output")?);
    let work = async { tokio::join!(listen(out, &ask), listen(err, &ask), child.wait()) };
    let (said, wrong, end) = tokio::time::timeout(PATIENCE, work).await.context("Nobody allowed it on Tailscale's page yet")?;
    if !end?.success() {
        bail!("{}", complaint(if wrong.trim().is_empty() { &said } else { &wrong }));
    }
    Ok(())
}
pub(crate) async fn close(cli: &Path, port: u16) -> Result<()> {
    run(cli, &["serve", &format!("--https={port}"), "off"]).await.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn some() -> Served {
        Served(json!({
            "TCP": { "443": { "HTTPS": true }, "8443": { "HTTPS": true } },
            "Web": { "pc.tail1.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:8096" } } }, "pc.tail1.ts.net:8443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:3000" } } } },
            "AllowFunnel": { "pc.tail1.ts.net:8443": true }
        }))
    }

    #[test]
    fn leaves_the_ports_of_other_programs_alone() {
        let s = some();
        assert_eq!(s.port_for("http://127.0.0.1:3000", None), Some(8443), "ours already");
        assert_eq!(s.port_for("http://127.0.0.1:3123", Some(443)), Some(10_000), "443 went to somebody else since");
        assert_eq!(Served(Value::Null).port_for("http://127.0.0.1:3000", None), Some(443));
        assert!(s.public(8443) && !s.public(443));
    }

    #[test]
    fn knows_whether_it_is_on() {
        assert!(matches!(state_of(&json!({"BackendState":"Running","Self":{"DNSName":"pc.tail1.ts.net."}})), State::On(h) if h == "pc.tail1.ts.net"));
        assert!(matches!(state_of(&json!({"BackendState":"NeedsLogin","AuthURL":"https://login.tailscale.com/a/1"})), State::SignIn(Some(_))));
        assert!(matches!(state_of(&json!({"BackendState":"NeedsLogin","AuthURL":"https://evil.example/a"})), State::SignIn(None)));
        assert!(matches!(state_of(&json!({"BackendState":"Stopped"})), State::Off));
    }

    #[test]
    fn explains_refusals() {
        assert!(complaint("Access denied: serve config denied\n\nUse 'sudo tailscale serve'.\nTo not require root, use 'sudo tailscale set --operator=$USER' once.").contains("--operator"));
        assert!(complaint("Access denied").contains("administrator"));
    }
}
