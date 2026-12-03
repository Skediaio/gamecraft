//! The weapons a character carries in named slots (`docs/design/held-weapon.md`, *Carried in
//! slots*): the slot in the hands acts, an input's `weapon` switches it through
//! `sim.input` (the next, the previous, by name or by index), `sim.state` lists what is carried,
//! a `weapon` event and a trigger see a switch, the journal replays it, `query.aim` takes the
//! launcher in the hands, and a refused ask names the parameter, the slot and the slots.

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
use gamecraft_engine::Session;
use gamecraft_engine::journal::Journal;
use gamecraft_world::{Component, VarValue, World};
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn scout_id(s: &Session) -> u64 {
    s.current_world()
        .entities()
        .find(|e| e.name == "Scout")
        .map(|e| e.id.0)
        .unwrap()
}

/// A flat range with `Scout`, who carries a rifle and a sidearm (drawn in 0.5 s), and `Post`,
/// a launcher on a post: what a plain launcher does must not change.
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "weapons", "active": 0, "slots": [
                {"name": "rifle", "launcher": {"muzzle_velocity_mps": 800, "magazine": 30,
                 "ballistic_coefficient": 199.6, "dispersion_mrad": 0,
                 "fire_modes": ["semi", "auto"], "zeros_m": [100, 200]}},
                {"name": "sidearm", "switch_s": 0.5,
                 "launcher": {"muzzle_velocity_mps": 360, "magazine": 8, "dispersion_mrad": 0}}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Post", "at": [5, 0], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 120, "dispersion_mrad": 0}]}),
    );
    s
}

fn playing() -> Session {
    let mut s = range();
    run(&mut s, "sim.start", json!({}));
    s
}

/// The character `Scout` as `sim.state` lists it.
fn scout(s: &mut Session) -> Value {
    let id = scout_id(s);
    let state = run(s, "sim.state", json!({}));
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no character {id} in {state}"))
}

/// The `weapon` events of `events`, as (who, from, to).
fn switches(events: &Value) -> Vec<(u64, String, String)> {
    events
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "weapon")
        .map(|e| {
            (
                e["who"].as_u64().unwrap(),
                e["from"].as_str().unwrap().to_owned(),
                e["to"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn an_input_switches_the_slot_in_the_hands_and_the_state_says_what_is_carried() {
    let mut s = playing();
    let id = scout_id(&s);
    let c = scout(&mut s);
    assert_eq!(
        c["weapons"],
        json!({"active": 0, "slots": [{"name": "rifle", "rounds": 30}, {"name": "sidearm", "rounds": 8}]}),
        "the document's slot is in the hands, nothing under way"
    );
    assert_eq!(c["magazine"]["left"], 30, "the rifle's");
    assert_eq!(c["zero_m"], json!(100.0), "the rifle's first setting");
    assert_eq!(c["fire_mode"], "semi", "the first of its declared modes");
    // Next: the sidearm is in the hands at once, and says how long it cannot fire.
    let stored = run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "next"}),
    );
    assert_eq!(
        stored["weapon"],
        json!("next"),
        "the press is kept until its tick"
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        switches(&step["events"]),
        vec![(id, "rifle".to_owned(), "sidearm".to_owned())]
    );
    let c = scout(&mut s);
    assert_eq!(
        c["weapons"],
        json!({"active": 1, "switching_s": 0.5, "slots": [{"name": "rifle", "rounds": 30}, {"name": "sidearm", "rounds": 8}]}),
    );
    assert_eq!(
        c["magazine"]["left"], 8,
        "the sidearm's magazine is in the hands"
    );
    assert!(
        c.get("fire_mode").is_none(),
        "the sidearm declares no modes"
    );
    assert!(c.get("zero_m").is_none(), "and no zeroes");
    let stored = run(&mut s, "sim.input", json!({"entity": "Scout"}))["weapon"].clone();
    assert_eq!(
        stored,
        Value::Null,
        "the tick that took the press cleared it"
    );
    // 0.5 s on, the switch is over: nothing is said of it.
    run(&mut s, "sim.step", json!({"ticks": 29}));
    assert_eq!(scout(&mut s)["weapons"]["switching_s"], json!(1.0 / 60.0));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = scout(&mut s);
    assert!(c["weapons"].get("switching_s").is_none(), "{c}");
    // By index: back to the rifle, whose settings are its own.
    run(&mut s, "sim.input", json!({"entity": "Scout", "weapon": 0}));
    run(&mut s, "sim.step", json!({"ticks": 48}));
    let c = scout(&mut s);
    assert_eq!(c["weapons"]["active"], 0);
    assert_eq!(c["magazine"]["left"], 30);
    assert_eq!(c["fire_mode"], "semi", "the rifle's own mode");
    assert_eq!(c["zero_m"], json!(100.0), "the rifle's zero again");
    // By name, and refused when it is the slot in the hands: nothing happens, no event.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "rifle"}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(switches(&step["events"]).is_empty());
    assert_eq!(scout(&mut s)["weapons"]["active"], 0);
    // The plain launcher on the post is untouched by all this.
    assert_eq!(
        scout(&mut s)["weapons"]["slots"].as_array().unwrap().len(),
        2
    );
}

#[test]
fn refused_asks_name_the_parameter_the_slot_and_the_slots() {
    let mut s = playing();
    for (ask, needles) in [
        (
            json!("knife"),
            vec!["`weapon`", "`knife`", "`rifle`, `sidearm`", "Scout"],
        ),
        (json!(2), vec!["`weapon`", "slot 2", "2 slots, 0 to 1"]),
        (json!(-1), vec!["`weapon`"]),
        (json!(1.5), vec!["`weapon`"]),
        (json!(true), vec!["`weapon`", "next"]),
        (json!({"name": "rifle"}), vec!["`weapon`"]),
    ] {
        let e = refuse(
            &mut s,
            "sim.input",
            json!({"entity": "Scout", "weapon": ask.clone()}),
            &needles[..],
        );
        assert!(e.to_string().contains("weapon"), "{ask}: {e}");
    }
    // A character with a plain launcher carries nothing to switch.
    let mut plain = Session::new(World::new("Plain", 3));
    run(
        &mut plain,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        &mut plain,
        "entity.add",
        json!({"name": "Guard", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "launcher", "magazine": 5}]}),
    );
    run(&mut plain, "sim.start", json!({}));
    let _ = refuse(
        &mut plain,
        "sim.input",
        json!({"entity": "Guard", "weapon": "next"}),
        &["`weapon`", "`weapons`", "Guard"],
    );
    // An entity that is not there.
    let _ = refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Nobody", "weapon": "next"}),
        &["Nobody"],
    );
}

