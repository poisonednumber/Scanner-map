//! The bot against a stand-in for Discord. See `mock`.

mod mock;

use mock::*;
use serde_json::{Value, json};
use sm_core::config::DiscordFeed;
use sm_core::{Event, now_ms};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const MANY: tokio::time::Duration = Duration::from_millis(700);

fn posts(w: &World, channel: &str) -> Vec<Req> {
    w.mock.all(|r| r.is("POST", &format!("/channels/{channel}/messages")) && r.status == 200)
}
fn named(w: &World, name: &str) -> Option<String> {
    w.mock.channels.lock().unwrap().iter().find(|c| c["name"] == name).and_then(|c| c["id"].as_str().map(Into::into))
}
fn no_pings(w: &World) {
    for r in w.mock.all(|r| r.path.contains("/messages") && matches!(r.method.as_str(), "POST" | "PATCH") && !r.path.ends_with("/threads")) {
        assert_eq!(r.body["allowed_mentions"]["parse"], json!([]), "{r:?}");
    }
}

#[tokio::test]
async fn commands_answer_only_whoever_asked_and_only_here() {
    let w = world(|d| { d.commands = true; d.voice = true; }).await.connected().await;
    let hello = &w.mock.ops(2)[0]["d"];
    assert_eq!(hello["intents"], 129, "nothing that has to be switched on at Discord");
    let call = w.call_of(101, "Engine 5 respond to Main Street, @everyone", 400, &[(77, 0, "E5 Officer"), (78, 200, "")]);
    w.set("INSERT INTO units(system_id,key,name,service,status,status_at,last_heard_at) VALUES(1,'E5','Engine 5','fire','en_route',strftime('%s')*1000,strftime('%s')*1000)");
    w.set("INSERT INTO radios(system_id,radio_id,alias,unit_id) VALUES(1,77,'E5 Officer',1)");
    let i = w.incident("Structure fire", "12 Main St");

    let a = w.mock.command("incidents", json!([])).await;
    assert!(a.private() && a.text().contains("Structure fire at 12 Main St"), "{}", a.text());
    assert_eq!(w.mock.press(member(), &a.button("pick:inc"), json!([i.to_string()])).await.body()["embeds"][0]["footer"]["text"], format!("Incident {i}"));
    let a = w.mock.command("units", json!([{ "name": "share", "type": 5, "value": true }])).await;
    assert!(!a.private() && a.text().contains("Engine 5") && a.text().contains("en route"), "{}", a.text());
    let a = w.mock.command("unit", json!([text("name", "engine 5")])).await;
    assert!(a.text().contains("E5 Officer") && a.text().contains("Last calls"), "{}", a.text());
    let a = w.mock.command("call", json!([{ "name": "number", "type": 4, "value": call.id }])).await;
    assert_eq!(a.later.as_ref().unwrap().files, 1, "with its audio");
    assert!(a.text().contains("E5 Officer, Radio 78") && !a.text().contains("@everyone"), "{}", a.text());
    for (name, says) in [("stats", "Fire Disp"), ("status", "Last call"), ("map", "Structure fire"), ("summary", "no summary yet"), ("ask", "which is off"), ("alert", "no alerts yet")] {
        let a = w.mock.command(name, json!([])).await;
        assert!(a.text().contains(says), "/{name}: {}", a.text());
        assert_eq!(a.body()["allowed_mentions"], json!({ "parse": [], "roles": [] }));
    }

    let typed = |command: &str, option: &str, value: &str| json!({ "name": command, "options": [{ "name": option, "type": 3, "value": value, "focused": true }] });
    let a = w.mock.ask(member(), 4, typed("listen", "talkgroup", "north")).await;
    assert_eq!(a.first, json!({ "type": 8, "data": { "choices": [{ "name": "PD North · Police North", "value": "1:102" }] } }));
    assert_eq!(w.mock.ask(member(), 4, typed("unit", "name", "eng")).await.first["data"]["choices"][0]["value"], "id:1");
    let elsewhere = json!({ "guild_id": "777777", "member": member()["member"] });
    assert!(w.mock.ask(elsewhere, 2, json!({ "name": "incidents" })).await.text().contains("only answers in its own server"));
    for r in w.mock.all(|r| r.path.starts_with("/interactions") || r.path.starts_with("/webhooks")) {
        assert_eq!(r.auth, None, "answers don't need the bot's token");
    }
}

#[tokio::test]
async fn searching_turns_pages_in_place() {
    let w = world(|d| d.commands = true).await.connected().await;
    for n in 0..20 { w.call(101, &format!("smoke in the kitchen number {n}")); }
    let a = w.mock.command("search", json!([text("words", "kitch"), text("talkgroup", "Fire Disp")])).await;
    assert!(a.text().contains("Page 1") && !a.text().contains("Newer"));
    let a = w.mock.press(member(), &a.button("find:"), json!([])).await;
    assert_eq!(a.first["type"], 6);
    assert!(a.text().contains("Page 2") && a.text().contains("Newer") && a.text().contains("Older"));
    assert!(w.mock.command("search", json!([text("words", "\" OR *")])).await.text().contains("No calls"));
    assert!(w.mock.command("search", json!([text("talkgroup", "nothing")])).await.text().contains("No talkgroup"));
}

