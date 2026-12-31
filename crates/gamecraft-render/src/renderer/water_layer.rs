//! The water on the ground and the soaked ground under it ([`crate::runoff`]), drawn tile by
//! tile since 2026-12-25 (`docs/decisions.md`).
//!
//! Before, the layer was one mesh for the water and one a band of soaked ground, made again
//! whole whenever the simulation handed another layer. Under rain that is every third tick,
//! and nearly all of what the layer then holds are films too thin to draw: every cell was
//! read, with the ground under it, at twenty times a second, to draw the few that show, and
//! once a long shower had filled the layer every one of its 32,768 cells was made again at
//! that rate.
//!
//! Now the layer is cut into square tiles ([`crate::runoff::TILE_CELLS`]), each an item of
//! its own:
//!
//! - **Only what is drawn is read.** A tile in which no cell draws is not listed, and its
//!   cells cost one look when the layer is handed over ([`crate::runoff::tiles`]).
//! - **Only what changed is made again.** A tile is signed by the cells its meshes read; one
//!   whose signature is that of what stands is left alone.
//! - **A bounded part at a sync.** A renderer that draws live frames makes the out-of-date
//!   tiles again nearest the eye first, at most [`crate::runoff::REDRAW_CELLS_PER_SYNC`]
//!   cells and [`crate::runoff::REDRAW_TILES_PER_SYNC`] tiles of them a sync, and no other
//!   once [`crate::runoff::REDRAW_HEIGHTS_PER_SYNC`] heights were asked for them or
//!   [`crate::runoff::REDRAW_TRIANGLES_PER_SYNC`] triangles made; what waits keeps the meshes it has. A renderer that only makes pictures makes every tile at once,
//!   so a picture is always of the whole layer.
//! - **A running world's layer is walked, not handed over.** Under a long shower the layer
//!   is full, 32,768 cells all over the map, and another one at every step of the
//!   simulation. Copying it and cutting it into tiles is work in proportion to its cells
//!   each time, however little of it draws. A host that draws live frames has the renderer
//!   follow the layer instead ([`WorldRenderer::follow_runoff`]): each frame it looks at
//!   the next tiles of it, at most [`crate::runoff::LOOK_CELLS_PER_SYNC`] cells and
//!   [`crate::runoff::LOOK_TILES_PER_SYNC`] tiles, found by lookups in the layer
//!   ([`gamecraft_sim::Runoff::read_between`]). What a frame costs no longer depends on
//!   what the layer holds; what the layer holds decides how soon a change far away shows.
//! - **Only what shows is made again.** A tile of a layer that is followed is made again
//!   when a cell of it moved by more than can be seen, measured against what the tile was
//!   made from, and something drawn reads that cell ([`crate::runoff::remakes`]): under rain
//!   every depth moves by micrometres at every step, and the soak of the whole map rises.
//! - **The water over the soaked ground.** A tile is one item whose parts are the bands of
//!   soaked ground in their order and the water last: the renderer draws blended parts far
//!   to near and those of one item in their order, so the water of a tile is always drawn
//!   over its damp ground. As three items of the whole layer the order followed where the
//!   middles of the three meshes happened to lie.
//!
//! The tiles' meshes together are the layer's, triangle for triangle
//! ([`crate::runoff::tile_meshes`]). A build of the scene and a change of the ruts leave the
//! items where they are and put every tile out of date: they are made again on the new
//! ground, after the ruts, by the same rule.

use super::*;
use crate::runoff::{
    HeightAsks, LOOK_CELLS_PER_SYNC, LOOK_TILES_PER_SYNC, REDRAW_CELLS_PER_SYNC,
    REDRAW_HEIGHTS_PER_SYNC, REDRAW_TILES_PER_SYNC, REDRAW_TRIANGLES_PER_SYNC, RunoffMeshes,
    TILE_CELLS, TileCells, TileKey, remakes, tile_cut, tile_of, tile_span,
};
use std::ops::Bound;

