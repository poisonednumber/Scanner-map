//! Alerts on phones and browsers through their own push services (RFC 8030, 8291 and 8292). No account needed.

use crate::auth::Viewer;
use crate::{ApiError, ApiResult, App, S};
use anyhow::{Context, Result, ensure};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Json, Router, routing::{delete, post}};
use base64ct::{Base64UrlUnpadded as B64, Encoding};
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use p256::elliptic_curve::Generate;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sm_core::{Event, Incident, Priority, now_ms};
use std::collections::HashMap;
use std::time::Duration;

const MAX_DEVICES: i64 = 500;
/// Of those, for visitors without an account, so they can't take every place.
const MAX_ANONYMOUS: i64 = 200;
/// Who to contact about these messages; push services ask for one.
const CONTACT: &str = "https://github.com/poisonednumber/Scanner-map";
/// Addresses come from browsers, so only real push services are ever contacted.
const SERVICES: &[&str] = &["fcm.googleapis.com", "updates.push.services.mozilla.com", ".push.apple.com", ".notify.windows.com"];
const TTL_S: u32 = 3600;

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/api/push", post(add)).route("/api/push/{id}", delete(remove)).route("/api/push/{id}/test", post(test))
}

fn known_service(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint).is_ok_and(|u| {
        u.scheme() == "https" && u.port().is_none() && u.username().is_empty() && u.host_str().is_some_and(|h| SERVICES.iter().any(|s| if s.starts_with('.') { h.ends_with(s) } else { h == *s }))
    })
}

/// Our identity towards push services, made on first use. Losing it means every device has to subscribe again.
#[derive(Clone)]
pub struct Keys(SigningKey);
/// Which devices a message is for.
type Wanted = Box<dyn Fn(&Device) -> bool + Send>;

impl Keys {
    pub fn open(data: &std::path::Path) -> Result<Self> {
        let path = data.join("push.key");
        if path.exists() {
            let bytes = std::fs::read(&path)?;
            return Ok(Self(SigningKey::from_slice(&bytes).context("push.key is damaged; delete it to make a new one, then turn alerts on again on each device")?));
        }
        let key = SigningKey::generate();
        std::fs::write(&path, key.to_bytes())?;
        #[cfg(unix)]
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        Ok(Self(key))
    }
    /// What the browser needs to subscribe.
    pub fn public(&self) -> String {
        B64::encode_string(self.0.verifying_key().to_sec1_point(false).as_bytes())
    }
    fn authorization(&self, endpoint: &str, now_s: i64) -> Result<String> {
        let origin = reqwest::Url::parse(endpoint)?.origin().ascii_serialization();
        let part = |v: Value| B64::encode_string(v.to_string().as_bytes());
        let signed = format!("{}.{}", part(json!({ "typ": "JWT", "alg": "ES256" })), part(json!({ "aud": origin, "exp": now_s + 12 * 3600, "sub": CONTACT })));
        let sig: Signature = self.0.sign(signed.as_bytes());
        Ok(format!("vapid t={signed}.{}, k={}", B64::encode_string(&sig.to_bytes()), self.public()))
    }
}

#[derive(Debug, Clone)]
struct Device {
    id: i64,
    endpoint: String,
    p256dh: String,
    auth: String,
    max_priority: Option<Priority>,
    rules: bool,
    /// Alert rules this device leaves out.
    muted: Vec<i64>,
}
impl Device {
    fn wants_rule(&self, rule: i64) -> bool {
        self.rules && !self.muted.contains(&rule)
    }
}
fn seal(d: &Device, text: &str) -> Result<Vec<u8>> {
    let decode = |s: &str| B64::decode_vec(s.trim_end_matches('=')).map_err(|_| anyhow::anyhow!("the browser's key isn't valid"));
    let key = web_push_native::p256::PublicKey::from_sec1_bytes(&decode(&d.p256dh)?).map_err(|_| anyhow::anyhow!("the browser's key isn't valid"))?;
    let auth: [u8; 16] = decode(&d.auth)?.try_into().map_err(|_| anyhow::anyhow!("the browser's key isn't valid"))?;
    web_push_native::encrypt(text.as_bytes().to_vec(), &key, &auth).map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(Debug, PartialEq)]
