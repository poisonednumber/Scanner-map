//! What can be typed: the list Discord shows, and the way in for everything typed or pressed.

use crate::incidents::fingerprint;
use crate::rest::{Ask, Fail, File};
use crate::rooms::may;
use crate::text::{cut, mentions};
use crate::{Discord, query};
use reqwest::Method;
use serde_json::{Value, json};
use sm_core::config;
use std::time::Duration;

pub const PRIVATE: u64 = 1 << 6;
/// The button that asks for a question, and the window it opens.
pub const ASK: &str = "askai";
const PER_MINUTE: usize = 20;
/// Answers can be changed for 15 minutes; waiting that long helps nobody.
const PATIENCE: Duration = Duration::from_secs(60);

pub enum Oops {
    /// For whoever asked.
    Tell(String),
    /// For the log.
    Broke(anyhow::Error),
}
impl From<anyhow::Error> for Oops {
    fn from(e: anyhow::Error) -> Self {
        Self::Broke(e)
    }
}
impl From<Fail> for Oops {
    fn from(e: Fail) -> Self {
        Self::Tell(cut(&format!("That didn't work: {e}."), 500))
    }
}
pub fn tell<T>(why: impl Into<String>) -> Result<T, Oops> {
    Err(Oops::Tell(why.into()))
}
#[derive(Default)]
pub struct Answer {
    pub body: Value,
    pub files: Vec<File>,
}
impl From<Value> for Answer {
    fn from(body: Value) -> Self {
        Self { body, files: vec![] }
    }
}
impl From<String> for Answer {
    fn from(s: String) -> Self {
        json!({ "content": cut(&s, 2000) }).into()
    }
}
pub type Reply = Result<Answer, Oops>;

/// Someone typing a command or pressing a button.
pub struct Press {
    pub person: String,
    /// For the incident's history: "Alex (Discord)".
    pub name: String,
    pub manager: bool,
    pub data: Value,
}
impl Press {
    fn read(v: &Value, d: &config::Discord) -> Option<Self> {
        // What was typed in the window is the same as typing the command.
        let data = if v["type"] == 5 && v["data"]["custom_id"] == ASK {
            json!({ "name": "ask", "options": [{ "name": "question", "type": 3, "value": v["data"]["components"][0]["components"][0]["value"] }] })
        } else { v["data"].clone() };
        let user = if v["member"].is_object() { &v["member"]["user"] } else { &v["user"] };
        let rights: u64 = v["member"]["permissions"].as_str().and_then(|p| p.parse().ok()).unwrap_or(0);
        let role = v["member"]["roles"].as_array().into_iter().flatten().filter_map(Value::as_str).any(|r| d.manager_roles.iter().any(|m| m == r));
        let name = [&v["member"]["nick"], &user["global_name"], &user["username"]].into_iter().find_map(Value::as_str).unwrap_or("Someone");
        Some(Self { person: user["id"].as_str().filter(|i| crate::text::is_id(i))?.into(), name: format!("{} (Discord)", crate::text::plain(name, 40)), manager: role || rights & (may::ADMINISTRATOR | may::MANAGE_GUILD) != 0, data })
    }
    /// Options of the command, or of the part of it that was chosen ("/alert add").
    fn options(&self) -> &Vec<Value> {
        static NONE: Vec<Value> = vec![];
        let own = self.data["options"].as_array().unwrap_or(&NONE);
        match own.first() { Some(first) if first["type"] == 1 => first["options"].as_array().unwrap_or(&NONE), _ => own }
    }
    pub fn part(&self) -> &str {
        self.data["options"][0]["name"].as_str().unwrap_or_default()
    }
    fn value(&self, name: &str) -> &Value {
        self.options().iter().find(|o| o["name"] == name).map_or(&Value::Null, |o| &o["value"])
    }
    pub fn text(&self, name: &str) -> Option<String> {
        self.value(name).as_str().map(|s| cut(s.trim(), 500)).filter(|s| !s.is_empty())
    }
    pub fn number(&self, name: &str) -> Option<f64> {
        self.value(name).as_f64()
    }
    pub fn yes(&self, name: &str) -> bool {
        self.value(name) == &Value::Bool(true)
    }
    pub fn must_manage(&self) -> Result<(), Oops> {
        if self.manager { Ok(()) } else { tell("Only server managers can do that. An admin can add your role in Scanner Map's Discord settings.") }
    }
}

