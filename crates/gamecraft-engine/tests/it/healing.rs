//! Treatment as data through a session's commands (`docs/design/ballistics.md`, *Treatment and
//! healing*): a pack's item carries a `treatment`; `sim.input` with `treat.item` applies it to a
//! zone or to the whole body, `sim.state` lists the wounds, the dressings and the progress, the
//! answer says `treating`, `treated` and `treatment_interrupted`, a trigger fires for the
//! `$who` and `$target` of an interruption, a journal replays it all to the same hash, and
//! what is refused names the field and changes nothing.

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

/// A 5.56 with a steel tip that goes `depth` metres through tissue, on a post at `at` that
/// fires from `muzzle_height_m`, without spread.
fn add_gun(s: &mut Session, at: [f64; 3], muzzle_height_m: f64, depth: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": depth, "muzzle_height_m": muzzle_height_m}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// Where the thigh of a standing body of 1.8 m is (`bleed_out.rs`), and where a medic stands
/// from the body at [0, 0, -10]: within its reach of 2 m.
const THIGH_X_M: f64 = 0.105;
const THIGH_M: f64 = 0.4;
const MEDIC_X_M: f64 = 1.5;

/// The right thigh bleeding 200 mL/min, with a femur any round that reaches it breaks.
fn thigh_zone() -> Value {
    json!({"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
           "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 200,
           "bone_radius": 0.25, "fracture_above_j": 0})
}

/// A character with `health` at `at`.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], health: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, health, {"type": "hit_zones", "zones": [thigh_zone()]}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// The kit: a dressing (nine tenths, 4 s, every site), a splint (one half, 8 s) and a medkit
/// (10 health and 100 mL of blood a second, up to three quarters, 10 s), as three items.
fn add_kit(s: &mut Session) -> (u64, u64, u64) {
    let add = |s: &mut Session, name: &str, treatment: Value| {
        run(
            s,
            "entity.add",
            json!({"name": name, "position": [20.0, 0.0, 20.0],
                   "components": [{"type": "item"}, treatment]}),
        )["id"]
            .as_u64()
            .unwrap()
    };
    let dressing = add(
        s,
        "Dressing",
        json!({"type": "treatment", "kind": "dressing",
               "applies_to": ["limb", "junctional", "truncal"], "duration_s": 4,
               "stop_share": 0.9}),
    );
    let splint = add(
        s,
        "Splint",
        json!({"type": "treatment", "kind": "splint", "applies_to": ["limb"],
               "duration_s": 8, "function_share": 0.5}),
    );
    let medkit = add(
        s,
        "Medkit",
        json!({"type": "treatment", "kind": "heal", "duration_s": 10, "health_per_s": 10,
               "blood_ml_per_s": 100, "up_to": 0.75}),
    );
    (dressing, splint, medkit)
}

/// The range, the gun, a target whose thigh bleeds 200 mL/min from tick 1, and a medic at
/// `MEDIC_X_M` carrying the kit.
fn field(s: &mut Session, max_health: f64) -> (u64, u64, u64, u64, u64) {
    field_in(s, max_health, None)
}

/// As [`field`], the kit's slot taking `access_s` seconds to get an item out of (`None`: it
/// says nothing, as a pack's slot that has no `access_s`).
fn field_in(s: &mut Session, max_health: f64, access_s: Option<f64>) -> (u64, u64, u64, u64, u64) {
    let gun = add_gun(s, [THIGH_X_M, 0.0, 0.0], THIGH_M, 0.2);
    let target = add_soldier(
        s,
        "Target",
        [0.0, 0.0, -10.0],
        json!({"type": "health", "max": max_health, "current": max_health, "armor": 0}),
    );
    let (dressing, splint, medkit) = add_kit(s);
    let mut kit = json!({"name": "kit", "items": [dressing, splint, medkit]});
    if let Some(access_s) = access_s {
        kit["access_s"] = json!(access_s);
    }
    let medic = run(
        s,
        "entity.add",
        json!({"name": "Medic", "position": [MEDIC_X_M, 0.0, -10.0], "components": [
            {"type": "character"},
            {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "container", "slots": [kit]}]}),
    )["id"]
        .as_u64()
        .unwrap();
    (gun, target, medic, dressing, medkit)
}

fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == event)
        .collect()
}

