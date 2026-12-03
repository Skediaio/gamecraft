//! `sim.input {aiming}` through the engine: stored, answered and listed until replaced, a bad
//! value refused naming the parameter, recorded in the journal, and a replay that reaches the
//! same hash. A script that never sends the field keeps the hash it always had.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse};
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn hash(s: &mut Session) -> String {
    run(s, "sim.state", json!({"for": "Scout"}))["hash"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn aiming_is_stored_answered_and_listed_until_it_is_replaced() {
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    let r = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": true}),
    );
    assert_eq!(r["aiming"], json!(true));
    assert_eq!(r["fire"], json!(false));
    // A field left out keeps its last value.
    let r = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "fire": true}),
    );
    assert_eq!(r["aiming"], json!(true));
    assert_eq!(r["fire"], json!(true));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["inputs"][0]["aiming"], json!(true));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let r = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": false}),
    );
    assert_eq!(r["aiming"], json!(false));
    assert_eq!(r["fire"], json!(true), "the rest is kept");
    // Not a boolean: refused, naming the parameter, and nothing changes.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": "yes"}),
        &["aiming"],
    );
}

#[test]
fn a_script_without_the_field_keeps_its_hash_and_one_with_it_moves_it() {
    let plain = {
        let mut s = example();
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "fire": true, "pitch_deg": 2.0}),
        );
        run(&mut s, "sim.step", json!({"ticks": 90}));
        hash(&mut s)
    };
    let explicit_false = {
        let mut s = example();
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "fire": true, "pitch_deg": 2.0, "aiming": false}),
        );
        run(&mut s, "sim.step", json!({"ticks": 90}));
        hash(&mut s)
    };
    assert_eq!(plain, explicit_false);
    let aimed = {
        let mut s = example();
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "fire": true, "pitch_deg": 2.0, "aiming": true}),
        );
        run(&mut s, "sim.step", json!({"ticks": 90}));
        hash(&mut s)
    };
    assert_ne!(plain, aimed);
}

#[test]
fn a_journal_of_aimed_and_hip_shots_replays_to_the_same_hash() {
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "fire": true, "aiming": true, "yaw_deg": 20}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1.0}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": false}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1.0}));
    let recorded: Vec<Value> = s
        .journal()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.command == "sim.input")
        .map(|e| e.params.clone())
        .collect();
    assert!(
        recorded.iter().any(|p| p["aiming"] == json!(true)),
        "the journal records the field: {recorded:?}"
    );
    let replay = s.journal().unwrap().replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        s.journal().unwrap().end.clone().map(|e| e.hash)
    );
}
