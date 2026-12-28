//! Windowed-sinc rate conversion.

use crate::Pcm;
use std::f64::consts::PI;

const ZERO_CROSSINGS: f64 = 16.0;

pub fn resample(pcm: &Pcm, rate: u32) -> Pcm {
    if pcm.rate == rate || pcm.rate == 0 || pcm.samples.is_empty() {
        return Pcm { rate, samples: pcm.samples.clone() };
    }
    let gcd = { let (mut a, mut b) = (pcm.rate, rate); while b != 0 { (a, b) = (b, a % b) } a };
    let (up, down) = ((rate / gcd) as usize, (pcm.rate / gcd) as usize);
    // When going down, the filter narrows to the new band so nothing folds back.
    let cutoff = (f64::from(rate) / f64::from(pcm.rate)).min(1.0) * 0.95;
    let half = (ZERO_CROSSINGS / cutoff).ceil() as i64;
    let taps = (2 * half + 1) as usize;
    // One filter per output phase; ordinary rates give a few hundred at most.
    let kernel = |phase: usize| -> Vec<f32> {
        let frac = phase as f64 / up as f64;
        let mut k: Vec<f64> = (-half..=half).map(|i| {
            let x = i as f64 - frac;
            let window = (PI * x / (2.0 * (half as f64 + 1.0))).cos().powi(2);
            let t = PI * x * cutoff;
            window * if t.abs() < 1e-9 { cutoff } else { cutoff * t.sin() / t }
        }).collect();
        let sum: f64 = k.iter().sum();
        k.iter_mut().for_each(|v| *v /= sum);
        k.into_iter().map(|v| v as f32).collect()
    };
    let bank: Vec<Vec<f32>> = (0..up).map(kernel).collect();
    let n = pcm.samples.len();
    let out_len = (n as u64 * up as u64 / down as u64) as usize;
    let samples = (0..out_len).map(|o| {
        let pos = o as u64 * down as u64;
        let (base, phase) = ((pos / up as u64) as i64, (pos % up as u64) as usize);
        let first = base - half;
        let k = &bank[phase];
        if first >= 0 && first as usize + taps <= n {
            k.iter().zip(&pcm.samples[first as usize..]).map(|(a, b)| a * b).sum()
        } else {
            k.iter().enumerate().filter_map(|(i, a)| pcm.samples.get(usize::try_from(first + i as i64).ok()?).map(|b| a * b)).sum()
        }
    }).collect();
    Pcm { rate, samples }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rms;

    fn tone(rate: u32, hz: f32) -> Pcm {
        Pcm { rate, samples: (0..rate).map(|i| (i as f32 * hz * std::f32::consts::TAU / rate as f32).sin()).collect() }
    }

    #[test]
    fn keeps_speech_and_drops_what_would_fold_back() {
        for (from, to) in [(8000, 16000), (22050, 16000), (44100, 16000), (48000, 8000)] {
            let out = resample(&tone(from, 1000.0), to);
            let want = tone(to, 1000.0);
            assert!((out.samples.len() as i64 - i64::from(to)).abs() <= 1);
            let err: Vec<f32> = out.samples[200..to as usize - 200].iter().zip(&want.samples[200..]).map(|(a, b)| a - b).collect();
            assert!(rms(&err) < 0.01, "{from}->{to}: {}", rms(&err));
        }
        let folded = resample(&tone(48000, 6000.0), 8000);
        assert!(rms(&folded.samples[200..7800]) < 0.01);
    }
}
