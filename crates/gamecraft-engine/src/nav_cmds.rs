//! Navigation: `nav.build`, `nav.path`, `nav.info` and `nav.links`
//! (`docs/design/navigation.md`).
//!
//! The mesh is derived data the session keeps per tile and per agent ([`NavSlot`]): built when
//! a command asks for a tile, marked dirty by the edits that touch it ([`sync_nav`]) and built
//! again when it is asked for next. The commands are queries: they change no world and no
//! history, and answer for the running world while playing, else for the document.
//!
//! [`Source`] is what the search reads: the world, its height field, the spatial index (which
//! entities may lie in a tile), the water areas and the entities with a `nav_link` (the
//! ladders and vaults of the mesh), in front of the cache.

use crate::error::{CommandError, bad, failed};
use crate::journal::hash_text;
use crate::params::Params;
use crate::session::{Clock, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, kind_of, param, spec};
use gamecraft_nav::Swim;
use gamecraft_nav::path::{
    self, Anchored, DEFAULT_SNAP_M, Found, MAX_SNAP_M, NotFound, PathResult, Place, Tiles,
};
use gamecraft_nav::raster::TileInput;
use gamecraft_nav::tile::TileMesh;
use gamecraft_nav::{
    Agent, AgentKey, Can, DEFAULT_TILE_M, NavCache, SWIM_COST_DEFAULT, Solid, TILE_SIZES_M,
    VOXEL_M, WaterBox, quantise_mm, solid_bounds, solids_of, to_fixed, water_boxes,
};
use gamecraft_sim::SpatialIndex;
use gamecraft_world::{Entity, EntityId, HeightField, LinkKind, World, water_areas};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: build_spec,
        handler: Handler::Query(build),
    },
    Registration {
        spec: path_spec,
        handler: Handler::Query(path),
    },
    Registration {
        spec: info_spec,
        handler: Handler::Query(info),
    },
    Registration {
        spec: links_spec,
        handler: Handler::Query(links),
    },
];

/// Most links one `nav.links` lists.
pub const MAX_LISTED_LINKS: usize = 10_000;
/// The radius around `near` that `nav.links` lists when `radius_m` says nothing, metres.
const DEFAULT_RADIUS_M: f64 = 100.0;

/// Most tiles one `nav.build` builds: a world of 8 km at 32 m tiles.
pub const MAX_BUILD_TILES: usize = 65_536;
/// Most tiles `nav.info` lists.
pub const MAX_LISTED_TILES: usize = 10_000;
/// Most cells one `nav.build` names.
pub const MAX_CELLS: usize = 10_000;
/// The side of a cell of a project's grid when `nav.build {cells}` says nothing: the usual one.
const DEFAULT_CELL_M: f64 = 512.0;
/// The sides a project's cells may have (`gamecraft_project::cells`).
const CELL_MIN_M: f64 = 16.0;
const CELL_MAX_M: f64 = 16_384.0;

const AGENT_DOC: &str = "The agent that walks: {radius_m?, height_m?, max_climb_m?, \
     max_slope_deg?, max_depth_m?, max_drop_m?, can?, swim?}, or the id or name of an entity \
     with a `character` component (its radius, height, slope, `can`, `max_drop_m` and, when \
     its `swim` block is enabled, its swimming); left out: the default character's (radius 0.3 \
     m, height 1.8 m, climb 0.35 m, slope 45, depth 1.5 m, a jump down of at most 2 m, no \
     ladder, no vault and no swimming). `can` is the kinds of off-mesh link it crosses: any of \
     `drop`, `ladder`, `vault` (`[]`: it walks). `swim` says it swims: `true` (it floats 1.5 m \
     under the surface, and a metre of swimming costs 1.6 of walking) or {float_depth_m?, \
     cost?}; left out or `false`, water deeper than `max_depth_m` is not walkable for it. The \
     mesh is kept per agent.";

fn agent_param() -> crate::spec::ParamSpec {
    param("agent", T::Any, AGENT_DOC)
}

fn build_spec() -> CommandSpec {
    let sizes: Vec<String> = TILE_SIZES_M.iter().map(|m| m.to_string()).collect();
    spec(
        "nav.build",
        "Build Navigation",
        &format!(
            "Builds the navigation mesh ahead of time: the tiles that meet `cells` of the \
             project's grid, or every tile over the terrain. A tile is built when it is missing \
             or an edit marked it dirty; a current one is kept. A path builds the tiles it \
             enters by itself, so this is for doing the work before it is asked for. Another \
             `tile_m` than the mesh has drops every tile first. {}",
            AGENT_DOC
        ),
        vec![
            param(
                "cells",
                T::Array,
                &format!(
                    "[[cx, cz], ...] cells of the project's grid (at most {MAX_CELLS}): a cell \
                     `[cx, cz]` of side `cell_size_m` covers x from cx times the side to the \
                     next; left out: every tile over the terrain"
                ),
            ),
            param(
                "cell_size_m",
                T::Number,
                &format!(
                    "The side of a cell of the project's grid, metres ({CELL_MIN_M} to \
                     {CELL_MAX_M}; a project's `cell_size_m`, 512 usual)"
                ),
            )
            .unit("m")
            .default(json!(DEFAULT_CELL_M)),
            param(
                "tile_m",
                T::Number,
                &format!(
                    "The side of the tiles, metres: one of {} (left out: as they are, 32 m at \
                     first); another one drops every tile first. A tile divides the cell of a \
                     project when the cell is a multiple of it",
                    sizes.join(", ")
                ),
            )
            .unit("m")
            .default(json!(DEFAULT_TILE_M)),
            agent_param(),
        ],
        "{tile_m, agent: {radius_m, height_m, max_climb_m, max_slope_deg, max_depth_m}, tiles, \
         built, kept, cells, polygons, ms}",
        json!({}),
    )
    .query()
}

fn path_spec() -> CommandSpec {
    spec(
        "nav.path",
        "Find Path",
        &format!(
            "Finds how an agent walks from `from` to `to` over the navigation mesh: the \
             corners of a path, as few as possible, the two places included, and the off-mesh \
             links on the way: a jump down at a ledge, a ladder or a vault, each with its kind, \
             where it starts and where it lands, both points being corners of the path. A link \
             is taken only when the agent `can` (a jump down of at most its max_drop_m), and \
             costs its length times a factor per kind (drop 2, ladder 3, vault 2) against a \
             metre of walking. Each place snaps to the nearest walkable point within `snap_m`; \
             where layers lie above each other (a bridge over a street) the one nearest the \
             given y, else the ground. Without a path: `ok: false` and why, and the walkable \
             point the search came nearest to `to` with. The tiles the search enters are built \
             as needed. {}",
            AGENT_DOC
        ),
        vec![
            param(
                "from",
                T::Any,
                "Where it starts: `[x, z]` on the ground, `[x, y, z]` near that height, or \
                 an entity (its id or name), from its base.",
            )
            .required(),
            param("to", T::Any, "Where it ends, as `from`.").required(),
            param(
                "debug",
                T::Boolean,
                "Draw a found path in the nav.path group.",
            )
            .default(json!(false)),
            agent_param(),
            param(
                "snap_m",
                T::Number,
                &format!(
                    "How far a place may be from anything walkable for this agent, metres \
                     (above 0, at most {MAX_SNAP_M}): a place in the strip a wall keeps clear \
                     snaps to the edge of that strip"
                ),
            )
            .unit("m")
            .default(json!(DEFAULT_SNAP_M)),
        ],
        "{ok: true, agent, points: [[x, y, z], ...], length_m, swim_m, corners, links: [{kind, \
         at, from: [x, y, z], to: [x, y, z], entity}], from: {position, snapped_m, tile, \
         polygon}, to: {...}, polygons, tiles, expanded, ms} or {ok: false, agent, reason, \
         nearest, nearest_m, expanded, tiles, ms}",
        json!({"from": [0, 0], "to": [10, 0]}),
    )
    .query()
}

