//! What keeps the held weapon of a first-person view out of what is in front of the eye
//! (`docs/design/held-weapon.md`, *Out of the walls and off the ground*): a solid its muzzle
//! would go into, and the ground it would sink into when the body lies on it.
//!
//! Each frame the window casts a ray from the eye along the weapon's axis against the solids
//! the simulation knows ([`solid_cast`]; read from the window; nothing here is in any state
//! hash) and asks [`ahead_of`] what lies ahead ([`Ahead`]): where the weapon has to go for its
//! muzzle to stay
//! [`CLEARANCE_M`] in front of the first solid, and whether a solid is there at all. The
//! weapon is drawn back towards the eye by [`BACK_SHARE`] of the way in, never closer than
//! [`MIN_REACH_M`], and what is left is raised, the weapon turning about its own origin so
//! that the muzzle comes up. [`Obstruction`] moves the weapon there smoothly, faster into a
//! solid than out of it, and [`lift`] keeps the muzzle over the ground under it. A solid still
//! counts while it is less than [`HYSTERESIS_M`] beyond the muzzle's clearance
//! ([`Ahead::is_met`]), so that the aim does not flap at an edge.
//! [`crate::held::root_frame`] draws the weapon with the result. A shot is unchanged: it
//! leaves from the simulation's bore, wherever the weapon is drawn.
//!
//! A picture (`view.render`) is one frame: [`settled`] is where the window's weapon comes to
//! rest, by the same ray and the same rule, with no time in it.
//!
//! All of this is for the picture only. The one thing the simulation hears is the window's
//! input: while a solid is there the window does not hold `aiming` (the view leaves the
//! sights), as a player at a wall would not.

use crate::held::{Carried, Held, root_frame, view_frame};
use gamecraft_math::{DVec3, rad_to_deg};
use gamecraft_sim::{SpatialIndex, collisions_pass_over, ray};
use gamecraft_world::held::Hold;
use gamecraft_world::layers::LayerTable;
use gamecraft_world::{EntityId, HeightField, World};

/// How far the muzzle stays in front of the solid it was going into, metres.
pub const CLEARANCE_M: f64 = 0.05;
/// How far beyond that the solid must recede before it no longer counts: a hysteresis, so
/// that neither the weapon nor the aim flaps when the muzzle rests against an edge, metres.
pub const HYSTERESIS_M: f64 = 0.05;
/// The share of the way in that is drawn back towards the eye; the rest is raised.
pub const BACK_SHARE: f64 = 0.5;
/// The closest the muzzle comes to the eye, metres: past it the weapon only turns up.
pub const MIN_REACH_M: f64 = 0.3;
/// The most the muzzle is raised, degrees. Closer to a solid than this clears, the muzzle
/// may still touch it.
pub const MAX_RAISE_DEG: f64 = 80.0;
/// How fast the weapon comes out of a solid it meets: the time constant of the move, seconds.
pub const OBSTRUCT_IN_S: f64 = 0.05;
/// How fast the weapon goes back where it was held once the solid is out of reach: seconds.
pub const OBSTRUCT_OUT_S: f64 = 0.15;
/// A jump of the clock longer than this (a restart, a pause) moves nothing: the weapon is
/// where it has to be at once. Seconds.
pub const OBSTRUCT_MAX_STEP_S: f64 = 0.25;
/// How far the muzzle stays over the ground under it, metres.
pub const GROUND_CLEARANCE_M: f64 = 0.02;

/// What keeps the held weapon clear of what is in front of the eye, this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstruct {
    /// How far the weapon is drawn back towards the eye along the view's forward, metres.
    pub back_m: f64,
    /// How far it is turned up about its own origin, its muzzle raised: degrees.
    pub raise_deg: f64,
    /// How far it is lifted off the ground under its muzzle, metres straight up in the world.
    pub lift_m: f64,
}

impl Obstruct {
    /// The weapon where it is held.
    pub const NONE: Obstruct = Obstruct {
        back_m: 0.0,
        raise_deg: 0.0,
        lift_m: 0.0,
    };

    /// Whether the weapon is where it is held.
    pub fn is_none(&self) -> bool {
        *self == Obstruct::NONE
    }

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.back_m.is_finite() && self.raise_deg.is_finite() && self.lift_m.is_finite()
    }
}

/// What lies ahead of the held weapon, along its axis from the eye: the first solid, and
/// where the weapon has to go for its muzzle to stay [`CLEARANCE_M`] in front of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ahead {
    /// How far the muzzle would go past its clearance into the first solid, metres: negative
    /// while it stays clear, negative infinity with no solid within reach.
    pub into_m: f64,
    /// Where the weapon has to go: drawn back towards the eye and turned up about its origin.
    pub target: Obstruct,
}

impl Ahead {
    /// Nothing within reach.
    pub const OPEN: Ahead = Ahead {
        into_m: f64::NEG_INFINITY,
        target: Obstruct::NONE,
    };

    /// Whether a solid is there for a weapon already kept out of one: until the solid has
    /// receded `hysteresis_m` beyond the muzzle's clearance; a solid exactly at the muzzle's
    /// clearance is still met. The window passes [`HYSTERESIS_M`] while the weapon is kept
    /// out and 0 before, so that the aim is not taken and given back when the muzzle rests
    /// against an edge.
    pub fn is_met(&self, hysteresis_m: f64) -> bool {
        self.into_m.is_finite() && self.into_m + hysteresis_m.max(0.0) >= 0.0
    }
}

