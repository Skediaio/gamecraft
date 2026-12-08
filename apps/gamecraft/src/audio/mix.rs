//! The native mixer, pure and without a device (`docs/design/sound.md`, *Music and the mixer*):
//! it sums its voices into interleaved frames, each through the gain of its bus and of every
//! bus that bus feeds up to `master`, resampling every voice linearly (a sample keeps its own
//! rate), panning it with equal power and low-passing it through the air, and it measures
//! every bus (the RMS of what it adds to the output since the last ask). The `cpal` backend
//! feeds it blocks from the stream's callback (`backend.rs`); the offline mix test renders into
//! a buffer. Of more than two output channels only the first two sound.

use super::MAX_VOICES;
use super::sample::Sample;
use super::stream::Shared;
use std::sync::{Arc, MutexGuard};

/// What a voice reads: a sample, or a music track decoded ahead ([`super::stream`]).
#[derive(Clone, Debug)]
pub enum Source {
    Sample(Arc<Sample>),
    Stream(Shared),
}

impl Source {
    /// Frames a second of the source.
    fn rate_hz(&self) -> u32 {
        match self {
            Source::Sample(sample) => sample.rate_hz,
            Source::Stream(shared) => shared.lock().map_or(0, |buffer| buffer.rate_hz()),
        }
    }

    fn is_sample(&self) -> bool {
        matches!(self, Source::Sample(_))
    }
}

/// One voice sounding in the [`Mixer`].
#[derive(Clone, Debug)]
pub struct Voice {
    /// Which music voice it is (`Audio`'s number); 0 for a cue's.
    pub id: u64,
    /// What it reads.
    pub source: Source,
    /// Where it is, in frames of the source.
    pub at: f64,
    /// Frames of the source per frame of the output (set when pushed: the rates' ratio).
    pub step: f64,
    /// Frames of the output to wait before it starts.
    pub wait: u64,
    pub gain: f32,
    pub pan: f32,
    /// The air's low-pass through the voice, per channel, if any.
    pub air: Option<[AirFilter; 2]>,
    /// The rate the file plays at.
    pub rate: f32,
    /// The voice's bus in the mixer's list.
    pub bus: usize,
    /// A stream loops at its lap's end; else it ends there.
    pub loop_: bool,
    /// Set when the voice is over (a sample past its end, a stream past its lap).
    pub done: bool,
}

/// Two one-pole low-pass sections in cascade at `cutoff_hz / 1.55`: -3 dB at `cutoff_hz`
/// and 12 dB an octave beyond, the native form of a cue's `lowpass_hz`.
#[derive(Clone, Copy, Debug)]
pub struct AirFilter {
    a: f32,
    y1: f32,
    y2: f32,
}

impl AirFilter {
    /// The coefficient of the sections at `cutoff_hz`.
    fn coefficient(cutoff_hz: f32, rate_hz: u32) -> f32 {
        (1.0 - (-2.0 * std::f32::consts::PI * cutoff_hz / rate_hz.max(1) as f32 * 0.6436).exp())
            .clamp(0.0, 1.0)
    }

    /// Moves the cutoff, keeping what the sections hold: a sweep (an ambience layer's place
    /// over a crossfade) goes on from where it is, without a click.
    fn retune(&mut self, cutoff_hz: f32, rate_hz: u32) {
        self.a = Self::coefficient(cutoff_hz, rate_hz);
    }

