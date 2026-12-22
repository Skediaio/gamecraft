//! Soil through the commands: `soil.take` cuts the ground and the file keeps it, `soil.put`
//! makes a heap that settles to its angle of repose, a load carries what was taken from a
//! take to a put, soils are defined and forgotten, every hostile parameter is refused naming
//! it, and it all works on a running world.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Terrain, TerrainLayer, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 128 m square, 2 m cells, with three painted
/// layers (the first covers everything), without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    let layer = |name: &str, color: [f64; 3]| TerrainLayer {
        name: name.into(),
        color,
        roughness: 0.9,
        material: None,
        made_of: None,
    };
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![
            layer("grass", [0.1, 0.3, 0.05]),
            layer("dirt", [0.3, 0.2, 0.1]),
            layer("sand", [0.8, 0.7, 0.5]),
        ]
        .into(),
        ..Default::default()
    });
    Session::new(w)
}

fn height(s: &mut Session, x: f64, z: f64) -> f64 {
    s.run("query.ground_height", &json!({"x": x, "z": z}))
        .unwrap()["height_m"]
        .as_f64()
        .unwrap()
}

fn number(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap()
}

#[test]
fn a_take_cuts_the_ground_and_the_file_keeps_it() {
    let mut s = flat();
    let taken = s
        .run(
            "soil.take",
            &json!({"at": [8, -10], "radius_m": 4, "depth_m": 0.5}),
        )
        .unwrap();
    // The 13 samples within 4 m of the point, each 4 m2, half a metre deep.
    assert_eq!(number(&taken, "volume_m3"), 26.0);
    assert_eq!(taken["samples"], 13);
    assert_eq!(taken["soil"], "earth");
    assert_eq!(
        taken["taken"],
        json!([{"soil": "earth", "volume_m3": 26.0}])
    );
    assert_eq!(number(&taken, "mass_kg"), 26.0 * 1500.0);
    assert_eq!(taken["load"], Value::Null);
    assert_eq!(taken["settling"]["moves"], 0, "a flat-bottomed cut rests");
    assert_eq!(taken["tiles_rebuilt"], 1);
    assert!((height(&mut s, 8.0, -10.0) + 0.5).abs() < 1e-6);
    assert_eq!(height(&mut s, 40.0, 40.0), 0.0);
    let point = s.run("query.soil", &json!({"x": 8, "z": -10})).unwrap();
    assert_eq!(number(&point, "height_m"), -0.5);
    assert_eq!(number(&point, "firm_m"), 0.0);
    assert_eq!(number(&point, "cut_m"), 0.5);
    assert_eq!(number(&point, "fill_m"), 0.0);
    assert_eq!(point["soil"], Value::Null);
    assert_eq!(point["ground_soil"], "earth");
    assert_eq!(number(&point, "repose_deg"), 35.0);
    assert_eq!(number(&point, "density_kg_m3"), 1500.0);
    let layer = s.run("soil.inspect", &json!({})).unwrap();
    assert_eq!(layer["samples"], 13);
    assert_eq!(number(&layer, "cut_m3"), 26.0);
    assert_eq!(number(&layer, "fill_m3"), 0.0);
    assert_eq!(layer["tiles"], json!([[0, 0]]));
    assert_eq!(layer["soils"]["sand"]["repose_deg"], 34.0);
    assert!(s.document().to_json().unwrap().contains("\"soil\": {"));
    // Outside the terrain: nulls.
    let out = s.run("query.soil", &json!({"x": 500, "z": 0})).unwrap();
    assert_eq!(out["height_m"], Value::Null);
    assert_eq!(out["ground_soil"], Value::Null);
    // One undo step, undone and redone exactly.
    let cut = s.document().clone();
    s.undo().unwrap();
    assert_eq!(height(&mut s, 8.0, -10.0), 0.0);
    assert!(s.document().soil.is_none());
    s.redo().unwrap();
    assert_eq!(s.document().soil, cut.soil);
    assert_eq!(height(&mut s, 8.0, -10.0), -0.5);
}