#[tokio::test]
async fn only_managers_change_things() {
    let w = world(|d| { d.commands = true; d.manager_roles = vec!["300002".into()]; }).await.connected().await;
    let i = w.incident("Crash", "Oak Ave");
    let add = |name: &str| json!({ "name": "alert", "options": [{ "name": "add", "type": 1, "options": [text("name", name), text("words", "shots fired, pursuit"), text("talkgroup", "1:102")] }] });
    for (id, values) in [(format!("prio:{i}"), json!([])), (format!("setprio:{i}"), json!(["p1"])), (format!("close:{i}"), json!([])), (format!("closeit:{i}"), json!([]))] {
        assert!(w.mock.press(member(), &id, values).await.text().contains("Only server managers"), "{id}");
    }
    assert!(w.mock.ask(member(), 2, add("Guns")).await.text().contains("Only server managers"));
    let now = |sql: &'static str| w.db.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap_or_default())).unwrap();
    assert_eq!((now("SELECT priority FROM incidents"), now("SELECT COUNT(*)||'' FROM alert_rules")), ("p2".into(), "0".into()));

    let by_role = json!({ "member": { "user": { "id": "500003", "username": "kim" }, "roles": ["300002"], "permissions": "0" } });
    assert!(w.mock.press(by_role, &format!("setprio:{i}"), json!(["p1"])).await.text().contains("is now P1"));
    assert_eq!(now("SELECT priority FROM incidents"), "p1");
    let sure = w.mock.press(manager(), &format!("close:{i}"), json!([])).await;
    assert!(w.mock.press(manager(), &sure.button("closeit:"), json!([])).await.text().contains("is closed"));
    assert!(now("SELECT text FROM incident_events WHERE kind='closed'").contains("boss (Discord)"));

    assert!(w.mock.ask(manager(), 2, add("Guns")).await.text().contains("is on"));
    assert!(w.mock.ask(manager(), 2, add("guns")).await.text().contains("already"));
    let rule: Value = serde_json::from_str(&now("SELECT rule FROM alert_rules")).unwrap();
    assert_eq!((&rule["match"]["keywords"], &rule["match"]["talkgroups"]), (&json!(["shots fired", "pursuit"]), &json!([{ "systemId": 1, "tgid": 102 }])));
    assert!(w.mock.command("alert", json!([{ "name": "list", "type": 1 }])).await.text().contains("shots fired"));
    assert!(w.mock.ask(manager(), 2, json!({ "name": "alert", "options": [{ "name": "remove", "type": 1, "options": [text("name", "id:1")] }] })).await.text().contains("is deleted"));
    assert_eq!(w.rules.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn following_sends_private_messages_until_it_closes() {
    let w = world(|d| d.commands = true).await.connected().await;
    let i = w.incident("Crash", "Oak Ave");
    w.mock.rules.lock().unwrap().once.push_back(("POST".into(), "/channels/600001/messages".into(), 403, json!({ "code": 50007 })));
    assert!(w.mock.press(member(), &format!("follow:{i}"), json!([])).await.text().contains("Privacy Settings"));
    assert!(w.mock.press(member(), &format!("follow:{i}"), json!([])).await.text().contains("private message when"));
    let edit = |f: fn(&mut sm_cad::IncidentEdit)| { let mut e = sm_cad::IncidentEdit::default(); f(&mut e); w.cad.edit(i, e, "Admin") };
    edit(|e| e.priority = Some(sm_core::Priority::P1)).await.unwrap();
    let news = w.mock.when("news", |r| r.is("POST", "/channels/600001/messages") && r.body["content"].as_str().is_some_and(|c| c.contains("P1"))).await;
    assert!(news.body["components"].to_string().contains(&format!("unfollow:{i}")));
    // Pressed in the private conversation, where there's no server.
    let me = json!({ "guild_id": null, "member": null, "user": { "id": PERSON, "username": "alex" } });
    assert!(w.mock.press(me, &format!("unfollow:{i}"), json!([])).await.text().contains("won't hear"));
    let before = posts(&w, "600001").len();
    edit(|e| e.close = Some(true)).await.unwrap();
    tokio::time::sleep(MANY).await;
    assert_eq!(posts(&w, "600001").len(), before);
}

#[tokio::test]
async fn an_incident_is_one_message_kept_current_with_a_thread() {
    let w = world(|d| { d.incident_channel = true; d.incident_threads = true; d.audio = "file".into(); }).await;
    let i = w.incident("Fire @everyone", "12 Main St");
    until("the message", || named(&w, "incidents").filter(|c| !posts(&w, c).is_empty())).await;
    let room = named(&w, "incidents").unwrap();
    let first = &posts(&w, &room)[0].body["embeds"][0];
    assert!(first["title"].as_str().unwrap().starts_with("P2 Fire") && !first.to_string().contains("@everyone"));
    for _ in 0..20 { w.touch(i); }
    tokio::time::sleep(MANY).await;
    assert_eq!(w.mock.count(|r| r.method == "PATCH"), 0, "nothing changed, nothing sent");

    w.set("UPDATE incidents SET status='on_scene',priority='p1'");
    w.touch(i);
    let edit = w.mock.when("the edit", |r| r.method == "PATCH").await;
    assert_eq!(edit.body["embeds"][0]["color"], 0xE5484D);
    let mut c = w.call_of(101, "Engine 5 on scene", 300, &[(77, 0, "")]);
    c.incident_id = Some(i);
    w.bot.call(&c);
    w.bus.send(Event::IncidentLog(sm_core::IncidentEvent { incident_id: i, at: now_ms(), kind: "unit".into(), text: "Engine 5 on scene".into(), ..Default::default() }));
    let thread = w.mock.when("a thread", |r| r.path.ends_with("/threads")).await.path.split('/').nth(4).unwrap().to_string();
    until("both lines in it", || { let t: String = posts(&w, &thread).iter().map(|r| r.body.to_string()).collect(); (t.contains("**Radio 77** · <t:") && t.contains("> Engine 5 on scene") && t.contains("🚒 Engine 5 on scene")).then_some(()) }).await;
    assert!(posts(&w, &thread).iter().any(|r| r.files == 1));

    w.set("UPDATE incidents SET closed_at=1,close_reason='quiet',status='closed'");
    w.touch(i);
    w.mock.when("grey", |r| r.method == "PATCH" && r.body["embeds"][0]["color"] == 0x6B7280).await;
    assert_eq!(posts(&w, &room).len(), 1);
    w.set("DELETE FROM incidents");
    w.bus.send(Event::IncidentRemoved { id: i });
    w.mock.when("its removal", |r| r.method == "DELETE" && r.path.contains("/messages/")).await;
    assert_eq!(w.mock.count(|r| r.status == 429), 0);
    no_pings(&w);
}

/// An id Discord would have given this many minutes ago.
fn id_from(minutes: i64) -> String {
    ((now_ms() - minutes * 60_000 - 1_420_070_400_000) << 22).to_string()
}
async fn full_of_threads(threads: &[Value]) -> World {
    let w = world(|d| { d.incident_channel = true; d.incident_threads = true; }).await;
    for t in threads { w.mock.channel(t.clone()); }
    let i = w.incident("Fire", "12 Main St");
    let room = until("the message", || named(&w, "incidents").filter(|c| !posts(&w, c).is_empty())).await;
    w.mock.rules.lock().unwrap().once.push_back(("POST".into(), format!("/channels/{room}/messages/"), 400, json!({ "code": 160006, "message": "Maximum number of active threads reached" })));
    w.bus.send(Event::IncidentLog(sm_core::IncidentEvent { incident_id: i, at: now_ms(), kind: "unit".into(), text: "Engine 5 on scene".into(), ..Default::default() }));
    w.mock.when("the refusal", |r| r.path.ends_with("/threads") && r.status == 400).await;
    w
}

#[tokio::test]
async fn a_server_full_of_threads_gets_room_and_loses_no_line() {
    let thread = |minutes: i64, last: i64, owner: &str| json!({ "id": id_from(minutes), "type": 11, "owner_id": owner, "last_message_id": id_from(last) });
    let (old, older, busy, other) = (thread(300, 90, ME), thread(400, 200, ME), thread(500, 5, ME), thread(600, 600, PERSON));
    let w = full_of_threads(&[old.clone(), older.clone(), busy, other]).await;
    let made = w.mock.when("a thread", |r| r.path.ends_with("/threads") && r.status == 201).await.path.split('/').nth(4).unwrap().to_string();
    until("the line in it", || posts(&w, &made).iter().any(|r| r.body.to_string().contains("Engine 5 on scene")).then_some(())).await;
    let put_away: Vec<String> = w.mock.all(|r| r.method == "PATCH" && r.body["archived"] == true).into_iter().map(|r| r.path).collect();
    assert_eq!(put_away, [&older, &old].map(|t| format!("/channels/{}", t["id"].as_str().unwrap())), "only the bot's own quiet ones, longest quiet first");
    assert_eq!(w.mock.count(|r| r.method == "DELETE"), 0);
}

#[tokio::test]
async fn a_server_full_of_other_peoples_threads_is_reported() {
    let w = full_of_threads(&[json!({ "id": id_from(600), "type": 11, "owner_id": PERSON })]).await;
    tokio::time::sleep(MANY).await;
    assert_eq!(w.mock.count(|r| r.method == "PATCH" && r.body["archived"] == true), 0);
    assert!(w.bot.info().await.unwrap()["problems"].to_string().contains("active threads"));
}

#[tokio::test]
async fn messages_of_the_first_bot_are_taken_over() {
    let w = prepared(|d| { d.incident_channel = true; d.summary_channel = true; }, |dir| std::fs::write(dir.join("discord.json"), r#"{"1":["200009","700001"],"summary":["200008","700002"]}"#).unwrap()).await;
    w.mock.messages.lock().unwrap().extend([("700001".into(), json!({})), ("700002".into(), json!({}))]);
    w.mock.channel(json!({ "id": "200008", "type": 0, "name": "renamed-by-someone", "topic": "The last hour [sm:summary]" }));
    w.mock.channel(json!({ "id": "200009", "type": 0, "name": "incidents", "topic": "x [sm:incidents]" }));
    w.incident("Fire", "Main St");
    w.mock.when("an edit", |r| r.is("PATCH", "/channels/200009/messages/700001")).await;
    w.bot.summary("", &[], false).await;
    w.mock.when("the summary", |r| r.is("PATCH", "/channels/200008/messages/700002")).await;
    assert_eq!(w.mock.count(|r| r.method == "POST"), 0, "nothing new was made");
}

#[tokio::test]
async fn a_picture_is_sent_once_and_kept() {
    let w = prepared(|d| { d.incident_channel = true; d.map_images = true; }, |dir| {
        let s = sm_geo::store::Store::open(&dir.join("gazetteer.db")).unwrap();
        s.with(|c| {
            c.execute("INSERT INTO roads VALUES(1,'main','Main St',3,39.0,-77.0,1700)", [])?;
            Ok(c.execute("INSERT INTO lines VALUES(1,'1',?1)", [&sm_geo::store::pack_rings(&[vec![(39.0, -77.01), (39.0, -76.99)]])[4..]])?)
        }).unwrap();
    }).await;
    let i = w.incident("Fire", "Main St");
    let first = w.mock.when("a picture", |r| r.method == "POST" && r.files == 1).await;
    assert_eq!(first.body["embeds"][0]["image"]["url"], "attachment://map.png");
    w.set("UPDATE incidents SET status='on_scene'");
    w.touch(i);
    let edit = w.mock.when("an edit", |r| r.method == "PATCH").await;
    assert!(edit.files == 0 && edit.body["attachments"][0]["id"].is_string(), "{edit:?}");
    let left = w.mock.messages.lock().unwrap().values().next().unwrap()["attachments"].as_array().unwrap().len();
    assert_eq!(left, 1);
}

#[tokio::test]
async fn feeds_filter_ping_and_keep_quiet() {
    let feed = |channel: &str, f: fn(&mut DiscordFeed)| { let mut x = DiscordFeed { enabled: true, channel_id: channel.into(), what: "both".into(), ping_roles: vec!["300002".into(), GUILD.into(), "everyone".into()], ..Default::default() }; f(&mut x); x };
    let w = world(|d| d.feeds = vec![feed("200001", |f| f.services = vec!["fire".into()]), feed("200002", |f| f.quiet_hours = "00:00-24:00".into()), feed("200003", |f| f.keywords = vec!["pursuit".into()])]).await;
    for c in ["200001", "200002", "200003"] { w.mock.channel(json!({ "id": c, "type": 0, "name": c })); }
    w.bot.call(&w.call(101, "Engine 5 <@&300002> @here respond"));
    w.bot.call(&w.call(102, "Traffic stop"));
    w.incident("Fire", "Main St");
    until("everything", || (posts(&w, "200001").len() >= 2 && posts(&w, "200002").len() >= 2).then_some(())).await;
    tokio::time::sleep(MANY).await;
    let calls = |c| posts(&w, c).into_iter().filter(|r| !r.body["embeds"][0]["timestamp"].is_null()).collect::<Vec<_>>();
    let fire = &calls("200001")[0].body;
    assert_eq!(fire["allowed_mentions"], json!({ "parse": [], "roles": ["300002"] }), "never the everyone role, whose id is the server's");
    assert!(fire["content"] == "<@&300002>" && !fire["embeds"].to_string().contains("<@&"));
    assert!(!calls("200001").iter().any(|r| r.body.to_string().contains("Traffic")));
    assert!(calls("200002").iter().any(|r| r.body.to_string().contains("Traffic")));
    for r in posts(&w, "200002") { assert_eq!(r.body["allowed_mentions"]["roles"], json!([]), "quiet hours") }
    assert!(posts(&w, "200003").is_empty());
    no_pings(&w);
}

#[tokio::test]
async fn a_dropped_connection_goes_on_where_it_was() {
    let w = world(|d| d.commands = true).await.connected().await;
    w.mock.command("status", json!([])).await;
    w.mock.tell(Do::Close(4000));
    let resume = until("resuming", || w.mock.ops(6).pop()).await;
    assert_eq!(resume["d"]["session_id"], "session-1");
    assert!(resume["d"]["seq"].as_i64().unwrap() >= 3);
    w.mock.command("status", json!([])).await;
    // The server says the session is over.
    w.mock.tell(Do::Say(json!({ "op": 9, "d": false })));
    until("a new session", || (w.mock.ops(2).len() == 2).then_some(())).await;
    w.mock.command("status", json!([])).await;
    assert_eq!(w.mock.count(|r| r.path.ends_with("/commands")), 1, "the same list isn't sent again");
}

#[tokio::test]
async fn a_dead_line_is_noticed_by_its_silence() {
    let w = world(|d| d.commands = true).await;
    w.mock.beat_ms.store(150, Ordering::Relaxed);
    w.mock.tell(Do::Close(4000));
    let w = w.connected().await;
    until("a fast heartbeat", || (w.mock.ops(1).len() > 2).then_some(())).await;
    let before = w.mock.sockets.load(Ordering::Relaxed);
    w.mock.tell(Do::Freeze);
    until("another try", || (w.mock.sockets.load(Ordering::Relaxed) > before).then_some(())).await;
    until("resuming", || w.mock.ops(6).pop()).await;
}

#[tokio::test]
async fn a_wrong_token_is_tried_once_and_never_shown() {
    let secret = "wrong.token.secret";
    let w = world(|d| { d.commands = true; d.alerts_channel = true; d.bot_token = secret.into(); }).await;
    w.mock.when("a refusal", |r| r.status == 401).await;
    w.bus.send(Event::Alert(Default::default()));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(w.mock.count(|r| r.status == 401), 1);
    let info = w.bot.info().await.unwrap();
    assert!(info["ok"] == false && info["problems"][0].as_str().unwrap().contains("doesn't accept the bot token"), "{info}");
    let said = format!("{info} {:?}", w.bot.test(&w.cfg.get().notify.discord).await);
    assert!(!said.contains(secret));
    // Entering the right one is enough; nothing has to be restarted.
    w.cfg.update(|c| c.notify.discord.bot_token = TOKEN.into()).unwrap();
    w.connected().await;
}

#[tokio::test]
async fn a_missing_intent_or_server_is_explained() {
    let w = world(|d| d.commands = true).await.connected().await;
    w.mock.tell(Do::Close(4014));
    tokio::time::sleep(MANY).await;
    let n = w.mock.sockets.load(Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(w.mock.sockets.load(Ordering::Relaxed), n, "it waits for new settings");
    assert!(w.bot.info().await.unwrap()["problems"].to_string().contains("Privileged Gateway Intents"));
}

#[tokio::test]
async fn the_only_server_neednt_be_entered() {
    let w = world(|d| { d.guild_id = String::new(); d.commands = true; }).await;
    w.mock.rules.lock().unwrap().two_guilds = true;
    assert!(w.bot.info().await.unwrap()["problems"].to_string().contains("Enter the server ID"));
    assert!(w.cfg.get().notify.discord.guild_id.is_empty());
    w.mock.rules.lock().unwrap().two_guilds = false;
    let info = w.bot.info().await.unwrap();
    assert!(info["ok"] == true && w.cfg.get().notify.discord.guild_id == mock::GUILD, "{info}");
    w.connected().await;
}

#[tokio::test]
async fn only_the_old_bots_channels_are_deleted() {
    let w = world(|d| d.enabled = false).await;
    for (id, kind, name, topic, parent) in [
        ("210001", 4, "Fire", "", None), ("210002", 4, "Mixed", "", None), ("210003", 4, "Empty already", "", None),
        ("220001", 0, "mcfr-7a2-disp", "Transcriptions for mcfr 7a2 disp", Some("210001")), ("220002", 0, "old-pd", "Transcriptions for old pd", Some("210002")),
        ("220003", 0, "general", "", Some("210002")), ("220004", 0, "new", "7A1 [sm:tg:1:4000]", None), ("220005", 0, "alerts", "", None), ("220006", 0, "kept", "Transcriptions for kept", None),
    ] {
        w.mock.channel(json!({ "id": id, "type": kind, "name": name, "topic": topic, "parent_id": parent }));
    }
    assert_eq!(w.bot.info().await.unwrap()["groups"], json!(["Fire", "Mixed", "Empty already"]));
    let old: Vec<String> = w.bot.info().await.unwrap()["old"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(old, ["220001", "220002", "220006", "220005"]);
    // Whatever is asked for, a channel that isn't the old bot's stays.
    let ask: Vec<String> = ["220001", "220002", "220005", "220003", "220004"].map(String::from).into();
    assert_eq!(w.bot.remove_old(&ask, |_, _| ()).await.unwrap(), 3);
    let left: Vec<String> = w.mock.channels.lock().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(left, ["Mixed", "Empty already", "general", "new", "kept"]);
}

#[tokio::test]
async fn chosen_channels_are_deleted_and_the_rest_stay() {
    let w = world(|d| { d.talkgroup_channels = true; d.summary_channel = true; }).await;
    for (id, kind, name, topic, parent) in [
        ("210001", 4, "Old", "", None), ("210002", 4, "Mixed", "", None),
        ("220001", 0, "no-such", "Transcriptions for no such", Some("210001")), ("220002", 0, "left", "Gone [sm:tg:77:1]", Some("210002")),
        ("220003", 0, "general", "", Some("210002")), ("220004", 0, "summary", "The last hour [sm:summary]", None),
    ] {
        w.mock.channel(json!({ "id": id, "type": kind, "name": name, "topic": topic, "parent_id": parent }));
    }
    let seen = w.bot.channels_overview().await.unwrap();
    let stale: Vec<(&str, Option<&str>)> = seen.channels.iter().filter(|c| c.for_calls && c.id.starts_with("22")).map(|c| (c.name.as_str(), c.stale)).collect();
    assert_eq!((seen.limit, stale), (500, vec![("no-such", Some("unknown")), ("left", Some("gone"))]));
    let ask: Vec<String> = ["210001", "210002", "220001", "220002", "220004", "999999"].map(String::from).into();
    assert_eq!(w.bot.delete_channels(&ask, |_, _| ()).await.unwrap(), (3, 0));
    let left = |id: &str| w.mock.channels.lock().unwrap().iter().any(|c| c["id"] == id);
    assert!(!left("210001") && !left("220001") && !left("220002"));
    assert!(left("210002") && left("220003") && left("220004"), "still in use, or not chosen");
}

#[tokio::test]
async fn setup_says_whats_missing_and_offers_the_link() {
    let w = world(|d| { d.enabled = false; d.voice = true; d.feeds = vec![DiscordFeed { name: "Big ones".into(), enabled: true, channel_id: "200001".into(), ping_roles: vec!["300003".into()], ..Default::default() }]; }).await;
    let d = || w.cfg.get().notify.discord.clone();
    w.mock.rules.lock().unwrap().no_guild = true;
    let e = w.bot.test(&d()).await.unwrap_err().to_string();
    assert!(e.contains("isn't in that server yet") && e.contains(&format!("client_id={APP}")), "{e}");
    { let mut r = w.mock.rules.lock().unwrap(); r.no_guild = false; r.rights = everything() & !(1 << 21); }
    let e = w.bot.test(&d()).await.unwrap_err().to_string();
    assert!(e.contains("lacks: Speak.") && e.contains("Big ones: its channel doesn't exist") && e.contains("role Quiet role"), "{e}");
    w.mock.rules.lock().unwrap().rights = everything();
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "big" }));
    w.mock.channel(json!({ "id": "400001", "type": 2, "name": "Lounge" }));
    let mut fine = d();
    fine.feeds[0].ping_roles = vec!["300002".into()];
    assert_eq!(w.bot.test(&fine).await.unwrap(), "scanner is ready in Test Server.");
    let v = w.bot.info().await.unwrap();
    assert_eq!((&v["bot"], &v["guild"], &v["voice"]), (&json!("scanner"), &json!("Test Server"), &Value::Null));
    assert_eq!(v["channels"], json!([{ "id": "200001", "name": "big", "kind": "text" }, { "id": "400001", "name": "Lounge", "kind": "voice" }]));
    assert_eq!(v["roles"], json!([{ "id": "300002", "name": "Fire fans" }, { "id": "300003", "name": "Quiet role" }]));
    assert!(!v.to_string().contains(TOKEN));
}

#[tokio::test]
async fn a_flood_of_calls_becomes_a_few_messages_within_the_limits() {
    let w = world(|d| { d.talkgroup_channels = true; d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]; d.talkgroup_groups = "service".into(); }).await;
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "all" }));
    let calls: Vec<_> = (0..30).map(|n| w.call(101 + n % 3, &format!("Unit {n} checking the area near the school"))).collect();
    let start = Instant::now();
    for n in 0..600 { w.bot.call(&calls[n % 30]); }
    let took = start.elapsed();
    assert!(took < Duration::from_millis(500), "handing over took {took:?}");
    until("quiet", || { let l = w.mock.log.lock().unwrap(); (l.len() > 8 && l.last().unwrap().at.elapsed() > Duration::from_secs(2)).then_some(()) }).await;
    let n = w.mock.count(|r| r.method == "POST" && r.path.ends_with("/messages") && r.status == 200);
    println!("600 calls to two places: handed over in {took:?}, {n} messages, {} refused for speed", w.mock.count(|r| r.status == 429));
    assert!(n <= 24, "{n} messages");
    assert_eq!(w.mock.count(|r| r.status == 429), 0);
    assert!(w.mock.count(|r| r.body["content"].as_str().is_some_and(|c| c.contains("earlier not shown"))) > 0);
    assert_eq!(w.mock.count(|r| r.method == "POST" && r.path.ends_with("/channels")), 6, "three channels in three groups, each made once");
}

