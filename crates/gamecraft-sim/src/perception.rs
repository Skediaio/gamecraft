//! Seeing: whether one character sees another (`docs/design/ballistics.md`, *Perception*).
//!
//! A character `a` sees `b` when
//!
//! 1. the distance from `a`'s eyes to `b`'s eyes is within what `a` can see of `b`: its
//!    **effective range**, times what the plants along the line leave of it
//!    ([`crate::vegetation`]) and what the water under its surface does (*Sight under
//!    water*, below), and how fast `b` moves; or, for [`REVEAL_S`] after a shot of
//!    `b`, [`REVEAL_RANGE_M`] as far as the mist and the rain let one see, whatever the light
//!    and the leaves;
//! 2. `b` lies within `a`'s field of view (horizontally, around where `a`'s head looks: its
//!    facing turned by its free look), and
//! 3. the line from `a`'s eyes to `b`'s eyes, or to `b`'s chest, is clear of the terrain and
//!    every shape but those of `a` and `b` themselves: the same ray maths as
//!    `query.line_of_sight` ([`crate::ray::line_of_sight`]). The leaves are not a wall: they
//!    shorten the range of 1, each line (eye, chest) for itself.
//!
//! `a`'s view range and field of view are its behaviour's `view_range_m` and `fov_deg`, or
//! [`DEFAULT_VIEW_RANGE_M`] and [`DEFAULT_FOV_DEG`] without one. The effective range is
//!
//! ```text
//! range = min(view_range * light, visibility_air)
//! light = N + (1 - N) * clamp((e - E_night) / (E_day - E_night), 0, 1)
//! visibility_air = 3.912 / (sigma_mist + sigma_rain)
//! sigma_mist = 3.912 * mist^2 / 120            (1/m; 120 m in a fog of 1)
//! sigma_rain = 3.912 / (400 * (0.8 / rain)^1.5) (1/m; 290 m in a rain of 1)
//! ```
//!
//! with `e` the sun's elevation, [`NIGHT_ELEVATION_DEG`] `E_night`, [`DAY_ELEVATION_DEG`]
//! `E_day` and [`NIGHT_RANGE_FACTOR`] `N`. The visibility of the air is Koschmieder's law over
//! the very extinction coefficients the renderer gives its mist and rain fog (VisionCraft
//! `visioncraft-render/src/atmosphere.rs`, `mist_extinction` and `rain_extinction`, MIT), so
//! what a player cannot see in the picture an enemy cannot see either.
//!
//! What is seen of `b` at that range:
//!
//! ```text
//! seen when distance <= range * motion * exp(-sum of density * length inside the crowns)
//! motion = 1 still; 1 + MOTION_RANGE * min(speed / walk, 2) when it moves
//!        (1.5 times as far walking at its walking speed, twice running)
//! ```
//!
//! the crowns and their densities in [`crate::vegetation`]; a line that starts inside a crown
//! (the seer's own bush) does not count its first metre inside it. A shot reveals its shooter:
//! for [`REVEAL_S`] it is seen within [`REVEAL_RANGE_M`] (no farther than the air lets one
//! see) whatever the light and the leaves, where the line of 3 is clear. What is seen is
//! computed from the world every time ([`Sight`]): nothing of it is in the state hash.
//!
//! # Seated
//!
//! A character in a seat that says where its eyes are (a `cushion`, or an `eye`;
//! [`gamecraft_world::Seat::seated_eye`], `docs/design/physics.md`, *Seats*) has them where
//! the seat puts them, turned and moved with the vehicle ([`crate::Sim::eye`]; since
//! 2026-12-09 for what it sees and what sees it), and its chest as far from them as a
//! standing body's chest is from its eyes: both lines start and end there, and the distance
//! is from eyes to eyes. So a low seat hides its occupant behind a wall that leaves a
//! standing body over the seat's base in view, and a high seat's `eye` sees over one that
//! hides it. In any other seat, and on foot, both are where its posture puts them, as ever.
//!
//! # Sight under water
//!
//! The line is shorter where it lies under the surface of a water: each metre of it under a
//! surface takes `1 / visibility_m` of the range from it (`visibility_m` of the `water`
//! component, 10 by default: a clear pond), over every stretch of the line under water, from
//! either side of the surface and through several waters one after the other
//! ([`gamecraft_world::under_water`]; `docs/design/water.md`, *Sight under water*). So
//!
//! ```text
//! water = clamp(1 - murk, 0, 1)    murk = sum over the waters of (metres in it) / visibility_m
//! seen when distance <= range * motion * leaves * water
//! ```
//!
//! each line (eye, chest) for itself, as the leaves are counted. Nothing is seen through
//! `visibility_m` metres of a water, whatever the range, and a shot reveals its shooter
//! through the murk as through the leaves while the water leaves anything of the line. A world
//! without water, and a line that meets none, see as they did, to the bit. `query.line_of_sight`
//! gives the same numbers for any two points.
//!
//! What a behaviour knows of the enemy it sees builds up from this ([`crate::ai`]):
//! [`sight_of`] says with how much visibility (the share the leaves and the water leave of the
//! line it is seen by) an enemy is seen, which is how fast it is known.
//!
//! # Things
//!
//! Besides the characters there are the things a looker sees by their middle: the shapes, the
//! zones, the interactables and the lights, and nothing else ([`thing_kind`]). Which entities
//! they are is a list of the simulation ([`crate::Sim::things`]), made when the world is taken
//! over as its characters are; whether a looker sees one is asked of the world when the
//! question is put. The question looks at the things around the eye, not at the list: the
//! simulation keeps them by cell ([`crate::thing_cells`], [`crate::Sim::things_near`]).

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;

