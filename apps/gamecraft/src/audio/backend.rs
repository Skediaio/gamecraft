//! How a cue reaches a speaker: the browser's Web Audio, a speaker through `cpal` (the cargo
//! feature `native-audio`), or nothing ([`NullBackend`]: tests, and a build without an output).
//! The window computes what to play and when before any of them is asked
//! ([`super::Audio`]): a backend only plays a [`Cue`], a sample at a time, at a gain, from a
//! side, through the air's low-pass, at a rate, through the gain of its bus; and a music voice,
//! a track read ahead ([`super::stream`]) by the native mixer or handed over in pieces to the
//! browser; and a loop voice ([`LoopVoice`]): a short sample looping in memory (an engine
//! loop, a tyre loop) whose gain, side, low-pass and rate move every frame.

use super::sample::Sample;
use super::stream::Shared;
use std::sync::Arc;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
use std::sync::Mutex;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
use std::time::Instant;

pub use super::MAX_VOICES;

/// One voice asked of a [`Backend`]: a sample at a time, at a gain, from a side, through
/// the air's low-pass, at a rate, on a bus.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    /// What plays.
    pub sample: Arc<Sample>,
    /// On the backend's clock; now when that is past.
    pub when_s: f64,
    /// 0 to 1.
    pub gain: f32,
    /// -1 at the left ear, 1 at the right.
    pub pan: f32,
    /// A second-order low-pass at this many hertz (the air beyond a layer's design distance,
    /// or its `lowpass_beyond_m`); `None` plays the file as it is.
    pub lowpass_hz: Option<f32>,
    /// The rate the file plays at: 1 is its own, 1.03 a third of a semitone up.
    pub rate: f32,
    /// The bus it sounds through: a bus of the world (`effects` for every simulated sound
    /// unless a layer names another).
    pub bus: Arc<str>,
}

impl Cue {
    /// The cue of `sample` at `when_s`, `gain` and `pan`, as it is, on `bus`: no filter, its
    /// own rate.
    pub fn plain(sample: Arc<Sample>, when_s: f64, gain: f32, pan: f32, bus: &str) -> Cue {
        Cue {
            sample,
            when_s,
            gain,
            pan,
            lowpass_hz: None,
            rate: 1.0,
            bus: Arc::from(bus),
        }
    }
}

/// A loop voice asked of a [`Backend`] from now on (an engine loop, a tyre loop of a
/// vehicle: `design/sound.md`, *Engines*): `sample` is what it loops from its start (`None`:
/// the voice goes on with what it has), on `bus`, at `gain` (0 to 1), from `pan` (-1 left, 1
/// right), through a second-order low-pass at `lowpass_hz` (`None`: the file as it is), at
/// `rate` (1: its own). Asked every frame for each loop that sounds; a voice nobody asks of
/// any more is ended by [`Backend::stop_loop`].
#[derive(Clone, Debug, PartialEq)]
pub struct LoopVoice<'a> {
    /// The voice's number ([`super::Audio`]'s); 0 is nobody's.
    pub voice: u64,
    pub sample: Option<Arc<Sample>>,
    pub bus: &'a str,
    pub gain: f32,
    pub pan: f32,
    pub lowpass_hz: Option<f32>,
    /// The rate the file plays at: the engine's speed over the one it was recorded at.
    pub rate: f32,
}

/// What the null output was asked of a loop voice, for the tests.
#[derive(Clone, Debug, PartialEq)]
pub enum LoopEvent {
    /// The voice started with a sample.
    Start {
        voice: u64,
        sample: String,
        bus: String,
        gain: f32,
        pan: f32,
        lowpass_hz: Option<f32>,
        rate: f32,
    },
    /// What a voice goes on at.
    Set {
        voice: u64,
        gain: f32,
        pan: f32,
        lowpass_hz: Option<f32>,
        rate: f32,
    },
    Stop {
        voice: u64,
    },
}

/// A music voice that starts ([`Backend::play_music`]): the track is read from its frame
/// `at_frame` from `when_s` on the backend's clock, through `bus`, at `gain`, and loops or
/// ends at its lap. Natively the mixer reads `stream` itself; the browser's backend waits
/// for the window to hand it the pieces ([`Backend::feed_music`]).
#[derive(Clone, Debug)]
pub struct MusicStart<'a> {
    /// The voice's number ([`super::Audio`]'s); 0 is nobody's.
    pub voice: u64,
    /// The bus it sounds through.
    pub bus: &'a str,
    /// The track, decoded ahead.
    pub stream: Shared,
    /// The frame the voice is at when it starts.
    pub at_frame: u64,
    /// On the backend's clock.
    pub when_s: f64,
    pub gain: f32,
    /// Whether it starts over at its lap's end.
    pub loop_: bool,
}

/// A piece of a music voice for the backend that mixes itself ([`Backend::feed_music`]):
/// `channels` from the track's frame `at_frame`, which sounds at `when_s` on the backend's
/// clock; the pieces of a voice follow each other.
#[derive(Clone, Debug, PartialEq)]
pub struct MusicPiece {
    pub voice: u64,
    /// Frames a second of the frames.
    pub rate_hz: u32,
    /// The absolute frame of the track the piece starts at.
    pub at_frame: u64,
    /// On the backend's clock.
    pub when_s: f64,
    /// One or two channels, as long as each other.
    pub channels: Vec<Vec<f32>>,
}

