//! Stored paths are ours, but a database can come from anywhere, so none may lead outside the chosen folder.

use std::path::{Component, Path, PathBuf};

const KINDS: [&str; 5] = ["wav", "mp3", "m4a", "ogg", "flac"];
const MAX_LEN: usize = 300;

/// True for `2026/01/31/name.mp3`: plain names only, and only audio.
pub fn is_safe(rel: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty() && !part.ends_with(['.', ' ']) && !part.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c)) && !is_device(part)
    };
    rel.len() <= MAX_LEN && rel.split('/').all(plain) && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
        && Path::new(rel).extension().and_then(|e| e.to_str()).is_some_and(|e| KINDS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Names Windows opens as devices, in any folder.
fn is_device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
}

/// The file in `root`, or None when the path isn't one of ours. Older databases may hold back slashes.
pub(crate) fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    is_safe(rel).then(|| rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part)))
}

pub fn mime(rel: &str) -> &'static str {
    match rel.rsplit('.').next().unwrap_or_default() {
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        _ => "audio/mpeg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_audio_names_are_opened() {
        for good in ["2026/01/31/1769-1-101-00ff.mp3", "a.wav", "0/a.wav", "2020/01/01/1-v2-5-9.M4A"] {
            assert!(is_safe(good), "{good}");
        }
        for bad in ["", "../a.mp3", "a/../../b.mp3", "/etc/a.mp3", "C:/a.mp3", "C:a.mp3", "\\\\nas\\x\\a.mp3", "a\\..\\b.mp3", "a//b.mp3", "./a.mp3", "config.toml", "scanner-map.db", "a.wav:x.mp3", "NUL.mp3", "x/com1.wav", "a.mp3 ", "a\n.mp3"] {
            assert!(!is_safe(bad), "{bad}");
            assert!(inside(Path::new("root"), bad).is_none());
        }
    }
}
