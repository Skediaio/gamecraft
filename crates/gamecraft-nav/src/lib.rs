//! The navigation mesh of a GameCraft world: where a character can walk, as polygons per
//! tile, and the corners of a path over them (`docs/design/navigation.md`).
//!
//! Built the way Recast and Detour build theirs, in less code and in integers:
//!
//! 1. [`raster`]: the ground plane in voxels of [`VOXEL_M`]; per column, the walkable surfaces
//!    the terrain and the solids there give (the ground, the top of a box or cylinder, a
//!    model's triangles where they lie flat or no steeper than the agent walks), with
//!    room to stand and not too deep under water; then eroded by the agent's radius (a distance
//!    field over the columns) and grouped into regions. For an agent that swims
//!    ([`Agent::swim`]), water deeper than it wades is a surface too: the level its body hangs
//!    at, flat, so a lake is one swimmable region ([`raster`], *Swimming*]).
//! 2. [`tile`]: each region cut into rectangles, the polygons of one tile, linked by portals
//!    along the lines they share; one byte layout and one hash per tile.
//! 3. [`path`]: A\* over the polygons, tile by tile, and the funnel algorithm over the portals
//!    crossed.
//!
//! Everything a result depends on is an integer: heights in millimetres, columns and rows,
//! points as voxel corners times [`FIXED`]. The same world and the same agent give the same
//! bytes, the same hash and the same path on every platform. Nothing here reads a file, a
//! clock or a thread, and nothing panics: a hostile number is an error
//! ([`NavError`]) or a column without a surface.
//!
//! The mesh is derived data: never written, never hashed into the state of a simulation. The
//! engine keeps it per tile and per agent ([`NavCache`]) and marks dirty what an edit touches.

pub mod path;
pub mod raster;
pub mod solid;
pub mod tile;

use gamecraft_math::{Portable, StateHasher, deg_to_rad};
use gamecraft_world::limits::{MAX_DROP_DEFAULT_M, MAX_DROP_MAX_M, MAX_DROP_MIN_M};
use gamecraft_world::{
    HeightField, LinkKind, ModelBox, ModelPart, SWIM_FLOAT_DEPTH_DEFAULT_M, ShapeKind, TriMesh,
    WaterArea, World,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The side of a voxel of the ground plane, metres.
pub const VOXEL_M: f64 = 0.25;
/// The side of a tile, metres, until `nav.build` chooses another ([`TILE_SIZES_M`]).
pub const DEFAULT_TILE_M: f64 = 32.0;
/// The sides a tile may have, metres. A tile is a whole number of voxels and divides the
/// usual cell of a project (512 m) or is a cell itself.
pub const TILE_SIZES_M: [f64; 4] = [16.0, 32.0, 64.0, 128.0];
/// Heights are kept in millimetres.
pub const MM_PER_M: f64 = 1000.0;
/// A point of a path is kept in voxel units times this (a quarter of a millimetre at [`VOXEL_M`]).
pub const FIXED: i64 = 1024;
/// The agent the commands assume when none is given: the default character
/// (`gamecraft_world::Character`), the simulation's step, its deepest waded water, and a jump
/// down of at most the deepest a character drops by default (`gamecraft_world::limits::
/// MAX_DROP_DEFAULT_M`); it climbs no ladder, vaults nothing and swims nowhere until asked.
pub const DEFAULT_AGENT: Agent = Agent {
    radius_m: 0.3,
    height_m: 1.8,
    max_climb_m: 0.35,
    max_slope_deg: 45.0,
    max_depth_m: 1.5,
    max_drop_m: MAX_DROP_DEFAULT_M,
    can: Can::DROP,
    swim: None,
};
/// What a metre of swimming costs an agent that swims, against a metre of walking, when its
/// `swim` says nothing: the time it takes at the engine's numbers (the default character
/// walks 1.6 m in the time it swims 1).
pub const SWIM_COST_DEFAULT: f64 = 1.6;
/// Most a swim cost may be.
pub const SWIM_COST_MAX: f64 = 100.0;
/// The smallest swim cost: a metre of swimming is never free.
pub const SWIM_COST_MIN: f64 = 1.0;
/// Most a float depth may be, metres: the agent's height (the eye stays over the surface).
pub const SWIM_FLOAT_DEPTH_MAX_M: f64 = 5.0;
/// The smallest float depth, metres.
pub const SWIM_FLOAT_DEPTH_MIN_M: f64 = 0.1;
/// The largest radius, metres, an agent may have: the erosion is counted in voxels and the
/// padding of a tile grows with it (4 m is a car, not a character).
pub const MAX_RADIUS_M: f64 = 4.0;
/// The largest height, climb and depth, metres, an agent may have.
pub const MAX_AGENT_METRES: f64 = 10.0;
/// How far around a changed solid the tiles are marked dirty, metres: more than the erosion
/// of any agent (its radius, at most [`MAX_RADIUS_M`]).
pub const DIRTY_MARGIN_M: f64 = 5.0;
/// A region with less ground than this inside a tile is left out: a spot to stand on, not a
/// place to walk through.
pub const MIN_REGION_M2: f64 = 2.0;
/// The cosine of the steepest slope, in millionths.
const COS_SCALE: f64 = 1_000_000.0;

/// An error of the navigation mesh: a sentence that says what was wrong and what is allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavError {
    /// A field of the agent is not a usable number.
    BadAgent(String),
    /// The tile size is not one of [`TILE_SIZES_M`].
    BadTile(String),
    /// A number of the world does not fit what is kept (a height beyond ±2 000 km).
    OutOfRange(String),
}

impl fmt::Display for NavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NavError::BadAgent(why) => write!(f, "the agent is not usable: {why}"),
            NavError::BadTile(why) => write!(f, "the tile size is not usable: {why}"),
            NavError::OutOfRange(what) => write!(f, "{what} is outside what the mesh keeps"),
        }
    }
}

impl std::error::Error for NavError {}

/// Quantises a height in metres to millimetres: `round(h * 1000)`, by `floor` and `ceil` (exact
/// on every platform). `None` for a number that is not finite or beyond ±1 000 000 000 mm.
pub fn quantise_mm(h: f64) -> Option<i32> {
    if !h.is_finite() {
        return None;
    }
    let scaled = h * MM_PER_M;
    let mm = if scaled >= 0.0 {
        (scaled + 0.5).floor()
    } else {
        (scaled - 0.5).ceil()
    };
    // Within ±1e9 every double is a whole number or rounds to one.
    if mm.abs() > 1.0e9 {
        return None;
    }
    Some(mm as i32)
}

/// A point of the ground plane in metres as fixed voxel units ([`FIXED`] per voxel), `None`
/// when it is not finite or beyond ±1 000 000 m.
pub fn to_fixed(v: f64) -> Option<i64> {
    if !v.is_finite() || v.abs() > 1.0e6 {
        return None;
    }
    let fixed = (v / VOXEL_M * FIXED as f64).round();
    // |fixed| is below 2.1e9 here, well inside an i64.
    Some(fixed as i64)
}

/// Fixed voxel units as metres.
pub fn from_fixed(v: i64) -> f64 {
    v as f64 / FIXED as f64 * VOXEL_M
}

/// Voxel units as metres.
pub fn voxel_to_m(v: i64) -> f64 {
    v as f64 * VOXEL_M
}

/// Metres as voxel units (not rounded).
pub fn m_to_voxel(v: f64) -> f64 {
    v / VOXEL_M
}

/// An entity that walks: five numbers that decide what is walkable for it, what it crosses,
/// and whether it swims.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// The radius of the disc it occupies on the ground, metres. A surface closer than this to
    /// a wall, a drop or deep water is not walkable.
    pub radius_m: f64,
    /// Its standing height, metres. A surface with less room above it is not walkable.
    pub height_m: f64,
    /// The step it takes up or down, metres: stairs join, a higher edge does not.
    pub max_climb_m: f64,
    /// The steepest ground it walks on, degrees from 0 to 89.
    pub max_slope_deg: f64,
    /// The deepest water it wades, metres. A surface under more water is not walkable.
    pub max_depth_m: f64,
    /// The deepest it jumps down, metres, when it `can` drop: a ledge of more is no way.
    pub max_drop_m: f64,
    /// What it crosses besides walking: off-mesh links, each walkable for it or not.
    pub can: Can,
    /// That it swims: `None` (the default), water deeper than `max_depth_m` is not walkable,
    /// as it never was; `Some`, it is, at the surface less its float depth, for the cost
    /// ([`Swim`]).
    pub swim: Option<Swim>,
}

