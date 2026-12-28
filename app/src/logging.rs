//! Logs go to the console, to one file a day in `logs`, and to the health page.

use anyhow::Result;
use sm_core::now_ms;
use sm_server::{LogLine, LogStore};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

const KEEP_DAYS: usize = 14;
const NORMAL: &str = "info,hyper=warn,reqwest=warn,rustls=warn,tungstenite=warn,symphonia=error,symphonia_core=error,symphonia_bundle_mp3=error";

pub fn start(data: &Path) -> Result<LogStore> {
    let store = LogStore::default();
    let dir = data.join("logs");
    std::fs::create_dir_all(&dir)?;
    let filter = EnvFilter::try_from_env("SCANNER_MAP_LOG").unwrap_or_else(|_| NORMAL.into());
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_target(false).with_writer(crate::console::console))
        .with(Keep { store: store.clone(), file: Mutex::new(Daily { dir, day: String::new(), file: None }) })
        .init();
    Ok(store)
}

struct Keep {
    store: LogStore,
    file: Mutex<Daily>,
}
struct Daily {
    dir: PathBuf,
    day: String,
    file: Option<File>,
}
impl Daily {
    fn write(&mut self, l: &LogLine) {
        let day = crate::clock::utc(l.at, "%Y-%m-%d");
        if day != self.day {
            self.file = File::options().create(true).append(true).open(self.dir.join(format!("{day}.log"))).ok();
            self.day = day;
            let mut old: Vec<PathBuf> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "log")).collect();
            old.sort_unstable_by(|a, b| b.cmp(a));
            for p in old.into_iter().skip(KEEP_DAYS) {
                let _ = std::fs::remove_file(p);
            }
        }
        if let Some(f) = &mut self.file {
            let _ = writeln!(f, "{} {:5} {} {}", crate::clock::utc(l.at, "%H:%M:%S"), l.level, l.target, l.text);
        }
    }
}

struct Text(String);
impl Visit for Text {
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        let _ = if f.name() == "message" { write!(self.0, "{v:?}") } else { write!(self.0, " {}={v:?}", f.name()) };
    }
}
impl<S: tracing::Subscriber> Layer<S> for Keep {
    fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let mut t = Text(String::new());
        e.record(&mut t);
        let line = LogLine { at: now_ms(), level: e.metadata().level().as_str().to_lowercase(), target: e.metadata().target().split("::").next().unwrap_or_default().into(), text: t.0 };
        self.file.lock().unwrap_or_else(|e| e.into_inner()).write(&line);
        self.store.push(line);
    }
}
