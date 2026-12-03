//! Pack-declared actions and the engine's four (`docs/design/controls.md`, *A pack's own
//! actions*): the controls file declares them, round-trips them and refuses what is wrong
//! naming the field; a pack can never shadow an engine action; a declared action reaches the
//! simulation as input and state, is hashed only while on, is journaled and replayed, and a
//! trigger and an expression read it; `fire_mode`, `zero_up`, `zero_down`, `hold_breath` and
//! `flashlight` go through `sim.input` as the commands of an agent would.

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
use gamecraft_engine::controls::{Kind, Layer};
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Component, VarValue, World};
use serde_json::{Value, json};

const RADIO: &str = r#"{"gamecraft_controls": 1, "actions": [
    {"name": "radio_talk", "kind": "button", "label": "Talk on the radio", "group": "equipment",
     "bindings": [{"input": "KeyT"}]},
    {"name": "lean_axis", "kind": "axis", "label": "Lean", "bindings": [{"input": "PadLeftStickX"}]},
    {"name": "map_zoom", "kind": "relative", "label": "Zoom the map", "bindings": [
        {"input": "WheelUp", "scale": 1.0}]}],
    "bindings": {"reload": ["KeyR"]}}"#;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn hash(s: &mut Session) -> String {
    run(s, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_controls_file_declares_actions_which_round_trip_and_refuse_what_is_wrong() {
    let layer = Layer::parse(RADIO).unwrap();
    // A later layer binds a declared action knowing what it is; a button's binding on an axis
    // is refused as for the engine's.
    let user = Layer::parse_knowing(
        r#"{"gamecraft_controls": 1, "bindings": {"radio_talk": ["KeyY"],
        "lean_axis": [{"input": "PadRightStickX", "scale": -1.0}]}}"#,
        &|name| layer.declared(name).map(|d| d.kind),
    )
    .unwrap();
    assert_eq!(
        user.get("radio_talk").unwrap()[0].input,
        gamecraft_engine::controls::Input::KeyY
    );
    // ... and the rules of a binding are the engine's: a hold on an axis is refused.
    let bad = Layer::parse_knowing(
        r#"{"gamecraft_controls": 1, "bindings": {"lean_axis": [{"input": "KeyQ", "trigger": "hold"}]}}"#,
        &|name| layer.declared(name).map(|d| d.kind),
    )
    .unwrap_err();
    assert!(
        bad.contains("bindings.lean_axis") && bad.contains("is an axis"),
        "{bad}"
    );
    assert_eq!(layer.declares().len(), 3);
    assert_eq!(layer.declares()[0].name, "radio_talk");
    assert_eq!(layer.declares()[0].group, "equipment");
    assert_eq!(layer.declares()[2].kind, Kind::Relative);
    // The group defaults, and the file comes back the same.
    let plain = Layer::parse(
        r#"{"gamecraft_controls": 1, "actions": [{"name": "a", "kind": "button", "label": "A",
        "bindings": null}], "bindings": null}"#,
    )
    .unwrap();
    assert_eq!(plain.declares()[0].group, "other");
    assert_eq!(plain.get("a"), Some(&[][..]));
    for layer in [layer, plain] {
        let text = layer.to_text();
        let back = Layer::parse(&text).unwrap();
        assert_eq!(back, layer, "{text}");
        assert!(text.contains("\"gamecraft_controls\": 1"));
    }
    // Without the declaration the same name is unknown.
    let unknown =
        Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"radio_talk": ["KeyY"]}}"#)
            .unwrap_err();
    assert!(unknown.contains("unknown action `radio_talk`"), "{unknown}");
    // What is wrong is refused naming the field; nothing is taken from the file.
    for (text, needle) in [
        // An engine action cannot be declared again: a pack binds it.
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "jump", "kind": "button",
            "label": "Hop", "bindings": []}]}"#,
            "`actions[0].name` is `jump`: an engine action",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "Bad Name", "kind": "button",
            "label": "Hop", "bindings": []}]}"#,
            "`actions[0].name`",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "lever",
            "label": "Hop", "bindings": []}]}"#,
            "`actions[0].kind` `lever`",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "label": "Hop"}]}"#,
            "`actions[0].kind` is missing",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "button"}]}"#,
            "`actions[0].label`",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "button",
            "label": "Hop", "bindings": [], "colour": "red"}]}"#,
            "unknown key `colour`",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "button",
            "label": "Hop", "bindings": []}, {"name": "hop", "kind": "button", "label": "Hop",
            "bindings": []}]}"#,
            "`actions[1].name` is `hop`, declared twice",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "button",
            "label": "Hop", "bindings": []}], "bindings": {"hop": ["KeyH"]}}"#,
            "`bindings.hop`: `hop` is declared in `actions`",
        ),
        (
            r#"{"gamecraft_controls": 1, "actions": [{"name": "hop", "kind": "button",
            "label": "Hop", "bindings": [{"input": "KeyH", "scale": 2}]}]}"#,
            "`actions[0].bindings[0]`",
        ),
    ] {
        let why = Layer::parse(text).unwrap_err();
        assert!(why.contains(needle), "{text}: {why}");
    }
}