/// What the null output was asked of a music voice, for the tests.
#[derive(Clone, Debug, PartialEq)]
pub enum MusicEvent {
    Start {
        voice: u64,
        bus: String,
        at_frame: u64,
        when_s: f64,
        gain: f32,
        loop_: bool,
    },
    Piece {
        voice: u64,
        at_frame: u64,
        when_s: f64,
        frames: usize,
    },
    Gain {
        voice: u64,
        gain: f32,
    },
    Lowpass {
        voice: u64,
        lowpass_hz: Option<f32>,
    },
    Stop {
        voice: u64,
    },
}

/// An output: what [`super::Audio`] plays through.
pub trait Backend {
    /// Its name, for the console (`null`, `webaudio`, `cpal`).
    fn name(&self) -> &'static str;

    /// Its clock now, seconds: [`Backend::play`] measures `when_s` on it.
    fn now_s(&self) -> f64;

    /// Plays `cue` from its time on the backend's clock (now when that is past). A backend
    /// that cannot says so on the console once and goes on: sound is never a reason to stop
    /// a game.
    fn play(&mut self, cue: Cue);

    /// The gain of a bus from now, 0 to 1 (0: silence), and the bus it feeds (`None`: the
    /// output): every cue and track on it sounds through it, and what it adds through the
    /// bus it feeds. The window sets them every frame it mixes ([`super::Audio::poll`]).
    fn set_bus(&mut self, _bus: &str, _gain: f32, _parent: Option<&str>) {}

    /// A music voice starts ([`MusicStart`]).
    fn play_music(&mut self, _start: MusicStart<'_>) {}

    /// A piece of a music voice, for a backend that mixes itself ([`MusicPiece`]).
    fn feed_music(&mut self, _piece: MusicPiece) {}

    /// The gain of a music voice from now (a crossfade moves it every frame).
    fn set_music_gain(&mut self, _voice: u64, _gain: f32) {}

    /// The low-pass of a music voice from now, hertz (`None`: the file as it is): an
    /// ambience layer's place moves it over a crossfade, every frame. Asked when it changes
    /// and when the voice starts.
    fn set_music_lowpass(&mut self, _voice: u64, _lowpass_hz: Option<f32>) {}

    /// Ends a music voice at once.
    fn stop_music(&mut self, _voice: u64) {}

    /// A loop voice from now on ([`LoopVoice`]). A backend that cannot says nothing: sound
    /// is never a reason to stop a game.
    fn set_loop(&mut self, _loop_: LoopVoice<'_>) {}

    /// Ends a loop voice at once.
    fn stop_loop(&mut self, _voice: u64) {}

    /// What it was asked to play, for the tests: only the null backend keeps it.
    fn played(&self) -> &[Played] {
        &[]
    }

    /// Forgets what it was asked to play (the tests' null output).
    fn clear(&mut self) {}

    /// Moves its clock to `now_s` (the tests' null output).
    fn advance_to(&mut self, _now_s: f64) {}

    /// Lets a browser's context sound after the user's first click or key (Web Audio); does
    /// nothing elsewhere.
    fn resume(&mut self) {}
}

/// The output of tests and of a build without one: it keeps what it was asked to play.
#[derive(Debug, Default)]
pub struct NullBackend {
    now_s: f64,
    /// What was asked of it, in order.
    pub played: Vec<Played>,
    /// The gains of the buses, the latest each.
    pub buses: Vec<(String, f32, Option<String>)>,
    /// What was asked of its music voices, in order.
    pub music: Vec<MusicEvent>,
    /// What was asked of its loop voices, in order.
    pub loops: Vec<LoopEvent>,
}

/// One play asked of a [`NullBackend`]: the [`Cue`] by the sample's name.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    /// The sample's name.
    pub sample: String,
    /// On the backend's clock.
    pub when_s: f64,
    pub gain: f32,
    pub pan: f32,
    /// The low-pass asked, hertz.
    pub lowpass_hz: Option<f32>,
    /// The rate asked.
    pub rate: f32,
    /// The bus it was asked on, and that bus's gain at the time.
    pub bus: String,
    pub bus_gain: f32,
}

impl NullBackend {
    /// A null output at time 0.
    pub fn new() -> NullBackend {
        NullBackend::default()
    }

    /// Moves its clock to `now_s`.
    pub fn advance_to(&mut self, now_s: f64) {
        self.now_s = now_s;
    }

    /// Forgets what it played.
    pub fn clear(&mut self) {
        self.played.clear();
        self.buses.clear();
        self.music.clear();
        self.loops.clear();
    }

    /// The gain of the bus `name`, as it was last set (1 for one never set).
    pub fn bus_gain(&self, name: &str) -> f32 {
        self.buses
            .iter()
            .rev()
            .find(|(b, _, _)| b == name)
            .map_or(1.0, |(_, g, _)| *g)
    }