#[test]
fn a_put_makes_a_heap_that_settles_to_its_angle_of_repose() {
    let mut s = flat();
    let put = s
        .run(
            "soil.put",
            &json!({"at": [8, -10], "volume_m3": 20, "soil": "sand"}),
        )
        .unwrap();
    assert!((number(&put, "volume_m3") - 20.0).abs() < 1e-9);
    assert_eq!(put["samples"], 1, "poured at a point");
    assert_eq!(put["soil"], "sand");
    assert!(
        (number(&put, "apex_m") - 5.0).abs() < 1e-9,
        "20 m3 on one sample of 4 m2"
    );
    assert_eq!(put["settling"]["at_rest"], true);
    assert!(put["settling"]["passes"].as_u64().unwrap() >= 2);
    // A cone of 20 m3 of sand stands 2.05 m high: the heap is no higher (on 2 m cells it
    // is a little lower than the cone) and it spread over the neighbours.
    let top = s.run("query.soil", &json!({"x": 8, "z": -10})).unwrap();
    let fill = number(&top, "fill_m");
    assert!((1.0..=2.05 * 1.01).contains(&fill), "{fill}");
    assert_eq!(top["soil"], "sand");
    assert_eq!(top["ground_soil"], "earth");
    assert_eq!(number(&top, "repose_deg"), 34.0, "the loose soil's angle");
    let beside = s.run("query.soil", &json!({"x": 10, "z": -10})).unwrap();
    assert!(number(&beside, "fill_m") > 0.0);
    let layer = s.run("soil.inspect", &json!({})).unwrap();
    assert!((number(&layer, "fill_m3") - 20.0).abs() < 1e-9);
    assert!(layer["samples"].as_u64().unwrap() > 1);
    // Set down over a disc: it keeps its top and gains sides at the angle.
    let mesa = s
        .run(
            "soil.put",
            &json!({"at": [40, 40], "volume_m3": 40, "soil": "gravel", "spread_m": 4}),
        )
        .unwrap();
    assert_eq!(mesa["samples"], 13);
    assert!(number(&mesa, "apex_m") <= 40.0 / 52.0 + 1e-9);
    // The heap wears its soil's layer, and the document is valid.
    assert!(s.document().validate().is_ok());
    let heights = s.document_heights().unwrap();
    assert!(heights.height_at(8.0, -10.0).unwrap() > 1.0);
}

