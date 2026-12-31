//! Sound as simulation data (`docs/design/sound.md`): what sounds, how loud it is where, and
//! who hears it. No audio is played here: this is the description an agent can read of what
//! is audible where, and the rule behaviours and triggers act on.
//!
//! A world with `sound` settings ([`gamecraft_world::Sound`]) hears by level; a world
//! without it keeps the rule it always had (a shot is heard within its launcher's
//! `sound_range_m`, and nothing else sounds), bit for bit.
//!
//! # Sources
//!
//! - **A shot**: [`crate::Sim::fire`] and the launchers whose character holds `fire`. Its
//!   level at 1 m is the launcher's `sound_db` (else [`gamecraft_world::Launcher::DEFAULT_SHOT_DB`])
//!   less what every attachment of the launcher's entity silences (`silences_db`: a
//!   suppressor), never below 0 ([`shot_level_db`]). It starts at the muzzle.
//! - **A step**: a character on the ground that went another `stride_m` of its way since its
//!   last step ([`crate::Sim::step`]). Its level is by how upright its body is and how fast
//!   it goes ([`footstep_level_db`]): a standing character `walk_db` at its walking speed and
//!   `run_db` at its running speed, in proportion between them; crouched `crouch_db`; prone
//!   `prone_db`. It starts where the character stands. A character in the air makes no step.
//! - **An impact**: a projectile's `hit`. `impact_db` at 1 m, starting a centimetre off the
//!   surface it struck, on the side it came from.
//! - **A splash**: something met the surface of water, a round or a character that landed
//!   ([`crate::EventKind::Splash`]). Its level at 1 m is by what went in and how fast
//!   ([`splash_level_db`]): 75 dB for a round at 300 m/s, 95 dB for a landing at 5 m/s, 20 dB
//!   more per tenfold speed, at most [`SPLASH_MAX_DB`]. It starts where it met the surface.
//!
//! A step names its **surface** ([`Sim::surface_under`]): the material of what is under the
//!   foot, as a projectile's impact names the material of what it struck and a splash the
//!   material of the water area (`material` component).
//!
//! At most [`MAX_SOURCES_PER_TICK`] sounds start in one tick, in this order: the shots, the
//!   impacts and the splashes of rounds, the steps, the splashes of landings. Later ones are
//!   left out ([`crate::Sim::sounds_dropped`]).
//!
//! # Propagation
//!
//! ```text
//! level(r) = L1 - 20 log10(max(r, 1 m)) - a r / 1000 - n s
//! ```
//!
//! `L1` the level at 1 m; `r` the distance in metres; `a` the air's `air_db_per_km`; `n` the
//! solids the straight line from the sound to the ear passes through and `s` the loss of one
//! (`solid_db`): a solid is what blocks a character, a `shape` with `solid` or a model with a
//! solid collider, each entity once, and the terrain once, found through the spatial index
//! ([`solids_between`]). Spherical spreading is the 20 log10: 6 dB less per doubling of the
//! distance. A character hears the sound when the level at its ear, where its posture puts
//! its eye (the eyes themselves of one seated in a seat that says where they are, a `cushion`
//! or an `eye`: `docs/design/physics.md`, *Seats*; of a body that lies, where its head lies,
//! ahead of its feet, so a man flat behind a low wall is sheltered by it, 2026-12-28) is above
//! `threshold_db`: a `heard` event with the kind and the level, and a
//! behaviour that is not fighting searches towards it (a step of its own team it lets pass,
//! and a voice of its side: [`crate::Sim::note_sound`]).
//! The shooter never hears its own shot, nor its impact, nor the splash of its round; nobody
//! hears their own steps; a character that is down hears nothing. A splash of a landing is
//! heard by the one who landed, like a sound a command started.
//!
//! Every number is `f64` with `+ - * /`, `sqrt` and `log10` through [`Portable`]: the same
//! bits on every platform.
//!
//! # When it reaches the ear
//!
//! In a world with settings a sound does not arrive as it starts: it travels at
//! [`SOUND_SPEED_MPS`], and the `heard` event is given out in the tick the sound reaches the
//! ear ([`Arrival`]), saying when it arrived, from how far and from where. A shot reaches an
//! ear as a **blast** ([`SoundKind::Blast`]: the muzzle report, with its `distance_band`),
//! and a round faster than sound that passes near an ear is heard as a **crack**
//! ([`SoundKind::Crack`], [`crack_on_segment`]): the shock wave that trails the round, a cone
//! that reaches the ear from the point of the round's path where the cone through the ear
//! left it, usually long before the blast. The host's ear ([`crate::Sim::listen`]) hears the
//! same, without being anybody. What is on its way to an ear is not part of the state hash:
//! it follows from the shots and the flight, which a journal replays.

use gamecraft_math::{Portable, yaw_of};
use gamecraft_world::{
    Attachment, Character, Entity, EntityId, Launcher, ModelPart, Sound, TriMesh,
};
use serde::{Deserialize, Serialize};

use crate::combat::Field;
use crate::pace;
use crate::perception::MOVING_SPEED_MPS;
use crate::ray::{self, LINE_OF_SIGHT_END_TOLERANCE_M};
use crate::stance::{Posture, Stance};
use crate::{DT, EventKind};

/// Most sounds that start in one tick: the shots first, then the impacts, then the steps;
/// later ones are left out and counted ([`crate::Sim::sounds_dropped`]). A cap on the work:
/// every sound is tried against every character.
pub const MAX_SOURCES_PER_TICK: usize = 128;
/// How long a sound stays in what [`crate::Sim::audible`] lists: the ticks it was started in
/// and the [`AUDIBLE_TICKS`] after it. One second.
pub const AUDIBLE_TICKS: u64 = 60;
/// A sound starts this far off the surface a projectile struck, on the side it was struck
/// from, metres: the surface it came off is not a solid in its way.
pub const IMPACT_OFF_SURFACE_M: f64 = 0.01;
/// The number of solids for a line that cannot be measured: nothing is heard across it.
pub const SOLIDS_UNMEASURED: usize = usize::MAX;
/// The speed of sound, metres per second: air of 20 °C. A stated figure, as the rest of the
/// propagation rule is (the flight of a round has the air's own): a sound reaches an ear
/// `distance / 343` seconds after it started ([`Arrival`]).
pub const SOUND_SPEED_MPS: f64 = 343.0;
/// Up to this far from the muzzle a blast is `near` ([`DistanceBand::Near`]): deafening, the
/// blast itself.
pub const BLAST_NEAR_M: f64 = 50.0;
/// Up to this far from the muzzle a blast is `middle` ([`DistanceBand::Middle`]); farther it
/// is `far`, a roll of thunder. The launcher's default `sound_range_m`, beyond which a world
/// without settings hears nothing.
pub const BLAST_MIDDLE_M: f64 = 500.0;
/// A round passes no nearer than this to an ear, metres, and nobody hears its crack: beyond
/// it a crack is lost in what else there is to hear.
pub const CRACK_CUTOFF_M: f64 = 50.0;
/// The level at 1 m from its path of the crack of the reference round
/// ([`CRACK_CALIBRE_MM`] at [`CRACK_MACH`]): decibels. An engineering figure for the first
/// cut (`docs/design/sound.md`, *The crack*), to be moved by measurements.
pub const CRACK_DB: f64 = 140.0;
/// The calibre of the reference round, millimetres: a 5.56 mm.
pub const CRACK_CALIBRE_MM: f64 = 5.56;
/// The Mach number of the reference round: 900 m/s in air of 20 °C, about.
pub const CRACK_MACH: f64 = 2.6;
/// How many decibels less a crack is per tenfold miss distance: its pressure falls with the
/// three-quarter power of the distance from the path, and 20 log10 of that is 15 a decade.
pub const CRACK_DB_PER_DECADE: f64 = 15.0;
/// The calibre of a round a launcher leaves unsaid, millimetres per cube root of a kilogram:
/// a jacketed lead core is about 5.56 mm at 4 g and 7.62 mm at 9.5 g.
pub const CALIBRE_PER_CBRT_MASS: f64 = 35.5;
/// The level at 1 m from its path of the flyby of the reference round
/// ([`CRACK_CALIBRE_MM`] at [`CRACK_MACH`]): decibels. The hiss of a round's wake, well under
/// its crack ([`CRACK_DB`]). An engineering figure for the first cut, to be moved by
/// measurements.
pub const FLYBY_DB: f64 = 100.0;
/// How many decibels less a flyby is per tenfold miss distance: the noise of a round's way
/// comes from the whole of its passing, and falls as a line of sources does (3 dB a doubling).
pub const FLYBY_DB_PER_DECADE: f64 = 10.0;
/// The level at 1 m of the splash of a round going [`SPLASH_ROUND_REF_MPS`], decibels: a
/// stated figure for the first cut (`docs/design/sound.md`, *The splash*), as the crack's and
/// the flyby's are, to be moved by measurements. Under a landing's: a round makes a small
/// plop, however fast it goes.
pub const SPLASH_ROUND_DB: f64 = 75.0;
/// The speed of the reference round of a splash, metres a second.
pub const SPLASH_ROUND_REF_MPS: f64 = 300.0;
/// The level at 1 m of the splash of a body landing in water at [`SPLASH_LANDING_REF_MPS`]
/// (a step off a ledge), decibels. A stated figure for the first cut, as the rest is.
pub const SPLASH_LANDING_DB: f64 = 95.0;
/// The speed of the reference landing, metres a second.
pub const SPLASH_LANDING_REF_MPS: f64 = 5.0;
/// How many decibels more a splash is per tenfold speed: it moves ten times the water in a
/// tenth of the time. A round goes in at hundreds of metres a second, so its splash is 20 dB
/// over its reference and still 20 dB under a walk off a ledge.
pub const SPLASH_DB_PER_DECADE: f64 = 20.0;
/// The loudest a splash is at 1 m, decibels: a landing faster than 89 m/s (a round than
/// 53 km/s) is held there, where no ear tells one splash from a louder.
pub const SPLASH_MAX_DB: f64 = 120.0;
/// How far above a character's feet the probe for the surface under them starts, metres:
/// inside its own capsule, which is not a surface.
pub const SURFACE_PROBE_UP_M: f64 = 0.5;
/// How far below a character's feet the probe for the surface under them reaches, metres: a
/// character at the rim of a ledge still finds the ground.
pub const SURFACE_PROBE_DOWN_M: f64 = 2.0;
/// How long a sound stays in what [`crate::Sim::audible`] keeps, at most: thirty seconds, by
/// which a sound of 200 dB has reached the farthest ear that could notice it.
pub const AUDIBLE_MAX_TICKS: u64 = 1800;
/// Most sounds kept for [`crate::Sim::audible`]: the oldest go first.
pub const MAX_AUDIBLE_SOUNDS: usize = 16_384;
/// The bound the range of a sound is sought below, metres: where the air takes nothing a
/// sound of 200 dB is noticed to 100 000 km, and nothing is louder.
const AUDIBLE_RANGE_MAX_M: f64 = 1_000_000_000.0;
/// How close, in ticks, a travel time must be to a whole number of ticks to be that exactly:
/// sums of tick lengths and of the speed of sound are not exact.
const TICK_EPSILON: f64 = 1e-9;

