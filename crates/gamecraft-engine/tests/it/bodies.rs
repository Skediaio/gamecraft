//! The rigid body commands (`docs/design/physics.md`): `body.add` and `body.remove` edit the
//! document (one undo step each) and the running world; `body.set_velocity`, `body.impulse` and
//! `body.teleport` act between two ticks; `sim.start`, `sim.step` and `sim.state` list the
//! bodies and the problems; the journal replays all of it; the library's ground under a ray is
//! `query.ground_height` on the example world, cell by cell; and hostile values are refused,
//! naming the field.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, undo_depth};
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Body, Component, EntityId};
use serde_json::{Value, json};

/// The example world's crate.
const CRATE: &str = "Crate";

/// The ground of the example world under the crate, metres.
fn ground_under_crate(world: &gamecraft_world::World) -> f64 {
    world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(-6.0, 4.0)
        .unwrap()
}

/// The example world with a body of 20 kg on its crate, the crate hanging 4 m above the
/// valley's ground: the document before a session starts.
fn world_with_body() -> gamecraft_world::World {
    let mut world = example_world();
    let ground = ground_under_crate(&world);
    let crate_entity = world.entity_mut(EntityId(1)).unwrap();
    crate_entity.position = [-6.0, ground + 4.0, 4.0];
    crate_entity.set_component(Component::Body(Body::of_mass(20.0)));
    world.validate().unwrap();
    world
}

/// A session of the example world with a body on its crate.
fn with_body() -> Session {
    Session::new(world_with_body())
}

/// A playing session of the example world with a body on its crate.
fn playing_with_body() -> Session {
    let mut s = with_body();
    s.run("sim.start", &json!({})).unwrap();
    s
}

