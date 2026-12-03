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
//!
//! At most [`MAX_SOURCES_PER_TICK`] sounds start in one tick, in this order: the shots, the
//!   impacts, the steps. Later ones are left out ([`crate::Sim::sounds_dropped`]).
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
//! its eye, is above `threshold_db`: a `heard` event with the kind and the level, and a
//! behaviour that is not fighting searches towards it (a step of its own team it lets pass).
//! The shooter never hears its own shot, nor its impact; nobody hears their own steps; a
//! character that is down hears nothing.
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
use gamecraft_world::{Attachment, Character, Entity, EntityId, Launcher, Sound};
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
    /// The muzzle report of a shot as it reaches an ear: what a `heard` event of a shot in a
    /// world with settings names (what started it is a `shot`).
    Blast,
    /// The shock wave of a round faster than sound, passing near the ear: a `heard` event
    /// only (`docs/design/sound.md`, *The crack*).
    Crack,
}

impl SoundKind {
    /// The name, as JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            SoundKind::Shot => "shot",
            SoundKind::Footstep => "footstep",
            SoundKind::Impact => "impact",
            SoundKind::Blast => "blast",
            SoundKind::Crack => "crack",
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
    let level = CRACK_DB + calibre + speed;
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
    /// The shooter, the character that stepped, the shooter of the projectile that hit.
    pub source: EntityId,
    /// Where it started, world metres.
    pub point: [f64; 3],
    /// Its level at 1 m, decibels.
    pub level_db: f64,
    /// The tick it started in.
    pub tick: u64,
    /// The ammunition the shot named, while its launcher names any: a shot only.
    pub round: Option<String>,
}

/// A sound of the last ticks as it reaches a point ([`crate::Sim::audible`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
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
            .and_then(|shape| ray::ray_shape(from, dir, e, shape))
            .is_some_and(|hit| hit.distance_m <= reach);
        let mut box_hit = false;
        if !shape_hit
            && let Some(model) = e.model()
            && model.solid
            && model.collider.collides()
        {
            world.model_boxes(e, &mut |b| {
                if !box_hit
                    && ray::ray_box_oriented(from, dir, b.center, b.half, b.orientation())
                        .is_some_and(|hit| hit.distance_m <= reach)
                {
                    box_hit = true;
                }
            });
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

/// The level of `source` at `ear`: the level at the ear and the solids between. Entities
/// `skip` names are not solids (the source's own and the listener's own).
pub(crate) fn level_at_ear(
    field: &Field,
    source: &SoundSource,
    sound: &Sound,
    ear: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (f64, usize) {
    let (dx, dy, dz) = (
        ear[0] - source.point[0],
        ear[1] - source.point[1],
        ear[2] - source.point[2],
    );
    let distance = (dx * dx + dy * dy + dz * dz).sqrt();
    // Without any solid the level is at its highest: a listener that would not hear it then
    // has no line to measure.
    let clear = level_db_at(source.level_db, distance, 0, sound);
    if clear <= sound.threshold_db {
        return (clear, 0);
    }
    let solids = solids_between(field, source.point, ear, skip);
    (
        level_db_at(source.level_db, distance, solids, sound),
        solids,
    )
}

/// The `heard` events of `source`, which starts at the end of tick `start_tick`, in a world
/// with the settings `sound`, each with when it reaches the ear that hears it: every character
/// of `field` but the source, not down, whose ear (where its posture puts its eye) is above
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
        let Some(c) = e.character() else {
            continue;
        };
        if e.id == source.source || e.is_down() {
            continue;
        }
        let [x, _, z] = e.position;
        let [_, eye_y, _] = field.posture(id).eye(e.position, e.rotation_y_deg, c);
        let at = [x, eye_y, z];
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
        },
    ))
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
    let spread = CRACK_DB_PER_DECADE * crack.miss_m.max(1.0).plog10();
    let air = sound.air_db_per_km * crack.travel_m.max(0.0) / 1000.0;
    let clear = crack_level_db(calibre_mm, crack.speed_mps) - spread - air;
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
    let solids = solids_between(field, crack.point, ear, skip);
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

/// The sounds of `recent` (in the order they started) as they reach the point `at` in a world
/// with the settings `sound`: those within `radius_m` when it is given whose level at the
/// point is above the threshold, with how many solids the line crosses and where they are
/// from the point.
pub(crate) fn audible_at(
    field: &Field,
    sound: &Sound,
    recent: &[SoundSource],
    at: [f64; 3],
    radius_m: Option<f64>,
) -> Vec<Audible> {
    if !at.iter().all(|c| c.is_finite()) {
        return Vec::new();
    }
    recent
        .iter()
        .filter(|source| source.point.iter().all(|c| c.is_finite()))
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
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound() -> Sound {
        Sound::default()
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
    fn a_kind_and_a_band_have_their_names() {
        assert_eq!(SoundKind::Shot.name(), "shot");
        assert_eq!(SoundKind::Footstep.name(), "footstep");
        assert_eq!(SoundKind::Impact.name(), "impact");
        assert_eq!(SoundKind::Blast.name(), "blast");
        assert_eq!(SoundKind::Crack.name(), "crack");
        assert_eq!(
            serde_json::to_string(&SoundKind::Crack).unwrap(),
            "\"crack\""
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
}
