//! `vehicle.right` (`docs/design/vehicle-dynamics.md`, *Righting*): a vehicle that lies over
//! is set back on its wheels with the arm a joint hangs on it, on level ground, on a slope
//! and beside what stands in its way; a rule may do it, a run replays with it, and what it
//! cannot do is refused by name.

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
use gamecraft_math::{DVec3, Orientation, Portable};
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A machine at the middle of a square of ground that falls `slope_deg` towards the south: a
/// chassis on four wheels with a parking brake and, on a pin at its front, an arm that an
/// actuator drives.
fn world(slope_deg: f64) -> Session {
    let mut s = Session::new(World::new("righting", 7));
    let rise = 64.0 * slope_deg.to_radians().ptan();
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "grid", "size_m": 128, "cell_m": 2, "cols": 2, "rows": 2,
               "heights": [rise, rise, -rise, -rise]}),
    );
    let wheel = |x: f64, z: f64| json!({"position": [x, 0.1, z], "drive": true, "steer": z < 0.0});
    run(
        &mut s,
        "entity.add",
        json!({"name": "Machine", "at": [0, 0], "offset_m": 0.7, "components": [
            {"type": "shape", "kind": "box", "size": [2.0, 0.8, 4.0]},
            {"type": "body", "mass_kg": 4000},
            {"type": "vehicle", "brakes": {}, "engine_force_n": 4000, "wheels":
             [wheel(-0.9, -1.4), wheel(0.9, -1.4), wheel(-0.9, 1.4), wheel(0.9, 1.4)]}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Arm", "at": [0, -3.8], "offset_m": 1.4, "components": [
            {"type": "shape", "kind": "box", "size": [0.3, 0.3, 3.0]},
            {"type": "body", "mass_kg": 300}
        ]}),
    );
    run(
        &mut s,
        "joint.add",
        json!({"entity": "Arm", "kind": "revolute", "other": "Machine",
               "anchor": [0, 0.15, 1.4], "other_anchor": [0, 0.85, -2.4], "axis": [1, 0, 0],
               "limits_deg": [-60, 60],
               "actuator": {"speed_dps": 30, "max_torque_nm": 60000}}),
    );
    s
}

/// Lays the machine and its arm over by `roll_deg`, moves the arm off where its joint was
/// made and lets them come to rest there.
fn laid_over(s: &mut Session, roll_deg: f64) {
    run(s, "sim.start", json!({}));
    let of = |s: &mut Session, name: &str| {
        let at = run(s, "entity.get", json!({"id": name}))["position"].clone();
        DVec3::from_array([0, 1, 2].map(|axis: usize| at[axis].as_f64().unwrap()))
    };
    let machine = of(s, "Machine");
    let arm = of(s, "Arm") - machine;
    let turned = Orientation {
        roll_deg,
        ..Orientation::yaw(0.0)
    }
    .quaternion();
    let over = machine + DVec3::Y * 1.2;
    for (name, at) in [("Machine", over), ("Arm", over + turned * arm)] {
        run(
            s,
            "body.teleport",
            json!({"entity": name, "position": at.to_array(), "roll_deg": roll_deg,
                   "still": true}),
        );
    }
    run(s, "sim.step", json!({"ticks": 120}));
    let id = run(s, "entity.get", json!({"id": "Arm"}))["id"].to_string();
    run(
        s,
        "sim.input",
        json!({"entity": "Machine", "targets": {id: 40.0}}),
    );
    run(s, "sim.step", json!({"ticks": 300}));
}

/// How far the entity leans from upright, degrees.
fn lean(s: &mut Session, name: &str) -> f64 {
    let e = run(s, "entity.get", json!({"id": name}));
    let of = |field: &str| e[field].as_f64().unwrap_or(0.0).to_radians();
    (of("pitch_deg").pcos() * of("roll_deg").pcos())
        .clamp(-1.0, 1.0)
        .pacos()
        .to_degrees()
}

/// The machine stands: every wheel on the ground, nothing else of it, the arm on its pin
/// where its joint was made, parked and at rest.
fn assert_stands(s: &mut Session) {
    let machine = run(s, "vehicle.inspect", json!({"entity": "Machine"}));
    for wheel in machine["wheels"].as_array().unwrap() {
        assert_eq!(wheel["contact"], true, "{machine}");
    }
    assert_eq!(machine["parking_brake"], true, "{machine}");
    assert!(machine["speed_mps"].as_f64().unwrap() < 0.02, "{machine}");
    for name in ["Machine", "Arm"] {
        let touches = run(s, "query.contacts", json!({"entity": name}));
        assert_eq!(touches["contacts"], json!([]), "{name}: {touches}");
    }
    let pin = run(s, "joint.inspect", json!({"entity": "Arm"}));
    assert!(pin["length_m"].as_f64().unwrap() < 0.01, "{pin}");
    assert!(pin["angle_deg"].as_f64().unwrap().abs() < 1.0, "{pin}");
}

