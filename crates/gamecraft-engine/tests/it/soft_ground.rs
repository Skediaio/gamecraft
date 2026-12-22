//! Soft ground through the commands (`docs/design/vehicle-dynamics.md`, *Step 4*):
//! `vehicle.inspect` and `sim.state` read each wheel's sinkage, rut, compaction, ground
//! pressure, the grip the soil leaves and the self-aligning moment, and count the layer's
//! cells; `query.ground_height` sees the ruts; `sim.stop` with `keep` puts the layer in the
//! document, `world.inspect` says so, an undo takes it out again and a new run starts from
//! it; a save and its load agree on the ruts and on every hash after; and on firm ground
//! none of it is there.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn seconds(s: &mut Session, seconds: u32) {
    run(s, "sim.step", json!({"seconds": seconds}));
}

/// A flat world of `material` (the engine's surface; null for the default) with a car on its
/// wheels at (0, 20), facing north, its tyres at 220 kPa. Not started.
fn car_world(material: Option<&str>) -> Session {
    let mut world = World::new("soft", 7);
    // The ground's material is one of the world's (it stops projectiles too); the surface a
    // tyre finds under that name is the engine's.
    if let Some(material) = material {
        world.materials.insert(
            material.to_owned(),
            gamecraft_world::Material {
                spall: None,
                effect: None,
                resistance_mpa: 2.0,
                hard: false,
                ricochet_deg: 0.0,
                deflect_mrad_per_m: 0.0,
                density_kg_m3: Some(1600.0),
                wear: None,
            },
        );
    }
    let mut s = Session::new(world);
    let mut terrain = json!({"kind": "flat", "size_m": 128, "cell_m": 4});
    if let Some(material) = material {
        terrain["material"] = json!(material);
    }
    run(&mut s, "terrain.set", terrain);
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

/// [`car_world`] on a heap of `volume_m3` of loose sand tipped in a 16 m square under
/// where the car stands, the sand being as the `soil.define` parameters `define` say when
/// given. Not started.
fn car_on_heap(volume_m3: f64, define: Option<Value>) -> Session {
    let mut s = car_world(None);
    run(&mut s, "entity.remove", json!({"id": "Car"}));
    if let Some(define) = define {
        let mut define = define;
        define["name"] = json!("sand");
        run(&mut s, "soil.define", define);
    }
    run(
        &mut s,
        "soil.put",
        json!({"at": [0, 20], "box_m": [16, 16], "volume_m3": volume_m3, "soil": "sand"}),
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

fn near(found: f64, want: f64, what: &str) {
    assert!(
        (found - want).abs() < 2.0e-3,
        "{what}: {found} is not {want}"
    );
}

#[test]
fn a_parked_car_on_mud_reads_its_sinkage_its_rut_and_what_the_soil_leaves() {
    let mut s = car_world(Some("mud"));
    run(&mut s, "sim.start", json!({}));
    seconds(&mut s, 1);
    for wheel in wheels(&mut s) {
        let sinkage = wheel["sinkage_m"].as_f64().unwrap();
        // Between the settled loads' 2.5 and 3.9 cm and a third more, the spawn's drop.
        assert!((0.024..=0.052).contains(&sinkage), "sinkage {sinkage}");
        near(wheel["rut_depth_m"].as_f64().unwrap(), sinkage, "rut");
        let pressure = wheel["ground_pressure_pa"].as_f64().unwrap();
        assert!(
            (110_000.0..190_000.0).contains(&pressure),
            "pressure {pressure}"
        );
        assert!(
            wheel["compaction_n"].as_f64().unwrap().abs() < 2.0,
            "{wheel}"
        );
        let soil = wheel["soil_friction"].as_f64().unwrap();
        assert!((0.53..0.58).contains(&soil), "soil friction {soil}");
        assert!(
            wheel["aligning_torque_nm"].as_f64().unwrap().abs() < 1.0e-6,
            "{wheel}"
        );
    }
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["ruts"],
        json!({"cells": 4, "cap": 65536, "evicted": 0})
    );
    // The ground under a rear wheel is sank by its rut; two metres beside it is not.
    let under = run(&mut s, "query.ground_height", json!({"x": 0.8, "z": 21.3}));
    let rut = under["rut_depth_m"].as_f64().unwrap();
    assert!(
        (0.02..=0.06).contains(&rut),
        "the rut under the rear wheel: {rut}"
    );
    near(
        under["height_m"].as_f64().unwrap(),
        -rut,
        "the ground under the wheel",
    );
    let beside = run(&mut s, "query.ground_height", json!({"x": 3.0, "z": 20.0}));
    assert_eq!(beside["rut_depth_m"].as_f64().unwrap(), 0.0);
    assert_eq!(beside["height_m"].as_f64().unwrap(), 0.0);
}

#[test]
fn firm_ground_reads_no_sinkage_no_rut_and_no_soil() {
    let mut s = car_world(None);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 1.0, "steer": 0.2}),
    );
    seconds(&mut s, 3);
    for wheel in wheels(&mut s) {
        for field in [
            "sinkage_m",
            "rut_depth_m",
            "compaction_n",
            "ground_pressure_pa",
        ] {
            assert_eq!(wheel[field].as_f64().unwrap(), 0.0, "{field}: {wheel}");
        }
        // The tyre's trail is read on any ground: in a turn to the left (steer 0.2) the
        // moment points to the right.
        if wheel["steer_deg"].as_f64().unwrap() != 0.0 {
            assert!(
                wheel["aligning_torque_nm"].as_f64().unwrap() < 0.0,
                "{wheel}"
            );
        }
        assert!(wheel["soil_friction"].is_null(), "{wheel}");
    }
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["ruts"]["cells"], json!(0));
    // Nothing noted and nothing written: no `compaction` at all, so a world on firm ground
    // keeps the answer, and the hash of its text, that it always had (as with `wetness`).
    assert!(state.get("compaction").is_none(), "{state}");
    let ground = run(&mut s, "query.ground_height", json!({"x": 0.8, "z": 21.3}));
    assert_eq!(ground["rut_depth_m"].as_f64().unwrap(), 0.0);
    assert!(s.document().deformation.is_none());
}

