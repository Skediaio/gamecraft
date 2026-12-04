//! The weapon lowered on a toggle and down while it runs, through the commands
//! (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*): `sim.input`'s
//! `raise_held`, `weapon_down` in `sim.state`, the shot asked for while down that fires once
//! the weapon is up, on a fed weapon and on a plain launcher. The rifleman is the weapon-kit
//! tests' (`crate::weapon_kit`): a fed rifle of 30 rounds on key 1, one every 0.1 s.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::playing;
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The character `name` as `sim.state` lists it.
fn character(s: &mut Session, name: &str) -> Value {
    let st = run(s, "sim.state", json!({"hash": false}));
    st["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .cloned()
        .unwrap_or_else(|| panic!("{name} is not listed: {st}"))
}

#[test]
fn a_toggle_lowers_the_weapon_and_the_state_says_so() {
    let mut s = crate::weapon_kit::rifleman_playing();
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "raise_held": true}),
    );
    assert_eq!(
        answer["raise_held"],
        json!(true),
        "the press waits for its tick"
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s, "Rifleman");
    assert_eq!(
        c["weapon_down"],
        json!({"by": "lowered", "raising_s": 0.0, "raise_s": 0.25}),
        "{c}"
    );
    // The press is spent: the stored input no longer says it.
    let stored = run(&mut s, "sim.input", json!({"entity": "Rifleman"}));
    assert!(stored.get("raise_held").is_none(), "{stored}");
    // The second press raises it over 0.25 s: fifteen ticks.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "raise_held": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s, "Rifleman");
    assert_eq!(c["weapon_down"]["by"], json!("lowered"));
    assert_eq!(c["weapon_down"]["raising_s"], json!(0.25), "{c}");
    run(&mut s, "sim.step", json!({"ticks": 15}));
    let c = character(&mut s, "Rifleman");
    assert!(c.get("weapon_down").is_none(), "up again: {c}");
}

#[test]
fn a_fire_click_while_lowered_fires_once_the_weapon_is_up() {
    let mut s = crate::weapon_kit::rifleman_playing();
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "raise_held": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    // A click: the trigger for one tick.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let first = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(first["shots"].as_array().unwrap().is_empty(), "{first}");
    let c = character(&mut s, "Rifleman");
    assert_eq!(
        c["weapon_down"]["raising_s"],
        json!(0.25),
        "the click raises it"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    for _ in 0..14 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert!(step["shots"].as_array().unwrap().is_empty(), "{step}");
    }
    let c = character(&mut s, "Rifleman");
    assert_eq!(c["magazine"]["left"], json!(30), "nothing fired yet: {c}");
    // The fifteenth tick after the click: the weapon is up and the shot asked for goes.
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    let shots: Vec<String> = step["shots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["shot"][0].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(shots, ["fire"], "{step}");
    let c = character(&mut s, "Rifleman");
    assert_eq!(c["magazine"]["left"], json!(29), "exactly one round went");
    assert!(c.get("weapon_down").is_none(), "up: {c}");
    for _ in 0..30 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert!(step["shots"].as_array().unwrap().is_empty(), "{step}");
    }
    let c = character(&mut s, "Rifleman");
    assert_eq!(c["magazine"]["left"], json!(29), "once");
}

#[test]
fn a_run_keeps_the_weapon_down_and_nothing_fires_until_it_is_up() {
    let mut s = playing();
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "run": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s, "Scout");
    assert_eq!(
        c["weapon_down"],
        json!({"by": "run", "raising_s": 0.0, "raise_s": 0.25}),
        "{c}"
    );
    // The trigger held as it runs: nothing goes out.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "run": true, "fire": true}),
    );
    for _ in 0..10 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert!(step["shots"].as_array().unwrap().is_empty(), "{step}");
    }
    // The run stops: up over 0.25 s, then the trigger fires as ever.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 0, "run": false, "fire": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s, "Scout");
    assert_eq!(
        c["weapon_down"],
        json!({"by": "run", "raising_s": 0.25, "raise_s": 0.25}),
        "{c}"
    );
    let mut first = None;
    for counted in 0..20 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        if !step["shots"].as_array().unwrap().is_empty() && first.is_none() {
            first = Some(counted);
        }
    }
    assert_eq!(
        first,
        Some(14),
        "the first shot fifteen ticks after the run stopped"
    );
    let c = character(&mut s, "Scout");
    assert!(c.get("weapon_down").is_none(), "up: {c}");
}

#[test]
fn raise_held_that_is_not_a_boolean_is_refused_naming_it() {
    let mut s = crate::weapon_kit::rifleman_playing();
    let e = s
        .run(
            "sim.input",
            &json!({"entity": "Rifleman", "raise_held": "yes"}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("raise_held"), "{e}");
}