/// The example world, playing, with a launcher of three modes and three zero settings on the
/// Scout, a flashlight on it, and nothing else declared.
fn scout() -> Session {
    let mut s = Session::new(example_world());
    // A 5.56-like launcher without spread, a sight 6.5 cm over the bore, three modes and
    // three zero settings, starting on 200 m.
    let launcher = json!({"type": "launcher", "muzzle_velocity_mps": 922.0, "mass_kg": 0.004,
        "ballistic_coefficient": 135.0, "dispersion_mrad": 0.0, "rate_s": 0.1,
        "sight_height_m": 0.065, "zero_m": 200.0, "zeros_m": [100.0, 200.0, 300.0],
        "fire_modes": ["safe", "semi", "auto"]});
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Scout", "component": launcher}),
    );
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Scout", "component": {"type": "light", "intensity_cd": 300,
        "range_m": 20, "cone_deg": 40, "on": false}}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    s
}

fn character(s: &mut Session) -> Value {
    let state = run(s, "sim.state", json!({}));
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .cloned()
        .unwrap_or_else(|| panic!("no Scout in {state}"))
}

#[test]
fn a_pack_action_is_input_and_state_hashed_only_while_on_and_journaled() {
    let mut s = scout();
    let plain = hash(&mut s);
    // The record: a button on is 1; refused is a name that is not one, and a value that is
    // not a number.
    let got = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": true, "lean_axis": 0.5, "off": false}}),
    );
    assert_eq!(got["actions"], json!({"lean_axis": 0.5, "radio_talk": 1.0}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s);
    assert_eq!(
        c["actions"],
        json!({"lean_axis": 0.5, "radio_talk": 1.0}),
        "{c}"
    );
    let on = hash(&mut s);
    assert_ne!(on, plain, "an action on is state");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"Radio Talk": true}}),
        &["`actions.Radio Talk` is not an action's name"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": "loud"}}),
        &["`actions.radio_talk` must be true, false or a number"],
    );
    // Off: `{}` replaces the set, the state lists none, and the hash is the one of a world
    // that never had one (the same ticks).
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(character(&mut s).get("actions").is_none());
    // (another session that only ever set an empty set: the same ticks, the same input).
    let mut same = scout();
    run(
        &mut same,
        "sim.input",
        json!({"entity": "Scout", "actions": {}}),
    );
    run(&mut same, "sim.step", json!({"ticks": 2}));
    assert_eq!(
        hash(&mut s),
        hash(&mut same),
        "no action on: the hash of a world without"
    );
    // The journal records the input and replays it to the same hash.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": true}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 3}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": false}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let end = hash(&mut s);
    let journal = s.journal().unwrap();
    assert!(
        journal
            .entries
            .iter()
            .any(|e| e.command == "sim.input" && e.params["actions"]["radio_talk"] == json!(true))
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(replay.hash, end);
}

