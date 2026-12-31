//! Roads: a centre line with a width that follows the terrain (the `road` component), and the
//! surface derived from it.
//!
//! **The recipe** is a polyline in the ground plane (x, z offsets from the entity's position,
//! turned by its `rotation_y_deg` and multiplied by its `scale`), a width (per point if wanted),
//! a colour, a small lift above the ground and a tier. Heights are not stored: the road lies on
//! whatever ground the terrain builds to, so editing the terrain moves the road with it.
//!
//! **The footprint** ([`Road::footprint`]) is a set of convex pieces in the ground plane: a
//! trapezoid per segment, a circular sector on the outer side of every bend (a round join) and
//! a half disc at each end (`ends: round`), so roads that meet end to end at a point leave no
//! gap. Pieces of one road overlap at bends; they are one surface at one height, so that
//! cannot be seen.
//!
//! **The surface** ([`Road::drape`]) is the footprint clipped against the terrain's triangles
//! (the very ones of [`HeightField`]: each cell split along its diagonal), every clipped
//! polygon lifted by [`Road::surface_offset_m`]. It is therefore exactly the ground plus the
//! offset everywhere, with no sample spacing to choose: no ridge of the terrain can poke
//! through it. Normals are the terrain's vertex normals interpolated, so the road is shaded
//! like the ground under it.
//!
//! **Junctions.** Where two roads overlap, their tiers differ (the engine's `road.add` picks the
//! lowest tier no overlapping road uses, `road.retier` redoes every road), and the higher tier
//! lies [`ROAD_TIER_STEP_M`] per tier higher: never coplanar, so no z-fighting, and the order is
//! data an author can set.
//!
//! **Material and wear** ([`RoadMaterial`], [`RoadWear`]). Left out, the surface is the flat
//! `color`. A `material` names images of the pack's assets, each an asset with its own licence
//! record: a base colour image, a normal map, how many metres one tile of them covers
//! (`repeat_m`: 4 m along and the road's own width across when left out, so the image's edge
//! lines stay at the road's edges) and a tint. `wear` darkens and smooths two bands a quarter of
//! the width from each edge (the wheel tracks), patchy, inside the image's tile. The renderer
//! draws both; a road that has neither keeps its file text.
//!
//! **Ruts** ([`RoadRuts`]). `ruts` sinks the surface of the two wheel tracks (a quarter of the
//! width from each edge, as the wear's) to `depth_m` at the centre of each track and rises to
//! the track's edges, and darkens it in proportion to the depth. To let it sink, the pieces of
//! a rutted road are cut across into bands at the tracks' edges and centres; the walls of the
//! grooves are shaded with the terrain's normal tilted along the place across. Nothing is
//! stored: the sunk surface is derived when the road is draped, and a ray meets it
//! ([`raycast_roads`]). It is a look: nothing sinks into a rut. A road without `ruts` is the
//! mesh it always was.
//!
//! **Texture coordinates** come with every polygon [`Road::drape`] gives: `u` the distance along
//! the centre line in metres, `v` from 0 to 1 across, both taken at the foot of the
//! perpendicular onto the centre line. So they run on from one segment to the next; the one
//! step is on the inside of a bend, where two segments' trapezoids overlap: at most the half
//! width times the sine of the turn. A road with an image ([`Road::drape_textured`], in tiles:
//! [`Road::uv_scale`]) maps its round joins and ends differently, so that the image is not
//! smeared out of a node: over a round join `u` goes on with the angle, true at two thirds of
//! the half width, and the road after the bend goes on from there; `v` stays the distance to
//! the node, so the image's bands go round the bend. A round end takes the plane of its segment,
//! as if the road went on and were cut round. For that every join of a textured road is cut
//! into wedges (`cut_joins`; `docs/decisions.md`, 2026-12-26).
//!
//! **Markings** ([`Road::markings`], `marking`). A road carries lines of paint, each a kind of
//! marking by id. They are derived like the surface: strips along the centre line at their
//! lateral place, dashed, worn and cut where roads lie on top of this one, clipped to the
//! road's footprint and draped on the same terrain triangles [`crate::limits::MARKING_LIFT_M`]
//! above the road's surface ([`Road::drape_markings`]). Over a rutted road the paint is cut
//! out of the road's own triangles, so that it follows the ruts as the surface does
//! ([`paint_over_ruts`]). A road without them keeps its file text and its meshes.
//!
//! **Rays** ([`raycast_roads`]) meet the surface exactly as drawn: the ground lifted by a
//! road's offset is cast against, and the hit counts when it lies in the road's footprint.
//!
//! Everything is `f64` with `+`, `-`, `*`, `/` and `sqrt` only: deterministic on every
//! platform. Nothing here is stored in the document.

use crate::error::Ctx;
use crate::limits::{MARKING_LIFT_M, MARKING_PIECE_MIN_M, MARKING_PIECES_MAX, MARKING_ZONE_STEP_M};
use crate::limits::{
    MAX_COORDINATE_M, ROAD_BALANCE_WINDOW_MAX_M, ROAD_BALANCE_WINDOW_MIN_M, ROAD_CUT_MAX_M,
    ROAD_DRAPE_WORK_MAX, ROAD_GRADE_MAX_PCT, ROAD_LIFT_MAX_M, ROAD_LIFT_MIN_M,
    ROAD_POINT_GAP_MIN_M, ROAD_POINTS_MAX, ROAD_POINTS_MIN, ROAD_RUT_DEPTH_MAX_M,
    ROAD_RUT_DEPTH_MIN_M, ROAD_RUT_WIDTH_MAX_M, ROAD_RUT_WIDTH_MIN_M, ROAD_SHOULDER_MAX_M,
    ROAD_SHOULDER_MIN_M, ROAD_TIER_MAX, ROAD_TIER_STEP_M, ROAD_TILE_ALONG_M, ROAD_TILE_MAX_M,
    ROAD_TILE_MIN_M, ROAD_WALL_MAX_M, ROAD_WALL_MIN_M, ROAD_WEAR_SCALE_MAX_M,
    ROAD_WEAR_SCALE_MIN_M, ROAD_WEAR_STRENGTH_MAX, ROAD_WIDTH_MAX_M, ROAD_WIDTH_MIN_M,
};
use crate::marking::{MarkingPaint, RoadMarking, validate_markings};
use crate::{
    Entity, EntityId, HeightField, MAX_ASSET_PATH_CHARS, MAX_LAYER_NAME_CHARS, World, WorldError,
    is_image_path, is_terrain_layer_name,
};
use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The cosine of the largest angle one straight edge of a round join or end spans (22.5
/// degrees: 16 edges for a full turn).
const ARC_MIN_COS: f64 = 0.923_879_532_511_286_7;
/// Deepest halving of an arc (2^6 edges at most; a half turn needs 8).
const ARC_MAX_DEPTH: u32 = 6;
/// A clipped polygon with less area than this, in square cells, is dropped.
const MIN_CELL_AREA: f64 = 1e-12;
/// Two directions whose cross product is within this are parallel.
const PARALLEL: f64 = 1e-12;
/// The share of the half width at which the image over a round join is true: two thirds, the
/// mean radius of the sector by area. Over a bend `u` goes on with the angle at this radius
/// ([`unroll`]), so the image's squares are half again as long along the arc at the rim, a
/// quarter shorter at the wheel tracks and at most half as long a third of the half width from
/// the node (`docs/decisions.md`, 2026-12-26).
const JOIN_UV_RADIUS_FRAC: f64 = 2.0 / 3.0;
/// A point of a round join nearer than this to its node is the node, where its angle is not
/// defined: it takes the middle of its piece ([`Map::Join::apex`]).
const JOIN_APEX_HAIR_M: f64 = 1e-6;

/// How a road ends at its first and last point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoadEnds {
    /// A half disc: roads that meet end to end at a point join without a gap.
    #[default]
    Round,
    /// Cut square across the last segment.
    Flat,
}

impl RoadEnds {
    /// Both, in the order the engine lists them.
    pub const ALL: [RoadEnds; 2] = [RoadEnds::Round, RoadEnds::Flat];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            RoadEnds::Round => "round",
            RoadEnds::Flat => "flat",
        }
    }
}

fn default_width() -> f64 {
    6.0
}

fn default_color() -> [f32; 3] {
    [0.05, 0.05, 0.055]
}

fn default_lift() -> f64 {
    0.03
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn is_white(tint: &[f32; 3]) -> bool {
    *tint == [1.0; 3]
}

/// How a road's surface is textured: images of the pack's assets, tiles of a size, and a tint.
/// The renderer draws it; without it the surface is the flat `color`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadMaterial {
    /// The base colour image (sRGB), by its path inside the pack's `assets/` folder
    /// (`roads/asphalt.png`). It covers the road in tiles of [`Self::repeat_m`]; the road's
    /// `color` is not used then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// A tangent-space normal map (OpenGL convention: green points up the image), by its path
    /// inside `assets/`; the same tiles as the base image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<String>,
    /// The metres one tile of the images covers, `[along, across]`, each 0.05 to 1000. Left
    /// out: [`ROAD_TILE_ALONG_M`] along and the road's own width across, so one tile spans the
    /// road and its edge lines lie at its edges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_m: Option<[f64; 2]>,
    /// Linear RGB the surface colour is multiplied by, each 0 to 1: the image's colours, or the
    /// road's `color` without a base image. Default white `[1, 1, 1]`: no tint; not written.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub tint: [f32; 3],
}

impl Default for RoadMaterial {
    /// No image, no repeat, no tint: refused by [`Road::validate`] until `base` or `normal`
    /// names one.
    fn default() -> Self {
        RoadMaterial {
            base: None,
            normal: None,
            repeat_m: None,
            tint: white(),
        }
    }
}

impl RoadMaterial {
    /// The paths of its images inside `assets/`, the base colour image first: the assets a
    /// road with this material uses.
    pub fn images(&self) -> impl Iterator<Item = &str> {
        self.base.iter().chain(&self.normal).map(String::as_str)
    }

    /// The tile as [`Road::uv_scale`] uses it on a road `width_m` wide: `[along, across]` in
    /// metres, `repeat_m` or the default for that width.
    pub fn tile_m(&self, width_m: f64) -> [f64; 2] {
        self.repeat_m.unwrap_or([ROAD_TILE_ALONG_M, width_m])
    }
}

/// Wear along a road's wheel tracks, as the renderer draws it: a deterministic darkening and
/// smoothing in two bands a quarter of the width from each edge, strongest in the bands and
/// patchy (noise of features `scale_m` across), nothing at the edges. Inside the image's tile,
/// so it repeats with it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadWear {
    /// How strongly the tracks are worn, 0 to 1: 1 darkens them fully. About 0.3 for a used
    /// road.
    pub strength: f64,
    /// The size of its patches, metres, 0.05 to 1000.
    pub scale_m: f64,
}

/// Where along the width a road's wheel tracks are: the centres of its ruts, as places across
/// (0 to 1): a quarter of the way in from either edge, as the wear's tracks.
const RUT_CENTRES: [f64; 2] = [0.25, 0.75];
/// Ruts at least this deep darken the surface as much as it goes (`road.ruts.depth_m`), in
/// proportion below it, metres.
const RUT_DARKEST_M: f64 = 0.10;
/// The linear factor the surface colour of fully sunk ruts keeps.
const RUT_DARKEST: f64 = 0.55;

/// Ruts along a road's wheel tracks, as the renderer draws them: two bands a quarter of the
/// width from each edge, each `width_m` wide (at most half the road's width: a wider one is
/// drawn that wide), where the surface is sunk to `depth_m` at the centre of the band and
/// rises to its edges, and is darkened in proportion to the depth. Derived from the recipe
/// whenever the surface is ([`Road::drape`]) and never stored; a ray meets the sunk surface
/// ([`raycast_roads`]). The look only: nothing sinks into a rut.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadRuts {
    /// How deep the surface is sunk on the tracks' centres, metres, 0.001 to 0.5.
    pub depth_m: f64,
    /// The width of each track, metres, 0.02 to 100.
    pub width_m: f64,
}

impl RoadRuts {
    /// The linear factor the ruts darken the surface of the tracks with: 1 at no depth, from
    /// [`RUT_DARKEST_M`] deep on [`RUT_DARKEST`].
    pub fn shade(&self) -> f64 {
        let depth = if self.depth_m.is_finite() {
            self.depth_m.max(0.0)
        } else {
            0.0
        };
        1.0 - (depth / RUT_DARKEST_M).min(1.0) * (1.0 - RUT_DARKEST)
    }

    /// Half the width of a track on a road `width_m` wide, metres: half the ruts' `width_m`,
    /// at most a quarter of the road's width.
    pub fn track_half_m(&self, width_m: f64) -> f64 {
        let own = if self.width_m.is_finite() {
            self.width_m.max(0.0) / 2.0
        } else {
            0.0
        };
        let quarter = if width_m.is_finite() {
            width_m.max(0.0) / 4.0
        } else {
            0.0
        };
        own.min(quarter)
    }

    /// How far the surface is sunk at `across` (0 to 1) on a road `width_m` wide: `depth_m` on
    /// each track's centre, less towards the track's edges, nothing outside them.
    pub fn depth_at(&self, across: f64, width_m: f64) -> f64 {
        if !(across.is_finite() && self.depth_m.is_finite()) {
            return 0.0;
        }
        let half = self.track_half_m(width_m);
        if !(half > 0.0 && width_m.is_finite() && width_m > 0.0) {
            return 0.0;
        }
        let mut sunk: f64 = 0.0;
        for c in RUT_CENTRES {
            let q = (across - c).abs() * width_m / half;
            if q < 1.0 {
                sunk = sunk.max(self.depth_m.max(0.0) * (1.0 - q));
            }
        }
        sunk
    }
}

/// Which wall of a rut a polygon of a road's surface lies on ([`DrapedPolygon::rut`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RutBand {
    /// The wall between the track's centre and its edge, on the side of the lower place
    /// across.
    Low,
    /// The wall on the side of the higher place across.
    High,
}

/// A band of the surface inside a rut: the wall of the groove, and for a round join (where
/// the place across is the distance to the node, which is not straight along a chord) that
/// distance in metres at the rut's centre and at the track's edge.
#[derive(Clone, Copy, Debug)]
struct RutWall {
    side: RutBand,
    centre_m: f64,
    edge_m: f64,
}

impl RutWall {
    /// How far the surface is sunk at the distance `from_node_m` from the node on a round
    /// join: `depth_m` at the rut's centre, less towards the track's edge, nothing beyond.
    fn sunk(self, ruts: &RoadRuts, from_node_m: f64) -> f64 {
        let span = (self.edge_m - self.centre_m).abs();
        if !(span > 0.0 && from_node_m.is_finite()) {
            return 0.0;
        }
        let q = (from_node_m - self.centre_m).abs() / span;
        ruts.depth_m.max(0.0) * (1.0 - q).clamp(0.0, 1.0)
    }
}

/// The places across (0 to 1) where a road whose rutted track is the share `r` (0 to 0.25) of
/// its width is cut into bands: the edges, each track's two edges and its centre, in order.
fn rut_edges(r: f64) -> [f64; 9] {
    let r = if r.is_finite() {
        r.clamp(0.0, 0.25)
    } else {
        0.0
    };
    [
        0.0,
        0.25 - r,
        0.25,
        0.25 + r,
        0.5,
        0.75 - r,
        0.75,
        0.75 + r,
        1.0,
    ]
}

/// The bands between consecutive places of `edges` ([`rut_edges`]: 8), lowest first.
fn bands_of(edges: [f64; 9]) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(8);
    let mut rest = edges.as_slice();
    while let [lo, after @ ..] = rest {
        if let [hi, ..] = after {
            out.push((*lo, *hi));
        }
        rest = after;
    }
    out
}

/// The rut band between the places across `lo` and `hi` on a road whose rutted track is the
/// share `r` of its width: `None` outside the ruts, else the wall of the groove.
fn rut_band(lo: f64, hi: f64, r: f64) -> Option<RutBand> {
    let mid = 0.5 * (lo + hi);
    RUT_CENTRES.iter().find_map(|&c| {
        (mid > c - r && mid < c + r).then_some(if mid < c { RutBand::Low } else { RutBand::High })
    })
}

/// The terrain's normal `n` where a rut's wall sinks the surface with the slope `rise` along
/// the horizontal unit direction `across` (the depth grows by `rise` per metre along it): the
/// height's gradient turns by that much, and the normal with it.
fn sunk_normal(n: [f64; 3], across: [f64; 2], rise: f64) -> [f64; 3] {
    let [nx, ny, nz] = n;
    if !(ny > 1e-9 && rise.is_finite() && rise != 0.0) {
        return n;
    }
    let x = nx / ny + rise * across[0];
    let z = nz / ny + rise * across[1];
    let len = (x * x + 1.0 + z * z).sqrt();
    if len.is_finite() && len > 0.0 {
        [x / len, 1.0 / len, z / len]
    } else {
        n
    }
}