    /// The bus `name` feeds, as it was last set.
    pub fn bus_parent(&self, name: &str) -> Option<String> {
        self.buses
            .iter()
            .rev()
            .find(|(b, _, _)| b == name)
            .and_then(|(_, _, p)| p.clone())
    }
}

impl Backend for NullBackend {
    fn name(&self) -> &'static str {
        "null"
    }

    fn now_s(&self) -> f64 {
        self.now_s
    }

    fn play(&mut self, cue: Cue) {
        let bus = cue.bus.to_string();
        let bus_gain = self.bus_gain(&bus);
        self.played.push(Played {
            sample: cue.sample.name.clone(),
            when_s: cue.when_s,
            gain: cue.gain,
            pan: cue.pan,
            lowpass_hz: cue.lowpass_hz,
            rate: cue.rate,
            bus,
            bus_gain,
        });
    }

    fn set_bus(&mut self, bus: &str, gain: f32, parent: Option<&str>) {
        self.buses
            .push((bus.to_owned(), gain, parent.map(str::to_owned)));
    }

    fn play_music(&mut self, start: MusicStart<'_>) {
        self.music.push(MusicEvent::Start {
            voice: start.voice,
            bus: start.bus.to_owned(),
            at_frame: start.at_frame,
            when_s: start.when_s,
            gain: start.gain,
            loop_: start.loop_,
        });
    }

    fn feed_music(&mut self, piece: MusicPiece) {
        self.music.push(MusicEvent::Piece {
            voice: piece.voice,
            at_frame: piece.at_frame,
            when_s: piece.when_s,
            frames: piece.channels.first().map_or(0, Vec::len),
        });
    }

    fn set_music_gain(&mut self, voice: u64, gain: f32) {
        self.music.push(MusicEvent::Gain { voice, gain });
    }

    fn set_music_lowpass(&mut self, voice: u64, lowpass_hz: Option<f32>) {
        self.music.push(MusicEvent::Lowpass { voice, lowpass_hz });
    }

    fn set_loop(&mut self, loop_: LoopVoice<'_>) {
        if let Some(sample) = loop_.sample {
            self.loops.push(LoopEvent::Start {
                voice: loop_.voice,
                sample: sample.name.clone(),
                bus: loop_.bus.to_owned(),
                gain: loop_.gain,
                pan: loop_.pan,
                lowpass_hz: loop_.lowpass_hz,
                rate: loop_.rate,
            });
        } else {
            self.loops.push(LoopEvent::Set {
                voice: loop_.voice,
                gain: loop_.gain,
                pan: loop_.pan,
                lowpass_hz: loop_.lowpass_hz,
                rate: loop_.rate,
            });
        }
    }

    fn stop_loop(&mut self, voice: u64) {
        self.loops.push(LoopEvent::Stop { voice });
    }

    fn stop_music(&mut self, voice: u64) {
        self.music.push(MusicEvent::Stop { voice });
    }

    fn played(&self) -> &[Played] {
        &self.played
    }

    fn clear(&mut self) {
        self.played.clear();
        self.buses.clear();
        self.music.clear();
    }

    fn advance_to(&mut self, now_s: f64) {
        self.now_s = now_s;
    }
}

/// The output this build has: in the browser Web Audio, natively a speaker when built with
/// `native-audio` (opt-in; on Linux it needs ALSA's development files to compile), else none. Why
/// there is none is the error, for the console.
pub fn make() -> Result<Box<dyn Backend>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        WebAudio::new().map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
    {
        // A host library that panics is no reason to crash the window: no sound instead.
        std::panic::catch_unwind(Cpal::new)
            .unwrap_or_else(|_| Err("the audio host library failed".to_owned()))
            .map(|b| Box::new(b) as Box<dyn Backend>)
    }
    #[cfg(all(not(target_arch = "wasm32"), not(feature = "native-audio")))]
    {
        Err(
            "this build has no sound output: build the window with --features native-audio \
             (on Linux it needs ALSA's development files, `alsa-lib-devel`)"
                .to_owned(),
        )
    }
}

/// Mixes into `data` (f32 frames); silence when the mixer's lock is poisoned.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn render_into(mixer: &Mutex<super::mix::Mixer>, data: &mut [f32]) {
    match mixer.lock() {
        Ok(mut mixer) => mixer.render(data),
        Err(_) => data.fill(0.0),
    }
}

/// A stream callback for a device that wants another sample type than f32: it mixes into
/// a scratch buffer (kept between calls, so the audio thread does not allocate once it has
/// grown) and converts with `convert`.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn converting<T: Copy + Send + 'static>(
    mixer: &Arc<Mutex<super::mix::Mixer>>,
    convert: fn(f32) -> T,
) -> impl FnMut(&mut [T], &cpal::OutputCallbackInfo) + Send + 'static {
    let mixer = Arc::clone(mixer);
    let mut scratch: Vec<f32> = Vec::new();
    move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
        convert_block(&mixer, &mut scratch, data, convert);
    }
}

