//! What the copies and the comparisons of a world cost on a world whose packs hold a million
//! collision triangles: a town of models, some of them with the triangles of their collision
//! meshes handed over, and characters walking.
//!
//! The work oracles (AGENTS.md rule 18) run with every test, on a small town; they count the
//! copies of worlds and the bytes of what the host measured that the copies copied and the
//! comparisons read (`gamecraft_world::world_copies`, `measured_bytes_written`,
//! `measured_bytes_compared`): a tick, a world command on a running world, the start of a run
//! with its triggers and a hand-over of the host copy and read none of it, however much the
//! packs hold. [`timings_on_a_million_triangles`] prints what the big town costs; the
//! numbers are for a report and asserted nowhere (a shared build server's clock is not
//! stable), so it is ignored, and they mean something in a release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-engine --test it world_copies:: -- --ignored --nocapture
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Measure, ModelBounds, ModelMesh, ModelMeshes,
    Terrain, TerrainSource, TriMesh, World, measured_bytes_compared, measured_bytes_written,
    world_copies,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// The model assets of the packs.
const ASSETS: usize = 170;
/// Characters that walk east.
const WALKERS: usize = 20;
/// Commands the trigger of the start runs.
const START_COMMANDS: usize = 60;
/// Parts of each prefab.
const PREFAB_PARTS: usize = 12;
/// Triggers that are turned off.
const IDLE_TRIGGERS: usize = 14;

/// The path of the asset `i`.
fn asset(i: usize) -> String {
    format!("models/house-{i:03}.glb")
}

/// A strip of `triangles` triangles, to stand for a collision mesh.
fn strip(triangles: usize) -> TriMesh {
    let positions = (0..triangles + 2)
        .map(|i| [(i % 64) as f64 * 0.1, (i % 2) as f64, (i / 64) as f64 * 0.1])
        .collect();
    let indices = (0..triangles as u32)
        .flat_map(|i| [i, i + 1, i + 2])
        .collect();
    TriMesh::new(positions, indices)
}

/// What a host measures of the [`ASSETS`]: a box of 6 by 4 by 6 m around each, and `triangles`
/// collision triangles spread over them all.
fn measured(triangles: usize) -> (BTreeMap<String, ModelBounds>, BTreeMap<String, ModelMeshes>) {
    let bounds = (0..ASSETS)
        .map(|i| {
            (
                asset(i),
                ModelBounds {
                    min: [-3.0, 0.0, -3.0],
                    max: [3.0, 4.0, 3.0],
                },
            )
        })
        .collect();
    let meshes = (0..ASSETS)
        .map(|i| {
            (
                asset(i),
                ModelMeshes {
                    meshes: vec![ModelMesh {
                        name: format!("Walls {i}"),
                        material: Some("stone".into()),
                        mesh: strip(triangles / ASSETS),
                    }],
                    notes: Vec::new(),
                },
            )
        })
        .collect();
    (bounds, meshes)
}

