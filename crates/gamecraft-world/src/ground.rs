//! The ground of a world: its terrain's height field with the roads that flatten it applied
//! ([`crate::flatten`]).
//!
//! [`Terrain::build`] gives the terrain's own field. A world's ground is that field, then every
//! road with `flatten` applied in a fixed order ([`World::build_ground`]). Everything that
//! walks, draws or casts rays over the ground is handed this one field, so the simulation, the
//! queries, the draped road surfaces and the renderer all agree with each other.
//!
//! **Rebuilding in place.** A [`Ground`] keeps the terrain's own field beside the ground
//! whenever a road flattens it (one field more, and only then). [`World::rebuild_ground`]
//! computes again only what a change touches: the tiles the terrain's own change touches, and
//! the zones of the roads that went and of the roads that came. A road's profile reads the
//! natural ground at its centre line's stations wherever they are, so no road makes another
//! one's zone dirty, and the result is the bits of a whole build ([`crate::flatten`]). A
//! project's tile cache keeps the terrain's own tiles ([`crate::tiles`]); a host makes the
//! ground of a field loaded from it with [`Ground::over`]. What else is derived from the ground
//! and kept up to date in place, as the navigation mesh is, asks the same zones of the world
//! ([`World::flattening_zones_changed`], [`World::flattening_zones_over`]).

use crate::flatten::{FlattenStats, Flattener, Plan};
use crate::limits::ROAD_FLATTEN_WORK_MAX;
use crate::sculpt::{Grid, eval_weights};
use crate::terrain::HeightField;
use crate::tiles::{tile_rect, tiles_of};
use crate::{Entity, EntityId, Terrain, World, WorldError};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The ground of a world: the height field everything stands on, and when roads flatten it
/// the terrain's own field they level ([`World::build_ground`]). The fields are shared between
/// the copies a session and a simulation keep of them.
#[derive(Clone, Debug)]
pub struct Ground {
    /// The ground: the terrain's field with every flattening road applied.
    pub field: Arc<HeightField>,
    /// The terrain's own field, kept only while roads flatten the ground (`None` otherwise:
    /// `field` is the terrain's own then).
    pub natural: Option<Arc<HeightField>>,
    /// What levelling the ground took and did in this build (AGENTS.md rule 18); all zero when
    /// no road flattens.
    pub levelled: FlattenStats,
    /// The tiles `[x, z]` whose heights or weights were computed again to make this ground;
    /// every tile of a whole build.
    pub tiles: Vec<[usize; 2]>,
    /// How many tiles the terrain has.
    pub tiles_total: usize,
}

impl Ground {
    /// The ground of `natural`, the terrain's own field (as [`Terrain::build`] or a tile cache
    /// gives it): the field itself, levelled under the world's roads. An error without a
    /// terrain or for a field of another grid.
    pub fn over(world: &World, natural: HeightField) -> Result<Ground, WorldError> {
        let Some(terrain) = &world.terrain else {
            return Err(WorldError::Invalid {
                entity: None,
                field: "terrain".into(),
                value: "none".into(),
                expected: "a terrain, whose own height field this is; the world has none".into(),
            });
        };
        let grid = terrain.grid()?;
        check_grid(&natural, &grid)?;
        let flatteners = world.flatteners();
        let tiles = all_tiles(&grid);
        let tiles_total = tile_total(&grid);
        if flatteners.is_empty() {
            return Ok(Ground {
                field: Arc::new(natural),
                natural: None,
                levelled: FlattenStats::default(),
                tiles,
                tiles_total,
            });
        }
        let mut field = natural.clone();
        let (_, levelled) = level(terrain, &grid, &flatteners, &natural, &mut field, None)?;
        Ok(Ground {
            field: Arc::new(field),
            natural: Some(Arc::new(natural)),
            levelled,
            tiles,
            tiles_total,
        })
    }

    /// A ground shared from its fields, as a simulation keeps them: it does not say which
    /// tiles were last computed ([`Ground::tiles`] is empty) nor what the last levelling did.
    pub fn shared(field: Arc<HeightField>, natural: Option<Arc<HeightField>>) -> Ground {
        Ground {
            field,
            natural,
            levelled: FlattenStats::default(),
            tiles: Vec::new(),
            tiles_total: 0,
        }
    }
}