#[test]
fn a_kept_run_leaves_its_ruts_in_the_document_and_an_undo_takes_them_out() {
    let mut s = car_world(Some("mud"));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 1.0}),
    );
    seconds(&mut s, 2);
    let cells = run(&mut s, "sim.state", json!({}))["ruts"]["cells"]
        .as_u64()
        .unwrap();
    assert!(cells > 8, "{cells} cells");
    let stopped = run(&mut s, "sim.stop", json!({"keep": true}));
    assert_eq!(stopped["kept"], json!(true));
    let deformation = s.document().deformation.as_ref().unwrap();
    assert_eq!(deformation.cells.len() as u64, cells);
    let inspected = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(inspected["deformation"]["cells"], json!(cells));
    assert!(inspected["deformation"]["deepest_m"].as_f64().unwrap() > 0.03);
    // The document's ruts are the ground's now.
    let depth = run(&mut s, "query.ground_height", json!({"x": 0.8, "z": 21.3}));
    assert!(depth["rut_depth_m"].as_f64().unwrap() > 0.01, "{depth}");
    // A new run starts from them.
    run(&mut s, "sim.start", json!({}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["ruts"]["cells"],
        json!(cells)
    );
    run(&mut s, "sim.stop", json!({"keep": false}));
    let undo_depth = common::undo_depth(&s);
    assert!(undo_depth > 0);
    s.undo().unwrap();
    assert!(s.document().deformation.is_none());
}

#[test]
fn a_save_and_its_load_agree_on_the_ruts_and_on_every_hash_after() {
    let mut s = car_world(Some("sand"));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 0.8, "steer": 0.15}),
    );
    seconds(&mut s, 2);
    let save = run(&mut s, "sim.save", json!({}));
    let mut resumed = Session::new(World::new("other", 1));
    run(&mut resumed, "sim.load", json!({"save": save}));
    for _ in 0..4 {
        seconds(&mut s, 1);
        seconds(&mut resumed, 1);
        let a = run(&mut s, "sim.state", json!({}));
        let b = run(&mut resumed, "sim.state", json!({}));
        assert_eq!(a["hash"], b["hash"]);
        assert_eq!(a["ruts"], b["ruts"]);
        assert!(a["ruts"]["cells"].as_u64().unwrap() > 8, "{}", a["ruts"]);
    }
    let a = wheels(&mut s);
    let b = wheels(&mut resumed);
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x["sinkage_m"], y["sinkage_m"]);
        assert_eq!(x["rut_depth_m"], y["rut_depth_m"]);
    }
}

#[test]
fn the_example_world_hash_is_what_it_was_before_soft_ground() {
    // The example world is on firm ground: its pinned state hashes are the ones the engine
    // pins for it (`examples.rs`), and its ground reads no rut.
    let mut s = common::example();
    run(&mut s, "sim.start", json!({}));
    seconds(&mut s, 1);
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["ruts"]["cells"],
        json!(0)
    );
}

