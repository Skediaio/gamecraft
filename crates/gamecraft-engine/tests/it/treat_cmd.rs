//! Treatment as a command (`docs/design/ballistics.md`, *Treatment by one key*): `body.treat`
//! beside `sim.input`'s `treat`, as `body.take` stands beside `grab`. A zone and an item left
//! out are chosen by the simulation's one rule and the answer says which; a target left out is
//! the treater itself; every refusal is a sentence that names the command's own parameters; a
//! host's command is journaled and replays to the same hash; a key treats through an action
//! and a trigger that runs the command inside the tick; and in a session of peers the host's
//! command is refused, naming the way.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

/// A flat range of 512 m without wind.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A harmless 5.56 that goes `depth` metres through tissue, on a post at `at`, firing from
/// `muzzle_height_m`: the round opens the wound and costs no health.
fn add_gun(s: &mut Session, at: [f64; 3], muzzle_height_m: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": format!("gun at {at:?}"), "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.0,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": 0.2, "muzzle_height_m": muzzle_height_m}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A zone of the default body that bleeds `ml_per_min`.
fn zone(name: &str, ml_per_min: f64) -> Value {
    // A limb's zone says its limb (its from and to are a thigh's); the abdomen is a trunk
    // zone and has none.
    let limb = name.starts_with("leg").then_some(name);
    json!({"name": name, "from": 0.05, "to": 0.47, "radius": 0.4,
           "offset": if name.ends_with("right") { 0.35 } else { -0.35 },
           "damage": 0.6, "limb": limb, "bleed_ml_per_min": ml_per_min})
}

/// A character with `health` at `at`, with the zones given bleeding.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: &[Value]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"},
            {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "hit_zones", "zones": zones}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// An item called `name` with a `treatment`.
fn add_item(s: &mut Session, name: &str, treatment: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": [20.0, 0.0, 20.0],
               "components": [{"type": "item"}, treatment]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A dressing that goes on every site and stops nine tenths, in 4 s.
fn dressing() -> Value {
    json!({"type": "treatment", "kind": "dressing", "applies_to": ["limb", "junctional", "truncal"],
           "duration_s": 4, "stop_share": 0.9})
}

/// A tourniquet for limbs, in 10 s.
fn tourniquet() -> Value {
    json!({"type": "treatment", "kind": "tourniquet", "applies_to": ["limb"], "duration_s": 10})
}

/// A splint for limbs that raises the function to one half, in 8 s.
fn splint() -> Value {
    json!({"type": "treatment", "kind": "splint", "applies_to": ["limb"], "duration_s": 8,
           "function_share": 0.5})
}

/// A thigh whose bone any round that reaches it breaks, and that bleeds nothing: a broken leg
/// without a wound that bleeds.
fn broken_thigh(name: &str) -> Value {
    json!({"name": name, "from": 0.05, "to": 0.47, "radius": 0.4,
           "offset": if name.ends_with("right") { 0.35 } else { -0.35 },
           "damage": 0.6, "limb": name, "bone_radius": 0.25, "fracture_above_j": 0})
}

/// The range, a target whose right thigh bleeds 100 mL/min from tick 1 (light: under the
/// 175 mL/min that is heavy), a medic at 1.5 m carrying a kit, and the kit's items.
fn field(s: &mut Session, kit: &[(&str, Value)]) -> (u64, u64, Vec<u64>) {
    let gun = add_gun(s, [0.105, 0.0, 0.0], 0.4);
    let target = add_soldier(s, "Target", [0.0, 0.0, -10.0], &[zone("leg_right", 100.0)]);
    let items: Vec<u64> = kit
        .iter()
        .map(|(name, treatment)| add_item(s, name, treatment.clone()))
        .collect();
    let medic = run(
        s,
        "entity.add",
        json!({"name": "Medic", "position": [1.5, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "container", "slots": [{"name": "kit", "items": items}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    run(s, "sim.start", json!({}));
    run(s, "sim.fire", json!({"entity": gun}));
    run(s, "sim.step", json!({"ticks": 60}));
    (target, medic, items)
}

/// The character `name` in `sim.state`.
fn character<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {state}"))
}

/// The events of `answer` (a step's or a command's) named `event`.
fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .map(|all| all.iter().filter(|e| e["event"] == event).collect())
        .unwrap_or_default()
}

fn hash(s: &mut Session) -> String {
    run(s, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The kit with a tourniquet and a dressing.
fn full_kit() -> Vec<(&'static str, Value)> {
    vec![("Tourniquet", tourniquet()), ("Dressing", dressing())]
}

#[test]
fn a_treatment_by_command_with_nothing_named_treats_the_worst_wound_with_the_carried_dressing() {
    let mut s = Session::new(range());
    let (target, medic, items) = field(&mut s, &full_kit());
    let got = run(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": "Target"}),
    );
    assert_eq!(
        got,
        json!({
            "by": medic,
            "target": target,
            "zone": "leg_right",
            "kind": "dressing",
            "item": "Dressing",
            "treating": {
                "target": target, "zone": "leg_right", "kind": "dressing",
                "started_tick": 60, "out_at_tick": 60, "done_at_tick": 300,
                "progress": 0.0, "left_s": 4.0, "phase": "application",
            },
        }),
        "{got}"
    );
    // The state says the same on both characters, and the event said the zone chosen.
    let state = run(&mut s, "sim.state", json!({}));
    let treating = character(&state, "Target")["treating"].clone();
    assert_eq!(treating["zone"], json!("leg_right"));
    assert_eq!(treating["treater"], json!(medic));
    assert_eq!(
        character(&state, "Medic")["applying"]["zone"],
        json!("leg_right")
    );
    let treated = character(&state, "Target")["wounds"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(treated, 1);
    // Done: a unit of the dressing is used up, of the tourniquet none; a `treated` event.
    let answer = run(&mut s, "sim.step", json!({"ticks": 300}));
    let [done] = events(&answer, "treated")[..] else {
        panic!("no treated event in {answer}");
    };
    assert_eq!(done["zone"], json!("leg_right"));
    assert_eq!(done["kind"], json!("dressing"));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, "Target")["dressings"],
        json!(["leg_right"])
    );
    // An item of one unit leaves the world when it is used up: the dressing is gone and the
    // tourniquet, untouched, is there.
    let tourniquet = items[0];
    let dressing = items[1];
    assert!(s.run("entity.get", &json!({"id": tourniquet})).is_ok());
    let gone = s
        .run("entity.get", &json!({"id": dressing}))
        .unwrap_err()
        .to_string();
    assert!(
        gone.contains("no entity") || gone.contains("No entity"),
        "{gone}"
    );
}

#[test]
fn a_press_with_nothing_named_splints_a_leg_broken_by_a_round_that_bled_nothing() {
    // A splint exists for fractures (2026-12-31): where nothing bleeds that a carried
    // tourniquet or a dressing treats, the press puts the carried splint on the limb that
    // works worst, a broken bone included. The limb then carries weight up to the splint's
    // share, the bone stays broken, and the leg never runs or jumps while it is.
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.105, 0.0, 0.0], 0.4);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        &[broken_thigh("leg_right")],
    );
    let splint = add_item(&mut s, "Splint", splint());
    let medic = run(
        &mut s,
        "entity.add",
        json!({"name": "Medic", "position": [1.5, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "container", "slots": [{"name": "kit", "items": [splint]}]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    let [broke] = events(&answer, "fracture")[..] else {
        panic!("no fracture in {answer}");
    };
    assert_eq!(broke["limb"], "leg_right");
    assert!(events(&answer, "bleeding").is_empty(), "{answer}");
    let state = run(&mut s, "sim.state", json!({}));
    let before = character(&state, "Target");
    assert_eq!(
        before["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.0,
               "broken": ["leg_right"]})
    );
    assert_eq!(before["stance"], "prone");
    assert!(before.get("wounds").is_none(), "nothing bleeds: {before}");
    // The press: the splint on the broken leg, by the rule, and the answer says so.
    let got = run(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": "Target"}),
    );
    assert_eq!(
        got,
        json!({
            "by": medic, "target": target, "zone": "leg_right", "kind": "splint",
            "item": "Splint",
            "treating": {"target": target, "zone": "leg_right", "kind": "splint",
                         "started_tick": 60, "out_at_tick": 60, "done_at_tick": 540,
                         "progress": 0.0, "left_s": 8.0, "phase": "application"},
        }),
        "{got}"
    );
    // Done: the limb carries at the share, the bone stays broken, the splint is on, and the
    // one unit is used up.
    let answer = run(&mut s, "sim.step", json!({"ticks": 480}));
    let [done] = events(&answer, "treated")[..] else {
        panic!("no treated in {answer}");
    };
    assert_eq!(
        (done["kind"].clone(), done["zone"].clone()),
        (json!("splint"), json!("leg_right"))
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, "Target")["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.5,
               "broken": ["leg_right"], "splinted": ["leg_right"]})
    );
    assert!(
        s.run("entity.get", &json!({"id": splint})).is_err(),
        "the splint is used up"
    );
    // Asked to stand it rises; asked to run it walks, at the leg-wound rule (1.6 m/s times
    // what a leg at one half gives: 1.0 m/s); asked to jump it stays on the ground.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Target", "stance": "stand"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, "Target")["stance"], "stand");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Target", "stance": "stand", "forward": 1, "run": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 10}));
    let state = run(&mut s, "sim.state", json!({}));
    let v = character(&state, "Target")["velocity"].as_array().unwrap();
    let (vx, vz) = (v[0].as_f64().unwrap(), v[2].as_f64().unwrap());
    let speed = (vx * vx + vz * vz).sqrt();
    assert!((speed - 1.0).abs() < 1e-6, "a walk, not a run: {speed}");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Target", "stance": "stand", "jump": true}),
    );
    for _ in 0..5 {
        let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert_eq!(character(&answer, "Target")["grounded"], true, "{answer}");
    }
    // A second press: the one splint is used up, nothing is carried, and a sentence says so.
    let err = s
        .run("body.treat", &json!({"by": "Medic", "target": "Target"}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("carries no treatment item at all"), "{err}");
}

#[test]
fn a_target_left_out_is_the_treater_itself_and_the_input_takes_the_same_defaults() {
    let mut s = Session::new(range());
    let (_target, medic, _) = field(&mut s, &[("Dressing", dressing()), ("Spare", dressing())]);
    // Self-aid: the medic's own thigh is opened by a gun beside it.
    let gun = add_gun(&mut s, [1.5 + 0.105, 0.0, 0.0], 0.4);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": medic, "component": {"type": "hit_zones", "zones": [zone("leg_right", 300.0)]}}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 2}));
    let got = run(&mut s, "body.treat", json!({"by": "Medic"}));
    assert_eq!(got["target"], json!(medic));
    // 300 mL/min is heavy, but no tourniquet is carried: a dressing, and the sentence is not
    // needed since one is carried.
    assert_eq!(got["kind"], json!("dressing"));
    assert_eq!(got["zone"], json!("leg_right"));
    run(&mut s, "sim.step", json!({"ticks": 300}));
    assert!(
        character(&run(&mut s, "sim.state", json!({})), "Medic")
            .get("applying")
            .is_none()
    );
    // The input takes the same defaults: `treat` with a target left out is self-aid. A
    // second wound, the other thigh, light: a dressing again, the worst by what it bleeds.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": medic, "component": {"type": "hit_zones", "zones": [
            zone("leg_right", 0.0), zone("leg_left", 30.0)]}}),
    );
    let other = add_gun(&mut s, [1.5 - 0.105, 0.0, 0.0], 0.4);
    run(&mut s, "sim.fire", json!({"entity": other}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(&mut s, "sim.input", json!({"entity": "Medic", "treat": {}}));
    let state = run(&mut s, "sim.state", json!({}));
    let applying = character(&state, "Medic")["applying"].clone();
    assert_eq!(applying["kind"], json!("dressing"));
    assert_eq!(applying["target"], json!(medic));
    assert_eq!(applying["zone"], json!("leg_left"));
}

#[test]
fn a_kind_or_an_item_named_decides_and_the_refusals_name_the_commands_own_parameters() {
    let mut s = Session::new(range());
    let (target, _medic, _) = field(&mut s, &full_kit());
    // The kind forces a tourniquet on a light bleeding.
    let got = run(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "kind": "tourniquet"}),
    );
    assert_eq!(got["kind"], json!("tourniquet"));
    assert_eq!(got["item"], json!("Tourniquet"));
    assert_eq!(got["zone"], json!("leg_right"));
    // A bad kind, a bad duration, a missing treater: the command's own names.
    let e = refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "kind": "banadge"}),
        &["`kind` is banadge", "dressing"],
    );
    let _ = e;
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "kind": "tourniquet", "duration_s": -1}),
        &["`duration_s` is -1", "from 0 to 600 seconds"],
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"target": target}),
        &["missing `by`"],
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Nobody", "target": target}),
        &["Nobody"],
    );
    // The simulation's sentences come over with the command's names: no `treat.` in front,
    // and the treater is `by`.
    // The tourniquet of the answer above is on: a second one on the same zone is refused.
    run(&mut s, "sim.step", json!({"ticks": 600}));
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "kind": "tourniquet", "duration_s": 5, "zone": "leg_right"}),
        &["has a tourniquet on already"],
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "item": "Splint"}),
        &[
            "`item` is \"Splint\"",
            "carries no treatment item called that",
            "Dressing",
        ],
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "kind": "splint"}),
        &["`kind` is splint without `item`", "carries no splint"],
    );
    // The kind that is not a tourniquet cannot come by its seconds.
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "kind": "heal", "duration_s": 5}),
        &["`kind` is heal", "name the item"],
    );
    // Unknown parameters are refused by the spec.
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "treat": {}}),
        &["`treat`"],
    );
}

