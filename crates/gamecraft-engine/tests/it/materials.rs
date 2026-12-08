//! The materials and the surfaces of a world by command (`material_cmds.rs`): `material.add`
//! makes a material an entity's `made_of`, the terrain and one of its layers can name; a
//! `made_of` on a terrain layer is what a wheel, a round, a foot and the ground queries find
//! where the layer covers most, in place of the terrain's own material; `surface.set` is the
//! world's own row of what a tyre finds on a material; `material.remove` refuses while
//! something names the material, and names each.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{self, undo_depth};
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn seconds(s: &mut Session, seconds: u32) {
    run(s, "sim.step", json!({"seconds": seconds}));
}

/// A flat world of the material `ground` (in the world's `materials`) with a car on tyres at
/// (0, 20), facing north. Not started.
fn car_world(ground: &str) -> Session {
    let mut s = Session::new(gamecraft_world::World::new("materials", 7));
    run(
        &mut s,
        "material.add",
        json!({"name": ground, "resistance_mpa": 2.0, "density_kg_m3": 1600}),
    );
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4, "material": ground}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "engine_force_n": 4000, "drag": 40, "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 220},
                {"position": [0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 220},
                {"position": [-0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 220},
                {"position": [0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 220}
            ]}
        ]}),
    );
    s
}

/// The car's wheels as `vehicle.inspect` reads them.
fn wheels(s: &mut Session) -> Vec<Value> {
    run(s, "vehicle.inspect", json!({"entity": "Car"}))["wheels"]
        .as_array()
        .unwrap()
        .clone()
}

fn ground(s: &mut Session, x: f64, z: f64) -> Value {
    run(s, "query.ground_height", json!({"x": x, "z": z}))
}

#[test]
fn material_add_makes_the_name_the_terrain_and_an_entity_can_have_and_undo_takes_it_out() {
    let mut s = Session::new(gamecraft_world::World::new("materials", 1));
    assert_eq!(
        run(&mut s, "material.list", json!({})),
        json!({"materials": {}, "surfaces": {}})
    );
    // Before the material: the terrain refuses the name by it.
    let said = s
        .run("terrain.set", &json!({"kind": "flat", "material": "mud"}))
        .unwrap_err();
    assert!(
        said.to_string().contains("no material has that name"),
        "{said}"
    );
    let answer = run(
        &mut s,
        "material.add",
        json!({"name": "mud", "resistance_mpa": 2.0, "density_kg_m3": 1600, "hard": false}),
    );
    assert_eq!(answer["name"], json!("mud"));
    assert_eq!(answer["material"]["resistance_mpa"], json!(2.0));
    assert_eq!(answer["material"]["density_kg_m3"], json!(1600.0));
    // Written only when not the default, as the file writes it.
    assert!(answer["material"].get("hard").is_none(), "{answer}");
    assert!(answer["material"].get("ricochet_deg").is_none(), "{answer}");
    assert!(answer["material"].get("wear").is_none(), "{answer}");
    let listed = run(&mut s, "material.list", json!({}));
    assert_eq!(listed["materials"]["mud"], answer["material"]);
    let depth = undo_depth(&s);
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "material": "mud"}),
    );
    assert_eq!(ground(&mut s, 0.0, 0.0)["material"], json!("mud"));
    // A material of the same name is replaced, one undo step each.
    let answer = run(&mut s, "material.add", json!({"name": "mud"}));
    assert_eq!(answer["material"]["resistance_mpa"], json!(100.0));
    assert_eq!(undo_depth(&s), depth + 2);
    s.undo().unwrap();
    assert_eq!(
        run(&mut s, "material.list", json!({}))["materials"]["mud"]["resistance_mpa"],
        json!(2.0)
    );
    // An entity's made_of takes the name.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Log", "at": [3, 3], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "material", "material": "mud"}]}),
    );
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": "Log"}))["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "material")
            .unwrap()["material"],
        json!("mud")
    );
    // The ground and the entity still name it.
    common::refuse(
        &mut s,
        "material.remove",
        json!({"name": "mud"}),
        &[
            "the material \"mud\" is still made into 2 surfaces: the ground",
            "(its `material` component)",
        ],
    );
}