use gamecraft_math::{Portable, yaw_forward};
use gamecraft_world::{Entity, EntityId, Environment, HeightField, World};

use crate::index::{Reach, SpatialIndex, Standing};
use crate::ray;
use crate::stance::look_yaw_deg;
use crate::vegetation::{self, PlantSpecies};
use crate::water::Waters;
use crate::{Body, Posture};

/// View range of a character without a behaviour, metres.
pub const DEFAULT_VIEW_RANGE_M: f64 = 300.0;
/// Field of view of a character without a behaviour, degrees.
pub const DEFAULT_FOV_DEG: f64 = 120.0;
/// Share of the view range left in full night.
pub const NIGHT_RANGE_FACTOR: f64 = 0.15;
/// Sun elevation at and below which it is full night, degrees (nautical dusk).
pub const NIGHT_ELEVATION_DEG: f64 = -12.0;
/// Sun elevation at and above which it is full day, degrees.
pub const DAY_ELEVATION_DEG: f64 = 6.0;
/// The chest, as a share of a character's height above its feet.
pub const CHEST_SHARE: f64 = 0.65;
/// Koschmieder's constant: visibility times extinction.
const KOSCHMIEDER: f64 = 3.912;
/// Visibility in a mist of 1 (fog), metres.
const FOG_VISIBILITY_M: f64 = 120.0;
/// Visibility in a rain of 0.8 (a downpour), metres.
const DOWNPOUR_VISIBILITY_M: f64 = 400.0;
/// The rain of [`DOWNPOUR_VISIBILITY_M`].
const DOWNPOUR_RAIN: f64 = 0.8;
/// Exponent of the rain's visibility.
const RAIN_EXPONENT: f64 = 1.5;
/// Below this horizontal distance, metres, a target counts as in view whatever the facing.
const MIN_FACING_DISTANCE_M: f64 = 1e-9;
/// How much faster movement lets a target be seen: the share of the range its speed adds at
/// its walking speed, and twice that from its running speed on. So it is seen 1.5 times as far
/// when it walks and twice as far when it runs, the shares by which it also shoots worse
/// ([`crate::stance::MOTION_SPREAD`]). 1 when it is still.
pub const MOTION_RANGE_FACTOR: f64 = 0.5;
/// A target slower than this, metres per second, counts as still.
pub const MOVING_SPEED_MPS: f64 = 0.05;
/// How long a shot reveals its shooter: it is then seen within [`REVEAL_RANGE_M`], whatever
/// the light and the leaves. Seconds.
pub const REVEAL_S: f64 = 2.0;
/// [`REVEAL_S`] in ticks.
pub const REVEAL_TICKS: u64 = 120;
/// How far a shot reveals its shooter, metres (as far as the mist and the rain let one see).
pub const REVEAL_RANGE_M: f64 = 300.0;