fn character(answer: &Value, id: u64) -> &Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .unwrap_or_else(|| panic!("{answer}"))
}

/// What the medic's kit holds.
fn kit(s: &mut Session, medic: u64) -> Vec<Value> {
    let entity = run(s, "entity.get", json!({"id": medic}));
    entity["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "container")
        .flat_map(|c| c["slots"].as_array().unwrap().iter())
        .flat_map(|slot| slot["items"].as_array().cloned().unwrap_or_default())
        .collect()
}

#[test]
fn a_dressing_a_splint_and_a_heal_go_on_through_commands_and_a_journal_replays_them() {
    let mut s = Session::new(range());
    let (gun, target, medic, _dressing, _medkit) = field(&mut s, 100.0);
    // A trigger on `treated` renames whoever applied it, whatever it applied.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "dressed", "when": {"event": "treated", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$who", "name": "MedicDone"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 601}));
    assert_eq!(answer["tick"], json!(601), "{answer}");
    let c = character(&answer, target);
    assert_eq!(
        c["wounds"],
        json!([{"zone": "leg_right", "ml_per_min": 200.0, "lost_ml": 33.388,
                "tourniquet": false, "dressed": false}]),
        "{answer}"
    );
    assert!(c.get("dressings").is_none(), "{answer}");
    // The round broke the femur: the target lies on the ground, its leg's function gone.
    assert_eq!(
        c["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.0,
               "broken": ["leg_right"]}),
        "{answer}"
    );
    assert_eq!(c["stance"], json!("prone"), "{answer}");
    // The medic dresses the thigh with the item it carries: no seconds are given, the item's
    // are used.
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "item": "Dressing"}}),
    );
    assert_eq!(answer["entity"], json!(medic), "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "leg_right", "kind": "dressing", "started_tick": 601,
               "out_at_tick": 601, "done_at_tick": 841, "progress": 0.0, "left_s": 4.0,
               "phase": "application"}),
        "{state}"
    );
    assert_eq!(
        character(&state, medic)["applying"]["target"],
        json!(target),
        "{state}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 240}));
    assert_eq!(answer["tick"], json!(841), "{answer}");
    let [treating] = events(&answer, "treating")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treating).clone(),
        json!({"tick": 601, "event": "treating", "who": medic, "target": target,
               "zone": "leg_right", "kind": "dressing", "done_at_tick": 841}),
        "{answer}"
    );
    let [treated] = events(&answer, "treated")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treated).clone(),
        json!({"tick": 841, "event": "treated", "who": medic, "target": target,
               "zone": "leg_right", "kind": "dressing", "down_at_tick": 307441}),
        "{answer}"
    );
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": medic}))["name"],
        "MedicDone"
    );
    // (By the end of tick 841: 840 ticks of 200,000 and one of 20,000, / 3600 = 46,672 µL.)
    let c = character(&answer, target);
    assert_eq!(c["dressings"], json!(["leg_right"]), "{answer}");
    assert_eq!(
        c["wounds"],
        json!([{"zone": "leg_right", "ml_per_min": 20.0, "lost_ml": 46.672,
                "tourniquet": false, "dressed": true}]),
        "{answer}"
    );
    assert_eq!(c["bleed_ml_per_min"], json!(20.0), "{answer}");
    assert_eq!(c["down_at_tick"], json!(307441), "{answer}");
    // The unit is used up: the kit holds the splint and the medkit.
    assert_eq!(kit(&mut s, medic).len(), 2, "the dressing is used up");
    // (The trigger renamed the medic: from here it is named by its id.) A splint on the
    // broken leg (8 s): the function raised to one half, the bone still broken, and the leg
    // splinted.
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "treat": {"target": "Target", "zone": "leg_right",
                 "item": "Splint"}}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 480}));
    let [treated] = events(&answer, "treated")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treated).clone(),
        json!({"tick": 1321, "event": "treated", "who": medic, "target": target,
               "zone": "leg_right", "kind": "splint", "down_at_tick": 307441}),
        "{answer}"
    );
    let c = character(&answer, target);
    assert_eq!(
        c["limbs"],
        json!({"arm_left": 1.0, "arm_right": 1.0, "leg_left": 1.0, "leg_right": 0.5,
               "broken": ["leg_right"], "splinted": ["leg_right"]}),
        "{answer}"
    );
    assert_eq!(
        c["wounds"],
        json!([{"zone": "leg_right", "ml_per_min": 20.0, "lost_ml": 49.338,
                "tourniquet": false, "dressed": true, "splinted": true}]),
        "{answer}"
    );
    // A medkit on the whole body (no zone): the health up to three quarters of 100, the blood
    // given back.
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "treat": {"target": "Target", "item": "Medkit"}}),
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "", "kind": "heal", "started_tick": 1321,
               "out_at_tick": 1321, "done_at_tick": 1921, "progress": 0.0, "left_s": 10.0,
               "phase": "application"}),
        "{state}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 600}));
    let treated = events(&answer, "treated");
    assert_eq!(treated.len(), 1, "{answer}");
    assert_eq!(treated[0]["kind"], json!("heal"), "{answer}");
    assert_eq!(treated[0]["zone"], json!(""), "{answer}");
    // Done early, when the health is at its cap: (75 - 49.898) / 10 a second is 150.6 ticks
    // of 60 a second, so at the start of tick 1472. The blood was all back long before (49.3
    // mL at 100 mL a second), and the tenth bled on from the tick the heal was spent: 450
    // ticks of 20,000 is 2.5 mL by the end of 1921.
    assert_eq!(treated[0]["tick"], json!(1472), "{answer}");
    let c = character(&answer, target);
    assert_eq!(c["health"]["current"], json!(75.0), "{answer}");
    assert_eq!(c["blood_lost_ml"], json!(2.5), "{answer}");
    assert_eq!(c["bleed_ml_per_min"], json!(20.0), "{answer}");
    assert!(
        c.get("treating").is_none() && c.get("dressings") == Some(&json!(["leg_right"])),
        "{answer}"
    );
    assert_eq!(kit(&mut s, medic).len(), 0, "all three used up");
    // A tourniquet by kind over the dressing on the other leg, and off again: the event says
    // `remove` only for the removal. The leg under it has no wound, so the rate does not
    // change, and the event says where the dressed thigh's line stands: from 15,000,000 lost
    // by the tick before 2222, at 20,000 a tick, 314,250 ticks on.
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "treat": {"target": "Target", "zone": "leg_left",
                 "kind": "tourniquet", "duration_s": 0}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "treat": {"target": "Target", "zone": "leg_left",
                 "kind": "tourniquet", "duration_s": 5, "remove": true}}),
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "leg_left", "kind": "tourniquet", "started_tick": 1922,
               "out_at_tick": 1922, "done_at_tick": 2222, "progress": 0.0, "left_s": 5.0,
               "phase": "application", "remove": true}),
        "{state}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 300}));
    let [treated] = events(&answer, "treated")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treated).clone(),
        json!({"tick": 2222, "event": "treated", "who": medic, "target": target,
               "zone": "leg_left", "kind": "tourniquet", "down_at_tick": 316472,
               "remove": true}),
        "{answer}"
    );
    assert!(
        character(&answer, target).get("tourniquets").is_none(),
        "{answer}"
    );
    // A journal replays the shot, the steps and the four treatments to the same hash.
    let live = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, live.as_str().unwrap());
}

