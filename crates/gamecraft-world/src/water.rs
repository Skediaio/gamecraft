//! Water: an area of the ground plane covered by a flat surface at one level (the `water`
//! component), as VisionCraft's sea level with an outline is.
//!
//! **The recipe** is a level, an outline and a flow: the surface stands `level_m` above the
//! entity's position, over the polygon `outline` (`[x, z]` offsets from the entity's position,
//! turned by its `rotation_y_deg` and multiplied by its scale), or everywhere when the outline
//! is empty (the sea out to the horizon); and the water moves at `flow`, a velocity on the
//! ground plane. A water that is a **river** has a `river` block instead: a strip of water along
//! a course, whose surface falls and whose water runs along it (`river`). Nothing else is
//! stored: whether a point is under water follows from the outline, or the course, and the
//! level, and its depth from the ground there.
//!
//! **The surface is derived** ([`Water::outline_in_world`], [`inside_outline`]): the outline in
//! world axes, and the even-odd rule over it, the rule the renderer's water uses too, so the
//! picture and the simulation agree on where the water is. A point is under water when an area
//! covers it and its ground lies below the area's level; of areas that overlap, the highest
//! surface counts (a lake in a flooded plain is the lake), and so does its flow. A river is one
//! more area, read through the same functions ([`surface_at`]): its level and flow are those of
//! the nearest piece of its course at the point. Everything is `f64` with `+`, `-`, `*` and `/`
//! only: deterministic on every platform.

use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, WATER_FLOW_MAX_MPS, WATER_POINT_GAP_MIN_M, WATER_POINTS_MAX,
};
use crate::river::{River, RiverCourse};
use crate::{Entity, EntityId, World, WorldError};
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};

/// An area of water: a flat surface at a level over an outline of the ground plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Water {
    /// Height of the surface above the entity's position, metres, within ±1e6. Default 0;
    /// written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero_level")]
    pub level_m: f64,
    /// The outline of the area, `[x, z]` offsets from the entity's position in metres (turned
    /// by its `rotation_y_deg`, times its scale): 3 to 64 points, consecutive points (the last
    /// and the first included) at least 0.01 m apart. Empty (the default): water everywhere,
    /// the sea out to the horizon. Written only when it is not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<[f64; 2]>,
    /// How the water flows: its velocity on the ground plane, `[x, z]` in metres per second on
    /// the **world axes** (not the entity's frame: a river goes where it goes, however the
    /// entity that holds its outline is turned or scaled), each within `WATER_FLOW_MAX_MPS`.
    /// Default `[0, 0]`: still water, which carries nothing. Written only when it is not 0 on
    /// both axes, so no file and no hash changes for still water.
    #[serde(default, skip_serializing_if = "is_still")]
    pub flow: [f64; 2],
    /// A river along a line instead of an area: a strip of water of one width along a course,
    /// whose surface falls from point to point and whose water runs along the course, fastest in
    /// mid-stream (`river`). A water is an area (`level_m`, `outline`, `flow`) or a river, never
    /// both: with a river the level is 0, the outline is empty and the flow is still. Not
    /// written when left out, so no file of an area changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river: Option<River>,
}

