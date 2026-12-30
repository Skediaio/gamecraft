//! Taking hold of a character that is down and dragging it (`docs/design/physics.md`,
//! *Dragging a body*): the mechanism behind the `drag` block of a `character`
//! ([`gamecraft_world::Drag`]).
//!
//! **The recipe** is `{"type": "character", "drag": {}}` on a character. From then on:
//!
//! - A press of `grab` ([`crate::Input::grab`]) with empty hands takes hold of the nearest
//!   character that is down (dead, or down and alive) within reach and in front of it
//!   ([`Sim::take_body`]); with a body in hold it lets go. `body.take` and `body.release` are
//!   the commands: the same, with a named body and a sentence for every refusal.
//! - **Who takes what.** The holder is on its feet, has the block and empty hands (no rigid
//!   body in its hands, no body dragged). The body is a character that is down, on foot or in
//!   a seat of a vehicle, dragged by nobody and not floating in deep water. Reach and facing
//!   are the existing readers': the distance from the holder's eye to the nearest point of the
//!   body as `treat` measures it ([`Sim::reach_distance`], through [`BodyPlace`]) within
//!   `character.reach_m`, and the horizontal way to the body's chest within 45 degrees of the
//!   way the holder looks, as `throw` requires of a body it takes.
//! - **Out of a seat** the body leaves by the search of `vehicle.exit` ([`Sim::exit_place`]):
//!   no free ground, and it is refused and stays; a vehicle faster than the holder's walk, and
//!   it is refused too.
//! - **The drag.** The holder faces the body and walks backwards, bent over, both hands at its
//!   shoulders. Each tick, before anyone moves, the body's shoulders ([`Posture::body_chest`])
//!   are pulled towards the point [`DRAG_HANDS_AHEAD_M`] ahead of the holder's capsule along its
//!   facing, at the holder's drag speed (its walk times the block's `speed_share`): a pull,
//!   never a teleport, at most that speed for a tick. **The body turns with the pull**: its
//!   feet keep their place but for the length of the body, so the new long axis runs from the
//!   old feet to the new shoulders (a tractrix), and after a straight pull the body lies along
//!   the way, feet last. The body moves through its own step ([`crate::motion::Surroundings::step`]
//!   with the pull in place of an input: the slope limit, the solids, the step up, the
//!   ground, as a body that is down moves today), so it never goes through a wall or under
//!   the ground; the turn is refused where it would put the body in what is solid, and on a
//!   slope steeper than the walk limit the body stays. A body whose fall made it a box
//!   ([`crate::collapse`]) is moved and turned as a box and settles where it is put
//!   ([`Sim::drag_fallen`]), so on a slope it lies on the slope.
//! - **The holder while it drags** walks at `speed_share` of its walk and never runs
//!   ([`Sim::loaded`]); `jump`, `vault` and `run` in its record are ignored; its launcher
//!   fires nothing (both hands on the body); it treats nobody and takes nothing in its hands.
//! - **One holder per body, one body per holder.** Two who grab in one tick: the step reads
//!   the characters in id order, so the lower id wins whatever order the records came in.
//! - **The hold ends** by `body.release`, a second press of `grab`, the holder going down,
//!   sitting, swimming, holding a rigid body or leaving, the body getting up again, leaving
//!   or floating, or the body's shoulders further than the block's `slack_m` from the hands
//!   point (a door closed between them, a fall). Each end is a `body_released` event with
//!   its reason ([`ReleaseReason`]); a start is `body_taken`.
//!
//! **What is stored** is [`Sim::dragging`]: per holder, the body. It is part of the state
//! hash only while anybody drags, so a world where nobody ever does hashes as it did before
//! the mechanism existed; a kept world writes it as `character.dragging` and a start reads it,
//! as seats and falls are kept and read.

use std::collections::BTreeMap;

use gamecraft_math::{DVec3, Portable, StateHasher, wrap_deg, yaw_forward, yaw_of};
use gamecraft_world::{Drag, Entity, EntityId};
use serde::{Deserialize, Serialize};

use crate::events::EventKind;
use crate::motion::{Pull, Surroundings};
use crate::perception::CHEST_SHARE;
use crate::seats::{self, BodyPlace, EXIT_DROP_MAX_M, EXIT_SEARCH_MAX_M};
use crate::{DT, Posture, STEP_HEIGHT_M, Sim, SimError};

/// How far beyond its capsule the holder's hands reach ahead along its facing while it drags,
/// bent over: where the body's shoulders are pulled to, metres. Measured on the engine's
/// mannequin in the `drag_picture` test: bent over 82 degrees at the waist, its wrists reach
/// 0.65 m ahead of its middle, 0.3 m over the ground, 0.03 m short of a body's shoulders
/// there; 0.9 m ahead of its middle left its hands 0.5 m short, and 0.55 m put the body's
/// head between its feet.
pub const DRAG_HANDS_AHEAD_M: f64 = 0.35;
/// How high the holder's hands are over its feet while it drags, metres: the slack is measured
/// from there to the body's shoulders, so a holder that falls lets go at once.
pub const DRAG_HANDS_UP_M: f64 = 0.4;
/// How far the body's shoulders may be from the hands point without being pulled, metres: the
/// lag of a tick at the pull's speed is under it, so a body that follows is not jittered.
pub const PULL_DEADBAND_M: f64 = 0.02;
/// How much faster than its holder the body's shoulders are pulled, metres per second, so they
/// come to the hands and stay there: a pursuer at the holder's own speed would never close
/// the way between them. In a steady drag the body goes at the holder's speed.
pub const DRAG_CATCH_UP_MPS: f64 = 1.0;
/// Half the width of a body's shoulders, metres: where the picture puts the holder's two hands,
/// one on each ([`Dragging::shoulders`]).
pub const SHOULDER_HALF_M: f64 = 0.2;
/// Most points a lying body's axis is checked at for room when it turns.
const LYING_CHECKS_MAX: usize = 8;
/// Cosine of the widest angle, 45 degrees, between the holder's look and the way to a body it
/// takes hold of.
const FACING_COS: f64 = core::f64::consts::FRAC_1_SQRT_2;

/// The drags in the state hash: written only while anybody drags a body.
pub const HASH_MARK_DRAG: u64 = 0xDA06_DA06_0000_0001;

/// Why the hold of a character on a body ended ([`EventKind::BodyReleased`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseReason {
    /// The holder let go: a press of `grab` or `body.release`.
    Released,
    /// The holder went down.
    Down,
    /// The holder took a seat.
    Seated,
    /// The holder swims.
    Swimming,
    /// The holder took a rigid body in its hands.
    Held,
    /// The body left the running world or is no character any more.
    Gone,
    /// The body is up again (revived, or given its health again).
    Risen,
    /// The body floats in deep water.
    Floating,
    /// The body's shoulders came further than the block's `slack_m` from the holder: a door
    /// closed between them, a fall, a wall.
    Far,
}

