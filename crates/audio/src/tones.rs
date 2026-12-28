//! Pager and alert tones: two-tone sequential, long, pulsed and hi-low.
//!
//! Each short frame is a tone when nearly all its energy sits in one narrow
//! peak. Steady frames join into runs, and patterns of runs are pages. Voice
//! makes brief, wandering peaks, which the length and steadiness tests drop.

use crate::{Pcm, resample, rms};
use rustfft::{FftPlanner, num_complex::Complex};
use sm_core::{Tone, config};

const RATE: u32 = 8000;
const SIZE: usize = 512;
const HOP: usize = 160;
const HOP_MS: i64 = 20;
const MIN_HZ: f32 = 250.0;
const MAX_HZ: f32 = 3200.0;
/// Share of the energy in the peak that makes a frame a tone.
const PURITY: f32 = 0.62;
const MIN_RMS: f32 = 0.006;
const STEADY_HZ: f32 = 14.0;

#[derive(Debug, Clone)]
struct Run {
    hz: f32,
    start: i64,
    end: i64,
}
impl Run {
    fn len(&self) -> i64 {
        self.end - self.start
    }
    fn same(&self, other: &Self) -> bool {
        (self.hz - other.hz).abs() <= STEADY_HZ
    }
}

pub fn detect_tones(pcm: &Pcm, cfg: &config::Tones) -> Vec<Tone> {
    if !cfg.enabled || pcm.duration_ms() < 300 {
        return vec![];
    }
    let mut runs = runs(&resample(pcm, RATE));
    let mut found = vec![];
    take(&mut runs, &mut found, hi_low);
    take(&mut runs, &mut found, pulsed);
    take(&mut runs, &mut found, two_tone);
    take(&mut runs, &mut found, long);
    found.sort_by_key(|t| t.start_ms);
    for t in &mut found {
        t.label = label(t, cfg);
    }
    found
}

