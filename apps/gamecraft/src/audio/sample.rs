//! Sound samples: the decoded PCM of a WAV or an OGG Vorbis file a pack gives, and the ones
//! the window makes itself when a pack gives none (`docs/design/sound.md`, *The samples a pack
//! gives*). Decoding is pure Rust on every target: nothing here needs a device.

use std::io::Cursor;

/// Most channels a file may have; the first two are kept (a mono sample plays on both).
const MAX_CHANNELS: u16 = 8;
/// Sample rates a file may have, hertz.
const RATE_HZ_RANGE: (u32, u32) = (1, 384_000);
/// Most seconds of one sample: a longer file is cut there (a shot is a second or two).
pub const MAX_SECONDS: f64 = 10.0;
/// Blocks a second of a sample's loudness envelope ([`Sample::envelope`]): 20 ms each.
pub const ENVELOPE_BLOCKS_PER_S: f64 = 50.0;
/// Most a block of the envelope lies under the loudest one, decibels.
pub const ENVELOPE_FLOOR_DB: f32 = -60.0;

/// A decoded sample: one or two channels of `f32` samples in -1 to 1, at `rate_hz`, with
/// its loudness envelope for the HDR window (`hdr.rs`).
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// What it is named by (a pack's path, or `synth:blast`): for the console and the tests.
    pub name: String,
    /// Frames a second.
    pub rate_hz: u32,
    /// The channels, each as long as the sample.
    pub channels: Vec<Vec<f32>>,
    /// The loudness of each block of 20 ms, in decibels under the sample's loudest block
    /// (at most [`ENVELOPE_FLOOR_DB`]): what a voice still sounding holds of the HDR window.
    pub envelope: Vec<f32>,
}

impl Sample {
    /// Frames in the sample (the length of a channel).
    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, |channel| channel.len())
    }

    /// How loud the sample is `at_s` seconds in, in decibels under its loudest moment
    /// ([`Sample::envelope`]); [`ENVELOPE_FLOOR_DB`] before it starts and after it ends.
    pub fn level_db_at(&self, at_s: f64) -> f64 {
        if !(at_s.is_finite() && at_s >= 0.0) {
            return f64::from(ENVELOPE_FLOOR_DB);
        }
        let block = (at_s * ENVELOPE_BLOCKS_PER_S) as usize;
        self.envelope
            .get(block)
            .map_or(f64::from(ENVELOPE_FLOOR_DB), |db| f64::from(*db))
    }

    /// How long it is, seconds.
    pub fn duration_s(&self) -> f64 {
        if self.rate_hz == 0 {
            return 0.0;
        }
        self.frames() as f64 / f64::from(self.rate_hz)
    }

    /// A mono sample of `rate_hz` hertz from `data`, named `name`.
    pub fn mono(name: &str, rate_hz: u32, data: Vec<f32>) -> Sample {
        Sample {
            name: name.to_owned(),
            rate_hz,
            envelope: envelope(&[&data], rate_hz),
            channels: vec![data],
        }
    }

    /// The sample `index` frames in, on the left and the right; silence past the end. A
    /// mono sample is the same on both; a stereo one its two channels.
    pub fn at(&self, index: usize) -> (f32, f32) {
        match self.channels.as_slice() {
            [one] => {
                let v = one.get(index).copied().unwrap_or(0.0);
                (v, v)
            }
            [left, right, ..] => (
                left.get(index).copied().unwrap_or(0.0),
                right.get(index).copied().unwrap_or(0.0),
            ),
            [] => (0.0, 0.0),
        }
    }
}