fn links_spec() -> CommandSpec {
    spec(
        "nav.links",
        "List Off-mesh Links",
        &format!(
            "Lists the off-mesh links of the navigation mesh around a place: the jumps down at \
             ledges the mesh found and the ladders and vaults of the `nav_link` components, \
             each with its kind, where it starts and lands, the entity that declares it, \
             whether the agent can cross it (`can_cross`), and the tile and polygon of both \
             ends (`null` for an end that is not on the mesh). A `nav_link` that could not be \
             placed is listed under `rejected` with the reason. The tiles within `radius_m` of \
             `near` are built as needed. {}",
            AGENT_DOC
        ),
        vec![
            param(
                "near",
                T::Array,
                "The ground point `[x, z]` the links are listed around; left out: the origin",
            ),
            param(
                "radius_m",
                T::Number,
                "How far around `near` to look, metres, above 0.",
            )
            .unit("m")
            .default(json!(DEFAULT_RADIUS_M)),
            agent_param(),
        ],
        "{agent, links: [{kind, from: [x, y, z], to: [x, y, z], entity, can_cross, tile, \
         polygon, to_tile, to_polygon}], rejected: [{entity, name, tile, reason}], tiles, built, \
         ms}",
        json!({"near": [0, 0], "radius_m": 64}),
    )
    .query()
}

fn info_spec() -> CommandSpec {
    spec(
        "nav.info",
        "Navigation Info",
        &format!(
            "Says what the session keeps of the navigation mesh for an agent: how many tiles, \
             polygons and walkable columns, how many off-mesh links of each kind (drops, \
             ladders, vaults), how many `nav_link` components could not be placed, how many \
             tiles an edit left dirty, how long they took to build, how many tile meshes and \
             ways were made since the session's mesh was made (the work done, counted), and \
             per tile its counts, its links, its time and its hash (the same tile gives the \
             same hash on every platform). {}",
            AGENT_DOC
        ),
        vec![agent_param()],
        "{tile_m, agent: {...}, tiles, dirty, polygons, vertices, cells, links: {drop, ladder, \
         vault}, rejected, built_ms, built_tiles, ways, list: [{tile, dirty, polygons, cells, \
         regions, links: {drop, ladder, vault}, ms, hash}]}",
        json!({}),
    )
    .query()
}

/// What the session keeps of the mesh: the world it was made for, the tiles per agent, the
/// water areas and the entities with a `nav_link`.
#[derive(Clone, Debug)]
pub(crate) struct NavSlot {
    /// The world the cache was last brought up to date with.
    pub base: World,
    /// The tiles, per agent, and what is dirty.
    pub cache: NavCache,
    /// The water areas of the base world with the box around each.
    pub water: Vec<WaterBox>,
    /// Whether the water must be read again (an entity with water changed, or everything is
    /// stale). Read when the next tile is built, not before.
    pub water_stale: bool,
    /// The entities of the base world with a `nav_link` component, in id order: their ladders
    /// and vaults are placed on the tiles they lie on.
    pub link_ids: Vec<EntityId>,
    /// Whether `link_ids` must be read again (a change that could not be followed entity by
    /// entity). Read when the next tile is built, not before.
    pub links_stale: bool,
    /// The entities of the base world with a `door` component, in id order: the way through
    /// each is placed on the tile of its panel.
    pub door_ids: Vec<EntityId>,
    /// The links whose two points may lie in the tile last read ([`Source`]'s `Tiles`), and
    /// the doors near it: read for one tile, kept for the builds of that tile.
    pub tile_links: Vec<EntityId>,
    /// The doors whose panel lies near the tile last read.
    pub tile_doors: Vec<EntityId>,
    /// Whether `door_ids` must be read again. Read when the next tile is built, not before.
    pub doors_stale: bool,
    /// How many changes of the world marked tiles since the slot was made
    /// ([`sync_nav`], `Session::nav_stale`). A route planned over the mesh is planned again
    /// when it is blocked and this moved since (`crate::walk`).
    pub edits: u64,
    /// For each character with a route over the mesh, `edits` when its route was planned.
    pub planned: BTreeMap<EntityId, u64>,
    /// For each character with a way towards what moves, `edits` when that way was planned
    /// (`crate::steer`).
    pub steer_planned: BTreeMap<EntityId, u64>,
    /// The tick the ways towards what moves were last planned in, and how many were planned
    /// there: at most [`crate::steer::MAX_PLANS_PER_TICK`] a tick, the lowest ids first.
    pub steer_tick: Option<u64>,
    /// How many ways towards what moves were planned in [`NavSlot::steer_tick`].
    pub steer_plans: u32,
    /// How many ways were planned over the mesh since the slot was made: by `nav.path`, by
    /// the routes of walkers and by the ways towards what moves. The work done, counted.
    pub ways: u64,
}

impl NavSlot {
    /// A slot for a world: nothing built, the water not yet read.
    pub fn new(base: World) -> NavSlot {
        NavSlot {
            base,
            cache: NavCache::new(),
            water: Vec::new(),
            water_stale: true,
            link_ids: Vec::new(),
            links_stale: true,
            door_ids: Vec::new(),
            doors_stale: true,
            tile_links: Vec::new(),
            tile_doors: Vec::new(),
            edits: 0,
            planned: BTreeMap::new(),
            steer_planned: BTreeMap::new(),
            steer_tick: None,
            steer_plans: 0,
            ways: 0,
        }
    }
}

/// How far from a door's panel the ground a character stands on to go through it may lie,
/// metres: a character's radius and a margin (`gamecraft_nav::tile::TileMesh::build`).
pub(crate) const DOOR_SIDE_REACH_M: f64 = 2.0;

/// The agent of a character: its `radius_m`, `height_m` and `max_slope_deg`, what it `can`
/// cross, how deep it drops (`max_drop_m`) and whether it swims (its `swim` block, when it is
/// enabled: the depth its body hangs at, and the engine's cost of a metre of swimming); a
/// field it leaves out is the default agent's. `Err` when they are not an agent a mesh can be
/// built for (the sentence says which field).
pub(crate) fn character_agent(entity: &Entity) -> Result<Agent, gamecraft_nav::NavError> {
    let mut agent = Agent::new();
    if let Some(character) = entity.character() {
        agent.radius_m = character.radius_m;
        agent.height_m = character.height_m;
        agent.max_slope_deg = character.max_slope_deg;
        if let Some(can) = &character.can {
            agent.can = can_kinds(can);
        }
        if let Some(drop) = character.max_drop_m {
            agent.max_drop_m = drop;
        }
        agent.swim = swim_of(character);
    }
    agent.key()?;
    Ok(agent)
}

/// What a character's `swim` block makes of its agent: `Some` when the block is enabled (it
/// hangs `float_depth_m` under the surface; a metre of swimming costs
/// [`SWIM_COST_DEFAULT`]), `None` without the block or with it off.
fn swim_of(character: &gamecraft_world::Character) -> Option<Swim> {
    character
        .swim
        .as_ref()
        .filter(|swim| swim.enabled)
        .map(|swim| Swim {
            float_depth_m: swim.float_depth_m,
            cost: SWIM_COST_DEFAULT,
        })
}