/// What a sound is: what started it (a source and `sound.audible` name this), or what reached
/// the ear (a `heard` event of a world with `sound` settings names this).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    /// A launcher fired: the sound that starts at the muzzle.
    Shot,
    /// A character made a step on the ground.
    Footstep,
    /// A projectile hit something.
    Impact,
    /// Something met the surface of water: a round, or a character that landed in it
    /// (`docs/design/water.md`).
    Splash,
    /// The muzzle report of a shot as it reaches an ear: what a `heard` event of a shot in a
    /// world with settings names (what started it is a `shot`).
    Blast,
    /// The shock wave of a round faster than sound, passing near the ear: a `heard` event
    /// only (`docs/design/sound.md`, *The crack*).
    Crack,
    /// The hiss of a round passing near the ear, sub- or supersonic: a `heard` event only
    /// (`docs/design/sound.md`, *The flyby*), once per round and listener.
    Flyby,
    /// Something went off ([`crate::burst`]): heard by every ear, whoever's doing it was.
    Burst,
    /// A sound a command started at a thing that is no weapon (`Sim::emit_sound`): a bell, a
    /// chime, a door. Heard by every ear, the thing's own included, as a `signal`.
    Signal,
    /// A sound a command started at a character (`Sim::emit_voice`): a cry, a shout, a word on
    /// the radio. Heard by every ear as a signal is; a behaviour takes it by the side of the
    /// character it came from (`crate::Sim::note_sound`).
    Voice,
    /// What a commanded sound's echo gives back from a surface around it (`Sim::emit_sound`
    /// with echoes): a `heard` event only (`docs/design/sound.md`, *The echo of a sound*),
    /// one per surface found and listener, arriving by the length of its way.
    Echo,
}

impl SoundKind {
    /// The name, as JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            SoundKind::Shot => "shot",
            SoundKind::Footstep => "footstep",
            SoundKind::Impact => "impact",
            SoundKind::Splash => "splash",
            SoundKind::Blast => "blast",
            SoundKind::Crack => "crack",
            SoundKind::Flyby => "flyby",
            SoundKind::Burst => "burst",
            SoundKind::Signal => "signal",
            SoundKind::Voice => "voice",
            SoundKind::Echo => "echo",
        }
    }
}

/// How far a blast had to come to the ear, in three bands: the sample a pack gives for a
/// launcher at each of them (`docs/design/sound.md`, *The samples a pack gives*).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistanceBand {
    /// Within [`BLAST_NEAR_M`] of the muzzle.
    Near,
    /// Within [`BLAST_MIDDLE_M`].
    Middle,
    /// Farther.
    Far,
}

impl DistanceBand {
    /// The band of a blast that came `distance_m`.
    pub fn of(distance_m: f64) -> DistanceBand {
        if distance_m <= BLAST_NEAR_M {
            DistanceBand::Near
        } else if distance_m <= BLAST_MIDDLE_M {
            DistanceBand::Middle
        } else {
            DistanceBand::Far
        }
    }

    /// The name, as JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            DistanceBand::Near => "near",
            DistanceBand::Middle => "middle",
            DistanceBand::Far => "far",
        }
    }
}

/// When a sound reaches an ear: the tick it arrived in and how far into it.
///
/// A sound starts at the end of the tick its start is stamped with and travels at
/// [`SOUND_SPEED_MPS`]. It arrives during the tick whose end is the first end of a tick at or
/// after its arrival time, and its `heard` event is given out with that tick
/// ([`crate::Sim::take_events`]). `offset_s` is how many seconds into that tick it arrived: 0
/// at its start, a whole tick ([`crate::DT`]) at its end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arrival {
    /// The tick the sound arrived in: that of its `heard` event.
    pub tick: u64,
    /// Seconds into that tick, 0 to [`crate::DT`].
    pub offset_s: f64,
}

impl Arrival {
    /// When a sound that starts at the end of tick `start_tick` and has `distance_m` to
    /// travel reaches the ear; `None` for a distance that is not a finite number from 0 up
    /// (it never does).
    pub fn travelling(start_tick: u64, distance_m: f64) -> Option<Arrival> {
        if !(distance_m.is_finite() && distance_m >= 0.0) {
            return None;
        }
        Self::at_time(start_tick as f64 * DT + distance_m / SOUND_SPEED_MPS)
    }

    /// The arrival at the time `at_s`, seconds since the start of the simulation; `None` for
    /// a time that is not finite or below 0.
    pub fn at_time(at_s: f64) -> Option<Arrival> {
        if !(at_s.is_finite() && at_s >= 0.0) {
            return None;
        }
        let ticks = at_s / DT;
        let whole = if (ticks - ticks.round()).abs() < TICK_EPSILON {
            ticks.round()
        } else {
            ticks.ceil()
        };
        // At or above 2^64 ticks (nine billion years) is never.
        if !(whole >= 0.0 && whole < u64::MAX as f64) {
            return None;
        }
        let tick = whole as u64;
        let offset_s = (at_s - (whole - 1.0) * DT).clamp(0.0, DT);
        Some(Arrival { tick, offset_s })
    }

    /// The time of this arrival, seconds since the start of the simulation: `tick - 1`
    /// whole ticks and `offset_s`.
    pub fn time_s(self) -> f64 {
        (self.tick as f64 - 1.0) * DT + self.offset_s
    }
}

/// A round's shock wave sweeping over an ear ([`crack_on_segment`]): where the crack comes
/// from and when it reaches the ear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Crack {
    /// The point of the round's path the crack comes from: where the cone through the ear
    /// left the path.
    pub point: [f64; 3],
    /// When the crack reaches the ear, seconds since the start of the simulation.
    pub at_s: f64,
    /// How far the round passed from the ear at its closest, metres.
    pub miss_m: f64,
    /// How fast the round went there, metres per second.
    pub speed_mps: f64,
    /// How far the crack travelled from the path to the ear, metres.
    pub travel_m: f64,
}

/// The crack of a round that flew from `from` to `to` between `t_from_s` and `t_to_s` (seconds
/// since the start), at the ear `ear`: `Some` when the Mach cone swept over the ear in that
/// stretch of the flight, and then where the crack comes from and when it reaches the ear.
///
/// The shock wave trails the round in a cone whose surface makes the Mach angle
/// `asin(c / v)` with the path. The first sound to reach the ear is the one from the point of
/// the path where the cone's surface passes through it: before the closest approach by
/// `miss * c / sqrt(v^2 - c^2)` metres (for a round of 900 m/s passing 5 m away: 2 m), and it
/// is heard `miss * v / c^2` seconds after the round passed it. That point is where the
/// sound emitted along the path arrives earliest, so it is where the round's speed away from
/// the ear grows past the speed of sound: the stretch of flight that sweeps the ear is the one
/// in which the round comes at the ear slower than sound and leaves it faster, once in a
/// flight. `None` for a round at or below the speed of sound, an ear that is not within
/// [`CRACK_CUTOFF_M`] of the path, a stretch in which nothing swept the ear, an ear at the
/// round's position, and anything that is not a finite number. The path of a stretch is its
/// chord and its speed its average: the flight bends by a couple of millimetres a tick.
pub(crate) fn crack_on_segment(
    ear: [f64; 3],
    from: [f64; 3],
    to: [f64; 3],
    t_from_s: f64,
    t_to_s: f64,
) -> Option<Crack> {
    let c = SOUND_SPEED_MPS;
    let length = distance(from, to).filter(|l| *l > 0.0)?;
    let dt = t_to_s - t_from_s;
    if !(dt.is_finite() && dt > 0.0 && t_from_s.is_finite()) {
        return None;
    }
    let unit = [
        (to[0] - from[0]) / length,
        (to[1] - from[1]) / length,
        (to[2] - from[2]) / length,
    ];
    let speed = length / dt;
    if speed <= c {
        return None;
    }
    // How fast the round moves away from the ear at each end of the stretch.
    let leaving = |at: [f64; 3]| -> Option<f64> {
        let away = [at[0] - ear[0], at[1] - ear[1], at[2] - ear[2]];
        let range = distance(away, [0.0; 3]).filter(|r| *r > 0.0)?;
        Some(speed * (away[0] * unit[0] + away[1] * unit[1] + away[2] * unit[2]) / range)
    };
    if !(leaving(from)? < c && leaving(to)? >= c) {
        return None;
    }
    // The closest approach of the path's line to the ear, and how far along the stretch it
    // is (negative: behind `from`).
    let away = [from[0] - ear[0], from[1] - ear[1], from[2] - ear[2]];
    let range = distance(away, [0.0; 3]).filter(|r| *r > 0.0)?;
    let along = -(away[0] * unit[0] + away[1] * unit[1] + away[2] * unit[2]);
    let miss_m = (range * range - along * along).max(0.0).sqrt();
    if miss_m > CRACK_CUTOFF_M {
        return None;
    }
    // The cone through the ear leaves the path before the closest approach: from there the
    // sound reaches the ear first.
    let back = miss_m * c / (speed * speed - c * c).sqrt();
    let along_q = along - back;
    let point = [
        from[0] + along_q * unit[0],
        from[1] + along_q * unit[1],
        from[2] + along_q * unit[2],
    ];
    let emitted_s = t_from_s + along_q / speed;
    let travel_m = (miss_m * miss_m + back * back).sqrt();
    let at_s = emitted_s + travel_m / c;
    if !(at_s.is_finite() && point.iter().all(|v| v.is_finite())) {
        return None;
    }
    Some(Crack {
        point,
        at_s,
        miss_m,
        speed_mps: speed,
        travel_m,
    })
}

/// A round passing an ear ([`flyby_on_segment`]): where the round was nearest and when the
/// hiss of its passing reaches the ear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flyby {
    /// The point of the round's path nearest the ear.
    pub point: [f64; 3],
    /// When the flyby reaches the ear, seconds since the start of the simulation.
    pub at_s: f64,
    /// How far the round passed from the ear, metres.
    pub miss_m: f64,
    /// How fast the round went there, metres per second.
    pub speed_mps: f64,
}