/// A town of `models` solid models of the [`ASSETS`] in a grid 12 m apart on flat ground, as
/// its document has it (nothing handed over yet), with [`WALKERS`] characters in a row south
/// of it, a prefab of [`PREFAB_PARTS`] parts per asset, as a pack's catalog has them, a
/// trigger that sets a variable [`START_COMMANDS`] times when a run starts and
/// [`IDLE_TRIGGERS`] triggers that are turned off. The walkers' ids, in id order.
fn town(models: usize) -> (World, Vec<EntityId>) {
    let mut world = World::new("world copies", 2026);
    world.terrain = Some(Terrain {
        size_m: 4096.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let model = |i: usize| -> Component {
        serde_json::from_value(json!({"type": "model", "asset": asset(i), "solid": true})).unwrap()
    };
    // As much as the packs of a game hold: a prefab per asset, each of a dozen parts.
    world.prefabs = (0..ASSETS)
        .map(|i| {
            serde_json::from_value(json!({
                "id": format!("house-{i:03}"),
                "name": format!("House {i}"),
                "components": [{"type": "model", "asset": asset(i), "solid": true}],
                "children": (0..PREFAB_PARTS)
                    .map(|part| json!({
                        "name": format!("Part {part} of house {i}"),
                        "offset": [part as f64, 0.0, 0.0],
                        "components": [
                            {"type": "shape", "kind": "box", "size": [1.0, 2.0, 1.0]},
                        ],
                    }))
                    .collect::<Vec<_>>(),
            }))
            .unwrap()
        })
        .collect();
    // The trigger of the start, and as many again that wait for nothing.
    let commands = |n: usize| -> Vec<serde_json::Value> {
        (0..n)
            .map(|i| json!({"command": "var.set", "params": {"name": "kitted", "value": i}}))
            .collect()
    };
    world.triggers = std::iter::once(json!({
        "id": "kit-at-start",
        "when": {"event": "start"},
        "once": false,
        "do": commands(START_COMMANDS),
    }))
    .chain((0..IDLE_TRIGGERS).map(|i| {
        json!({
            "id": format!("idle-{i}"),
            "when": {"event": "start"},
            "enabled": false,
            "do": commands(20),
        })
    }))
    .map(|trigger| serde_json::from_value(trigger).unwrap())
    .collect();
    let side = (models as f64).sqrt().ceil() as usize;
    for i in 0..models {
        world
            .add_entity(EntityDraft {
                name: format!("House {i}"),
                position: [
                    (i % side) as f64 * 12.0 - 1000.0,
                    0.0,
                    (i / side) as f64 * 12.0 - 1000.0,
                ],
                components: vec![model(i % ASSETS)],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let walkers = (0..WALKERS)
        .map(|i| {
            world
                .add_entity(EntityDraft {
                    name: format!("Walker {i}"),
                    position: [-1000.0 + i as f64 * 5.0, 0.0, -1100.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    (world, walkers)
}

/// A session on the town of `models` models that was handed `triangles` collision triangles
/// as a host hands them over: to the session, after it has the document.
fn session(models: usize, triangles: usize) -> (Session, Vec<EntityId>) {
    let (world, walkers) = town(models);
    let mut s = Session::new(world);
    let (bounds, meshes) = measured(triangles);
    s.set_model_bounds(bounds);
    s.set_model_meshes(meshes);
    (s, walkers)
}

/// The walkers walk east.
fn walk(session: &mut Session, walkers: &[EntityId]) {
    for id in walkers {
        session
            .run(
                "sim.input",
                &json!({"entity": id.0, "forward": 1, "yaw_deg": 270}),
            )
            .unwrap();
    }
}

/// The counters of the world's copies, read together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted {
    /// Copies of a world.
    copies: u64,
    /// Bytes of what the host measured that the copies copied.
    copied: u64,
    /// Bytes of what the host measured that the comparisons read.
    compared: u64,
}

impl Counted {
    fn now() -> Counted {
        Counted {
            copies: world_copies(),
            copied: measured_bytes_written(),
            compared: measured_bytes_compared(),
        }
    }

    /// What was counted since `self` was read.
    fn since(self) -> Counted {
        let now = Counted::now();
        Counted {
            copies: now.copies - self.copies,
            copied: now.copied - self.copied,
            compared: now.compared - self.compared,
        }
    }
}

fn ms(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0
}

/// The work oracle of a run: the start with its trigger's commands, ticks in which characters
/// walk, ticks in which nobody moves and a world command on the running world copy and read
/// nothing of what the host measured, here 100 000 triangles (3.7 MB). A copy of the world
/// that copied them copied them all, and a comparison of two worlds that are the same read
/// them all: 2 copies and more a command, one a tick.
#[test]
fn a_run_copies_and_reads_nothing_the_host_measured() {
    let (mut s, walkers) = session(1_400, 100_000);
    let bytes = s.document().measured().bytes();
    assert!(bytes > 100_000 * 12, "{bytes} bytes handed over");

    // The start: the simulation takes the document over and the trigger runs its commands.
    let before = Counted::now();
    let started = s.run("sim.start", &json!({})).unwrap();
    let start = before.since();
    assert_eq!(started["fired"][0]["ok"], json!(true), "{started}");
    assert_eq!(
        (start.copied, start.compared),
        (0, 0),
        "the start of a run with {START_COMMANDS} trigger commands copied and read what the \
         host measured ({bytes} bytes handed over): {start:?}"
    );

    // Ticks in which nobody moves.
    let before = Counted::now();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let still = before.since();
    assert_eq!(
        (still.copied, still.compared),
        (0, 0),
        "30 ticks in which nobody moves: {still:?}"
    );

    // Ticks in which the characters walk.
    walk(&mut s, &walkers);
    let before = Counted::now();
    for _ in 0..30 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let walking = before.since();
    assert_eq!(
        (walking.copied, walking.compared),
        (0, 0),
        "30 ticks in which {WALKERS} characters walk: {walking:?}"
    );
    let first = s.current_world().entity(walkers[0]).unwrap().position;
    assert!(first[0] > -1000.0 + 0.5, "the walkers walked: {first:?}");

    // A world command on the running world, and the same inside a transaction, as the
    // automation host runs a request.
    let before = Counted::now();
    s.run("var.set", &json!({"name": "kitted", "value": 99}))
        .unwrap();
    s.transaction(|s| s.run("var.set", &json!({"name": "kitted", "value": 100})))
        .unwrap();
    let command = before.since();
    assert_eq!(
        (command.copied, command.compared),
        (0, 0),
        "two world commands on a running world: {command:?}"
    );
    // The copies themselves are counted: a command works on a copy of the world.
    assert!(command.copies >= 2, "{command:?}");
}

/// What a host hands a session is one piece for the document, for the worlds of the history
/// and for the running world: handed over while a world plays, neither a copy nor a
/// comparison between them reads it afterwards, and the running world collides with it.
#[test]
fn a_hand_over_while_playing_is_shared_by_the_document_and_the_running_world() {
    let (world, walkers) = town(200);
    let mut s = Session::new(world);
    // A step of the history, which is handed what the document is handed.
    s.run("var.set", &json!({"name": "kitted", "value": -1}))
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    walk(&mut s, &walkers);
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    let (bounds, meshes) = measured(20_000);
    s.set_model_bounds(bounds);
    s.set_model_meshes(meshes);
    let before = Counted::now();
    let running = s.live().unwrap().world().measured();
    for what in Measure::ALL {
        assert!(
            s.document().measured().same(what, running),
            "{what:?} differs between the document and the running world"
        );
    }
    let after = before.since();
    assert_eq!(
        after.compared, 0,
        "the document and the running world were handed two pieces: {after:?}"
    );
    assert_eq!(
        s.live()
            .unwrap()
            .world()
            .model_meshes_of(&asset(3))
            .first()
            .map(|mesh| mesh.mesh.indices.len()),
        Some(3 * (20_000 / ASSETS))
    );
    // The run goes on, and ends, without a copy of it.
    let before = Counted::now();
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    s.run("sim.stop", &json!({})).unwrap();
    s.run("edit.undo", &json!({})).unwrap();
    let after = before.since();
    assert_eq!((after.copied, after.compared), (0, 0), "{after:?}");
    assert!(
        s.document()
            .model_meshes_of(&asset(3))
            .first()
            .is_some_and(|mesh| mesh.mesh.indices.len() == 3 * (20_000 / ASSETS)),
        "the world of the history was handed the triangles too"
    );
}

/// What the town of 13 900 entities with a million collision triangles costs, part by part.
/// Printed for the report; nothing is asserted.
#[test]
#[ignore = "a measurement for the report: run it in a release build with --ignored --nocapture"]
fn timings_on_a_million_triangles() {
    let (mut s, walkers) = session(13_880, 1_000_000);
    let world = s.document().clone();
    println!(
        "town: {} entities, {} bytes handed over by the host",
        world.entity_count(),
        world.measured().bytes()
    );

    // A copy and a comparison of the world alone.
    const ROUNDS: u32 = 20;
    let before = Counted::now();
    let clock = Instant::now();
    let copies: Vec<World> = (0..ROUNDS).map(|_| world.clone()).collect();
    let copy_ms = ms(clock.elapsed()) / f64::from(ROUNDS);
    let copied = before.since();
    println!(
        "a copy of the world: {copy_ms:.3} ms, {} bytes of what the host measured",
        copied.copied / u64::from(ROUNDS)
    );
    let before = Counted::now();
    let clock = Instant::now();
    let equal = copies.iter().filter(|copy| **copy == world).count();
    let compare_ms = ms(clock.elapsed()) / f64::from(ROUNDS);
    let compared = before.since();
    println!(
        "a comparison of the world with a copy ({equal} equal): {compare_ms:.3} ms, {} bytes \
         read",
        compared.compared / u64::from(ROUNDS)
    );
    drop(copies);

    // The parts of the document that a copy still copies, one by one.
    let part = |name: &str, copy: &dyn Fn()| {
        let clock = Instant::now();
        for _ in 0..ROUNDS {
            copy();
        }
        println!(
            "  a copy of {name}: {:.4} ms",
            ms(clock.elapsed()) / f64::from(ROUNDS)
        );
    };
    part("the terrain", &|| drop(world.terrain.clone()));
    part("the prefabs", &|| drop(world.prefabs.clone()));
    part("the triggers", &|| drop(world.triggers.clone()));
    part("the scripts", &|| drop(world.scripts.clone()));
    part("the environment", &|| drop(world.environment.clone()));

    // The start of a run, with the commands of its trigger.
    let before = Counted::now();
    let clock = Instant::now();
    s.run("sim.start", &json!({})).unwrap();
    println!(
        "sim.start with {START_COMMANDS} trigger commands: {:.1} ms, {:?}",
        ms(clock.elapsed()),
        before.since()
    );

    // Ticks in which nobody moves, then ticks in which the characters walk.
    const TICKS: u32 = 120;
    let before = Counted::now();
    let clock = Instant::now();
    for _ in 0..TICKS {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    println!(
        "a tick, nobody moves: {:.3} ms, {TICKS} ticks {:?}",
        ms(clock.elapsed()) / f64::from(TICKS),
        before.since()
    );
    walk(&mut s, &walkers);
    let before = Counted::now();
    let clock = Instant::now();
    for _ in 0..TICKS {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    println!(
        "a tick, {WALKERS} characters walk: {:.3} ms, {TICKS} ticks {:?}",
        ms(clock.elapsed()) / f64::from(TICKS),
        before.since()
    );

    // What a window does with the world every frame beside the tick: the world as shown, the
    // world the assets were last handed over for and the world the renderer drew last are a
    // copy each, and each is compared with the one before.
    let mut handed = s.current_world().clone();
    let mut drawn = s.current_world().clone();
    let before = Counted::now();
    let clock = Instant::now();
    for _ in 0..TICKS {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
        let shown = s.picture_world().into_owned();
        let _ = shown.changed_entities_since(&handed);
        handed = s.current_world().clone();
        let _ = shown.changed_entities_since(&drawn);
        drawn = shown.clone();
    }
    println!(
        "a tick and a frame's three copies, {WALKERS} characters walk: {:.3} ms, {TICKS} \
         frames {:?}",
        ms(clock.elapsed()) / f64::from(TICKS),
        before.since()
    );

    // A world command on the running world: a variable set, and an entity moved.
    const COMMANDS: u32 = 60;
    let house = s.current_world().entities().next().unwrap().id;
    let work = || {
        (
            gamecraft_world::entity_walks(),
            gamecraft_world::text_bytes_written(),
            gamecraft_sim::static_bytes_hashed(),
        )
    };
    for (command, hashes) in [
        ("var.set", true),
        ("entity.set", true),
        ("var.set", false),
        ("entity.set", false),
    ] {
        // A journal hashes the state after every entry, or (a window) at its checkpoints.
        s.set_journal_hashes(hashes);
        let journal = if hashes {
            "a hash an entry"
        } else {
            "hashes at checkpoints, as a window"
        };
        let before = Counted::now();
        let (walks, written, hashed) = work();
        let clock = Instant::now();
        for i in 0..COMMANDS {
            let params = match command {
                "var.set" => json!({"name": "kitted", "value": i}),
                _ => json!({"id": house.0, "at": [-1000.0 + f64::from(i) * 0.01, -1000.0]}),
            };
            s.run(command, &params).unwrap();
        }
        let elapsed = ms(clock.elapsed()) / f64::from(COMMANDS);
        let (walks_after, written_after, hashed_after) = work();
        let each = |n: u64| n / u64::from(COMMANDS);
        println!(
            "{command} on the running world ({journal}): {elapsed:.3} ms, {COMMANDS} commands {:?}; a command: {} walks of the entities, {} bytes of text written, {} bytes hashed",
            before.since(),
            each(walks_after - walks),
            each(written_after - written),
            each(hashed_after - hashed),
        );
    }
    s.set_journal_hashes(true);

    // Where a world command's time goes beside its copies: the simulation's take-over of
    // the changed world, by the kind of change.
    let house = s.live().unwrap().world().entities().next().unwrap().id;
    type Change = fn(&mut gamecraft_world::World, EntityId, u32);
    let kinds: [(&str, Change); 3] = [
        ("one variable set", |world, _, i| {
            world.vars.insert(
                "kitted".into(),
                gamecraft_world::VarValue::Number(f64::from(i)),
            );
        }),
        ("one entity moved", |world, house, i| {
            world.entity_mut(house).unwrap().position[1] = f64::from(i) * 0.01;
        }),
        ("one trigger switched", |world, _, i| {
            world.triggers[1].enabled = i % 2 == 0;
        }),
    ];
    for (kind, change) in kinds {
        let mut sim = s.live().unwrap().clone();
        let mut take_ms = 0.0;
        for i in 0..COMMANDS {
            let mut changed = sim.world().clone();
            change(&mut changed, house, i + 1);
            let clock = Instant::now();
            sim.replace_world(changed).unwrap();
            take_ms += ms(clock.elapsed());
        }
        println!(
            "  a take-over of {kind}: {:.3} ms, {} entities read",
            take_ms / f64::from(COMMANDS),
            sim.takeover_reads()
        );
    }

    // The same with models that collide as the triangles the host handed over: the static
    // hash reads the triangles of each such model's asset whenever it is taken.
    const AS_TRIANGLES: usize = 200;
    let mut sim = s.live().unwrap().clone();
    let mut changed = sim.world().clone();
    let houses: Vec<EntityId> = changed
        .entities()
        .filter(|e| e.model().is_some())
        .take(AS_TRIANGLES)
        .map(|e| e.id)
        .collect();
    for id in houses {
        let entity = changed.entity_mut(id).unwrap();
        let model = entity.model().cloned().unwrap();
        entity.set_component(Component::Model(gamecraft_world::Model {
            collider: gamecraft_world::ModelCollider::Trimesh,
            ..model
        }));
    }
    sim.replace_world(changed).unwrap();
    let _ = sim.state_hash();
    let (mut take_ms, mut hash_ms) = (0.0, 0.0);
    for i in 0..COMMANDS {
        let mut changed = sim.world().clone();
        changed.vars.insert(
            "kitted".into(),
            gamecraft_world::VarValue::Number(f64::from(i)),
        );
        let clock = Instant::now();
        sim.replace_world(changed).unwrap();
        take_ms += ms(clock.elapsed());
        let clock = Instant::now();
        let _ = sim.state_hash();
        hash_ms += ms(clock.elapsed());
    }
    println!(
        "  with {AS_TRIANGLES} models that collide as their triangles, a take-over of one \
         variable set: {:.3} ms, and the state hash asked for after it: {:.3} ms",
        take_ms / f64::from(COMMANDS),
        hash_ms / f64::from(COMMANDS)
    );
}
