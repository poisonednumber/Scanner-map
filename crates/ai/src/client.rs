//! Talking to a model: Ollama, anything that speaks the OpenAI chat protocol (our own llama.cpp included), and Anthropic.
//! Plain HTTP for all of them, so there is one client, one set of timeouts and one way to handle errors.

use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ANTHROPIC: &str = "https://api.anthropic.com";
const ANTHROPIC_VERSION: &str = "2023-06-01";
/// Room for models that think before answering even when asked not to.
const THINKING_ROOM: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ollama,
    OpenAi,
    /// Our own llama.cpp server.
    Local,
    Anthropic,
}

#[derive(Debug, Clone)]
pub struct Target {
    pub kind: Kind,
    pub url: String,
    pub key: String,
    pub model: String,
    pub context: u32,
    pub timeout: Duration,
}

pub struct Prompt<'a> {
    pub system: &'a str,
    pub user: &'a str,
    pub schema: Option<&'a Value>,
    pub max_tokens: u32,
}

/// An error worth waiting after, with how long the server asked for.
#[derive(Debug)]
pub struct Busy {
    pub wait: Option<Duration>,
    /// It took the request but never answered.
    pub hung: bool,
}
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the AI is not available right now")
    }
}
impl std::error::Error for Busy {}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// How many extras each server and model turned out not to accept.
    plain: Arc<Mutex<HashMap<String, usize>>>,
}

impl Client {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(8))
            // A redirect would carry the key to another address.
            .redirect(reqwest::redirect::Policy::none())
            .build().unwrap_or_default();
        Self { http, plain: Arc::default() }
    }

    pub async fn complete(&self, t: &Target, p: &Prompt<'_>) -> Result<String> {
        let id = format!("{}|{}", t.url, t.model);
        let known = |c: &Self| c.plain.lock().unwrap_or_else(|e| e.into_inner()).get(&id).copied().unwrap_or(0);
        let mut level = known(self);
        loop {
            let (url, body) = request(t, p, level);
            let mut req = self.http.post(&url).timeout(t.timeout).json(&body);
            req = match t.kind {
                Kind::Anthropic => req.header("x-api-key", &t.key).header("anthropic-version", ANTHROPIC_VERSION),
                _ if !t.key.is_empty() => req.bearer_auth(&t.key),
                _ => req,
            };
            let res = match req.send().await {
                Ok(r) => r,
                Err(e) => return Err(unreachable(t, &e)),
            };
            let status = res.status().as_u16();
            let wait = res.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok()).map(|s| Duration::from_secs(s.clamp(1, 600)));
            let text = res.text().await.map_err(|e| unreachable(t, &e))?;
            if status == 200 {
                let answer: Value = serde_json::from_str(&text).context("the AI server sent something that isn't JSON")?;
                return read(t, &answer);
            }
            // Servers differ in what they accept; leave out one more extra and remember it.
            if matches!(status, 400 | 422) && level + 1 < levels(t.kind) && !text.contains("context") {
                level += 1;
                self.plain.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), level);
                continue;
            }
            return Err(refused(t, status, &text, wait));
        }
    }
}

fn levels(kind: Kind) -> usize {
    match kind { Kind::Ollama => 1, Kind::OpenAi | Kind::Local => 5, Kind::Anthropic => 3 }
}

/// What the server said, short and without our key should it be echoed.
fn said(t: &Target, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let m = v["error"]["message"].as_str().or(v["error"].as_str()).or(v["message"].as_str()).unwrap_or(body).trim();
    let m: String = m.chars().take(200).collect();
    if t.key.len() >= 6 { m.replace(&t.key, "…") } else { m }
}

fn unreachable(t: &Target, e: &reqwest::Error) -> anyhow::Error {
    let what = if e.is_timeout() { format!("the AI took longer than {} s", t.timeout.as_secs()) } else if t.kind == Kind::Ollama { format!("can't reach Ollama at {}. Is it running?", t.url) } else { format!("can't reach the AI server at {}", t.url) };
    anyhow::Error::new(Busy { wait: None, hung: e.is_timeout() && !e.is_connect() }).context(what)
}