enum Sent {
    Yes,
    /// The person turned it off, or removed the app.
    Gone,
}
async fn send(http: &reqwest::Client, keys: &Keys, d: &Device, note: &Value, urgent: bool) -> Result<Sent> {
    let body = seal(d, &note.to_string())?;
    let r = http.post(&d.endpoint).header("ttl", TTL_S).header("content-encoding", "aes128gcm").header("content-type", "application/octet-stream")
        .header("urgency", if urgent { "high" } else { "normal" }).header("authorization", keys.authorization(&d.endpoint, now_ms() / 1000)?).body(body).send().await
        .map_err(|e| e.without_url())?;
    let status = r.status();
    if matches!(status.as_u16(), 404 | 410) {
        return Ok(Sent::Gone);
    }
    ensure!(status.is_success(), "the push service answered {status}");
    Ok(Sent::Yes)
}
fn client() -> Result<reqwest::Client> {
    // A redirect could lead away from the services above.
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(15)).redirect(reqwest::redirect::Policy::none()).build()?)
}

async fn devices(app: &App, only: Option<i64>) -> Result<Vec<Device>> {
    // Without open viewing, only people with an account hear anything.
    let open = app.cfg.get().web.access == "open";
    app.db.read_async(move |c| {
        let mut q = c.prepare_cached("SELECT id,endpoint,p256dh,auth,max_priority,rules,muted FROM push_devices WHERE (?1 IS NULL OR id=?1) AND (?2 OR user_id IS NOT NULL)")?;
        Ok(q.query_map(params![only, open], |r| Ok(Device { id: r.get(0)?, endpoint: r.get(1)?, p256dh: r.get(2)?, auth: r.get(3)?, max_priority: Priority::parse(&r.get::<_, String>(4)?), rules: r.get(5)?, muted: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default() }))?.collect::<rusqlite::Result<_>>()?)
    }).await
}

/// About the installation itself, so only for the people who run it.
pub async fn to_admins(app: &App, title: &str, body: &str, url: &str, tag: &str) -> Result<()> {
    let admins: Vec<i64> = app.db.read_async(|c| Ok(c.prepare("SELECT d.id FROM push_devices d JOIN users u ON u.id=d.user_id WHERE u.role='admin'")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)).await?;
    let to: Vec<Device> = devices(app, None).await?.into_iter().filter(|d| admins.contains(&d.id)).collect();
    if !to.is_empty() {
        deliver(app.clone(), client()?, to, json!({ "title": title, "body": body, "url": url, "tag": tag }), true).await;
    }
    Ok(())
}

async fn deliver(app: App, http: reqwest::Client, to: Vec<Device>, note: Value, urgent: bool) {
    futures_util::StreamExt::for_each_concurrent(futures_util::stream::iter(to), 8, |d| {
        let (app, http, note) = (&app, &http, &note);
        async move {
            let sent = send(http, &app.push, &d, note, urgent).await;
            let sql = match &sent {
                Ok(Sent::Yes) => "UPDATE push_devices SET last_ok_at=?2 WHERE id=?1",
                Ok(Sent::Gone) => "DELETE FROM push_devices WHERE id=?1 AND ?2>0",
                Err(e) => return tracing::warn!("An alert didn't reach a device: {e:#}"),
            };
            if let Err(e) = app.db.write_async(move |tx| Ok(tx.execute(sql, params![d.id, now_ms()])?)).await {
                tracing::warn!("Couldn't update a push device: {e:#}");
            }
        }
    }).await;
}

fn incident_note(i: &Incident) -> Value {
    let place = i.address.as_deref().map(|a| format!(" at {a}")).unwrap_or_default();
    json!({ "title": format!("{}{place}", i.incident_type), "body": i.summary.clone().unwrap_or_else(|| i.talkgroups.join(", ")), "url": format!("/incidents/{}", i.id), "tag": format!("incident-{}", i.id) })
}
fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.into() } else { s.chars().take(n - 1).chain(['…']).collect() }
}

