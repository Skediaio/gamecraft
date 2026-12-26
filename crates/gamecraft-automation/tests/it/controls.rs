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

use common::{TempDir, ask, err, host, host_in, ok};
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
