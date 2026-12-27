//! The host's `input.*` commands and where the controls come from: the engine's defaults, a
//! pack's `controls.json` and the user's own file (`docs/design/controls.md`).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, ask, err, execute, host, host_in, ok};
use gamecraft_automation::Host;
use gamecraft_engine::controls::{Device, Input, Layer};
use serde_json::{Value, json};
use std::fs;

/// The listing of one action in `input.actions`' answer.
fn find<'a>(listed: &'a Value, id: &str) -> &'a Value {
    listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed: {listed}"))
}

/// The inputs of the bindings of a listed action, in order.
fn inputs_of_action(listed: &Value) -> Vec<&str> {
    listed["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect()
}

/// The inputs of the bindings in a change's answer, in order.
fn inputs(change: &Value) -> Vec<&str> {
    change["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect()
}

#[test]
fn every_action_is_listed_with_its_default_bindings_and_the_commands_too() {
    let mut h = host();
    let listed = ok(&mut h, "input.actions", json!({}));
    let jump = find(&listed, "jump");
    assert_eq!(jump["label"], "Jump");
    assert_eq!(jump["group"], "movement");
    assert_eq!(jump["kind"], "button");
    assert_eq!(jump["output"], "input");
    assert_eq!(jump["source"], "default");
    let inputs: Vec<&str> = jump["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect();
    assert_eq!(inputs, ["Space", "PadSouth"]);
    assert_eq!(jump["bindings"][0]["source"], "default");
    let stance = find(&listed, "stance_adjust");
    assert_eq!(stance["kind"], "relative");
    assert_eq!(stance["bindings"], json!([]), "nothing binds it by default");
    // The plain wheel is the pace's by default: a step faster up, slower down, and nothing
    // else of the defaults is on it.
    let pace = find(&listed, "pace_adjust");
    assert_eq!(
        (
            pace["kind"].as_str().unwrap(),
            pace["group"].as_str().unwrap()
        ),
        ("relative", "movement")
    );
    let inputs: Vec<&str> = pace["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect();
    assert_eq!(inputs, ["WheelUp", "WheelDown"]);
    assert_eq!(pace["bindings"][0]["scale"], 1.0);
    assert_eq!(pace["bindings"][1]["scale"], -1.0);
    assert_eq!(
        ok(&mut h, "input.conflicts", json!({}))["conflicts"],
        json!([])
    );
    // The weapons a character carries: the next weapon on KeyQ, the slots on the number keys,
    // the previous weapon on nothing; each a press the simulation spends (`weapon` of
    // `sim.input`).
    let next = find(&listed, "weapon_switch");
    assert_eq!(
        (
            next["kind"].as_str().unwrap(),
            next["group"].as_str().unwrap(),
            next["output"].as_str().unwrap()
        ),
        ("button", "combat", "input")
    );
    assert_eq!(inputs_of_action(next), ["KeyQ"]);
    assert_eq!(find(&listed, "weapon_previous")["bindings"], json!([]));
    for (n, key) in (1..=8).zip([
        "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    ]) {
        let slot = find(&listed, &format!("weapon_slot_{n}"));
        assert_eq!(inputs_of_action(slot), [key], "slot {n}");
        assert_eq!(slot["output"], "input");
    }
    assert_eq!(find(&listed, "release")["output"], "window");
    assert!(listed["actions"].as_array().unwrap().len() >= 20);
    assert_eq!(listed["revision"], 0);
    // The commands are listed with the rest, enabled everywhere, with the scope of the host.
    let commands = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"filter": "input.", "brief": true}}),
    )["result"]
        .clone();
    let ids: Vec<&str> = commands["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "input.actions",
            "input.bind",
            "input.conflicts",
            "input.reset",
            "input.unbind"
        ]
    );
    assert!(
        commands["commands"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["enabled"] == true)
    );
    let one = ask(
        &mut h,
        json!({"id": 1, "method": "engine.commands", "params": {"id": "input.bind"}}),
    )["result"]
        .clone();
    assert_eq!(one["commands"][0]["scope"], "host");
    assert_eq!(one["commands"][0]["undoable"], false);
}

#[test]
fn bind_unbind_and_reset_change_the_users_layer_and_report_conflicts() {
    let mut h = host();
    // Binding E to lean_right takes it from interact, whose default gives way.
    let taken = ok(
        &mut h,
        "input.bind",
        json!({"action": "lean_right", "binding": "KeyE"}),
    );
    assert_eq!(taken["took_from"], json!(["interact"]));
    assert_eq!(taken["conflicts"], json!([]));
    // Shared, it conflicts with interact's default E: reported, and interact is bound still
    // (nothing is overwritten).
    let bound = ok(
        &mut h,
        "input.bind",
        json!({"action": "lean_right", "binding": {"input": "KeyE", "shared": true}}),
    );
    assert_eq!(bound["took_from"], json!([]));
    assert_eq!(bound["changed"], true);
    assert_eq!(bound["source"], "user");
    assert_eq!(bound["conflicts"][0]["input"], "KeyE");
    let ids: Vec<&str> = bound["conflicts"][0]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["lean_right", "interact"]);
    let conflicts = ok(&mut h, "input.conflicts", json!({}));
    assert_eq!(conflicts["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(conflicts["conflicts"][0]["modifiers"], json!([]));
    // Interact moves to F alone, as the user's choice: the conflict is gone.
    let moved = ok(
        &mut h,
        "input.bind",
        json!({"action": "interact", "binding": {"input": "KeyF"}, "replace": true}),
    );
    assert_eq!(inputs(&moved), ["KeyF"]);
    assert_eq!(moved["conflicts"], json!([]));
    assert_eq!(
        ok(&mut h, "input.conflicts", json!({}))["conflicts"],
        json!([])
    );
    // Reload is bound to nothing by default: R is added, T too; the same again changes
    // nothing; R comes off; then all; then reset gives the defaults back.
    ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyR"}),
    );
    let both = ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyT"}),
    );
    assert_eq!(inputs(&both), ["KeyR", "KeyT"]);
    let again = ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyT"}),
    );
    assert_eq!(again["changed"], false);
    let off = ok(
        &mut h,
        "input.unbind",
        json!({"action": "reload", "binding": "KeyR"}),
    );
    assert_eq!(inputs(&off), ["KeyT"]);
    // Reset: reload was the user's, and is the defaults' again (nothing, by default).
    let reset = ok(&mut h, "input.reset", json!({"action": "reload"}));
    assert_eq!(reset["reset"], json!(["reload"]));
    assert_eq!(reset["actions"][0]["source"], "default");
    assert_eq!(reset["actions"][0]["bindings"], json!([]));
    // Unbinding everything of an action the layers below bind to nothing changes nothing;
    // where they bind something (interact's F here), it leaves it bound to nothing.
    let none = ok(&mut h, "input.unbind", json!({"action": "reload"}));
    assert_eq!(none["changed"], false);
    ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyY"}),
    );
    let none = ok(&mut h, "input.unbind", json!({"action": "reload"}));
    assert_eq!(none["changed"], true);
    assert_eq!(none["bindings"], json!([]));
    assert_eq!(none["source"], "default");
    // Reset all: interact's F is gone too, and E is back.
    let all = ok(&mut h, "input.reset", json!({}));
    let reset: Vec<&str> = all["reset"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .collect();
    assert!(
        reset.contains(&"interact") && reset.contains(&"lean_right"),
        "{all}"
    );
    let after = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&after, "interact")["source"], "default");
    assert_eq!(
        inputs(find(&after, "interact")),
        ["KeyE", "KeyF", "PadWest"]
    );
    assert!(after["revision"].as_u64().unwrap() > 0);
}

