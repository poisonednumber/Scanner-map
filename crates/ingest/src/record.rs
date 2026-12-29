//! Trunk Recorder's call description: written beside each recording, sent with
//! uploads as `meta`, and what Trunk Recorder Pro calls a record.

use crate::lenient::{epoch_ms, hz, integer, number, text};
use bytes::Bytes;
use serde_json::Value;
use sm_core::{CallSource, IncomingCall, SourceKind};

/// None when it names no talkgroup or time.
pub(crate) fn to_call(r: &Value, kind: SourceKind, audio: Bytes, audio_mime: String) -> Option<IncomingCall> {
    let tgid = integer(r.get("talkgroup")).filter(|t| *t > 0)?;
    let started_at = number(r.get("start_time_ms")).or_else(|| number(r.get("start_time"))).filter(|t| *t > 0.0).map(epoch_ms)?;
    let flag = |k: &str| integer(r.get(k)).unwrap_or(0) != 0;
    let duration_ms = number(r.get("call_length_ms")).or_else(|| number(r.get("call_length")).map(|s| s * 1000.0)).map(|d| d as i64).filter(|d| *d > 0);
    let system = text(r.get("short_name")).unwrap_or_else(|| "default".into());
    Some(IncomingCall {
        kind,
        system_key: system.clone(),
        system_name: system,
        tgid,
        tg_label: text(r.get("talkgroup_tag")),
        tg_name: text(r.get("talkgroup_description")),
        tg_tag: text(r.get("talkgroup_group_tag")),
        tg_group: text(r.get("talkgroup_group")),
        site: text(r.get("site")),
        started_at,
        duration_ms,
        freq_hz: number(r.get("freq")).and_then(hz),
        signal: signal(r, duration_ms),
        bit_errors: r.get("freqList").and_then(|f| bit_errors(f, "error_count", duration_ms)),
        emergency: flag("emergency"),
        // Voice Trunk Recorder Pro had the key for is ordinary audio.
        encrypted: flag("encrypted") && !flag("decrypted"),
        patches: patches(r.get("patched_talkgroups"), tgid),
        sources: r.get("srcList").and_then(Value::as_array).map(|l| l.iter().filter_map(source).collect()).unwrap_or_default(),
        audio,
        audio_mime,
        upstream_transcript: None,
    })
}

/// Trunk Recorder Pro measures it. Trunk Recorder counts bit errors, and spikes: pieces of voice too damaged to play.
/// There are 50 pieces in a second; a few errors in one are repaired without anyone hearing it, so they weigh little.
fn signal(r: &Value, duration_ms: Option<i64>) -> Option<i64> {
    if let Some(clean) = number(r.get("clean_voice_pct")) {
        return Some(clean.clamp(0.0, 100.0).round() as i64);
    }
    from_errors(r.get("freqList")?, ["error_count", "spike_count"], duration_ms)
}
/// `names`: what the bit errors and the spikes are called.
pub(crate) fn from_errors(heard: &Value, names: [&str; 2], duration_ms: Option<i64>) -> Option<i64> {
    const ERROR_COSTS: f64 = 5.0;
    let [errors, spikes] = [per_piece(heard, names[0], names[0], duration_ms)?, per_piece(heard, names[1], names[0], duration_ms)?];
    Some((100.0 - 100.0 * spikes - ERROR_COSTS * errors).clamp(0.0, 100.0).round() as i64)
}
/// Spikes are left out: not every recorder counts them.
pub(crate) fn bit_errors(heard: &Value, name: &str, duration_ms: Option<i64>) -> Option<f64> {
    per_piece(heard, name, name, duration_ms)
}
/// How many there were in each piece of voice. None when the recorder doesn't count, which it shows by leaving out `told_by`.
fn per_piece(heard: &Value, name: &str, told_by: &str, duration_ms: Option<i64>) -> Option<f64> {
    const PIECE_MS: f64 = 20.0;
    let heard = heard.as_array().filter(|l| l.iter().any(|f| f.get(told_by).is_some()))?;
    let count = |k: &str| heard.iter().filter_map(|f| number(f.get(k))).sum::<f64>();
    let ms = duration_ms.map(|d| d as f64).or_else(|| Some(count("len") * 1000.0)).filter(|d| *d > 0.0)?;
    Some(count(name) * PIECE_MS / ms)
}