/// Sends alerts and important new incidents to the devices that asked, until the program ends.
pub fn start(app: App) -> Result<()> {
    let http = client()?;
    let mut events = app.bus.subscribe();
    tokio::spawn(async move {
        // The priority each incident was last announced with; it's announced again only if it gets more serious.
        let mut told: HashMap<i64, Priority> = HashMap::new();
        loop {
            let (note, urgent, wanted): (Value, bool, Wanted) = match events.recv().await {
                Ok(Event::Alert(a)) => {
                    let url = match (a.incident_id, a.call_id) { (Some(i), _) => format!("/incidents/{i}"), (_, Some(c)) => format!("/calls/{c}"), _ => "/".into() };
                    // Same tag as the incident's own message, so a phone shows one, not two.
                    let tag = a.incident_id.map_or_else(|| format!("alert-{}", a.id), |i| format!("incident-{i}"));
                    (json!({ "title": a.title, "body": cut(&a.body, 300), "url": url, "tag": tag }), true, Box::new(move |d| d.wants_rule(a.rule_id)))
                }
                Ok(Event::IncidentUpdated(i)) if i.closed_at.is_none() && now_ms() - i.opened_at < 1_800_000 => {
                    if told.get(&i.id).is_some_and(|p| *p <= i.priority) {
                        continue;
                    }
                    told.insert(i.id, i.priority);
                    let p = i.priority;
                    (incident_note(&i), p == Priority::P1, Box::new(move |d| d.max_priority.is_some_and(|m| p <= m)))
                }
                Ok(Event::IncidentUpdated(i)) if i.closed_at.is_some() => { told.remove(&i.id); continue }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                _ => continue,
            };
            match devices(&app, None).await {
                Ok(all) => {
                    let to: Vec<Device> = all.into_iter().filter(|d| wanted(d)).collect();
                    if !to.is_empty() {
                        tokio::spawn(deliver(app.clone(), http.clone(), to, note, urgent));
                    }
                }
                Err(e) => tracing::warn!("Couldn't read the push devices: {e:#}"),
            }
        }
    });
    Ok(())
}

