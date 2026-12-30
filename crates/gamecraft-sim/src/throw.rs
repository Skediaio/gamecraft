//! Taking a rigid body in the hands and throwing it: the mechanism behind the `throw` block
//! of a `character` (`docs/design/physics.md`, *Pick up and throw*).
//!
//! **The recipe** is `{"type": "character", "throw": {}}` on a character and dynamic bodies
//! about (`body.add`). From then on:
//!
//! - A press of `interact` ([`crate::Input::interact`]) with nothing in the hands takes the
//!   nearest dynamic body the character reaches and faces that is light enough
//!   ([`Sim::pick_up`]); with a body in the hands it puts it down where it is
//!   ([`Sim::put_down`]). An `interactable` in reach comes first: a door, a lootable body, a
//!   vehicle with seats.
//! - While it holds one, the primary action ([`crate::Input::fire`]) charges a throw, a tick
//!   at a time up to the block's `charge_s`, and letting go throws the body along the look,
//!   raised by the block's `up_bias_deg`, at the block's speed for that charge
//!   ([`Sim::throw_body`]). While it holds a body its launcher fires nothing, as on a vault.
//! - `body.pick_up`, `body.put_down` and `body.throw` are the commands: the same, with a named
//!   body and a sentence for every refusal.
//!
//! **In the hands** the body is a dynamic body still, where the document puts it, but it meets
//! nothing and its velocity is 0: every tick, after the physics stepped, it is put back in
//! front of the character ([`HOLD_AHEAD_M`] beyond its capsule, [`HOLD_BELOW_EYE_M`] under its
//! eye), where it stays until it leaves. It follows from where the character stands, so nothing
//! of its place is stored.
//!
//! **A fumble** (`Throw::drop_on_jump`, `Throw::drop_on_bump_mps`): the tick a carrier's jump
//! begins it lets go, and a carrier that another character charges lets go too
//! ([`Sim::fumbles`]): a bump is another character that asks to move at the block's speed or
//! more on a course towards the carrier and touches its capsule or the body in its hands.
//! Characters do not collide with each other, so a bump is read from where they stand and
//! what their inputs ask for, not from what the collision says; only the charger's motion
//! counts, so a carrier that runs into somebody keeps what it holds. Either way the body
//! leaves the hands where it is, as a put down, and the `put_down` event says so.
//!
//! **What is stored** is [`Sim::holding`]: per character that holds one, the body, how many
//! ticks the primary action has been held and whether it is held now. It is part of the state
//! hash only while anybody holds a body, so a world where nobody ever does hashes as it did
//! before the mechanism existed.
//!
//! **The arc** ([`arc`]) is what a HUD's `arc` widget draws: where a body thrown now would go,
//! tick by tick as the physics integrates a free body (semi-implicit Euler: the velocity takes
//! gravity first, the position takes the velocity after), until it would meet the ground.

use gamecraft_math::Portable;
use gamecraft_world::{CarryStyle, Entity, EntityId, Throw};
use serde::Serialize;

use crate::sorted_has;

use crate::events::EventKind;
use crate::physics::{Groups, Pose, SUBSTEPS, Velocity};
use crate::{DT, GRAVITY_MPS2, Sim, SimError, TICK_HZ};

/// How far the near face of the body in the hands is ahead of the character's capsule,
/// metres: where the arms hold it ([`Carry`]; a mannequin's wrists reach about half a metre
/// before its chest). Until 2026-12-19 it was 0.25, measured from the smallest ball round
/// the body's collider: a crate then hung further than the arms reach, and the hands of
/// its carry pose could not come near it.
pub const HOLD_AHEAD_M: f64 = 0.10;
/// How far the near face of an item that is let go of (dropped or thrown from a slot, never
/// in the hands as a body: `crate::loose`) is put ahead of the character's capsule, metres,
/// by the radius of the smallest ball round it: at arm's length, where it appears. A body
/// taken in the hands hangs nearer ([`HOLD_AHEAD_M`]). 0.25 as the hand point was before
/// 2026-12-19, kept so that the item-tumble scenario's pins stand.
pub const LET_GO_AHEAD_M: f64 = 0.25;
/// How far the body in the hands is under the eye, metres: at the chest of a standing
/// character.
pub const HOLD_BELOW_EYE_M: f64 = 0.4;
/// The least height of the body in the hands over the feet, metres: a prone character holds
/// it just over the ground, not under it.
pub const HOLD_LOWEST_M: f64 = 0.15;
/// Most ticks a throw is charged after it is full: none more are counted.
pub const CHARGE_MAX_TICKS: u32 = 600;
/// The steeped a throw looks up or down, degrees: it always leaves the thrower.
pub const THROW_PITCH_MAX_DEG: f64 = 89.0;
/// How far the dots of an arc are apart, metres along it.
pub const ARC_STEP_M: f64 = 0.3;
/// Most dots an arc has: 128 at 0.3 m is 38 m of flight, a throw by hand and far over.
pub const ARC_MAX_POINTS: usize = 128;
/// Longest flight an arc shows, seconds.
pub const ARC_MAX_S: f64 = 5.0;
/// How far apart the capsules of two characters may be and still count as touching for a
/// bump, metres.
pub const BUMP_TOUCH_M: f64 = 0.05;
/// How far apart in height the feet of a charger and those of the carrier may be and still
/// count as a bump, metres: one standing on the other's shoulders is not run into.
pub const BUMP_WITHIN_M: f64 = 1.0;

/// Cosine of the widest angle, 45 degrees, between a character's facing and the direction to
/// a body it takes.
const FACING_COS: f64 = core::f64::consts::FRAC_1_SQRT_2;

/// What the simulation keeps of a body in a character's hands: state of a playing world,
/// hashed while there is any ([`Sim::holding`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Holding {
    /// The body.
    pub(crate) body: EntityId,
    /// How many ticks the primary action has been held since the charge began.
    pub(crate) ticks: u32,
    /// Whether the primary action was held at the last tick: the tick it is not, the body is
    /// thrown.
    pub(crate) charging: bool,
    /// The radius of the smallest ball round the body's collider, metres: how far its centre
    /// is kept from what it is put against, and where an arc ends.
    pub(crate) extent_m: f64,
    /// The collision layers the body had before it was taken: what it gets back when it
    /// leaves the hands.
    pub(crate) groups: Groups,
}

/// What a character holds in its hands, as [`Sim::holding`] answers and `sim.state` reports.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Held {
    /// The body.
    pub body: EntityId,
    /// How many ticks the primary action has been held: the charge, counted.
    pub ticks: u32,
    /// How far the throw is charged, 0 to 1.
    pub charge: f64,
    /// The speed the body would leave with now, metres per second.
    pub speed_mps: f64,
    /// The direction the body would leave in: the look, raised by the block's bias.
    pub direction: [f64; 3],
}