/// What lies ahead of a weapon whose muzzle, before anything moves, is `muzzle` from the eye
/// and whose origin is `origin`, both in the view's frame at the eye as `[forward, up]`, with
/// the first solid along its axis `clear_m` from the eye (`None`: none within reach). The
/// weapon is drawn back by [`BACK_SHARE`] of the way in, never closer to the eye than
/// [`MIN_REACH_M`], and turned up about its origin by what is left, at most
/// [`MAX_RAISE_DEG`]: the muzzle comes up, the hands stay. Nothing in the open and for numbers
/// that are not finite.
pub fn obstructed(muzzle: [f64; 2], origin: [f64; 2], clear_m: Option<f64>) -> Ahead {
    let Some(clear_m) = clear_m.filter(|c| c.is_finite()) else {
        return Ahead::OPEN;
    };
    if !muzzle.iter().chain(&origin).all(|v| v.is_finite()) || muzzle[0] <= 0.0 {
        return Ahead::OPEN;
    }
    let into = muzzle[0] + CLEARANCE_M - clear_m;
    if into <= 0.0 {
        return Ahead {
            into_m: into,
            target: Obstruct::NONE,
        };
    }
    let back_m = (into * BACK_SHARE).min((muzzle[0] - MIN_REACH_M).max(0.0));
    // The muzzle, from the origin: a slant of `slant`, `phi` over the forward. Drawn back, the
    // origin is `back_m` nearer the eye; turned up by t from there, the muzzle's forward is
    // the origin's plus `slant cos(t + phi)`: the raise is what brings it within its
    // clearance of the solid, and nothing while the slant already is.
    let (fr, up) = (muzzle[0] - origin[0], muzzle[1] - origin[1]);
    let slant = fr.hypot(up);
    let clear_of = clear_m - CLEARANCE_M - (origin[0] - back_m);
    let raise_deg = if slant > clear_of && slant > 0.0 {
        (rad_to_deg((clear_of / slant).clamp(-1.0, 1.0).acos() - up.atan2(fr)))
            .clamp(0.0, MAX_RAISE_DEG)
    } else {
        0.0
    };
    Ahead {
        into_m: into,
        target: Obstruct {
            back_m,
            raise_deg,
            lift_m: 0.0,
        },
    }
}

/// The held weapon's obstruction as it moves: where it is kept now, on its way to where the
/// solids in front of the eye make it go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstruction {
    now: Obstruct,
    last_s: Option<f64>,
}

impl Obstruction {
    /// Nothing in front of the eye.
    pub const OPEN: Obstruction = Obstruction {
        now: Obstruct::NONE,
        last_s: None,
    };

    /// Where the weapon is kept now.
    pub fn now(&self) -> Obstruct {
        self.now
    }

    /// Brings the weapon towards `target` at `now_s` (seconds, a clock that only goes
    /// forward): the back and the raise follow with the time constant [`OBSTRUCT_IN_S`] when
    /// more is in the way, [`OBSTRUCT_OUT_S`] when the way is clear again; the lift off the
    /// ground is taken as it is. A clock seen for the first time and the same moment again
    /// move nothing; a clock that jumps or goes back puts the weapon where it has to be at
    /// once. Where the weapon is kept now.
    pub fn follow(&mut self, target: Obstruct, now_s: f64) -> Obstruct {
        let target = if target.is_finite() {
            target
        } else {
            Obstruct::NONE
        };
        if !now_s.is_finite() {
            return self.now;
        }
        let dt = self.last_s.map_or(0.0, |last| now_s - last);
        self.last_s = Some(now_s);
        if dt < 0.0 || dt > OBSTRUCT_MAX_STEP_S {
            self.now = target;
            return target;
        }
        let mut now = self.now;
        let follow = |now: f64, target: f64| {
            let settle = if target.abs() > now.abs() {
                OBSTRUCT_IN_S
            } else {
                OBSTRUCT_OUT_S
            };
            now + (target - now) * (1.0 - (-dt / settle).exp())
        };
        now.back_m = follow(now.back_m, target.back_m);
        now.raise_deg = follow(now.raise_deg, target.raise_deg);
        now.lift_m = target.lift_m;
        self.now = now;
        now
    }

    /// Back to nothing in the way (the view changed, the player another one).
    pub fn reset(&mut self) {
        *self = Obstruction::OPEN;
    }
}

