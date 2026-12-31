//! What the window plays of what its listener hears (`docs/design/sound.md`, *Playback* and
//! *Layers*).
//!
//! The simulation says what an ear hears and when ([`gamecraft_sim::sound`]: `heard` events
//! with the level, the arrival tick and offset, the direction, a blast's band and a crack's
//! miss distance); the window turns each into voices: the layers of the sound event a pack
//! gives for it ([`layers`]), or the one sample of the first cut ([`bank`]); at the level,
//! from the side it comes from, through the air, when the picture shows it reaching the ear
//! ([`Audio::hear`]); under the HDR window and the voice budget ([`hdr`]). The backend
//! ([`backend`]) only plays: the browser's Web Audio, a speaker behind the feature `native-audio`, or
//! nothing. None of it is part of any state hash.
//!
//! # The mix
//!
//! The simulation's levels run from a night's threshold (40 dB) to a rifle's blast at 1 m
//! (160 dB), 120 decibels a speaker does not have. The window compresses them: a level's
//! distance from [`FULL_SCALE_DB`], times [`COMPRESS`], is the gain in decibels, so 40 dB is
//! -48 dB, a step of 60 dB -36 dB, an impact at arm's length (85 dB) -21 dB, and everything
//! from 120 dB up plays whole. A sound comes from its direction as a pan between left and
//! right by where the listener looks. A pack's sound events bring the HDR window
//! ([`hdr`]): the loudest sound still sounding sets the top of 40 dB, what lies under the
//! window is not played, and the top falls back in a second; and a budget of voices. A pack
//! with only the first cut's samples plays as it did, without either.

pub mod backend;
pub mod bank;
pub mod engines;
pub mod hdr;
pub mod layers;
#[cfg(not(target_arch = "wasm32"))]
pub mod mix;
pub mod music;
pub mod sample;
pub mod stream;
pub mod synth;
pub mod zones;

use gamecraft_math::wrap_deg_signed;
use gamecraft_project::Sounds;
use gamecraft_sim::{DT, DistanceBand, sound::calibre_mm};
use gamecraft_world::audio::is_environment_name;
use gamecraft_world::{Ammo, Entity, Launcher};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

use backend::Backend;
pub use bank::Bank;
use engines::Engines;
use hdr::Hdr;
use layers::{Kind, LayerVoice, MixIn};
pub use music::Loader;
use music::{BusMix, BusState, Music};
use sample::Sample;

pub use backend::{Cue, NullBackend};
pub use zones::Zones;

/// Most sample voices sounding at once; a cue beyond them is left out (the quietest makes
/// way). A music voice does not count: there are at most a few.
pub const MAX_VOICES: usize = 48;

/// The level at the ear, decibels, from which a sample plays at its whole amplitude: louder
/// than a speaker goes.
pub const FULL_SCALE_DB: f64 = 120.0;
/// The share of a level's distance from [`FULL_SCALE_DB`], in decibels, that is the gain.
pub const COMPRESS: f64 = 0.6;
/// The world's air, decibels per kilometre, that the air's spectrum of the layered mix is
/// scaled against ([`gamecraft_world::Sound::air_db_per_km`]'s default).
pub const AIR_REFERENCE_DB_PER_KM: f64 = gamecraft_world::sound::AIR_DEFAULT_DB_PER_KM;
/// The Nyquist frequency the layered mix assumes of the output, hertz: half of 48 kHz.
pub const NYQUIST_HZ: f64 = 24_000.0;
/// The name of the pack's event the echo of a commanded sound plays (`sound.emit` with
/// echoes): the echo is the pack's to give, as the window's own sample stands in without it.
pub const ECHO_EVENT: &str = "echo";

/// How near an impact's `heard` event must be of a hit the window saw for the material of
/// that hit to be the impact's, metres.
pub const HIT_MATCH_M: f64 = 0.5;

/// The level a menu's sound plays at, at the ear: a soft click at arm's length.
pub const UI_LEVEL_DB: f64 = 60.0;

/// The gain, 0 to 1, of a sound of `level_db` at the ear (the module docs, *The mix*); a
/// level that is not a number is silence.
pub fn gain_of(level_db: f64) -> f32 {
    if !level_db.is_finite() {
        return 0.0;
    }
    let db = (level_db - FULL_SCALE_DB) * COMPRESS;
    10f32.powf(db as f32 / 20.0).clamp(0.0, 1.0)
}

/// Where a sound at `direction_deg` (a character's `rotation_y_deg`) comes from for a
/// listener looking `yaw_deg`: -1 at the left ear, 1 at the right, 0 ahead or behind.
pub fn pan_of(direction_deg: f64, yaw_deg: f64) -> f32 {
    let relative = wrap_deg_signed(direction_deg - yaw_deg);
    -relative.to_radians().sin() as f32
}

/// What decides a shot's samples and layers: the weapon of the entity that fired, the
/// calibre and speed of its round, the event its launcher names and the level the
/// simulation hears its shot at ([`bank::weapon_model`], [`calibre_mm`],
/// [`gamecraft_sim::sound::shot_level_db`]), or nothing for a shooter that is gone. A round
/// of the ammunition catalog the shot named comes first: its sound event, its calibre and
/// its speed; the launcher's where it says none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shooter {
    /// The weapon's model, as a pack's `sounds.blast` names it.
    pub weapon: Option<String>,
    /// The round's calibre, millimetres, as a pack's `sounds.crack` names it.
    pub calibre_mm: Option<f64>,
    /// The round's `sound_event`, else the launcher's: the pack's event of its shot.
    pub event: Option<String>,
    /// The level at 1 m of its shot as the simulation hears it: the launcher's, less what a
    /// suppressor takes.
    pub shot_db: Option<f64>,
    /// The launcher's own level at 1 m, before a suppressor.
    pub unsilenced_db: Option<f64>,
    /// The round's muzzle speed, metres per second: what a crack's law is taken from.
    pub speed_mps: Option<f64>,
}

impl Shooter {
    /// Of the launcher's entity, from the running world: `launcher` is the one that fired (the
    /// entity's own, or for a character that carries `weapons` the launcher of the slot in its
    /// hands) and `model` the weapon's model ([`bank::weapon_model_in`]).
    pub fn of(
        entity: &Entity,
        launcher: Option<&Launcher>,
        model: Option<&str>,
        round: Option<&Ammo>,
    ) -> Shooter {
        // The round's speed at this launcher's barrel (`docs/design/ballistics.md`, *The
        // barrel*), else the launcher's own round at it (a round whose card gives no speed is
        // as none).
        let own = |round: Option<f64>, of: fn(&Launcher) -> f64| round.or_else(|| launcher.map(of));
        let speed_mps = round
            .filter(|round| round.muzzle_velocity_mps.is_some())
            .zip(launcher)
            .map(|(round, launcher)| launcher.muzzle_velocity_of(round))
            .or_else(|| launcher.map(Launcher::own_muzzle_velocity_mps))
            .or_else(|| round.and_then(|r| r.muzzle_velocity_mps));
        Shooter {
            weapon: model.map(str::to_owned),
            calibre_mm: own(
                round
                    .and_then(|r| r.diameter_mm)
                    .filter(|d| d.is_finite() && *d > 0.0),
                calibre_mm,
            ),
            event: round
                .and_then(|r| r.sound_event.clone())
                .or_else(|| launcher.and_then(|l| l.sound_event.clone())),
            shot_db: launcher.map(|l| gamecraft_sim::sound::shot_level_db(entity, l)),
            unsilenced_db: launcher.map(|l| l.shot_db()),
            speed_mps,
        }
    }

    /// What a suppressor takes off the shot, decibels (0 or less); 0 for a shooter unknown.
    pub fn silenced_db(&self) -> f64 {
        match (self.shot_db, self.unsilenced_db) {
            (Some(with), Some(without)) => (with - without).min(0.0),
            _ => 0.0,
        }
    }
}

/// Where the listener is and where it looks: the followed character's eye and the view's
/// facing, else the camera's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    /// The ear, world metres.
    pub position: [f64; 3],
    /// Where it looks, degrees counter-clockwise from north.
    pub yaw_deg: f64,
}

/// The listener's own shot, which the simulation gives no `heard` event for (the shooter
/// never hears its own): the window plays it from the step's `shots`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnShot {
    /// The muzzle, world metres.
    pub point: [f64; 3],
    /// Seconds on the simulation's clock when it fired.
    pub at_s: f64,
    /// A number that differs from shot to shot of the same launcher at the same place: the
    /// seed of its variety grows with it.
    pub count: u64,
}

/// One sound reaching the listener, with what decides its layers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hearing {
    /// The `heard` event as the simulation gave it; `None` for the listener's own shot.
    pub event: Option<Value>,
    /// The listener's own shot.
    pub own_shot: Option<OwnShot>,
    /// What its shooter fires, when the shooter is known.
    pub shooter: Option<Shooter>,
    /// The environment at the listener's ear, and at the sound's point (`None`: no zone).
    pub listener_environment: Option<String>,
    pub source_environment: Option<String>,
    /// The material a projectile struck, for an impact's `impact.<material>` event.
    pub material: Option<String>,
    /// The material of the surface under the foot, for a step's `step.<surface>` event, and
    /// of the water area, for a splash's `splash.<material>` event.
    pub surface: Option<String>,
}

impl Hearing {
    /// A `heard` event of another, heard where no zone says.
    pub fn heard(event: &Value, shooter: Option<Shooter>) -> Hearing {
        Hearing {
            event: Some(event.clone()),
            shooter,
            ..Hearing::default()
        }
    }
}

/// The window's sound: a bank of samples, an output, and what it played for whom.
pub struct Audio {
    bank: Bank,
    backend: Box<dyn Backend>,
    /// The simulation time the picture shows now, and the backend's clock at that moment.
    clock: Option<(f64, f64)>,
    listener: Listener,
    volume: f32,
    muted: bool,
    hdr: Hdr,
    /// The file each layer of each event played last.
    last_file: HashMap<String, usize>,
    /// The world's air, decibels per kilometre ([`Audio::set_air`]).
    air_db_per_km: f64,
    /// How many voices the HDR window and the budget left out since the last ask.
    culled: usize,
    /// The buses of the world as the session mixes them now (their chains, with the fades)
    /// and what sounds on each, for the ducks ([`Audio::set_buses`]).
    bus_mix: Vec<BusMix>,
    bus_state: BusState,
    /// The player's own volumes, 0 to 1, by bus: the pause menu's sliders, never the world's.
    player: HashMap<String, f32>,
    /// The music that plays, following the session ([`Audio::music_follow`]).
    music: Music,
    /// The vehicles' engines and tyres, following the session ([`Audio::engines_follow`]).
    engines: Engines,
}

impl Audio {
    /// Sound through `backend` with the samples of `bank`, at full volume.
    pub fn new(bank: Bank, backend: Box<dyn Backend>) -> Audio {
        Audio {
            bank,
            backend,
            clock: None,
            listener: Listener {
                position: [0.0; 3],
                yaw_deg: 0.0,
            },
            volume: 1.0,
            muted: false,
            hdr: Hdr::default(),
            last_file: HashMap::new(),
            air_db_per_km: AIR_REFERENCE_DB_PER_KM,
            culled: 0,
            bus_mix: Vec::new(),
            bus_state: BusState::default(),
            player: HashMap::new(),
            music: Music::new(),
            engines: Engines::new(),
        }
    }

