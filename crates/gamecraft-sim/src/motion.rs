//! One tick of one character: posture, facing, wanted velocity, jump and gravity, slope
//! limit, solids, other characters, ground, a vault in progress, and where a lean and a
//! rise stop at what is solid. Pure functions of their arguments, so every platform gives
//! the same bits.
//!
//! Water is in two places. A character whose feet are under the surface wades, slower by
//! depth, and one without a `swim` block is refused by water deeper than it wades
//! ([`crate::water`]). One with the block on swims instead: in water deeper than it wades the
//! surface is ground to it, at the level its body hangs ([`Surroundings::float_level`]): it
//! follows the surface and not the bed, lands on it after a fall, moves at its swimming
//! speed ([`swimming_velocity`]), stands up as it goes whatever stance it asks for (as a body
//! on a vault does: a crouch or a lie is ignored until it is out), jumps not, and is refused
//! by no water ([`Surroundings::deep_water`]). Water that flows carries it along
//! ([`crate::water`] docs, *Flow*): a swimmer by the whole flow, a wader by a share of it that
//! grows with the depth; still water leaves the very path it took. Below the level it floats
//! at it is a diver: the water is ground to it from the bed up to that level, and it goes down
//! or up by what its input asks ([`crate::dive`], *Diving and breath*). A body that is down in
//! deep water floats at the surface ([`dive::DROWNED_FLOAT_DEPTH_M`]), block or none, and rises
//! to that level as a body without an input does.
//!
//! **What is put under the ground comes up; what falls past the ground falls on**
//! (2026-12-28). A character under the terrain in the air is *beneath* the ground
//! ([`Surroundings::beneath`]) only when its feet are near the floor of the world
//! ([`Surroundings::NEAR_THE_FLOOR_M`]) or it falls faster than
//! [`Surroundings::FELL_PAST_MPS`]. What is put under the ground at rest (`y = 0` on a hill,
//! a level, a tool that raises the ground over a character in a jump) reads the surface and
//! comes up on the ground, as it ever did. What falls past the ground reads
//! [`Surroundings::ground`], the ground within reach of it (the terrain, like the solids,
//! at most a step ([`crate::STEP_HEIGHT_M`]) over its feet), and lands on the floor of the
//! world ([`crate::FALL_FLOOR_M`]) where it fell: until this rule the terrain counted however
//! far over the feet it was, and the people of a vehicle that stopped at the floor under the
//! rim were put on the ground a kilometre over them in one tick, and their bodies lay at the
//! rim. It is asked once a tick, for where the body is at the start of the tick, clamped
//! into the square: who was over the ground then lands on the ground, whatever the tick's
//! way did. A character that falls fast into a steep bank is lifted onto the surface and
//! takes the fall's damage there, as before; only what was under the ground at the start of
//! the tick falls on. The near and the fast count for one in the air only: a character that
//! stands within 5 m over the floor rises with the ground raised under it. A character that
//! stands on the ground rises with it, as ever, and a body in the water over it is as it was.

use gamecraft_math::{Portable, deg_to_rad, yaw_forward};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{Character, EntityId, HeightField, Swim};
use std::cell::Cell;

use crate::avoid::{Disc, out_of_disc, out_of_lying};
use crate::dive;
use crate::falls::{self, Landing};
use crate::index::SpatialIndex;
use crate::pace;
use crate::runoff::Runoff;
use crate::solid::{RESTING_ON_A_BODY_M, Solid, Solids};
use crate::stance::{self, EYE_CLEARANCE_M, Posture, Stance};
use crate::vault::{self, Vault, VaultKind};
use crate::water::{Waters, refused, wade_flow_share, wade_share};
use crate::{
    Body, DT, FALL_FLOOR_M, GRAVITY_MPS2, Input, Limbs, MAX_PUSH_ITERATIONS, STEP_HEIGHT_M,
    floor_of_the_world,
};

/// How far above the terrain, metres, a character's feet may be and still count as standing
/// on the terrain itself (for the slope limit) rather than on a solid.
const ON_TERRAIN_TOLERANCE_M: f64 = 1e-9;

/// How far beyond its radius and its step a character's solids are gathered, metres: a push
/// moves it by no more in the common case, and if it does ([`Surroundings::push_out`]) every
/// solid is looked at after all.
const PUSH_REACH_MARGIN_M: f64 = 1.0;
/// Most times a push pass starts again with a square grown as far as the character was carried
/// before every solid is looked at.
const MAX_REACHES: usize = 4;
/// Most steps a held character tries to step up onto in a tick, from the lowest up: a cap on
/// the work a clutter of low solids around it can ask for.
const MAX_STEP_TRIES: usize = 8;
/// The shares of a posture's step that are tried, from the largest down, when the whole step
/// would put the head in what is solid: the largest that keeps the eye clear is taken, or
/// none. Eighths, so a lean stopped by a wall settles within an eighth of a tick's lean of
/// the wall (0.6 cm) and stays there.
const HEAD_STOP_SHARES: [f64; 8] = [0.875, 0.75, 0.625, 0.5, 0.375, 0.25, 0.125, 0.0];
/// How many samples a posture's way is checked at for the eye: quarters.
const PATH_SAMPLES: usize = 4;

/// What a character moves through: the terrain, the solids of the running world, the index
/// that says which of them are around a place, and a count of the solids tested.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Surroundings<'a> {
    /// The terrain's height field, `None` without terrain.
    pub(crate) heights: Option<&'a HeightField>,
    /// Every solid of the running world, in id order.
    pub(crate) solids: &'a Solids,
    /// Which solids are around a place.
    pub(crate) index: &'a SpatialIndex,
    /// The water areas of the running world ([`crate::water`]).
    pub(crate) water: &'a Waters,
    /// The water on the ground ([`crate::runoff`]): a character wades in it as in a pond.
    pub(crate) runoff: &'a Runoff,
    /// How many solids were tested: the work, counted (AGENTS.md rule 18).
    pub(crate) tests: &'a Cell<u64>,
}

/// Where a character is and how it moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct State {
    /// The entity's base, world metres.
    pub(crate) position: [f64; 3],
    /// The entity's `rotation_y_deg`.
    pub(crate) rotation_y_deg: f64,
    /// The body.
    pub(crate) body: Body,
}

/// A character after one tick ([`Surroundings::step`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stepped {
    /// Where the character is and how it moves.
    pub(crate) state: State,
    /// The landing of the tick: how fast, metres per second downwards, its feet reached the
    /// ground after a fall. `None` while it stays on the ground or in the air.
    pub(crate) landing_mps: Option<f64>,
    pub(crate) push: Option<(EntityId, [f64; 2])>,
    /// The character jumped this tick: its feet left the ground by a press of `jump`
    /// (not by an edge, a vault or a climb), the one tick the jump begins.
    pub(crate) jumped: bool,
    /// The horizontal velocity (x, z) the character set out at: what its input asks for, as
    /// the posture it reached this tick, its load and the water it stands in leave it, before
    /// the flow of the water carries it along and before anything holds it back
    /// ([`crate::held_back`] measures the progress of a character that does not walk the
    /// mesh against it). Zero for one that asks nothing, on a vault and on a ladder.
    pub(crate) wanted: [f64; 2],
}

/// Where a character's body is while its posture moves this tick, for the look that keeps
/// its eye out of what is solid: where it stands, its feet, where it faces, and the top of
/// its collider as the body is now.
#[derive(Clone, Copy)]
struct Head<'a> {
    /// The centre of its circle, x and z.
    p: [f64; 2],
    /// Its feet.
    feet: f64,
    /// Where it faces this tick.
    yaw_deg: f64,
    /// The top of the collider as the body stands now, world metres.
    head_y: f64,
    /// The character.
    character: &'a Character,
}

/// `(forward, right)` scaled down onto the unit disc when longer than 1. Finite input stays
/// finite.
pub(crate) fn clamp_to_disc(forward: f64, right: f64) -> (f64, f64) {
    let len_sq = forward * forward + right * right;
    if len_sq > 1.0 {
        let len = len_sq.sqrt();
        (forward / len, right / len)
    } else {
        (forward, right)
    }
}

/// How a body that is down is pulled while a character drags it ([`crate::drag`]): the
/// horizontal velocity its shoulders are pulled at, metres per second, and the way it lies
/// once this tick has turned it, as a yaw in degrees (the turn follows from the pull, and is
/// refused where it would put the body in a wall: then it is the yaw it has).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pull {
    /// The horizontal velocity (x, z), metres per second.
    pub(crate) velocity: [f64; 2],
    /// The yaw the body lies at after the step, degrees.
    pub(crate) yaw_deg: f64,
}

/// What moves a character besides its input: a body that takes no input (one that is down)
/// moves only by a pull; one that gives way walks the course chosen for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Led {
    /// Nothing: its input alone, or nothing at all.
    None,
    /// The way avoidance chose for it ([`crate::avoid`]), a unit vector: it walks along that
    /// instead of along its input, at the same speed.
    Course((f64, f64)),
    /// A body that is down, pulled by its shoulders ([`crate::drag`]).
    Pull(Pull),
}

/// The way (x, z) an input points a character: along its facing and sideways, the
/// `(forward, right)` pair clamped to the unit disc; or along `course` (a unit vector) when
/// it is steered that way. Finite input stays finite; a course that is not finite is not a
/// course.
fn steered(input: &Input, course: Option<(f64, f64)>) -> (f64, f64) {
    let (forward, right) = clamp_to_disc(input.forward, input.right);
    let f = yaw_forward(input.yaw_deg);
    // The facing turned 90 degrees clockwise seen from above.
    let (rx, rz) = (-f.z, f.x);
    // A unit-disc combination of two orthonormal vectors: each part is at most 1, so the
    // product with a finite speed stays finite.
    match course {
        Some((cx, cz)) if cx.is_finite() && cz.is_finite() => (cx, cz),
        _ => (f.x * forward + rx * right, f.z * forward + rz * right),
    }
}

/// The share of its speed a character's legs still give: 1 for a share that is not a number
/// (a sound pair of legs), at most 1.
fn legs_share(legs: f64) -> f64 {
    let legs = if legs.is_finite() { legs } else { 1.0 };
    legs.clamp(0.0, 1.0)
}

/// The horizontal velocity (x, z) of a character that swims with the block `swim`: its
/// swimming speed along the way its input points (or its course), times the share its legs
/// still give. Running and the pace are not its while it swims: `speed_mps` is what it has.
pub(crate) fn swimming_velocity(
    input: &Input,
    swim: &Swim,
    legs: f64,
    course: Option<(f64, f64)>,
) -> (f64, f64) {
    let (dx, dz) = steered(input, course);
    let speed = swim.speed_mps * legs_share(legs);
    let (vx, vz) = (dx * speed, dz * speed);
    if vx.is_finite() && vz.is_finite() {
        (vx, vz)
    } else {
        (0.0, 0.0)
    }
}

