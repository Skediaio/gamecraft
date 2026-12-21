//! The actuator commands (`docs/design/physics.md`, *Actuators*): `joint.add` and `joint.set`
//! give a hinge or a slider an actuator, and the document shows it; `sim.input` drives the
//! actuators below a body with `axes` and `targets`; `joint.inspect`, `vehicle.inspect` and
//! `sim.state` read them back; a seat's `controls` drive them through its occupant's actions;
//! hostile values are refused, naming the field and the nearest valid value; and in a session
//! of peers `axes` and `targets` are refused.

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

/// A flat world with an undercarriage (a 5000 kg box), a boom hinged to it about z with an
/// actuator of 6000 N·m at 30 degrees a second, a bucket hinged to the boom's far end with
/// one of 1500 N·m at 60 degrees a second, and a character beside it. The document before a
/// session starts.
fn world() -> Session {
    let mut s = Session::new(World::new("actuators", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Slew", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [2, 1, 2]},
            {"type": "body", "mass_kg": 5000}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Boom", "at": [1.5, 0], "offset_m": 2.0, "components": [
            {"type": "shape", "kind": "box", "size": [3, 0.3, 0.3]},
            {"type": "body", "mass_kg": 300}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Bucket", "at": [3.4, 0], "offset_m": 1.75, "components": [
            {"type": "shape", "kind": "box", "size": [0.8, 0.8, 0.8]},
            {"type": "body", "mass_kg": 100}
        ]}),
    );
    // The boom hinged to the undercarriage, the bucket to the boom's far end (pinned under
    // the boom's end, so that curled down it swings clear of it), each with an actuator.
    run(
        "joint.add",
        json!({"entity": "Boom", "other": "Slew", "kind": "revolute",
               "anchor": [-1.5, 0.15, 0], "other_anchor": [0, 2.15, 0],
               "axis": [0, 0, 1], "limits_deg": [-80, 60],
               "actuator": {"speed_dps": 30, "max_torque_nm": 12_000}}),
    );
    run(
        "joint.add",
        json!({"entity": "Bucket", "other": "Boom", "kind": "revolute",
               "anchor": [-0.4, 0, 0], "other_anchor": [1.5, -0.25, 0],
               "axis": [0, 0, 1], "limits_deg": [-90, 90],
               "actuator": {"speed_dps": 60, "max_torque_nm": 1500}}),
    );
    run(
        "entity.add",
        json!({"name": "Driver", "at": [-3, 3], "components": [{"type": "character"}]}),
    );
    s
}

/// The world, playing and settled for 30 ticks.
fn playing() -> Session {
    let mut s = world();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s
}

/// The id of an entity by name.
fn id(s: &mut Session, name: &str) -> u64 {
    s.run("entity.get", &json!({"id": name})).unwrap()["id"]
        .as_u64()
        .unwrap()
}