/// The extinction of mist and rain together, 1/m.
fn extinction(env: &Environment) -> f64 {
    let mist = env.mist.clamp(0.0, 1.0);
    let rain = env.rain.clamp(0.0, 1.0);
    let sigma_mist = KOSCHMIEDER * mist * mist / FOG_VISIBILITY_M;
    let sigma_rain = if rain > 0.0 {
        KOSCHMIEDER / (DOWNPOUR_VISIBILITY_M * (DOWNPOUR_RAIN / rain).ppowf(RAIN_EXPONENT))
    } else {
        0.0
    };
    let sigma = sigma_mist + sigma_rain;
    if sigma.is_finite() { sigma } else { 0.0 }
}

/// How far anything can be seen in the mist and rain of `env`, metres; infinite in clear air.
pub fn visibility_m(env: &Environment) -> f64 {
    let sigma = extinction(env);
    if sigma > 0.0 {
        KOSCHMIEDER / sigma
    } else {
        f64::INFINITY
    }
}

/// The share of the view range the light of `env` leaves (1 by day, [`NIGHT_RANGE_FACTOR`] at
/// night).
pub fn light_factor(env: &Environment) -> f64 {
    let e = env.sun().elevation_deg;
    let day =
        ((e - NIGHT_ELEVATION_DEG) / (DAY_ELEVATION_DEG - NIGHT_ELEVATION_DEG)).clamp(0.0, 1.0);
    let day = if day.is_finite() { day } else { 1.0 };
    NIGHT_RANGE_FACTOR + (1.0 - NIGHT_RANGE_FACTOR) * day
}

/// The effective range of a view range of `view_range_m` in `env`, metres.
pub fn effective_range_m(env: &Environment, view_range_m: f64) -> f64 {
    (view_range_m * light_factor(env)).min(visibility_m(env))
}

/// A character's eyes and chest, where its body is in the world ([`Posture::body_eye`],
/// [`Posture::body_chest`]: where its posture puts them, and where it lies when it is down);
/// of one in a seat, where the seat puts its body, lower while it slumps
/// ([`crate::seats::seated_body_of`], [`crate::seats::place_of`]).
fn eye_and_chest(s: &Sight, e: &Entity) -> Option<([f64; 3], [f64; 3])> {
    let character = e.character()?;
    if let Some(seated) = crate::seats::seated_body_of(s.world, s.bodies, e.id) {
        return Some((seated.eye, seated.chest));
    }
    let posture = posture(s, e.id);
    let place = crate::seats::place_of(s.world, s.bodies, e.id);
    Some((
        posture.body_eye(e.position, e.rotation_y_deg, character, place),
        posture.body_chest(e.position, e.rotation_y_deg, character, place),
    ))
}

/// What every look of one moment shares, while nothing in the world moves: one for all the
/// decisions of a tick, so that a man who looks at sixty others does not work it out sixty
/// times.
pub(crate) struct Moment<'a> {
    /// What a line meets wherever it runs, each with its box now
    /// ([`SpatialIndex::standing_everywhere`]): made at the first line.
    everywhere: OnceCell<Vec<(EntityId, Reach)>>,
    /// What the light leaves of a view range and how far the air lets one see
    /// ([`light_factor`], [`visibility_m`]): worked out at the first look.
    air: OnceCell<(f64, f64)>,
    /// What the lines of the ticks before stopped at.
    stopped: &'a RefCell<Stopped>,
}

