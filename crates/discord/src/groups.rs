//! Which category talkgroup channels belong in: asking before old ones move, and moving them when the choice changes.

use crate::naming::{group, is_named};
use crate::organize::{Change, Scope};
use crate::rest::Fail;
use crate::rooms::CATEGORY;
use crate::{Discord, locked};
use sm_core::{Event, Talkgroup, config};
use std::time::Duration;

/// Sorting channels when Discord can't be reached. The next restart or change of settings tries again too.
const TRIES: usize = 5;
const TRY_AGAIN: Duration = Duration::from_secs(60);
/// How channels were grouped before anybody could choose.
const BEFORE: &str = "service";

/// A grouping on a server, for remembering what was chosen and done.
pub(crate) fn choice(d: &config::Discord) -> String {
    format!("{}:{}", d.guild_id, d.talkgroup_groups)
}

impl Discord {
    pub(crate) async fn talkgroup(&self, system: i64, tgid: i64) -> Result<(Talkgroup, String), Fail> {
        self.0.db.read_async(move |c| {
            let name: String = c.query_row("SELECT name FROM systems WHERE id=?1", [system], |r| r.get(0)).unwrap_or_default();
            Ok((sm_core::db::talkgroup(c, system, tgid)?.unwrap_or_default(), name))
        }).await.map_err(|e| Fail::Offline(format!("our own database: {e:#}")))
    }

    /// Where a new channel goes: with the others, as long as nobody said whether those move.
    pub(crate) fn group_of(&self, d: &config::Discord, tg: &Talkgroup, system: &str) -> String {
        if self.waiting().is_some() {
            return group(&config::Discord { talkgroup_groups: BEFORE.into(), ..d.clone() }, tg, system);
        }
        group(d, tg, system)
    }
    /// How many channels wait for a yes or no before they move.
    pub fn waiting(&self) -> Option<usize> {
        (*locked(&self.0.waiting)).filter(|_| self.settings().is_some_and(|d| d.talkgroup_channels))
    }
    /// The answer. Channels are moved in the background.
    pub fn group_by(&self, by: &str) -> anyhow::Result<()> {
        self.0.cfg.update(|c| c.notify.discord.talkgroup_groups = by.into())?;
        self.agree(&self.0.cfg.get().notify.discord);
        let me = self.clone();
        tokio::spawn(async move { me.regroup().await });
        Ok(())
    }
    pub(crate) fn agree(&self, d: &config::Discord) {
        self.0.state.change(|s| s.agreed = choice(d));
        self.ask(None);
    }
    fn ask(&self, count: Option<usize>) {
        if std::mem::replace(&mut *locked(&self.0.waiting), count) != count {
            self.0.bus.send(Event::StatusChanged);
        }
    }

    /// Sorts the channels there are into the chosen groups, once per choice. Channels made before anybody chose are only
    /// counted, and wait for an answer.
    pub(crate) async fn regroup(&self) {
        for _ in 0..TRIES {
            let Some(d) = self.settings().filter(|d| d.talkgroup_channels) else { return };
            match self.regroup_once(&d).await {
                Ok(true) => return,
                // Chosen again meanwhile: go round for that one.
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!("Discord: sorting the channels into groups stopped: {e}");
                    tokio::time::sleep(TRY_AGAIN).await;
                }
            }
        }
    }
    /// True when there is nothing more to do for now.
    async fn regroup_once(&self, d: &config::Discord) -> Result<bool, Fail> {
        let _one = self.0.organizing.lock().await;
        let choice = choice(d);
        let (is_done, is_agreed) = self.0.state.read(|s| (s.sorted_by == choice, s.agreed == choice));
        if is_done {
            self.ask(None);
            return Ok(true);
        }
        let wrong: Vec<Change> = self.changes(d, Scope::Groups).await?;
        if !is_agreed && !wrong.is_empty() {
            self.ask(Some(wrong.len()));
            return Ok(true);
        }
        let moved = self.apply(d, &wrong, |_, _| {}).await?;
        if moved > 0 {
            tracing::info!("Discord: moved {moved} channels into their new groups");
        }
        if self.is_changed(d) {
            return Ok(false);
        }
        self.remove_emptied(d).await;
        self.0.state.change(|s| s.sorted_by = choice);
        self.ask(None);
        Ok(true)
    }
    pub(crate) fn is_changed(&self, d: &config::Discord) -> bool {
        self.settings().is_none_or(|now| choice(&now) != choice(d))
    }
    /// The category a channel is in, when it's one of these by name.
    pub(crate) fn is_in(&self, parent: Option<&str>, name: &str) -> bool {
        parent.and_then(|p| self.0.rooms.channel(p)).is_some_and(|p| p.kind == CATEGORY && is_named(&p.name, name))
    }
}