/// The joint of an entity as `entity.get` shows it.
fn joint(s: &mut Session, name: &str) -> Value {
    let components = s.run("entity.get", &json!({"id": name})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    let mut joint = components
        .into_iter()
        .find(|c| c["type"] == "joint")
        .unwrap();
    joint.as_object_mut().unwrap().remove("type");
    joint
}

#[test]
fn a_hinge_gets_its_actuator_from_the_document_and_shows_it() {
    let mut s = world();
    let boom = joint(&mut s, "Boom");
    assert_eq!(
        boom["actuator"],
        json!({"speed_dps": 30.0, "max_torque_nm": 12_000.0})
    );
    assert_eq!(boom["motor"], Value::Null);
    let bucket = joint(&mut s, "Bucket");
    assert_eq!(
        bucket["actuator"],
        json!({"speed_dps": 60.0, "max_torque_nm": 1500.0})
    );
    assert_eq!(bucket["other"], json!(id(&mut s, "Boom")));
    // The slew has no joint: no actuator.
    assert!(
        s.run("entity.get", &json!({"id": "Slew"})).unwrap()["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["type"] != "joint")
    );
    // `joint.set` takes it off with null, and puts it back.
    let depth = common::undo_depth(&s);
    s.run("joint.set", &json!({"entity": "Boom", "actuator": null}))
        .unwrap();
    assert_eq!(joint(&mut s, "Boom")["actuator"], Value::Null);
    s.run(
        "joint.set",
        &json!({"entity": "Boom", "actuator": {"speed_dps": 45, "max_torque_nm": 14_000}}),
    )
    .unwrap();
    assert_eq!(
        joint(&mut s, "Boom")["actuator"],
        json!({"speed_dps": 45.0, "max_torque_nm": 14_000.0})
    );
    // One undo step takes off the last of the two, and leaves the other.
    s.undo().unwrap();
    assert_eq!(common::undo_depth(&s), depth + 1);
    assert_eq!(joint(&mut s, "Boom")["actuator"], Value::Null);
}

#[test]
fn an_actuator_is_refused_with_a_motor_with_the_other_kinds_shape_and_out_of_range() {
    let mut s = world();
    // Not with a motor: a hinge has one drive.
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "motor": {"target_dps": 10, "max_torque_nm": 20}}),
        &["`actuator` and `motor` together"],
    );
    // A hinge takes a rotary actuator, not a linear one.
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_mps": 1, "max_force_n": 100}}),
        &["`actuator.max_force_n`", "speed_dps, max_torque_nm"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 3000, "max_torque_nm": 100}}),
        &["actuator.speed_dps", "2700"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 10, "max_torque_nm": 0}}),
        &["actuator.max_torque_nm"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": "fast", "max_torque_nm": 10}}),
        &["`actuator.speed_dps`", "a finite number"],
    );
    // A slider takes a linear one.
    s.run(
        "entity.add",
        &json!({"name": "Slide", "at": [8, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 50},
            {"type": "joint", "kind": "prismatic", "axis": [0, 1, 0], "limits_m": [-0.5, 0.5],
             "actuator": {"speed_mps": 0.5, "max_force_n": 2000}}
        ]}),
    )
    .unwrap();
    let slide = joint(&mut s, "Slide");
    assert_eq!(
        slide["actuator"],
        json!({"speed_mps": 0.5, "max_force_n": 2000.0})
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Slide", "actuator": {"speed_dps": 10, "max_torque_nm": 10}}),
        &["`actuator.max_torque_nm`", "speed_mps, max_force_n"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Slide", "actuator": {"speed_mps": 60, "max_force_n": 10}}),
        &["actuator.speed_mps", "50"],
    );
    // Other kinds refuse the field, naming what they take.
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "kind": "fixed", "actuator": {"speed_dps": 10, "max_torque_nm": 10}}),
        &["`actuator`", "fixed"],
    );
}

#[test]
fn an_actuator_s_acceleration_is_data_with_it_and_is_checked_by_name() {
    let mut s = playing();
    // Left out, the actuator ramps to its speed in half a second, and the read-backs say
    // the acceleration that is used: 30 degrees a second over half a second.
    let read = s.run("joint.inspect", &json!({"entity": "Boom"})).unwrap();
    assert_eq!(read["actuator"]["speed_dps"], json!(30.0));
    assert_eq!(read["actuator"]["accel_dps2"], json!(60.0));
    // Given, it is data of the joint: written when it is set, and read back everywhere.
    s.run(
        "joint.set",
        &json!({"entity": "Boom", "actuator": {"speed_dps": 30, "max_torque_nm": 12_000, "accel_dps2": 20}}),
    )
    .unwrap();
    assert_eq!(
        joint(&mut s, "Boom")["actuator"],
        json!({"speed_dps": 30.0, "max_torque_nm": 12_000.0, "accel_dps2": 20.0})
    );
    let read = s.run("joint.inspect", &json!({"entity": "Boom"})).unwrap();
    assert_eq!(read["actuator"]["accel_dps2"], json!(20.0));
    let state = s.run("sim.state", &json!({})).unwrap();
    let boom = state["actuators"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["entity"] == json!(id(&mut s, "Boom")))
        .unwrap();
    assert_eq!(boom["accel_dps2"], json!(20.0));
    assert!(!boom.get("accel_mps2").is_some(), "{boom}");
    // A slider's is in metres per second squared: a metre a second over half a second.
    s.run(
        "entity.add",
        &json!({"name": "Slide", "at": [8, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 50},
            {"type": "joint", "kind": "prismatic", "axis": [0, 1, 0], "limits_m": [-0.5, 0.5],
             "actuator": {"speed_mps": 1, "max_force_n": 2000, "accel_mps2": 0.5}}
        ]}),
    )
    .unwrap();
    let read = s.run("joint.inspect", &json!({"entity": "Slide"})).unwrap();
    assert_eq!(read["actuator"]["accel_mps2"], json!(0.5));
    assert!(!read["actuator"].get("accel_dps2").is_some(), "{read}");
    s.run(
        "joint.set",
        &json!({"entity": "Slide", "actuator": {"speed_mps": 1, "max_force_n": 2000}}),
    )
    .unwrap();
    let read = s.run("joint.inspect", &json!({"entity": "Slide"})).unwrap();
    assert_eq!(read["actuator"]["accel_mps2"], json!(2.0));
    // Out of range, not a number, or the other kind's: refused, naming the field.
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 30, "max_torque_nm": 12_000, "accel_dps2": 0}}),
        &["actuator.accel_dps2", "above 0"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 30, "max_torque_nm": 12_000, "accel_dps2": 1.0e6}}),
        &["actuator.accel_dps2", "162000"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 30, "max_torque_nm": 12_000, "accel_dps2": "quick"}}),
        &["`actuator.accel_dps2`", "a finite number"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Boom", "actuator": {"speed_dps": 30, "max_torque_nm": 12_000, "accel_mps2": 1}}),
        &["`actuator.accel_mps2`", "the other kind's"],
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": "Slide", "actuator": {"speed_mps": 1, "max_force_n": 2000, "accel_mps2": 4000}}),
        &["actuator.accel_mps2", "at most 3000"],
    );
    assert_eq!(joint(&mut s, "Boom")["actuator"]["accel_dps2"], json!(20.0));
}

