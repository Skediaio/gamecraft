//! Transfer by a character, looting and the carried load (`docs/design/inventory.md`): the
//! moves of a character with reach, time and a queue, the refusals by name, a body looted as
//! the contract's walkthrough has it (8.3), the load curve on the speed, a trigger on a pick up
//! and a journal that replays. The ids are neutral (`vest_a`, `rig_b`, `pack_a`, `radio_a`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::snapshot;
use gamecraft_engine::{CommandError, Session};
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// Ticks in a second of the simulation.
const TICKS_PER_S: f64 = 60.0;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A refused command: a refusal whose first word is `reason`, naming `needles`, and the
/// session exactly as before.
fn denied(s: &mut Session, command: &str, params: Value, reason: &str, needles: &[&str]) {
    let before = snapshot(s);
    let e = s.run(command, &params).expect_err("should be refused");
    assert!(matches!(e, CommandError::Refused(_)), "{e:?}");
    let message = e.to_string();
    assert!(
        message.starts_with(&format!("{reason}: ")),
        "`{message}` does not start with `{reason}: `"
    );
    for n in needles {
        assert!(message.contains(n), "`{message}` does not contain `{n}`");
    }
    assert_eq!(snapshot(s), before, "{command} changed the session");
}

/// The load curve of the contract's draft (8.4).
fn curve() -> Value {
    json!([
        {"kg": 0, "speed": 1.0, "sway": 1.0, "fatigue": 1.0},
        {"kg": 21.8, "speed": 0.95, "sway": 1.1, "fatigue": 1.3},
        {"kg": 32.7, "speed": 0.8, "sway": 1.3, "fatigue": 1.8},
        {"kg": 54.4, "speed": 0.5, "sway": 1.6, "fatigue": 3.0}
    ])
}

/// The world of the walkthrough, not playing yet: `Marine` at the origin with a vest on, a pack
/// on its back and a rifle in its primary slot; `Insurgent` 1.5 m east of it with a rig on and a
/// rifle of its own, lootable while down; and a radio lying on the ground a step to the west.
/// Every item has a neutral id.
pub(crate) fn loot_world() -> Session {
    let mut w = World::new("Loot", 3);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(w);
    let prefabs = [
        json!({"id": "mag_a", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": 0.25, "tags": ["magazine", "mag.a"]}]}),
        json!({"id": "mag_b", "name": "Magazine B", "components": [
            {"type": "item", "mass_kg": 0.82, "volume_l": 0.3, "tags": ["magazine", "mag.b"]}]}),
        json!({"id": "grenade_a", "name": "Grenade A", "components": [
            {"type": "item", "mass_kg": 0.4, "volume_l": 0.4, "tags": ["grenade"]}]}),
        json!({"id": "grenade_b", "name": "Grenade B", "components": [
            {"type": "item", "mass_kg": 0.31, "volume_l": 0.4, "tags": ["grenade", "grenade.hand"]}]}),
        json!({"id": "canteen_b", "name": "Canteen B", "components": [
            {"type": "item", "mass_kg": 1.1, "volume_l": 1.0, "tags": ["canteen"]}]}),
        json!({"id": "rifle_a", "name": "Rifle A", "components": [
            {"type": "item", "mass_kg": 3.7, "volume_l": 4.5,
             "tags": ["weapon", "weapon.long"]}]}),
        json!({"id": "rifle_b", "name": "Rifle B", "components": [
            {"type": "item", "mass_kg": 3.1, "volume_l": 4.5,
             "tags": ["weapon", "weapon.long"]}]}),
        json!({"id": "shirt_a", "name": "Shirt A", "components": [
            {"type": "item", "mass_kg": 3.3, "volume_l": 2.0, "tags": ["clothing", "worn"]}]}),
        json!({"id": "radio_a", "name": "Radio A", "components": [
            {"type": "item", "mass_kg": 1.2, "volume_l": 2.0, "tags": ["radio"],
             "pickup_prompt": "Take"}]}),
        json!({"id": "vest_a", "name": "Vest A", "components": [
            {"type": "item", "mass_kg": 7.4, "volume_l": 10.0, "tags": ["worn", "worn.armour"]},
            {"type": "container", "slots": [
                {"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.8},
                {"name": "grenade_l", "accepts": {"any": ["grenade"]}, "max_count": 1}]}]}),
        json!({"id": "rig_b", "name": "Rig B", "components": [
            {"type": "item", "mass_kg": 0.6, "volume_l": 3.0, "tags": ["worn", "worn.rig"]},
            {"type": "container", "slots": [
                {"name": "mag1", "accepts": {"all": ["mag.b"]}, "max_count": 1, "access_s": 0.8},
                {"name": "pocket_l", "accepts": {"any": ["grenade.hand"]}, "max_count": 1},
                {"name": "pocket_r", "access_s": 0.5}]}]}),
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 30.0, "tags": ["worn", "worn.back"]},
            {"type": "container", "slots": [
                {"name": "main", "accepts": {"none": ["weapon.long", "worn"]},
                 "max_volume_l": 25, "max_mass_kg": 40, "access_s": 4}]}]}),
        json!({"id": "bag_a", "name": "Heavy Bag A", "components": [
            {"type": "item", "mass_kg": 15.0, "volume_l": 20.0, "tags": ["bag"]}]}),
    ];
    for p in prefabs {
        run(&mut s, "prefab.add", p);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [
            {"type": "character", "load": {"exclude_tags": ["clothing"], "curve": curve()}},
            {"type": "health"},
            {"type": "container", "slots": [
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]},
                 "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1, "access_s": 1.0},
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1},
                {"name": "uniform", "worn": true, "accepts": {"any": ["clothing"]}},
                {"name": "hands", "max_count": 1, "access_s": 0.5}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Insurgent", "at": [1.5, 0], "components": [
            {"type": "character"},
            {"type": "health"},
            {"type": "container", "slots": [
                {"name": "rig", "worn": true, "accepts": {"any": ["worn.rig"]}, "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1}]}]}),
    );
    // The body is searched as "Search".
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "container", "loot_prompt": "Search",
            "slots": [
                {"name": "rig", "worn": true, "accepts": {"any": ["worn.rig"]}, "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1}]}}),
    );
    let put = |s: &mut Session, prefab: &str, container: Value, slot: &str| -> u64 {
        run(
            s,
            "inventory.spawn",
            json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
        )["id"]
            .as_u64()
            .unwrap()
    };
    let vest = put(&mut s, "vest_a", json!("Marine"), "armour");
    put(&mut s, "mag_a", json!(vest), "mag_1");
    put(&mut s, "mag_a", json!(vest), "mag_1");
    put(&mut s, "grenade_a", json!(vest), "grenade_l");
    put(&mut s, "pack_a", json!("Marine"), "back");
    put(&mut s, "shirt_a", json!("Marine"), "uniform");
    put(&mut s, "rifle_a", json!("Marine"), "primary");
    let rig = put(&mut s, "rig_b", json!("Insurgent"), "rig");
    put(&mut s, "mag_b", json!(rig), "mag1");
    put(&mut s, "grenade_b", json!(rig), "pocket_l");
    put(&mut s, "canteen_b", json!(rig), "pocket_r");
    put(&mut s, "rifle_b", json!("Insurgent"), "primary");
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [-0.6, 0], "name": "Radio"}),
    );
    s
}