fn option(kind: u8, name: &str, about: &str) -> Value {
    json!({ "type": kind, "name": name, "description": about })
}
fn with(mut o: Value, more: &Value) -> Value {
    for (k, v) in more.as_object().into_iter().flatten() {
        o[k] = v.clone();
    }
    o
}
fn choices(all: &[(&str, &str)]) -> Value {
    json!({ "choices": all.iter().map(|(n, v)| json!({ "name": n, "value": v })).collect::<Vec<_>>() })
}

/// The commands these settings give. Discord checks names and types; who may do what is checked here, on every use.
pub fn list(d: &config::Discord) -> Value {
    const TEXT: u8 = 3;
    const WHOLE: u8 = 4;
    const YES: u8 = 5;
    const CHANNEL: u8 = 7;
    let must = json!({ "required": true });
    let find = json!({ "autocomplete": true });
    let share = || option(YES, "share", "Let everyone here see the answer");
    let hours = |max: u32| with(option(WHOLE, "hours", "How far back"), &json!({ "min_value": 1, "max_value": max }));
    let service = || with(option(TEXT, "service", "Only this service"), &choices(&[("Police", "police"), ("Fire", "fire"), ("EMS", "ems"), ("Public works", "public_works"), ("Other", "other")]));
    let priority = |about: &str| with(option(TEXT, "priority", about), &choices(&[("P1 only", "p1"), ("P2 and up", "p2"), ("P3 and up", "p3")]));
    let talkgroup = |about: &str| with(option(TEXT, "talkgroup", about), &find);
    let status = with(option(TEXT, "status", "Only units with this status"), &choices(&[("Available", "available"), ("Dispatched", "dispatched"), ("En route", "en_route"), ("On scene", "on_scene"), ("Transporting", "transporting"), ("At hospital", "at_hospital"), ("Out of service", "out_of_service")]));
    let command = |name: &str, about: &str, options: Value| json!({ "name": name, "description": about, "type": 1, "contexts": [0], "options": options });
    let mut all = vec![];
    if d.commands {
        all.extend([
            command("map", "A map of what's going on now", json!([with(option(TEXT, "incident", "Only this incident"), &find), service(), share()])),
            command("incidents", "Open incidents, most urgent first", json!([service(), priority("This urgent or more"), option(YES, "closed", "Also those closed in the last day"), share()])),
            command("units", "What units are doing", json!([service(), status, share()])),
            command("unit", "One unit: status, place, radios and last calls", json!([with(with(option(TEXT, "name", "Start typing its name"), &must), &find), share()])),
            command("search", "Find calls by what was said", json!([option(TEXT, "words", "Words that were said, or an address"), talkgroup("Only this talkgroup"), hours(8760), share()])),
            command("call", "One call, with its audio", json!([with(option(WHOLE, "number", "The call's number"), &json!({ "required": true, "min_value": 1 })), share()])),
            command("ask", "Ask a question about recent calls", json!([with(option(TEXT, "question", "For example: what happened on Main Street?"), &json!({ "required": true, "max_length": 500 })), hours(72), share()])),
            command("summary", "The last hour in short", json!([share()])),
            command("stats", "How busy it is", json!([hours(720), share()])),
            command("status", "Is everything working?", json!([])),
            command("alert", "Alerts for words, places and talkgroups", json!([
                with(option(1, "add", "Make a new alert (managers)"), &json!({ "options": [with(option(TEXT, "name", "What to call it"), &json!({ "required": true, "max_length": 80 })), option(TEXT, "words", "Any of these, with commas between"), talkgroup("Only on this talkgroup"), service(), priority("This urgent or more")] })),
                option(1, "list", "All alerts"),
                with(option(1, "remove", "Delete an alert (managers)"), &json!({ "options": [with(with(option(TEXT, "name", "Which one"), &must), &find)] })),
            ])),
        ]);
    }
    if d.voice {
        all.extend([
            command("listen", "Listen live in a voice channel", json!([talkgroup("Only this talkgroup; use the command again to add more"), service(), with(option(CHANNEL, "channel", "This voice channel; otherwise yours, or a new one"), &json!({ "channel_types": [2] })), option(YES, "new", "Make a channel that's removed when nobody listens")])),
            command("stop", "Stop listening live", json!([])),
        ]);
    }
    all.into()
}

