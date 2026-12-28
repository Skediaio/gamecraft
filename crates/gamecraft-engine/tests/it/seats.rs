//! The seat commands (`docs/design/physics.md`, *Seats*): `vehicle.enter` and `vehicle.exit`
//! seat a character in a vehicle and take it out while playing; the seats are data of the
//! vehicle (vehicle.add and vehicle.set take them, `component.list` documents them); hostile
//! values are refused, naming the field and the nearest valid value; a driver's `sim.input`
//! drives and `ai.drive` brings the vehicle to its point; `vehicle.inspect`, `sim.state` and
//! `ai.inspect` show it; a trigger fires on `entered` and `exited`, and a trigger's `do` may
//! seat a character; the journal records it all and replays to the same hash.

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
use gamecraft_world::{VarValue, World};
use serde_json::{Value, json};

fn wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

fn seats() -> Value {
    json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]},
        {"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}
    ])
}

/// A flat world with a car on its wheels at (0, 20), facing north, with two seats, and three
/// characters: one beside the driver's seat, one near the passenger's, one out of reach.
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
        json!({"name": "Passenger", "at": [1.6, 17.5], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Far", "at": [6, 19.5], "components": [{"type": "character"}]}),
    );
    s
}

/// The car's seat as `vehicle.inspect` shows it.
fn inspect_seat(s: &mut Session, index: usize) -> Value {
    s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()["seats"][index].clone()
}

/// The `seated` block of a character in `sim.state`, null on foot.
fn seated(s: &mut Session, name: &str) -> Value {
    let state = s.run("sim.state", &json!({})).unwrap();
    let id = s.run("entity.get", &json!({"id": name})).unwrap()["id"]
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

#[test]
fn a_character_enters_the_nearest_free_seat_and_leaves_onto_its_exit_point() {
    let mut s = car_world();
    // While editing: nothing to sit in.
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
        &["no simulation is running"],
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // Left out: the nearest free seat, the driver's for the one beside it.
    let r = s
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    assert_eq!(r["seat"], "driver");
    assert_eq!(r["index"], 0);
    assert_eq!(r["role"], "driver");
    assert_eq!(r["vehicle"], 1);
    let block = seated(&mut s, "Driver");
    assert_eq!(block["vehicle"], 1);
    assert_eq!(block["seat"], "driver");
    assert_eq!(block["throttle"], 0.0);
    // `vehicle.inspect` shows who sits where.
    assert_eq!(inspect_seat(&mut s, 0)["occupant"], 2);
    assert!(inspect_seat(&mut s, 1)["occupant"].is_null());
    // Out of reach: the nearest free seat is too far, and it says which and how far.
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Far", "vehicle": "Car", "seat": "passenger"}),
        &["seat \"passenger\"", "m from entity", "enter_reach_m"],
    );
    // By id: the passenger's, for the one near it; taken, for the driver.
    let r = s
        .run(
            "vehicle.enter",
            &json!({"entity": "Passenger", "vehicle": "Car", "seat": "passenger"}),
        )
        .unwrap();
    assert_eq!(r["seat"], "passenger");
    assert_eq!(r["index"], 1);
    assert_eq!(r["role"], "passenger");
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Far", "vehicle": "Car", "seat": "driver"}),
        &["taken by entity"],
    );
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Far", "vehicle": "Car"}),
        &["all are taken"],
    );
    // An unknown seat: the nearest one.
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Far", "vehicle": "Car", "seat": "passanger"}),
        &["`seat` is \"passanger\"", "nearest: \"passenger\""],
    );
    // Leaving: onto the seat's exit point, on the ground.
    let r = s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    assert_eq!(r["seat"], "driver");
    assert_eq!(r["vehicle"], 1);
    assert_eq!(r["at"], json!([-1.6, 0.0, 19.5]));
    assert!(seated(&mut s, "Driver").is_null());
    assert!(inspect_seat(&mut s, 0)["occupant"].is_null());
    refuse(
        &mut s,
        "vehicle.exit",
        json!({"entity": "Driver"}),
        &["sits in no seat"],
    );
    // No vehicle, no character.
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Far", "vehicle": "Far"}),
        &["has no vehicle component"],
    );
    refuse(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Car", "vehicle": "Car"}),
        &["is not a character"],
    );
}

