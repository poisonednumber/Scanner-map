//! Discord's web API: one door for every request, which keeps to the limits Discord announces.

use bytes::Bytes;
use reqwest::{Client, Method, Response, StatusCode, header::HeaderMap, multipart};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

pub const API: &str = "https://discord.com/api/v10";
const TRIES: usize = 4;
/// Discord allows 50 requests a second over everything; this leaves room.
const PER_SECOND: usize = 40;
/// Discord shuts out an address after 10,000 refused requests in ten minutes. Far below that, we stop by ourselves.
const MAX_REFUSED: usize = 500;
const REFUSED_WINDOW: Duration = Duration::from_secs(600);
/// How long ordinary requests may wait for their turn.
const PATIENCE: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Fail {
    #[error("Discord doesn't accept the bot token. Copy it again from the Bot page at discord.com/developers")]
    Token,
    #[error("the bot isn't allowed to do that{0}")]
    Forbidden(String, i64),
    #[error("it isn't there any more")]
    Gone,
    #[error("Discord is limiting requests; the next one is possible in {} s", .0.as_secs())]
    Later(Duration),
    #[error("Discord can't be reached: {0}")]
    Offline(String),
    #[error("Discord answered {0}: {1}")]
    Refused(u16, String, i64),
}
impl Fail {
    /// Worth trying again later with the same content.
    pub fn passes(&self) -> bool {
        matches!(self, Self::Later(_) | Self::Offline(_)) || matches!(self, Self::Refused(s, ..) if *s >= 500)
    }
}
pub type Answer = Result<Value, Fail>;

#[derive(Clone)]
pub struct File {
    pub name: String,
    pub data: Bytes,
}

pub struct Ask<'a> {
    pub method: Method,
    pub path: String,
    pub body: Option<&'a Value>,
    pub files: Vec<File>,
    pub patience: Duration,
}
impl<'a> Ask<'a> {
    pub fn new(method: Method, path: impl Into<String>) -> Self {
        Self { method, path: path.into(), body: None, files: vec![], patience: PATIENCE }
    }
    pub fn body(self, body: &'a Value) -> Self {
        Self { body: Some(body), ..self }
    }
    pub fn files(self, files: Vec<File>) -> Self {
        Self { files, ..self }
    }
    pub fn patience(self, patience: Duration) -> Self {
        Self { patience, ..self }
    }
}

#[derive(Clone)]
pub struct Rest(Arc<Inner>);
struct Inner {
    http: Client,
    api: String,
    gate: Mutex<Gate>,
}
#[derive(Default)]
struct Gate {
    /// Route -> the name Discord gave its limit. Several routes can share one.
    names: HashMap<String, String>,
    limits: HashMap<String, Limit>,
    all_wait_until: Option<Instant>,
    recent: VecDeque<Instant>,
    refused: VecDeque<Instant>,
    /// A token Discord turned down isn't tried again.
    dead_token: Option<String>,
}
struct Limit {
    left: u32,
    resets: Option<Instant>,
}

impl Rest {
    pub fn new(api: &str) -> anyhow::Result<Self> {
        let http = Client::builder().timeout(Duration::from_secs(30)).connect_timeout(Duration::from_secs(10)).user_agent(concat!("DiscordBot (https://github.com/poisonednumber/Scanner-map, ", env!("CARGO_PKG_VERSION"), ")")).build()?;
        Ok(Self(Arc::new(Inner { http, api: api.trim_end_matches('/').into(), gate: Mutex::default() })))
    }
    fn gate(&self) -> std::sync::MutexGuard<'_, Gate> {
        self.0.gate.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// The settings changed: whatever was turned down may work now.
    pub fn forgive(&self) {
        let mut g = self.gate();
        g.dead_token = None;
        g.refused.clear();
    }

