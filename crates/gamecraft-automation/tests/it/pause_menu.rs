//! The pause menu, on the host's side (`docs/design/ui.md`): `ui.act` on the open menu. Every
//! change is the command an agent would send: a profile switched in the menu is what `hud.set`
//! does, a rebind (with a key, or the key pressed while the menu waits) is what `input.bind`
//! does; `ui.state` lists the controls as the menu shows them; a picture of the menu is
//! `view.render`'s `ui: "pause"`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{err, host, host_with_pictures, ok};
use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
use serde_json::{Value, json};
use std::sync::Arc;

fn profile(id: &str) -> Arc<Profile> {
    let text = json!({"gamecraft_hud": 1, "id": id, "widgets": [
        {"kind": "text", "bind": "stance", "format": "{upper}"}]})
    .to_string();
    Arc::new(Profile::parse(&text, "x.json").unwrap())
}

/// A host of the example world with two profiles, `one` (the default) and `two`.
fn with_profiles() -> gamecraft_automation::Host {
    let mut h = host();
    h.session_mut().set_hud_catalog(HudCatalog {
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
    h
}

fn open(h: &mut gamecraft_automation::Host) -> Value {
    ok(h, "ui.open", json!({"screen": "pause"}))
}

/// A volume set in the menu is `audio.player.set`, sent as an agent would, and the menu
/// shows the player's volumes.
#[test]
fn a_volume_in_the_menu_is_the_player_s_own_and_the_command_an_agent_would_send() {
    let mut h = host();
    open(&mut h);
    let state = state(&mut h);
    assert_eq!(state["mixer"][0]["bus"], json!("master"));
    assert_eq!(state["mixer"][1]["volume"], json!(1.0));
    let r = act(
        &mut h,
        json!({"op": "volume", "bus": "music", "volume": 0.25}),
    );
    assert_eq!(
        r["sent"][0],
        json!({"command": "audio.player.set", "params": {"bus": "music", "volume": 0.25},
               "ok": true, "result": {"bus": "music", "volume": 0.25}})
    );
    assert_eq!(r["mixer"][1]["volume"], json!(0.25));
    assert_eq!(r["refusal"], json!(null));
    assert_eq!(h.session().player_volume("music"), 0.25);
    assert!(h.session().document().audio.is_none(), "never the world's");
    assert_eq!(h.menu_view().unwrap().mixer.len(), 4);
    // What the command refuses is the menu's refusal.
    let r = act(
        &mut h,
        json!({"op": "volume", "bus": "nope", "volume": 0.5}),
    );
    assert_eq!(r["sent"][0]["ok"], json!(false), "{r}");
    assert!(r["refusal"].as_str().unwrap().contains("`bus`"), "{r}");
    let e = err(
        &mut h,
        "ui.act",
        json!({"op": "volume", "bus": "music", "volume": 2}),
    );
    assert!(e.contains("`volume`"), "{e}");
    let e = err(&mut h, "ui.act", json!({"op": "volume", "volume": 0.5}));
    assert!(e.contains("`bus`"), "{e}");
}

fn act(h: &mut gamecraft_automation::Host, params: Value) -> Value {
    ok(h, "ui.act", params)
}

fn state(h: &mut gamecraft_automation::Host) -> Value {
    ok(h, "ui.state", json!({}))
}

/// The listing of one action in `input.actions`' answer.
fn find<'a>(listed: &'a Value, id: &str) -> &'a Value {
    listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed: {listed}"))
}

#[test]
fn a_profile_switched_in_the_menu_is_what_hud_set_does() {
    let mut menu = with_profiles();
    let mut agent = with_profiles();
    let listed = ok(&mut menu, "hud.list", json!({}));
    let shown = open(&mut menu);
    let ids: Vec<&str> = shown["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["one", "two", "builtin"],
        "the engine's own is always there"
    );
    assert_eq!(shown["profiles"][0]["name"], "one");
    assert_eq!(shown["current"], listed["current"]);
    assert_eq!(shown["default"], "one");
    // The menu chooses `two` as an agent's hud.set does.
    let answer = act(&mut menu, json!({"op": "hud", "profile": "two"}));
    let direct = ok(&mut agent, "hud.set", json!({"profile": "two"}));
    assert_eq!(answer["sent"][0]["command"], json!("hud.set"), "{answer}");
    assert_eq!(answer["sent"][0]["params"], json!({"profile": "two"}));
    assert_eq!(answer["sent"][0]["ok"], json!(true));
    assert_eq!(answer["sent"][0]["result"], direct);
    assert_eq!(answer["current"], direct["current"]);
    assert_eq!(answer["refusal"], Value::Null);
    assert_eq!(
        state(&mut menu)["current"],
        ok(&mut agent, "hud.list", json!({}))["current"]
    );
    assert_eq!(
        ok(&mut menu, "hud.list", json!({})),
        ok(&mut agent, "hud.list", json!({})),
        "the menu leaves the profiles as the command does"
    );
    // Refused as the command refuses: the world allows `one` only.
    ok(&mut menu, "view.set", json!({"hud_profiles": ["one"]}));
    ok(&mut agent, "view.set", json!({"hud_profiles": ["one"]}));
    let answer = act(&mut menu, json!({"op": "hud", "profile": "two"}));
    let refused = err(&mut agent, "hud.set", json!({"profile": "two"}));
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert_eq!(answer["sent"][0]["error"], json!(refused));
    assert_eq!(answer["refusal"], json!(refused));
    assert_eq!(answer["current"], "one", "the one in use stays");
    assert_eq!(state(&mut menu)["refusal"], json!(refused));
    // The next change that goes through clears the refusal.
    act(&mut menu, json!({"op": "hud", "profile": "one"}));
    assert_eq!(state(&mut menu)["refusal"], Value::Null);
}

