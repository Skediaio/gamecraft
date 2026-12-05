//! A pack's state machine on the mannequin (`docs/design/state-machines.md`, *A pack's
//! graph*): a graph that adds a state of its own with a parameter the motion does not carry,
//! entered and left as written, the fallback chain applying to its missing clip, what the file
//! says of it, and what the last step reports for `graph.state`. Pure maths: no GPU.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{clip_infos, locomotion_clips, stance_clips};
use gamecraft_render::locomotion::{LocomotionClips, LocomotionState, Mode, Source, State, WALK};
use gamecraft_render::pose::{Motion, Skeleton};
use gamecraft_world::EntityId;
use gamecraft_world::statemachine::{Machine, Value};

const DT_TEST: f64 = 1.0 / 60.0;

fn near(a: f32, b: f32, what: &str) {
    assert!((a - b).abs() < 1e-5, "{what}: {a} against {b}");
}

/// A pack's graph that adds a limp to the locomotion: a `wounded` parameter the motion does
/// not carry, a `limp` state whose clip the file lacks (so its chain falls back to the walk),
/// held for 1.5 seconds once entered, and the walk and the idle as the engine has them.
const LIMP: &str = r#"{
    "gamecraft_graph": 1, "id": "limp", "name": "Limp",
    "start": "idle",
    "parameters": [
        {"name": "speed_mps", "kind": "number", "default": 0},
        {"name": "wounded", "kind": "bool", "default": false}
    ],
    "states": [
        {"id": "idle", "clip": "idle"},
        {"id": "walk", "clip": "walk", "fallback": ["idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand"},
        {"id": "limp", "clip": "limp", "fallback": ["walk", "idle"], "last_resort": "none",
         "rate": "speed_over_declared", "band": "stand", "min_time_s": 1.5}
    ],
    "transitions": [
        {"from": "*", "to": "limp", "when": [
            {"param": "speed_mps", "op": ">=", "value": 0.05},
            {"param": "wounded", "op": "==", "value": true}], "priority": 5},
        {"from": "*", "to": "walk", "when": [{"param": "speed_mps", "op": ">=", "value": 0.05}]},
        {"from": "*", "to": "idle"}
    ]
}"#;

fn machine() -> Machine {
    Machine::parse(LIMP, "graphs/limp.json").unwrap()
}

fn set_of(machine: &Machine) -> (Skeleton, LocomotionClips) {
    let sk = common::skeleton();
    let clips = locomotion_clips();
    let set = LocomotionClips::from_clips_with(
        &sk,
        &stance_clips(&sk.rig, &common::clips()),
        &clips,
        &clip_infos(&clips),
        machine,
    );
    (sk, set)
}

fn walking(speed: f32) -> Motion {
    Motion {
        speed_mps: speed,
        ..Motion::default()
    }
}

/// The state a pack adds is a state of its own, by its place among the machine's states: not
/// one of the built-in ones, said by its id, and found by it.
#[test]
fn a_pack_s_state_is_its_own() {
    let (sk, set) = set_of(&machine());
    assert_eq!(set.machine().id, "limp");
    assert_eq!(set.machine().states.len(), 3);
    let limp = set.state_at(2);
    assert_eq!(limp.id(), None, "not a built-in state");
    assert!(matches!(limp.mode, Mode::Custom(2)));
    assert_eq!(limp.name(), "state 2");
    assert_eq!(set.id_of(limp), Some("limp"));
    assert_eq!(set.state_at(0).name(), "stand idle");
    assert_eq!(
        set.id_of(State::new(
            gamecraft_render::locomotion::Band::Stand,
            Mode::Idle
        )),
        Some("idle")
    );
    // The file has no clip `limp`: the chain falls back to the walk, said; the rate rule is
    // the state's, so the walk plays at the limp's rate.
    assert_eq!(set.plays(limp), Some(WALK));
    assert!(set.has(limp));
    let said = set.sentences().join("\n");
    assert!(
        said.contains("the file has no clip `limp` for limp: `walk` plays instead; author `limp`"),
        "{said}"
    );
    assert!(
        !said.contains("turn_l"),
        "an optional state lacks its clip without a word: {said}"
    );
    assert!(!sk.rig.parents.is_empty());
}

