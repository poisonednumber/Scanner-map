//! Text that is safe to show. Everything heard on the radio or typed by a stranger goes through here.

use serde_json::{Value, json};

pub fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.into() } else { s.chars().take(max.saturating_sub(1)).chain(['…']).collect() }
}

/// Shows exactly these characters: no formatting, links or mentions. Pings are switched off separately, on every message.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '[' | ']' | '<' | '#' | '(' | ')' => out.extend(['\\', c]),
            // An invisible joiner keeps "@everyone" from even looking like a mention.
            '@' => out.push_str("@\u{2060}"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// For places without formatting: button labels, channel names, voice status.
pub fn plain(s: &str, max: usize) -> String {
    let words: Vec<&str> = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    cut(&words.join(" ").replace('<', "‹").replace('>', "›").replace('@', "@\u{2060}"), max)
}

/// "MCFD Dispatch 7A" -> "mcfd-dispatch-7a"
pub fn slug(s: &str) -> String {
    let words: Vec<String> = s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    if words.is_empty() { "channel".into() } else { words.join("-").chars().take(90).collect() }
}

/// Discord's own numbers for things. Anything else never gets into an address or a mention.
pub fn is_id(s: &str) -> bool {
    (5..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

/// Nobody is pinged unless a role was chosen in the settings.
pub fn mentions(roles: &[String]) -> Value {
    json!({ "parse": [], "roles": roles })
}

/// Shown in each reader's own time zone. `style`: "T" time, "R" how long ago, "f" date and time.
pub fn stamp(ms: i64, style: &str) -> String {
    format!("<t:{}:{style}>", ms / 1000)
}

pub fn words(status: &str) -> String {
    let s = status.replace('_', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_the_radio_can_format_or_mention() {
        assert_eq!(escape("<@1> *hi* [x](http://y)"), "\\<@\u{2060}1\\> \\*hi\\* \\[x\\]\\(http://y\\)");
        assert!(!escape("@everyone").contains("@everyone"));
        assert!(!plain("x <@&123>\n@here", 50).contains("<@"));
        assert_eq!(slug("MCFD Dispatch / 7A!"), "mcfd-dispatch-7a");
        assert_eq!(slug("--"), "channel");
        assert_eq!(cut("héllo", 3), "hé…");
        assert_eq!(words("en_route"), "En route");
        assert!(is_id("123456789012345678") && !is_id("12/../3") && !is_id(""));
    }
}
