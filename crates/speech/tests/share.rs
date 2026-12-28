//! Several transcribers at once, with pretend whisper servers.

use sm_audio::Pcm;
use sm_core::{Bus, ConfigStore, config::SpeechHelper};
use sm_speech::{Speech, SpeechHint};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Answers every call with `says` after a while, one at a time like the real one. "" answers with an error.
fn server(says: &'static str, takes_ms: u64) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            let (mut got, mut buf) = (vec![], [0u8; 65_536]);
            let end = loop {
                if let Some(p) = got.windows(4).position(|w| w == b"\r\n\r\n") { break p + 4 }
                match s.read(&mut buf) { Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]), _ => break 0 }
            };
            let head = String::from_utf8_lossy(&got[..end]).to_lowercase();
            let long: usize = head.lines().find_map(|l| l.strip_prefix("content-length: ")?.trim().parse().ok()).unwrap_or(0);
            while got.len() < end + long {
                match s.read(&mut buf) { Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]), _ => break }
            }
            seen.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(takes_ms));
            let (status, body) = if says.is_empty() { ("500 Oops", "{}".to_string()) } else {
                ("200 OK", format!(r#"{{"text":"{says}","segments":[{{"start":0,"end":2,"text":" {says}","avg_logprob":-0.1,"no_speech_prob":0.01}}]}}"#))
            };
            let _ = write!(s, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, count)
}
fn speech(main: &str, helpers: &[(&str, &str)]) -> (Speech, tempfile::TempDir) {
    speech_with(main, helpers, "always", 15)
}
fn speech_with(main: &str, helpers: &[(&str, &str)], when: &str, behind_after_s: u32) -> (Speech, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = ConfigStore::open(dir.path()).unwrap();
    cfg.update(|c| {
        c.speech.provider = "whisper_server".into();
        c.speech.url = main.into();
        c.speech.behind_after_s = behind_after_s;
        c.speech.helpers = helpers.iter().map(|(name, url)| SpeechHelper { when: when.into(), name: (*name).into(), url: (*url).into(), ..Default::default() }).collect();
    }).unwrap();
    (Speech::new(cfg, sm_engine::Manager::new(dir.path(), Bus::default())), dir)
}
fn sound() -> Pcm {
    Pcm { rate: 16_000, samples: (0..64_000).map(|n| (n as f32 * 0.05).sin() * 0.4).collect() }
}
async fn many(s: &Speech, n: usize) -> Vec<String> {
    let work: Vec<_> = (0..n).map(|_| { let s = s.clone(); tokio::spawn(async move { s.transcribe(&sound(), &SpeechHint::default()).await.unwrap().text }) }).collect();
    let mut out = vec![];
    for w in work { out.push(w.await.unwrap()); }
    out
}

/// A call that names a street is heard twice, but not while others are waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_hearing_only_when_there_is_time() {
    let (url, heard) = server("Respond to 200 Sample Street.", 20);
    let (s, _dir) = speech(&url, &[]);
    let hint = SpeechHint { vocabulary: vec!["Sample Street".into()], ..Default::default() };
    s.transcribe(&sound(), &hint).await.unwrap();
    assert_eq!(heard.swap(0, Ordering::Relaxed), 2);
    let work: Vec<_> = (0..12).map(|_| { let (s, hint) = (s.clone(), hint.clone()); tokio::spawn(async move { s.transcribe(&sound(), &hint).await.unwrap().text }) }).collect();
    for w in work {
        assert!(w.await.unwrap().contains("Sample"));
    }
    let n = heard.load(Ordering::Relaxed);
    assert!((12..=18).contains(&n), "{n}");
}

#[tokio::test(flavor = "multi_thread")]
async fn helpers_take_part_of_the_work() {
    let ((a, main), (b, helper)) = (server("Engine five on scene.", 40), server("Engine five on scene.", 40));
    let (s, _dir) = speech(&a, &[("Office PC", &b)]);
    assert!(many(&s, 12).await.iter().all(|t| t.contains("on scene")));
    let (m, h) = (main.load(Ordering::Relaxed), helper.load(Ordering::Relaxed));
    assert!(m >= 3 && h >= 3, "{m} and {h}");
    let shares = s.shares();
    assert_eq!((shares.len(), shares[1].name.as_str(), shares[1].done as usize), (2, "Office PC", h));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spare_helper_steps_in_only_when_calls_wait() {
    let ((a, main), (b, helper)) = (server("Engine five on scene.", 250), server("Engine five on scene.", 10));
    let (s, _dir) = speech_with(&a, &[("Office PC", &b)], "behind", 1);
    many(&s, 3).await;
    assert_eq!((main.load(Ordering::Relaxed), helper.load(Ordering::Relaxed)), (3, 0), "the first one keeps up");
    many(&s, 16).await;
    let (m, h) = (main.load(Ordering::Relaxed) - 3, helper.load(Ordering::Relaxed));
    assert!(m >= 4 && h >= 4 && m + h == 16, "{m} and {h}");
    // The first one is off: no waiting for that.
    let (off, _) = server("", 1);
    let (s, _dir) = speech_with(&off, &[("Office PC", &b)], "behind", 60);
    assert!(many(&s, 6).await.iter().all(|t| t.contains("on scene")));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_lost_when_a_helper_or_the_main_one_is_off() {
    let (good, _) = server("Engine five on scene.", 5);
    let (bad, tries) = server("", 1);
    let (s, _dir) = speech(&good, &[("Broken", &bad), ("Off", "http://127.0.0.1:9")]);
    assert_eq!(many(&s, 10).await.len(), 10);
    assert!(tries.load(Ordering::Relaxed) <= 6, "it's left alone for a while");
    assert!(s.trouble().is_none() && s.shares()[1].trouble.is_some() && s.shares()[0].trouble.is_none());

    let (s, _dir) = speech(&bad, &[("Good", &good)]);
    assert!(many(&s, 6).await.iter().all(|t| t.contains("on scene")));
}