#[tokio::test]
async fn being_told_to_slow_down_is_obeyed() {
    let w = world(|d| d.feeds = ["200001", "200002"].map(|c| DiscordFeed { enabled: true, channel_id: c.into(), what: "calls".into(), ..Default::default() }).into()).await;
    for c in ["200001", "200002"] { w.mock.channel(json!({ "id": c, "type": 0, "name": c })); }
    w.mock.rules.lock().unwrap().once.push_back(("POST".into(), "/channels/200001".into(), 429, json!({ "retry_after": 0.8, "global": true })));
    let c = w.call(101, "one");
    w.bot.call(&c);
    let first = w.mock.when("the refusal", |r| r.status == 429).await.at;
    w.bot.call(&c);
    until("both", || (["200001", "200002"].iter().all(|c| w.mock.count(|r| r.status == 200 && r.path.starts_with(&format!("/channels/{c}/messages"))) == 2)).then_some(())).await;
    // What was already on its way doesn't count.
    let early = w.mock.all(|r| r.status == 200 && r.at > first + Duration::from_millis(50) && r.at < first + Duration::from_millis(780));
    assert!(early.is_empty(), "{early:?}");
}

#[tokio::test]
async fn discord_being_down_loses_nothing_and_slows_nothing() {
    let w = world(|d| { d.alerts_channel = true; d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]; }).await;
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "all" }));
    w.mock.rules.lock().unwrap().down = true;
    let start = Instant::now();
    for n in 0..20 { w.bot.call(&w.call(101, &format!("call number {n}."))); }
    w.bus.send(Event::Alert(sm_core::events::AlertHit { title: "Fire <@&1>".into(), body: "b".into(), ..Default::default() }));
    println!("20 calls stored and handed over while Discord is down: {:?}", start.elapsed());
    tokio::time::sleep(Duration::from_millis(1500)).await;
    w.mock.rules.lock().unwrap().down = false;
    until("all of them", || { let t: String = posts(&w, "200001").iter().map(|r| r.body["embeds"].to_string()).collect(); (0..20).all(|n| t.contains(&format!("call number {n}."))).then_some(()) }).await;
    until("the alert", || named(&w, "alerts").filter(|c| !posts(&w, c).is_empty())).await;
    assert!(posts(&w, "200001").len() <= 3);
}