    /// Sound that goes nowhere: the samples are chosen and cues timed, and nothing is
    /// played ([`NullBackend`]). For a window without an output, and for the tests.
    pub fn silent(bank: Bank) -> Audio {
        Audio::new(bank, Box::new(NullBackend::new()))
    }

    /// The output's name (`null`, `webaudio`, `cpal`).
    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    /// Lets the output sound after the user's first press (a browser waits for one).
    pub fn resume(&mut self) {
        self.backend.resume();
    }

    /// The picture shows the simulation's time `picture_s` now: a sound that reaches the ear
    /// at `arrival_s` of the simulation plays when the picture shows that moment.
    pub fn sync(&mut self, picture_s: f64) {
        if picture_s.is_finite() {
            self.clock = Some((picture_s, self.backend.now_s()));
        }
    }

    /// Where the listener is and where it looks.
    pub fn set_listener(&mut self, listener: Listener) {
        if listener.position.iter().all(|c| c.is_finite()) && listener.yaw_deg.is_finite() {
            self.listener = listener;
        }
    }

    /// The listener.
    pub fn listener(&self) -> Listener {
        self.listener
    }

    /// The master volume, 0 to 1.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Sets the master volume, 0 to 1 (a number outside it is clamped; one that is not a
    /// number is 0).
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Whether nothing sounds.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Mutes or unmutes.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Mutes if it sounded, sounds if it was muted; whether it is muted now.
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.muted
    }

    /// The world's HDR window and release (`audio_environment` of the world): numbers that
    /// are not keep what was.
    pub fn set_hdr(&mut self, window_db: f64, release_s: f64) {
        self.hdr.set(window_db, release_s);
    }

    /// The world's air, decibels per kilometre (`sound.air_db_per_km`): the air's spectrum
    /// of the layered mix is scaled against it; 0 is no air at all.
    pub fn set_air(&mut self, air_db_per_km: f64) {
        if air_db_per_km.is_finite() && air_db_per_km >= 0.0 {
            self.air_db_per_km = air_db_per_km;
        }
    }

    /// How many voices the HDR window and the voice budget left out since the last ask.
    pub fn take_culled(&mut self) -> usize {
        std::mem::take(&mut self.culled)
    }

    /// The HDR window, to change (a restart clears it).
    pub fn hdr_mut(&mut self) -> &mut Hdr {
        &mut self.hdr
    }

    /// Whether the pack brings sound events: then the HDR window and the budget apply.
    pub fn layered(&self) -> bool {
        self.bank.events().next().is_some()
    }

    /// The gain a sound of `level_db` plays at: by the level and the volume; nothing while
    /// muted.
    fn gain(&self, level_db: f64) -> f32 {
        if self.muted {
            0.0
        } else {
            gain_of(level_db) * self.volume
        }
    }

    /// The moment, on the backend's clock, of a sound that reaches the ear at `arrival_s`
    /// of the simulation: when the picture shows it; now when that is past.
    fn when(&self, arrival_s: f64) -> f64 {
        self.clock
            .filter(|(picture_s, _)| picture_s.is_finite())
            .map_or(arrival_s.max(0.0), |(picture_s, at)| {
                at + arrival_s - picture_s
            })
            .max(self.backend.now_s())
    }

    /// Plays the pack's sound event `name` at the listener, now: a menu's sound (`ui.click`,
    /// `docs/design/ui.md`, *A menu's style*; 2026-12-22). Whether the pack has the event:
    /// the engine ships no sound of a menu, so without it nothing plays (never a stand-in).
    pub fn play_ui(&mut self, name: &str) -> bool {
        if self.bank.event_index(name).is_none() {
            return false;
        }
        let at = self.listener.position;
        self.hear(
            &serde_json::json!({
                "kind": "signal", "sound_event": name, "point": at, "distance_m": 0.0,
                "arrive_tick": 0, "arrive_offset_s": 0.0, "level_db": UI_LEVEL_DB,
            }),
            None,
        );
        true
    }

    /// Plays what a `heard` event of a `sim.step` answer says reached the window's listener,
    /// where no zone says ([`Audio::hear_in`] for the rest).
    pub fn hear(&mut self, event: &Value, shooter: Option<Shooter>) {
        self.hear_in(Hearing::heard(event, shooter));
    }

    /// Plays a sound reaching the window's listener: a `heard` event (the sample of its kind
    /// by the launcher's weapon, the round's calibre, the band and the miss distance; or the
    /// layers of the pack's event for it), or its own shot; at its level, from its direction,
    /// when the picture shows it arriving. An event without a kind (a world without `sound`
    /// settings) or with a kind the window does not know sounds nothing. `shooter` is what
    /// the event's target fires ([`Shooter::of`]), or `None`.
    pub fn hear_in(&mut self, mut hearing: Hearing) {
        // Nothing sounds muted or at no volume, and nothing of it holds the HDR window.
        if self.muted || self.volume <= 0.0 {
            return;
        }
        // The surface a step or a splash names is the simulation's, unless the host saw one.
        if hearing.surface.is_none() {
            hearing.surface = hearing.event.as_ref().and_then(surface_of);
        }
        let sound = match (&hearing.event, &hearing.own_shot) {
            (Some(event), _) => heard_of(event, &self.listener),
            (None, Some(shot)) => Some(own_of(shot, &hearing)),
            (None, None) => None,
        };
        let Some(sound) = sound else {
            return;
        };
        let when_s = self.when(sound.arrival_s);
        let shooter = hearing.shooter.as_ref();
        // The event of the pack, when its launcher names one (a shot), its shot's event names
        // the crack, or the pack names the step's surface, the impact's material, the
        // flyby or the splash's water: its name and where the bank holds it.
        let event = match sound.kind {
            Kind::Blast | Kind::OwnShot => shooter
                .and_then(|s| s.event.clone())
                .and_then(|name| self.bank.event_index(&name).map(|i| (name, i))),
            Kind::Crack => shooter
                .and_then(|s| s.event.as_deref())
                .and_then(|name| self.bank.event(name))
                .and_then(|(shot, _)| {
                    let calibre = shooter.and_then(|s| s.calibre_mm).unwrap_or(5.56);
                    let crack = self.bank.crack_event(shot, calibre)?;
                    self.bank.event_index(crack).map(|i| (crack.to_owned(), i))
                }),
            // A step switches on the surface under the foot: `step.<surface>`, else `step`.
            Kind::Step => hearing
                .surface
                .as_deref()
                .filter(|s| is_environment_name(s))
                .and_then(|s| {
                    let name = format!("step.{s}");
                    self.bank.event_index(&name).map(|i| (name, i))
                })
                .or_else(|| {
                    self.bank
                        .event_index("step")
                        .map(|i| ("step".to_owned(), i))
                }),
            // An impact plays the event the round's card names for that surface, else the
            // material's.
            Kind::Impact => hearing
                .event
                .as_ref()
                .and_then(named_event)
                .and_then(|name| self.bank.event_index(&name).map(|i| (name, i)))
                .or_else(|| {
                    self.bank.impact_event(hearing.material.as_deref())?;
                    let name = impact_name(hearing.material.as_deref());
                    self.bank.event_index(&name).map(|i| (name, i))
                }),
            Kind::Flyby => self
                .bank
                .flyby_event()
                .and_then(|_| self.bank.event_index("flyby"))
                .map(|i| ("flyby".to_owned(), i)),
            // A splash switches on the material of its water area: `splash.<material>`,
            // else `splash`: the name of the one the pack has, never of the one it lacks.
            Kind::Splash => self
                .bank
                .splash_event_name(hearing.surface.as_deref())
                .and_then(|name| self.bank.event_index(name).map(|i| (name.to_owned(), i))),
            // A signal plays the event its command named (`sound.emit {event}`), as a
            // launcher's names its shot's; an echo the pack's `echo`.
            Kind::Signal | Kind::Burst => hearing
                .event
                .as_ref()
                .and_then(named_event)
                .and_then(|name| self.bank.event_index(&name).map(|i| (name, i))),
            Kind::Echo => self
                .bank
                .event_index(ECHO_EVENT)
                .map(|i| (ECHO_EVENT.to_owned(), i)),
        };
        let Some((name, index)) = event else {
            self.one_sample(&sound, shooter, when_s);
            return;
        };
        self.play_layers(Sound {
            name,
            index,
            sound,
            shooter: shooter.cloned(),
            hearing: &hearing,
            when_s,
        });
    }

    /// The first cut's one sample for a sound, at the simulation's level.
    fn one_sample(&mut self, sound: &Heard, shooter: Option<&Shooter>, when_s: f64) {
        let sample: Arc<Sample> = match sound.kind {
            Kind::Blast | Kind::OwnShot => {
                let band = sound
                    .band
                    .unwrap_or_else(|| DistanceBand::of(sound.distance_m));
                self.bank
                    .blast(shooter.and_then(|s| s.weapon.as_deref()), band)
            }
            Kind::Crack => self.bank.crack(
                shooter.and_then(|s| s.calibre_mm).unwrap_or(5.56),
                sound.miss_m.unwrap_or(1.0),
            ),
            Kind::Step => self.bank.step(),
            Kind::Impact => self.bank.impact(),
            Kind::Flyby => self.bank.flyby(),
            Kind::Signal => self.bank.chime(),
            // No sample of its own yet: a blast's, by its distance.
            Kind::Burst => self.bank.blast(None, DistanceBand::of(sound.distance_m)),
            Kind::Echo => self.bank.echo(),
            Kind::Splash => self.bank.splash(),
        };
        // A blast's level is the simulation's at the ear; the shooter's own is its launcher's
        // at 1 m.
        let level_db = sound.level_db.or_else(|| {
            (sound.kind == Kind::OwnShot).then(|| shooter.and_then(|s| s.shot_db).unwrap_or(160.0))
        });
        let Some(level_db) = level_db.filter(|l| l.is_finite()) else {
            return;
        };
        let gain = self.gain(level_db);
        if gain <= 0.0 {
            return;
        }
        let bus = self.bus_of(gamecraft_project::DEFAULT_LAYER_BUS);
        self.sounds_until(&bus, when_s, sample.duration_s());
        self.backend
            .play(Cue::plain(sample, when_s, gain, sound.pan, &bus));
    }

    /// Notes that something sounds on `bus` from `when_s` for `duration_s`: the ducks of the
    /// buses it is under hold while it does.
    fn sounds_until(&mut self, bus: &str, when_s: f64, duration_s: f64) {
        let until = when_s + duration_s.max(0.0);
        self.bus_state.sounds_until(bus, until);
    }

    /// The layers of an event for a sound: chosen, levelled, let through the HDR window and
    /// the budget, and played.
    fn play_layers(&mut self, sound: Sound<'_>) {
        let Sound {
            name,
            index,
            sound,
            ref shooter,
            hearing,
            when_s,
        } = sound;
        let Heard {
            kind,
            distance_m,
            miss_m,
            level_db,
            pan,
            first_person,
            seed,
            ..
        } = sound;
        let shooter = shooter.as_ref();
        let Some((event, files)) = self.bank.parts(index) else {
            return;
        };
        // What the simulation took off that its law does not explain (the solids in the
        // way), against the pack's level; and what a suppressor takes, off a shot's sounds but
        // not off the water a suppressed round fell into.
        let suppressed_db = match kind {
            Kind::Splash => 0.0,
            _ => shooter.map_or(0.0, |s| s.silenced_db()),
        };
        let extra_db = suppressed_db
            + match (kind, level_db, shooter) {
                (Kind::Blast, Some(level), Some(s)) => layers::solids_db(
                    level,
                    s.shot_db.unwrap_or(160.0)
                        - 20.0 * distance_m.max(1.0).log10()
                        - self.air_db_per_km * distance_m / 1000.0,
                ),
                (Kind::Crack, Some(level), Some(s)) => layers::solids_db(
                    level,
                    gamecraft_sim::sound::crack_level_db(
                        s.calibre_mm.unwrap_or(5.56),
                        s.speed_mps.unwrap_or(800.0),
                    ) - 20.0 * layers::CRACK_LAW_EXPONENT * miss_m.unwrap_or(1.0).max(1.0).log10(),
                ),
                (Kind::Flyby, Some(level), Some(s)) => layers::solids_db(
                    level,
                    gamecraft_sim::sound::flyby_level_db(
                        s.calibre_mm.unwrap_or(5.56),
                        s.speed_mps.unwrap_or(800.0),
                    ) - gamecraft_sim::sound::FLYBY_DB_PER_DECADE
                        * miss_m.unwrap_or(1.0).max(1.0).log10(),
                ),
                // A splash: the pack's event is the splash of a landing at 5 m/s; what the
                // simulation heard under that (a round's, a slow landing's) is taken off it.
                (Kind::Splash, Some(level), _) => layers::solids_db(
                    level,
                    gamecraft_sim::sound::SPLASH_LANDING_DB
                        - 20.0 * distance_m.max(1.0).log10()
                        - self.air_db_per_km * distance_m / 1000.0,
                ),
                _ => 0.0,
            };
        let mut input = MixIn {
            name: &name,
            event,
            kind,
            distance_m,
            miss_m,
            first_person,
            listener_environment: hearing.listener_environment.as_deref(),
            source_environment: hearing.source_environment.as_deref(),
            solids_db: extra_db,
            pan,
            seed,
            air_scale: self.air_db_per_km / AIR_REFERENCE_DB_PER_KM,
            nyquist_hz: NYQUIST_HZ,
            last_file: &mut self.last_file,
        };
        let mut voices = layers::voices(&mut input, files);
        if voices.is_empty() {
            return;
        }
        // The HDR window takes the event by its loudest voice; then the loudest layers take
        // the budget first and the quietest are left out.
        let loudest = voices
            .iter()
            .map(LayerVoice::faded_db)
            .fold(f64::NEG_INFINITY, f64::max);
        if !self.hdr.admits(loudest, when_s) {
            self.culled += voices.len();
            return;
        }
        voices.sort_by(|a, b| b.faded_db().total_cmp(&a.faded_db()));
        for voice in voices {
            let Some(sample) = self.bank.sample(voice.sample) else {
                continue;
            };
            if self.hdr.voices_at(when_s) >= backend::MAX_VOICES {
                self.culled += 1;
                continue;
            }
            let gain = gain_of(voice.level_db) * voice.weight as f32 * self.volume;
            if gain <= 0.0 {
                continue;
            }
            self.hdr
                .sounded(when_s, voice.faded_db(), Arc::clone(&sample));
            let bus = self.bus_of(&voice.bus);
            self.sounds_until(
                &bus,
                when_s,
                sample.frames() as f64 / f64::from(sample.rate_hz.max(1)) / f64::from(voice.rate),
            );
            self.backend.play(Cue {
                sample,
                when_s,
                gain,
                pan: voice.pan,
                lowpass_hz: voice.lowpass_hz,
                rate: voice.rate,
                bus,
            });
        }
    }

    /// What the null output was asked to play, in order (nothing is kept by any other).
    pub fn played(&self) -> &[backend::Played] {
        self.backend.played()
    }

    /// What could not be read of a pack's samples, each once ([`Bank::with_pack`]).
    pub fn take_problems(&mut self) -> Vec<String> {
        let mut problems = self.bank.take_problems();
        problems.extend(self.music.take_problems());
        problems.extend(self.engines.take_problems());
        problems
    }

    /// The buses of the world as the session mixes them now, from `audio.bus.list`'s answer:
    /// each bus's chain up to master with its fade, and the ducks that turn it down. A cue or
    /// a track on a bus the list has not sounds on `effects`.
    pub fn set_buses(&mut self, list: &Value) {
        self.bus_mix = BusMix::from_list(list);
    }

    /// The player's own volume of `bus`, 0 to 1 (the pause menu's sliders): it multiplies the
    /// bus's chain. `master` is [`Audio::volume`].
    pub fn set_player_volume(&mut self, bus: &str, volume: f32) {
        if bus == "master" {
            self.set_volume(volume);
        } else if volume.is_finite() {
            self.player.insert(bus.to_owned(), volume.clamp(0.0, 1.0));
        }
    }

    /// The player's own volume of `bus`, 0 to 1; 1 for one the player never set.
    pub fn player_volume(&self, bus: &str) -> f32 {
        if bus == "master" {
            self.volume
        } else {
            self.player.get(bus).copied().unwrap_or(1.0)
        }
    }

    /// Reads the files of the music tracks (their paths under `assets/`) through `loader`:
    /// a pack's folder natively, the page's fetched files in the browser. Without one no
    /// track plays, and that is told once per track.
    pub fn set_music_loader(&mut self, loader: Loader) {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(loader));
        let for_music: Loader = {
            let shared = std::sync::Arc::clone(&shared);
            Box::new(move |path: &str| {
                shared
                    .lock()
                    .map_err(|_| "the reader of the pack's files is locked".to_owned())
                    .and_then(|mut loader| loader(path))
            })
        };
        self.music.set_loader(for_music);
        self.engines.set_loader(shared);
    }

    /// The vehicles' engines and tyres (`audio.vehicle.state`), and the tools and the
    /// actuators of machines (`audio.tool.state`, `audio.actuator.state`), each with the key
    /// of its list: each loop a state lists is a loop voice at its share and its level at
    /// the ear, its side, through the cabin's low-pass, at its pitch; the one-shots (a
    /// starter, a shutdown, a gear change, a dump, a spill, a scrape, an end stop) are cues
    /// when they reach the ear. Nothing of it is in any state hash.
    pub fn engines_follow(&mut self, states: &[(&str, &Value)]) {
        let clock = self.clock;
        let now = self.backend.now_s();
        let when = move |arrival_s: f64| {
            clock
                .filter(|(picture_s, _)| picture_s.is_finite())
                .map_or(arrival_s.max(0.0), |(picture_s, at)| {
                    at + arrival_s - picture_s
                })
                .max(now)
        };
        let known: Vec<String> = self.bus_mix.iter().map(|b| b.name.clone()).collect();
        self.engines.follow(
            states,
            &mut *self.backend,
            &|bus: &str| {
                Arc::from(if known.iter().any(|name| name == bus) {
                    bus
                } else {
                    gamecraft_project::DEFAULT_LAYER_BUS
                })
            },
            when,
        );
    }

    /// What music plays, following `music.state`: the track that plays is a voice where the
    /// session says it is, the one a crossfade goes from keeps sounding, nothing else does.
    /// `world` holds the tracks (`audio.music`). Nothing of it is in any state hash.
    pub fn music_follow(&mut self, state: &Value, world: &gamecraft_world::World) {
        self.music.follow(state, world, &mut *self.backend);
    }

    /// The ambience, following `audio.ambience.state`: a layer whose share is above 0 is a
    /// voice looping the pack's files on its bus, at the layer's volume times its share. The
    /// layers are the bank's (`sounds.ambience` of the pack). Nothing of it is in any state
    /// hash.
    pub fn ambience_follow(&mut self, state: &Value) {
        self.music
            .follow_ambience(state, self.bank.ambience(), &mut *self.backend);
    }

    /// What music sounds now: the tracks, their positions and their gains.
    pub fn music_sounding(&self) -> Vec<music::Sounding> {
        self.music.sounding(self.backend.now_s())
    }

    /// Mixes a frame on: the gains of the buses (the chains, the fades, the ducks by what
    /// sounds under them, the player's volumes) go to the output, and the music is decoded
    /// ahead of what plays. The window calls it every frame ([`Game::mix_from_session`]).
    pub fn poll(&mut self) {
        let now = self.backend.now_s();
        let gains = self.bus_state.gains(&self.bus_mix, &self.player, now);
        for (bus, gain, parent) in gains {
            self.backend.set_bus(&bus, gain, parent.as_deref());
        }
        self.music.poll(&mut *self.backend);
        // A track holds the ducks of its bus, as a sound would.
        for sounding in self.music.sounding(now) {
            let until = now + 0.5;
            self.bus_state.sounds_until(&sounding.bus, until);
        }
    }

    /// Forgets every music voice and every loop voice (another game, another output).
    pub fn stop_music(&mut self) {
        self.music.stop_all(&mut *self.backend);
        self.engines.stop_all(&mut *self.backend);
    }

    /// The bus a cue sounds on: `bus` when the world has it, else `effects`.
    fn bus_of(&self, bus: &str) -> Arc<str> {
        let known = self.bus_mix.iter().any(|b| b.name == bus);
        Arc::from(if known {
            bus
        } else {
            gamecraft_project::DEFAULT_LAYER_BUS
        })
    }

    /// The samples, to choose one as a pack does.
    pub fn bank(&self) -> &Bank {
        &self.bank
    }
}

