//! The player's own settings of the view, the mouse and the picture (`docs/design/ui.md`,
//! *The player's settings in a menu*; 2026-12-23): changed by `ui.setting` as by a menu's
//! slider or choice, kept in the player's file, never in the world or its hash; what cannot
//! be changed here is left out of a menu or drawn disabled with its reason. And the keys of a
//! menu's `bindings` as a person names them: a named set of actions, each language's words.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host, host_in, ok};
use gamecraft_automation::Host;
use gamecraft_project::menu::{Catalog, Menu};
use serde_json::{Value, json};
use std::sync::Arc;

/// A host with one menu `own` of these items open, its rows with their value.
fn opened(items: Value) -> Host {
    let mut h = host();
    show(&mut h, items);
    h
}

fn show(h: &mut Host, items: Value) {
    let text =
        json!({"gamecraft_menu": 1, "id": "own", "style": {"value_rows": true}, "screens": [{
            "id": "main", "title": "Own", "columns": [{"items": items}],
            "foot": {"refusal": true, "items": []}
        }]})
        .to_string();
    let mut catalog = Catalog::engine();
    let menu = Menu::parse(&text, "pack/menus/own.json").unwrap_or_else(|e| panic!("{e}"));
    catalog.add_pack("pack", &[Arc::new(menu)]);
    h.session_mut().set_menus(catalog);
    ok(h, "ui.open", json!({"menu": "own"}));
}

fn element(h: &mut Host, id: &str) -> Value {
    let state = ok(h, "ui.state", json!({}));
    state["columns"][0]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == json!(id))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Every setting with a value that is not its default.
fn every_setting() -> Value {
    json!({
        "fov": 90, "view": "first", "mouse_sensitivity": 1.5, "aim_sensitivity": 0.7,
        "optic_sensitivity": 0.4, "invert_look": true, "window_mode": "borderless",
        "resolution": "1920x1080", "vsync": false, "frame_limit": "120", "render_scale": 0.8,
        "quality": "high", "shadows": "low", "plants": "low", "draw_distance": 1.5
    })
}

#[test]
fn every_setting_is_set_by_a_command_reported_and_put_back_with_null() {
    let mut h = host();
    let asked = every_setting();
    let answer = ok(&mut h, "ui.setting", asked.clone());
    let state = ok(&mut h, "ui.state", json!({}));
    for (name, value) in asked.as_object().unwrap() {
        assert_eq!(&answer[name], value, "{name} in the answer");
        assert_eq!(&state["settings"][name], value, "{name} in ui.state");
        assert!(
            answer["changed"].as_array().unwrap().contains(&json!(name)),
            "{name}: {answer}"
        );
    }
    for name in asked.as_object().unwrap().keys() {
        let answer = ok(&mut h, "ui.setting", json!({name: null}));
        assert_eq!(answer[name], Value::Null, "{name} is nobody's again");
    }
    assert!(h.session().settings().is_default());
}

#[test]
fn a_wrong_value_is_refused_naming_the_setting_and_what_it_takes_and_changes_nothing() {
    let mut h = host();
    for (params, says) in [
        (json!({"fov": 10}), ["`fov`", "30", "120"]),
        (json!({"fov": "wide"}), ["`fov`", "30", "120"]),
        (
            json!({"mouse_sensitivity": 0}),
            ["`mouse_sensitivity`", "0.1", "5"],
        ),
        (json!({"view": "second"}), ["`view`", "first", "third"]),
        (json!({"vsync": 1}), ["`vsync`", "true", "false"]),
        (json!({"quality": "ultra"}), ["`quality`", "low", "high"]),
        (
            json!({"resolution": "wide"}),
            ["`resolution`", "1920x1080", "null"],
        ),
        (
            json!({"resolution": "0x99999999999"}),
            ["`resolution`", "1920x1080", "null"],
        ),
        (
            json!({"frame_limit": "61"}),
            ["`frame_limit`", "none", "60"],
        ),
    ] {
        let e = err(&mut h, "ui.setting", params.clone());
        for part in says {
            assert!(e.contains(part), "{params}: {e} lacks {part}");
        }
        // A good value beside a wrong one is not taken either.
        let mut both = params.clone();
        both["reduce_motion"] = json!(true);
        err(&mut h, "ui.setting", both);
        assert!(h.session().settings().is_default(), "{params}");
    }
}