#[tokio::test]
async fn a_detailed_alert_links_to_the_call_and_comes_once() {
    let w = world(|d| { d.alerts_channel = true; d.talkgroup_channels = true; d.message_style = "detailed".into(); }).await;
    let mut call = w.call_of(101, "Gas leak on Sample Street", 300, &[(77, 0, "")]);
    call.keywords = vec!["gas leak".into()];
    let (id, words) = (call.id, serde_json::to_string(&call.keywords).unwrap());
    w.db.write(|tx| Ok(tx.execute("UPDATE calls SET keywords=?1 WHERE id=?2", rusqlite::params![words, id])?)).unwrap();
    // As the program does it: the alerts first, one for each rule, and then the call.
    for rule in ["Words", "More words"] {
        w.bus.send(Event::Alert(sm_core::events::AlertHit { at: now_ms(), rule_name: rule.into(), title: "Gas leak".into(), call_id: Some(id), ..Default::default() }));
    }
    w.bot.call(&call);
    let sent = w.mock.when("the alert", |r| r.method == "POST" && r.body["embeds"][0]["title"].as_str().is_some_and(|t| t.starts_with("🔑 gas leak · "))).await;
    let text = sent.body["embeds"][0]["description"].as_str().unwrap().to_string();
    assert!(text.contains("> **Gas leak** on Sample Street") && text.contains(&format!("[↗️ Jump to message](https://discord.com/channels/{GUILD}/")), "{text}");
    tokio::time::sleep(MANY).await;
    assert_eq!(w.mock.count(|r| r.method == "POST" && r.body["embeds"].to_string().contains("🔑 gas leak · ")), 1);
    no_pings(&w);
}

