//! Listen Live against a stand-in for Discord: what's played, what the channel shows, and what's cleaned up.

mod mock;

use mock::*;
use serde_json::{Value, json};
use sm_core::{Call, Event};
use std::time::{Duration, Instant};

fn made(w: &World) -> Option<String> {
    w.mock.channels.lock().unwrap().iter().find(|c| c["type"] == 2 && c["name"] != "Lounge").and_then(|c| c["id"].as_str().map(Into::into))
}
fn statuses(w: &World) -> Vec<(Instant, String)> {
    w.mock.all(|r| r.path.ends_with("/voice-status")).into_iter().map(|r| (r.at, r.body["status"].as_str().unwrap().into())).collect()
}
fn arrives(w: &World, c: &Call) {
    w.bus.send(Event::CallAdded(Box::new(c.clone())));
}
async fn listening(options: Value) -> (World, String) {
    let w = world(|d| { d.commands = true; d.voice = true; }).await.connected().await;
    let a = w.mock.command("listen", options).await;
    assert!(a.text().contains("Live in"), "{}", a.text());
    let c = made(&w).expect("a channel of its own");
    w.mock.voice(PERSON, Some(&c), false);
    (w, c)
}

#[tokio::test]
async fn calls_play_in_order_and_the_channel_shows_who_talks() {
    let (w, channel) = listening(json!([text("talkgroup", "Fire Disp")])).await;
    let mut calls: Vec<_> = (0..3).map(|n| w.call_of(101, "", 600, &[(1, 0, "Dispatch"), (2, 300, if n == 0 { "" } else { "E5" })])).collect();
    for (n, c) in calls.iter_mut().enumerate() { c.started_at += n as i64 * 1000; }
    arrives(&w, &w.call_of(102, "", 600, &[]));
    // The first starts at once; of the rest the older goes first, whichever came first.
    for n in [0, 2, 1] { arrives(&w, &calls[n]); }
    until("three calls", || (w.ears.0.lock().unwrap().played.len() == 3).then_some(())).await;
    until("the end of the last", || statuses(&w).last().is_some_and(|s| s.1.starts_with("Listening")).then_some(())).await;
    let played: Vec<_> = w.ears.0.lock().unwrap().played.clone();
    assert_eq!(played.len(), 3, "not the police call");
    for p in played.windows(2) { let gap = p[1].0 - p[0].0; assert!(gap >= Duration::from_millis(595) && gap < Duration::from_millis(900), "{gap:?}"); }
    let shown = statuses(&w);
    let texts: Vec<_> = shown.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(texts, ["Listening to 1 talkgroup", "🔊 Fire Disp · Dispatch", "🔊 Fire Disp · Radio 2", "🔊 Fire Disp · Dispatch", "🔊 Fire Disp · E5", "🔊 Fire Disp · Dispatch", "🔊 Fire Disp · E5", "Listening to 1 talkgroup"]);
    let late = shown[2].0 - (played[0].0 + Duration::from_millis(300));
    println!("the speaker's name came {late:?} after the change");
    assert!(late < Duration::from_millis(200));
    let join = &w.ears.0.lock().unwrap().joined[0];
    assert_eq!((join.channel.as_str(), join.session.as_str(), join.token.as_str()), (channel.as_str(), "voice-me", "voice-token"));
}

#[tokio::test]
async fn renames_stay_within_the_limit_and_never_hold_up_the_sound() {
    let (w, channel) = listening(json!([])).await;
    for n in 0..9 { arrives(&w, &w.call_of(101 + n % 3, "", 150, &[])); }
    until("nine calls", || (w.ears.0.lock().unwrap().played.len() == 9).then_some(())).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let names = w.mock.all(|r| r.is("PATCH", &format!("/channels/{channel}")));
    assert_eq!(names.len(), 2);
    assert!(names.iter().all(|r| r.status == 200), "Discord never had to say no");
    let played = w.ears.0.lock().unwrap().played.clone();
    let span = played[8].0 - played[0].0;
    println!("nine calls of 150 ms started within {span:?}");
    assert!(span < Duration::from_millis(1900), "{span:?}");
}