fn source(s: &Value) -> Option<CallSource> {
    let radio_id = integer(s.get("src")).filter(|r| *r > 0)?;
    let place = |k| number(s.get(k)).filter(|n| *n != 0.0);
    let (lat, lon) = match (place("lat"), place("lon")) {
        (Some(a), Some(b)) if a.abs() <= 90.0 && b.abs() <= 180.0 => (Some(a), Some(b)),
        _ => (None, None),
    };
    Some(CallSource {
        radio_id,
        pos_ms: (number(s.get("pos")).unwrap_or(0.0).max(0.0) * 1000.0).round() as i64,
        alias: text(s.get("tag")).or_else(|| text(s.get("tag_ota"))),
        unit: None,
        lat,
        lon,
        emergency: integer(s.get("emergency")).unwrap_or(0) != 0,
    })
}

/// Other talkgroups joined to this one. SDRTrunk adds radio ids to the same list; talkgroup
/// numbers are 16 bit on the systems that patch, so larger ones are radios.
pub(crate) fn patches(v: Option<&Value>, tgid: i64) -> Vec<i64> {
    let limit = if tgid > 65_535 { i64::MAX } else { 65_535 };
    let mut out = vec![];
    for id in v.and_then(Value::as_array).into_iter().flatten().filter_map(|x| integer(Some(x))) {
        if id > 0 && id <= limit && id != tgid && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn how_well_it_was_heard() {
        let of = |r: Value| signal(&r, Some(10_000));
        assert_eq!(of(json!({"clean_voice_pct": 88.28})), Some(88));
        assert_eq!(of(json!({"freqList": [{"error_count": 0, "spike_count": 0}]})), Some(100));
        assert_eq!(of(json!({"freqList": [{"error_count": 100, "spike_count": 50}, {"error_count": 0, "spike_count": 50}]})), Some(79));
        assert_eq!(of(json!({"freqList": [{"error_count": 9000, "spike_count": 900}]})), Some(0));
        assert_eq!(from_errors(&json!([{"errorCount": 20, "spikeCount": 5, "len": 10}]), ["errorCount", "spikeCount"], None), Some(99));
        assert_eq!(bit_errors(&json!([{"errorCount": 20, "spikeCount": 5, "len": 10}, {"errorCount": 30, "len": 10}]), "errorCount", None), Some(0.05));
        assert_eq!(bit_errors(&json!([{"freq": 1, "len": 10}]), "errorCount", None), None, "unknown isn't perfect");
        assert_eq!((of(json!({})), of(json!({"freqList": [{"freq": 1}]}))), (None, None), "unknown isn't bad");
    }

    #[test]
    fn reads_a_record() {
        let r = json!({"freq": 851_012_500, "start_time": 1_766_700_000, "start_time_ms": 1_766_700_000_250i64, "emergency": 1, "encrypted": 1, "decrypted": 1, "call_length": 7,
            "talkgroup": 101, "talkgroup_tag": "FD Disp", "talkgroup_description": "-", "talkgroup_group_tag": "Fire Dispatch", "short_name": "moco", "patched_talkgroups": [101, 102, 7_160_101],
            "srcList": [{"src": 7_160_101, "pos": 0, "tag": "", "tag_ota": "E716", "lat": 39.0, "lon": -77.0}, {"src": -1, "pos": 2}, {"src": 5, "pos": 3.25, "lat": 0, "lon": 0}]});
        let c = to_call(&r, SourceKind::TrunkRecorder, Bytes::new(), String::new()).unwrap();
        assert_eq!((c.started_at, c.duration_ms, c.emergency, c.encrypted, c.patches, c.tg_name), (1_766_700_000_250, Some(7000), true, false, vec![102], None));
        assert_eq!((c.sources.len(), c.sources[0].alias.as_deref(), c.sources[0].lat, c.sources[1].pos_ms, c.sources[1].lat), (2, Some("E716"), Some(39.0), 3250, None));
        assert!(to_call(&json!({"talkgroup": 0, "start_time": 5}), SourceKind::Folder, Bytes::new(), String::new()).is_none());
    }
}