/// What a character carries in its hands and how, as [`Sim::carry`] answers, `sim.state`
/// reports and a host hands over for the picture: the body, the way it is carried and where
/// the simulation puts it, in the character's own frame (the origin under its feet, x its
/// right, y up, z its back; turned as the entity is, not as its head looks). A read: nothing
/// of it is state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Carry {
    /// The body.
    pub body: EntityId,
    /// In one hand or in both: the body's `carry`, else the way for what it is
    /// ([`CarryStyle::by_default`]).
    pub style: CarryStyle,
    /// The centre of the body's collider ([`hand_point`]), metres in the character's frame.
    pub point: [f64; 3],
    /// How far the body reaches from that centre along the character's right, up and back
    /// axes, metres: where its faces are, for the hands. The ball's radius for a shape with
    /// no corners.
    pub half: [f64; 3],
}

/// The body in the hands of a character, as [`Sim::held`] works it out: its centre in the
/// world, and about that centre in the character's own frame.
struct HeldAt {
    /// The centre of its collider, world metres ([`hand_point`]).
    point: [f64; 3],
    /// The same centre in the character's frame (x right, y up, z back, the origin under its
    /// feet).
    in_frame: [f64; 3],
    /// How far the body reaches from it along the character's right, up and back, metres.
    half: [f64; 3],
}

/// What a throw did, as [`Sim::throw_body`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Thrown {
    /// Who threw.
    pub who: EntityId,
    /// The body.
    pub body: EntityId,
    /// Where it left the hands: the centre of its collider, world metres.
    pub from: [f64; 3],
    /// Its velocity, world metres per second: the thrower's own motion included.
    pub velocity: [f64; 3],
    /// How fast that is, metres per second.
    pub speed_mps: f64,
}

/// How many ticks the primary action is held for a full charge: the block's `charge_s` at the
/// simulation's rate, at least 1 and at most [`CHARGE_MAX_TICKS`].
pub fn charge_ticks(throw: &Throw) -> u32 {
    let ticks = (throw.full_charge_s() * f64::from(TICK_HZ)).round();
    if ticks.is_finite() {
        (ticks.max(1.0) as u32).min(CHARGE_MAX_TICKS)
    } else {
        1
    }
}

/// The charge, 0 to 1, after `held` ticks of the primary action out of `charge_ticks` for a
/// full one.
pub fn charge_after(held: u32, charge_ticks: u32) -> f64 {
    let full = u32::max(charge_ticks, 1);
    (f64::from(held.min(full)) / f64::from(full)).clamp(0.0, 1.0)
}

/// Where a body in the hands has its centre: ahead of the character along `forward` (the
/// horizontal way it looks) by its capsule's radius, `ahead_m` ([`HOLD_AHEAD_M`] for a body
/// taken in the hands, [`LET_GO_AHEAD_M`] for an item let go of) and the body's own reach
/// towards the character (`extent_m`: how far its collider reaches along `forward`, as it is
/// turned; the radius of the smallest ball round it for one that is not known), and
/// [`HOLD_BELOW_EYE_M`] under its eye but [`HOLD_LOWEST_M`] over its feet.
pub fn hand_point(
    eye: [f64; 3],
    feet_y: f64,
    forward: [f64; 3],
    capsule_radius_m: f64,
    ahead_m: f64,
    extent_m: f64,
) -> [f64; 3] {
    let ahead = (capsule_radius_m + ahead_m + extent_m).max(0.0);
    let height = (eye[1] - HOLD_BELOW_EYE_M).max(feet_y + HOLD_LOWEST_M);
    [
        eye[0] + forward[0] * ahead,
        height,
        eye[2] + forward[2] * ahead,
    ]
}

/// The direction a throw leaves in: the look (yaw counter-clockwise from north, pitch up from
/// level, both degrees) raised by `up_bias_deg`, never steeper than
/// [`THROW_PITCH_MAX_DEG`] either way.
pub fn direction(yaw_deg: f64, pitch_deg: f64, up_bias_deg: f64) -> [f64; 3] {
    let bias = if up_bias_deg.is_finite() {
        up_bias_deg.max(0.0)
    } else {
        0.0
    };
    let pitch = (pitch_deg + bias).clamp(-THROW_PITCH_MAX_DEG, THROW_PITCH_MAX_DEG);
    crate::combat::aim_direction(yaw_deg, pitch)
}