impl<'a> Moment<'a> {
    /// A moment that remembers what lines stopped at in `stopped`.
    pub(crate) fn new(stopped: &'a RefCell<Stopped>) -> Moment<'a> {
        Moment {
            everywhere: OnceCell::new(),
            air: OnceCell::new(),
            stopped,
        }
    }

    /// `index` as it is asked in this moment of `world`.
    pub(crate) fn standing<'i>(&'i self, world: &World, index: &'i SpatialIndex) -> Standing<'i> {
        let everywhere = self
            .everywhere
            .get_or_init(|| index.standing_everywhere(world));
        Standing { index, everywhere }
    }
}

/// Most lines [`Stopped`] remembers: beyond it starts again from nothing.
const MAX_STOPPED: usize = 1 << 17;

/// What the last line from one character to another stopped at, to its eyes and to its chest:
/// where the next one looks first, as a wall that hid a man a tick ago mostly still does. It
/// changes how much is looked at and never an answer, so it is no state: in no hash, and a copy
/// of a simulation starts without it.
#[derive(Debug, Default)]
pub(crate) struct Stopped(BTreeMap<(EntityId, EntityId), [Option<EntityId>; 2]>);

impl Clone for Stopped {
    fn clone(&self) -> Stopped {
        Stopped::default()
    }
}

/// Everything a sight test reads of a running world: the world, its ground, what a ray can
/// meet and from where, the characters' bodies (postures and speeds), the plant species the
/// engine handed over, and who a shot has revealed until when. Built by [`crate::Sim`] and by
/// a behaviour's decision, so both see the same.
pub(crate) struct Sight<'a> {
    pub(crate) world: &'a World,
    pub(crate) heights: Option<&'a HeightField>,
    pub(crate) index: &'a SpatialIndex,
    pub(crate) bodies: &'a BTreeMap<EntityId, Body>,
    pub(crate) plants: &'a BTreeMap<String, PlantSpecies>,
    /// The water areas of the running world: what a line under their surface loses.
    pub(crate) waters: &'a Waters,
    /// The shooters a shot has revealed, each with the first tick it no longer does.
    pub(crate) revealed: &'a BTreeMap<EntityId, u64>,
    pub(crate) tick: u64,
    /// What the looks of this moment share, where many are made; without it each asks the
    /// whole question ([`ray::line_of_sight_in`]), with the same answer.
    pub(crate) moment: Option<&'a Moment<'a>>,
    /// The solids of the running world, with the placed triangles of the models that stand
    /// still: a line cuts a `trimesh` collider through them ([`crate::placed`]) instead of
    /// placing the mesh again.
    pub(crate) solids: &'a crate::solid::Solids,
}

/// The posture of the character `id`: its body's, the default without one.
fn posture(s: &Sight, id: EntityId) -> Posture {
    s.bodies
        .get(&id)
        .map_or_else(Posture::default, |b| b.posture)
}

/// How much farther a target is seen for moving: [`MOTION_RANGE_FACTOR`] over its speed
/// relative to its walking speed (at most twice: running), 1 for a target that is still
/// (slower than [`MOVING_SPEED_MPS`]), has no body or no known walking speed.
pub fn motion_factor(speed_mps: f64, walk_speed_mps: f64) -> f64 {
    if !(speed_mps.is_finite()
        && speed_mps > MOVING_SPEED_MPS
        && walk_speed_mps.is_finite()
        && walk_speed_mps > 0.0)
    {
        return 1.0;
    }
    1.0 + MOTION_RANGE_FACTOR * (speed_mps / walk_speed_mps).clamp(0.0, 2.0)
}

/// The horizontal speed of the body of `id`, 0 without one.
fn speed(s: &Sight, id: EntityId) -> f64 {
    s.bodies.get(&id).map_or(0.0, |body| {
        (body.velocity[0] * body.velocity[0] + body.velocity[2] * body.velocity[2]).sqrt()
    })
}

/// Whether `b` is revealed by a shot at the tick of `s`: a shot of its launcher was fired
/// less than [`REVEAL_S`] ago.
fn revealed(s: &Sight, b: &Entity) -> bool {
    s.revealed.get(&b.id).is_some_and(|until| *until > s.tick)
}