/// The one body of an answer.
fn body(answer: &Value) -> &Value {
    let bodies = answer["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1, "{answer}");
    &bodies[0]
}

/// The crate of the document or the running world, as `entity.get` shows it.
fn crate_components(s: &mut Session, id: u64) -> Value {
    s.run("entity.get", &json!({"id": id})).unwrap()["components"].clone()
}

#[test]
fn body_add_and_body_remove_are_edits_of_the_document() {
    let mut s = example();
    let answer = s
        .run(
            "body.add",
            &json!({"entity": CRATE, "mass_kg": 20, "friction": 0.6, "restitution": 0.1}),
        )
        .unwrap();
    assert_eq!(
        answer,
        json!({"entity": 1, "body": {"mass_kg": 20.0, "friction": 0.6, "restitution": 0.1, "events": false, "events_above_impulse_ns": null, "centre_of_mass_offset_m": [0.0, 0.0, 0.0], "carry": null}})
    );
    let e = s.document().entity(EntityId(1)).unwrap();
    assert_eq!(
        e.body(),
        Some(&Body {
            events: false,
            events_above_impulse_ns: None,
            carry: None,
            centre_of_mass_offset_m: [0.0; 3],
            mass_kg: Some(20.0),
            friction: Some(0.6),
            restitution: Some(0.1),
        })
    );
    let components = crate_components(&mut s, 1);
    assert_eq!(
        components.as_array().unwrap().last(),
        Some(&json!({"type": "body", "mass_kg": 20.0, "friction": 0.6, "restitution": 0.1})),
        "{components}"
    );
    // One undo step; a field left out keeps what the component had.
    assert_eq!(undo_depth(&s), 1);
    let answer = s
        .run("body.add", &json!({"entity": 1, "friction": 0.9}))
        .unwrap();
    assert_eq!(
        answer["body"],
        json!({"mass_kg": 20.0, "friction": 0.9, "restitution": 0.1, "events": false, "events_above_impulse_ns": null, "centre_of_mass_offset_m": [0.0, 0.0, 0.0], "carry": null})
    );
    s.undo().unwrap();
    assert_eq!(
        s.document()
            .entity(EntityId(1))
            .unwrap()
            .body()
            .unwrap()
            .friction,
        Some(0.6)
    );
    // The text carries only what is set.
    assert!(
        s.document()
            .to_json()
            .unwrap()
            .contains(r#""type": "body""#)
    );
    // Taken off: one undo step, and off an entity that is not a body changes nothing.
    let revision = s.revision();
    assert_eq!(
        s.run("body.remove", &json!({"entity": CRATE})).unwrap(),
        json!({"entity": 1, "removed": true})
    );
    assert!(s.document().entity(EntityId(1)).unwrap().body().is_none());
    assert!(s.revision() > revision);
    assert_eq!(
        s.run("body.remove", &json!({"entity": CRATE})).unwrap(),
        json!({"entity": 1, "removed": false})
    );
    assert_eq!(
        s.run("body.remove", &json!({"entity": "Oak"})).unwrap(),
        json!({"entity": 2, "removed": false})
    );
    assert!(
        !s.document()
            .to_json()
            .unwrap()
            .contains(r#""type": "body""#)
    );
    // `entity.set_component` does the same, and the catalog lists the component.
    let components = s.run("component.list", &json!({})).unwrap();
    let kinds: Vec<&str> = components["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["type"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"body"), "{kinds:?}");
    s.run(
        "entity.set_component",
        &json!({"id": CRATE, "component": {"type": "body"}}),
    )
    .unwrap();
    assert_eq!(
        s.document().entity(EntityId(1)).unwrap().body(),
        Some(&Body::default())
    );
    assert!(
        s.live().is_none(),
        "a body in the document starts moving at sim.start"
    );
}

#[test]
fn while_playing_the_crate_falls_lands_and_is_listed() {
    let mut s = playing_with_body();
    let started = s.live().unwrap();
    assert_eq!(started.rigid_bodies().count(), 1);
    assert!(started.physics().has_terrain());
    let answer = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(answer["bodies"].as_array().unwrap().len(), 1);
    assert_eq!(answer["bodies"][0]["id"], 1);
    assert_eq!(answer["bodies"][0]["name"], CRATE);
    let ground = ground_under_crate(s.document());
    assert_eq!(
        answer["bodies"][0]["position"],
        json!([-6.0, ground + 4.0, 4.0])
    );
    assert_eq!(answer["bodies"][0]["velocity_mps"], json!([0.0, 0.0, 0.0]));
    assert_eq!(answer["bodies"][0]["sleeping"], false);
    assert_eq!(answer["problems"], json!([]));
    let before = answer["hash"].clone().as_str().unwrap().to_string();
    // It falls for a second, and it comes to rest on the valley's ground within ten.
    let answer = s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let fallen = body(&answer)["position"][1].as_f64().unwrap();
    assert!(
        fallen < ground + 3.5,
        "after a second the crate is at {fallen}"
    );
    assert_ne!(answer["hash"].as_str().unwrap(), before);
    let answer = s.run("sim.step", &json!({"seconds": 9})).unwrap();
    let crate_body = body(&answer);
    assert_eq!(crate_body["sleeping"], true, "{crate_body}");
    assert_eq!(answer["problems"], json!([]));
    let [x, y, z] = [
        crate_body["position"][0].as_f64().unwrap(),
        crate_body["position"][1].as_f64().unwrap(),
        crate_body["position"][2].as_f64().unwrap(),
    ];
    // On the ground `query.ground_height` reports under it: never through it, and not
    // hanging above it (the crate may rest on an edge of the slope).
    let ground = s
        .run("query.ground_height", &json!({"x": x, "z": z}))
        .unwrap()["height_m"]
        .as_f64()
        .unwrap();
    assert!(
        (-0.02..=0.6).contains(&(y - ground)),
        "the crate is at {y}; the ground under it is {ground}"
    );
    // A sleeping crate is a stable state: two more seconds leave it where it is.
    let answer = s.run("sim.step", &json!({"seconds": 2})).unwrap();
    assert_eq!(body(&answer)["position"], json!([x, y, z]));
    assert_eq!(body(&answer)["sleeping"], true);
    // The entity is where the body is.
    let e = s.run("entity.get", &json!({"id": CRATE})).unwrap();
    assert_eq!(e["position"], json!([x, y, z]));
    // Kept: the document has the pose and the component, and is valid.
    let s = &mut s;
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    let e = s.document().entity(EntityId(1)).unwrap();
    assert_eq!(e.position, [x, y, z]);
    assert!(e.body().is_some());
    s.document().validate().unwrap();
    s.document().to_json().unwrap();
}

/// The library's ground under a ray, against `query.ground_height`, at the middle of every
/// cell of the example world and at a point in each of its two triangles.
#[test]
fn the_librarys_ground_is_query_ground_height_on_the_example_world_cell_by_cell() {
    // Within a stated tolerance: the library places a sample at a hair of rounding from
    // where the engine's field has it.
    const TOLERANCE_M: f64 = 1.0e-6;
    let mut plain = example();
    plain.run("sim.start", &json!({})).unwrap();
    let physics = plain.live().unwrap().physics();
    assert!(
        !physics.has_terrain(),
        "a world without a body keeps no colliders"
    );
    assert_eq!(
        physics.ray_against_terrain([0.0, 100.0, 0.0], [0.0, -1.0, 0.0], 1000.0),
        None
    );
    plain.run("sim.stop", &json!({})).unwrap();
    let mut s = playing_with_body();
    let field = s
        .live()
        .unwrap()
        .heights()
        .expect("the example world has a terrain")
        .clone();
    let field = &field;
    let [x0, z0] = field.min();
    let top = f64::from(field.height_range().1) + 10.0;
    let (cols, rows) = (field.cols(), field.rows());
    let (mut asked, mut worst) = (0usize, 0.0f64);
    for row in 0..rows - 1 {
        for col in 0..cols - 1 {
            for (fu, fv) in [(0.5, 0.5), (0.8, 0.2), (0.2, 0.8)] {
                let x = x0 + (col as f64 + fu) * field.cell_m();
                let z = z0 + (row as f64 + fv) * field.cell_m();
                let engine = s
                    .run("query.ground_height", &json!({"x": x, "z": z}))
                    .unwrap()["height_m"]
                    .as_f64()
                    .unwrap();
                let hit = s
                    .live()
                    .unwrap()
                    .physics()
                    .ray_against_terrain([x, top, z], [0.0, -1.0, 0.0], 1000.0)
                    .unwrap_or_else(|| panic!("the library has no ground under ({x}, {z})"));
                worst = worst.max((top - hit - engine).abs());
                asked += 1;
            }
        }
    }
    assert!(
        asked == 3 * (cols - 1) * (rows - 1),
        "only {asked} points asked"
    );
    assert!(
        worst <= TOLERANCE_M,
        "the library's ground is {worst} m from the engine's"
    );
}

#[test]
fn the_play_commands_change_the_body_and_its_answer_shows_it() {
    let mut s = playing_with_body();
    s.run("sim.step", &json!({"seconds": 10})).unwrap();
    let answer = s
        .run(
            "body.set_velocity",
            &json!({"entity": CRATE, "velocity_mps": [2, 0, 0], "angular_velocity_dps": [0, 90, 0]}),
        )
        .unwrap();
    assert_eq!(answer["entity"], 1);
    assert_eq!(answer["body"]["velocity_mps"], json!([2.0, 0.0, 0.0]));
    assert_eq!(
        answer["body"]["angular_velocity_dps"],
        json!([0.0, 90.0, 0.0])
    );
    assert_eq!(answer["body"]["sleeping"], false);
    // A field left out keeps its value.
    let answer = s
        .run(
            "body.set_velocity",
            &json!({"entity": CRATE, "velocity_mps": [0, 0, 0]}),
        )
        .unwrap();
    assert_eq!(answer["body"]["velocity_mps"], json!([0.0, 0.0, 0.0]));
    assert_eq!(
        answer["body"]["angular_velocity_dps"],
        json!([0.0, 90.0, 0.0])
    );
    // 20 N·s on a crate of 20 kg is 1 m/s; `at` a corner turns it too.
    let answer = s
        .run(
            "body.impulse",
            &json!({"entity": CRATE, "impulse_ns": [20, 0, 0], "at": [-6.5, 0.5, 3.5]}),
        )
        .unwrap();
    let v = answer["body"]["velocity_mps"].as_array().unwrap();
    assert!(v.iter().all(|c| c.as_f64().unwrap().is_finite()), "{v:?}");
    let w = answer["body"]["angular_velocity_dps"].as_array().unwrap();
    assert!(w.iter().any(|c| c.as_f64().unwrap().abs() > 1.0), "{w:?}");
    // A teleport writes the entity's pose at once, the angles left out staying.
    let answer = s
        .run(
            "body.teleport",
            &json!({"entity": CRATE, "position": [0, 12, 0], "yaw_deg": 45}),
        )
        .unwrap();
    assert_eq!(answer["body"]["position"], json!([0.0, 12.0, 0.0]));
    assert_eq!(answer["body"]["rotation_y_deg"], 45.0);
    let e = s.run("entity.get", &json!({"id": CRATE})).unwrap();
    assert_eq!(
        (e["position"].clone(), e["rotation_y_deg"].clone()),
        (json!([0.0, 12.0, 0.0]), json!(45.0))
    );
    // It falls from there, and lands on the ground again.
    let answer = s.run("sim.step", &json!({"seconds": 10})).unwrap();
    assert_eq!(body(&answer)["sleeping"], true, "{}", body(&answer));
    assert!(body(&answer)["position"][1].as_f64().unwrap() < 5.0);
}

#[test]
fn a_body_added_or_removed_while_playing_moves_from_the_next_tick_or_stops() {
    let mut s = example();
    let ground = ground_under_crate(s.document());
    s.run(
        "entity.set",
        &json!({"id": CRATE, "position": [-6, ground + 4.0, 4]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    assert_eq!(s.live().unwrap().rigid_bodies().count(), 0);
    let answer = s.run("body.add", &json!({"entity": CRATE})).unwrap();
    assert_eq!(
        answer["body"],
        json!({"mass_kg": null, "friction": null, "restitution": null, "events": false, "events_above_impulse_ns": null, "centre_of_mass_offset_m": [0.0, 0.0, 0.0], "carry": null})
    );
    // The document is untouched; the running world has the component.
    assert!(s.document().entity(EntityId(1)).unwrap().body().is_none());
    assert!(
        s.current_world()
            .entity(EntityId(1))
            .unwrap()
            .body()
            .is_some()
    );
    assert_eq!(s.live().unwrap().rigid_bodies().count(), 1);
    assert!(s.live().unwrap().physics().has_terrain());
    s.run("sim.step", &json!({"seconds": 10})).unwrap();
    let resting = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(
        resting["bodies"][0]["sleeping"], true,
        "{}",
        resting["bodies"]
    );
    // An entity moved by hand starts again there, at rest.
    let position = resting["bodies"][0]["position"].clone();
    s.run(
        "entity.set",
        &json!({"id": CRATE, "position": [position[0], position[1].as_f64().unwrap() + 3.0, position[2]]}),
    )
    .unwrap();
    let answer = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(answer["bodies"][0]["velocity_mps"], json!([0.0, 0.0, 0.0]));
    assert_eq!(answer["bodies"][0]["sleeping"], false);
    // Removed while it falls: it stops where it is and keeps the pose.
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    let falling = s.run("sim.state", &json!({})).unwrap();
    let falling = falling["bodies"][0]["position"].clone();
    assert_eq!(
        s.run("body.remove", &json!({"entity": CRATE})).unwrap(),
        json!({"entity": 1, "removed": true})
    );
    assert_eq!(s.live().unwrap().rigid_bodies().count(), 0);
    let answer = s.run("sim.step", &json!({"seconds": 5})).unwrap();
    assert_eq!(answer["bodies"], json!([]));
    let e = s.run("entity.get", &json!({"id": CRATE})).unwrap();
    assert_eq!(e["position"], falling);
    // Kept: the document takes the pose, without a body.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    let e = s.document().entity(EntityId(1)).unwrap();
    assert_eq!(
        e.position,
        [
            falling[0].as_f64().unwrap(),
            falling[1].as_f64().unwrap(),
            falling[2].as_f64().unwrap()
        ]
    );
    assert!(e.body().is_none());
}

#[test]
fn the_journal_replays_the_body_commands() {
    let mut s = with_body();
    s.run("sim.start", &json!({})).unwrap();
    for (command, params) in [
        ("sim.step", json!({"seconds": 1})),
        (
            "body.impulse",
            json!({"entity": CRATE, "impulse_ns": [15, 0, 0], "at": [-6.5, 0.5, 4.5]}),
        ),
        ("sim.step", json!({"seconds": 1})),
        (
            "body.set_velocity",
            json!({"entity": CRATE, "velocity_mps": [0, 0, 3], "angular_velocity_dps": [0, 0, 0]}),
        ),
        ("sim.step", json!({"seconds": 1})),
        (
            "body.teleport",
            json!({"entity": CRATE, "position": [6, 14, -4], "pitch_deg": 20}),
        ),
        ("sim.step", json!({"seconds": 2})),
        (
            "entity.add",
            json!({"name": "Ball", "position": [2, 12, 2], "components": [
                {"type": "shape", "kind": "sphere", "size": [0.6, 0.6, 0.6]},
                {"type": "body", "mass_kg": 2}
            ]}),
        ),
        ("sim.step", json!({"seconds": 2})),
        ("body.remove", json!({"entity": CRATE})),
        (
            "body.impulse",
            json!({"entity": "Ball", "impulse_ns": [0, 0, 2]}),
        ),
        ("sim.step", json!({"seconds": 6})),
    ] {
        s.run(command, &params)
            .unwrap_or_else(|e| panic!("{command}: {e}"));
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["bodies"].as_array().unwrap().len(), 1, "{state}");
    assert_eq!(state["bodies"][0]["name"], "Ball");
    let journal = s.journal().unwrap().clone();
    let recorded: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        recorded,
        [
            "sim.step",
            "body.impulse",
            "sim.step",
            "body.set_velocity",
            "sim.step",
            "body.teleport",
            "sim.step",
            "entity.add",
            "sim.step",
            "body.remove",
            "body.impulse",
            "sim.step",
        ]
    );
    let mut replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None, "{:?}", replay.divergence);
    assert_eq!(replay.hash, state["hash"].as_str().unwrap());
    assert!(replay.hashes_checked >= recorded.len());
    // The second session, replayed, is the first to the bit.
    let again = replay.session.run("sim.state", &json!({})).unwrap();
    assert_eq!(again["bodies"], state["bodies"]);
}

#[test]
fn hostile_values_are_refused_naming_the_field() {
    let mut s = example();
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, "mass_kg": 1e300}),
        &["body.mass_kg"],
    );
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, "mass_kg": 0}),
        &["body.mass_kg"],
    );
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, "friction": -1}),
        &["body.friction"],
    );
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, "restitution": 2}),
        &["body.restitution"],
    );
    // A character stands upright; an oak is neither a shape nor a model.
    refuse(
        &mut s,
        "body.add",
        json!({"entity": "Scout"}),
        &["character"],
    );
    refuse(&mut s, "body.add", json!({"entity": "Oak"}), &["`shape`"]);
    refuse(
        &mut s,
        "body.add",
        json!({"entity": "Nobody"}),
        &["`entity`", "Nobody"],
    );
    refuse(&mut s, "body.add", json!({}), &["missing `entity`"]);
    // The play commands want a simulation.
    refuse(
        &mut s,
        "body.set_velocity",
        json!({"entity": CRATE, "velocity_mps": [0, 0, 0]}),
        &["no simulation is running"],
    );
    let mut s = playing_with_body();
    // Too fast, too much, nothing, and not a body.
    refuse(
        &mut s,
        "body.set_velocity",
        json!({"entity": CRATE, "velocity_mps": [0, -1e300, 0]}),
        &["linear velocity", "400"],
    );
    refuse(
        &mut s,
        "body.set_velocity",
        json!({"entity": CRATE, "angular_velocity_dps": [0, 0, 1e9]}),
        &["angular velocity"],
    );
    refuse(
        &mut s,
        "body.set_velocity",
        json!({"entity": CRATE}),
        &["give `velocity_mps` or `angular_velocity_dps`"],
    );
    refuse(
        &mut s,
        "body.impulse",
        json!({"entity": CRATE, "impulse_ns": [0, 0, 0]}),
        &["does nothing"],
    );
    refuse(
        &mut s,
        "body.impulse",
        json!({"entity": CRATE, "impulse_ns": [1e300, 0, 0]}),
        &["impulse"],
    );
    refuse(
        &mut s,
        "body.impulse",
        json!({"entity": CRATE, "impulse_ns": [8001, 0, 0]}),
        &["linear velocity", "400"],
    );
    refuse(
        &mut s,
        "body.impulse",
        json!({"entity": "Scout", "impulse_ns": [1, 0, 0]}),
        &["no rigid body"],
    );
    refuse(
        &mut s,
        "body.teleport",
        json!({"entity": CRATE, "pitch_deg": 200}),
        &["`pitch_deg`"],
    );
    refuse(
        &mut s,
        "body.teleport",
        json!({"entity": CRATE}),
        &["give `position`"],
    );
    refuse(
        &mut s,
        "body.teleport",
        json!({"entity": CRATE, "position": [1e300, 0, 0]}),
        &["position"],
    );
    // A model whose asset was not measured is a body the simulation could not build: said
    // in `problems`, and the play commands refuse it by name.
    let mut s = example();
    s.run(
        "entity.set_component",
        &json!({"id": "Oak", "component": {"type": "model", "asset": "models/oak.glb"}}),
    )
    .unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": "Oak", "component": {"type": "body"}}),
    )
    .unwrap();
    let answer = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(answer["bodies"], json!([]));
    let problems = answer["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].as_str().unwrap().contains("models/oak.glb"),
        "{problems:?}"
    );
    refuse(
        &mut s,
        "body.impulse",
        json!({"entity": "Oak", "impulse_ns": [1, 0, 0]}),
        &["no rigid body"],
    );
    // Once the host measured the asset, the oak falls.
    s.set_model_bounds(
        [(
            "models/oak.glb".to_string(),
            gamecraft_world::ModelBounds {
                min: [-2.0, 0.0, -2.0],
                max: [2.0, 9.0, 2.0],
            },
        )]
        .into_iter()
        .collect(),
    );
    let answer = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(answer["bodies"].as_array().unwrap().len(), 1, "{answer}");
}

