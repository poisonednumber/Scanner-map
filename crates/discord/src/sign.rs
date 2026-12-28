//! What the voice channel says about itself: talkgroup and speaker in its status, the talkgroup in its name.
//! Both run beside the sound and never hold it up.

use crate::rest::Fail;
use crate::text::plain;
use crate::{Discord, look};
use reqwest::Method;
use serde_json::json;
use sm_core::Call;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, sleep, sleep_until};

/// Discord takes about two new names per channel in ten minutes.
const NAMES: usize = 2;
const FOREVER: Duration = Duration::from_secs(3600);

#[derive(Clone)]
pub struct Sign {
    pub playing: Option<(Arc<Call>, Instant)>,
    /// Shown between calls.
    pub idle: String,
}

/// The text now, and when it changes by itself.
pub fn status(s: &Sign, now: Instant) -> (String, Option<Instant>) {
    let Some((call, since)) = &s.playing else { return (plain(&s.idle, 200), None) };
    let at = (now - *since).as_millis() as i64;
    let next = call.sources.iter().map(|x| x.pos_ms).filter(|p| *p > at).min().map(|p| *since + Duration::from_millis(p as u64));
    let who = look::speaker_at(call, at).map(|n| format!(" · {}", plain(&n, 80))).unwrap_or_default();
    (format!("🔊 {}{who}", plain(&call.tg_label, 100)), next)
}
pub fn name(call: &Call) -> String {
    let n = plain(&call.tg_label, 90);
    if n.is_empty() { format!("TG {}", call.tgid) } else { n }
}

/// Runs until dropped.
pub async fn keep_status(me: Discord, channel: String, mut sign: watch::Receiver<Sign>) {
    let mut shown = String::new();
    loop {
        let now = sign.borrow_and_update().clone();
        // A short gap between two calls isn't worth telling.
        if now.playing.is_none() && !shown.is_empty() && tokio::time::timeout(me.0.pace.lull, sign.changed()).await.is_ok_and(|r| r.is_ok()) {
            continue;
        }
        let (text, next) = status(&now, Instant::now());
        let mut wait = me.0.pace.status;
        if text != shown {
            let Some(d) = me.settings() else { return };
            match me.quick(&d, Method::PUT, format!("/channels/{channel}/voice-status"), &json!({ "status": text }), Duration::from_secs(5)).await {
                Ok(_) => { shown = text; me.fine("voice status") }
                Err(Fail::Later(t)) => wait = t.min(FOREVER),
                Err(e @ Fail::Forbidden(..)) => return me.trouble("voice status", &format!("The live text on the voice channel can't be set: {e}")),
                Err(Fail::Gone) => return,
                Err(_) => wait = Duration::from_secs(5),
            }
            sleep(wait).await;
            continue;
        }
        tokio::select! {
            r = sign.changed() => if r.is_err() { return },
            () = sleep_until(next.unwrap_or_else(|| Instant::now() + FOREVER)) => {}
        }
    }
}

/// Only for channels the bot made. Skips names it has no room for and always ends on the latest.
pub async fn keep_name(me: Discord, channel: String, mut shown: String, mut sign: watch::Receiver<Sign>) {
    let mut done: VecDeque<Instant> = VecDeque::new();
    let mut latest = shown.clone();
    let mut not_before = Instant::now();
    loop {
        if let Some((call, _)) = &sign.borrow_and_update().playing {
            latest = name(call);
        }
        let now = Instant::now();
        while done.front().is_some_and(|t| now - *t >= me.0.pace.names) {
            done.pop_front();
        }
        let free = done.front().filter(|_| done.len() >= NAMES).map_or(now, |t| *t + me.0.pace.names).max(not_before);
        if latest == shown {
            if sign.changed().await.is_err() { return }
        } else if free > now {
            tokio::select! { r = sign.changed() => if r.is_err() { return }, () = sleep_until(free) => {} }
        } else {
            let Some(d) = me.settings() else { return };
            done.push_back(now);
            match me.quick(&d, Method::PATCH, format!("/channels/{channel}"), &json!({ "name": latest }), Duration::from_secs(5)).await {
                Ok(_) => shown.clone_from(&latest),
                Err(Fail::Later(t)) => not_before = Instant::now() + t,
                Err(Fail::Gone | Fail::Forbidden(..) | Fail::Token) => return,
                Err(_) => not_before = Instant::now() + Duration::from_secs(30),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::CallSource;

    #[test]
    fn the_status_follows_the_speaker_through_a_call() {
        let src = |radio_id, pos_ms, alias: Option<&str>| CallSource { radio_id, pos_ms, alias: alias.map(Into::into), ..Default::default() };
        let call = Arc::new(Call { tg_label: "Fire Disp <#1>".into(), sources: vec![src(1, 0, Some("Dispatch")), src(2, 4000, None)], ..Default::default() });
        let t = Instant::now();
        let s = Sign { playing: Some((call, t)), idle: "Listening".into() };
        let (text, next) = status(&s, t);
        assert_eq!(text, "🔊 Fire Disp ‹#1› · Dispatch");
        assert_eq!(next, Some(t + Duration::from_secs(4)));
        assert_eq!(status(&s, t + Duration::from_secs(5)), ("🔊 Fire Disp ‹#1› · Radio 2".into(), None));
        assert_eq!(status(&Sign { playing: Some((Arc::new(Call { tg_label: "X".into(), ..Default::default() }), t)), idle: String::new() }, t).0, "🔊 X", "a site without radio ids shows no speaker");
        assert_eq!(status(&Sign { playing: None, ..s }, t).0, "Listening");
    }
}