/// An agent that swims ([`Agent::swim`]): water deeper than it wades is walkable to it, at the
/// surface less `float_depth_m` (where its body hangs: `docs/design/water.md`, *Swimming*),
/// and a metre of it costs `cost` metres of walking in a search ([`SWIM_COST_DEFAULT`]). The
/// numbers come from a character's `swim` block, or the command's `agent`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swim {
    /// How deep the body hangs under the surface, metres, from [`SWIM_FLOAT_DEPTH_MIN_M`] to
    /// [`SWIM_FLOAT_DEPTH_MAX_M`].
    pub float_depth_m: f64,
    /// What a metre of swimming costs against a metre of walking, from [`SWIM_COST_MIN`] to
    /// [`SWIM_COST_MAX`].
    pub cost: f64,
}

impl Default for Swim {
    /// The engine's numbers: [`gamecraft_world::SWIM_FLOAT_DEPTH_DEFAULT_M`] and
    /// [`SWIM_COST_DEFAULT`].
    fn default() -> Self {
        Swim {
            float_depth_m: SWIM_FLOAT_DEPTH_DEFAULT_M,
            cost: SWIM_COST_DEFAULT,
        }
    }
}

impl Default for Agent {
    fn default() -> Self {
        DEFAULT_AGENT
    }
}

/// What an agent crosses besides walking: a jump down at a ledge, a ladder, a vault. Each
/// kind of off-mesh link is walkable for the agent or not ([`Agent::can`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Can {
    /// Jumps down a ledge of at most `max_drop_m`.
    pub drop: bool,
    /// Climbs a ladder.
    pub ladder: bool,
    /// Vaults, as the vault mechanic takes it.
    pub vault: bool,
}

impl Can {
    /// Nothing but walking.
    pub const NONE: Can = Can {
        drop: false,
        ladder: false,
        vault: false,
    };
    /// A jump down only (the default agent's).
    pub const DROP: Can = Can {
        drop: true,
        ladder: false,
        vault: false,
    };
    /// Everything.
    pub const ALL: Can = Can {
        drop: true,
        ladder: true,
        vault: true,
    };

    /// Whether the agent crosses links of `kind`. Never a door: a door is not a capability
    /// but a state of the world, and a search takes the doors it may open apart
    /// ([`find_path_opening`]).
    pub fn has(self, kind: LinkKind) -> bool {
        match kind {
            LinkKind::Drop => self.drop,
            LinkKind::Ladder => self.ladder,
            LinkKind::Vault => self.vault,
            LinkKind::Door => false,
        }
    }

    /// With `kind` crossed or not. A door is nothing to say here.
    pub fn with(self, kind: LinkKind, yes: bool) -> Can {
        match kind {
            LinkKind::Drop => Can { drop: yes, ..self },
            LinkKind::Ladder => Can {
                ladder: yes,
                ..self
            },
            LinkKind::Vault => Can { vault: yes, ..self },
            LinkKind::Door => self,
        }
    }

    /// The kinds it crosses, in the order the answers list them.
    pub fn kinds(self) -> impl Iterator<Item = LinkKind> {
        LinkKind::ALL
            .into_iter()
            .filter(move |k| *k != LinkKind::Door && self.has(*k))
    }

    /// The kinds as three bits: drop 1, ladder 2, vault 4.
    pub const fn bits(self) -> u8 {
        (self.drop as u8) | ((self.ladder as u8) << 1) | ((self.vault as u8) << 2)
    }

    /// The kinds of three bits, as [`Can::bits`] writes them; a bit beyond the three is nothing.
    pub const fn from_bits(bits: u8) -> Can {
        Can {
            drop: bits & 1 != 0,
            ladder: bits & 2 != 0,
            vault: bits & 4 != 0,
        }
    }
}

impl Agent {
    /// [`DEFAULT_AGENT`].
    pub const fn new() -> Agent {
        DEFAULT_AGENT
    }

    /// Checks the five fields: each finite and positive, `radius_m` at most [`MAX_RADIUS_M`],
    /// `height_m`, `max_climb_m` and `max_depth_m` at most [`MAX_AGENT_METRES`], and
    /// `max_slope_deg` from 1 to 89; the swim block's two numbers in their ranges.
    pub fn validate(self) -> Result<(), NavError> {
        let field = |name: &str, v: f64, max: f64| {
            if !v.is_finite() || v <= 0.0 {
                Err(NavError::BadAgent(format!(
                    "`{name}` must be a number above 0, got {v}"
                )))
            } else if v > max {
                Err(NavError::BadAgent(format!(
                    "`{name}` is {v}; it must be at most {max}"
                )))
            } else {
                Ok(())
            }
        };
        field("radius_m", self.radius_m, MAX_RADIUS_M)?;
        field("height_m", self.height_m, MAX_AGENT_METRES)?;
        field("max_climb_m", self.max_climb_m, MAX_AGENT_METRES)?;
        field("max_depth_m", self.max_depth_m, MAX_AGENT_METRES)?;
        if !self.max_drop_m.is_finite()
            || self.max_drop_m < MAX_DROP_MIN_M
            || self.max_drop_m > MAX_DROP_MAX_M
        {
            return Err(NavError::BadAgent(format!(
                "`max_drop_m` is {}; it must be from {MAX_DROP_MIN_M} to {MAX_DROP_MAX_M}",
                self.max_drop_m
            )));
        }
        if !(1.0..=89.0).contains(&self.max_slope_deg) || !self.max_slope_deg.is_finite() {
            return Err(NavError::BadAgent(format!(
                "`max_slope_deg` is {}; it must be from 1 to 89 degrees",
                self.max_slope_deg
            )));
        }
        if let Some(swim) = self.swim {
            let in_range = |name: &str, v: f64, lo: f64, hi: f64| {
                if !v.is_finite() || v < lo || v > hi {
                    Err(NavError::BadAgent(format!(
                        "`swim.{name}` is {v}; it must be a number from {lo} to {hi}"
                    )))
                } else {
                    Ok(())
                }
            };
            in_range(
                "float_depth_m",
                swim.float_depth_m,
                SWIM_FLOAT_DEPTH_MIN_M,
                SWIM_FLOAT_DEPTH_MAX_M.min(self.height_m),
            )?;
            in_range("cost", swim.cost, SWIM_COST_MIN, SWIM_COST_MAX)?;
        }
        Ok(())
    }

    /// The agent as the mesh keeps it, the fields that two agents must share to share a tile.
    pub fn key(self) -> Result<AgentKey, NavError> {
        self.validate()?;
        let mm = |name: &str, v: f64| {
            quantise_mm(v).ok_or_else(|| NavError::BadAgent(format!("`{name}` is {v}")))
        };
        // The radius in half voxels, rounded up: the distance field counts half voxels.
        let half_voxels = (2.0 * self.radius_m / VOXEL_M).ceil();
        let Some(erode_need) = u32::try_from(half_voxels as i64).ok().filter(|c| *c > 0) else {
            return Err(NavError::BadAgent(format!(
                "`radius_m` is {}; it must be at most half a voxel below 0",
                self.radius_m
            )));
        };
        let cos = deg_to_rad(self.max_slope_deg).pcos();
        let cos_q = if self.max_slope_deg >= 89.0 {
            0
        } else {
            (cos.max(0.0) * COS_SCALE).floor() as u32
        };
        let positive = |v: i32| u32::try_from(v).unwrap_or(0);
        // An agent that cannot drop shares its tiles with one that cannot drop either,
        // whatever its max_drop_m says.
        let drop_mm = if self.can.drop {
            positive(mm("max_drop_m", self.max_drop_m)?)
        } else {
            0
        };
        // An agent that does not swim keeps 0 for both: nothing of the swim is in its tiles.
        let (float_mm, swim_cost_q) = match self.swim {
            None => (0, 0),
            Some(swim) => (
                positive(mm("swim.float_depth_m", swim.float_depth_m)?),
                ((swim.cost * 1000.0).round() as i64).clamp(0, i64::from(u32::MAX)) as u32,
            ),
        };
        Ok(AgentKey {
            erode_need,
            height_mm: positive(mm("height_m", self.height_m)?),
            climb_mm: positive(mm("max_climb_m", self.max_climb_m)?),
            cos_q,
            depth_mm: positive(mm("max_depth_m", self.max_depth_m)?),
            drop_mm,
            can: self.can.bits(),
            float_mm,
            swim_cost_q,
        })
    }
}