/// The horizontal velocity (x, z) an input asks of a character in the posture `posture`: its
/// walking speed times the posture's share of it and times the input's `pace` (a share of the
/// walking speed, [`crate::pace`]; the whole walk when it is not a number), or its running
/// speed when it asks to run and may (standing only); and times `legs`, the share its legs
/// still give (1 while they are sound). With a `course` (a unit vector) the character walks
/// along that instead of along its input, at the same speed: the way it gives way to another
/// character ([`crate::avoid`]). Whether it may run is the posture's say alone here; the
/// limbs of a body may refuse a run too, a broken bone does ([`wanted_velocity_of`]).
pub(crate) fn wanted_velocity(
    input: &Input,
    character: &Character,
    posture: &Posture,
    legs: f64,
    course: Option<(f64, f64)>,
) -> (f64, f64) {
    velocity(input, character, posture, legs, posture.may_run(), course)
}

/// As [`wanted_velocity`], for the `limbs` of a body: at the share its legs give, and it runs
/// only if its limbs let it ([`Limbs::may_run`]: never while a leg's bone is broken, splinted
/// or not, 2026-12-31) as well as its posture does. What the step of a character asks of it
/// ([`Surroundings::step`]), of the way it gives way to another ([`crate::avoid`]) and of
/// the progress it should make ([`crate::held_back`]).
pub(crate) fn wanted_velocity_of(
    input: &Input,
    character: &Character,
    posture: &Posture,
    limbs: &Limbs,
    course: Option<(f64, f64)>,
) -> (f64, f64) {
    velocity(
        input,
        character,
        posture,
        limbs.speed_share(),
        posture.may_run() && limbs.may_run(),
        course,
    )
}

/// The two above: `may_run` says whether a run is the character's to ask.
fn velocity(
    input: &Input,
    character: &Character,
    posture: &Posture,
    legs: f64,
    may_run: bool,
    course: Option<(f64, f64)>,
) -> (f64, f64) {
    let (dx, dz) = steered(input, course);
    let legs = if legs.is_finite() { legs } else { 1.0 };
    // As stored, the pace is within the ladder; anything else (which cannot be stored, but a
    // body is safe) is the whole walk, or the nearer end of the ladder.
    let share = if input.pace.is_finite() {
        input.pace.clamp(pace::SLOWEST, pace::DEFAULT)
    } else {
        pace::DEFAULT
    };
    let speed = if input.run && may_run {
        character.run_speed_mps
    } else {
        character.walk_speed_mps * posture.speed_share() * share
    } * legs.clamp(0.0, 1.0);
    let (vx, vz) = (dx * speed, dz * speed);
    if vx.is_finite() && vz.is_finite() {
        (vx, vz)
    } else {
        (0.0, 0.0)
    }
}