#[test]
fn a_trigger_sees_a_weapon_event_and_the_journal_replays_a_switch() {
    let mut s = playing();
    let id = scout_id(&s);
    run(
        &mut s,
        "trigger.add",
        json!({"id": "sidearm-drawn", "once": false,
                "when": {"event": "weapon", "who": "Scout", "to": "sidearm"},
                "do": [{"command": "var.set", "params": {"name": "drawn", "add": 1}}]}),
    );
    run(&mut s, "var.set", json!({"name": "drawn", "value": 0}));
    run(&mut s, "sim.step", json!({"ticks": 2}));
    assert_eq!(s.current_world().vars["drawn"], VarValue::Number(0.0));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "next"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(s.current_world().vars["drawn"], VarValue::Number(1.0));
    // Into the rifle: the trigger waits for the sidearm.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "previous"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 48}));
    assert_eq!(s.current_world().vars["drawn"], VarValue::Number(1.0));
    assert_eq!(scout(&mut s)["weapons"]["active"], 0);
    // The journal has the two presses, and replays them to the same hash at every entry.
    let journal: &Journal = s.journal().unwrap();
    let presses: Vec<&Value> = journal
        .entries
        .iter()
        .filter(|e| e.command == "sim.input")
        .map(|e| &e.params)
        .collect();
    assert_eq!(
        presses,
        &[
            &json!({"entity": "Scout", "weapon": "next"}),
            &json!({"entity": "Scout", "weapon": "previous"})
        ]
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    let end = journal.end.clone().unwrap();
    assert_eq!(Some(replay.hash.clone()), Some(end.hash.clone()));
    // Through the file format too.
    let back = Journal::from_json(&journal.to_json().unwrap()).unwrap();
    assert_eq!(back.replay(None).unwrap().divergence, None);
    let _ = id;
}

#[test]
fn query_aim_takes_the_launcher_in_the_hands() {
    // Not playing: the document's active slot.
    let mut s = range();
    let rifle = run(
        &mut s,
        "query.aim",
        json!({"from": "Scout", "to": [0, 0, -200]}),
    );
    run(&mut s, "sim.start", json!({}));
    let live = run(
        &mut s,
        "query.aim",
        json!({"from": "Scout", "to": [0, 0, -200]}),
    );
    assert_eq!(live["time_of_flight_s"], rifle["time_of_flight_s"]);
    // The sidearm in the hands: slower, so longer.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "sidearm"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let sidearm = run(
        &mut s,
        "query.aim",
        json!({"from": "Scout", "to": [0, 0, -200]}),
    );
    assert!(
        sidearm["time_of_flight_s"].as_f64().unwrap()
            > rifle["time_of_flight_s"].as_f64().unwrap() * 1.5,
        "rifle {} sidearm {}",
        rifle["time_of_flight_s"],
        sidearm["time_of_flight_s"]
    );
    // The document still says the rifle is active, and is not changed by the switch.
    let w = s.current_world();
    let scout = w.entities().find(|e| e.name == "Scout").unwrap();
    let Component::Weapons(weapons) = scout
        .components
        .iter()
        .find(|c| matches!(c, Component::Weapons(_)))
        .unwrap()
    else {
        panic!("weapons")
    };
    assert_eq!(weapons.active, 0);
}

