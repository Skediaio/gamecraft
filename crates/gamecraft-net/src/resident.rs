//! A client's resident set (`docs/design/streaming.md`, *A client's resident set*): the
//! records a server keeps a seat of the entities that do not move, by the cells they stand
//! in, and the agreement of that rule with the relevancy of the entities that move
//! (`docs/design/networking.md`, *Relevancy*).
//!
//! A client of a network session does not hold the whole static document: the server tells it
//! its resident cells (`message::ResidentCells`, by [`Residency`], the streamer's rule round
//! the seat's view points) and sends the records of the entities standing in a cell when it
//! enters; a cell that leaves takes its records. Which cell an entity stands in is
//! [`standing_cell`]: that of its root, as a project's cell files keep a prefab instance
//! together, so the records a host loads from the files round a view and those a server sends
//! for the same cells are the same.
//!
//! Relevancy and residency are checked together ([`check_agreement`]): an entity is relevant
//! to a seat within `enter_m` of a view point until `leave_m` of all of them, and a cell is
//! resident within `radius_m` of a view point until `radius_m + band_m` of all of them, so
//! with `enter_m <= radius_m` and `leave_m <= radius_m + band_m` a mover the client is shown
//! always stands on ground its document holds.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_project::cells::Cell;
use gamecraft_project::streaming::{Residency, StreamingSettings};
use gamecraft_world::limits::MAX_HIERARCHY_DEPTH;
use gamecraft_world::{Entity, EntityId, World};

use crate::NetError;
use crate::server::ServerConfig;

/// The cell an entity stands in, on the grid of cells `cell_m` metres on a side: the cell of
/// its root on the ground (the entity at the top of its chain of parents: the children of a
/// prefab instance go with their instance), or of the container it is in when it sits in a
/// slot (an item in a slot is where its container is, and a container that is itself carried
/// goes with its own root). A parent or a container the world does not hold ends the chain,
/// and no chain is walked further than [`MAX_HIERARCHY_DEPTH`], so a loop in a bad file is no
/// problem. A position that is not a number counts as 0, as a cell file's index does.
pub fn standing_cell(world: &World, entity: &Entity, cell_m: f64) -> Cell {
    let top = root_of(world, entity);
    Cell::of(top.position[0], top.position[2], cell_m)
}

/// The entity `entity` stands with: its container when it sits in a slot, else its parent,
/// and so up to [`MAX_HIERARCHY_DEPTH`] levels.
fn root_of<'a>(world: &'a World, entity: &'a Entity) -> &'a Entity {
    let mut top = entity;
    for _ in 0..MAX_HIERARCHY_DEPTH {
        let up = world
            .container_of(top.id)
            .or(top.parent)
            .and_then(|id| world.entity(id));
        match up {
            Some(up) => top = up,
            None => break,
        }
    }
    top
}

/// The entities that do not move, by the cell each stands in: what a server sends a seat when
/// a cell of its resident set enters. Made with one walk of the world, then kept by what
/// changed ([`Standing::reindex`]). An item in a slot stands where its container does, so it
/// is indexed again whenever its container is.
#[derive(Clone, Debug, Default)]
pub struct Standing {
    by_cell: BTreeMap<Cell, Vec<EntityId>>,
    cells_of: BTreeMap<EntityId, Cell>,
    /// The items each entity held in its slots when it was indexed: what is indexed again
    /// with it, also when it is gone.
    held: BTreeMap<EntityId, Vec<EntityId>>,
}

impl Standing {
    /// Every entity of `world` that is not in `movers`, by the cell it stands in. One walk.
    pub fn of(world: &World, movers: &BTreeSet<EntityId>, cell_m: f64) -> Standing {
        let mut standing = Standing::default();
        for entity in world.entities() {
            // What sits in a slot of a mover goes with the mover, and is no static.
            if movers.contains(&entity.id) || movers.contains(&root_of(world, entity).id) {
                continue;
            }
            let cell = standing_cell(world, entity, cell_m);
            standing.by_cell.entry(cell).or_default().push(entity.id);
            standing.cells_of.insert(entity.id, cell);
            if let Some(container) = entity.container() {
                let items: Vec<EntityId> = container
                    .slots
                    .iter()
                    .flat_map(|slot| slot.items.iter().copied())
                    .collect();
                if !items.is_empty() {
                    standing.held.insert(entity.id, items);
                }
            }
        }
        // Ids come in the world's order; a cell lists them in id order.
        for ids in standing.by_cell.values_mut() {
            ids.sort_unstable();
        }
        standing
    }

    /// The entity `id` and the items in its slots are as `world` has them now: not there, a
    /// mover, or standing in a cell (perhaps another than before).
    pub fn set(&mut self, world: &World, id: EntityId, mover: bool, cell_m: f64) {
        self.reindex(world, id, mover, cell_m);
    }