#[test]
fn a_machine_on_its_side_or_its_back_is_righted_with_its_arm() {
    for roll in [90.0, -90.0, 180.0] {
        let mut s = world(0.0);
        laid_over(&mut s, roll);
        let before = lean(&mut s, "Machine");
        assert!(before > 45.0, "it lies over: {before}");
        let answer = run(&mut s, "vehicle.right", json!({"entity": "Machine"}));
        assert!((answer["leaned_deg"].as_f64().unwrap() - before).abs() < 0.1);
        assert_eq!(answer["moved_m"], json!(0.0), "{answer}");
        assert_eq!(answer["parts"].as_array().unwrap().len(), 2, "{answer}");
        run(&mut s, "sim.step", json!({"ticks": 180}));
        assert!(lean(&mut s, "Machine") < 1.0);
        assert_stands(&mut s);
    }
}

#[test]
fn it_stands_along_a_slope_and_faces_the_way_it_is_told() {
    let mut s = world(12.0);
    laid_over(&mut s, 90.0);
    let answer = run(
        &mut s,
        "vehicle.right",
        json!({"entity": "Machine", "yaw_deg": 180.0}),
    );
    // Facing south, down the slope: its nose is the low end.
    assert!((answer["yaw_deg"].as_f64().unwrap().abs() - 180.0).abs() < 0.01);
    assert!((answer["pitch_deg"].as_f64().unwrap() + 12.0).abs() < 0.1);
    run(&mut s, "sim.step", json!({"ticks": 180}));
    let leans = lean(&mut s, "Machine");
    // Its arm hangs over the nose, so the front springs give a degree more than the slope.
    assert!((leans - 12.0).abs() < 2.0, "{leans}");
    assert_stands(&mut s);
    // On a slope it could go over on there is no place for it, and nothing moves.
    let mut s = world(25.0);
    laid_over(&mut s, 90.0);
    let hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
    refuse(
        &mut s,
        "vehicle.right",
        json!({"entity": "Machine"}),
        &["no free ground of at most 20 degrees"],
    );
    assert_eq!(run(&mut s, "sim.state", json!({}))["hash"], hash);
}

#[test]
fn it_is_set_beside_what_stands_in_its_way() {
    let mut s = world(0.0);
    laid_over(&mut s, 90.0);
    // A post against the roof of the machine on its side: standing, it is wider than it is
    // high, and the post is in its way.
    let lies = run(&mut s, "entity.get", json!({"id": "Machine"}));
    let angle = |field: &str| lies[field].as_f64().unwrap_or(0.0);
    let roof = Orientation {
        yaw_deg: angle("rotation_y_deg"),
        pitch_deg: angle("pitch_deg"),
        roll_deg: angle("roll_deg"),
    }
    .quaternion()
        * DVec3::Y;
    let at = |axis: usize| lies["position"][axis].as_f64().unwrap();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Post", "components": [
            {"type": "shape", "kind": "box", "size": [0.2, 3.0, 0.2]}],
            "position": [at(0) + 1.05 * roof.x, 0.0, at(2) + 1.05 * roof.z]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let answer = run(&mut s, "vehicle.right", json!({"entity": "Machine"}));
    let moved = answer["moved_m"].as_f64().unwrap();
    assert!((1.5..=6.0).contains(&moved), "{answer}");
    run(&mut s, "sim.step", json!({"ticks": 180}));
    assert!(lean(&mut s, "Machine") < 1.0);
    assert_stands(&mut s);
}

#[test]
fn a_rule_rights_a_machine_that_leans_and_the_run_replays() {
    let mut s = world(0.0);
    run(
        &mut s,
        "script.add",
        json!({"id": "right", "when": {"event": "timer", "timer": "crane"}, "source":
            "if tilt(\"Machine\") > 45.0 { emit(\"vehicle.right\", #{entity: \"Machine\"}); }"}),
    );
    run(&mut s, "timer.add", json!({"id": "crane", "duration_s": 1}));
    laid_over(&mut s, 90.0);
    run(&mut s, "timer.start", json!({"id": "crane"}));
    run(&mut s, "sim.step", json!({"ticks": 240}));
    assert!(lean(&mut s, "Machine") < 1.0);
    assert_stands(&mut s);
    run(
        &mut s,
        "vehicle.right",
        json!({"entity": "Machine", "yaw_deg": 40.0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let journal = s.journal().expect("a journal while playing");
    let rights = journal
        .entries
        .iter()
        .filter(|e| e.command == "vehicle.right");
    assert_eq!(rights.count(), 1, "the rule's own is not recorded");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

#[test]
fn what_it_cannot_right_is_refused_by_name() {
    let mut s = world(0.0);
    refuse(
        &mut s,
        "vehicle.right",
        json!({"entity": "Machine"}),
        &["sim.start"],
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 2}));
    refuse(&mut s, "vehicle.right", json!({}), &["entity"]);
    refuse(
        &mut s,
        "vehicle.right",
        json!({"entity": "Arm"}),
        &["vehicle"],
    );
    refuse(
        &mut s,
        "vehicle.right",
        json!({"entity": "Machine", "yaw_deg": "north"}),
        &["yaw_deg"],
    );
}
