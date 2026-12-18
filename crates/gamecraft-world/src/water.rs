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
//!
//! **A way under water** ([`under_water`]) is measured by the same rule: how many metres of a
//! straight way from one point to another lie under the surface, and its **murk**, what that
//! takes from a sight (each metre of a water takes `1 / visibility_m` of it). An area's surface
//! is flat, so the way is cut exactly where it comes through the level and where it crosses an
//! edge of the outline; a river's slopes, so its water is looked for along the way.

use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, WATER_FLOW_MAX_MPS, WATER_POINT_GAP_MIN_M, WATER_POINTS_MAX,
    WATER_VISIBILITY_DEFAULT_M, WATER_VISIBILITY_MAX_M, WATER_VISIBILITY_MIN_M,
};
use crate::river::{River, RiverCourse};
use crate::{Entity, EntityId, HeightField, World, WorldError};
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
    /// How far the eye reaches through this water, metres, `WATER_VISIBILITY_MIN_M` to
    /// `WATER_VISIBILITY_MAX_M`. A line of sight loses `1 / visibility_m` of its range per
    /// metre of it under the surface, from either side of the surface, and sees nothing through
    /// `visibility_m` of it ([`under_water`]). A river's as an area's. Default
    /// `WATER_VISIBILITY_DEFAULT_M` (10): a clear pond. Written only when it is not that.
    #[serde(
        default = "default_visibility_m",
        skip_serializing_if = "is_default_visibility_m"
    )]
    pub visibility_m: f64,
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
            visibility_m: WATER_VISIBILITY_DEFAULT_M,
            river: None,
        }
    }
}

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_zero_level(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

fn default_visibility_m() -> f64 {
    WATER_VISIBILITY_DEFAULT_M
}

// As the level: only the exact default is left out.
fn is_default_visibility_m(v: &f64) -> bool {
    v.to_bits() == WATER_VISIBILITY_DEFAULT_M.to_bits()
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
            visibility_m: WATER_VISIBILITY_DEFAULT_M,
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

    /// The same water, seen through for `visibility_m` metres ([`Water::visibility_m`]).
    pub fn with_visibility_m(mut self, visibility_m: f64) -> Water {
        self.visibility_m = visibility_m;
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
        if self.river.is_some() {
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
            "water.visibility_m",
            self.visibility_m,
            WATER_VISIBILITY_MIN_M,
            WATER_VISIBILITY_MAX_M,
            " metres",
        )?;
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
    /// ([`WaterArea::is_river`]).
    pub outline: Vec<[f64; 2]>,
    /// How the water flows, `[x, z]` metres per second on the world axes; `[0, 0]` for still
    /// water, and for a flow that is not two finite numbers (validation refuses one). A river's
    /// water runs along its course instead ([`flow_at`]).
    pub flow: [f64; 2],
    /// How far the eye reaches through this water, metres ([`Water::visibility_m`]): a line of
    /// sight under its surface loses `1 / visibility_m` of its range per metre. The default
    /// for a water that does not say a usable number.
    pub visibility_m: f64,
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

    /// Whether the point `position` lies under the surface of this area's water: the area
    /// covers its (`x`, `z`), the point is at or below the surface there, and the ground there
    /// (`heights`, where there is a terrain: without one the whole area is water) lies below
    /// the surface. The rule of [`depth_at`] and of [`under_water`], for one area; of several
    /// that cover a point the highest surface counts ([`surface_at`]). False for a point that
    /// is not finite.
    pub fn submerged_at(&self, position: [f64; 3], heights: Option<&HeightField>) -> bool {
        if !position.iter().all(|c| c.is_finite()) {
            return false;
        }
        let Some((level, _)) = self.surface_at(position[0], position[2]) else {
            return false;
        };
        position[1] <= level
            && heights.is_none_or(|h| {
                h.height_at(position[0], position[2])
                    .is_none_or(|ground| ground < level)
            })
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
    // A visibility that is not a usable number (a water made by hand: validation refuses one)
    // is the default, as a flow that is not two numbers is still.
    let visibility_m = if water.visibility_m.is_finite() && water.visibility_m > 0.0 {
        water.visibility_m
    } else {
        WATER_VISIBILITY_DEFAULT_M
    };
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
        visibility_m,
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

/// Stations along a way at which a river's water is looked for when a sight passes under its
/// sloped surface ([`under_water`]): half a metre, finer than the bank of any river, and the
/// stretch between the last dry station and the first wet one is then halved
/// [`WATER_SIGHT_HALVINGS`] times. A stretch of water shorter than a station that lies between
/// two stations is missed.
pub const WATER_SIGHT_STATION_M: f64 = 0.5;
/// Most stations a way is looked at for a river's water: a way of more than two kilometres
/// through a river's box (a wide river, or one that runs along the way) is looked at more
/// coarsely.
pub const WATER_SIGHT_STATIONS_MAX: usize = 4096;
/// Halvings of the stretch between the last dry station and the first wet one: to a part in
/// 4 000 million of the stretch.
pub const WATER_SIGHT_HALVINGS: usize = 32;

/// What of a straight way from one point to another lies under water ([`under_water`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnderWater {
    /// How many metres of the way lie under the surface of a water.
    pub length_m: f64,
    /// The murk of the way: over every stretch of it under water, the length of the stretch
    /// over the visibility of the water there ([`WaterArea::visibility_m`]). A metre of water
    /// takes `1 / visibility_m` of a sight, so a sight through a murk of 1 is used up
    /// ([`sight_share`]).
    pub murk: f64,
}

impl UnderWater {
    /// A way that meets no water.
    pub const DRY: UnderWater = UnderWater {
        length_m: 0.0,
        murk: 0.0,
    };
}

/// One stretch of a way under one water ([`under_water_through`]): the metres of the way under
/// its surface, added up over the pieces the way is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterStretch {
    /// The water.
    pub entity: EntityId,
    /// How many metres of the way lie under its surface.
    pub length_m: f64,
    /// How far the eye reaches through it, metres ([`WaterArea::visibility_m`]).
    pub visibility_m: f64,
}

/// The share of a sight left through a murk of `murk` ([`UnderWater::murk`], the rule of
/// `gamecraft_sim::perception`): `1 - murk`, and 0 from a murk of 1 on, so nothing is seen
/// through `visibility_m` metres of a water, whatever the range. 1 for a murk that is not a
/// positive number.
pub fn sight_share(murk: f64) -> f64 {
    if murk.is_nan() || murk <= 0.0 {
        return 1.0;
    }
    (1.0 - murk).clamp(0.0, 1.0)
}

/// What of the straight way from `from` to `to` lies under water, by the rule of [`depth_at`]
/// at every point of it ([`WaterArea::submerged_at`]): under the surface of the water that
/// covers the point, where the ground (`heights`, where there is a terrain: without one the
/// whole area is water) lies below the surface; of several waters that cover a point, the
/// highest surface counts, as everywhere. The same way from `to` to `from` is the same path
/// (its cuts fall where they fall, to the rounding of each way). A way that meets no water, a
/// way of no length and points that are not finite give [`UnderWater::DRY`].
///
/// An area's surface is flat, so the way is cut exactly where it comes through the level and
/// where it crosses an edge of the outline, and each piece between two cuts is under water when
/// its middle is. A river's surface slopes, so its water is looked for along the way, within
/// the river's box, at [`WATER_SIGHT_STATION_M`] stations ([`WATER_SIGHT_STATIONS_MAX`] at the
/// most), and the stretch between the last dry station and the first wet one is halved
/// [`WATER_SIGHT_HALVINGS`] times; a way that never comes within half the width of a river's
/// course, or lies above its highest surface, is in none of it by one look at every piece.
/// Where a river crosses a lake whose level its own level
/// crosses, each piece between two cuts goes to the water that is the higher at the middle of
/// the piece.
pub fn under_water(
    areas: &[WaterArea],
    from: [f64; 3],
    to: [f64; 3],
    heights: Option<&HeightField>,
) -> UnderWater {
    measure(areas, from, to, heights, &mut |_, _| {})
}

/// [`under_water`], and each water the way is under: one [`WaterStretch`] per water, the metres
/// of the way under its surface added up over the pieces that follow each other, in the order
/// the way meets them. Nothing of it when the way meets no water.
pub fn under_water_through(
    areas: &[WaterArea],
    from: [f64; 3],
    to: [f64; 3],
    heights: Option<&HeightField>,
) -> (UnderWater, Vec<WaterStretch>) {
    let mut stretches: Vec<WaterStretch> = Vec::new();
    let under = measure(
        areas,
        from,
        to,
        heights,
        &mut |area, metres| match stretches.last_mut() {
            Some(last) if last.entity == area.entity => last.length_m += metres,
            _ => stretches.push(WaterStretch {
                entity: area.entity,
                length_m: metres,
                visibility_m: visibility_of(area),
            }),
        },
    );
    (under, stretches)
}

/// How far the eye reaches through `area`'s water: its [`WaterArea::visibility_m`] where that
/// is a usable number (validation refuses any other in a document), the default elsewhere, as
/// an area read from a document takes it.
fn visibility_of(area: &WaterArea) -> f64 {
    if area.visibility_m.is_finite() && area.visibility_m > 0.0 {
        area.visibility_m
    } else {
        WATER_VISIBILITY_DEFAULT_M
    }
}

/// A straight way from `from` along `delta`: where the point `t` of it lies, 0 at `from` and 1
/// at its end.
struct Way {
    from: [f64; 3],
    delta: [f64; 3],
    length: f64,
}

impl Way {
    fn at(&self, t: f64) -> [f64; 3] {
        [
            self.from[0] + self.delta[0] * t,
            self.from[1] + self.delta[1] * t,
            self.from[2] + self.delta[2] * t,
        ]
    }
}

/// One stretch of a way under one water: from `from` to `to` of it (0 at the start of the way,
/// 1 at its end), under the water of that index in `areas`.
#[derive(Clone, Copy)]
struct Span {
    from: f64,
    to: f64,
    area: usize,
}

/// What of the way lies under water ([`under_water`]), saying each piece of it to `each` with
/// its water and its length in metres.
fn measure(
    areas: &[WaterArea],
    from: [f64; 3],
    to: [f64; 3],
    heights: Option<&HeightField>,
    each: &mut impl FnMut(&WaterArea, f64),
) -> UnderWater {
    let mut total = UnderWater::DRY;
    if areas.is_empty() || !from.iter().chain(&to).all(|c| c.is_finite()) {
        return total;
    }
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if !(length.is_finite() && length > 0.0) {
        return total;
    }
    let way = Way {
        from,
        delta,
        length,
    };
    let mut spans: Vec<Span> = Vec::new();
    for (index, area) in areas.iter().enumerate() {
        match &area.river {
            Some(river) => river_spans(river, &way, heights, &mut spans, index),
            None => area_spans(area, &way, heights, &mut spans, index),
        }
    }
    if spans.is_empty() {
        return total;
    }
    // The way is cut at the end of every stretch: between two cuts it lies under the same
    // waters.
    let mut cuts: Vec<f64> = spans.iter().flat_map(|span| [span.from, span.to]).collect();
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    for pair in cuts.windows(2) {
        let &[start, end] = pair else {
            continue;
        };
        if end <= start {
            continue;
        }
        let middle = (start + end) * 0.5;
        let point = way.at(middle);
        let level_near = |area: &WaterArea| area.level_near(point[0], point[2]);
        // Of the waters the way lies under here, the highest surface counts; of two as high,
        // the first in id order.
        let mut under: Option<&WaterArea> = None;
        for span in spans
            .iter()
            .filter(|span| span.from <= middle && middle <= span.to)
        {
            let Some(area) = areas.get(span.area) else {
                continue;
            };
            if under.is_none_or(|best| level_near(area) > level_near(best)) {
                under = Some(area);
            }
        }
        if let Some(area) = under {
            let metres = (end - start) * way.length;
            total.length_m += metres;
            total.murk += metres / visibility_of(area);
            each(area, metres);
        }
    }
    total
}

/// Where a way from height `y0` to `y1` is at or below `level`: from `t0` to `t1` of it (0 at
/// the start, 1 at the end); `None` when it is above the level all along.
fn height_span(y0: f64, y1: f64, level: f64) -> Option<(f64, f64)> {
    let (starts_under, ends_under) = (y0 <= level, y1 <= level);
    match (starts_under, ends_under) {
        (true, true) => Some((0.0, 1.0)),
        (false, false) => None,
        (true, false) => Some((0.0, ((level - y0) / (y1 - y0)).clamp(0.0, 1.0))),
        (false, true) => Some((((level - y0) / (y1 - y0)).clamp(0.0, 1.0), 1.0)),
    }
}

/// Where the line from `p` to `q` of the ground plane meets the edge from `a` to `b`: how far
/// along it from `p` (0) to `q` (1), when that lies within the line and the meeting within the
/// edge; `None` when the two are parallel or meet outside either.
fn meeting(p: [f64; 2], q: [f64; 2], a: [f64; 2], b: [f64; 2]) -> Option<f64> {
    let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
    let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
    let (wx, wz) = (a[0] - p[0], a[1] - p[1]);
    let denominator = dx * ez - dz * ex;
    if denominator == 0.0 || !denominator.is_finite() {
        return None;
    }
    let t = (wx * ez - wz * ex) / denominator;
    let u = (wx * dz - wz * dx) / denominator;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// Where the line from `p` to `q` of the ground plane is inside the box from `low` to `high`
/// (each `[x, z]`): from `t0` to `t1` of it (0 at `p`, 1 at `q`); `None` when it misses the
/// box.
fn box_span(p: [f64; 2], q: [f64; 2], (low, high): ([f64; 2], [f64; 2])) -> Option<(f64, f64)> {
    let (mut t0, mut t1): (f64, f64) = (0.0, 1.0);
    for (((p, q), low), high) in p.iter().copied().zip(q).zip(low).zip(high) {
        let d = q - p;
        if d == 0.0 {
            if p < low || p > high {
                return None;
            }
        } else {
            let (a, b) = ((low - p) / d, (high - p) / d);
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    (t1 >= t0).then_some((t0, t1))
}

/// The stretches of `way` under the surface of the area `area`, one flat surface at one level:
/// where the way is at or below the level, over the outline (the even-odd rule), over ground
/// below the level. Exact: the way is cut where it comes through the level and where it crosses
/// an edge of the outline, and each piece between two cuts is under water when its middle is.
fn area_spans(
    area: &WaterArea,
    way: &Way,
    heights: Option<&HeightField>,
    spans: &mut Vec<Span>,
    index: usize,
) {
    let Some((under_from, under_to)) =
        height_span(way.from[1], way.from[1] + way.delta[1], area.level)
    else {
        return;
    };
    let mut cuts = vec![0.0, 1.0, under_from, under_to];
    let (p, q) = (
        [way.from[0], way.from[2]],
        [way.from[0] + way.delta[0], way.from[2] + way.delta[2]],
    );
    // The box around the outline says most ways at once: one that misses it on the ground
    // plane is never over this area.
    let n = area.outline.len();
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for point in &area.outline {
        low = [low[0].min(point[0]), low[1].min(point[1])];
        high = [high[0].max(point[0]), high[1].max(point[1])];
    }
    // A hair beyond the box, so that rounding never turns a way along its side away.
    let beyond = (
        [low[0] - 1e-9, low[1] - 1e-9],
        [high[0] + 1e-9, high[1] + 1e-9],
    );
    if n > 0 && box_span(p, q, beyond).is_none() {
        return;
    }
    for i in 0..n {
        let (Some(a), Some(b)) = (area.outline.get(i), area.outline.get((i + 1) % n)) else {
            continue;
        };
        if let Some(t) = meeting(p, q, *a, *b) {
            cuts.push(t);
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup();
    for pair in cuts.windows(2) {
        let &[start, end] = pair else {
            continue;
        };
        if end <= start {
            continue;
        }
        if area.submerged_at(way.at((start + end) * 0.5), heights) {
            let (from, to) = (start.max(under_from), end.min(under_to));
            if to > from {
                spans.push(Span {
                    from,
                    to,
                    area: index,
                });
            }
        }
    }
}

/// The square of the distance between the segment from `p` to `q` and the segment from `a` to
/// `b` of the ground plane (the closest of their points, Ericson's *Real-Time Collision
/// Detection*, 5.1.9).
fn segment_gap2(p: [f64; 2], q: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (d1, d2, r) = (
        [q[0] - p[0], q[1] - p[1]],
        [b[0] - a[0], b[1] - a[1]],
        [p[0] - a[0], p[1] - a[1]],
    );
    let dot = |u: [f64; 2], v: [f64; 2]| u[0] * v[0] + u[1] * v[1];
    let (along, across, tail) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    let (mut s, mut t) = (0.0, 0.0);
    if along > 0.0 && across <= 0.0 {
        s = (-dot(d1, r) / along).clamp(0.0, 1.0);
    } else if along <= 0.0 && across > 0.0 {
        t = (tail / across).clamp(0.0, 1.0);
    } else if along > 0.0 {
        let head = dot(d1, r);
        let over = dot(d1, d2);
        let denominator = along * across - over * over;
        s = if denominator != 0.0 {
            ((over * tail - head * across) / denominator).clamp(0.0, 1.0)
        } else {
            0.0
        };
        t = (over * s + tail) / across;
        if t < 0.0 {
            t = 0.0;
            s = (-head / along).clamp(0.0, 1.0);
        } else if t > 1.0 {
            t = 1.0;
            s = ((over - head) / along).clamp(0.0, 1.0);
        }
    }
    let (ex, ez) = (
        p[0] + d1[0] * s - (a[0] + d2[0] * t),
        p[1] + d1[1] * s - (a[1] + d2[1] * t),
    );
    ex * ex + ez * ez
}

/// The stretches of `way` under the surface of the river `river`, whose surface slopes along
/// its course: looked for along the way within the river's box ([`under_water`]).
fn river_spans(
    river: &RiverCourse,
    way: &Way,
    heights: Option<&HeightField>,
    spans: &mut Vec<Span>,
    index: usize,
) {
    let (p, q) = (
        [way.from[0], way.from[2]],
        [way.from[0] + way.delta[0], way.from[2] + way.delta[2]],
    );
    let Some((start, end)) = river.bounds().and_then(|bounds| box_span(p, q, bounds)) else {
        return;
    };
    // A way that never comes within half the width of the course, or lies above the river's
    // highest surface all along, is in none of it: said by one look at every piece, before
    // any station is looked at.
    let (mut gap2, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    for (a, b) in river.points.iter().zip(river.points.iter().skip(1)) {
        gap2 = gap2.min(segment_gap2(p, q, [a[0], a[2]], [b[0], b[2]]));
        top = top.max(a[1]).max(b[1]);
    }
    // Half the width where the river is widest: one that narrows is no wider anywhere.
    let reach = river.max_half_width() + 1e-9;
    if gap2 > reach * reach || (way.from[1] > top && way.from[1] + way.delta[1] > top) {
        return;
    }
    let metres = (end - start) * way.length;
    if !metres.is_finite() || metres <= 0.0 {
        return;
    }
    let wet = |t: f64| {
        let point = way.at(t);
        river.place(point[0], point[2]).is_some_and(|place| {
            point[1] <= place.level
                && heights.is_none_or(|h| {
                    h.height_at(point[0], point[2])
                        .is_none_or(|ground| ground < place.level)
                })
        })
    };
    let stations = (metres / WATER_SIGHT_STATION_M)
        .ceil()
        .clamp(1.0, WATER_SIGHT_STATIONS_MAX as f64);
    let n = stations as usize;
    let step = (end - start) / stations;
    let mut push = |from: f64, to: f64| {
        if to > from {
            spans.push(Span {
                from,
                to,
                area: index,
            });
        }
    };
    // The station looked at, and whether its point is in the water; the start of the stretch
    // of water that is open there.
    let (mut t, mut wet_t) = (start, wet(start));
    let mut open = wet_t.then_some(start);
    for k in 1..=n {
        let next = if k == n { end } else { start + step * k as f64 };
        let wet_next = wet(next);
        if wet_t != wet_next {
            // The water's edge is between `t` and `next`: halve the stretch between them,
            // keeping `t` on the side it started.
            let (mut lo, mut hi) = (t, next);
            for _ in 0..WATER_SIGHT_HALVINGS {
                let mid = lo + (hi - lo) * 0.5;
                if !(mid > lo && mid < hi) {
                    break;
                }
                if wet(mid) == wet_t {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            if wet_t {
                // The last point in the water is `lo`.
                if let Some(from) = open.take() {
                    push(from, lo);
                }
            } else {
                // The first point in the water is `hi`.
                open = Some(hi);
            }
        }
        t = next;
        wet_t = wet_next;
    }
    if let Some(from) = open {
        push(from, end);
    }
}
