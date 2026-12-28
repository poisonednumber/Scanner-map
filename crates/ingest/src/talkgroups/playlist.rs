//! SDRTrunk playlists: aliases for talkgroups and radios, kept in named lists
//! that channels, and so radio systems, refer to.

use super::{Parsed, TalkgroupImport, TgRow};
use anyhow::{Context, Result};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::{BTreeMap, HashMap};

/// One attribute's text; "xsi:type" also answers to "type".
fn attribute(e: &BytesStart, name: &str) -> String {
    e.attributes().with_checks(false).flatten().find(|a| a.key.local_name().as_ref() == name.as_bytes())
        .and_then(|a| quick_xml::escape::unescape(std::str::from_utf8(&a.value).ok()?).ok().map(|v| v.trim().to_string())).unwrap_or_default()
}

#[derive(Default)]
struct Alias {
    list: String,
    name: String,
    group: String,
    talkgroups: Vec<i64>,
    radios: Vec<i64>,
}

impl Alias {
    fn identify(&mut self, e: &BytesStart) {
        let kind = attribute(e, "type").to_lowercase();
        // Ranges cover many numbers with one name, which says nothing about any of them.
        if kind.contains("range") {
            return;
        }
        let value = ["value", "talkgroup", "radio"].iter().find_map(|a| attribute(e, a).parse::<i64>().ok()).filter(|v| *v > 0);
        let Some(value) = value else { return };
        if kind.contains("talkgroup") {
            self.talkgroups.push(value);
        } else if kind.contains("radio") {
            self.radios.push(value);
        }
    }
}

pub(super) fn parse(text: &str) -> Result<Parsed> {
    let mut reader = Reader::from_str(text);
    let mut lists: BTreeMap<String, TalkgroupImport> = BTreeMap::new();
    let mut systems: HashMap<String, String> = HashMap::new();
    let mut alias: Option<Alias> = None;
    let mut channel_system = String::new();
    // Text comes in pieces around entities such as &amp;.
    let mut list_name: Option<String> = None;
    loop {
        match reader.read_event().context("This playlist is damaged. Open SDRTrunk, save the playlist and try again")? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == b"id" => {
                if let Some(a) = &mut alias {
                    a.identify(&e);
                }
            }
            Event::Start(e) => match e.local_name().as_ref() {
                b"alias" => alias = Some(Alias { list: attribute(&e, "list"), name: attribute(&e, "name"), group: attribute(&e, "group"), ..Alias::default() }),
                b"channel" => channel_system = attribute(&e, "system"),
                b"alias_list_name" => list_name = Some(String::new()),
                _ => {}
            },
            Event::Text(t) => {
                if let Some(n) = &mut list_name {
                    n.push_str(&t.decode().unwrap_or_default());
                }
            }
            Event::GeneralRef(r) => {
                if let Some(n) = &mut list_name {
                    n.push_str(&super::radioreference::entity(&r));
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"alias" => {
                    if let Some(a) = alias.take().filter(|a| !a.name.is_empty()) {
                        let to = lists.entry(a.list.clone()).or_default();
                        to.talkgroups.extend(a.talkgroups.iter().map(|id| TgRow::new(*id, &a.name, "", "", &a.group)));
                        to.radios.extend(a.radios.iter().map(|id| (*id, a.name.clone())));
                    }
                }
                b"alias_list_name" => {
                    let list = list_name.take().unwrap_or_default().trim().to_string();
                    if !list.is_empty() && !channel_system.is_empty() {
                        systems.entry(list).or_insert_with(|| channel_system.clone());
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    // Calls arrive under the channel's system name, so names go there too.
    let mut out: BTreeMap<String, TalkgroupImport> = BTreeMap::new();
    for (list, found) in lists {
        let system = systems.get(&list).cloned().unwrap_or(list);
        let to = out.entry(system.clone()).or_default();
        (to.system_key, to.system_name) = (system.clone(), system);
        to.talkgroups.extend(found.talkgroups);
        to.radios.extend(found.radios);
    }
    Ok(Parsed { kind: "sdrtrunk_playlist".into(), systems: out.into_values().filter(|s| !s.talkgroups.is_empty() || !s.radios.is_empty()).collect(), notes: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_go_to_the_system_that_uses_them() {
        let xml = r#"<playlist version="4">
          <alias group="Fire &amp; Rescue" list="MoCo &amp; aliases" name="7A Dispatch" color="1"><id type="priority" priority="1"/><id type="talkgroup" value="101" protocol="APCO25"/></alias>
          <alias list="MoCo &amp; aliases" name="E716"><id type="radio" value="7160101" protocol="APCO25"/></alias>
          <alias list="MoCo &amp; aliases" name="All"><id type="talkgroupRange" min="1" max="65535" protocol="APCO25"/></alias>
          <alias list="Other" name="Old style"><id xsi:type="talkgroupID" talkgroup="33"/></alias>
          <channel system="MoCo" site="1" name="CC"><alias_list_name>MoCo &amp; aliases</alias_list_name></channel>
        </playlist>"#;
        let p = parse(xml).unwrap();
        assert_eq!(p.systems.iter().map(|s| (s.system_key.as_str(), s.talkgroups.len(), s.radios.len())).collect::<Vec<_>>(), [("MoCo", 1, 1), ("Other", 1, 0)]);
        assert_eq!((p.systems[0].talkgroups[0].group.as_str(), p.systems[0].talkgroups[0].service.as_str()), ("Fire & Rescue", "fire"));
        assert!(parse("<playlist><alias").is_err());
    }
}