impl Default for Water {
    /// The sea everywhere at the entity's position, still.
    fn default() -> Self {
        Water {
            level_m: 0.0,
            outline: Vec::new(),
            flow: [0.0; 2],
            river: None,
        }
    }
}

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_zero_level(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

// Still water on both axes: the flow is left out, as the level is when it is 0.
fn is_still(flow: &[f64; 2]) -> bool {
    let [x, z] = *flow;
    is_zero_level(&x) && is_zero_level(&z)
}

impl Water {
    /// Still water `level_m` above its entity over `outline` (empty: everywhere).
    pub fn new(level_m: f64, outline: Vec<[f64; 2]>) -> Water {
        Water {
            level_m,
            outline,
            flow: [0.0; 2],
            river: None,
        }
    }

    /// Water that is `river` along a line (`docs/design/water.md`, *Rivers*).
    pub fn with_river(river: River) -> Water {
        Water {
            river: Some(river),
            ..Water::default()
        }
    }

    /// The same water flowing at `flow` metres per second on the world axes ([`Water::flow`]).
    pub fn with_flow(mut self, flow: [f64; 2]) -> Water {
        self.flow = flow;
        self
    }

    /// The height of the surface in the world: the entity's position plus `level_m`; `None`
    /// when that is not a finite number within the world's coordinate limit.
    pub fn surface_y(&self, entity: &Entity) -> Option<f64> {
        let y = entity.position[1] + self.level_m;
        (y.is_finite() && y.abs() <= MAX_COORDINATE_M).then_some(y)
    }

    /// The outline in world axes: every offset scaled by the entity's scale along x and z and
    /// turned by its yaw, as a road's points are, then moved to the entity's position (its x
    /// and z). Points that are not finite are left out.
    pub fn outline_in_world(&self, entity: &Entity) -> Vec<[f64; 2]> {
        let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
        let [px, _, pz] = entity.position;
        self.outline
            .iter()
            .map(|&[x, z]| {
                let (lx, lz) = (x * entity.scale.x, z * entity.scale.z);
                // Local to world: counter-clockwise seen from above, as the simulation's
                // solids turn.
                let (wx, wz) = (lx * cos + lz * sin, -lx * sin + lz * cos);
                [px + wx, pz + wz]
            })
            .filter(|p| p.iter().all(|v| v.is_finite()))
            .collect()
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        // A water is an area or a river: with a river, nothing of an area is set.
        if let Some(river) = &self.river {
            let n = self.outline.len();
            if n != 0 {
                return Err(ctx.invalid(
                    "water.outline",
                    format!("{n} points"),
                    "a water is an area (an outline) or a river, not both; leave the outline \
                     out with `river`",
                ));
            }
            if !is_zero_level(&self.level_m) {
                return Err(ctx.invalid(
                    "water.level_m",
                    self.level_m,
                    "a river's surface is the levels of its course (`river.levels_m`); leave \
                     this at 0",
                ));
            }
            if !is_still(&self.flow) {
                return Err(ctx.invalid(
                    "water.flow",
                    format!("[{}, {}]", self.flow[0], self.flow[1]),
                    "a river's water runs along its course (`river.speed_mps`); leave the flow \
                     out",
                ));
            }
        }
        ctx.range(
            "water.level_m",
            self.level_m,
            -MAX_COORDINATE_M,
            MAX_COORDINATE_M,
            " metres",
        )?;
        let n = self.outline.len();
        if !self.outline.is_empty() && !(3..=WATER_POINTS_MAX).contains(&n) {
            return Err(ctx.invalid(
                "water.outline",
                format!("{n} points"),
                format!(
                    "an outline has 3 to {WATER_POINTS_MAX} points; leave it out for water \
                     everywhere (the sea)"
                ),
            ));
        }
        for (i, point) in self.outline.iter().enumerate() {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || format!("water.outline[{i}][{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        // The flow: two finite speeds within the named maximum.
        for (axis, &v) in self.flow.iter().enumerate() {
            ctx.range(
                || format!("water.flow[{axis}]"),
                v,
                -WATER_FLOW_MAX_MPS,
                WATER_FLOW_MAX_MPS,
                " metres per second",
            )?;
        }
        // Closed outline: the last point meets the first.
        let pairs = self
            .outline
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some((*a, *b)),
                _ => None,
            })
            .chain(
                self.outline
                    .first()
                    .zip(self.outline.last())
                    .map(|(a, b)| (*b, *a)),
            );
        for (i, (a, b)) in pairs.enumerate() {
            let gap = ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
            if gap.is_nan() || gap < WATER_POINT_GAP_MIN_M {
                let next = if i + 1 < n { i + 1 } else { 0 };
                return Err(ctx.invalid(
                    || format!("water.outline[{next}]"),
                    format!("[{}, {}]", b[0], b[1]),
                    format!(
                        "it is {gap} m from the point before it; consecutive points of an \
                         outline (the last and the first included) must be at least \
                         {WATER_POINT_GAP_MIN_M} m apart"
                    ),
                ));
            }
        }
        if let Some(river) = &self.river {
            river.validate(ctx)?;
        }
        Ok(())
    }
}

/// One water area of a world in world axes: what the simulation, the queries, the navigation
/// and the renderer read. An area (a flat surface at one level over an outline, or everywhere) or
/// a river (a strip along a course): both are asked the same way, at a point
/// ([`WaterArea::surface_at`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterArea {
    /// The entity with the `water` component.
    pub entity: EntityId,
    /// The height of the surface, metres: of a river, at its source (its surface falls along the
    /// course: [`WaterArea::level_at`] at a point).
    pub level: f64,
    /// The outline in world axes; empty: everywhere. A river has none: it is not the sea
    /// ([`WaterArea::is_river"]).
    pub outline: Vec<[f64; 2]>,
    /// How the water flows, `[x, z]` metres per second on the world axes; `[0, 0]` for still
    /// water, and for a flow that is not two finite numbers (validation refuses one). A river's
    /// water runs along its course instead ([`WaterArea::flow_at"]).
    pub flow: [f64; 2],
    /// The river this area is, with its course in world axes; `None` for an area.
    pub river: Option<RiverCourse>,
}