/// The id of the entity called `name`.
pub(crate) fn id_of(s: &Session, name: &str) -> u64 {
    s.current_world().find(name).unwrap().0
}

/// The id of the item of prefab `prefab` held anywhere in `holder`'s tree (the first found).
pub(crate) fn item_of(s: &mut Session, holder: &str, prefab: &str) -> u64 {
    fn walk(slots: &Value, prefab: &str) -> Option<u64> {
        for slot in slots.as_array()? {
            for item in slot["items"].as_array()? {
                if item["prefab"] == prefab {
                    return item["id"].as_u64();
                }
                if let Some(found) = walk(&item["slots"], prefab) {
                    return Some(found);
                }
            }
        }
        None
    }
    let r = run(s, "inventory.get", json!({"entity": holder}));
    walk(&r["slots"], prefab).unwrap_or_else(|| panic!("no {prefab} in {holder}: {r}"))
}

/// Steps `ticks` and returns the events of the answer.
fn step(s: &mut Session, ticks: u64) -> Vec<Value> {
    run(s, "sim.step", json!({"ticks": ticks}))["events"]
        .as_array()
        .unwrap()
        .clone()
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

/// The ticks a `done_at_s` of the running world is, in whole ticks.
fn ticks_of(seconds: f64) -> u64 {
    (seconds * TICKS_PER_S).round() as u64
}

#[test]
fn a_marine_loots_a_body_as_the_walkthrough_has_it() {
    let mut s = loot_world();
    let (marine, insurgent) = (id_of(&s, "Marine"), id_of(&s, "Insurgent"));
    run(&mut s, "sim.start", json!({}));
    let mag_b = item_of(&mut s, "Insurgent", "mag_b");
    let pack = item_of(&mut s, "Marine", "pack_a");
    let to_pack = json!({"container": pack, "slot": "main"});
    // The insurgent is alive: nothing of it is the Marine's to take.
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": mag_b, "to": to_pack}),
        "not_lootable",
        &["lootable only while it is down"],
    );
    // It goes down, 1.5 m away: a down character with a lootable container is interactable
    // and lootable.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0}}),
    );
    let found = run(&mut s, "inventory.find", json!({"who": "Marine"}));
    assert_eq!(found["containers"], json!([insurgent]), "{found}");
    assert_eq!(found["ground"], json!([id_of(&s, "Radio")]));
    // An AKM-like magazine into a vest pouch of the other kind: refused by the rule.
    let vest = item_of(&mut s, "Marine", "vest_a");
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": mag_b, "to": {"container": vest, "slot": "mag_1"}}),
        "not_accepted",
        &["mag_b", "all [mag.a]"],
    );
    // Into the pack: accepted at once, landing after 0.8 + 4 s.
    let before = run(&mut s, "entity.get", json!({"id": "Marine"}))["load"]["counted_kg"]
        .as_f64()
        .unwrap();
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": mag_b, "to": to_pack}),
    );
    assert_eq!(r["moving"], json!(true));
    let lands = ticks_of(r["done_at_s"].as_f64().unwrap());
    assert_eq!(lands, 288, "0.8 s + 4 s of 60 ticks a second: {r}");
    // Meanwhile the item is in neither slot for queries.
    let body = run(&mut s, "inventory.get", json!({"entity": "Insurgent"}));
    assert_eq!(body["moving"].as_array().unwrap().len(), 1);
    assert_eq!(body["moving"][0]["id"], json!(mag_b));
    assert_eq!(body["moving"][0]["moving"], json!(true));
    let rig_slots = body["slots"][0]["items"][0]["slots"].as_array().unwrap();
    assert_eq!(rig_slots[0]["items"], json!([]), "{rig_slots:?}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": mag_b}))["moving"],
        json!(true)
    );
    // It lands on the tick, not a tick before.
    assert!(named(&step(&mut s, lands - 1), "item_moved").is_empty());
    let events = step(&mut s, 1);
    let moved = named(&events, "item_moved");
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(moved[0]["who"], json!(marine));
    assert_eq!(moved[0]["item"], json!(mag_b));
    assert_eq!(moved[0]["to"]["container"], json!(pack));
    assert_eq!(moved[0]["to"]["slot"], json!("main"));
    assert_eq!(moved[0]["from"]["slot"], json!("mag1"));
    let after = run(&mut s, "entity.get", json!({"id": "Marine"}))["load"]["counted_kg"]
        .as_f64()
        .unwrap();
    assert!((after - before - 0.82).abs() < 1e-9, "{before} {after}");
    // A hand grenade into the vest's grenade slot, which holds one: full. Into the pack: done.
    let grenade_b = item_of(&mut s, "Insurgent", "grenade_b");
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": grenade_b,
               "to": {"container": vest, "slot": "grenade_l"}}),
        "full_count",
        &["grenade_b", "slot grenade_l"],
    );
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": grenade_b, "to": to_pack}),
    );
    step(&mut s, ticks_of(r["done_at_s"].as_f64().unwrap()) - 288);
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": grenade_b}))["inside"]["container"],
        json!(pack)
    );
    // The rifle of the body into the Marine's primary slot, which holds one: full; into the
    // pack: not accepted (nothing long goes in).
    let rifle_b = item_of(&mut s, "Insurgent", "rifle_b");
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": rifle_b, "to": {"container": marine, "slot": "primary"}}),
        "full_count",
        &["rifle_b", "slot primary"],
    );
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": rifle_b, "to": to_pack}),
        "not_accepted",
        &["none [weapon.long, worn]"],
    );
    // The rig itself is worn: one loots the pouches, not what is worn.
    let rig = item_of(&mut s, "Insurgent", "rig_b");
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": rig, "to": to_pack}),
        "not_lootable",
        &["slot rig", "lootable_slot"],
    );
    // Drop the rifle, then take the other: its key now holds the insurgent's rifle.
    let rifle_a = item_of(&mut s, "Marine", "rifle_a");
    let now = run(&mut s, "sim.state", json!({}))["tick"]
        .as_u64()
        .unwrap();
    let dropped = run(
        &mut s,
        "inventory.drop",
        json!({"who": "Marine", "item": rifle_a}),
    );
    assert_eq!(
        ticks_of(dropped["done_at_s"].as_f64().unwrap()),
        now + 60,
        "1 s out of the primary slot"
    );
    let events = step(&mut s, 60);
    let down = named(&events, "item_dropped");
    assert_eq!(down.len(), 1, "{events:?}");
    assert_eq!(down[0]["item"], json!(rifle_a));
    let place = down[0]["position"].as_array().unwrap();
    assert!((place[2].as_f64().unwrap() + 0.8).abs() < 1e-9, "{place:?}");
    let now = run(&mut s, "sim.state", json!({}))["tick"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": rifle_b, "to": {"container": marine, "slot": "primary"}}),
    );
    // No access time out of the body's primary slot, 1 s into the Marine's own.
    assert_eq!(ticks_of(r["done_at_s"].as_f64().unwrap()), now + 60);
    let events = step(&mut s, 60);
    assert_eq!(named(&events, "item_moved").len(), 1, "{events:?}");
    let marine_slots = run(&mut s, "inventory.get", json!({"entity": "Marine"}));
    let primary = marine_slots["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["name"] == "primary")
        .unwrap();
    assert_eq!(primary["items"][0]["prefab"], json!("rifle_b"), "{primary}");
}