impl Sight<'_> {
    /// What the light leaves of a view range, and how far the air lets one see, metres.
    fn air(&self) -> (f64, f64) {
        let around = &self.world.environment;
        let ask = || (light_factor(around), visibility_m(around));
        self.moment.map_or_else(ask, |m| *m.air.get_or_init(ask))
    }

    /// [`effective_range_m`] here and now.
    pub(crate) fn effective_range_m(&self, view_range_m: f64) -> f64 {
        let (light, visibility_m) = self.air();
        (view_range_m * light).min(visibility_m)
    }

    /// The eyes of `a` and the eyes and chest of `b`; `None` when either is not a character.
    fn points(&self, a: &Entity, b: &Entity) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
        let (Some((eye, _)), Some((their_eye, chest))) =
            (eye_and_chest(self, a), eye_and_chest(self, b))
        else {
            return None;
        };
        Some((eye, their_eye, chest))
    }

    /// Whether the line from `eye` to `to` is clear of the terrain and every shape but those
    /// of `a` and `b`: the line to `b`'s eyes, or with `chest` to its chest.
    fn clear(&self, a: &Entity, b: &Entity, eye: [f64; 3], to: [f64; 3], chest: bool) -> bool {
        let _casting = crate::placed::casting(crate::placed::Caster::Sight);
        let (blocked, looked) = match self.moment {
            Some(moment) => self.blocked_at(moment, [a.id, b.id], eye, to, chest),
            None => {
                let skip = |id| id == a.id || id == b.id;
                let (sight, looked) = ray::line_of_sight_counted_solids(
                    self.world,
                    self.heights,
                    Some(self.index),
                    self.solids,
                    eye,
                    to,
                    skip,
                );
                (sight.is_none_or(|s| s.blocked_by.is_some()), looked)
            }
        };
        count(SightWork {
            lines: 1,
            looked: looked as u64,
            ..SightWork::default()
        });
        !blocked
    }

    /// [`Sight::clear`] the other way round, among the looks of `moment`, and how many entities
    /// it was tested against: first what the same line stopped at the last time.
    fn blocked_at(
        &self,
        moment: &Moment<'_>,
        [a, b]: [EntityId; 2],
        eye: [f64; 3],
        to: [f64; 3],
        chest: bool,
    ) -> (bool, usize) {
        let line = usize::from(chest);
        let mut stopped = moment.stopped.borrow_mut();
        let last = stopped.0.get(&(a, b)).and_then(|at| *at.get(line)?);
        let between = ray::Between {
            skip: &|id| id == a || id == b,
            everywhere: moment.standing(self.world, self.index).everywhere,
            last,
            solids: Some(self.solids),
        };
        let (blocked, by, looked) =
            ray::is_blocked(self.world, self.heights, self.index, eye, to, &between);
        if by.is_some() && by != last {
            if stopped.0.len() >= MAX_STOPPED {
                stopped.0.clear();
            }
            if let Some(kept) = stopped.0.entry((a, b)).or_default().get_mut(line) {
                *kept = by;
            }
        }
        (blocked, looked.tested)
    }
}

/// What the plants and the water leave of the line from `eye` to `to`, and the share the water
/// leaves of it: the leaves' visibility ([`crate::vegetation::visibility`]) times
/// [`gamecraft_world::sight_share`] of the murk of its way under water (*Sight under water*).
/// `(1, 1)` with neither; the same as the leaves alone, to the bit, without water.
fn along(s: &Sight, eye: [f64; 3], to: [f64; 3]) -> (f64, f64) {
    let water = gamecraft_world::sight_share(s.waters.sight(eye, to, s.heights).murk);
    (
        vegetation::visibility(s.world, Some(s.index), s.plants, eye, to) * water,
        water,
    )
}

/// What a character's sight leaves of its best line to another one
/// ([`crate::Sim::sight_line`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SightLine {
    /// What the plants and the water leave of the line, 0 to 1: the share of the seer's range
    /// within which the other is seen by it. 1 with no leaf and no water in the way.
    pub visibility: f64,
    /// How many metres of the line lie under the surface of a water.
    pub under_water_m: f64,
}

/// Whether `a` sees `b` (see the module docs). False when either is not a character or they
/// are the same.
pub(crate) fn sees(s: &Sight, a: &Entity, b: &Entity) -> bool {
    sight_of(s, a, b).is_some()
}

/// Whether `a` sees `b`, and with how much visibility ([`Looker::sight_of`]).
pub(crate) fn sight_of(s: &Sight, a: &Entity, b: &Entity) -> Option<f64> {
    Looker::of(s, a)?.sight_of(s, b)
}

