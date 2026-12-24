//! Characters that walk over the mesh give way to one another (`docs/design/navigation.md`,
//! *Local avoidance*). Deterministic: the characters are looked at in id order, with `f64`
//! `+`, `-`, `*`, `/` and `sqrt` only.
//!
//! Who avoids whom. A character **walks the mesh** this tick when its behaviour, with
//! `path: "nav"`, moves over the navigation mesh: a patrol following the corners of its
//! route ([`crate::walk`]), or one that steers towards what moves ([`crate::steer`]):
//! closing on an enemy, going to a last known position, walking back to its route or post.
//! Only such characters avoid; everything else (a guard at its post, a character an agent or
//! a player drives, a fighter standing to fire, a character crossing a link, committed to
//! it) walks exactly as its input says, is never moved by this, and is avoided: the player's
//! character never moves because of it, and nobody walks through it. A world where nobody
//! walks the mesh hashes as it did.
//!
//! Between two characters whose discs conflict, one has the **right of way**: one that does
//! not walk the mesh always does, and of two that do the one with the lower id. The other
//! gives way. The enemy a fighter closes on is never given way to: it is where the fighter is
//! going, and the fighter stops at its range.
//!
//! 1. **Look ahead.** For each character with the right of way within the horizon
//!    ([`AVOID_HORIZON_S`]), on the layer it stands on: where will the two be closest if both
//!    go on as they are about to this tick, and when. If they would come nearer than their
//!    radii plus [`AVOID_CLEARANCE_M`], the yielder steps aside: towards the side the other is
//!    not on, or to its own right when the other is dead ahead. The sideways speed is what
//!    clears the other by then, at most its own speed, and the course is bent by it, keeping
//!    the speed.
//! 2. **Give way.** When even stepping fully aside would not clear the other in time (the
//!    sideways speed needed is more than its own), the yielder stops advancing and steps
//!    aside at its speed, towards the side of the nearest threat to come. So two that meet
//!    head-on in a corridor pass each other, and at a doorway the one with the lower id goes
//!    through first while the others wait beside the opening. A passage too narrow for the
//!    two discs lets no two characters pass: the yielder is pushed back ahead of the other
//!    until there is room.
//! 3. **Never through each other.** After the yielder moved, its disc is pushed out of the
//!    discs with the right of way where they are and where they are about to step (as a solid
//!    pushes a circle, [`out_of_disc`]), and out of the solids again, a few rounds: never into
//!    a wall, and apart unless something squeezes them together.
//!
//! A character that gives way does not change its facing: its behaviour keeps looking where
//! it looked, and the course it walks is this tick's velocity only ([`crate::Body::velocity`]).

use std::collections::BTreeMap;

use gamecraft_world::{EntityId, World};

use crate::motion::wanted_velocity;
use crate::{Body, DT, Input};

/// How far ahead, seconds, a character that walks the mesh foresees a conflict with another.
pub const AVOID_HORIZON_S: f64 = 1.5;
/// The free gap, metres, a character that walks the mesh keeps between its disc and another's.
pub const AVOID_CLEARANCE_M: f64 = 0.2;

/// Another character on the ground plane: its disc where it is and where it is about to
/// step, and its height, for the push that keeps two characters apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    /// x of its centre.
    pub x: f64,
    /// z of its centre.
    pub z: f64,
    /// x of its centre after the step it is about to take this tick.
    pub next_x: f64,
    /// z of its centre after that step.
    pub next_z: f64,
    /// Its feet.
    pub feet: f64,
    /// The top of its collider.
    pub top: f64,
    /// The radius of its disc.
    pub radius: f64,
}

/// One character of the running world this tick.
#[derive(Clone, Copy, Debug)]
struct Mover {
    id: EntityId,
    disc: Disc,
    /// The horizontal velocity its input asks for this tick, before anyone gives way.
    vx: f64,
    vz: f64,
    /// Whether it walks the mesh this tick and so gives way.
    avoids: bool,
    /// The enemy it closes on, when it walks towards one: not given way to.
    closes_on: Option<EntityId>,
}