#[test]
fn a_move_whose_target_went_out_of_reach_fails_and_the_item_stays() {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0}}),
    );
    let canteen = item_of(&mut s, "Insurgent", "canteen_b");
    let pack = item_of(&mut s, "Marine", "pack_a");
    let marine = id_of(&s, "Marine");
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": canteen, "to": {"container": pack, "slot": "main"}}),
    );
    let lands = ticks_of(r["done_at_s"].as_f64().unwrap());
    assert_eq!(lands, 270, "0.5 s out of the pocket plus 4 s into the pack");
    step(&mut s, 30);
    // The Marine steps back to 3 m from the body (the game master's hand, as a move would).
    run(
        &mut s,
        "entity.set",
        json!({"id": "Marine", "position": [-1.5, 0, 0]}),
    );
    let events = step(&mut s, lands - 30);
    let failed = named(&events, "inventory_failed");
    assert_eq!(failed.len(), 1, "{events:?}");
    assert_eq!(failed[0]["reason"], json!("out_of_reach"));
    assert_eq!(failed[0]["who"], json!(marine));
    assert_eq!(failed[0]["item"], json!(canteen));
    assert!(named(&events, "item_moved").is_empty());
    // It is still on the body, no longer moving, and the queue is empty.
    let got = run(&mut s, "entity.get", json!({"id": canteen}));
    assert_eq!(got["moving"], json!(false));
    assert_eq!(got["inside"]["slot"], json!("pocket_r"));
    let body = run(&mut s, "inventory.get", json!({"entity": "Insurgent"}));
    assert_eq!(body["moving"], json!([]));
    // The refusal as `as` sees it: the other pane closes, nothing listed, `reachable` false.
    let seen = run(
        &mut s,
        "inventory.get",
        json!({"entity": "Insurgent", "as": "Marine"}),
    );
    assert_eq!(seen["reachable"], json!(false));
    assert_eq!(seen["slots"], json!([]));
    assert!(seen["reason"].as_str().unwrap().starts_with("out_of_reach"));
}