#[test]
fn a_body_rides_its_children_but_no_collider() {
    // A body may have children: while the world plays they ride with it. A child that holds
    // a collider is refused below it, by name, whether asked of an instance or a prefab
    // would place it: its collider would stand inside the body and shove it.
    let mut s = example();
    s.run(
        "prefab.add",
        &json!({"id": "table", "name": "Table", "components": [{"type": "shape", "kind": "box", "size": [2, 1, 1]}],
            "children": [{"name": "Leg", "offset": [0, -0.5, 0], "components": [{"type": "shape", "kind": "box", "size": [0.2, 1, 0.2]}]}]}),
    )
    .unwrap();
    let table = s
        .run("prefab.spawn", &json!({"prefab": "table", "at": [20, 20]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    refuse(&mut s, "body.add", json!({"entity": table}), &["collider"]);
    // The leg as a marker nothing meets: the table is a body above it, and the leg rides.
    s.run(
        "prefab.add",
        &json!({"id": "desk", "name": "Desk", "components": [{"type": "shape", "kind": "box", "size": [2, 1, 1]}],
            "children": [{"name": "Leg", "offset": [0, -0.5, 0], "components": [{"type": "shape", "kind": "box", "size": [0.2, 1, 0.2], "solid": false}]}]}),
    )
    .unwrap();
    let desk = s
        .run(
            "prefab.spawn",
            &json!({"prefab": "desk", "at": [30, 30], "overrides": [{"type": "body"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert!(
        s.document()
            .entity(gamecraft_world::EntityId(desk))
            .is_some_and(|e| e.body().is_some())
    );
    s.document().validate().unwrap();
    // A prefab whose instance would be a body above a child with a collider: nothing is
    // placed, the body being the prefab's.
    s.run(
        "prefab.add",
        &json!({"id": "crate", "components": [{"type": "shape", "kind": "box"}, {"type": "body"}],
            "children": [{"name": "Lid", "offset": [0, 0.6, 0], "components": [{"type": "shape", "kind": "box"}]}]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "crate", "at": [40, 40]}),
        &["children", "collider"],
    );
    // Or an override's.
    refuse(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "table", "at": [50, 50], "overrides": [{"type": "body"}]}),
        &["children", "collider"],
    );
    // A child of an instance is no body either, as before.
    s.run(
        "prefab.add",
        &json!({"id": "tower", "children": [{"name": "Crate", "offset": [0, 4, 0], "components": [{"type": "shape", "kind": "box"}, {"type": "body"}]}]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "tower", "at": [60, 60]}),
        &["parent", "free entity"],
    );
}

#[test]
fn walking_pushes_only_the_light_crate_and_replays() {
    let mut world = gamecraft_world::World::new("Crate lanes", 1);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 32.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(world);
    for (lane, mass) in [(0, 20), (4, 2000)] {
        s.run(
            "entity.add",
            &json!({"name": format!("Crate {lane}"), "position": [0, 0, lane], "components": [
                {"type": "shape", "kind": "box", "size": [1, 1, 1]},
                {"type": "body", "mass_kg": mass}
            ]}),
        )
        .unwrap();
        s.run(
            "entity.add",
            &json!({"name": format!("Walker {lane}"), "position": [-2, 0, lane], "components": [
                {"type": "character"}
            ]}),
        )
        .unwrap();
    }
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let x = |session: &mut Session, name: &str| {
        session.run("entity.get", &json!({"id": name})).unwrap()["position"][0]
            .as_f64()
            .unwrap()
    };
    let light = x(&mut s, "Crate 0");
    let heavy = x(&mut s, "Crate 4");
    for lane in [0, 4] {
        s.run(
            "sim.input",
            &json!({"entity": format!("Walker {lane}"), "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
    }
    let mut closest = f64::INFINITY;
    for _ in 0..120 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
        let gap = x(&mut s, "Crate 4") - x(&mut s, "Walker 4");
        closest = closest.min(gap);
    }
    assert!(
        x(&mut s, "Crate 0") > light + 0.05,
        "light crate did not move"
    );
    assert!((x(&mut s, "Crate 4") - heavy).abs() < 0.001);
    assert!(
        (0.799..0.81).contains(&closest),
        "heavy crate clearance: {closest}"
    );

    let state = s.run("sim.state", &json!({})).unwrap();
    let mut replay = s.journal().unwrap().clone().replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.run("sim.state", &json!({})).unwrap(), state);
}

#[test]
fn a_walker_climbs_a_tipped_body_and_rides_a_translating_crate() {
    let mut world = gamecraft_world::World::new("Moving supports", 1);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 32.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(world);
    for args in [
        json!({"name": "Backing", "position": [0, 0.65, 0], "roll_deg": 12, "components": [
            {"type": "shape", "kind": "box", "size": [5, 0.2, 2]}
        ]}),
        json!({"name": "Ramp", "position": [-0.0416, 0.846, 0], "roll_deg": 12, "components": [
            {"type": "shape", "kind": "box", "size": [4, 0.2, 1]},
            {"type": "body", "mass_kg": 2000, "friction": 1}
        ]}),
        json!({"name": "Climber", "position": [-1, 0.85, 0], "components": [
            {"type": "character"}
        ]}),
        json!({"name": "Platform", "position": [0, 0, 5], "components": [
            {"type": "shape", "kind": "box", "size": [2, 1, 2]},
            {"type": "body", "mass_kg": 2000, "friction": 0}
        ]}),
        json!({"name": "Rider", "position": [0, 1, 5], "components": [
            {"type": "character"}
        ]}),
    ] {
        s.run("entity.add", &args).unwrap();
    }
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Climber", "forward": 1, "yaw_deg": -90}),
    )
    .unwrap();
    s.run(
        "body.set_velocity",
        &json!({"entity": "Platform", "velocity_mps": [2, 0, 0]}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 45})).unwrap();

    let pos = |session: &mut Session, name: &str, axis: usize| {
        session.run("entity.get", &json!({"id": name})).unwrap()["position"][axis]
            .as_f64()
            .unwrap()
    };
    let climbed = pos(&mut s, "Climber", 1);
    assert!(climbed > 1.05, "climber feet at {climbed} m");
    let platform = pos(&mut s, "Platform", 0);
    let rider = pos(&mut s, "Rider", 0);
    assert!(platform > 0.4, "platform reached {platform} m");
    assert!(
        (rider - platform).abs() < 0.02,
        "rider at {rider}, platform at {platform}"
    );
    let feet = pos(&mut s, "Rider", 1);
    let base = pos(&mut s, "Platform", 1);
    assert!(
        (feet - base - 1.0).abs() < 0.001,
        "rider feet at {feet}, platform base at {base}"
    );
}

#[test]
fn sim_state_lists_the_work_of_the_last_tick() {
    // The work of a tick as counts (AGENTS.md rule 18): `sim.state` says what the last tick
    // did, and the physics' part of it is the bodies awake and asleep, the contact pairs,
    // the joints and the wheel casts.
    let mut s = playing_with_body();
    let nothing = json!({
        "solid_tests": 0,
        "character_tests": 0,
        "task_looks": 0,
        "cover_rays": 0,
        "cover_weighs": 0,
        "physics": {
            "awake_bodies": 0,
            "sleeping_bodies": 0,
            "contact_pairs": 0,
            "touching_pairs": 0,
            "joints": 0,
            "wheel_casts": 0,
        },
    });
    // Before the first tick nothing was done.
    assert_eq!(
        s.run("sim.state", &json!({"hash": false})).unwrap()["work"],
        nothing
    );
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    let work = &state["work"];
    assert_eq!(work["physics"]["awake_bodies"], 1, "{work}");
    assert_eq!(work["physics"]["sleeping_bodies"], 0, "{work}");
    assert_eq!(work["physics"]["joints"], 0, "{work}");
    assert_eq!(work["physics"]["wheel_casts"], 0, "{work}");
    // The crate hangs 4 m up: nothing touches yet, and the pairs there are never more than
    // those touching by more than the narrow phase predicts.
    assert!(
        work["physics"]["touching_pairs"].as_u64() <= work["physics"]["contact_pairs"].as_u64(),
        "{work}"
    );
    // Ten seconds on: the crate rests on the ground and sleeps, so the step left it alone,
    // and it holds a contact pair that touches.
    s.run("sim.step", &json!({"ticks": 599})).unwrap();
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    let work = &state["work"];
    assert_eq!(work["physics"]["awake_bodies"], 0, "{work}");
    assert_eq!(work["physics"]["sleeping_bodies"], 1, "{work}");
    assert!(
        work["physics"]["contact_pairs"].as_u64().unwrap() >= 1,
        "the crate touches the ground: {work}"
    );
    // The bodies the state lists agree with the count: the one body sleeps.
    let bodies = state["bodies"].as_array().unwrap();
    assert_eq!(bodies.len(), 1, "{state}");
    assert_eq!(bodies[0]["sleeping"], true, "{state}");
    // The spec of `sim.state` names the work.
    let specs = s.specs();
    let spec = specs.iter().find(|s| s.name == "sim.state").unwrap();
    assert!(
        spec.result.contains("work: {solid_tests, character_tests"),
        "{}",
        spec.result
    );
}

#[test]
fn a_body_beyond_the_cap_of_bodies_is_refused_naming_the_entity_and_the_limit() {
    use gamecraft_world::limits::MAX_RIGID_BODIES;
    let limit = format!("at most {MAX_RIGID_BODIES} rigid bodies");
    // A flat world at the cap of rigid bodies, a metre apart, and one entity more that has
    // no body yet.
    let mut world = gamecraft_world::World::new("at the cap", 1);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    let side = (MAX_RIGID_BODIES as f64).sqrt().ceil() as usize;
    for n in 0..MAX_RIGID_BODIES {
        let box_entity = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Box".into(),
                position: [(n % side) as f64, 0.0, (n / side) as f64],
                components: vec![
                    gamecraft_world::Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [0.5; 3],
                        ..gamecraft_world::Shape::default()
                    }),
                    gamecraft_world::Component::Body(Default::default()),
                ],
                ..gamecraft_world::EntityDraft::default()
            })
            .unwrap();
        if n == 0 {
            assert!(box_entity.0 > 0);
        }
    }
    let first = gamecraft_world::EntityId(1);
    let spare = world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Spare".into(),
            position: [0.0, 0.0, 200.0],
            components: vec![gamecraft_world::Component::Shape(gamecraft_world::Shape {
                kind: gamecraft_world::ShapeKind::Box,
                size: [0.5; 3],
                ..gamecraft_world::Shape::default()
            })],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut s = Session::new(world);
    // While editing: the whole document's count is named, with the limit, and nothing changes.
    let e = refuse(
        &mut s,
        "body.add",
        json!({"entity": spare}),
        &[&limit, &format!("{}", MAX_RIGID_BODIES + 1)],
    );
    assert!(
        e.to_string()
            .contains(&format!("entity {spare}: body is one more"))
            || e.to_string().contains("bodies is a count of"),
        "{e}"
    );
    // While playing: the change is checked as a change, and names the entity whose body
    // would tip the count.
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "body.add",
        json!({"entity": spare}),
        &[
            &format!(
                "entity {spare}: body is one more than the world may hold ({} with it)",
                MAX_RIGID_BODIES + 1
            ),
            &limit,
        ],
    );
    // Taking one off makes room, and the spare gets its body.
    s.run("body.remove", &json!({"entity": first})).unwrap();
    s.run("body.add", &json!({"entity": spare})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    assert_eq!(
        state["work"]["physics"]["awake_bodies"], MAX_RIGID_BODIES as u64,
        "{state}"
    );
    // The spec of `body.add` names the limit.
    let specs = s.specs();
    let spec = specs.iter().find(|s| s.name == "body.add").unwrap();
    assert!(spec.summary.contains(&limit), "{}", spec.summary);
}

#[test]
fn body_add_moves_the_centre_of_mass_in_the_document_and_in_a_running_world() {
    const FIELD: &str = "centre_of_mass_offset_m";
    // In the document: written only when it moves something, kept when left out, taken off
    // with zeros.
    let mut s = example();
    let answer = s
        .run(
            "body.add",
            &json!({"entity": CRATE, "mass_kg": 20, FIELD: [0, -0.2, 0.1]}),
        )
        .unwrap();
    assert_eq!(answer["body"][FIELD], json!([0.0, -0.2, 0.1]));
    let components = crate_components(&mut s, 1);
    assert_eq!(
        components.as_array().unwrap().last(),
        Some(&json!({"type": "body", "mass_kg": 20.0, FIELD: [0.0, -0.2, 0.1]})),
        "{components}"
    );
    let answer = s
        .run("body.add", &json!({"entity": CRATE, "friction": 0.9}))
        .unwrap();
    assert_eq!(answer["body"][FIELD], json!([0.0, -0.2, 0.1]));
    let answer = s
        .run("body.add", &json!({"entity": CRATE, FIELD: [0, 0, 0]}))
        .unwrap();
    assert_eq!(answer["body"][FIELD], json!([0.0, 0.0, 0.0]));
    let components = crate_components(&mut s, 1);
    assert_eq!(
        components.as_array().unwrap().last(),
        Some(&json!({"type": "body", "mass_kg": 20.0, "friction": 0.9})),
        "{components}"
    );
    // Refused, naming the field: beyond the most an offset is, and what is no `[x, y, z]`.
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, FIELD: [0, 100.5, 0]}),
        &["body.centre_of_mass_offset_m[1]", "-100 to 100"],
    );
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, FIELD: [0, 1]}),
        &["`centre_of_mass_offset_m`", "[x, y, z]"],
    );
    refuse(
        &mut s,
        "body.add",
        json!({"entity": CRATE, FIELD: "low"}),
        &["`centre_of_mass_offset_m`", "[x, y, z]"],
    );
    // While the world plays: the crate at rest reports its centre 0.2 m from where it was,
    // with the mass it had, and the document is untouched.
    let mut s = playing_with_body();
    s.run("sim.step", &json!({"seconds": 10})).unwrap();
    let centre = |answer: &Value| -> [f64; 3] {
        serde_json::from_value(body(answer)["centre_of_mass"].clone()).unwrap()
    };
    let state = s.run("sim.state", &json!({})).unwrap();
    let (before, mass) = (centre(&state), body(&state)["mass_kg"].as_f64().unwrap());
    s.run("body.add", &json!({"entity": CRATE, FIELD: [0, -0.2, 0]}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["problems"], json!([]));
    let after = centre(&state);
    let moved = (0..3)
        .map(|i| (after[i] - before[i]) * (after[i] - before[i]))
        .sum::<f64>()
        .sqrt();
    assert!((moved - 0.2).abs() < 1e-6, "{before:?} to {after:?}");
    assert!((body(&state)["mass_kg"].as_f64().unwrap() - mass).abs() < 1e-9);
    assert_eq!(
        s.document()
            .entity(EntityId(1))
            .unwrap()
            .body()
            .unwrap()
            .centre_of_mass_offset_m,
        [0.0; 3]
    );
    assert_eq!(
        s.current_world()
            .entity(EntityId(1))
            .unwrap()
            .body()
            .unwrap()
            .centre_of_mass_offset_m,
        [0.0, -0.2, 0.0]
    );
    // A centre far outside the crate: the simulation leaves the body out and says why,
    // naming the field; the nearest offset brings it back.
    s.run("body.add", &json!({"entity": CRATE, FIELD: [0, 5, 0]}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["bodies"], json!([]), "{state}");
    let problems = state["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    let said = problems[0].as_str().unwrap();
    assert!(
        said.contains("body.centre_of_mass_offset_m") && said.contains("y is 5 m"),
        "{said}"
    );
    s.run("body.add", &json!({"entity": CRATE, FIELD: [0, 1.4, 0]}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["bodies"].as_array().unwrap().len(), 1, "{state}");
}