#[test]
fn the_plain_wheel_bound_to_something_else_is_a_conflict_with_the_pace() {
    let mut h = host();
    // Reload on the plain wheel beside the pace, as a user may want it: reported against the
    // pace's default binding, and both stay bound (nothing is overwritten).
    let bound = ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": {"input": "WheelUp", "shared": true}}),
    );
    assert_eq!(bound["conflicts"].as_array().unwrap().len(), 1);
    let conflict = &bound["conflicts"][0];
    assert_eq!(conflict["input"], "WheelUp");
    assert_eq!(conflict["modifiers"], json!([]));
    let ids: Vec<&str> = conflict["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["pace_adjust", "reload"]);
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&listed, "pace_adjust")["source"], "default");
    assert_eq!(
        find(&listed, "pace_adjust")["bindings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The pace off the wheel: the conflict is gone, and it is bound to nothing.
    let off = ok(&mut h, "input.unbind", json!({"action": "pace_adjust"}));
    assert_eq!(off["changed"], true);
    assert_eq!(off["bindings"], json!([]));
    assert_eq!(
        ok(&mut h, "input.conflicts", json!({}))["conflicts"],
        json!([])
    );
    // The wheel down alone stays, and conflicts with nothing.
    let kept = ok(
        &mut h,
        "input.bind",
        json!({"action": "pace_adjust", "binding": "WheelDown", "replace": true}),
    );
    let inputs: Vec<&str> = kept["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["input"].as_str().unwrap())
        .collect();
    assert_eq!(inputs, ["WheelDown"]);
    assert_eq!(kept["conflicts"], json!([]));
}

#[test]
fn a_bad_action_input_or_trigger_is_an_error_that_names_it() {
    let mut h = host();
    let e = err(
        &mut h,
        "input.bind",
        json!({"action": "jmp", "binding": "KeyW"}),
    );
    assert!(
        e.starts_with("input.bind:") && e.contains("unknown action `jmp`; did you mean `jump`?"),
        "{e}"
    );
    let e = err(
        &mut h,
        "input.bind",
        json!({"action": "jump", "binding": "Spce"}),
    );
    assert!(
        e.contains("`binding`: unknown input `Spce`; did you mean `Space`?"),
        "{e}"
    );
    let e = err(
        &mut h,
        "input.bind",
        json!({"action": "jump", "binding": {"input": "KeyX", "trigger": "jerk"}}),
    );
    assert!(e.contains("`trigger` `jerk` is not known"), "{e}");
    let e = err(&mut h, "input.bind", json!({"action": "jump"}));
    assert!(e.contains("missing `binding`"), "{e}");
    let e = err(
        &mut h,
        "input.bind",
        json!({"action": "jump", "binding": "PadLeftStickX"}),
    );
    assert!(
        e.contains("`PadLeftStickX` is a stick and cannot be bound to `jump`"),
        "{e}"
    );
    let e = err(
        &mut h,
        "input.unbind",
        json!({"action": "reload", "binding": "KeyR"}),
    );
    assert!(
        e.contains("`reload` has no binding of `KeyR`; it has no binding"),
        "{e}"
    );
    let e = err(&mut h, "input.reset", json!({"action": "x"}));
    assert!(e.contains("unknown action `x`"), "{e}");
    // The map did not move.
    assert_eq!(h.controls().revision(), 0);
}

/// A pack's rules hold: `input.actions` lists the rule of the pack's `controls.json`. Before
/// the fix the packs' files were merged without their rules, so the list was empty.
#[test]
fn a_packs_controls_rules_hold() {
    let dir = TempDir::new("controls-pack-rules");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    let root = dir.path().join("game");
    fs::write(
        root.join("controls.json"),
        r#"{"gamecraft_controls": 1, "rules": [{"while": "aiming", "action": "run", "means": "hold_breath"}]}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(opened["warnings"], json!([]), "{opened}");
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(
        listed["rules"],
        json!([{"while": "aiming", "action": "run", "means": "hold_breath"}]),
        "{listed}"
    );
}

#[test]
fn a_packs_controls_json_is_the_pack_layer_and_a_bad_one_a_warning() {
    let dir = TempDir::new("controls-pack");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    let root = dir.path().join("game");
    fs::write(
        root.join("controls.json"),
        r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"], "jump": []}}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(opened["warnings"], json!([]), "{opened}");
    let listed = ok(&mut h, "input.actions", json!({}));
    let reload = find(&listed, "reload");
    assert_eq!(reload["source"], "pack");
    assert_eq!(inputs(reload), ["KeyR"]);
    assert_eq!(reload["bindings"][0]["source"], "pack");
    assert_eq!(find(&listed, "jump")["bindings"], json!([]));
    assert_eq!(find(&listed, "fire")["source"], "default");
    // The user adds T to reload: the pack's R stays, in the user's list now.
    let added = ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyT"}),
    );
    assert_eq!(inputs(&added), ["KeyR", "KeyT"]);
    assert_eq!(added["source"], "user");
    // A file with an error: nothing of it is taken, the defaults are for its actions, and
    // the answer says why.
    fs::write(
        root.join("controls.json"),
        r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"], "jmp": []}}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    let warnings = opened["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{opened}");
    let warning = warnings[0].as_str().unwrap();
    assert!(
        warning.contains("the pack `game` has a controls.json that is not used")
            && warning.contains("unknown action `jmp`; did you mean `jump`?"),
        "{warning}"
    );
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&listed, "jump")["source"], "default");
    // A world without a pack: the pack layer is gone; the user's overrides stay.
    ok(&mut h, "file.new", json!({"name": "Other"}));
    let listed = ok(&mut h, "input.actions", json!({}));
    let reload = find(&listed, "reload");
    assert_eq!(reload["source"], "user");
    assert_eq!(inputs(reload), ["KeyR", "KeyT"]);
    ok(&mut h, "input.reset", json!({}));
    assert_eq!(
        find(&ok(&mut h, "input.actions", json!({})), "reload")["source"],
        "default"
    );
}

/// A world file opened with a pack has the pack's `controls.json` from the first open,
/// whether `file.open` names the pack or it is the host's own (a command line's `--pack
/// DIR`): before the fix the layer was cleared again right after it was set, on a host's
/// first file, so only a project got its keys. A world file without a pack, opened after one
/// with, has none of the pack's.
#[test]
fn a_world_file_opened_with_its_pack_has_the_packs_controls_from_the_first_open() {
    let dir = TempDir::new("controls-file-pack");
    let mut made = host_in(&dir);
    ok(&mut made, "file.new", json!({"name": "Loose", "seed": 5}));
    ok(&mut made, "file.save", json!({"path": "loose.gamecraft"}));
    ok(
        &mut made,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    fs::write(
        dir.path().join("game/controls.json"),
        r#"{"gamecraft_controls": 1, "bindings": {"reload": ["KeyR"], "jump": []}}"#,
    )
    .unwrap();

    // Named by the open.
    let mut h = host_in(&dir);
    let opened = ok(
        &mut h,
        "file.open",
        json!({"path": "loose.gamecraft", "pack": "game"}),
    );
    assert_eq!(opened["pack"]["found"], "given", "{opened}");
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&listed, "reload")["source"], "pack", "{listed}");
    assert_eq!(inputs(find(&listed, "reload")), ["KeyR"]);
    assert_eq!(find(&listed, "reload")["bindings"][0]["source"], "pack");
    assert_eq!(find(&listed, "jump")["bindings"], json!([]));
    assert_eq!(find(&listed, "fire")["source"], "default");

    // The host's own pack, as a server's `--pack DIR` is: a fresh host, its first file.
    let mut h = host_in(&dir).with_pack(dir.path().join("game"));
    let opened = ok(&mut h, "file.open", json!({"path": "loose.gamecraft"}));
    assert_eq!(opened["pack"]["found"], "default", "{opened}");
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&listed, "reload")["source"], "pack", "{listed}");
    assert_eq!(inputs(find(&listed, "reload")), ["KeyR"]);
    assert_eq!(find(&listed, "jump")["bindings"], json!([]), "{listed}");

    // The same file without the pack: none of the pack's keys stay.
    ok(
        &mut h,
        "file.open",
        json!({"path": "loose.gamecraft", "pack": null}),
    );
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(find(&listed, "reload")["source"], "default", "{listed}");
    assert_ne!(inputs(find(&listed, "reload")), ["KeyR"]);
    assert_eq!(find(&listed, "jump")["source"], "default", "{listed}");
}