#[test]
fn every_refusal_of_a_character_names_its_reason() {
    let mut s = loot_world();
    let pack = item_of(&mut s, "Marine", "pack_a");
    let canteen = item_of(&mut s, "Insurgent", "canteen_b");
    let to_pack = json!({"container": pack, "slot": "main"});
    // Not playing: no time passes, so a move lands at once, checked all the same.
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": canteen, "to": to_pack}),
        "not_lootable",
        &["lootable only while it is down"],
    );
    // Out of reach: the body is 6 m away.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0}}),
    );
    run(
        &mut s,
        "entity.set",
        json!({"id": "Insurgent", "position": [6, 0, 0]}),
    );
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": canteen, "to": to_pack}),
        "out_of_reach",
        &["6.00 m", "reaches 2 m"],
    );
    // A radio lying 0.6 m away may be picked up; one farther may not.
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [9, 9], "name": "Far Radio"}),
    );
    denied(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Far Radio"}),
        "out_of_reach",
        &["radio_a", "m from the eye"],
    );
    // A pick up of an item in a slot, and a drop of one on the ground, are told apart.
    let e = s
        .run(
            "inventory.pickup",
            &json!({"who": "Marine", "item": canteen}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("inventory.move"), "{e}");
    let e = s
        .run("inventory.drop", &json!({"who": "Marine", "item": "Radio"}))
        .unwrap_err();
    assert!(e.to_string().contains("on the ground already"), "{e}");
    // Down: a character that is down acts on nothing.
    run(
        &mut s,
        "entity.set",
        json!({"id": "Insurgent", "position": [1.5, 0, 0]}),
    );
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Marine", "component": {"type": "health", "current": 0}}),
    );
    denied(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Radio"}),
        "down",
        &["is down and acts on nothing"],
    );
    let e = s
        .run("inventory.find", &json!({"who": "Marine"}))
        .unwrap_err();
    assert!(e.to_string().starts_with("down: "), "{e}");
}