#[test]
fn a_light_bleeding_with_a_tourniquet_only_is_refused_and_the_sentence_says_kind_forces_one() {
    let mut s = Session::new(range());
    let (target, _medic, _) = field(&mut s, &[("Tourniquet", tourniquet())]);
    let e = refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target}),
        &[
            "`item` is left out: a dressing is wanted",
            "light",
            "carries no dressing; it carries Tourniquet",
            "give `kind` \"tourniquet\" to force one",
        ],
    );
    assert!(!e.to_string().contains("`treat."), "{e}");
    // Forced, it goes on.
    let got = run(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target, "kind": "tourniquet"}),
    );
    assert_eq!(got["kind"], json!("tourniquet"));
}

#[test]
fn nothing_to_treat_is_a_sentence_and_a_treater_who_cannot_is_named() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    // A treater that moves cannot.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1.0}),
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target}),
        &["`by` names", "asks it to move", "stop that first"],
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 0.0}),
    );
    // A target out of reach.
    run(
        &mut s,
        "entity.set",
        json!({"id": target, "position": [0.0, 0.0, -20.0]}),
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": target}),
        &["come within reach"],
    );
    run(
        &mut s,
        "entity.set",
        json!({"id": target, "position": [0.0, 0.0, -10.0]}),
    );
    // Nothing a splint can do: a body whose abdomen bleeds and whose limbs work. (The
    // first body will not do: a round through a thigh costs that leg its function, whatever
    // it does to the health, and a broken leg puts the body on the ground.) The splint is in
    // the medic's kit.
    // The abdomen as the default body has it (`HitZone::defaults()`): the band 0.58 to 0.70
    // of its height, a radius of 0.57 and no offset, so a round at 1.152 m is inside it.
    let mut belly = zone("abdomen", 300.0);
    belly["from"] = json!(0.58);
    belly["to"] = json!(0.70);
    belly["radius"] = json!(0.57);
    belly["offset"] = json!(0.0);
    let belly_body = add_soldier(&mut s, "Belly", [3.0, 0.0, -10.0], &[belly]);
    run(
        &mut s,
        "entity.set",
        json!({"id": medic, "position": [4.5, 0.0, -10.0]}),
    );
    let belly = add_gun(&mut s, [3.0, 0.0, 0.0], 1.152);
    run(&mut s, "sim.fire", json!({"entity": belly}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, "Belly")["wounds"][0]["zone"],
        json!("abdomen"),
        "{state}"
    );
    let splint = run(
        &mut s,
        "entity.add",
        json!({"name": "Splint", "position": [20.0, 0.0, 20.0], "components": [{"type": "item"},
            {"type": "treatment", "kind": "splint", "applies_to": ["limb"], "duration_s": 8,
             "function_share": 0.5}]}),
    )["id"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "inventory.move",
        json!({"item": splint, "to": {"container": medic, "slot": "kit"}}),
    );
    refuse(
        &mut s,
        "body.treat",
        json!({"by": "Medic", "target": belly_body, "item": "Splint"}),
        &["`zone` is left out", "has nothing a splint can treat"],
    );
}

