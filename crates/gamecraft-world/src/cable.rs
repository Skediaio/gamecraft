//! Cables: a thin tube hanging between two points (the `cable` component).
//!
//! **The recipe** is two ends and a sag. An end is an entity's position plus an offset in that
//! entity's frame: `from_entity` with `from`, and `to_entity` with `to`. An end's entity left
//! out is the cable's own entity, and an offset left out is the origin. So a line between two
//! poles is `{"type": "cable", "from_entity": 3, "from": [0, 7, 0], "to_entity": 5, "to": [0, 7,
//! 0], "sag_m": 1.5}`, and a drop from a pole's top to 4 m above its own position is
//! `{"type": "cable", "from": [0, 7, 0], "to": [0, 4, 0]}`.
//!
//! **Nothing else is stored.** Where the ends are follows from the entities
//! ([`Cable::placed`]), so a cable follows an end's entity that moves, and the curve between
//! them is derived by the renderer (`gamecraft_render::cables`): a parabola whose middle hangs
//! `sag_m` below the middle of the line between the ends (`docs/decisions.md`). The entity's
//! scale stretches the offsets along the axes of the entity each end belongs to, as a road's
//! points, and its sag and its radius by the middle of the three, as a plant's size.
//!
//! A cable is a picture: it collides with nothing, and no ray, line of sight or projectile
//! hits it. An end's entity that is not in the world is kept (a pole removed while its line
//! stays): the cable is then not drawn, and the renderer says so. Everything here is `f64`
//! with `+`, `-`, `*` and `/`, and one portable sine and cosine (an entity's yaw):
//! deterministic on every platform.

use crate::error::Ctx;
use crate::limits::{CABLE_RADIUS_MAX_M, CABLE_RADIUS_MIN_M, CABLE_SAG_MAX_M, MAX_COORDINATE_M};
use crate::{Entity, EntityId, World, WorldError};
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};

/// The radius of a cable's tube when its component does not give one, metres.
const DEFAULT_RADIUS_M: f64 = 0.02;

fn default_radius() -> f64 {
    DEFAULT_RADIUS_M
}

fn default_color() -> [f32; 3] {
    [0.05, 0.05, 0.05]
}

fn default_offset() -> [f64; 3] {
    [0.0; 3]
}

/// A cable: a thin tube hanging between two points, each an entity's position plus an offset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    /// The entity the cable starts from, by id; its position plus `from`. Left out: the
    /// cable's own entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_entity: Option<EntityId>,
    /// Where the cable starts: an offset `[x, y, z]` in metres from that entity's position, in
    /// its frame (times its scale along its own axes, turned as the entity is: by its yaw, and
    /// by its pitch and roll when it is tilted), each
    /// within ±1000000. Default `[0, 0, 0]`.
    #[serde(default = "default_offset")]
    pub from: [f64; 3],
    /// The entity the cable ends at, by id; its position plus `to`. Left out: the cable's
    /// own entity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_entity: Option<EntityId>,
    /// Where the cable ends: an offset from that entity's position, as `from`. Default
    /// `[0, 0, 0]`. The two ends must not be the same point by their data (`cable.to` is
    /// refused when both name one entity and one offset).
    #[serde(default = "default_offset")]
    pub to: [f64; 3],
    /// How far the cable hangs below the middle of the line between its ends, metres, 0 to
    /// 1000; 0 is taut. Default 0.
    #[serde(default)]
    pub sag_m: f64,
    /// The radius of its tube, metres, 0.001 to 10. Default 0.02.
    #[serde(default = "default_radius")]
    pub radius_m: f64,
    /// Linear RGB, each channel 0 to 1. Default near black `[0.05, 0.05, 0.05]`.
    #[serde(default = "default_color")]
    pub color: [f32; 3],
}

impl Cable {
    /// A cable hanging `sag_m` from the offset `from` to the offset `to` of its own entity,
    /// with the default radius and colour.
    pub fn between(from: [f64; 3], to: [f64; 3], sag_m: f64) -> Cable {
        Cable {
            from_entity: None,
            from,
            to_entity: None,
            to,
            sag_m,
            radius_m: DEFAULT_RADIUS_M,
            color: default_color(),
        }
    }

