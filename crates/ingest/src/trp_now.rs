//! What Trunk Recorder Pro says about this moment: calls on the air, their live sound, and how its receivers are.

use crate::lenient::{integer, number, text};
use crate::line::Ear;
use serde_json::{Value, json};
use sm_core::air::{Level, OnAir, Part, RecorderHealth, Trouble, Voice};
use sm_core::now_ms;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

/// Sound may come a moment after its call left the list.
const EAR_KEPT: Duration = Duration::from_secs(10);
const PCM: u8 = 2;
const OPUS: u8 = 3;
/// Kind, system, call and talkgroup.
const FRAME_HEAD: usize = 11;

pub(crate) struct Now {
    run: u64,
    version: String,
    opus: bool,
    pub calls: Vec<OnAir>,
    /// By their number in this run of the recorder.
    pub systems: Vec<String>,
    started: HashMap<i64, i64>,
    ears: HashMap<u32, (Ear, Instant)>,
    status: Value,
}

impl Now {
    pub(crate) fn new(run: u64) -> Self {
        Self { run, version: String::new(), opus: false, calls: vec![], systems: vec![], started: HashMap::new(), ears: HashMap::new(), status: Value::Null }
    }

    pub(crate) fn hello(&mut self, v: &Value) {
        self.version = text(v.get("version")).unwrap_or_default();
        self.opus = v["capabilities"].as_array().is_some_and(|l| l.iter().any(|c| c == "audioOpus"));
    }

    /// The request for live sound, or for no more of it.
    pub(crate) fn ask(&self, on: bool) -> Message {
        Message::Text(json!({"type": "listen", "on": on, "codec": if self.opus { "opus" } else { "pcm" }}).to_string().into())
    }

    pub(crate) fn status(&mut self, v: &Value) {
        self.systems = v["status"]["systemNames"].as_array().into_iter().flatten().map(|n| n.as_str().unwrap_or_default().to_string()).collect();
        let engine = number(v["status"].get("nowS"));
        let now = now_ms();
        let started = &mut self.started;
        let mut here = vec![];
        self.calls = v["calls"].as_array().into_iter().flatten().filter_map(|c| {
            let is = |k: &str| c[k].as_bool().unwrap_or(false);
            let (id, tgid) = (integer(c.get("id"))?, integer(c.get("talkgroup")).filter(|t| *t > 0)?);
            // What isn't recorded or can't be understood has no sound.
            if c["state"] != "recording" || (is("encrypted") && !is("decrypted")) {
                return None;
            }
            here.push(id);
            // Its clock counts from its own start; asked once, or the time would tremble.
            let at = *started.entry(id).or_insert_with(|| engine.zip(number(c.get("startS"))).map_or(now, |(e, s)| now - ((e - s).max(0.0) * 1000.0) as i64));
            let system = text(c.get("systemName")).unwrap_or_default();
            Some(OnAir {
                key: format!("{}-{id}", self.run),
                system_key: system.clone(),
                system_name: system,
                tgid,
                label: text(c.get("alphaTag")).unwrap_or_default(),
                started_at: at,
                freq_hz: integer(c.get("freqHz")),
                site: text(c.get("site")),
                emergency: is("emergency"),
                radio_id: c["sources"].as_array().and_then(|l| integer(l.last())).filter(|r| *r > 0),
                ..Default::default()
            })
        }).collect();
        started.retain(|id, _| here.contains(id));
        self.ears.retain(|_, (_, used)| used.elapsed() < EAR_KEPT);
        self.status = json!({"systems": v["status"]["systems"], "sources": v["sources"]});
    }