#[test]
fn a_hosts_command_is_journaled_and_replays_to_the_same_hash() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    run(&mut s, "body.treat", json!({"by": medic, "target": target}));
    run(&mut s, "sim.step", json!({"ticks": 400}));
    let end = hash(&mut s);
    let journal = s.journal().unwrap();
    let entry = journal
        .entries
        .iter()
        .find(|e| e.command == "body.treat")
        .expect("the command is journaled")
        .clone();
    // What is journaled is what was sent: the defaults are not written out.
    assert_eq!(entry.params, json!({"by": medic, "target": target}));
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    let mut again = Session::new(range());
    field(&mut again, &full_kit());
    run(
        &mut again,
        "body.treat",
        json!({"by": "Medic", "target": "Target", "zone": "leg_right", "item": "Dressing"}),
    );
    run(&mut again, "sim.step", json!({"ticks": 400}));
    assert_eq!(end, hash(&mut again), "by default and by name are one run");
}

#[test]
fn a_key_treats_through_an_action_and_a_trigger_that_runs_the_command_in_the_tick() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    run(
        &mut s,
        "trigger.add",
        json!({"id": "treat-key", "when": {"event": "action", "name": "treat", "on": true},
               "do": [{"command": "body.treat", "params": {"by": "$who", "target": target}}]}),
    );
    // The press: the action on in the medic's record, off the tick after.
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "actions": {"treat": true}}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 2}));
    run(&mut s, "sim.input", json!({"entity": medic, "actions": {}}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(fired(&answer), ["treat-key"], "the trigger fired: {answer}");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, "Target")["treating"]["kind"],
        json!("dressing")
    );
    assert_eq!(
        character(&state, "Target")["treating"]["treater"],
        json!(medic)
    );
}