/// The body of [`converting`]: one block of the mixer, converted into `data`.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn convert_block<T: Copy>(
    mixer: &Mutex<super::mix::Mixer>,
    scratch: &mut Vec<f32>,
    data: &mut [T],
    convert: fn(f32) -> T,
) {
    scratch.clear();
    scratch.resize(data.len(), 0.0);
    render_into(mixer, scratch);
    for (out, v) in data.iter_mut().zip(scratch.iter()) {
        *out = convert(*v);
    }
}

/// A sample to a finite value in -1 to 1 (NaN is silence).
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn unit(v: f32) -> f64 {
    if v.is_finite() {
        f64::from(v.clamp(-1.0, 1.0))
    } else {
        0.0
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn to_i16(v: f32) -> i16 {
    (unit(v) * f64::from(i16::MAX)).round() as i16
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn to_u16(v: f32) -> u16 {
    ((unit(v) * f64::from(i16::MAX)).round() as i32 + 32768) as u16
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn to_i32(v: f32) -> i32 {
    (unit(v) * f64::from(i32::MAX)).round() as i32
}

/// The browser's Web Audio: a context, a master gain, a gain node per bus between the voices
/// and the master, and a node chain per cue; a music voice is a gain node the window feeds
/// buffer sources piece by piece. The browser mixes, resamples (a buffer keeps its own rate)
/// and starts each source on time.
#[cfg(target_arch = "wasm32")]
pub struct WebAudio {
    context: web_sys::AudioContext,
    master: web_sys::GainNode,
    /// A gain node per bus, into the master.
    buses: std::cell::RefCell<std::collections::HashMap<String, web_sys::GainNode>>,
    /// The music voices: their gain node, the sources keeping them sounding and when the last
    /// of them ends.
    music: std::cell::RefCell<std::collections::HashMap<u64, MusicNodes>>,
    /// The bus each bus feeds, as the window last said of it.
    parents: std::cell::RefCell<std::collections::HashMap<String, Option<String>>>,
    /// The loop voices: an engine loop's or a tyre loop's nodes.
    loops: std::cell::RefCell<std::collections::HashMap<u64, LoopNodes>>,
}

/// A loop voice's nodes in the browser: the looping source (so its rate can move and it can
/// be ended), the air, the gain and the panner; the sample it plays.
#[cfg(target_arch = "wasm32")]
#[derive(Clone)]
struct LoopNodes {
    source: web_sys::AudioBufferSourceNode,
    filter: web_sys::BiquadFilterNode,
    gain: web_sys::GainNode,
    panner: web_sys::StereoPannerNode,
    sample: Arc<Sample>,
}

/// A music voice's nodes in the browser.
#[cfg(target_arch = "wasm32")]
struct MusicNodes {
    gain: web_sys::GainNode,
    /// The air of the voice: open (at the top of the band) until an ambience layer's place
    /// asks for a cutoff.
    filter: web_sys::BiquadFilterNode,
    /// The sources started, and when each ends on the context's clock.
    sources: Vec<(web_sys::AudioBufferSourceNode, f64)>,
}

/// Where the low-pass of a music voice stands when none is asked: near the top of the band,
/// where it colours nothing (a biquad filter's frequency is at most the Nyquist rate).
#[cfg(target_arch = "wasm32")]
const MUSIC_OPEN_HZ: f32 = 18_000.0;

#[cfg(target_arch = "wasm32")]
impl WebAudio {
    /// A context and its master gain; `resume` must follow a click or a key press before
    /// the browser lets it sound ([`WebAudio::resume`]).
    pub fn new() -> Result<WebAudio, String> {
        let context =
            web_sys::AudioContext::new().map_err(|_| "Web Audio is not available".to_owned())?;
        let master = context
            .create_gain()
            .map_err(|_| "Web Audio gives no gain node".to_owned())?;
        master
            .connect_with_audio_node(&context.destination())
            .map_err(|_| "Web Audio's output cannot be reached".to_owned())?;
        Ok(WebAudio {
            context,
            master,
            buses: std::cell::RefCell::new(std::collections::HashMap::new()),
            music: std::cell::RefCell::new(std::collections::HashMap::new()),
            parents: std::cell::RefCell::new(std::collections::HashMap::new()),
            loops: std::cell::RefCell::new(std::collections::HashMap::new()),
        })
    }

    /// Asks the browser to let the context sound (it waits for the user's first click or
    /// key); `true` when it is running or will be.
    pub fn resume(&self) -> bool {
        self.context.resume().is_ok() || self.context.state() == web_sys::AudioContextState::Running
    }

    /// The master gain, 0 to 1.
    pub fn set_master(&self, gain: f32) {
        self.master.gain().set_value(gain.clamp(0.0, 1.0));
    }

    /// The gain node of the bus `bus`, made on first use and wired into the bus it feeds
    /// (`None`: the master), whose node is made first.
    fn bus_node(&self, bus: &str, parent: Option<&str>) -> Option<web_sys::GainNode> {
        if let Some(node) = self.buses.borrow().get(bus) {
            return Some(node.clone());
        }
        let out = match parent {
            Some(parent) => self.bus_node(parent, self.parent_of(parent).as_deref())?,
            None => self.master.clone(),
        };
        let node = self.context.create_gain().ok()?;
        node.connect_with_audio_node(&out).ok()?;
        self.buses.borrow_mut().insert(bus.to_owned(), node.clone());
        Some(node)
    }

    /// The bus `bus` feeds, as the window last said of it.
    fn parent_of(&self, bus: &str) -> Option<String> {
        self.parents.borrow().get(bus).cloned().flatten()
    }

    /// Starts the loop voice `voice` with `sample` on `bus`: the source loops the whole
    /// sample from now (source -> the air -> the gain -> the panner -> the bus).
    fn start_loop(&self, voice: u64, sample: &Arc<Sample>, bus: &str) -> Option<()> {
        let frames = u32::try_from(sample.frames()).unwrap_or(u32::MAX);
        let channels = u32::try_from(sample.channels.len().clamp(1, 2)).unwrap_or(1);
        let buffer = self
            .context
            .create_buffer(channels, frames, sample.rate_hz as f32)
            .ok()?;
        for (index, data) in sample.channels.iter().take(2).enumerate() {
            buffer.copy_to_channel(data.as_slice(), index as i32).ok()?;
        }
        let source = self.context.create_buffer_source().ok()?;
        let filter = self.context.create_biquad_filter().ok()?;
        let gain = self.context.create_gain().ok()?;
        let panner = self.context.create_stereo_panner().ok()?;
        source.set_buffer(Some(&buffer));
        source.set_loop(true);
        // The air: a second-order low-pass, flat to its cutoff (Butterworth: Q of 0.707).
        filter.set_type(web_sys::BiquadFilterType::Lowpass);
        filter.q().set_value(std::f32::consts::FRAC_1_SQRT_2);
        filter
            .frequency()
            .set_value(MUSIC_OPEN_HZ.min(self.context.sample_rate() * 0.45));
        gain.gain().set_value(0.0);
        let out = self
            .bus_node(bus, self.parent_of(bus).as_deref())
            .unwrap_or_else(|| self.master.clone());
        if source.connect_with_audio_node(&filter).is_err()
            || filter.connect_with_audio_node(&gain).is_err()
            || gain.connect_with_audio_node(&panner).is_err()
            || panner.connect_with_audio_node(&out).is_err()
            || source.start().is_err()
        {
            return None;
        }
        self.loops.borrow_mut().insert(
            voice,
            LoopNodes {
                source,
                filter,
                gain,
                panner,
                sample: Arc::clone(sample),
            },
        );
        Some(())
    }
}

#[cfg(target_arch = "wasm32")]
impl Backend for WebAudio {
    fn name(&self) -> &'static str {
        "webaudio"
    }

    fn now_s(&self) -> f64 {
        self.context.current_time()
    }

    fn resume(&mut self) {
        WebAudio::resume(self);
    }

    fn play(&mut self, cue: Cue) {
        let Cue {
            sample,
            when_s,
            gain,
            pan,
            lowpass_hz,
            rate,
            bus,
        } = cue;
        let frames = u32::try_from(sample.frames()).unwrap_or(u32::MAX);
        let channels = u32::try_from(sample.channels.len().clamp(1, 2)).unwrap_or(1);
        let Ok(buffer) = self
            .context
            .create_buffer(channels, frames, sample.rate_hz as f32)
        else {
            return;
        };
        for (index, data) in sample.channels.iter().take(2).enumerate() {
            if buffer
                .copy_to_channel(data.as_slice(), index as i32)
                .is_err()
            {
                return;
            }
        }
        let (Ok(source), Ok(node_gain), Ok(panner)) = (
            self.context.create_buffer_source(),
            self.context.create_gain(),
            self.context.create_stereo_panner(),
        ) else {
            return;
        };
        source.set_buffer(Some(&buffer));
        source.set_loop(false);
        source.playback_rate().set_value(rate.clamp(0.25, 4.0));
        node_gain.gain().set_value(gain.clamp(0.0, 4.0));
        panner.pan().set_value(pan.clamp(-1.0, 1.0));
        // The air: a second-order low-pass, flat to its cutoff (Butterworth: Q of 0.707).
        let filter = lowpass_hz
            .filter(|hz| hz.is_finite() && *hz > 0.0)
            .and_then(|hz| {
                let node = self.context.create_biquad_filter().ok()?;
                node.set_type(web_sys::BiquadFilterType::Lowpass);
                node.frequency().set_value(hz);
                node.q().set_value(std::f32::consts::FRAC_1_SQRT_2);
                Some(node)
            });
        // source -> gain -> (the air) -> panner -> the bus -> master.
        let out = self
            .bus_node(&bus, self.parent_of(&bus).as_deref())
            .unwrap_or_else(|| self.master.clone());
        let mut wired = source.connect_with_audio_node(&node_gain).is_ok();
        wired &= match &filter {
            Some(filter) => {
                node_gain.connect_with_audio_node(filter).is_ok()
                    && filter.connect_with_audio_node(&panner).is_ok()
            }
            None => node_gain.connect_with_audio_node(&panner).is_ok(),
        };
        if !wired || panner.connect_with_audio_node(&out).is_err() {
            return;
        }
        let start = when_s.max(self.context.current_time());
        let _ = source.start_with_when(start);
    }

    fn set_bus(&mut self, bus: &str, gain: f32, parent: Option<&str>) {
        // Smooth over ten milliseconds: a fade moves it every frame.
        if let Some(node) = self.bus_node(bus, parent) {
            self.parents
                .borrow_mut()
                .insert(bus.to_owned(), parent.map(str::to_owned));
            let _ = node.gain().set_target_at_time(
                gain.clamp(0.0, 4.0),
                self.context.current_time(),
                0.01,
            );
        }
    }

    fn play_music(&mut self, start: MusicStart<'_>) {
        let (Ok(gain), Ok(filter)) = (
            self.context.create_gain(),
            self.context.create_biquad_filter(),
        ) else {
            return;
        };
        gain.gain().set_value(start.gain.clamp(0.0, 4.0));
        // The air: a second-order low-pass, flat to its cutoff (Butterworth: Q of 0.707).
        filter.set_type(web_sys::BiquadFilterType::Lowpass);
        filter.q().set_value(std::f32::consts::FRAC_1_SQRT_2);
        filter
            .frequency()
            .set_value(MUSIC_OPEN_HZ.min(self.context.sample_rate() * 0.45));
        let out = self
            .bus_node(start.bus, self.parent_of(start.bus).as_deref())
            .unwrap_or_else(|| self.master.clone());
        // The sources -> the air -> the gain -> the bus -> the master.
        if filter.connect_with_audio_node(&gain).is_err()
            || gain.connect_with_audio_node(&out).is_err()
        {
            return;
        }
        self.music.borrow_mut().insert(
            start.voice,
            MusicNodes {
                gain,
                filter,
                sources: Vec::new(),
            },
        );
    }

    fn feed_music(&mut self, piece: MusicPiece) {
        let channels = piece.channels.len().clamp(1, 2);
        let frames = u32::try_from(piece.channels.first().map_or(0, Vec::len)).unwrap_or(u32::MAX);
        if frames == 0 {
            return;
        }
        let Ok(buffer) = self
            .context
            .create_buffer(channels as u32, frames, piece.rate_hz as f32)
        else {
            return;
        };
        for (index, data) in piece.channels.iter().take(2).enumerate() {
            if buffer.copy_to_channel(data, index as i32).is_err() {
                return;
            }
        }
        let Ok(source) = self.context.create_buffer_source() else {
            return;
        };
        source.set_buffer(Some(&buffer));
        let mut music = self.music.borrow_mut();
        let Some(nodes) = music.get_mut(&piece.voice) else {
            return;
        };
        if source.connect_with_audio_node(&nodes.filter).is_err() {
            return;
        }
        let now = self.context.current_time();
        let start = piece.when_s.max(now);
        if source.start_with_when(start).is_err() {
            return;
        }
        let end = start + f64::from(frames) / f64::from(piece.rate_hz.max(1));
        nodes.sources.push((source, end));
        // What ended is let go of.
        let before = now - 1.0;
        nodes.sources.retain(|(_, end)| *end > before);
    }

    fn set_music_gain(&mut self, voice: u64, gain: f32) {
        if let Some(nodes) = self.music.borrow().get(&voice) {
            // Smooth over twenty milliseconds: a crossfade moves it every frame.
            let _ = nodes.gain.gain().set_target_at_time(
                gain.clamp(0.0, 4.0),
                self.context.current_time(),
                0.02,
            );
        }
    }

    fn set_music_lowpass(&mut self, voice: u64, lowpass_hz: Option<f32>) {
        let top = MUSIC_OPEN_HZ.min(self.context.sample_rate() * 0.45);
        let hz = lowpass_hz
            .filter(|hz| hz.is_finite() && *hz > 0.0)
            .unwrap_or(top)
            .min(top);
        if let Some(nodes) = self.music.borrow().get(&voice) {
            // Smooth over twenty milliseconds: a crossfade moves it every frame.
            let _ =
                nodes
                    .filter
                    .frequency()
                    .set_target_at_time(hz, self.context.current_time(), 0.02);
        }
    }

    fn set_loop(&mut self, loop_: LoopVoice<'_>) {
        // A new sample starts the voice over; the same sample, or none, moves the voice on.
        let replace = match loop_.sample.as_ref() {
            Some(sample) => self
                .loops
                .borrow()
                .get(&loop_.voice)
                .is_none_or(|nodes| !Arc::ptr_eq(&nodes.sample, sample)),
            None => false,
        };
        if replace && let Some(sample) = loop_.sample.as_ref() {
            self.stop_loop(loop_.voice);
            if self.start_loop(loop_.voice, sample, loop_.bus).is_none() {
                return;
            }
        }
        let Some(nodes) = self.loops.borrow().get(&loop_.voice).cloned() else {
            return;
        };
        // Smooth over twenty milliseconds: the engine's speed and load move these every frame.
        let now = self.context.current_time();
        let top = MUSIC_OPEN_HZ.min(self.context.sample_rate() * 0.45);
        let hz = loop_
            .lowpass_hz
            .filter(|hz| hz.is_finite() && *hz > 0.0)
            .unwrap_or(top)
            .min(top);
        let _ = nodes
            .gain
            .gain()
            .set_target_at_time(loop_.gain.clamp(0.0, 4.0), now, 0.02);
        let _ = nodes.filter.frequency().set_target_at_time(hz, now, 0.02);
        let _ = nodes
            .panner
            .pan()
            .set_target_at_time(loop_.pan.clamp(-1.0, 1.0), now, 0.02);
        let _ =
            nodes
                .source
                .playback_rate()
                .set_target_at_time(loop_.rate.clamp(0.25, 4.0), now, 0.02);
    }

    // web-sys marks `stop` deprecated without giving another binding for it.
    #[allow(deprecated)]
    fn stop_loop(&mut self, voice: u64) {
        if let Some(nodes) = self.loops.borrow_mut().remove(&voice) {
            let _ = nodes.source.stop();
            let _ = nodes.source.disconnect();
            let _ = nodes.filter.disconnect();
            let _ = nodes.gain.disconnect();
            let _ = nodes.panner.disconnect();
        }
    }

    // web-sys marks `stop` deprecated without giving another binding for it.
    #[allow(deprecated)]
    fn stop_music(&mut self, voice: u64) {
        if let Some(nodes) = self.music.borrow_mut().remove(&voice) {
            for (source, _) in nodes.sources {
                let _ = source.stop();
                let _ = source.disconnect();
            }
            let _ = nodes.gain.disconnect();
            let _ = nodes.filter.disconnect();
        }
    }
}

/// A speaker through cpal: the default output device at its own format, mixed by
/// [`super::mix::Mixer`] in the stream's callback. The clock is the time since the stream
/// started.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
pub struct Cpal {
    /// Kept alive: dropping the stream stops the sound.
    _stream: cpal::Stream,
    mixer: Arc<Mutex<super::mix::Mixer>>,
    started: Instant,
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
impl Cpal {
    /// The default output device, playing; the error says why there is none.
    pub fn new() -> Result<Cpal, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no output device".to_owned())?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("the output device has no format: {e}"))?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let mixer = Arc::new(Mutex::new(super::mix::Mixer::new(
            config.sample_rate,
            config.channels,
        )));
        let told = Arc::new(Mutex::new(false));
        // A stream error (a device that went away, an xrun) is told once and the stream
        // goes on: the mixer keeps the clock, the speaker is silent until the device is back.
        let error = {
            let told = Arc::clone(&told);
            move |e: cpal::Error| {
                if let Ok(mut told) = told.lock()
                    && !*told
                {
                    *told = true;
                    crate::say!(
                        "sound: the output device went wrong, silence until it is back: {e}"
                    );
                }
            }
        };
        let stream = match format {
            cpal::SampleFormat::F32 => {
                let mixer = Arc::clone(&mixer);
                device.build_output_stream(
                    config,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        render_into(&mixer, data);
                    },
                    error,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                device.build_output_stream(config, converting(&mixer, to_i16), error, None)
            }
            cpal::SampleFormat::U16 => {
                device.build_output_stream(config, converting(&mixer, to_u16), error, None)
            }
            cpal::SampleFormat::I32 => {
                device.build_output_stream(config, converting(&mixer, to_i32), error, None)
            }
            other => {
                return Err(format!(
                    "the output device's sample format {other:?} is not supported \
                     (f32, i16, u16 and i32 are)"
                ));
            }
        }
        .map_err(|e| format!("the output device cannot be opened: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("the output device does not play: {e}"))?;
        Ok(Cpal {
            _stream: stream,
            mixer,
            started: Instant::now(),
        })
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
impl Backend for Cpal {
    fn name(&self) -> &'static str {
        "cpal"
    }

    fn now_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn play(&mut self, cue: Cue) {
        use super::mix::{Source, Voice, air_of};
        let Ok(mut mixer) = self.mixer.lock() else {
            return;
        };
        let wait_s = (cue.when_s - self.now_s()).max(0.0);
        let rate_hz = mixer.rate_hz();
        mixer.push(
            &cue.bus,
            Voice {
                id: 0,
                source: Source::Sample(cue.sample),
                at: 0.0,
                step: 0.0,
                wait: (wait_s * f64::from(rate_hz)) as u64,
                gain: cue.gain,
                pan: cue.pan,
                air: air_of(cue.lowpass_hz, rate_hz),
                rate: cue.rate,
                bus: 0,
                loop_: false,
                done: false,
            },
        );
    }

    fn set_bus(&mut self, bus: &str, gain: f32, parent: Option<&str>) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.set_bus(bus, gain, parent);
        }
    }

    fn play_music(&mut self, start: MusicStart<'_>) {
        use super::mix::{Source, Voice};
        let Ok(mut mixer) = self.mixer.lock() else {
            return;
        };
        let wait_s = (start.when_s - self.now_s()).max(0.0);
        let rate_hz = mixer.rate_hz();
        mixer.push(
            start.bus,
            Voice {
                id: start.voice,
                source: Source::Stream(start.stream),
                at: start.at_frame as f64,
                step: 0.0,
                wait: (wait_s * f64::from(rate_hz)) as u64,
                gain: start.gain,
                pan: 0.0,
                air: None,
                rate: 1.0,
                bus: 0,
                loop_: start.loop_,
                done: false,
            },
        );
    }

    fn set_music_gain(&mut self, voice: u64, gain: f32) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.set_gain(voice, gain);
        }
    }

    fn set_music_lowpass(&mut self, voice: u64, lowpass_hz: Option<f32>) {
        if let Ok(mut mixer) = self.mixer.lock() {
            let rate_hz = mixer.rate_hz();
            mixer.set_lowpass(voice, lowpass_hz, rate_hz);
        }
    }

    fn set_loop(&mut self, loop_: LoopVoice<'_>) {
        use super::mix::{Source, Voice, air_of};
        let Ok(mut mixer) = self.mixer.lock() else {
            return;
        };
        let rate_hz = mixer.rate_hz();
        // A sample given: the voice starts over with it, unless it is the one it has (then it
        // goes on where it is). None: it moves on.
        let same = mixer.voice_plays(loop_.voice, loop_.sample.as_ref());
        if let Some(sample) = loop_.sample.clone().filter(|_| !same) {
            mixer.stop(loop_.voice);
            mixer.push(
                loop_.bus,
                Voice {
                    id: loop_.voice,
                    source: Source::Sample(sample),
                    at: 0.0,
                    step: 0.0,
                    wait: 0,
                    gain: loop_.gain,
                    pan: loop_.pan,
                    air: air_of(loop_.lowpass_hz, rate_hz),
                    rate: loop_.rate,
                    bus: 0,
                    loop_: true,
                    done: false,
                },
            );
        } else {
            mixer.set_loop(&loop_, rate_hz);
        }
    }

    fn stop_loop(&mut self, voice: u64) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.stop(voice);
        }
    }

    fn stop_music(&mut self, voice: u64) {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.stop(voice);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), feature = "native-audio"))]