/// A flat range with `Scout`, who carries a rifle with a bolt and a selector lever and a
/// sidearm with a lever and nothing else: the parts of the launcher in the hands.
fn parts_range() -> Session {
    let mut s = Session::new(World::new("Range", 9));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "weapons", "active": 0, "slots": [
                {"name": "rifle", "launcher": {
                    "muzzle_velocity_mps": 800, "magazine": 30, "ballistic_coefficient": 199.6,
                    "dispersion_mrad": 0, "rate_s": 0.1, "fire_modes": ["semi", "auto"],
                    "parts": {
                        "bolt": {"node": "bolt_carrier", "states": {"back": "bolt_back"}},
                        "selector": {"node": "selector", "at_start": "semi",
                                     "states": {"semi": null, "auto": "selector_auto"}}}}},
                {"name": "sidearm", "switch_s": 0.5, "launcher": {
                    "muzzle_velocity_mps": 360, "magazine": 8, "dispersion_mrad": 0,
                    "fire_modes": ["burst", "semi"],
                    "parts": {"selector": {"node": "selector", "at_start": "semi",
                                           "states": {"burst": null, "semi": null}}}}}]}]}),
    );
    s
}

/// The states of the held parts of `Scout` as `sim.state` lists them.
fn parts_of(s: &mut Session) -> Value {
    scout(s)["parts"].clone()
}

/// The parts commands act on the launcher in the hands (`docs/design/clips.md`, *The parts of
/// a carried weapon*): without a simulation `launcher.part` sets where the lever of the active
/// slot starts (one undo step) and a state of another slot's lever is refused; while playing
/// the lever set is that of the slot in the hands, `launcher.charge` charges the bolt of the
/// slot in the hands and refuses a slot without one, and `sim.state` shows the parts of the
/// slot in the hands, which a switch draws with their lever at that slot's fire mode.
#[test]
fn the_parts_commands_act_on_the_slot_in_the_hands() {
    let mut s = parts_range();
    // Without a simulation: the rifle's lever (the active slot), not the sidearm's.
    let r = run(
        &mut s,
        "launcher.part",
        json!({"entity": "Scout", "part": "selector", "state": "auto"}),
    );
    assert_eq!(r["at_start"], "auto");
    let got = run(&mut s, "entity.get", json!({"id": "Scout"}));
    let weapons = &got["components"][1];
    assert_eq!(
        weapons["slots"][0]["launcher"]["parts"]["selector"]["at_start"], "auto",
        "{got}"
    );
    assert_eq!(
        weapons["slots"][1]["launcher"]["parts"]["selector"]["at_start"], "semi",
        "{got}"
    );
    assert!(s.can_undo());
    s.undo().unwrap();
    let got = run(&mut s, "entity.get", json!({"id": "Scout"}));
    assert_eq!(
        got["components"][1]["slots"][0]["launcher"]["parts"]["selector"]["at_start"],
        "semi"
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Scout", "part": "selector", "state": "burst"}),
        &["`burst`", "auto, semi"],
    );
    // While playing: the rifle's parts, its lever at its first mode.
    run(&mut s, "sim.start", json!({}));
    assert_eq!(
        parts_of(&mut s),
        json!({"bolt": "home", "selector": "semi"})
    );
    // The sidearm is drawn: its lever is all it has, at its first mode, and `launcher.part`
    // moves that one.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "sidearm"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(parts_of(&mut s), json!({"selector": "burst"}));
    let r = run(
        &mut s,
        "launcher.part",
        json!({"entity": "Scout", "part": "selector", "state": "semi"}),
    );
    assert_eq!(r["parts"], json!({"selector": "semi"}), "{r}");
    assert_eq!(parts_of(&mut s), json!({"selector": "semi"}));
    refuse(
        &mut s,
        "launcher.charge",
        json!({"entity": "Scout"}),
        &["has no bolt part"],
    );
    // The rifle is drawn again: its lever is where its own mode puts it, and it has a bolt.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "weapon": "rifle"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        parts_of(&mut s),
        json!({"bolt": "home", "selector": "semi"})
    );
    let r = run(&mut s, "launcher.charge", json!({"entity": "Scout"}));
    assert_eq!(
        r["parts"],
        json!({"bolt": "home", "selector": "semi"}),
        "{r}"
    );
}