/// A layered event resolved for one sound reaching the listener ([`Audio::play_layers`]).
struct Sound<'a> {
    name: String,
    index: usize,
    sound: Heard,
    shooter: Option<Shooter>,
    hearing: &'a Hearing,
    when_s: f64,
}

/// A sound reaching the listener as the window takes it: what a `heard` event or an own
/// shot says, with its pan against where the listener looks and its seed.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Heard {
    kind: Kind,
    distance_m: f64,
    miss_m: Option<f64>,
    /// The simulation's level at the ear; `None` for an own shot.
    level_db: Option<f64>,
    arrival_s: f64,
    pan: f32,
    first_person: bool,
    seed: u64,
    /// A blast's band as the event names it.
    band: Option<DistanceBand>,
}

/// What a `heard` event says; `None` for one without a kind, without its arrival, or of a
/// kind the window does not know.
fn heard_of(event: &Value, listener: &Listener) -> Option<Heard> {
    let kind = heard_kind(event)?;
    let (arrive_tick, arrive_offset_s) = (
        event.get("arrive_tick").and_then(Value::as_u64)?,
        event.get("arrive_offset_s").and_then(Value::as_f64)?,
    );
    let point = vec3(event.get("point"));
    let distance_m = event
        .get("distance_m")
        .and_then(Value::as_f64)
        .filter(|d| d.is_finite() && *d >= 0.0)
        .or_else(|| point.and_then(|p| distance3(p, listener.position)))
        .unwrap_or(0.0);
    let miss_m = event
        .get("miss_m")
        .and_then(Value::as_f64)
        .filter(|m| m.is_finite() && *m > 0.0);
    let pan = event
        .get("direction_deg")
        .and_then(Value::as_f64)
        .filter(|d| d.is_finite())
        .map_or(0.0, |d| pan_of(d, listener.yaw_deg));
    let band = event
        .get("distance_band")
        .and_then(Value::as_str)
        .and_then(|band| match band {
            "near" => Some(DistanceBand::Near),
            "middle" => Some(DistanceBand::Middle),
            "far" => Some(DistanceBand::Far),
            _ => None,
        });
    let target = event.get("target").and_then(Value::as_u64).unwrap_or(0);
    let seed = seed_of(&[
        kind as u64,
        target,
        point.map_or(0, |p| p[0].to_bits()),
        point.map_or(0, |p| p[1].to_bits()),
        point.map_or(0, |p| p[2].to_bits()),
        arrive_tick,
        arrive_offset_s.to_bits(),
    ]);
    Some(Heard {
        kind,
        distance_m,
        miss_m,
        level_db: event.get("level_db").and_then(Value::as_f64),
        arrival_s: arrive_tick.saturating_sub(1) as f64 * DT + arrive_offset_s,
        pan,
        first_person: false,
        seed,
        band,
    })
}

