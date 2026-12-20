//! A kept world keeps who sits in which seat (`docs/design/physics.md`, *Seats*, since
//! 2026-12-20): `sim.stop {keep: true}` writes each seated character's seat into the
//! document, `entity.get` says so, and a new start seats the characters where they were, so
//! their input drives at once; a save and its load keep the seats the same; and a change that
//! takes a kept seat's vehicle or seat away, or puts two characters in one seat, is refused
//! naming the field and the seat.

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
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

/// Two seats: a driver's on the left, a gunner's on the right.
fn seats() -> Value {
    json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
         "eye": [0.0, 1.19, -0.45], "cushion": [-0.4, 0.5, -0.5]},
        {"id": "gunner", "role": "gunner", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
    ])
}

/// A flat world with a car on its wheels at (0, 20), facing north, with two seats, a driver
/// beside the one and a gunner beside the other.
fn car_world() -> Session {
    let mut s = Session::new(World::new("cars", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels(), "seats": seats(), "engine_force_n": 4000, "drag": 40}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Gunner", "at": [1.6, 19.5], "components": [{"type": "character"}]}),
    );
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The `seated` block of a character in `sim.state`, null on foot.
fn seated(s: &mut Session, name: &str) -> Value {
    let state = run(s, "sim.state", json!({}));
    let id = run(s, "entity.get", json!({"id": name}))["id"]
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

/// The car's place in the running world.
fn car_at(s: &mut Session) -> Value {
    run(s, "entity.get", json!({"id": "Car"}))["position"].clone()
}

/// The world playing, both seated, the car driven for a second, and kept. The session, back
/// in edit mode on the kept document.
fn kept_with_both_seated() -> Session {
    let mut s = car_world();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Gunner", "vehicle": "Car", "seat": "gunner"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0, "steer": 0.1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(&mut s, "sim.stop", json!({"keep": true}));
    s
}

#[test]
fn a_kept_world_says_who_sits_where_and_a_new_start_seats_them_at_once() {
    let mut s = kept_with_both_seated();
    // The document: each seated character's component says its seat, the vehicle and the
    // seat by id, and `entity.get` says it beside them. A character on foot is not there to
    // say it of.
    for (name, seat) in [("Driver", "driver"), ("Gunner", "gunner")] {
        let shown = run(&mut s, "entity.get", json!({"id": name}));
        assert_eq!(
            shown["seated"],
            json!({"vehicle": 1, "seat": seat}),
            "{shown}"
        );
        let character = shown["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "character")
            .unwrap();
        assert_eq!(character["seated"], json!({"vehicle": 1, "seat": seat}));
    }
    let text = s.document().to_json().unwrap();
    assert_eq!(text.matches("\"seated\"").count(), 2, "{text}");
    // Nothing plays: `vehicle.enter` is for a running world, as ever.
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
        &["no simulation is running"],
    );
    // Started again: both seated in the same seats at tick 0, before any step, seen from
    // the driver's seat as before; getting in again is refused.
    let start = run(&mut s, "sim.start", json!({}));
    assert_eq!(start["tick"], 0);
    assert!(
        start["problems"].as_array().unwrap().is_empty(),
        "{}",
        start["problems"]
    );
    assert_eq!(seated(&mut s, "Driver")["seat"], "driver");
    assert_eq!(seated(&mut s, "Gunner")["seat"], "gunner");
    assert_eq!(seated(&mut s, "Driver")["vehicle"], 1);
    assert_eq!(seated(&mut s, "Gunner")["role"], "gunner");
    let driver = run(&mut s, "entity.get", json!({"id": "Driver"}));
    assert_eq!(driver["seated"]["seat"], "driver");
    assert!(driver["seated"]["eye_m"].is_array(), "{driver}");
    assert!(
        driver["body"]["velocity"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v.as_f64() == Some(0.0)),
        "at rest: {driver}"
    );
    assert!(
        driver["seated"]["eye_m"][1].as_f64().unwrap() > 1.5,
        "over the cushion: {}",
        driver["seated"]
    );
    let shown = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    assert_eq!(shown["seats"][0]["occupant"], 2, "{shown}");
    assert_eq!(shown["seats"][1]["occupant"], 3, "{shown}");
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
        &["already sits in seat \"driver\""],
    );
    // The driver's input drives at once: no getting in first. Two seconds, from rest.
    let before = car_at(&mut s);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0, "steer": 0.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let after = car_at(&mut s);
    let dz = after[2].as_f64().unwrap() - before[2].as_f64().unwrap();
    assert!(dz < -1.0, "{before:?} to {after:?}");
    // Out again, and kept once more: the one that left has no seat in the document, and the
    // other keeps theirs.
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    run(&mut s, "sim.stop", json!({"keep": true}));
    let driver = run(&mut s, "entity.get", json!({"id": "Driver"}));
    assert!(driver["seated"].is_null(), "{driver}");
    assert!(!driver["components"].to_string().contains("\"seated\""));
    let gunner = run(&mut s, "entity.get", json!({"id": "Gunner"}));
    assert_eq!(gunner["seated"], json!({"vehicle": 1, "seat": "gunner"}));
    // A kept world started twice gives the same hash, to the bit.
    let twice = || {
        let mut s = Session::new(s.document().clone());
        run(&mut s, "sim.start", json!({}));
        let hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
        run(&mut s, "sim.step", json!({"ticks": 60}));
        hash
    };
    assert_eq!(twice(), twice());
}

#[test]
fn a_save_and_its_load_keep_the_seats() {
    let mut s = car_world();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Gunner", "vehicle": "Car", "seat": "gunner"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let save = run(&mut s, "sim.save", json!({}));
    let mut resumed = Session::new(World::new("other", 1));
    let loaded = run(&mut resumed, "sim.load", json!({"save": save}));
    let hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
    assert_eq!(loaded["hash"], hash);
    for name in ["Driver", "Gunner"] {
        assert_eq!(seated(&mut s, name), seated(&mut resumed, name), "{name}");
    }
    assert_eq!(seated(&mut resumed, "Driver")["seat"], "driver");
    assert_eq!(seated(&mut resumed, "Gunner")["seat"], "gunner");
    // The throttle the driver held is the save's: both go on the same, to the bit.
    for _ in 0..2 {
        let a = run(&mut s, "sim.step", json!({"ticks": 60}));
        let b = run(&mut resumed, "sim.step", json!({"ticks": 60}));
        assert_eq!(a["hash"], b["hash"]);
    }
    let a = car_at(&mut s);
    let b = car_at(&mut resumed);
    assert_eq!(a, b);
    assert!(a[2].as_f64().unwrap() < 15.0, "driven on: {a:?}");
}

#[test]
fn a_change_that_takes_a_kept_seat_away_or_doubles_it_is_refused_by_name() {
    let mut s = kept_with_both_seated();
    // The vehicle removed, or its component: the characters seated in it are checked.
    refuse(
        &mut s,
        "entity.remove",
        json!({"id": "Car"}),
        &[
            "character.seated.vehicle",
            "no entity of this world has that id",
        ],
    );
    // Both seats renamed (the driver's id now on the gunner's place): the gunner's seat is
    // gone under it, refused naming it and the seats there are now.
    let renamed = json!([
        {"id": "pilot", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
         "eye": [0.0, 1.19, -0.45], "cushion": [-0.4, 0.5, -0.5]},
        {"id": "driver", "role": "gunner", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
    ]);
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": renamed}),
        &[
            "character.seated.seat is \"gunner\"",
            "no seat with that id",
            "\"pilot\", \"driver\"",
        ],
    );
    // Two characters in one seat, as a hand edit makes it through a command: the gunner's
    // component says the driver's seat. Refused naming the seat, the other character and
    // the one refused: the first of them in id order where the whole document is checked,
    // else the one that changed.
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": "Gunner", "component": {"type": "character", "seated": {"vehicle": 1, "seat": "driver"}}}),
        &[
            "character.seated.seat is \"driver\"",
            "sits in seat \"driver\" of entity 1 already",
            "one character",
        ],
    );
    // The document is as it was: the gunner still in the gunner's seat.
    let gunner = run(&mut s, "entity.get", json!({"id": "Gunner"}));
    assert_eq!(gunner["seated"], json!({"vehicle": 1, "seat": "gunner"}));
    // The gunner's seat taken out.
    let one = json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
         "eye": [0.0, 1.19, -0.45], "cushion": [-0.4, 0.5, -0.5]}
    ]);
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": one}),
        &[
            "character.seated.seat is \"gunner\"",
            "no seat with that id",
            "\"driver\"",
        ],
    );
    // The gunner goes: its seat is free, and the car can go once the driver does too.
    run(&mut s, "entity.remove", json!({"id": "Gunner"}));
    refuse(
        &mut s,
        "entity.remove",
        json!({"id": "Car"}),
        &["character.seated.vehicle"],
    );
    run(&mut s, "entity.remove", json!({"id": "Driver"}));
    run(&mut s, "entity.remove", json!({"id": "Car"}));
    assert!(s.document().entity(gamecraft_world::EntityId(1)).is_none());
}