/// The flyby of a round that flew from `from` to `to` between `t_from_s` and `t_to_s` (seconds
/// since the start) at the ear `ear`: `Some` when the round passed within `within_m` of the
/// ear in that stretch of its flight.
///
/// It is given out in the stretch in which the round is at its nearest: the closest point of
/// the stretch's chord lies within the stretch (the round came at the ear and leaves it). A
/// round that is still coming (its closest point lies beyond `to`) passes later, and one that
/// stopped before it was nearest never does: what is heard then is its impact. One that leaves
/// from the start (an ear behind the muzzle) never does. Sub- or supersonic alike. The hiss
/// starts where the round is nearest and reaches the ear `miss / c` seconds later. `None` for a
/// distance that is not a positive number, a stretch of no length, numbers that are not, and a
/// round that passes farther than `within_m`.
pub(crate) fn flyby_on_segment(
    ear: [f64; 3],
    from: [f64; 3],
    to: [f64; 3],
    t_from_s: f64,
    t_to_s: f64,
    within_m: f64,
) -> Option<Flyby> {
    if !(within_m.is_finite() && within_m > 0.0) || !ear.iter().all(|c| c.is_finite()) {
        return None;
    }
    let length = distance(from, to).filter(|l| *l > 0.0)?;
    let dt = t_to_s - t_from_s;
    if !(dt.is_finite() && dt > 0.0 && t_from_s.is_finite()) {
        return None;
    }
    let unit = [
        (to[0] - from[0]) / length,
        (to[1] - from[1]) / length,
        (to[2] - from[2]) / length,
    ];
    // How far along the path, from `from`, the ear's closest point lies.
    let along =
        (ear[0] - from[0]) * unit[0] + (ear[1] - from[1]) * unit[1] + (ear[2] - from[2]) * unit[2];
    // At or beyond the stretch's end the round is still coming or stopped short: it did not
    // pass here (the next stretch gives it out where it is nearest, at its start).
    if !along.is_finite() || !(0.0..length).contains(&along) {
        return None;
    }
    let nearest = along;
    let point = [
        from[0] + nearest * unit[0],
        from[1] + nearest * unit[1],
        from[2] + nearest * unit[2],
    ];
    let miss_m = distance(point, ear)?;
    if miss_m > within_m {
        return None;
    }
    let speed_mps = length / dt;
    let at_s = t_from_s + nearest / speed_mps + miss_m / SOUND_SPEED_MPS;
    if !(at_s.is_finite() && point.iter().all(|v| v.is_finite())) {
        return None;
    }
    Some(Flyby {
        point,
        at_s,
        miss_m,
        speed_mps,
    })
}

/// The distance between two points; `None` when it is not a finite number.
fn distance(a: [f64; 3], b: [f64; 3]) -> Option<f64> {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    let d = (dx * dx + dy * dy + dz * dz).sqrt();
    d.is_finite().then_some(d)
}

/// The calibre of a launcher's round, millimetres: the `diameter_mm` it names, else from the
/// mass of its projectile ([`CALIBRE_PER_CBRT_MASS`]): a launcher that says neither kind of
/// round still has a crack of a plausible loudness.
pub fn calibre_mm(launcher: &Launcher) -> f64 {
    launcher
        .diameter_mm
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or_else(|| CALIBRE_PER_CBRT_MASS * launcher.mass_kg.pcbrt())
}

/// The level at 1 m from its path of the crack of a round of `calibre_mm` going `speed_mps`
/// (`docs/design/sound.md`, *The crack*): [`CRACK_DB`] for the reference round, 15 dB more
/// for a round ten times as wide and 20 dB more for one ten times as fast; a calibre or a
/// speed that is not a positive number counts as the reference's.
pub fn crack_level_db(calibre_mm: f64, speed_mps: f64) -> f64 {
    round_way_level_db(CRACK_DB, calibre_mm, speed_mps)
}

/// The level at 1 m from its path of the flyby of a round of `calibre_mm` going `speed_mps`:
/// [`FLYBY_DB`] for the reference round, by the calibre and the speed as a crack's is
/// ([`round_way_level_db`]).
pub fn flyby_level_db(calibre_mm: f64, speed_mps: f64) -> f64 {
    round_way_level_db(FLYBY_DB, calibre_mm, speed_mps)
}

/// The level at 1 m of the splash of something that went into water at `speed_mps`: a
/// landing's ([`SPLASH_LANDING_DB`] for [`SPLASH_LANDING_REF_MPS`]) or a round's
/// ([`SPLASH_ROUND_DB`] for [`SPLASH_ROUND_REF_MPS`]), [`SPLASH_DB_PER_DECADE`] more per tenfold
/// speed and at most [`SPLASH_MAX_DB`] (`docs/design/sound.md`, *The splash*). `None` for a
/// speed that is not a finite number above 0: nothing went in, and nothing sounds.
pub fn splash_level_db(landing: bool, speed_mps: f64) -> Option<f64> {
    if !(speed_mps.is_finite() && speed_mps > 0.0) {
        return None;
    }
    let (reference_db, reference_mps) = if landing {
        (SPLASH_LANDING_DB, SPLASH_LANDING_REF_MPS)
    } else {
        (SPLASH_ROUND_DB, SPLASH_ROUND_REF_MPS)
    };
    let level = reference_db + SPLASH_DB_PER_DECADE * (speed_mps / reference_mps).plog10();
    (level.is_finite() && level > 0.0).then_some(level.min(SPLASH_MAX_DB))
}

/// The level at 1 m from its path of the sound of the passing way of a round (a crack's shock
/// wave, a flyby's hiss): `reference_db` for the reference round ([`CRACK_CALIBRE_MM`] at
/// [`CRACK_MACH`]), [`CRACK_DB_PER_DECADE`] more for a round ten times as wide and 20 dB more
/// for one ten times as fast; a calibre or a speed that is not a positive number counts as
/// the reference's. Minus infinity when the level is not a number.
fn round_way_level_db(reference_db: f64, calibre_mm: f64, speed_mps: f64) -> f64 {
    let calibre = if calibre_mm.is_finite() && calibre_mm > 0.0 {
        CRACK_DB_PER_DECADE * (calibre_mm / CRACK_CALIBRE_MM).plog10()
    } else {
        0.0
    };
    let mach = speed_mps / SOUND_SPEED_MPS;
    let speed = if mach.is_finite() && mach > 0.0 {
        20.0 * (mach / CRACK_MACH).plog10()
    } else {
        f64::NEG_INFINITY
    };
    let level = reference_db + calibre + speed;
    if level.is_finite() {
        level
    } else {
        f64::NEG_INFINITY
    }
}

/// A sound that started: what it is, who caused it, where it started and how loud it is at
/// 1 m. For an impact the source is the shooter.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SoundSource {
    /// What started it.
    pub kind: SoundKind,
    /// The shooter, the character that stepped, the shooter of the projectile that hit, the
    /// shooter of the round or the character that landed for a splash; [`EntityId::NOBODY`]
    /// for a sound a command started at a point.
    pub source: EntityId,
    /// Where it started, world metres.
    pub point: [f64; 3],
    /// Its level at 1 m, decibels.
    pub level_db: f64,
    /// The tick its events are stamped with: the hit's for an impact, the step's for a step,
    /// the shot's for a shot.
    pub tick: u64,
    /// The tick whose end the sound starts at, which its arrival is counted from
    /// ([`Arrival::travelling`]): `tick` for a shot, the tick before for a step, an impact or a
    /// splash of a tick's events, as every sound of that tick starts with it.
    pub start_tick: u64,
    /// The last tick [`crate::Sim::audible`] keeps it in: it has reached every ear that could
    /// hear it, and a second passed ([`audible_until`]).
    pub until_tick: u64,
    /// The ammunition the shot named, while its launcher names any: a shot only.
    pub round: Option<String>,
    /// The material of the surface under the foot or of the water area a splash met, when it
    /// names one: a step and a splash only.
    pub surface: Option<String>,
    /// The pack's sound event a command named for the sound (`Sim::emit_sound`), carried to
    /// its `heard` events for the window: a signal, a voice and their echoes only.
    pub event: Option<String>,
    /// Whether the entity the sound comes from hears it itself: so for a sound a command
    /// started (a character that rings a bell hears it) and for the splash of a landing (the
    /// one who landed is in the water), never for a shot, a step, an impact or the splash of
    /// a round (the shooter and the stepper do not hear their own).
    pub own_hears: bool,
    /// Whether a character with a `behaviour` hears it: `false` for a sound a command started
    /// for the players alone (`sound.emit {ai_hears: false}`), which the host's ear and every
    /// other character hear all the same.
    pub ai_hears: bool,
}

/// The last tick a sound of `level_db` at 1 m that starts at the end of tick `start_tick`
/// stays in what [`crate::Sim::audible`] keeps: until it has reached as far as it can be
/// noticed in the open ([`audible_range_m`], with no solid in the way), and
/// [`AUDIBLE_TICKS`] more; at most [`AUDIBLE_MAX_TICKS`] after its start.
pub fn audible_until(level_db: f64, sound: &Sound, start_tick: u64) -> u64 {
    let travel_ticks = (audible_range_m(level_db, sound) / SOUND_SPEED_MPS / DT).ceil();
    let ticks = if travel_ticks.is_finite() && travel_ticks >= 0.0 {
        (travel_ticks as u64).min(AUDIBLE_MAX_TICKS)
    } else {
        0
    };
    start_tick
        .saturating_add(AUDIBLE_TICKS)
        .saturating_add(ticks)
        .min(start_tick.saturating_add(AUDIBLE_MAX_TICKS))
}