/// What the listener's own shot says.
fn own_of(shot: &OwnShot, hearing: &Hearing) -> Heard {
    Heard {
        kind: Kind::OwnShot,
        distance_m: 0.0,
        miss_m: None,
        level_db: None,
        arrival_s: shot.at_s,
        pan: 0.0,
        first_person: true,
        seed: seed_of(&[
            Kind::OwnShot as u64,
            hearing
                .shooter
                .as_ref()
                .and_then(|s| s.event.as_deref())
                .map_or(0, mix_str),
            shot.point[0].to_bits(),
            shot.point[1].to_bits(),
            shot.point[2].to_bits(),
            shot.at_s.to_bits(),
            shot.count,
        ]),
        band: None,
    }
}

/// The name a heard event's kind names.
fn heard_kind(event: &Value) -> Option<Kind> {
    match event.get("kind").and_then(Value::as_str)? {
        "blast" => Some(Kind::Blast),
        "crack" => Some(Kind::Crack),
        "footstep" => Some(Kind::Step),
        "impact" => Some(Kind::Impact),
        "flyby" => Some(Kind::Flyby),
        "signal" => Some(Kind::Signal),
        "burst" => Some(Kind::Burst),
        // A voice is a character's own sound a command started: it plays as a signal does,
        // the event its command named, else the chime (`docs/design/sound.md`, *A voice*).
        "voice" => Some(Kind::Signal),
        "echo" => Some(Kind::Echo),
        "splash" => Some(Kind::Splash),
        _ => None,
    }
}

/// The name of the pack's event a `heard` event of a signal names (`event`), while it is a
/// name the manifest allows.
fn named_event(event: &Value) -> Option<String> {
    event
        .get("sound_event")
        .and_then(Value::as_str)
        .filter(|s| is_environment_name(s))
        .map(str::to_owned)
}

/// The surface a `heard` step event names, for its `step.<surface>` event, or the material
/// of the water area a `heard` splash event names, for its `splash.<material>` event.
fn surface_of(event: &Value) -> Option<String> {
    let kind = event.get("kind").and_then(Value::as_str);
    (kind == Some("footstep") || kind == Some("splash"))
        .then(|| event.get("surface"))
        .flatten()
        .and_then(Value::as_str)
        .filter(|s| is_environment_name(s))
        .map(str::to_owned)
}

fn impact_name(material: Option<&str>) -> String {
    material.map_or_else(|| "impact".to_owned(), |m| format!("impact.{m}"))
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    let list = v?.as_array()?;
    let mut it = list.iter().map(Value::as_f64);
    let out = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(out)
}

fn distance3(a: [f64; 3], b: [f64; 3]) -> Option<f64> {
    let d = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
    (d.is_finite() && d >= 0.0).then(|| d.sqrt())
}

/// The seed of a sound from the bits that identify it: mixed as splitmix64 mixes.
fn seed_of(parts: &[u64]) -> u64 {
    parts.iter().fold(0x9E37_79B9_7F4A_7C15, |h, p| {
        let mut z = h ^ p.wrapping_mul(0xD6E8_FEB8_6659_FD93);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^ (z >> 31)
    })
}

