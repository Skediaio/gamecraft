//! The drivetrain and the brakes through the commands (`docs/design/vehicle-dynamics.md`,
//! *Step 3*): `vehicle.add` and `vehicle.set` take the blocks, as a document writes them, and
//! refuse what is wrong in them, naming the field all the way down; `sim.input` takes the
//! handbrake, the clutch pedal and the buttons for a vehicle with a drivetrain and for its
//! seated driver, and refuses them, by name, without what they need; `vehicle.inspect` and
//! `sim.state` read the engine, the gear, the clutch, the differentials and each wheel's
//! torques; a vehicle without the blocks drives as before.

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
use gamecraft_world::World;
use serde_json::{Value, json};

/// Runs `command`, which must succeed.
fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// Steps the running simulation `count` ticks.
fn ticks(s: &mut Session, count: u32) {
    run(s, "sim.step", json!({"ticks": count}));
}

/// Steps the running simulation `seconds` seconds.
fn seconds(s: &mut Session, seconds: u32) {
    run(s, "sim.step", json!({"seconds": seconds}));
}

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

/// A flat world with a crate on the ground at (0, 0), with a shape and a body.
fn crate_world() -> Session {
    let mut s = Session::new(World::new("cars", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200}
        ]}),
    );
    s
}

/// A flat world with a car on its wheels at (0, 20), facing north, with a driver's and a
/// passenger's seat, its `drivetrain` and `brakes` blocks as given (null for none), and two
/// characters beside it. Not started.
fn car_world(drivetrain: Value, brakes: Value) -> Session {
    let mut s = Session::new(World::new("cars", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "wheels": wheels(), "seats": seats(), "engine_force_n": 4000,
             "drag": 40, "drivetrain": drivetrain, "brakes": brakes}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Passenger", "at": [1.6, 17.5], "components": [{"type": "character"}]}),
    );
    s
}

/// The crate's `vehicle` component as `entity.get` shows it.
fn crate_vehicle(s: &mut Session) -> Value {
    run(s, "entity.get", json!({"id": "Crate"}))["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap()
        .clone()
}

/// The car as `vehicle.inspect` reads it.
fn inspect(s: &mut Session) -> Value {
    run(s, "vehicle.inspect", json!({"entity": "Car"}))
}

/// The `seated` block of a character in `sim.state`.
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
        .unwrap()["seated"]
        .clone()
}

