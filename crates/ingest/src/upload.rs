//! Uploads in Rdio Scanner's form, as sent by SDRTrunk, Trunk Recorder, Rdio Scanner
//! itself and many others, each with habits of its own.

use crate::lenient::{audio_mime, filled, hz, integer, json, number, text, time_ms};
use crate::record;
use bytes::Bytes;
use regex::Regex;
use serde_json::Value;
use sm_core::{CallSource, IncomingCall, SourceKind};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default)]
pub struct UploadForm {
    pub fields: HashMap<String, String>,
    /// File name and content.
    pub audio: Option<(String, Bytes)>,
    pub user_agent: String,
}

#[derive(Debug)]
pub enum Upload {
    /// A connection test, nothing to store.
    Test,
    Call(Box<IncomingCall>),
    /// What is missing, as in "no talkgroup".
    Rejected(String),
}

static FROM_RADIO: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"FROM_(\d{1,9})").ok());

impl UploadForm {
    /// The first of these fields with something in it.
    fn get(&self, names: &[&str]) -> Option<String> {
        names.iter().find_map(|n| filled(self.fields.get(*n)?))
    }
    fn num(&self, names: &[&str]) -> Option<f64> {
        names.iter().find_map(|n| self.fields.get(*n)?.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
    }
    fn json(&self, names: &[&str]) -> Option<Value> {
        names.iter().find_map(|n| json(&filled(self.fields.get(*n)?)?))
    }
    fn is_set(&self, name: &str) -> bool {
        self.fields.get(name).is_some_and(|v| matches!(v.trim(), "1" | "true"))
    }

    fn kind(&self) -> SourceKind {
        let agent = self.user_agent.to_ascii_lowercase();
        if agent.contains("sdrtrunk") || self.fields.contains_key("talkerAlias") {
            SourceKind::Sdrtrunk
        } else if agent.contains("trunk") || self.fields.contains_key("meta") || self.fields.get("sources").is_some_and(|s| s.contains("\"src\"")) {
            SourceKind::TrunkRecorder
        } else {
            SourceKind::RdioScanner
        }
    }
}

pub fn interpret_upload(form: UploadForm) -> Upload {
    if form.is_set("test") {
        return Upload::Test;
    }
    let kind = form.kind();
    let Some((file, audio)) = form.audio.clone().filter(|(_, a)| !a.is_empty()) else {
        return Upload::Rejected(if form.get(&["talkgroup", "meta"]).is_none() { "no talkgroup" } else { "no audio" }.into());
    };
    let name = form.get(&["audioName", "audioFilename"]).unwrap_or(file);
    let mime = audio_mime(&audio, &name, &form.get(&["audioType", "audioMime"]).unwrap_or_default());

    if let Some(meta) = form.json(&["meta"]) {
        return record::to_call(&meta, kind, audio, mime).map_or_else(|| Upload::Rejected("no talkgroup".into()), |c| Upload::Call(Box::new(c)));
    }
    let Some(tgid) = form.num(&["talkgroup", "talkgroupId"]).map(|t| t as i64).filter(|t| *t > 0) else {
        return Upload::Rejected("no talkgroup".into());
    };
    let Some(started_at) = form.get(&["timestamp"]).as_deref().and_then(time_ms).or_else(|| form.get(&["dateTime"]).as_deref().and_then(time_ms)) else {
        return Upload::Rejected("no date and time".into());
    };
    let label = form.get(&["systemLabel"]);
    let number = form.get(&["system", "systemId"]);
    let system_key = label.clone().or_else(|| number.clone()).unwrap_or_else(|| "default".into());
    let system_name = label.unwrap_or_else(|| number.map_or_else(|| "Radio system".into(), |n| format!("System {n}")));
    let group = form.get(&["talkgroupGroup"]).or_else(|| text(form.json(&["talkgroupGroups"])?.get(0)));
    let duration_ms = form.num(&["audioLength", "duration"]).map(|s| (s * 1000.0) as i64).filter(|d| *d > 0);
    Upload::Call(Box::new(IncomingCall {
        kind,
        system_key,
        system_name,
        tgid,
        tg_label: form.get(&["talkgroupLabel"]),
        tg_name: form.get(&["talkgroupName"]),
        tg_tag: form.get(&["talkgroupTag"]),
        tg_group: group,
        site: form.get(&["site", "siteLabel"]),
        started_at,
        duration_ms,
        signal: form.json(&["frequencies"]).and_then(|f| record::from_errors(&f, ["errorCount", "spikeCount"], duration_ms)),
        bit_errors: form.json(&["frequencies"]).and_then(|f| record::bit_errors(&f, "errorCount", duration_ms)),
        freq_hz: form.num(&["frequency"]).and_then(hz),
        emergency: form.is_set("emergency"),
        encrypted: form.is_set("encrypted"),
        patches: record::patches(form.json(&["patches", "patched_talkgroups"]).as_ref(), tgid),
        sources: sources(&form, &name),
        audio,
        audio_mime: mime,
        upstream_transcript: form.get(&["transcript"]),
    }))
}

fn sources(form: &UploadForm, file: &str) -> Vec<CallSource> {
    let mut list: Vec<CallSource> = form.json(&["sources", "units"]).as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(|s| {
        let first = |names: &[&str]| names.iter().find_map(|n| s.get(*n));
        let radio_id = integer(first(&["src", "unitRef", "unit", "id"]).or(Some(s))).filter(|r| *r > 0)?;
        Some(CallSource {
            radio_id,
            pos_ms: (number(first(&["pos", "offset"])).unwrap_or(0.0).max(0.0) * 1000.0).round() as i64,
            alias: text(first(&["tag", "label", "name"])),
            ..CallSource::default()
        })
    }).collect();
    if list.is_empty() {
        let radio = form.num(&["source", "unit"]).map(|r| r as i64).filter(|r| *r > 0);
        // SDRTrunk names files ..._TO_<talkgroup>_FROM_<radio>.mp3
        let radio = radio.or_else(|| FROM_RADIO.as_ref()?.captures(file)?.get(1)?.as_str().parse().ok().filter(|r| *r > 0));
        list.extend(radio.map(|radio_id| CallSource { radio_id, ..CallSource::default() }));
    }
    // SDRTrunk's name for the radio talking; only certain with a single one.
    if let (Some(alias), [only]) = (form.get(&["talkerAlias"]), list.as_mut_slice())
        && only.alias.is_none()
    {
        only.alias = Some(alias);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(agent: &str, fields: &[(&str, &str)]) -> UploadForm {
        UploadForm { fields: fields.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), audio: Some(("call.mp3".into(), Bytes::from_static(b"ID3...."))), user_agent: agent.into() }
    }
    fn call(f: UploadForm) -> IncomingCall {
        match interpret_upload(f) {
            Upload::Call(c) => *c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn sdrtrunk() {
        let test = UploadForm { audio: None, ..form("sdrtrunk", &[("key", "k"), ("system", "1"), ("test", "1")]) };
        assert!(matches!(interpret_upload(test), Upload::Test));
        let mut f = form("sdrtrunk", &[("system", "7"), ("systemLabel", "MoCo"), ("dateTime", "1766700000"), ("talkgroup", "101"), ("source", "7160101"), ("frequency", "851012500"), ("talkerAlias", ""), ("talkgroupLabel", "Fire Disp"), ("talkgroupGroup", "Fire"), ("patches", "[101,102,7160101]")]);
        let c = call(f.clone());
        assert_eq!((c.kind, c.system_key.as_str(), c.tgid, c.started_at, c.patches), (SourceKind::Sdrtrunk, "MoCo", 101, 1_766_700_000_000, vec![102]));
        assert_eq!((c.sources[0].radio_id, c.sources[0].alias.clone(), c.audio_mime.as_str()), (7_160_101, None, "audio/mpeg"));
        f.fields.insert("talkerAlias".into(), "ENGINE 716".into());
        f.fields.remove("source");
        f.audio = Some(("20251225_170000_MoCo_TO_101_FROM_55.mp3".into(), Bytes::from_static(b"ID3")));
        let c = call(f);
        assert_eq!((c.sources[0].radio_id, c.sources[0].alias.as_deref()), (55, Some("ENGINE 716")));
    }

    #[test]
    fn trunk_recorder() {
        let c = call(form("TrunkRecorder1.0", &[("audioName", "1.m4a"), ("audioType", "audio/mp4"), ("dateTime", "1766700000"), ("frequency", "851012500"), ("patches", "[]"), ("talkgroup", "101"), ("talkgroupLabel", "FD Disp"), ("talkgroupTag", "Fire Dispatch"), ("talkgroupName", "Fire \"A\""), ("system", "3"), ("systemLabel", "moco"),
            ("sources", r#"[{ "pos": 0.00, "src": 101, "tag": "E\716 "x"" }, { "pos": 3.14, "src": -1, "tag": "" }, { "pos": 4.5, "src": 102, "tag": "" }]"#)]));
        assert_eq!((c.kind, c.system_key.as_str(), c.sources.len(), c.sources[1].pos_ms), (SourceKind::TrunkRecorder, "moco", 2, 4500));
        assert_eq!(c.sources[0].alias.as_deref(), Some(r#"E\716 "x""#));
        let c = call(form("", &[("meta", r#"{"talkgroup":5,"start_time":1766700000,"short_name":"abc","srcList":[]}"#)]));
        assert_eq!((c.kind, c.system_key.as_str(), c.tgid), (SourceKind::TrunkRecorder, "abc", 5));
    }

    #[test]
    fn rdio_scanner_and_what_is_missing() {
        let c = call(form("Go-http-client", &[("timestamp", "1766700000123"), ("system", "11"), ("talkgroup", "9001"), ("talkgroupGroups", r#"["Fire","All"]"#), ("site", "2"), ("units", r#"[{"unitRef":44,"offset":1.5,"label":"M7"}]"#), ("audioMime", "audio/mpeg")]));
        assert_eq!((c.kind, c.system_key.as_str(), c.system_name.as_str(), c.started_at, c.tg_group.as_deref()), (SourceKind::RdioScanner, "11", "System 11", 1_766_700_000_123, Some("Fire")));
        assert_eq!((c.sources[0].radio_id, c.sources[0].pos_ms, c.sources[0].alias.as_deref()), (44, 1500, Some("M7")));
        assert_eq!(call(form("", &[("dateTime", "2025-12-25T22:00:00Z"), ("talkgroup", "1"), ("sources", "[5,6]")])).sources.len(), 2);
        let why = |f| match interpret_upload(f) { Upload::Rejected(w) => w, o => panic!("{o:?}") };
        assert_eq!(why(form("", &[("dateTime", "1766700000")])), "no talkgroup");
        assert_eq!(why(form("", &[("talkgroup", "4")])), "no date and time");
        assert_eq!(why(UploadForm { audio: None, ..form("", &[("talkgroup", "4"), ("dateTime", "1766700000")]) }), "no audio");
        assert_eq!(why(UploadForm::default()), "no talkgroup");
    }
}
