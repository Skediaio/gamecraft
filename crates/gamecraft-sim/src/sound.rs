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

use gamecraft_math::{Portable, yaw_of};
use gamecraft_world::{Attachment, Character, Entity, EntityId, Launcher, Sound};
use serde::{Deserialize, Serialize};

use crate::EventKind;
use crate::combat::Field;
use crate::perception::MOVING_SPEED_MPS;
use crate::ray::{self, LINE_OF_SIGHT_END_TOLERANCE_M};
use crate::stance::{Posture, Stance};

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

/// What started a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundKind {
    /// A launcher fired.
    Shot,
    /// A character made a step on the ground.
    Footstep,
    /// A projectile hit something.
    Impact,
}

impl SoundKind {
    /// The name, as JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            SoundKind::Shot => "shot",
            SoundKind::Footstep => "footstep",
            SoundKind::Impact => "impact",
        }
    }
}

/// A sound that started: what it is, who caused it, where it started and how loud it is at
/// 1 m. For an impact the source is the shooter.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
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

/// The level at 1 m of a step of a character in the posture `posture` going `speed_mps`
/// ([`footstep_level_db`] of the module docs); `None` when it is too slow to step at all
/// (slower than [`MOVING_SPEED_MPS`], or a speed that is not a number).
pub fn footstep_level_db(
    sound: &Sound,
    posture: &Posture,
    speed_mps: f64,
    character: &Character,
) -> Option<f64> {
    if !(speed_mps.is_finite() && speed_mps > MOVING_SPEED_MPS) {
        return None;
    }
    let steps = &sound.footstep;
    Some(match posture.stance() {
        Stance::Prone => steps.prone_db,
        Stance::Crouch => steps.crouch_db,
        Stance::Stand => {
            let (walk, run) = (character.walk_speed_mps, character.run_speed_mps);
            let share = if run > walk && speed_mps > walk {
                ((speed_mps - walk) / (run - walk)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            steps.walk_db + (steps.run_db - steps.walk_db) * share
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

/// The `heard` events of `source` in a world with the settings `sound`: every character of
/// `field` but the source, not down, whose ear (where its posture puts its eye) is above the
/// threshold, in id order, each with the kind and the level at its ear.
pub(crate) fn heard(field: &Field, source: &SoundSource, sound: &Sound) -> Vec<EventKind> {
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
        let ear = [x, eye_y, z];
        let (level_db, _) = level_at_ear(field, source, sound, ear, |other| other == e.id);
        if level_db > sound.threshold_db {
            out.push(EventKind::Heard {
                who: e.id,
                target: source.source,
                point: source.point,
                kind: Some(source.kind),
                level_db: Some(level_db),
            });
        }
    }
    out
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

    #[test]
    fn steps_are_by_speed_and_stance() {
        let s = sound();
        let c = Character::default();
        let standing = Posture::default();
        assert_eq!(footstep_level_db(&s, &standing, 0.0, &c), None);
        assert_eq!(
            footstep_level_db(&s, &standing, 0.04, &c),
            None,
            "a creep is still"
        );
        assert_eq!(footstep_level_db(&s, &standing, f64::NAN, &c), None);
        assert_eq!(
            footstep_level_db(&s, &standing, 1.0, &c),
            Some(60.0),
            "below walking speed"
        );
        assert_eq!(footstep_level_db(&s, &standing, 1.6, &c), Some(60.0));
        assert_eq!(footstep_level_db(&s, &standing, 5.0, &c), Some(75.0));
        let mid = footstep_level_db(&s, &standing, 3.3, &c).unwrap_or(0.0);
        assert!((mid - 67.5).abs() < 1e-12, "{mid}");
        assert_eq!(footstep_level_db(&s, &standing, 50.0, &c), Some(75.0));
        let crouched = Posture {
            upright: 0.55,
            ..Posture::default()
        };
        assert_eq!(footstep_level_db(&s, &crouched, 0.96, &c), Some(50.0));
        let prone = Posture {
            upright: 0.20,
            ..Posture::default()
        };
        assert_eq!(footstep_level_db(&s, &prone, 0.4, &c), Some(45.0));
    }

    #[test]
    fn a_kind_has_its_name() {
        assert_eq!(SoundKind::Shot.name(), "shot");
        assert_eq!(SoundKind::Footstep.name(), "footstep");
        assert_eq!(SoundKind::Impact.name(), "impact");
        assert_eq!(
            serde_json::to_string(&SoundKind::Footstep).unwrap_or_default(),
            "\"footstep\""
        );
    }
}