#[test]
fn the_state_shows_the_phase_of_an_application_and_the_time_left() {
    // The kit takes 1.5 s to get an item out of: the dressing (4 s) asked for at tick 601 is
    // out of the kit at the start of 691 and done at the start of 931.
    let mut s = Session::new(range());
    let (gun, target, medic, _dressing, _medkit) = field_in(&mut s, 1000.0, Some(1.5));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 601}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "item": "Dressing"}}),
    );
    // Getting the dressing out of the kit: 5.5 s until it is done, the first 1.5 in the slot.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "leg_right", "kind": "dressing", "started_tick": 601,
               "out_at_tick": 691, "done_at_tick": 931, "progress": 0.0, "left_s": 5.5,
               "phase": "access"}),
        "{state}"
    );
    assert_eq!(
        character(&state, medic)["applying"],
        json!({"target": target, "zone": "leg_right", "kind": "dressing", "started_tick": 601,
               "out_at_tick": 691, "done_at_tick": 931, "progress": 0.0, "left_s": 5.5,
               "phase": "access"}),
        "{state}"
    );
    // `entity.get` says the same of the one treated and of the treater.
    let entity = run(&mut s, "entity.get", json!({"id": target}));
    assert_eq!(
        entity["treating"],
        character(&state, target)["treating"],
        "{entity}"
    );
    let entity = run(&mut s, "entity.get", json!({"id": "Medic"}));
    assert_eq!(
        entity["applying"],
        character(&state, medic)["applying"],
        "{entity}"
    );
    // The `treating` event says when it will be done, the access part included.
    let answer = run(&mut s, "sim.step", json!({"ticks": 90}));
    assert_eq!(answer["tick"], json!(691), "{answer}");
    let [treating] = events(&answer, "treating")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treating).clone(),
        json!({"tick": 601, "event": "treating", "who": medic, "target": target,
               "zone": "leg_right", "kind": "dressing", "done_at_tick": 931}),
        "{answer}"
    );
    // Out of the kit: the application, 4 s left and 90 of the 330 ticks gone; the wound
    // bleeds on and the dressing is still in the kit.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"],
        json!({"treater": medic, "zone": "leg_right", "kind": "dressing", "started_tick": 601,
               "out_at_tick": 691, "done_at_tick": 931, "progress": 90.0 / 330.0,
               "left_s": 4.0, "phase": "application"}),
        "{state}"
    );
    assert_eq!(
        character(&state, target)["bleed_ml_per_min"],
        json!(200.0),
        "{state}"
    );
    assert_eq!(kit(&mut s, medic).len(), 3, "nothing is used up yet");
    // Done at the start of 931, and nothing is listed any more.
    let answer = run(&mut s, "sim.step", json!({"ticks": 240}));
    assert_eq!(answer["tick"], json!(931), "{answer}");
    assert_eq!(events(&answer, "treated").len(), 1, "{answer}");
    let c = character(&answer, target);
    assert!(
        c.get("treating").is_none() && c["dressings"] == json!(["leg_right"]),
        "{answer}"
    );
    assert_eq!(kit(&mut s, medic).len(), 2, "the dressing is used up");
    let entity = run(&mut s, "entity.get", json!({"id": target}));
    assert!(
        entity.get("treating").is_none() && entity.get("applying").is_none(),
        "{entity}"
    );
    // A journal replays it to the same hash.
    let live = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, live.as_str().unwrap());
}