/// The limp is entered when the character is wounded and moving, held for its least time
/// once entered, and left when it heals or stands still: as written. Without the parameter
/// fed it is the default, false, and the walk plays.
#[test]
fn the_limp_is_entered_and_left_as_written() {
    let (sk, set) = set_of(&machine());
    let mut locomotion = LocomotionState::default();
    let wounded = [("wounded", Value::Bool(true))];
    let whole = [("wounded", Value::Bool(false))];

    // Still: idle, wounded or not.
    for _ in 0..10 {
        let out = locomotion.step_with(&set, &sk, &Motion::default(), &wounded, DT_TEST);
        assert_eq!(
            out.state,
            State::new(gamecraft_render::locomotion::Band::Stand, Mode::Idle)
        );
    }
    // Walking, wounded: the limp from the first step, fading in over the idle with the clip
    // of its chain.
    let out = locomotion.step_with(&set, &sk, &walking(1.6), &wounded, DT_TEST);
    assert_eq!(set.id_of(out.state), Some("limp"));
    assert_eq!(out.fading, Some(0.0), "entered on this step");
    let out = locomotion.step_with(&set, &sk, &walking(1.6), &wounded, DT_TEST);
    assert_eq!(set.id_of(out.state), Some("limp"));
    assert!(
        out.weights
            .iter()
            .any(|w| set.clip_name(w.source) == Some(WALK))
    );
    // Healed while walking: held for 1.5 s from its entry, then the walk.
    let mut held = 0;
    loop {
        held += 1;
        let out = locomotion.step_with(&set, &sk, &walking(1.6), &whole, DT_TEST);
        if set.id_of(out.state) == Some("walk") {
            break;
        }
        assert!(held < 200, "never left the limp");
    }
    assert!(
        ((held as f64) * DT_TEST - 1.5).abs() < DT_TEST + 1e-9,
        "{held} steps"
    );
    // Walking, whole: the walk; standing still: the idle, over the crossfade.
    for _ in 0..20 {
        let out = locomotion.step_with(&set, &sk, &walking(1.6), &whole, DT_TEST);
        assert_eq!(set.id_of(out.state), Some("walk"));
    }
    for _ in 0..20 {
        let out = locomotion.step_with(&set, &sk, &Motion::default(), &wounded, DT_TEST);
        assert_eq!(set.id_of(out.state), Some("idle"));
    }
    // The walk the limp's chain plays runs at the simulation's speed over its own: 1 at the
    // speed it was captured at.
    let out = locomotion.step_with(&set, &sk, &walking(common::WALK_SPEED), &wounded, DT_TEST);
    assert_eq!(set.id_of(out.state), Some("limp"));
    assert!((out.rate - 1.0).abs() < 1e-6);
    // A parameter the machine does not have changes nothing.
    let before = locomotion.step_with(&set, &sk, &walking(common::WALK_SPEED), &wounded, 0.0);
    let after = locomotion.step_with(
        &set,
        &sk,
        &walking(common::WALK_SPEED),
        &[
            ("wounded", Value::Bool(true)),
            ("bleeding", Value::Bool(true)),
        ],
        0.0,
    );
    assert_eq!(before.state, after.state);
}

