//! A river along a line: the `river` block of a `water` component ([`crate::Water`]).
//!
//! **The recipe** ([`River`]) is a polyline in the ground plane (`points`, `[x, z]` offsets from
//! the entity's position, turned by its `rotation_y_deg` and times its scale, as a road's points
//! are) with the height of the surface at each of its points (`levels_m`, above the entity's
//! position, times its scale along y), a `width_m` and a `speed_mps` mid-stream. The first point
//! is the source and the last the mouth: the surface never rises from one point to the next, and
//! the water runs from the source to the mouth.
//!
//! **A river may widen and narrow** (`widths_m`): a width at any of its points, the river's
//! `width_m` at a point that names none, in a straight line between two points. The river keeps
//! its discharge and its depth, so where it is narrower it runs faster by the ratio of the
//! widths: `speed_mps` is its mid-stream speed where it is `width_m` wide, and where it is `w`
//! wide the water runs at `speed_mps * width_m / w` ([`RiverCourse::speed_at`]).
//!
//! **A point is in the river** when it lies within half the width of the course
//! ([`RiverCourse::place`]), the width at the station of the course nearest to the point: the
//! nearest piece of the course says so. The surface there stands at
//! the level of the course at the foot of the perpendicular on that piece, linear between the
//! piece's ends, so the surface falls along the course; the water runs along the piece, at
//! `speed_mps` in mid-stream and [`RIVER_BANK_FLOW_SHARE`] of it at the banks ([`flow_profile`]).
//! Where two pieces are as near (a bend: the point lies beyond both cross-sections), the one
//! downstream counts: at the outer bank of a bend the water turns with the river and carries what
//! is there on, not into the bank. Where the course comes back on itself (a crossing), the
//! downstream of two pieces as near counts too: the lower surface of the two.
//!
//! **What follows is derived** ([`River::course_in_world`]) and nothing is stored: the course in
//! world axes is made from the entity's position, yaw and scale when the areas of a world are
//! read ([`crate::water_areas`]), as an outline is. Everything is `f64` with `+`, `-`, `*`, `/`
//! and `sqrt` only (`sqrt` is exact to the last bit on every platform): deterministic on every
//! platform. A course that cannot be read (fewer than two
//! points, a width of 0, a number that is not finite) covers nothing and raises nothing.
//!
//! **A river may cut its bed into the ground** ([`RiverBed`], `crate::bed`): with a `bed` the
//! ground under its water is lowered to a profile across the river's width, deepest at the
//! centre and at the water's edge at the bank. That too is derived, in [`crate::ground`].

use crate::error::Ctx;
use crate::limits::{
    MAX_COORDINATE_M, RIVER_BANK_SLOPE_DEFAULT, RIVER_BANK_SLOPE_MAX, RIVER_BANK_SLOPE_MIN,
    RIVER_BED_BLEND_DEFAULT_M, RIVER_BED_BLEND_MAX_M, RIVER_BED_DEPTH_MAX_M, RIVER_POINTS_MAX,
    RIVER_WIDTH_DEFAULT_M, RIVER_WIDTH_MAX_M, RIVER_WIDTH_MIN_M, WATER_FLOW_MAX_MPS,
    WATER_POINT_GAP_MIN_M,
};
use crate::{Entity, HeightField, WorldError};
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};

/// The share of a river's mid-stream speed that its water still runs at the bank: a bank is
/// shallow and rough, not a wall, so a quarter of the current is left there and the share rises
/// smoothly to the whole of it in mid-stream ([`flow_profile`]).
pub const RIVER_BANK_FLOW_SHARE: f64 = 0.25;

/// Stations along a way at which a river's surface is looked for when something comes down
/// through it ([`RiverCourse::crossing`]): a round's stretch is shorter than a river is wide, so
/// eight stations part a stretch finer than the bank of any river, and the stretch between the
/// last dry station and the first wet one is then halved [`RIVER_CROSSING_HALVINGS`] times.
pub const RIVER_CROSSING_STATIONS: usize = 8;
/// Halvings of the stretch between the last dry station and the first wet one: to a part in
/// 4 000 million of the stretch, under a nanometre of a round's way.
pub const RIVER_CROSSING_HALVINGS: usize = 32;

