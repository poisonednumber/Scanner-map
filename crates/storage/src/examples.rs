//! Checked transcripts with their recordings, kept to teach the speech model with.

use crate::Store;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use sm_core::{db, now_ms};

/// Whisper listens to half a minute at a time, so a longer call can't be one example.
pub const LONGEST_MS: i64 = 30_000;
const LARGEST: usize = 4 << 20;
/// More would only make backups slow; the oldest have to be deleted first.
const MOST: i64 = 10_000;
/// Fixes nobody has looked at yet.
const MOST_WAITING: i64 = 500;
pub const LONGEST_TEXT: usize = 4000;

/// What somebody says was really said in a call.
#[derive(Debug, Clone)]
pub struct Fix {
    pub call: i64,
    pub text: String,
    pub who: String,
    /// "web" | "discord"
    pub source: &'static str,
    /// From someone who may change things. Others' fixes wait until an admin agrees.
    pub sure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fixed {
    /// The transcript is right now, and there was nothing to learn from it: no recording, too long, or training is off.
    Saved,
    /// And it's an example.
    Learned,
    /// An admin has to agree first.
    Waiting,
    /// An admin has fixed this one already.
    Settled,
    /// Too many are waiting.
    Full,
}

impl Store {
    /// Keeps the fix with a copy of the recording. Call this before the transcript is changed: what was heard is part of it.
    pub async fn learn(&self, fix: &Fix) -> Result<Fixed> {
        let id = fix.call;
        let not_kept = if fix.sure { Fixed::Saved } else { Fixed::Full };
        let found = self.db.read_async(move |c| {
            let Some(call) = db::call(c, id)? else { return Ok(None) };
            let more: (String, Option<String>, String, String) = c.query_row(
                "SELECT COALESCE(NULLIF(transcript_raw,''),transcript),audio_path,audio_place,COALESCE(audio_mime,'') FROM calls WHERE id=?1", [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            let count: (i64, i64) = c.query_row("SELECT COUNT(*),COUNT(*) FILTER (WHERE state='waiting') FROM training WHERE call_id<>?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(Some((call, more, count)))
        }).await?;
        let (call, (heard, path, place, mime), (all, waiting)) = found.context("that call doesn't exist any more")?;
        if all >= MOST || (!fix.sure && waiting >= MOST_WAITING) {
            return Ok(not_kept);
        }
        let audio = match path {
            Some(p) if call.duration_ms <= LONGEST_MS => self.read(&p, &place).await.ok().filter(|a| a.len() <= LARGEST),
            _ => None,
        };
        let Some(audio) = audio else { return Ok(not_kept) };
        let (fix, segments) = (fix.clone(), serde_json::to_string(&call.segments)?);
        self.db.write_async(move |tx| {
            let state = if fix.sure { "ready" } else { "waiting" };
            // What was heard, and when, is only known the first time: later the transcript is a person's.
            let n = tx.execute(
                "INSERT INTO training(call_id,at,label,duration_ms,heard,segments,text,state,source,who,mime,audio) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                 ON CONFLICT(call_id) DO UPDATE SET at=excluded.at,text=excluded.text,state=excluded.state,source=excluded.source,who=excluded.who
                 WHERE excluded.state='ready' OR training.state='waiting'",
                params![fix.call, now_ms(), call.tg_label, call.duration_ms, heard, segments, fix.text, state, fix.source, fix.who, mime, audio.as_ref()],
            )?;
            Ok(match (n, fix.sure) { (0, _) => Fixed::Settled, (_, true) => Fixed::Learned, _ => Fixed::Waiting })
        }).await
    }

    /// Whether this call is an example already, and an admin agreed.
    pub async fn is_learned(&self, call: i64) -> Result<bool> {
        self.db.read_async(move |c| Ok(c.query_row("SELECT 1 FROM training WHERE call_id=?1 AND state='ready'", [call], |_| Ok(())).optional()?.is_some())).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sm_core::{ConfigStore, Db, SourceKind};

    fn fix(call: i64, text: &str, sure: bool) -> Fix {
        Fix { call, text: text.into(), who: "ann".into(), source: "web", sure }
    }

    #[tokio::test]
    async fn a_fix_outlives_its_call_and_an_admins_word_counts_for_more() {
        let dir = tempfile::tempdir().unwrap();
        let (cfg, d) = (ConfigStore::open(dir.path()).unwrap(), Db::open(&dir.path().join("t.db")).unwrap());
        let store = Store::of(&cfg, &d);
        store.save("2026/12/26/a.wav", b"sound").unwrap();
        d.write(|tx| {
            let s = db::system_id(tx, "county", "County", SourceKind::Demo)?;
            for (ms, path) in [(4000, Some("2026/12/26/a.wav")), (31_000, Some("2026/12/26/a.wav")), (4000, None)] {
                tx.execute("INSERT INTO calls(system_id,tgid,started_at,received_at,duration_ms,kind,transcript,transcript_raw,audio_path,audio_mime) VALUES(?1,5,1,1,?2,'demo','Engine 5 to Mane Street','engine five to mane street',?3,'audio/wav')", params![s, ms, path])?;
            }
            Ok(())
        }).unwrap();
        assert_eq!(store.learn(&fix(1, "Engine 5 to Maine Street", false)).await.unwrap(), Fixed::Waiting);
        assert!(!store.is_learned(1).await.unwrap());
        assert_eq!(store.learn(&fix(1, "Engine 5 to Main Street", true)).await.unwrap(), Fixed::Learned);
        assert_eq!(store.learn(&fix(1, "nonsense", false)).await.unwrap(), Fixed::Settled);
        assert_eq!((store.learn(&fix(2, "x", true)).await.unwrap(), store.learn(&fix(3, "x", true)).await.unwrap(), store.learn(&fix(3, "x", false)).await.unwrap()), (Fixed::Saved, Fixed::Saved, Fixed::Full), "too long, and without a recording");
        assert!(store.learn(&fix(9, "x", true)).await.is_err());
        d.write(|tx| Ok(tx.execute("DELETE FROM calls", [])?)).unwrap();
        let kept: (String, String, Vec<u8>) = d.read(|c| Ok(c.query_row("SELECT heard,text,audio FROM training", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)).unwrap();
        assert_eq!(kept, ("engine five to mane street".into(), "Engine 5 to Main Street".into(), b"sound".to_vec()));
    }
}
