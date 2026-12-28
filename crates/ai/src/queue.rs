//! One line for every request to the model: urgent ones first, no more at once than the model can take.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Prio {
    /// Somebody is looking at the screen, waiting.
    High,
    /// Calls coming in.
    Normal,
    /// Summaries and other background work.
    Low,
}

#[derive(Default)]
struct Line {
    running: usize,
    waiting: [VecDeque<oneshot::Sender<Turn>>; 3],
}

#[derive(Clone, Default)]
pub struct Queue(Arc<Mutex<Line>>);

/// Permission to use the model; giving it up lets the next one in.
pub struct Turn {
    queue: Queue,
    live: bool,
}
impl Drop for Turn {
    fn drop(&mut self) {
        if self.live {
            self.queue.next();
        }
    }
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Line> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub async fn turn(&self, prio: Prio, slots: usize) -> Turn {
        let wait = {
            let mut line = self.lock();
            let ahead = line.waiting[..=prio as usize].iter().any(|w| !w.is_empty());
            if line.running < slots.max(1) && !ahead {
                line.running += 1;
                return Turn { queue: self.clone(), live: true };
            }
            let (tx, rx) = oneshot::channel();
            line.waiting[prio as usize].push_back(tx);
            rx
        };
        // The sender lives in the queue, so this only fails if the queue is gone.
        wait.await.unwrap_or_else(|_| Turn { queue: self.clone(), live: false })
    }

    /// Hands the free place to whoever is next; one who gave up waiting is skipped.
    fn next(&self) {
        let mut line = self.lock();
        while let Some(tx) = line.waiting.iter_mut().find_map(VecDeque::pop_front) {
            match tx.send(Turn { queue: self.clone(), live: true }) {
                Ok(()) => return,
                // Still holding the lock: this one must not call `next` when dropped.
                Err(mut unused) => unused.live = false,
            }
        }
        line.running -= 1;
    }

    /// (running, waiting)
    pub fn load(&self) -> (usize, usize) {
        let line = self.lock();
        (line.running, line.waiting.iter().flatten().filter(|w| !w.is_closed()).count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn urgent_first_and_never_too_many() {
        let q = Queue::default();
        let first = q.turn(Prio::Normal, 1).await;
        let order = Arc::new(Mutex::new(vec![]));
        let mut jobs = vec![];
        for (name, prio) in [("low", Prio::Low), ("normal", Prio::Normal), ("high", Prio::High)] {
            let (q, order) = (q.clone(), order.clone());
            jobs.push(tokio::spawn(async move {
                let _t = q.turn(prio, 1).await;
                assert_eq!(q.load().0, 1);
                order.lock().unwrap().push(name);
            }));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // One that stops waiting must not block the rest.
        let gave_up = tokio::time::timeout(Duration::from_millis(5), q.turn(Prio::High, 1)).await;
        assert!(gave_up.is_err());
        assert_eq!(q.load(), (1, 3));
        drop(first);
        for j in jobs {
            j.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), ["high", "normal", "low"]);
        assert_eq!(q.load(), (0, 0));
    }

    #[tokio::test]
    async fn a_turn_given_to_someone_who_left_passes_on() {
        let q = Queue::default();
        let first = q.turn(Prio::Normal, 1).await;
        let mut wait = Box::pin(q.turn(Prio::Normal, 1));
        assert!(tokio::time::timeout(Duration::from_millis(5), &mut wait).await.is_err());
        drop(first); // the turn is now sent to `wait`, which never takes it
        drop(wait);
        assert_eq!(q.load(), (0, 0));
        q.turn(Prio::Low, 1).await;
    }
}