#[test]
fn moves_queue_in_order_at_most_eight_and_an_item_moves_once() {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    let marine = id_of(&s, "Marine");
    // Eight bags of loose items on the ground and one more than the queue holds.
    let mut ids = Vec::new();
    for i in 0..9 {
        let id = run(
            &mut s,
            "prefab.spawn",
            json!({"prefab": "mag_a", "at": [0.1 * f64::from(i), 0.2], "name": format!("Loose {i}")}),
        );
        ids.push(id["id"].as_u64().unwrap());
    }
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Marine", "component": {"type": "container", "slots": [
            {"name": "bag", "access_s": 0.25}]}}),
    );
    let first = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": ids[0], "to": {"container": marine, "slot": "bag"}}),
    );
    assert_eq!(first["queued"], json!(0));
    assert_eq!(ticks_of(first["done_at_s"].as_f64().unwrap()), 15);
    // The same item twice: it is already moving.
    denied(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": ids[0], "to": {"container": marine, "slot": "bag"}}),
        "moving",
        &["transfer under way"],
    );
    for (n, id) in ids.iter().enumerate().take(8).skip(1) {
        let last = run(
            &mut s,
            "inventory.pickup",
            json!({"who": "Marine", "item": id, "to": {"container": marine, "slot": "bag"}}),
        );
        assert_eq!(last["queued"], json!(n));
        // Each starts when the one before has landed: 15 ticks after it.
        assert_eq!(
            ticks_of(last["done_at_s"].as_f64().unwrap()),
            15 * (n as u64 + 1)
        );
    }
    denied(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": ids[8], "to": {"container": marine, "slot": "bag"}}),
        "busy",
        &["8 transfers under way"],
    );
    // They land one after the other, in the order asked.
    let events = step(&mut s, 15 * 8);
    let picked: Vec<u64> = named(&events, "item_picked")
        .iter()
        .map(|e| e["item"].as_u64().unwrap())
        .collect();
    assert_eq!(picked, ids[..8], "{events:?}");
    let ticks: Vec<u64> = named(&events, "item_picked")
        .iter()
        .map(|e| e["tick"].as_u64().unwrap())
        .collect();
    assert_eq!(ticks, (1..=8).map(|n| 15 * n).collect::<Vec<u64>>());
}

#[test]
fn a_character_with_a_move_under_way_does_not_fire() {
    let mut s = loot_world();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gunner", "at": [10, 10], "components": [
            {"type": "character"},
            {"type": "launcher", "magazine": 30, "rate_s": 0.2},
            {"type": "container", "slots": [
                {"name": "pack", "access_s": 2.0}, {"name": "belt", "access_s": 1.0}]}]}),
    );
    run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a", "into": {"container": "Gunner", "slot": "pack"}}),
    );
    run(&mut s, "sim.start", json!({}));
    let shots = |s: &mut Session| {
        let state = run(s, "sim.state", json!({}));
        let c = state["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Gunner")
            .unwrap()
            .clone();
        c["magazine"]["shots"].as_u64().unwrap()
    };
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Gunner", "fire": true, "face": [10, -60]}),
    );
    // Firing: shots leave the launcher.
    step(&mut s, 60);
    let fired = shots(&mut s);
    assert!(fired >= 3, "{fired} shots in a second");
    // A move of 3 s: it fires nothing until the item has landed.
    let mag =
        run(&mut s, "inventory.get", json!({"entity": "Gunner"}))["slots"][0]["items"][0]["id"]
            .as_u64()
            .unwrap();
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Gunner", "item": mag, "to": {"container": "Gunner", "slot": "belt"}}),
    );
    assert_eq!(ticks_of(r["done_at_s"].as_f64().unwrap()), 60 + 180);
    step(&mut s, 170);
    assert_eq!(shots(&mut s), fired, "nothing fired while the move ran");
    let events = step(&mut s, 10);
    assert_eq!(named(&events, "item_moved").len(), 1, "{events:?}");
    step(&mut s, 60);
    assert!(
        shots(&mut s) > fired,
        "it fires again once the item has landed"
    );
}

/// The factor of the contract's curve at `kg` counted kilograms.
fn speed_at(kg: f64) -> f64 {
    let points = [(0.0, 1.0), (21.8, 0.95), (32.7, 0.8), (54.4, 0.5)];
    for pair in points.windows(2) {
        let ((k0, v0), (k1, v1)) = (pair[0], pair[1]);
        if kg <= k1 {
            return v0 + (v1 - v0) * (kg - k0) / (k1 - k0);
        }
    }
    0.5
}