#[test]
fn the_settings_are_kept_in_the_player_s_file_and_read_back() {
    let mut h = host();
    ok(&mut h, "ui.setting", every_setting());
    let text = h.settings_text();
    let kept: Value = serde_json::from_str(&text).unwrap();
    for (name, value) in every_setting().as_object().unwrap() {
        assert_eq!(&kept[name], value, "{name}: {text}");
    }
    let mut other = host();
    assert_eq!(other.take_settings_text(&text, "settings.json"), None);
    assert_eq!(other.settings_text(), text);
    let warning = other
        .take_settings_text("{\"fov\": 500}", "settings.json")
        .unwrap();
    assert!(
        warning.contains("settings.json") && warning.contains("fov") && warning.contains("120"),
        "{warning}"
    );
}

#[test]
fn no_setting_changes_the_world_its_hash_or_its_journal() {
    let run = |set: bool| {
        let mut h = host();
        ok(
            &mut h,
            "entity.add",
            json!({"name": "Ana", "position": [2, 0, 2], "components": [{"type": "character"}]}),
        );
        let before = ok(&mut h, "world.inspect", json!({}));
        ok(&mut h, "sim.start", json!({}));
        if set {
            ok(&mut h, "ui.setting", every_setting());
        }
        ok(
            &mut h,
            "sim.input",
            json!({"entity": "Ana", "forward": 1, "yaw_deg": 30}),
        );
        ok(&mut h, "sim.step", json!({"ticks": 60}));
        let hash = ok(&mut h, "sim.state", json!({}))["hash"].clone();
        assert!(!hash.is_null());
        ok(&mut h, "sim.stop", json!({}));
        assert_eq!(ok(&mut h, "world.inspect", json!({})), before);
        hash
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn a_menu_s_sliders_and_choices_show_and_change_the_settings() {
    let mut h = opened(json!([
        {"kind": "slider", "id": "fov", "setting": "fov"},
        {"kind": "slider", "id": "mouse", "setting": "mouse_sensitivity"},
        {"kind": "choice", "id": "vsync", "setting": "vsync"},
        {"kind": "choice", "id": "quality", "setting": "quality"}
    ]));
    let fov = element(&mut h, "fov");
    assert_eq!(fov["name"], json!("Field of view"));
    assert_eq!(
        fov["range"],
        json!({"least": 30.0, "most": 120.0, "step": 1.0, "now": 70.0})
    );
    assert_eq!(
        fov["shown"],
        json!("70\u{b0}"),
        "the world's own, as nobody chose one"
    );
    assert_eq!(element(&mut h, "mouse")["shown"], json!("100 %"));
    // The keys and the pad move a slider by its step; the change is `ui.setting`.
    ok(&mut h, "ui.act", json!({"op": "nav", "dir": "down"}));
    let sent = ok(&mut h, "ui.act", json!({"op": "nav", "dir": "right"}));
    assert_eq!(sent["sent"][0]["command"], json!("ui.setting"));
    assert_eq!(element(&mut h, "fov")["range"]["now"], json!(71.0));
    // A pointer or an agent says the value; it is put on the slider's steps.
    ok(
        &mut h,
        "ui.act",
        json!({"op": "setting", "setting": "mouse_sensitivity", "value": 2.02}),
    );
    assert_eq!(element(&mut h, "mouse")["shown"], json!("200 %"));
    // A one-row choice steps on.
    let before = element(&mut h, "vsync")["text"].clone();
    ok(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "vsync"}),
    );
    assert_ne!(element(&mut h, "vsync")["text"], before);
    ok(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "quality"}),
    );
    assert_eq!(
        element(&mut h, "quality")["text"],
        json!("High"),
        "medium before"
    );
    ok(&mut h, "ui.setting", json!({"lang": "nl-BE"}));
    assert_eq!(element(&mut h, "fov")["name"], json!("Gezichtsveld"));
    assert_eq!(element(&mut h, "quality")["text"], json!("Hoog"));
}

