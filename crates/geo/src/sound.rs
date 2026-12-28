//! How alike two names sound. Speech engines spell local names as whatever common words they
//! resemble, so names are reduced to sounds and compared with costs for sounds that get confused.

const VOWELS: &[u8] = b"AIO";
/// Likeness below this is reported as 0.
const FLOOR: f32 = 0.55;

/// Reduces a name (any spacing) to sound codes. A, I, O are vowel groups; X is "sh", C "ch", Q "th".
pub fn encode(name: &str) -> Vec<u8> {
    let s: Vec<u8> = name.to_lowercase().bytes().filter(u8::is_ascii_alphanumeric).collect();
    let at = |i: usize| s.get(i).copied().unwrap_or(b' ');
    let is_vowel = |c: u8| matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y');
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let (c, n, nn) = (at(i), at(i + 1), at(i + 2));
        let (codes, step): (&[u8], usize) = match (c, n) {
            (b'k', b'n') | (b'g', b'n') | (b'p', b'n') if i == 0 => (b"N", 2),
            (b'w', b'r') if i == 0 => (b"R", 2),
            (b't', b'c') if nn == b'h' => (b"C", 3),
            (b's', b'c') if nn == b'h' => (b"X", 3),
            (b'd', b'g') if nn == b'e' => (b"J", 3),
            (b'c', b'h') => (b"C", 2),
            (b's', b'h') => (b"X", 2),
            (b't', b'h') => (b"Q", 2),
            (b'p', b'h') => (b"F", 2),
            (b'g', b'h') if i > 0 => (b"", 2),
            (b'c', b'k') => (b"K", 2),
            (b'q', b'u') => (b"KW", 2),
            (b't', b'i') if nn == b'o' => (b"X", 2),
            (b'c', b'e' | b'i' | b'y') => (b"S", 1),
            (b'g', b'e' | b'i' | b'y') => (b"J", 1),
            (b'm', b'b') if i + 2 == s.len() => (b"M", 2),
            (b'c' | b'q' | b'k', _) => (b"K", 1),
            (b'x', _) if i == 0 => (b"Z", 1),
            (b'x', _) => (b"KS", 1),
            (b'e', _) if i + 1 == s.len() && i > 1 && !is_vowel(at(i - 1)) => (b"", 1),
            (b'y', _) if i == 0 => (b"Y", 1),
            (b'h', _) if is_vowel(n) && (i == 0 || is_vowel(at(i - 1))) => (b"H", 1),
            (b'w', _) if is_vowel(n) => (b"W", 1),
            (b'h' | b'w', _) => (b"", 1),
            (b'a', _) => (b"A", 1),
            (b'e' | b'i' | b'y', _) => (b"I", 1),
            (b'o' | b'u', _) => (b"O", 1),
            (b'0'..=b'9', _) => (std::slice::from_ref(&s[i]), 1),
            _ => (match c { b'b' => b"B", b'd' => b"D", b'f' => b"F", b'g' => b"G", b'j' => b"J", b'l' => b"L", b'm' => b"M", b'n' => b"N",
                b'p' => b"P", b'r' => b"R", b's' => b"S", b't' => b"T", b'v' => b"V", b'z' => b"Z", _ => b"" }, 1),
        };
        for &k in codes {
            // Doubled letters are one sound, vowel runs too; digits repeat for real.
            let same = out.last() == Some(&k) && !k.is_ascii_digit();
            let vowel_run = VOWELS.contains(&k) && out.last().is_some_and(|l| VOWELS.contains(l)) && i > 0 && is_vowel(at(i - 1));
            if !same && !vowel_run {
                out.push(k);
            }
        }
        i += step;
    }
    out
}

fn swap_cost(a: u8, b: u8) -> f32 {
    if a == b {
        return 0.0;
    }
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    match (a, b) {
        (b'0'..=b'9', _) => 3.0,
        _ if VOWELS.contains(&a) && VOWELS.contains(&b) => 0.25,
        (b'B', b'P') | (b'D', b'T') | (b'G', b'K') | (b'F', b'V') | (b'S', b'Z') | (b'C', b'X') | (b'S', b'X') | (b'C', b'J') | (b'G', b'J') => 0.3,
        (b'Q', b'T' | b'S' | b'V') | (b'F' | b'D', b'Q') | (b'M', b'N') => 0.35,
        (b'B', b'V') | (b'C', b'T') | (b'J', b'Z') | (b'I', b'Y') | (b'O', b'W') => 0.45,
        (b'L', b'R') | (b'L', b'W') | (b'R', b'W') | (b'P', b'T') | (b'K', b'T') | (b'B', b'D') | (b'D', b'G') | (b'F', b'P') => 0.7,
        _ => 1.0,
    }
}