fn refused(t: &Target, status: u16, body: &str, wait: Option<Duration>) -> anyhow::Error {
    let said = said(t, body);
    let text = match status {
        401 | 403 => format!("the AI service refused the key ({said})"),
        404 if t.kind == Kind::Ollama => format!("Ollama doesn't have the model \"{}\". Pull it first.", t.model),
        404 => format!("the AI service doesn't know this address or model ({said})"),
        402 => format!("the AI account is out of credit ({said})"),
        429 => format!("the AI service says to slow down ({said})"),
        _ => format!("the AI service answered with error {status} ({said})"),
    };
    match status {
        // Waiting can help, or at least there is no point in hammering.
        401..=404 | 408 | 429 | 500..=599 => anyhow::Error::new(Busy { wait, hung: false }).context(text),
        _ => anyhow::anyhow!(text),
    }
}

/// "localhost:1234", "https://host/v1" or a full address all work.
fn chat_url(raw: &str) -> String {
    let u = raw.trim().trim_end_matches('/');
    let u = if u.contains("://") { u.to_string() } else { format!("http://{u}") };
    if u.ends_with("/chat/completions") {
        return u;
    }
    let bare = !u.split_once("://").is_some_and(|(_, rest)| rest.contains('/'));
    if bare { format!("{u}/v1/chat/completions") } else { format!("{u}/chat/completions") }
}

/// A server on this computer or the home network, such as LM Studio: one graphics card, so one question at a time.
pub fn at_home(url: &str) -> bool {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    let host = match host.strip_prefix('[') { Some(v6) => v6.split(']').next().unwrap_or_default(), None => host.split(':').next().unwrap_or_default() };
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local(),
        Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
        Err(_) => !host.is_empty() && (!host.contains('.') || [".local", ".lan", ".home.arpa", ".internal"].iter().any(|e| host.to_lowercase().ends_with(e))),
    }
}

fn base(raw: &str, default: &str) -> String {
    let u = raw.trim().trim_end_matches('/');
    match u { "" => default.into(), u if u.contains("://") => u.into(), u => format!("http://{u}") }
}

/// Structured output wants every object closed and every field required; some limits aren't supported everywhere.
pub fn strict(schema: &Value) -> Value {
    match schema {
        Value::Object(m) => {
            let mut out: Map<String, Value> = m.iter().filter(|(k, v)| !(matches!(k.as_str(), "minimum" | "maximum" | "minLength" | "maxLength" | "maxItems" | "minItems") && v.is_number())).map(|(k, v)| (k.clone(), strict(v))).collect();
            if let Some(Value::Object(props)) = out.get("properties").cloned() && out.get("type").is_some_and(|t| t == "object") {
                out.insert("additionalProperties".into(), false.into());
                out.insert("required".into(), props.keys().cloned().collect::<Vec<_>>().into());
            }
            Value::Object(out)
        }
        Value::Array(a) => a.iter().map(strict).collect(),
        v => v.clone(),
    }
}

/// Models that let thinking be switched off outright; the others get the lowest effort.
fn can_stop_thinking(model: &str) -> bool {
    ["claude-haiku-5-5", "claude-sonnet-5", "claude-opus-5", "claude-opus-4-8", "claude-opus-4-7"].iter().any(|m| model.strip_prefix(m).is_some_and(|rest| rest.is_empty() || rest.starts_with("-20")))
}