#[test]
fn a_setting_the_world_decides_is_left_out_or_disabled_with_its_reason() {
    let mut h = host();
    ok(
        &mut h,
        "view.set",
        json!({"third_person": false, "start": "first_person"}),
    );
    show(
        &mut h,
        json!([
            {"kind": "choice", "id": "left_out", "setting": "view"},
            {"kind": "choice", "id": "dim", "setting": "view", "unavailable": "disable"},
            {"kind": "slider", "id": "fov", "setting": "fov"}
        ]),
    );
    assert_eq!(element(&mut h, "left_out"), Value::Null);
    assert_ne!(element(&mut h, "fov"), Value::Null);
    let dim = element(&mut h, "dim");
    assert_eq!(dim["disabled"], json!(true));
    let why = dim["fixed"].as_str().unwrap().to_string();
    assert!(why.contains("world"), "{why}");
    // A press says the reason, and the command refuses with it too.
    ok(
        &mut h,
        "ui.act",
        json!({"op": "activate", "element": "dim"}),
    );
    let state = ok(&mut h, "ui.state", json!({}));
    assert!(state["refusal"].as_str().unwrap().contains(&why), "{state}");
    let e = err(&mut h, "ui.setting", json!({"view": "third"}));
    assert!(e.contains("`view`") && e.contains("world"), "{e}");
}

#[test]
fn a_menu_file_that_asks_a_setting_wrongly_is_refused_naming_the_field() {
    let read = |item: Value| {
        let text = json!({"gamecraft_menu": 1, "id": "own", "screens": [
            {"id": "main", "title": "Own", "columns": [{"items": [item]}]}]})
        .to_string();
        Menu::parse(&text, "menus/own.json").map_err(|e| e.to_string())
    };
    for (item, says) in [
        (
            json!({"kind": "slider", "id": "a", "setting": "vsync"}),
            ["setting", "vsync", "choice"],
        ),
        (
            json!({"kind": "choice", "id": "a", "setting": "fov"}),
            ["setting", "fov", "slider"],
        ),
        (
            json!({"kind": "slider", "id": "a", "setting": "fov", "bus": "music"}),
            ["bus", "setting", "one"],
        ),
        (
            json!({"kind": "slider", "id": "a"}),
            ["bus", "setting", "slider"],
        ),
        (
            json!({"kind": "choice", "id": "a", "setting": "vsync", "unavailable": "grey"}),
            ["unavailable", "hide", "disable"],
        ),
        (
            json!({"kind": "bindings", "id": "a", "actions": []}),
            ["actions", "id", "list"],
        ),
        (
            json!({"kind": "bindings", "id": "a", "actions": [3]}),
            ["actions[0]", "id", "text"],
        ),
    ] {
        let e = read(item.clone()).unwrap_err();
        for part in says {
            assert!(e.contains(part), "{item}: {e} lacks {part}");
        }
    }
}

#[test]
fn bindings_show_a_named_set_of_actions_in_its_order_and_a_row_of_several() {
    let mut h = opened(json!([
        {"kind": "bindings", "id": "move", "actions": [
            {"text": "Move", "actions": ["move_forward", "move_right"]}, "run", "jump"]},
        {"kind": "bindings", "id": "arms", "actions": ["fire", "aim", "focus"]}
    ]));
    let rows = element(&mut h, "move")["rows"].clone();
    let texts: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["Move", "Run", "Jump"]);
    assert_eq!(rows[0]["keys"], json!(["W A S D", "Left stick"]));
    assert_eq!(rows[1]["keys"][0], json!("Left Shift"));
    assert_eq!(
        rows[0]["act"],
        Value::Null,
        "a row of several is no one key to change"
    );
    assert_eq!(rows[2]["act"], json!({"op": "rebind", "action": "jump"}));
    let arms = element(&mut h, "arms")["rows"].clone();
    assert_eq!(arms[0]["keys"][0], json!("Left mouse"));
    assert_eq!(arms[1]["keys"][0], json!("tap Right mouse"));
    assert_eq!(arms[2]["keys"][0], json!("hold Right mouse"));
    ok(&mut h, "ui.setting", json!({"lang": "nl-BE"}));
    let rows = element(&mut h, "move")["rows"].clone();
    assert_eq!(rows[0]["keys"], json!(["W A S D", "Linkerstick"]));
    assert_eq!(rows[1]["keys"][0], json!("Shift links"));
    assert_eq!(rows[2]["keys"][0], json!("Spatie"));
    assert_eq!(
        element(&mut h, "arms")["rows"][2]["keys"][0],
        json!("Muis rechts inhouden")
    );
}