impl World {
    /// Every road of the world that flattens the ground, in the order they are applied: from
    /// the lower tier to the higher, in id order on a tie. Entities are in id order, so the
    /// list of a world that did not change is the same each time.
    pub fn flatteners(&self) -> Vec<Flattener> {
        let mut out: Vec<Flattener> = self.entities().filter_map(Entity::flattener).collect();
        out.sort_by_key(Flattener::tier);
        out
    }

    /// Whether any road of the world flattens the ground; stops at the first.
    pub fn has_flatteners(&self) -> bool {
        self.entities()
            .any(|e| e.road().is_some_and(|r| r.flatten.is_some()))
    }

    /// Whether the ground of this world and of `other` follows from the same recipe: the same
    /// terrain and, for every entity that differs between them, the same flattening road (or
    /// none on both sides). When that is so a ground built for one is the ground of the other.
    /// Work in proportion to what changed; every entity is looked at only when neither side
    /// can list the differences ([`World::changes_since`], which lists an entity that was
    /// removed too; a side that cannot is helped by the other).
    pub fn same_ground(&self, other: &World) -> bool {
        if self.terrain != other.terrain {
            return false;
        }
        match self
            .changes_since(other)
            .or_else(|| other.changes_since(self))
        {
            Some(changes) => self.same_roads(other, &changes.touched()),
            None => self.flatteners() == other.flatteners(),
        }
    }

    /// Whether every entity of `touched` is the same flattening road ([`Entity::flattener`])
    /// in this world and in `other`, or no flattening road in both: what [`World::same_ground`]
    /// asks of the entities a change lists, whose terrain is known to be the same.
    pub fn same_roads(&self, other: &World, touched: &[EntityId]) -> bool {
        touched.iter().all(|&id| {
            self.entity(id).and_then(Entity::flattener)
                == other.entity(id).and_then(Entity::flattener)
        })
    }