/// The request at a level of plainness: 0 with everything, higher ones without what older servers reject.
fn request(t: &Target, p: &Prompt, level: usize) -> (String, Value) {
    let messages = json!([{ "role": "system", "content": p.system }, { "role": "user", "content": p.user }]);
    match t.kind {
        Kind::Ollama => {
            let mut b = json!({
                "model": t.model, "messages": messages, "stream": false, "think": false, "keep_alive": "30m",
                "options": { "temperature": 0, "num_ctx": t.context, "num_predict": p.max_tokens },
            });
            if let Some(s) = p.schema {
                b["format"] = s.clone();
            }
            (format!("{}/api/chat", base(&t.url, "http://127.0.0.1:11434")), b)
        }
        Kind::OpenAi | Kind::Local => {
            let official = t.url.contains("api.openai.com");
            let thinks = official && (t.model.starts_with("gpt-5") || t.model.starts_with('o'));
            let mut b = json!({ "model": if t.model.is_empty() { "default" } else { &t.model }, "messages": messages });
            b[if official { "max_completion_tokens" } else { "max_tokens" }] = (p.max_tokens + if thinks { THINKING_ROOM } else { 0 }).into();
            if level <= 1 {
                if thinks {
                    b["reasoning_effort"] = "low".into();
                } else {
                    b["temperature"] = 0.into();
                }
                if !official {
                    b["chat_template_kwargs"] = json!({ "enable_thinking": false });
                    // LM Studio ignores the line above and only listens to this. Others know no "none" and refuse it, hence a level of its own.
                    if level == 0 && t.kind == Kind::OpenAi {
                        b["reasoning_effort"] = "none".into();
                    }
                }
            }
            match (p.schema, level) {
                (Some(s), 0..=2) => b["response_format"] = json!({ "type": "json_schema", "json_schema": { "name": "answer", "strict": true, "schema": strict(s) } }),
                (Some(_), 3) => b["response_format"] = json!({ "type": "json_object" }),
                _ => {}
            }
            (chat_url(if t.url.is_empty() { "https://api.openai.com" } else { &t.url }), b)
        }
        Kind::Anthropic => {
            let mut b = json!({ "model": t.model, "max_tokens": p.max_tokens + THINKING_ROOM, "system": p.system, "messages": [{ "role": "user", "content": p.user }] });
            let mut out = Map::new();
            if level == 0 {
                out.insert("effort".into(), "low".into());
                if can_stop_thinking(&t.model) {
                    b["thinking"] = json!({ "type": "disabled" });
                }
            }
            if let Some(s) = p.schema.filter(|_| level < 2) {
                out.insert("format".into(), json!({ "type": "json_schema", "schema": strict(s) }));
            }
            if !out.is_empty() {
                b["output_config"] = out.into();
            }
            (format!("{}/v1/messages", base(&t.url, ANTHROPIC).trim_end_matches("/v1")), b)
        }
    }
}

