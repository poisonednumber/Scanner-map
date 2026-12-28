//! Which calls and incidents a feed's channel gets, and when it may ping.

use sm_core::config::DiscordFeed;
use sm_core::{Call, Incident, Priority, Service};

fn any<T>(chosen: &[T], fits: impl Fn(&T) -> bool) -> bool {
    chosen.is_empty() || chosen.iter().any(fits)
}
fn urgent_enough(f: &DiscordFeed, p: Option<Priority>) -> bool {
    Priority::parse(&f.max_priority).is_none_or(|max| p.is_some_and(|p| p <= max))
}
fn service_fits(f: &DiscordFeed, s: Service) -> bool {
    any(&f.services, |x| x == s.as_str())
}
/// Whole words, so "fire" doesn't find "misfired".
fn says(text: &str, word: &str) -> bool {
    let (text, word) = (text.to_lowercase(), word.trim().to_lowercase());
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    !word.is_empty() && text.match_indices(&word).any(|(i, m)| edge(text[..i].chars().next_back()) && edge(text[i + m.len()..].chars().next()))
}

pub fn wants_calls(f: &DiscordFeed) -> bool {
    f.enabled && f.what != "incidents"
}
pub fn wants_incidents(f: &DiscordFeed) -> bool {
    f.enabled && matches!(f.what.as_str(), "incidents" | "both")
}

pub fn call_fits(f: &DiscordFeed, c: &Call) -> bool {
    let all = format!("{} {} {}", c.transcript, c.summary.as_deref().unwrap_or_default(), c.incident_type.as_deref().unwrap_or_default());
    wants_calls(f)
        && service_fits(f, c.service)
        && any(&f.talkgroups, |t| *t == format!("{}:{}", c.system_id, c.tgid))
        && urgent_enough(f, c.priority)
        && any(&f.keywords, |k| says(&all, k))
}

/// `talkgroups`: "system:talkgroup" of the incident's calls.
pub fn incident_fits(f: &DiscordFeed, i: &Incident, talkgroups: &[String]) -> bool {
    let all = format!("{} {} {}", i.incident_type, i.summary.as_deref().unwrap_or_default(), i.address.as_deref().unwrap_or_default());
    wants_incidents(f)
        && service_fits(f, i.service)
        && any(&f.talkgroups, |t| talkgroups.contains(t))
        && urgent_enough(f, Some(i.priority))
        && any(&f.keywords, |k| says(&all, k))
}

/// "22:00-07:00", also over midnight. `now` is "HH:MM" where the site is.
pub fn is_quiet(hours: &str, now: &str) -> bool {
    let minutes = |t: &str| -> Option<u32> {
        let (h, m) = t.trim().split_once(':')?;
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        (h <= 24 && m < 60).then_some(h * 60 + m)
    };
    let Some((from, to)) = hours.split_once('-').and_then(|(a, b)| minutes(a).zip(minutes(b))) else { return false };
    let Some(now) = minutes(now) else { return false };
    if from <= to { (from..to).contains(&now) } else { now >= from || now < to }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_chosen_has_to_fit() {
        let call = Call { system_id: 1, tgid: 101, service: Service::Fire, transcript: "Engine 5, a structure FIRE, Main Street".into(), priority: Some(Priority::P2), ..Default::default() };
        let feed = DiscordFeed { enabled: true, what: "calls".into(), ..Default::default() };
        assert!(call_fits(&feed, &call));
        let with = |f: fn(&mut DiscordFeed)| { let mut x = feed.clone(); f(&mut x); call_fits(&x, &call) };
        assert!(with(|f| f.keywords = vec!["structure fire".into()]));
        assert!(!with(|f| f.keywords = vec!["struct".into()]));
        assert!(with(|f| f.talkgroups = vec!["1:101".into()]) && !with(|f| f.talkgroups = vec!["2:101".into()]));
        assert!(with(|f| f.max_priority = "p2".into()) && !with(|f| f.max_priority = "p1".into()));
        assert!(!with(|f| f.services = vec!["police".into()]));
        assert!(!with(|f| f.what = "incidents".into()) && with(|f| f.what = "both".into()));
        assert!(!with(|f| f.enabled = false));
    }

    #[test]
    fn quiet_hours_go_over_midnight() {
        for (hours, now, quiet) in [("22:00-07:00", "23:10", true), ("22:00-07:00", "06:59", true), ("22:00-07:00", "07:00", false), ("12:00-13:00", "12:30", true), ("", "03:00", false), ("nonsense", "03:00", false)] {
            assert_eq!(is_quiet(hours, now), quiet, "{hours} at {now}");
        }
    }
}
