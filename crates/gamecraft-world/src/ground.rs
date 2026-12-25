//! The ground of a world: its terrain's height field with the roads that flatten it applied
//! ([`crate::flatten`]), then the beds of the rivers that cut into it ([`crate::bed`]).
//!
//! [`Terrain::build`] gives the terrain's own field. A world's ground is that field, then every
//! road with `flatten` applied in a fixed order, then every river with a `bed`, then the soil
//! layer over it ([`crate::soil`]: the ground a tool moved, [`Ground::firm`] being the ground
//! before it)
//! ([`World::build_ground`]). Everything that walks, draws or casts rays over the ground is
//! handed this one field, so the simulation, the queries, the draped road surfaces, the
//! navigation mesh and the renderer all agree with each other.
//!
//! **Rebuilding in place.** A [`Ground`] keeps the terrain's own field beside the ground
//! whenever a road flattens it or a river cuts its bed (one field more, and only then).
//! [`World::rebuild_ground`] computes again only what a change touches: the tiles the
//! terrain's own change touches, and the zones of the roads that went and of the roads that
//! came, and of the rivers that went and came. A road's profile reads the natural ground at
//! its centre line's stations wherever they are, so no road makes another one's zone dirty,
//! and a river's cut reads each sample's own height only; the result is the bits of a whole
//! build ([`crate::flatten`], [`crate::bed`]). A
//! project's tile cache keeps the terrain's own tiles ([`crate::tiles`]); a host makes the
//! ground of a field loaded from it with [`Ground::over`]. What else is derived from the ground
//! and kept up to date in place, as the navigation mesh is, asks the same zones of the world
//! ([`World::flattening_zones_changed`], [`World::flattening_zones_over`]).

use crate::bed::{Cutter, cut};
use crate::flatten::{FlattenStats, Flattener, Plan, smoothstep};
use crate::junction::RoadJunction;
use crate::limits::ROAD_FLATTEN_WORK_MAX;
use crate::sculpt::{Grid, Rect, eval_shares};
use crate::terrain::HeightField;
use crate::tiles::{tile_rect, tiles_of};
use crate::{Entity, EntityId, Terrain, World, WorldError};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The ground of a world: the height field everything stands on, and when roads flatten it or
/// rivers cut their beds into it, the terrain's own field they change
/// ([`World::build_ground`]). The fields are shared between the copies a session and a
/// simulation keep of them.
#[derive(Clone, Debug)]
pub struct Ground {
    /// The ground: the terrain's field with every flattening road and every river's bed
    /// applied.
    pub field: Arc<HeightField>,
    /// The terrain's own field, kept only while roads flatten the ground or rivers cut their
    /// beds into it (`None` otherwise: `field` is the terrain's own then).
    pub natural: Option<Arc<HeightField>>,
    /// The ground before the soil layer ([`crate::soil`]): the terrain's own field with every
    /// levelling road and every river's bed applied, kept only while the world has moved
    /// ground (`None` otherwise: `field` is that ground then, and nothing was moved).
    pub firm: Option<Arc<HeightField>>,
    /// What levelling the ground took and did in this build (AGENTS.md rule 18); all zero when
    /// no road flattens and no river cuts.
    pub levelled: FlattenStats,
    /// The tiles `[x, z]` whose heights or weights were computed again to make this ground;
    /// every tile of a whole build.
    pub tiles: Vec<[usize; 2]>,
    /// How many tiles the terrain has.
    pub tiles_total: usize,
}

impl Ground {
    /// The ground of `natural`, the terrain's own field (as [`Terrain::build`] or a tile cache
    /// gives it): the field itself, levelled under the world's roads, its rivers' beds cut into
    /// it and the soil layer applied over it. An error without a terrain or for a field of
    /// another grid.
    pub fn over(world: &World, natural: HeightField) -> Result<Ground, WorldError> {
        let mut ground = Self::shaped(world, natural)?;
        world.apply_soil(&mut ground, None)?;
        Ok(ground)
    }