/// Decodes the sample file `name` (its last bytes say which: `.wav` or `.ogg`) from `bytes`.
/// The error says what is wrong with the file, naming it. A WAV may be PCM of 8, 16, 24 or
/// 32 bits or IEEE floats of 32 or 64 bits, of up to [`MAX_CHANNELS`] channels; an OGG must
/// carry Vorbis. The first two channels are kept and everything becomes `f32` in -1 to 1.
pub fn decode(name: &str, bytes: &[u8]) -> Result<Sample, String> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".ogg") {
        return ogg_vorbis(name, bytes);
    }
    if lower.ends_with(".wav") {
        return wav(name, bytes);
    }
    let head = bytes.get(..4).unwrap_or_default();
    if head == b"RIFF" {
        return wav(name, bytes);
    }
    if head == b"OggS" {
        return ogg_vorbis(name, bytes);
    }
    Err(format!(
        "{name} is not a sound sample: give a .wav or an .ogg (Vorbis) file"
    ))
}

/// Frames of at most [`MAX_SECONDS`] at `rate_hz`.
fn max_frames(rate_hz: u32) -> usize {
    (MAX_SECONDS * f64::from(rate_hz.max(1))) as usize
}

/// Reads little-endian numbers at an offset without panicking.
struct At<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> At<'a> {
    fn u8(&mut self) -> Option<u8> {
        let v = self.bytes.get(self.at).copied();
        self.at = self.at.saturating_add(1);
        v
    }

    fn u16(&mut self) -> Option<u16> {
        let v = self
            .bytes
            .get(self.at..self.at.saturating_add(2))
            .and_then(|b| b.try_into().ok())
            .map(u16::from_le_bytes);
        self.at = self.at.saturating_add(2);
        v
    }

    fn u32(&mut self) -> Option<u32> {
        let v = self
            .bytes
            .get(self.at..self.at.saturating_add(4))
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes);
        self.at = self.at.saturating_add(4);
        v
    }

    /// `len` bytes here, then on.
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let v = self.bytes.get(self.at..end);
        self.at = end;
        v
    }
}

/// A WAV file's layout: a RIFF chunk holding a `fmt ` chunk and a `data` chunk, read once
/// so that a sound sample decodes from it at once and a music track ([`super::stream`])
/// reads its frames as it plays.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WavPcm {
    /// The format tag (1: PCM, 3: IEEE floats).
    tag: u16,
    /// Bits a sample.
    bits: u16,
    /// Channels a frame.
    pub(crate) channels: u16,
    /// Frames a second.
    pub rate_hz: u32,
    /// Bytes a sample takes.
    width: usize,
    /// The data chunk.
    data: Vec<u8>,
}

