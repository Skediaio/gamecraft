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
//! **A body that lies is where it lies** (2026-12-28). A character down on the ground, or one
//! prone by will, is the ground footprint of its capsule as posed ([`Posture::body_capsule`]):
//! the walker foresees its length, bends round it and is kept out of it, not out of a disc at
//! its feet. Where the way round is too narrow for the clearance, the walker does not freeze:
//! the body is then taken as the disc at its feet, as every body was before, and the walker
//! steps over it and goes on. A body that stands is the disc it always was, to the bit.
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

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_world::{Character, Entity, EntityId, World};

use crate::motion::wanted_velocity;
use crate::{Body, DT, Input, Posture};

/// How far ahead, seconds, a character that walks the mesh foresees a conflict with another.
pub const AVOID_HORIZON_S: f64 = 1.5;
/// The free gap, metres, a character that walks the mesh keeps between its disc and another's.
pub const AVOID_CLEARANCE_M: f64 = 0.2;
/// How much further than touching still counts as against a body that lies, metres: the push
/// leaves a character it squeezes against a wall within this of the body's capsule.
pub const AGAINST_M: f64 = 0.05;

/// Another character on the ground plane: its disc where it is and where it is about to
/// step, and its height, for the push that keeps two characters apart.
/// A body that lies (down on the ground, or prone by will) has the ground footprint of its
/// capsule besides its feet disc ([`Disc::lying`]): a segment from `ax` to `bx`, `radius`
/// wide, where it is and where it is about to crawl to.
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
    /// The axis of a body that lies, on the ground plane, now and after its step: `None` for
    /// a body that stands (or one whose place is not a number: its feet disc is what is left).
    pub lying: Option<Lying>,
}

/// The ground footprint of a body that lies ([`crate::Posture::body_capsule`] of a character
/// that is down, or prone by will): the ends of its axis on the ground plane, where it lies
/// and where it is about to crawl to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lying {
    /// x of its foot end.
    pub ax: f64,
    /// z of its foot end.
    pub az: f64,
    /// x of its head end.
    pub bx: f64,
    /// z of its head end.
    pub bz: f64,
    /// x of its foot end after the step it is about to take this tick.
    pub next_ax: f64,
    /// z of its foot end after that step.
    pub next_az: f64,
    /// x of its head end after that step.
    pub next_bx: f64,
    /// z of its head end after that step.
    pub next_bz: f64,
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
    /// What finding the courses asked ([`AvoidWork`]).
    work: AvoidWork,
    /// The bodies that lie which a walker steps over, as (walker, body): the walker goes
    /// straight on and the push keeps it out of nothing of the body ([`course_of`]); it goes
    /// on from tick to tick while the walker is still at the body.
    stepped_over: BTreeSet<(EntityId, EntityId)>,
}

impl Crowd {
    /// What finding the courses asked, for the tick's work ([`crate::TickWork::avoid_looks`]).
    pub(crate) fn work(&self) -> AvoidWork {
        self.work
    }

    /// The bodies that lie that are stepped over, as (walker, body), for the next tick
    /// ([`Crowd::gather`]).
    pub(crate) fn stepped_over(&self) -> &BTreeSet<(EntityId, EntityId)> {
        &self.stepped_over
    }
}