mod tests {
    use super::*;

    #[test]
    fn samples_convert_to_the_devices_formats() {
        assert_eq!((to_i16(0.0), to_i16(1.0), to_i16(-1.0)), (0, 32767, -32767));
        assert_eq!(
            (to_i16(5.0), to_i16(f32::NAN), to_i16(f32::INFINITY)),
            (32767, 0, 0)
        );
        assert_eq!((to_u16(0.0), to_u16(1.0), to_u16(-1.0)), (32768, 65535, 1));
        assert_eq!(to_u16(f32::NAN), 32768);
        assert_eq!(
            (to_i32(0.0), to_i32(1.0), to_i32(-2.0)),
            (0, i32::MAX, -i32::MAX)
        );
    }

    /// A vehicle's engine loop plays for real, through the path the speaker's callback
    /// takes (`render_into`): the mixer of `mix`'s test, rendered through its lock
    /// (`design/sound.md`, *Engines*).
    #[test]
    fn an_engine_loop_plays_through_the_speakers_path() {
        use super::super::mix::{crossings, engine_loop_mixer};
        let mixer = engine_loop_mixer(1.25, None, 1.0);
        let mut out = vec![0.0f32; 2 * 19_200];
        let guard = Arc::new(Mutex::new(mixer));
        render_into(&guard, &mut out);
        let left: Vec<f32> = out.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        assert_eq!(crossings(&left), 200, "500 Hz over 0.4 s");
    }