    /// [`Self::over`] before the soil layer: the terrain's own field with the roads and the
    /// rivers applied, and no ground moved ([`Ground::firm`] is `None`).
    pub(crate) fn shaped(world: &World, natural: HeightField) -> Result<Ground, WorldError> {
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
        let cutters = world.cutters();
        let tiles = all_tiles(&grid);
        let tiles_total = tile_total(&grid);
        let ground = if flatteners.is_empty() && cutters.is_empty() {
            Ground {
                field: Arc::new(natural),
                natural: None,
                firm: None,
                levelled: FlattenStats::default(),
                tiles,
                tiles_total,
            }
        } else {
            let mut field = natural.clone();
            let (_, levelled) = level(
                terrain,
                &grid,
                &flatteners,
                &cutters,
                &natural,
                &mut field,
                None,
            )?;
            Ground {
                field: Arc::new(field),
                natural: Some(Arc::new(natural)),
                firm: None,
                levelled,
                tiles,
                tiles_total,
            }
        };
        Ok(ground)
    }

    /// A ground shared from its fields, as a simulation keeps them: it does not say which
    /// tiles were last computed ([`Ground::tiles`] is empty) nor what the last levelling did.
    pub fn shared(
        field: Arc<HeightField>,
        natural: Option<Arc<HeightField>>,
        firm: Option<Arc<HeightField>>,
    ) -> Ground {
        Ground {
            field,
            natural,
            firm,
            levelled: FlattenStats::default(),
            tiles: Vec::new(),
            tiles_total: 0,
        }
    }
}

impl World {
    /// Applies the soil layer to `ground`, whose field is the ground before the layer (the
    /// terrain's own with the roads and rivers applied) on every sample: the height of a moved
    /// sample is that ground plus its fill minus its cut, and it wears the layer of the soil
    /// that lies loose there, or of the soil that was cut out of it. The ground before the
    /// layer is kept as [`Ground::firm`] while the world has moved ground.
    ///
    /// `kept` is the final ground a rebuild started from: the tiles that were not computed
    /// again ([`Ground::tiles`]) keep it as it is, soil and all, and the others get the ground
    /// before the layer with the layer applied over it, as [`World::reground_soil`] does. A
    /// whole build (every tile, no `kept`, or a `kept` of another grid) applies the layer
    /// everywhere. Either way the field is bit for bit the whole build's
    /// (`docs/decisions.md`, 2026-12-22, *One ground*).
    pub(crate) fn apply_soil(
        &self,
        ground: &mut Ground,
        kept: Option<&HeightField>,
    ) -> Result<(), WorldError> {
        let Some(soil) = self.soil.as_ref().filter(|s| !s.is_empty()) else {
            ground.firm = None;
            return Ok(());
        };
        let Some(terrain) = &self.terrain else {
            ground.firm = None;
            return Ok(());
        };
        let grid = terrain.grid()?;
        let firm = ground.field.clone();
        let kept = kept.filter(|k| ground.tiles.len() < ground.tiles_total && same_grid(k, &firm));
        let (mut field, tiles): (HeightField, BTreeSet<[usize; 2]>) = match kept {
            Some(kept) => (kept.clone(), ground.tiles.iter().copied().collect()),
            None => ((*firm).clone(), all_tiles(&grid).into_iter().collect()),
        };
        let partial = kept.is_some();
        for tile in tiles {
            let rect = tile_rect(&grid, tile);
            if partial {
                field.copy_tile(&firm, rect);
            }
            for (c, r) in rect.samples() {
                if let Some(sample) = soil.get([c as u32, r as u32]) {
                    self.set_soil_sample(&firm, &mut field, sample, c, r);
                }
            }
        }
        ground.field = Arc::new(field);
        ground.firm = Some(firm);
        Ok(())
    }

    /// Sets sample `(c, r)` of `field` as the soil layer has it over `firm`, the ground before
    /// the layer: the firm ground there plus the sample's rise, wearing the layer of the loose
    /// soil lying there or of the soil cut out of the firm ground.
    fn set_soil_sample(
        &self,
        firm: &HeightField,
        field: &mut HeightField,
        sample: &crate::soil::SoilSample,
        c: usize,
        r: usize,
    ) {
        let Some(base) = firm.sample(c, r) else {
            return;
        };
        field.set_sample(c, r, f64::from(base) + sample.rise_m());
        // The layer the sample wears: that of the loose soil, or of the soil cut out
        // of the firm ground there.
        let soil_here = if sample.fill_m > 0.0 {
            sample.soil.as_deref()
        } else {
            Some(self.ground_soil(firm, c, r))
        };
        let worn = soil_here.and_then(|name| self.soil_wearing(name));
        let Some(terrain) = &self.terrain else {
            return;
        };
        if let Some(layer) = worn.and_then(|name| terrain.layer_index(name)) {
            let mut share = [0.0; crate::sculpt::WEIGHT_SLOTS];
            crate::sculpt::paint(&mut share, layer, 1.0);
            field.set_weight(c, r, crate::sculpt::to_bytes(&share));
        }
    }
}