/// Every input the controls can bind has a name a person reads, in every language the engine
/// ships: no name as a file writes it (`PadWest`, `ArrowUp`) reaches a menu.
#[test]
fn no_key_of_the_controls_is_shown_by_its_name_in_a_file() {
    let mut h = opened(json!([{"kind": "bindings", "id": "all"}]));
    for lang in ["en", "nl-BE"] {
        ok(&mut h, "ui.setting", json!({"lang": lang}));
        for input in gamecraft_engine::controls::Input::ALL {
            // An action that takes what the input measures.
            use gamecraft_engine::controls::InputKind;
            let action = match input.kind() {
                InputKind::Button | InputKind::Wheel => "jump",
                InputKind::Stick => "move_forward",
                InputKind::Motion => "look_x",
            };
            ok(
                &mut h,
                "input.bind",
                json!({"action": action, "binding": input.name(), "replace": true}),
            );
            let rows = element(&mut h, "all")["rows"].clone();
            let row = rows
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["id"] == json!(action))
                .unwrap()
                .clone();
            let shown = row["keys"][0].as_str().unwrap_or_default().to_string();
            assert!(!shown.is_empty(), "{lang} {}", input.name());
            assert!(!shown.contains("key."), "{lang} {}: {shown}", input.name());
            let mut letters = shown.chars().zip(shown.chars().skip(1));
            assert!(
                !letters.any(|(a, b)| a.is_lowercase() && b.is_uppercase()),
                "{lang} {}: {shown}",
                input.name()
            );
        }
    }
}

#[test]
fn a_set_of_actions_names_what_the_controls_have() {
    let mut h = host();
    let menu = json!({"gamecraft_menu": 1, "id": "own", "screens": [
        {"id": "main", "title": "Own", "columns": [{"items": [
            {"kind": "bindings", "id": "keys", "actions": ["jump", "jmup"]}]}]}]});
    let check = ok(&mut h, "menu.check", json!({"menu": menu}));
    let problems = check["problems"].to_string();
    assert_eq!(check["ok"], json!(false));
    assert!(
        problems.contains("keys") && problems.contains("jmup") && problems.contains("jump"),
        "{problems}"
    );
}

#[test]
fn a_language_is_listed_by_its_own_name() {
    let mut h = opened(json!([{"kind": "choice", "id": "language", "setting": "language"}]));
    let rows = element(&mut h, "language")["rows"].clone();
    let texts: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts[1..], ["English", "Nederlands (Belgi\u{eb})"]);
    assert_eq!(rows[2]["id"], json!("nl-BE"));
}

/// A game `game` whose pack.json says `game_settings`, and a mod `mod` of it that says
/// `mod_settings`, each with a world.
fn packs(dir: &TempDir, game_settings: &Value, mod_settings: &Value) {
    let pack = |id: &str, depends: Value, settings: &Value| {
        let root = dir.join(id);
        std::fs::create_dir_all(root.join("worlds/yard")).unwrap();
        let mut manifest = json!({"gamecraft_pack": 1, "id": id, "worlds": ["yard"],
            "depends": depends});
        if !settings.is_null() {
            manifest["settings"] = settings.clone();
        }
        std::fs::write(root.join("pack.json"), manifest.to_string()).unwrap();
        std::fs::write(
            root.join("worlds/yard/world.json"),
            r#"{"gamecraft_world": 1}"#,
        )
        .unwrap();
    };
    pack("game", json!([]), game_settings);
    pack(
        "mod",
        json!([{"id": "game", "path": "../game"}]),
        mod_settings,
    );
}

const OPTIC: &str = "optic_sensitivity";

fn optic_menu() -> Value {
    json!([
        {"kind": "slider", "id": "optic", "setting": "optic_sensitivity"},
        {"kind": "slider", "id": "mouse", "setting": "mouse_sensitivity"},
        {"kind": "choice", "id": "vsync", "setting": "vsync"}
    ])
}

