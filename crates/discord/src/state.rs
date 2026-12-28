//! What has to survive a restart, in `discord.json`: which message shows which incident, who follows what,
//! and which voice channels are ours to delete.

use crate::outbox::To;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const DAY_MS: i64 = 86_400_000;
/// A closed incident can be opened again; after this its message is left alone.
const KEEP_CLOSED_MS: i64 = 2 * DAY_MS;
const MAX_FOLLOWS: usize = 25;
/// Enough for the summary of a busy hour.
const MAX_CALLS: usize = 600;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub version: u32,
    /// "12" for incident 12 in the incidents channel, "12@345" for a feed's channel.
    pub messages: BTreeMap<String, Posted>,
    pub summary: Option<Posted>,
    /// The message (channel, message) that tells of a call, for the latest calls.
    pub calls: BTreeMap<i64, (String, String)>,
    /// Person -> their private channel and the incidents they follow.
    pub follows: BTreeMap<String, Follower>,
    /// Fingerprint of the commands Discord has, so they're only sent when they changed.
    pub commands: String,
    /// Voice channels the bot made. Nothing else is ever deleted.
    pub made_voice: BTreeSet<String>,
    /// The server and grouping the talkgroup channels were last sorted by. Sorted once, they stay where people drag them.
    pub sorted_by: String,
    /// The same, for what somebody chose but that isn't done yet.
    pub agreed: String,
    /// Categories with a name the bot gives, that it moved channels out of. Deleted when nothing is left in them.
    pub emptied: BTreeSet<String>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Posted {
    pub channel: String,
    pub message: String,
    pub thread: Option<String>,
    /// The picture on the message: Discord's id for it and the place it shows.
    pub picture: Option<(String, String)>,
    /// What the message looks like now; the same again isn't sent.
    pub looks: String,
    pub closed: bool,
    pub at: i64,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Follower {
    pub channel: String,
    pub incidents: BTreeSet<i64>,
}

pub struct Store {
    path: PathBuf,
    saved: Mutex<Saved>,
}

impl Store {
    pub fn open(path: &Path) -> Self {
        let saved = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).map(read).unwrap_or_default();
        Self { path: path.into(), saved: Mutex::new(saved) }
    }
    fn lock(&self) -> MutexGuard<'_, Saved> {
        self.saved.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn read<T>(&self, f: impl FnOnce(&Saved) -> T) -> T {
        f(&self.lock())
    }
    /// Changes and saves. When the disk refuses, the change still counts until the next restart.
    pub fn change<T>(&self, f: impl FnOnce(&mut Saved) -> T) -> T {
        let mut s = self.lock();
        let before = s.clone();
        let out = f(&mut s);
        if *s != before && let Err(e) = write(&self.path, &s) {
            tracing::error!("Discord's message list couldn't be saved: {e:#}");
        }
        out
    }

    /// Remembers where calls were posted. Their talkgroup's own channel counts most; threads don't.
    pub fn said(&self, to: &To, channel: &str, message: &str, calls: impl Iterator<Item = i64>) {
        let own = match to { To::Talkgroup(..) => true, To::Channel(_) => false, To::Alerts | To::Thread(_) => return };
        self.change(|s| {
            for c in calls {
                if own || !s.calls.contains_key(&c) {
                    s.calls.insert(c, (channel.into(), message.into()));
                }
            }
            while s.calls.len() > MAX_CALLS {
                s.calls.pop_first();
            }
        });
    }
    /// Address of the message that tells of a call, or else of its incident.
    pub fn message(&self, guild: &str, call: Option<i64>, incident: Option<i64>) -> Option<String> {
        let (channel, message) = self.read(|s| {
            let posted = |i: i64| s.messages.get(&i.to_string()).map(|p| (p.channel.clone(), p.message.clone()));
            call.and_then(|c| s.calls.get(&c).cloned()).or_else(|| incident.and_then(posted))
        })?;
        Some(format!("https://discord.com/channels/{guild}/{channel}/{message}"))
    }

    pub fn tidy(&self, now: i64) {
        self.change(|s| s.messages.retain(|_, p| !p.closed || now - p.at < KEEP_CLOSED_MS));
    }
    pub fn followers(&self, incident: i64) -> Vec<String> {
        self.read(|s| s.follows.values().filter(|f| f.incidents.contains(&incident)).map(|f| f.channel.clone()).collect())
    }
    /// False when this person follows too many already.
    pub fn follow(&self, person: &str, channel: &str, incident: i64) -> bool {
        self.change(|s| {
            let f = s.follows.entry(person.into()).or_default();
            f.channel = channel.into();
            if f.incidents.len() >= MAX_FOLLOWS && !f.incidents.contains(&incident) {
                return false;
            }
            f.incidents.insert(incident);
            true
        })
    }
    /// `person`: only them; None: everyone.
    pub fn unfollow(&self, person: Option<&str>, incident: i64) {
        self.change(|s| {
            for (_, f) in s.follows.iter_mut().filter(|(p, _)| person.is_none_or(|x| x == p.as_str())) {
                f.incidents.remove(&incident);
            }
            s.follows.retain(|_, f| !f.incidents.is_empty());
        });
    }
}