impl Surroundings<'_> {
    /// The terrain height under `x`, `z`, `None` without terrain or outside it.
    fn terrain(&self, x: f64, z: f64) -> Option<f64> {
        self.heights.and_then(|h| h.height_at(x, z))
    }

    /// Clamps a centre into the terrain square (when there is one) and the coordinate limit
    /// of the world document.
    fn clamp_horizontal(&self, x: f64, z: f64) -> (f64, f64) {
        let (mut x, mut z) = (
            x.clamp(-MAX_COORDINATE_M, MAX_COORDINATE_M),
            z.clamp(-MAX_COORDINATE_M, MAX_COORDINATE_M),
        );
        if let Some(h) = self.heights {
            let [x0, z0] = h.min();
            let [x1, z1] = h.max();
            if x0 <= x1 && z0 <= z1 {
                x = x.clamp(x0, x1);
                z = z.clamp(z0, z1);
            }
        }
        (x, z)
    }

    /// Whether a character standing on the terrain at (`x0`, `z0`) with its feet at `feet`
    /// may not step to (`x1`, `z1`) because the terrain rises steeper than `max_slope_deg`.
    /// Downhill, level, standing on a solid, or no terrain: allowed.
    fn slope_blocks(
        &self,
        from: (f64, f64),
        to: (f64, f64),
        feet: f64,
        max_slope_deg: f64,
    ) -> bool {
        let (Some(h0), Some(h1)) = (self.terrain(from.0, from.1), self.terrain(to.0, to.1)) else {
            return false;
        };
        if feet > h0 + ON_TERRAIN_TOLERANCE_M {
            return false;
        }
        let rise = h1 - h0;
        if rise <= 0.0 {
            return false;
        }
        let (dx, dz) = (to.0 - from.0, to.1 - from.1);
        let run = (dx * dx + dz * dz).sqrt();
        rise > run * deg_to_rad(max_slope_deg).ptan()
    }

    /// The solids within `reach` of (`x`, `z`), in id order: the entities the index finds
    /// there, in the order a walk over every solid would meet them.
    fn around(&self, x: f64, z: f64, reach: f64) -> Vec<&Solid> {
        self.solids.of_ids(&self.index.near([x, z], reach))
    }

    /// The solids within `reach` of (`x`, `z`) that stand still: [`Surroundings::around`]
    /// without the moving bodies.
    fn around_still(&self, x: f64, z: f64, reach: f64) -> Vec<&Solid> {
        self.solids.of_ids_still(&self.index.near([x, z], reach))
    }

    /// Counts that `n` solids were looked at: the work, counted (AGENTS.md rule 18).
    fn count(&self, n: usize) {
        self.tests.set(
            self.tests
                .get()
                .saturating_add(u64::try_from(n).unwrap_or(u64::MAX)),
        );
    }

    /// The top a grounded character steps up onto when a solid holds it back from `wanted`
    /// with its feet at `feet`: of the steps its circle meets there ([`Solid::step_top`]), the
    /// lowest on which the whole capsule fits, its body as its posture shapes it, as no solid
    /// pushes the circle at `wanted` once the character stands on it: the first step of the
    /// stair, as a walker takes them. The [`MAX_STEP_TRIES`] lowest are tried. `None` when
    /// there is no such step or none fits.
    fn step_up(
        &self,
        wanted: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
    ) -> Option<f64> {
        let around = self.around(wanted[0], wanted[1], character.radius_m);
        self.count(around.len());
        let mut tops: Vec<f64> = around
            .into_iter()
            .filter_map(|solid| {
                solid.step_top(wanted, character.radius_m, feet, character.height_m)
            })
            .collect();
        tops.sort_by(|a, b| a.total_cmp(b));
        tops.dedup();
        tops.into_iter()
            .take(MAX_STEP_TRIES)
            .find(|&top| self.push_out(wanted, top, character, posture) == wanted)
    }

    /// Whether a character at (`x`, `z`) with its feet at `feet` is not lowered to `lower`:
    /// its circle still rests on a top at `feet` ([`Solid::is_ledge`]) and a solid would push
    /// it there once it stands at `lower`.
    fn on_a_ledge(
        &self,
        p: [f64; 2],
        feet: f64,
        lower: f64,
        character: &Character,
        posture: &Posture,
    ) -> bool {
        let around = self.around(p[0], p[1], character.radius_m);
        self.count(around.len());
        around
            .iter()
            .any(|solid| solid.is_ledge(p, character.radius_m, feet))
            && self.push_out(p, lower, character, posture) != p
    }

    /// The ground under `x`, `z` for feet that can reach up to `reach`: the highest of the
    /// terrain, where the feet are not under it (at most [`STEP_HEIGHT_M`] over them, as a
    /// step they take), and the tops of boxes and cylinders containing the point whose top is
    /// at most `reach`; the floor of the world under the point ([`crate::floor_of_the_world`],
    /// [`FALL_FLOOR_M`] in an ordinary world) when there is none. A ground is a ground for a
    /// body only within reach of it (2026-12-28): until then the terrain counted however far
    /// over the feet it was, and a body that came to the floor of the world under the terrain
    /// was put on the ground a kilometre over it. What stands on the ground reads
    /// [`Self::surface`], which rises with it.
    pub(crate) fn ground(&self, x: f64, z: f64, reach: f64) -> f64 {
        let mut best = self.terrain(x, z).filter(|h| *h <= reach);
        for solid in self.around(x, z, 0.0) {
            if let Some(top) = solid.support_top(x, z)
                && top <= reach
            {
                best = Some(best.map_or(top, |b| b.max(top)));
            }
        }
        best.unwrap_or_else(|| floor_of_the_world(self.heights, [x, reach, z]))
    }

    /// The surface under `x`, `z` for a body that stands on the ground: the highest of the
    /// terrain, however high it rises under it or ahead of it, and the tops of boxes and
    /// cylinders containing the point whose top is at most `reach`; [`FALL_FLOOR_M`] when
    /// there is none. What a character that stands on the ground follows up (rule 7 of
    /// `Sim`'s docs: the ground rises under it, and it rises with it) and what the head of a
    /// lying body, the far side of a vault and the bank a swimmer meets ask of the ground
    /// ahead. A body in the air, or at the floor of the world, asks [`Self::ground`].
    pub(crate) fn surface(&self, x: f64, z: f64, reach: f64) -> f64 {
        let mut best = self.terrain(x, z);
        for solid in self.around(x, z, 0.0) {
            if let Some(top) = solid.support_top(x, z)
                && top <= reach
            {
                best = Some(best.map_or(top, |b| b.max(top)));
            }
        }
        best.unwrap_or(FALL_FLOOR_M)
    }

    /// Whether feet at `feet` at (`x`, `z`) are on the floor of the world: at or under the
    /// floor under them ([`crate::floor_of_the_world`]). Nothing is read unless they are at
    /// or under [`FALL_FLOOR_M`], so an ordinary world pays nothing.
    pub(crate) fn at_the_floor(&self, x: f64, z: f64, feet: f64) -> bool {
        feet <= FALL_FLOOR_M && feet <= floor_of_the_world(self.heights, [x, feet, z])
    }

    /// How far over the floor of the world the feet of a character in the air under the
    /// ground are still held to be at it, metres: the people of a vehicle that stops at the
    /// floor are left a few metres over it, by their seats (measured: 1.92 m), and must land
    /// on the floor and not on the ground a kilometre over them.
    pub(crate) const NEAR_THE_FLOOR_M: f64 = 5.0;
    /// Faster than this, metres per second downwards, a character in the air under the
    /// ground has fallen past the ground: it falls on, and lands on the floor of the world.
    /// A character is put under the ground at rest or at a walk's pace (`y = 0` on a hill, a
    /// level, a sculpting tool that raises the ground over a character in a jump): it comes
    /// up on the ground, as it ever did. The fastest fall of a jump is its own speed back
    /// (4.5 m/s for the engine's character); who gets out of a vehicle that fell 20 m already
    /// has 19.8 m/s; 10 m/s is the fall from 5.1 m, between them (2026-12-28).
    pub(crate) const FELL_PAST_MPS: f64 = 10.0;

    /// Whether the terrain at (`x`, `z`) is more than a step ([`STEP_HEIGHT_M`]) over `feet`:
    /// a body there is under the ground.
    pub(crate) fn under_the_terrain(&self, x: f64, z: f64, feet: f64) -> bool {
        self.terrain(x, z).is_some_and(|h| h > feet + STEP_HEIGHT_M)
    }

    /// Whether a character with its feet at `feet` at (`x`, `z`) at the start of a tick, going
    /// down at `down_mps`, `grounded` or in the air, is beneath the ground it would read: the
    /// terrain there is more than a step over its feet, and either its feet are at the floor
    /// of the world, or it is in the air and its feet are near that floor
    /// ([`Self::NEAR_THE_FLOOR_M`]) or it falls faster than [`Self::FELL_PAST_MPS`]. The
    /// near and the fast count for one in the air only: a character that stands on a terrain
    /// within 5 m over the floor rises with the ground that is raised under it (rule 7 of
    /// `Sim`'s docs), as one anywhere else does. (`x`, `z`) are clamped into the terrain
    /// square: one that is beyond the edge reads the rim. What is *put* under the ground comes
    /// up: at rest or at a walk's pace it reads the surface, as it ever did. What *falls past*
    /// the ground falls on: it reads [`Self::ground`] only, so the terrain over it is nothing
    /// to it, here and ahead, and it is in no water that lies over that terrain. So a fall
    /// beyond the edge of the world lands on the floor where it fell, and lies there.
    ///
    /// Asked once, at the start of the tick, where the body was: a fact of the tick, not of
    /// the place the tick's way brought it to. A character that falls faster than
    /// `FELL_PAST_MPS` and moves into a steep bank was taken, at the bank, for one that fell
    /// past the ground, and fell through the hill (review 2); main lifts it on the surface,
    /// and it takes the fall's damage there.
    pub(crate) fn beneath(&self, x: f64, z: f64, feet: f64, down_mps: f64, grounded: bool) -> bool {
        let (x, z) = self.clamp_horizontal(x, z);
        self.under_the_terrain(x, z, feet)
            && (self.at_the_floor(x, z, feet)
                || (!grounded
                    && (feet
                        <= floor_of_the_world(self.heights, [x, feet, z])
                            + Self::NEAR_THE_FLOOR_M
                        || down_mps > Self::FELL_PAST_MPS)))
    }

    /// What a body lands on that comes down at (`x`, `z`), over the surface at `bed`, from
    /// `from` metres up, having left the ground at rest under `gravity_mps2`: how far down
    /// the ground is, or the level a swimmer floats at (`float_depth_m`), and the landing
    /// there, by the speed it enters the water with where that is deeper than a character
    /// wades.
    fn landing_from(
        &self,
        [x, from, z]: [f64; 3],
        bed: f64,
        gravity_mps2: f64,
        float_depth_m: Option<f64>,
    ) -> (f64, Landing) {
        let depth = self.deep(x, z, bed);
        let ground = match (depth, float_depth_m) {
            (Some(depth), Some(float)) => bed.max(bed + depth - float),
            _ => bed,
        };
        let landing = Landing {
            speed_mps: falls::fallen(from - ground, gravity_mps2).0,
            entry_mps: depth.map(|d| falls::fallen(from - (bed + d), gravity_mps2).0),
        };
        (from - ground, landing)
    }

    /// Whether the step a character is about to take off the ground, to `to` at `velocity`
    /// (x, z), ends in a landing that `hurts` (`docs/design/ai.md`, *The edge of a drop*): its
    /// feet are at `feet` and the surface under `to`, at `bed`, lies more than a step lower.
    /// One more look at the ground, ahead:
    ///
    /// - the landing right there hurts: is there ground it comes over before it has fallen a
    ///   step, the far side of a crack? Then it goes, as it always went over one;
    /// - it does not: the fall carries it on, past a sill and over the deep behind it. What
    ///   it lands on by then must not hurt either.
    #[allow(clippy::too_many_arguments)]
    fn a_drop_that_hurts(
        &self,
        to: [f64; 2],
        bed: f64,
        feet: f64,
        velocity: [f64; 2],
        gravity_mps2: f64,
        float_depth_m: Option<f64>,
        hurts: &dyn Fn(Landing) -> bool,
    ) -> bool {
        let (drop_m, landing) =
            self.landing_from([to[0], feet, to[1]], bed, gravity_mps2, float_depth_m);
        let deep = hurts(landing);
        let ticks = if deep {
            // The last tick it has not fallen a step yet.
            falls::fallen(STEP_HEIGHT_M, gravity_mps2).1 - 1.0
        } else {
            falls::fallen(drop_m, gravity_mps2).1
        };
        let ahead_s = ticks.max(0.0) * DT;
        let (x, z) =
            self.clamp_horizontal(to[0] + velocity[0] * ahead_s, to[1] + velocity[1] * ahead_s);
        let bed = self.surface(x, z, feet + STEP_HEIGHT_M);
        hurts(
            self.landing_from([x, feet, z], bed, gravity_mps2, float_depth_m)
                .1,
        )
    }

    /// Pushes a character's circle at `start` out of the solids around it, exactly as a walk
    /// over every solid would (up to [`MAX_PUSH_ITERATIONS`] rounds, in id order).
    ///
    /// The solids are gathered in a square around `start`. A solid that meets the circle
    /// comes within the radius of its centre, so the pass is complete whenever the centre
    /// stays inside the square's inner edge. A character placed deep inside something large
    /// is carried beyond it; then the pass starts again from `start` with the square grown as
    /// far as it was carried (at most [`MAX_REACHES`] times, then over every solid).
    pub(crate) fn push_out(
        &self,
        start: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
    ) -> [f64; 2] {
        self.push_out_where(start, feet, character, posture, false)
    }

    /// [`Surroundings::push_out`] over what stands still only: the fixed solids and the
    /// doors, never a moving body. For a body that is down (2026-12-31, `docs/design/
    /// death.md`, *A body that is down and a vehicle*): a vehicle's hull or a crate that
    /// comes onto it passes over it and does not carry it along; until then the pass pushed it
    /// out ahead of a car's hull every tick, and a game saw a man carried 70 m ahead of the
    /// bumper. A wall or a door still pushes it, as it did. A body on its feet is pushed out
    /// of everything, as ever.
    pub(crate) fn push_out_of_still(
        &self,
        start: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
    ) -> [f64; 2] {
        self.push_out_where(start, feet, character, posture, true)
    }

    /// [`Surroundings::push_out`], over the moving bodies too unless `still_only`.
    fn push_out_where(
        &self,
        start: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
        still_only: bool,
    ) -> [f64; 2] {
        let radius = character.radius_m;
        let mut reach = radius + character.run_speed_mps * DT + PUSH_REACH_MARGIN_M;
        for _ in 0..MAX_REACHES {
            let around = if still_only {
                self.around_still(start[0], start[1], reach)
            } else {
                self.around(start[0], start[1], reach)
            };
            let Some(p) = self.pushed(start, &around, feet, character, posture) else {
                break;
            };
            let carried = (p[0] - start[0]).abs().max((p[1] - start[1]).abs());
            if carried <= reach - radius {
                return p;
            }
            reach = carried + radius + PUSH_REACH_MARGIN_M;
        }
        // Over every solid, the ones that stand still or all: the exact result, whatever it
        // costs.
        let everywhere = if still_only {
            self.solids.all_still()
        } else {
            self.solids.all_including_bodies()
        };
        self.pushed(start, &everywhere, feet, character, posture)
            .unwrap_or(start)
    }

    /// Up to [`MAX_PUSH_ITERATIONS`] rounds of pushing the circle at `start` out of `around`,
    /// in their order; `None` for a position that is not finite (there is none: a solid that
    /// would push to one pushes not at all).
    fn pushed(
        &self,
        start: [f64; 2],
        around: &[&Solid],
        feet: f64,
        character: &Character,
        posture: &Posture,
    ) -> Option<[f64; 2]> {
        let mut p = start;
        for _ in 0..MAX_PUSH_ITERATIONS {
            let mut moved = false;
            for solid in around {
                self.tests.set(self.tests.get().saturating_add(1));
                if let Some(q) = solid.push(
                    p,
                    character.radius_m,
                    feet,
                    posture.collider_height(character),
                ) {
                    p = q;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        p.iter().all(|v| v.is_finite()).then_some(p)
    }

    /// The wanted velocity (x, z) of a character standing with its feet at `y0` by
    /// (`x0`, `z0`), scaled by the share it keeps in the water it stands in (1 on dry land and
    /// up to the knee: then the very numbers it was given).
    fn wading(&self, x0: f64, z0: f64, y0: f64, vx: f64, vz: f64) -> (f64, f64) {
        if self.no_water() {
            return (vx, vz);
        }
        let share = wade_share(self.water_depth(x0, z0, y0));
        if share == 1.0 {
            (vx, vz)
        } else {
            (vx * share, vz * share)
        }
    }

    /// The depth of the water at (`x`, `z`) over the ground `ground` when it is deeper than a
    /// character wades ([`refused`]): the water a character with a `swim` block floats in.
    /// `None` on dry or wadeable ground, and in a world without water.
    fn deep(&self, x: f64, z: f64, ground: f64) -> Option<f64> {
        if self.no_water() {
            return None;
        }
        self.water_depth(x, z, ground).filter(|d| refused(Some(*d)))
    }

    /// Whether the world holds no water a character could stand in: no water area and no
    /// water on the ground.
    pub(crate) fn no_water(&self) -> bool {
        self.water.is_empty() && self.runoff.is_empty()
    }

    /// How deep the water is at (`x`, `z`) over the ground `ground` (`None`: dry): the deeper
    /// of the water areas' ([`Waters::depth_at`]) and the water on the ground's
    /// ([`Runoff::depth_above`]).
    fn water_depth(&self, x: f64, z: f64, ground: f64) -> Option<f64> {
        Waters::depth_with(self.water, self.runoff, x, z, ground)
    }

    /// Where a character floats over (`x`, `z`), the ground under which is `ground`, with its
    /// body hanging `float_depth_m` under the surface: the surface of the water there less that
    /// depth, when the water is deeper than it wades; `None` on dry or wadeable ground. The
    /// water is ground to it at that level: higher than the bed wherever the water is deeper
    /// than it hangs.
    fn float_level(&self, x: f64, z: f64, ground: f64, float_depth_m: f64) -> Option<f64> {
        self.deep(x, z, ground)
            .map(|depth| ground + depth - float_depth_m)
    }

    /// Whether the step from `from` to `to` (positions, feet on y) enters water too deep to
    /// wade: the character was on dry or wadeable ground and the ground under the place it
    /// would step to lies more than [`crate::water::WADE_MAX_DEPTH_M`] under the surface. A
    /// character already in deep water may move (to get out). One that swims (`swim`, its
    /// block on) is never refused: the surface takes its weight, as the ground takes a step,
    /// and it floats up to the level its body hangs at in that tick. Nor is a body the water
    /// holds (`held`: it floats where it is, a body that is down in deep water): it has no
    /// feet on the ground the water could be too deep for.
    fn deep_water(&self, from: [f64; 3], to: [f64; 3], swim: Option<&Swim>, held: bool) -> bool {
        if self.no_water() || swim.is_some() || held {
            return false;
        }
        let [x0, y0, z0] = from;
        let [x, y, z] = to;
        if refused(self.water_depth(x0, z0, y0)) {
            return false;
        }
        let ground = self.ground(x, z, y0.max(y) + STEP_HEIGHT_M);
        refused(self.water_depth(x, z, ground))
    }

    /// How far a character whose circle is at `p`, its feet at `feet` and its body `now`
    /// tall may rise on its way to `wanted` tall: the upright share the lowest ceiling its
    /// head would come under allows, `None` when nothing is in the way.
    pub(crate) fn room(
        &self,
        p: [f64; 2],
        feet: f64,
        character: &Character,
        now: f64,
        wanted: f64,
    ) -> Option<f64> {
        let mut ceiling: Option<f64> = None;
        for solid in self.around(p[0], p[1], character.radius_m) {
            self.tests.set(self.tests.get().saturating_add(1));
            if let Some(bottom) = solid.ceiling(p, character.radius_m, feet, now, wanted) {
                ceiling = Some(ceiling.map_or(bottom, |c| c.min(bottom)));
            }
        }
        ceiling.map(|bottom| ((bottom - feet) / character.height_m).clamp(0.0, 1.0))
    }

    /// The solids within `reach` of (`x`, `z`) that belong to the entities the index finds
    /// there, each with its entity: what [`Surroundings::around`] gives, with the owner.
    fn around_owned(&self, x: f64, z: f64, reach: f64) -> Vec<(EntityId, &Solid)> {
        self.solids.owned_by(&self.index.near([x, z], reach))
    }

    /// Whether the eye of the character whose body is [`Head`], in the posture `posture`,
    /// keeps [`EYE_CLEARANCE_M`] from what is solid: every solid around the head
    /// ([`Solid::head_blocked`]) that is not a ceiling the collider already governs (over the
    /// body and within its circle: [`Solid::over`]; the head stops under it within a
    /// centimetre, the eye below that), and the ground under the eye (a bank, a roof's slope).
    fn eye_clear(&self, head: &Head<'_>, posture: &Posture) -> bool {
        let eye = posture.eye(
            [head.p[0], head.feet, head.p[1]],
            head.yaw_deg,
            head.character,
        );
        if !eye.iter().all(|v| v.is_finite()) {
            return false;
        }
        let at = [eye[0], eye[2]];
        let around = self.around(at[0], at[1], EYE_CLEARANCE_M);
        self.count(around.len());
        if around.iter().any(|solid| {
            !solid.over(head.p, head.character.radius_m, head.head_y)
                && solid.head_blocked(at, eye[1], EYE_CLEARANCE_M)
        }) {
            return false;
        }
        // The ground under the eye: on a slope or on a roof the head must not go into it.
        self.terrain(at[0], at[1])
            .is_none_or(|ground| ground <= eye[1] - EYE_CLEARANCE_M)
    }

    /// Whether the eye of the character whose body is [`Head`] goes clear from the posture
    /// `from` straight to the posture `to`: at quarters of the way and at `to`.
    fn eye_clear_along(&self, head: &Head<'_>, from: &Posture, to: &Posture) -> bool {
        (1..=PATH_SAMPLES).all(|k| {
            let posture = Posture::between(from, to, k as f64 / PATH_SAMPLES as f64);
            posture == *from || self.eye_clear(head, &posture)
        })
    }

    /// Whether nothing solid is anywhere near the way the eye of the character whose body is
    /// [`Head`] goes from the posture `now` to the posture `target` (the whole of what is
    /// asked for): no solid around the box spanned by the two eyes, grown by the clearance,
    /// and the ground below both and the middle. Then the way needs no look.
    fn nothing_near_the_eye(&self, head: &Head<'_>, now: &Posture, target: &Posture) -> bool {
        let eye = |posture: &Posture| {
            posture.eye(
                [head.p[0], head.feet, head.p[1]],
                head.yaw_deg,
                head.character,
            )
        };
        let eyes = [eye(now), eye(target)];
        if eyes.iter().flatten().any(|v| !v.is_finite()) {
            return false;
        }
        let (cx, cz) = (
            0.5 * (eyes[0][0] + eyes[1][0]),
            0.5 * (eyes[0][2] + eyes[1][2]),
        );
        let reach = 0.5
            * (eyes[0][0] - eyes[1][0])
                .abs()
                .max(0.5 * (eyes[0][2] - eyes[1][2]).abs())
            + EYE_CLEARANCE_M;
        let middle = eye(&Posture::between(now, target, 0.5));
        let ground_low = |at: [f64; 3]| {
            self.terrain(at[0], at[2])
                .is_none_or(|ground| ground <= at[1] - EYE_CLEARANCE_M)
        };
        self.around(cx, cz, reach).is_empty()
            && ground_low(eyes[0])
            && ground_low(eyes[1])
            && ground_low(middle)
    }

    /// Whether a posture `at` can go on to the whole of what is asked for (the body `target`
    /// upright and `target_lean`ed, the head where `head_posture` looks) without the eye of
    /// the character whose body is [`Head`] entering what is solid: straight on, or with the
    /// rise or the lie-down first and the lean after, or the other way round
    /// ([`Surroundings::eye_clear_along`]).
    fn eye_can_go_on(
        &self,
        head: &Head<'_>,
        at: &Posture,
        target_upright: f64,
        target_lean: f64,
        head_posture: &Posture,
    ) -> bool {
        let whole = Posture {
            upright: target_upright,
            lean: target_lean,
            head_yaw_deg: head_posture.head_yaw_deg,
            head_pitch_deg: head_posture.head_pitch_deg,
            laid: None,
        };
        let risen = Posture {
            lean: at.lean,
            ..whole
        };
        let leant = Posture {
            upright: at.upright,
            ..whole
        };
        let way = |from: &Posture, to: &Posture| from == to || self.eye_clear_along(head, from, to);
        (way(at, &risen) && way(&risen, &whole)) || (way(at, &leant) && way(&leant, &whole))
    }

    /// The posture a character whose body is [`Head`] takes this tick when its head must keep
    /// out of what is solid.
    ///
    /// The posture it asks for (`wanted`, one tick's step towards the body `target_upright`
    /// and `target_lean`) is taken when its eye is clear there and can go on from there to
    /// the whole of what is asked for; when nothing is near the eye's way that is one look.
    /// An eye already in a solid may move (it may still get out). Otherwise the step is taken
    /// apart into how upright the body is and the lean with the head (which move nothing
    /// else), and the first of these is taken that is clear and can go on: the whole step,
    /// the lean alone, the rise alone, then shares of them (eighths, largest first: a lean
    /// stops short of a wall and settles there). So a body asked to crouch and to lean under
    /// a shelf goes on crouching with its lean held, where the lean alone would wedge it
    /// under the shelf; a body asked to lie down facing a wall too near goes down only as
    /// far as its head has room. When nothing can go on, the lean is taken a step back
    /// towards upright if from there it can, and failing that the largest clear step is taken
    /// as it is. A posture that does not move, or that is the default, is not looked at: the
    /// eye of a character standing tall over the centre of its circle is its radius from
    /// anything its body spans. The near plane of a picture through its eyes never cuts into
    /// what is solid.
    fn head_stopped(
        &self,
        head: &Head<'_>,
        now: Posture,
        wanted: Posture,
        target_upright: f64,
        target_lean: f64,
    ) -> Posture {
        if wanted == now || wanted.is_default() {
            return wanted;
        }
        let clear = |posture: &Posture| self.eye_clear(head, posture);
        if !clear(&now) {
            return wanted;
        }
        let whole = Posture {
            upright: target_upright,
            lean: target_lean,
            head_yaw_deg: wanted.head_yaw_deg,
            head_pitch_deg: wanted.head_pitch_deg,
            laid: None,
        };
        if self.nothing_near_the_eye(head, &now, &whole) {
            return wanted;
        }
        let can_go_on = |posture: &Posture| {
            self.eye_can_go_on(head, posture, target_upright, target_lean, &wanted)
        };
        // This tick's step in its two halves: the lean and the head, and how upright the body
        // is.
        let rest = Posture {
            upright: now.upright,
            ..wanted
        };
        let rise = Posture {
            upright: wanted.upright,
            ..now
        };
        let sides = [rest, rise];
        let forward = std::iter::once((wanted, 1.0))
            .chain(sides.iter().map(|side| (*side, 1.0)))
            .chain(HEAD_STOP_SHARES.into_iter().flat_map(|share| {
                sides
                    .iter()
                    .map(move |side| (*side, share))
                    .chain(std::iter::once((wanted, share)))
            }))
            .map(|(side, share)| Posture::between(&now, &side, share))
            .filter(|candidate| *candidate != now)
            .collect::<Vec<Posture>>();
        for candidate in &forward {
            if clear(candidate) && can_go_on(candidate) {
                return *candidate;
            }
        }
        // Nothing goes on from here: back the lean off towards upright (with this tick's
        // rise, where that is clear too), as little as lets the way go on.
        let lean_step = stance::LEAN_RATE_PER_S * DT;
        for share in HEAD_STOP_SHARES {
            let backed = Posture {
                lean: stance::move_towards(now.lean, 0.0, lean_step * (1.0 - share)),
                ..rise
            };
            if backed != now && clear(&backed) && can_go_on(&backed) {
                return backed;
            }
        }
        // No way forward or back that goes on: the largest clear step, as far as it goes.
        for candidate in &forward {
            if clear(candidate) {
                return *candidate;
            }
        }
        now
    }

    /// Whether the standing circle of `character` with its feet at `feet` is free all the way
    /// along the line from `from` (x, z) along the unit `dir`, from `from_s` to `to_s` metres:
    /// nothing pushes it at steps of [`vault::LAND_STEP_M`] in between, nor at the end.
    fn clear_along(
        &self,
        from: [f64; 2],
        dir: [f64; 2],
        from_s: f64,
        to_s: f64,
        feet: f64,
        character: &Character,
    ) -> bool {
        let standing = Posture::default();
        let free = |s: f64| {
            let p = [from[0] + dir[0] * s, from[1] + dir[1] * s];
            p.iter().all(|v| v.is_finite()) && self.push_out(p, feet, character, &standing) == p
        };
        let mut s = from_s + vault::LAND_STEP_M;
        while s < to_s - 1e-9 {
            if !free(s) {
                return false;
            }
            s += vault::LAND_STEP_M;
        }
        free(to_s)
    }

    /// The vault a press of `vault` starts for a character standing on the ground at `state`
    /// and facing `yaw_deg` (`vault` docs), with the entity the obstacle it found is on.
    ///
    /// The obstacle is the nearest solid whose footprint, grown by the character's circle,
    /// the facing enters within [`vault::REACH_M`], whose top is more than a step above the
    /// feet and whose body the standing character spans. Nothing else may stand in the way up
    /// to it (a higher wall, a tipped box: the standing circle must walk the approach freely),
    /// and its top may be at most [`vault::MAX_HEIGHT_M`]: a higher wall is refused. **Over**
    /// it when the body a vault lifts fits whole, with room above it, over the obstacle's
    /// middle, the way on from its far side is free at its top, and the nearest place within
    /// [`vault::ROOM_BEYOND_M`] beyond it is free to stand on (ground level with it or
    /// lower, no cliff); else **onto** it when its top can be walked, the way across it is
    /// free and the character fits whole on it. `None` when there is no such obstacle or
    /// nowhere to land.
    pub(crate) fn find_vault(
        &self,
        state: &State,
        character: &Character,
        yaw_deg: f64,
    ) -> Option<(EntityId, Vault)> {
        let [x0, y0, z0] = state.position;
        let radius = character.radius_m;
        let facing = yaw_forward(yaw_deg);
        let dir = [facing.x, facing.z];
        if !(dir[0].is_finite() && dir[1].is_finite() && y0.is_finite()) {
            return None;
        }
        let (reach_m, max_height_m) = (character.vault_reach_m(), character.vault_max_height_m());
        let around = self.around_owned(x0, z0, radius + reach_m);
        self.count(around.len());
        // (entry, entity, solid, where the circle meets it, where it leaves it): the nearest
        // entry so far.
        let mut found: Option<(f64, EntityId, &Solid, f64, f64)> = None;
        for (owner, solid) in &around {
            let Some((bottom, top)) = solid.span() else {
                continue;
            };
            let Some((enter, leave)) = solid.along([x0, z0], dir, radius) else {
                continue;
            };
            let near = enter.max(0.0);
            let wall = top > y0 + STEP_HEIGHT_M && bottom < y0 + character.height_m;
            if !wall || near > reach_m {
                continue;
            }
            if found.as_ref().is_none_or(|(best, ..)| near < *best) {
                found = Some((near, *owner, solid, near, leave));
            }
        }
        let (_, owner, solid, d_in, d_out) = found?;
        let top = solid.span().map_or(0.0, |(_, top)| top);
        // A higher wall, and whatever else stands on the approach, refuse.
        if top > y0 + max_height_m || !self.clear_along([x0, z0], dir, 0.0, d_in, y0, character) {
            return None;
        }
        let standing = Posture::default();
        let at = |s: f64| [x0 + dir[0] * s, z0 + dir[1] * s];
        // Whole over its middle: the body a vault lifts (the feet a clearance and a hump over
        // the top) fits there, with room above it.
        let lifted = character.height_m + vault::CLEARANCE_M + vault::HUMP_M;
        let middle = at(0.5 * (d_in + d_out));
        let clears = self.push_out(middle, top, character, &standing) == middle
            && self.room(middle, top, character, lifted, lifted).is_none();
        // Over it: the nearest place beyond the far side, a circle's radius and steps of
        // [`vault::LAND_STEP_M`] on, where the character stands whole, with the way on from
        // the far side free at the obstacle's top.
        let mut over: Option<(f64, f64)> = None;
        if clears {
            let room_beyond_m = character.vault_room_beyond_m();
            let steps = ((room_beyond_m - radius) / vault::LAND_STEP_M).floor();
            for k in 0..=steps.max(0.0) as u32 {
                let s = d_out + radius + f64::from(k) * vault::LAND_STEP_M;
                let p = at(s);
                // The ground beyond, up to the obstacle's top: the vault reaches as high.
                let ground = self.surface(p[0], p[1], y0 + STEP_HEIGHT_M);
                let landable = ground.is_finite()
                    && ground > 0.5 * FALL_FLOOR_M
                    && ground >= y0 - room_beyond_m
                    && ground <= top + 1e-9;
                if landable
                    && self.clear_along([x0, z0], dir, d_out, s, top, character)
                    && self.push_out(p, ground, character, &standing) == p
                    && self
                        .room(p, ground, character, character.height_m, character.height_m)
                        .is_none()
                {
                    over = Some((s, ground));
                    break;
                }
            }
        }
        let (kind, d_end, y1) = match over {
            Some((s, ground)) => (VaultKind::Over, s, ground),
            None => {
                // Onto it: its top walked, the way across it free, a circle's radius and a
                // clearance in from the near side, or the middle of a top narrower than that.
                if !solid.standable() {
                    return None;
                }
                let s = (d_in + radius + vault::CLEARANCE_M).min(0.5 * (d_in + d_out));
                let p = at(s);
                if s <= d_in
                    || !self.clear_along([x0, z0], dir, d_in, s, top, character)
                    || self.push_out(p, top, character, &standing) != p
                    || self
                        .room(p, top, character, character.height_m, character.height_m)
                        .is_some()
                {
                    return None;
                }
                (VaultKind::Onto, s, top)
            }
        };
        let takeoff_end = d_in.min(d_end);
        // The feet fall once the body is past the obstacle, or over the last half of the way
        // across its top.
        let fall_start = match kind {
            VaultKind::Over => d_out,
            VaultKind::Onto => d_end - 0.5 * (d_end - takeoff_end),
        };
        let vault = Vault::new(
            state.position,
            dir,
            [x0 + dir[0] * d_end, y1, z0 + dir[1] * d_end],
            top,
            kind,
            takeoff_end,
            fall_start,
        )?;
        Some((owner, vault))
    }

    /// One tick of a vault in progress ([`Body::vaulting`]): the feet one tick further along
    /// the path, pushed out of whatever stands at the landing when they land; off the ground
    /// until then. The facing is the input's; what the input says about walking, running or
    /// jumping goes for nothing while the body is on its way. The body's velocity is the step
    /// it took. A path that gives nothing finite ends where the body stands.
    fn vaulted(
        &self,
        state: State,
        rotation_y_deg: f64,
        mut body: Body,
        character: &Character,
    ) -> State {
        let [x0, y0, z0] = state.position;
        let Some(mut vault) = body.vaulting else {
            return State {
                position: state.position,
                rotation_y_deg,
                body,
            };
        };
        // The move ends where the body stands: it falls from there.
        let abort = |body: &mut Body| {
            body.vaulting = None;
            body.grounded = false;
            body.velocity = [0.0; 3];
        };
        vault.done = vault.done.saturating_add(1);
        let Some([px, py, pz]) = vault.point_at(vault.done) else {
            abort(&mut body);
            return State {
                position: state.position,
                rotation_y_deg,
                body,
            };
        };
        let (mut x, mut y, mut z) = (px, py, pz);
        if vault.is_done() {
            let q = self.push_out([x, z], y, character, &body.posture);
            (x, z) = (q[0], q[1]);
            body.vaulting = None;
            body.grounded = true;
        } else {
            body.vaulting = Some(vault);
            body.grounded = false;
        }
        let (x, z) = self.clamp_horizontal(x, z);
        if y > MAX_COORDINATE_M {
            y = MAX_COORDINATE_M;
        }
        y = y.max(-MAX_COORDINATE_M);
        let velocity = [(x - x0) / DT, (y - y0) / DT, (z - z0) / DT];
        if !(x.is_finite()
            && y.is_finite()
            && z.is_finite()
            && velocity.iter().all(|v| v.is_finite()))
        {
            abort(&mut body);
            return State {
                position: state.position,
                rotation_y_deg,
                body,
            };
        }
        body.velocity = velocity;
        State {
            position: [x, y, z],
            rotation_y_deg,
            body,
        }
    }

    /// A character that steers this tick among the discs with the right of way over it
    /// ([`crate::avoid`]): its circle at `start` pushed out of theirs, where they are and
    /// where they are about to step, and out of the solids again, up to
    /// [`MAX_PUSH_ITERATIONS`] rounds until nothing moves it. The solids come last, so it is
    /// never left in a wall; a character squeezed between a wall and a crowd may be left
    /// overlapping a disc.
    fn among(
        &self,
        start: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
        discs: &[Disc],
    ) -> [f64; 2] {
        let mut p = start;
        for _ in 0..MAX_PUSH_ITERATIONS {
            let before = p;
            for d in discs {
                p = match d.lying {
                    // A body that lies: out of its length where it is and where it crawls to.
                    Some(lying) => {
                        let now = out_of_lying(
                            p,
                            character.radius_m,
                            (lying.ax, lying.az),
                            (lying.bx, lying.bz),
                            d.radius,
                        );
                        if (lying.next_ax, lying.next_az) != (lying.ax, lying.az) {
                            out_of_lying(
                                now,
                                character.radius_m,
                                (lying.next_ax, lying.next_az),
                                (lying.next_bx, lying.next_bz),
                                d.radius,
                            )
                        } else {
                            now
                        }
                    }
                    None => out_of_disc(p, character.radius_m, d.x, d.z, d.radius),
                };
                if d.lying.is_none() && (d.next_x, d.next_z) != (d.x, d.z) {
                    p = out_of_disc(p, character.radius_m, d.next_x, d.next_z, d.radius);
                }
            }
            // Nothing overlaps: the solids pushed already, in `step`.
            if p == before {
                break;
            }
            p = self.push_out(p, feet, character, posture);
            if p == before {
                break;
            }
        }
        p
    }

    /// Identify the body directly supporting the feet before it moves.
    pub(crate) fn riding(&self, position: [f64; 3], radius: f64) -> Option<EntityId> {
        let [x, y, z] = position;
        self.index.near([x, z], radius).into_iter().find(|&id| {
            self.solids.moving(id).any(|solid| {
                solid
                    .support_top(x, z)
                    .is_some_and(|top| (top - y).abs() <= 1e-8)
                    || solid.is_ledge([x, z], radius, y)
            })
        })
    }

    /// The new position after a body has moved. Resolve a new overlap and recheck
    /// the support at the carried position, without running a second movement tick.
    ///
    /// A circle resting on a body is no overlap ([`Solid::body_overlap`], 2026-12-30): it is
    /// left where it is. A body that moved into the character by more than the rounding of a
    /// push makes room as ever: by the push off that body where that place is clear of every
    /// solid, else by the nearest side of the body's box that is. Until the resting rule a
    /// character at a car's nose was read as moved into, its own correction left it where it
    /// was, and the way out by the box's sides carried it 0.8 m to the car's side in a tick.
    /// Clear of every solid is asked of each solid around the place
    /// ([`Surroundings::clear_of_every_solid`]), not of a push pass over them all: where two
    /// solids leave the circle no room a pass alternates between them and ends on the last
    /// one's push, a place in the other, which until 2026-12-30 counted as clear (a cube
    /// sliding into a character with a wall behind it pushed it into the wall).
    ///
    /// A body that is down (`down`) stays where it lies: a moving body that came onto it, a
    /// vehicle's hull or a crate, passes over it and makes room for nothing (2026-12-31,
    /// `docs/design/death.md`, *A body that is down and a vehicle*). Until then the body was
    /// pushed out ahead of a car's hull every tick, and so carried along: 70 m in a game,
    /// its own step pushing it ahead of the hull as well ([`Surroundings::push_out_of_still`]).
    /// What it rides it is carried by, as any body.
    pub(crate) fn after_bodies(
        &self,
        position: [f64; 3],
        carried: [f64; 3],
        character: &Character,
        posture: &Posture,
        riding: Option<EntityId>,
        down: bool,
    ) -> ([f64; 3], bool) {
        let [x, mut y, z] = carried;
        let (x, z) = self.clamp_horizontal(x, z);
        let mut place = [x, z];
        // The highest top of the body's parts within a step of the feet it had.
        let top = riding
            .into_iter()
            .flat_map(|id| self.solids.moving(id))
            .filter_map(|solid| solid.support_top(x, z))
            .filter(|top| (top - y).abs() <= STEP_HEIGHT_M)
            .fold(f64::NEG_INFINITY, f64::max);
        if top.is_finite() {
            y = top;
        }
        if riding.is_some() {
            let clear = self.push_out(place, y, character, posture);
            let (x, z) = self.clamp_horizontal(clear[0], clear[1]);
            place = [x, z];
        }
        let (made, feet, lifted) = if down {
            (place, y, false)
        } else {
            self.out_of_moving_bodies(place, y, character, posture)
        };
        place = made;
        y = feet;
        let [x, z] = place;
        let result = [x, y.clamp(-MAX_COORDINATE_M, MAX_COORDINATE_M), z];
        if result.iter().all(|value| value.is_finite()) {
            let landed = lifted && self.riding(result, character.radius_m).is_some();
            (result, landed)
        } else {
            (position, false)
        }
    }

    /// The pass of [`Surroundings::after_bodies`] over the moving bodies: the circle at
    /// `place`, its feet at `y`, out of any that came onto it, by the push off the body where
    /// that place is clear of every solid, else by the nearest side of the body's box, and
    /// onto a low body where the circle may step up onto it. Where it ends, the height of its
    /// feet, and whether it was lifted.
    fn out_of_moving_bodies(
        &self,
        mut place: [f64; 2],
        mut y: f64,
        character: &Character,
        posture: &Posture,
    ) -> ([f64; 2], f64, bool) {
        let height = posture.collider_height(character);
        let mut lifted = false;
        for _ in 0..MAX_PUSH_ITERATIONS {
            let contact = self
                .index
                .near(place, character.radius_m)
                .into_iter()
                .flat_map(|id| self.solids.moving(id))
                .find_map(|solid| {
                    self.count(1);
                    solid
                        .body_overlap(place, character.radius_m, y, height)
                        .map(|(clear, step)| (solid, clear, step))
                });
            let Some((solid, clear, step)) = contact else {
                break;
            };
            if let Some(top) = step
                && self.push_out(place, top, character, posture) == place
            {
                y = top;
                lifted = true;
            } else {
                let resolve = |point: [f64; 2]| {
                    let [x, z] = self.push_out(point, y, character, posture);
                    let (x, z) = self.clamp_horizontal(x, z);
                    let candidate = [x, z];
                    (self.clear_of_every_solid(candidate, y, character, posture)
                        && solid
                            .body_overlap(candidate, character.radius_m, y, height)
                            .is_none())
                    .then_some(candidate)
                };
                let exit = resolve(clear).or_else(|| {
                    solid
                        .body_exits(place, character.radius_m)
                        .into_iter()
                        .filter_map(resolve)
                        .min_by(|a, b| {
                            let travel = |[x, z]: [f64; 2]| {
                                let (dx, dz) = (x - place[0], z - place[1]);
                                dx * dx + dz * dz
                            };
                            travel(*a).total_cmp(&travel(*b))
                        })
                });
                let Some(exit) = exit else { break };
                place = exit;
            }
        }
        (place, y, lifted)
    }

    /// Whether the circle of a character at `p` (x, z), its feet at `feet`, is out of every
    /// solid around it: no solid would push it further than a body lets it rest
    /// ([`RESTING_ON_A_BODY_M`]). Asked of each solid by itself: [`Surroundings::push_out`]
    /// has no answer where two solids leave the circle no room (it alternates between them
    /// and ends on the last one's push, whatever the order of their ids), so it cannot say.
    /// Counts the solids it asks, once each, as a push pass does.
    fn clear_of_every_solid(
        &self,
        p: [f64; 2],
        feet: f64,
        character: &Character,
        posture: &Posture,
    ) -> bool {
        let around = self.around(p[0], p[1], character.radius_m);
        self.count(around.len());
        let height = posture.collider_height(character);
        around.iter().all(|solid| {
            solid
                .push(p, character.radius_m, feet, height)
                .is_none_or(|q| {
                    let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
                    dx * dx + dz * dz <= RESTING_ON_A_BODY_M * RESTING_ON_A_BODY_M
                })
        })
    }

    /// Advances one character one tick, and says how it landed when it did ([`Stepped`]).
    /// `course` is the way it walks instead of along its input, when it gives way this tick,
    /// and `led` says what moves it besides its input ([`Led`]): a course for a character that
    /// gives way, with `discs` the characters with the right of way over it that it is kept
    /// out of ([`crate::avoid`]); a pull for a body that is down and dragged; nothing for a
    /// character that does neither, which moves exactly as it did before either existed.
    /// `under_by` says why the character is under water
    /// ([`crate::dive::Under`]): a diver's eye was under at the end of the last tick, so below
    /// the level it floats at it goes where its input asks instead of floating up at once; a
    /// body that is down floats in deep water at the surface as a body lying in the water
    /// does, block or none, and rises to there slowly.
    ///
    /// `minds` is a behaviour's own step (`None` for every other): whether a landing would
    /// hurt it. A step that would take it off the ground into one is not taken: it stands
    /// where it would have stood without it, what pushes or carries it aside
    /// ([`Self::a_drop_that_hurts`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &self,
        state: State,
        character: &Character,
        input: Option<&Input>,
        led: Led,
        discs: &[Disc],
        under_by: dive::Under,
        minds: Option<&dyn Fn(Landing) -> bool>,
    ) -> Stepped {
        let dive::Under { diver, down } = under_by;
        let (course, pull) = match led {
            Led::None => (None, None),
            Led::Course(course) => (Some(course), None),
            Led::Pull(pull) => (None, Some(pull)),
        };
        let [x0, y0, z0] = state.position;
        // The `swim` block of the character, on: `None` for every character without one or
        // with it off, which never floats and is refused by deep water as it always was.
        let swim = character.swim.as_ref().filter(|s| s.enabled);
        // How deep its body hangs under the surface where the water is deeper than it wades:
        // the block's `float_depth_m`; and for a body that is down, in deep water, a body
        // lying in the water's depth ([`dive::DROWNED_FLOAT_DEPTH_M`]), block or none: it
        // floats with its chest at the surface, where a standing body's depth kept its head
        // under. The level it floats at, `None` on dry or wadeable ground and in a world
        // without water. A look at the ground only a body in a world with water pays for.
        let float_depth_m = if down {
            Some(dive::DROWNED_FLOAT_DEPTH_M)
        } else {
            swim.map(|s| s.float_depth_m)
        };
        // Beneath the ground ([`Surroundings::beneath`]): in the air under the terrain, near
        // the floor of the world or falling fast. The terrain over such a body is nothing to
        // it, and neither is the water that lies over that terrain: it reads [`Self::ground`]
        // only, and lands on the floor where it fell. A body under water is never beneath.
        // Asked here, once, for where the body is at the start of the tick.
        let beneath = self.beneath(x0, z0, y0, -state.body.velocity[1], state.body.grounded);
        let floating = float_depth_m
            .filter(|_| !self.water.is_empty())
            .filter(|_| !beneath)
            .and_then(|depth| {
                let ground = self.surface(x0, z0, y0 + STEP_HEIGHT_M);
                self.float_level(x0, z0, ground, depth)
            });
        // In deep water, floating or about to land on it: its feet within a step above the
        // level it hangs at. Below that level it is a diver ([`crate::dive`]): the water is
        // ground to it from the bed up to the level, and it goes where its input asks.
        let afloat = floating.is_some_and(|float| y0 <= float + STEP_HEIGHT_M);
        let below = floating.is_some_and(|float| y0 < float);
        // The flow of the water the character is in ([`crate::water`] docs, *Flow*): looked
        // for only where an area flows, and `None` in still water, so a world without a flow
        // takes the very path it did, to the bit.
        let flow = if self.water.has_flow() && !beneath {
            self.water.flow_at(x0, z0).filter(|f| *f != [0.0; 2])
        } else {
            None
        };
        // The posture first: it sets this tick's height, speed and what the character may do.
        // A character without an input (one that is down) keeps the posture it has. The eye
        // the posture puts must stay out of what is solid, from where the body faces this
        // tick.
        let mut body = state.body;
        let yaw = input.map_or(state.rotation_y_deg, |i| i.yaw_deg);
        if let Some(i) = input {
            let wanted = i.stance.upright_at(i.stance_height);
            // A ceiling above the character lets it rise only as far as the head has room.
            let ceiling = if wanted > body.posture.upright {
                self.room(
                    [x0, z0],
                    y0,
                    character,
                    body.posture.collider_height(character),
                    wanted * character.height_m,
                )
            } else {
                None
            };
            // A broken leg is a ceiling of its own: the body stays prone, whatever is asked.
            let room = match (ceiling, body.limbs.rise_ceiling()) {
                (Some(room), Some(leg)) => Some(room.min(leg)),
                (room, leg) => room.or(leg),
            };
            // A vaulting body stands up as it goes, whatever stance it is asked for; so does
            // one in deep water: it cannot crouch or lie down while it swims. Ignored, as for
            // a vault (not refused): the stance it asks for counts again on the shore.
            let over;
            let asked: &Input = if body.vaulting.is_some() || afloat {
                over = Input {
                    stance: Stance::Stand,
                    stance_height: 1.0,
                    ..i.clone()
                };
                &over
            } else {
                i
            };
            // What is asked for, as far as a ceiling allows: where the posture is bound for.
            let target_upright = match room {
                Some(room) if room < wanted => room.max(body.posture.upright),
                _ => wanted,
            };
            let mut next = body.posture;
            next.step(asked, room, DT);
            let head = Head {
                p: [x0, z0],
                feet: y0,
                yaw_deg: yaw,
                head_y: y0 + body.posture.collider_height(character),
                character,
            };
            body.posture = self.head_stopped(
                &head,
                body.posture,
                next,
                target_upright,
                Posture::lean_target(asked),
            );
        }
        let posture = body.posture;
        // Afloat, the character swims: its swimming speed along the way it faces or is
        // steered, whatever it asks about running or its pace; and it jumps not.
        let (rotation_y_deg, (vx, vz), jump) = match (input, pull) {
            // A body that is down takes no input: the pull moves it, and turns it as the pull
            // did ([`crate::drag`]). It jumps not.
            (None, Some(pull)) => (
                if pull.yaw_deg.is_finite() {
                    pull.yaw_deg
                } else {
                    state.rotation_y_deg
                },
                (pull.velocity[0], pull.velocity[1]),
                false,
            ),
            (Some(i), _) => (
                i.yaw_deg,
                match swim.filter(|_| afloat) {
                    Some(swim) => swimming_velocity(i, swim, body.limbs.speed_share(), course),
                    None => wanted_velocity_of(i, character, &posture, &body.limbs, course),
                },
                // A leg with a broken bone jumps not, splinted or not (`Limbs::may_run`).
                i.jump && posture.may_run() && body.limbs.may_run() && !afloat,
            ),
            (None, None) => (state.rotation_y_deg, (0.0, 0.0), false),
        };
        // A vault in progress: the feet follow the path, whatever the input asks of them.
        if body.vaulting.is_some() {
            return Stepped {
                state: self.vaulted(state, rotation_y_deg, body, character),
                landing_mps: None,
                push: None,
                jumped: false,
                wanted: [0.0, 0.0],
            };
        }
        // A climb in progress ([`crate::climb`]): the body goes up the line to the landing,
        // whatever the input asks of it, and stands on its feet when it is over.
        if let Some(mut climb) = body.climbing {
            let over = climb.advance();
            body.velocity = [0.0; 3];
            body.grounded = over;
            body.climbing = (!over).then_some(climb);
            return Stepped {
                state: State {
                    position: climb.position(),
                    rotation_y_deg,
                    body,
                },
                landing_mps: None,
                push: None,
                jumped: false,
                wanted: [0.0, 0.0],
            };
        }
        // The water a wading character stands in slows it; a swimmer's speed is its own.
        let (vx, vz) = if afloat || beneath {
            (vx, vz)
        } else {
            self.wading(x0, z0, y0, vx, vz)
        };
        // What the character set out at this tick ([`Stepped::wanted`]): before the flow of
        // the water carries it along, so that a body that only stands in a stream set out to
        // do nothing. (Not `wanted`: further down that is the place it wants to step to.)
        // A pull is not a walk: a dragged body set out to do nothing, whoever measures the
        // progress of a character that walks ([`crate::held_back`]).
        let set_out = if pull.is_some() { [0.0, 0.0] } else { [vx, vz] };
        // The flow carries it: a swimmer by the whole of it, a wader by a share of it that
        // grows with the depth at its feet. What it asks of its legs is slowed by the water
        // first, as before; the push comes on top of that, and is part of its step: deep water
        // ahead refuses the whole step to a character that does not swim, push included.
        let (mut vx, mut vz) = match flow {
            Some([fx, fz]) => {
                let carried = if afloat {
                    1.0
                } else {
                    wade_flow_share(self.water.depth_at(x0, z0, y0))
                };
                (vx + fx * carried, vz + fz * carried)
            }
            None => (vx, vz),
        };
        let mut grounded = state.body.grounded;
        let mut vy = state.body.velocity[1];
        let mut y = y0;
        let mut landing_mps = None;
        // The jump's tuning (`gamecraft_world::Jump`): a grace after an edge and the gravities
        // of a rise let go and of a fall. The grace is counted only for a character that has
        // one, so every other moves and hashes as it did, to the bit.
        let tuning = character.jump.as_ref();
        let grace = tuning.map_or(0, |jump| jump.coyote_ticks);
        let mut off_ground = if grace > 0 {
            state.body.off_ground_ticks
        } else {
            0
        };
        let button = input.is_some_and(|i| i.jump);

        // Vertical: jump, then gravity with semi-implicit Euler (velocity first). A jump is
        // asked while grounded, or within the grace after the feet left the ground by walking
        // off; a jump spends the grace, so it is never a second one in the air.
        let in_grace = !grounded && grace > 0 && off_ground <= grace;
        let mut jumped = false;
        if (grounded || in_grace) && jump {
            vy = character.jump_speed_mps;
            grounded = false;
            off_ground = grace.saturating_add(1);
            jumped = true;
        }
        if grounded {
            vy = 0.0;
        } else {
            let g = tuning.map_or(GRAVITY_MPS2, |jump| {
                jump.gravity_mps2(vy > 0.0, button, GRAVITY_MPS2)
            });
            vy -= g * DT;
            y = y0 + vy * DT;
        }

        // Horizontal: the wanted step, deep water, the slope limit, the solids, a step up onto
        // what the circle meets when a solid holds the character back, the edge of the world,
        // as ever. Deep water ahead is not refused to a body beneath the ground: the water
        // over the terrain is nothing to it.
        let (mut x, mut z) = self.clamp_horizontal(x0 + vx * DT, z0 + vz * DT);
        if !beneath && self.deep_water([x0, y0, z0], [x, y, z], swim, floating.is_some()) {
            (x, z) = (x0, z0);
        }
        if grounded && self.slope_blocks((x0, z0), (x, z), y, character.max_slope_deg) {
            (x, z) = (x0, z0);
        }
        let wanted = [x, z];
        // A body that is down is pushed out of what stands still only: a vehicle's hull or
        // a crate that came onto it passes over it, and it stays where it lies
        // ([`Surroundings::push_out_of_still`]; the pass after the bodies moved leaves it
        // too, `Surroundings::after_bodies`). A body on its feet is pushed out of everything.
        let mut place = if down {
            self.push_out_of_still(wanted, y, character, &posture)
        } else {
            self.push_out(wanted, y, character, &posture)
        };
        if grounded
            && wanted != [x0, z0]
            && place != wanted
            && let Some(top) = self.step_up(wanted, y, character, &posture)
        {
            y = top;
            place = wanted;
        }
        let push = if grounded && wanted != [x0, z0] && place != wanted && self.solids.has_bodies()
        {
            let height = posture.collider_height(character);
            self.index
                .near(wanted, character.radius_m)
                .into_iter()
                .find(|&id| {
                    self.solids.moving(id).any(|solid| {
                        solid
                            .push(wanted, character.radius_m, y, height)
                            .is_some_and(|out| {
                                (wanted[0] - out[0]) * vx + (wanted[1] - out[1]) * vz > 0.0
                            })
                    })
                })
                .map(|id| (id, [vx, vz]))
        } else {
            None
        };
        // Other characters: only one that steers is moved among them.
        if !discs.is_empty() {
            place = self.among(place, y, character, &posture, discs);
        }
        let (mut x, mut z) = self.clamp_horizontal(place[0], place[1]);
        // A swimmer does not climb a bank: ground more than a step above the level it floats
        // at is a wall to it, as a steep rise is to a walker. It swims on along the bank to
        // where the shore is low enough to get out. (Deep water ahead is not a bank: it floats
        // there, whatever the bed does.) The bank is the surface ahead, however high.
        if afloat
            && (x, z) != (x0, z0)
            && self.surface(x, z, y0 + STEP_HEIGHT_M) > y0 + STEP_HEIGHT_M
            && self
                .deep(x, z, self.surface(x, z, y0 + STEP_HEIGHT_M))
                .is_none()
        {
            x = x0;
            z = z0;
        }

        // Ground: follow it, land on it, or leave it. A lying body's head end is ahead of its
        // feet: the ground under it counts too, less the eye's height over the feet and the
        // clearance the eye keeps, so the head is not buried in a slope (the feet come off
        // their own ground by no more than that). A grounded character is not lowered off the
        // top its circle still rests on into what would push it below. A character beneath
        // the ground ([`Surroundings::beneath`]) reads the ground within reach of it only:
        // what it lands on is the floor of the world, and it is in no water over the terrain.
        let reach_y = y0.max(y) + STEP_HEIGHT_M;
        let read = |px: f64, pz: f64| {
            if beneath {
                self.ground(px, pz, reach_y)
            } else {
                self.surface(px, pz, reach_y)
            }
        };
        let reach = posture.reach(character);
        let ground_at = |x: f64, z: f64| {
            let under = read(x, z);
            let ground = if reach > 0.0 {
                let f = yaw_forward(rotation_y_deg);
                let under_head = read(x + f.x * reach, z + f.z * reach);
                under.max(
                    under_head - posture.eye_height(character) + crate::stance::LYING_CLEARANCE_M,
                )
            } else {
                under
            };
            (under, ground)
        };
        let (mut under, mut ground) = ground_at(x, z);
        // A behaviour's own step off the ground into a landing that hurts is not taken: it
        // stands where it is, and what pushes it or carries it there still does.
        if let Some(hurts) = minds
            && grounded
            && !beneath
            && set_out != [0.0, 0.0]
            && ground < y - STEP_HEIGHT_M
            && self.a_drop_that_hurts(
                [x, z],
                under,
                y,
                [vx, vz],
                tuning.map_or(GRAVITY_MPS2, |jump| {
                    jump.gravity_mps2(false, button, GRAVITY_MPS2)
                }),
                float_depth_m,
                hurts,
            )
        {
            (vx, vz) = (vx - set_out[0], vz - set_out[1]);
            let stays = self.clamp_horizontal(x0 + vx * DT, z0 + vz * DT);
            let stays = self.push_out([stays.0, stays.1], y0, character, &posture);
            (x, z) = self.clamp_horizontal(stays[0], stays[1]);
            y = y0;
            (under, ground) = ground_at(x, z);
        }
        // A swimmer's water is ground to it: where the water is deeper than it wades, it
        // floats at the level its body hangs at, and from this tick on it is swimming. What
        // was ground before the water took over is the bed under a diver (`bed`). A body that
        // is down hangs as a body lying in the water does.
        let mut swimming = false;
        let bed = ground;
        if let Some(depth) = float_depth_m.filter(|_| !beneath)
            && let Some(float) = self.float_level(x, z, under, depth)
            && float > ground
        {
            ground = float;
            swimming = true;
        }
        if grounded {
            if ground < y - STEP_HEIGHT_M {
                grounded = false;
            } else if !(ground < y && self.on_a_ledge([x, z], y, ground, character, &posture)) {
                y = ground;
            }
        } else if y <= ground {
            y = ground;
            if vy <= 0.0 {
                // The landing of a fall: the speed its feet came down with at the end of
                // this tick (`falls`).
                landing_mps = Some(-vy);
                vy = 0.0;
                grounded = true;
            }
        }
        // A diver goes on from where it was: it asks to go down, or it stood below the level
        // it floats at with its eye under water (`diver`), and it still swims, on the ground
        // all along (the water holds it). The water is ground to it from the bed up to that
        // level, and it goes down or up by what its input asks ([`dive::way`]), at the bed and
        // no lower, at the level and no higher. A body that merely finds itself below the
        // level (placed or dropped under water, the water risen under it) floats up to it in
        // the tick, as it always did. A body that is down rises as any body without an input
        // does, at the buoyancy speed and never in one tick: a drowned body does not leap from
        // the bed to the surface.
        if swimming && grounded {
            let way = dive::way(input);
            if way < 0.0 || (below && (diver || down)) {
                let float = ground;
                y = (y0 + way * DT).clamp(bed, float);
                vy = if y == y0 { 0.0 } else { way };
            }
        }

        // The grace's count, after the ground has had its word: 0 on the ground, one more
        // than last tick off it (so the tick the feet leave an edge counts 1).
        if grounded || grace == 0 {
            off_ground = 0;
        } else {
            off_ground = off_ground.saturating_add(1);
        }

        // The document's limits.
        if y > MAX_COORDINATE_M {
            y = MAX_COORDINATE_M;
            vy = vy.min(0.0);
        }
        y = y.max(-MAX_COORDINATE_M);

        let next = State {
            position: [x, y, z],
            rotation_y_deg,
            body: Body {
                velocity: [vx, vy, vz],
                grounded,
                swimming,
                posture,
                limbs: body.limbs,
                vaulting: None,
                climbing: None,
                off_ground_ticks: off_ground,
                seated: None,
            },
        };
        let finite = next.position.iter().all(|v| v.is_finite())
            && next.body.velocity.iter().all(|v| v.is_finite())
            && next.rotation_y_deg.is_finite();
        if finite {
            Stepped {
                state: next,
                landing_mps,
                push,
                jumped,
                wanted: set_out,
            }
        } else {
            // Never write a non-finite number: stay, at rest.
            Stepped {
                state: State {
                    body: Body::default(),
                    ..state
                },
                landing_mps: None,
                push: None,
                jumped: false,
                wanted: [0.0, 0.0],
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swimmer_moves_at_its_speed_whatever_it_asks_about_running_or_its_pace() {
        let swim = Swim {
            speed_mps: 1.0,
            ..Swim::on()
        };
        let ask = |run: bool, pace: f64, yaw_deg: f64| {
            let input = Input {
                forward: 1.0,
                run,
                pace,
                yaw_deg,
                ..Input::default()
            };
            swimming_velocity(&input, &swim, 1.0, None)
        };
        // North, at 1 m/s: run and pace change nothing.
        let (vx, vz) = ask(true, pace::SLOWEST, 0.0);
        assert!((vx - 0.0).abs() < 1e-12 && (vz + 1.0).abs() < 1e-12);
        // East.
        let (vx, vz) = ask(false, pace::DEFAULT, 270.0);
        assert!((vx - 1.0).abs() < 1e-12 && vz.abs() < 1e-12);
        // Diagonal input is on the unit disc, so still 1 m/s.
        let input = Input {
            forward: 1.0,
            right: 1.0,
            ..Input::default()
        };
        let (vx, vz) = swimming_velocity(&input, &swim, 1.0, None);
        assert!(((vx * vx + vz * vz).sqrt() - 1.0).abs() < 1e-12);
        // Legs at half speed: half; a share that is not a number is a sound pair of legs.
        let half = swimming_velocity(&input, &swim, 0.5, None);
        assert!((half.0 - 0.5 * vx).abs() < 1e-12);
        let same = swimming_velocity(&input, &swim, f64::NAN, None);
        assert_eq!(same, (vx, vz));
        // A steered character follows its course at the same speed.
        let (vx, vz) = swimming_velocity(&input, &swim, 1.0, Some((1.0, 0.0)));
        assert!((vx - 1.0).abs() < 1e-12 && vz.abs() < 1e-12);
        // A course that is not a number is not a course: the input's way.
        let (vx2, vz2) = swimming_velocity(&input, &swim, 1.0, Some((f64::NAN, 0.0)));
        let straight = swimming_velocity(&input, &swim, 1.0, None);
        assert_eq!((vx2, vz2), straight);
        // A speed that is not finite (which cannot be stored, but a body is safe) is at rest.
        let bad = Swim {
            speed_mps: f64::NAN,
            ..Swim::on()
        };
        assert_eq!(swimming_velocity(&input, &bad, 1.0, None), (0.0, 0.0));
        // Nothing asked, nothing moved.
        assert_eq!(
            swimming_velocity(&Input::default(), &swim, 1.0, None),
            (0.0, 0.0)
        );
    }

    #[test]
    fn clamp_to_disc_keeps_short_and_scales_long() {
        assert_eq!(clamp_to_disc(0.5, -0.5), (0.5, -0.5));
        assert_eq!(clamp_to_disc(3.0, 4.0), (0.6, 0.8));
        assert_eq!(clamp_to_disc(1.0, 0.0), (1.0, 0.0));
    }

    #[test]
    fn right_is_the_facing_turned_clockwise() {
        let c = Character::default();
        let input = Input {
            right: 1.0,
            ..Input::default()
        };
        let (vx, vz) = wanted_velocity(&input, &c, &Posture::default(), 1.0, None);
        assert_eq!(
            (vx, vz.abs()),
            (c.walk_speed_mps, 0.0),
            "facing north, right is east"
        );
    }

    #[test]
    fn huge_speeds_stay_finite() {
        let c = Character {
            walk_speed_mps: f64::MAX,
            ..Character::default()
        };
        let input = Input {
            forward: 1.0,
            right: 1.0,
            yaw_deg: 45.0,
            ..Input::default()
        };
        let (vx, vz) = wanted_velocity(&input, &c, &Posture::default(), 1.0, None);
        assert!(vx.is_finite() && vz.is_finite());
    }

    #[test]
    fn only_a_standing_character_runs_or_jumps() {
        let c = Character::default();
        let input = Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        };
        let standing = Posture::default();
        let lying = Posture {
            upright: 0.2,
            ..Posture::default()
        };
        let speed = |p: &Posture, legs: f64| {
            let (vx, vz) = wanted_velocity(&input, &c, p, legs, None);
            (vx * vx + vz * vz).sqrt()
        };
        assert_eq!(speed(&standing, 1.0), c.run_speed_mps);
        // Prone at its top notch: a quarter of the walk, run or not.
        assert!((speed(&lying, 1.0) - 0.25 * c.walk_speed_mps).abs() < 1e-12);
        // Legs that give a quarter: a quarter of the speed; the share is clamped, and a share
        // that is not a number is a sound pair of legs.
        assert!((speed(&standing, 0.25) - 0.25 * c.run_speed_mps).abs() < 1e-12);
        assert!((speed(&lying, 0.5) - 0.125 * c.walk_speed_mps).abs() < 1e-12);
        assert_eq!(speed(&standing, f64::NAN), c.run_speed_mps);
        assert_eq!(speed(&standing, 7.0), c.run_speed_mps);
    }

    #[test]
    fn the_pace_scales_the_walk_and_run_ignores_it() {
        let c = Character::default();
        let walking = Input {
            forward: 1.0,
            ..Input::default()
        };
        let velocity = |input: &Input, p: &Posture| wanted_velocity(input, &c, p, 1.0, None);
        let speed = |input: &Input, p: &Posture| {
            let (vx, vz) = velocity(input, p);
            (vx * vx + vz * vz).sqrt()
        };
        let standing = Posture::default();
        let lying = Posture {
            upright: 0.2,
            ..Posture::default()
        };
        // The default pace is the walk of before, exactly.
        assert_eq!(velocity(&walking, &standing), (0.0, -c.walk_speed_mps));
        for pace in [0.5, 0.25, 0.75] {
            let input = Input {
                pace,
                ..walking.clone()
            };
            assert_eq!(velocity(&input, &standing), (0.0, -c.walk_speed_mps * pace));
            assert!(
                (speed(&input, &lying) - 0.25 * c.walk_speed_mps * pace).abs() < 1e-12,
                "prone at {pace}"
            );
        }
        // Running is the run, whatever the pace; a pace that is not a number or out of the
        // ladder is the whole walk or its ends, as the stored pace always is.
        let slow_run = Input {
            run: true,
            pace: 0.25,
            ..walking.clone()
        };
        assert_eq!(velocity(&slow_run, &standing), (0.0, -c.run_speed_mps));
        for (pace, share) in [(f64::NAN, 1.0), (7.0, 1.0), (-1.0, 0.25)] {
            let input = Input {
                pace,
                ..walking.clone()
            };
            assert_eq!(
                velocity(&input, &standing),
                (0.0, -c.walk_speed_mps * share)
            );
        }
    }
}
