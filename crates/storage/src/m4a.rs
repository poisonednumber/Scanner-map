//! Writes .m4a: AAC speech in an MP4 file that iPhones and browsers start playing at once.

use anyhow::{Result, anyhow, ensure};
use fdk_aac::enc::{AudioObjectType, BitRate, ChannelMode, Encoder, EncoderParams, Transport};
use sm_audio::Pcm;

/// Radio speech ends well below 4 kHz. This is also the lowest rate every phone plays.
const RATE: u32 = 16_000;
const FRAME: usize = 1024;
/// The encoder's largest possible frame for one channel.
const MOST: usize = 768;

/// `kbps`: 16 to 64 make sense for one voice.
pub fn m4a(pcm: &Pcm, kbps: u32) -> Result<Vec<u8>> {
    let pcm = sm_audio::resample(pcm, RATE);
    ensure!(!pcm.samples.is_empty(), "there's no sound in it");
    let bad = |e| anyhow!("AAC encoder: {e}");
    let enc = Encoder::new(EncoderParams { bit_rate: BitRate::Cbr(kbps.clamp(16, 64) * 1000), sample_rate: RATE, transport: Transport::Raw, channels: ChannelMode::Mono, audio_object_type: AudioObjectType::Mpeg4LowComplexity }).map_err(bad)?;
    let info = enc.info().map_err(bad)?;
    ensure!(info.frameLength as usize == FRAME, "AAC encoder: unexpected frame length {}", info.frameLength);
    let config = info.confBuf[..info.confSize as usize].to_vec();
    // What comes out lags behind: whole frames of silence are left away, the player skips the rest.
    let delay = info.nDelay as usize;
    let (skip, lead) = (delay / FRAME, delay % FRAME);
    let (skip, lead) = if lead == 0 && skip > 0 { (skip - 1, FRAME) } else { (skip, lead) };

    let mut samples: Vec<i16> = pcm.samples.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let length = samples.len();
    samples.resize((length + delay).div_ceil(FRAME) * FRAME, 0);
    let mut frames: Vec<Vec<u8>> = Vec::with_capacity(samples.len() / FRAME);
    let mut out = [0u8; MOST * 2];
    for block in samples.chunks(FRAME) {
        let mut rest = block;
        while !rest.is_empty() {
            let r = enc.encode(rest, &mut out).map_err(bad)?;
            if r.output_size > 0 {
                frames.push(out[..r.output_size].to_vec());
            }
            ensure!(r.input_consumed > 0, "AAC encoder: it stopped taking sound");
            rest = &rest[r.input_consumed.min(rest.len())..];
        }
    }
    ensure!(frames.len() > skip, "AAC encoder: nothing came out");
    Ok(pack(&frames[skip..], &config, length as u32, lead as u32, kbps * 1000))
}

fn boxed(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut b = Vec::with_capacity(size);
    b.extend((size as u32).to_be_bytes());
    b.extend(kind);
    parts.iter().for_each(|p| b.extend(*p));
    b
}
fn numbers(n: &[u32]) -> Vec<u8> {
    n.iter().flat_map(|n| n.to_be_bytes()).collect()
}
/// A descriptor of the MPEG-4 systems standard; all of ours are short.
fn descriptor(tag: u8, body: &[u8]) -> Vec<u8> {
    [&[tag, body.len() as u8], body].concat()
}

