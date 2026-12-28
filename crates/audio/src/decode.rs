//! Any audio file a recorder sends, to mono samples.

use crate::Pcm;
use anyhow::{Context, Result, bail, ensure};
use std::io::Cursor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Longer recordings are cut: a stuck transmitter shouldn't fill the memory.
const MAX_SECONDS: usize = 1800;
const MAX_CHANNELS: usize = 8;

/// `mime_or_name` is a hint ("audio/mp4", "call.mp3"); the content decides.
pub fn decode(bytes: &[u8], mime_or_name: &str) -> Result<Pcm> {
    ensure!(bytes.len() > 44, "the audio file is empty");
    // Decoders are fed whatever arrives over the network, so a panic in one is
    // treated as an unreadable file instead of taking the pipeline down.
    std::panic::catch_unwind(|| decode_inner(bytes, mime_or_name)).unwrap_or_else(|_| bail!("the audio file is damaged"))
}

fn extension(mime_or_name: &str) -> Option<&'static str> {
    let s = mime_or_name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if has(&["m4a", "mp4", "aac"]) {
        Some("m4a")
    } else if has(&["mp3", "mpeg"]) {
        Some("mp3")
    } else if has(&["wav"]) {
        Some("wav")
    } else if has(&["ogg"]) {
        Some("ogg")
    } else {
        None
    }
}

fn decode_inner(bytes: &[u8], mime_or_name: &str) -> Result<Pcm> {
    let mut hint = Hint::new();
    if let Some(ext) = extension(mime_or_name) {
        hint.with_extension(ext);
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes.to_vec())), Default::default());
    let options = FormatOptions { enable_gapless: true, ..Default::default() };
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &options, &MetadataOptions::default())
        .context("this isn't an audio format Scanner Map can read (WAV, MP3, M4A, OGG or FLAC)")?;
    let mut format = probed.format;
    let track = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL).context("no audio in the file")?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default()).context("this audio codec isn't supported")?;

    let mut pcm = Pcm::default();
    loop {
        let packet = match format.next_packet() {
            Ok(p) if p.track_id() == id => p,
            Ok(_) => continue,
            // Includes the normal end of file. A cut-off file keeps what was read.
            Err(_) => break,
        };
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        ensure!((1..=MAX_CHANNELS).contains(&channels) && (2000..=384_000).contains(&spec.rate), "the audio file is damaged");
        if pcm.rate == 0 {
            pcm.rate = spec.rate;
        } else if pcm.rate != spec.rate {
            break;
        }
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        let mix = 1.0 / channels as f32;
        pcm.samples.extend(buffer.samples().chunks_exact(channels).map(|f| {
            let s = f.iter().sum::<f32>() * mix;
            if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 }
        }));
        if pcm.samples.len() >= MAX_SECONDS * pcm.rate as usize {
            pcm.samples.truncate(MAX_SECONDS * pcm.rate as usize);
            break;
        }
    }
    ensure!(!pcm.samples.is_empty(), "no audio could be read from the file");
    Ok(pcm)
}

/// 16-bit mono WAV.
pub fn to_wav(pcm: &Pcm) -> Vec<u8> {
    let data = (pcm.samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&pcm.rate.to_le_bytes());
    out.extend_from_slice(&(pcm.rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in &pcm.samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_round_trip() {
        let pcm = Pcm { rate: 8000, samples: (0..8000).map(|i| (i as f32 * 0.3).sin() * 0.5).collect() };
        let back = decode(&to_wav(&pcm), "x.wav").unwrap();
        assert_eq!((back.rate, back.samples.len()), (8000, 8000));
        assert!(back.samples.iter().zip(&pcm.samples).all(|(a, b)| (a - b).abs() < 0.001));
    }

    #[test]
    fn junk_is_an_error_not_a_crash() {
        let mut seed = 1u32;
        for len in [0, 10, 45, 500, 20_000] {
            for header in [&b""[..], b"RIFF\xff\xff\xff\xffWAVEfmt \x10\0\0\0\x01\0\0\0\0\0\0\0", b"\0\0\0\x20ftypM4A ", b"OggS", b"ID3\x04", b"\xff\xfb\x90\x64"] {
                let mut bytes = header.to_vec();
                bytes.extend((0..len).map(|_| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 24) as u8 }));
                let _ = decode(&bytes, "a.mp3");
            }
        }
        let whole = to_wav(&Pcm { rate: 8000, samples: vec![0.1; 8000] });
        assert!(decode(&whole[..4000], "a.wav").is_ok(), "a cut-off file keeps what it has");
    }
}
