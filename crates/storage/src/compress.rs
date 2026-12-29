//! Makes recordings smaller: M4A for keeping, plain MP3 for Discord, which plays that everywhere.

use crate::gone::Gone;
use crate::keep::BUSY;
use crate::{Store, Trouble};
use anyhow::{Context, Result, anyhow, ensure};
use mp3lame_encoder::{Bitrate, Builder, FlushGap, Mode, MonoPcm, Quality, max_required_buffer_size};
use rusqlite::{OptionalExtension, params};
use sm_audio::Pcm;
use sm_core::now_ms;

const DAY_MS: i64 = 86_400_000;
/// Radio speech ends well below 4 kHz. This is also the lowest rate every phone plays.
const RATE: u32 = 16_000;
/// Marks what was made smaller, so it never happens twice.
const DONE: &str = "-small.m4a";
/// Between two calls put together.
const GAP_MS: usize = 350;
/// The old file stays this long, for a page that's playing it.
pub(crate) const GRACE_MS: i64 = 10 * 60_000;
const BATCH: i64 = 100;
const RATES: [(u32, Bitrate); 8] = [(16, Bitrate::Kbps16), (24, Bitrate::Kbps24), (32, Bitrate::Kbps32), (40, Bitrate::Kbps40), (48, Bitrate::Kbps48), (64, Bitrate::Kbps64), (80, Bitrate::Kbps80), (96, Bitrate::Kbps96)];

fn bitrate(kbps: u32) -> (u32, Bitrate) {
    RATES.into_iter().rev().find(|(k, _)| *k <= kbps).unwrap_or(RATES[0])
}

/// Plain MP3, constant bitrate. `kbps` is rounded down to one the format knows.
pub fn mp3(pcm: &Pcm, kbps: u32) -> Result<Vec<u8>> {
    let pcm = sm_audio::resample(pcm, RATE);
    let bad = |e: &dyn std::fmt::Display| anyhow!("MP3 encoder: {e}");
    let mut enc = Builder::new().context("MP3 encoder: out of memory")?
        .with_num_channels(1).map_err(|e| bad(&e))?.with_sample_rate(RATE).map_err(|e| bad(&e))?
        .with_mode(Mode::Mono).map_err(|e| bad(&e))?.with_brate(bitrate(kbps).1).map_err(|e| bad(&e))?
        .with_quality(Quality::NearBest).map_err(|e| bad(&e))?.with_to_write_vbr_tag(false).map_err(|e| bad(&e))?
        .build().map_err(|e| bad(&e))?;
    let mut out = Vec::with_capacity(max_required_buffer_size(pcm.samples.len()));
    let clipped: Vec<f32> = pcm.samples.iter().map(|s| s.clamp(-1.0, 1.0)).collect();
    enc.encode_to_vec(MonoPcm(&clipped), &mut out).map_err(|e| bad(&e))?;
    out.reserve(max_required_buffer_size(0));
    enc.flush_to_vec::<FlushGap>(&mut out).map_err(|e| bad(&e))?;
    Ok(out)
}

/// Recordings (name, data) one after another. None when none of them can be read.
pub fn together(parts: &[(String, bytes::Bytes)]) -> Option<Pcm> {
    let mut all = Pcm { rate: RATE, samples: vec![] };
    for (name, data) in parts {
        let Ok(pcm) = sm_audio::decode(data, name) else { continue };
        if !all.samples.is_empty() {
            all.samples.resize(all.samples.len() + RATE as usize * GAP_MS / 1000, 0.0);
        }
        all.samples.extend(sm_audio::resample(&pcm, RATE).samples);
    }
    (!all.samples.is_empty()).then_some(all)
}

/// The smaller version, checked by decoding it. None when it isn't worth it.
fn smaller(data: &[u8], mime: &str, kbps: u32) -> Result<Option<Vec<u8>>> {
    let pcm = sm_audio::decode(data, mime)?;
    let out = crate::m4a(&pcm, kbps)?;
    if out.len() * 10 >= data.len() * 9 {
        return Ok(None);
    }
    let back = sm_audio::decode(&out, "audio/mp4")?;
    // It is padded to whole frames, 64 ms each.
    let off = back.duration_ms() - pcm.duration_ms();
    ensure!((-40..=250).contains(&off), "the smaller recording is {off} ms longer than the original");
    Ok(Some(out))
}

