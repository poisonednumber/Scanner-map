//! Which engines suit this computer, in words anyone can follow. Speech and AI
//! usually share one graphics card, so they are chosen together.

use crate::{Catalog, EngineKind, Hardware, Model, catalog};
use serde::{Deserialize, Serialize};

/// Graphics memory left for the screen and other programs.
const RESERVED_MB: u64 = 1200;
/// Below this a graphics chip is the kind built into a processor.
const MIN_GPU_MB: u64 = 3500;
/// NVIDIA makes none of those. A GTX 1050 with 3 GB writes calls down over three times faster than they were spoken.
const MIN_NVIDIA_MB: u64 = 2900;
/// Left over after a second speech engine, so a game or a video doesn't push one out.
const SPARE_MB: u64 = 2000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
    /// One line about this computer.
    pub summary: String,
    /// Strongest first; exactly one is recommended.
    pub tiers: Vec<Tier>,
    /// Limits worth knowing, in plain language.
    pub notes: Vec<String>,
    /// When there's room for speech engines side by side, for big systems.
    pub more_speech: Option<MoreSpeech>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoreSpeech {
    pub copies: u32,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    /// "best" | "light" | "speech_only"
    pub id: String,
    pub name: String,
    pub reason: String,
    pub recommended: bool,
    pub speech: Option<Choice>,
    /// None: built-in rules only, or an online AI service.
    pub ai: Option<Choice>,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub model: String,
    pub name: String,
    pub accel: String,
    pub reason: String,
    /// Expected, e.g. "a 10-second call in under a second".
    pub speed: String,
    pub size_bytes: u64,
    pub memory_mb: u64,
}

impl Recommendation {
    pub fn best(&self) -> Option<&Tier> {
        self.tiers.iter().find(|t| t.recommended)
    }
    /// Model and acceleration used when the settings say "pick for me".
    pub fn choice(&self, kind: EngineKind) -> Option<&Choice> {
        let of = |t: &'_ Tier| match kind {
            EngineKind::Speech => t.speech.is_some(),
            EngineKind::Ai => t.ai.is_some(),
        };
        let tier = self.best().filter(|t| of(t)).or_else(|| self.tiers.iter().find(|t| of(t)))?;
        match kind {
            EngineKind::Speech => tier.speech.as_ref(),
            EngineKind::Ai => tier.ai.as_ref(),
        }
    }
}

struct Plan<'a> {
    hw: &'a Hardware,
    catalog: Catalog,
}

impl Plan<'_> {
    fn accel(&self, kind: EngineKind) -> String {
        self.catalog.builds_for(kind, "auto", self.hw).first().map_or_else(|| "cpu".into(), |b| b.accel.clone())
    }

    fn choice(&self, kind: EngineKind, id: &str, accel: &str) -> Option<Choice> {
        let model = self.catalog.model(kind, id)?;
        let build = self.catalog.builds_for(kind, accel, self.hw).first().map_or(0, |b| b.size_bytes);
        Some(Choice {
            model: model.id.clone(), name: model.name.clone(), accel: accel.into(), reason: model.about.clone(),
            speed: speed(model, accel, self.hw), size_bytes: model.size_bytes + build, memory_mb: model.memory_mb,
        })
    }

    /// The strongest AI model within `budget_mb`.
    fn ai_within(&self, budget_mb: u64) -> Option<&Model> {
        self.catalog.models.iter().rev().find(|m| m.kind == EngineKind::Ai && m.memory_mb <= budget_mb)
    }

    fn tier(&self, id: &str, name: &str, reason: String, speech: Option<Choice>, ai: Option<Choice>) -> Tier {
        let download_bytes = speech.iter().chain(&ai).map(|c| c.size_bytes).sum();
        Tier { id: id.into(), name: name.into(), reason, recommended: false, speech, ai, download_bytes }
    }
}

fn speed(model: &Model, accel: &str, hw: &Hardware) -> String {
    match (model.kind, accel) {
        (EngineKind::Speech, "cuda" | "metal") => "a 10-second call in under a second".into(),
        (EngineKind::Speech, _) => {
            let slow = hw.cpu.cores < 6;
            match model.id.split(['.', '-']).next() {
                Some("tiny") => "a 10-second call in under a second",
                Some("base") if !slow => "a 10-second call in about a second",
                Some("small") if !slow => "a 10-second call in 2 to 4 seconds",
                Some("base") => "a 10-second call in a few seconds",
                _ => "a 10-second call can take 10 seconds or more",
            }.into()
        }
        (EngineKind::Ai, "cpu") => "10 to 30 seconds for each call".into(),
        (EngineKind::Ai, _) => "a second or two for each call".into(),
    }
}

/// Processor-only speech model that keeps up with a busy system.
fn cpu_speech(hw: &Hardware) -> &'static str {
    match (hw.cpu.cores, hw.ram_mb) {
        (8.., 7000..) => "small.en",
        (4.., 3500..) => "base.en",
        (_, 1500..) => "base.en-q5",
        _ => "tiny.en-q5",
    }
}