/// The ground footprint of the body of a character as its capsule is posed, for the avoidance:
/// `None` for a body that stands (or whose capsule is not a number): it is the disc at its
/// feet. A body that is down lies on its side or in the box of its fall; one prone by will
/// lies along its facing: both from [`Posture::body_capsule`] (the flag is `is_down`), turned
/// with the step it is about to take.
fn lying_of(
    entity: &Entity,
    character: &Character,
    posture: &Posture,
    step: [f64; 2],
) -> Option<Lying> {
    let down = entity.is_down();
    if !down && posture.reach(character) <= 0.0 {
        return None;
    }
    let (a, b, _) = posture.body_capsule(entity.position, entity.rotation_y_deg, character, down);
    let lying = Lying {
        ax: a[0],
        az: a[2],
        bx: b[0],
        bz: b[2],
        next_ax: a[0] + step[0],
        next_az: a[2] + step[1],
        next_bx: b[0] + step[0],
        next_bz: b[2] + step[1],
    };
    let finite = [
        lying.ax,
        lying.az,
        lying.bx,
        lying.bz,
        lying.next_ax,
        lying.next_az,
        lying.next_bx,
        lying.next_bz,
    ];
    finite.iter().all(|v| v.is_finite()).then_some(lying)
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

/// The point of the segment `a`-`b` nearest to `p`, on the ground plane.
fn nearest_on(p: [f64; 2], a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (ex, ez) = (b.0 - a.0, b.1 - a.1);
    let length2 = ex * ex + ez * ez;
    if length2 > 0.0 {
        let k = (((p[0] - a.0) * ex + (p[1] - a.1) * ez) / length2).clamp(0.0, 1.0);
        (a.0 + ex * k, a.1 + ez * k)
    } else {
        a
    }
}

/// `p` pushed out of a body that lies, as [`out_of_disc`] pushes out of a disc: out of the
/// capsule of radius `r` about the segment `a`-`b`, along the line from the nearest point of
/// the segment to the distance at which they touch; on the segment, straight away from the
/// foot end. `p` itself when they are apart or `p` is not finite.
pub fn out_of_lying(p: [f64; 2], radius: f64, a: (f64, f64), b: (f64, f64), r: f64) -> [f64; 2] {
    if !(p[0].is_finite() && p[1].is_finite()) {
        return p;
    }
    let (qx, qz) = nearest_on(p, a, b);
    if (p[0] - qx) * (p[0] - qx) + (p[1] - qz) * (p[1] - qz) >= 1e-18 {
        return out_of_disc(p, radius, qx, qz, r);
    }
    // On the axis: the nearest point is `p` itself. Out sideways, to the right of the body
    // from foot end to head end (the side a walker goes round is no concern of a push).
    let (ex, ez) = (b.0 - a.0, b.1 - a.1);
    let length = (ex * ex + ez * ez).sqrt();
    let reach = radius + r;
    if length > 1e-9 {
        [p[0] - ez / length * reach, p[1] + ex / length * reach]
    } else {
        [p[0] + reach, p[1]]
    }
}

/// The closest the point `p`, going at `w`, comes to the still segment `a`-`b` within
/// `horizon` seconds: the time, and the miss distance. Over that time the point sweeps the
/// segment from `p` to `p + w horizon`, so this is the closest approach of two segments (the
/// swept way and the body): the usual two-segment closest point, by Ericson (*Real-Time
/// Collision Detection*, 5.1.9), which gives the share of the way and so the time. The
/// earliest wins a tie. `None` for a `p` or a `w` that is not a number.
fn closest_on_segment(
    p: [f64; 2],
    w: [f64; 2],
    a: (f64, f64),
    b: (f64, f64),
    horizon: f64,
) -> Option<(f64, f64)> {
    if !(p[0].is_finite() && p[1].is_finite() && w[0].is_finite() && w[1].is_finite()) {
        return None;
    }
    // The way `L` from `p` along `d1`, the body `S` from `a` along `d2`, in shares of each.
    let (p1, q1) = (p, [p[0] + w[0] * horizon, p[1] + w[1] * horizon]);
    let (p2, q2) = ([a.0, a.1], [b.0, b.1]);
    let d1 = [q1[0] - p1[0], q1[1] - p1[1]];
    let d2 = [q2[0] - p2[0], q2[1] - p2[1]];
    let r = [p1[0] - p2[0], p1[1] - p2[1]];
    let (aa, ee) = (d1[0] * d1[0] + d1[1] * d1[1], d2[0] * d2[0] + d2[1] * d2[1]);
    let f = d2[0] * r[0] + d2[1] * r[1];
    let (mut s, mut t) = (0.0, 0.0);
    if aa > 1e-24 && ee > 1e-24 {
        let (bb, c) = (d1[0] * d2[0] + d1[1] * d2[1], d1[0] * r[0] + d1[1] * r[1]);
        let denom = aa * ee - bb * bb;
        s = if denom.abs() > 1e-24 {
            ((bb * f - c * ee) / denom).clamp(0.0, 1.0)
        } else {
            0.0
        };
        t = (bb * s + f) / ee;
        if t < 0.0 {
            t = 0.0;
            s = (-c / aa).clamp(0.0, 1.0);
        } else if t > 1.0 {
            t = 1.0;
            s = ((bb - c) / aa).clamp(0.0, 1.0);
        }
    } else if aa > 1e-24 {
        // The body is a point: the way comes nearest to it at its own foot.
        s = (-(r[0] * d1[0] + r[1] * d1[1]) / aa).clamp(0.0, 1.0);
    } else if ee > 1e-24 {
        // The way is a point: the nearest point of the body to it.
        t = (f / ee).clamp(0.0, 1.0);
    }
    let (cx, cy) = (p1[0] + d1[0] * s, p1[1] + d1[1] * s);
    let (dx, dy) = (p2[0] + d2[0] * t, p2[1] + d2[1] * t);
    let miss = ((cx - dx) * (cx - dx) + (cy - dy) * (cy - dy)).sqrt();
    let tau = s * horizon;
    (miss.is_finite() && tau.is_finite()).then_some((tau, miss))
}

/// Where the point `p`, going at `w` relative to this one at the origin, comes closest to
/// this one within the horizon: when, and how near. `None` when it does not close on it
/// (moving away, or still): then nothing is bent, and the push keeps them apart.
fn approach(p: [f64; 2], w: [f64; 2]) -> Option<(f64, f64)> {
    let w2 = w[0] * w[0] + w[1] * w[1];
    if w2 > 0.0 {
        // The other is at `p - w t` `t` from now: the closest they come is at
        // `t = (p . w) / (w . w)`, positive while this one closes on it.
        let t = (p[0] * w[0] + p[1] * w[1]) / w2;
        if t > 0.0 {
            let tau = t.min(AVOID_HORIZON_S);
            let (cx, cz) = (p[0] - tau * w[0], p[1] - tau * w[1]);
            let miss = (cx * cx + cz * cz).sqrt();
            if miss.is_finite() {
                return Some((tau, miss));
            }
        }
    }
    None
}

/// What the work of the courses was, counted (AGENTS.md rule 18): a look at another body on
/// this one's layer, and a point test for every closest approach measured to one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AvoidWork {
    pub looks: u64,
    pub points: u64,
}