/// Whether `a` and `b` are fields of one grid with the same layers: a tile of one can be
/// copied into the other.
fn same_grid(a: &HeightField, b: &HeightField) -> bool {
    a.cols() == b.cols()
        && a.rows() == b.rows()
        && a.cell_m() == b.cell_m()
        && a.min() == b.min()
        && a.layer_count() == b.layer_count()
        && a.weights().len() == b.weights().len()
}

/// The roads among `flatteners` that level the ground differently from `before`, with the
/// roads that meet them at a junction: the ground of a junction patch follows from every road
/// that meets there, so a change to one is a change to all of them. By entity.
fn changed_roads<'a>(now: &'a [Flattener], before: &'a [Flattener]) -> BTreeSet<EntityId> {
    let mut changed: BTreeSet<EntityId> = BTreeSet::new();
    for f in now.iter().chain(before.iter()) {
        let other = if now.iter().any(|n| n.id() == f.id()) {
            before
        } else {
            now
        };
        if !other.iter().any(|o| o.id() == f.id() && o == f) {
            changed.insert(f.id());
        }
    }
    // Closed under the junctions of either side.
    loop {
        let mut grew = false;
        for f in now.iter().chain(before.iter()) {
            if changed.contains(&f.id()) {
                for j in f.junctions() {
                    for &road in &j.roads {
                        if changed.insert(road) {
                            grew = true;
                        }
                    }
                }
            }
        }
        if !grew {
            return changed;
        }
    }
}

/// The rivers among `now` that cut the ground differently from `before`: by entity.
fn changed_cutters(now: &[Cutter], before: &[Cutter]) -> BTreeSet<EntityId> {
    now.iter()
        .chain(before.iter())
        .filter(|c| {
            let other = if now.iter().any(|n| n.id() == c.id()) {
                before
            } else {
                now
            };
            !other.iter().any(|o| o.id() == c.id() && o == *c)
        })
        .map(Cutter::id)
        .collect()
}