/// The kinds of link an agent `can` cross, from the list that names them.
fn can_kinds(kinds: &[LinkKind]) -> Can {
    let mut can = Can::NONE;
    for kind in kinds {
        can = can.with(*kind, true);
    }
    can
}

/// A place of the ground plane `[x, z]`, on the layer nearest the ground there (`None` beyond
/// the million metres a place may be from the origin).
pub(crate) fn ground_place(x: f64, z: f64, heights: Option<&HeightField>) -> Option<Place> {
    Some(Place {
        x: to_fixed(x)?,
        z: to_fixed(z)?,
        near_h: heights
            .and_then(|f| f.height_at(x, z))
            .and_then(quantise_mm),
    })
}

/// The place a character stands on: `[x, z]`, on the layer nearest its own height (it may
/// stand on a box, above the ground).
pub(crate) fn standing_place(entity: &Entity) -> Option<Place> {
    let [x, y, z] = entity.position;
    Some(Place {
        x: to_fixed(x)?,
        z: to_fixed(z)?,
        near_h: quantise_mm(y),
    })
}

/// Marks what an edit between the slot's `base` and `current` touched, then makes `current`
/// the base. Called before a command reads the mesh. `levelled` says whether roads flatten the
/// ground of `current` ([`gamecraft_world::Ground::natural`] is kept): then a sculpt edit
/// moves the bed of every flattening road whose zone it meets, along the whole zone.
pub(crate) fn sync_nav(slot: &mut NavSlot, current: &World, levelled: bool) {
    if slot.base == *current {
        return;
    }
    let base = std::mem::replace(&mut slot.base, current.clone());
    let mut marked = false;
    match current.changes_since(&base) {
        Some(changes) => {
            let touched = changes.touched();
            let changed = changes.changed;
            let removed = changes.removed;
            // The entities with a `nav_link`: those that stopped having one, or went, leave
            // the list, those that got one join it (in id order).
            let mut links = std::mem::take(&mut slot.link_ids);
            links.retain(|id| !changed.contains(id) && !removed.contains(id));
            links.extend(
                changed
                    .iter()
                    .filter(|id| current.entity(**id).is_some_and(|e| e.nav_link().is_some())),
            );
            links.sort_unstable();
            links.dedup();
            slot.link_ids = links;
            // The entities with a `door`, the same way.
            let mut doors = std::mem::take(&mut slot.door_ids);
            doors.retain(|id| !changed.contains(id) && !removed.contains(id));
            doors.extend(
                changed
                    .iter()
                    .filter(|id| current.entity(**id).is_some_and(|e| e.door().is_some())),
            );
            doors.sort_unstable();
            doors.dedup();
            slot.door_ids = doors;
            // A road that started or stopped flattening the ground, went, or whose zone
            // moved: the tiles under its zone, before and after. It is what the ground
            // computes again for that road (`World::rebuild_ground`), asked of the same
            // change; a road has no solid and is no edit of the terrain, so nothing else
            // marks these, and a way over them was planned over the bed as it was.
            for (lo, hi) in current.flattening_zones_changed(&base, &touched) {
                slot.cache.mark_dirty(lo, hi);
                marked = true;
            }
            // Ground a tool moved: the soil layer changed under these samples, as they were
            // and as they are (`World::soil_changed_area`).
            if base.soil != current.soil
                && let Some([x0, z0, x1, z1]) = current.soil_changed_area(&base).ok().flatten()
            {
                slot.cache.mark_dirty([x0, z0], [x1, z1]);
                marked = true;
            }
            // What an entity is to the mesh, where it is (or was): the tiles its solids lie
            // in, its link's two tiles, the tiles either side of its door's panel; water makes
            // the water stale.
            let mut mark = |slot: &mut NavSlot, world: &World, entity: Option<&Entity>| {
                let Some(entity) = entity else {
                    return;
                };
                if entity.water().is_some() {
                    slot.water_stale = true;
                }
                let mut solids: Vec<Solid> = Vec::new();
                solids_of(world, entity, &mut solids);
                for solid in &solids {
                    let (lo, hi) = solid_bounds(solid);
                    slot.cache.mark_dirty(lo, hi);
                    marked = true;
                }
                // A `nav_link` is placed on the tile of its start and lands on the tile of
                // its end: both are stale after it moved, before and after.
                if let Some(link) = entity.nav_link()
                    && let Some(placed) = link.placed(entity)
                {
                    for at in [placed.from, placed.to] {
                        slot.cache.mark_dirty([at[0], at[2]], [at[0], at[2]]);
                    }
                    marked = true;
                }
                // The way through a door lies on the tiles of the ground on both sides of
                // its panel: stale after the panel moved, turned or was made, or went.
                if let Some(door) = entity.door()
                    && let Some(sides) = door.sides(entity, DOOR_SIDE_REACH_M)
                {
                    for at in sides {
                        slot.cache.mark_dirty([at[0], at[2]], [at[0], at[2]]);
                    }
                    marked = true;
                }
            };
            // New or changed entities: the tiles their solids lie in, before and after (the
            // erosion of any agent reaches 5 m beyond a solid).
            for id in &changed {
                mark(slot, &base, base.entity(*id));
                mark(slot, current, current.entity(*id));
            }
            // Removed ones: where they were.
            for id in &removed {
                mark(slot, &base, base.entity(*id));
            }
        }
        None => {
            // Not followable entity by entity (the prefabs differ, an entity got another
            // parent, the ids went back): every tile is stale, rebuilt when it is asked for,
            // and the links are read again.
            slot.cache.mark_all_dirty();
            slot.water_stale = true;
            slot.links_stale = true;
            slot.doors_stale = true;
            marked = true;
        }
    }
    match (&base.terrain, &current.terrain) {
        (Some(before), Some(after)) if before != after => {
            let same_grid = before.size_m == after.size_m
                && before.cell_m == after.cell_m
                && before.source == after.source;
            // One sculpt edit appended: the tiles of its area. Paint, layers and rules change
            // no height; anything else (an edit removed, another grid or source) is every tile.
            let appended = same_grid
                && after.edits.len() == before.edits.len() + 1
                && after
                    .edits
                    .iter()
                    .zip(before.edits.iter())
                    .all(|(a, b)| a == b);
            let sculpt = appended
                .then(|| after.edits.last())
                .flatten()
                .filter(|edit| !edit.is_paint());
            match sculpt {
                Some(edit) => {
                    let area = edit.bounds();
                    let [x0, z0, x1, z1] = area;
                    slot.cache.mark_dirty([x0, z0], [x1, z1]);
                    // A flattening road's bed follows the ground along its whole length: a
                    // sculpt edit that meets its zone moves the bed farther than the edit
                    // reaches (the same tiles `World::rebuild_ground` computes again).
                    if levelled {
                        for (lo, hi) in current.flattening_zones_over(area) {
                            slot.cache.mark_dirty(lo, hi);
                        }
                    }
                    marked = true;
                }
                None if same_grid
                    && after.edits.len() >= before.edits.len()
                    && after.edits.starts_with(before.edits.as_slice()) =>
                {
                    // Only paint, layers or rules were added: the heights are the same.
                }
                None => {
                    slot.cache.mark_all_dirty();
                    marked = true;
                }
            }
        }
        (Some(_), None) | (None, Some(_)) => {
            slot.cache.mark_all_dirty();
            marked = true;
        }
        _ => {}
    }
    if marked {
        slot.edits = slot.edits.wrapping_add(1);
    }
}