/// One that looks: what is the same whomever it looks at.
pub(crate) struct Looker<'a> {
    who: &'a Entity,
    eye: [f64; 3],
    /// Its effective range ([`effective_range_m`]), and how far the air lets one see.
    range: f64,
    visibility_m: f64,
    /// Where its head looks on the ground plane (x, z), and the cosine of half its field of
    /// view; `None` for one that sees all around.
    cone: Option<([f64; 2], f64)>,
}

impl<'a> Looker<'a> {
    /// The character `a` as it looks now; `None` when it is not a character.
    pub(crate) fn of(s: &Sight, a: &'a Entity) -> Option<Looker<'a>> {
        let (eye, _) = eye_and_chest(s, a)?;
        let (view, fov) = a
            .behaviour()
            .map_or((DEFAULT_VIEW_RANGE_M, DEFAULT_FOV_DEG), |bh| {
                (bh.view_range_m, bh.fov_deg)
            });
        let cone = (fov < 360.0).then(|| {
            let f = yaw_forward(look_yaw_deg(a.rotation_y_deg, &posture(s, a.id)));
            ([f.x, f.z], (fov / 2.0).to_radians().pcos())
        });
        Some(Looker {
            who: a,
            eye,
            range: s.effective_range_m(view),
            visibility_m: s.air().1,
            cone,
        })
    }

    /// Whether it sees `b`, and with how much visibility: `Some(visibility)` where it does, the
    /// share the leaves leave of the line it is seen by (the eye line, else the chest line: the
    /// first clear one that reaches, 1 with no leaf in the way), `None` where it does not. The
    /// same test as [`sees`], once: what a behaviour's knowledge ([`crate::ai`]) rises by.
    pub(crate) fn sight_of(&self, s: &Sight, b: &Entity) -> Option<f64> {
        let (a, eye) = (self.who, self.eye);
        if a.id == b.id {
            return None;
        }
        count(SightWork {
            asked: 1,
            ..SightWork::default()
        });
        let (their_eye, chest) = eye_and_chest(s, b)?;
        let (dx, dy, dz) = (
            their_eye[0] - eye[0],
            their_eye[1] - eye[1],
            their_eye[2] - eye[2],
        );
        let distance = (dx * dx + dy * dy + dz * dz).sqrt();
        let by_flash = distance.is_finite()
            && distance <= REVEAL_RANGE_M.min(self.visibility_m)
            && revealed(s, b);
        let walk = b.character().map_or(0.0, |c| c.walk_speed_mps);
        let seen_range = self.range * motion_factor(speed(s, b.id), walk);
        if !(distance.is_finite() && (distance <= seen_range || by_flash)) {
            return None;
        }
        let horizontal = (dx * dx + dz * dz).sqrt();
        if horizontal > MIN_FACING_DISTANCE_M
            && let Some(([fx, fz], half)) = self.cone
        {
            let cos = (fx * dx + fz * dz) / horizontal;
            if cos < half {
                return None;
            }
        }
        [(their_eye, false), (chest, true)]
            .into_iter()
            .find_map(|(to, low)| {
                if !s.clear(a, b, eye, to, low) {
                    return None;
                }
                // A shot shows through the leaves and the murk alike, as long as the water
                // leaves something of the line.
                let (visibility, water) = along(s, eye, to);
                (if by_flash {
                    water > 0.0
                } else {
                    distance <= seen_range * visibility
                })
                .then_some(visibility)
            })
    }
}

/// What the plants and the water leave on the best of the two lines from `a`'s eyes to `b`
/// (its eyes, its chest), 0 to 1: 1 with no leaf and no water in the way
/// ([`crate::vegetation`], *Sight under water*), with the metres of that line under water:
/// of two as clear, the one under less water. `None` when either is not a character. It says
/// how far within `a`'s range `b` can be seen; it does not say whether the line is clear.
pub(crate) fn best_line(s: &Sight, a: &Entity, b: &Entity) -> Option<SightLine> {
    let (eye, their_eye, chest) = s.points(a, b)?;
    let line = |to| SightLine {
        visibility: along(s, eye, to).0,
        under_water_m: s.waters.sight(eye, to, s.heights).length_m,
    };
    let (eye_line, chest_line) = (line(their_eye), line(chest));
    // The visibility is the clearer of the two, as it always was; the metres are read on that
    // line: the eye line, else the chest line when it is as clear and under less water.
    let visibility = 0.0f64.max(eye_line.visibility).max(chest_line.visibility);
    let clearer = chest_line.visibility == visibility
        && (eye_line.visibility != visibility || chest_line.under_water_m < eye_line.under_water_m);
    let best = if clearer { chest_line } else { eye_line };
    Some(SightLine {
        visibility,
        under_water_m: best.under_water_m,
    })
}

/// What the questions of who sees whom did on a thread ([`sight_work`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SightWork {
    /// Pairs asked: whether one character sees another.
    pub asked: u64,
    /// Lines cast for them, to the eyes and to the chest.
    pub lines: u64,
    /// Entities those lines were tested against.
    pub looked: u64,
}