/// The line under `id` that says whose its value is.
fn whose(h: &mut Host, id: &str) -> Value {
    element(h, &format!("{id}.from"))["text"].clone()
}

#[test]
fn a_pack_gives_a_setting_s_default_and_what_the_player_chose_wins() {
    let dir = TempDir::new("pack-settings");
    packs(
        &dir,
        &json!({OPTIC: 0.25, "vsync": false}),
        &json!({OPTIC: 0.6}),
    );
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "game"}));
    show(&mut h, optic_menu());
    let optic = element(&mut h, "optic");
    assert_eq!(optic["shown"], json!("25 %"), "{optic}");
    assert_eq!(optic["from"], json!("pack"));
    assert_eq!(whose(&mut h, "optic"), json!("Set by the game"));
    assert_eq!(element(&mut h, "vsync")["text"], json!("off"));
    assert_eq!(whose(&mut h, "vsync"), json!("Set by the game"));
    // One the pack says nothing of is the engine's, without a line.
    assert_eq!(element(&mut h, "mouse")["from"], json!("default"));
    assert_eq!(whose(&mut h, "mouse"), Value::Null);
    // It is no choice of the player's: nothing is kept.
    let state = ok(&mut h, "ui.state", json!({}));
    assert_eq!(state["settings"][OPTIC], Value::Null);
    assert!(h.session().settings().is_default());
    // What the player chose wins, the engine's own default too, and the menu says so.
    ok(
        &mut h,
        "ui.act",
        json!({"op": "setting", "setting": OPTIC, "value": 1}),
    );
    let optic = element(&mut h, "optic");
    assert_eq!(optic["shown"], json!("100 %"));
    assert_eq!(optic["from"], json!("player"));
    assert_eq!(
        whose(&mut h, "optic"),
        json!("Your own; the game's is 25 %")
    );
    // Another game's default does not touch it; taken back, the open game's counts: the last
    // pack's that gives one, setting by setting.
    ok(&mut h, "project.open", json!({"path": "mod"}));
    show(&mut h, optic_menu());
    assert_eq!(element(&mut h, "optic")["shown"], json!("100 %"));
    ok(&mut h, "ui.setting", json!({OPTIC: null}));
    assert_eq!(element(&mut h, "optic")["shown"], json!("60 %"));
    assert_eq!(element(&mut h, "vsync")["text"], json!("off"));
    ok(&mut h, "ui.setting", json!({"lang": "nl-BE"}));
    assert_eq!(whose(&mut h, "optic"), json!("Ingesteld door het spel"));
    // A world file inside the pack has its game's; a world of no pack has none.
    ok(&mut h, "ui.setting", json!({"lang": null}));
    ok(&mut h, "file.save", json!({"path": "game/yard.gamecraft"}));
    ok(&mut h, "file.open", json!({"path": "game/yard.gamecraft"}));
    show(&mut h, optic_menu());
    assert_eq!(element(&mut h, "optic")["shown"], json!("25 %"));
    ok(&mut h, "file.new", json!({"name": "Bare", "seed": 1}));
    show(&mut h, optic_menu());
    assert_eq!(element(&mut h, "optic")["shown"], json!("100 %"));
    assert_eq!(whose(&mut h, "optic"), Value::Null);
}

#[test]
fn a_pack_s_wrong_setting_is_refused_naming_the_file_the_setting_and_what_it_takes() {
    for (settings, says) in [
        (json!({OPTIC: 9}), ["`optic_sensitivity`", "0.1", "2"]),
        (json!({OPTIC: null}), ["`optic_sensitivity`", "0.1", "2"]),
        (
            json!({"optic_sensitivty": 1}),
            ["optic_sensitivty", "`optic_sensitivity`", "settings"],
        ),
        (json!({"fov": 80}), ["`fov`", "view.set", "world"]),
        (json!({"view": "first"}), ["`view`", "view.set", "world"]),
    ] {
        let dir = TempDir::new("pack-settings-bad");
        packs(&dir, &settings, &Value::Null);
        let mut h = host_in(&dir);
        let e = err(&mut h, "project.open", json!({"path": "game"}));
        for part in says.iter().chain(&["pack.json"]) {
            assert!(e.contains(part), "{settings}: {e} lacks {part}");
        }
    }
}