#[test]
fn a_trigger_fires_on_a_pack_action_and_an_expression_reads_it() {
    let mut s = scout();
    run(
        &mut s,
        "trigger.add",
        json!({"id": "radio-on", "once": false, "when": {"event": "action", "name": "radio_talk", "on": true},
                "do": [{"command": "var.set", "params": {"name": "said",
                "value": {"expr": "action($who, \"radio_talk\")"}}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "lean-set", "once": false, "when": {"event": "action", "name": "lean_axis"},
                "do": [{"command": "var.set", "params": {"name": "lean",
                "value": {"expr": "action($who, \"lean_axis\")"}}}]}),
    );
    run(&mut s, "var.set", json!({"name": "said", "value": 0}));
    run(&mut s, "var.set", json!({"name": "lean", "value": 0}));
    // A trigger that only counts a turn while the breath is held: an `if` over the breath.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "steady-shot", "once": false,
                "when": {"event": "action", "name": "radio_talk", "on": true},
                "if": {"expr": "action_went_on($who, \"radio_talk\") == 1"},
                "do": [{"command": "var.set", "params": {"name": "went_on", "value": 1}}]}),
    );
    run(&mut s, "var.set", json!({"name": "went_on", "value": 0}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": true, "lean_axis": 0.25}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let vars = |s: &Session, name: &str| s.current_world().vars[name].clone();
    assert_eq!(vars(&s, "said"), VarValue::Number(1.0));
    assert_eq!(vars(&s, "lean"), VarValue::Number(0.25));
    assert_eq!(vars(&s, "went_on"), VarValue::Number(1.0));
    // Off: the first trigger (on: true) does not fire, the second (any turn) sets the last
    // value, 0.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(vars(&s, "said"), VarValue::Number(1.0), "only the turn on");
    assert_eq!(vars(&s, "lean"), VarValue::Number(0.0));
    // A name that is no action's is refused.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "bad", "when": {"event": "action", "name": "Radio Talk"},
                "do": [{"command": "var.set", "params": {"name": "x", "value": 1}}]}),
        &["when.name", "Radio Talk"],
    );
    // A name that is no action's name is an error when the expression runs, said once in
    // the step's trigger errors.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "bad-name", "once": false,
                "when": {"event": "action", "name": "radio_talk"},
                "do": [{"command": "var.set", "params": {"name": "bad",
                "value": {"expr": "action_went_on($who, \"Radio Talk\")"}}}]}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": true}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let errors = state["trigger_errors"].as_array().unwrap();
    assert!(
        errors.iter().any(|e| e.to_string().contains("bad-name")
            && e.to_string()
                .contains("`Radio Talk` is not an action's name")),
        "{errors:?}"
    );
}

