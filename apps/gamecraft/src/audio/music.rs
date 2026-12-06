//! Music in the window (`docs/design/sound.md`, *Music and the mixer*), and its ambience
//! (*Ambience*). The session says what plays (`music.state`: the track, how far it is, the
//! crossfade under way) and the window follows it with voices: each a track decoded ahead
//! ([`stream`]) and started where the session says it is, its gain moved by the crossfade.
//! The ambience is followed the same way (`audio.ambience.state`): a layer whose share is
//! above 0 is a voice looping its files, at its volume times its share. Natively the mixer
//! reads the stream; in the browser the window hands the backend pieces as it decodes them.
//! Nothing here is in any state hash: a listener's ears are not the world.

use super::backend::{Backend, MusicPiece, MusicStart};
use super::stream::{DECODE_BUDGET_FRAMES, LOOKAHEAD_S, Shared, TrackBuffer, share, with_buffer};
use gamecraft_project::AmbienceLayer;
use gamecraft_world::{World, mixer::Track};
use serde_json::Value;
use std::collections::HashMap;

/// Frames handed to a backend that mixes itself at most per piece: about a second.
pub const PIECE_FRAMES: u64 = 48_000;

/// Reads the bytes of a track's file, by its path under `assets/`.
pub type Loader = Box<dyn FnMut(&str) -> Result<Vec<u8>, String> + Send>;

/// The music that plays, following the session.
#[derive(Default)]
pub struct Music {
    /// The voices: the track that comes and the one that goes.
    voices: Vec<Voice>,
    next_id: u64,
    /// Reads a track's files; `None` reads nothing (a build without a pack).
    loader: Option<Loader>,
    /// What could not be read, each once per track.
    problems: Vec<String>,
    told: Vec<String>,
}

/// A voice to start: the track, where it is, whether it is the one that comes, and the
/// crossfade's share it starts at.
struct NewVoice<'a> {
    id: &'a str,
    position_s: f64,
    incoming: bool,
    crossfade: f64,
}

/// One track sounding.
#[derive(Debug)]
struct Voice {
    id: u64,
    /// The track's id.
    track: String,
    bus: String,
    buffer: Shared,
    loop_: bool,
    /// The track's own volume, as a gain, and the gain now (with the crossfade's share).
    volume: f32,
    gain: f32,
    /// When the voice was at `start_frame`, on the backend's clock.
    start_backend_s: f64,
    start_frame: u64,
    /// The frame handed to the backend next.
    fed: u64,
    /// Whether it is the track that comes (`true`) or the one that goes.
    incoming: bool,
    /// An ambience layer (looping its files, its gain the session's share) rather than a
    /// track.
    bed: bool,
    /// The low-pass the backend was last asked for this voice, hertz; `None`: none.
    lowpass_hz: Option<f32>,
}

/// An ambience layer as `audio.ambience.state` names it: its share now and where it goes,
/// and how it sounds where the listener stands.
struct HeardLayer {
    name: String,
    gain: f64,
    target: f64,
    /// The volume now, decibels; `None`: the layer's own.
    volume_db: Option<f64>,
    /// The cutoff of its low-pass; `None`: none.
    lowpass_hz: Option<f32>,
}

/// What a stream is in the problems told: a track's music or a layer's ambience.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Track,
    Layer,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Track => "track",
            Kind::Layer => "layer",
        }
    }

    /// `the music of the track` or `the ambience of the layer`.
    fn of(self) -> &'static str {
        match self {
            Kind::Track => "the music of the track",
            Kind::Layer => "the ambience of the layer",
        }
    }
}

/// What a voice sounds at: its track, its position in seconds and its gain.
#[derive(Clone, Debug, PartialEq)]
pub struct Sounding {
    pub track: String,
    pub bus: String,
    pub position_s: f64,
    pub gain: f32,
    pub loop_: bool,
}

impl Music {
    /// Music that reads no files: every track is a problem, told once.
    pub fn new() -> Music {
        Music::default()
    }

    /// Reads the files of the tracks through `loader` from now on.
    pub fn set_loader(&mut self, loader: Loader) {
        self.loader = Some(loader);
    }

    /// Whether a loader reads the files.
    pub fn has_loader(&self) -> bool {
        self.loader.is_some()
    }

    /// What could not be read or decoded, each once; taken.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// What plays now.
    pub fn sounding(&self, now_s: f64) -> Vec<Sounding> {
        self.voices
            .iter()
            .map(|v| {
                let rate = with_buffer(&v.buffer, |b| b.rate_hz()).unwrap_or(1);
                let at = v.frame_at(now_s, rate);
                let lap = with_buffer(&v.buffer, |b| b.lap_frames()).flatten();
                let within = lap.map_or(at, |lap| at % lap.max(1));
                Sounding {
                    track: v.track.clone(),
                    bus: v.bus.clone(),
                    position_s: within as f64 / f64::from(rate.max(1)),
                    gain: v.gain,
                    loop_: v.loop_,
                }
            })
            .collect()
    }