/// The entities of two lists of shapers (roads, or rivers), once each, in id order.
fn their_ids<T: Shaper>(now: &[T], before: &[T]) -> Vec<EntityId> {
    let mut ids: Vec<EntityId> = now.iter().chain(before.iter()).map(|s| s.id()).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// A road that flattens or a river that cuts: the entity it is on.
trait Shaper {
    fn id(&self) -> EntityId;
}

impl Shaper for Flattener {
    fn id(&self) -> EntityId {
        Flattener::id(self)
    }
}

impl Shaper for Cutter {
    fn id(&self) -> EntityId {
        Cutter::id(self)
    }
}

/// Whether `id` is the same flattening road ([`Entity::flattener`]) and the same cutting
/// river ([`Entity::cutter`]) in `a` and in `b`, or neither in both.
fn same_shaper(a: &World, b: &World, id: EntityId, wall_reach: f64) -> bool {
    // An entity that is missing, or is neither a road nor a river, is no shaper on that side.
    let shaper = |w: &World| {
        w.entity(id).and_then(|e| {
            let shaper = (e.flattener(wall_reach), e.cutter());
            (shaper.0.is_some() || shaper.1.is_some()).then_some(shaper)
        })
    };
    shaper(a) == shaper(b)
}

impl World {
    /// Whether any road of the world flattens the ground; stops at the first.
    pub fn has_flatteners(&self) -> bool {
        self.entities()
            .any(|e| e.road().is_some_and(|r| r.flatten.is_some()))
    }

    /// Whether any river of the world cuts its bed into the ground; stops at the first.
    pub fn has_cutters(&self) -> bool {
        self.entities().any(Entity::cuts_a_bed)
    }

    /// Whether the ground of this world and of `other` follows from the same recipe: the same
    /// terrain, the same soil layer and the same soils (what a moved sample is painted with),
    /// and, for every entity that differs between them, the same flattening road (or none on
    /// both sides). When that is so a ground built for one is the ground of the other.
    /// Work in proportion to what changed; every entity is looked at only when neither side
    /// can list the differences ([`World::changes_since`], which lists an entity that was
    /// removed too; a side that cannot is helped by the other).
    pub fn same_ground(&self, other: &World) -> bool {
        if self.terrain != other.terrain || self.soil != other.soil || self.soils != other.soils {
            return false;
        }
        match self
            .changes_since(other)
            .or_else(|| other.changes_since(self))
        {
            Some(changes) => self.same_roads(other, &changes.touched()),
            None => self.flatteners() == other.flatteners() && self.cutters() == other.cutters(),
        }
    }

    /// Whether every entity of `touched` is the same flattening road ([`Entity::flattener`])
    /// and the same cutting river ([`Entity::cutter`]) in this world and in `other`, or
    /// neither in both, and the soil layer and the soils are the same: what
    /// [`World::same_ground`] asks of the entities a change lists, whose terrain is known to
    /// be the same. Work in proportion to `touched`.
    pub fn same_roads(&self, other: &World, touched: &[EntityId]) -> bool {
        // The terrain is the same on both sides, so the wall's reach is too.
        let wall_reach = self.wall_reach();
        self.soil == other.soil
            && self.soils == other.soils
            && touched
                .iter()
                .all(|&id| same_shaper(self, other, id, wall_reach))
    }

    /// The zones of the ground that the entities `touched` of a change from `before` to this
    /// world level differently: for each of them, in id order, that is a flattening road or a
    /// river with a bed on one side and not the very same one on the other (what
    /// [`World::same_roads`] asks), the zone as it was and the zone as it is, as boxes
    /// `(min [x, z], max [x, z])` of the ground plane in metres ([`Flattener::zone`],
    /// [`Cutter::zone`]): first the roads, then the rivers. What [`World::rebuild_ground`]
    /// computes again for the roads and rivers that went, came or changed, for what else is
    /// derived from the ground and kept up to date in place, as the navigation mesh is: what
    /// it keeps under those zones is stale. Nothing for a world without flattening roads or
    /// cutting rivers, however many entities changed; work in proportion to `touched`.
    pub fn flattening_zones_changed<'a>(
        &'a self,
        before: &'a World,
        touched: &'a [EntityId],
    ) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + 'a {
        // Only a flattening road can move the ground; then the roads are listed with their
        // junctions, since a road that meets a changed one at a junction changes with it.
        // Only a flattening road or a river with a bed can move the ground.
        let sides = |id: &EntityId| [self.entity(*id), before.entity(*id)];
        let road_touched = touched.iter().any(|id| {
            sides(id)
                .into_iter()
                .flatten()
                .any(|e| e.road().is_some_and(|r| r.flatten.is_some()))
        });
        let river_touched = touched
            .iter()
            .any(|id| sides(id).into_iter().flatten().any(|e| e.cuts_a_bed()));
        let mut out: Vec<([f64; 2], [f64; 2])> = Vec::new();
        if road_touched {
            // Roads are listed with their junctions, since a road that meets a changed one at
            // a junction changes with it.
            let roads = self.flatteners();
            let old_roads = before.flatteners();
            let changed = changed_roads(&roads, &old_roads);
            // In id order, each changed road's zone as it was, then its zone as it is.
            for id in their_ids(&roads, &old_roads) {
                if !changed.contains(&id) {
                    continue;
                }
                if let Some(f) = old_roads.iter().find(|f| f.id() == id) {
                    out.push(f.zone());
                }
                if let Some(f) = roads.iter().find(|f| f.id() == id) {
                    out.push(f.zone());
                }
            }
        }
        if river_touched {
            // Then the rivers with a bed, the same way.
            let cutters = self.cutters();
            let old_cutters = before.cutters();
            let changed = changed_cutters(&cutters, &old_cutters);
            for id in their_ids(&cutters, &old_cutters) {
                if !changed.contains(&id) {
                    continue;
                }
                if let Some(c) = old_cutters.iter().find(|c| c.id() == id) {
                    out.push(c.zone());
                }
                if let Some(c) = cutters.iter().find(|c| c.id() == id) {
                    out.push(c.zone());
                }
            }
        }
        out.into_iter()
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
    /// changed is computed again (the tiles the terrain's change touches, the zones of the
    /// roads that went and of the roads that came, and the tiles over the moved ground that
    /// came, went or changed), bit for bit what the whole build gives. A world that had no
    /// terrain builds everything. `None` without a terrain. [`Ground::tiles`] names the tiles
    /// whose heights or weights were computed again.
    pub fn rebuild_ground(
        &self,
        previous: &World,
        before: &Ground,
    ) -> Result<Option<Ground>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let grid = terrain.grid()?;
        // The tiles over the moved samples that came, went or changed, with the ring round
        // them: their ground is computed again from the terrain, then the layer is applied.
        let empty = crate::soil::SoilLayer::default();
        let soil = self.soil.as_ref().unwrap_or(&empty);
        let old_soil = previous.soil.as_ref().unwrap_or(&empty);
        let soil_dirty = if previous.terrain.as_ref() != Some(terrain) {
            // Every tile over moved ground is painted again over the new terrain, and the
            // tiles of the samples that went with the change are set back to the firm ground.
            let mut tiles = soil.tiles(&grid);
            tiles.extend(soil.changed_tiles(old_soil, &grid));
            tiles
        } else if previous.soils != self.soils {
            // What a moved sample wears follows from the soils table too: every tile over a
            // sample of either layer is painted again.
            let mut tiles = soil.tiles(&grid);
            tiles.extend(soil.changed_tiles(old_soil, &grid));
            tiles
        } else {
            soil.changed_tiles(old_soil, &grid)
        };
        // The ground before the soil layer is rebuilt from the one before the layer it had
        // ([`Ground::firm`]; the ground itself while nothing was moved), never from the final
        // ground: that holds the moved soil, which would be kept under the layer outside the
        // tiles computed again and counted twice by the next change there.
        let firm_before = Ground::shared(
            before.firm.clone().unwrap_or_else(|| before.field.clone()),
            before.natural.clone(),
            None,
        );
        let Some(mut ground) = self.rebuild_shaped(previous, &firm_before, soil_dirty)? else {
            return Ok(None);
        };
        self.apply_soil(&mut ground, Some(&before.field))?;
        Ok(Some(ground))
    }

    /// [`Self::rebuild_ground`] for a change of the soil layer alone: the ground of this
    /// world from `before`, the ground it had when its layer was `previous` (`None`: it had
    /// none), when the terrain, the soils and every road and river are as they were. The
    /// tiles over the samples that came, went or changed, with the ring round them, are set
    /// back to the ground before the layer ([`Ground::firm`]; the ground itself where nothing
    /// was moved yet) and get the layer applied again over it; every other sample keeps the
    /// ground it had. That is what the whole rebuild computes again when nothing else
    /// changed: the bits of [`Self::rebuild_ground`]. A tool's tick moves ground this way
    /// (`gamecraft_sim`'s `tools`). `None` without a terrain. [`Ground::tiles`] names the
    /// tiles computed again: none when the layer did not change.
    pub fn reground_soil(
        &self,
        previous: Option<&crate::soil::SoilLayer>,
        before: &Ground,
    ) -> Result<Option<Ground>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let grid = terrain.grid()?;
        let empty = crate::soil::SoilLayer::default();
        let soil = self.soil.as_ref().filter(|s| !s.is_empty());
        let old_soil = previous.filter(|s| !s.is_empty()).unwrap_or(&empty);
        let now_soil = soil.unwrap_or(&empty);
        let tiles: Vec<[usize; 2]> = now_soil
            .changed_tiles(old_soil, &grid)
            .into_iter()
            .collect();
        // The ground before the layer: what the world had, or the ground itself while nothing
        // was moved. No layer now: the ground is that, and nothing is kept before it.
        let firm = before.firm.clone().unwrap_or_else(|| before.field.clone());
        if soil.is_none() {
            return Ok(Some(Ground {
                field: firm,
                natural: before.natural.clone(),
                firm: None,
                levelled: before.levelled,
                tiles,
                tiles_total: tile_total(&grid),
            }));
        };
        // The ground as it was, the changed tiles back on the firm ground, the layer on them.
        let mut field = (*before.field).clone();
        for &tile in &tiles {
            let rect = tile_rect(&grid, tile);
            field.copy_tile(&firm, rect);
            for (c, r) in rect.samples() {
                if let Some(sample) = now_soil.get([c as u32, r as u32]) {
                    self.set_soil_sample(&firm, &mut field, sample, c, r);
                }
            }
        }
        Ok(Some(Ground {
            field: Arc::new(field),
            natural: before.natural.clone(),
            firm: Some(firm),
            levelled: before.levelled,
            tiles,
            tiles_total: tile_total(&grid),
        }))
    }

    /// [`Self::rebuild_ground`] before the soil layer, with `extra` among the tiles computed
    /// again.
    fn rebuild_shaped(
        &self,
        previous: &World,
        before: &Ground,
        extra: BTreeSet<[usize; 2]>,
    ) -> Result<Option<Ground>, WorldError> {
        let Some(terrain) = &self.terrain else {
            return Ok(None);
        };
        let Some(old_terrain) = &previous.terrain else {
            return Ok(Some(Ground::shaped(self, terrain.build()?)?));
        };
        let roads = self.flatteners();
        let old_roads = previous.flatteners();
        let cutters = self.cutters();
        let old_cutters = previous.cutters();
        // The terrain's own field, from the one it had: the terrain's own when a road
        // flattened it or a river cut it, else the ground before the soil layer, else the
        // ground itself.
        let natural_before = before
            .natural
            .as_deref()
            .or(before.firm.as_deref())
            .unwrap_or(&before.field);
        let natural = terrain.rebuild(old_terrain, natural_before)?;
        let grid = terrain.grid()?;
        let old: BTreeMap<EntityId, &Flattener> = old_roads.iter().map(|f| (f.id(), f)).collect();
        // The roads that went, came or changed, and those that meet them at a junction (a
        // junction patch's ground follows from every road that meets there); and the rivers
        // with a bed that went, came or changed.
        let changed = changed_roads(&roads, &old_roads);
        let cut_changed = changed_cutters(&cutters, &old_cutters);
        // Dirty: the tiles the terrain's change touches, and the zones as they were of the
        // roads and rivers that went or changed.
        let mut dirty: BTreeSet<[usize; 2]> = natural.tiles.iter().copied().collect();
        dirty.extend(extra);
        for f in old_roads.iter().filter(|f| changed.contains(&f.id())) {
            dirty.extend(f.zone_tiles(&grid));
        }
        for c in old_cutters.iter().filter(|c| cut_changed.contains(&c.id())) {
            dirty.extend(c.zone_tiles(&grid));
        }
        if roads.is_empty() && cutters.is_empty() {
            // The terrain's own field is the ground (the zones of the roads that went, and of
            // the rivers whose beds went, with it).
            let tiles_total = natural.tiles_total;
            return Ok(Some(Ground {
                field: Arc::new(natural.field),
                natural: None,
                firm: None,
                levelled: FlattenStats::default(),
                tiles: dirty.into_iter().collect(),
                tiles_total,
            }));
        }
        // Everything again: the whole build.
        if natural.tiles.len() >= natural.tiles_total {
            return Ok(Some(Ground::shaped(self, natural.field)?));
        }
        // The zones as they are now of the roads that came or changed; and the whole zone of
        // a road that stayed where the terrain's change meets it, since its profile follows
        // the ground along its whole length.
        for f in roads.iter().filter(|f| changed.contains(&f.id())) {
            dirty.extend(f.zone_tiles(&grid));
        }
        // The zones as they are now of the rivers that came or changed. A river that stayed
        // is cut again over the dirty tiles only: its cut at a sample reads that sample
        // alone.
        for c in cutters.iter().filter(|c| cut_changed.contains(&c.id())) {
            dirty.extend(c.zone_tiles(&grid));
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
            &cutters,
            &natural.field,
            &mut field,
            Some(&dirty),
        )?;
        let tiles_total = natural.tiles_total;
        dirty.extend(again);
        Ok(Some(Ground {
            field: Arc::new(field),
            natural: Some(Arc::new(natural.field)),
            firm: None,
            levelled,
            tiles: dirty.into_iter().collect(),
            tiles_total,
        }))
    }
}