/// The course a character that gives way walks this tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Course {
    /// The unit vector on the ground plane it walks along.
    pub dir: (f64, f64),
    /// It stopped advancing for another character with the right of way: it steps aside, or
    /// waits ([`crate::avoid`], step 2), instead of bending its course (step 1).
    pub waiting: bool,
    /// The character it waits for, when it is: the threat it could not clear in time.
    pub waits_for: Option<EntityId>,
}

/// What a character that walks the mesh set out to do this tick ([`Crowd::intent`]): the step
/// its input asks for, before anybody gives way, and the course avoidance chose for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Intent {
    /// The speed it set out at, metres per second: the length of the velocity its input asks
    /// for.
    pub speed: f64,
    /// The unit vector it walks along this tick: avoidance's course where there is one, else
    /// where its input points.
    pub dir: (f64, f64),
    /// Whether it stopped advancing for another character ([`Course::waiting`]).
    pub waiting: bool,
    /// The character it waits for ([`Course::waits_for`]).
    pub waits_for: Option<EntityId>,
}

/// The characters of the running world this tick, with the course each one that gives way
/// walks.
pub(crate) struct Crowd {
    movers: Vec<Mover>,
    /// The course of each character that gives way.
    courses: BTreeMap<EntityId, Course>,
}

/// `p` pushed out of the disc of radius `r` at (`cx`, `cz`) as a solid pushes a character's
/// circle: along the line of the centres to the distance at which they touch; two centres
/// that coincide push along +x. `p` itself when they are apart or `p` is not finite.
pub fn out_of_disc(p: [f64; 2], radius: f64, cx: f64, cz: f64, r: f64) -> [f64; 2] {
    let (dx, dz) = (p[0] - cx, p[1] - cz);
    let d2 = dx * dx + dz * dz;
    let reach = radius + r;
    // Apart (or not finite): itself. NaN compares false, as it should.
    if d2 < reach * reach {
        let d = d2.sqrt();
        if d > 1e-9 {
            [cx + dx / d * reach, cz + dz / d * reach]
        } else {
            [cx + reach, cz]
        }
    } else {
        p
    }
}

/// The course of the character at `me` when it gives way to the movers around it (the crate
/// docs), `None` when it does not move this tick.
fn course_of(me: &Mover, movers: &[Mover]) -> Option<Course> {
    let (vx, vz) = (me.vx, me.vz);
    let speed = (vx * vx + vz * vz).sqrt();
    if !(speed.is_finite() && speed > 0.0) {
        return None;
    }
    // The right-hand side of its course: facing north (-z) it is east (+x).
    let (rx, rz) = (-vz / speed, vx / speed);
    let mut sideways = 0.0f64;
    // The nearest threat it cannot clear in time: when it comes, to which side it steps, and
    // which character it is.
    let mut give_way: Option<(f64, f64, EntityId)> = None;
    let own_reach = me.disc.radius + AVOID_CLEARANCE_M;
    for other in movers {
        if other.id == me.id || (other.avoids && other.id > me.id) || me.closes_on == Some(other.id)
        {
            // Itself, a character walking the mesh that gives way to this one, and the enemy it
            // closes on.
            continue;
        }
        let d = &other.disc;
        // Another layer (a bridge over the street it walks in): no conflict.
        if d.feet >= me.disc.top || me.disc.feet >= d.top {
            continue;
        }
        let (px, pz) = (d.x - me.disc.x, d.z - me.disc.z);
        let (wx, wz) = (vx - other.vx, vz - other.vz);
        let w2 = wx * wx + wz * wz;
        // Where the other is relative to this one `t` from now: `p - w t`; the closest
        // they come is at `t = (p . w) / (w . w)`, positive while this one closes on it.
        if w2 > 0.0 {
            let t = (px * wx + pz * wz) / w2;
            if t > 0.0 {
                let tau = t.min(AVOID_HORIZON_S);
                let (cx, cz) = (px - tau * wx, pz - tau * wz);
                let miss = (cx * cx + cz * cz).sqrt();
                let reach = own_reach + d.radius;
                if miss < reach {
                    // To the side the other is not on; dead ahead, to its own right.
                    let hand = if px * rx + pz * rz > 0.0 { -1.0 } else { 1.0 };
                    let need = (reach - miss) / tau;
                    if need > speed {
                        if give_way.is_none_or(|(t0, _, _)| tau < t0) {
                            give_way = Some((tau, hand, other.id));
                        }
                    } else {
                        sideways += hand * need;
                    }
                }
            }
        }
    }
    Some(match give_way {
        Some((_, hand, waits_for)) => Course {
            dir: (rx * hand, rz * hand),
            waiting: true,
            waits_for: Some(waits_for),
        },
        None => Course {
            dir: {
                let sideways = sideways.clamp(-speed, speed);
                let (nx, nz) = (vx + rx * sideways, vz + rz * sideways);
                let n = (nx * nx + nz * nz).sqrt();
                if n.is_finite() && n > 0.0 {
                    (nx / n, nz / n)
                } else {
                    (vx / speed, vz / speed)
                }
            },
            waiting: false,
            waits_for: None,
        },
    })
}

