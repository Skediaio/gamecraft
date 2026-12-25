//! Where the hands of the one in a seat go, and the steering wheel they may hold
//! (`docs/design/physics.md`, *Seats*, since 2026-12-23): points of the vehicle, on a part
//! that turns or on none. For the picture alone: nothing of it is simulated or hashed.

use crate::error::Ctx;
use crate::limits::MAX_COORDINATE_M;
use crate::{RingMount, WorldError};
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};

/// The furthest a hand's point is from its seat's `position`, metres, as the vehicle rests.
pub const SEAT_HAND_REACH_M: f64 = 4.0;
/// How far a steering wheel turns at full lock when its seat does not say, degrees: a turn.
pub const STEERING_WHEEL_TURN_DEG: f64 = 360.0;
/// The most it turns at full lock, degrees: four turns.
pub const STEERING_WHEEL_TURN_MAX_DEG: f64 = 1440.0;
/// How far a hand goes round with the steering wheel, degrees either way: beyond it the rim
/// slides through the hand, as arms do not cross for a whole turn.
pub const STEERING_HAND_TURN_DEG: f64 = 75.0;

/// Where the hands of the one in a seat go.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatHands {
    /// The left hand's point. Left out: the hand is where the pose has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<HandPoint>,
    /// The right hand's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub right: Option<HandPoint>,
}

/// A point a hand holds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandPoint {
    /// Where the palm is, in the entity's own frame (metres from its base along its own axes),
    /// with every part at rest: the mount at a bearing and an elevation of 0, the steering
    /// wheel straight. Required.
    pub at: [f64; 3],
    /// The part that carries it as it turns. Left out: the vehicle itself. Written only when
    /// it is another.
    #[serde(default, skip_serializing_if = "HandCarrier::is_vehicle")]
    pub on: HandCarrier,
}

/// What carries a hand's point ([`HandPoint::on`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandCarrier {
    /// The vehicle: a handle, a dashboard, the edge of a hatch.
    #[default]
    Vehicle,
    /// The ring of the seat's `mount`: it goes round with the bearing.
    Ring,
    /// The cradle of the seat's `mount`: the weapon's grips.
    Cradle,
    /// The seat's `steering_wheel`: its rim.
    SteeringWheel,
}

impl HandCarrier {
    /// Whether it is the vehicle itself: the default, which a point does not write.
    pub fn is_vehicle(&self) -> bool {
        *self == HandCarrier::Vehicle
    }
}

/// The steering wheel of a seat: where it stands and how it turns with the steering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringWheel {
    /// Its centre, in the entity's own frame, metres. Required.
    pub at: [f64; 3],
    /// The axis it turns about, out of the wheel towards the driver, in the entity's own
    /// frame; any length but 0. Required.
    pub axis: [f64; 3],
    /// How far it turns at full lock, degrees, 0 to [`STEERING_WHEEL_TURN_MAX_DEG`]. Left out:
    /// [`STEERING_WHEEL_TURN_DEG`].
    #[serde(default = "default_turn", skip_serializing_if = "is_default_turn")]
    pub turn_deg: f64,
    /// The node of the vehicle's model that is the wheel: drawn turned with it, its origin
    /// anywhere. Left out: no part of the model turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

fn default_turn() -> f64 {
    STEERING_WHEEL_TURN_DEG
}

fn is_default_turn(v: &f64) -> bool {
    *v == STEERING_WHEEL_TURN_DEG
}

impl SteeringWheel {
    /// Its turn about its axis, degrees, for wheels steered by `steer_deg` (positive to the
    /// left) of at most `max_steer_deg`: positive counter-clockwise as its driver sees it, so
    /// to the left. 0 for numbers that give none.
    pub fn turned_deg(&self, steer_deg: f64, max_steer_deg: f64) -> f64 {
        let share = steer_deg / max_steer_deg;
        if share.is_finite() {
            share.clamp(-1.0, 1.0) * self.turn_deg
        } else {
            0.0
        }
    }

    /// Its axis at a length of 1; `None` for one of no length.
    pub fn unit_axis(&self) -> Option<[f64; 3]> {
        let [x, y, z] = self.axis;
        let length = x.phypot(y).phypot(z);
        (length.is_finite() && length > 1.0e-9).then(|| [x / length, y / length, z / length])
    }

    /// Where `point`, one the wheel carries given with the wheel straight, is with the wheel
    /// turned by `deg` degrees; as it is for an axis of no length.
    pub fn carried(&self, deg: f64, point: [f64; 3]) -> [f64; 3] {
        let Some([ux, uy, uz]) = self.unit_axis().filter(|_| deg.is_finite()) else {
            return point;
        };
        let [cx, cy, cz] = self.at;
        let [x, y, z] = [point[0] - cx, point[1] - cy, point[2] - cz];
        let (sin, cos) = deg_to_rad(deg).psin_cos();
        let along = (ux * x + uy * y + uz * z) * (1.0 - cos);
        [
            cx + x * cos + (uy * z - uz * y) * sin + ux * along,
            cy + y * cos + (uz * x - ux * z) * sin + uy * along,
            cz + z * cos + (ux * y - uy * x) * sin + uz * along,
        ]
    }
}

