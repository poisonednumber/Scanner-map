//! Numbers as people say them on the radio: "eighty six thirty", "10-11", "one oh one", "twelve hundred".
//! Shared with sm-ai, which reads the same numbers out of transcripts.

/// Value of a single spoken number word.
fn word_value(w: &str) -> Option<u32> {
    Some(match w {
        "zero" | "oh" => 0, "one" => 1, "two" => 2, "three" => 3, "four" => 4, "five" => 5, "six" => 6, "seven" => 7, "eight" => 8,
        "nine" | "niner" => 9, "ten" => 10, "eleven" => 11, "twelve" => 12, "thirteen" => 13, "fourteen" => 14, "fifteen" => 15,
        "sixteen" => 16, "seventeen" => 17, "eighteen" => 18, "nineteen" => 19, "twenty" => 20, "thirty" => 30, "forty" | "fourty" => 40,
        "fifty" => 50, "sixty" => 60, "seventy" => 70, "eighty" => 80, "ninety" => 90, _ => return None,
    })
}

pub fn is_number_word(w: &str) -> bool {
    word_value(w).is_some() || matches!(w, "hundred" | "thousand")
}

/// Lowercase words and digit runs; hyphens, commas between words and other punctuation separate. "12,402" stays one token.
pub fn tokens(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let (mut out, mut cur) = (vec![], String::new());
    for (i, &c) in chars.iter().enumerate() {
        let digit_at = |j: usize| chars.get(j).is_some_and(|c| c.is_ascii_digit());
        // A thousands comma has exactly three digits after it.
        let thousands = c == ',' && i > 0 && digit_at(i - 1) && digit_at(i + 1) && digit_at(i + 2) && digit_at(i + 3) && !digit_at(i + 4);
        if c.is_alphanumeric() {
            cur.push(c);
        } else if c == '\'' || c == '’' || thousands {
            continue;
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Reads a spoken number from the start of `words`: its digits and how many words it took.
/// Groups are strung together the way house and unit numbers are read out.
pub fn read_number(words: &[String]) -> Option<(String, usize)> {
    #[derive(PartialEq, Clone, Copy)]
    enum Open { No, Tens, Scale }
    let mut groups: Vec<(u32, Open)> = vec![];
    let mut used = 0;
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        let next_hundred = words.get(i + 1).is_some_and(|n| n == "hundred");
        if !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()) {
            let have: usize = groups.iter().map(|g| g.0.to_string().len()).sum();
            if have + w.len() > 6 {
                break;
            }
            // Written digits keep their zeros: "8 05" is 805.
            let zeros = w.bytes().take(w.len() - 1).take_while(|c| *c == b'0').count();
            groups.extend(std::iter::repeat_n((0, Open::No), zeros));
            groups.push((w.parse().unwrap_or(0), Open::No));
        } else if let Some(v) = word_value(w) {
            match groups.last_mut() {
                Some((g, open @ Open::Scale)) if v > 0 && next_hundred && *g >= 1000 => {
                    *g += v * 100;
                    *open = Open::Scale;
                    i += 1;
                }
                Some((g, open @ Open::Scale)) if v > 0 => {
                    *g += v;
                    *open = if v >= 20 { Open::Tens } else { Open::No };
                }
                Some((g, open @ Open::Tens)) if (1..10).contains(&v) => {
                    *g += v;
                    *open = Open::No;
                }
                _ => groups.push((v, if v >= 20 { Open::Tens } else { Open::No })),
            }
        } else if w == "hundred" || w == "thousand" {
            let scale = if w == "hundred" { 100 } else { 1000 };
            match groups.last_mut() {
                Some((g, open)) if *g > 0 && *g < 1000 => {
                    *g *= scale;
                    *open = Open::Scale;
                }
                _ => break,
            }
        } else if w == "and" && groups.last().is_some_and(|g| g.1 == Open::Scale) && words.get(i + 1).is_some_and(|n| word_value(n).is_some_and(|v| v > 0)) {
            i += 1;
            continue;
        } else {
            break;
        }
        i += 1;
        used = i;
    }
    let digits: String = groups.iter().map(|g| g.0.to_string()).collect();
    (used > 0 && digits.len() <= 7).then_some((digits, used))
}

/// "8630", "86-30", "eighty six thirty" -> "8630". None when it isn't a number throughout (a trailing letter is allowed: "12B").
pub fn house_number(text: &str) -> Option<u32> {
    let mut t = tokens(text);
    if let Some(last) = t.last_mut() {
        let digits = last.trim_end_matches(|c: char| c.is_ascii_alphabetic()).to_string();
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            *last = digits;
        }
    }
    // Written in one piece, it may hold two tries at the number and be longer than any that is spoken.
    if let [only] = &t[..] && only.bytes().all(|b| b.is_ascii_digit()) {
        return only.parse().ok().filter(|n| (1..10_000_000).contains(n));
    }
    let (n, used) = read_number(&t)?;
    if used < t.len() && t[used..].iter().any(|w| w.len() > 1 && w != "block" && w != "hundred") {
        return None;
    }
    n.parse().ok().filter(|n| (1..10_000_000).contains(n))
}

/// "eighth" -> "8th", "twenty first" -> "21st"; other words unchanged. Works on a token list so street names line up with maps.
pub fn ordinals(words: Vec<String>) -> Vec<String> {
    let unit = |w: &str| -> Option<u32> {
        ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth",
         "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth"].iter().position(|x| *x == w).map(|i| i as u32 + 1)
            .or_else(|| ["twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth", "ninetieth"].iter().position(|x| *x == w).map(|i| i as u32 * 10 + 20))
    };
    let mut out = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let tens = word_value(&words[i]).filter(|v| *v >= 20);
        if let (Some(t), Some(u)) = (tens, words.get(i + 1).and_then(|w| unit(w)).filter(|u| *u < 10)) {
            out.push(suffixed(t + u));
            i += 2;
            continue;
        }
        out.push(unit(&words[i]).map_or_else(|| words[i].clone(), suffixed));
        i += 1;
    }
    out
}

pub fn suffixed(n: u32) -> String {
    let s = match (n % 100, n % 10) { (11..=13, _) => "th", (_, 1) => "st", (_, 2) => "nd", (_, 3) => "rd", _ => "th" };
    format!("{n}{s}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbers_the_way_they_are_said() {
        for (said, want) in [
            ("eighty six thirty", 8630), ("8630", 8630), ("86-30", 8630), ("10-11", 1011), ("one oh one", 101), ("twelve hundred", 1200),
            ("twelve oh five", 1205), ("eleven thousand two hundred", 11200), ("five thousand", 5000), ("nine nine zero one", 9901),
            ("one twenty three", 123), ("12,402", 12402), ("1-1-2-0-1", 11201), ("one hundred and twenty", 120), ("eighty six hundred block", 8600),
            ("nineteen", 19), ("eleven thousand two hundred forty five", 11245), ("8 05", 805), ("12402B", 12402),
        ] {
            assert_eq!(house_number(said), Some(want), "{said}");
        }
        assert_eq!(house_number("fenton"), None);
        assert_eq!(house_number("8630 fenton"), None);
    }

    #[test]
    fn ordinals_match_map_names() {
        let o = |s: &str| ordinals(tokens(s)).join(" ");
        assert_eq!((o("Sixteenth Street").as_str(), o("twenty first avenue").as_str(), o("second avenue").as_str()), ("16th street", "21st avenue", "2nd avenue"));
    }
}
