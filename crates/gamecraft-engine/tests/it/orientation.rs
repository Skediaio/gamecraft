//! `pitch_deg` and `roll_deg` on entities: `entity.add`, `entity.set`, `entity.get`,
//! `prefab.spawn` and `world.inspect`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, snapshot};
use gamecraft_engine::Session;
use gamecraft_world::EntityId;
use serde_json::{Value, json};

fn ramp() -> Value {
    json!({
        "name": "Ramp",
        "position": [4, 0, 4],
        "rotation_y_deg": 30,
        "pitch_deg": 20,
        "roll_deg": -10,
        "components": [{"type": "shape", "kind": "box", "size": [4, 0.5, 6]}]
    })
}

fn tilt_of(s: &mut Session, id: u64) -> (f64, f64, f64) {
    let g = s.run("entity.get", &json!({"id": id})).unwrap();
    (
        g["rotation_y_deg"].as_f64().unwrap(),
        g["pitch_deg"].as_f64().unwrap(),
        g["roll_deg"].as_f64().unwrap(),
    )
}

#[test]
fn add_takes_pitch_and_roll_and_get_reports_them() {
    let mut s = example();
    let r = s.run("entity.add", &ramp()).unwrap();
    assert_eq!(r, json!({"id": 4, "position": [4.0, 0.0, 4.0]}));
    assert_eq!(tilt_of(&mut s, 4), (30.0, 20.0, -10.0));
    let g = s.run("entity.get", &json!({"id": "ramp"})).unwrap();
    assert_eq!(g["pitch_deg"], json!(20.0));
    assert_eq!(g["roll_deg"], json!(-10.0));
    let e = s.document().entity(EntityId(4)).unwrap();
    assert_eq!(
        (e.rotation_y_deg, e.pitch_deg, e.roll_deg),
        (30.0, 20.0, -10.0)
    );
    // `at` and `span` stand an entity upright unless a tilt is given.
    let r = s
        .run(
            "entity.add",
            &json!({"at": [3, 3], "pitch_deg": 5, "roll_deg": 6}),
        )
        .unwrap();
    assert_eq!(r["id"], json!(5));
    assert_eq!(tilt_of(&mut s, 5), (0.0, 5.0, 6.0));
}

#[test]
fn set_changes_only_the_fields_given() {
    let mut s = example();
    s.run("entity.add", &ramp()).unwrap();
    s.run("entity.set", &json!({"id": "Ramp", "pitch_deg": 5}))
        .unwrap();
    assert_eq!(tilt_of(&mut s, 4), (30.0, 5.0, -10.0));
    s.run("entity.set", &json!({"id": 4, "rotation_y_deg": 200}))
        .unwrap();
    assert_eq!(tilt_of(&mut s, 4), (200.0, 5.0, -10.0));
    // A move leaves the tilt.
    s.run("entity.set", &json!({"id": 4, "at": [6, 6]}))
        .unwrap();
    assert_eq!(tilt_of(&mut s, 4), (200.0, 5.0, -10.0));
    s.run("entity.set", &json!({"id": 4, "scale": 2})).unwrap();
    assert_eq!(tilt_of(&mut s, 4), (200.0, 5.0, -10.0));
    // And it stands up again when asked.
    s.run(
        "entity.set",
        &json!({"id": 4, "roll_deg": 0, "pitch_deg": 0}),
    )
    .unwrap();
    assert_eq!(tilt_of(&mut s, 4), (200.0, 0.0, 0.0));
    assert!(!s.document().to_json().unwrap().contains("pitch_deg"));
    // Three undo steps of the four above take the tilt and the turn back.
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(tilt_of(&mut s, 4), (30.0, 20.0, -10.0));
}

#[test]
fn entities_without_a_tilt_report_zeroes_and_write_nothing() {
    let mut s = example();
    let before = s.document().to_json().unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 0.0, 0.0));
    let r = s
        .run(
            "entity.add",
            &json!({"name": "Crate 2", "at": [3, 3], "rotation_y_deg": 45}),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    assert_eq!(tilt_of(&mut s, id), (45.0, 0.0, 0.0));
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("pitch_deg") && !text.contains("roll_deg"));
    assert!(text.contains("\"rotation_y_deg\": 45.0"));
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), before);
}

