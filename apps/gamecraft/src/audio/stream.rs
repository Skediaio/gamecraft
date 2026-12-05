//! A music track decoded ahead of what plays (`docs/design/sound.md`, *Music and the mixer*):
//! the files of a track, read a budget of frames at a time so no frame waits on a decoder,
//! and kept only as far ahead as the window plays. A WAV is read from its bytes; an OGG Vorbis
//! is decoded packet by packet. The frames of a track are numbered from its start and keep
//! growing when it loops (the decoder starts over at the end), so a loop is one long stream
//! and the position within the lap is the number modulo the lap's frames. Pure Rust on every
//! target: nothing here needs a device.

use super::sample::{Vorbis, WavPcm, vorbis_open};
use std::collections::VecDeque;

/// How far ahead of what plays a track is decoded, seconds: a frame that comes late never
/// reaches the speaker.
pub const LOOKAHEAD_S: f64 = 2.0;
/// Frames decoded at most per poll: about a second at 48 kHz, a few milliseconds of Vorbis.
pub const DECODE_BUDGET_FRAMES: usize = 48_000;
/// Frames a WAV is read at a time.
const WAV_READ_FRAMES: u64 = 4096;

/// A track's buffer, decoded ahead: what the window reads and the native mixer plays from.
/// In the browser the window hands the frames it decoded to Web Audio and releases them
/// ([`TrackBuffer::release`]); natively the mixer's voice reads them before that.
#[derive(Debug)]
pub struct TrackBuffer {
    /// The track's id, for the console and the tests.
    pub name: String,
    /// Frames a second, the same for every file.
    rate_hz: u32,
    /// The files in the order they play.
    files: Vec<Source>,
    /// The file being read, and the reader of it.
    open: usize,
    reader: Option<Reader>,
    /// The absolute frame the decoder reads next.
    next: u64,
    /// Decoded frames not yet released: the left and the right (a mono file on both), and
    /// the absolute frame of the first.
    pcm: [VecDeque<f32>; 2],
    head: u64,
    /// Frames in one lap, once the last file ended.
    lap: Option<u64>,
    /// The absolute frame the lap being read started at.
    lap_start: u64,
    /// Whether the track stops at its lap's end (it does not loop): then nothing of a next
    /// lap is read.
    stops: bool,
    /// What went wrong, once: the decoder stops.
    problem: Option<String>,
}

/// A file of a track, parsed once: a WAV keeps its layout, an OGG its bytes (to open again
/// when the track loops).
enum Source {
    Wav(std::sync::Arc<WavPcm>),
    Vorbis(Vec<u8>),
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Source::Wav(_) => "Wav",
            Source::Vorbis(_) => "Vorbis",
        })
    }
}

enum Reader {
    Wav {
        pcm: std::sync::Arc<WavPcm>,
        /// The frame of the file read next.
        at: u64,
    },
    Vorbis {
        reader: Box<Vorbis>,
    },
}

impl std::fmt::Debug for Reader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reader::Wav { at, .. } => write!(f, "Wav at {at}"),
            Reader::Vorbis { .. } => f.write_str("Vorbis"),
        }
    }
}

impl TrackBuffer {
    /// Opens the track `name` from its `files` (their paths, as the world names them, and
    /// their bytes), in the order they play: every one is checked to be a `.wav` or an `.ogg`
    /// (Vorbis) of the first one's sample rate and channels. The error names the file.
    pub fn open(name: &str, files: Vec<(String, Vec<u8>)>) -> Result<TrackBuffer, String> {
        if files.is_empty() {
            return Err(format!("the track {name} has no files"));
        }
        let mut sources = Vec::with_capacity(files.len());
        let (mut rate_hz, mut channels) = (None, None);
        for (path, bytes) in files {
            let lower = path.to_ascii_lowercase();
            let source = if lower.ends_with(".ogg") || bytes.starts_with(b"OggS") {
                let (_, rate, count) = vorbis_open(&path, bytes.clone())?;
                if rate_hz.is_none() {
                    (rate_hz, channels) = (Some(rate), Some(count));
                } else if (rate_hz, channels) != (Some(rate), Some(count)) {
                    return Err(mismatch(name, &path, rate, count, rate_hz, channels));
                }
                Source::Vorbis(bytes)
            } else if lower.ends_with(".wav") || bytes.starts_with(b"RIFF") {
                let pcm = WavPcm::parse(&path, &bytes)?;
                let (rate, count) = (pcm.rate_hz, pcm.channels as u8);
                if rate_hz.is_none() {
                    (rate_hz, channels) = (Some(rate), Some(count));
                } else if (rate_hz, channels) != (Some(rate), Some(count)) {
                    return Err(mismatch(name, &path, rate, count, rate_hz, channels));
                }
                Source::Wav(std::sync::Arc::new(pcm))
            } else {
                return Err(format!(
                    "{path} is not a sound file: give a .wav or an .ogg (Vorbis) file"
                ));
            };
            sources.push(source);
        }
        Ok(TrackBuffer {
            name: name.to_owned(),
            rate_hz: rate_hz.unwrap_or(0),
            files: sources,
            open: 0,
            reader: None,
            next: 0,
            pcm: [VecDeque::new(), VecDeque::new()],
            head: 0,
            lap: None,
            lap_start: 0,
            stops: false,
            problem: None,
        })
    }

