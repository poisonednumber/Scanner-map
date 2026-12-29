//! Keeps talkgroup channels tidy: a plan somebody can look at first, carrying it out, and the hourly round that puts quiet
//! channels aside and the others in order.

use crate::Discord;
use crate::naming::{self, GROUPINGS, QUIET, Rank, group, is_named, talkgroup_of};
use crate::rest::Fail;
use crate::rooms::{CATEGORY, Channel, Rooms, VOICE};
use anyhow::{Context, Result, ensure};
use reqwest::Method;
use serde::Serialize;
use serde_json::{Value, json};
use sm_core::{config, now_ms};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);
const FIRST_ROUND: Duration = Duration::from_secs(300);
const EVERY: Duration = Duration::from_secs(3600);

/// What is to be done with one channel.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub id: String,
    pub name: String,
    /// Its new name.
    pub rename: Option<String>,
    /// The category it's in, and the one it goes to.
    pub from: Option<String>,
    pub to: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Categories whose channels get another order.
    pub reorder: Vec<String>,
    /// Categories that are left empty and go.
    pub remove: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Scope {
    /// Only the category that was chosen; quiet ones stay aside.
    Groups,
    /// Only quiet ones, to and fro.
    Quiet,
    All,
}

pub(crate) async fn run(me: Discord) {
    tokio::time::sleep(FIRST_ROUND).await;
    loop {
        me.tidy().await;
        tokio::time::sleep(EVERY).await;
    }
}

/// New places when these aren't in order yet. What has no rank is somebody's own and keeps its place.
fn reordered(mut now: Vec<(Channel, Option<Rank>)>) -> Option<Vec<(String, i64)>> {
    now.sort_by_key(|(c, _)| (c.position, c.id.parse::<u64>().unwrap_or(0)));
    let mut sorted: Vec<&(Channel, Option<Rank>)> = now.iter().filter(|(_, rank)| rank.is_some()).collect();
    sorted.sort_by_key(|(_, rank)| rank.as_ref());
    let mut sorted = sorted.into_iter();
    let wanted: Vec<&str> = now.iter().filter_map(|x| if x.1.is_some() { sorted.next() } else { Some(x) }).map(|(c, _)| c.id.as_str()).collect();
    let is_right = wanted.iter().zip(&now).all(|(w, (c, _))| *w == c.id);
    (!is_right).then(|| wanted.iter().zip(0..).map(|(id, n)| (id.to_string(), n)).collect())
}

/// The same for the categories, with the pinned ones on top. The others stay in the order they'd have without that.
fn categories_reordered(now: Vec<(Channel, Option<Rank>)>, pinned: &[String]) -> Option<Vec<(String, i64)>> {
    let mut all: Vec<Channel> = now.iter().map(|(c, _)| c.clone()).collect();
    let sorted = reordered(now);
    let place = |c: &Channel| sorted.as_ref().and_then(|s| s.iter().find(|(id, _)| *id == c.id)).map_or(c.position, |p| p.1);
    all.sort_by_key(|c| (place(c), c.id.parse::<u64>().unwrap_or(0)));
    let before: Vec<String> = all.iter().map(|c| c.id.clone()).collect();
    all.sort_by_key(|c| pinned.iter().position(|p| !p.trim().is_empty() && is_named(&c.name, p.trim())).unwrap_or(usize::MAX));
    let is_right = sorted.is_none() && all.iter().zip(&before).all(|(c, id)| c.id == *id);
    (!is_right).then(|| all.into_iter().zip(0..).map(|(c, n)| (c.id, n)).collect())
}

impl Discord {
    /// Whether this call's talkgroup gets a channel.
    pub(crate) fn has_channel(&self, d: &config::Discord, system: i64, tgid: i64) -> bool {
        if d.organize.pick != "some" {
            return true;
        }
        let tg = self.0.db.read(|c| sm_core::db::talkgroup(c, system, tgid)).unwrap_or_else(|e| { tracing::warn!("Discord: {e:#}"); None });
        naming::is_picked(d, &tg.unwrap_or_default(), system, tgid)
    }

