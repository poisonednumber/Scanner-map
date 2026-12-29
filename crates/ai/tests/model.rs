//! The model layer against a pretend server: what is sent, what happens when things go wrong.

use serde_json::{Value, json};
use sm_ai::{Ai, ExtractRequest, Prio};
use sm_core::{Bus, ConfigStore, Service, TalkgroupRole};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Reply = (u16, &'static str, String);
struct Server {
    url: String,
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

/// Answers each request with the next reply; the last one repeats.
async fn server(replies: Vec<Reply>, delay: Duration) -> Server {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let log = seen.clone();
    let (replies, n) = (Arc::new(replies), Arc::new(Mutex::new(0)));
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            let (log, replies, n) = (log.clone(), replies.clone(), n.clone());
            tokio::spawn(async move {
                let mut buf = vec![];
                let (head, body) = loop {
                    let mut part = [0; 8192];
                    let got = s.read(&mut part).await.unwrap_or(0);
                    if got == 0 { return }
                    buf.extend_from_slice(&part[..got]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some((h, b)) = text.split_once("\r\n\r\n") {
                        let want: usize = h.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                        if b.len() >= want { break (h.to_string(), b.to_string()) }
                    }
                };
                log.lock().unwrap().push((head, serde_json::from_str(&body).unwrap()));
                let i = { let mut n = n.lock().unwrap(); *n += 1; (*n - 1).min(replies.len() - 1) };
                tokio::time::sleep(delay).await;
                let (status, extra, body) = &replies[i];
                let _ = s.write_all(format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n{body}", body.len()).as_bytes()).await;
            });
        }
    });
    Server { url, seen }
}

fn ai(provider: &str, url: &str, edit: impl FnOnce(&mut sm_core::config::Ai)) -> (Ai, ConfigStore, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ConfigStore::open(dir.path()).unwrap();
    cfg.update(|c| {
        c.ai.provider = provider.into();
        c.ai.url = url.into();
        c.ai.model = "claude-haiku-5-5".into();
        c.ai.api_key = "secret-key-123".into();
        edit(&mut c.ai);
    }).unwrap();
    let bus = Bus::default();
    (Ai::new(cfg.clone(), sm_engine::Manager::new(dir.path(), bus.clone()), bus), cfg, dir)
}

fn req() -> ExtractRequest {
    ExtractRequest { transcript: "Engine 74, Medic 25, respond to 8630 Fenton Street for the sparkly thing.".into(), service: Service::Fire, role: TalkgroupRole::Dispatch, ..Default::default() }
}
fn form() -> String {
    json!({ "related": true, "calls": [{ "new_dispatch": true, "type": "Glitter incident", "category": "other", "priority": "p3", "locations": [{ "house_number": "8630", "street": "Fenton Street" }], "units": [{ "name": "Engine 99", "status": "on_scene" }], "outcome": "", "summary": "Units sent to Fenton Street." }] }).to_string()
}
fn ollama(text: &str) -> String { json!({ "message": { "content": text }, "done_reason": "stop" }).to_string() }
fn openai(text: &str) -> String { json!({ "choices": [{ "message": { "content": text }, "finish_reason": "stop" }] }).to_string() }
fn claude(text: &str, stop: &str) -> String { json!({ "content": [{ "type": "thinking", "thinking": "" }, { "type": "text", "text": text }], "stop_reason": stop }).to_string() }

#[tokio::test]
async fn every_provider_is_asked_its_own_way() {
    for (provider, reply, path) in [("ollama", ollama(&form()), "POST /api/chat"), ("openai", openai(&form()), "POST /v1/chat/completions"), ("anthropic", claude(&form(), "end_turn"), "POST /v1/messages")] {
        let s = server(vec![(200, "", reply)], Duration::ZERO).await;
        let (ai, _cfg, _dir) = ai(provider, &s.url, |_| {});
        let ex = ai.extract(&req()).await;
        assert_eq!((ex.by.as_str(), ex.incident_type.as_deref()), ("ai", Some("Glitter incident")), "{provider}");
        assert_eq!(ex.units.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["Engine 74", "Medic 25"], "a unit nobody named must go");
        let (head, body) = s.seen.lock().unwrap()[0].clone();
        assert!(head.starts_with(path), "{head}");
        let head = head.to_lowercase();
        match provider {
            "ollama" => assert!(body["think"] == false && body["format"]["type"] == "object" && body["options"]["temperature"] == 0),
            "openai" => assert!(head.contains("authorization: bearer secret-key-123") && body["response_format"]["type"] == "json_schema" && body["chat_template_kwargs"]["enable_thinking"] == false),
            _ => assert!(head.contains("x-api-key: secret-key-123") && head.contains("anthropic-version: 2023-06-01") && body["output_config"]["format"]["type"] == "json_schema" && body.get("temperature").is_none()),
        }
    }
}

#[tokio::test]
async fn picky_servers_get_a_plainer_request_and_it_is_remembered() {
    let no = (400, "", json!({ "error": { "message": "unknown field" } }).to_string());
    let s = server(vec![no.clone(), no.clone(), no, (200, "", openai(&format!("<think>hm</think>```json\n{}\n```", form())))], Duration::ZERO).await;
    let (ai, _cfg, _dir) = ai("openai", &s.url, |_| {});
    assert_eq!(ai.extract(&req()).await.by, "ai");
    assert_eq!(ai.extract(&req()).await.by, "ai");
    let seen = s.seen.lock().unwrap();
    assert_eq!(seen.len(), 5);
    assert_eq!(seen[4].1["response_format"]["type"], "json_object");
}

#[tokio::test]
async fn a_busy_server_gets_a_rest_and_rules_take_over() {
    let s = server(vec![(429, "retry-after: 60\r\n", json!({ "error": "limit for secret-key-123" }).to_string())], Duration::ZERO).await;
    let (ai, cfg, _dir) = ai("openai", &s.url, |_| {});
    for _ in 0..3 {
        let ex = ai.extract(&req()).await;
        assert_eq!((ex.by.as_str(), ex.units.len(), ex.locations.len()), ("rules", 2, 1));
    }
    assert_eq!(s.seen.lock().unwrap().len(), 1, "no hammering");
    let st = ai.status();
    assert_eq!(st.state, "error");
    assert!(!st.detail.contains("secret-key"), "{}", st.detail);
    // New settings get a fresh chance.
    cfg.update(|c| c.ai.model = "other".into()).unwrap();
    assert_eq!(ai.status().state, "ready");
}

#[tokio::test]
async fn bad_answers_slow_answers_and_switches() {
    // Refusal, then a cut-off answer: rules, but the model isn't put to rest for it.
    let s = server(vec![(200, "", claude("", "refusal")), (200, "", claude("{\"rel", "max_tokens")), (200, "", claude(&form(), "end_turn"))], Duration::ZERO).await;
    let (a, cfg, _d) = ai("anthropic", &s.url, |_| {});
    let by = [a.extract(&req()).await.by, a.extract(&req()).await.by, a.extract(&req()).await.by];
    assert_eq!(by, ["rules", "rules", "ai"]);
    cfg.update(|c| c.ai.paused = true).unwrap();
    assert_eq!((a.extract(&req()).await.by.as_str(), a.status().state.as_str()), ("rules", "paused"));
    assert!(a.ask("?", "[#1] x").await.is_err());
    // Nobody listening.
    let (b, _c, _d2) = ai("ollama", "http://127.0.0.1:9", |_| {});
    assert_eq!(b.extract(&req()).await.by, "rules");
    assert!(b.status().detail.contains("Ollama"), "{}", b.status().detail);
}

#[tokio::test]
async fn one_at_a_time_for_local_models() {
    let s = server(vec![(200, "", ollama("{\"same\":1}"))], Duration::from_millis(40)).await;
    let (ai, _cfg, _dir) = ai("ollama", &s.url, |_| {});
    let start = Instant::now();
    let schema = json!({ "type": "object", "properties": { "same": { "type": "integer" } } });
    let jobs: Vec<_> = (0..5).map(|_| { let (ai, schema) = (ai.clone(), schema.clone()); tokio::spawn(async move { ai.json("s", "u", schema, Prio::Normal).await.unwrap()["same"].as_i64() }) }).collect();
    for j in jobs {
        assert_eq!(j.await.unwrap(), Some(1));
    }
    assert!(start.elapsed() >= Duration::from_millis(200));
}

#[tokio::test]
async fn answers_only_name_given_calls() {
    let s = server(vec![(200, "", ollama("A fire on Main #12, and a crash (#77).")), (200, "", ollama(&json!({ "overview": "A fire on Main #12.", "items": [{ "priority": "p1", "title": "Fire on Main", "detail": "Big.", "call": 12 }, { "priority": "p1", "title": "Invented", "detail": "", "call": 77 }] }).to_string()))], Duration::ZERO).await;
    let (ai, _cfg, _dir) = ai("ollama", &s.url, |_| {});
    let lines = "[#12] 10:00 | FD | Main St | fire <b>";
    assert_eq!(ai.ask("What burned?", lines).await.unwrap(), "A fire on Main #12, and a crash.");
    let (overview, items) = ai.summarize(lines).await.unwrap();
    assert!(overview.starts_with("A fire on Main"));
    assert_eq!(items.iter().map(|i| i.call_id).collect::<Vec<_>>(), [Some(12)]);
    assert!(ai.summarize("").await.unwrap().1.is_empty());
}

fn backup(name: &str, url: &str, share: bool) -> sm_core::config::AiBackup {
    sm_core::config::AiBackup { name: name.into(), url: url.into(), model: "small".into(), share, ..Default::default() }
}

#[tokio::test]
async fn backups_step_in_and_only_then() {
    let main = server(vec![(200, "", openai(&form())), (503, "retry-after: 1\r\n", "{}".into()), (200, "", openai(&form()))], Duration::ZERO).await;
    let (second, third) = (server(vec![(200, "", ollama(&form()))], Duration::ZERO).await, server(vec![(200, "", ollama(&form()))], Duration::ZERO).await);
    let broken = server(vec![(503, "", "{}".into())], Duration::ZERO).await;
    let (ai, cfg, _dir) = ai("openai", &main.url, |a| a.backups = vec![backup("Broken", &broken.url, false), backup("Laptop", &second.url, false), backup("Attic", &third.url, false)]);
    let count = |s: &Server| s.seen.lock().unwrap().len();
    assert_eq!((ai.extract(&req()).await.by.as_str(), count(&second), ai.standing_in()), ("ai", 0, None));
    // The main one fails: the same call goes on to the next that works.
    assert_eq!((ai.extract(&req()).await.by.as_str(), count(&second), count(&third)), ("ai", 1, 0));
    assert_eq!((ai.standing_in().as_deref(), ai.status().state.as_str()), (Some("Laptop"), "ready"));
    assert!(ai.trouble().is_some() && ai.status().sources[1].trouble.is_some());
    assert_eq!((ai.extract(&req()).await.by.as_str(), count(&main), count(&second)), ("ai", 2, 2));
    // Back by itself.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!((ai.extract(&req()).await.by.as_str(), count(&main), count(&second), ai.standing_in()), ("ai", 3, 2, None));
    // Off and paused are for all of them.
    cfg.update(|c| c.ai.paused = true).unwrap();
    assert_eq!((ai.extract(&req()).await.by.as_str(), count(&second)), ("rules", 2));
}

#[tokio::test]
async fn sharing_ones_work_at_the_same_time() {
    let (a, b) = (server(vec![(200, "", ollama("{\"x\":1}"))], Duration::from_millis(60)).await, server(vec![(200, "", ollama("{\"x\":1}"))], Duration::from_millis(60)).await);
    let (ai, _cfg, _dir) = ai("ollama", &a.url, |c| c.backups = vec![backup("Other", &b.url, true)]);
    let start = Instant::now();
    let work: Vec<_> = (0..6).map(|_| { let ai = ai.clone(); tokio::spawn(async move { ai.json("s", "u", json!({ "type": "object", "properties": {} }), Prio::Normal).await.unwrap() }) }).collect();
    for w in work { w.await.unwrap(); }
    assert_eq!((a.seen.lock().unwrap().len(), b.seen.lock().unwrap().len()), (3, 3));
    assert!(start.elapsed() < Duration::from_millis(330), "{:?}", start.elapsed());
}

#[tokio::test]
async fn a_call_is_missed_only_when_the_ai_was_away() {
    let good = server(vec![(200, "", openai(&form()))], Duration::ZERO).await;
    let (a, cfg, _d) = ai("openai", &good.url, |c| c.paused = true);
    let ex = a.extract(&req()).await;
    assert!(ex.missed && ex.by == "rules");
    assert!(a.extract_late(&req()).await.missed, "still paused");
    let chatter = ExtractRequest { transcript: "10-4.".into(), ..Default::default() };
    assert!(!a.extract(&chatter).await.missed, "the AI wouldn't have been asked");
    cfg.update(|c| c.ai.paused = false).unwrap();
    let ex = a.extract_late(&req()).await;
    assert!(!ex.missed && ex.by == "ai");
    cfg.update(|c| c.ai.provider = "off".into()).unwrap();
    assert!(!a.extract(&req()).await.missed, "off by choice");

    let down = server(vec![(503, "", "loading".into())], Duration::ZERO).await;
    let (a, _cfg, _d) = ai("openai", &down.url, |_| {});
    assert!(a.extract(&req()).await.missed, "the one that finds out");
    assert!(a.extract(&req()).await.missed, "and those after it");
    let odd = server(vec![(200, "", openai("no idea"))], Duration::ZERO).await;
    let (a, _cfg, _d) = ai("openai", &odd.url, |_| {});
    assert!(!a.extract(&req()).await.missed, "it would say the same again");
}
