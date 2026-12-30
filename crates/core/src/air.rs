//! What the recorders we are connected to are doing at this moment: calls on the air, their live sound, and how their
//! receivers are. Nothing here is stored.

use crate::Service;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::{Notify, broadcast, watch};

/// Samples in a second of `Voice`.
pub const VOICE_RATE: u32 = 8000;
/// About ten seconds of a very busy recorder, for listeners that stumble.
const VOICE_BUFFER: usize = 2048;

/// A call somebody is talking on.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnAir {
    /// The same for as long as the call lasts, on `Voice` too.
    pub key: String,
    /// The recorder's name for its system.
    #[serde(skip)]
    pub system_key: String,
    /// None until its first finished call has come in.
    pub system_id: Option<i64>,
    pub system_name: String,
    pub tgid: i64,
    pub label: String,
    pub service: Service,
    pub started_at: i64,
    pub freq_hz: Option<i64>,
    pub site: Option<String>,
    pub emergency: bool,
    /// Who spoke last.
    pub radio_id: Option<i64>,
    pub speaker: Option<String>,
}

/// A piece of a call's sound, as it is spoken.
#[derive(Debug)]
pub struct Voice {
    pub key: String,
    pub system_key: String,
    pub tgid: i64,
    pub samples: Vec<i16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Warn,
    Error,
}

/// Something the recorder says about itself.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trouble {
    /// The same while it lasts, however the figures change.
    pub key: String,
    pub level: Level,
    pub text: String,
    pub fix: String,
}

/// A radio plugged into the recorder, or a tower it follows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderHealth {
    /// "trunk_recorder_pro" or "sdrtrunk", and its version when it says.
    pub program: String,
    pub version: String,
    pub receivers: Vec<Part>,
    pub sites: Vec<Part>,
    pub troubles: Vec<Trouble>,
}

#[derive(Default)]
struct Source {
    calls: Vec<OnAir>,
    /// The systems whose live sound it can send.
    systems: BTreeSet<String>,
    health: RecorderHealth,
}

pub struct Air {
    sources: Mutex<BTreeMap<String, Source>>,
    /// Woken when the calls on the air change.
    pub changed: Notify,
    voice: broadcast::Sender<Arc<Voice>>,
    listeners: watch::Sender<usize>,
    /// Which of our systems a recorder means by a name.
    ids: Mutex<HashMap<String, i64>>,
    /// One run of a recorder may count its calls from 1 again.
    runs: AtomicU64,
}

impl Default for Air {
    fn default() -> Self {
        Self { sources: Mutex::default(), changed: Notify::new(), voice: broadcast::channel(VOICE_BUFFER).0, listeners: watch::channel(0).0, ids: Mutex::default(), runs: AtomicU64::new(1) }
    }
}

fn open<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Air {
    /// A number for one connection to a recorder, to keep its calls' keys apart from any other's.
    pub fn run(&self) -> u64 {
        self.runs.fetch_add(1, Ordering::Relaxed)
    }
    /// Everything on the air at this recorder.
    pub fn set(&self, source: &str, calls: Vec<OnAir>, systems: impl IntoIterator<Item = String>) {
        let systems: BTreeSet<String> = systems.into_iter().collect();
        let mut all = open(&self.sources);
        let s = all.entry(source.to_string()).or_default();
        if s.calls == calls && s.systems == systems {
            return;
        }
        (s.calls, s.systems) = (calls, systems);
        drop(all);
        self.changed.notify_one();
    }
    pub fn set_health(&self, source: &str, health: RecorderHealth) {
        open(&self.sources).entry(source.to_string()).or_default().health = health;
    }
    /// The line to this recorder broke, or it is no longer wanted.
    pub fn gone(&self, source: &str) {
        if open(&self.sources).remove(source).is_some() {
            self.changed.notify_one();
        }
    }
    pub fn clear(&self) {
        open(&self.sources).clear();
        self.changed.notify_one();
    }
    /// Every call on the air, and the systems that can be heard live.
    pub fn now(&self) -> (Vec<OnAir>, BTreeSet<String>) {
        let all = open(&self.sources);
        (all.values().flat_map(|s| s.calls.iter().cloned()).collect(), all.values().flat_map(|s| s.systems.iter().cloned()).collect())
    }
    pub fn health(&self) -> Vec<(String, RecorderHealth)> {
        open(&self.sources).iter().map(|(k, s)| (k.clone(), s.health.clone())).collect()
    }
    pub fn learn(&self, ids: HashMap<String, i64>) {
        *open(&self.ids) = ids;
    }
    pub fn system_id(&self, key: &str) -> Option<i64> {
        open(&self.ids).get(key).copied()
    }

    pub fn say(&self, voice: Voice) {
        // Nobody listening is normal.
        let _ = self.voice.send(Arc::new(voice));
    }
    /// Counts as a listener until it's dropped. Recorders send sound only while there is one.
    pub fn listen(self: &Arc<Self>) -> Listening {
        self.listeners.send_modify(|n| *n += 1);
        Listening { voice: self.voice.subscribe(), air: self.clone() }
    }
    pub fn listeners(&self) -> watch::Receiver<usize> {
        self.listeners.subscribe()
    }
}

pub struct Listening {
    pub voice: broadcast::Receiver<Arc<Voice>>,
    air: Arc<Air>,
}
impl Drop for Listening {
    fn drop(&mut self) {
        self.air.listeners.send_modify(|n| *n = n.saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorders_are_kept_apart_and_a_lost_one_leaves_nothing_on_the_air() {
        let air = Air::default();
        let call = |key: &str| OnAir { key: key.into(), ..Default::default() };
        air.set("a", vec![call("1")], ["north".to_string()]);
        air.set("b", vec![call("2")], ["south".to_string()]);
        assert_eq!(air.now().0.len(), 2);
        air.gone("a");
        let (calls, systems) = air.now();
        assert_eq!((calls[0].key.as_str(), calls.len(), systems.into_iter().collect::<Vec<_>>()), ("2", 1, vec!["south".to_string()]));
    }

    #[test]
    fn sound_is_asked_for_only_while_somebody_listens() {
        let air = Arc::new(Air::default());
        let count = air.listeners();
        let (one, two) = (air.listen(), air.listen());
        assert_eq!(*count.borrow(), 2);
        drop((one, two));
        assert_eq!(*count.borrow(), 0);
    }
}