#[test]
fn dropping_a_heavy_bag_raises_the_run_speed_by_the_curves_factor() {
    let mut s = loot_world();
    // 15 kg in the hands on top of the 13.5 kg of the vest, the pack and the rifle: 28.5 kg,
    // between the 21.8 kg point (0.95) and the 32.7 kg point (0.8).
    let bag = run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "bag_a", "into": {"container": "Marine", "slot": "hands"}}),
    )["id"]
        .as_u64()
        .unwrap();
    run(&mut s, "sim.start", json!({}));
    let report = run(&mut s, "entity.get", json!({"id": "Marine"}))["load"].clone();
    // The shirt is clothing and does not count.
    let counted = 7.4 + 1.0 + 0.4 + 1.0 + 3.7 + 15.0;
    assert!(
        (report["counted_kg"].as_f64().unwrap() - counted).abs() < 1e-9,
        "{report}"
    );
    assert!((report["mass_kg"].as_f64().unwrap() - counted - 3.3).abs() < 1e-9);
    assert!((report["speed"].as_f64().unwrap() - speed_at(counted)).abs() < 1e-12);
    assert!(
        (report["sway"].as_f64().unwrap() - (1.1 + (1.3 - 1.1) * (counted - 21.8) / 10.9)).abs()
            < 1e-12
    );
    let speed = |s: &mut Session| {
        let state = run(s, "sim.state", json!({}));
        let c = state["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Marine")
            .unwrap()
            .clone();
        let v = c["velocity"].as_array().unwrap();
        {
            let (x, z) = (v[0].as_f64().unwrap(), v[2].as_f64().unwrap());
            (x * x + z * z).sqrt()
        }
    };
    let run_north = |s: &mut Session| {
        run(
            s,
            "sim.input",
            json!({"entity": "Marine", "forward": 1, "run": true, "yaw_deg": 0}),
        );
        step(s, 30);
        let v = speed(s);
        run(
            s,
            "sim.input",
            json!({"entity": "Marine", "forward": 0, "run": false}),
        );
        step(s, 5);
        v
    };
    let loaded = run_north(&mut s);
    assert!((loaded - 5.0 * speed_at(counted)).abs() < 1e-9, "{loaded}");
    // Drop it where it stands: 0.5 s out of the hands.
    let r = run(
        &mut s,
        "inventory.drop",
        json!({"who": "Marine", "item": bag}),
    );
    let now = run(&mut s, "sim.state", json!({}))["tick"]
        .as_u64()
        .unwrap();
    let events = step(&mut s, ticks_of(r["done_at_s"].as_f64().unwrap()) - now);
    assert_eq!(named(&events, "item_dropped").len(), 1, "{events:?}");
    let counted_now = counted - 15.0;
    let report = run(&mut s, "entity.get", json!({"id": "Marine"}))["load"].clone();
    assert!((report["counted_kg"].as_f64().unwrap() - counted_now).abs() < 1e-9);
    assert!((report["speed"].as_f64().unwrap() - speed_at(counted_now)).abs() < 1e-12);
    let lighter = run_north(&mut s);
    assert!(
        (lighter - 5.0 * speed_at(counted_now)).abs() < 1e-9,
        "{lighter}"
    );
    assert!(lighter > loaded, "{lighter} {loaded}");
    let ratio = lighter / loaded;
    assert!((ratio - speed_at(counted_now) / speed_at(counted)).abs() < 1e-9);
}

#[test]
fn a_trigger_on_a_pick_up_of_a_prefab_finishes_an_objective() {
    let mut s = loot_world();
    run(
        &mut s,
        "objective.add",
        json!({"id": "find-radio", "title": "Find the radio"}),
    );
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Marine", "component": {"type": "container", "slots": [
            {"name": "bag", "access_s": 0.5}, {"name": "second"}]}}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "radio-found", "when": {"event": "item_picked", "item": "prefab:radio_a",
                                             "who": "Marine"},
               "do": [{"command": "objective.set",
                       "params": {"id": "find-radio", "status": "done"}}]}),
    );
    // Another item picked up does not fire it.
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "mag_a", "at": [0.3, 0.2], "name": "Other"}),
    );
    run(&mut s, "sim.start", json!({}));
    let marine = id_of(&s, "Marine");
    run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Other", "to": {"container": marine, "slot": "bag"}}),
    );
    let r = run(&mut s, "sim.step", json!({"seconds": 1}));
    assert_eq!(
        named(r["events"].as_array().unwrap(), "item_picked").len(),
        1
    );
    assert_eq!(r["fired"], json!([]));
    assert_eq!(
        s.current_world().objective("find-radio").unwrap().status,
        gamecraft_world::ObjectiveStatus::Open
    );
    // The radio: the pick up emits the event and the trigger fires on the same tick.
    run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Radio"}),
    );
    let r = run(&mut s, "sim.step", json!({"seconds": 1}));
    let picked = named(r["events"].as_array().unwrap(), "item_picked");
    assert_eq!(picked.len(), 1, "{r}");
    assert_eq!(r["fired"][0]["trigger"], json!("radio-found"));
    assert_eq!(r["fired"][0]["ok"], json!(true));
    assert_eq!(
        s.current_world().objective("find-radio").unwrap().status,
        gamecraft_world::ObjectiveStatus::Done
    );
}