    /// A binary message as sound, or None when it is something else.
    pub(crate) fn voice(&mut self, b: &[u8]) -> Option<Voice> {
        let kind = *b.first()?;
        if !matches!(kind, PCM | OPUS) || b.len() < FRAME_HEAD {
            return None;
        }
        let word = |at: usize| Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?));
        let system = usize::from(u16::from_le_bytes([b[1], b[2]]));
        let (call, tgid) = (word(3)?, word(7)?);
        let mut samples = vec![];
        if kind == PCM {
            samples.extend(b[FRAME_HEAD..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)));
        } else {
            if let Entry::Vacant(e) = self.ears.entry(call) {
                e.insert((Ear::new()?, Instant::now()));
            }
            let (ear, used) = self.ears.get_mut(&call)?;
            *used = Instant::now();
            // How many packets there are, then each with its length in front.
            let mut rest = b.get(FRAME_HEAD + 2..)?;
            while let Some((len, more)) = rest.split_first_chunk::<2>() {
                let Some((packet, after)) = more.split_at_checked(usize::from(u16::from_le_bytes(*len))) else { break };
                ear.hear(packet, &mut samples);
                rest = after;
            }
        }
        (!samples.is_empty()).then(|| Voice { key: format!("{}-{call}", self.run), system_key: self.systems.get(system).cloned().unwrap_or_default(), tgid: i64::from(tgid), samples })
    }

    pub(crate) fn health(&self) -> Status {
        Status(self.status.clone(), self.version.clone())
    }
}

/// How the receivers and towers were at one moment.
pub(crate) struct Status(Value, String);

fn mhz(hz: f64) -> String {
    let n = format!("{:.5}", hz / 1e6);
    format!("{} MHz", n.trim_end_matches('0').trim_end_matches('.'))
}

impl Status {
    /// Together with what it lists as problems itself.
    pub(crate) fn with(&self, problems: &Value) -> RecorderHealth {
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let sources = list(&self.0["sources"]);
        let source_name = |s: &Value| text(s.pointer("/settings/name")).or_else(|| text(s.get("label"))).unwrap_or_else(|| "Receiver".into());
        let mut troubles = vec![];
        let receivers = sources.iter().map(|s| {
            let down = number(s.get("downS")).is_some() || s["ended"] == true;
            let name = source_name(s);
            if down {
                let why = text(s.get("lastError")).map(|e| format!(": {e}")).unwrap_or_default();
                troubles.push(Trouble { key: format!("down-{}", s["id"]), level: Level::Error, text: format!("The receiver {name} isn't working{why}."), fix: "Unplug it and plug it back in, or try another USB port.".into() });
            }
            let detail = [number(s.get("centerHz")).map(|h| format!("around {}", mhz(h))), number(s.get("rateHz")).map(|h| format!("{} wide", mhz(h)))].into_iter().flatten().collect::<Vec<_>>().join(", ");
            Part { name, ok: !down, detail: if down { "Not working".into() } else { detail } }
        }).collect();
        let systems = list(&self.0["systems"]);
        let site_name = |t: &Value| text(t.get("name")).unwrap_or_else(|| "Site".into());
        let sites = systems.iter().flat_map(|s| list(&s["sites"])).map(|t| {
            let control = number(t.get("controlChannelHz"));
            Part { name: site_name(&t), ok: control.is_some(), detail: control.map_or_else(|| "Looking for its control channel".into(), |h| format!("Control channel {}", mhz(h))) }
        }).collect();
        for p in list(&problems["problems"]) {
            let about = &p["about"];
            let of = |list: &[Value], name: &dyn Fn(&Value) -> String| list.iter().find(|x| x["id"] == about["id"] || x["siteId"] == about["id"]).map(name);
            let who = match about["of"].as_str().unwrap_or_default() {
                "source" => of(&sources, &source_name).unwrap_or_else(|| "The receiver".into()),
                "site" => of(&systems.iter().flat_map(|s| list(&s["sites"])).collect::<Vec<_>>(), &site_name).unwrap_or_else(|| "The site".into()),
                "system" => of(&systems, &|s| text(s.get("shortName")).unwrap_or_default()).unwrap_or_else(|| "The system".into()),
                _ => String::new(),
            };
            troubles.extend(trouble(&p, &who));
        }
        RecorderHealth { program: "trunk_recorder_pro".into(), version: self.1.clone(), receivers, sites, troubles }
    }
}