/// What a search reads: the current world in front of the cache, for one agent once the
/// command chose it.
pub(crate) struct Source<'a> {
    /// The current world.
    pub world: &'a World,
    /// Its height field, `None` without terrain.
    pub heights: Option<&'a HeightField>,
    /// The spatial index of the current world.
    pub index: &'a SpatialIndex,
    /// The cache.
    pub slot: &'a mut NavSlot,
    /// The agent, once the command chose it.
    pub key: Option<AgentKey>,
    /// The host's clock.
    pub clock: Option<Clock>,
    /// When the command started, on that clock.
    pub started: f64,
    /// How many tiles this command built.
    pub built: usize,
    /// Solids kept out of every tile besides the world's own, for a search against what held
    /// a character back (`held`): the footprints of the blockers of the plan in hand. The
    /// tiles that meet them are built once per command, not cached.
    pub extra: Vec<Solid>,
    /// The tiles built with [`Source::extra`] kept out, this command: by tile. Starts empty.
    pub rebuilt: BTreeMap<[i64; 2], TileMesh>,
}

/// How far beyond a tile its entities are looked for: the padding of the raster for the
/// largest agent, and a voxel.
fn reach_m(tile_m: f64, key: AgentKey) -> f64 {
    let pad = key.erode_need.saturating_div(2).saturating_add(2).max(4) as f64;
    tile_m / 2.0 + pad * VOXEL_M + VOXEL_M
}

/// How far around a solid kept out of the tiles ([`Source::extra`]) a tile is rebuilt with
/// it kept out: the agent stands a clearance from what it keeps out.
fn extra_grow_m(key: AgentKey) -> f64 {
    let pad = key.erode_need.saturating_div(2).saturating_add(2).max(4) as f64;
    (pad + 1.0) * VOXEL_M
}

/// Whether the tile `tile` (a square of `tile_m` metres at its least corner) meets the square
/// of `solid` grown by `grow` metres.
fn tile_meets_solid(tile: [i64; 2], tile_m: f64, solid: &Solid, grow: f64) -> bool {
    let (lo, hi) = solid_bounds(solid);
    let (x0, z0) = (tile[0] as f64 * tile_m, tile[1] as f64 * tile_m);
    hi[0] >= x0 - grow
        && lo[0] <= x0 + tile_m + grow
        && hi[1] >= z0 - grow
        && lo[1] <= z0 + tile_m + grow
}

impl Source<'_> {
    /// The lists a tile's build reads (the water is refreshed with them): the links whose two
    /// points may lie in the tile, and the doors whose panel lies near it.
    fn refresh_lists(&mut self, tile: [i64; 2]) {
        if self.slot.water_stale {
            self.slot.water = water_boxes(&water_areas(self.world));
            self.slot.water_stale = false;
        }
        if self.slot.links_stale {
            self.slot.link_ids = self
                .world
                .entities()
                .filter(|e| e.nav_link().is_some())
                .map(|e| e.id)
                .collect();
            self.slot.links_stale = false;
        }
        // The links whose two points may lie in the tile: those meeting its square, grown
        // by a voxel. A link's start in the tile places it; its end is looked up on the way.
        let tile_m = self.slot.cache.tile_m();
        let (x0, z0) = (tile[0] as f64 * tile_m, tile[1] as f64 * tile_m);
        let grow = VOXEL_M;
        self.slot.tile_links = self
            .slot
            .link_ids
            .iter()
            .copied()
            .filter(|&id| {
                let Some(entity) = self.world.entity(id) else {
                    return false;
                };
                entity
                    .nav_link()
                    .and_then(|link| link.placed(entity))
                    .is_some_and(|placed| {
                        for at in [placed.from, placed.to] {
                            let (x, z) = (at[0], at[2]);
                            if x >= x0 - grow
                                && x <= x0 + tile_m + grow
                                && z >= z0 - grow
                                && z <= z0 + tile_m + grow
                            {
                                return true;
                            }
                        }
                        false
                    })
            })
            .collect();
        if self.slot.doors_stale {
            self.slot.door_ids = self
                .world
                .entities()
                .filter(|e| e.door().is_some())
                .map(|e| e.id)
                .collect();
            self.slot.doors_stale = false;
        }
        // The doors whose panel lies in the tile, grown by the furthest side point.
        let reach = grow + DOOR_SIDE_REACH_M;
        self.slot.tile_doors = self
            .slot
            .door_ids
            .iter()
            .copied()
            .filter(|&id| {
                self.world.entity(id).is_some_and(|e| {
                    let (x, z) = (e.position[0], e.position[2]);
                    x >= x0 - reach
                        && x <= x0 + tile_m + reach
                        && z >= z0 - reach
                        && z <= z0 + tile_m + reach
                })
            })
            .collect();
    }

    /// The tile `tile` built now with [`Source::extra`] kept out besides the world's solids;
    /// `None` when it cannot be.
    fn build_with_extra(&self, tile: [i64; 2]) -> Option<TileMesh> {
        let key = self.key?;
        let tile_m = self.slot.cache.tile_m();
        let n = self.slot.cache.tile_voxels();
        let centre = [
            (tile[0] as f64 + 0.5) * tile_m,
            (tile[1] as f64 + 0.5) * tile_m,
        ];
        let reach = reach_m(tile_m, key);
        let candidates = self.index.near(centre, reach);
        let started = self.clock.map_or(0.0, |c| c());
        let mut mesh = TileMesh::build_without(
            &TileInput {
                tile,
                n,
                key,
                world: self.world,
                heights: self.heights,
                candidates: &candidates,
                water: &self.slot.water,
                links: &self.slot.tile_links,
                doors: &self.slot.tile_doors,
            },
            &self.extra,
        )
        .ok()?;
        mesh.micros = self
            .clock
            .map_or(0, |c| ((c() - started) * 1000.0).round().max(0.0) as u64);
        Some(mesh)
    }

    /// The tile of the cache for the agent, or the one built with [`Source::extra`] kept out.
    fn mesh_at(&self, tile: [i64; 2]) -> Option<&TileMesh> {
        let key = self.key?;
        self.rebuilt
            .get(&tile)
            .or_else(|| self.slot.cache.get(tile, key))
    }
}

impl Tiles for Source<'_> {
    fn tile_m(&self) -> f64 {
        self.slot.cache.tile_m()
    }

    fn tile(&mut self, tile: [i64; 2]) -> Option<&TileMesh> {
        let key = self.key?;
        self.refresh_lists(tile);
        if !self.extra.is_empty()
            && self.extra.iter().any(|solid| {
                tile_meets_solid(tile, self.slot.cache.tile_m(), solid, extra_grow_m(key))
            })
        {
            if !self.rebuilt.contains_key(&tile) {
                let mesh = self.build_with_extra(tile)?;
                self.rebuilt.insert(tile, mesh);
                self.built += 1;
            }
            return self.rebuilt.get(&tile);
        }
        let n = self.slot.cache.tile_voxels();
        let was = self.slot.cache.is_current(tile, key);
        let (world, heights, index, clock) = (self.world, self.heights, self.index, self.clock);
        let tile_m = self.slot.cache.tile_m();
        let (water, links, doors) = (
            &self.slot.water,
            &self.slot.tile_links,
            &self.slot.tile_doors,
        );
        let started = clock.map_or(0.0, |c| c());
        let mesh = self.slot.cache.tile_or_build(tile, key, || {
            let centre = [
                (tile[0] as f64 + 0.5) * tile_m,
                (tile[1] as f64 + 0.5) * tile_m,
            ];
            let reach = reach_m(tile_m, key);
            let candidates = index.near(centre, reach);
            let mut mesh = TileMesh::build(&TileInput {
                tile,
                n,
                key,
                world,
                heights,
                candidates: &candidates,
                water,
                links,
                doors,
            })
            .ok()?;
            mesh.micros = clock.map_or(0, |c| ((c() - started) * 1000.0).round().max(0.0) as u64);
            Some(mesh)
        })?;
        if !was {
            self.built += 1;
        }
        Some(mesh)
    }

    fn pair(&self, a: [i64; 2], b: [i64; 2]) -> Option<(&TileMesh, &TileMesh)> {
        Some((self.mesh_at(a)?, self.mesh_at(b)?))
    }
}
/// Whether a path may go through door `door` of `world`: when it is not locked, or when
/// `who` (a character the path is for; `None` for an agent without one) holds its key, as
/// [`gamecraft_world::check_move`] lets it open it at the door (`design/navigation.md`,
/// *Doors*).
pub(crate) fn opens(world: &World, who: Option<EntityId>, door: EntityId) -> bool {
    world
        .entity(door)
        .and_then(|e| e.door())
        .is_none_or(|d| !d.locked || d.key.is_some_and(|key| Some(world.holder_of(key)) == who))
}