    /// The hourly round. Nothing happens until somebody answered whether old channels move.
    pub async fn tidy(&self) {
        let Some(d) = self.settings().filter(|d| d.talkgroup_channels && (d.organize.quiet_days > 0 || d.organize.order != "off" || !d.organize.pinned.is_empty())) else { return };
        let _one = self.0.organizing.lock().await;
        if self.waiting().is_some() {
            return;
        }
        let round = async {
            let quiet = if d.organize.quiet_days > 0 { self.changes(&d, Scope::Quiet).await? } else { vec![] };
            let moved = self.apply(&d, &quiet, |_, _| {}).await?;
            self.remove_emptied(&d).await;
            self.put_in_order(&d).await?;
            Ok::<_, Fail>(moved)
        };
        match round.await {
            Ok(0) => {}
            Ok(n) => tracing::info!("Discord: moved {n} channels that went quiet or woke up"),
            Err(e) => tracing::warn!("Discord: tidying the channels stopped: {e}"),
        }
    }

    fn to_organize(&self) -> Result<config::Discord> {
        let d = self.settings().context("Connect the Discord bot first")?;
        ensure!(d.talkgroup_channels, "Turn on \"A channel for every talkgroup\" first");
        Ok(d)
    }
    /// What `organize` would do.
    pub async fn plan(&self) -> Result<Plan> {
        let d = self.to_organize()?;
        let changes = self.changes(&d, Scope::All).await?;
        let reorder = self.orders(&d).await?.into_iter().map(|(name, _)| name).collect();
        let going: BTreeSet<&str> = changes.iter().filter(|c| c.to.is_some()).map(|c| c.id.as_str()).collect();
        let all = self.0.rooms.channels();
        let mut remove = BTreeSet::new();
        for c in all.iter().filter(|c| going.contains(c.id.as_str())) {
            let Some(left) = self.own_group(&d, c).await? else { continue };
            let is_left_empty = all.iter().filter(|x| x.parent.as_ref() == Some(&left)).all(|x| going.contains(x.id.as_str()));
            if let Some(g) = self.0.rooms.channel(&left).filter(|_| is_left_empty) {
                remove.insert(g.name);
            }
        }
        Ok(Plan { changes, reorder, remove: remove.into_iter().collect() })
    }
    /// Carries the plan out for these channels.
    pub async fn organize(&self, ids: &[String], tell: impl Fn(usize, usize)) -> Result<usize> {
        let d = self.to_organize()?;
        let _one = self.0.organizing.try_lock().context("Channels are being moved already")?;
        // Whoever saw the list and said yes has answered that question too.
        self.agree(&d);
        let changes: Vec<Change> = self.changes(&d, Scope::All).await?.into_iter().filter(|c| ids.contains(&c.id)).collect();
        let done = self.apply(&d, &changes, tell).await?;
        self.remove_emptied(&d).await;
        self.put_in_order(&d).await?;
        self.0.state.change(|s| s.sorted_by = crate::groups::choice(&d));
        Ok(done)
    }