#[test]
fn in_a_session_of_peers_the_hosts_command_is_refused_and_names_the_way() {
    use gamecraft_engine::rollback::RollbackSettings;
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    // A session of peers starts at tick 0: the world again, with the wound already in its
    // document's hit zones, needs no gun; the gun's round is what opens the wound, so the
    // session opens on the fresh world and the refusal is asked before any tick.
    s.run("sim.stop", &json!({})).unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.open_rollback(RollbackSettings::default(), None).unwrap();
    s.rollback_peer_joined(1, None).unwrap();
    let e = refuse(
        &mut s,
        "body.treat",
        json!({"by": medic, "target": target}),
        &["input records only", "body.treat acts on the moment"],
    );
    let _ = e;
    let e = s
        .run(
            "sim.input",
            &json!({"entity": medic, "treat": {"target": target}}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("body.treat") && e.contains("action") && e.contains("every peer"),
        "{e}"
    );
    // Nothing changed in the session: the refusals were refusals.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Target").get("treating").is_none(),
        "{state}"
    );
}

/// The name of the entity `id`, as the document has it.
fn name_of(s: &mut Session, id: u64) -> String {
    s.run("entity.get", &json!({"id": id}))
        .unwrap()
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// The ids of the triggers a step's answer says fired.
fn fired(answer: &Value) -> Vec<&str> {
    answer["fired"]
        .as_array()
        .map(|all| all.iter().filter_map(|t| t["trigger"].as_str()).collect())
        .unwrap_or_default()
}

#[test]
fn the_events_of_a_treatment_are_triggers_that_filter_by_zone_and_kind_and_name_who_and_target() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    let rename =
        |id: &str, name: &str| json!({"command": "entity.set", "params": {"id": id, "name": name}});
    let mut add = |id: &str, when: Value, steps: Vec<Value>| {
        run(
            &mut s,
            "trigger.add",
            json!({"id": id, "when": when, "do": steps}),
        )
    };
    add(
        "started",
        json!({"event": "treating", "kind": "dressing", "zone": "leg_right"}),
        vec![rename("$who", "StartedBy"), rename("$target", "StartedOn")],
    );
    add(
        "wrong-kind",
        json!({"event": "treating", "kind": "tourniquet"}),
        vec![rename("$who", "WrongKind")],
    );
    add(
        "dropped",
        json!({"event": "treatment_dropped", "kind": "dressing", "zone": "leg_right"}),
        vec![rename("$target", "DroppedOn")],
    );
    add(
        "interrupted",
        json!({"event": "treatment_interrupted", "kind": "dressing"}),
        vec![rename("$who", "Interrupted")],
    );
    add(
        "interrupted-other",
        json!({"event": "treatment_interrupted", "kind": "splint"}),
        vec![rename("$target", "InterruptedOther")],
    );
    // A bad filter is refused naming the field; an unknown one too.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "bad-zone", "when": {"event": "treated", "zone": "not a zone"}, "do": []}),
        &["when.zone"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "bad-kind", "when": {"event": "treating", "kind": "bandage"}, "do": []}),
        &["when", "bandage", "tourniquet"],
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "bad-field", "when": {"event": "treatment_dropped", "zon": "leg_right"}, "do": []}),
        &["zon"],
    );
    // Started: the events of a command between two ticks are the next step's.
    run(&mut s, "body.treat", json!({"by": medic, "target": target}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(fired(&answer), ["started"], "{answer}");
    assert_eq!(name_of(&mut s, medic), "StartedBy");
    assert_eq!(name_of(&mut s, target), "StartedOn");
    // Interrupted: the treater walks; the kind lets the dressing's through and no splint's.
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "forward": 1.0}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "forward": 0.0}),
    );
    assert_eq!(fired(&answer), ["interrupted"], "{answer}");
    assert_eq!(name_of(&mut s, medic), "Interrupted");
    assert_eq!(
        name_of(&mut s, target),
        "StartedOn",
        "the other kind fired not"
    );
    // Replaced: a tourniquet in place of the dressing in progress drops it, and starts.
    run(&mut s, "body.treat", json!({"by": medic, "target": target}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "body.treat",
        json!({"by": medic, "target": target, "kind": "tourniquet"}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(fired(&answer), ["dropped", "wrong-kind"], "{answer}");
    assert_eq!(name_of(&mut s, medic), "WrongKind");
    assert_eq!(name_of(&mut s, target), "DroppedOn");
}

#[test]
fn a_bleeding_trigger_waits_for_its_zone() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    let _ = medic;
    // A second gun for the left thigh, and the triggers before it fires.
    let gun = add_gun(&mut s, [-0.105, 0.0, 0.0], 0.4);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": target, "component": {"type": "hit_zones", "zones": [zone("leg_right", 100.0), zone("leg_left", 50.0)]}}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "left", "when": {"event": "bleeding", "zone": "leg_left"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "BledLeft"}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "right", "when": {"event": "bleeding", "zone": "leg_right"},
               "do": [{"command": "entity.set", "params": {"id": "$target", "name": "BledRight"}}]}),
    );
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 2}));
    assert_eq!(fired(&answer), ["left"], "{answer}");
    assert_eq!(name_of(&mut s, target), "BledLeft");
}