pub fn recommend(hw: &Hardware) -> Recommendation {
    let plan = Plan { hw, catalog: catalog() };
    let gpu = hw.gpus.iter().filter(|g| g.vram_mb >= if g.vendor == "nvidia" { MIN_NVIDIA_MB } else { MIN_GPU_MB }).max_by_key(|g| (g.vendor == "nvidia", g.vram_mb));
    let (speech_accel, ai_accel) = (plan.accel(EngineKind::Speech), plan.accel(EngineKind::Ai));
    let speech_on_gpu = gpu.is_some() && matches!(speech_accel.as_str(), "cuda" | "metal");
    let ai_on_gpu = gpu.is_some() && ai_accel != "cpu";
    let budget = gpu.map_or(0, |g| g.vram_mb.saturating_sub(RESERVED_MB));
    let card = gpu.map(|g| format!("{} with {} GB", g.name, (g.vram_mb as f64 / 1024.0).round()));

    // Turbo first; its small file when that is what lets an AI model fit beside it.
    let (speech_id, speech_mb) = if !speech_on_gpu {
        (cpu_speech(hw), 0)
    } else if budget >= 2450 + 3900 {
        ("large-v3-turbo", 2450)
    } else {
        ("large-v3-turbo-q5", 1200)
    };
    let speech = plan.choice(EngineKind::Speech, speech_id, if speech_on_gpu { &speech_accel } else { "cpu" });
    let strong_cpu = hw.cpu.cores >= 8 && hw.ram_mb >= 15_000;
    let ai_model = if ai_on_gpu { plan.ai_within(budget - speech_mb.min(budget)) } else { None };
    let cpu_ai = || if strong_cpu { plan.choice(EngineKind::Ai, "qwen3.5-2b", "cpu") } else { None };

    let mut tiers = vec![];
    if let Some(ai) = ai_model.and_then(|m| plan.choice(EngineKind::Ai, &m.id, &ai_accel)) {
        let place = if speech_on_gpu { "Both fit on your graphics card together, with room left for the screen." } else { "The AI runs on your graphics card and speech on the processor, so they don't get in each other's way." };
        tiers.push(plan.tier("best", "Best for this computer", format!("Runs everything here, nothing goes online. {place}"), speech.clone(), Some(ai.clone())));
        // A lighter pair for people who also play games or edit video on it.
        let half = plan.ai_within((budget / 2).saturating_sub(1200)).filter(|m| m.memory_mb < ai.memory_mb);
        if let Some(small) = half.and_then(|m| plan.choice(EngineKind::Ai, &m.id, &ai_accel)) {
            let light = if speech_on_gpu { plan.choice(EngineKind::Speech, "large-v3-turbo-q5", &speech_accel) } else { speech.clone() };
            tiers.push(plan.tier("light", "Lighter", "Leaves at least half of the graphics memory free for other programs.".into(), light, Some(small)));
        }
    } else if let Some(ai) = cpu_ai() {
        tiers.push(plan.tier("light", "Everything on this computer", "Works without a graphics card. The small AI model is slow, so on a busy system it falls behind; the built-in rules fill in.".into(), speech.clone(), Some(ai)));
    }
    let only = "Writes down every call here. Addresses, units and incidents come from the built-in rules. Add an online AI service at any time for better results.";
    tiers.push(plan.tier("speech_only", "Speech only", only.into(), speech, None));
    // On a processor the AI competes with speech, so speech alone is the safe start.
    let pick = if ai_on_gpu && tiers[0].id == "best" { 0 } else { tiers.len() - 1 };
    tiers[pick].recommended = true;
    let used = speech_mb + tiers[pick].ai.as_ref().filter(|_| ai_on_gpu).map_or(0, |a| a.memory_mb);
    let more_speech = more_speech(speech_on_gpu, budget.saturating_sub(used), speech_mb);

    Recommendation { more_speech, summary: summary(hw, card.as_deref()), tiers, notes: notes(hw, gpu.is_some(), speech_on_gpu) }
}

/// Measured on a fast graphics card: with room to spare, two engines finish 40 calls a sixth sooner and a third adds
/// hardly anything. On a full card two are slower than one. Not measured on processors, so not suggested there.
fn more_speech(on_gpu: bool, left_mb: u64, speech_mb: u64) -> Option<MoreSpeech> {
    let fits = on_gpu && left_mb >= speech_mb + SPARE_MB;
    fits.then(|| MoreSpeech { copies: 2, reason: "Your graphics card has room for a second transcriber. On a big or busy system the two share the calls and get through a rush about a sixth faster.".into() })
}

fn summary(hw: &Hardware, card: Option<&str>) -> String {
    let ram = (hw.ram_mb as f64 / 1024.0).round();
    match card {
        Some(card) => format!("{card} of graphics memory, {ram} GB of memory, {} processor cores.", hw.cpu.cores),
        None => format!("No graphics card that can help, {ram} GB of memory, {} processor cores.", hw.cpu.cores),
    }
}