#[test]
fn material_add_refuses_by_name_what_is_wrong() {
    let mut s = Session::new(gamecraft_world::World::new("materials", 1));
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "wet mud!"}),
        &["`name` is \"wet mud!\"; it must name a material"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "resistance_mpa": -2.0}),
        &["materials.mud.resistance_mpa"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "resistance_mpa": "soft"}),
        &["`resistance_mpa` must be number, got the string \"soft\""],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "density_kg_m3": 0.0}),
        &["materials.mud.density_kg_m3"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "ricochet_deg": 95.0}),
        &["materials.mud.ricochet_deg"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "wear": {"radius": 0.1}}),
        &["`wear`: unknown field `radius`", "`loss_m_per_j`"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "wear": {"radius_m": 0.025, "loss_m_per_j": "a lot"}}),
        &["`wear`: field `loss_m_per_j`"],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "effect": "smoke"}),
        &["`effect` must be an effect object or \"none\""],
    );
    common::refuse(
        &mut s,
        "material.add",
        json!({"name": "mud", "effect": {"preset": "fog"}}),
        &["materials.mud.effect.preset", "it must name a preset"],
    );
    assert!(
        run(&mut s, "material.list", json!({}))["materials"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn material_remove_refuses_while_something_names_it_and_names_each() {
    let mut s = car_world("grass");
    run(
        &mut s,
        "entity.add",
        json!({"name": "Log", "at": [3, 3], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "material", "material": "grass"}]}),
    );
    let error = s
        .run("material.remove", &json!({"name": "grass"}))
        .unwrap_err();
    let said = error.to_string();
    assert!(
        said.contains("the material \"grass\" is still made into 2 surfaces: the ground"),
        "{said}"
    );
    assert!(said.contains("entity"), "{said} (Log)");
    assert!(
        said.contains("\"Log\" (its `material` component)"),
        "{said}"
    );
    common::refuse(
        &mut s,
        "material.remove",
        json!({"name": "mud"}),
        &["no material has that name", "the materials are: grass"],
    );
    common::refuse(
        &mut s,
        "material.remove",
        json!({"name": "grassy"}),
        &["no material has that name; did you mean \"grass\"?"],
    );
    // The entity lets go, then the terrain; then it goes.
    run(&mut s, "entity.remove", json!({"id": "Log"}));
    run(&mut s, "terrain.clear", json!({}));
    assert_eq!(
        run(&mut s, "material.remove", json!({"name": "grass"})),
        json!(null)
    );
    common::refuse(
        &mut s,
        "material.remove",
        json!({"name": "grass"}),
        &["the world's `materials` is empty (material.set adds one)"],
    );
}

#[test]
fn surface_set_is_what_a_tyre_finds_on_a_material_of_the_world_s_own() {
    let mut s = car_world("clay");
    run(&mut s, "sim.start", json!({}));
    seconds(&mut s, 2);
    // Without an entry a name the engine does not know leaves the whole of the grip.
    for wheel in wheels(&mut s) {
        assert!(
            (wheel["grip"].as_f64().unwrap() - 1.0).abs() < 1e-9,
            "{wheel}"
        );
        assert_eq!(wheel["sinkage_m"], json!(0.0), "{wheel}");
    }
    run(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.3, "rolling_resistance": 0.04}),
    );
    seconds(&mut s, 1);
    for wheel in wheels(&mut s) {
        assert!(
            (wheel["grip"].as_f64().unwrap() - 0.3).abs() < 1e-9,
            "{wheel}"
        );
        assert_eq!(wheel["surface"], json!("clay"));
    }
    // Rain takes its share of what the surface leaves.
    run(&mut s, "environment.set", json!({"rain": 1.0}));
    seconds(&mut s, 1);
    for wheel in wheels(&mut s) {
        assert!(
            (wheel["grip"].as_f64().unwrap() - 0.3 * 0.7).abs() < 1e-9,
            "{wheel}"
        );
    }
    run(&mut s, "environment.set", json!({"rain": 0.0}));
    // A soft block makes the ground give way: the car sinks; null takes it away.
    run(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.3, "soft": {}}),
    );
    seconds(&mut s, 2);
    for wheel in wheels(&mut s) {
        assert!(wheel["sinkage_m"].as_f64().unwrap() > 0.01, "{wheel}");
    }
    let soft = run(&mut s, "material.list", json!({}))["surfaces"]["clay"].clone();
    assert!(soft["soft"].is_object(), "{soft}");
    assert!(soft.get("rolling_resistance").is_none(), "{soft}");
    run(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.3, "soft": null}),
    );
    assert!(run(&mut s, "material.list", json!({}))["surfaces"]["clay"]["soft"].is_null());
    assert_eq!(
        run(&mut s, "surface.remove", json!({"material": "clay"})),
        json!({"material": "clay"})
    );
    common::refuse(
        &mut s,
        "surface.remove",
        json!({"material": "clay"}),
        &["the world sets no surface for \"clay\""],
    );
    common::refuse(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.0}),
        &["surfaces.clay.friction"],
    );
    common::refuse(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.3, "soft": {"n": 9.0}}),
        &["surfaces.clay.soft.n"],
    );
    common::refuse(
        &mut s,
        "surface.set",
        json!({"material": "wet clay", "friction": 0.3}),
        &["`material` is \"wet clay\"; it must name a material"],
    );
}