/// The surface that counts at a point: the area it belongs to, how high it is there and how its
/// water moves there ([`surface_at`]). A river's level and flow are those of the nearest piece
/// of its course at the point, so they are read once and given together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSurface<'a> {
    /// The area.
    pub area: &'a WaterArea,
    /// The height of its surface at the point, metres.
    pub level: f64,
    /// How its water moves at the point, `[x, z]` metres per second on the world axes.
    pub flow: [f64; 2],
}

impl WaterArea {
    /// Whether this is a river (a strip along a course), not an area over an outline.
    pub fn is_river(&self) -> bool {
        self.river.is_some()
    }

    /// Whether this is water everywhere (the sea out to the horizon): an area without an
    /// outline. A river has no outline either, and is not this.
    pub fn is_everywhere(&self) -> bool {
        self.outline.is_empty() && self.river.is_none()
    }

    /// Whether the area covers the point (`x`, `z`) of the ground plane: everywhere without an
    /// outline, else by the even-odd rule over the outline ([`inside_outline`]); a river within
    /// half the width of its course ([`RiverCourse::covers`]). An outline with fewer than three
    /// usable points covers nothing.
    pub fn covers(&self, x: f64, z: f64) -> bool {
        if let Some(river) = &self.river {
            return river.covers(x, z);
        }
        if x.is_nan() || z.is_nan() {
            return false;
        }
        self.outline.is_empty() || inside_outline([x, z], &self.outline)
    }

    /// The surface of this area at (`x`, `z`): how high it is there and how its water moves
    /// there, when the area covers the point; `None` elsewhere. An area's level is one height and
    /// its flow one velocity; a river's are those of the nearest piece of its course at the
    /// point ([`RiverCourse::place`]).
    pub fn surface_at(&self, x: f64, z: f64) -> Option<(f64, [f64; 2])> {
        if let Some(river) = &self.river {
            return river.place(x, z).map(|place| (place.level, place.flow));
        }
        self.covers(x, z).then_some((self.level, self.flow))
    }

    /// The height of the surface at (`x`, `z`) when the area covers the point; `None` elsewhere.
    pub fn level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.surface_at(x, z).map(|(level, _)| level)
    }

    /// The height of this area's surface at (`x`, `z`) anyway: as [`WaterArea::level_at`] where
    /// it covers the point, and for a river the level at the nearest point of its course where it
    /// does not (something under a river's surface is flown by it wherever a stretch of its way
    /// ends). An area's own level.
    pub fn level_near(&self, x: f64, z: f64) -> f64 {
        match &self.river {
            Some(river) => river.nearest(x, z).map_or(self.level, |place| place.level),
            None => self.level,
        }
    }

    /// Whether the area's water moves: a flow that is not still, or a river that runs.
    pub fn flows(&self) -> bool {
        self.flow != [0.0; 2] || self.river.as_ref().is_some_and(|r| r.speed_mps != 0.0)
    }

    /// The depth of the water over a point of the ground `feet` high at (`x`, `z`): `None`
    /// when the area does not cover the point or the ground is at or above the surface.
    pub fn depth_over(&self, x: f64, z: f64, feet: f64) -> Option<f64> {
        if !feet.is_finite() {
            return None;
        }
        let depth = self.level_at(x, z)? - feet;
        (depth > 0.0).then_some(depth)
    }

    /// The area of the surface in square metres: that enclosed by the outline, by the shoelace
    /// formula (0 for water everywhere: it has no end, and the callers treat it apart; its sign
    /// says which way the outline runs), or a river's strip along its course.
    pub fn signed_area_m2(&self) -> f64 {
        if let Some(river) = &self.river {
            return river.area_m2();
        }
        let n = self.outline.len();
        let mut sum = 0.0;
        for i in 0..n {
            let Some(a) = self.outline.get(i) else {
                continue;
            };
            let Some(b) = self.outline.get((i + 1) % n.max(1)) else {
                continue;
            };
            sum += a[0] * b[1] - b[0] * a[1];
        }
        sum / 2.0
    }
}