/// Levels the ground under `flatteners` (in their order, then their junction patches), then
/// cuts the beds of `cutters` into it: over every tile of their zones, or only over those of
/// `dirty`, reading the profiles from `natural` (the terrain's own field). The layer weights
/// are computed again over every tile whose heights a road or a river set in this pass, with
/// the one ring of samples round it whose slopes read them, and the shoulders of the roads
/// that name a layer are painted there. The tiles whose heights or weights were set are given
/// back, with what the levelling did.
fn level(
    terrain: &Terrain,
    grid: &Grid,
    flatteners: &[Flattener],
    cutters: &[Cutter],
    natural: &HeightField,
    field: &mut HeightField,
    dirty: Option<&BTreeSet<[usize; 2]>>,
) -> Result<(BTreeSet<[usize; 2]>, FlattenStats), WorldError> {
    let plan = Plan::of(flatteners, natural, grid)?;
    let mut stats = FlattenStats::default();
    let mut touched: BTreeSet<[usize; 2]> = BTreeSet::new();
    // The tiles of a zone this pass covers. Neighbouring tiles share a border sample and
    // levelling one twice is not levelling it once: a sample on the top or left border of a
    // tile belongs to the neighbour before it when that one is covered too.
    let owned_rect = |tile: [usize; 2], active: &[[usize; 2]]| -> Rect {
        let mut rect = tile_rect(grid, tile);
        let left = [tile[0].saturating_sub(1), tile[1]];
        if tile[0] > 0 && active.contains(&left) {
            rect.c0 += 1;
        }
        let up = [tile[0], tile[1].saturating_sub(1)];
        if tile[1] > 0 && active.contains(&up) {
            rect.r0 += 1;
        }
        rect
    };
    for (f, profile) in plan.flatteners() {
        let active: Vec<[usize; 2]> = f
            .zone_tiles(grid)
            .into_iter()
            .filter(|t| dirty.as_ref().is_none_or(|d| d.contains(t)))
            .collect();
        for &tile in &active {
            let rect = owned_rect(tile, &active);
            f.apply(profile, field, rect, grid, &mut stats);
            touched.insert(tile);
        }
        if !active.is_empty() {
            stats.roads += 1;
        }
    }
    // The junction patches, each over its disc and blend: every tile lies in the zone of each
    // road that meets there, so all are covered when any is.
    for (junction, level) in plan.junctions() {
        let (lo, hi) = junction.box_();
        let Some(rect) = grid.rect_of([lo[0], lo[1], hi[0], hi[1]]) else {
            continue;
        };
        let mut tiles: BTreeSet<[usize; 2]> = BTreeSet::new();
        tiles_of(grid, &rect, &mut tiles);
        let active: Vec<[usize; 2]> = tiles
            .into_iter()
            .filter(|t| dirty.as_ref().is_none_or(|d| d.contains(t)))
            .collect();
        for &tile in &active {
            let rect = owned_rect(tile, &active);
            junction_level(junction, *level, field, rect, grid, &mut stats);
            touched.insert(tile);
        }
        if !active.is_empty() {
            stats.junctions += 1;
        }
    }
    // The beds of the rivers, last, out of the ground the roads made: every river over the
    // tiles of its zone, the deeper cut where two reach one sample. The tiles are covered
    // once between all of them, so a sample on a border belongs to one tile only.
    if !cutters.is_empty() {
        let zones: Vec<Vec<[usize; 2]>> = cutters.iter().map(|c| c.zone_tiles(grid)).collect();
        let active: Vec<[usize; 2]> = zones
            .iter()
            .flatten()
            .copied()
            .collect::<BTreeSet<[usize; 2]>>()
            .into_iter()
            .filter(|t| dirty.as_ref().is_none_or(|d| d.contains(t)))
            .collect();
        for &tile in &active {
            let rect = owned_rect(tile, &active);
            let here: Vec<&Cutter> = cutters
                .iter()
                .zip(zones.iter())
                .filter(|(_, zone)| zone.contains(&tile))
                .map(|(c, _)| c)
                .collect();
            cut(&here, field, rect, grid, &mut stats);
            touched.insert(tile);
        }
        // Counted once each: the rivers that cut over at least one tile in this pass.
        stats.rivers = zones
            .iter()
            .filter(|zone| zone.iter().any(|t| active.contains(t)))
            .count();
    }
    // A whole build gave the natural field its weights from its own heights, a partial one
    // copied them: a weight is computed again wherever a road set a height, and in the ring of
    // samples round it whose slopes read those heights.
    let mut again = touched.clone();
    if !terrain.layers.is_empty() {
        for &tile in &touched {
            let rect = tile_rect(grid, tile).grow(1, grid);
            let mut shares = eval_shares(
                &terrain.layers,
                &terrain.paint_rules,
                &terrain.edits,
                grid,
                field.heights(),
                rect,
            );
            for (f, _) in plan.flatteners() {
                paint_shoulder(f, terrain, rect, grid, &mut shares);
            }
            let weights: Vec<[u8; crate::sculpt::WEIGHT_SLOTS]> =
                shares.iter().map(crate::sculpt::to_bytes).collect();
            field.put_weights(rect, &weights);
            tiles_of(grid, &rect, &mut again);
        }
    }
    Ok((again, stats))
}