#[test]
fn vehicle_add_and_set_take_the_blocks_and_refuse_what_is_wrong_in_them_by_name() {
    let mut s = crate_world();
    let answer = run(
        &mut s,
        "vehicle.add",
        json!({"entity": "Crate", "wheels": wheels(), "drivetrain": {}, "brakes": {
            "bias": 0.7, "front_wheels": [0, 1], "handbrake_wheels": [2, 3]}}),
    );
    assert_eq!(answer["vehicle"]["drivetrain"], json!({}));
    assert_eq!(
        answer["vehicle"]["brakes"],
        json!({"bias": 0.7, "front_wheels": [0, 1], "handbrake_wheels": [2, 3]})
    );
    assert_eq!(crate_vehicle(&mut s)["drivetrain"], json!({}));
    assert_eq!(crate_vehicle(&mut s)["brakes"], answer["vehicle"]["brakes"]);
    // A full block, written as the document writes it.
    let given = json!({"engine": {"idle_rpm": 900.0}, "gearbox": {"mode": "manual"}, "axles": [
        {"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.5, "lockable": true}}]});
    let answer = run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": given}),
    );
    assert_eq!(answer["vehicle"]["drivetrain"], given);
    assert_eq!(crate_vehicle(&mut s)["drivetrain"], given);
    // null takes a block away, one undo step each (two before: the terrain and the crate).
    assert_eq!(undo_depth(&s), 4);
    for block in ["drivetrain", "brakes"] {
        let answer = run(
            &mut s,
            "vehicle.set",
            json!({"entity": "Crate", block: null}),
        );
        assert!(answer["vehicle"][block].is_null(), "{answer}");
        assert!(crate_vehicle(&mut s)[block].is_null());
    }
    assert_eq!(undo_depth(&s), 6);
    s.undo().unwrap();
    assert_eq!(crate_vehicle(&mut s)["brakes"]["bias"], 0.7);
    s.undo().unwrap();
    assert_eq!(crate_vehicle(&mut s)["drivetrain"], given);

    // A field that is not the block's: the nearest. A value of the wrong shape: its field,
    // all the way down. A block that is not an object.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"engine": {"idle_rpmms": 900}}}),
        &[
            "`drivetrain.engine.idle_rpmms` is not a field of `drivetrain.engine`",
            "the nearest is \"idle_rpm\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"axles": [{"wheels": [2, 3], "differential": {"lock": true}}]}}),
        &[
            "`drivetrain.axles[0].differential.lock`",
            "the nearest is \"lockable\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"engine": {"idle_rpm": "fast"}}}),
        &["`drivetrain.engine.idle_rpm` must be a number, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"axles": [{"wheels": [2, 3]}, {"wheels": [2, "x"]}]}}),
        &["`drivetrain.axles[1].wheels[1]` must be a whole number from 0, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"axles": [{}]}}),
        &[
            "`drivetrain.axles[0]` is missing `wheels`",
            "such as [2, 3]",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": [1]}),
        &["`drivetrain` must be object", "got an array"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "brakes": {"byas": 0.6}}),
        &[
            "`brakes.byas` is not a field of `brakes`",
            "the nearest is \"bias\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "brakes": "strong"}),
        &["`brakes` must be object", "got the string \"strong\""],
    );
    // A number out of its range, or a block that does not fit its vehicle: the document's
    // check, which names the field the same way.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"engine": {"idle_rpm": 700.0}}}),
        &[
            "vehicle.drivetrain.engine.idle_rpm is 700",
            "800 to 6500 rpm",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"engine": {"torque_curve": [
            {"rpm": 800, "torque_nm": 105}, {"rpm": 700, "torque_nm": 120}]}}}),
        &[
            "vehicle.drivetrain.engine.torque_curve[1].rpm",
            "above the 800 rpm",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"axles": [{"wheels": [0, 1]}]}}),
        &["vehicle.drivetrain.axles[0].wheels[0]", "drive true"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "drivetrain": {"transfer": {}}}),
        &["vehicle.drivetrain.transfer", "two axles"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "brakes": {"bias": 0.7, "front_wheels": [0, 5]}}),
        &["vehicle.brakes.front_wheels[1]", "give 0 to 3"],
    );
    // A block left to its defaults takes the steering wheels for the front.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "brakes": {}}),
    );
    assert_eq!(crate_vehicle(&mut s)["brakes"], json!({}));
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Crate", "brakes": {"torque_nm": 0.0}}),
        &["vehicle.brakes.torque_nm"],
    );
    // Nothing of the above was stored.
    assert_eq!(crate_vehicle(&mut s)["drivetrain"], given);
}

