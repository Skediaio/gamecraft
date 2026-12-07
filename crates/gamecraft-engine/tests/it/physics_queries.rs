//! Collision layers as world data and the physics queries (`docs/design/physics.md`, *Layers*
//! and *Queries*): `physics.set` names the layers of the document (one undo step; a layer an
//! entity still names cannot go), a `collision` component puts an entity on one, and
//! `query.raycast`, `query.shape_cast`, `query.overlap` and `query.contacts` ask the physics'
//! own colliders while a simulation runs (bodies at the pose of the tick, characters'
//! capsules, solids and the terrain), through `layers` when asked; contact events come for a
//! body that asks for them; and hostile values are refused, naming the field.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 100 m square, 1 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 100.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// Adds an entity with one shape and returns its id.
fn add_shape(s: &mut Session, name: &str, position: [f64; 3], shape: Value) -> u64 {
    let mut c = shape;
    c["type"] = json!("shape");
    s.run(
        "entity.add",
        &json!({"name": name, "position": position, "components": [c]}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

/// A flat world with a solid block of 2 m at the origin, playing.
fn playing_with_block() -> (Session, u64) {
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    s.run("sim.start", &json!({})).unwrap();
    (s, id)
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn assert_vec(v: &Value, want: [f64; 3]) {
    let got: Vec<f64> = v.as_array().unwrap().iter().map(num).collect();
    assert!(
        got.iter().zip(want).all(|(g, w)| close(*g, w)),
        "{got:?} is not {want:?}"
    );
}

/// The collision layers `world.inspect` lists.
fn layers(s: &mut Session) -> Value {
    s.run("world.inspect", &json!({"entities": false})).unwrap()["collision_layers"].clone()
}

fn sweep(s: &mut Session, from: [f64; 3], to: [f64; 3], shape: Value) -> Value {
    s.run(
        "query.shape_cast",
        &json!({"from": from, "to": to, "shape": shape}),
    )
    .unwrap()
}

fn place(s: &mut Session, at: [f64; 3], shape: Value) -> Value {
    s.run("query.overlap", &json!({"at": at, "shape": shape}))
        .unwrap()
}

fn sphere(radius: f64) -> Value {
    json!({"kind": "sphere", "radius": radius})
}

// ---------------------------------------------------------------------------------------------
// physics.set and the collision component

#[test]
fn physics_set_names_the_layers_of_the_document_and_takes_them_away() {
    let mut s = flat();
    assert_eq!(layers(&mut s), json!(["default"]));
    let answer = s
        .run("physics.set", &json!({"layers": ["props", "fx"]}))
        .unwrap();
    // The weight a character passes a loose item under is said with the layers (5 unless set).
    assert_eq!(
        answer,
        json!({"physics": {"layers": ["default", "props", "fx"], "pass_over_kg": 5.0}})
    );
    assert_eq!(layers(&mut s), json!(["default", "props", "fx"]));
    assert_eq!(undo_depth(&s), 1);
    // `default` may be listed, first only.
    let answer = s
        .run("physics.set", &json!({"layers": ["default", "fx"]}))
        .unwrap();
    assert_eq!(
        answer,
        json!({"physics": {"layers": ["default", "fx"], "pass_over_kg": 5.0}})
    );
    // A layer an entity still names cannot go.
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "collision", "layer": "fx"}}),
    )
    .unwrap();
    refuse(
        &mut s,
        "physics.set",
        json!({"enabled": false}),
        &["physics.set", "fx", "collision.layer"],
    );
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "collision"}),
    )
    .unwrap();
    let answer = s.run("physics.set", &json!({"enabled": false})).unwrap();
    assert_eq!(
        answer,
        json!({"physics": {"layers": ["default"], "pass_over_kg": 5.0}})
    );
    assert_eq!(layers(&mut s), json!(["default"]));
}

