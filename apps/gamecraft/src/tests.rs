//! GPU-free tests: input to input records, the fixed step, interpolation, the camera rig, the
//! notices, the arguments and the game loop on the example world. One needs an adapter (it
//! skips without one): the device the window asks for.

use crate::args::{self, Args};
use crate::audio::{Audio, Bank};
use crate::clock::{FixedStep, MAX_TICKS_PER_FRAME};
use crate::game::{Follows, Game, Start};
use crate::input::{Action, Controls, Key};
use crate::notices::{Notices, shown_to};
use crate::pose::{self, Pose, Poses};
use crate::rig;
use gamecraft_engine::controls::{
    ActionMap, DOUBLE_TAP_MS, HOLD_MS, Input, LONG_PRESS_MS, Layer, Seen,
};
use gamecraft_engine::example_world;
use gamecraft_math::{DVec3, yaw_forward, yaw_of};
use gamecraft_project::menu::MenuOp;
use gamecraft_render::locomotion::{LocomotionLayer, LocomotionReport};
use gamecraft_render::{Camera, Quality};
use gamecraft_sim::DT;
use gamecraft_world::{
    AudioEnvironment, AudioZone, Character, Component, EntityDraft, EntityId, FireMode, Launcher,
    Light, Objective, ObjectiveStatus, Sound, Tags, Terrain, TerrainSource, VIEW_FOV_DEFAULT_DEG,
    View, ViewMode, World,
};
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;
use winit::keyboard::{KeyCode, PhysicalKey};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

// ---- input ----

/// How a test asks a game to start: playing at once, as before the start menu (which waits
/// for Play: `a_window_opens_on_the_start_menu_and_play_starts_the_simulation`).
fn play() -> Start {
    Start {
        menu: false,
        ..Start::default()
    }
}

#[test]
fn keys_become_an_input_record() {
    let mut c = Controls::new(30.0);
    let r = c.record();
    assert_eq!((r.forward, r.right, r.yaw_deg), (0.0, 0.0, 30.0));
    assert!(!r.run && !r.jump && !r.interact);

    c.key(Key::Forward, true);
    assert_eq!(c.record().forward, 1.0);
    c.key(Key::Back, true);
    assert_eq!(c.record().forward, 0.0, "forward and back cancel");
    c.key(Key::Forward, false);
    assert_eq!(c.record().forward, -1.0);
    c.key(Key::Back, false);
    c.key(Key::Left, true);
    assert_eq!(c.record().right, -1.0);
    c.key(Key::Right, true);
    assert_eq!(c.record().right, 0.0);
    c.key(Key::Left, false);
    assert_eq!(c.record().right, 1.0);
    c.key(Key::Run, true);
    assert!(c.record().run);
    c.key(Key::Interact, true);
    assert!(c.record().interact);

    let params = c.record().params(EntityId(3));
    assert_eq!(
        params,
        json!({"entity": 3, "forward": 0.0, "right": 1.0, "yaw_deg": 30.0, "run": true,
               "jump": false, "interact": true, "pitch_deg": 0.0, "fire": false,
               "aiming": false})
    );

    c.release_all();
    let r = c.record();
    assert!(r.forward == 0.0 && r.right == 0.0 && !r.run && !r.interact);
}

#[test]
fn the_fire_button_and_the_camera_tilt_go_into_the_record() {
    let mut c = Controls::new(0.0);
    assert!(!c.record().fire);
    c.look(0.0, -50.0);
    c.set_fire(true);
    let r = c.record();
    assert!(r.fire);
    assert!(close(r.pitch_deg, c.pitch_deg(), 1e-12) && r.pitch_deg > 0.0);
    let params = r.params(EntityId(7));
    assert_eq!(params["fire"], json!(true));
    assert_eq!(params["pitch_deg"], json!(r.pitch_deg));
    c.set_fire(false);
    assert!(!c.record().fire);
    c.set_fire(true);
    c.release_all();
    assert!(
        !c.record().fire,
        "letting go of everything lets go of the trigger"
    );
    assert!(c.pitch_deg() > 0.0, "the look is kept");
}

#[test]
fn a_tap_between_two_ticks_still_reaches_one_tick() {
    let mut c = Controls::new(0.0);
    c.key(Key::Jump, true);
    c.key(Key::Jump, false);
    c.key(Key::Interact, true);
    c.key(Key::Interact, false);
    let r = c.record();
    assert!(r.jump && r.interact, "held until a tick has seen them");
    c.ticked();
    let r = c.record();
    assert!(!r.jump && !r.interact);
    // Held keys stay after a tick.
    c.key(Key::Jump, true);
    c.ticked();
    assert!(c.record().jump);
}

#[test]
fn the_window_keys_are_actions_on_press_only() {
    let mut c = Controls::new(0.0);
    assert_eq!(c.key(Key::ToggleView, true), Some(Action::ToggleView));
    assert_eq!(c.key(Key::ToggleView, false), None);
    assert_eq!(c.key(Key::Restart, true), Some(Action::Restart));
    assert_eq!(c.key(Key::Pause, true), Some(Action::Pause));
    assert_eq!(c.key(Key::Map, true), Some(Action::Map));
    c.key(Key::Map, false);
    c.input(Input::ControlLeft, true);
    assert_eq!(c.key(Key::Mute, true), Some(Action::Mute));
    c.key(Key::Mute, false);
    c.input(Input::ControlLeft, false);
    assert_eq!(c.key(Key::MapTool, true), Some(Action::MapTool));
    c.key(Key::MapTool, false);
    assert_eq!(c.key(Key::MapErase, true), Some(Action::MapErase));
    c.key(Key::MapErase, false);
    assert_eq!(c.key(Key::Release, true), Some(Action::Release));
    assert_eq!(c.key(Key::Forward, true), None);
}

#[test]
fn the_mouse_turns_and_tilts_within_limits() {
    let mut c = Controls::new(0.0);
    c.look(100.0, 0.0);
    // Moving the mouse right turns right: clockwise seen from above, so the yaw falls.
    assert!(
        c.yaw_deg() > 180.0 && c.yaw_deg() < 360.0,
        "{}",
        c.yaw_deg()
    );
    c.look(-100.0, 0.0);
    assert!(close(c.yaw_deg(), 0.0, 1e-9) || close(c.yaw_deg(), 360.0, 1e-9));
    c.look(0.0, -100.0);
    assert!(c.pitch_deg() > 0.0, "moving the mouse up looks up");
    for _ in 0..10 {
        c.look(0.0, -1000.0);
    }
    assert!(close(c.pitch_deg(), crate::input::PITCH_LIMIT_DEG, 1e-9));
    for _ in 0..10 {
        c.look(0.0, 1000.0);
    }
    assert!(close(c.pitch_deg(), -crate::input::PITCH_LIMIT_DEG, 1e-9));
    // One wild event turns at most MAX_LOOK_PIXELS' worth.
    let mut d = Controls::new(0.0);
    d.look(0.0, 1e9);
    assert!(
        close(
            d.pitch_deg(),
            -crate::input::MAX_LOOK_PIXELS * crate::input::LOOK_DEG_PER_PIXEL,
            1e-9
        ) || close(d.pitch_deg(), -crate::input::PITCH_LIMIT_DEG, 1e-9)
    );
    d.look(1e9, 0.0);
    let turned = 360.0 - d.yaw_deg();
    assert!(
        close(
            turned,
            crate::input::MAX_LOOK_PIXELS * crate::input::LOOK_DEG_PER_PIXEL,
            1e-9
        ),
        "{turned}"
    );
    c.look(f64::NAN, f64::INFINITY);
    assert!(c.yaw_deg().is_finite() && c.pitch_deg().is_finite());
    assert!((0.0..360.0).contains(&c.yaw_deg()));
}

// ---- controls as data: the map says what a key does ----

/// The input stored for the player, as `sim.state` lists it.
fn stored_input(game: &mut Game) -> Value {
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let player = game.player().unwrap().0;
    state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["entity"] == json!(player))
        .cloned()
        .unwrap_or_else(|| {
            // Nothing stored: the character still stands as it started.
            json!({"entity": player, "forward": 0.0, "right": 0.0, "yaw_deg": 0.0, "run": false,
                   "jump": false, "interact": false, "pitch_deg": 0.0, "fire": false})
        })
}

#[test]
fn a_rebound_key_acts_and_the_old_one_no_longer_does() {
    let mut game = Game::new(example_world());
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"jump": ["KeyX"]}}"#.to_string(),
    ));
    game.frame(DT);
    // Space was jump: it is nothing now.
    game.key(Key::Jump, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["jump"], json!(false));
    game.key(Key::Jump, false);
    // X jumps.
    game.input(Input::KeyX, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["jump"], json!(true));
    game.input(Input::KeyX, false);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["jump"], json!(false));
    // What the map says is asked over the control channel: where each binding comes from.
    let reply = execute(&mut game, "input.actions", json!({}));
    let jump = reply["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "jump")
        .unwrap();
    assert_eq!(jump["source"], "user");
    assert_eq!(jump["bindings"][0]["input"], "KeyX");
}

#[test]
fn a_binding_over_a_control_line_applies_to_the_keys_at_once() {
    let mut game = Game::new(example_world());
    game.frame(DT);
    let reply = execute(
        &mut game,
        "input.bind",
        json!({"action": "interact", "binding": "KeyF", "replace": true}),
    );
    assert_eq!(reply["bindings"][0]["input"], "KeyF");
    // E no longer interacts; F does.
    game.key(Key::Interact, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["interact"], json!(false));
    game.key(Key::Interact, false);
    game.input(Input::KeyF, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["interact"], json!(true));
    game.input(Input::KeyF, false);
    // The window's own keys move too: Esc released the pointer; X does now, Esc does not.
    assert_eq!(game.key(Key::Release, true), Some(Action::Release));
    game.key(Key::Release, false);
    execute(
        &mut game,
        "input.bind",
        json!({"action": "release", "binding": "KeyX", "replace": true}),
    );
    assert_eq!(game.key(Key::Release, true), None);
    assert_eq!(game.input(Input::KeyX, true), Some(Action::Release));
    game.input(Input::KeyX, false);
}

#[test]
fn stance_cycle_reaches_sim_input_through_the_game_loop() {
    let mut game = Game::new(example_world());
    game.read_user_controls(Some(
        r#"{"gamecraft_controls":1,"bindings":{"stance_cycle":["KeyC"]}}"#.to_string(),
    ));
    game.frame(DT);
    let player = game.player().unwrap().0;
    execute(
        &mut game,
        "sim.input",
        json!({"entity": player, "stance": "crouch"}),
    );
    game.input(Input::KeyC, true);
    game.input(Input::KeyC, false);
    game.frame(DT / 4.0);
    assert_eq!(stored_input(&mut game)["stance"], "stand");
    game.frame(DT / 4.0);
    assert_eq!(stored_input(&mut game)["stance"], "stand");
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["stance"], "stand");
    game.input(Input::KeyC, true);
    game.frame((HOLD_MS + 1.0) / 1000.0);
    assert_eq!(stored_input(&mut game)["stance"], "prone");
    game.input(Input::KeyC, false);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["stance"], "prone");
}

/// The stances four presses of C lead to, each held 0.1 s and let go: while it is down and
/// after, with the pack's stance cycle on C and the player's own `crouch` bound as `crouch` says.
fn four_presses_of_c(crouch: &str) -> Vec<(String, String)> {
    let mut game = Game::new(example_world());
    let pack = r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"]}}"#;
    let controls = game.host_mut().controls_mut();
    controls.set_pack(Layer::parse(pack).unwrap());
    game.read_user_controls(Some(format!(
        r#"{{"gamecraft_controls": 1, "bindings": {{"crouch": [{crouch}]}}}}"#
    )));
    game.frame(DT);
    let stance_after = |game: &mut Game, down: bool| {
        game.input(Input::KeyC, down);
        for _ in 0..6 {
            game.frame(DT);
        }
        let stored = stored_input(game)["stance"].clone();
        stored.as_str().unwrap_or("stand").to_string()
    };
    (0..4)
        .map(|_| {
            (
                stance_after(&mut game, true),
                stance_after(&mut game, false),
            )
        })
        .collect()
}

/// The case of the play test: the pack cycles the stance with C, the player chose C to crouch.
/// The key is the crouch's alone: a toggle turns it on and off, a plain key holds it.
#[test]
fn the_player_s_crouch_on_the_pack_s_stance_key_is_no_fight() {
    let both = |down: &str, up: &str| (down.to_string(), up.to_string());
    let (on, off) = (both("crouch", "crouch"), both("stand", "stand"));
    let toggled = four_presses_of_c(r#"{"input": "KeyC", "trigger": "toggle"}"#);
    assert_eq!(toggled, [on.clone(), off.clone(), on, off]);
    let held = four_presses_of_c(r#""KeyC""#);
    assert_eq!(held, vec![both("crouch", "stand"); 4]);
}

#[test]
fn a_hold_a_toggle_and_the_ctrl_wheel_read_through_the_map() {
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {
                "stance_adjust": ["ctrl+WheelUp"],
                "reload": [{"input": "WheelUp", "shared": true}],
                "crouch": [{"input": "KeyC", "trigger": "toggle"}],
                "release": [{"input": "KeyX", "trigger": "hold"}]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    // X held for the hold's time releases the pointer; a tap does not.
    c.input(Input::KeyX, true);
    c.advance_ms(100.0);
    assert!(c.take_actions().is_empty());
    c.input(Input::KeyX, false);
    c.input(Input::KeyX, true);
    c.advance_ms(250.0);
    assert_eq!(c.take_actions(), [Action::Release]);
    c.input(Input::KeyX, false);
    // A toggle latches: crouched after a tap, straight after the next. The stance is named
    // in the record the next tick runs with, once.
    c.input(Input::KeyC, true);
    c.input(Input::KeyC, false);
    let r = c.record();
    assert_eq!(r.stance, Some("crouch"));
    assert!(
        !r.extra.contains_key("crouch"),
        "a field of the record's own now"
    );
    c.ticked();
    assert_eq!(c.record().stance, None, "named once");
    c.input(Input::KeyC, true);
    c.input(Input::KeyC, false);
    assert_eq!(c.record().stance, Some("stand"));
    c.ticked();
    assert_eq!(c.record().stance, None);
    // Ctrl and the wheel: one step up for the stance and nothing else (the pace's binding is
    // the plain wheel: a binding with modifiers wins); the plain wheel reloads for one tick
    // and steps the pace. Both last until the tick. Two notches before one tick are two
    // steps, one a tick.
    c.input(Input::ControlLeft, true);
    c.wheel(true);
    let r = c.record();
    assert_eq!(r.stance_adjust, 1);
    assert_eq!(r.pace_adjust, 0, "Ctrl and the wheel is not the pace's");
    assert_eq!(r.extra["reload"], json!(false));
    c.ticked();
    assert_eq!(c.record().stance_adjust, 0, "read for one tick");
    c.wheel(true);
    c.wheel(true);
    assert_eq!(c.record().stance_adjust, 1);
    c.ticked();
    assert_eq!(
        c.record().stance_adjust,
        1,
        "the second notch waits for its tick"
    );
    c.ticked();
    assert_eq!(c.record().stance_adjust, 0);
    c.input(Input::ControlLeft, false);
    c.wheel(true);
    assert_eq!(c.record().extra["reload"], json!(true));
    assert_eq!(
        c.record().pace_adjust,
        1,
        "and a step of the pace: both act"
    );
    c.ticked();
    assert_eq!(c.record().extra["reload"], json!(false));
    assert_eq!(c.record().pace_adjust, 0);
    // The record the engine gets leaves out what its `sim.input` does not list: the aim is
    // of the record's own, the stance, the lean and the free look go with what it lists.
    let own = c.record().params(EntityId(1));
    assert!(own.get("stance_adjust").is_none() && own.get("jump").is_some());
    assert!(own.get("aiming").is_some());
    let all = c.record().params_for(EntityId(1), |_| true);
    assert!(all.get("stance_adjust").is_some() && all.get("reload").is_some());
    let some = c
        .record()
        .params_for(EntityId(1), |name| name == "stance_adjust");
    assert!(some.get("stance_adjust").is_some() && some.get("reload").is_none());
    let known = c.record().params_for(EntityId(1), |name| {
        !matches!(name, "stance_adjust" | "reload")
    });
    assert!(known.get("stance_adjust").is_none() && known.get("jump").is_some());
}

#[test]
fn the_weapon_s_settings_the_breath_the_lamp_and_a_pack_s_actions_reach_the_record() {
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1,
            "actions": [
                {"name": "radio_talk", "kind": "button", "label": "Talk on the radio",
                 "group": "equipment", "bindings": [{"input": "KeyT"}]},
                {"name": "map_zoom", "kind": "relative", "label": "Zoom the map",
                 "bindings": [{"input": "ctrl+WheelUp"}, {"input": "ctrl+WheelDown", "scale": -1}]}],
            "bindings": {"fire_mode": ["KeyV"], "zero_up": ["PageUp"], "zero_down": ["PageDown"],
                "hold_breath": ["ShiftLeft"]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    // The fire mode is a press (on while the key is, as the simulation's press is spent on its
    // tick): a tap shorter than a tick lasts that tick.
    c.input(Input::KeyV, true);
    assert_eq!(c.record().extra["fire_mode"], json!(true));
    c.input(Input::KeyV, false);
    assert_eq!(c.record().extra["fire_mode"], json!(true), "the tick's");
    assert!(
        c.pressed_since_tick("fire_mode"),
        "pressed since the last tick"
    );
    c.ticked();
    assert_eq!(c.record().extra["fire_mode"], json!(false));
    assert!(!c.pressed_since_tick("fire_mode"), "nothing pressed since");
    // Held on: one press, not one a tick; let go and pressed again within a tick: a new press,
    // told from the same level by `pressed_since_tick`.
    c.input(Input::KeyV, true);
    c.ticked();
    assert_eq!(c.record().extra["fire_mode"], json!(true), "held on");
    assert!(
        !c.pressed_since_tick("fire_mode"),
        "held on is no new press"
    );
    c.input(Input::KeyV, false);
    c.input(Input::KeyV, true);
    assert!(
        c.pressed_since_tick("fire_mode"),
        "pressed again within the tick"
    );
    c.input(Input::KeyV, false);
    c.ticked();
    // The zero is a field of the record's own: one setting for a press of either button, and
    // both at once is nothing.
    c.input(Input::PageUp, true);
    assert_eq!(c.record().zero_adjust, 1);
    c.input(Input::PageUp, false);
    c.ticked();
    assert_eq!(c.record().zero_adjust, 0, "one tick");
    c.input(Input::PageDown, true);
    assert_eq!(c.record().zero_adjust, -1);
    c.input(Input::PageUp, true);
    assert_eq!(c.record().zero_adjust, 0, "both: neither");
    c.ticked();
    c.input(Input::PageUp, false);
    c.input(Input::PageDown, false);
    // The breath is held: on while the key is.
    c.input(Input::ShiftLeft, true);
    assert_eq!(c.record().extra["hold_breath"], json!(true));
    c.ticked();
    assert_eq!(c.record().extra["hold_breath"], json!(true), "held on");
    c.input(Input::ShiftLeft, false);
    assert_eq!(c.record().extra["hold_breath"], json!(false));
    // The lamp is bound to L by default: a press.
    c.input(Input::KeyL, true);
    assert_eq!(c.record().extra["flashlight"], json!(true));
    c.input(Input::KeyL, false);
    c.ticked();
    assert_eq!(c.record().extra["flashlight"], json!(false));
    // A pack's declared action: its button while it is on, its relative axis for the tick of
    // its change, with its sign; nothing of it while off.
    assert!(c.record().actions.is_empty(), "nothing declared is on");
    c.input(Input::KeyT, true);
    assert_eq!(
        c.record().actions,
        BTreeMap::from([("radio_talk".to_string(), json!(true))])
    );
    c.ticked();
    assert!(
        c.record().actions.contains_key("radio_talk"),
        "a button stays on until it is let go"
    );
    c.input(Input::KeyT, false);
    assert!(c.record().actions.is_empty(), "let go: off");
    c.input(Input::ControlLeft, true);
    c.wheel(false);
    assert_eq!(
        c.record().actions,
        BTreeMap::from([("map_zoom".to_string(), json!(-1.0))])
    );
    c.ticked();
    assert!(c.record().actions.is_empty(), "the change was the tick's");
    c.input(Input::ControlLeft, false);
    // The record the engine gets carries the whole set, also empty, and the rest with what
    // its `sim.input` lists.
    c.input(Input::KeyT, true);
    let some = c.record().params_for(EntityId(1), |name| name == "actions");
    assert_eq!(some["actions"], json!({"radio_talk": true}));
    assert!(some.get("zero_adjust").is_none() && some.get("fire").is_some());
    let known = c.record().params_for(EntityId(1), |name| name != "actions");
    assert!(known.get("actions").is_none() && known.get("jump").is_some());
    let all = c.record().params_for(EntityId(1), |_| true);
    assert!(all.get("actions").is_some() && all.get("hold_breath").is_some());
}

#[test]
fn the_weapon_presses_reach_the_record_as_one_weapon_ask() {
    let mut c = Controls::with_map(0.0, Arc::new(ActionMap::defaults()));
    assert_eq!(c.record().weapon, None, "nothing pressed");
    // Every engine action that asks a switch is known here, and nothing else is.
    for action in gamecraft_engine::controls::ACTIONS {
        let ask = crate::input::WeaponAsk::of(action.id.as_ref());
        assert_eq!(
            ask.is_some(),
            action.id.starts_with("weapon_"),
            "{}",
            action.id
        );
        if let Some(ask) = ask {
            assert_eq!(
                gamecraft_engine::controls::action_of(ask.action())
                    .unwrap()
                    .id,
                action.id
            );
        }
    }
    // KeyQ is the next weapon by default, the number keys the slots: a press is one ask,
    // for the tick it was pressed in, whether the key is let go before it or held on.
    c.input(Input::KeyQ, true);
    assert_eq!(c.record().weapon, Some(crate::input::WeaponAsk::Next));
    c.input(Input::KeyQ, false);
    assert_eq!(
        c.record().weapon,
        Some(crate::input::WeaponAsk::Next),
        "the tick's"
    );
    c.ticked();
    assert_eq!(c.record().weapon, None, "spent: the next tick asks nothing");
    c.input(Input::Digit2, true);
    c.ticked();
    assert_eq!(
        c.record().weapon,
        None,
        "held on is no new press: one switch, not one a tick"
    );
    c.input(Input::Digit2, false);
    c.input(Input::Digit2, true);
    assert_eq!(
        c.record().weapon,
        Some(crate::input::WeaponAsk::Slot(1)),
        "pressed again within the tick"
    );
    c.input(Input::Digit2, false);
    c.ticked();
    // A slot's press wins over the next, and that over the previous.
    c.input(Input::KeyQ, true);
    assert_eq!(c.record().weapon, Some(crate::input::WeaponAsk::Next));
    c.input(Input::Digit1, true);
    assert_eq!(
        c.record().weapon,
        Some(crate::input::WeaponAsk::Slot(0)),
        "a slot's press first"
    );
    c.input(Input::Digit1, false);
    c.input(Input::KeyQ, false);
    c.ticked();
    assert_eq!(c.record().weapon, None);
    // The ask goes with the record as `weapon` when the engine lists the field, and the
    // actions are no extra of their own.
    c.input(Input::KeyQ, true);
    let record = c.record();
    let params = record.params_for(EntityId(1), |name| name == "weapon");
    assert_eq!(params["weapon"], json!("next"));
    let params = record.params_for(EntityId(1), |name| name == "weapon_switch");
    assert!(params.get("weapon_switch").is_none() && params.get("weapon").is_none());
    assert!(!record.extra.contains_key("weapon_switch"));
    c.input(Input::KeyQ, false);
    // Let go of everything: no ask.
    c.release_all();
    c.ticked();
    assert_eq!(c.record().weapon, None);
}

/// A world with one character at the origin on flat ground, facing north: it carries two
/// weapons in slots, a rifle and a sidearm.
fn slotted_world() -> World {
    let mut world = World::new("slotted", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let slot = |name: &str, magazine: u32| {
        serde_json::from_value(json!({"name": name, "launcher": {"magazine": magazine}})).unwrap()
    };
    world
        .add_entity(EntityDraft {
            name: "Scout".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Weapons(gamecraft_world::Weapons {
                    slots: vec![slot("rifle", 30), slot("sidearm", 8)],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

#[test]
fn the_weapon_switches_reach_the_simulation_through_the_window() {
    let mut game = Game::open(
        slotted_world(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let player = game.player().expect("a character to follow");
    let carried = |game: &mut Game| -> Value {
        let reply = game
            .session_mut()
            .run("sim.state", &json!({"hash": false}))
            .unwrap();
        let list = reply["characters"].as_array().unwrap();
        let c = list.iter().find(|c| c["id"] == json!(player.0)).unwrap();
        c["weapons"].clone()
    };
    game.frame(DT);
    assert_eq!(
        carried(&mut game),
        json!({"active": 0, "slots": [{"name": "rifle", "rounds": 30}, {"name": "sidearm", "rounds": 8}]})
    );
    // KeyQ: the next weapon; the switch is under way from the frame's tick on.
    game.input(Input::KeyQ, true);
    game.frame(DT);
    assert_eq!(carried(&mut game)["active"], 1, "{}", carried(&mut game));
    assert!(carried(&mut game).get("switching_s").is_some());
    game.input(Input::KeyQ, false);
    game.frame(DT);
    // Digit1: the first slot again.
    game.input(Input::Digit1, true);
    game.frame(DT);
    assert_eq!(carried(&mut game)["active"], 0);
    game.input(Input::Digit1, false);
    // The record sent says nothing of a press once its tick is over.
    game.frame(DT);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let stored: Vec<&Value> = state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["entity"] == json!(player.0))
        .collect();
    assert_eq!(stored.len(), 1, "one record, replaced");
    assert!(stored[0].get("weapon").is_none(), "{stored:?}");
}

/// A world with one character at the origin on flat ground, facing north: its weapons are
/// items in the slots of its `container`, a rifle on key 1 and a sidearm on key 2, the rifle in
/// its hands (`docs/design/inventory.md`, *Weapons*: a `container` with `weapon_key` slots, as
/// `inventory.spawn` fills them). No `weapons` component.
fn container_game() -> (Game, EntityId) {
    let mut world = World::new("kit", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut game = Game::new(world);
    let weapon = |id: &str, name: &str, draw_s: f64| {
        json!({"id": id, "name": name, "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 1.0, "tags": ["weapon"],
             "hold": {"draw_s": draw_s, "holster_s": 0.3}},
            {"type": "launcher", "muzzle_velocity_mps": 300.0, "dispersion_mrad": 0,
             "rate_s": 0.1, "reload_s": 1.0, "fire_modes": ["semi"]}]})
    };
    execute(&mut game, "prefab.add", weapon("rifle_k", "Rifle K", 0.6));
    execute(
        &mut game,
        "prefab.add",
        weapon("sidearm_k", "Sidearm K", 0.4),
    );
    let player = execute(
        &mut game,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "held": "primary", "slots": [
                {"name": "primary", "weapon_key": 1, "accepts": {"any": ["weapon"]},
                 "max_count": 1},
                {"name": "sidearm", "weapon_key": 2, "accepts": {"any": ["weapon"]},
                 "max_count": 1}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    for (prefab, slot) in [("rifle_k", "primary"), ("sidearm_k", "sidearm")] {
        execute(
            &mut game,
            "inventory.spawn",
            json!({"prefab": prefab, "into": {"container": player, "slot": slot}}),
        );
    }
    game.frame(DT);
    (game, EntityId(player))
}

/// What `sim.state` says of the player's weapon slot: the one held, and the switch under way.
fn kit_held(game: &mut Game, player: EntityId) -> (Value, bool) {
    let reply = game
        .session_mut()
        .run("sim.state", &json!({"hash": false}))
        .unwrap();
    let row = reply["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(player.0))
        .expect("the player is a character");
    (row["held"].clone(), row.get("switching").is_some())
}

/// The parameters of the last `sim.input` the window sent for `player` that says anything of
/// a weapon, as the journal keeps it; `None` when no record did.
fn weapon_sent(game: &Game, player: EntityId) -> Option<Value> {
    game.session()
        .journal()
        .unwrap()
        .entries
        .iter()
        .rev()
        .filter(|e| e.command == "sim.input" && e.params["entity"] == json!(player.0))
        .find(|e| {
            ["weapon", "weapon_slot", "weapon_switch", "weapon_previous"]
                .iter()
                .any(|field| e.params.get(field).is_some())
        })
        .map(|e| e.params.clone())
}

/// The number keys draw the weapon of a character whose weapons sit in its container's slots
/// (`weapon_slot`, 1 to 8), as they draw the slot of a `weapons` component (`weapon`, 0 to 7):
/// the window sends the fields the character it plays has (until 2026-12-30 it always sent
/// `weapon`, which the simulation refuses for a character without `weapons`, so the key did
/// nothing and an error was shown). Digit2 ends with the sidearm in hand; KeyQ, the next slot
/// by key, with the rifle again.
#[test]
fn the_number_keys_draw_the_weapon_of_a_slot_of_the_character_s_container() {
    let (mut game, player) = container_game();
    assert_eq!(game.player(), Some(player));
    let _ = game.take_notices();
    assert_eq!(
        kit_held(&mut game, player),
        (json!("primary"), false),
        "the rifle is in its hands"
    );
    // Digit2: the sidearm, on key 2; the switch is under way from the frame's tick on.
    game.input(Input::Digit2, true);
    game.frame(DT);
    game.input(Input::Digit2, false);
    let (held, switching) = kit_held(&mut game, player);
    assert!(
        held == json!("sidearm") || switching,
        "the key asked for the sidearm: held {held}, switching {switching}"
    );
    // Sent the way the character understands: the slot's key, not `weapon`; and no error.
    let sent = weapon_sent(&game, player).expect("the press was sent");
    assert_eq!(sent["weapon_slot"].as_f64(), Some(2.0), "{sent}");
    assert!(sent.get("weapon").is_none(), "{sent}");
    let notices = game.take_notices();
    assert!(
        notices.iter().all(|n| !n.starts_with("Error:")),
        "{notices:?}"
    );
    let mut frames = 0;
    while kit_held(&mut game, player) != (json!("sidearm"), false) {
        game.frame(DT);
        frames += 1;
        assert!(frames < 240, "the switch does not end");
    }
    // KeyQ: the next slot by key, around to the first: the rifle again.
    game.input(Input::KeyQ, true);
    game.frame(DT);
    game.input(Input::KeyQ, false);
    let sent = weapon_sent(&game, player).expect("the press was sent");
    assert_eq!(sent["weapon_switch"], json!(true), "{sent}");
    assert!(sent.get("weapon").is_none(), "{sent}");
    let mut frames = 0;
    while kit_held(&mut game, player) != (json!("primary"), false) {
        game.frame(DT);
        frames += 1;
        assert!(frames < 240, "the switch does not end");
    }
    let notices = game.take_notices();
    assert!(
        notices.iter().all(|n| !n.starts_with("Error:")),
        "{notices:?}"
    );
    // The press is spent: the record stored says nothing of it once its tick is over.
    game.frame(DT);
    let stored = stored_input(&mut game);
    assert!(
        stored.get("weapon_slot").is_none() && stored.get("weapon_switch").is_none(),
        "{stored}"
    );
}

/// A character that carries neither a `weapons` component nor a `container` with weapon slots:
/// the number keys send nothing of a weapon, and no error is shown.
#[test]
fn the_number_keys_send_nothing_for_a_character_without_weapons() {
    let mut world = World::new("bare", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Bare".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    game.frame(DT);
    let player = game.player().expect("a character to follow");
    let _ = game.take_notices();
    game.input(Input::Digit2, true);
    game.frame(DT);
    game.input(Input::Digit2, false);
    assert!(
        weapon_sent(&game, player).is_none(),
        "no record said anything of a weapon: {:?}",
        weapon_sent(&game, player)
    );
    let notices = game.take_notices();
    assert!(
        notices.iter().all(|n| !n.starts_with("Error:")),
        "{notices:?}"
    );
}

/// A world with one character at the origin on flat ground, facing north: it carries a rifle
/// with fire modes and zero settings, and a lamp that is off.
fn armed_world() -> World {
    let mut world = World::new("armed", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Scout".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(Launcher {
                    fire_modes: Some(vec![FireMode::Safe, FireMode::Semi, FireMode::Auto]),
                    zeros_m: Some(vec![100.0, 300.0]),
                    ..Launcher::default()
                }),
                Component::Light(Light {
                    cone_deg: Some(40.0),
                    on: false,
                    ..Light::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

#[test]
fn the_engine_actions_and_a_pack_s_reach_the_simulation_through_the_window() {
    let mut game = Game::open(
        armed_world(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let player = game.player().expect("a character to follow");
    let state = |game: &mut Game| -> Value {
        let reply = game
            .session_mut()
            .run("sim.state", &json!({"hash": false}))
            .unwrap();
        reply["characters"]
            .as_array()
            .and_then(|list| list.iter().find(|c| c["id"] == json!(player.0)).cloned())
            .unwrap_or(Value::Null)
    };
    // The actions without a default binding, bound in the user's overrides, which declare one
    // of their own; the window reads the map again on its next frame.
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1,
            "actions": [{"name": "radio_talk", "kind": "button", "label": "Talk on the radio",
                         "bindings": [{"input": "KeyT"}]}],
            "bindings": {"fire_mode": ["KeyV"], "zero_up": ["PageUp"], "zero_down": ["PageDown"],
                         "hold_breath": ["KeyB"]}}"#
            .to_string(),
    ));
    let told = game.take_notices();
    assert!(told.is_empty(), "the file is used: {told:?}");
    game.frame(DT);
    let before = state(&mut game);
    assert_eq!(before["fire_mode"], json!("safe"), "the first mode");
    assert_eq!(before["zero_m"], json!(100.0), "the first setting");
    assert_eq!(before["lamp_on"], json!(false));
    assert!(before.get("breath").is_none(), "no breath kept");
    // A press of V steps the mode; a press of PageDown the other way (the settings run from
    // near to far, so "down" is a setting further); the lamp switches on L.
    game.input(Input::KeyV, true);
    game.frame(DT);
    assert_eq!(state(&mut game)["fire_mode"], json!("semi"));
    game.input(Input::KeyV, false);
    game.input(Input::PageUp, true);
    game.frame(DT);
    assert_eq!(state(&mut game)["zero_m"], json!(300.0));
    game.input(Input::PageUp, false);
    game.input(Input::KeyL, true);
    game.frame(DT);
    assert_eq!(state(&mut game)["lamp_on"], json!(true));
    game.input(Input::KeyL, false);
    // A pack's own action: on while its key is, in the simulation's state for the character.
    game.input(Input::KeyT, true);
    game.frame(DT);
    assert_eq!(state(&mut game)["actions"], json!({"radio_talk": 1.0}));
    game.input(Input::KeyT, false);
    game.frame(DT);
    assert!(state(&mut game).get("actions").is_none(), "let go: off");
    // What the renderer is handed: the lamp switched against the document's word, and where
    // the player looks (its spot points that way).
    let (lamps, look) = game.lamps();
    assert_eq!(lamps.get(&player), Some(&true));
    assert_eq!(look.map(|(id, _)| id), Some(player));
    // A second press, let go and pressed again before the next frame: the record is the one
    // sent before (the press is on for its tick), and still it reaches the simulation, which
    // spent the press it had.
    game.input(Input::KeyL, false);
    game.input(Input::KeyL, true);
    game.frame(DT);
    assert_eq!(state(&mut game)["lamp_on"], json!(false), "a second press");
    game.input(Input::KeyL, false);
    game.frame(DT);
    // Back on the document's word (off): the simulation keeps nothing of it, and the renderer
    // draws the component as it stands.
    assert!(
        !game.lamps().0.contains_key(&player),
        "the document's word again: {:?}",
        game.lamps().0
    );
}

/// The `raise_held` key with a weapon in the hands is a toggle the simulation keeps
/// (`sim.input`'s `raise_held`; `design/held-weapon.md`, *Lowered on a toggle*): the window
/// sends the press for its tick, the weapon is lowered (the first person draws it low, off
/// the sights), a second press raises it over the weapon's `raise_s`, and the run's pose is
/// the simulation's too.
#[test]
fn the_raise_key_lowers_the_weapon_on_a_toggle_through_the_simulation() {
    let mut game = Game::open(
        armed_world(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let player = game.player().expect("a character to follow");
    game.frame(DT);
    assert!(
        !game.weapon_down().contains_key(&player),
        "up at the start: {:?}",
        game.weapon_down()
    );
    assert_eq!(game.held().unwrap().down, 0.0);
    // A press: the record of that tick carries the press, and the simulation lowers it.
    window_key(&mut game, KeyCode::KeyB, true);
    game.frame(DT);
    let lowered = game.weapon_down().get(&player).map(|d| d.lowered);
    assert_eq!(lowered, Some(1.0), "lowered by the toggle");
    window_key(&mut game, KeyCode::KeyB, false);
    game.frame(DT);
    assert_eq!(
        game.weapon_down().get(&player).map(|d| d.lowered),
        Some(1.0),
        "let go: it stays lowered, a toggle"
    );
    let stored = stored_input(&mut game);
    assert!(
        stored.get("raise_held").is_none(),
        "the press was spent: {stored}"
    );
    // What the first person holds is low, off the sights wherever the aim button is.
    game.input(Input::MouseRight, true);
    game.frame(DT);
    let held = game.held().unwrap();
    assert_eq!(held.down, 1.0);
    assert_eq!(
        held.lower, 0.0,
        "no vault: the toggle has its own pose, not the drop"
    );
    assert_eq!(held.aim, 0.0, "off the sights while it is lowered");
    game.input(Input::MouseRight, false);
    game.frame(DT);
    // A second press raises it over the raise time.
    window_key(&mut game, KeyCode::KeyB, true);
    game.frame(DT);
    let coming = game.weapon_down().get(&player).map(|d| d.lowered);
    assert!(
        coming.is_some_and(|l| l > 0.9 && l <= 1.0),
        "coming up: {coming:?}"
    );
    window_key(&mut game, KeyCode::KeyB, false);
    frames(&mut game, 16);
    assert!(
        !game.weapon_down().contains_key(&player),
        "up again: {:?}",
        game.weapon_down()
    );
    assert_eq!(game.held().unwrap().down, 0.0);
    // The run's pose: running, the weapon is down by the run, and up again after it.
    game.input(Input::KeyW, true);
    game.input(Input::ShiftLeft, true);
    game.frame(DT);
    game.frame(DT);
    assert_eq!(
        game.weapon_down().get(&player).map(|d| d.run),
        Some(1.0),
        "down by the run: {:?}",
        game.weapon_down()
    );
    assert_eq!(game.held().unwrap().run, 1.0);
    game.input(Input::KeyW, false);
    game.input(Input::ShiftLeft, false);
    // The tick the run stops, then the first of the raise (the record reaches the simulation
    // with its next tick).
    frames(&mut game, 2);
    assert!(
        game.weapon_down()
            .get(&player)
            .is_some_and(|d| d.run > 0.0 && d.run < 1.0),
        "coming up after the run: {:?}",
        game.weapon_down()
    );
    frames(&mut game, 16);
    assert!(!game.weapon_down().contains_key(&player));
    assert_eq!(game.held().unwrap().run, 0.0);
}

#[test]
fn the_held_weapon_sways_with_the_breath_the_simulation_holds() {
    let mut game = Game::open(
        armed_world(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    execute(
        &mut game,
        "input.bind",
        json!({"action": "hold_breath", "binding": "KeyB"}),
    );
    game.frame(DT);
    // A click of the aim button toggles the aim: the breath steadies only while it aims.
    game.aim(true);
    game.aim(false);
    game.frame(DT);
    let aiming = |game: &mut Game| {
        game.session_mut()
            .run("sim.state", &json!({"hash": false}))
            .unwrap()["inputs"][0]["aiming"]
            == json!(true)
    };
    assert!(aiming(&mut game), "aiming");
    // The view turns steadily (the mouse right every frame): the weapon's look hangs behind
    // by a lag the simulation's share of the dispersion scales.
    let turn = |game: &mut Game, frames: usize| {
        for _ in 0..frames {
            game.look(10.0, 0.0);
            game.frame(DT);
        }
        game.held().expect("a held weapon").lag_deg
    };
    let spread = |game: &mut Game| {
        game.session_mut()
            .run("sim.state", &json!({"hash": false}))
            .unwrap()["characters"][0]["breath"]["spread"]
            .as_f64()
            .unwrap_or(1.0)
    };
    let plain = turn(&mut game, 30);
    let scale = plain[1].abs();
    println!("lag with nothing held: {plain:?}");
    assert!(scale > 0.5, "the turn hangs the weapon behind: {plain:?}");
    assert_eq!(spread(&mut game), 1.0);
    // Held for half a second: the ease is over, the share is 0.4.
    game.input(Input::KeyB, true);
    let held = turn(&mut game, 30);
    assert_eq!(spread(&mut game), 0.4);
    println!("lag with the breath held: {held:?}");
    assert!(
        close(held[1], 0.4 * plain[1], 0.05 * scale),
        "held: {held:?} against {plain:?}"
    );
    // Held past the limit (8 s): spent, the share 1.6, worse than before.
    let spent = turn(&mut game, 480 + 30);
    assert_eq!(spread(&mut game), 1.6);
    println!("lag with the breath spent: {spent:?}");
    assert!(
        close(spent[1], 1.6 * plain[1], 0.1 * scale),
        "spent: {spent:?} against {plain:?}"
    );
    // Let go: the breath comes back over 6 s, and with it the lag.
    game.input(Input::KeyB, false);
    let back = turn(&mut game, 360 + 30);
    assert_eq!(spread(&mut game), 1.0, "recovered");
    assert!(
        close(back[1], plain[1], 0.05 * scale),
        "back: {back:?} against {plain:?}"
    );
}

#[test]
fn aimed_the_eye_follows_a_share_of_the_sway_and_the_weapon_hangs_by_the_rest() {
    use gamecraft_render::held::AIM_EYE_FOLLOW;
    let mut game = Game::open(
        armed_world(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    game.frame(DT);
    // The view turns steadily (the mouse right every frame). The camera's yaw is measured off
    // the view's own and the simulation's sight line (which the camera always turns with, hip
    // or aimed: it is where the rounds go): what is left is the eye's part of the weapon's
    // sway, the weapon hanging by the rest.
    let measure = |game: &mut Game| {
        for _ in 0..30 {
            game.look(10.0, 0.0);
            game.frame(DT);
        }
        let camera = game.camera(1.0);
        let ahead = DVec3::from_array(camera.target) - DVec3::from_array(camera.position);
        let eye = yaw_of(ahead.x, ahead.z).unwrap();
        let view = game.controls().view_yaw_deg();
        let sim = game.session().live().expect("a simulation");
        let player = game.player().expect("a player");
        let [_, sight_yaw] = sim.sway_at(player, game.time_s());
        let wrap = |a: f64| (a + 180.0).rem_euclid(360.0) - 180.0;
        let eye = eye - (sight_yaw * 1e-3).to_degrees();
        (
            wrap(eye - view),
            game.held().expect("a held weapon").lag_deg[1],
        )
    };
    let (hip_eye, hip_weapon) = measure(&mut game);
    assert!(
        hip_eye.abs() < 1e-9 && hip_weapon.abs() > 0.5,
        "at the hip the eye follows nothing of the weapon's sway: {hip_eye} and {hip_weapon}"
    );
    game.aim(true);
    game.aim(false);
    let (eye, weapon) = measure(&mut game);
    println!("aimed: the eye turns {eye} degrees, the weapon hangs {weapon} off it");
    let sway = eye + weapon;
    assert!(sway.abs() > 0.5, "{sway}");
    assert!(
        close(eye, AIM_EYE_FOLLOW * sway, 0.02 * sway.abs()),
        "the eye follows {AIM_EYE_FOLLOW} of {sway}: {eye}"
    );
    assert!(
        close(weapon, (1.0 - AIM_EYE_FOLLOW) * sway, 0.02 * sway.abs()),
        "the weapon hangs by the rest: {weapon}"
    );
}

#[test]
fn a_rule_of_the_controls_holds_the_breath_with_the_run_key_while_aiming() {
    // `rules` of a controls file (`docs/design/controls.md`): while the character aims, its
    // run key holds the breath instead of running. Read on both sides: the record the
    // window's bindings give, and what the simulation holds once it is sent.
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {}, "rules": [
                {"while": "aiming", "action": "run", "means": "hold_breath"}]}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    let mut session = gamecraft_engine::Session::new(armed_world());
    session.run("sim.start", &Value::Null).unwrap();
    let player = session
        .current_world()
        .entities()
        .find(|entity| entity.character().is_some())
        .expect("a character")
        .id;
    let breath =
        |record: &crate::input::InputRecord| record.extra.get("hold_breath") == Some(&json!(true));
    // At the hip the run key runs and holds no breath.
    c.input(Input::ShiftLeft, true);
    let r = c.record();
    assert!(
        r.run && !r.aiming && !breath(&r),
        "at the hip: run {}, aiming {}, breath {}",
        r.run,
        r.aiming,
        breath(&r)
    );
    r.send(&mut session, player).unwrap();
    let input = session.live().unwrap().input(player).unwrap();
    assert!(input.run && !input.hold_breath && !input.aiming);
    // A click of the aim button toggles the aim on: the same key now holds the breath.
    c.set_aim(true);
    c.set_aim(false);
    let r = c.record();
    assert!(
        !r.run && r.aiming && breath(&r),
        "aiming: run {}, aiming {}, breath {}",
        r.run,
        r.aiming,
        breath(&r)
    );
    r.send(&mut session, player).unwrap();
    let input = session.live().unwrap().input(player).unwrap();
    assert!(!input.run && input.hold_breath && input.aiming);
    // Let go: the breath is let go; the aim stays on.
    c.input(Input::ShiftLeft, false);
    let r = c.record();
    assert!(!r.run && r.aiming && !breath(&r));
}

#[test]
fn the_plain_wheel_steps_the_pace_a_step_a_tick() {
    let mut c = Controls::new(0.0);
    assert_eq!(c.record().pace_adjust, 0, "nothing asked");
    c.wheel(true);
    let r = c.record();
    assert_eq!(r.pace_adjust, 1, "up: a step faster");
    assert_eq!(r.stance_adjust, 0, "the stance's axis is bound to nothing");
    assert!(
        !r.extra.contains_key("pace_adjust"),
        "a field of the record's own"
    );
    c.ticked();
    assert_eq!(c.record().pace_adjust, 0, "read for one tick");
    c.wheel(false);
    assert_eq!(c.record().pace_adjust, -1, "down: a step slower");
    c.ticked();
    assert_eq!(c.record().pace_adjust, 0);
    // Two notches before one tick are two steps, one a tick.
    c.wheel(true);
    c.wheel(true);
    assert_eq!(c.record().pace_adjust, 1);
    c.ticked();
    assert_eq!(
        c.record().pace_adjust,
        1,
        "the second notch waits for its tick"
    );
    c.ticked();
    assert_eq!(c.record().pace_adjust, 0);
    // The tick that ran takes one of the steps asked for, the rest wait.
    c.wheel(false);
    c.wheel(false);
    c.wheel(false);
    for _ in 0..3 {
        assert_eq!(c.record().pace_adjust, -1);
        c.ticked();
    }
    assert_eq!(c.record().pace_adjust, 0, "three notches, three ticks");
    // What the engine gets: a parameter of `sim.input`, only when its spec lists it.
    let own = c.record().params(EntityId(1));
    assert!(own.get("pace_adjust").is_none() && own.get("jump").is_some());
    let all = c.record().params_for(EntityId(1), |_| true);
    assert_eq!(all["pace_adjust"], 0);
    let some = c
        .record()
        .params_for(EntityId(1), |name| name == "pace_adjust");
    assert!(some.get("pace_adjust").is_some() && some.get("reload").is_none());
    // Letting go of everything (the window lost the focus) drops a notch that was not read
    // yet, as it drops the look's pending change.
    c.wheel(true);
    c.release_all();
    assert_eq!(c.record().pace_adjust, 0);
}

#[test]
fn the_wheel_sets_the_pace_the_character_walks_at() {
    let mut game = Game::new(example_world());
    game.frame(DT);
    assert_eq!(
        stored_pace(&mut game),
        None,
        "nothing is sent until the controls change"
    );
    // Two notches up from nothing change nothing (the whole walk is the top).
    game.wheel(true);
    game.wheel(true);
    frames(&mut game, 8);
    assert_eq!(stored_pace(&mut game), Some(json!(1.0)));
    // Two notches down are two steps of the ladder, one a tick, whatever frames they fall
    // in: a quarter of the walk is skipped on the way, and the step asked for is spent.
    game.wheel(false);
    game.wheel(false);
    frames(&mut game, 8);
    assert_eq!(stored_pace(&mut game), Some(json!(0.5)));
    assert_eq!(stored_field(&mut game, "pace_adjust"), Some(json!(0)));
    // Up a step, then on to the whole walk: no further than it.
    game.wheel(true);
    frames(&mut game, 4);
    assert_eq!(stored_pace(&mut game), Some(json!(0.75)));
    for _ in 0..4 {
        game.wheel(true);
    }
    frames(&mut game, 8);
    assert_eq!(stored_pace(&mut game), Some(json!(1.0)));
    assert_eq!(stored_field(&mut game, "pace_adjust"), Some(json!(0)));
    assert_eq!(
        stored_field(&mut game, "forward"),
        Some(json!(0.0)),
        "the wheel only sets the pace: nobody walks"
    );
    // And the way follows: the same frames of walking cover half the ground at half the pace.
    let scout = game.player().unwrap();
    game.key(Key::Forward, true);
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    frames(&mut game, 60);
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    let whole = start[2] - end[2];
    game.key(Key::Forward, false);
    assert!(
        whole > 0.8 && whole < 1.1 * 1.6,
        "about a second north: {whole}"
    );
    game.wheel(false);
    game.wheel(false);
    frames(&mut game, 8);
    assert_eq!(stored_pace(&mut game), Some(json!(0.5)));
    game.key(Key::Forward, true);
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    frames(&mut game, 60);
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    let half = start[2] - end[2];
    assert!(
        half / whole > 0.42 && half / whole < 0.58,
        "half the way: {half} against {whole}"
    );
}

/// A field of the input stored for the player (`None` when nothing is stored), with the whole
/// state in the message when the field is not there.
fn stored_field(game: &mut Game, field: &str) -> Option<Value> {
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let player = game.player().unwrap().0;
    state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["entity"] == json!(player))
        .and_then(|i| i.get(field).cloned())
        .filter(|v| !v.is_null())
        .or_else(|| panic!("no stored `{field}` for entity {player}: {state}"))
}

/// The pace stored for the player (`None` when nothing is stored).
fn stored_pace(game: &mut Game) -> Option<Value> {
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let player = game.player().unwrap().0;
    state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["entity"] == json!(player))
        .map(|i| i["pace"].clone())
}

#[test]
fn a_tap_fires_once_on_a_release_before_the_hold_s_time_and_never_at_or_after_it() {
    // R tapped reloads and R held holds the breath: two bindings of one key, a press one or
    // the other by its time (`docs/design/controls.md`).
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "hold_ms": 200, "bindings": {
                "reload": [{"input": "KeyR", "trigger": "tap"}],
                "hold_breath": [{"input": "KeyR", "trigger": "hold"}]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    let on = |c: &Controls, action: &str| c.record().extra.get(action) == Some(&json!(true));
    // One press held for `held_ms`, then let go: what is on just before and just after.
    let press = |c: &mut Controls, held_ms: f64| {
        c.input(Input::KeyR, true);
        c.advance_ms(held_ms);
        let during = (on(c, "reload"), on(c, "hold_breath"));
        c.input(Input::KeyR, false);
        let after = (on(c, "reload"), on(c, "hold_breath"));
        (during, after)
    };
    // Let go within the time: nothing while it is down, then the tap, once.
    let (during, after) = press(&mut c, 100.0);
    assert_eq!(during, (false, false), "a tap fires on the release");
    assert_eq!(after, (true, false), "the tap");
    c.ticked();
    assert_eq!(
        (on(&c, "reload"), on(&c, "hold_breath")),
        (false, false),
        "one tick"
    );
    // One millisecond before the hold's time is still a tap.
    assert_eq!(press(&mut c, 199.0), ((false, false), (true, false)));
    c.ticked();
    // Exactly the hold's time is the hold's: it was on, and the release fires no tap.
    assert_eq!(press(&mut c, 200.0), ((false, true), (false, false)));
    // So is a tick past it.
    assert_eq!(press(&mut c, 216.0), ((false, true), (false, false)));
}

#[test]
fn a_press_of_jump_stands_a_crouched_character_up_and_never_jumps_from_that_hold() {
    // Crouch held by a key and prone on a toggle, as a pack or a user may bind them.
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {
                "crouch": ["KeyC"],
                "prone": [{"input": "KeyZ", "trigger": "toggle"}]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    // Crouched by the held key.
    c.input(Input::KeyC, true);
    assert_eq!(c.record().stance, Some("crouch"));
    c.ticked();
    // Space pressed: the stance is named standing in that record, and it is no jump.
    c.input(Input::Space, true);
    let r = c.record();
    assert_eq!((r.stance, r.jump), (Some("stand"), false));
    c.ticked();
    // Held on: no jump, and the crouch key held on names nothing more.
    assert!((c.record().stance, c.record().jump) == (None, false));
    c.ticked();
    assert!((c.record().stance, c.record().jump) == (None, false));
    // Let go of both: the hold is forgotten, and the next press is a jump.
    c.input(Input::Space, false);
    c.input(Input::KeyC, false);
    c.ticked();
    c.ticked();
    c.input(Input::Space, true);
    assert!((c.record().stance, c.record().jump) == (None, true));
    c.input(Input::Space, false);
    c.ticked();
    // Prone toggled on: a press of jump stands up and turns the toggle off, so one press
    // lies down again.
    c.input(Input::KeyZ, true);
    c.input(Input::KeyZ, false);
    assert_eq!(c.record().stance, Some("prone"));
    c.ticked();
    c.input(Input::Space, true);
    assert_eq!((c.record().stance, c.record().jump), (Some("stand"), false));
    c.ticked();
    c.input(Input::Space, false);
    c.ticked();
    assert_eq!(
        c.record().stance,
        None,
        "the toggle is off: nothing is asked"
    );
    c.input(Input::KeyZ, true);
    c.input(Input::KeyZ, false);
    assert_eq!(
        c.record().stance,
        Some("prone"),
        "one press lies down again"
    );
}

#[test]
fn stance_cycle_uses_one_key_for_taps_and_holds() {
    let mut map = ActionMap::defaults();
    map.set_pack(
        Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"]}}"#)
            .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));

    fn gesture(c: &mut Controls, hold: bool, expected: &str) {
        c.input(Input::KeyC, true);
        assert_eq!(c.record().stance, None, "nothing on press");
        c.ticked();
        if hold {
            c.advance_ms(HOLD_MS);
        } else {
            c.advance_ms(HOLD_MS - 1.0);
            c.input(Input::KeyC, false);
        }
        assert_eq!(c.record().stance, Some(expected));
        c.ticked();
        c.input(Input::KeyC, false);
        assert_eq!(c.record().stance, None, "release does not undo the gesture");
        c.ticked();
        assert_eq!(c.record().stance, None, "stance remains latched");
    }

    gesture(&mut c, false, "crouch"); // stand -> crouch
    gesture(&mut c, false, "stand"); // crouch -> stand
    gesture(&mut c, true, "prone"); // stand -> prone
    gesture(&mut c, true, "stand"); // prone -> stand
    gesture(&mut c, false, "crouch");
    gesture(&mut c, true, "prone"); // crouch -> prone
    gesture(&mut c, false, "crouch"); // prone -> crouch
}

/// C as the one key of the stance: tapped it crouches, held it lies down.
fn one_stance_key() -> Controls {
    let mut map = ActionMap::defaults();
    map.set_pack(
        Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"]}}"#)
            .unwrap(),
    );
    Controls::with_map(0.0, Arc::new(map))
}

/// What the one stance key asked for: C went down at `down_ms` and up `held_ms` later, in a
/// window whose frames take `frame_ms`. As the platform does it: what happened during a frame
/// is handed over once that frame is done, before the next one begins, and each frame gives
/// the simulation a tick. `dated` says whether the events carry their own time.
fn stance_asked_at(frame_ms: f64, down_ms: f64, held_ms: f64, dated: bool) -> Option<&'static str> {
    let mut c = one_stance_key();
    let events = [(down_ms, true), (down_ms + held_ms, false)];
    let mut asked = None;
    for frame in 1..20 {
        let (begun, now) = (f64::from(frame - 1) * frame_ms, f64::from(frame) * frame_ms);
        for (at, pressed) in events {
            if at > begun && at <= now {
                c.happened(Seen::handed_over(now - begun, dated.then_some(now - at)));
                c.input(Input::KeyC, pressed);
            }
        }
        c.advance_ms(frame_ms);
        asked = asked.or(c.record().stance);
        c.ticked();
    }
    asked
}

#[test]
fn a_press_is_a_tap_or_a_hold_by_its_own_time_however_long_a_frame_takes() {
    // From a play test at 7 to 10 frames a second: short taps of the stance key lay the
    // character down, for a press counted from the frame before it.
    for frame_ms in [16.0, 100.0, 140.0, 170.0] {
        for dated in [false, true] {
            for step in 1..=20 {
                let down_ms = frame_ms * f64::from(step) / 20.0;
                for held_ms in [40.0, 120.0, 190.0] {
                    assert_eq!(
                        stance_asked_at(frame_ms, down_ms, held_ms, dated),
                        Some("crouch"),
                        "frames of {frame_ms} ms, down at {down_ms} for {held_ms} ms, \
                         dated: {dated}"
                    );
                }
                // A hold is one as soon as the events say so; undated, once the frames can
                // tell: at most a frame to hear of the press and one to hear of the release.
                let held_ms = if dated {
                    HOLD_MS + 5.0
                } else {
                    HOLD_MS + 2.0 * frame_ms + 5.0
                };
                assert_eq!(
                    stance_asked_at(frame_ms, down_ms, held_ms, dated),
                    Some("prone"),
                    "frames of {frame_ms} ms, down at {down_ms} for {held_ms} ms, dated: {dated}"
                );
            }
        }
    }
}

#[test]
fn a_press_and_its_release_within_one_frame_are_not_lost() {
    // The trigger: a click shorter than the frame fires a shot, once.
    let mut c = Controls::new(0.0);
    c.advance_ms(140.0);
    c.happened(Seen::handed_over(140.0, None));
    c.input(Input::MouseLeft, true);
    c.input(Input::MouseLeft, false);
    c.advance_ms(140.0);
    assert!(c.record().fire, "the click reaches the frame's tick");
    c.ticked();
    assert!(!c.record().fire, "one tick");
    // A click made while the game is paused, or on a menu over it, is no shot afterwards.
    let mut game = Game::new(example_world());
    game.frame(DT);
    for screen in [Key::Pause, Key::Release] {
        game.key(screen, true);
        game.key(screen, false);
        game.input(Input::MouseLeft, true);
        game.input(Input::MouseLeft, false);
        game.key(screen, true);
        game.key(screen, false);
        // Less than a tick: the record the next one will run with is stored.
        game.frame(DT / 4.0);
        assert_eq!(stored_input(&mut game)["fire"], json!(false), "{screen:?}");
        game.frame(DT);
    }
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    game.frame(DT / 4.0);
    assert_eq!(
        stored_input(&mut game)["fire"],
        json!(true),
        "a click is a shot"
    );
    // A hold that began and ended within a long frame, by the events' own time.
    let mut c = one_stance_key();
    c.happened(Seen::at(10.0));
    c.input(Input::KeyC, true);
    c.happened(Seen::at(10.0 + HOLD_MS));
    c.input(Input::KeyC, false);
    c.advance_ms(300.0);
    assert_eq!(c.record().stance, Some("prone"));
    // Two taps within one frame are a double tap (Alt latches the free look), and two that
    // the events date too far apart are not.
    for (gap_ms, latched) in [(DOUBLE_TAP_MS - 20.0, true), (DOUBLE_TAP_MS + 20.0, false)] {
        let mut c = Controls::new(0.0);
        for down_ms in [10.0, 10.0 + gap_ms] {
            c.happened(Seen::at(down_ms));
            c.input(Input::AltLeft, true);
            c.happened(Seen::at(down_ms + 40.0));
            c.input(Input::AltLeft, false);
        }
        c.advance_ms(500.0);
        let yaw = c.yaw_deg();
        c.look(100.0, 0.0);
        assert_eq!(close(c.yaw_deg(), yaw, 1e-9), latched, "{gap_ms} ms apart");
    }
}

#[test]
fn two_taps_are_a_double_tap_at_long_frames_too() {
    // 200 ms apart at 170 ms frames, wherever they fall: the frames that hear of them are up
    // to two apart, 340 ms.
    let frame_ms = 170.0;
    for step in 1..=20 {
        let first = frame_ms * f64::from(step) / 20.0;
        let mut c = Controls::new(0.0);
        for frame in 1..6 {
            let (begun, now) = (f64::from(frame - 1) * frame_ms, f64::from(frame) * frame_ms);
            for (at, pressed) in [
                (first, true),
                (first + 60.0, false),
                (first + 200.0, true),
                (first + 260.0, false),
            ] {
                if at > begun && at <= now {
                    c.happened(Seen::handed_over(now - begun, None));
                    c.input(Input::AltLeft, pressed);
                }
            }
            c.advance_ms(frame_ms);
            c.ticked();
        }
        let yaw = c.yaw_deg();
        c.look(100.0, 0.0);
        assert!(close(c.yaw_deg(), yaw, 1e-9), "first tap at {first} ms");
    }
}

#[test]
fn a_pad_s_buttons_keep_their_order_and_their_time_within_a_frame() {
    use crate::pad::{PadState, PadStep};
    let step = |state: PadState, age_ms: f64| PadStep {
        state,
        age_ms: Some(age_ms),
    };
    let south = PadState {
        south: true,
        ..PadState::default()
    };
    let now = PadStep::default();
    let start = PadState {
        start: true,
        ..PadState::default()
    };
    // One button for the stance: a tap crouches, a hold lies down.
    let mut game = Game::new(example_world());
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["PadSouth"], "jump": []}}"#
            .to_string(),
    ));
    game.frame(DT);
    game.pad_steps(
        &[step(south, 130.0), step(PadState::default(), 10.0), now],
        0.14,
    );
    game.frame(0.14);
    assert_eq!(stored_input(&mut game)["stance"], "crouch", "120 ms: a tap");
    game.pad_steps(
        &[step(south, 230.0), step(PadState::default(), 10.0), now],
        0.25,
    );
    game.frame(0.25);
    assert_eq!(stored_input(&mut game)["stance"], "prone", "220 ms: a hold");
    // Down and up within a frame, the pad at rest again when it is read: not lost.
    let _ = game.take_notices();
    game.pad_steps(
        &[step(start, 90.0), step(PadState::default(), 30.0), now],
        0.14,
    );
    assert!(game.take_notices().iter().any(|line| line == "Paused"));
    // The trigger pulled meanwhile fires nothing once the game goes on; pulled then, it does.
    let pulled = PadState {
        right_trigger: 1.0,
        ..PadState::default()
    };
    let pull = [step(pulled, 90.0), step(PadState::default(), 30.0), now];
    game.pad_steps(&pull, 0.14);
    game.pad_steps(
        &[step(start, 90.0), step(PadState::default(), 30.0), now],
        0.14,
    );
    game.frame(DT / 4.0);
    assert_eq!(stored_input(&mut game)["fire"], json!(false));
    game.pad_steps(&pull, 0.14);
    game.frame(DT / 4.0);
    assert_eq!(stored_input(&mut game)["fire"], json!(true));
}

/// The pad's state with one button down, and a snapshot of it from `age_ms` ago.
fn pad_button(press: fn(&mut crate::pad::PadState)) -> crate::pad::PadState {
    let mut state = crate::pad::PadState::default();
    press(&mut state);
    state
}

fn pad_east(state: &mut crate::pad::PadState) {
    state.east = true;
}

fn pad_south(state: &mut crate::pad::PadState) {
    state.south = true;
}

fn pad_start(state: &mut crate::pad::PadState) {
    state.start = true;
}

fn pad_snapshot(state: crate::pad::PadState, age_ms: f64) -> crate::pad::PadStep {
    crate::pad::PadStep {
        state,
        age_ms: Some(age_ms),
    }
}

/// A pad button still held when the window loses the focus is not a new press when the focus
/// returns: a press counts for the layer that was on top when it went down, and what is held
/// over a lost focus is nothing until it is let go once (`Game::release_keys`). The keys were
/// held to that rule already (2026-12-26): the pad was read every frame and said "held"
/// again, so after every key of it was let go, a button physically down came back as a
/// fresh press. Pad Start held through an alt-tab paused the game twice.
#[test]
fn a_pad_button_held_through_a_lost_focus_is_not_a_new_press() {
    use crate::pad::{PadState, PadStep};
    let step = |state: PadState, age_ms: f64| pad_snapshot(state, age_ms);
    let now = PadStep::default();
    let held = pad_button(pad_start);
    let mut game = Game::new(example_world());
    game.frame(DT);
    assert!(!game.is_paused());
    // Start goes down: the game pauses.
    game.pad_steps(&[step(held, 20.0), now], DT);
    assert!(game.is_paused(), "Start paused the game");
    let _ = game.take_notices();
    // Still down, the window loses the focus and gets it back: nothing happens.
    for _ in 0..3 {
        game.release_keys();
        game.pad_steps(&[now], DT);
        game.frame(DT);
        assert!(
            game.is_paused(),
            "a Start held over a lost focus is not a new press"
        );
    }
    let told = game.take_notices();
    assert!(
        !told
            .iter()
            .any(|line| line == "Resumed" || line == "Paused"),
        "{told:?}"
    );
    // Let go once: still nothing. Pressed again: it acts.
    game.pad_steps(&[step(PadState::default(), 10.0), now], DT);
    assert!(game.is_paused(), "the release is nothing");
    game.pad_steps(&[step(held, 20.0), now], DT);
    assert!(!game.is_paused(), "a new press resumes the game");
    game.pad_steps(&[now], DT);
    game.pad_steps(&[step(PadState::default(), 10.0), now], DT);
}

/// A pad button held over a change of the top layer counts for the layer it went down under:
/// the jump button held when the pause menu closed does not make the character jump, and the
/// map button held when the map closed does not open it again. Let go once first.
#[test]
fn a_pad_button_held_over_a_closed_screen_is_not_a_new_press() {
    use crate::pad::{PadState, PadStep};
    let step = |state: PadState, age_ms: f64| pad_snapshot(state, age_ms);
    let now = PadStep::default();
    let rest = || step(PadState::default(), 10.0);
    let south = pad_button(pad_south);
    // Jump held while the pause menu opens, and still held when it closes. Escape opens the
    // menu (P is the pause without a menu).
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    assert!(game.menu_open(), "Escape opened the pause menu");
    // The pad's south button goes down under the menu: that press is the menu's (it selects
    // and presses a row), and the game's layer sees nothing of it.
    game.pad_steps(&[step(south, 20.0), now], DT);
    game.frame(DT);
    assert!(
        game.menu_open(),
        "the menu is still open: the press was the menu's"
    );
    // Close the menu with Escape, the button still down.
    let _ = game.input(Input::Escape, true);
    let _ = game.input(Input::Escape, false);
    assert!(
        !game.menu_open(),
        "the menu is closed: {:?}",
        game.take_notices()
    );
    let before = stored_input(&mut game);
    for _ in 0..5 {
        game.pad_steps(&[now], DT);
        game.frame(DT);
    }
    let after = stored_input(&mut game);
    assert_eq!(
        after.get("jump"),
        Some(&json!(false)),
        "a jump held over the menu's closing does not jump: {before:?} {after:?}"
    );
    // Let go once, then press and keep it down: it jumps.
    game.pad_steps(&[rest()], DT);
    game.pad_steps(&[step(south, 20.0), step(south, 0.0)], DT);
    game.frame(DT);
    assert_eq!(stored_input(&mut game).get("jump"), Some(&json!(true)));
    game.pad_steps(&[rest()], DT);

    // The map: Pad East opens it; the same button held when the map closes opens it no more.
    let (_tmp, mut game) = game_with_a_map("held", None);
    let east = pad_button(pad_east);
    // A press kept down: the map opens.
    game.pad_steps(&[step(east, 20.0), step(east, 0.0)], DT);
    assert!(game.map_open(), "Pad East opened the map");
    let _ = game.input(Input::Escape, true);
    let _ = game.input(Input::Escape, false);
    assert!(!game.map_open(), "Escape closed the map");
    // Still down through frames: the map stays closed, for its press was the map's.
    for _ in 0..5 {
        game.pad_steps(&[step(east, 0.0)], DT);
        game.frame(DT);
        assert!(
            !game.map_open(),
            "an East held over the map's closing does not open it again"
        );
    }
    // Let go once, then press: it opens.
    game.pad_steps(&[rest()], DT);
    game.pad_steps(&[step(east, 20.0), step(east, 0.0)], DT);
    assert!(game.map_open(), "let go once, a new press opens it");
    game.pad_steps(&[rest()], DT);
}

/// A stick held over a change of layer is not blocked: its value is read as ever, for rest
/// noise would otherwise keep it owed for ever. A trigger is a button made of an axis: held
/// over, it is owed until it drops below the threshold once.
#[test]
fn a_stick_held_over_a_change_of_layer_keeps_its_value_and_a_trigger_is_owed_its_rest() {
    use crate::pad::{PadConfig, PadMapper, PadState};
    let mut controls = Controls::new(0.0);
    let mut mapper = PadMapper::new(PadConfig::default());
    let stick = PadState {
        left_y: 0.8,
        ..PadState::default()
    };
    mapper.update(&stick, 0.016, &mut controls);
    assert!(controls.axis("move_forward") > 0.7);
    // The screen comes: the pad is let go, its sticks at rest and its buttons owed, as
    // `Game::release_keys` does it (the controls first, then the mapper).
    controls.release_all();
    mapper.release();
    assert_eq!(
        controls.axis("move_forward"),
        0.0,
        "let go: the stick is at rest"
    );
    // The same stick, still held: read as ever, not owed.
    mapper.update(&stick, 0.016, &mut controls);
    assert!(
        controls.axis("move_forward") > 0.7,
        "a stick held over is not blocked by rest noise"
    );
    // A trigger held over: owed until it drops below the threshold once.
    let pulled = PadState {
        right_trigger: 1.0,
        ..stick
    };
    mapper.update(&pulled, 0.016, &mut controls);
    assert!(
        controls.is_held(Input::PadRightTrigger2),
        "a new pull counts"
    );
    // The screen comes while it is pulled: let go as `Game::release_keys` does.
    controls.release_all();
    mapper.release();
    assert!(!controls.is_held(Input::PadRightTrigger2), "let go");
    // Still pulled: owed, not a press.
    mapper.update(&pulled, 0.016, &mut controls);
    assert!(
        !controls.is_held(Input::PadRightTrigger2),
        "owed: the press does not count"
    );
    mapper.update(&stick, 0.016, &mut controls);
    mapper.update(&pulled, 0.016, &mut controls);
    assert!(
        controls.is_held(Input::PadRightTrigger2),
        "a new pull counts once the trigger was let go"
    );
}

#[test]
fn stance_cycle_does_not_change_default_bindings() {
    use gamecraft_engine::controls::{Binding, Trigger};
    let map = ActionMap::defaults();
    assert!(map.bindings("stance_cycle").unwrap().0.is_empty());
    assert!(map.bindings("crouch").unwrap().0.is_empty());
    assert!(map.bindings("prone").unwrap().0.is_empty());
    assert_eq!(
        map.bindings("aim").unwrap().0,
        &[
            Binding::trigger(Input::MouseRight, Trigger::Click),
            Binding::press(Input::PadLeftTrigger2)
        ]
    );
    assert_eq!(
        map.bindings("focus").unwrap().0,
        &[Binding::trigger(Input::MouseRight, Trigger::Hold)]
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    c.input(Input::KeyC, true);
    c.advance_ms(HOLD_MS);
    c.input(Input::KeyC, false);
    assert_eq!(c.record().stance, None);
}

#[test]
fn stance_cycle_uses_the_layered_hold_time() {
    let mut map = ActionMap::defaults();
    map.set_pack(
        Layer::parse(
            r#"{"gamecraft_controls":1,"hold_ms":350,"bindings":{"stance_cycle":["KeyC"]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    c.input(Input::KeyC, true);
    c.advance_ms(349.0);
    assert_eq!(c.record().stance, None);
    c.advance_ms(1.0);
    assert_eq!(c.record().stance, Some("prone"));
    c.input(Input::KeyC, false);
    assert_eq!(
        c.record().stance,
        Some("prone"),
        "hold survives a short tick"
    );
    c.ticked();
    assert_eq!(c.record().stance, None);
}

#[test]
fn stance_cycle_uses_the_current_requested_stance_and_jump_stands_once() {
    use gamecraft_sim::stance::Stance;
    let mut map = ActionMap::defaults();
    map.set_pack(
        Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"stance_cycle": ["KeyC"]}}"#)
            .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    c.input(Input::KeyC, true);
    c.input(Input::KeyC, false);
    c.sync_stance(Stance::Crouch);
    assert_eq!(c.record().stance, Some("stand"), "agent requested crouch");
    c.sync_stance(Stance::Stand);
    assert_eq!(
        c.record().stance,
        Some("stand"),
        "pending gesture is stable"
    );
    c.ticked();

    c.sync_stance(Stance::Crouch);
    c.input(Input::Space, true);
    assert_eq!((c.record().stance, c.record().jump), (Some("stand"), false));
    c.ticked();
    assert_eq!((c.record().stance, c.record().jump), (None, false));
    c.input(Input::Space, false);
    c.ticked();
    c.input(Input::Space, true);
    assert!(c.record().jump);
}

#[test]
fn stance_cycle_requires_a_plain_button_binding() {
    for binding in [r#""WheelUp""#, r#"{"input":"KeyC","trigger":"toggle"}"#] {
        let text =
            format!(r#"{{"gamecraft_controls":1,"bindings":{{"stance_cycle":[{binding}]}}}}"#);
        assert!(Layer::parse(&text).unwrap_err().contains("stance_cycle"));
    }
}

#[test]
fn a_long_press_latches_the_stance_it_asked() {
    // One key, two bindings, as a pack or a user may bind them: a tap of C toggles the
    // crouch, holding C past the threshold asks prone once.
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {
                "crouch": [{"input": "KeyC", "trigger": "toggle"}],
                "prone": [{"input": "KeyC", "trigger": "long_press"}]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    // A short tap is the tap's action: the crouch toggles on, and nothing asks prone.
    c.input(Input::KeyC, true);
    assert_eq!(c.record().stance, Some("crouch"));
    c.ticked();
    c.advance_ms(LONG_PRESS_MS - 1.0);
    c.input(Input::KeyC, false);
    assert_eq!(c.record().stance, None, "no long press fired");
    c.ticked();
    assert_eq!(c.record().stance, None, "crouched, as the toggle says");
    // Held past the threshold: the toggle's press asks the crouch off (standing), then prone
    // is asked once.
    c.input(Input::KeyC, true);
    assert_eq!(c.record().stance, Some("stand"), "the toggle flipped off");
    c.ticked();
    c.advance_ms(LONG_PRESS_MS);
    assert_eq!(c.record().stance, Some("prone"));
    c.ticked();
    assert_eq!(
        c.record().stance,
        None,
        "asked once: the hold on repeats nothing and the crouch is not asked back"
    );
    c.ticked();
    assert_eq!(
        c.record().stance,
        None,
        "prone stands while the key is held on"
    );
    // The release of the same press does nothing, and the ticks after it neither.
    c.input(Input::KeyC, false);
    for _ in 0..10 {
        c.ticked();
        assert_eq!(c.record().stance, None, "prone stands");
    }
    // A second long press from prone does what the binding says: the toggle's press asks
    // the crouch, the long press asks prone again, and it latches again.
    c.input(Input::KeyC, true);
    assert_eq!(c.record().stance, Some("crouch"), "the toggle flipped on");
    c.ticked();
    c.advance_ms(LONG_PRESS_MS);
    assert_eq!(c.record().stance, Some("prone"), "it fires again");
    c.ticked();
    c.input(Input::KeyC, false);
    for _ in 0..10 {
        c.ticked();
        assert_eq!(c.record().stance, None, "prone stands");
    }
    // A tap of a plain crouch key that ends before a tick latches the same way: the tick sees
    // the tap, and the ticks after it do not ask the stance back.
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(r#"{"gamecraft_controls": 1, "bindings": {"crouch": ["KeyC"]}}"#).unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    c.input(Input::KeyC, true);
    c.input(Input::KeyC, false);
    assert_eq!(
        c.record().stance,
        Some("crouch"),
        "a tap shorter than a tick reaches one"
    );
    c.ticked();
    for _ in 0..10 {
        c.ticked();
        assert_eq!(c.record().stance, None, "crouched, as the tap asked");
    }
}

#[test]
fn a_tap_of_vault_is_one_tick_of_the_record_and_goes_to_sim_input() {
    let mut c = Controls::new(0.0);
    assert_eq!(c.record().extra["vault"], json!(false));
    c.input(Input::KeyV, true);
    c.input(Input::KeyV, false);
    assert_eq!(
        c.record().extra["vault"],
        json!(true),
        "a tap shorter than a tick"
    );
    let all = c.record().params_for(EntityId(1), |name| name == "vault");
    assert_eq!(all["vault"], json!(true));
    let none = c.record().params_for(EntityId(1), |_| false);
    assert!(none.get("vault").is_none(), "only what the engine lists");
    c.ticked();
    assert_eq!(c.record().extra["vault"], json!(false), "one tick");
    // Through the engine: the field is listed and stored.
    let mut world = World::new("vault", 1);
    let id = world
        .add_entity(EntityDraft {
            name: "hero".to_string(),
            position: [0.0; 3],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut session = gamecraft_engine::Session::new(world);
    session.run("sim.start", &json!({})).unwrap();
    c.input(Input::KeyV, true);
    c.input(Input::KeyV, false);
    let stored = c.record().send(&mut session, id).unwrap();
    assert_eq!(stored["vault"], json!(true));
}

#[test]
fn the_eye_keeps_more_than_the_near_plane_of_a_picture_from_what_is_solid() {
    const {
        assert!(
            gamecraft_sim::stance::EYE_CLEARANCE_M > gamecraft_render::NEAR_EYE_M,
            "a leaning or rising eye stays beyond the near plane"
        );
    };
    assert_eq!(gamecraft_render::NEAR_EYE_M, 0.01);
}

#[test]
fn the_aim_button_runs_through_the_map_and_the_left_trigger_no_longer_runs() {
    let mut c = Controls::new(0.0);
    // A click of the right mouse button toggles the aim, on its release: the press alone
    // does nothing, and a release at 150 ms is a click.
    c.set_aim(true);
    assert!(!c.record().aiming && !c.focusing(), "nothing on the press");
    c.advance_ms(150.0);
    c.set_aim(false);
    assert!(c.record().aiming, "toggled on the release");
    assert!(!c.focusing());
    c.ticked();
    assert!(c.record().aiming, "latched");
    // Held past the click's time (200 ms): the view focuses and the aim is never toggled.
    c.set_aim(true);
    c.advance_ms(HOLD_MS - 1.0);
    assert!(!c.focusing());
    c.advance_ms(150.0);
    assert!(c.focusing(), "on from the hold's time");
    assert!(c.record().aiming, "a hold never toggles the aim");
    c.set_aim(false);
    assert!(
        !c.focusing() && c.record().aiming,
        "the release of a hold is no click"
    );
    // A second click toggles the aim off: a release at 250 ms of its press would be none.
    c.set_aim(true);
    c.advance_ms(250.0);
    c.set_aim(false);
    assert!(c.record().aiming, "250 ms is a hold, not a click");
    c.set_aim(true);
    c.set_aim(false);
    assert!(!c.record().aiming, "a click again: off");
    // The pad's left trigger aims while it is held; the stick's click runs.
    c.input(Input::PadLeftTrigger2, true);
    let r = c.record();
    assert!(r.aiming && !r.run);
    c.input(Input::PadLeftThumb, true);
    assert!(c.record().run);
    c.release_all();
    let r = c.record();
    assert!(!r.aiming && !r.run);
}

#[test]
fn the_stance_buttons_the_lean_and_the_free_look_reach_the_simulation_s_fields() {
    let mut map = ActionMap::defaults();
    map.set_user(
        Layer::parse(
            r#"{"gamecraft_controls": 1, "bindings": {
            "crouch": ["KeyC"],
            "prone": ["KeyZ"],
            "stance_up": ["Equal"],
            "stance_down": ["Minus"],
            "stance_adjust": ["ctrl+WheelUp"],
            "lean_left": ["KeyQ"],
            "lean_right": ["KeyB"]}}"#,
        )
        .unwrap(),
    );
    let mut c = Controls::with_map(0.0, Arc::new(map));
    // A stance button gives one notch on its press, however long it is held.
    c.input(Input::Equal, true);
    assert_eq!(c.record().stance_adjust, 1);
    c.ticked();
    assert_eq!(c.record().stance_adjust, 0, "held on: no second step");
    c.input(Input::Equal, false);
    c.input(Input::Minus, true);
    assert_eq!(c.record().stance_adjust, -1);
    c.ticked();
    c.input(Input::Minus, false);
    // Crouch and prone name the stance; prone wins while both are held; letting go stands.
    c.input(Input::KeyC, true);
    assert_eq!(c.record().stance, Some("crouch"));
    c.ticked();
    c.input(Input::KeyZ, true);
    assert_eq!(c.record().stance, Some("prone"));
    c.ticked();
    c.input(Input::KeyC, false);
    assert_eq!(c.record().stance, None, "still prone");
    c.input(Input::KeyZ, false);
    assert_eq!(c.record().stance, Some("stand"));
    c.ticked();
    // The lean buttons lean on and let go (a button seen held by a tick is off at once when
    // let go; a tap shorter than a tick lasts that tick).
    c.input(Input::KeyQ, true);
    assert_eq!(c.record().lean_adjust, -1);
    c.ticked();
    c.input(Input::KeyB, true);
    c.ticked();
    assert_eq!(c.record().lean_adjust, 0, "both: neither");
    c.input(Input::KeyQ, false);
    assert_eq!(c.record().lean_adjust, 1);
    c.input(Input::KeyB, false);
    assert_eq!(c.record().lean_adjust, 0);
    // Free look (Alt held): the mouse turns the head, not the body; the view follows the
    // head; let go, and the head looks forward again.
    let (yaw, pitch) = (c.yaw_deg(), c.pitch_deg());
    c.input(Input::AltLeft, true);
    c.advance_ms(250.0);
    c.look(100.0, -50.0);
    let r = c.record();
    assert!((r.yaw_deg, r.pitch_deg) == (yaw, pitch), "the body stays");
    assert!(
        close(r.head_yaw_deg, -12.0, 1e-9) && close(r.head_pitch_deg, 6.0, 1e-9),
        "{:?}",
        (r.head_yaw_deg, r.head_pitch_deg)
    );
    assert!(close(
        c.view_yaw_deg(),
        gamecraft_math::wrap_deg(yaw - 12.0),
        1e-9
    ));
    assert!(close(c.view_pitch_deg(), pitch + 6.0, 1e-9));
    c.input(Input::AltLeft, false);
    c.ticked();
    let r = c.record();
    assert!(r.head_yaw_deg == 0.0 && r.head_pitch_deg == 0.0);
    assert!(close(c.view_yaw_deg(), c.yaw_deg(), 1e-9));
}

#[test]
fn the_controls_take_the_look_as_the_camera_says() {
    // `docs/design/camera.md`, *Look*: the camera in use says how much of the look is taken.
    use gamecraft_world::CameraLook;
    let mut c = Controls::new(0.0);
    assert_eq!(
        c.look_taken(),
        CameraLook::Free,
        "a player's rig, until the window says otherwise"
    );
    c.set_look(CameraLook::None);
    c.look(100.0, -50.0);
    c.pad_look(10.0, 5.0);
    assert!(
        (c.yaw_deg(), c.pitch_deg()) == (0.0, 0.0),
        "the mouse and the stick turn nothing"
    );
    // Free look held: the head does not turn either.
    c.input(Input::AltLeft, true);
    c.advance_ms(250.0);
    c.look(100.0, -50.0);
    let r = c.record();
    assert!(
        c.held("free_look") && r.head_yaw_deg == 0.0 && r.head_pitch_deg == 0.0,
        "{r:?}"
    );
    // The keys are not the look's.
    c.key(Key::Forward, true);
    assert_eq!(c.record().forward, 1.0);
    c.key(Key::Forward, false);
    // A camera that takes the heading only: the head's yaw turns (free look is held), its
    // pitch does not.
    c.set_look(CameraLook::Yaw);
    c.look(100.0, -50.0);
    let r = c.record();
    assert!(
        close(r.head_yaw_deg, -12.0, 1e-9) && r.head_pitch_deg == 0.0,
        "{r:?}"
    );
    assert!(
        (c.yaw_deg(), c.pitch_deg()) == (0.0, 0.0),
        "free look: the body stays"
    );
    // Let go of free look: the heading is the body's, and the tilt is still dropped.
    c.input(Input::AltLeft, false);
    c.ticked();
    c.look(-100.0, -50.0);
    assert!(
        close(c.yaw_deg(), 12.0, 1e-9) && c.pitch_deg() == 0.0,
        "{} {}",
        c.yaw_deg(),
        c.pitch_deg()
    );
    // Every look again: the tilt returns with it.
    c.set_look(CameraLook::Free);
    c.look(0.0, -50.0);
    assert!(close(c.pitch_deg(), 6.0, 1e-9), "{}", c.pitch_deg());
}

/// A key event of `code` as the window's own handler takes it ([`crate::keys::key_event`]):
/// the code the event loop runs, without a window.
fn window_key(game: &mut Game, code: KeyCode, pressed: bool) -> bool {
    crate::keys::key_event(game, &PhysicalKey::Code(code), pressed, false, None)
}

/// The head's turn apart from the body in the input stored for the player, degrees
/// (`head_yaw_deg`, 0 while free look is not on).
fn stored_head_yaw(game: &mut Game) -> f64 {
    stored_input(game)["head_yaw_deg"].as_f64().unwrap_or(0.0)
}

/// Twenty frames: past the hold of a `hold` binding ([`HOLD_MS`]) at sixty a second.
fn held_a_while(game: &mut Game) {
    for _ in 0..20 {
        game.frame(DT);
    }
}

#[test]
fn a_held_alt_reaches_free_look_from_its_key_event_and_from_the_modifiers_alone() {
    // What most desktops give: the key's own event, then the change of the modifiers.
    let mut game = Game::new(example_world());
    game.frame(DT);
    assert!(!window_key(&mut game, KeyCode::AltLeft, true));
    crate::keys::modifiers_changed(&mut game, false, false, true);
    held_a_while(&mut game);
    game.look(100.0, 0.0);
    game.frame(DT);
    let turned = stored_head_yaw(&mut game);
    assert!(
        close(turned, -12.0, 1e-9),
        "the mouse turns the head while Alt is held: {turned}"
    );
    window_key(&mut game, KeyCode::AltLeft, false);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    game.frame(DT);
    assert_eq!(stored_head_yaw(&mut game), 0.0, "let go: forward again");

    // What a desktop that keeps a lone Alt to itself gives: the modifiers alone (a play test
    // on KDE Plasma: neither a held Alt nor a double tap did anything in the native window).
    let mut game = Game::new(example_world());
    game.frame(DT);
    crate::keys::modifiers_changed(&mut game, false, false, true);
    held_a_while(&mut game);
    game.look(100.0, 0.0);
    game.frame(DT);
    let turned = stored_head_yaw(&mut game);
    assert!(
        close(turned, -12.0, 1e-9),
        "the mouse turns the head while the modifiers say Alt is held: {turned}"
    );
    crate::keys::modifiers_changed(&mut game, false, false, false);
    game.frame(DT);
    assert_eq!(stored_head_yaw(&mut game), 0.0, "let go: forward again");
    // A double tap latches free look, from the modifiers alone too.
    crate::keys::modifiers_changed(&mut game, false, false, true);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    crate::keys::modifiers_changed(&mut game, false, false, true);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    held_a_while(&mut game);
    game.look(100.0, 0.0);
    game.frame(DT);
    let turned = stored_head_yaw(&mut game);
    assert!(
        close(turned, -12.0, 1e-9),
        "latched by the double tap: the key is up and the head still turns: {turned}"
    );
    // A second double tap unlatches it.
    crate::keys::modifiers_changed(&mut game, false, false, true);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    crate::keys::modifiers_changed(&mut game, false, false, true);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    game.frame(DT);
    assert_eq!(
        stored_head_yaw(&mut game),
        0.0,
        "the head looks forward again"
    );
    game.look(100.0, 0.0);
    game.frame(DT);
    assert_eq!(
        stored_head_yaw(&mut game),
        0.0,
        "the body turns, not the head"
    );

    // The other way round: the key's events come and the modifiers say nothing new of them.
    let mut game = Game::new(example_world());
    game.frame(DT);
    window_key(&mut game, KeyCode::AltRight, true);
    held_a_while(&mut game);
    game.look(100.0, 0.0);
    game.frame(DT);
    assert!(
        close(stored_head_yaw(&mut game), -12.0, 1e-9),
        "the right Alt key alone"
    );
    window_key(&mut game, KeyCode::AltRight, false);
    game.frame(DT);
    assert_eq!(stored_head_yaw(&mut game), 0.0);
}

#[test]
fn a_modifier_the_modifiers_announce_still_modifies_other_bindings() {
    // Alt and W run, bound by a user; the Alt comes from the modifiers alone, W from its key.
    let mut game = Game::new(example_world());
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"run": [{"input": "KeyW", "modifiers": ["alt"]}]}}"#
            .to_string(),
    ));
    game.frame(DT);
    window_key(&mut game, KeyCode::KeyW, true);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["run"],
        json!(false),
        "W alone is not Alt and W"
    );
    window_key(&mut game, KeyCode::KeyW, false);
    crate::keys::modifiers_changed(&mut game, false, false, true);
    window_key(&mut game, KeyCode::KeyW, true);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["run"],
        json!(true),
        "Alt and W runs"
    );
    // The modifiers say Alt is let go while W is held on: the binding follows its press, as
    // ever (the release goes to the binding that won the press), and W pressed again without
    // Alt does nothing.
    crate::keys::modifiers_changed(&mut game, false, false, false);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["run"],
        json!(true),
        "won by the press: held on"
    );
    window_key(&mut game, KeyCode::KeyW, false);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["run"], json!(false));
    window_key(&mut game, KeyCode::KeyW, true);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["run"],
        json!(false),
        "no Alt: nothing"
    );
    window_key(&mut game, KeyCode::KeyW, false);
    // Both kinds of event for one press: the second is no new press (the toggle of a crouch
    // bound to Alt flips once).
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {
            "run": [], "crouch": [{"input": "AltLeft", "trigger": "toggle"}]}}"#
            .to_string(),
    ));
    game.frame(DT);
    window_key(&mut game, KeyCode::AltLeft, true);
    crate::keys::modifiers_changed(&mut game, false, false, true);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["stance"],
        json!("crouch"),
        "flipped once"
    );
    window_key(&mut game, KeyCode::AltLeft, false);
    crate::keys::modifiers_changed(&mut game, false, false, false);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["stance"],
        json!("crouch"),
        "a toggle: latched"
    );
    // The modifiers come first, then the key's own event (X11 gives them so): once still.
    crate::keys::modifiers_changed(&mut game, false, false, true);
    window_key(&mut game, KeyCode::AltLeft, true);
    game.frame(DT);
    assert_eq!(
        stored_input(&mut game)["stance"],
        json!("stand"),
        "flipped back once"
    );
    crate::keys::modifiers_changed(&mut game, false, false, false);
    window_key(&mut game, KeyCode::AltLeft, false);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["stance"], json!("stand"));
}

#[test]
fn the_users_controls_are_read_and_a_bad_file_is_told() {
    let mut game = Game::new(example_world());
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"run": ["KeyC"]}}"#.to_string(),
    ));
    assert!(
        !game.take_notices().iter().any(|l| l.contains("not used")),
        "a good file is not told"
    );
    game.frame(DT);
    // Shift no longer runs.
    game.key(Key::Run, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["run"], json!(false));
    game.key(Key::Run, false);
    game.input(Input::KeyC, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["run"], json!(true));
    game.input(Input::KeyC, false);
    // Reset over the control channel: Shift runs again.
    execute(&mut game, "input.reset", json!({}));
    game.key(Key::Run, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["run"], json!(true));
    game.key(Key::Run, false);
    // A file that cannot be used is told once, and the defaults stand.
    let mut other = Game::new(example_world());
    other.read_user_controls(Some("not json".to_string()));
    assert!(
        other
            .take_notices()
            .iter()
            .any(|l| l.contains("not used") && l.contains("not valid JSON")),
        "the bad file is told"
    );
    let reply = execute(&mut other, "input.actions", json!({}));
    assert!(
        reply["actions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["source"] == "default")
    );
    // The map of the game is the host's: a new map is taken over while a key is held.
    let mut third = Game::new(example_world());
    third.key(Key::Forward, true);
    execute(
        &mut third,
        "input.bind",
        json!({"action": "move_forward", "binding": "KeyI"}),
    );
    third.frame(DT);
    assert_eq!(
        stored_input(&mut third)["forward"],
        json!(1.0),
        "W is held still"
    );
    third.key(Key::Forward, false);
    third.input(Input::KeyI, true);
    third.frame(DT);
    assert_eq!(stored_input(&mut third)["forward"], json!(1.0));
    third.input(Input::KeyI, false);
    third.frame(DT);
    assert_eq!(stored_input(&mut third)["forward"], json!(0.0));
}

// ---- the fixed step ----

#[test]
fn a_second_of_frames_is_sixty_ticks_at_any_frame_rate() {
    for hz in [30.0, 60.0, 75.0, 144.0, 240.0] {
        let mut step = FixedStep::new(DT);
        let frames = hz as u32;
        let ticks: u32 = (0..frames).map(|_| step.advance(1.0 / hz)).sum();
        assert!((59..=61).contains(&ticks), "{hz} Hz: {ticks} ticks");
        assert!((0.0..1.0).contains(&step.alpha()));
    }
}

#[test]
fn a_long_frame_runs_a_few_ticks_and_drops_the_rest() {
    let mut step = FixedStep::new(DT);
    assert_eq!(step.advance(2.0), MAX_TICKS_PER_FRAME);
    assert!((0.0..1.0).contains(&step.alpha()), "{}", step.alpha());
    // No debt is carried into the next frame: a normal frame is a normal tick again.
    assert!(step.advance(DT) <= 1);
    for bad in [f64::NAN, f64::NEG_INFINITY, -1.0, f64::INFINITY] {
        let mut step = FixedStep::new(DT);
        let ticks = step.advance(bad);
        assert!(ticks <= MAX_TICKS_PER_FRAME, "{bad}: {ticks}");
        assert!((0.0..1.0).contains(&step.alpha()));
    }
    let mut step = FixedStep::new(DT);
    assert_eq!(step.advance(-1.0), 0);
    assert_eq!(step.advance(f64::NAN), 0);
}

#[test]
fn alpha_is_the_share_of_a_tick_since_the_last() {
    let mut step = FixedStep::new(DT);
    assert_eq!(step.advance(DT * 0.25), 0);
    assert!(close(step.alpha(), 0.25, 1e-9));
    assert_eq!(step.advance(DT), 1);
    assert!(close(step.alpha(), 0.25, 1e-6));
    step.reset();
    assert_eq!(step.alpha(), 0.0);
}

// ---- interpolation ----

#[test]
fn poses_are_interpolated_between_two_ticks() {
    let a = Pose {
        position: [0.0, 0.0, 0.0],
        yaw_deg: 350.0,
        posture: Default::default(),
    };
    let b = Pose {
        position: [0.1, 0.2, -0.3],
        yaw_deg: 10.0,
        posture: Default::default(),
    };
    let half = pose::interpolate(&a, &b, 0.5);
    assert!(close(half.position[0], 0.05, 1e-12) && close(half.position[2], -0.15, 1e-12));
    assert!(
        close(half.yaw_deg, 0.0, 1e-9) || close(half.yaw_deg, 360.0, 1e-9),
        "the short way round: {}",
        half.yaw_deg
    );
    assert_eq!(pose::interpolate(&a, &b, 0.0).position, a.position);
    assert_eq!(pose::interpolate(&a, &b, 1.0).position, b.position);
    // A jump (a game master moved it) is not smeared over a tick.
    let far = Pose {
        position: [50.0, 0.0, 0.0],
        yaw_deg: 0.0,
        posture: Default::default(),
    };
    assert_eq!(pose::interpolate(&a, &far, 0.3).position, far.position);
    // Out-of-range alphas are clamped.
    assert_eq!(pose::interpolate(&a, &b, 7.0).position, b.position);
    assert_eq!(pose::interpolate(&a, &b, f64::NAN).position, b.position);
}

fn one_walker(at: [f64; 3]) -> (World, EntityId) {
    let mut world = World::new("walk", 1);
    let id = world
        .add_entity(EntityDraft {
            position: at,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, id)
}

#[test]
fn poses_follow_ticks_and_snap_to_other_changes() {
    let (mut world, id) = one_walker([0.0, 0.0, 0.0]);
    let none = |_| None;
    let mut poses = Poses::new(&world, [id], &none);
    world.entity_mut(id).unwrap().position = [0.0, 0.0, -0.1];
    poses.ticked(&world, [id], &none);
    let mid = poses.at(id, 0.5).unwrap();
    assert!(close(mid.position[2], -0.05, 1e-12), "{mid:?}");
    // Between ticks, a change that is no tick (a command) is shown at once.
    world.entity_mut(id).unwrap().position = [0.0, 0.0, -0.2];
    poses.observe(&world, [id], &none);
    assert!(close(poses.at(id, 0.0).unwrap().position[2], -0.2, 1e-12));
    // The display world carries the interpolated poses.
    world.entity_mut(id).unwrap().position = [0.0, 0.0, -0.3];
    poses.ticked(&world, [id], &none);
    let mut shown = world.clone();
    poses.apply(&mut shown, 0.5);
    assert!(close(shown.entity(id).unwrap().position[2], -0.25, 1e-12));
}

// ---- the camera rig ----

fn flat_heights(height: f64) -> gamecraft_world::HeightField {
    Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: height },
        ..Default::default()
    }
    .build()
    .unwrap()
}

/// A ridge 3 m high from z = 1 southwards: right behind a character at the origin that faces
/// north.
fn hill_behind(_x: f64, z: f64) -> Option<f64> {
    Some(if z >= 1.0 { 3.0 } else { 0.0 })
}

#[test]
fn first_person_looks_from_the_eyes_where_the_mouse_points() {
    let pose = Pose {
        position: [1.0, 2.0, 3.0],
        yaw_deg: 0.0,
        posture: Default::default(),
    };
    let c = rig::first_person(&pose, 1.65, 90.0, 0.0);
    assert_eq!(c.fov_y_deg, rig::FOV_DEG);
    assert_eq!(c.fov_y_deg, 70.0);
    assert!(close(c.position[1], 3.65, 1e-12));
    let dir = (DVec3::from_array(c.target) - DVec3::from_array(c.position)).normalize();
    assert!(
        dir.distance(yaw_forward(90.0)) < 1e-9,
        "level, facing west: {dir:?}"
    );
    let up = rig::first_person(&pose, 1.65, 90.0, 30.0);
    let dir = (DVec3::from_array(up.target) - DVec3::from_array(up.position)).normalize();
    assert!(close(dir.y, 0.5, 1e-9), "30 degrees up: {dir:?}");
    assert!(c.validate_ok());
}

#[test]
fn third_person_stands_behind_and_above_on_open_ground() {
    let pose = Pose {
        position: [0.0, 0.0, 0.0],
        yaw_deg: 0.0,
        posture: Default::default(),
    };
    let heights = flat_heights(0.0);
    let c = rig::third_person(&pose, 1.65, 0.0, 0.0, Some(&heights));
    assert_eq!(c.fov_y_deg, 70.0);
    let focus = DVec3::new(0.0, 1.65, 0.0);
    let boom = DVec3::from_array(c.position) - focus;
    assert!(close(boom.length(), rig::BOOM_M, 1e-9), "{boom:?}");
    assert!(
        boom.z > 0.0 && boom.y > 0.0,
        "behind (south) and above: {boom:?}"
    );
    assert_eq!(c.target, focus.to_array());
    assert!(c.validate_ok());
}

#[test]
fn the_boom_is_pulled_in_when_the_terrain_is_in_the_way() {
    let pose = Pose {
        position: [0.0, 0.0, 0.0],
        yaw_deg: 0.0,
        posture: Default::default(),
    };
    let c = rig::third_person_over(&pose, 1.65, 0.0, 0.0, &hill_behind);
    let focus = DVec3::new(0.0, 1.65, 0.0);
    let length = (DVec3::from_array(c.position) - focus).length();
    assert!(
        (rig::BOOM_MIN_M..rig::BOOM_M).contains(&length),
        "pulled in: {length}"
    );
    // Every point of the boom up to the camera is clear of the ground.
    let dir = (DVec3::from_array(c.position) - focus).normalize();
    for k in 0..=20 {
        let p = focus + dir * (length * f64::from(k) / 20.0);
        let ground = hill_behind(p.x, p.z).unwrap();
        assert!(p.y >= ground, "{p:?} is under the ground at {ground}");
    }
    // Without a height field the boom is full.
    let free = rig::third_person(&pose, 1.65, 0.0, 0.0, None);
    let free_length = (DVec3::from_array(free.position) - focus).length();
    assert!(close(free_length, rig::BOOM_M, 1e-9));
    // Looking up lowers the camera, and the ground still holds it.
    let low = rig::third_person(&pose, 1.65, 0.0, 60.0, Some(&flat_heights(0.0)));
    assert!(low.position[1] >= 0.0, "{:?}", low.position);
    assert!(low.validate_ok());
}

#[test]
fn the_view_toggles() {
    assert_eq!(ViewMode::FirstPerson.toggled(), ViewMode::ThirdPerson);
    assert_eq!(ViewMode::ThirdPerson.toggled(), ViewMode::FirstPerson);
}

// ---- notices ----

/// A joined window shows a message the server sent by key in its own language: the server's
/// words are in the server's, and a server opened without the game's pack (the example's
/// `serve --file world.gamecraft`) shows the key itself where the page of its bundle has the
/// sentence beside its world file.
#[test]
fn a_joined_window_shows_a_message_by_key_in_its_own_language() {
    use gamecraft_project::locale::{Catalog, Table};
    let pack = std::collections::BTreeMap::from([(
        "en".to_string(),
        Table::from([
            (
                "hearthward.msg_placed".to_string(),
                "The ember is down. Take it, and hand it on.".to_string(),
            ),
            (
                "hearthward.hud_passes".to_string(),
                "Hand-offs: {value}".to_string(),
            ),
        ]),
    )]);
    let catalog = Catalog::of_packs(&[pack]);
    let mut messages = json!([
        {"text": "hearthward.msg_placed", "key": "hearthward.msg_placed", "args": {}, "role": "objective"},
        {"text": "hearthward.msg_won", "key": "hearthward.msg_won"},
        {"text": "De kooltje ligt er.", "key": "hearthward.msg_placed"},
        {"text": "hearthward.hud_passes", "key": "hearthward.hud_passes", "args": {"value": 3}},
        {"text": "The warden set the ember down by the cairns.", "to": null},
        {"text": "hud.dead", "key": "hud.dead"},
    ]);
    crate::notices::in_own_language(&mut messages, &catalog, "en");
    assert_eq!(
        messages[0]["text"], "The ember is down. Take it, and hand it on.",
        "the server showed the key"
    );
    assert_eq!(messages[0]["role"], "objective", "the rest stays");
    assert_eq!(messages[0]["key"], "hearthward.msg_placed");
    assert_eq!(
        messages[1]["text"], "hearthward.msg_won",
        "a key no language has: the server's words stay"
    );
    assert_eq!(
        messages[2]["text"], "The ember is down. Take it, and hand it on.",
        "not in the server's language: in this window's"
    );
    assert_eq!(messages[3]["text"], "Hand-offs: 3", "with its arguments");
    assert_eq!(
        messages[4]["text"], "The warden set the ember down by the cairns.",
        "a literal is the server's"
    );
    let dead = messages[5]["text"].as_str().unwrap();
    assert_ne!(dead, "hud.dead", "an engine key is translated too");
    assert!(!dead.is_empty());
    // Nothing to change: not a list.
    let mut other = json!({"text": "hearthward.msg_placed", "key": "hearthward.msg_placed"});
    crate::notices::in_own_language(&mut other, &catalog, "en");
    assert_eq!(other["text"], "hearthward.msg_placed");
}

#[test]
fn new_messages_and_objective_changes_are_told_once() {
    let mut n = Notices::default();
    let mut objectives = vec![Objective {
        id: "find-oak".into(),
        title: "Find the oak".into(),
        status: ObjectiveStatus::Open,
        hidden: false,
    }];
    let state = json!({"playing": true, "messages": []});
    let lines = n.update(
        &state,
        &objectives,
        Some(EntityId(1)),
        &gamecraft_project::locale::CatalogTexts::default(),
    );
    assert_eq!(lines, vec!["Objective: Find the oak".to_string()]);
    assert!(
        n.update(
            &state,
            &objectives,
            Some(EntityId(1)),
            &gamecraft_project::locale::CatalogTexts::default()
        )
        .is_empty(),
        "told once"
    );

    let state = json!({"playing": true, "messages": [{"text": "The mist rises.", "to": null}]});
    assert_eq!(
        n.update(
            &state,
            &objectives,
            Some(EntityId(1)),
            &gamecraft_project::locale::CatalogTexts::default()
        ),
        vec!["Message: The mist rises.".to_string()]
    );
    assert_eq!(n.message(), Some("The mist rises."));
    assert!(
        n.update(
            &state,
            &objectives,
            Some(EntityId(1)),
            &gamecraft_project::locale::CatalogTexts::default()
        )
        .is_empty()
    );
    // A message to someone else is not this player's: it is not told and not kept.
    let state = json!({"playing": true, "messages": [
        {"text": "The mist rises.", "to": null},
        {"text": "For the guard.", "to": 2, "recipients": [2]}
    ]});
    assert!(
        n.update(
            &state,
            &objectives,
            Some(EntityId(1)),
            &gamecraft_project::locale::CatalogTexts::default()
        )
        .is_empty()
    );
    assert_eq!(n.message(), Some("The mist rises."));

    objectives[0].status = ObjectiveStatus::Done;
    objectives.push(Objective {
        id: "secret".into(),
        title: "Hidden".into(),
        status: ObjectiveStatus::Open,
        hidden: true,
    });
    let state = json!({"playing": true, "messages": []});
    assert_eq!(
        n.update(
            &state,
            &objectives,
            Some(EntityId(1)),
            &gamecraft_project::locale::CatalogTexts::default()
        ),
        vec!["Objective done: Find the oak".to_string()]
    );
    assert_eq!(n.message(), None);
}

#[test]
fn a_message_is_shown_to_its_character_to_its_tags_and_to_everyone() {
    let everyone = json!({"text": "All hear this.", "to": null, "recipients": null});
    let to_scout = json!({"text": "For Scout.", "to": 7, "recipients": [7]});
    let to_a = json!({"text": "For a.", "to": "tag:a", "recipients": [8, 9]});
    for viewer in [EntityId(7), EntityId(8), EntityId(99)] {
        assert!(
            shown_to(&everyone, Some(viewer)),
            "for everyone: {viewer:?}"
        );
    }
    assert!(shown_to(&everyone, None));
    assert!(shown_to(&to_scout, Some(EntityId(7))));
    assert!(!shown_to(&to_scout, Some(EntityId(8))));
    assert!(
        !shown_to(&to_scout, None),
        "without a player only what is for everyone"
    );
    assert!(!shown_to(&to_a, Some(EntityId(7))), "Scout has no tag");
    assert!(shown_to(&to_a, Some(EntityId(8))));
    assert!(shown_to(&to_a, Some(EntityId(9))));
    assert!(!shown_to(&to_a, None));
    // A message that reaches nobody now (its addressee is gone) is nobody's.
    let gone = json!({"text": "Gone.", "to": 5, "recipients": []});
    assert!(!shown_to(&gone, Some(EntityId(5))));
    assert!(!shown_to(&gone, None));
}

// ---- arguments ----

fn parse(list: &[&str]) -> Result<Args, String> {
    args::parse(list.iter().map(|s| s.to_string()))
}

#[test]
fn the_arguments_name_a_world_the_control_channel_and_a_quality() {
    let a = parse(&[]).unwrap();
    assert_eq!(a, Args::default());
    assert_eq!(a.quality, Quality::Medium);
    let a = parse(&["valley.gamecraft", "--stdin", "--quality", "low"]).unwrap();
    assert_eq!(
        a.world.as_deref(),
        Some(std::path::Path::new("valley.gamecraft"))
    );
    assert!(a.stdin);
    assert_eq!(a.quality, Quality::Low);
    assert!(parse(&["--help"]).unwrap().help);
    let e = parse(&["--quality", "ultra"]).unwrap_err();
    assert!(
        e.contains("ultra") && e.contains("low, medium, high"),
        "{e}"
    );
    let e = parse(&["--quality"]).unwrap_err();
    assert!(e.contains("--quality"), "{e}");
    let e = parse(&["--stdn"]).unwrap_err();
    assert!(e.contains("--stdn") && e.contains("--stdin"), "{e}");
    let e = parse(&["a.gamecraft", "b.gamecraft"]).unwrap_err();
    assert!(e.contains("b.gamecraft"), "{e}");
    // The pack a world file takes its assets from.
    let a = parse(&["valley.gamecraft", "--pack", "demo"]).unwrap();
    assert_eq!(a.pack.as_deref(), Some(std::path::Path::new("demo")));
    assert_eq!(Args::default().pack, None);
    let e = parse(&["valley.gamecraft", "--pack"]).unwrap_err();
    assert!(e.contains("--pack"), "{e}");
    let e = parse(&["valley.gamecraft", "--pac", "demo"]).unwrap_err();
    assert!(e.contains("--pac") && e.contains("--pack"), "{e}");
}

#[test]
fn the_arguments_name_the_view_and_the_character_to_follow() {
    let none = parse(&[]).unwrap();
    assert_eq!((none.view, none.follow.clone()), (None, None));
    let both = parse(&["--view", "first", "--follow", "Sentry"]).unwrap();
    assert_eq!(
        (both.view, both.follow.as_deref()),
        (Some(ViewMode::FirstPerson), Some("Sentry"))
    );
    for (text, view) in [
        ("third", ViewMode::ThirdPerson),
        ("first_person", ViewMode::FirstPerson),
        ("third_person", ViewMode::ThirdPerson),
    ] {
        assert_eq!(parse(&["--view", text]).unwrap().view, Some(view), "{text}");
    }
    let e = parse(&["--view", "second"]).unwrap_err();
    assert!(
        e.contains("`--view second`") && e.contains("first") && e.contains("third"),
        "{e}"
    );
    let e = parse(&["--view"]).unwrap_err();
    assert!(
        e.contains("--view") && e.contains("first") && e.contains("third"),
        "{e}"
    );
    let e = parse(&["--viwe", "first"]).unwrap_err();
    assert!(e.contains("--viwe") && e.contains("--view"), "{e}");
    let e = parse(&["--follow"]).unwrap_err();
    assert!(e.contains("--follow") && e.contains("character"), "{e}");
    let e = parse(&["--folow", "Sentry"]).unwrap_err();
    assert!(e.contains("--folow") && e.contains("--follow"), "{e}");
    // The usage says both.
    for flag in ["--view", "--follow"] {
        assert!(args::USAGE.contains(flag), "the usage lacks {flag}");
    }
}

// ---- the game loop, without a window ----

fn frames(game: &mut Game, n: u32) -> u32 {
    (0..n).map(|_| game.frame(DT)).sum()
}

#[test]
fn the_game_starts_the_example_world_with_scout_as_the_player() {
    let game = Game::new(example_world());
    assert!(game.session().is_playing());
    let scout = game.player().unwrap();
    let name = &game.session().current_world().entity(scout).unwrap().name;
    assert_eq!(name, "Scout");
    assert!(game.title().contains("Example valley"), "{}", game.title());
}

#[test]
fn walking_forward_moves_the_player_north_through_the_session() {
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    game.key(Key::Forward, true);
    let ticks = frames(&mut game, 60);
    assert!((59..=61).contains(&ticks), "{ticks}");
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    let walked = start[2] - end[2];
    let walk = Character::default().walk_speed_mps;
    assert!(
        walked > 0.8 * walk && walked < 1.1 * walk,
        "about a second of walking north: {walked} m"
    );
    assert!(close(end[0], start[0], 1e-6));
    // The input went through sim.input: the session holds the record.
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["forward"], json!(1.0));
    // The display is between the last two ticks.
    let shown = game.display_world();
    let z = shown.entity(scout).unwrap().position[2];
    assert!(
        z >= end[2] - 1e-9 && z <= end[2] + walk * DT + 1e-9,
        "{z} {end:?}"
    );
}

/// The doorway of the engine's door tests, as a document: a door 0.9 m wide across x at the
/// origin, standing open from the start and hinged on its left edge, in a wall on each side.
fn doorway_standing_open() -> World {
    let mut s = gamecraft_engine::Session::new(World::new("Doorway", 3));
    for (command, params) in [
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
        ),
        (
            "entity.add",
            json!({"name": "Door", "at": [0, 0], "components": [
                {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04], "solid": true},
                {"type": "door", "open": true, "open_s": 0.5}]}),
        ),
        (
            "entity.add",
            json!({"name": "WallL", "at": [-3.45, 0], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3]}]}),
        ),
        (
            "entity.add",
            json!({"name": "WallR", "at": [3.45, 0], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3]}]}),
        ),
    ] {
        s.run(command, &params).unwrap();
    }
    s.document().clone()
}

/// While nothing plays the window shows the world a picture shows: a door that stands open is
/// where its panel stands, as the running world will show it at its first tick, while the
/// document keeps the closed pose (`Game::display_world`,
/// `gamecraft_engine::Session::picture_world`).
#[test]
fn the_window_shows_a_door_that_stands_open_where_it_stands_while_nothing_plays() {
    let mut game = Game::new(doorway_standing_open());
    let door = game.session().current_world().find("Door").unwrap();
    let running = game
        .session()
        .current_world()
        .entity(door)
        .unwrap()
        .position;
    assert!(
        close(running[0], -0.45, 1e-9) && close(running[2], -0.45, 1e-9),
        "the running world's door: {running:?}"
    );
    game.session_mut().run("sim.stop", &json!({})).unwrap();
    assert!(!game.session().is_playing());
    // The document keeps the closed pose.
    let document = game
        .session()
        .current_world()
        .entity(door)
        .unwrap()
        .position;
    assert_eq!(document, [0.0, 0.0, 0.0]);
    // The window shows the panel where it stands open: hinged on its left edge at x = -0.45,
    // turned a quarter turn into its front (the north).
    let shown = game.display_world();
    let e = shown.entity(door).unwrap();
    assert!(
        close(e.position[0], -0.45, 1e-9) && close(e.position[2], -0.45, 1e-9),
        "{:?}",
        e.position
    );
    assert!(
        close(e.rotation_y_deg, 90.0, 1e-9),
        "{:.6}",
        e.rotation_y_deg
    );
    // Closed by an edit while nothing plays: the document's pose again, and the running
    // world's pose once the document plays.
    game.session_mut()
        .run("door.close", &json!({"entity": "Door"}))
        .unwrap();
    assert_eq!(
        game.display_world().entity(door).unwrap().position,
        [0.0, 0.0, 0.0]
    );
    game.session_mut().run("sim.start", &json!({})).unwrap();
    let running = game
        .session()
        .current_world()
        .entity(door)
        .unwrap()
        .position;
    assert_eq!(running, [0.0, 0.0, 0.0]);
    assert_eq!(game.display_world().entity(door).unwrap().position, running);
}

/// The window hands the simulation's body of each character over for the picture, as the
/// display has it: walking north is a velocity, the run and a crouch are handed over as the
/// input and the interpolated posture have them, and a turn of the view is a turn rate over
/// the last ticks.
#[test]
fn the_window_hands_each_character_s_body_over_for_its_picture() {
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    game.key(Key::Forward, true);
    frames(&mut game, 30);
    let body = game
        .bodies()
        .get(&scout)
        .copied()
        .expect("the player's body");
    assert!(body.grounded && !body.run, "{body:?}");
    assert!(
        (body.velocity[2] + 1.6).abs() < 0.05,
        "walking north: {body:?}"
    );
    assert!(
        (body.upright - 1.0).abs() < 1e-6 && body.reach_m == 0.0,
        "{body:?}"
    );
    assert!(body.turn_rate_deg.abs() < 1e-6, "{body:?}");
    // The run the input asks for.
    game.key(Key::Run, true);
    frames(&mut game, 5);
    assert!(game.bodies()[&scout].run, "run handed over");
    game.key(Key::Run, false);
    game.key(Key::Forward, false);
    // A crouch is handed over on the way down, then at its notch. The stance is asked for
    // as a behaviour would (the default map's crouch key is the owner's to bind).
    let _ = game
        .session_mut()
        .run("sim.input", &json!({"entity": scout.0, "stance": "crouch"}));
    frames(&mut game, 10);
    let body = game.bodies()[&scout];
    assert!(body.upright < 1.0 && body.upright > 0.55, "{body:?}");
    frames(&mut game, 40);
    let body = game.bodies()[&scout];
    assert!((body.upright - 0.55).abs() < 0.02, "crouched: {body:?}");
    assert!(body.reach_m == 0.0 && body.velocity == [0.0; 3], "{body:?}");
    // The mouse turns the body in a tick: the turn rate over the ticks kept says so.
    let before = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .rotation_y_deg;
    game.look(300.0, 0.0);
    let turned = frames(&mut game, 3);
    let after = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .rotation_y_deg;
    println!("turned {turned} ticks: facing {before} -> {after}");
    let body = game.bodies()[&scout];
    assert!(body.turn_rate_deg.abs() > 1.0, "{body:?}");
}

/// Where the pace meets the body handed over: a character at half pace walks at half its
/// walking speed, and the body the renderer poses it by carries that speed (its locomotion
/// plays at the rate of it).
#[test]
fn the_body_handed_over_walks_at_the_pace() {
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    game.session_mut()
        .run("sim.input", &json!({"entity": scout.0, "pace": 0.5}))
        .expect("the pace is set");
    game.key(Key::Forward, true);
    frames(&mut game, 30);
    let body = game.bodies()[&scout];
    assert!(body.grounded && !body.run, "{body:?}");
    assert!(
        (body.velocity[2] + 0.8).abs() < 0.05,
        "half the pace walks at 0.8 m/s north: {body:?}"
    );
}

#[test]
fn pause_stops_the_ticks_and_restart_goes_back_to_the_start() {
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    game.key(Key::Forward, true);
    frames(&mut game, 30);
    game.key(Key::Pause, true);
    game.key(Key::Pause, false);
    assert!(game.is_paused());
    assert_eq!(frames(&mut game, 30), 0);
    game.key(Key::Pause, true);
    assert!(!game.is_paused());
    assert!(frames(&mut game, 10) > 0);
    game.key(Key::Forward, false);
    game.key(Key::Restart, true);
    let tick = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    assert_eq!(tick, json!(0));
    let back = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    assert_eq!(back, start);
}

#[test]
fn the_view_key_toggles_the_camera() {
    let mut game = Game::new(example_world());
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    let third = game.camera(16.0 / 9.0);
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    let first = game.camera(16.0 / 9.0);
    assert_ne!(first.position, third.position);
    let scout = game.player().unwrap();
    let e = game.session().current_world().entity(scout).unwrap();
    let eye = e.position[1] + e.character().unwrap().eye_height_m;
    assert!(close(first.position[1], eye, 1e-9));
}

#[test]
fn an_agent_drives_the_same_session_over_json_lines() {
    let mut game = Game::new(example_world());
    let reply = game
        .control(r#"{"id": 1, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Scout", "forward": 1}}}"#)
        .unwrap();
    let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    let scout = game.player().unwrap();
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    frames(&mut game, 30);
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    assert!(
        start[2] - end[2] > 0.3,
        "the agent's input walks Scout: {start:?} {end:?}"
    );
    // A bad line gets an error reply, not a crash.
    let reply = game.control("not json").unwrap();
    assert!(reply.contains("\"ok\":false"), "{reply}");
    assert_eq!(game.control("   "), None);
    // The agent stops the simulation: the window shows the document and does not step.
    game.control(r#"{"id": 2, "method": "engine.execute", "params": {"command": "sim.stop"}}"#);
    assert!(!game.session().is_playing());
    assert_eq!(frames(&mut game, 10), 0);
    let _ = game.camera(1.0);
}

#[test]
fn a_world_without_characters_is_shown_from_a_framing_camera() {
    let mut world = example_world();
    let ids: Vec<EntityId> = world
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect();
    for id in ids {
        world.remove_entity(id).unwrap();
    }
    let mut game = Game::new(world);
    assert_eq!(game.player(), None);
    game.key(Key::Forward, true);
    frames(&mut game, 5);
    let c = game.camera(16.0 / 9.0);
    assert!(c.validate_ok());
}

#[test]
fn the_objective_of_the_example_is_told_at_the_start() {
    let mut game = Game::new(example_world());
    frames(&mut game, 1);
    let told = game.take_notices();
    assert!(
        told.iter().any(|l| l == "Objective: Find the oak"),
        "{told:?}"
    );
    assert!(game.take_notices().is_empty());
}

/// Runs a command on the game's session as an agent does, over the control channel, and
/// returns its result.
fn execute(game: &mut Game, command: &str, params: Value) -> Value {
    let line = json!({"id": 1, "method": "engine.execute", "params": {"command": command, "params": params}});
    let reply: Value = serde_json::from_str(&game.control(&line.to_string()).unwrap()).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    reply["result"].clone()
}

/// A world with two characters: Scout (the window's player, the first in id order, with
/// `tags`) and a guard with the tag `a`.
fn scout_and_guard(tags: Vec<String>) -> (World, EntityId) {
    let mut world = World::new("patrol", 1);
    let scout = world
        .add_entity(EntityDraft {
            name: "Scout".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Tags(Tags { tags }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Guard".into(),
            position: [5.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Tags(Tags {
                    tags: vec!["a".into()],
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, scout)
}

#[test]
fn the_window_shows_the_player_only_its_own_messages() {
    // Scout has no tag; the guard has `a`.
    let (world, scout) = scout_and_guard(Vec::new());
    let mut game = Game::new(world);
    frames(&mut game, 1);
    assert!(game.take_notices().is_empty());
    let gate = "Guard: the gate is clear.";
    execute(
        &mut game,
        "message.show",
        json!({"text": gate, "to": "tag:a"}),
    );
    execute(
        &mut game,
        "message.show",
        json!({"text": "For Scout alone.", "to": scout.0}),
    );
    execute(&mut game, "message.show", json!({"text": "All hear this."}));
    frames(&mut game, 1);
    let told = game.take_notices();
    assert_eq!(
        told,
        vec![
            "Message: For Scout alone.".to_string(),
            "Message: All hear this.".to_string()
        ],
        "a message to tag `a` is not Scout's: {told:?}"
    );
    let title = game.title();
    assert!(title.ends_with(" | All hear this."), "{title}");
    // The journal and the game master's overview keep every message.
    let all = execute(&mut game, "sim.state", json!({}));
    let texts: Vec<&str> = all["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, vec![gate, "For Scout alone.", "All hear this."]);
    let overview = execute(&mut game, "gm.overview", json!({}));
    assert_eq!(overview["messages"].as_array().unwrap().len(), 3);
    let journal = execute(&mut game, "journal.get", json!({}));
    let recorded: Vec<&str> = journal["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["command"].as_str().unwrap())
        .collect();
    assert_eq!(recorded.iter().filter(|c| **c == "message.show").count(), 3);
    assert!(
        !recorded.contains(&"sim.state"),
        "what the window reads is not recorded: {recorded:?}"
    );
    // A player with the tag sees the tag's message, from the moment it has the tag: the one
    // showing is told as new, and a new one reaches the title.
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "tags", "tags": ["a"]}}),
    );
    execute(
        &mut game,
        "message.show",
        json!({"text": "Squad a: regroup.", "to": "tag:a"}),
    );
    frames(&mut game, 1);
    assert_eq!(
        game.take_notices(),
        vec![
            format!("Message: {gate}"),
            "Message: Squad a: regroup.".to_string()
        ],
        "a message to tag `a` is shown to a player with the tag, from the moment it has it"
    );
    // The title has the newest of the player's messages.
    assert!(
        game.title().ends_with(" | Squad a: regroup."),
        "{}",
        game.title()
    );
    // The journal replays to the hash the window's session is at.
    let hash = execute(&mut game, "sim.state", json!({}))["hash"].clone();
    let replay = game.session().journal().unwrap().replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(json!(replay.hash), hash);
}

#[test]
fn without_a_player_the_window_shows_only_the_messages_for_everyone() {
    let mut world = World::new("empty", 1);
    let crate_id = world
        .add_entity(EntityDraft {
            position: [0.0, 0.0, 0.0],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    frames(&mut game, 1);
    assert!(game.take_notices().is_empty());
    execute(
        &mut game,
        "message.show",
        json!({"text": "Only the crate.", "to": crate_id.0}),
    );
    execute(&mut game, "message.show", json!({"text": "All hear this."}));
    frames(&mut game, 1);
    assert_eq!(
        game.take_notices(),
        vec!["Message: All hear this.".to_string()]
    );
}

/// `Camera::validate` as a boolean.
trait ValidateOk {
    fn validate_ok(&self) -> bool;
}

impl ValidateOk for gamecraft_render::Camera {
    fn validate_ok(&self) -> bool {
        self.validate().is_ok()
    }
}

#[test]
fn a_player_far_from_the_terrain_still_gets_a_camera() {
    let (world, _) = one_walker([1e6, 50.0, -1e6]);
    let game = Game::new(world);
    assert!(game.camera(1.5).validate_ok());
    let _ = pose::characters(
        game.session().current_world(),
        [gamecraft_world::EntityId(1)],
        &|_| None,
    );
}

// ---- combat effects ----

fn skirmish() -> World {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/skirmish/world.gamecraft");
    crate::app::load_world_file(&path).unwrap()
}

#[test]
fn firing_with_the_mouse_puts_tracers_in_the_air_and_puffs_where_they_hit() {
    let mut game = Game::new(skirmish());
    assert_eq!(game.effects(), gamecraft_render::Effects::default());
    game.fire(true);
    // Level, due north: the wall line 60 m ahead stops the shot.
    let (mut tracers, mut bursts) = (0, 0);
    for _ in 0..240 {
        game.frame(DT);
        let effects = game.effects();
        tracers = tracers.max(effects.tracers.len() + effects.own_tracers.len());
        // What the engine raises where the round hit: the burst of the hit, drawn once.
        let particles = game
            .session_mut()
            .run("query.particles", &json!({}))
            .unwrap();
        bursts = bursts.max(
            particles["runs"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["source"] == "impact")
                .count(),
        );
        let streaks = effects
            .tracers
            .iter()
            .chain(effects.own_tracers.iter().map(|o| &o.tracer));
        for t in streaks {
            let length = t
                .from
                .iter()
                .zip(&t.to)
                .map(|(a, b)| (b - a) * (b - a))
                .sum::<f64>()
                .sqrt();
            assert!(length > 0.0 && length < 40.0, "a short streak: {length} m");
        }
    }
    game.fire(false);
    game.frame(DT);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["fire"], json!(false));
    assert!(tracers >= 1, "a tracer was in the air");
    // The engine's burst draws the hit; the window has no puff of its own.
    assert!(bursts >= 1, "the engine raised a burst where the shot hit");
    // A restart clears at once.
    game.restart();
    assert_eq!(game.effects(), gamecraft_render::Effects::default());
}

#[test]
fn the_window_s_own_tracers_are_its_own_in_the_first_person_and_everybody_s_otherwise() {
    let flight = |first_person: bool| {
        let mut game = Game::new(skirmish());
        if (game.view() == ViewMode::FirstPerson) != first_person {
            game.key(Key::ToggleView, true);
            game.key(Key::ToggleView, false);
        }
        game.fire(true);
        for _ in 0..30 {
            game.frame(DT);
            let effects = game.effects();
            if !effects.own_tracers.is_empty() || !effects.tracers.is_empty() {
                return (game.player().unwrap(), game.display_world(), effects);
            }
        }
        panic!("no tracer in the air");
    };
    // Through its eyes the player's own projectile is an own tracer, launched near the player.
    let (player, world, effects) = flight(true);
    assert!(!effects.own_tracers.is_empty(), "{effects:?}");
    let at = world.entity(player).unwrap().position;
    for own in &effects.own_tracers {
        let d = (0..3)
            .map(|i| (own.launch[i] - at[i]).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!(d < 3.0, "launched at the player's muzzle, not {d} m away");
    }
    // From outside there is no drawn muzzle: the player's streaks are the simulation's.
    let (_, _, effects) = flight(false);
    assert!(effects.own_tracers.is_empty(), "{effects:?}");
    assert!(!effects.tracers.is_empty());
}

#[test]
fn invert_look_is_a_flag() {
    assert!(parse(&["--invert-look"]).unwrap().invert_look);
    assert!(!parse(&[]).unwrap().invert_look);
}

#[test]
fn the_shadow_filter_is_a_flag_with_an_optional_radius() {
    use gamecraft_render::{ShadowFilter, ShadowFilterKind};
    // None: the quality's own filter; PCSS with its default penumbra; the disk over a radius.
    assert_eq!(parse(&[]).unwrap().shadow_filter, None);
    let args = parse(&["--shadow-filter", "pcss"]).unwrap();
    assert_eq!(
        args.shadow_filter,
        Some(ShadowFilter {
            kind: ShadowFilterKind::Pcss,
            radius_m: Some(0.15)
        })
    );
    let args = parse(&[
        "--quality",
        "high",
        "--shadow-filter",
        "pcf16",
        "--shadow-radius",
        "0.2",
    ])
    .unwrap();
    assert_eq!(args.quality, Quality::High);
    assert_eq!(
        args.shadow_filter.map(|f| (f.kind, f.radius_m)),
        Some((ShadowFilterKind::Pcf16, Some(0.2)))
    );
    // Refusals that name the flag and the way out.
    let e = parse(&["--shadow-radius", "0.2"]).unwrap_err();
    assert!(e.contains("--shadow-filter") && e.contains("pcf16"), "{e}");
    let e = parse(&["--shadow-filter", "pcf9", "--shadow-radius", "0.2"]).unwrap_err();
    assert!(
        e.contains("--shadow-radius") && e.contains("pcf16") && e.contains("pcss"),
        "{e}"
    );
    let e = parse(&["--shadow-filter", "soft"]).unwrap_err();
    assert!(e.contains("--shadow-filter") && e.contains("pcss"), "{e}");
    let e = parse(&["--shadow-filter"]).unwrap_err();
    assert!(e.contains("--shadow-filter needs a value"), "{e}");
    let e = parse(&["--shadow-filter", "pcss", "--shadow-radius", "wide"]).unwrap_err();
    assert!(e.contains("--shadow-radius wide"), "{e}");
    let e = parse(&["--shadow-filter", "pcss", "--shadow-radius", "2"]).unwrap_err();
    assert!(e.contains("--shadow-radius") && e.contains("0 to 1"), "{e}");
    let e = parse(&["--shadow-filtr", "pcss"]).unwrap_err();
    assert!(e.contains("did you mean --shadow-filter?"), "{e}");
}

#[test]
fn the_left_stick_walks_the_player_north_and_start_pauses() {
    use crate::pad::PadState;
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    let stick = PadState {
        left_y: 1.0,
        ..PadState::default()
    };
    for _ in 0..60 {
        game.pad(&stick, 1.0 / 60.0);
        game.frame(1.0 / 60.0);
    }
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    assert!(start[2] - end[2] > 0.5, "{start:?} {end:?}");
    game.pad(
        &PadState {
            start: true,
            ..stick
        },
        1.0 / 60.0,
    );
    assert!(game.is_paused());
}

// ---- projects and their models ----

/// Copies a folder, recursively.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The demo pack in a temporary folder with a world file in it (`demo/loose.gamecraft`: a
/// solid crate and a character), and a copy of the file outside every pack.
fn pack_with_a_world_file(tag: &str) -> std::path::PathBuf {
    let tmp = std::env::temp_dir().join(format!("gamecraft-window-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    copy_dir(&demo, &tmp.join("demo"));
    let mut world = World::new("Yard", 3);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "AgentBox".into(),
            components: vec![Component::Model(gamecraft_world::Model {
                solid: true,
                ..gamecraft_world::Model::of("models/crate.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 6.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    std::fs::write(tmp.join("demo/loose.gamecraft"), world.to_json().unwrap()).unwrap();
    std::fs::copy(
        tmp.join("demo/loose.gamecraft"),
        tmp.join("loose.gamecraft"),
    )
    .unwrap();
    tmp
}

/// Reading off the frame (`docs/design/streaming.md`): in a walk no frame reads a file of the
/// project, also when a model the world did not show comes in on the way, and what the view
/// was given once everything arrived is what a hand-over that reads on the spot gives, file
/// for file and in its order.
#[test]
fn a_walk_reads_no_file_on_a_frame_and_hands_over_what_a_read_on_the_spot_does() {
    let tmp = pack_with_a_world_file("read-off-frame");
    let file = tmp.join("demo/loose.gamecraft");
    let fence = json!({"id": 1, "method": "engine.execute", "params": {
        "command": "entity.add",
        "params": {"name": "Fence", "position": [4, 0, 0],
                   "components": [{"type": "model", "asset": "models/fence.glb"}]}}})
    .to_string();
    let added = |game: &mut Game| {
        let reply: Value = serde_json::from_str(&game.control(&fence).unwrap()).unwrap();
        assert_eq!(reply["ok"], json!(true), "{reply}");
    };
    // The oracle: every file read on the spot, as a picture's hand-over does.
    let mut whole = Game::from_world_file(&file, None, &play()).unwrap();
    let mut expected = whole.take_assets();
    added(&mut whole);
    expected.extend(whole.take_assets());
    let paths: Vec<&str> = expected.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(paths, ["models/crate.glb", "models/fence.glb"]);
    // The walk: sixty frames, the fence added at the thirtieth.
    let mut game = Game::from_world_file(&file, None, &play()).unwrap();
    let mut given = Vec::new();
    for frame in 0..60 {
        if frame == 30 {
            added(&mut game);
        }
        game.frame(1.0 / 60.0);
        given.extend(game.poll_assets());
    }
    // What had not arrived yet is waited for, as a picture waits.
    given.extend(game.take_assets());
    assert_eq!(game.frames_that_read_files(), 0, "no frame read a file");
    assert!(given == expected, "the same files, bytes and order");
    // And the models were read ahead of the frames, with their files.
    let ahead = game.take_models_ahead();
    let read: Vec<&str> = ahead.iter().map(|m| m.path()).collect();
    assert_eq!(read, ["models/crate.glb", "models/fence.glb"]);
    assert!(game.take_assets().is_empty(), "handed over once");
}

/// A pack with a world that names every kind of image a frame decoded before this card: a
/// road with a material (two images, worn), a terrain layer with a material (two images), a
/// decal, a sheet a sprite shows, and the crate (its texture embedded). The images are small
/// PNGs written beside the demo pack's files.
fn pack_with_every_image(tag: &str) -> std::path::PathBuf {
    let tmp = std::env::temp_dir().join(format!("gamecraft-window-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    copy_dir(&demo, &tmp.join("demo"));
    let png = |inside: &str, side: u32, shade: u8| {
        let path = tmp.join("demo/assets").join(inside);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut pixels = Vec::new();
        for i in 0..side * side {
            pixels.extend([shade, (i % 7) as u8, shade / 2, 255]);
        }
        let bytes = gamecraft_render::encode_png(&pixels, side, side).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        // Every asset of a pack has its licence record.
        let record = format!(
            "{{\"license\": \"CC0-1.0\", \"author\": \"The GameCraft project\", \
             \"source_url\": \"https://github.com/Skediaio/gamecraft\", \"title\": \"{inside}\"}}"
        );
        std::fs::write(
            tmp.join("demo/assets")
                .join(format!("{inside}.license.json")),
            record,
        )
        .unwrap();
    };
    png("roads/a.png", 16, 200);
    png("roads/a_n.png", 8, 90);
    png("ground/g.png", 600, 120);
    png("ground/g_n.png", 8, 60);
    png("decals/d.png", 4, 230);
    png("sprites/s.png", 2, 250);
    let mut world = World::new("Every image", 3);
    let material = |base: &str, normal: &str| gamecraft_world::TerrainLayerMaterial {
        base: Some(base.into()),
        normal: Some(normal.into()),
        ..Default::default()
    };
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![gamecraft_world::TerrainLayer {
            made_of: None,
            name: "grass".into(),
            color: [0.2, 0.4, 0.1],
            roughness: 0.9,
            material: Some(material("ground/g.png", "ground/g_n.png")),
        }]
        .into(),
        ..Default::default()
    });
    world.sheets.insert(
        "s".into(),
        gamecraft_world::Sheet::new("sprites/s.png", [1, 1]),
    );
    for (name, component) in [
        (
            "Crate",
            Component::Model(gamecraft_world::Model {
                solid: true,
                ..gamecraft_world::Model::of("models/crate.glb")
            }),
        ),
        (
            "Lane",
            Component::Road(gamecraft_world::Road {
                material: Some(gamecraft_world::RoadMaterial {
                    base: Some("roads/a.png".into()),
                    normal: Some("roads/a_n.png".into()),
                    ..Default::default()
                }),
                wear: Some(gamecraft_world::RoadWear {
                    strength: 0.5,
                    scale_m: 1.0,
                }),
                ..gamecraft_world::Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
            }),
        ),
        (
            "Sign",
            Component::Decal(gamecraft_world::Decal::new("decals/d.png", [1.0, 1.0])),
        ),
        (
            "Lamp",
            Component::Sprite(gamecraft_world::Sprite::new("s", 0, [1.0, 1.0])),
        ),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                components: vec![component],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    std::fs::write(tmp.join("demo/loose.gamecraft"), world.to_json().unwrap()).unwrap();
    tmp
}

/// Decoding off the frame (`docs/design/streaming.md`, *Reading off the frame*): the
/// reader's threads decode every image the world names with the files they come in, and
/// bake its road surface and read its layer's images; the hand-over is what it was, file for
/// file and in order, and no frame read or decoded anything.
#[test]
fn the_reader_decodes_every_image_the_world_names_and_hands_the_files_over_as_before() {
    let tmp = pack_with_every_image("decode-ahead");
    let file = tmp.join("demo/loose.gamecraft");
    let mut plain = Game::from_world_file(&file, None, &play()).unwrap();
    let expected = plain.take_assets();
    let expected: Vec<String> = expected.into_iter().map(|(path, _)| path).collect();
    assert_eq!(
        expected,
        [
            "decals/d.png",
            "ground/g.png",
            "ground/g_n.png",
            "models/crate.glb",
            "roads/a.png",
            "roads/a_n.png",
            "sprites/s.png",
        ],
        "as a read on the spot hands them over, in its order"
    );
    let mut game = Game::from_world_file(&file, None, &play()).unwrap();
    let mut given = Vec::new();
    for _ in 0..60 {
        game.frame(1.0 / 60.0);
        given.extend(game.poll_assets());
    }
    given.extend(game.take_assets());
    let paths: Vec<String> = given.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(paths, expected, "the same files, in the same order");
    assert_eq!(game.frames_that_read_files(), 0, "no frame read a file");
    // What the threads decoded: the decal's image, the sheet's and the crate's own (the
    // road's and the layer's four files are not decoded one by one: their surface is baked
    // and their images read ahead as a whole), the road's surface baked with its wear, and
    // the layer's images read.
    let decoded = game.take_decoded_ahead();
    assert_eq!(
        decoded.images.len(),
        3,
        "the decal's, the sheet's and the crate's"
    );
    let mut sizes: Vec<(u32, u32)> = decoded
        .images
        .iter()
        .map(|image| {
            let rgba = image.decoded().unwrap();
            (rgba.width, rgba.height)
        })
        .collect();
    sizes.sort_unstable();
    assert_eq!(sizes, [(2, 2), (4, 4), (64, 64)]);
    assert_eq!(decoded.surfaces.len(), 1);
    let baked = decoded.surfaces[0].baked().unwrap();
    assert!(baked.orm.is_some(), "baked with its wear");
    assert_eq!(baked.base.width, 16);
    assert!(
        baked
            .normal
            .as_ref()
            .is_some_and(|normal| normal.width == 8)
    );
    assert_eq!(decoded.layers.len(), 1);
    let layer = decoded.layers[0].made().unwrap();
    assert_eq!(layer.0.as_ref().unwrap().width, 512, "averaged down");
    assert_eq!(layer.1.as_ref().unwrap().width, 8);
    assert!(game.take_decoded_ahead().is_empty(), "handed over once");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A pack with work the reader cannot do at once: the crate; a model of files of its own
/// beside it (`.gltf`, `.bin`, a texture); the crate again under another name, whose entity
/// goes while it waits; and a decal whose image is dearer than the whole budget (a PNG that
/// claims 8192 a side).
fn pack_with_deferred_work(tag: &str) -> std::path::PathBuf {
    let tmp = pack_with_every_image(&format!("deferred-{tag}"));
    let assets = tmp.join("demo/assets");
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    let record = |inside: &str| {
        std::fs::write(
            assets.join(format!("{inside}.license.json")),
            format!(
                "{{\"license\": \"CC0-1.0\", \"author\": \"The GameCraft project\", \
                 \"source_url\": \"https://github.com/Skediaio/gamecraft\", \"title\": \"{inside}\"}}"
            ),
        )
        .unwrap();
    };
    // A triangle with a texture of its own file, its data in a buffer of its own file.
    let bin = {
        let mut bin = Vec::new();
        for v in [-1.0f32, 0.0, -1.0, 1.0, 0.0, -1.0, 0.0, 2.0, 1.0] {
            bin.extend(v.to_le_bytes());
        }
        bin.extend([0u8, 0, 1, 0, 2, 0]);
        bin
    };
    let gltf = format!(
        "{{\"asset\": {{\"version\": \"2.0\"}}, \"scene\": 0, \"scenes\": [{{\"nodes\": [0]}}], \
         \"nodes\": [{{\"mesh\": 0}}], \"meshes\": [{{\"primitives\": [{{\"attributes\": {{\"POSITION\": 0}}, \
         \"indices\": 1, \"material\": 0}}]}}], \
         \"materials\": [{{\"pbrMetallicRoughness\": {{\"baseColorTexture\": {{\"index\": 0}}}}}}], \
         \"textures\": [{{\"source\": 0}}], \"images\": [{{\"uri\": \"twin.png\"}}], \
         \"buffers\": [{{\"uri\": \"twin.bin\", \"byteLength\": {}}}], \
         \"bufferViews\": [{{\"buffer\": 0, \"byteOffset\": 0, \"byteLength\": 36}}, \
         {{\"buffer\": 0, \"byteOffset\": 36, \"byteLength\": 6}}], \
         \"accessors\": [{{\"bufferView\": 0, \"componentType\": 5126, \"count\": 3, \"type\": \"VEC3\", \
         \"min\": [-1, 0, -1], \"max\": [1, 2, 1]}}, \
         {{\"bufferView\": 1, \"componentType\": 5123, \"count\": 3, \"type\": \"SCALAR\"}}]}}",
        bin.len()
    );
    std::fs::write(assets.join("models/twin.gltf"), gltf).unwrap();
    std::fs::write(assets.join("models/twin.bin"), &bin).unwrap();
    let mut pixels = Vec::new();
    for i in 0..8 * 8 {
        pixels.extend([(i % 7) as u8, 40, 200, 255]);
    }
    std::fs::write(
        assets.join("models/twin.png"),
        gamecraft_render::encode_png(&pixels, 8, 8).unwrap(),
    )
    .unwrap();
    std::fs::copy(
        demo.join("assets/models/crate.glb"),
        assets.join("models/gone.glb"),
    )
    .unwrap();
    // A PNG whose header claims 8192 a side: 256 MiB decoded, more than the budget with its
    // bytes. The signature and the header chunk only: nothing decodes it here.
    let mut huge = b"\x89PNG\r\n\x1a\n".to_vec();
    huge.extend(13u32.to_be_bytes());
    huge.extend(b"IHDR");
    huge.extend(8192u32.to_be_bytes());
    huge.extend(8192u32.to_be_bytes());
    huge.extend([8, 6, 0, 0, 0]);
    huge.extend(0u32.to_be_bytes());
    std::fs::write(assets.join("decals/huge.png"), &huge).unwrap();
    for inside in ["models/twin.gltf", "models/gone.glb", "decals/huge.png"] {
        record(inside);
    }
    let mut world = World::new("Deferred", 3);
    for (name, component) in [
        (
            "Crate",
            Component::Model(gamecraft_world::Model::of("models/crate.glb")),
        ),
        (
            "Twin",
            Component::Model(gamecraft_world::Model::of("models/twin.gltf")),
        ),
        (
            "Gone",
            Component::Model(gamecraft_world::Model::of("models/gone.glb")),
        ),
        (
            "Huge",
            Component::Decal(gamecraft_world::Decal::new("decals/huge.png", [1.0, 1.0])),
        ),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                components: vec![component],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    std::fs::write(tmp.join("demo/loose.gamecraft"), world.to_json().unwrap()).unwrap();
    tmp
}

/// Work the reader could not do for lack of room does not stay for good: what is dearer
/// than the whole budget is never asked, the rest is asked once room comes (a model's side
/// files included, a model whose entity went included) and leaves the list, and the room
/// the results took comes back when the view lets go of them.
#[test]
fn deferred_work_does_not_stay_for_good() {
    let tmp = pack_with_deferred_work("work");
    let file = tmp.join("demo/loose.gamecraft");
    let mut game = Game::from_world_file(&file, None, &play()).unwrap();
    let budget = game.decode_budget();
    let max = budget.max_bytes();
    // Nearly all the room is taken: the first hand-over can decode nothing ahead.
    let taken = budget.reserve_for(max - 1).unwrap();
    let given: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    assert!(
        given.contains(&"models/twin.bin".to_string())
            && given.contains(&"models/twin.png".to_string()),
        "the model's side files are handed over: {given:?}"
    );
    assert!(
        game.has_deferred(),
        "the three models' images wait for room"
    );
    assert_eq!(budget.waiting(), max - 1, "nothing decoded ahead");
    assert!(
        game.take_decoded_ahead().is_empty(),
        "the huge image was not decoded ahead, nor the models'"
    );
    // The entity of one model goes while it waits; the room comes back.
    let reply: Value = serde_json::from_str(
        &game
            .control(
                &json!({"id": 1, "method": "engine.execute", "params": {"command": "entity.remove",
                "params": {"id": "Gone"}}})
                .to_string(),
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    drop(taken);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while (game.has_deferred() || game.ahead_on_their_way() > 0)
        && std::time::Instant::now() < deadline
    {
        game.frame(1.0 / 60.0);
        let _ = game.poll_assets();
    }
    assert!(
        !game.has_deferred(),
        "the models' images were asked as room came, the huge image dropped"
    );
    assert_eq!(game.ahead_on_their_way(), 0, "every result is in");
    let decoded = game.take_decoded_ahead();
    let mut sizes: Vec<(u32, u32)> = decoded
        .images
        .iter()
        .map(|image| {
            let rgba = image.decoded().unwrap();
            (rgba.width, rgba.height)
        })
        .collect();
    sizes.sort_unstable();
    assert_eq!(
        sizes,
        [(8, 8), (64, 64), (64, 64)],
        "twin, crate and gone, decoded ahead"
    );
    drop(decoded);
    assert_eq!(
        budget.waiting(),
        0,
        "what the view lets go of gives its room back"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A weapon given while the window plays: its model, which only the slot names, reaches the
/// view through the window's reader, by a picture on demand and by the live frames alike.
#[test]
fn a_weapon_given_while_playing_reaches_the_view() {
    let tmp = pack_with_a_world_file("late-weapon");
    let file = tmp.join("demo/loose.gamecraft");
    let give = json!({"id": 1, "method": "engine.execute", "params": {
        "command": "entity.set_component",
        "params": {"id": "Walker", "component": {"type": "weapons", "slots": [
            {"name": "rifle", "launcher": {}, "model": "models/fence.glb"}]}}}})
    .to_string();
    for live in [false, true] {
        let mut game = Game::from_world_file(&file, None, &play()).unwrap();
        game.frame(1.0 / 60.0);
        let first: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
        assert_eq!(first, ["models/crate.glb"]);
        let reply: Value = serde_json::from_str(&game.control(&give).unwrap()).unwrap();
        assert_eq!(reply["ok"], json!(true), "{reply}");
        let mut given = Vec::new();
        if live {
            game.frame(1.0 / 60.0);
            given.extend(game.poll_assets());
        }
        given.extend(game.take_assets());
        let paths: Vec<&str> = given.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["models/fence.glb"], "live: {live}");
        assert_eq!(game.frames_that_read_files(), 0, "no frame read a file");
    }
}

#[test]
fn a_world_file_opens_with_the_pack_above_it_or_the_one_given() {
    let tmp = pack_with_a_world_file("world-file");
    // Inside the pack: its models' files go to the view and their bounds to the simulation.
    let mut game = Game::from_world_file(&tmp.join("demo/loose.gamecraft"), None, &play()).unwrap();
    assert!(game.session().is_playing());
    assert!(
        game.session()
            .current_world()
            .model_bounds("models/crate.glb")
            .is_some()
    );
    let paths: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    assert_eq!(paths, ["models/crate.glb"]);
    assert!(game.take_assets().is_empty(), "handed over once");
    // Outside every pack, with the pack given: the same.
    let mut game = Game::from_world_file(
        &tmp.join("loose.gamecraft"),
        Some(&tmp.join("demo")),
        &play(),
    )
    .unwrap();
    assert!(
        game.session()
            .current_world()
            .model_bounds("models/crate.glb")
            .is_some()
    );
    assert_eq!(game.take_assets().len(), 1);
    // Without a pack: the world opens, with no models to draw or collide with.
    let mut game = Game::from_world_file(&tmp.join("loose.gamecraft"), None, &play()).unwrap();
    assert!(
        game.session()
            .current_world()
            .model_bounds("models/crate.glb")
            .is_none()
    );
    assert!(game.take_assets().is_empty());
    // A pack that is not one is an error naming it.
    let e = Game::from_world_file(
        &tmp.join("loose.gamecraft"),
        Some(&tmp.join("nowhere")),
        &play(),
    )
    .err()
    .unwrap();
    assert!(e.contains("nowhere"), "{e}");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_world_file_speaks_the_languages_of_the_pack_it_finds() {
    let tmp = pack_with_a_world_file("world-file-lang");
    std::fs::create_dir_all(tmp.join("demo/lang")).unwrap();
    std::fs::write(
        tmp.join("demo/lang/nl-BE.json"),
        r#"{"gamecraft_lang": 1, "lang": "nl-BE", "messages": {"demo.word": "Woord uit het pak"}}"#,
    )
    .unwrap();
    // Inside the pack: the pack's words are the session's, over the engine's own.
    let mut game = Game::from_world_file(&tmp.join("demo/loose.gamecraft"), None, &play()).unwrap();
    let got = game
        .host_mut()
        .execute("locale.get", &json!({"key": "demo.word", "lang": "nl-BE"}))
        .unwrap();
    assert_eq!(got["text"], "Woord uit het pak", "{got}");
    // Outside every pack, without --pack: the engine's own only; the key stands for itself.
    let mut game = Game::from_world_file(&tmp.join("loose.gamecraft"), None, &play()).unwrap();
    let got = game
        .host_mut()
        .execute("locale.get", &json!({"key": "demo.word", "lang": "nl-BE"}))
        .unwrap();
    assert_eq!(
        (got["text"].as_str(), got["found"].as_str()),
        (Some("demo.word"), Some("key")),
        "{got}"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_bundle_s_page_draws_the_game_s_own_hud_and_opens_on_its_own_start_menu() {
    // What the page does (`app.rs`): the world file opened, then the interface an export
    // wrote beside it handed to the session.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/hearthward");
    let read = |path: &str| std::fs::read_to_string(dir.join("project").join(path)).unwrap();
    let text = std::fs::read_to_string(dir.join("world.gamecraft")).unwrap();
    let world = gamecraft_world::World::from_json(&text).unwrap();
    let mut game = Game::open(world, &Start::default()).unwrap();
    assert!(game.at_start_menu(), "the engine's start menu first");
    let before = game.host_mut().execute("hud.list", &json!({})).unwrap();
    assert_eq!(before["current"], "builtin", "{before}");
    let (hud, menus) = crate::bundled::interface(
        &[(
            "hud/hearthward.json".to_string(),
            read("hud/hearthward.json"),
        )],
        Some("hearthward"),
        &["lost", "start", "won"].map(|id| (id.to_string(), read(&format!("menus/{id}.json")))),
    )
    .unwrap();
    game.set_bundle_interface(hud, menus);
    let listed = game.host_mut().execute("hud.list", &json!({})).unwrap();
    assert_eq!(listed["current"], "hearthward", "{listed}");
    assert_eq!(listed["profiles"][0]["id"], "hearthward", "{listed}");
    // The start menu that is open is the game's own now: its rules are among its items.
    assert!(game.at_start_menu());
    let state = game.host_mut().execute("ui.state", &json!({})).unwrap();
    let shown = state.to_string();
    assert!(shown.contains("rules1"), "{shown}");
    assert_eq!(state["menu"], "start", "{shown}");
    // Its end menus are the session's, for the conditions that open them (the start menu
    // stays open while its own condition holds, as in a window of the project).
    for id in ["won", "lost"] {
        let entry = game.session().menus().get(id).unwrap();
        assert_eq!(entry.pack.as_deref(), Some(crate::bundled::BUNDLE_PACK));
        assert!(
            entry.menu.opens.is_some(),
            "{id} opens by the round's phase"
        );
    }
}

#[test]
fn a_project_folder_opens_with_its_models_handed_to_the_view_once() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    let mut game = Game::from_project(&dir, &play()).unwrap();
    assert!(game.session().is_playing());
    let mut paths: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    paths.sort();
    assert_eq!(paths, ["models/crate.glb", "models/fence.glb"]);
    assert!(game.take_assets().is_empty(), "handed over once");
    // The crates collide: their bounds reached the running world.
    assert!(
        game.session()
            .current_world()
            .model_bounds("models/crate.glb")
            .is_some()
    );
    let e = Game::from_project(&dir.join("no-such-project"), &play())
        .err()
        .unwrap();
    assert!(e.contains("cannot be opened"), "{e}");
}

// ---- the window follows the player of a project ----

/// A project folder whose world is split into cells of 256 m: flat ground, a block of boxes in
/// cell (1, 0), and (with `character`) one character on the street in cell (0, 0), written as
/// the files of a project are (`pack.json`, `world.json`, a layer folder of cells).
fn cell_project(tag: &str, character: bool) -> std::path::PathBuf {
    let tmp = std::env::temp_dir().join(format!("gamecraft-window-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let project = tmp.join("town");
    let layers = project.join("worlds/main/layers/main");
    std::fs::create_dir_all(&layers).unwrap();
    std::fs::write(
        project.join("pack.json"),
        r#"{"gamecraft_pack": 1, "id": "town", "name": "Town", "version": "0.1.0", "worlds": ["main"]}"#,
    )
    .unwrap();
    std::fs::write(
        project.join("worlds/main/world.json"),
        r#"{"gamecraft_world": 1, "name": "Centre", "seed": 5, "default_layer": "main",
            "layers": ["main"], "cell_size_m": 256.0,
            "terrain": {"size_m": 1024.0, "cell_m": 2.0, "source": {"kind": "flat", "height_m": 0.0}}}"#,
    )
    .unwrap();
    let mut street = String::from("{\"gamecraft_layer\": 1, \"entities\": [\n");
    if character {
        street.push_str(
            // A sight line in a rest: the cameras these projects open are the rig's own.
            r#"    {"id":"resident","name":"Resident","position":[10.0,0.0,20.0],"rotation_y_deg":90.0,"scale":1.0,"components":[{"type":"character","sway":{"stand_mrad":0.0,"crouch_mrad":0.0,"prone_mrad":0.0}}]},
"#,
        );
    }
    street.push_str("    {\"id\":\"lamp\",\"name\":\"Lamp\",\"position\":[12.0,0.0,22.0],\"scale\":1.0,\"components\":[{\"type\":\"shape\",\"kind\":\"box\",\"size\":[0.2,5.0,0.2],\"color\":[0.1,0.1,0.1]}]}\n]}\n");
    std::fs::write(layers.join("0_0.json"), street).unwrap();
    let mut block = String::from("{\"gamecraft_layer\": 1, \"entities\": [\n");
    for i in 0..40 {
        block.push_str(&format!(
            r#"    {{"id":"house-{i}","name":"House {i}","position":[{},0.0,{}],"rotation_y_deg":0.0,"scale":1.0,"components":[{{"type":"shape","kind":"box","size":[10.0,6.0,10.0],"color":[0.8,0.7,0.6]}}]}}"#,
            300.0 + (i % 8) as f64 * 14.0,
            (i / 8) as f64 * 14.0
        ));
        block.push_str(if i == 39 { "\n" } else { ",\n" });
    }
    block.push_str("]}\n");
    std::fs::write(layers.join("1_0.json"), block).unwrap();
    project
}

/// The eyes of `entity`, a character.
fn eyes(entity: &gamecraft_world::Entity) -> DVec3 {
    DVec3::from_array(entity.position) + DVec3::Y * entity.character().unwrap().eye_height_m
}

fn distance(a: [f64; 3], b: DVec3) -> f64 {
    (DVec3::from_array(a) - b).length()
}

/// A window opens a project in cells from the cells round its world's start view: the files
/// round the start are read first, the far one after, and the game that starts is whole.
#[test]
fn a_project_in_cells_opens_from_the_cells_round_its_start() {
    let dir = cell_project("opens-at-start", true);
    // No start recorded (the files were written by hand): the open is whole, and says nothing.
    let game = Game::from_project(&dir, &play()).unwrap();
    assert_eq!(game.start_timings().near, None);
    // The start a save records, and a cell far beyond the radius a window reads first.
    let world_json = dir.join("worlds/main/world.json");
    let text = std::fs::read_to_string(&world_json).unwrap();
    std::fs::write(
        &world_json,
        text.replace(
            r#""cell_size_m": 256.0,"#,
            r#""cell_size_m": 256.0, "start": [10.0, 20.0],"#,
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("worlds/main/layers/main/10_0.json"),
        "{\"gamecraft_layer\": 1, \"entities\": [\n    {\"id\":\"far\",\"name\":\"Far\",\"position\":[2600.0,0.0,10.0],\"scale\":1.0,\"components\":[{\"type\":\"shape\",\"kind\":\"box\",\"size\":[1.0,1.0,1.0],\"color\":[0.1,0.1,0.1]}]}\n]}\n",
    )
    .unwrap();
    let game = Game::from_project(&dir, &play()).unwrap();
    let near = game
        .start_timings()
        .near
        .clone()
        .expect("opened at its start");
    assert_eq!(near["at"], json!([10.0, 20.0]));
    assert_eq!(near["from"], "start");
    assert_eq!(near["read_first"], json!([[0, 0], [1, 0]]), "{near}");
    assert_eq!(near["unread"], 1, "the far cell was read after them");
    // The game is whole: the far entity is there, and the player is the resident.
    let world = game.session().current_world();
    assert!(world.entities().any(|e| e.name == "Far"));
    assert_eq!(world.entity_count(), 43);
    let player = game.player().expect("the character is the player");
    assert_eq!(world.entity(player).unwrap().name, "Resident");
    assert!(game.session().is_playing());
    let line = game.open_line();
    assert!(
        line.contains("the 2 cell files round its start [10.0,20.0] read first and 1 after them"),
        "{line}"
    );
    // Told to follow a character by name, the window opens whole.
    let follow = Start {
        follow: Some("Resident".into()),
        ..play()
    };
    assert_eq!(
        Game::from_project(&dir, &follow)
            .unwrap()
            .start_timings()
            .near,
        None
    );
}

#[test]
fn a_project_folder_with_one_character_opens_with_the_camera_at_that_character() {
    let dir = cell_project("one-character", true);
    let mut game = Game::from_project(&dir, &play()).unwrap();
    assert!(game.session().is_playing(), "the simulation starts");
    let player = game
        .player()
        .expect("the project's one character is the player");
    let entity = game
        .session()
        .current_world()
        .entity(player)
        .unwrap()
        .clone();
    assert_eq!(entity.name, "Resident");
    // Third person (the window's first view): the camera looks at the character's eyes from
    // behind and above it, a boom's length away.
    let behind = game.camera(16.0 / 9.0);
    assert!(behind.validate().is_ok(), "{behind:?}");
    assert!(distance(behind.target, eyes(&entity)) < 1e-9, "{behind:?}");
    let boom = distance(behind.position, eyes(&entity));
    assert!(
        (rig::BOOM_MIN_M..=rig::BOOM_M).contains(&boom),
        "a boom's length: {boom}"
    );
    assert!(
        behind.position[1] > eyes(&entity).y,
        "from above: {behind:?}"
    );
    // The camera is behind the character: it faces 90 degrees (west, -X), so the boom is
    // east of it, on its line of sight.
    let back = DVec3::from_array(behind.position) - eyes(&entity);
    assert!(back.x > 0.0 && back.z.abs() < 1e-9, "{back:?}");
    // After a few frames on the ground the camera is still the character's.
    frames(&mut game, 30);
    let entity = game
        .session()
        .current_world()
        .entity(player)
        .unwrap()
        .clone();
    assert!(
        entity.position[1].abs() < 1e-3,
        "grounded: {:?}",
        entity.position
    );
    let again = game.camera(16.0 / 9.0);
    assert!(distance(again.target, eyes(&entity)) < 1e-9, "{again:?}");
    // First person (F1): the camera is at the character's eyes, looking the way it faces.
    game.key(Key::ToggleView, true);
    let at_eyes = game.camera(1.5);
    assert!(
        distance(at_eyes.position, eyes(&entity)) < 1e-9,
        "{at_eyes:?}"
    );
    let forward = (DVec3::from_array(at_eyes.target) - eyes(&entity)).normalize();
    let facing = yaw_forward(entity.rotation_y_deg);
    assert!(
        (forward - facing).length() < 1e-9,
        "{forward:?} against {facing:?}"
    );
    assert!(facing.x < 0.0, "90 degrees faces west: {facing:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_project_folder_with_no_character_still_frames_the_whole_world() {
    let dir = cell_project("no-character", false);
    let game = Game::from_project(&dir, &play()).unwrap();
    assert_eq!(game.player(), None);
    let expected = Camera::framing(
        game.session().current_world(),
        game.session().current_heights(),
        16.0 / 9.0,
    );
    assert_eq!(game.camera(16.0 / 9.0), expected);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_character_added_to_a_celled_project_through_the_commands_is_followed_at_the_next_open() {
    // As a builder adds one: entity.add in the default layer, then project.save.
    let dir = cell_project("added", false);
    let host = gamecraft_automation::Host::new(
        World::new("Untitled", 0),
        gamecraft_automation::Access {
            read_root: Some(dir.clone()),
            write_root: Some(dir.clone()),
            max_world_bytes: None,
            cache_beside_files: false,
        },
    );
    let mut host = host;
    let opened = host
        .execute("project.open", &json!({"path": dir.display().to_string()}))
        .unwrap();
    assert_eq!(opened["entities"], json!(41));
    let added = host
        .execute(
            "entity.add",
            &json!({"name": "Resident", "position": [10.0, 0.0, 20.0], "rotation_y_deg": 90.0,
                     "components": [{"type": "character"}]}),
        )
        .unwrap();
    assert!(added["id"].is_u64(), "{added}");
    let saved = host.execute("project.save", &json!({})).unwrap();
    let written = saved["written"].as_array().unwrap().clone();
    // The character's cell file, and since 2026-12-16 the world.json: the world has a
    // player now, so the save records where its start view stands.
    assert_eq!(
        written,
        [
            json!("worlds/main/layers/main/0_0.json"),
            json!("worlds/main/world.json")
        ],
        "{saved}"
    );
    drop(host);
    let mut game = Game::from_project(&dir, &play()).unwrap();
    // The window opened from the cells round that start.
    let near = game
        .start_timings()
        .near
        .clone()
        .expect("opened at its start");
    assert_eq!(near["at"], json!([10.0, 20.0]));
    let player = game
        .player()
        .expect("the saved character is the player at the next open");
    assert_eq!(
        game.session().current_world().entity(player).unwrap().name,
        "Resident"
    );
    assert!(game.follows().to_string().contains("`Resident`"));
    frames(&mut game, 10);
    let entity = game
        .session()
        .current_world()
        .entity(player)
        .unwrap()
        .clone();
    let behind = game.camera(16.0 / 9.0);
    assert!(distance(behind.target, eyes(&entity)) < 1e-9, "{behind:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_window_says_whom_it_follows_and_why_it_frames() {
    let dir = cell_project("followed", true);
    let mut game = Game::from_project(&dir, &play()).unwrap();
    let player = game.player().unwrap();
    let line = game.follows().to_string();
    assert_eq!(
        line,
        format!(
            "The window follows `Resident` (entity {}), third person.",
            player.0
        )
    );
    game.key(Key::ToggleView, true);
    assert_eq!(
        game.follows().to_string(),
        format!(
            "The window follows `Resident` (entity {}), first person.",
            player.0
        )
    );
    // A camera that is not valid is said with its reason.
    let told = Follows::InvalidCamera {
        id: player,
        name: "Resident".into(),
        why: "camera.position[1] is NaN".into(),
    }
    .to_string();
    assert_eq!(
        told,
        format!(
            "The window shows the whole world from above: the camera of `Resident` (entity {}) \
             is not valid: camera.position[1] is NaN",
            player.0
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
    // Without a character: the world is named, and so is the way out.
    let dir = cell_project("unfollowed", false);
    let game = Game::from_project(&dir, &play()).unwrap();
    assert_eq!(
        game.follows().to_string(),
        "The window shows the whole world from above: the world `Centre` has no character to \
         follow. Add one (entity.add with a `character` component) and the window follows it."
    );
    let _ = std::fs::remove_dir_all(&dir);
    // The example valley: its first character by id.
    let game = Game::new(example_world());
    let line = game.follows().to_string();
    assert!(
        line.starts_with("The window follows `Scout` (entity "),
        "{line}"
    );
    assert!(line.ends_with("third person."), "{line}");
}

#[test]
fn the_player_is_searched_for_again_only_when_it_could_have_changed() {
    let dir = cell_project("searches", true);
    let mut game = Game::from_project(&dir, &play()).unwrap();
    let resident = game.player().unwrap();
    let searches = game.player_searches();
    assert!(searches >= 1, "found at the start");
    // Frames, with ticks: no search.
    assert!(frames(&mut game, 120) > 0);
    assert_eq!(game.player_searches(), searches, "a frame costs no search");
    // A control line that changes nothing: no search.
    game.control(r#"{"id": 1, "method": "engine.execute", "params": {"command": "sim.state"}}"#);
    game.control(r#"{"id": 2, "method": "engine.execute", "params": {"command": "entity.get", "params": {"entity": "Lamp"}}}"#);
    assert_eq!(game.player_searches(), searches, "a query costs no search");
    // A character added while playing (the game master's hand): the world changed, and the
    // player of a lower id stays the player.
    let added = game
        .control(r#"{"id": 3, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "Visitor", "position": [14.0, 0.0, 20.0], "components": [{"type": "character"}]}}}"#)
        .unwrap();
    assert!(added.contains("\"ok\":true"), "{added}");
    assert_eq!(game.player(), Some(resident));
    assert_eq!(game.player_searches(), searches + 1);
    // The player removed: the next character is the player, at once.
    let removed = game
        .control(r#"{"id": 4, "method": "engine.execute", "params": {"command": "entity.remove", "params": {"id": "Resident"}}}"#)
        .unwrap();
    assert!(removed.contains("\"ok\":true"), "{removed}");
    let visitor = game.player().expect("the visitor is the player now");
    assert_ne!(visitor, resident);
    let world = game.session().current_world();
    assert_eq!(world.entity(visitor).unwrap().name, "Visitor");
    assert!(game.follows().to_string().contains("`Visitor`"));
    // The last character removed through the session itself (no control line): the game
    // sees it at its next frame, and frames the whole world.
    game.session_mut()
        .run("entity.remove", &json!({"id": visitor}))
        .unwrap();
    assert_eq!(game.player(), None, "no longer a character: one lookup");
    game.frame(DT);
    assert_eq!(game.player(), None);
    assert!(matches!(game.follows(), Follows::NoCharacter { .. }));
    let before = game.player_searches();
    // Added back through the session: seen at the next frame.
    game.session_mut()
        .run(
            "entity.add",
            &json!({"name": "Back", "position": [10.0, 0.0, 20.0], "components": [{"type": "character"}]}),
        )
        .unwrap();
    game.frame(DT);
    assert_eq!(game.player_searches(), before + 1);
    assert_eq!(
        game.session()
            .current_world()
            .entity(game.player().unwrap())
            .unwrap()
            .name,
        "Back"
    );
    // A restart searches again: the document's player.
    game.key(Key::Restart, true);
    let player = game.player().unwrap();
    assert_eq!(
        game.session().current_world().entity(player).unwrap().name,
        "Resident"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the frame costs work in proportion to the characters ----

/// `statics` boxes, then two characters.
fn town(statics: usize) -> World {
    let mut world = World::new("town", 1);
    for i in 0..statics {
        world
            .add_entity(EntityDraft {
                position: [(i % 100) as f64 * 2.0 + 10.0, 0.0, (i / 100) as f64 * 2.0],
                components: vec![Component::Shape(gamecraft_world::Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    for at in [[0.0, 0.0, 0.0], [3.0, 0.0, 0.0]] {
        world
            .add_entity(EntityDraft {
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// A frame of play asks the session for its step and for nothing else: the messages the
/// scenario shows are read without a command ([`gamecraft_engine::Session::messages_showing`]).
/// Until 2026-12-25 every frame ran `sim.state` too, every character, vehicle and body of the
/// world as JSON, to read its messages. And what the window tells its player is the same:
/// a message shown is told once, in the frame after.
#[test]
fn a_frame_of_play_runs_the_step_and_no_other_command() {
    let mut game = Game::new(example_world());
    for _ in 0..5 {
        game.frame(DT);
    }
    let _ = game.take_notices();
    const FRAMES: u64 = 30;
    let ran = game.session().commands_run();
    let mut ticks = 0_u64;
    for _ in 0..FRAMES {
        ticks += u64::from(game.frame(DT));
    }
    assert_eq!(ticks, FRAMES, "a tick a frame");
    assert_eq!(
        game.session().commands_run() - ran,
        FRAMES,
        "{FRAMES} frames of play ran more than their steps"
    );
    assert!(game.take_notices().is_empty(), "nothing to tell");
    game.session_mut()
        .run(
            "message.show",
            &json!({"text": "Find the oak", "seconds": 60}),
        )
        .unwrap();
    game.frame(DT);
    let told = game.take_notices();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Find the oak"), "{told:?}");
    game.frame(DT);
    assert!(game.take_notices().is_empty(), "told once");
}

#[test]
fn a_window_frame_walks_no_entity_however_big_the_world() {
    for statics in [40, 4_000] {
        let mut game = Game::new(town(statics));
        game.key(Key::Forward, true);
        // The first frames settle: the hand-over of assets takes its baseline once.
        frames(&mut game, 3);
        let _ = game.take_assets();
        for frame in 0..10 {
            let before = gamecraft_world::entity_walks();
            game.frame(DT);
            let _ = game.take_assets();
            let _ = game.display_world();
            let _ = game.camera(1.5);
            let _ = game.follows();
            assert_eq!(
                gamecraft_world::entity_walks() - before,
                0,
                "{statics} statics, frame {frame}: the frame walked the world"
            );
        }
        assert_eq!(game.player_searches(), 1, "the player was looked for once");
    }
}

/// A window asks with every frame which assets it must hand its renderer. What the prefabs
/// show is read once, and again only when a prefab or a sheet changed: a frame in which the
/// player walks reads no prefab, however many the packs hold. Each frame read them all.
#[test]
fn a_window_frame_reads_no_prefab_for_the_assets_it_shows() {
    let mut world = town(40);
    for i in 0..50 {
        world
            .put_prefab(
                serde_json::from_value(serde_json::json!({
                    "id": format!("hut-{i}"),
                    "name": format!("Hut {i}"),
                    "components": [{"type": "model", "asset": "models/hall.glb"}],
                }))
                .unwrap(),
            )
            .unwrap();
    }
    let reads = gamecraft_automation::prefab_asset_reads;
    let before = reads();
    let mut game = Game::new(world);
    game.key(Key::Forward, true);
    frames(&mut game, 3);
    let _ = game.take_assets();
    assert!(
        reads() > before,
        "the prefabs were read for the first frame"
    );
    let before = reads();
    for _ in 0..10 {
        game.frame(DT);
        let _ = game.take_assets();
    }
    assert_eq!(
        reads() - before,
        0,
        "ten frames read the world's 50 prefabs for the assets they show"
    );
}

/// A window's frame copies the world several times (the world as shown, the world the assets
/// were last handed over for, the world its navigation was made for) and compares it as
/// often; none of it writes or reads what the host measured of the model assets, here 60 000
/// collision triangles, whether the player walks or stands. A copy of a world that copied
/// them wrote them all, several times a frame, and a frame in which nobody moved compared
/// them all.
#[test]
fn a_window_frame_copies_and_reads_nothing_the_host_measured() {
    use gamecraft_world::{ModelMesh, ModelMeshes, TriMesh};
    let mut world = town(400);
    let triangles = 60_000_u32;
    let positions = (0..triangles + 2)
        .map(|i| {
            [
                f64::from(i % 64) * 0.1,
                f64::from(i % 2),
                f64::from(i / 64) * 0.1,
            ]
        })
        .collect();
    let indices = (0..triangles).flat_map(|i| [i, i + 1, i + 2]).collect();
    world.set_model_meshes(BTreeMap::from([(
        "models/hall.glb".to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Hall".into(),
                material: None,
                mesh: TriMesh::new(positions, indices),
            }],
            notes: Vec::new(),
        },
    )]));
    let bytes = world.measured().bytes();
    assert!(bytes > 60_000 * 12, "{bytes} bytes handed over");
    let mut game = Game::new(world);
    // The first frames settle: the hand-over of assets takes its baseline once.
    frames(&mut game, 3);
    let _ = game.take_assets();
    assert_eq!(
        game.session().current_world().measured().bytes(),
        bytes,
        "the running world has what the document was handed"
    );
    for walking in [true, false] {
        game.key(Key::Forward, walking);
        frames(&mut game, 2);
        let _ = game.take_assets();
        let copies = gamecraft_world::world_copies();
        let written = gamecraft_world::measured_bytes_written();
        let compared = gamecraft_world::measured_bytes_compared();
        for _ in 0..10 {
            game.frame(DT);
            let _ = game.take_assets();
            let shown = game.display_world();
            let _ = game.camera(1.5);
            drop(shown);
        }
        assert!(
            gamecraft_world::world_copies() - copies >= 10,
            "a frame shows a copy of the world"
        );
        assert_eq!(
            (
                gamecraft_world::measured_bytes_written() - written,
                gamecraft_world::measured_bytes_compared() - compared
            ),
            (0, 0),
            "ten frames (walking: {walking}) wrote and read what the host measured \
             ({bytes} bytes handed over)"
        );
    }
}

#[test]
fn the_window_follows_the_first_character_and_keeps_no_hashes() {
    let mut game = Game::new(town(30));
    let first = game.player().unwrap();
    let lowest = game
        .session()
        .current_world()
        .entities()
        .find(|e| e.character().is_some())
        .map(|e| e.id);
    assert_eq!(Some(first), lowest);
    frames(&mut game, 5);
    assert_eq!(game.player(), Some(first));
    let journal = game.session().journal().unwrap();
    assert!(!journal.entries.is_empty());
    assert!(journal.entries.iter().all(|e| e.hash.is_none()));
    // The automation's answer still carries the hash by default.
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    assert!(state["hash"].is_string());
}

// ---- the device ----

/// The window asks an adapter only for what it has, so an adapter without the indirect
/// feature still gives a device; with the feature it is on.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn an_adapter_without_the_indirect_feature_still_gives_a_device() {
    use crate::app::{device_of, wanted_features, wanted_limits};
    use wgpu::Features;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        println!("skipping: no graphics adapter");
        return;
    };
    let has = adapter.features();
    let all = Features::TEXTURE_COMPRESSION_BC
        | Features::INDIRECT_FIRST_INSTANCE
        | Features::TIMESTAMP_QUERY;
    // Only what the adapter has is asked for, never more.
    assert_eq!(wanted_features(has), has & all);
    assert_eq!(wanted_features(all), all);
    assert_eq!(
        wanted_features(wgpu::Features::empty()),
        wgpu::Features::empty()
    );
    // An adapter without the indirect feature (as a browser or an old driver may be) is
    // asked for nothing it lacks, and gives a device.
    let without = wanted_features(has - Features::INDIRECT_FIRST_INSTANCE);
    assert!(!without.contains(Features::INDIRECT_FIRST_INSTANCE));
    assert_eq!(
        without,
        has & (Features::TEXTURE_COMPRESSION_BC | Features::TIMESTAMP_QUERY)
    );
    let (device, _queue) = pollster::block_on(device_of(
        &adapter,
        without,
        wanted_limits(adapter.limits()),
    ))
    .unwrap();
    assert!(
        !device
            .features()
            .contains(Features::INDIRECT_FIRST_INSTANCE)
    );
    drop(device);
    // With all it has: a device too, the feature on when the adapter has it.
    let (device, _queue) = pollster::block_on(device_of(
        &adapter,
        wanted_features(has),
        wanted_limits(adapter.limits()),
    ))
    .unwrap();
    assert_eq!(
        device
            .features()
            .contains(Features::INDIRECT_FIRST_INSTANCE),
        has.contains(Features::INDIRECT_FIRST_INSTANCE)
    );
    assert_eq!(
        device.features().contains(Features::TEXTURE_COMPRESSION_BC),
        has.contains(Features::TEXTURE_COMPRESSION_BC)
    );
    // The GPU's own time by pass (`view.stats`' `gpu_ms`) needs timestamp queries: on when
    // the adapter has them.
    assert_eq!(
        device.features().contains(Features::TIMESTAMP_QUERY),
        has.contains(Features::TIMESTAMP_QUERY)
    );
    // The device's limits are the ones asked of the adapter: its three buffer limits, the
    // defaults for the rest. A device of wgpu's bare defaults refuses a buffer binding over
    // 128 MiB whatever the adapter can do, which is how a large map's top view failed.
    assert_eq!(device.limits(), wanted_limits(adapter.limits()));
}

/// The window asks an adapter for its three buffer limits and for nothing else: the rest of
/// the request is wgpu's defaults, so the renderer is asked for what its layouts and textures
/// were built against, whatever the machine.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_window_asks_the_adapter_for_its_buffer_limits_and_nothing_else() {
    use crate::app::wanted_limits;
    use wgpu::Limits;
    let defaults = Limits::default();
    // A desktop adapter: far larger buffers, and more of everything else too.
    let desktop = Limits {
        max_buffer_size: 1 << 34,
        max_storage_buffer_binding_size: 1 << 32,
        max_uniform_buffer_binding_size: 1 << 20,
        max_texture_dimension_2d: 32768,
        max_bind_groups: 8,
        max_storage_buffers_per_shader_stage: 16,
        ..defaults.clone()
    };
    let asked = wanted_limits(desktop.clone());
    assert_eq!(
        asked,
        Limits {
            max_buffer_size: 1 << 34,
            max_storage_buffer_binding_size: 1 << 32,
            max_uniform_buffer_binding_size: 1 << 20,
            ..defaults.clone()
        }
    );
    // The request stays within what the adapter has.
    assert!(asked.check_limits(&desktop));
    // An adapter at the defaults is asked for the defaults.
    assert_eq!(wanted_limits(defaults.clone()), defaults);
    // An adapter with less than a default (an old driver's 16 KiB uniform binding and 64 MiB
    // storage binding) is asked for what it has, never for what it lacks: it still gives a
    // device.
    let small = Limits {
        max_buffer_size: 64 << 20,
        max_storage_buffer_binding_size: 64 << 20,
        max_uniform_buffer_binding_size: 16 << 10,
        ..defaults.clone()
    };
    let asked = wanted_limits(small.clone());
    assert_eq!(
        asked,
        Limits {
            max_buffer_size: 64 << 20,
            max_storage_buffer_binding_size: 64 << 20,
            max_uniform_buffer_binding_size: 16 << 10,
            ..defaults
        }
    );
    assert!(asked.check_limits(&small));
}

// ---- the view a world starts in, and whom the window follows ----

/// A world of two characters on flat ground and a lamp between them, seen as `view` says.
fn patrol(view: View) -> World {
    let mut world = World::new("Patrol", 3);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.view = view;
    for (name, x) in [("Scout", 0.0), ("Sentry", 5.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 0.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
        .add_entity(EntityDraft {
            name: "Lamp".into(),
            position: [2.5, 0.0, 1.0],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A realism-first game's rule: through the character's eyes only, no crosshair.
fn strict() -> View {
    View {
        start: ViewMode::FirstPerson,
        third_person: false,
        crosshair: false,
        game_master: false,
        hud_profiles: Vec::new(),
        camera: None,
        fov_y_deg: VIEW_FOV_DEFAULT_DEG,
        turn_based: false,
    }
}

/// The name of the character the window follows.
fn followed(game: &Game) -> String {
    game.session()
        .current_world()
        .entity(game.player().expect("a character is followed"))
        .unwrap()
        .name
        .clone()
}

#[test]
fn the_window_starts_in_the_view_the_world_names() {
    // A world that says nothing: the third person, as every window started before.
    let game = Game::new(patrol(View::default()));
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert!(game.crosshair());
    assert_eq!(
        game.follows().to_string(),
        "The window follows `Scout` (entity 1), third person."
    );
    let game = Game::new(patrol(View::starting(ViewMode::FirstPerson)));
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert!(game.crosshair(), "the crosshair is the world's to hide");
    assert_eq!(
        game.follows().to_string(),
        "The window follows `Scout` (entity 1), first person."
    );
    // F1 still switches where the world allows it.
    let mut game = Game::new(patrol(View::starting(ViewMode::FirstPerson)));
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
}

#[test]
fn a_world_that_forbids_the_third_person_keeps_the_view_in_the_first() {
    let mut game = Game::new(patrol(strict()));
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert!(!game.crosshair(), "the world hides it");
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::FirstPerson, "F1 does nothing");
    let told = game.take_notices();
    assert!(
        told.iter().any(|l| l.contains("does not allow the third")),
        "{told:?}"
    );
    // The pad's select button is the same key.
    game.pad(
        &crate::pad::PadState {
            select: true,
            ..Default::default()
        },
        DT,
    );
    assert_eq!(game.view(), ViewMode::FirstPerson);
}

#[test]
fn a_forbidden_view_is_refused_with_a_sentence_and_the_way_out() {
    let world = patrol(strict());
    let ask = Start {
        view: Some(ViewMode::ThirdPerson),
        follow: None,
        menu: false,
        ..Start::default()
    };
    let e = Game::open(world, &ask).err().unwrap();
    assert!(
        e.contains("`--view third`")
            && e.contains("`Patrol`")
            && e.contains("does not allow the third person")
            && e.contains("`--view first`"),
        "{e}"
    );
    // The first person is fine, and so is no flag: the world's own start.
    let game = Game::open(
        patrol(strict()),
        &Start {
            view: Some(ViewMode::FirstPerson),
            follow: None,
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(game.view(), ViewMode::FirstPerson);
    // On a world that allows the third person, `--view` picks either.
    let game = Game::open(
        patrol(View::default()),
        &Start {
            view: Some(ViewMode::FirstPerson),
            follow: None,
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(game.view(), ViewMode::FirstPerson);
}

#[test]
fn a_restart_goes_back_to_the_starting_view() {
    let mut game = Game::new(patrol(View::default()));
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    game.key(Key::Restart, true);
    assert_eq!(game.view(), ViewMode::ThirdPerson, "the world's start");
    // The view asked for is the start of every start.
    let mut game = Game::open(
        patrol(View::default()),
        &Start {
            view: Some(ViewMode::FirstPerson),
            follow: None,
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    game.key(Key::Restart, true);
    assert_eq!(game.view(), ViewMode::FirstPerson, "the flag's view");
}

#[test]
fn the_field_of_view_is_the_worlds_in_both_views_and_the_players_own_goes_over_it() {
    // A world that says nothing about it: what every window showed.
    let game = Game::new(patrol(View::default()));
    assert_eq!(game.fov_y_deg(), 70.0);
    assert_eq!(game.fov_y_deg(), rig::FOV_DEG);
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 70.0, "the third person");
    // The world's own, in both views: what the aim and the focus narrow starts from it.
    let wide = View {
        fov_y_deg: 95.0,
        ..View::default()
    };
    let game = Game::new(patrol(wide.clone()));
    assert_eq!(game.fov_y_deg(), 95.0);
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 95.0, "the third person");
    let mut game = Game::new(patrol(wide.clone()));
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert!(close(game.camera(16.0 / 9.0).fov_y_deg, 95.0, 1e-9));
    // The player's own goes over the world's, for one run, in both views.
    let ask = Start {
        fov: Some(80.0),
        menu: false,
        ..Start::default()
    };
    let game = Game::open(patrol(wide.clone()), &ask).unwrap();
    assert_eq!(game.fov_y_deg(), 80.0);
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 80.0, "the third person");
    let mut game = game;
    game.key(Key::ToggleView, true);
    assert!(close(game.camera(16.0 / 9.0).fov_y_deg, 80.0, 1e-9));
    game.key(Key::Restart, true);
    assert_eq!(game.fov_y_deg(), 80.0, "the flag holds for every start");
    // Set while it runs, as the browser's `?fov=` is; a number that is not one is nobody's,
    // and nothing is the world's again.
    let mut game = Game::new(patrol(wide));
    game.set_fov(Some(105.0));
    assert_eq!(game.fov_y_deg(), 105.0);
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 105.0);
    game.set_fov(Some(f64::NAN));
    assert_eq!(game.fov_y_deg(), 95.0, "NaN is nobody's field of view");
    game.set_fov(None);
    assert_eq!(game.fov_y_deg(), 95.0);
    // The narrowest and the widest a world may ask are the camera's.
    for degrees in [30.0, 120.0] {
        let rule = View {
            fov_y_deg: degrees,
            ..View::default()
        };
        assert_eq!(Game::new(patrol(rule)).fov_y_deg(), degrees);
    }
}

#[test]
fn a_view_set_of_the_field_of_view_applies_to_the_window_at_once_and_not_to_the_document() {
    let mut game = Game::new(patrol(View::default()));
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 70.0);
    let reply = game
        .control(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "view.set", "params": {"fov_y_deg": 100}}}"#,
        )
        .unwrap();
    assert!(reply.contains("\"ok\":true"), "{reply}");
    assert!(reply.contains("\"fov_y_deg\":100.0"), "{reply}");
    assert_eq!(game.fov_y_deg(), 100.0, "read as it stands");
    assert_eq!(
        game.camera(16.0 / 9.0).fov_y_deg,
        100.0,
        "and by the camera at once"
    );
    // A value no camera can have is refused, naming the parameter, and changes nothing.
    let reply = game
        .control(
            r#"{"id": 2, "method": "engine.execute", "params": {"command": "view.set", "params": {"fov_y_deg": 200}}}"#,
        )
        .unwrap();
    assert!(
        reply.contains("view.fov_y_deg") && reply.contains("30 to 120"),
        "{reply}"
    );
    assert_eq!(game.fov_y_deg(), 100.0);
    // The document is untouched until the result is kept: a restart is the world it was.
    game.key(Key::Restart, true);
    assert_eq!(game.fov_y_deg(), 70.0);
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 70.0);
}

#[test]
fn the_view_rule_of_the_running_world_is_honoured_at_once() {
    let mut game = Game::new(patrol(View::default()));
    assert!(game.crosshair());
    // A game master (or an agent on --stdin) forbids the third person while it is shown. The
    // world then starts in the first person, as the rule asks.
    let reply = game
        .control(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "view.set", "params": {"start": "first_person", "third_person": false, "crosshair": false}}}"#,
        )
        .unwrap();
    assert!(reply.contains("\"ok\":true"), "{reply}");
    assert!(
        !game.crosshair(),
        "read as it stands, not at the next frame"
    );
    assert_eq!(game.view(), ViewMode::ThirdPerson, "until the next frame");
    frames(&mut game, 1);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    let told = game.take_notices();
    assert!(
        told.iter()
            .any(|l| l.contains("no longer allows the third")),
        "{told:?}"
    );
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::FirstPerson, "and it stays there");
    // The document is untouched until the result is kept: a restart is the world it was.
    game.key(Key::Restart, true);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert!(game.crosshair());
}

#[test]
fn follow_names_the_character_the_window_follows() {
    let ask = |name: &str| Start {
        view: None,
        follow: Some(name.into()),
        menu: false,
        ..Start::default()
    };
    let mut game = Game::open(patrol(View::default()), &ask("Sentry")).unwrap();
    assert_eq!(followed(&game), "Sentry");
    assert_eq!(
        game.follows().to_string(),
        "The window follows `Sentry` (entity 2), third person."
    );
    frames(&mut game, 5);
    assert_eq!(followed(&game), "Sentry");
    // Case and spaces around a name do not matter, as nowhere in the engine.
    let game = Game::open(patrol(View::default()), &ask(" sentry ")).unwrap();
    assert_eq!(followed(&game), "Sentry");
    // The example valley's character.
    let game = Game::open(example_world(), &ask("Scout")).unwrap();
    assert_eq!(followed(&game), "Scout");
    // An unknown name is refused, and the sentence lists the characters.
    let e = Game::open(patrol(View::default()), &ask("Visitor"))
        .err()
        .unwrap();
    assert!(
        e.contains("`--follow Visitor`")
            && e.contains("`Patrol`")
            && e.contains("`Scout`")
            && e.contains("`Sentry`"),
        "{e}"
    );
    // A name that is no character's is refused the same way.
    let e = Game::open(patrol(View::default()), &ask("Lamp"))
        .err()
        .unwrap();
    assert!(
        e.contains("`--follow Lamp`") && e.contains("`Scout`"),
        "{e}"
    );
    // A world without a character says so, and the way out.
    let e = Game::open(World::new("Empty", 1), &ask("Anyone"))
        .err()
        .unwrap();
    assert!(
        e.contains("`--follow Anyone`")
            && e.contains("`Empty`")
            && e.contains("has no character to follow")
            && e.contains("entity.add"),
        "{e}"
    );
}

#[test]
fn more_than_ten_characters_are_listed_up_to_ten() {
    let mut world = World::new("Crowd", 1);
    for i in 0..12 {
        world
            .add_entity(EntityDraft {
                name: format!("Walker {i}"),
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let e = Game::open(
        world,
        &Start {
            view: None,
            menu: false,
            follow: Some("Nobody".into()),
            ..Start::default()
        },
    )
    .err()
    .unwrap();
    assert!(
        e.contains("`Walker 0`")
            && e.contains("`Walker 9`")
            && !e.contains("`Walker 10`")
            && e.contains("and 2 more"),
        "{e}"
    );
}

#[test]
fn a_followed_character_that_is_gone_is_told_and_followed_again_when_it_is_back() {
    let mut game = Game::open(
        patrol(View::default()),
        &Start {
            view: None,
            menu: false,
            follow: Some("Sentry".into()),
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(followed(&game), "Sentry");
    // Removed while playing (another character is still there): the world is framed, and said.
    let removed = game
        .control(r#"{"id": 1, "method": "engine.execute", "params": {"command": "entity.remove", "params": {"id": "Sentry"}}}"#)
        .unwrap();
    assert!(removed.contains("\"ok\":true"), "{removed}");
    assert_eq!(game.player(), None, "not the first character instead");
    let line = game.follows().to_string();
    assert!(
        line.starts_with("The window shows the whole world from above: the character `Sentry`")
            && line.contains("`Patrol`")
            && line.contains("entity.add"),
        "{line}"
    );
    // Added back by name: followed again, at the next frame.
    game.session_mut()
        .run(
            "entity.add",
            &json!({"name": "Sentry", "position": [5.0, 0.0, 0.0], "components": [{"type": "character"}]}),
        )
        .unwrap();
    game.frame(DT);
    assert_eq!(followed(&game), "Sentry");
    // A restart follows the document's character of that name.
    game.key(Key::Restart, true);
    assert_eq!(followed(&game), "Sentry");
}

/// The cell project with `view` in its `world.json`, as a builder writes it.
fn project_with_view(tag: &str, view: &str) -> std::path::PathBuf {
    let dir = cell_project(tag, true);
    let path = dir.join("worlds/main/world.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let with_view = text.replace(
        "\"cell_size_m\": 256.0,",
        &format!("\"cell_size_m\": 256.0, \"view\": {view},"),
    );
    assert_ne!(with_view, text);
    std::fs::write(&path, with_view).unwrap();
    dir
}

#[test]
fn a_project_says_how_it_is_seen() {
    let dir = project_with_view(
        "view",
        "{\"start\": \"first_person\", \"third_person\": false, \"crosshair\": false}",
    );
    let mut game = Game::from_project(&dir, &play()).unwrap();
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert!(!game.crosshair());
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    let e = Game::from_project(
        &dir,
        &Start {
            view: Some(ViewMode::ThirdPerson),
            follow: None,
            ..Start::default()
        },
    )
    .err()
    .unwrap();
    assert!(
        e.contains("`--view third`") && e.contains("`Centre`"),
        "{e}"
    );
    let game = Game::from_project(
        &dir,
        &Start {
            view: None,
            menu: false,
            follow: Some("resident".into()),
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(followed(&game), "Resident");
    let _ = std::fs::remove_dir_all(&dir);
    // A project that says nothing about it opens as before: the third person, a crosshair.
    let dir = cell_project("no-view", true);
    let game = Game::from_project(
        &dir,
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert!(game.crosshair());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- the control channel (`--control`, and `--stdin` through the same path) ----

/// A transparent PNG of 1 x 1 pixels: the stand-in's frame.
#[cfg(not(target_arch = "wasm32"))]
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn the_control_socket_is_a_flag_with_a_path() {
    let a = parse(&["valley.gamecraft", "--control", "/tmp/gamecraft.sock"]).unwrap();
    assert_eq!(
        a.control.as_deref(),
        Some(std::path::Path::new("/tmp/gamecraft.sock"))
    );
    assert_eq!(Args::default().control, None);
    let e = parse(&["--control"]).unwrap_err();
    assert!(e.contains("--control"), "{e}");
    let e = parse(&["--controll", "x.sock"]).unwrap_err();
    assert!(e.contains("--controll") && e.contains("--control"), "{e}");
    assert!(args::USAGE.contains("--control PATH"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_line_asks_for_the_frame_only_when_it_runs_the_screenshot_command() {
    use crate::control::asks_for_frame;
    assert!(asks_for_frame(
        r#"{"id":1,"method":"engine.execute","params":{"command":"view.screenshot"}}"#
    ));
    assert!(asks_for_frame(
        r#"{"method":"batch","params":{"steps":[{"command":"entity.set","params":{}},{"command":"view.screenshot"}]}}"#
    ));
    assert!(!asks_for_frame(
        r#"{"method":"engine.commands","params":{"id":"view.screenshot"}}"#
    ));
    assert!(!asks_for_frame(
        r#"{"method":"engine.execute","params":{"command":"world.set","params":{"name":"view.screenshot"}}}"#
    ));
    assert!(!asks_for_frame("not json"));
    assert!(!asks_for_frame(""));
}

/// A stand-in for the window the control asks ([`crate::control::Window`]): counts its frames
/// and what it says to have played, and has the player standing in its idle from the second
/// time it is asked on.
struct StandIn {
    frames: Cell<usize>,
    plays: Cell<usize>,
    scout: EntityId,
    /// How many times a line asked for the window's streamer, and the streamer it keeps by the
    /// real rule (the stand-in draws nothing: it keeps no entity and no chunk).
    asks: Cell<usize>,
    streamer: std::cell::RefCell<Option<gamecraft_project::Streamer>>,
}

impl crate::control::Window for StandIn {
    fn streaming(
        &mut self,
        _game: &mut Game,
        ask: gamecraft_automation::StreamingAsk,
    ) -> Result<Option<gamecraft_render::StreamingReport>, String> {
        self.asks.set(self.asks.get() + 1);
        let current = self.streamer.borrow().as_ref().map(|s| *s.settings());
        // As the renderer does: a new rule starts where the one before stood.
        let point = self.streamer.borrow().as_ref().and_then(|s| s.point());
        *self.streamer.borrow_mut() = match ask.resolve(current)? {
            Some(settings) => {
                let mut streamer = gamecraft_project::Streamer::new(settings).unwrap();
                if let Some(point) = point {
                    streamer.update(point, None);
                }
                Some(streamer)
            }
            None => None,
        };
        if let Some(eye) = ask.eye
            && let Some(streamer) = self.streamer.borrow_mut().as_mut()
        {
            streamer.update(eye, None);
        }
        let borrow = self.streamer.borrow();
        let Some(streamer) = borrow.as_ref() else {
            return Ok(None);
        };
        Ok(Some(streamer.report()))
    }

    fn picture(&mut self, _game: &mut Game) -> Result<gamecraft_automation::Rendered, String> {
        self.frames.set(self.frames.get() + 1);
        Ok(gamecraft_automation::Rendered {
            png: PNG_1X1.to_vec(),
            info: json!({"view": "third_person"}),
        })
    }

    fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        self.plays.set(self.plays.get() + 1);
        let mut played = BTreeMap::new();
        if self.plays.get() > 1 {
            played.insert(self.scout, idle_report());
        }
        played
    }
}

/// What a frame played for a character standing in its idle: the report `graph.state` says.
fn idle_report() -> LocomotionReport {
    use gamecraft_world::statemachine::Value;
    LocomotionReport {
        machine: "locomotion".to_string(),
        layers: vec![LocomotionLayer {
            id: "idle".to_string(),
            name: "stand idle".to_string(),
            clip: None,
            share: 1.0,
            time_s: 0.0,
            since_s: 0.5,
        }],
        parameters: vec![("speed_mps".to_string(), Value::Number(0.0))],
        rate: 1.0,
        fading: None,
        problems: Vec::new(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn control_lines_are_answered_on_the_sink_and_the_frame_is_taken_first() {
    use crate::control::{Control, LatestFrame};
    use std::sync::mpsc::channel;
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let frame = LatestFrame::new();
    game.set_frame(Box::new(frame.clone()));
    let (send, lines) = channel();
    let mut control = Control::new(frame).with_stdin(lines);
    send.send(Ok(
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "entity.add", "params": {"name": "AgentBox", "at": [3, 3], "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}}}"#.to_string(),
    ))
    .unwrap();
    send.send(Err("the request is not valid UTF-8".to_string()))
        .unwrap();
    send.send(Ok(
        r#"{"id": 2, "method": "batch", "params": {"steps": [{"command": "view.screenshot"}]}}"#
            .to_string(),
    ))
    .unwrap();
    send.send(Ok("  ".to_string())).unwrap();
    // What the latest frame played: asked of the window right before each line that runs it.
    send.send(Ok(
        r#"{"id": 3, "method": "engine.execute", "params": {"command": "graph.state", "params": {"entity": "Scout"}}}"#
            .to_string(),
    ))
    .unwrap();
    send.send(Ok(
        r#"{"id": 4, "method": "engine.execute", "params": {"command": "graph.state", "params": {"entity": "Scout"}}}"#
            .to_string(),
    ))
    .unwrap();
    drop(send);
    let mut window = StandIn {
        frames: Cell::new(0),
        plays: Cell::new(0),
        scout,
        asks: Cell::new(0),
        streamer: std::cell::RefCell::new(None),
    };
    let mut sink = Vec::new();
    let answered = control.serve(&mut game, &mut window, &mut sink);
    // Six lines handled; the blank one gets no reply.
    assert_eq!(answered, 6, "every line is handled, the blank one too");
    assert_eq!(
        window.frames.get(),
        1,
        "the frame is taken for the one line that asks for it"
    );
    assert_eq!(
        window.plays.get(),
        2,
        "what the frame played is asked for each line that runs graph.state"
    );
    let sink = String::from_utf8(sink).unwrap();
    let replies: Vec<serde_json::Value> = sink
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 5, "{sink}");
    assert_eq!(replies[0]["ok"], true, "{}", replies[0]);
    assert_eq!(replies[1]["ok"], false, "{}", replies[1]);
    assert!(
        replies[1]["error"].as_str().unwrap().contains("UTF-8"),
        "{}",
        replies[1]
    );
    assert_eq!(replies[2]["ok"], true, "{}", replies[2]);
    let step = &replies[2]["result"]["results"][0];
    assert_eq!(step["ok"], true, "{step}");
    // The frame reaches the command through the host: the window's frame, with its own size.
    assert_eq!(step["result"]["width"], 1, "{step}");
    assert_eq!(step["result"]["view"], "third_person", "{step}");
    assert_eq!(step["result"]["mime"], "image/png", "{step}");
    // What the frame played reaches `graph.state` the same way: nothing the first time (an
    // error that names the character and where to look), then the report.
    let third = &replies[3];
    assert_eq!(third["ok"], false, "{third}");
    assert!(
        third["error"]
            .as_str()
            .unwrap()
            .contains("the window's latest frame has not posed `Scout`"),
        "{third}"
    );
    let fourth = &replies[4];
    assert_eq!(fourth["ok"], true, "{fourth}");
    let state = &fourth["result"];
    assert_eq!(state["entity"], scout.0, "{state}");
    assert_eq!(state["machine"], "locomotion", "{state}");
    assert_eq!(state["layers"][0]["id"], "idle", "{state}");
    assert_eq!(state["layers"][0]["since_s"], 0.5, "{state}");
    assert_eq!(state["parameters"]["speed_mps"], 0.0, "{state}");
    assert_eq!(state["fading"], serde_json::Value::Null, "{state}");
    // Nothing left to answer.
    assert_eq!(control.serve(&mut game, &mut window, &mut Vec::new()), 0);
    assert_eq!(window.plays.get(), 2, "no line, nothing asked");
}

/// A line that runs `view.streaming` asks the window for its streamer right before, as one
/// that runs `view.screenshot` asks for its frame, and the command answers what the window
/// said. A line is asked once: the steps of a batch all get its first `view.streaming`'s
/// answer. A parameter that is wrong is the command's error, and the window is not asked.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_line_that_streams_asks_the_window_first_and_the_command_answers_it() {
    use crate::control::{Control, LatestFrame};
    use std::sync::mpsc::channel;
    let mut game = Game::new(example_world());
    let frame = LatestFrame::new();
    game.set_frame(Box::new(frame.clone()));
    let (send, lines) = channel();
    let mut control = Control::new(frame).with_stdin(lines);
    for line in [
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"on": true, "radius_m": 1500}}}"#,
        r#"{"id": 2, "method": "batch", "params": {"steps": [{"command": "view.streaming", "params": {"eye": [820, 2, -410]}}, {"command": "view.streaming", "params": {}}]}}"#,
        r#"{"id": 3, "method": "engine.execute", "params": {"command": "view.streaming", "params": {}}}"#,
        r#"{"id": 4, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"radius_m": 5}}}"#,
        r#"{"id": 5, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"bogus": 1}}}"#,
        r#"{"id": 6, "method": "engine.execute", "params": {"command": "view.streaming", "params": {"on": false}}}"#,
    ] {
        send.send(Ok(line.to_string())).unwrap();
    }
    drop(send);
    let mut window = StandIn {
        frames: Cell::new(0),
        plays: Cell::new(0),
        scout: EntityId(1),
        asks: Cell::new(0),
        streamer: std::cell::RefCell::new(None),
    };
    let mut sink = Vec::new();
    assert_eq!(control.serve(&mut game, &mut window, &mut sink), 6);
    assert_eq!(
        window.asks.get(),
        5,
        "asked for every line whose parameters are well-formed (the one with a value out of \
         range included: the window refuses it), never for the one with an unknown key"
    );
    assert_eq!(window.frames.get(), 0, "no line takes a frame");
    let replies: Vec<Value> = String::from_utf8(sink)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 6);
    let first = &replies[0];
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["on"], true);
    assert_eq!(first["result"]["radius_m"].as_f64(), Some(1500.0));
    assert_eq!(first["result"]["eye"], Value::Null);
    assert!(first["result"]["resident"].as_array().unwrap().is_empty());
    // The batch: its first step's eye places the streamer; both steps answer the same.
    let steps = &replies[1]["result"]["results"];
    assert_eq!(steps.as_array().unwrap().len(), 2, "{steps}");
    for step in steps.as_array().unwrap() {
        assert_eq!(step["ok"], true, "{step}");
        assert_eq!(step["result"]["on"], true, "{step}");
        assert_eq!(step["result"]["radius_m"].as_f64(), Some(1500.0));
        assert_eq!(step["result"]["eye"], json!([820.0, 2.0, -410.0]), "{step}");
        // Cells of 512 m within 1500 m of the eye: more than a score, and none waiting.
        assert!(
            step["result"]["resident"].as_array().unwrap().len() > 20,
            "{step}"
        );
        assert_eq!(step["result"]["pending"], json!([]), "{step}");
    }
    let third = &replies[2];
    assert_eq!(
        third["result"]["eye"],
        json!([820.0, 2.0, -410.0]),
        "the streamer kept its place"
    );
    for (reply, field) in [(&replies[3], "`radius_m`"), (&replies[4], "`bogus`")] {
        assert_eq!(reply["ok"], false, "{reply}");
        let error = reply["error"].as_str().unwrap();
        assert!(error.starts_with("view.streaming:"), "{error}");
        assert!(error.contains(field), "{error}");
        assert!(
            !error.starts_with("view.streaming: view.streaming:"),
            "the command's name is said once: {error}"
        );
    }
    let sixth = &replies[5];
    assert_eq!(sixth["ok"], true, "{sixth}");
    assert_eq!(sixth["result"]["on"], false, "stopped");
    assert_eq!(sixth["result"]["resident"], json!([]));
}

// ---- the size of the window's surface (app.rs) ----

/// A GPU stand-in for the tests: the size its surface is configured with, and every size it
/// was given.
struct FakeGpu {
    size: (u32, u32),
    resizes: Vec<(u32, u32)>,
}

impl FakeGpu {
    fn new(size: (u32, u32)) -> FakeGpu {
        FakeGpu {
            size,
            resizes: Vec::new(),
        }
    }
}

impl crate::app::Resizable for FakeGpu {
    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        self.resizes.push((width, height));
    }
}

/// The size the GPU stand-in in `screen` draws at: nothing while there is none.
fn drawn_at(screen: &mut crate::app::Screen<FakeGpu>) -> Option<(u32, u32)> {
    screen.gpu().map(|gpu| gpu.size)
}

/// The sizes the GPU stand-in in `screen` was given so far.
fn resizes_of(screen: &mut crate::app::Screen<FakeGpu>) -> Vec<(u32, u32)> {
    let Some(gpu) = screen.gpu() else {
        return Vec::new();
    };
    gpu.resizes.clone()
}

#[test]
fn a_resize_before_the_gpu_exists_is_kept_and_given_to_it() {
    use crate::app::Screen;
    let mut screen = Screen::default();
    // The browser: the canvas is laid out (the first `Resized`) while the device is still
    // being requested, so the event finds no GPU.
    screen.resized(640, 360);
    assert_eq!(drawn_at(&mut screen), None);
    // `Gpu::new` had read 0x0 before that and configured the surface for 1x1.
    screen.set(FakeGpu::new((1, 1)));
    assert_eq!(
        drawn_at(&mut screen),
        Some((640, 360)),
        "the size kept from before is given when the GPU exists"
    );
    assert_eq!(resizes_of(&mut screen), vec![(640, 360)]);
    // The frames after it see the same size: nothing is configured again.
    screen.resized(640, 360);
    assert_eq!(resizes_of(&mut screen), vec![(640, 360)]);
}

#[test]
fn a_resize_after_the_gpu_exists_is_given_to_it_at_once_and_the_newest_wins() {
    use crate::app::Screen;
    let mut screen = Screen::default();
    screen.set(FakeGpu::new((1280, 720)));
    assert_eq!(drawn_at(&mut screen), Some((1280, 720)));
    assert_eq!(
        resizes_of(&mut screen),
        Vec::new(),
        "nothing to resize it to yet"
    );
    screen.resized(640, 360);
    assert_eq!(drawn_at(&mut screen), Some((640, 360)));
    screen.resized(800, 600);
    screen.resized(1024, 768);
    assert_eq!(
        resizes_of(&mut screen),
        vec![(640, 360), (800, 600), (1024, 768)]
    );
    // `Gpu::new` read the size after the window reported it: the surface already has it.
    let mut screen = Screen::default();
    screen.resized(640, 360);
    screen.set(FakeGpu::new((640, 360)));
    assert_eq!(resizes_of(&mut screen), Vec::new());
}

#[test]
fn a_window_without_a_size_is_no_reason_to_resize() {
    use crate::app::Screen;
    let mut screen = Screen::default();
    screen.resized(640, 360);
    // A frame's `inner_size()` before the canvas is laid out (the browser's 0x0), then a
    // window that is minimised: the last real size stands.
    screen.resized(0, 0);
    screen.set(FakeGpu::new((1, 1)));
    screen.resized(0, 600);
    screen.resized(640, 0);
    assert_eq!(drawn_at(&mut screen), Some((640, 360)));
    assert_eq!(resizes_of(&mut screen), vec![(640, 360)]);
}

// ---- clips: the launcher's numbers go with its shots to the renderer ----

/// A gun of two rounds, 75 ms apart, 2.4 s to reload: every shot the window keeps for the
/// renderer carries the launcher's numbers (`rate_s`, `reload_s`) for the fit of its clips,
/// at the tick it happened; the shot that empties the magazine brings its reload along, with
/// the same numbers. (Without a launcher on the entity the numbers are `None`, and the clip
/// plays as authored: `crates/gamecraft-render/tests/clips.rs`.)
#[test]
fn the_launchers_numbers_go_with_its_shots_to_the_renderer() {
    use gamecraft_render::{Cycle, Shot};
    let mut world = World::new("Cycle", 1);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Gun".to_owned(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 900.0,
                ballistic_coefficient: 100_000.0,
                dispersion_mrad: 0.0,
                rate_s: 0.075,
                magazine: 2,
                reload_s: 2.4,
                max_flight_s: 3.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    game.set_audio(Audio::silent(Bank::own()));
    assert!(game.take_shots().is_empty(), "nothing before a shot");
    let fire = |game: &mut Game| {
        game.session_mut()
            .run(
                "sim.fire",
                &json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0}),
            )
            .unwrap();
    };
    fire(&mut game);
    let mut shots = Vec::new();
    for _ in 0..5 {
        game.frame(DT);
        shots.extend(game.take_shots());
    }
    fire(&mut game);
    for _ in 0..2 {
        game.frame(DT);
        shots.extend(game.take_shots());
    }
    // (when, what): the first shot at the start, the second 5 ticks on. The reload it starts
    // is not a shot any more: the weapon's reload follows the simulation's phase from tick to
    // tick (`design/held-weapon.md`, *A visible reload*; `Game::reloads`).
    let cycle = Cycle {
        rate_s: 0.075,
        reload_s: 2.4,
    };
    let kept: Vec<(f64, Shot)> = shots.iter().map(|s| (s.at_s, s.kind)).collect();
    assert_eq!(
        kept,
        vec![(0.0, Shot::Fire), (5.0 * DT, Shot::Fire)],
        "{kept:?}"
    );
    assert!(
        shots.iter().all(|s| s.cycle == Some(cycle)),
        "{:?}",
        shots.iter().map(|s| s.cycle).collect::<Vec<_>>()
    );
    assert_eq!(Shot::Fire.fit(Some(cycle)), Some(0.075));
    assert_eq!(Shot::Reload.fit(Some(cycle)), Some(2.4));
}

/// A change of fire mode goes to the renderer as the lever's clip with its mode: the window
/// turns the step's `selector` shot, with `mode`, into `Shot::Selector`, at the tick it
/// happened; it is as authored (the simulation takes no time over it), whatever the
/// launcher's numbers.
#[test]
fn a_selector_change_goes_to_the_renderer_with_its_mode() {
    use gamecraft_render::Shot;
    use gamecraft_world::{Parts, SelectorPart};
    let mut world = World::new("Lever", 1);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Gun".to_owned(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(Launcher {
                    muzzle_velocity_mps: 900.0,
                    ballistic_coefficient: 100_000.0,
                    dispersion_mrad: 0.0,
                    rate_s: 0.075,
                    magazine: 2,
                    reload_s: 2.4,
                    max_flight_s: 3.0,
                    fire_modes: Some(vec![FireMode::Safe, FireMode::Semi, FireMode::Auto]),
                    parts: Some(Box::new(Parts {
                        selector: Some(SelectorPart {
                            node: "selector".to_owned(),
                            at_start: "safe".to_owned(),
                            states: BTreeMap::from([
                                ("safe".to_owned(), None),
                                ("semi".to_owned(), Some("selector_semi".to_owned())),
                            ]),
                        }),
                        ..Parts::default()
                    })),
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    game.set_audio(Audio::silent(Bank::own()));
    game.frame(DT);
    assert!(game.take_shots().is_empty(), "nothing before a change");
    game.session_mut()
        .run("sim.input", &json!({"entity": "Gun", "fire_mode": true}))
        .unwrap();
    game.frame(DT);
    let shots = game.take_shots();
    let kept: Vec<(f64, Shot)> = shots.iter().map(|s| (s.at_s, s.kind)).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].1, Shot::Selector(FireMode::Semi), "{kept:?}");
    let state = game
        .session_mut()
        .run("sim.state", &json!({"hash": false}))
        .unwrap();
    assert_eq!(
        kept[0].0,
        state["tick"].as_u64().unwrap() as f64 * DT,
        "told at the tick it happened"
    );
    assert_eq!(state["characters"][0]["fire_mode"], "semi", "{state}");
    assert_eq!(
        state["characters"][0]["parts"]["selector"], "semi",
        "{state}"
    );
    assert!(
        shots[0]
            .cycle
            .is_some_and(|c| c.rate_s == 0.075 && c.reload_s == 2.4),
        "the launcher's numbers go along"
    );
    assert_eq!(shots[0].kind.fit(shots[0].cycle), None, "and fit nothing");
    // Told once: the next ticks say nothing more.
    game.frame(DT);
    assert!(game.take_shots().is_empty());
}

// ---- sound: the window plays what its listener hears ----

/// The world of `examples/sound-range`: a gun post at the origin whose round flies 900 m/s,
/// a character 5 m beside its line of fire 600 m downrange (the player), with sound settings.
fn sound_range(with_listener: bool) -> (Game, String) {
    let mut world = World::new("Sound range", 11);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.sound = Some(Sound::default());
    world
        .add_entity(EntityDraft {
            name: "Gun".to_owned(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 900.0,
                ballistic_coefficient: 100_000.0,
                dispersion_mrad: 0.0,
                diameter_mm: Some(5.56),
                rate_s: 3.0,
                magazine: 1000,
                max_flight_s: 3.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    if with_listener {
        world
            .add_entity(EntityDraft {
                name: "Listener".to_owned(),
                position: [5.0, 0.0, -600.0],
                components: vec![
                    Component::Character(Character::default()),
                    Component::Tags(Tags {
                        tags: vec!["player".to_owned()],
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let game = Game::new(world);
    (game, "Gun".to_owned())
}

/// The names of what the window's null output was asked to play.
fn played(game: &Game) -> Vec<String> {
    game.audio()
        .played()
        .iter()
        .map(|p| p.sample.clone())
        .collect()
}

#[test]
fn the_window_plays_the_crack_of_a_round_and_then_its_blast() {
    let (mut game, gun) = sound_range(true);
    game.set_audio(Audio::silent(Bank::own()));
    assert_eq!(game.audio().backend_name(), "null");
    // Raised for the drop over 600 m and the bore-to-eye height, as the example's README says.
    game.session_mut()
        .run(
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 0, "pitch_deg": 0.2223}),
        )
        .unwrap();
    for _ in 0..130 {
        game.frame(DT);
    }
    let names = played(&game);
    assert!(names.len() >= 3, "{names:?}");
    assert_eq!(names[0], "synth:crack", "the round passes first");
    assert_eq!(
        names[1], "synth:flyby",
        "its going by, a breath after the crack"
    );
    assert_eq!(names[2], "synth:blast", "then its report");
    let cues = game.audio().played();
    assert!(
        cues[0].when_s < cues[1].when_s && cues[1].when_s < cues[2].when_s,
        "{cues:?}"
    );
    assert!(
        cues[0].pan < -0.8 && cues[2].pan.abs() < 0.1,
        "the crack from the left and above, the blast from behind: {cues:?}"
    );
    assert!(
        cues[1].pan < -0.99 && cues[1].gain < cues[0].gain,
        "the flyby hard to the left, where the round is nearest, and softer than the crack: {cues:?}"
    );
    assert!(cues.iter().all(|c| c.gain > 0.0 && c.gain <= 1.0));
    // Nobody is the host's ear while a character is followed: the ear is away.
    assert_eq!(game.session().live().unwrap().ear(), None);
}

#[test]
fn the_hosts_ear_hears_for_the_camera_while_nobody_is_followed() {
    let (mut game, gun) = sound_range(false);
    game.set_audio(Audio::silent(Bank::own()));
    game.frame(DT);
    assert!(
        game.session().live().unwrap().ear().is_some(),
        "the framing camera listens"
    );
    game.session_mut()
        .run(
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 0, "pitch_deg": 80}),
        )
        .unwrap();
    // The framing camera is 3 km from the gun: the blast takes 8.8 s to reach it.
    for _ in 0..600 {
        game.frame(DT);
    }
    let names = played(&game);
    assert!(
        names.iter().any(|n| n == "synth:blast"),
        "the camera's ear heard the shot: {names:?}"
    );
}

/// A pack of sound events for the window's tests: a shot with three bodies, a mechanism, a
/// first-person layer, and reflections and a tail per environment; every file a tone.
const LAYERED_PACK: &str = r#"{"id": "range", "worlds": ["range"], "sounds": {"events": {
  "rifle.shot": {"loudness_db": 164.0, "layers": [
    {"name": "body_close", "files": ["assets/s/close.wav"], "distance_m": [0, 0, 15, 80]},
    {"name": "body_mid", "files": ["assets/s/mid.wav"], "distance_m": [15, 80, 100, 500]},
    {"name": "body_far", "files": ["assets/s/far.wav"], "distance_m": [100, 500, 3000, 3300]},
    {"name": "mech", "files": ["assets/s/mech.wav"], "balance_db": -9, "distance_m": [0, 0, 10, 20]},
    {"name": "fp", "files": ["assets/s/fp.wav"], "balance_db": -50, "first_person": "only"},
    {"name": "er_street", "files": ["assets/s/er_street.wav"], "environment": ["street"]},
    {"name": "er_open", "files": ["assets/s/er_open.wav"], "environment": ["open"]},
    {"name": "tail_street", "files": ["assets/s/tail_street.wav"], "environment": ["street"]},
    {"name": "tail_open", "files": ["assets/s/tail_open.wav"], "environment": ["open"]}
  ]}
}}}"#;

/// A world on open ground with one street: the player carries a launcher naming the pack's
/// event, an enemy's gun stands at `gun_at` inside a small street zone (6 m a side, 8 m high),
/// and the world's `audio_environment` says open ground elsewhere with an HDR window of 60 dB
/// and a release of half a second.
fn layered_street(gun_at: [f64; 3]) -> (Game, String) {
    let mut world = World::new("Layers", 11);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.sound = Some(Sound::default());
    world.audio_environment = Some(AudioEnvironment {
        environment: "open".to_owned(),
        hdr_window_db: 60.0,
        hdr_release_s: 0.5,
    });
    let launcher = Launcher {
        muzzle_velocity_mps: 900.0,
        ballistic_coefficient: 100_000.0,
        dispersion_mrad: 0.0,
        rate_s: 3.0,
        magazine: 1000,
        max_flight_s: 3.0,
        sound_event: Some("rifle.shot".to_owned()),
        ..Launcher::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Shooter".to_owned(),
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(launcher.clone()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let gun = world
        .add_entity(EntityDraft {
            name: "Gun".to_owned(),
            position: gun_at,
            components: vec![Component::Launcher(launcher)],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Street".to_owned(),
            position: gun_at,
            components: vec![Component::AudioZone(AudioZone {
                size: [6.0, 6.0],
                height_m: 8.0,
                environment: "street".to_owned(),
                ..AudioZone::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    let sounds = gamecraft_project::Manifest::parse(LAYERED_PACK, "pack.json")
        .unwrap()
        .sounds;
    game.set_audio(Audio::silent(crate::audio::bank_of(&sounds, |_path| {
        Ok(crate::audio::sample::test_wav(
            8000,
            &[(0.5, 0.5), (0.25, 0.25)],
        ))
    })));
    (game, gun.to_string())
}

#[test]
fn the_worlds_zones_and_mix_settings_reach_the_sound() {
    let (mut game, gun) = layered_street([0.0, 0.0, -300.0]);
    assert_eq!(gun, "2", "after the player");
    assert_eq!(game.audio_mut().hdr_mut().window(), (60.0, 0.5));
    assert!(game.audio().layered());
    // The street zone holds the gun and its ceiling; the player at the origin is on open
    // ground.
    let zones = crate::audio::Zones::build(game.session().current_world());
    assert_eq!(zones.len(), 1);
    assert_eq!(zones.environment_at([2.9, 7.9, -302.9]), "street");
    assert_eq!(zones.environment_at([2.9, 8.1, -302.9]), "open", "above it");
    assert_eq!(zones.environment_at([0.0, 0.0, 0.0]), "open");
    // A world without the entry: the defaults, and no zone: open.
    let bare = example_world();
    let zones = crate::audio::Zones::build(&bare);
    assert!(zones.is_empty());
    assert_eq!(zones.environment_at([0.0; 3]), "open");
}

/// The zones the window keeps are those a build from the world shown gives, whatever changed
/// in it: a zone moved, resized, added, taken away, the environment outside them, and what
/// is no zone. And while nothing that is a zone changes, the world is not walked for them.
#[test]
fn the_kept_zones_are_the_worlds_after_every_change_and_cost_no_walk_without_one() {
    let (mut game, _gun) = layered_street([0.0, 0.0, -300.0]);
    // Looked at again at the latest every thirtieth frame: 31 frames after each change.
    let settle = |game: &mut Game, what: &str| {
        for _ in 0..31 {
            game.frame(DT);
            game.zones();
        }
        let fresh = crate::audio::Zones::build(game.session().current_world());
        assert_eq!(*game.zones(), fresh, "after {what}");
    };
    let run = |game: &mut Game, command: &str, params: Value| {
        game.session_mut().run(command, &params).unwrap();
    };
    settle(&mut game, "the start");
    assert_eq!(game.zones().len(), 1);
    // Nothing that is a zone changes: the ticks alone, a variable set, the player moved by a
    // command. The zones stand, and the world is not walked for them.
    let unbuilt = |game: &mut Game, what: &str| {
        let before = gamecraft_world::entity_walk_places();
        for _ in 0..62 {
            game.frame(DT);
            game.zones();
        }
        let walked: Vec<_> = gamecraft_world::entity_walk_places_since(&before)
            .into_iter()
            .filter(|(place, _)| place.contains("zones.rs"))
            .collect();
        assert!(
            walked.is_empty(),
            "the zones were built again after {what}: {walked:?}"
        );
        let fresh = crate::audio::Zones::build(game.session().current_world());
        assert_eq!(*game.zones(), fresh, "after {what}");
    };
    unbuilt(&mut game, "the ticks alone");
    run(&mut game, "var.set", json!({"name": "lit", "value": 2}));
    unbuilt(&mut game, "a variable");
    run(
        &mut game,
        "entity.set",
        json!({"id": 1, "position": [3.0, 0.0, 0.0]}),
    );
    unbuilt(&mut game, "the player moved by a command");
    // A zone moves, changes, comes, goes; the environment outside them changes.
    run(
        &mut game,
        "entity.set",
        json!({"id": 3, "position": [40.0, 0.0, -300.0]}),
    );
    settle(&mut game, "a zone moved");
    assert_eq!(game.zones().environment_at([40.0, 1.0, -300.0]), "street");
    assert_eq!(game.zones().environment_at([0.0, 1.0, -300.0]), "open");
    run(
        &mut game,
        "entity.set_component",
        json!({"id": 3, "component": {"type": "audio_zone", "size": [20.0, 20.0],
            "height_m": 8.0, "environment": "yard"}}),
    );
    settle(&mut game, "a zone changed");
    assert_eq!(game.zones().environment_at([48.0, 1.0, -300.0]), "yard");
    run(
        &mut game,
        "entity.add",
        json!({"name": "Hall", "position": [100.0, 0.0, 0.0], "components": [
            {"type": "audio_zone", "size": [6.0, 6.0], "height_m": 8.0, "environment": "hall"}]}),
    );
    settle(&mut game, "a zone added");
    assert_eq!(game.zones().len(), 2);
    run(
        &mut game,
        "entity.set_component",
        json!({"id": 2, "component": {"type": "audio_zone", "size": [4.0, 4.0],
            "height_m": 3.0, "environment": "nest"}}),
    );
    settle(&mut game, "an entity became a zone");
    assert_eq!(game.zones().len(), 3);
    run(
        &mut game,
        "entity.remove_component",
        json!({"id": 2, "type": "audio_zone"}),
    );
    settle(&mut game, "an entity stopped being a zone");
    run(&mut game, "entity.remove", json!({"id": 3}));
    settle(&mut game, "a zone removed");
    assert_eq!(game.zones().len(), 1);
}

/// A game begun again hears and shows nothing of the game before: the zones it kept, and the
/// list of the entities with a standing effect, are those of the world the start gives.
#[test]
fn a_game_begun_again_keeps_no_zone_and_no_effect_of_the_one_before() {
    let (mut game, _gun) = layered_street([0.0, 0.0, -300.0]);
    let frames = |game: &mut Game| {
        for _ in 0..31 {
            game.frame(DT);
            game.zones();
        }
    };
    let standing = |game: &Game| game.session().effects().runs().len();
    // Begun again once at first, so that the two games compared begin alike.
    game.restart();
    frames(&mut game);
    let (hash, zones) = (state_hash(&game), game.zones().clone());
    assert_eq!((zones.len(), standing(&game)), (1, 0));
    for (command, params) in [
        ("entity.remove", json!({"id": 3})),
        (
            "entity.add",
            json!({"name": "Hall", "position": [100.0, 0.0, 0.0], "components": [
                {"type": "audio_zone", "size": [6.0, 6.0], "height_m": 8.0,
                 "environment": "hall"},
                {"type": "effect", "preset": "smoke"}]}),
        ),
    ] {
        game.session_mut().run(command, &params).unwrap();
    }
    frames(&mut game);
    assert_eq!((game.zones().len(), standing(&game)), (1, 1));
    assert_eq!(game.zones().environment_at([100.0, 1.0, 0.0]), "hall");
    game.restart();
    frames(&mut game);
    assert_eq!(*game.zones(), zones, "the zones of the world as it starts");
    assert_eq!(standing(&game), 0, "no smoke of the game before");
    assert_eq!(state_hash(&game), hash, "the same game");
}

/// The hash of what plays.
fn state_hash(game: &Game) -> String {
    game.session().live().unwrap().state_hash().to_string()
}

#[test]
fn the_player_hears_its_own_shot_with_the_first_person_layer() {
    let (mut game, _gun) = layered_street([0.0, 0.0, -300.0]);
    game.frame(DT);
    assert!(played(&game).is_empty());
    game.control(
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Shooter", "fire": true}}}"#,
    )
    .unwrap();
    let frames = game.frame(DT);
    assert!(frames >= 1);
    game.frame(DT);
    let names: Vec<String> = played(&game)
        .iter()
        .map(|n| n.rsplit('/').next().unwrap_or("").to_owned())
        .collect();
    assert!(
        names.contains(&"fp.wav".to_owned()),
        "the shooter's own layer: {names:?}"
    );
    assert!(names.contains(&"close.wav".to_owned()), "{names:?}");
    assert!(names.contains(&"mech.wav".to_owned()), "{names:?}");
    // The player stands on open ground: the open ground's reflections.
    assert!(names.contains(&"er_open.wav".to_owned()), "{names:?}");
    assert!(
        names
            .iter()
            .all(|n| n != "mid.wav" && n != "far.wav" && !n.contains("street")),
        "{names:?}"
    );
    assert!(
        game.audio().played().iter().all(|c| c.pan == 0.0),
        "its own shot: centred"
    );
    // Stop firing; nothing else is heard (the launcher's round hits nothing near).
    game.control(
        r#"{"id": 2, "method": "engine.execute", "params": {"command": "sim.input", "params": {"entity": "Shooter", "fire": false}}}"#,
    )
    .unwrap();
    let before = played(&game).len();
    for _ in 0..30 {
        game.frame(DT);
    }
    assert_eq!(played(&game).len(), before, "one shot was heard");
}

#[test]
fn a_distant_shot_brings_the_zone_it_was_fired_in_and_a_near_one_the_listeners() {
    // The gun 300 m away, in the street: beyond 150 m the source's zone picks the
    // reflections and the tail, for a listener on open ground.
    let (mut game, gun) = layered_street([0.0, 0.0, -300.0]);
    game.frame(DT);
    game.session_mut()
        .run(
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 0, "pitch_deg": 80}),
        )
        .unwrap();
    for _ in 0..60 {
        game.frame(DT);
    }
    let names: Vec<String> = played(&game)
        .iter()
        .map(|n| n.rsplit('/').next().unwrap_or("").to_owned())
        .collect();
    assert!(names.contains(&"mid.wav".to_owned()), "{names:?}");
    assert!(
        names.contains(&"er_street.wav".to_owned())
            && names.contains(&"tail_street.wav".to_owned()),
        "the street the shot was fired in: {names:?}"
    );
    assert!(
        names.iter().all(|n| !n.contains("open") && n != "mech.wav"),
        "{names:?}"
    );
    // The same gun 10 m from the player, still in its street: within 150 m the listener's
    // zone says, and the player is on open ground.
    let (mut game, gun) = layered_street([5.0, 0.0, -10.0]);
    game.frame(DT);
    game.session_mut()
        .run(
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 0, "pitch_deg": 80}),
        )
        .unwrap();
    for _ in 0..10 {
        game.frame(DT);
    }
    let names: Vec<String> = played(&game)
        .iter()
        .map(|n| n.rsplit('/').next().unwrap_or("").to_owned())
        .collect();
    assert!(
        names.contains(&"close.wav".to_owned()) && names.contains(&"mech.wav".to_owned()),
        "{names:?}"
    );
    assert!(
        names.contains(&"er_open.wav".to_owned()) && names.contains(&"tail_open.wav".to_owned()),
        "{names:?}"
    );
    assert!(
        names.iter().all(|n| !n.contains("street") && n != "fp.wav"),
        "{names:?}"
    );
}

#[test]
fn ctrl_m_mutes_and_the_start_can_begin_muted_at_a_volume() {
    let (mut game, _gun) = sound_range(true);
    game.set_audio(Audio::silent(Bank::own()));
    game.frame(DT);
    assert!(!game.audio().muted());
    game.input(Input::ControlLeft, true);
    assert_eq!(
        game.key(Key::Mute, true),
        None,
        "a window action of the game itself"
    );
    assert!(game.audio().muted());
    game.key(Key::Mute, false);
    assert!(game.take_notices().iter().any(|n| n == "Muted"));
    game.key(Key::Mute, true);
    assert!(!game.audio().muted());
    game.key(Key::Mute, false);
    game.input(Input::ControlLeft, false);
    let start = Start {
        volume: Some(0.25),
        muted: true,
        menu: false,
        ..Start::default()
    };
    let game = Game::open(example_world(), &start).unwrap();
    assert!(game.audio().muted());
    assert_eq!(game.audio().volume(), 0.25);
}

// ---- the map screen (`game/map.rs`) ----

/// A project folder with a sheet in its pack (a copy of the demo pack): the sheet's image is
/// 200 x 150 over a world 1000 m wide and 750 m deep, north up. The game keeps the notes in
/// the folder too. `controls`, when given, is the pack's `controls.json`.
fn game_with_a_map(tag: &str, controls: Option<&str>) -> (std::path::PathBuf, Game) {
    let tmp =
        std::env::temp_dir().join(format!("gamecraft-window-map-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    copy_dir(&demo, &tmp);
    // The sheet: paper, 200 x 150.
    let (w, h) = (200u32, 150u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    let (chunks, _) = px.as_chunks_mut::<4>();
    for (i, chunk) in chunks.iter_mut().enumerate() {
        let x = i % w as usize;
        chunk.copy_from_slice(
            &(if x < 2 {
                [120, 100, 80, 255]
            } else {
                [222, 210, 178, 255]
            }),
        );
    }
    std::fs::create_dir_all(tmp.join("assets/maps")).unwrap();
    std::fs::write(
        tmp.join("assets/maps/sheet.png"),
        gamecraft_render::encode_png(&px, w, h).unwrap(),
    )
    .unwrap();
    std::fs::write(
        tmp.join("assets/maps/sheet.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "x"}"#,
    )
    .unwrap();
    let mut pack: Value =
        serde_json::from_str(&std::fs::read_to_string(tmp.join("pack.json")).unwrap()).unwrap();
    pack["maps"] = json!([{
        "name": "paper",
        "image": "maps/sheet.png",
        "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
        "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
    }]);
    std::fs::write(
        tmp.join("pack.json"),
        serde_json::to_string_pretty(&pack).unwrap(),
    )
    .unwrap();
    if let Some(controls) = controls {
        std::fs::write(tmp.join("controls.json"), controls).unwrap();
    }
    let mut game = Game::from_project(&tmp, &play()).unwrap();
    game.set_map_notes_dir(Some(tmp.join("notes")));
    (tmp, game)
}

/// The pictures of the menus' styles are among the files the view gets before a menu is
/// drawn: the first menu shown has them.
#[test]
fn the_view_gets_the_images_of_the_menus_styles_before_a_menu_is_open() {
    let (tmp, game) = game_with_a_map("menu-images", None);
    drop(game);
    std::fs::create_dir_all(tmp.join("menus")).unwrap();
    std::fs::create_dir_all(tmp.join("assets/ui")).unwrap();
    for image in ["back", "panel"] {
        for ending in ["png", "png.license.json"] {
            std::fs::copy(
                tmp.join(format!("assets/maps/sheet.{ending}")),
                tmp.join(format!("assets/ui/{image}.{ending}")),
            )
            .unwrap();
        }
    }
    std::fs::write(
        tmp.join("menus/default.json"),
        json!({"gamecraft_menu_style": 1, "id": "default",
               "backdrop_image": "ui/back.png", "panel_image": "ui/panel.png"})
        .to_string(),
    )
    .unwrap();
    let mut game = Game::from_project(&tmp, &play()).unwrap();
    assert!(!game.menu_open());
    let paths: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    for image in ["ui/back.png", "ui/panel.png"] {
        assert!(paths.contains(&image.to_string()), "{image}: {paths:?}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

fn sheet_pixels(image: &str) -> Option<(u32, u32)> {
    (image == "maps/sheet.png").then_some((200, 150))
}

#[test]
fn the_map_opens_on_the_pack_s_sheet_and_the_keys_do_their_work() {
    let (tmp, mut game) = game_with_a_map("open", None);
    assert!(!game.map_open());
    assert!(!game.pointer_is_free());
    assert!(game.map_frame(480, 360, &mut sheet_pixels).is_none());
    // The sheet's file goes to the view with the pack's models.
    let paths: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    assert!(paths.contains(&"maps/sheet.png".to_string()), "{paths:?}");
    // M opens it: the pointer is the map's, the frame shows the sheet whole.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    assert!(game.pointer_is_free());
    assert!(
        game.take_notices()
            .iter()
            .any(|n| n.starts_with("Map open: the sheet `paper`"))
    );
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(frame.sheet.name, "paper");
    assert_eq!(frame.notes.strokes.len(), 0);
    assert!(frame.compass.is_none(), "nothing carried declares one");
    assert!(frame.font.is_none());
    assert!(game.map_notes().is_some());
    // The frame's layout: the whole sheet fits a 480 x 360 picture.
    let (quads, problems) = {
        let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
        gamecraft_render::map_quads(&frame, [480.0, 360.0], &mut sheet_pixels)
    };
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        quads.len(),
        2 + 10,
        "the table, the sheet and its ten grid lines"
    );
    // Tab cycles the tools, Delete has nothing to erase, and the map stays open.
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Ruler);
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Pencil);
    game.key(Key::MapErase, true);
    game.key(Key::MapErase, false);
    assert!(
        game.take_notices()
            .iter()
            .any(|n| n == "Nothing drawn to erase")
    );
    // The wheel is the sheet's zoom: the pace does not step.
    let before = game.controls().record().pace_adjust;
    game.wheel(true);
    assert_eq!(game.controls().record().pace_adjust, before);
    assert!(
        !game
            .map_frame(480, 360, &mut sheet_pixels)
            .unwrap()
            .view
            .whole()
    );
    // M closes it: the pointer is the window's again.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(!game.map_open());
    assert!(!game.pointer_is_free());
    assert!(game.take_notices().iter().any(|n| n == "Map closed"));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn vector_map_opens_and_zooms_without_a_raster_asset() {
    let (tmp, _) = game_with_a_map("vector", None);
    let path = tmp.join("pack.json");
    let mut pack: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    pack["maps"] = json!([{
        "name": "survey",
        "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6},
        "body": [[20, 20], [980, 730]],
        "max_zoom_px_per_m": 1.5,
        "vector": {
            "extent_m": [[0, 0], [1000, 750]],
            "features": [{"kind": "line", "points": [[100, 100], [900, 600]],
                          "color": [0, 0, 0, 1], "width_px": 1}]
        }
    }]);
    std::fs::write(&path, pack.to_string()).unwrap();

    let mut game = Game::from_project(&tmp, &play()).unwrap();
    game.set_map_notes_dir(Some(tmp.join("notes")));
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    let mut no_images = |_: &str| None;
    let fit = game.map_frame(480, 360, &mut no_images).unwrap();
    assert!(fit.view.whole());
    let (quads, problems) = gamecraft_render::map_quads(&fit, [480.0, 360.0], &mut no_images);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(quads.len() > 3, "the table, paper, vector line and grid");

    for _ in 0..15 {
        game.wheel(true);
    }
    let zoomed = game.map_frame(480, 360, &mut no_images).unwrap();
    assert_eq!(zoomed.view.zoom, 1.5);
    let [x, z] = zoomed.view.centre_m;
    assert!((x - 500.0).abs() < 1e-9 && (z - 375.0).abs() < 1e-9);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn lines_and_markers_are_drawn_with_the_mouse_and_kept_per_sheet() {
    let (tmp, mut game) = game_with_a_map("draw", None);
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    // At fit the sheet is centred. Zoom about its centre to make room to pan.
    game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    game.cursor(240.0, 180.0, 480.0, 360.0);
    game.wheel(true);
    // No tool: a drag of the left button moves the paper by (12, 6) screen pixels.
    game.cursor(100.0, 100.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    assert!(
        game.pointer_confined(),
        "the cursor stays in the window while it drags"
    );
    game.cursor(112.0, 106.0, 480.0, 360.0);
    game.input(Input::MouseLeft, false);
    assert!(!game.pointer_confined());
    // The pencil: a drag draws a line, kept in the notes and in their file.
    for _ in 0..3 {
        game.key(Key::MapTool, true);
        game.key(Key::MapTool, false);
    }
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Pencil);
    game.cursor(100.0, 100.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.cursor(150.0, 120.0, 480.0, 360.0);
    game.cursor(200.0, 110.0, 480.0, 360.0);
    let drawing = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(drawing.stroke_in_hand.as_ref().map(Vec::len), Some(3));
    assert_eq!(drawing.notes.strokes.len(), 0, "not kept until the release");
    game.input(Input::MouseLeft, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(frame.notes.strokes.len(), 1);
    assert_eq!(frame.notes.strokes[0].points.len(), 3);
    assert!(frame.stroke_in_hand.is_none());
    let files: Vec<_> = std::fs::read_dir(tmp.join("notes/maps")).unwrap().collect();
    assert_eq!(files.len(), 1, "a file per sheet");
    let kept = std::fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap();
    assert!(
        kept.contains("\"strokes\"") && kept.contains("gamecraft_map_notes"),
        "{kept}"
    );
    // The marker: a press puts it, the keys typed are its text, Enter keeps it; while it is
    // typed the map's key does not close the map.
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Marker);
    game.cursor(300.0, 200.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    assert!(game.map_typing());
    game.text("bri");
    game.text("dge");
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open(), "the typing has the keys");
    game.input(Input::Backspace, true);
    game.input(Input::Backspace, false);
    game.text("s");
    game.input(Input::Enter, true);
    game.input(Input::Enter, false);
    assert!(!game.map_typing());
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(frame.notes.markers.len(), 1);
    assert_eq!(frame.notes.markers[0].text, "bridgs");
    // The sheet centre (500, 375) moved to (252, 186). At 2.88 screen pixels per
    // image pixel and 0.2 image pixels per metre, the click is 48 px east and 14 px south.
    let pixels_per_metre = 2.88 * 0.2;
    let [x, z] = frame.notes.markers[0].at;
    assert!((x - (500.0 + 48.0 / pixels_per_metre)).abs() < 1e-9);
    assert!((z - (375.0 + 14.0 / pixels_per_metre)).abs() < 1e-9);
    // Delete erases the marker, then the line.
    game.key(Key::MapErase, true);
    game.key(Key::MapErase, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(
        (frame.notes.markers.len(), frame.notes.strokes.len()),
        (0, 1)
    );
    game.key(Key::MapErase, true);
    game.key(Key::MapErase, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(
        (frame.notes.markers.len(), frame.notes.strokes.len()),
        (0, 0)
    );
    // A line drawn, then the map closed and opened again: the notes come back from the file
    // (from the marker, round the cycle to the pencil).
    for _ in 0..4 {
        game.key(Key::MapTool, true);
        game.key(Key::MapTool, false);
    }
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Pencil);
    game.cursor(100.0, 100.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.cursor(120.0, 100.0, 480.0, 360.0);
    game.input(Input::MouseLeft, false);
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.map_open(), "Esc closes the map");
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(frame.notes.strokes.len(), 1, "kept across the close");
    // Esc with the ruler out puts it away first, and closes at the second press.
    assert_eq!(game.map_tool(), gamecraft_render::Tool::None);
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    game.cursor(200.0, 200.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.cursor(260.0, 200.0, 480.0, 360.0);
    game.input(Input::MouseLeft, false);
    assert!(
        game.map_frame(480, 360, &mut sheet_pixels)
            .unwrap()
            .ruler_m
            .is_some()
    );
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(game.map_open());
    assert!(
        game.map_frame(480, 360, &mut sheet_pixels)
            .unwrap()
            .ruler_m
            .is_none()
    );
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.map_open());
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A compass taken in the hand from a weapon slot lies on the map and writes its readouts
/// (request 230): the map's compass and font are what the player carries, through the item's
/// own `held_view` as through a mount's, and its images are the pack's as an attachment's are.
#[test]
fn the_compass_of_an_item_in_the_hand_lies_on_the_map() {
    let (tmp, game) = game_with_a_map("compass", None);
    drop(game);
    for name in ["compass_card", "digits"] {
        for ending in ["png", "png.license.json"] {
            let from = tmp.join(format!("assets/maps/sheet.{ending}"));
            let to = tmp.join(format!("assets/ui/{name}.{ending}"));
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(&from, &to).unwrap();
        }
    }
    let mut game = Game::from_project(&tmp, &play()).unwrap();
    game.set_map_notes_dir(Some(tmp.join("notes")));
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert!(
        frame.compass.is_none() && frame.font.is_none(),
        "nobody carries one"
    );
    let surveyor = game.player().unwrap().0;
    // The player, given a model and a weapon slot, and a compass in it whose item declares
    // the view.
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "compass", "name": "Compass", "components": [
            {"type": "item", "mass_kg": 0.2, "volume_l": 0.2, "tags": ["optic"], "held_view": {
                "zoom": 1,
                "needle": {"image": "ui/compass_card.png", "centre": [0.5, 0.5], "radius": 0.4,
                           "turns_with": "heading"},
                "readouts": [{"value": "heading_deg", "at": [0.5, 0.82], "format": "000"}],
                "font": {"image": "ui/digits.png", "chars": "0123456789", "height": 0.04}}},
            {"type": "model", "asset": "models/crate.glb"}]}),
    );
    for component in [
        json!({"type": "model", "asset": "models/crate.glb"}),
        json!({"type": "container", "held": "hands",
            "slots": [{"name": "hands", "weapon_key": 1, "max_count": 1}]}),
    ] {
        execute(
            &mut game,
            "entity.set_component",
            json!({"id": surveyor, "component": component}),
        );
    }
    execute(
        &mut game,
        "inventory.spawn",
        json!({"prefab": "compass", "into": {"container": surveyor, "slot": "hands"}}),
    );
    game.frame(DT);
    assert_eq!(game.player(), Some(EntityId(surveyor)));
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    let compass = frame
        .compass
        .as_ref()
        .expect("the compass of what the player carries");
    assert_eq!(compass.view.zoom, Some(1.0));
    assert!(compass.card_deg.is_finite());
    assert!(frame.font.is_some(), "the readouts in its font");
    // Its images go to the view with the pack's models, as an attachment's do.
    let paths: Vec<String> = game.take_assets().into_iter().map(|(p, _)| p).collect();
    for image in ["ui/compass_card.png", "ui/digits.png"] {
        assert!(paths.contains(&image.to_string()), "{image}: {paths:?}");
    }
    // Raised in the first person: the view of the item in the hand.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    if game.view() != ViewMode::FirstPerson {
        game.key(Key::ToggleView, true);
        game.key(Key::ToggleView, false);
    }
    assert_eq!(game.view(), ViewMode::FirstPerson);
    game.key(Key::RaiseHeld, true);
    for _ in 0..60 {
        game.frame(DT);
    }
    assert_eq!(game.held_view_raised(), 1.0);
    let raised = game.held_view_frame(480, 360).unwrap();
    assert!(raised.view.needle.is_some());
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The marker tool in the hand, the map open and zoomed about its middle: a press puts a marker
/// where the cursor is.
fn typing_a_marker(game: &mut Game) {
    for _ in 0..5 {
        if game.map_tool() == gamecraft_render::Tool::Marker {
            break;
        }
        game.key(Key::MapTool, true);
        game.key(Key::MapTool, false);
    }
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Marker);
    game.cursor(300.0, 200.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    assert!(game.map_typing());
}

/// The text of the one file of the notes folder.
fn notes_text(tmp: &std::path::Path) -> String {
    let files: Vec<_> = std::fs::read_dir(tmp.join("notes/maps")).unwrap().collect();
    assert_eq!(files.len(), 1, "a file per sheet");
    std::fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap()
}

/// Enter ends a marker's typing (request 231). A platform hands Enter over as text too (X11
/// and Windows give `\r` with the key), and the window takes the text first: that character is
/// not text, as for a menu's field, so the marker is put as typed and the notes are kept.
/// Before, the Enter went into the text and the file was refused whole at the close: the
/// marker and every line drawn after it were gone at the next start.
#[test]
fn enter_handed_over_as_text_ends_a_marker_and_the_notes_are_kept() {
    let (tmp, mut game) = game_with_a_map("enter", None);
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    game.cursor(240.0, 180.0, 480.0, 360.0);
    game.wheel(true);
    typing_a_marker(&mut game);
    game.text("wadi");
    // What the window does with the Enter key: its text, then the key itself.
    let enter = PhysicalKey::Code(KeyCode::Enter);
    let _ = crate::keys::key_event(&mut game, &enter, true, false, Some("\r"));
    let _ = crate::keys::key_event(&mut game, &enter, false, false, None);
    assert!(!game.map_typing(), "Enter put the marker");
    assert_eq!(
        game.map_frame(480, 360, &mut sheet_pixels)
            .unwrap()
            .notes
            .markers[0]
            .text,
        "wadi",
        "as typed: the Enter handed over as text is not text"
    );
    // Any control character handed over as text is not text (Tab): the marker stays empty,
    // and Esc drops it.
    typing_a_marker(&mut game);
    game.text("\t");
    assert_eq!(
        game.map_frame(480, 360, &mut sheet_pixels)
            .unwrap()
            .marker_in_hand
            .as_ref()
            .map(|m| m.text.as_str()),
        Some("")
    );
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.map_typing());
    assert!(game.map_open(), "Esc dropped the marker, the map stays");
    // A line after the marker.
    for _ in 0..5 {
        if game.map_tool() == gamecraft_render::Tool::Pencil {
            break;
        }
        game.key(Key::MapTool, true);
        game.key(Key::MapTool, false);
    }
    assert_eq!(game.map_tool(), gamecraft_render::Tool::Pencil);
    game.cursor(100.0, 100.0, 480.0, 360.0);
    game.input(Input::MouseLeft, true);
    game.cursor(150.0, 120.0, 480.0, 360.0);
    game.input(Input::MouseLeft, false);
    let _ = game.take_notices();
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.map_open());
    let told = game.take_notices();
    assert!(
        !told.iter().any(|n| n.contains("not kept")),
        "the notes are kept: {told:?}"
    );
    // The file is written to be read by people too (a space after each colon).
    let kept = notes_text(&tmp).replace(' ', "");
    assert!(kept.contains(r#""text":"wadi""#), "{kept}");
    assert!(kept.contains("\"strokes\""), "the line too: {kept}");
    // Read back at the next opening: the marker as typed, and the line.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    let frame = game.map_frame(480, 360, &mut sheet_pixels).unwrap();
    assert_eq!(frame.notes.markers.len(), 1);
    assert_eq!(frame.notes.markers[0].text, "wadi");
    assert_eq!(frame.notes.strokes.len(), 1);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn without_a_sheet_the_map_key_says_so_and_the_tools_wait() {
    let mut game = Game::new(example_world());
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(!game.map_open());
    assert!(
        game.take_notices()
            .iter()
            .any(|n| n.starts_with("No map to open")),
        "said once per press"
    );
    // The tools' keys, with no map to open: nothing, and nothing said (a press in play stays
    // silent).
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    game.key(Key::MapErase, true);
    game.key(Key::MapErase, false);
    assert!(!game.map_open());
    assert_eq!(game.map_tool().name(), "none");
    assert!(game.take_notices().is_empty(), "nothing said");
}

#[test]
fn a_pack_binds_the_map_and_its_tool_key_where_it_wants_them() {
    // A game frees Tab for the map and puts the tool key on T, which is free in play.
    let (tmp, mut game) = game_with_a_map(
        "layer",
        Some(
            r#"{"gamecraft_controls": 1,
                "bindings": {"map": ["Tab"], "map_tool": ["KeyT"]}}"#,
        ),
    );
    game.frame(DT);
    let reply = execute(&mut game, "input.conflicts", json!({}));
    assert_eq!(reply["conflicts"], json!([]), "{reply}");
    // T in play: the tool does not change, nothing is said.
    game.input(Input::KeyT, true);
    game.frame(DT);
    game.input(Input::KeyT, false);
    game.frame(DT);
    assert!(!game.map_open());
    assert_eq!(game.map_tool().name(), "none");
    assert!(game.take_notices().is_empty(), "nothing said in play");
    // M was the map's key by default; the pack's list replaces it, so M does nothing.
    game.key(Key::Map, true);
    game.frame(DT);
    assert!(!game.map_open());
    game.key(Key::Map, false);
    game.frame(DT);
    // Tab opens the map; T cycles the tool while it is open.
    game.input(Input::Tab, true);
    game.frame(DT);
    assert!(game.map_open(), "Tab opens the map");
    game.input(Input::Tab, false);
    game.frame(DT);
    assert!(game.map_open(), "Tab let go keeps it open");
    game.input(Input::KeyT, true);
    game.frame(DT);
    assert_eq!(game.map_tool().name(), "ruler");
    assert!(
        game.take_notices()
            .iter()
            .any(|n| n.starts_with("Map tool: ruler")),
    );
    game.input(Input::KeyT, false);
    game.input(Input::KeyT, true);
    game.frame(DT);
    assert_eq!(game.map_tool().name(), "protractor");
    game.input(Input::KeyT, false);
    game.frame(DT);
    assert!(game.map_open());
    // Tab closes it again.
    game.input(Input::Tab, true);
    game.frame(DT);
    assert!(!game.map_open(), "Tab closes the map");
    game.input(Input::Tab, false);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(feature = "game-master")]
#[test]
fn the_map_bindings_stay_silent_during_game_master_actions() {
    let (tmp, mut game) = game_with_a_map(
        "gm-bindings",
        Some(
            r#"{"gamecraft_controls": 1,
                 "bindings": {"map": ["Tab"], "map_tool": ["KeyT"]}}"#,
        ),
    );
    execute(&mut game, "view.set", json!({"game_master": true}));
    execute(&mut game, "prefab.add", json!({"id": "map-test-crate"}));
    game.frame(DT);
    let press = |game: &mut Game, input| {
        game.input(input, true);
        game.input(input, false);
    };
    press(&mut game, Input::F10);
    assert!(game.game_master().unwrap().state().is_camera());
    game.take_notices();

    press(&mut game, Input::Tab);
    assert!(
        game.game_master().unwrap().is_typing(),
        "Tab opens placement"
    );
    assert!(!game.map_open());
    let notices = game.take_notices();
    assert!(
        notices.iter().all(|n| n.starts_with("Game master")),
        "Tab has no map notice: {notices:?}"
    );
    press(&mut game, Input::Tab);
    assert!(!game.game_master().unwrap().is_typing());
    game.take_notices();

    press(&mut game, Input::KeyT);
    assert!(game.hud_text().contains("Patrol: click the points"));
    assert!(!game.map_open());
    assert_eq!(game.map_tool().name(), "none");
    let notices = game.take_notices();
    assert!(
        notices.iter().all(|n| n.starts_with("Game master")),
        "T has no map notice: {notices:?}"
    );

    press(&mut game, Input::F10);
    assert!(!game.game_master().unwrap().state().is_camera());
    press(&mut game, Input::Tab);
    assert!(game.map_open());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[cfg(feature = "game-master")]
#[test]
fn raising_the_game_master_camera_closes_the_map() {
    let (tmp, mut game) = game_with_a_map("gm-closes", None);
    execute(&mut game, "view.set", json!({"game_master": true}));
    game.frame(DT);
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    game.key(Key::MapTool, true);
    game.key(Key::MapTool, false);
    assert_eq!(game.map_tool().name(), "ruler");
    game.take_notices();

    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert!(game.game_master().unwrap().state().is_camera());
    assert!(!game.map_open());
    assert_eq!(game.map_tool().name(), "none");
    assert!(game.take_notices().iter().any(|n| n == "Map closed"));
    assert!(game.pointer_is_free());
    let _ = std::fs::remove_dir_all(&tmp);
}

/// A project with a sheet, playing: the window's player is the demo world's first character
/// (Walker, who has no health component until a command sets one: a test downs, kills or
/// brings the player back with `entity.set_component`).
fn game_with_a_map_and_a_player(tag: &str) -> (std::path::PathBuf, Game, EntityId) {
    let (tmp, game) = game_with_a_map(tag, None);
    let player = game
        .player()
        .expect("the demo world's first character is the player");
    (tmp, game, player)
}

/// The map leaves when its reader falls (request 232): shot dead with the map open, the map
/// covered the end screen and after Play again it lay over the new game. It closes when the
/// player goes down or dies, and when a new game begins, through the one close; the notes are
/// kept.
#[test]
fn the_map_closes_when_its_reader_goes_down_or_dies_or_a_new_game_begins() {
    let (tmp, mut game, scout) = game_with_a_map_and_a_player("reader-falls");
    assert_eq!(game.player(), Some(scout));
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    // Still standing: the map stays over the frames.
    for _ in 0..5 {
        game.frame(DT);
    }
    assert!(game.map_open(), "a reader on its feet keeps the map");
    // Down: closed at the frame that saw it, and told why.
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 0.0}}),
    );
    game.frame(DT);
    assert!(!game.map_open(), "the map closes over the end screen");
    let told = game.take_notices();
    assert!(
        told.iter().any(|n| n.contains("down or dead")) && told.iter().any(|n| n == "Map closed"),
        "{told:?}"
    );
    // Up again: it opens, and death closes it the same way.
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 100.0}}),
    );
    game.frame(DT);
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 0.0}}),
    );
    game.frame(DT);
    assert!(!game.map_open());
    // A new game (Play again, F6): the map does not lie over it.
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 100.0}}),
    );
    game.frame(DT);
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    let _ = game.take_notices();
    game.key(Key::Restart, true);
    game.key(Key::Restart, false);
    game.frame(DT);
    assert!(!game.map_open(), "a new game begins without the map");
    assert!(game.session().is_playing(), "and the game plays on");
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The pointer is taken back when the map closes if it was taken when the map opened, and only
/// then (request 232): before, the mouse turned the view only after a click. A pointer that
/// was already another screen's when the map opened (the inventory's) stays that screen's.
#[test]
fn the_map_gives_the_pointer_back_only_when_it_took_it() {
    let (tmp, mut game, scout) = game_with_a_map_and_a_player("pointer-back");
    assert!(
        !game.pointer_is_free(),
        "the pointer is the window's to turn the view"
    );
    assert!(!game.take_pointer_back());
    // Opened: the screen takes the pointer; nothing is asked while it is open.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    assert!(game.pointer_is_free());
    assert!(!game.take_pointer_back());
    // The key closes it: the pointer is the window's again, asked once.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(!game.pointer_is_free());
    assert!(
        game.take_pointer_back(),
        "the window captures it again, no click needed"
    );
    assert!(!game.take_pointer_back(), "asked once");
    // Esc closes it the same way.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.map_open());
    assert!(game.take_pointer_back());
    // The reader falls: over the end screen the pointer is the window's, as it was before
    // the map opened.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 0.0}}),
    );
    for _ in 0..3 {
        game.frame(DT);
    }
    assert!(!game.map_open());
    assert!(game.take_pointer_back(), "given back over the end screen");
    // Only then: opened while the inventory screen held the pointer, the map takes nothing
    // and gives nothing back. (The inventory key is a pack's or the player's to bind.)
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"inventory": ["KeyI"]}}"#.to_string(),
    ));
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "health", "max": 100.0, "current": 100.0}}),
    );
    game.frame(DT);
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "container", "slots": [{"name": "pocket"}]}}),
    );
    game.frame(DT);
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(game.inventory_open(), "the inventory holds the pointer");
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(!game.map_open());
    assert!(game.inventory_open());
    assert!(game.pointer_is_free(), "the inventory keeps the pointer");
    assert!(
        !game.take_pointer_back(),
        "the map took nothing, so it gives nothing back"
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

/// The looting world of the inventory screen (neutral ids): the window's player, Marine, with
/// a primary slot and hands, and beside it a body that is down, Insurgent, with a rifle; the
/// key `inventory` bound to KeyI.
fn looting_game() -> (Game, EntityId, EntityId, u64) {
    let mut world = World::new("loot", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut game = Game::new(world);
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"inventory": ["KeyI"], "inventory_take_all": ["KeyG"]}}"#
            .to_string(),
    ));
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "rifle_b", "name": "Rifle B", "components": [
            {"type": "item", "mass_kg": 3.1, "volume_l": 4.5, "tags": ["weapon.long"]}]}),
    );
    let container = |slots: Value| json!({"type": "container", "slots": slots});
    let marine = execute(
        &mut game,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"},
            container(json!([
                {"name": "primary", "accepts": {"all": ["weapon.long"]}, "max_count": 1,
                 "access_s": 1.0},
                {"name": "hands", "max_count": 1}]))]}),
    )["id"]
        .as_u64()
        .unwrap();
    let insurgent = execute(
        &mut game,
        "entity.add",
        json!({"name": "Insurgent", "at": [1.5, 0], "components": [{"type": "character"},
            {"type": "health", "max": 100.0, "current": 0.0},
            container(json!([{"name": "primary", "accepts": {"all": ["weapon.long"]},
                              "max_count": 1}]))]}),
    )["id"]
        .as_u64()
        .unwrap();
    let rifle = execute(
        &mut game,
        "inventory.spawn",
        json!({"prefab": "rifle_b", "into": {"container": "Insurgent", "slot": "primary"}}),
    )["id"]
        .as_u64()
        .unwrap();
    game.frame(DT);
    (game, EntityId(marine), EntityId(insurgent), rifle)
}

#[test]
fn the_inventory_key_opens_the_screen_frees_the_pointer_and_stills_the_character() {
    let (mut game, marine, _, _) = looting_game();
    assert_eq!(game.player(), Some(marine));
    assert!(!game.inventory_open());
    assert!(game.inventory_frame(1280, 720).is_none());
    // KeyI opens it on the ground within reach: the pointer is the screen's.
    assert_eq!(game.input(Input::KeyI, true), Some(Action::Release));
    game.input(Input::KeyI, false);
    assert!(game.inventory_open());
    assert!(game.pointer_is_free());
    assert_eq!(game.session().ui_open_for(), Some((marine, None)));
    let frame = game.inventory_frame(1280, 720).unwrap();
    assert_eq!(
        frame.view.other.kind,
        gamecraft_project::inventory_ui::PaneKind::Ground,
        "the ground pane"
    );
    // The character stands still while the screen is open, whatever is held; the
    // simulation runs on.
    let ticks_before = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    game.input(Input::KeyW, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(0.0));
    let ticks_after = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    assert_ne!(ticks_before, ticks_after, "the simulation runs on");
    // KeyI again closes it; W walks again.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(!game.inventory_open());
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(1.0));
    game.input(Input::KeyW, false);
    // Escape closes it too.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(game.inventory_open());
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(!game.inventory_open());
}

#[test]
fn a_drag_on_the_screen_sends_the_move_an_agent_would() {
    let (mut game, marine, insurgent, rifle) = looting_game();
    game.session_mut().ui_open(marine, Some(insurgent)).unwrap();
    assert!(game.inventory_open());
    let _ = game.inventory_frame(1280, 720);
    let placed = game.inventory_placed().unwrap();
    let from = placed.item_area(rifle).unwrap().centre();
    let to = placed.slot_area(marine.0, "primary").unwrap().centre();
    // The window is 640 x 360 logical pixels: the cursor is scaled to the picture.
    let logical = |p: [f32; 2]| (f64::from(p[0]) / 2.0, f64::from(p[1]) / 2.0);
    let (x, y) = logical(from);
    game.cursor(x, y, 640.0, 360.0);
    game.input(Input::MouseLeft, true);
    let (x, y) = logical(to);
    game.cursor(x, y, 640.0, 360.0);
    assert_eq!(
        game.inventory_frame(1280, 720).unwrap().dragging,
        Some(rifle)
    );
    game.input(Input::MouseLeft, false);
    // The move is the agent's command, `who` the player, in the journal as sent.
    let journal = game.session().journal().unwrap().entries.clone();
    let last = journal.last().unwrap();
    assert_eq!(last.command, "inventory.move");
    assert_eq!(
        last.params,
        json!({"who": marine.0, "item": rifle, "to": {"container": marine.0, "slot": "primary"}})
    );
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["moving"][0]["item"]["id"], json!(rifle), "{state}");
    // No round was fired by the press: the screen had the button.
    assert_eq!(stored_input(&mut game)["fire"], json!(false));
}

#[test]
fn the_wheel_scrolls_the_list_of_the_pane_under_the_pointer_and_no_further_than_its_end() {
    use gamecraft_project::inventory_ui::Pane;
    let (mut game, marine, _, _) = looting_game();
    // More on the ground within reach than the ground pane's list holds.
    for i in 0..25 {
        execute(
            &mut game,
            "inventory.spawn",
            json!({"prefab": "rifle_b", "at": [0.1 * f64::from(i % 5), -0.2 - 0.1 * f64::from(i / 5)]}),
        );
    }
    game.session_mut().ui_open(marine, None).unwrap();
    let _ = game.inventory_frame(1280, 720);
    let placed = game.inventory_placed().unwrap();
    let window = placed.list(Pane::Other).unwrap();
    assert_eq!((window.first, window.total), (0, 25), "{window:?}");
    assert!(window.fits > 3 && window.fits < 25, "{window:?}");
    // The pointer over the other pane (the window is twice the picture): a notch down scrolls
    // three rows, and the state says so.
    let content = placed.pane_area(Pane::Other).unwrap();
    let over = content.centre();
    game.cursor(
        f64::from(over[0]) / 2.0,
        f64::from(over[1]) / 2.0,
        640.0,
        360.0,
    );
    let before = game.session().journal().unwrap().entries.len();
    assert_eq!(game.wheel(false), None);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["other"], json!(3), "{state}");
    assert_eq!(state["scroll"]["own"], json!(0), "the own pane stays");
    // To the end and no further: its last row at the bottom of the pane.
    for _ in 0..10 {
        game.wheel(false);
    }
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(
        state["scroll"]["other"],
        json!(window.max_scroll()),
        "{state}"
    );
    let placed = game.inventory_placed().unwrap();
    assert_eq!(placed.list(Pane::Other).unwrap().first, window.max_scroll());
    assert!(
        !placed.rows.iter().any(|r| r.pane == Pane::Other
            && matches!(r.kind, gamecraft_render::inventory::RowKind::More(_))),
        "nothing is left below"
    );
    // And back up.
    game.wheel(true);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(
        state["scroll"]["other"],
        json!(window.max_scroll() - 3),
        "{state}"
    );
    // The pointer outside both panes: no pane, no scroll.
    game.cursor(2.0, 2.0, 640.0, 360.0);
    game.wheel(false);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(
        state["scroll"]["other"],
        json!(window.max_scroll() - 3),
        "{state}"
    );
    // A scroll sends nothing to the world.
    assert_eq!(game.session().journal().unwrap().entries.len(), before);
    // The wheel over the own pane: its two rows fit, so there is nothing to scroll.
    let own = placed.list(Pane::Own).unwrap();
    assert!(own.total <= own.fits, "{own:?}");
    let content = placed.pane_area(Pane::Own).unwrap();
    let over = content.centre();
    game.cursor(
        f64::from(over[0]) / 2.0,
        f64::from(over[1]) / 2.0,
        640.0,
        360.0,
    );
    game.wheel(false);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["own"], json!(0), "{state}");
    // ui.act scrolls the same way for an agent: kept to the pane's own list and the rows the
    // pane shows, as the wheel is (2026-12-08).
    let window = placed.list(Pane::Other).unwrap();
    let acted = execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 1000}),
    );
    assert_eq!(
        acted["scroll"]["other"],
        json!(window.max_scroll()),
        "{acted}"
    );
    assert_eq!(placed.list(Pane::Other).unwrap().first, window.max_scroll());
    assert_eq!(acted["sent"], json!([]), "{acted}");
}

/// The scroll of `ui.act` is kept to the pane's own list, counted as the picture counts it (a
/// slot drawn in a box is not in the list), and to the rows the pane shows at once; the window
/// draws each list from the row `ui.state` says, with nothing left below its last row (game
/// request 100, 2026-12-08: 45 was answered where the own list had 25 rows).
#[test]
fn a_scroll_by_ui_act_stops_at_its_own_panes_end_and_the_window_draws_what_the_state_says() {
    use gamecraft_project::inventory_ui::{Layout, Pane, PaneLayout};
    let mut world = World::new("scroll", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut game = Game::new(world);
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "mag", "name": "Magazine", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": 0.25, "tags": ["magazine"]}]}),
    );
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "rifle_b", "name": "Rifle B", "components": [
            {"type": "item", "mass_kg": 3.1, "volume_l": 4.5, "tags": ["weapon.long"]}]}),
    );
    // The Marine's rifle sits in `primary`, which a box of the layout draws: the own list is
    // the 23 rows of `pouches` and its 22 magazines, and the 2 of `hands`.
    let marine = execute(
        &mut game,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "primary", "accepts": {"all": ["weapon.long"]}, "max_count": 1},
                {"name": "pouches", "max_count": 64},
                {"name": "hands", "max_count": 1}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let put = |game: &mut Game, prefab: &str, slot: &str| {
        execute(
            game,
            "inventory.spawn",
            json!({"prefab": prefab, "into": {"container": marine, "slot": slot}}),
        )
    };
    put(&mut game, "rifle_b", "primary");
    put(&mut game, "mag", "hands");
    for _ in 0..22 {
        put(&mut game, "mag", "pouches");
    }
    // 21 magazines on the ground within reach: the other pane's list.
    for i in 0..21 {
        execute(
            &mut game,
            "inventory.spawn",
            json!({"prefab": "mag", "at": [0.1 * f64::from(i % 5), -0.2 - 0.1 * f64::from(i / 5)]}),
        );
    }
    game.frame(DT);
    game.session_mut()
        .set_inventory_layout(Some(Arc::new(Layout {
            own: PaneLayout {
                slot_boxes: [("primary".to_string(), [0.60, 0.05, 0.18, 0.10])].into(),
                ..PaneLayout::default()
            },
            ..Layout::default()
        })));
    game.session_mut().ui_open(EntityId(marine), None).unwrap();
    let _ = game.inventory_frame(1280, 720);
    let placed = game.inventory_placed().unwrap();
    let (own, other) = (
        placed.list(Pane::Own).unwrap(),
        placed.list(Pane::Other).unwrap(),
    );
    assert_eq!((own.total, own.fits, own.first), (25, 19, 0), "{own:?}");
    assert_eq!(
        (other.total, other.fits, other.first),
        (21, 19, 0),
        "{other:?}"
    );
    let before = game.session().journal().unwrap().entries.len();

    // A thousand rows down: each pane stops at its own end, its last row at the bottom of the
    // pane, and the other pane's rows are not counted in.
    let acted = execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    assert_eq!(acted["scroll"], json!({"own": 6, "other": 0}), "{acted}");
    let acted = execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "other", "by": 1000}),
    );
    assert_eq!(acted["scroll"], json!({"own": 6, "other": 2}), "{acted}");
    assert_eq!(game.session().journal().unwrap().entries.len(), before);
    // The window lays each list out from the row `ui.state` says: nothing is left below.
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"], json!({"own": 6, "other": 2}), "{state}");
    let placed = game.inventory_placed().unwrap();
    for pane in [Pane::Own, Pane::Other] {
        let list = placed.list(pane).unwrap();
        assert_eq!(json!(list.first), state["scroll"][pane.name()], "{pane:?}");
        assert_eq!(list.first, list.max_scroll(), "{pane:?}");
        assert!(
            !placed.rows.iter().any(|r| r.pane == pane
                && matches!(r.kind, gamecraft_render::inventory::RowKind::More(_))),
            "nothing is left below the last row of {pane:?}"
        );
    }
    // The wheel goes on from there: three rows up the own list, and down again to its end.
    let over = placed.pane_area(Pane::Own).unwrap().centre();
    game.cursor(
        f64::from(over[0]) / 2.0,
        f64::from(over[1]) / 2.0,
        640.0,
        360.0,
    );
    assert_eq!(game.wheel(true), None);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["own"], json!(3), "{state}");
    for _ in 0..3 {
        game.wheel(false);
    }
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["own"], json!(6), "{state}");
    // A thousand rows up: the top.
    let acted = execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": -1000}),
    );
    assert_eq!(acted["scroll"]["own"], json!(0), "{acted}");
    assert_eq!(
        game.inventory_placed()
            .unwrap()
            .list(Pane::Own)
            .unwrap()
            .first,
        0
    );

    // A list that shrank under its scroll is kept to what it has: the pouches emptied, the
    // own list has 3 rows (the pouches, the hands and the magazine in them), fewer than the
    // pane shows.
    execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["own"], json!(6), "{state}");
    let pouches: Vec<u64> = state["panes"]["own"]["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["slot"] == "pouches")
        .unwrap()["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_u64().unwrap())
        .collect();
    assert_eq!(pouches.len(), 22);
    for item in pouches {
        execute(&mut game, "inventory.remove", json!({"item": item}));
    }
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["scroll"]["own"], json!(0), "{state}");
    let placed = game.inventory_placed().unwrap();
    let own = placed.list(Pane::Own).unwrap();
    assert_eq!((own.total, own.first), (3, 0), "{own:?}");
    let acted = execute(
        &mut game,
        "ui.act",
        json!({"op": "scroll", "pane": "own", "by": 1000}),
    );
    assert_eq!(acted["scroll"]["own"], json!(0), "{acted}");
}

/// The window's player with a kit of seven bandages in a pack that shows its slot, the key
/// `inventory` bound to KeyI and `inventory_fold` to KeyF: `(game, marine, kit, bandages)`.
fn kit_game() -> (Game, EntityId, u64, Vec<u64>) {
    let mut world = World::new("kit", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut game = Game::new(world);
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"inventory": ["KeyI"], "inventory_fold": ["KeyF"]}}"#
            .to_string(),
    ));
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "bandage", "name": "Bandage", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.2, "tags": ["bandage"]}]}),
    );
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "kit_a", "name": "Kit A", "components": [
            {"type": "item", "mass_kg": 0.8, "volume_l": 6.0, "tags": ["kit"]},
            {"type": "container", "slots": [{"name": "main", "max_count": 8}]}]}),
    );
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 30.0, "tags": ["worn", "worn.back"],
             "starts_folded": false},
            {"type": "container", "slots": [{"name": "main", "max_count": 4}]}]}),
    );
    let marine = execute(
        &mut game,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1},
                {"name": "hands", "max_count": 1}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let put = |game: &mut Game, prefab: &str, container: Value, slot: &str| -> u64 {
        execute(
            game,
            "inventory.spawn",
            json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
        )["id"]
            .as_u64()
            .unwrap()
    };
    let pack = put(&mut game, "pack_a", json!("Marine"), "back");
    let kit = put(&mut game, "kit_a", json!(pack), "main");
    let bandages: Vec<u64> = (0..7)
        .map(|_| put(&mut game, "bandage", json!(kit), "main"))
        .collect();
    game.frame(DT);
    (game, EntityId(marine), kit, bandages)
}

#[test]
fn a_folded_kit_is_one_row_until_the_fold_key_or_the_right_button_unfolds_it() {
    let (mut game, marine, kit, bandages) = kit_game();
    // The inventory key opens the screen: the kit is one row, the pack's slot shows.
    assert_eq!(game.input(Input::KeyI, true), Some(Action::Release));
    game.input(Input::KeyI, false);
    assert!(game.inventory_open());
    let _ = game.inventory_frame(1280, 720);
    let placed = game.inventory_placed().unwrap();
    assert!(placed.item_area(kit).is_some());
    assert!(
        bandages.iter().all(|b| placed.item_area(*b).is_none()),
        "what the kit holds is not drawn"
    );
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["folded"], json!([kit]), "{state}");
    let journal = game.session().journal().unwrap().entries.len();

    // The pointer over the kit's row (the window is twice the picture), the fold key: its
    // seven bandages are rows under it.
    let row = placed.item_area(kit).unwrap().centre();
    game.cursor(
        f64::from(row[0]) / 2.0,
        f64::from(row[1]) / 2.0,
        640.0,
        360.0,
    );
    assert_eq!(game.input(Input::KeyF, true), None);
    game.input(Input::KeyF, false);
    let placed = game.inventory_placed().unwrap();
    for b in &bandages {
        assert!(placed.item_area(*b).is_some(), "bandage {b}");
    }
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["folded"], json!([]), "{state}");

    // The right button on the row folds it again; the key unfolds; nothing reached the
    // world, the journal or the simulation's input.
    game.input(Input::MouseRight, true);
    game.input(Input::MouseRight, false);
    let placed = game.inventory_placed().unwrap();
    assert!(
        bandages.iter().all(|b| placed.item_area(*b).is_none()),
        "folded again"
    );
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["folded"], json!([kit]), "{state}");
    game.input(Input::KeyF, true);
    game.input(Input::KeyF, false);
    let placed = game.inventory_placed().unwrap();
    assert!(placed.item_area(bandages[0]).is_some());
    assert_eq!(game.session().journal().unwrap().entries.len(), journal);
    assert_eq!(stored_input(&mut game)["fire"], json!(false));
    assert_eq!(stored_input(&mut game)["aiming"], json!(false));

    // Over a plain item (a bandage) the key does nothing: there is nothing to fold.
    let row = placed.item_area(bandages[0]).unwrap().centre();
    game.cursor(
        f64::from(row[0]) / 2.0,
        f64::from(row[1]) / 2.0,
        640.0,
        360.0,
    );
    game.input(Input::KeyF, true);
    game.input(Input::KeyF, false);
    let state = game.session_mut().run("ui.state", &json!({})).unwrap();
    assert_eq!(state["folded"], json!([]), "{state}");
    assert!(
        game.take_notices().iter().all(|n| !n.contains("inventory")),
        "nothing is told"
    );
    // The key closes the screen as before; the fold is forgotten with it.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(!game.inventory_open());
    assert_eq!(game.player(), Some(marine));
}

/// The window's player with sixty rounds in its pouch and a bolt in its hands, the key
/// `inventory` bound to KeyI and `inventory_split` to KeyZ, the screen open on the ground:
/// `(game, scout, rounds, bolt)`.
fn split_game() -> (Game, EntityId, u64, u64) {
    let mut world = World::new("split", 6);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut game = Game::new(world);
    game.read_user_controls(Some(
        r#"{"gamecraft_controls": 1, "bindings": {"inventory": ["KeyI"], "inventory_split": ["KeyZ"]}}"#
            .to_string(),
    ));
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "rounds", "name": "Rounds", "components": [
            {"type": "item", "mass_kg": 0.01, "volume_l": 0.001, "tags": ["ammo"],
             "stack_max": 60}]}),
    );
    execute(
        &mut game,
        "prefab.add",
        json!({"id": "bolt", "name": "Bolt", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 1.0, "tags": ["thing"]}]}),
    );
    let scout = execute(
        &mut game,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "pouch", "max_count": 200}, {"name": "hands", "max_count": 1}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let put = |game: &mut Game, prefab: &str, slot: &str, count: u64| -> u64 {
        let mut params = json!({"prefab": prefab, "into": {"container": "Scout", "slot": slot}});
        if count > 1 {
            params["count"] = json!(count);
        }
        execute(game, "inventory.spawn", params)["id"]
            .as_u64()
            .unwrap()
    };
    let rounds = put(&mut game, "rounds", "pouch", 60);
    let bolt = put(&mut game, "bolt", "hands", 1);
    game.frame(DT);
    assert_eq!(game.input(Input::KeyI, true), Some(Action::Release));
    game.input(Input::KeyI, false);
    (game, EntityId(scout), rounds, bolt)
}

/// The pointer on the centre of a row of the 1280 x 720 picture (the window is twice that).
fn point_at(game: &mut Game, at: [f32; 2]) {
    game.cursor(f64::from(at[0]) / 2.0, f64::from(at[1]) / 2.0, 640.0, 360.0);
}

fn press_left(game: &mut Game) {
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    // A press of a row waits a frame, drawn busy (2026-12-22): run it as the next frame would.
    game.menu_settle();
}

#[test]
fn a_double_click_on_an_item_is_one_at_long_frames_too() {
    // The two clicks end 350 ms apart, within the 400 ms of a double click; at 170 ms frames
    // the window hears of them up to 510 ms apart.
    let (mut game, scout, _, bolt) = split_game();
    let _ = game.inventory_frame(1280, 720);
    let row = game
        .inventory_placed()
        .unwrap()
        .item_area(bolt)
        .unwrap()
        .centre();
    point_at(&mut game, row);
    let hands = |game: &mut Game| {
        let slots = execute(game, "inventory.get", json!({"entity": scout.0}));
        slots["slots"][1]["items"].as_array().unwrap().len()
    };
    assert_eq!(hands(&mut game), 1);
    game.happened(Seen::handed_over(170.0, None));
    press_left(&mut game);
    for _ in 0..3 {
        game.frame(0.17);
    }
    game.happened(Seen::handed_over(170.0, None));
    press_left(&mut game);
    frames(&mut game, 8);
    assert_eq!(hands(&mut game), 0, "sent to the other pane");
}

#[test]
fn a_stack_splits_from_the_screen_by_the_key_shift_and_the_entry_s_buttons() {
    let (mut game, scout, rounds, bolt) = split_game();
    assert!(game.inventory_open());
    let state = |game: &mut Game| game.session_mut().run("ui.state", &json!({})).unwrap();
    // What the pouch holds, in order: `(id, count)`.
    let pouch = |game: &mut Game| -> Vec<(u64, u64)> {
        game.session_mut()
            .run("inventory.get", &json!({"entity": scout.0}))
            .unwrap()["slots"][0]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| (i["id"].as_u64().unwrap(), i["count"].as_u64().unwrap()))
            .collect()
    };
    let _ = game.inventory_frame(1280, 720);
    let row = game
        .inventory_placed()
        .unwrap()
        .item_area(rounds)
        .unwrap()
        .centre();
    point_at(&mut game, row);
    assert_eq!(pouch(&mut game), vec![(rounds, 60)]);

    // The key over the stack opens the count entry at half of it: nothing is sent.
    game.input(Input::KeyZ, true);
    game.input(Input::KeyZ, false);
    assert_eq!(
        state(&mut game)["split"],
        json!({"item": rounds, "count": 30, "of": 60})
    );
    let entry = game.inventory_placed().unwrap().split.unwrap();
    assert_eq!(pouch(&mut game), vec![(rounds, 60)]);
    // Its plus, then its minus twice; the wheel over the line, up and down.
    for (area, count) in [(entry.plus, 31), (entry.minus, 30), (entry.minus, 29)] {
        point_at(&mut game, area.centre());
        press_left(&mut game);
        assert_eq!(state(&mut game)["split"]["count"], json!(count), "{area:?}");
    }
    point_at(&mut game, entry.area.centre());
    game.wheel(true);
    assert_eq!(state(&mut game)["split"]["count"], json!(30));
    game.wheel(false);
    game.wheel(false);
    assert_eq!(state(&mut game)["split"]["count"], json!(28));
    // Escape closes the entry first: the screen stays open.
    game.input(Input::Escape, true);
    game.input(Input::Escape, false);
    assert!(game.inventory_open());
    assert!(state(&mut game)["split"].is_null());
    assert_eq!(pouch(&mut game), vec![(rounds, 60)]);

    // The key over the stack again opens the entry, and a second press makes the split with
    // the entry's count: two stacks of thirty.
    point_at(&mut game, row);
    game.input(Input::KeyZ, true);
    game.input(Input::KeyZ, false);
    game.input(Input::KeyZ, true);
    game.input(Input::KeyZ, false);
    assert!(state(&mut game)["split"].is_null());
    // The character's own move, landed a tick later.
    frames(&mut game, 8);
    let held = pouch(&mut game);
    assert_eq!(
        held.iter().map(|&(_, c)| c).collect::<Vec<u64>>(),
        vec![30, 30]
    );
    let half = held[1].0;
    let half_row = game
        .inventory_placed()
        .unwrap()
        .item_area(half)
        .unwrap()
        .centre();

    // The left button with Shift held on a stack opens the entry; again, it makes the split.
    game.input(Input::ShiftLeft, true);
    point_at(&mut game, half_row);
    press_left(&mut game);
    assert_eq!(
        state(&mut game)["split"],
        json!({"item": half, "count": 15, "of": 30})
    );
    assert_eq!(pouch(&mut game).len(), 2, "nothing yet");
    press_left(&mut game);
    frames(&mut game, 8);
    assert_eq!(
        pouch(&mut game)
            .iter()
            .map(|&(_, c)| c)
            .collect::<Vec<u64>>(),
        vec![30, 15, 15]
    );
    game.input(Input::ShiftLeft, false);

    // Over a single thing the key does nothing, and nothing is told.
    let bolt_row = game
        .inventory_placed()
        .unwrap()
        .item_area(bolt)
        .unwrap()
        .centre();
    point_at(&mut game, bolt_row);
    game.input(Input::KeyZ, true);
    game.input(Input::KeyZ, false);
    assert!(state(&mut game)["split"].is_null());
    assert_eq!(pouch(&mut game).len(), 3);
    // The entry's own button makes the split: a quarter off the first stack.
    point_at(&mut game, row);
    game.input(Input::KeyZ, true);
    game.input(Input::KeyZ, false);
    let confirm = game.inventory_placed().unwrap().split.unwrap().confirm;
    point_at(&mut game, confirm.centre());
    press_left(&mut game);
    frames(&mut game, 8);
    let mut counts = pouch(&mut game)
        .iter()
        .map(|&(_, c)| c)
        .collect::<Vec<u64>>();
    counts.sort_unstable();
    assert_eq!(counts, vec![15, 15, 15, 15]);
    assert!(state(&mut game)["split"].is_null());
    assert!(
        game.take_notices().iter().all(|n| !n.contains("inventory")),
        "nothing is told"
    );
    // With the key once more the screen closes as before, and the entry with it.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(!game.inventory_open());
    assert_eq!(game.player(), Some(scout));
}

#[test]
fn a_fixed_camera_draws_without_a_player() {
    let mut game = Game::new(World::new("camera", 0));
    let reply = game.control(
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "camera.set", "params": {"mode": "fixed", "position": [1, 8, 3], "look_at": [0, 0, 0]}}}"#,
    ).unwrap();
    assert!(reply.contains("\"ok\":true"), "{reply}");
    let camera = game.camera(16.0 / 9.0);
    assert_eq!(camera.position, [1.0, 8.0, 3.0]);
    assert_eq!(camera.target, [0.0, 0.0, 0.0]);
    assert_eq!(game.hidden_character(), None);
}

#[test]
fn the_window_can_switch_player_rigs_and_keeps_fixed_cameras_in_place() {
    let mut game = Game::new(patrol(View::default()));
    let set_camera = |game: &mut Game, params: Value| {
        let reply = game
            .control(
                &json!({
                    "id": 1, "method": "engine.execute",
                    "params": {"command": "camera.set", "params": params}
                })
                .to_string(),
            )
            .unwrap();
        assert!(reply.contains("\"ok\":true"), "{reply}");
        frames(game, 1);
    };
    set_camera(&mut game, json!({"mode": "first_person"}));
    assert!(game.first_person_view());
    game.key(Key::ToggleView, true);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    game.key(Key::ToggleView, false);
    set_camera(
        &mut game,
        json!({
            "mode": "fixed", "position": [1, 8, 3], "look_at": [0, 0, 0]
        }),
    );
    game.key(Key::ToggleView, true);
    let camera = game.camera(1.0);
    assert_eq!(camera.position, [1.0, 8.0, 3.0]);
    assert!(matches!(
        game.follows(),
        crate::game::Follows::Configured { .. }
    ));
}

#[test]
fn the_window_fov_override_applies_only_to_player_perspective_cameras() {
    use gamecraft_world::WorldCamera;

    let mut game = Game::new(patrol(View {
        fov_y_deg: 90.0,
        camera: Some(
            WorldCamera::read(&json!({
                "mode": "fixed", "fov_deg": 40
            }))
            .unwrap(),
        ),
        ..View::default()
    }));
    game.set_fov(Some(crate::args::parse_fov("100").unwrap()));
    assert_eq!(game.camera(1.0).fov_y_deg, 40.0, "fixed keeps its FOV");

    let set = |game: &mut Game, params: Value| {
        game.session_mut().run("camera.set", &params).unwrap();
    };
    set(&mut game, json!({"mode": "third_person", "fov_deg": 45}));
    assert_eq!(
        game.camera(1.0).fov_y_deg,
        100.0,
        "the flag wins for a player rig"
    );
    game.set_fov(None);
    assert_eq!(
        game.camera(1.0).fov_y_deg,
        45.0,
        "the player rig has a FOV of its own"
    );
    set(&mut game, json!({"mode": "third_person"}));
    assert_eq!(
        game.camera(1.0).fov_y_deg,
        90.0,
        "the player rig inherits the world FOV"
    );

    game.set_fov(Some(100.0));
    set(
        &mut game,
        json!({"mode": "third_person", "projection": "orthographic"}),
    );
    assert_eq!(
        game.camera(1.0).fov_y_deg,
        90.0,
        "orthographic view keeps the world settings"
    );
}

#[test]
fn a_perspective_follow_camera_inherits_the_world_fov() {
    use gamecraft_world::WorldCamera;

    let mut game = Game::new(patrol(View {
        fov_y_deg: 85.0,
        camera: Some(
            WorldCamera::read(&json!({
                "mode": "follow", "target": "Scout"
            }))
            .unwrap(),
        ),
        ..View::default()
    }));
    game.set_fov(Some(100.0));
    assert_eq!(game.camera(1.0).fov_y_deg, 85.0);
}

// ---- the look a camera takes ---------------------------------------------------------------------------

/// The patrol world seen through the camera block `block` (`design/camera.md`, *Look*).
fn patrol_with_camera(block: Value) -> World {
    let mut world = patrol(View::default());
    world.view.camera = Some(gamecraft_world::WorldCamera::read(&block).unwrap());
    world
}

/// A fixed camera over the patrol, and a top-down one on Scout.
fn placed_cameras() -> [(Value, &'static str); 2] {
    [
        (
            json!({"mode": "fixed", "position": [0, 8, 3], "look_at": [0, 0, 0]}),
            "fixed",
        ),
        (json!({"mode": "top_down", "target": "Scout"}), "top_down"),
    ]
}

#[test]
fn the_mouse_turns_the_third_person_view_and_not_a_fixed_or_top_down_camera() {
    // Third person, no camera block: the mouse turns the view and the character with it.
    let mut game = Game::new(patrol(View::default()));
    assert!(
        !game.pointer_is_free(),
        "the pointer is grabbed for the look"
    );
    let before = game.camera(16.0 / 9.0);
    game.look(100.0, -50.0);
    let after = game.camera(16.0 / 9.0);
    assert_ne!(after.position, before.position, "the boom swung round");
    let record = game.controls().record();
    assert!(
        close(record.yaw_deg, 348.0, 1e-9) && close(record.pitch_deg, 6.0, 1e-9),
        "right turns right, up looks up: {} {}",
        record.yaw_deg,
        record.pitch_deg
    );

    // A camera the world places: the mouse turns nothing, and the pointer is not grabbed.
    for (block, mode) in placed_cameras() {
        let mut game = Game::new(patrol_with_camera(block.clone()));
        assert!(
            game.pointer_is_free(),
            "{mode}: the pointer is not grabbed when no look applies"
        );
        let before = game.camera(1.0);
        game.look(100.0, -50.0);
        let after = game.camera(1.0);
        assert_eq!(after.position, before.position, "{mode}: the view stays");
        assert_eq!(after.target, before.target, "{mode}: the view stays");
        let record = game.controls().record();
        assert_eq!(
            (record.yaw_deg, record.pitch_deg),
            (0.0, 0.0),
            "{mode}: the character is not turned and its aim is not tilted"
        );
        // The stick's look axes neither.
        game.pad(
            &crate::pad::PadState {
                right_x: 1.0,
                right_y: 1.0,
                ..Default::default()
            },
            0.5,
        );
        let record = game.controls().record();
        assert_eq!(
            (record.yaw_deg, record.pitch_deg),
            (0.0, 0.0),
            "{mode}: the stick turns nothing"
        );
        // Free look held, the head does not turn either.
        game.frame(DT);
        window_key(&mut game, KeyCode::AltLeft, true);
        held_a_while(&mut game);
        game.look(100.0, -50.0);
        game.frame(DT);
        assert_eq!(
            stored_head_yaw(&mut game),
            0.0,
            "{mode}: no look reaches the head"
        );
        assert!(
            game.controls().held("free_look"),
            "{mode}: the button is held; the camera takes none of it"
        );
        window_key(&mut game, KeyCode::AltLeft, false);
        game.frame(DT);
        // The walking keys still reach the character.
        game.key(Key::Forward, true);
        frames(&mut game, 2);
        assert_eq!(stored_input(&mut game)["forward"], json!(1.0), "{mode}");
    }
}

#[test]
fn a_camera_block_says_how_much_look_the_window_takes() {
    // A chase camera the pack opts in (`look: "yaw"`): the mouse turns the heading, and the
    // camera with the entity; the aim's tilt is not touched.
    let mut game = Game::new(patrol_with_camera(
        json!({"mode": "follow", "target": "Scout", "turn_with_entity": true, "look": "yaw"}),
    ));
    assert!(
        !game.pointer_is_free(),
        "the heading is turned: the pointer is grabbed"
    );
    let before = game.camera(1.0);
    game.look(100.0, -50.0);
    let record = game.controls().record();
    assert!(
        close(record.yaw_deg, 348.0, 1e-9) && record.pitch_deg == 0.0,
        "the heading turns, the tilt does not: {} {}",
        record.yaw_deg,
        record.pitch_deg
    );
    // The simulation turns the body, and the camera with it, a tick later.
    assert_eq!(
        game.camera(1.0).position,
        before.position,
        "nothing turned before the body did"
    );
    frames(&mut game, 2);
    assert_ne!(
        game.camera(1.0).position,
        before.position,
        "the camera turns with the entity"
    );

    // Every look from a camera the world places (`look: "free"`): the tilt is the aim's too,
    // and the camera stays where it was placed.
    let mut game = Game::new(patrol_with_camera(
        json!({"mode": "fixed", "position": [0, 8, 3], "look_at": [0, 0, 0], "look": "free"}),
    ));
    assert!(!game.pointer_is_free());
    let before = game.camera(1.0);
    game.look(100.0, -50.0);
    let record = game.controls().record();
    assert!(
        close(record.yaw_deg, 348.0, 1e-9) && close(record.pitch_deg, 6.0, 1e-9),
        "{} {}",
        record.yaw_deg,
        record.pitch_deg
    );
    assert_eq!(game.camera(1.0).position, before.position);
    // Free look turns the head here, as in the third person.
    game.frame(DT);
    window_key(&mut game, KeyCode::AltLeft, true);
    held_a_while(&mut game);
    game.look(100.0, 0.0);
    game.frame(DT);
    assert!(close(stored_head_yaw(&mut game), -12.0, 1e-9));
    // The camera stops taking the look while the head is turned: it looks forward again.
    game.session_mut()
        .run(
            "camera.set",
            &json!({"mode": "fixed", "position": [0, 8, 3], "look_at": [0, 0, 0]}),
        )
        .unwrap();
    frames(&mut game, 2);
    assert!(game.pointer_is_free(), "no look applies from now on");
    assert_eq!(
        stored_head_yaw(&mut game),
        0.0,
        "the head looks forward again"
    );

    // A player rig the pack opts out (`look: "none"`): the mouse turns nothing.
    for mode in ["first_person", "third_person"] {
        let mut game = Game::new(patrol_with_camera(json!({"mode": mode, "look": "none"})));
        assert_eq!(game.view().name(), mode);
        assert!(game.pointer_is_free(), "{mode}");
        let before = game.camera(1.0);
        game.look(100.0, -50.0);
        let after = game.camera(1.0);
        assert_eq!(after.position, before.position, "{mode}: the rig stays");
        assert_eq!(after.target, before.target, "{mode}: the rig stays");
        let record = game.controls().record();
        assert_eq!((record.yaw_deg, record.pitch_deg), (0.0, 0.0), "{mode}");
    }
}

#[test]
fn a_camera_that_takes_no_look_leaves_the_facing_to_the_simulation() {
    // The window does not own the facing where it cannot turn it: a script that turns the
    // player is not undone by the player's next key.
    let (block, _) = placed_cameras()[0].clone();
    let mut game = Game::new(patrol_with_camera(block));
    frames(&mut game, 2);
    let scout = game.player().unwrap();
    let facing = |game: &Game| {
        game.session()
            .current_world()
            .entity(scout)
            .unwrap()
            .rotation_y_deg
    };
    assert_eq!(facing(&game), 0.0);
    game.session_mut()
        .run("sim.input", &json!({"entity": scout.0, "yaw_deg": 90.0}))
        .unwrap();
    frames(&mut game, 3);
    assert_eq!(facing(&game), 90.0, "the script turned the character");
    assert_eq!(
        stored_input(&mut game)["yaw_deg"],
        json!(90.0),
        "nothing of the window replaced the script's input meanwhile"
    );
    game.key(Key::Forward, true);
    frames(&mut game, 2);
    assert_eq!(
        stored_input(&mut game)["yaw_deg"],
        json!(90.0),
        "the window's record keeps the facing the simulation gave"
    );
    assert_eq!(facing(&game), 90.0);
    assert_eq!(stored_input(&mut game)["forward"], json!(1.0));
}

// ---- the pause menu (`game/pause.rs`) ---------------------------------------------------------------

// ---- a menu over the window (`game/menu.rs`) ---------------------------------------------------------------

/// Two HUD profiles over the engine's own, on the game's session: `one` (the default) and `two`.
fn with_two_profiles(game: &mut Game) {
    use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
    let profile = |id: &str| {
        let text = json!({"gamecraft_hud": 1, "id": id, "widgets": [
            {"kind": "text", "bind": "stance", "format": "{upper}"}]})
        .to_string();
        Arc::new(Profile::parse(&text, "x.json").unwrap())
    };
    game.host_mut().session_mut().set_hud_catalog(HudCatalog {
        profiles: vec![
            HudEntry {
                profile: profile("one"),
                pack: Some("t".into()),
            },
            HudEntry {
                profile: profile("two"),
                pack: Some("t".into()),
            },
        ],
        default: Some("one".into()),
    });
}

/// The cursor on a point of a 1280 x 720 picture, in a window of 640 x 360 logical pixels, and
/// a click of the left button there.
fn click(game: &mut Game, at: [f32; 2]) -> Option<Action> {
    game.cursor(f64::from(at[0]) / 2.0, f64::from(at[1]) / 2.0, 640.0, 360.0);
    let fired = game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    // A press of a row waits a frame, drawn busy (2026-12-22): run it as the next frame would.
    game.menu_settle();
    fired
}

/// A slider of the menu sets the player's own volume (`audio.player.set` through the host),
/// follows the pointer while it is held, and the window keeps it where the player's settings
/// are and loads it back.
#[test]
fn a_slider_of_the_menu_sets_the_player_s_own_volume_and_the_window_keeps_it() {
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let listed: Vec<&str> = placed
        .elements
        .iter()
        .filter(|e| e.kind == gamecraft_project::menu::ElementKind::Slider)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(listed, ["master", "music", "effects", "ui"]);
    let music = placed.row("music").unwrap().area;
    let (left, right) = gamecraft_render::menu::slider_track(&music, placed.caps);
    let y = f64::from(music.centre()[1]);
    // A quarter of the way along the track: 0.25, as `ui.act` sends `audio.player.set`.
    let quarter = f64::from(left + (right - left) * 0.25);
    let answer = answered(game.menu_click(at([quarter as f32, music.centre()[1]])));
    assert_eq!(answer["sent"][0]["command"], json!("audio.player.set"));
    assert_eq!(answer["sent"][0]["params"]["volume"], json!(0.25));
    assert_eq!(answer["mixer"][1]["volume"], json!(0.25));
    assert_eq!(game.session_mut().player_volume("music"), 0.25);
    // Held, the slider follows the pointer; let go, it stays where it was.
    game.cursor(quarter / 2.0 + 40.0, y / 2.0, 640.0, 360.0);
    let dragged = game.session_mut().player_volume("music");
    assert!(dragged > 0.3 && dragged < 1.0, "{dragged}");
    game.input(Input::MouseLeft, false);
    game.cursor(10.0, y / 2.0, 640.0, 360.0);
    assert_eq!(game.session_mut().player_volume("music"), dragged, "let go");
    assert!(
        game.session().document().audio.is_none(),
        "never the world's"
    );
    // What the window keeps, and what it loads back: a value out of range is the default's.
    let text = game.player_mix_text();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["music"],
        json!(dragged)
    );
    game.load_player_mix_from(
        Some(r#"{"music": 0.5, "master": 0.75, "effects": 2, "ui": "loud"}"#),
        None,
    );
    assert_eq!(game.session_mut().player_volume("music"), 0.5);
    assert_eq!(game.session_mut().player_volume("master"), 0.75);
    assert_eq!(game.session_mut().player_volume("effects"), 1.0);
    assert_eq!(game.session_mut().player_volume("ui"), 1.0);
    // A broken file is told and the defaults stand; `--volume` over the saved master.
    game.load_player_mix_from(Some("{"), Some(0.4));
    assert_eq!(game.session_mut().player_volume("music"), 1.0);
    assert!((game.session_mut().player_volume("master") - 0.4).abs() < 1e-6);
    // The window's sound follows: the player's volumes are its backend's.
    game.mix_from_session();
    assert_eq!(game.audio().player_volume("music"), 1.0);
    assert!((game.audio().player_volume("master") - 0.4).abs() < 1e-6);
}

/// The HUD profile in use, as `hud.list` says it.
fn current_profile(game: &mut Game) -> String {
    game.session_mut().run("hud.list", &json!({})).unwrap()["current"]
        .as_str()
        .unwrap()
        .to_string()
}

/// A point of a 1280 x 720 picture as the menu's hit-test takes it.
fn at(p: [f32; 2]) -> [f64; 2] {
    [f64::from(p[0]), f64::from(p[1])]
}

/// The answer of a click's operation on the menu.
fn answered(click: Option<Result<Value, String>>) -> Value {
    click.expect("the menu took the click").expect("ui.act")
}

fn escape(game: &mut Game) {
    assert_eq!(game.key(Key::Release, true), Some(Action::Release));
    game.key(Key::Release, false);
}

#[test]
fn escape_opens_the_pause_menu_frees_the_pointer_and_stills_the_character() {
    let (mut game, marine, _, _) = looting_game();
    assert_eq!(game.player(), Some(marine));
    assert!(!game.menu_open());
    assert!(game.menu_frame(1280, 720).is_none());
    escape(&mut game);
    assert!(game.menu_open());
    assert!(game.pointer_is_free());
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.screen, "pause");
    assert_eq!(frame.view.current, "builtin");
    assert!(
        frame.view.actions.iter().flatten().any(|a| a.id == "run"),
        "the controls"
    );
    assert!(
        !game.is_paused(),
        "the window's own pause is not the menu's"
    );
    // The character stands still while the menu is open, whatever is held; the simulation
    // runs on (the session has no pause).
    let ticks_before = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    game.input(Input::KeyW, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(0.0));
    let ticks_after = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    assert_ne!(ticks_before, ticks_after, "the simulation runs on");
    game.input(Input::KeyW, false);
    // Escape closes it; W walks again.
    escape(&mut game);
    assert!(!game.menu_open());
    game.frame(DT);
    game.input(Input::KeyW, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(1.0));
    game.input(Input::KeyW, false);
    // Escape closes the inventory screen first, and opens the menu only when nothing else is
    // open.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(game.inventory_open());
    escape(&mut game);
    assert!(!game.inventory_open());
    assert!(!game.menu_open(), "one thing at a time");
    escape(&mut game);
    assert!(game.menu_open());
    // The inventory key closes the menu too: a screen replaces the other.
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(game.inventory_open());
    assert!(!game.menu_open());
    escape(&mut game);
    // The pointer lights the row it is on, for the renderer.
    escape(&mut game);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let resume = placed.row("resume").unwrap().area;
    game.cursor(
        f64::from(resume.centre()[0]) / 2.0,
        f64::from(resume.centre()[1]) / 2.0,
        640.0,
        360.0,
    );
    let frame = game.menu_frame(1280, 720).unwrap();
    assert!(resume.contains(frame.pointer.unwrap()));
    let hit = placed.hit(frame.pointer.unwrap()).unwrap();
    assert_eq!(placed.elements[hit.element].id, "resume");
    assert_eq!(placed.hit([2.0, 2.0]), None, "outside the panel");
}

/// A window opens on the start menu and the simulation waits for Play ([`Start::menu`], the
/// default): Escape and the keys of the other screens leave it where it is, the title does not
/// say the game stopped, Play closes it and starts the simulation, and Escape is the pause
/// menu again from then on.
#[test]
fn a_window_opens_on_the_start_menu_and_play_starts_the_simulation() {
    let mut game = Game::open(example_world(), &Start::default()).unwrap();
    assert!(game.menu_open());
    assert_eq!(game.session().open_menu(), Some(("start", "start")));
    assert!(game.at_start_menu());
    assert!(!game.session().is_playing());
    assert!(
        !game.title().contains("stopped"),
        "the start menu is not a stopped game: {}",
        game.title()
    );
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.screen, "start");
    // Nothing plays meanwhile: a frame does not step the simulation.
    let tick = game.session_mut().run("sim.state", &json!({})).unwrap()["tick"].clone();
    game.frame(DT);
    assert_eq!(
        game.session_mut().run("sim.state", &json!({})).unwrap()["tick"],
        tick
    );
    // Escape leaves the start menu where it is while nothing plays, and so does the key of
    // the inventory screen: a game that does not play has no other screen.
    escape(&mut game);
    assert!(game.at_start_menu());
    game.input(Input::KeyI, true);
    game.input(Input::KeyI, false);
    assert!(
        game.at_start_menu(),
        "the inventory does not replace the start menu"
    );
    assert!(!game.inventory_open());
    // Play: the menu closes and the simulation runs.
    let answer = game.menu_op(&MenuOp::Resume).unwrap();
    assert!(answer.get("error").is_none(), "{answer}");
    assert!(!game.menu_open());
    assert!(!game.at_start_menu());
    assert!(game.session().is_playing());
    game.frame(DT);
    assert_ne!(
        game.session_mut().run("sim.state", &json!({})).unwrap()["tick"],
        tick
    );
    escape(&mut game);
    assert_eq!(game.session().open_menu(), Some(("pause", "pause")));
}

/// `Start::menu` off (`--play`) starts the simulation at once, as [`Game::new`] always does.
#[test]
fn without_the_start_menu_the_simulation_starts_at_once() {
    let game = Game::open(
        example_world(),
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    assert!(!game.menu_open());
    assert!(game.session().is_playing());
    let game = Game::new(example_world());
    assert!(!game.menu_open());
    assert!(game.session().is_playing());
}

/// F6 over the start menu starts the game: the menu closes and the simulation runs from the
/// document.
#[test]
fn restart_closes_the_start_menu_and_plays() {
    let mut game = Game::open(example_world(), &Start::default()).unwrap();
    assert!(game.at_start_menu());
    game.restart();
    assert!(!game.menu_open());
    assert!(game.session().is_playing());
}

/// A project folder whose pack declares one action (`again`): a copy of the demo pack.
fn project_declaring_again(tag: &str) -> std::path::PathBuf {
    let tmp = std::env::temp_dir().join(format!(
        "gamecraft-window-press-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp);
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    copy_dir(&demo, &tmp);
    std::fs::write(
        tmp.join("controls.json"),
        r#"{"gamecraft_controls": 1, "actions": [{"name": "again", "kind": "button", "label": "Again",
        "bindings": [{"input": "Enter"}]}]}"#,
    )
    .unwrap();
    tmp
}

/// A menu button's `press` is for the player of the window when its `act` names none: the
/// action is in the player's next record, as a tap of its key makes it (not the host's own
/// `sim.input`, which that record would replace before the tick), and the record after it
/// turns the action off.
#[test]
fn a_press_on_the_menu_is_in_the_next_record_of_the_player() {
    let tmp = project_declaring_again("a");
    let mut game = Game::from_project(&tmp, &play()).unwrap();
    let _ = std::fs::remove_dir_all(&tmp);
    escape(&mut game);
    assert!(game.menu_open());
    let player = game.player().expect("the demo world has a character");
    let answer = game
        .menu_op(&MenuOp::Press {
            action: "again".to_owned(),
            who: None,
        })
        .unwrap();
    assert_eq!(answer["sent"], json!([]), "nothing is sent: the window's");
    assert_eq!(answer["press"], json!({"action": "again", "for": player.0}));
    // The menu closed, the simulation steps with the record that carries the press.
    game.menu_op(&MenuOp::Resume).unwrap();
    game.frame(DT);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let scout = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(player.0))
        .cloned()
        .unwrap_or_else(|| panic!("no {player:?} in {state}"));
    assert_eq!(scout["actions"], json!({"again": 1.0}), "{scout}");
    game.frame(DT);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let scout = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(player.0))
        .cloned()
        .unwrap_or_else(|| panic!("no {player:?} in {state}"));
    assert!(
        scout.get("actions").is_none(),
        "the press stayed on: {scout}"
    );
    // An action the controls do not have is the host's to refuse, naming it.
    escape(&mut game);
    let refused = game
        .menu_op(&MenuOp::Press {
            action: "nobody_declared_this".to_owned(),
            who: None,
        })
        .unwrap_err();
    assert!(
        refused.contains("unknown action `nobody_declared_this`"),
        "{refused}"
    );
}

#[test]
fn a_click_on_the_menu_is_hud_set_input_bind_and_quit() {
    let (mut game, _, _, _) = looting_game();
    with_two_profiles(&mut game);
    escape(&mut game);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    assert_eq!(current_profile(&mut game), "one");
    // A profile's row: hud.set, as an agent sends it.
    let two = placed
        .rows_of("hud_profile")
        .iter()
        .find(|row| row.id == "two")
        .unwrap()
        .area;
    let answer = answered(game.menu_click(at(two.centre())));
    assert!(game.menu_open(), "the menu stays open");
    assert_eq!(answer["sent"][0]["command"], json!("hud.set"), "{answer}");
    assert_eq!(answer["sent"][0]["params"], json!({"profile": "two"}));
    assert_eq!(answer["sent"][0]["ok"], json!(true));
    assert_eq!(current_profile(&mut game), "two");
    let listed = game.session_mut().run("hud.list", &json!({})).unwrap();
    assert_eq!(listed["current"], json!("two"));
    assert_eq!(answer["current"], json!("two"));
    // A control's row: the menu waits for its key; the key pressed is input.bind with
    // replace "device", a pick (2026-12-27): the other devices' keys stand.
    let run = placed
        .rows_of("controls")
        .iter()
        .find(|row| row.id == "run")
        .unwrap()
        .area;
    let _ = game.menu_click(at(run.centre()));
    assert_eq!(game.menu_rebinding().as_deref(), Some("run"));
    let pressed = game
        .menu_press(Input::KeyT)
        .expect("the key was the rebind's");
    assert_eq!(pressed["command"], json!("input.bind"), "{pressed}");
    assert_eq!(pressed["ok"], json!(true), "{pressed}");
    assert_eq!(
        pressed["params"],
        json!({"action": "run", "binding": "KeyT", "replace": "device"})
    );
    assert_eq!(game.menu_rebinding(), None);
    let listed = execute(&mut game, "input.actions", json!({}));
    let row = listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "run")
        .cloned()
        .unwrap();
    assert_eq!(row["bindings"][0]["input"], json!("KeyT"), "{row}");
    // The window's controls follow the host's map: T runs now.
    assert_eq!(
        game.controls().revision(),
        game.host().controls().revision()
    );
    game.input(Input::KeyT, false);
    // Escape while a rebind waits calls it off and keeps the menu open; the same row again
    // too. Another control waits; a mouse button is a key too. Laid out again: with one key
    // instead of three the row of `run` is one line now, and the rows below it moved up.
    let run = game
        .menu_placed()
        .unwrap()
        .rows_of("controls")
        .iter()
        .find(|row| row.id == "run")
        .unwrap()
        .area;
    game.menu_click(at(run.centre()));
    assert_eq!(game.menu_rebinding().as_deref(), Some("run"));
    escape(&mut game);
    assert!(game.menu_open(), "Escape was the rebind's, not the menu's");
    assert_eq!(game.menu_rebinding(), None);
    game.menu_click(at(run.centre()));
    game.menu_click(at(run.centre()));
    assert_eq!(game.menu_rebinding(), None);
    // The list shows what fits: a control below the rows that fit is scrolled into view.
    let state = game.menu_state();
    let jump_row = state["actions"]
        .as_array()
        .unwrap()
        .iter()
        .position(|a| a["id"] == "jump")
        .unwrap();
    // Laid out again: a row's height follows its label and its keys (a row wraps), and the
    // keys of `run` just changed.
    let mut placed = game.menu_placed().unwrap();
    if jump_row >= placed.list.fits {
        game.menu_op(&MenuOp::Scroll {
            by: (jump_row + 1 - placed.list.fits) as i64,
        })
        .expect("scroll");
        let _ = game.menu_frame(1280, 720);
        placed = game.menu_placed().unwrap();
    }
    let jump = placed
        .rows_of("controls")
        .iter()
        .find(|row| row.id == "jump")
        .unwrap()
        .area;
    game.menu_click(at(jump.centre()));
    assert_eq!(game.menu_rebinding().as_deref(), Some("jump"));
    // A mouse button is a key too. One another action has is asked about, on the menu; "another
    // key" goes on waiting, and a free key is bound.
    let pressed = game
        .menu_press(Input::MouseRight)
        .expect("the button was the rebind's");
    assert_eq!(pressed["asked"]["key"], json!("MouseRight"), "{pressed}");
    assert_eq!(game.menu_rebinding(), None, "the question first");
    assert_eq!(
        game.menu_state()["confirm"]["clash"],
        pressed["asked"],
        "the menu asks"
    );
    let dialog = game.menu_placed().unwrap();
    click(&mut game, dialog.row("confirm_no").unwrap().area.centre());
    assert_eq!(
        game.menu_rebinding().as_deref(),
        Some("jump"),
        "still waiting"
    );
    game.input(Input::MouseRight, false);
    let pressed = game
        .menu_press(Input::KeyJ)
        .expect("the key was the rebind's");
    assert_eq!(pressed["ok"], json!(true), "{pressed}");
    assert_eq!(pressed["params"]["binding"], json!("KeyJ"), "{pressed}");
    assert_eq!(game.menu_rebinding(), None);
    game.input(Input::KeyJ, false);
    // The wheel scrolls the controls list, three rows a notch, and no further than its end.
    let before = game.menu_state()["scroll"].as_u64().unwrap();
    assert_eq!(game.wheel(false), None);
    let state = game.menu_state();
    assert_eq!(
        state["scroll"],
        json!(
            (before + 3).min(
                (state["actions"].as_array().unwrap().len() as u64)
                    .saturating_sub(placed.list.fits as u64)
            )
        ),
        "{state}"
    );
    // Resume closes the menu, through ui.act.
    let answer = answered(game.menu_click(at(placed.row("resume").unwrap().area.centre())));
    assert!(!game.menu_open());
    assert_eq!(answer["open"], json!(false), "{answer}");
    // Quit asks first (2026-12-22: what was not saved is lost), then asks the window to
    // close, once.
    escape(&mut game);
    assert!(!game.take_quit());
    click(&mut game, placed.row("quit").unwrap().area.centre());
    assert!(!game.take_quit(), "not before the confirm's yes");
    assert_eq!(game.menu_state()["confirm"]["element"], json!("quit"));
    let dialog = game.menu_placed().unwrap();
    click(&mut game, dialog.row("confirm_yes").unwrap().area.centre());
    assert!(game.menu_open(), "the window decides when it closes");
    assert!(game.take_quit());
    assert!(!game.take_quit(), "asked once");
}

/// The key lists of the controls are whole at every text size up to 150 % (`design/ui.md`,
/// the paragraph on a measured bindings row): every action of the engine's own controls,
/// with the driving mode's keys as a window shows them while the player drives, in English
/// and in Dutch, at 100, 125 and 150 % in three window sizes, whatever the scroll. A list of
/// keys that does not fit a row wraps at a key over more lines, as a long label wraps at a
/// word, and the row grows; only at 200 %, beyond the room of the list, is a key list cut,
/// with an ellipsis on its last line. Checked on the placed rows, which are what the picture
/// draws and the window hit-tests.
#[test]
fn the_key_lists_of_the_controls_are_whole_at_every_text_size_up_to_150_percent() {
    use gamecraft_project::Palette;
    use gamecraft_project::menu::ElementKind;
    use gamecraft_render::menu::{EguiMeasure, Measure, place};
    use std::collections::BTreeSet;
    let (mut game, _, _, _) = looting_game();
    gamecraft_engine::controls::install_driving(game.host_mut().controls_mut(), true);
    let measure = EguiMeasure::default();
    let mut keys_wrapped = 0;
    let mut cut_at_200 = 0;
    let mut rows_laid_out = 0;
    for lang in ["en", "nl-BE"] {
        execute(&mut game, "ui.setting", json!({"lang": lang}));
        game.session_mut().ui_open_menu("pause", None).unwrap();
        let view = game.host().menu_view().expect("the pause menu is open");
        let actions = view
            .columns
            .iter()
            .flat_map(|c| c.iter())
            .find(|e| e.kind == ElementKind::Bindings)
            .map(|e| e.rows.clone())
            .expect("the controls");
        assert!(actions.len() >= 66, "{} actions", actions.len());
        let bound = actions.iter().filter(|a| !a.keys.is_empty()).count();
        assert!(bound >= 36, "{bound} actions with keys");
        let not_bound = view.text("menu.not_bound").to_string();
        let keys_of = |action: &gamecraft_project::menu::ElementRow| {
            if action.keys.is_empty() {
                not_bound.clone()
            } else {
                action.keys.join(" / ")
            }
        };
        for size in [[1280.0, 720.0], [640.0, 360.0], [1920.0, 1080.0]] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let theme = gamecraft_render::Theme::new(Palette::Default, scale);
                let mut view = view.clone();
                let mut scroll = 0usize;
                let mut seen = BTreeSet::new();
                loop {
                    view.scroll = scroll as u32;
                    let placed = place(&view, size, &theme, &measure);
                    let controls = placed.element("controls").expect("the controls are drawn");
                    assert!(!controls.rows.is_empty(), "{lang} {size:?} {scale}");
                    for placed_row in &controls.rows {
                        let action = &actions[placed_row.index];
                        seen.insert(action.id.clone());
                        let whole = keys_of(action);
                        let lines = &placed_row.text.keys;
                        assert!(!lines.is_empty(), "{}: no keys", action.id);
                        for line in lines.iter() {
                            assert!(
                                measure.width(&line.text, placed.caps * line.size)
                                    < placed_row.area.w,
                                "{lang} {size:?} {scale} {}: {line:?} runs over the row",
                                action.id
                            );
                        }
                        // A line that ends with the separator goes on with the next key, one
                        // without it with the next word of the same key.
                        let joined = lines
                            .iter()
                            .map(|line| line.text.as_str())
                            .collect::<Vec<&str>>()
                            .join(" ");
                        if scale <= 1.5 {
                            assert_eq!(
                                joined, whole,
                                "{lang} {size:?} {scale} {}: the key list is cut",
                                action.id
                            );
                            assert_eq!(
                                placed_row.text.label, action.text,
                                "{lang} {size:?} {scale} {}: the label is cut",
                                action.id
                            );
                        } else if joined != whole {
                            // At 200 % a cut is on the last line and ends with the ellipsis;
                            // the lines before it are whole keys.
                            cut_at_200 += 1;
                            let last = &lines.last().unwrap().text;
                            assert!(
                                last.ends_with('\u{2026}') && !whole.ends_with('\u{2026}'),
                                "{lang} {size:?} {scale} {}: {lines:?} for {whole:?}",
                                action.id
                            );
                            assert!(
                                lines
                                    .iter()
                                    .take(lines.len() - 1)
                                    .all(|line| !line.text.contains('\u{2026}')),
                                "{lines:?}"
                            );
                        }
                        if lines.len() > 1 {
                            keys_wrapped += 1;
                            // The lines read on as the list does: a line that does not end
                            // with the separator goes on with the next word of its key.
                            let read = joined.trim_end_matches('\u{2026}').trim_end_matches(" /");
                            assert!(
                                whole.starts_with(read),
                                "{lang} {size:?} {scale} {}: {lines:?}",
                                action.id
                            );
                            // The row grew: taller than a row, as tall as its lines.
                            assert!(
                                placed_row.area.h > placed.caps * 1.9 * 1.2,
                                "{:?}",
                                placed_row.area
                            );
                            assert_eq!(
                                placed_row.text.lines(),
                                placed_row.text.label_lines + lines.len()
                            );
                        }
                        // Nothing of the list crosses into the foot.
                        assert!(
                            placed_row.area.y + placed_row.area.h <= placed.refusal.y + 0.01,
                            "{lang} {size:?} {scale} {}: {:?}",
                            action.id,
                            placed_row.area
                        );
                        rows_laid_out += 1;
                    }
                    let first = placed.list.first;
                    if first + placed.list.fits >= placed.list.total {
                        break;
                    }
                    scroll = first + placed.list.fits;
                }
                assert_eq!(
                    seen.len(),
                    actions.len(),
                    "{lang} {size:?} {scale}: the scroll reaches every action"
                );
            }
        }
        // The window's hit test is this layout: at 150 % on a 1280 x 720 picture the rows
        // the window places are the rows the picture draws, keys wrapped and all.
        execute(
            &mut game,
            "ui.setting",
            json!({"lang": lang, "ui_scale": 1.5}),
        );
        let _ = game.menu_frame(1280, 720);
        let window = game.menu_placed().expect("the menu is open");
        let view = game.host().menu_view().expect("the menu is open");
        let picture = place(
            &view,
            [1280.0, 720.0],
            &gamecraft_render::Theme::new(Palette::Default, 1.5),
            &EguiMeasure::default(),
        );
        assert_eq!(window.caps, picture.caps);
        assert_eq!(window.row_lines, picture.row_lines);
        let rows = |placed: &gamecraft_render::menu::Placed| {
            placed
                .rows_of("controls")
                .iter()
                .map(|row| (row.id.clone(), row.area, row.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&window), rows(&picture));
        assert!(
            rows(&window).iter().any(|row| row.2.keys.len() > 1),
            "a key list wraps in the window's layout"
        );
    }
    assert!(rows_laid_out > 1000, "{rows_laid_out} rows laid out");
    assert!(keys_wrapped > 0, "no key list wrapped");
    assert!(cut_at_200 > 0, "at 200 % no key list was cut");
}

/// A menu of a file is clicked the same way as the pause menu: every row sends the `ui.act`
/// its file gives it. The engine's `start` menu: Play closes it; Settings opens the settings
/// menu in its place, whose Back returns to the start menu, and Back again closes it; a line
/// of words takes the click and does nothing.
#[test]
fn the_rows_of_a_menu_send_the_act_their_file_gives() {
    let (mut game, _, _, _) = looting_game();
    game.session_mut().ui_open_menu("start", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.menu, "start");
    assert_eq!(frame.view.screen, "start", "the screen's own id");
    assert_eq!(frame.view.screens, vec!["start".to_string()]);
    let placed = game.menu_placed().unwrap();
    let ids: Vec<&str> = placed.elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(
        ids,
        ["play", "settings", "quit"],
        "the file's items, the foot's last"
    );
    let play = placed.row("play").unwrap().area;
    let answer = answered(game.menu_click(at(play.centre())));
    assert!(!game.menu_open(), "Play closed it: {answer}");
    assert_eq!(answer["open"], json!(false), "{answer}");
    assert_eq!(
        answer["sent"],
        json!([]),
        "nothing is sent: the menu is the window's"
    );
    // Settings opens the settings menu in its place; Back returns to the start menu, and Back
    // again closes it.
    game.session_mut().ui_open_menu("start", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let settings = placed.row("settings").unwrap().area;
    let answer = answered(game.menu_click(at(settings.centre())));
    assert_eq!(answer["menu"], json!("settings"), "{answer}");
    assert_eq!(answer["screen"], json!("settings"));
    assert_eq!(
        answer["sent"],
        json!([]),
        "nothing is sent: the menu is the window's"
    );
    assert_eq!(game.session().open_menu(), Some(("settings", "settings")));
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let back = placed.row("back").unwrap().area;
    let answer = answered(game.menu_click(at(back.centre())));
    assert_eq!(
        answer["menu"],
        json!("start"),
        "where it came from: {answer}"
    );
    let placed = game.menu_placed().unwrap();
    assert!(placed.element("play").is_some());
    let answer = answered(game.menu_click(at(placed.row("play").unwrap().area.centre())));
    assert_eq!(answer["open"], json!(false));
    assert!(!game.menu_open());
    // Escape opens the pause menu, a file like any other, at its screen `pause`.
    escape(&mut game);
    assert_eq!(
        game.session().open_menu(),
        Some(("pause", "pause")),
        "the built-in pause menu, as data"
    );
    let state = game.menu_state();
    assert_eq!(state["menu"], json!("pause"));
    assert_eq!(state["screen"], json!("pause"));
    // A click off every row is nobody's: the menu stays as it is.
    let answer = game.menu_click([2.0, 2.0]);
    assert_eq!(answer, Some(Ok(Value::Null)));
    assert!(game.menu_open());
}

/// A pack's menu saves and loads from its data (`docs/design/save.md`): its Save button is
/// `sim.save` with a slot, the `saves` item under it lists what the host keeps (the quick
/// save is the slot `quick` of the same list), a row of the list loads its slot, and the game
/// goes on under the menu with the saved tick and hash back.
#[test]
fn a_data_menu_saves_and_loads_by_slot_and_the_quick_save_is_a_slot_of_the_same_list() {
    use std::sync::Arc;
    let (mut game, _, _, _) = looting_game();
    let text = json!({"gamecraft_menu": 1, "id": "saves", "screens": [{
        "id": "main", "title": "Saved games", "columns": [{"items": [
            {"kind": "button", "id": "save", "text": "Save in slot 1",
             "act": {"op": "command", "command": "sim.save", "params": {"slot": "1"}}},
            {"kind": "saves", "id": "list", "heading": "Saved games"}
        ]}], "foot": {"refusal": true, "items": []}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "saves.json").unwrap(),
        )],
    );
    game.host_mut().session_mut().set_menus(catalog);
    for _ in 0..10 {
        game.frame(DT);
    }
    let saved = execute(&mut game, "sim.state", json!({}))["hash"].clone();
    game.session_mut().ui_open_menu("saves", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let frame = game.menu_frame(1280, 720).unwrap();
    let list = frame.view.element("list").unwrap();
    assert_eq!(list.rows.len(), 1, "nothing is saved yet: {:?}", list.rows);
    assert_eq!(list.rows[0].id, "none");
    assert_eq!(list.rows[0].text, "No saved games yet");
    // The Save button.
    let placed = game.menu_placed().unwrap();
    let save = placed.row("save").unwrap().area;
    let answer = answered(game.menu_click(at(save.centre())));
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(answer["sent"][0]["params"], json!({"slot": "1"}));
    assert!(answer["refusal"].is_null(), "{answer}");
    // The list shows the slot; the game ran on meanwhile.
    for _ in 0..5 {
        game.frame(DT);
    }
    let frame = game.menu_frame(1280, 720).unwrap();
    let list = frame.view.element("list").unwrap();
    assert_eq!(list.rows.len(), 1, "{:?}", list.rows);
    assert_eq!(list.rows[0].id, "1");
    assert!(
        list.rows[0].text.starts_with("1 — "),
        "{:?}",
        list.rows[0].text
    );
    assert_ne!(execute(&mut game, "sim.state", json!({}))["hash"], saved);
    // A row of the list loads its slot.
    let placed = game.menu_placed().unwrap();
    let row = placed.row("1").unwrap().area;
    let answer = answered(game.menu_click(at(row.centre())));
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"slot": "1"}),
        "{answer}"
    );
    assert_eq!(execute(&mut game, "sim.state", json!({}))["hash"], saved);
    assert!(game.menu_open(), "the menu stays over the game");
    // The quick save (F5) is the slot `quick` of the same list, the newest first; F9 loads it.
    game.input(Input::F5, true);
    game.input(Input::F5, false);
    let saves = execute(&mut game, "sim.saves", json!({}));
    let slots: Vec<&str> = saves["saves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["slot"].as_str().unwrap())
        .collect();
    assert_eq!(slots, ["quick", "1"], "{saves}");
    let frame = game.menu_frame(1280, 720).unwrap();
    let list = frame.view.element("list").unwrap();
    let ids: Vec<&str> = list.rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["quick", "1"]);
    let tick = execute(&mut game, "sim.state", json!({}))["tick"].clone();
    for _ in 0..4 {
        game.frame(DT);
    }
    game.input(Input::F9, true);
    game.input(Input::F9, false);
    let state = execute(&mut game, "sim.state", json!({}));
    assert_eq!(state["tick"], tick, "the quick save loaded");
    assert!(game.menu_open(), "a quick load under the menu keeps it");
    // An empty slot through a button: the refusal is the menu's, and the game is as it was.
    let text = json!({"gamecraft_menu": 1, "id": "saves", "screens": [{
        "id": "main", "title": "Saved games", "columns": [{"items": [
            {"kind": "button", "id": "load", "text": "Load slot 9",
             "act": {"op": "command", "command": "sim.load", "params": {"slot": "9"}}},
            {"kind": "saves", "id": "list"}
        ]}], "foot": {"refusal": true, "items": []}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "saves.json").unwrap(),
        )],
    );
    game.host_mut().session_mut().set_menus(catalog);
    game.session_mut().ui_open_menu("saves", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let load = placed.row("load").unwrap().area;
    let answer = answered(game.menu_click(at(load.centre())));
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    let refusal = answer["refusal"].as_str().unwrap();
    assert!(
        refusal.contains("`slot` is \"9\"") && refusal.contains("`quick`"),
        "{refusal}"
    );
    assert_eq!(execute(&mut game, "sim.state", json!({}))["tick"], tick);
}

/// The wheel scrolls any column that does not fit, as it does the bindings: eight groups of
/// five buttons under a heading each, too tall at 150 % in 1280 x 720. The notches go past every
/// button, the last one reaches the last block, and a notch up comes back; a menu that fits
/// does not move.
#[test]
fn the_wheel_scrolls_a_column_that_does_not_fit_down_to_its_last_block_and_back() {
    use gamecraft_project::menu::Menu;
    use std::sync::Arc;
    let (mut game, _, _, _) = looting_game();
    let items: Vec<String> = (0..40)
        .map(|n| {
            let heading = if n % 5 == 0 {
                format!("\"heading\": \"Group {}\", ", n / 5 + 1)
            } else {
                String::new()
            };
            format!(
                "{{\"kind\": \"button\", \"id\": \"b{n}\", {heading}\"text\": \"Button {n}\", \
                 \"act\": {{\"op\": \"resume\"}}}}"
            )
        })
        .collect();
    let text = format!(
        "{{\"gamecraft_menu\": 1, \"id\": \"long\", \"screens\": [{{\"title\": \"Long\", \
         \"columns\": [{{\"items\": [{}]}}], \"foot\": {{\"refusal\": false, \"items\": []}}}}]}}",
        items.join(", ")
    );
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack("t", &[Arc::new(Menu::parse(&text, "long.json").unwrap())]);
    game.host_mut().session_mut().set_menus(catalog);
    // At 150 % in 1280 x 720 the forty buttons do not fit.
    execute(&mut game, "ui.setting", json!({"ui_scale": 1.5}));
    game.session_mut().ui_open_menu("long", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let first = game.menu_placed().unwrap();
    assert_eq!(first.scroll_max, 7, "eight blocks, one fits from the top");
    assert_eq!(
        first.problems,
        Vec::<String>::new(),
        "all is reached by the wheel"
    );
    let drawn: Vec<String> = first
        .elements
        .iter()
        .filter(|e| e.column.is_some())
        .map(|e| e.id.clone())
        .collect();
    assert!(drawn.len() < 40, "{drawn:?}");
    assert_eq!(game.menu_state()["scroll"], json!(0));
    game.wheel(false);
    let state = game.menu_state();
    let scroll = state["scroll"].as_u64().unwrap();
    assert!(scroll > 0 && scroll <= 3, "{state}");
    let down = game.menu_placed().unwrap();
    let drawn_down: Vec<String> = down
        .elements
        .iter()
        .filter(|e| e.column.is_some())
        .map(|e| e.id.clone())
        .collect();
    assert!(
        drawn_down.last() != drawn.last() && !drawn_down.contains(&"b0".to_string()),
        "{drawn_down:?}"
    );
    // Notches to the end: the last block is in view, and every button was on the way.
    let mut seen: std::collections::BTreeSet<String> =
        drawn.iter().chain(&drawn_down).cloned().collect();
    for _ in 0..40 {
        game.wheel(false);
        let placed = game.menu_placed().unwrap();
        seen.extend(placed.elements.iter().map(|e| e.id.clone()));
    }
    let missed: Vec<String> = (0..40)
        .map(|n| format!("b{n}"))
        .filter(|id| !seen.contains(id))
        .collect();
    assert!(missed.is_empty(), "the wheel went past {missed:?}");
    let end = game.menu_placed().unwrap();
    let drawn_end: Vec<String> = end
        .elements
        .iter()
        .filter(|e| e.column.is_some())
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(drawn_end.last().unwrap(), "b39", "{drawn_end:?}");
    let at_end = game.menu_state()["scroll"].as_u64().unwrap();
    assert_eq!(at_end, end.scroll_max as u64);
    // And back up: the scroll goes down, and the top is reached again.
    game.wheel(true);
    let up = game.menu_state()["scroll"].as_u64().unwrap();
    assert!(up < at_end, "{up}");
    for _ in 0..40 {
        game.wheel(true);
    }
    assert_eq!(game.menu_state()["scroll"], json!(0));
    let top = game.menu_placed().unwrap();
    let drawn_top: Vec<String> = top
        .elements
        .iter()
        .filter(|e| e.column.is_some())
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(drawn_top, drawn);
    // A menu that fits does not move.
    execute(&mut game, "ui.setting", json!({"ui_scale": 1.0}));
    game.session_mut().ui_open_menu("start", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    assert_eq!(game.menu_placed().unwrap().scroll_max, 0);
    game.wheel(false);
    assert_eq!(game.menu_state()["scroll"], json!(0));
}

/// The keys and the pad bring the button they select into view: Spoilbank's job board at 150 %
/// with the third job on hand, whose button lies below the foot. Down to it and up again; the
/// wheel then goes on from what is drawn.
#[test]
fn the_keys_scroll_the_button_they_select_into_view() {
    use gamecraft_project::menu::Menu;
    use std::sync::Arc;
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/spoilbank");
    let text = std::fs::read_to_string(format!("{root}/menus/jobs.json")).unwrap();
    let (mut game, _, _, _) = looting_game();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack("t", &[Arc::new(Menu::parse(&text, "jobs.json").unwrap())]);
    game.host_mut().session_mut().set_menus(catalog);
    let vars = [("phase", 1), ("job", 3), ("filled_m3", 0)].into_iter();
    let done = [("job1_done", 1), ("job2_done", 0), ("job3_done", 0)];
    for (name, value) in vars.chain(done) {
        execute(&mut game, "var.set", json!({"name": name, "value": value}));
    }
    execute(&mut game, "ui.setting", json!({"ui_scale": 1.5}));
    game.session_mut().ui_open_menu("jobs", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let view = game.host_mut().menu_view().unwrap();
    assert!(view.element("quit3").is_some() && placed.element("quit3").is_none());
    let mut seen = Vec::new();
    // Down to the foot, up to the first row again, and once round to the last.
    let down = [Input::ArrowDown; 4].into_iter();
    for key in down.chain([Input::PadDpadUp; 3]).chain([Input::ArrowUp]) {
        assert!(game.menu_nav_key(key, true));
        // As it is drawn, before and after the window's next frame.
        for frame in [false, true] {
            if frame {
                let _ = game.menu_frame(1280, 720);
            }
            let on = game.session().menu_selected().unwrap().element.clone();
            let placed = game.menu_placed().unwrap();
            assert!(placed.row(&on).is_some(), "{on} is not drawn");
            assert!(
                on != "take2" || placed.element("intro").is_some(),
                "the top"
            );
            seen.push(on);
        }
    }
    seen.dedup();
    assert_eq!(
        seen,
        [
            "take2", "quit3", "shop", "back", "shop", "quit3", "take2", "back"
        ]
    );
    // The wheel after the keys: from where the board is drawn, and the selection holds it not.
    game.menu_nav_key(Input::ArrowUp, true);
    game.menu_nav_key(Input::ArrowUp, true);
    let drawn = game.menu_placed().unwrap();
    assert!(drawn.element("quit3").is_some() && drawn.scroll > 0);
    let selected = game.session().menu_selected().cloned();
    assert_eq!(selected.as_ref().unwrap().element, "quit3");
    game.wheel(true);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    assert_eq!(placed.scroll, 0);
    assert!(placed.element("quit3").is_none() && placed.element("intro").is_some());
    assert_eq!(game.session().menu_selected().cloned(), selected);
    game.wheel(false);
    assert!(game.menu_placed().unwrap().element("quit3").is_some());
}

/// The window finds the ground under a character's foot as the engine's queries do
/// ([`crate::game::ground_under`], for [`Game::feet_ground`]): the slope's height and normal
/// under the ankle, the top of a step the foot is below, nothing inside a solid, the ground
/// through a shape that is not solid, the ground through a body the character's collision
/// layers let it walk through (and the body's top when they do not), nothing within a metre
/// of the ground, and nothing without a terrain.
#[test]
fn the_window_finds_the_ground_under_a_foot() {
    use crate::game::ground_under;
    use gamecraft_render::foot_ik::GroundUnderFoot;
    use gamecraft_world::layers::LayerTable;
    use gamecraft_world::{Body, Collision, HeightField, Layers, Shape, ShapeKind};

    fn under(
        world: &World,
        stander: EntityId,
        heights: Option<&HeightField>,
        x: f64,
        y: f64,
        z: f64,
    ) -> Option<GroundUnderFoot> {
        let layers = LayerTable::of(world);
        let ankles = [[x as f32, y as f32, z as f32]];
        let e = world.entity(stander).unwrap();
        let by_walk = ground_under(world, heights, None, &layers, e, &ankles);
        // Through the index, as the window asks (`Game::feet_ground`): the same ground.
        let index = gamecraft_sim::SpatialIndex::build(world);
        let by_index = ground_under(world, heights, Some(&index), &layers, e, &ankles);
        assert_eq!(by_index, by_walk, "the foot at {x}, {y}, {z}");
        by_walk.feet.into_iter().next()?
    }

    let slope = 20.0_f64.to_radians();
    let (tan, s, c) = (slope.tan(), slope.sin(), slope.cos());
    let half = 32.0;
    let sloped = Terrain::new(
        2.0 * half,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![-half * tan, half * tan, -half * tan, half * tan].into(),
        },
    );
    let sloped_heights: HeightField = sloped.build().unwrap();
    let flat = Terrain::new(64.0, 1.0, TerrainSource::Flat { height_m: 0.0 });
    let flat_heights: HeightField = flat.build().unwrap();
    let mut world = World::new("feet", 1);
    world.terrain = Some(sloped);
    world.physics = Some(Layers::of(&["ghost"]));
    // The stander collides with the default layer only.
    let stander = world
        .add_entity(EntityDraft {
            name: "Stander".into(),
            position: [0.0; 3],
            components: vec![
                Component::Character(Character::default()),
                Component::Collision(Collision {
                    layer: None,
                    collides_with: Some(vec!["default".to_string()]),
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    for (name, position, size, solid) in [
        ("step", [0.3, 0.0, 0.0], [0.6, 0.3, 0.6], true),
        ("wall", [-2.0, 0.0, 0.0], [0.6, 2.0, 0.6], true),
        ("curtain", [3.0, 0.5, 0.0], [0.6, 1.0, 0.6], false),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position,
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    solid,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let ankle = 0.079_f64;

    // Across the slope (a metre to the side of the step and the wall): the left foot
    // downhill, the right foot uphill; the slope's height under each, over the entity's
    // position (the origin), and its normal.
    for (x, sign) in [(-0.208, -1.0), (0.208, 1.0)] {
        let found = under(&world, stander, Some(&sloped_heights), x, ankle, 1.0)
            .expect("the slope under the foot");
        assert!(
            (f64::from(found.height_m) - x * tan).abs() < 1e-3,
            "{found:?}"
        );
        assert!(f64::from(found.height_m) * sign > 0.0, "{found:?}");
        let n = found.normal.map(f64::from);
        assert!(
            (n[0] + s).abs() < 1e-5 && (n[1] - c).abs() < 1e-5 && n[2].abs() < 1e-5,
            "{found:?}"
        );
    }

    // On flat ground with the step, the wall and the curtain: the ray starts a step's height
    // over the ankle, so a foot below the top of the step finds it.
    world.terrain = Some(flat);
    let flat = Some(&flat_heights);
    let top = under(&world, stander, flat, 0.208, ankle, -0.004);
    assert_eq!(top.map(|g| g.height_m), Some(0.3), "the top of the step");
    assert_eq!(top.map(|g| g.normal), Some([0.0, 1.0, 0.0]));
    let level = |at: Option<GroundUnderFoot>| at.map(|g| f64::from(g.height_m));
    assert!(
        level(under(&world, stander, flat, -0.208, ankle, -0.004)).is_some_and(|h| h.abs() < 1e-6)
    );
    // Inside the wall: the ray starts inside the solid, a hit at no distance: nothing.
    let inside = under(&world, stander, flat, -2.0, ankle, 0.0);
    assert!(inside.is_none(), "{inside:?}");
    // Through the curtain, which is not solid: the ground below it.
    let through = under(&world, stander, flat, 3.0, ankle, 0.0);
    assert!(
        level(through).is_some_and(|h| h.abs() < 1e-6),
        "{through:?}"
    );
    // A crate that is a body: its top under a foot above it where the character meets it,
    // and the ground under a foot inside it where the collision layers let the character
    // walk through it (what its collisions pass over, as its walk does); a character on
    // every layer, with its foot inside the crate it meets, finds nothing: the ray started
    // inside a solid.
    for (name, x, layer) in [("crate", 6.0, None), ("ghost crate", 9.0, Some("ghost"))] {
        let mut components = vec![
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [1.0, 1.0, 1.0],
                ..Shape::default()
            }),
            Component::Body(Body::default()),
        ];
        if let Some(layer) = layer {
            components.push(Component::Collision(Collision::on(layer)));
        }
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 0.0],
                components,
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let over = |h: f64| h + 1.0;
    let crate_top = under(&world, stander, flat, 6.0, over(ankle), 0.0);
    assert_eq!(crate_top.map(|g| g.height_m), Some(1.0), "the crate's top");
    let walked_through = under(&world, stander, flat, 9.0, ankle, 0.0);
    assert!(
        level(walked_through).is_some_and(|h| h.abs() < 1e-6),
        "through the ghost crate: {walked_through:?}"
    );
    let everyone = world
        .add_entity(EntityDraft {
            name: "Everyone".into(),
            position: [9.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let inside = under(&world, everyone, flat, 9.0, ankle, 0.0);
    assert!(inside.is_none(), "{inside:?}");
    let on_it = under(&world, everyone, flat, 9.0, over(ankle), 0.0);
    assert_eq!(on_it.map(|g| g.height_m), Some(1.0));
    // Far above the ground: nothing within the reach.
    let far = under(&world, stander, flat, 0.0, 2.0, 0.0);
    assert!(far.is_none(), "{far:?}");
    // Without the terrain there is nothing under the flat ground.
    let none = under(&world, stander, None, -0.208, ankle, -0.004);
    assert!(none.is_none(), "{none:?}");
    // Both feet at once: one entry per ankle, in order (the step's top, then the ground).
    let layers = LayerTable::of(&world);
    let both = ground_under(
        &world,
        flat,
        None,
        &layers,
        world.entity(stander).unwrap(),
        &[
            [0.208, ankle as f32, -0.004],
            [-0.208, ankle as f32, -0.004],
        ],
    );
    assert_eq!(both.feet.len(), 2, "{both:?}");
    assert!(
        (both.feet[0].unwrap().height_m - 0.3).abs() < 1e-6,
        "{both:?}"
    );
    assert!(both.feet[1].unwrap().height_m.abs() < 1e-6, "{both:?}");
}

#[test]
fn the_quick_save_keys_restore_the_saved_tick_and_hash() {
    let mut game = Game::new(example_world());
    let player = game.player().unwrap();
    game.input(Input::KeyW, true);
    for _ in 0..4 {
        assert_eq!(game.frame(DT), 1);
    }
    let saved = game.session().live().unwrap().state_hash();
    game.input(Input::F5, true);
    game.input(Input::F5, false);

    game.input(Input::KeyW, false);
    for _ in 0..3 {
        assert_eq!(game.frame(DT), 1);
    }
    assert_eq!(game.session().live().unwrap().tick(), 7);

    game.input(Input::F9, true);
    game.input(Input::F9, false);
    let sim = game.session().live().unwrap();
    assert_eq!(sim.tick(), 4);
    assert_eq!(sim.state_hash(), saved);
    assert_eq!(sim.input(player).unwrap().forward, 1.0);

    assert_eq!(game.frame(DT), 1);
    let sim = game.session().live().unwrap();
    assert_eq!(sim.tick(), 5);
    assert_eq!(sim.input(player).unwrap().forward, 0.0);

    // A slow load can leave a gap longer than the notice's duration before the first redraw.
    let loaded_notice = |game: &mut Game| {
        game.hud_frame().is_some_and(|frame| {
            frame
                .shown
                .iter()
                .any(|widget| widget.drawn && widget.text.as_deref() == Some("Loaded at tick 4"))
        })
    };
    game.frame(4.0);
    assert!(
        loaded_notice(&mut game),
        "the first redraw shows the notice"
    );
    game.frame(4.0);
    assert!(
        !loaded_notice(&mut game),
        "the notice expires after display"
    );
}

/// The records of the player's runs are kept beside the saves of the world
/// (`docs/design/records.md`): a `record.set` while playing is `records.json` in the save
/// root by the next frame, the next window on the same data folder starts with it, and the
/// state hash of a run does not move for it.
#[test]
fn records_are_kept_beside_the_saves_and_read_by_the_next_window() {
    use gamecraft_automation::records::{RECORDS_FILE, parse_records};

    let data =
        std::env::temp_dir().join(format!("gamecraft-window-records-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut game = Game::new(example_world());
    game.persist_settings(true);
    game.host_mut().set_data_dir(data.clone());
    game.input(Input::KeyW, true);
    for _ in 0..4 {
        assert_eq!(game.frame(DT), 1);
    }
    let set = game
        .host_mut()
        .execute(
            "record.set",
            &json!({"name": "best_s", "value": 83.5, "keep": "min"}),
        )
        .unwrap();
    assert_eq!(set["kept"], json!(true), "{set}");
    assert!(
        !game
            .host()
            .save_root()
            .unwrap()
            .join(RECORDS_FILE)
            .is_file()
    );
    game.frame(DT);
    let root = game.host().save_root().unwrap();
    let kept = std::fs::read_to_string(root.join(RECORDS_FILE))
        .unwrap_or_else(|e| panic!("{}: {e}", root.join(RECORDS_FILE).display()));
    let records = parse_records(&kept).unwrap();
    assert_eq!(records.get("best_s"), Some(&83.5));
    // An offer that changes nothing and a frame that changes nothing write nothing.
    let before = std::fs::metadata(root.join(RECORDS_FILE))
        .unwrap()
        .modified()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    game.host_mut()
        .execute(
            "record.set",
            &json!({"name": "best_s", "value": 90.0, "keep": "min"}),
        )
        .unwrap();
    game.frame(DT);
    let after = std::fs::metadata(root.join(RECORDS_FILE))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after, "the file was not written again");
    // The run's hash is the same as a run of a window that never heard of the record.
    game.input(Input::KeyW, false);
    for _ in 0..4 {
        game.frame(DT);
    }
    let with = game.session().live().unwrap().state_hash();
    drop(game);
    let mut fresh = Game::new(example_world());
    // The same run: six frames with the key held, four without.
    fresh.input(Input::KeyW, true);
    for _ in 0..6 {
        fresh.frame(DT);
    }
    fresh.input(Input::KeyW, false);
    for _ in 0..4 {
        fresh.frame(DT);
    }
    assert_eq!(fresh.session().live().unwrap().state_hash(), with);
    // The next window on the same data folder starts with the record.
    let mut next = Game::new(example_world());
    next.persist_settings(true);
    next.host_mut().set_data_dir(data.clone());
    assert_eq!(next.session().record_value("best_s"), None);
    next.frame(DT);
    assert_eq!(next.session().record_value("best_s"), Some(83.5));
    // With no record left the file goes.
    next.host_mut()
        .execute("record.remove", &json!({"name": "best_s"}))
        .unwrap();
    next.frame(DT);
    assert!(
        !next
            .host()
            .save_root()
            .unwrap()
            .join(RECORDS_FILE)
            .is_file()
    );
    let _ = std::fs::remove_dir_all(&data);
}

/// With quick saves kept, as the app keeps them, F5 writes the slot `quick` in the save root
/// (`quick.json`) and F9 reads it from there: the file `sim.saves` lists with the root, that
/// `sim.load` with a path loads as well, so the command line and an agent find the person's
/// quick save. Without one the window says so in its own words.
#[test]
fn a_kept_quick_save_is_a_file_in_the_save_root() {
    let data =
        std::env::temp_dir().join(format!("gamecraft-window-kept-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut game = Game::new(example_world());
    // The data folder is named after the window was made, as a portable install may: the
    // store follows it.
    game.persist_quick_saves();
    game.host_mut().set_data_dir(data.clone());
    game.input(Input::KeyW, true);
    for _ in 0..4 {
        assert_eq!(game.frame(DT), 1);
    }

    // Nothing kept yet: F9 changes nothing and the notice says why.
    game.input(Input::F9, true);
    game.input(Input::F9, false);
    assert_eq!(game.session().live().unwrap().tick(), 4);
    let notice = |game: &mut Game, text: &str| {
        game.hud_frame().is_some_and(|frame| {
            frame
                .shown
                .iter()
                .any(|widget| widget.drawn && widget.text.as_deref() == Some(text))
        })
    };
    game.frame(DT);
    assert!(
        notice(&mut game, "Quick load failed"),
        "no quick save yet: the notice says it"
    );

    let saved = game.session().live().unwrap().state_hash();
    let saved_tick = game.session().live().unwrap().tick();
    game.input(Input::F5, true);
    game.input(Input::F5, false);
    let root = game.host().save_root().unwrap();
    assert_eq!(
        root,
        gamecraft_automation::saves::user_root(&data, &game.host().save_key())
    );
    assert!(root.join("quick.json").is_file(), "{}", root.display());
    game.input(Input::KeyW, false);
    for _ in 0..3 {
        assert_eq!(game.frame(DT), 1);
    }
    assert_eq!(
        game.session().live().unwrap().tick(),
        saved_tick + 3,
        "play went on past the save"
    );
    game.input(Input::F9, true);
    game.input(Input::F9, false);
    let sim = game.session().live().unwrap();
    assert_eq!(sim.tick(), saved_tick);
    assert_eq!(sim.state_hash(), saved);

    // The same file to the host: listed with the root it lies in, and loaded by its path as
    // by its slot.
    let listed = game.host_mut().execute("sim.saves", &json!({})).unwrap();
    assert_eq!(listed["root"], json!(root), "{listed}");
    assert_eq!(listed["saves"][0]["slot"], "quick", "{listed}");
    for _ in 0..2 {
        assert_eq!(game.frame(DT), 1);
    }
    let loaded = game
        .host_mut()
        .execute("sim.load", &json!({"path": "quick.json"}))
        .unwrap();
    assert_eq!(loaded["tick"], saved_tick);
    assert_eq!(game.session().live().unwrap().state_hash(), saved);
    let _ = std::fs::remove_dir_all(&data);
}

/// A game from a bundle keeps its saves under the user's data folder by its root pack's id
/// (a project) or by the game's name and its world file (a file), never in the bundle: an
/// AppImage is mounted read-only, at another path at every start.
#[test]
fn a_bundled_game_saves_under_the_user_s_data_folder() {
    let project = cell_project("bundle-saves", false);
    let tmp = project.parent().unwrap().to_path_buf();
    let marker = tmp.join(crate::bundled::MARKER);
    std::fs::write(
        &marker,
        r#"{"gamecraft_game": 1, "name": "Town", "project": "town"}"#,
    )
    .unwrap();
    let game_doc = crate::bundled::Game::parse(
        &std::fs::read_to_string(&marker).unwrap(),
        "game.gamecraft.json",
    )
    .unwrap();
    let game = Game::from_bundle(&marker, &game_doc, &play()).unwrap();
    assert!(game.session().is_playing());
    let root = game.host().save_root().unwrap();
    assert!(
        root.ends_with("gamecraft/saves/games/town/main"),
        "{}",
        root.display()
    );
    assert!(
        !root.starts_with(&tmp),
        "not in the bundle: {}",
        root.display()
    );

    // A world file's bundle: by the game's name and the file's.
    let mut writer = gamecraft_automation::Host::new(
        gamecraft_engine::example_world(),
        gamecraft_automation::Access {
            write_root: Some(tmp.clone()),
            ..Default::default()
        },
    );
    writer
        .execute("file.save", &json!({"path": "town.gamecraft"}))
        .unwrap();
    assert!(tmp.join("town.gamecraft").is_file());
    let marker = tmp.join("file.gamecraft.json");
    std::fs::write(
        &marker,
        r#"{"gamecraft_game": 1, "name": "Town", "file": "town.gamecraft"}"#,
    )
    .unwrap();
    let game_doc = crate::bundled::Game::parse(
        &std::fs::read_to_string(&marker).unwrap(),
        "file.gamecraft.json",
    )
    .unwrap();
    let game = Game::from_bundle(&marker, &game_doc, &play()).unwrap();
    let root = game.host().save_root().unwrap();
    assert!(
        root.ends_with(format!(
            "gamecraft/saves/games/{}/town",
            gamecraft_automation::save_key(&["game", "Town"])
        )),
        "{}",
        root.display()
    );
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_control_load_rebuilds_the_windows_presentation() {
    let mut game = Game::new(example_world());
    let initial_view = game.view();
    let save = game.session_mut().run("sim.save", &json!({})).unwrap();
    game.input(Input::F1, true);
    game.input(Input::F1, false);
    assert_ne!(game.view(), initial_view);
    assert_eq!(game.frame(DT), 1);

    let load = json!({
        "id": 1,
        "method": "engine.execute",
        "params": {"command": "sim.load", "params": {"save": save}},
    });
    let answer: Value = serde_json::from_str(&game.control(&load.to_string()).unwrap()).unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(game.view(), initial_view);
    assert_eq!(game.time_s(), 0.0);
}

/// F9 under the pause menu loads the quick save: the menu stays (the world runs on under it,
/// the character stands still as under any menu), and Resume closes it as always. While the
/// menu waits for the key of a rebind, F9 is the rebind's: refused there, as it is
/// `quick_load`'s key, and no quick load.
#[test]
fn a_quick_load_under_the_pause_menu_keeps_the_menu() {
    let mut game = Game::new(example_world());
    game.input(Input::KeyW, true);
    for _ in 0..4 {
        assert_eq!(game.frame(DT), 1);
    }
    game.input(Input::F5, true);
    game.input(Input::F5, false);
    let saved = game.session().live().unwrap().state_hash();
    game.input(Input::KeyW, false);
    for _ in 0..3 {
        assert_eq!(game.frame(DT), 1);
    }
    assert_eq!(game.session().live().unwrap().tick(), 7);
    // The pause menu: F9 under it loads, and the menu is still the pause menu.
    escape(&mut game);
    assert!(game.menu_open());
    assert_eq!(game.session().open_menu(), Some(("pause", "pause")));
    game.input(Input::F9, true);
    game.input(Input::F9, false);
    let sim = game.session().live().unwrap();
    assert_eq!(sim.tick(), 4);
    assert_eq!(sim.state_hash(), saved);
    assert!(game.menu_open(), "the menu stays over the loaded world");
    assert_eq!(game.session().open_menu(), Some(("pause", "pause")));
    assert!(!game.is_paused(), "a load plays, as a start does");
    // The world runs on under the menu, and the character stands still: the loaded input
    // (W held at the save) gives way to the menu's stillness on the next frame.
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(0.0));
    assert_eq!(game.session().live().unwrap().tick(), 5);
    // The menu still works: Resume closes it, and W walks again.
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let resume = placed.row("resume").unwrap().area;
    let answer = answered(game.menu_click(at(resume.centre())));
    assert!(!game.menu_open(), "{answer}");
    game.frame(DT);
    game.input(Input::KeyW, true);
    game.frame(DT);
    assert_eq!(stored_input(&mut game)["forward"], json!(1.0));
    game.input(Input::KeyW, false);
    game.frame(DT);
    // While a rebind waits for its key, F9 is the rebind's: it is `quick_load`'s key, so the
    // menu asks what to do with it, and nothing is loaded.
    escape(&mut game);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let run = placed
        .rows_of("controls")
        .iter()
        .find(|row| row.id == "run")
        .unwrap()
        .area;
    let _ = game.menu_click(at(run.centre()));
    assert_eq!(game.menu_rebinding().as_deref(), Some("run"));
    let tick = game.session().live().unwrap().tick();
    game.input(Input::F9, true);
    game.input(Input::F9, false);
    assert_eq!(game.session().live().unwrap().tick(), tick, "no quick load");
    let state = game.menu_state();
    let asked = &state["confirm"]["clash"];
    assert_eq!(asked["action"], json!("run"), "{state}");
    assert_eq!(asked["with"], json!(["quick_load"]), "{state}");
    // Its third button takes the key off the other action: from then on it runs, and loads
    // nothing.
    let dialog = game.menu_placed().unwrap();
    click(&mut game, dialog.row("confirm_only").unwrap().area.centre());
    assert_eq!(game.menu_state()["confirm"], json!(null));
    assert_eq!(game.menu_rebinding(), None);
    assert!(game.host().controls().conflicts().is_empty());
    let keys = |game: &Game, id: &str| {
        let listed = game.host().controls().listed();
        let of_id = listed.into_iter().filter(|l| l.action.id == id);
        let bound = of_id.flat_map(|l| l.bindings);
        bound.map(|(b, _)| b.input).collect::<Vec<_>>()
    };
    // F9 runs, beside the pad's left thumb (a pick leaves the other device's keys,
    // 2026-12-27), and loads nothing.
    assert_eq!(keys(&game, "run"), [Input::F9, Input::PadLeftThumb]);
    assert!(!keys(&game, "quick_load").contains(&Input::F9));
    assert!(game.menu_open());
}

// ---- driving: the seat's controls, the view that turns with it, a camera per seat ----
use gamecraft_engine::controls::DRIVING_MODE;
use gamecraft_math::wrap_deg;

/// A flat world with a vehicle of one driver's seat at (0, 20), facing north, its `camera` the
/// seat's block when `camera` is given, and a character beside the seat.
fn car_world(camera: Option<Value>) -> World {
    car_world_seats(camera, Vec::new())
}

/// [`car_world`] with more seats after the driver's.
fn car_world_seats(camera: Option<Value>, more: Vec<Value>) -> World {
    let mut session = gamecraft_engine::Session::new(World::new("driving", 9));
    let mut run = |command: &str, params: Value| {
        session
            .run(command, &params)
            .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
    };
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    let mut seat = json!({
        "id": "driver", "role": "driver",
        "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]
    });
    if let Some(camera) = camera {
        seat["camera"] = camera;
    }
    let mut seats = vec![seat];
    seats.extend(more);
    run(
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "engine_force_n": 4000, "drag": 40, "seats": seats,
             "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true},
                {"position": [0.8, 0.0, -1.3], "steer": true},
                {"position": [-0.8, 0.0, 1.3], "drive": true},
                {"position": [0.8, 0.0, 1.3], "drive": true}
             ]}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 19.5], "components": [{"type": "character"}]}),
    );
    session.current_world().clone()
}

/// The player's block in `sim.state`'s characters.
fn seated(game: &mut Game) -> Value {
    let player = game.player().unwrap();
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(player.0))
        .map(|c| c["seated"].clone())
        .unwrap_or(Value::Null)
}

fn car_speed(game: &mut Game) -> f64 {
    game.session_mut()
        .run("vehicle.inspect", &json!({"entity": "Car"}))
        .unwrap()["speed_mps"]
        .as_f64()
        .unwrap()
}

/// The car's heading as the simulation reports it, `rotation_y_deg` of its body.
fn car_yaw(game: &mut Game) -> f64 {
    game.session_mut().run("sim.state", &json!({})).unwrap()["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|body| body["name"] == json!("Car"))
        .unwrap()["rotation_y_deg"]
        .as_f64()
        .unwrap()
}

#[test]
fn a_seated_driver_drives_with_the_walking_keys_and_the_view_turns_with_the_seat() {
    let mut game = Game::open(
        car_world(None),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    // On foot: no mode, the walking keys walk, and nothing of the vehicle's shares is sent.
    assert!(game.host().controls().mode(DRIVING_MODE).is_none());
    assert!(!game.controls().driving());
    assert!(seated(&mut game).is_null());
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    game.frame(DT);
    assert_eq!(
        seated(&mut game)["seat"],
        "driver",
        "the window's own character got in"
    );
    assert!(game.controls().driving());
    assert!(
        game.host().controls().mode(DRIVING_MODE).is_some(),
        "the driving layer is in the host's map"
    );
    let shares = |game: &mut Game| {
        let s = seated(game);
        (
            s["throttle"].as_f64().unwrap(),
            s["steer"].as_f64().unwrap(),
            s["brake"].as_f64().unwrap(),
        )
    };
    assert_eq!(
        shares(&mut game),
        (0.0, 0.0, 0.0),
        "zeros go with every record"
    );
    // The walking keys drive: W the engine, A steers left (+1), Space the handbrake (not the
    // brake).
    game.input(Input::KeyW, true);
    game.frame(DT);
    assert_eq!(shares(&mut game), (1.0, 0.0, 0.0));
    game.input(Input::KeyA, true);
    game.frame(DT);
    assert_eq!(shares(&mut game), (1.0, 1.0, 0.0));
    game.input(Input::Space, true);
    game.frame(DT);
    assert_eq!(shares(&mut game), (1.0, 1.0, 0.0), "Space is not the brake");
    assert_eq!(
        seated(&mut game)["handbrake"],
        1.0,
        "Space is the handbrake"
    );
    game.input(Input::KeyA, false);
    game.input(Input::Space, false);
    game.frame(DT);
    assert_eq!(shares(&mut game), (1.0, 0.0, 0.0), "let go: back to rest");
    // S is the back pedal: the brake and, together with it, a reverse throttle. The
    // simulation keeps the brake above 0.5 m/s and lets the throttle have its way once the
    // vehicle is all but stopped.
    game.input(Input::KeyW, false);
    game.input(Input::KeyS, true);
    game.frame(DT);
    assert_eq!(shares(&mut game), (-1.0, 0.0, 1.0), "the back pedal");
    game.input(Input::KeyS, false);
    game.frame(DT);
    assert_eq!(shares(&mut game), (0.0, 0.0, 0.0));
    // The car moves under W.
    game.input(Input::KeyW, true);
    for _ in 0..120 {
        game.frame(DT);
    }
    game.input(Input::KeyW, false);
    game.frame(DT);
    assert!(car_speed(&mut game) > 2.0, "driven by the window's keys");
    // The view turns with the seat: the body's facing follows it, and the mouse turns the
    // head apart from it, as far round as it likes; the tilt stays the aim's.
    let (body, head) = (game.controls().yaw_deg(), game.controls().head_yaw_deg());
    game.look(-100.0, -50.0);
    let c = game.controls();
    assert!(
        close(c.yaw_deg(), body, 1e-9),
        "the body faces where the seat does"
    );
    assert!(
        close(c.head_yaw_deg(), wrap_deg(head + 12.0), 1e-9),
        "{}",
        c.head_yaw_deg()
    );
    assert!(close(c.view_yaw_deg(), wrap_deg(body + 12.0), 1e-9));
    // A frame keeps the body at the seat's facing: the body turns with the frame only as far
    // as the car itself did under its tyres. A steered start leaves the car a hair of a yaw
    // (a hundred-millionth of a degree a frame here), and the view may read the body a tick
    // apart from this reading: a millionth of a degree is the mouse's twelve not leaking into
    // the body, to any eye.
    let facing = car_yaw(&mut game);
    game.frame(DT);
    let turned = wrap_deg(car_yaw(&mut game) - facing);
    assert!(
        close(wrap_deg(game.controls().yaw_deg() - body), turned, 1e-6),
        "a frame keeps the body at the seat's facing: the body turned {} for the car's {turned}",
        wrap_deg(game.controls().yaw_deg() - body)
    );
    // F gets out (it is `interact`, as E is): the mode goes off, the three are let go, and on
    // foot W walks.
    game.input(Input::KeyF, true);
    game.frame(DT);
    game.input(Input::KeyF, false);
    game.frame(DT);
    assert!(seated(&mut game).is_null());
    assert!(!game.controls().driving());
    assert!(!game.controls().seated());
    assert!(game.host().controls().mode(DRIVING_MODE).is_none());
    game.input(Input::KeyW, true);
    game.frame(DT);
    let stored = stored_input(&mut game);
    assert_eq!(stored["forward"], 1.0);
    assert!(stored.get("throttle").is_none());
    game.input(Input::KeyW, false);
}

#[test]
fn f_takes_the_nearest_free_seat_with_a_door_r_and_t_change_seats_and_f_gets_out_by_the_door() {
    // The driver's and the passenger's seats have doors; the gunner's on the roof has none and
    // is reached from inside.
    let mut world = car_world_seats(
        None,
        vec![
            json!({"id": "passenger", "position": [0.4, 0.1, -0.5], "exit": [1.6, 0.0, -0.5]}),
            json!({"id": "gunner", "role": "gunner", "position": [0.0, 1.3, 0.6],
                   "exit": [0.0, 1.3, 0.6], "door": false}),
        ],
    );
    // The character stands beside the driver's door, clear of the body, and faces the
    // vehicle, as one does walking up to it.
    {
        // The character is the world's second entity, after the vehicle.
        let entity = world.entity_mut(EntityId(2)).unwrap();
        assert!(entity.character().is_some(), "the character");
        entity.position[0] = -1.5;
        entity.position[2] = 19.8;
        entity.rotation_y_deg = 270.0;
    }
    let mut game = Game::open(world, &play()).unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    let player = game.player().unwrap();
    let stands = |game: &mut Game| {
        game.session()
            .current_world()
            .entity(player)
            .unwrap()
            .position
    };
    game.input(Input::KeyF, true);
    game.frame(DT);
    game.input(Input::KeyF, false);
    game.frame(DT);
    assert_eq!(
        seated(&mut game)["seat"],
        "driver",
        "the nearest seat with a door"
    );
    assert!(game.controls().driving() && game.controls().seated());
    // R: the next free seat, the passenger's: not driving, but seated, and the seat buttons
    // go with the record.
    game.input(Input::KeyR, true);
    game.frame(DT);
    assert_eq!(seated(&mut game)["seat"], "passenger");
    assert!(!game.controls().driving() && game.controls().seated());
    assert!(
        game.host().controls().mode(DRIVING_MODE).is_some(),
        "the driving mode's layer stays in while the character sits in any seat"
    );
    assert_eq!(stored_input(&mut game)["seat_next"], true);
    // R again: the gunner's, reached from inside.
    game.input(Input::KeyR, false);
    game.frame(DT);
    game.input(Input::KeyR, true);
    game.frame(DT);
    assert_eq!(seated(&mut game)["seat"], "gunner");
    assert_eq!(seated(&mut game)["role"], "gunner");
    // T twice: back over the passenger's to the driver's.
    game.input(Input::KeyR, false);
    game.input(Input::KeyT, true);
    game.frame(DT);
    assert_eq!(seated(&mut game)["seat"], "passenger");
    game.input(Input::KeyT, false);
    game.frame(DT);
    game.input(Input::KeyT, true);
    game.frame(DT);
    assert_eq!(seated(&mut game)["seat"], "driver");
    game.input(Input::KeyT, false);
    // F: out by the driver's door, on its side.
    game.frame(DT);
    game.input(Input::KeyF, true);
    game.frame(DT);
    game.input(Input::KeyF, false);
    game.frame(DT);
    assert!(seated(&mut game).is_null());
    let after = stands(&mut game);
    assert!(
        after[0] < -1.0 && after[0] > -2.0 && (after[2] - 19.5).abs() < 0.6,
        "out on the side of the seat's door, by the vehicle's front left: {after:?}"
    );
    // A seat without a door is not entered from outside, even named: another character by
    // the vehicle is told so, with the seats that have one.
    game.session_mut()
        .run(
            "entity.add",
            &json!({"name": "Other", "at": [1.6, 20.6], "components": [{"type": "character"}]}),
        )
        .unwrap();
    let refused = game
        .session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Other", "vehicle": "Car", "seat": "gunner"}),
        )
        .unwrap_err();
    assert!(refused.to_string().contains("has no door"), "{refused}");
}

/// The shots of the mount a gunner serves are told as the mount's, and its rounds are drawn
/// where they fly in the first person too, not from the muzzle of what the gunner holds.
#[test]
fn a_mount_s_shots_are_the_mount_s_and_its_rounds_fly_from_its_own_muzzle() {
    let world = car_world_seats(
        None,
        vec![
            json!({"id": "gunner", "role": "gunner", "position": [0.0, 1.3, 0.6],
                   "exit": [0.0, 1.3, 0.6],
                   "mount": {"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 1.8, 0.2],
                             "muzzle": [0.0, 1.8, -0.9],
                             "launcher": {"muzzle_velocity_mps": 100, "dispersion_mrad": 0}}}),
        ],
    );
    let mut game = Game::open(world, &play()).unwrap();
    if game.view() != ViewMode::FirstPerson {
        game.key(Key::ToggleView, true);
        game.key(Key::ToggleView, false);
    }
    for _ in 0..10 {
        game.frame(DT);
    }
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car", "seat": "gunner"}),
        )
        .unwrap();
    game.frame(DT);
    assert_eq!(seated(&mut game)["active_weapon"], "mount");
    assert!(game.take_shots().is_empty(), "nothing before a shot");
    game.fire(true);
    for _ in 0..30 {
        game.frame(DT);
        let effects = game.effects();
        if effects.own_tracers.is_empty() && effects.tracers.is_empty() {
            continue;
        }
        let shots = game.take_shots();
        assert!(
            !shots.is_empty() && shots.iter().all(|s| s.mount),
            "{shots:?}"
        );
        assert!(effects.own_tracers.is_empty(), "{effects:?}");
        return;
    }
    panic!("the mount fired nothing: {}", seated(&mut game));
}

#[test]
fn the_driving_layer_binds_the_walking_keys_only_while_the_character_drives() {
    let mut map = ActionMap::defaults();
    // Unbound by default: a listing says so, and nothing of them is in a record on foot.
    assert!(
        gamecraft_engine::controls::action_of("throttle").is_some_and(|a| a.defaults.is_empty())
    );
    assert!(
        map.bindings("throttle")
            .is_none_or(|(list, _)| list.is_empty())
    );
    let mut c = Controls::with_map(0.0, Arc::new(map.clone()));
    c.input(Input::KeyW, true);
    assert!((c.record().throttle, c.record().driving) == (0.0, false));
    assert!(
        !c.record()
            .params(EntityId(1))
            .as_object()
            .unwrap()
            .contains_key("throttle")
    );
    gamecraft_engine::controls::install_driving(&mut map, true);
    let layer = map.mode(DRIVING_MODE).expect("the mode's layer");
    // The back pedal with the layer alone: S is the brake and, with it, a reverse throttle; W
    // and S together give no throttle and the brake.
    {
        let mut c = Controls::with_map(0.0, Arc::new(map.clone()));
        c.set_driving(true, 0.0);
        c.input(Input::KeyS, true);
        assert_eq!(
            (c.record().throttle, c.record().brake),
            (-1.0, 1.0),
            "S alone"
        );
        c.input(Input::KeyW, true);
        assert_eq!(
            (c.record().throttle, c.record().brake),
            (0.0, 1.0),
            "W and S together: no throttle, the brake"
        );
    }
    assert_eq!(layer.get("throttle").unwrap().len(), 4);
    assert_eq!(
        layer.get("brake").unwrap().len(),
        3,
        "S, the stick back, the south button"
    );
    assert_eq!(
        layer.get("handbrake").unwrap().len(),
        2,
        "Space and the right stick pressed"
    );
    assert_eq!(layer.get("seat_next").unwrap().len(), 1);
    assert_eq!(layer.get("seat_previous").unwrap().len(), 1);
    // A user's binding sits over the mode's, as over the defaults.
    let mut user = Layer::new();
    user.set(
        "throttle",
        vec![gamecraft_engine::controls::Binding::scaled(
            Input::ArrowUp,
            1.0,
        )],
    );
    map.set_user(user);
    let mut c = Controls::with_map(0.0, Arc::new(map.clone()));
    c.input(Input::KeyW, true);
    assert_eq!(
        c.record().throttle,
        0.0,
        "on foot, and W is rebound to nothing of it"
    );
    c.set_driving(true, 90.0);
    assert!(c.record().driving);
    assert_eq!(
        c.record().throttle,
        0.0,
        "W was taken from throttle by the user"
    );
    c.input(Input::KeyW, false);
    c.input(Input::ArrowUp, true);
    assert_eq!(c.record().throttle, 1.0);
    c.input(Input::KeyD, true);
    assert_eq!(c.record().steer, -1.0, "D steers right (-1)");
    c.input(Input::Space, true);
    assert_eq!(c.record().brake, 0.0, "Space is the handbrake");
    assert_eq!(
        c.record().params_for(EntityId(1), |_| true)["handbrake"],
        1.0
    );
    let params = c.record().params(EntityId(1));
    assert_eq!(
        (
            params["throttle"].as_f64(),
            params["steer"].as_f64(),
            params["brake"].as_f64()
        ),
        (Some(1.0), Some(-1.0), Some(0.0))
    );
    c.input(Input::ArrowUp, false);
    // The handbrake, the clutch, the gears and the differential lock of a car with a
    // drivetrain ride with the three while the character drives, off or on: Space held is
    // the handbrake, the arrow key up a press of the gear button.
    // (Let the tick pass, so that the gear button reads as it is and not as the tap it was.)
    c.ticked();
    let params = c.record().params_for(EntityId(1), |_| true);
    assert_eq!(
        (
            params["handbrake"].as_f64(),
            params["clutch"].as_f64(),
            params["gear_up"].as_bool(),
            params["gear_down"].as_bool(),
            params["diff_lock"].as_bool()
        ),
        (Some(1.0), Some(0.0), Some(false), Some(false), Some(false)),
        "{params}"
    );
    c.input(Input::Space, false);
    c.input(Input::PadDpadUp, true);
    assert_eq!(
        c.record().params_for(EntityId(1), |_| true)["gear_up"],
        true
    );
    c.input(Input::PadDpadUp, false);
    c.ticked();
    // Getting out: the head looks forward again, and nothing of the three is sent.
    c.set_driving(false, 0.0);
    c.set_seated(false);
    let r = c.record();
    assert!(!r.driving && (r.throttle, r.steer, r.brake) == (0.0, 0.0, 0.0));
    assert!(
        !r.params_for(EntityId(1), |_| true)
            .as_object()
            .unwrap()
            .contains_key("seat_next"),
        "nor the seat buttons on foot"
    );
    // In a passenger's seat the seat buttons go with the record, the pedals do not.
    c.set_seated(true);
    let params = c.record().params_for(EntityId(1), |_| true);
    assert_eq!(params["seat_next"], false);
    assert!(params.get("handbrake").is_none());
    c.input(Input::KeyR, true);
    assert_eq!(
        c.record().params_for(EntityId(1), |_| true)["seat_next"],
        true
    );
    c.input(Input::KeyR, false);
    c.set_seated(false);
    assert!(
        !r.params(EntityId(1))
            .as_object()
            .unwrap()
            .contains_key("brake")
    );
    assert!(
        !r.params_for(EntityId(1), |_| true)
            .as_object()
            .unwrap()
            .contains_key("handbrake"),
        "nor anything of the five on foot"
    );
    gamecraft_engine::controls::install_driving(&mut map, false);
    assert!(map.mode(DRIVING_MODE).is_none());
}

#[test]
fn a_seat_with_a_camera_block_gives_the_seated_player_that_camera() {
    // A following block without a target follows the vehicle of the seat.
    let mut game = Game::open(
        car_world(Some(json!({
            "mode": "follow", "offset": [0.0, 5.0, 9.0], "turn_with_entity": true
        }))),
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    assert!(
        matches!(game.follows(), Follows::Character { .. }),
        "on foot: the usual camera"
    );
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    game.frame(DT);
    let car = game
        .session()
        .current_world()
        .entity(EntityId(1))
        .filter(|e| e.vehicle().is_some())
        .map(|e| e.id)
        .expect("the vehicle");
    assert_eq!(
        game.follows(),
        Follows::Configured {
            mode: gamecraft_world::CameraMode::Follow,
            target: Some(car)
        }
    );
    // Behind and above the vehicle, looking at it.
    let camera = game.camera(16.0 / 9.0);
    let car_pos = game.session().current_world().entity(car).unwrap().position;
    assert!(
        close(camera.position[0], car_pos[0], 1e-6)
            && close(camera.position[1], car_pos[1] + 9.0, 1e-3)
            && close(camera.position[2], car_pos[2] + 9.0, 1e-3),
        "the offset's 5 m and the 4 m a follow camera keeps by default: {camera:?} over \
         {car_pos:?}"
    );
    // A first-person block keeps the rig at the seat with its own field of view.
    let mut game = Game::open(
        car_world(Some(json!({"mode": "first_person", "fov_deg": 80}))),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    for _ in 0..3 {
        game.frame(DT);
    }
    let camera = game.camera(16.0 / 9.0);
    assert!(
        close(camera.position[0], -0.4, 1e-3) && close(camera.position[2], 19.5, 1e-3),
        "the eye at the seat: {:?}",
        camera.position
    );
    assert!(close(camera.fov_y_deg, 80.0, 1e-9));
    assert!(matches!(
        game.follows(),
        Follows::Configured {
            mode: gamecraft_world::CameraMode::FirstPerson,
            target: Some(_)
        }
    ));
    // Without a block the usual camera stands at the seat.
    let mut game = Game::open(
        car_world(None),
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    for _ in 0..3 {
        game.frame(DT);
    }
    assert!(matches!(game.follows(), Follows::Character { .. }));
    let camera = game.camera(16.0 / 9.0);
    assert!(
        close(camera.position[0], -0.4, 1e-3) && close(camera.position[2], 19.5, 1e-3),
        "the usual camera at the seat: {:?}",
        camera.position
    );
}

/// A seat's own camera that is narrower than the plain aimed view is a sight: the mouse turns
/// by what it shows, with the player's factor of an optic over it.
#[test]
fn a_seat_s_camera_that_magnifies_slows_the_mouse_as_a_sight_does() {
    let turned = |view: ViewMode, camera: Value, settings: Value| {
        let start = Start {
            view: Some(view),
            menu: false,
            ..Start::default()
        };
        let mut game = Game::open(car_world(Some(camera)), &start).unwrap();
        game.frame(DT);
        execute(&mut game, "ui.setting", settings);
        execute(
            &mut game,
            "vehicle.enter",
            json!({"entity": "Driver", "vehicle": "Car"}),
        );
        for _ in 0..3 {
            game.frame(DT);
        }
        let before = game.controls().view_yaw_deg();
        game.look(100.0, 0.0);
        (before - game.controls().view_yaw_deg() + 180.0).rem_euclid(360.0) - 180.0
    };
    let none = json!({"aim_sensitivity": 1});
    let half = json!({"optic_sensitivity": 0.5});
    // tan(10) over tan(30.8), of 12 degrees.
    let sight = json!({"mode": "first_person", "fov_deg": 20});
    let first = ViewMode::FirstPerson;
    let by = turned(first, sight.clone(), none);
    assert!(close(by, 3.54950, 1e-4), "{by}");
    assert!(close(
        turned(first, sight.clone(), half.clone()),
        by / 2.0,
        1e-9
    ));
    // A wide view, and the same one from behind the vehicle, are no sights.
    let wide = json!({"mode": "first_person", "fov_deg": 65});
    for (view, camera) in [(first, wide), (ViewMode::ThirdPerson, sight)] {
        let by = turned(view, camera.clone(), half.clone());
        assert!(close(by, 12.0, 1e-9), "{view:?} {camera}: {by}");
    }
}

#[test]
fn a_seats_eye_is_the_first_person_camera_and_the_third_person_orbits_the_vehicle() {
    // The driver's seat with a first-person block and an eye: the model's camera socket.
    let mut world = car_world(None);
    {
        let seat = &mut world
            .entity_mut(EntityId(1))
            .unwrap()
            .vehicle_mut()
            .unwrap()
            .seats[0];
        seat.eye = Some([-0.45, 0.72, -0.95]);
        seat.camera = Some(
            serde_json::from_value(json!({"mode": "first_person", "fov_deg": 80}))
                .expect("the camera block"),
        );
    }
    let mut game = Game::open(
        world,
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        game.frame(DT);
    }
    game.session_mut()
        .run(
            "vehicle.enter",
            &json!({"entity": "Driver", "vehicle": "Car"}),
        )
        .unwrap();
    for _ in 0..3 {
        game.frame(DT);
    }
    let car = game
        .session()
        .current_world()
        .entity(EntityId(1))
        .unwrap()
        .position;
    let camera = game.camera(16.0 / 9.0);
    assert!(
        close(camera.position[0], car[0] - 0.45, 1e-3)
            && close(camera.position[1], car[1] + 0.72, 1e-3)
            && close(camera.position[2], car[2] - 0.95, 1e-3),
        "the eye at the seat's socket: {:?} over the vehicle at {car:?}",
        camera.position
    );
    assert!(close(camera.fov_y_deg, 80.0, 1e-9));
    // F1, the window's key: the third person is an orbit around the vehicle, its boom by the
    // vehicle's size (4 m long: 6 m), from its middle, behind it.
    game.input(Input::F1, true);
    game.frame(DT);
    game.input(Input::F1, false);
    game.frame(DT);
    let camera = game.camera(16.0 / 9.0);
    let car = game
        .session()
        .current_world()
        .entity(EntityId(1))
        .unwrap()
        .position;
    assert!(
        close(camera.target[0], car[0], 1e-3)
            && close(camera.target[2], car[2], 1e-3)
            && close(camera.target[1], car[1] + 0.3, 1e-3),
        "it looks at the vehicle's middle: {:?} over {car:?}",
        camera.target
    );
    let back = camera.position[2] - car[2];
    assert!(
        back > 5.5 && back < 6.0 && camera.position[1] > car[1] + 1.0,
        "behind the vehicle by its boom: {:?}",
        camera.position
    );
    // The mouse orbits it: a look sideways swings the camera round the vehicle.
    game.look(-400.0, 0.0);
    game.frame(DT);
    let camera = game.camera(16.0 / 9.0);
    assert!(
        camera.position[0].abs() > 2.0 && camera.position[2] < car[2] + 4.5,
        "the boom swung round: {:?}",
        camera.position
    );
}

/// The first person of a seated player is where the simulation has its eyes, whatever the seat:
/// one that names them, one with a cushion, one served standing, with a mount or without, with a
/// camera block or without; while the vehicle stands and while it moves; after a change of seats; and standing again once out.
#[test]
fn a_seated_player_sees_from_its_seat_in_every_seat_of_a_vehicle_with_a_mount() {
    let block = json!({"mode": "first_person", "fov_deg": 80});
    let mount = json!({"ring": "ring", "cradle": "cradle", "trunnion": [0.0, 1.8, 0.2],
                       "muzzle": [0.0, 1.8, -0.9], "launcher": {}});
    let mut world = car_world_seats(
        None,
        vec![
            json!({"id": "eyed", "role": "passenger", "position": [0.4, 0.1, -0.5], "exit": [2.0, 0.0, 0.0],
                   "eye": [0.4, 0.9, -0.5], "weapons": false}),
            json!({"id": "eyed_block", "role": "passenger", "position": [0.4, 0.1, 0.5], "exit": [2.0, 0.0, 0.0],
                   "eye": [0.4, 0.9, 0.5], "camera": block}),
            json!({"id": "cushioned", "role": "passenger", "position": [-0.4, 0.1, 0.5], "exit": [2.0, 0.0, 0.0],
                   "cushion": [-0.4, 0.4, 0.5]}),
            json!({"id": "cushioned_block", "role": "passenger", "position": [-0.4, 0.1, 1.0], "exit": [2.0, 0.0, 0.0],
                   "cushion": [-0.4, 0.4, 1.0], "camera": block}),
            json!({"id": "gunner", "role": "gunner", "position": [0.0, 0.7, 0.4], "exit": [2.0, 0.0, 0.0],
                   "eye": [0.0, 1.9, 0.4], "mount": mount}),
            json!({"id": "plain", "role": "passenger", "position": [0.0, 0.1, 1.5], "exit": [2.0, 0.0, 0.0]}),
        ],
    );
    world
        .entity_mut(EntityId(1))
        .and_then(|car| car.vehicle_mut())
        .unwrap()
        .seats[0]
        .eye = Some([-0.4, 0.9, -0.5]);
    let first_person = || {
        let start = Start {
            view: Some(ViewMode::FirstPerson),
            ..play()
        };
        let mut game = Game::open(world.clone(), &start).unwrap();
        game.set_fov(Some(63.0));
        for _ in 0..30 {
            game.frame(DT);
        }
        game
    };
    // How far the window's camera is from the simulation's eyes.
    let off = |game: &Game| {
        let sim = game.session().live().unwrap();
        let eye = sim.eye(game.player().unwrap()).unwrap();
        let at = game.camera(1.5).position;
        (0..3).map(|k| (at[k] - eye[k]).abs()).fold(0.0, f64::max)
    };
    let mut wrong = Vec::new();
    for seat in [
        "driver",
        "eyed",
        "eyed_block",
        "cushioned",
        "cushioned_block",
        "gunner",
        "plain",
    ] {
        let mut game = first_person();
        let params = json!({"entity": "Driver", "vehicle": "Car", "seat": seat});
        game.session_mut().run("vehicle.enter", &params).unwrap();
        for _ in 0..5 {
            game.frame(DT);
        }
        let window = off(&game);
        println!("{seat}: the window {window:.3} m off the eyes");
        if window > 1e-3 {
            wrong.push(format!("{seat}: {window:.3} m"));
        }
        // The seat's block gives its own field of view; without one it is the player's.
        let fov = game.camera(1.5).fov_y_deg;
        let own = if seat.ends_with("block") { 80.0 } else { 63.0 };
        if !close(fov, own, 1e-9) {
            wrong.push(format!("{seat}: {fov} degrees"));
        }
    }
    // From one seat to another and out.
    let mut game = first_person();
    for seat in ["driver", "eyed", "cushioned", "driver"] {
        let params = json!({"entity": "Driver", "vehicle": "Car", "seat": seat});
        game.session_mut().run("vehicle.enter", &params).unwrap();
        game.frame(DT);
        game.frame(DT);
        if off(&game) > 1e-3 {
            wrong.push(format!("changed to {seat}: {:.3} m", off(&game)));
        }
        game.session_mut()
            .run("vehicle.exit", &json!({"entity": "Driver"}))
            .unwrap();
        for _ in 0..30 {
            game.frame(DT);
        }
        let sim = game.session().live().unwrap();
        assert!(sim.seated(game.player().unwrap()).is_none(), "out");
        if off(&game) > 1e-3 {
            wrong.push(format!("out of {seat}: {:.3} m", off(&game)));
        }
    }
    // Driven: between two ticks the camera is at most a tick's way from the eyes of the last one.
    let mut game = first_person();
    let params = json!({"entity": "Driver", "vehicle": "Car"});
    game.session_mut().run("vehicle.enter", &params).unwrap();
    game.frame(DT);
    game.input(Input::KeyW, true);
    let mut worst: f64 = 0.0;
    for _ in 0..90 {
        game.frame(DT * 0.7);
        worst = worst.max(off(&game));
    }
    println!("driven: at most {worst:.3} m off");
    if worst > 0.15 {
        wrong.push(format!("driven: {worst:.3} m"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A world where a shooter 100 m to the north fires at the player, who has the health to stay
/// up, playing in `view`.
fn under_fire(view: ViewMode) -> Game {
    let mut session = gamecraft_engine::Session::new(World::new("fire", 9));
    let mut run = |command: &str, params: Value| session.run(command, &params).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000}]}),
    );
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [0, -100], "components": [
            {"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 800, "dispersion_mrad": 0}]}),
    );
    let start = Start {
        view: Some(view),
        ..play()
    };
    let mut game = Game::open(session.current_world().clone(), &start).unwrap();
    game.frame(DT);
    game.session_mut()
        .run(
            "sim.input",
            &json!({"entity": "Shooter", "face": [0, 0], "pitch_deg": -0.1, "fire": true}),
        )
        .unwrap();
    game
}

/// What strikes the player shows nothing before its own eyes: neither the burst the engine
/// raises on a body nor the hole, which stays on that body and hung in the view as a black dot
/// from the first hit on. From outside both are shown as anybody's.
#[test]
fn what_strikes_the_player_shows_nothing_before_its_own_eyes() {
    for view in [ViewMode::FirstPerson, ViewMode::ThirdPerson] {
        let mut game = under_fire(view);
        let (mut raised, mut shown, mut marks) = (0, 0, 0);
        for _ in 0..60 {
            game.frame(DT);
            raised = raised.max(game.session().effect_runs().len());
            shown = shown.max(game.particle_runs().0.len());
            marks = marks.max(game.effects().marks.len());
        }
        let player = game.player().unwrap();
        let left = game
            .session()
            .current_world()
            .entity(player)
            .and_then(|e| e.health())
            .unwrap()
            .current;
        println!("{view:?}: {raised} raised, {shown} shown, {marks} marks; health {left}");
        assert!(left < 1_000_000.0, "the player is struck");
        assert!(raised > 0, "a hit on a body raises its burst");
        let outside = view == ViewMode::ThirdPerson;
        assert_eq!((shown > 0, marks > 0), (outside, outside), "{view:?}");
    }
}

/// The points of a seat's `fixed` camera are the vehicle's own, as the seat's `eye` is: a
/// mirror stays on its car where the car goes and turns as it turns.
#[test]
fn a_seats_fixed_camera_stands_in_the_frame_of_its_vehicle() {
    let points = json!({"mode": "fixed", "position": [0.9, 1.0, -0.6], "look_at": [0.9, 0.8, 9.4]});
    let angles = json!({"mode": "fixed", "position": [0.9, 1.0, -0.6], "yaw_deg": 180,
                        "pitch_deg": -10});
    for block in [points, angles] {
        for yaw in [0.0, 90.0] {
            let mut world = car_world(Some(block.clone()));
            world.entity_mut(EntityId(1)).unwrap().rotation_y_deg = yaw;
            let mut game = Game::open(world, &play()).unwrap();
            for _ in 0..30 {
                game.frame(DT);
            }
            game.session_mut()
                .run(
                    "vehicle.enter",
                    &json!({"entity": "Driver", "vehicle": "Car"}),
                )
                .unwrap();
            game.frame(DT);
            game.frame(DT);
            let world = game.session().current_world();
            let car = world.entity(EntityId(1)).unwrap();
            let turn: gamecraft_math::DQuat = car.orientation().quaternion();
            let from = gamecraft_math::DVec3::from_array(car.position);
            let camera = game.camera(1.5);
            let local =
                |p: [f64; 3]| turn.inverse() * (gamecraft_math::DVec3::from_array(p) - from);
            let (eye, target) = (local(camera.position), local(camera.target));
            let ahead = (target - eye).normalize();
            println!("{yaw}: the eye {eye:?}, ahead {ahead:?} in the car's frame");
            assert!(
                (eye - gamecraft_math::DVec3::new(0.9, 1.0, -0.6)).length() < 1e-3,
                "{eye:?}"
            );
            assert!(ahead.z > 0.98 && ahead.x.abs() < 1e-3, "back: {ahead:?}");
        }
    }
}

// ---- worlds played in turns: the window's frame loop (docs/design/turns.md) ----

/// The tick of the window's simulation.
fn tick_of(game: &mut Game) -> u64 {
    execute(game, "sim.state", json!({"hash": false}))["tick"]
        .as_u64()
        .unwrap()
}

/// A game of the example world that steps on its input, playing, seen from the world's view.
fn turn_game() -> Game {
    let mut game = Game::open(example_world(), &play()).unwrap();
    execute(&mut game, "view.set", json!({"turn_based": true}));
    game
}

/// The window asks the session for a step once a frame in a world played in turns, and the
/// session ticks for a move only: no tick while nothing is pressed, one for a press (also
/// when the key is held through many frames), none for a release or a look, one for a press
/// made again, one for a key that acts once, and one for a turn a script asked for, which
/// the next frame gives without a key.
#[test]
fn a_world_played_in_turns_ticks_for_a_move_only_and_once_a_move() {
    let mut game = turn_game();
    assert_eq!(tick_of(&mut game), 0);
    // Frames alone give no tick.
    assert_eq!(frames(&mut game, 30), 0, "no move, no tick");
    assert_eq!(tick_of(&mut game), 0);
    // A press is one move: the frame that sends the record ticks once, and the frames the key
    // is held through give no more (the window sends a record when it changes).
    game.key(Key::Forward, true);
    assert_eq!(frames(&mut game, 1), 1);
    assert_eq!(tick_of(&mut game), 1);
    assert_eq!(frames(&mut game, 20), 0, "a held key is no new move");
    assert_eq!(tick_of(&mut game), 1);
    // Letting go is no move, and a look alone is free.
    game.key(Key::Forward, false);
    assert_eq!(frames(&mut game, 5), 0, "a release is no move");
    game.look(40.0, -10.0);
    assert_eq!(frames(&mut game, 5), 0, "a look is no move");
    assert_eq!(tick_of(&mut game), 1);
    // Pressed again: a new move, though the record is one the simulation saw before.
    game.key(Key::Forward, true);
    assert_eq!(frames(&mut game, 1), 1);
    assert_eq!(tick_of(&mut game), 2);
    game.key(Key::Forward, false);
    assert_eq!(frames(&mut game, 3), 0);
    // A tap of a key that acts once is held until a tick saw it: one tick, then none.
    game.key(Key::Interact, true);
    game.key(Key::Interact, false);
    assert_eq!(frames(&mut game, 1), 1);
    assert_eq!(tick_of(&mut game), 3);
    assert_eq!(frames(&mut game, 10), 0);
    // A turn a script asked for (`request_turn()`): the next frame gives it, with no key.
    execute(
        &mut game,
        "script.add",
        json!({"id": "ask", "when": {"event": "var", "name": "again"},
               "source": "request_turn();"}),
    );
    execute(&mut game, "var.set", json!({"name": "again", "value": 1}));
    assert_eq!(tick_of(&mut game), 3, "a command alone is no tick");
    assert_eq!(frames(&mut game, 1), 1);
    assert_eq!(tick_of(&mut game), 4);
    assert_eq!(frames(&mut game, 5), 0);
    // The tick the window ran is seen by the presentation: the poses moved with it.
    let scout = game.player().unwrap();
    let shown = game.display_world();
    assert!(shown.entity(scout).is_some(), "the player is still shown");
}

/// A menu button whose `act` says `move: true` is the move of the world: while the screen
/// waits no frame steps, the click sends its command and the step of the move, the rule of
/// the command ends the screen, one tick came, and the frames after it give none.
#[test]
fn a_menu_button_s_move_gives_one_tick_and_ends_the_screen_it_was_on() {
    use std::sync::Arc;
    let mut game = turn_game();
    let text = json!({"gamecraft_menu": 1, "id": "won", "pause": true,
    "opens": {"var": "phase", "op": "==", "value": 2},
    "screens": [{"id": "won", "title": "Lit", "columns": [{"items": []}],
        "foot": {"refusal": true, "items": [
            {"kind": "button", "id": "next", "text": "Next level",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "next", "value": 1}, "move": true}}
        ]}}]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "won.json").unwrap(),
        )],
    );
    game.host_mut().session_mut().set_menus(catalog);
    execute(
        &mut game,
        "script.add",
        json!({"id": "leave", "when": {"event": "var", "name": "next"},
               "source": "if variable(\"next\") == 1 { emit(\"var.set\", #{name: \"phase\", value: 1}); }"}),
    );
    execute(&mut game, "var.set", json!({"name": "phase", "value": 2}));
    assert!(game.menu_open(), "the screen opened by its condition");
    assert!(game.menu_waits(), "and the game waits behind it");
    let _ = game.menu_frame(1280, 720);
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.menu, "won");
    // While it waits no frame steps, and a key under it is no tick.
    game.key(Key::Forward, true);
    assert_eq!(frames(&mut game, 10), 0);
    game.key(Key::Forward, false);
    assert_eq!(tick_of(&mut game), 0);
    // The button: its command, then the step of its move, as the host sends them.
    let placed = game.menu_placed().unwrap();
    let answer = answered(game.menu_click(at(placed.row("next").unwrap().area.centre())));
    let sent = answer["sent"].as_array().unwrap();
    assert_eq!(sent.len(), 2, "{answer}");
    assert_eq!(sent[0]["command"], json!("var.set"), "{answer}");
    assert_eq!(sent[0]["ok"], json!(true));
    assert_eq!(sent[1]["command"], json!("sim.step"), "{answer}");
    assert_eq!(sent[1]["params"], json!({"ticks": 1, "move": true}));
    assert_eq!(sent[1]["result"]["tick"], json!(1), "{answer}");
    // The rule of the command ran on that step: the screen's condition no longer holds.
    assert_eq!(answer["open"], json!(false), "{answer}");
    assert!(!game.menu_open(), "the screen is gone");
    assert!(!game.menu_waits());
    assert_eq!(tick_of(&mut game), 1, "one tick, the move's");
    // The frames after it step for nothing: no move waits.
    assert_eq!(frames(&mut game, 10), 0);
    assert_eq!(tick_of(&mut game), 1);
    // The loop goes on as before: a press is a move.
    game.key(Key::Forward, true);
    assert_eq!(frames(&mut game, 1), 1);
    assert_eq!(tick_of(&mut game), 2);
}

/// A pack's own start menu, whose Play is a command (`var.set` for the phase the menu
/// opens on) and whose Quit is the engine's.
fn pack_start_catalog() -> gamecraft_project::menu::Catalog {
    use std::sync::Arc;
    let text = json!({"gamecraft_menu": 1, "id": "start", "pause": true,
    "opens": {"var": "phase", "op": "==", "value": 0},
    "screens": [{"id": "main", "title": "A game", "columns": [{"items": [
        {"kind": "button", "id": "play", "text": "Play",
         "act": {"op": "command", "command": "var.set", "params": {"name": "phase", "value": 1}}}
    ]}], "foot": {"items": [
        {"kind": "button", "id": "quit", "text": "Quit", "act": {"op": "quit"}}
    ]}}]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "start.json").unwrap(),
        )],
    );
    catalog
}

/// A pack's own start menu has a Play that is a command (`var.set` for the phase it opens
/// on): the screen closes when the command changed the world, and the game begins then;
/// until now the window began the game for `resume` only, so such a game stayed stopped.
#[test]
fn a_pack_s_start_menu_plays_by_its_play_s_command() {
    let mut game = Game::open(example_world(), &Start::default()).unwrap();
    assert!(game.at_start_menu() && !game.session().is_playing());
    // The pack's menu replaces the engine's, as a project's does.
    game.session_mut().ui_close();
    game.host_mut()
        .session_mut()
        .set_menus(pack_start_catalog());
    execute(&mut game, "var.set", json!({"name": "phase", "value": 0}));
    assert_eq!(
        game.session().open_menu(),
        Some(("start", "main")),
        "the pack's start screen opened by its condition"
    );
    assert!(game.at_start_menu());
    assert_eq!(frames(&mut game, 5), 0, "nothing plays yet");
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let answer = answered(game.menu_click(at(placed.row("play").unwrap().area.centre())));
    assert_eq!(answer["sent"][0]["command"], json!("var.set"), "{answer}");
    assert_eq!(answer["sent"][0]["ok"], json!(true));
    assert!(
        !game.menu_open(),
        "Play's command left the start screen: {answer}"
    );
    assert!(
        game.session().is_playing(),
        "and the game began: {}",
        game.title()
    );
    assert!(!game.title().contains("stopped"), "{}", game.title());
    assert!(frames(&mut game, 30) > 0, "the world steps by its clock");
    // Quit on it asks the window to close and starts nothing.
    let mut game = Game::open(example_world(), &Start::default()).unwrap();
    game.session_mut().ui_close();
    game.host_mut()
        .session_mut()
        .set_menus(pack_start_catalog());
    execute(&mut game, "var.set", json!({"name": "phase", "value": 0}));
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    let _ = answered(game.menu_click(at(placed.row("quit").unwrap().area.centre())));
    assert!(game.take_quit(), "quit was asked");
    assert!(!game.session().is_playing(), "and nothing was started");
}

/// A text field of a data menu (`docs/design/ui.md`, *A text field*; 2026-12-20) in the
/// window: a click on its row focuses it, what is typed goes into it as `ui.act` with `type`
/// (the whole value, within its cap), Backspace erases, Enter and Escape leave the field and
/// keep the menu open, the window's own keys wait meanwhile, `ui.state` shows the value and
/// the focus, and a `command` button reads the field.
#[test]
fn a_text_field_of_a_data_menu_is_typed_into_in_the_window_and_read_by_a_button() {
    use std::sync::Arc;
    let (mut game, _, _, _) = looting_game();
    let text = json!({"gamecraft_menu": 1, "id": "lobby", "screens": [{
        "id": "main", "title": "Lobby", "columns": [{"items": [
            {"kind": "field", "id": "name", "label": "Your name", "value": "Liese",
             "max_chars": 10},
            {"kind": "button", "id": "go", "text": "Go",
             "act": {"op": "command", "command": "var.set",
                     "params": {"name": "player", "value": {"bind": "field.name"}}}}
        ]}], "foot": {"refusal": true, "items": []}
    }]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "lobby.json").unwrap(),
        )],
    );
    game.host_mut().session_mut().set_menus(catalog);
    game.session_mut().ui_open_menu("lobby", None).unwrap();
    let _ = game.menu_frame(1280, 720);
    assert_eq!(game.menu_focus(), None);
    let field = |game: &mut Game| {
        execute(game, "ui.state", json!({}))["columns"][0][0]["rows"][0]["text"].clone()
    };
    assert_eq!(field(&mut game), json!("Liese"), "the file's default");
    // A click on the field's row focuses it; nothing is sent.
    let placed = game.menu_placed().unwrap();
    let row = placed.row("name").unwrap().area;
    let answer = answered(game.menu_click(at(row.centre())));
    assert_eq!(answer["focus"], json!("name"));
    assert_eq!(answer["sent"], json!([]));
    assert!(game.menu_typing());
    // The keys are the field's: what is typed goes in (a control character, as a platform
    // hands Enter and Tab over, is not text), and the key that would close the menu waits.
    game.text(" and");
    game.text("\t\r");
    assert_eq!(field(&mut game), json!("Liese and"));
    assert_eq!(
        game.input(Input::KeyI, true),
        None,
        "the field takes the key"
    );
    game.input(Input::KeyI, false);
    assert!(game.menu_open() && !game.inventory_open());
    // Backspace erases; the cap (10) holds.
    game.input(Input::Backspace, true);
    game.input(Input::Backspace, false);
    game.text(" S");
    assert_eq!(field(&mut game), json!("Liese an S"));
    game.text("enne");
    let state = execute(&mut game, "ui.state", json!({}));
    assert_eq!(
        state["columns"][0][0]["rows"][0]["text"],
        json!("Liese an S"),
        "the cap holds"
    );
    assert_eq!(state["focus"], json!("name"));
    // A mouse button is the menu's: the field stays focused, nothing is typed.
    game.input(Input::MouseRight, true);
    game.input(Input::MouseRight, false);
    assert_eq!(game.menu_focus(), Some("name"));
    // A modifier key is the controls' while the field types (a capital needs Shift).
    game.input(Input::ShiftLeft, true);
    assert!(game.controls().is_held(Input::ShiftLeft));
    game.input(Input::ShiftLeft, false);
    assert!(!game.controls().is_held(Input::ShiftLeft));
    // Enter leaves the field; the menu stays open.
    game.input(Input::Enter, true);
    game.input(Input::Enter, false);
    assert_eq!(game.menu_focus(), None);
    assert!(game.menu_open());
    // A button reads what the field holds.
    let placed = game.menu_placed().unwrap();
    let go = placed.row("go").unwrap().area;
    let answer = answered(game.menu_click(at(go.centre())));
    assert_eq!(answer["sent"][0]["command"], json!("var.set"));
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"name": "player", "value": "Liese an S"})
    );
    assert_eq!(answer["sent"][0]["ok"], json!(true), "{answer}");
    assert!(answer["refusal"].is_null(), "{answer}");
    assert!(game.menu_open(), "the menu stays open");
    // Escape leaves the field and keeps the menu; the next Escape closes the menu.
    game.menu_click(at(row.centre())).unwrap().unwrap();
    assert_eq!(game.menu_focus(), Some("name"));
    assert_eq!(game.key(Key::Release, true), None, "the field takes Escape");
    game.key(Key::Release, false);
    assert_eq!(game.menu_focus(), None);
    assert!(game.menu_open(), "the first Escape leaves the field only");
    escape(&mut game);
    assert!(!game.menu_open());
    // An agent sets the field the same way; the picture shows it.
    game.session_mut().ui_open_menu("lobby", None).unwrap();
    execute(
        &mut game,
        "ui.act",
        json!({"op": "type", "field": "name", "value": "Senne"}),
    );
    execute(&mut game, "ui.act", json!({"op": "focus", "field": "name"}));
    let _ = game.menu_frame(1280, 720);
    let frame = game.menu_frame(1280, 720).unwrap();
    let name = frame.view.element("name").unwrap();
    assert_eq!(name.rows[0].text, "Senne");
    assert_eq!(frame.view.focus.as_deref(), Some("name"));
    assert_eq!(name.placeholder, None);
}

// ----------------------------------------------------------------- a menu's tabs (2026-12-23)

/// Q and E, Page Up and Page Down and the pad's shoulders go from tab to tab, a click on one
/// opens it, and Escape leaves the menu from any of them. A key bound to another action goes
/// by its binding, and without tabs the keys are nobody's.
#[test]
fn the_tabs_of_a_menu_open_by_their_keys_the_pad_and_a_click() {
    use std::sync::Arc;
    let (mut game, _, _, _) = looting_game();
    let screen = |id: &str| {
        json!({"id": id, "title": "Settings", "tab": id, "columns": [{"items": [
            {"kind": "button", "id": format!("go-{id}"), "text": "Go", "act": {"op": "resume"}}
        ]}]})
    };
    let text = json!({"gamecraft_menu": 1, "id": "options", "tabs": true,
        "screens": [screen("one"), screen("two"), screen("three")]})
    .to_string();
    let mut catalog = gamecraft_project::menu::Catalog::engine();
    catalog.add_pack(
        "t",
        &[Arc::new(
            gamecraft_project::menu::Menu::parse(&text, "options.json").unwrap(),
        )],
    );
    game.host_mut().session_mut().set_menus(catalog);
    escape(&mut game);
    execute(
        &mut game,
        "ui.act",
        json!({"op": "open", "menu": "options"}),
    );
    let on = |game: &mut Game| game.menu_state()["screen"].as_str().unwrap().to_string();
    for (input, opens) in [
        (Input::KeyE, "two"),
        (Input::PageDown, "three"),
        (Input::PadRightTrigger, "one"),
        (Input::KeyQ, "three"),
        (Input::PageUp, "two"),
        (Input::PadLeftTrigger, "one"),
    ] {
        game.input(input, true);
        game.input(input, false);
        assert_eq!(on(&mut game), opens, "{input:?}");
    }
    // Rebound, the key is the one it is bound to.
    execute(
        &mut game,
        "input.bind",
        json!({"action": "menu_tab_next", "binding": "KeyT", "replace": true}),
    );
    game.input(Input::KeyE, true);
    game.input(Input::KeyE, false);
    assert_eq!(on(&mut game), "one");
    game.input(Input::KeyT, true);
    game.input(Input::KeyT, false);
    assert_eq!(on(&mut game), "two");
    // A click on the third.
    let _ = game.menu_frame(1280, 720);
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().unwrap();
    answered(game.menu_click(at(placed.tabs[2].area.centre())));
    assert_eq!(on(&mut game), "three");
    // Escape leaves the menu for the one it was opened from, whatever tabs were looked at.
    escape(&mut game);
    assert_eq!(game.menu_state()["menu"], json!("pause"));
    escape(&mut game);
    assert!(!game.menu_open());
}

// ------------------------------------------------------------- a menu's feedback (2026-12-22)

/// The keys move a ring over the rows of the open menu and Enter presses the selected one:
/// the row is drawn busy for a frame, and the next frame runs it (`docs/design/ui.md`,
/// *Feedback*). The pad's cross and its south button do the same; its east button goes back.
#[test]
fn the_keys_and_the_pad_move_over_the_menu_and_a_press_is_busy_for_a_frame() {
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    assert!(game.menu_open());
    assert_eq!(
        game.menu_state()["selected"],
        Value::Null,
        "no ring until a key is used"
    );
    game.input(Input::ArrowDown, true);
    game.input(Input::ArrowDown, false);
    assert_eq!(game.menu_state()["selected"]["element"], json!("resume"));
    // The ring is drawn: the frame's view has the selected row.
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.selected.as_ref().unwrap().element, "resume");
    // Enter presses it: busy, drawn so, and run by the next frame.
    game.input(Input::Enter, true);
    game.input(Input::Enter, false);
    assert!(game.menu_open(), "nothing ran yet");
    assert_eq!(game.menu_state()["busy"]["element"], json!("resume"));
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.view.busy.as_ref().unwrap().element, "resume");
    game.frame(DT);
    assert!(!game.menu_open(), "Resume ran at the next frame");
    // The pad: open, move down twice with its cross, press with its south button.
    escape(&mut game);
    for input in [Input::PadDpadDown, Input::PadDpadDown] {
        game.input(input, true);
        game.input(input, false);
    }
    let selected = game.menu_state()["selected"].clone();
    assert!(
        selected.is_object() && selected["element"] != json!("resume"),
        "{selected}"
    );
    game.input(Input::PadSouth, true);
    game.input(Input::PadSouth, false);
    assert!(game.menu_state()["busy"].is_object());
    let _ = game.menu_frame(1280, 720);
    game.frame(DT);
    assert_eq!(game.menu_state()["busy"], Value::Null);
    // A release of a key held before the menu opened is never the menu's.
    assert!(!game.menu_nav_key(Input::ArrowUp, false));
}

/// Escape on a menu opened from another goes back to it, as Back does; on the first it
/// closes it. An open confirm dialog is called off first.
#[test]
fn escape_goes_back_to_the_menu_this_one_was_opened_from_and_calls_a_confirm_off_first() {
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    game.menu_op(&MenuOp::Open {
        menu: "settings".into(),
        screen: None,
    })
    .unwrap();
    assert_eq!(game.session().open_menu(), Some(("settings", "settings")));
    escape(&mut game);
    assert_eq!(
        game.session().open_menu(),
        Some(("pause", "pause")),
        "back to the pause menu"
    );
    // Quit asks; Escape calls the dialog off and leaves the pause menu open.
    game.menu_op(&MenuOp::Activate {
        element: Some("quit".into()),
        row: 0,
        defer: false,
    })
    .unwrap();
    assert_eq!(game.menu_state()["confirm"]["element"], json!("quit"));
    escape(&mut game);
    assert_eq!(game.menu_state()["confirm"], Value::Null);
    assert!(game.menu_open());
    assert!(!game.take_quit());
    escape(&mut game);
    assert!(!game.menu_open());
}

/// A press of the pointer on a row draws it held and busy at once, and the next frame runs
/// it; the screen fades in over the style's time unless motion is reduced; the menus' sounds
/// play only what the pack gives (the engine ships none).
#[test]
fn the_pointer_s_press_is_drawn_held_and_busy_and_a_screen_fades_in_unless_motion_is_reduced() {
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    let first = game.menu_frame(1280, 720).unwrap();
    assert!(
        first.look.opacity < 1.0,
        "the pause menu fades in: {}",
        first.look.opacity
    );
    for _ in 0..30 {
        game.frame(DT);
    }
    assert_eq!(game.menu_frame(1280, 720).unwrap().look.opacity, 1.0);
    let placed = game.menu_placed().unwrap();
    let resume = placed.row("resume").unwrap().area.centre();
    game.cursor(
        f64::from(resume[0]) / 2.0,
        f64::from(resume[1]) / 2.0,
        640.0,
        360.0,
    );
    assert_eq!(
        game.menu_state()["hover"]["element"],
        json!("resume"),
        "said to the host"
    );
    game.input(Input::MouseLeft, true);
    let frame = game.menu_frame(1280, 720).unwrap();
    assert_eq!(frame.look.pressed.as_ref().unwrap().element, "resume");
    assert_eq!(frame.view.busy.as_ref().unwrap().element, "resume");
    game.input(Input::MouseLeft, false);
    game.frame(DT);
    assert!(!game.menu_open());
    assert!(
        game.menu_sounds_played().is_empty(),
        "no pack event, no sound"
    );
    // Reduced motion: no fade.
    game.session_mut()
        .run("ui.setting", &json!({"reduce_motion": true}))
        .unwrap();
    escape(&mut game);
    assert_eq!(game.menu_frame(1280, 720).unwrap().look.opacity, 1.0);
}

/// A row that loads a world says so through the one entry point of the loading screen before
/// it runs ([`Game::loading_begins`]).
#[test]
fn a_row_that_loads_a_saved_game_says_a_load_begins_before_it_runs() {
    let (mut game, _, _, _) = looting_game();
    escape(&mut game);
    let busy = (
        gamecraft_project::menu::Target {
            element: "resume".into(),
            row: 0,
        },
        json!({"op": "command", "command": "sim.load", "params": {"slot": "9"}}),
    );
    game.session_mut().menu_set_busy(Some(busy));
    let answer = game.menu_settle().unwrap().unwrap();
    assert_eq!(game.menu_loading(), Some(r#"sim.load {"slot":"9"}"#));
    assert_eq!(
        answer["sent"][0]["ok"],
        json!(false),
        "slot 9 is empty: {answer}"
    );
    let state = game.menu_state();
    assert_eq!(
        state["result"]["element"],
        json!("resume"),
        "said under the row: {state}"
    );
    assert_eq!(state["result"]["ok"], json!(false));
}

// ---- the player's settings of the view and the mouse -------------------------------------------------

/// The heading and the tilt the mouse gives for `look`, after `settings`, aimed or not.
fn looked(settings: Value, aimed: bool) -> (f64, f64) {
    let mut game = Game::new(patrol(View::default()));
    game.key(Key::ToggleView, true);
    execute(&mut game, "ui.setting", settings);
    if aimed {
        game.aim(true);
        game.frame(DT);
        game.aim(false);
        for _ in 0..60 {
            game.frame(DT);
        }
    }
    let (yaw, pitch) = (game.controls().yaw_deg(), game.controls().pitch_deg());
    game.look(100.0, 40.0);
    (
        (game.controls().yaw_deg() - yaw + 180.0).rem_euclid(360.0) - 180.0,
        game.controls().pitch_deg() - pitch,
    )
}

#[test]
fn the_mouse_s_sensitivity_and_inversion_count_before_the_input_is_written() {
    let plain = looked(json!({"mouse_sensitivity": 1}), false);
    assert!(
        close(plain.0, -12.0, 1e-9) && close(plain.1, -4.8, 1e-9),
        "{plain:?}"
    );
    let fast = looked(json!({"mouse_sensitivity": 1.5}), false);
    assert!(
        close(fast.0, -18.0, 1e-9) && close(fast.1, -7.2, 1e-9),
        "{fast:?}"
    );
    let inverted = looked(json!({"invert_look": true}), false);
    assert!(
        close(inverted.0, -12.0, 1e-9) && close(inverted.1, 4.8, 1e-9),
        "{inverted:?}"
    );
    // Aimed, the factor of the aim is over the mouse's own; not aimed, it is not there.
    let aimed = looked(
        json!({"mouse_sensitivity": 1.5, "aim_sensitivity": 0.5}),
        true,
    );
    assert!(close(aimed.0, -9.0, 1e-6), "{aimed:?}");
    let not_aimed = looked(
        json!({"mouse_sensitivity": 1.5, "aim_sensitivity": 0.5}),
        false,
    );
    assert!(close(not_aimed.0, -18.0, 1e-9), "{not_aimed:?}");
}

/// Twice the sensitivity over half the way of the mouse is the same input: the simulation
/// cannot tell the two apart, so it ends on the same hash.
#[test]
fn a_faster_mouse_over_less_way_plays_the_same_game() {
    let play = |settings: Value, dx: f64| {
        let mut game = Game::new(patrol(View::default()));
        execute(&mut game, "ui.setting", settings);
        for _ in 0..30 {
            game.look(dx, 0.0);
            game.frame(DT);
        }
        execute(&mut game, "sim.state", json!({}))["hash"].clone()
    };
    let slow = play(json!({"mouse_sensitivity": 1}), 20.0);
    assert!(!slow.is_null());
    assert_eq!(slow, play(json!({"mouse_sensitivity": 2}), 10.0));
    assert_ne!(slow, play(json!({"mouse_sensitivity": 2}), 20.0));
}

#[test]
fn the_player_s_field_of_view_and_person_follow_the_settings_while_it_runs() {
    let mut game = Game::new(patrol(View::default()));
    execute(&mut game, "ui.setting", json!({"fov": 90, "view": "first"}));
    game.frame(DT);
    assert_eq!(game.fov_y_deg(), 90.0);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    // The key still switches the view for the moment; a start begins in the player's own.
    game.key(Key::ToggleView, true);
    game.frame(DT);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    game.key(Key::Restart, true);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    execute(&mut game, "ui.setting", json!({"fov": null}));
    assert_eq!(game.fov_y_deg(), View::default().fov_y_deg);
    // What the command line asked for lies over the file for the run, until the player
    // changes that setting.
    let ask = Start {
        fov: Some(80.0),
        menu: false,
        ..Start::default()
    };
    let mut game = Game::open(patrol(View::default()), &ask).unwrap();
    assert_eq!(game.fov_y_deg(), 80.0);
    assert_eq!(
        execute(&mut game, "ui.state", json!({}))["result"]["settings"]["fov"],
        Value::Null,
        "the flag is not the player's kept setting"
    );
    execute(&mut game, "ui.setting", json!({"fov": 100}));
    assert_eq!(game.fov_y_deg(), 100.0);
}

/// A body that falls moves with the picture between two ticks, as every other body does
/// (`docs/design/death.md`, *The picture*): the window's `bodies()` gives the box of the fall at
/// the alpha of the display, between the boxes of the two ticks, not the last tick's. Read on
/// the tick (alpha 0), half a tick later (alpha 0.5), and on the next tick.
#[test]
fn the_box_of_a_fall_is_interpolated_with_the_picture_between_two_ticks() {
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    // A character of the engine's own fall, with health to lose, downed by a gun at its side.
    game.session_mut()
        .run(
            "entity.set_component",
            &json!({"id": scout.0, "component": {"type": "character", "collapse": {}}}),
        )
        .unwrap();
    game.session_mut()
        .run(
            "entity.set_component",
            &json!({"id": scout.0, "component": {"type": "health", "current": 100, "max": 100}}),
        )
        .unwrap();
    let at = game
        .session()
        .current_world()
        .entity(scout)
        .map(|e| e.position)
        .unwrap_or([0.0; 3]);
    let gun = game
        .session_mut()
        .run(
            "entity.add",
            &json!({"name": "Gun", "at": [at[0] + 0.36, at[2]], "components": [
                {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
                 "damage_per_joule": 1.0, "muzzle_height_m": 1.1, "sound_range_m": 0}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // One frame of a whole tick, so that the poses stand on a tick with the gun in the world.
    frames(&mut game, 1);
    game.session_mut()
        .run(
            "sim.fire",
            &json!({"entity": gun, "yaw_deg": 90.0, "pitch_deg": 0.0}),
        )
        .unwrap();
    // Step until the box swings: from one whole frame (a tick, alpha 0) to the next the middle
    // of the box moves by more than a millimetre. On whole frames.
    let distance = |a: Option<[f32; 3]>, b: Option<[f32; 3]>| match (a, b) {
        (Some(a), Some(b)) => {
            let d = |k: usize| f64::from(a[k] - b[k]);
            (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt()
        }
        _ => 0.0,
    };
    let mut before = game.bodies().get(&scout).copied();
    let mut seen = None;
    for _ in 0..120 {
        frames(&mut game, 1);
        let body = game.bodies().get(&scout).copied();
        let moved = distance(
            before
                .as_ref()
                .and_then(|b| b.fall.as_ref())
                .map(|f| f.centre.to_array()),
            body.as_ref()
                .and_then(|b| b.fall.as_ref())
                .map(|f| f.centre.to_array()),
        );
        if moved > 0.001
            && let Some(body) = body.filter(|b| b.fall.is_some())
        {
            seen = Some(body);
            break;
        }
        before = body;
    }
    let on_tick = seen.expect("the box swings");
    let centre_tick = on_tick.fall.as_ref().map(|f| f.centre.to_array());
    // Half a tick later, no tick ran: the display is at alpha 0.5.
    game.frame(DT * 0.5);
    let half = game.bodies().get(&scout).copied().expect("a body");
    let centre_half = half.fall.as_ref().map(|f| f.centre.to_array());
    // The next tick.
    frames(&mut game, 1);
    let next = game.bodies().get(&scout).copied().expect("a body");
    let centre_next = next.fall.as_ref().map(|f| f.centre.to_array());
    let (Some(a), Some(b), Some(c)) = (centre_tick, centre_half, centre_next) else {
        panic!("the record is there on the tick, half a tick later and on the next tick");
    };
    let apart = |p: [f32; 3], q: [f32; 3]| {
        let d = |k: usize| f64::from(p[k] - q[k]);
        (d(0) * d(0) + d(1) * d(1) + d(2) * d(2)).sqrt()
    };
    let tick_to_next = apart(a, c);
    let tick_to_half = apart(a, b);
    let half_to_next = apart(b, c);
    assert!(
        tick_to_next > 1e-4,
        "the box moved between the two ticks: {a:?} to {c:?}"
    );
    assert!(
        tick_to_half > 0.25 * tick_to_next && half_to_next > 0.25 * tick_to_next,
        "half a tick later the box is between the two ticks, not the last tick's: {a:?}, {b:?}, \
         {c:?} (tick→half {tick_to_half}, half→next {half_to_next}, tick→next {tick_to_next})"
    );
    // And it moves evenly: over half ticks, on some of which a tick runs and on some not, the
    // step of the box from one to the next changes little (a box that stepped a tick at a time
    // would stand still on the frames between and jump on the ones a tick ran).
    let centre = |game: &Game| -> Option<[f32; 3]> {
        game.bodies()
            .get(&scout)
            .and_then(|b| b.fall.as_ref())
            .map(|f| f.centre.to_array())
    };
    let mut places = Vec::new();
    for _ in 0..16 {
        places.push(centre(&game));
        game.frame(DT * 0.5);
    }
    let steps: Vec<f64> = places
        .windows(2)
        .map(|w| match (w[0], w[1]) {
            (Some(a), Some(b)) => distance(Some(a), Some(b)),
            _ => 0.0,
        })
        .collect();
    let biggest = steps.iter().copied().fold(0.0f64, f64::max);
    let jumpiest = steps
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f64, f64::max);
    assert!(biggest > 1e-5, "the box moves on: {steps:?}");
    assert!(
        jumpiest < 0.5 * biggest,
        "it moves evenly over half ticks: steps {steps:?}, the biggest change of step \
         {jumpiest} against the biggest step {biggest}"
    );
}
