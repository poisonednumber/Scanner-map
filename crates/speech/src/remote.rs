//! The two request formats every supported service speaks: whisper.cpp's own and OpenAI's.

use anyhow::{Context, Result, anyhow, bail};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;
use sm_core::config;
use std::time::Duration;

const ATTEMPTS: u32 = 4;
/// Whisper listens to 30 seconds whatever a call's length. One second is 50 steps of its window.
const WINDOW: i64 = 1500;
const STEPS_PER_S: i64 = 50;
/// Room behind the last word. Cut closer, it starts repeating itself.
const SPARE_STEPS: i64 = 200;
const SMALLEST_WINDOW: i64 = 512;

/// How much of the window a call needs, when less than all of it. On a small graphics card this takes a half to two thirds off the wait.
fn window(duration_ms: i64) -> Option<i64> {
    let steps = (duration_ms * STEPS_PER_S / 1000 + SPARE_STEPS).max(SMALLEST_WINDOW);
    (steps < WINDOW).then_some(steps)
}

fn length_ms(wav: &[u8]) -> i64 {
    (wav.len() as i64 - 44).max(0) / 32
}

/// One stretch of recognised speech.
#[derive(Debug, Clone, Default)]
pub(crate) struct Piece {
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// The engine's own doubt that this is speech.
    pub no_speech: f32,
    pub confidence: f32,
    pub words: Vec<Word>,
}
impl Piece {
    /// Unsure what was said and whether anything was: noise.
    pub fn is_speech(&self) -> bool {
        !(self.no_speech > 0.8 && self.confidence < 0.4) && self.confidence > 0.12
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Word {
    /// With its leading space, if any.
    pub text: String,
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Heard {
    pub pieces: Vec<Piece>,
}

pub(crate) enum Failure {
    /// Trying again may help, after the time the service asked for.
    Retry(anyhow::Error, Option<Duration>),
    TimedOut,
    Final(anyhow::Error),
}
impl Failure {
    pub fn reason(self) -> anyhow::Error {
        match self {
            Self::Retry(e, _) | Self::Final(e) => e,
            Self::TimedOut => anyhow!("The speech service took too long to answer."),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Format {
    Whisper,
    OpenAi { model: String },
}

pub(crate) struct Api {
    url: reqwest::Url,
    key: String,
    language: String,
    format: Format,
    /// Listen to all of it, voice or not. For trying the engine out.
    pub everything: bool,
    /// Ask when each word was said. iCAD Transcribe does such calls one after another instead of together, which takes about
    /// four times as long; without, the words are spread over their sentence.
    word_times: bool,
}

fn endpoint(base: &str, path: &str) -> Result<reqwest::Url> {
    let base = base.trim().trim_end_matches('/');
    let base = if base.contains("://") { base.to_string() } else { format!("http://{base}") };
    let full = if base.ends_with(path) { base } else { format!("{base}{path}") };
    let url = reqwest::Url::parse(&full).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some());
    url.context("The speech service address isn't valid. It should look like http://192.168.1.20:8080")
}

impl Api {
    pub fn whisper(url: &str, key: &str, language: &str) -> Result<Self> {
        Ok(Self { url: endpoint(url, "/inference")?, key: key.into(), language: language.into(), format: Format::Whisper, everything: false, word_times: true })
    }

    pub fn from_config(cfg: &config::Speech) -> Result<Self> {
        let (address, model) = match cfg.provider.as_str() {
            "whisper_server" if cfg.url.trim().is_empty() => bail!("Enter the address of the whisper server, like http://192.168.1.20:8080"),
            "whisper_server" => return Self::whisper(&cfg.url, &cfg.api_key, &cfg.language),
            "openai" => ("https://api.openai.com", "whisper-1"),
            "icad" => ("http://127.0.0.1:9912", "large"),
            other => bail!("Unknown speech provider \"{other}\". Pick one in Settings."),
        };
        let base = if cfg.url.trim().is_empty() { address } else { cfg.url.trim().trim_end_matches('/') };
        // People paste the address with or without /v1, or the whole thing.
        let versioned = base.ends_with("/transcriptions") || base.rsplit('/').next().is_some_and(|p| p.starts_with('v') && p[1..].parse::<u32>().is_ok());
        let url = endpoint(base, if versioned { "/audio/transcriptions" } else { "/v1/audio/transcriptions" })?;
        let model = if cfg.remote_model.trim().is_empty() { model } else { cfg.remote_model.trim() };
        Ok(Self { url, key: cfg.api_key.trim().into(), language: cfg.language.clone(), format: Format::OpenAi { model: model.into() }, everything: false, word_times: cfg.provider != "icad" })
    }

    pub fn name(&self) -> String {
        match &self.format {
            Format::Whisper => "whisper server".into(),
            Format::OpenAi { model } => model.clone(),
        }
    }

    fn form(&self, wav: Vec<u8>, prompt: &str, detailed: bool) -> Result<Form> {
        let window = window(length_ms(&wav)).filter(|_| self.format == Format::Whisper);
        let mut form = Form::new().part("file", Part::bytes(wav).file_name("call.wav").mime_str("audio/wav")?).text("temperature", "0");
        if !prompt.is_empty() {
            form = form.text("prompt", prompt.to_string());
        }
        // Only the whisper server understands "auto"; the others detect when nothing is said.
        if !self.language.is_empty() && (self.language != "auto" || self.format == Format::Whisper) {
            form = form.text("language", self.language.clone());
        }
        form = form.text("response_format", if detailed { "verbose_json" } else { "json" });
        if let Some(steps) = window {
            form = form.text("audio_ctx", steps.to_string());
        }
        if self.everything && self.format == Format::Whisper {
            form = form.text("vad", "false");
        }
        if let Format::OpenAi { model } = &self.format {
            form = form.text("model", model.clone());
            if detailed {
                form = form.text("timestamp_granularities[]", "segment");
                if self.word_times {
                    form = form.text("timestamp_granularities[]", "word");
                }
            }
        }
        Ok(form)
    }

    pub async fn ask(&self, http: &reqwest::Client, wav: Vec<u8>, prompt: &str, wait: Duration) -> Result<Heard, Failure> {
        // The gpt-4o models only give plain text.
        let detailed = !matches!(&self.format, Format::OpenAi { model } if model.contains("transcribe"));
        match self.ask_once(http, wav.clone(), prompt, wait, detailed).await {
            // As do some compatible servers.
            Err(Failure::Final(e)) if detailed && matches!(self.format, Format::OpenAi { .. }) && e.is::<BadRequest>() => self.ask_once(http, wav, prompt, wait, false).await,
            other => other,
        }
    }

    async fn ask_once(&self, http: &reqwest::Client, wav: Vec<u8>, prompt: &str, wait: Duration, detailed: bool) -> Result<Heard, Failure> {
        let duration_ms = length_ms(&wav);
        let mut request = http.post(self.url.clone()).timeout(wait).multipart(self.form(wav, prompt, detailed).map_err(Failure::Final)?);
        if !self.key.is_empty() {
            request = request.bearer_auth(&self.key);
        }
        let place = self.url.host_str().unwrap_or("the speech service").to_string();
        let response = match request.send().await {
            Ok(r) => r,
            Err(e) if e.is_timeout() && !e.is_connect() => return Err(Failure::TimedOut),
            Err(e) => return Err(Failure::Retry(anyhow!(e.without_url()).context(format!("Couldn't reach the speech service at {place}. Check that it is running and the address is right")), None)),
        };
        let status = response.status();
        if status.is_success() {
            let body = match response.bytes().await {
                Ok(b) => b,
                Err(e) if e.is_timeout() => return Err(Failure::TimedOut),
                Err(e) => return Err(Failure::Retry(anyhow!(e.without_url()), None)),
            };
            return parse(&body, duration_ms).map_err(Failure::Final);
        }
        let after = response.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok()).map(Duration::from_secs);
        let said = message(&response.bytes().await.unwrap_or_default());
        Err(match status.as_u16() {
            401 | 403 => Failure::Final(anyhow!("The speech service refused the API key. Check it in Settings.")),
            400 | 422 => Failure::Final(anyhow!(BadRequest(said))),
            404 => Failure::Final(anyhow!("The speech service at {place} has no transcription at this address. Check the address and model name. {said}")),
            429 if said.contains("quota") => Failure::Final(anyhow!("The speech service says its quota is used up: {said}")),
            408 | 429 | 500.. => Failure::Retry(anyhow!("The speech service is busy or failing ({status}). {said}"), after),
            _ => Failure::Final(anyhow!("The speech service answered {status}. {said}")),
        })
    }

    /// For services elsewhere: waits out short interruptions.
    pub async fn ask_patiently(&self, http: &reqwest::Client, wav: Vec<u8>, prompt: &str, wait: Duration) -> Result<Heard> {
        let mut last = anyhow!("The speech service took too long to answer.");
        for attempt in 0..ATTEMPTS {
            match self.ask(http, wav.clone(), prompt, wait).await {
                Ok(heard) => return Ok(heard),
                Err(Failure::Final(e)) => return Err(e),
                Err(Failure::TimedOut) if attempt >= 1 => return Err(anyhow!("The speech service took too long to answer.")),
                Err(Failure::TimedOut) => {}
                Err(Failure::Retry(e, after)) => {
                    last = e;
                    if attempt + 1 < ATTEMPTS {
                        tokio::time::sleep(after.unwrap_or(Duration::from_millis(500 << (attempt * 2))).min(Duration::from_secs(30))).await;
                    }
                }
            }
        }
        Err(last)
    }
}

#[derive(Debug)]
struct BadRequest(String);
impl std::fmt::Display for BadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The speech service didn't accept the request. {}", self.0)
    }
}
impl std::error::Error for BadRequest {}

/// The reason inside an error reply, short enough to show.
fn message(body: &[u8]) -> String {
    let json: Option<serde_json::Value> = serde_json::from_slice(body).ok();
    let text = json.as_ref().and_then(|v| v.pointer("/error/message").or(v.get("error")).or(v.get("detail")).or(v.get("message"))?.as_str().map(String::from));
    text.unwrap_or_else(|| if body.starts_with(b"<") { String::new() } else { String::from_utf8_lossy(body).into_owned() }).chars().take(200).collect()
}

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    text: String,
    #[serde(default)]
    segments: Option<Vec<ReplySegment>>,
    /// OpenAI lists words beside the segments, whisper.cpp inside them.
    #[serde(default)]
    words: Option<Vec<ReplyWord>>,
    #[serde(default)]
    error: Option<serde_json::Value>,
}
#[derive(Deserialize)]
struct ReplySegment {
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
    #[serde(default)]
    text: String,
    #[serde(default)]
    avg_logprob: Option<f32>,
    #[serde(default)]
    no_speech_prob: Option<f32>,
    #[serde(default)]
    words: Option<Vec<ReplyWord>>,
}
#[derive(Deserialize)]
struct ReplyWord {
    #[serde(default)]
    word: String,
    #[serde(default)]
    start: f64,
    #[serde(default)]
    end: f64,
}

fn ms(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn parse(body: &[u8], duration_ms: i64) -> Result<Heard> {
    let reply: Reply = serde_json::from_slice(body).context("The speech service's answer wasn't understood. Check that the address is a transcription service")?;
    if let Some(e) = reply.error.filter(|e| !e.is_null()) {
        bail!("The speech service reported: {}", e.as_str().map_or_else(|| e.to_string(), String::from).chars().take(200).collect::<String>());
    }
    // Words listed on their own have no leading spaces.
    let loose: Vec<Word> = reply.words.unwrap_or_default().into_iter().map(|w| Word { text: format!(" {}", w.word.trim()), start_ms: ms(w.start), end_ms: ms(w.end) }).collect();
    let mut pieces: Vec<Piece> = reply.segments.unwrap_or_default().into_iter().map(|s| {
        let (start_ms, end_ms) = (ms(s.start), ms(s.end));
        let own = s.words.unwrap_or_default().into_iter().map(|w| Word { text: w.word, start_ms: ms(w.start), end_ms: ms(w.end) }).collect::<Vec<_>>();
        let words = if own.is_empty() { matching(&loose, &s.text, start_ms, end_ms) } else { own };
        Piece { text: s.text, start_ms, end_ms, no_speech: s.no_speech_prob.unwrap_or(0.0), confidence: s.avg_logprob.map_or(0.8, |l| l.exp().clamp(0.0, 1.0)), words }
    }).filter(|p| !p.text.trim().is_empty()).collect();
    if pieces.is_empty() && !reply.text.trim().is_empty() {
        pieces.push(Piece { text: reply.text, start_ms: 0, end_ms: duration_ms, no_speech: 0.0, confidence: 0.8, words: vec![] });
    }
    Ok(Heard { pieces })
}

/// The words of one segment, with the segment's punctuation. None if they don't line up.
fn matching(loose: &[Word], text: &str, start_ms: i64, end_ms: i64) -> Vec<Word> {
    let inside: Vec<&Word> = loose.iter().filter(|w| (start_ms..end_ms).contains(&((w.start_ms + w.end_ms) / 2))).collect();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if inside.len() != tokens.len() {
        return vec![];
    }
    inside.iter().zip(tokens).map(|(w, t)| Word { text: format!(" {t}"), ..(*w).clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn addresses_as_people_type_them() {
        let api = |provider: &str, url: &str| Api::from_config(&config::Speech { provider: provider.into(), url: url.into(), ..Default::default() }).map(|a| a.url.to_string());
        assert_eq!(api("openai", "").unwrap(), "https://api.openai.com/v1/audio/transcriptions");
        for typed in ["http://pc:9000", "http://pc:9000/", "pc:9000/v1", "http://pc:9000/v1/audio/transcriptions"] {
            assert_eq!(api("openai", typed).unwrap(), "http://pc:9000/v1/audio/transcriptions", "{typed}");
        }
        assert_eq!(api("openai", "https://api.groq.com/openai/v1").unwrap(), "https://api.groq.com/openai/v1/audio/transcriptions");
        assert_eq!(api("whisper_server", "10.0.0.5:8080").unwrap(), "http://10.0.0.5:8080/inference");
        assert!(api("whisper_server", "").is_err() && api("openai", "file:///etc").is_err() && api("bogus", "x").is_err());
    }

    #[test]
    fn short_calls_get_a_short_window() {
        assert_eq!((window(0), window(4_000), window(13_000)), (Some(512), Some(512), Some(850)));
        // A call close to the whole window, or longer, needs all of it.
        assert_eq!((window(26_000), window(45_000)), (None, None));
        assert_eq!(length_ms(&vec![0; 44 + 32_000]), 1000);
    }

    #[test]
    fn reads_every_answer_shape() {
        let whisper = br#"{"text":" A b.","segments":[{"start":1.0,"end":2.0,"text":" A b.","avg_logprob":-0.1,"no_speech_prob":0.01,"words":[{"word":" A","start":0.1,"end":0.2}]}]}"#;
        let p = parse(whisper, 3000).unwrap().pieces;
        assert!(p[0].start_ms == 1000 && p[0].words.len() == 1 && (p[0].confidence - 0.905).abs() < 0.01);
        let openai = br#"{"text":"Copy that. Go.","words":[{"word":"Copy","start":0.0,"end":0.4},{"word":"that","start":0.4,"end":0.8},{"word":"Go","start":1.1,"end":1.5}],"segments":[{"start":0.0,"end":1.0,"text":" Copy that."},{"start":1.0,"end":2.0,"text":" Go."}]}"#;
        let p = parse(openai, 3000).unwrap().pieces;
        assert_eq!((p[0].words[1].text.as_str(), p[1].words[0].start_ms), (" that.", 1100));
        assert_eq!(parse(br#"{"text":"Plain"}"#, 3000).unwrap().pieces[0].end_ms, 3000);
        assert!(parse(br#"{"text":""}"#, 0).unwrap().pieces.is_empty());
        assert!(parse(b"<html>", 0).is_err() && parse(br#"{"error":"FFmpeg failed"}"#, 0).is_err());
    }

    /// Answers each request with the next reply and records what was asked.
    async fn service(replies: Vec<(u16, &'static str)>, seen: Arc<Mutex<Vec<String>>>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            for (status, body) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (mut data, mut buffer) = (vec![], vec![0; 65536]);
                loop {
                    let n = socket.read(&mut buffer).await.unwrap_or(0);
                    data.extend_from_slice(&buffer[..n]);
                    // The closing boundary ends the form.
                    if n == 0 || data.ends_with(b"--\r\n") {
                        break;
                    }
                }
                seen.lock().unwrap().push(String::from_utf8_lossy(&data).into_owned());
                let _ = socket.write_all(format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
            }
        });
        address
    }

    #[tokio::test]
    async fn icad_isnt_asked_for_the_time_of_each_word() {
        for (provider, wants_words) in [("icad", false), ("openai", true)] {
            let seen = Arc::new(Mutex::new(vec![]));
            let url = service(vec![(200, r#"{"text":"Engine 5","segments":[{"start":0,"end":1,"text":" Engine 5"}]}"#)], seen.clone()).await;
            let api = Api::from_config(&config::Speech { provider: provider.into(), url, ..Default::default() }).unwrap();
            let heard = api.ask_patiently(&reqwest::Client::new(), vec![0; 100], "", Duration::from_secs(5)).await.unwrap();
            assert_eq!(heard.pieces[0].end_ms, 1000);
            let asked = seen.lock().unwrap()[0].clone();
            assert!(asked.contains("verbose_json") && asked.contains("\r\n\r\nsegment\r\n"));
            assert_eq!(asked.contains("\r\n\r\nword\r\n"), wants_words, "{provider}");
        }
    }

    #[tokio::test]
    async fn retries_and_settles_for_plain_text() {
        let seen = Arc::new(Mutex::new(vec![]));
        let url = service(vec![(503, "busy"), (400, r#"{"error":{"message":"response_format not supported"}}"#), (200, r#"{"text":"Engine 5"}"#), (401, "{}")], seen.clone()).await;
        let api = Api::from_config(&config::Speech { provider: "openai".into(), url, api_key: "k1".into(), ..Default::default() }).unwrap();
        let http = reqwest::Client::new();
        let heard = api.ask_patiently(&http, vec![0; 100], "Main Street", Duration::from_secs(5)).await.unwrap();
        assert_eq!(heard.pieces[0].text, "Engine 5");
        let asked = seen.lock().unwrap().clone();
        assert!(asked[0].contains("verbose_json") && asked[0].contains("Main Street") && asked[0].to_lowercase().contains("authorization: bearer k1") && !asked[2].contains("verbose_json"));
        let e = api.ask_patiently(&http, vec![0; 100], "", Duration::from_secs(5)).await.unwrap_err().to_string();
        assert!(e.contains("API key") && !e.contains("k1"), "{e}");
    }
}