impl WavPcm {
    /// Reads the header of the WAV file `name`; the error says what is wrong, naming it.
    pub(crate) fn parse(name: &str, bytes: &[u8]) -> Result<WavPcm, String> {
        let wrong = |why: &str| format!("{name} is not a WAV file: {why}");
        let mut at = At { bytes, at: 0 };
        if at.take(4) != Some(b"RIFF") {
            return Err(wrong("it does not start with RIFF"));
        }
        if at.u32().is_none() {
            return Err(wrong("it ends before its size"));
        }
        if at.take(4) != Some(b"WAVE") {
            return Err(wrong("it is not a WAVE"));
        }
        let mut format: Option<(u16, u16, u32, u16)> = None;
        let mut data: Option<&[u8]> = None;
        // Most chunks a file may have before the two are found.
        for _ in 0..64 {
            let Some(id) = at.take(4) else { break };
            let Some(size) = at.u32() else { break };
            let len = size as usize;
            if id == b"fmt " {
                let mut f = At {
                    bytes: at
                        .take(len)
                        .ok_or_else(|| wrong("its fmt chunk is cut short"))?,
                    at: 0,
                };
                let mut tag = f.u16().ok_or_else(|| wrong("its fmt chunk is too short"))?;
                let channels = f.u16().unwrap_or(0);
                let rate = f.u32().unwrap_or(0);
                let _byte_rate = f.u32();
                let _block_align = f.u16();
                let bits = f.u16().unwrap_or(0);
                if tag == 0xFFFE {
                    // Extensible: the sub-format's tag is the first two bytes of its GUID, 24
                    // bytes into the chunk.
                    let mut g = At {
                        bytes: f.bytes,
                        at: 24,
                    };
                    tag = g.u16().unwrap_or(0);
                }
                format = Some((tag, channels, rate, bits));
            } else if id == b"data" {
                data = Some(
                    at.take(len)
                        .ok_or_else(|| wrong("its data chunk is cut short"))?,
                );
            } else if at.take(len).is_none() {
                break;
            }
            // Chunks are padded to an even size.
            if size % 2 == 1 {
                at.take(1);
            }
            if format.is_some() && data.is_some() {
                break;
            }
        }
        let (tag, channels, rate, bits) = format.ok_or_else(|| wrong("it has no fmt chunk"))?;
        let data = data.ok_or_else(|| wrong("it has no data chunk"))?;
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(wrong(&format!("it has {channels} channels")));
        }
        if !(RATE_HZ_RANGE.0..=RATE_HZ_RANGE.1).contains(&rate) {
            return Err(wrong(&format!("its sample rate is {rate} hertz")));
        }
        let width = match (tag, bits) {
            (1, 8) => 1,
            (1, 16) => 2,
            (1, 24) => 3,
            (1, 32) | (3, 32) => 4,
            (3, 64) => 8,
            _ => {
                return Err(wrong(&format!(
                    "it is format {tag} of {bits} bits, which is not read"
                )));
            }
        };
        Ok(WavPcm {
            tag,
            bits,
            channels,
            rate_hz: rate,
            width,
            data: data.to_vec(),
        })
    }

    /// Frames in the file, whole ones.
    pub(crate) fn frames(&self) -> usize {
        self.data.len() / usize::from(self.channels).max(1) / self.width
    }

    /// The frame `index` as its first two channels in -1 to 1; silence past the end.
    pub(crate) fn frame(&self, index: usize) -> (f32, f32) {
        let at = |channel: usize| -> f32 {
            let i = (index * usize::from(self.channels) + channel) * self.width;
            let b = self.data.get(i..i + self.width).unwrap_or_default();
            let mut r = At { bytes: b, at: 0 };
            match (self.tag, self.bits) {
                (1, 8) => f32::from(r.u8().unwrap_or(128)) / 128.0 - 1.0,
                (1, 16) => f32::from(r.u16().unwrap_or(0) as i16) / 32768.0,
                (1, 24) => {
                    let v = (r.u8().unwrap_or(0) as u32)
                        | ((r.u8().unwrap_or(0) as u32) << 8)
                        | ((r.u8().unwrap_or(0) as u32) << 16);
                    let signed = if v & 0x800_000 == 0 {
                        v as i32
                    } else {
                        (v as i32) - (1 << 24)
                    };
                    signed as f32 / 8_388_608.0
                }
                (1, 32) => (r.u32().unwrap_or(0) as i32) as f32 / 2_147_483_648.0,
                (3, 32) => f32::from_bits(r.u32().unwrap_or(0)),
                (3, 64) => f64::from_bits(
                    (r.u32().unwrap_or(0) as u64) | ((r.u32().unwrap_or(0) as u64) << 32),
                ) as f32,
                _ => 0.0,
            }
        };
        match self.channels {
            1 => {
                let v = at(0).clamp(-1.0, 1.0);
                (v, v)
            }
            _ => (at(0).clamp(-1.0, 1.0), at(1).clamp(-1.0, 1.0)),
        }
    }
}

