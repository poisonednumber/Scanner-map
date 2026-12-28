//! A transcript as words that remember where they stood, so findings can be quoted verbatim.

use sm_geo::words;

#[derive(Debug, Clone)]
pub struct Tok {
    pub low: String,
    pub start: usize,
    pub end: usize,
    /// Written with a capital.
    pub cap: bool,
    /// A pause or stop follows: 0 none, 1 comma, 2 end of sentence.
    pub stop: u8,
    /// Joined to the next by a hyphen: "10-11".
    pub hyphen: bool,
}

pub struct Text<'a> {
    pub src: &'a str,
    pub toks: Vec<Tok>,
}

impl<'a> Text<'a> {
    pub fn new(src: &'a str) -> Self {
        let mut toks: Vec<Tok> = vec![];
        let mut start = None;
        let ends = |toks: &mut Vec<Tok>, s: usize, e: usize| {
            let raw = &src[s..e];
            let low = raw.to_lowercase().replace('’', "'");
            // "Ladder 3's on scene"
            let low = low.strip_suffix("'s").filter(|n| n.bytes().all(|b| b.is_ascii_digit())).unwrap_or(&low).replace(['\'', ','], "");
            if !low.is_empty() {
                toks.push(Tok { low, start: s, end: e, cap: raw.starts_with(|c: char| c.is_uppercase() || c.is_ascii_digit()), stop: 0, hyphen: false });
            }
        };
        let bytes = src.as_bytes();
        let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
        for (i, c) in src.char_indices() {
            let thousands = c == ',' && i > 0 && digit(i - 1) && digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4);
            if c.is_alphanumeric() || matches!(c, '\'' | '’') || thousands {
                start.get_or_insert(i);
                continue;
            }
            if let Some(s) = start.take() {
                ends(&mut toks, s, i);
            }
            // "St." and "Dr." don't end a sentence; neither does the point in "2.5".
            let short = toks.last().is_some_and(|t| matches!(t.low.as_str(), "st" | "dr" | "rd" | "ave" | "mr" | "mrs" | "ft" | "mt" | "apt" | "blvd" | "n" | "s" | "e" | "w"));
            let stop = match c { '.' if short => 0, '.' if digit(i + 1) => 0, '.' | '?' | '!' | ';' | '\n' => 2, ',' | ':' | '(' | ')' | '–' | '—' | '|' => 1, _ => 0 };
            if let Some(t) = toks.last_mut() {
                t.stop = t.stop.max(stop);
                t.hyphen |= c == '-' && t.end == i;
            }
        }
        if let Some(s) = start {
            ends(&mut toks, s, src.len());
        }
        Self { src, toks }
    }

    pub fn low(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| t.low.as_str())
    }
    pub fn quote(&self, from: usize, to: usize) -> String {
        match (self.toks.get(from), to.checked_sub(1).and_then(|t| self.toks.get(t))) {
            (Some(a), Some(b)) if to > from => self.src[a.start..b.end].to_string(),
            _ => String::new(),
        }
    }
    /// Words from..to joined, lowercase.
    pub fn words(&self, from: usize, to: usize) -> String {
        self.toks[from.min(self.toks.len())..to.min(self.toks.len())].iter().map(|t| t.low.as_str()).collect::<Vec<_>>().join(" ")
    }
    pub fn is_number(&self, i: usize) -> bool {
        let w = self.low(i);
        !w.is_empty() && (w.bytes().all(|b| b.is_ascii_digit()) || words::is_number_word(w))
    }
    /// Index of the sentence each word is in.
    pub fn sentences(&self) -> Vec<usize> {
        let mut n = 0;
        self.toks.iter().map(|t| { let s = n; n += usize::from(t.stop == 2); s }).collect()
    }

    /// A number starting at `i`, stopping at a pause: (digits, next index).
    pub fn number(&self, i: usize, max_digits: usize) -> Option<(String, usize)> {
        let mut end = i;
        while end < self.toks.len() && self.is_number(end) {
            end += 1;
            if self.toks[end - 1].stop > 0 {
                break;
            }
        }
        while end > i {
            let list: Vec<String> = self.toks[i..end].iter().map(|t| t.low.clone()).collect();
            if let Some((n, used)) = words::read_number(&list) && used == list.len() && n.len() <= max_digits {
                return Some((n, end));
            }
            end -= 1;
        }
        None
    }
}