impl Discord {
    /// Sends the command list when it changed. Runs beside the connection.
    pub(crate) fn settle(&self) {
        let me = self.clone();
        tokio::spawn(async move {
            let Some(d) = me.settings() else { return };
            let all = list(&d);
            let print = format!("{} {:x}", d.guild_id, fingerprint(&all.to_string()));
            if me.0.state.read(|s| s.commands == print) {
                return;
            }
            let r = async {
                let app = me.0.rest.get(&d.bot_token, "/oauth2/applications/@me").await?;
                let app = app["id"].as_str().unwrap_or_default().to_string();
                me.quick(&d, Method::PUT, format!("/applications/{app}/guilds/{}/commands", d.guild_id), &all, PATIENCE).await
            }.await;
            match r {
                Ok(_) => { me.0.state.change(|s| { s.commands = print; s.version = 2; }); me.fine("commands") }
                Err(e) => me.trouble("commands", &format!("Commands couldn't be set up: {e}. Invite the bot again with the link in the settings.")),
            }
        });
    }

    async fn answer(&self, v: &Value, kind: u8, data: Value) -> Result<(), Fail> {
        let (Some(id), Some(token)) = (v["id"].as_str(), v["token"].as_str()) else { return Ok(()) };
        self.0.rest.send("", Ask::new(Method::POST, format!("/interactions/{id}/{token}/callback")).body(&json!({ "type": kind, "data": data })).patience(Duration::from_secs(3))).await.map(drop)
    }

    pub(crate) async fn interaction(&self, v: Value) {
        if let Err(e) = self.respond(&v).await {
            // The text of the problem never holds the answer's address, which is as good as a password for 15 minutes.
            tracing::warn!("An answer on Discord didn't arrive: {e}");
        }
    }
    async fn respond(&self, v: &Value) -> Result<(), Fail> {
        let Some(d) = self.settings() else { return Ok(()) };
        let Some(p) = Press::read(v, &d) else { return Ok(()) };
        let id = p.data["custom_id"].as_str().unwrap_or_default();
        let private = json!({ "flags": PRIVATE });
        // Only stopping messages works outside the server, where those messages are.
        if v["guild_id"].as_str() != Some(d.guild_id.as_str()) && !id.starts_with("unfollow:") {
            return self.answer(v, if v["type"] == 4 { 8 } else { 4 }, if v["type"] == 4 { json!({ "choices": [] }) } else { with(private, &json!({ "content": "This bot only answers in its own server." })) }).await;
        }
        if v["type"] == 4 {
            let found = self.suggest(&p).await.unwrap_or_default();
            let found: Vec<Value> = found.into_iter().take(25).map(|(value, name)| json!({ "name": crate::text::plain(&name, 95), "value": value })).collect();
            return self.answer(v, 8, json!({ "choices": found })).await;
        }
        if !self.allow(&p.person, "anything", PER_MINUTE, Duration::from_secs(60)) {
            return self.answer(v, 4, with(private, &json!({ "content": "That's a lot at once. Try again in a minute." }))).await;
        }
        if v["type"] == 3 && id == ASK {
            let field = json!({ "type": 4, "custom_id": "question", "style": 2, "label": "Your question", "placeholder": "What happened on Main Street?", "required": true, "max_length": 500 });
            return self.answer(v, 9, json!({ "custom_id": ASK, "title": "Ask about recent calls", "components": [{ "type": 1, "components": [field] }] })).await;
        }
        if v["type"] == 3 && (id.starts_with("fix:") || id == crate::fix::WHICH) {
            let (kind, data) = self.fix_window(&d, &p, id).await;
            return self.answer(v, kind, data).await;
        }
        // Turning a page changes the message; everything else gets a new one.
        let paging = id.starts_with("find:");
        let open = p.yes("share");
        self.answer(v, if paging { 6 } else { 5 }, if open || paging { json!({}) } else { private }).await?;
        let reply = if v["type"] == 5 && id.starts_with("fix:") { self.fixed(&d, &p, id).await } else if v["type"] == 2 || v["type"] == 5 { self.command(&d, &p).await } else { self.press(&d, &p, id).await };
        let a = reply.unwrap_or_else(|o| match o {
            Oops::Tell(s) => s.into(),
            Oops::Broke(e) => { tracing::error!("Discord command: {e:#}"); "Something went wrong here. Scanner Map's log has the details.".to_string().into() }
        });
        self.finish(v, a).await
    }
    async fn finish(&self, v: &Value, a: Answer) -> Result<(), Fail> {
        let (app, token) = (v["application_id"].as_str().unwrap_or_default(), v["token"].as_str().unwrap_or_default());
        let mut body = json!({ "content": "", "embeds": [], "components": [], "attachments": a.files.iter().enumerate().map(|(i, f)| json!({ "id": i, "filename": f.name })).collect::<Vec<_>>() });
        body = with(body, &a.body);
        body["allowed_mentions"] = mentions(&[]);
        self.0.rest.send("", Ask::new(Method::PATCH, format!("/webhooks/{app}/{token}/messages/@original")).body(&body).files(a.files).patience(PATIENCE)).await.map(drop)
    }