#[derive(Deserialize)]
struct BrowserKeys {
    p256dh: String,
    auth: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewDevice {
    endpoint: String,
    keys: BrowserKeys,
    #[serde(default)]
    name: String,
    #[serde(default)]
    max_priority: String,
    #[serde(default = "yes")]
    rules: bool,
    #[serde(default)]
    muted: Vec<i64>,
}
fn yes() -> bool {
    true
}
async fn add(State(app): S, Viewer(user): Viewer, Json(n): Json<NewDevice>) -> ApiResult<Value> {
    if n.endpoint.len() > 2000 || !known_service(&n.endpoint) {
        return Err(ApiError::bad("This browser's push service isn't one Scanner Map knows."));
    }
    if n.muted.len() > 500 {
        return Err(ApiError::bad("That is too many alerts to leave out."));
    }
    if !app.throttle.allow("push-add", 30) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait a minute, then try again."));
    }
    // Random and hard to guess: whoever knows it may change this device's alerts. Browsers count exactly up to 2^53.
    let id = rand::random_range(1..(1i64 << 53));
    let d = Device { id, endpoint: n.endpoint, p256dh: n.keys.p256dh, auth: n.keys.auth, max_priority: Priority::parse(&n.max_priority), rules: n.rules, muted: n.muted };
    seal(&d, "x").map_err(|e| ApiError::bad(format!("{e:#}")))?;
    let name: String = n.name.trim().chars().take(80).collect();
    let id = app.db.write_async(move |tx| {
        let user = user.map(|u| u.id);
        let (all, anonymous): (i64, i64) = tx.query_row("SELECT COUNT(*),COUNT(*)-COUNT(user_id) FROM push_devices WHERE endpoint<>?1", [&d.endpoint], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if all >= MAX_DEVICES || (user.is_none() && anonymous >= MAX_ANONYMOUS) {
            return Ok(None);
        }
        Ok(Some(tx.query_row("INSERT INTO push_devices(id,endpoint,p256dh,auth,name,max_priority,rules,created_at,user_id,muted) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
            ON CONFLICT(endpoint) DO UPDATE SET p256dh=excluded.p256dh,auth=excluded.auth,name=excluded.name,max_priority=excluded.max_priority,rules=excluded.rules,muted=excluded.muted,user_id=excluded.user_id RETURNING id",
            params![d.id, d.endpoint, d.p256dh, d.auth, name, d.max_priority.map(Priority::as_str).unwrap_or_default(), d.rules, now_ms(), user, serde_json::to_string(&d.muted)?], |r| r.get::<_, i64>(0))?))
    }).await?;
    id.map(|id| Json(json!({ "id": id }))).ok_or_else(|| ApiError::bad("Too many devices get alerts already."))
}
async fn remove(State(app): S, _: Viewer, Path(id): Path<i64>) -> ApiResult<Value> {
    app.db.write_async(move |tx| Ok(tx.execute("DELETE FROM push_devices WHERE id=?1", [id])?)).await?;
    Ok(Json(json!({})))
}
async fn test(State(app): S, _: Viewer, Path(id): Path<i64>) -> ApiResult<Value> {
    if !app.throttle.allow(&format!("push-test:{id}"), 5) {
        return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Wait a minute, then try again."));
    }
    let d = devices(&app, Some(id)).await?.pop().ok_or_else(|| ApiError::not_found("device"))?;
    let note = json!({ "title": "Alerts work", "body": "This is how Scanner Map will tell you.", "url": "/", "tag": "test" });
    let r = send(&client()?, &app.push, &d, &note, true).await;
    Ok(Json(match r {
        Ok(Sent::Yes) => json!({ "ok": true, "message": "Sent. It should show up within a few seconds." }),
        Ok(Sent::Gone) => json!({ "ok": false, "message": "This device no longer accepts alerts. Turn them off and on again." }),
        Err(e) => json!({ "ok": false, "message": format!("{e:#}") }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Verifier;

    #[test]
    fn only_real_push_services() {
        for good in ["https://fcm.googleapis.com/fcm/send/x", "https://web.push.apple.com/abc", "https://wns2-by3p.notify.windows.com/w/?token=x"] {
            assert!(known_service(good), "{good}");
        }
        for bad in ["http://fcm.googleapis.com/x", "https://localhost/x", "https://evil.com/fcm.googleapis.com", "https://fcm.googleapis.com.evil.com/x", "https://xpush.apple.com/", "https://fcm.googleapis.com@10.0.0.1/", "https://fcm.googleapis.com:8443/"] {
            assert!(!known_service(bad), "{bad}");
        }
    }

    #[test]
    fn a_browser_can_read_it_and_the_service_can_check_it() {
        let dir = tempfile::tempdir().unwrap();
        let keys = Keys::open(dir.path()).unwrap();
        assert_eq!(keys.public(), Keys::open(dir.path()).unwrap().public(), "kept for next time");
        let browser = p256::SecretKey::generate();
        let auth = [7u8; 16];
        let d = Device { id: 1, endpoint: "https://web.push.apple.com/abc".into(), p256dh: B64::encode_string(browser.public_key().to_sec1_bytes().as_ref()), auth: B64::encode_string(&auth), max_priority: None, rules: true, muted: vec![3] };
        assert!(d.wants_rule(2) && !d.wants_rule(3));
        assert_eq!(web_push_native::decrypt(seal(&d, "Fire").unwrap(), &browser, &auth).unwrap(), b"Fire");
        assert!(seal(&Device { auth: "AAAA".into(), ..d.clone() }, "x").is_err());

        let head = keys.authorization(&d.endpoint, 1000).unwrap();
        let token = head.strip_prefix("vapid t=").unwrap().split(',').next().unwrap();
        let (signed, sig) = token.rsplit_once('.').unwrap();
        keys.0.verifying_key().verify(signed.as_bytes(), &Signature::from_slice(&B64::decode_vec(sig).unwrap()).unwrap()).unwrap();
        let claims: Value = serde_json::from_slice(&B64::decode_vec(signed.split_once('.').unwrap().1).unwrap()).unwrap();
        assert_eq!((claims["aud"].as_str(), claims["exp"].as_i64()), (Some("https://web.push.apple.com"), Some(1000 + 12 * 3600)));
    }
}