/// Every water area of `world`, in id order of their entities, each with its outline, or its
/// course, in world axes ([`water_area`] per entity).
pub fn water_areas(world: &World) -> Vec<WaterArea> {
    world.entities().filter_map(water_area).collect()
}

/// The water area of the entity `e` has a `water` component for, with its outline or its course
/// in world axes; `None` without one, or when its surface is not a usable height (a river whose
/// course does not lie within the world's coordinate limit has none, as an area whose level lies
/// beyond it has none).
pub fn water_area(e: &Entity) -> Option<WaterArea> {
    let water = e.water()?;
    let flow = water.flow;
    let flow = if flow.iter().all(|v| v.is_finite()) {
        flow
    } else {
        [0.0; 2]
    };
    let level = water.surface_y(e)?;
    let (outline, level, river) = match water.river.as_ref() {
        Some(river) => {
            let course = river.course_in_world(e)?;
            // The river's level is its surface at its source; it has no outline.
            let source = course.points.first().map_or(level, |p| p[1]);
            (Vec::new(), source, Some(course))
        }
        None => (water.outline_in_world(e), level, None),
    };
    Some(WaterArea {
        entity: e.id,
        level,
        outline,
        flow,
        river,
    })
}

/// Of `areas`, the surface that counts at (`x`, `z`): that of the highest level among the areas
/// that cover the point, with the level and the flow it has there. `None` on dry land. Of two as
/// high, the first in id order.
pub fn surface_at(areas: &[WaterArea], x: f64, z: f64) -> Option<WaterSurface<'_>> {
    let mut best: Option<WaterSurface<'_>> = None;
    for area in areas {
        if let Some((level, flow)) = area.surface_at(x, z)
            && best.is_none_or(|b| level > b.level)
        {
            best = Some(WaterSurface { area, level, flow });
        }
    }
    best
}

/// The depth of the water over a point of the ground `feet` high at (`x`, `z`): that of the
/// surface that counts there ([`surface_at`]); `None` on dry land and for feet that are not a
/// number.
pub fn depth_at(areas: &[WaterArea], x: f64, z: f64, feet: f64) -> Option<f64> {
    if !feet.is_finite() {
        return None;
    }
    let depth = surface_at(areas, x, z)?.level - feet;
    (depth > 0.0).then_some(depth)
}

/// How the water flows at (`x`, `z`): the flow of the surface that counts there
/// ([`surface_at`]), `[x, z]` metres per second on the world axes; `None` on dry land. Of
/// areas that overlap, the highest surface's flow counts, as its level does; of two as high,
/// the first in id order. A river's is along its course there, fastest in mid-stream.
pub fn flow_at(areas: &[WaterArea], x: f64, z: f64) -> Option<[f64; 2]> {
    surface_at(areas, x, z).map(|s| s.flow)
}

/// Whether the point `p` (`[x, z]`) lies inside the closed polygon `outline` (its last point
/// joined to its first), by the even-odd rule: a ray from the point crosses the outline's
/// edges an odd number of times. A point exactly on an edge counts as the rounding decides,
/// alike on every platform (no trigonometry, one guarded division). Fewer than three points:
/// never inside.
pub fn inside_outline(p: [f64; 2], outline: &[[f64; 2]]) -> bool {
    let n = outline.len();
    if n < 3 || p.iter().any(|v| !v.is_finite()) {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (outline.get(i), outline.get((i + 1) % n)) else {
            continue;
        };
        // An edge whose ends lie on different sides of the point's z crosses the ray the
        // point sends towards +x somewhere: inside when that is to the right of the point.
        // The two z values differ here, so the division is safe.
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let crossing = (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0];
            if crossing.is_finite() && p[0] < crossing {
                inside = !inside;
            }
        }
    }
    inside
}