/// The water on the ground as the renderer has it ([`WorldRenderer::set_runoff`]).
#[derive(Default)]
pub(super) struct RunoffDrawn {
    /// The layer as the host last handed it: it is looked at again only when the host hands
    /// one of another revision (the simulation's moves whenever water is given, flows, soaks
    /// or dries).
    pub(super) seen: Option<Arc<gamecraft_sim::RunoffView>>,
    /// The document's cells (`runoff.cells`: a pour where nobody played, a run a session
    /// kept), drawn where the host hands no layer of a running world; looked at again when
    /// they change ([`crate::runoff::document_view`]).
    pub(super) document: Option<Arc<gamecraft_sim::RunoffView>>,
    /// Whether the layer must be looked at again: the host handed another, or what stands
    /// was put out of date.
    pub(super) dirty: bool,
    /// The walk of a running world's layer, while the host has the renderer follow one
    /// ([`WorldRenderer::follow_runoff`]): then neither `seen` nor `document` is drawn.
    pub(super) follow: Option<Follow>,
    /// The tiles that stand, each with its items: the layer's and the sheet's
    /// ([`TileKey`]).
    tiles: BTreeMap<TileKey, TileDrawn>,
    /// The tiles that are out of date, each with the cells to make it from.
    waiting: BTreeMap<TileKey, Waiting>,
    /// The side of a cell of the layer last looked at, metres.
    cell_m: f64,
    /// The materials of the bands of soaked ground, in their order, and the water's after
    /// them: made when first drawn with, kept for the renderer's life.
    materials: Vec<vc::MaterialId>,
    /// The world's roads, which the layer lies on: found once after a build of the scene (a
    /// road that comes, goes or changes builds it).
    roads: Option<Vec<EntityId>>,
    /// Whether the renderer has run a live frame: it then makes a bounded part of the tiles
    /// at a sync.
    pub(super) live: bool,
    /// How many syncs looked at the layer: the clock the waiting tiles are ordered by.
    syncs: u64,
    /// How many tiles were made, how many cells they were made from and how many triangles
    /// they were, since the renderer was made.
    made: u64,
    cells_read: u64,
    triangles: u64,
    /// How many cells of the layer were looked at to find what is drawn and what changed,
    /// since the renderer was made.
    cells_looked: u64,
    /// How many heights were asked of the ground to make the tiles, since the renderer was
    /// made: of the terrain's height field, and of the roads ([`crate::runoff::HeightAsks`]).
    heights: HeightAsks,
}

impl RunoffDrawn {
    /// Whether a sync has anything to do for the layer.
    pub(super) fn wants_work(&self) -> bool {
        self.dirty || !self.waiting.is_empty()
    }
}

/// The walk of a running world's layer, tile after tile in the order of the tiles' indices,
/// a bounded part at a frame ([`WorldRenderer::follow_runoff`]).
pub(super) struct Follow {
    /// Which layer is walked.
    origin: gamecraft_sim::LayerOrigin,
    /// The layer's revision when the walk under way, or the last one, began.
    began_at: u64,
    /// From which tile on the walk under way has still to look; `None` between walks.
    next: Option<TileKey>,
    /// The last tile the walk under way looked at: a tile that stands between it and the
    /// next one found holds no cell any more.
    passed: Option<TileKey>,
    /// The revision the tiles are level with: the last walk began at it and the layer had
    /// not moved when it ended. `None` while they are not known to be level with any.
    level_at: Option<u64>,
}

/// A tile as it stands: what its meshes were made from, and its item with its meshes.
struct TileDrawn {
    /// The signature of the cells it was made from ([`TileCells::signature`]); `None` once
    /// the ground or the ruts under it changed, so it is made again whatever its cells say.
    signature: Option<u64>,
    /// The cells it was made from: what a layer that is followed is measured against, so
    /// that steps too small to see add up until they show ([`crate::runoff::remakes`]).
    cells: Vec<gamecraft_sim::RunoffViewCell>,
    /// The item that draws it, `None` where its cells draw nothing, and the meshes of the
    /// item's parts: the bands of soaked ground that have a cell, then the water.
    item: Option<vc::ItemId>,
    meshes: Vec<vc::MeshId>,
    /// How many of its cells are drawn as water, and how many as damp ground.
    water_cells: usize,
    damp_cells: usize,
}

/// A tile that is out of date.
struct Waiting {
    /// The sync at which it went out of date: of two tiles as near, the longer wait is
    /// served first.
    since: u64,
    cells: TileCells,
}

