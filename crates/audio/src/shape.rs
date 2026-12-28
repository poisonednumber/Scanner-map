//! Clean-up for transcription, and the small facts the interface shows.

use crate::{Pcm, resample, rms};

const SPEECH_RATE: u32 = 16_000;
const HIGH_PASS_HZ: f32 = 100.0;
/// Loud peaks are brought to about this level.
const TARGET_LEVEL: f32 = 0.6;
/// Near-silent calls aren't blown up into noise.
const MAX_GAIN: f32 = 8.0;
const FRAME_MS: usize = 20;
/// About -48 dBFS: quieter than any usable voice.
const SIGNAL_RMS: f32 = 0.004;
const MIN_SIGNAL_MS: usize = 200;

/// 16 kHz, without rumble and hum, at an even level.
pub fn for_speech(pcm: &Pcm) -> Pcm {
    let mut out = resample(pcm, SPEECH_RATE);
    high_pass(&mut out);
    let level = loud_level(&out.samples);
    if level > 0.0005 {
        let gain = (TARGET_LEVEL / level).min(MAX_GAIN);
        // tanh above 0.8 rounds peaks off instead of clipping them.
        out.samples.iter_mut().for_each(|s| {
            let v = *s * gain;
            *s = if v.abs() <= 0.8 { v } else { v.signum() * (0.8 + 0.2 * ((v.abs() - 0.8) / 0.2).tanh()) };
        });
    }
    out
}

/// Second-order Butterworth.
fn high_pass(pcm: &mut Pcm) {
    let w = std::f32::consts::TAU * HIGH_PASS_HZ / pcm.rate as f32;
    let (sin, cos) = w.sin_cos();
    let alpha = sin / std::f32::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    let (b0, b1, a1, a2) = ((1.0 + cos) / 2.0 / a0, -(1.0 + cos) / a0, -2.0 * cos / a0, (1.0 - alpha) / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    for s in &mut pcm.samples {
        let y = b0 * *s + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
        (x2, x1, y2, y1) = (x1, *s, y1, y);
        *s = y;
    }
}

/// The level only the loudest 1% of samples exceed; one click doesn't set it.
fn loud_level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut a: Vec<f32> = samples.iter().map(|s| s.abs()).collect();
    let at = (a.len() * 99 / 100).min(a.len() - 1);
    *a.select_nth_unstable_by(at, f32::total_cmp).1
}

/// False for silence and bare key-ups, which aren't worth transcribing.
pub fn has_signal(pcm: &Pcm) -> bool {
    let frame = pcm.rate as usize * FRAME_MS / 1000;
    frame > 0 && pcm.samples.chunks(frame).filter(|f| rms(f) > SIGNAL_RMS).count() * FRAME_MS >= MIN_SIGNAL_MS
}

/// Waveform outline, 0..255, scaled to the loudest part.
pub fn peaks(pcm: &Pcm, buckets: usize) -> Vec<u8> {
    let n = pcm.samples.len();
    if n == 0 || buckets == 0 {
        return vec![];
    }
    let raw: Vec<f32> = (0..buckets).map(|b| {
        let (from, to) = (b * n / buckets, ((b + 1) * n / buckets).max(b * n / buckets + 1).min(n));
        pcm.samples[from..to].iter().fold(0.0, |m: f32, s| m.max(s.abs()))
    }).collect();
    let top = raw.iter().fold(0.01, |m: f32, v| m.max(*v));
    raw.iter().map(|v| (v / top * 255.0) as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amp: f32) -> Pcm {
        Pcm { rate: 8000, samples: (0..8000).map(|i| amp * (i as f32 * hz * std::f32::consts::TAU / 8000.0).sin()).collect() }
    }

    #[test]
    fn levels_quiet_speech_but_not_silence() {
        let quiet = for_speech(&tone(800.0, 0.1));
        assert_eq!(quiet.rate, 16_000);
        assert!((0.5..0.7).contains(&loud_level(&quiet.samples)));
        assert!(loud_level(&for_speech(&tone(800.0, 0.001)).samples) < 0.01);
        assert!(loud_level(&for_speech(&tone(30.0, 0.05)).samples[4000..]) < 0.05, "hum is removed");
        assert!(for_speech(&tone(800.0, 1.0)).samples.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn signal_and_peaks() {
        assert!(has_signal(&tone(500.0, 0.1)));
        assert!(!has_signal(&Pcm { rate: 8000, samples: vec![0.0; 8000] }));
        assert!(!has_signal(&Pcm::default()));
        let mut click = Pcm { rate: 8000, samples: vec![0.0; 8000] };
        click.samples[100..500].fill(0.5);
        assert!(!has_signal(&click));
        let p = peaks(&click, 10);
        assert_eq!((p.len(), p[0], p[5]), (10, 255, 0));
        assert_eq!(peaks(&Pcm { rate: 8000, samples: vec![0.5; 3] }, 10).len(), 10);
    }
}