#[test]
fn a_car_with_a_drivetrain_is_driven_by_input_and_read_as_its_engine_gear_and_clutch() {
    let mut s = car_world(json!({}), json!({}));
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 120);
    // At rest in first, the engine at its idle, the clutch let in, one open axle.
    let resting = inspect(&mut s);
    let drivetrain = &resting["drivetrain"];
    assert_eq!(drivetrain["gear"], 1, "{resting}");
    assert_eq!(drivetrain["gears"], 5);
    assert_eq!(drivetrain["automatic"], true);
    assert_eq!(drivetrain["shifting"], Value::Null);
    assert!(
        (drivetrain["engine_rpm"].as_f64().unwrap() - 800.0).abs() < 60.0,
        "{drivetrain}"
    );
    assert_eq!(
        drivetrain["differentials"],
        json!([{"wheels": [2, 3], "transfer": false, "locked": false}])
    );
    for (index, wheel) in resting["wheels"].as_array().unwrap().iter().enumerate() {
        assert!(wheel["drive_torque_nm"].is_number(), "{wheel}");
        assert_eq!(wheel["brake_torque_nm"], 0.0, "{wheel}");
        if index < 2 {
            assert_eq!(
                wheel["drive_torque_nm"], 0.0,
                "the front axle is not driven"
            );
        }
    }
    // Full throttle for two seconds: the engine turns with the wheels and drives the rear
    // axle; the answer of the input is as it was.
    let id = resting["entity"].as_u64().unwrap();
    let answer = run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    assert_eq!(
        answer,
        json!({"entity": id, "throttle": 1.0, "steer": 0.0, "brake": 0.0})
    );
    seconds(&mut s, 2);
    let driving = inspect(&mut s);
    // Well on its way after two: this car's drag is 40, and the clutch lets the engine in
    // from an engagement of 0.3 as it gathers way.
    assert!(driving["speed_mps"].as_f64().unwrap() > 4.0, "{driving}");
    let drivetrain = &driving["drivetrain"];
    assert!(
        drivetrain["engine_rpm"].as_f64().unwrap() > 1500.0,
        "{drivetrain}"
    );
    assert!(
        drivetrain["clutch_torque_nm"].as_f64().unwrap() > 0.0,
        "{drivetrain}"
    );
    assert!(
        driving["wheels"][2]["drive_torque_nm"].as_f64().unwrap() > 0.0,
        "{driving}"
    );
    assert_eq!(driving["wheels"][0]["drive_torque_nm"], 0.0);
    // The brakes are a torque now: 900 N·m a front wheel, the rear share the rest by the
    // bias of 0.65.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 0, "brake": 1}),
    );
    ticks(&mut s, 3);
    let braking = inspect(&mut s);
    for wheel in &braking["wheels"].as_array().unwrap()[..2] {
        assert_eq!(wheel["brake_torque_nm"], 900.0, "{braking}");
    }
    for wheel in &braking["wheels"].as_array().unwrap()[2..] {
        assert!(
            (wheel["brake_torque_nm"].as_f64().unwrap() - 900.0 * 0.35 / 0.65).abs() < 1.0e-9,
            "{braking}"
        );
    }
    // The handbrake: twice the brake's torque, on the wheels the block names, and read back
    // in the input while it is on.
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "brake": 0, "handbrake": 1}),
    );
    assert_eq!(answer["handbrake"], 1.0);
    ticks(&mut s, 2);
    let held = inspect(&mut s);
    assert_eq!(held["input"]["handbrake"], 1.0);
    assert_eq!(held["wheels"][0]["brake_torque_nm"], 0.0);
    assert_eq!(held["wheels"][2]["brake_torque_nm"], 1800.0);
    // The clutch pedal opens the clutch: nothing crosses it.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "handbrake": 0, "clutch": 1}),
    );
    ticks(&mut s, 2);
    let open = inspect(&mut s);
    assert_eq!(open["drivetrain"]["clutch"], 0.0);
    assert_eq!(open["drivetrain"]["clutch_slipping"], true);
    assert_eq!(open["wheels"][2]["drive_torque_nm"], 0.0);
    assert_eq!(open["input"]["clutch"], 1.0);
    // Out of range.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "handbrake": 2}),
        &["`handbrake`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "clutch": -1}),
        &["`clutch`"],
    );
    // An automatic shifts by itself: the buttons are refused, by name, with the way out.
    // Off, they are nothing: a window sends them with its zeros.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "clutch": 0, "gear_up": false, "gear_down": false, "diff_lock": false}),
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "gear_up": true}),
        &["`gear_up` needs a manual gearbox", "`mode` \"manual\""],
    );
    // Manual, while playing: a press shifts once, when it turns true.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "drivetrain": {"gearbox": {"mode": "manual"}}}),
    );
    ticks(&mut s, 30);
    assert_eq!(inspect(&mut s)["drivetrain"]["gear"], 1);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "clutch": 0, "gear_up": true}),
    );
    ticks(&mut s, 30);
    let up = inspect(&mut s);
    assert_eq!(up["drivetrain"]["gear"], 2, "{up}");
    assert_eq!(up["drivetrain"]["automatic"], false);
    assert_eq!(up["input"]["gear_up"], true);
    ticks(&mut s, 30);
    assert_eq!(
        inspect(&mut s)["drivetrain"]["gear"],
        2,
        "held true, it shifts no further"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "gear_up": false}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "gear_up": true}),
    );
    ticks(&mut s, 30);
    assert_eq!(inspect(&mut s)["drivetrain"]["gear"], 3);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "gear_up": false, "gear_down": true}),
    );
    ticks(&mut s, 30);
    assert_eq!(inspect(&mut s)["drivetrain"]["gear"], 2);
    // The differential lock: a toggle on the press, on an axle marked lockable.
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "drivetrain": {"gearbox": {"mode": "manual"}, "axles": [
            {"wheels": [2, 3], "differential": {"lockable": true}}]}}),
    );
    ticks(&mut s, 3);
    let read = inspect(&mut s);
    assert_eq!(
        read["drivetrain"]["differentials"],
        json!([{"wheels": [2, 3], "transfer": false, "locked": false}])
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "gear_down": false, "diff_lock": true}),
    );
    ticks(&mut s, 3);
    let locked = inspect(&mut s);
    assert_eq!(locked["drivetrain"]["differentials"][0]["locked"], true);
    assert_eq!(locked["input"]["diff_lock"], true);
    ticks(&mut s, 10);
    assert_eq!(
        inspect(&mut s)["drivetrain"]["differentials"][0]["locked"],
        true,
        "held true, it stays locked"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "diff_lock": false}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "diff_lock": true}),
    );
    ticks(&mut s, 3);
    let unlocked = inspect(&mut s);
    assert_eq!(unlocked["drivetrain"]["differentials"][0]["locked"], false);
    // `sim.state` lists the same drivetrain and the same wheel torques.
    let state = run(&mut s, "sim.state", json!({}));
    let read = inspect(&mut s);
    assert_eq!(state["vehicles"][0]["drivetrain"], read["drivetrain"]);
    assert_eq!(
        state["vehicles"][0]["wheels"][2]["drive_torque_nm"],
        read["wheels"][2]["drive_torque_nm"]
    );
}

