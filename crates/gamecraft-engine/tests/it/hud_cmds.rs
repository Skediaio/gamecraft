//! The HUD's commands and bindings: `hud.list`, `hud.set`, `hud.state`, `hud.check`.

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

/// A flat range: a shooter with a six round magazine at the origin facing north, and a crate
/// with a prompt one metre in front of it.
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "launcher", "dispersion_mrad": 0, "rate_s": 0.2, "magazine": 6}]}),
    );
    run(
        "entity.add",
        json!({"name": "Crate", "at": [0, -1], "components": [
            {"type": "interactable", "prompt": "Search"}]}),
    );
    s
}

fn widgets(s: &mut Session, profile: &str) -> Vec<Value> {
    let r = s
        .run("hud.state", &json!({"for": "Shooter", "profile": profile}))
        .unwrap();
    r["widgets"].as_array().unwrap().clone()
}

/// The widget of `kind` bound to `bind` (the first).
fn widget(list: &[Value], kind: &str, bind: &str) -> Value {
    list.iter()
        .find(|w| w["kind"] == kind && w["bind"] == bind)
        .cloned()
        .unwrap_or_else(|| panic!("no {kind} bound to {bind} in {list:?}"))
}

fn profile(id: &str) -> Arc<Profile> {
    let text = json!({"gamecraft_hud": 1, "id": id, "widgets": [
        {"kind": "text", "bind": "stance", "format": "{upper}"}]})
    .to_string();
    Arc::new(Profile::parse(&text, "x.json").unwrap())
}

#[test]
fn list_always_has_the_builtin_profile_and_says_what_is_in_use() {
    let mut s = range();
    let r = s.run("hud.list", &json!({})).unwrap();
    assert_eq!(r["current"], "builtin");
    assert_eq!(r["profiles"][0]["id"], "builtin");
    assert!(r["profiles"][0]["pack"].is_null());
    assert_eq!(r["allowed"], json!(["builtin"]));
}

#[test]
fn bindings_read_the_character_in_the_document_and_in_play() {
    let mut s = range();
    // Not played: the document's magazine, no interactable, no memory.
    let list = widgets(&mut s, "builtin");
    let rounds = widget(&list, "text", "weapon.magazine.share");
    assert_eq!(rounds["value"], json!(1.0));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let list = widgets(&mut s, "builtin");
    assert_eq!(
        widget(&list, "text", "weapon.magazine.share")["drawn"],
        json!(false),
        "no shot lately: the magazine is not shown"
    );
    s.run("sim.input", &json!({"entity": "Shooter", "fire": true}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    s.run("sim.input", &json!({"entity": "Shooter", "fire": false}))
        .unwrap();
    let list = widgets(&mut s, "builtin");
    let share = widget(&list, "text", "weapon.magazine.share");
    assert_eq!(
        share["drawn"],
        json!(true),
        "a shot lately shows the magazine"
    );
    assert!(share["value"].as_f64().unwrap() < 1.0, "{share}");
    // The checked magazine is remembered for three seconds, outside the hash.
    s.run("sim.step", &json!({"ticks": 400})).unwrap();
    let hash = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    s.run("hud.check", &json!({"entity": "Shooter"})).unwrap();
    let again = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    assert_eq!(hash, again, "hud.check does not touch the state hash");
    assert_eq!(
        widget(&widgets(&mut s, "builtin"), "text", "weapon.magazine.share")["drawn"],
        json!(true)
    );
    s.run("sim.step", &json!({"ticks": 400})).unwrap();
    assert_eq!(
        widget(&widgets(&mut s, "builtin"), "text", "weapon.magazine.share")["drawn"],
        json!(false),
        "the memory fades"
    );
}

#[test]
fn the_interact_prompt_reads_the_interactable_in_reach_and_null_without_one() {
    let mut s = range();
    let sample = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "p", "widgets": [
            {"kind": "prompt", "bind": "interact.prompt", "key_action": "interact"}]})
        .to_string(),
        "p.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(sample),
            pack: Some("t".into()),
        }],
        default: Some("p".into()),
    });
    assert_eq!(s.run("hud.list", &json!({})).unwrap()["current"], "p");
    let before = widgets(&mut s, "p");
    assert!(before[0]["value"].is_null() && before[0]["drawn"] == json!(false));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let now = widgets(&mut s, "p");
    assert_eq!(now[0]["value"], "Search", "{now:?}");
    assert_eq!(now[0]["text"], "Search");
    assert_eq!(now[0]["drawn"], json!(true));
}

#[test]
fn hud_set_chooses_and_refuses_what_the_world_does_not_allow() {
    let mut s = range();
    s.set_hud_catalog(HudCatalog {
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
    let hash = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(
        s.run("hud.set", &json!({"profile": "two"})).unwrap()["current"],
        "two"
    );
    assert_eq!(s.run("hud.list", &json!({})).unwrap()["current"], "two");
    assert_eq!(
        hash,
        s.run("world.inspect", &json!({"entities": false})).unwrap()
    );
    s.run("view.set", &json!({"hud_profiles": ["one"]}))
        .unwrap();
    let list = s.run("hud.list", &json!({})).unwrap();
    assert_eq!(list["allowed"], json!(["one"]));
    assert_eq!(
        list["current"], "one",
        "the choice is no longer allowed: the default is"
    );
    refuse(
        &mut s,
        "hud.set",
        json!({"profile": "two"}),
        &["two", "allowed", "one"],
    );
    refuse(
        &mut s,
        "hud.set",
        json!({"profile": "nope"}),
        &["profile", "one", "two", "builtin"],
    );
    s.run("view.set", &json!({"hud_profiles": []})).unwrap();
    assert_eq!(
        s.run("hud.list", &json!({})).unwrap()["allowed"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = range();
    refuse(&mut s, "hud.set", json!({}), &["profile"]);
    let e = s
        .run("hud.state", &json!({"view": "sideways"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("view"), "{e}");
    let e = s
        .run("hud.state", &json!({"profile": "nope"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("profile") && e.contains("builtin"), "{e}");
    refuse(&mut s, "hud.check", json!({}), &["simulation"]);
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "hud.check",
        json!({"entity": "Crate"}),
        &["entity", "character"],
    );
}