    /// Forgets every voice (another game, another output).
    pub fn stop_all(&mut self, backend: &mut dyn Backend) {
        for voice in self.voices.drain(..) {
            backend.stop_music(voice.id);
        }
    }

    /// Follows `music.state`: the track that plays is a voice where the session says it is,
    /// the track a crossfade goes from keeps sounding at the crossfade's share, and nothing
    /// else sounds. A track the session plays that is not the world's is a problem, told once.
    pub fn follow(&mut self, state: &Value, world: &World, backend: &mut dyn Backend) {
        let now = backend.now_s();
        let track = state.get("track").and_then(Value::as_str);
        let position_s = state
            .get("position_s")
            .and_then(Value::as_f64)
            .filter(|p| p.is_finite() && *p >= 0.0)
            .unwrap_or(0.0);
        let fade = state.get("fade").filter(|f| f.is_object());
        let from = fade.and_then(|f| f.get("from")).and_then(Value::as_str);
        let from_position_s = fade
            .and_then(|f| f.get("from_position_s"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let outgoing_gain = fade
            .and_then(|f| f.get("outgoing_gain"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let incoming_gain = fade
            .and_then(|f| f.get("incoming_gain"))
            .and_then(Value::as_f64)
            .unwrap_or(1.0);
        let tracks: Vec<&Track> = world
            .audio
            .as_ref()
            .map(|a| a.music.iter().collect())
            .unwrap_or_default();
        // The incoming voice starts where the session says it is.
        if let Some(id) = track {
            let found = self.voices.iter_mut().find(|v| v.incoming && v.track == id);
            match found {
                Some(voice) => voice.gain = voice.volume * clamp01(incoming_gain) as f32,
                None => self.start(
                    NewVoice {
                        id,
                        position_s,
                        incoming: true,
                        crossfade: incoming_gain,
                    },
                    &tracks,
                    now,
                    backend,
                ),
            }
        }
        // The outgoing voice, and nothing else that is a track (the ambience follows its own
        // state).
        let mut stopped = Vec::new();
        for voice in &mut self.voices {
            if voice.bed {
                continue;
            }
            if voice.incoming && Some(voice.track.as_str()) == track {
                continue;
            }
            if Some(voice.track.as_str()) == from && from.is_some() {
                voice.incoming = false;
                voice.gain = voice.volume * clamp01(outgoing_gain) as f32;
            } else {
                stopped.push(voice.id);
            }
        }
        self.stop(&stopped, backend);
        // A crossfade from a track the window did not sound (it was opened mid-fade): where
        // the session says it is.
        if let Some(from) = from
            && !self.voices.iter().any(|v| v.track == from)
        {
            self.start(
                NewVoice {
                    id: from,
                    position_s: from_position_s,
                    incoming: false,
                    crossfade: outgoing_gain,
                },
                &tracks,
                now,
                backend,
            );
        }
        for voice in &self.voices {
            backend.set_music_gain(voice.id, voice.gain);
        }
    }

    /// Starts the track `new` says, as the voice that comes or the one that goes.
    fn start(&mut self, new: NewVoice<'_>, tracks: &[&Track], now: f64, backend: &mut dyn Backend) {
        let NewVoice {
            id,
            position_s,
            incoming,
            crossfade,
        } = new;
        let Some(track) = tracks.iter().find(|t| t.id == id).copied() else {
            self.tell(format!(
                "the track {id:?} plays nowhere: it is not in this world"
            ));
            return;
        };
        let Some(buffer) = self.open(id, &track.files, Kind::Track) else {
            return;
        };
        let rate = buffer.rate_hz();
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let voice = Voice {
            id: self.next_id,
            track: id.to_owned(),
            bus: track.bus_or_music().to_owned(),
            buffer: share(buffer),
            loop_: track.loop_,
            volume: gamecraft_world::mixer::gain_of_db(track.volume_db) as f32,
            gain: gamecraft_world::mixer::gain_of_db(track.volume_db) as f32
                * clamp01(crossfade) as f32,
            start_backend_s: now,
            start_frame: (position_s.max(0.0) * f64::from(rate.max(1))) as u64,
            fed: (position_s.max(0.0) * f64::from(rate.max(1))) as u64,
            incoming,
            bed: false,
            lowpass_hz: None,
        };
        backend.play_music(MusicStart {
            voice: voice.id,
            bus: &voice.bus,
            stream: super::stream::Shared::clone(&voice.buffer),
            at_frame: voice.start_frame,
            when_s: now,
            gain: voice.volume,
            loop_: voice.loop_,
        });
        self.voices.push(voice);
    }

    /// Follows `audio.ambience.state` with the layers `layers` of the pack: a layer whose
    /// share is above 0, or on its way up, is a voice looping its files on its bus, its gain
    /// the layer's volume times its share; one at 0 and going nowhere is stopped. The volume
    /// and the low-pass are those the state gives for where the listener stands (the place's,
    /// moving over a crossfade), the layer's own volume when it gives none. A layer of the
    /// state the pack has not is a problem, told once.
    pub fn follow_ambience(
        &mut self,
        state: &Value,
        layers: &[AmbienceLayer],
        backend: &mut dyn Backend,
    ) {
        let now = backend.now_s();
        let heard: Vec<HeardLayer> = state
            .get("layers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|layer| {
                let number = |field: &str| {
                    layer
                        .get(field)
                        .and_then(Value::as_f64)
                        .map_or(0.0, clamp01)
                };
                Some(HeardLayer {
                    name: layer.get("name")?.as_str()?.to_owned(),
                    gain: number("gain"),
                    target: number("target"),
                    volume_db: layer
                        .get("volume_db")
                        .and_then(Value::as_f64)
                        .filter(|db| db.is_finite()),
                    lowpass_hz: layer
                        .get("lowpass_hz")
                        .and_then(Value::as_f64)
                        .filter(|hz| hz.is_finite() && *hz > 0.0)
                        .map(|hz| hz as f32),
                })
            })
            .collect();
        let mut stopped = Vec::new();
        for layer in &heard {
            let (gain, target) = (layer.gain, layer.target);
            match self
                .voices
                .iter_mut()
                .find(|v| v.bed && v.track == layer.name)
            {
                Some(voice) => {
                    if gain <= 0.0 && target <= 0.0 {
                        stopped.push(voice.id);
                    } else {
                        let volume = layer.volume_db.map_or(voice.volume, |db| {
                            gamecraft_world::mixer::gain_of_db(db) as f32
                        });
                        voice.gain = volume * gain as f32;
                        if voice.lowpass_hz != layer.lowpass_hz {
                            voice.lowpass_hz = layer.lowpass_hz;
                            backend.set_music_lowpass(voice.id, layer.lowpass_hz);
                        }
                    }
                }
                None => {
                    if target > 0.0 || gain > 0.0 {
                        self.start_bed(
                            &layer.name,
                            layers,
                            gain,
                            layer.volume_db,
                            layer.lowpass_hz,
                            now,
                            backend,
                        );
                    }
                }
            }
        }
        // A layer the state no longer names.
        stopped.extend(
            self.voices
                .iter()
                .filter(|v| v.bed && !heard.iter().any(|layer| layer.name == v.track))
                .map(|v| v.id),
        );
        self.stop(&stopped, backend);
        for voice in &self.voices {
            backend.set_music_gain(voice.id, voice.gain);
        }
    }

    /// Starts the ambience layer `name` of `layers` at the share `gain`, from the top of its
    /// files, at the volume `volume_db` of the place (the layer's own when the state gives
    /// none) and through the low-pass `lowpass_hz`.
    #[allow(clippy::too_many_arguments)]
    fn start_bed(
        &mut self,
        name: &str,
        layers: &[AmbienceLayer],
        gain: f64,
        volume_db: Option<f64>,
        lowpass_hz: Option<f32>,
        now: f64,
        backend: &mut dyn Backend,
    ) {
        let Some(layer) = layers.iter().find(|l| l.name == name) else {
            self.tell(format!(
                "the ambience layer {name:?} plays nowhere: the pack has no such layer"
            ));
            return;
        };
        let Some(buffer) = self.open(name, &layer.files, Kind::Layer) else {
            return;
        };
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let own = gamecraft_world::mixer::gain_of_db(layer.volume_db) as f32;
        let volume = volume_db.map_or(own, |db| gamecraft_world::mixer::gain_of_db(db) as f32);
        let voice = Voice {
            id: self.next_id,
            track: name.to_owned(),
            bus: layer.bus_or_default().to_owned(),
            buffer: share(buffer),
            loop_: true,
            volume: own,
            gain: volume * clamp01(gain) as f32,
            start_backend_s: now,
            start_frame: 0,
            fed: 0,
            incoming: false,
            bed: true,
            lowpass_hz,
        };
        backend.play_music(MusicStart {
            voice: voice.id,
            bus: &voice.bus,
            stream: super::stream::Shared::clone(&voice.buffer),
            at_frame: 0,
            when_s: now,
            gain: voice.volume,
            loop_: true,
        });
        backend.set_music_lowpass(voice.id, lowpass_hz);
        self.voices.push(voice);
    }

    /// Reads the files of the track or the ambience layer `id` and opens them as one stream;
    /// what cannot be read or decoded is a problem, told once.
    fn open(&mut self, id: &str, files: &[String], kind: Kind) -> Option<TrackBuffer> {
        let Some(loader) = self.loader.as_mut() else {
            self.tell(format!(
                "the {} {id:?} cannot play: nothing reads its files (no pack is open)",
                kind.as_str()
            ));
            return None;
        };
        let mut read = Vec::with_capacity(files.len());
        for path in files {
            match loader(path) {
                Ok(bytes) => read.push((path.clone(), bytes)),
                Err(e) => {
                    self.tell(format!("{} {id:?} cannot play: {e}", kind.of()));
                    return None;
                }
            }
        }
        match TrackBuffer::open(id, read) {
            Ok(buffer) => Some(buffer),
            Err(e) => {
                self.tell(format!("{} {id:?} cannot play: {e}", kind.of()));
                None
            }
        }
    }

    fn stop(&mut self, ids: &[u64], backend: &mut dyn Backend) {
        self.voices.retain(|v| {
            if ids.contains(&v.id) {
                backend.stop_music(v.id);
                false
            } else {
                true
            }
        });
    }

    fn tell(&mut self, problem: String) {
        if !self.told.contains(&problem) {
            self.told.push(problem.clone());
            self.problems.push(problem);
        }
    }

    /// Decodes ahead of what plays and hands the backend what it does not read itself; the
    /// frames a backend was given are released in the browser.
    pub fn poll(&mut self, backend: &mut dyn Backend) {
        let now = backend.now_s();
        let ids: Vec<u64> = self.voices.iter().map(|v| v.id).collect();
        for id in ids {
            // What became of the voice: a problem (it stops), or whether its track is over.
            let (problem, over) = {
                let Some(voice) = self.voices.iter_mut().find(|v| v.id == id) else {
                    continue;
                };
                let rate = with_buffer(&voice.buffer, |b| b.rate_hz()).unwrap_or(1);
                let at = voice.frame_at(now, rate);
                let lookahead = (LOOKAHEAD_S * f64::from(rate.max(1))) as u64;
                let loop_ = voice.loop_;
                let (buffered, problem) = with_buffer(&voice.buffer, |b| {
                    b.decode_until(at.saturating_add(lookahead), loop_, DECODE_BUDGET_FRAMES);
                    (b.buffered_until(), b.take_problem())
                })
                .unwrap_or((0, None));
                if let Some(problem) = problem {
                    let track = voice.track.clone();
                    let kind = if voice.bed { Kind::Layer } else { Kind::Track };
                    (Some((track, problem, kind)), false)
                } else {
                    // Pieces of at most a second, each where it sounds on the backend's clock.
                    while voice.fed < buffered {
                        let to = (voice.fed + PIECE_FRAMES).min(buffered);
                        let channels = with_buffer(&voice.buffer, |b| b.copy_range(voice.fed, to))
                            .unwrap_or_default();
                        if channels.first().is_none_or(|c| c.is_empty()) {
                            break;
                        }
                        backend.feed_music(MusicPiece {
                            voice: voice.id,
                            rate_hz: rate,
                            at_frame: voice.fed,
                            when_s: voice.when_of(voice.fed, rate),
                            channels,
                        });
                        voice.fed = to;
                    }
                    // The browser's backend has the pieces; the native mixer reads the buffer.
                    #[cfg(target_arch = "wasm32")]
                    {
                        let release = at.saturating_sub(lookahead / 2);
                        let _ = with_buffer(&voice.buffer, |b| b.release(release));
                    }
                    // A track that does not loop is over at its lap's end.
                    let lap = with_buffer(&voice.buffer, |b| b.lap_frames()).flatten();
                    (None, !voice.loop_ && lap.is_some_and(|lap| at >= lap))
                }
            };
            if let Some((track, problem, kind)) = problem {
                self.tell(format!("{} {track:?} stopped: {problem}", kind.of()));
                self.stop(&[id], backend);
            } else if over {
                self.stop(&[id], backend);
            }
        }
    }
}

impl Voice {
    /// The frame the voice is at `now_s` on the backend's clock, at `rate` frames a second.
    fn frame_at(&self, now_s: f64, rate: u32) -> u64 {
        let played = (now_s - self.start_backend_s).max(0.0) * f64::from(rate.max(1));
        self.start_frame.saturating_add(played.max(0.0) as u64)
    }

    /// When the frame `at` sounds, on the backend's clock.
    fn when_of(&self, at: u64, rate: u32) -> f64 {
        let frames = at.saturating_sub(self.start_frame);
        self.start_backend_s + frames as f64 / f64::from(rate.max(1))
    }
}

/// A share between 0 and 1; a number that is not one is 0.
fn clamp01(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// A bus of the world as the session mixes it now (`audio.bus.list`): the window's table of
/// buses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BusMix {
    pub name: String,
    /// The bus's own gain, 0 to 1 (0: silent): its volume with the fade under way.
    pub own: f32,
    /// The bus it feeds; `None` for master.
    pub parent: Option<String>,
    /// The ducks that turn it down: the bus under, and the duck.
    pub ducks: Vec<(String, gamecraft_world::Duck)>,
}

impl BusMix {
    /// The table of a world from `audio.bus.list`'s answer.
    pub fn from_list(list: &Value) -> Vec<BusMix> {
        list.get("buses")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |buses| {
                buses
                    .iter()
                    .filter_map(|bus| {
                        let name = bus.get("name")?.as_str()?.to_owned();
                        let own = match bus.get("level_db") {
                            Some(Value::Null) => 0.0,
                            Some(db) => gamecraft_world::mixer::gain_of_db(
                                db.as_f64().unwrap_or(f64::NEG_INFINITY),
                            ) as f32,
                            None => 1.0,
                        };
                        let parent = match bus.get("parent") {
                            Some(Value::String(p)) => Some(p.clone()),
                            _ => None,
                        };
                        let ducks = bus.get("ducked_by").and_then(Value::as_array).map_or_else(
                            Vec::new,
                            |ducks| {
                                ducks
                                    .iter()
                                    .filter_map(|d| {
                                        Some((
                                            d.get("under")?.as_str()?.to_owned(),
                                            gamecraft_world::Duck {
                                                bus: name.clone(),
                                                under: d.get("under")?.as_str()?.to_owned(),
                                                amount_db: d.get("amount_db")?.as_f64()?,
                                                attack_s: d.get("attack_s")?.as_f64()?,
                                                release_s: d.get("release_s")?.as_f64()?,
                                            },
                                        ))
                                    })
                                    .collect()
                            },
                        );
                        Some(BusMix {
                            name,
                            own,
                            parent,
                            ducks,
                        })
                    })
                    .collect()
            })
    }
}

/// Keeps the buses' sounding times and the ducks' envelopes, frame to frame.
#[derive(Clone, Debug, Default)]
pub struct BusState {
    /// Per bus, until when (the backend's clock) something scheduled on it sounds.
    pub sounding_until: HashMap<String, f64>,
    /// For each bus whose last sound ended since the gains were last asked, when it ended:
    /// a release starts from then, not from when the window notices it.
    ended: HashMap<String, f64>,
    /// Per duck (its bus and the bus under it): since when the one under has sounded, and
    /// (how far down, since when) it went silent.
    ducks: HashMap<(String, String), DuckState>,
}

#[derive(Clone, Copy, Debug, Default)]
struct DuckState {
    loud_since: Option<f64>,
    quiet: Option<(f64, f64)>,
}

impl BusState {
    /// Notes that a sound plays on `bus` until `until_s`.
    pub fn sounds_until(&mut self, bus: &str, until_s: f64) {
        let entry = self.sounding_until.entry(bus.to_owned()).or_insert(0.0);
        *entry = entry.max(until_s);
        self.ended.remove(bus);
    }

    /// The gains of the buses for the backend: each bus's own gain times its player's volume,
    /// less the ducks that hold it, with the bus it feeds; and the sounding times move with
    /// `now_s`. The chain's gain is the backend's (a bus's output passes through the bus it
    /// feeds).
    pub fn gains(
        &mut self,
        mix: &[BusMix],
        player: &HashMap<String, f32>,
        now_s: f64,
    ) -> Vec<(String, f32, Option<String>)> {
        for (bus, until) in &self.sounding_until {
            if *until <= now_s {
                self.ended.insert(bus.clone(), *until);
            }
        }
        self.sounding_until.retain(|_, until| *until > now_s);
        let mut out = Vec::with_capacity(mix.len());
        for bus in mix {
            let mut gain = bus.own * player.get(&bus.name).copied().unwrap_or(1.0);
            for (under, duck) in &bus.ducks {
                let state = self
                    .ducks
                    .entry((bus.name.clone(), under.clone()))
                    .or_default();
                let sounding = self.sounding_until.get(under).is_some_and(|u| *u > now_s);
                let (loud_for, quiet) = match (sounding, state.loud_since) {
                    (true, None) => {
                        state.loud_since = Some(now_s);
                        state.quiet = None;
                        (Some(0.0), None)
                    }
                    (true, Some(since)) => (Some((now_s - since).max(0.0)), None),
                    (false, Some(since)) => {
                        // It went silent (at the time its sound was scheduled to end): the
                        // release starts from where the attack had got to by then.
                        let ended = self.ended.get(under).copied().unwrap_or(now_s);
                        let held = gamecraft_world::mixer::duck_db(
                            duck,
                            Some((ended - since).max(0.0)),
                            None,
                        );
                        state.loud_since = None;
                        state.quiet = Some((held, ended));
                        (None, Some((held, (now_s - ended).max(0.0))))
                    }
                    (false, None) => (
                        None,
                        state
                            .quiet
                            .map(|(held, since)| (held, (now_s - since).max(0.0))),
                    ),
                };
                let down = gamecraft_world::mixer::duck_db(duck, loud_for, quiet);
                if down < 0.0 {
                    gain *= gamecraft_world::mixer::gain_of_db(down) as f32;
                }
            }
            out.push((bus.name.clone(), gain, bus.parent.clone()));
        }
        out
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use crate::audio::backend::{MusicEvent, NullBackend};
    use crate::audio::stream::test_wav_bytes;

    fn world_with(tracks: Vec<Track>) -> World {
        let mut world = World::new("w", 0);
        world.audio = Some(gamecraft_world::Audio {
            music: tracks,
            ..gamecraft_world::Audio::default()
        });
        world.validate().unwrap();
        world
    }

    fn track(id: &str, loop_: bool) -> Track {
        Track {
            id: id.into(),
            files: vec![format!("assets/music/{id}.wav")],
            loop_,
            ..Track::default()
        }
    }

    fn state(track: Option<&str>, position_s: f64, fade: Option<Value>) -> Value {
        serde_json::json!({
            "track": track, "position_s": if track.is_some() { Some(position_s) } else { None },
            "fade": fade,
        })
    }

    fn fade(from: &str, from_position_s: f64, outgoing: f64, incoming: f64) -> Value {
        serde_json::json!({"from": from, "from_position_s": from_position_s,
                           "outgoing_gain": outgoing, "incoming_gain": incoming})
    }

    /// A loader that serves a second of a quiet tone per file (100 frames at 100 hertz).
    fn loader() -> Loader {
        Box::new(|_: &str| Ok(test_wav_bytes(100, &vec![0.25; 100])))
    }

    #[test]
    fn the_window_follows_the_session_starting_where_it_is_and_crossfading() {
        let world = world_with(vec![track("menu", true), track("alarm", false)]);
        let mut backend = NullBackend::new();
        let mut music = Music::new();
        music.set_loader(loader());
        assert!(music.sounding(0.0).is_empty());
        music.follow(&state(None, 0.0, None), &world, &mut backend);
        assert!(backend.music.is_empty());
        // The first track, half a second in: it starts there and at its volume.
        backend.advance_to(10.0);
        music.follow(&state(Some("menu"), 0.5, None), &world, &mut backend);
        assert_eq!(
            backend.music,
            vec![
                MusicEvent::Start {
                    voice: 1,
                    bus: "music".into(),
                    at_frame: 50,
                    when_s: 10.0,
                    gain: 1.0,
                    loop_: true
                },
                MusicEvent::Gain {
                    voice: 1,
                    gain: 1.0
                }
            ]
        );
        assert_eq!(
            music.sounding(10.0),
            vec![Sounding {
                track: "menu".into(),
                bus: "music".into(),
                position_s: 0.5,
                gain: 1.0,
                loop_: true
            }]
        );
        // Polling decodes ahead and hands the pieces over from where it started.
        music.poll(&mut backend);
        // From where it started (frame 50, at 10.0): two laps of the file, 250 frames.
        assert_eq!(
            backend.music.last(),
            Some(&MusicEvent::Piece {
                voice: 1,
                at_frame: 50,
                when_s: 10.0,
                frames: 250
            }),
            "{:?}",
            backend.music
        );
        // A crossfade: the one goes at the outgoing share, the other comes at the incoming.
        backend.advance_to(10.5);
        music.follow(
            &state(Some("alarm"), 0.0, Some(fade("menu", 1.0, 0.707, 0.707))),
            &world,
            &mut backend,
        );
        let sounding = music.sounding(10.5);
        assert_eq!(sounding.len(), 2);
        assert_eq!(sounding[0].track, "menu");
        assert!(
            (sounding[0].gain - 0.707).abs() < 1e-6,
            "{}",
            sounding[0].gain
        );
        assert_eq!(sounding[1].track, "alarm");
        assert!((sounding[1].gain - 0.707).abs() < 1e-6);
        // The fade over: the one that went is stopped.
        music.follow(&state(Some("alarm"), 1.0, None), &world, &mut backend);
        let sounding = music.sounding(10.5);
        assert_eq!(sounding.len(), 1);
        assert_eq!(sounding[0].track, "alarm");
        assert!(backend.music.contains(&MusicEvent::Stop { voice: 1 }));
        // A stop fades the last one out; then nothing.
        music.follow(
            &state(None, 0.0, Some(fade("alarm", 2.0, 1.0, 0.0))),
            &world,
            &mut backend,
        );
        assert_eq!(music.sounding(10.5).len(), 1);
        music.follow(&state(None, 0.0, None), &world, &mut backend);
        assert!(music.sounding(10.5).is_empty());
        // The track the session names that is not the world's: told once.
        music.follow(&state(Some("nope"), 0.0, None), &world, &mut backend);
        music.follow(&state(Some("nope"), 0.0, None), &world, &mut backend);
        let problems = music.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("\"nope\""), "{}", problems[0]);
    }

    /// Two ambience layers of a pack, as its manifest names them: rain at -6 dB on the bus
    /// `ambience`, birds at their own volume.
    fn layers() -> Vec<AmbienceLayer> {
        serde_json::from_str(
            r#"[{"name": "rain", "files": ["assets/s/amb_rain.wav"], "volume_db": -6,
                "bus": "ambience"},
               {"name": "birds", "files": ["assets/s/amb_birds.wav"]}]"#,
        )
        .unwrap()
    }