#[test]
fn a_layer_s_made_of_is_what_the_ground_is_made_of_where_it_covers_most() {
    let mut s = car_world("grass");
    run(
        &mut s,
        "material.add",
        json!({"name": "mud", "resistance_mpa": 2.0}),
    );
    // A layer that names no material of the world's is refused by its place.
    common::refuse(
        &mut s,
        "terrain.layers",
        json!({"layers": [{"name": "soil", "color": [0.2, 0.15, 0.1], "made_of": "clay"}]}),
        &["terrain.layers[0].made_of", "no material has that name"],
    );
    common::refuse(
        &mut s,
        "terrain.layers",
        json!({"layers": [{"name": "soil", "color": [0.2, 0.15, 0.1], "made_of": "wet mud"}]}),
        &["terrain.layers[0].made_of"],
    );
    run(
        &mut s,
        "terrain.layers",
        json!({"layers": [
            {"name": "grass", "color": [0.1, 0.3, 0.05]},
            {"name": "mud", "color": [0.2, 0.15, 0.1], "made_of": "mud"}]}),
    );
    // Painted round the car, with a soft edge: inside it is mud, far away grass.
    run(
        &mut s,
        "terrain.paint",
        json!({"layer": "mud", "center": [0, 20], "radius_m": 12.0, "falloff": 0.5}),
    );
    assert_eq!(ground(&mut s, 0.0, 20.0)["material"], json!("mud"));
    assert_eq!(ground(&mut s, 3.0, 22.0)["material"], json!("mud"));
    assert_eq!(ground(&mut s, 50.0, 50.0)["material"], json!("grass"));
    let many = run(
        &mut s,
        "query.ground",
        json!({"points": [[0, 20], [50, 50]]}),
    );
    assert_eq!(many["points"][0]["material"], json!("mud"));
    assert_eq!(many["points"][1]["material"], json!("grass"));
    // The car stands on mud: its wheels sink, and find mud's grip, not grass's.
    run(&mut s, "sim.start", json!({}));
    seconds(&mut s, 2);
    for wheel in wheels(&mut s) {
        assert!(wheel["sinkage_m"].as_f64().unwrap() > 0.01, "{wheel}");
        assert_eq!(wheel["surface"], json!("mud"));
        assert!(
            (wheel["grip"].as_f64().unwrap() - 0.6).abs() < 1e-9,
            "{wheel}"
        );
    }
    // A material a layer names cannot go.
    let error = s
        .run("material.remove", &json!({"name": "mud"}))
        .unwrap_err();
    let said = error.to_string();
    assert!(said.contains("the terrain layer 1 (`mud`)"), "{said}");
    // A layer with no made_of of its own leaves it to the terrain's, where it covers most.
    run(
        &mut s,
        "terrain.layers",
        json!({"layers": [
            {"name": "grass", "color": [0.1, 0.3, 0.05]},
            {"name": "mud", "color": [0.2, 0.15, 0.1]}]}),
    );
    assert_eq!(ground(&mut s, 0.0, 20.0)["material"], json!("grass"));
}
