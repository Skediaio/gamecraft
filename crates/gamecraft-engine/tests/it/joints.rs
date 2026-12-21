//! The joint commands (`docs/design/physics.md`, *Joints*): `joint.add`, `joint.set` and
//! `joint.remove` edit the document (one undo step each) and the running world; `joint.inspect`
//! reads what a joint measures and carries while playing; `component.list` documents the
//! component; hostile values are refused, naming the field and the nearest valid value; and a
//! joint to an entity that goes is taken along.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, undo_depth};
use gamecraft_engine::{Session, example_world};
use gamecraft_sim::GRAVITY_MPS2;
use gamecraft_world::{Body, Component, EntityId};
use serde_json::{Value, json};

/// The example world's crate.
const CRATE: &str = "Crate";

/// The example world with a body of 20 kg on its crate, hanging 4 m above the valley's
/// ground: the document before a session starts.
fn world_with_body() -> gamecraft_world::World {
    let mut world = example_world();
    let ground = world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(-6.0, 4.0)
        .unwrap();
    let crate_entity = world.entity_mut(EntityId(1)).unwrap();
    crate_entity.position = [-6.0, ground + 4.0, 4.0];
    crate_entity.set_component(Component::Body(Body::of_mass(20.0)));
    world.validate().unwrap();
    world
}

/// A session of that world, playing.
fn playing_with_body() -> Session {
    let mut s = Session::new(world_with_body());
    s.run("sim.start", &json!({})).unwrap();
    s
}

/// Whether two JSON values are the same, a number being a number whether written `0` or
/// `0.0` (the answers write decimals, the test writes literals).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// The crate's joint as `entity.get` shows it, `None` without one.
fn crate_joint(s: &mut Session) -> Option<Value> {
    let components = s.run("entity.get", &json!({"id": CRATE})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    components
        .into_iter()
        .find(|c| c["type"] == "joint")
        .map(|mut joint| {
            joint.as_object_mut().unwrap().remove("type");
            joint
        })
}

#[test]
fn joint_add_set_and_remove_are_edits_of_the_document() {
    let mut s = Session::new(world_with_body());
    assert!(crate_joint(&mut s).is_none());
    let answer = s
        .run(
            "joint.add",
            &json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [0, 90], "motor": {"target_dps": 45, "max_torque_nm": 30}}),
        )
        .unwrap();
    assert_eq!(answer["entity"], 1);
    assert!(
        same(
            &answer["joint"],
            &json!({
                "kind": "revolute",
                "other": Value::Null,
                "anchor": [0, 0, 0],
                "other_anchor": Value::Null,
                "axis": [0, 1, 0],
                "limits_deg": [0, 90],
                "limits_m": Value::Null,
                "motor": {"target_dps": 45, "max_torque_nm": 30},
                "actuator": Value::Null,
                "cone_deg": Value::Null,
                "min_m": Value::Null,
                "max_m": Value::Null,
            })
        ),
        "{}",
        answer["joint"]
    );
    assert!(
        same(
            &crate_joint(&mut s).unwrap(),
            &json!({"kind": "revolute", "other": null, "other_anchor": null, "axis": [0, 1, 0], "limits_deg": [0, 90], "motor": {"target_dps": 45, "max_torque_nm": 30}})
        ),
        "{}",
        crate_joint(&mut s).unwrap()
    );
    // One undo step, and the same again by way of the component itself.
    assert_eq!(undo_depth(&s), 1);
    s.undo().unwrap();
    assert!(crate_joint(&mut s).is_none());
    s.redo().unwrap();
    assert!(crate_joint(&mut s).is_some());
    // Set: a field left out keeps its value, `null` takes one off, the kind may change.
    let answer = s
        .run(
            "joint.set",
            &json!({"entity": CRATE, "limits_deg": null, "anchor": [-0.5, 0, 0]}),
        )
        .unwrap();
    assert!(
        same(
            &answer["joint"],
            &json!({"kind": "revolute", "other": null, "anchor": [-0.5, 0, 0], "other_anchor": null, "axis": [0, 1, 0], "limits_deg": null, "limits_m": null, "motor": {"target_dps": 45, "max_torque_nm": 30}, "actuator": null, "cone_deg": null, "min_m": null, "max_m": null})
        ),
        "{}",
        answer["joint"]
    );
    let answer = s
        .run(
            "joint.set",
            &json!({"entity": CRATE, "kind": "distance", "max_m": 3}),
        )
        .unwrap();
    assert!(
        same(
            &answer["joint"],
            &json!({"kind": "distance", "other": null, "anchor": [-0.5, 0, 0], "other_anchor": null, "axis": null, "limits_deg": null, "limits_m": null, "motor": null, "actuator": null, "cone_deg": null, "min_m": null, "max_m": 3})
        ),
        "{}",
        answer["joint"]
    );
    let answer = s
        .run("joint.set", &json!({"entity": CRATE, "kind": "fixed"}))
        .unwrap();
    assert!(
        same(
            &answer["joint"],
            &json!({"kind": "fixed", "other": null, "anchor": [-0.5, 0, 0], "other_anchor": null, "axis": null, "limits_deg": null, "limits_m": null, "motor": null, "actuator": null, "cone_deg": null, "min_m": null, "max_m": null})
        ),
        "{}",
        answer["joint"]
    );
    assert_eq!(undo_depth(&s), 4);
    // Remove: off, and false the second time.
    let answer = s.run("joint.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer, json!({"entity": 1, "removed": true}));
    assert!(crate_joint(&mut s).is_none());
    let answer = s.run("joint.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer["removed"], false);
    s.undo().unwrap();
    assert!(crate_joint(&mut s).is_some());
}

#[test]
fn the_catalog_documents_the_joint() {
    let mut s = example();
    let list = s.run("component.list", &json!({})).unwrap();
    let kinds: Vec<&str> = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["type"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"joint"), "{kinds:?}");
    let joint = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["type"] == "joint")
        .unwrap();
    let fields: Vec<&str> = joint["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        vec![
            "kind",
            "other",
            "anchor",
            "other_anchor",
            "axis",
            "limits_deg",
            "motor",
            "actuator"
        ]
    );
    assert!(joint["summary"].as_str().unwrap().contains("joint.inspect"));
}

