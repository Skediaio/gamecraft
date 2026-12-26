//! The parking brake through the commands (`docs/design/vehicle-dynamics.md`, *The parking
//! brake*): `parking_brake` is data of a vehicle's `brakes` block, on unless written off;
//! `vehicle.park` puts the brake on and lets it go while playing, and hostile values are
//! refused by name; the brake comes on when the last driver gets out and goes with a driver's
//! throttle; `vehicle.inspect`, `sim.state` and `entity.get` show what each knows; and it is
//! in the state hash.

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

fn seats() -> Value {
    json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]}
    ])
}

/// A flat world with three vehicles on their wheels: `Car` at (0, 20) with a `brakes` block
/// left to itself and so a parking brake, a driver's seat, and a `Driver` beside that seat;
/// `Trailer` at (10, 20) whose block says it has none; `Bare` at (30, 20) without a block.
fn world() -> Session {
    let mut s = Session::new(World::new("parked", 7));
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
            {"type": "vehicle", "wheels": wheels(), "seats": seats(), "brakes": {},
             "engine_force_n": 4000, "drag": 40}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Trailer", "at": [10, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels(), "brakes": {"parking_brake": false}}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Bare", "at": [30, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels()}
        ]}),
    );
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The vehicle as `vehicle.inspect` shows it.
fn inspect(s: &mut Session, vehicle: &str) -> Value {
    run(s, "vehicle.inspect", json!({"entity": vehicle}))
}

/// The vehicle as `sim.state` lists it.
fn state(s: &mut Session, vehicle: &str) -> Value {
    let id = run(s, "entity.get", json!({"id": vehicle}))["id"]
        .as_u64()
        .unwrap();
    let state = run(s, "sim.state", json!({}));
    state["vehicles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["entity"].as_u64() == Some(id))
        .cloned()
        .unwrap_or_else(|| panic!("no vehicle {vehicle}: {state}"))
}

/// The vehicle's component as `entity.get` shows it, as text.
fn shown(s: &mut Session, vehicle: &str) -> String {
    let shown = run(s, "entity.get", json!({"id": vehicle}));
    shown["components"].to_string()
}

#[test]
fn a_parking_brake_is_data_of_the_brakes_block_on_unless_written_off() {
    let mut s = world();
    // Left to itself the block has one and says nothing of it; false is written.
    let car = shown(&mut s, "Car");
    assert!(car.contains(r#""brakes":{}"#), "{car}");
    assert!(!car.contains("parking_brake"), "{car}");
    let trailer = shown(&mut s, "Trailer");
    assert!(
        trailer.contains(r#""brakes":{"parking_brake":false}"#),
        "{trailer}"
    );
    let bare = shown(&mut s, "Bare");
    assert!(!bare.contains("brakes"), "{bare}");
    // Changed as a whole, like the rest of the block: true is read and not written back.
    let r = run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "brakes": {"torque_nm": 1500, "parking_brake": true}}),
    );
    assert_eq!(r["vehicle"]["brakes"], json!({"torque_nm": 1500.0}));
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Trailer", "brakes": {"parking_brake": true}}),
    );
    assert!(shown(&mut s, "Trailer").contains(r#""brakes":{}"#));
    // Anything but a boolean, and a field almost named, are refused by name.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "brakes": {"parking_brake": "no"}}),
        &["`brakes.parking_brake` must be true or false"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "brakes": {"parking_brak": false}}),
        &[
            "`brakes.parking_brak` is not a field of `brakes`",
            "the nearest is \"parking_brake\"",
        ],
    );
}

#[test]
fn vehicle_park_puts_the_parking_brake_on_and_lets_it_go() {
    let mut s = world();
    // While editing: nothing to park.
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Car"}),
        &["no simulation is running"],
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let car = inspect(&mut s, "Car");
    assert_eq!(car["parking_brake"], false);
    assert_eq!(car["has_parking_brake"], true);
    assert_eq!(state(&mut s, "Car")["parking_brake"], false);
    let before = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let id = run(&mut s, "entity.get", json!({"id": "Car"}))["id"].clone();
    // On: by the command, with `on` left out.
    let r = run(&mut s, "vehicle.park", json!({"entity": "Car"}));
    assert_eq!(r, json!({"entity": id, "parking_brake": true}));
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], true);
    assert_eq!(state(&mut s, "Car")["parking_brake"], true);
    let parked = run(&mut s, "sim.state", json!({}))["hash"].clone();
    assert_ne!(parked, before, "the parking brake is in the state hash");
    // The document says nothing of it: the block is as it was.
    assert!(shown(&mut s, "Car").contains(r#""brakes":"#));
    // Off again.
    let r = run(
        &mut s,
        "vehicle.park",
        json!({"entity": "Car", "on": false}),
    );
    assert_eq!(r, json!({"entity": id, "parking_brake": false}));
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], false);
    assert_eq!(run(&mut s, "sim.state", json!({}))["hash"], before);
    // A vehicle without one: refused, naming the block.
    let trailer = inspect(&mut s, "Trailer");
    assert_eq!(trailer["has_parking_brake"], false);
    assert_eq!(trailer["parking_brake"], false);
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Trailer"}),
        &["has no parking brake: its `brakes` block says `parking_brake` false"],
    );
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Bare"}),
        &["has no parking brake: it has no `brakes` block"],
    );
    // Hostile parameters name the parameter and the nearest valid value.
    refuse(&mut s, "vehicle.park", json!({}), &["missing `entity`"]);
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Nobody"}),
        &["`entity`"],
    );
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Car", "on": "yes"}),
        &["`on`"],
    );
    refuse(
        &mut s,
        "vehicle.park",
        json!({"entity": "Car", "brake": true}),
        &["unknown parameter `brake`"],
    );
}

#[test]
fn the_last_driver_out_puts_it_on_and_a_driver_s_throttle_lets_it_go() {
    let mut s = world();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], false);
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    assert_eq!(
        inspect(&mut s, "Car")["parking_brake"],
        true,
        "the last driver out put it on, from now"
    );
    assert_eq!(state(&mut s, "Car")["parking_brake"], true);
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], true);
    // In again: only the brake pedal leaves it on, and the throttle lets it go.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "brake": 1.0}),
    );
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], true);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 0.5}),
    );
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], false);
}

/// A rule may park a vehicle: a machine that works standing (an excavator's arm swung over
/// its tracks) is parked by its pack's rule as its driver sits down, and the driver's
/// throttle lets it go as ever. The rule's park is not recorded; the run replays to its hash.
#[test]
fn a_rule_parks_the_vehicle_its_driver_sits_down_in() {
    let mut s = world();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "park", "once": false, "when": {"event": "entered", "target": "Car"},
                "do": [{"command": "vehicle.park", "params": {"entity": "$target"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let errors = state["trigger_errors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(errors.is_empty(), "{state}");
    assert_eq!(
        inspect(&mut s, "Car")["parking_brake"],
        true,
        "the rule parked the car its driver sat down in"
    );
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], true);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 0.5}),
    );
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert_eq!(inspect(&mut s, "Car")["parking_brake"], false);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert!(
        !commands.contains(&"vehicle.park"),
        "the rule's park is not recorded: {commands:?}"
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}
