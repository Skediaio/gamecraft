//! What a simulation derives from the world at a take-over, shared by the copies of it.
//!
//! A [`Sim`](crate::Sim) derives from the world whenever it takes one over, whole or as what
//! a change touched ([`Sim::replace_world`](crate::Sim::replace_world)): the characters, the
//! things a looker sees, the entities with health, a team, a task or a weapon slot, the
//! rigid bodies and the fixed colliders, the solids, the water, the spatial index, the
//! children, the zones and the interactables. On a town of 300 000 entities nearly every
//! entity is in one of them, and between two take-overs few of them change at all (the
//! index, for what moves).
//!
//! Each is a [`Derived<T>`], shared by the copies of a simulation: a copy is a pointer a
//! list, and a list is copied only when a simulation that shares it changes something in it
//! ([`Derived::own`], copy-on-write). A copy of a simulation is made often: a peer of the
//! rollback mode keeps two of every tick it steps, the snapshot its command takes and the one
//! the ring keeps (`gamecraft-engine`'s `rollback`), a client's predictor keeps one after
//! every tick (`gamecraft-net`'s `Predictor`), the transaction a host runs a request in keeps
//! one until the request ends (every request of the CLI, of MCP and of `serve`: one command
//! or an atomic batch), and a turn-based world keeps the ends of its turns. A list is made
//! a simulation's own only where something changes in it: a listed take-over leaves every
//! list it does not touch shared.
//!
//! What the copies copied is counted here, in elements ([`copied_elements`]), and how many
//! copies were made ([`sim_copies`]): numbers a machine can check, for tests that assert a
//! copy, a tick or a frame costs work in proportion to what changed (AGENTS.md rule 18).
//! Neither count is part of any state.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use gamecraft_world::{EntityId, LayerTable};

use crate::events::Watch;
use crate::index::SpatialIndex;
use crate::solid::Fixed;
use crate::water::Waters;

thread_local! {
    /// Copies of a simulation made on this thread.
    static SIM_COPIES: Cell<u64> = const { Cell::new(0) };
    /// Elements of what a simulation derives that copies copied on this thread.
    static COPIED_ELEMENTS: Cell<u64> = const { Cell::new(0) };
}

/// How many copies of a simulation were made on this thread since it started (every
/// `Clone` of a [`Sim`], by whatever makes one): a measure for tests that assert a frame or
/// a tick makes no more copies than it must (AGENTS.md rule 18). It never affects a
/// simulation and is not part of any state.
pub fn sim_copies() -> u64 {
    SIM_COPIES.with(Cell::get)
}

/// How many elements of what simulations derive from the world were copied on this thread
/// since it started: by a copy of a simulation that copied a list whole, and by a simulation
/// that made a list it shared with its copies its own. A number a test compares with what
/// changed (AGENTS.md rule 18). It never affects a simulation and is not part of any state.
pub fn copied_elements() -> u64 {
    COPIED_ELEMENTS.with(Cell::get)
}

/// Counts a copy of a simulation.
fn copied() {
    SIM_COPIES.with(|copies| copies.set(copies.get().saturating_add(1)));
}

/// Counts `elements` elements a copy copied.
fn elements_copied(elements: usize) {
    COPIED_ELEMENTS.with(|copied| copied.set(copied.get().saturating_add(elements as u64)));
}

/// Counts the copies of a simulation ([`sim_copies`]): a field of [`Sim`](crate::Sim) for
/// the count alone, so that its derived `Clone` counts every copy, of whatever else it is
/// made.
#[derive(Debug, Default)]
pub(crate) struct Copies;

impl Clone for Copies {
    fn clone(&self) -> Self {
        copied();
        Self
    }
}

/// How many elements something the simulation derives holds.
pub(crate) trait Elements {
    /// The elements: the entries of a list, the members of an index, ...
    fn elements(&self) -> usize;
}

impl<T> Elements for Vec<T> {
    fn elements(&self) -> usize {
        self.len()
    }
}

/// The children of each parent: a list a piece.
impl Elements for BTreeMap<EntityId, Vec<EntityId>> {
    fn elements(&self) -> usize {
        self.values().map(|list| 1 + list.len()).sum()
    }
}

impl Elements for SpatialIndex {
    fn elements(&self) -> usize {
        self.len()
    }
}

impl Elements for Waters {
    fn elements(&self) -> usize {
        self.count()
    }
}

impl Elements for Watch {
    fn elements(&self) -> usize {
        self.count()
    }
}

impl Elements for LayerTable {
    fn elements(&self) -> usize {
        self.names().len()
    }
}

impl Elements for Fixed {
    fn elements(&self) -> usize {
        self.count()
    }
}

/// What the simulation derives from the world at a take-over (the module's docs): read
/// through [`Deref`] as the list itself is, and shared by the copies of a simulation until
/// one of them changes something in it ([`Derived::own`]). There is no other way to change
/// it, so a copy never sees a change of the original's, nor the other way round.
pub(crate) struct Derived<T>(Arc<T>);

impl<T> Derived<T> {
    /// Around `value`.
    pub(crate) fn new(value: T) -> Self {
        Derived(Arc::new(value))
    }
}