    #[test]
    fn an_ambience_layer_sounds_at_the_volume_and_the_lowpass_of_its_place() {
        let layers = layers();
        let mut backend = NullBackend::new();
        let mut music = Music::new();
        music.set_loader(loader());
        let layer = |volume_db: f64, lowpass_hz: Option<f64>| {
            serde_json::json!({
                "name": "rain", "gain": 1.0, "target": 1.0, "bus": "ambience",
                "volume_db": volume_db, "lowpass_hz": lowpass_hz, "fade_s": 2.0, "fade": null
            })
        };
        let own = gamecraft_world::mixer::gain_of_db(-6.0) as f32;
        // In a street the rain is quieter than its own and dulled: the voice's gain is the
        // place's volume times the share, and the backend is told the cutoff.
        let state = serde_json::json!({"layers": [layer(-9.0, Some(2500.0))]});
        music.follow_ambience(&state, &layers, &mut backend);
        let sounding = music.sounding(0.0);
        assert_eq!(sounding.len(), 1, "{sounding:?}");
        let street = gamecraft_world::mixer::gain_of_db(-9.0) as f32;
        assert!(
            (sounding[0].gain - street).abs() < 1e-6,
            "{} against {street}",
            sounding[0].gain
        );
        let lowpasses = |backend: &NullBackend| {
            backend
                .music
                .iter()
                .filter(|e| matches!(e, MusicEvent::Lowpass { .. }))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            lowpasses(&backend),
            vec![MusicEvent::Lowpass {
                voice: 1,
                lowpass_hz: Some(2500.0)
            }],
            "{:?}",
            backend.music
        );
        // Into the open: its own volume again, the cutoff swept up, then no filter at all.
        music.follow_ambience(
            &serde_json::json!({"layers": [layer(-6.0, Some(7000.0))]}),
            &layers,
            &mut backend,
        );
        assert!((music.sounding(0.0)[0].gain - own).abs() < 1e-6);
        music.follow_ambience(
            &serde_json::json!({"layers": [layer(-6.0, None)]}),
            &layers,
            &mut backend,
        );
        assert_eq!(
            lowpasses(&backend).last(),
            Some(&MusicEvent::Lowpass {
                voice: 1,
                lowpass_hz: None
            }),
            "{:?}",
            backend.music
        );
        // Asked for the same again: the backend is told nothing new.
        music.follow_ambience(
            &serde_json::json!({"layers": [layer(-6.0, None)]}),
            &layers,
            &mut backend,
        );
        assert_eq!(lowpasses(&backend).len(), 3, "{:?}", backend.music);
        // A state that gives no volume of the place: the layer's own, as before.
        music.follow_ambience(
            &serde_json::json!({"layers": [{"name": "rain", "gain": 0.5, "target": 1.0}]}),
            &layers,
            &mut backend,
        );
        assert!((music.sounding(0.0)[0].gain - own * 0.5).abs() < 1e-6);
    }

