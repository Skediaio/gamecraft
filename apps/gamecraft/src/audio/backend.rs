//! How a cue reaches a speaker: the browser's Web Audio, a speaker through `cpal` (the cargo
//! feature `native-audio`), or nothing ([`NullBackend`]: tests, and a build without an output).
//! The window computes what to play and when before any of them is asked
//! ([`super::Audio`]): a backend only plays a [`Cue`], a sample at a time, a gain, a pan, a
//! low-pass and a rate.

use std::sync::Arc;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
use std::sync::Mutex;
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
use std::time::Instant;

use super::sample::Sample;

/// Most samples sounding at once through the native mixer; a cue beyond them is left out.
pub const MAX_VOICES: usize = 48;

/// One voice asked of a [`Backend`]: a sample at a time, at a gain, from a side, through the
/// air's low-pass, at a rate.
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
}

impl Cue {
    /// The cue of `sample` at `when_s`, `gain` and `pan`, as it is: no filter, its own rate.
    pub fn plain(sample: Arc<Sample>, when_s: f64, gain: f32, pan: f32) -> Cue {
        Cue {
            sample,
            when_s,
            gain,
            pan,
            lowpass_hz: None,
            rate: 1.0,
        }
    }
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
        self.played.push(Played {
            sample: cue.sample.name.clone(),
            when_s: cue.when_s,
            gain: cue.gain,
            pan: cue.pan,
            lowpass_hz: cue.lowpass_hz,
            rate: cue.rate,
        });
    }

    fn played(&self) -> &[Played] {
        &self.played
    }

    fn clear(&mut self) {
        self.played.clear();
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
fn render_into(mixer: &Mutex<Mixer>, data: &mut [f32]) {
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
    mixer: &Arc<Mutex<Mixer>>,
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
    mixer: &Mutex<Mixer>,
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

/// Equal-power gains of a pan from -1 (left) to 1 (right).
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// The browser's Web Audio: a context, a master gain, and a node chain per cue. The browser
/// mixes, resamples (a buffer keeps its own rate) and starts each source on time.
#[cfg(target_arch = "wasm32")]
pub struct WebAudio {
    context: web_sys::AudioContext,
    master: web_sys::GainNode,
}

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
        Ok(WebAudio { context, master })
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
        // source -> gain -> (the air) -> panner -> master.
        let mut wired = source.connect_with_audio_node(&node_gain).is_ok();
        wired &= match &filter {
            Some(filter) => {
                node_gain.connect_with_audio_node(filter).is_ok()
                    && filter.connect_with_audio_node(&panner).is_ok()
            }
            None => node_gain.connect_with_audio_node(&panner).is_ok(),
        };
        if !wired || panner.connect_with_audio_node(&self.master).is_err() {
            return;
        }
        let start = when_s.max(self.context.current_time());
        let _ = source.start_with_when(start);
    }
}

/// A speaker through cpal: the default output device at its own format, mixed by
/// [`Mixer`] in the stream's callback. The clock is the time since the stream started.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
pub struct Cpal {
    /// Kept alive: dropping the stream stops the sound.
    _stream: cpal::Stream,
    mixer: Arc<Mutex<Mixer>>,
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
        let mixer = Arc::new(Mutex::new(Mixer::new(config.sample_rate, config.channels)));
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
                    eprintln!("sound: the output device went wrong, silence until it is back: {e}");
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
        let Ok(mut mixer) = self.mixer.lock() else {
            return;
        };
        let wait_s = (cue.when_s - self.now_s()).max(0.0);
        let rate_hz = mixer.rate_hz;
        mixer.push(Voice {
            sample: cue.sample,
            at: 0.0,
            step: 0.0,
            wait: (wait_s * f64::from(rate_hz)) as u64,
            gain: cue.gain,
            pan: cue.pan,
            // Per channel, two one-pole sections at 1.55 times the cutoff: -3 dB there and
            // 12 dB an octave beyond, as the browser's second-order filter.
            air: cue
                .lowpass_hz
                .filter(|hz| hz.is_finite() && *hz > 0.0)
                .map(|hz| [AirFilter::new(hz, rate_hz), AirFilter::new(hz, rate_hz)]),
            rate: cue.rate.clamp(0.25, 4.0),
        });
    }
}