/// Levels the samples of `rect` in a junction patch's reach to its `level`, reading the ground
/// as the roads left it: exactly the level inside the disc, and from the disc's rim a
/// smoothstep over the shoulder into that ground.
fn junction_level(
    junction: &RoadJunction,
    level: f64,
    field: &mut HeightField,
    rect: Rect,
    grid: &Grid,
    stats: &mut FlattenStats,
) {
    let (cx, cz) = (junction.centre[0], junction.centre[1]);
    let (radius, shoulder) = (junction.radius, junction.shoulder);
    let reach = radius + shoulder;
    for (c, r) in rect.samples() {
        let Some(before) = field.sample(c, r) else {
            continue;
        };
        let (dx, dz) = (grid.x(c) - cx, grid.z(r) - cz);
        if dx.abs() > reach || dz.abs() > reach {
            continue;
        }
        let t = (dx * dx + dz * dz).sqrt();
        if t >= reach {
            continue;
        }
        let ground = f64::from(before);
        let goal = match junction.max_cut_m {
            Some(cap) => ground + (level - ground).clamp(-cap, cap),
            None => level,
        };
        let w = if t <= radius {
            1.0
        } else if shoulder <= 0.0 {
            0.0
        } else {
            1.0 - smoothstep((t - radius) / shoulder)
        };
        if w <= 0.0 {
            continue;
        }
        let after = if w >= 1.0 {
            goal
        } else {
            ground + (goal - ground) * w
        };
        field.set_sample(c, r, after);
        stats.samples += 1;
        stats.changed += u64::from(field.sample(c, r) != Some(before));
    }
}