#[tokio::test]
async fn a_shut_channel_is_reported_and_left_alone() {
    let w = world(|d| d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]).await;
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "all" }));
    w.mock.rules.lock().unwrap().hidden.push("200001".into());
    for n in 0..30 { w.bot.call(&w.call(101, &format!("n {n}"))); if n % 10 == 0 { tokio::time::sleep(Duration::from_millis(200)).await } }
    tokio::time::sleep(MANY).await;
    assert_eq!(w.mock.count(|r| r.status == 403), 1, "refusals count towards being banned");
    assert!(w.bot.info().await.unwrap()["problems"].to_string().contains("can't see that channel"));
}

#[tokio::test]
async fn questions_are_limited_per_person_and_answers_cant_ping() {
    let w = world(|d| d.commands = true).await.connected().await;
    let url = w.mock.url.lock().unwrap().clone();
    w.cfg.update(|c| { c.ai.provider = "openai".into(); c.ai.url = url; c.ai.model = "m".into(); }).unwrap();
    w.call(101, "Fire on Main Street");
    let ask = || w.mock.command("ask", json!([text("question", "What is burning?")]));
    for _ in 0..3 {
        let t = ask().await.text();
        assert!(t.contains("A fire on Main Street") && !t.contains("@everyone") && t.contains("can be wrong"), "{t}");
    }
    assert!(ask().await.text().contains("Three questions a minute"));
    let other = w.mock.ask(manager(), 2, json!({ "name": "ask", "options": [text("question", "What is burning?")] })).await;
    assert!(other.text().contains("A fire on Main Street"));
}