/// One sample sounding in the [`Mixer`].
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
struct Voice {
    sample: Arc<Sample>,
    /// Where it is, in frames of the sample.
    at: f64,
    /// Frames of the sample per frame of the output (set when pushed: the rates' ratio).
    step: f64,
    /// Frames of the output to wait before it starts.
    wait: u64,
    gain: f32,
    pan: f32,
    /// The air's low-pass through the voice, per channel, if any.
    air: Option<[AirFilter; 2]>,
    /// The rate the file plays at.
    rate: f32,
}

/// Two one-pole low-pass sections in cascade at `cutoff_hz / 1.55`: -3 dB at `cutoff_hz`
/// and 12 dB an octave beyond, the native form of a cue's `lowpass_hz`.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
struct AirFilter {
    a: f32,
    y1: f32,
    y2: f32,
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
impl AirFilter {
    fn new(cutoff_hz: f32, rate_hz: u32) -> AirFilter {
        let a =
            1.0 - (-2.0 * std::f32::consts::PI * cutoff_hz / rate_hz.max(1) as f32 * 0.6436).exp();
        AirFilter {
            a: a.clamp(0.0, 1.0),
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

/// The native mixer: sums its voices into interleaved frames, resampling each voice linearly
/// (a sample keeps its own rate) and panning it with equal power. Of more than two output
/// channels only the first two sound.
#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
pub struct Mixer {
    /// Frames a second of the output.
    rate_hz: u32,
    /// Channels of the output, interleaved.
    channels: u16,
    voices: Vec<Voice>,
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native-audio"))]
impl Mixer {
    /// An empty mixer for a stream of `rate_hz` hertz and `channels` channels.
    pub fn new(rate_hz: u32, channels: u16) -> Mixer {
        Mixer {
            rate_hz: rate_hz.max(1),
            channels: channels.max(1),
            voices: Vec::new(),
        }
    }

    /// A voice to play; `step` follows from the sample's rate. Beyond [`MAX_VOICES`] the
    /// oldest voice makes way for it.
    fn push(&mut self, mut voice: Voice) {
        voice.step = f64::from(voice.sample.rate_hz) / f64::from(self.rate_hz);
        if voice.step <= 0.0 || !voice.step.is_finite() {
            return;
        }
        voice.step *= f64::from(voice.rate);
        if self.voices.len() >= MAX_VOICES {
            self.voices.remove(0);
        }
        self.voices.push(voice);
    }

    /// Adds what is due to the interleaved `out` (zeroed first) and moves the voices on.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let channels = usize::from(self.channels);
        let frames = out.len() / channels;
        for frame in 0..frames {
            let (mut left, mut right) = (0.0f32, 0.0f32);
            for voice in &mut self.voices {
                if voice.wait > 0 {
                    voice.wait -= 1;
                    continue;
                }
                let (l, r) = voice.sample.at(voice.at as usize);
                voice.at += voice.step;
                let (l, r) = match voice.air.as_mut() {
                    Some([left_air, right_air]) => (left_air.feed(l), right_air.feed(r)),
                    None => (l, r),
                };
                let (gl, gr) = pan_gains(voice.pan);
                left += l * gl * voice.gain;
                right += r * gr * voice.gain;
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
        self.voices.retain(|v| v.at < v.sample.frames() as f64);
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), feature = "native-audio"))]
mod tests {
    use super::*;

    #[test]
    fn the_mixer_sums_resamples_and_pans() {
        let a = Arc::new(Sample::mono("a", 10, vec![0.5, 0.5, 0.5, 0.5]));
        let b = Arc::new(Sample::mono("b", 20, vec![-0.25, -0.25]));
        let mut mixer = Mixer::new(20, 2);
        mixer.push(Voice {
            sample: a,
            at: 0.0,
            step: 0.0,
            wait: 0,
            gain: 1.0,
            pan: -1.0,
            air: None,
            rate: 1.0,
        });
        mixer.push(Voice {
            sample: b,
            at: 0.0,
            step: 0.0,
            wait: 2,
            gain: 1.0,
            pan: 1.0,
            air: None,
            rate: 1.0,
        });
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

    #[test]
    fn a_block_converts_and_a_poisoned_mixer_is_silent() {
        let mixer = Arc::new(Mutex::new(Mixer::new(10, 2)));
        if let Ok(mut m) = mixer.lock() {
            m.push(Voice {
                sample: Arc::new(Sample::mono("a", 10, vec![0.5; 4])),
                at: 0.0,
                step: 0.0,
                wait: 0,
                gain: 1.0,
                pan: -1.0,
                air: None,
                rate: 1.0,
            });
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
