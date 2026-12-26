//! The session's mixer (`docs/design/sound.md`, *Music and the mixer*): what music plays and
//! how far, the crossfade under way, the fades of the buses in progress, and the ambience:
//! which layers of the pack's `sounds.ambience` sound at what share, by the world's weather
//! and the listener's audio zone, crossfaded as they change (*Ambience*). Session state like
//! the HUD's choice and the debug annotations: outside the world, the state hash and the
//! journal, because a listener's ears are not the world (decision of 2026-12-04).
//!
//! The clock is the session's: a host hands over the time while nobody plays
//! ([`crate::Session::advance_debug_wall_time`]) and a running simulation's ticks move it
//! otherwise. The commands are in `audio_cmds`, `music_cmds` and `ambience_cmds`.

use gamecraft_math::Portable;
use gamecraft_project::{AMBIENCE_LOWPASS_MAX_HZ, AmbienceLayer, AmbienceSound};
use gamecraft_sim::DT;
use gamecraft_world::World;
use gamecraft_world::audio::{environment_at, environment_outside_zones};
use gamecraft_world::mixer::{Audio, crossfade, fade_db};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The crossfade `music.play` and `music.stop` take when they name none, seconds.
pub const DEFAULT_FADE_S: f64 = 1.0;
/// Most a crossfade or a bus's fade lasts, seconds.
pub const MAX_FADE_S: f64 = 60.0;

/// What music plays and the fades under way.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Mixer {
    /// Seconds a host handed over while no simulation ran.
    wall_s: f64,
    /// Ticks the simulation ran.
    ticks: u64,
    /// The track that plays: when (on the clock) it was at its start.
    music: Option<Playing>,
    /// The track it replaces, fading out for as long as `crossfade` runs.
    outgoing: Option<Playing>,
    /// The crossfade under way.
    crossfade: Option<Crossfade>,
    /// The fades of the buses, by name.
    bus_fades: BTreeMap<String, BusFade>,
    /// The player's own volumes, 0 to 1, by bus: the menu's sliders. The player's settings
    /// keep them (the window's), never the world; a bus without one is at 1.
    player: BTreeMap<String, f64>,
    /// How many times a player's volume was set: the window keeps the settings when it moves.
    player_revision: u64,
    /// The ambience layers the host handed over, each with its crossfade.
    ambience: Vec<Ambience>,
    /// The engines and tyres of the vehicles of the running world (`engine_sound`).
    pub(crate) engines: crate::engine_sound::Engines,
    /// The tools and the actuators of the running world (`tool_sound`).
    pub(crate) tools: crate::tool_sound::ToolSounds,
    /// The ways of their sounds to the ear, while the world is the one they were measured
    /// in (`sound_ways`).
    pub(crate) ways: crate::sound_ways::Ways,
}

/// An ambience layer the host handed over, and how far and how it sounds: its share moves
/// from `from` to `target` over the layer's `fade_s` from `started_s` on the clock, and how
/// it sounds where the listener stands ([`AmbienceSound`]: the place's volume and low-pass,
/// else the layer's own) moves with it, `from_sound` to `sound`.
#[derive(Clone, Debug, PartialEq)]
struct Ambience {
    layer: AmbienceLayer,
    /// The share now, 0 to 1.
    gain: f64,
    /// The share it goes to: what the weather and the place let it ([`AmbienceLayer::share`]).
    target: f64,
    /// How the layer sounds now: its volume and its low-pass, its place's where it stands in
    /// one that names them.
    sound: AmbienceSound,
    /// How it goes to sound there.
    sound_target: AmbienceSound,
    /// Where the crossfade under way started from, and when on the clock; `fading` says
    /// whether one is.
    from: f64,
    from_sound: AmbienceSound,
    started_s: f64,
    fading: bool,
}

impl Ambience {
    /// The layer, silent, sounding as itself: its own volume, the file as it is (a place's
    /// low-pass comes with the place).
    fn silent(layer: AmbienceLayer) -> Ambience {
        let own = AmbienceSound {
            volume_db: layer.volume_db,
            lowpass_hz: None,
        };
        Ambience {
            layer,
            gain: 0.0,
            target: 0.0,
            sound: own,
            sound_target: own,
            from: 0.0,
            from_sound: own,
            started_s: 0.0,
            fading: false,
        }
    }
}