impl ReleaseReason {
    /// The reason's name, as the events write it.
    pub fn name(self) -> &'static str {
        match self {
            ReleaseReason::Released => "released",
            ReleaseReason::Down => "down",
            ReleaseReason::Seated => "seated",
            ReleaseReason::Swimming => "swimming",
            ReleaseReason::Held => "held",
            ReleaseReason::Gone => "gone",
            ReleaseReason::Risen => "risen",
            ReleaseReason::Floating => "floating",
            ReleaseReason::Far => "far",
        }
    }
}

/// What a character drags and where the body's shoulders are, as [`Sim::drag`] answers,
/// `sim.state` reports and a host hands over for the picture: the body, and its two shoulders
/// (the left one first, seen from the body itself) in the character's own frame (the origin
/// under its feet, x its right, y up, z its back; turned as the entity is, not as its head
/// looks), where the hands go. A read: nothing of it is state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Dragging {
    /// The body.
    pub body: EntityId,
    /// Where the body's shoulders are, metres in the character's frame.
    pub shoulders: [[f64; 3]; 2],
    /// The middle between them: the body's chest, metres in the character's frame.
    pub point: [f64; 3],
}

/// Where a body taken out of a seat comes to lie ([`Sim::lying_taken`]): its feet, and its yaw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placed {
    pub(crate) feet: [f64; 3],
    pub(crate) yaw: f64,
}

/// Where a body that is down lies, as the drag reads it: its feet end, its shoulders, and the
/// way from one to the other along the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Lying {
    /// The end the feet are at, x and z: the entity's position, or the sole of a fall's box.
    pub(crate) sole: [f64; 2],
    /// The shoulders (the chest, [`Posture::body_chest`]), world metres.
    pub(crate) chest: [f64; 3],
    /// The way from the feet to the shoulders along the ground, a unit vector; `None` when the
    /// body stands on its end and has no way along the ground (a fall's box on end).
    pub(crate) axis: Option<[f64; 2]>,
    /// How far the shoulders are from the feet along the ground, metres.
    pub(crate) chest_from_sole: f64,
}

/// The sentence of a character that cannot take hold of a body, or of a body that cannot be
/// taken hold of: [`SimError::Drag`].
fn refused(why: impl std::fmt::Display) -> SimError {
    SimError::Drag(why.to_string())
}

/// The horizontal unit vector and length of `way`, or `None` when it has no length or is not
/// finite.
fn unit(way: [f64; 2]) -> Option<([f64; 2], f64)> {
    let length = (way[0] * way[0] + way[1] * way[1]).sqrt();
    (length.is_finite() && length > 1e-9).then(|| ([way[0] / length, way[1] / length], length))
}

/// The yaw a character has whose left side points along `way` (a lying body without a fall's
/// box has its head to its left, [`crate::stance::on_its_side`]); `None` for a way of no
/// length.
fn yaw_lying_along(way: [f64; 2]) -> Option<f64> {
    yaw_of(way[0], way[1]).map(|yaw| wrap_deg(yaw - 90.0))
}

/// The signed angle from `from` to `to`, two unit vectors along the ground, degrees: positive
/// counter-clockwise seen from above (the way a yaw grows).
fn turn_deg(from: [f64; 2], to: [f64; 2]) -> f64 {
    // The y component of the cross product of the two (as vectors in x and z) and the dot:
    // `(a x b).y = a.z * b.x - a.x * b.z`, positive when b is counter-clockwise from a seen
    // from above, as a yaw grows.
    let cross = from[1] * to[0] - from[0] * to[1];
    let dot = from[0] * to[0] + from[1] * to[1];
    let angle = gamecraft_math::rad_to_deg(cross.patan2(dot));
    if angle.is_finite() {
        wrap_deg(angle)
    } else {
        0.0
    }
}

impl Sim {
    /// What the character `who` drags and where the body's shoulders are ([`Dragging`]);
    /// `None` while it drags nothing, for an entity that is no character, and while nothing
    /// plays. A read.
    pub fn drag(&self, who: EntityId) -> Option<Dragging> {
        let body = *self.dragging.get(&who)?;
        let holder = self.world.entity(who)?;
        holder.character()?;
        let lying = self.lying_of(body)?;
        // From the body's right shoulder to its left one, a unit vector: of a body in the
        // box of a fall, across the box ([`Laid::up`] × [`Laid::front`], as a standing
        // body's up crossed with the way it faces is its left); without the box, its axis
        // from the feet to the head crossed with the world's up. The body lies on its back
        // (as the picture draws a body that is dragged without a box): its shoulders are
        // one to each side of its chest, across its axis, in the ground's plane.
        let axis = DVec3::new(
            lying.chest[0] - lying.sole[0],
            0.0,
            lying.chest[2] - lying.sole[1],
        );
        let across = self
            .bodies
            .get(&body)
            .and_then(|b| b.posture.laid.as_ref())
            .map(|laid| {
                let front = DVec3::from_array(laid.front);
                let up = DVec3::from_array(laid.up);
                let line = up.cross(front);
                if line.length_squared() > 1e-12 {
                    line.normalize().to_array()
                } else {
                    [0.0, 1.0, 0.0]
                }
            })
            .unwrap_or_else(|| {
                let line = axis.cross(DVec3::Y);
                if line.length_squared() > 1e-12 {
                    line.normalize().to_array()
                } else {
                    [1.0, 0.0, 0.0]
                }
            });
        let shoulder = |side: f64| {
            [
                lying.chest[0] + across[0] * SHOULDER_HALF_M * side,
                lying.chest[1] + across[1] * SHOULDER_HALF_M * side,
                lying.chest[2] + across[2] * SHOULDER_HALF_M * side,
            ]
        };
        // The character's right and its back, as its entity is turned (yaw 0 faces north, -z;
        // 90 turns counter-clockwise seen from above, to the west, -x): as `throw` frames a
        // body in the hands.
        let (sin, cos) = gamecraft_math::deg_to_rad(holder.rotation_y_deg).psin_cos();
        let right = DVec3::new(cos, 0.0, -sin);
        let back = DVec3::new(sin, 0.0, cos);
        let in_frame = |point: [f64; 3]| {
            let d = DVec3::from_array(point) - DVec3::from_array(holder.position);
            [right.dot(d), d.y, back.dot(d)]
        };
        // The left shoulder first, seen from the body itself: the one on the holder's own
        // left, as the two face each other, for its left hand.
        let shoulders = [in_frame(shoulder(1.0)), in_frame(shoulder(-1.0))];
        let point = in_frame(lying.chest);
        let finite = |p: [f64; 3]| p.iter().all(|v| v.is_finite());
        (finite(shoulders[0]) && finite(shoulders[1]) && finite(point)).then_some(Dragging {
            body,
            shoulders,
            point,
        })
    }