/// A river: a strip of water of one width along a course, whose surface falls from point to
/// point and whose water runs along the course. The `river` block of a `water` component; a
/// water is an area (`level_m`, `outline`, `flow`) or a river, never both.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct River {
    /// The course, `[x, z]` offsets from the entity's position in metres (turned by its
    /// `rotation_y_deg`, times its scale along x and z), 2 to [`RIVER_POINTS_MAX`] points,
    /// consecutive points at least 0.01 m apart. The source first and the mouth last: the
    /// water runs from the one to the other. Required.
    pub points: Vec<[f64; 2]>,
    /// The height of the surface above the entity's position (times its scale along y) at each
    /// point of the course, metres: exactly one per point, each at most the one before it. A
    /// level is chosen over a fall per metre because a river follows a valley, whose fall is not
    /// the same everywhere: a pool, a rapids, a weir. Required.
    pub levels_m: Vec<f64>,
    /// Width, metres, [`RIVER_WIDTH_MIN_M`] to [`RIVER_WIDTH_MAX_M`] (times the middle of the
    /// entity's scale). Default [`RIVER_WIDTH_DEFAULT_M`], written only when it is not that.
    #[serde(default = "default_width", skip_serializing_if = "is_default_width")]
    pub width_m: f64,
    /// How fast the water runs in mid-stream, metres per second, 0 to
    /// [`WATER_FLOW_MAX_MPS`]; [`RIVER_BANK_FLOW_SHARE`] of it at the banks. Default 0: still
    /// water (a canal), which carries nothing; written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub speed_mps: f64,
    /// The width at each point of the course, metres, for a river that widens and narrows:
    /// none (the default, not written: the river is `width_m` wide all along) or exactly one
    /// per point, each a width of [`RIVER_WIDTH_MIN_M`] to [`RIVER_WIDTH_MAX_M`] or `null` for
    /// a point that takes `width_m`. Between two points the width goes in a straight line. The
    /// discharge is kept: where the river is `w` wide its water runs at
    /// `speed_mps * width_m / w` in mid-stream, which must not pass [`WATER_FLOW_MAX_MPS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub widths_m: Vec<Option<f64>>,
    /// The bed the river cuts into the ground (`crate::bed`): with it the ground under the
    /// water is lowered to a profile across the river's width, `depth_m` deep at the centre.
    /// Left out (the default, not written): no cut, and the ground under the river is whatever
    /// the terrain and the roads say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed: Option<RiverBed>,
}

/// The bed a river cuts into the ground ([`River::bed`]; `crate::bed`): the ground under the
/// water is lowered to a profile across the river's width, deepest at the centre line and
/// coming up to the water's edge at the bank. Nothing is stored of the cut: it follows from
/// these numbers, the course and the ground, and is made again with the ground
/// ([`crate::World::build_ground`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiverBed {
    /// How deep the water is over the centre line of the river, metres, 0 to
    /// [`RIVER_BED_DEPTH_MAX_M`] (times the entity's scale along y): the bed lies that far
    /// under the surface in mid-stream. Required.
    pub depth_m: f64,
    /// The slope of the banks: how many metres the bank runs out for every metre it rises,
    /// from the flat of the bed to the water's edge (2 is a bank of one in two, 1 a bank at 45
    /// degrees), [`RIVER_BANK_SLOPE_MIN`] to [`RIVER_BANK_SLOPE_MAX`]. The bed is flat
    /// `depth_m` down where the river is wide enough for its banks at that slope, and a V where
    /// it is not. Default [`RIVER_BANK_SLOPE_DEFAULT`]; written only when it is not that.
    #[serde(
        default = "default_bank_slope",
        skip_serializing_if = "is_default_bank_slope"
    )]
    pub bank_slope: f64,
    /// How far beyond the bank the ground blends back to the terrain, metres, 0 to
    /// [`RIVER_BED_BLEND_MAX_M`] (times the middle of the entity's scale): where the ground
    /// beside the river stands above its surface, it comes down to the water's edge over this
    /// distance, with a smoothstep. 0: a step at the bank. Default
    /// [`RIVER_BED_BLEND_DEFAULT_M`]; written only when it is not that.
    #[serde(default = "default_blend", skip_serializing_if = "is_default_blend")]
    pub blend_m: f64,
}

fn default_width() -> f64 {
    RIVER_WIDTH_DEFAULT_M
}

fn is_default_width(v: &f64) -> bool {
    *v == RIVER_WIDTH_DEFAULT_M
}

fn default_bank_slope() -> f64 {
    RIVER_BANK_SLOPE_DEFAULT
}

fn default_blend() -> f64 {
    RIVER_BED_BLEND_DEFAULT_M
}

// Bit equality: only the exact default is left out, so every other value reads back the same.
fn is_default_bank_slope(v: &f64) -> bool {
    v.to_bits() == RIVER_BANK_SLOPE_DEFAULT.to_bits()
}

fn is_default_blend(v: &f64) -> bool {
    v.to_bits() == RIVER_BED_BLEND_DEFAULT_M.to_bits()
}