/// The `agent` parameter as an agent.
fn agent(p: Params<'_>, world: &World) -> Result<Agent, CommandError> {
    let mut agent = Agent::new();
    match p.value("agent") {
        None => {}
        Some(Value::Object(fields)) => {
            for (field, v) in fields {
                // The kinds of link, a list, and the swim block: read below.
                if field == "can" || field == "swim" {
                    continue;
                }
                let number = v.as_f64().filter(|n| n.is_finite()).ok_or_else(|| {
                    bad(format!(
                        "`agent.{field}` must be a number in metres (degrees for \
                         max_slope_deg), got {}",
                        kind_of(v)
                    ))
                });
                match field.as_str() {
                    "radius_m" => agent.radius_m = number?,
                    "height_m" => agent.height_m = number?,
                    "max_climb_m" => agent.max_climb_m = number?,
                    "max_slope_deg" => agent.max_slope_deg = number?,
                    "max_depth_m" => agent.max_depth_m = number?,
                    "max_drop_m" => agent.max_drop_m = number?,
                    other => {
                        return Err(bad(format!(
                            "`agent` has no field `{other}`; the fields are radius_m, \
                             height_m, max_climb_m, max_slope_deg, max_depth_m, max_drop_m, \
                             can and swim"
                        )));
                    }
                }
            }
            // It swims from `true` or a block of numbers; `false` leaves the default: no.
            if let Some(v) = fields.get("swim")
                && !matches!(v, Value::Bool(false))
            {
                agent.swim = Some(swim_param(v)?);
            }
            if let Some(v) = fields.get("can") {
                let list = v.as_array().ok_or_else(|| {
                    bad(format!(
                        "`agent.can` must be a list of kinds ([\"drop\", \"ladder\", \
                         \"vault\"]), got {}",
                        kind_of(v)
                    ))
                })?;
                agent.can = Can::NONE;
                for (i, item) in list.iter().enumerate() {
                    let name = item.as_str().unwrap_or("");
                    let Some(kind) = LinkKind::parse(name) else {
                        return Err(bad(format!(
                            "`agent.can[{i}]` is {}; it must be one of \"drop\", \"ladder\", \
                             \"vault\"",
                            kind_of(item)
                        )));
                    };
                    agent.can = agent.can.with(kind, true);
                }
            }
        }
        Some(v @ (Value::Number(_) | Value::String(_))) => {
            let id = p
                .entity_named("agent", world)?
                .ok_or_else(|| bad(format!("`agent` must be an entity, got {}", kind_of(v))))?;
            let entity = world
                .entity(id)
                .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
            let character = entity.character().ok_or_else(|| {
                failed(format!(
                    "`agent` is entity {id}, which has no `character` component; give its \
                     radius_m, height_m and max_slope_deg in an object"
                ))
            })?;
            agent.radius_m = character.radius_m;
            agent.height_m = character.height_m;
            agent.max_slope_deg = character.max_slope_deg;
            if let Some(can) = &character.can {
                agent.can = can_kinds(can);
            }
            if let Some(drop) = character.max_drop_m {
                agent.max_drop_m = drop;
            }
            agent.swim = swim_of(character);
        }
        Some(other) => {
            return Err(bad(format!(
                "`agent` must be an object (radius_m, height_m, max_climb_m, max_slope_deg, \
                 max_depth_m, max_drop_m, can, swim) or the id or name of a character, got {}",
                kind_of(other)
            )));
        }
    }
    agent.key().map_err(|e| {
        bad(match e {
            gamecraft_nav::NavError::BadAgent(why) => why,
            other => other.to_string(),
        })
    })?;
    Ok(agent)
}

/// The `agent.swim` parameter when it says the agent swims: `true` (the engine's numbers) or
/// `{float_depth_m?, cost?}`. Anything else is an error that names the parameter; the ranges
/// are checked with the agent ([`Agent::validate`]).
fn swim_param(v: &Value) -> Result<Swim, CommandError> {
    let mut swim = Swim::default();
    match v {
        Value::Bool(true) => Ok(swim),
        Value::Object(fields) => {
            for (field, value) in fields {
                let number = value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| {
                    bad(format!(
                        "`agent.swim.{field}` must be a number, got {}",
                        kind_of(value)
                    ))
                })?;
                match field.as_str() {
                    "float_depth_m" => swim.float_depth_m = number,
                    "cost" => swim.cost = number,
                    other => {
                        return Err(bad(format!(
                            "`agent.swim` has no field `{other}`; the fields are float_depth_m \
                             (0.1 to 5 metres, under the agent's height) and cost (1 to 100)"
                        )));
                    }
                }
            }
            Ok(swim)
        }
        other => Err(bad(format!(
            "`agent.swim` must be true, false or {{float_depth_m, cost}}, got {}",
            kind_of(other)
        ))),
    }
}

/// The agent as the answers print it.
fn agent_json(agent: Agent) -> Value {
    json!({
        "radius_m": agent.radius_m,
        "height_m": agent.height_m,
        "max_climb_m": agent.max_climb_m,
        "max_slope_deg": agent.max_slope_deg,
        "max_depth_m": agent.max_depth_m,
        "max_drop_m": agent.max_drop_m,
        "can": agent.can.kinds().map(|k| k.name()).collect::<Vec<_>>(),
        "swim": agent.swim.map(|swim| json!({
            "float_depth_m": swim.float_depth_m,
            "cost": swim.cost,
        })).unwrap_or(Value::Null),
    })
}

/// A point of the ground plane with its height, as the answers print it.
fn point_json(p: &gamecraft_nav::tile::Point) -> Value {
    let [x, y, z] = p.metres();
    json!([mm(x), mm(y), mm(z)])
}

/// A link of a tile as the answers print it: its kind, both its points, the entity that
/// declares it and where each end is on the mesh (`null` for an end that is not).
fn link_json(
    link: &gamecraft_nav::tile::OffLink,
    mesh: &TileMesh,
    landing: Option<([i64; 2], u32)>,
    can_cross: bool,
) -> Value {
    json!({
        "kind": link.kind.name(),
        "from": point_json(&link.p),
        "to": point_json(&link.q),
        "entity": link.entity.map(|id| id.0),
        "can_cross": can_cross,
        "tile": mesh.tile,
        "polygon": link.from,
        "to_tile": landing.map(|(t, _)| t),
        "to_polygon": landing.map(|(_, r)| r),
    })
}