#[test]
fn a_seated_driver_asks_for_the_handbrake_the_clutch_the_gears_and_the_lock() {
    let mut s = car_world(
        json!({"gearbox": {"mode": "manual"}, "axles": [
            {"wheels": [2, 3], "differential": {"lockable": true}}]}),
        json!({"front_wheels": [0, 1], "handbrake_wheels": [2, 3]}),
    );
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "handbrake": 1}),
        &["`handbrake`", "sits in no seat"],
    );
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car", "seat": "driver"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "handbrake": 0.5, "clutch": 1, "gear_up": true, "diff_lock": true}),
    );
    // `sim.state` shows what the driver asks, each while it is on.
    let asked = seated(&mut s, "Driver");
    assert_eq!(asked["handbrake"], 0.5, "{asked}");
    assert_eq!(asked["clutch"], 1.0);
    assert_eq!(asked["gear_up"], true);
    assert_eq!(asked["diff_lock"], true);
    ticks(&mut s, 3);
    let read = inspect(&mut s);
    assert!(
        (read["wheels"][2]["brake_torque_nm"].as_f64().unwrap() - 900.0).abs() < 1.0e-9,
        "half the handbrake's torque: {read}"
    );
    assert_eq!(read["drivetrain"]["clutch"], 0.0);
    assert_eq!(read["drivetrain"]["differentials"][0]["locked"], true);
    assert!(
        read["input"].is_null(),
        "the vehicle's own input: a driver's asks are not stored on it"
    );
    ticks(&mut s, 30);
    assert_eq!(inspect(&mut s)["drivetrain"]["gear"], 2);
    // A passenger drives nothing: refused, by name, and nothing changes.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Passenger", "vehicle": "Car", "seat": "passenger"}),
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Passenger", "clutch": 1}),
        &["`clutch`", "no driver's seat"],
    );
    // What the driver no longer asks is no longer shown.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "handbrake": 0, "clutch": 0, "gear_up": false, "diff_lock": false}),
    );
    let quiet = seated(&mut s, "Driver");
    for field in ["handbrake", "clutch", "gear_up", "diff_lock"] {
        assert!(quiet.get(field).is_none(), "{field}: {quiet}");
    }
}