    #[test]
    fn a_block_converts_and_a_poisoned_mixer_is_silent() {
        use super::super::mix::{Source, Voice};
        let mixer = Arc::new(Mutex::new(super::super::mix::Mixer::new(10, 2)));
        if let Ok(mut m) = mixer.lock() {
            m.push(
                "master",
                Voice {
                    id: 0,
                    source: Source::Sample(Arc::new(Sample::mono("a", 10, vec![0.5; 4]))),
                    at: 0.0,
                    step: 0.0,
                    wait: 0,
                    gain: 1.0,
                    pan: -1.0,
                    air: None,
                    rate: 1.0,
                    bus: 0,
                    loop_: false,
                    done: false,
                },
            );
        }
        let mut scratch = Vec::new();
        let mut out = [7i16; 4];
        convert_block(&mixer, &mut scratch, &mut out, to_i16);
        assert_eq!(out, [16384, 0, 16384, 0]);
        let poisoner = Arc::clone(&mixer);
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock();
            std::panic::resume_unwind(Box::new("poison"));
        })
        .join();
        let mut out = [7u16; 4];
        convert_block(&mixer, &mut scratch, &mut out, to_u16);
        assert_eq!(out, [32768; 4]);
        let mut f = [1.0f32; 4];
        render_into(&mixer, &mut f);
        assert_eq!(f, [0.0; 4]);
    }
}