/// What lies ahead of the weapon held as `base` (with nothing of this in it yet) in front of
/// `eye` looking along `forward`: its frame is worked out as [`root_frame`] draws it, the
/// muzzle (`muzzle_m` in the weapon's own axes) is where it would go, and `cast` says how far
/// the first solid is from the eye along the weapon's axis, asked as far as the muzzle and
/// its clearance and hysteresis (`None`: nothing). [`Ahead::OPEN`] without a muzzle, and for
/// an eye or a look that places nothing.
pub fn target(
    eye: DVec3,
    forward: DVec3,
    base: &Held,
    hold: &Hold,
    muzzle_m: Option<[f64; 3]>,
    cast: &dyn Fn(DVec3, DVec3, f64) -> Option<f64>,
) -> Ahead {
    let Some(muzzle_m) = muzzle_m.filter(|m| m.iter().all(|v| v.is_finite())) else {
        return Ahead::OPEN;
    };
    let free = Held {
        obstruct: Obstruct::NONE,
        ..*base
    };
    let Some(view) = view_frame(eye, forward, base.lag_deg) else {
        return Ahead::OPEN;
    };
    let Some(root) = root_frame(eye, forward, free, hold) else {
        return Ahead::OPEN;
    };
    let inverse = view.inverse();
    let muzzle = inverse.transform_point3(root.transform_point3(DVec3::from_array(muzzle_m)));
    let origin = inverse.transform_point3(root.w_axis.truncate());
    let Some(axis) = (-root.z_axis.truncate()).try_normalize() else {
        return Ahead::OPEN;
    };
    let clear = cast(eye, axis, -muzzle.z + CLEARANCE_M + HYSTERESIS_M);
    obstructed([-muzzle.z, muzzle.y], [-origin.z, origin.y], clear)
}

/// A ray cast in a running world as the engine's queries cast one: from a point along a
/// direction, up to a reach in metres, to the first of the terrain, a road's surface, a solid's
/// shape and a solid model's collider boxes ([`ray::cast_in`]), saying how far it is. What the
/// collisions of the character `who` pass over ([`collisions_pass_over`], by the collision
/// layers `layers`) is passed over. With the simulation's `index` only what the ray can meet is
/// looked at; without one every entity is, for the same answer.
pub fn solid_cast<'a>(
    world: &'a World,
    heights: Option<&'a HeightField>,
    index: Option<&'a SpatialIndex>,
    layers: &'a LayerTable,
    who: EntityId,
) -> impl Fn(DVec3, DVec3, f64) -> Option<f64> + 'a {
    move |from, along, reach| {
        let direction = ray::normalize(along.to_array())?;
        ray::cast_in(
            world,
            heights,
            index,
            from.to_array(),
            direction,
            reach,
            |id| collisions_pass_over(world, layers, who, id),
        )
        .map(|found| found.hit.distance_m)
    }
}

/// How the weapon `carried` is held, its sight where it was measured.
fn hold_of(carried: &Carried) -> Hold {
    Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    }
}

/// [`target`] for what a character carries: what lies ahead of the weapon `carried`, held as
/// `base`, in front of `eye` looking along `forward`.
pub fn ahead_of(
    eye: DVec3,
    forward: DVec3,
    base: &Held,
    carried: &Carried,
    cast: &dyn Fn(DVec3, DVec3, f64) -> Option<f64>,
) -> Ahead {
    target(
        eye,
        forward,
        base,
        &hold_of(carried),
        carried.muzzle_m,
        cast,
    )
}