fn read(t: &Target, v: &Value) -> Result<String> {
    let (text, end) = match t.kind {
        Kind::Ollama => (v["message"]["content"].as_str().unwrap_or("").to_string(), v["done_reason"].as_str().unwrap_or("stop")),
        Kind::OpenAi | Kind::Local => (v["choices"][0]["message"]["content"].as_str().unwrap_or("").to_string(), v["choices"][0]["finish_reason"].as_str().unwrap_or("stop")),
        Kind::Anthropic => (
            v["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<String>(),
            v["stop_reason"].as_str().unwrap_or(""),
        ),
    };
    match end {
        "length" | "max_tokens" | "model_context_window_exceeded" => anyhow::bail!("the AI's answer was cut off"),
        "refusal" | "content_filter" => anyhow::bail!("the AI declined to answer"),
        "schema_enforcement_failed" => anyhow::bail!("the AI's answer didn't have the right form"),
        _ => {}
    }
    // Some servers leave the thinking in the text.
    let text = text.rsplit_once("</think>").map_or(text.as_str(), |(_, rest)| rest).trim().to_string();
    anyhow::ensure!(!text.is_empty(), "the AI's answer was empty");
    Ok(text)
}

/// The JSON object in an answer, also when it came wrapped in words or a code block.
pub fn json_in(text: &str) -> Result<Value> {
    if let Ok(v) = serde_json::from_str::<Value>(text) && v.is_object() {
        return Ok(v);
    }
    let cut = text.find('{').zip(text.rfind('}')).filter(|(a, b)| a < b).map(|(a, b)| &text[a..=b]).context("the AI didn't answer in JSON")?;
    serde_json::from_str(cut).context("the AI's JSON was broken")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(chat_url("localhost:1234"), "http://localhost:1234/v1/chat/completions");
        assert_eq!(chat_url("https://openrouter.ai/api/v1/"), "https://openrouter.ai/api/v1/chat/completions");
        assert_eq!(chat_url("https://x.y/v1/chat/completions"), "https://x.y/v1/chat/completions");
    }

    #[test]
    fn thinking_is_off_where_it_can_be() {
        let t = |m: &str| Target { kind: Kind::Anthropic, url: String::new(), key: "k".into(), model: m.into(), context: 8192, timeout: Duration::from_secs(1) };
        let p = Prompt { system: "s", user: "u", schema: None, max_tokens: 10 };
        assert_eq!(request(&t("claude-haiku-5-5"), &p, 0).1["thinking"]["type"], "disabled");
        for m in ["claude-opus-5-6", "claude-sonnet-5-6", "claude-sonnet-5-5"] {
            let b = request(&t(m), &p, 0).1;
            assert!(b.get("thinking").is_none() && b["output_config"]["effort"] == "low", "{m}");
        }
        assert!(request(&t("claude-haiku-4-5"), &p, 1).1.get("output_config").is_none());
    }

    #[test]
    fn lm_studio_is_told_not_to_think_in_its_own_way() {
        let t = |kind, url: &str| Target { kind, url: url.into(), key: String::new(), model: "gemma-4".into(), context: 8192, timeout: Duration::from_secs(1) };
        let p = Prompt { system: "s", user: "u", schema: None, max_tokens: 10 };
        let effort = |kind, url: &str, level| request(&t(kind, url), &p, level).1.get("reasoning_effort").cloned();
        assert_eq!(effort(Kind::OpenAi, "http://localhost:1234/v1", 0), Some("none".into()));
        // A server that refuses the word still gets the other switch.
        let plainer = request(&t(Kind::OpenAi, "http://localhost:1234/v1"), &p, 1).1;
        assert!(plainer.get("reasoning_effort").is_none() && plainer["chat_template_kwargs"]["enable_thinking"] == false);
        assert_eq!((effort(Kind::OpenAi, "https://api.openai.com/v1", 0), effort(Kind::Local, "http://127.0.0.1:9", 0)), (None, None));
    }

    #[test]
    fn knows_a_server_at_home() {
        for u in ["http://localhost:1234/v1", "localhost:1234", "http://10.0.0.5:9", "192.168.1.4", "http://[::1]:1234/v1", "http://tower:1234", "http://gpu.local/v1"] {
            assert!(at_home(u), "{u}");
        }
        for u in ["", "https://api.openai.com/v1", "https://openrouter.ai/api/v1", "http://8.8.8.8:1234"] {
            assert!(!at_home(u), "{u}");
        }
    }

    #[test]
    fn json_is_found_in_chatter() {
        assert_eq!(json_in("Sure!\n```json\n{\"a\":1}\n```").unwrap()["a"], 1);
        assert!(json_in("no").is_err());
    }

    #[test]
    fn schemas_are_closed() {
        let s = strict(&json!({ "type": "object", "properties": { "same": { "type": "integer", "minimum": 0, "maximum": 3 }, "l": { "type": "array", "items": { "type": "object", "properties": { "a": {} } } } } }));
        assert_eq!(s["properties"]["same"], json!({ "type": "integer" }));
        assert_eq!(s["required"], json!(["l", "same"]));
        assert_eq!(s["properties"]["l"]["items"]["additionalProperties"], false);
    }
}