#[tokio::test]
async fn it_leaves_when_alone_and_removes_only_its_own_channel() {
    let (w, channel) = listening(json!([])).await;
    w.mock.channel(json!({ "id": "400001", "type": 2, "name": "Lounge" }));
    w.mock.voice("500008", Some(&channel), true);
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(made(&w).is_some(), "someone is there");
    assert_eq!(w.bot.info().await.unwrap()["voice"]["listening"], 1);
    w.mock.voice(PERSON, None, false);
    until("the channel to go", || made(&w).is_none().then_some(())).await;
    assert_eq!(w.mock.ops(4).last().unwrap()["d"]["channel_id"], Value::Null);
    assert_eq!(w.ears.0.lock().unwrap().left, 1);

    // In someone's own channel it plays and leaves, and changes neither name nor existence.
    w.mock.voice(PERSON, Some("400001"), false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(w.mock.command("listen", json!([])).await.text().contains("<#400001>"));
    arrives(&w, &w.call_of(101, "", 100, &[]));
    until("a call", || (!w.ears.0.lock().unwrap().played.is_empty()).then_some(())).await;
    assert!(w.mock.command("stop", json!([])).await.text().contains("Stopped"));
    assert_eq!(statuses(&w).last().unwrap().1, "", "its text is cleared");
    assert_eq!(w.mock.count(|r| r.path == "/channels/400001"), 0);
}

#[tokio::test]
async fn a_leftover_channel_is_removed_after_a_crash() {
    let w = prepared(|d| d.voice = true, |dir| std::fs::write(dir.join("discord.json"), r#"{"version":2,"made_voice":["400007","400008"]}"#).unwrap()).await;
    for (id, name) in [("400001", "Lounge"), ("400007", "Fire Disp")] { w.mock.channel(json!({ "id": id, "type": 2, "name": name })); }
    let w = w.connected().await;
    until("it to go", || made(&w).is_none().then_some(())).await;
    let gone = w.mock.all(|r| r.method == "DELETE");
    assert!(!gone.is_empty() && gone.iter().all(|r| r.path == "/channels/400007" || r.path == "/channels/400008"), "{gone:?}");
    until("it to be forgotten", || std::fs::read_to_string(w.dir.path().join("discord.json")).unwrap().contains(r#""made_voice":[]"#).then_some(())).await;
}

#[tokio::test]
async fn others_cant_take_the_bot_away_and_a_kick_ends_it() {
    let (w, channel) = listening(json!([])).await;
    w.mock.channel(json!({ "id": "400001", "type": 2, "name": "Lounge" }));
    w.mock.voice("500002", Some("400001"), false);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let other = json!({ "member": { "user": { "id": "500002", "username": "sam" }, "roles": [], "permissions": "0" } });
    let a = w.mock.ask(other.clone(), 2, json!({ "name": "listen" })).await;
    assert!(a.text().contains("Others are listening"), "{}", a.text());
    assert!(w.mock.ask(other, 2, json!({ "name": "stop" })).await.text().contains("Only people in that voice channel"));
    // A new session at Discord: the bot asks for its channel again.
    let n = w.mock.ops(4).len();
    w.mock.tell(Do::Say(json!({ "op": 9, "d": false })));
    until("joining again", || (w.mock.ops(4).len() > n).then_some(())).await;
    assert_eq!(w.mock.ops(4).last().unwrap()["d"]["channel_id"], channel);
    w.mock.voice(ME, None, true);
    until("the end", || (w.ears.0.lock().unwrap().left == 1).then_some(())).await;
}

#[tokio::test]
async fn play_buttons_work_without_listening_live() {
    let w = world(|d| { d.commands = true; d.voice = true; }).await.connected().await;
    w.mock.channel(json!({ "id": "400001", "type": 2, "name": "Lounge" }));
    w.mock.voice(PERSON, Some("400001"), false);
    let c = w.call_of(101, "words", 200, &[]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let a = w.mock.press(member(), &format!("play:{}", c.id), json!([])).await;
    assert!(a.text().contains("Playing in <#400001>"), "{}", a.text());
    arrives(&w, &w.call_of(101, "", 200, &[]));
    until("it to leave by itself", || (w.ears.0.lock().unwrap().left == 1).then_some(())).await;
    assert_eq!(w.ears.0.lock().unwrap().played.len(), 1, "only what was asked for");
    let silent = w.call(101, "no audio");
    assert!(w.mock.press(member(), &format!("play:{}", silent.id), json!([])).await.text().contains("isn't kept"));
}