/// A HUD profile of the engine's own with a text and a bar on every new binding.
fn wounds_profile() -> std::sync::Arc<gamecraft_project::hud::Profile> {
    let text = |bind: &str, offset: f64, format: &str| {
        json!({"kind": "text", "anchor": "top_left", "offset": [0.02, offset], "size": 0.022,
               "bind": bind, "format": format, "color": [0.84, 0.83, 0.76, 0.9]})
    };
    let bar = |bind: &str, offset: f64, range: [f64; 2]| {
        json!({"kind": "bar", "anchor": "top_left", "offset": [0.02, offset], "size": 0.012,
               "bind": bind, "range": range, "length": 0.2,
               "color": [0.62, 0.68, 0.45, 0.95], "back_color": [0.1, 0.11, 0.09, 0.6]})
    };
    let widgets = vec![
        text("wounds.count", 0.03, "WOUNDS {}"),
        text("wounds.untreated", 0.06, "UNTREATED {}"),
        text("wounds.worst", 0.09, "WORST {}"),
        text("wounds.worst_ml_per_min", 0.12, "{0} ML/MIN"),
        text("wounds.worst_dressed", 0.15, "DRESSED {}"),
        text("wounds.blood_lost_ml", 0.58, "LOST {1} ML"),
        bar("wounds.worst_ml_per_min", 0.19, [0.0, 500.0]),
        text("applying.kind", 0.23, "APPLYING {}"),
        text("applying.zone", 0.26, "ON {}"),
        text("applying.target", 0.29, "FOR {}"),
        text("applying.left_s", 0.32, "{1} S LEFT"),
        bar("applying.progress", 0.36, [0.0, 1.0]),
        text("treating.kind", 0.40, "TREATED WITH {}"),
        text("treating.zone", 0.43, "ON {}"),
        text("treating.by", 0.46, "BY {}"),
        text("treating.left_s", 0.49, "{1} S LEFT"),
        bar("treating.progress", 0.53, [0.0, 1.0]),
    ];
    let file = json!({"gamecraft_hud": 1, "id": "wounds", "name": "Wounds", "widgets": widgets})
        .to_string();
    std::sync::Arc::new(gamecraft_project::hud::Profile::parse(&file, "wounds.json").unwrap())
}