#[test]
fn a_wheel_on_a_heap_of_loose_soil_finds_the_soil_s_own_softness() {
    // A metre of loose sand tipped under the car before the run (`docs/design/soil.md`,
    // *Loose soil under a wheel*): the ground rises by it, the car spawns on it, and its
    // wheels sink into it as the soil is loose, though the ground under it is firm.
    let heaped = |soft: Option<Value>| {
        let mut s = car_on_heap(256.0, soft);
        let point = run(&mut s, "query.soil", json!({"x": 0, "z": 20}));
        assert!(
            point["fill_m"].as_f64().unwrap() >= 0.3,
            "a metre of sand, settled: {point}"
        );
        assert_eq!(point["soil"], "sand");
        run(&mut s, "sim.start", json!({}));
        seconds(&mut s, 4);
        s
    };
    let mut s = heaped(None);
    for wheel in wheels(&mut s) {
        let sinkage = wheel["sinkage_m"].as_f64().unwrap();
        // Loose sand: about 8 cm for the default car's tyre, and a third more at most.
        assert!((0.05..=0.12).contains(&sinkage), "{wheel}");
        near(wheel["rut_depth_m"].as_f64().unwrap(), sinkage, "rut");
        assert!(wheel["soil_friction"].is_number(), "{wheel}");
        assert!(
            wheel["ground_pressure_pa"].as_f64().unwrap() > 1000.0,
            "{wheel}"
        );
    }
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["ruts"]["cells"],
        json!(4)
    );
    // A world that says its sand is firmer loose: the wheels sink far less into the same heap.
    let mut firm = heaped(Some(json!({"soft": {"n": 1.3, "k_phi_pa": 1.0e8}})));
    for wheel in wheels(&mut firm) {
        let sinkage = wheel["sinkage_m"].as_f64().unwrap();
        assert!(sinkage < 0.02, "{wheel}");
    }
    // A dressing thinner than a rut: not felt.
    let mut thin = car_on_heap(4.0, None);
    run(&mut thin, "sim.start", json!({}));
    seconds(&mut thin, 4);
    for wheel in wheels(&mut thin) {
        assert_eq!(wheel["sinkage_m"].as_f64().unwrap(), 0.0, "{wheel}");
        assert!(wheel["soil_friction"].is_null(), "{wheel}");
    }
    assert_eq!(
        run(&mut thin, "sim.state", json!({}))["ruts"]["cells"],
        json!(0)
    );
}

#[test]
fn a_wheel_packs_the_loose_soil_under_it_and_the_commands_say_so() {
    // A metre of loose sand under the car (`docs/design/soil.md`, *Compaction by wheels*):
    // set down on it, it sinks, and what its wheels sank is packed into the layer: the
    // sample lies lower with a bed, `query.soil` says how deep, `soil.inspect` the volume,
    // `sim.state` the work, and a kept run leaves it in the document, where `query.soil`
    // says the same without a run.
    let mut s = car_on_heap(256.0, None);
    let before = run(&mut s, "query.soil", json!({"x": 0.8, "z": 18.7}));
    let fill = before["fill_m"].as_f64().unwrap();
    assert!(fill >= 0.3, "{before}");
    for field in ["packed_m", "covered_m", "compacted_m", "unwritten_m"] {
        assert_eq!(before[field], json!(0.0), "{before}");
    }
    run(&mut s, "sim.start", json!({}));
    // Said only once there is something to say: at tick 0 nothing is noted.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(state.get("compaction").is_none(), "{state}");
    seconds(&mut s, 2);
    let under = run(&mut s, "query.soil", json!({"x": 0.8, "z": 18.7}));
    let packed_m = under["packed_m"].as_f64().unwrap();
    // About 8 cm of loose sand packed into a bed two thirds of that, and the ground lower
    // by the rest.
    assert!(packed_m > 0.03 && packed_m < 0.12, "{under}");
    assert_eq!(under["covered_m"], json!(0.0), "{under}");
    near(
        under["compacted_m"].as_f64().unwrap(),
        packed_m / gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE,
        "compacted_m",
    );
    assert_eq!(under["unwritten_m"], json!(0.0), "{under}");
    near(
        under["fill_m"].as_f64().unwrap(),
        fill - (packed_m / gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE - packed_m),
        "the fill after the packing",
    );
    near(
        under["height_m"].as_f64().unwrap(),
        under["fill_m"].as_f64().unwrap(),
        "the ground lies where the sand lies",
    );
    // In the heap's corner, over samples no wheel touched, nothing is packed.
    let away = run(&mut s, "query.soil", json!({"x": 7.9, "z": 12.2}));
    assert!(away["fill_m"].as_f64().unwrap() > 0.1, "{away}");
    for field in ["packed_m", "compacted_m", "unwritten_m"] {
        assert_eq!(away[field], json!(0.0), "{away}");
    }
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    // Listed from the first write on, and after the last note is written too: a wheel wrote.
    let compaction = &state["compaction"];
    assert!(compaction["writes"].as_u64().unwrap() >= 1, "{compaction}");
    assert!(compaction["samples"].as_u64().unwrap() >= 4, "{compaction}");
    assert!(
        compaction["settled_m3"].as_f64().unwrap() > 0.1,
        "{compaction}"
    );
    let layer = run(&mut s, "soil.inspect", json!({}));
    let packed_m3 = layer["packed_m3"].as_f64().unwrap();
    assert!(packed_m3 > 1.0 && packed_m3 < 60.0, "{layer}");
    // The run kept: the document has the bed, and a run that is not kept gives it back.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let kept = run(&mut s, "query.soil", json!({"x": 0.8, "z": 18.7}));
    near(
        kept["packed_m"].as_f64().unwrap(),
        packed_m,
        "the kept document",
    );
    let document = s.document();
    let sample = document
        .soil
        .as_ref()
        .and_then(|l| l.iter().find(|s| s.packed_m > 0.0))
        .unwrap();
    assert!(sample.packed_m > 0.0 && sample.fill_m < fill, "{sample:?}");
    let text = document.to_json().unwrap();
    assert!(text.contains("packed_m"), "the document writes the bed");
    let mut again = Session::new(gamecraft_world::World::from_json(&text).unwrap());
    near(
        run(&mut again, "query.soil", json!({"x": 0.8, "z": 18.7}))["packed_m"]
            .as_f64()
            .unwrap(),
        packed_m,
        "the document read again",
    );
}