/// What the last step reports is what it played: the machine, the states with their shares
/// and clocks, and the parameters it was fed.
#[test]
fn the_report_is_what_the_last_step_played() {
    let (sk, set) = set_of(&machine());
    let mut locomotion = LocomotionState::default();
    assert!(locomotion.report(&set).is_none(), "nothing stepped yet");
    let first = locomotion.step_with(
        &set,
        &sk,
        &walking(1.6),
        &[("wounded", Value::Bool(true))],
        DT_TEST,
    );
    assert_eq!(
        set.id_of(first.state),
        Some("limp"),
        "the first step enters it"
    );
    let report = locomotion.report(&set).unwrap();
    assert_eq!(report.layers.len(), 1);
    assert_eq!(report.layers[0].since_s, 0.0, "entered on this step");
    let _ = locomotion.step_with(
        &set,
        &sk,
        &walking(1.6),
        &[("wounded", Value::Bool(true))],
        DT_TEST,
    );
    let report = locomotion.report(&set).unwrap();
    assert_eq!(report.machine, "limp");
    assert_eq!(report.layers.len(), 1);
    let layer = &report.layers[0];
    assert_eq!(layer.id, "limp");
    assert_eq!(layer.name, "limp", "a pack's state is said by its id");
    assert_eq!(layer.clip.as_deref(), Some(WALK));
    assert_eq!(layer.share, 1.0);
    assert!(layer.since_s > 0.0 && layer.time_s > 0.0);
    assert_eq!(
        report.parameters,
        vec![
            ("speed_mps".to_string(), Value::Number(f64::from(1.6_f32))),
            ("wounded".to_string(), Value::Bool(true)),
        ]
    );
    near(
        report.rate,
        1.6 / common::WALK_SPEED,
        "the limp's chain plays at the walk's rate rule",
    );
    assert_eq!(report.fading, None);
    assert!(report.problems.is_empty());
    // Healed: held for its least time, then the walk; still: the idle fades in over it.
    for _ in 0..200 {
        let out = locomotion.step_with(&set, &sk, &walking(1.6), &[], DT_TEST);
        if set.id_of(out.state) == Some("walk") {
            break;
        }
    }
    // On walking until the limp's crossfade is over.
    for _ in 0..20 {
        let _ = locomotion.step_with(&set, &sk, &walking(1.6), &[], DT_TEST);
    }
    let _ = locomotion.step_with(&set, &sk, &Motion::default(), &[], DT_TEST);
    let report = locomotion.report(&set).unwrap();
    assert_eq!(report.layers.len(), 2);
    assert_eq!(report.layers[0].id, "walk");
    assert_eq!(report.layers[1].id, "idle");
    assert_eq!(report.layers[1].name, "stand idle");
    assert!(report.layers[1].share < 1.0);
    assert_eq!(report.fading, Some(report.layers[1].share));
    let total: f32 = report.layers.iter().map(|l| l.share).sum();
    assert!((total - 1.0).abs() < 1e-6);
    assert_eq!(report.parameters[1].1, Value::Bool(false));
    assert_eq!(set.clip_name(Source::Stance), None);
}

/// The report's JSON is what `graph.state` answers, the same from a picture and from a
/// window's frame: the character, the machine, the layers with their six fields, the
/// parameters, the rate, the fading and the problems, and nothing else.
#[test]
fn the_report_s_json_is_what_graph_state_answers() {
    let (sk, set) = set_of(&machine());
    let mut locomotion = LocomotionState::default();
    let _ = locomotion.step_with(
        &set,
        &sk,
        &walking(1.6),
        &[("wounded", Value::Bool(true))],
        DT_TEST,
    );
    let report = locomotion.report(&set).unwrap();
    let json = report.to_json(EntityId(7));
    let mut keys: Vec<&str> = json
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "entity",
            "fading",
            "layers",
            "machine",
            "parameters",
            "problems",
            "rate",
        ],
        "the seven fields of the command's result, and no other"
    );
    assert_eq!(json["entity"], 7);
    assert_eq!(json["machine"], "limp");
    let layer = &json["layers"][0];
    assert_eq!(layer.as_object().unwrap().len(), 6, "{layer}");
    assert_eq!(layer["id"], "limp");
    assert_eq!(layer["name"], "limp");
    assert_eq!(layer["clip"], WALK);
    assert_eq!(layer["share"], 1.0);
    assert_eq!(layer["since_s"], 0.0);
    assert_eq!(
        layer["time_s"], 0.0,
        "entered on this step: its clock has not run"
    );
    assert_eq!(
        json["parameters"],
        serde_json::json!({"speed_mps": f64::from(1.6_f32), "wounded": true})
    );
    assert_eq!(json["fading"], serde_json::Value::Null);
    assert_eq!(json["problems"], serde_json::json!([]));
    near(
        json["rate"].as_f64().unwrap() as f32,
        1.6 / common::WALK_SPEED,
        "the rate",
    );
}