/// `from` at `u` (0 to 1) towards `to`: the volume in decibels, a straight line as a console's
/// fader; the cutoff in octaves, so the filter sweeps as it is heard. No low-pass is the top
/// of the band ([`AMBIENCE_LOWPASS_MAX_HZ`]), and comes back as none there.
fn sound_between(from: AmbienceSound, to: AmbienceSound, u: f64) -> AmbienceSound {
    if u <= 0.0 {
        return from;
    }
    if u >= 1.0 {
        return to;
    }
    let hz = |lowpass: Option<f64>| {
        lowpass
            .filter(|hz| hz.is_finite() && *hz > 0.0)
            .unwrap_or(AMBIENCE_LOWPASS_MAX_HZ)
    };
    let (a, b) = (hz(from.lowpass_hz), hz(to.lowpass_hz));
    let cutoff = if a == b {
        a
    } else {
        (a.plog2() * (1.0 - u) + b.plog2() * u).pexp2()
    };
    AmbienceSound {
        volume_db: from.volume_db + (to.volume_db - from.volume_db) * u,
        lowpass_hz: (cutoff < AMBIENCE_LOWPASS_MAX_HZ).then_some(cutoff),
    }
}

/// The buses the engine's menus have a slider for (`gamecraft_project::menu::MIXER`), as
/// `(bus, label, volume)`.
pub(crate) fn mixer_rows(player: &BTreeMap<String, f64>) -> Vec<(&'static str, &'static str, f64)> {
    gamecraft_project::menu::MIXER
        .iter()
        .map(|(bus, label)| (*bus, *label, player.get(*bus).copied().unwrap_or(1.0)))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
struct Playing {
    track: String,
    started_s: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Crossfade {
    started_s: f64,
    duration_s: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct BusFade {
    from_db: f64,
    to_db: f64,
    started_s: f64,
    duration_s: f64,
}

/// A fade as the answers show it: how long it has run, how long it takes and how long is left.
fn fade_json(started_s: f64, duration_s: f64, now: f64) -> Value {
    let elapsed = (now - started_s).clamp(0.0, duration_s);
    json!({
        "elapsed_s": round(elapsed),
        "duration_s": round(duration_s),
        "remaining_s": round((duration_s - elapsed).max(0.0)),
    })
}

/// A number to a thousandth: the answers' positions and times.
fn round(v: f64) -> f64 {
    if v.is_finite() {
        (v * 1000.0).round() / 1000.0
    } else {
        v
    }
}

/// A level in decibels as the answers give it: a number to a hundredth, or `null` for
/// silence (minus infinity).
fn level_json(db: f64) -> Value {
    if db.is_finite() {
        json!((db * 100.0).round() / 100.0)
    } else {
        Value::Null
    }
}

impl Mixer {
    /// The clock now, seconds.
    pub(crate) fn now(&self) -> f64 {
        self.wall_s + self.ticks as f64 * DT
    }

    /// A host says `seconds` passed while no simulation ran.
    pub(crate) fn advance_wall(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 && (self.wall_s + seconds).is_finite() {
            self.wall_s += seconds;
            self.expire();
        }
    }

    /// The simulation ran a tick.
    pub(crate) fn tick(&mut self) {
        self.ticks = self.ticks.saturating_add(1);
        self.expire();
    }

    /// The crossfade under way, if its time is not over.
    fn crossfade(&self) -> Option<&Crossfade> {
        self.crossfade
            .as_ref()
            .filter(|f| self.now() < f.started_s + f.duration_s)
    }

    fn bus_fade(&self, bus: &str) -> Option<&BusFade> {
        self.bus_fades
            .get(bus)
            .filter(|f| self.now() < f.started_s + f.duration_s)
    }

    fn expire(&mut self) {
        let now = self.now();
        if self
            .crossfade
            .as_ref()
            .is_some_and(|f| now >= f.started_s + f.duration_s)
        {
            self.crossfade = None;
            self.outgoing = None;
        }
        self.bus_fades
            .retain(|_, f| now < f.started_s + f.duration_s);
    }

    /// Plays `track` from its start, crossfading from what plays in `fade_s` (0: what played
    /// stops at once). A play of the track that plays changes nothing.
    pub(crate) fn play(&mut self, track: &str, fade_s: f64) {
        self.expire();
        if self.music.as_ref().is_some_and(|p| p.track == track) {
            return;
        }
        let now = self.now();
        let before = self.music.take();
        // A crossfade needs something to fade from.
        self.crossfade = before.as_ref().and_then(|_| {
            (fade_s > 0.0).then_some(Crossfade {
                started_s: now,
                duration_s: fade_s,
            })
        });
        self.outgoing = if self.crossfade.is_some() {
            before
        } else {
            None
        };
        self.music = Some(Playing {
            track: track.to_owned(),
            started_s: now,
        });
    }

    /// Stops the music, fading out in `fade_s` (0: at once).
    pub(crate) fn stop(&mut self, fade_s: f64) {
        self.expire();
        let now = self.now();
        let before = self.music.take();
        if fade_s > 0.0 {
            self.crossfade = before.as_ref().map(|_| Crossfade {
                started_s: now,
                duration_s: fade_s,
            });
            self.outgoing = before;
        } else {
            self.outgoing = None;
            self.crossfade = None;
        }
    }

    /// The player's own volume of `bus`, 0 to 1; 1 for a bus the player never set.
    pub fn player(&self, bus: &str) -> f64 {
        self.player.get(bus).copied().unwrap_or(1.0)
    }

    /// The player's own volume of `bus` (`audio.player.set`): 0 to 1, clamped; a number that
    /// is not one is refused by the command. The revision moves when it changed.
    pub(crate) fn set_player(&mut self, bus: &str, volume: f64) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            return;
        };
        if self.player.get(bus) != Some(&volume) {
            self.player.insert(bus.to_owned(), volume);
            self.player_revision = self.player_revision.saturating_add(1);
        }
    }

    /// How many times a player's volume was set since the session began.
    pub fn player_revision(&self) -> u64 {
        self.player_revision
    }

    /// The sliders of the engine's menus: `(bus, label, volume)`.
    pub(crate) fn mixer_rows(&self) -> Vec<(&'static str, &'static str, f64)> {
        mixer_rows(&self.player)
    }

    /// Every volume of the player the session knows, by bus (a slider of another bus).
    pub(crate) fn player_volumes(&self) -> std::collections::BTreeMap<String, f64> {
        self.player.clone()
    }

    /// Nothing plays and every fade ends: the document was replaced. The player's own
    /// volumes and the ambience stay: they are the player's and the pack's, not the
    /// document's.
    pub(crate) fn reset(&mut self) {
        self.music = None;
        self.outgoing = None;
        self.crossfade = None;
        self.bus_fades.clear();
        self.engines.clear();
        self.tools.clear();
        self.ways.clear();
    }

    /// The ambience layers the host's pack names (`sounds.ambience`): what
    /// `audio.ambience.state` reports from now on. A layer that stays by name keeps its
    /// crossfade; one that comes starts silent and fades in.
    pub(crate) fn set_ambience(&mut self, layers: Vec<AmbienceLayer>) {
        let before = std::mem::take(&mut self.ambience);
        self.ambience = layers
            .into_iter()
            .map(
                |layer| match before.iter().find(|a| a.layer.name == layer.name) {
                    Some(a) => Ambience { layer, ..a.clone() },
                    None => Ambience::silent(layer),
                },
            )
            .collect();
    }

    /// `audio.ambience.state`: each layer's share now and where it goes, by the weather of
    /// `world` and the environment of the listener: `environment` when the host knows it (a
    /// window knows it from the audio zones), else the one at `at` (outside every zone when the
    /// point is not known), which walks the zones of `world`: a command's ask, never a frame's.
    /// With the share, how the layer sounds where the listener stands: its place's volume and
    /// low-pass ([`AmbienceLayer::in_environment`]), else its own. A share or a sound that
    /// changed since this was last asked starts a crossfade from where it was: the window asks
    /// every frame, so a fade starts the frame the weather or the zone changes. What is
    /// remembered is the listener's ears' (a crossfade under way), never the world's.
    pub(crate) fn ambience_json(
        &mut self,
        world: &World,
        at: Option<[f64; 3]>,
        environment: Option<&str>,
    ) -> Value {
        let now = self.now();
        let at = at.filter(|p| p.iter().all(|c| c.is_finite()));
        let environment = environment.map_or_else(
            || {
                at.map_or_else(
                    || environment_outside_zones(world).to_owned(),
                    |p| environment_at(world, p).to_owned(),
                )
            },
            str::to_owned,
        );
        let weather = &world.environment;
        let mut layers = Vec::with_capacity(self.ambience.len());
        for a in &mut self.ambience {
            let target = a.layer.share(weather, &environment);
            let sound_target = a.layer.in_environment(&environment);
            // Where the layer is now, by the crossfade it was in; a new target starts one
            // from there, now.
            let fade_s = a.layer.fade_or_default();
            let u = progress(a.started_s, fade_s, now);
            let (gain, sound) = if a.fading {
                (
                    a.from + (a.target - a.from) * u,
                    sound_between(a.from_sound, a.sound_target, u),
                )
            } else {
                (a.target, a.sound_target)
            };
            if target != a.target || sound_target != a.sound_target {
                a.from = gain;
                a.from_sound = sound;
                a.started_s = now;
                a.target = target;
                a.sound_target = sound_target;
                a.fading = true;
            }
            let u = progress(a.started_s, fade_s, now);
            a.fading &= u < 1.0;
            a.gain = if a.fading {
                a.from + (a.target - a.from) * u
            } else {
                a.target
            };
            a.sound = if a.fading {
                sound_between(a.from_sound, a.sound_target, u)
            } else {
                a.sound_target
            };
            layers.push(json!({
                "name": a.layer.name,
                "gain": round(a.gain),
                "target": round(a.target),
                "bus": a.layer.bus_or_default(),
                "volume_db": level_json(a.sound.volume_db),
                "lowpass_hz": a.sound.lowpass_hz.map_or(Value::Null, |hz| json!(round(hz))),
                "fade_s": fade_s,
                "fade": if a.fading {
                    fade_json(a.started_s, fade_s, now)
                } else {
                    Value::Null
                },
            }));
        }
        json!({
            "time_s": round(now),
            "at": at.map_or(Value::Null, |p| json!(p)),
            "environment": environment,
            "weather": {
                "rain": weather.rain,
                "wind_speed_mps": weather.wind_speed_mps,
                "time_of_day_h": weather.time_of_day_h,
            },
            "layers": layers,
        })
    }

    /// The bus `bus` moves from `from_db` to `to_db` in `fade_s`: what the document now says
    /// is `to_db`, what sounds takes the time.
    pub(crate) fn fade_bus(&mut self, bus: &str, from_db: f64, to_db: f64, fade_s: f64) {
        let still = !from_db.is_finite() && !to_db.is_finite();
        if !(fade_s > 0.0 && fade_s.is_finite()) || still {
            self.bus_fades.remove(bus);
            return;
        }
        let now = self.now();
        // A fade under way starts the new one from where it is.
        let from = match self.bus_fade(bus) {
            Some(current) => fade_db(
                current.from_db,
                current.to_db,
                progress(current.started_s, current.duration_s, now),
            ),
            None => from_db,
        };
        self.bus_fades.insert(
            bus.to_owned(),
            BusFade {
                from_db: from,
                to_db,
                started_s: now,
                duration_s: fade_s,
            },
        );
    }

    /// The bus's own level now, decibels: its volume, silence while muted, and the fade under
    /// way between the two; `None` for a name that is no bus.
    pub(crate) fn level_db(&self, world: &World, bus: &str) -> Option<f64> {
        let audio = Audio::of(world);
        let own = audio.own_db(bus)?;
        Some(match self.bus_fade(bus) {
            Some(fade) => fade_db(
                fade.from_db,
                fade.to_db,
                progress(fade.started_s, fade.duration_s, self.now()),
            ),
            None => own,
        })
    }

    /// The gain of the bus now, decibels: the levels of its chain up to `master`, added
    /// ([`Audio::gain_db`], with the fades); `None` for a name that is no bus.
    pub(crate) fn gain_db(&self, world: &World, bus: &str) -> Option<f64> {
        let mut total = 0.0;
        for name in Audio::of(world).chain(bus)? {
            let level = self.level_db(world, &name)?;
            if level.is_infinite() {
                return Some(f64::NEG_INFINITY);
            }
            total += level;
        }
        Some(total)
    }

    /// The fade of the bus under way, with its levels, or `null`.
    pub(crate) fn bus_fade_json(&self, bus: &str) -> Value {
        match self.bus_fade(bus) {
            Some(fade) => {
                let mut out = fade_json(fade.started_s, fade.duration_s, self.now());
                if let Value::Object(map) = &mut out {
                    map.insert("from_db".into(), level_json(fade.from_db));
                    map.insert("to_db".into(), level_json(fade.to_db));
                }
                out
            }
            None => Value::Null,
        }
    }

    /// `audio.bus.list`: every bus of `world` as the document has it and as it sounds now.
    pub(crate) fn buses_json(&self, world: &World) -> Value {
        let audio = Audio::of(world);
        let buses: Vec<Value> = audio
            .all_buses()
            .iter()
            .map(|bus| {
                let ducks: Vec<Value> = audio
                    .ducks_on(&bus.name)
                    .map(|d| {
                        json!({
                            "under": d.under,
                            "amount_db": d.amount_db,
                            "attack_s": d.attack_s,
                            "release_s": d.release_s,
                        })
                    })
                    .collect();
                json!({
                    "name": bus.name,
                    "parent": if bus.name == gamecraft_world::mixer::BUS_MASTER {
                        Value::Null
                    } else {
                        json!(bus.parent_or_master())
                    },
                    "builtin": Audio::is_builtin(&bus.name),
                    "volume_db": bus.volume_db,
                    "muted": bus.muted,
                    "level_db": level_json(self.level_db(world, &bus.name).unwrap_or(f64::NEG_INFINITY)),
                    "gain_db": level_json(self.gain_db(world, &bus.name).unwrap_or(f64::NEG_INFINITY)),
                    "fade": self.bus_fade_json(&bus.name),
                    "ducked_by": ducks,
                    "player": self.player(&bus.name),
                })
            })
            .collect();
        json!({ "time_s": round(self.now()), "buses": buses })
    }

    /// `music.state`: the track, its position and the crossfade.
    pub(crate) fn music_json(&self) -> Value {
        let now = self.now();
        let position = |p: &Playing| round((now - p.started_s).max(0.0));
        let track = self.music.as_ref();
        let fade = self.crossfade().map(|fade| {
            let u = progress(fade.started_s, fade.duration_s, now);
            let (outgoing, incoming) = crossfade(u);
            let mut fade = fade_json(fade.started_s, fade.duration_s, now);
            if let Value::Object(map) = &mut fade {
                map.insert(
                    "from".into(),
                    self.outgoing
                        .as_ref()
                        .map_or(Value::Null, |o| json!(o.track)),
                );
                map.insert(
                    "from_position_s".into(),
                    self.outgoing
                        .as_ref()
                        .map_or(Value::Null, |o| json!(position(o))),
                );
                map.insert(
                    "outgoing_gain".into(),
                    json!((outgoing * 1000.0).round() / 1000.0),
                );
                map.insert(
                    "incoming_gain".into(),
                    json!((incoming * 1000.0).round() / 1000.0),
                );
            }
            fade
        });
        json!({
            "time_s": round(now),
            "track": track.map_or(Value::Null, |p| json!(p.track)),
            "position_s": track.map_or(Value::Null, |p| json!(position(p))),
            "fade": fade.unwrap_or(Value::Null),
        })
    }
}

/// How far a fade is, 0 to 1.
fn progress(started_s: f64, duration_s: f64, now: f64) -> f64 {
    if !(duration_s > 0.0 && duration_s.is_finite()) {
        return 1.0;
    }
    ((now - started_s) / duration_s).clamp(0.0, 1.0)
}