    /// Every character that drags a body, in id order, with what [`Sim::drag`] says of it.
    pub fn drags(&self) -> impl Iterator<Item = (EntityId, Dragging)> + '_ {
        self.dragging
            .keys()
            .copied()
            .filter_map(|who| Some((who, self.drag(who)?)))
    }

    /// The character that drags the body `body`; `None` while nobody does.
    pub fn dragging_of(&self, body: EntityId) -> Option<EntityId> {
        self.dragging
            .iter()
            .find(|(_, held)| **held == body)
            .map(|(who, _)| *who)
    }

    /// The upward normal of the ground a character that is down lies on, without the box
    /// of a fall: the plane through the ground under its feet, its middle, its head and
    /// either side of its middle (a body is long: one triangle's normal says nothing of a
    /// slope that bends under it). The picture turns a dragged body onto that plane, so it
    /// lies on a slope as its capsule's axis does not by itself (`gamecraft-render`,
    /// `lying_back`). The way from its feet to its head is its left
    /// ([`stance::on_its_side`]). `None` without a height field, for an entity that is no
    /// character or is not down, for one in a seat or in the box of a fall (which lie as
    /// the seat and the box have them), and where the ground is not under every point. A
    /// read.
    pub fn lying_normal(&self, body: EntityId) -> Option<[f64; 3]> {
        let entity = self.world.entity(body)?;
        let character = entity.character()?;
        if !entity.is_down() || self.posture_or_default(body).laid.is_some() {
            return None;
        }
        if matches!(
            seats::place_of(&self.world, &self.bodies, body),
            BodyPlace::Seated(_)
        ) {
            return None;
        }
        let heights = self.heights()?;
        // The way from the feet to the head: the body's left, as a character is turned
        // (yaw 0 faces north, -z; 90 turns counter-clockwise seen from above, to the west).
        let yaw = entity.rotation_y_deg;
        let (sin, cos) = gamecraft_math::deg_to_rad(yaw).psin_cos();
        let head = DVec3::new(-cos, 0.0, sin);
        // Across a body on its back, from its right shoulder to its left: the way it faced
        // standing (its head is to its left, its face up).
        let across = yaw_forward(yaw);
        let at = entity.position;
        let length = character.height_m;
        if !(length.is_finite() && length > 1e-3) || !at.iter().all(|v| v.is_finite()) {
            return None;
        }
        let feet = DVec3::from_array(at);
        let ground = |along: f64, aside: f64| -> Option<DVec3> {
            let p = feet + head * along + across * aside;
            Some(DVec3::new(p.x, heights.height_at(p.x, p.z)?, p.z))
        };
        // Along the body: its feet, its middle and its head; across it: half its shoulders
        // ([`SHOULDER_HALF_M`]) to either side of its middle.
        let sole = ground(0.0, 0.0)?;
        let middle = ground(length * 0.5, 0.0)?;
        let crown = ground(length, 0.0)?;
        let near = ground(length * 0.5, SHOULDER_HALF_M)?;
        let far = ground(length * 0.5, -SHOULDER_HALF_M)?;
        // The plane's normal from its two ways, towards the sky whichever way the body
        // lies: from the feet end to the head end, and across.
        let along = (crown - sole) * 0.5 + (middle - sole) * 0.5;
        let across = far - near;
        let mut normal = across.cross(along);
        if normal.length_squared() < 1e-12 {
            return None;
        }
        if normal.y < 0.0 {
            normal = -normal;
        }
        let normal = normal.normalize();
        (normal.is_finite()).then(|| normal.to_array())
    }

    /// Where the body `body` lies, as the drag reads it ([`Lying`]); `None` for an entity
    /// that is gone or is no character.
    pub(crate) fn lying_of(&self, body: EntityId) -> Option<Lying> {
        let entity = self.world.entity(body)?;
        let character = entity.character()?;
        let posture = self.posture_or_default(body);
        let place = seats::place_of(&self.world, &self.bodies, body);
        let chest = posture.body_chest(entity.position, entity.rotation_y_deg, character, place);
        let sole = posture
            .laid
            .map_or(entity.position, |laid| laid.at(entity.position, 0.0));
        let way = [chest[0] - sole[0], chest[2] - sole[2]];
        let (axis, chest_from_sole) = match unit(way) {
            Some((axis, length)) => (Some(axis), length),
            None => (None, 0.0),
        };
        (chest.iter().all(|v| v.is_finite()) && sole.iter().all(|v| v.is_finite())).then_some(
            Lying {
                sole: [sole[0], sole[2]],
                chest,
                axis,
                chest_from_sole,
            },
        )
    }

    /// The character `who` as one that may take hold of a body: a character of the running
    /// world that has a `drag` block, is on its feet, drags nothing and holds no rigid body.
    /// Its block, or the sentence.
    fn drag_holder(&self, who: EntityId) -> Result<Drag, SimError> {
        let Some(entity) = self.world.entity(who) else {
            return Err(SimError::NoEntity(who));
        };
        let Some(character) = entity.character() else {
            return Err(SimError::NotACharacter(who));
        };
        let Some(drag) = character.drag.as_ref() else {
            return Err(refused(format!(
                "entity {who} has no `drag` block on its `character` component, so it takes \
                 hold of no body; add one with entity.set ({{\"drag\": {{}}}} is the engine's \
                 defaults)"
            )));
        };
        if entity.is_down() {
            return Err(refused(format!(
                "entity {who} is down and takes hold of nothing"
            )));
        }
        if let Some(body) = self.bodies.get(&who) {
            if body.seated.is_some() {
                return Err(refused(format!(
                    "entity {who} is seated in a vehicle and takes hold of nothing; vehicle.exit \
                     lets it leave first"
                )));
            }
            if body.swimming {
                return Err(refused(format!(
                    "entity {who} swims and takes hold of nothing"
                )));
            }
        }
        if let Some(kept) = self.holding.get(&who) {
            return Err(refused(format!(
                "entity {who} holds entity {} in its hands; put it down first (body.put_down, or \
                 a press of interact)",
                kept.body
            )));
        }
        Ok(*drag)
    }

    /// The body `who` would take hold of now: the nearest (the lowest id on a tie) character
    /// that is down within its reach and in front of it, free to be taken hold of; `None`
    /// when it is no character, has no `drag` block, or nothing is in reach. A read.
    pub fn reachable_body_to_drag(&self, who: EntityId) -> Option<EntityId> {
        self.drag_holder(who).ok()?;
        let posture = self.posture_or_default(who);
        let mut best: Option<(f64, EntityId)> = None;
        for id in self.bodies.keys().copied() {
            if id == who || self.dragging_of(id).is_some() {
                continue;
            }
            let Ok(distance) = self.reach_of_body(who, &posture, id) else {
                continue;
            };
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// The distance from the eye of the character `who` to the body `body` when `who` reaches
    /// and looks at it and the body may be taken hold of; else the sentence that says why not.
    fn reach_of_body(
        &self,
        who: EntityId,
        posture: &Posture,
        body: EntityId,
    ) -> Result<f64, String> {
        let Some(holder) = self.world.entity(who) else {
            return Err(format!("no entity {who} in the running world"));
        };
        let Some(target) = self.world.entity(body) else {
            return Err(format!("no entity {body} in the running world"));
        };
        if target.character().is_none() {
            return Err(format!(
                "entity {body} has no `character` component, so it is no body to take hold of"
            ));
        }
        if !target.is_down() {
            return Err(format!(
                "entity {body} is not down (its health is {}): a body that is down, dead or down \
                 and alive, is taken hold of",
                target.health().map_or(0.0, |h| h.current)
            ));
        }
        if let Some(other) = self.dragging_of(body) {
            return Err(format!(
                "entity {body} is dragged by entity {other} already"
            ));
        }
        if self.floats_in_deep_water(body) {
            return Err(format!(
                "entity {body} floats in deep water and is not taken hold of"
            ));
        }
        if let Some(seated) = self.bodies.get(&body).and_then(|b| b.seated) {
            self.check_seat_of_body(who, body, seated.vehicle)?;
        }
        // Within reach, as a medic reaches a body: from the eye to the nearest point of it.
        let distance = self.reach_distance(holder, target);
        let reach = gamecraft_world::World::reach_m_of(holder);
        if !(distance.is_finite() && distance <= reach) {
            return Err(format!(
                "entity {body} is {} m from the eye of entity {who}, over its reach of {reach} m \
                 (character.reach_m); walk up to it",
                crate::throw::sentence_number(distance.max(0.0))
            ));
        }
        // And in front of it, as a body it takes in its hands is: the way to the body's chest
        // within 45 degrees of the look.
        let lying = self
            .lying_of(body)
            .ok_or_else(|| format!("entity {body} lies nowhere"))?;
        let (dx, dz) = (
            lying.chest[0] - holder.position[0],
            lying.chest[2] - holder.position[2],
        );
        let horizontal = (dx * dx + dz * dz).sqrt();
        if horizontal > 1e-9 {
            let look = yaw_forward(crate::stance::look_yaw_deg(holder.rotation_y_deg, posture));
            let cos = (look.x * dx + look.z * dz) / horizontal;
            if !(cos.is_finite() && cos >= FACING_COS) {
                return Err(format!(
                    "entity {body} is not in front of entity {who}; turn towards it"
                ));
            }
        }
        Ok(distance)
    }

    /// Whether the body `body` floats in deep water: a fall's box in its floating stage, or a
    /// body the step of a character has swimming.
    fn floats_in_deep_water(&self, body: EntityId) -> bool {
        self.fallen
            .get(&body)
            .is_some_and(|f| f.stage == crate::collapse::FallStage::Floating)
            || self.bodies.get(&body).is_some_and(|b| b.swimming)
    }

    /// Whether the body `body`, seated in `vehicle`, may be taken out of it now by `who`: the
    /// vehicle goes no faster than the holder's walking pace. The sentence else.
    fn check_seat_of_body(
        &self,
        who: EntityId,
        body: EntityId,
        vehicle: EntityId,
    ) -> Result<(), String> {
        let pace = self
            .world
            .entity(who)
            .and_then(Entity::character)
            .map_or(0.0, |c| c.walk_speed_mps);
        let speed = self
            .physics
            .velocity(vehicle)
            .map(|v| (v.linear[0] * v.linear[0] + v.linear[2] * v.linear[2]).sqrt())
            .unwrap_or(0.0);
        if speed.is_finite() && speed > pace {
            return Err(format!(
                "entity {body} sits in entity {vehicle}, which goes {speed:.1} m/s: a body is taken \
                 out of a seat of a vehicle that stands still or goes at a walking pace ({} m/s, \
                 the walking speed of entity {who}); stop it first",
                crate::throw::sentence_number(pace)
            ));
        }
        Ok(())
    }

    /// Why `who` cannot take hold of `body` now, if it cannot, changing nothing.
    pub fn check_take(&self, who: EntityId, body: EntityId) -> Result<(), SimError> {
        self.drag_holder(who)?;
        if body == who {
            return Err(refused(format!(
                "entity {who} cannot take hold of itself; name the body that is down"
            )));
        }
        let posture = self.posture_or_default(who);
        if let Some(other) = self.dragging.get(&who) {
            return Err(refused(format!(
                "entity {who} drags entity {other} already; let go of it first (body.release, or \
                 a press of grab)"
            )));
        }
        self.reach_of_body(who, &posture, body).map_err(refused)?;
        Ok(())
    }

    /// Takes hold of the character `body`, which is down, from the hands of nobody, for the
    /// character `who` to drag it; left out, the body [`Sim::reachable_body_to_drag`] names,
    /// and `Ok(false)` when there is none. A character takes hold when it is on its feet (not
    /// down, not seated, not swimming), has a `drag` block, drags nothing and holds no rigid
    /// body, and the body is a character that is down, dragged by nobody, not floating, within
    /// its reach and in front of it. A body in a seat leaves it at once, onto the ground
    /// `vehicle.exit` would put it on; none free within the search, or a vehicle faster than
    /// the holder's walk, and the hold is refused and the body stays. Every refusal is a
    /// sentence naming the distance and the reach, the vehicle and its speed, or the seat
    /// ([`SimError::Drag`]).
    pub fn take_body(&mut self, who: EntityId, body: Option<EntityId>) -> Result<bool, SimError> {
        let body = match body {
            Some(body) => body,
            None => match self.reachable_body_to_drag(who) {
                Some(body) => body,
                None => return Ok(false),
            },
        };
        self.check_take(who, body)?;
        // Out of a seat: the same ground `vehicle.exit` looks for, or the body stays. What
        // the seat says is taken as owned values first: the references into the simulation
        // end before anything is written to it.
        let seated = self.bodies.get(&body).and_then(|b| b.seated);
        if let Some(seated) = seated {
            let seat_gone = || {
                refused(format!(
                    "entity {body}'s seat is gone, so it stands where it was; it cannot be taken \
                     hold of this tick"
                ))
            };
            let (exit, seat_id, ground, tests) = {
                let Some((vehicle, seat)) = self.seat_of(seated) else {
                    return Err(seat_gone());
                };
                let exit = seats::in_world(vehicle, seat.exit);
                let seat_id = seat.id.clone();
                let (ground, tests) = self.exit_place(body, vehicle, seat);
                (exit, seat_id, ground, tests)
            };
            self.solid_tests = self.solid_tests.saturating_add(tests);
            let Some(at) = ground else {
                return Err(refused(format!(
                    "entity {body} sits in seat {seat_id:?} of entity {} and cannot leave it: no \
                     free ground within {EXIT_SEARCH_MAX_M} m of its exit point [{}, {}, {}] (a \
                     solid stands there, the ground is more than {EXIT_DROP_MAX_M} m below, or \
                     there is none), so it is not taken hold of",
                    seated.vehicle, exit[0], exit[1], exit[2]
                )));
            };
            // Where it comes to lie: its chest at the holder's hands, its feet in the first
            // of a fixed order of directions with room for the whole body ([`Sim::lying_taken`]).
            // Nowhere: refused before it leaves the seat, and it stays.
            let Some(lying) = self.lying_taken(who, body, seated.vehicle, at) else {
                return Err(refused(format!(
                    "entity {body} sits in seat {seat_id:?} of entity {} and is not taken hold \
                     of: it would lie with its chest at entity {who}'s hands and its feet a body's \
                     length on, and no direction from there has room for the whole body (a \
                     solid or the vehicle stands in each), so it stays in its seat",
                    seated.vehicle
                )));
            };
            self.unseat_at(body, lying.feet);
            self.lay_body_at(body, lying.feet, lying.yaw);
        }
        self.dragging.insert(who, body);
        self.push_event(
            self.tick.saturating_add(1),
            EventKind::BodyTaken { who, target: body },
        );
        Ok(true)
    }

    /// Where a body comes to lie the moment it is taken out of a seat of `vehicle` by `who`
    /// ([`Sim::take_body`]): its chest at one of three places, in this order, and its feet a
    /// chest's length on in the first direction with room for the whole body:
    /// 1. the holder's hands ([`Sim::hands_point`]), when the exit ground is not behind the
    ///    holder: straight on from the holder through them; along the vehicle's side, the way
    ///    the body's own feet pointed in the seat first, then the other; halfway between the
    ///    first and either;
    /// 2. as far from the holder as the hands reach, but along the vehicle's side, either way
    ///    (a holder close to the car stands between the body and the car: straight on from
    ///    the hands lays the body under it);
    /// 3. the exit ground itself, the side ways first (the holder stands there or near it).
    ///
    /// A body that is down lies on its left side ([`stance::on_its_side`]): from its feet to
    /// its chest is `CHEST_SHARE` of its height towards its left, `(-cos yaw, sin yaw)` in x
    /// and z, so the yaw follows from the direction of the feet. Room is
    /// [`Sim::lying_has_room`]'s, which asks what the step asks, and the surface under the
    /// feet is the pull's. `None` when no direction has room from any place.
    pub(crate) fn lying_taken(
        &mut self,
        who: EntityId,
        body: EntityId,
        vehicle: EntityId,
        ground: [f64; 3],
    ) -> Option<Placed> {
        let holder = self.world.entity(who)?;
        let character = self.world.entity(body)?.character()?;
        let hands = self.hands_point(holder)?;
        let facing = yaw_forward(holder.rotation_y_deg);
        // The way from the holder to a point on the ground, as the body's feet may lie from
        // its chest: unit, else the holder's facing.
        let way_to = |at: [f64; 3]| {
            unit([at[0] - holder.position[0], at[2] - holder.position[2]])
                .map_or([facing.x, facing.z], |(d, _)| d)
        };
        let on_hands = way_to(hands);
        let on_ground = way_to(ground);
        let behind = on_ground[0] * facing.x + on_ground[1] * facing.z < -1e-6;
        // The vehicle's side, the way the body's own feet pointed first.
        let side = yaw_forward(self.world.entity(vehicle)?.rotation_y_deg);
        let side = [side.x, side.z];
        let feet_at = self
            .world
            .entity(body)
            .map_or(holder.position, |e| e.position);
        let own_way = [
            feet_at[0] - holder.position[0],
            feet_at[2] - holder.position[2],
        ];
        let side_first = if own_way[0] * side[0] + own_way[1] * side[1] >= 0.0 {
            side
        } else {
            [-side[0], -side[1]]
        };
        let other = [-side_first[0], -side_first[1]];
        let halfway = |a: [f64; 2], b: [f64; 2]| {
            let (x, z) = (a[0] + b[0], a[1] + b[1]);
            let l = (x * x + z * z).sqrt();
            (l > 1e-9).then_some([x / l, z / l])
        };
        // As far as the hands reach, along the side: the hands' reach, not their place.
        let reach = (hands[0] - holder.position[0]) * (hands[0] - holder.position[0])
            + (hands[2] - holder.position[2]) * (hands[2] - holder.position[2]);
        let reach = reach.sqrt();
        let along_side = |d: [f64; 2]| {
            [
                holder.position[0] + d[0] * reach,
                hands[1],
                holder.position[2] + d[1] * reach,
            ]
        };
        // The places with their directions, in order. A halfway direction of two opposite
        // ways (the holder faces exactly along the vehicle's side) is none: that direction
        // is left out, the others keep their turn.
        let mut places: Vec<([f64; 3], Vec<[f64; 2]>)> = Vec::new();
        if !behind {
            places.push((
                hands,
                [
                    Some(on_hands),
                    Some(side_first),
                    Some(other),
                    halfway(on_hands, side_first),
                    halfway(on_hands, other),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ));
        }
        for d in [side_first, other] {
            places.push((along_side(d), vec![d, [-d[0], -d[1]]]));
        }
        places.push((
            ground,
            [
                Some(side_first),
                Some(other),
                Some(on_ground),
                halfway(on_ground, side_first),
                halfway(on_ground, other),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ));
        let chest_aside = CHEST_SHARE * character.height_m;
        let feet_y = ground[1];
        let tests = std::cell::Cell::new(0u64);
        let around = Surroundings {
            heights: self.heights.as_deref(),
            solids: &self.solids,
            index: &self.index,
            tests: &tests,
            water: &self.water,
            runoff: &self.runoff,
        };
        let mut placed = None;
        'places: for (chest, directions) in places {
            for d in directions {
                let Some(yaw) = yaw_of(d[1], -d[0]) else {
                    continue;
                };
                // The surface under the feet, as the pull reads it (the terrain or the top of
                // a floor, a bridge, a deck: not the height field alone, which is the terrain
                // under a car that stands on one). More than a step above the exit ground, or
                // further below it than a body may be let down, and the direction has no room.
                let x = chest[0] + d[0] * chest_aside;
                let z = chest[2] + d[1] * chest_aside;
                let y = around.surface(x, z, feet_y + STEP_HEIGHT_M);
                let room = self.lying_has_room(&around, body, [x, z], y, yaw);
                if y.is_finite()
                    && y <= feet_y + STEP_HEIGHT_M + 1e-9
                    && y >= feet_y - EXIT_DROP_MAX_M
                    && room
                {
                    placed = Some(Placed {
                        feet: [x, y, z],
                        yaw,
                    });
                    break 'places;
                }
            }
        }
        self.solid_tests = self.solid_tests.saturating_add(tests.get());
        placed
    }

    /// Lays the body `body` that is down with its feet at `feet`, on the surface the exit
    /// found there ([`Sim::lying_taken`]), its head pointing the way `yaw` says: the entity's
    /// place and its yaw, as a lying capsule is placed, at rest (grounded, no velocity: not a
    /// body that fell out of its seat and is still going down).
    pub(crate) fn lay_body_at(&mut self, body: EntityId, feet: [f64; 3], yaw: f64) {
        if let Some(entity) = self.world.entity_mut(body) {
            entity.position = feet;
            entity.rotation_y_deg = wrap_deg(yaw);
        }
        if let Some(state) = self.bodies.get_mut(&body) {
            state.grounded = true;
            state.velocity = [0.0; 3];
        }
    }

    /// The character `body` leaves the hold it is in, where it is: let go by its holder. Who
    /// dragged it. A sentence for a body in nobody's hold.
    pub fn release_body(&mut self, body: EntityId) -> Result<EntityId, SimError> {
        let who = self
            .dragging_of(body)
            .ok_or_else(|| refused(format!("entity {body} is in nobody's hold")))?;
        self.end_drag(who, ReleaseReason::Released);
        Ok(who)
    }

    /// Ends the hold of `who` on its body with `reason`: the event.
    fn end_drag(&mut self, who: EntityId, reason: ReleaseReason) {
        if let Some(target) = self.dragging.remove(&who) {
            self.push_event(
                self.tick.saturating_add(1),
                EventKind::BodyReleased {
                    who,
                    target,
                    reason,
                },
            );
        }
    }

    /// A press of `grab` by the character `who`: with a body in hold it lets go, with none it
    /// takes hold of the nearest body it may ([`Sim::reachable_body_to_drag`]). What happened;
    /// `None` when nothing was in reach, the character takes hold of nothing at all, or the
    /// refusal (a problem sentence) says why not.
    pub(crate) fn press_grab(&mut self, who: EntityId) -> Option<EventKind> {
        if let Some(body) = self.dragging.get(&who).copied() {
            self.dragging.remove(&who);
            return Some(EventKind::BodyReleased {
                who,
                target: body,
                reason: ReleaseReason::Released,
            });
        }
        let body = self.reachable_body_to_drag(who)?;
        // The event is `take_body`'s: said once, with this tick.
        match self.take_body(who, Some(body)) {
            Ok(_) => None,
            Err(why) => {
                self.problem(why.to_string());
                None
            }
        }
    }

    /// Ends what cannot go on: the hold of a character that is no character any longer, has no
    /// `drag` block, is down, seated or swimming, or holds a rigid body; or on a body that is
    /// gone, no character, up again or floating; or a body whose shoulders are further than the
    /// block's `slack_m` from the holder (a door closed between them, a fall). The
    /// `body_released` events, in id order of the characters that still exist.
    pub(crate) fn keep_drags(&mut self) -> Vec<EventKind> {
        let mut events = Vec::new();
        let holders: Vec<EntityId> = self.dragging.keys().copied().collect();
        for who in holders {
            let Some(body) = self.dragging.get(&who).copied() else {
                continue;
            };
            let holder = self.world.entity(who);
            if holder.is_none_or(|e| e.character().is_none()) {
                self.dragging.remove(&who);
                continue;
            }
            let reason = if self.drag_holder(who).is_err() {
                // Down, seated, swimming, a rigid body in its hands, or no block any more: say
                // which.
                let entity = self.world.entity(who);
                let body_state = self.bodies.get(&who);
                if entity.is_some_and(Entity::is_down) {
                    ReleaseReason::Down
                } else if body_state.is_some_and(|b| b.seated.is_some()) {
                    ReleaseReason::Seated
                } else if body_state.is_some_and(|b| b.swimming) {
                    ReleaseReason::Swimming
                } else if self.holding.contains_key(&who) {
                    ReleaseReason::Held
                } else {
                    // No block any more, or the block's numbers gone: the hold cannot go on.
                    ReleaseReason::Released
                }
            } else {
                let target = self.world.entity(body);
                if target.is_none_or(|e| e.character().is_none()) {
                    ReleaseReason::Gone
                } else if target.is_some_and(|e| !e.is_down()) {
                    ReleaseReason::Risen
                } else if self.floats_in_deep_water(body) {
                    ReleaseReason::Floating
                } else {
                    match self.drag_gone_too_far(who, body) {
                        Some((distance, slack)) => {
                            self.problem(format!(
                                "entity {who} lets go of entity {body}: its shoulders are \
                                 {distance:.2} m from its hands, over the {slack} m its `drag` \
                                 block allows (character.drag.slack_m)"
                            ));
                            ReleaseReason::Far
                        }
                        None => continue,
                    }
                }
            };
            self.dragging.remove(&who);
            events.push(EventKind::BodyReleased {
                who,
                target: body,
                reason,
            });
        }
        events
    }

    /// How far the shoulders of `body` are from the holder `who` itself (its feet, at the
    /// height of its hands), with the slack its block allows, when that is over the slack;
    /// `None` when it is not, or when neither can be read (the body is checked elsewhere).
    /// Measured from the holder and not from its hands point, so a body lying at its feet
    /// with its head the other way is not too far.
    fn drag_gone_too_far(&self, who: EntityId, body: EntityId) -> Option<(f64, f64)> {
        let holder = self.world.entity(who)?;
        let drag = holder.character()?.drag?;
        let hands = [
            holder.position[0],
            holder.position[1] + DRAG_HANDS_UP_M,
            holder.position[2],
        ];
        let lying = self.lying_of(body)?;
        let d = DVec3::from_array(lying.chest) - DVec3::from_array(hands);
        let distance = d.length();
        let slack = drag.slack_m();
        (distance.is_finite() && distance > slack).then_some((distance, slack))
    }

    /// Where the hands of the character `who` are while it drags: [`DRAG_HANDS_AHEAD_M`]
    /// beyond its capsule along its facing, [`DRAG_HANDS_UP_M`] over its feet. `None` for a
    /// place that is not finite.
    fn hands_point(&self, holder: &Entity) -> Option<[f64; 3]> {
        let character = holder.character()?;
        let f = yaw_forward(holder.rotation_y_deg);
        let ahead = character.radius_m + DRAG_HANDS_AHEAD_M;
        let point = [
            holder.position[0] + f.x * ahead,
            holder.position[1] + DRAG_HANDS_UP_M,
            holder.position[2] + f.z * ahead,
        ];
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    /// How fast the character `who` drags a body: its walking speed times its block's share,
    /// metres per second; 0 without a block or a number that is not one.
    pub(crate) fn drag_speed_mps(&self, who: EntityId) -> f64 {
        self.world
            .entity(who)
            .and_then(Entity::character)
            .and_then(|character| {
                character
                    .drag
                    .map(|drag| character.walk_speed_mps * drag.speed_share())
            })
            .filter(|speed| speed.is_finite() && *speed >= 0.0)
            .unwrap_or(0.0)
    }

    /// The input a character that drags a body is stepped with: the one it was given, with
    /// `run`, `jump` and `vault` off (it walks backwards bent over the body: it does not run,
    /// jump or vault), its facing turned towards the body it drags, whatever its record says
    /// of it, and its axes turned about: the record's `forward` is the way the body travels,
    /// so `forward` 1 backs the holder away from the body (it walks backwards), and `right`
    /// is the body's right. A read.
    pub(crate) fn drag_input(&self, who: EntityId, input: &crate::Input) -> crate::Input {
        // Only a character that drags: everybody else's record is its own.
        let Some(&body) = self.dragging.get(&who) else {
            return input.clone();
        };
        let mut led = input.clone();
        led.run = false;
        led.jump = false;
        led.vault = false;
        led.forward = -led.forward;
        led.right = -led.right;
        // It faces the body it drags: the yaw whose forward points from its feet to the
        // body's chest ([`yaw_of`]: `yaw_forward(yaw)` is `(-sin, 0, -cos)`).
        if let Some((holder, lying)) = self.world.entity(who).zip(self.lying_of(body))
            && let Some(yaw) = gamecraft_math::yaw_of(
                lying.chest[0] - holder.position[0],
                lying.chest[2] - holder.position[2],
            )
        {
            led.yaw_deg = yaw;
            led.face = None;
        }
        led
    }

    /// The pulls of this tick, before anyone moves: for every body dragged, the velocity its
    /// feet are pulled at and the way it will lie after the step ([`Pull`]), by body, in id
    /// order of the holders. A body whose shoulders are at the hands point already is not
    /// pulled; one that would go into what is solid, or up a slope steeper than the walk
    /// limit, stays. A body that fell into a box is moved and turned here, as a box
    /// ([`Sim::drag_fallen`]), and gets no pull.
    pub(crate) fn drag_pulls(&mut self) -> BTreeMap<EntityId, Pull> {
        let mut pulls = BTreeMap::new();
        let tests = std::cell::Cell::new(0u64);
        let mut boxes: Vec<(EntityId, [f64; 2], f64)> = Vec::new();
        let holders: Vec<(EntityId, EntityId)> = self
            .dragging
            .iter()
            .map(|(who, body)| (*who, *body))
            .collect();
        if holders.is_empty() {
            return pulls;
        }
        let around = Surroundings {
            heights: self.heights.as_deref(),
            solids: &self.solids,
            index: &self.index,
            tests: &tests,
            water: &self.water,
            runoff: &self.runoff,
        };
        for (who, body) in holders {
            let Some(holder) = self.world.entity(who).filter(|e| e.character().is_some()) else {
                continue;
            };
            let Some(hands) = self.hands_point(holder) else {
                continue;
            };
            let Some(lying) = self.lying_of(body) else {
                continue;
            };
            // The pull: the holder's drag speed, and enough over it to close the way to the
            // hands ([`DRAG_CATCH_UP_MPS`]), never a teleport (at most that for a tick).
            let speed = self.drag_speed_mps(who) + DRAG_CATCH_UP_MPS;
            let way = [hands[0] - lying.chest[0], hands[2] - lying.chest[2]];
            let Some((along, distance)) = unit(way) else {
                continue;
            };
            if distance <= PULL_DEADBAND_M || speed <= 0.0 {
                continue;
            }
            let step = (speed * DT).min(distance);
            // The shoulders go to the hands; the feet keep their place but for the length of
            // the body: the new axis runs from the old feet to the new shoulders.
            let shoulders = [
                lying.chest[0] + along[0] * step,
                lying.chest[2] + along[1] * step,
            ];
            let from_feet = [shoulders[0] - lying.sole[0], shoulders[1] - lying.sole[1]];
            let (axis, turn) = match (unit(from_feet), lying.axis) {
                (Some((axis, _)), Some(old)) => (Some(axis), turn_deg(old, axis)),
                (Some((axis, _)), None) => (Some(axis), 0.0),
                (None, old) => (old, 0.0),
            };
            let chest_from_sole = lying.chest_from_sole;
            let sole = match axis {
                Some(axis) => [
                    shoulders[0] - axis[0] * chest_from_sole,
                    shoulders[1] - axis[1] * chest_from_sole,
                ],
                None => [
                    lying.sole[0] + along[0] * step,
                    lying.sole[1] + along[1] * step,
                ],
            };
            let by = [sole[0] - lying.sole[0], sole[1] - lying.sole[1]];
            if by == [0.0, 0.0] {
                continue;
            }
            // Dead weight on a slope steeper than the walk limit stays: the body never climbs
            // a wall.
            let feet_y = self.world.entity(body).map_or(0.0, |e| e.position[1]);
            let max_slope_deg = self
                .world
                .entity(body)
                .and_then(Entity::character)
                .map_or(45.0, |c| c.max_slope_deg);
            let now = around.surface(lying.sole[0], lying.sole[1], feet_y + STEP_HEIGHT_M);
            let ahead = around.surface(sole[0], sole[1], feet_y + STEP_HEIGHT_M);
            let run = (by[0] * by[0] + by[1] * by[1]).sqrt();
            let rise = ahead - now;
            if run > 1e-9
                && rise.is_finite()
                && now.is_finite()
                && rise > run * gamecraft_math::deg_to_rad(max_slope_deg).ptan()
            {
                continue;
            }
            if self.lies_fallen(body) {
                // A box: moved and turned as a box about its middle. The feet were to go by
                // `by` and the axis to turn by `turn` about them, so the middle goes by `by`
                // and by what the turn moves it from the feet: after both, the feet are where
                // the tractrix put them and the shoulders where the hands are. The turn alone
                // is refused where the box would be in what is solid, and then it slides;
                // both, and it stays.
                let centre = self.fallen(body).map_or(lying.sole, |f| f.centre_xz());
                let v = [lying.sole[0] - centre[0], lying.sole[1] - centre[1]];
                let (sin, cos) = gamecraft_math::deg_to_rad(turn).psin_cos();
                let turned = [v[0] * cos + v[1] * sin, -v[0] * sin + v[1] * cos];
                let by_centre = [by[0] + v[0] - turned[0], by[1] + v[1] - turned[1]];
                boxes.push((body, by_centre, turn));
                continue;
            }
            // The lying capsule: turned where the turned body has room, else as it lies; the
            // move too needs room for the whole body.
            let old_yaw = self
                .world
                .entity(body)
                .map_or(f64::NAN, |e| e.rotation_y_deg);
            let turned_yaw = axis.and_then(yaw_lying_along);
            let yaw = match turned_yaw {
                Some(yaw) if self.lying_has_room(&around, body, sole, feet_y, yaw) => yaw,
                _ if self.lying_has_room(&around, body, sole, feet_y, old_yaw) => old_yaw,
                _ => continue,
            };
            pulls.insert(
                body,
                Pull {
                    velocity: [by[0] / DT, by[1] / DT],
                    yaw_deg: yaw,
                },
            );
        }
        self.solid_tests = self.solid_tests.saturating_add(tests.get());
        for (body, by, turn) in boxes {
            self.drag_fallen(body, by, turn);
        }
        pulls
    }

    /// Whether the body `body`, lying as it does with its feet at `sole` and the yaw `yaw`,
    /// meets nothing that is solid along its whole length: its capsule is checked at a few
    /// points from the feet to the head end, each as the step checks a character's place
    /// ([`Surroundings::push_out`], the posture's collider height). It asks what the step
    /// asks, so a body placed where this says room is left there by the step, and the pull's
    /// refusals are the step's.
    fn lying_has_room(
        &self,
        around: &Surroundings<'_>,
        body: EntityId,
        sole: [f64; 2],
        feet_y: f64,
        yaw: f64,
    ) -> bool {
        if !yaw.is_finite() || !sole.iter().all(|v| v.is_finite()) || !feet_y.is_finite() {
            return false;
        }
        let Some(character) = self.world.entity(body).and_then(Entity::character) else {
            return false;
        };
        let posture = self.posture_or_default(body);
        let (a, b, radius) = posture.body_capsule(
            [sole[0], feet_y, sole[1]],
            yaw,
            character,
            BodyPlace::on_foot(true),
        );
        let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
        let length = (dx * dx + dz * dz).sqrt();
        let steps = if radius > 1e-6 {
            ((length / (2.0 * radius))
                .ceil()
                .clamp(1.0, LYING_CHECKS_MAX as f64)) as usize
        } else {
            LYING_CHECKS_MAX
        };
        (0..=steps).all(|n| {
            let share = n as f64 / steps as f64;
            let p = [a[0] + (b[0] - a[0]) * share, a[2] + (b[2] - a[2]) * share];
            p.iter().all(|v| v.is_finite()) && around.push_out(p, feet_y, character, &posture) == p
        })
    }

    /// The drags in the state hash: who drags whom, in id order; nothing while nobody does.
    pub(crate) fn hash_drags(&self, hasher: &mut StateHasher) {
        if self.dragging.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DRAG);
        for (who, body) in &self.dragging {
            hasher.write_u64(who.0);
            hasher.write_u64(body.0);
        }
    }

    /// Writes who drags whom into the document of the running world, as a kept world keeps it
    /// ([`Sim::into_world`]): for every holder, in id order, the `dragging` of its entity's
    /// `character`. The running document had none of it ([`Sim::take_kept_drags`]): this is the
    /// one place the field is written.
    pub(crate) fn keep_drags_in_document(&mut self) {
        let holders: Vec<(EntityId, EntityId)> = self
            .dragging
            .iter()
            .map(|(who, body)| (*who, *body))
            .collect();
        for (who, body) in holders {
            if let Some(character) = self.world.entity_mut(who).and_then(Entity::character_mut) {
                character.dragging = Some(body);
            }
        }
    }

    /// Takes the `dragging` off the characters of `world` that a kept world has dragging
    /// (`Character::dragging`), as [`Sim::take_kept_seats`] takes the seats: from the start on
    /// who drags whom is the run's. Only a character that has no body yet keeps it for
    /// [`Sim::restore_drags`].
    pub(crate) fn take_kept_drags(
        &self,
        world: &mut gamecraft_world::World,
        touched: Option<&[EntityId]>,
    ) -> Vec<(EntityId, EntityId)> {
        let has = |entity: &Entity| entity.character().is_some_and(|c| c.dragging.is_some());
        let ids: Vec<EntityId> = match touched {
            Some(touched) => touched.to_vec(),
            None => world.entities().filter(|e| has(e)).map(|e| e.id).collect(),
        };
        let mut taken = Vec::new();
        for id in ids {
            if !world.entity(id).is_some_and(has) {
                continue;
            }
            let body = world
                .entity_mut(id)
                .and_then(Entity::character_mut)
                .and_then(|character| character.dragging.take());
            if let Some(body) = body
                && !self.bodies.contains_key(&id)
            {
                taken.push((id, body));
            }
        }
        taken
    }

    /// Begins the holds a kept world had ([`Sim::take_kept_drags`]), with no event, for nobody
    /// took hold: the holder and the body are characters of the running world, the body is
    /// down, and nobody else drags it; else the hold is not begun and the reason is said.
    pub(crate) fn restore_drags(&mut self, kept: Vec<(EntityId, EntityId)>) {
        for (who, body) in kept {
            let holder = self.world.entity(who).filter(|e| e.character().is_some());
            let target = self.world.entity(body).filter(|e| e.character().is_some());
            let refused = match (holder, target) {
                (None, _) => format!("entity {who} is no character of the running world"),
                (_, None) => {
                    format!("entity {body}, which it drags, is no character of the running world")
                }
                (_, Some(target)) if !target.is_down() => {
                    format!("entity {body}, which it drags, is not down")
                }
                (_, Some(_)) if self.dragging_of(body).is_some() => {
                    format!(
                        "entity {body} is dragged by entity {} already",
                        self.dragging_of(body).map_or(0, |w| w.0)
                    )
                }
                _ => {
                    self.dragging.insert(who, body);
                    continue;
                }
            };
            self.problem(format!(
                "entity {who} was left dragging entity {body} as its document has it, but {refused}; \
                 it drags nothing"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn the_reasons_have_their_names() {
        assert_eq!(
            serde_json::to_string(&ReleaseReason::Far).unwrap(),
            "\"far\""
        );
        assert_eq!(ReleaseReason::Released.name(), "released");
        assert_eq!(ReleaseReason::Risen.name(), "risen");
    }

    #[test]
    fn the_yaw_of_a_body_lying_along_a_way_puts_its_head_that_way() {
        // Yaw 0 faces north (-z); a lying body has its head to its left, west (-x). So a
        // body whose head is west faces north: yaw 0.
        let yaw = yaw_lying_along([-1.0, 0.0]).unwrap();
        assert!(yaw.abs() < 1e-9 || (yaw - 360.0).abs() < 1e-9, "{yaw}");
        // Head to the south (+z): facing west, yaw 90 (a body's head is to its left).
        let yaw = yaw_lying_along([0.0, 1.0]).unwrap();
        assert!((yaw - 90.0).abs() < 1e-9, "{yaw}");
        // Head to the east: facing south, yaw 180.
        let yaw = yaw_lying_along([1.0, 0.0]).unwrap();
        assert!((yaw - 180.0).abs() < 1e-9, "{yaw}");
        assert!(yaw_lying_along([0.0, 0.0]).is_none());
        // The turn from west to south is counter-clockwise seen from above (a yaw of +90
        // takes north to west, west to south): +90.
        let t = turn_deg([-1.0, 0.0], [0.0, 1.0]);
        assert!((t - 90.0).abs() < 1e-9, "{t}");
        // And from south back to west: the other way round, -90, written as 270.
        let t = turn_deg([0.0, 1.0], [-1.0, 0.0]);
        assert!((t - 270.0).abs() < 1e-9, "{t}");
    }
}