    pub async fn get(&self, token: &str, path: impl Into<String>) -> Answer {
        self.send(token, Ask::new(Method::GET, path)).await
    }
    pub async fn post(&self, token: &str, path: impl Into<String>, body: &Value) -> Answer {
        self.send(token, Ask::new(Method::POST, path).body(body)).await
    }

    /// Sends, waiting for its turn, and trying again when that makes sense.
    pub async fn send(&self, token: &str, ask: Ask<'_>) -> Answer {
        let route = route(&ask.method, &ask.path);
        let give_up = Instant::now() + ask.patience;
        let mut last = Fail::Offline("no answer".into());
        for n in 0..TRIES {
            self.turn(token, &route, give_up).await?;
            let turn = Turn(self, &route);
            let sent = self.request(token, &ask).send().await;
            let res = match sent {
                Ok(r) => r,
                Err(e) => {
                    drop(turn);
                    // The address can hold a reply token, so it stays out of messages.
                    last = Fail::Offline(e.without_url().to_string());
                    pause(n, give_up).await?;
                    continue;
                }
            };
            let answer = self.read(token, &route, res).await;
            drop(turn);
            match answer {
                Ok(v) => return Ok(v),
                Err(Fail::Later(wait)) => {
                    last = Fail::Later(wait);
                    if Instant::now() + wait > give_up {
                        return Err(last);
                    }
                    tokio::time::sleep(wait).await;
                }
                Err(e) if e.passes() => {
                    last = e;
                    pause(n, give_up).await?;
                }
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    fn request(&self, token: &str, ask: &Ask<'_>) -> reqwest::RequestBuilder {
        let mut req = self.0.http.request(ask.method.clone(), format!("{}{}", self.0.api, ask.path));
        if !token.is_empty() && let Ok(mut v) = reqwest::header::HeaderValue::from_str(&format!("Bot {token}")) {
            v.set_sensitive(true);
            req = req.header("authorization", v);
        }
        if ask.files.is_empty() {
            return match ask.body { Some(b) => req.json(b), None => req };
        }
        let mut form = multipart::Form::new().text("payload_json", ask.body.map(Value::to_string).unwrap_or_else(|| "{}".into()));
        for (i, f) in ask.files.iter().enumerate() {
            form = form.part(format!("files[{i}]"), multipart::Part::stream(f.data.clone()).file_name(f.name.clone()));
        }
        req.multipart(form)
    }

    /// Waits until this request may go. Fails right away when that would take longer than the caller wants to wait.
    async fn turn(&self, token: &str, route: &Route, give_up: Instant) -> Result<(), Fail> {
        loop {
            let wait = {
                let mut g = self.gate();
                if !token.is_empty() && g.dead_token.as_deref() == Some(token) {
                    return Err(Fail::Token);
                }
                g.wait(route, Instant::now())
            };
            let Some(wait) = wait else { return Ok(()) };
            if Instant::now() + wait > give_up {
                return Err(Fail::Later(wait));
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// No answer told the limit: let the next one through, or the route would stay shut.
    fn release(&self, route: &Route) {
        let mut g = self.gate();
        let name = g.name(route);
        if let Some(l) = g.limits.get_mut(&name) && l.resets.is_none() {
            l.left = l.left.max(1);
        }
    }

    async fn read(&self, token: &str, route: &Route, res: Response) -> Answer {
        let status = res.status();
        self.gate().learn(route, res.headers());
        let global = res.headers().contains_key("x-ratelimit-global");
        let shared = res.headers().get("x-ratelimit-scope").is_some_and(|v| v == "shared");
        let header_wait = number(res.headers(), "retry-after");
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(v);
        }
        let code = v["code"].as_i64().unwrap_or(0);
        let now = Instant::now();
        let mut g = self.gate();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS) && !shared {
            g.refused.push_back(now);
        }
        Err(match status {
            StatusCode::TOO_MANY_REQUESTS => {
                let s = v["retry_after"].as_f64().or(header_wait).unwrap_or(2.0).clamp(0.05, 86_400.0);
                let wait = Duration::from_secs_f64(s) + Duration::from_millis(20);
                if global || v["global"] == true {
                    g.all_wait_until = Some(now + wait);
                } else if route.counted {
                    let name = g.name(route);
                    g.limits.insert(name, Limit { left: 0, resets: Some(now + wait) });
                }
                Fail::Later(wait)
            }
            StatusCode::UNAUTHORIZED if !token.is_empty() => {
                g.dead_token = Some(token.into());
                Fail::Token
            }
            StatusCode::FORBIDDEN => Fail::Forbidden(explain(code), code),
            StatusCode::NOT_FOUND => Fail::Gone,
            s => Fail::Refused(s.as_u16(), crate::text::cut(&details(&v), 300), code),
        })
    }
}

/// Gives the turn back however the request ends, also when whoever asked stops waiting for it.
struct Turn<'a>(&'a Rest, &'a Route);
impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.0.release(self.1);
    }
}

async fn pause(n: usize, give_up: Instant) -> Result<(), Fail> {
    let wait = Duration::from_millis(400 << n.min(4));
    if Instant::now() + wait > give_up {
        return Err(Fail::Offline("no answer in time".into()));
    }
    tokio::time::sleep(wait).await;
    Ok(())
}

/// Says which field was wrong, not only "Invalid Form Body".
fn details(v: &Value) -> String {
    let what = v["message"].as_str().unwrap_or("no reason given");
    if v["errors"].is_object() { format!("{what} {}", v["errors"]) } else { what.into() }
}
fn explain(code: i64) -> String {
    match code {
        50001 => ": it can't see that channel or write in its threads. Give its role \"View Channel\", \"Create Public Threads\" and \"Send Messages in Threads\" there".into(),
        50007 => ": that person doesn't take private messages from this server".into(),
        50013 => ": a permission is missing. Invite it again with the link in the settings, or check the channel's own permissions".into(),
        _ => String::new(),
    }
}
fn number(h: &HeaderMap, name: &str) -> Option<f64> {
    h.get(name)?.to_str().ok()?.parse().ok()
}

struct Route {
    /// Method and path without the changing parts.
    key: String,
    /// The channel, server or webhook the limit is counted for.
    major: String,
    /// Answers to commands don't count towards the bot's limits.
    counted: bool,
}
fn route(method: &Method, path: &str) -> Route {
    let path = path.split('?').next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let major = parts.iter().take(2).copied().collect::<Vec<_>>().join("/");
    let shape: Vec<&str> = parts.iter().enumerate().map(|(i, p)| if i != 1 && crate::text::is_id(p) { "*" } else { p }).collect();
    Route { key: format!("{method} {}", shape.join("/")), major, counted: !matches!(parts.first(), Some(&("interactions" | "webhooks"))) }
}

impl Gate {
    fn name(&self, r: &Route) -> String {
        self.names.get(&r.key).cloned().unwrap_or_else(|| r.key.clone())
    }

    /// None: go now, and it's counted. Otherwise how long to wait before asking again.
    fn wait(&mut self, r: &Route, now: Instant) -> Option<Duration> {
        if !r.counted {
            return None;
        }
        while self.refused.front().is_some_and(|t| now - *t > REFUSED_WINDOW) {
            self.refused.pop_front();
        }
        if self.refused.len() >= MAX_REFUSED {
            return self.refused.front().map(|t| REFUSED_WINDOW.saturating_sub(now - *t) + Duration::from_secs(1));
        }
        if let Some(until) = self.all_wait_until.filter(|u| *u > now) {
            return Some(until - now);
        }
        while self.recent.front().is_some_and(|t| now - *t >= Duration::from_secs(1)) {
            self.recent.pop_front();
        }
        if self.recent.len() >= PER_SECOND {
            return self.recent.front().map(|t| Duration::from_secs(1).saturating_sub(now - *t).max(Duration::from_millis(1)));
        }
        if self.limits.len() > 2000 {
            self.limits.retain(|_, l| l.resets.is_none_or(|t| t > now));
        }
        // Until the first answer tells the limit, one at a time.
        let name = self.name(r);
        let l = self.limits.entry(name).or_insert(Limit { left: 1, resets: None });
        if l.left == 0 {
            match l.resets {
                Some(t) if t > now => return Some(t - now),
                Some(_) => *l = Limit { left: 1, resets: None },
                None => return Some(Duration::from_millis(25)),
            }
        }
        l.left -= 1;
        self.recent.push_back(now);
        None
    }

    fn learn(&mut self, r: &Route, h: &HeaderMap) {
        if !r.counted {
            return;
        }
        let old = self.name(r);
        if let Some(bucket) = h.get("x-ratelimit-bucket").and_then(|b| b.to_str().ok()) {
            let name = format!("{bucket} {}", r.major);
            if name != old {
                self.limits.remove(&old);
                self.names.insert(r.key.clone(), name);
            }
        }
        let name = self.name(r);
        let known = number(h, "x-ratelimit-remaining").zip(number(h, "x-ratelimit-reset-after"));
        let now = Instant::now();
        let fresh = match known {
            Some((left, after)) => Limit { left: left as u32, resets: Some(now + Duration::from_secs_f64(after.clamp(0.0, 86_400.0))) },
            None => Limit { left: 1, resets: None },
        };
        // Answers can overtake each other; within one period the lower count is the right one.
        let slower = self.limits.get(&name).filter(|l| l.resets.is_some_and(|t| t > now)).map(|l| l.left);
        let left = if known.is_some() { slower.map_or(fresh.left, |s| s.min(fresh.left)) } else { fresh.left };
        self.limits.insert(name, Limit { left, ..fresh });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_counted_per_channel_not_per_message() {
        let r = |p| route(&Method::PATCH, p);
        assert_eq!(r("/channels/1234567/messages/7654321").key, "PATCH channels/1234567/messages/*");
        assert_eq!(r("/channels/1234567/messages/7654321").key, r("/channels/1234567/messages/9999999").key);
        assert_ne!(r("/channels/1234567").key, r("/channels/7654321").key);
        assert!(!r("/webhooks/1234567/secret/messages/@original").counted);
    }

    #[test]
    fn an_empty_limit_waits_for_its_reset() {
        let (mut g, now) = (Gate::default(), Instant::now());
        let r = route(&Method::POST, "/channels/1234567/messages");
        assert_eq!(g.wait(&r, now), None);
        assert!(g.wait(&r, now).is_some(), "the limit isn't known yet, so one at a time");
        let h: HeaderMap = [("x-ratelimit-bucket", "abc"), ("x-ratelimit-remaining", "1"), ("x-ratelimit-reset-after", "5")].into_iter().map(|(k, v)| (k.parse::<reqwest::header::HeaderName>().unwrap(), v.parse().unwrap())).collect();
        g.learn(&r, &h);
        assert_eq!(g.wait(&r, now), None);
        assert!(g.wait(&r, now).unwrap() > Duration::from_secs(4));
        assert_eq!(g.wait(&route(&Method::POST, "/channels/7654321/messages"), now), None, "another channel has its own");
    }

    #[tokio::test]
    async fn a_request_nobody_waits_for_gives_its_turn_back() {
        let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let rest = Rest::new(&format!("http://{}", silent.local_addr().unwrap())).unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(100), rest.get("t", "/users/@me")).await.is_err());
        assert_eq!(rest.gate().wait(&route(&Method::GET, "/users/@me"), Instant::now()), None);
    }

    #[test]
    fn too_many_refusals_stop_everything_for_a_while() {
        let (mut g, now) = (Gate::default(), Instant::now());
        g.refused.extend(std::iter::repeat_n(now, MAX_REFUSED));
        assert!(g.wait(&route(&Method::GET, "/users/@me"), now).unwrap() > Duration::from_secs(500));
    }
}