impl<T> Deref for Derived<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> Clone for Derived<T> {
    /// Shares the list: a pointer, whatever the list holds.
    fn clone(&self) -> Self {
        Derived(Arc::clone(&self.0))
    }
}

impl<T: Default> Default for Derived<T> {
    fn default() -> Self {
        Derived::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Derived<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<T: PartialEq> PartialEq for Derived<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T: Clone + Elements> Derived<T> {
    /// The list, to change: the simulation's own. While no copy of the simulation shares it,
    /// it is the list itself; the first change after a copy is made copies the list once
    /// (counted by [`copied_elements`]), and from then on it is this simulation's own.
    pub(crate) fn own(&mut self) -> &mut T {
        if Arc::get_mut(&mut self.0).is_none() {
            elements_copied(self.0.elements());
        }
        Arc::make_mut(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Elements, copied_elements};
    use crate::Sim;
    use gamecraft_world::{
        Character, Component, EntityDraft, Prefab, PrefabChild, Shape, ShapeKind, Spawn, Terrain,
        TerrainSource, World,
    };

    /// Boxes and instances of a prefab with five houses on flat ground (as the engine's
    /// `tick_walks` and this crate's `at_scale` build a town, without the roads), and two
    /// runners: what a simulation of a town derives from it, list by list, and what a copy of
    /// the simulation copies of it. Printed for the report: ignored (the numbers of a debug
    /// build are not the point), and they mean something in a release build.
    ///
    /// ```sh
    /// cargo test --release -p gamecraft-sim --lib derived:: -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "a release bench: prints what a simulation derives on a town, list by list"]
    fn what_a_copy_copies_list_by_list() {
        const BOXES: usize = 60_000;
        const LOTS: usize = 40_000;
        let mut world = World::new("derived", 2026);
        world.terrain = Some(Terrain {
            size_m: 8192.0,
            cell_m: 8.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        let house = |height: f64, color: [f32; 3]| {
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [6.0, height, 6.0],
                color,
                solid: true,
                ..Shape::default()
            })
        };
        world.prefabs = vec![Prefab {
            id: "lot".into(),
            name: "Lot".into(),
            components: Vec::new(),
            children: (0..5)
                .map(|i| PrefabChild {
                    name: format!("House {i}"),
                    offset: [8.0 * (f64::from(i as u8) - 2.0), 0.0, 0.0],
                    rotation_y_deg: 0.0,
                    prefab: None,
                    components: vec![house(4.0 + f64::from(i as u8), [0.7, 0.6, 0.5])],
                })
                .collect(),
        }]
        .into();
        // The boxes in a grid over the west, the lots in one over the east.
        for i in 0..BOXES {
            let (x, z) = ((i % 750) * 10, (i / 750) * 10);
            world
                .add_entity(EntityDraft {
                    name: "Block".into(),
                    position: [x as f64 - 3750.0, 0.0, z as f64 - 2650.0],
                    components: vec![house(6.0, [0.5, 0.5, 0.55])],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        for i in 0..LOTS {
            let (x, z) = ((i % 200) * 20, (i / 200) * 20);
            world
                .spawn_prefab(
                    "lot",
                    Spawn {
                        position: [x as f64 + 20.0, 0.0, z as f64 - 1990.0],
                        ..Spawn::default()
                    },
                )
                .unwrap();
        }
        for i in 0..2 {
            world
                .add_entity(EntityDraft {
                    name: format!("Runner {i}"),
                    position: [-3800.0 + 700.0 * f64::from(i), 0.0, 1500.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let entities = world.entity_count();
        let mut sim = Sim::new(world).unwrap();
        sim.step(10);
        let lists = |sim: &Sim| {
            vec![
                ("things", sim.things.elements()),
                ("characters", sim.characters.elements()),
                ("statics (fixed colliders)", sim.statics.elements()),
                ("index (members)", sim.index.elements()),
                ("index (cells)", sim.index.cells()),
                ("solids made once, with their owners", sim.solids.count()),
                ("children (a list a piece)", sim.children.elements()),
                ("water (areas)", sim.water.elements()),
                ("zones, interactables and times", sim.watch.elements()),
                ("waiting (solids without room)", sim.waiting.elements()),
            ]
        };
        let report = |what: &str, sim: &Sim| {
            println!("{what}: {entities} entities");
            let mut total = 0;
            for (list, elements) in lists(sim) {
                println!("  {list}: {elements}");
                total += elements;
            }
            let before = copied_elements();
            let kept = sim.clone();
            let copied = copied_elements() - before;
            println!(
                "  a copy copies {copied} of the {total} elements (the cells of the index are \
                 not counted in either)"
            );
            drop(kept);
        };
        report("no dynamic body", &sim);
        let mut world = sim.world().clone();
        world
            .add_entity(EntityDraft {
                name: "Crate".into(),
                position: [-3000.0, 2.0, 1500.0],
                components: vec![
                    house(1.0, [0.6, 0.5, 0.3]),
                    Component::Body(gamecraft_world::Body::of_mass(50.0)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        sim.replace_world(world).unwrap();
        report(
            "with a dynamic body (fixed colliders while the physics has room)",
            &sim,
        );
    }
}