fn drop_cost(c: u8, at_end: bool) -> f32 {
    match c {
        b'A' | b'I' | b'O' => 0.35,
        b'H' | b'W' | b'Y' => 0.35,
        b'0'..=b'9' => 3.0,
        b'T' | b'D' | b'S' | b'Z' | b'L' | b'N' | b'K' if at_end => 0.55,
        b'R' => 0.6,
        b'N' | b'T' | b'D' => 0.75,
        _ => 1.0,
    }
}

/// 0..1 likeness of two encoded names; 0 when they are far apart.
pub fn alike(a: &[u8], b: &[u8]) -> f32 {
    compare(a, b, FLOOR)
}

/// The same for names that something else speaks for too.
pub fn roughly(a: &[u8], b: &[u8]) -> f32 {
    let (short, long) = (a.len().min(b.len()) as f32, a.len().max(b.len()) as f32);
    if short < long * 0.55 { 0.0 } else { compare(a, b, 0.45) }
}

fn compare(a: &[u8], b: &[u8], floor: f32) -> f32 {
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    const LONGEST: usize = 48;
    let (a, b) = (&a[..a.len().min(LONGEST)], &b[..b.len().min(LONGEST)]);
    let weight = |s: &[u8]| s.iter().map(|c| if VOWELS.contains(c) { 0.5 } else { 1.0 }).sum::<f32>();
    let scale = weight(a).max(weight(b)).max(2.0);
    // Costs only grow, so a hopeless pair is dropped early: this runs against every street in the area.
    let give_up = scale * (1.0 - floor);
    let (mut prev, mut row) = ([0f32; LONGEST + 1], [0f32; LONGEST + 1]);
    for j in 1..=b.len() {
        prev[j] = prev[j - 1] + drop_cost(b[j - 1], j == b.len());
    }
    for i in 1..=a.len() {
        let gone = drop_cost(a[i - 1], i == a.len());
        row[0] = prev[0] + gone;
        let mut least = row[0];
        for j in 1..=b.len() {
            row[j] = (prev[j - 1] + swap_cost(a[i - 1], b[j - 1])).min(prev[j] + gone).min(row[j - 1] + drop_cost(b[j - 1], j == b.len()));
            least = least.min(row[j]);
        }
        if least > give_up {
            return 0.0;
        }
        std::mem::swap(&mut prev, &mut row);
    }
    (1.0 - prev[b.len()] / scale).max(0.0)
}

/// Jaro-Winkler, for spelling.
pub fn spelled_alike(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<u8>, Vec<u8>) = (a.bytes().filter(|c| *c != b' ').collect(), b.bytes().filter(|c| *c != b' ').collect());
    if a == b {
        return 1.0;
    }
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let reach = (a.len().max(b.len()) / 2).saturating_sub(1);
    let mut taken = vec![false; b.len()];
    let mut from_a = vec![];
    for (i, c) in a.iter().enumerate() {
        if let Some(j) = (i.saturating_sub(reach)..(i + reach + 1).min(b.len())).find(|&j| !taken[j] && b[j] == *c) {
            taken[j] = true;
            from_a.push(*c);
        }
    }
    if from_a.is_empty() {
        return 0.0;
    }
    let from_b = b.iter().zip(&taken).filter(|(_, t)| **t).map(|(c, _)| *c);
    let m = from_a.len() as f32;
    let swaps = from_a.iter().zip(from_b).filter(|(x, y)| **x != *y).count() as f32 / 2.0;
    let jaro = (m / a.len() as f32 + m / b.len() as f32 + (m - swaps) / m) / 3.0;
    let prefix = a.iter().zip(&b).take(4).take_while(|(x, y)| x == y).count() as f32;
    jaro + prefix * 0.1 * (1.0 - jaro)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(a: &str, b: &str) -> f32 { alike(&encode(a), &encode(b)) }

    #[test]
    fn misheard_names_stay_close_and_different_names_do_not() {
        for (heard, real) in [("Kirkendall", "Kuykendahl"), ("Tombo", "Tomball"), ("Loretta", "Louetta"), ("Phantom", "Fenton"), ("Earl Miss", "Earlmist"),
            ("Veers Mill", "Veirs Mill"), ("Shepard", "Shepherd"), ("Pine Ridge", "Piney Ridge")] {
            assert!(s(heard, real) >= 0.75, "{heard}/{real} {}", s(heard, real));
        }
        for (a, b) in [("Georgia", "Colesville"), ("Fenton", "Wayne"), ("Marsh", "Marshall"), ("Birkenridge", "Woodbriar"), ("11th", "12th"), ("Oak", "Elm")] {
            assert!(s(a, b) < 0.85, "{a}/{b} {}", s(a, b));
        }
    }
}
