//! The speech and AI engines Scanner Map runs itself: what this computer can
//! handle, pinned and verified downloads, and the processes.

mod catalog;
mod download;
mod extract;
mod hardware;
mod manager;
mod own;
mod process;
mod recommend;
mod remote;
mod tailscale;

pub use catalog::{Build, Catalog, FileRef, Model, catalog};
pub use hardware::{Cpu, Gpu, Hardware, detect_hardware};
pub use manager::{EngineStatus, MOST_COPIES, Manager};
pub use own::{OwnModel, Trained};
pub use remote::{Remote, RemoteStatus, tunnel_token};
pub use recommend::{Choice, MoreSpeech, Recommendation, Tier, recommend};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineKind {
    Speech,
    Ai,
}

impl EngineKind {
    pub const ALL: [Self; 2] = [Self::Speech, Self::Ai];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Speech => "speech",
            Self::Ai => "ai",
        }
    }
    /// The Progress job its downloads report under.
    pub fn job(self) -> &'static str {
        match self {
            Self::Speech => "engine:speech",
            Self::Ai => "engine:ai",
        }
    }
}