/// A WAV file as a sound sample: at most [`MAX_SECONDS`].
fn wav(name: &str, bytes: &[u8]) -> Result<Sample, String> {
    let pcm = WavPcm::parse(name, bytes)?;
    let frames = pcm.frames().min(max_frames(pcm.rate_hz));
    let mut kept: Vec<Vec<f32>> = (0..pcm.channels.min(2))
        .map(|_| Vec::with_capacity(frames))
        .collect();
    for frame in 0..frames {
        let (l, r) = pcm.frame(frame);
        for (channel, out) in kept.iter_mut().enumerate() {
            out.push(if channel == 0 { l } else { r });
        }
    }
    let envelope = envelope(
        &kept.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        pcm.rate_hz,
    );
    Ok(Sample {
        name: name.to_owned(),
        rate_hz: pcm.rate_hz,
        channels: kept,
        envelope,
    })
}

/// The loudness envelope of `channels` at `rate_hz`: per block of 20 ms the peak of the
/// channels, as decibels under the loudest block, at most [`ENVELOPE_FLOOR_DB`] under it.
/// A silent sample has every block at the floor.
fn envelope(channels: &[&[f32]], rate_hz: u32) -> Vec<f32> {
    let block = ((f64::from(rate_hz.max(1)) / ENVELOPE_BLOCKS_PER_S) as usize).max(1);
    let frames = channels.first().map_or(0, |c| c.len());
    let blocks = frames.div_ceil(block);
    let mut peaks: Vec<f32> = Vec::with_capacity(blocks);
    for b in 0..blocks {
        let (from, to) = (b * block, ((b + 1) * block).min(frames));
        let mut peak = 0.0f32;
        for channel in channels {
            for v in channel.get(from..to).unwrap_or_default() {
                peak = peak.max(v.abs());
            }
        }
        peaks.push(peak);
    }
    let loudest = peaks.iter().fold(0.0f32, |m, v| m.max(*v));
    peaks
        .into_iter()
        .map(|peak| {
            if peak <= 1e-6 || loudest <= 1e-6 {
                ENVELOPE_FLOOR_DB
            } else {
                (20.0 * (peak / loudest).log10()).max(ENVELOPE_FLOOR_DB)
            }
        })
        .collect()
}

/// Opens the OGG Vorbis file `name` for reading packet by packet: its reader, its rate and
/// its channels; the error says what is wrong, naming it. A sound sample reads it to its end
/// ([`ogg_vorbis`]); a music track as it plays ([`super::stream`]).
pub(crate) fn vorbis_open(name: &str, bytes: Vec<u8>) -> Result<(Vorbis, u32, u8), String> {
    let decoder = lewton::inside_ogg::OggStreamReader::new(Cursor::new(bytes))
        .map_err(|e| format!("{name} is not an OGG Vorbis file: {e:?}"))?;
    let (rate, channels) = (
        decoder.ident_hdr.audio_sample_rate,
        decoder.ident_hdr.audio_channels,
    );
    if channels == 0 || channels > MAX_CHANNELS as u8 {
        return Err(format!("{name} has {channels} channels"));
    }
    if !(RATE_HZ_RANGE.0..=RATE_HZ_RANGE.1).contains(&rate) {
        return Err(format!("{name} has a sample rate of {rate} hertz"));
    }
    Ok((decoder, rate, channels))
}

/// An OGG Vorbis file read packet by packet.
pub(crate) type Vorbis = lewton::inside_ogg::OggStreamReader<Cursor<Vec<u8>>>;

/// An OGG Vorbis file as a sound sample: at most [`MAX_SECONDS`].
fn ogg_vorbis(name: &str, bytes: &[u8]) -> Result<Sample, String> {
    let (mut decoder, rate, channels) = vorbis_open(name, bytes.to_vec())?;
    let keep = usize::from(channels.min(2));
    let mut kept: Vec<Vec<i16>> = (0..keep).map(|_| Vec::new()).collect();
    let mut next_packet = || {
        decoder
            .read_dec_packet()
            .map_err(|e| format!("{name} cannot be decoded: {e:?}"))
    };
    while let Some(packets) = next_packet()? {
        for (channel, data) in packets.into_iter().enumerate().take(keep) {
            if let Some(out) = kept.get_mut(channel) {
                out.extend(data);
            }
        }
        if kept.first().is_some_and(|c| c.len() >= max_frames(rate)) {
            break;
        }
    }
    let kept: Vec<Vec<f32>> = kept
        .into_iter()
        .map(|c| c.into_iter().map(|s| f32::from(s) / 32768.0).collect())
        .collect();
    let envelope = envelope(&kept.iter().map(Vec::as_slice).collect::<Vec<_>>(), rate);
    Ok(Sample {
        name: name.to_owned(),
        rate_hz: rate,
        channels: kept,
        envelope,
    })
}