/// How the parts a hand may hold stand: the seat's mount, and how far its steering wheel is
/// turned ([`SteeringWheel::turned_deg`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HandParts {
    /// The ring's bearing, degrees.
    pub bearing_deg: f64,
    /// The cradle's elevation, degrees.
    pub elevation_deg: f64,
    /// The steering wheel's turn, degrees.
    pub steering_deg: f64,
}

impl HandPoint {
    /// Where the point is with the parts as `parts` has them, in the entity's own frame:
    /// carried round with its part. On a part the seat does not have it stays at rest.
    pub fn now(
        &self,
        mount: Option<&RingMount>,
        wheel: Option<&SteeringWheel>,
        parts: &HandParts,
    ) -> [f64; 3] {
        match (self.on, mount, wheel) {
            (HandCarrier::Ring, Some(mount), _) => mount.on_ring(parts.bearing_deg, self.at),
            (HandCarrier::Cradle, Some(mount), _) => {
                let [tx, ty, tz] = mount.trunnion;
                let from = [self.at[0] - tx, self.at[1] - ty, self.at[2] - tz];
                let [x, y, z] = RingMount::orientation(0.0, parts.elevation_deg).turn(from);
                mount.on_ring(parts.bearing_deg, [tx + x, ty + y, tz + z])
            }
            (HandCarrier::SteeringWheel, _, Some(wheel)) => {
                let deg = parts
                    .steering_deg
                    .clamp(-STEERING_HAND_TURN_DEG, STEERING_HAND_TURN_DEG);
                wheel.carried(deg, self.at)
            }
            _ => self.at,
        }
    }
}

/// The hands and the steering wheel of a seat, each within its range; `at` names a field of
/// the seat, whose base is at `position` and which may have a `mount`.
pub(crate) fn validate(
    hands: Option<&SeatHands>,
    wheel: Option<&SteeringWheel>,
    mount: Option<&RingMount>,
    position: [f64; 3],
    ctx: Ctx,
    at: &dyn Fn(&str) -> String,
) -> Result<(), WorldError> {
    let point = |field: &str, p: &[f64; 3]| -> Result<(), WorldError> {
        for (axis, &v) in p.iter().enumerate() {
            ctx.range(
                || at(&format!("{field}[{axis}]")),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        Ok(())
    };
    if let Some(wheel) = wheel {
        point("steering_wheel.at", &wheel.at)?;
        point("steering_wheel.axis", &wheel.axis)?;
        if wheel.unit_axis().is_none() {
            return Err(ctx.invalid(
                at("steering_wheel.axis"),
                format!("[{}, {}, {}]", wheel.axis[0], wheel.axis[1], wheel.axis[2]),
                "it must have a length: the direction out of the wheel towards its driver, \
                 such as [0, 0.4, 0.9]",
            ));
        }
        ctx.range(
            at("steering_wheel.turn_deg"),
            wheel.turn_deg,
            0.0,
            STEERING_WHEEL_TURN_MAX_DEG,
            " degrees",
        )?;
        if let Some(node) = &wheel.node {
            ctx.id(at("steering_wheel.node"), node)?;
            if node.chars().any(char::is_control) {
                return Err(ctx.invalid(
                    at("steering_wheel.node"),
                    "a control character",
                    "it must be the name of a node of the vehicle's model",
                ));
            }
            if mount.is_some_and(|m| m.ring == *node || m.cradle == *node) {
                return Err(ctx.invalid(
                    at("steering_wheel.node"),
                    node,
                    "the seat's `mount` turns that node; name the wheel's own",
                ));
            }
        }
    }
    let Some(hands) = hands else { return Ok(()) };
    for (side, hand) in [("left", &hands.left), ("right", &hands.right)] {
        let Some(hand) = hand else { continue };
        let field = format!("hands.{side}.at");
        point(&field, &hand.at)?;
        let off = (hand.at[0] - position[0])
            .phypot(hand.at[1] - position[1])
            .phypot(hand.at[2] - position[2]);
        if off > SEAT_HAND_REACH_M {
            return Err(ctx.invalid(
                at(&field),
                format!("{off:.3} m from `position`"),
                format!("it must be at most {SEAT_HAND_REACH_M} m from the seat's `position`"),
            ));
        }
        let (needs, there) = match hand.on {
            HandCarrier::Vehicle => continue,
            HandCarrier::Ring => ("ring", mount.is_some()),
            HandCarrier::Cradle => ("cradle", mount.is_some()),
            HandCarrier::SteeringWheel => ("steering_wheel", wheel.is_some()),
        };
        if !there {
            let part = if needs == "steering_wheel" {
                needs
            } else {
                "mount"
            };
            return Err(ctx.invalid(
                at(&format!("hands.{side}.on")),
                needs,
                format!("the seat has no `{part}` to carry it; give one, or leave `on` out"),
            ));
        }
    }
    Ok(())
}