/// The course of the character at `me` when it gives way to the movers around it (the crate
/// docs), `None` when it does not move this tick. `work` counts what was asked. A body that
/// lies, which this one cannot clear in time and which lies still, is noted in `stepped_over`:
/// from then on in this tick it is asked as the disc at its feet, so this one steps over it
/// and goes on where the way round is too narrow.
fn course_of(
    me: &Mover,
    movers: &[Mover],
    work: &mut AvoidWork,
    stepped_over: &mut BTreeSet<(EntityId, EntityId)>,
) -> Option<Course> {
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
        work.looks = work.looks.saturating_add(1);
        if stepped_over.contains(&(me.id, other.id)) {
            continue;
        }
        let (px, pz) = (d.x - me.disc.x, d.z - me.disc.z);
        let w = [vx - other.vx, vz - other.vz];
        // The threat as a disc at its feet: where it is and how near it comes.
        let threat = |work: &mut AvoidWork, at: [f64; 2]| -> Option<(f64, f64)> {
            work.points = work.points.saturating_add(1);
            approach([at[0] - me.disc.x, at[1] - me.disc.z], w)
        };
        // A body that lies: its length, in this one's frame; the nearest point of it to this
        // one says which side it is on. Asked by its bounding disc first, and by its length
        // only where that may conflict.
        let lying = d.lying.map(|l| {
            let a = [l.ax - me.disc.x, l.az - me.disc.z];
            let b = [l.bx - me.disc.x, l.bz - me.disc.z];
            let half =
                0.5 * (((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt());
            (a, b, half)
        });
        let segment = lying.and_then(|(a, b, half)| {
            let middle = [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
            work.points = work.points.saturating_add(1);
            let near = approach(middle, w).filter(|(_, miss)| *miss < own_reach + half + d.radius);
            near.map(|_| (a, b, middle))
        });
        // The side the body is on is judged by its middle: a body across the way has its
        // nearest point wherever this one is, which says nothing.
        let (tau, miss, side) = match segment {
            Some((a, b, middle)) => {
                work.points = work.points.saturating_add(1);
                let Some((tau, miss)) =
                    closest_on_segment([0.0, 0.0], w, (a[0], a[1]), (b[0], b[1]), AVOID_HORIZON_S)
                else {
                    continue;
                };
                if tau <= 0.0 {
                    continue;
                }
                (tau, miss, middle)
            }
            // A body that lies whose bounding disc is no threat: its feet, an end of its
            // length within that disc, are none either. One stepped over, or a body that
            // stands: the disc at its feet.
            None if lying.is_some() => continue,
            None => {
                let Some((tau, miss)) = threat(work, [d.x, d.z]) else {
                    continue;
                };
                (tau, miss, [px, pz])
            }
        };
        let reach = own_reach + d.radius;
        if miss >= reach {
            continue;
        }
        // To the side the other is not on; dead ahead, to its own right.
        let hand = if side[0] * rx + side[1] * rz > 0.0 {
            -1.0
        } else {
            1.0
        };
        let need = (reach - miss) / tau;
        // A body that lies still which this one cannot clear in time, or is against already
        // (within [AGAINST_M] of its capsule: the push keeps them just apart), is stepped over
        // (the crate docs): no threat from now on in this tick, and the push keeps this one
        // out of the disc at its feet only, as it did before a body could lie.
        let touching = segment.is_some_and(|(a, b, _)| {
            let (qx, qz) = nearest_on([0.0, 0.0], (a[0], a[1]), (b[0], b[1]));
            (qx * qx + qz * qz).sqrt() <= d.radius + me.disc.radius + AGAINST_M
        });
        if segment.is_some() && (need > speed || touching) && other.vx == 0.0 && other.vz == 0.0 {
            stepped_over.insert((me.id, other.id));
            continue;
        }
        if need <= speed {
            sideways += hand * need;
        } else if give_way.is_none_or(|(t0, _, _)| tau < t0) {
            give_way = Some((tau, hand, other.id));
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
        stepped_over: &BTreeSet<(EntityId, EntityId)>,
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
                    lying: lying_of(entity, character, &posture, [vx * DT, vz * DT]),
                },
                vx,
                vz,
                avoids: giving_way.contains_key(&id),
                closes_on: giving_way.get(&id).copied().flatten(),
            });
        }
        let mut courses = BTreeMap::new();
        let mut work = AvoidWork::default();
        // What was stepped over last tick goes on while the walker is still at the body.
        let mut stepped_over: BTreeSet<(EntityId, EntityId)> = stepped_over
            .iter()
            .filter(|(walker, body)| {
                let (Some(me), Some(other)) = (
                    movers.iter().find(|m| m.id == *walker),
                    movers.iter().find(|m| m.id == *body),
                ) else {
                    return false;
                };
                other.disc.lying.is_some_and(|l| {
                    let (qx, qz) = nearest_on([me.disc.x, me.disc.z], (l.ax, l.az), (l.bx, l.bz));
                    ((qx - me.disc.x) * (qx - me.disc.x) + (qz - me.disc.z) * (qz - me.disc.z))
                        .sqrt()
                        <= other.disc.radius + me.disc.radius + AVOID_CLEARANCE_M + AGAINST_M
                })
            })
            .copied()
            .collect();
        for me in &movers {
            if me.avoids
                && let Some(walk) = course_of(me, &movers, &mut work, &mut stepped_over)
            {
                courses.insert(me.id, walk);
            }
        }
        Some(Crowd {
            movers,
            courses,
            work,
            stepped_over,
        })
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
                m.id != id
                    && !self.stepped_over.contains(&(id, m.id))
                    && (!m.avoids || m.id < id)
                    && m.disc.feet < top
                    && feet < m.disc.top
            })
            .map(|m| m.disc)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AVOID_CLEARANCE_M, AVOID_HORIZON_S, AvoidWork, Lying, Mover, closest_on_segment, course_of,
        nearest_on, out_of_disc, out_of_lying,
    };
    use gamecraft_world::EntityId;
    use std::collections::BTreeSet;

    fn course(me: &Mover, movers: &[Mover]) -> Option<super::Course> {
        course_of(me, movers, &mut AvoidWork::default(), &mut BTreeSet::new())
    }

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
                lying: None,
            },
            vx: velocity[0],
            vz: velocity[1],
            avoids,
            closes_on: None,
        }
    }

    /// A body that lies is gone round by its length: one walking straight over a body lying
    /// across its way two metres ahead bends aside as for a disc as wide as the body, and is
    /// pushed out of its length; a body lying along its way, beside it, is no threat.
    #[test]
    fn a_body_that_lies_is_gone_round_by_its_length() {
        // The body: from (-0.9, -2.0) to (0.9, -2.0), 0.3 m wide, walking north over it.
        let mut body = mover(1, [0.0, -2.0], [0.0, 0.0], false);
        body.disc.lying = Some(Lying {
            ax: -0.9,
            az: -2.0,
            bx: 0.9,
            bz: -2.0,
            next_ax: -0.9,
            next_az: -2.0,
            next_bx: 0.9,
            next_bz: -2.0,
        });
        let walkers = [body, mover(2, [0.0, 0.0], [0.0, -1.6], true)];
        let (dx, dz) = course(&walkers[1], &walkers).unwrap().dir;
        assert!(
            dx.abs() > 0.05 && dz < -0.9,
            "bent aside, dead ahead to its right: {dx} {dz}"
        );
        // The same body along the way, a metre to its left (past the clearance): nothing to do.
        let mut beside = mover(1, [0.0, -2.0], [0.0, 0.0], false);
        beside.disc.lying = Some(Lying {
            ax: -1.0,
            az: -3.0,
            bx: -1.0,
            bz: -1.0,
            next_ax: -1.0,
            next_az: -3.0,
            next_bx: -1.0,
            next_bz: -1.0,
        });
        let walkers = [beside, mover(2, [0.0, 0.0], [0.0, -1.6], true)];
        assert_eq!(
            course(&walkers[1], &walkers).unwrap().dir,
            (0.0, -1.0),
            "a body beside the way is no threat"
        );
        // The work: a look at the other body, a point test for its bounding disc and five for
        // its length where that may conflict; one for a disc.
        let mut work = AvoidWork::default();
        course_of(&walkers[1], &walkers, &mut work, &mut BTreeSet::new());
        assert_eq!(
            work,
            AvoidWork {
                looks: 1,
                points: 2
            }
        );
        let discs = [
            mover(1, [0.1, -2.0], [0.0, 0.0], false),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let mut work = AvoidWork::default();
        course_of(&discs[1], &discs, &mut work, &mut BTreeSet::new());
        assert_eq!(
            work,
            AvoidWork {
                looks: 1,
                points: 1
            }
        );
    }

    /// The closest approach to a segment: at the vertex over the line, at an end where the way
    /// passes beyond it, at the horizon, and now when it moves away.
    #[test]
    fn the_closest_approach_to_a_segment_is_where_a_brute_walk_says() {
        let a = (-0.9, -2.0);
        let b = (0.9, -2.0);
        // Straight over it: the least is on the line, at t = 2 / 1.6 s.
        let (t, miss) = closest_on_segment([0.0, 0.0], [0.0, -1.6], a, b, AVOID_HORIZON_S).unwrap();
        assert!((t - 1.25).abs() < 1e-9 && miss < 1e-9, "{t} {miss}");
        // Passing 0.6 m to the left of its foot end: the least is beside the end.
        let (t, miss) =
            closest_on_segment([-1.5, 0.0], [0.0, -1.6], a, b, AVOID_HORIZON_S).unwrap();
        assert!(
            (t - 1.25).abs() < 1e-9 && (miss - 0.6).abs() < 1e-9,
            "{t} {miss}"
        );
        // Coming at it from the side, 0.6 m off its line and fast: the least is beside the
        // foot end, as it passes it.
        let (t, miss) =
            closest_on_segment([-6.0, -1.4], [4.0, 0.0], a, b, AVOID_HORIZON_S).unwrap();
        assert!(
            (t - 1.275).abs() < 1e-9 && (miss - 0.6).abs() < 1e-9,
            "{t} {miss}"
        );
        // Brute force: no time in the horizon comes nearer.
        let brute = |p: [f64; 2], w: [f64; 2], a: (f64, f64), b: (f64, f64)| {
            let (mut best_t, mut best) = (0.0, f64::INFINITY);
            for n in 0..=150_000 {
                let t = f64::from(n) * AVOID_HORIZON_S / 150_000.0;
                let (qx, qz) = nearest_on([p[0] + w[0] * t, p[1] + w[1] * t], a, b);
                let d = ((p[0] + w[0] * t - qx) * (p[0] + w[0] * t - qx)
                    + (p[1] + w[1] * t - qz) * (p[1] + w[1] * t - qz))
                    .sqrt();
                if d < best {
                    best_t = t;
                    best = d;
                }
            }
            (best_t, best)
        };
        for (p, w, a, b) in [
            ([0.0, 0.0], [0.0, -1.6], a, b),
            ([-1.5, 0.0], [0.0, -1.6], a, b),
            ([-6.0, -2.0], [1.6, 0.0], a, b),
            ([3.0, 1.0], [-1.0, -1.3], (-2.0, 1.0), (2.5, -3.0)),
            ([0.0, 5.0], [0.3, -1.6], (0.0, -2.0), (0.0, -2.0)),
            ([5.0, 5.0], [0.0, 0.2], a, b),
        ] {
            let (t, miss) = closest_on_segment(p, w, a, b, AVOID_HORIZON_S).unwrap();
            let (tb, mb) = brute(p, w, a, b);
            assert!(
                miss <= mb + 1e-6 && (t - tb).abs() < 1e-3,
                "{p:?} {w:?}: {t} {miss} against the walk's {tb} {mb}"
            );
        }
        // Moving away: now.
        let (t, miss) = closest_on_segment([0.0, -1.0], [0.0, 1.6], a, b, AVOID_HORIZON_S).unwrap();
        assert_eq!((t, miss), (0.0, 1.0));
        // Not a number: nothing.
        assert!(closest_on_segment([f64::NAN, 0.0], [0.0, -1.6], a, b, AVOID_HORIZON_S).is_none());
    }

    /// A point is pushed out of a body that lies as out of a disc: to touching distance from
    /// the nearest point of its axis; from its axis itself, sideways.
    #[test]
    fn a_point_is_pushed_out_of_a_body_that_lies() {
        let a = (-0.9, -2.0);
        let b = (0.9, -2.0);
        let p = out_of_lying([0.0, -1.5], 0.3, a, b, 0.3);
        assert_eq!(p, [0.0, -1.4]);
        assert_eq!(out_of_lying([0.0, -1.3], 0.3, a, b, 0.3), [0.0, -1.3]);
        // Past the head end, towards it: out along the line from the head end, to touching.
        let p = out_of_lying([1.2, -1.8], 0.3, a, b, 0.3);
        let (from_head, from_p) = ([p[0] - 0.9, p[1] + 2.0], [1.2 - 0.9, -1.8 + 2.0]);
        assert!(
            ((from_head[0] * from_head[0] + from_head[1] * from_head[1]) - 0.36).abs() < 1e-9
                && (from_head[0] * from_p[1] - from_head[1] * from_p[0]).abs() < 1e-9,
            "{p:?}"
        );
        // On the axis: straight off it, to the right of the body from foot end to head end.
        assert_eq!(out_of_lying([0.0, -2.0], 0.3, a, b, 0.3), [0.0, -1.4]);
        let kept = out_of_lying([f64::NAN, 0.0], 0.3, a, b, 0.3);
        assert!(kept[0].is_nan() && kept[1] == 0.0, "itself, not finite");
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
        let (dx, dz) = course(&movers[1], &movers).map(|c| c.dir).unwrap();
        assert!(dx > 0.0 && dz < 0.0, "bent to its right: {dx} {dz}");
        let (dx, dz) = course(&movers[0], &movers).map(|c| c.dir).unwrap();
        assert_eq!((dx, dz), (0.0, 1.0), "the lower id keeps its course");
        // Closing on that one: it is where the fighter goes, not given way to.
        let mut hunter = movers[1];
        hunter.closes_on = Some(movers[0].id);
        assert_eq!(course(&hunter, &movers).map(|c| c.dir), Some((0.0, -1.0)));
        // The other a little to its right: it steps to its left.
        let movers = [
            mover(1, [0.1, -2.0], [0.0, 1.6], true),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let (dx, dz) = course(&movers[1], &movers).map(|c| c.dir).unwrap();
        assert!(dx < 0.0 && dz < 0.0, "bent to its left: {dx} {dz}");
        // One that walks the mesh too but has the higher id gives way to this one: nothing to do.
        let movers = [
            mover(1, [0.0, 0.0], [0.0, -1.6], true),
            mover(2, [0.0, -2.0], [0.0, 1.6], true),
        ];
        assert_eq!(
            course(&movers[0], &movers).map(|c| c.dir),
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
        let waited = course(&movers[1], &movers).unwrap();
        assert_eq!(waited.dir, (1.0, 0.0));
        assert!(waited.waiting);
        assert_eq!(waited.waits_for, Some(movers[0].id));
        // One that bends its course does not wait.
        let movers = [
            mover(1, [0.1, -2.0], [0.0, 0.0], false),
            mover(2, [0.0, 0.0], [0.0, -1.6], true),
        ];
        let bent = course(&movers[1], &movers).unwrap();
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
        assert_eq!(course(&movers[1], &movers).map(|c| c.dir), Some((1.0, 0.0)));
        // Standing still: nothing to bend.
        assert_eq!(
            course(&mover(1, [0.0, 0.0], [0.0, 0.0], true), &[]).map(|c| c.dir),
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
        let (dx, dz) = course(&movers[1], &movers).map(|c| c.dir).unwrap();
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
            course(&movers[1], &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
        // On another layer: no conflict.
        let mut above = mover(1, [0.0, -1.0], [0.0, 0.0], false);
        above.disc.feet = 3.0;
        above.disc.top = 4.8;
        let movers = [above, mover(2, [0.0, 0.0], [0.0, -1.6], true)];
        assert_eq!(
            course(&movers[1], &movers).map(|c| c.dir),
            Some((0.0, -1.0))
        );
        assert!((0.3 + 0.3 + AVOID_CLEARANCE_M - 0.8).abs() < 1e-12);
    }
}