    #[test]
    fn without_a_loader_nothing_reads_and_it_is_told_once() {
        let world = world_with(vec![track("menu", true)]);
        let mut backend = NullBackend::new();
        let mut music = Music::new();
        assert!(!music.has_loader());
        music.follow(&state(Some("menu"), 0.0, None), &world, &mut backend);
        music.follow(&state(Some("menu"), 0.0, None), &world, &mut backend);
        assert!(backend.music.is_empty());
        let problems = music.take_problems();
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].contains("nothing reads its files"),
            "{}",
            problems[0]
        );
    }

    #[test]
    fn a_track_that_does_not_loop_is_over_at_its_end() {
        let world = world_with(vec![track("alarm", false)]);
        let mut backend = NullBackend::new();
        let mut music = Music::new();
        music.set_loader(loader());
        music.follow(&state(Some("alarm"), 0.0, None), &world, &mut backend);
        music.poll(&mut backend);
        assert_eq!(music.sounding(0.0).len(), 1);
        backend.advance_to(1.5);
        music.follow(&state(Some("alarm"), 1.5, None), &world, &mut backend);
        music.poll(&mut backend);
        assert!(
            music.sounding(1.5).is_empty(),
            "a second of track is over: {:?}",
            music.sounding(1.5)
        );
        // A looping one keeps its position within the lap.
        let world = world_with(vec![track("menu", true)]);
        let mut backend = NullBackend::new();
        let mut music = Music::new();
        music.set_loader(loader());
        music.follow(&state(Some("menu"), 0.0, None), &world, &mut backend);
        music.poll(&mut backend);
        backend.advance_to(2.5);
        music.follow(&state(Some("menu"), 2.5, None), &world, &mut backend);
        music.poll(&mut backend);
        let sounding = music.sounding(2.5);
        assert_eq!(sounding.len(), 1);
        assert!((sounding[0].position_s - 0.5).abs() < 0.02, "{sounding:?}");
    }

    #[test]
    fn the_bus_table_reads_the_list_and_the_ducks_hold_what_sounds_under_them() {
        let list = serde_json::json!({"buses": [
            {"name": "master", "parent": null, "level_db": 0.0, "ducked_by": []},
            {"name": "music", "parent": "master", "level_db": -6.0, "ducked_by": [
                {"under": "voice", "amount_db": -12.0, "attack_s": 0.2, "release_s": 1.0}]},
            {"name": "effects", "parent": "master", "level_db": null, "ducked_by": []},
        ]});
        let mix = BusMix::from_list(&list);
        assert_eq!(mix.len(), 3);
        assert!((mix[1].own - 0.50119).abs() < 1e-3, "{}", mix[1].own);
        assert_eq!(mix[2].own, 0.0, "muted");
        assert_eq!(mix[0].parent, None);
        assert_eq!(mix[1].parent.as_deref(), Some("master"));
        assert_eq!(mix[1].ducks.len(), 1);
        let mut state = BusState::default();
        let player = HashMap::from([("music".to_owned(), 0.5f32)]);
        let gains = |state: &mut BusState, now: f64| {
            state
                .gains(&mix, &player, now)
                .into_iter()
                .map(|(name, gain, _)| {
                    let db = if gain > 0.0 {
                        20.0 * f64::from(gain).log10()
                    } else {
                        f64::NEG_INFINITY
                    };
                    (name, db)
                })
                .collect::<Vec<_>>()
        };
        // Nothing sounds: the bus's own gain (-6 dB), times the player's half (-6.02 dB).
        let now = gains(&mut state, 0.0);
        assert!((now[1].1 - -12.02).abs() < 0.01, "{now:?}");
        // Speech sounds on voice until 1.0: music goes down over 0.2 s from the moment the
        // voice is first heard, and comes back over a second once it is silent.
        state.sounds_until("voice", 1.0);
        let now = gains(&mut state, 0.1);
        assert!((now[1].1 - -12.02).abs() < 0.01, "it starts now: {now:?}");
        let now = gains(&mut state, 0.2);
        assert!(
            (now[1].1 + 12.02 + 6.0).abs() < 0.01,
            "half the attack: {now:?}"
        );
        let now = gains(&mut state, 0.5);
        assert!((now[1].1 + 12.02 + 12.0).abs() < 0.01, "{now:?}");
        // Silent from 1.0: the release starts from where the duck was, all of it, at 1.0 (not
        // when the window asks), and takes a second: a fifth back at 1.2, half way at 1.5.
        let now = gains(&mut state, 1.2);
        assert!((now[1].1 + 12.02 + 9.6).abs() < 0.01, "{now:?}");
        let now = gains(&mut state, 1.5);
        assert!((now[1].1 + 12.02 + 6.0).abs() < 0.01, "{now:?}");
        let now = gains(&mut state, 2.5);
        assert!((now[1].1 - -12.02).abs() < 0.01, "{now:?}");
    }
}