/// An agent as the mesh keeps it: the key a tile is cached under. Two agents with the same
/// key share every tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AgentKey {
    /// The radius in half voxels, rounded up: a surface whose distance to what it cannot step
    /// to is below this is not walkable.
    pub erode_need: u32,
    /// The standing height in millimetres.
    pub height_mm: u32,
    /// The climb in millimetres.
    pub climb_mm: u32,
    /// The cosine of the steepest slope in millionths (smaller is steeper).
    pub cos_q: u32,
    /// The deepest water in millimetres.
    pub depth_mm: u32,
    /// The deepest jump down in millimetres; 0 when the agent cannot drop.
    pub drop_mm: u32,
    /// What it crosses besides walking, as bits ([`Can::bits`]).
    pub can: u8,
    /// How deep the agent's body hangs under the surface it swims at, millimetres; 0 when it
    /// does not swim, and deep water is not walkable for it.
    pub float_mm: u32,
    /// What a metre of swimming costs against a metre of walking, in thousandths; 0 when it
    /// does not swim.
    pub swim_cost_q: u32,
}

impl AgentKey {
    /// What the agent crosses besides walking.
    pub fn can(&self) -> Can {
        Can::from_bits(self.can)
    }

    /// The cost of a metre of swimming for this agent, as a multiple of a metre of walking:
    /// [`SWIM_COST_DEFAULT`] for one that does not swim (nothing is swum then).
    pub fn swim_cost(&self) -> f64 {
        if self.float_mm == 0 || self.swim_cost_q == 0 {
            SWIM_COST_DEFAULT
        } else {
            f64::from(self.swim_cost_q) / 1000.0
        }
    }
}

/// Whether a surface at `h` and a surface at `other`, in columns beside each other, are a step
/// for an agent that steps up and down `climb` millimetres. Two shores or two swum surfaces:
/// their heights differ by at most the climb. The water and the shore, whichever way it is
/// looked at: the shore lies at most the climb above the level the agent floats at. So a
/// swimmer gets out where the bank is a step up and nowhere else (a higher bank is a wall it
/// swims along, as the simulation holds it), a lower shore is a drop onto the bed, and a bank
/// at the water line is reached through the water it can wade. `float` is 0 for an agent that
/// does not swim: the climb alone, whatever is swum.
pub fn steppable(h: i32, swim: bool, other: i32, other_swim: bool, climb: i64, float: i64) -> bool {
    let rise = i64::from(other) - i64::from(h);
    if float <= 0 || swim == other_swim {
        rise.abs() <= climb
    } else {
        let shore = if swim { rise } else { -rise };
        shore <= climb
    }
}

/// A solid of the world as the raster sees it: a footprint on the ground plane and a span
/// from `bottom` to `top`, metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    /// Where it is on the ground plane.
    pub footprint: solid::Footprint,
    /// World y of its bottom.
    pub bottom: f64,
    /// World y of its top.
    pub top: f64,
    /// Whether its top is a surface to stand on (a box or a cylinder; not a sphere).
    pub standable: bool,
    /// A door's panel: often thinner than a voxel, it takes every column whose square it
    /// crosses, not only those whose centre it holds, so no way is planned through a closed
    /// door but its link (`raster`, step 2).
    pub panel: bool,
    /// The sloped top of a triangle of a `trimesh` collider ([`Slope`]): for an agent that
    /// walks its slope the span's top in each column is the triangle's height there and a
    /// surface to stand on; for any other agent the solid is what its other fields say, the
    /// block over the triangle's shadow. `None` for everything else.
    pub slope: Option<Slope>,
}

/// The sloped top of a triangle of a `trimesh` collider, as the navigation mesh reads it
/// (`docs/design/navigation.md`, *What is an obstacle*): the plane of the triangle over its
/// shadow on the ground plane. Whether it is walked is the agent's to say ([`Agent::
/// max_slope_deg`], [`Slope::within`]): the solid is the same for every agent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slope {
    /// A corner of the triangle: where the plane's height is read from.
    at: [f64; 3],
    /// How much the plane rises per metre along x and along z.
    gradient: [f64; 2],
}

impl Slope {
    /// The plane of the triangle whose one corner is `a` and whose normal is `normal`
    /// ([`mesh_solids`]), or `None` when it cannot be read: a corner or the normal not
    /// finite, a normal with no part along the upright (seen edge-on from above: a wall), or
    /// a gradient that is not finite (nearly upright, so steep that the division overflows).
    fn of(a: [f64; 3], normal: [f64; 3]) -> Option<Slope> {
        if !a.iter().chain(&normal).all(|v| v.is_finite()) || normal[1] == 0.0 {
            return None;
        }
        // The plane: normal . (p - a) = 0, solved for y.
        let gradient = [-normal[0] / normal[1], -normal[2] / normal[1]];
        if !gradient.iter().all(|g| g.is_finite()) {
            return None;
        }
        Some(Slope { at: a, gradient })
    }

    /// The square of the tangent of the slope's angle: what [`Slope::within`] compares.
    fn tan2(&self) -> f64 {
        self.gradient[0] * self.gradient[0] + self.gradient[1] * self.gradient[1]
    }

    /// Whether an agent walks this slope: `tan2` is the square of the tangent of its
    /// `max_slope_deg`, as the raster computes it once per build for the terrain (infinite at
    /// 89 degrees: everything is within).
    pub fn within(&self, tan2: f64) -> bool {
        self.tan2() <= tan2
    }

    /// The triangle's height over (`x`, `z`): the plane's, which over the shadow is between
    /// the triangle's lowest and highest corner (`low` and `high`), and clamped to them for
    /// the last bit of rounding. A place the plane cannot read stands at `low`.
    fn height_at(&self, x: f64, z: f64, low: f64, high: f64) -> f64 {
        let h =
            self.at[1] + self.gradient[0] * (x - self.at[0]) + self.gradient[1] * (z - self.at[2]);
        if h.is_finite() {
            h.clamp(low, high)
        } else {
            low
        }
    }
}

/// How wide the panel a wall of a `trimesh` collider is to the navigation mesh is, metres: a
/// triangle seen edge-on has no width, and a panel thinner than a voxel takes every column
/// it crosses.
pub const WALL_PANEL_M: f64 = 0.04;

/// How thick a flat triangle of a `trimesh` collider is to the navigation mesh, metres: a span
/// with a top to stand on is a hair thicker than its surface, and one without thickness is
/// nothing to the raster.
pub const FLAT_SPAN_M: f64 = 0.02;

/// The solids of one entity: its solid shape and the parts of its solid model (boxes, hulls,
/// the triangles of a `trimesh` collider), as the simulation collides with them; a
/// character's are left out. Pushed onto `out`, in that order. Without the ground
/// ([`solids_on`]): a prism on the terrain stands on its base.
pub fn solids_of(world: &World, entity: &gamecraft_world::Entity, out: &mut Vec<Solid>) {
    solids_on(world, entity, None, out);
}

