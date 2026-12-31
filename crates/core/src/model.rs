//! Domain types shared across crates and serialized to the web interface.
//! JSON is camelCase; enums are snake_case strings; times are Unix ms.

use bytes::Bytes;
use serde::{Deserialize, Serialize};

/// Declares a unit-variant enum with a stable text form for JSON and SQL.
macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident = $txt:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
        pub enum $name { $($(#[$vm])* #[serde(rename = $txt)] $var),+ }
        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$var),+];
            pub fn as_str(self) -> &'static str { match self { $(Self::$var => $txt),+ } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($txt => Some(Self::$var),)+ _ => None } }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.as_str()) }
        }
    };
}

text_enum!(
    /// Who a talkgroup, unit or incident belongs to.
    Service { Police = "police", Fire = "fire", Ems = "ems", PublicWorks = "public_works", #[default] Other = "other" }
);
text_enum!(
    /// P1 is an immediate threat to life; P4 is routine.
    Priority { P1 = "p1", P2 = "p2", #[default] P3 = "p3", P4 = "p4" }
);
text_enum!(IncidentStatus {
    #[default] Pending = "pending", Dispatched = "dispatched", EnRoute = "en_route", OnScene = "on_scene",
    UnderControl = "under_control", Closed = "closed",
});
text_enum!(UnitStatus {
    #[default] Unknown = "unknown", Available = "available", Dispatched = "dispatched", EnRoute = "en_route",
    OnScene = "on_scene", Transporting = "transporting", AtHospital = "at_hospital", OutOfService = "out_of_service",
});
text_enum!(
    /// What a channel is used for. Dispatch channels carry the addresses.
    TalkgroupRole { Dispatch = "dispatch", Tactical = "tactical", Talkaround = "talkaround", Hospital = "hospital", #[default] Other = "other" }
);
text_enum!(CallStatus {
    #[default] Received = "received", Transcribing = "transcribing", Analyzing = "analyzing", Done = "done",
    /// Kept without a transcript (encrypted, too short, talkgroup switched off).
    Skipped = "skipped", Failed = "failed",
});
text_enum!(
    /// How a point was found, best first.
    GeoMethod {
        Gps = "gps", Manual = "manual", AddressPoint = "address_point", AddressRange = "address_range", Intersection = "intersection",
        Place = "place", Online = "online", Block = "block", Street = "street", #[default] Area = "area",
    }
);
text_enum!(SourceKind {
    Sdrtrunk = "sdrtrunk", TrunkRecorder = "trunk_recorder", TrunkRecorderPro = "trunk_recorder_pro",
    RdioScanner = "rdio_scanner", Folder = "folder", Demo = "demo", #[default] Other = "other",
});

// ---------------------------------------------------------------- ingest

/// One radio keying up inside a recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CallSource {
    pub radio_id: i64,
    /// Offset in the audio where this radio starts talking.
    pub pos_ms: i64,
    /// Alias from the recorder's unit file or heard over the air.
    pub alias: Option<String>,
    /// Name of the unit this radio is thought to be, for showing when there's no alias. A guess: never learn from it.
    pub unit: Option<String>,
    /// GPS sent by the radio with this transmission.
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub emergency: bool,
}

/// A recorded call as handed over by any source, normalised.
#[derive(Debug, Clone, Default)]
pub struct IncomingCall {
    pub kind: SourceKind,
    /// Stable identity of the radio system: the recorder's short name / label, else its number.
    pub system_key: String,
    pub system_name: String,
    pub tgid: i64,
    pub tg_label: Option<String>,
    pub tg_name: Option<String>,
    pub tg_tag: Option<String>,
    pub tg_group: Option<String>,
    pub site: Option<String>,
    pub started_at: i64,
    /// As claimed by the recorder; measured from the audio when absent.
    pub duration_ms: Option<i64>,
    pub freq_hz: Option<i64>,
    /// How much of the voice came through whole, 0 to 100. None when the recorder doesn't say.
    pub signal: Option<i64>,
    /// Bit errors in each 20 ms of voice. Unlike `signal`, recorders count these alike, so two copies of one call can be compared.
    pub bit_errors: Option<f64>,
    pub emergency: bool,
    pub encrypted: bool,
    pub patches: Vec<i64>,
    pub sources: Vec<CallSource>,
    pub audio: Bytes,
    pub audio_mime: String,
    /// Transcript already made upstream (Trunk Recorder Pro plugins), used when ours is off.
    pub upstream_transcript: Option<String>,
}

// ---------------------------------------------------------------- speech

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Segment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    /// Which radio said it, when known.
    pub radio_id: Option<i64>,
    /// 0..1
    pub confidence: Option<f32>,
}

/// How sure the speech engine was of a whole call, 0..1. None when it doesn't say, or a person wrote the text.
pub fn clarity(segments: &[Segment]) -> Option<f64> {
    let (sum, letters) = segments.iter().filter_map(|s| Some((f64::from(s.confidence?), s.text.len() as f64))).fold((0.0, 0.0), |a, (c, n)| (a.0 + c * n, a.1 + n));
    (letters > 0.0).then(|| sum / letters)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Transcript {
    /// Cleaned and corrected; empty means nothing intelligible.
    pub text: String,
    /// As the engine returned it.
    pub raw: String,
    pub segments: Vec<Segment>,
    /// 0..1
    pub confidence: Option<f32>,
    pub engine: String,
    pub took_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tone {
    /// "two_tone" | "long" | "pulsed" | "hi_low" | "dtmf"
    pub kind: String,
    pub freqs_hz: Vec<f32>,
    pub start_ms: i64,
    pub end_ms: i64,
    /// Department or station, when the pair is in the configured tone list.
    pub label: Option<String>,
}

// ---------------------------------------------------------------- understanding

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UnitMention {
    /// As spoken: "Engine 74", "Charles 34".
    pub name: String,
    pub status: Option<UnitStatus>,
}

/// A location as spoken, split up as far as possible. Never contains guesses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocationMention {
    /// Verbatim from the transcript.
    pub text: String,
    pub house_number: Option<String>,
    pub street: Option<String>,
    /// "at Jasmine Terrace", "between X and Y".
    pub cross_streets: Vec<String>,
    /// Named place: "Holy Cross Hospital".
    pub place: Option<String>,
    /// Town or neighbourhood, only when spoken.
    pub city: Option<String>,
    /// "block of": the number is approximate.
    pub is_block: bool,
    /// Apartment, suite, floor.
    pub unit: Option<String>,
}

/// The one turning point that says how bad it is, whoever reports it.
pub const CPR: &str = "CPR in progress";

/// Everything read out of one transcript, by the AI, the rules, or both.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Extraction {
    /// False for chatter, radio checks and acknowledgements.
    pub is_incident_related: bool,
    /// Announces a new event rather than following one up.
    pub is_new_dispatch: bool,
    /// Short type as dispatch would say it: "Structure fire".
    pub incident_type: Option<String>,
    /// Coarse group for icons and filters; see `CATEGORIES`.
    pub category: Option<String>,
    pub priority: Option<Priority>,
    pub service: Option<Service>,
    pub locations: Vec<LocationMention>,
    pub units: Vec<UnitMention>,
    pub incident_status: Option<IncidentStatus>,
    /// Turning points crews reported: "Fire knocked down", "First search clear".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub milestones: Vec<String>,
    /// The channel units were told to use, as in channel names: "7A1", "TAC 2".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// One factual line.
    pub summary: Option<String>,
    /// Further separate incidents read in the same transmission.
    pub others: Vec<Extraction>,
    /// Where one of `others` is; the first one's place is the call's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    /// "rules" | "ai"
    pub by: String,
    /// The AI was paused or out of reach, so the rules read this; it's read again when the AI is back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missed: bool,
}

/// The only category keys used anywhere. The interface owns icon and colour.
pub const CATEGORIES: &[&str] = &[
    "fire", "medical", "crash", "violence", "weapon", "theft", "disturbance", "suspicious", "traffic", "alarm", "rescue", "hazmat",
    "pursuit", "missing", "welfare", "animal", "utility", "other",
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Placement {
    pub lat: f64,
    pub lon: f64,
    /// Clean address with corrected street names: "8630 Fenton St, Silver Spring".
    pub label: String,
    /// 0..1; below `geo.min_confidence` it is kept as a suggestion, not pinned.
    pub confidence: f64,
    /// The true spot is probably within this distance.
    pub radius_m: f64,
    pub method: GeoMethod,
    /// "gazetteer", "census", "nominatim", "google", ...
    pub provider: String,
    /// Plain-language reasons, shown in "why here?".
    pub reasons: Vec<String>,
    /// Runners-up for one-click correction.
    pub alternatives: Vec<PlacementAlt>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlacementAlt {
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub confidence: f64,
}

// ---------------------------------------------------------------- stored records

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct System {
    pub id: i64,
    pub key: String,
    pub name: String,
    pub kind: SourceKind,
    pub last_call_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Talkgroup {
    pub system_id: i64,
    pub tgid: i64,
    pub label: String,
    pub name: String,
    pub tag: String,
    pub group: String,
    pub service: Service,
    pub role: TalkgroupRole,
    /// Town or county this channel covers; steers geocoding.
    pub area: String,
    pub transcribe: bool,
    pub map: bool,
    pub cad: bool,
    pub muted: bool,
    pub last_call_at: Option<i64>,
    pub calls_24h: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Call {
    pub id: i64,
    pub system_id: i64,
    pub system_name: String,
    pub tgid: i64,
    pub tg_label: String,
    pub tg_name: String,
    pub service: Service,
    pub started_at: i64,
    pub duration_ms: i64,
    pub freq_hz: Option<i64>,
    pub emergency: bool,
    pub encrypted: bool,
    pub kind: SourceKind,
    pub status: CallStatus,
    pub sources: Vec<CallSource>,
    pub patches: Vec<i64>,
    pub transcript: String,
    pub segments: Vec<Segment>,
    pub tones: Vec<Tone>,
    pub keywords: Vec<String>,
    pub incident_type: Option<String>,
    pub category: Option<String>,
    pub priority: Option<Priority>,
    pub summary: Option<String>,
    pub placement: Option<Placement>,
    pub incident_id: Option<i64>,
    pub starred: bool,
    pub has_audio: bool,
    /// How much of the voice came through whole, 0 to 100, when the recorder says.
    pub signal: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Incident {
    pub id: i64,
    pub opened_at: i64,
    pub updated_at: i64,
    pub closed_at: Option<i64>,
    /// "radio" | "quiet" | "manual" | "merged"
    pub close_reason: Option<String>,
    pub incident_type: String,
    pub category: String,
    pub priority: Priority,
    pub status: IncidentStatus,
    pub service: Service,
    pub address: Option<String>,
    pub placement: Option<Placement>,
    pub summary: Option<String>,
    pub talkgroups: Vec<String>,
    pub call_count: i64,
    pub units: Vec<IncidentUnit>,
    pub pinned: bool,
    /// When the status last changed.
    pub status_at: Option<i64>,
    /// What crews reported along the way, oldest first.
    pub progress: Vec<String>,
    /// The summary was written by the AI.
    pub summary_by_ai: bool,
    /// Another incident that the AI takes to be the same event.
    pub same_as: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IncidentUnit {
    pub unit_id: i64,
    pub name: String,
    pub service: Service,
    pub status: UnitStatus,
    pub dispatched_at: Option<i64>,
    pub en_route_at: Option<i64>,
    pub on_scene_at: Option<i64>,
    pub transporting_at: Option<i64>,
    pub cleared_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IncidentEvent {
    pub id: i64,
    pub incident_id: i64,
    pub at: i64,
    /// "opened" | "status" | "unit" | "priority" | "location" | "progress" | "note" | "merged" | "closed" | "reopened"
    pub kind: String,
    pub text: String,
    pub call_id: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Unit {
    pub id: i64,
    /// Normalised identity within a system: "E74".
    pub key: String,
    pub system_id: i64,
    pub name: String,
    pub service: Service,
    pub status: UnitStatus,
    pub status_at: Option<i64>,
    pub incident_id: Option<i64>,
    pub radio_ids: Vec<i64>,
    /// Last known point. Always say how it is known: never shown as live GPS unless `loc_source` is "gps".
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub loc_at: Option<i64>,
    /// "gps" | "scene" (reported on scene there) | "spoken" (gave its location) | "hospital" | "station"
    pub loc_source: Option<String>,
    /// Where it is heading, while en route or transporting.
    pub dest_lat: Option<f64>,
    pub dest_lon: Option<f64>,
    pub dest_label: Option<String>,
    pub last_heard_at: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackPoint {
    pub at: i64,
    pub lat: f64,
    pub lon: f64,
    pub source: String,
    pub status: UnitStatus,
    pub label: Option<String>,
    pub incident_id: Option<i64>,
    pub call_id: Option<i64>,
}