/// A `from` or `to` parameter: `[x, z]`, `[x, y, z]` or an entity.
fn place(
    p: Params<'_>,
    name: &str,
    world: &World,
    heights: Option<&HeightField>,
) -> Result<Place, CommandError> {
    let point = |v: &Value| -> Option<(f64, f64, Option<f64>)> {
        let a = v.as_array()?;
        let n = |v: &Value| v.as_f64().filter(|x| x.is_finite() && x.abs() <= 1.0e6);
        match a.as_slice() {
            [x, z] => Some((n(x)?, n(z)?, None)),
            [x, y, z] => Some((n(x)?, n(z)?, Some(n(y)?))),
            _ => None,
        }
    };
    let (x, z, y) = match p.value(name) {
        Some(v @ Value::Array(_)) => point(v).ok_or_else(|| {
            bad(format!(
                "`{name}` must be [x, z] or [x, y, z] in metres within ±1000000, got {}",
                kind_of(v)
            ))
        })?,
        Some(v @ (Value::Number(_) | Value::String(_))) => {
            let id = p
                .entity_named(name, world)?
                .ok_or_else(|| bad(format!("`{name}` must be an entity, got {}", kind_of(v))))?;
            let entity = world
                .entity(id)
                .ok_or_else(|| failed(format!("no entity has the id {id}")))?;
            let [x, y, z] = entity.position;
            (x, z, Some(y))
        }
        Some(other) => {
            return Err(bad(format!(
                "`{name}` must be [x, z], [x, y, z] or an entity (its id or name), got {}",
                kind_of(other)
            )));
        }
        None => {
            return Err(bad(format!(
                "missing `{name}` ([x, z], [x, y, z] or an entity)"
            )));
        }
    };
    let (Some(fx), Some(fz)) = (to_fixed(x), to_fixed(z)) else {
        return Err(bad(format!(
            "`{name}` is [{x}, {z}]; a place is within ±1000000 m of the origin"
        )));
    };
    // Without a height, the ground's is preferred: the street under a bridge.
    let near_h = match y {
        Some(y) => quantise_mm(y),
        None => heights
            .and_then(|f| f.height_at(x, z))
            .and_then(quantise_mm),
    };
    Ok(Place {
        x: fx,
        z: fz,
        near_h,
    })
}

/// The cells a `nav.build` names and the side of a cell.
type Cells = (Vec<[i64; 2]>, f64);