#[test]
fn a_drivers_input_drives_the_car_and_the_vehicles_own_input_adds_to_it() {
    let mut s = car_world();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // On foot: refused, by name.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0}),
        &["`throttle`", "sits in no seat"],
    );
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    )
    .unwrap();
    // Out of range.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "steer": 1.5}),
        &["`steer`", "-1 to 1"],
    );
    // A change to the vehicle keeps who sits in it.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "brake_force_n": 20000.0}),
    )
    .unwrap();
    assert_eq!(
        inspect_seat(&mut s, 0)["occupant"],
        2,
        "still seated after a vehicle.set"
    );
    s.run("sim.input", &json!({"entity": "Driver", "throttle": 1.0}))
        .unwrap();
    assert_eq!(seated(&mut s, "Driver")["throttle"], 1.0);
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let speed = |s: &mut Session| {
        s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()["speed_mps"]
            .as_f64()
            .unwrap()
    };
    assert!(speed(&mut s) > 2.0);
    // A passenger's throttle drives nothing.
    s.run(
        "vehicle.enter",
        &json!({"entity": "Passenger", "vehicle": "Car", "seat": "passenger"}),
    )
    .unwrap();
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Passenger", "throttle": 1.0}),
        &["no driver's seat"],
    );
    // The driver brakes: a `sim.input` of its own holds the other fields, as for a vehicle.
    s.run("sim.input", &json!({"entity": "Driver", "brake": 1.0}))
        .unwrap();
    let before = speed(&mut s);
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    assert!(speed(&mut s) < before, "the driver brakes");
    s.run(
        "sim.input",
        &json!({"entity": "Driver", "throttle": 0.0, "brake": 0.0}),
    )
    .unwrap();
    // Leaving lets the controls go: on foot, the three are refused again.
    s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    assert!(seated(&mut s, "Driver").is_null());
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0}),
        &["`throttle`", "sits in no seat"],
    );
}

#[test]
fn seats_are_data_of_the_vehicle_and_refused_by_name() {
    let mut s = car_world();
    let depth_before = undo_depth(&s);
    // Shown by the commands that set it, and by the document.
    let v = &s.run("entity.get", &json!({"id": "Car"})).unwrap()["components"];
    let vehicle = v
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle");
    let vehicle = vehicle.unwrap();
    assert_eq!(vehicle["seats"], seats());
    assert!(
        vehicle.get("enter_reach_m").is_none(),
        "the default is not written"
    );
    let r = s
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "enter_reach_m": 4.5, "enter_prompt": "Board"}),
        )
        .unwrap();
    assert_eq!(r["vehicle"]["enter_reach_m"], 4.5);
    assert_eq!(r["vehicle"]["enter_prompt"], "Board");
    assert_eq!(r["vehicle"]["seats"], seats());
    assert_eq!(undo_depth(&s), depth_before + 1, "one undo step");
    // Hostile seats, by the field with the nearest valid value.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [{"id": "driver"}]}),
        &["`seats[0]`", "missing field `position`"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [{"id": "driver", "position": [0, 0.1, 0]}]}),
        &["`seats[0]`", "missing field `exit`"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [{"id": "driver", "position": [0, 0.1, 0], "exit": [1, 0, 0], "rolle": "driver"}]}),
        &["`seats[0]`", "rolle"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": "front"}),
        &["`seats` must be array"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [
            {"id": "driver", "position": [0, 0.1, 0], "exit": [1, 0, 0]},
            {"id": "driver", "position": [0, 0.1, 1], "exit": [1, 0, 1]}
        ]}),
        &["vehicle.seats[1].id", "seats[0]"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "enter_reach_m": 0.0}),
        &["vehicle.enter_reach_m"],
    );
    // A seat's camera takes every mode of a camera block; a following one without a target
    // follows the vehicle, and a field of another mode is still refused.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [
            {"id": "driver", "position": [0, 0.1, 0], "exit": [1, 0, 0],
             "camera": {"mode": "follow", "position": [0, 1, 0]}}
        ]}),
        &[
            "vehicle.seats[0].camera.position",
            "applies only to fixed mode",
        ],
    );
    // The catalog documents the fields.
    let list = s.run("component.list", &json!({})).unwrap();
    let doc = serde_json::to_string(&list).unwrap();
    for field in ["seats", "enter_reach_m", "enter_prompt"] {
        assert!(doc.contains(&format!("\"{field}\"")), "{field}");
    }
}

