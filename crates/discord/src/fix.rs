//! "Fix" under posted calls: what was really said, typed in a window. The speech model can learn from it.

use crate::commands::{PRIVATE, Press, Reply, tell};
use crate::{Discord, look};
use serde_json::{Value, json};
use sm_core::{Call, config, db};
use sm_storage::examples::{Fix, Fixed, LONGEST_TEXT};

/// The list to choose one of several calls from.
pub const WHICH: &str = "whichfix";
const MESSAGE: u8 = 4;
const WINDOW: u8 = 9;

pub fn button(calls: &[i64]) -> Value {
    look::button(2, "✏️ Fix", look::naming("fix", calls.iter().copied()))
}
fn window(c: &Call) -> Value {
    let mut field = json!({ "type": 4, "custom_id": "text", "style": 2, "label": "What was really said?", "required": false, "max_length": LONGEST_TEXT, "placeholder": "Leave it empty if nobody said anything." });
    if !c.transcript.is_empty() {
        field["value"] = c.transcript.as_str().into();
    }
    json!({ "custom_id": format!("fix:{}", c.id), "title": "Fix this transcript", "components": [{ "type": 1, "components": [field] }] })
}

impl Discord {
    fn may_fix(&self, d: &config::Discord, p: &Press) -> Result<(), String> {
        let t = &self.0.cfg.get().speech.training;
        if !self.can(d).fix {
            return Err("Fixing transcripts is switched off in Scanner Map's settings.".into());
        }
        if !p.manager && t.who != "everyone" {
            return Err("Only server managers can fix transcripts. An admin can change that in Scanner Map's settings, under Training.".into());
        }
        Ok(())
    }

    /// The window for one call, or a list when the message has several. It has to be the first answer: Discord allows no other.
    pub(crate) async fn fix_window(&self, d: &config::Discord, p: &Press, id: &str) -> (u8, Value) {
        let say = |s: &str| (MESSAGE, json!({ "flags": PRIVATE, "content": s }));
        if let Err(why) = self.may_fix(d, p) {
            return say(&why);
        }
        let named = if id == WHICH { p.data["values"][0].as_str().unwrap_or_default() } else { id.trim_start_matches("fix:") };
        let ids: Vec<i64> = named.split(',').filter_map(look::number).take(25).collect();
        let calls = self.0.db.read_async(move |c| ids.into_iter().map(|id| db::call(c, id)).collect::<anyhow::Result<Vec<_>>>()).await;
        let calls: Vec<Call> = match calls {
            Ok(c) => c.into_iter().flatten().collect(),
            Err(e) => { tracing::error!("A call to fix couldn't be read: {e:#}"); return say("Something went wrong here. Scanner Map's log has the details.") }
        };
        match calls.as_slice() {
            [] => say("That call isn't kept any more."),
            [c] if c.transcript.chars().count() > LONGEST_TEXT => say("This transcript is too long for Discord. Fix it on the website."),
            [c] => (WINDOW, window(c)),
            many => {
                let options = many.iter().map(|c| {
                    let words = if c.transcript.trim().is_empty() { "(nothing written down)" } else { c.transcript.trim() };
                    (c.id.to_string(), words.to_string(), look::speakers(c).join(", "))
                }).collect();
                (MESSAGE, json!({ "flags": PRIVATE, "content": "Which one is wrong?", "components": look::choice(WHICH, "Choose a call", options) }))
            }
        }
    }

    pub(crate) async fn fixed(&self, d: &config::Discord, p: &Press, id: &str) -> Reply {
        // Checked again: the setting or the role may have changed while the window was open.
        if let Err(why) = self.may_fix(d, p) {
            return tell(why);
        }
        let Some(call) = look::number(id.trim_start_matches("fix:")) else { return tell("This window is too old.") };
        let text: String = p.data["components"][0]["components"][0]["value"].as_str().unwrap_or_default().trim().chars().take(LONGEST_TEXT).collect();
        if self.0.db.read_async(move |c| db::call(c, call)).await?.is_none() {
            return tell("That call isn't kept any more.");
        }
        let Some(host) = self.0.host.get() else { return tell("Scanner Map is still starting. Try again in a moment.") };
        let said = match host.fix(Fix { call, text, who: p.name.clone(), source: "discord", sure: p.manager }).await? {
            Fixed::Learned => "✅ Fixed, and kept to learn from. Thank you!",
            Fixed::Saved => "✅ Fixed. It can't be learned from: its recording is gone, or longer than half a minute.",
            Fixed::Waiting => "✅ Thank you! An admin looks at it before it counts.",
            Fixed::Settled => "An admin has checked this one already.",
            Fixed::Full => "This one can't be learned from: its recording is gone, it's longer than half a minute, or too many fixes are waiting.",
        };
        Ok(said.to_string().into())
    }
}