#[test]
fn a_load_carries_what_a_take_took_to_a_put() {
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "wagon", "position": [0, 0, 0], "components": [{"type": "shape", "kind": "box", "size": [4, 1.5, 2]}]}),
    )
    .unwrap();
    let taken = s
        .run(
            "soil.take",
            &json!({"at": [0, 0], "radius_m": 2, "depth_m": 1, "into": "wagon"}),
        )
        .unwrap();
    assert_eq!(number(&taken, "volume_m3"), 20.0);
    assert_eq!(
        taken["load"],
        json!({"entity": 1, "volume_m3": 20.0, "soil": "earth", "mass_kg": 30000.0})
    );
    let wagon = s.run("entity.get", &json!({"id": "wagon"})).unwrap();
    assert_eq!(wagon["components"][1]["type"], "load");
    assert_eq!(wagon["components"][1]["volume_m3"], 20.0);
    assert!(
        wagon["components"][1].get("mass_kg").is_none(),
        "a pure load keeps no mass of its own"
    );
    // More into the same load, out of the settled heap of sand: mostly sand, and a mix
    // keeps the mass of what it weighed (the load's soil is the most of it: still earth).
    s.run(
        "soil.put",
        &json!({"at": [20, 0], "volume_m3": 8, "soil": "sand"}),
    )
    .unwrap();
    let more = s
        .run(
            "soil.take",
            &json!({"at": [20, 0], "radius_m": 2, "depth_m": 0.4, "into": "wagon"}),
        )
        .unwrap();
    assert_eq!(number(&more, "volume_m3"), 8.0);
    assert!(
        number(&more, "mass_kg") > 8.0 * 1500.0,
        "some of it is sand"
    );
    assert_eq!(more["load"]["volume_m3"], 28.0);
    assert_eq!(more["load"]["soil"], "earth", "the most of it is earth");
    assert_eq!(
        number(&more["load"], "mass_kg"),
        30000.0 + number(&more, "mass_kg")
    );
    // Out of the load onto the ground elsewhere: it empties and goes.
    let put = s
        .run(
            "soil.put",
            &json!({"at": [-30, 0], "volume_m3": 28, "from": "wagon", "spread_m": 2}),
        )
        .unwrap();
    assert_eq!(put["soil"], "earth");
    assert!((number(&put, "volume_m3") - 28.0).abs() < 1e-9);
    assert_eq!(put["load"], Value::Null);
    let wagon = s.run("entity.get", &json!({"id": "wagon"})).unwrap();
    assert_eq!(wagon["components"].as_array().unwrap().len(), 1);
    // The layer kept the volume: the 28 m3 set down plus what is left of the sand heap at
    // (20, 0), and the cuts: the first 20 m3 plus the earth the second take cut under the
    // heap.
    let layer = s.run("soil.inspect", &json!({})).unwrap();
    let (fill_m3, cut_m3) = (number(&layer, "fill_m3"), number(&layer, "cut_m3"));
    assert!((28.0..=36.0).contains(&fill_m3), "{fill_m3}");
    assert!((20.0..=28.0).contains(&cut_m3), "{cut_m3}");
    // What lies loose: the 28 m3 set down and the sand of the heap the second take left,
    // which is the earth that take cut instead (cut_m3 - 20).
    assert!(
        (fill_m3 - (28.0 + (cut_m3 - 20.0))).abs() < 1e-9,
        "{fill_m3} {cut_m3}"
    );
    // A put from an entity without a load, and for more than it holds.
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 1, "from": "wagon"}),
        &["without a load"],
    );
    s.run(
        "soil.put",
        &json!({"at": [-30, 0], "volume_m3": 4, "soil": "clay", "spread_m": 2}),
    )
    .unwrap();
    let again = s
        .run(
            "soil.take",
            &json!({"at": [-30, 0], "radius_m": 2, "depth_m": 0.2, "into": "wagon"}),
        )
        .unwrap();
    assert_eq!(number(&again, "volume_m3"), 4.0);
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 100, "from": "wagon"}),
        &["volume_m3", "holds"],
    );
    // Undo takes the whole chain back one command at a time.
    let before = s.document().clone();
    s.undo().unwrap();
    s.undo().unwrap();
    assert_ne!(s.document().soil, before.soil);
}

#[test]
fn hostile_parameters_are_refused_naming_them() {
    let mut s = flat();
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2, "box_m": [4, 4], "depth_m": 1}),
        &["radius_m", "box_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "depth_m": 1}),
        &["radius_m", "box_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2}),
        &["volume_m3", "depth_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2, "volume_m3": 1, "depth_m": 1}),
        &["volume_m3", "depth_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2, "depth_m": 100}),
        &["depth_m", "50"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2, "volume_m3": -1}),
        &["volume_m3"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 0.001, "depth_m": 1}),
        &["radius_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [1000, 0], "radius_m": 2, "depth_m": 1}),
        &["at"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "box_m": [0, 0], "depth_m": 1}),
        &["box_m"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": ["0", 0], "radius_m": 2, "depth_m": 1}),
        &["at"],
    );
    refuse(
        &mut s,
        "soil.take",
        json!({"at": [0, 0], "radius_m": 2, "depth_m": 1, "into": "nobody"}),
        &["nobody"],
    );
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 1, "soil": "snad"}),
        &["soil", "sand"],
    );
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 1}),
        &["from", "soil"],
    );
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 1e7, "soil": "sand"}),
        &["volume_m3"],
    );
    refuse(
        &mut s,
        "soil.put",
        json!({"at": [0, 0], "volume_m3": 1e6, "soil": "sand"}),
        &["volume_m3", "100 m"],
    );
    refuse(&mut s, "soil.settle", json!({"at": [0, 0]}), &["radius_m"]);
    refuse(&mut s, "soil.settle", json!({"radius_m": 4}), &["at"]);
    refuse(
        &mut s,
        "soil.define",
        json!({"name": "ballast", "repose_deg": 30}),
        &["density_kg_m3"],
    );
    refuse(
        &mut s,
        "soil.define",
        json!({"name": "sand", "repose_deg": 120}),
        &["repose_deg"],
    );
    refuse(
        &mut s,
        "soil.define",
        json!({"name": "topsoil", "layer": "basalt"}),
        &["layer"],
    );
    refuse(
        &mut s,
        "soil.define",
        json!({"name": "wet sand!", "density_kg_m3": 1, "repose_deg": 30, "cut_resistance_mpa": 1}),
        &["name"],
    );
    refuse(&mut s, "soil.forget", json!({"name": "ballast"}), &["name"]);
    // Nothing changed.
    assert!(s.document().soil.is_none());
    assert!(s.document().soils.is_empty());
    assert_eq!(common::undo_depth(&s), 0);
}