    /// `id` and, level under level (at most [`MAX_HIERARCHY_DEPTH`]), what sits in the slots
    /// of each: not there or a mover goes out of the index, and so does what sits in a slot
    /// of a mover; the others stand where [`standing_cell`] says. What a gone entity held is
    /// known from the last time it was indexed.
    pub fn reindex(&mut self, world: &World, id: EntityId, mover: bool, cell_m: f64) {
        let mut level = vec![(id, mover)];
        for _ in 0..MAX_HIERARCHY_DEPTH {
            if level.is_empty() {
                return;
            }
            let mut below = Vec::new();
            let mut moved: BTreeSet<Cell> = BTreeSet::new();
            for (id, mover) in level {
                self.remove(id);
                let mut held = self.held.remove(&id).unwrap_or_default();
                if let Some(entity) = world.entity(id) {
                    if !mover {
                        let cell = standing_cell(world, entity, cell_m);
                        self.by_cell.entry(cell).or_default().push(id);
                        self.cells_of.insert(id, cell);
                        moved.insert(cell);
                    }
                    if let Some(container) = entity.container() {
                        held = container
                            .slots
                            .iter()
                            .flat_map(|slot| slot.items.iter().copied())
                            .collect();
                    }
                    if !held.is_empty() {
                        self.held.insert(id, held.clone());
                    }
                }
                below.extend(held.into_iter().map(|item| (item, mover)));
            }
            for cell in moved {
                if let Some(ids) = self.by_cell.get_mut(&cell) {
                    ids.sort_unstable();
                }
            }
            level = below;
        }
    }

    /// The entity `id` is gone.
    pub fn remove(&mut self, id: EntityId) {
        if let Some(cell) = self.cells_of.remove(&id)
            && let Some(ids) = self.by_cell.get_mut(&cell)
        {
            ids.retain(|other| *other != id);
            if ids.is_empty() {
                self.by_cell.remove(&cell);
            }
        }
    }

    /// The entities standing in `cell`, in id order.
    pub fn in_cell(&self, cell: Cell) -> &[EntityId] {
        self.by_cell.get(&cell).map_or(&[], Vec::as_slice)
    }

    /// The cell `id` stands in; `None` for a mover or an entity not standing anywhere.
    pub fn cell_of(&self, id: EntityId) -> Option<Cell> {
        self.cells_of.get(&id).copied()
    }
}

/// Whether the relevancy of the replication and the residency of the cells agree, so that a
/// mover relevant to a seat stands in a cell resident to it: `enter_m` is within `radius_m`
/// and `leave_m` within `radius_m + band_m`. The error names both rules and what to use.
pub fn check_agreement(
    replication: &ServerConfig,
    residency: &StreamingSettings,
) -> Result<(), NetError> {
    let far = replication.enter_m > residency.radius_m;
    let thin = replication.leave_m > residency.radius_m + residency.band_m;
    if !far && !thin {
        return Ok(());
    }
    let StreamingSettings {
        radius_m,
        band_m,
        cell_m,
        ..
    } = residency;
    Err(NetError::Config {
        field: "radius_m",
        detail: format!(
            "an entity the replication shows a seat beyond its resident cells would stand on \
             ground that seat does not hold: enter_m {} exceeds radius_m {radius_m}, or leave_m \
             {} exceeds radius_m + band_m ({}) (cell_m {cell_m}); widen the residency with \
             NetServer::with_residency (radius_m at least {}, band_m at least {}) or bring the \
             relevancy closer",
            replication.enter_m,
            replication.leave_m,
            radius_m + band_m,
            replication.enter_m,
            replication.leave_m - replication.enter_m,
        ),
    })
}