#[test]
fn a_joint_is_refused_by_name_with_the_nearest_valid_value() {
    let mut s = Session::new(world_with_body());
    // No body: the entity's own check.
    let mut bare = example();
    refuse(
        &mut bare,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed"}),
        &["components.joint", "`body`"],
    );
    // The kind.
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "hinge"}),
        &["`kind` must be one of", "\"revolute\""],
    );
    refuse(&mut s, "joint.add", json!({"entity": CRATE}), &["kind"]);
    // A hinge needs an axis, a unit vector.
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute"}),
        &["axis"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 2, 0]}),
        &["joint.axis", "[0, 1, 0]"],
    );
    // Limits: in range, the second above the first.
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [90, 0]}),
        &["joint.limits_deg[1]"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [0, 720]}),
        &["joint.limits_deg[1]", "360"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "motor": {"target_dps": 45}}),
        &["max_torque_nm"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "motor": {"target_dps": 3000, "max_torque_nm": 30}}),
        &["joint.motor.target_dps"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "spherical", "cone_deg": 200}),
        &["joint.cone_deg"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "distance"}),
        &["max_m"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "distance", "min_m": 5, "max_m": 3}),
        &["joint.min_m"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed", "axis": [0, 1, 0]}),
        &["axis", "not for a fixed joint"],
    );
    // The other side: in the world, with a body, not itself.
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed", "other": 99}),
        &["`other`", "99"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed", "other": "Nobody"}),
        &["`other`", "Nobody"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed", "other": "Oak"}),
        &["joint.other", "no `body` component"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "fixed", "other": CRATE}),
        &["joint.other", "itself"],
    );
    // Set and remove need a joint; inspect a simulation.
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "kind": "fixed"}),
        &["no joint", "joint.add"],
    );
    refuse(
        &mut s,
        "joint.inspect",
        json!({"entity": CRATE}),
        &["no simulation is running"],
    );
    s.run(
        "joint.add",
        &json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "kind": "revolute", "limits_m": [0, 1]}),
        &["limits_m", "not for a revolute joint"],
    );
    assert!(
        crate_joint(&mut s).is_some(),
        "nothing of the above changed it"
    );
}