/// Where a body thrown now goes: its centre tick by tick, as the physics moves a free body
/// (gravity first, then the position by the velocity after it), from `from` at `velocity`,
/// resampled every [`ARC_STEP_M`] metres and at most [`ARC_MAX_POINTS`] points, starting at
/// `from`. The arc ends where the body would meet the ground: where its centre comes
/// `extent_m` over the height `ground` gives at that point (`None`: no ground there), or
/// after [`ARC_MAX_S`] seconds. A point that is not finite ends it. Never empty: `from` is
/// a point.
pub fn arc(
    from: [f64; 3],
    velocity: [f64; 3],
    extent_m: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Vec<[f64; 3]> {
    let fine = flight(from, velocity, extent_m, ground);
    resample(from, &fine, ARC_STEP_M, ARC_MAX_POINTS)
}

/// The flight as the physics moves a free body: [`crate::physics::SUBSTEPS`] steps of a tick,
/// each gravity first and then the place by the velocity after it (semi-implicit Euler), one
/// point a step, until the body would meet the ground ([`arc`] says how) or
/// [`ARC_MAX_S`] seconds are gone. A point that is not finite ends it.
fn flight(
    from: [f64; 3],
    velocity: [f64; 3],
    extent_m: f64,
    ground: &dyn Fn(f64, f64) -> Option<f64>,
) -> Vec<[f64; 3]> {
    if !from.iter().chain(&velocity).all(|v| v.is_finite()) {
        return Vec::new();
    }
    let extent = if extent_m.is_finite() {
        extent_m.max(0.0)
    } else {
        0.0
    };
    let steps = DT / SUBSTEPS as f64;
    let g = GRAVITY_MPS2 * steps;
    let mut falling = velocity[1];
    let mut at = from;
    let mut fine: Vec<[f64; 3]> = Vec::new();
    for _ in 0..(ARC_MAX_S * f64::from(TICK_HZ) * SUBSTEPS as f64) as usize {
        falling -= g;
        at = [
            at[0] + velocity[0] * steps,
            at[1] + falling * steps,
            at[2] + velocity[2] * steps,
        ];
        if !at.iter().all(|v| v.is_finite()) {
            break;
        }
        // The height the centre may sink to at this point: the ground's, and the body's
        // extent over it.
        let floor = ground(at[0], at[2]).map(|height| height + extent);
        match (floor, fine.last().copied()) {
            (Some(floor), Some(before)) if at[1] <= floor => {
                // It would meet the ground between the two steps: where the way crosses
                // the floor, linearly between them.
                let above = before[1] - floor;
                let below = floor - at[1];
                let share = if above + below > 0.0 {
                    above / (above + below)
                } else {
                    0.0
                };
                fine.push([
                    before[0] + (at[0] - before[0]) * share,
                    floor,
                    before[2] + (at[2] - before[2]) * share,
                ]);
                break;
            }
            _ => fine.push(at),
        }
    }
    fine
}

/// The points of `fine` (a way that starts at `from`) every `step_m` metres along it, the
/// first at `from` and the last where the way ends, at most `max` points.
fn resample(from: [f64; 3], fine: &[[f64; 3]], step_m: f64, max: usize) -> Vec<[f64; 3]> {
    let mut points = vec![from];
    if fine.is_empty() || max < 2 {
        return points;
    }
    let step = if step_m.is_finite() && step_m > 0.0 {
        step_m
    } else {
        ARC_STEP_M
    };
    // The way walked so far ends at `previous`, `walked` metres from the start; the next dot
    // is `next` metres from the start.
    let mut previous = from;
    let mut walked = 0.0;
    let mut next = step;
    for &point in fine {
        let (dx, dy, dz) = (
            point[0] - previous[0],
            point[1] - previous[1],
            point[2] - previous[2],
        );
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        if length.is_finite() && length > 0.0 {
            while walked + length >= next && points.len() < max {
                let share = (next - walked) / length;
                points.push([
                    previous[0] + dx * share,
                    previous[1] + dy * share,
                    previous[2] + dz * share,
                ]);
                next += step;
            }
            walked += length;
        }
        previous = point;
        if points.len() >= max {
            break;
        }
    }
    // The end of the way is a dot of its own, when it is not one already.
    if let Some(&last) = fine.last()
        && points.len() < max
        && points.last().is_none_or(|dot| *dot != last)
    {
        points.push(last);
    }
    points
}

/// The sentence of a character that cannot take a body in its hands, or of a body that cannot
/// be taken: [`SimError::Throw`].
fn refused(why: impl std::fmt::Display) -> SimError {
    SimError::Throw(why.to_string())
}

impl Sim {
    /// What the character `who` holds in its hands and how far its throw is charged; `None`
    /// while its hands are empty, for an entity that is no character and while nothing plays.
    pub fn holding(&self, who: EntityId) -> Option<Held> {
        let kept = self.holding.get(&who)?;
        let throw = self.world.entity(who).and_then(Entity::character)?.throw?;
        let charge = kept.charge(&throw);
        let speed_mps = throw.speed_mps(charge);
        Some(Held {
            body: kept.body,
            ticks: kept.ticks,
            charge,
            speed_mps,
            direction: self.throw_direction(who)?,
        })
    }

    /// Every character that holds a body, in id order, with what [`Sim::holding`] says of it.
    pub fn holdings(&self) -> impl Iterator<Item = (EntityId, Held)> + '_ {
        self.holding
            .keys()
            .copied()
            .filter_map(|who| Some((who, self.holding(who)?)))
    }

    /// The character in whose hands the rigid body `body` is; `None` while it is in nobody's.
    pub fn holder_of(&self, body: EntityId) -> Option<EntityId> {
        self.holding
            .iter()
            .find(|(_, kept)| kept.body == body)
            .map(|(who, _)| *who)
    }

    /// What the character `who` carries in its hands and how ([`Carry`]): `None` while its
    /// hands are empty, for an entity that is no character, for a body the physics no longer
    /// knows, and while nothing plays. The body is carried as its `carry` says, else as its
    /// mass and its extent ask. A read.
    pub fn carry(&self, who: EntityId) -> Option<Carry> {
        let kept = self.holding.get(&who).copied()?;
        let held = self.held(who, &kept)?;
        let target = self.world.entity(kept.body)?;
        let spec = crate::colliders::dynamic(&self.world, target).ok()?;
        let extent = crate::colliders::bounding_radius(&spec.shape);
        let style = target.body().map_or_else(
            || CarryStyle::by_default(spec.mass_kg, extent),
            |body| body.carry_style(spec.mass_kg, extent),
        );
        Some(Carry {
            body: kept.body,
            style,
            point: held.in_frame,
            half: held.half,
        })
    }

    /// The rigid body `who` would take in its hands now: the nearest (the lowest id on a tie)
    /// dynamic body it reaches and faces that is light enough for its `throw` block and free
    /// to be taken (not in another's hands, not held by a joint, not a vehicle); `None` when
    /// it is no character, has no `throw` block, or nothing is in reach. A read.
    pub fn reachable_body(&self, who: EntityId) -> Option<EntityId> {
        let character = self.throw_character(who).ok()?;
        let posture = self.posture_or_default(who);
        let mut best: Option<(f64, EntityId)> = None;
        for &body in self
            .rigids
            .iter()
            .filter(|&&body| self.holder_of(body).is_none())
        {
            let Ok(distance) = self.reach_of(who, &posture, body, character) else {
                continue;
            };
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, body));
            }
        }
        best.map(|(_, body)| body)
    }

    /// Takes the rigid body `body` in the hands of the character `who`; left out, the body
    /// [`Sim::reachable_body`] names, and `Ok(false)` when there is none. A character takes a
    /// body when it is on its feet (not down, not seated, not swimming), has a `throw` block,
    /// holds nothing yet, and the body is a dynamic body that is light enough, free, within
    /// its reach and in front of it. Every refusal is a sentence naming the mass and the
    /// limit, the distance and the reach, or what stands in the way ([`SimError::Throw`]).
    pub fn pick_up(&mut self, who: EntityId, body: Option<EntityId>) -> Result<bool, SimError> {
        let throw = *self.throw_character(who)?;
        let body = match body {
            Some(body) => body,
            None => match self.reachable_body(who) {
                Some(body) => body,
                None => return Ok(false),
            },
        };
        let event = self.take(who, &throw, body)?;
        self.push_event(self.tick.saturating_add(1), event);
        Ok(true)
    }

    /// The body `body` leaves the hands it is in, where it is, with no speed: put down. It
    /// meets the world again from the next tick and falls if nothing is under it. A sentence
    /// for a body in nobody's hands.
    pub fn put_down(&mut self, body: EntityId) -> Result<EntityId, SimError> {
        let who = self
            .holder_of(body)
            .ok_or_else(|| refused(format!("entity {body} is in nobody's hands")))?;
        let event = self.let_go(who);
        self.push_event(self.tick.saturating_add(1), event);
        Ok(who)
    }

    /// Throws the body `body` out of the hands it is in, along the holder's look, at the
    /// holder's `throw` speed for `charge` (0 to 1; left out: a full throw). It meets the
    /// world again from the next tick. A sentence for a body in nobody's hands.
    pub fn throw_body(&mut self, body: EntityId, charge: Option<f64>) -> Result<Thrown, SimError> {
        let (who, kept) = self
            .holding
            .iter()
            .find(|(_, kept)| kept.body == body)
            .map(|(who, kept)| (*who, *kept))
            .ok_or_else(|| refused(format!("entity {body} is in nobody's hands")))?;
        let charge = match charge {
            Some(charge) if charge.is_finite() => charge.clamp(0.0, 1.0),
            Some(_) => 0.0,
            None => 1.0,
        };
        let thrown = self.throw_held(who, kept, charge);
        let event = EventKind::Thrown {
            who,
            target: body,
            speed_mps: thrown.speed_mps,
        };
        self.push_event(self.tick.saturating_add(1), event);
        Ok(thrown)
    }

    /// The primary action of the character `who` this tick, `on` while it is held: with a
    /// body in the hands the hold charges the throw a tick at a time, and the tick it is let
    /// go the body is thrown. The event of a throw, `None` otherwise.
    pub(crate) fn hold_tick(&mut self, who: EntityId, on: bool) -> Option<EventKind> {
        let kept = self.holding.get(&who).copied()?;
        if on {
            if let Some(kept) = self.holding.get_mut(&who) {
                kept.charging = true;
                kept.ticks = kept.ticks.saturating_add(1).min(CHARGE_MAX_TICKS);
            }
            return None;
        }
        if !kept.charging {
            return None;
        }
        let throw = self
            .world
            .entity(who)
            .and_then(Entity::character)
            .and_then(|character| character.throw)?;
        let thrown = self.throw_held(who, kept, kept.charge(&throw));
        Some(EventKind::Thrown {
            who,
            target: kept.body,
            speed_mps: thrown.speed_mps,
        })
    }

    /// A press of `interact` by the character `who`: with a body in its hands it puts it down,
    /// with none it takes the nearest body it may ([`Sim::reachable_body`]). What happened;
    /// `None` when nothing was in reach or the character takes no body at all.
    pub(crate) fn press_hold(&mut self, who: EntityId) -> Option<EventKind> {
        if self.holding.contains_key(&who) {
            return Some(self.let_go(who));
        }
        let throw = *self.throw_character(who).ok()?;
        let body = self.reachable_body(who)?;
        match self.take(who, &throw, body) {
            Ok(event) => Some(event),
            Err(why) => {
                self.problem(why.to_string());
                None
            }
        }
    }

    /// The carriers that let go of what they hold this tick because they jumped or were run
    /// into, when their `throw` block says so ([`gamecraft_world::Throw::drops_on_jump`],
    /// [`gamecraft_world::Throw::bump_mps`]): `jumped` are the characters whose jump begins
    /// this tick. A bump is another character that asks to move at the block's speed or more
    /// on a course towards the carrier and touches it: its capsule, or the body in its hands
    /// ([`Sim::bumped`]). The `put_down` events, in id order of the carriers. A carrier with
    /// nothing to fumble over costs nothing: the holders are read first.
    pub(crate) fn fumbles(&mut self, jumped: &[EntityId]) -> Vec<EventKind> {
        let carriers: Vec<(EntityId, bool, Option<f64>)> = self
            .holding
            .keys()
            .filter_map(|who| {
                let throw = self
                    .world
                    .entity(*who)
                    .and_then(Entity::character)
                    .and_then(|character| character.throw)?;
                let on_jump = throw.drops_on_jump();
                let on_bump = throw.bump_mps();
                (on_jump || on_bump.is_some()).then_some((*who, on_jump, on_bump))
            })
            .collect();
        let mut events = Vec::with_capacity(carriers.len());
        for (who, on_jump, on_bump) in carriers {
            let by_jump = on_jump && jumped.contains(&who);
            let by_bump = on_bump.is_some_and(|limit| self.bumped(who, limit));
            if by_jump || by_bump {
                events.push(self.let_go(who));
            }
        }
        events
    }

    /// The discs a charge at the character `who` can meet, each with its radius: its own
    /// capsule, and the ball round the body in its hands, where it holds it. `None` for
    /// anything but a character.
    fn bump_discs(&self, who: EntityId) -> Option<Vec<([f64; 3], f64)>> {
        let entity = self.world.entity(who)?;
        let radius = entity.character()?.radius_m;
        let mut discs = vec![(entity.position, radius)];
        if let Some(kept) = self.holding.get(&who)
            && let Some(held) = self.world.entity(kept.body)
            && let Ok(spec) = crate::colliders::dynamic(&self.world, held)
        {
            discs.push((
                held.position,
                crate::colliders::bounding_radius(&spec.shape),
            ));
        }
        Some(discs)
    }

    /// Whether another character touches the character `who`, on its level, and asks to move
    /// towards it at `limit` metres per second or more: its input's own course and speed
    /// ([`crate::motion::wanted_velocity`]), so a charge that is pressed against what it met
    /// goes on counting and one that runs by does not. Only the other's motion counts: a
    /// carrier that runs into somebody keeps what it holds. The first such in id order says
    /// yes.
    fn bumped(&self, who: EntityId, limit: f64) -> bool {
        let Some(feet) = self.world.entity(who).map(|entity| entity.position[1]) else {
            return false;
        };
        let Some(discs) = self.bump_discs(who) else {
            return false;
        };
        self.bodies
            .keys()
            .filter(|other| **other != who)
            .any(|other| {
                let Some((at, radius, course)) = self.charge_of(*other) else {
                    return false;
                };
                let speed = (course.0 * course.0 + course.1 * course.1).sqrt();
                if !speed.is_finite() || speed < limit || (at[1] - feet).abs() > BUMP_WITHIN_M {
                    return false;
                }
                discs.iter().any(|(centre, disc_radius)| {
                    let (dx, dz) = (centre[0] - at[0], centre[2] - at[2]);
                    let apart = (dx * dx + dz * dz).sqrt();
                    if !apart.is_finite() || apart > radius + disc_radius + BUMP_TOUCH_M {
                        return false;
                    }
                    // One on top of the other: any way it moves is towards it.
                    apart < 1e-9 || (course.0 * dx + course.1 * dz) / apart >= limit
                })
            })
    }

    /// Where the capsule of the character `id` stands (its entity's position), its radius, and
    /// the horizontal velocity its input asks for this tick, as the step left them; `None`
    /// for anything but a character (and no course for one that is down, which takes no input).
    fn charge_of(&self, id: EntityId) -> Option<([f64; 3], f64, (f64, f64))> {
        let entity = self.world.entity(id)?;
        let character = entity.character()?;
        let course = match self.inputs.get(&id) {
            Some(input) if !entity.is_down() => {
                let body = self.bodies.get(&id);
                crate::motion::wanted_velocity(
                    input,
                    character,
                    &body.map_or_else(crate::Posture::default, |body| body.posture),
                    body.map_or_else(|| f64::NAN, |body| body.limbs.speed_share()),
                    None,
                )
            }
            _ => (0.0, 0.0),
        };
        Some((entity.position, character.radius_m, course))
    }

    /// Ends what cannot go on: a body in the hands of a character that is no character any
    /// longer, has no `throw` block, is down, seated or swimming, or a body that is gone, is
    /// no dynamic body any longer, or got a joint or became a vehicle. Each leaves the hands
    /// where it is, with the layers it had. The `put_down` events, in id order of the
    /// characters that still exist.
    pub(crate) fn keep_holdings(&mut self) -> Vec<EventKind> {
        let broken: Vec<(EntityId, Holding)> = self
            .holding
            .iter()
            .filter(|(who, kept)| !self.holds_on(**who, kept))
            .map(|(who, kept)| (*who, *kept))
            .collect();
        let mut events = Vec::with_capacity(broken.len());
        for (who, kept) in broken {
            self.holding.remove(&who);
            if let Err(why) = self.free(&kept) {
                self.problem(why.to_string());
            }
            // A character that is gone has nothing said of it.
            if self.world.entity(who).is_some() {
                events.push(EventKind::PutDown {
                    who,
                    target: kept.body,
                });
            }
        }
        events
    }

    /// Puts every held body back in front of its holder, after the physics stepped: where it
    /// was put at the pick-up and follows the character from.
    pub(crate) fn place_holdings(&mut self) {
        let holders: Vec<EntityId> = self.holding.keys().copied().collect();
        for who in holders {
            if let Err(why) = self.place_in_hands(who) {
                self.problem(why.to_string());
            }
        }
    }

    /// Whether `who` can go on holding `kept` as both are now.
    fn holds_on(&self, who: EntityId, kept: &Holding) -> bool {
        if self.throw_character(who).is_err() {
            return false;
        }
        let Some(body) = self.world.entity(kept.body) else {
            return false;
        };
        self.physics.is_dynamic(kept.body) == Some(true)
            && body.body().is_some()
            && body.joint().is_none()
            && !sorted_has(&self.joints, kept.body)
            && body.vehicle().is_none()
    }

    /// The character of `who` as one that can take a body: it has a `character` with a
    /// `throw` block, and it is on its feet. A copy of the block, or the sentence.
    fn throw_character(&self, who: EntityId) -> Result<&Throw, SimError> {
        let Some(entity) = self.world.entity(who) else {
            return Err(SimError::NoEntity(who));
        };
        let Some(character) = entity.character() else {
            return Err(refused(format!(
                "entity {who} has no `character` component, so it takes no body in its hands"
            )));
        };
        let Some(throw) = character.throw.as_ref() else {
            return Err(refused(format!(
                "entity {who} has no `throw` block on its `character` component, so it takes no \
                 body in its hands; add one with entity.set ({{\"throw\": {{}}}} is the \
                 engine's defaults)"
            )));
        };
        if entity.is_down() {
            return Err(refused(format!(
                "entity {who} is down and takes nothing in its hands"
            )));
        }
        if let Some(body) = self.bodies.get(&who) {
            if body.seated.is_some() {
                return Err(refused(format!(
                    "entity {who} is seated in a vehicle and takes nothing in its hands"
                )));
            }
            if body.swimming {
                return Err(refused(format!(
                    "entity {who} swims and takes nothing in its hands"
                )));
            }
        }
        if let Some(kept) = self.dragging.get(&who) {
            return Err(refused(format!(
                "entity {who} drags entity {kept}, a body that is down, and its hands are on \
                 it; let go first (body.release, or a press of grab)"
            )));
        }
        Ok(throw)
    }

    /// The distance from the eye of the character `who` to the dynamic body `body`, when the
    /// character reaches and faces it and the body may be taken; else the sentence that says
    /// why not.
    fn reach_of(
        &self,
        who: EntityId,
        posture: &crate::Posture,
        body: EntityId,
        throw: &Throw,
    ) -> Result<f64, String> {
        let Some(holder) = self.world.entity(who) else {
            return Err(format!("no entity {who} in the running world"));
        };
        let Some(target) = self.world.entity(body) else {
            return Err(format!("no entity {body} in the running world"));
        };
        if self.physics.is_dynamic(body) != Some(true) {
            return Err(format!(
                "entity {body} has no rigid body in the physics world; a character takes a \
                 dynamic body, which has a `body` component (body.add)"
            ));
        }
        if target.joint().is_some() || sorted_has(&self.joints, body) {
            return Err(format!(
                "entity {body} has a joint holding it, so it cannot be taken in its hands"
            ));
        }
        if target.vehicle().is_some() {
            return Err(format!(
                "entity {body} is a vehicle and is not taken in its hands"
            ));
        }
        let spec = match crate::colliders::dynamic(&self.world, target) {
            Ok(spec) => spec,
            Err(why) => return Err(why.to_string()),
        };
        let limit = throw.mass_limit_kg();
        if !(spec.mass_kg.is_finite() && spec.mass_kg >= 0.0 && spec.mass_kg <= limit) {
            return Err(format!(
                "entity {body} has a mass of {} kg, over the {limit} kg entity {who} takes in \
                 its hands (character.throw.max_mass_kg); give a lighter body or raise the \
                 limit",
                sentence_number(spec.mass_kg)
            ));
        }
        let extent = crate::colliders::bounding_radius(&spec.shape);
        let Some(character) = holder.character() else {
            return Err(format!("entity {who} has no `character` component"));
        };
        let eye = posture.eye(holder.position, holder.rotation_y_deg, character);
        let [tx, ty, tz] = target.position;
        let (dx, dy, dz) = (tx - eye[0], ty - eye[1], tz - eye[2]);
        let horizontal = (dx * dx + dz * dz).sqrt();
        let distance = (horizontal * horizontal + dy * dy).sqrt();
        let reach = character
            .reach_m
            .unwrap_or(gamecraft_world::REACH_DEFAULT_M);
        if !(distance.is_finite() && distance - extent <= reach) {
            return Err(format!(
                "entity {body} is {} m from the eye of entity {who}, over its reach of {reach} m \
                 (character.reach_m); walk up to it",
                sentence_number((distance - extent).max(0.0))
            ));
        }
        let forward = gamecraft_math::yaw_forward(crate::stance::look_yaw_deg(
            holder.rotation_y_deg,
            posture,
        ));
        if horizontal > 1e-9 {
            let cos = (forward.x * dx + forward.z * dz) / horizontal;
            if !(cos.is_finite() && cos >= FACING_COS) {
                return Err(format!(
                    "entity {body} is not in front of entity {who}; turn towards it"
                ));
            }
        }
        Ok(distance)
    }

    /// Takes `body` into the hands of `who`, which can hold (a copy of its block in
    /// `character`): every refusal first, then the body meets nothing from now on and is put
    /// in front of the character at once. The event.
    fn take(
        &mut self,
        who: EntityId,
        throw: &Throw,
        body: EntityId,
    ) -> Result<EventKind, SimError> {
        if let Some(kept) = self.holding.get(&who) {
            return Err(refused(format!(
                "entity {who} already holds entity {} in its hands; put it down first \
                 (body.put_down, or a press of interact)",
                kept.body
            )));
        }
        if let Some(other) = self.holder_of(body) {
            return Err(refused(format!(
                "entity {body} is already in the hands of entity {other}"
            )));
        }
        let posture = self.posture_or_default(who);
        self.reach_of(who, &posture, body, throw).map_err(refused)?;
        let Some(target) = self.world.entity(body) else {
            return Err(SimError::NoEntity(body));
        };
        let extent = crate::colliders::dynamic(&self.world, target)
            .map(|spec| crate::colliders::bounding_radius(&spec.shape))
            .unwrap_or(0.0);
        let groups = self.physics.hold(body)?;
        self.holding.insert(
            who,
            Holding {
                body,
                ticks: 0,
                charging: false,
                extent_m: extent,
                groups,
            },
        );
        self.place_in_hands(who)?;
        Ok(EventKind::PickedUp { who, target: body })
    }

    /// Puts the body in the hands of `who` where [`hand_point`] says: its collider's centre
    /// there, turned as it was, at rest. Written into its entity at once.
    fn place_in_hands(&mut self, who: EntityId) -> Result<(), SimError> {
        let Some(kept) = self.holding.get(&who).copied() else {
            return Ok(());
        };
        let body = kept.body;
        let Some(point) = self.hand_centre(who) else {
            return Err(refused(format!(
                "the hands of entity {who} are not at a finite place in the world"
            )));
        };
        let pose = self.physics.pose(body)?;
        let at = self.collider_offset(body, pose.rotation);
        let pose = Pose {
            position: [point[0] - at[0], point[1] - at[1], point[2] - at[2]],
            rotation: pose.rotation,
        };
        self.physics.teleport(body, pose)?;
        self.physics.set_velocity(body, Velocity::ZERO)?;
        if crate::in_the_world(&pose) {
            self.write_pose(body, pose);
        }
        Ok(())
    }

    /// Where the body in the hands of `who` has its centre now ([`hand_point`]); `None` for
    /// a character that is gone, that holds nothing, or a place that is not finite.
    pub(crate) fn hand_centre(&self, who: EntityId) -> Option<[f64; 3]> {
        let kept = self.holding.get(&who).copied()?;
        Some(self.held(who, &kept)?.point)
    }

    /// Where a body that reaches `towards_m` towards the character along the look, its near
    /// face `ahead_m` beyond the capsule, would have its centre in the hands of `who` now
    /// ([`hand_point`]): a body about to be put there, or an item let go of. `None` for a
    /// character that is gone or is no character, or a place that is not finite.
    pub(crate) fn hand_point_of(
        &self,
        who: EntityId,
        ahead_m: f64,
        towards_m: f64,
    ) -> Option<[f64; 3]> {
        let entity = self.world.entity(who)?;
        let character = entity.character()?;
        let posture = self.posture_or_default(who);
        let eye = posture.eye(entity.position, entity.rotation_y_deg, character);
        let look = gamecraft_math::yaw_forward(crate::stance::look_yaw_deg(
            entity.rotation_y_deg,
            &posture,
        ));
        let point = hand_point(
            eye,
            entity.position[1],
            [look.x, 0.0, look.z],
            character.radius_m,
            ahead_m,
            towards_m,
        );
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    /// The body `who` holds ([`HeldAt`]): where [`hand_point`] puts its centre in the world,
    /// and the body about that centre in the character's own frame (the origin under its
    /// feet, x its right, y up, z its back, turned as the entity is). `None` for a character
    /// that is gone or is no character, for a body the physics no longer knows, and for a
    /// place that is not finite.
    fn held(&self, who: EntityId, kept: &Holding) -> Option<HeldAt> {
        let entity = self.world.entity(who)?;
        entity.character()?;
        let posture = self.posture_or_default(who);
        let look = gamecraft_math::yaw_forward(crate::stance::look_yaw_deg(
            entity.rotation_y_deg,
            &posture,
        ));
        let target = self.world.entity(kept.body)?;
        let turn = gamecraft_math::DQuat::from_array(self.physics.pose(kept.body).ok()?.rotation);
        // How far the body reaches along a direction of the world: its collider's reach
        // along the same direction in its own frame, as its turn takes it; the smallest ball
        // round it for a body whose collider cannot be read.
        let reach = |axis: gamecraft_math::DVec3| {
            crate::colliders::dynamic(&self.world, target)
                .map(|spec| crate::colliders::reach_along(&spec.shape, turn.inverse() * axis))
                .unwrap_or(kept.extent_m)
        };
        let forward = gamecraft_math::DVec3::new(look.x, 0.0, look.z);
        let point = self.hand_point_of(who, HOLD_AHEAD_M, reach(forward))?;
        // The character's right and its back, as its entity is turned (yaw 0 faces north, -z;
        // 90 turns counter-clockwise seen from above, to the west, -x: `yaw_forward`).
        let (sin, cos) = gamecraft_math::deg_to_rad(entity.rotation_y_deg).psin_cos();
        let right = gamecraft_math::DVec3::new(cos, 0.0, -sin);
        let back = gamecraft_math::DVec3::new(sin, 0.0, cos);
        let up = gamecraft_math::DVec3::Y;
        let d = gamecraft_math::DVec3::from_array(point)
            - gamecraft_math::DVec3::from_array(entity.position);
        let in_frame = [right.dot(d), d.y, back.dot(d)];
        let half = [reach(right), reach(up), reach(back)];
        if point
            .iter()
            .chain(&in_frame)
            .chain(&half)
            .all(|v| v.is_finite())
        {
            Some(HeldAt {
                point,
                in_frame,
                half,
            })
        } else {
            None
        }
    }

    /// The centre of the collider of the body `body` as the physics holds it.
    fn centre_of(&self, body: EntityId) -> [f64; 3] {
        self.physics
            .pose(body)
            .map(|pose| {
                let at = self.collider_offset(body, pose.rotation);
                [
                    pose.position[0] + at[0],
                    pose.position[1] + at[1],
                    pose.position[2] + at[2],
                ]
            })
            .unwrap_or([0.0; 3])
    }

    /// Where the collider of the body `body` sits from its base, turned as the body is (its
    /// `at` in the physics' frame): 0 for a body that cannot be read.
    fn collider_offset(&self, body: EntityId, rotation: [f64; 4]) -> [f64; 3] {
        let Some(entity) = self.world.entity(body) else {
            return [0.0; 3];
        };
        let Ok(spec) = crate::colliders::dynamic(&self.world, entity) else {
            return [0.0; 3];
        };
        let q = gamecraft_math::DQuat::from_array(rotation);
        let v: gamecraft_math::DVec3 = q * gamecraft_math::DVec3::from_array(spec.at);
        v.to_array()
    }

    /// Throws the body `kept` in the hands of `who` at `charge`: it leaves where it is drawn,
    /// along the look raised by the bias, at the block's speed and with the thrower's own
    /// motion. The holding ends.
    fn throw_held(&mut self, who: EntityId, kept: Holding, charge: f64) -> Thrown {
        let body = kept.body;
        self.holding.remove(&who);
        let speed = self
            .world
            .entity(who)
            .and_then(Entity::character)
            .and_then(|character| character.throw)
            .map_or(0.0, |throw| throw.speed_mps(charge));
        let direction = self.throw_direction(who).unwrap_or([0.0, 1.0, 0.0]);
        let own = self.bodies.get(&who).map_or([0.0; 3], |body| body.velocity);
        let velocity = [
            own[0] + direction[0] * speed,
            own[1] + direction[1] * speed,
            own[2] + direction[2] * speed,
        ];
        let speed_mps =
            (velocity[0] * velocity[0] + velocity[1] * velocity[1] + velocity[2] * velocity[2])
                .sqrt();
        // Where it leaves from: where the hands put it, as of this tick.
        let from = self
            .hand_centre(who)
            .unwrap_or_else(|| self.centre_of(body));
        // The hands let go: the body meets the world again, with the layers it had.
        if let Err(why) = self.free(&kept) {
            self.problem(why.to_string());
        }
        if let Err(why) = self.physics.set_velocity(
            body,
            Velocity {
                linear: velocity,
                angular: [0.0; 3],
            },
        ) {
            self.problem(why.to_string());
        }
        Thrown {
            who,
            body,
            from,
            velocity,
            speed_mps,
        }
    }

    /// The direction a body thrown by `who` leaves in now: the look raised by the block's
    /// bias.
    fn throw_direction(&self, who: EntityId) -> Option<[f64; 3]> {
        let yaw = self.looking_deg(who)?;
        let pitch = self.inputs.get(&who).map_or(0.0, |i| {
            if i.pitch_deg.is_finite() {
                i.pitch_deg
            } else {
                0.0
            }
        });
        let bias = self
            .world
            .entity(who)
            .and_then(Entity::character)
            .and_then(|c| c.throw)
            .map_or(0.0, |throw| throw.bias_deg());
        Some(direction(yaw, pitch, bias))
    }

    /// The body in the hands of `who` leaves them where it is, at rest: a put down. It meets
    /// the world again with the layers it had. The event.
    pub(crate) fn let_go(&mut self, who: EntityId) -> EventKind {
        let Some(kept) = self.holding.remove(&who) else {
            return EventKind::PutDown { who, target: who };
        };
        if let Err(why) = self.physics.set_velocity(kept.body, Velocity::ZERO) {
            self.problem(why.to_string());
        }
        if let Err(why) = self.free(&kept) {
            self.problem(why.to_string());
        }
        EventKind::PutDown {
            who,
            target: kept.body,
        }
    }

    /// A body that left the hands gets its collision layers back, when the physics still has
    /// it.
    fn free(&mut self, kept: &Holding) -> Result<(), SimError> {
        if self.physics.is_dynamic(kept.body) == Some(true) {
            self.physics.set_groups(kept.body, kept.groups)?;
            // A loose item is passed over by its mass again, as after a take-over.
            self.item_layers(kept.body);
        }
        Ok(())
    }

    /// Gives the held bodies their held layers again after every collider was given the
    /// layers its entity names now ([`Sim::re_layer`]): in the hands a body meets nothing,
    /// and what it will get back is what its entity names now.
    pub(crate) fn rehold(&mut self) {
        let holders: Vec<(EntityId, Holding)> = self
            .holding
            .iter()
            .map(|(who, kept)| (*who, *kept))
            .collect();
        for (who, mut kept) in holders {
            let Some(entity) = self.world.entity(kept.body) else {
                continue;
            };
            kept.groups = self.groups_of(entity);
            match self.physics.hold(kept.body) {
                Ok(_) => {
                    self.holding.insert(who, kept);
                }
                Err(why) => self.problem(why.to_string()),
            }
        }
    }

    /// The arc of the body in the hands of `who`: where it would go if it left now, as
    /// [`arc`] works it out from where it is put in the hands this tick, with the charge it
    /// has. `None` while `who` holds nothing.
    pub fn throw_arc(&self, who: EntityId) -> Option<Vec<[f64; 3]>> {
        let kept = self.holding.get(&who).copied()?;
        let held = self.holding(who)?;
        let from = self.hand_centre(who)?;
        let own = self.bodies.get(&who).map_or([0.0; 3], |body| body.velocity);
        let velocity = [
            own[0] + held.direction[0] * held.speed_mps,
            own[1] + held.direction[1] * held.speed_mps,
            own[2] + held.direction[2] * held.speed_mps,
        ];
        let heights = self.heights.as_deref();
        Some(arc(from, velocity, kept.extent_m, &|x, z| {
            heights.and_then(|field| field.height_at(x, z))
        }))
    }

    /// A sentence for a command that would move or drive a body that is in somebody's hands:
    /// throw it or put it down first.
    pub(crate) fn check_not_held(&self, body: EntityId) -> Result<(), SimError> {
        match self.holder_of(body) {
            Some(who) => Err(refused(format!(
                "entity {body} is in the hands of entity {who}; throw it (body.throw) or put \
                 it down (body.put_down) first"
            ))),
            None => Ok(()),
        }
    }
}