#[test]
fn the_four_engine_actions_go_through_sim_input() {
    let mut s = scout();
    let c = character(&mut s);
    assert_eq!(c["fire_mode"], "safe", "{c}");
    assert_eq!(c["zero_m"], 200.0);
    assert!(c.get("breath").is_none() && c["lamp_on"] == false, "{c}");
    // The mode: a press is one step, around the list.
    for mode in ["semi", "auto", "safe", "semi"] {
        run(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "fire_mode": true}),
        );
        run(&mut s, "sim.step", json!({"ticks": 1}));
        assert_eq!(character(&mut s)["fire_mode"], mode);
    }
    // The zero: one step a tick while `zero_adjust` is held.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(character(&mut s)["zero_m"], 300.0);
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        character(&mut s)["zero_m"],
        300.0,
        "no further than the end"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": -1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    assert_eq!(character(&mut s)["zero_m"], 100.0);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": 0}),
    );
    // `query.aim` aims with the elevation of the setting in use: between the first setting
    // and the last, the pitch it gives moves by the difference of the two elevations.
    let aim = |s: &mut Session| {
        run(
            s,
            "query.aim",
            json!({"from": "Scout", "to": [0.0, 1.5, -150.0]}),
        )["pitch_deg"]
            .as_f64()
            .unwrap()
    };
    let e = |zero_m: f64| gamecraft_sim::aim::zero_elevation_deg(922.0, 135.0, 0.065, zero_m);
    let at_100 = aim(&mut s);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": 0}),
    );
    assert_eq!(character(&mut s)["zero_m"], 300.0);
    let at_300 = aim(&mut s);
    assert!(
        ((at_100 - at_300) - (e(300.0) - e(100.0))).abs() < 1e-6,
        "the pitch moved {} for elevations {}",
        at_100 - at_300,
        e(300.0) - e(100.0)
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": -1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 2}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "zero_adjust": 0}),
    );
    assert_eq!(character(&mut s)["zero_m"], 100.0);
    // The breath: held while aiming it steadies within 0.3 s, is state while kept, and goes
    // when let go and recovered.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": true, "hold_breath": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = character(&mut s);
    assert!(
        (c["breath"]["spread"].as_f64().unwrap() - 0.9667).abs() < 1e-3,
        "{c}"
    );
    run(&mut s, "sim.step", json!({"ticks": 17}));
    let c = character(&mut s);
    assert!(
        (c["breath"]["spread"].as_f64().unwrap() - 0.4).abs() < 1e-9,
        "{c}"
    );
    assert!(c["breath"]["held_s"].as_f64().unwrap() >= 0.3 - 1e-9, "{c}");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "aiming": true, "hold_breath": false}),
    );
    for _ in 0..90 {
        run(&mut s, "sim.step", json!({"ticks": 10}));
        if character(&mut s).get("breath").is_none() {
            break;
        }
    }
    assert!(
        character(&mut s).get("breath").is_none(),
        "recovered: nothing kept"
    );
    // The flashlight: a press switches the light, `lamp_on` says so, and a trigger on the
    // `lamp` event sees the turn.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "lamp-seen", "once": false,
                "when": {"event": "lamp", "who": "Scout", "on": true},
                "do": [{"command": "var.set", "params": {"name": "lamp", "value": 1}}]}),
    );
    run(&mut s, "var.set", json!({"name": "lamp", "value": 0}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "flashlight": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(character(&mut s)["lamp_on"], true);
    assert_eq!(s.current_world().vars["lamp"], VarValue::Number(1.0));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    assert_eq!(
        character(&mut s)["lamp_on"],
        true,
        "the press is spent: held on changes no more"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "flashlight": false}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "flashlight": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        character(&mut s)["lamp_on"],
        false,
        "a new press switches it off"
    );
    // A launcher without modes: the press is clean and changes nothing.
    let mut plain = Session::new(example_world());
    run(&mut plain, "sim.start", json!({}));
    let got = run(
        &mut plain,
        "sim.input",
        json!({"entity": "Scout", "fire_mode": true, "zero_adjust": 1}),
    );
    assert_eq!(got["fire_mode"], true);
    run(&mut plain, "sim.step", json!({"ticks": 1}));
    assert!(character(&mut plain).get("fire_mode").is_none());
}

/// A light the document says is on, and one that says nothing of a cone: a point light.
#[test]
fn a_light_component_takes_a_cone_and_an_offset_and_refuses_what_is_out_of_range() {
    let mut s = Session::new(World::new("Lights", 1));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Post", "position": [0, 0, 0], "components": [
            {"type": "light", "cone_deg": 30, "offset_m": [0.0, 3.0, 0.0], "on": true}]}),
    );
    let light = s
        .document()
        .entities()
        .find(|e| e.name == "Post")
        .unwrap()
        .light()
        .unwrap()
        .clone();
    assert_eq!(light.cone_deg, Some(30.0));
    assert_eq!(light.offset_m, Some([0.0, 3.0, 0.0]));
    assert!(light.on);
    let got = run(&mut s, "entity.get", json!({"id": "Post"}));
    let component: Component =
        serde_json::from_value(got["components"][0].clone()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(component, Component::Light(light.clone()));
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "light", "cone_deg": 180}]}),
        &["light.cone_deg"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [0, 0, 0], "components": [
            {"type": "light", "offset_m": [0.0, 1001.0, 0.0]}]}),
        &["light.offset_m[1]"],
    );
}