#[test]
fn a_layer_list_that_is_not_well_formed_is_refused_naming_it() {
    let mut s = flat();
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": ["props", "props"]}),
        &["layers[1]", "props"],
    );
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": ["props", "default"]}),
        &["layers[1]", "default"],
    );
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": ["a layer"]}),
        &["layers[0]", "a layer"],
    );
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": [7]}),
        &["layers[0]"],
    );
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": "props"}),
        &["layers"],
    );
    let many: Vec<String> = (0..16).map(|i| format!("l{i}")).collect();
    refuse(
        &mut s,
        "physics.set",
        json!({"layers": many}),
        &["16", "at most 16 layers"],
    );
    refuse(
        &mut s,
        "physics.set",
        json!({"enabled": false, "layers": ["props"]}),
        &["enabled", "layers"],
    );
    assert_eq!(layers(&mut s), json!(["default"]));
}

#[test]
fn a_collision_component_names_layers_the_world_has() {
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": id, "component": {"type": "collision", "layer": "props"}}),
        &["layer", "props", "physics.set"],
    );
    s.run("physics.set", &json!({"layers": ["props", "fx"]}))
        .unwrap();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": id, "component": {"type": "collision", "collides_with": ["nope"]}}),
        &["collides_with", "nope"],
    );
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "collision", "layer": "props", "collides_with": ["default", "fx"]}}),
    )
    .unwrap();
    // The layers of the running world follow the document at once.
    s.run("sim.start", &json!({})).unwrap();
    let hit = sweep(
        &mut s,
        [0.3, 1.0, 10.0],
        [0.3, 1.0, 0.0],
        json!({"kind": "sphere", "radius": 0.25}),
    );
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["entity"], json!(id));
    let missed = s
        .run(
            "query.shape_cast",
            &json!({"from": [0.3, 1.0, 10.0], "to": [0.3, 1.0, 0.0], "shape": sphere(0.25), "layers": ["fx"]}),
        )
        .unwrap();
    assert_eq!(missed, json!({"hit": false}));
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "collision", "layer": "fx", "collides_with": ["fx"]}}),
    )
    .unwrap();
    // Moved to `fx` at once: no longer on `props`, found on `fx`, and by a query that looks
    // at every layer.
    let looking = |s: &mut Session, layers: Value| {
        s.run(
            "query.shape_cast",
            &json!({"from": [0.3, 1.0, 10.0], "to": [0.3, 1.0, 0.0], "shape": sphere(0.25), "layers": layers}),
        )
        .unwrap()
    };
    assert_eq!(looking(&mut s, json!(["props"])), json!({"hit": false}));
    assert_eq!(looking(&mut s, json!(["fx"]))["entity"], json!(id));
    assert_eq!(
        sweep(&mut s, [0.3, 1.0, 10.0], [0.3, 1.0, 0.0], sphere(0.25))["entity"],
        json!(id)
    );
}

#[test]
fn a_table_moves_the_hash_only_while_it_is_there() {
    // The table is document data, like the triggers: the running world's text holds it while
    // it is there, and a world without one hashes as every world did.
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 5.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("body.add", &json!({"entity": id, "mass_kg": 20}))
        .unwrap();
    let plain = s.run("sim.start", &json!({})).unwrap()["hash"].clone();
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let stepped = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    s.run("sim.stop", &json!({})).unwrap();
    s.run("physics.set", &json!({"layers": ["props", "fx"]}))
        .unwrap();
    let layered = s.run("sim.start", &json!({})).unwrap()["hash"].clone();
    assert_ne!(plain, layered);
    s.run("sim.stop", &json!({})).unwrap();
    // An entity on a layer hashes as one without it.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "collision", "layer": "fx"}}),
    )
    .unwrap();
    let on_layer = s.run("sim.start", &json!({})).unwrap()["hash"].clone();
    assert_ne!(on_layer, layered);
    s.run("sim.stop", &json!({})).unwrap();
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "collision"}),
    )
    .unwrap();
    s.run("physics.set", &json!({"enabled": false})).unwrap();
    let again = s.run("sim.start", &json!({})).unwrap()["hash"].clone();
    assert_eq!(again, plain);
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    assert_eq!(s.run("sim.state", &json!({})).unwrap()["hash"], stepped);
}

