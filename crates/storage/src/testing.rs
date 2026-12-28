//! A stand-in for S3 on this computer, for tests: wants the right key name (it doesn't check
//! signatures), keeps objects in memory and can be switched off and on.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sm_core::config::S3;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

pub const BUCKET: &str = "test-bucket";
const KEY: &str = "made-up-key";

type Objects = Arc<Mutex<BTreeMap<String, Bytes>>>;

pub struct FakeS3 {
    address: SocketAddr,
    pub objects: Objects,
    /// Its own runtime: ending it cuts open connections too, as a real outage does.
    server: Option<tokio::runtime::Runtime>,
}
impl FakeS3 {
    pub fn start() -> Self {
        let mut s = Self { address: ([127, 0, 0, 1], 0).into(), objects: Objects::default(), server: None };
        s.restart();
        s
    }
    /// Nothing listens any more; what's stored stays.
    pub fn stop(&mut self) {
        if let Some(r) = self.server.take() {
            r.shutdown_background();
        }
    }
    pub fn restart(&mut self) {
        let l = (0..100).find_map(|_| std::net::TcpListener::bind(self.address).map_err(|_| std::thread::sleep(std::time::Duration::from_millis(50))).ok()).expect("the port is taken");
        self.address = l.local_addr().expect("an address");
        l.set_nonblocking(true).expect("a listener");
        let app = axum::Router::new().route("/{bucket}/{*key}", axum::routing::any(object)).layer(axum::extract::DefaultBodyLimit::disable()).with_state(self.objects.clone());
        let r = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().expect("a runtime");
        r.spawn(async move { axum::serve(tokio::net::TcpListener::from_std(l).expect("a listener"), app).await });
        self.server = Some(r);
    }
    pub fn settings(&self) -> S3 {
        S3 { endpoint: format!("http://{}", self.address), region: "us-east-1".into(), bucket: BUCKET.into(), prefix: "radio".into(), access_key: KEY.into(), secret_key: "made-up-secret".into() }
    }
    pub fn keys(&self) -> Vec<String> {
        self.objects.lock().expect("objects").keys().cloned().collect()
    }
}

impl Drop for FakeS3 {
    fn drop(&mut self) {
        self.stop();
    }
}

fn error(status: StatusCode, code: &str) -> Response {
    (status, format!("<?xml version=\"1.0\"?><Error><Code>{code}</Code><Message>{code}</Message></Error>")).into_response()
}

async fn object(State(all): State<Objects>, Path((bucket, key)): Path<(String, String)>, method: Method, headers: HeaderMap, body: Bytes) -> Response {
    let signed = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()).is_some_and(|a| a.starts_with(&format!("AWS4-HMAC-SHA256 Credential={KEY}/")));
    if !signed {
        return error(StatusCode::FORBIDDEN, "InvalidAccessKeyId");
    }
    if bucket != BUCKET {
        return error(StatusCode::NOT_FOUND, "NoSuchBucket");
    }
    let mut all = all.lock().expect("objects");
    match method {
        Method::PUT => {
            all.insert(key, body);
            ([(header::ETAG, "\"1\"")], "").into_response()
        }
        Method::DELETE => {
            all.remove(&key);
            StatusCode::NO_CONTENT.into_response()
        }
        _ => {
            let Some(data) = all.get(&key).cloned() else { return error(StatusCode::NOT_FOUND, "NoSuchKey") };
            let same = [(header::ETAG, "\"1\"".to_string()), (header::LAST_MODIFIED, "Thu, 01 Jan 2026 00:00:00 GMT".to_string())];
            if method == Method::HEAD {
                return (same, [(header::CONTENT_LENGTH, data.len().to_string())]).into_response();
            }
            let range = headers.get(header::RANGE).and_then(|h| h.to_str().ok()?.strip_prefix("bytes=")?.split_once('-')).and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)));
            match range {
                Some((a, b)) if a < data.len() => {
                    let end = (b + 1).min(data.len());
                    (StatusCode::PARTIAL_CONTENT, same, [(header::CONTENT_RANGE, format!("bytes {a}-{}/{}", end - 1, data.len()))], data.slice(a..end)).into_response()
                }
                _ => (same, data).into_response(),
            }
        }
    }
}