#[test]
fn soils_are_defined_and_forgotten_and_say_what_the_ground_digs_up() {
    let mut s = flat();
    let defined = s
        .run(
            "soil.define",
            &json!({"name": "topsoil", "layer": "grass", "repose_deg": 40}),
        )
        .unwrap();
    assert_eq!(
        defined["soil"],
        json!({"density_kg_m3": 1200.0, "repose_deg": 40.0, "cut_resistance_mpa": 1.0, "layer": "grass",
               "packed_volume_share": 0.8})
    );
    assert_eq!(defined["soils"]["sand"]["repose_deg"], 34.0);
    assert_eq!(defined["soils"]["earth"]["layer"], Value::Null);
    let point = s.run("query.soil", &json!({"x": 0, "z": 0})).unwrap();
    assert_eq!(point["ground_soil"], "topsoil");
    assert_eq!(number(&point, "repose_deg"), 40.0);
    let taken = s
        .run(
            "soil.take",
            &json!({"at": [0, 0], "radius_m": 2, "depth_m": 0.5}),
        )
        .unwrap();
    assert_eq!(taken["soil"], "topsoil");
    assert_eq!(number(&taken, "mass_kg"), 10.0 * 1200.0);
    // A soil the engine does not know says all three numbers.
    s.run(
        "soil.define",
        &json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}),
    )
    .unwrap();
    s.run(
        "soil.put",
        &json!({"at": [40, 40], "volume_m3": 8, "soil": "ballast"}),
    )
    .unwrap();
    // Forgetting what a heap is made of is refused; an engine's soil goes back to its own.
    refuse(
        &mut s,
        "soil.forget",
        json!({"name": "ballast"}),
        &["soil.samples", "ballast"],
    );
    let forgotten = s.run("soil.forget", &json!({"name": "topsoil"})).unwrap();
    assert_eq!(forgotten["forgotten"], true);
    let point = s.run("query.soil", &json!({"x": 0, "z": 0})).unwrap();
    assert_eq!(point["ground_soil"], "earth");
    assert_eq!(number(&point, "repose_deg"), 35.0);
    // The engine's own numbers again.
    assert_eq!(
        s.document().soil("topsoil"),
        Some(gamecraft_world::Soil::TOPSOIL)
    );
}

#[test]
fn ground_is_moved_while_the_world_plays() {
    let mut s = flat();
    s.run("sim.start", &Value::Null).unwrap();
    let taken = s
        .run(
            "soil.take",
            &json!({"at": [8, -10], "radius_m": 4, "depth_m": 2}),
        )
        .unwrap();
    assert_eq!(number(&taken, "volume_m3"), 104.0);
    s.run("sim.step", &json!({"ticks": 10})).unwrap();
    assert!((height(&mut s, 8.0, -10.0) + 2.0).abs() < 1e-6);
    let put = s
        .run(
            "soil.put",
            &json!({"at": [-30, 20], "volume_m3": 16, "soil": "clay"}),
        )
        .unwrap();
    assert_eq!(put["settling"]["at_rest"], true);
    s.run("sim.step", &json!({"ticks": 10})).unwrap();
    let point = s.run("query.soil", &json!({"x": -30, "z": 20})).unwrap();
    assert_eq!(point["soil"], "clay");
    // 16 m3 of clay poured at a point: a cone of it stands 1.81 m high.
    let fill = number(&point, "fill_m");
    assert!((1.0..=1.81 * 1.01).contains(&fill), "{fill}");
    // A running world has no history.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert!((height(&mut s, 8.0, -10.0) + 2.0).abs() < 1e-6, "kept");
    assert!(s.document().soil.as_ref().map_or(0, |l| l.len()) >= 18);
}