// ---------------------------------------------------------------------------------------------
// query.raycast through the physics

#[test]
fn a_ray_meets_a_body_at_the_pose_of_the_tick_and_a_character() {
    let mut s = flat();
    let body = add_shape(
        &mut s,
        "Crate",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("body.add", &json!({"entity": body, "mass_kg": 20}))
        .unwrap();
    let scout = s
        .run(
            "entity.add",
            &json!({"name": "Scout", "position": [3.0, 0.0, 0.0], "components": [{"type": "character"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0.25, 0.5, 5.0], "direction": [0.0, 0.0, -1.0]}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true));
    assert_eq!(r["kind"], json!("body"));
    assert_eq!(r["entity"], json!(body));
    assert_eq!(r["name"], json!("Crate"));
    assert_eq!(r["solid"], json!(true));
    assert_vec(&r["point"], [0.25, 0.5, 0.5]);
    assert_vec(&r["normal"], [0.0, 0.0, 1.0]);
    assert!(close(num(&r["distance_m"]), 4.5));
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [3.0, 1.2, 5.0], "direction": [0.0, 0.0, -1.0]}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true));
    assert_eq!(r["kind"], json!("character"));
    assert_eq!(r["entity"], json!(scout));
    assert_eq!(r["name"], json!("Scout"));
    // After a step the body has fallen nowhere (it rests); a teleported body is met where it is.
    s.run(
        "body.teleport",
        &json!({"entity": body, "position": [4.0, 0.0, 0.0]}),
    )
    .unwrap();
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [4.25, 0.5, 5.0], "direction": [0.0, 0.0, -1.0]}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true));
    assert_eq!(r["entity"], json!(body));
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0.25, 0.5, 5.0], "direction": [0.0, 0.0, -1.0]}),
        )
        .unwrap();
    assert_eq!(r, json!({"hit": false}));
    // Not playing, the document answers: the shape of the entity where the document has it
    // (the teleport was the running world's), as before.
    s.run("sim.stop", &json!({})).unwrap();
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0.25, 0.5, 5.0], "direction": [0.0, 0.0, -1.0]}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true));
    assert_eq!(r["kind"], json!("entity"));
}

#[test]
fn a_ray_looks_only_at_the_layers_asked_for() {
    let mut s = flat();
    let body = add_shape(
        &mut s,
        "Crate",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("physics.set", &json!({"layers": ["props"]})).unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": body, "component": {"type": "collision", "layer": "props"}}),
    )
    .unwrap();
    s.run("body.add", &json!({"entity": body, "mass_kg": 20}))
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let ray = |s: &mut Session, layers: Value| {
        s.run(
            "query.raycast",
            &json!({"origin": [0.25, 0.5, 5.0], "direction": [0.0, 0.0, -1.0], "layers": layers}),
        )
        .unwrap()
    };
    assert_eq!(ray(&mut s, json!(["props"]))["hit"], json!(true));
    assert_eq!(ray(&mut s, json!(["default"])), json!({"hit": false}));
    assert_eq!(ray(&mut s, json!(["default", "props"]))["hit"], json!(true));
    // The same names, for the same reasons, as every query.
    refuse(
        &mut s,
        "query.raycast",
        json!({"origin": [0.0, 1.0, 0.0], "direction": [0.0, 0.0, -1.0], "layers": ["nope"]}),
        &["layers", "nope", "props"],
    );
    refuse(
        &mut s,
        "query.raycast",
        json!({"origin": [0.0, 1.0, 0.0], "direction": [0.0, 0.0, -1.0], "layers": []}),
        &["layers", "empty"],
    );
    refuse(
        &mut s,
        "query.raycast",
        json!({"origin": [0.0, 1.0, 0.0], "direction": [0.0, 0.0, -1.0], "layers": "props"}),
        &["layers"],
    );
}

// ---------------------------------------------------------------------------------------------
// query.shape_cast