/// Paints the shoulder of the flattening road `f` where its `flatten` names a terrain layer:
/// the ground beside the road, fully out to half the shoulder, fading to nothing at the
/// shoulder's end, over the samples of `rect` (whose weights are being computed in `shares`).
fn paint_shoulder(
    f: &Flattener,
    terrain: &Terrain,
    rect: Rect,
    grid: &Grid,
    shares: &mut [[f64; crate::sculpt::WEIGHT_SLOTS]],
) {
    let Some(layer) = f
        .flatten()
        .shoulder_layer
        .as_deref()
        .and_then(|name| terrain.layer_index(name))
    else {
        return;
    };
    let shoulder = f.flatten().shoulder_m;
    if shoulder <= 0.0 {
        return;
    }
    let half = shoulder / 2.0;
    for (c, r) in rect.samples() {
        let (d, _) = f.distance(grid.x(c), grid.z(r));
        if !(d > 0.0 && d < shoulder) {
            continue;
        }
        let amount = if d <= half {
            1.0
        } else {
            1.0 - smoothstep((d - half) / half)
        };
        let Some(share) = shares.get_mut(rect.index(c, r)) else {
            continue;
        };
        crate::sculpt::paint(share, layer, amount);
    }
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
    let Some(f) = entity.flattener(grid.cell * crate::limits::ROAD_WALL_VERGE_CELLS) else {
        return Ok(());
    };
    let work = f.work(grid);
    if work > ROAD_FLATTEN_WORK_MAX {
        return Err(f.too_big(work));
    }
    Ok(())
}

/// A river with a bed may take at most [`crate::limits::RIVER_BED_WORK_MAX`] on the terrain's
/// grid.
pub(crate) fn check_bed_work(entity: &Entity, grid: &Grid) -> Result<(), WorldError> {
    let Some(cutter) = entity.cutter() else {
        return Ok(());
    };
    let work = cutter.work(grid);
    if work > crate::limits::RIVER_BED_WORK_MAX {
        return Err(cutter.too_big(work));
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