#[test]
fn a_door_swings_open_while_playing_and_joint_inspect_reads_it() {
    let mut s = playing_with_body();
    // The crate hangs on a hinge at its left bottom edge, 4 m above the ground: it stays.
    let answer = s
        .run(
            "joint.add",
            &json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0], "limits_deg": [0, 90], "anchor": [-0.5, 0, 0]}),
        )
        .unwrap();
    assert_eq!(answer["joint"]["kind"], "revolute");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["problems"].as_array().unwrap().is_empty(), "{state}");
    let before = s.run("joint.inspect", &json!({"entity": CRATE})).unwrap();
    assert_eq!(before["kind"], "revolute");
    assert_eq!(before["angle_deg"], 0.0);
    assert_eq!(before["force_n"], 0.0, "nothing carried before a step");
    // Pushed at its free edge towards -z: it swings open and stops at 90 degrees.
    let at = [-5.0, ground_plus(s.current_world(), 4.0), 4.0];
    s.run(
        "body.impulse",
        &json!({"entity": CRATE, "impulse_ns": [0, 0, -60], "at": at}),
    )
    .unwrap();
    let mut widest = 0.0f64;
    for _ in 0..12 {
        s.run("sim.step", &json!({"ticks": 5})).unwrap();
        let now = s.run("joint.inspect", &json!({"entity": CRATE})).unwrap();
        widest = widest.max(now["angle_deg"].as_f64().unwrap());
    }
    let now = s.run("joint.inspect", &json!({"entity": CRATE})).unwrap();
    assert!(now["angle_deg"].as_f64().unwrap() > 85.0, "open: {now}");
    assert!(widest <= 91.5, "never far past its limit: {widest}");
    assert_eq!(now["kind"], "revolute");
    assert_eq!(now["other"], Value::Null);
    // The hinge carries the crate's weight.
    let force = now["force_n"].as_f64().unwrap();
    assert!((force - 20.0 * GRAVITY_MPS2).abs() < 3.0, "{now}");
    assert!(now["torque_nm"].as_f64().unwrap() < 5.0, "{now}");
    // The journal has the world command.
    let journal = s.run("journal.get", &json!({})).unwrap();
    assert!(
        journal["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["command"] == "joint.add")
    );
    // Limits widened: the joint goes on counting from where it was hinged, and the crate,
    // started again at rest by the change, keeps its angle.
    s.run(
        "joint.set",
        &json!({"entity": CRATE, "limits_deg": [0, 120]}),
    )
    .unwrap();
    let kept = s.run("joint.inspect", &json!({"entity": CRATE})).unwrap();
    assert!(
        (kept["angle_deg"].as_f64().unwrap() - now["angle_deg"].as_f64().unwrap()).abs() < 1.0,
        "{kept} against {now}"
    );
    // The joint off: the crate falls.
    let before = s.run("sim.state", &json!({})).unwrap();
    let before = before["bodies"][0]["position"][1].as_f64().unwrap();
    s.run("joint.remove", &json!({"entity": CRATE})).unwrap();
    let fallen = s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let after = fallen["bodies"][0]["position"][1].as_f64().unwrap();
    assert!(after < before - 1.0, "{after} from {before}");
    refuse(
        &mut s,
        "joint.inspect",
        json!({"entity": CRATE}),
        &["joint.add"],
    );
}

/// The ground of the current world at (x, z), plus `up`.
fn ground_plus(world: &gamecraft_world::World, up: f64) -> f64 {
    world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(-6.0, 4.0)
        .unwrap()
        + up
}

#[test]
fn a_joint_to_an_entity_that_goes_is_taken_along() {
    let mut s = playing_with_body();
    let ball = s
        .run(
            "entity.add",
            &json!({"name": "Ball", "position": [-4.0, ground_plus(s.current_world(), 4.0), 4.0], "components": [
                {"type": "shape", "kind": "sphere", "size": [0.6, 0.6, 0.6]},
                {"type": "body", "mass_kg": 2}
            ]}),
        )
        .unwrap();
    let ball = ball["id"].as_u64().unwrap();
    let answer = s
        .run(
            "joint.add",
            &json!({"entity": CRATE, "kind": "distance", "other": "Ball", "max_m": 2}),
        )
        .unwrap();
    assert_eq!(answer["joint"]["other"], ball);
    assert_eq!(answer["joint"]["max_m"], 2.0);
    let now = s.run("joint.inspect", &json!({"entity": CRATE})).unwrap();
    assert_eq!(now["other"], ball);
    assert!(now["length_m"].as_f64().unwrap() < 1e-3, "{now}");
    // The ball away: the crate's joint to it goes with it, in the running world too.
    s.run("entity.remove", &json!({"id": ball})).unwrap();
    assert!(crate_joint(&mut s).is_none());
    refuse(
        &mut s,
        "joint.inspect",
        json!({"entity": CRATE}),
        &["joint.add"],
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["bodies"].as_array().unwrap().len(), 1);
    // The running world, kept, is a document that holds.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert!(crate_joint(&mut s).is_none());
    s.document().validate().unwrap();
}