fn mix_str(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// A pack's samples for the window, as [`Bank::with_pack`] reads them.
pub fn bank_of(sounds: &Sounds, load: impl FnMut(&str) -> Result<Vec<u8>, String>) -> Bank {
    Bank::with_pack(sounds, load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::Manifest;
    use serde_json::json;

    const PACK: &str = r#"{"id": "range", "worlds": ["range"], "sounds": {
      "blast": [
        {"model": "assets/models/rifle.glb", "near": "assets/s/rifle_near.wav",
         "middle": "assets/s/rifle_middle.wav", "far": "assets/s/rifle_far.wav"},
        {"near": "assets/s/any_near.wav", "middle": "assets/s/any_middle.wav",
         "far": "assets/s/any_far.wav"}],
      "crack": [
        {"diameter_mm": 5.56, "samples": [
          {"miss_m": 1, "file": "assets/s/crack_1.wav"}, {"miss_m": 5, "file": "assets/s/crack_5.wav"},
          {"miss_m": 20, "file": "assets/s/crack_20.wav"}, {"miss_m": 50, "file": "assets/s/crack_50.wav"}]},
        {"samples": [{"miss_m": 3, "file": "assets/s/crack_other.wav"}]}],
      "step": "assets/s/step.wav"}}"#;

    /// A pack of sound events in a game's draft: a shot with three bodies, a mechanism, a
    /// first-person layer and a tail per environment; a crack with its bands, an air snap
    /// that plays in 60 % of the passes at +-8 dB and a tail per environment.
    const LAYERS: &str = r#"{"id": "range", "worlds": ["range"], "sounds": {
      "events": {
        "rifle.shot": {"loudness_db": 164.0, "environment_from_shooter_beyond_m": 150,
          "layers": [
            {"name": "body_close", "files": ["assets/s/close_a.wav", "assets/s/close_b.wav"],
             "distance_m": [0, 0, 15, 80], "pitch_var": 0.03, "gain_var_db": 1.5},
            {"name": "body_mid", "files": ["assets/s/mid_a.wav", "assets/s/mid_b.wav"],
             "distance_m": [15, 80, 100, 500], "design_m": 30},
            {"name": "body_far", "files": ["assets/s/far_a.wav"], "distance_m": [100, 500, 3000, 3300],
             "design_m": 300},
            {"name": "mech", "files": ["assets/s/mech.wav"], "balance_db": -9,
             "distance_m": [0, 0, 10, 20], "lowpass_beyond_m": 15},
            {"name": "fp", "files": [{"file": "assets/s/fp.wav", "gain_db": 2.0}], "balance_db": -50,
             "first_person": "only"},
            {"name": "er_street", "files": ["assets/s/er_street.wav"], "balance_db": -12.8,
             "environment": ["street", "houses"], "design_m": 10},
            {"name": "er_open", "files": ["assets/s/er_open.wav"], "balance_db": -15.4,
             "environment": ["open"], "design_m": 10},
            {"name": "tail_close_street", "files": ["assets/s/tail_street_1.wav", "assets/s/tail_street_2.wav",
                                                    "assets/s/tail_street_3.wav"],
             "balance_db": 2.3, "distance_m": [0, 0, 300, 600], "environment": ["street", "houses"],
             "stereo_spread": 0.35, "design_m": 10},
            {"name": "tail_close_open", "files": ["assets/s/tail_open.wav"], "balance_db": -4.5,
             "distance_m": [0, 0, 300, 600], "environment": ["open"], "design_m": 10}
          ]},
        "crack.5.56": {"loudness_db": 150.7, "layers": [
            {"name": "crack_veryclose", "files": ["assets/s/crack_vc.wav"], "balance_db": 6,
             "miss_m": [0, 0, 10, 15]},
            {"name": "crack_close", "files": ["assets/s/crack_cl.wav"], "balance_db": 3,
             "miss_m": [10, 15, 55, 75]},
            {"name": "crack_mid", "files": ["assets/s/crack_mid.wav"], "balance_db": 1,
             "miss_m": [55, 75, 140, 180]},
            {"name": "air_snap", "files": ["assets/s/snap.wav"], "balance_db": -37.1,
             "miss_m": [0, 0, 10, 15], "chance": 0.6, "gain_var_db": 8},
            {"name": "crack_tail_street", "files": ["assets/s/crack_tail_street.wav"], "balance_db": -1,
             "environment": ["street", "houses"]}
          ]},
        "impact.concrete": {"loudness_db": 163.9, "layers": [
          {"name": "impact_concrete", "files": ["assets/s/impact_concrete.wav"],
           "distance_m": [0, 0, 50, 60]}]},
        "step": {"loudness_db": 60.0, "layers": [
          {"name": "step", "files": ["assets/s/step.wav"]}]},
        "step.grass": {"loudness_db": 55.0, "layers": [
          {"name": "step_grass", "files": ["assets/s/step_grass.wav"]}]},
        "step.stone": {"loudness_db": 68.0, "layers": [
          {"name": "step_stone", "files": ["assets/s/step_stone.wav"]}]},
        "flyby": {"loudness_db": 100.0, "layers": [
          {"name": "flyby_close", "files": ["assets/s/flyby_close.wav"],
           "miss_m": [0, 0, 10, 20]},
          {"name": "flyby_far", "files": ["assets/s/flyby_far.wav"],
           "miss_m": [10, 20, 180, 200]}]}
      },
      "file_gain_db": {"assets/s/er_street.wav": 0.5},
      "step": "assets/s/step.wav"}}"#;

    /// A bank of the first cut's pack above, every file a short tone.
    fn pack_bank() -> Bank {
        let sounds = Manifest::parse(PACK, "pack.json").unwrap().sounds;
        bank_of(&sounds, |_path| {
            Ok(sample::test_wav(8000, &[(0.5, 0.5), (0.25, 0.25)]))
        })
    }

    /// A bank of the layered pack above, every file a tone.
    fn layered_bank() -> Bank {
        let sounds = Manifest::parse(LAYERS, "pack.json").unwrap().sounds;
        bank_of(&sounds, |_path| {
            Ok(sample::test_wav(8000, &[(0.5, 0.5), (0.25, 0.25)]))
        })
    }

    fn heard(kind: &str, arrive_tick: u64, offset_s: f64, level_db: f64, more: Value) -> Value {
        let mut event = json!({
            "tick": arrive_tick, "event": "heard", "who": 3, "target": 2,
            "point": [0.0, 1.5, 0.0], "kind": kind, "level_db": level_db,
            "arrive_tick": arrive_tick, "arrive_offset_s": offset_s,
        });
        if let Some(more) = more.as_object() {
            event
                .as_object_mut()
                .unwrap()
                .extend(more.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        event
    }

    fn m4() -> Shooter {
        Shooter {
            weapon: Some("assets/models/rifle.glb".to_owned()),
            calibre_mm: Some(5.56),
            event: Some("rifle.shot".to_owned()),
            shot_db: Some(160.0),
            unsilenced_db: Some(160.0),
            speed_mps: Some(900.0),
        }
    }

    fn names_of(audio: &Audio) -> Vec<String> {
        audio
            .played()
            .iter()
            .map(|p| p.sample.rsplit('/').next().unwrap_or("").to_owned())
            .collect()
    }

    #[test]
    fn a_blast_is_played_at_its_arrival_time_from_its_band_and_side() {
        let mut audio = Audio::silent(pack_bank());
        audio.set_listener(Listener {
            position: [0.0, 1.65, -686.0],
            yaw_deg: 0.0,
        });
        // The picture shows tick 10 while the output's clock is 0.
        audio.sync(10.0 * DT);
        // A blast 686 m away arrives at the end of tick 130: 2 s after the shot at tick 10.
        audio.hear(
            &heard(
                "blast",
                130,
                DT,
                97.4,
                json!({"distance_band": "far", "direction_deg": 180.0}),
            ),
            Some(Shooter {
                weapon: Some("assets/models/rifle.glb".to_owned()),
                calibre_mm: None,
                ..Shooter::default()
            }),
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "assets/s/rifle_far.wav", "its weapon");
        assert!(
            (played[0].when_s - 2.0).abs() < 1e-9,
            "{}",
            played[0].when_s
        );
        assert!((f64::from(played[0].gain) - f64::from(gain_of(97.4))).abs() < 1e-6);
        assert!(
            played[0].pan.abs() < 1e-6,
            "from behind: both ears: {}",
            played[0].pan
        );
        // The first cut's sample plays as it is: no filter, its own rate.
        assert_eq!((played[0].lowpass_hz, played[0].rate), (None, 1.0));
        // A launcher whose weapon has no entry takes the default one; and from the west while
        // looking north it is at the left ear.
        audio.hear(
            &heard(
                "blast",
                130,
                DT,
                97.4,
                json!({"distance_band": "near", "direction_deg": 90.0}),
            ),
            None,
        );
        assert_eq!(audio.backend_played()[1].sample, "assets/s/any_near.wav");
        assert_eq!(audio.backend_played()[1].pan, -1.0);
    }

    #[test]
    fn a_crack_is_played_before_the_blast_with_the_sample_of_its_miss() {
        let mut audio = Audio::silent(pack_bank());
        audio.sync(0.0);
        // The crack of a round passing 5 m away reaches the ear in tick 42; its blast, 600 m
        // off, in tick 106.
        audio.hear(
            &heard(
                "crack",
                42,
                0.0138,
                129.5,
                json!({"miss_m": 5.0, "direction_deg": 112.4}),
            ),
            Some(Shooter {
                weapon: None,
                calibre_mm: Some(5.56),
                ..Shooter::default()
            }),
        );
        audio.hear(
            &heard("blast", 106, 0.016, 98.4, json!({"distance_band": "far"})),
            Some(Shooter::default()),
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 2);
        assert_eq!(played[0].sample, "assets/s/crack_5.wav");
        assert!(
            (played[0].when_s - 0.6971).abs() < 1e-3,
            "{}",
            played[0].when_s
        );
        assert!(played[0].when_s < played[1].when_s, "the crack first");
        assert!(
            (played[1].when_s - 1.766).abs() < 1e-3,
            "{}",
            played[1].when_s
        );
        // A miss of 12 m is nearer 20 than 5 (as a ratio); of 0.5 m, the 1 m sample.
        let bank = pack_bank();
        assert_eq!(bank.crack(5.56, 12.0).name, "assets/s/crack_20.wav");
        assert_eq!(bank.crack(5.56, 0.5).name, "assets/s/crack_1.wav");
        // Another calibre takes the entry for every round; a bank without one, the nearest
        // calibre's; a bank without any, the window's own.
        assert_eq!(bank.crack(7.62, 5.0).name, "assets/s/crack_other.wav");
        assert_eq!(
            bank.crack(5.6, 5.0).name,
            "assets/s/crack_5.wav",
            "5.6 is 5.56"
        );
        assert_eq!(Bank::own().crack(5.56, 5.0).name, "synth:crack");
    }

    #[test]
    fn a_sound_that_arrived_before_the_picture_shows_now_plays_now() {
        let mut audio = Audio::silent(Bank::own());
        audio.sync(50.0 * DT);
        audio.hear(&heard("footstep", 40, 0.0, 55.0, json!({})), None);
        let played = audio.backend_played();
        assert_eq!(played[0].when_s, 0.0, "not in the past");
        assert_eq!(played[0].sample, "synth:step");
    }

    #[test]
    fn a_voice_reaches_the_players_ear_as_a_signal_does() {
        // A voice is a character's own sound a command started (`docs/design/sound.md`,
        // *A voice*): the player's ear has the same floor, and the window plays it as it
        // plays a signal, the pack's event the command named, else the chime. Only what a
        // behaviour does with it is by side, and that is not the window's.
        let mut audio = Audio::silent(Bank::own());
        audio.sync(0.0);
        audio.hear(
            &heard(
                "signal",
                10,
                0.0,
                85.0,
                json!({"distance_m": 3.0, "sound_event": "bell.ring"}),
            ),
            None,
        );
        audio.hear(
            &heard(
                "voice",
                10,
                0.0,
                85.0,
                json!({"distance_m": 3.0, "sound_event": "hurt.groan"}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 2);
        let (signal, voice) = (played[0].clone(), played[1].clone());
        assert_eq!(signal.sample, "synth:chime");
        assert_eq!(voice.sample, "synth:chime", "the same path as a signal's");
        assert_eq!(voice.gain, signal.gain);
        assert_eq!(voice.pan, signal.pan);
        assert_eq!(voice.when_s, signal.when_s);
    }

    #[test]
    fn a_burst_plays_a_blast_when_the_pack_has_none() {
        let mut audio = Audio::silent(Bank::own());
        audio.sync(0.0);
        audio.hear(
            &heard(
                "burst",
                10,
                0.0,
                110.0,
                json!({"distance_m": 40.0, "sound_event": "big.bang"}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "synth:blast");
    }

    #[test]
    fn volume_and_mute_and_events_the_window_does_not_know() {
        let mut audio = Audio::silent(Bank::own());
        audio.set_volume(0.5);
        audio.sync(0.0);
        audio.hear(&heard("impact", 10, 0.0, 85.0, json!({})), None);
        let gain = audio.backend_played()[0].gain;
        assert!((f64::from(gain) - f64::from(gain_of(85.0) * 0.5)).abs() < 1e-7);
        // A world without settings: no kind, nothing.
        audio.hear(
            &json!({"tick": 1, "event": "heard", "who": 3, "target": 2, "point": [0.0, 1.5, 0.0]}),
            None,
        );
        audio.hear(
            &json!({"kind": "thunder", "level_db": 100.0, "arrive_tick": 1, "arrive_offset_s": 0.0}),
            None,
        );
        audio.hear(&json!({"kind": "blast", "level_db": "loud"}), None);
        assert_eq!(audio.backend_played().len(), 1);
        // Muted: nothing is played; unmuted again.
        assert!(audio.toggle_mute());
        audio.hear(&heard("impact", 10, 0.0, 85.0, json!({})), None);
        assert_eq!(audio.backend_played().len(), 1);
        assert!(!audio.toggle_mute());
        audio.set_volume(2.0);
        assert_eq!(audio.volume(), 1.0);
        audio.set_volume(f32::NAN);
        assert_eq!(audio.volume(), 0.0);
    }

    #[test]
    fn the_mix_compresses_the_levels() {
        assert_eq!(gain_of(f64::NAN), 0.0);
        assert_eq!(gain_of(160.0), 1.0);
        assert!((f64::from(gain_of(120.0)) - 1.0).abs() < 1e-6);
        assert!((20.0 * (f64::from(gain_of(40.0))).log10() + 48.0).abs() < 1e-3);
        assert!((20.0 * (f64::from(gain_of(60.0))).log10() + 36.0).abs() < 1e-3);
        assert!((20.0 * (f64::from(gain_of(85.0))).log10() + 21.0).abs() < 1e-3);
        assert_eq!(pan_of(90.0, 0.0), -1.0, "west is left when looking north");
        assert_eq!(pan_of(270.0, 0.0), 1.0);
        assert_eq!(pan_of(0.0, 0.0), 0.0);
        assert_eq!(pan_of(45.0, 45.0), 0.0, "where the listener looks");
        assert!((pan_of(100.0, 10.0) + 1.0).abs() < 1e-6);
    }

    fn in_zones(listener: &str, source: &str) -> Hearing {
        Hearing {
            listener_environment: Some(listener.to_owned()),
            source_environment: Some(source.to_owned()),
            shooter: Some(m4()),
            ..Hearing::default()
        }
    }

    #[test]
    fn a_layered_shot_plays_by_distance_environment_and_listener() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        assert!(audio.layered());
        // At 5 m in the street: the close body, the mechanism, the street's reflections and
        // its tail as a wide bed (two files); the mid and far bodies have no weight, and the
        // first-person layer is not for another's shot.
        // Heard as the simulation hears this launcher (160 dB at 1 m less 14 dB).
        let level_5m = 164.0 - 20.0 * 5.0f64.log10();
        let mut h = in_zones("street", "street");
        h.event = Some(heard(
            "blast",
            10,
            0.0,
            160.0 - 20.0 * 5.0f64.log10(),
            json!({"distance_m": 5.0, "direction_deg": 90.0}),
        ));
        audio.hear_in(h);
        // One of the two close files, the mechanism, the reflections and two of the three
        // tail files (a bed of two, 3 dB down each), the loudest layers first.
        let names = names_of(&audio);
        let layers: Vec<String> = names
            .iter()
            .map(|n| {
                n.trim_end_matches(".wav")
                    .split('_')
                    .next()
                    .unwrap_or("")
                    .to_owned()
            })
            .collect();
        assert_eq!(layers, ["close", "tail", "tail", "mech", "er"], "{names:?}");
        let find = |audio: &Audio, part: &str| -> backend::Played {
            audio
                .backend_played()
                .iter()
                .find(|p| {
                    let name = p.sample.rsplit('/').next().unwrap_or("");
                    name.starts_with(part)
                })
                .unwrap()
                .clone()
        };
        let close = find(&audio, "close_");
        let mech = find(&audio, "mech");
        let er = find(&audio, "er_");
        // The level: the event's 164 dB less 14 dB for 5 m, the balance and the file's gain,
        // with the layer's gain variance of 1.5 dB; the gain of it through the window's
        // compression, times the fade's weight.
        let close_db = 20.0 * f64::from(close.gain).log10();
        let level = level_5m;
        assert!(
            (close_db - f64::from(close.gain_of_db(level + 1.5)).log10() * 20.0).abs() < 3.2,
            "{}",
            close_db
        );
        assert!(
            (f64::from(close.rate) - 1.0).abs() <= 0.031,
            "{}",
            close.rate
        );
        // The mechanism is 9 dB under the body; its low-pass from 15 m: none at 5 m.
        assert_eq!(mech.lowpass_hz, None);
        // The early reflections carry the pack's table gain of +0.5 dB; the tail is two
        // different files at the two sides, 3 dB down each.
        let er_db = 20.0 * f64::from(er.gain).log10();
        assert!((er_db - 20.0 * f64::from(er.gain_of_db(level - 12.8 + 0.5)).log10()).abs() < 0.2);
        let tail: Vec<(String, f32)> = audio
            .backend_played()
            .iter()
            .filter(|p| p.sample.contains("tail_"))
            .map(|p| (p.sample.clone(), p.pan))
            .collect();
        assert_eq!(tail.len(), 2, "the bed is two voices");
        assert_ne!(tail[0].0, tail[1].0);
        assert_eq!((tail[0].1, tail[1].1), (-0.35, 0.35));
        // At 300 m with the shooter in a street and the listener on open ground: the mid and
        // the far body in half each, no mechanism, and the tails from where it was fired.
        let mut h = in_zones("open", "street");
        h.event = Some(heard(
            "blast",
            10,
            0.0,
            114.0,
            json!({"distance_m": 300.0, "direction_deg": 90.0}),
        ));
        audio.backend_clear();
        audio.hear_in(h);
        let names = names_of(&audio);
        assert!(names.iter().any(|n| n.starts_with("mid_")), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("far_")), "{names:?}");
        assert!(
            names
                .iter()
                .all(|n| !n.starts_with("mech") && !n.starts_with("close")),
            "{names:?}"
        );
        assert!(
            names
                .iter()
                .filter(|n| n.starts_with("er_") || n.starts_with("tail"))
                .all(|n| n.contains("street")),
            "the shooter's zone: {names:?}"
        );
        assert!(names.iter().all(|n| !n.contains("open")), "{names:?}");
        // The weights: half each for the bodies.
        let level_mid = 164.0 - 20.0 * 300.0f64.log10();
        for part in ["mid_", "far_"] {
            let v = audio
                .backend_played()
                .iter()
                .find(|p| p.sample.contains(part))
                .unwrap();
            let db = 20.0 * f64::from(v.gain).log10();
            assert!(
                (db - 20.0 * f64::from(v.gain_of_db(level_mid)).log10() + 6.0206).abs() < 0.2,
                "{part}"
            );
        }
        // Within 150 m the listener's zone says: at 100 m on open ground the open tail.
        let mut h = in_zones("open", "street");
        h.event = Some(heard("blast", 10, 0.0, 124.0, json!({"distance_m": 100.0})));
        audio.backend_clear();
        audio.hear_in(h);
        assert!(
            names_of(&audio).iter().any(|n| n == "tail_open.wav"),
            "{:?}",
            names_of(&audio)
        );
        // What the simulation took for a wall is taken here too: at 300 m the mid body is at
        // 114.5 dB, where the window's compression still hears a change; the same blast heard
        // 6 dB softer (the same seed, the same variance) plays 6 dB softer before the
        // compression, 1.8 dB after it (0.6 of 6).
        let level_300 = 160.0 - 20.0 * 300.0f64.log10() - 10.0 * 0.3;
        let mut h = in_zones("street", "street");
        h.event = Some(heard(
            "blast",
            10,
            0.0,
            level_300,
            json!({"distance_m": 300.0, "direction_deg": 90.0}),
        ));
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear_in(h.clone());
        let mid_db = 20.0 * f64::from(find(&audio, "mid_").gain).log10();
        h.event = Some(heard(
            "blast",
            10,
            0.0,
            level_300 - 6.0,
            json!({"distance_m": 300.0, "direction_deg": 90.0}),
        ));
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear_in(h);
        let walled_db = 20.0 * f64::from(find(&audio, "mid_").gain).log10();
        assert!(
            (walled_db - mid_db + 6.0 * 0.6).abs() < 0.01,
            "{walled_db} against {mid_db}"
        );
    }

    #[test]
    fn the_shooter_hears_its_own_shot_with_the_first_person_layer() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        audio.hear_in(Hearing {
            own_shot: Some(OwnShot {
                point: [0.0, 1.5, 0.0],
                at_s: 0.5,
                count: 7,
            }),
            shooter: Some(m4()),
            listener_environment: Some("open".to_owned()),
            ..Hearing::default()
        });
        let names = names_of(&audio);
        assert!(names.contains(&"fp.wav".to_owned()), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("close_")), "{names:?}");
        assert!(names.iter().all(|n| !n.contains("mid_")), "{names:?}");
        let fp = audio
            .backend_played()
            .iter()
            .find(|p| p.sample.ends_with("fp.wav"))
            .unwrap();
        // 164 at the ear (1 m), less the balance of 50 and the file's gain of 2: 116 dB.
        assert!(
            (20.0 * f64::from(fp.gain).log10() - 20.0 * f64::from(fp.gain_of_db(116.0)).log10())
                .abs()
                < 1e-4
        );
        assert_eq!(fp.pan, 0.0);
        // A suppressed launcher: 25 dB less on every layer.
        let mut h = Hearing {
            own_shot: Some(OwnShot {
                point: [0.0, 1.5, 0.0],
                at_s: 1.5,
                count: 8,
            }),
            listener_environment: Some("open".to_owned()),
            ..Hearing::default()
        };
        h.shooter = Some(Shooter {
            shot_db: Some(135.0),
            ..m4()
        });
        audio.backend_clear();
        audio.hear_in(h.clone());
        let fp = audio
            .backend_played()
            .iter()
            .find(|p| p.sample.ends_with("fp.wav"))
            .unwrap();
        assert!(
            (20.0 * f64::from(fp.gain).log10()
                - 20.0 * f64::from(fp.gain_of_db(116.0 - 25.0)).log10())
            .abs()
                < 1e-4
        );
        // The same shot again draws the same; another count another file, mostly.
        let first = names_of(&audio);
        let mut other = 0;
        for count in 20..40 {
            h.own_shot = Some(OwnShot {
                point: [0.0, 1.5, 0.0],
                at_s: 2.0 + count as f64 * DT,
                count,
            });
            audio.backend_clear();
            audio.hear_in(h.clone());
            if names_of(&audio)[0] != first[0] {
                other += 1;
            }
        }
        assert!(other >= 8, "{other} of 20 counts play another file");
    }

    #[test]
    fn a_crack_plays_its_band_and_the_air_snap_in_six_of_ten_passes() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        let mut h = in_zones("street", "street");
        h.event = Some(heard(
            "crack",
            42,
            0.0,
            148.0,
            json!({"miss_m": 3.0, "distance_m": 5.4, "direction_deg": 112.4}),
        ));
        audio.hear_in(h.clone());
        let names = names_of(&audio);
        assert!(names.contains(&"crack_vc.wav".to_owned()), "{names:?}");
        assert!(
            names.contains(&"crack_tail_street.wav".to_owned()),
            "{names:?}"
        );
        assert!(names.iter().all(|n| !n.contains("crack_cl")), "{names:?}");
        // The level: the crack's 150.7 less its law over 3 m of miss (15 dB a decade), plus
        // the band's 6.
        let vc = audio.backend_played()[0].gain;
        let level = 150.7 + 6.0 - 15.0 * 3.0f64.log10();
        assert!(
            (20.0 * f64::from(vc).log10() - 20.0 * f64::from(gain_of(level)).log10()).abs() < 0.2
        );
        // The air snap: about 60 % of 1000 seeded passes.
        let mut snapped = 0;
        for tick in 100..1100 {
            h.event = Some(heard(
                "crack",
                tick,
                0.0,
                148.0,
                json!({"miss_m": 3.0, "distance_m": 5.4}),
            ));
            audio.backend_clear();
            audio.hear_in(h.clone());
            snapped += usize::from(names_of(&audio).iter().any(|n| n == "snap.wav"));
        }
        assert!(snapped > 540 && snapped < 660, "{snapped}");
        // At 40 m of miss none of the close bands: the close band alone with the crack's tail.
        h.event = Some(heard(
            "crack",
            10,
            0.0,
            120.0,
            json!({"miss_m": 40.0, "distance_m": 50.0}),
        ));
        audio.backend_clear();
        audio.hear_in(h);
        let names = names_of(&audio);
        assert_eq!(
            names,
            ["crack_cl.wav", "crack_tail_street.wav"],
            "at 40 m: {names:?}"
        );
        assert!(
            audio
                .backend_played()
                .iter()
                .all(|p| p.sample != "assets/s/crack_vc.wav")
        );
    }

    #[test]
    fn the_hdr_window_culls_what_lies_under_a_close_shot_and_lets_it_back() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        // A close shot of the draft at 1 m: the step's `distance_m` of 0.5 is under a metre,
        // where the law takes nothing off.
        let mut h = in_zones("street", "street");
        h.event = Some(heard("blast", 10, 0.0, 164.0, json!({"distance_m": 1.0})));
        audio.hear_in(h.clone());
        let shot_voices = audio.played().len();
        assert!(shot_voices >= 4);
        // A step (60 dB at the ear) is a hundred decibels under the shot: culled, while the
        // shot's layers sound and until the top has fallen. Their tones last a quarter of a
        // millisecond, so by the HDR's clock nothing sounds a moment later; the top still
        // falls at only 40 dB a second from 164.
        audio.backend_clear();
        let step = heard("footstep", 11, 0.0, 114.0, json!({"distance_m": 0.5}));
        audio.hear_in(Hearing {
            event: Some(step.clone()),
            listener_environment: Some("street".to_owned()),
            ..Hearing::default()
        });
        assert!(audio.played().is_empty(), "{:?}", names_of(&audio));
        assert_eq!(audio.take_culled(), 1, "the step was culled by the window");
        // The tones are 0.25 ms long: nothing sounds a moment later, and the top falls 40
        // dB a second from 164: two seconds on it is under 90, and the step at 114 (60 dB of
        // the event less nothing at half a metre... its own level through the law) is let
        // in.
        audio.backend.advance_to(2.0);
        let step = heard("footstep", 11, 0.0, 114.0, json!({"distance_m": 0.5}));
        audio.hear_in(Hearing {
            event: Some(step),
            listener_environment: Some("street".to_owned()),
            ..Hearing::default()
        });
        assert_eq!(names_of(&audio), ["step.wav"]);
        assert_eq!(audio.take_culled(), 0);
        // A wider window lets it back at once: 120 dB of window.
        audio.set_hdr(120.0, 1.0);
        let mut h = in_zones("street", "street");
        h.event = Some(heard("blast", 20, 0.0, 164.0, json!({"distance_m": 1.0})));
        audio.hear_in(h.clone());
        audio.backend_clear();
        audio.hear_in(Hearing {
            event: Some(heard("footstep", 21, 0.0, 114.0, json!({}))),
            ..Hearing::default()
        });
        assert_eq!(names_of(&audio), ["step.wav"]);
        // Muted: nothing, and nothing culled.
        audio.set_muted(true);
        h.event = Some(heard("blast", 30, 0.0, 164.0, json!({"distance_m": 1.0})));
        audio.backend_clear();
        audio.hear_in(h);
        assert!(audio.played().is_empty());
    }

    #[test]
    fn the_same_sound_draws_the_same_and_another_sound_another_file() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        let at = |tick: u64| {
            let mut h = in_zones("street", "street");
            h.event = Some(heard(
                "blast",
                tick,
                0.0,
                164.0,
                json!({"distance_m": 1.0, "direction_deg": 45.0}),
            ));
            h
        };
        // A replay (another window fed the same sounds from the start) sounds the same:
        // the same files, rates, pans and filters, in the same order.
        let take = |audio: &Audio| -> Vec<(String, f32, f32, Option<f32>, f32)> {
            audio
                .played()
                .iter()
                .map(|p| {
                    (
                        p.sample.clone(),
                        p.gain,
                        p.pan,
                        p.lowpass_hz,
                        (f64::from(p.rate) * 10_000.0).round() as f32,
                    )
                })
                .collect()
        };
        let mut replay = Audio::silent(layered_bank());
        replay.sync(0.0);
        for tick in [10, 11, 12] {
            audio.backend_clear();
            audio.hdr_mut().reset();
            replay.backend_clear();
            replay.hdr_mut().reset();
            audio.hear_in(at(tick));
            replay.hear_in(at(tick));
            assert_eq!(take(&audio), take(&replay), "tick {tick}");
        }
        assert!(take(&audio).len() >= 5);
        let close_of = |audio: &Audio| -> String {
            audio
                .backend_played()
                .iter()
                .find(|p| p.sample.contains("close_"))
                .unwrap()
                .sample
                .clone()
        };
        let first_close = close_of(&audio);
        // Another tick of arrival (another shot): other files, mostly, and never the file
        // of the play before.
        let mut changed = 0;
        let mut previous = String::new();
        for tick in 11..31 {
            audio.backend_clear();
            audio.hdr_mut().reset();
            audio.hear_in(at(tick));
            let close = close_of(&audio);
            assert_ne!(close, previous, "the same file twice in a row");
            changed += usize::from(close != first_close);
            previous = close;
        }
        assert!(changed >= 7, "{changed} of 20");
        // A world without air filters nothing, and a world of thick air filters sooner.
        let mut h = at(40);
        h.event = Some(heard("blast", 40, 0.0, 120.0, json!({"distance_m": 200.0})));
        audio.backend_clear();
        audio.hear_in(h.clone());
        let mid = audio
            .played()
            .iter()
            .find(|p| p.sample.contains("mid_"))
            .unwrap();
        // The mid body carries 30 m of air; 170 m more take 3 dB at about 1.8 kHz.
        let hz = f64::from(mid.lowpass_hz.unwrap());
        assert!(hz > 1500.0 && hz < 2200.0, "{hz}");
        audio.set_air(0.0);
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear_in(h);
        assert!(audio.played().iter().all(|p| p.lowpass_hz.is_none()));
        audio.set_air(40.0);
        audio.backend_clear();
        audio.hdr_mut().reset();
        let mut h = at(41);
        h.event = Some(heard("blast", 41, 0.0, 120.0, json!({"distance_m": 200.0})));
        audio.hear_in(h);
        let mid = audio
            .played()
            .iter()
            .find(|p| p.sample.contains("mid_"))
            .unwrap();
        let thick = f64::from(mid.lowpass_hz.unwrap());
        assert!(thick < hz / 1.5 && thick > 700.0, "{thick} against {hz}");
    }

    #[test]
    fn an_impact_by_material_and_a_step_by_event() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        audio.hear_in(Hearing {
            event: Some(heard("impact", 10, 0.0, 150.0, json!({"distance_m": 3.0}))),
            material: Some("concrete".to_owned()),
            ..Hearing::default()
        });
        assert_eq!(names_of(&audio), ["impact_concrete.wav"]);
        // Unknown material: the first cut's one sample.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear_in(Hearing {
            event: Some(heard("impact", 10, 0.0, 150.0, json!({"distance_m": 3.0}))),
            material: Some("wood".to_owned()),
            ..Hearing::default()
        });
        assert_eq!(names_of(&audio), ["synth:impact"]);
        // A step: the pack's `step` event before its one sample.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear_in(Hearing {
            event: Some(heard("footstep", 10, 0.0, 60.0, json!({"distance_m": 2.0}))),
            ..Hearing::default()
        });
        // Through the event's law (60 dB at 1 m, 6 dB less at 2 m), not the one sample's.
        assert_eq!(names_of(&audio), ["step.wav"]);
        assert!((audio.played()[0].gain - gain_of(60.0 - 20.0 * 2.0f64.log10())).abs() < 1e-7);
        // The bank finds a crack event by the calibre its name says.
        let bank = layered_bank();
        let (shot, _) = bank.event("rifle.shot").unwrap();
        assert_eq!(bank.crack_event(shot, 5.56), Some("crack.5.56"));
        assert_eq!(
            bank.crack_event(shot, 5.63),
            Some("crack.5.56"),
            "the nearest"
        );
        assert_eq!(
            bank.impact_event(Some("concrete"))
                .map(|(e, _)| e.layers[0].name.as_str()),
            Some("impact_concrete")
        );
        assert!(bank.impact_event(Some("wood")).is_none());
        assert!(bank.step_event().is_some());
        assert!(bank.flyby_event().is_some());
        assert!(!Bank::own().events().next().is_some());
    }

    #[test]
    fn a_flyby_plays_the_packs_event_by_its_miss_or_the_windows_own() {
        // 3 m of miss: the close layer whole, through the event's law by the miss distance
        // (100 dB at 1 m, 4.8 less at 3 m), when it reaches the ear.
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        let event = |miss: f64| {
            heard(
                "flyby",
                42,
                0.0149,
                95.2,
                json!({"miss_m": miss, "speed_mps": 899.0, "distance_m": miss}),
            )
        };
        audio.hear(&event(3.0), None);
        assert_eq!(names_of(&audio), ["flyby_close.wav"]);
        let played = audio.backend_played();
        assert!((played[0].when_s - (41.0 * DT + 0.0149)).abs() < 1e-9);
        assert!(
            (f64::from(played[0].gain) - f64::from(gain_of(100.0 - 10.0 * 3.0f64.log10()))).abs()
                < 1e-6,
            "{}",
            played[0].gain
        );
        // 12 m: whole in neither, both layers at their fade's weight.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear(&event(12.0), None);
        let mut names = names_of(&audio);
        names.sort();
        assert_eq!(names, ["flyby_close.wav", "flyby_far.wav"]);
        // 100 m: the far layer only; and always by the listener's environment.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear(&event(100.0), None);
        assert_eq!(names_of(&audio), ["flyby_far.wav"]);
        // Without the event, the window's own flyby at the simulation's level.
        let mut audio = Audio::silent(pack_bank());
        audio.sync(0.0);
        audio.hear(
            &heard(
                "flyby",
                42,
                0.0149,
                93.0,
                json!({"miss_m": 5.0, "speed_mps": 899.0, "direction_deg": 90.0}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "synth:flyby");
        assert!((f64::from(played[0].gain) - f64::from(gain_of(93.0))).abs() < 1e-6);
        assert_eq!(played[0].pan, -1.0, "from the west, at the left ear");
    }

    #[test]
    fn a_step_switches_on_the_surface_under_the_foot() {
        let mut audio = Audio::silent(layered_bank());
        audio.sync(0.0);
        let step = |more: Value| heard("footstep", 10, 0.0, 60.0, more);
        // Stone: the pack's `step.stone` event, at its own loudness.
        audio.hear(&step(json!({"distance_m": 2.0, "surface": "stone"})), None);
        assert_eq!(names_of(&audio), ["step_stone.wav"]);
        assert!((audio.played()[0].gain - gain_of(68.0 - 20.0 * 2.0f64.log10())).abs() < 1e-7);
        // Grass, softer; a surface the pack has no event for: the one step event; no
        // surface at all: the same.
        for (surface, name, loudness) in
            [("grass", "step_grass.wav", 55.0), ("mud", "step.wav", 60.0)]
        {
            audio.backend_clear();
            audio.hdr_mut().reset();
            let mut more = json!({"distance_m": 2.0});
            if surface != "mud" {
                more["surface"] = json!(surface);
            }
            audio.hear(&step(more), None);
            assert_eq!(names_of(&audio), [name], "{surface}");
            let gain = audio.played()[0].gain;
            assert!(
                (gain - gain_of(loudness - 20.0 * 2.0f64.log10())).abs() < 1e-7,
                "{surface}"
            );
        }
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear(
            &step(json!({"distance_m": 2.0, "surface": "not a name!"})),
            None,
        );
        assert_eq!(
            names_of(&audio),
            ["step.wav"],
            "a surface that is no name switches nothing"
        );
    }

    /// A pack with two splash events: one for every water and one for mud.
    const SPLASH: &str = r#"{"id": "range", "worlds": ["range"], "sounds": {"events": {
      "splash": {"loudness_db": 95.0, "layers": [
        {"name": "splash", "files": ["assets/s/splash.wav"]}]},
      "splash.mud": {"loudness_db": 90.0, "layers": [
        {"name": "splash_mud", "files": ["assets/s/splash_mud.wav"]}]}
    }}}"#;

    fn splash_bank() -> Bank {
        let sounds = Manifest::parse(SPLASH, "pack.json").unwrap().sounds;
        bank_of(&sounds, |_path| {
            Ok(sample::test_wav(8000, &[(0.5, 0.5), (0.25, 0.25)]))
        })
    }

    #[test]
    fn a_splash_plays_the_packs_event_by_the_water_s_material_or_the_windows_own() {
        // The pack's event is the splash of a landing at 5 m/s (95 dB at 1 m): what the
        // simulation heard under that is taken off it, and never a boost. A landing from 3 m
        // goes in at 7.7 m/s, 98.7 dB at 1 m: over the reference, so whole; 4 m from the ear,
        // in mud.
        let landing_1m = 98.7;
        let splash = |surface: &str, level_1m: f64| {
            heard(
                "splash",
                10,
                0.0,
                level_1m - 20.0 * 4.0f64.log10(),
                json!({"distance_m": 4.0, "surface": surface}),
            )
        };
        let mut audio = Audio::silent(splash_bank());
        audio.sync(0.0);
        audio.set_air(0.0);
        audio.hear(&splash("mud", landing_1m), None);
        assert_eq!(names_of(&audio), ["splash_mud.wav"]);
        let gain = audio.played()[0].gain;
        assert!(
            (gain - gain_of(90.0 - 20.0 * 4.0f64.log10())).abs() < 1e-7,
            "over the reference is no boost: {gain}"
        );
        // Water the pack has no event for: the one `splash` event, the same way.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear(&splash("water", landing_1m), None);
        assert_eq!(names_of(&audio), ["splash.wav"]);
        let gain = audio.played()[0].gain;
        assert!(
            (gain - gain_of(95.0 - 20.0 * 4.0f64.log10())).abs() < 1e-7,
            "over the reference is no boost: {gain}"
        );
        // A round at 900 m/s, 20 dB under the landing's reference (84.5 dB at 1 m): the event,
        // that much softer.
        audio.backend_clear();
        audio.hdr_mut().reset();
        let round_1m = 75.0 + 20.0 * 3.0f64.log10();
        audio.hear(&splash("water", round_1m), None);
        assert_eq!(names_of(&audio), ["splash.wav"]);
        let gain = audio.played()[0].gain;
        assert!(
            (gain - gain_of(95.0 + (round_1m - 95.0) - 20.0 * 4.0f64.log10())).abs() < 1e-7,
            "{gain}"
        );
        // A suppressed shooter's round: the suppressor takes nothing off the water.
        let mut audio = Audio::silent(splash_bank());
        audio.sync(0.0);
        audio.set_air(0.0);
        let mut suppressed = m4();
        suppressed.shot_db = Some(140.0);
        audio.hear(&splash("water", round_1m), Some(suppressed));
        let gain = audio.played()[0].gain;
        assert!(
            (gain - gain_of(95.0 + (round_1m - 95.0) - 20.0 * 4.0f64.log10())).abs() < 1e-7,
            "{gain}"
        );
        // A slow landing, a step into the water at 2 m/s (83 dB at 1 m): under it too.
        audio.backend_clear();
        audio.hdr_mut().reset();
        let slow_1m = 95.0 + 20.0 * (2.0f64 / 5.0).log10();
        audio.hear(&splash("water", slow_1m), None);
        let gain = audio.played()[0].gain;
        assert!(
            (gain - gain_of(95.0 + (slow_1m - 95.0) - 20.0 * 4.0f64.log10())).abs() < 1e-7,
            "{gain}"
        );
        // A surface that is no name switches nothing: the one event.
        audio.backend_clear();
        audio.hdr_mut().reset();
        audio.hear(&splash("not a name!", landing_1m), None);
        assert_eq!(names_of(&audio), ["splash.wav"]);
        // Without the events: the window's own splash at the simulation's level, from its side.
        let mut audio = Audio::silent(pack_bank());
        audio.sync(0.0);
        audio.hear(
            &heard(
                "splash",
                10,
                0.0,
                56.5,
                json!({"distance_m": 25.0, "direction_deg": 90.0}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "synth:splash");
        assert!((f64::from(played[0].gain) - f64::from(gain_of(56.5))).abs() < 1e-6);
        assert_eq!(played[0].pan, -1.0, "from the east, at the left ear");
        // The bank names the event by the water's material, and falls back to the one event;
        // the window's own bank has none.
        let bank = splash_bank();
        assert_eq!(bank.splash_event_name(Some("mud")), Some("splash.mud"));
        assert_eq!(bank.splash_event_name(Some("water")), Some("splash"));
        assert_eq!(bank.splash_event_name(None), Some("splash"));
        assert_eq!(Bank::own().splash_event_name(None), None);
        assert_eq!(Bank::own().splash_event_name(Some("mud")), None);
    }

    /// A pack with two ambience layers: rain at -6 dB on the bus `ambience`, and birds on
    /// `effects` with a crossfade of a second.
    fn ambience_bank() -> Bank {
        let sounds = Manifest::parse(
            r#"{"id": "range", "worlds": ["range"], "sounds": {"ambience": [
              {"name": "rain", "files": ["assets/s/amb_rain.wav"], "volume_db": -6,
               "bus": "ambience"},
              {"name": "birds", "files": ["assets/s/amb_birds.wav"], "fade_s": 1}
            ]}}"#,
            "pack.json",
        )
        .unwrap()
        .sounds;
        bank_of(&sounds, |_path| {
            Ok(sample::test_wav(8000, &[(0.5, 0.5), (0.25, 0.25)]))
        })
    }

    #[test]
    fn an_ambience_layer_is_a_bed_following_the_state() {
        let mut audio = Audio::silent(ambience_bank());
        assert_eq!(
            audio.bank().ambience().len(),
            2,
            "the pack's layers, kept by the bank"
        );
        // The rain reads; the birds' file does not.
        audio.set_music_loader(Box::new(|path: &str| {
            if path.contains("birds") {
                Err("it cannot be read".to_owned())
            } else {
                Ok(sample::test_wav(8000, &[(0.5, 0.5)]))
            }
        }));
        audio.sync(0.0);
        let state =
            |layers: Value| json!({"at": [0.0, 1.5, 0.0], "environment": "open", "layers": layers});
        let rain = |gain: f64, target: f64| {
            json!({"name": "rain", "gain": gain, "target": target, "bus": "ambience",
                   "volume_db": -6.0, "fade_s": 2.0, "fade": null})
        };
        let birds = |gain: f64, target: f64| {
            json!({"name": "birds", "gain": gain, "target": target, "bus": "effects",
                   "volume_db": 0.0, "fade_s": 1.0, "fade": null})
        };
        // A layer on its way up is a voice looping its files on its bus, silent until its
        // share rises; a layer at 0 and going nowhere is none.
        audio.ambience_follow(&state(json!([rain(0.0, 1.0), birds(0.0, 0.0)])));
        let sounding = audio.music_sounding();
        assert_eq!(sounding.len(), 1, "{sounding:?}");
        assert_eq!(sounding[0].track, "rain");
        assert_eq!(sounding[0].bus, "ambience");
        assert!(sounding[0].loop_, "a bed starts again at its end");
        assert_eq!(sounding[0].gain, 0.0);
        // Its gain is the layer's volume times the share: -6 dB, half way; whole, whole.
        audio.ambience_follow(&state(json!([rain(0.5, 1.0)])));
        let half = gamecraft_world::mixer::gain_of_db(-6.0) as f32 * 0.5;
        assert!(
            (audio.music_sounding()[0].gain - half).abs() < 1e-6,
            "{} against {half}",
            audio.music_sounding()[0].gain
        );
        audio.ambience_follow(&state(json!([rain(1.0, 1.0)])));
        assert!(
            (audio.music_sounding()[0].gain - gamecraft_world::mixer::gain_of_db(-6.0) as f32)
                .abs()
                < 1e-6
        );
        // The same voice goes on (no second start), and comes down as the share falls; at 0
        // and going nowhere it stops.
        let id_count = |audio: &Audio| audio.music_sounding().len();
        audio.ambience_follow(&state(json!([rain(0.25, 0.0)])));
        assert_eq!(id_count(&audio), 1);
        assert!((audio.music_sounding()[0].gain - half / 2.0).abs() < 1e-6);
        audio.ambience_follow(&state(json!([rain(0.0, 0.0)])));
        assert!(audio.music_sounding().is_empty(), "gone with its fade");
        // A layer whose file cannot be read is a problem, told once, and no voice.
        audio.ambience_follow(&state(json!([birds(1.0, 1.0)])));
        assert!(audio.music_sounding().is_empty());
        audio.ambience_follow(&state(json!([birds(1.0, 1.0)])));
        let problems = audio.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(
            problems[0]
                .contains("the ambience of the layer \"birds\" cannot play: it cannot be read"),
            "{problems:?}"
        );
        // A layer the pack has not is a problem too.
        audio.ambience_follow(&state(
            json!([{"name": "snow", "gain": 0.5, "target": 0.5}]),
        ));
        let problems = audio.take_problems();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("snow"), "{problems:?}");
        assert!(audio.music_sounding().is_empty());
        // A layer the state leaves out stops: both up, then only the rain.
        audio.ambience_follow(&state(json!([rain(1.0, 1.0)])));
        assert_eq!(id_count(&audio), 1);
        audio.ambience_follow(&state(json!([rain(1.0, 1.0), birds(1.0, 1.0)])));
        assert_eq!(id_count(&audio), 1, "the birds still cannot be read");
        audio.ambience_follow(&state(json!([])));
        assert!(audio.music_sounding().is_empty());
    }

    #[test]
    fn a_signal_is_the_event_it_names_or_the_window_s_own_bell_and_an_echo_the_pack_s() {
        // A pack without events: the window's own chime stands in, at the level and from the
        // side the simulation gives.
        let mut audio = Audio::silent(pack_bank());
        audio.set_listener(Listener {
            position: [0.0, 1.65, 0.0],
            yaw_deg: 0.0,
        });
        audio.hear(
            &heard(
                "signal",
                1,
                0.0,
                95.0,
                json!({"distance_m": 0.0, "sound_event": "bell.ring"}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 1);
        assert_eq!(played[0].sample, "synth:chime");
        assert_eq!(played[0].bus, "effects");
        assert_eq!(played[0].pan, 0.0, "it is where the listener is");
        let bell = played[0].gain;
        // An echo the pack gives no event for: the window's own, from its surface's side,
        // softer: the level is the simulation's.
        audio.hear(
            &heard(
                "echo",
                2,
                0.007,
                70.0,
                json!({"distance_m": 2.4, "direction_deg": 270.0, "sound_event": "bell.ring"}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert_eq!(played.len(), 2);
        assert_eq!(played[1].sample, "synth:echo");
        assert!(
            played[1].pan > 0.0,
            "east is the right ear: {}",
            played[1].pan
        );
        assert!(played[1].gain < bell, "70 dB under 95");
        // A pack with the event the signal names: its layers, as a shot's event plays.
        let mut audio = Audio::silent(layered_bank());
        audio.set_listener(Listener {
            position: [0.0, 1.65, 0.0],
            yaw_deg: 0.0,
        });
        audio.hear(
            &heard(
                "signal",
                1,
                0.0,
                95.0,
                json!({"distance_m": 0.0, "sound_event": "rifle.shot"}),
            ),
            None,
        );
        let played = audio.backend_played();
        assert!(
            played
                .iter()
                .any(|p| p.sample == "assets/s/close_a.wav" || p.sample == "assets/s/close_b.wav"),
            "{played:?}"
        );
        assert!(
            !played.iter().any(|p| p.sample == "synth:chime"),
            "the pack's, not the window's"
        );
        // A kind the window does not know sounds nothing.
        audio.backend_clear();
        audio.hear(&heard("whisper", 1, 0.0, 95.0, json!({})), None);
        assert!(audio.backend_played().is_empty());
    }

    impl backend::Played {
        /// The gain of `level_db` through the window's compression.
        fn gain_of_db(&self, level_db: f64) -> f32 {
            gain_of(level_db)
        }
    }

    impl Audio {
        /// What the null backend was asked to play (the tests use no other).
        fn backend_played(&self) -> &[backend::Played] {
            self.backend.played()
        }

        /// Forgets what the null output was asked to play.
        fn backend_clear(&mut self) {
            self.backend.clear();
        }
    }
}
