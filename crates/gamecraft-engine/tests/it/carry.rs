//! Carrying a body in the hands (`docs/design/characters.md`, *Carrying a body*;
//! `gamecraft_sim::throw::Carry`): which pose a character carrying takes is data of the body
//! (`body.carry`: `one_hand` or `two_hands`), left out: one hand for a light, small body and
//! both hands for anything else. `sim.state` and `entity.get` say a character is carrying and
//! how, with where the simulation puts the body (its centre in the character's own frame and
//! how far it reaches along the character's axes), so a picture can put the hands on it.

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
use gamecraft_sim::{HOLD_AHEAD_M, HOLD_BELOW_EYE_M};
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat yard with a thrower at the origin facing north (a `throw` block), a lantern of 1 kg
/// (a ball of 0.16 m) in its reach, a crate of 16 kg (a box of 0.6 m) beside it, and a second
/// crate turned 45 degrees. Not playing yet.
fn yard() -> Session {
    let mut s = Session::new(World::new("yard", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Thrower", "at": [0, 0], "components": [
            {"type": "character", "throw": {}}, {"type": "tags", "tags": ["player"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Lantern", "position": [0.2, 0, -0.6], "components": [
            {"type": "shape", "kind": "sphere", "size": [0.16, 0.16, 0.16]},
            {"type": "body", "mass_kg": 1}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "position": [-0.4, 0, -0.9], "components": [
            {"type": "shape", "kind": "box", "size": [0.6, 0.6, 0.6]},
            {"type": "body", "mass_kg": 16}]}),
    );
    run(
        "entity.add",
        json!({"name": "Turned", "position": [0.5, 0, -0.8], "rotation_y_deg": 45,
            "components": [
                {"type": "shape", "kind": "box", "size": [0.6, 0.4, 0.2]},
                {"type": "body", "mass_kg": 16}]}),
    );
    s
}

fn playing() -> Session {
    let mut s = yard();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    s
}

/// The character `name` as `sim.state` lists it.
fn character(state: &Value, name: &str) -> Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == json!(name))
        .cloned()
        .unwrap_or(Value::Null)
}

/// What `sim.state` says the thrower carries (the `carry` in its `held`).
fn carry(s: &mut Session) -> Value {
    character(&run(s, "sim.state", json!({})), "Thrower")["held"]["carry"].clone()
}

/// The id of the entity `name`.
fn id_of(s: &Session, name: &str) -> u64 {
    s.current_world()
        .entities()
        .find(|e| e.name == name)
        .unwrap()
        .id
        .0
}

/// The thrower's eye height and its capsule's radius, from its component.
fn measures(s: &Session) -> (f64, f64) {
    let world = s.current_world();
    let thrower = world
        .entities()
        .find(|e| e.name == "Thrower")
        .and_then(|e| e.character())
        .unwrap();
    (thrower.eye_height_m, thrower.radius_m)
}

fn near(a: f64, b: f64, tolerance: f64, what: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{what}: {a} against {b} (tolerance {tolerance})"
    );
}

/// A list of three against three numbers: the collider's numbers are the physics' (`f32`
/// inside the library), so a millimetre is agreement.
fn near3(a: &Value, b: [f64; 3], what: &str) {
    near_at(a, b, 1.0e-3, what);
}

fn near_at(a: &Value, b: [f64; 3], tolerance: f64, what: &str) {
    let a = a
        .as_array()
        .unwrap_or_else(|| panic!("{what}: {a} is no list"));
    assert_eq!(a.len(), 3, "{what}: {a:?}");
    for (i, want) in b.iter().enumerate() {
        near(
            a[i].as_f64().unwrap(),
            *want,
            tolerance,
            &format!("{what} [{i}]"),
        );
    }
}

#[test]
fn a_character_with_empty_hands_carries_nothing() {
    let mut s = playing();
    let state = run(&mut s, "sim.state", json!({}));
    assert!(
        character(&state, "Thrower").get("held").is_none(),
        "nothing is said of empty hands: {state}"
    );
    let got = run(&mut s, "entity.get", json!({"id": "Thrower"}));
    assert!(got.get("held").is_none(), "{got}");
    assert!(got.get("carry").is_none(), "{got}");
}