#[test]
fn the_example_of_every_soil_command_runs_on_the_example_world() {
    // `tests/it/examples.rs` runs them; here that the example world's ground takes soil.
    let mut s = Session::new(example_world());
    let before = s.document_heights().unwrap().height_at(8.0, -10.0);
    let taken = s
        .run(
            "soil.take",
            &json!({"at": [8, -10], "radius_m": 4, "depth_m": 0.5}),
        )
        .unwrap();
    assert_eq!(number(&taken, "volume_m3"), 26.0);
    let after = s.document_heights().unwrap().height_at(8.0, -10.0);
    assert_eq!(after, before.map(|h| h - 0.5));
}

#[test]
fn a_trench_wears_the_layer_of_the_soil_cut_and_a_heap_its_own_through_the_commands() {
    let mut s = flat();
    s.run("soil.define", &json!({"name": "earth", "layer": "dirt"}))
        .unwrap();
    s.run(
        "soil.take",
        &json!({"at": [0, 0], "radius_m": 4, "depth_m": 1}),
    )
    .unwrap();
    s.run(
        "soil.put",
        &json!({"at": [20, 20], "volume_m3": 20, "soil": "sand"}),
    )
    .unwrap();
    // The layers of the flat world, by index.
    let (dirt, sand) = (1, 2);
    let field = s.document_heights().unwrap();
    assert_eq!(field.top_layer_at(0.0, 0.0), Some(dirt), "the trench");
    assert_eq!(field.top_layer_at(20.0, 20.0), Some(sand), "the heap");
    // Ground that was not moved keeps the first layer, which covers everything.
    assert_eq!(field.top_layer_at(40.0, -40.0), Some(0), "grass");
    // Where the first layer is a soil's own (a pack whose grass digs as topsoil), the cut
    // wears that soil's layer: the trench stays green.
    s.run("soil.define", &json!({"name": "topsoil", "layer": "grass"}))
        .unwrap();
    assert_eq!(
        s.document_heights().unwrap().top_layer_at(0.0, 0.0),
        Some(0)
    );
    // The same from the saved document, built in one go.
    let text = s.document().to_json().unwrap();
    let again = Session::new(World::from_json(&text).unwrap());
    let field = again.document_heights().unwrap();
    assert_eq!(field.top_layer_at(0.0, 0.0), Some(0), "the trench, green");
    assert_eq!(field.top_layer_at(20.0, 20.0), Some(sand), "the heap");
    // Undo gives the brown trench back.
    s.undo().unwrap();
    assert_eq!(
        s.document_heights().unwrap().top_layer_at(0.0, 0.0),
        Some(dirt)
    );
}