impl Intent {
    /// What a character that does not walk the mesh set out to do this tick: the step its
    /// input asks for (`Stepped::wanted` of `crate::motion`). `None` under
    /// [`crate::held_back::HELD_MIN_SPEED_MPS`], or not finite: standing still and turning on
    /// the spot do not set out, and nothing sets out to nowhere.
    pub(crate) fn set_out(wanted: [f64; 2]) -> Option<Intent> {
        let [vx, vz] = wanted;
        let speed = (vx * vx + vz * vz).sqrt();
        if speed.is_finite() && speed >= crate::held_back::HELD_MIN_SPEED_MPS {
            Some(Intent {
                speed,
                dir: (vx / speed, vz / speed),
                waiting: false,
                waits_for: None,
            })
        } else {
            None
        }
    }
}

impl Crowd {
    /// The characters of the running world this tick, in id order, and the course of each
    /// that gives way (in `giving_way`: the behaviours that walk the mesh, with the enemy
    /// they close on, see the crate docs). `None` when nobody does: nothing gives way and
    /// nothing is pushed.
    pub(crate) fn gather(
        world: &World,
        bodies: &BTreeMap<EntityId, Body>,
        inputs: &BTreeMap<EntityId, Input>,
        characters: &[EntityId],
        giving_way: &BTreeMap<EntityId, Option<EntityId>>,
        loads: &BTreeMap<EntityId, gamecraft_world::LoadFactors>,
    ) -> Option<Crowd> {
        if giving_way.is_empty() {
            return None;
        }
        let mut movers = Vec::with_capacity(characters.len());
        for &id in characters {
            let Some(entity) = world.entity(id) else {
                continue;
            };
            let (Some(character), Some(body)) = (entity.character(), bodies.get(&id)) else {
                continue;
            };
            let posture = body.posture;
            // The speed its load allows, as the character's own step takes it.
            let slowed;
            let character = match loads.get(&id) {
                Some(f) if f.speed != 1.0 => {
                    let mut c = character.clone();
                    c.walk_speed_mps *= f.speed;
                    c.run_speed_mps *= f.speed;
                    slowed = c;
                    &slowed
                }
                _ => character,
            };
            let (vx, vz) = inputs
                .get(&id)
                .filter(|_| !entity.is_down())
                .map_or((0.0, 0.0), |i| {
                    // The step it is about to take, as `Surroundings::step` will ask for it:
                    // at the share its legs still give.
                    wanted_velocity(i, character, &posture, body.limbs.speed_share(), None)
                });
            let [x, y, z] = entity.position;
            movers.push(Mover {
                id,
                disc: Disc {
                    x,
                    z,
                    next_x: x + vx * DT,
                    next_z: z + vz * DT,
                    feet: y,
                    top: y + posture.collider_height(character),
                    radius: character.radius_m,
                },
                vx,
                vz,
                avoids: giving_way.contains_key(&id),
                closes_on: giving_way.get(&id).copied().flatten(),
            });
        }
        let mut courses = BTreeMap::new();
        for me in &movers {
            if me.avoids
                && let Some(walk) = course_of(me, &movers)
            {
                courses.insert(me.id, walk);
            }
        }
        Some(Crowd { movers, courses })
    }