fn undo_depth(s: &Session) -> usize {
    common::undo_depth(s)
}

#[test]
fn an_order_that_drives_bring_the_car_to_its_point_and_is_reported() {
    let mut s = car_world();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    refuse(
        &mut s,
        "ai.drive",
        json!({"entity": "Driver", "to": [0, 0]}),
        &["sits in no seat", "vehicle.enter"],
    );
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    )
    .unwrap();
    refuse(
        &mut s,
        "ai.drive",
        json!({"entity": "Driver", "to": [0, 0], "speed_mps": -1.0}),
        &["`speed_mps`"],
    );
    refuse(
        &mut s,
        "ai.drive",
        json!({"entity": "Driver", "to": [1e30, 0]}),
        &["`to`"],
    );
    s.run(
        "vehicle.enter",
        &json!({"entity": "Passenger", "vehicle": "Car", "seat": "passenger"}),
    )
    .unwrap();
    refuse(
        &mut s,
        "ai.drive",
        json!({"entity": "Passenger", "to": [0, 0]}),
        &["no driver's seat"],
    );
    let r = s
        .run(
            "ai.drive",
            &json!({"entity": "Driver", "to": [0, 0], "speed_mps": 8.0}),
        )
        .unwrap();
    assert_eq!(r["drive"]["to"], json!([0.0, 0.0]));
    assert_eq!(r["drive"]["speed_mps"], 8.0);
    assert_eq!(r["drive"]["arrived"], false);
    assert_eq!(r["drive"]["vehicle"], 1);
    assert_eq!(r["drive"]["seat"], "driver");
    let drive = |s: &mut Session| {
        s.run("ai.inspect", &json!({"entity": "Driver"})).unwrap()["drive"].clone()
    };
    assert_eq!(drive(&mut s)["distance_m"], 20.0);
    for _ in 0..20 {
        s.run("sim.step", &json!({"ticks": 60})).unwrap();
        if drive(&mut s)["arrived"] == true {
            break;
        }
    }
    let d = drive(&mut s);
    assert_eq!(d["arrived"], true);
    assert!(d["distance_m"].as_f64().unwrap() <= 2.0, "{d}");
    // The order ends: `to` left out, or null.
    let r = s.run("ai.drive", &json!({"entity": "Driver"})).unwrap();
    assert!(r["drive"].is_null());
    assert!(drive(&mut s).is_null());
    s.run(
        "ai.drive",
        &json!({"entity": "Driver", "to": [5, 0], "speed_mps": 4.0}),
    )
    .unwrap();
    assert_eq!(drive(&mut s)["to"], json!([5.0, 0.0]));
    s.run("ai.drive", &json!({"entity": "Driver", "to": null}))
        .unwrap();
    assert!(drive(&mut s).is_null());
}

/// A driver that goes down at the wheel lets go of it (`design/physics.md`, *Seats*): from
/// the next tick its seat asks nothing, what it held is let go, its order ends with a reason
/// among the step's `problems`, and `ai.drive` is refused for it by name.
#[test]
fn a_driver_that_goes_down_lets_go_of_the_wheel_and_its_order_ends_with_a_reason() {
    let mut s = car_world();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    )
    .unwrap();
    let speed = |s: &mut Session| {
        s.run("sim.state", &json!({"hash": false})).unwrap()["vehicles"][0]["speed_mps"]
            .as_f64()
            .unwrap()
    };
    let throttle = |s: &mut Session| seated(s, "Driver")["throttle"].as_f64().unwrap();
    s.run(
        "ai.drive",
        &json!({"entity": "Driver", "to": [0, 0], "speed_mps": 6.0}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 90})).unwrap();
    let driving = speed(&mut s);
    assert!(driving > 2.0, "the order drives the car: {driving}");
    assert!(throttle(&mut s) > 0.0);
    // A command takes the driver's health between two ticks: it is dead in its seat.
    s.run(
        "entity.set_component",
        &json!({"id": "Driver", "component": {"type": "health", "max": 100, "current": 0}}),
    )
    .unwrap();
    // No order for a driver that is down: refused, by name, with the way out.
    refuse(
        &mut s,
        "ai.drive",
        json!({"entity": "Driver", "to": [0, 0]}),
        &["is down", "revive"],
    );
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let problems = step["problems"].as_array().unwrap().clone();
    assert!(
        problems.iter().any(|why| {
            let why = why.as_str().unwrap();
            why.contains("order to drive") && why.contains("is down")
        }),
        "the order ended, and says why: {problems:?}"
    );
    let drive = |s: &mut Session| {
        s.run("ai.inspect", &json!({"entity": "Driver"})).unwrap()["drive"].clone()
    };
    assert!(drive(&mut s).is_null(), "the order is gone");
    assert_eq!(throttle(&mut s), 0.0, "what it held is let go");
    let block = seated(&mut s, "Driver");
    assert_eq!(block["throttle"], 0.0, "{block}");
    assert_eq!(block["brake"], 0.0, "{block}");
    // Nothing brakes the car and nothing drives it: it coasts.
    let last = s.run("sim.step", &json!({"ticks": 60})).unwrap();
    let coasting = speed(&mut s);
    assert!(coasting < driving, "{driving} then {coasting}");
    assert_eq!(throttle(&mut s), 0.0);
    // The journal replays it to the same hash at every entry: the letting go is the tick's
    // own, not the host's.
    let journal = s.journal().expect("a journal while playing");
    let end = last["hash"].as_str().unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.hash, end);
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