#[test]
fn an_interrupted_application_fires_a_trigger_for_its_who_and_target_and_applies_nothing() {
    let mut s = Session::new(range());
    let (gun, target, medic, _dressing, _medkit) = field(&mut s, 1000.0);
    // Triggers on `treatment_interrupted` rename the treater by its `$who` and the treated
    // by its `$target`.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "interrupted", "when": {"event": "treatment_interrupted"},
               "do": [{"command": "entity.set", "params": {"id": "$who", "name": "Stopped"}},
                      {"command": "entity.set", "params": {"id": "$target", "name": "Left"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 601}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": "Target", "zone": "leg_right",
                 "item": "Dressing"}}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"]["progress"],
        json!(0.5),
        "{state}"
    );
    // The medic is asked to walk: the application ends in that tick.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    let [interrupted] = events(&answer, "treatment_interrupted")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*interrupted).clone(),
        json!({"tick": 722, "event": "treatment_interrupted", "who": medic, "target": target,
               "zone": "leg_right", "kind": "dressing", "reason": "moved"}),
        "{answer}"
    );
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "interrupted")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], json!(true), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": medic}))["name"],
        "Stopped"
    );
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": target}))["name"],
        "Left"
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert!(c.get("treating").is_none(), "{state}");
    assert!(c.get("dressings").is_none(), "{state}");
    assert_eq!(c["bleed_ml_per_min"], json!(200.0), "{state}");
    assert!(
        character(&state, medic).get("applying").is_none(),
        "{state}"
    );
    assert_eq!(kit(&mut s, medic).len(), 3, "nothing was used up");
}