#[test]
fn without_the_blocks_a_vehicle_drives_as_before_and_the_new_pedals_are_refused_by_name() {
    let mut s = car_world(Value::Null, Value::Null);
    // The answers show the blocks as null.
    let vehicle = run(&mut s, "entity.get", json!({"id": "Car"}))["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap()
        .clone();
    assert!(vehicle["drivetrain"].is_null() && vehicle["brakes"].is_null());
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 30);
    let read = inspect(&mut s);
    assert!(read["drivetrain"].is_null(), "{read}");
    assert_eq!(
        read["wheels"][2]["brake_torque_nm"], 0.0,
        "a force at the contact"
    );
    run(&mut s, "sim.input", json!({"entity": "Car", "throttle": 1}));
    seconds(&mut s, 1);
    let rolling = inspect(&mut s);
    assert!(rolling["speed_mps"].as_f64().unwrap() > 2.0, "{rolling}");
    // The handbrake holds the wheels furthest back by the force of the brakes.
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "handbrake": 1}),
    );
    assert_eq!(answer["handbrake"], 1.0);
    seconds(&mut s, 2);
    let held = inspect(&mut s);
    assert_eq!(held["input"]["handbrake"], 1.0);
    assert!(
        held["speed_mps"].as_f64().unwrap() < rolling["speed_mps"].as_f64().unwrap(),
        "it slows: {held}"
    );
    assert!(
        held["wheels"][2]["longitudinal_force_n"].as_f64().unwrap() < 0.0,
        "the rear tyres brake: {held}"
    );
    // What needs a drivetrain is refused, by name, with the way out, and nothing is stored;
    // off, it is nothing, so a window may send its zeros to any car.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "handbrake": 0}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "clutch": 0, "gear_up": false, "gear_down": false, "diff_lock": false}),
    );
    for field in ["clutch", "gear_up", "gear_down", "diff_lock"] {
        let needles = [
            format!("`{field}` needs a drivetrain"),
            "vehicle.set".to_owned(),
        ];
        refuse(
            &mut s,
            "sim.input",
            json!({"entity": "Car", field: if field == "clutch" { json!(1) } else { json!(true) }}),
            &[needles[0].as_str(), needles[1].as_str()],
        );
    }
    assert!(
        inspect(&mut s)["input"].get("clutch").is_none(),
        "nothing was stored"
    );
    // A character's field is still refused for a vehicle, and the pedals are listed.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "forward": 1}),
        &[
            "`forward` is a character's input",
            "`gear_up`, `gear_down` and `diff_lock`",
        ],
    );
}