#[test]
fn the_users_file_round_trips_and_a_bad_one_keeps_the_defaults() {
    let dir = TempDir::new("controls-user");
    let config = dir.path().join("config");
    let file = gamecraft_automation::user_controls_file(&config);
    assert!(
        file.ends_with("gamecraft/controls.json"),
        "{}",
        file.display()
    );
    let mut h = host();
    ok(
        &mut h,
        "input.bind",
        json!({"action": "reload", "binding": "KeyR"}),
    );
    ok(
        &mut h,
        "input.bind",
        json!({"action": "interact", "binding": {"input": "KeyF"}, "replace": true}),
    );
    h.write_user_controls(&file).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("\"gamecraft_controls\": 1"), "{text}");
    assert!(text.contains("\"KeyF\""), "{text}");
    // A new host reads it back: the same overrides, the user's.
    let mut other = host();
    assert_eq!(other.read_user_controls(&file), None);
    let listed = ok(&mut other, "input.actions", json!({}));
    assert_eq!(inputs(find(&listed, "reload")), ["KeyR"]);
    assert_eq!(find(&listed, "reload")["source"], "user");
    assert_eq!(inputs(find(&listed, "interact")), ["KeyF"]);
    assert_eq!(
        other.user_controls_text(),
        text,
        "what was read is what is written"
    );
    // An empty layer removes the file; a missing file is no problem.
    ok(&mut other, "input.reset", json!({}));
    other.write_user_controls(&file).unwrap();
    assert!(!file.exists());
    assert_eq!(other.read_user_controls(&file), None);
    // A file that cannot be used: told once, and the defaults stand.
    fs::write(
        &file,
        "{\"gamecraft_controls\": 1, \"bindings\": {\"jmp\": []}}",
    )
    .unwrap();
    let warning = other.read_user_controls(&file).unwrap();
    assert!(
        warning.contains("is not used") && warning.contains("unknown action `jmp`"),
        "{warning}"
    );
    let listed = ok(&mut other, "input.actions", json!({}));
    assert_eq!(find(&listed, "reload")["source"], "default");
    // A file over the cap is not read at all.
    let big = dir.path().join("big.json");
    fs::write(&big, "x".repeat(1024 * 1024 + 1)).unwrap();
    let warning = other.read_user_controls(&big).unwrap();
    assert!(warning.contains("bytes, over the"), "{warning}");
    // The config folder is found, or honestly not (this test does not depend on the machine).
    let _ = gamecraft_automation::config_dir();
}

