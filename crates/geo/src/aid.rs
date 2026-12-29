//! Crews sent over the county line. The dispatcher says so: "mutual aid to Prince George's County", or only
//! "Prince George Box Area 49-5" at the end. Then the address is over there, whatever this channel usually covers.

const KINDS: &[&str] = &["county", "countys", "parish", "borough"];
const BOXES: &[&str] = &["box", "boxes", "grid", "beat"];
const TOWARDS: &[&str] = &["to", "into", "through", "aid"];

/// Lowercase words without apostrophes, each with where it starts.
fn words(s: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = vec![];
    let mut is_open = false;
    for (at, c) in s.char_indices() {
        match c {
            '\'' | '’' => {}
            c if c.is_alphanumeric() => {
                if !is_open {
                    out.push((at, String::new()));
                }
                is_open = true;
                if let Some(w) = out.last_mut() {
                    w.1.extend(c.to_lowercase());
                }
            }
            _ => is_open = false,
        }
    }
    out
}

/// "Prince George" is said for Prince George's.
fn alike(said: &str, name: &str) -> bool {
    said == name || name.strip_suffix('s') == Some(said) || said.strip_suffix('s') == Some(name)
}

/// Which of `counties` the crews at `location` were sent to, by its place in the list.
pub fn sent_to(text: &str, location: &str, counties: &[String]) -> Option<usize> {
    let all = words(text);
    let is_box = |w: &(usize, String)| BOXES.contains(&w.1.as_str());
    // With several addresses in one breath, each one's box comes after it, and ends what is said about it.
    let part = if all.iter().filter(|w| is_box(w)).count() < 2 { &all[..] } else {
        let from = text.find(location.trim()).filter(|_| !location.trim().is_empty())?;
        let rest = &all[all.iter().position(|w| w.0 >= from)?..];
        &rest[..rest.iter().position(is_box).map_or(rest.len(), |n| n + 1)]
    };
    let names: Vec<Vec<String>> = counties.iter().map(|c| words(c).into_iter().map(|w| w.1).take_while(|w| !KINDS.contains(&w.as_str())).collect()).collect();
    (0..part.len()).find_map(|at| names.iter().position(|name| {
        let end = at + name.len();
        if name.is_empty() || end > part.len() || !name.iter().zip(&part[at..end]).all(|(n, w)| alike(&w.1, n)) {
            return false;
        }
        let next = |n: usize| part.get(n).map_or("", |w| w.1.as_str());
        let has_kind = KINDS.contains(&next(end));
        BOXES.contains(&next(end + usize::from(has_kind))) || has_kind && at > 0 && TOWARDS.contains(&next(at - 1))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_which_county_needs_help() {
        let counties = ["Montgomery County".to_string(), "Prince George's County".into()];
        let to = |t: &str, l: &str| sent_to(t, l, &counties);
        for t in ["12 Elm Street, house fire, Truck 7, Prince George Box Area 49.5.", "12 Elm St, mutual aid to Prince George's County for a sick person.", "12 Elm St, respond 8 Alpha 1, Prince George’s County Box Area 41-7."] {
            assert_eq!(to(t, "12 Elm St"), Some(1), "{t}");
        }
        assert_eq!(to("Mutual aid to Montgomery County at 12 Elm Street, Montgomery Box 1503.", "12 Elm Street"), Some(0));
        // An engine from there, a street of that name, and no word of it.
        for t in ["12 Elm Street, Engine 15, Prince George's 841, Box Area 15-5.", "40 Montgomery Ave, Box Area 8-1.", "Engines 15, Montgomery County, 111, 24, Box 15.", "", "to"] {
            assert_eq!(to(t, "12 Elm Street"), None, "{t}");
        }
    }

    #[test]
    fn each_address_has_its_own_county() {
        let counties = ["Montgomery County".to_string(), "Prince George's County".into()];
        let t = "12 Elm St, Tower 7, Box Area 31-2. 40 Oak Ave, mutual aid to Prince George's County, Medic 12, Prince George's Box Area 41-1.";
        assert_eq!((sent_to(t, "12 Elm St", &counties), sent_to(t, "40 Oak Ave", &counties), sent_to(t, "nowhere", &counties)), (None, Some(1), None));
    }
}