#[tokio::test]
async fn the_summary_is_one_message_with_what_the_radio_knows() {
    let w = world(|d| d.summary_channel = true).await;
    w.incident("Structure Fire", "8630 Fenton St");
    let call = w.call(101, "Traffic stop on Main Street");
    let note = sm_discord::Note { priority: sm_core::Priority::P3, title: "Traffic stop".into(), detail: "One car stopped.".into(), call_id: Some(call.id) };
    let lost = sm_discord::Note { title: "Made up".into(), call_id: Some(999_999), ..Default::default() };
    w.bot.summary("A fire, else quiet.", &[note, lost], true).await;
    let sent = w.mock.when("the summary", |r| r.method == "POST" && r.path.ends_with("/messages") && r.body["embeds"][0]["title"].as_str().is_some_and(|t| t.contains("The last hour ("))).await;
    let card = sent.body["embeds"].to_string();
    assert!(card.contains("A fire, else quiet") && card.contains("Structure Fire") && card.contains("8630 Fenton St") && card.contains("Traffic stop") && !card.contains("Made up"), "{card}");
    assert_eq!(sent.body["embeds"].as_array().unwrap().len(), 1);
    w.bot.summary("", &[], false).await;
    w.mock.when("an edit", |r| r.method == "PATCH" && r.path.contains("/messages/") && r.body["embeds"][0]["title"].as_str().is_some_and(|t| t.contains("The last hour ("))).await;
    no_pings(&w);
}

#[tokio::test]
async fn calls_after_each_other_grow_one_message_with_one_recording() {
    let w = world(|d| { d.audio = "file".into(); d.message_style = "compact".into(); d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]; }).await;
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "all" }));
    let first = w.call_of(101, "Engine 5, respond.", 300, &[(1, 0, "Dispatch")]);
    w.bot.call(&first);
    until("the message", || (posts(&w, "200001").len() == 1).then_some(())).await;
    w.bot.call(&w.call_of(101, "Engine 5, copy.", 300, &[(5, 0, "E5")]));
    let edit = w.mock.when("the edit", |r| r.method == "PATCH" && r.path.starts_with("/channels/200001/messages/")).await;
    assert_eq!(edit.body["embeds"][0]["description"], "**Dispatch:** Engine 5, respond.\n**E5:** Engine 5, copy.");
    assert_eq!((edit.files, edit.body["attachments"].as_array().unwrap().len()), (1, 1), "one recording of both");

    let mut later = w.call(101, "Much later.");
    later.started_at += 60_000;
    w.bot.call(&later);
    until("a new message", || (posts(&w, "200001").len() == 2).then_some(())).await;

    // Deleted by someone: what's new gets its own message, without what was deleted.
    w.mock.messages.lock().unwrap().clear();
    let mut last = w.call(101, "After that.");
    last.started_at += 61_000;
    w.bot.call(&last);
    until("another", || (posts(&w, "200001").len() == 3).then_some(())).await;
    assert_eq!(posts(&w, "200001")[2].body["embeds"][0]["description"], "After that.");
    no_pings(&w);
}

#[tokio::test]
async fn channels_move_when_they_are_grouped_another_way() {
    let w = world(|d| { d.talkgroup_channels = true; d.talkgroup_groups = "service".into(); }).await;
    w.set("UPDATE talkgroups SET area='Sample County' WHERE tgid=101");
    w.bot.call(&w.call(101, "Engine 5 to Main Street"));
    let group_of = |name: &str| {
        let all = w.mock.channels.lock().unwrap();
        let id = all.iter().find(|c| c["type"] == 0 && c["topic"].as_str().is_some_and(|t| t.contains(name)))?["parent_id"].clone();
        all.iter().find(|c| c["id"] == id).and_then(|c| c["name"].as_str().map(str::to_string))
    };
    until("made", || group_of(":101]")).await;
    assert_eq!(group_of(":101]").as_deref(), Some("Fire"));
    w.cfg.update(|c| c.notify.discord.talkgroup_groups = "area".into()).unwrap();
    until("moved", || group_of(":101]").filter(|g| g == "Sample County")).await;
    // A new one goes there at once.
    w.set("UPDATE talkgroups SET area='Sample County' WHERE tgid=102");
    w.bot.call(&w.call(102, "Traffic stop on Main Street"));
    until("the second", || group_of(":102]").filter(|g| g == "Sample County")).await;
}