    fn new(cutoff_hz: f32, rate_hz: u32) -> AirFilter {
        AirFilter {
            a: Self::coefficient(cutoff_hz, rate_hz),
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn feed(&mut self, x: f32) -> f32 {
        self.y1 += (x - self.y1) * self.a;
        self.y2 += (self.y1 - self.y2) * self.a;
        self.y2
    }
}

/// Equal-power gains of a pan from -1 (left) to 1 (right).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// A bus of the mixer: its own gain now (the window's: the world's volume with its fade, the
/// ducks and the player's own volume) and the bus it feeds, changed between blocks. What a
/// bus adds to the output is its own voices through its gain plus what the buses feeding it
/// add, so a sound passes through every gain of its chain up to `master`.
#[derive(Debug)]
struct Bus {
    name: String,
    gain: f32,
    /// The bus it feeds, by name; `None`, or a name the list has not, is the output itself.
    parent: Option<String>,
}

/// The mixer.
#[derive(Debug)]
pub struct Mixer {
    /// Frames a second of the output.
    rate_hz: u32,
    /// Channels of the output, interleaved.
    channels: u16,
    voices: Vec<Voice>,
    buses: Vec<Bus>,
    /// Per bus, the sum of the squares of what it added to the output since the last ask.
    meter: Vec<f64>,
    /// Frames rendered since the last ask.
    metered: u64,
    /// Scratch for the frame being rendered: each bus's own voices summed, what its children
    /// feed it and what it adds to the output.
    sums: Vec<[f32; 2]>,
    fed: Vec<[f32; 2]>,
    outs: Vec<[f32; 2]>,
}

impl Mixer {
    /// An empty mixer for a stream of `rate_hz` hertz and `channels` channels, every bus at
    /// unity until the window says otherwise (a voice of a bus it does not list sounds whole).
    pub fn new(rate_hz: u32, channels: u16) -> Mixer {
        Mixer {
            rate_hz: rate_hz.max(1),
            channels: channels.max(1),
            voices: Vec::new(),
            buses: Vec::new(),
            meter: Vec::new(),
            metered: 0,
            sums: Vec::new(),
            fed: Vec::new(),
            outs: Vec::new(),
        }
    }

    /// Frames a second of the output.
    pub fn rate_hz(&self) -> u32 {
        self.rate_hz
    }

    /// The buses, their own gains (0 to 1, 0: silence) and the buses they feed, as the window
    /// mixes them now. A voice keeps its bus by name; one of a bus that is gone sounds through
    /// `master`, or whole when there is none.
    pub fn set_buses(&mut self, buses: &[(String, f32, Option<String>)]) {
        let index_of = |name: &str| buses.iter().position(|(b, _, _)| b == name);
        let fallback = index_of("master").unwrap_or(0);
        for voice in &mut self.voices {
            let name = self
                .buses
                .get(voice.bus)
                .map_or("master", |bus| bus.name.as_str());
            voice.bus = index_of(name).unwrap_or(fallback);
        }
        self.buses = buses
            .iter()
            .map(|(name, gain, parent)| Bus {
                name: name.clone(),
                gain: if gain.is_finite() {
                    gain.clamp(0.0, 4.0)
                } else {
                    0.0
                },
                parent: parent.clone(),
            })
            .collect();
        self.meter = vec![0.0; self.buses.len().max(1)];
        self.sums = vec![[0.0; 2]; self.buses.len().max(1)];
        self.fed = vec![[0.0; 2]; self.buses.len().max(1)];
        self.outs = vec![[0.0; 2]; self.buses.len().max(1)];
    }

    /// The gain of the bus `name` from now, 0 to 1, and the bus it feeds; a bus the list has
    /// not is added.
    pub fn set_bus(&mut self, name: &str, gain: f32, parent: Option<&str>) {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 4.0)
        } else {
            0.0
        };
        if let Some(bus) = self.buses.iter_mut().find(|b| b.name == name) {
            bus.gain = gain;
            bus.parent = parent.map(str::to_owned);
            return;
        }
        self.buses.push(Bus {
            name: name.to_owned(),
            gain,
            parent: parent.map(str::to_owned),
        });
        self.meter.push(0.0);
        self.sums.push([0.0; 2]);
        self.fed.push([0.0; 2]);
        self.outs.push([0.0; 2]);
    }

    /// The index of the bus `name` for a voice pushed now: `master`'s for a name the list has
    /// not, or the first bus's.
    fn bus_index(&self, name: &str) -> usize {
        self.buses
            .iter()
            .position(|bus| bus.name == name)
            .or_else(|| self.buses.iter().position(|bus| bus.name == "master"))
            .unwrap_or(0)
    }

    /// The buses deepest first (those that feed no other bus before the ones they feed), so a
    /// frame's outputs are summed from the leaves up to `master`. The walk up each chain is
    /// bounded: a loop in the window's table cannot hang the mixer.
    fn order(&self) -> Vec<(usize, Option<usize>)> {
        let mut order: Vec<(usize, usize, Option<usize>)> = Vec::with_capacity(self.buses.len());
        for i in 0..self.buses.len() {
            let (mut depth, mut at) = (0, i);
            let mut parent = None;
            for _ in 0..self.buses.len() {
                let name = self
                    .buses
                    .get(at)
                    .and_then(|b| b.parent.as_deref())
                    .map(str::to_owned);
                match name.and_then(|p| self.buses.iter().position(|b| b.name == p)) {
                    Some(index) => {
                        at = index;
                        depth += 1;
                        parent = Some(index);
                    }
                    None => break,
                }
            }
            let _ = parent;
            order.push((i, depth, self.parent_index(i)));
        }
        order.sort_by_key(|(_, depth, _)| std::cmp::Reverse(*depth));
        order
            .into_iter()
            .map(|(i, _, parent)| (i, parent))
            .collect()
    }

    /// The index of the bus bus `i` feeds, when it is listed.
    fn parent_index(&self, i: usize) -> Option<usize> {
        let parent = self.buses.get(i)?.parent.as_deref()?;
        self.buses.iter().position(|b| b.name == parent)
    }

