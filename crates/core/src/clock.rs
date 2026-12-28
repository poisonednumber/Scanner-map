//! Times as people read them.

use jiff::{Timestamp, tz::TimeZone};

fn format(tz: TimeZone, ms: i64, pattern: &str) -> String {
    Timestamp::from_millisecond(ms).unwrap_or_default().to_zoned(tz).strftime(pattern).to_string()
}
pub fn utc(ms: i64, pattern: &str) -> String {
    format(TimeZone::UTC, ms, pattern)
}
/// In the site's own time; this computer's when the name isn't known.
pub fn local(zone: &str, ms: i64, pattern: &str) -> String {
    format(TimeZone::get(zone).unwrap_or_else(|_| TimeZone::system()), ms, pattern)
}
pub fn hour(zone: &str, ms: i64) -> u8 {
    local(zone, ms, "%H").parse().unwrap_or(0)
}
