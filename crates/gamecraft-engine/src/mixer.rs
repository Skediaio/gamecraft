//! The session's mixer (`docs/design/sound.md`, *Music and the mixer*): what music plays and
//! how far, the crossfade under way, and the fades of the buses in progress. Session state
//! like the HUD's choice and the debug annotations: outside the world, the state hash and the
//! journal, because a listener's ears are not the world (decision of 2026-12-04).
//!
//! The clock is the session's: a host hands over the time while nobody plays
//! ([`crate::Session::advance_debug_wall_time`]) and a running simulation's ticks move it
//! otherwise. The commands are in `audio_cmds` and `music_cmds`.

use gamecraft_sim::DT;
use gamecraft_world::World;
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
    /// volumes stay: they are the player's, not the document's.
    pub(crate) fn reset(&mut self) {
        self.music = None;
        self.outgoing = None;
        self.crossfade = None;
        self.bus_fades.clear();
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