    /// A voice to play; `step` follows from its source's rate, `wait` is for a cue that starts
    /// later. Beyond [`MAX_VOICES`] the oldest cue makes way for a cue; a music voice and a
    /// loop voice (a voice of the window's, with an id) always go in.
    pub fn push(&mut self, bus: &str, mut voice: Voice) {
        let rate_hz = voice.source.rate_hz();
        voice.step = f64::from(rate_hz) / f64::from(self.rate_hz);
        if voice.step <= 0.0 || !voice.step.is_finite() {
            return;
        }
        voice.step *= f64::from(voice.rate.clamp(0.25, 4.0));
        voice.bus = self.bus_index(bus);
        voice.done = false;
        if voice.source.is_sample()
            && voice.id == 0
            && self
                .voices
                .iter()
                .filter(|v| v.source.is_sample() && v.id == 0)
                .count()
                >= MAX_VOICES
            && let Some(oldest) = self
                .voices
                .iter()
                .position(|v| v.source.is_sample() && v.id == 0)
        {
            self.voices.remove(oldest);
        }
        self.voices.push(voice);
    }

    /// Whether the loop voice `id` is sounding `sample` (the very one), or nothing without
    /// one; a voice that is not there plays nothing.
    pub fn voice_plays(&self, id: u64, sample: Option<&Arc<Sample>>) -> bool {
        match self.voices.iter().find(|v| v.id == id && id != 0) {
            None => false,
            Some(voice) => match (&voice.source, sample) {
                (Source::Sample(playing), Some(wanted)) => Arc::ptr_eq(playing, wanted),
                (Source::Sample(_), None) => true,
                (Source::Stream(_), _) => false,
            },
        }
    }

    /// A loop voice from now on ([`super::backend::LoopVoice`]): the gain, the side, the
    /// low-pass and the rate of the voice `id` (its sample is not changed here: a new one is
    /// pushed in its place). Nothing for a voice that is not there.
    pub fn set_loop(&mut self, loop_: &super::backend::LoopVoice<'_>, rate_hz: u32) {
        let id = loop_.voice;
        let Some(voice) = self.voices.iter_mut().find(|v| v.id == id && id != 0) else {
            return;
        };
        voice.gain = loop_.gain;
        voice.pan = loop_.pan;
        voice.rate = loop_.rate;
        voice.step = f64::from(voice.source.rate_hz()) / f64::from(self.rate_hz.max(1))
            * f64::from(voice.rate.clamp(0.25, 4.0));
        voice.air = match (voice.air, loop_.lowpass_hz) {
            (_, None) => None,
            (None, Some(hz)) => air_of(Some(hz), rate_hz),
            (Some(mut air), Some(hz)) => {
                for filter in &mut air {
                    filter.retune(hz, rate_hz);
                }
                Some(air)
            }
        };
    }

    /// The gain of the music voice `id` from the next block on (a crossfade moves it every
    /// frame); nothing for a voice that is over.
    pub fn set_gain(&mut self, id: u64, gain: f32) {
        for voice in &mut self.voices {
            if voice.id == id && id != 0 {
                voice.gain = gain;
            }
        }
    }

    /// The low-pass of the music voice `id` from the next block on (`None`: the file as it
    /// is); nothing for a voice that is over. A filter that is there keeps what it holds: a
    /// cutoff that moves every frame sweeps instead of starting over.
    pub fn set_lowpass(&mut self, id: u64, lowpass_hz: Option<f32>, rate_hz: u32) {
        for voice in &mut self.voices {
            if voice.id != id || id == 0 {
                continue;
            }
            voice.air = match (voice.air, lowpass_hz) {
                (_, None) => None,
                (None, Some(hz)) => air_of(Some(hz), rate_hz),
                (Some(mut air), Some(hz)) => {
                    for filter in &mut air {
                        filter.retune(hz, rate_hz);
                    }
                    Some(air)
                }
            };
        }
    }

    /// Ends the music voice `id` at once.
    pub fn stop(&mut self, id: u64) {
        self.voices.retain(|v| !(v.id == id && id != 0));
    }

    /// For each bus, the RMS of what it added to the output since the last ask (0 to 1), and
    /// starts measuring over.
    pub fn take_levels(&mut self) -> Vec<(String, f64)> {
        let frames = self.metered.max(1) as f64;
        let out = self
            .buses
            .iter()
            .enumerate()
            .map(|(i, bus)| {
                let sum = self.meter.get(i).copied().unwrap_or(0.0);
                (bus.name.clone(), (sum / (2.0 * frames)).sqrt())
            })
            .collect();
        self.meter.iter_mut().for_each(|m| *m = 0.0);
        self.metered = 0;
        out
    }