    /// Frames a second.
    pub fn rate_hz(&self) -> u32 {
        self.rate_hz
    }

    /// The absolute frame decoded up to: everything before it can be read.
    pub fn buffered_until(&self) -> u64 {
        self.head + self.pcm[0].len() as u64
    }

    /// Frames in one lap, once the last file ended (`None` before).
    pub fn lap_frames(&self) -> Option<u64> {
        self.lap
    }

    /// What went wrong, once.
    pub fn take_problem(&mut self) -> Option<String> {
        self.problem.take()
    }

    /// The frame `at` (absolute), the left and the right; `None` when it is not decoded or
    /// was released.
    pub fn frame(&self, at: u64) -> Option<(f32, f32)> {
        let index = usize::try_from(at.checked_sub(self.head)?).ok()?;
        Some((
            self.pcm[0].get(index).copied()?,
            self.pcm[1].get(index).copied()?,
        ))
    }

    /// The frames from `from` to `to` (absolute), the left and the right; what is not decoded
    /// is left out.
    pub fn copy_range(&self, from: u64, to: u64) -> Vec<Vec<f32>> {
        let start = usize::try_from(from.saturating_sub(self.head)).unwrap_or(usize::MAX);
        let end = usize::try_from(to.saturating_sub(self.head)).unwrap_or(usize::MAX);
        let end = end.min(self.pcm[0].len());
        let range = start.min(end)..end;
        self.pcm
            .iter()
            .map(|channel| {
                channel
                    .iter()
                    .copied()
                    .skip(range.start)
                    .take(range.len())
                    .collect()
            })
            .collect()
    }

    /// Forgets every frame before `at`.
    pub fn release(&mut self, at: u64) {
        let Some(drop) = at.checked_sub(self.head) else {
            return;
        };
        let drop = usize::try_from(drop).unwrap_or(usize::MAX);
        let kept = self.pcm[0].len();
        let n = drop.min(kept);
        for channel in &mut self.pcm {
            channel.drain(..n);
        }
        self.head = self.head.saturating_add(n as u64);
    }

    /// Decodes until `until` (an absolute frame) is buffered, at most `budget` frames this
    /// call: how many were decoded. A track that loops never ends; one that does not stops
    /// at its lap's end.
    pub fn decode_until(&mut self, until: u64, loop_: bool, budget: usize) -> usize {
        self.stops = !loop_;
        let mut decoded = 0;
        while self.problem.is_none() && self.buffered_until() < until && decoded < budget {
            match self.read_piece() {
                Some(n) => decoded += n,
                None => break,
            }
        }
        decoded
    }

    /// Reads the next piece of the open file into the buffer: how many frames, or `None`
    /// when nothing more can be read.
    fn read_piece(&mut self) -> Option<usize> {
        loop {
            if self.reader.is_none() && !self.open_next() {
                return None;
            }
            match self.reader.as_mut() {
                Some(Reader::Wav { pcm, at }) => {
                    let frames = pcm.frames() as u64;
                    let n = frames.saturating_sub(*at).min(WAV_READ_FRAMES);
                    if n == 0 {
                        self.reader = None;
                        self.open += 1;
                        continue;
                    }
                    for i in 0..n {
                        let (l, r) = pcm.frame((*at + i) as usize);
                        self.pcm[0].push_back(l);
                        self.pcm[1].push_back(r);
                    }
                    *at += n;
                    self.next += n;
                    return Some(n as usize);
                }
                Some(Reader::Vorbis { reader }) => match reader.read_dec_packet() {
                    Ok(Some(packets)) => {
                        let count = packets.first().map_or(0, Vec::len);
                        for i in 0..count {
                            let l = packets.first().and_then(|p| p.get(i)).copied();
                            let r = packets.get(1).and_then(|p| p.get(i)).copied();
                            let l = l.map_or(0.0, |v| f32::from(v) / 32768.0);
                            self.pcm[0].push_back(l);
                            self.pcm[1].push_back(r.map_or(l, |v| f32::from(v) / 32768.0));
                        }
                        self.next += count as u64;
                        if count == 0 {
                            continue;
                        }
                        return Some(count);
                    }
                    Ok(None) => {
                        self.reader = None;
                        self.open += 1;
                    }
                    Err(e) => {
                        self.problem =
                            Some(format!("the track {} cannot be decoded: {e:?}", self.name));
                        return None;
                    }
                },
                None => return None,
            }
        }
    }

