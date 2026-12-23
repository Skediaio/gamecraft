//! The held weapon's handling as data, through the commands (`docs/design/ballistics.md`, *The
//! sway of the sight line* and *A rested weapon*): the wander grows with the share of its walk a
//! character moves at by `character.sway.moving`, eased; a launcher with a `rest` kicks and
//! sways less while its shooter is still in one of its stances, and `sim.state` says so; and
//! `component.list` names every field the parser reads of a launcher and of a character, with
//! the fields of their blocks.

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
use gamecraft_world::{Component, EntityId, World};
use serde_json::{Value, json};
use std::collections::BTreeSet;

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

/// A rest on the ground: two fifths of the kick and half of the sway, prone.
fn rest() -> Value {
    json!({"rest": {"stances": ["prone"], "recoil_scale": 0.4, "sway_scale": 0.5}})
}

/// The kick up of one shot of the rifleman, milliradians, back to nothing after it.
fn kick(s: &mut Session) -> f64 {
    run(s, "sim.fire", json!({"entity": "Rifleman"}));
    let up = state(s)["kick_mrad"][0].as_f64().unwrap();
    run(s, "sim.step", json!({"ticks": 20}));
    up
}

#[test]
fn a_rested_weapon_kicks_and_sways_its_share_and_the_state_says_it() {
    let (mut s, id) = rifleman(json!({"stand_mrad": 3, "prone_mrad": 1}), rest());
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 10}));
    // Standing is not one of its stances: the shoulder's figures.
    assert_eq!(state(&mut s)["rested"], json!(false));
    assert_eq!(amplitude(&s, id), 3.0);
    assert_eq!(kick(&mut s), 2.0);
    // Prone and still: the rest's shares.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "stance": "prone"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 180}));
    assert_eq!(state(&mut s)["rested"], json!(true));
    assert_eq!(amplitude(&s, id), 1.0 * 0.5);
    assert_eq!(kick(&mut s), 2.0 * 0.4);
    // Crawling: not at rest, and again once it lies still.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "stance": "prone", "forward": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(state(&mut s)["rested"], json!(false));
    assert_eq!(amplitude(&s, id), 1.0);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "stance": "prone", "forward": 0}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(state(&mut s)["rested"], json!(true));
}

#[test]
fn a_launcher_without_a_rest_says_nothing_of_it() {
    let (mut s, _) = rifleman(json!({}), json!({}));
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "stance": "prone"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 180}));
    assert!(state(&mut s).get("rested").is_none());
    assert_eq!(kick(&mut s), 2.0);
}

#[test]
fn a_rest_that_cannot_be_is_refused_by_name() {
    let (mut s, _) = rifleman(json!({}), json!({}));
    for (bad, needle) in [
        (json!({"stances": []}), "launcher.rest.stances"),
        (
            json!({"stances": ["prone", "prone"]}),
            "launcher.rest.stances",
        ),
        (json!({"stances": ["kneeling"]}), "kneeling"),
        (
            json!({"stances": ["prone"], "recoil_scale": 0}),
            "launcher.rest.recoil_scale",
        ),
        (
            json!({"stances": ["prone"], "recoil_scale": 1.5}),
            "launcher.rest.recoil_scale",
        ),
        (
            json!({"stances": ["prone"], "sway_scale": -1}),
            "launcher.rest.sway_scale",
        ),
        (json!({"stances": ["prone"], "deploy": true}), "deploy"),
    ] {
        refuse(
            &mut s,
            "entity.set_component",
            json!({"id": "Rifleman", "component": {"type": "launcher", "rest": bad}}),
            &[needle],
        );
    }
}

/// The names the parser says it reads where it met `unknown`: serde lists them in the refusal
/// of an unknown field, in backticks after "expected".
fn accepted(component: Value) -> BTreeSet<String> {
    let e = serde_json::from_value::<Component>(component.clone())
        .expect_err(&format!("{component} holds a field nobody reads"))
        .to_string();
    assert!(
        e.contains("unknown field `no_such_field`"),
        "{component}: {e}"
    );
    let (_, names) = e
        .split_once("expected ")
        .unwrap_or_else(|| panic!("no names in `{e}`"));
    names
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The names in a documented type of a block, `{a, b?: number, c?}|null` or a list of one.
fn documented_block(ty: &str) -> BTreeSet<String> {
    let inner = ty
        .split_once('{')
        .and_then(|(_, rest)| rest.split_once('}'))
        .map_or("", |(inner, _)| inner);
    inner
        .split(',')
        .filter_map(|part| part.split(':').next())
        .map(|name| name.trim().trim_end_matches('?').to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

#[test]
fn component_list_names_every_field_the_parser_reads_of_a_launcher_and_a_character() {
    let (mut s, _) = rifleman(json!({}), json!({}));
    let list = run(&mut s, "component.list", json!({}));
    for kind in ["launcher", "character"] {
        let listed = list["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == kind)
            .unwrap();
        let fields = listed["fields"].as_array().unwrap();
        let documented: BTreeSet<String> = fields
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_owned())
            .collect();
        let read = accepted(json!({"type": kind, "no_such_field": 1}));
        assert_eq!(
            documented,
            read,
            "{kind}: missing {:?}, unknown to the parser {:?}",
            read.difference(&documented).collect::<Vec<_>>(),
            documented.difference(&read).collect::<Vec<_>>()
        );
        // The fields of each block (a type written as `{...}`), and of the entries of each list
        // of blocks: what the type names is what the parser reads.
        let mut blocks = 0;
        for field in fields {
            let (name, ty) = (
                field["name"].as_str().unwrap(),
                field["type"].as_str().unwrap(),
            );
            let probe = json!({"no_such_field": 1});
            let value = if ty.starts_with('{') {
                probe
            } else if ty.starts_with("[{") {
                json!([probe])
            } else {
                continue;
            };
            blocks += 1;
            assert_eq!(
                documented_block(ty),
                accepted(json!({"type": kind, name: value})),
                "{kind}.{name}: `{ty}`"
            );
        }
        assert!(blocks >= 6, "{kind}: {blocks} blocks compared");
    }
}
