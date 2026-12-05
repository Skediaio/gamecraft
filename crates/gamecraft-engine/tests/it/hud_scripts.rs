//! The interface from scripts (`docs/design/hud.md`, *Bindings* and *Notices*;
//! `docs/design/scenarios.md`, *Scripts*): a HUD widget bound to a world variable (`var.<name>`)
//! shows what a script set, and a notice a script, a trigger or a game master shows
//! (`message.show`) is listed by `hud.state` for its duration, drawn by a `notices` widget, and
//! is never in the state hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::sync::Arc;

/// A flat range with two characters: Scout (tagged `player`) at the origin facing a crate it
/// may search one metre ahead, and Other three metres to the side.
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 3));
    fn run(s: &mut Session, c: &str, p: Value) {
        s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    }
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "tags", "tags": ["player"]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [0, -1], "components": [
            {"type": "interactable", "prompt": "Search"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Other", "at": [3, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100}]}),
    );
    s
}

/// The profile `scores`: a text bound to `var.score`, a bar bound to `var.share`, and a
/// notices widget of three lines, as the one in use.
fn scores_profile(s: &mut Session) {
    let text = json!({"gamecraft_hud": 1, "id": "scores", "widgets": [
        {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.03], "size": 0.024,
         "bind": "var.score", "format": "SCORE {}"},
        {"kind": "bar", "anchor": "top_left", "offset": [0.02, 0.07], "size": 0.012,
         "bind": "var.share", "range": [0, 1], "length": 0.2},
        {"kind": "notices", "anchor": "top", "offset": [0, 0.1], "size": 0.026, "lines": 3,
         "backing": [0, 0, 0, 0.45]}
    ]})
    .to_string();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(Profile::parse(&text, "scores.json").unwrap()),
            pack: Some("t".into()),
        }],
        default: Some("scores".into()),
    });
}

/// `hud.state` for character `for_` with the profile in use.
fn hud_state(s: &mut Session, for_: &str) -> Value {
    s.run("hud.state", &json!({"for": for_}))
        .unwrap_or_else(|e| panic!("hud.state: {e}"))
}

/// The widget of `kind` bound to `bind` in a `hud.state` answer.
fn widget(state: &Value, kind: &str, bind: &str) -> Value {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["kind"] == kind && w["bind"] == bind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} bound to {bind} in {state}"))
}

/// The notices widget of a `hud.state` answer.
fn notices_widget(state: &Value) -> Value {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["kind"] == "notices")
        .cloned()
        .unwrap_or_else(|| panic!("no notices widget in {state}"))
}