    /// The course (a unit vector on the ground plane) the character `id` walks this tick,
    /// `None` when it keeps the course of its input.
    pub(crate) fn course(&self, id: EntityId) -> Option<(f64, f64)> {
        self.courses.get(&id).map(|c| c.dir)
    }

    /// What the character `id` set out to do this tick ([`Intent`]): `None` when it does not
    /// walk the mesh.
    pub(crate) fn intent(&self, id: EntityId) -> Option<Intent> {
        let me = self.movers.iter().find(|m| m.id == id && m.avoids)?;
        let (vx, vz) = (me.vx, me.vz);
        let speed = (vx * vx + vz * vz).sqrt();
        if !(speed.is_finite() && speed > 0.0) {
            return None;
        }
        let (dir, waiting, waits_for) = match self.courses.get(&id) {
            Some(c) => (c.dir, c.waiting, c.waits_for),
            None => ((vx / speed, vz / speed), false, None),
        };
        Some(Intent {
            speed,
            dir,
            waiting,
            waits_for,
        })
    }

    /// The characters with the right of way over the character `id` that gives way whose disc,
    /// with its feet at `feet` and its collider `top` tall, can meet theirs where they are
    /// and where they are about to step, in id order.
    pub(crate) fn right_of_way(&self, id: EntityId, feet: f64, top: f64) -> Vec<Disc> {
        self.movers
            .iter()
            .filter(|m| {
                m.id != id && (!m.avoids || m.id < id) && m.disc.feet < top && feet < m.disc.top
            })
            .map(|m| m.disc)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{AVOID_CLEARANCE_M, Mover, course_of, out_of_disc};
    use gamecraft_world::EntityId;

    fn mover(id: u64, at: [f64; 2], velocity: [f64; 2], avoids: bool) -> Mover {
        Mover {
            id: EntityId(id),
            disc: super::Disc {
                x: at[0],
                z: at[1],
                next_x: at[0] + velocity[0] / 60.0,
                next_z: at[1] + velocity[1] / 60.0,
                feet: 0.0,
                top: 1.8,
                radius: 0.3,
            },
            vx: velocity[0],
            vz: velocity[1],
            avoids,
            closes_on: None,
        }
    }

    #[test]
    fn a_disc_is_pushed_out_of_another_to_touching_distance() {
        let p = out_of_disc([0.5, 0.0], 0.3, 0.0, 0.0, 0.3);
        assert_eq!(p, [0.6, 0.0]);
        assert_eq!(out_of_disc([1.0, 0.0], 0.3, 0.0, 0.0, 0.3), [1.0, 0.0]);
        assert_eq!(out_of_disc([0.61, 0.0], 0.3, 0.0, 0.0, 0.3), [0.61, 0.0]);
        assert_eq!(out_of_disc([0.0, 0.0], 0.3, 0.0, 0.0, 0.3), [0.6, 0.0]);
        let p = out_of_disc([0.0, 0.1], 0.3, 0.0, 0.0, 0.3);
        assert!(
            (p[0] * p[0] + p[1] * p[1] - 0.36).abs() < 1e-12 && p[1] > 0.0,
            "{p:?}"
        );
        let kept = out_of_disc([f64::NAN, 0.0], 0.3, 0.0, 0.0, 0.3);
        assert!(kept[0].is_nan() && kept[1] == 0.0, "itself, not finite");
    }

    #[test]
    fn two_that_meet_head_on_share_a_corridor_by_id() {
        // Walking north (-z) into one walking south, dead ahead: the one with the higher id
        // steps to its right (east); the other keeps its course.
        let movers = [
            mover(1, [0.0, -2.0], [0.0, 1.6], true),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let (dx, dz) = course_of(&movers[1], &movers).map(|c| c.dir).unwrap();
        assert!(dx > 0.0 && dz < 0.0, "bent to its right: {dx} {dz}");
        let (dx, dz) = course_of(&movers[0], &movers).map(|c| c.dir).unwrap();
        assert_eq!((dx, dz), (0.0, 1.0), "the lower id keeps its course");
        // Closing on that one: it is where the fighter goes, not given way to.
        let mut hunter = movers[1];
        hunter.closes_on = Some(movers[0].id);
        assert_eq!(
            course_of(&hunter, &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
        // The other a little to its right: it steps to its left.
        let movers = [
            mover(1, [0.1, -2.0], [0.0, 1.6], true),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let (dx, dz) = course_of(&movers[1], &movers).map(|c| c.dir).unwrap();
        assert!(dx < 0.0 && dz < 0.0, "bent to its left: {dx} {dz}");
        // One that walks the mesh too but has the higher id gives way to this one: nothing to do.
        let movers = [
            mover(1, [0.0, 0.0], [0.0, -1.6], true),
            mover(2, [0.0, -2.0], [0.0, 1.6], true),
        ];
        assert_eq!(
            course_of(&movers[0], &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
    }

    #[test]
    fn a_character_that_cannot_clear_in_time_waits_for_the_one_it_named() {
        // A metre apart, closing: the one that gives way steps aside and knows for whom.
        let movers = [
            mover(1, [0.0, -1.0], [0.0, 5.0], false),
            mover(2, [0.0, 0.0], [0.0, -5.0], true),
        ];
        let waited = course_of(&movers[1], &movers).unwrap();
        assert_eq!(waited.dir, (1.0, 0.0));
        assert!(waited.waiting);
        assert_eq!(waited.waits_for, Some(movers[0].id));
        // One that bends its course does not wait.
        let movers = [
            mover(1, [0.1, -2.0], [0.0, 0.0], false),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let bent = course_of(&movers[1], &movers).unwrap();
        assert!(!bent.waiting && bent.waits_for.is_none());
    }

    #[test]
    fn a_character_that_cannot_clear_in_time_stops_and_steps_aside() {
        // A metre apart, closing at 10 m/s: a tenth of a second, and 0.8 m to gain: the one
        // that gives way stops and steps aside at its speed, to its right.
        let movers = [
            mover(1, [0.0, -1.0], [0.0, 5.0], false),
            mover(2, [0.0, 0.0], [0.0, -5.0], true),
        ];
        assert_eq!(
            course_of(&movers[1], &movers).map(|c| c.dir),
            Some((1.0, 0.0))
        );
        // Standing still: nothing to bend.
        assert_eq!(
            course_of(&mover(1, [0.0, 0.0], [0.0, 0.0], true), &[]).map(|c| c.dir),
            None
        );
    }

    #[test]
    fn a_standing_character_is_walked_round_and_a_parallel_one_ignored() {
        // One standing two metres ahead, a little to the right of the course: bent to its
        // left, by what clears it in the time left.
        let movers = [
            mover(1, [0.1, -2.0], [0.0, 0.0], false),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let (dx, dz) = course_of(&movers[1], &movers).map(|c| c.dir).unwrap();
        assert!(
            dx < 0.0 && dx > -0.5 && dz < -0.9,
            "a small bend to its left: {dx} {dz}"
        );
        // Walking the same way at the same speed, close ahead: nothing to avoid.
        let movers = [
            mover(1, [0.0, -0.7], [0.0, -1.6], false),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        assert_eq!(
            course_of(&movers[1], &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
        // On another layer: no conflict.
        let mut above = mover(1, [0.0, -1.0], [0.0, 0.0], false);
        above.disc.feet = 3.0;
        above.disc.top = 4.8;
        let movers = [above, mover(2, [0.0, 0.0], [0.0, -1.6], true)];
        assert_eq!(
            course_of(&movers[1], &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
        assert!((0.3 + 0.3 + AVOID_CLEARANCE_M - 0.8).abs() < 1e-12);
    }
}
