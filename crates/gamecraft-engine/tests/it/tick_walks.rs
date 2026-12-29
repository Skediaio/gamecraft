//! The start of a simulation and the tick of the window's loop on a town of about 300 000
//! entities: what each costs, and where the time goes.
//!
//! [`a_tick_does_not_walk_the_world`], [`gm_overview_does_not_walk_the_world`],
//! [`gm_sight_does_not_walk_the_world`], [`a_tick_copies_none_of_what_the_simulation_derives`]
//! and [`a_world_command_on_a_running_world_costs_what_it_changed`] are the work oracles (AGENTS.md
//! rule 18), on a small town: they run with every test. The first three count walks of the world
//! with `gamecraft_world::entity_walks()` (a walk per tick cost 27 ms of each tick on the big
//! town), the fourth the copies of the simulation and what they copied
//! (`gamecraft_sim::sim_copies`, `gamecraft_sim::copied_elements`), and the last counts the
//! entities a take-over and a check look at, and the pieces of the
//! static hash's text written again. [`timings_on_three_hundred_thousand_entities`] prints what
//! the big town costs, part by part; the numbers are for the report and asserted nowhere (a
//! shared build server's clock is not stable), so it is ignored, and they mean something in a
//! release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-engine --test it tick_walks:: -- --ignored --nocapture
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
use gamecraft_math::{Portable, Rng, deg_to_rad};
use gamecraft_sim::{Sim, SpatialIndex};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Interactable, Prefab, PrefabChild, Road,
    Shape, ShapeKind, Spawn, Terrain, TerrainSource, World, Zone, ZoneShape,
};
use serde_json::json;
use std::time::{Duration, Instant};

/// The side of the town, metres.
pub const SIZE_M: f64 = 8192.0;
/// Characters that run east while the town is stepped.
const WALKERS: usize = 8;
/// Where the walkers start, in a row along x.
const WALKERS_Z: f64 = 123.4;
/// Zones away from the walkers' row.
const LONE_ZONES: usize = 4;
/// Things to interact with along the walkers' way.
const INTERACTABLES: usize = 8;