/// The `cells` and `cell_size_m` parameters: the cells, each `[cx, cz]`, and their side.
fn cells(p: Params<'_>) -> Result<Option<Cells>, CommandError> {
    let size = match p.f64("cell_size_m")? {
        None => DEFAULT_CELL_M,
        Some(v) if (CELL_MIN_M..=CELL_MAX_M).contains(&v) => v,
        Some(v) => {
            return Err(bad(format!(
                "`cell_size_m` is {v}; it must be from {CELL_MIN_M} to {CELL_MAX_M} metres"
            )));
        }
    };
    let Some(v) = p.value("cells") else {
        return Ok(None);
    };
    let items = v.as_array().ok_or_else(|| {
        bad(format!(
            "`cells` must be [[cx, cz], ...], got {}",
            kind_of(v)
        ))
    })?;
    if items.is_empty() || items.len() > MAX_CELLS {
        return Err(bad(format!(
            "`cells` has {} cells; give 1 to {MAX_CELLS}, or leave it out for every tile over \
             the terrain",
            items.len()
        )));
    }
    let cell = |v: &Value| -> Option<[i64; 2]> {
        let a = v.as_array()?;
        match a.as_slice() {
            [cx, cz] => {
                let n = |v: &Value| {
                    v.as_i64()
                        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
                };
                Some([n(cx)?, n(cz)?])
            }
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let Some(c) = cell(item) else {
            return Err(bad(format!(
                "`cells[{i}]` must be [cx, cz] of whole numbers, got {}",
                kind_of(item)
            )));
        };
        out.push(c);
    }
    Ok(Some((out, size)))
}

/// The tiles that meet the cells `cells` of side `size`, sorted, each once.
fn tiles_of_cells(
    cells: &[[i64; 2]],
    size: f64,
    tile_m: f64,
) -> Result<Vec<[i64; 2]>, CommandError> {
    let mut tiles = BTreeSet::new();
    for &[cx, cz] in cells {
        let span = |c: i64| -> Option<(i64, i64)> {
            let from = (c as f64 * size / tile_m).floor();
            let to = ((c as f64 + 1.0) * size / tile_m).ceil() - 1.0;
            let from = i64::try_from(from as i128).ok()?;
            let to = i64::try_from(to as i128).ok()?;
            Some((from, to.max(from)))
        };
        let (Some((x0, x1)), Some((z0, z1))) = (span(cx), span(cz)) else {
            return Err(bad(format!(
                "`cells` names a cell beyond ±1000000 m: [{cx}, {cz}]"
            )));
        };
        for tx in x0..=x1 {
            for tz in z0..=z1 {
                tiles.insert([tx, tz]);
            }
        }
    }
    Ok(tiles.into_iter().collect())
}

/// Every tile that meets the terrain, sorted.
fn tiles_of_terrain(heights: Option<&HeightField>, tile_m: f64) -> Option<Vec<[i64; 2]>> {
    let f = heights?;
    let [x0, z0] = f.min();
    let [x1, z1] = f.max();
    if !(x1 > x0 && z1 > z0) {
        return None;
    }
    let at = |v: f64| i64::try_from((v / tile_m).floor() as i128).ok();
    let before = |v: f64| i64::try_from(((v / tile_m).ceil() - 1.0) as i128).ok();
    let (Some(a), Some(b), Some(c), Some(d)) = (at(x0), before(x1), at(z0), before(z1)) else {
        return None;
    };
    let mut out = Vec::new();
    for tx in a..=b {
        for tz in c..=d {
            out.push([tx, tz]);
        }
    }
    Some(out)
}

/// Rounds a number as the answers print it: millimetres.
fn mm(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn build(s: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let agent = agent(p, s.current_world())?;
    let key = agent.key().map_err(|e| bad(e.to_string()))?;
    // Left out, the tiles stay as wide as they are (32 m until then).
    let tile_m = match p.f64("tile_m")? {
        None => None,
        Some(v) if TILE_SIZES_M.contains(&v) => Some(v),
        Some(v) => {
            let list: Vec<String> = TILE_SIZES_M.iter().map(|m| m.to_string()).collect();
            return Err(bad(format!(
                "`tile_m` is {v}; it must be one of {}",
                list.join(", ")
            )));
        }
    };
    let cells = cells(p)?;
    s.with_nav(|src| {
        if let Some(tile_m) = tile_m {
            src.slot
                .cache
                .set_tile_m(tile_m)
                .map_err(|e| bad(e.to_string()))?;
        }
        let tile_m = src.slot.cache.tile_m();
        src.key = Some(key);
        let named = cells.is_some();
        let tiles = match &cells {
            Some((cells, size)) => {
                let mut tiles = tiles_of_cells(cells, *size, tile_m)?;
                tiles.dedup();
                tiles
            }
            None => tiles_of_terrain(src.heights, tile_m).ok_or_else(|| {
                failed(
                    "the world has no terrain to build tiles over; add one with terrain.set, \
                     or name `cells`",
                )
            })?,
        };
        if tiles.len() > MAX_BUILD_TILES {
            return Err(failed(format!(
                "that is {} tiles, more than the {MAX_BUILD_TILES} one nav.build builds; \
                 name fewer `cells`",
                tiles.len()
            )));
        }
        let mut polygons = 0usize;
        let mut kept = 0usize;
        for &tile in &tiles {
            if let Some(mesh) = src.tile(tile) {
                polygons += mesh.counts().0;
                kept += 1;
            }
        }
        let built = src.built;
        Ok(json!({
            "tile_m": tile_m,
            "agent": agent_json(agent),
            "tiles": kept,
            "built": built,
            "kept": kept.saturating_sub(built),
            "cells": named.then_some(tiles.len()),
            "polygons": polygons,
            "ms": Session::elapsed_ms(src.clock, src.started),
        }))
    })
}

/// A place on the mesh as the answer prints it.
fn anchored(a: &Anchored) -> Value {
    let [x, y, z] = a.point.metres();
    json!({
        "position": [mm(x), mm(y), mm(z)],
        "snapped_m": mm(f64::from(a.snapped_um) / 1.0e6),
        "tile": a.node.tile,
        "polygon": a.node.rect,
    })
}

fn path(s: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = s.current_world();
    let agent = agent(p, world)?;
    let key = agent.key().map_err(|e| bad(e.to_string()))?;
    let snap_m = match p.f64("snap_m")? {
        None => DEFAULT_SNAP_M,
        Some(v) if v > 0.0 && v <= MAX_SNAP_M => v,
        Some(v) => {
            return Err(bad(format!(
                "`snap_m` is {v}; it must be above 0 and at most {MAX_SNAP_M}"
            )));
        }
    };
    let heights = s.current_heights();
    let from = place(p, "from", world, heights)?;
    let to = place(p, "to", world, heights)?;
    let debug = p.bool("debug")?.unwrap_or(false);
    s.with_nav(|src| {
        src.key = Some(key);
        let world = src.world;
        src.slot.ways = src.slot.ways.wrapping_add(1);
        let result =
            path::find_path_opening(src, key, from, to, snap_m, &|door| opens(world, None, door));
        let ms = Session::elapsed_ms(src.clock, src.started);
        let agent = agent_json(agent);
        Ok(match result {
            PathResult::Found(found) => {
                if debug {
                    draw_path(s, &found)?;
                }
                found_json(found, ms, agent)
            }
            PathResult::NotFound(miss) => not_found_json(miss, ms, agent),
        })
    })
}

fn draw_path(session: &Session, found: &Found) -> Result<(), CommandError> {
    use crate::debug_cmds::{MAX_POINTS, add_query_shapes};
    use gamecraft_world::debug_draw::Geometry;

    // Consecutive polylines share their end point.
    let segments = found
        .points
        .windows(2)
        .step_by(MAX_POINTS - 1)
        .enumerate()
        .map(|(index, _)| {
            let start = index * (MAX_POINTS - 1);
            let points = found
                .points
                .iter()
                .skip(start)
                .take(MAX_POINTS)
                .map(|p| p.metres())
                .collect();
            Geometry::Polyline { points }
        });
    let single = found
        .points
        .first()
        .filter(|_| found.points.len() == 1)
        .map(|p| Geometry::Sphere {
            center: p.metres(),
            radius: 0.12,
        });
    add_query_shapes(
        session,
        "nav.path",
        [0.0, 1.0, 0.2, 1.0],
        segments.chain(single),
    )
}

fn found_json(found: Found, ms: Option<f64>, agent: Value) -> Value {
    let points: Vec<Value> = found
        .points
        .iter()
        .map(|p| {
            let [x, y, z] = p.metres();
            json!([mm(x), mm(y), mm(z)])
        })
        .collect();
    let links: Vec<Value> = found
        .links
        .iter()
        .map(|l| {
            json!({
                "kind": l.kind.name(),
                "at": l.at,
                "from": point_json(&l.from),
                "to": point_json(&l.to),
                "entity": l.entity.map(|id| id.0),
            })
        })
        .collect();
    json!({
        "ok": true,
        "agent": agent,
        "points": points,
        "length_m": mm(found.length_m),
        "swim_m": mm(found.swim_m),
        "links": links,
        "corners": found.points.len(),
        "from": anchored(&found.from),
        "to": anchored(&found.to),
        "polygons": found.polygons,
        "tiles": found.tiles,
        "expanded": found.expanded,
        "tiles_asked": found.tiles_asked,
        "ms": ms,
    })
}

fn not_found_json(miss: NotFound, ms: Option<f64>, agent: Value) -> Value {
    let nearest = miss
        .nearest
        .as_ref()
        .map(|n| {
            let [x, y, z] = n.point.metres();
            json!([mm(x), mm(y), mm(z)])
        })
        .unwrap_or(Value::Null);
    json!({
        "ok": false,
        "agent": agent,
        "reason": miss.reason,
        "nearest": nearest,
        "nearest_m": miss.nearest_m.map(|m| json!(mm(m))).unwrap_or(Value::Null),
        "expanded": miss.expanded,
        "tiles": miss.tiles,
        "ms": ms,
    })
}

fn info(s: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let agent = agent(p, s.current_world())?;
    let key = agent.key().map_err(|e| bad(e.to_string()))?;
    s.with_nav(|src| {
        src.key = Some(key);
        let cache = &src.slot.cache;
        let mut polygons = 0usize;
        let mut cells = 0u32;
        let mut micros = 0u64;
        let mut dirty = 0usize;
        let mut links = [0usize; 4];
        let mut rejected = 0usize;
        let mut list = Vec::new();
        // `door` is counted when there are door links: a world without counts as it did.
        let kinds = |counts: [usize; 4]| {
            let mut out = json!({"drop": counts[0], "ladder": counts[1], "vault": counts[2]});
            if let Some(doors @ 1..) = counts.get(3).copied()
                && let Some(fields) = out.as_object_mut()
            {
                fields.insert("door".to_owned(), json!(doors));
            }
            out
        };
        for (tile, meshes) in cache.tiles().take(MAX_LISTED_TILES) {
            let Some(mesh) = meshes.get(&key) else {
                continue;
            };
            let current = cache.is_current(tile, key);
            if !current {
                dirty += 1;
            }
            polygons += mesh.counts().0;
            cells = cells.saturating_add(mesh.cells);
            micros = micros.saturating_add(mesh.micros);
            let counts = mesh.link_counts();
            for (sum, count) in links.iter_mut().zip(counts) {
                *sum = sum.saturating_add(count);
            }
            rejected = rejected.saturating_add(mesh.rejected.len());
            list.push(json!({
                "tile": tile,
                "dirty": !current,
                "polygons": mesh.counts().0,
                "cells": mesh.cells,
                "regions": mesh.regions,
                "links": kinds(counts),
                "ms": (mesh.micros > 0).then(|| (mesh.micros as f64 / 10.0).round() / 100.0),
                "hash": hash_text(mesh.hash()),
            }));
        }
        Ok(json!({
            "tile_m": cache.tile_m(),
            "agent": agent_json(agent),
            "tiles": cache.tiles_of(key),
            "dirty": dirty,
            "polygons": polygons,
            "vertices": polygons * 4,
            "cells": cells,
            "links": kinds(links),
            "rejected": rejected,
            "built_ms": (micros > 0).then(|| (micros as f64 / 10.0).round() / 100.0),
            "built_tiles": cache.builds(),
            "ways": src.slot.ways,
            "list": list,
        }))
    })
}

fn links(s: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = s.current_world();
    let agent = agent(p, world)?;
    let key = agent.key().map_err(|e| bad(e.to_string()))?;
    let near = p.point2("near")?.unwrap_or([0.0, 0.0]);
    let radius = match p.f64("radius_m")? {
        None => DEFAULT_RADIUS_M,
        Some(v) if v.is_finite() && v > 0.0 && v <= MAX_LISTED_LINKS as f64 => v,
        Some(v) => {
            return Err(bad(format!(
                "`radius_m` is {v}; it must be a number of metres above 0 and at most {}",
                MAX_LISTED_LINKS
            )));
        }
    };
    s.with_nav(|src| {
        src.key = Some(key);
        let tile_m = src.slot.cache.tile_m();
        let tile_of = |x: f64, z: f64| -> Option<[i64; 2]> {
            let at = |v: f64| i64::try_from((v / tile_m).floor() as i128).ok();
            if !x.is_finite() || !z.is_finite() {
                return None;
            }
            Some([at(x)?, at(z)?])
        };
        let (Some(first), Some(last)) = (
            tile_of(near[0] - radius, near[1] - radius),
            tile_of(near[0] + radius, near[1] + radius),
        ) else {
            return Err(bad(format!(
                "`near` is [{}, {}] and `radius_m` {radius}: a place is within ±1000000 m of \
                 the origin",
                near[0], near[1]
            )));
        };
        let count = (last[0] as i128 - first[0] as i128 + 1) * (last[1] as i128 - first[1] as i128 + 1);
        if count > MAX_BUILD_TILES as i128 {
            return Err(bad(format!(
                "`radius_m` is {radius}: that is {count} tiles, more than the {MAX_BUILD_TILES} one \
                 command builds; give a smaller radius_m"
            )));
        }
        // The tiles of the square around `near`, built as needed.
        let mut kept: Vec<TileMesh> = Vec::new();
        for tx in first[0]..=last[0] {
            for tz in first[1]..=last[1] {
                if let Some(mesh) = src.tile([tx, tz]) {
                    kept.push(mesh.clone());
                }
            }
        }
        let snap = (gamecraft_nav::tile::LINK_SNAP_M / VOXEL_M * gamecraft_nav::FIXED as f64).round() as i64;
        let landing_mm = (gamecraft_nav::tile::LINK_LANDING_M * 1000.0).round() as i64;
        let mut out: Vec<Value> = Vec::new();
        let mut rejected: Vec<Value> = Vec::new();
        for mesh in &kept {
            for link in &mesh.offmesh {
                if out.len() >= MAX_LISTED_LINKS {
                    break;
                }
                // A link is listed once: by the tile of its start, which is this one. Whether
                // the agent can take it is said with it.
                let landing = match link.to {
                    Some(rect) => Some((mesh.tile, rect)),
                    None => path::tile_of_fixed(tile_m, link.q.x, link.q.z).and_then(|tile| {
                        let there = src.tile(tile)?;
                        let (rect, point) = there.snap_point(link.q.x, link.q.z, link.q.h, snap)?;
                        ((i64::from(point.h) - i64::from(link.q.h)).abs() <= landing_mm)
                            .then_some((tile, rect))
                    }),
                };
                // A door is crossed when it is not locked, whatever the agent `can`. An
                // agent of the `path` command holds no key: a locked door is not crossed.
                let can_cross = match (link.kind, link.entity) {
                    (LinkKind::Door, Some(door)) => opens(world, None, door),
                    _ => key.can().has(link.kind),
                };
                out.push(link_json(link, mesh, landing, can_cross));
            }
            for rejected_link in &mesh.rejected {
                rejected.push(json!({
                    "entity": rejected_link.entity.0,
                    "name": src.world.entity(rejected_link.entity).map_or(String::new(), |e| e.name.clone()),
                    "tile": mesh.tile,
                    "reason": rejected_link.reason,
                }));
            }
        }
        let built = src.built;
        Ok(json!({
            "agent": agent_json(agent),
            "links": out,
            "rejected": rejected,
            "tiles": kept.len(),
            "built": built,
            "ms": Session::elapsed_ms(src.clock, src.started),
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn params(v: Value) -> Params<'static> {
        // The value is leaked for the test: a handful of small objects.
        let map = v.as_object().cloned().unwrap_or_default();
        let map: &'static Map<String, Value> = Box::leak(Box::new(map));
        Params::new(Some(map))
    }

    #[test]
    fn cells_map_to_tiles_that_nest_in_them() {
        // A cell of 512 m holds 16 by 16 tiles of 32 m.
        let tiles = tiles_of_cells(&[[0, 0], [1, 0]], 512.0, 32.0).unwrap();
        assert_eq!(tiles.len(), 512, "{tiles:?}");
        assert_eq!(tiles.first(), Some(&[0, 0]));
        assert_eq!(tiles.last(), Some(&[31, 15]));
        // A cell that is no multiple of the tile: the tiles that meet it.
        let tiles = tiles_of_cells(&[[-1, 0]], 100.0, 32.0).unwrap();
        assert_eq!(tiles.first(), Some(&[-4, 0]));
        assert_eq!(tiles.last(), Some(&[-1, 3]));
        assert_eq!(tiles.len(), 16);
        assert!(tiles_of_cells(&[[i64::MAX, 0]], 512.0, 32.0).is_err());
    }

    #[test]
    fn an_agent_is_read_from_an_object_or_a_character() {
        let mut world = World::new("w", 1);
        world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Scout".into(),
                components: vec![gamecraft_world::Component::Character(
                    gamecraft_world::Character {
                        radius_m: 0.5,
                        ..gamecraft_world::Character::default()
                    },
                )],
                ..gamecraft_world::EntityDraft::default()
            })
            .unwrap();
        assert_eq!(agent(params(json!({})), &world).unwrap(), Agent::new());
        let wide = agent(
            params(json!({"agent": {"radius_m": 0.6, "max_slope_deg": 50}})),
            &world,
        )
        .unwrap();
        assert_eq!(
            (wide.radius_m, wide.max_slope_deg, wide.height_m),
            (0.6, 50.0, 1.8)
        );
        let scout = agent(params(json!({"agent": "scout"})), &world).unwrap();
        assert_eq!((scout.radius_m, scout.height_m), (0.5, 1.8));
        let err = agent(params(json!({"agent": {"radius_m": 0}})), &world).unwrap_err();
        assert!(err.message().contains("radius_m"), "{err}");
        let err = agent(params(json!({"agent": {"widht_m": 1}})), &world).unwrap_err();
        assert!(err.message().contains("widht_m"), "{err}");
        let err = agent(params(json!({"agent": "Nobody"})), &world).unwrap_err();
        assert!(err.message().contains("Nobody"), "{err}");
        let err = agent(params(json!({"agent": [1]})), &world).unwrap_err();
        assert!(err.message().contains("object"), "{err}");
    }

    #[test]
    fn places_are_points_or_entities() {
        let mut world = World::new("w", 1);
        let id = world
            .add_entity(gamecraft_world::EntityDraft {
                position: [3.0, 1.0, -4.0],
                ..gamecraft_world::EntityDraft::default()
            })
            .unwrap();
        let two = place(params(json!({"at": [1.5, -2.5]})), "at", &world, None).unwrap();
        assert_eq!((two.x, two.z, two.near_h), (6144, -10240, None));
        let three = place(params(json!({"at": [1.5, 2.0, -2.5]})), "at", &world, None).unwrap();
        assert_eq!(three.near_h, Some(2000));
        let entity = place(params(json!({"at": id.0})), "at", &world, None).unwrap();
        assert_eq!(
            (entity.x, entity.z, entity.near_h),
            (12288, -16384, Some(1000))
        );
        assert!(place(params(json!({})), "at", &world, None).is_err());
        assert!(place(params(json!({"at": [1.0]})), "at", &world, None).is_err());
        assert!(place(params(json!({"at": [1e7, 0.0]})), "at", &world, None).is_err());
        assert!(place(params(json!({"at": "Nobody"})), "at", &world, None).is_err());
        assert!(place(params(json!({"at": true})), "at", &world, None).is_err());
    }
}