#[test]
fn a_rebind_in_the_menu_is_what_input_bind_does() {
    let mut menu = host();
    let mut agent = host();
    open(&mut menu);
    // With the key: input.bind, replace on.
    let answer = act(
        &mut menu,
        json!({"op": "rebind", "action": "reload", "key": "KeyT"}),
    );
    // The list sends a pick, `replace: "device"` (2026-12-27): the other devices' keys stand.
    let direct = ok(
        &mut agent,
        "input.bind",
        json!({"action": "reload", "binding": "KeyT", "replace": "device"}),
    );
    assert_eq!(
        answer["sent"][0]["command"],
        json!("input.bind"),
        "{answer}"
    );
    assert_eq!(
        answer["sent"][0]["params"],
        json!({"action": "reload", "binding": "KeyT", "replace": "device"})
    );
    assert_eq!(answer["sent"][0]["result"], direct);
    let (menu_actions, agent_actions) = (
        ok(&mut menu, "input.actions", json!({})),
        ok(&mut agent, "input.actions", json!({})),
    );
    assert_eq!(menu_actions, agent_actions, "the controls are the same");
    assert_eq!(find(&menu_actions, "reload")["source"], "user");
    let row = state(&mut menu)["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "reload")
        .cloned()
        .unwrap();
    assert_eq!(row["keys"], json!(["T"]), "as a person reads it");
    assert_eq!(row["label"], "Reload");
    // Without the key: the menu waits for the key pressed, which binds the same way.
    let answer = act(&mut menu, json!({"op": "rebind", "action": "fire"}));
    assert_eq!(answer["sent"], json!([]));
    assert_eq!(answer["rebinding"], json!("fire"));
    let pressed = menu.press_for_rebind("KeyG").unwrap();
    // A pick: `replace: "device"`, as the list sends it.
    let direct = ok(
        &mut agent,
        "input.bind",
        json!({"action": "fire", "binding": "KeyG", "replace": "device"}),
    );
    assert_eq!(pressed["command"], json!("input.bind"));
    assert_eq!(pressed["ok"], json!(true), "{pressed}");
    assert_eq!(pressed["result"], direct);
    assert_eq!(menu.press_for_rebind("KeyH"), None, "no rebind waits");
    assert_eq!(state(&mut menu)["rebinding"], Value::Null);
    assert_eq!(
        ok(&mut menu, "input.actions", json!({})),
        ok(&mut agent, "input.actions", json!({})),
    );
    // A key that is no input is refused as the command refuses it; the wait is over and the
    // menu shows why.
    act(&mut menu, json!({"op": "rebind", "action": "jump"}));
    let pressed = menu.press_for_rebind("Nope").unwrap();
    let refused = err(
        &mut agent,
        "input.bind",
        json!({"action": "jump", "binding": "Nope", "replace": "device"}),
    );
    assert_eq!(pressed["ok"], json!(false), "{pressed}");
    assert_eq!(pressed["error"], json!(refused));
    let after = state(&mut menu);
    assert_eq!(after["rebinding"], Value::Null);
    assert_eq!(after["refusal"], json!(refused));
    // Calling it off, and an action there is not.
    act(&mut menu, json!({"op": "rebind", "action": "jump"}));
    act(&mut menu, json!({"op": "cancel_rebind"}));
    assert_eq!(state(&mut menu)["rebinding"], Value::Null);
    let e = err(
        &mut menu,
        "ui.act",
        json!({"op": "rebind", "action": "nope"}),
    );
    assert!(
        e.contains("`action`") && e.contains("unknown action `nope`"),
        "{e}"
    );
    assert_eq!(
        err(&mut menu, "ui.act", json!({"op": "rebind"})),
        "ui.act: `action` is needed for the op \"rebind\"",
        "a bad op names the parameter"
    );
    // What was asked is checked as the command checks it: the op's list names the menu's ops.
    let e = err(&mut menu, "ui.act", json!({"op": "sideways"}));
    assert!(e.contains("\"resume\"") && e.contains("\"quit\""), "{e}");
    let e = err(&mut menu, "ui.act", json!({"op": 3}));
    assert!(
        e.starts_with("ui.act: bad parameters") && e.contains("op"),
        "{e}"
    );
}

#[test]
fn the_menu_lists_the_controls_scrolls_and_quits_once() {
    let mut h = host();
    let shown = open(&mut h);
    assert!(
        shown["actions"].as_array().is_some_and(|a| !a.is_empty()),
        "the host lists the controls in ui.open's answer too: {shown}"
    );
    let shown = state(&mut h);
    let jump = find(&shown, "jump");
    assert_eq!(
        jump["keys"].as_array().unwrap().first(),
        Some(&json!("Space"))
    );
    assert_eq!(jump["group"], "movement");
    let rows = shown["actions"].as_array().unwrap().len();
    assert!(rows > 20, "{rows} actions listed");
    assert_eq!(shown["scroll"], json!(0));
    act(&mut h, json!({"op": "scroll", "by": 3}));
    assert_eq!(state(&mut h)["scroll"], json!(3));
    act(&mut h, json!({"op": "scroll", "by": -99}));
    assert_eq!(state(&mut h)["scroll"], json!(0));
    act(&mut h, json!({"op": "scroll", "by": 99_999}));
    assert_eq!(state(&mut h)["scroll"], json!(rows - 1));
    assert_eq!(state(&mut h)["quit"], json!(false));
    act(&mut h, json!({"op": "quit"}));
    assert_eq!(state(&mut h)["quit"], json!(true));
    assert!(h.session_mut().take_quit());
    assert!(!h.session_mut().take_quit(), "asked once");
    // Escape, or Resume: closed; the pause screen's ui.act is then the inventory's.
    let closed = act(&mut h, json!({"op": "resume"}));
    assert_eq!(closed["open"], json!(false));
    assert_eq!(closed["screen"], Value::Null);
    assert!(!h.session().menu_open());
    let e = err(&mut h, "ui.act", json!({"op": "resume"}));
    assert!(
        e.contains("resume") && e.contains("take_all"),
        "the inventory screen's ui.act now: {e}"
    );
    // The inventory screen is the other screen: one at a time.
    ok(
        &mut h,
        "entity.set_component",
        json!({"id": "Scout", "component": {"type": "container", "slots": [
            {"name": "pouch", "max_count": 2}]}}),
    );
    ok(
        &mut h,
        "ui.open",
        json!({"screen": "inventory", "for": "Scout"}),
    );
    assert!(h.session().ui_open_for().is_some());
    open(&mut h);
    assert_eq!(h.session().ui_open_for(), None);
}

#[test]
fn a_picture_of_the_menu_is_view_render_with_ui_pause() {
    let (mut h, seen) = host_with_pictures(host());
    let picture = ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "pause"}),
    );
    assert_eq!(picture["ui"]["screen"], json!("pause"));
    assert_eq!(picture["ui"]["menu"], json!("pause"));
    let request = seen.borrow().last().unwrap().request.clone();
    assert!(request.ui.is_none(), "one screen on a picture");
    let menu = request
        .menu
        .as_ref()
        .expect("the pause menu over the picture");
    assert_eq!(menu.view.screen, "pause");
    assert_eq!(menu.view.current, "builtin");
    assert_eq!(menu.view.rebinding, None);
    // Open, with a rebind waiting and a refusal: the picture shows them.
    open(&mut h);
    act(&mut h, json!({"op": "rebind", "action": "jump"}));
    act(&mut h, json!({"op": "scroll", "by": 2}));
    ok(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "pause"}),
    );
    let request = seen.borrow().last().unwrap().request.clone();
    let menu = request
        .menu
        .as_ref()
        .expect("the pause menu over the picture");
    assert_eq!(menu.view.rebinding.as_deref(), Some("jump"));
    assert_eq!(menu.view.scroll, 2);
    assert_eq!(
        menu.view.actions.as_ref().unwrap().len(),
        // Every one but the keys of a menu's tabs, which no menu here has (2026-12-23).
        h.controls().listed().len() - 2
    );
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "pause", "for": "Scout"}),
    );
    assert!(e.contains("`for` and `other` go with `ui`"), "{e}");
    let e = err(
        &mut h,
        "view.render",
        json!({"width": 1280, "height": 720, "ui": "nope"}),
    );
    assert!(e.contains("`ui` is") && e.contains("pause"), "{e}");
}