    /// The entity the cable starts from: `from_entity`, or the cable's own entity `own`.
    pub fn start_entity(&self, own: EntityId) -> EntityId {
        self.from_entity.unwrap_or(own)
    }

    /// The entity the cable ends at: `to_entity`, or the cable's own entity `own`.
    pub fn end_entity(&self, own: EntityId) -> EntityId {
        self.to_entity.unwrap_or(own)
    }

    /// The cable placed in `world`: both ends, with its sag and radius after its entity's
    /// scale. `None` when an end's entity is not in the world, or when an end is not a finite
    /// point within 1000000 m of the origin: the cable cannot be drawn.
    pub fn placed(&self, own: &Entity, world: &World) -> Option<PlacedCable> {
        let from = Self::point(world, self.start_entity(own.id), self.from)?;
        let to = Self::point(world, self.end_entity(own.id), self.to)?;
        let scale = own.scale.middle();
        Some(PlacedCable {
            from,
            to,
            sag_m: self.sag_m * scale,
            radius_m: self.radius_m * scale,
        })
    }

    /// The position of entity `id` plus `offset` in its frame ([`offset_in_frame`]). `None`
    /// when there is no such entity, or when the point cannot be placed.
    fn point(world: &World, id: EntityId, offset: [f64; 3]) -> Option<[f64; 3]> {
        offset_in_frame(world.entity(id)?, offset)
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        for (name, offset) in [("cable.from", &self.from), ("cable.to", &self.to)] {
            for (axis, &v) in offset.iter().enumerate() {
                ctx.range(
                    || format!("{name}[{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        ctx.range("cable.sag_m", self.sag_m, 0.0, CABLE_SAG_MAX_M, " metres")?;
        ctx.range(
            "cable.radius_m",
            self.radius_m,
            CABLE_RADIUS_MIN_M,
            CABLE_RADIUS_MAX_M,
            " metres",
        )?;
        for (channel, &c) in self.color.iter().enumerate() {
            ctx.range(
                || format!("cable.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        // Both ends on one entity at one offset: the same point, whatever the world.
        if self.from_entity == self.to_entity && self.from == self.to {
            return Err(ctx.invalid(
                "cable.to",
                format!("[{}, {}, {}]", self.to[0], self.to[1], self.to[2]),
                "both ends of the cable would be the same point; give `to` an offset in metres \
                 from the entity (in its frame), or `to_entity` another entity",
            ));
        }
        Ok(())
    }
}

/// The position of `e` plus `offset` in its frame: the offset times the entity's scale along
/// its own axes and turned as the entity is (by its yaw, and by its pitch and roll when it is
/// tilted), then moved to the entity's position. How a cable's ends and a nav link's points are
/// placed. `None` when the point is not a finite number within 1000000 m of the origin on
/// every axis.
pub(crate) fn offset_in_frame(e: &Entity, offset: [f64; 3]) -> Option<[f64; 3]> {
    let [x, y, z] = [
        offset[0] * e.scale.x,
        offset[1] * e.scale.y,
        offset[2] * e.scale.z,
    ];
    let orientation = e.orientation();
    let p = if orientation.is_upright() {
        let (sin, cos) = deg_to_rad(e.rotation_y_deg).psin_cos();
        // Local to world: counter-clockwise seen from above, as the simulation's solids turn.
        [
            e.position[0] + x * cos + z * sin,
            e.position[1] + y,
            e.position[2] - x * sin + z * cos,
        ]
    } else {
        let [tx, ty, tz] = orientation.turn([x, y, z]);
        [e.position[0] + tx, e.position[1] + ty, e.position[2] + tz]
    };
    (p.iter()
        .all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE_M))
    .then_some(p)
}

/// A cable placed in the world: where its ends are, how far it hangs and how thick it is, its
/// entity's scale applied. What the renderer draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedCable {
    /// Where the cable starts.
    pub from: [f64; 3],
    /// Where it ends.
    pub to: [f64; 3],
    /// How far the cable hangs below the middle of the line between its ends, metres.
    pub sag_m: f64,
    /// The radius of its tube, metres.
    pub radius_m: f64,
}