#[test]
fn a_pack_declares_its_own_actions_which_are_listed_bound_and_rebound_as_the_engines() {
    let dir = TempDir::new("controls-declared");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game", "seed": 3}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    let root = dir.path().join("game");
    fs::write(
        root.join("controls.json"),
        r#"{"gamecraft_controls": 1, "actions": [
            {"name": "radio_talk", "kind": "button", "label": "Talk on the radio",
             "group": "equipment", "bindings": [{"input": "KeyT"}]},
            {"name": "lean_axis", "kind": "axis", "label": "Lean", "bindings": [
                {"input": "PadLeftStickX"}]}],
         "bindings": {"reload": ["KeyR"]}}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(opened["warnings"], json!([]), "{opened}");
    let listed = ok(&mut h, "input.actions", json!({}));
    let radio = find(&listed, "radio_talk");
    assert_eq!(radio["owner"], "pack");
    assert_eq!(radio["label"], "Talk on the radio");
    assert_eq!(radio["group"], "equipment");
    assert_eq!(radio["kind"], "button");
    assert_eq!(radio["output"], "input");
    assert_eq!(inputs(radio), ["KeyT"]);
    let lean = find(&listed, "lean_axis");
    assert_eq!(lean["owner"], "pack");
    assert_eq!(lean["kind"], "axis");
    assert_eq!(find(&listed, "jump")["owner"], "engine");
    // The engine's actions come first, then the declared ones.
    let ids: Vec<&str> = listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap())
        .collect();
    let jump = ids.iter().position(|id| *id == "jump").unwrap();
    let radio = ids.iter().position(|id| *id == "radio_talk").unwrap();
    assert!(jump < radio, "{ids:?}");
    // The user binds and unbinds a pack's action as any other, and the pack layer stays.
    let added = ok(
        &mut h,
        "input.bind",
        json!({"action": "radio_talk", "binding": "KeyY"}),
    );
    assert_eq!(inputs(&added), ["KeyT", "KeyY"]);
    assert_eq!(added["source"], "user");
    let why = err(
        &mut h,
        "input.bind",
        json!({"action": "radio_talk", "binding": {"input": "KeyU", "scale": 2}}),
    );
    assert!(why.contains("`binding`") && why.contains("scale"), "{why}");
    // The user's own file, read by another host of the same pack: it rebinds the pack's
    // action, knowing what it is from the pack's declaration.
    let file = dir.path().join("user.json");
    fs::write(
        &file,
        r#"{"gamecraft_controls": 1, "bindings": {"radio_talk": [{"input": "KeyU", "trigger": "hold"}]}}"#,
    )
    .unwrap();
    assert_eq!(h.read_user_controls(&file), None);
    let listed = ok(&mut h, "input.actions", json!({}));
    assert_eq!(inputs(find(&listed, "radio_talk")), ["KeyU"]);
    assert_eq!(
        find(&listed, "radio_talk")["bindings"][0]["trigger"],
        "hold"
    );
    // Without the pack's declaration the same file names an unknown action.
    let mut bare = host();
    let warning = bare.read_user_controls(&file).unwrap();
    assert!(warning.contains("unknown action `radio_talk`"), "{warning}");
    ok(&mut h, "input.reset", json!({"action": "radio_talk"}));
    assert_eq!(
        inputs(find(&ok(&mut h, "input.actions", json!({})), "radio_talk")),
        ["KeyT"]
    );
    // A declaration that shadows an engine action, or names a bad kind, is not used: the
    // warning names the field.
    for (bad, needle) in [
        (
            r#"{"name": "jump", "kind": "button", "label": "Hop", "bindings": []}"#,
            "`actions[0].name` is `jump`: an engine action",
        ),
        (
            r#"{"name": "radio_talk", "kind": "lever", "label": "Talk", "bindings": []}"#,
            "`actions[0].kind`",
        ),
        (
            r#"{"name": "radio_talk", "kind": "button", "label": "Talk", "bindings": [], "colour": "red"}"#,
            "`actions[0]`",
        ),
    ] {
        fs::write(
            root.join("controls.json"),
            format!(r#"{{"gamecraft_controls": 1, "actions": [{bad}], "bindings": {{}}}}"#),
        )
        .unwrap();
        let opened = ok(&mut h, "project.open", json!({"path": "game"}));
        let warnings = opened["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{opened}");
        assert!(warnings[0].as_str().unwrap().contains(needle), "{opened}");
    }
}

/// The keys picked in the table below, one for a device, and a notch of the wheel (a key no
/// shipped button has without Ctrl). No controls ships with them (F4, the middle button, the
/// pad's Mode button and the plain wheel for a button), so a pick takes no key from another
/// action and what comes of it is the pick alone.
const PICKS: [(&str, &str); 4] = [
    ("F4", "keyboard"),
    ("MouseMiddle", "mouse"),
    ("PadMode", "pad"),
    ("WheelUp", "wheel"),
];

/// A pack's controls as Courier's are (`examples/courier/project/controls.json`): the crouch
/// is a toggle, on the keyboard and on the pad.
const CROUCH_TOGGLE: &str = r#"{"gamecraft_controls": 1, "bindings": {"crouch": [
    {"input": "KeyC", "trigger": "toggle"}, {"input": "PadNorth", "trigger": "toggle"}]}}"#;