#[test]
fn a_light_small_body_is_carried_in_one_hand_and_a_crate_in_both() {
    let mut s = playing();
    let (eye, radius) = measures(&s);
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Lantern", "by": "Thrower"}),
    );
    // The lantern: one hand, where the simulation puts it (ahead of the capsule by
    // `HOLD_AHEAD_M` and its extent, `HOLD_BELOW_EYE_M` under the eye), and its extent
    // along the character's axes: a ball of 0.08 m.
    let c = carry(&mut s);
    assert_eq!(c["body"], id_of(&s, "Lantern"), "{c}");
    assert_eq!(c["style"], "one_hand", "{c}");
    near3(
        &c["point"],
        [0.0, eye - HOLD_BELOW_EYE_M, -(radius + HOLD_AHEAD_M + 0.08)],
        "the lantern's centre",
    );
    near3(&c["half"], [0.08, 0.08, 0.08], "the lantern's reach");
    // `entity.get` says the same.
    let got = run(&mut s, "entity.get", json!({"id": "Thrower"}));
    assert_eq!(got["held"]["carry"], c, "{got}");
    run(&mut s, "body.put_down", json!({"entity": "Lantern"}));
    assert!(
        character(&run(&mut s, "sim.state", json!({})), "Thrower")
            .get("held")
            .is_none()
    );
    // The crate: both hands, a box of 0.3 m half.
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
    );
    let c = carry(&mut s);
    assert_eq!(c["body"], id_of(&s, "Crate"), "{c}");
    assert_eq!(c["style"], "two_hands", "{c}");
    // The crate's reach towards the thrower is its half-depth, not the smallest ball round
    // it: a crate hangs as close as a ball.
    near3(
        &c["point"],
        [0.0, eye - HOLD_BELOW_EYE_M, -(radius + HOLD_AHEAD_M + 0.3)],
        "the crate's centre",
    );
    near3(&c["half"], [0.3, 0.3, 0.3], "the crate's reach");
    // The crate stays where it was put while the thrower stands: the place follows the
    // character, so two readings agree to the bit.
    run(&mut s, "sim.step", json!({"ticks": 7}));
    assert_eq!(carry(&mut s), c);
}

#[test]
fn a_turned_body_reaches_along_the_character_s_axes_as_it_is_turned() {
    let mut s = playing();
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Turned", "by": "Thrower"}),
    );
    let c = carry(&mut s);
    assert_eq!(c["style"], "two_hands", "{c}");
    // A box of 0.6 x 0.4 x 0.2 turned 45 degrees about up: along the character's right and
    // its back it reaches (0.3 + 0.1) * cos(45 degrees).
    let half = (0.3 + 0.1) * 2.0_f64.sqrt() / 2.0;
    // It settled on the ground over the ticks before the take, so it is turned a little off
    // the 45 degrees it was given: a centimetre is agreement.
    near_at(
        &c["half"],
        [half, 0.2, half],
        1.0e-2,
        "the turned crate's reach",
    );
    // Where it hangs follows its reach towards the thrower, not the ball round it.
    let (eye, radius) = measures(&s);
    near_at(
        &c["point"],
        [0.0, eye - HOLD_BELOW_EYE_M, -(radius + HOLD_AHEAD_M + half)],
        1.0e-2,
        "the turned crate's centre",
    );
}

#[test]
fn body_carry_says_how_a_body_is_carried_over_the_default() {
    let mut s = yard();
    let r = run(
        &mut s,
        "body.add",
        json!({"entity": "Crate", "carry": "one_hand"}),
    );
    assert_eq!(r["body"]["carry"], "one_hand", "{r}");
    run(
        &mut s,
        "body.add",
        json!({"entity": "Lantern", "carry": "two_hands"}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Thrower"}),
    );
    assert_eq!(carry(&mut s)["style"], "one_hand");
    run(&mut s, "body.put_down", json!({"entity": "Crate"}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Lantern", "by": "Thrower"}),
    );
    assert_eq!(carry(&mut s)["style"], "two_hands");
    // Left out, the field keeps what the component had.
    let r = run(&mut s, "body.add", json!({"entity": "Lantern"}));
    assert_eq!(r["body"]["carry"], "two_hands", "{r}");
    // A word that is not a way to carry names the field and its values.
    let e = refuse(
        &mut s,
        "body.add",
        json!({"entity": "Crate", "carry": "teeth"}),
        &["carry", "one_hand", "two_hands"],
    );
    assert!(e.to_string().contains("teeth"), "{e}");
}