/// A town of `boxes` boxes, `lots` instances of a prefab with five children and `roads` roads
/// over the square of [`SIZE_M`], on flat ground (as `gamecraft-sim`'s `at_scale` test builds
/// it), with what a scenario has: [`WALKERS`] runners in a row (half of them with health), a
/// round zone before each of them, [`LONE_ZONES`] box zones elsewhere and an interactable
/// where each of them starts. The walkers' ids, in id order.
pub fn town(boxes: usize, lots: usize, roads: usize) -> (World, Vec<EntityId>) {
    let mut world = World::new("tick walks", 2026);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.prefabs = vec![Prefab {
        id: "lot".into(),
        name: "Lot".into(),
        components: Vec::new(),
        children: (0..5)
            .map(|i| PrefabChild {
                name: format!("House {i}"),
                offset: [8.0 * (i as f64 - 2.0), 0.0, 0.0],
                rotation_y_deg: 0.0,
                prefab: None,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [6.0, 4.0 + i as f64, 6.0],
                    color: [0.7, 0.6, 0.5],
                    solid: true,
                    ..Shape::default()
                })],
            })
            .collect(),
    }]
    .into();
    let mut rng = Rng::new(7);
    let half = SIZE_M / 2.0;
    // Nothing stands in the walkers' row, so that each of them runs its course whatever the
    // seed: a box or a lot is placed elsewhere when its centre is within `KEEP_CLEAR_M` of
    // the row (a lot's houses reach 19 m from its centre).
    const KEEP_CLEAR_M: f64 = 40.0;
    let at = |rng: &mut Rng| loop {
        let p = [rng.range(-half, half), 0.0, rng.range(-half, half)];
        let in_row = (-3040.0..1940.0).contains(&p[0]) && (p[2] - WALKERS_Z).abs() < KEEP_CLEAR_M;
        if !in_row {
            return p;
        }
    };
    for _ in 0..boxes {
        let size = rng.range(4.0, 24.0);
        world
            .add_entity(EntityDraft {
                name: "Block".into(),
                position: at(&mut rng),
                rotation_y_deg: rng.range(0.0, 360.0),
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [size, size / 2.0, size],
                    color: [0.5, 0.5, 0.55],
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    for _ in 0..lots {
        world
            .spawn_prefab(
                "lot",
                Spawn {
                    position: at(&mut rng),
                    rotation_y_deg: rng.range(0.0, 360.0),
                    ..Spawn::default()
                },
            )
            .unwrap();
    }
    for i in 0..roads {
        let mut x = rng.range(-half, half);
        let mut z = if i.is_multiple_of(2) {
            -half
        } else {
            rng.range(-half, half)
        };
        let mut heading = if i.is_multiple_of(2) {
            rng.range(60.0, 120.0)
        } else {
            rng.range(-30.0, 30.0)
        };
        let mut points = Vec::with_capacity(40);
        for _ in 0..40 {
            points.push([x, z]);
            let (s, c) = deg_to_rad(heading).psin_cos();
            x += 220.0 * s;
            z += 220.0 * c;
            heading += rng.range(-12.0, 12.0);
        }
        world
            .add_entity(EntityDraft {
                name: "Road".into(),
                components: vec![Component::Road(Road {
                    width_m: rng.range(6.0, 14.0),
                    ..Road::new(points)
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    // The scenario's parts. Before and after each walker, so that it enters and leaves a zone
    // and passes an interactable while it runs east.
    let mut walkers = Vec::new();
    for i in 0..WALKERS {
        let x = -3000.0 + i as f64 * 700.0;
        let mut components = vec![Component::Character(Character::default())];
        if i.is_multiple_of(2) {
            components.push(Component::Health(Health::default()));
        }
        walkers.push(
            world
                .add_entity(EntityDraft {
                    name: format!("Runner {i}"),
                    position: [x, 0.0, WALKERS_Z],
                    components,
                    ..EntityDraft::default()
                })
                .unwrap(),
        );
        for (dx, radius) in [(4.0, 3.0), (14.0, 2.0)] {
            world
                .add_entity(EntityDraft {
                    name: format!("Gate {i} at {dx}"),
                    position: [x + dx, 0.0, WALKERS_Z],
                    components: vec![Component::Zone(Zone {
                        radius_m: radius,
                        ..Zone::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        if i < INTERACTABLES {
            world
                .add_entity(EntityDraft {
                    name: format!("Switch {i}"),
                    position: [x + 0.5, 0.0, WALKERS_Z + 0.2],
                    components: vec![Component::Interactable(Interactable::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
    }
    for i in 0..LONE_ZONES {
        world
            .add_entity(EntityDraft {
                name: format!("Yard {i}"),
                position: [-2000.0 + 1000.0 * i as f64, 0.0, -500.0],
                rotation_y_deg: 30.0 * i as f64,
                components: vec![Component::Zone(Zone {
                    shape: ZoneShape::Box,
                    size: [40.0, 30.0],
                    ..Zone::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    (world, walkers)
}

/// The runners run east; the first of them also holds `interact`.
fn run(session: &mut Session, walkers: &[EntityId]) {
    for (i, id) in walkers.iter().enumerate() {
        session
            .run(
                "sim.input",
                &json!({
                    "entity": id.0,
                    "forward": 1,
                    "yaw_deg": 270,
                    "run": true,
                    "interact": i == 0,
                }),
            )
            .unwrap();
    }
}

fn ms(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0
}

/// The work oracle: the tick of the window's loop, a `sim.step` command with its answer and
/// its journal entry, and a `sim.state`, walk the world never, however many entities it has:
/// the state hash covers the characters and the entities with health from the lists the
/// simulation keeps (AGENTS.md rule 18). A hash that searched the world for its health walked
/// it twice per `sim.step` (its answer and its journal entry) and once per `sim.state`.
#[test]
fn a_tick_does_not_walk_the_world() {
    let (world, walkers) = town(3_000, 1_000, 50);
    let entities = world.entity_count();
    assert_eq!(
        entities,
        3_000 + 6 * 1_000 + 50 + WALKERS * 3 + INTERACTABLES + LONE_ZONES
    );
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    let before = gamecraft_world::entity_walks();
    let answers: Vec<_> = (0..60)
        .map(|_| s.run("sim.step", &json!({"ticks": 1})).unwrap())
        .collect();
    let stepped = gamecraft_world::entity_walks() - before;
    let before = gamecraft_world::entity_walks();
    for _ in 0..60 {
        s.run("sim.state", &json!({})).unwrap();
    }
    let stated = gamecraft_world::entity_walks() - before;
    // A hash that walked the world did so twice per `sim.step` (its answer and its journal
    // entry) and once per `sim.state`: 120 and 60 walks of {entities} entities here.
    assert_eq!(
        stepped, 0,
        "60 sim.step commands walked the world {stepped} times"
    );
    assert_eq!(
        stated, 0,
        "60 sim.state commands walked the world {stated} times"
    );
    // The ticks ran and the scenario was detected on the way: every runner entered the
    // first gate's zone (4 m ahead, 3 m wide), none left it again in a second, and the first
    // runner, holding `interact`, used the switch it stands over, once.
    let mut enters = 0;
    let mut interacts = 0;
    for answer in &answers {
        for event in answer["events"].as_array().unwrap() {
            match event["event"].as_str().unwrap() {
                "enter" => enters += 1,
                "interact" => interacts += 1,
                _ => {}
            }
        }
    }
    assert_eq!(enters, WALKERS, "{answers:?}");
    assert_eq!(interacts, 1, "{answers:?}");
    assert_eq!(s.live().unwrap().inside().count(), WALKERS);
    assert_eq!(s.run("sim.state", &json!({})).unwrap()["tick"], json!(60));
}

/// The work oracle for the copies (`gamecraft_sim::sim_copies`,
/// `gamecraft_sim::copied_elements`): the lists a simulation derives from the town are shared
/// by its copies, so no copy of it copies an element of them. A copy is kept while a request
/// runs inside a transaction, as the automation host runs every request of the JSON-lines
/// protocol and of MCP (the CLI, `serve`, `mcp`): one a request. Through `Session::run`
/// itself, as the window's loop steps, a tick keeps no copy at all; a peer of the rollback
/// mode keeps two a tick (`rollback.rs`, counted in the tests of `gamecraft-net`). A copy
/// that copied the lists copied every thing, every solid and every member of the index.
#[test]
fn a_tick_copies_none_of_what_the_simulation_derives() {
    let (world, walkers) = town(3_000, 1_000, 50);
    let entities = world.entity_count();
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    let tick = s.run("sim.state", &json!({})).unwrap()["tick"]
        .as_u64()
        .unwrap();
    let (copies, copied) = (
        gamecraft_sim::sim_copies(),
        gamecraft_sim::copied_elements(),
    );
    for _ in 0..60 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    assert_eq!(
        gamecraft_sim::sim_copies() - copies,
        0,
        "a tick stepped through Session::run keeps no copy of the simulation"
    );
    assert_eq!(
        gamecraft_sim::copied_elements() - copied,
        0,
        "60 ticks through Session::run on a town of {entities} entities copied an element of \
         what the simulation derives from it"
    );

    // As the automation host runs a request: inside a transaction, which keeps a copy of the
    // simulation from the start of the request to its end (`Session::transaction`).
    let (copies, copied) = (
        gamecraft_sim::sim_copies(),
        gamecraft_sim::copied_elements(),
    );
    for _ in 0..60 {
        s.transaction(|s| s.run("sim.step", &json!({"ticks": 1})))
            .unwrap();
    }
    let made = gamecraft_sim::sim_copies() - copies;
    let elements = gamecraft_sim::copied_elements() - copied;
    assert_eq!(
        made, 60,
        "a request inside a transaction keeps one copy: the transaction's"
    );
    assert_eq!(
        elements, 0,
        "60 requests inside a transaction on a town of {entities} entities copied {elements} \
         elements of what the simulation derives from it"
    );
    assert_eq!(
        s.run("sim.state", &json!({})).unwrap()["tick"].as_u64(),
        Some(tick + 120)
    );
}

/// The work oracle for the game master: `gm.overview` while playing takes the characters
/// from the simulation's bodies (who they are, their teams, and who each of them sees), so it
/// walks the world never. An overview that searched the world for them walked it eleven
/// times here: its hash, the teams, the list, and who each of the eight runners sees.
#[test]
fn gm_overview_does_not_walk_the_world() {
    let (world, walkers) = town(50, 10, 2);
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    s.run("sim.step", &json!({"ticks": 10})).unwrap();
    let before = gamecraft_world::entity_walks();
    let overview = s.run("gm.overview", &json!({})).unwrap();
    let walked = gamecraft_world::entity_walks() - before;
    assert_eq!(walked, 0, "gm.overview walked the world {walked} times");
    // The same answer as a search gives: every runner (alive, none down), the even ones
    // with health (as `town` gives it), and none of them in a team.
    let characters = overview["characters"].as_array().unwrap();
    assert_eq!(characters.len(), WALKERS, "{overview}");
    assert_eq!(characters[0]["id"], json!(walkers[0].0));
    assert_eq!(characters[0]["health"], json!(100.0));
    assert_eq!(characters[1]["health"], serde_json::Value::Null);
    assert_eq!(
        overview["teams"],
        json!([{"team": null, "alive": WALKERS, "down": 0}])
    );
    // The runners stand 700 m apart, out of sight of each other.
    assert_eq!(characters[0]["sees"], json!([]), "{overview}");
    // A character 3 m ahead of the first runner (it runs east) is seen by it: from the
    // bodies, and still no walk.
    let at = characters[0]["position"].as_array().unwrap().clone();
    let mate = s
        .run(
            "entity.add",
            &json!({
                "name": "Mate",
                "position": [at[0].as_f64().unwrap() + 3.0, 0.0, at[2]],
                "components": [{"type": "character"}],
            }),
        )
        .unwrap();
    let mate = mate["id"].as_u64().unwrap();
    let before = gamecraft_world::entity_walks();
    let overview = s.run("gm.overview", &json!({})).unwrap();
    let walked = gamecraft_world::entity_walks() - before;
    assert_eq!(
        walked, 0,
        "the second gm.overview walked the world {walked} times"
    );
    let characters = overview["characters"].as_array().unwrap();
    assert_eq!(characters.len(), WALKERS + 1, "{overview}");
    assert_eq!(characters[0]["id"], json!(walkers[0].0));
    assert_eq!(characters[0]["sees"], json!([mate]), "{overview}");
    assert_eq!(characters[WALKERS]["id"], json!(mate));
    // The mate faces north and has the runner at its west: out of its view.
    assert_eq!(characters[WALKERS]["sees"], json!([]), "{overview}");
}

/// The work oracle for the game master's sight: `gm.sight` while playing takes the characters
/// from the simulation's bodies, as the overview does, and the things it lists (the shapes,
/// zones, interactables and lights) from a list of the simulation, so it walks the world never.
/// A sight that searched the running world for its things walked it once per question.
#[test]
fn gm_sight_does_not_walk_the_world() {
    let (world, walkers) = town(50, 10, 2);
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    s.run("sim.step", &json!({"ticks": 10})).unwrap();
    // The first runner runs east: its two gates are things it sees, by their kind; the switch
    // it has passed is behind it, and the other runners are 700 m away, out of sight.
    let before = gamecraft_world::entity_walks();
    let sight = s.run("gm.sight", &json!({"from": walkers[0].0})).unwrap();
    let walked = gamecraft_world::entity_walks() - before;
    assert_eq!(
        walked, 0,
        "gm.sight while playing walked the world {walked} times"
    );
    assert_eq!(sight["from"], json!(walkers[0].0), "{sight}");
    assert_eq!(sight["facing_deg"], json!(270.0), "{sight}");
    let kind = |name: &str| {
        sight["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == name)
            .map(|e| e["kind"].clone())
    };
    assert_eq!(kind("Gate 0 at 4"), Some(json!("zone")), "{sight}");
    assert_eq!(kind("Gate 0 at 14"), Some(json!("zone")), "{sight}");
    assert_eq!(kind("Switch 0"), None, "{sight}");
    assert_eq!(sight["characters"], json!([]), "{sight}");
    // A character 3 m ahead of the runner is seen by it: from the bodies, and still no walk.
    let at = sight["eye"].as_array().unwrap().clone();
    let mate = s
        .run(
            "entity.add",
            &json!({
                "name": "Mate",
                "position": [at[0].as_f64().unwrap() + 3.0, 0.0, at[2]],
                "components": [{"type": "character"}],
            }),
        )
        .unwrap();
    let mate = mate["id"].as_u64().unwrap();
    let before = gamecraft_world::entity_walks();
    let sight = s.run("gm.sight", &json!({"from": walkers[0].0})).unwrap();
    let walked = gamecraft_world::entity_walks() - before;
    assert_eq!(
        walked, 0,
        "gm.sight with a character ahead walked the world {walked} times"
    );
    let seen: Vec<u64> = sight["characters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_u64().unwrap())
        .collect();
    assert_eq!(seen, vec![mate], "{sight}");
}

/// The work oracle for the game master: a World command on a running world is taken over for
/// the entities it touched (and the characters the ticks moved before it), not for the town.
/// The simulation validates, hashes and gathers for those; the session checks those.
#[test]
fn a_world_command_on_a_running_world_costs_what_it_changed() {
    let (world, walkers) = town(3_000, 1_000, 50);
    let entities = world.entity_count();
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    for _ in 0..30 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    // The ticks moved the runners: they are the entities a change touches besides itself.
    let moved = walkers.len();
    let block = s
        .current_world()
        .entities()
        .find(|e| e.name == "Block")
        .map(|e| e.id)
        .expect("a box of the town");
    s.run(
        "entity.set",
        &json!({"id": block.0, "position": [-3000.0, 0.0, -600.0]}),
    )
    .unwrap();
    assert_eq!(s.checked_entities(), 1, "entity.set: checked");
    assert!(
        s.live().unwrap().takeover_reads() <= 1 + moved,
        "entity.set: the simulation looked at {} entities of {entities}",
        s.live().unwrap().takeover_reads()
    );
    assert!(
        s.live().unwrap().takeover_pieces() <= 1 + moved,
        "entity.set: {} pieces of the text written",
        s.live().unwrap().takeover_pieces()
    );
    // After ticks the check still starts from the running world, which is valid of itself.
    let before = s.live().unwrap().state_hash();
    let added = s
        .run(
            "entity.add",
            &json!({"name": "Bench", "position": [-3100.0, 0.0, -700.0]}),
        )
        .unwrap();
    assert_eq!(s.checked_entities(), 1, "entity.add: checked");
    assert!(
        s.live().unwrap().takeover_reads() <= 1 + moved,
        "entity.add: the simulation looked at {} entities",
        s.live().unwrap().takeover_reads()
    );
    // A removal checks what referred to the entity (nothing): not the town.
    s.run(
        "entity.remove",
        &json!({"id": added["id"].as_u64().unwrap()}),
    )
    .unwrap();
    assert_eq!(s.checked_entities(), 0, "entity.remove: checked");
    assert!(
        s.live().unwrap().takeover_reads() <= moved,
        "entity.remove: the simulation looked at {} entities",
        s.live().unwrap().takeover_reads()
    );
    assert_ne!(s.live().unwrap().state_hash(), before);
    // The town still stands where it did: the same runner positions and zone memberships.
    assert_eq!(s.live().unwrap().inside().count(), WALKERS);
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert_eq!(s.run("sim.state", &json!({})).unwrap()["tick"], json!(31));
}

/// A World command on a running world, and the tick after it, walk over the entities of the
/// world not once: not the simulation that takes the change over, and not the session around
/// it (the walks it keeps up to date for the characters told to walk, the standing effects,
/// the command's own look for what it names). The places that walk are named, by command.
#[test]
fn a_world_command_on_a_running_world_walks_no_entity() {
    let (mut world, walkers) = town(3_000, 1_000, 50);
    // Under rain: on 8 km the map has more cells than the layer holds, so the rain stands on
    // the sheet, and the sheet holds water from the first ticks.
    world.environment.rain = 1.0;
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    run(&mut s, &walkers);
    for _ in 0..30 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let block = s
        .current_world()
        .entities()
        .find(|e| e.name == "Block")
        .map(|e| e.id)
        .expect("a box of the town");
    let mut walked = std::collections::BTreeMap::new();
    let mut command = |s: &mut Session, id: &str, params: serde_json::Value| {
        let before = gamecraft_world::entity_walk_places();
        let answer = s.run(id, &params).unwrap();
        // What a command leaves for the next tick to bring up to date is its cost too.
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
        let places = gamecraft_world::entity_walk_places_since(&before);
        if !places.is_empty() {
            walked.insert(format!("{id} {params}"), places);
        }
        answer
    };
    command(
        &mut s,
        "entity.set",
        json!({"id": block.0, "position": [-3000.0, 0.0, -600.0]}),
    );
    command(
        &mut s,
        "entity.set",
        json!({"id": block.0, "at": [-3010.0, -600.0]}),
    );
    command(&mut s, "var.set", json!({"name": "kitted", "value": 3}));
    let added = command(
        &mut s,
        "entity.add",
        json!({"name": "Bench", "position": [-3100.0, 0.0, -700.0]}),
    );
    command(
        &mut s,
        "entity.remove",
        json!({"id": added["id"].as_u64().unwrap()}),
    );
    // With a sheet of rain water under the world (8 km: more cells than the layer holds, so
    // the rain stands on the sheet) an entity that moves walks nothing outside the world's own
    // lookups, as without the sheet: the sheet reads the ground under the cells the edit
    // touched and the waters the simulation already keeps, not the world's entities again.
    let state = s.run("sim.state", &json!({})).unwrap();
    let sheet_cells = state["runoff"]["sheet_cells"].as_u64().unwrap_or(0);
    assert!(
        sheet_cells > 0,
        "the world has a sheet holding water: {sheet_cells} cells; the state says {}",
        state["runoff"],
    );
    command(
        &mut s,
        "entity.set",
        json!({"id": 1, "position": [-3010.0, 0.0, -600.0]}),
    );
    drop(command);
    // The session's own places, and the simulation's: none. (The world's own lookups are
    // counted below, under the open card.)
    const WORLD: &str = "crates/gamecraft-world/src/world.rs";
    let outside: Vec<(&String, &String)> = walked
        .iter()
        .flat_map(|(command, places)| places.keys().map(move |place| (command, place)))
        .filter(|(_, place)| !place.starts_with(WORLD))
        .collect();
    assert!(
        outside.is_empty(),
        "World commands on a running world walked its entities, by command and place: \
         {walked:#?}"
    );
    // A command that sculpts the terrain is a whole take-over (the terrain is in every
    // entity's ground): the simulation looks at every entity, as it does without a sheet.
    // What the sheet adds to that is measured against the same sculpt in the same world
    // without rain, so without a sheet: at most the one walk of the sources, read again at a
    // whole take-over as the layer's always were. The ground under the sheet is read again
    // under the moved rectangles alone, from the heights and the waters the simulation keeps.
    const SCULPT: &str = "terrain.sculpt";
    let sculpt_json =
        json!({"op": "raise", "center": [10.0, -20.0], "radius_m": 80.0, "strength_m": 2.0});
    let sculpt_walks = |world: &gamecraft_world::World| -> std::collections::BTreeMap<String, u64> {
        let mut dry = Session::new(world.clone());
        dry.run("sim.start", &json!({})).unwrap();
        for _ in 0..30 {
            dry.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let before = gamecraft_world::entity_walk_places();
        dry.run(SCULPT, &sculpt_json).unwrap();
        dry.run("sim.step", &json!({"ticks": 1})).unwrap();
        gamecraft_world::entity_walk_places_since(&before)
    };
    let before_sculpt = gamecraft_world::entity_walk_places();
    s.run(SCULPT, &sculpt_json).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let with_sheet = gamecraft_world::entity_walk_places_since(&before_sculpt);
    let (town_dry, _) = town(3_000, 1_000, 50);
    let without_sheet = sculpt_walks(&town_dry);
    // What the sheet adds: per place, the walks over the dry world's; only in the layer,
    // and one walk in all (the sources).
    let added: std::collections::BTreeMap<String, u64> = with_sheet
        .iter()
        .map(|(place, walks)| {
            (
                place.clone(),
                walks.saturating_sub(without_sheet.get(place).copied().unwrap_or(0)),
            )
        })
        .filter(|(_, added)| *added > 0)
        .collect();
    let added_in_all: u64 = added.values().sum();
    println!(
        "WALK the sculpt: {} places with the sheet, {} without; the sheet adds {added_in_all} \
         walk(s) at {} places: {added:?}",
        with_sheet.len(),
        without_sheet.len(),
        added.len()
    );
    assert!(
        added_in_all <= 1,
        "the sheet adds at most the one walk of the sources to the sculpt: {added_in_all}"
    );
    assert!(
        added
            .keys()
            .all(|place| place.contains("gamecraft-sim/src/runoff.rs")),
        "the sheet adds a walk outside the layer: {added:?}"
    );
    // Open, a card of its own: the world looks for what refers to an entity by walking. A
    // move asks once for what hangs below the entity (`World::descendants`); a removal
    // asks for that and for what is keyed, jointed, seated, felled or otherwise referring
    // to it, 14 walks. Counted here so that the card starts from a number and a change of
    // it is seen.
    let in_the_world = |command: &str| -> u64 {
        walked
            .iter()
            .filter(|(c, _)| c.starts_with(command))
            .flat_map(|(_, places)| places.values())
            .sum()
    };
    // One a move: the two of the test and the one under the sheet.
    assert_eq!(in_the_world("entity.set"), 3, "one a move: {walked:#?}");
    assert_eq!(in_the_world("entity.remove"), 14, "{walked:#?}");
    assert_eq!(in_the_world("entity.add") + in_the_world("var.set"), 0);
}

/// What the start of a simulation and a tick cost on the big town, part by part, for the
/// report.
#[test]
#[ignore = "a release bench: prints where the start of a simulation and a tick go"]
fn timings_on_three_hundred_thousand_entities() {
    let t = Instant::now();
    let (world, walkers) = town(60_000, 40_000, 300);
    let entities = world.entity_count();
    println!(
        "world: {entities} entities, built in {:.2} s",
        t.elapsed().as_secs_f64()
    );

    // The parts of the start, as the simulation makes them.
    let t = Instant::now();
    world.validate().unwrap();
    println!("  validate: {:.0} ms", ms(t.elapsed()));
    // The static hash is taken of a copy of the validated world with the characters'
    // positions set to zero, written as text without validating again (the same cost).
    let t = Instant::now();
    let text = world.to_json_unchecked().unwrap();
    println!(
        "  the static hash's text (to_json_unchecked): {:.0} ms, {:.1} MB",
        ms(t.elapsed()),
        text.len() as f64 / 1e6
    );
    drop(text);
    let t = Instant::now();
    let index = SpatialIndex::build(&world);
    println!(
        "  index: {:.0} ms, {} members, {} cells",
        ms(t.elapsed()),
        index.len(),
        index.cells()
    );
    drop(index);
    let ground = world.build_ground().unwrap();
    let t = Instant::now();
    let sim = Sim::with_ground(world.clone(), ground.clone()).unwrap();
    println!("  Sim::new, all of it: {:.0} ms", ms(t.elapsed()));
    drop(sim);

    // The window's loop: the commands.
    let t = Instant::now();
    let mut s = Session::new(world.clone());
    s.run("sim.start", &json!({})).unwrap();
    println!("sim.start (the command): {:.0} ms", ms(t.elapsed()));
    run(&mut s, &walkers);
    let ticks = 60;
    let walked = gamecraft_world::entity_walks();
    let t = Instant::now();
    for _ in 0..ticks {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let walks = gamecraft_world::entity_walks() - walked;
    println!(
        "sim.step (the command, 1 tick): {:.3} ms per tick; the hashes walked the world {} \
         times in {ticks} ticks",
        ms(t.elapsed()) / ticks as f64,
        walks
    );
    let t = Instant::now();
    for _ in 0..ticks {
        s.run("sim.state", &json!({})).unwrap();
    }
    println!(
        "sim.state (the command): {:.3} ms per call",
        ms(t.elapsed()) / ticks as f64
    );

    // A World command of the game master on the running world: the simulation takes it over
    // (validated as a change, hashed, its lists, solids and index brought up to date).
    let block = s
        .current_world()
        .entities()
        .find(|e| e.name == "Block")
        .map(|e| e.id)
        .expect("a box of the town");
    let commands = 5;
    let t = Instant::now();
    for i in 0..commands {
        s.run(
            "entity.set",
            &json!({"id": block.0, "position": [-3000.0 + 10.0 * i as f64, 0.0, -600.0]}),
        )
        .unwrap();
    }
    println!(
        "a World command on the running world (entity.set): {:.0} ms per command; the \
         session's validation looked at {} entities for the last; the simulation looked at \
         {} and wrote {} pieces of the hash's text",
        ms(t.elapsed()) / f64::from(commands),
        s.checked_entities(),
        s.live().unwrap().takeover_reads(),
        s.live().unwrap().takeover_pieces()
    );
    // The parts of that command on their own: the bytes of the static hash's text, hashed as
    // the simulation hashes them (FNV-1a, one byte after the other: what stays of the whole
    // world's work in a take-over), and written again from the world (above).
    let text = s.current_world().to_json_unchecked().unwrap();
    let t = Instant::now();
    let hashed = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    println!(
        "  FNV-1a over the static hash's text: {:.0} ms for {:.1} MB ({hashed:016x})",
        ms(t.elapsed()),
        text.len() as f64 / 1e6
    );
    drop(text);
    // The text in pieces, as the simulation keeps it: written whole once, then brought up to
    // date for one entity (the rest of a World command is small work).
    let before = s.current_world().clone();
    let mut moved = before.clone();
    moved.entity_mut(block).unwrap().position[0] += 1.0;
    let t = Instant::now();
    let mut pieces = gamecraft_world::Text::of(&before, &gamecraft_world::text::as_is).unwrap();
    println!(
        "  Text::of (the text written whole, in pieces): {:.0} ms, {} pieces",
        ms(t.elapsed()),
        pieces.pieces()
    );
    let changes = moved.changes_since(&before).unwrap();
    let t = Instant::now();
    pieces
        .update(&before, &moved, &changes, &gamecraft_world::text::as_is)
        .unwrap();
    println!(
        "  Text::update for one entity: {:.0} ms, {} pieces written of {}",
        ms(t.elapsed()),
        pieces.written(),
        pieces.pieces()
    );
    // An entity more, then fewer again: the same take-over with a new entity and with one
    // gone (its removal is the one change the session checks the whole world for).
    let mut added = Vec::new();
    let t = Instant::now();
    for i in 0..commands {
        let answer = s
            .run(
                "entity.add",
                &json!({"name": "Bench", "position": [-3100.0 + 10.0 * i as f64, 0.0, -700.0]}),
            )
            .unwrap();
        added.push(answer["id"].as_u64().unwrap());
    }
    println!(
        "a World command on the running world (entity.add): {:.0} ms per command; the \
         session's validation looked at {} entities for the last; the simulation looked at \
         {} and wrote {} pieces of the hash's text",
        ms(t.elapsed()) / f64::from(commands),
        s.checked_entities(),
        s.live().unwrap().takeover_reads(),
        s.live().unwrap().takeover_pieces()
    );
    let t = Instant::now();
    for id in &added {
        s.run("entity.remove", &json!({"id": id})).unwrap();
    }
    println!(
        "a World command on the running world (entity.remove): {:.0} ms per command; the \
         session's validation looked at {} entities for the last; the simulation looked at \
         {} and wrote {} pieces of the hash's text",
        ms(t.elapsed()) / f64::from(commands),
        s.checked_entities(),
        s.live().unwrap().takeover_reads(),
        s.live().unwrap().takeover_pieces()
    );

    // The simulation on its own: the same ticks, and the hash on its own.
    let mut sim = Sim::with_ground(world, ground).unwrap();
    for id in &walkers {
        sim.set_input(
            *id,
            gamecraft_sim::Input {
                forward: 1.0,
                yaw_deg: 270.0,
                run: true,
                ..gamecraft_sim::Input::default()
            },
        )
        .unwrap();
    }
    let t = Instant::now();
    sim.step(ticks);
    println!(
        "Sim::step (the simulation alone): {:.3} ms per tick, {} solid tests per tick",
        ms(t.elapsed()) / ticks as f64,
        sim.solid_tests() / u64::from(ticks)
    );
    let hashes = 200;
    let t = Instant::now();
    for _ in 0..hashes {
        std::hint::black_box(sim.state_hash());
    }
    println!(
        "state_hash: {:.3} ms per call",
        ms(t.elapsed()) / hashes as f64
    );
}

/// Characters that walk in the bench of the stages: the town's runners and as many more as
/// make twenty.
const BENCH_WALKERS: usize = 20;
/// Vehicles that drive in the bench of the stages.
const BENCH_VEHICLES: usize = 4;

/// The town with what the bench of the stages moves: characters more, beside the town's
/// runners in their row, until there are [`BENCH_WALKERS`], and, with `vehicles`,
/// [`BENCH_VEHICLES`] cars on their wheels beside the row (the town itself has no body
/// that moves). The walkers and the cars, in id order.
fn bench_town(
    boxes: usize,
    lots: usize,
    roads: usize,
    vehicles: bool,
) -> (Session, Vec<EntityId>, Vec<EntityId>) {
    let (mut world, mut walkers) = town(boxes, lots, roads);
    let mut more = 0;
    while walkers.len() < BENCH_WALKERS {
        // In the gaps of 700 m between the runners, 50 m apart: the row is kept clear.
        let x = -2800.0 + 50.0 * more as f64;
        more += 1;
        walkers.push(
            world
                .add_entity(EntityDraft {
                    name: format!("Walker {more}"),
                    position: [x, 0.0, WALKERS_Z - 10.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap(),
        );
    }
    let mut s = Session::new(world);
    let mut cars = Vec::new();
    for i in 0..if vehicles { BENCH_VEHICLES } else { 0 } {
        let car = s
            .run(
                "entity.add",
                &json!({
                    "name": format!("Car {i}"),
                    "at": [-2000.0 + 60.0 * i as f64, WALKERS_Z + 20.0],
                    "offset_m": 0.65,
                    "rotation_y_deg": 90,
                    "components": [
                        {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                        {"type": "body", "mass_kg": 1200},
                        {"type": "vehicle", "engine_force_n": 4000, "drag": 40, "wheels": [
                            {"position": [-0.8, 0.0, -1.3], "steer": true},
                            {"position": [0.8, 0.0, -1.3], "steer": true},
                            {"position": [-0.8, 0.0, 1.3], "drive": true},
                            {"position": [0.8, 0.0, 1.3], "drive": true}
                        ]}
                    ],
                }),
            )
            .unwrap();
        cars.push(EntityId(car["id"].as_u64().unwrap()));
    }
    (s, walkers, cars)
}

/// The work oracle for a town with bodies that move in it: a tick with four cars driving,
/// its `sim.step` command with the answer's state hash and the journal's, and a `sim.state`
/// walk the bodies of the physics never (AGENTS.md rule 18). Every entity with a collider
/// has a body there, a house's fixed one too: a hash, a settling of the poses or a look at
/// what touches that goes through all of them to find the four that move costs the town,
/// each tick (three walks per `sim.step` before: the settling of the poses, the answer's
/// hash and the journal's; on the big town 4 ms of a tick stepped alone and 3.7 ms of every
/// hash).
#[test]
fn a_tick_with_vehicles_does_not_walk_the_bodies() {
    let (mut s, _walkers, cars) = bench_town(3_000, 1_000, 50, true);
    s.run("sim.start", &json!({})).unwrap();
    bench_inputs(&mut s, Moving::Vehicles, &[], &cars);
    let hash_before = s.live().unwrap().state_hash();
    let world_walks = gamecraft_world::entity_walks();
    let before = gamecraft_sim::physics::body_walks();
    for _ in 0..60 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let stepped = gamecraft_sim::physics::body_walks() - before;
    let before = gamecraft_sim::physics::body_walks();
    for _ in 0..60 {
        s.run("sim.state", &json!({})).unwrap();
    }
    let stated = gamecraft_sim::physics::body_walks() - before;
    assert_eq!(
        stepped, 0,
        "60 sim.step commands walked the bodies of the physics {stepped} times"
    );
    assert_eq!(
        stated, 0,
        "60 sim.state commands walked the bodies of the physics {stated} times"
    );
    assert_eq!(
        gamecraft_world::entity_walks() - world_walks,
        0,
        "the ticks and the states walked the world"
    );
    // The ticks ran and the cars drove: every one of them moved east from where it stood,
    // on its wheels, and the hash moved with them.
    let sim = s.live().unwrap();
    assert_eq!(sim.tick(), 60);
    assert_ne!(sim.state_hash(), hash_before);
    assert_eq!(sim.tick_work().physics.awake_bodies, BENCH_VEHICLES as u64);
    for (i, id) in cars.iter().enumerate() {
        let at = sim.world().entity(*id).unwrap().position;
        let stood = -2000.0 + 60.0 * i as f64;
        assert!(
            (at[0] - stood).abs() > 0.1 || (at[2] - (WALKERS_Z + 20.0)).abs() > 0.1,
            "car {i} stands where it stood: {at:?}"
        );
    }
}

/// What the bench of the stages moves in a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moving {
    /// Nothing: no input record at all, in the town as it is (no body that moves).
    Idle,
    /// The twenty characters walk, in the town as it is.
    Walkers,
    /// The town with the cars in it, standing: no input record at all.
    Parked,
    /// The cars drive, and nobody walks.
    Vehicles,
}

/// Sends the input records of a run of the bench.
fn bench_inputs(s: &mut Session, moving: Moving, walkers: &[EntityId], cars: &[EntityId]) {
    match moving {
        Moving::Idle | Moving::Parked => {}
        Moving::Walkers => {
            for id in walkers {
                s.run(
                    "sim.input",
                    &json!({"entity": id.0, "forward": 1, "yaw_deg": 270}),
                )
                .unwrap();
            }
        }
        Moving::Vehicles => {
            for id in cars {
                s.run(
                    "sim.input",
                    &json!({"entity": id.0, "throttle": 0.6, "steer": 0.05}),
                )
                .unwrap();
            }
        }
    }
}

/// Where a tick of the big town goes, stage by stage, idle, with twenty characters walking,
/// with four cars standing in it and with the four driving: ticks per second of the `sim.step` command (the window's
/// loop: the tick, its triggers and scripts, the answer with its state hash, the journal)
/// and of the simulation alone, for the report (AGENTS.md rule 18). The stages are the
/// marks of `gamecraft_sim::profile`, timed here, where a clock may be read; without the
/// `profile` feature only the totals are printed:
///
/// ```sh
/// cargo test --release -p gamecraft-engine --features profile --test it \
///     tick_walks::stages -- --ignored --nocapture
/// ```
#[test]
#[ignore = "a release bench: prints the ticks per second of the big town and its stages"]
fn stages_of_a_tick_on_three_hundred_thousand_entities() {
    const TICKS: u32 = 600;
    const WARM_UP: u32 = 120;
    for moving in [
        Moving::Idle,
        Moving::Walkers,
        Moving::Parked,
        Moving::Vehicles,
    ] {
        let vehicles = matches!(moving, Moving::Parked | Moving::Vehicles);
        let (mut s, walkers, cars) = bench_town(60_000, 40_000, 300, vehicles);
        let entities = s.current_world().entity_count();
        s.run("sim.start", &json!({})).unwrap();
        bench_inputs(&mut s, moving, &walkers, &cars);
        // The cars settle on their wheels and the walkers reach their pace first.
        for _ in 0..WARM_UP {
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let walked = gamecraft_world::entity_walks();
        #[cfg(feature = "profile")]
        let stages = {
            use std::cell::RefCell;
            use std::collections::BTreeMap;
            use std::rc::Rc;
            let stages: Rc<RefCell<BTreeMap<&'static str, Duration>>> = Rc::default();
            let kept = Rc::clone(&stages);
            let mut last = Instant::now();
            gamecraft_sim::profile::set_hook(Some(Box::new(move |stage| {
                let now = Instant::now();
                *kept.borrow_mut().entry(stage).or_default() += now - last;
                last = Instant::now();
            })));
            stages
        };
        let t = Instant::now();
        for _ in 0..TICKS {
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let command = t.elapsed();
        #[cfg(feature = "profile")]
        gamecraft_sim::profile::set_hook(None);
        let walks = gamecraft_world::entity_walks() - walked;
        let work = s.live().unwrap().tick_work();
        println!(
            "{moving:?}: {entities} entities; sim.step {:.4} ms per tick, {:.0} ticks per \
             second; {walks} walks of the world in {TICKS} ticks; the last tick's work: \
             {work:?}",
            ms(command) / f64::from(TICKS),
            f64::from(TICKS) / command.as_secs_f64(),
        );
        #[cfg(feature = "profile")]
        {
            let stages = stages.borrow();
            let mut sorted: Vec<_> = stages.iter().collect();
            sorted.sort_by(|a, b| b.1.cmp(a.1));
            for (stage, took) in sorted {
                println!(
                    "    {:>9.4} ms per tick  {:5.1} %  {stage}",
                    ms(*took) / f64::from(TICKS),
                    100.0 * took.as_secs_f64() / command.as_secs_f64(),
                );
            }
        }
        // The simulation alone, from where the commands left it: the same ticks without the
        // command, its answer and its journal.
        let mut sim = s.live().unwrap().clone();
        let t = Instant::now();
        sim.step(TICKS);
        let alone = t.elapsed();
        let hashes = 200;
        let t = Instant::now();
        for _ in 0..hashes {
            std::hint::black_box(sim.state_hash());
        }
        println!(
            "    Sim::step alone {:.4} ms per tick, {:.0} ticks per second; state_hash \
             {:.4} ms per call",
            ms(alone) / f64::from(TICKS),
            f64::from(TICKS) / alone.as_secs_f64(),
            ms(t.elapsed()) / f64::from(hashes),
        );
    }
}