    /// Opens the next file; past the last one the lap is over and the track starts over.
    /// `false` when that fails.
    fn open_next(&mut self) -> bool {
        if self.open >= self.files.len() {
            self.lap = Some(self.next.saturating_sub(self.lap_start));
            self.lap_start = self.next;
            self.open = 0;
            if self.stops {
                return false;
            }
        }
        let Some(source) = self.files.get(self.open) else {
            return false;
        };
        self.reader = Some(match source {
            Source::Wav(pcm) => Reader::Wav {
                pcm: std::sync::Arc::clone(pcm),
                at: 0,
            },
            Source::Vorbis(bytes) => match vorbis_open(&self.name, bytes.clone()) {
                Ok((reader, _, _)) => Reader::Vorbis {
                    reader: Box::new(reader),
                },
                Err(e) => {
                    self.problem = Some(e);
                    return false;
                }
            },
        });
        true
    }
}

/// The error of a file that does not match the first one of its track.
fn mismatch(
    track: &str,
    path: &str,
    rate: u32,
    channels: u8,
    first_rate: Option<u32>,
    first_channels: Option<u8>,
) -> String {
    format!(
        "{path} is not like the first file of the track {track}: it has {rate} hertz and \
         {channels} channels, the first {} hertz and {}",
        first_rate.unwrap_or(0),
        first_channels.unwrap_or(0)
    )
}

/// The buffer as the window and the mixer share it: a mutex natively (the mixer's voice reads
/// it from the stream's callback), a reference in the browser's one thread.
#[cfg(not(target_arch = "wasm32"))]
pub type Shared = std::sync::Arc<std::sync::Mutex<TrackBuffer>>;
/// The buffer as the window and the mixer share it, in the browser.
#[cfg(target_arch = "wasm32")]
pub type Shared = std::rc::Rc<std::cell::RefCell<TrackBuffer>>;

/// `buffer`, shared.
pub fn share(buffer: TrackBuffer) -> Shared {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::sync::Arc::new(std::sync::Mutex::new(buffer))
    }
    #[cfg(target_arch = "wasm32")]
    {
        std::rc::Rc::new(std::cell::RefCell::new(buffer))
    }
}

/// Runs `f` on the shared buffer; `None` when it cannot be reached now (locked or already
/// borrowed): a reader then finds nothing and waits for the next block.
pub fn with_buffer<T>(shared: &Shared, f: impl FnOnce(&mut TrackBuffer) -> T) -> Option<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        shared.lock().ok().map(|mut buffer| f(&mut buffer))
    }
    #[cfg(target_arch = "wasm32")]
    {
        shared
            .try_borrow_mut()
            .ok()
            .map(|mut buffer| f(&mut buffer))
    }
}

