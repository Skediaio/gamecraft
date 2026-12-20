//! A save slot keeps who sits in which seat (`docs/design/save.md`, `docs/design/physics.md`,
//! *Seats*, since 2026-12-20): a save written to a slot of one host while a driver and a
//! gunner are seated is loaded by another host of the same world with both seated in the
//! same seats, at the saved tick and hash, and the driver's throttle drives the car on.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, host_in, ok};
use gamecraft_automation::Host;
use serde_json::{Value, json};

/// A host of the world "Cars" (seed 7), its saves in the user's data folder under `dir`.
fn host_of(dir: &TempDir) -> Host {
    let mut h = host_in(dir);
    h.set_data_dir(dir.path().join("data"));
    ok(&mut h, "file.new", json!({"name": "Cars", "seed": 7}));
    h
}

/// A flat world with a car on its wheels at (0, 20), facing north, with a driver's seat and
/// a gunner's, and a character beside each.
fn car_world(h: &mut Host) {
    ok(
        h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    ok(
        h,
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "engine_force_n": 4000, "drag": 40, "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true},
                {"position": [0.8, 0.0, -1.3], "steer": true},
                {"position": [-0.8, 0.0, 1.3], "drive": true},
                {"position": [0.8, 0.0, 1.3], "drive": true}
            ], "seats": [
                {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]},
                {"id": "gunner", "role": "gunner", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
            ]}
        ]}),
    );
    ok(
        h,
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    ok(
        h,
        "entity.add",
        json!({"name": "Gunner", "at": [1.6, 19.5], "components": [{"type": "character"}]}),
    );
}

/// The `seated` block of a character in `sim.state`, null on foot.
fn seated(h: &mut Host, name: &str) -> Value {
    let state = ok(h, "sim.state", json!({}));
    let id = ok(h, "entity.get", json!({"id": name}))["id"]
        .as_u64()
        .unwrap();
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .map(|c| c["seated"].clone())
        .unwrap_or(Value::Null)
}

fn car_z(h: &mut Host) -> f64 {
    ok(h, "entity.get", json!({"id": "Car"}))["position"][2]
        .as_f64()
        .unwrap()
}

#[test]
fn a_slot_saved_with_a_driver_and_a_gunner_seated_loads_them_seated_in_another_host() {
    let dir = TempDir::new("seat-slot");
    let mut first = host_of(&dir);
    car_world(&mut first);
    ok(&mut first, "sim.start", json!({}));
    ok(&mut first, "sim.step", json!({"ticks": 30}));
    ok(
        &mut first,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    ok(
        &mut first,
        "vehicle.enter",
        json!({"entity": "Gunner", "vehicle": "Car", "seat": "gunner"}),
    );
    ok(
        &mut first,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0}),
    );
    ok(&mut first, "sim.step", json!({"ticks": 60}));
    let saved = ok(&mut first, "sim.save", json!({"slot": "1"}));
    assert_eq!(saved["slot"], "1");
    let (tick, hash) = (saved["tick"].clone(), saved["hash"].clone());
    assert_eq!(tick, 90);
    let z_saved = car_z(&mut first);
    // The first host goes on: the driver gets out and the gunner moves over.
    ok(&mut first, "vehicle.exit", json!({"entity": "Driver"}));
    ok(&mut first, "sim.step", json!({"ticks": 30}));

    // Another host of the same world, nothing playing: the slot is there, and its load
    // seats both where they were, at the saved tick and hash.
    let mut second = host_of(&dir);
    assert_eq!(second.save_root(), first.save_root());
    let saves = ok(&mut second, "sim.saves", json!({}));
    assert_eq!(saves["saves"][0]["slot"], "1", "{saves}");
    let loaded = ok(&mut second, "sim.load", json!({"slot": "1"}));
    assert_eq!(loaded["tick"], tick, "{loaded}");
    assert_eq!(loaded["hash"], hash, "{loaded}");
    assert_eq!(seated(&mut second, "Driver")["seat"], "driver");
    assert_eq!(seated(&mut second, "Gunner")["seat"], "gunner");
    assert!(seated(&mut second, "Driver")["throttle"].as_f64() == Some(1.0));
    // The throttle the save holds drives the car on, with nobody getting in first.
    ok(&mut second, "sim.step", json!({"ticks": 60}));
    assert!(
        car_z(&mut second) < z_saved - 1.0,
        "{} on from {z_saved}",
        car_z(&mut second)
    );
    // Loading it again in the first host puts it back where it was, seated both.
    let again = ok(&mut first, "sim.load", json!({"slot": "1"}));
    assert_eq!(again["hash"], hash);
    assert_eq!(seated(&mut first, "Driver")["seat"], "driver");
    assert_eq!(seated(&mut first, "Gunner")["seat"], "gunner");
}
