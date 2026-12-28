//! How well rules and a model read the test calls: `measure-reading <provider> <model> [url]`, or `measure-reading rules`.
#[path = "../tests/rules.rs"]
#[allow(dead_code, unused_imports)]
mod cases;

use serde_json::Value;
use sm_ai::{Ai, rules};
use sm_core::{Bus, ConfigStore};
use std::time::Instant;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = tempfile::tempdir()?;
    let cfg = ConfigStore::open(dir.path())?;
    let provider = a.first().cloned().unwrap_or("rules".into());
    if provider != "rules" {
        cfg.update(|c| {
            c.ai.provider = provider.clone();
            c.ai.model = a.get(1).cloned().unwrap_or_default();
            c.ai.url = a.get(2).cloned().unwrap_or_default();
        })?;
    }
    let bus = Bus::default();
    let ai = Ai::new(cfg.clone(), sm_engine::Manager::new(dir.path(), bus.clone()), bus);
    if provider != "rules" {
        println!("test button: {:?}", ai.test(&cfg.get().ai).await);
    }
    for (set, text) in [("tuned on", include_str!("../tests/data/calls.jsonl")), ("second set", include_str!("../tests/data/calls-2.jsonl")), ("third set", include_str!("../tests/data/calls-3.jsonl")), ("fourth set", include_str!("../tests/data/calls-4.jsonl")), ("held out", include_str!("../tests/data/calls-5.jsonl"))] {
        let (mut n, mut perfect, mut by_field, mut ms) = (0, 0, std::collections::BTreeMap::<String, u32>::new(), vec![]);
        for line in text.lines() {
            let v: Value = serde_json::from_str(line)?;
            let req = cases::request(&v);
            let start = Instant::now();
            let ex = if provider == "rules" { rules::extract(&req) } else { ai.extract(&req).await };
            ms.push(start.elapsed().as_millis());
            let bad = cases::differences(&v, &ex);
            n += 1;
            perfect += u32::from(bad.is_empty());
            for b in &bad {
                *by_field.entry(b.split(':').next().unwrap_or("").into()).or_default() += 1;
            }
            if !bad.is_empty() {
                println!("- [{}] {}\n      {}", ex.by, v["t"].as_str().unwrap_or(""), bad.join("\n      "));
            }
        }
        ms.sort_unstable();
        println!("{set}: {perfect}/{n} all right, wrong fields {by_field:?}, median {} ms, max {} ms\n", ms[ms.len() / 2], ms[ms.len() - 1]);
    }
    println!("{:?}", ai.status());
    Ok(())
}