#[test]
fn sim_input_drives_the_actuators_of_a_body_and_the_answers_read_them_back() {
    let mut s = playing();
    let (slew, boom) = (id(&mut s, "Slew"), id(&mut s, "Boom"));
    // Before anything: the boom stands level, held by its actuator, going nowhere.
    let read = s.run("joint.inspect", &json!({"entity": "Boom"})).unwrap();
    assert_eq!(read["actuator"]["kind"], json!("revolute"));
    assert_eq!(read["actuator"]["entity"], json!(boom));
    assert_eq!(read["actuator"]["speed_dps"], json!(30.0));
    assert_eq!(read["actuator"]["max_torque_nm"], json!(12_000.0));
    assert!(
        read["actuator"]["position_deg"].as_f64().unwrap().abs() < 0.1,
        "{read}"
    );
    assert_eq!(read["actuator"]["target_deg"], json!(0.0));
    assert_eq!(read["actuator"]["stalled"], json!(false));
    assert!(
        read["actuator"]["torque_nm"].as_f64().unwrap() > 6000.0,
        "it carries the boom and the bucket: {read}"
    );
    // sim.state lists the actuators that hang from no vehicle.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["actuators"].as_array().unwrap().len(), 2, "{state}");
    assert_eq!(state["actuators"][0]["entity"], json!(boom));
    assert_eq!(state["actuators"][0]["kind"], json!("revolute"));
    // A target sends it there, at its speed: 40 degrees in about 1.3 s.
    let given = s
        .run(
            "sim.input",
            &json!({"entity": "Slew", "targets": {"Boom": 40}}),
        )
        .unwrap();
    assert_eq!(given["entity"], json!(slew));
    assert_eq!(given["targets"], json!({boom.to_string(): 40.0}));
    assert_eq!(given["axes"], json!({}));
    s.run("sim.step", &json!({"seconds": 2.5})).unwrap();
    let read = s.run("joint.inspect", &json!({"entity": "Boom"})).unwrap();
    let position = read["actuator"]["position_deg"].as_f64().unwrap();
    assert!((position - 40.0).abs() < 0.2, "{read}");
    assert_eq!(read["actuator"]["target_deg"], json!(40.0));
    assert_eq!(read["actuator"]["stalled"], json!(false));
    // An axis, by name, moves the target; the answer says what was given.
    let given = s
        .run(
            "sim.input",
            &json!({"entity": "Slew", "axes": {"Boom": -1, "Bucket": 0.5}}),
        )
        .unwrap();
    assert_eq!(
        given["axes"],
        json!({boom.to_string(): -1.0, id(&mut s, "Bucket").to_string(): 0.5})
    );
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    let mut read = |name: &str, key: &str| -> f64 {
        state["actuators"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["entity"] == json!(id(&mut s, name)))
            .map(|a| a[key].as_f64().unwrap())
            .unwrap()
    };
    assert!((read("Boom", "target_deg") - 25.0).abs() < 1e-9, "{state}");
    assert_eq!(read("Boom", "axis"), -1.0);
    assert!(
        (read("Bucket", "target_deg") - 15.0).abs() < 1e-9,
        "{state}"
    );
    // Let go: the targets stay, the axes are off.
    s.run("sim.input", &json!({"entity": "Slew", "axes": {}}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        state["actuators"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["axis"] == json!(0.0))
    );
}

#[test]
fn a_slider_s_actuator_is_driven_in_metres_and_read_back_in_metres() {
    let mut s = playing();
    s.run(
        "entity.add",
        &json!({"name": "Lift", "at": [8, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]},
            {"type": "body", "mass_kg": 100}
        ]}),
    )
    .unwrap();
    s.run(
        "joint.add",
        &json!({"entity": "Lift", "kind": "prismatic", "axis": [0, 1, 0], "limits_m": [-0.5, 0.5],
             "actuator": {"speed_mps": 0.5, "max_force_n": 2000}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // 100 kg under 2000 N: the slider holds where it was made.
    let read = s.run("joint.inspect", &json!({"entity": "Lift"})).unwrap();
    assert_eq!(read["actuator"]["kind"], json!("prismatic"));
    assert_eq!(read["actuator"]["speed_mps"], json!(0.5));
    assert_eq!(read["actuator"]["max_force_n"], json!(2000.0));
    assert!(
        read["actuator"]["position_m"].as_f64().unwrap().abs() < 0.01,
        "{read}"
    );
    assert!(
        (read["actuator"]["force_n"].as_f64().unwrap() - 981.0).abs() < 100.0,
        "it carries the weight: {read}"
    );
    s.run(
        "sim.input",
        &json!({"entity": "Lift", "targets": {"Lift": 0.3}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 2.0})).unwrap();
    let read = s.run("joint.inspect", &json!({"entity": "Lift"})).unwrap();
    assert!(
        (read["actuator"]["position_m"].as_f64().unwrap() - 0.3).abs() < 0.01,
        "{read}"
    );
    assert_eq!(read["actuator"]["target_m"], json!(0.3));
    assert!(!read["actuator"].get("position_deg").is_some(), "{read}");
}

#[test]
fn an_actuator_input_is_refused_by_name_and_changes_nothing() {
    let mut s = playing();
    let boom = id(&mut s, "Boom");
    // Out of range, not a number, not an object.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Boom": 1.5}}),
        &["`axes.", "a number from -1 to 1"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Boom": "up"}}),
        &["`axes.Boom`", "must be a number"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": [1]}),
        &["`axes` must be object"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "targets": {"Boom": 70}}),
        &["`targets.", "-80 to 60"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "targets": {"Boom": -80.5}}),
        &["`targets.", "-80 to 60"],
    );
    // An entity that is no actuator of this body.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Slew": 1}}),
        &["`axes.", "no `actuator`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Driver": 1}}),
        &["`axes.", "no `actuator`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Nobody": 1}}),
        &["`axes.Nobody`"],
    );
    // The bucket hangs from the slew, not from the boom.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Boom", "axes": {"Bucket": 1}}),
        &["`axes.", "hangs from entity", "not from entity"],
    );
    // A body that is no body of the actuators'.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "axes": {"Boom": 1}}),
        &["`axes.", "hangs from entity"],
    );
    // A character's or a vehicle's field beside them; neither given.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": {"Boom": 1}, "forward": 1}),
        &["`forward` is a character's or a vehicle's input"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "axes": {"Boom": 1}, "throttle": 1}),
        &["`throttle` is a character's or a vehicle's input"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Slew", "axes": null, "targets": null}),
        &["give `axes`, `targets` or both"],
    );
    // Nothing is stored: the axes are off and the targets where they were.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        state["actuators"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["axis"] == json!(0.0))
    );
    // Before a simulation runs there is nothing to drive.
    let mut idle = world();
    let error = idle
        .run("sim.input", &json!({"entity": "Slew", "axes": {"Boom": 1}}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("no simulation is running"), "{error}");
    let _ = boom;
}