    /// The talkgroup channels that aren't as they were chosen to be.
    pub(crate) async fn changes(&self, d: &config::Discord, scope: Scope) -> Result<Vec<Change>, Fail> {
        self.load_rooms(d).await?;
        let mut changes = vec![];
        for c in self.0.rooms.channels() {
            let Some((system, tgid)) = talkgroup_of(&c) else { continue };
            let (tg, system_name) = self.talkgroup(system, tgid).await?;
            let is_quiet = d.organize.quiet_days > 0 && (!naming::is_picked(d, &tg, system, tgid) || naming::is_quiet(d, tg.last_call_at, &c.id, now_ms()));
            let is_aside = self.is_in(c.parent.as_deref(), QUIET);
            let want = if is_quiet { QUIET.to_string() } else { group(d, &tg, &system_name) };
            let is_wrong = !self.is_in(c.parent.as_deref(), &want) && match scope { Scope::Groups => !is_quiet, Scope::Quiet => is_quiet || is_aside, Scope::All => true };
            let name = naming::channel(d, &tg, tgid);
            let rename = Some(name).filter(|n| scope == Scope::All && *n != c.name);
            if is_wrong || rename.is_some() {
                let from = c.parent.as_deref().and_then(|p| self.0.rooms.channel(p)).map(|p| p.name);
                changes.push(Change { id: c.id, name: c.name, rename, from, to: is_wrong.then_some(want) });
            }
        }
        Ok(changes)
    }
    pub(crate) async fn apply(&self, d: &config::Discord, changes: &[Change], tell: impl Fn(usize, usize)) -> Result<usize, Fail> {
        let mut done = 0;
        for (n, change) in changes.iter().enumerate() {
            // Chosen again meanwhile: that choice has its own round.
            if self.is_changed(d) {
                break;
            }
            tell(n, changes.len());
            let mut body = json!({});
            if let Some(name) = &change.rename {
                body["name"] = name.as_str().into();
            }
            if let Some(to) = &change.to {
                body["parent_id"] = self.group_to_move_to(d, to).await?.into();
                if let Some(c) = self.0.rooms.channel(&change.id) && let Some(left) = self.own_group(d, &c).await? {
                    self.0.state.change(|s| s.emptied.insert(left));
                }
            }
            match self.quick(d, Method::PATCH, format!("/channels/{}", change.id), &body, PATIENCE).await {
                Ok(_) => {
                    self.0.rooms.changed(&change.id, body["name"].as_str(), body["parent_id"].as_str());
                    done += 1;
                }
                // One the bot may not touch, or that is gone, doesn't keep the others where they are.
                Err(Fail::Refused(..) | Fail::Forbidden(..) | Fail::Gone) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(done)
    }
    /// A quiet channel that has something to say goes back to the others.
    pub(crate) async fn wake(&self, d: &config::Discord, id: &str, group: &str) -> Result<(), Fail> {
        let Some(c) = self.0.rooms.channel(id).filter(|c| self.is_in(c.parent.as_deref(), QUIET)) else { return Ok(()) };
        let from = Some(QUIET.to_string());
        self.apply(d, &[Change { id: c.id, name: c.name, rename: None, from, to: Some(group.into()) }], |_, _| {}).await.map(|_| ())
    }

    /// The category a channel is in, when it has a name the bot gives. "My favourites" is somebody's own and stays.
    async fn own_group(&self, d: &config::Discord, c: &Channel) -> Result<Option<String>, Fail> {
        let Some(parent) = c.parent.as_deref().and_then(|p| self.0.rooms.channel(p)).filter(|p| p.kind == CATEGORY) else { return Ok(None) };
        let Some((system, tgid)) = talkgroup_of(c) else { return Ok(None) };
        let (tg, name) = self.talkgroup(system, tgid).await?;
        let is_ours = is_named(&parent.name, QUIET) || GROUPINGS.iter().any(|by| is_named(&parent.name, &group(&config::Discord { talkgroup_groups: (*by).into(), ..d.clone() }, &tg, &name)));
        Ok(is_ours.then_some(parent.id))
    }
    /// Deletes the categories this left without a single channel, as the server itself says at that moment.
    pub(crate) async fn remove_emptied(&self, d: &config::Discord) {
        let left = self.0.state.read(|s| s.emptied.clone());
        if left.is_empty() {
            return;
        }
        // No channel is made in one meanwhile.
        let _one = self.0.rooms.making.lock().await;
        let now = Rooms::default();
        if let Err(e) = now.load(&self.0.rest, d).await {
            tracing::warn!("Discord: the emptied categories stay: {e}");
            return;
        }
        let all = now.channels();
        for id in left.iter().filter(|id| all.iter().any(|c| c.id == **id && c.kind == CATEGORY) && all.iter().all(|c| c.parent.as_ref() != Some(*id))) {
            match self.delete_channel(d, id).await {
                Ok(()) => self.0.rooms.gone(id),
                Err(e) => tracing::warn!("Discord: an emptied category stays: {e:#}"),
            }
        }
        self.0.state.change(|s| s.emptied.clear());
    }

    /// For each category that isn't in order: its name, and its channels with their new places. Somebody's own channels in it keep theirs.
    async fn orders(&self, d: &config::Discord) -> Result<Vec<(String, Vec<(String, i64)>)>, Fail> {
        let is_sorted = d.organize.order != "off";
        if !is_sorted && d.organize.pinned.is_empty() {
            return Ok(vec![]);
        }
        let mut groups: BTreeMap<String, Vec<(Channel, Option<Rank>)>> = BTreeMap::new();
        let mut places: BTreeMap<String, Rank> = BTreeMap::new();
        let all = self.0.rooms.channels();
        for c in &all {
            let Some(parent) = c.parent.clone().filter(|_| is_sorted && c.kind != VOICE) else { continue };
            let mut rank = None;
            if let Some((system, tgid)) = talkgroup_of(c) {
                let (tg, system_name) = self.talkgroup(system, tgid).await?;
                rank = Some(naming::rank(&d.organize.order, &tg, tgid));
                if d.talkgroup_groups == "area_service" && self.is_in(Some(&parent), &group(d, &tg, &system_name)) && let Some(g) = self.0.rooms.channel(&parent) {
                    places.insert(parent.clone(), naming::group_rank(&tg, &system_name, &g.name));
                }
            }
            groups.entry(parent).or_default().push((c.clone(), rank));
        }
        let categories = all.iter().filter(|c| c.kind == CATEGORY).map(|c| (c.clone(), places.remove(&c.id))).collect();
        let mut orders: Vec<_> = categories_reordered(categories, &d.organize.pinned).map(|o| ("the groups themselves".to_string(), o)).into_iter().collect();
        for (parent, now) in groups {
            let name = self.0.rooms.channel(&parent).map(|p| p.name).unwrap_or_default();
            orders.extend(reordered(now).map(|o| (name, o)));
        }
        Ok(orders)
    }
    async fn put_in_order(&self, d: &config::Discord) -> Result<(), Fail> {
        for (_, places) in self.orders(d).await? {
            let body: Value = places.iter().map(|(id, n)| json!({ "id": id, "position": n })).collect();
            self.quick(d, Method::PATCH, format!("/guilds/{}/channels", d.guild_id), &body, PATIENCE).await?;
            self.0.rooms.placed(&places);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_countys_groups_stand_together_around_somebodys_own() {
        let at = |id: &str, position: i64, rank: Option<&str>| (Channel { id: id.into(), position, ..Default::default() }, rank.map(|r| (0, 0, r.to_string())));
        let now = || vec![at("3", 0, Some("bell 0")), at("9", 1, None), at("1", 2, Some("adams 1")), at("2", 3, Some("adams 0"))];
        let order: Vec<String> = reordered(now()).unwrap().into_iter().map(|(id, _)| id).collect();
        assert_eq!(order, ["2", "9", "1", "3"]);
        assert_eq!(reordered(vec![at("1", 0, Some("a")), at("9", 1, None), at("2", 5, Some("b"))]), None);
    }

    #[test]
    fn pinned_groups_come_first_and_the_rest_stay_as_they_were() {
        let at = |id: &str, name: &str, position: i64, rank: Option<&str>| (Channel { id: id.into(), name: name.into(), position, ..Default::default() }, rank.map(|r| (0, 0, r.to_string())));
        let now = |ranks: [Option<&str>; 2]| vec![at("1", "Fire", 0, ranks[0]), at("2", "Admin", 1, None), at("3", "EMS", 2, ranks[1]), at("4", "information", 3, None), at("5", "Admin 2", 4, None)];
        let ids = |o: Option<Vec<(String, i64)>>| o.map(|o| o.into_iter().map(|(id, _)| id).collect::<Vec<_>>().join(""));
        let pinned = ["Admin".to_string(), " Information ".into(), "Gone".into()];
        assert_eq!(ids(categories_reordered(now([None, None]), &pinned)).as_deref(), Some("25413"));
        assert_eq!(ids(categories_reordered(now([Some("b"), Some("a")]), &pinned)).as_deref(), Some("25431"), "sorted ones too");
        assert_eq!(ids(categories_reordered(now([None, None]), &[])), None);
        assert_eq!(ids(categories_reordered(now([None, None]), &["Fire".into(), "".into()])), None, "there already");
    }
}