fn write(path: &Path, s: &Saved) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s)?)?;
    Ok(std::fs::rename(&tmp, path)?)
}

/// Also reads the first bot's file: `{"12": ["channel","message"], "summary": [...]}`.
fn read(v: Value) -> Saved {
    if v["version"].is_u64() {
        return serde_json::from_value(v).unwrap_or_default();
    }
    let old: BTreeMap<String, (String, String)> = serde_json::from_value(v).unwrap_or_default();
    let posted = |(channel, message): (String, String)| Posted { channel, message, at: sm_core::now_ms(), ..Default::default() };
    let mut messages: BTreeMap<String, Posted> = old.into_iter().map(|(k, v)| (k, posted(v))).collect();
    let summary = messages.remove("summary");
    Saved { version: 2, messages, summary, ..Default::default() }
}
impl Saved {
    /// The incident number in a message's key.
    pub fn incident(key: &str) -> Option<i64> {
        key.split('@').next()?.parse().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calls_message_is_found_again() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("discord.json"));
        s.said(&To::Channel("5".into()), "100001", "7", [1, 2].into_iter());
        s.said(&To::Talkgroup(1, 1), "100002", "8", [1].into_iter());
        s.said(&To::Channel("5".into()), "100001", "9", [1].into_iter());
        s.said(&To::Thread(3), "100003", "9", [3].into_iter());
        s.change(|s| s.messages.insert("12".into(), Posted { channel: "100004".into(), message: "10".into(), ..Default::default() }));
        assert_eq!(s.message("1", Some(1), Some(12)).unwrap(), "https://discord.com/channels/1/100002/8", "its own channel wins");
        assert_eq!(s.message("1", Some(3), Some(12)).unwrap(), "https://discord.com/channels/1/100004/10");
        assert_eq!(s.message("1", Some(3), None), None);
        s.said(&To::Channel("5".into()), "100001", "9", 10..2000);
        assert_eq!(s.read(|s| (s.calls.len(), s.calls.contains_key(&1999), s.calls.contains_key(&1))), (MAX_CALLS, true, false));
    }

    #[test]
    fn the_first_bots_file_is_understood_and_nothing_is_lost_on_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord.json");
        std::fs::write(&path, r#"{"12":["100001","100002"],"summary":["100003","100004"]}"#).unwrap();
        let s = Store::open(&path);
        assert_eq!(s.read(|s| (s.messages["12"].message.clone(), s.summary.clone().unwrap().channel)), ("100002".into(), "100003".into()));
        assert!(s.follow("7", "100009", 12));
        s.change(|s| s.version = 2);
        let again = Store::open(&path);
        assert_eq!(again.followers(12), ["100009"]);
        assert_eq!(again.read(|s| s.messages.len()), 1);
        again.unfollow(None, 12);
        assert!(again.read(|s| s.follows.is_empty()));
    }

    #[test]
    fn a_broken_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord.json");
        std::fs::write(&path, "{\"12\":[").unwrap();
        assert!(Store::open(&path).read(|s| s.messages.is_empty()));
    }
}