#[tokio::test]
async fn organizing_shows_a_plan_and_then_does_what_was_ticked() {
    let w = world(|_| {}).await;
    w.set("UPDATE talkgroups SET area='Sample County'");
    let channel = |id: &str, kind: u8, name: &str, topic: &str, parent: Option<&str>, position: i64| serde_json::json!({ "id": id, "type": kind, "name": name, "topic": topic, "parent_id": parent, "position": position });
    w.mock.channels.lock().unwrap().extend([
        channel("210001", 4, "Sample County", "", None, 0), channel("210002", 0, "pd-north", "[sm:tg:1:102]", Some("210001"), 1), channel("210003", 0, "rules", "", Some("210001"), 2),
        channel("210004", 0, "fire-disp", "[sm:tg:1:101]", Some("210001"), 3), channel("210005", 0, "ems-ops", "[sm:tg:1:103]", None, 4),
    ]);
    w.cfg.update(|c| {
        let d = &mut c.notify.discord;
        d.talkgroup_channels = true;
        d.organize.names = "number".into();
    }).unwrap();
    until("the question", || w.bot.waiting()).await;
    let plan = w.bot.plan().await.unwrap();
    assert_eq!((plan.changes.len(), plan.reorder.len(), plan.remove.len()), (3, 0, 0), "{plan:?}");
    assert!(plan.changes.iter().any(|c| c.id == "210005" && c.to.as_deref() == Some("Sample County") && c.rename.as_deref() == Some("103-ems-ops")));
    let find = |id: &str| w.mock.channels.lock().unwrap().iter().find(|c| c["id"] == *id).unwrap().clone();
    assert_eq!(find("210004")["name"], "fire-disp", "only looked at so far");

    w.cfg.update(|c| c.notify.discord.organize.order = "number".into()).unwrap();
    assert_eq!(w.bot.organize(&["210005".into(), "210004".into()], |_, _| {}).await.unwrap(), 2);
    assert_eq!((find("210004")["name"].as_str(), find("210002")["name"].as_str()), (Some("101-fire-disp"), Some("pd-north")), "one wasn't ticked");
    let place = |id: &str| find(id)["position"].as_i64().unwrap();
    assert!(place("210004") < place("210003") && place("210003") < place("210002") && place("210002") < place("210005"), "in order around somebody's own channel");
    assert_eq!(w.bot.waiting(), None);
}

#[tokio::test]
async fn quiet_channels_are_put_aside_until_they_speak() {
    let w = with_a_channel_in("Sample County", true).await;
    w.cfg.update(|c| c.notify.discord.organize.quiet_days = 7).unwrap();
    until("put aside", || group_of(&w, 101).filter(|g| g == "Quiet channels")).await;
    w.set(&format!("UPDATE talkgroups SET last_call_at={} WHERE tgid=101", sm_core::now_ms()));
    w.bot.call(&w.call(101, "Engine 5 to Main Street"));
    until("back", || group_of(&w, 101).filter(|g| g == "Sample County")).await;
}

#[tokio::test]
async fn talkgroups_that_were_not_picked_get_no_channel() {
    let w = world(|d| { d.talkgroup_channels = true; d.organize.pick = "some".into(); d.organize.services = vec!["fire".into()]; }).await;
    w.bot.call(&w.call(102, "Traffic stop on Main Street"));
    w.bot.call(&w.call(101, "Engine 5 to Main Street"));
    until("the picked one", || group_of(&w, 101)).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(group_of(&w, 102), None);
}

/// A server from before the update: one channel of talkgroup 101 in `category`.
async fn with_a_channel_in(category: &str, is_right: bool) -> World {
    // Off at first, so the channel is there before the bot looks.
    let w = world(|_| {}).await;
    w.set("UPDATE talkgroups SET area='Sample County'");
    let channel = |id: &str, kind: u8, name: &str, topic: &str, parent: Option<&str>| serde_json::json!({ "id": id, "type": kind, "name": name, "topic": topic, "parent_id": parent });
    w.mock.channels.lock().unwrap().extend([channel("210001", 4, category, "", None), channel("210002", 0, "fire-disp", "[sm:tg:1:101]", Some("210001"))]);
    w.cfg.update(|c| c.notify.discord.talkgroup_channels = true).unwrap();
    if !is_right {
        until("the question", || w.bot.waiting()).await;
    }
    w
}
fn has(w: &World, category: &str) -> bool {
    w.mock.channels.lock().unwrap().iter().any(|c| c["type"] == 4 && c["name"] == category)
}
fn group_of(w: &World, tgid: i64) -> Option<String> {
    let all = w.mock.channels.lock().unwrap();
    let id = all.iter().find(|c| c["type"] == 0 && c["topic"].as_str().is_some_and(|t| t.contains(&format!(":{tgid}]"))))?["parent_id"].clone();
    all.iter().find(|c| c["id"] == id).and_then(|c| c["name"].as_str().map(str::to_string))
}

#[tokio::test]
async fn channels_from_before_an_update_move_once_somebody_agrees() {
    let w = with_a_channel_in("Fire", false).await;
    assert_eq!(w.bot.waiting(), Some(1));
    // Until then nothing moves, and new ones go with the others.
    w.bot.call(&w.call(102, "Traffic stop on Main Street"));
    until("the second", || group_of(&w, 102)).await;
    assert_eq!((group_of(&w, 101).as_deref(), group_of(&w, 102).as_deref()), (Some("Fire"), Some("Police")));

    let police = w.mock.channels.lock().unwrap().iter().find(|c| c["name"] == "Police").unwrap()["id"].clone();
    w.mock.channels.lock().unwrap().push(serde_json::json!({ "id": "210009", "type": 2, "name": "Chat", "parent_id": police }));
    w.bot.group_by("area").unwrap();
    // The emptied ones go, except the one that somebody put a channel of their own in.
    until("the empty category to go", || (!has(&w, "Fire")).then_some(())).await;
    assert!(has(&w, "Police") && has(&w, "Sample County"));
    until("both moved", || (group_of(&w, 101).as_deref() == Some("Sample County") && group_of(&w, 102).as_deref() == Some("Sample County")).then_some(())).await;
    assert_eq!(w.bot.waiting(), None);
    until("remembered", || std::fs::read_to_string(w.dir.path().join("discord.json")).ok().filter(|s| s.contains(&format!("\"sorted_by\":\"{GUILD}:area\"")))).await;
    // Dragged back by hand, it stays there whatever else is changed.
    w.mock.channels.lock().unwrap().iter_mut().find(|c| c["id"] == "210002").unwrap()["parent_id"] = police;
    w.cfg.update(|c| c.notify.discord.map_images = !c.notify.discord.map_images).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!((group_of(&w, 101).as_deref(), w.bot.waiting()), (Some("Police"), None));
}