impl Holding {
    /// The charge, 0 to 1, for a block: how many ticks the action was held over how many make
    /// a full one.
    fn charge(&self, throw: &Throw) -> f64 {
        charge_after(self.ticks, charge_ticks(throw))
    }
}

pub(crate) fn sentence_number(value: f64) -> String {
    if !value.is_finite() {
        return "an unknown number of".to_string();
    }
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;
    use gamecraft_math::Portable;

    fn flat(_x: f64, _z: f64) -> Option<f64> {
        Some(0.0)
    }

    #[test]
    fn a_full_charge_is_the_block_s_seconds_of_ticks_and_never_none() {
        let mut throw = Throw::default();
        assert_eq!(charge_ticks(&throw), 60);
        throw.charge_s = Some(0.8);
        assert_eq!(charge_ticks(&throw), 48);
        throw.charge_s = Some(0.01);
        assert_eq!(charge_ticks(&throw), 1);
        throw.charge_s = Some(f64::NAN);
        assert_eq!(charge_ticks(&throw), 1);
        assert_eq!(charge_after(0, 48), 0.0);
        assert_eq!(charge_after(24, 48), 0.5);
        assert_eq!(charge_after(48, 48), 1.0);
        assert_eq!(charge_after(600, 48), 1.0);
        assert_eq!(charge_after(10, 0), 1.0);
    }

    #[test]
    fn the_hands_are_ahead_under_the_eye_and_never_under_the_ground() {
        let eye = [1.0, 1.65, 2.0];
        let point = hand_point(eye, 0.0, [1.0, 0.0, 0.0], 0.3, HOLD_AHEAD_M, 0.2);
        // The capsule's radius, the gap and the body's reach towards the character.
        assert_eq!(point, [1.0 + 0.3 + HOLD_AHEAD_M + 0.2, 1.25, 2.0]);
        // An item let go of appears at arm's length, as the hand point was before 2026-12-19.
        let point = hand_point(eye, 0.0, [1.0, 0.0, 0.0], 0.3, LET_GO_AHEAD_M, 0.2);
        assert_eq!(point, [1.0 + 0.75, 1.25, 2.0]);
        // A prone character's eye is low: the body stays just over its feet.
        let point = hand_point(
            [0.0, 0.3, 0.0],
            0.0,
            [0.0, 0.0, -1.0],
            0.3,
            HOLD_AHEAD_M,
            0.5,
        );
        assert_eq!(point, [0.0, HOLD_LOWEST_M, -(0.3 + HOLD_AHEAD_M + 0.5)]);
        // A NaN extent or radius gives a finite place: nothing ahead.
        let point = hand_point(eye, 0.0, [1.0, 0.0, 0.0], f64::NAN, HOLD_AHEAD_M, 0.2);
        assert_eq!(point, [1.0, 1.25, 2.0]);
    }

    #[test]
    fn the_throw_looks_up_by_the_bias_and_never_straight_up() {
        let level = direction(0.0, 0.0, 10.0);
        let (sin, cos) = gamecraft_math::deg_to_rad(10.0).psin_cos();
        assert!((level[1] - sin).abs() < 1e-12 && (level[2] + cos).abs() < 1e-12);
        let top = direction(0.0, 85.0, 10.0);
        let (sin, _) = gamecraft_math::deg_to_rad(THROW_PITCH_MAX_DEG).psin_cos();
        assert!((top[1] - sin).abs() < 1e-12);
        let down = direction(0.0, -80.0, 10.0);
        let (sin, _) = gamecraft_math::deg_to_rad(-70.0).psin_cos();
        assert!((down[1] - sin).abs() < 1e-12);
        // A bias that is not a number adds nothing.
        let plain = direction(0.0, 0.0, f64::NAN);
        assert_eq!(plain, crate::combat::aim_direction(0.0, 0.0));
    }

    #[test]
    fn the_arc_is_the_free_flight_tick_by_tick_and_ends_on_the_ground() {
        // A ball thrown level from a metre up at 6 m/s: closed form, semi-implicit Euler.
        let from = [0.0, 1.2, 0.0];
        let velocity = [0.0, 0.0, -6.0];
        let fine = flight(from, velocity, 0.2, &flat);
        assert!(!fine.is_empty());
        let last = fine.last().unwrap();
        // It falls 1 m (1.2 - 0.2) in about 0.45 s, so it lands about 2.7 m away.
        assert!((last[2] + 6.0 * 0.45).abs() < 0.2, "{last:?}");
        // The last point is where the ball's underside meets the ground, exactly.
        assert!((last[1] - 0.2).abs() < 1e-12, "{last:?}");
        // The first step is a substep of the tick: gravity first, so the place is one
        // step of the fallen velocity lower than level flight would put it.
        let step = DT / SUBSTEPS as f64;
        let first = fine[0];
        assert!((first[1] - (1.2 - GRAVITY_MPS2 * step * step)).abs() < 1e-12);
        assert!((first[2] + 6.0 * step).abs() < 1e-12);
        // The dots start where it leaves and are about every 0.3 m.
        let dots = arc(from, velocity, 0.2, &flat);
        assert_eq!(dots[0], from);
        assert!(dots.len() >= 8 && dots.len() <= ARC_MAX_POINTS, "{dots:?}");
        for pair in dots.windows(2).take(dots.len() - 2) {
            let gap = pair[1][0] - pair[0][0];
            let (dy, dz) = (pair[1][1] - pair[0][1], pair[1][2] - pair[0][2]);
            // The way between two dots is 0.3 m; the chord of a curved way is a little shorter.
            let length = (gap * gap + dy * dy + dz * dz).sqrt();
            assert!(
                length <= ARC_STEP_M + 1e-9 && length > ARC_STEP_M * 0.95,
                "{pair:?}"
            );
        }
        assert_eq!(*dots.last().unwrap(), *last);
    }

    #[test]
    fn an_arc_without_ground_ends_at_its_last_dot_and_a_bad_start_is_one_point() {
        let from = [0.0, 100.0, 0.0];
        // With no ground to end it, a falling body's way is longer than the most dots: the
        // arc ends at the last dot it may have, all finite.
        let dots = arc(from, [0.0, 0.0, -3.5], 0.2, &|_, _| None);
        assert_eq!(dots.len(), ARC_MAX_POINTS);
        let last = dots.last().unwrap();
        assert!(
            last[1] < 100.0 && last[1] > 0.0 && last[2] < -5.0,
            "{last:?}"
        );
        // The way is nearly straight at first: the chord is within two millimetres of it.
        let (dx, dy, dz) = (
            dots[1][0] - dots[0][0],
            dots[1][1] - dots[0][1],
            dots[1][2] - dots[0][2],
        );
        let chord = (dx * dx + dy * dy + dz * dz).sqrt();
        assert!((chord - ARC_STEP_M).abs() < 2e-3, "{chord}");
        // A start that is not a number is the one point there is.
        let none = arc([f64::NAN, 0.0, 0.0], [0.0; 3], 0.2, &flat);
        assert_eq!(none.len(), 1);
        // Straight down from a height: it lands, and the way down is dotted like any other.
        let still = arc([0.0, 5.0, 0.0], [0.0; 3], 0.2, &flat);
        assert!(still.len() >= 2, "{still:?}");
        let last = still.last().unwrap();
        assert!((last[1] - 0.2).abs() < 1e-12, "{last:?}");
    }

    #[test]
    fn a_number_as_a_sentence_gives_it() {
        assert_eq!(sentence_number(10.0), "10");
        assert_eq!(sentence_number(12.5), "12.5");
        assert_eq!(sentence_number(7.333), "7.33");
        assert_eq!(sentence_number(f64::NAN), "an unknown number of");
    }
}
