//! What a talkgroup's channel is called, which category it belongs in, and in what order they stand. Nothing here asks Discord.

use crate::rooms::{Channel, TEXT};
use sm_core::{Service, Talkgroup, TalkgroupRole, config};

const LONGEST_NAME: usize = 90;
/// Where channels wait that had no calls for a while.
pub(crate) const QUIET: &str = "Quiet channels";
/// Everything `talkgroup_groups` can be.
pub(crate) const GROUPINGS: [&str; 4] = ["area", "service", "area_service", "system"];
const DAY_MS: i64 = 86_400_000;
/// Discord's ids tell when something was made, counted from the start of 2015.
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

/// The category's name: the service, the county or whatever area the list gives, both, or the radio system.
pub(crate) fn group(d: &config::Discord, tg: &Talkgroup, system: &str) -> String {
    let service = crate::look::service(tg.service);
    let (area, system) = (tg.area.trim(), system.trim());
    let place = if area.is_empty() { system } else { area };
    let name = match d.talkgroup_groups.as_str() {
        "area" if !place.is_empty() => place.to_string(),
        "area_service" if !place.is_empty() => format!("{} {service}", place.strip_suffix(" County").unwrap_or(place)),
        "system" if !system.is_empty() => system.to_string(),
        _ => service.to_string(),
    };
    crate::text::plain(&name, LONGEST_NAME)
}
/// "Fire" and its overflow "Fire 2", but not "Fire 2 North".
pub(crate) fn is_named(category: &str, name: &str) -> bool {
    let rest = category.get(..name.len()).filter(|c| c.eq_ignore_ascii_case(name)).map(|_| &category[name.len()..]);
    rest.is_some_and(|r| r.is_empty() || r.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// The channel's own name, as Discord writes them: "fire-disp", "4005-fire-disp", "🚒-fire-disp".
pub(crate) fn channel(d: &config::Discord, tg: &Talkgroup, tgid: i64) -> String {
    let short = if tg.label.trim().is_empty() { format!("tg {tgid}") } else { tg.label.clone() };
    let words = match d.organize.names.as_str() {
        "name" if !tg.name.trim().is_empty() => tg.name.clone(),
        "number" if !tg.label.trim().is_empty() => format!("{tgid} {short}"),
        _ => short,
    };
    let slug = crate::text::slug(&words);
    if d.organize.icons { format!("{}-{slug}", icon(tg.service)) } else { slug }
}
fn icon(s: Service) -> &'static str {
    match s { Service::Fire => "🚒", Service::Police => "🚓", Service::Ems => "🚑", Service::PublicWorks => "🚧", Service::Other => "📻" }
}

/// (system, talkgroup) of a channel this bot made for one: "[sm:tg:1:4005]".
pub(crate) fn talkgroup_of(c: &Channel) -> Option<(i64, i64)> {
    let (_, mark) = c.topic.split_once("[sm:tg:").filter(|_| c.kind == TEXT)?;
    let (system, tgid) = mark.split_once(']')?.0.split_once(':')?;
    Some((system.parse().ok()?, tgid.parse().ok()?))
}

/// Whether this talkgroup gets a channel at all.
pub(crate) fn is_picked(d: &config::Discord, tg: &Talkgroup, system: i64, tgid: i64) -> bool {
    let o = &d.organize;
    if o.pick != "some" {
        return true;
    }
    let by_kind = !o.areas.is_empty() || !o.services.is_empty();
    let area = o.areas.is_empty() || o.areas.iter().any(|a| a.trim().eq_ignore_ascii_case(tg.area.trim()));
    let service = o.services.is_empty() || o.services.iter().any(|s| s == tg.service.as_str());
    by_kind && area && service || o.talkgroups.contains(&format!("{system}:{tgid}"))
}
/// When something with this id was made, or a message with it written.
pub(crate) fn made_at(id: &str) -> Option<i64> {
    id.parse::<i64>().ok().map(|id| (id >> 22) + DISCORD_EPOCH_MS)
}
/// No calls for as long as was chosen, counted from when the channel was made if there never was one.
pub(crate) fn is_quiet(d: &config::Discord, last_call: Option<i64>, channel: &str, now: i64) -> bool {
    let made = made_at(channel).unwrap_or(now);
    d.organize.quiet_days > 0 && now - last_call.unwrap_or(0).max(made) > i64::from(d.organize.quiet_days) * DAY_MS
}

/// What something is sorted by, lowest first.
pub(crate) type Rank = (i64, i64, String);
pub(crate) fn rank(order: &str, tg: &Talkgroup, tgid: i64) -> Rank {
    let after_dispatch = i64::from(tg.role != TalkgroupRole::Dispatch);
    let name = natural(if tg.label.trim().is_empty() { &tg.name } else { &tg.label });
    match order {
        "number" => (0, tgid, name),
        "dispatch" => (after_dispatch, 0, name),
        "service" => (turn(tg.service), after_dispatch, name),
        _ => (0, 0, name),
    }
}
/// The same for the category of a county and service: a county's categories stand together.
pub(crate) fn group_rank(tg: &Talkgroup, system: &str, category: &str) -> Rank {
    let place = if tg.area.trim().is_empty() { system } else { &tg.area };
    (0, 0, format!("{}{}{}", natural(place.trim()), turn(tg.service), natural(category)))
}
fn turn(s: Service) -> i64 {
    match s { Service::Police => 0, Service::Fire => 1, Service::Ems => 2, Service::PublicWorks => 3, Service::Other => 4 }
}
/// So that "Tac 2" comes before "Tac 10".
fn natural(s: &str) -> String {
    const WIDTH: usize = 12;
    let mut out = String::new();
    let mut digits = String::new();
    for c in s.to_lowercase().chars().chain(['\0']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&format!("{:0>WIDTH$}", std::mem::take(&mut digits)));
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tg(area: &str, service: Service, label: &str) -> Talkgroup {
        Talkgroup { area: area.into(), service, label: label.into(), name: "Fire Dispatch".into(), ..Default::default() }
    }
    fn with(f: impl FnOnce(&mut config::Discord)) -> config::Discord {
        let mut d = config::Discord::default();
        f(&mut d);
        d
    }

    #[test]
    fn groups_are_told_from_their_names() {
        assert!(is_named("Fire", "fire") && is_named("Fire 2", "Fire"));
        assert!(!is_named("Fire 2 North", "Fire") && !is_named("Firehouse", "Fire") && !is_named("Fir", "Fire") && !is_named("Fire ", "Fire"));
        let by = |g: &str, area: &str| group(&with(|d| d.talkgroup_groups = g.into()), &tg(area, Service::Fire, "x"), "Big System");
        assert_eq!((by("area", "Sample County"), by("area", " ")), ("Sample County".into(), "Big System".into()));
        assert_eq!((by("system", "Sample County"), by("service", "Sample County")), ("Big System".into(), "Fire".into()));
        assert_eq!((by("area_service", "Sample County"), by("area_service", "")), ("Sample Fire".into(), "Big System Fire".into()));
    }

    #[test]
    fn channels_are_named_as_chosen() {
        let t = tg("", Service::Fire, "FD Disp");
        let name = |names: &str, icons: bool, t: &Talkgroup| channel(&with(|d| { d.organize.names = names.into(); d.organize.icons = icons; }), t, 4005);
        assert_eq!((name("label", false, &t), name("name", false, &t), name("number", true, &t)), ("fd-disp".into(), "fire-dispatch".into(), "🚒-4005-fd-disp".into()));
        assert_eq!(name("number", false, &tg("", Service::Fire, "")), "tg-4005");
    }

    #[test]
    fn only_picked_talkgroups_get_a_channel() {
        let some = |f: &dyn Fn(&mut config::ChannelRules)| with(|d| { d.organize.pick = "some".into(); f(&mut d.organize) });
        let t = tg("Sample County", Service::Fire, "x");
        assert!(is_picked(&config::Discord::default(), &t, 1, 5));
        assert!(!is_picked(&some(&|_| {}), &t, 1, 5), "nothing chosen is nothing");
        assert!(is_picked(&some(&|o| o.areas = vec!["sample county".into()]), &t, 1, 5));
        assert!(!is_picked(&some(&|o| { o.areas = vec!["Sample County".into()]; o.services = vec!["police".into()]; }), &t, 1, 5), "both have to fit");
        assert!(is_picked(&some(&|o| { o.services = vec!["police".into()]; o.talkgroups = vec!["1:5".into()]; }), &t, 1, 5), "ticked by itself");
    }

    #[test]
    fn quiet_is_counted_from_the_last_call_or_the_channel() {
        let d = with(|d| d.organize.quiet_days = 7);
        let now = DISCORD_EPOCH_MS + 100 * DAY_MS;
        let made = |day: i64| ((day * DAY_MS) << 22).to_string();
        assert!(is_quiet(&d, None, &made(1), now) && is_quiet(&d, Some(now - 8 * DAY_MS), &made(1), now));
        assert!(!is_quiet(&d, Some(now - DAY_MS), &made(1), now) && !is_quiet(&d, None, &made(99), now) && !is_quiet(&config::Discord::default(), None, &made(1), now));
    }

    #[test]
    fn channels_stand_in_order() {
        let mut all = vec![(tg("", Service::Fire, "Tac 10"), 3), (tg("", Service::Fire, "Tac 2"), 9), (Talkgroup { role: TalkgroupRole::Dispatch, ..tg("", Service::Fire, "Zone Disp") }, 5)];
        let mut by = |order: &str| { all.sort_by_key(|(t, n)| rank(order, t, *n)); all.iter().map(|(_, n)| *n).collect::<Vec<_>>() };
        assert_eq!((by("name"), by("number"), by("dispatch")), (vec![9, 3, 5], vec![3, 5, 9], vec![5, 9, 3]));
        all.push((tg("", Service::Police, "Zulu"), 7));
        all.sort_by_key(|(t, n)| rank("service", t, *n));
        assert_eq!(all.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [7, 5, 9, 3], "police, then fire with dispatch first");
        let place = |area: &str, s: Service| group_rank(&tg(area, s, "x"), "Big System", "x");
        assert!(place("Adams County", Service::Ems) < place("Bell County", Service::Police) && place("Bell County", Service::Police) < place("Bell County", Service::Fire));
    }
}