/// The bindings of a listed action as the table writes them: `C toggle`, `ctrl+KeyM press`,
/// `KeyS -1 press`; nothing bound is a dash.
fn written(bindings: &[Value]) -> String {
    if bindings.is_empty() {
        return "—".to_owned();
    }
    bindings
        .iter()
        .map(|b| {
            let mut text: String = b["modifiers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str())
                .map(|name| format!("{name}+"))
                .collect();
            text.push_str(b["input"].as_str().unwrap());
            if let Some(scale) = b["scale"].as_f64().filter(|s| *s != 1.0) {
                text.push_str(&format!(" {scale}"));
            }
            format!("{text} {}", b["trigger"].as_str().unwrap_or("press"))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The way the action had where a pick is made: the trigger of its first binding on the key's
/// device, else of its first binding anywhere, else a press.
fn the_way_it_had(shipped: &[Value], key: &str) -> String {
    let device = Input::parse(key).map(|i| i.device());
    let way = shipped
        .iter()
        .find(|b| {
            Input::parse(b["input"].as_str().unwrap()).is_some_and(|i| Some(i.device()) == device)
        })
        .or_else(|| shipped.first())
        .and_then(|b| b["trigger"].as_str())
        .unwrap_or("press")
        .to_owned();
    // The wheel has no length: a notch can never be a hold or a long press, so what is kept
    // there is what a notch can do (`ActionMap::kept_trigger`).
    if key == "WheelUp" && matches!(way.as_str(), "hold" | "long_press") {
        let stays_on = shipped.iter().any(|b| {
            matches!(
                b["trigger"].as_str(),
                Some("click" | "toggle" | "double_tap")
            )
        });
        return if stays_on { "toggle" } else { "press" }.to_owned();
    }
    way
}

/// Whether two inputs are held by the same hands: for a pick the keyboard and the mouse are
/// one device (a player has both on the desk: `fire` on MouseLeft picked to a key must not stay
/// on the mouse too), the pad is the other.
fn same_side(a: Input, b: Input) -> bool {
    let pad = |i: Input| i.device() == Device::Pad;
    pad(a) == pad(b)
}

/// The side a picked key takes on an axis: the scale of the first binding on its own device
/// (the plus key for the action's plus key: W is +1 and S is -1, and the first is W), else 1.
/// A pick names an action, never a key, so it can only take the side the row names first.
fn the_side_it_keeps(shipped: &[Value], key: &str) -> f64 {
    let picked = Input::parse(key).unwrap();
    shipped
        .iter()
        .filter(|b| {
            let input = Input::parse(b["input"].as_str().unwrap()).unwrap();
            same_side(input, picked)
        })
        .find_map(|b| b["scale"].as_f64())
        .unwrap_or(1.0)
}

/// What one walk of the controls found: the table's lines, a line for every pick or reset that
/// changed more than the key, and how many actions were walked.
struct Walk {
    lines: Vec<String>,
    faults: Vec<String>,
    bound: usize,
    unbound: usize,
}

impl Walk {
    /// The table, in Markdown.
    fn table(&self) -> String {
        let mut head = String::from("| action | as shipped |");
        for (key, device) in PICKS {
            head.push_str(&format!(" `{key}` picked ({device}) |"));
        }
        head.push_str(" after a reset |\n|---|---|");
        for _ in PICKS {
            head.push_str("---|");
        }
        head.push_str("---|\n");
        head.push_str(&self.lines.join("\n"));
        head.push_str(&format!(
            "\n\n{} actions are bound as shipped; {} are bound to nothing (a pick gives them a \
             press: there is no way to keep).",
            self.bound, self.unbound
        ));
        head
    }
}

/// How a key is picked: by the list (`ui.act` rebind with the key, what the window's press
/// while it waits comes to); by command as a pick (`input.bind` with `replace: "device"`, what
/// the list sends); or by command as "the only binding" (`replace: true`), which is not a
/// pick: it is asked to do what it says, one key on every device.
#[derive(Clone, Copy, Debug)]
enum Road {
    List,
    Pick,
    Only,
}

impl Road {
    /// Whether this road is a pick: the other devices' bindings must stand.
    fn is_a_pick(self) -> bool {
        matches!(self, Road::List | Road::Pick)
    }
}

/// Picks `key` for `id` on `road`; the bindings the map has for the action after it, or the
/// refusal's words.
fn pick(h: &mut Host, road: Road, id: &str, key: &str) -> Result<Vec<Value>, String> {
    let reply = match road {
        Road::Only => execute(
            h,
            "input.bind",
            json!({"action": id, "binding": key, "replace": true}),
        ),
        Road::Pick => execute(
            h,
            "input.bind",
            json!({"action": id, "binding": key, "replace": "device"}),
        ),
        Road::List => {
            ok(h, "ui.open", json!({"menu": "pause"}));
            let answer = ok(
                h,
                "ui.act",
                json!({"op": "rebind", "action": id, "key": key, "take": true}),
            );
            // The list's refusal is the menu's: the `input.bind` it sent came back refused,
            // and nothing was bound.
            for sent in answer["sent"].as_array().into_iter().flatten() {
                if sent["ok"] != json!(true) {
                    return Err(sent["error"].as_str().unwrap_or("").to_owned());
                }
            }
            return Ok(find(&ok(h, "input.actions", json!({})), id)["bindings"]
                .as_array()
                .cloned()
                .unwrap_or_default());
        }
    };
    if reply["ok"] != json!(true) {
        return Err(reply["error"].as_str().unwrap_or("").to_owned());
    }
    Ok(reply["result"]["bindings"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// Walks every action the listing shows, as a key is picked for it on `road`: what each is
/// bound to as it ships; after a pick of each key of [`PICKS`], each pick from the shipped
/// bindings; and after a reset. Of every pick it asks the invariant: **after any pick, every
/// binding the action had before still stands, to the letter, but for the keys of the pick's
/// own side on its own hands** (a key picked for walking forward takes W's place); a key of
/// the axis's other side, picked, swaps sides with them; a stick or the mouse's motion, which
/// give both sides, are never replaced by a key. And the picked key is there with the way
/// ([`the_way_it_had`]) and the side ([`the_side_it_keeps`]) the action had. On the `Only`
/// road the picked key is the action's only binding, as `replace: true` says. The listing's
/// order.
fn walk(h: &mut Host, road: Road) -> Walk {
    let listed = ok(h, "input.actions", json!({}));
    let mut walk = Walk {
        lines: Vec::new(),
        faults: Vec::new(),
        bound: 0,
        unbound: 0,
    };
    for action in listed["actions"].as_array().into_iter().flatten() {
        let id = action["id"].as_str().unwrap();
        let shipped = action["bindings"].as_array().cloned().unwrap_or_default();
        if shipped.is_empty() {
            walk.unbound += 1;
            continue;
        }
        walk.bound += 1;
        // The keys picked for it: the four of the table, then **the action's own keys** (a
        // pick of the key of an axis's other side must swap, not cancel), walked with the
        // same checks but shown in no cell.
        let own: Vec<String> = shipped
            .iter()
            .filter_map(|b| b["input"].as_str().map(str::to_owned))
            .filter(|k| !PICKS.iter().any(|(p, _)| p == k))
            .collect();
        let mut cells = Vec::new();
        let mut tries: Vec<(String, bool)> =
            PICKS.iter().map(|(k, _)| ((*k).to_owned(), true)).collect();
        tries.extend(own.into_iter().map(|k| (k, false)));
        for (key, shown) in tries {
            ok(h, "input.reset", json!({}));
            let after = match pick(h, road, id, &key) {
                Ok(after) => after,
                Err(why) => {
                    let kept = why
                        .split("which is ")
                        .nth(1)
                        .unwrap_or(&why)
                        .split(':')
                        .next()
                        .unwrap_or(&why);
                    if shown {
                        cells.push(format!("refused: {kept}"));
                    }
                    continue;
                }
            };
            let text = written(after.as_slice());
            if shown {
                cells.push(text.clone());
            }
            let picked = Input::parse(&key).unwrap();
            let way = the_way_it_had(&shipped, &key);
            // A pick keeps the way and the side the action had; `replace: true` is as
            // written: a press, and the scale of the binding as it was sent (1).
            let (way, side) = if road.is_a_pick() {
                (way, the_side_it_keeps(&shipped, &key))
            } else {
                ("press".to_owned(), 1.0)
            };
            let mine = after
                .iter()
                .find(|b| b["input"] == json!(key))
                .cloned()
                .unwrap_or(Value::Null);
            let scale = mine["scale"].as_f64().unwrap_or(1.0);
            let picks_right = mine["trigger"] == json!(way) && (scale - side).abs() <= 1e-9;
            if !picks_right {
                walk.faults.push(format!(
                    "{road:?}: {id}: a pick of `{key}` left it `{}`; wanted the way `{way}` and \
                     the side `{side}`",
                    written(std::slice::from_ref(&mine))
                ));
            }
            // **The invariant**: after a pick, every binding the action had before still
            // stands, to the letter, but for the keys of the pick's own side on the pick's own
            // hands, which it replaced; and the pick's own key, if the action had it on the
            // other side, swapped sides with the keys of the side it took. So every side an
            // axis had still has an input on the same hands, and a stick or the mouse's motion
            // (which give both sides) are never replaced by a key. `replace: true` says the
            // picked key is the action's only binding, on every device, and does it.
            let picks_of = |b: &Value| {
                Input::parse(b["input"].as_str().unwrap())
                    .is_some_and(|input| same_side(input, picked))
            };
            let gives_both = |b: &Value| {
                Input::parse(b["input"].as_str().unwrap()).is_some_and(|input| {
                    matches!(
                        input.kind(),
                        gamecraft_engine::controls::InputKind::Stick
                            | gamecraft_engine::controls::InputKind::Motion
                    )
                })
            };
            let scale_of = |b: &Value| b["scale"].as_f64().unwrap_or(1.0);
            let same_binding = |a: &Value, b: &Value| {
                a["input"] == b["input"]
                    && a["modifiers"] == b["modifiers"]
                    && a["trigger"] == b["trigger"]
                    && (scale_of(a) - scale_of(b)).abs() <= 1e-9
            };
            // The pick is of a shape too: a stick or the mouse's motion gives both sides, a key
            // or a button one. What it replaces is of its own shape: a key never takes the
            // stick, a stick never takes the keys.
            let pick_gives_both = gives_both(&mine);
            let swapped = shipped
                .iter()
                .any(|b| b["input"] == json!(key) && scale_of(b) * side < 0.0);
            let mut owed: Vec<Value> = Vec::new();
            for b in &shipped {
                let replaced = road.is_a_pick()
                    && picks_of(b)
                    && gives_both(b) == pick_gives_both
                    && (swapped || scale_of(b) * side > 0.0 || b["input"] == json!(key));
                if !replaced {
                    owed.push(b.clone());
                }
            }
            if swapped {
                for b in &shipped {
                    if picks_of(b)
                        && !gives_both(b)
                        && b["input"] != json!(key)
                        && scale_of(b) * side > 0.0
                    {
                        let mut b = b.clone();
                        b["scale"] = json!(-scale_of(&b));
                        owed.push(b);
                    }
                }
            }
            let stands: Vec<Value> = after
                .iter()
                .filter(|b| !(b["input"] == json!(key)))
                .cloned()
                .collect();
            let want = written(owed.as_slice());
            let got = written(stands.as_slice());
            let others_are_right = if road.is_a_pick() {
                owed.iter()
                    .all(|o| stands.iter().any(|s| same_binding(o, s)))
            } else {
                stands.is_empty()
            };
            if !others_are_right {
                let owed_words = if road.is_a_pick() {
                    format!("it had `{want}` and must keep it")
                } else {
                    "it says the picked key is the only binding".to_owned()
                };
                walk.faults.push(format!(
                    "{road:?}: {id}: a pick of `{key}` left `{got}` standing; {owed_words}"
                ));
            }
        }
        ok(h, "input.reset", json!({"action": id}));
        let now = find(&ok(h, "input.actions", json!({})), id)["bindings"].clone();
        let reset = written(now.as_array().map_or(&[], Vec::as_slice));
        if reset != written(&shipped) {
            walk.faults.push(format!(
                "{road:?}: {id}: after a reset `{reset}`; as shipped it was `{}`",
                written(&shipped)
            ));
        }
        walk.lines.push(format!(
            "| `{id}` | {} | {} | {reset} |",
            written(&shipped),
            cells.join(" | ")
        ));
    }
    walk
}

/// The table of a picked key: for every action the list shows, on the keyboard, the mouse, the
/// pad and the wheel, what it is bound to as it ships and after a key is picked for it there,
/// over the engine's defaults and over a pack that toggles the crouch, **on both roads**: the
/// list's own pick and the command's. **The pick changes the key, never the trigger**
/// (`docs/design/controls.md`, *A pick keeps the way*), and **a key picked for one device leaves
/// the other devices alone** (*A pick keeps the other device's keys*): every binding of the
/// other device stands to the letter. Until 2026-12-27 a pick made the action a plain press and
/// its picked key its only one on every device: who picked another key for Crouch lost the
/// pad's button, and a forward key picked took backward away.
#[test]
fn a_key_picked_for_one_device_keeps_the_way_and_leaves_the_other_devices_alone() {
    let mut faults = Vec::new();
    for road in [Road::List, Road::Pick, Road::Only] {
        let mut h = host();
        let engine = walk(&mut h, road);
        println!("## The engine's defaults, {road:?}\n{}", engine.table());
        faults.extend(engine.faults);
        let mut pack = host();
        pack.controls_mut()
            .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
        let pack_walk = walk(&mut pack, road);
        println!(
            "## A pack that toggles the crouch, {road:?}\n{}",
            pack_walk.table()
        );
        faults.extend(pack_walk.faults);
    }
    assert!(
        faults.is_empty(),
        "a pick changed more than the key:\n{}",
        faults.join("\n")
    );
}

/// How a listed action is bound now, as the table writes it.
fn bound_now(h: &mut Host, id: &str) -> String {
    let listed = ok(h, "input.actions", json!({}));
    let bindings = find(&listed, id)["bindings"].as_array().unwrap();
    written(bindings.as_slice())
}

/// The controls list's own pick (`ui.act` rebind, then the key pressed while it waits), over
/// a pack that toggles the crouch: F4 picked on the keyboard and the pad's Mode button picked
/// on the pad toggle still. **A key picked for one device leaves the other alone**: F4 picked,
/// the pad's north button stays, and the pad's Mode button picked, F4 stays (before
/// 2026-12-27 each pick threw the other device's key away). The pick undone (`cancel_rebind`,
/// what Escape does in the window) binds nothing, and a reset gives the pack's keys again.
#[test]
fn a_key_picked_in_the_list_keeps_the_way_and_a_pick_undone_binds_nothing() {
    let mut h = host();
    h.controls_mut()
        .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    ok(
        &mut h,
        "ui.act",
        json!({"op": "rebind", "action": "crouch"}),
    );
    let sent = h.press_for_rebind("F4").expect("the menu waits for a key");
    assert_eq!(sent["ok"], json!(true), "{sent}");
    assert_eq!(
        sent["result"]["bindings"][0]["trigger"],
        json!("toggle"),
        "{sent}"
    );
    assert_eq!(
        h.controls().user().to_json()["bindings"]["crouch"],
        json!([
            {"input": "F4", "modifiers": [], "trigger": "toggle"},
            {"input": "PadNorth", "modifiers": [], "trigger": "toggle"}
        ]),
        "what the player's file holds: the picked key in the C's place, then the pad's"
    );
    ok(
        &mut h,
        "ui.act",
        json!({"op": "rebind", "action": "crouch"}),
    );
    let sent = h
        .press_for_rebind("PadMode")
        .expect("the menu waits for a key");
    assert_eq!(
        sent["result"]["bindings"][0]["trigger"],
        json!("toggle"),
        "{sent}"
    );
    assert_eq!(bound_now(&mut h, "crouch"), "F4 toggle, PadMode toggle");
    // Undone: the wait is called off, the next key is nobody's pick, and nothing moved.
    ok(
        &mut h,
        "ui.act",
        json!({"op": "rebind", "action": "crouch"}),
    );
    ok(&mut h, "ui.act", json!({"op": "cancel_rebind"}));
    assert_eq!(h.press_for_rebind("F3"), None);
    assert_eq!(bound_now(&mut h, "crouch"), "F4 toggle, PadMode toggle");
    // A reset: the pack's keys, with the pack's way.
    ok(&mut h, "input.reset", json!({"action": "crouch"}));
    assert_eq!(bound_now(&mut h, "crouch"), "KeyC toggle, PadNorth toggle");
}

/// What a person or a pack writes out in full still wins, by command: a binding that names
/// its trigger gets it, a `press` included, with `replace` or added; one that names none is a
/// plain press when it is added **and with `replace: true`**, which is the action's only
/// binding as written; the way the action had is kept by `replace: "device"` alone, the pick
/// the controls list sends.
#[test]
fn by_command_a_named_trigger_wins_and_only_a_pick_keeps_the_way() {
    let mut h = host();
    h.controls_mut()
        .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
    let change = ok(
        &mut h,
        "input.bind",
        json!({"action": "crouch", "binding": {"input": "KeyC", "trigger": "press"}, "replace": true}),
    );
    assert_eq!(inputs(&change), ["KeyC"]);
    assert_eq!(change["bindings"][0]["trigger"], json!("press"), "{change}");
    // Added, naming none: a press beside the pack's ways.
    ok(&mut h, "input.reset", json!({"action": "crouch"}));
    let change = ok(
        &mut h,
        "input.bind",
        json!({"action": "crouch", "binding": "F4"}),
    );
    assert_eq!(inputs(&change), ["KeyC", "PadNorth", "F4"]);
    assert_eq!(change["bindings"][2]["trigger"], json!("press"), "{change}");
    assert_eq!(
        change["bindings"][0]["trigger"],
        json!("toggle"),
        "{change}"
    );
    // With `replace: true`, naming none (the short form or an object): as written, a press,
    // and the action's only key on every device: the pad's goes.
    for binding in [
        json!("F4"),
        json!({"input": "F4"}),
        json!({"input": "F4", "shared": true}),
    ] {
        let change = ok(
            &mut h,
            "input.bind",
            json!({"action": "crouch", "binding": binding, "replace": true}),
        );
        assert_eq!(inputs(&change), ["F4"]);
        assert_eq!(change["bindings"][0]["trigger"], json!("press"), "{change}");
    }
    // With `replace: "device"`, naming none: the way the action had, and the other device's
    // key stands. From the pack's keys again (the loop above left F4 alone), each time: the
    // short form or an object, `shared` or not.
    for binding in [
        json!("F4"),
        json!({"input": "F4"}),
        json!({"input": "F4", "shared": true}),
    ] {
        ok(&mut h, "input.reset", json!({"action": "crouch"}));
        let change = ok(
            &mut h,
            "input.bind",
            json!({"action": "crouch", "binding": binding, "replace": "device"}),
        );
        assert_eq!(
            inputs(&change),
            ["F4", "PadNorth"],
            "the key in the C's place"
        );
        assert_eq!(
            change["bindings"][0]["trigger"],
            json!("toggle"),
            "{change}"
        );
        assert_eq!(
            change["bindings"][1]["trigger"],
            json!("toggle"),
            "{change}"
        );
    }
}

/// A controls file saved before 2026-12-27 is read as it was written: the plain binding the
/// list wrote then for a toggle action is a press still, on every later read, for that is what
/// the player saved; a file that names a trigger keeps it. What a pick writes now is read back
/// the same.
#[test]
fn a_controls_file_saved_before_the_pick_kept_the_way_is_read_as_it_was_written() {
    let dir = TempDir::new("controls-old-file");
    let file = dir.path().join("user.json");
    let mut h = host();
    h.controls_mut()
        .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
    // The old pick's file: a plain binding where the pack toggles.
    fs::write(
        &file,
        r#"{"gamecraft_controls": 1, "bindings": {"crouch": ["F4"], "aim": ["F3"]}}"#,
    )
    .unwrap();
    assert_eq!(h.read_user_controls(&file), None);
    assert_eq!(bound_now(&mut h, "crouch"), "F4 press");
    assert_eq!(bound_now(&mut h, "aim"), "F3 press", "a click it was not");
    // Reading it again does not make it a toggle: the file is the player's word.
    let mut again = host();
    again
        .controls_mut()
        .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
    assert_eq!(again.read_user_controls(&file), None);
    assert_eq!(bound_now(&mut again, "crouch"), "F4 press");
    // A file that names a trigger keeps it.
    fs::write(
        &file,
        r#"{"gamecraft_controls": 1, "bindings": {"crouch": [{"input": "F4", "trigger": "toggle"}]}}"#,
    )
    .unwrap();
    assert_eq!(h.read_user_controls(&file), None);
    assert_eq!(bound_now(&mut h, "crouch"), "F4 toggle");
    // What a pick writes now is read back the same: the pad's key and the one picked.
    ok(&mut h, "input.reset", json!({}));
    ok(
        &mut h,
        "input.bind",
        json!({"action": "crouch", "binding": "F3", "replace": "device"}),
    );
    let picked = dir.path().join("picked.json");
    h.write_user_controls(&picked).unwrap();
    let mut fresh = host();
    fresh
        .controls_mut()
        .set_pack(Layer::parse(CROUCH_TOGGLE).unwrap());
    assert_eq!(fresh.read_user_controls(&picked), None);
    assert_eq!(
        bound_now(&mut fresh, "crouch"),
        "F3 toggle, PadNorth toggle"
    );
}

/// A pack's own action with a toggle, picked in the list: the same rule. The radio a pack
/// declares toggles on T; F4 picked for it toggles, and a reset gives T again.
#[test]
fn a_pack_s_own_action_with_a_toggle_keeps_it_when_a_key_is_picked_for_it() {
    let mut h = host();
    h.controls_mut().set_pack(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "actions": [
                {"name": "radio_talk", "kind": "button", "label": "Talk on the radio",
                 "group": "equipment", "bindings": [{"input": "KeyT", "trigger": "toggle"}]}]}"#,
        )
        .unwrap(),
    );
    assert_eq!(bound_now(&mut h, "radio_talk"), "KeyT toggle");
    ok(&mut h, "ui.open", json!({"menu": "pause"}));
    ok(
        &mut h,
        "ui.act",
        json!({"op": "rebind", "action": "radio_talk"}),
    );
    let sent = h.press_for_rebind("F4").expect("the menu waits for a key");
    assert_eq!(sent["ok"], json!(true), "{sent}");
    assert_eq!(bound_now(&mut h, "radio_talk"), "F4 toggle");
    // And by command, the same: a pick is `replace: "device"`.
    let change = ok(
        &mut h,
        "input.bind",
        json!({"action": "radio_talk", "binding": "PadMode", "replace": "device"}),
    );
    assert_eq!(
        change["bindings"][0]["trigger"],
        json!("toggle"),
        "{change}"
    );
    ok(&mut h, "input.reset", json!({"action": "radio_talk"}));
    assert_eq!(bound_now(&mut h, "radio_talk"), "KeyT toggle");
}