/// The weapon `carried`, held as `base`, kept out of what is in front of it by `clear` and then
/// lifted off the ground under its muzzle ([`lift`]).
pub fn kept_clear(
    eye: DVec3,
    forward: DVec3,
    base: Held,
    carried: &Carried,
    mut clear: Obstruct,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Held {
    clear.lift_m = lift(
        eye,
        forward,
        base.clear_of(clear),
        &hold_of(carried),
        carried.muzzle_m,
        ground,
    );
    base.clear_of(clear)
}

/// Where the window's weapon comes to rest in front of `eye` looking along `forward`, held as
/// `base`: drawn back and turned up as far as the solid ahead makes it ([`ahead_of`]), then
/// lifted off the ground ([`kept_clear`]), and how far its muzzle would have gone into the
/// solid ([`Ahead::into_m`]).
///
/// Against a solid the window lets the aim go, so an aimed weapon settles at the hip
/// ([`Held::aim`] 0) when the solid is still met there ([`HYSTERESIS_M`]); a solid only the
/// aimed weapon reaches keeps it aimed, drawn back.
pub fn settled(
    eye: DVec3,
    forward: DVec3,
    base: Held,
    carried: &Carried,
    cast: &dyn Fn(DVec3, DVec3, f64) -> Option<f64>,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> (Held, Ahead) {
    let mut held = base;
    let mut ahead = ahead_of(eye, forward, &held, carried, cast);
    if held.aim > 0.0 && ahead.is_met(0.0) {
        let hip = Held { aim: 0.0, ..base };
        let from_hip = ahead_of(eye, forward, &hip, carried, cast);
        if from_hip.is_met(HYSTERESIS_M) {
            (held, ahead) = (hip, from_hip);
        }
    }
    (
        kept_clear(eye, forward, held, carried, ahead.target, ground),
        ahead,
    )
}

/// How far the weapon held as `held` has to rise straight up for its muzzle to stay
/// [`GROUND_CLEARANCE_M`] over the ground under it: `ground` is the height of the ground at
/// (x, z), `None` where none is known. 0 without a muzzle, without ground, and for a look
/// that places nothing.
pub fn lift(
    eye: DVec3,
    forward: DVec3,
    held: Held,
    hold: &Hold,
    muzzle_m: Option<[f64; 3]>,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> f64 {
    let Some(muzzle_m) = muzzle_m.filter(|m| m.iter().all(|v| v.is_finite())) else {
        return 0.0;
    };
    let held = Held {
        obstruct: Obstruct {
            lift_m: 0.0,
            ..held.obstruct
        },
        ..held
    };
    let Some(root) = root_frame(eye, forward, held, hold) else {
        return 0.0;
    };
    let muzzle = root.transform_point3(DVec3::from_array(muzzle_m));
    let Some(ground) = ground(muzzle.x, muzzle.z).filter(|g| g.is_finite()) else {
        return 0.0;
    };
    (GROUND_CLEARANCE_M - (muzzle.y - ground)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::{DMat4, deg_to_rad, yaw_forward};

    const EYE: DVec3 = DVec3::new(3.0, 1.65, -2.0);
    /// A carbine at the default hip, level: its origin 0.2 m ahead of the eye and 0.2 under
    /// it, its muzzle 0.62 m ahead of the origin and 5 cm over it: 0.82 m ahead of the eye,
    /// 0.15 under it. In the view's frame, `[forward, up]`.
    const MUZZLE: [f64; 2] = [0.82, -0.15];
    const ORIGIN: [f64; 2] = [0.2, -0.2];
    /// The same muzzle in the weapon's own axes.
    const BORE: [f64; 3] = [0.0, 0.05, -0.62];

    fn look(yaw_deg: f64, pitch_deg: f64) -> DVec3 {
        let p = deg_to_rad(pitch_deg);
        yaw_forward(yaw_deg) * p.cos() + DVec3::Y * p.sin()
    }

    /// A point of a frame in the view's frame: `[forward, up]`.
    fn in_view(view: DMat4, point: DVec3) -> [f64; 2] {
        let p = view.inverse().transform_point3(point);
        [-p.z, p.y]
    }

    /// A solid straight down the look at `distance_m` from the eye, as a cast sees it.
    fn wall(distance_m: f64) -> impl Fn(DVec3, DVec3, f64) -> Option<f64> {
        move |_, _, reach: f64| (distance_m <= reach).then_some(distance_m)
    }

    fn nobody(_: DVec3, _: DVec3, _: f64) -> Option<f64> {
        None
    }

    /// Whether two of them are the same to within a rounding of the geometry.
    fn same(a: Obstruct, b: Obstruct) -> bool {
        (a.back_m - b.back_m).abs() < 1e-9
            && (a.raise_deg - b.raise_deg).abs() < 1e-7
            && a.lift_m == b.lift_m
    }

    /// The muzzle's forward after the weapon moved by `moved`: drawn back, then turned up
    /// about its origin.
    fn forward_after(moved: Obstruct) -> f64 {
        let (fr, up) = (MUZZLE[0] - ORIGIN[0], MUZZLE[1] - ORIGIN[1]);
        let t = deg_to_rad(moved.raise_deg);
        ORIGIN[0] - moved.back_m + fr * t.cos() - up * t.sin()
    }

    #[test]
    fn nearer_the_solid_the_weapon_is_pulled_back_then_raised() {
        assert_eq!(obstructed(MUZZLE, ORIGIN, None).target, Obstruct::NONE);
        // Nothing in the open, even with a solid just beyond the muzzle's clearance.
        assert_eq!(
            obstructed(MUZZLE, ORIGIN, Some(0.9)).target,
            Obstruct::NONE,
            "a wall at 0.9 m"
        );
        assert_eq!(
            obstructed(MUZZLE, ORIGIN, Some(MUZZLE[0] + CLEARANCE_M)).target,
            Obstruct::NONE,
            "the muzzle exactly its clearance before the wall"
        );
        // A wall 0.4 m ahead: half the way in is drawn back, the rest is raised, and the
        // muzzle ends exactly its clearance in front of the wall.
        let far = obstructed(MUZZLE, ORIGIN, Some(0.4)).target;
        assert!(
            (far.back_m - 0.5 * (MUZZLE[0] + CLEARANCE_M - 0.4)).abs() < 1e-12,
            "{far:?}"
        );
        assert!(far.raise_deg > 30.0 && far.raise_deg < 60.0, "{far:?}");
        assert!(
            (forward_after(far) - (0.4 - CLEARANCE_M)).abs() < 1e-9,
            "{}",
            forward_after(far)
        );
        // The nearer, the more: never closer to the eye than the stated reach (past it the
        // weapon only turns up), at most the stated most, and always in front of the wall.
        let (mut back, mut raise) = (0.0, 0.0);
        for step in 0..=31 {
            let clear = 0.9 - f64::from(step) * 0.025;
            let moved = obstructed(MUZZLE, ORIGIN, Some(clear)).target;
            assert!(moved.back_m <= MUZZLE[0] - MIN_REACH_M + 1e-12, "{moved:?}");
            assert!(moved.raise_deg <= MAX_RAISE_DEG, "{moved:?}");
            assert!(
                moved.back_m + 1e-12 >= back && moved.raise_deg + 1e-9 >= raise,
                "nearer, more: {moved:?} after back {back}, raise {raise}"
            );
            if !moved.is_none() {
                assert!(
                    forward_after(moved) <= clear - CLEARANCE_M + 1e-9,
                    "{moved:?} at {clear}: {}",
                    forward_after(moved)
                );
            }
            (back, raise) = (moved.back_m, moved.raise_deg);
        }
        // A wall at the face: more of both, the muzzle still its clearance in front of it.
        let close = obstructed(MUZZLE, ORIGIN, Some(0.05)).target;
        assert!(
            (close.back_m - 0.5 * (MUZZLE[0] + CLEARANCE_M - 0.05)).abs() < 1e-12,
            "{close:?}"
        );
        assert!(
            close.raise_deg > far.raise_deg && close.raise_deg < MAX_RAISE_DEG,
            "{close:?}"
        );
        assert!(
            (forward_after(close) - 0.0).abs() < 1e-9,
            "{}",
            forward_after(close)
        );
        // A short weapon (a pistol, 0.4 m to its muzzle) is drawn back only until its muzzle
        // is the stated reach from the eye; past that it only turns up.
        let pistol = ([0.4, -0.1], ORIGIN);
        let snug = obstructed(pistol.0, pistol.1, Some(0.3)).target;
        assert!((snug.back_m - 0.075).abs() < 1e-12, "{snug:?}");
        let near = obstructed(pistol.0, pistol.1, Some(0.15)).target;
        assert!(
            (near.back_m - (0.4 - MIN_REACH_M)).abs() < 1e-12,
            "{near:?}"
        );
        assert!(near.raise_deg > 20.0, "{near:?}");
        // A muzzle hanging under its origin, and a wall in the eye: raised no further than
        // the stated most.
        let hanging = obstructed([0.82, -0.3], ORIGIN, Some(0.0)).target;
        assert_eq!(hanging.raise_deg, MAX_RAISE_DEG, "{hanging:?}");
        // Numbers that are not finite are no solid.
        assert!(obstructed(MUZZLE, ORIGIN, Some(f64::NAN)).target.is_none());
        assert!(
            obstructed([f64::NAN, 0.0], ORIGIN, Some(0.4))
                .target
                .is_none()
        );
        assert!(
            obstructed(MUZZLE, [0.0, f64::INFINITY], Some(0.4))
                .target
                .is_none()
        );
        assert!(obstructed([0.0, 0.0], ORIGIN, Some(0.4)).target.is_none());
    }

    #[test]
    fn a_solid_counts_until_it_recedes_beyond_the_hysteresis() {
        let just_clear = MUZZLE[0] + CLEARANCE_M + 0.02;
        let clear = obstructed(MUZZLE, ORIGIN, Some(just_clear));
        assert!(clear.target.is_none(), "{clear:?}");
        assert!(((clear.into_m) + 0.02).abs() < 1e-12, "{clear:?}");
        // The weapon goes where it was held, but for one kept out of a solid this still
        // counts, until the solid is the hysteresis beyond the muzzle's clearance.
        assert!(clear.is_met(HYSTERESIS_M), "{clear:?}");
        assert!(!clear.is_met(0.02), "{clear:?}");
        // Beyond the hysteresis it is gone; a hair inside it still counts; a hysteresis
        // wider than the gap counts a solid further off.
        let edge = MUZZLE[0] + CLEARANCE_M + HYSTERESIS_M;
        let gone = obstructed(MUZZLE, ORIGIN, Some(edge + 1e-6));
        assert!(!gone.is_met(HYSTERESIS_M), "{gone:?}");
        let hair = obstructed(MUZZLE, ORIGIN, Some(edge - 1e-6));
        assert!(hair.is_met(HYSTERESIS_M), "{hair:?}");
        assert!(gone.is_met(HYSTERESIS_M + 1e-5), "{gone:?}");
        // Nothing in reach: no solid, whatever the hysteresis.
        assert!(!obstructed(MUZZLE, ORIGIN, None).is_met(HYSTERESIS_M));
        assert!(!Ahead::OPEN.is_met(1.0));
        assert_eq!(obstructed(MUZZLE, ORIGIN, Some(f64::NAN)), Ahead::OPEN);
        assert_eq!(obstructed(MUZZLE, ORIGIN, Some(f64::INFINITY)), Ahead::OPEN);
        // Touching: a solid is there, and the weapon has not moved yet.
        let touching = obstructed(MUZZLE, ORIGIN, Some(MUZZLE[0] + CLEARANCE_M));
        assert!(
            touching.is_met(0.0) && touching.target.is_none(),
            "{touching:?}"
        );
    }

    #[test]
    fn the_obstruction_follows_faster_in_than_out_and_snaps_on_a_jump() {
        let mut state = Obstruction::OPEN;
        assert_eq!(state.now(), Obstruct::NONE);
        assert_eq!(state.follow(Obstruct::NONE, 0.0), Obstruct::NONE);
        let wall = Obstruct {
            back_m: 0.2,
            raise_deg: 40.0,
            lift_m: 0.0,
        };
        // A clock seen for the first time moves nothing: no time has passed yet.
        let mut fresh = Obstruction::OPEN;
        assert_eq!(fresh.follow(wall, 7.0), Obstruct::NONE);
        let frame = 1.0 / 60.0;
        let mut t = frame;
        let first_in = state.follow(wall, t);
        let in_share = 1.0 - (-frame / OBSTRUCT_IN_S).exp();
        assert!(
            ((first_in.raise_deg - 40.0 * in_share).abs() < 1e-9)
                && ((first_in.back_m - 0.2 * in_share).abs() < 1e-9),
            "{first_in:?}"
        );
        let mut previous = first_in;
        for _ in 0..60 {
            t += frame;
            let now = state.follow(wall, t);
            assert!(
                now.back_m >= previous.back_m && now.raise_deg >= previous.raise_deg,
                "on its way in: {now:?}"
            );
            previous = now;
        }
        let arrived = state.now();
        assert!(
            (arrived.back_m - 0.2).abs() < 1e-3 && (arrived.raise_deg - 40.0).abs() < 1e-3,
            "{arrived:?}"
        );
        let stayed = state.follow(wall, t);
        assert!(
            (stayed.back_m - 0.2).abs() < 1e-3 && (stayed.raise_deg - 40.0).abs() < 1e-3,
            "it stays where it has to be: {stayed:?}"
        );
        // The same frame out of it covers less than into it.
        t += frame;
        let out = state.follow(Obstruct::NONE, t);
        let out_share = 1.0 - (-frame / OBSTRUCT_OUT_S).exp();
        assert!(
            ((arrived.raise_deg - out.raise_deg) - arrived.raise_deg * out_share).abs() < 1e-9
                && out.raise_deg > arrived.raise_deg * (1.0 - in_share),
            "{out:?} out of {arrived:?}"
        );
        // The lift is taken as it is.
        let lifted = Obstruct {
            lift_m: 0.03,
            ..Obstruct::NONE
        };
        let now = state.follow(lifted, t);
        assert_eq!(
            now,
            Obstruct {
                lift_m: 0.03,
                ..out
            }
        );
        // A jump of the clock: where it has to be at once, in and out.
        t += 5.0;
        assert_eq!(state.follow(wall, t), wall);
        t += 5.0;
        assert_eq!(state.follow(Obstruct::NONE, t), Obstruct::NONE);
        // A clock that goes back is a jump too, and the same moment again moves nothing.
        assert_eq!(state.follow(wall, t - 10.0), wall);
        assert_eq!(state.follow(Obstruct::NONE, t), Obstruct::NONE);
        assert_eq!(state.follow(wall, t), Obstruct::NONE);
        // Numbers that are not finite are nothing in the way, and no time is no move.
        assert_eq!(
            state.follow(
                Obstruct {
                    back_m: f64::NAN,
                    ..wall
                },
                t
            ),
            Obstruct::NONE
        );
        assert_eq!(state.follow(wall, f64::NAN), Obstruct::NONE);
        let again = state.follow(wall, t + frame);
        assert!((again.back_m - 0.2 * in_share).abs() < 1e-9, "{again:?}");
        state.reset();
        assert_eq!(state, Obstruction::OPEN);
    }

    #[test]
    fn the_target_casts_from_the_eye_along_the_weapon() {
        let hold = Hold {
            hip_deg: [0.0; 3],
            sight_m: [0.0, 0.07, 0.0],
            ..Hold::default()
        };
        let forward = look(0.0, 0.0);
        // In the open: nothing.
        assert_eq!(
            target(EYE, forward, &Held::HIP, &hold, Some(BORE), &nobody).target,
            Obstruct::NONE
        );
        // Without a muzzle, or with one that is not finite, nothing is known of the weapon's
        // reach, and nothing is cast.
        let casts = std::cell::Cell::new(0u32);
        let counting = |eye: DVec3, axis: DVec3, reach: f64| {
            casts.set(casts.get() + 1);
            // From the eye, along the level look, as far as the muzzle and its clearances.
            assert!((eye - EYE).length() < 1e-12, "from the eye: {eye}");
            assert!((axis - forward).length() < 1e-9, "along the weapon: {axis}");
            assert!(
                (reach - (MUZZLE[0] + CLEARANCE_M + HYSTERESIS_M)).abs() < 1e-9,
                "{reach}"
            );
            Some(0.4)
        };
        for muzzle in [None, Some([f64::NAN; 3]), Some([0.0, f64::INFINITY, -0.62])] {
            assert_eq!(
                target(EYE, forward, &Held::HIP, &hold, muzzle, &counting).target,
                Obstruct::NONE
            );
        }
        assert_eq!(casts.get(), 0, "nothing cast without a usable muzzle");
        // A wall 0.4 m ahead: what the numbers in the view say, cast once from the eye along
        // the weapon's axis.
        let far = target(EYE, forward, &Held::HIP, &hold, Some(BORE), &counting).target;
        assert_eq!(casts.get(), 1);
        assert!(
            same(far, obstructed(MUZZLE, ORIGIN, Some(0.4)).target),
            "{far:?}"
        );
        let cast = target(EYE, forward, &Held::HIP, &hold, Some(BORE), &wall(0.4));
        assert!(same(cast.target, far), "{cast:?}");
        assert!(cast.is_met(0.0) && cast.is_met(HYSTERESIS_M));
        // Aimed, the weapon sits on the eye's line: the same reach, the origin higher.
        let aimed = target(
            EYE,
            forward,
            &Held::settled(true),
            &hold,
            Some(BORE),
            &wall(0.4),
        )
        .target;
        assert!(
            same(
                aimed,
                obstructed([0.82, -0.02], [0.2, -0.07], Some(0.4)).target
            ),
            "{aimed:?}"
        );
        assert!((aimed.back_m - far.back_m).abs() < 1e-9, "the same reach");
        // The turn up is about the origin and depends on the muzzle alone, not on where the
        // weapon is held: the same raise.
        assert!(
            (aimed.raise_deg - far.raise_deg).abs() < 1e-7,
            "{aimed:?} against {far:?}"
        );
        // Turned with the look: the cast follows the weapon's axis, a lag aside.
        let lagged = target(
            EYE,
            forward,
            &Held {
                lag_deg: [0.0, 10.0],
                ..Held::HIP
            },
            &hold,
            Some(BORE),
            &|_, _, _| None,
        );
        assert_eq!(lagged, Ahead::OPEN);
        // An eye or a look that places nothing casts nothing.
        casts.set(0);
        assert_eq!(
            target(EYE, DVec3::ZERO, &Held::HIP, &hold, Some(BORE), &counting),
            Ahead::OPEN
        );
        assert_eq!(
            target(
                EYE,
                forward,
                &Held {
                    aim: f64::NAN,
                    ..Held::HIP
                },
                &hold,
                Some(BORE),
                &counting
            ),
            Ahead::OPEN
        );
        assert_eq!(casts.get(), 0);
    }

    #[test]
    fn the_lift_keeps_the_muzzle_over_the_ground_under_it() {
        let hold = Hold {
            hip_deg: [0.0; 3],
            sight_m: [0.0, 0.07, 0.0],
            ..Hold::default()
        };
        let forward = look(0.0, 0.0);
        // The ground 1.65 m under the eye: the muzzle at the hip is 0.15 m under the eye,
        // far over it.
        let flat = |_: f64, _: f64| Some(EYE.y - 1.65);
        assert_eq!(lift(EYE, forward, Held::HIP, &hold, Some(BORE), &flat), 0.0);
        // No muzzle, no ground: nothing.
        assert_eq!(lift(EYE, forward, Held::HIP, &hold, None, &flat), 0.0);
        assert_eq!(
            lift(EYE, forward, Held::HIP, &hold, Some(BORE), &|_, _| None),
            0.0
        );
        assert_eq!(
            lift(EYE, forward, Held::HIP, &hold, Some(BORE), &|_, _| Some(
                f64::NAN
            )),
            0.0
        );
        assert_eq!(
            lift(EYE, DVec3::ZERO, Held::HIP, &hold, Some(BORE), &flat),
            0.0
        );
        // A bank 0.1 m under the eye: the muzzle would be 5 cm inside it, and is lifted to
        // its clearance over it, with the whole weapon.
        let bank = |_: f64, _: f64| Some(EYE.y - 0.1);
        let up = lift(EYE, forward, Held::HIP, &hold, Some(BORE), &bank);
        assert!((up - (GROUND_CLEARANCE_M + 0.05)).abs() < 1e-9, "{up}");
        let raised = Held {
            obstruct: Obstruct {
                lift_m: up,
                ..Obstruct::NONE
            },
            ..Held::HIP
        };
        let root = root_frame(EYE, forward, raised, &hold).unwrap();
        let muzzle = root.transform_point3(DVec3::from_array(BORE));
        assert!(
            (muzzle.y - (EYE.y - 0.1) - GROUND_CLEARANCE_M).abs() < 1e-9,
            "{muzzle}"
        );
        // The ground is asked under the muzzle.
        let asked = std::cell::Cell::new((0.0, 0.0));
        let free = root_frame(EYE, forward, Held::HIP, &hold).unwrap();
        let at = free.transform_point3(DVec3::from_array(BORE));
        let ground = |x: f64, z: f64| {
            asked.set((x, z));
            Some(EYE.y - 0.1)
        };
        lift(EYE, forward, Held::HIP, &hold, Some(BORE), &ground);
        assert!((asked.get().0 - at.x).abs() < 1e-9 && (asked.get().1 - at.z).abs() < 1e-9);
        // A steep bank ahead only lifts as far as the muzzle must: the muzzle is asked for,
        // not the stock.
        let slope = |x: f64, _: f64| Some(EYE.y - 0.1 + (x - EYE.x) * 100.0);
        assert!(lift(EYE, forward, Held::HIP, &hold, Some(BORE), &slope) > 0.0);
    }

    #[test]
    fn lying_the_weapon_rests_at_the_height_of_its_sight() {
        let hold = Hold {
            hip_deg: [0.0; 3],
            sight_m: [0.0, 0.1, 0.0],
            ..Hold::default()
        };
        let forward = look(0.0, 0.0);
        let stand = root_frame(EYE, forward, Held::HIP, &hold).unwrap();
        assert!((stand.w_axis.y - (EYE.y - 0.2)).abs() < 1e-9);
        // Lying: the origin as far ahead and aside as at the hip, raised so that the sight
        // line is level with the eye.
        let lying = Held {
            lying: 1.0,
            ..Held::HIP
        };
        let root = root_frame(EYE, forward, lying, &hold).unwrap();
        let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
        assert!(
            (sight.y - EYE.y).abs() < 1e-9,
            "the sight at the eye's height: {sight}"
        );
        assert!(
            (root.w_axis.x - stand.w_axis.x).abs() < 1e-9
                && (root.w_axis.z - stand.w_axis.z).abs() < 1e-9
        );
        // Half way down: half way up. Beyond 1 and 0: clamped.
        let half = root_frame(
            EYE,
            forward,
            Held {
                lying: 0.5,
                ..Held::HIP
            },
            &hold,
        )
        .unwrap();
        assert!(
            (half.w_axis.y - (EYE.y - 0.15)).abs() < 1e-9,
            "{}",
            half.w_axis.y
        );
        for (share, wanted) in [(1.0, EYE.y - 0.1), (2.0, EYE.y - 0.1), (-1.0, EYE.y - 0.2)] {
            let root = root_frame(
                EYE,
                forward,
                Held {
                    lying: share,
                    ..Held::HIP
                },
                &hold,
            )
            .unwrap();
            assert!(
                (root.w_axis.y - wanted).abs() < 1e-9,
                "{share}: {}",
                root.w_axis.y
            );
        }
        // Aimed, lying or not: the sight on the eye's line, where it always is.
        for held in [
            Held::settled(true),
            Held {
                lying: 1.0,
                ..Held::settled(true)
            },
        ] {
            let root = root_frame(EYE, forward, held, &hold).unwrap();
            let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
            assert!(
                (sight.y - EYE.y).abs() < 1e-9 && (sight.x - EYE.x).abs() < 1e-9,
                "{sight}"
            );
        }
    }

    #[test]
    fn the_weapon_is_drawn_back_about_its_origin_with_the_bob_and_lifted_whole() {
        let hold = Hold {
            hip_deg: [0.0; 3],
            ..Hold::default()
        };
        let forward = look(0.0, 0.0);
        let view = view_frame(EYE, forward, [0.0; 2]).unwrap();
        let moved = Obstruct {
            back_m: 0.1,
            raise_deg: 30.0,
            lift_m: 0.0,
        };
        let held = Held {
            bob_m: [0.02, -0.01],
            obstruct: moved,
            ..Held::HIP
        };
        let root = root_frame(EYE, forward, held, &hold).unwrap();
        // The origin: the hip, drawn back, the bob aside: it is the pivot, it does not turn.
        let origin = in_view(view, root.w_axis.truncate());
        assert!(
            (origin[0] - 0.1).abs() < 1e-9 && (origin[1] + 0.21).abs() < 1e-9,
            "{origin:?}"
        );
        assert!(
            (root.w_axis.x - EYE.x - 0.14 - 0.02).abs() < 1e-9,
            "{}",
            root.w_axis
        );
        let ahead = -root.z_axis.truncate();
        assert!((rad_to_deg(ahead.y.asin()) - 30.0).abs() < 1e-9, "{ahead}");
        assert!(
            (ahead.x).abs() < 1e-12 && ahead.z < 0.0,
            "still straight down the look: {ahead}"
        );
        // The muzzle: in front of where the wall was, raised.
        let muzzle = in_view(view, root.transform_point3(DVec3::from_array(BORE)));
        assert!(muzzle[0] < 0.82 - 0.1 && muzzle[1] > 0.0, "{muzzle:?}");
        // A lift moves the whole weapon straight up in the world, turned as it was.
        let lifted = root_frame(
            EYE,
            forward,
            Held {
                obstruct: Obstruct {
                    lift_m: 0.07,
                    ..moved
                },
                ..held
            },
            &hold,
        )
        .unwrap();
        assert!(
            (lifted.w_axis.truncate() - root.w_axis.truncate() - DVec3::Y * 0.07).length() < 1e-12
        );
        assert!((lifted.z_axis - root.z_axis).length() < 1e-12);
        assert!((lifted.y_axis - root.y_axis).length() < 1e-12);
        // Nothing of it: the frame is the one there was.
        let free = root_frame(EYE, forward, Held::HIP, &hold).unwrap();
        let hip = view.transform_vector3(DVec3::new(0.14, -0.2, -0.2));
        assert!((free.w_axis.truncate() - EYE - hip).length() < 1e-12);
        // Numbers that are not finite place nothing.
        for held in [
            Held {
                lying: f64::NAN,
                ..Held::HIP
            },
            Held {
                obstruct: Obstruct {
                    raise_deg: f64::NAN,
                    ..Obstruct::NONE
                },
                ..Held::HIP
            },
            Held {
                obstruct: Obstruct {
                    lift_m: f64::INFINITY,
                    ..Obstruct::NONE
                },
                ..Held::HIP
            },
        ] {
            assert!(root_frame(EYE, forward, held, &hold).is_none(), "{held:?}");
        }
        // The poses a picture takes carry nothing of this: the window adds it.
        let at = Held::at(0.3, [1.0, -2.0], 1.6, 0.4);
        assert_eq!((at.lying, at.obstruct), (0.0, Obstruct::NONE));
        assert_eq!(Held::settled(true).obstruct, Obstruct::NONE);
        assert_eq!(Held::HIP.obstruct, Obstruct::NONE);
        let lying = Held::HIP.lying(0.75);
        assert_eq!((lying.lying, lying.aim), (0.75, 0.0));
        let out = lying.clear_of(moved);
        assert_eq!((out.obstruct, out.lying), (moved, 0.75));
    }
}
