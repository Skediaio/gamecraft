//! The held weapon's handling as data, through the commands (`docs/design/ballistics.md`, *The
//! sway of the sight line*): the wander grows with the share of its walk a character moves at by
//! `character.sway.moving`, eased.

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
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

const TOL: f64 = 1e-9;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat world with one rifleman at the origin whose `sway` block and launcher are given (the
/// launcher's shots kick exactly 2 mrad up unless it says otherwise), not playing.
fn rifleman(sway: Value, launcher: Value) -> (Session, EntityId) {
    let mut s = Session::new(World::new("range", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 2}),
    );
    let mut gun = json!({
        "type": "launcher", "dispersion_mrad": 0, "magazine": 1000,
        "recoil": {"up_min_mrad": 2, "up_max_mrad": 2, "side_mrad": 0.6, "recovery_s": 0.25}
    });
    for (key, value) in launcher.as_object().unwrap() {
        gun[key] = value.clone();
    }
    let made = run(
        &mut s,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character", "sway": sway}, gun
        ]}),
    );
    let id = made["entity"]
        .as_u64()
        .or_else(|| made["id"].as_u64())
        .unwrap_or_else(|| panic!("{made}"));
    (s, EntityId(id))
}

fn amplitude(s: &Session, id: EntityId) -> f64 {
    s.live().unwrap().sway_amplitude_mrad(id)
}

/// What `sim.state` says of the rifleman.
fn state(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))["characters"][0].clone()
}

fn hash(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))["hash"].clone()
}

#[test]
fn the_wander_grows_with_the_share_of_the_walk_by_the_factor_moving_eased() {
    let (mut s, id) = rifleman(json!({"stand_mrad": 3, "moving": 2}), json!({}));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert!((amplitude(&s, id) - 3.0).abs() < TOL, "standing still");
    // At a walk: twice the standing sway, reached over several ticks and never at a jump.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "forward": 1}),
    );
    let mut before = amplitude(&s, id);
    let mut ticks = 0;
    for _ in 0..90 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
        let now = amplitude(&s, id);
        assert!(now + TOL >= before, "it only grows: {before} then {now}");
        assert!(now - before < 0.5, "no jump: {before} then {now}");
        if now > before + TOL {
            ticks += 1;
        }
        before = now;
    }
    assert!(ticks >= 6, "eased over a few ticks: {ticks}");
    assert!((before - 6.0).abs() < 1e-6, "3 mrad times 2: {before}");
    // At half the walk: half of the factor's way.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "forward": 0.5}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let half = amplitude(&s, id);
    assert!((half - 4.5).abs() < 0.05, "half the walk: {half}");
    // Still again: the standing sway to the bit, and nothing left of it in the state.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "forward": 0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    assert_eq!(amplitude(&s, id), 3.0);
}

#[test]
fn without_moving_or_with_a_factor_of_one_a_walk_sways_and_hashes_as_it_did() {
    let runs = |sway: Value| {
        let (mut s, id) = rifleman(sway, json!({}));
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Rifleman", "forward": 1}),
        );
        run(&mut s, "sim.step", json!({"ticks": 60}));
        let amplitude = amplitude(&s, id);
        (hash(&mut s), amplitude, s.document().to_json().unwrap())
    };
    let (plain, at_a_walk, text) = runs(json!({"stand_mrad": 3}));
    assert_eq!(at_a_walk, 3.0);
    let (one, same, one_text) = runs(json!({"stand_mrad": 3, "moving": 1}));
    assert_eq!((one, same), (plain.clone(), at_a_walk));
    assert_eq!(one_text, text, "a factor of 1 is not written");
    // A factor counts, and the same world runs twice to the same hash.
    let (twice, more, _) = runs(json!({"stand_mrad": 3, "moving": 2}));
    assert!(more > 5.9, "{more}");
    assert_ne!(twice, plain);
    assert_eq!(twice, runs(json!({"stand_mrad": 3, "moving": 2})).0);
}

#[test]
fn a_moving_factor_out_of_its_bounds_is_refused_by_name() {
    let (mut s, _) = rifleman(json!({}), json!({}));
    for bad in [json!(0.5), json!(-1), json!(11), json!(1e300)] {
        refuse(
            &mut s,
            "entity.set_component",
            json!({"id": "Rifleman", "component": {"type": "character", "sway": {"moving": bad}}}),
            &["character.sway.moving"],
        );
    }
}
