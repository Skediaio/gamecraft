//! A seat's `weapons` through the commands (`docs/design/physics.md`, *Seats*; `decisions.md`,
//! 2026-12-09): vehicle.add and vehicle.set take it, a seat is refused naming the field when
//! it is not true or false, and the document writes it only when false; `vehicle.enter`,
//! `vehicle.inspect`, `entity.get` and `sim.state` say it of the seat; the one seated in a seat
//! that refuses fires nothing, `sim.fire` is refused naming the seat, `sim.input` stores the
//! weapon fields and notes that they act on nothing; `vehicle.exit` and a `vehicle.set` that
//! lets the seat again give the weapon back.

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
use gamecraft_world::{Component, World};
use serde_json::{Value, json};

fn wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

fn driver() -> Value {
    json!({"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]})
}

/// The passenger's seat; `weapons` is left out where `weapons` is `None`.
fn passenger(weapons: Option<bool>) -> Value {
    let mut seat =
        json!({"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]});
    if let Some(weapons) = weapons {
        seat["weapons"] = json!(weapons);
    }
    seat
}

/// A flat world with a car on its wheels at (0, 20), facing north, a driver's seat and a
/// passenger's seat whose `weapons` is as given, and beside them a driver and a passenger,
/// each with a launcher.
fn car_world(passenger_weapons: Option<bool>) -> Session {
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
            {"type": "vehicle", "wheels": wheels(), "seats": [driver(), passenger(passenger_weapons)],
             "engine_force_n": 4000, "drag": 40}
        ]}),
    );
    for (name, at) in [("Driver", [-1.6, 19.5]), ("Passenger", [1.6, 19.5])] {
        run(
            "entity.add",
            json!({"name": name, "at": at, "components": [
                {"type": "character"}, {"type": "launcher"}
            ]}),
        );
    }
    s
}

/// The world, playing, settled.
fn playing(passenger_weapons: Option<bool>) -> Session {
    let mut s = car_world(passenger_weapons);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s
}

/// The `seated` block of a character in `sim.state`, null on foot.
fn seated(s: &mut Session, name: &str) -> Value {
    let id = s.run("entity.get", &json!({"id": name})).unwrap()["id"]
        .as_u64()
        .unwrap();
    character(s, id)["seated"].clone()
}

/// The character `id` in `sim.state`.
fn character(s: &mut Session, id: u64) -> Value {
    let state = s.run("sim.state", &json!({})).unwrap();
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .cloned()
        .unwrap_or(Value::Null)
}

fn entity(s: &mut Session, name: &str) -> Value {
    s.run("entity.get", &json!({"id": name})).unwrap()
}

/// The passenger in its seat.
fn seated_passenger(s: &mut Session) -> Value {
    s.run(
        "vehicle.enter",
        &json!({"entity": "Passenger", "vehicle": "Car", "seat": "passenger"}),
    )
    .unwrap()
}

fn step(s: &mut Session, ticks: u32) -> Value {
    s.run("sim.step", &json!({"ticks": ticks})).unwrap()
}

#[test]
fn the_field_is_left_to_its_default_written_only_when_false_and_refused_by_name() {
    let mut s = car_world(None);
    // Left out: the occupant may use its own weapon, and the document does not say so.
    let car = entity(&mut s, "Car");
    assert!(car["components"].to_string().find("weapons").is_none());
    let seats = |s: &Session| {
        let Some(car) = s.document().entities().find(|e| e.name == "Car") else {
            panic!("the car is in the document")
        };
        let Component::Vehicle(vehicle) = car
            .components
            .iter()
            .find(|c| matches!(c, Component::Vehicle(_)))
            .unwrap()
        else {
            panic!("the car has its vehicle")
        };
        serde_json::to_value(&vehicle.seats).unwrap()
    };
    // False is taken by vehicle.add, and written for that seat only.
    let mut added = car_world(Some(false));
    assert_eq!(
        seats(&added),
        json!([
            {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]},
            {"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5], "weapons": false}
        ])
    );
    // True is the default: nothing is written for it.
    let r = added
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "seats": [driver(), passenger(Some(true))]}),
        )
        .unwrap();
    assert!(
        r["vehicle"]["seats"][1].get("weapons").is_none(),
        "the answer writes a seat as the document does: {r}"
    );
    assert!(seats(&added)[0].get("weapons").is_none());
    assert!(
        seats(&added)[1].get("weapons").is_none(),
        "true is not written"
    );
    // What is not true or false is refused, naming the seat, the field and the reason.
    for bad in [json!("no"), json!(0), json!(null), json!([false])] {
        let mut seat = passenger(None);
        seat["weapons"] = bad.clone();
        refuse(
            &mut s,
            "vehicle.set",
            json!({"entity": "Car", "seats": [driver(), seat]}),
            &[
                "`seats[1]`",
                "`weapons` of a seat must be true or false",
                "expected a boolean",
            ],
        );
    }
}