#[test]
fn a_soil_says_how_soft_it_is_loose_and_a_world_may_change_it_field_by_field() {
    let mut s = flat();
    // Without `soft` a soil says nothing of it, as before.
    let plain = s.run("soil.inspect", &json!({})).unwrap();
    assert!(plain["soils"]["sand"].get("soft").is_none());
    let soft = s.run("soil.inspect", &json!({"soft": true})).unwrap();
    assert_eq!(
        soft["soils"]["sand"]["soft"],
        json!({"n": 1.1, "k_c_pa": 990.0, "k_phi_pa": 1_528_430.0, "cohesion_pa": 1040.0,
               "friction_angle_deg": 28.0, "slip_sinkage_m": 0.03, "recovery_mps": 0.0005})
    );
    // The engine's mud row: the loam a heap of earth is loose.
    assert_eq!(
        soft["soils"]["earth"]["soft"],
        json!({"n": 0.7, "k_c_pa": 5270.0, "k_phi_pa": 1_515_040.0, "cohesion_pa": 1720.0,
               "friction_angle_deg": 29.0, "slip_sinkage_m": 0.03, "recovery_mps": 0.0005})
    );
    assert_eq!(soft["soils"]["snow"]["soft"]["recovery_mps"], 0.001);
    assert_eq!(soft["soils"]["topsoil"]["soft"]["k_c_pa"], 11_420.0);
    // A world changes the fields it names; the rest is the engine's. The result of the
    // command is as it was.
    let defined = s
        .run(
            "soil.define",
            &json!({"name": "sand", "soft": {"n": 1.0, "k_phi_pa": 3e6}}),
        )
        .unwrap();
    assert_eq!(
        defined["soil"],
        json!({"density_kg_m3": 1600.0, "repose_deg": 34.0, "cut_resistance_mpa": 2.5, "layer": "sand",
               "packed_volume_share": 0.8})
    );
    let soft = s.run("soil.inspect", &json!({"soft": true})).unwrap();
    assert_eq!(
        soft["soils"]["sand"]["soft"],
        json!({"n": 1.0, "k_c_pa": 990.0, "k_phi_pa": 3.0e6, "cohesion_pa": 1040.0,
               "friction_angle_deg": 28.0, "slip_sinkage_m": 0.03, "recovery_mps": 0.0005})
    );
    // The file keeps what was said and only that, and reads the same again.
    let text = s.document().to_json().unwrap();
    let read: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        read["soils"],
        json!({"sand": {"soft": {"n": 1.0, "k_phi_pa": 3.0e6}}}),
        "{text}"
    );
    let again = Session::new(World::from_json(&text).unwrap());
    assert_eq!(again.document().soil("sand"), s.document().soil("sand"));
    // One undo step takes it out again.
    assert_eq!(common::undo_depth(&s), 1);
    s.undo().unwrap();
    assert!(s.document().soils.is_empty());
    // Hostile softness: refused naming the field, and nothing changed.
    for (block, field) in [
        (json!({"n": 0.0}), "soft.n"),
        (json!({"k_phi_pa": 0.5}), "soft.k_phi_pa"),
        (
            json!({"friction_angle_deg": 85.0}),
            "soft.friction_angle_deg",
        ),
        (json!({"recovery_mps": 0.02}), "soft.recovery_mps"),
        (json!({"kc": 1.0}), "kc"),
        (json!({"n": "one"}), "soft.n"),
    ] {
        refuse(
            &mut s,
            "soil.define",
            json!({"name": "sand", "soft": block}),
            &[field],
        );
    }
    assert!(s.document().soils.is_empty());
    // A soil the engine does not know is as soft loose as earth unless it says otherwise.
    s.run(
        "soil.define",
        &json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}),
    )
    .unwrap();
    let soft = s.run("soil.inspect", &json!({"soft": true})).unwrap();
    assert_eq!(
        soft["soils"]["ballast"]["soft"],
        soft["soils"]["earth"]["soft"]
    );
    // And it works on a running world.
    run_ok(&mut s, "sim.start", json!({}));
    s.run(
        "soil.define",
        &json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6,
                 "soft": {"friction_angle_deg": 50.0}}),
    )
    .unwrap();
    let soft = s.run("soil.inspect", &json!({"soft": true})).unwrap();
    assert_eq!(soft["soils"]["ballast"]["soft"]["friction_angle_deg"], 50.0);
    assert_eq!(soft["soils"]["ballast"]["soft"]["n"], 0.7);
    run_ok(&mut s, "sim.stop", json!({"keep": false}));
}

fn run_ok(s: &mut Session, command: &str, params: Value) {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"));
}