    /// Fills in names while someone types.
    async fn suggest(&self, p: &Press) -> anyhow::Result<query::Options> {
        let Some(o) = p.options().iter().find(|o| o["focused"] == true) else { return Ok(vec![]) };
        let typed = cut(o["value"].as_str().unwrap_or_default(), 100);
        let what = format!("{} {}", p.data["name"].as_str().unwrap_or_default(), o["name"].as_str().unwrap_or_default());
        self.0.db.read_async(move |c| match what.as_str() {
            "map incident" => query::incidents_like(c, &typed),
            "unit name" => query::units_like(c, &typed),
            "alert name" => query::rules_like(c, &typed),
            w if w.ends_with(" talkgroup") => query::talkgroups_like(c, &typed),
            _ => Ok(vec![]),
        }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_list_follows_discords_rules_and_the_settings() {
        let d = config::Discord { commands: true, voice: true, ..Default::default() };
        fn check(v: &Value, seen: &mut usize) {
            for o in v.as_array().into_iter().flatten() {
                *seen += 1;
                let (name, about) = (o["name"].as_str().unwrap(), o["description"].as_str().unwrap());
                assert!(name.len() <= 32 && name.bytes().all(|b| b.is_ascii_lowercase()), "{name}");
                assert!((1..=100).contains(&about.chars().count()), "{about}");
                assert!(!(o["choices"].is_array() && o["autocomplete"] == true), "{name} has both");
                let required: Vec<bool> = o["options"].as_array().into_iter().flatten().map(|o| o["required"] == true).collect();
                assert!(required.is_sorted_by(|a, b| a >= b), "{name}: what's required comes first");
                check(&o["options"], seen);
            }
        }
        let mut n = 0;
        check(&list(&d), &mut n);
        assert!(n > 30);
        let names = |d: &config::Discord| list(d).as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(&config::Discord { voice: true, ..Default::default() }), ["listen", "stop"]);
        assert!(!names(&config::Discord { commands: true, ..Default::default() }).contains(&"listen".to_string()));
        assert!(names(&config::Discord::default()).is_empty());
    }

    #[test]
    fn managers_are_known_by_right_or_role() {
        let d = config::Discord { manager_roles: vec!["300001".into()], ..Default::default() };
        let who = |rights: &str, roles: Value| Press::read(&json!({ "member": { "user": { "id": "500001", "username": "@x" }, "permissions": rights, "roles": roles }, "data": {} }), &d).unwrap().manager;
        assert!(who("32", json!([])) && who("8", json!([])) && who("0", json!(["300001"])));
        assert!(!who("16", json!(["300002"])) && !who("", json!([])));
    }
}
