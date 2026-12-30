//! In-process event bus. The web socket forwards every event as JSON:
//! `{"type":"call_updated","data":{...}}`.

use crate::air::OnAir;
use crate::model::{Call, Incident, IncidentEvent, Unit};
use serde::Serialize;
use tokio::sync::broadcast;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    CallAdded(Box<Call>),
    CallUpdated(Box<Call>),
    CallRemoved { id: i64 },
    IncidentUpdated(Box<Incident>),
    IncidentLog(IncidentEvent),
    IncidentRemoved { id: i64 },
    UnitUpdated(Box<Unit>),
    UnitRemoved { id: i64 },
    Alert(AlertHit),
    /// Who is talking now. Only for pages that asked for it.
    OnAir(Box<OnAirNow>),
    /// Long job: engine download, area build, update. `fraction` is 0..1, None when unknown.
    #[serde(rename_all = "camelCase")]
    Progress { job: String, label: String, fraction: Option<f32>, done: bool, error: Option<String> },
    /// Something in /api/status changed; refetch it.
    StatusChanged,
    /// Many calls or incidents changed at once; refetch what is on screen. Never for a single call.
    DataChanged,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct OnAirNow {
    pub calls: Vec<OnAir>,
    /// Systems that can be heard as they speak.
    pub live: Vec<i64>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlertHit {
    pub id: i64,
    pub at: i64,
    pub rule_id: i64,
    pub rule_name: String,
    pub title: String,
    pub body: String,
    pub call_id: Option<i64>,
    pub incident_id: Option<i64>,
    pub sound: bool,
}

#[derive(Clone)]
pub struct Bus(broadcast::Sender<Event>);

impl Default for Bus {
    fn default() -> Self {
        Self(broadcast::channel(4096).0)
    }
}

impl Bus {
    /// Having no listeners is normal, so the result is ignored.
    pub fn send(&self, event: Event) {
        let _ = self.0.send(event);
    }
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }
    pub fn progress(&self, job: &str, label: impl Into<String>, fraction: Option<f32>) {
        self.send(Event::Progress { job: job.into(), label: label.into(), fraction, done: false, error: None });
    }
    pub fn finished(&self, job: &str, label: impl Into<String>, error: Option<String>) {
        self.send(Event::Progress { job: job.into(), label: label.into(), fraction: Some(1.0), done: true, error });
    }
}
