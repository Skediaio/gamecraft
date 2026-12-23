//! What a copy of a simulation copies, and what a tick and a change cost while a copy exists:
//! counted with `gamecraft_sim::sim_copies` and `gamecraft_sim::copied_elements`, numbers a
//! machine can check (AGENTS.md rule 18), never the clock.
//!
//! A copy of a running simulation is made often: a peer of the rollback mode makes two for
//! every tick it steps (the snapshot its command takes and the one its ring keeps:
//! `gamecraft-engine`'s `rollback.rs`), a client's predictor keeps one after every tick
//! (`gamecraft-net`'s `Predictor`), and the transaction a host runs a request in keeps one
//! until the request ends (every request of the CLI, of MCP and of `serve`:
//! `gamecraft-automation`). The simulation derives lists from the world at a take-over (the
//! things a looker sees, the characters, the solids, the spatial index, the children, ...),
//! and on a town they hold an entry for nearly every entity.
//!
//! - [`a_copy_of_a_running_simulation_copies_none_of_what_it_derives`] is the oracle: the
//!   lists are shared, a copy is a pointer each.
//! - [`a_copy_that_takes_a_change_owns_its_lists_and_the_original_keeps_its_own`]: a copy
//!   that takes a change has its own lists, and the original keeps its own.
//! - [`a_tick_copies_nothing_of_what_the_simulation_derives`] and
//!   [`a_change_costs_what_it_changes_while_a_copy_exists`] count a tick and a change with a
//!   copy kept, as a peer or a host keeps one.
//! - [`what_a_copy_copies_on_three_hundred_thousand_entities`] prints the numbers of the big
//!   town for the report: ignored (a shared build server's clock is not stable), and they mean
//!   something in a release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-sim --test it copies:: -- --ignored --nocapture
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{Sim, copied_elements, sim_copies};
use gamecraft_world::{Body, Component, EntityDraft, EntityId, Shape, ShapeKind, World};
use std::time::Instant;

/// Where the runners of [`running`] start, in a row along x.
const RUNNERS_X: f64 = -3000.0;
/// The things of a town of 3 000 boxes and 1 000 lots: the boxes and the five houses of each.
const SMALL_TOWN_THINGS: usize = 3_000 + 5 * 1_000;
/// The elements the solids of that town hold: a solid and its owner for each thing.
const SMALL_TOWN_SOLIDS: usize = 2 * SMALL_TOWN_THINGS;

/// A town of `boxes` boxes, `lots` of five houses and 50 roads on flat ground, with `walkers`
/// runners in a row that run east: a running simulation after ten ticks, whose lists hold the
/// town. The runners' ids.
fn running(boxes: usize, lots: usize, walkers: usize) -> (Sim, Vec<EntityId>) {
    let mut world = crate::at_scale::world_of(boxes, lots, 50);
    let mut runners = Vec::new();
    for i in 0..walkers {
        let id = common::add_character(&mut world, [RUNNERS_X + 700.0 * i as f64, 0.0, 123.4]);
        world.entity_mut(id).unwrap().name = format!("Runner {i}");
        runners.push(id);
    }
    let mut sim = Sim::new(world).unwrap();
    for id in &runners {
        sim.set_input(*id, common::walk(270.0)).unwrap();
    }
    sim.step(10);
    (sim, runners)
}

/// The first box of the town of the running `sim`.
fn a_block(sim: &Sim) -> EntityId {
    sim.world()
        .entities()
        .find(|entity| entity.name == "Block")
        .map(|entity| entity.id)
        .expect("a box of the town")
}

/// The world of the running `sim` with the runner `id` standing 5 m further east: a change a
/// World command makes to a running world.
fn runner_moved(sim: &Sim, id: EntityId) -> World {
    let mut world = sim.world().clone();
    let position = world.entity(id).unwrap().position;
    world.entity_mut(id).unwrap().position = [position[0] + 5.0, position[1], position[2]];
    world
}