/// A soil says how much of its volume it keeps where a wheel packed it (`packed_volume_share`,
/// `docs/design/soil.md`, *Compaction by wheels*): every soil the engine knows keeps 0.8, a
/// world's soil says its own, the file keeps what was said and only that, a hostile share is
/// refused naming the parameter and what to use, and it works on a running world.
#[test]
fn a_soil_says_how_much_of_its_volume_it_keeps_where_a_wheel_packed_it() {
    let mut s = flat();
    let keeps = gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE;
    let plain = s.run("soil.inspect", &json!({})).unwrap();
    for name in gamecraft_world::Soil::NAMES {
        assert_eq!(
            plain["soils"][name]["packed_volume_share"],
            json!(keeps),
            "{name}"
        );
    }
    // A world's soil says its own; the command's answer and the query say it.
    let defined = s
        .run(
            "soil.define",
            &json!({"name": "sand", "packed_volume_share": 0.6}),
        )
        .unwrap();
    assert_eq!(defined["soil"]["packed_volume_share"], json!(0.6));
    assert_eq!(defined["soils"]["sand"]["packed_volume_share"], json!(0.6));
    assert_eq!(
        defined["soils"]["clay"]["packed_volume_share"],
        json!(keeps)
    );
    let soft = s.run("soil.inspect", &json!({"soft": true})).unwrap();
    assert_eq!(soft["soils"]["sand"]["packed_volume_share"], json!(0.6));
    // A soil the engine does not know keeps earth's share unless it says its own.
    s.run(
        "soil.define",
        &json!({"name": "ballast", "density_kg_m3": 1800, "repose_deg": 30, "cut_resistance_mpa": 6}),
    )
    .unwrap();
    s.run(
        "soil.define",
        &json!({"name": "spoil", "density_kg_m3": 1600, "repose_deg": 35, "cut_resistance_mpa": 2,
                 "packed_volume_share": 1.0}),
    )
    .unwrap();
    let soft = s.run("soil.inspect", &json!({})).unwrap();
    assert_eq!(
        soft["soils"]["ballast"]["packed_volume_share"],
        json!(keeps)
    );
    assert_eq!(soft["soils"]["spoil"]["packed_volume_share"], json!(1.0));
    assert!(s.document().validate().is_ok());
    // The file keeps what was said and only that, and reads the same again.
    let text = s.document().to_json().unwrap();
    let read: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(read["soils"]["sand"]["packed_volume_share"], json!(0.6));
    assert_eq!(read["soils"]["spoil"]["packed_volume_share"], json!(1.0));
    assert_eq!(read["soils"]["ballast"]["packed_volume_share"], Value::Null);
    assert_eq!(text.matches("packed_volume_share").count(), 2, "{text}");
    let again = Session::new(World::from_json(&text).unwrap());
    assert_eq!(again.document().soil("sand"), s.document().soil("sand"));
    // An undo step takes the last one out again: the soil it made is gone, and the others
    // keep what they said.
    assert_eq!(common::undo_depth(&s), 3);
    s.undo().unwrap();
    assert!(s.document().soil("spoil").is_none());
    assert!(!s.document().knows_soil("spoil"));
    assert_eq!(
        s.document().soil("ballast").unwrap().packed_volume_share,
        keeps
    );
    assert_eq!(s.document().soil("sand").unwrap().packed_volume_share, 0.6);
    // Hostile shares: refused naming the parameter and what to use, and nothing changed.
    for (share, needles) in [
        (json!(0.5), &["packed_volume_share", "above 0.5", "0.8"][..]),
        (json!(0.3), &["packed_volume_share", "above 0.5"][..]),
        (json!(-1.0), &["packed_volume_share"][..]),
        (json!(1.5), &["packed_volume_share", "use 1"][..]),
        (json!("most"), &["packed_volume_share"][..]),
        (json!(true), &["packed_volume_share"][..]),
    ] {
        refuse(
            &mut s,
            "soil.define",
            json!({"name": "sand", "packed_volume_share": share}),
            needles,
        );
    }
    assert_eq!(s.document().soil("sand").unwrap().packed_volume_share, 0.6);
    // And on a running world.
    run_ok(&mut s, "sim.start", json!({}));
    let defined = s
        .run(
            "soil.define",
            &json!({"name": "sand", "packed_volume_share": 0.7, "repose_deg": 33}),
        )
        .unwrap();
    assert_eq!(defined["soil"]["packed_volume_share"], json!(0.7));
    assert_eq!(defined["soil"]["repose_deg"], json!(33.0));
    let soft = s.run("soil.inspect", &json!({})).unwrap();
    assert_eq!(soft["soils"]["sand"]["packed_volume_share"], json!(0.7));
    run_ok(&mut s, "sim.stop", json!({"keep": false}));
}