/// The texts of the lines a notices widget shows.
fn lines(widget: &Value) -> Vec<String> {
    widget["lines"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|l| l["text"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The texts of the notices `hud.state` lists for a character.
fn listed(state: &Value) -> Vec<String> {
    state["notices"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|n| n["text"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_widget_bound_to_a_variable_shows_what_a_script_set_and_null_before() {
    let mut s = range();
    scores_profile(&mut s);
    // Nothing set: null, and so not drawn; no notices.
    let state = hud_state(&mut s, "Scout");
    let score = widget(&state, "text", "var.score");
    assert!(
        score["value"].is_null() && score["drawn"] == json!(false) && score["text"].is_null(),
        "{score}"
    );
    assert!(!notices_widget(&state)["drawn"].as_bool().unwrap());
    assert_eq!(state["notices"], json!([]));
    // A world that is not played reads the document.
    s.run("var.set", &json!({"name": "score", "value": 7}))
        .unwrap();
    let state = hud_state(&mut s, "Scout");
    let score = widget(&state, "text", "var.score");
    assert_eq!(
        (
            score["value"].clone(),
            score["text"].clone(),
            score["drawn"].clone()
        ),
        (json!(7.0), json!("SCORE 7"), json!(true))
    );
    s.run("var.remove", &json!({"name": "score"})).unwrap();
    assert!(widget(&hud_state(&mut s, "Scout"), "text", "var.score")["value"].is_null());
    // A script counts: every tenth tick the score goes up by one.
    s.run(
        "script.add",
        &json!({
            "id": "scorer",
            "when": {"event": "tick", "period_ticks": 10},
            "source": r#"emit("var.set", #{name: "score", add: 1});"#
        }),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    assert!(widget(&hud_state(&mut s, "Scout"), "text", "var.score")["value"].is_null());
    s.run("sim.step", &json!({"ticks": 25})).unwrap();
    let state = hud_state(&mut s, "Scout");
    let score = widget(&state, "text", "var.score");
    assert_eq!(
        (
            score["value"].clone(),
            score["text"].clone(),
            score["drawn"].clone()
        ),
        (json!(2.0), json!("SCORE 2"), json!(true)),
        "set at ticks 10 and 20"
    );
    // The same for the other character: a variable is the world's, not the character's.
    let other = hud_state(&mut s, "Other");
    assert_eq!(
        widget(&other, "text", "var.score")["text"],
        json!("SCORE 2")
    );
    // A bar reads a number; a text where the bar wants one is not drawn.
    s.run("var.set", &json!({"name": "share", "value": 0.25}))
        .unwrap();
    let state = hud_state(&mut s, "Scout");
    let bar = widget(&state, "bar", "var.share");
    assert_eq!(
        (bar["strength"].clone(), bar["drawn"].clone()),
        (json!(0.25), json!(true))
    );
    s.run("var.set", &json!({"name": "share", "value": "a quarter"}))
        .unwrap();
    let state = hud_state(&mut s, "Scout");
    let bar = widget(&state, "bar", "var.share");
    assert!(
        bar["drawn"] == json!(false) && bar["strength"].is_null(),
        "{bar}"
    );
    // A variable gone reads null again.
    s.run("var.remove", &json!({"name": "score"})).unwrap();
    assert!(widget(&hud_state(&mut s, "Scout"), "text", "var.score")["value"].is_null());
}

#[test]
fn a_notice_from_a_script_is_listed_for_its_duration_in_ticks_and_leaves_the_hash_alone() {
    let mut s = range();
    scores_profile(&mut s);
    s.run(
        "script.add",
        &json!({
            "id": "welcome",
            "when": {"event": "start"},
            "source": r#"emit("message.show", #{text: "Find the crate.", seconds: 2, role: "objective"});"#
        }),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let state = hud_state(&mut s, "Scout");
    let shown = state["notices"].as_array().expect("notices");
    assert_eq!(shown.len(), 1, "{state}");
    let notice = &shown[0];
    assert_eq!(notice["text"], json!("Find the crate."));
    assert_eq!(notice["role"], json!("objective"));
    assert_eq!(
        (notice["shown_at_s"].clone(), notice["until_s"].clone()),
        (json!(0.0), json!(2.0))
    );
    assert!(
        (notice["left_s"].as_f64().unwrap() - 2.0).abs() < 1e-9,
        "{notice}"
    );
    let widget = notices_widget(&state);
    assert_eq!(
        (widget["drawn"].clone(), widget["lines"][0]["role"].clone()),
        (json!(true), json!("objective"))
    );
    assert_eq!(lines(&widget), ["Find the crate."]);
    // One and a half seconds on (90 ticks): half a second left.
    s.run("sim.step", &json!({"ticks": 90})).unwrap();
    let state = hud_state(&mut s, "Scout");
    assert_eq!(listed(&state), ["Find the crate."]);
    assert!(
        (state["notices"][0]["left_s"].as_f64().unwrap() - 0.5).abs() < 1e-9,
        "{state}"
    );
    // Tick 114: still showing; the tick it ends on (120) is the first without it.
    s.run("sim.step", &json!({"ticks": 24})).unwrap();
    assert_eq!(listed(&hud_state(&mut s, "Scout")), ["Find the crate."]);
    s.run("sim.step", &json!({"ticks": 6})).unwrap();
    let state = hud_state(&mut s, "Scout");
    assert_eq!(state["notices"], json!([]));
    let widget = notices_widget(&state);
    assert_eq!(
        (widget["drawn"].clone(), lines(&widget).len()),
        (json!(false), 0)
    );
    // A notice is never in the state hash: a message the game master shows changes no hash,
    // before or after the steps that follow.
    let mut with = range();
    scores_profile(&mut with);
    with.run("sim.start", &json!({})).unwrap();
    let mut without = range();
    scores_profile(&mut without);
    without.run("sim.start", &json!({})).unwrap();
    let hash = |s: &mut Session| s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    let before = hash(&mut with);
    with.run(
        "message.show",
        &json!({"text": "Hello.", "role": "warning"}),
    )
    .unwrap();
    assert_eq!(hash(&mut with), before, "a message changes no hash");
    assert_eq!(listed(&hud_state(&mut with, "Scout")), ["Hello."]);
    with.run("sim.step", &json!({"ticks": 100})).unwrap();
    without.run("sim.step", &json!({"ticks": 100})).unwrap();
    let (with_hash, without_hash) = (hash(&mut with), hash(&mut without));
    assert_eq!(with_hash, without_hash);
}

#[test]
fn notices_go_to_whom_they_are_addressed_and_come_from_a_trigger_and_the_game_master() {
    let mut s = range();
    scores_profile(&mut s);
    // A trigger's step is checked against the command's spec when it is added.
    let error = s
        .run(
            "trigger.add",
            &json!({"id": "bad", "when": {"event": "interact", "target": "Crate"}, "do": [
                {"command": "message.show", "params": {"text": "x", "role": "nope"}}
            ]}),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("role"), "{error}");
    s.run(
        "trigger.add",
        &json!({"id": "searched", "when": {"event": "interact", "target": "Crate"}, "do": [
            {"command": "message.show", "params": {"text": "The crate is empty.", "to": "$who",
                                                    "seconds": 3, "role": "warning"}},
            {"command": "var.set", "params": {"name": "score", "add": 5}}
        ]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("message.show", &json!({"text": "All hear this."}))
        .unwrap();
    s.run(
        "message.show",
        &json!({"text": "Only you.", "to": "Scout", "role": "warning"}),
    )
    .unwrap();
    s.run(
        "message.show",
        &json!({"text": "For the team.", "to": "tag:player", "seconds": 3}),
    )
    .unwrap();
    let scout = hud_state(&mut s, "Scout");
    assert_eq!(
        listed(&scout),
        ["All hear this.", "Only you.", "For the team."]
    );
    assert_eq!(
        lines(&notices_widget(&scout)),
        ["For the team.", "Only you.", "All hear this."],
        "the widget stacks the newest first"
    );
    let other = hud_state(&mut s, "Other");
    assert_eq!(
        listed(&other),
        ["All hear this."],
        "only what is for everyone"
    );
    assert_eq!(lines(&notices_widget(&other)), ["All hear this."]);
    // The messages of `sim.state` carry the role too.
    let messages = s.run("sim.state", &json!({})).unwrap()["messages"].clone();
    assert_eq!(messages[1]["role"], json!("warning"));
    assert!(messages[0]["role"].is_null());
    // A trigger's step: the one who searched is told, in the step's role.
    s.run("sim.input", &json!({"entity": "Scout", "interact": true}))
        .unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("sim.input", &json!({"entity": "Scout", "interact": false}))
        .unwrap();
    assert!(
        step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["trigger"] == "searched"),
        "{step}"
    );
    let scout = hud_state(&mut s, "Scout");
    assert_eq!(
        listed(&scout).last().map(String::as_str),
        Some("The crate is empty.")
    );
    assert_eq!(scout["notices"][3]["role"], json!("warning"));
    assert_eq!(
        widget(&scout, "text", "var.score")["text"],
        json!("SCORE 5")
    );
    assert_eq!(
        lines(&notices_widget(&scout)),
        ["The crate is empty.", "For the team.", "Only you."]
    );
    let other = hud_state(&mut s, "Other");
    assert_eq!(listed(&other), ["All hear this."]);
    // At most `lines` lines are drawn, the newest first; everything showing is listed.
    for i in 0..3 {
        s.run("message.show", &json!({"text": format!("Extra {i}.")}))
            .unwrap();
    }
    let scout = hud_state(&mut s, "Scout");
    assert_eq!(listed(&scout).len(), 7);
    assert_eq!(
        lines(&notices_widget(&scout)),
        ["Extra 2.", "Extra 1.", "Extra 0."]
    );
}

#[test]
fn bad_parameters_name_the_field() {
    let mut s = range();
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "message.show",
        json!({"text": "x", "role": "nope"}),
        &["role", "warning"],
    );
    refuse(
        &mut s,
        "message.show",
        json!({"text": "x", "seconds": 0}),
        &["seconds"],
    );
    refuse(
        &mut s,
        "message.show",
        json!({"role": "warning"}),
        &["text"],
    );
}