/// The world of the running `sim` with its first box standing at `to` instead: the box keeps
/// its solids, its place in the index and its entry among the things.
fn block_moved(sim: &Sim, to: [f64; 3]) -> World {
    let mut world = sim.world().clone();
    let block = a_block(sim);
    world.entity_mut(block).unwrap().position = to;
    world
}

/// Adds a crate with a body to `world`: while the world has a dynamic body, its solid shapes
/// and models are fixed colliders of the physics.
fn add_crate_with_a_body(world: &mut World) {
    world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [-2900.0, 2.0, 200.0],
            components: vec![
                Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    color: [0.6, 0.5, 0.3],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(50.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// The ids of the things of `sim`, in their order.
fn things_of(sim: &Sim) -> Vec<EntityId> {
    sim.things().map(|entity| entity.id).collect()
}

/// What copies copied of what simulations derive since `before`: the count of
/// [`copied_elements`] as a size, to compare with the sizes of lists.
fn copied_since(before: u64) -> usize {
    usize::try_from(copied_elements() - before).unwrap_or(usize::MAX)
}

/// The work oracle: a copy of a running simulation copies none of the lists it derives from
/// the world at a take-over. The lists are shared by the copies; a copy is a pointer each.
#[test]
fn a_copy_of_a_running_simulation_copies_none_of_what_it_derives() {
    let (mut sim, _) = running(3_000, 1_000, 4);
    let things = sim.things().count();
    assert_eq!(
        things, SMALL_TOWN_THINGS,
        "the boxes and the houses are the things"
    );
    let members = sim.index().len();
    let copies = sim_copies();
    let before = copied_elements();
    let kept = sim.clone();
    assert_eq!(
        sim_copies() - copies,
        1,
        "a clone of a simulation is one copy"
    );
    let copied = copied_elements() - before;
    assert_eq!(
        copied, 0,
        "a copy of a running simulation copied {copied} elements of what it derives from the \
         world: {things} things, {members} members of the index, the solids, the children, ..."
    );
    // The copy is the simulation as it stood, and goes on standing there.
    assert_eq!(kept.tick(), sim.tick());
    assert_eq!(kept.state_hash(), sim.state_hash());
    sim.step(5);
    assert_eq!(kept.tick(), sim.tick() - 5);
    assert_ne!(kept.state_hash(), sim.state_hash());
}

/// Copy-on-write keeps a copy and its original apart: a change taken over by the copy (as a
/// World command on a running world, or a tick that adds or changes an entity) leaves the
/// original's lists as they were, and gives the copy the lists a simulation built from its
/// own world has.
#[test]
fn a_copy_that_takes_a_change_owns_its_lists_and_the_original_keeps_its_own() {
    let (mut sim, runners) = running(3_000, 1_000, 4);
    let hash = sim.state_hash();
    let things = things_of(&sim);
    let block = a_block(&sim);
    let block_at = sim.world().entity(block).unwrap().position;
    let mut copy = sim.clone();

    // A listed take-over on the copy: a box moved, a bench (a thing) added, a runner gone.
    let mut world = block_moved(&copy, [-3100.0, 0.0, -600.0]);
    let bench = world
        .add_entity(EntityDraft {
            name: "Bench".into(),
            position: [-3200.0, 0.0, -700.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [2.0, 0.5, 1.0],
                color: [0.4; 3],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world.remove_entity(runners[1]).unwrap();
    copy.replace_world(world).unwrap();

    // The copy's lists are a simulation's that was built whole from its world: the same
    // things in the same order, and the index holding the same entities where.
    let whole = Sim::new(copy.world().clone()).unwrap();
    assert_eq!(things_of(&copy), things_of(&whole));
    assert_eq!(copy.index().holds(), whole.index().holds());
    assert!(things_of(&copy).contains(&bench));
    assert!(!things_of(&copy).contains(&runners[1]));
    assert_eq!(
        things_of(&copy).len(),
        things.len() + 1,
        "the bench in, no runner a thing"
    );
    // What the copy keeps is what a whole take-over of the same world leaves: to the bit.
    let mut again = copy.clone();
    again.replace_world_whole(copy.world().clone()).unwrap();
    assert_eq!(again.state_hash(), copy.state_hash());

    // The original kept its own lists: its hash, its things and its world are as they were.
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(things_of(&sim), things);
    assert!(sim.world().entity(bench).is_none());
    assert!(sim.world().entity(runners[1]).is_some());
    assert_eq!(sim.world().entity(block).unwrap().position, block_at);
    assert_ne!(copy.world().entity(block).unwrap().position, block_at);
    // Both go on as simulations of their own.
    sim.step(3);
    copy.step(3);
    assert_ne!(sim.state_hash(), copy.state_hash());
    assert_eq!(things_of(&sim), things);
    assert_eq!(things_of(&copy).len(), things.len() + 1);
}

/// The work oracle for the ticks: with a copy of the simulation kept beside it (as a session
/// of peers keeps one after every tick), sixty ticks copy nothing of what the simulation
/// derives and make no copy at all.
#[test]
fn a_tick_copies_nothing_of_what_the_simulation_derives() {
    let (mut sim, runners) = running(3_000, 1_000, 4);
    let kept = sim.clone();
    let tick = sim.tick();
    let copies = sim_copies();
    let before = copied_elements();
    sim.step(60);
    assert_eq!(
        sim_copies() - copies,
        0,
        "a tick made a copy of the simulation"
    );
    let copied = copied_elements() - before;
    assert_eq!(
        copied, 0,
        "60 ticks copied {copied} elements of what the simulation derives, with a copy kept"
    );
    // The runners ran on the simulation and stand where they stood on the copy.
    assert_eq!(kept.tick(), tick);
    assert_eq!(sim.tick(), tick + 60);
    for id in &runners {
        assert_ne!(
            common::pos(&sim, *id),
            common::pos(&kept, *id),
            "runner {id}"
        );
    }
}

/// What a change costs while a copy of the simulation exists: the structures the change
/// touches, made the simulation's own again, and no more. A runner moved by hand is in the
/// list of the characters and a member of the index: those are copied (the index is one
/// structure: a member that moved is taken out and put back), and the solids, the things and
/// the rest stay shared. A box moved is a thing, has its solids and is a member of the index:
/// those three are what it costs. With no copy kept nothing is copied: the lists are the
/// simulation's own already.
#[test]
fn a_change_costs_what_it_changes_while_a_copy_exists() {
    let (mut sim, runners) = running(3_000, 1_000, 4);
    let before = copied_elements();
    sim.replace_world(runner_moved(&sim, runners[0])).unwrap();
    assert_eq!(
        copied_elements() - before,
        0,
        "a change with no copy kept copied something"
    );
    let _kept = sim.clone();

    let before = copied_elements();
    sim.replace_world(runner_moved(&sim, runners[0])).unwrap();
    let copied = copied_since(before);
    let most = sim.index().len() + runners.len();
    assert!(
        copied <= most,
        "a runner moved by hand with a copy kept copied {copied} elements: more than the \
         {most} of the index and of the list of the characters"
    );

    let before = copied_elements();
    sim.replace_world(block_moved(&sim, [-3100.0, 0.0, -600.0]))
        .unwrap();
    let copied = copied_since(before);
    let most = SMALL_TOWN_SOLIDS + sim.index().len() + sim.things().count();
    assert!(
        copied <= most,
        "a box moved by hand with a copy kept copied {copied} elements: more than the \
         solids, the index and the things together ({most})"
    );
    assert!(
        copied >= sim.things().count(),
        "a box is a thing: the list it is in is made the simulation's own ({copied})"
    );
}

/// What a copy, a tick and a change cost on the big town, for the report.
#[test]
#[ignore = "a release bench: prints what a copy of a simulation copies on the big town"]
fn what_a_copy_copies_on_three_hundred_thousand_entities() {
    let t = Instant::now();
    let mut world = crate::at_scale::world_at_scale();
    let runners: Vec<EntityId> = (0..8)
        .map(|i| common::add_character(&mut world, [RUNNERS_X + 700.0 * i as f64, 0.0, 123.4]))
        .collect();
    let entities = world.entity_count();
    let mut sim = Sim::new(world).unwrap();
    for id in &runners {
        sim.set_input(*id, common::walk(270.0)).unwrap();
    }
    sim.step(10);
    println!(
        "the town: {entities} entities; {} things, {} members of the index in {} cells; the \
         start looked at {} entities; started and stepped ten ticks in {:.2} s",
        sim.things().count(),
        sim.index().len(),
        sim.index().cells(),
        sim.takeover_reads(),
        t.elapsed().as_secs_f64()
    );
    copies(
        &mut sim,
        "a copy, no dynamic body (the physics keeps no fixed collider)",
    );
    ticks(
        &mut sim,
        "60 ticks, a copy kept, nothing but the runners moving",
    );

    let mut world = sim.world().clone();
    add_crate_with_a_body(&mut world);
    let t = Instant::now();
    sim.replace_world(world).unwrap();
    println!(
        "a crate with a body added: the take-over looked at {} entities for its fixed \
         colliders and took {:.2} s",
        sim.takeover_colliders(),
        t.elapsed().as_secs_f64()
    );
    copies(
        &mut sim,
        "a copy, with a dynamic body (fixed colliders while the physics has room)",
    );
    ticks(
        &mut sim,
        "60 ticks, a copy kept, the crate falling and coming to rest",
    );

    // A change on the running world, without and with a copy kept. Another place each time:
    // a change that moves a box to where it stands already touches nothing.
    change(
        &mut sim,
        "a box moved by hand, no copy kept",
        false,
        |sim| block_moved(sim, [-3100.0, 0.0, -600.0]),
    );
    change(&mut sim, "a box moved by hand, a copy kept", true, |sim| {
        block_moved(sim, [-3150.0, 0.0, -650.0])
    });
    change(
        &mut sim,
        "a runner moved by hand, a copy kept",
        true,
        |sim| runner_moved(sim, runners[0]),
    );
}

/// Prints what ten copies of `sim` cost: the time of one and what each copied.
fn copies(sim: &mut Sim, what: &str) {
    const COPIES: u64 = 10;
    let (made, copied) = (sim_copies(), copied_elements());
    let t = Instant::now();
    let kept: Vec<Sim> = (0..COPIES).map(|_| sim.clone()).collect();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{what}: {:.3} ms per copy, {} elements copied per copy ({} copies made, all kept)",
        ms / COPIES as f64,
        (copied_elements() - copied) / COPIES,
        sim_copies() - made
    );
    drop(kept);
}

/// Prints what sixty ticks cost with a copy of the simulation kept beside it.
fn ticks(sim: &mut Sim, what: &str) {
    let kept = sim.clone();
    let (made, copied) = (sim_copies(), copied_elements());
    let t = Instant::now();
    sim.step(60);
    println!(
        "{what}: {:.3} ms per tick, {} elements copied and {} copies made in the 60 ticks",
        t.elapsed().as_secs_f64() * 1000.0 / 60.0,
        copied_elements() - copied,
        sim_copies() - made
    );
    assert_eq!(kept.tick(), sim.tick() - 60);
}

/// Prints what a listed take-over of the world `make` gives costs on the running `sim`: the
/// time, what it copied, and what the simulation looked at. A copy of the simulation is kept
/// beside it first when `copy_kept` (as a peer keeps one after every tick); the world is made
/// from the simulation as it stands then, as a command makes it.
fn change(sim: &mut Sim, what: &str, copy_kept: bool, make: impl FnOnce(&Sim) -> World) {
    let things = sim.things().count();
    let copy = copy_kept.then(|| sim.clone());
    let world = make(sim);
    let copied = copied_elements();
    let t = Instant::now();
    sim.replace_world(world).unwrap();
    println!(
        "{what}: {:.1} ms, {} elements copied; the simulation looked at {} entities and \
         wrote {} pieces of the hash's text ({things} things)",
        t.elapsed().as_secs_f64() * 1000.0,
        copied_elements() - copied,
        sim.takeover_reads(),
        sim.takeover_pieces()
    );
    drop(copy);
}