/// A number variable of the running world.
fn var_number(s: &Session, name: &str) -> f64 {
    match s.current_world().vars.get(name) {
        Some(gamecraft_world::VarValue::Number(v)) => *v,
        other => panic!("variable {name}: {other:?}"),
    }
}

/// A rule reads what a carrier holds and the loose soil lying in a disc (`load`,
/// `loose_soil`, 2026-12-21): what a game's jobs need to judge a heap tipped at a place and
/// to show a machine's load, read from the world and not from a counter of its own.
#[test]
fn expressions_read_a_load_and_the_loose_soil_in_a_disc() {
    let mut s = flat();
    run_ok(
        &mut s,
        "entity.add",
        json!({"name": "Barrow", "at": [0, 0], "components": [
            {"type": "load", "volume_m3": 0.5, "soil": "sand"}]}),
    );
    run_ok(&mut s, "entity.add", json!({"name": "Post", "at": [4, 4]}));
    run_ok(
        &mut s,
        "soil.put",
        json!({"at": [20, -10], "volume_m3": 12, "soil": "sand", "spread_m": 2}),
    );
    run_ok(&mut s, "sim.start", json!({}));
    run_ok(&mut s, "var.set", json!({"name": "go", "value": 0}));
    run_ok(
        &mut s,
        "trigger.add",
        json!({"id": "read", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "held",
             "value": {"expr": "load(\"Barrow\")"}}},
            {"command": "var.set", "params": {"name": "none",
             "value": {"expr": "load(\"Post\")"}}},
            {"command": "var.set", "params": {"name": "heap",
             "value": {"expr": "loose_soil(20, -10, 30)"}}},
            {"command": "var.set", "params": {"name": "half",
             "value": {"expr": "loose_soil(20.0, -10, 1)"}}},
            {"command": "var.set", "params": {"name": "away",
             "value": {"expr": "loose_soil(-40, 40, 10)"}}}
        ]}),
    );
    run_ok(&mut s, "var.set", json!({"name": "go", "value": 1}));
    run_ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(var_number(&s, "held"), 0.5);
    assert_eq!(var_number(&s, "none"), 0.0);
    // The whole heap lies within 30 m: what the layer holds, to the rounding of the sums.
    let layer = s.run("soil.inspect", &json!({})).unwrap();
    let fill = number(&layer, "fill_m3");
    assert!(fill > 11.9, "{layer}");
    assert!((var_number(&s, "heap") - fill).abs() < 1e-9, "{layer}");
    // A disc of 1 m (the middle sample) holds part of it, and one far away nothing.
    let half = var_number(&s, "half");
    assert!(half > 0.0 && half < fill, "{half} of {fill}");
    assert_eq!(var_number(&s, "away"), 0.0);
    // A radius below 0 or a point that is not a number is an error that names it.
    run_ok(
        &mut s,
        "trigger.add",
        json!({"id": "bad", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "bad",
             "value": {"expr": "loose_soil(0, 0, -1)"}}}]}),
    );
    run_ok(
        &mut s,
        "trigger.add",
        json!({"id": "worse", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "worse",
             "value": {"expr": "loose_soil(0, \"north\", 5)"}}}]}),
    );
    run_ok(&mut s, "var.set", json!({"name": "go", "value": 2}));
    run_ok(&mut s, "sim.step", json!({"ticks": 1}));
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    let errors: Vec<String> = state["trigger_errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["error"].as_str().unwrap().to_string())
        .collect();
    assert!(errors.iter().any(|e| e.contains("radius_m")), "{errors:?}");
    assert!(
        errors.iter().any(|e| e.contains("`z` is a number")),
        "{errors:?}"
    );
    run_ok(&mut s, "sim.stop", json!({"keep": false}));
}