/// The horizontal unit direction in which the place across grows at `p` on a piece with `map`.
fn across_dir(map: &Map, segments: &[Segment], p: [f64; 2]) -> [f64; 2] {
    match *map {
        Map::Segment(k) => segments.get(k).map_or([0.0, 0.0], |s| perp(s.u)),
        Map::Join { at, sign, .. } => unit(sub(p, at)).map_or([0.0; 2], |d| scale(d, sign)),
        Map::Lateral { dir, .. } => perp(dir),
        Map::Marking { .. } | Map::Planar { .. } => [0.0, 0.0],
    }
}

/// The size of a tile of a road's image: what [`Road::drape_textured`] divides the road's
/// coordinates by ([`Road::uv_scale`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadUv {
    /// Metres one tile covers along the centre line.
    pub along_m: f64,
    /// Metres one tile covers across; `None`: the road's own width there, so one tile spans the
    /// road however wide it is.
    pub across_m: Option<f64>,
}

impl RoadUv {
    /// A tile of `along_m` metres along the centre line and `across_m` metres across (`None`:
    /// the road's own width).
    pub fn new(along_m: f64, across_m: Option<f64>) -> RoadUv {
        RoadUv { along_m, across_m }
    }
}

/// How the height of a flattening road's bed is chosen along the road ([`RoadFlatten::profile`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoadProfile {
    /// The ground under the centre line, read every few metres and smoothed along the road
    /// ([`crate::flatten`]): the road goes over the ground as it is.
    #[default]
    Follow,
    /// A profile of its own: the mean ground over a window centred at each station, so that cut
    /// and fill balance over the window, brought under `max_grade` everywhere
    /// ([`crate::flatten`], *A balanced profile*).
    Balanced,
}

impl RoadProfile {
    /// Both, in the order the engine lists them.
    pub const ALL: [RoadProfile; 2] = [RoadProfile::Follow, RoadProfile::Balanced];

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            RoadProfile::Follow => "follow",
            RoadProfile::Balanced => "balanced",
        }
    }

    fn is_follow(&self) -> bool {
        *self == RoadProfile::Follow
    }
}

fn default_wall_color() -> [f32; 3] {
    // Concrete, linear.
    [0.2, 0.19, 0.17]
}

fn is_default_wall_color(c: &[f32; 3]) -> bool {
    *c == default_wall_color()
}

/// A retaining wall along a road that flattens the ground ([`RoadFlatten::wall`]): where the
/// road's bed would stand more than `above_m` above or below the ground beside it, the
/// shoulder is not a slope but a wall ([`crate::flatten`], *Retaining walls*): the ground steps
/// at the road's edge, and the step is drawn with this look and is solid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadWall {
    /// The height difference, metres, 0.25 to 1000, above which the shoulder is a wall.
    pub above_m: f64,
    /// Linear RGB of the wall without a `material`. Default concrete `[0.2, 0.19, 0.17]`.
    #[serde(
        default = "default_wall_color",
        skip_serializing_if = "is_default_wall_color"
    )]
    pub color: [f32; 3],
    /// Images of the pack's assets on the wall, in tiles with a tint, as a road's `material`
    /// names them: `u` the metres along the wall's top edge, `v` the metres up it; on its top
    /// `u` and `v` the metres along x and z. Left out, the flat `color`. Not written when left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<RoadMaterial>,
}

/// How a road levels the ground under it ([`Road::flatten`]): the ground takes the height of
/// the road's centre line, smoothed along the road, and blends back to the terrain over a
/// shoulder (`crate::flatten`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadFlatten {
    /// How far beyond each edge of the road the ground blends back to the terrain, metres, 0
    /// to 1000. 0: a step at the edge.
    pub shoulder_m: f64,
    /// The most the ground may be raised or lowered, metres, 0 to 1000; where the road's
    /// height is further away the ground keeps a slope. Left out: no limit. Not written when
    /// left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cut_m: Option<f64>,
    /// How the bed's height is chosen along the road. Default `follow`; not written then.
    #[serde(default, skip_serializing_if = "RoadProfile::is_follow")]
    pub profile: RoadProfile,
    /// Of a `balanced` profile: the steepest grade it may have, percent (8: 8 m of rise over
    /// 100 m), above 0 to 100. Default 8. Read only with `profile: "balanced"`, and refused
    /// with `follow`. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_grade: Option<f64>,
    /// Of a `balanced` profile: the metres of road cut and fill are balanced over, centred on
    /// each station, 8 to 10000. Default 100. Read only with `profile: "balanced"`, and refused
    /// with `follow`. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_window_m: Option<f64>,
    /// A retaining wall where the bed stands high above or deep below the ground beside it.
    /// Left out: a slope everywhere. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<RoadWall>,
    /// The terrain layer (`terrain.layers`, by name) the road's shoulder is painted with: the
    /// ground beside the road, out to half the shoulder, and fading to nothing at its end. A
    /// layer the terrain does not have paints nothing. Left out: nothing is painted. Not written
    /// when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoulder_layer: Option<String>,
}

impl RoadFlatten {
    /// The flattening of `shoulder_m` and `max_cut_m` with every other option as it is by
    /// default: the ground follows, no wall, nothing painted.
    pub const fn new(shoulder_m: f64, max_cut_m: Option<f64>) -> RoadFlatten {
        RoadFlatten {
            shoulder_m,
            max_cut_m,
            profile: RoadProfile::Follow,
            max_grade: None,
            balance_window_m: None,
            wall: None,
            shoulder_layer: None,
        }
    }
}

/// A road: a centre line with a width, lying on the terrain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Road {
    /// The centre line, `[x, z]` offsets from the entity's position in metres (turned by its
    /// `rotation_y_deg`, times its scale), 2 to 4096 points, consecutive points at least
    /// 0.01 m apart. Required.
    pub points: Vec<[f64; 2]>,
    /// Width, metres, 0.1 to 200 (times the entity's scale). Default 6.
    #[serde(default = "default_width")]
    pub width_m: f64,
    /// A width per point, metres, each 0.1 to 200, replacing `width_m`; empty (the default)
    /// or exactly one per point. The width changes linearly along a segment.
    #[serde(default)]
    pub widths_m: Vec<f64>,
    /// Linear RGB, each channel 0 to 1. Default asphalt `[0.05, 0.05, 0.055]`.
    #[serde(default = "default_color")]
    pub color: [f32; 3],
    /// Height of the surface above the ground, metres, 0.005 to 1. Default 0.03.
    #[serde(default = "default_lift")]
    pub lift_m: f64,
    /// Which road is on top where roads overlap, 0 to 7: each tier lies 0.01 m higher.
    /// Default 0.
    #[serde(default)]
    pub tier: u32,
    /// `round` (default) or `flat`.
    #[serde(default)]
    pub ends: RoadEnds,
    /// Images of the pack's assets on the surface, in tiles, with a tint; left out, the flat
    /// `color`. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<RoadMaterial>,
    /// Wear along the wheel tracks; left out, none. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<RoadWear>,
    /// Level the ground under the road: left out, the road lies on the terrain as it is. Not
    /// written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flatten: Option<RoadFlatten>,
    /// Ruts along the wheel tracks; left out, none. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruts: Option<RoadRuts>,
    /// Lines of paint on the road, each a marking kind by id with the road's own place and
    /// stretch; derived ([`Self::drape_markings`]), outside the state hash. Empty (the
    /// default): none, and nothing is written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markings: Vec<RoadMarking>,
}