/// [`solids_of`] over the ground `heights`: a prism on the terrain (`shape.base` `terrain`)
/// has its walls down to the ground under their corners, so its bottom is the lowest of them
/// ([`gamecraft_world::Shape::bottoms_on`]), as the characters' solids and the colliders read
/// them.
pub fn solids_on(
    world: &World,
    entity: &gamecraft_world::Entity,
    ground: Option<&HeightField>,
    out: &mut Vec<Solid>,
) {
    let is_character = entity.character().is_some();
    if let Some(shape) = entity.shape()
        && shape.solid
        && !is_character
    {
        let s = entity.scale;
        let [sx, sy, sz] = s.times(shape.size);
        let round = s.middle() * shape.size[0];
        let [px, py, pz] = entity.position;
        // A shape tipped by a pitch or a roll stands where the simulation meets it, by its
        // corners turned about the entity's position; the raster has prisms, so it is the
        // upright prism around that box ([`tipped_solid`]).
        let orientation = entity.orientation();
        // How far the solid reaches below the base: a prism on the terrain, down to the
        // lowest ground under its corners; nothing else does.
        let below = match shape.kind {
            ShapeKind::Prism if orientation.is_upright() => shape
                .bottoms_on(entity, ground)
                .iter()
                .flatten()
                .fold(0.0_f64, |low, y| low.min(*y)),
            _ => 0.0,
        };
        if shape.kind == ShapeKind::Prism && !orientation.is_upright() {
            // A rigid prism that tumbles: the hull of its extrusion, turned with it, as the
            // simulation meets it ([`tumbled_prism`]).
            if let Some(solid) = tumbled_prism(entity.position, orientation, shape, s) {
                out.push(solid);
            }
        } else if !orientation.is_upright()
            && matches!(shape.kind, ShapeKind::Box | ShapeKind::Cylinder)
        {
            let across = if shape.kind == ShapeKind::Box {
                [sx, sz]
            } else {
                [round, round]
            };
            if let Some(solid) = tipped_solid(entity.position, orientation, move |i| {
                let sign = |bit: usize| if i & bit == 0 { -0.5 } else { 0.5 };
                [
                    sign(1) * across[0],
                    if i & 2 == 0 { 0.0 } else { sy },
                    sign(4) * across[1],
                ]
            }) {
                out.push(solid);
            }
        } else {
            let (footprint, height, standable) = match shape.kind {
                ShapeKind::Box => {
                    let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
                    (
                        solid::Footprint::Rect {
                            cx: px,
                            cz: pz,
                            hx: sx / 2.0,
                            hz: sz / 2.0,
                            sin,
                            cos,
                        },
                        sy,
                        true,
                    )
                }
                ShapeKind::Cylinder => (
                    solid::Footprint::Circle {
                        cx: px,
                        cz: pz,
                        r: round / 2.0,
                    },
                    sy,
                    true,
                ),
                ShapeKind::Sphere => (
                    solid::Footprint::Circle {
                        cx: px,
                        cz: pz,
                        r: round / 2.0,
                    },
                    round,
                    false,
                ),
                // A prism that stands still is upright: its rings in world axes, and its
                // flat roof a surface to stand on.
                ShapeKind::Prism => {
                    let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
                    let rings = shape
                        .prism_rings(s)
                        .iter()
                        .map(|ring| {
                            ring.iter()
                                .map(|&[lx, lz]| {
                                    // The rectangle's world from its own frame, as `Rect` turns it.
                                    [px + lx * cos + lz * sin, pz - lx * sin + lz * cos]
                                })
                                .collect()
                        })
                        .collect();
                    (
                        solid::Footprint::prism(rings),
                        shape.height_m.unwrap_or(0.0) * s.y,
                        true,
                    )
                }
            };
            out.push(Solid {
                footprint,
                bottom: py + below,
                top: py + height,
                standable,
                panel: entity.door().is_some(),
                slope: None,
            });
        }
    }
    let solid_model = entity.model().is_some_and(|m| m.solid) && !is_character;
    if solid_model {
        world.model_parts_placed(entity, &mut |part, _| match part {
            // A hull stands where the simulation meets it: on the outline of its corners on
            // the ground plane, from its lowest to its highest corner, and nothing stands on
            // it (its top is no floor, as a tipped box's is not).
            ModelPart::Hull(hull) => {
                let mut bottom = f64::INFINITY;
                let mut top = f64::NEG_INFINITY;
                for point in hull.points() {
                    bottom = bottom.min(point[1]);
                    top = top.max(point[1]);
                }
                if bottom.is_finite() && top.is_finite() {
                    out.push(Solid {
                        footprint: solid::Footprint::prism(vec![convex_outline(hull.points())]),
                        bottom,
                        top,
                        standable: false,
                        panel: false,
                        slope: None,
                    });
                }
            }
            // An upright box is the prism it always was, to the bit; a tipped one stands where
            // the simulation meets it, by its corners turned about its centre.
            ModelPart::Box(b) => box_solid(&b, out),
            ModelPart::Mesh(mesh) => mesh_solids(&mesh, out),
        });
    }
}

/// Below this share of the square of the length of a triangle's normal, the normal's part
/// across the ground plane or along the upright is called nothing: a triangle whose normal
/// stands upright is a floor, one whose normal lies in the ground plane is a wall, seen
/// edge-on from above.
const UPRIGHT_SHARE: f64 = 1e-12;

/// The solids of the triangles of a collision mesh (a `trimesh` collider), as the navigation
/// mesh sees them: a wall (a triangle seen edge-on from above) is a panel [`WALL_PANEL_M`]
/// wide over its line, from its foot to its top; a flat triangle is a surface to stand on at
/// its height, a span [`FLAT_SPAN_M`] thick under it; a slope is a block over its shadow from
/// its lowest to its highest corner, as a tipped box is ([`tipped_solid`]), for an agent that
/// cannot walk its steepness, and for one that can a surface that rises with the triangle
/// ([`Solid::slope`], since 2026-12-21). A triangle that is not finite or has no area is left
/// out.
fn mesh_solids(mesh: &TriMesh, out: &mut Vec<Solid>) {
    for triangle in mesh.triangles() {
        let [a, b, c] = triangle;
        if [a, b, c].iter().flatten().any(|v| !v.is_finite()) {
            continue;
        }
        let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let normal = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let norm_sq = normal.iter().map(|v| v * v).sum::<f64>();
        if norm_sq <= 0.0 {
            continue;
        }
        let bottom = a[1].min(b[1]).min(c[1]);
        let top = a[1].max(b[1]).max(c[1]);
        let shadow = [[a[0], a[2]], [b[0], b[2]], [c[0], c[2]]];
        // The normal's square along the upright, and across the ground plane: a wall has
        // none of the first (it is seen edge-on from above), a floor none of the second.
        let (level, across) = (
            normal[1] * normal[1],
            normal[0] * normal[0] + normal[2] * normal[2],
        );
        if level <= UPRIGHT_SHARE * norm_sq {
            // A wall over the line between the two corners the ground plane tells apart.
            let [s0, s1, s2] = shadow;
            let (from, to) = if flat2(s0, s1) > 0.0 {
                (s0, s1)
            } else {
                (s0, s2)
            };
            let length = flat2(from, to).sqrt();
            if length <= 0.0 {
                continue;
            }
            let (nx, nz) = ((to[1] - from[1]) / length, -(to[0] - from[0]) / length);
            let half = WALL_PANEL_M / 2.0;
            let ring = vec![
                [from[0] - nx * half, from[1] - nz * half],
                [to[0] - nx * half, to[1] - nz * half],
                [to[0] + nx * half, to[1] + nz * half],
                [from[0] + nx * half, from[1] + nz * half],
            ];
            out.push(Solid {
                footprint: solid::Footprint::prism(vec![ring]),
                bottom,
                top,
                standable: false,
                panel: true,
                slope: None,
            });
            continue;
        }
        let outline = convex_outline(&triangle);
        if outline.len() < 3 {
            continue;
        }
        let flat_triangle = across <= UPRIGHT_SHARE * norm_sq;
        out.push(Solid {
            footprint: solid::Footprint::prism(vec![outline]),
            bottom: if flat_triangle {
                bottom - FLAT_SPAN_M
            } else {
                bottom
            },
            top,
            // A flat triangle is walked on at its height. A slope is a block, as a tipped
            // box is, for an agent that cannot walk it; for one that can, the raster stands
            // on the triangle's own height, column by column ([`Solid::slope`]).
            standable: flat_triangle,
            panel: false,
            slope: if flat_triangle {
                None
            } else {
                Slope::of(a, normal)
            },
        });
    }
}