#[test]
fn a_swept_sphere_reports_the_solid_it_meets_first() {
    let (mut s, id) = playing_with_block();
    let hit = sweep(&mut s, [0.3, 1.0, 10.0], [0.3, 1.0, 0.0], sphere(0.25));
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["kind"], json!("solid"));
    assert_eq!(hit["entity"], json!(id));
    assert_eq!(hit["name"], json!("Block"));
    assert!(close(num(&hit["time_of_impact"]), 0.875), "{hit}");
    assert!(close(num(&hit["distance_m"]), 8.75), "{hit}");
    assert_vec(&hit["point"], [0.3, 1.0, 1.0]);
    assert_vec(&hit["normal"], [0.0, 0.0, 1.0]);
    assert!(hit.get("inside").is_none(), "{hit}");
    // Short of the block: nothing.
    assert_eq!(
        sweep(&mut s, [0.3, 1.0, 10.0], [0.3, 1.0, 2.0], sphere(0.25)),
        json!({"hit": false})
    );
    // Started inside: met at once.
    let hit = sweep(&mut s, [0.3, 1.0, 0.9], [0.3, 1.0, -5.0], sphere(0.25));
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["entity"], json!(id));
    assert_eq!(hit["inside"], json!(true));
    assert!(close(num(&hit["time_of_impact"]), 0.0), "{hit}");
    // The ground, swept downwards: met where its surface is.
    let hit = sweep(&mut s, [20.0, 5.0, 20.0], [20.0, -5.0, 20.0], sphere(0.5));
    assert_eq!(hit["kind"], json!("terrain"), "{hit}");
    assert!(hit.get("entity").is_none(), "{hit}");
    assert_vec(&hit["point"], [20.0, 0.0, 20.0]);
    assert!(close(num(&hit["time_of_impact"]), 0.45), "{hit}");
    assert_vec(&hit["normal"], [0.0, 1.0, 0.0]);
}

#[test]
fn a_swept_shape_is_turned_by_its_rotation() {
    let (mut s, id) = playing_with_block();
    // A box 2 m long in z, turned a quarter: its short side faces the sweep.
    let quarter = [0.0, 2.0f64.sqrt() / 2.0, 0.0, 2.0f64.sqrt() / 2.0];
    let long = json!({"kind": "box", "half": [0.5, 0.5, 2.0]});
    let hit = s
        .run(
            "query.shape_cast",
            &json!({"from": [0.3, 1.0, 10.0], "to": [0.3, 1.0, 0.0], "shape": long}),
        )
        .unwrap();
    assert_eq!(hit["entity"], json!(id));
    assert!(close(num(&hit["time_of_impact"]), 0.7), "{hit}");
    let hit = s
        .run(
            "query.shape_cast",
            &json!({"from": [0.3, 1.0, 10.0], "to": [0.3, 1.0, 0.0], "shape": long, "rotation": quarter}),
        )
        .unwrap();
    assert!(close(num(&hit["time_of_impact"]), 0.85), "{hit}");
    // A capsule of radius 0.5 and half height 1, swept at the height of the block's top
    // with its feet 0.5 m off the ground.
    let capsule = json!({"kind": "capsule", "radius": 0.5, "half_height": 1.0});
    let hit = s
        .run(
            "query.shape_cast",
            &json!({"from": [0.3, 2.0, 10.0], "to": [0.3, 2.0, 0.0], "shape": capsule}),
        )
        .unwrap();
    // Upright: its radius meets the block.
    assert!(hit.get("inside").is_none(), "{hit}");
    assert!(close(num(&hit["time_of_impact"]), 0.85), "{hit}");
    // With its feet in the ground: met by the terrain at once, where it stands.
    let hit = s
        .run(
            "query.shape_cast",
            &json!({"from": [20.0, 1.0, 10.0], "to": [20.0, 1.0, 0.0], "shape": capsule}),
        )
        .unwrap();
    assert_eq!(hit["kind"], json!("terrain"), "{hit}");
    assert_eq!(hit["inside"], json!(true), "{hit}");
}

