//! Shares the recognised words out between the radios that spoke.

use crate::clean::tidy;
use crate::remote::{Piece, Word};
use sm_audio::Span;
use sm_core::Segment;

/// How far the change of voice may be from the recorder's time, in the engine's word times.
const REACH_MS: i64 = 1200;
/// A sentence end this much further away is still the better place to change.
const SENTENCE_BONUS_MS: i64 = 700;
/// Without radios, a new line starts after a silence this long.
const LONG_GAP_MS: i64 = 1500;

struct Placed {
    text: String,
    start: i64,
    end: i64,
    confidence: f32,
}

pub(crate) fn split(pieces: &[Piece], spans: &[Span], rules: &[String]) -> Vec<Segment> {
    let words: Vec<Placed> = pieces.iter().flat_map(placed_words).collect();
    if words.is_empty() {
        return vec![];
    }
    // Index of the first word of each turn.
    let mut cuts = vec![0];
    for span in spans.iter().skip(1) {
        cuts.push(cut_near(&words, span.start_ms, *cuts.last().unwrap_or(&0)));
    }
    let mut out: Vec<Segment> = vec![];
    for (i, from) in cuts.iter().enumerate() {
        let to = cuts.get(i + 1).copied().unwrap_or(words.len());
        let radio_id = spans.get(i).map(|s| s.radio_id);
        // With known radios a turn is one line; otherwise pauses after a sentence divide it.
        let mut start = *from;
        for at in *from..to {
            let ends = at + 1 == to || (spans.len() < 2 && ends_sentence(&words[at].text) && words[at + 1].start - words[at].end > LONG_GAP_MS);
            if ends {
                out.extend(line(&words[start..=at], radio_id, rules));
                start = at + 1;
            }
        }
    }
    out
}

fn line(words: &[Placed], radio_id: Option<i64>, rules: &[String]) -> Option<Segment> {
    let text = tidy(&words.iter().map(|w| w.text.as_str()).collect::<String>(), rules);
    let confidence = words.iter().map(|w| w.confidence).sum::<f32>() / words.len().max(1) as f32;
    (!text.is_empty()).then(|| Segment { start_ms: words[0].start, end_ms: words[words.len() - 1].end, text, radio_id, confidence: Some(confidence) })
}

fn ends_sentence(word: &str) -> bool {
    word.trim_end().ends_with(['.', '!', '?'])
}

/// The word that most likely opens the turn starting at `at`.
fn cut_near(words: &[Placed], at: i64, from: usize) -> usize {
    let distance = |i: usize| {
        // Between the end of the word before and the start of this one there is no error.
        let (before, after) = (if i == 0 { i64::MIN / 4 } else { words[i - 1].end }, words.get(i).map_or(i64::MAX / 4, |w| w.start));
        if (before..=after).contains(&at) { 0 } else { (before - at).abs().min((after - at).abs()) }
    };
    let bonus = |i: usize| if i > 0 && ends_sentence(&words[i - 1].text) { SENTENCE_BONUS_MS } else { 0 };
    let starts_word = |i: usize| words.get(i).is_none_or(|w| w.text.starts_with(' '));
    (from..=words.len()).filter(|i| starts_word(*i) && distance(*i) <= REACH_MS).min_by_key(|i| (distance(*i) - bonus(*i), distance(*i)))
        .unwrap_or_else(|| (from..words.len()).find(|i| words[*i].start >= at).unwrap_or(words.len()))
}

