//! Calls and names from other programs: uploads from recorders, a live link to
//! Trunk Recorder Pro, watched folders, and talkgroup lists.

mod folder;
mod lenient;
mod line;
mod record;
mod sdrtrunk;
pub mod talkgroups;
mod trp;
mod trp_now;
mod upload;

pub use folder::run_folder;
pub use sdrtrunk::{run_sdrtrunk, try_sdrtrunk};
pub use talkgroups::{TalkgroupImport, TgRow};
pub use trp::run_trp;
pub use upload::{Upload, UploadForm, interpret_upload};

/// A call on its way in. Whoever takes it says whether it was kept, so what fails can come again and nothing is deleted too early.
#[derive(Debug)]
pub struct Arrival {
    pub call: sm_core::IncomingCall,
    pub kept: tokio::sync::oneshot::Sender<bool>,
}
impl Arrival {
    fn new(call: sm_core::IncomingCall) -> (Self, tokio::sync::oneshot::Receiver<bool>) {
        let (kept, answer) = tokio::sync::oneshot::channel();
        (Self { call, kept }, answer)
    }
}

/// How a source we connect to is doing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatus {
    pub state: SourceState,
    /// One line for people.
    pub detail: String,
    /// When its last call began, Unix ms.
    pub last_call_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceState {
    /// Connected, with recent calls.
    Live,
    /// Connected, but quiet for a while.
    Idle,
    Error,
    /// Connecting, or nothing received yet.
    Waiting,
}

impl SourceState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Idle => "idle",
            Self::Error => "error",
            Self::Waiting => "waiting",
        }
    }
}

/// Quiet this long turns "live" into "idle".
const IDLE_AFTER_MS: i64 = 10 * 60_000;

fn working(last_call_at: Option<i64>, detail: impl Into<String>) -> SourceStatus {
    let state = match last_call_at {
        None => SourceState::Waiting,
        Some(at) if sm_core::now_ms() - at > IDLE_AFTER_MS => SourceState::Idle,
        Some(_) => SourceState::Live,
    };
    SourceStatus { state, detail: detail.into(), last_call_at }
}