#[test]
fn a_sweep_meets_bodies_and_characters_and_looks_at_the_layers_asked_for() {
    let mut s = flat();
    let body = add_shape(
        &mut s,
        "Crate",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("physics.set", &json!({"layers": ["props"]})).unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": body, "component": {"type": "collision", "layer": "props"}}),
    )
    .unwrap();
    s.run("body.add", &json!({"entity": body, "mass_kg": 20}))
        .unwrap();
    let scout = s
        .run(
            "entity.add",
            &json!({"name": "Scout", "position": [3.0, 0.0, 0.0], "components": [{"type": "character"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let hit = sweep(&mut s, [0.25, 0.5, 10.0], [0.25, 0.5, -10.0], sphere(0.25));
    assert_eq!(hit["kind"], json!("body"), "{hit}");
    assert_eq!(hit["entity"], json!(body));
    // On the crate's face nearest to where the sweep started.
    assert_vec(&hit["point"], [0.25, 0.5, 0.5]);
    let hit = sweep(&mut s, [3.0, 1.2, 10.0], [3.0, 1.2, -10.0], sphere(0.25));
    assert_eq!(hit["kind"], json!("character"), "{hit}");
    assert_eq!(hit["entity"], json!(scout));
    let with = |s: &mut Session, layers: Value| {
        s.run(
            "query.shape_cast",
            &json!({"from": [0.25, 0.5, 10.0], "to": [0.25, 0.5, -10.0], "shape": sphere(0.25), "layers": layers}),
        )
        .unwrap()
    };
    assert_eq!(with(&mut s, json!(["props"]))["kind"], json!("body"));
    // A layer the world does not have: an error naming it and the ones it has.
    refuse(
        &mut s,
        "query.shape_cast",
        json!({"from": [0.25, 0.5, 10.0], "to": [0.25, 0.5, -10.0], "shape": sphere(0.25), "layers": ["fx"]}),
        &["layers", "fx", "props"],
    );
    // On a layer the query does not look at, the body is not met at all (the sweep is
    // above the ground).
    assert_eq!(with(&mut s, json!(["default"])), json!({"hit": false}));
}

#[test]
fn a_sweep_with_hostile_values_is_refused_naming_the_field() {
    let (mut s, _) = playing_with_block();
    let good = json!({"from": [0.3, 1.0, 10.0], "to": [0.3, 1.0, 0.0], "shape": sphere(0.25)});
    let mut p = good.clone();
    p.as_object_mut().unwrap().remove("to");
    refuse(&mut s, "query.shape_cast", p, &["`to`"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "cone", "radius": 1.0});
    refuse(&mut s, "query.shape_cast", p, &["shape.kind", "cone"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "sphere"});
    refuse(&mut s, "query.shape_cast", p, &["shape", "radius"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "sphere", "radius": 0.0});
    refuse(&mut s, "query.shape_cast", p, &["shape.radius", "0"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "sphere", "radius": -1.0});
    refuse(&mut s, "query.shape_cast", p, &["shape.radius"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "box", "half": [1.0, 1.0]});
    refuse(&mut s, "query.shape_cast", p, &["shape.half", "three"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "box", "half": [1.0, 0.0, 1.0]});
    refuse(&mut s, "query.shape_cast", p, &["shape.half"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "sphere", "radius": 0.5, "half": [1.0, 1.0, 1.0]});
    refuse(&mut s, "query.shape_cast", p, &["shape", "half"]);
    let mut p = good.clone();
    p["shape"] = json!({"kind": "capsule", "radius": 0.5});
    refuse(&mut s, "query.shape_cast", p, &["shape", "half_height"]);
    let mut p = good.clone();
    p["rotation"] = json!([0.0, 0.0, 0.0, 2.0]);
    refuse(&mut s, "query.shape_cast", p, &["rotation", "length 1"]);
    let mut p = good.clone();
    p["rotation"] = json!([0.0, 0.0, 1.0]);
    refuse(&mut s, "query.shape_cast", p, &["rotation", "four"]);
    let mut p = good.clone();
    p["layers"] = json!(["nope"]);
    refuse(&mut s, "query.shape_cast", p, &["layers", "nope"]);
    let mut p = good.clone();
    p["layers"] = json!([]);
    refuse(&mut s, "query.shape_cast", p, &["layers", "empty"]);
    let mut p = good.clone();
    p["to"] = json!([0.3, 1.0, 10.0]);
    refuse(&mut s, "query.shape_cast", p, &["`to`"]);
    let mut p = good.clone();
    p["from"] = json!([0.3, 1.0e30, 10.0]);
    refuse(&mut s, "query.shape_cast", p, &["`from`"]);
    // Only while a simulation runs.
    s.run("sim.stop", &json!({})).unwrap();
    refuse(
        &mut s,
        "query.shape_cast",
        good,
        &["query.shape_cast", "no simulation is running", "sim.start"],
    );
}

// ---------------------------------------------------------------------------------------------
// query.overlap

#[test]
fn an_overlap_lists_the_solids_bodies_and_characters_it_touches_and_the_terrain() {
    let mut s = flat();
    let block = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    let crate_id = add_shape(
        &mut s,
        "Crate",
        [5.0, 0.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("body.add", &json!({"entity": crate_id, "mass_kg": 20}))
        .unwrap();
    let scout = s
        .run(
            "entity.add",
            &json!({"name": "Scout", "position": [10.0, 0.0, 0.0], "components": [{"type": "character"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    // Over the block's corner and the ground, short of the crate.
    let got = place(
        &mut s,
        [1.5, 0.5, 1.5],
        json!({"kind": "box", "half": [1.0, 1.0, 1.0]}),
    );
    assert_eq!(got["terrain"], json!(true), "{got}");
    assert_eq!(
        got["entities"],
        json!([{"id": block, "name": "Block", "kind": "solid"}])
    );
    let got = place(&mut s, [5.0, 0.5, 0.0], sphere(0.1));
    assert_eq!(
        got,
        json!({"entities": [{"id": crate_id, "name": "Crate", "kind": "body"}], "terrain": false})
    );
    let got = place(&mut s, [10.0, 1.2, 0.0], sphere(0.1));
    assert_eq!(
        got,
        json!({"entities": [{"id": scout, "name": "Scout", "kind": "character"}], "terrain": false})
    );
    // A big box over everything, once each, in id order.
    let got = place(
        &mut s,
        [5.0, 1.0, 0.0],
        json!({"kind": "box", "half": [6.0, 1.0, 1.0]}),
    );
    let ids: Vec<u64> = got["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, vec![block, crate_id, scout]);
    // Nothing there.
    assert_eq!(
        place(&mut s, [-20.0, 3.0, 0.0], sphere(0.5)),
        json!({"entities": [], "terrain": false})
    );
    // Only the layers asked for.
    s.run(
        "entity.set_component",
        &json!({"id": crate_id, "component": {"type": "collision", "layer": "default"}}),
    )
    .unwrap();
    s.run("physics.set", &json!({"layers": ["props"]})).unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": crate_id, "component": {"type": "collision", "layer": "props"}}),
    )
    .unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": block, "component": {"type": "collision", "layer": "props"}}),
    )
    .unwrap();
    let got = s
        .run(
            "query.overlap",
            &json!({"at": [5.0, 1.0, 0.0], "shape": {"kind": "box", "half": [6.0, 1.0, 1.0]}, "layers": ["default"]}),
        )
        .unwrap();
    assert_eq!(
        got["entities"],
        json!([{"id": scout, "name": "Scout", "kind": "character"}])
    );
    let got = s
        .run(
            "query.overlap",
            &json!({"at": [5.0, 1.0, 0.0], "shape": {"kind": "box", "half": [6.0, 1.0, 1.0]}, "layers": ["props"]}),
        )
        .unwrap();
    let ids: Vec<u64> = got["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, vec![block, crate_id]);
}

#[test]
fn an_overlap_with_hostile_values_is_refused_naming_the_field() {
    let (mut s, _) = playing_with_block();
    refuse(
        &mut s,
        "query.overlap",
        json!({"shape": sphere(0.5)}),
        &["query.overlap", "`at`"],
    );
    refuse(
        &mut s,
        "query.overlap",
        json!({"at": [0.0, 1.0, 0.0]}),
        &["`shape`"],
    );
    refuse(
        &mut s,
        "query.overlap",
        json!({"at": [0.0, 1.0, 0.0], "shape": {"kind": "box", "half": [1.0, 1.0, 1.0]}, "rotation": [0.0, 0.0, 0.0, 0.0]}),
        &["rotation", "length 1"],
    );
    refuse(
        &mut s,
        "query.overlap",
        json!({"at": [0.0, 1.0, 0.0], "shape": sphere(0.5), "layers": ["nope"]}),
        &["layers", "nope"],
    );
    s.run("sim.stop", &json!({})).unwrap();
    refuse(
        &mut s,
        "query.overlap",
        json!({"at": [0.0, 1.0, 0.0], "shape": sphere(0.5)}),
        &["query.overlap", "no simulation is running"],
    );
}

// ---------------------------------------------------------------------------------------------
// query.contacts and contact events

/// A flat world with a 20 kg crate falling from 5 m, playing; stepped until it rests.
fn resting(on_events: Value) -> (Session, u64) {
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Crate",
        [0.0, 5.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    let mut body = json!({"entity": id, "mass_kg": 20});
    for (k, v) in on_events.as_object().unwrap() {
        body[k] = v.clone();
    }
    s.run("body.add", &body).unwrap();
    s.run("sim.start", &json!({})).unwrap();
    (s, id)
}

#[test]
fn contacts_list_what_touches_a_body() {
    let (mut s, id) = resting(json!({}));
    // In the air: nothing.
    let got = s
        .run("query.contacts", &json!({"entity": "Crate"}))
        .unwrap();
    assert_eq!(got, json!({"entity": id, "contacts": []}));
    let stepped = s.run("sim.step", &json!({"seconds": 4})).unwrap();
    assert!(stepped["bodies"][0]["sleeping"] == json!(true), "{stepped}");
    let got = s
        .run("query.contacts", &json!({"entity": "Crate"}))
        .unwrap();
    let contacts = got["contacts"].as_array().unwrap();
    assert_eq!(contacts.len(), 1, "{got}");
    let terrain = &contacts[0];
    assert_eq!(terrain["entity"], Value::Null, "{terrain}");
    assert_eq!(terrain["kind"], json!("terrain"));
    assert!(num(&terrain["depth_m"]) >= 0.0, "{terrain}");
    assert!(num(&terrain["impulse_ns"]) > 0.0, "{terrain}");
    // Its weight over a tick, within a half (it settled a moment or two ago).
    let weight = 20.0 * 9.81 / 60.0;
    assert!(
        num(&terrain["impulse_ns"]) > 0.5 * weight && num(&terrain["impulse_ns"]) < 1.5 * weight,
        "{terrain}: about {weight}"
    );
    // Pushed up: within a tenth of a degree.
    let normal = &terrain["normal"];
    assert!(
        (num(&normal[0]).abs() < 2.0e-3)
            && (num(&normal[1]) - 1.0).abs() < 2.0e-3
            && num(&normal[2]).abs() < 2.0e-3,
        "{terrain}"
    );
    let y = terrain["point"].as_array().unwrap()[1].as_f64().unwrap();
    assert!((y - 0.0).abs() < 1.0e-3, "{terrain}");
    // A second crate on top of it.
    let top = add_shape(
        &mut s,
        "Top",
        [0.0, 7.0, 0.0],
        json!({"kind": "box", "size": [1, 1, 1]}),
    );
    s.run("body.add", &json!({"entity": top, "mass_kg": 10}))
        .unwrap();
    let stepped = s.run("sim.step", &json!({"seconds": 5})).unwrap();
    let sleeping: Vec<bool> = stepped["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["sleeping"] == json!(true))
        .collect();
    assert_eq!(sleeping, vec![true, true], "{stepped}");
    let got = s
        .run("query.contacts", &json!({"entity": "Crate"}))
        .unwrap();
    let contacts = got["contacts"].as_array().unwrap();
    assert_eq!(contacts.len(), 2, "{got}");
    assert_eq!(contacts[0]["entity"], json!(top), "{got}");
    assert_eq!(contacts[0]["name"], json!("Top"));
    assert_eq!(contacts[0]["kind"], json!("body"));
    assert!(num(&contacts[0]["impulse_ns"]) > 0.0, "{got}");
    assert!(
        num(&contacts[0]["point"].as_array().unwrap()[1]) > 0.9,
        "{got}"
    );
    assert_eq!(contacts[1]["kind"], json!("terrain"), "{got}");
    let got = s.run("query.contacts", &json!({"entity": top})).unwrap();
    assert_eq!(got["contacts"].as_array().unwrap().len(), 1, "{got}");
    assert_eq!(got["contacts"][0]["entity"], json!(id), "{got}");
    // The command takes no layers: it says what it takes.
    refuse(
        &mut s,
        "query.contacts",
        json!({"entity": "Top", "layers": ["default"]}),
        &["unknown parameter `layers`"],
    );
}

#[test]
fn contacts_are_refused_for_what_is_no_body_and_without_a_simulation() {
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    refuse(
        &mut s,
        "query.contacts",
        json!({"entity": id}),
        &["query.contacts", "no simulation is running", "sim.start"],
    );
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "query.contacts",
        json!({"entity": id}),
        &["query.contacts", "is not a rigid body", "body"],
    );
    refuse(
        &mut s,
        "query.contacts",
        json!({"entity": "Nobody"}),
        &["query.contacts", "Nobody"],
    );
    refuse(
        &mut s,
        "query.contacts",
        json!({}),
        &["query.contacts", "`entity`"],
    );
}

#[test]
fn a_body_that_asks_for_events_raises_one_when_it_begins_to_touch() {
    let (mut s, id) = resting(json!({"events": true}));
    let stepped = s.run("sim.step", &json!({"seconds": 4})).unwrap();
    let events: Vec<&Value> = stepped["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == json!("hit") && e.get("impulse_ns").is_some())
        .collect();
    assert_eq!(events.len(), 1, "one contact, one event: {stepped}");
    let event = events[0];
    assert_eq!(event["who"], json!(id), "{event}");
    assert_eq!(event["target"], Value::Null, "{event}");
    assert!(num(&event["impulse_ns"]) >= 50.0, "{event}");
    // A crate of 20 kg falling 5 m: the impulse is about mass x the speed it landed with.
    let speed = (2.0 * 9.81 * 5.0f64).sqrt();
    assert!(num(&event["impulse_ns"]) > 0.5 * 20.0 * speed, "{event}");
    assert_vec(&event["normal"], [0.0, 1.0, 0.0]);
    assert_eq!(event["who"], json!(id), "{event}");
    assert!(num(&event["depth_m"]) > 0.0, "{event}");
    // Resting on is not a new contact: none in the next seconds.
    let stepped = s.run("sim.step", &json!({"seconds": 2})).unwrap();
    assert!(
        stepped["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != json!("hit") || e.get("impulse_ns").is_none()),
        "{stepped}"
    );
    // Without `events`, or above the threshold, nothing.
    let (mut quiet, _) = resting(json!({}));
    let stepped = quiet.run("sim.step", &json!({"seconds": 4})).unwrap();
    assert!(
        stepped["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != json!("hit") || e.get("impulse_ns").is_none()),
        "{stepped}"
    );
    let (mut picky, _) = resting(json!({"events": true, "events_above_impulse_ns": 1.0e6}));
    let stepped = picky.run("sim.step", &json!({"seconds": 4})).unwrap();
    assert!(
        stepped["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != json!("hit") || e.get("impulse_ns").is_none()),
        "{stepped}"
    );
}