/// Words with times in the recording. The engine gives word times with the silence
/// left out but part times with it, so words are stretched over their part.
fn placed_words(piece: &Piece) -> Vec<Placed> {
    let words: Vec<Word> = if piece.words.is_empty() { by_length(piece) } else { piece.words.clone() };
    let (Some(first), Some(last)) = (words.first().map(|w| w.start_ms), words.last().map(|w| w.end_ms)) else { return vec![] };
    let (from, length) = (piece.start_ms, (piece.end_ms - piece.start_ms).max(1));
    let scale = length as f64 / (last - first).max(1) as f64;
    let place = |t: i64| (from + ((t - first) as f64 * scale) as i64).clamp(from, from + length);
    let mut out: Vec<Placed> = vec![];
    for w in words {
        let mut text = w.text;
        if out.is_empty() && !text.starts_with(' ') {
            text.insert(0, ' ');
        }
        // Full stops come as "words" of their own, sometimes lasting into the pause.
        if let Some(prev) = out.last_mut()
            && !text.starts_with(' ')
        {
            prev.text.push_str(&text);
            if text.chars().any(char::is_alphanumeric) {
                prev.end = place(w.end_ms);
            }
            continue;
        }
        out.push(Placed { text, start: place(w.start_ms), end: place(w.end_ms), confidence: piece.confidence });
    }
    out
}

/// Services without word times: longer words take longer to say.
fn by_length(piece: &Piece) -> Vec<Word> {
    let mut at = 0;
    piece.text.split_whitespace().map(|w| {
        let start_ms = at;
        at += w.len() as i64 + 1;
        Word { text: format!(" {w}"), start_ms, end_ms: at }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(start_ms: i64, end_ms: i64, words: &[(&str, i64, i64)]) -> Piece {
        let words: Vec<Word> = words.iter().map(|(t, a, b)| Word { text: (*t).into(), start_ms: *a, end_ms: *b }).collect();
        Piece { text: words.iter().map(|w| w.text.as_str()).collect(), start_ms, end_ms, no_speech: 0.0, confidence: 0.9, words }
    }
    fn span(start_ms: i64, end_ms: i64, radio_id: i64) -> Span {
        Span { start_ms, end_ms, radio_id }
    }
    fn lines(s: &[Segment]) -> Vec<(Option<i64>, &str)> {
        s.iter().map(|s| (s.radio_id, s.text.as_str())).collect()
    }

    #[test]
    fn changes_speaker_at_the_sentence() {
        // Word times 1 s early, as when the engine left out a silence.
        let p = piece(6000, 11_000, &[(" Two", 5000, 5200), (" vehicles", 5200, 5700), (".", 5700, 5900), (" Right", 6100, 6500), (" lane", 6500, 6900), (".", 6900, 7300), (" 3", 7600, 7800), (" David", 7800, 8200), (" 12", 8200, 8700), (",", 8700, 8800), (" en", 8900, 9300), (" route", 9300, 9900), (".", 9900, 10_000)]);
        for at in [7900, 8300, 8800] {
            let s = split(std::slice::from_ref(&p), &[span(0, at, 1), span(at, 12_000, 2)], &[]);
            assert_eq!(lines(&s), [(Some(1), "Two vehicles. Right lane."), (Some(2), "3 David 12, en route.")], "{at}");
        }
    }

    #[test]
    fn works_without_word_times_or_radios() {
        let a = Piece { text: "Engine 5 responding.".into(), start_ms: 0, end_ms: 2000, no_speech: 0.0, confidence: 0.9, words: vec![] };
        let b = Piece { text: "Copy Engine 5.".into(), start_ms: 2500, end_ms: 4000, ..a.clone() };
        let both = [a, b];
        assert_eq!(lines(&split(&both, &[span(0, 2300, 7), span(2300, 4000, 8)], &[])), [(Some(7), "Engine 5 responding."), (Some(8), "Copy Engine 5.")]);
        assert_eq!(lines(&split(&both, &[], &[])), [(None, "Engine 5 responding. Copy Engine 5.")]);
        assert_eq!(lines(&split(&both, &[span(0, 4000, 9)], &[])), [(Some(9), "Engine 5 responding. Copy Engine 5.")]);
        assert!(split(&[], &[span(0, 1, 1)], &[]).is_empty());
        // A radio that said nothing recognisable has no line.
        assert_eq!(lines(&split(&both, &[span(0, 2300, 7), span(2300, 9000, 8), span(9000, 9500, 6)], &[])).len(), 2);
    }
}
