//! A World command on a running world: the game master's commands, run three ways (the
//! session's own simulation taking each change over, a second simulation doing the same, and
//! a third taking each world over whole), give the same state hash and the same spatial index
//! after each command and after the ticks between them; and a command costs what it changed.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_sim::{Input, Sim};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// Builds the world with `command` (the session edits).
fn step(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

#[test]
fn the_same_commands_both_ways_give_the_same_state_and_index() {
    let mut s = Session::new(World::new("take over", 3));
    step(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4, "height_m": 0}),
    );
    step(
        &mut s,
        "prefab.add",
        json!({
            "id": "lamp",
            "name": "Lamp",
            "children": [
                {"name": "Post", "components": [{"type": "shape", "kind": "cylinder", "size": [0.2, 3, 0.2], "solid": true}]},
                {"name": "Lamp", "offset": [0, 3, 0], "components": [{"type": "light", "intensity_cd": 300, "range_m": 15}]}
            ]
        }),
    );
    for i in 0..4u64 {
        step(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "lamp", "at": [10 + 5 * i, 10]}),
        );
    }
    for i in 0..30i64 {
        step(
            &mut s,
            "entity.add",
            json!({
                "name": "block",
                "at": [-60 + 4 * i, 20],
                "components": [{"type": "shape", "kind": "box", "size": [2, 2, 2], "solid": true}]
            }),
        );
    }
    let mut walkers = Vec::new();
    for i in 0..3i64 {
        let answer = step(
            &mut s,
            "entity.add",
            json!({
                "name": "walker",
                "at": [3 * i, -5],
                "components": [{"type": "character"}, {"type": "health"}]
            }),
        );
        walkers.push(EntityId(answer["id"].as_u64().unwrap()));
    }
    let gate = step(
        &mut s,
        "entity.add",
        json!({"name": "gate", "at": [0, -2], "components": [{"type": "zone", "radius_m": 2}]}),
    );
    let gate = EntityId(gate["id"].as_u64().unwrap());
    step(
        &mut s,
        "water.add",
        json!({"name": "pond", "level_m": 0.4, "outline": [[-8, -12], [-2, -12], [-2, -8], [-8, -8]]}),
    );
    let start = s.document().clone();

    // The game master's commands, in order: each one's document is kept with the command.
    let commands: Vec<(&str, Value)> = vec![
        (
            "entity.set",
            json!({"id": walkers[0].0, "position": [0.5, 0, -5], "rotation_y_deg": 90}),
        ),
        (
            "entity.set_component",
            json!({"id": walkers[1].0, "component": {"type": "launcher"}}),
        ),
        (
            "entity.remove_component",
            json!({"id": walkers[2].0, "type": "health"}),
        ),
        (
            "entity.add",
            json!({
                "name": "tower",
                "at": [40, -40],
                "components": [{"type": "shape", "kind": "cylinder", "size": [3, 9, 3], "solid": true}]
            }),
        ),
        ("entity.set", json!({"id": 0, "scale": [1, 2, 1]})), // the tower
        (
            "entity.set",
            json!({"id": gate.0, "name": "the gate", "layer": "scenario"}),
        ),
        (
            "prefab.spawn",
            json!({"prefab": "lamp", "at": [-30, -30], "name": "Corner lamp"}),
        ),
        ("entity.remove", json!({"id": 0})), // the corner lamp's post
        ("entity.snap_to_ground", json!({"id": walkers[2].0})),
        (
            "water.add",
            json!({"name": "sea", "level_m": -1, "outline": []}),
        ),
        ("var.set", json!({"name": "score", "value": 3})),
        (
            "objective.add",
            json!({"id": "reach-crate", "title": "Reach the crate"}),
        ),
        (
            "environment.set",
            json!({"time_of_day_h": 18.5, "rain": 0.2}),
        ),
        (
            "terrain.sculpt",
            json!({"op": "raise", "center": [0, 30], "radius_m": 10, "strength_m": 2}),
        ),
        (
            "prefab.set",
            json!({"id": "lamp", "children": [
                {"name": "Post", "components": [{"type": "shape", "kind": "box", "size": [0.4, 4, 0.4], "solid": true}]},
                {"name": "Lamp", "offset": [0, 4, 0], "components": [{"type": "light", "intensity_cd": 500, "range_m": 20}]}
            ]}),
        ),
        ("entity.remove", json!({"id": walkers[1].0})),
        ("entity.remove", json!({"id": 0})), // the corner lamp
    ];

    // Three simulations of the world: the session's own, playing (it takes each command over
    // as the change it is), and two of the start that take the session's running world over
    // after each command, the one as the change it is, the other whole. The same inputs, and
    // the same five ticks after each command: the three must agree, after each command and
    // after each block of ticks.
    let mut s = Session::new(start);
    s.run("sim.start", &json!({})).unwrap();
    let inputs: Vec<Input> = (0..walkers.len())
        .map(|i| Input {
            forward: 1.0,
            // The first walks south through the gate's zone, the others across.
            yaw_deg: if i == 0 { 180.0 } else { 90.0 * i as f64 },
            interact: i == 0,
            ..Input::default()
        })
        .collect();
    let mut listed = Sim::new(s.current_world().clone()).unwrap();
    let mut whole = Sim::new(s.current_world().clone()).unwrap();
    for (id, input) in walkers.iter().zip(&inputs) {
        s.run(
            "sim.input",
            &json!({"entity": id.0, "forward": input.forward, "yaw_deg": input.yaw_deg, "interact": input.interact}),
        )
        .unwrap();
        listed.set_input(*id, input.clone()).unwrap();
        whole.set_input(*id, input.clone()).unwrap();
    }
    let mut tower = 0;
    let mut lamp = 0;
    for (n, (command, params)) in commands.into_iter().enumerate() {
        // The two commands that name an entity the one before added.
        let params = match params {
            Value::Object(mut map) => {
                if map.get("id") == Some(&json!(0)) {
                    // The tower the fourth command adds; the post of the corner lamp the
                    // seventh adds (the first child of its instance); the lamp itself.
                    let id = match n {
                        4 => tower,
                        7 => lamp + 1,
                        _ => lamp,
                    };
                    map.insert("id".into(), json!(id));
                }
                Value::Object(map)
            }
            other => other,
        };
        let answer = s
            .run(command, &params)
            .unwrap_or_else(|e| panic!("{command} {params}: {e}"));
        if n == 3 {
            tower = answer["id"].as_u64().unwrap();
        }
        if n == 6 {
            lamp = answer["id"].as_u64().unwrap();
        }
        let what = format!("{command} {params}");
        let after = s.current_world().clone();
        listed
            .replace_world(after.clone())
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        whole
            .replace_world_whole(after)
            .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
        three_ways(&s, &listed, &whole, &what);
        s.run("sim.step", &json!({"ticks": 5})).unwrap();
        listed.step(5);
        whole.step(5);
        three_ways(&s, &listed, &whole, &format!("{what}, after ticks"));
    }
    assert!(listed.inside().count() > 0, "the walkers came into zones");
    assert_eq!(listed.tick(), 85);

    // The game master's work: the entities the command touched, not the world.
    let entities = s.current_world().entity_count();
    s.run("entity.set", &json!({"id": gate.0, "position": [1, 0, -2]}))
        .unwrap();
    assert_eq!(s.checked_entities(), 1);
    let read = s.live().unwrap().takeover_reads();
    assert!(
        read <= walkers.len() + 1,
        "entity.set looked at {read} entities of {entities}"
    );
    assert!(entities > 45, "{entities} entities in the world");
}

/// The session's simulation, the one that took the change over, and the one that took the
/// world over whole: the same state hash, the same index, the same world.
fn three_ways(s: &Session, listed: &Sim, whole: &Sim, what: &str) {
    let live = s.live().unwrap();
    assert_eq!(
        live.state_hash(),
        listed.state_hash(),
        "{what}: the session and the change"
    );
    assert_eq!(
        live.state_hash(),
        whole.state_hash(),
        "{what}: the session and the whole"
    );
    assert_eq!(
        live.index().holds(),
        listed.index().holds(),
        "{what}: the index"
    );
    assert_eq!(
        listed.index().holds(),
        whole.index().holds(),
        "{what}: the index, whole"
    );
    assert_eq!(live.world(), listed.world(), "{what}: the world");
    assert_eq!(listed.world(), whole.world(), "{what}: the world, whole");
    listed
        .world()
        .validate()
        .unwrap_or_else(|e| panic!("{what}: the running world is not valid: {e}"));
}