/// How far away a sound of `level_db` at 1 m is just noticed in the open, metres, with no
/// solid in the way: where its level is the threshold. 0 when it is not noticed at a metre.
/// Found by halving, so the same bits on every platform.
pub fn audible_range_m(level_db: f64, sound: &Sound) -> f64 {
    let heard = |m: f64| level_db_at(level_db, m, 0, sound) > sound.threshold_db;
    if !heard(1.0) {
        return 0.0;
    }
    let (mut low, mut high) = (1.0, AUDIBLE_RANGE_MAX_M);
    if heard(high) {
        return high;
    }
    for _ in 0..60 {
        let mid = 0.5 * (low + high);
        if heard(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// A sound of the last ticks as it reaches a point ([`crate::Sim::audible`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Audible {
    /// What started it.
    pub kind: SoundKind,
    /// Who caused it (the shooter of a shot or an impact, the character that stepped).
    pub source: EntityId,
    /// Where it started, world metres.
    pub point: [f64; 3],
    /// The tick it started in.
    pub tick: u64,
    /// The solids the line from the sound to the point passes through.
    pub solids: usize,
    /// How far the point is from the sound, metres.
    pub distance_m: f64,
    /// Where the sound is from the point: degrees counter-clockwise from north (0 faces -Z,
    /// 90 east), as a character's `rotation_y_deg`; `None` at the point itself.
    pub direction_deg: Option<f64>,
    /// The level at the point, decibels.
    pub level_db: f64,
    /// When it reaches the point ([`Arrival`]): the tick, and how many seconds into it.
    pub arrive_tick: u64,
    pub arrive_offset_s: f64,
    /// The material of the surface under the foot or of the water area a splash met, when it
    /// names one: a step and a splash only.
    pub surface: Option<String>,
    /// The pack's sound event a command named for the sound, while it is a signal or a voice.
    pub event: Option<String>,
}

/// The sound pressure level at 1 m of a shot of `launcher` on `entity`: the launcher's
/// `sound_db` (else its default), less what every attachment of the entity's model silences,
/// at every level of the mount tree, never below 0.
pub fn shot_level_db(entity: &Entity, launcher: &Launcher) -> f64 {
    let mut level = launcher.shot_db();
    if let Some(model) = entity.model() {
        silence(&model.attachments, &mut level);
    }
    level.max(0.0)
}

fn silence(attachments: &[Attachment], level: &mut f64) {
    for attachment in attachments {
        if let Some(decibels) = attachment.silences_db {
            *level = (*level - decibels).max(0.0);
        }
        silence(&attachment.attachments, level);
    }
}

/// The level at 1 m of a step of a character in the posture `posture` going `speed_mps` at
/// the pace `pace` of its input ([`footstep_level_db`] of the module docs); `None` when it is
/// too slow to step at all (slower than [`MOVING_SPEED_MPS`], or a speed that is not a number).
///
/// A standing character at its walking speed or slower, and a crouched one, step softer as
/// they go slower by the pace ([`crate::pace`]): the stance's own level less
/// `20 log10(pace)`, 6 dB at half the walking speed and 12 dB at a quarter, as a slower step
/// really is (a character made slower by anything else steps as loudly: only the pace counts).
/// A standing character faster than its walking speed keeps the rule of the run, and a prone
/// body its own level.
pub fn footstep_level_db(
    sound: &Sound,
    posture: &Posture,
    speed_mps: f64,
    character: &Character,
    pace: f64,
) -> Option<f64> {
    if !(speed_mps.is_finite() && speed_mps > MOVING_SPEED_MPS) {
        return None;
    }
    let steps = &sound.footstep;
    let softer = |level: f64| level + 20.0 * pace::clamp(pace).plog10();
    Some(match posture.stance() {
        Stance::Prone => steps.prone_db,
        Stance::Crouch => softer(steps.crouch_db),
        Stance::Stand => {
            let (walk, run) = (character.walk_speed_mps, character.run_speed_mps);
            let share = if run > walk && speed_mps > walk {
                ((speed_mps - walk) / (run - walk)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let level = steps.walk_db + (steps.run_db - steps.walk_db) * share;
            if share > 0.0 { level } else { softer(level) }
        }
    })
}

/// The level of a sound of `level_db` at 1 m, `distance_m` away, through `solids` solids, in
/// a world with the settings `sound` (the module docs, *Propagation*). Below 1 m the level
/// is the one at 1 m; a distance that is not a number is not heard anywhere.
pub fn level_db_at(level_db: f64, distance_m: f64, solids: usize, sound: &Sound) -> f64 {
    if !(distance_m.is_finite() && level_db.is_finite()) {
        return f64::NEG_INFINITY;
    }
    let distance = distance_m.max(1.0);
    let air = sound.air_db_per_km * distance / 1000.0;
    let loss = if solids == SOLIDS_UNMEASURED {
        f64::INFINITY
    } else {
        solids as f64 * sound.solid_db
    };
    let level = level_db - 20.0 * distance.plog10() - air - loss;
    if level.is_finite() {
        level
    } else {
        f64::NEG_INFINITY
    }
}

/// How many solids the straight line from `from` to `to` passes through: every entity but
/// those `skip` names whose solid `shape` or solid model collider the line meets (each entity
/// once, however many of its boxes it crosses), and the terrain once when the line dips into
/// it. The candidates come through the spatial index of `field`, as a ray's do. A hit within
/// [`LINE_OF_SIGHT_END_TOLERANCE_M`] of `to` does not count; a line of no length crosses
/// nothing; one that cannot be measured crosses [`SOLIDS_UNMEASURED`].
pub(crate) fn solids_between(
    field: &Field,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> usize {
    let _casting = crate::placed::casting(crate::placed::Caster::Sound);
    let [dx, dy, dz] = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let delta = [dx, dy, dz];
    let Some(dir) = ray::normalize(delta) else {
        return if delta.iter().all(|c| c.is_finite()) {
            0
        } else {
            SOLIDS_UNMEASURED
        };
    };
    let [ux, uy, uz] = dir;
    let distance = ux * dx + uy * dy + uz * dz;
    if !distance.is_finite() {
        return SOLIDS_UNMEASURED;
    }
    let reach = distance - LINE_OF_SIGHT_END_TOLERANCE_M;
    if reach <= 0.0 {
        return 0;
    }
    let world = field.world;
    let candidates = field
        .index
        .ray_candidates(from, dir, reach)
        .map(|ids| {
            ids.into_iter()
                .filter_map(|id| world.entity(id))
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| world.entities().collect());
    let mut solids = 0usize;
    for e in candidates {
        if skip(e.id) {
            continue;
        }
        let shape_hit = e
            .shape()
            .filter(|shape| shape.solid)
            .and_then(|shape| ray::ray_shape_on(from, dir, e, shape, field.heights))
            .is_some_and(|hit| hit.distance_m <= reach);
        let mut box_hit = false;
        if !shape_hit
            && let Some(model) = e.model()
            && model.solid
            && world.model_collider(e).is_some_and(|c| c.collides())
        {
            // The model's collider: each box, the hull of a `convex` collider by its faces,
            // or the triangles of a `trimesh` collider, through the placed copy the
            // simulation keeps of them where it keeps one ([`crate::placed`]).
            if crate::placed::placed_meshes_used()
                && e.model().is_none_or(|model| model.attachments.is_empty())
                && field.solids.has_placed_meshes(e.id)
            {
                box_hit = field
                    .solids
                    .placed_meshes_of(e.id)
                    .any(|mesh| mesh.hit_within(from, dir, reach).is_some());
            } else {
                world.model_parts_placed(e, &mut |part, _| {
                    if box_hit {
                        return;
                    }
                    let met = match part {
                        ModelPart::Box(b) => {
                            ray::ray_box_oriented(from, dir, b.center, b.half, b.orientation())
                        }
                        ModelPart::Hull(hull) => {
                            ray::ray_convex(from, dir, hull.points(), hull.faces())
                        }
                        ModelPart::Mesh(mesh) => scan_mesh(from, dir, &mesh),
                    };
                    box_hit = met.is_some_and(|hit| hit.distance_m <= reach);
                });
            }
        }
        if shape_hit || box_hit {
            solids = solids.saturating_add(1);
        }
    }
    if let Some(heights) = field.heights
        && heights.raycast(from, dir, reach).is_some()
    {
        solids = solids.saturating_add(1);
    }
    solids
}

/// [`ray::ray_mesh`] over a mesh the world placed again for this line, scanned whole: the way
/// every line met a mesh before 2026-12-27, kept for what the simulation keeps no placed copy
/// of (a body's, a character's, a door's mesh). Counted
/// ([`crate::placed::ray_meshes_placed`]).
fn scan_mesh(from: [f64; 3], dir: [f64; 3], mesh: &TriMesh) -> Option<ray::RayHit> {
    crate::placed::count_scanned(mesh.triangle_count());
    ray::ray_mesh(from, dir, mesh)
}

/// The level of `source` at `ear`: the level at the ear and the solids between. Entities
/// `skip` names are not solids (the source's own and the listener's own).
pub(crate) fn level_at_ear(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    ear: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (f64, usize) {
    level_through(source.point, source.level_db, sound, ear, || {
        solids_between(field, source.point, ear, skip)
    })
}

/// The level at `ear` of a sound of `level_db` at 1 m from `point`, and the solids between,
/// which `solids` counts when they are asked for: without any solid the level is at its
/// highest, so a listener that would not hear it then has no line to measure, and 0 solids
/// are told.
pub(crate) fn level_through(
    point: [f64; 3],
    level_db: f64,
    sound: &Sound,
    ear: [f64; 3],
    solids: impl FnOnce() -> usize,
) -> (f64, usize) {
    let (dx, dy, dz) = (ear[0] - point[0], ear[1] - point[1], ear[2] - point[2]);
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    let clear = level_db_at(level_db, distance, 0, sound);
    if clear <= sound.threshold_db {
        return (clear, 0);
    }
    let solids = solids();
    (level_db_at(level_db, distance, solids, sound), solids)
}

thread_local! {
    /// The ways measured for a sound that lasts on this thread ([`ways_measured`]).
    static WAYS_MEASURED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times a simulation of this thread counted the solids between a sound that lasts
/// and an ear since the thread started ([`crate::Sim::sound_way`], and through it
/// [`crate::Sim::sound_level_at`]): a line through the world each. A measure for tests that
/// assert the sound of a world in which nothing changes asks nothing again (AGENTS.md rule
/// 18). It never affects a world and is in no state hash.
pub fn ways_measured() -> u64 {
    WAYS_MEASURED.with(std::cell::Cell::get)
}

pub(crate) fn count_way() {
    WAYS_MEASURED.with(|n| n.set(n.get().saturating_add(1)));
}

/// The `heard` events of `source`, which starts at the end of tick `start_tick`, in a world
/// with the settings `sound`, each with when it reaches the ear that hears it: every character
/// of `field` but the source, not down, whose ear (where its posture puts its eye; the eyes
/// themselves of one seated in a seat that says where they are, [`Field::ear`]) is above
/// the threshold, in id order; then the host's ear `ear`, when the host listens there
/// ([`crate::Sim::listen`]) and would hear it too. A shot is heard as a blast
/// ([`SoundKind::Blast`], with its band). A sound that cannot arrive (a distance that is not
/// a number) is not in the list.
pub(crate) fn heard(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    start_tick: u64,
    ear: Option<[f64; 3]>,
) -> Vec<(Arrival, EventKind)> {
    let mut out = Vec::new();
    let world = field.world;
    for &id in field.characters {
        let Some(e) = world.entity(id) else {
            continue;
        };
        // The shooter, the stepper and the one an impact came from do not hear their own; a
        // sound a command started is heard by the thing it came from too.
        if (e.id == source.source && !source.own_hears)
            || (!source.ai_hears && e.behaviour().is_some())
            || e.is_down()
        {
            continue;
        }
        let Some(at) = field.ear(e) else {
            continue;
        };
        if let Some(reached) = reaches(field, source, sound, start_tick, at, Some(e.id)) {
            out.push(reached);
        }
    }
    if let Some(at) = ear
        && let Some(reached) = reaches(field, source, sound, start_tick, at, None)
    {
        out.push(reached);
    }
    out
}

/// The `heard` event of `source` at the ear `at`, with when it arrives, when its level there
/// is above the threshold; `None` when it is not heard or never arrives. `who` is the
/// character that hears it (`None`: the host's ear, which is nobody's), whose own entity is
/// not a solid in the way.
fn reaches(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    start_tick: u64,
    at: [f64; 3],
    who: Option<EntityId>,
) -> Option<(Arrival, EventKind)> {
    if !at.iter().all(|c| c.is_finite()) {
        return None;
    }
    let (level_db, _) = level_at_ear(field, source, sound, at, |other| Some(other) == who);
    if level_db <= sound.threshold_db {
        return None;
    }
    let distance_m = distance(at, source.point)?;
    let arrival = Arrival::travelling(start_tick, distance_m)?;
    Some((
        arrival,
        EventKind::Heard {
            who,
            target: source.source,
            point: source.point,
            kind: Some(match source.kind {
                SoundKind::Shot => SoundKind::Blast,
                other => other,
            }),
            level_db: Some(level_db),
            arrive_tick: Some(arrival.tick),
            arrive_offset_s: Some(arrival.offset_s),
            distance_m: Some(distance_m),
            direction_deg: yaw_of(source.point[0] - at[0], source.point[2] - at[2]),
            distance_band: (source.kind == SoundKind::Shot).then(|| DistanceBand::of(distance_m)),
            miss_m: None,
            round: source.round.clone(),
            speed_mps: None,
            surface: source.surface.clone(),
            sound_event: source.event.clone(),
        },
    ))
}

/// Most directions the echo of a sound is sought in ([`Echo::rays`]).
pub const MAX_ECHO_RAYS: usize = 256;
/// What one reflection takes off a sound, decibels: a stated figure, as the rest of the
/// rule is (a stone wall takes some of what it is hit by).
pub const ECHO_LOSS_DB: f64 = 6.0;
/// Most surfaces shown at once by the echoes of sounds ([`Sim::reveals`]): the oldest go.
pub const MAX_REVEALS: usize = 512;
/// The angle each direction of the echo lattice is turned from the one before: the golden
/// angle, which spreads points evenly over a sphere.
const GOLDEN_ANGLE_RAD: f64 = 2.399_963_229_728_653;
/// How far off the surface it found an echo starts its way to an ear, metres: the surface it
/// came off is not a solid in its way, as for an impact.
const ECHO_OFF_SURFACE_M: f64 = 0.01;

/// How the echo of a sound a command started is sought ([`Sim::emit_sound`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Echo {
    /// How many directions the surfaces around the sound are sought in, 1 to
    /// [`MAX_ECHO_RAYS`].
    pub rays: usize,
    /// How far from the sound a surface is still found, metres.
    pub max_m: f64,
    /// How long the surfaces found are shown, ticks.
    pub reveal_ticks: u64,
    /// The colour the surfaces found are lit with while they are shown, linear RGB.
    pub color: [f32; 3],
}

/// A surface the echo of a sound came back from ([`reflect`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflected {
    /// Where the sound met the surface, world metres.
    pub point: [f64; 3],
    /// The surface's normal where it met it, out of the surface.
    pub normal: [f64; 3],
    /// The entity whose surface it is; `None` for the ground.
    pub entity: Option<EntityId>,
    /// How far the surface is from the sound, metres.
    pub distance_m: f64,
    /// The level at the sound of the echo that comes back from it: the sound's less what a
    /// reflection takes and the way there and back costs.
    pub level_db: f64,
}

/// A surface an echo came back from, shown until `until_tick` ([`Sim::reveals`]): what
/// whoever draws the running world lights as a light that fades. Not in the state hash: it
/// follows from the sounds a journal replays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Reveal {
    /// Where the sound met the surface, world metres.
    pub point: [f64; 3],
    /// The surface's normal there, out of the surface.
    pub normal: [f64; 3],
    /// The entity whose surface it is; `None` for the ground.
    pub entity: Option<EntityId>,
    /// The tick the sound started.
    pub born_tick: u64,
    /// The last tick the surface is shown in.
    pub until_tick: u64,
    /// The level at the sound of the echo that came back, decibels.
    pub level_db: f64,
    /// The colour it is lit with, linear RGB.
    pub color: [f32; 3],
}

impl Reveal {
    /// How much of it is left at `tick`: 1 when it was found, falling straight to 0 at the
    /// tick it goes; 0 from then on, and before it was found.
    pub fn share(self, tick: u64) -> f64 {
        if tick >= self.until_tick || tick < self.born_tick {
            return 0.0;
        }
        let whole = self.until_tick.saturating_sub(self.born_tick).max(1);
        (self.until_tick - tick) as f64 / whole as f64
    }
}

/// The `rays` directions the echo of a sound is sought in: points spread evenly over the
/// sphere (each the golden angle from the one before, on a lattice from one pole to the
/// other), the same for a count on every platform. Fewer than 1 is none; more than
/// [`MAX_ECHO_RAYS`] is that many.
pub fn echo_directions(rays: usize) -> Vec<[f64; 3]> {
    let n = rays.min(MAX_ECHO_RAYS);
    (0..n)
        .map(|i| {
            // The lattice: y from near one pole to near the other, the angle turning by the
            // golden angle each step.
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let radius = (1.0 - y * y).max(0.0).sqrt();
            let (sin, cos) = (i as f64 * GOLDEN_ANGLE_RAD).psin_cos();
            [radius * cos, y, radius * sin]
        })
        .collect()
}

/// The surfaces the echo of `source` comes back from, within `echo.max_m` and in the
/// directions of [`echo_directions`]: where a ray from the sound meets the terrain, a road,
/// a shape or a collider box first (not the entity the sound comes from, nor a character),
/// with the level of the echo that returns to the sound itself: the sound's less
/// [`ECHO_LOSS_DB`] and what the way there and back costs ([`level_db_at`]). A surface
/// whose echo the sound's own point would not notice is not one. In the order of the
/// directions.
pub(crate) fn reflect(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    echo: &Echo,
) -> Vec<Reflected> {
    let _casting = crate::placed::casting(crate::placed::Caster::Sound);
    if !(echo.max_m.is_finite() && echo.max_m > 0.0) || !source.point.iter().all(|c| c.is_finite())
    {
        return Vec::new();
    }
    let at_1m = source.level_db - ECHO_LOSS_DB;
    echo_directions(echo.rays)
        .into_iter()
        .filter_map(|dir| {
            let found = ray::cast_in_solids(
                field.world,
                field.heights,
                Some(field.index),
                field.solids,
                source.point,
                dir,
                echo.max_m,
                |id| id == source.source,
            )?;
            let distance_m = found.hit.distance_m;
            if !(distance_m.is_finite() && distance_m > 0.0) {
                return None;
            }
            let level_db = level_db_at(at_1m, 2.0 * distance_m, 0, sound);
            (level_db > sound.threshold_db).then_some(Reflected {
                point: ray::along(source.point, dir, distance_m),
                normal: found.hit.normal,
                entity: found.entity,
                distance_m,
                level_db,
            })
        })
        .collect()
}

/// The `heard` events of the echoes of `source` off `surfaces` ([`reflect`]), for the ears of
/// [`heard`]: each surface once per ear that its echo reaches, above the threshold, arriving
/// when the sound's way there and back has travelled at [`SOUND_SPEED_MPS`] from the start of
/// `start_tick`. The ear the sound came from hears every surface: its echo comes back along
/// the ray that found it. Another ear hears a surface only with a line to it (the solids on
/// the way count as for any sound; the surface itself is not one). The echo is
/// [`ECHO_LOSS_DB`] under the sound, by the length of its way.
pub(crate) fn echo_heard(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    surfaces: &[Reflected],
    start_tick: u64,
    ear: Option<[f64; 3]>,
) -> Vec<(Arrival, EventKind)> {
    let at_1m = source.level_db - ECHO_LOSS_DB;
    let mut out = Vec::new();
    for &id in field.characters {
        let Some(e) = field.world.entity(id) else {
            continue;
        };
        if e.is_down() || (!source.ai_hears && e.behaviour().is_some()) {
            continue;
        }
        let Some(at) = field.ear(e) else {
            continue;
        };
        echo_at(
            field,
            source,
            sound,
            surfaces,
            (at, Some(id)),
            (at_1m, start_tick),
            &mut out,
        );
    }
    if let Some(at) = ear {
        echo_at(
            field,
            source,
            sound,
            surfaces,
            (at, None),
            (at_1m, start_tick),
            &mut out,
        );
    }
    out
}

/// The echoes of `surfaces` that reach the ear `at` (`who`: the character that hears it, or
/// `None` for the host's ear), pushed on `out`.
fn echo_at(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    surfaces: &[Reflected],
    ear: ([f64; 3], Option<EntityId>),
    way: (f64, u64),
    out: &mut Vec<(Arrival, EventKind)>,
) {
    let (at, who) = ear;
    let (at_1m, start_tick) = way;
    if !at.iter().all(|c| c.is_finite()) {
        return;
    }
    let own = who == Some(source.source);
    for surface in surfaces {
        let (dx, dy, dz) = (
            at[0] - surface.point[0],
            at[1] - surface.point[1],
            at[2] - surface.point[2],
        );
        let back = (dx * dx + dy * dy + dz * dz).sqrt();
        if !back.is_finite() {
            continue;
        }
        let path_m = surface.distance_m + back;
        // The sound's own ear hears the echo come back along the ray: nothing is in the way.
        let solids = if own {
            0
        } else {
            let from = ray::along(surface.point, surface.normal, ECHO_OFF_SURFACE_M);
            let solids = solids_between(field, from, at, |other| Some(other) == who);
            if solids == SOLIDS_UNMEASURED {
                continue;
            }
            solids
        };
        let level_db = level_db_at(at_1m, path_m, solids, sound);
        if level_db <= sound.threshold_db {
            continue;
        }
        let Some(arrival) = Arrival::travelling(start_tick, path_m) else {
            continue;
        };
        out.push((
            arrival,
            EventKind::Heard {
                who,
                target: source.source,
                point: surface.point,
                kind: Some(SoundKind::Echo),
                level_db: Some(level_db),
                arrive_tick: Some(arrival.tick),
                arrive_offset_s: Some(arrival.offset_s),
                distance_m: Some(path_m),
                direction_deg: yaw_of(surface.point[0] - at[0], surface.point[2] - at[2]),
                distance_band: None,
                miss_m: None,
                round: None,
                speed_mps: None,
                surface: None,
                sound_event: source.event.clone(),
            },
        ));
    }
}

/// The level of the crack `crack` of a round of `calibre_mm` at the ear `ear` in a world with
/// the settings `sound`: [`crack_level_db`] less [`CRACK_DB_PER_DECADE`] per tenfold miss
/// distance (a miss of less than a metre is one metre), less what the air and the solids
/// between take over the crack's way from the path to the ear ([`level_db_at`] for those).
/// The level and how many solids the way crosses; entities `skip` names are not solids.
pub(crate) fn crack_at_ear(
    field: &Field,
    crack: &Crack,
    calibre_mm: f64,
    sound: &Sound,
    ear: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (f64, usize) {
    passing_at_ear(
        field,
        Passing {
            point: crack.point,
            travel_m: crack.travel_m,
            miss_m: crack.miss_m,
            level_1m: crack_level_db(calibre_mm, crack.speed_mps),
            per_decade: CRACK_DB_PER_DECADE,
        },
        sound,
        ear,
        skip,
    )
}

/// The level of the flyby `flyby` of a round of `calibre_mm` at the ear `ear` in a world with
/// the settings `sound`: [`flyby_level_db`] less [`FLYBY_DB_PER_DECADE`] per tenfold miss
/// distance (a miss of less than a metre is one metre), less what the air and the solids
/// between take over the miss's way from the path to the ear. The level and how many solids
/// the way crosses; entities `skip` names are not solids.
pub(crate) fn flyby_at_ear(
    field: &Field,
    flyby: &Flyby,
    calibre_mm: f64,
    sound: &Sound,
    ear: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (f64, usize) {
    passing_at_ear(
        field,
        Passing {
            point: flyby.point,
            travel_m: flyby.miss_m,
            miss_m: flyby.miss_m,
            level_1m: flyby_level_db(calibre_mm, flyby.speed_mps),
            per_decade: FLYBY_DB_PER_DECADE,
        },
        sound,
        ear,
        skip,
    )
}

/// What measures the way of a round's passing sound from the path to the ear.
struct Passing {
    point: [f64; 3],
    travel_m: f64,
    miss_m: f64,
    level_1m: f64,
    per_decade: f64,
}

/// The level at the ear of the sound of a round's passing way, a crack's or a flyby's: its
/// level at 1 m of miss distance `level_1m`, less `per_decade` per tenfold miss distance (a
/// miss under a metre is one metre), less the air over the `travel_m` metres of its way from
/// the path to the ear and the solids between `point` and the ear ([`level_db_at`] for
/// those). The level and how many solids the way crosses; entities `skip` names are not
/// solids. A flyby that would not be heard without any solid has no line to measure.
fn passing_at_ear(
    field: &Field,
    passing: Passing,
    sound: &Sound,
    ear: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (f64, usize) {
    let Passing {
        point,
        travel_m,
        miss_m,
        level_1m,
        per_decade,
    } = passing;
    let spread = per_decade * miss_m.max(1.0).plog10();
    let air = sound.air_db_per_km * travel_m.max(0.0) / 1000.0;
    let clear = level_1m - spread - air;
    if !(clear.is_finite() && clear > sound.threshold_db) {
        return (
            if clear.is_finite() {
                clear
            } else {
                f64::NEG_INFINITY
            },
            0,
        );
    }
    let solids = solids_between(field, point, ear, skip);
    let loss = if solids == SOLIDS_UNMEASURED {
        f64::INFINITY
    } else {
        solids as f64 * sound.solid_db
    };
    let level = clear - loss;
    (
        if level.is_finite() {
            level
        } else {
            f64::NEG_INFINITY
        },
        solids,
    )
}

/// The ticks a listing by arrival covers, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArrivalWindow {
    pub from_tick: u64,
    pub to_tick: u64,
}

/// The sounds of `recent` as they reach the point `at` in a world with the settings `sound`:
/// those within `radius_m` when it is given whose level at the point is above the threshold,
/// with how many solids the line crosses, where they are from the point and when they reach
/// it. Without `window`, the sounds whose events are stamped with the last
/// [`AUDIBLE_TICKS`] of `now_tick`, in the order they started; with one, the sounds that
/// reach `at` within it, in the order they arrive (then as they started).
pub(crate) fn audible_at(
    field: &Field,
    sound: &Sound,
    recent: &[SoundSource],
    at: [f64; 3],
    radius_m: Option<f64>,
    now_tick: u64,
    window: Option<ArrivalWindow>,
) -> Vec<Audible> {
    if !at.iter().all(|c| c.is_finite()) {
        return Vec::new();
    }
    let mut out: Vec<Audible> = recent
        .iter()
        .filter(|source| source.point.iter().all(|c| c.is_finite()))
        .filter(|source| match window {
            // What started in the last second, as the events are stamped.
            None => source.tick.saturating_add(AUDIBLE_TICKS) > now_tick,
            Some(_) => true,
        })
        .filter_map(|source| {
            let (dx, dy, dz) = (
                source.point[0] - at[0],
                source.point[1] - at[1],
                source.point[2] - at[2],
            );
            let distance_m = (dx * dx + dy * dy + dz * dz).sqrt();
            if radius_m.is_some_and(|r| distance_m > r) {
                return None;
            }
            let arrival = Arrival::travelling(source.start_tick, distance_m)?;
            if window.is_some_and(|w| !(w.from_tick..=w.to_tick).contains(&arrival.tick)) {
                return None;
            }
            let (level_db, solids) = level_at_ear(field, source, sound, at, |_| false);
            (level_db > sound.threshold_db).then_some(Audible {
                kind: source.kind,
                source: source.source,
                point: source.point,
                tick: source.tick,
                solids,
                distance_m,
                direction_deg: yaw_of(dx, dz),
                level_db,
                arrive_tick: arrival.tick,
                arrive_offset_s: arrival.offset_s,
                surface: source.surface.clone(),
                event: source.event.clone(),
            })
        })
        .collect();
    if window.is_some() {
        out.sort_by(|a, b| {
            a.arrive_tick
                .cmp(&b.arrive_tick)
                .then_with(|| a.arrive_offset_s.total_cmp(&b.arrive_offset_s))
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound() -> Sound {
        Sound::default()
    }

    #[test]
    fn the_echo_lattice_is_even_unit_vectors_the_same_every_time() {
        assert!(echo_directions(0).is_empty());
        let many = echo_directions(10_000);
        assert_eq!(many.len(), MAX_ECHO_RAYS, "capped");
        for rays in [1, 2, 7, 64, MAX_ECHO_RAYS] {
            let dirs = echo_directions(rays);
            assert_eq!(dirs.len(), rays);
            for d in &dirs {
                let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                assert!((length - 1.0).abs() < 1e-9, "{d:?}");
            }
            // Spread over the sphere: the mean of the directions is near the centre, and
            // every octant has its share within a third.
            if rays >= 8 {
                let n = rays as f64;
                let mean = [0, 1, 2].map(|i| dirs.iter().map(|d| d[i]).sum::<f64>() / n);
                for m in mean {
                    assert!(m.abs() < 0.35, "{mean:?} for {rays} rays");
                }
            }
            if rays >= 64 {
                let mut octants = [0usize; 8];
                for d in &dirs {
                    let key = u8::from(d[0] > 0.0)
                        | (u8::from(d[1] > 0.0) << 1)
                        | (u8::from(d[2] > 0.0) << 2);
                    octants[usize::from(key)] += 1;
                }
                let share = rays as f64 / 8.0;
                for o in octants {
                    assert!((o as f64 - share).abs() < share * 0.5, "{octants:?}");
                }
            }
            assert_eq!(dirs, echo_directions(rays), "the same again");
        }
        // No direction is straight up or down (the lattice's points sit between the poles),
        // so a sound over flat ground is echoed by the ground around it, not by one point.
        assert!(many.iter().all(|d| d[1].abs() < 0.9999));
    }

    #[test]
    fn a_revealed_surface_fades_straight_out_over_its_ticks() {
        let reveal = Reveal {
            point: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            entity: None,
            born_tick: 10,
            until_tick: 70,
            level_db: 70.0,
            color: [1.0; 3],
        };
        assert_eq!(reveal.share(9), 0.0, "not yet");
        assert_eq!(reveal.share(10), 1.0, "whole when found");
        assert!((reveal.share(40) - 0.5).abs() < 1e-12);
        assert_eq!(reveal.share(69), 1.0 / 60.0);
        assert_eq!(reveal.share(70), 0.0, "gone");
        let brief = Reveal {
            until_tick: 11,
            ..reveal
        };
        assert_eq!(brief.share(10), 1.0);
        assert_eq!(brief.share(11), 0.0);
    }

    #[test]
    fn spreading_is_six_decibels_per_doubling() {
        let clear = Sound {
            air_db_per_km: 0.0,
            ..Sound::default()
        };
        assert_eq!(
            level_db_at(160.0, 0.5, 0, &clear),
            160.0,
            "nobody is louder at less than 1 m"
        );
        assert!((level_db_at(160.0, 1.0, 0, &clear) - 160.0).abs() < 1e-12);
        let near = level_db_at(160.0, 100.0, 0, &clear);
        let far = level_db_at(160.0, 200.0, 0, &clear);
        assert!((near - far - 20.0 * 2.0f64.plog10()).abs() < 1e-12);
        assert!((near - far - 6.0206).abs() < 1e-3);
        // The air: 10 dB per kilometre.
        let s = sound();
        assert!((level_db_at(100.0, 1000.0, 0, &s) - (100.0 - 60.0 - 10.0)).abs() < 1e-12);
        // One solid: 6 dB.
        assert!((level_db_at(100.0, 10.0, 1, &s) - (100.0 - 20.0 - 0.1 - 6.0)).abs() < 1e-12);
        assert_eq!(level_db_at(f64::NAN, 10.0, 0, &s), f64::NEG_INFINITY);
        assert_eq!(level_db_at(100.0, f64::INFINITY, 0, &s), f64::NEG_INFINITY);
        assert_eq!(
            level_db_at(100.0, 10.0, SOLIDS_UNMEASURED, &s),
            f64::NEG_INFINITY
        );
    }

    /// The distance at which a sound of `level_db` is just above the threshold, by halving.
    fn audible_distance(level_db: f64, solids: usize, s: &Sound) -> f64 {
        let mut low = 1.0;
        let mut high = 1.0e9;
        for _ in 0..200 {
            let mid = 0.5 * (low + high);
            if level_db_at(level_db, mid, solids, s) > s.threshold_db {
                low = mid;
            } else {
                high = mid;
            }
        }
        low
    }

    #[test]
    fn what_the_defaults_let_be_heard() {
        let s = sound();
        let clear = Sound {
            air_db_per_km: 0.0,
            ..Sound::default()
        };
        // A wall halves the distance: one solid costs 6 dB, a doubling 6.02.
        let open = audible_distance(160.0, 0, &clear);
        let walled = audible_distance(160.0, 1, &clear);
        assert!((open - 1.0e6).abs() < 1.0, "{open}");
        assert!((walled / open - 0.501).abs() < 2e-3, "{walled} / {open}");
        // With the air: a rifle is noticed to about 4.5 km, a shot silenced by 25 dB to
        // about 2.7 km.
        let rifle = audible_distance(160.0, 0, &s);
        let hushed = audible_distance(135.0, 0, &s);
        assert!((rifle - 4660.0).abs() < 150.0, "{rifle}");
        assert!((hushed - 2650.0).abs() < 150.0, "{hushed}");
        // A step: running 56 m, walking 10 m, crouched 3 m, prone 1.8 m.
        let run = audible_distance(75.0, 0, &clear);
        let walk = audible_distance(60.0, 0, &clear);
        assert!((run - 56.2).abs() < 0.1, "{run}");
        assert!((walk - 10.0).abs() < 1e-3, "{walk}");
        assert!(
            level_db_at(45.0, 10.0, 0, &s) < s.threshold_db,
            "a crawl at 10 m"
        );
        assert!(
            level_db_at(75.0, 10.0, 0, &s) > s.threshold_db,
            "running at 10 m"
        );
    }

    fn stand(sound: &Sound, posture: &Posture, speed: f64, c: &Character) -> Option<f64> {
        footstep_level_db(sound, posture, speed, c, 1.0)
    }

    #[test]
    fn steps_are_by_speed_and_stance() {
        let s = sound();
        let c = Character::default();
        let standing = Posture::default();
        assert_eq!(stand(&s, &standing, 0.0, &c), None);
        assert_eq!(stand(&s, &standing, 0.04, &c), None, "a creep is still");
        assert_eq!(stand(&s, &standing, f64::NAN, &c), None);
        assert_eq!(
            stand(&s, &standing, 1.0, &c),
            Some(60.0),
            "below walking speed"
        );
        assert_eq!(stand(&s, &standing, 1.6, &c), Some(60.0));
        assert_eq!(stand(&s, &standing, 5.0, &c), Some(75.0));
        let mid = stand(&s, &standing, 3.3, &c).unwrap_or(0.0);
        assert!((mid - 67.5).abs() < 1e-12, "{mid}");
        assert_eq!(stand(&s, &standing, 50.0, &c), Some(75.0));
        let crouched = Posture {
            upright: 0.55,
            ..Posture::default()
        };
        assert_eq!(stand(&s, &crouched, 0.96, &c), Some(50.0));
        let prone = Posture {
            upright: 0.20,
            ..Posture::default()
        };
        assert_eq!(stand(&s, &prone, 0.4, &c), Some(45.0));
    }

    #[test]
    fn a_slower_pace_steps_softer() {
        let s = sound();
        let c = Character::default();
        let standing = Posture::default();
        let at = |posture: &Posture, speed: f64, pace: f64| {
            footstep_level_db(&s, posture, speed, &c, pace)
        };
        // The whole walk: 60.0, and every pace below it 20 log10 of the pace less.
        assert_eq!(at(&standing, 0.8, 1.0), Some(60.0));
        assert!((at(&standing, 0.8, 0.5).unwrap_or(0.0) - 53.9794).abs() < 1e-3);
        assert!((at(&standing, 0.4, 0.25).unwrap_or(0.0) - 47.9588).abs() < 1e-3);
        assert!((at(&standing, 1.2, 0.75).unwrap_or(0.0) - 57.5012).abs() < 1e-3);
        // A crouch too, on top of its own level.
        let crouched = Posture {
            upright: 0.55,
            ..Posture::default()
        };
        assert_eq!(at(&crouched, 0.96, 1.0), Some(50.0));
        assert!((at(&crouched, 0.48, 0.5).unwrap_or(0.0) - 43.9794).abs() < 1e-3);
        assert!((at(&crouched, 0.24, 0.25).unwrap_or(0.0) - 37.9588).abs() < 1e-3);
        // The run above the walking speed is unchanged by the pace, and so is a crawl.
        assert_eq!(at(&standing, 5.0, 0.25), Some(75.0));
        let mid = at(&standing, 3.3, 0.25).unwrap_or(0.0);
        assert!((mid - 67.5).abs() < 1e-12, "{mid}");
        let prone = Posture {
            upright: 0.20,
            ..Posture::default()
        };
        assert_eq!(at(&prone, 0.4, 0.25), Some(45.0));
        // A pace out of the ladder is clamped to it; one that is not a number is the walk.
        assert!((at(&standing, 0.8, 0.01).unwrap_or(0.0) - 47.9588).abs() < 1e-3);
        assert_eq!(at(&standing, 0.8, f64::NAN), Some(60.0));
    }

    #[test]
    fn a_splash_is_by_what_went_in_and_how_fast() {
        use gamecraft_math::Portable;
        // The references; 20 dB a tenfold; a landing of a body far over a round.
        let near = |level: Option<f64>, wanted: f64| {
            let level = level.unwrap_or_else(|| panic!("nothing sounds at {wanted} dB"));
            assert!((level - wanted).abs() < 1e-9, "{level} against {wanted}");
        };
        near(splash_level_db(false, 300.0), 75.0);
        near(splash_level_db(true, 5.0), 95.0);
        near(splash_level_db(false, 3000.0), 95.0);
        near(splash_level_db(false, 30.0), 55.0);
        near(splash_level_db(true, 50.0), 115.0);
        near(splash_level_db(true, 0.5), 75.0);
        // The cap: a landing at 100 m/s would be 135 dB.
        assert_eq!(splash_level_db(true, 500.0), Some(SPLASH_MAX_DB));
        // A round of 922 m/s is the rule of the module docs, by the same sum.
        let speed = 922.0;
        let by_rule =
            SPLASH_ROUND_DB + SPLASH_DB_PER_DECADE * (speed / SPLASH_ROUND_REF_MPS).plog10();
        assert_eq!(splash_level_db(false, speed), Some(by_rule));
        // Nothing went in: nothing sounds, whatever else the number is.
        assert_eq!(splash_level_db(true, 0.0), None);
        assert_eq!(splash_level_db(false, -1.0), None);
        assert_eq!(splash_level_db(true, f64::NAN), None);
        assert_eq!(splash_level_db(false, f64::INFINITY), None);
    }

    #[test]
    fn a_kind_and_a_band_have_their_names() {
        assert_eq!(SoundKind::Shot.name(), "shot");
        assert_eq!(SoundKind::Footstep.name(), "footstep");
        assert_eq!(SoundKind::Impact.name(), "impact");
        assert_eq!(SoundKind::Splash.name(), "splash");
        assert_eq!(
            serde_json::to_string(&SoundKind::Splash).unwrap(),
            "\"splash\""
        );
        assert_eq!(SoundKind::Blast.name(), "blast");
        assert_eq!(SoundKind::Crack.name(), "crack");
        assert_eq!(
            serde_json::to_string(&SoundKind::Crack).unwrap(),
            "\"crack\""
        );
        assert_eq!(SoundKind::Signal.name(), "signal");
        assert_eq!(SoundKind::Voice.name(), "voice");
        assert_eq!(
            serde_json::to_string(&SoundKind::Voice).unwrap(),
            "\"voice\""
        );
        assert_eq!(DistanceBand::of(50.0), DistanceBand::Near);
        assert_eq!(DistanceBand::of(50.1), DistanceBand::Middle);
        assert_eq!(DistanceBand::of(500.0), DistanceBand::Middle);
        assert_eq!(DistanceBand::of(500.1), DistanceBand::Far);
        assert_eq!(
            serde_json::to_string(&DistanceBand::Middle).unwrap(),
            "\"middle\""
        );
    }

    #[test]
    fn the_kinds_a_heard_trigger_waits_for_are_the_kinds_a_heard_event_names() {
        // A shot starts as a `shot` and is heard as a `blast` (with settings; without them it
        // has no kind), so `shot` is no kind a `heard` event names: every other kind is.
        let named: std::collections::BTreeSet<&str> = [
            SoundKind::Footstep,
            SoundKind::Impact,
            SoundKind::Splash,
            SoundKind::Blast,
            SoundKind::Crack,
            SoundKind::Flyby,
            SoundKind::Burst,
            SoundKind::Signal,
            SoundKind::Voice,
            SoundKind::Echo,
        ]
        .iter()
        .map(|k| k.name())
        .collect();
        let waited: std::collections::BTreeSet<&str> =
            gamecraft_world::HEARD_KINDS.into_iter().collect();
        assert_eq!(named, waited);
        assert!(!gamecraft_world::HEARD_KINDS.contains(&SoundKind::Shot.name()));
    }

    #[test]
    fn a_sound_arrives_a_tick_and_an_offset_later() {
        // 686 m is two seconds: 120 ticks to the tick, at the end of the 120th.
        let a = Arrival::travelling(7, 686.0).unwrap();
        assert_eq!(a.tick, 127);
        assert!((a.offset_s - DT).abs() < 1e-12, "{}", a.offset_s);
        // 100 m: 0.2915 s, 17.49 ticks: in the 18th tick, almost half way.
        let a = Arrival::travelling(0, 100.0).unwrap();
        assert_eq!(a.tick, 18);
        assert!((a.offset_s / DT - 0.4927).abs() < 1e-3, "{}", a.offset_s);
        assert!((a.time_s() - 100.0 / SOUND_SPEED_MPS).abs() < 1e-9);
        // At the point itself: the tick it started in, at its end.
        let a = Arrival::travelling(3, 0.0).unwrap();
        assert_eq!((a.tick, a.offset_s), (3, DT));
        // A hair off a whole number of ticks is that number (sums are not exact).
        let a = Arrival::at_time(120.0 * DT * (1.0 + 1e-12)).unwrap();
        assert_eq!(a.tick, 120);
        assert_eq!(Arrival::travelling(1, f64::NAN), None);
        assert_eq!(Arrival::travelling(1, -1.0), None);
        assert_eq!(Arrival::at_time(f64::INFINITY), None);
    }

    #[test]
    fn a_crack_comes_from_before_the_closest_approach() {
        // A round of 900 m/s north, a tick of 15 m from the origin; the ear 5 m east of the
        // path, where the round passes at the end of the tick: the cone swept it in the next
        // tick, when the round leaves faster than sound.
        let ear = [5.0, 0.0, -600.0];
        let dt = DT;
        assert!(
            crack_on_segment(
                ear,
                [0.0, 0.0, -585.0],
                [0.0, 0.0, -600.0],
                39.0 * dt,
                40.0 * dt
            )
            .is_none(),
            "the round has not passed the ear yet"
        );
        let crack = crack_on_segment(
            ear,
            [0.0, 0.0, -600.0],
            [0.0, 0.0, -615.0],
            40.0 * dt,
            41.0 * dt,
        )
        .unwrap();
        assert!((crack.miss_m - 5.0).abs() < 1e-9, "{}", crack.miss_m);
        assert!((crack.speed_mps - 900.0).abs() < 1e-9);
        // 2.06 m before the closest approach, 5.41 m from the ear: 13.4 ms after the round
        // passed, long before the blast (1.75 s).
        assert!((crack.point[2] + 597.94).abs() < 0.01, "{:?}", crack.point);
        assert!((crack.travel_m - 5.41).abs() < 0.01, "{}", crack.travel_m);
        assert!(
            (crack.at_s - (40.0 * dt + 0.0134)).abs() < 2e-4,
            "{}",
            crack.at_s
        );
        // The same straight flight in one stretch of two ticks: the same crack, to a
        // millimetre (the speed is the same; only the round's place in the stretch differs).
        let whole = crack_on_segment(
            ear,
            [0.0, 0.0, -585.0],
            [0.0, 0.0, -615.0],
            39.0 * dt,
            41.0 * dt,
        )
        .unwrap();
        assert!((whole.point[2] - crack.point[2]).abs() < 1e-3);
        assert!((whole.at_s - crack.at_s).abs() < 1e-6);
        // Later stretches sweep nothing: it was heard.
        assert!(
            crack_on_segment(
                ear,
                [0.0, 0.0, -615.0],
                [0.0, 0.0, -630.0],
                41.0 * dt,
                42.0 * dt
            )
            .is_none()
        );
    }

    #[test]
    fn no_crack_for_a_slow_or_a_distant_round() {
        let dt = DT;
        let ear = [5.0, 0.0, -600.0];
        let from = [0.0, 0.0, -600.0];
        let to = [0.0, 0.0, -605.0];
        // 300 m/s: below the speed of sound.
        assert!(crack_on_segment(ear, from, to, 0.0, dt).is_none());
        // 51 m from the path: swept (a stretch of two ticks reaches that far), but beyond
        // the cutoff; 49 m is within it.
        assert!(
            crack_on_segment([51.0, 0.0, -600.0], from, [0.0, 0.0, -630.0], 0.0, 2.0 * dt)
                .is_none()
        );
        assert!(
            crack_on_segment([49.0, 0.0, -600.0], from, [0.0, 0.0, -630.0], 0.0, 2.0 * dt)
                .is_some()
        );
        // Behind the muzzle: the round leaves faster than sound from the start, so its
        // shock wave never sweeps that ear (the blast is what is heard there).
        assert!(
            crack_on_segment(
                [0.0, 0.0, 50.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -15.0],
                0.0,
                dt
            )
            .is_none()
        );
        // An ear at the round's own place, and numbers that are not: nothing.
        assert!(crack_on_segment(from, from, to, 0.0, dt).is_none());
        assert!(crack_on_segment(ear, from, from, 0.0, dt).is_none());
        assert!(crack_on_segment(ear, from, to, 0.0, 0.0).is_none());
        assert!(crack_on_segment([f64::NAN, 0.0, 0.0], from, to, 0.0, dt).is_none());
    }

    #[test]
    fn a_crack_is_louder_near_wider_and_faster() {
        let reference = crack_level_db(CRACK_CALIBRE_MM, CRACK_MACH * SOUND_SPEED_MPS);
        assert!((reference - CRACK_DB).abs() < 1e-9, "{reference}");
        // A 7.62 at 800 m/s: 2.0 dB more for its calibre, 0.9 less for its speed.
        let nato = crack_level_db(7.62, 800.0);
        assert!((nato - reference - 1.108).abs() < 0.01, "{nato}");
        assert!(crack_level_db(f64::NAN, 900.0) > reference);
        assert!(crack_level_db(5.56, 0.0) == f64::NEG_INFINITY);
        assert_eq!(crack_level_db(0.0, CRACK_MACH * SOUND_SPEED_MPS), CRACK_DB);
        // The calibre a launcher leaves unsaid comes from its round's mass.
        let from_mass = Launcher {
            mass_kg: 0.004,
            ..Launcher::default()
        };
        assert!(
            (calibre_mm(&from_mass) - 5.63).abs() < 0.01,
            "{}",
            calibre_mm(&from_mass)
        );
        let said = Launcher {
            diameter_mm: Some(7.62),
            ..Launcher::default()
        };
        assert_eq!(calibre_mm(&said), 7.62);
    }

    #[test]
    fn a_flyby_is_raised_where_the_round_is_nearest_the_ear() {
        // A round of 300 m/s north, 5 m a tick; the ear 3 m east of the path, level with the
        // round at the start of the third tick: the closest point of the flight is there.
        let dt = DT;
        let ear = [3.0, 0.0, -10.0];
        let stretch = |from_z: f64, to_z: f64, t0: f64| {
            flyby_on_segment(
                ear,
                [0.0, 0.0, from_z],
                [0.0, 0.0, to_z],
                t0 * dt,
                (t0 + 1.0) * dt,
                10.0,
            )
        };
        // Still coming: the closest point lies beyond the stretch.
        assert!(stretch(-0.0, -5.0, 0.0).is_none());
        assert!(
            stretch(-5.0, -10.0, 1.0).is_none(),
            "at its end, not past it"
        );
        let flyby = stretch(-10.0, -15.0, 2.0).unwrap();
        assert!((flyby.miss_m - 3.0).abs() < 1e-9, "{}", flyby.miss_m);
        assert!((flyby.point[2] + 10.0).abs() < 1e-9, "{:?}", flyby.point);
        assert!((flyby.speed_mps - 300.0).abs() < 1e-9);
        // It reaches the ear 8.7 ms after the round was nearest, 2 ticks in.
        assert!((flyby.at_s - (2.0 * dt + 3.0 / SOUND_SPEED_MPS)).abs() < 1e-12);
        // Gone: the round left from the start of every later stretch.
        assert!(stretch(-15.0, -20.0, 3.0).is_none());
        // The closest point inside the stretch, wherever it lies: a round that covers its
        // nearest point half way through a stretch is heard from there, 2.5 ticks in.
        let mid = flyby_on_segment(
            ear,
            [0.0, 0.0, -7.5],
            [0.0, 0.0, -12.5],
            2.0 * dt,
            3.0 * dt,
            10.0,
        )
        .unwrap();
        assert!((mid.point[2] + 10.0).abs() < 1e-9, "{:?}", mid.point);
        assert!((mid.miss_m - 3.0).abs() < 1e-9);
        assert!((mid.at_s - (2.5 * dt + 3.0 / SOUND_SPEED_MPS)).abs() < 1e-12);
        // At 30 m it is beyond the distance; at 9.9 m it is not.
        assert!(
            flyby_on_segment(
                [30.0, 0.0, -10.0],
                [0.0, 0.0, -10.0],
                [0.0, 0.0, -15.0],
                0.0,
                dt,
                10.0
            )
            .is_none()
        );
        assert!(
            flyby_on_segment(
                [9.9, 0.0, -10.0],
                [0.0, 0.0, -10.0],
                [0.0, 0.0, -15.0],
                0.0,
                dt,
                10.0
            )
            .is_some()
        );
        // A round that stops short of its nearest point never passed, however near it stopped:
        // what is heard then is its impact.
        assert!(flyby_on_segment(ear, [0.0, 0.0, -7.0], [0.0, 0.0, -9.0], 0.0, dt, 10.0).is_none());
        assert!(
            flyby_on_segment(ear, [0.0, 0.0, -9.9], [0.0, 0.0, -10.0], 0.0, dt, 10.0).is_none()
        );
        assert!(flyby_on_segment(ear, [0.0, 0.0, 0.0], [0.0, 0.0, -5.0], 0.0, dt, 10.0).is_none());
        // Behind the muzzle, no distance, numbers that are not: nothing.
        assert!(
            flyby_on_segment(
                [-3.0, 0.0, 5.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, -5.0],
                0.0,
                dt,
                10.0
            )
            .is_none()
        );
        assert!(
            flyby_on_segment(ear, [0.0, 0.0, -10.0], [0.0, 0.0, -15.0], 0.0, dt, 0.0).is_none()
        );
        assert!(
            flyby_on_segment(ear, [0.0, 0.0, -10.0], [0.0, 0.0, -10.0], 0.0, dt, 10.0).is_none()
        );
        assert!(
            flyby_on_segment(ear, [0.0, 0.0, -10.0], [0.0, 0.0, f64::NAN], 0.0, dt, 10.0).is_none()
        );
        assert!(
            flyby_on_segment(
                ear,
                [0.0, 0.0, -10.0],
                [0.0, 0.0, -15.0],
                f64::NAN,
                dt,
                10.0
            )
            .is_none()
        );
        assert!(
            flyby_on_segment(
                [f64::INFINITY, 0.0, -10.0],
                [0.0, 0.0, -10.0],
                [0.0, 0.0, -15.0],
                0.0,
                dt,
                10.0
            )
            .is_none()
        );
    }

    #[test]
    fn a_flyby_is_softer_than_the_crack_and_falls_with_the_miss() {
        let reference = flyby_level_db(CRACK_CALIBRE_MM, CRACK_MACH * SOUND_SPEED_MPS);
        assert!((reference - FLYBY_DB).abs() < 1e-9, "{reference}");
        assert!(reference < crack_level_db(CRACK_CALIBRE_MM, CRACK_MACH * SOUND_SPEED_MPS));
        // A subsonic round of 300 m/s: 9.5 dB less for its speed.
        let slow = flyby_level_db(5.56, 300.0);
        assert!((reference - slow - 9.46).abs() < 0.01, "{slow}");
        assert_eq!(flyby_level_db(5.56, 0.0), f64::NEG_INFINITY);
        assert!(flyby_level_db(12.7, 900.0) > reference);
    }

    #[test]
    fn a_sound_stays_listed_until_it_is_heard_everywhere() {
        let s = sound();
        // A 160 dB shot is noticed to 4.7 km: 13.6 s, 816 ticks, and a second more.
        let until = audible_until(160.0, &s, 10);
        assert!(until > 10 + 60 + 800 && until < 10 + 60 + 830, "{until}");
        // A walking step, 10 m: 1.7 ticks of travel, so two, and a second.
        assert_eq!(audible_until(60.0, &s, 10), 10 + 60 + 2);
        // Under the threshold: a second only. A shot of 200 dB in the default air is noticed
        // to about 8 km, the air taking 10 dB a kilometre: about 24 seconds; where the air
        // takes nothing, the cap of thirty seconds is reached.
        assert_eq!(audible_until(30.0, &s, 10), 10 + 60);
        let loud = audible_until(200.0, &s, 10) - 70;
        assert!(loud > 1400 && loud < 1500, "{loud}");
        let no_air = Sound {
            air_db_per_km: 0.0,
            ..Sound::default()
        };
        assert_eq!(audible_until(200.0, &no_air, 10), 10 + AUDIBLE_MAX_TICKS);
        // Just noticed at 100 000 km, where 20 log10 of it has taken 160 dB.
        assert!((audible_range_m(200.0, &no_air) - 1.0e8).abs() < 1.0);
        assert!((audible_range_m(160.0, &s) - 4660.0).abs() < 150.0);
        assert!(
            (audible_range_m(
                160.0,
                &Sound {
                    air_db_per_km: 0.0,
                    ..Sound::default()
                }
            ) - 1.0e6)
                .abs()
                < 1.0
        );
        assert_eq!(audible_range_m(20.0, &s), 0.0);
    }
}
