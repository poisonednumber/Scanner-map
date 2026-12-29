//! How much there is, and where. From the database: asking a bucket for its files takes long and costs money.

use crate::{Store, archive, lock};
use anyhow::Result;
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;

const HOUR_MS: i64 = 3_600_000;
const DAYS: i64 = 30;
/// Audio of calls, and of deleted ones that can still be brought back.
const ALL: &str = "(SELECT started_at AS at,COALESCE(audio_bytes,0) AS bytes,audio_place AS place FROM calls WHERE audio_path IS NOT NULL
    UNION ALL SELECT json_extract(call,'$.started_at'),COALESCE(json_extract(call,'$.audio_bytes'),0),json_extract(call,'$.audio_place') FROM trash WHERE json_extract(call,'$.audio_path') IS NOT NULL)";

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub bytes: i64,
    pub files: i64,
    /// Not known for a bucket.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Day {
    pub at: i64,
    pub bytes: i64,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Moving {
    pub done: i64,
    pub total: i64,
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub local: Amount,
    pub remote: Option<Amount>,
    /// Files that wait here for their place to answer.
    pub parked: i64,
    pub per_day: Vec<Day>,
    pub oldest_at: Option<i64>,
    pub job: Option<Moving>,
}

impl Store {
    pub async fn usage(&self, now: i64) -> Result<Usage> {
        let zone = self.cfg.get().site.timezone.clone();
        let mut u = self.db.read_async(move |c| {
            let mut u = Usage::default();
            let mut remote = Amount::default();
            for row in c.prepare_cached(&format!("SELECT COALESCE(place,'local'),SUM(bytes),COUNT(*) FROM {ALL} GROUP BY 1"))?.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
                let (place, bytes, files) = row?;
                if place == crate::BORROWED {
                    continue;
                }
                let add = |a: &Amount| Amount { bytes: a.bytes + bytes, files: a.files + files, free_bytes: None };
                if place != "remote" { u.local = add(&u.local) }
                if matches!(place.as_str(), "remote" | "both") { remote = add(&remote) }
                if place == "parked" { u.parked += files }
            }
            u.remote = (remote.files > 0).then_some(remote);
            u.oldest_at = c.query_row(&format!("SELECT MIN(at) FROM {ALL}"), [], |r| r.get(0))?;
            let mut days = BTreeMap::new();
            // By the hour first: that adds up to local days in every time zone but a few.
            for row in c.prepare_cached(&format!("SELECT at/{HOUR_MS}*{HOUR_MS},SUM(bytes) FROM {ALL} WHERE at>=?1 GROUP BY 1"))?.query_map([now - DAYS * 24 * HOUR_MS], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
                let (at, bytes) = row?;
                *days.entry(archive::day_start(&zone, at)).or_insert(0) += bytes;
            }
            u.per_day = days.into_iter().map(|(at, bytes)| Day { at, bytes }).collect();
            Ok(u)
        }).await?;
        if u.remote.is_none() && self.known().bucket().is_some() {
            u.remote = Some(Amount::default());
        }
        u.job = lock(&self.job).as_ref().map(|j| Moving { done: j.done, total: j.total });
        let (me, folder) = (self.clone(), self.wanted().folder.unwrap_or_else(|| self.inbox.clone()));
        // A NAS that's away mustn't hold up the page.
        let free = tokio::task::spawn_blocking(move || me.free(&folder));
        u.local.free_bytes = tokio::time::timeout(Duration::from_secs(3), free).await.ok().and_then(|r| r.ok()).flatten();
        Ok(u)
    }
}
