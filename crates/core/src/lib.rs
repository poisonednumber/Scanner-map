//! Shared contracts: domain types, configuration, database and event bus.
//! Every other crate depends on this one; this one depends on none of them.

pub mod air;
pub mod clock;
pub mod config;
pub mod db;
pub mod events;
pub mod model;

pub use config::{Config, ConfigStore};
pub use db::Db;
pub use events::{Bus, Event};
pub use model::*;

/// Milliseconds since the Unix epoch, the only time format stored or sent.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// Great-circle distance in metres.
pub fn distance_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = (lat2 - lat1, (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    12_742_000.0 * h.sqrt().min(1.0).asin()
}