/// The square of the distance between two points on the ground plane.
fn flat2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])
}

/// The solids of a model's collider box, as the navigation mesh sees it ([`solids_of`]).
fn box_solid(b: &ModelBox, out: &mut Vec<Solid>) {
    let orientation = b.orientation();
    let ModelBox {
        center,
        half,
        yaw_deg,
        ..
    } = *b;
    let [cx, cy, cz] = center;
    let [hx, hy, hz] = half;
    if !orientation.is_upright() {
        if let Some(solid) = tipped_solid(center, orientation, move |i| {
            let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
            [sign(1) * hx, sign(2) * hy, sign(4) * hz]
        }) {
            out.push(solid);
        }
        return;
    }
    let (sin, cos) = deg_to_rad(yaw_deg).psin_cos();
    out.push(Solid {
        footprint: solid::Footprint::Rect {
            cx,
            cz,
            hx,
            hz,
            sin,
            cos,
        },
        bottom: cy - hy,
        top: cy + hy,
        standable: true,
        panel: false,
        slope: None,
    });
}

/// The solid of a rigid prism that is tilted, for the raster: the upright prism around the
/// corners of the hull of its extrusion ([`gamecraft_world::Shape::extrusion`]), each turned
/// by `orientation` about `at` (the entity's position), from its lowest to its highest corner;
/// nothing stands on its top, as on a tipped box's. `None` for a corner that is not finite or
/// an outline seen edge-on.
fn tumbled_prism(
    at: [f64; 3],
    orientation: gamecraft_math::Orientation,
    shape: &gamecraft_world::Shape,
    scale: gamecraft_world::Scale,
) -> Option<Solid> {
    let Ok(hull) = shape.extrusion(scale) else {
        return None;
    };
    let mut placed = Vec::with_capacity(hull.points().len());
    let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    for point in hull.points() {
        let turned = orientation.turn(*point);
        let p = [at[0] + turned[0], at[1] + turned[1], at[2] + turned[2]];
        if !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        bottom = bottom.min(p[1]);
        top = top.max(p[1]);
        placed.push(p);
    }
    let outline = convex_outline(&placed);
    if outline.len() < 3 {
        return None;
    }
    Some(Solid {
        footprint: solid::Footprint::prism(vec![outline]),
        bottom,
        top,
        standable: false,
        panel: false,
        slope: None,
    })
}