#[test]
fn a_journal_with_moves_replays_to_the_same_hash() {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0}}),
    );
    let pack = item_of(&mut s, "Marine", "pack_a");
    let mag_b = item_of(&mut s, "Insurgent", "mag_b");
    let rifle_a = item_of(&mut s, "Marine", "rifle_a");
    run(
        &mut s,
        "inventory.move",
        json!({"who": "Marine", "item": mag_b, "to": {"container": pack, "slot": "main"}}),
    );
    step(&mut s, 100);
    step(&mut s, 200);
    run(
        &mut s,
        "inventory.drop",
        json!({"who": "Marine", "item": rifle_a}),
    );
    step(&mut s, 61);
    run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": rifle_a, "to": {"container": "Marine", "slot": "primary"}}),
    );
    step(&mut s, 70);
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert!(commands.contains(&"inventory.move"), "{commands:?}");
    assert!(commands.contains(&"inventory.pickup"), "{commands:?}");
    assert!(commands.contains(&"inventory.drop"), "{commands:?}");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.current_world(), s.current_world());
    // Through the file format too.
    let back = gamecraft_engine::journal::Journal::from_json(&journal.to_json().unwrap()).unwrap();
    assert_eq!(back.replay(None).unwrap().divergence, None);
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    for (command, params, needle) in [
        (
            "inventory.move",
            json!({"who": "Marine", "item": "Radio", "to": {"container": "Marine"}}),
            "slot",
        ),
        (
            "inventory.move",
            json!({"who": "Marine", "item": "Radio", "to": {"container": "Marine", "slot": "hands"}, "count": 0}),
            "count",
        ),
        (
            "inventory.move",
            json!({"who": "Nobody", "item": "Radio", "to": {"container": "Marine", "slot": "hands"}}),
            "Nobody",
        ),
        ("inventory.pickup", json!({"item": "Radio"}), "who"),
        ("inventory.pickup", json!({"who": "Marine"}), "item"),
        (
            "inventory.pickup",
            json!({"who": "Marine", "item": "Radio", "to": 5}),
            "to",
        ),
        ("inventory.drop", json!({"item": "Radio"}), "`at`"),
        ("inventory.find", json!({}), "who"),
        (
            "inventory.find",
            json!({"who": "Marine", "radius_m": 50}),
            "radius_m",
        ),
        (
            "inventory.find",
            json!({"who": "Marine", "radius_m": -1}),
            "radius_m",
        ),
        (
            "inventory.get",
            json!({"entity": "Marine", "as": "Nobody"}),
            "Nobody",
        ),
    ] {
        let e = s.run(command, &params).expect_err(command);
        let message = e.to_string();
        assert!(
            message.contains(needle),
            "{command} {params}: `{message}` does not name `{needle}`"
        );
    }
    // A character without a container has nowhere to put a pick up by itself.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Bare", "at": [-0.3, 0.2], "components": [{"type": "character"}]}),
    );
    let e = s
        .run("inventory.pickup", &json!({"who": "Bare", "item": "Radio"}))
        .unwrap_err();
    assert!(e.to_string().contains("give `to`"), "{e}");
}

#[test]
fn a_pick_up_without_a_target_takes_the_first_slot_in_the_pickup_order() {
    let mut s = loot_world();
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Marine", "component": {"type": "container",
            "pickup_order": ["second", "bag"], "slots": [
                {"name": "bag", "max_count": 1}, {"name": "second", "max_count": 1}]}}),
    );
    // Not playing: it lands at once, into the first slot of the order that takes it.
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Radio"}),
    );
    assert_eq!(r["to"]["slot"], json!("second"), "{r}");
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [-0.3, 0.2], "name": "Radio 2"}),
    );
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Radio 2"}),
    );
    assert_eq!(r["to"]["slot"], json!("bag"), "{r}");
    run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [-0.3, 0.1], "name": "Radio 3"}),
    );
    denied(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": "Radio 3"}),
        "full_count",
        &["radio_a", "slot second"],
    );
    // A world that names a slot that is not there is refused, naming the field.
    let e = s
        .run(
            "entity.set_component",
            &json!({"id": "Marine", "component": {"type": "container",
                "pickup_order": ["nowhere"], "slots": [{"name": "bag"}]}}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("container.pickup_order[0]"), "{e}");
}

/// The Marine's container with a `pickup_order`: the pack's `main` first, the hand as the
/// fallback, as the game built on the engine writes its body.
/// The Marine's container with the `pickup_order` `["main", "hands"]`, wearing `pack` on its
/// back (a `set_component` replaces the slots, so the pack is written into its slot).
pub(crate) fn pickup_order_wearing(s: &mut Session, pack: u64) {
    run(
        s,
        "entity.set_component",
        json!({"id": "Marine", "component": {"type": "container", "pickup_order": ["main", "hands"],
            "slots": [
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1,
                 "items": [pack]},
                {"name": "hands", "max_count": 1, "access_s": 0.5}]}}),
    );
}