    /// The zones of the ground that the entities `touched` of a change from `before` to this
    /// world level differently: for each of them, in id order, that is a flattening road on
    /// one side and not the very same one on the other (what [`World::same_roads`] asks),
    /// the zone as it was and the zone as it is, as boxes `(min [x, z], max [x, z])` of the
    /// ground plane in metres ([`Flattener::zone`]). What [`World::rebuild_ground`]
    /// computes again for the roads that went, came or changed, for what else is derived
    /// from the ground and kept up to date in place, as the navigation mesh is: what it
    /// keeps under those zones is stale. Nothing for a world without flattening roads,
    /// however many entities changed; work in proportion to `touched`.
    pub fn flattening_zones_changed<'a>(
        &'a self,
        before: &'a World,
        touched: &'a [EntityId],
    ) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + 'a {
        touched
            .iter()
            .filter_map(|&id| {
                let was = before.entity(id).and_then(Entity::flattener);
                let is = self.entity(id).and_then(Entity::flattener);
                (was != is).then(|| was.into_iter().chain(is))
            })
            .flatten()
            .map(|f| f.zone())
    }

    /// The zones of the flattening roads whose ground a change of the terrain's own heights
    /// within `area` (`[x0, z0, x1, z1]`, as [`crate::TerrainEdit::bounds`] gives it) moves:
    /// of every road whose zone meets `area`, the whole zone, since a road's bed follows the
    /// ground along its whole length. What [`World::rebuild_ground`] computes again for a
    /// road that stayed where the terrain's change meets its zone. Walks the entities: ask it
    /// of a world known to have flattening roads ([`Ground::natural`] is set).
    pub fn flattening_zones_over(
        &self,
        area: [f64; 4],
    ) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
        let [x0, z0, x1, z1] = area;
        self.flatteners()
            .into_iter()
            .filter(move |f| {
                let ([ax0, az0], [ax1, az1]) = f.zone();
                ax0 <= x1 && x0 <= ax1 && az0 <= z1 && z0 <= az1
            })
            .map(|f| f.zone())
    }

    /// The ground of the world, built: its terrain's height field with every road that
    /// flattens it applied ([`Ground::over`]). `None` without a terrain. An error for a terrain
    /// that cannot be built, and for a road whose work is over [`ROAD_FLATTEN_WORK_MAX`] (which
    /// [`World::validate`] refuses first).
    pub fn build_ground(&self) -> Result<Option<Ground>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        Ok(Some(Ground::over(self, terrain.build()?)?))
    }

    /// [`Self::build_ground`] of `self`, from `before`, the ground of `previous`: only what
    /// changed is computed again (the tiles the terrain's change touches, and the zones of the
    /// roads that went and of the roads that came), bit for bit what the whole build gives. A
    /// world that had no terrain builds everything. `None` without a terrain. [`Ground::tiles`]
    /// names the tiles whose heights or weights were computed again.
    pub fn rebuild_ground(
        &self,
        previous: &World,
        before: &Ground,
    ) -> Result<Option<Ground>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let Some(old_terrain) = &previous.terrain else {
            return self.build_ground();
        };
        let roads = self.flatteners();
        let old_roads = previous.flatteners();
        // The terrain's own field, from the one it had (the ground itself when no road
        // flattened it before).
        let natural_before = before.natural.as_deref().unwrap_or(&before.field);
        let natural = terrain.rebuild(old_terrain, natural_before)?;
        let grid = terrain.grid()?;
        let now: BTreeMap<EntityId, &Flattener> = roads.iter().map(|f| (f.id(), f)).collect();
        let old: BTreeMap<EntityId, &Flattener> = old_roads.iter().map(|f| (f.id(), f)).collect();
        // Dirty: the tiles the terrain's change touches, and the zones as they were of the
        // roads that went or changed.
        let mut dirty: BTreeSet<[usize; 2]> = natural.tiles.iter().copied().collect();
        for f in old_roads
            .iter()
            .filter(|f| now.get(&f.id()).is_none_or(|n| *n != *f))
        {
            dirty.extend(f.zone_tiles(&grid));
        }
        if roads.is_empty() {
            // The terrain's own field is the ground (the zones of the roads that went with it).
            let tiles_total = natural.tiles_total;
            return Ok(Some(Ground {
                field: Arc::new(natural.field),
                natural: None,
                levelled: FlattenStats::default(),
                tiles: dirty.into_iter().collect(),
                tiles_total,
            }));
        }
        // Everything again: the whole build.
        if natural.tiles.len() >= natural.tiles_total {
            return Ok(Some(Ground::over(self, natural.field)?));
        }
        // The zones as they are now of the roads that came or changed; and the whole zone of
        // a road that stayed where the terrain's change meets it, since its profile follows
        // the ground along its whole length.
        for f in roads
            .iter()
            .filter(|f| old.get(&f.id()).is_none_or(|o| *o != *f))
        {
            dirty.extend(f.zone_tiles(&grid));
        }
        for f in roads
            .iter()
            .filter(|f| old.get(&f.id()).is_some_and(|o| *o == *f))
        {
            let zone = f.zone_tiles(&grid);
            if zone.iter().any(|t| natural.tiles.contains(t)) {
                dirty.extend(zone);
            }
        }
        // The ground before, with the terrain's own heights and weights on every dirty tile,
        // levelled there again.
        let mut field = (*before.field).clone();
        for &tile in &dirty {
            field.copy_tile(&natural.field, tile_rect(&grid, tile));
        }
        let (again, levelled) = level(
            terrain,
            &grid,
            &roads,
            &natural.field,
            &mut field,
            Some(&dirty),
        )?;
        let tiles_total = natural.tiles_total;
        dirty.extend(again);
        Ok(Some(Ground {
            field: Arc::new(field),
            natural: Some(Arc::new(natural.field)),
            levelled,
            tiles: dirty.into_iter().collect(),
            tiles_total,
        }))
    }
}