#[test]
fn inspect_shows_the_tilt_as_the_file_does() {
    let mut s = example();
    s.run("entity.add", &ramp()).unwrap();
    let w = s.run("world.inspect", &json!({"limit": 10})).unwrap();
    let entities = w["entities"].as_array().unwrap();
    let e = entities.iter().find(|e| e["id"] == json!(4)).unwrap();
    assert_eq!(
        (e["pitch_deg"].as_f64(), e["roll_deg"].as_f64()),
        (Some(20.0), Some(-10.0))
    );
    // Absent, as in the file, when an entity is upright.
    let first = entities.iter().find(|e| e["id"] == json!(1)).unwrap();
    assert!(first.get("pitch_deg").is_none() && first.get("roll_deg").is_none());
}

#[test]
fn bad_pitch_and_roll_are_refused_naming_the_field_and_change_nothing() {
    let mut s = example();
    for (command, params, needles) in [
        (
            "entity.add",
            json!({"at": [3, 3], "pitch_deg": 200}),
            vec!["pitch_deg", "200", "-180 to 180"],
        ),
        (
            "entity.add",
            json!({"at": [3, 3], "roll_deg": -180.5}),
            vec!["roll_deg", "-180.5", "-180 to 180"],
        ),
        (
            "entity.add",
            json!({"at": [3, 3], "pitch_deg": "5"}),
            vec!["pitch_deg", "must be number"],
        ),
        (
            "entity.set",
            json!({"id": 1, "roll_deg": 1e300}),
            vec!["roll_deg", "-180 to 180"],
        ),
        (
            "entity.set",
            json!({"id": 1, "pitch_deg": [5]}),
            vec!["pitch_deg", "must be number"],
        ),
    ] {
        refuse(&mut s, command, params, &needles);
    }
    // The limits are allowed.
    s.run(
        "entity.set",
        &json!({"id": 1, "pitch_deg": 180, "roll_deg": -180}),
    )
    .unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 180.0, -180.0));
}

#[test]
fn while_playing_the_tilt_of_the_running_world_is_edited_and_kept() {
    let mut s = example();
    s.run("entity.set", &json!({"id": 1, "pitch_deg": 10}))
        .unwrap();
    s.run("sim.start", &Value::Null).unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 10.0, 0.0));
    let before = snapshot(&s);
    s.run("entity.set", &json!({"id": 1, "roll_deg": 5}))
        .unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 10.0, 5.0));
    assert_ne!(snapshot(&s), before, "the running world changed");
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 10.0, 5.0));
    // The document is untouched until the result is kept.
    assert_eq!(s.document().entity(EntityId(1)).unwrap().pitch_deg, 10.0);
    assert_eq!(s.document().entity(EntityId(1)).unwrap().roll_deg, 0.0);
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(tilt_of(&mut s, 1), (0.0, 10.0, 5.0));
    assert_eq!(s.document().entity(EntityId(1)).unwrap().roll_deg, 5.0);
}

#[test]
fn a_tilted_instance_carries_its_children() {
    let mut s = example();
    s.run(
        "prefab.add",
        &json!({
            "id": "rack",
            "children": [{"name": "shelf", "offset": [1, 0.5, 0], "rotation_y_deg": 90,
                          "components": [{"type": "shape", "kind": "box", "size": [0.2, 0.2, 2]}]}]
        }),
    )
    .unwrap();
    let r = s
        .run(
            "prefab.spawn",
            &json!({"prefab": "rack", "position": [10, 0, 0], "rotation_y_deg": 30, "pitch_deg": 20, "roll_deg": -10}),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    let child = r["children"][0].as_u64().unwrap();
    assert_eq!(tilt_of(&mut s, id), (30.0, 20.0, -10.0));
    let g = s.run("entity.get", &json!({"id": child})).unwrap();
    assert!(
        g["pitch_deg"].as_f64().unwrap() != 0.0,
        "the child is tilted with it"
    );
    // The child stays derived data.
    assert!(!s.document().to_json().unwrap().contains("child_edits"));
    s.run(
        "entity.set",
        &json!({"id": id, "rotation_y_deg": 0, "pitch_deg": 0, "roll_deg": 0}),
    )
    .unwrap();
    assert_eq!(tilt_of(&mut s, id), (0.0, 0.0, 0.0));
    assert_eq!(tilt_of(&mut s, child), (90.0, 0.0, 0.0));
    let g = s.run("entity.get", &json!({"id": child})).unwrap();
    assert_eq!(g["position"], json!([11.0, 0.5, 0.0]));
}