#[test]
fn the_component_catalog_lists_the_treatment_and_what_is_refused_names_the_field() {
    let mut s = Session::new(range());
    let list = run(&mut s, "component.list", json!({}));
    let treatment = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "treatment")
        .expect("a `treatment` kind");
    let fields: Vec<&str> = treatment["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        [
            "kind",
            "applies_to",
            "duration_s",
            "stop_share",
            "function_share",
            "health_per_s",
            "blood_ml_per_s",
            "up_to",
            "revive_health"
        ]
    );
    assert_eq!(treatment["example"]["kind"], json!("dressing"));
    let hit_zones = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "hit_zones")
        .unwrap();
    assert!(
        hit_zones["fields"][0]["doc"]
            .as_str()
            .unwrap()
            .contains("`junctional`"),
        "{hit_zones}"
    );

    // A treatment with what it does not take, or out of range, is refused by its field.
    let add = |s: &mut Session, treatment: Value| {
        run(
            s,
            "entity.add",
            json!({"name": "Item", "position": [20.0, 0.0, 20.0],
                   "components": [{"type": "item"}, treatment]}),
        )
    };
    // A treatment's kinds' effects exclude one another, so no one example shows them all:
    // the catalog lists one of each other kind as `examples`. Only a component whose kinds
    // refuse each other's fields has them (a treatment, a joint, a shape: a prism's outline,
    // holes and height are refused on any other kind, an effect's `count` beside its `per_s`,
    // a water's `river` beside an area's `outline`, `level_m` and `flow`, a tool's
    // `capacity_m3` and `dump_deg` beside a blade's, and a launcher's `loadout` beside its
    // `pattern`), a vehicle, whose `tracks` block makes another machine of it than the car on
    // tyres its example shows, and an item: what is looked through and what goes off are no
    // magazines; no other does.
    // Every example is an item a pack can declare: each goes on as one.
    let more = treatment["examples"].as_array().expect("the other kinds");
    let kinds: Vec<&str> = more.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["splint", "heal", "tourniquet", "revive"],
        "{treatment}"
    );
    for component in list["components"].as_array().unwrap() {
        assert_eq!(
            component.get("examples").is_some(),
            matches!(
                component["type"].as_str(),
                Some(
                    "treatment"
                        | "joint"
                        | "shape"
                        | "effect"
                        | "water"
                        | "tool"
                        | "vehicle"
                        | "launcher"
                        | "item"
                )
            ),
            "{}",
            component["type"]
        );
    }
    let mut examples = vec![treatment["example"].clone()];
    examples.extend(more.iter().cloned());
    for example in examples {
        let answer = add(&mut s, example.clone());
        assert!(answer["id"].as_u64().is_some(), "{example}: {answer}");
    }
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "bandage", "duration_s": 4}]}),
        &["bandage", "tourniquet"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "dressing", "duration_s": 601,
             "stop_share": 0.9}]}),
        &["treatment.duration_s", "601", "0 to 600"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "splint", "applies_to": ["limb"],
             "duration_s": 8, "function_share": 0.5, "stop_share": 0.9}]}),
        &["treatment.stop_share", "dressing"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "dressing",
             "applies_to": ["limb"], "duration_s": 4, "stop_share": 1.5}]}),
        &["treatment.stop_share", "1.5"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "tourniquet", "duration_s": 5,
             "applies_to": ["limb", "truncal"]}]}),
        &["treatment.applies_to", "truncal"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "dressing",
             "applies_to": ["limb"], "duration_s": 4, "stop_share": 0.9,
             "health_per_s": 5}]}),
        &["treatment.health_per_s", "heal"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "heal", "duration_s": 10,
             "up_to": 0}]}),
        &["treatment.up_to", "0"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Item", "position": [20.0, 0.0, 20.0], "components": [
            {"type": "item"}, {"type": "treatment", "kind": "heal", "duration_s": 10,
             "tightness": 1}]}),
        &["treatment", "tightness"],
    );
    // What is accepted round-trips through the document.
    let ok = add(
        &mut s,
        json!({"type": "treatment", "kind": "heal", "duration_s": 10, "health_per_s": 5}),
    );
    assert!(ok["id"].as_u64().is_some(), "{ok}");

    // The `treat` of `sim.input`: the forms, named by their field.
    let (gun, target, _medic, _dressing, _medkit) = field(&mut s, 1000.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let input = |treat: Value| json!({"entity": "Medic", "treat": treat});
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "item": "Dressing",
                     "kind": "tourniquet", "duration_s": 5}),
        ),
        &["`treat` names an item", "`treat.kind`"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "item": "Dressing",
                     "duration_s": 5}),
        ),
        &["`treat` names an item", "`treat.duration_s`"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "item": "Dressing",
                     "remove": true}),
        ),
        &["`treat.remove`", "`treat.item`"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(json!({"target": target, "zone": "leg_right", "item": "Bandage"})),
        &["`treat.item` is \"Bandage\"", "Dressing, Splint, Medkit"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "dressing",
                     "duration_s": 5}),
        ),
        &["`treat.kind` is dressing", "`treat.item`"],
    );
    refuse(
        &mut s,
        "sim.input",
        // (The round broke the right leg; the left one has nothing to splint.)
        input(json!({"target": target, "zone": "leg_left", "item": "Splint"})),
        &["`treat.zone`", "nothing to splint"],
    );
    // A zone left out is the worst wound the item's kind can treat (2026-12-30,
    // `design/ballistics.md`, *Treatment by one key*): the dressing goes on the thigh. Said
    // after the refusals below, since it stores the medic's input.
    refuse(
        &mut s,
        "sim.input",
        input(json!({"target": target, "zone": "leg_right", "item": "Medkit"})),
        &[
            "`treat.zone` is \"leg_right\"",
            "a heal is for the whole body",
        ],
    );
    refuse(
        &mut s,
        "sim.input",
        input(json!({"target": target, "zone": "leg_right", "item": 7})),
        &["`treat.item`", "must be a string"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "item": "Dressing",
                     "remove": "yes"}),
        ),
        &["`treat.remove`", "must be a boolean"],
    );
    // Nothing of that was stored: the medic has no input.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        !state["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["entity"] == json!(_medic)),
        "{state}"
    );
    // A zone left out is the worst wound the item's kind can treat (2026-12-30,
    // `design/ballistics.md`, *Treatment by one key*): the dressing goes on the thigh.
    run(
        &mut s,
        "sim.input",
        input(json!({"target": target, "item": "Dressing"})),
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, target)["treating"]["zone"],
        json!("leg_right"),
        "{state}"
    );
    run(&mut s, "sim.step", json!({"ticks": 400}));
}
