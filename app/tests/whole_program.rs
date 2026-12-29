//! Starts the real program on an empty folder and uses it the way people and recorders do.

use futures_util::StreamExt;
use reqwest::{Client, Method, StatusCode, multipart::{Form, Part}};
use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Program {
    child: Child,
    base: String,
    http: Client,
    code: String,
    _dir: tempfile::TempDir,
}
impl Drop for Program {
    fn drop(&mut self) {
        drop(self.child.stdin.take()); // cuts the lifeline
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        if !std::thread::panicking() {
            panic!("it didn't stop by itself");
        }
    }
}

impl Program {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // Nothing here may download anything.
        std::fs::write(dir.path().join("config.toml"), "[speech]\nprovider = \"upstream\"\n[geo]\nonline = []\n[updates]\ncheck = false\n[storage]\naudioFormat = \"original\"\n").unwrap();
        Self::start_in(dir).await
    }
    async fn start_in(dir: tempfile::TempDir) -> Self {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let child = Command::new(env!("CARGO_BIN_EXE_scanner-map"))
            .args(["--no-browser", "--port", &port.to_string(), "--data"]).arg(dir.path()).arg("work").stdin(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut p = Self { child, base: format!("http://127.0.0.1:{port}"), http: Client::builder().cookie_store(true).build().unwrap(), code: String::new(), _dir: dir };
        for _ in 0..200 {
            if p.http.get(format!("{}/healthz", p.base)).send().await.is_ok() {
                // Gone once there's an admin.
                p.code = std::fs::read_to_string(p._dir.path().join("setup-code.txt")).unwrap_or_default();
                return p;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it didn't start");
    }
    /// What the launcher does when the program ends to be started again.
    async fn restarted(mut self) -> Self {
        for _ in 0..400 {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert_eq!(status.code(), Some(75), "it asked to be started again");
                return Self::start_in(std::mem::replace(&mut self._dir, tempfile::tempdir().unwrap())).await;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("it didn't restart");
    }
    async fn ask(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut r = self.http.request(method, format!("{}{path}", self.base)).header("x-scanner-map", "1").header("x-setup-code", &self.code);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        (r.status(), r.json().await.unwrap_or(Value::Null))
    }
    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.ask(Method::GET, path, None).await;
        assert_eq!(s, 200, "{path}: {v}");
        v
    }
    async fn post(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.ask(Method::POST, path, Some(body)).await;
        assert_eq!(s, 200, "{path}: {v}");
        v
    }
    async fn admin_with_key(&self) -> String {
        self.post("/api/setup/admin", json!({ "username": "boss", "password": "correct horse" })).await;
        self.post("/api/keys", json!({ "name": "Test" })).await["key"].as_str().unwrap().to_string()
    }
    async fn upload(&self, path: &str, form: Form) -> (StatusCode, String) {
        let r = self.http.post(format!("{}{path}", self.base)).multipart(form).send().await.unwrap();
        (r.status(), r.text().await.unwrap())
    }
    async fn finished(&self, n: usize) -> Vec<Value> {
        for _ in 0..200 {
            let v = self.get("/api/calls").await;
            let list = v["calls"].as_array().unwrap();
            if list.len() >= n && list.iter().all(|c| matches!(c["status"].as_str(), Some("done" | "skipped"))) {
                return list.clone();
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("calls didn't finish: {}", self.get("/api/calls").await);
    }
}

fn now_s() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}
/// One second of a warbling tone, 8 kHz, 16 bit.
fn wav() -> Vec<u8> {
    let data: Vec<u8> = (0..8000).flat_map(|i| (((f64::from(i) * 0.35 + (f64::from(i) * 0.004).sin() * 6.0).sin() * 9000.0) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(8000u32.to_le_bytes());
    w.extend(16000u32.to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    w
}
fn sdrtrunk(key: &str, tg: i64, at: i64) -> Form {
    Form::new().text("key", key.to_string()).text("system", "1").text("dateTime", at.to_string()).text("talkgroup", tg.to_string()).text("source", "716001")
        .text("frequency", "851012500").text("talkerAlias", "E716").text("talkgroupLabel", "FD Disp 7A").text("talkgroupGroup", "Fire").text("systemLabel", "County").text("patches", "[]")
        .part("audio", Part::bytes(wav()).file_name("a.wav").mime_str("audio/wav").unwrap())
}

#[tokio::test]
async fn recorders_can_send_calls_and_people_can_play_them() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let test = Form::new().text("key", key.clone()).text("system", "1").text("test", "1");
    let (s, t) = p.upload("/api/call-upload", test).await;
    assert!(s == 200 && t.to_lowercase().starts_with("incomplete call data: no talkgroup"), "SDRTrunk's test button: {s} {t}");
    assert_eq!(p.upload("/api/call-upload", sdrtrunk("wrong", 101, now_s())).await.0, 401);

    let at = now_s();
    let (s, t) = p.upload("/api/call-upload", sdrtrunk(&key, 101, at)).await;
    assert!(s == 200 && t.contains("Call imported successfully."), "{s} {t}");
    assert!(p.upload("/api/call-upload", sdrtrunk(&key, 101, at)).await.1.contains("duplicate call rejected"));
    assert!(p.upload("/", sdrtrunk(&key, 102, at)).await.1.contains("Call imported"), "the bare address works as well");

    let calls = p.finished(2).await;
    let c = calls.iter().find(|c| c["tgid"] == 101).unwrap();
    assert_eq!((&c["tgLabel"], &c["sources"][0]["radioId"], &c["sources"][0]["alias"]), (&json!("FD Disp 7A"), &json!(716001), &json!("E716")));
    assert_eq!(c["service"], "fire");
    let one = p.get(&format!("/api/calls/{}", c["id"])).await;
    assert!(one["peaks"].as_array().unwrap().iter().any(|v| v.as_i64().unwrap() > 50));
    let r = p.http.get(format!("{}{}", p.base, one["audioUrl"].as_str().unwrap())).header("range", "bytes=0-3").send().await.unwrap();
    assert_eq!((r.status().as_u16(), r.headers()["content-range"].to_str().unwrap().split('/').next().unwrap().to_string()), (206, "bytes 0-3".into()));
    assert_eq!(&r.bytes().await.unwrap()[..], b"RIFF");
    let sources = p.get("/api/sources").await;
    assert_eq!(sources["sources"][0]["state"], "live");
}

#[tokio::test]
async fn of_two_recorders_the_clearer_recording_is_kept() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let at = now_s();
    let heard = |errors: i64| sdrtrunk(&key, 101, at).text("frequencies", json!([{ "freq": 851_012_500, "pos": 0, "len": 1, "errorCount": errors, "spikeCount": 0 }]).to_string());
    assert!(p.upload("/api/call-upload", heard(100)).await.1.contains("Call imported"));
    let signal = async || p.finished(1).await[0]["signal"].clone();
    assert_eq!(signal().await, 90);
    for (errors, kept) in [(80, 90), (10, 99), (90, 99)] {
        assert!(p.upload("/api/call-upload", heard(errors)).await.1.contains("duplicate call rejected"));
        assert_eq!(signal().await, kept, "after a copy with {errors} errors");
    }
    assert_eq!(p.finished(1).await.len(), 1);
}

#[tokio::test]
async fn strangers_cannot_change_or_see_what_they_should_not() {
    let p = Program::start().await;
    // Behind some proxies everything seems to come from this computer, so that alone must not be enough.
    let r = p.http.post(format!("{}/api/setup/admin", p.base)).header("x-scanner-map", "1").json(&json!({ "username": "evil", "password": "password1" })).send().await.unwrap();
    assert_eq!(r.status(), 403);
    p.admin_with_key().await;
    let (s, _) = p.ask(Method::POST, "/api/setup/admin", Some(json!({ "username": "second", "password": "password1" }))).await;
    assert!(s.is_client_error(), "only the first account is free");

    let stranger = Client::new();
    let home = stranger.get(format!("{}/", p.base)).send().await.unwrap();
    assert_ne!(home.status(), 405, "the home page shares its address with uploads");
    let get = |path: &str| stranger.get(format!("{}{path}", p.base)).send();
    assert_eq!(p.get("/api/discord/info").await["message"], "Enter the bot token first.");
    for path in ["/api/config", "/api/discord/info", "/api/keys", "/api/users", "/api/logs", "/api/status", "/api/problems", "/api/backup/latest", "/api/import/found", "/api/alert-rules", "/api/update"] {
        assert_eq!(get(path).await.unwrap().status(), 401, "{path}");
    }
    assert_eq!(get("/api/calls").await.unwrap().status(), 200, "open to look at");
    let mut cfg = p.get("/api/config").await;
    cfg["web"]["access"] = json!("login");
    cfg["ai"]["apiKey"] = json!("top-secret");
    let (s, saved) = p.ask(Method::PUT, "/api/config", Some(cfg)).await;
    assert_eq!((s.as_u16(), &saved["ai"]["apiKey"]), (200, &json!("••••••••")));
    assert_eq!(get("/api/calls").await.unwrap().status(), 401);
    assert_eq!(get("/api/calls/1/audio").await.unwrap().status(), 401);
    assert_eq!(get("/api/ws").await.unwrap().status().as_u16() / 100, 4);

    // Signed in, but from another site's page: no header, no change.
    let r = p.http.post(format!("{}/api/keys", p.base)).json(&json!({ "name": "x" })).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let mut last = 0;
    for _ in 0..25 {
        last = stranger.post(format!("{}/api/login", p.base)).header("x-scanner-map", "1").json(&json!({ "username": "boss", "password": "guess" })).send().await.unwrap().status().as_u16();
        if last == 429 { break } // the count starts over each minute
    }
    assert_eq!(last, 429, "guessing is slowed down");
    let from_elsewhere = Client::new().post(format!("{}/api/login", p.base)).header("x-scanner-map", "1").header("cf-connecting-ip", "8.8.4.4").json(&json!({ "username": "boss", "password": "correct horse" })).send().await.unwrap();
    assert_eq!(from_elsewhere.status(), 200, "someone else's guessing doesn't lock the owner out");
}

#[tokio::test]
async fn alerts_arrive_live() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    p.post("/api/alert-rules", json!({ "name": "Seven A", "enabled": true, "match": { "talkgroups": [{ "systemId": 1, "tgid": 101 }], "emergencyOnly": false }, "channels": [], "sound": true, "cooldownMin": 0 })).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(p.base.replace("http", "ws") + "/api/ws").await.unwrap();
    // An emergency call goes all the way through even without words.
    let call = sdrtrunk(&key, 101, now_s()).text("sources", json!([{ "src": 716001, "pos": 0, "emergency": 1, "time": now_s() }]).to_string());
    assert_eq!(p.upload("/api/call-upload", call).await.0, 200);
    let mut seen = vec![];
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(m)) = ws.next().await {
            if let Ok(v) = serde_json::from_str::<Value>(m.to_text().unwrap_or_default()) {
                seen.push(v["type"].as_str().unwrap().to_string());
                if v["type"] == "alert" {
                    assert_eq!((&v["data"]["ruleName"], &v["data"]["sound"]), (&json!("Seven A"), &json!(true)));
                    break;
                }
            }
        }
    }).await;
    assert_eq!((seen.first().map(String::as_str), seen.last().map(String::as_str)), (Some("call_added"), Some("alert")), "{seen:?}");
    assert_eq!(p.get("/api/alerts").await["alerts"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn calls_can_be_shared_exported_and_deleted_with_a_way_back() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let at = now_s();
    for tg in [101, 102, 103] {
        assert_eq!(p.upload("/api/call-upload", sdrtrunk(&key, tg, at)).await.0, 200);
    }
    let calls = p.finished(3).await;
    let id = |tg: i64| calls.iter().find(|c| c["tgid"] == tg).unwrap()["id"].as_i64().unwrap();
    let system = calls[0]["systemId"].as_i64().unwrap();
    let place = json!({ "lat": 39.0, "lon": -77.0, "label": "8630 Fenton St" });
    for tg in [101, 102] {
        p.post(&format!("/api/calls/{}/place", id(tg)), place.clone()).await;
    }

    // Looking back
    let site = p.get("/api/site").await;
    assert!(site["pushKey"].as_str().unwrap().len() > 80 && site["defaultTheme"] == "auto" && site["streams"] == json!([]), "{site}");
    let spots = p.get("/api/hotspots?hours=1").await;
    assert_eq!((&spots["spots"][0]["label"], &spots["spots"][0]["calls"]), (&json!("8630 Fenton St"), &json!(2)), "{spots}");
    let (from, to) = (at * 1000 - 1000, at * 1000 + 1000);
    assert_eq!(p.get(&format!("/api/replay?from={from}&to={to}")).await["calls"].as_array().unwrap().len(), 2);
    assert_eq!(p.get(&format!("/api/map?from={to}&to={}", to + 1)).await["calls"], json!([]));
    assert_eq!(p.get("/api/heat?priority=p1").await["points"], json!([]), "none of them is urgent");
    let csv = p.http.get(format!("{}/api/export?format=csv&tgid=101", p.base)).send().await.unwrap().text().await.unwrap();
    assert!(csv.lines().count() == 2 && csv.contains(",E716,") && csv.contains(",39,-77,"), "{csv}");

    // One call for someone without an account, and only that one
    let mut cfg = p.get("/api/config").await;
    cfg["web"]["access"] = json!("login");
    p.ask(Method::PUT, "/api/config", Some(cfg)).await;
    let url = p.post("/api/share", json!({ "callId": id(101), "days": 1 })).await["url"].as_str().unwrap().to_string();
    let token = url.rsplit('/').next().unwrap();
    let stranger = Client::new();
    let get = |path: String| stranger.get(format!("{}{path}", p.base)).send();
    let v: Value = get(format!("/api/shared/{token}")).await.unwrap().json().await.unwrap();
    assert_eq!(v["call"]["id"], id(101));
    assert_eq!(get(format!("/api/shared/{token}/audio/{}", id(101))).await.unwrap().status(), 200);
    assert_eq!(get(format!("/api/shared/{token}/audio/{}", id(102))).await.unwrap().status(), 404);
    assert_eq!(get("/api/shared/guess".into()).await.unwrap().status(), 404);
    for path in ["/api/calls", "/api/export", "/api/replay?from=1&to=2", "/api/hotspots", "/api/purge", "/api/sessions"] {
        assert_eq!(get(path.into()).await.unwrap().status(), 401, "{path}");
    }

    // Deleting and taking it back
    let what = json!({ "dryRun": true, "tg": [format!("{system}:101"), format!("{system}:102")] });
    let look = p.post("/api/purge", what.clone()).await;
    assert_eq!((&look["calls"], &look["batch"]), (&json!(2), &Value::Null));
    assert_eq!(p.finished(3).await.len(), 3, "only looked");
    let mut real = what;
    real["dryRun"] = json!(false);
    let batch = p.post("/api/purge", real).await["batch"].clone();
    assert_eq!(p.get("/api/calls").await["calls"].as_array().unwrap().len(), 1);
    assert_eq!(get(format!("/api/shared/{token}")).await.unwrap().status(), 404, "a deleted call isn't shared any more");
    assert_eq!(p.get("/api/purge").await["undo"]["batch"], batch);
    assert_eq!(p.post("/api/purge/undo", json!({ "batch": batch })).await["calls"], 2);
    let back = p.get(&format!("/api/calls/{}", id(101))).await;
    assert_eq!((&back["placement"]["label"], &back["sources"][0]["alias"]), (&json!("8630 Fenton St"), &json!("E716")));
    let audio = p.http.get(format!("{}/api/calls/{}/audio", p.base, id(101))).send().await.unwrap();
    assert_eq!(audio.status(), 200, "the audio waited too");

    // Sign-ins
    let other = Client::builder().cookie_store(true).build().unwrap();
    other.post(format!("{}/api/login", p.base)).header("x-scanner-map", "1").json(&json!({ "username": "boss", "password": "correct horse" })).send().await.unwrap();
    assert_eq!(other.get(format!("{}/api/calls", p.base)).send().await.unwrap().status(), 200);
    let list = p.get("/api/sessions").await;
    let theirs = list["sessions"].as_array().unwrap().iter().find(|s| s["current"] == false).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(p.ask(Method::DELETE, &format!("/api/sessions/{theirs}"), None).await.0, 200);
    assert_eq!(other.get(format!("{}/api/calls", p.base)).send().await.unwrap().status(), 401);
    assert_eq!(p.post("/api/ai/pause", json!({ "paused": true })).await["paused"], true);

    // Alerts go only to real push services
    let (s, v) = p.ask(Method::POST, "/api/push", Some(json!({ "endpoint": "https://192.168.1.1/x", "keys": { "p256dh": "a", "auth": "b" } }))).await;
    assert_eq!(s, 400, "{v}");
}

#[tokio::test]
async fn audio_in_s3_survives_an_outage_and_never_shows_the_bucket() {
    let mut s3 = sm_storage::testing::FakeS3::start();
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let mut cfg = p.get("/api/config").await;
    cfg["storage"]["place"] = json!("s3");
    cfg["storage"]["s3"] = serde_json::to_value(s3.settings()).unwrap();
    cfg["storage"]["archive"] = json!({ "enabled": true, "folder": "", "format": "jsonl" });
    let tried = p.post("/api/test/storage", cfg["storage"].clone()).await;
    assert_eq!(tried["ok"], true, "{tried}");
    let (_, saved) = p.ask(Method::PUT, "/api/config", Some(cfg)).await;
    assert_eq!(saved["storage"]["s3"]["secretKey"], "••••••••");
    // Saved again as the browser got it: the secret must still work.
    assert_eq!(p.ask(Method::PUT, "/api/config", Some(saved.clone())).await.0, 200);
    assert_eq!(p.post("/api/test/storage", saved["storage"].clone()).await["ok"], true);

    s3.stop();
    p.upload("/api/call-upload", sdrtrunk(&key, 101, now_s())).await;
    let id = p.finished(1).await[0]["id"].as_i64().unwrap();
    assert_eq!(p.get("/api/storage").await["parked"], 1);
    let endpoint = s3.settings().endpoint;
    let sound = async |range: &str| {
        let r = p.http.get(format!("{}/api/calls/{id}/audio", p.base)).header("range", range).send().await.unwrap();
        let (status, headers) = (r.status().as_u16(), format!("{:?}", r.headers()));
        assert!(!headers.contains("test-bucket") && !headers.contains(&endpoint));
        (status, r.bytes().await.unwrap())
    };
    assert_eq!(sound("bytes=0-3").await, (206, "RIFF".into()), "it plays from here meanwhile");
    // Long enough for it to have tried and failed.
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert_eq!(p.get("/api/storage").await["parked"], 1);

    s3.restart();
    let mut now = Value::Null;
    for _ in 0..900 {
        now = p.get("/api/storage").await;
        if now["parked"] == 0 { break; }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!((&now["parked"], &now["local"]["files"], &now["remote"]["files"], s3.keys().len()), (&json!(0), &json!(0), &json!(1), 1), "{now}");
    // iPhones ask for two bytes first.
    assert_eq!(sound("bytes=0-1").await, (206, "RI".into()));
    assert_eq!(sound("bytes=8-11").await, (206, "WAVE".into()));
    let whole = p.http.get(format!("{}/api/calls/{id}/audio", p.base)).send().await.unwrap().bytes().await.unwrap();
    assert_eq!(whole, wav());
    assert!(!p.get(&format!("/api/calls/{id}")).await["peaks"].as_array().unwrap().is_empty());

    // Home again on request, then deleted everywhere.
    let mut cfg = p.get("/api/config").await;
    cfg["storage"]["place"] = json!("both");
    assert_eq!(p.ask(Method::PUT, "/api/config", Some(cfg)).await.0, 200);
    p.post("/api/storage/move", json!({})).await;
    for _ in 0..200 {
        now = p.get("/api/storage").await;
        if now["local"]["files"] == 1 && now["job"].is_null() { break; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!((&now["local"]["files"], &now["remote"]["files"]), (&json!(1), &json!(1)), "{now}");
    p.ask(Method::DELETE, &format!("/api/calls/{id}"), None).await;
    for _ in 0..200 {
        if s3.keys().is_empty() { break; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(s3.keys().is_empty());
    let stranger = Client::new();
    assert_eq!(stranger.get(format!("{}/api/storage", p.base)).send().await.unwrap().status(), 401);
}

#[tokio::test]
async fn recordings_become_m4a_and_a_link_plays_only_its_own() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let mut settings = p.get("/api/config").await;
    settings["storage"]["audioFormat"] = "m4a".into();
    settings["web"]["access"] = "login".into();
    let (s, v) = p.ask(Method::PUT, "/api/config", Some(settings)).await;
    assert_eq!(s, 200, "{v}");
    let at = now_s();
    p.upload("/api/call-upload", sdrtrunk(&key, 101, at)).await;
    p.upload("/api/call-upload", sdrtrunk(&key, 102, at + 2)).await;
    let ids: Vec<i64> = p.finished(2).await.iter().map(|c| c["id"].as_i64().unwrap()).collect();
    let mut kept = vec![];
    for _ in 0..100 {
        kept = p.http.get(format!("{}/api/calls/{}/audio", p.base, ids[0])).send().await.unwrap().bytes().await.unwrap().to_vec();
        if &kept[4..8] == b"ftyp" { break; }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(&kept[4..8] == b"ftyp" && kept.len() * 3 < wav().len(), "{} bytes", kept.len());

    // Someone without an account, in an iPhone's way.
    let stranger = Client::new();
    let link = sm_server::clip::Key::open(p._dir.path()).unwrap().link(&p.base, &ids).unwrap();
    let get = async |url: &str, range: &str| { let r = stranger.get(url).header("range", range).send().await.unwrap(); (r.status().as_u16(), r.bytes().await.unwrap()) };
    assert_eq!(get(&link, "bytes=4-7").await, (206, "ftyp".into()));
    let both = stranger.get(&link).send().await.unwrap();
    assert_eq!(both.headers()["content-type"], "audio/mp4");
    let ms = sm_audio::decode(&both.bytes().await.unwrap(), "audio/mp4").unwrap().duration_ms();
    assert!((2200..2800).contains(&ms), "both calls in one: {ms}");
    assert_eq!(get(&link.replace(&format!("/clip/{}", ids[0]), "/clip/9"), "bytes=0-1").await.0, 404);
    assert_eq!(get(&format!("{}/api/calls/{}/audio", p.base, ids[0]), "bytes=0-1").await.0, 401);
}

#[tokio::test]
async fn everything_moves_to_a_new_computer() {
    let old = Program::start().await;
    let key = old.admin_with_key().await;
    old.upload("/api/call-upload", sdrtrunk(&key, 101, now_s())).await;
    let call = old.finished(1).await[0]["id"].clone();
    assert_eq!(old.post("/api/backup/picked", json!({ "audio": true, "dryRun": true })).await["recordings"], 1);
    old.post("/api/backup/picked", json!({ "audio": true })).await;
    let mut file = vec![];
    for _ in 0..200 {
        let r = old.http.get(format!("{}/api/backup/picked", old.base)).send().await.unwrap();
        if r.status() == 200 {
            file = r.bytes().await.unwrap().to_vec();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(file.starts_with(b"PK"));

    let new = Program::start().await;
    let send = |code: &str, body: Vec<u8>| new.http.post(format!("{}/api/restore/upload", new.base)).header("x-scanner-map", "1").header("x-setup-code", code).body(body).send();
    assert_eq!(send("wrong", vec![]).await.unwrap().status(), 403, "not for strangers");
    assert_eq!(send(&new.code, b"PK something else".to_vec()).await.unwrap().status(), 200);
    let error = loop {
        let v = new.get("/api/restore?progress=true").await;
        if v["progress"]["running"] == false {
            break v["progress"]["error"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(error.contains("isn't a Scanner Map backup"), "{error}");
    assert_eq!(send(&new.code, file).await.unwrap().status(), 200);

    let new = new.restarted().await;
    let s = new.get("/api/session").await;
    assert_eq!((&s["needsAdmin"], &s["moved"]), (&json!(false), &Value::Null), "nothing about the old computer for strangers");
    new.post("/api/login", json!({ "username": "boss", "password": "correct horse" })).await;
    assert_eq!(new.get("/api/session").await["moved"]["from"]["audio"], 1);
    let one = new.get(&format!("/api/calls/{call}")).await;
    let r = new.http.get(format!("{}{}", new.base, one["audioUrl"].as_str().unwrap())).send().await.unwrap();
    assert_eq!(&r.bytes().await.unwrap()[..4], b"RIFF");
    assert!(new.upload("/api/call-upload", sdrtrunk(&key, 102, now_s())).await.1.contains("Call imported"), "the recorder's key still works");
    new.post("/api/setup/finish", json!({})).await;
    let s = new.get("/api/session").await;
    assert_eq!((&s["moved"], &s["setupComplete"]), (&Value::Null, &json!(true)));
}

#[tokio::test]
async fn fixes_are_kept_to_learn_from_and_only_the_kit_gets_them() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let at = now_s();
    for n in 0..2 {
        let (_, said) = p.upload("/api/call-upload", sdrtrunk(&key, 100 + n, at - 20 + n * 5)).await;
        assert!(said.contains("successfully"), "{said}");
    }
    let calls = p.finished(2).await;
    let id = calls[0]["id"].as_i64().unwrap();
    let fix = |text: &str| json!({ "text": text });
    // Switched off, a fix is a fix and nothing more.
    assert_eq!(p.post(&format!("/api/calls/{id}/transcript"), fix("Engine 5 to 12 Main Street")).await["said"], "saved");
    assert_eq!(p.get("/api/training").await["ready"], 0);
    assert_eq!(p.ask(Method::POST, "/api/training/kit", Some(json!({ "address": p.base }))).await.0, StatusCode::FORBIDDEN);

    let mut c = p.get("/api/config").await;
    c["speech"]["training"]["enabled"] = true.into();
    assert_eq!(p.ask(Method::PUT, "/api/config", Some(c)).await.0, StatusCode::OK);
    assert_eq!(p.post(&format!("/api/calls/{id}/transcript"), fix("Engine 5 to 120 Main Street")).await["said"], "learned");
    assert_eq!(p.get(&format!("/api/calls/{id}")).await["transcript"], "Engine 5 to 120 Main Street");
    assert_eq!(p.ask(Method::POST, "/api/calls/999/transcript", Some(fix("x"))).await.0, StatusCode::NOT_FOUND);
    let list = p.get("/api/training/examples").await;
    let example = list["examples"][0]["id"].as_i64().unwrap();
    assert_eq!((list["examples"].as_array().unwrap().len(), &list["examples"][0]["text"]), (1, &json!("Engine 5 to 120 Main Street")));

    // Nobody else gets at them: not a stranger, not a wrong key.
    let stranger = Client::new();
    let ask = |path: &str, key: &str| stranger.get(format!("{}{path}", p.base)).header("x-training-key", key.to_string()).send();
    for path in ["/api/training", "/api/training/examples", "/api/engines/own", "/api/trainer/plan"] {
        assert_eq!(ask(path, "guess").await.unwrap().status(), StatusCode::UNAUTHORIZED, "{path}");
    }
    let new_kit = || async {
        let zip = p.http.post(format!("{}/api/training/kit", p.base)).header("x-scanner-map", "1").json(&json!({ "address": p.base })).send().await.unwrap().bytes().await.unwrap();
        // Small files are stored packed; the place and key are read back the way the trainer does.
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        assert!(zip.by_name("scanner-map-trainer/train.py").is_ok() && zip.by_name("scanner-map-trainer/Train.bat").is_ok());
        let place: Value = serde_json::from_reader(zip.by_name("scanner-map-trainer/scanner-map.json").unwrap()).unwrap();
        place["key"].as_str().unwrap().to_string()
    };
    let old = new_kit().await;
    let key = new_kit().await;
    assert_eq!(ask("/api/trainer/plan", &old).await.unwrap().status(), StatusCode::UNAUTHORIZED, "a new kit ends the old one");
    let plan: Value = ask("/api/trainer/plan", &key).await.unwrap().json().await.unwrap();
    assert_eq!((&plan["examples"][0]["text"], plan["examples"].as_array().unwrap().len()), (&json!("Engine 5 to 120 Main Street"), 1));
    assert!(plan["source"].as_str().unwrap().starts_with("openai/whisper-") && plan["ggml"]["sha256"].as_str().unwrap().len() == 64);
    assert_eq!(ask(&format!("/api/trainer/examples/{example}"), &key).await.unwrap().bytes().await.unwrap().as_ref(), wav());
    assert_eq!(ask("/api/config", &key).await.unwrap().status(), StatusCode::UNAUTHORIZED, "the key opens nothing else");

    // The trainer sends its model; the admin sees how good it is.
    let mut model = vec![];
    for n in [0x6767_6d6cu32, 51864, 1500, 384, 6, 4, 448, 384, 6, 4, 80, 1] {
        model.extend(n.to_le_bytes());
    }
    let send = |method: Method, path: &str| stranger.request(method, format!("{}{path}", p.base)).header("x-training-key", &key).header("x-scanner-map", "1");
    let r = send(Method::PUT, "/api/trainer/model/trained-a.bin?at=0&total=48").body(model).send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["id"], "own/trained-a.bin");
    let r = send(Method::POST, "/api/trainer/model/trained-a.bin").json(&json!({ "base": "small.en", "before": 0.4, "after": 0.3, "examples": 40, "tested": 9 })).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(p.get("/api/engines/own").await["models"][0]["trained"]["base"], "small.en");
    assert_eq!(p.get("/api/training").await["run"]["model"], "own/trained-a.bin");
    assert_eq!(p.ask(Method::DELETE, "/api/engines/own", Some(json!({ "id": "own/trained-a.bin" }))).await.0, StatusCode::OK);

    // Deleting the call by hand takes its example along.
    assert_eq!(p.ask(Method::DELETE, &format!("/api/calls/{id}"), None).await.0, StatusCode::OK);
    assert_eq!(p.get("/api/training").await["ready"], 0);
}

/// A model that finds the same thing in every call. Also tells the most it was asked at once.
fn pretend_ai() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    let found = json!({ "related": true, "calls": [{ "new_dispatch": true, "type": "Glitter incident", "category": "other", "priority": "p3", "locations": [{ "house_number": "8630", "street": "Fenton Street" }], "units": [{ "name": "Engine 74", "status": "dispatched" }], "summary": "Glitter at 8630 Fenton Street." }] });
    let body = json!({ "choices": [{ "message": { "content": found.to_string() }, "finish_reason": "stop" }] }).to_string();
    let (now, most) = (std::sync::Arc::new(AtomicUsize::new(0)), std::sync::Arc::new(AtomicUsize::new(0)));
    let seen = most.clone();
    std::thread::spawn(move || for mut s in l.incoming().flatten() {
        let (body, now, most) = (body.clone(), now.clone(), most.clone());
        std::thread::spawn(move || {
        let (mut got, mut part) = (vec![], [0; 8192]);
        loop {
            let n = s.read(&mut part).unwrap_or(0);
            got.extend_from_slice(&part[..n]);
            let text = String::from_utf8_lossy(&got).into_owned();
            let Some((head, sent)) = text.split_once("\r\n\r\n") else { if n == 0 { break } else { continue } };
            let want: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
            if n == 0 || sent.len() >= want { break }
        }
        most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        now.fetch_sub(1, SeqCst);
        let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes());
        });
    });
    (url, seen)
}

#[tokio::test]
async fn calls_the_ai_missed_are_read_when_it_is_back() {
    let p = Program::start().await;
    let key = p.admin_with_key().await;
    let mut cfg = p.get("/api/config").await;
    cfg["ai"]["provider"] = json!("openai");
    let (url, most) = pretend_ai();
    cfg["ai"]["url"] = json!(url);
    cfg["ai"]["concurrency"] = json!(4);
    cfg["ai"]["paused"] = json!(true);
    assert_eq!(p.ask(Method::PUT, "/api/config", Some(cfg)).await.0, 200);
    p.post("/api/alert-rules", json!({ "name": "All", "enabled": true, "match": { "talkgroups": [{ "systemId": 1, "tgid": 101 }], "emergencyOnly": false }, "channels": [], "sound": true, "cooldownMin": 0 })).await;
    for (tg, street) in [(101, "Fenton"), (102, "Thayer"), (103, "Cameron"), (104, "Spring"), (105, "Ellsworth")] {
        let call = sdrtrunk(&key, tg, now_s()).text("transcript", format!("Engine 74, respond to 8630 {street} Street for the sparkly thing."));
        assert_eq!(p.upload("/api/call-upload", call).await.0, 200);
    }
    let of = |all: &[Value], tg: i64| all.iter().find(|c| c["tgid"] == tg).unwrap().clone();
    let all = p.finished(5).await;
    assert_ne!(of(&all, 101)["incidentType"], "Glitter incident", "the rules read it");
    let alerts = p.get("/api/alerts").await["alerts"].as_array().unwrap().len();
    // Somebody already looked after this one.
    let theirs = of(&all, 102);
    assert_eq!(p.ask(Method::DELETE, &format!("/api/calls/{}/place", theirs["id"]), None).await.0, 200);

    p.post("/api/ai/pause", json!({ "paused": false })).await;
    let mut now = Value::Null;
    for _ in 0..600 {
        now = of(p.get("/api/calls").await["calls"].as_array().unwrap(), 101);
        if now["incidentType"] == "Glitter incident" && !now["incidentId"].is_null() { break }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(now["incidentType"], "Glitter incident", "{now}");
    assert!(most.load(std::sync::atomic::Ordering::SeqCst) >= 2, "several are read at once");
    let i = p.get(&format!("/api/incidents/{}", now["incidentId"])).await;
    assert!(i.to_string().contains("Glitter incident"), "{i}");
    assert_eq!(of(p.get("/api/calls").await["calls"].as_array().unwrap(), 102)["incidentType"], theirs["incidentType"]);
    assert_eq!(p.get("/api/alerts").await["alerts"].as_array().unwrap().len(), alerts, "old calls alert nobody");
}