/// A soil keeps the share of its volume it says where a wheel packed it (`soil.define`'s
/// `packed_volume_share`, `docs/design/soil.md`, *Compaction by wheels*): the same heap of
/// sand, said to keep 0.6 of it, settles further under the parked car than the engine's sand
/// (0.8) while its wheels sink about as deep, `query.soil`'s `compacted_m` is the bed over
/// the share its soil keeps, `soil.inspect` and the file say the share.
#[test]
fn a_soil_that_keeps_less_of_its_volume_settles_further_under_a_wheel() {
    let keeps = 0.6;
    let mut low = car_on_heap(256.0, Some(json!({"packed_volume_share": keeps})));
    let mut plain = car_on_heap(256.0, None);
    let read = |s: &mut Session| run(s, "query.soil", json!({"x": 0.8, "z": 18.7}));
    let tipped = read(&mut low)["fill_m"].as_f64().unwrap();
    assert!((read(&mut plain)["fill_m"].as_f64().unwrap() - tipped).abs() < 1e-9);
    // The command, the query and the file say the share.
    let soils = run(&mut low, "soil.inspect", json!({}));
    assert_eq!(soils["soils"]["sand"]["packed_volume_share"], json!(keeps));
    for name in ["earth", "clay", "snow", "gravel"] {
        assert_eq!(
            soils["soils"][name]["packed_volume_share"],
            json!(gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE),
            "{name}"
        );
    }
    assert_eq!(
        low.document().soil("sand").unwrap().packed_volume_share,
        keeps
    );
    for s in [&mut low, &mut plain] {
        run(s, "sim.start", json!({}));
        seconds(s, 2);
    }
    let (a, b) = (read(&mut low), read(&mut plain));
    let (packed_a, packed_b) = (
        a["packed_m"].as_f64().unwrap(),
        b["packed_m"].as_f64().unwrap(),
    );
    assert!(packed_a > 0.03 && packed_a < 0.12, "{a}");
    assert!(packed_b > 0.03 && packed_b < 0.12, "{b}");
    near(
        a["compacted_m"].as_f64().unwrap(),
        packed_a / keeps,
        "compacted_m over the soil's share",
    );
    near(
        b["compacted_m"].as_f64().unwrap(),
        packed_b / gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE,
        "compacted_m over the engine's share",
    );
    // Each lies lower by what its soil did not keep of what the ruts packed.
    near(
        a["fill_m"].as_f64().unwrap(),
        tipped - packed_a * (1.0 / keeps - 1.0),
        "the fill over the soil's share",
    );
    near(
        b["fill_m"].as_f64().unwrap(),
        tipped - packed_b * (1.0 / gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE - 1.0),
        "the fill over the engine's share",
    );
    assert!(
        b["fill_m"].as_f64().unwrap() - a["fill_m"].as_f64().unwrap() > 0.015,
        "the sand that keeps less lies {} against {}",
        a["fill_m"],
        b["fill_m"]
    );
}