#[tokio::test]
async fn somebody_who_wants_services_gets_them_sorted_that_way() {
    let w = with_a_channel_in("Mixed", false).await;
    w.bot.group_by("service").unwrap();
    until("moved", || group_of(&w, 101).filter(|g| g == "Fire")).await;
    assert_eq!((w.cfg.get().notify.discord.talkgroup_groups.as_str(), w.bot.waiting()), ("service", None));
    until("the end", || std::fs::read_to_string(w.dir.path().join("discord.json")).ok().filter(|s| s.contains(&format!("\"sorted_by\":\"{GUILD}:service\"")))).await;
    assert!(has(&w, "Mixed"), "not a name the bot gives, so it's somebody's own");
}

#[tokio::test]
async fn the_summary_links_to_what_was_posted() {
    let w = world(|d| { d.summary_channel = true; d.talkgroup_channels = true; }).await;
    w.public.store(true, std::sync::atomic::Ordering::Relaxed);
    let call = w.call_of(101, "Traffic stop on Main Street", 300, &[(77, 0, "")]);
    w.bot.call(&call);
    let posted = w.mock.when("the call", |r| r.method == "POST" && r.body["embeds"][0]["description"].as_str().is_some_and(|t| t.contains("> Traffic stop") && t.contains("https://radio.test/clip/"))).await;
    let room = posted.path.split('/').nth(2).unwrap().to_string();
    let find = || std::fs::read_to_string(w.dir.path().join("discord.json")).ok().filter(|s| s.contains(&format!("\"{}\":[\"{room}\"", call.id)));
    until("it's remembered", find).await;
    let note = sm_discord::Note { priority: sm_core::Priority::P3, title: "Traffic stop".into(), detail: "One car stopped.".into(), call_id: Some(call.id) };
    w.bot.summary("Quiet.", &[note], true).await;
    let sent = w.mock.when("the summary", |r| r.body["embeds"][0]["title"].as_str().is_some_and(|t| t.contains("The last hour"))).await;
    let text = sent.body["embeds"][0]["description"].as_str().unwrap().to_string();
    assert!(text.contains(&format!("[💬 Message](https://discord.com/channels/{GUILD}/{room}/")) && text.contains(&format!("[▶️ Audio](https://radio.test/clip/{}", call.id)), "{text}");
}

#[tokio::test]
async fn ask_ai_opens_a_window_and_answers_what_is_typed() {
    let w = world(|d| d.commands = true).await.connected().await;
    let opened = w.mock.press(member(), "askai", json!([])).await;
    assert_eq!(opened.first["type"], 9);
    let typed = json!({ "custom_id": "askai", "components": [{ "type": 1, "components": [{ "type": 4, "custom_id": "question", "value": "What happened?" }] }] });
    assert!(w.mock.ask(member(), 5, typed).await.text().contains("which is off"));
}

#[tokio::test]
async fn calls_are_heard_by_link_by_file_or_both() {
    let w = world(|d| d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]).await;
    w.mock.channel(json!({ "id": "200001", "type": 0, "name": "all" }));
    let mut at = 0;
    // Setting, public address -> link, files.
    for (n, (audio, public, link, files)) in [("link", true, true, 0), ("link", false, false, 1), ("file", true, false, 1), ("both", true, true, 1), ("off", true, false, 0)].into_iter().enumerate() {
        w.cfg.update(|c| c.notify.discord.audio = audio.into()).unwrap();
        w.public.store(public, std::sync::atomic::Ordering::Relaxed);
        let mut c = w.call_of(101, "Engine 5.", 300, &[]);
        at += 60_000;
        c.started_at += at;
        w.bot.call(&c);
        until("the message", || (posts(&w, "200001").len() == n + 1).then_some(())).await;
        let sent = &posts(&w, "200001")[n];
        assert_eq!((sent.body["components"].to_string().contains(&format!("https://radio.test/clip/{}", c.id)), sent.files), (link, files), "{audio} {public}");
    }
}

#[tokio::test]
async fn a_transcript_is_fixed_in_a_window_by_those_who_may() {
    let w = world(|d| { d.commands = true; d.feeds = vec![DiscordFeed { enabled: true, channel_id: "200001".into(), what: "calls".into(), ..Default::default() }]; }).await.connected().await;
    let (a, b) = (w.call(101, "Engine five to mane street"), w.call(101, "Copy."));
    let id = format!("fix:{}", a.id);
    assert!(w.mock.press(manager(), &id, json!([])).await.text().contains("switched off"));
    let set = |who: &str| w.cfg.update(|c| { c.speech.training.enabled = true; c.speech.training.who = who.into(); }).unwrap();
    set("managers");
    assert!(w.mock.press(member(), &id, json!([])).await.text().contains("Only server managers"));

    let window = w.mock.press(manager(), &id, json!([])).await;
    let field = &window.first["data"]["components"][0]["components"][0];
    assert_eq!((&window.first["type"], &field["value"]), (&json!(9), &json!("Engine five to mane street")));
    let several = w.mock.press(manager(), &format!("fix:{},{}", a.id, b.id), json!([])).await;
    assert!(several.text().contains("Which one"), "{}", several.text());
    assert_eq!(w.mock.press(manager(), "whichfix", json!([b.id.to_string()])).await.first["data"]["custom_id"], format!("fix:{}", b.id));

    let typed = json!({ "custom_id": id, "components": [{ "type": 1, "components": [{ "type": 4, "custom_id": "text", "value": " Engine 5 to Main Street " }] }] });
    assert!(w.mock.ask(member(), 5, typed.clone()).await.text().contains("Only server managers"), "the window alone is no permission");
    assert!(w.mock.ask(manager(), 5, typed.clone()).await.text().contains("kept to learn from"));
    set("everyone");
    assert!(w.mock.ask(member(), 5, typed).await.text().contains("An admin looks at it"));
    let fixes = w.fixes.lock().unwrap();
    assert_eq!(fixes.iter().map(|f| (f.call, f.text.as_str(), f.sure)).collect::<Vec<_>>(), [(a.id, "Engine 5 to Main Street", true), (a.id, "Engine 5 to Main Street", false)]);
}
