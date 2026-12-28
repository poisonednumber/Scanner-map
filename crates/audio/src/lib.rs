//! Everything done to a recording before and beside transcription: decoding,
//! clean-up, tone detection, speaker turns and the waveform. Pure Rust, no ffmpeg.

mod decode;
mod resample;
mod shape;
mod speakers;
mod tones;

pub use decode::{decode, to_wav};
pub use resample::resample;
pub use shape::{for_speech, has_signal, peaks};
pub use speakers::{Span, align_sources, pauses};
pub use tones::detect_tones;

/// Mono samples, -1..1.
#[derive(Debug, Clone, Default)]
pub struct Pcm {
    pub rate: u32,
    pub samples: Vec<f32>,
}

impl Pcm {
    pub fn duration_ms(&self) -> i64 {
        if self.rate == 0 { 0 } else { (self.samples.len() as i64) * 1000 / i64::from(self.rate) }
    }

    /// A copy of part of the recording; out-of-range times are held to its ends.
    pub fn slice_ms(&self, start_ms: i64, end_ms: i64) -> Self {
        let at = |ms: i64| ((ms.max(0) * i64::from(self.rate) / 1000) as usize).min(self.samples.len());
        let (a, b) = (at(start_ms), at(end_ms));
        Self { rate: self.rate, samples: if a < b { self.samples[a..b].to_vec() } else { vec![] } }
    }
}

/// Root mean square of a frame.
pub(crate) fn rms(frame: &[f32]) -> f32 {
    if frame.is_empty() { 0.0 } else { (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt() }
}