#[test]
fn every_report_says_whether_the_seat_lets_its_own_weapon() {
    let mut s = playing(Some(false));
    // Before anybody sits: the seat says it, the driver's says the default.
    let seats = entity(&mut s, "Car");
    assert!(seats["seated"].is_null(), "on foot: nothing to say");
    let inspect = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert_eq!(inspect["seats"][0]["weapons"], true);
    assert_eq!(inspect["seats"][1]["weapons"], false);
    let r = seated_passenger(&mut s);
    assert_eq!(
        r["weapons"], false,
        "vehicle.enter says it of the seat taken"
    );
    assert_eq!(r["role"], "passenger");
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car"}),
    )
    .unwrap();
    let block = seated(&mut s, "Passenger");
    assert_eq!(
        block,
        json!({"vehicle": 1, "seat": "passenger", "role": "passenger", "weapons": false,
               "active_weapon": "none", "throttle": 0.0, "steer": 0.0, "brake": 0.0})
    );
    let block = seated(&mut s, "Driver");
    assert_eq!(block["weapons"], true);
    assert_eq!(block["seat"], "driver");
    // entity.get: the same, without the pedals, and with where the one in the seat has its
    // eyes (since 2026-12-09): a standing body's over the seat's base, this seat having
    // neither a cushion nor an eye.
    let got = entity(&mut s, "Passenger");
    let base = got["position"].clone();
    assert_eq!(
        got["seated"],
        json!({"vehicle": 1, "seat": "passenger", "role": "passenger", "weapons": false,
               "eye_m": [base[0], base[1].as_f64().unwrap() + 1.65, base[2]]})
    );
    assert_eq!(entity(&mut s, "Driver")["seated"]["weapons"], true);
    // A character on foot: nothing.
    s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    assert!(entity(&mut s, "Driver")["seated"].is_null());
}

#[test]
fn the_one_in_a_seat_that_refuses_fires_nothing_and_is_told_so() {
    let mut s = playing(Some(false));
    let id = entity(&mut s, "Passenger")["id"].as_u64().unwrap();
    seated_passenger(&mut s);
    // The weapon fields are stored, and the answer says they act on nothing.
    let r = s
        .run(
            "sim.input",
            &json!({"entity": "Passenger", "fire": true, "aiming": true}),
        )
        .unwrap();
    assert_eq!(r["fire"], true);
    assert_eq!(r["aiming"], true);
    assert_eq!(
        r["note"],
        "entity 3 sits in seat \"passenger\" of entity 1, whose `weapons` is false: `fire`, `aiming` act on nothing of its own weapon while it sits there (design/physics.md, Seats)"
    );
    // A field let go says nothing, and a press is noted too.
    let r = s
        .run("sim.input", &json!({"entity": "Passenger", "reload": true}))
        .unwrap();
    assert!(r["note"].as_str().unwrap().contains("`reload`"), "{r}");
    let r = s
        .run(
            "sim.input",
            &json!({"entity": "Passenger", "fire": false, "aiming": false, "reload": false}),
        )
        .unwrap();
    assert!(r.get("note").is_none(), "{r}");
    // Held again: nothing leaves, and the state says the weapon is down, by the seat.
    s.run("sim.input", &json!({"entity": "Passenger", "fire": true}))
        .unwrap();
    for _ in 0..3 {
        let r = step(&mut s, 10);
        assert!(r["shots"].as_array().unwrap().is_empty(), "{r}");
    }
    let state = character(&mut s, id);
    assert_eq!(state["magazine"]["left"], 10, "{state}");
    assert_eq!(state["magazine"]["shots"], 0, "{state}");
    assert_eq!(state["weapon_down"]["by"], "seat", "{state}");
    assert_eq!(state["seated"]["weapons"], false);
    // `sim.fire` is refused, naming the seat and the ways out, and changes nothing.
    refuse(
        &mut s,
        "sim.fire",
        json!({"entity": "Passenger"}),
        &[
            "seat \"passenger\"",
            "`weapons` is false",
            "vehicle.exit",
            "vehicle.set",
        ],
    );
    // The driver's seat lets its weapon: the same input fires.
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car"}),
    )
    .unwrap();
    let r = s
        .run("sim.input", &json!({"entity": "Driver", "fire": true}))
        .unwrap();
    assert!(r.get("note").is_none(), "{r}");
    let r = step(&mut s, 1);
    let shots = r["shots"].as_array().unwrap();
    assert_eq!(shots.len(), 1, "{r}");
    assert_ne!(shots[0]["entity"].as_u64().unwrap(), id);
}

