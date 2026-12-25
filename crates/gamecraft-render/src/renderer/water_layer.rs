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
//!   tiles again in the order they went out of date, at most
//!   [`crate::runoff::REDRAW_CELLS_PER_SYNC`] cells of them a sync; what waits keeps the
//!   meshes it has, and a layer handed meanwhile is looked at once they are made (looking at
//!   a full layer is itself work in proportion to its cells). A renderer that only makes
//!   pictures makes every tile at once, so a picture is always of the whole layer.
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
use crate::runoff::{REDRAW_CELLS_PER_SYNC, RunoffMeshes, TileCells};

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
    /// The tiles that stand, each with its items.
    tiles: BTreeMap<[i64; 2], TileDrawn>,
    /// The tiles that are out of date, each with the cells to make it from.
    waiting: BTreeMap<[i64; 2], Waiting>,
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
}

impl RunoffDrawn {
    /// Whether a sync has anything to do for the layer.
    pub(super) fn wants_work(&self) -> bool {
        self.dirty || !self.waiting.is_empty()
    }
}

/// A tile as it stands: what its meshes were made from, and its item with its meshes.
struct TileDrawn {
    /// The signature of the cells it was made from ([`TileCells::signature`]); `None` once
    /// the ground or the ruts under it changed, so it is made again whatever its cells say.
    signature: Option<u64>,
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
    /// The sync at which it went out of date: the longest wait is served first.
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

    /// Hands the water of a running world as its simulation holds it, or `None` while nothing
    /// runs ([`Self::set_runoff`]): what a host that draws live frames calls each frame. The
    /// layer's view is a copy of every cell, so it is asked for only when the layer is not
    /// the one last handed or moved since: another layer at the same revision (a game begun
    /// again, another world, a save loaded, a simulation put back) is another layer
    /// ([`gamecraft_sim::RunoffOrigin`]).
    pub fn follow_runoff(&mut self, layer: Option<&gamecraft_sim::Runoff>) {
        let Some(layer) = layer.filter(|layer| !layer.is_empty()) else {
            self.set_runoff(None);
            return;
        };
        let seen = self.runoff.seen.as_ref().is_some_and(|view| {
            view.origin.is(layer.origin()) && view.revision == layer.revision()
        });
        if !seen {
            self.set_runoff(layer.view());
        }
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
    /// more while a layer handed since waits to be looked at: 0 when what is drawn is the
    /// layer as it was last handed. A count for tests and measurements.
    pub fn runoff_tiles_waiting(&self) -> usize {
        self.runoff
            .waiting
            .len()
            .saturating_add(usize::from(self.runoff.dirty))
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
        }
        let gone: Vec<[i64; 2]> = self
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
        tile: [i64; 2],
        signature: u64,
        meshes: &RunoffMeshes,
        problems: &mut Vec<String>,
    ) {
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
        let item =
            (!parts.is_empty()).then(|| self.renderer.add_lod_item(&parts, &[Mat4::IDENTITY]));
        self.runoff.made = self.runoff.made.saturating_add(1);
        self.runoff.triangles = self
            .runoff
            .triangles
            .saturating_add(meshes.triangles() as u64);
        self.runoff.tiles.insert(
            tile,
            TileDrawn {
                signature: Some(signature),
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
    /// [`REDRAW_CELLS_PER_SYNC`] cells were read (always one tile). Without a height field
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
        if self.runoff.dirty && (gone || self.runoff.waiting.is_empty()) {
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
        let mut order: Vec<(u64, [i64; 2])> = self
            .runoff
            .waiting
            .iter()
            .map(|(tile, waiting)| (waiting.since, *tile))
            .collect();
        order.sort_unstable();
        let budget = if self.runoff.live {
            REDRAW_CELLS_PER_SYNC
        } else {
            usize::MAX
        };
        let cell_m = self.runoff.cell_m;
        let mut read = 0usize;
        for (_, tile) in order {
            if read >= budget {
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
            let meshes = crate::runoff::tile_meshes(tile, &waiting.cells, cell_m, field, &roads);
            self.replace_tile(tile, waiting.cells.signature, &meshes, problems);
        }
        drop(roads);
        self.runoff.roads = Some(road_ids);
    }
}
