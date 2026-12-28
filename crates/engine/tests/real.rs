//! Real engines on this computer. Not part of the normal run: it downloads gigabytes.
//! SM_DATA=<scratch folder> SM_MODEL=qwen3.5-4b cargo test --release -p sm-engine --test real -- --ignored --nocapture --test-threads 1

use sm_core::Bus;
use sm_engine::{EngineKind, Manager, detect_hardware, recommend};
use std::time::{Duration, Instant};

fn data() -> std::path::PathBuf {
    std::env::var_os("SM_DATA").expect("SM_DATA").into()
}

fn graphics_mb() -> i64 {
    let out = std::process::Command::new("nvidia-smi").args(["--query-gpu=memory.used", "--format=csv,noheader,nounits"]).output();
    out.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next()?.trim().parse().ok()).unwrap_or(0)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads an engine"]
async fn ai_answers() {
    let model = std::env::var("SM_MODEL").unwrap_or_else(|_| "qwen3.5-4b".into());
    println!("{:#?}", recommend(&detect_hardware()));
    let m = Manager::new(&data(), Bus::default());
    let t = Instant::now();
    m.install(EngineKind::Ai, &model, "auto").await.unwrap();
    println!("installed in {:.0} s", t.elapsed().as_secs_f32());
    let (before, t) = (graphics_mb(), Instant::now());
    let url = m.ensure_running(EngineKind::Ai, &model, "auto").await.unwrap();
    println!("loaded in {:.1} s: {:?}", t.elapsed().as_secs_f32(), m.status()[1]);
    let http = reqwest::Client::new();
    for _ in 0..2 {
        let t = Instant::now();
        let ask = serde_json::json!({"messages": [{"role": "user", "content": "Reply with JSON {\"address\":...,\"units\":[...]} for: Box alarm, 8400 block of Colesville Road, Silver Spring. Engine 716, Truck 716."}], "max_tokens": 200, "temperature": 0});
        let r: serde_json::Value = http.post(format!("{url}/v1/chat/completions")).header("content-type", "application/json").body(ask.to_string()).send().await.unwrap().json().await.unwrap();
        println!("{:.2} s: {}", t.elapsed().as_secs_f32(), r["choices"][0]["message"]["content"]);
        assert!(r["choices"][0]["message"]["content"].as_str().unwrap().contains("Colesville"));
    }
    assert_ne!(m.status()[1].accel, "cpu", "the graphics card should be used");
    println!("graphics memory used by it: {} MB", graphics_mb() - before);
    m.stop_all().await;
}

/// Needs the speech engine installed in SM_DATA already.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an installed engine"]
async fn a_broken_graphics_build_falls_back() {
    let server = std::fs::read_dir(data().join("engines/bin")).unwrap().flatten().find(|e| e.file_name().to_string_lossy().contains("whisper") && e.file_name().to_string_lossy().contains("cuda")).unwrap().path().join(format!("whisper-server{}", std::env::consts::EXE_SUFFIX));
    let good = std::fs::read(&server).unwrap();
    std::fs::write(&server, b"broken").unwrap();
    let m = Manager::new(&data(), Bus::default());
    let result = m.ensure_running(EngineKind::Speech, "large-v3-turbo", "auto").await;
    let status = m.status()[0].clone();
    std::fs::write(&server, good).unwrap();
    println!("{status:?}");
    result.unwrap();
    assert_eq!(status.state, "running");
    m.stop_all().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
}