#[test]
fn triggers_fire_on_entered_and_exited_and_a_trigger_may_seat_a_character() {
    let mut s = car_world();
    run(&mut s, "var.set", json!({"name": "ins", "value": 0}));
    run(&mut s, "var.set", json!({"name": "outs", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "in", "once": false, "when": {"event": "entered", "target": "Car"},
                "do": [{"command": "var.set", "params": {"name": "ins", "add": 1}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "out", "when": {"event": "exited", "who": "Driver"},
                "do": [{"command": "var.set", "params": {"name": "outs", "add": 1}}]}),
    );
    // A trigger seats the passenger when the driver gets in.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "follow", "when": {"event": "entered", "who": "Driver"},
                "do": [{"command": "vehicle.enter", "params": {"entity": "Passenger", "vehicle": "Car"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let vars = |s: &Session, name: &str| s.current_world().vars[name].clone();

    assert_eq!(vars(&s, "ins"), VarValue::Number(1.0), "the driver");
    assert_eq!(
        inspect_seat(&mut s, 1)["occupant"],
        3,
        "seated by the trigger"
    );
    // The passenger's `entered` is an event of the tick after: it is reported, and fires.
    let r = run(&mut s, "sim.step", json!({"ticks": 1}));

    let entered: Vec<u64> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "entered")
        .filter_map(|e| e["who"].as_u64())
        .collect();
    assert_eq!(
        entered,
        [3],
        "the passenger's entered, by the trigger: {}",
        r["events"]
    );
    assert_eq!(vars(&s, "ins"), VarValue::Number(2.0));
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(vars(&s, "outs"), VarValue::Number(1.0));
    assert_eq!(vars(&s, "ins"), VarValue::Number(2.0));
    // No trigger error came of it.
    let state = run(&mut s, "sim.state", json!({}));
    assert!(
        state["trigger_errors"].as_array().unwrap().is_empty(),
        "{state}"
    );
}

#[test]
fn the_journal_records_entering_and_leaving_and_replays_to_the_same_hash() {
    let mut s = car_world();
    s.run("sim.start", &json!({})).unwrap();
    let step = |s: &mut Session, ticks: u32| s.run("sim.step", &json!({"ticks": ticks})).unwrap();
    step(&mut s, 30);
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    )
    .unwrap();
    s.run("sim.input", &json!({"entity": "Driver", "throttle": 0.6}))
        .unwrap();
    let a = step(&mut s, 60);
    s.run(
        "ai.drive",
        &json!({"entity": "Driver", "to": [0, 0], "speed_mps": 5.0}),
    )
    .unwrap();
    let b = step(&mut s, 120);
    s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    let c = step(&mut s, 30);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "sim.step",
            "vehicle.enter",
            "sim.input",
            "sim.step",
            "ai.drive",
            "sim.step",
            "vehicle.exit",
            "sim.step"
        ],
        "the trigger's commands are not recorded, the seat's are"
    );
    let end = c["hash"].as_str().unwrap();
    assert_eq!(journal.end.clone().unwrap().hash, end);
    // A replay of the journal reaches the same hash at every entry.
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.hash, end);
    let _ = (a, b);
}