thread_local! {
    static SIGHT_WORK: std::cell::Cell<SightWork> = const {
        std::cell::Cell::new(SightWork { asked: 0, lines: 0, looked: 0 })
    };
}

/// What the simulations of this thread did since it started to say which character sees which:
/// a measure for tests, as [`things_visited`] is. It never affects a world and is not part of
/// any state.
pub fn sight_work() -> SightWork {
    SIGHT_WORK.with(std::cell::Cell::get)
}

/// Adds `done` to [`sight_work`].
fn count(done: SightWork) {
    SIGHT_WORK.with(|kept| {
        let so_far = kept.get();
        kept.set(SightWork {
            asked: so_far.asked.wrapping_add(done.asked),
            lines: so_far.lines.wrapping_add(done.lines),
            looked: so_far.looked.wrapping_add(done.looked),
        });
    });
}

thread_local! {
    /// The things handed to whoever asked for them on this thread ([`things_visited`]).
    static THINGS_VISITED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many things the simulations of this thread handed to whoever asked for them since it
/// started ([`crate::Sim::things`] and [`crate::Sim::things_near`]: every thing looked up
/// counts once): a measure for tests that assert a question of who sees what costs work in
/// proportion to what stands around the eye and not to the number of things (AGENTS.md
/// rule 18). It never affects a world and is not part of any state.
pub fn things_visited() -> u64 {
    THINGS_VISITED.with(std::cell::Cell::get)
}

/// Counts one thing handed out.
pub(crate) fn visited_thing() {
    THINGS_VISITED.with(|visited| visited.set(visited.get().saturating_add(1)));
}

/// The kind of a thing a looker sees by its middle besides the characters, `None` for what is
/// left out: a shape, a zone, an interactable or a light, in that order when it is several,
/// and no character: a character is seen as one, whatever else it has. What the simulation
/// lists as its things ([`crate::Sim::things`]) and what the answer of who sees what calls
/// them. A plant is not a thing of this list: what the leaves along a line leave of it is
/// read where the line crosses them ([`crate::vegetation`]).
pub fn thing_kind(e: &Entity) -> Option<&'static str> {
    if e.character().is_some() {
        None
    } else if e.shape().is_some() {
        Some("shape")
    } else if e.zone().is_some() {
        Some("zone")
    } else if e.interactable().is_some() {
        Some("interactable")
    } else if e.light().is_some() {
        Some("light")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reveal_ticks_are_reveal_seconds() {
        assert_eq!(REVEAL_TICKS as f64, REVEAL_S * f64::from(crate::TICK_HZ));
    }

    #[test]
    fn motion_is_still_walking_and_running() {
        assert_eq!(motion_factor(0.0, 1.6), 1.0);
        assert_eq!(motion_factor(0.04, 1.6), 1.0, "a creep is still");
        assert_eq!(motion_factor(f64::NAN, 1.6), 1.0);
        assert_eq!(motion_factor(1.6, 0.0), 1.0, "no walking speed: still");
        assert!((motion_factor(1.6, 1.6) - 1.5).abs() < 1e-12);
        assert!((motion_factor(2.4, 1.6) - 1.75).abs() < 1e-12);
        assert_eq!(
            motion_factor(5.0, 1.6),
            2.0,
            "running: never more than twice"
        );
        assert_eq!(motion_factor(1e300, 1.6), 2.0);
        assert_eq!(motion_factor(1e300, 1e300), 1.5);
    }
}