    /// Adds what is due to the interleaved `out` (zeroed first) and moves the voices on. A
    /// stream voice whose frames are not decoded yet waits on them in silence.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let channels = usize::from(self.channels);
        let frames = out.len() / channels;
        // The streams are locked once per block: the window decodes between the blocks.
        let streams: Vec<Shared> = self
            .voices
            .iter()
            .filter_map(|v| match &v.source {
                Source::Stream(shared) => Some(Arc::clone(shared)),
                Source::Sample(_) => None,
            })
            .collect();
        let mut guards: Vec<Option<MutexGuard<'_, _>>> =
            streams.iter().map(|s| s.lock().ok()).collect();
        let count = self.buses.len().max(1);
        self.sums.resize(count, [0.0; 2]);
        self.fed.resize(count, [0.0; 2]);
        self.outs.resize(count, [0.0; 2]);
        let order = self.order();
        let buses = std::mem::take(&mut self.buses);
        for frame in 0..frames {
            self.sums.fill([0.0; 2]);
            let mut stream = 0;
            for voice in &mut self.voices {
                if voice.wait > 0 {
                    voice.wait -= 1;
                    continue;
                }
                let (l, r) = match &voice.source {
                    Source::Sample(sample) => {
                        // A loop voice starts over at the sample's end.
                        if voice.loop_ && sample.frames() > 0 {
                            voice.at %= sample.frames() as f64;
                        }
                        let (l, r) = sample.at(voice.at as usize);
                        voice.at += voice.step;
                        (l, r)
                    }
                    Source::Stream(_) => {
                        let guard = guards.get_mut(stream).and_then(|g| g.as_mut());
                        stream += 1;
                        let Some(buffer) = guard else {
                            continue;
                        };
                        if voice.loop_
                            && let Some(lap) = buffer.lap_frames()
                            && voice.at >= lap as f64
                        {
                            voice.at -= lap as f64;
                        }
                        match buffer.frame(voice.at as u64) {
                            Some((l, r)) => {
                                voice.at += voice.step;
                                (l, r)
                            }
                            None => {
                                // Past the end of a track that does not loop: over. Before
                                // the decoder: a stall, silent, and the voice waits.
                                if !voice.loop_
                                    && buffer
                                        .lap_frames()
                                        .is_some_and(|lap| voice.at >= lap as f64)
                                {
                                    voice.done = true;
                                }
                                continue;
                            }
                        }
                    }
                };
                let (l, r) = match voice.air.as_mut() {
                    Some([left_air, right_air]) => (left_air.feed(l), right_air.feed(r)),
                    None => (l, r),
                };
                let (gl, gr) = pan_gains(voice.pan);
                let bus = match self.sums.get_mut(voice.bus) {
                    Some(bus) => Some(bus),
                    None => self.sums.first_mut(),
                };
                if let Some(bus) = bus {
                    bus[0] += l * gl * voice.gain;
                    bus[1] += r * gr * voice.gain;
                }
            }
            // Each bus's output from the leaves up: its own voices through its gain, plus
            // what the buses feeding it add. The output is master's, and what a bus that
            // feeds no listed bus adds goes to the output itself.
            self.fed.fill([0.0; 2]);
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for &(i, parent) in &order {
                let Some(bus) = buses.get(i) else {
                    continue;
                };
                let sum = self.sums.get(i).copied().unwrap_or([0.0; 2]);
                let fed = self.fed.get(i).copied().unwrap_or([0.0; 2]);
                // The bus's own voices and what its children feed it, through its gain.
                let added = [(sum[0] + fed[0]) * bus.gain, (sum[1] + fed[1]) * bus.gain];
                if let Some(out) = self.outs.get_mut(i) {
                    *out = added;
                }
                if let Some(to) = parent.and_then(|p| self.fed.get_mut(p)) {
                    to[0] += added[0];
                    to[1] += added[1];
                } else if bus.name != "master" {
                    left += added[0];
                    right += added[1];
                }
            }
            for (i, bus) in buses.iter().enumerate() {
                let added = self.outs.get(i).copied().unwrap_or([0.0; 2]);
                if bus.name == "master" {
                    left += added[0];
                    right += added[1];
                }
                if let Some(meter) = self.meter.get_mut(i) {
                    *meter += f64::from(added[0] * added[0] + added[1] * added[1]);
                }
            }
            // No bus listed, the window having set none yet: every voice is on the one sum
            // there is, and it sounds whole, as `new` promises.
            if buses.is_empty()
                && let Some(sum) = self.sums.first().copied()
            {
                left += sum[0];
                right += sum[1];
            }
            let base = frame * channels;
            if let Some(first) = out.get_mut(base) {
                *first += left.clamp(-1.0, 1.0);
            }
            if channels > 1
                && let Some(second) = out.get_mut(base + 1)
            {
                *second += right.clamp(-1.0, 1.0);
            }
        }
        self.buses = buses;
        self.metered = self.metered.saturating_add(frames as u64);
        self.voices.retain(|v| {
            !v.done
                && match &v.source {
                    Source::Sample(sample) => v.loop_ || v.at < sample.frames() as f64,
                    Source::Stream(_) => true,
                }
        });
    }
}