/// A radio lying on the ground a step west of the Marine, by id.
fn loose_radio(s: &mut Session, name: &str, at: [f64; 2]) -> u64 {
    run(
        s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": at, "name": name}),
    )["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_pick_up_order_name_may_be_a_slot_of_a_worn_container() {
    let mut s = loot_world();
    let pack = id_of(&s, "Pack A");
    let marine = id_of(&s, "Marine");
    pickup_order_wearing(&mut s, pack);
    // Into the pack's `main`, the first name, wherever the pack is worn.
    let radio = loose_radio(&mut s, "Radio 2", [-0.3, 0.2]);
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": radio}),
    );
    assert_eq!(r["to"]["container"], json!(pack), "{r}");
    assert_eq!(r["to"]["slot"], json!("main"), "{r}");
    // The pack taken off: the name drops out, and the hand takes it.
    run(
        &mut s,
        "inventory.drop",
        json!({"item": pack, "at": [0.0, 2.0]}),
    );
    let radio = loose_radio(&mut s, "Radio 3", [-0.3, 0.1]);
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": radio}),
    );
    assert_eq!(r["to"]["container"], json!(marine), "{r}");
    assert_eq!(r["to"]["slot"], json!("hands"), "{r}");
    // Worn again: back into the pack.
    run(
        &mut s,
        "inventory.move",
        json!({"item": pack, "to": {"container": "Marine", "slot": "back"}}),
    );
    let radio = loose_radio(&mut s, "Radio 4", [-0.3, 0.0]);
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": radio}),
    );
    assert_eq!(r["to"]["container"], json!(pack), "{r}");
    assert_eq!(r["to"]["slot"], json!("main"), "{r}");
    // The hand emptied, then the pack's slot full (it holds two, and may hold two): the next
    // name, the hand.
    run(
        &mut s,
        "inventory.drop",
        json!({"item": "Radio 3", "at": [0.0, 2.0]}),
    );
    let held = [id_of(&s, "Radio 2"), id_of(&s, "Radio 4")];
    run(
        &mut s,
        "entity.set_component",
        json!({"id": pack, "component": {"type": "container", "slots": [
            {"name": "main", "max_count": 2, "items": held}]}}),
    );
    let radio = loose_radio(&mut s, "Radio 5", [-0.3, -0.1]);
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": radio}),
    );
    assert_eq!(r["to"]["container"], json!(marine), "{r}");
    assert_eq!(r["to"]["slot"], json!("hands"), "{r}");
    // A name nobody has is a typo: refused, naming the field and the names there are.
    let e = s
        .run(
            "entity.set_component",
            &json!({"id": "Marine", "component": {"type": "container",
                "pickup_order": ["mainn", "hands"], "slots": [{"name": "back"}]}}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("container.pickup_order[0]"), "{e}");
    assert!(
        e.contains("\"mainn\"") && e.contains("back") && e.contains("\"main\""),
        "{e}"
    );
    // A body may name its pack's slot before any pack is worn: the pack is a prefab.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [5, 5], "components": [
            {"type": "character"},
            {"type": "container", "pickup_order": ["main", "hands"], "slots": [
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1},
                {"name": "hands", "max_count": 1}]}]}),
    );
    let radio = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [4.4, 5], "name": "Radio 6"}),
    )["id"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Scout", "item": radio}),
    );
    assert_eq!(
        r["to"]["slot"],
        json!("hands"),
        "nothing worn has `main`: {r}"
    );
    run(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "pack_a", "into": {"container": "Scout", "slot": "back"}}),
    );
    let radio = run(
        &mut s,
        "prefab.spawn",
        json!({"prefab": "radio_a", "at": [4.5, 5], "name": "Radio 7"}),
    )["id"]
        .as_u64()
        .unwrap();
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Scout", "item": radio}),
    );
    assert_eq!(r["to"]["slot"], json!("main"), "worn later: {r}");
}

#[test]
fn a_down_body_and_an_item_on_the_ground_are_interactable_with_their_prompts() {
    let mut s = loot_world();
    run(&mut s, "sim.start", json!({}));
    let (radio, insurgent) = (id_of(&s, "Radio"), id_of(&s, "Insurgent"));
    // Face the radio (west of the Marine) and press interact: the usual `interact` event on
    // the item, whose prompt makes it one.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "yaw_deg": 90, "interact": true}),
    );
    let events = step(&mut s, 1);
    let interacted = named(&events, "interact");
    assert_eq!(interacted.len(), 1, "{events:?}");
    assert_eq!(interacted[0]["target"], json!(radio));
    // The body: not interactable while it is alive, interactable once it is down.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "yaw_deg": 270, "interact": false}),
    );
    step(&mut s, 1);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "interact": true}),
    );
    assert!(
        named(&step(&mut s, 1), "interact").is_empty(),
        "alive: nothing to search"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "interact": false}),
    );
    step(&mut s, 1);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Insurgent", "component": {"type": "health", "current": 0, }}),
    );
    // The component was replaced: the loot prompt lives on the container, which stays.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Marine", "interact": true}),
    );
    let events = step(&mut s, 1);
    let interacted = named(&events, "interact");
    assert_eq!(interacted.len(), 1, "{events:?}");
    assert_eq!(interacted[0]["target"], json!(insurgent));
}