/// A WAV file of 16-bit stereo `frames` at `rate`, for the tests of the samples a pack gives.
#[cfg(test)]
pub(crate) fn test_wav(rate: u32, frames: &[(f64, f64)]) -> Vec<u8> {
    let mut data = Vec::new();
    for (l, r) in frames {
        data.extend_from_slice(&((l * 32767.0) as i16).to_le_bytes());
        data.extend_from_slice(&((r * 32767.0) as i16).to_le_bytes());
    }
    let block_align = 4u16;
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&2u16.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    fmt.extend_from_slice(&block_align.to_le_bytes());
    fmt.extend_from_slice(&16u16.to_le_bytes());
    let mut out = b"RIFF".to_vec();
    let size = 4 + 8 + fmt.len() + 8 + data.len();
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A WAV of `bits` bits, PCM (tag 1) or floats (tag 3), from `frames` of (left, right).
    fn wav_bytes(tag: u16, bits: u16, rate: u32, frames: &[(f64, f64)]) -> Vec<u8> {
        let bytes = usize::from(bits / 8);
        let mut data = Vec::new();
        for (l, r) in frames {
            for v in [*l, *r] {
                match (tag, bits) {
                    (1, 16) => data.extend_from_slice(&((v * 32767.0) as i16).to_le_bytes()),
                    (1, 8) => data.push(((v * 127.0) as i8) as u8 + 128),
                    (1, 24) => {
                        let x = (v * 8_388_607.0) as i32;
                        data.extend_from_slice(&x.to_le_bytes()[..3]);
                    }
                    (3, 32) => data.extend_from_slice(&(v as f32).to_le_bytes()),
                    (3, 64) => data.extend_from_slice(&v.to_le_bytes()),
                    _ => {}
                }
            }
        }
        let block_align = (2 * bytes) as u16;
        let mut fmt = Vec::new();
        fmt.extend_from_slice(&tag.to_le_bytes());
        fmt.extend_from_slice(&2u16.to_le_bytes());
        fmt.extend_from_slice(&rate.to_le_bytes());
        fmt.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
        fmt.extend_from_slice(&block_align.to_le_bytes());
        fmt.extend_from_slice(&bits.to_le_bytes());
        let mut out = b"RIFF".to_vec();
        let size = 4 + 8 + fmt.len() + 8 + data.len();
        out.extend_from_slice(&(size as u32).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
        out.extend_from_slice(&fmt);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn a_wav_is_decoded_whatever_its_width() {
        let frames = [(0.5, -0.25), (0.0, 1.0), (-1.0, 0.125)];
        for (tag, bits) in [(1u16, 16u16), (1, 24), (3, 32), (3, 64)] {
            let bytes = wav_bytes(tag, bits, 44_100, &frames);
            let s = decode("shot.wav", &bytes).unwrap();
            assert_eq!(
                (s.name.as_str(), s.rate_hz, s.channels.len()),
                ("shot.wav", 44_100, 2)
            );
            assert_eq!(s.frames(), 3);
            let (l, r) = s.at(0);
            assert!((f64::from(l) - 0.5).abs() < 1e-3, "{tag}/{bits}: {l}");
            assert!((f64::from(r) + 0.25).abs() < 1e-3, "{tag}/{bits}: {r}");
            assert_eq!(s.at(3), (0.0, 0.0), "silence past the end");
            assert!((s.duration_s() - 3.0 / 44_100.0).abs() < 1e-12);
        }
        // 8-bit PCM is unsigned around 128.
        let s = decode("x.wav", &wav_bytes(1, 8, 8000, &[(0.0, 1.0)])).unwrap();
        let (l, r) = s.at(0);
        assert!(
            l.abs() < 0.01 && (f64::from(r) - 1.0).abs() < 0.01,
            "{l} {r}"
        );
    }

    #[test]
    fn a_broken_file_is_an_error_naming_it() {
        assert!(decode("shot.wav", b"").unwrap_err().contains("shot.wav"));
        assert!(decode("shot.wav", b"RIFF\0\0\0\0WAVE").is_err());
        let bad = decode("shot.ogg", b"OggSgarbage").unwrap_err();
        assert!(bad.contains("shot.ogg"), "{bad}");
        assert!(decode("shot.txt", b"JUNK").unwrap_err().contains(".wav"));
        assert!(
            decode("shot.txt", b"OggS")
                .unwrap_err()
                .contains("shot.txt")
        );
        // A fmt without data.
        let bytes = wav_bytes(1, 16, 1000, &[(0.0, 0.0)]);
        let cut = &bytes[..bytes.len() - 12];
        assert!(decode("c.wav", cut).unwrap_err().contains("data"));
        assert!(decode("f.wav", &wav_bytes(1, 12, 1000, &[(0.0, 0.0)])).is_err());
    }

    #[test]
    fn a_sample_of_one_channel_is_the_same_on_both() {
        let s = Sample::mono("m", 1000, vec![0.25, -0.5]);
        assert_eq!(s.at(0), (0.25, 0.25));
        assert_eq!(s.at(1), (-0.5, -0.5));
        assert_eq!(s.at(2), (0.0, 0.0));
        assert_eq!(s.frames(), 2);
        assert_eq!(Sample::mono("e", 0, vec![]).duration_s(), 0.0);
    }

    #[test]
    fn the_envelope_follows_the_loudness_in_twenty_millisecond_blocks() {
        // A second at 1000 Hz: fifty blocks of twenty frames; loud in the first, a tenth in
        // the second, silent after.
        let mut data = vec![0.0f32; 1000];
        for v in &mut data[..20] {
            *v = 0.5;
        }
        for v in &mut data[20..40] {
            *v = 0.05;
        }
        let s = Sample::mono("e", 1000, data);
        assert_eq!(s.envelope.len(), 50);
        assert!(
            (f64::from(s.envelope[0]) - 0.0).abs() < 1e-5,
            "{}",
            s.envelope[0]
        );
        assert!(
            (f64::from(s.envelope[1]) + 20.0).abs() < 1e-4,
            "{}",
            s.envelope[1]
        );
        assert_eq!(s.envelope[2], ENVELOPE_FLOOR_DB);
        assert!((s.level_db_at(0.01) - 0.0).abs() < 1e-5);
        assert!((s.level_db_at(0.03) + 20.0).abs() < 1e-4);
        assert_eq!(s.level_db_at(0.5), f64::from(ENVELOPE_FLOOR_DB));
        assert_eq!(s.level_db_at(-1.0), f64::from(ENVELOPE_FLOOR_DB));
        assert_eq!(s.level_db_at(f64::NAN), f64::from(ENVELOPE_FLOOR_DB));
        // A silent sample and an empty one are at the floor everywhere.
        assert!(
            Sample::mono("s", 8000, vec![0.0; 800])
                .envelope
                .iter()
                .all(|db| *db == ENVELOPE_FLOOR_DB)
        );
        assert!(Sample::mono("z", 0, vec![]).envelope.is_empty());
        // The loud end of a step is its first block: the window's own samples start loud.
        assert!(crate::audio::synth::blast().envelope[0] > -1.0);
    }
}