impl Road {
    /// A road along `points` with every other field at its default.
    pub fn new(points: Vec<[f64; 2]>) -> Road {
        Road {
            points,
            width_m: default_width(),
            widths_m: Vec::new(),
            color: default_color(),
            lift_m: default_lift(),
            tier: 0,
            ends: RoadEnds::Round,
            material: None,
            wear: None,
            flatten: None,
            ruts: None,
            markings: Vec::new(),
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let n = self.points.len();
        if !(ROAD_POINTS_MIN..=ROAD_POINTS_MAX).contains(&n) {
            return Err(ctx.invalid(
                "road.points",
                format!("{n} points"),
                format!(
                    "a road has {ROAD_POINTS_MIN} to {ROAD_POINTS_MAX} points; split a longer \
                     one into several roads"
                ),
            ));
        }
        for (i, point) in self.points.iter().enumerate() {
            for (axis, &v) in point.iter().enumerate() {
                ctx.range(
                    || format!("road.points[{i}][{axis}]"),
                    v,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
        }
        for (i, pair) in self.points.windows(2).enumerate() {
            let &[a, b] = pair else { continue };
            let gap = length(sub(b, a));
            if gap.is_nan() || gap < ROAD_POINT_GAP_MIN_M {
                return Err(ctx.invalid(
                    || format!("road.points[{}]", i + 1),
                    format!("[{}, {}], {gap} m from the point before it", b[0], b[1]),
                    format!(
                        "consecutive points must be at least {ROAD_POINT_GAP_MIN_M} m apart; \
                         leave out the repeated point"
                    ),
                ));
            }
        }
        ctx.range(
            "road.width_m",
            self.width_m,
            ROAD_WIDTH_MIN_M,
            ROAD_WIDTH_MAX_M,
            " metres",
        )?;
        if !self.widths_m.is_empty() && self.widths_m.len() != n {
            return Err(ctx.invalid(
                "road.widths_m",
                format!("{} widths for {n} points", self.widths_m.len()),
                "give exactly one width per point, or none to use road.width_m everywhere",
            ));
        }
        for (i, &w) in self.widths_m.iter().enumerate() {
            ctx.range(
                || format!("road.widths_m[{i}]"),
                w,
                ROAD_WIDTH_MIN_M,
                ROAD_WIDTH_MAX_M,
                " metres",
            )?;
        }
        for (channel, &c) in self.color.iter().enumerate() {
            ctx.range(
                || format!("road.color[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range(
            "road.lift_m",
            self.lift_m,
            ROAD_LIFT_MIN_M,
            ROAD_LIFT_MAX_M,
            " metres",
        )?;
        if self.tier > ROAD_TIER_MAX {
            return Err(ctx.invalid(
                "road.tier",
                self.tier,
                format!("it must be a whole number from 0 to {ROAD_TIER_MAX}"),
            ));
        }
        self.validate_material(ctx)?;
        self.validate_flatten(ctx)?;
        validate_markings(&self.markings, ctx, "road.markings")?;
        // A station beyond the road's end is a mistake, not a line to clip: name the length.
        let total: f64 = self
            .points
            .windows(2)
            .map(|w| match w {
                [a, b] => length(sub(*b, *a)),
                _ => 0.0,
            })
            .sum();
        for (index, m) in self.markings.iter().enumerate() {
            for (name, value) in [("from_m", m.from_m), ("to_m", m.to_m)] {
                let Some(v) = value else { continue };
                if v > total + 1e-6 {
                    return Err(ctx.invalid(
                        format!("road.markings[{index}].{name}"),
                        v,
                        format!("it must be at most {total} metres, the road's length"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The shoulder and the cut limit; the work of flattening depends on the terrain's grid and
    /// is checked with the world (`gamecraft_world::World::validate`).
    fn validate_flatten(&self, ctx: Ctx) -> Result<(), WorldError> {
        let Some(f) = &self.flatten else {
            return Ok(());
        };
        ctx.range(
            "road.flatten.shoulder_m",
            f.shoulder_m,
            ROAD_SHOULDER_MIN_M,
            ROAD_SHOULDER_MAX_M,
            " metres",
        )?;
        if let Some(cut) = f.max_cut_m {
            ctx.range(
                "road.flatten.max_cut_m",
                cut,
                0.0,
                ROAD_CUT_MAX_M,
                " metres",
            )?;
        }
        for (name, value) in [
            ("road.flatten.max_grade", f.max_grade),
            ("road.flatten.balance_window_m", f.balance_window_m),
        ] {
            let Some(v) = value else { continue };
            if f.profile == RoadProfile::Follow {
                return Err(ctx.invalid(
                    name,
                    v,
                    "it is read only with profile \"balanced\", which it belongs to; leave it out \
                     with profile \"follow\"",
                ));
            }
        }
        if let Some(grade) = f.max_grade {
            ctx.range(
                "road.flatten.max_grade",
                grade,
                0.0,
                ROAD_GRADE_MAX_PCT,
                " percent",
            )?;
            if grade == 0.0 {
                return Err(ctx.invalid(
                    "road.flatten.max_grade",
                    0.0,
                    "a grade above 0 percent: a road may not be level over every ground \
                     (use a small one, 0.1, for a nearly level road)",
                ));
            }
        }
        if let Some(window) = f.balance_window_m {
            ctx.range(
                "road.flatten.balance_window_m",
                window,
                ROAD_BALANCE_WINDOW_MIN_M,
                ROAD_BALANCE_WINDOW_MAX_M,
                " metres",
            )?;
        }
        if let Some(wall) = &f.wall {
            ctx.range(
                "road.flatten.wall.above_m",
                wall.above_m,
                ROAD_WALL_MIN_M,
                ROAD_WALL_MAX_M,
                " metres",
            )?;
            if let Some(material) = &wall.material
                && material.base.is_none()
                && material.normal.is_none()
            {
                return Err(ctx.invalid(
                    "road.flatten.wall.material",
                    "no image".to_string(),
                    "it names `base` (a colour image) or `normal` (a normal map) by its path \
                     inside the pack's assets/ folder, or is left out for the flat color",
                ));
            }
            if let Some(material) = &wall.material {
                for (name, image) in [("base", &material.base), ("normal", &material.normal)] {
                    let Some(path) = image else { continue };
                    if !is_image_path(path) {
                        let shown: String = path.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
                        return Err(ctx.invalid(
                            || format!("road.flatten.wall.material.{name}"),
                            format!("{shown:?}"),
                            format!(
                                "it must be a path inside the pack's assets/ folder ending in .png, \
                                 .jpg or .jpeg, 1 to {MAX_ASSET_PATH_CHARS} ASCII letters, digits, \
                                 `-`, `_`, `.` and `/`, without `..`, such as \"walls/concrete.png\""
                            ),
                        ));
                    }
                }
                if let Some([along, across]) = material.repeat_m {
                    ctx.range(
                        "road.flatten.wall.material.repeat_m[0]",
                        along,
                        ROAD_TILE_MIN_M,
                        ROAD_TILE_MAX_M,
                        " metres",
                    )?;
                    ctx.range(
                        "road.flatten.wall.material.repeat_m[1]",
                        across,
                        ROAD_TILE_MIN_M,
                        ROAD_TILE_MAX_M,
                        " metres",
                    )?;
                }
                for (channel, &c) in material.tint.iter().enumerate() {
                    ctx.range(
                        || format!("road.flatten.wall.material.tint[{channel}]"),
                        f64::from(c),
                        0.0,
                        1.0,
                        " (linear RGB)",
                    )?;
                }
            }
            for (channel, &c) in wall.color.iter().enumerate() {
                ctx.range(
                    || format!("road.flatten.wall.color[{channel}]"),
                    f64::from(c),
                    0.0,
                    1.0,
                    " (linear RGB)",
                )?;
            }
        }
        if let Some(layer) = &f.shoulder_layer
            && !is_terrain_layer_name(layer)
        {
            return Err(ctx.invalid(
                "road.flatten.shoulder_layer",
                layer,
                format!(
                    "a terrain layer's name: 1 to {MAX_LAYER_NAME_CHARS} ASCII letters, digits, \
                         `-` and `_`, such as \"dirt\"; the layer is one of terrain.layers"
                ),
            ));
        }
        Ok(())
    }

    /// The material's images, tile and tint, and the wear.
    fn validate_material(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(m) = &self.material {
            if m.base.is_none() && m.normal.is_none() {
                return Err(ctx.invalid(
                    "road.material",
                    "no image".to_string(),
                    "it names `base` (a colour image) or `normal` (a normal map) by its path                      inside the pack's assets/ folder, or is left out for the flat color",
                ));
            }
            for (name, image) in [("base", &m.base), ("normal", &m.normal)] {
                let Some(path) = image else { continue };
                if !is_image_path(path) {
                    let shown: String = path.chars().take(MAX_ASSET_PATH_CHARS + 8).collect();
                    return Err(ctx.invalid(
                        || format!("road.material.{name}"),
                        format!("{shown:?}"),
                        format!(
                            "it must be a path inside the pack's assets/ folder ending in .png, \
                             .jpg or .jpeg, 1 to {MAX_ASSET_PATH_CHARS} ASCII letters, digits, \
                             `-`, `_`, `.` and `/`, without `..`, such as \"roads/asphalt.png\""
                        ),
                    ));
                }
            }
            if let Some([along, across]) = m.repeat_m {
                ctx.range(
                    "road.material.repeat_m[0]",
                    along,
                    ROAD_TILE_MIN_M,
                    ROAD_TILE_MAX_M,
                    " metres",
                )?;
                ctx.range(
                    "road.material.repeat_m[1]",
                    across,
                    ROAD_TILE_MIN_M,
                    ROAD_TILE_MAX_M,
                    " metres",
                )?;
            }
            for (channel, &c) in m.tint.iter().enumerate() {
                ctx.range(
                    || format!("road.material.tint[{channel}]"),
                    f64::from(c),
                    0.0,
                    1.0,
                    " (linear RGB)",
                )?;
            }
        }
        if let Some(r) = &self.ruts {
            ctx.range(
                "road.ruts.depth_m",
                r.depth_m,
                ROAD_RUT_DEPTH_MIN_M,
                ROAD_RUT_DEPTH_MAX_M,
                " metres",
            )?;
            ctx.range(
                "road.ruts.width_m",
                r.width_m,
                ROAD_RUT_WIDTH_MIN_M,
                ROAD_RUT_WIDTH_MAX_M,
                " metres",
            )?;
            // The surface lies `lift_m` above the ground it is drawn over: a rut may not sink
            // it below that ground, which would show through it.
            if r.depth_m.is_finite() && self.lift_m.is_finite() && r.depth_m > self.lift_m {
                return Err(ctx.invalid(
                    "road.ruts.depth_m",
                    r.depth_m,
                    format!(
                        "it must be at most the road's lift_m ({}): the surface lies lift_m \
                         above the ground and a rut sinks it; raise lift_m for deeper ruts",
                        self.lift_m
                    ),
                ));
            }
        }
        if let Some(w) = &self.wear {
            ctx.range(
                "road.wear.strength",
                w.strength,
                0.0,
                ROAD_WEAR_STRENGTH_MAX,
                "",
            )?;
            ctx.range(
                "road.wear.scale_m",
                w.scale_m,
                ROAD_WEAR_SCALE_MIN_M,
                ROAD_WEAR_SCALE_MAX_M,
                " metres",
            )?;
        }
        Ok(())
    }

    /// The tile its texture coordinates come in, for [`Self::drape_textured`]:
    /// `material.repeat_m`, else [`ROAD_TILE_ALONG_M`] along and the road's own width across.
    /// `None` for a road without a `material` and `wear`: nothing of it is textured.
    pub fn uv_scale(&self) -> Option<RoadUv> {
        if self.material.is_none() && self.wear.is_none() {
            return None;
        }
        let (along, across) = match self.material.as_ref().and_then(|m| m.repeat_m) {
            Some([along, across]) => (along, Some(across)),
            None => (ROAD_TILE_ALONG_M, None),
        };
        Some(RoadUv {
            along_m: along,
            across_m: across,
        })
    }

    /// How high the surface lies above the ground, metres: the lift plus
    /// [`ROAD_TIER_STEP_M`] per tier.
    pub fn surface_offset_m(&self) -> f64 {
        self.lift_m + f64::from(self.tier.min(ROAD_TIER_MAX)) * ROAD_TIER_STEP_M
    }

    /// The width at point `i`, metres, before the entity's scale.
    pub fn width_at(&self, i: usize) -> f64 {
        self.widths_m.get(i).copied().unwrap_or(self.width_m)
    }

    /// The centre line in world `[x, z]`, metres, with half the width at each point.
    fn nodes(&self, e: &Entity) -> Vec<Node> {
        let (s, c) = deg_to_rad(e.rotation_y_deg).psin_cos();
        let [px, _, pz] = e.position;
        self.points
            .iter()
            .enumerate()
            .map(|(i, &[x, z])| {
                // The points follow the scale along x and z; the width, which lies across
                // the road whichever way it runs, the middle of the three.
                let (lx, lz) = (x * e.scale.x, z * e.scale.z);
                Node {
                    at: [px + lx * c + lz * s, pz - lx * s + lz * c],
                    half: self.width_at(i) * e.scale.middle() / 2.0,
                    s: 0.0,
                    u: 0.0,
                }
            })
            .collect()
    }

    /// The centre line of the road on `e` in world `[x, z]`, metres.
    pub fn centre_line(&self, e: &Entity) -> Vec<[f64; 2]> {
        self.nodes(e).into_iter().map(|n| n.at).collect()
    }

    /// The centre line on `e` as segments: each with its unit direction, its length and the
    /// distance along the centre line from its start to its ends. A point pair less than a
    /// hair apart (a zero direction) gives no segment.
    pub(crate) fn segments(&self, e: &Entity) -> Vec<Segment> {
        let nodes = self.nodes(e);
        nodes
            .windows(2)
            .scan(0.0, |s, w| {
                let &[a, b] = w else { return Some(None) };
                let d = sub(b.at, a.at);
                let seg = unit(d).map(|u| Segment {
                    a: Node { s: *s, ..a },
                    b: Node {
                        s: *s + length(d),
                        ..b
                    },
                    u,
                    len: length(d),
                });
                if let Some(seg) = &seg {
                    *s = seg.b.s;
                }
                Some(seg)
            })
            .flatten()
            .collect()
    }

    /// The length of the centre line of the road on `e`, metres.
    pub fn length_m(&self, e: &Entity) -> f64 {
        self.nodes(e)
            .windows(2)
            .map(|w| match w {
                [a, b] => length(sub(b.at, a.at)),
                _ => 0.0,
            })
            .sum()
    }

    /// How far world `x`, `z` lies from the road on `e`, metres: 0 on it. The distance to the
    /// centre line less the half width at the foot of the perpendicular (0 within a segment's
    /// reach, round about each end as if every road ended round), at its least over the
    /// segments: the footprint's, about. Not finite for a road with no finite points.
    pub fn clearance(&self, e: &Entity, x: f64, z: f64) -> f64 {
        let nodes = self.nodes(e);
        let mut best = f64::INFINITY;
        for pair in nodes.windows(2) {
            let &[a, b] = pair else { continue };
            let d = sub(b.at, a.at);
            let len2 = dot(d, d);
            let t = if len2 > 0.0 {
                (dot(sub([x, z], a.at), d) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let foot = add(a.at, scale(d, t));
            let half = a.half + t * (b.half - a.half);
            best = best.min(length(sub([x, z], foot)) - half);
        }
        if best.is_finite() {
            best.max(0.0)
        } else {
            best
        }
    }

    /// How far the surfaces of this road (on `e`) and `other` (on `other_e`) are apart,
    /// metres: 0 where they meet. The least, over their segment pairs, of the distance between
    /// the two centre-line segments less both half widths at the nearest points: about, and 0
    /// for roads that overlap.
    pub fn distance_to(&self, e: &Entity, other: &Road, other_e: &Entity) -> f64 {
        let (mine, theirs) = (self.nodes(e), other.nodes(other_e));
        let mut best = f64::INFINITY;
        for pair in mine.windows(2) {
            let &[a, b] = pair else { continue };
            for pair in theirs.windows(2) {
                let &[c, d] = pair else { continue };
                let (ta, tb) = closest_params(a.at, b.at, c.at, d.at);
                let wa = a.half + ta * (b.half - a.half);
                let wc = c.half + tb * (d.half - c.half);
                let gap = length(sub(
                    add(a.at, scale(sub(b.at, a.at), ta)),
                    add(c.at, scale(sub(d.at, c.at), tb)),
                )) - wa
                    - wc;
                best = best.min(gap);
            }
        }
        if best.is_finite() {
            best.max(0.0)
        } else {
            best
        }
    }

    /// The smallest world `[x, z]` box around the road on `e`: `(min, max)`. `None` for a
    /// road without points or with a number that is not finite.
    pub fn bounds(&self, e: &Entity) -> Option<([f64; 2], [f64; 2])> {
        let nodes = self.nodes(e);
        nodes.first()?;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for n in &nodes {
            let [x, z] = n.at;
            lo = [lo[0].min(x - n.half), lo[1].min(z - n.half)];
            hi = [hi[0].max(x + n.half), hi[1].max(z + n.half)];
        }
        let finite = lo.iter().chain(&hi).all(|v| v.is_finite());
        finite.then_some((lo, hi))
    }

    /// The smallest world `[x, z]` box around each segment of the road on `e`, widened on
    /// every side by the larger of the half widths at its ends: the segment's trapezoid, and
    /// the round piece at each of its ends, lie inside. One per segment, in order. What the
    /// spatial index looks for a road in: a long road is found where its segments run.
    pub fn segment_boxes(&self, e: &Entity) -> Vec<([f64; 2], [f64; 2])> {
        let nodes = self.nodes(e);
        let mut out = Vec::with_capacity(nodes.len().saturating_sub(1));
        for pair in nodes.windows(2) {
            let &[a, b] = pair else { continue };
            let half = a.half.max(b.half);
            out.push((
                [a.at[0].min(b.at[0]) - half, a.at[1].min(b.at[1]) - half],
                [a.at[0].max(b.at[0]) + half, a.at[1].max(b.at[1]) + half],
            ));
        }
        out
    }

    /// The road on `e` as convex pieces in world `[x, z]`: a trapezoid per segment, a sector
    /// on the outer side of every bend and, with round ends, a half disc at each end.
    pub fn footprint(&self, e: &Entity) -> Vec<Vec<[f64; 2]>> {
        self.layout(e)
            .pieces
            .into_iter()
            .map(|p| match p {
                Piece::Segment(quad, _) => quad.to_vec(),
                Piece::Round(ring, _) => ring,
            })
            .collect()
    }

    /// The centre line on `e` and its pieces: [`Self::footprint`] with how each piece maps
    /// to the road's coordinates, segments kept apart from the round pieces.
    fn layout(&self, e: &Entity) -> Layout {
        let mut segments = self.segments(e);
        unroll(&mut segments);
        let mut pieces = Vec::with_capacity(segments.len() * 2 + 2);
        for (k, s) in segments.iter().enumerate() {
            let n = perp(s.u);
            pieces.push(Piece::Segment(
                [
                    add(s.a.at, scale(n, s.a.half)),
                    add(s.b.at, scale(n, s.b.half)),
                    sub(s.b.at, scale(n, s.b.half)),
                    sub(s.a.at, scale(n, s.a.half)),
                ],
                Map::Segment(k),
            ));
        }
        for pair in segments.windows(2) {
            let [s0, s1] = pair else { continue };
            let (u0, u1) = (s0.u, s1.u);
            let turn = cross(u0, u1);
            // The join lies on the outer side of the bend: the side the road does not turn to.
            let (from, to, through) = if turn > PARALLEL {
                (neg(perp(u0)), neg(perp(u1)), None)
            } else if turn < -PARALLEL {
                (perp(u0), perp(u1), None)
            } else if dot(u0, u1) < 0.0 {
                // Turning back: the whole half disc ahead is open.
                (perp(u0), neg(perp(u0)), Some(u0))
            } else {
                continue;
            };
            let at = s1.a;
            // The image's station where the join begins: the end of the segment before it
            // (`s1.a.u` already holds the join's arc).
            let u = s0.b.u;
            let map = match through {
                None => Map::Join {
                    at: at.at,
                    s: at.s,
                    u,
                    half: at.half,
                    sign: if turn > PARALLEL { -1.0 } else { 1.0 },
                    d0: from,
                    apex: 0.5 * angle(from, to),
                },
                Some(_) => Map::Lateral {
                    at: at.at,
                    s: at.s,
                    u,
                    half: at.half,
                    dir: u0,
                },
            };
            pieces.push(Piece::Round(sector(at, from, to, through), map));
        }
        if self.ends == RoadEnds::Round
            && let (Some(first), Some(last)) = (segments.first(), segments.last())
        {
            let n = perp(first.u);
            pieces.push(Piece::Round(
                sector(first.a, n, neg(n), Some(neg(first.u))),
                Map::Lateral {
                    at: first.a.at,
                    s: first.a.s,
                    u: first.a.u,
                    half: first.a.half,
                    dir: first.u,
                },
            ));
            let n = perp(last.u);
            pieces.push(Piece::Round(
                sector(last.b, n, neg(n), Some(last.u)),
                Map::Lateral {
                    at: last.b.at,
                    s: last.b.s,
                    u: last.b.u,
                    half: last.b.half,
                    dir: last.u,
                },
            ));
        }
        Layout { segments, pieces }
    }

    /// Whether world `x`, `z` lies on the road on `e` (in one of its [`Road::footprint`]
    /// pieces, edges included).
    pub fn contains(&self, e: &Entity, x: f64, z: f64) -> bool {
        let Some((lo, hi)) = self.bounds(e) else {
            return false;
        };
        if x < lo[0] || x > hi[0] || z < lo[1] || z > hi[1] {
            return false;
        }
        self.footprint(e)
            .iter()
            .any(|piece| convex_contains(piece, [x, z]))
    }

    /// Whether the road on `e` and the road `other` on `other_e` overlap or touch.
    pub fn overlaps(&self, e: &Entity, other: &Road, other_e: &Entity) -> bool {
        let (Some(a), Some(b)) = (self.bounds(e), other.bounds(other_e)) else {
            return false;
        };
        if !boxes_meet(a, b) {
            return false;
        }
        let mine: Vec<(Box2, Vec<[f64; 2]>)> = self
            .footprint(e)
            .into_iter()
            .filter_map(|p| Some((box_of(&p)?, p)))
            .filter(|(bx, _)| boxes_meet(*bx, b))
            .collect();
        other.footprint(other_e).iter().any(|q| {
            let Some(qb) = box_of(q) else { return false };
            mine.iter()
                .any(|(pb, p)| boxes_meet(*pb, qb) && convex_overlap(p, q))
        })
    }

    /// Builds the surface of the road on `e` over the terrain `field` and hands each polygon
    /// to `emit`, in a fixed order: convex, counter-clockwise seen from above, every vertex at
    /// the ground plus [`Road::surface_offset_m`], sunk in its `ruts` where it lies on a wall
    /// of one ([`DrapedPolygon::rut`]), with the terrain's interpolated normal and
    /// its texture coordinates: `u` the distance along the centre line in metres, `v` from 0
    /// to 1 across. Parts of the road beyond the terrain are left out. An error, before
    /// anything is emitted, when the road would take more than [`ROAD_DRAPE_WORK_MAX`] clips.
    pub fn drape(
        &self,
        e: &Entity,
        field: &HeightField,
        emit: &mut dyn FnMut(&DrapedPolygon<'_>),
    ) -> Result<DrapeStats, WorldError> {
        self.drape_uv(e, field, None, emit)
    }

    /// [`Self::drape`] with the texture coordinates in tiles of the image: `u` the distance
    /// along divided by [`RoadUv::along_m`], `v` the place across from 0 to 1 times the width
    /// there over [`RoadUv::across_m`] (left out: 0 to 1, one tile across whatever the width).
    /// The distance along is the road's station as an image needs it, not [`Self::drape`]'s:
    /// over a round join it goes on with the angle, true at two thirds of the half width,
    /// and the road after the bend goes on from there; over a round end it goes straight on.
    /// For that
    /// every join is cut into its wedges, so the mesh has more pieces than [`Self::drape`]'s.
    pub fn drape_textured(
        &self,
        e: &Entity,
        field: &HeightField,
        uv: RoadUv,
        emit: &mut dyn FnMut(&DrapedPolygon<'_>),
    ) -> Result<DrapeStats, WorldError> {
        self.drape_uv(e, field, Some(uv), emit)
    }

    fn drape_uv(
        &self,
        e: &Entity,
        field: &HeightField,
        uv: Option<RoadUv>,
        emit: &mut dyn FnMut(&DrapedPolygon<'_>),
    ) -> Result<DrapeStats, WorldError> {
        if !drapable(field) {
            return Ok(DrapeStats::default());
        }
        let Layout { segments, pieces } = self.layout(e);
        let expected = road_too_big_expected();
        let sliced = slice_pieces(pieces, field.cell_m(), e.id, "road", &expected)?;
        // A rutted road is cut across into bands at its tracks' edges and centres, so its
        // surface can sink between them; any other is the pieces it always was.
        let bands = rut_bands(sliced, self.ruts.as_ref());
        // An image needs every round join in wedges ([`cut_joins`]); a road without one is
        // the mesh it always was.
        let bands = if uv.is_some() {
            cut_joins(bands)
        } else {
            bands
        };
        drape_pieces(
            field,
            &segments,
            bands,
            self.ruts.as_ref(),
            self.surface_offset_m(),
            uv,
            e.id,
            "road",
            &expected,
            &mut |_, p| emit(p),
        )
    }

    /// The paint of the road's markings on `e` over the terrain `field`: the pieces of every
    /// marking of `paints` (each with its kind found), in the order of the list, handed to
    /// `emit` with the marking's index, as [`Self::drape`] hands polygons: convex, on the
    /// terrain's triangles, [`MARKING_LIFT_M`] above the road's own surface, with texture
    /// coordinates for an image (0 to 1 across the line, 0 to 1 along a piece, or along
    /// `length_m` of an unbroken line). Every piece is clipped to the road's footprint, so the
    /// paint never leaves its road; a marking stops [`MarkingPaint`] `stop_m` before a road of
    /// `on_top` (those with a higher tier that overlap it), as `docs/decisions.md` says. An
    /// error, before anything is emitted, when the markings would take more than
    /// [`ROAD_DRAPE_WORK_MAX`] clips or [`MARKING_PIECES_MAX`] pieces. Where two of the road's
    /// pieces overlap (at a bend, as with its own surface) the paint there is handed twice.
    /// Over a rutted road the paint is not draped on the terrain's triangles but cut out of the
    /// triangles of the road's own surface, so that it follows the ruts, a lift above them
    /// everywhere ([`paint_over_ruts`]).
    pub fn drape_markings(
        &self,
        e: &Entity,
        field: &HeightField,
        paints: &[MarkingPaint],
        on_top: &[(&Entity, &Road)],
        emit: &mut dyn FnMut(usize, &DrapedPolygon<'_>),
    ) -> Result<DrapeStats, WorldError> {
        if paints.is_empty() || !drapable(field) {
            return Ok(DrapeStats::default());
        }
        let Layout {
            segments,
            pieces: road,
        } = self.layout(e);
        let road: Vec<Vec<[f64; 2]>> = road
            .into_iter()
            .map(|p| match p {
                Piece::Segment(quad, _) => quad.to_vec(),
                Piece::Round(ring, _) => ring,
            })
            .collect();
        let road_boxes: Vec<Option<Box2>> = road.iter().map(|r| box_of(r)).collect();
        let expected = markings_too_big_expected();
        let too_big = |what: String| WorldError::Invalid {
            entity: Some(e.id),
            field: "road.markings".into(),
            value: what,
            expected: expected.clone(),
        };
        let mut pieces: Vec<Piece> = Vec::new();
        for (index, paint) in paints.iter().enumerate() {
            let spans = marking_spans(&segments, paint, on_top);
            marking_pieces(&segments, paint, index, &spans, &mut |piece| {
                pieces.push(piece)
            });
            if pieces.len() > MARKING_PIECES_MAX {
                return Err(too_big(format!("{} pieces or more", pieces.len())));
            }
        }
        // Cell-long slices, as the road's segments are; then each to the road's footprint.
        let sliced = slice_pieces(pieces, field.cell_m(), e.id, "road.markings", &expected)?;
        let mut clipped: Vec<GroundPiece> = Vec::new();
        for GroundPiece { ring, map, .. } in sliced {
            if map.paint().is_none() {
                continue;
            }
            let Some(box_) = box_of(&ring) else { continue };
            for (road_piece, road_box) in road.iter().zip(&road_boxes) {
                if !road_box.is_some_and(|b| boxes_meet(b, box_)) {
                    continue;
                }
                let mut c = convex_clip(&ring, road_piece);
                dedup_ring(&mut c);
                if c.len() >= 3 && ring_area(&c).abs() >= MIN_PIECE_AREA_M2 {
                    clipped.push(GroundPiece {
                        ring: c,
                        map,
                        wall: None,
                    });
                }
            }
            if clipped.len() > MARKING_PIECES_MAX {
                return Err(too_big(format!("{} pieces or more", clipped.len())));
            }
        }
        match self.ruts.as_ref() {
            // A road without ruts: the paint lies a lift above the terrain's triangles, as its
            // road does, cut by the same triangles.
            None => drape_pieces(
                field,
                &[],
                clipped,
                None,
                self.surface_offset_m() + MARKING_LIFT_M,
                None,
                e.id,
                "road.markings",
                &expected,
                &mut |map, p| {
                    if let Some(index) = map.paint() {
                        emit(index, p);
                    }
                },
            ),
            // A rutted road: the paint is cut out of the triangles of the road's own surface,
            // so that it follows the ruts (2026-12-06, `docs/decisions.md`, *Paint follows the
            // ruts*).
            Some(ruts) => {
                paint_over_ruts(self, e, field, &segments, clipped, ruts, &expected, emit)
            }
        }
    }

    /// The stretches of one marking of the road on `e`, in stationing (metres along the
    /// centre line from its first point) and in order, where its paint lies: the marking's
    /// stretch from `from_m` to `to_m`, dashed by its pattern, its patches of wear left out
    /// ([`crate::marking::patch_kept`]) and cut where the line comes within the kind's `stop_m`
    /// of a road of `on_top` (the roads with a higher tier that overlap this one: there the
    /// road on top would cover the paint). A stretch shorter than [`MARKING_PIECE_MIN_M`] is
    /// left out. What [`Self::drape_markings`] paints.
    pub fn marking_spans(
        &self,
        e: &Entity,
        paint: &MarkingPaint,
        on_top: &[(&Entity, &Road)],
    ) -> Vec<(f64, f64)> {
        marking_spans(&self.segments(e), paint, on_top)
    }
}

/// The stretches of `paint` along the `segments` of a road: see [`Road::marking_spans`].
fn marking_spans(
    segments: &[Segment],
    paint: &MarkingPaint,
    on_top: &[(&Entity, &Road)],
) -> Vec<(f64, f64)> {
    let Some(last) = segments.last() else {
        return Vec::new();
    };
    let total = last.b.s;
    if !total.is_finite() || total <= 0.0 {
        return Vec::new();
    }
    // Hostile numbers never panic `clamp`: a station that is not finite is the road's end.
    let from = paint.from_m.map_or(0.0, |v| {
        if v.is_finite() {
            v.clamp(0.0, total)
        } else {
            0.0
        }
    });
    let to = paint.to_m.map_or(total, |v| {
        if v.is_finite() {
            v.clamp(from, total)
        } else {
            total
        }
    });
    if from >= to {
        return Vec::new();
    }
    let zones = marking_zones(segments, paint, on_top, from, to);
    let mut spans: Vec<(f64, f64)> = Vec::new();
    match paint.kind.pattern {
        None => spans.push((from, to)),
        Some(p) if p.dash_m > 0.0 && p.dash_m + p.gap_m > 0.0 => {
            let period = p.dash_m + p.gap_m;
            let mut s = from;
            while s < to {
                spans.push((s, (s + p.dash_m).min(to)));
                s += period;
            }
        }
        Some(_) => {}
    }
    let spans = cut_spans(spans, &zones);
    let spans = match &paint.kind.wear {
        Some(wear) if wear.scale_m > 0.0 => worn_spans(spans, wear),
        _ => spans,
    };
    // A sliver (under MARKING_PIECE_MIN_M, less a rounding hair) is not painted.
    spans
        .into_iter()
        .filter(|&(s0, s1)| s1 - s0 >= MARKING_PIECE_MIN_M - 1e-9)
        .collect()
}

/// The ground-plane pieces of the marking `index` over `spans` ([`marking_spans`]) on the
/// road's `segments`: a strip of the kind's width along the centre line at its lateral place,
/// and a wedge on the outer side of every bend a strip runs on over.
fn marking_pieces(
    segments: &[Segment],
    paint: &MarkingPaint,
    index: usize,
    spans: &[(f64, f64)],
    emit: &mut impl FnMut(Piece),
) {
    let width = paint.kind.width_m;
    // What the texture coordinate along the line counts over: an image on an unbroken line
    // tiles every `length_m`, on a dash it shows once over the dash, and paint counts over
    // the slice.
    let imaged = paint.kind.image.is_some();
    let image_length = paint.kind.image_length_m();
    for &(s0, s1) in spans {
        if s1 - s0 < MARKING_PIECE_MIN_M {
            continue;
        }
        for (k, seg) in segments.iter().enumerate() {
            let lo = s0.max(seg.a.s);
            let hi = s1.min(seg.b.s);
            if hi - lo < MARKING_PIECE_MIN_M {
                continue;
            }
            let n = perp(seg.u);
            // The strip's centre at station `s`, and the road's width there.
            let at = |s: f64| -> ([f64; 2], f64) {
                let along = (s - seg.a.s).clamp(0.0, seg.len);
                let t = if seg.len > 0.0 { along / seg.len } else { 0.0 };
                let width = 2.0 * (seg.a.half + t * (seg.b.half - seg.a.half));
                let centre = add(seg.a.at, scale(seg.u, along));
                let lateral = finite_or(paint.lateral_offset_m(width), 0.0);
                (add(centre, scale(n, lateral)), lateral)
            };
            let (c0, _) = at(lo);
            let (c1, l1) = at(hi);
            let along = match (&paint.kind.pattern, imaged) {
                (None, true) => image_length,
                (Some(_), true) => s1 - s0,
                _ => hi - lo,
            };
            let map = Map::Marking {
                paint: index,
                at: c0,
                dir: seg.u,
                along,
                across: width,
            };
            let half = scale(n, width / 2.0);
            emit(Piece::Segment(
                [add(c0, half), add(c1, half), sub(c1, half), sub(c0, half)],
                map,
            ));
            // Over the bend at this segment's end the two strips leave a gap on the outer
            // side of the turn, between their ends: a hexagon of both strips' corners there and
            // the two miters of their edges.
            if s1 <= seg.b.s + 1e-9 {
                continue;
            }
            let Some(next) = segments.get(k + 1) else {
                continue;
            };
            let turn = cross(seg.u, next.u);
            if turn.abs() <= PARALLEL {
                continue;
            }
            // Right of travel is +perp. The outer side is the one the road does not turn
            // to: -perp when the turn is to the right (as `layout`'s join). A line wholly on
            // the inner side needs no wedge: its two strips already overlap there.
            let inner_side = if turn > 0.0 {
                l1 >= width / 2.0
            } else {
                l1 <= -width / 2.0
            };
            if inner_side {
                continue;
            }
            let (outer, inner) = if turn > 0.0 {
                (l1 - width / 2.0, l1 + width / 2.0)
            } else {
                (l1 + width / 2.0, l1 - width / 2.0)
            };
            let n2 = perp(next.u);
            let e1 = add(seg.b.at, scale(n, outer));
            let e2 = add(next.a.at, scale(n2, outer));
            let i1 = add(seg.b.at, scale(n, inner));
            let i2 = add(next.a.at, scale(n2, inner));
            let Some(bis) = unit(add(n, n2)) else {
                continue;
            };
            // A miter farther than twice its reach (a turn of more than 120 degrees) is a
            // bevel on the bisector.
            let corner =
                |p1: [f64; 2], p2: [f64; 2], lateral: f64| match miter(p1, seg.u, p2, next.u) {
                    Some(m)
                        if (m[0] - seg.b.at[0]).abs() + (m[1] - seg.b.at[1]).abs()
                            <= 2.0 * (lateral.abs() + width) =>
                    {
                        m
                    }
                    _ => add(seg.b.at, scale(bis, lateral)),
                };
            // The ring of a mitred strip is an L: two convex pieces, cut on the diagonal.
            let (m_out, m_in) = (corner(e1, e2, outer), corner(i1, i2, inner));
            for ring in [vec![e1, m_out, e2, i2, m_in], vec![e1, m_in, i1]] {
                if ring_area(&ring).abs() >= MIN_PIECE_AREA_M2 {
                    emit(Piece::Round(ring, map));
                }
            }
        }
    }
}

impl Road {
    /// The whole surface of the road on `e` as one indexed mesh ([`Self::drape`], each
    /// polygon a fan), with its texture coordinates in metres along and 0 to 1 across.
    pub fn mesh(&self, e: &Entity, field: &HeightField) -> Result<RoadMesh, WorldError> {
        self.mesh_uv(e, field, None)
    }

    /// [`Self::mesh`] with the texture coordinates in tiles of the image ([`Self::drape_textured`]).
    pub fn mesh_textured(
        &self,
        e: &Entity,
        field: &HeightField,
        uv: RoadUv,
    ) -> Result<RoadMesh, WorldError> {
        self.mesh_uv(e, field, Some(uv))
    }

    fn mesh_uv(
        &self,
        e: &Entity,
        field: &HeightField,
        uv: Option<RoadUv>,
    ) -> Result<RoadMesh, WorldError> {
        let mut mesh = RoadMesh::default();
        let stats = self.drape_uv(e, field, uv, &mut |p| mesh.push(p))?;
        mesh.stats = stats;
        Ok(mesh)
    }
}

/// The pieces of a rutted road, each cut across into bands at its tracks' edges and centres: a
/// segment's slice between the lines from its start to its end at the same place across (so
/// the bands follow a road that widens), a round end between parallel lines, a round join
/// between circles round its node (the place across is the distance to it there). Every band
/// says which wall of a rut it lies on: `None` outside the ruts. Without ruts the pieces are
/// given back as they came.
fn rut_bands(pieces: Vec<GroundPiece>, ruts: Option<&RoadRuts>) -> Vec<GroundPiece> {
    let Some(ruts) = ruts else {
        return pieces;
    };
    let mut out = Vec::with_capacity(pieces.len() * 8);
    // The share of the road's width a track takes.
    let share = |width: f64| {
        if width.is_finite() && width > 0.0 {
            ruts.track_half_m(width) / width
        } else {
            0.0
        }
    };
    let plain = |side: Option<RutBand>| {
        side.map(|side| RutWall {
            side,
            centre_m: 0.0,
            edge_m: 0.0,
        })
    };
    for GroundPiece { ring, map, .. } in pieces {
        match map {
            Map::Segment(_) => {
                let Some(&[l0, l1, r1, r0]) = <&[[f64; 2]; 4]>::try_from(ring.as_slice()).ok()
                else {
                    out.push(GroundPiece {
                        ring,
                        map,
                        wall: None,
                    });
                    continue;
                };
                let (ws, we) = (length(sub(l0, r0)), length(sub(l1, r1)));
                let (es, ee) = (rut_edges(share(ws)), rut_edges(share(we)));
                // A place across on the slice's start edge and on its end edge: from the right
                // edge (0) to the left (1).
                let start = |v: f64| add(r0, scale(sub(l0, r0), v));
                let end = |v: f64| add(r1, scale(sub(l1, r1), v));
                for ((a0, a1), (b0, b1)) in bands_of(es).into_iter().zip(bands_of(ee)) {
                    if a0 == a1 && b0 == b1 {
                        continue;
                    }
                    out.push(GroundPiece {
                        ring: vec![start(a1), end(b1), end(b0), start(a0)],
                        map,
                        wall: plain(rut_band(a0, a1, share(ws))),
                    });
                }
            }
            Map::Lateral { at, half, dir, .. } => {
                if !(half.is_finite() && half > 0.0) {
                    out.push(GroundPiece {
                        ring,
                        map,
                        wall: None,
                    });
                    continue;
                }
                let r = share(2.0 * half);
                let n = perp(dir);
                let edges = rut_edges(r);
                for (va, vb) in bands_of(edges) {
                    if va == vb {
                        continue;
                    }
                    // The lateral offset from the centre line's direction, between the two
                    // places across.
                    let (a0, a1) = ((va - 0.5) * 2.0 * half, (vb - 0.5) * 2.0 * half);
                    let (mut a, mut b) = (Vec::new(), Vec::new());
                    a.extend_from_slice(&ring);
                    clip(&a, [n[0], n[1], -dot(at, n) - a0], &mut b);
                    std::mem::swap(&mut a, &mut b);
                    if a.len() >= 3 {
                        clip(&a, [-n[0], -n[1], dot(at, n) + a1], &mut b);
                        std::mem::swap(&mut a, &mut b);
                    }
                    dedup_ring(&mut a);
                    if a.len() >= 3 {
                        out.push(GroundPiece {
                            ring: a,
                            map,
                            wall: plain(rut_band(va, vb, r)),
                        });
                    }
                }
            }
            Map::Join { at, half, sign, .. } => {
                if !(half.is_finite() && half > 0.0) {
                    out.push(GroundPiece {
                        ring,
                        map,
                        wall: None,
                    });
                    continue;
                }
                let r = share(2.0 * half);
                let edges = rut_edges(r);
                let Some((_, rim)) = ring.split_first() else {
                    out.push(GroundPiece {
                        ring,
                        map,
                        wall: None,
                    });
                    continue;
                };
                // The rim's directions from the node, the place across on the join's side of
                // the road, and the distance to the node of a place across there.
                let dirs: Vec<[f64; 2]> =
                    rim.iter().map(|p| scale(sub(*p, at), 1.0 / half)).collect();
                let toward = |v: f64| (v - 0.5) * sign;
                let radius = |v: f64| toward(v) * 2.0 * half;
                for (va, vb) in bands_of(edges) {
                    let (ra, rb) = (radius(va), radius(vb));
                    if toward(va) < 0.0 || toward(vb) < 0.0 || ra == rb {
                        continue;
                    }
                    let wall = rut_band(va, vb, r).map(|side| {
                        // The rut's centre and the track's edge, as distances to the node.
                        let (centre_m, edge_m) = if side == RutBand::Low {
                            (radius(vb), radius(va))
                        } else {
                            (radius(va), radius(vb))
                        };
                        RutWall {
                            side,
                            centre_m,
                            edge_m,
                        }
                    });
                    for pair in dirs.windows(2) {
                        // Consecutive directions on the rim.
                        let Some((d0, d1)) = pair.first().zip(pair.get(1)).map(|(a, b)| (*a, *b))
                        else {
                            continue;
                        };
                        let band = if ra == 0.0 {
                            vec![at, add(at, scale(d1, rb)), add(at, scale(d0, rb))]
                        } else {
                            vec![
                                add(at, scale(d0, rb)),
                                add(at, scale(d1, rb)),
                                add(at, scale(d1, ra)),
                                add(at, scale(d0, ra)),
                            ]
                        };
                        out.push(GroundPiece {
                            ring: band,
                            map,
                            wall,
                        });
                    }
                }
            }
            Map::Marking { .. } | Map::Planar { .. } => out.push(GroundPiece {
                ring,
                map,
                wall: None,
            }),
        }
    }
    out
}

/// For a road with an image ([`Road::drape_textured`]) every round join is cut into its
/// wedges, one per straight edge of its rim (at most 22.5 degrees each), and every piece of a
/// join takes the angle of its node at the middle of its own span ([`Map::Join::apex`]): a
/// fan has one `u` for its tip, and the tip's `u` stands for the whole piece it is the tip of,
/// so the smaller the piece the straighter the image's columns run from the node. A piece of
/// a rutted road is one rim edge already ([`rut_bands`]): a triangle from the node, or a band
/// with no node in it. Every other piece is a linear map already and is given back as it came.
fn cut_joins(pieces: Vec<GroundPiece>) -> Vec<GroundPiece> {
    let mut out = Vec::with_capacity(pieces.len() * 2);
    for GroundPiece { ring, map, wall } in pieces {
        let Map::Join {
            at,
            s,
            u,
            half,
            sign,
            d0,
            apex: whole,
        } = map
        else {
            out.push(GroundPiece { ring, map, wall });
            continue;
        };
        let theta = |p: [f64; 2]| -> Option<f64> {
            let d = sub(p, at);
            (length(d) > JOIN_APEX_HAIR_M).then(|| angle(d0, d))
        };
        // The whole join, its node first: a wedge per rim edge.
        let wedges: Vec<Vec<[f64; 2]>> = match ring.first() {
            Some(&node) if ring.len() > 3 && length(sub(node, at)) <= JOIN_APEX_HAIR_M => {
                (1..ring.len() - 1)
                    .filter_map(|i| Some(vec![node, *ring.get(i)?, *ring.get(i + 1)?]))
                    .collect()
            }
            _ => vec![ring],
        };
        for ring in wedges {
            // The piece's span of angle about the node, over the points of it that are not
            // the node.
            let mut span: Option<(f64, f64)> = None;
            for &p in &ring {
                if let Some(t) = theta(p) {
                    span = Some(match span {
                        Some((lo, hi)) => (lo.min(t), hi.max(t)),
                        None => (t, t),
                    });
                }
            }
            let apex = span.map_or(whole, |(lo, hi)| 0.5 * (lo + hi));
            out.push(GroundPiece {
                ring,
                map: Map::Join {
                    at,
                    s,
                    u,
                    half,
                    sign,
                    d0,
                    apex,
                },
                wall,
            });
        }
    }
    out
}

impl Map {
    /// The marking a piece of paint belongs to; `None` for a piece of the road's surface.
    fn paint(&self) -> Option<usize> {
        match self {
            Map::Marking { paint, .. } => Some(*paint),
            _ => None,
        }
    }

    /// The texture coordinates of the ground point `p`: for the road's surface `u` the distance
    /// along the centre line in metres and `v` the place across from 0 to 1; for a road with
    /// an image (`tile`) `u` is its station in tiles of the tile's length instead, which runs
    /// on through a round join and straight over a round end ([`Self::at`]), and `v` the
    /// place across in tiles of the tile's width ([`safe_width`]); for a marking's paint `u`
    /// the place across the line (0 at its left edge, 1 at its right) and `v` the distance
    /// along it over what the image spans.
    fn uv(&self, segments: &[Segment], p: [f64; 2], tile: Option<[f64; 2]>) -> [f64; 2] {
        if let Map::Marking {
            at,
            dir,
            along,
            across,
            ..
        } = self
        {
            let d = sub(p, *at);
            let across = if across.is_finite() && *across > 0.0 {
                *across
            } else {
                1.0
            };
            let along = if along.is_finite() && *along > 0.0 {
                *along
            } else {
                1.0
            };
            // Across the line an image never wraps: a wedge on the outer side of a bend lies
            // past its strip's frame and shows the image's edge there. Along it, the
            // coordinate tiles.
            return [
                (0.5 + dot(d, perp(*dir)) / across).clamp(0.0, 1.0),
                dot(d, *dir) / along,
            ];
        }
        if let Map::Planar { at, tile } = self {
            let tile = if tile.iter().all(|t| t.is_finite() && *t > 0.0) {
                *tile
            } else {
                [ROAD_TILE_ALONG_M; 2]
            };
            return [(p[0] - at[0]) / tile[0], (p[1] - at[1]) / tile[1]];
        }
        let [s, u, across, width] = self.at(segments, p);
        match tile {
            None => [s, across],
            Some([along, across_m]) => [u / along, across * safe_width(width, across_m)],
        }
    }

    /// The road's coordinates of the ground point `p`: the distance along the centre line in
    /// metres at the foot of the perpendicular onto the centre line, the texture's station
    /// in metres (the same on a segment; over a round join it goes on with the angle at the
    /// radius [`JOIN_UV_RADIUS_FRAC`] of the half width, over a round end straight on), the
    /// place across from 0 to 1 and the width there.
    fn at(&self, segments: &[Segment], p: [f64; 2]) -> [f64; 4] {
        match self {
            Map::Marking { .. } | Map::Planar { .. } => [0.0, 0.0, 0.5, 1.0],
            Map::Segment(k) => {
                let zero = [0.0, 0.0, 0.5, 2.0];
                let Some(seg) = segments.get(*k) else {
                    return zero;
                };
                let d = sub(p, seg.a.at);
                let t = if seg.len > 0.0 {
                    (dot(d, seg.u) / seg.len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let a = dot(d, perp(seg.u));
                let width = 2.0 * (seg.a.half + t * (seg.b.half - seg.a.half));
                [
                    seg.a.s + t * seg.len,
                    seg.a.u + t * seg.len,
                    0.5 + a / width,
                    width,
                ]
            }
            Map::Join {
                at,
                s,
                u,
                half,
                sign,
                d0,
                apex,
            } => {
                let d = sub(p, *at);
                let r = length(d);
                let theta = if r > JOIN_APEX_HAIR_M {
                    angle(*d0, d)
                } else {
                    *apex
                };
                [
                    *s,
                    u + half * JOIN_UV_RADIUS_FRAC * theta,
                    0.5 + sign * r / (2.0 * half),
                    2.0 * half,
                ]
            }
            Map::Lateral {
                at,
                s,
                u,
                half,
                dir,
            } => {
                let d = sub(p, *at);
                [
                    *s,
                    *u + dot(d, *dir),
                    0.5 + dot(d, perp(*dir)) / (2.0 * half),
                    2.0 * half,
                ]
            }
        }
    }
}

/// The width a place across is measured against, for a tile `across_m` metres wide: the road's
/// width there, as many times over as the tile fits in it (`across_m` 0: once, the road's own
/// width).
fn safe_width(width: f64, across_m: f64) -> f64 {
    if across_m > 0.0 && width.is_finite() && width > 0.0 {
        width / across_m
    } else {
        1.0
    }
}

fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}

/// One polygon of a road's surface, inside one triangle of the terrain cell (`col`, `row`).
#[derive(Clone, Copy, Debug)]
pub struct DrapedPolygon<'a> {
    /// The terrain cell's column.
    pub col: usize,
    /// The terrain cell's row.
    pub row: usize,
    /// World positions, metres: convex, counter-clockwise seen from above.
    pub positions: &'a [[f64; 3]],
    /// Unit upward normals, one per position.
    pub normals: &'a [[f64; 3]],
    /// Texture coordinates, one per position: `u` the distance along the centre line in
    /// metres, `v` the place across from 0 to 1 ([`Road::drape_textured`]: the station that
    /// runs on through the bends and over the ends, and the place across, in tiles).
    pub uvs: &'a [[f64; 2]],
    /// The wall of one of the road's ruts the polygon lies on ([`RoadRuts`]): the surface is
    /// sunk there; `None` for the rest of the road.
    pub rut: Option<RutBand>,
}

/// What building a road's surface took and gave (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrapeStats {
    /// Convex pieces of the footprint, segments cut into slices.
    pub pieces: u64,
    /// Terrain triangles the pieces were clipped against.
    pub clips: u64,
    /// Polygons of the surface.
    pub polygons: u64,
    /// Triangles of the surface (each polygon a fan).
    pub triangles: u64,
}

/// A road's surface as one indexed triangle mesh, world positions in metres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoadMesh {
    /// World positions.
    pub positions: Vec<[f64; 3]>,
    /// Unit normals, one per position.
    pub normals: Vec<[f64; 3]>,
    /// Texture coordinates, one per position ([`DrapedPolygon::uvs`]).
    pub uvs: Vec<[f64; 2]>,
    /// Three indices per triangle, counter-clockwise seen from above.
    pub indices: Vec<u32>,
    /// What it took.
    pub stats: DrapeStats,
}

impl RoadMesh {
    /// Appends a polygon as a fan.
    pub fn push(&mut self, p: &DrapedPolygon<'_>) {
        let Ok(base) = u32::try_from(self.positions.len()) else {
            return;
        };
        let Ok(n) = u32::try_from(p.positions.len()) else {
            return;
        };
        if base.checked_add(n).is_none() {
            return;
        }
        self.positions.extend_from_slice(p.positions);
        self.normals.extend_from_slice(p.normals);
        self.uvs.extend_from_slice(
            p.uvs
                .get(..p.positions.len().min(p.uvs.len()))
                .unwrap_or(&[]),
        );
        for i in 1..n.saturating_sub(1) {
            self.indices
                .extend_from_slice(&[base, base + i, base + i + 1]);
        }
    }

    /// The triangles, by their three positions.
    pub fn triangles(&self) -> impl Iterator<Item = [[f64; 3]; 3]> + '_ {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|&[a, b, c]| {
                let p = |k: u32| self.positions.get(k as usize).copied();
                Some([p(a)?, p(b)?, p(c)?])
            })
    }
}

impl Road {
    /// How far the surface is sunk at world `x`, `z` by the road's `ruts` on `e`: 0 without
    /// ruts and outside the tracks. Where the pieces of a bend overlap (its inner side) the
    /// surfaces are drawn one over the other and the higher one is seen: the least sinking.
    pub fn rut_depth_at(&self, e: &Entity, x: f64, z: f64) -> f64 {
        let Some(ruts) = &self.ruts else {
            return 0.0;
        };
        let Layout { segments, pieces } = self.layout(e);
        rut_depth_in(ruts, &segments, pieces.iter(), [x, z])
    }
}

/// [`Road::rut_depth_at`] of the pieces `pieces` of a road with the segments `segments`.
fn rut_depth_in<'a>(
    ruts: &RoadRuts,
    segments: &[Segment],
    pieces: impl Iterator<Item = &'a Piece>,
    p: [f64; 2],
) -> f64 {
    let mut sunk: f64 = f64::INFINITY;
    let mut inside = false;
    for piece in pieces {
        if convex_contains(piece.ring(), p) {
            inside = true;
            let [_, _, across, width] = piece.map().at(segments, p);
            sunk = sunk.min(ruts.depth_at(across, width));
        }
    }
    if inside { sunk } else { 0.0 }
}

/// The nearest hit of a ray on the surface of one of `roads` (each with the entity it is on)
/// over the terrain `field`, within `max_m`: `(distance along the unit direction, entity)`; on
/// a tie the lowest id. `direction` has any non-zero length.
///
/// The surface of a road is the ground lifted by its offset, over its footprint, sunk in its
/// ruts: a ray that comes down onto one (steeper than 1 in 10) goes on to the sunk surface, one
/// step past the hit, which is within a rut's depth of its slope. Roads are
/// grouped by offset; per group the lifted ground is cast against once ([`HeightField::raycast`],
/// exact for the triangles) and the hit counts for the lowest-id road of the group whose
/// footprint holds it. A ray that dips under a lifted surface beside a road and comes up
/// again before reaching it is not followed further: it is within the lift (centimetres) of
/// the ground there.
pub fn raycast_roads(
    field: &HeightField,
    roads: &[(&Entity, &Road)],
    origin: [f64; 3],
    direction: [f64; 3],
    max_m: f64,
) -> Option<(f64, EntityId)> {
    let [dx, dy, dz] = direction;
    let len = (dx * dx + dy * dy + dz * dz).sqrt();
    if !(len.is_finite() && len > 0.0 && max_m.is_finite() && max_m > 0.0) {
        return None;
    }
    let dir = [dx / len, dy / len, dz / len];
    let [ox, _, oz] = origin;
    let end = [ox + dir[0] * max_m, oz + dir[2] * max_m];
    let reach = (
        [ox.min(end[0]), oz.min(end[1])],
        [ox.max(end[0]), oz.max(end[1])],
    );
    let mut near: Vec<OnRay<(&Entity, &Road)>> = roads
        .iter()
        .filter(|(e, r)| r.bounds(e).is_some_and(|b| boxes_meet(b, reach)))
        .map(|&(e, r)| OnRay {
            offset: r.surface_offset_m(),
            id: e.id,
            road: (e, r),
        })
        .collect();
    cast_roads(
        field,
        &mut near,
        origin,
        dir,
        max_m,
        |(e, r), x, z| r.contains(e, x, z),
        |(e, r), x, z| r.rut_depth_at(e, x, z),
    )
}

/// A road a ray may meet ([`cast_roads`]): how far its surface lies over the ground, the
/// entity it is on, and the road as the caller has it.
struct OnRay<T> {
    offset: f64,
    id: EntityId,
    road: T,
}

/// The nearest hit of the ray from `origin` along the unit direction `dir` on the roads
/// `near` ([`raycast_roads`], whose rule this is): `contains` says whether a road's footprint
/// holds a point, `rut_depth` how far its ruts sink it there.
fn cast_roads<T: Copy>(
    field: &HeightField,
    near: &mut [OnRay<T>],
    [ox, oy, oz]: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    contains: impl Fn(T, f64, f64) -> bool,
    rut_depth: impl Fn(T, f64, f64) -> f64,
) -> Option<(f64, EntityId)> {
    near.sort_by(|a, b| b.offset.total_cmp(&a.offset).then(a.id.cmp(&b.id)));
    let mut best: Option<(f64, EntityId)> = None;
    let mut rest = &*near;
    while let Some(offset) = rest.first().map(|road| road.offset) {
        let split = rest
            .iter()
            .position(|road| road.offset.to_bits() != offset.to_bits())
            .unwrap_or(rest.len());
        let (group, after) = rest.split_at(split);
        rest = after;
        let Some(t) = field.raycast([ox, oy - offset, oz], dir, max_m) else {
            continue;
        };
        if best.is_some_and(|(b, _)| b < t) {
            continue;
        }
        let (x, z) = (ox + dir[0] * t, oz + dir[2] * t);
        // The group is in id order: the first road holding the point is the lowest id.
        if let Some(on) = group.iter().find(|on| contains(on.road, x, z))
            && best.is_none_or(|(b, id)| t < b || (t == b && on.id < id))
        {
            // The surface is sunk in the road's ruts: a ray that comes down onto one meets it
            // further on, where it is that much lower.
            let sunk = if dir[1] < RUT_RAY_STEEPEST {
                rut_depth(on.road, x, z)
            } else {
                0.0
            };
            best = Some((if sunk > 0.0 { t + sunk / -dir[1] } else { t }, on.id));
        }
    }
    best
}

/// The roads over a part of the map laid out once, to ask at many points of it how high their
/// surfaces lie: a road's pieces are a walk over its nodes, which [`raycast_roads`] makes anew
/// at every ray. Good for as long as the roads and what they are on stay as they were.
pub struct RoadSurfaces {
    roads: Vec<LaidRoad>,
}

/// A road of [`RoadSurfaces`]: its pieces over the part, each with the box around it.
struct LaidRoad {
    id: EntityId,
    offset: f64,
    segments: Vec<Segment>,
    pieces: Vec<(Box2, Piece)>,
    ruts: Option<RoadRuts>,
}

/// How far the box around a piece of a road is widened, metres: a point on the piece's edge is
/// in the box whatever the last bits of either say.
const PIECE_BOX_PAD_M: f64 = 1e-3;

impl RoadSurfaces {
    /// Lays out the pieces of `roads`, each with the entity it is on, over the box `lo` to
    /// `hi` (world x, z). What the answer says of a point outside the box is not of all roads.
    pub fn near(roads: &[(&Entity, &Road)], lo: [f64; 2], hi: [f64; 2]) -> RoadSurfaces {
        let roads = roads
            .iter()
            .filter(|(e, r)| r.bounds(e).is_some_and(|b| boxes_meet(b, (lo, hi))))
            .filter_map(|(e, r)| {
                let Layout { segments, pieces } = r.layout(e);
                let pieces: Vec<(Box2, Piece)> = pieces
                    .into_iter()
                    .filter_map(|piece| {
                        let around = inflate(box_of(piece.ring())?, PIECE_BOX_PAD_M);
                        boxes_meet(around, (lo, hi)).then_some((around, piece))
                    })
                    .collect();
                (!pieces.is_empty()).then(|| LaidRoad {
                    id: e.id,
                    offset: r.surface_offset_m(),
                    segments,
                    pieces,
                    ruts: r.ruts.clone(),
                })
            })
            .collect();
        RoadSurfaces { roads }
    }

    /// Whether world `x`, `z` lies on one of the roads ([`Road::contains`]).
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.roads.iter().any(|road| road.contains([x, z]))
    }

    /// What [`raycast_roads`] answers for a ray straight down from `origin` over at most
    /// `max_m` metres, to the bit: only a road that holds the point can be met.
    pub fn below(
        &self,
        field: &HeightField,
        origin: [f64; 3],
        max_m: f64,
    ) -> Option<(f64, EntityId)> {
        let [x, _, z] = origin;
        let mut near: Vec<OnRay<&LaidRoad>> = self
            .roads
            .iter()
            .filter(|road| road.contains([x, z]))
            .map(|road| OnRay {
                offset: road.offset,
                id: road.id,
                road,
            })
            .collect();
        cast_roads(
            field,
            &mut near,
            origin,
            [0.0, -1.0, 0.0],
            max_m,
            |_, _, _| true,
            |road, x, z| match &road.ruts {
                Some(ruts) => rut_depth_in(ruts, &road.segments, road.pieces_at([x, z]), [x, z]),
                None => 0.0,
            },
        )
    }
}

impl LaidRoad {
    /// The pieces whose boxes hold `p`.
    fn pieces_at(&self, p: [f64; 2]) -> impl Iterator<Item = &Piece> {
        self.pieces
            .iter()
            .filter(move |(around, _)| boxes_meet(*around, (p, p)))
            .map(|(_, piece)| piece)
    }

    /// [`Road::contains`].
    fn contains(&self, p: [f64; 2]) -> bool {
        self.pieces_at(p)
            .any(|piece| convex_contains(piece.ring(), p))
    }
}

/// How steeply a ray must come down (its direction's y below this) to be followed into a rut:
/// a flatter one meets the surface as if the rut were not there.
const RUT_RAY_STEEPEST: f64 = -0.1;

/// The lowest tier no road of `world` that overlaps the road `road` on `e` uses (`e` itself,
/// by id, left out); [`ROAD_TIER_MAX`] when every tier is taken there.
pub fn free_road_tier(world: &World, e: &Entity, road: &Road) -> u32 {
    let mut used = [false; ROAD_TIER_MAX as usize + 1];
    for other in world.entities() {
        if other.id == e.id {
            continue;
        }
        let Some(r) = other.road() else { continue };
        if let Some(slot) = used.get_mut(r.tier as usize)
            && !*slot
            && road.overlaps(e, r, other)
        {
            *slot = true;
        }
    }
    used.iter()
        .position(|u| !u)
        .map_or(ROAD_TIER_MAX, |t| t as u32)
}

/// What [`retier_roads`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Retiered {
    /// Roads in the world.
    pub roads: u64,
    /// Roads whose tier changed.
    pub changed: u64,
    /// The highest tier given.
    pub highest: u32,
    /// Pairs of roads found to overlap.
    pub overlaps: u64,
}

/// Gives every road of `world` a tier again: in id order, the lowest tier no road before it
/// that overlaps it uses ([`ROAD_TIER_MAX`] when all are taken). Candidate pairs are found by a
/// sweep over the roads' boxes along x, so a city of thousands of roads is quick.
pub fn retier_roads(world: &mut World) -> Retiered {
    let items: Vec<SweepItem> = world
        .entities()
        .filter_map(|e| {
            let road = e.road()?.clone();
            Some(SweepItem {
                id: e.id,
                bounds: road.bounds(e)?,
                entity: e.clone(),
                road,
            })
        })
        .collect();
    // Candidate pairs: boxes that meet, by a sweep along x; each measured then.
    let (mut earlier, _) = candidate_pairs(&items);
    let mut overlaps = 0u64;
    for (hi, list) in earlier.iter_mut().enumerate() {
        let Some(item) = items.get(hi) else { continue };
        list.retain(|&lo| {
            items
                .get(lo)
                .is_some_and(|o| item.road.overlaps(&item.entity, &o.road, &o.entity))
        });
        overlaps += list.len() as u64;
    }
    let mut tiers: Vec<u32> = Vec::with_capacity(items.len());
    let mut report = Retiered {
        roads: items.len() as u64,
        overlaps,
        ..Retiered::default()
    };
    for (i, item) in items.iter().enumerate() {
        let mut used = [false; ROAD_TIER_MAX as usize + 1];
        for &j in earlier.get(i).map_or(&[][..], Vec::as_slice) {
            if let Some(slot) = tiers.get(j).and_then(|&t| used.get_mut(t as usize)) {
                *slot = true;
            }
        }
        let tier = used
            .iter()
            .position(|u| !u)
            .map_or(ROAD_TIER_MAX, |t| t as u32);
        tiers.push(tier);
        report.highest = report.highest.max(tier);
        if tier != item.road.tier
            && let Some(e) = world.entity_mut(item.id)
            && let Some(r) = e.road_mut()
        {
            r.tier = tier;
            report.changed += 1;
        }
    }
    report
}

/// A convex piece of a footprint, with how it maps to the road's coordinates.
enum Piece {
    /// A segment's trapezoid: left start, left end, right end, right start.
    Segment([[f64; 2]; 4], Map),
    /// A round join or end: the centre, then the rim.
    Round(Vec<[f64; 2]>, Map),
}

impl Piece {
    /// Its convex ring.
    fn ring(&self) -> &[[f64; 2]] {
        match self {
            Piece::Segment(quad, _) => quad,
            Piece::Round(ring, _) => ring,
        }
    }

    /// How it maps to the road's coordinates.
    fn map(&self) -> &Map {
        match self {
            Piece::Segment(_, map) | Piece::Round(_, map) => map,
        }
    }
}

/// How a piece maps a point of it to the road's coordinates ([`Map::at`]): the distance along
/// the centre line at the foot of the perpendicular, the texture's station, and the place
/// across.
#[derive(Clone, Copy, Debug)]
enum Map {
    /// A segment's trapezoid: its index among the segments.
    Segment(usize),
    /// A marking's paint: the marking it is (its index in the road's list), the centre of the
    /// strip at the piece's start, its unit direction, and the metres its texture spans along
    /// and across.
    Marking {
        paint: usize,
        at: [f64; 2],
        dir: [f64; 2],
        along: f64,
        across: f64,
    },
    /// The round join on the outer side of a bend, around the node `at`: the distance along
    /// is the node's `s`; the texture's station is the node's `u` and goes on with the angle
    /// from the direction `d0` (the end of the segment before it) at the radius
    /// [`JOIN_UV_RADIUS_FRAC`] of `half`; `v` is the distance to the node over the
    /// half width `half`, on the `sign` side of the road (+1: the left of the segment before
    /// it, -1: its right). The node has no angle: it takes `apex`, the middle of the piece
    /// it is the tip of ([`cut_joins`]).
    Join {
        at: [f64; 2],
        s: f64,
        u: f64,
        half: f64,
        sign: f64,
        d0: [f64; 2],
        apex: f64,
    },
    /// A round end or a turn-back, around the node `at`: the plane of a segment of direction
    /// `dir` going on, as if the road went on and were cut round. The distance along is the
    /// node's `s`; the texture's station the node's `u` plus the distance along `dir`; `v`
    /// the lateral offset in that frame over the half width `half`.
    Lateral {
        at: [f64; 2],
        s: f64,
        u: f64,
        half: f64,
        dir: [f64; 2],
    },
    /// A junction patch ([`drape_patch`]): an image laid on the ground plane with its corner
    /// at `at`; `u` the metres along x over `tile[0]`, `v` the metres along z over `tile[1]`.
    Planar { at: [f64; 2], tile: [f64; 2] },
}

/// The centre line on an entity with its pieces.
struct Layout {
    segments: Vec<Segment>,
    pieces: Vec<Piece>,
}

/// A point of the centre line in world `[x, z]` with half the width there and the distance
/// along the centre line from its start.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Node {
    pub(crate) at: [f64; 2],
    pub(crate) half: f64,
    pub(crate) s: f64,
    /// The texture's station: `s` and what every bend before it unrolls ([`unroll`]), so that
    /// the image runs on through a round join.
    pub(crate) u: f64,
}

/// A segment of the centre line with its unit direction and length.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Segment {
    pub(crate) a: Node,
    pub(crate) b: Node,
    pub(crate) u: [f64; 2],
    pub(crate) len: f64,
}

/// Gives every node of `segments` the texture's station ([`Node::u`]): the distance walked as
/// `s`, and over every bend the arc of its round join at the radius of the wheel tracks
/// ([`JOIN_UV_RADIUS_FRAC`] of the half width), so that the image runs on through the join and
/// the road after the bend goes on from where the join ends. A turn-back's half disc goes
/// straight on like a round end, so it adds nothing.
fn unroll(segments: &mut [Segment]) {
    let mut u = 0.0;
    for k in 0..segments.len() {
        let Some(seg) = segments.get_mut(k) else {
            continue;
        };
        seg.a.u = u;
        seg.b.u = u + seg.len;
        u = seg.b.u;
        let Some((a, b)) = segments.get(k).zip(segments.get(k + 1)) else {
            continue;
        };
        if cross(a.u, b.u).abs() > PARALLEL {
            u += b.a.half * JOIN_UV_RADIUS_FRAC * angle(a.u, b.u);
        }
    }
}

/// The angle between the unit vectors `a` and `b`, radians, 0 to pi: the short way round.
fn angle(a: [f64; 2], b: [f64; 2]) -> f64 {
    cross(a, b).abs().patan2(dot(a, b))
}

/// A world `[x, z]` box: `(min, max)`.
type Box2 = ([f64; 2], [f64; 2]);
/// A ground-plane piece to drape: a convex ring, how it maps to texture coordinates, and the
/// wall of one of the road's ruts it lies on ([`RoadRuts`]): `None` outside the ruts, and for
/// the surface of a road without ruts and for every piece of paint.
#[derive(Clone, Debug)]
struct GroundPiece {
    ring: Vec<[f64; 2]>,
    map: Map,
    wall: Option<RutWall>,
}

/// The heights and normals of the four samples of a terrain cell.
struct Corners {
    h: [f64; 4],
    n: [[f64; 3]; 4],
}

impl Corners {
    /// Samples (col, row), (col + 1, row), (col, row + 1), (col + 1, row + 1).
    fn of(field: &HeightField, col: usize, row: usize) -> Option<Corners> {
        let at = [
            (col, row),
            (col + 1, row),
            (col, row + 1),
            (col + 1, row + 1),
        ];
        let mut h = [0.0; 4];
        for (slot, &(c, r)) in h.iter_mut().zip(&at) {
            *slot = f64::from(field.sample(c, r)?);
        }
        Some(Corners {
            h,
            n: at.map(|(c, r)| field.sample_normal(c, r)),
        })
    }

    /// The height and normal at cell coordinates `u`, `v` (0 to 1) on the lower triangle
    /// (with sample (col + 1, row)) or the upper one, as `HeightField::height_at` computes it.
    fn at(&self, lower: bool, u: f64, v: f64) -> (f64, [f64; 3]) {
        let [h00, h10, h01, h11] = self.h;
        let [n00, n10, n01, n11] = self.n;
        let (h, weights) = if lower {
            (
                h00 + u * (h10 - h00) + v * (h11 - h10),
                [(n00, 1.0 - u), (n10, u - v), (n11, v)],
            )
        } else {
            (
                h00 + u * (h11 - h01) + v * (h01 - h00),
                [(n00, 1.0 - v), (n01, v - u), (n11, u)],
            )
        };
        let mut n = [0.0; 3];
        for (corner, w) in weights {
            for (acc, c) in n.iter_mut().zip(corner) {
                *acc += c * w;
            }
        }
        let [x, y, z] = n;
        let len = (x * x + y * y + z * z).sqrt();
        let normal = if len.is_finite() && len > 0.0 {
            n.map(|c| c / len)
        } else {
            [0.0, 1.0, 0.0]
        };
        (h, normal)
    }
}

/// Smallest area of a piece of paint kept after it is clipped to its road, square metres.
const MIN_PIECE_AREA_M2: f64 = 1e-6;
/// What a road may cover, for the error that says it is too much ([`ROAD_DRAPE_WORK_MAX`]).
fn road_too_big_expected() -> String {
    format!(
        "a road may cover at most {ROAD_DRAPE_WORK_MAX} terrain triangles; split it into \
         shorter roads"
    )
}

/// The same of a junction patch.
fn junction_too_big_expected() -> String {
    format!(
        "a junction patch may cover at most {ROAD_DRAPE_WORK_MAX} terrain triangles; give the \
         roads that meet a smaller width"
    )
}

/// The surface of a junction patch (`crate::junction`): the convex `ring` on the ground plane,
/// draped over the terrain `field` as a road's surface is ([`drape_pieces`]), every vertex at
/// the ground plus `lift`, with the texture coordinates of an image laid on the ground plane
/// from `at`, a tile being `tile` metres along x and z. Owned by the road `entity`, for its
/// errors. An error, before anything is emitted, when it would take more than
/// [`ROAD_DRAPE_WORK_MAX`] clips.
pub(crate) fn drape_patch(
    ring: &[[f64; 2]],
    at: [f64; 2],
    tile: [f64; 2],
    lift: f64,
    entity: EntityId,
    field: &HeightField,
    emit: &mut dyn FnMut(&DrapedPolygon<'_>),
) -> Result<DrapeStats, WorldError> {
    if !drapable(field) {
        return Ok(DrapeStats::default());
    }
    let expected = junction_too_big_expected();
    let pieces = vec![Piece::Round(ring.to_vec(), Map::Planar { at, tile })];
    let sliced = slice_pieces(pieces, field.cell_m(), entity, "road.junction", &expected)?;
    drape_pieces(
        field,
        &[],
        sliced,
        None,
        lift,
        None,
        entity,
        "road.junction",
        &expected,
        &mut |_, p| emit(p),
    )
}

/// The same of a road's markings.
fn markings_too_big_expected() -> String {
    format!(
        "the markings of a road may cover at most {ROAD_DRAPE_WORK_MAX} terrain triangles in \
         {MARKING_PIECES_MAX} pieces; split the road into shorter ones"
    )
}

/// Whether a terrain can be draped over: a finite, positive cell and at least one.
fn drapable(field: &HeightField) -> bool {
    let cell = field.cell_m();
    cell.is_finite() && cell > 0.0 && field.cols() >= 2 && field.rows() >= 2
}

/// Cuts the segment quads of `pieces` into slices about one terrain cell long, so a slice's box
/// holds few cells, and keeps the round pieces as they are: what [`drape_pieces`] clips.
/// Corners are computed once per quad, so neighbours share them exactly. An error when the
/// slices would be more than [`ROAD_DRAPE_WORK_MAX`]. The pieces lie on no rut's wall: a
/// rutted road's are cut into bands after this ([`rut_bands`]).
fn slice_pieces(
    pieces: Vec<Piece>,
    cell: f64,
    entity: EntityId,
    field: &str,
    expected: &str,
) -> Result<Vec<GroundPiece>, WorldError> {
    let too_big = |what: String| WorldError::Invalid {
        entity: Some(entity),
        field: field.into(),
        value: what,
        expected: expected.to_string(),
    };
    let mut out: Vec<GroundPiece> = Vec::new();
    let mut slices_total: f64 = 0.0;
    for piece in pieces {
        let (quad, map) = match piece {
            Piece::Segment(quad, map) => (quad, map),
            Piece::Round(ring, map) => {
                out.push(GroundPiece {
                    ring,
                    map,
                    wall: None,
                });
                continue;
            }
        };
        let [l0, l1, r1, r0] = quad;
        let len = length(sub(l1, l0)).max(length(sub(r1, r0)));
        let slices = (len / cell).ceil().max(1.0);
        slices_total += slices;
        if slices_total.is_nan() || slices_total > ROAD_DRAPE_WORK_MAX as f64 {
            return Err(too_big(format!("{slices_total} slices or more")));
        }
        let k = slices as usize;
        let at = |a: [f64; 2], b: [f64; 2], j: usize| -> [f64; 2] {
            if j == 0 {
                a
            } else if j == k {
                b
            } else {
                add(a, scale(sub(b, a), j as f64 / k as f64))
            }
        };
        for j in 0..k {
            out.push(GroundPiece {
                ring: vec![
                    at(l0, l1, j),
                    at(l0, l1, j + 1),
                    at(r0, r1, j + 1),
                    at(r0, r1, j),
                ],
                map,
                wall: None,
            });
        }
    }
    Ok(out)
}

/// A piece of the ground plane placed over a terrain ([`place`]): its ring in the terrain's
/// grid coordinates and the cells under its box, the first and the last of them.
struct Placed {
    grid: Vec<[f64; 2]>,
    span: Option<(usize, usize, usize, usize)>,
}

/// Where `ring` lies over a terrain that can be draped over ([`drapable`]): a ring whose box
/// lies beyond the terrain's samples covers no cell.
fn place(field: &HeightField, ring: &[[f64; 2]]) -> Placed {
    let cell = field.cell_m();
    let [x0, z0] = field.min();
    let last_col = field.cols().saturating_sub(2);
    let last_row = field.rows().saturating_sub(2);
    let grid: Vec<[f64; 2]> = ring
        .iter()
        .map(|&[x, z]| [(x - x0) / cell, (z - z0) / cell])
        .collect();
    let span = box_of(&grid).and_then(|(lo, hi)| {
        let c0 = lo[0].floor().max(0.0);
        let r0 = lo[1].floor().max(0.0);
        let c1 = hi[0].floor().min(last_col as f64);
        let r1 = hi[1].floor().min(last_row as f64);
        (c0 <= c1 && r0 <= r1).then_some((c0 as usize, r0 as usize, c1 as usize, r1 as usize))
    });
    Placed { grid, span }
}

/// Clips `pieces` (ground-plane convex rings with their maps) against the triangles of every
/// terrain cell they cover and hands each polygon to `emit` with its map: convex,
/// counter-clockwise seen from above, every vertex at the ground plus `lift`, with the
/// terrain's interpolated normal and its texture coordinates ([`Map::uv`]). With `ruts`, a
/// piece on a rut's wall ([`GroundPiece::wall`]) is sunk as the ruts sink the surface there:
/// its vertices by [`RoadRuts::depth_at`] (by the distance to the node on a round join), its
/// normals tilted along the wall, and the polygon says the wall ([`DrapedPolygon::rut`]).
/// The work is counted first: an error, before anything is emitted, over
/// [`ROAD_DRAPE_WORK_MAX`].
#[allow(clippy::too_many_arguments)]
fn drape_pieces(
    field: &HeightField,
    segments: &[Segment],
    pieces: Vec<GroundPiece>,
    ruts: Option<&RoadRuts>,
    lift: f64,
    uv: Option<RoadUv>,
    entity: EntityId,
    field_name: &str,
    expected: &str,
    emit: &mut dyn FnMut(Map, &DrapedPolygon<'_>),
) -> Result<DrapeStats, WorldError> {
    let cell = field.cell_m();
    let too_big = |what: String| WorldError::Invalid {
        entity: Some(entity),
        field: field_name.into(),
        value: what,
        expected: expected.to_string(),
    };
    if !drapable(field) {
        return Ok(DrapeStats::default());
    }
    let tile = uv.map(|t| {
        let along = if t.along_m.is_finite() && t.along_m > 0.0 {
            t.along_m
        } else {
            ROAD_TILE_ALONG_M
        };
        let across = t
            .across_m
            .filter(|a| a.is_finite() && *a > 0.0)
            .unwrap_or(0.0);
        [along, across]
    });

    let [x0, z0] = field.min();
    // The cells under each piece, in grid coordinates; the work is counted first.
    let mut spans = Vec::with_capacity(pieces.len());
    let mut work: u64 = 0;
    for piece in &pieces {
        let placed = place(field, &piece.ring);
        if let Some((c0, r0, c1, r1)) = placed.span {
            let cells = ((c1 - c0 + 1) as u64).saturating_mul((r1 - r0 + 1) as u64);
            work = work.saturating_add(cells.saturating_mul(2));
            if work > ROAD_DRAPE_WORK_MAX {
                return Err(too_big(format!("{work} terrain triangles or more")));
            }
        }
        spans.push(placed);
    }

    let offset = lift;
    let mut stats = DrapeStats {
        pieces: pieces.len() as u64,
        clips: work,
        ..DrapeStats::default()
    };
    let (mut a, mut b) = (Vec::new(), Vec::new());
    // The piece in the coordinates of the cell at hand, made again for every cell.
    let mut local = Vec::new();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for (placed, piece) in spans.iter().zip(&pieces) {
        let Some((c0, r0, c1, r1)) = placed.span else {
            continue;
        };
        for row in r0..=r1 {
            for col in c0..=c1 {
                let (fc, fr) = (col as f64, row as f64);
                local.clear();
                local.extend(placed.grid.iter().map(|&[u, v]| [u - fc, v - fr]));
                // A cell of the piece's box that the piece does not cover, or only touches:
                // every polygon clipped there would have no area, so none is emitted (as
                // before) and nothing is sampled or clipped.
                if !over_cell(&local) {
                    continue;
                }
                let Some(corners) = Corners::of(field, col, row) else {
                    continue;
                };
                for lower in [true, false] {
                    // The triangle with (col + 1, row) or the one with (col, row + 1).
                    let planes: [[f64; 3]; 3] = if lower {
                        [[0.0, 1.0, 0.0], [-1.0, 0.0, 1.0], [1.0, -1.0, 0.0]]
                    } else {
                        [[1.0, 0.0, 0.0], [0.0, -1.0, 1.0], [-1.0, 1.0, 0.0]]
                    };
                    a.clear();
                    a.extend_from_slice(&local);
                    for plane in planes {
                        clip(&a, plane, &mut b);
                        std::mem::swap(&mut a, &mut b);
                        if a.len() < 3 {
                            break;
                        }
                    }
                    dedup_ring(&mut a);
                    if a.len() < 3 || ring_area(&a).abs() < MIN_CELL_AREA {
                        continue;
                    }
                    positions.clear();
                    normals.clear();
                    uvs.clear();
                    for &[u, v] in &a {
                        let (h, n) = corners.at(lower, u, v);
                        let x = x0 + (fc + u) * cell;
                        let z = z0 + (fr + v) * cell;
                        let [_, _, across, width] = piece.map.at(segments, [x, z]);
                        // In a rut the surface sinks along the place across (on a round
                        // join, along the distance to its node), and its normal tilts with
                        // the wall: flat along the wall, as the mesh is.
                        let (sunk, normal) = match (ruts, piece.wall) {
                            (Some(ruts), Some(wall)) => {
                                let (sunk, span_m) = match piece.map {
                                    Map::Join { at, .. } => (
                                        wall.sunk(ruts, length(sub([x, z], at))),
                                        (wall.edge_m - wall.centre_m).abs(),
                                    ),
                                    _ => (ruts.depth_at(across, width), ruts.track_half_m(width)),
                                };
                                let rise = if span_m > 0.0 && ruts.depth_m.is_finite() {
                                    ruts.depth_m.max(0.0) / span_m
                                } else {
                                    0.0
                                };
                                let rise = match wall.side {
                                    RutBand::Low => rise,
                                    RutBand::High => -rise,
                                };
                                (
                                    if sunk.is_finite() { sunk.max(0.0) } else { 0.0 },
                                    sunk_normal(n, across_dir(&piece.map, segments, [x, z]), rise),
                                )
                            }
                            _ => (0.0, n),
                        };
                        positions.push([x, h + offset - sunk, z]);
                        normals.push(normal);
                        let [u, v] = piece.map.uv(segments, [x, z], tile);
                        uvs.push([finite_or(u, 0.0), finite_or(v, 0.5)]);
                    }
                    if facing(&positions) < 0.0 {
                        positions.reverse();
                        normals.reverse();
                        uvs.reverse();
                    }
                    stats.polygons += 1;
                    stats.triangles += positions.len() as u64 - 2;
                    emit(
                        piece.map,
                        &DrapedPolygon {
                            col,
                            row,
                            positions: &positions,
                            normals: &normals,
                            uvs: &uvs,
                            rut: piece.wall.map(|w| w.side),
                        },
                    );
                }
            }
        }
    }
    Ok(stats)
}

/// A polygon of paint over a rutted road, owned, until [`paint_over_ruts`] hands it on: what a
/// [`DrapedPolygon`] holds, with the marking whose paint it is.
struct Painted {
    marking: usize,
    col: usize,
    row: usize,
    positions: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
}

/// The paint of a rutted road's markings ([`Road::drape_markings`]). Every piece of `paint`
/// (clipped to the road's footprint) is cut out of the triangles of the road's own surface,
/// each as [`drape_pieces`] builds it (the pieces cut into the ruts' bands, clipped to the
/// terrain's triangles, sunk), and every vertex of a piece of paint lies on the triangle it was
/// cut from, [`MARKING_LIFT_M`] higher. So the paint follows the sunk surface everywhere: it
/// never floats over a rut and never sinks below its road, not even where a round join's
/// surface is a cone cut into flat triangles. Where two of the road's pieces overlap (at a bend,
/// as with its own surface) the paint is handed twice, each over its own surface, and the
/// higher one is seen, as the higher road is. The road's surface is built to be cut and
/// handed to nobody. The paint is kept until all of it is cut, so that an error (more than
/// [`MARKING_PIECES_MAX`] pieces over the ruts) emits nothing.
#[allow(clippy::too_many_arguments)]
fn paint_over_ruts(
    road: &Road,
    e: &Entity,
    field: &HeightField,
    segments: &[Segment],
    paint: Vec<GroundPiece>,
    ruts: &RoadRuts,
    expected: &str,
    emit: &mut dyn FnMut(usize, &DrapedPolygon<'_>),
) -> Result<DrapeStats, WorldError> {
    let too_big = |what: String| WorldError::Invalid {
        entity: Some(e.id),
        field: "road.markings".into(),
        value: what,
        expected: expected.to_string(),
    };
    // The pieces of paint by the cell they touch, each cell's in the pieces' own order.
    let placed: Vec<Placed> = paint
        .iter()
        .map(|piece| place(field, &piece.ring))
        .collect();
    let boxes: Vec<Option<Box2>> = paint.iter().map(|p| box_of(&p.ring)).collect();
    let mut by_cell: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (index, at) in placed.iter().enumerate() {
        if let Some((c0, r0, c1, r1)) = at.span {
            for row in r0..=r1 {
                for col in c0..=c1 {
                    by_cell.entry((col, row)).or_default().push(index);
                }
            }
        }
    }
    let Layout { pieces, .. } = road.layout(e);
    let road_expected = road_too_big_expected();
    let sliced = slice_pieces(pieces, field.cell_m(), e.id, "road", &road_expected)?;
    let bands = rut_bands(sliced, Some(ruts));
    let mut out: Vec<Painted> = Vec::new();
    let mut overflow = false;
    let surface = drape_pieces(
        field,
        segments,
        bands,
        Some(ruts),
        road.surface_offset_m(),
        None,
        e.id,
        "road",
        &road_expected,
        &mut |_, surface| {
            if overflow {
                return;
            }
            let Some(here) = by_cell.get(&(surface.col, surface.row)) else {
                return;
            };
            let Some(&[fx, _, fz]) = surface.positions.first() else {
                return;
            };
            let (Some(&p0), Some(&n0)) = (surface.positions.first(), surface.normals.first())
            else {
                return;
            };
            let first = [fx, fz];
            let mut box_ = (first, first);
            for p in surface.positions {
                let q = [p[0], p[2]];
                box_ = (
                    [box_.0[0].min(q[0]), box_.0[1].min(q[1])],
                    [box_.1[0].max(q[0]), box_.1[1].max(q[1])],
                );
            }
            for (piece, piece_box) in here.iter().filter_map(|i| paint.get(*i).zip(boxes.get(*i))) {
                if !piece_box.is_some_and(|b| boxes_meet(b, box_)) {
                    continue;
                }
                let Some(marking) = piece.map.paint() else {
                    continue;
                };
                // The surface's polygon is a fan: each triangle of it cuts the paint in its
                // turn, and the piece of paint that falls in it lies on the triangle's plane.
                for i in 1..surface.positions.len().saturating_sub(1) {
                    let (Some(&p1), Some(&p2)) =
                        (surface.positions.get(i), surface.positions.get(i + 1))
                    else {
                        continue;
                    };
                    let (Some(&n1), Some(&n2)) =
                        (surface.normals.get(i), surface.normals.get(i + 1))
                    else {
                        continue;
                    };
                    let (ta, tb) = ([p1[0], p1[2]], [p2[0], p2[2]]);
                    let triangle = [first, ta, tb];
                    let twice = cross(sub(ta, first), sub(tb, first));
                    if !twice.is_finite() || twice == 0.0 {
                        continue;
                    }
                    let mut q = convex_clip(&piece.ring, &triangle);
                    dedup_ring(&mut q);
                    if q.len() < 3 || ring_area(&q).abs() < MIN_PIECE_AREA_M2 {
                        continue;
                    }
                    let mut painted = Painted {
                        marking,
                        col: surface.col,
                        row: surface.row,
                        positions: Vec::with_capacity(q.len()),
                        normals: Vec::with_capacity(q.len()),
                        uvs: Vec::with_capacity(q.len()),
                    };
                    let mut whole = true;
                    for v in &q {
                        // The vertex's place in the triangle, by the three areas it spans
                        // with the triangle's corners over the triangle's own.
                        let (w0, w1, w2) = (
                            cross(sub(ta, *v), sub(tb, *v)),
                            cross(sub(tb, *v), sub(first, *v)),
                            cross(sub(first, *v), sub(ta, *v)),
                        );
                        let mix = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| -> [f64; 3] {
                            let mut out = [0.0; 3];
                            for (((o, x), y), z) in out.iter_mut().zip(a).zip(b).zip(c) {
                                *o = (w0 * x + w1 * y + w2 * z) / twice;
                            }
                            out
                        };
                        let position = [v[0], mix(p0, p1, p2)[1] + MARKING_LIFT_M, v[1]];
                        let normal = mix(n0, n1, n2);
                        let len =
                            (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2])
                                .sqrt();
                        let normal = if len.is_finite() && len > 0.0 {
                            normal.map(|c| c / len)
                        } else {
                            [0.0, 1.0, 0.0]
                        };
                        let uv = piece.map.uv(segments, *v, None);
                        if !(position.iter().all(|c| c.is_finite())
                            && normal.iter().all(|c| c.is_finite())
                            && uv.iter().all(|c| c.is_finite()))
                        {
                            whole = false;
                            break;
                        }
                        painted.positions.push(position);
                        painted.normals.push(normal);
                        painted.uvs.push(uv);
                    }
                    if !whole {
                        continue;
                    }
                    if facing(&painted.positions) < 0.0 {
                        painted.positions.reverse();
                        painted.normals.reverse();
                        painted.uvs.reverse();
                    }
                    out.push(painted);
                    if out.len() > MARKING_PIECES_MAX {
                        overflow = true;
                        return;
                    }
                }
            }
        },
    )?;
    if overflow {
        return Err(too_big(format!("{} pieces or more", out.len())));
    }
    let mut stats = DrapeStats {
        pieces: paint.len() as u64,
        clips: surface.clips,
        polygons: out.len() as u64,
        triangles: 0,
    };
    for p in &out {
        stats.triangles += (p.positions.len() as u64).saturating_sub(2);
        emit(
            p.marking,
            &DrapedPolygon {
                col: p.col,
                row: p.row,
                positions: &p.positions,
                normals: &p.normals,
                uvs: &p.uvs,
                rut: None,
            },
        );
    }
    Ok(stats)
}

/// The stretches of the centre line, in stationing, where the line of `paint` between `from`
/// and `to` is within the kind's `stop_m` of a road of `on_top`: the marking is not painted
/// there. Sampled every [`MARKING_ZONE_STEP_M`] on each segment, each change bisected to a
/// tenth of a millimetre. In order along the road; a zone may run on from one segment to the
/// next as two.
fn marking_zones(
    segments: &[Segment],
    paint: &MarkingPaint,
    on_top: &[(&Entity, &Road)],
    from: f64,
    to: f64,
) -> Vec<(f64, f64)> {
    if on_top.is_empty() {
        return Vec::new();
    }
    let stop = if paint.kind.stop_m.is_finite() {
        paint.kind.stop_m.max(0.0)
    } else {
        0.0
    };
    // How far from the centre line the line can lie, for the box a road must be in to count.
    let reach = ROAD_WIDTH_MAX_M + paint.kind.width_m / 2.0 + stop;
    let mut zones = Vec::new();
    for seg in segments {
        let lo = from.max(seg.a.s);
        let hi = to.min(seg.b.s);
        if lo.is_nan() || hi.is_nan() || lo >= hi {
            continue;
        }
        let near_box = (
            [
                seg.a.at[0].min(seg.b.at[0]) - reach,
                seg.a.at[1].min(seg.b.at[1]) - reach,
            ],
            [
                seg.a.at[0].max(seg.b.at[0]) + reach,
                seg.a.at[1].max(seg.b.at[1]) + reach,
            ],
        );
        let near: Vec<&(&Entity, &Road)> = on_top
            .iter()
            .filter(|(oe, or)| or.bounds(oe).is_some_and(|b| boxes_meet(b, near_box)))
            .collect();
        if near.is_empty() {
            continue;
        }
        let n = perp(seg.u);
        let inside = |s: f64| {
            let along = (s - seg.a.s).clamp(0.0, seg.len);
            let t = if seg.len > 0.0 { along / seg.len } else { 0.0 };
            let width = 2.0 * (seg.a.half + t * (seg.b.half - seg.a.half));
            let lateral = finite_or(paint.lateral_offset_m(width), 0.0);
            let p = add(add(seg.a.at, scale(seg.u, along)), scale(n, lateral));
            near.iter()
                .any(|(oe, or)| or.clearance(oe, p[0], p[1]) <= stop)
        };
        let steps = (((hi - lo) / MARKING_ZONE_STEP_M).ceil() as usize).max(1);
        let mut prev_s = lo;
        let mut prev = inside(lo);
        let mut open = prev.then_some(lo);
        for i in 1..=steps {
            let s = if i == steps {
                hi
            } else {
                lo + (hi - lo) * (i as f64 / steps as f64)
            };
            let cur = inside(s);
            if cur != prev {
                let x = bisect(prev_s, s, &inside);
                if cur {
                    open = Some(x);
                } else if let Some(a) = open.take() {
                    zones.push((a, x));
                }
            }
            prev_s = s;
            prev = cur;
        }
        if let Some(a) = open.take() {
            zones.push((a, hi));
        }
    }
    zones
}

/// The stationing in `a..b` (inclusive) where `state` changes, by halving: `state` differs at
/// the two ends. Thirty halvings.
fn bisect(a: f64, b: f64, state: &impl Fn(f64) -> bool) -> f64 {
    let (mut lo, mut hi) = (a, b);
    let first = state(a);
    for _ in 0..30 {
        let m = (lo + hi) / 2.0;
        if state(m) == first {
            lo = m;
        } else {
            hi = m;
        }
    }
    (lo + hi) / 2.0
}

/// `spans` without `zones` (in order along the road): what is left of each, in order.
fn cut_spans(spans: Vec<(f64, f64)>, zones: &[(f64, f64)]) -> Vec<(f64, f64)> {
    if zones.is_empty() {
        return spans;
    }
    let mut out = Vec::with_capacity(spans.len() + zones.len());
    for (s0, s1) in spans {
        let mut s = s0;
        for &(za, zb) in zones {
            if zb <= s {
                continue;
            }
            if za >= s1 {
                break;
            }
            if za > s {
                out.push((s, za.min(s1)));
            }
            s = s.max(zb);
            if s >= s1 {
                break;
            }
        }
        if s < s1 {
            out.push((s, s1));
        }
    }
    out
}

/// `spans` worn by `wear`: cut into patches of `scale_m` (counted from the road's first
/// point) and the patches a share `strength` of left out ([`crate::marking::patch_kept`]),
/// neighbours kept joined.
fn worn_spans(spans: Vec<(f64, f64)>, wear: &crate::marking::MarkingWear) -> Vec<(f64, f64)> {
    let scale = if wear.scale_m.is_finite() && wear.scale_m > 0.0 {
        wear.scale_m
    } else {
        return spans;
    };
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (s0, s1) in spans {
        let first = (s0 / scale).floor();
        let last = (s1 / scale).ceil();
        if !first.is_finite() || !last.is_finite() || last - first > (MARKING_PIECES_MAX as f64) {
            out.push((s0, s1));
            continue;
        }
        for k in first.max(0.0) as u64..last.max(0.0) as u64 {
            let (a, b) = ((k as f64) * scale, (k as f64 + 1.0) * scale);
            let (a, b) = (a.max(s0), b.min(s1));
            if a >= b || !crate::marking::patch_kept(wear, k) {
                continue;
            }
            match out.last_mut() {
                Some(last) if (last.1 - a).abs() < 1e-9 => last.1 = b,
                _ => out.push((a, b)),
            }
        }
    }
    out
}

/// Where the line from `e1` along `u` meets the line from `e2` along `u2`; `None` when they
/// are parallel or the point is not finite.
fn miter(e1: [f64; 2], u: [f64; 2], e2: [f64; 2], u2: [f64; 2]) -> Option<[f64; 2]> {
    let den = cross(u, u2);
    if den.abs() <= PARALLEL {
        return None;
    }
    let t = cross(sub(e2, e1), u2) / den;
    let m = add(e1, scale(u, t));
    (m[0].is_finite() && m[1].is_finite()).then_some(m)
}

/// `subject` clipped to the convex ring `clip` (either orientation): a convex ring, perhaps
/// empty (fewer than three points). Sutherland and Hodgman against the half plane inside each
/// of `clip`'s edges.
fn convex_clip(subject: &[[f64; 2]], boundary: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if subject.len() < 3 || boundary.len() < 3 {
        return Vec::new();
    }
    let orient = if ring_area(boundary) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let (mut a, mut b) = (subject.to_vec(), Vec::new());
    for (p, q) in edges(boundary) {
        let d = sub(q, p);
        let plane = [
            -d[1] * orient,
            d[0] * orient,
            (d[1] * p[0] - d[0] * p[1]) * orient,
        ];
        if plane[0] == 0.0 && plane[1] == 0.0 {
            continue;
        }
        clip(&a, plane, &mut b);
        std::mem::swap(&mut a, &mut b);
        if a.len() < 3 {
            return Vec::new();
        }
    }
    a
}

/// The parameters (0 to 1) of the nearest points of the segments `ab` and `cd`.
fn closest_params(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> (f64, f64) {
    let (u, v, w) = (sub(b, a), sub(d, c), sub(a, c));
    let (uu, uv, vv, uw, vw) = (dot(u, u), dot(u, v), dot(v, v), dot(u, w), dot(v, w));
    let den = uu * vv - uv * uv;
    let mut s = if den > 1e-18 {
        (uv * vw - vv * uw) / den
    } else {
        0.0
    };
    s = s.clamp(0.0, 1.0);
    let mut t = if vv > 1e-18 { (s * uv - vw) / vv } else { 0.0 };
    t = t.clamp(0.0, 1.0);
    if uu > 1e-18 {
        s = ((t * uv - uw) / uu).clamp(0.0, 1.0);
    }
    (s, t)
}

/// Every pair of roads of `world` whose surfaces are within `pad_m` of each other (touching
/// at 0), the lower id first. Candidate pairs are found by a sweep of their boxes along x, so
/// a city of thousands of roads is quick, and each is then measured: the least distance
/// between the two centre lines less both half widths there.
pub fn road_neighbours(world: &World, pad_m: f64) -> Vec<(EntityId, EntityId)> {
    let items: Vec<SweepItem> = world
        .entities()
        .filter_map(|e| {
            Some((e, e.road()?)).and_then(|(e, r)| {
                r.bounds(e).map(|b| SweepItem {
                    id: e.id,
                    bounds: inflate(b, pad_m.max(0.0)),
                    entity: e.clone(),
                    road: r.clone(),
                })
            })
        })
        .collect();
    let (earlier, _) = candidate_pairs(&items);
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        for &j in earlier.get(i).map_or(&[][..], Vec::as_slice) {
            let Some(other) = items.get(j) else { continue };
            if item
                .road
                .distance_to(&item.entity, &other.road, &other.entity)
                <= pad_m
            {
                out.push((other.id, item.id));
            }
        }
    }
    out
}

/// A box grown by `pad` on every side.
fn inflate(b: Box2, pad: f64) -> Box2 {
    if !(pad.is_finite() && pad > 0.0) {
        return b;
    }
    ([b.0[0] - pad, b.0[1] - pad], [b.1[0] + pad, b.1[1] + pad])
}

/// One road as the sweep over the roads' boxes sees it.
struct SweepItem {
    id: EntityId,
    bounds: ([f64; 2], [f64; 2]),
    entity: Entity,
    road: Road,
}

/// For every item, the items before it (in id order, which is the order of `items`) whose box
/// meets its own, and how many such pairs there are.
fn candidate_pairs(items: &[SweepItem]) -> (Vec<Vec<usize>>, u64) {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let (ka, kb) = (items.get(a), items.get(b));
        let xa = ka.map_or(0.0, |i| i.bounds.0[0]);
        let xb = kb.map_or(0.0, |i| i.bounds.0[0]);
        xa.total_cmp(&xb).then(a.cmp(&b))
    });
    let mut earlier: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut active: Vec<usize> = Vec::new();
    let mut pairs = 0u64;
    for &i in &order {
        let Some(item) = items.get(i) else { continue };
        active.retain(|&j| {
            items
                .get(j)
                .is_some_and(|o| o.bounds.1[0] >= item.bounds.0[0])
        });
        for &j in &active {
            let Some(other) = items.get(j) else { continue };
            if boxes_meet(item.bounds, other.bounds) {
                pairs += 1;
                // Items are in id order, so the lower index is the earlier road.
                let (lo, hi) = if i < j { (i, j) } else { (j, i) };
                if let Some(list) = earlier.get_mut(hi) {
                    list.push(lo);
                }
            }
        }
        active.push(i);
    }
    (earlier, pairs)
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale(a: [f64; 2], s: f64) -> [f64; 2] {
    [a[0] * s, a[1] * s]
}

fn neg(a: [f64; 2]) -> [f64; 2] {
    [-a[0], -a[1]]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// `a` turned a quarter turn in the (x, z) plane.
fn perp(a: [f64; 2]) -> [f64; 2] {
    [-a[1], a[0]]
}

fn length(a: [f64; 2]) -> f64 {
    dot(a, a).sqrt()
}

/// `a` of length 1; `None` for a zero or non-finite vector.
fn unit(a: [f64; 2]) -> Option<[f64; 2]> {
    let len = length(a);
    (len.is_finite() && len > 0.0).then(|| scale(a, 1.0 / len))
}

/// The circular sector around `centre` (radius its half width) from unit direction `from` to
/// `to`, the short way or `through` a given direction: `[centre, rim...]`, convex.
fn sector(centre: Node, from: [f64; 2], to: [f64; 2], through: Option<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut dirs = vec![from];
    match through {
        Some(m) => {
            arc(from, m, &mut dirs, 0);
            arc(m, to, &mut dirs, 0);
        }
        None => arc(from, to, &mut dirs, 0),
    }
    std::iter::once(centre.at)
        .chain(
            dirs.into_iter()
                .map(|d| add(centre.at, scale(d, centre.half))),
        )
        .collect()
}

/// Appends the directions after `a` up to and including `b`, halving until each step spans
/// at most 22.5 degrees.
fn arc(a: [f64; 2], b: [f64; 2], out: &mut Vec<[f64; 2]>, depth: u32) {
    if depth >= ARC_MAX_DEPTH || dot(a, b) >= ARC_MIN_COS {
        out.push(b);
        return;
    }
    let Some(m) = unit(add(a, b)) else {
        out.push(b);
        return;
    };
    arc(a, m, out, depth + 1);
    arc(m, b, out, depth + 1);
}

/// The box around `points`; `None` for none or a number that is not finite.
fn box_of(points: &[[f64; 2]]) -> Option<Box2> {
    let first = *points.first()?;
    let (mut lo, mut hi) = (first, first);
    for p in points {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    lo.iter()
        .chain(&hi)
        .all(|v| v.is_finite())
        .then_some((lo, hi))
}

fn boxes_meet(a: Box2, b: Box2) -> bool {
    a.0[0] <= b.1[0] && b.0[0] <= a.1[0] && a.0[1] <= b.1[1] && b.0[1] <= a.1[1]
}

/// Each edge of a ring with the point after it.
fn edges(ring: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

/// Whether convex `ring` (either orientation) holds `p`, edges included.
fn convex_contains(ring: &[[f64; 2]], p: [f64; 2]) -> bool {
    if ring.len() < 3 {
        return false;
    }
    let (mut left, mut right) = (false, false);
    for (a, b) in edges(ring) {
        let c = cross(sub(b, a), sub(p, a));
        if c > 0.0 {
            left = true;
        } else if c < 0.0 {
            right = true;
        }
        if left && right {
            return false;
        }
    }
    true
}

/// Whether two convex rings overlap or touch (separating axes).
fn convex_overlap(a: &[[f64; 2]], b: &[[f64; 2]]) -> bool {
    let project = |ring: &[[f64; 2]], axis: [f64; 2]| {
        ring.iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &p| {
                let d = dot(p, axis);
                (lo.min(d), hi.max(d))
            })
    };
    for ring in [a, b] {
        for (p, q) in edges(ring) {
            let axis = perp(sub(q, p));
            if axis == [0.0, 0.0] {
                continue;
            }
            let (a0, a1) = project(a, axis);
            let (b0, b1) = project(b, axis);
            if a1 < b0 || b1 < a0 {
                return false;
            }
        }
    }
    true
}

/// Whether the ring has area over the cell it lies in the coordinates of (the cell is the unit
/// square from `(0, 0)` to `(1, 1)`): false when the two are apart or only touch, or the ring
/// has fewer than three points. Sought along both sides of the cell and every edge of the
/// ring, as a line that separates two shapes always lies among those (the separating axis
/// test; a ring that is not convex is never said to be apart when it is not). A ring that only
/// touches the cell clips to polygons without area, which the drape leaves out anyway: saying
/// so here saves their sampling and clipping.
pub(crate) fn over_cell(ring: &[[f64; 2]]) -> bool {
    let Some(&first) = ring.first() else {
        return false;
    };
    if ring.len() < 3 {
        return false;
    }
    let (mut lo, mut hi) = (first, first);
    for p in ring {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if hi[0] <= 0.0 || lo[0] >= 1.0 || hi[1] <= 0.0 || lo[1] >= 1.0 {
        return false;
    }
    for (a, b) in edges(ring) {
        let axis = perp(sub(b, a));
        if axis == [0.0, 0.0] {
            continue;
        }
        let (mut rlo, mut rhi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in ring {
            let d = dot(*p, axis);
            rlo = rlo.min(d);
            rhi = rhi.max(d);
        }
        // The cell's projection: over its four corners, the smallest and the largest.
        let (clo, chi) = (
            axis[0].min(0.0) + axis[1].min(0.0),
            axis[0].max(0.0) + axis[1].max(0.0),
        );
        if rhi <= clo || chi <= rlo {
            return false;
        }
    }
    true
}

/// Clips `ring` to the half plane `pa * u + pb * v + pc >= 0` into `out` (Sutherland and
/// Hodgman). An edge is cut from its lexicographically smaller end, so the two polygons on
/// either side of a line cut a shared edge at the very same point.
fn clip(ring: &[[f64; 2]], [pa, pb, pc]: [f64; 3], out: &mut Vec<[f64; 2]>) {
    out.clear();
    let side = |p: [f64; 2]| pa * p[0] + pb * p[1] + pc;
    let cut = |p: [f64; 2], q: [f64; 2]| {
        let (lo, hi) = if (p[0], p[1]) <= (q[0], q[1]) {
            (p, q)
        } else {
            (q, p)
        };
        let (fl, fh) = (side(lo), side(hi));
        let t = fl / (fl - fh);
        if t.is_finite() {
            add(lo, scale(sub(hi, lo), t.clamp(0.0, 1.0)))
        } else {
            lo
        }
    };
    let Some(&last) = ring.last() else { return };
    let mut prev = last;
    for &cur in ring {
        let (fp, fc) = (side(prev), side(cur));
        if fc >= 0.0 {
            if fp < 0.0 {
                out.push(cut(prev, cur));
            }
            out.push(cur);
        } else if fp >= 0.0 {
            out.push(cut(prev, cur));
        }
        prev = cur;
    }
}

/// Drops consecutive repeated points of a ring (the last against the first too).
fn dedup_ring(ring: &mut Vec<[f64; 2]>) {
    ring.dedup();
    while ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
}

/// Twice the signed area of a ring in its own coordinates.
fn ring_area(ring: &[[f64; 2]]) -> f64 {
    edges(ring).map(|(a, b)| cross(a, b)).sum()
}

/// Positive when a fan over `positions` faces up (counter-clockwise seen from above, +Y).
fn facing(positions: &[[f64; 3]]) -> f64 {
    let Some(&[ax, _, az]) = positions.first() else {
        return 0.0;
    };
    positions
        .windows(2)
        .skip(1)
        .map(|w| match w {
            [[bx, _, bz], [cx, _, cz]] => {
                let (e1x, e1z) = (bx - ax, bz - az);
                let (e2x, e2z) = (cx - ax, cz - az);
                e1z * e2x - e1x * e2z
            }
            _ => 0.0,
        })
        .sum()
}