/// The index goes first, so playing starts before the whole file has arrived.
fn pack(frames: &[Vec<u8>], config: &[u8], length: u32, lead: u32, bits: u32) -> Vec<u8> {
    const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    let count = frames.len() as u32;
    let total = count * FRAME as u32;
    let sound = length.min(total.saturating_sub(lead));
    let ftyp = boxed(b"ftyp", &[b"M4A ", &numbers(&[0]), b"M4A mp42isom"]);

    let decoder = [&[0x40, 0x15, 0, (MOST >> 8) as u8, MOST as u8][..], &numbers(&[bits, bits]), &descriptor(5, config)].concat();
    let esds = boxed(b"esds", &[&[0; 4], &descriptor(3, &[&[0, 1, 0][..], &descriptor(4, &decoder), &descriptor(6, &[2])].concat())]);
    // Reserved, data reference 1, reserved, one channel, 16 bits, reserved, rate.
    let mp4a = boxed(b"mp4a", &[&numbers(&[0, 1, 0, 0, 0x0001_0010, 0, RATE << 16]), &esds]);
    let stsd = boxed(b"stsd", &[&numbers(&[0, 1]), &mp4a]);
    let stts = boxed(b"stts", &[&numbers(&[0, 1, count, FRAME as u32])]);
    let stsc = boxed(b"stsc", &[&numbers(&[0, 1, 1, count, 1])]);
    let stsz = boxed(b"stsz", &[&numbers(&[0, 0, count]), &numbers(&frames.iter().map(|f| f.len() as u32).collect::<Vec<_>>())]);
    let dinf = boxed(b"dinf", &[&boxed(b"dref", &[&numbers(&[0, 1]), &boxed(b"url ", &[&numbers(&[1])])])]);

    let index = |start: u32| {
        let stbl = boxed(b"stbl", &[&stsd, &stts, &stsc, &stsz, &boxed(b"stco", &[&numbers(&[0, 1, start])])]);
        let minf = boxed(b"minf", &[&boxed(b"smhd", &[&numbers(&[0, 0])]), &dinf, &stbl]);
        let hdlr = boxed(b"hdlr", &[&numbers(&[0, 0]), b"soun", &numbers(&[0, 0, 0]), b"\0"]);
        // 0x55C4: no language given.
        let mdia = boxed(b"mdia", &[&boxed(b"mdhd", &[&numbers(&[0, 0, 0, RATE, total, 0x55C4_0000])]), &hdlr, &minf]);
        let edts = boxed(b"edts", &[&boxed(b"elst", &[&numbers(&[0, 1, sound, lead, 0x10000])])]);
        let tkhd = boxed(b"tkhd", &[&numbers(&[7, 0, 0, 1, 0, sound, 0, 0, 0, 0x0100_0000]), &numbers(&MATRIX), &numbers(&[0, 0])]);
        let mvhd = boxed(b"mvhd", &[&numbers(&[0, 0, 0, RATE, sound, 0x10000, 0x0100_0000, 0, 0]), &numbers(&MATRIX), &numbers(&[0, 0, 0, 0, 0, 0, 2])]);
        boxed(b"moov", &[&mvhd, &boxed(b"trak", &[&tkhd, &edts, &mdia])])
    };
    // Its size doesn't depend on the number in it.
    let start = ftyp.len() + index(0).len() + 8;
    let data: Vec<&[u8]> = frames.iter().map(Vec::as_slice).collect();
    [ftyp, index(start as u32), boxed(b"mdat", &data)].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_read_back_with_the_right_length_and_sound() {
        // A second of silence, then a tone: a shift in time would show.
        let tone = |i: i32| if i < 8000 { 0.0 } else { (i as f32 * 0.4).sin() * 0.5 };
        let pcm = Pcm { rate: 8000, samples: (0..40_000).map(tone).collect() };
        let out = m4a(&pcm, 24).unwrap();
        assert!(&out[4..12] == b"ftypM4A " && (14_000..17_500).contains(&out.len()), "{}", out.len());
        let back = sm_audio::decode(&out, "audio/mp4").unwrap();
        assert!((back.duration_ms() - 5000).abs() < 200 && sm_audio::has_signal(&back), "{}", back.duration_ms());
        let starts = back.samples.iter().position(|s| s.abs() > 0.2).unwrap() as i64 * 1000 / i64::from(back.rate);
        assert!((950..1100).contains(&starts), "{starts}");
        assert!(m4a(&Pcm { rate: 8000, samples: vec![] }, 24).is_err());
        assert!(m4a(&Pcm { rate: 8000, samples: vec![0.1; 40] }, 24).is_ok(), "a click");
    }
}