fn notes(hw: &Hardware, has_gpu: bool, speech_on_gpu: bool) -> Vec<String> {
    let mut notes = vec![];
    if hw.os == "macos" {
        notes.push("There is no ready-made speech engine for Mac. Run \"brew install whisper-cpp\" once and Scanner Map uses it, or choose an online speech service.".into());
    } else if has_gpu && !speech_on_gpu {
        notes.push(if hw.os == "linux" {
            "The speech engine has no ready-made graphics card version for Linux, so speech runs on the processor. If you have built whisper.cpp yourself, put whisper-server on the PATH and Scanner Map uses it.".into()
        } else {
            "The speech engine only supports NVIDIA graphics cards on Windows, so speech runs on the processor. The AI can still use your card.".into()
        });
    }
    if hw.gpus.iter().any(|g| g.vendor == "nvidia" && g.vram_mb == 0) {
        notes.push("An NVIDIA card was found but its driver isn't answering. Install the NVIDIA driver to use it.".into());
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cpu, Gpu};

    #[test]
    fn a_second_transcriber_only_where_there_is_room() {
        let more = |hw: Hardware| recommend(&hw).more_speech.map(|m| m.copies);
        assert_eq!(more(pc("windows", "nvidia", 48, 8, 32)), Some(2));
        assert_eq!(more(pc("windows", "nvidia", 4, 8, 32)), None);
        assert_eq!(more(pc("windows", "", 0, 8, 16)), None);
    }

    fn pc(os: &str, vendor: &str, vram_gb: u64, cores: usize, ram_gb: u64) -> Hardware {
        let arch = if os == "macos" { "aarch64" } else { "x86_64" };
        let gpus = if vram_gb > 0 { vec![Gpu { vendor: vendor.into(), name: "Card".into(), vram_mb: vram_gb * 1024, driver: "621.4".into(), compute: 8.9 }] } else { vec![] };
        Hardware { os: os.into(), arch: arch.into(), cpu: Cpu { name: "CPU".into(), cores, threads: cores * 2 }, ram_mb: ram_gb * 1024, gpus }
    }
    fn picks(hw: &Hardware) -> (String, String) {
        let r = recommend(hw);
        assert_eq!(r.tiers.iter().filter(|t| t.recommended).count(), 1);
        let t = r.best().unwrap();
        (t.speech.as_ref().map(|c| format!("{}/{}", c.model, c.accel)).unwrap_or_default(), t.ai.as_ref().map(|c| format!("{}/{}", c.model, c.accel)).unwrap_or_default())
    }
    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn by_graphics_memory() {
        for (gb, speech, ai) in [
            (48, "large-v3-turbo/cuda", "qwen4-35b/cuda"), (32, "large-v3-turbo/cuda", "qwen4-35b/cuda"), (24, "large-v3-turbo/cuda", "qwen3.5-35b-compact/cuda"),
            (16, "large-v3-turbo/cuda", "gemma-4-12b/cuda"), (12, "large-v3-turbo/cuda", "gemma-4-12b/cuda"), (8, "large-v3-turbo/cuda", "qwen3.5-4b/cuda"),
            (6, "large-v3-turbo-q5/cuda", "qwen3.5-2b/cuda"), (4, "large-v3-turbo-q5/cuda", ""), (3, "large-v3-turbo-q5/cuda", ""),
        ] {
            assert_eq!(picks(&pc("windows", "nvidia", gb, 8, 32)), pair(speech, ai), "{gb} GB");
        }
    }

    #[test]
    fn both_always_fit_one_card() {
        for gb in 3..=80 {
            for t in recommend(&pc("windows", "nvidia", gb, 8, 32)).tiers {
                let used: u64 = t.speech.iter().chain(&t.ai).filter(|c| c.accel != "cpu").map(|c| c.memory_mb).sum();
                assert!(used + RESERVED_MB <= gb * 1024, "{gb} GB: {used} MB in {}", t.id);
            }
        }
    }

    #[test]
    fn other_computers() {
        assert_eq!(picks(&pc("windows", "", 0, 8, 16)), pair("small.en/cpu", ""));
        assert_eq!(picks(&pc("linux", "", 0, 4, 4)), pair("base.en/cpu", ""));
        assert_eq!(picks(&pc("windows", "amd", 16, 8, 32)), pair("small.en/cpu", "gemma-4-12b/vulkan"));
        assert_eq!(picks(&pc("linux", "nvidia", 24, 8, 32)), pair("small.en/cpu", "qwen3.5-35b/cuda"));
        assert!(recommend(&pc("linux", "nvidia", 24, 8, 32)).notes[0].contains("Linux"));
        assert!(recommend(&pc("macos", "apple", 16, 8, 24)).notes[0].contains("brew"));
        assert_eq!(picks(&Hardware::default()).0, "tiny.en-q5/cpu");
    }
}
