//! Writes to the terminal window without ever waiting for it.
//!
//! On Windows, clicking into a terminal window pauses everything written there until a key is pressed. Written to
//! directly, the next log line would then hold up whatever logged it, and soon the whole program.

use std::io::Write;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::Duration;

/// Lines kept for a paused window. What comes after is left out there; the log files have it all.
const WAITING_LINES: usize = 2000;
const LAST_WORDS: Duration = Duration::from_secs(1);

enum Job {
    Text(Vec<u8>),
    Tell(SyncSender<()>),
}

#[derive(Clone)]
pub struct Console(SyncSender<Job>);

impl Console {
    fn new(to: impl Write + Send + 'static) -> Self {
        let (tx, rx) = sync_channel(WAITING_LINES);
        std::thread::spawn(move || copy(&rx, to));
        Self(tx)
    }
    /// Waits for what was written so far, but not for a paused window.
    fn finish(&self, at_most: Duration) {
        let (tx, rx) = sync_channel(1);
        if self.0.try_send(Job::Tell(tx)).is_ok() {
            let _ = rx.recv_timeout(at_most);
        }
    }
}
impl Write for Console {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        let _ = self.0.try_send(Job::Text(text.to_vec()));
        Ok(text.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn copy(jobs: &Receiver<Job>, mut to: impl Write) {
    for job in jobs {
        match job {
            // Without a window there's nobody to tell.
            Job::Text(t) => { let _ = to.write_all(&t); }
            Job::Tell(done) => { let _ = to.flush(); let _ = done.try_send(()); }
        }
    }
}

pub fn console() -> Console {
    static ONE: OnceLock<Console> = OnceLock::new();
    ONE.get_or_init(|| Console::new(std::io::stderr())).clone()
}
pub fn say(line: &str) {
    let _ = console().write_all(format!("{line}\n").as_bytes());
}
/// Before the program ends, so its last lines are still seen.
pub fn finish() {
    console().finish(LAST_WORDS);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    #[derive(Clone, Default)]
    struct Window(Arc<Mutex<Vec<u8>>>);
    impl Write for Window {
        fn write(&mut self, t: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(t);
            Ok(t.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_paused_window_holds_nothing_up() {
        let window = Window::default();
        let mut c = Console::new(window.clone());
        let paused = window.0.lock().unwrap();
        let start = Instant::now();
        for _ in 0..WAITING_LINES * 2 {
            c.write_all(b"a line\n").unwrap();
        }
        c.finish(Duration::from_millis(50));
        assert!(start.elapsed() < Duration::from_secs(5));
        drop(paused);
    }

    #[test]
    fn everything_is_written_in_order_before_the_end() {
        let window = Window::default();
        let mut c = Console::new(window.clone());
        c.write_all(b"one\n").unwrap();
        c.write_all(b"two\n").unwrap();
        c.finish(Duration::from_secs(10));
        assert_eq!(*window.0.lock().unwrap(), b"one\ntwo\n");
    }
}