/// The widgets `hud.state` shows for `for_` under the wounds profile.
fn wounds_widgets(s: &mut Session, for_: &str) -> Vec<Value> {
    s.run("hud.state", &json!({"for": for_, "profile": "wounds"}))
        .unwrap()["widgets"]
        .as_array()
        .unwrap()
        .clone()
}

/// The widget bound to `bind`: its value and whether it is drawn.
fn bound(widgets: &[Value], bind: &str) -> (Value, bool) {
    let w = widgets
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind} in {widgets:?}"));
    (w["value"].clone(), w["drawn"] == json!(true))
}

#[test]
fn the_hud_shows_the_wounds_and_the_treatment_from_the_simulations_own_record() {
    use gamecraft_project::hud::{HudCatalog, HudEntry};
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: wounds_profile(),
            pack: None,
        }],
        default: Some("wounds".into()),
    });
    // Before a treatment: the wounds of the patient, nothing of a treatment.
    let patient = wounds_widgets(&mut s, "Target");
    assert_eq!(bound(&patient, "wounds.count"), (json!(1), true));
    assert_eq!(bound(&patient, "wounds.untreated"), (json!(1), true));
    assert_eq!(bound(&patient, "wounds.worst"), (json!("leg_right"), true));
    assert_eq!(
        bound(&patient, "wounds.worst_ml_per_min"),
        (json!(100.0), true)
    );
    assert_eq!(
        bound(&patient, "wounds.worst_dressed"),
        (json!(false), true)
    );
    assert_eq!(bound(&patient, "treating.kind"), (Value::Null, false));
    assert_eq!(bound(&patient, "applying.kind"), (Value::Null, false));
    // What it has lost: sim.state's number, to the bit, and never a second computation.
    let said = character(&run(&mut s, "sim.state", json!({})), "Target")
        .get("blood_lost_ml")
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("no blood_lost_ml in sim.state"));
    assert!(said > 0.0, "it bled for sixty ticks: {said}");
    assert_eq!(bound(&patient, "wounds.blood_lost_ml"), (json!(said), true));
    let medic_widgets = wounds_widgets(&mut s, "Medic");
    assert_eq!(bound(&medic_widgets, "wounds.count"), (json!(0), true));
    assert_eq!(bound(&medic_widgets, "wounds.worst"), (Value::Null, false));
    assert_eq!(bound(&medic_widgets, "wounds.untreated"), (json!(0), true));
    // Without bleeding: 0.
    assert_eq!(
        bound(&medic_widgets, "wounds.blood_lost_ml"),
        (json!(0.0), true)
    );
    // A treatment by command: the medic applies, the patient is treated; the same numbers
    // as sim.state, and no other.
    run(&mut s, "body.treat", json!({"by": medic, "target": target}));
    run(&mut s, "sim.step", json!({"ticks": 90}));
    let state = run(&mut s, "sim.state", json!({}));
    let applying = character(&state, "Medic")["applying"].clone();
    let treating = character(&state, "Target")["treating"].clone();
    let medic_widgets = wounds_widgets(&mut s, "Medic");
    assert_eq!(
        bound(&medic_widgets, "applying.kind"),
        (json!("dressing"), true)
    );
    assert_eq!(
        bound(&medic_widgets, "applying.zone"),
        (json!("leg_right"), true)
    );
    assert_eq!(
        bound(&medic_widgets, "applying.target"),
        (json!("Target"), true)
    );
    assert_eq!(
        bound(&medic_widgets, "applying.progress"),
        (applying["progress"].clone(), true)
    );
    assert_eq!(
        bound(&medic_widgets, "applying.left_s"),
        (applying["left_s"].clone(), true)
    );
    assert_eq!(bound(&medic_widgets, "treating.kind"), (Value::Null, false));
    let patient = wounds_widgets(&mut s, "Target");
    assert_eq!(bound(&patient, "treating.kind"), (json!("dressing"), true));
    assert_eq!(bound(&patient, "treating.zone"), (json!("leg_right"), true));
    assert_eq!(bound(&patient, "treating.by"), (json!("Medic"), true));
    assert_eq!(
        bound(&patient, "treating.progress"),
        (treating["progress"].clone(), true)
    );
    assert_eq!(bound(&patient, "applying.kind"), (Value::Null, false));
    // Done: the wound is dressed, nothing runs.
    run(&mut s, "sim.step", json!({"ticks": 300}));
    let patient = wounds_widgets(&mut s, "Target");
    assert_eq!(bound(&patient, "wounds.worst_dressed"), (json!(true), true));
    assert_eq!(bound(&patient, "wounds.untreated"), (json!(0), true));
    assert_eq!(bound(&patient, "treating.kind"), (Value::Null, false));
    // A profile that binds a name that is not one is refused, naming the new ones.
    let bad = json!({"gamecraft_hud": 1, "id": "bad", "widgets": [
        {"kind": "text", "bind": "treated.by", "format": "{}"}]})
    .to_string();
    let e = gamecraft_project::hud::Profile::parse(&bad, "bad.json")
        .unwrap_err()
        .to_string();
    assert!(e.contains("treated.by") && e.contains("treating.by"), "{e}");
}