#[test]
fn a_seat_s_controls_drive_an_actuator_through_its_occupant_s_actions() {
    // A car with a driver's seat whose controls map the action `boom_up` to the boom, which
    // hangs from the car.
    let mut s = Session::new(World::new("actuators-car", 7));
    let setup = [
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
        ),
        (
            "entity.add",
            json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
                {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                {"type": "body"},
                {"type": "vehicle", "wheels": [
                    {"position": [-0.8, 0.0, -1.3], "steer": true},
                    {"position": [0.8, 0.0, -1.3], "steer": true},
                    {"position": [-0.8, 0.0, 1.3], "drive": true},
                    {"position": [0.8, 0.0, 1.3], "drive": true}
                ], "seats": [
                    {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]}
                ], "engine_force_n": 4000}
            ]}),
        ),
        (
            "entity.add",
            json!({"name": "Boom", "at": [1.5, 20], "offset_m": 1.3, "components": [
                {"type": "shape", "kind": "box", "size": [3, 0.3, 0.3]},
                {"type": "body", "mass_kg": 100}
            ]}),
        ),
        (
            "joint.add",
            json!({"entity": "Boom", "kind": "revolute", "other": "Car",
             "anchor": [-1.5, 0.15, 0], "other_anchor": [0, 0.8, 0], "axis": [0, 0, 1],
             "limits_deg": [-10, 60], "actuator": {"speed_dps": 30, "max_torque_nm": 2500}}),
        ),
        (
            "entity.add",
            json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
        ),
    ];
    for (command, params) in &setup {
        s.run(command, params).unwrap();
    }
    // The seat's controls: refused for an entity that is no actuator of the car, and for an
    // axis that is no action's name.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [
            {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
             "controls": [{"actuator": "Driver", "axis": "boom_up"}]}
        ]}),
        &["controls[0].actuator", "no `actuator`"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [
            {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
             "controls": [{"actuator": "Boom", "axis": "Boom Up"}]}
        ]}),
        &["controls[0].axis", "Boom Up"],
    );
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "seats": [
            {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5],
             "controls": [{"actuator": "Boom", "axis": "boom_up"}]}
        ]}),
    )
    .unwrap();
    // The document shows the controls, by id.
    let shown = s.run("entity.get", &json!({"id": "Car"})).unwrap();
    let seats = shown["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap()["seats"]
        .clone();
    assert_eq!(seats[0]["controls"][0]["axis"], json!("boom_up"));
    assert_eq!(
        seats[0]["controls"][0]["actuator"],
        json!(id(&mut s, "Boom"))
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // vehicle.inspect: the actuator below the car, and what the car hangs together with.
    let inspect = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert_eq!(
        inspect["actuators"].as_array().unwrap().len(),
        1,
        "{inspect}"
    );
    assert_eq!(inspect["actuators"][0]["entity"], json!(id(&mut s, "Boom")));
    assert_eq!(inspect["seats"][0]["controls"][0]["axis"], json!("boom_up"));
    let assembly = &inspect["assembly"];
    let car = id(&mut s, "Car");
    let boom = id(&mut s, "Boom");
    assert_eq!(assembly["parts"], json!([car, boom]));
    // The car (its default mass) and the boom's 100 kg.
    let mass_kg = assembly["mass_kg"].as_f64().unwrap();
    assert!(mass_kg > 1000.0 && mass_kg < 5000.0, "{assembly}");
    assert_eq!(assembly["carried"], json!([]));
    // The boom (a twenty-second of the mass) pulls the centre towards +x.
    assert!(
        assembly["centre_of_mass"][0].as_f64().unwrap() > 0.05,
        "{assembly}"
    );
    // body.assembly of a part of it, and of something that is no body.
    let part = s.run("body.assembly", &json!({"entity": "Boom"})).unwrap();
    assert_eq!(part["assembly"]["parts"], json!([boom]));
    let error = s
        .run("body.assembly", &json!({"entity": "Driver"}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("no body for entity"), "{error}");
    // sim.state shows the same in the vehicle's entry, and lists no loose actuators.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["vehicles"][0]["actuators"], inspect["actuators"]);
    assert!(state.get("actuators").is_none(), "{state}");
    // The driver sits down and holds the action for half a second: the boom's target rises to
    // 15 degrees, without any axes of the car; let go, and the boom comes to rest there.
    s.run(
        "vehicle.enter",
        &json!({"entity": "Driver", "vehicle": "Car"}),
    )
    .unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Driver", "actions": {"boom_up": 1}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let inspect = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!((inspect["actuators"][0]["target_deg"].as_f64().unwrap() - 15.0).abs() < 1e-9);
    assert_eq!(inspect["actuators"][0]["axis"], json!(0.0));
    s.run(
        "sim.input",
        &json!({"entity": "Driver", "actions": {"boom_up": 0}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 90})).unwrap();
    let inspect = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!((inspect["actuators"][0]["position_deg"].as_f64().unwrap() - 15.0).abs() < 0.5);
    // The same actions on foot move nothing.
    s.run("vehicle.exit", &json!({"entity": "Driver"})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Driver", "actions": {"boom_up": 1}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let inspect = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!((inspect["actuators"][0]["target_deg"].as_f64().unwrap() - 15.0).abs() < 1e-9);
}

#[test]
fn in_a_session_of_peers_axes_and_targets_are_refused() {
    let mut s = world();
    s.run("sim.start", &json!({})).unwrap();
    s.open_rollback(
        gamecraft_engine::rollback::RollbackSettings::default(),
        None,
    )
    .unwrap();
    let error = s
        .run("sim.input", &json!({"entity": "Slew", "axes": {"Boom": 1}}))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("`axes` and `targets`") && error.contains("session of peers"),
        "{error}"
    );
    let error = s
        .run(
            "sim.input",
            &json!({"entity": "Slew", "targets": {"Boom": 10}}),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("`axes` and `targets`"), "{error}");
}