/// How many runs a pattern used, its kind and its frequencies.
type Match = Option<(usize, &'static str, Vec<f32>)>;

/// Applies a pattern along the runs; what it matches is used up.
fn take(runs: &mut Vec<Run>, found: &mut Vec<Tone>, pattern: fn(&[Run]) -> Match) {
    let mut i = 0;
    while i < runs.len() {
        if let Some((used, kind, freqs_hz)) = pattern(&runs[i..]) {
            let part: Vec<Run> = runs.drain(i..i + used).collect();
            found.push(Tone { kind: kind.into(), freqs_hz, start_ms: part[0].start, end_ms: part[used - 1].end, label: None });
        } else {
            i += 1;
        }
    }
}

fn round(hz: f32) -> f32 {
    (hz * 10.0).round() / 10.0
}
fn average(runs: impl Iterator<Item = f32>) -> f32 {
    let v: Vec<f32> = runs.collect();
    round(v.iter().sum::<f32>() / v.len().max(1) as f32)
}

fn hi_low(r: &[Run]) -> Match {
    let second = r.get(1)?;
    if (r[0].hz - second.hz).abs() < 40.0 {
        return None;
    }
    let n = 1 + r.windows(2).enumerate()
        .take_while(|(i, w)| w[1].start - w[0].end <= 200 && w[0].len() <= 900 && w[1].len() <= 900 && w[1].same(if i % 2 == 0 { second } else { &r[0] }))
        .count();
    (n >= 6).then(|| (n, "hi_low", vec![average(r[..n].iter().step_by(2).map(|x| x.hz)), average(r[1..n].iter().step_by(2).map(|x| x.hz))]))
}

fn pulsed(r: &[Run]) -> Match {
    let ok = |x: &Run| (40..=700).contains(&x.len());
    if !ok(&r[0]) {
        return None;
    }
    let n = 1 + r.windows(2).take_while(|w| ok(&w[1]) && w[1].same(&r[0]) && (20..=900).contains(&(w[1].start - w[0].end))).count();
    (n >= 4).then(|| (n, "pulsed", vec![average(r[..n].iter().map(|x| x.hz))]))
}

fn two_tone(r: &[Run]) -> Match {
    let (a, b) = (&r[0], r.get(1)?);
    let ok = (400..=4500).contains(&a.len()) && b.len() >= 900 && b.start - a.end <= 450 && (a.hz - b.hz).abs() >= 18.0;
    ok.then(|| (2, "two_tone", vec![round(a.hz), round(b.hz)]))
}

fn long(r: &[Run]) -> Match {
    (r[0].len() >= 1500).then(|| (1, "long", vec![round(r[0].hz)]))
}

fn label(t: &Tone, cfg: &config::Tones) -> Option<String> {
    cfg.known.iter()
        .filter(|k| !k.freqs_hz.is_empty() && k.freqs_hz.len() == t.freqs_hz.len())
        .filter_map(|k| {
            let worst = k.freqs_hz.iter().zip(&t.freqs_hz).map(|(want, got)| {
                let allowed = if k.tolerance_hz > 0.0 { k.tolerance_hz } else { (want * 0.015).max(6.0) };
                (want - got).abs() / allowed
            }).fold(0.0, f32::max);
            (worst <= 1.0).then_some((worst, k))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, k)| k.label.clone())
}

fn runs(pcm: &Pcm) -> Vec<Run> {
    let fft = FftPlanner::new().plan_fft_forward(SIZE);
    let window: Vec<f32> = (0..SIZE).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos()).collect();
    let bin = RATE as f32 / SIZE as f32;
    let mut frames: Vec<Option<f32>> = vec![];
    let mut buffer = vec![Complex::default(); SIZE];
    for start in (0..pcm.samples.len().saturating_sub(SIZE)).step_by(HOP) {
        let frame = &pcm.samples[start..start + SIZE];
        if rms(frame) < MIN_RMS {
            frames.push(None);
            continue;
        }
        for (b, (s, w)) in buffer.iter_mut().zip(frame.iter().zip(&window)) {
            *b = Complex::new(s * w, 0.0);
        }
        fft.process(&mut buffer);
        let power: Vec<f32> = buffer[..SIZE / 2].iter().map(|c| c.norm_sqr()).collect();
        // Below 200 Hz is hum and sub-audible signalling.
        let total: f32 = power[13..].iter().sum();
        let (peak, _) = power.iter().enumerate().skip(13).max_by(|a, b| a.1.total_cmp(b.1)).unwrap_or((0, &0.0));
        if peak < 14 || peak + 3 > power.len() || total <= 0.0 {
            frames.push(None);
            continue;
        }
        let purity = power[peak - 2..=peak + 2].iter().sum::<f32>() / total;
        // Between bins, from the peak's neighbours.
        let (l, c, r) = (power[peak - 1].max(1e-12).ln(), power[peak].max(1e-12).ln(), power[peak + 1].max(1e-12).ln());
        let shift = 0.5 * (l - r) / (l - 2.0 * c + r).min(-1e-6);
        let hz = (peak as f32 + shift.clamp(-0.5, 0.5)) * bin;
        frames.push((purity >= PURITY && (MIN_HZ..=MAX_HZ).contains(&hz)).then_some(hz));
    }

    let mut out: Vec<Run> = vec![];
    let mut current: Vec<f32> = vec![];
    let (mut first, mut last) = (0usize, 0usize);
    let mut close = |freqs: &mut Vec<f32>, first: usize, last: usize| {
        if freqs.len() >= 2 {
            freqs.sort_by(f32::total_cmp);
            // A frame sees 64 ms; it counts as tone when most of that is, so edges move in by about half.
            let start = first as i64 * HOP_MS + 20;
            out.push(Run { hz: freqs[freqs.len() / 2], start, end: (last as i64 * HOP_MS + 44).max(start + HOP_MS) });
        }
        freqs.clear();
    };
    for (i, f) in frames.iter().enumerate() {
        let Some(hz) = *f else { continue };
        let mean = current.iter().sum::<f32>() / current.len().max(1) as f32;
        // A dropout of up to two frames doesn't break a tone, unless it is one of many short pulses.
        let gap = if current.len() > 20 { 4 } else { 1 };
        if !current.is_empty() && ((hz - mean).abs() > STEADY_HZ || i - last > gap) {
            close(&mut current, first, last);
        }
        if current.is_empty() {
            first = i;
        }
        current.push(hz);
        last = i;
    }
    close(&mut current, first, last);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::config::{KnownTone, Tones};

    /// (Hz, ms) pieces in a row, 0 Hz for silence, with hiss under them.
    fn play(parts: &[(f32, i64)], hiss: f32) -> Pcm {
        let (mut seed, mut phase, mut samples) = (3u32, 0f32, vec![]);
        for (hz, ms) in parts {
            for _ in 0..ms * 8 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                phase += hz * std::f32::consts::TAU / 8000.0;
                let tone = if *hz > 0.0 { 0.3 * phase.sin() } else { 0.0 };
                samples.push(tone + hiss * ((seed >> 16) as f32 / 32768.0 - 1.0));
            }
        }
        Pcm { rate: 8000, samples }
    }
    fn kinds(pcm: &Pcm) -> Vec<(String, Vec<f32>)> {
        detect_tones(pcm, &Tones::default()).into_iter().map(|t| (t.kind, t.freqs_hz)).collect()
    }

    #[test]
    fn finds_each_pattern_through_noise() {
        for hiss in [0.0, 0.03, 0.08] {
            let page = play(&[(0.0, 300), (853.2, 1000), (960.0, 3000), (0.0, 500)], hiss);
            let got = kinds(&page);
            assert_eq!(got.len(), 1, "{got:?} at {hiss}");
            assert!(got[0].0 == "two_tone" && (got[0].1[0] - 853.2).abs() < 3.0 && (got[0].1[1] - 960.0).abs() < 3.0, "{got:?}");

            let warble: Vec<_> = (0..12).map(|i| (if i % 2 == 0 { 812.0 } else { 1516.0 }, 250)).collect();
            assert_eq!(kinds(&play(&warble, hiss))[0].0, "hi_low");
            let beeps: Vec<_> = (0..12).map(|i| (if i % 2 == 0 { 1000.0 } else { 0.0 }, 200)).collect();
            assert_eq!(kinds(&play(&beeps, hiss))[0].0, "pulsed");
            assert_eq!(kinds(&play(&[(0.0, 200), (1050.0, 4000)], hiss))[0].0, "long");
        }
    }

    #[test]
    fn stacked_pages_and_labels() {
        let cfg = Tones { enabled: true, known: vec![
            KnownTone { label: "Station 16".into(), freqs_hz: vec![853.2, 960.0], tolerance_hz: 0.0 },
            KnownTone { label: "Station 1".into(), freqs_hz: vec![953.7, 600.9], tolerance_hz: 5.0 },
        ] };
        let tones = detect_tones(&play(&[(853.2, 1000), (960.0, 3000), (0.0, 600), (953.7, 1000), (600.9, 3000)], 0.03), &cfg);
        assert_eq!(tones.iter().map(|t| t.label.as_deref()).collect::<Vec<_>>(), [Some("Station 16"), Some("Station 1")]);
        assert!((tones[0].end_ms - 4000).abs() < 80, "{tones:?}");
    }

    #[test]
    fn voice_like_sound_and_noise_are_not_tones() {
        // Harmonics of a gliding pitch, as in vowels.
        let mut phase = 0f32;
        let samples = (0..8000 * 6).map(|i| {
            let t = i as f32 / 8000.0;
            phase += (130.0 + 25.0 * (t * 3.0).sin()) * std::f32::consts::TAU / 8000.0;
            (1..12).map(|h| (phase * h as f32).sin() / h as f32).sum::<f32>() * 0.15 * (t * 9.0).sin().abs()
        }).collect();
        assert!(kinds(&Pcm { rate: 8000, samples }).is_empty());
        assert!(kinds(&play(&[(0.0, 5000)], 0.3)).is_empty());
        assert!(kinds(&Pcm::default()).is_empty());
    }
}