/// The outline of the corners of a convex hull on the ground plane (their x and z), counter-
/// clockwise as the algebra counts it, without the corners inside it: Andrew's monotone chain
/// (the chain of the points sorted by x then z, from below and from above).
fn convex_outline(points: &[[f64; 3]]) -> Vec<[f64; 2]> {
    let mut flat: Vec<[f64; 2]> = points.iter().map(|p| [p[0], p[2]]).collect();
    flat.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    flat.dedup();
    let turn = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let last_two = |chain: &[[f64; 2]]| match chain {
        [.., a, b] => Some((*a, *b)),
        _ => None,
    };
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &flat {
        while last_two(&lower).is_some_and(|(a, b)| turn(a, b, p) <= 0.0) {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in flat.iter().rev() {
        while last_two(&upper).is_some_and(|(a, b)| turn(a, b, p) <= 0.0) {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    // Three corners or more is an outline; fewer is a sliver seen edge-on, which covers
    // nothing.
    if lower.len() >= 3 { lower } else { Vec::new() }
}

/// The solid of a box tipped by a pitch or a roll, for the raster: the upright prism around the
/// eight corners of the box, each `corner(i)` turned by `orientation` about `at` (the entity's
/// position for a shape, the box's centre for a model's collider box). It contains the tipped
/// box everywhere, so no way is planned through it; a ramp the simulation walks up is a block
/// to the mesh, which plans round it (`design/navigation.md`, *Open*). `None` for a corner that
/// is not finite.
fn tipped_solid(
    at: [f64; 3],
    orientation: gamecraft_math::Orientation,
    corner: impl Fn(usize) -> [f64; 3],
) -> Option<Solid> {
    let mut lo = at;
    let mut hi = at;
    for i in 0..8 {
        let [x, y, z] = orientation.turn(corner(i));
        let turned = [at[0] + x, at[1] + y, at[2] + z];
        for ((low, high), t) in lo.iter_mut().zip(hi.iter_mut()).zip(turned) {
            *low = low.min(t);
            *high = high.max(t);
        }
    }
    let finite = lo.iter().chain(hi.iter()).all(|v| v.is_finite());
    if !finite {
        return None;
    }
    let [lx, ly, lz] = lo;
    let [ux, uy, uz] = hi;
    Some(Solid {
        footprint: solid::Footprint::Rect {
            cx: (lx + ux) / 2.0,
            cz: (lz + uz) / 2.0,
            hx: (ux - lx) / 2.0,
            hz: (uz - lz) / 2.0,
            sin: 0.0,
            cos: 1.0,
        },
        bottom: ly,
        top: uy,
        standable: true,
        panel: false,
        slope: None,
    })
}

/// The smallest box around a solid's footprint on the ground plane, `(min [x, z], max [x, z])`.
pub fn solid_bounds(s: &Solid) -> ([f64; 2], [f64; 2]) {
    s.footprint.bounds()
}

/// The solids of what holds a character back, to keep out of a way planned round it
/// (`docs/design/navigation.md`, *Held back by what the mesh does not know*): a character is
/// the upright cylinder of its disc, from its feet to the top of its standing height, and its
/// top is no surface to stand on; anything else is what the raster sees in it
/// ([`solids_of`]). Empty for an entity that is neither, for one whose place is not finite,
/// and for a character whose numbers are not finite or not above zero.
pub fn blocker_solids(world: &World, entity: &gamecraft_world::Entity) -> Vec<Solid> {
    let [x, y, z] = entity.position;
    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
        return Vec::new();
    }
    if let Some(character) = entity.character() {
        let (r, h) = (character.radius_m, character.height_m);
        if !(r.is_finite() && h.is_finite() && r > 0.0 && h > 0.0) {
            return Vec::new();
        }
        return vec![Solid {
            footprint: solid::Footprint::Circle { cx: x, cz: z, r },
            bottom: y,
            top: y + h,
            standable: false,
            panel: false,
            slope: None,
        }];
    }
    let mut out = Vec::new();
    solids_of(world, entity, &mut out);
    out
}

/// The mesh of every tile kept for one world, per agent, with what an edit marked dirty.
///
/// Nothing is built here: [`NavCache::tile_or_build`] asks for a tile that is missing or dirty
/// and keeps what the caller builds. A change of the world is told to the cache as the tiles
/// it may touch ([`NavCache::mark_dirty`]) or as "everything" ([`NavCache::mark_all_dirty`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavCache {
    /// The side of the tiles, metres.
    tile_m: f64,
    /// Grows with every "everything is dirty": a tile built before is stale.
    epoch: u64,
    /// The tiles an edit touched since they were last built (empty after `mark_all_dirty`).
    dirty: BTreeSet<[i64; 2]>,
    /// The meshes, by tile then by agent.
    tiles: BTreeMap<[i64; 2], BTreeMap<AgentKey, tile::TileMesh>>,
    /// How many tile meshes were built since the cache was made: the work done, counted.
    builds: u64,
}

impl NavCache {
    /// An empty cache with tiles of [`DEFAULT_TILE_M`].
    pub fn new() -> NavCache {
        NavCache {
            tile_m: DEFAULT_TILE_M,
            ..NavCache::default()
        }
    }

    /// The side of the tiles, metres.
    pub fn tile_m(&self) -> f64 {
        self.tile_m
    }

    /// Chooses the side of the tiles; every mesh is dropped when it changes. `Err` for a side
    /// that is not one of [`TILE_SIZES_M`].
    pub fn set_tile_m(&mut self, tile_m: f64) -> Result<(), NavError> {
        if !TILE_SIZES_M.contains(&tile_m) {
            let list: Vec<String> = TILE_SIZES_M.iter().map(|m| m.to_string()).collect();
            return Err(NavError::BadTile(format!(
                "`tile_m` is {tile_m}; it must be one of {}",
                list.join(", ")
            )));
        }
        if self.tile_m != tile_m {
            self.tile_m = tile_m;
            self.forget_all();
        }
        Ok(())
    }

    /// The mesh kept for `tile` and `agent`, current or stale.
    pub fn get(&self, tile: [i64; 2], agent: AgentKey) -> Option<&tile::TileMesh> {
        self.tiles.get(&tile).and_then(|m| m.get(&agent))
    }

    /// The voxels along the side of a tile.
    pub fn tile_voxels(&self) -> u32 {
        (self.tile_m / VOXEL_M).round() as u32
    }

    /// The tile a point of the ground plane is in.
    pub fn tile_of(&self, x: f64, z: f64) -> Option<[i64; 2]> {
        if !x.is_finite() || !z.is_finite() {
            return None;
        }
        let at = |v: f64| i64::try_from((v / self.tile_m).floor() as i128).ok();
        Some([at(x)?, at(z)?])
    }

    /// Every tile kept, with the agents it was built for, in order of their coordinates.
    pub fn tiles(&self) -> impl Iterator<Item = ([i64; 2], &BTreeMap<AgentKey, tile::TileMesh>)> {
        self.tiles.iter().map(|(t, m)| (*t, m))
    }

    /// How many tiles are kept (any agent).
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// How many tiles are kept for exactly this agent.
    pub fn tiles_of(&self, agent: AgentKey) -> usize {
        self.tiles
            .values()
            .filter(|m| m.contains_key(&agent))
            .count()
    }

    /// How many tile meshes were built since the cache was made (any agent).
    pub fn builds(&self) -> u64 {
        self.builds
    }

    /// How many tiles an edit marked dirty and that were not built again since.
    pub fn dirty_count(&self) -> usize {
        self.dirty.len()
    }

    /// Whether the tile is kept for `agent` and is current (not dirty, of this epoch).
    pub fn is_current(&self, tile: [i64; 2], agent: AgentKey) -> bool {
        !self.dirty.contains(&tile)
            && self
                .tiles
                .get(&tile)
                .is_some_and(|m| m.get(&agent).is_some_and(|t| t.epoch == self.epoch))
    }

    /// Every tile is stale: they are built again, each when it is asked for.
    pub fn mark_all_dirty(&mut self) {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.dirty.clear();
    }

    /// Forgets every mesh (another tile size, another world).
    pub fn forget_all(&mut self) {
        self.tiles.clear();
        self.dirty.clear();
        self.epoch = self.epoch.wrapping_add(1).max(1);
    }

    /// The tiles that meet the box `(min [x, z], max [x, z])` of the ground plane, grown by
    /// [`DIRTY_MARGIN_M`], are stale: what a solid added, changed or removed there touches.
    /// A box that is not finite or beyond a million metres marks everything.
    pub fn mark_dirty(&mut self, min: [f64; 2], max: [f64; 2]) {
        let grow = |v: f64| v - DIRTY_MARGIN_M;
        let shrink = |v: f64| v + DIRTY_MARGIN_M;
        let Some(from) = self.tile_of(grow(min[0]), grow(min[1])) else {
            self.mark_all_dirty();
            return;
        };
        let Some(to) = self.tile_of(shrink(max[0]), shrink(max[1])) else {
            self.mark_all_dirty();
            return;
        };
        // A box wider than the whole terrain is not an edit: everything.
        let span_x = to[0].saturating_sub(from[0]);
        let span_z = to[1].saturating_sub(from[1]);
        if span_x > 4096 || span_z > 4096 {
            self.mark_all_dirty();
            return;
        }
        for tx in from[0]..=to[0] {
            for tz in from[1]..=to[1] {
                self.dirty.insert([tx, tz]);
            }
        }
    }

    /// The mesh of `tile` for `agent` when it is current, else built by `build` and kept. The
    /// epoch of the cache when the tile was built is stamped on it. `None` when `build` gives
    /// nothing (the tile cannot be built).
    pub fn tile_or_build(
        &mut self,
        tile: [i64; 2],
        agent: AgentKey,
        build: impl FnOnce() -> Option<tile::TileMesh>,
    ) -> Option<&tile::TileMesh> {
        if !self.is_current(tile, agent) {
            let Some(mut mesh) = build() else {
                // Not built: nothing current to give (a tile kept from before is stale).
                return None;
            };
            mesh.epoch = self.epoch;
            self.dirty.remove(&tile);
            self.builds = self.builds.wrapping_add(1);
            self.tiles.entry(tile).or_default().insert(agent, mesh);
        }
        self.tiles.get(&tile).and_then(|m| m.get(&agent))
    }

    /// The tiles kept, in order, at most `limit`.
    pub fn list(&self, limit: usize) -> Vec<[i64; 2]> {
        self.tiles.keys().copied().take(limit).collect()
    }

    /// Whether `tile` was marked dirty and not built since.
    pub fn is_dirty(&self, tile: [i64; 2]) -> bool {
        self.dirty.contains(&tile)
    }

    /// Whether a change of the world made the tile stale for `agent` since a mesh was built
    /// for it: the tile was marked dirty, or the mesh kept for it is of an older epoch
    /// (everything was marked stale since). A tile never built for the agent and not marked is
    /// not stale: nothing of it is out of date.
    pub fn is_stale(&self, tile: [i64; 2], agent: AgentKey) -> bool {
        self.dirty.contains(&tile)
            || self
                .tiles
                .get(&tile)
                .and_then(|m| m.get(&agent))
                .is_some_and(|t| t.epoch != self.epoch)
    }
}

/// The byte layout and the hash of what a tile holds: the engine's state hash over the bytes
/// ([`StateHasher`], FNV-1a), so two builds of the same tile give the same number.
pub fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hasher = StateHasher::new();
    hasher.write_bytes(bytes);
    hasher.finish()
}

/// The side of a tile of the terrain square, or `None` without a terrain.
pub fn terrain_side(heights: Option<&HeightField>) -> Option<f64> {
    let f = heights?;
    let [x0, z0] = f.min();
    let [x1, z1] = f.max();
    (x1 > x0 && z1 > z0).then_some((x1 - x0).max(z1 - z0))
}

/// A water area with the box around its outline (everything without one; a river: around its
/// course, half its width beyond it on every side, nothing for one that cannot be read), to skip
/// it for a column it cannot cover.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterBox {
    /// The area.
    pub area: WaterArea,
    /// `min [x, z]`, `max [x, z]` of the outline, or of the river's course grown by half its
    /// width.
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl WaterBox {
    /// The box around `area`.
    pub fn of(area: WaterArea) -> WaterBox {
        if let Some(river) = &area.river {
            // A course that cannot be read covers nothing: an empty box.
            let (min, max) = river
                .bounds()
                .unwrap_or(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]));
            return WaterBox { area, min, max };
        }
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for &[x, z] in &area.outline {
            min[0] = min[0].min(x);
            min[1] = min[1].min(z);
            max[0] = max[0].max(x);
            max[1] = max[1].max(z);
        }
        if area.outline.is_empty() {
            min = [-f64::INFINITY; 2];
            max = [f64::INFINITY; 2];
        }
        WaterBox { area, min, max }
    }

    /// Whether the area can cover (`x`, `z`).
    pub fn may_cover(&self, x: f64, z: f64) -> bool {
        x >= self.min[0] && x <= self.max[0] && z >= self.min[1] && z <= self.max[1]
    }
}

