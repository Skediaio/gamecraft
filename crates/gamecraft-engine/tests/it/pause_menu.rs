//! The pause menu, on the engine's side (`docs/design/ui.md`): `ui.open` with
//! `screen: "pause"`, `ui.state` and `ui.close`. It lists the profiles `hud.list` allows, the
//! inventory screen and it are one screen at a time, the world does not change while it is
//! open, and the simulation runs on: the session has no pause. Its operations (`ui.act`) are
//! a host's (`gamecraft-automation`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

#[test]
fn the_menu_lists_the_allowed_profiles_and_the_simulation_runs_on() {
    let mut s = common::playing();
    let before = run(&mut s, "sim.state", json!({"hash": true}));
    let state = run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(state["open"], json!(true));
    assert_eq!(state["screen"], json!("pause"));
    let list = run(&mut s, "hud.list", json!({}));
    let ids = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        ids(&state["profiles"]),
        list["allowed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(state["current"], list["current"]);
    assert_eq!(state["default"], list["default"]);
    for key in ["rebinding", "refusal"] {
        assert_eq!(state[key], Value::Null, "{key}");
    }
    assert_eq!(state["scroll"], json!(0));
    assert_eq!(state["quit"], json!(false));
    // The engine alone does not know the controls: a host lists them.
    assert_eq!(state["actions"], Value::Null);
    assert_eq!(
        run(&mut s, "ui.state", json!({})),
        state,
        "ui.state is what ui.open answered"
    );
    // Nothing of the world changed, and the simulation runs on.
    assert_eq!(run(&mut s, "sim.state", json!({"hash": true})), before);
    let tick = run(&mut s, "sim.state", json!({}))["tick"]
        .as_u64()
        .unwrap();
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["tick"]
            .as_u64()
            .unwrap(),
        tick + 10
    );
    assert!(s.pause_open());
    // Escape: closed, and nothing closed by itself.
    assert_eq!(
        run(&mut s, "ui.close", json!({})),
        json!({"open": false, "was_open": true})
    );
    assert!(!s.pause_open());
    let closed = run(&mut s, "ui.state", json!({}));
    assert_eq!(
        json!({
            "open": closed["open"],
            "screen": closed["screen"],
            "layout": closed["layout"],
            "closed": closed["closed"]
        }),
        json!({"open": false, "screen": null, "layout": false, "closed": null}),
        "{closed}"
    );
}

#[test]
fn the_inventory_screen_and_the_pause_menu_are_one_screen_at_a_time() {
    let mut s = common::with_inventory(true);
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(s.ui_open_for().is_some());
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(s.ui_open_for(), None, "the inventory screen closed");
    assert_eq!(run(&mut s, "ui.state", json!({}))["screen"], json!("pause"));
    run(
        &mut s,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(!s.pause_open(), "the pause menu closed");
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["screen"],
        json!("inventory")
    );
}

#[test]
fn the_menu_remembers_the_rebind_and_its_scroll() {
    let mut s = common::example();
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    s.pause_arm(Some("fire".to_string()));
    assert_eq!(s.pause_rebinding(), Some("fire"));
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["rebinding"],
        json!("fire")
    );
    s.pause_arm(None);
    assert_eq!(s.pause_rebinding(), None);
    s.pause_refusal(Some("no".to_string()));
    assert_eq!(run(&mut s, "ui.state", json!({}))["refusal"], json!("no"));
    s.pause_scroll(5, 10);
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(5));
    s.pause_scroll(-99, 10);
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(0));
    s.pause_scroll(99, 10);
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["scroll"],
        json!(9),
        "the last row can be the first drawn, no further"
    );
    assert!(!s.take_quit(), "nobody asked to quit");
    // Nothing of this touches a closed menu.
    run(&mut s, "ui.close", json!({}));
    s.pause_arm(Some("fire".to_string()));
    s.pause_scroll(3, 10);
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(s.pause_rebinding(), None, "a menu opens fresh");
    assert_eq!(run(&mut s, "ui.state", json!({}))["scroll"], json!(0));
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = common::example();
    common::refuse(
        &mut s,
        "ui.open",
        json!({"screen": "nope"}),
        &["screen", "inventory", "pause"],
    );
    common::refuse(
        &mut s,
        "ui.open",
        json!({"screen": "pause", "for": "Scout"}),
        &["for", "inventory"],
    );
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    let e = s
        .run("ui.act", &json!({"op": "resume"}))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("ui.act") && e.contains("host") && e.contains("input.bind"),
        "{e}"
    );
    assert!(s.pause_open(), "the menu stays open");
}
