//! What happens when someone presses a button or chooses from a list.

use crate::commands::{Press, Reply, tell};
use crate::listen::Want;
use crate::look;
use crate::rest::Fail;
use crate::text::escape;
use crate::{Discord, query};
use serde_json::json;
use sm_cad::IncidentEdit;
use sm_core::{Priority, config, db};

impl Discord {
    pub(crate) async fn press(&self, d: &config::Discord, p: &Press, id: &str) -> Reply {
        let can = self.can(d);
        let (what, rest) = id.split_once(':').unwrap_or((id, ""));
        let chosen = p.data["values"][0].as_str().unwrap_or_default();
        if what == "find" {
            let Some((key, page)) = rest.split_once(':').and_then(|(k, p)| Some((k.parse().ok()?, p.parse::<usize>().ok()?))) else { return tell("This button is too old.") };
            return self.search_page(key, page.min(1000), &can).await;
        }
        if what == "pick" {
            let Some(n) = look::number(chosen) else { return tell("Choose something from the list.") };
            return if rest == "inc" { self.show_incident(n, &can).await } else { self.show_call(n, &can).await };
        }
        if what == "play" {
            return self.play_these(p, rest.split(',').filter_map(look::number).take(25).collect()).await;
        }
        let Some(n) = look::number(rest) else { return tell("This button isn't known here any more.") };
        match what {
            "inc" | "map" => self.show_incident(n, &can).await,
            "where" => self.where_was(n).await,
            "calls" => {
                let list = self.0.db.read_async(move |c| query::incident_calls(c, n)).await?;
                if list.is_empty() {
                    return tell("It has no calls.");
                }
                let text = look::fitting(list.iter().rev().map(|c| look::call_line(&sm_core::Call { transcript: crate::text::cut(&c.transcript, 300), placement: None, ..c.clone() }, &can, true)), 3900);
                Ok(json!({ "embeds": [{ "title": format!("Calls of incident {n}"), "description": text, "color": 0x3E9BDC }] }).into())
            }
            "follow" => self.follow(d, p, n).await,
            "unfollow" => {
                self.0.state.unfollow(Some(&p.person), n);
                Ok(format!("You won't hear about incident {n} any more.").into())
            }
            "prio" => {
                p.must_manage()?;
                let options = [("p1", "P1", "Threat to life"), ("p2", "P2", "Urgent"), ("p3", "P3", "Normal"), ("p4", "P4", "Routine")];
                Ok(json!({ "content": "Which priority should it have?", "components": look::choice(&format!("setprio:{n}"), "Priority", options.map(|(v, l, t)| (v.into(), l.into(), t.into())).into()) }).into())
            }
            "setprio" => {
                let Some(prio) = Priority::parse(chosen) else { return tell("Choose a priority from the list.") };
                self.change(p, n, IncidentEdit { priority: Some(prio), ..Default::default() }, &format!("is now {}", chosen.to_uppercase())).await
            }
            "close" => {
                p.must_manage()?;
                Ok(json!({ "content": format!("Close incident {n} for everyone?"), "components": look::row(vec![look::button(4, "Yes, close it", format!("closeit:{n}"))]) }).into())
            }
            "closeit" => self.change(p, n, IncidentEdit { close: Some(true), ..Default::default() }, "is closed").await,
            _ => tell("This button isn't known here any more."),
        }
    }

    async fn change(&self, p: &Press, id: i64, edit: IncidentEdit, done: &str) -> Reply {
        // Checked again here: the list may be shown to someone else, or the role be gone by now.
        p.must_manage()?;
        match self.0.cad.edit(id, edit, &p.name).await {
            Ok(i) => Ok(format!("**{}** {done}.", escape(&look::incident_title(&i))).into()),
            Err(e) => { tracing::info!("A change from Discord wasn't made: {e:#}"); tell("That can't be changed. It may be closed, joined with another incident, or deleted.") }
        }
    }

    async fn follow(&self, d: &config::Discord, p: &Press, id: i64) -> Reply {
        let Some(i) = self.0.db.read_async(move |c| db::incident(c, id)).await?.filter(|i| i.closed_at.is_none()) else { return tell("That incident is closed.") };
        let dm = self.0.rest.post(&d.bot_token, "/users/@me/channels", &json!({ "recipient_id": p.person })).await?;
        let channel = dm["id"].as_str().unwrap_or_default().to_string();
        if !crate::text::is_id(&channel) {
            return tell("Discord didn't open a private conversation. Try again later.");
        }
        // Only a message that arrives proves that later ones will.
        let hello = json!({ "content": format!("You follow **{}**. News about it comes here.", escape(&look::incident_title(&i))), "allowed_mentions": crate::text::mentions(&[]),
            "components": look::row(vec![look::button(2, "Stop following", format!("unfollow:{id}"))]) });
        match self.post(d, &channel, &hello, vec![]).await {
            Err(Fail::Forbidden(_, 50007)) => return tell("You don't take private messages from this server. Allow them under the server's Privacy Settings, then press Follow again."),
            r => r.map(drop)?,
        }
        if !self.0.state.follow(&p.person, &channel, id) {
            return tell("You follow a lot already. Stop following something first.");
        }
        Ok("You'll get a private message when something changes.".to_string().into())
    }

    async fn play_these(&self, p: &Press, ids: Vec<i64>) -> Reply {
        let calls = self.0.db.read_async(move |c| ids.into_iter().map(|id| db::call(c, id)).collect::<anyhow::Result<Vec<_>>>()).await?;
        let calls: Vec<_> = calls.into_iter().flatten().filter(|c| c.has_audio).collect();
        if calls.is_empty() {
            return tell("Its audio isn't kept any more.");
        }
        let channel = match self.0.listen.view() {
            // It would play to other people.
            Some(v) if !p.manager && self.0.rooms.voice_of(&p.person).as_ref() != Some(&v.channel) => return tell(format!("Join <#{}> to play it there.", v.channel)),
            Some(v) if self.0.rooms.voice_of(&p.person).is_none_or(|own| own == v.channel) => v.channel,
            _ => self.go_live(p, None, false, Want::Asked).await?,
        };
        for c in calls {
            self.0.listen.play(Box::new(c));
        }
        Ok(format!("▶ Playing in <#{channel}>.").into())
    }
    async fn where_was(&self, id: i64) -> Reply {
        let Some(c) = self.0.db.read_async(move |c| db::call(c, id)).await? else { return tell("That call doesn't exist any more.") };
        let Some(x) = c.placement.as_ref().filter(|x| self.is_sure(x)) else { return tell("Where this was isn't known well enough for a map.") };
        let pin = crate::map::Pin { lat: x.lat, lon: x.lon, color: look::color(c.priority), radius_m: x.radius_m, label: String::new() };
        let Some(f) = self.picture(vec![pin]).await else { return tell(format!("📍 {}", escape(&x.label))) };
        Ok(crate::commands::Answer { body: json!({ "embeds": [{ "title": crate::text::cut(&escape(&x.label), 250), "color": look::color(c.priority), "image": { "url": format!("attachment://{}", f.name) } }] }), files: vec![f] })
    }
}