/// The generic heavy 4x4 (5.5 t, a diesel of 520 N.m, four gears) is driven through the
/// commands, by input records (2026-12-08, the vehicle sprint): the throttle takes it from
/// rest to 60 km/h on the flat in the time its engine allows, the steering turns the wheels
/// at the rate the document gives and takes the vehicle round, the back pedal stops it and
/// backs it, and the handbrake holds the rear axle.
#[test]
fn the_heavy_four_by_four_is_driven_by_input_records_through_the_commands() {
    let wheel = |x: f64, z: f64, steer: bool| {
        json!({"position": [x, 0.396, z], "steer": steer, "drive": true,
               "radius_m": 0.47, "suspension_m": 0.3, "spring_n_per_m": 115900,
               "bump_n_s_per_m": 6000, "rebound_n_s_per_m": 10000, "travel_m": 0.25,
               "wheel_mass_kg": 70, "tyre_pressure_kpa": 300, "tyre_width_m": 0.3,
               "tyre_sidewall_m": 0.25, "reference_load_n": 13500,
               "cornering_stiffness_n_per_rad": 175000})
    };
    let mut s = Session::new(World::new("drive", 7));
    run(
        &mut s,
        "material.set",
        json!({"name": "asphalt", "resistance_mpa": 5.0}),
    );
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 8192, "cell_m": 64, "material": "asphalt"}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "4x4", "at": [0, 0], "offset_m": 0.654, "components": [
            {"type": "shape", "kind": "box", "size": [2.05, 1.4, 4.85]},
            {"type": "body", "mass_kg": 5220},
            {"type": "vehicle",
             "wheels": [wheel(-0.93, -1.65, true), wheel(0.93, -1.65, true),
                        wheel(-0.93, 1.65, false), wheel(0.93, 1.65, false)],
             "max_steer_deg": 30, "rolling_resistance": 0.018, "drag": 1.84,
             "steering": {"rate_dps": 60},
             "anti_roll": [{"wheels": [0, 1], "n_per_m": 60000}, {"wheels": [2, 3], "n_per_m": 40000}],
             "drivetrain": {
                 "engine": {"torque_curve": [
                     {"rpm": 700, "torque_nm": 300}, {"rpm": 1000, "torque_nm": 420},
                     {"rpm": 1400, "torque_nm": 495}, {"rpm": 1800, "torque_nm": 520},
                     {"rpm": 2200, "torque_nm": 512}, {"rpm": 2600, "torque_nm": 495},
                     {"rpm": 3000, "torque_nm": 450}, {"rpm": 3400, "torque_nm": 398},
                     {"rpm": 3600, "torque_nm": 330}],
                     "inertia_kg_m2": 0.8, "braking_nm": 90},
                 "clutch": {"torque_nm": 900},
                 "gearbox": {"ratios": [4.08, 2.59, 1.59, 1.0], "final_drive": 5.13},
                 "axles": [{"wheels": [0, 1]}, {"wheels": [2, 3]}],
                 "transfer": {"kind": "limited_slip", "bias_ratio": 3.0, "lockable": true}
             },
             "brakes": {"torque_nm": 4500, "bias": 0.6, "front_wheels": [0, 1],
                        "handbrake_wheels": [2, 3], "handbrake_torque_nm": 5000},
             "seats": [
                 {"id": "driver", "role": "driver", "position": [-0.5, -0.15, -0.9],
                  "exit": [-1.9, -1.05, -0.9], "eye": [-0.5, 0.55, -1.05]},
                 {"id": "gunner", "role": "gunner", "position": [0.0, 0.5, 0.2],
                  "exit": [0.0, 0.5, 0.2], "door": false, "eye": [0.0, 1.25, 0.05]}
             ]}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Driver", "at": [-1.9, 0.9], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    seconds(&mut s, 3);
    // The nearest free seat with a door is the driver's.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "4x4"}),
    );
    // At rest the dashboard reads the automatic's first gear and 0 km/h (for a vehicle that
    // was never stepped the bindings read neutral and the idle from its component).
    {
        let widgets = run(&mut s, "hud.state", json!({"for": "Driver"}))["widgets"].clone();
        let of = |bind: &str| {
            widgets
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["bind"] == bind)
                .map(|w| w["value"].clone())
        };
        assert_eq!(of("vehicle.gear"), Some(json!(1)), "{widgets}");
        let speed = widgets
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "vehicle.speed_kmh")
            .map(|w| w["text"].clone());
        assert_eq!(speed, Some(json!("0 km/h")), "{widgets}");
    }
    let look = |s: &mut Session| run(s, "vehicle.inspect", json!({"entity": "4x4"}));
    let speed_kmh = |s: &mut Session| {
        run(s, "vehicle.inspect", json!({"entity": "4x4"}))["speed_mps"]
            .as_f64()
            .unwrap()
            * 3.6
    };
    // From rest: the throttle alone, as the window's W sends it. The engine revs to its
    // launch speed, the clutch takes hold and first gear pulls.
    let mut t_s = 0.0;
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 1.0, "steer": 0.0}),
    );
    while speed_kmh(&mut s) < 60.0 && t_s < 30.0 {
        seconds(&mut s, 1);
        t_s += 1.0;
    }
    assert!(
        (4.0..=12.0).contains(&t_s),
        "0 to 60 km/h in {t_s} s by the throttle alone"
    );
    let read = look(&mut s);
    let gear = read["drivetrain"]["gear"].as_i64().unwrap();
    assert!(
        (2..=3).contains(&gear) && read["drivetrain"]["differentials"][2]["locked"] == json!(false),
        "in second or third by 60, the transfer unlocked: {read}"
    );
    // `sim.state` says the same per vehicle (speed_mps, its wheels' steer_deg, the drivetrain's
    // gear and engine_rpm) and what the seated driver asks.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let vehicles = state["vehicles"].as_array().unwrap();
    assert_eq!(vehicles.len(), 1, "{state}");
    let car = &vehicles[0];
    assert!(
        car["speed_mps"].as_f64().unwrap() > 16.0
            && car["drivetrain"]["engine_rpm"].as_f64().unwrap() > 1500.0
            && car["wheels"][0]["steer_deg"].as_f64().is_some(),
        "{car}"
    );
    let driver = run(&mut s, "entity.get", json!({"id": "Driver"}))["id"]
        .as_u64()
        .unwrap();
    let seated = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(driver))
        .unwrap()["seated"]
        .clone();
    assert_eq!(seated["seat"], json!("driver"), "{seated}");
    assert_eq!(
        (
            seated["throttle"].as_f64(),
            seated["steer"].as_f64(),
            seated["brake"].as_f64()
        ),
        (Some(1.0), Some(0.0), Some(0.0)),
        "{seated}"
    );
    // The steering turns the wheels at the document's rate and the vehicle round with them.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 0.4, "steer": 1.0}),
    );
    ticks(&mut s, 30);
    let read = look(&mut s);
    let steer_deg = read["steer_deg"].as_f64().unwrap();
    // The rate at the speed: 60 deg/s over `1 + (speed / half_rate)^2`, half a second of it.
    let over =
        read["speed_mps"].as_f64().unwrap() / gamecraft_world::limits::STEER_HALF_RATE_DEFAULT_MPS;
    let expected = 0.5 * 60.0 / (1.0 + over * over);
    assert!(
        (steer_deg - expected).abs() < 1.5 && steer_deg < 30.0,
        "half a second of full left lock, at its rate for the speed: {steer_deg} against {expected}"
    );
    let heading = |s: &mut Session| {
        run(s, "entity.get", json!({"id": "4x4"}))["rotation_y_deg"]
            .as_f64()
            .unwrap()
    };
    let before = heading(&mut s);
    seconds(&mut s, 3);
    let turned = (heading(&mut s) - before + 360.0) % 360.0;
    assert!(
        turned > 20.0 && turned < 120.0,
        "three seconds at lock take it round: {turned}"
    );
    // The back pedal: the brake, and the reverse once it has stopped.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": -1.0, "steer": 0.0, "brake": 1.0}),
    );
    let mut stop_s = 0;
    while speed_kmh(&mut s) > 1.0 && stop_s < 15 {
        ticks(&mut s, 15);
        stop_s += 1;
    }
    assert!(stop_s < 15, "it stops under the back pedal");
    seconds(&mut s, 4);
    let read = look(&mut s);
    assert!(
        read["speed_mps"].as_f64().unwrap() < -1.0 && read["drivetrain"]["gear"] == json!(-1),
        "and backs: {read}"
    );
    // The handbrake: the rear axle's brake, with the engine off the throttle.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 0.0, "steer": 0.0, "brake": 0.0, "handbrake": 1.0}),
    );
    seconds(&mut s, 3);
    let read = look(&mut s);
    assert!(
        read["speed_mps"].as_f64().unwrap().abs() < 0.2,
        "held by the handbrake: {read}"
    );
    let wheels = read["wheels"].as_array().unwrap();
    assert!(
        wheels[2]["brake_torque_nm"].as_f64().unwrap() >= 500.0,
        "on the rear wheels: {wheels:?}"
    );
}