#[test]
fn the_expressions_read_the_worst_wound_and_the_treatment_that_runs() {
    let mut s = Session::new(range());
    let (target, medic, _) = field(&mut s, &full_kit());
    let checked = s
        .run(
            "expr.check",
            &json!({"source": "blood_lost($target) >= 0 && worst_zone($target) == \"leg_right\" \
                      && treating($target) == $who"}),
        )
        .unwrap();
    assert_eq!(
        checked,
        json!({"ok": true, "functions": ["blood_lost", "treating", "worst_zone"], "names": ["$target", "$who"]})
    );
    let add = |s: &mut Session, id: &str, when: &str, source: &str| {
        run(
            s,
            "trigger.add",
            json!({"id": id, "when": {"event": when}, "if": {"expr": source},
                   "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        )
    };
    add(
        &mut s,
        "reads-wounds",
        "treating",
        "worst_zone($target) == \"leg_right\" && worst_bleeding($target) == 100 && \
         blood_lost($target) > 0 && \
         wounds($target) == 1 && zone_treated($target, \"leg_right\") == 0 && \
         treating($target) == $who && treating_kind($target) == \"dressing\" && \
         treating_zone($target) == \"leg_right\" && treating_progress($target) >= 0 && \
         applying($who) == $target && applying_kind($who) == \"dressing\" && \
         applying_zone($who) == \"leg_right\" && applying_progress($who) <= 1",
    );
    add(
        &mut s,
        "reads-done",
        "treated",
        "zone_treated($target, \"leg_right\") == 1 && wounds($target) == 1 && \
         treating($target) == 0 && treating_kind($target) == \"\" && applying($who) == 0 && \
         applying_kind($who) == \"\"",
    );
    run(&mut s, "body.treat", json!({"by": medic, "target": target}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(fired(&answer), ["reads-wounds"], "{answer}");
    let answer = run(&mut s, "sim.step", json!({"ticks": 300}));
    assert_eq!(fired(&answer), ["reads-done"], "{answer}");
    let vars = run(&mut s, "scenario.inspect", json!({}))["vars"].clone();
    assert_eq!(vars["reads-wounds"], json!(1.0), "{vars}");
    assert_eq!(vars["reads-done"], json!(1.0), "{vars}");
    let errors = s.run("sim.state", &json!({"hash": false})).unwrap()["trigger_errors"].clone();
    assert_eq!(errors, json!([]), "{errors}");
}