/// The cells the client is sent when they change: all of them, in order.
pub fn resident_cells(residency: &Residency, drop_rest: bool) -> crate::ResidentCells {
    crate::ResidentCells {
        cell_m: residency.settings().cell_m,
        cells: residency.resident().iter().copied().collect(),
        drop_rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerConfig as Replication;
    use crate::session::moving;
    use gamecraft_world::{Character, Component, EntityDraft, Shape, ShapeKind};

    fn post(world: &mut World, name: &str, at: [f64; 3]) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                ..EntityDraft::default()
            })
            .unwrap()
    }

    fn solid(world: &mut World, name: &str, at: [f64; 3], parent: Option<EntityId>) -> EntityId {
        let draft = EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0; 3],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        };
        match parent {
            None => world.add_entity(draft).unwrap(),
            Some(parent) => world.add_entity_under(draft, parent).unwrap(),
        }
    }

    fn cell(x: i32, z: i32) -> Cell {
        Cell { x, z }
    }

    #[test]
    fn an_entity_stands_in_the_cell_of_its_root_and_an_item_in_that_of_its_container() {
        let mut world = World::new("cells", 3);
        // A shed of 64 m cells, its root at x 10 (cell 0) and a door 70 m east (cell 1):
        // the door goes with the shed.
        let shed = solid(&mut world, "shed", [10.0, 0.0, 10.0], None);
        let door = solid(&mut world, "door", [80.0, 1.0, 10.0], Some(shed));
        let loose = solid(&mut world, "loose", [80.0, 1.0, 80.0], None);
        assert_eq!(
            standing_cell(&world, world.entity(door).unwrap(), 64.0),
            cell(0, 0)
        );
        assert_eq!(
            standing_cell(&world, world.entity(shed).unwrap(), 64.0),
            cell(0, 0)
        );
        assert_eq!(
            standing_cell(&world, world.entity(loose).unwrap(), 64.0),
            cell(1, 1)
        );
        // An item in a slot stands where its container is.
        let locker = world
            .add_entity(EntityDraft {
                name: "locker".into(),
                position: [500.0, 0.0, 10.0],
                components: vec![
                    serde_json::from_value(serde_json::json!({
                        "type": "container",
                        "slots": [{"name": "shelf"}]
                    }))
                    .unwrap(),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let torch = world
            .add_entity(EntityDraft {
                name: "torch".into(),
                position: [10.0, 0.0, 10.0],
                components: vec![
                    serde_json::from_value(serde_json::json!({
                        "type": "item",
                        "mass_kg": 0.2,
                        "volume_l": 0.3,
                        "tags": ["torch"]
                    }))
                    .unwrap(),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        assert_eq!(
            standing_cell(&world, world.entity(torch).unwrap(), 64.0),
            cell(0, 0)
        );
        world.stow(torch, locker, "shelf").unwrap();
        assert_eq!(
            standing_cell(&world, world.entity(torch).unwrap(), 64.0),
            cell(7, 0)
        );
        // A container the world does not hold ends the chain: the item stands where it is.
        let part = world.view_keeping(&mut |e| e.id != locker);
        assert_eq!(
            standing_cell(&part, part.entity(torch).unwrap(), 64.0),
            cell(0, 0),
            "a container the world does not hold ends the chain"
        );
        // A position that is not a number counts as 0.
        world.entity_mut(loose).unwrap().position = [f64::NAN, 0.0, f64::INFINITY];
        assert_eq!(
            standing_cell(&world, world.entity(loose).unwrap(), 64.0),
            cell(0, 0)
        );
        // A parent the world does not hold ends the chain: the door stands where it is.
        let part = world.view_keeping(&mut |e| e.id != shed);
        assert_eq!(
            standing_cell(&part, part.entity(door).unwrap(), 64.0),
            cell(1, 0)
        );
        // Every link of a chain as deep as the world allows stands with its root.
        let mut chain = World::new("chain", 1);
        let root = solid(&mut chain, "root", [1.0, 0.0, 0.0], None);
        let mut top = root;
        for level in 1..8 {
            // A child's position is where it stands in its parent's frame.
            top = solid(&mut chain, "link", [100.0, 0.0, 0.0], Some(top));
            assert_eq!(
                standing_cell(&chain, chain.entity(top).unwrap(), 64.0),
                cell(0, 0),
                "{level} levels up"
            );
        }
    }

    #[test]
    fn the_standing_entities_are_listed_by_cell_and_follow_their_changes() {
        let mut world = World::new("cells", 3);
        let a = post(&mut world, "a", [10.0, 0.0, 10.0]);
        let b = post(&mut world, "b", [70.0, 0.0, 10.0]);
        let walker = post(&mut world, "walker", [12.0, 0.0, 10.0]);
        world
            .entity_mut(walker)
            .unwrap()
            .components
            .push(Component::Character(Character::default()));
        let movers = moving(&world);
        let mut standing = Standing::of(&world, &movers, 64.0);
        assert_eq!(standing.in_cell(cell(0, 0)), &[a][..]);
        assert_eq!(standing.in_cell(cell(1, 0)), &[b][..]);
        assert_eq!(
            standing.cell_of(walker),
            None,
            "a mover stands nowhere here"
        );
        assert!(standing.in_cell(cell(5, 5)).is_empty());
        // `a` moves to the next cell; `b` becomes a mover; `a` then is removed.
        world.entity_mut(a).unwrap().position = [70.0, 0.0, 10.0];
        standing.set(&world, a, false, 64.0);
        assert_eq!(standing.in_cell(cell(0, 0)), &[]);
        assert_eq!(standing.in_cell(cell(1, 0)), &[a, b][..]);
        world
            .entity_mut(b)
            .unwrap()
            .components
            .push(Component::Character(Character::default()));
        standing.set(&world, b, true, 64.0);
        assert_eq!(standing.in_cell(cell(1, 0)), &[a][..]);
        standing.set(&world, b, false, 64.0);
        assert_eq!(standing.in_cell(cell(1, 0)), &[a, b][..]);
        standing.remove(a);
        assert_eq!(standing.in_cell(cell(1, 0)), &[b][..]);
        assert_eq!(standing.cell_of(a), None);
        // An entity the world does not hold stands nowhere.
        let mut empty = World::new("empty", 1);
        empty.remove_entity(b);
        standing.set(&empty, b, false, 64.0);
        assert!(standing.in_cell(cell(1, 0)).is_empty());
    }

    #[test]
    fn the_items_of_a_container_are_indexed_again_with_it() {
        let mut world = World::new("cells", 1);
        let locker = world
            .add_entity(EntityDraft {
                name: "locker".into(),
                position: [500.0, 0.0, 10.0],
                components: vec![
                    serde_json::from_value(serde_json::json!({
                        "type": "container",
                        "slots": [{"name": "shelf"}]
                    }))
                    .unwrap(),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let torch = world
            .add_entity(EntityDraft {
                name: "torch".into(),
                position: [10.0, 0.0, 10.0],
                components: vec![
                    serde_json::from_value(serde_json::json!({
                        "type": "item", "mass_kg": 0.2, "volume_l": 0.3, "tags": ["torch"]
                    }))
                    .unwrap(),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.stow(torch, locker, "shelf").unwrap();
        let mut standing = Standing::of(&world, &moving(&world), 64.0);
        assert_eq!(standing.in_cell(cell(7, 0)), &[locker, torch][..]);
        // The locker is carried elsewhere: told of it, the index moves what it holds too.
        world.entity_mut(locker).unwrap().position = [10.0, 0.0, 500.0];
        standing.set(&world, locker, false, 64.0);
        assert_eq!(standing.cell_of(locker), Some(cell(0, 7)));
        assert_eq!(standing.cell_of(torch), Some(cell(0, 7)));
        assert!(standing.in_cell(cell(7, 0)).is_empty());
        // A locker that moves is no static, and neither is what sits in it.
        world
            .entity_mut(locker)
            .unwrap()
            .components
            .push(Component::Character(Character::default()));
        standing.set(&world, locker, true, 64.0);
        assert_eq!(standing.cell_of(locker), None);
        assert_eq!(standing.cell_of(torch), None);
        standing.set(&world, locker, false, 64.0);
        assert_eq!(standing.cell_of(torch), Some(cell(0, 7)));
        // Told of a locker that is gone, the index forgets it and its items.
        let mut gone = world.clone();
        gone.remove_entity(locker);
        standing.set(&gone, locker, false, 64.0);
        assert_eq!(standing.cell_of(locker), None);
        assert_eq!(standing.cell_of(torch), None);
        assert!(standing.in_cell(cell(0, 7)).is_empty());
    }

    #[test]
    fn relevancy_and_residency_are_refused_together_when_a_relevant_mover_would_stand_outside() {
        let default = StreamingSettings::default();
        assert!(check_agreement(&Replication::default(), &default).is_ok());
        let far = Replication {
            enter_m: 2_500.0,
            leave_m: 2_600.0,
            ..Replication::default()
        };
        let error = check_agreement(&far, &default).unwrap_err();
        assert!(
            matches!(&error, NetError::Config { field, .. } if *field == "radius_m"),
            "{error:?}"
        );
        let text = error.to_string();
        for part in ["enter_m", "leave_m", "radius_m", "band_m"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        // The radius reaches the entering distance but its band does not reach the leaving.
        let short = StreamingSettings {
            radius_m: 1_000.0,
            band_m: 50.0,
            ..StreamingSettings::default()
        };
        let error = check_agreement(&Replication::default(), &short).unwrap_err();
        assert!(error.to_string().contains("leave_m"), "{error}");
        let enough = StreamingSettings {
            radius_m: 1_000.0,
            band_m: 100.0,
            ..StreamingSettings::default()
        };
        assert!(check_agreement(&Replication::default(), &enough).is_ok());
    }

    #[test]
    fn the_cells_of_a_residency_are_sent_whole_in_order() {
        let mut residency = Residency::new(StreamingSettings {
            radius_m: 100.0,
            band_m: 0.0,
            cell_m: 64.0,
            ..StreamingSettings::default()
        })
        .unwrap();
        residency.update(&[[100.0, 0.0, 100.0]]);
        let cells = resident_cells(&residency, true);
        assert_eq!(cells.cell_m, 64.0);
        assert!(cells.drop_rest);
        assert_eq!(
            cells.cells,
            residency.resident().iter().copied().collect::<Vec<_>>()
        );
        assert!(cells.cells.len() >= 4 && cells.cells.contains(&cell(1, 1)));
    }
}