/// The air's filter of a cue's `lowpass_hz`: per channel, two one-pole sections at 1.55
/// times the cutoff.
pub fn air_of(lowpass_hz: Option<f32>, rate_hz: u32) -> Option<[AirFilter; 2]> {
    lowpass_hz
        .filter(|hz| hz.is_finite() && *hz > 0.0)
        .map(|hz| [AirFilter::new(hz, rate_hz), AirFilter::new(hz, rate_hz)])
}

/// A mixer at 48 kHz with `effects` under `master`, playing one looping voice: a test's own
/// 400 Hz tone (no pack's file), at `rate` (the pitch of an engine's speed over the one its
/// loop was recorded at), through a cabin's low-pass of `lowpass_hz`, at `gain`.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn engine_loop_mixer(rate: f32, lowpass_hz: Option<f32>, gain: f32) -> Mixer {
    let rate_hz = 48_000u32;
    let frames = 9_600usize;
    let tone: Arc<Sample> = Arc::new(Sample::mono(
        "assets/s/veh/600.wav",
        rate_hz,
        (0..frames)
            .map(|i| {
                (std::f64::consts::TAU * 400.0 * i as f64 / f64::from(rate_hz)).sin() as f32 * 0.5
            })
            .collect(),
    ));
    let mut mixer = Mixer::new(rate_hz, 2);
    mixer.set_buses(&[
        ("master".to_owned(), 1.0, None),
        ("effects".to_owned(), 1.0, Some("master".to_owned())),
    ]);
    mixer.push(
        "effects",
        Voice {
            id: 1 << 32,
            source: Source::Sample(tone),
            at: 0.0,
            step: 0.0,
            wait: 0,
            gain: 1.0,
            pan: 0.0,
            air: None,
            rate,
            bus: 0,
            loop_: true,
            done: false,
        },
    );
    mixer.set_loop(
        &super::backend::LoopVoice {
            voice: 1 << 32,
            sample: None,
            bus: "effects",
            gain,
            pan: 0.0,
            lowpass_hz,
            rate,
        },
        rate_hz,
    );
    mixer
}

/// How often `signal` rises through zero.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn crossings(signal: &[f32]) -> usize {
    signal
        .windows(2)
        .filter(|w| w.first().is_some_and(|a| *a <= 0.0) && w.get(1).is_some_and(|b| *b > 0.0))
        .count()
}

