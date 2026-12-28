//! The sound itself: joins a voice channel and plays one recording after another.
//! Behind a trait, so everything around it can be tested without Discord.

use anyhow::{Context, Result};
use async_trait::async_trait;
use sm_audio::Pcm;
use songbird::driver::Driver;
use songbird::events::{Event, EventContext, EventHandler, TrackEvent};
use songbird::input::{Input, RawAdapter};
use songbird::{Config, ConnectionInfo, tracks::TrackHandle};
use std::io::Cursor;
use std::num::NonZeroU64;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc;

pub const RATE: u32 = 48_000;
const JOIN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub guild: String,
    pub channel: String,
    pub me: String,
    pub session: String,
    pub endpoint: String,
    pub token: String,
}

#[async_trait]
pub trait Voice: Send + Sync {
    /// Also used to move, and when Discord changes the voice server.
    async fn join(&self, place: Place) -> Result<()>;
    /// Returns when it's played. Dropping the future stops the sound.
    async fn play(&self, pcm: Pcm) -> Result<()>;
    async fn leave(&self);
}

/// Speaks Discord's voice protocol, end-to-end encryption (DAVE) included.
#[derive(Default)]
pub struct Radio(Mutex<Option<Driver>>);

impl Radio {
    fn driver(&self) -> std::sync::MutexGuard<'_, Option<Driver>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn id(s: &str) -> Result<NonZeroU64> {
    s.parse().with_context(|| format!("{s:?} isn't an id"))
}
fn input(pcm: &Pcm) -> Input {
    RawAdapter::new(Cursor::new(bytes(pcm)), pcm.rate, 1).into()
}
fn bytes(pcm: &Pcm) -> Vec<u8> {
    pcm.samples.iter().flat_map(|s| s.clamp(-1.0, 1.0).to_le_bytes()).collect()
}

#[async_trait]
impl Voice for Radio {
    async fn join(&self, p: Place) -> Result<()> {
        let info = ConnectionInfo { channel_id: id(&p.channel)?.into(), endpoint: p.endpoint, guild_id: id(&p.guild)?.into(), session_id: p.session, token: p.token, user_id: id(&p.me)?.into() };
        let joining = self.driver().get_or_insert_with(|| Driver::new(Config::default())).connect(info);
        tokio::time::timeout(JOIN, joining).await.context("Discord's voice server doesn't answer. Voice needs outgoing UDP; check the firewall")?.context("Discord's voice server refused the connection")
    }

    async fn play(&self, pcm: Pcm) -> Result<()> {
        let sound = input(&pcm);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let track = self.driver().as_mut().context("not in a voice channel")?.play_input(sound);
        let _stop = StopLater(track.clone());
        for e in [TrackEvent::End, TrackEvent::Error] {
            track.add_event(Event::Track(e), Told(e == TrackEvent::End, tx.clone())).context("the sound couldn't start")?;
        }
        let limit = Duration::from_millis(pcm.duration_ms().max(0) as u64) + Duration::from_secs(10);
        let fine = tokio::time::timeout(limit, rx.recv()).await.context("the sound got stuck")?.unwrap_or(false);
        anyhow::ensure!(fine, "the sound couldn't be played");
        Ok(())
    }

    async fn leave(&self) {
        if let Some(mut d) = self.driver().take() {
            d.leave();
        }
    }
}

struct StopLater(TrackHandle);
impl Drop for StopLater {
    fn drop(&mut self) {
        // Already over is fine.
        let _ = self.0.stop();
    }
}
struct Told(bool, mpsc::UnboundedSender<bool>);
#[async_trait]
impl EventHandler for Told {
    async fn act(&self, _: &EventContext<'_>) -> Option<Event> {
        let _ = self.1.send(self.0);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The part of the way to Discord's ears that can be walked alone: the player understands our sound.
    #[tokio::test]
    async fn the_player_reads_our_sound() {
        use songbird::input::codecs::{get_codec_registry, get_probe};
        let pcm = Pcm { rate: RATE, samples: vec![0.25; RATE as usize] };
        let Ok(mut ready) = input(&pcm).make_playable_async(get_codec_registry(), get_probe()).await else { panic!("not playable") };
        let parsed = ready.parsed_mut().unwrap();
        let mut frames = 0;
        while let Ok(p) = parsed.format.next_packet() {
            frames += parsed.decoder.decode(&p).unwrap().frames();
        }
        assert_eq!(frames, RATE as usize);
    }

    #[tokio::test]
    async fn without_a_channel_it_says_so_and_bad_ids_are_refused() {
        let r = Radio::default();
        assert!(r.play(Pcm { rate: RATE, samples: vec![0.0; 480] }).await.unwrap_err().to_string().contains("not in a voice channel"));
        assert!(id("0").is_err() && id("x").is_err() && id("123456").is_ok());
        assert_eq!(bytes(&Pcm { rate: RATE, samples: vec![2.0] }), 1.0f32.to_le_bytes());
    }
}