#[test]
fn getting_out_or_a_seat_that_lets_again_gives_the_weapon_back() {
    let mut s = playing(Some(false));
    let id = entity(&mut s, "Passenger")["id"].as_u64().unwrap();
    seated_passenger(&mut s);
    s.run("sim.input", &json!({"entity": "Passenger", "fire": true}))
        .unwrap();
    assert!(step(&mut s, 5)["shots"].as_array().unwrap().is_empty());
    // A vehicle.set with the same seats, the passenger's let again: whoever sits there stays
    // seated and may use its weapon from now.
    let r = s
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "seats": [driver(), passenger(Some(true))]}),
        )
        .unwrap();
    assert_eq!(r["vehicle"]["seats"][1]["id"], "passenger");
    assert_eq!(seated(&mut s, "Passenger")["weapons"], true);
    let r = step(&mut s, 1);
    assert_eq!(
        r["shots"].as_array().unwrap().len(),
        1,
        "the trigger still held fires: {r}"
    );
    assert_eq!(character(&mut s, id)["weapon_down"], Value::Null);
    // Out of the seat: the same, and back in: quiet again.
    s.run("sim.input", &json!({"entity": "Passenger", "fire": false}))
        .unwrap();
    let r = s
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "seats": [driver(), passenger(Some(false))]}),
        )
        .unwrap();
    assert_eq!(r["vehicle"]["seats"][1]["weapons"], false);
    assert_eq!(seated(&mut s, "Passenger")["weapons"], false);
    s.run("vehicle.exit", &json!({"entity": "Passenger"}))
        .unwrap();
    assert!(seated(&mut s, "Passenger").is_null());
    // The rate since the shot before passes while the trigger is let go; held again, one
    // shot leaves in the next tick.
    step(&mut s, 6);
    s.run("sim.input", &json!({"entity": "Passenger", "fire": true}))
        .unwrap();
    assert_eq!(
        step(&mut s, 1)["shots"].as_array().unwrap().len(),
        1,
        "on foot the trigger fires again"
    );
}

/// A seat taken and left changes who fires what, never who the simulation keeps as armed:
/// the kept list is a fresh walk's before, in the seat and after it
/// (`common::armed_as_a_walk`).
#[test]
fn a_seat_taken_and_left_leaves_the_armed_a_fresh_walk_s() {
    use crate::common::armed_as_a_walk;
    let mut s = car_world(Some(true));
    for name in ["Driver", "Passenger", "Car"] {
        s.run(
            "entity.set_component",
            &json!({"id": name, "component": {"type": "model", "asset": "models/crate.glb"}}),
        )
        .unwrap();
    }
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 30);
    assert_eq!(armed_as_a_walk(&s, "the start"), 2, "the two characters");
    seated_passenger(&mut s);
    armed_as_a_walk(&s, "the passenger's seat taken");
    step(&mut s, 30);
    armed_as_a_walk(&s, "the passenger seated");
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    )
    .unwrap();
    step(&mut s, 30);
    armed_as_a_walk(&s, "the driver seated");
    s.run("vehicle.exit", &json!({"entity": "Passenger"}))
        .unwrap();
    armed_as_a_walk(&s, "the passenger's seat left");
    step(&mut s, 30);
    s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    step(&mut s, 30);
    assert_eq!(armed_as_a_walk(&s, "both on foot"), 2);
    // The one in the seat removed, and the car under the other.
    seated_passenger(&mut s);
    step(&mut s, 5);
    s.run("entity.remove", &json!({"id": "Passenger"})).unwrap();
    assert_eq!(armed_as_a_walk(&s, "the seated one removed"), 1);
    step(&mut s, 5);
    armed_as_a_walk(&s, "and five ticks");
}