struct Row {
    id: i64,
    path: String,
    mime: String,
    place: String,
}

impl Store {
    /// Works through everything that's old enough; returns how many were made smaller and the bytes saved.
    pub async fn compress(&self, now: i64) -> Result<(usize, i64)> {
        let s = self.settings();
        let all = s.audio_format != "original";
        if !all && s.compress_after_days == 0 {
            return Ok((0, 0));
        }
        let (before, kbps) = (if all { i64::MAX } else { now - i64::from(s.compress_after_days) * DAY_MS }, bitrate(s.compress_kbps).0);
        let (mut last, mut count, mut saved) = (0, 0, 0);
        loop {
            // Where originals are kept, starred ones stay as they were made. A length says what the result will take, without decoding.
            let rows: Vec<Row> = self.db.read_async(move |c| {
                Ok(c.prepare_cached(&format!("SELECT id,audio_path,COALESCE(audio_mime,''),audio_place FROM calls WHERE id>?1 AND started_at<?2 AND audio_path IS NOT NULL AND audio_place<>'borrowed' AND (?3 OR starred=0) AND NOT {BUSY}
                    AND audio_path NOT LIKE '%{DONE}' AND audio_path NOT LIKE '%-small.mp3' AND duration_ms>0 AND audio_bytes*9 > duration_ms*{kbps}/8*10+2000 ORDER BY id LIMIT {BATCH}"))?
                    .query_map(params![last, before, all], |r| Ok(Row { id: r.get(0)?, path: r.get(1)?, mime: r.get(2)?, place: r.get(3)? }))?.collect::<rusqlite::Result<_>>()?)
            }).await?;
            let Some(end) = rows.last() else { break };
            last = end.id;
            for row in rows {
                match self.compress_one(&row, kbps).await {
                    Ok(0) => {}
                    Ok(n) => {
                        count += 1;
                        saved += n;
                    }
                    // Everything after it would fail as well.
                    Err(e) if matches!(e.downcast_ref(), Some(Trouble::Away(_))) => return Err(e),
                    Err(e) => tracing::debug!("Call {} keeps its recording: {e:#}", row.id),
                }
            }
        }
        if count > 0 {
            tracing::info!("Made {count} recordings smaller, {} MB in all", saved >> 20);
        }
        Ok((count, saved))
    }

    /// Right after a call has been read, when everything is kept as M4A.
    pub async fn compress_call(&self, id: i64) -> Result<()> {
        let s = self.settings();
        if s.audio_format == "original" {
            return Ok(());
        }
        let row = self.db.read_async(move |c| {
            Ok(c.query_row(&format!("SELECT id,audio_path,COALESCE(audio_mime,''),audio_place FROM calls WHERE id=?1 AND audio_path IS NOT NULL AND audio_place<>'borrowed' AND NOT {BUSY} AND audio_path NOT LIKE '%{DONE}'"), [id],
                |r| Ok(Row { id: r.get(0)?, path: r.get(1)?, mime: r.get(2)?, place: r.get(3)? })).optional()?)
        }).await?;
        if let Some(row) = row {
            self.compress_one(&row, bitrate(s.compress_kbps).0).await?;
        }
        Ok(())
    }

    /// Bytes saved. The new file has another name, so at every moment the row names a whole recording.
    async fn compress_one(&self, row: &Row, kbps: u32) -> Result<i64> {
        let _one = self.work.lock().await;
        let old = self.read(&row.path, &row.place).await?;
        let (data, mime) = (old.clone(), row.mime.clone());
        let Some(new) = tokio::task::spawn_blocking(move || smaller(&data, &mime, kbps)).await?? else { return Ok(0) };
        let stem = row.path.rsplit_once('.').map_or(&*row.path, |(s, _)| s);
        let path = format!("{stem}{DONE}");
        // Both are on the list before anything changes: whichever the row doesn't name in the end is deleted.
        let after = now_ms() + GRACE_MS;
        self.gone.add([(&path, "both"), (&row.path, row.place.as_str())].map(|(p, place)| Gone { after, ..Gone::now(p, place) }).into())?;
        let bytes = new.len() as i64;
        // From here on it goes the way of a new recording.
        let place = self.save(&path, &new)?;
        let (id, was) = (row.id, row.path.clone());
        let switched = self.db.write_async(move |tx| {
            Ok(tx.execute(&format!("UPDATE calls SET audio_path=?1,audio_mime='audio/mp4',audio_bytes=?2,audio_place=?3 WHERE id=?4 AND audio_path=?5 AND NOT {BUSY}"), params![path, bytes, place, id, was])?)
        }).await?;
        Ok(if switched > 0 { old.len() as i64 - bytes } else { 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_plain_mpeg_2_frames_of_the_right_length() {
        let pcm = Pcm { rate: 8000, samples: (0..40_000).map(|i| (i as f32 * 0.4).sin() * 0.5).collect() };
        let out = mp3(&pcm, 24).unwrap();
        // Sync, MPEG-2, layer III, no CRC; then 24 kbit/s at 16 kHz.
        assert_eq!((out[0], out[1], out[2] & 0xFC, out[3] >> 6), (0xFF, 0xF3, 0x38, 3));
        assert!((14_500..16_500).contains(&out.len()), "{}", out.len());
        let back = sm_audio::decode(&out, "audio/mpeg").unwrap();
        assert!((back.duration_ms() - 5000).abs() < 250 && sm_audio::has_signal(&back));
        assert!(smaller(&out, "audio/mpeg", 24).unwrap().is_none(), "no gain, no change");
        assert_eq!((bitrate(5).0, bitrate(30).0, bitrate(900).0), (16, 24, 96));
    }

    #[test]
    fn several_recordings_become_one() {
        let one = |ms: usize| ("a.wav".to_string(), bytes::Bytes::from(sm_audio::to_wav(&Pcm { rate: 8000, samples: (0..ms * 8).map(|n| (n as f32 * 0.3).sin() * 0.3).collect() })));
        let bad = ("broken.wav".to_string(), bytes::Bytes::from_static(b"no"));
        let all = together(&[one(1000), bad.clone(), one(2000)]).unwrap();
        assert!((3345..=3355).contains(&all.duration_ms()), "a short pause between them: {}", all.duration_ms());
        assert!(together(&[bad]).is_none() && together(&[]).is_none());
    }

    /// SM_SAMPLES=<folder with recordings> SM_OUT=<empty folder> cargo test --release -p sm-storage --lib -- --ignored --nocapture
    #[test]
    #[ignore = "needs recordings"]
    fn measures_real_recordings() {
        let folder = |n: &str| std::path::PathBuf::from(std::env::var(n).expect(n));
        let kbps = std::env::var("SM_KBPS").ok().and_then(|k| k.parse().ok()).unwrap_or(24);
        let (mut before, mut after, mut ms, start) = (0, 0, 0, std::time::Instant::now());
        for f in std::fs::read_dir(folder("SM_SAMPLES")).unwrap().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|e| e != "json")) {
            let data = std::fs::read(&f).unwrap();
            let name = f.file_name().unwrap().to_str().unwrap();
            let pcm = sm_audio::decode(&data, name).unwrap();
            let kept = smaller(&data, name, kbps).unwrap();
            println!("{name}: {} -> {:?} bytes", data.len(), kept.as_ref().map(Vec::len));
            std::fs::write(folder("SM_OUT").join(f.with_extension("m4a").file_name().unwrap()), crate::m4a(&pcm, kbps).unwrap()).unwrap();
            (before, after, ms) = (before + data.len(), after + kept.map_or(data.len(), |k| k.len()), ms + pcm.duration_ms());
        }
        println!("{before} -> {after} bytes, {} s of audio in {} ms", ms / 1000, start.elapsed().as_millis());
    }
}