/// The areas of `water` with their boxes.
pub fn water_boxes(water: &[WaterArea]) -> Vec<WaterBox> {
    water.iter().cloned().map(WaterBox::of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn between_water_and_shore_the_shore_is_at_most_a_step_above_the_float_level() {
        let (climb, float) = (350, 1500);
        // Two shores, two swum surfaces: the climb, either way.
        assert!(steppable(0, false, 300, false, climb, float));
        assert!(!steppable(0, false, 400, false, climb, float));
        assert!(steppable(500, true, 200, true, climb, float));
        assert!(!steppable(500, true, 100, true, climb, float));
        // Out of the water onto a shore 0.3 m above or 0.5 m below the float level: a step;
        // onto one 0.7 m above: none. The same the other way round.
        assert!(steppable(500, true, 800, false, climb, float));
        assert!(steppable(800, false, 500, true, climb, float));
        assert!(steppable(500, true, 0, false, climb, float));
        assert!(!steppable(500, true, 1200, false, climb, float));
        assert!(!steppable(1200, false, 500, true, climb, float));
        // An agent that does not swim: the climb alone, whatever is swum.
        assert!(!steppable(500, true, 900, false, climb, 0));
        assert!(!steppable(500, false, 900, true, climb, 0));
        assert!(steppable(500, true, 700, false, climb, 0));
    }

    #[test]
    fn the_swim_block_is_checked_and_keyed() {
        let mut agent = Agent::new();
        assert_eq!(agent.validate(), Ok(()));
        let dry = agent.key().unwrap();
        assert_eq!((dry.float_mm, dry.swim_cost_q), (0, 0));
        agent.swim = Some(Swim::default());
        let wet = agent.key().unwrap();
        assert_eq!((wet.float_mm, wet.swim_cost_q), (1500, 1600));
        assert_eq!(wet.swim_cost(), SWIM_COST_DEFAULT);
        assert_eq!(wet.erode_need, dry.erode_need);
        assert_ne!(wet, dry, "another agent: its tiles are its own");
        // A float depth that is nothing, or over the agent's height, and a cost that is not
        // a number: errors that name the field and the range.
        agent.swim = Some(Swim {
            float_depth_m: 0.0,
            ..Swim::default()
        });
        let e = agent.validate().unwrap_err().to_string();
        assert!(
            e.contains("`swim.float_depth_m` is 0") && e.contains("0.1 to 1.8"),
            "{e}"
        );
        agent.swim = Some(Swim {
            float_depth_m: 5.0,
            ..Swim::default()
        });
        let e = agent.validate().unwrap_err().to_string();
        assert!(e.contains("swim.float_depth_m") && e.contains("1.8"), "{e}");
        agent.swim = Some(Swim {
            cost: f64::NAN,
            ..Swim::default()
        });
        let e = agent.validate().unwrap_err().to_string();
        assert!(e.contains("`swim.cost`") && e.contains("1 to 100"), "{e}");
        agent.swim = Some(Swim {
            cost: 0.5,
            ..Swim::default()
        });
        assert!(agent.validate().is_err());
        agent.swim = Some(Swim {
            float_depth_m: 1.8,
            cost: 2.0,
        });
        assert_eq!(agent.validate(), Ok(()));
        assert_eq!(agent.key().unwrap().swim_cost(), 2.0);
    }

    fn agent(radius: f64, height: f64, climb: f64, slope: f64, depth: f64) -> Agent {
        Agent {
            radius_m: radius,
            height_m: height,
            max_climb_m: climb,
            max_slope_deg: slope,
            max_depth_m: depth,
            max_drop_m: DEFAULT_AGENT.max_drop_m,
            can: DEFAULT_AGENT.can,
            swim: None,
        }
    }

    #[test]
    fn heights_quantise_the_same_way_everywhere() {
        assert_eq!(quantise_mm(0.0), Some(0));
        assert_eq!(quantise_mm(0.0005), Some(1));
        assert_eq!(quantise_mm(-0.0005), Some(-1));
        assert_eq!(quantise_mm(1.2345), Some(1235));
        assert_eq!(quantise_mm(-1.2345), Some(-1235));
        assert_eq!(quantise_mm(12.0), Some(12_000));
        assert_eq!(quantise_mm(f64::NAN), None);
        assert_eq!(quantise_mm(f64::INFINITY), None);
        assert_eq!(quantise_mm(2.0e9), None);
        assert_eq!(quantise_mm(-2.0e9), None);
        assert_eq!(quantise_mm(1.0e6), Some(1_000_000_000));
        assert_eq!(quantise_mm(-1.0e6), Some(-1_000_000_000));
    }

    #[test]
    fn points_round_to_half_a_millimetre() {
        assert_eq!(to_fixed(0.0), Some(0));
        assert_eq!(to_fixed(VOXEL_M), Some(FIXED));
        assert_eq!(to_fixed(-VOXEL_M), Some(-FIXED));
        assert_eq!(to_fixed(1.0e6), Some(4_096_000_000));
        assert_eq!(to_fixed(1.1e6), None);
        assert_eq!(to_fixed(f64::NAN), None);
        assert_eq!(from_fixed(to_fixed(12.5).unwrap_or(0)), 12.5);
        assert!((from_fixed(to_fixed(12.34).unwrap_or(0)) - 12.34).abs() < 1.3e-4);
    }

    #[test]
    fn an_agent_is_checked_and_keyed() {
        assert!(Agent::new().validate().is_ok());
        assert!(agent(0.0, 1.8, 0.35, 45.0, 1.5).validate().is_err());
        assert!(agent(-1.0, 1.8, 0.35, 45.0, 1.5).validate().is_err());
        assert!(agent(5.0, 1.8, 0.35, 45.0, 1.5).validate().is_err());
        assert!(agent(0.3, f64::NAN, 0.35, 45.0, 1.5).validate().is_err());
        assert!(agent(0.3, 1.8, 0.35, 0.0, 1.5).validate().is_err());
        assert!(agent(0.3, 1.8, 0.35, 90.0, 1.5).validate().is_err());
        let mut no_drop = Agent::new();
        no_drop.max_drop_m = 0.0;
        assert!(no_drop.validate().is_err());
        no_drop.max_drop_m = MAX_DROP_MAX_M + 1.0;
        assert!(no_drop.validate().is_err());
        no_drop.max_drop_m = f64::NAN;
        assert!(no_drop.validate().is_err());
        let a = Agent::new().key().unwrap();
        assert_eq!(
            a,
            AgentKey {
                erode_need: 3,
                height_mm: 1800,
                climb_mm: 350,
                cos_q: 707_106,
                depth_mm: 1500,
                drop_mm: 2000,
                can: 1,
                float_mm: 0,
                swim_cost_q: 0,
            }
        );
        assert_eq!(a.can(), Can::DROP);
        // An agent that cannot drop keys the same whatever its max_drop_m; one that drops
        // deeper is another agent (its tiles hold other links).
        let mut blind = Agent::new();
        blind.can = Can::NONE;
        blind.max_drop_m = 9.0;
        assert_eq!(
            blind.key().unwrap(),
            AgentKey {
                drop_mm: 0,
                can: 0,
                ..a
            }
        );
        let mut deep = Agent::new();
        deep.max_drop_m = 3.0;
        assert_eq!(deep.key().unwrap(), AgentKey { drop_mm: 3000, ..a });
        let all = Can::ALL;
        assert_eq!(all.bits(), 7);
        assert_eq!(Can::from_bits(7), all);
        assert_eq!(Can::from_bits(8), Can::NONE);
        // A door is no capability: whoever may open it crosses it, and the kinds do not
        // list it.
        assert_eq!(all.kinds().collect::<Vec<_>>(), LinkKind::ALL[..3].to_vec());
        assert!(!all.has(LinkKind::Door) && !all.with(LinkKind::Door, true).has(LinkKind::Door));
        assert!(!Can::DROP.has(LinkKind::Ladder) && Can::DROP.with(LinkKind::Ladder, true).ladder);
        // A share of a half voxel more is the same erosion; a millimetre more is another agent.
        assert_eq!(agent(0.3, 1.8, 0.35, 45.0, 1.5).key().unwrap(), a);
        assert_eq!(agent(0.26, 1.8, 0.35, 45.0, 1.5).key().unwrap(), a);
        assert_ne!(agent(0.6, 1.8, 0.35, 45.0, 1.5).key().unwrap(), a);
        assert_ne!(agent(0.3, 1.801, 0.35, 45.0, 1.5).key().unwrap(), a);
        assert_eq!(agent(0.3, 1.8, 0.35, 89.0, 1.5).key().unwrap().cos_q, 0);
    }

    #[test]
    fn a_cache_marks_what_an_edit_touches() {
        let mut cache = NavCache::new();
        assert_eq!(cache.tile_m(), 32.0);
        assert_eq!(cache.tile_voxels(), 128);
        assert_eq!(cache.tile_of(0.0, 0.0), Some([0, 0]));
        assert_eq!(cache.tile_of(-0.5, 31.9), Some([-1, 0]));
        assert_eq!(cache.tile_of(f64::NAN, 0.0), None);
        let key = Agent::new().key().unwrap();
        // Nothing is current before it was built.
        assert!(!cache.is_current([0, 0], key));
        let built = cache.tile_or_build([0, 0], key, || {
            Some(tile::TileMesh::empty([0, 0], 128, key))
        });
        assert!(built.is_some());
        assert!(cache.is_current([0, 0], key));
        // An edit at (10, 10) touches the tile it is in and, grown by the margin, none other.
        cache.mark_dirty([7.0, 7.0], [8.0, 8.0]);
        assert!(cache.is_dirty([0, 0]) && !cache.is_current([0, 0], key));
        assert_eq!(cache.dirty_count(), 1);
        // An edit at a corner touches the tiles around it.
        cache.mark_dirty([31.0, 31.0], [33.0, 33.0]);
        assert!(cache.is_dirty([0, 0]) && cache.is_dirty([1, 0]) && cache.is_dirty([0, 1]));
        assert_eq!(cache.dirty_count(), 4);
        // An edit beyond any world marks everything, and forgets the small list.
        cache.mark_dirty([f64::NAN, 0.0], [1.0, 1.0]);
        assert_eq!(cache.dirty_count(), 0);
        assert!(!cache.is_current([0, 0], key));
        // A tile that cannot be built is not given out as current.
        assert!(cache.tile_or_build([0, 0], key, || None).is_none());
        // Another tile size drops everything.
        cache.set_tile_m(64.0).unwrap();
        assert_eq!(cache.tile_count(), 0);
        assert_eq!(cache.tile_voxels(), 256);
        let err = cache.set_tile_m(48.0).unwrap_err().to_string();
        assert!(err.contains("48") && err.contains("16"), "{err}");
    }

    #[test]
    fn water_is_skipped_outside_its_box() {
        let area = WaterArea {
            entity: gamecraft_world::EntityId(1),
            level: 1.0,
            outline: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
            flow: [0.0; 2],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: None,
        };
        let b = WaterBox::of(area);
        assert!(b.may_cover(5.0, 5.0) && !b.may_cover(11.0, 5.0));
        let sea = WaterBox::of(WaterArea {
            entity: gamecraft_world::EntityId(2),
            level: 0.0,
            outline: Vec::new(),
            flow: [0.0; 2],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: None,
        });
        assert!(sea.may_cover(1e9, -1e9));
        // A river's box is its course grown by half its width, at its ends too.
        let river = WaterBox::of(WaterArea {
            entity: gamecraft_world::EntityId(3),
            level: 3.0,
            outline: Vec::new(),
            flow: [0.0; 2],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: Some(gamecraft_world::RiverCourse::new(
                vec![[0.0, 3.0, 0.0], [10.0, 2.0, 4.0]],
                4.0,
                1.0,
            )),
        });
        assert_eq!(river.min, [-2.0, -2.0]);
        assert_eq!(river.max, [12.0, 6.0]);
        assert!(river.may_cover(-1.9, 5.9) && !river.may_cover(-2.1, 0.0));
        // A course that cannot be read covers nothing.
        let none = WaterBox::of(WaterArea {
            entity: gamecraft_world::EntityId(4),
            level: 0.0,
            outline: Vec::new(),
            flow: [0.0; 2],
            visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
            river: Some(gamecraft_world::RiverCourse::new(Vec::new(), 4.0, 1.0)),
        });
        assert!(!none.may_cover(0.0, 0.0) && !none.area.covers(0.0, 0.0));
    }

    /// The square of the tangent of an agent's `max_slope_deg`, as the raster computes it
    /// once per build.
    fn tan2_of(agent: Agent) -> f64 {
        let c = f64::from(agent.key().unwrap().cos_q) / 1.0e6;
        (1.0 - c * c) / (c * c)
    }

    #[test]
    fn a_slope_is_the_plane_of_its_triangle() {
        // Rising 2 m over 4 m along z, from a corner at x = 1: half a metre a metre.
        let slope = Slope::of([1.0, 0.0, 0.0], [0.0, -16.0, 8.0]).unwrap();
        for z in [0.0, 1.0, 2.5, 4.0] {
            let h = slope.height_at(7.0, z, 0.0, 2.0);
            assert!((h - 0.5 * z).abs() < 1e-12, "{h}");
        }
        // Beyond the triangle's own heights the plane is held to them, and a place that is
        // no number stands at the lowest corner.
        assert_eq!(slope.height_at(0.0, 100.0, 0.0, 2.0), 2.0);
        assert_eq!(slope.height_at(0.0, -100.0, 0.0, 2.0), 0.0);
        assert_eq!(slope.height_at(f64::NAN, 0.0, 0.0, 2.0), 0.0);
        assert!((slope.tan2() - 0.25).abs() < 1e-12);
        // 26.57 degrees: within an agent's 27 and within its own 26.57 (the cosine is
        // rounded down, so the limit itself is within), not within 26. At 89 everything is.
        let limit = 0.5_f64.patan() * (180.0 / core::f64::consts::PI);
        for (deg, within) in [(27.0, true), (limit, true), (26.0, false), (89.0, true)] {
            let agent = Agent {
                max_slope_deg: deg,
                ..Agent::new()
            };
            assert_eq!(slope.within(tan2_of(agent)), within, "{deg} degrees");
        }
    }

    #[test]
    fn a_slope_refuses_what_it_cannot_read() {
        let a = [0.0, 0.0, 0.0];
        // A normal with no part along the upright: a wall, seen edge-on from above.
        assert!(Slope::of(a, [0.0, 0.0, 8.0]).is_none());
        assert!(Slope::of(a, [0.0, f64::NAN, 8.0]).is_none());
        assert!(Slope::of([f64::INFINITY, 0.0, 0.0], [0.0, -16.0, 8.0]).is_none());
        // Nearly upright: the least number there is along the upright, and the gradient is
        // beyond every number.
        let least = f64::from_bits(1);
        assert!(Slope::of(a, [1.0, least, 0.0]).is_none());
    }

    #[test]
    fn a_mesh_gives_a_solid_per_triangle_it_can_read() {
        // No area, a corner that is no number, and no corner that is one: nothing. A wall, a
        // flat deck, a slope and a nearly upright triangle: one solid each, as the mesh has
        // always read them, and the two slopes carry their plane for an agent that walks it.
        let triangles: Vec<[[f64; 3]; 3]> = vec![
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [f64::NAN, 1.0, 0.0]],
            [[0.0, 0.0, 0.0], [f64::INFINITY, 1.0, 0.0], [0.0, 1.0, 4.0]],
            [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0]],
            [[0.0, 0.5, 8.0], [4.0, 0.5, 8.0], [4.0, 0.5, 12.0]],
            [[0.0, 0.0, -8.0], [4.0, 0.0, -8.0], [4.0, 2.0, -4.0]],
            [[0.0, 0.0, 4.0], [1.0, 0.0, 4.0], [0.0, 3.0, 4.00001]],
        ];
        let mesh = TriMesh::new(
            triangles.iter().flatten().copied().collect(),
            (0..triangles.len() * 3).map(|i| i as u32).collect(),
        );
        let mut solids = Vec::new();
        mesh_solids(&mesh, &mut solids);
        let [wall, flat, slope, upright]: [&Solid; 4] = std::array::from_fn(|i| &solids[i]);
        assert!(
            wall.panel && !wall.standable && wall.slope.is_none(),
            "{wall:?}"
        );
        assert!(
            flat.standable
                && !flat.panel
                && flat.slope.is_none()
                && (flat.bottom - 0.48).abs() < 1e-12
                && flat.top == 0.5,
            "{flat:?}"
        );
        for solid in [slope, upright] {
            assert!(!solid.standable && !solid.panel, "{solid:?}");
        }
        assert!(slope.slope.is_some_and(|s| s.within(1.0)), "{slope:?}");
        assert!(upright.slope.is_some_and(|s| !s.within(1.0)), "{upright:?}");
    }
}