impl WorldRenderer {
    /// Says what water stands on the ground and where it is soaked, for the next frame or
    /// picture: the simulation's layer as it stands ([`gamecraft_sim::Sim::runoff_view`]), or
    /// `None` when nothing stands. The layer is looked at again only when the host hands
    /// another than it did (the simulation gives the same revision until water is given,
    /// flows, soaks or dries); then, at the next sync, the tiles of it whose cells changed
    /// are made again: the water as a translucent sheet over the height field and the soaked
    /// ground as a darkening under it ([`crate::runoff`]). A renderer that draws live frames
    /// makes at most [`crate::runoff::REDRAW_CELLS_PER_SYNC`] cells of them at a sync, the
    /// longest out of date first, and the rest at the syncs after
    /// ([`Self::runoff_tiles_waiting`]); one that only makes pictures makes them all.
    pub fn set_runoff(&mut self, runoff: Option<Arc<gamecraft_sim::RunoffView>>) {
        if self.runoff.follow.take().is_some() {
            // The tiles that stand are of a layer that was followed: they go or are made
            // again from what is handed now.
            self.runoff.waiting.clear();
            self.runoff.seen = runoff;
            self.runoff.dirty = true;
            return;
        }
        let same = match (&self.runoff.seen, &runoff) {
            (Some(a), Some(b)) => a.origin.is(&b.origin) && a.revision == b.revision,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.runoff.seen = runoff;
        self.runoff.dirty = true;
    }

    /// Follows the water of a running world as its simulation holds it, or `None` while
    /// nothing runs ([`Self::set_runoff`]): what a host that draws live frames calls each
    /// frame.
    ///
    /// The layer is not copied and not looked at whole: under rain it holds tens of
    /// thousands of cells all over the map and moves at every step of the simulation, and a
    /// frame that looked at each of them would be slow for as long as water lies anywhere.
    /// The renderer walks it instead, tile after tile, at most
    /// [`crate::runoff::LOOK_CELLS_PER_SYNC`] cells and
    /// [`crate::runoff::LOOK_TILES_PER_SYNC`] tiles a frame (all of it for a renderer that
    /// only makes pictures): a tile whose cells are not what it was made from waits to be
    /// made again at a sync, one in which nothing draws any more goes. A walk begins when
    /// the layer moved since the last began, and the walk after the layer came to rest
    /// leaves what is drawn level with all of it ([`Self::runoff_tiles_waiting`]). Another
    /// layer at the same revision (a game begun again, another world, a save loaded, a
    /// simulation put back) is another layer ([`gamecraft_sim::LayerOrigin`]) and is walked
    /// from its start.
    pub fn follow_runoff(&mut self, layer: Option<&gamecraft_sim::Runoff>) {
        let Some(layer) = layer.filter(|layer| !layer.is_empty()) else {
            self.set_runoff(None);
            return;
        };
        let mut follow = match self.runoff.follow.take() {
            Some(follow) if follow.origin.is(layer.origin()) => follow,
            _ => {
                // Another layer: what waits was read from the one before.
                self.runoff.waiting.clear();
                self.runoff.seen = None;
                self.runoff.dirty = false;
                Follow {
                    origin: layer.origin().shared(),
                    began_at: layer.revision(),
                    next: None,
                    passed: None,
                    level_at: None,
                }
            }
        };
        self.runoff.cell_m = layer.cell_m();
        if follow.next.is_none() && follow.level_at != Some(layer.revision()) {
            follow.began_at = layer.revision();
            follow.passed = None;
            // The layer's tiles first, then the sheet's: in the order of the keys.
            follow.next = Some(first_tile());
        }
        let (most_cells, most_tiles) = if self.runoff.live {
            (LOOK_CELLS_PER_SYNC, LOOK_TILES_PER_SYNC)
        } else {
            (usize::MAX, usize::MAX)
        };
        let (mut cells_looked, mut tiles_looked) = (0usize, 0usize);
        // A bound of its own, whatever `next_walking` answers, so a tile given again for ever
        // can never hang a frame: at most as many asks as the layer's tiles and the sheet's
        // can be. The layer holds at most `RUNOFF_CELLS_MAX` cells, each in a tile of its own
        // at the most spread (`common::kept_films`), and a tile of it is asked once; the
        // sheet's square spans its first cell's tile to its last cell's (at most
        // `SHEET_CELLS_MAX` cells, so many tiles to a side, and two more for a start and an
        // end in mid-tile). A renderer for stills and a first build have no bound in cells or
        // tiles and bring everything level in ONE sync: this bound counts both, so nothing
        // is left out.
        let layer_asks = gamecraft_world::limits::RUNOFF_CELLS_MAX.saturating_mul(2);
        let sheet_side = gamecraft_world::limits::SHEET_CELLS_MAX
            .isqrt()
            .div_ceil(TILE_CELLS as usize)
            .saturating_add(2);
        let most_asks = layer_asks.saturating_add(sheet_side.saturating_mul(sheet_side));
        let mut asks = 0usize;
        while let Some(from) = follow.next {
            if cells_looked >= most_cells || tiles_looked >= most_tiles || asks >= most_asks {
                break;
            }
            asks = asks.saturating_add(1);
            let found = next_walking(layer, from);
            self.drop_tiles_between(follow.passed, found.as_ref().map(|step| step.tile));
            let Some(Step {
                tile,
                cell_m,
                cells,
            }) = found
            else {
                // The walk is over: level, unless the layer moved while it was walked.
                follow.next = None;
                follow.level_at = (follow.began_at == layer.revision()).then_some(follow.began_at);
                break;
            };
            // The bound holds before a tile is read, not after: a tile of the sheet reads
            // its ring (324 cells), and a loop that only stopped once over the bound read
            // twelve of them in a frame (4,045 cells). The first tile is read whatever its
            // size, so a frame always moves.
            if tiles_looked > 0 && cells_looked.saturating_add(cells.len()) > most_cells {
                break;
            }
            cells_looked = cells_looked.saturating_add(cells.len());
            tiles_looked = tiles_looked.saturating_add(1);
            self.runoff.cells_looked = self.runoff.cells_looked.saturating_add(cells.len() as u64);
            match tile_cut(cell_m, tile.sheet, cells) {
                None => self.drop_tile(tile),
                Some(cut) => {
                    // Level while nothing it draws moved by more than shows, measured
                    // against what it was made from.
                    let level = self.runoff.tiles.get(&tile).is_some_and(|drawn| {
                        drawn.signature.is_some() && !remakes(&drawn.cells, &cut.cells)
                    });
                    if level {
                        self.runoff.waiting.remove(&tile);
                    } else {
                        let since = self
                            .runoff
                            .waiting
                            .get(&tile)
                            .map_or(self.runoff.syncs, |waiting| waiting.since);
                        self.runoff
                            .waiting
                            .insert(tile, Waiting { since, cells: cut });
                    }
                }
            }
            follow.passed = Some(tile);
            follow.next = Some(TileKey {
                sheet: tile.sheet,
                at: [tile.at[0], tile.at[1].saturating_add(1)],
            });
        }
        self.runoff.follow = Some(follow);
    }

    /// Lets go of the tile `tile`: what it drew and what waited to be made of it.
    fn drop_tile(&mut self, tile: TileKey) {
        self.runoff.waiting.remove(&tile);
        if let Some(drawn) = self.runoff.tiles.remove(&tile) {
            self.free_tile(drawn);
        }
    }

    /// Lets go of every tile after `after` and before `before` in the order of their
    /// indices (`None`: from the first, to the last): the walk found no cell in them.
    fn drop_tiles_between(&mut self, after: Option<TileKey>, before: Option<TileKey>) {
        if let (Some(after), Some(before)) = (after, before)
            && after >= before
        {
            return;
        }
        let low = after.map_or(Bound::Unbounded, Bound::Excluded);
        let high = before.map_or(Bound::Unbounded, Bound::Excluded);
        let gone: BTreeSet<TileKey> = self
            .runoff
            .tiles
            .range((low, high))
            .map(|(tile, _)| *tile)
            .chain(
                self.runoff
                    .waiting
                    .range((low, high))
                    .map(|(tile, _)| *tile),
            )
            .collect();
        for tile in gone {
            self.drop_tile(tile);
        }
    }

    /// The tiles that stand, as (whether of the sheet, its place), with how many cells each
    /// draws as water: a measurement for tests.
    #[doc(hidden)]
    pub fn runoff_tiles_drawn(&self) -> Vec<(bool, [i64; 2], usize)> {
        self.runoff
            .tiles
            .iter()
            .map(|(tile, drawn)| (tile.sheet, tile.at, drawn.water_cells))
            .collect()
    }

    /// How many cells the tiles that stand draw as water, and how many as damp ground.
    pub fn runoff_cells_drawn(&self) -> (usize, usize) {
        self.runoff.tiles.values().fold((0, 0), |(water, damp), t| {
            (
                water.saturating_add(t.water_cells),
                damp.saturating_add(t.damp_cells),
            )
        })
    }

    /// How many meshes draw the water layer: for each tile in which something is drawn, one
    /// for the water and one per band of damp ground that has a cell (a tile's are the parts
    /// of one item of the renderer, drawn in that order).
    pub fn runoff_items(&self) -> usize {
        self.runoff.tiles.values().map(|t| t.meshes.len()).sum()
    }

    /// How many tiles of the water layer are out of date and wait to be made again, and one
    /// more while a layer handed since waits to be looked at or a layer that is followed is
    /// being walked: 0 when what is drawn is the layer as it was last handed or followed. A
    /// count for tests and measurements.
    pub fn runoff_tiles_waiting(&self) -> usize {
        let walking = self
            .runoff
            .follow
            .as_ref()
            .is_some_and(|follow| follow.next.is_some() || follow.level_at.is_none());
        self.runoff
            .waiting
            .len()
            .saturating_add(usize::from(self.runoff.dirty || walking))
    }

    /// How many tiles of the water layer were made since the renderer was made: a count for
    /// tests and measurements (AGENTS.md rule 18).
    pub fn runoff_tiles_made(&self) -> u64 {
        self.runoff.made
    }

    /// How many cells of the water layer the tiles made were made from, since the renderer
    /// was made: each was read with the ground under it.
    pub fn runoff_cells_read(&self) -> u64 {
        self.runoff.cells_read
    }

    /// How many heights were asked of the ground to make the tiles since the renderer was
    /// made: of the terrain's height field, and of the roads (raycasts). A count for the gate
    /// of rule 18: a tile's work is its cells, and a drape asks a height at every vertex.
    pub fn runoff_heights_asked(&self) -> crate::runoff::HeightAsks {
        self.runoff.heights
    }

    /// How many cells of the water layer were looked at since the renderer was made, to find
    /// which tiles draw and which changed: a look is cheaper than a read
    /// ([`Self::runoff_cells_read`]), and there are many more cells to look at than to draw.
    pub fn runoff_cells_looked(&self) -> u64 {
        self.runoff.cells_looked
    }

    /// How many triangles of the water layer were uploaded since the renderer was made.
    pub fn runoff_triangles_uploaded(&self) -> u64 {
        self.runoff.triangles
    }

    /// Puts every tile of the water layer out of date and leaves its items where they are:
    /// after a build of the scene (the ground and the roads under them may be others) and
    /// when the ruts are made again (the water is drawn after them).
    pub(super) fn unsettle_runoff(&mut self) {
        for tile in self.runoff.tiles.values_mut() {
            tile.signature = None;
        }
        self.runoff.roads = None;
        if let Some(follow) = self.runoff.follow.as_mut() {
            // A layer that is followed is walked again from its start.
            follow.next = None;
            follow.passed = None;
            follow.level_at = None;
            return;
        }
        self.runoff.dirty = !self.runoff.tiles.is_empty()
            || self.runoff.seen.is_some()
            || self.runoff.document.is_some();
    }

    /// Removes the item of a tile and its meshes.
    fn free_tile(&mut self, tile: TileDrawn) {
        if let Some(item) = tile.item {
            self.renderer.remove_item(item);
        }
        for mesh in tile.meshes {
            self.renderer.remove_mesh(mesh);
        }
    }

    /// Looks at the layer as it was last handed: the tiles in which nothing is drawn any
    /// more go, and those whose cells are not what they were made from wait to be made
    /// again, each since it first went out of date (a tile that still waited keeps its
    /// place).
    fn plan_runoff(&mut self) {
        self.runoff.dirty = false;
        let view = self
            .runoff
            .seen
            .clone()
            .or_else(|| self.runoff.document.clone())
            .filter(|view| !view.is_empty());
        let cut = view
            .as_deref()
            .map(crate::runoff::tiles)
            .unwrap_or_default();
        if let Some(view) = view.as_deref() {
            self.runoff.cell_m = view.cell_m;
            let sheet = view.sheet.as_ref().map_or(0, |sheet| sheet.cells.len());
            self.runoff.cells_looked = self
                .runoff
                .cells_looked
                .saturating_add((view.len() + sheet) as u64);
        }
        let gone: Vec<TileKey> = self
            .runoff
            .tiles
            .keys()
            .filter(|tile| !cut.contains_key(*tile))
            .copied()
            .collect();
        for tile in gone {
            if let Some(drawn) = self.runoff.tiles.remove(&tile) {
                self.free_tile(drawn);
            }
        }
        let now = self.runoff.syncs;
        let waited = std::mem::take(&mut self.runoff.waiting);
        for (tile, cells) in cut {
            let level = self
                .runoff
                .tiles
                .get(&tile)
                .is_some_and(|drawn| drawn.signature == Some(cells.signature));
            if level {
                continue;
            }
            let since = waited.get(&tile).map_or(now, |w| w.since);
            self.runoff.waiting.insert(tile, Waiting { since, cells });
        }
    }

    /// The material tile meshes of index `index` are drawn with: the bands of soaked ground
    /// in their order, the water after them.
    fn runoff_material(&mut self, index: usize) -> vc::MaterialId {
        let bands = crate::runoff::DAMP_ALPHAS.len();
        while self.runoff.materials.len() <= index {
            let next = self.runoff.materials.len();
            let material = if next < bands {
                crate::runoff::damp_material(next)
            } else {
                crate::runoff::water_material()
            };
            let id = self.renderer.add_material(&material);
            self.runoff.materials.push(id);
        }
        self.runoff
            .materials
            .get(index)
            .copied()
            .unwrap_or_else(|| self.renderer.add_material(&crate::runoff::water_material()))
    }

    /// Puts `meshes` in the place of what the tile `tile` drew: the soaked ground first, the
    /// water over it. A tile whose meshes are empty stands with no item.
    fn replace_tile(
        &mut self,
        tile: TileKey,
        cells: TileCells,
        meshes: &RunoffMeshes,
        problems: &mut Vec<String>,
    ) {
        let TileCells {
            signature,
            cells,
            cell_m: _,
            sheet: _,
        } = cells;
        if let Some(drawn) = self.runoff.tiles.remove(&tile) {
            self.free_tile(drawn);
        }
        let bands = crate::runoff::DAMP_ALPHAS.len();
        let mut uploaded = Vec::new();
        let mut parts = Vec::new();
        let sources = meshes
            .damp
            .iter()
            .enumerate()
            .map(|(band, mesh)| (band.min(bands), mesh))
            .chain([(bands, &meshes.water)]);
        for (index, mesh) in sources {
            if mesh.indices.is_empty() {
                continue;
            }
            match upload_mesh(&mut self.renderer, mesh) {
                Ok(id) => {
                    uploaded.push(id);
                    parts.push((id, self.runoff_material(index), f32::INFINITY));
                }
                Err(e) => {
                    let what = if index < bands {
                        format!("band {index} of the soaked ground")
                    } else {
                        "water on the ground".to_owned()
                    };
                    problems.push(format!(
                        "The {what} could not be uploaded, so it is not drawn: {e}."
                    ));
                }
            }
        }
        // One level of detail, never culled by distance: the parts are drawn in this order.
        let item = (!parts.is_empty()).then(|| {
            door::add_lod_item(
                &mut self.renderer,
                &self.instance_lists,
                &parts,
                &[Mat4::IDENTITY],
            )
        });
        self.runoff.made = self.runoff.made.saturating_add(1);
        self.runoff.triangles = self
            .runoff
            .triangles
            .saturating_add(meshes.triangles() as u64);
        self.runoff.tiles.insert(
            tile,
            TileDrawn {
                signature: Some(signature),
                cells,
                item,
                meshes: uploaded,
                water_cells: meshes.water_cells,
                damp_cells: meshes.damp_cells,
            },
        );
    }

    /// Brings the water layer level with what the host last handed, at a sync: looks at the
    /// layer when it is another ([`Self::plan_runoff`]) and makes out-of-date tiles again
    /// over `field`, the longest out of date first; all of them for a renderer that only
    /// makes pictures, and for one that draws live frames until
    /// [`REDRAW_CELLS_PER_SYNC`] cells were read, [`REDRAW_HEIGHTS_PER_SYNC`] heights asked or
    /// [`REDRAW_TRIANGLES_PER_SYNC`] triangles made (always one tile). Without a height field
    /// to lay them on the tiles wait for a sync that brings one. `world` is the mounted
    /// world, whose roads the layer lies on.
    pub(super) fn place_runoff(
        &mut self,
        world: &World,
        field: Option<&HeightField>,
        problems: &mut Vec<String>,
    ) {
        if !self.runoff.wants_work() {
            return;
        }
        self.runoff.syncs = self.runoff.syncs.saturating_add(1);
        // A layer handed while tiles still wait is looked at once they are made: looking at
        // a full layer costs in proportion to its cells, and under a long shower the
        // simulation hands another at every step. A layer that is gone is cheap, and goes
        // at once.
        let gone = self
            .runoff
            .seen
            .as_ref()
            .or(self.runoff.document.as_ref())
            .is_none_or(|view| view.is_empty());
        if self.runoff.follow.is_none()
            && self.runoff.dirty
            && (gone || self.runoff.waiting.is_empty())
        {
            self.plan_runoff();
        }
        if self.runoff.waiting.is_empty() {
            return;
        }
        let Some(field) = field else {
            return;
        };
        let road_ids = match self.runoff.roads.take() {
            Some(ids) => ids,
            None => world
                .entities()
                .filter(|e| e.road().is_some())
                .map(|e| e.id)
                .collect(),
        };
        let roads: Vec<(&Entity, &Road)> = road_ids
            .iter()
            .filter_map(|id| {
                let entity = world.entity(*id)?;
                Some((entity, entity.road()?))
            })
            .collect();
        // The nearest to the eye first: a film that comes under the viewer's feet late is
        // seen, one kilometres away is not. Of two as near, the longer out of date.
        let eye = self.view_eye;
        let away = |tile: TileKey, side_m: f64| -> u64 {
            let middle = |tile: i64| {
                let (first, last) = tile_span(tile);
                0.5 * (first as f64 + last as f64 + 1.0) * side_m
            };
            let (dx, dz) = (middle(tile.at[0]) - eye.x, middle(tile.at[1]) - eye.z);
            let squared = dx * dx + dz * dz;
            // A distance that is no number sorts last; the bits of a number that is not
            // negative order as the number does.
            if squared.is_finite() {
                squared.to_bits()
            } else {
                u64::MAX
            }
        };
        let mut order: Vec<(u64, u64, TileKey)> = self
            .runoff
            .waiting
            .iter()
            .map(|(tile, waiting)| (away(*tile, waiting.cells.cell_m), waiting.since, *tile))
            .collect();
        order.sort_unstable();
        let (budget, most_tiles, most_heights, most_triangles) = if self.runoff.live {
            (
                REDRAW_CELLS_PER_SYNC,
                REDRAW_TILES_PER_SYNC,
                REDRAW_HEIGHTS_PER_SYNC,
                REDRAW_TRIANGLES_PER_SYNC,
            )
        } else {
            (usize::MAX, usize::MAX, u64::MAX, usize::MAX)
        };
        let (mut read, mut triangles) = (0usize, 0usize);
        // What this thread asked before is not this sync's.
        let _ = crate::runoff::take_height_asks();
        let mut asked = HeightAsks::default();
        for (made, (_, _, tile)) in order.into_iter().enumerate() {
            if read >= budget
                || made >= most_tiles
                || asked.all() >= most_heights
                || triangles >= most_triangles
            {
                break;
            }
            let Some(waiting) = self.runoff.waiting.remove(&tile) else {
                continue;
            };
            read = read.saturating_add(waiting.cells.cells.len());
            self.runoff.cells_read = self
                .runoff
                .cells_read
                .saturating_add(waiting.cells.cells.len() as u64);
            let meshes = crate::runoff::tile_meshes(tile.at, &waiting.cells, field, &roads);
            asked = asked.plus(crate::runoff::take_height_asks());
            triangles = triangles.saturating_add(meshes.triangles());
            self.replace_tile(tile, waiting.cells, &meshes, problems);
        }
        drop(roads);
        self.runoff.heights = self.runoff.heights.plus(asked);
        self.runoff.roads = Some(road_ids);
    }
}

/// The first tile of the walk: the layer's, the first of the order of the keys.
fn first_tile() -> TileKey {
    TileKey {
        sheet: false,
        at: [i64::MIN, i64::MIN],
    }
}

/// One step of the walk: the tile looked at, the side of its cells, and the cells its meshes
/// read.
struct Step {
    tile: TileKey,
    cell_m: f64,
    cells: Vec<gamecraft_sim::RunoffViewCell>,
}

/// The tile at or after `from` in which the layer or the sheet holds a cell, with the cells
/// its meshes read: the layer's tiles first, in the order of the tiles' indices, then the
/// sheet's, a fixed square of them ([`gamecraft_sim::Runoff::sheet_span`]). `None` when no
/// tile after `from` holds one.
fn next_walking(layer: &gamecraft_sim::Runoff, from: TileKey) -> Option<Step> {
    if from.sheet {
        return next_sheet_tile(layer, from.at);
    }
    if let Some(tile) = next_tile(layer, from.at) {
        return Some(Step {
            tile: TileKey {
                sheet: false,
                at: tile,
            },
            cell_m: layer.cell_m(),
            cells: cells_read_by(layer, tile),
        });
    }
    // The layer's tiles are done: on to the sheet's, from its first.
    next_sheet_tile(layer, [i64::MIN, i64::MIN])
}

/// The tile of the sheet's grid at or after `from` (the first when `from` is the least), with
/// the cells its meshes read; `None` past the sheet's last tile or where the map has none.
/// The order of the tiles is [`next_sheet_at`]'s.
fn next_sheet_tile(layer: &gamecraft_sim::Runoff, from: [i64; 2]) -> Option<Step> {
    let (first, side) = layer.sheet_span()?;
    let last = [
        first[0].saturating_add(side as i64 - 1),
        first[1].saturating_add(side as i64 - 1),
    ];
    let at = next_sheet_at(tile_of(first), tile_of(last), from)?;
    Some(Step {
        tile: TileKey { sheet: true, at },
        cell_m: layer.sheet_cell_m().unwrap_or(layer.cell_m()),
        cells: sheet_cells_read_by(layer, at),
    })
}

/// The tile at or after `from` of the sheet's square of tiles, from `first_tile` to
/// `last_tile` on each axis (the cells of a sheet start and end anywhere in a tile, so the
/// square is as many tiles as those two span), in the order of their indices (along a column
/// of tiles, then the next column). A `from` before the square on either axis starts at the
/// square's first tile on that axis, whatever its other coordinate: one left of the square
/// with a z inside it starts at the first row of the first column, not at that z. A `from`
/// past the last row of its column is the first row of the column after it; one past the
/// last column is none.
fn next_sheet_at(first_tile: [i64; 2], last_tile: [i64; 2], from: [i64; 2]) -> Option<[i64; 2]> {
    let per_x = last_tile[0].saturating_sub(first_tile[0]).saturating_add(1);
    let per_z = last_tile[1].saturating_sub(first_tile[1]).saturating_add(1);
    let in_x = from[0].saturating_sub(first_tile[0]);
    let in_z = from[1].saturating_sub(first_tile[1]);
    let (col, row) = match (in_x < 0, in_z < 0) {
        // Left of the square: its first tile, whatever the row asked for.
        (true, _) => (0, 0),
        // Inside or right of it in x, above it in z: the first row of that column.
        (false, true) => (in_x, 0),
        // Inside both: that tile; past the last row: the next column's first row.
        (false, false) => {
            if in_z >= per_z {
                (in_x.checked_add(1)?, 0)
            } else {
                (in_x, in_z)
            }
        }
    };
    (col < per_x).then(|| [first_tile[0] + col, first_tile[1] + row])
}

/// The cells of the sheet that the meshes of the tile `tile` of its grid read, as they stand:
/// those of the tile and of the ring of cells around it, in the order of their index.
fn sheet_cells_read_by(
    layer: &gamecraft_sim::Runoff,
    tile: [i64; 2],
) -> Vec<gamecraft_sim::RunoffViewCell> {
    let (first_x, last_x) = tile_span(tile[0]);
    let (first_z, last_z) = tile_span(tile[1]);
    layer
        .sheet_read_between(
            [first_x.saturating_sub(1), first_z.saturating_sub(1)],
            [last_x.saturating_add(1), last_z.saturating_add(1)],
        )
        .map(|read| gamecraft_sim::RunoffViewCell {
            cell: read.cell,
            level_m: read.level_m,
            depth_m: read.depth_m,
            wetness: read.wetness,
            relief_m: read.relief_m,
        })
        .collect()
}

/// The first tile at or after `from`, in the order of the tiles' indices, in which the
/// layer holds a cell: found by lookups in the layer, a fixed number of them however many
/// cells it holds. `None` when no tile after `from` holds one.
fn next_tile(layer: &gamecraft_sim::Runoff, from: [i64; 2]) -> Option<[i64; 2]> {
    let mut from = from;
    // The column of tiles of `from`, and the first column after it that holds a cell.
    for _ in 0..2 {
        if let Some(found) = next_tile_in_column(layer, from) {
            return Some(found);
        }
        let (_, last) = tile_span(from[0]);
        let after = last.checked_add(1)?;
        let cell = layer
            .read_between([after, i64::MIN], [i64::MAX, i64::MAX])
            .next()?;
        from = [tile_of(cell.cell)[0], i64::MIN];
    }
    None
}

/// The first tile of the column of tiles `from[0]`, from the row `from[1]` on, in which the
/// layer holds a cell.
fn next_tile_in_column(layer: &gamecraft_sim::Runoff, from: [i64; 2]) -> Option<[i64; 2]> {
    let (first_x, last_x) = tile_span(from[0]);
    let (first_z, _) = tile_span(from[1]);
    (first_x..=last_x)
        .filter_map(|x| {
            layer
                .read_between([x, first_z], [x, i64::MAX])
                .next()
                .map(|cell| cell.cell[1])
        })
        .min()
        .map(|z| [from[0], tile_of([0, z])[1]])
}

/// The cells of the layer that the meshes of the tile `tile` read, as they stand: those of
/// the tile and of the ring of cells around it, in the order of their index.
fn cells_read_by(
    layer: &gamecraft_sim::Runoff,
    tile: [i64; 2],
) -> Vec<gamecraft_sim::RunoffViewCell> {
    let (first_x, last_x) = tile_span(tile[0]);
    let (first_z, last_z) = tile_span(tile[1]);
    let (low_z, high_z) = (first_z.saturating_sub(1), last_z.saturating_add(1));
    let side = usize::try_from(TILE_CELLS.saturating_add(2)).unwrap_or(0);
    let mut cells = Vec::with_capacity(side.saturating_mul(side));
    for x in first_x.saturating_sub(1)..=last_x.saturating_add(1) {
        cells.extend(layer.read_between([x, low_z], [x, high_z]).map(|read| {
            gamecraft_sim::RunoffViewCell {
                cell: read.cell,
                level_m: read.level_m,
                depth_m: read.depth_m,
                wetness: read.wetness,
                relief_m: read.relief_m,
            }
        }));
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::{next_sheet_at, tile_of};

    /// The walk over the sheet's tiles visits every tile of the square exactly once, in the
    /// order of their indices, and then gives none: from the least possible `from`, asking
    /// again from just past each answer (the row after it, as the walk does), and at most as
    /// many asks as there are tiles (a walk that is given the same tile again and again hangs
    /// a frame: the 37c5328 one gave a column's last tile for ever). A `from` left of the
    /// square starts at the square's first tile whatever its row; one right of it, or above or
    /// under it on the same column, is where the walk goes next. The square spans the first
    /// cell's tile to the last cell's: a sheet's cells end anywhere in a tile, and a walk of
    /// eight tiles to a side over 128 cells from -64 never drew the last eight cells of a row
    /// or column, a dry strip of 128 m along two sides of every map with a sheet.
    #[test]
    fn the_walk_over_the_sheet_s_tiles_visits_each_once_in_order_and_then_none() {
        // A sheet of 128 cells from cell -64 (2 km on 16 m): the cells end at 63, in tile 4,
        // so the square is -4 to 4 on each axis, nine to a side.
        let first = [-64, -64];
        let side = 128usize;
        let first_tile = tile_of(first);
        let last_tile = tile_of([first[0] + side as i64 - 1, first[1] + side as i64 - 1]);
        assert_eq!(first_tile, [-4, -4]);
        assert_eq!(last_tile, [4, 4]);
        let tiles = 81usize;
        let mut from = [i64::MIN, i64::MIN];
        let mut visited = Vec::new();
        let most_asks = tiles + 1;
        for _ in 0..most_asks {
            let Some(at) = next_sheet_at(first_tile, last_tile, from) else {
                break;
            };
            visited.push(at);
            from = [at[0], at[1].saturating_add(1)];
        }
        assert!(
            visited.len() < most_asks,
            "the walk asks more than its {tiles} tiles: it is given a tile again ({visited:?})",
        );
        let expected: Vec<[i64; 2]> = (-4..=4)
            .flat_map(|x| (-4..=4).map(move |z| [x, z]))
            .collect();
        assert_eq!(visited, expected, "every tile once, in order");
        assert_eq!(visited.len(), 81);
        // Left of the square, with a row inside it: the first tile, not that row.
        assert_eq!(
            next_sheet_at(first_tile, last_tile, [-5, 2]),
            Some([-4, -4])
        );
        // Right of the square: none, whatever the row.
        assert_eq!(next_sheet_at(first_tile, last_tile, [5, -4]), None);
        assert_eq!(next_sheet_at(first_tile, last_tile, [i64::MAX, 0]), None);
        // Above the square on a column inside it: that column's first row.
        assert_eq!(
            next_sheet_at(first_tile, last_tile, [0, i64::MIN]),
            Some([0, -4])
        );
        // Under the square on a column inside it: the next column's first row.
        assert_eq!(next_sheet_at(first_tile, last_tile, [0, 5]), Some([1, -4]));
        // The last tile's row after: the end.
        assert_eq!(next_sheet_at(first_tile, last_tile, [4, 5]), None);
    }
}
