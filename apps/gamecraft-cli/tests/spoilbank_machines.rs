//! Spoilbank's machines on the ground of their site, through the built binary: a second after
//! the start every machine stands on its wheels with every part on its pin, and one that lies
//! over is set up again by the crane the player calls.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use gamecraft_math::Portable;
use serde_json::{Value, json};
use std::path::Path;

/// Every machine with the parts its joints hang on it.
const MACHINES: [(&str, &[&str]); 4] = [
    (
        "Excavator",
        &[
            "Excavator house",
            "Excavator boom",
            "Excavator stick",
            "Excavator bucket",
        ],
    ),
    ("Dumper", &["Dumper body"]),
    ("Dumper HD", &["Dumper HD body"]),
    ("Dozer", &["Dozer blade"]),
];

/// The committed world with its pack, played for `ticks`.
fn started(ticks: u64) -> Server {
    let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spoilbank");
    let mut s = Server::start(
        "serve",
        &[
            "--file",
            game.join("world.gamecraft").to_str().unwrap(),
            "--pack",
            game.to_str().unwrap(),
        ],
        &game,
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": ticks}));
    s
}

/// `machine` stands: every wheel on the ground, nothing else of it touching anything, every
/// part within a centimetre of its pin.
fn assert_stands(s: &mut Server, machine: &str, parts: &[&str]) {
    let vehicle = s.ok("vehicle.inspect", json!({"entity": machine}));
    for wheel in vehicle["wheels"].as_array().unwrap() {
        assert_eq!(wheel["contact"], json!(true), "{machine}: {wheel}");
    }
    for name in std::iter::once(&machine).chain(parts) {
        let touches = s.ok("query.contacts", json!({"entity": name}));
        assert_eq!(touches["contacts"], json!([]), "{name}");
    }
    for part in parts {
        let pin = s.ok("joint.inspect", json!({"entity": part}));
        // A slider's length is its offset too: what it is off its rail is not told apart.
        if pin["kind"] == json!("revolute") {
            let off = pin["length_m"].as_f64().unwrap();
            assert!(off < 0.01, "{part} is {off} m off its pin");
        }
    }
}

/// How far an entity leans from upright, degrees.
fn lean(s: &mut Server, name: &str) -> f64 {
    let e = s.ok("entity.get", json!({"id": name}));
    let of = |field: &str| e[field].as_f64().unwrap_or(0.0).to_radians();
    (of("pitch_deg").pcos() * of("roll_deg").pcos())
        .clamp(-1.0, 1.0)
        .pacos()
        .to_degrees()
}

fn var(s: &mut Server, name: &str) -> Value {
    s.ok("world.inspect", json!({"entities": false}))["vars"][name].clone()
}

#[test]
fn spoilbank_every_machine_stands_on_its_wheels_a_second_after_the_start() {
    let mut s = started(60);
    for (machine, parts) in MACHINES {
        assert_stands(&mut s, machine, parts);
        assert!(lean(&mut s, machine) < 2.0, "{machine} leans");
    }
    assert!(s.finish(), "serve did not end well");
}

/// The dumper lies on its back: beside it the HUD offers the crane, the key calls it, six
/// seconds later the dumper stands, empty, and the crane has taken what there was in cash; the
/// offer is gone. The key does nothing by a machine that stands.
#[test]
fn spoilbank_the_crane_sets_a_machine_up_that_lies_over() {
    let mut s = started(6);
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("var.set", json!({"name": "cash", "value": 100}));
    s.ok("sim.step", json!({"ticks": 6}));
    let crane = |s: &mut Server| {
        for on in [1, 0] {
            s.ok(
                "sim.input",
                json!({"entity": "Player", "actions": {"crane": on}}),
            );
            s.ok("sim.step", json!({"ticks": 6}));
        }
    };
    crane(&mut s);
    assert_eq!(var(&mut s, "crane"), json!(0.0), "nothing lies over");
    // On its back on the level ground of the yard, its body under it as it hangs from it.
    let (x, z) = (52.0, 48.0);
    let read = |s: &mut Server, name: &str| {
        let e = s.ok("entity.get", json!({"id": name}));
        let at = |axis: usize| e["position"][axis].as_f64().unwrap();
        ([at(0), at(1), at(2)], e["rotation_y_deg"].as_f64().unwrap())
    };
    let (chassis, yaw) = read(&mut s, "Dumper");
    let (body, _) = read(&mut s, "Dumper body");
    let back = {
        let (sin, cos) = (yaw.to_radians().psin(), yaw.to_radians().pcos());
        (body[0] - chassis[0]) * sin + (body[2] - chassis[2]) * cos
    };
    let up = body[1] - chassis[1];
    for (name, at) in [
        ("Dumper", [x, 4.0, z]),
        ("Dumper body", [x, 4.0 - up, z + back]),
    ] {
        s.ok(
            "body.teleport",
            json!({"entity": name, "position": at, "yaw_deg": 0.0, "roll_deg": 180.0,
                   "still": true}),
        );
    }
    s.ok("vehicle.exit", json!({"entity": "Player"}));
    s.ok("sim.step", json!({"ticks": 300}));
    let leans = lean(&mut s, "Dumper");
    assert!(leans > 45.0, "the dumper lies over: {leans}");
    // Beside where it came to lie, clear of its wheels: righted against a person, its wheel
    // would not stand still on the ground (2026-12-25).
    let ([lies_x, _, lies_z], _) = read(&mut s, "Dumper");
    let beside = json!([lies_x + 5.0, 0.0, lies_z]);
    s.ok("entity.set", json!({"id": "Player", "position": beside}));
    s.ok("sim.step", json!({"ticks": 12}));
    assert_eq!(var(&mut s, "over"), json!("Dumper"));
    assert_eq!(var(&mut s, "hint"), json!(6.0), "the HUD offers the crane");
    crane(&mut s);
    assert_eq!(var(&mut s, "hint"), json!(7.0), "the crane is on its way");
    // What its body holds as the crane comes is not lifted with it.
    s.ok("sim.step", json!({"ticks": 330}));
    let gravel = json!({"type": "load", "volume_m3": 6.0, "soil": "stockpile"});
    s.ok(
        "entity.set_component",
        json!({"id": "Dumper body", "component": gravel}),
    );
    s.ok("sim.step", json!({"ticks": 210}));
    let body = s.ok("entity.get", json!({"id": "Dumper body"}));
    let holds = body["components"].as_array().unwrap();
    assert!(holds.iter().all(|c| c["type"] != "load"), "{body}");
    let state = s.ok("sim.state", json!({"hash": false}));
    assert!(
        state["trigger_errors"]
            .as_array()
            .is_none_or(|errors| errors.is_empty()),
        "{state}"
    );
    assert_eq!(var(&mut s, "cash"), json!(0.0), "it took what there was");
    assert_eq!(var(&mut s, "over"), json!(""));
    assert_stands(&mut s, "Dumper", &["Dumper body"]);
    assert!(lean(&mut s, "Dumper") < 5.0);
    assert!(s.finish(), "serve did not end well");
}