/// One of its problems in our words. What has nothing to do with getting calls is left to its own page.
fn trouble(p: &Value, who: &str) -> Option<Trouble> {
    let what = &p["what"];
    let kind = what["kind"].as_str()?;
    let level = match p["level"].as_str()? { "error" => Level::Error, "warning" => Level::Warn, _ => Level::Info };
    let n = |k: &str| number(what.get(k)).unwrap_or(0.0);
    let said = |k: &str| text(what.get(k)).map(|t| format!(": {t}")).unwrap_or_default();
    let usb = "Use a USB port of its own, close other programs, or choose a lower sample rate.";
    let gain = "Turn its gain down in the recorder.";
    let (text, fix) = match kind {
        "dropping" => (format!("{who} is losing radio data, so calls have gaps."), usb),
        "radioError" => (format!("{who} reports a fault{}.", said("error")), "Unplug it and plug it back in, or try another USB port."),
        "clipping" | "fullScale" => (format!("{who} is overloaded by strong signals."), gain),
        "gainLow" => (format!("{who} hears very little."), "Turn its gain up in the recorder, and check the antenna."),
        "ppmOff" => (format!("{who} is tuned slightly off."), "Switch on AutoTune in the recorder."),
        "rateOff" => (format!("{who} delivers data at the wrong speed."), usb),
        "noControlChannel" => (format!("{who} has a control channel that no receiver covers."), "Move a receiver's center frequency in the recorder."),
        "otherSystem" => (format!("{who} is hearing another system's control channel."), "Check its control channels in the recorder."),
        "controlLost" => (format!("{who} lost its control channel, so no calls come in."), "Check the antenna and its cable."),
        "controlPoor" => (format!("{who} comes in badly: {:.0}% of its control messages are lost.", n("lostPct")), "Check the antenna and its cable, or adjust the gain."),
        "underUsual" => (format!("{who} comes in worse than usual."), "Check the antenna and its cable."),
        "noRecorder" => (format!("{who} missed calls because too many were on at once."), "Allow more recorders for its receiver."),
        "outOfBand" => (format!("{who} missed calls outside what the receivers cover."), "Add a receiver, or move the center frequency."),
        "noCodec" => (format!("{who} uses a voice codec the recorder doesn't have."), "See the recorder's own page."),
        "decoderStopped" => (format!("{who} stopped decoding."), "Restart the recorder."),
        "unwritable" => (format!("The recorder can't save its files{}.", said("why")), "Check the disk and the folder's permissions."),
        "diskFull" => (format!("The recorder's disk is {:.0}% full.", n("usedPct")), "Free some space, or keep its calls for a shorter time."),
        "memoryShort" => ("The recorder's computer is short of memory.".into(), "Close other programs on it."),
        "cpuBusy" => (format!("The recorder's computer is {:.0}% busy.", n("pct")), "Close other programs on it, or choose a lower sample rate."),
        "throttled" => ("The recorder's Raspberry Pi is slowed down by heat or a weak power supply.".into(), "Use a stronger power supply, or cool it."),
        "hot" => (format!("The recorder's computer is hot: {:.0} °C.", n("celsius")), "Give it more air."),
        "clockOff" => ("The recorder's clock is off, so call times are too.".into(), "Let its computer set the time by itself."),
        _ => return None,
    };
    Some(Trouble { key: format!("{kind}-{}", p["about"]["id"]).replace('"', ""), level, text, fix: fix.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> Value {
        json!({"type": "status", "status": {"nowS": 100.0, "systemNames": ["moco"], "systems": [{"id": 2, "shortName": "moco", "sites": [{"siteId": 5, "name": "North", "controlChannelHz": 774681250}]}]},
            "sources": [{"id": 1, "label": "RTL", "settings": {"name": "Stick"}, "centerHz": 772300000, "rateHz": 2400000, "downS": null, "ended": false}],
            "calls": [
                {"id": 9, "systemName": "moco", "talkgroup": 101, "alphaTag": "7A", "state": "recording", "encrypted": false, "startS": 97.5, "sources": [7, 8], "freqHz": 771731250},
                {"id": 10, "systemName": "moco", "talkgroup": 102, "state": "recording", "encrypted": true, "startS": 99.0, "sources": []},
                {"id": 11, "systemName": "moco", "talkgroup": 103, "state": "monitoring", "encrypted": false, "startS": 99.0, "sources": []}]})
    }

    #[test]
    fn shows_calls_that_can_be_heard() {
        let mut now = Now::new(3);
        now.status(&status());
        let [c] = &now.calls[..] else { panic!("{:?}", now.calls) };
        assert_eq!((c.key.as_str(), c.tgid, c.label.as_str(), c.radio_id), ("3-9", 101, "7A", Some(8)));
        assert!((now_ms() - c.started_at - 2500).abs() < 500);
        let first = c.started_at;
        std::thread::sleep(Duration::from_millis(20));
        now.status(&status());
        assert_eq!(now.calls[0].started_at, first, "its start doesn't tremble");
    }

    #[test]
    fn reads_sound_plain_and_as_opus() {
        let mut now = Now::new(1);
        now.status(&status());
        let head = |kind: u8| [&[kind, 0, 0][..], &9u32.to_le_bytes(), &101u32.to_le_bytes()].concat();
        let v = now.voice(&[&head(PCM)[..], &[1, 0, 255, 255]].concat()).unwrap();
        assert_eq!((v.key.as_str(), v.system_key.as_str(), v.tgid, v.samples), ("1-9", "moco", 101, vec![1, -1]));
        let mut encoder = opus2::Encoder::new(8000, opus2::Channels::Mono, opus2::Application::Voip).unwrap();
        let packet = encoder.encode_vec(&[500i16; 160], 400).unwrap();
        let one = [&(packet.len() as u16).to_le_bytes()[..], &packet].concat();
        let v = now.voice(&[&head(OPUS)[..], &2u16.to_le_bytes(), &one, &one].concat()).unwrap();
        assert_eq!(v.samples.len(), 320);
        assert!(now.voice(&[&head(OPUS)[..], &1u16.to_le_bytes(), &[200, 0, 1]].concat()).is_none(), "cut short");
        assert!(now.voice(&[4, 1, 2]).is_none() && now.voice(&[]).is_none());
    }

    #[test]
    fn tells_what_is_wrong_in_plain_words() {
        let mut now = Now::new(1);
        now.status(&status());
        let said = json!({"problems": [
            {"about": {"of": "source", "id": 1}, "level": "warning", "what": {"kind": "clipping", "pct": 3}},
            {"about": {"of": "site", "id": 5}, "level": "error", "what": {"kind": "controlLost", "hz": null}},
            {"about": {"of": "plugin", "id": "x"}, "level": "error", "what": {"kind": "pluginProblem", "why": "?"}}]});
        let h = now.health().with(&said);
        assert_eq!(h.troubles.iter().map(|t| (t.level, t.text.as_str())).collect::<Vec<_>>(), [(Level::Warn, "Stick is overloaded by strong signals."), (Level::Error, "North lost its control channel, so no calls come in.")]);
        assert_eq!((h.receivers[0].detail.as_str(), h.sites[0].detail.as_str()), ("around 772.3 MHz, 2.4 MHz wide", "Control channel 774.68125 MHz"));
        let mut broken = status();
        broken["sources"][0]["downS"] = json!(4);
        now.status(&broken);
        assert!(now.health().with(&Value::Null).troubles[0].text.contains("Stick isn't working"));
    }
}
