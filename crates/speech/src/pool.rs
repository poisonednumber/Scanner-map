//! Several transcribers sharing the work. Each call goes to whoever is expected to finish it first.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// One that failed is left alone this long, unless there's nobody else.
const REST: Duration = Duration::from_secs(60);
/// Work per second of sound before anything is known.
const FIRST_GUESS: f32 = 0.1;
/// How much the latest call counts in the average.
const LATEST: f32 = 0.2;
/// Starting on a call costs something, however short it is.
const SHORTEST_MS: i64 = 3000;

#[derive(Debug, Clone, Default)]
struct Seat {
    waiting_ms: i64,
    ratio: Option<f32>,
    done: u64,
    failed: Option<(Instant, String)>,
}
impl Seat {
    fn rests(&self) -> bool {
        self.failed.as_ref().is_some_and(|(at, _)| at.elapsed() < REST)
    }
    fn time_for(&self, ms: i64) -> f32 {
        (self.waiting_ms + ms) as f32 * self.ratio.unwrap_or(FIRST_GUESS)
    }
}

/// How one transcriber is doing.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub name: String,
    /// Calls since the program started.
    pub done: u64,
    /// Seconds of work for a ten-second call. None before its first.
    pub ten_seconds_in: Option<f32>,
    /// Why it's being skipped for the moment.
    pub trouble: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct Pool(Arc<Mutex<HashMap<String, Seat>>>);

/// A place in someone's line, given back when dropped.
pub(crate) struct Turn {
    pool: Pool,
    pub who: usize,
    key: String,
    ms: i64,
    started: Instant,
}

impl Pool {
    fn seats(&self) -> MutexGuard<'_, HashMap<String, Seat>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// `all`: the transcribers by name; `tried`: those that failed on this call. None when nobody is left.
    pub fn pick(&self, all: &[String], tried: &[usize], ms: i64) -> Option<Turn> {
        let ms = ms.max(SHORTEST_MS);
        let mut seats = self.seats();
        let seat = |k: &String| seats.get(k).cloned().unwrap_or_default();
        let (who, key) = all.iter().enumerate().filter(|(n, _)| !tried.contains(n)).min_by(|(_, a), (_, b)| {
            let (a, b) = (seat(a), seat(b));
            a.rests().cmp(&b.rests()).then(a.time_for(ms).total_cmp(&b.time_for(ms)))
        })?;
        seats.entry(key.clone()).or_default().waiting_ms += ms;
        Some(Turn { pool: self.clone(), who, key: key.clone(), ms, started: Instant::now() })
    }
    pub fn shares(&self, all: &[String]) -> Vec<Share> {
        let seats = self.seats();
        all.iter().map(|k| {
            let s = seats.get(k).cloned().unwrap_or_default();
            Share { name: k.clone(), done: s.done, ten_seconds_in: s.ratio.map(|r| r * 10.0), trouble: s.failed.filter(|(at, _)| at.elapsed() < REST).map(|(_, why)| why) }
        }).collect()
    }
}
impl Turn {
    pub fn worked(self) {
        let mut seats = self.pool.seats();
        if let Some(s) = seats.get_mut(&self.key) {
            let took = self.started.elapsed().as_millis() as f32;
            // Others in the same line are part of what it took.
            let ratio = took / s.waiting_ms.max(self.ms) as f32;
            s.ratio = Some(s.ratio.map_or(ratio, |r| r + (ratio - r) * LATEST));
            s.done += 1;
            s.failed = None;
        }
    }
    pub fn failed(self, why: String) {
        if let Some(s) = self.pool.seats().get_mut(&self.key) {
            s.failed = Some((Instant::now(), why));
        }
    }
}
impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(s) = self.pool.seats().get_mut(&self.key) {
            s.waiting_ms -= self.ms;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two() -> Vec<String> {
        vec!["here".into(), "there".into()]
    }

    #[test]
    fn work_is_shared_by_who_is_done_first() {
        let p = Pool::default();
        let a = p.pick(&two(), &[], 10_000).unwrap();
        let b = p.pick(&two(), &[], 10_000).unwrap();
        assert_eq!((a.who, b.who), (0, 1));
        drop(a);
        assert_eq!(p.pick(&two(), &[], 10_000).unwrap().who, 0, "a free one again");
        // Three times as fast gets three calls for each of the other's.
        for (k, r) in [("here", 0.3), ("there", 0.1)] { p.seats().get_mut(k).unwrap().ratio = Some(r); }
        drop(b);
        let turns: Vec<Turn> = (0..8).filter_map(|_| p.pick(&two(), &[], 10_000)).collect();
        assert_eq!(turns.iter().filter(|t| t.who == 1).count(), 6);
        drop(turns);
        assert!(p.seats().values().all(|s| s.waiting_ms == 0));
    }

    #[test]
    fn one_that_fails_rests_but_is_better_than_nobody() {
        let p = Pool::default();
        p.pick(&two(), &[], 5000).unwrap().failed("it's off".into());
        assert_eq!(p.pick(&two(), &[], 5000).unwrap().who, 1);
        assert_eq!(p.shares(&two())[0].trouble.as_deref(), Some("it's off"));
        assert_eq!(p.pick(&two(), &[1], 5000).unwrap().who, 0);
        assert!(p.pick(&two(), &[0, 1], 5000).is_none());
        p.pick(&two(), &[1], 5000).unwrap().worked();
        assert_eq!((p.shares(&two())[0].trouble.clone(), p.shares(&two())[0].done), (None, 1));
    }
}
