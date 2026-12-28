//! Saving the background map, against a small made-up map server.

use sm_core::Bus;
use sm_geo::offline::{Cover, Offline};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Default)]
struct Seen {
    all: AtomicUsize,
    now: AtomicUsize,
    most: AtomicUsize,
    named: AtomicUsize,
    broken: AtomicBool,
}

/// Answers every tile with `size` bytes.
async fn server(size: usize) -> (String, Arc<Seen>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let home = format!("http://{}/", l.local_addr().unwrap());
    let (seen, at) = (Arc::new(Seen::default()), home.clone());
    let s = seen.clone();
    tokio::spawn(async move {
        loop {
            let (mut c, _) = l.accept().await.unwrap();
            let (s, home) = (s.clone(), at.clone());
            tokio::spawn(async move {
                let mut buf = vec![0; 4096];
                let n = c.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                s.all.fetch_add(1, Ordering::SeqCst);
                s.named.fetch_add(usize::from(head.contains("user-agent: scanner-map/")), Ordering::SeqCst);
                let now = s.now.fetch_add(1, Ordering::SeqCst) + 1;
                s.most.fetch_max(now, Ordering::SeqCst);
                let tile = head.starts_with("get /tiles/") || head.contains("/planet/v1/");
                let body = if head.starts_with("get /planet ") { format!(r#"{{"tiles":["{home}planet/v1/{{z}}/{{x}}/{{y}}.pbf"]}}"#).into_bytes() } else if tile { vec![7; size] } else { b"{}".to_vec() };
                let status = if tile && s.broken.load(Ordering::SeqCst) { "403 Forbidden" } else { "200 OK" };
                let _ = c.write_all(format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).as_bytes()).await;
                let _ = c.write_all(&body).await;
                s.now.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    (home, seen)
}
fn area(width: f64) -> Cover {
    Cover { boxes: vec![[-72.80, 41.70, -72.80 + width, 41.85]], center: (41.77, -72.7), ..Default::default() }
}

#[tokio::test]
async fn an_area_is_saved_shown_renewed_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (home, seen) = server(50).await;
    let m = Offline::at(&dir.path().join("m.db"), Bus::default(), &home).unwrap();
    let c = area(0.1);
    let before = m.status(&c).unwrap();
    assert!(before.total > 20 && before.saved == 0 && before.due == before.total);
    m.save(&c).await.unwrap();
    let after = m.status(&c).unwrap();
    assert_eq!((after.saved, after.due, after.running), (after.total, 0, false));
    assert_eq!(m.piece("planet/another-version/0/0/0.pbf").unwrap().unwrap(), vec![7; 50]);
    assert!(m.piece("styles/dark").unwrap().is_some() && m.piece("fonts/Noto Sans Bold/0-255.pbf").unwrap().is_some() && m.piece("planet/v1/14/0/0.pbf").unwrap().is_none());
    assert!(seen.most.load(Ordering::SeqCst) <= 4, "at most four at once");
    assert_eq!(seen.named.load(Ordering::SeqCst), seen.all.load(Ordering::SeqCst), "every request says who asks");
    // Pressed again when complete: everything is fetched anew.
    let asked = seen.all.load(Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    m.save(&c).await.unwrap();
    assert!(seen.all.load(Ordering::SeqCst) - asked >= after.total);
    assert_eq!(m.status(&c).unwrap().due, 0);
    // A smaller area drops the rest.
    m.save(&area(0.02)).await.unwrap();
    assert!(m.status(&c).unwrap().saved < after.total);
    m.delete().unwrap();
    assert_eq!(m.status(&c).unwrap().saved, 0);
}

#[tokio::test]
async fn one_press_stays_inside_the_limits_and_the_next_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (home, _) = server(600_000).await;
    let m = Offline::at(&dir.path().join("m.db"), Bus::default(), &home).unwrap();
    let c = area(0.3);
    m.save(&c).await.unwrap();
    let one = m.status(&c).unwrap();
    assert!(one.bytes < 50_000_000 && one.due > 0 && one.saved > 60, "{one:?}");
    m.save(&c).await.unwrap();
    let two = m.status(&c).unwrap();
    assert!(two.saved > one.saved && two.bytes - one.bytes < 50_000_000, "{two:?}");
}

#[tokio::test]
async fn a_wide_area_stops_at_the_number_of_tiles_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let (home, seen) = server(1).await;
    let m = Offline::at(&dir.path().join("m.db"), Bus::default(), &home).unwrap();
    let c = area(6.0);
    m.save(&c).await.unwrap();
    assert!(seen.all.load(Ordering::SeqCst) <= 3_000 && m.status(&c).unwrap().due > 0);
}

#[tokio::test]
async fn a_refusal_keeps_what_was_saved_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let (home, seen) = server(50).await;
    let m = Offline::at(&dir.path().join("m.db"), Bus::default(), &home).unwrap();
    m.save(&area(0.05)).await.unwrap();
    seen.broken.store(true, Ordering::SeqCst);
    let had = m.status(&area(0.1)).unwrap().saved;
    let e = format!("{:#}", m.save(&area(0.1)).await.unwrap_err());
    assert!(e.contains("what was saved is kept"), "{e}");
    assert_eq!(m.status(&area(0.1)).unwrap().saved, had);
    assert!(!m.is_running());
    assert!(m.save(&Cover::default()).await.is_err(), "nothing to cover");
}