/// The root of the mean square of `signal`.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(super) fn rms_of(signal: &[f32]) -> f64 {
    (signal
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / signal.len().max(1) as f64)
        .sqrt()
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use crate::audio::stream::{TrackBuffer, share, test_wav_bytes};

    fn sample(name: &str, rate: u32, data: Vec<f32>) -> Source {
        Source::Sample(Arc::new(Sample::mono(name, rate, data)))
    }

    fn voice(source: Source, wait: u64, gain: f32, pan: f32) -> Voice {
        Voice {
            id: 0,
            source,
            at: 0.0,
            step: 0.0,
            wait,
            gain,
            pan,
            air: None,
            rate: 1.0,
            bus: 0,
            loop_: false,
            done: false,
        }
    }

    #[test]
    fn the_mixer_sums_resamples_and_pans() {
        let mut mixer = Mixer::new(20, 2);
        mixer.set_buses(&[("master".into(), 1.0, None)]);
        mixer.push(
            "master",
            voice(sample("a", 10, vec![0.5, 0.5, 0.5, 0.5]), 0, 1.0, -1.0),
        );
        mixer.push(
            "master",
            voice(sample("b", 20, vec![-0.25, -0.25]), 2, 1.0, 1.0),
        );
        // Eight frames of two channels: a's four frames at half the mixer's rate last eight.
        let mut out = vec![9.0f32; 16];
        mixer.render(&mut out);
        // a (half the rate: each frame twice) on the left for all eight frames, b (waiting two
        // frames) on the right in the third and fourth.
        assert_eq!(&out[..8], &[0.5, 0.0, 0.5, 0.0, 0.5, -0.25, 0.5, -0.25]);
        assert_eq!(&out[8..], &[0.5, 0.0, 0.5, 0.0, 0.5, 0.0, 0.5, 0.0]);
        assert!(mixer.voices.is_empty(), "both ended");
        let (l, r) = pan_gains(0.0);
        assert!((l - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3 && (r - l).abs() < 1e-6);
    }

    #[test]
    fn a_mixer_whose_buses_the_window_did_not_set_yet_sounds_its_voices_whole() {
        // `new` promises every bus at unity until the window says otherwise: the backend
        // pushes into a fresh mixer before the window's first frame sets its buses.
        let mut mixer = Mixer::new(10, 2);
        mixer.push(
            "effects",
            voice(sample("a", 10, vec![0.5; 8]), 0, 1.0, -1.0),
        );
        let mut out = vec![9.0f32; 4];
        mixer.render(&mut out);
        assert_eq!(out, [0.5, 0.0, 0.5, 0.0], "whole, on the left");
        assert!(mixer.take_levels().is_empty(), "no bus to measure yet");
        // Set since: the first voice, pushed before there was a bus, is master's and sounds
        // whole; one pushed on `effects` now goes through the bus's gain.
        mixer.set_buses(&[
            ("master".into(), 1.0, None),
            ("effects".into(), 0.5, Some("master".into())),
        ]);
        mixer.push(
            "effects",
            voice(sample("b", 10, vec![0.5; 8]), 0, 1.0, -1.0),
        );
        mixer.render(&mut out);
        assert_eq!(out, [0.75, 0.0, 0.75, 0.0], "{:?}", out);
    }

    #[test]
    fn every_bus_sounds_through_its_gain_and_is_measured() {
        let mut mixer = Mixer::new(10, 2);
        mixer.set_buses(&[
            ("master".into(), 1.0, None),
            ("music".into(), 0.5, Some("master".into())),
            ("effects".into(), 0.0, Some("master".into())),
        ]);
        mixer.push("music", voice(sample("t", 10, vec![0.8; 20]), 0, 1.0, 0.0));
        mixer.push(
            "effects",
            voice(sample("s", 10, vec![0.8; 20]), 0, 1.0, 0.0),
        );
        mixer.push(
            "nowhere",
            voice(sample("u", 10, vec![0.2; 20]), 0, 1.0, 0.0),
        );
        let mut out = vec![0.0f32; 20 * 2];
        mixer.render(&mut out);
        // Music at half: 0.8 * 0.5 * pan(0.707) on each ear; effects muted; a voice of a bus
        // that is not listed through master: 0.2 * 0.707.
        let expected =
            0.8 * 0.5 * std::f32::consts::FRAC_1_SQRT_2 + 0.2 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - expected).abs() < 1e-5, "{out:?}");
        assert!(out.iter().all(|v| (v - expected).abs() < 1e-5));
        let levels = mixer.take_levels();
        let level = |name: &str| {
            levels
                .iter()
                .find(|(b, _)| b == name)
                .map_or(0.0, |(_, l)| *l)
        };
        // The RMS of what each bus added: mono at pan 0 is 0.707 of its sample on each ear.
        assert!((level("music") - 0.8 * 0.5 * std::f32::consts::FRAC_1_SQRT_2 as f64).abs() < 1e-6);
        assert_eq!(level("effects"), 0.0, "muted");
        assert!((level("master") - 0.6 * std::f32::consts::FRAC_1_SQRT_2 as f64).abs() < 1e-6);
        assert!(
            mixer.take_levels().iter().all(|(_, l)| *l == 0.0),
            "measured over"
        );
        // The buses may change between blocks: a voice keeps its bus by name.
        mixer.set_buses(&[
            ("master".into(), 1.0, None),
            ("effects".into(), 1.0, Some("master".into())),
            ("music".into(), 0.25, Some("master".into())),
        ]);
        mixer.push("music", voice(sample("t", 10, vec![0.8; 4]), 0, 1.0, 0.0));
        let mut out = vec![0.0f32; 8];
        mixer.render(&mut out);
        let expected = 0.8 * 0.25 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - expected).abs() < 1e-5, "{out:?}");
    }

    #[test]
    fn a_stream_voice_reads_ahead_loops_and_ends() {
        let bytes = crate::audio::stream::test_wav_bytes(10, &[0.5; 4]);
        let buffer = share(TrackBuffer::open("t", vec![("a.wav".into(), bytes)]).unwrap());
        let mut mixer = Mixer::new(10, 2);
        mixer.set_buses(&[("master".into(), 1.0, None)]);
        let mut v = voice(Source::Stream(std::sync::Arc::clone(&buffer)), 0, 1.0, 0.0);
        v.id = 7;
        v.loop_ = false;
        mixer.push("master", v);
        // Nothing decoded yet: silence, and the voice waits where it is.
        let mut out = vec![0.0f32; 4];
        mixer.render(&mut out);
        assert_eq!(out, [0.0; 4]);
        // Read past the end once, so the lap is known: four frames.
        with_decode(&buffer, 6, false);
        mixer.render(&mut out);
        let expected = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(out.iter().all(|x| (x - expected).abs() < 1e-5), "{out:?}");
        mixer.render(&mut out);
        assert!(out.iter().all(|x| (x - expected).abs() < 1e-5), "{out:?}");
        // The track ends: the voice is over after its lap.
        mixer.render(&mut out);
        assert_eq!(out, [0.0; 4]);
        assert!(mixer.voices.is_empty());
        // A looping one starts over at its lap; its gain moves with a crossfade; stop ends it.
        let buffer = share(
            TrackBuffer::open(
                "t",
                vec![(
                    "a.wav".into(),
                    crate::audio::stream::test_wav_bytes(10, &[0.5; 4]),
                )],
            )
            .unwrap(),
        );
        with_decode(&buffer, 12, true);
        let mut v = voice(Source::Stream(std::sync::Arc::clone(&buffer)), 0, 1.0, 0.0);
        v.id = 9;
        v.loop_ = true;
        mixer.push("master", v);
        mixer.set_gain(9, 0.5);
        let mut out = vec![0.0f32; 12];
        mixer.render(&mut out);
        assert!(
            out.iter()
                .all(|x| (x - 0.5 * 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-5),
            "{out:?}"
        );
        assert_eq!(mixer.voices.len(), 1);
        mixer.stop(9);
        assert_eq!(mixer.voices.len(), 0);
    }

    #[test]
    fn two_tracks_render_two_seconds_and_every_bus_measures_its_rms() {
        // An offline mix, without a device: a tone of 250 Hz at 0.5 on `music` (the bus at
        // -6 dB) and one of 310 Hz at 0.25 on `effects`, two seconds in blocks of 10 ms, each
        // decoded ahead between the blocks as the window does between frames.
        const RATE: u32 = 8000;
        const BLOCK: usize = 80;
        let tone = |hz: f64, amp: f32| -> Vec<f32> {
            (0..RATE as usize * 3)
                .map(|i| {
                    amp * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(RATE)).sin()
                        as f32
                })
                .collect()
        };
        let menu = share(
            TrackBuffer::open(
                "menu",
                vec![(
                    "assets/music/menu.wav".into(),
                    test_wav_bytes(RATE, &tone(250.0, 0.5)),
                )],
            )
            .unwrap(),
        );
        let alarm = share(
            TrackBuffer::open(
                "alarm",
                vec![(
                    "assets/music/alarm.wav".into(),
                    test_wav_bytes(RATE, &tone(310.0, 0.25)),
                )],
            )
            .unwrap(),
        );
        let music_db = -6.0f32;
        let mut mixer = Mixer::new(RATE, 2);
        mixer.set_buses(&[
            ("master".into(), 1.0, None),
            (
                "music".into(),
                10f32.powf(music_db / 20.0),
                Some("master".into()),
            ),
            ("effects".into(), 1.0, Some("master".into())),
        ]);
        let mut first = voice(Source::Stream(std::sync::Arc::clone(&menu)), 0, 1.0, 0.0);
        first.id = 1;
        mixer.push("music", first);
        let mut second = voice(Source::Stream(std::sync::Arc::clone(&alarm)), 0, 1.0, 0.0);
        second.id = 2;
        mixer.push("effects", second);
        let mut out = vec![0.0f32; RATE as usize * 2 * 2];
        for block in 0..out.len() / (BLOCK * 2) {
            let until = (block + 1) * BLOCK + BLOCK;
            with_decode(&menu, until as u64, false);
            with_decode(&alarm, until as u64, false);
            mixer.render(&mut out[block * BLOCK * 2..(block + 1) * BLOCK * 2]);
        }
        assert!(out.iter().all(|v| v.abs() < 1.0), "nothing clips");
        let levels = mixer.take_levels();
        let level = |name: &str| {
            levels
                .iter()
                .find(|(b, _)| b == name)
                .map_or(0.0, |(_, l)| *l)
        };
        // A sine of amplitude a has an RMS of a / sqrt(2); a mono voice at pan 0 gives each
        // ear 0.7071 of it: the music bus a.RMS 0.1253, the effects 0.125, and master, where
        // the two uncorrelated tones add in power, 0.177.
        let ear = std::f32::consts::FRAC_1_SQRT_2 as f64;
        let music = f64::from(0.5 * 10f32.powf(music_db / 20.0)) * ear / 2f64.sqrt();
        let effects = 0.25 * ear / 2f64.sqrt();
        assert!(
            (level("music") - music).abs() < 2e-3,
            "{} vs {music}",
            level("music")
        );
        assert!(
            (level("effects") - effects).abs() < 2e-3,
            "{} vs {effects}",
            level("effects")
        );
        assert!(
            (level("master") - (music * music + effects * effects).sqrt()).abs() < 3e-3,
            "{}",
            level("master")
        );
        // The buffer itself: the same RMS over its two seconds, ear by ear.
        let sum: f64 = out.iter().map(|v| f64::from(*v) * f64::from(*v)).sum();
        let buffer_rms = (sum / out.len() as f64).sqrt();
        assert!(
            (buffer_rms - level("master")).abs() < 1e-3,
            "{buffer_rms} vs {}",
            level("master")
        );
    }

    #[test]
    fn a_voice_passes_through_every_gain_of_its_chain_up_to_master() {
        // `ambience` feeds `world`, which feeds `master`: a voice on ambience sounds through
        // all three gains, and each of them measures what it adds.
        let mut mixer = Mixer::new(4, 2);
        mixer.set_buses(&[
            ("master".into(), 1.0, None),
            ("world".into(), 0.5, Some("master".into())),
            ("ambience".into(), 0.5, Some("world".into())),
        ]);
        let v = voice(sample("t", 4, vec![0.5; 8]), 0, 1.0, 0.0);
        mixer.push("ambience", v);
        let mut out = vec![0.0f32; 8];
        mixer.render(&mut out);
        let expected = 0.5 * 0.5 * 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0] - expected).abs() < 1e-6, "{:?}", &out[..4]);
        let levels = mixer.take_levels();
        let level = |name: &str| {
            levels
                .iter()
                .find(|(b, _)| b == name)
                .map_or(0.0, |(_, l)| *l)
        };
        let ear = std::f32::consts::FRAC_1_SQRT_2 as f64;
        assert!((level("ambience") - 0.25 * ear).abs() < 1e-6);
        assert!((level("world") - 0.125 * ear).abs() < 1e-6);
        assert!((level("master") - 0.125 * ear).abs() < 1e-6);
        // A bus that feeds no listed bus adds to the output itself.
        mixer.set_bus("ambience", 0.5, Some("nowhere"));
        let mut out = vec![0.0f32; 8];
        mixer.render(&mut out);
        assert!((out[0] - 0.25 * ear as f32).abs() < 1e-6, "{:?}", &out[..4]);
    }

    fn with_decode(buffer: &Shared, until: u64, loop_: bool) {
        buffer.lock().unwrap().decode_until(until, loop_, 100);
    }

    /// A vehicle's engine loop plays: a loop voice plays at the pitch of the engine's speed,
    /// starts over at its end, passes through the cabin's low-pass, and sounds nothing at no
    /// share (`design/sound.md`, *Engines*); the speaker's path renders the same
    /// (`backend.rs`).
    #[test]
    fn an_engine_loop_plays_looped_at_its_pitch_through_the_cabin_and_to_nothing() {
        use super::{crossings, engine_loop_mixer, rms_of};
        // Two fifths of a second at the rate of an engine at 500 rpm over a loop recorded at
        // 400 (1.25): past the loop's end (0.16 s), and it goes on: 500 Hz gives 200 upward
        // zero crossings in 0.4 s.
        let left = |rate: f32, lowpass_hz: Option<f32>, gain: f32, out_frames: usize| {
            let mut mixer = engine_loop_mixer(rate, lowpass_hz, gain);
            let mut out = vec![0.0f32; 2 * out_frames];
            mixer.render(&mut out);
            out.as_chunks::<2>()
                .0
                .iter()
                .map(|f| f[0])
                .collect::<Vec<f32>>()
        };
        let pitched = left(1.25, None, 1.0, 19_200);
        assert!(
            (198..=202).contains(&crossings(&pitched)),
            "{} zero crossings",
            crossings(&pitched)
        );
        // A tone of amplitude 0.5 (0.35) through the middle's equal-power share of an ear
        // (0.71): 0.25.
        assert!(
            rms_of(&pitched[12_000..]) > 0.2,
            "the loop starts over at its end"
        );
        // The listener sits in the vehicle: the same loop through the cabin's low-pass of
        // 200 Hz is far quieter than in the open.
        let open = left(1.25, None, 1.0, 4_800);
        let cabin = left(1.25, Some(200.0), 1.0, 4_800);
        assert!(rms_of(&open) > 0.2, "{}", rms_of(&open));
        assert!(
            rms_of(&cabin) < rms_of(&open) / 10.0,
            "a 500 Hz loop through a 200 Hz cabin: {} over {}",
            rms_of(&cabin),
            rms_of(&open)
        );
        // No share: nothing; and a rate that moves moves the pitch (0.8: 320 Hz, 160
        // crossings in half a second).
        let silent = left(1.0, None, 0.0, 480);
        assert!(silent.iter().all(|s| *s == 0.0), "{:?}", &silent[..8]);
        let slower = left(0.8, None, 1.0, 24_000);
        assert!(
            (158..=162).contains(&crossings(&slower)),
            "{} zero crossings",
            crossings(&slower)
        );
        // A voice is known by its id and its very sample, and stopping it ends it.
        let mut mixer = engine_loop_mixer(1.0, None, 1.0);
        let voice = 1u64 << 32;
        let tone: Arc<Sample> = match &mixer.voices[0].source {
            Source::Sample(sample) => Arc::clone(sample),
            _ => panic!("the voice plays the tone"),
        };
        assert!(mixer.voice_plays(voice, Some(&tone)));
        let other: Arc<Sample> = Arc::new(Sample::mono("b", 48_000, vec![0.0; 4]));
        assert!(!mixer.voice_plays(voice, Some(&other)));
        assert!(mixer.voice_plays(voice, None));
        mixer.stop(voice);
        assert!(!mixer.voice_plays(voice, None));
    }
}