/// A WAV file of `rate` hertz and `frames` mono samples for the tests: 16-bit PCM.
#[cfg(test)]
pub(crate) fn test_wav_bytes(rate: u32, frames: &[f32]) -> Vec<u8> {
    let mut data = Vec::with_capacity(44 + frames.len() * 2);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&((36 + frames.len() * 2) as u32).to_le_bytes());
    data.extend_from_slice(b"WAVE");
    data.extend_from_slice(b"fmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&rate.to_le_bytes());
    data.extend_from_slice(&(rate * 2).to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&((frames.len() * 2) as u32).to_le_bytes());
    for v in frames {
        let s = (v.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        data.extend_from_slice(&s.to_le_bytes());
    }
    data
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_track_is_decoded_a_budget_at_a_time_and_loops_as_one_stream() {
        let frames: Vec<f32> = (0..10).map(|i| i as f32 / 20.0).collect();
        let bytes = test_wav_bytes(10, &frames);
        let mut track = TrackBuffer::open("t", vec![("assets/music/a.wav".into(), bytes)]).unwrap();
        assert_eq!(track.rate_hz(), 10);
        // A piece is read whole (a WAV reads up to 4096 frames); the budget stops the next.
        assert_eq!(track.decode_until(4, true, 3), 10);
        assert_eq!(track.buffered_until(), 10, "the file is whole");
        assert_eq!(track.lap_frames(), None, "nothing opened the next lap yet");
        assert_eq!(track.frame(0), Some((0.0, 0.0)));
        let ninth = track.frame(9).unwrap_or((0.0, 0.0));
        assert!(
            (ninth.0 - 0.45).abs() < 1e-3 && (ninth.1 - 0.45).abs() < 1e-3,
            "{ninth:?}"
        );
        assert_eq!(track.frame(10), None, "not decoded yet");
        // Reading on past the end loops: the lap is known and the frames start over.
        assert_eq!(track.decode_until(14, true, 100), 10);
        assert_eq!(track.lap_frames(), Some(10));
        assert_eq!(track.buffered_until(), 20);
        assert_eq!(track.frame(10), track.frame(0));
        assert_eq!(track.frame(13), track.frame(3));
        assert_eq!(track.frame(20), None);
        // Released frames are gone; the rest stays where it was.
        track.release(12);
        assert_eq!(track.frame(11), None);
        let twelfth = track.frame(12).unwrap_or((0.0, 0.0));
        assert!(
            (twelfth.0 - 0.1).abs() < 1e-3 && (twelfth.1 - 0.1).abs() < 1e-3,
            "{twelfth:?}"
        );
        // Without a loop the track ends at its lap.
        assert_eq!(track.decode_until(40, false, 100), 0);
        assert_eq!(track.buffered_until(), 20);
        assert_eq!(track.decode_until(30, true, 100), 10);
        assert_eq!(track.buffered_until(), 30);
    }

    #[test]
    fn the_files_of_a_track_play_in_order_and_must_match() {
        let a = test_wav_bytes(10, &[0.5; 4]);
        let b = test_wav_bytes(10, &[-0.25; 6]);
        let mut track = TrackBuffer::open(
            "t",
            vec![
                ("assets/music/a.wav".into(), a.clone()),
                ("assets/music/b.wav".into(), b),
            ],
        )
        .unwrap();
        assert_eq!(track.decode_until(100, false, 100), 10);
        assert_eq!(track.frame(3), Some((0.5, 0.5)));
        assert_eq!(track.frame(4), Some((-0.25, -0.25)));
        assert_eq!(track.frame(9), Some((-0.25, -0.25)));
        assert_eq!(track.frame(10), None);
        assert_eq!(track.lap_frames(), Some(10));
        // A loop plays both again.
        assert_eq!(track.decode_until(14, true, 100), 4);
        assert_eq!(track.frame(10), Some((0.5, 0.5)));
        // Another rate, another file type, no files: named.
        let other = test_wav_bytes(20, &[0.5; 4]);
        let error = TrackBuffer::open(
            "t",
            vec![
                ("assets/music/a.wav".into(), a.clone()),
                ("assets/music/c.wav".into(), other),
            ],
        )
        .unwrap_err();
        assert!(
            error.contains("assets/music/c.wav is not like the first file of the track t"),
            "{error}"
        );
        let error =
            TrackBuffer::open("t", vec![("assets/music/a.mp3".into(), vec![0; 9])]).unwrap_err();
        assert!(error.contains("is not a sound file"), "{error}");
        assert!(TrackBuffer::open("t", vec![]).is_err());
        let error =
            TrackBuffer::open("t", vec![("assets/music/x.wav".into(), vec![1; 9])]).unwrap_err();
        assert!(
            error.contains("assets/music/x.wav is not a WAV file"),
            "{error}"
        );
    }

    #[test]
    fn a_shared_buffer_is_reached_or_left_alone() {
        let frames: Vec<f32> = vec![0.25; 3];
        let shared = share(
            TrackBuffer::open("t", vec![("a.wav".into(), test_wav_bytes(8, &frames))]).unwrap(),
        );
        assert_eq!(
            with_buffer(&shared, |b| b.decode_until(3, true, 100)),
            Some(3)
        );
        assert_eq!(
            with_buffer(&shared, |b| b.frame(1)),
            Some(Some((0.25, 0.25)))
        );
        assert_eq!(with_buffer(&shared, |b| b.frame(3)), Some(None));
    }
}