/// Levels the ground under `flatteners` (in their order): over every tile of their zones, or
/// only over those of `dirty`, reading the profiles from `natural` (the terrain's own field).
/// The layer weights are computed again over every tile whose heights a road set in this pass,
/// with the one ring of samples round it whose slopes read them. The tiles whose heights or
/// weights were set are given back, with what the levelling did.
fn level(
    terrain: &Terrain,
    grid: &Grid,
    flatteners: &[Flattener],
    natural: &HeightField,
    field: &mut HeightField,
    dirty: Option<&BTreeSet<[usize; 2]>>,
) -> Result<(BTreeSet<[usize; 2]>, FlattenStats), WorldError> {
    let plan = Plan::of(flatteners, natural, grid)?;
    let mut stats = FlattenStats::default();
    let mut touched: BTreeSet<[usize; 2]> = BTreeSet::new();
    for (f, profile) in plan.flatteners() {
        // The tiles of the zone this pass covers. Neighbouring tiles share a border sample and
        // levelling one twice is not levelling it once: a sample on the top or left border of
        // a tile belongs to the neighbour before it when that one is covered too.
        let active: Vec<[usize; 2]> = f
            .zone_tiles(grid)
            .into_iter()
            .filter(|t| dirty.as_ref().is_none_or(|d| d.contains(t)))
            .collect();
        for &tile in &active {
            let mut rect = tile_rect(grid, tile);
            let left = [tile[0].saturating_sub(1), tile[1]];
            if tile[0] > 0 && active.contains(&left) {
                rect.c0 += 1;
            }
            let up = [tile[0], tile[1].saturating_sub(1)];
            if tile[1] > 0 && active.contains(&up) {
                rect.r0 += 1;
            }
            f.apply(profile, field, rect, grid, &mut stats);
            touched.insert(tile);
        }
        if !active.is_empty() {
            stats.roads += 1;
        }
    }
    // A whole build gave the natural field its weights from its own heights, a partial one
    // copied them: a weight is computed again wherever a road set a height, and in the ring of
    // samples round it whose slopes read those heights.
    let mut again = touched.clone();
    if !terrain.layers.is_empty() {
        for &tile in &touched {
            let rect = tile_rect(grid, tile).grow(1, grid);
            let w = eval_weights(
                &terrain.layers,
                &terrain.paint_rules,
                &terrain.edits,
                grid,
                field.heights(),
                rect,
            );
            field.put_weights(rect, &w);
            tiles_of(grid, &rect, &mut again);
        }
    }
    Ok((again, stats))
}

/// Whether `field` is on `grid`.
fn check_grid(field: &HeightField, grid: &Grid) -> Result<(), WorldError> {
    if field.cols() == grid.cols && field.rows() == grid.rows && field.cell_m() == grid.cell {
        return Ok(());
    }
    Err(WorldError::Invalid {
        entity: None,
        field: "terrain".into(),
        value: format!(
            "a height field of {} x {} samples {} m apart",
            field.cols(),
            field.rows(),
            field.cell_m()
        ),
        expected: format!(
            "the terrain's own grid, {} x {} samples {} m apart",
            grid.cols, grid.rows, grid.cell
        ),
    })
}

/// Every tile of `grid`.
fn all_tiles(grid: &Grid) -> Vec<[usize; 2]> {
    crate::tiles::all_tiles(grid)
}

/// How many tiles `grid` has.
fn tile_total(grid: &Grid) -> usize {
    let [nx, nz] = crate::tiles::tile_count(grid);
    nx.saturating_mul(nz)
}

/// A flattening road may take at most [`ROAD_FLATTEN_WORK_MAX`] on the terrain's grid.
pub(crate) fn check_flatten_work(entity: &Entity, grid: &Grid) -> Result<(), WorldError> {
    let Some(f) = entity.flattener() else {
        return Ok(());
    };
    let work = f.work(grid);
    if work > ROAD_FLATTEN_WORK_MAX {
        return Err(f.too_big(work));
    }
    Ok(())
}

/// Whether the sample grid of `terrain` differs from the one `before` has (another size or
/// cell, or a terrain where there was none): then every flattening road's work is another.
pub(crate) fn grid_changed(terrain: Option<&Terrain>, before: Option<&World>) -> bool {
    let shape = |t: &Terrain| (t.size_m, t.cell_m);
    let now = terrain.map(shape);
    let then = before.and_then(|w| w.terrain.as_ref()).map(shape);
    now != then
}