// Bit equality: only the exact 0 is left out, so every other value reads back the same.
fn is_zero(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

impl River {
    /// A river along `points`, its surface at `levels_m` (one per point),
    /// [`RIVER_WIDTH_DEFAULT_M`] wide and still.
    pub fn new(points: Vec<[f64; 2]>, levels_m: Vec<f64>) -> River {
        River {
            points,
            levels_m,
            width_m: RIVER_WIDTH_DEFAULT_M,
            speed_mps: 0.0,
            widths_m: Vec::new(),
            bed: None,
        }
    }

    /// The same river, cutting a bed `depth_m` deep at its centre into the ground
    /// ([`RiverBed`], `crate::bed`).
    pub fn with_bed(mut self, bed: RiverBed) -> River {
        self.bed = Some(bed);
        self
    }

    /// The bed the river cuts into the ground, when it cuts one.
    pub fn bed(&self) -> Option<&RiverBed> {
        self.bed.as_ref()
    }

    /// The same river with a width at each point of its course (`None`: the river's own), or
    /// with none (an empty list: one width all along).
    pub fn with_widths(mut self, widths_m: Vec<Option<f64>>) -> River {
        self.widths_m = widths_m;
        self
    }

    /// The width at point `i` of the course before the entity's scale: the one `widths_m`
    /// names there, else the river's `width_m`.
    pub fn width_at_point(&self, i: usize) -> f64 {
        self.widths_m
            .get(i)
            .copied()
            .flatten()
            .unwrap_or(self.width_m)
    }

    /// The same river `width_m` wide.
    pub fn with_width(mut self, width_m: f64) -> River {
        self.width_m = width_m;
        self
    }

    /// The same river running at `speed_mps` in mid-stream.
    pub fn with_speed(mut self, speed_mps: f64) -> River {
        self.speed_mps = speed_mps;
        self
    }

    /// The bed the river cuts, in world axes (the entity's scale applied); `None` for a river
    /// without a bed, and when its numbers do not scale to finite ones: such a river cuts
    /// nothing.
    pub(crate) fn bed_in_world(&self, e: &Entity) -> Option<RiverBed> {
        let bed = self.bed.as_ref()?;
        let scale = e.scale;
        if ![scale.x, scale.y, scale.z].iter().all(|v| v.is_finite()) {
            return None;
        }
        let bed = bed.scaled(scale.y, scale.middle());
        [bed.depth_m, bed.bank_slope, bed.blend_m]
            .iter()
            .all(|v| v.is_finite())
            .then_some(bed)
    }

    /// The river on `e` in world axes: every point turned by its yaw, scaled and moved to its
    /// position, every level raised by its position and scaled along y, the width times the
    /// middle of its scale. `None` when the entity's position is not a number or a point of the
    /// course does not lie within the world's coordinate limit: then it has no surface, as an
    /// area whose level lies beyond the limit has none.
    pub fn course_in_world(&self, e: &Entity) -> Option<RiverCourse> {
        let [px, py, pz] = e.position;
        let scale = e.scale.middle();
        if !px.is_finite() || !py.is_finite() || !pz.is_finite() || !scale.is_finite() {
            return None;
        }
        let (sin, cos) = deg_to_rad(e.rotation_y_deg).psin_cos();
        let mut points = Vec::with_capacity(self.points.len());
        for (&[x, z], &level) in self.points.iter().zip(&self.levels_m) {
            let (lx, lz) = (x * e.scale.x, z * e.scale.z);
            // Local to world: counter-clockwise seen from above, as the simulation's solids
            // and an area's outline turn.
            let point = [
                px + lx * cos + lz * sin,
                py + level * e.scale.y,
                pz - lx * sin + lz * cos,
            ];
            if !point
                .iter()
                .all(|c| c.is_finite() && c.abs() <= MAX_COORDINATE_M)
            {
                return None;
            }
            points.push(point);
        }
        // A width per point only where one of them is not the river's own: a river of one
        // width is read as it always was, to the bit.
        let widens = self.widths_m.len() == self.points.len()
            && self
                .widths_m
                .iter()
                .flatten()
                .any(|w| w.to_bits() != self.width_m.to_bits());
        let widths_m = if widens {
            (0..self.points.len())
                .map(|i| self.width_at_point(i) * scale)
                .collect()
        } else {
            Vec::new()
        };
        (points.len() >= 2).then_some(RiverCourse {
            points,
            width_m: self.width_m * scale,
            speed_mps: self.speed_mps,
            widths_m,
        })
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let n = self.points.len();
        if !(2..=RIVER_POINTS_MAX).contains(&n) {
            return Err(ctx.invalid(
                "water.river.points",
                format!("{n} points"),
                format!(
                    "a river's course has 2 to {RIVER_POINTS_MAX} points, from its source to \
                     its mouth"
                ),
            ));
        }
        let levels = self.levels_m.len();
        if levels != n {
            return Err(ctx.invalid(
                "water.river.levels_m",
                format!("{levels} heights"),
                format!("one per point of the course: {n}"),
            ));
        }
        ctx.range(
            "water.river.width_m",
            self.width_m,
            RIVER_WIDTH_MIN_M,
            RIVER_WIDTH_MAX_M,
            " metres",
        )?;
        ctx.range(
            "water.river.speed_mps",
            self.speed_mps,
            0.0,
            WATER_FLOW_MAX_MPS,
            " metres per second",
        )?;
        let widths = self.widths_m.len();
        if widths != 0 && widths != n {
            return Err(ctx.invalid(
                "water.river.widths_m",
                format!("{widths} widths"),
                format!(
                    "one per point of the course: {n} (null for a point that takes the river's \
                     width_m), or none for a river of one width"
                ),
            ));
        }
        for (i, width) in self.widths_m.iter().enumerate() {
            let Some(width) = *width else {
                continue;
            };
            ctx.range(
                || format!("water.river.widths_m[{i}]"),
                width,
                RIVER_WIDTH_MIN_M,
                RIVER_WIDTH_MAX_M,
                " metres",
            )?;
            // The discharge is kept, so the water runs faster where the river is narrower.
            let speed = self.speed_mps * self.width_m / width;
            if speed.is_nan() || speed > WATER_FLOW_MAX_MPS {
                let least = self.speed_mps * self.width_m / WATER_FLOW_MAX_MPS;
                return Err(ctx.invalid(
                    || format!("water.river.widths_m[{i}]"),
                    width,
                    format!(
                        "the river keeps its discharge, so its water would run at {speed} m/s \
                         there (speed_mps {} times width_m {} over this width), and at most \
                         {WATER_FLOW_MAX_MPS} m/s is allowed: a width of at least {least} m \
                         here, or a lower speed_mps",
                        self.speed_mps, self.width_m
                    ),
                ));
            }
        }
        for (i, (&[x, z], &level)) in self.points.iter().zip(&self.levels_m).enumerate() {
            for (axis, v) in [x, z].into_iter().enumerate() {
                ctx.range(
                    || format!("water.river.points[{i}][{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
            ctx.range(
                || format!("water.river.levels_m[{i}]"),
                level,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        for (i, (before, point)) in self
            .points
            .iter()
            .zip(self.points.iter().skip(1))
            .enumerate()
        {
            let (dx, dz) = (point[0] - before[0], point[1] - before[1]);
            let gap = (dx * dx + dz * dz).sqrt();
            if gap.is_nan() || gap < WATER_POINT_GAP_MIN_M {
                return Err(ctx.invalid(
                    || format!("water.river.points[{}]", i + 1),
                    format!("[{}, {}]", point[0], point[1]),
                    format!(
                        "it is {gap} m from the point before it; consecutive points of a \
                         river's course must be at least {WATER_POINT_GAP_MIN_M} m apart"
                    ),
                ));
            }
        }
        for (i, (before, level)) in self
            .levels_m
            .iter()
            .zip(self.levels_m.iter().skip(1))
            .enumerate()
        {
            if *level > *before {
                return Err(ctx.invalid(
                    || format!("water.river.levels_m[{}]", i + 1),
                    *level,
                    format!(
                        "a river's surface falls along its course or stays level: at most \
                         {before}, the level at the point before it"
                    ),
                ));
            }
        }
        if let Some(bed) = &self.bed {
            bed.validate(ctx)?;
        }
        Ok(())
    }
}

impl RiverBed {
    /// A bed `depth_m` deep at the centre of the river, with banks of one in
    /// [`RIVER_BANK_SLOPE_DEFAULT`] and a blend of [`RIVER_BED_BLEND_DEFAULT_M`] beyond the
    /// bank.
    pub fn new(depth_m: f64) -> RiverBed {
        RiverBed {
            depth_m,
            bank_slope: RIVER_BANK_SLOPE_DEFAULT,
            blend_m: RIVER_BED_BLEND_DEFAULT_M,
        }
    }

    /// The same bed whose banks run out `bank_slope` metres for every metre they rise.
    pub fn with_bank_slope(mut self, bank_slope: f64) -> RiverBed {
        self.bank_slope = bank_slope;
        self
    }

    /// The same bed whose ground blends back to the terrain over `blend_m` metres beyond the
    /// bank.
    pub fn with_blend_m(mut self, blend_m: f64) -> RiverBed {
        self.blend_m = blend_m;
        self
    }

    /// The bed on an entity scaled `up` along y and `out` along the ground plane: the depth
    /// and the blend are lengths and the slope a run over a rise.
    pub(crate) fn scaled(&self, up: f64, out: f64) -> RiverBed {
        RiverBed {
            depth_m: self.depth_m * up,
            bank_slope: self.bank_slope * out / up,
            blend_m: self.blend_m * out,
        }
    }

    /// How much of the bed's depth the ground is lowered at `across` metres from the centre
    /// line of a river that reaches `half` metres to its bank there: 1 at the centre line and
    /// over the flat of the bed, falling along the bank at its slope to 0 exactly at the
    /// bank, where the bed meets the water's edge; 0 beyond it. With a bank slope of `s`, the
    /// flat is `half - depth * s` wide on each side of the centre where that is positive, and
    /// the bank rises from the flat to the bank at `1 / s`; a river too narrow for that has a
    /// V for a bed, as steep as its width and depth make it. `+`, `-`, `*` and `/` only.
    pub fn share(across_m: f64, half_width_m: f64, depth_m: f64, bank_slope: f64) -> f64 {
        if !(across_m.is_finite() && half_width_m.is_finite()) || across_m < 0.0 {
            return 0.0;
        }
        if across_m >= half_width_m {
            return 0.0;
        }
        let flat = (half_width_m - depth_m * bank_slope).max(0.0);
        if across_m <= flat {
            1.0
        } else {
            ((half_width_m - across_m) / (half_width_m - flat)).clamp(0.0, 1.0)
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        ctx.range(
            "water.river.bed.depth_m",
            self.depth_m,
            0.0,
            RIVER_BED_DEPTH_MAX_M,
            " metres",
        )?;
        ctx.range(
            "water.river.bed.bank_slope",
            self.bank_slope,
            RIVER_BANK_SLOPE_MIN,
            RIVER_BANK_SLOPE_MAX,
            " metres out for every metre of rise",
        )?;
        ctx.range(
            "water.river.bed.blend_m",
            self.blend_m,
            0.0,
            RIVER_BED_BLEND_MAX_M,
            " metres",
        )
    }
}

/// A river's course in world axes: what the simulation, the queries, the navigation and the
/// renderer read ([`River::course_in_world`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RiverCourse {
    /// The centre line of the strip from the source to the mouth: `[x, y, z]` in world axes,
    /// `y` the height of the surface at the point.
    pub points: Vec<[f64; 3]>,
    /// The width of the strip, metres: all along a river of one width, and the width at which
    /// the water runs at `speed_mps` in one that widens and narrows.
    pub width_m: f64,
    /// How fast the water runs in mid-stream where the river is `width_m` wide, metres per
    /// second.
    pub speed_mps: f64,
    /// The width at each point of the course, metres, of a river that widens and narrows: one
    /// per point, linear between two points. Empty: `width_m` all along. A list of another
    /// length is not read (the river is `width_m` wide); one with a width that is not a
    /// positive number makes a course that covers nothing.
    pub widths_m: Vec<f64>,
}

/// Where a point of the ground plane lies in a river ([`RiverCourse::place`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverPlace {
    /// Its distance from the centre line, metres: 0 in mid-stream, half the width at the bank.
    pub across_m: f64,
    /// Half the width of the river at the station of the course nearest to the point, metres:
    /// the point is in the river when `across_m` is at most this.
    pub half_width_m: f64,
    /// The height of the surface there, metres.
    pub level: f64,
    /// The unit direction the water runs there, `[x, z]` on the world axes: along the piece of
    /// the course, downstream.
    pub along: [f64; 2],
    /// How fast the water runs there, `[x, z]` metres per second on the world axes.
    pub flow: [f64; 2],
}

/// How fast the water of a river runs `across_m` from the centre line of a strip `half_width`
/// wide, as a share of its mid-stream speed: the whole of it in mid-stream, falling on a
/// parabola to [`RIVER_BANK_FLOW_SHARE`] at the bank and no further. Fastest in mid-stream where
/// the water is deepest, slowest at the banks where the bed holds it back.
pub fn flow_profile(across_m: f64, half_width: f64) -> f64 {
    if half_width <= 0.0 || !half_width.is_finite() || !across_m.is_finite() {
        return RIVER_BANK_FLOW_SHARE;
    }
    let u = (across_m / half_width).clamp(0.0, 1.0);
    RIVER_BANK_FLOW_SHARE + (1.0 - RIVER_BANK_FLOW_SHARE) * (1.0 - u * u)
}

/// Where a point of the ground plane lies beside one piece of a course, from `a` to `b`
/// ([`beside`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Beside {
    /// The square of the distance from the point to the piece, metres squared.
    pub(crate) d2: f64,
    /// The distance from the point to the piece, metres.
    pub(crate) across_m: f64,
    /// The share of the way along the piece, 0 to 1, of the foot of the perpendicular.
    pub(crate) t: f64,
    /// The piece's length in the ground plane, metres.
    pub(crate) length_m: f64,
    /// The piece's direction in the ground plane, downstream: a unit vector.
    pub(crate) along: [f64; 2],
}

/// Where (`x`, `z`) lies beside the piece of a course from `a` to `b` (`[x, y, z]`): `None` for
/// a piece of no length in the ground plane (the course's points are a hair apart at the least,
/// but a course is read from whatever it was given). Everything is `+`, `-`, `*`, `/` and
/// `sqrt`, on the same bits on every platform.
pub(crate) fn beside(a: [f64; 3], b: [f64; 3], x: f64, z: f64) -> Option<Beside> {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len2 = dx * dx + dz * dz;
    if len2 <= 0.0 || !len2.is_finite() {
        return None;
    }
    let t = (((x - a[0]) * dx + (z - a[2]) * dz) / len2).clamp(0.0, 1.0);
    // The foot of the perpendicular, written so that t = 0 and t = 1 give the very
    // ends: two pieces meeting at a vertex are then as near as each other, to the bit.
    let (ex, ez) = (
        x - ((1.0 - t) * a[0] + t * b[0]),
        z - ((1.0 - t) * a[2] + t * b[2]),
    );
    let d2 = ex * ex + ez * ez;
    let length_m = len2.sqrt();
    Some(Beside {
        d2,
        across_m: d2.sqrt(),
        t,
        length_m,
        along: [dx / length_m, dz / length_m],
    })
}

impl RiverCourse {
    /// A course of `points` (`[x, y, z]` in world axes), `width_m` wide, running at `speed_mps`
    /// in mid-stream.
    pub fn new(points: Vec<[f64; 3]>, width_m: f64, speed_mps: f64) -> RiverCourse {
        RiverCourse {
            points,
            width_m,
            speed_mps,
            widths_m: Vec::new(),
        }
    }

    /// The same course with a width at each of its points, metres (an empty list: `width_m`
    /// all along).
    pub fn with_widths(mut self, widths_m: Vec<f64>) -> RiverCourse {
        self.widths_m = widths_m;
        self
    }

    /// Half the river's own width (`width_m`): how far the water reaches from the centre line
    /// of a river of one width. One that widens and narrows: [`RiverCourse::half_width_at`].
    pub fn half_width(&self) -> f64 {
        self.width_m / 2.0
    }

    /// Whether the river widens and narrows: it has a width for each point of its course.
    pub fn varies(&self) -> bool {
        !self.widths_m.is_empty() && self.widths_m.len() == self.points.len()
    }

    /// Half the width at point `i` of the course, metres.
    pub fn half_width_at_point(&self, i: usize) -> f64 {
        if !self.varies() {
            return self.half_width();
        }
        self.widths_m.get(i).map_or(f64::NAN, |w| w / 2.0)
    }

    /// Half the width on piece `piece` of the course (from point `piece` to the next), the
    /// share `t` (0 to 1) of the way along it, metres: linear between the widths of its ends.
    pub fn half_width_at(&self, piece: usize, t: f64) -> f64 {
        if !self.varies() {
            return self.half_width();
        }
        let (a, b) = (
            self.half_width_at_point(piece),
            self.half_width_at_point(piece.saturating_add(1)),
        );
        (1.0 - t) * a + t * b
    }

    /// Half the width where the river is widest, metres: no water lies further from the centre
    /// line. Not a number when a width of the course is not a positive number: such a course
    /// covers nothing.
    pub fn max_half_width(&self) -> f64 {
        if !self.varies() {
            return self.half_width();
        }
        let mut most = 0.0_f64;
        for w in &self.widths_m {
            if !(w.is_finite() && *w > 0.0) {
                return f64::NAN;
            }
            most = most.max(w / 2.0);
        }
        most
    }

    /// How fast the water runs in mid-stream where the river is twice `half_width` wide,
    /// metres per second. The river keeps its discharge and its depth, so the speed times the
    /// width is the same all along: `speed_mps * width_m / width`, twice as fast where the
    /// river is half as wide, and never more than [`WATER_FLOW_MAX_MPS`] (a document's widths
    /// are refused before they give more). A river of one width runs at `speed_mps`.
    pub fn speed_at(&self, half_width: f64) -> f64 {
        if !self.varies() {
            return self.speed_mps;
        }
        let speed = self.speed_mps * (self.half_width() / half_width);
        if speed.is_finite() && half_width > 0.0 {
            speed.clamp(-WATER_FLOW_MAX_MPS, WATER_FLOW_MAX_MPS)
        } else {
            0.0
        }
    }

    /// The nearest piece of the course to (`x`, `z`) and where the point lies beside it, however
    /// far that is: `None` with fewer than two points, or for a point that is not finite. Of two
    /// pieces as near (a shared vertex: the point lies beyond both cross-sections, or the course
    /// crosses itself) the one downstream counts.
    pub fn nearest(&self, x: f64, z: f64) -> Option<RiverPlace> {
        self.nearest_within(x, z, f64::INFINITY, false)
    }

    /// The piece of the course the water at (`x`, `z`) is found from, when the point lies in the
    /// river: within half the width of a piece of the course, the width at the station of that
    /// piece nearest to the point; of several such pieces the nearest, and the one downstream of
    /// two as near ([`RiverCourse::nearest`] elsewhere gives `None`). In a river of one width
    /// that is the nearest piece of all. A course no wider than 0 covers nothing.
    pub fn place(&self, x: f64, z: f64) -> Option<RiverPlace> {
        let reach = self.max_half_width();
        if reach <= 0.0 || !reach.is_finite() {
            return None;
        }
        self.nearest_within(x, z, reach, true)
    }

    /// Whether the point (`x`, `z`) of the ground plane lies in the river: within half the width
    /// of the course.
    pub fn covers(&self, x: f64, z: f64) -> bool {
        self.place(x, z).is_some()
    }

    /// The pieces of the course, from the source to the mouth: the point each starts at and
    /// the point it ends at, `[x, y, z]` in world axes (a course of fewer than two points has
    /// none).
    pub fn pieces(&self) -> impl Iterator<Item = ([f64; 3], [f64; 3])> + '_ {
        self.points
            .iter()
            .zip(self.points.iter().skip(1))
            .map(|(a, b)| (*a, *b))
    }

    /// [`RiverCourse::nearest`] among the pieces that lie within `reach` of (`x`, `z`): a piece
    /// whose box, grown by `reach`, does not hold the point is skipped without a division. With
    /// `wet`, among the pieces whose water holds the point only: those it lies within half the
    /// width of, at its station.
    fn nearest_within(&self, x: f64, z: f64, reach: f64, wet: bool) -> Option<RiverPlace> {
        if self.points.len() < 2 || !x.is_finite() || !z.is_finite() || reach.is_nan() {
            return None;
        }
        let mut best = f64::INFINITY;
        let mut found: Option<RiverPlace> = None;
        for (piece, (a, b)) in self.pieces().enumerate() {
            let [ax, ay, az] = a;
            let [bx, by, bz] = b;
            if x < ax.min(bx) - reach
                || x > ax.max(bx) + reach
                || z < az.min(bz) - reach
                || z > az.max(bz) + reach
            {
                continue;
            }
            let Some(beside) = beside(a, b, x, z) else {
                continue;
            };
            // `<=`: of two pieces as near, the later one, downstream, counts.
            if beside.d2 <= best {
                // The width there, and the mid-stream speed that keeps the discharge at it.
                let half = self.half_width_at(piece, beside.t);
                // Written so that a width that is not a number holds no point.
                if wet && (half.is_nan() || beside.across_m > half) {
                    continue;
                }
                best = beside.d2;
                let speed = self.speed_at(half) * flow_profile(beside.across_m, half);
                found = Some(RiverPlace {
                    across_m: beside.across_m,
                    half_width_m: half,
                    level: (1.0 - beside.t) * ay + beside.t * by,
                    along: [beside.along[0], beside.along[1]],
                    flow: [beside.along[0] * speed, beside.along[1] * speed],
                });
            }
        }
        // The nearest piece, when it is near enough.
        found.filter(|p| p.across_m <= reach)
    }

    /// The length of the course over the ground, metres: the sum of its pieces.
    pub fn length_m(&self) -> f64 {
        self.points
            .iter()
            .zip(self.points.iter().skip(1))
            .map(|(a, b)| {
                let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
                (dx * dx + dz * dz).sqrt()
            })
            .sum()
    }

    /// The area of the river's surface in square metres: the strip along the course and a disc
    /// of its width at either end, which is the set of points within half the width of the
    /// course (0 for a course that cannot be read).
    pub fn area_m2(&self) -> f64 {
        if self.varies() {
            // A trapezoid per piece and half a disc at either end, each of the width there.
            let mut area = 0.0;
            for (piece, (a, b)) in self
                .points
                .iter()
                .zip(self.points.iter().skip(1))
                .enumerate()
            {
                let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
                let across = self.half_width_at_point(piece) + self.half_width_at_point(piece + 1);
                area += (dx * dx + dz * dz).sqrt() * across;
            }
            let source = self.half_width_at_point(0);
            let mouth = self.half_width_at_point(self.points.len().saturating_sub(1));
            area += core::f64::consts::PI / 2.0 * (source * source + mouth * mouth);
            return if area.is_finite() { area.max(0.0) } else { 0.0 };
        }
        let half = self.half_width();
        (self.length_m() * self.width_m + core::f64::consts::PI * half * half).max(0.0)
    }

    /// The box around the river on the ground plane, half the width (where it is widest) beyond
    /// its course on every side: `min [x, z]`, `max [x, z]`; `None` with fewer than two points.
    pub fn bounds(&self) -> Option<([f64; 2], [f64; 2])> {
        let first = *self.points.first()?;
        if self.points.len() < 2 {
            return None;
        }
        // `max` of a number and what is not one is the number: a course that covers nothing
        // has the box of its centre line.
        let half = self.max_half_width().max(0.0);
        let (mut lo, mut hi) = ([first[0], first[2]], [first[0], first[2]]);
        for p in self.points.iter().skip(1) {
            lo = [lo[0].min(p[0]), lo[1].min(p[2])];
            hi = [hi[0].max(p[0]), hi[1].max(p[2])];
        }
        Some(([lo[0] - half, lo[1] - half], [hi[0] + half, hi[1] + half]))
    }

    /// Where a way from `from` to `to` (positions), coming down, first lies in this river's
    /// water: the first point of it that is within half the width of the course, at or below the
    /// surface there, over ground (`ground`, where there is a terrain: without one the whole
    /// strip is water) that lies below the surface. The way is looked at at
    /// [`RIVER_CROSSING_STATIONS`] stations, and the stretch between the last dry one and the
    /// first wet one is halved to the wet side. `None` when the way does not go down, starts in
    /// this water (it is not one that comes into it from the air), never meets it, or lies
    /// nowhere near the river. The rule of a round's stretch ([`crate::water`]).
    pub fn crossing(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        ground: Option<&HeightField>,
    ) -> Option<[f64; 3]> {
        self.meet(from, to, ground, true).map(|(point, _)| point)
    }

    /// Where a way from `from` to `to` (positions), coming up from under this river's surface,
    /// is out of its water: the last point of it that lies in the water, and how far along the
    /// way it is (0 at `from`, 1 at `to`), as [`RiverCourse::crossing`] looks for the first one
    /// coming down, without a ground: the bed is met by what stops a round on the ground.
    /// `None` when the way does not go up, starts out of the water, or stays in it.
    pub fn leaving(&self, from: [f64; 3], to: [f64; 3]) -> Option<([f64; 3], f64)> {
        self.meet(from, to, None, false)
    }

    /// Where a way from `from` to `to` through the surface of the river is: coming `down`,
    /// the first point in the water, with how far along the way it is; coming up, the last one.
    fn meet(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        ground: Option<&HeightField>,
        down: bool,
    ) -> Option<([f64; 3], f64)> {
        if self.points.len() < 2
            || !from.iter().chain(&to).all(|c| c.is_finite())
            || (down && from[1] <= to[1])
            || (!down && from[1] >= to[1])
        {
            return None;
        }
        let ([lox, loz], [hix, hiz]) = self.bounds()?;
        if to[0].min(from[0]) > hix
            || to[0].max(from[0]) < lox
            || to[2].min(from[2]) > hiz
            || to[2].max(from[2]) < loz
        {
            return None;
        }
        let at = |t: f64| {
            [
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
                from[2] + (to[2] - from[2]) * t,
            ]
        };
        let wet = |p: [f64; 3]| {
            self.place(p[0], p[2]).is_some_and(|place| {
                p[1] <= place.level
                    && ground
                        .is_none_or(|h| h.height_at(p[0], p[2]).is_none_or(|g| g < place.level))
            })
        };
        // The way must start on this side of the surface: dry, coming down; wet, coming up.
        if wet(from) == down {
            return None;
        }
        let (mut lo, mut hi) = (0.0, 0.0);
        let mut found = false;
        for k in 1..=RIVER_CROSSING_STATIONS {
            hi = k as f64 / RIVER_CROSSING_STATIONS as f64;
            if wet(at(hi)) == down {
                found = true;
                break;
            }
            lo = hi;
        }
        if !found {
            return None;
        }
        // `hi` is through the surface and `lo` is on the side the way started: halve the
        // stretch between them, keeping `hi` through it.
        for _ in 0..RIVER_CROSSING_HALVINGS {
            let mid = lo + (hi - lo) * 0.5;
            if !(mid > lo && mid < hi) {
                break;
            }
            if wet(at(mid)) == down {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        // Coming down: the first point in the water. Coming up: the last one.
        if down {
            Some((at(hi), hi))
        } else {
            Some((at(lo), lo))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river from (0, 0) to (100, 0), 6 m wide, 10 m high at its source and 9 m at its mouth,
    /// running at 2 m/s.
    fn straight() -> RiverCourse {
        RiverCourse::new(vec![[0.0, 10.0, 0.0], [100.0, 9.0, 0.0]], 6.0, 2.0)
    }

    #[test]
    fn the_profile_is_fastest_mid_stream_and_a_quarter_at_the_bank() {
        assert_eq!(flow_profile(0.0, 3.0), 1.0);
        assert!((flow_profile(1.5, 3.0) - (RIVER_BANK_FLOW_SHARE + 0.75 * 0.75)).abs() < 1e-12);
        assert!((flow_profile(3.0, 3.0) - RIVER_BANK_FLOW_SHARE).abs() < 1e-12);
        assert_eq!(
            flow_profile(5.0, 3.0),
            RIVER_BANK_FLOW_SHARE,
            "no further than at the bank"
        );
        assert_eq!(flow_profile(1.0, 0.0), RIVER_BANK_FLOW_SHARE, "no width");
        assert_eq!(flow_profile(f64::NAN, 3.0), RIVER_BANK_FLOW_SHARE);
    }

    #[test]
    fn a_course_that_cannot_be_read_covers_nothing_and_gives_no_place() {
        for course in [
            RiverCourse::new(Vec::new(), 6.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0]], 6.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, 1.0, 0.0]], 0.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, 1.0, 0.0]], -1.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, 1.0, 0.0]], f64::NAN, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]], 6.0, 1.0),
        ] {
            assert!(course.place(5.0, 0.0).is_none(), "{course:?}");
            assert!(!course.covers(5.0, 0.0));
        }
        let course = straight();
        assert!(course.nearest(f64::NAN, 0.0).is_none());
        assert!(course.nearest(5.0, f64::INFINITY).is_none());
        assert!(course.place(f64::NAN, 0.0).is_none());
        assert_eq!(course.area_m2(), 600.0 + core::f64::consts::PI * 9.0);
        assert!(RiverCourse::new(Vec::new(), 6.0, 1.0).bounds().is_none());
        assert!(
            RiverCourse::new(vec![[0.0, 1.0, 0.0]], 6.0, 1.0)
                .bounds()
                .is_none()
        );
    }
}
