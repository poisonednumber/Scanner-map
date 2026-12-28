//! Who talks when. Recorders say roughly where each radio starts; the exact
//! change is where the recording goes quiet, so each start is moved to a pause.

use crate::{Pcm, rms};
use sm_core::CallSource;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub start_ms: i64,
    pub end_ms: i64,
    pub radio_id: i64,
}

const FRAME_MS: i64 = 10;
const MIN_PAUSE_MS: i64 = 80;
/// Key-ups shorter than this carry no speech.
const MIN_SPAN_MS: i64 = 300;
/// Positions this far past the end are not positions in this audio.
const END_SLACK_MS: i64 = 500;

/// Quiet stretches of at least 80 ms, as (start, end) in ms.
pub fn pauses(pcm: &Pcm) -> Vec<(i64, i64)> {
    let frame = (i64::from(pcm.rate) * FRAME_MS / 1000) as usize;
    if frame == 0 || pcm.samples.is_empty() {
        return vec![];
    }
    let levels: Vec<f32> = pcm.samples.chunks(frame).map(rms).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f32::total_cmp);
    let (floor, loud) = (sorted[sorted.len() / 20], sorted[sorted.len() * 9 / 10]);
    // Just above the noise, and always well (14 dB) below the voice: a dip in unbroken speech is not a pause.
    let threshold = (floor * 1.8).max(loud * 0.08).min(loud * 0.2).max(0.0005);
    let mut out = vec![];
    let mut from = None;
    for (i, quiet) in levels.iter().map(|l| *l < threshold).chain([false]).enumerate() {
        let at = i as i64 * FRAME_MS;
        match (quiet, from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                if at - start >= MIN_PAUSE_MS {
                    out.push((start, at));
                }
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Speaker turns. Empty when the recorder's positions can't be tied to this audio:
/// no answer is better than the wrong radio's name on someone's words.
pub fn align_sources(pcm: &Pcm, sources: &[CallSource]) -> Vec<Span> {
    let total = pcm.duration_ms();
    let mut turns: Vec<(i64, i64)> = vec![];
    let mut sorted: Vec<&CallSource> = sources.iter().filter(|s| s.radio_id > 0).collect();
    sorted.sort_by_key(|s| s.pos_ms);
    for s in sorted {
        if turns.last().is_none_or(|t| t.1 != s.radio_id) {
            turns.push((s.pos_ms.max(0), s.radio_id));
        }
    }
    let Some(first) = turns.first().copied() else { return vec![] };
    if total < MIN_SPAN_MS {
        return vec![];
    }
    if turns.len() == 1 {
        return vec![Span { start_ms: 0, end_ms: total, radio_id: first.1 }];
    }

    let last = turns.last().map_or(0, |t| t.0);
    let past_end = last > total + END_SLACK_MS;
    let whole_seconds = turns.iter().all(|t| t.0 % 1000 == 0);
    // How far before and after the stated position the real change may be, and whether it must be on a pause.
    let (before, after, must_snap) = if past_end { (2500, 2500, true) } else if whole_seconds { (1000, 1750, false) } else { (500, 500, false) };
    if past_end {
        // Wall-clock times with the dead air left out of the file: squeeze them in, then insist on pauses.
        let scale = total as f64 * turns.len() as f64 / (turns.len() as f64 + 1.0) / last as f64;
        turns.iter_mut().for_each(|t| t.0 = (t.0 as f64 * scale) as i64);
    }

    let quiet = pauses(pcm);
    let mut starts = vec![0i64];
    for (i, turn) in turns.iter().enumerate().skip(1) {
        let earliest = starts[i - 1] + if starts[i - 1] == 0 { 0 } else { MIN_SPAN_MS };
        // Longer pauses are likelier changes; nearer ones too.
        let best = quiet.iter()
            .map(|(a, b)| ((a + b) / 2, b - a, *b))
            .filter(|(mid, _, end)| *mid > earliest && *end < total && (turn.0 - before..=turn.0 + after).contains(mid))
            .max_by_key(|(mid, len, _)| (*len).min(500) - (mid - turn.0).abs() / 3);
        match best {
            Some((mid, ..)) => starts.push(mid),
            None if must_snap => return vec![],
            None => starts.push(turn.0.max(starts[i - 1])),
        }
    }
    let ends = starts.iter().skip(1).copied().chain([total]);
    starts.iter().zip(ends).zip(&turns)
        .map(|((start, end), turn)| Span { start_ms: *start, end_ms: end.min(total), radio_id: turn.1 })
        .filter(|s| s.end_ms - s.start_ms >= MIN_SPAN_MS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voice-like bursts with noise under everything.
    fn talk(turns: &[(i64, i64)], total: i64) -> Pcm {
        let mut seed = 7u32;
        let samples = (0..total * 8).map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 65536.0 - 0.5;
            let on = turns.iter().any(|(a, b)| (a * 8..b * 8).contains(&i));
            noise * 0.01 + if on { 0.3 * (i as f32 * 0.4).sin() * (0.6 + 0.4 * (i as f32 * 0.003).sin()) } else { 0.0 }
        }).collect();
        Pcm { rate: 8000, samples }
    }
    fn src(list: &[(i64, i64)]) -> Vec<CallSource> {
        list.iter().map(|(radio_id, pos_ms)| CallSource { radio_id: *radio_id, pos_ms: *pos_ms, ..Default::default() }).collect()
    }
    fn near(spans: &[Span], want: &[(i64, i64)]) {
        assert_eq!(spans.iter().map(|s| s.radio_id).collect::<Vec<_>>(), want.iter().map(|w| w.0).collect::<Vec<_>>(), "{spans:?}");
        for (s, w) in spans.iter().zip(want) {
            assert!((s.start_ms - w.1).abs() <= 120, "{spans:?} vs {want:?}");
        }
    }

    #[test]
    fn moves_changes_to_the_pause() {
        let pcm = talk(&[(0, 2000), (2300, 5000), (5250, 8000)], 8000);
        near(&align_sources(&pcm, &src(&[(1, 0), (2, 2450), (3, 4900)])), &[(1, 0), (2, 2150), (3, 5125)]);
        near(&align_sources(&pcm, &src(&[(1, 0), (2, 3000), (3, 4000)])), &[(1, 0), (2, 2150), (3, 5125)]);
    }

    #[test]
    fn times_beyond_the_recording() {
        let pcm = talk(&[(0, 3000), (3300, 6000)], 6000);
        near(&align_sources(&pcm, &src(&[(1, 0), (2, 9000)])), &[(1, 0), (2, 3150)]);
        let unbroken = talk(&[(0, 6000)], 6000);
        assert!(align_sources(&unbroken, &src(&[(1, 0), (2, 9000)])).is_empty());
    }

    #[test]
    fn simple_and_odd_input() {
        let pcm = talk(&[(0, 4000)], 4000);
        assert_eq!(align_sources(&pcm, &src(&[(9, 0), (9, 1500)])), vec![Span { start_ms: 0, end_ms: 4000, radio_id: 9 }]);
        assert!(align_sources(&pcm, &[]).is_empty());
        assert!(align_sources(&pcm, &src(&[(-1, 0), (0, 3)])).is_empty());
        assert!(align_sources(&Pcm::default(), &src(&[(1, 0), (2, 5)])).is_empty());
        near(&align_sources(&pcm, &src(&[(1, 0), (2, 2010)])), &[(1, 0), (2, 2010)]);
    }
}
