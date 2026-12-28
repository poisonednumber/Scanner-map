//! Runs the real engine over real files. Not part of the normal run: it downloads.
//!
//! SM_SAMPLES=<folder with manifest.json> SM_DATA=<scratch folder> SM_MODEL=base.en SM_ACCEL=cpu
//! cargo test --release -p sm-speech --test real -- --ignored --nocapture

use sm_audio::{align_sources, decode, detect_tones};
use sm_core::{Bus, CallSource, ConfigStore, Event};
use sm_engine::{EngineKind, Manager};
use sm_speech::{Speech, SpeechHint};
use std::time::Instant;

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).map(String::from).collect()
}

/// Word-level edit distance.
fn errors(want: &[String], got: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=got.len()).collect();
    for (i, w) in want.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, g) in got.iter().enumerate() {
            let cost = (last + usize::from(w != g)).min(row[j] + 1).min(row[j + 1] + 1);
            last = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[got.len()]
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads an engine"]
async fn transcribes_the_samples() {
    let var = |n: &str, or: &str| std::env::var(n).unwrap_or_else(|_| or.into());
    let samples = std::path::PathBuf::from(std::env::var("SM_SAMPLES").expect("SM_SAMPLES"));
    let data = std::path::PathBuf::from(std::env::var("SM_DATA").expect("SM_DATA"));
    std::fs::create_dir_all(&data).unwrap();
    let (model, accel) = (var("SM_MODEL", "base.en"), var("SM_ACCEL", "cpu"));
    let store = ConfigStore::open(&data).unwrap();
    store.update(|c| {
        c.speech.model = model.clone();
        c.speech.accel = accel.clone();
    }).unwrap();
    let bus = Bus::default();
    let mut events = bus.subscribe();
    let engines = Manager::new(&data, bus);
    let started = Instant::now();
    engines.install(EngineKind::Speech, &model, &accel).await.unwrap();
    let mut updates = 0;
    while let Ok(e) = events.try_recv() {
        if let Event::Progress { label, done, .. } = e {
            updates += 1;
            if done || updates % 40 == 1 {
                println!("progress: {label}");
            }
        }
    }
    println!("installed in {:.1} s, {updates} progress updates", started.elapsed().as_secs_f32());
    let speech = Speech::new(store.clone(), engines.clone());
    let started = Instant::now();
    println!("{} (first use {:.1} s)", speech.test(&store.get().speech).await.unwrap(), started.elapsed().as_secs_f32());
    println!("{:?}", engines.status()[0]);

    let manifest: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(samples.join("manifest.json")).unwrap()).unwrap();
    let vocabulary: Vec<String> = ["Colesville Road", "Georgia Avenue", "Reedie Drive", "New Hampshire Avenue", "Lockwood Drive", "University Boulevard", "Ellsworth Drive", "Fenton Street", "Holy Cross Hospital", "Wheaton", "Silver Spring"].map(String::from).into();
    let (mut wrong, mut total, mut audio_ms, mut took_ms) = (0, 0, 0, 0);
    for m in &manifest {
        let file = m["file"].as_str().unwrap();
        let started = Instant::now();
        let pcm = decode(&std::fs::read(samples.join(file)).unwrap(), file).unwrap();
        // Whole seconds, as Trunk Recorder Pro sends them.
        let sources: Vec<CallSource> = m["sources"].as_array().unwrap().iter().map(|s| CallSource { radio_id: s["src"].as_i64().unwrap(), pos_ms: s["pos"].as_f64().unwrap().round() as i64 * 1000, ..Default::default() }).collect();
        let spans = align_sources(&pcm, &sources);
        let tones = detect_tones(&pcm, &store.get().tones);
        let prepared = started.elapsed().as_millis();
        let t = speech.transcribe(&pcm, &SpeechHint { vocabulary: vocabulary.clone(), spans, ..Default::default() }).await.unwrap();
        let (want, got) = (words(m["text"].as_str().unwrap()), words(&t.text));
        let e = errors(&want, &got);
        (wrong, total, audio_ms, took_ms) = (wrong + e, total + want.len(), audio_ms + pcm.duration_ms(), took_ms + t.took_ms);
        println!("\n{file} {} ms audio, prepared in {prepared} ms, transcribed in {} ms, {e}/{} wrong, tones {:?}", pcm.duration_ms(), t.took_ms, want.len(), tones.iter().map(|t| (&t.kind, &t.freqs_hz)).collect::<Vec<_>>());
        for s in &t.segments {
            println!("   {:>5}-{:<5} {:?}: {}", s.start_ms, s.end_ms, s.radio_id, s.text);
        }
        assert!(t.segments.iter().all(|s| s.end_ms <= pcm.duration_ms() + 500 && s.start_ms <= s.end_ms));
    }
    println!("\nword errors {:.1}% ({wrong}/{total}), {:.1}x real time", wrong as f32 * 100.0 / total as f32, audio_ms as f32 / took_ms as f32);

    // A crash is noticed and repaired on the next call.
    let pid = engines.status()[0].pid.unwrap();
    let kill = if cfg!(windows) { std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output() } else { std::process::Command::new("kill").args(["-9", &pid.to_string()]).output() };
    assert!(kill.unwrap().status.success());
    let mut again = speech.test(&store.get().speech).await;
    if again.is_err() {
        // The back-off after an early crash.
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        again = speech.test(&store.get().speech).await;
    }
    println!("after a crash: {}", again.unwrap());
    assert!(engines.status()[0].restarts >= 1);
    if std::env::var_os("SM_LEAVE_RUNNING").is_some() {
        println!("left running: {:?}", engines.status()[0].pid);
        std::process::exit(0);
    }
    engines.stop_all().await;
    assert!(wrong * 4 < total, "too many errors");
}

/// SM_SAMPLES=<folder of .wav files> SM_DATA=<folder with the engine already there> SM_MODEL SM_ACCEL
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs an engine"]
async fn two_side_by_side() {
    let data = std::path::PathBuf::from(std::env::var("SM_DATA").expect("SM_DATA"));
    let store = ConfigStore::open(&data).unwrap();
    store.update(|c| {
        c.speech.model = std::env::var("SM_MODEL").expect("SM_MODEL");
        c.speech.accel = std::env::var("SM_ACCEL").expect("SM_ACCEL");
    }).unwrap();
    let engines = Manager::new(&data, Bus::default());
    let speech = Speech::new(store.clone(), engines.clone());
    speech.test(&store.get().speech).await.unwrap();
    let samples = std::env::var("SM_SAMPLES").expect("SM_SAMPLES");
    let calls: Vec<_> = std::fs::read_dir(samples).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "wav")).map(|f| decode(&std::fs::read(f.path()).unwrap(), "a.wav").unwrap()).collect();
    for copies in [1, 2, 2, 1] {
        store.update(|c| c.speech.copies = copies).unwrap();
        let started = Instant::now();
        let work: Vec<_> = calls.iter().cloned().map(|pcm| { let s = speech.clone(); tokio::spawn(async move { s.transcribe(&pcm, &SpeechHint::default()).await.unwrap() }) }).collect();
        for w in work {
            w.await.unwrap();
        }
        println!("{copies} at once: {} calls in {:.1} s, {:?}", calls.len(), started.elapsed().as_secs_f32(), speech.shares());
    }
    engines.stop_all().await;
}
