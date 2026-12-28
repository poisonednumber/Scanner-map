//! Reading what other programs write, including what they write wrongly.

use chrono::{DateTime, NaiveDateTime};
use serde_json::Value;

/// JSON as intended. Trunk Recorder puts radio names into JSON unescaped, so quotes
/// and backslashes in a name break it; those are repaired.
pub(crate) fn json(text: &str) -> Option<Value> {
    serde_json::from_str(text).ok().or_else(|| serde_json::from_str(&repair(text)).ok())
}

fn repair(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut inside = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' if !inside => {
                inside = true;
                out.push(c);
            }
            '"' => {
                // A closing quote is followed by structure; any other belongs to the text.
                let next = chars[i + 1..].iter().find(|c| !c.is_whitespace());
                if next.is_none_or(|n| matches!(n, ',' | ':' | '}' | ']')) {
                    inside = false;
                    out.push(c);
                } else {
                    out.push_str("\\\"");
                }
            }
            '\\' if inside => {
                let valid = match chars.get(i + 1) {
                    Some('u') => chars.get(i + 2..i + 6).is_some_and(|h| h.iter().all(char::is_ascii_hexdigit)),
                    Some(n) => matches!(n, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't'),
                    None => false,
                };
                if valid {
                    out.push(c);
                    out.push(chars[i + 1]);
                    i += 1;
                } else {
                    out.push_str("\\\\");
                }
            }
            c if inside && c.is_control() => out.push(' '),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

/// A number, also when written as text.
pub(crate) fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }.filter(|n| n.is_finite())
}
pub(crate) fn integer(v: Option<&Value>) -> Option<i64> {
    number(v).map(|n| n as i64)
}
/// Text with something in it.
pub(crate) fn text(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => filled(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}
/// Recorders write "-" and "null" for "nothing".
pub(crate) fn filled(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty() && s != "-" && !s.eq_ignore_ascii_case("null") && !s.eq_ignore_ascii_case("undefined")).then(|| s.to_string())
}

/// Unix ms from seconds, milliseconds or RFC 3339.
pub(crate) fn time_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<f64>() {
        return (n.is_finite() && n > 0.0).then(|| epoch_ms(n));
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.timestamp_millis());
    }
    // Without a zone the sender means UTC.
    ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"].iter().find_map(|f| NaiveDateTime::parse_from_str(s, f).ok()).map(|t| t.and_utc().timestamp_millis())
}
pub(crate) fn epoch_ms(n: f64) -> i64 {
    if n > 1e11 { n as i64 } else { (n * 1000.0).round() as i64 }
}

/// Hz, also from MHz.
pub(crate) fn hz(n: f64) -> Option<i64> {
    match n {
        n if n <= 0.0 => None,
        n if n < 10_000.0 => Some((n * 1e6).round() as i64),
        n => Some(n as i64),
    }
}

/// The content decides; names and stated types are often wrong.
pub(crate) fn audio_mime(bytes: &[u8], name: &str, stated: &str) -> String {
    let by_content = match bytes {
        [b'R', b'I', b'F', b'F', ..] => Some("audio/wav"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        [b'O', b'g', b'g', b'S', ..] => Some("audio/ogg"),
        [b'f', b'L', b'a', b'C', ..] => Some("audio/flac"),
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [0xFF, b, ..] if b & 0xF6 == 0xF0 => Some("audio/aac"),
        [0xFF, b, ..] if b & 0xE0 == 0xE0 => Some("audio/mpeg"),
        _ => None,
    };
    let ext = name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let by_name = match ext.as_str() {
        "wav" => Some("audio/wav"),
        "m4a" | "mp4" => Some("audio/mp4"),
        "ogg" | "opus" => Some("audio/ogg"),
        "mp3" => Some("audio/mpeg"),
        _ => None,
    };
    by_content.or(by_name).map_or_else(|| if stated.starts_with("audio/") { stated.into() } else { "audio/mpeg".into() }, String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_names_with_quotes_and_backslashes() {
        let v = json(r#"[{ "pos": 0.00, "src": 101, "tag": "E\716 "Big Red" \x" }, { "pos": 2.5, "src": 102, "tag": "a\"b" }]"#).unwrap();
        assert_eq!((v[0]["tag"].as_str(), v[1]["tag"].as_str(), v[1]["pos"].as_f64()), (Some(r#"E\716 "Big Red" \x"#), Some("a\"b"), Some(2.5)));
        assert!(json("nonsense").is_none() && json("[\"\\").is_none());
        assert_eq!(json("{\"tag\":\"a\tb\"}").unwrap()["tag"], "a b");
    }

    #[test]
    fn times_and_frequencies() {
        for s in ["1766700000", "1766700000000", "2025-12-25T22:00:00Z", "2025-12-25T17:00:00-05:00", "2025-12-25T22:00:00.000"] {
            assert_eq!(time_ms(s), Some(1_766_700_000_000), "{s}");
        }
        assert!(time_ms("").is_none() && time_ms("0").is_none() && time_ms("yesterday").is_none() && time_ms("NaN").is_none());
        assert_eq!((hz(851.0125), hz(851_012_500.0), hz(0.0)), (Some(851_012_500), Some(851_012_500), None));
    }

    #[test]
    fn mime_by_content() {
        assert_eq!(audio_mime(b"RIFF....", "x.mp3", "audio/mpeg"), "audio/wav");
        assert_eq!(audio_mime(b"\0\0\0\x20ftypM4A ", "", ""), "audio/mp4");
        assert_eq!(audio_mime(b"??", "x.m4a", ""), "audio/mp4");
        assert_eq!(audio_mime(b"", "", ""), "audio/mpeg");
    }
}
