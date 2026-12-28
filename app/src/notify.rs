//! Sending one alert to one place.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sm_core::config::NotifyChannel;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct Message {
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub link: Option<String>,
    pub at: Option<(f64, f64)>,
}

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder().timeout(Duration::from_secs(20)).user_agent(concat!("scanner-map/", env!("CARGO_PKG_VERSION"))).build()?)
}

pub fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.into() } else { s.chars().take(max.saturating_sub(1)).chain(['…']).collect() }
}

/// (address, JSON body, extra headers)
type Request = (String, Value, Vec<(&'static str, String)>);

fn request(c: &NotifyChannel, m: &Message) -> Result<Request> {
    let link = m.link.as_deref().unwrap_or_default();
    let text = if link.is_empty() { m.body.clone() } else { format!("{}\n{link}", m.body) };
    let need = |v: &str, what: &str| -> Result<String> {
        ensure!(!v.trim().is_empty(), "{what} is missing");
        Ok(v.trim().to_string())
    };
    let bearer = || if c.token.is_empty() { vec![] } else { vec![("authorization", format!("Bearer {}", c.token))] };
    Ok(match c.kind.as_str() {
        "discord_webhook" => (need(&c.url, "the webhook address")?, json!({
            "allowed_mentions": { "parse": [] },
            "embeds": [{ "title": cut(&m.title, 250), "description": cut(&m.body, 1500), "url": m.link, "color": if m.urgent { 0xE5484D } else { 0xF2A33A } }],
        }), vec![]),
        "slack" => (need(&c.url, "the webhook address")?, json!({ "text": format!("*{}*\n{}", slack(&m.title), slack(&text)) }), vec![]),
        "ntfy" => {
            // ntfy takes JSON at the server's root, with the topic inside; headers couldn't carry every character.
            let url = need(&c.url, "the topic address")?;
            let (server, topic) = url.trim_end_matches('/').rsplit_once('/').filter(|(s, t)| s.contains("://") && !s.ends_with('/') && !t.is_empty()).context("the address should look like https://ntfy.sh/your-topic")?;
            (server.to_string(), json!({ "topic": topic, "title": m.title, "message": cut(&m.body, 3500), "priority": if m.urgent { 5 } else { 3 }, "click": m.link }), bearer())
        }
        "pushover" => ("https://api.pushover.net/1/messages.json".into(), json!({
            "token": need(&c.token, "the application token")?, "user": need(&c.target, "the user key")?, "title": cut(&m.title, 250), "message": cut(&m.body, 1000), "url": m.link, "priority": i32::from(m.urgent),
        }), vec![]),
        "telegram" => (format!("https://api.telegram.org/bot{}/sendMessage", need(&c.token, "the bot token")?),
            json!({ "chat_id": need(&c.target, "the chat")?, "text": cut(&format!("{}\n{text}", m.title), 4000), "disable_web_page_preview": true }), vec![]),
        "webhook" => (need(&c.url, "the address")?, json!({ "title": m.title, "body": m.body, "urgent": m.urgent, "link": m.link, "lat": m.at.map(|a| a.0), "lon": m.at.map(|a| a.1) }), bearer()),
        other => bail!("\"{other}\" isn't a kind of channel"),
    })
}
/// Transcripts could otherwise contain Slack's <!channel>.
fn slack(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub async fn send(c: &NotifyChannel, m: &Message) -> Result<()> {
    let (url, body, headers) = request(c, m)?;
    let mut req = client()?.post(url).json(&body);
    for (k, v) in headers {
        req = req.header(k, v);
    }
    // Addresses can hold tokens, so they stay out of errors.
    let res = req.send().await.map_err(|e| anyhow::anyhow!("no connection: {}", e.without_url()))?;
    let status = res.status();
    if !status.is_success() {
        bail!("it answered {status}: {}", cut(&res.text().await.unwrap_or_default(), 200));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests() {
        let m = Message { title: "Fire".into(), body: "<!channel> smoke".into(), ..Default::default() };
        let ch = |kind: &str, url: &str, token: &str| NotifyChannel { kind: kind.into(), url: url.into(), token: token.into(), ..Default::default() };
        let (url, body, _) = request(&ch("ntfy", "https://ntfy.sh/my-topic", ""), &m).unwrap();
        assert_eq!((url.as_str(), body["topic"].as_str()), ("https://ntfy.sh", Some("my-topic")));
        assert!(request(&ch("ntfy", "https://ntfy.sh/", ""), &m).is_err());
        assert!(request(&ch("pushover", "", "t"), &m).unwrap_err().to_string().contains("user key"));
        assert!(!request(&ch("slack", "https://x/y", ""), &m).unwrap().1.to_string().contains("<!channel>"));
        assert_eq!(request(&ch("discord_webhook", "https://x/y", ""), &m).unwrap().1["allowed_mentions"]["parse"], json!([]));
        assert_eq!(cut("héllo", 3), "hé…");
    }
}
