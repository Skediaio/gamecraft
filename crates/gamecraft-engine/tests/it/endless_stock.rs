//! Endless stock (`docs/design/inventory.md`, *Endless stock*) through the commands: a
//! container whose `stock` is `endless` shows it in `inventory.get`, `entity.get` and the
//! component catalog; a character's take, the game master's move, a drop and a throw out of it
//! land a copy of the item and of everything it holds while the original stays; the taker
//! holds a weapon with a full magazine of its own and fires it; a limited container still
//! moves the item; a replay of the journal ends on the same hash; a copy over its cap and a
//! full target are refused and copy nothing; and a reload out of an endless pouch copies the
//! magazine.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use crate::transfer::{id_of, item_of};
use gamecraft_engine::CommandError;
use gamecraft_engine::Session;
use serde_json::{Value, json};

const TICKS_PER_S: f64 = 60.0;

/// The rounds of a full 30-round magazine of the kits: 25 ball, then 5 tracer.
fn thirty() -> Value {
    json!([{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}])
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A refusal: its sentence starts with `reason` and names every one of `needles`, and the
/// session is exactly as before.
fn denied(s: &mut Session, command: &str, params: Value, reason: &str, needles: &[&str]) {
    let before = common::snapshot(s);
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
    assert_eq!(common::snapshot(s), before, "{command} changed the session");
}

/// Puts a prefab's item in slot `slot` of the container `container`: its id.
fn put(s: &mut Session, prefab: &str, container: Value, slot: &str) -> u64 {
    run(
        s,
        "inventory.spawn",
        json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn ticks_of(seconds: f64) -> u64 {
    (seconds * TICKS_PER_S).round() as u64
}

/// Steps `ticks` of the simulation: the answer.
fn step(s: &mut Session, ticks: u64) -> Value {
    run(s, "sim.step", json!({"ticks": ticks}))
}

/// The events named `name` of a step's answer.
fn events_of(step: &Value, name: &str) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == name)
        .cloned()
        .collect()
}

/// The rounds a character's weapon fired in one step.
fn shots_in(step: &Value) -> usize {
    step["shots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["shot"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x == "fire"))
        })
        .count()
}

/// What `sim.state` says of the Rifleman.
fn rifleman_state(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Rifleman" || c["held"].is_string())
        .cloned()
        .unwrap()
}

/// `inventory.get` of `holder`: everything it holds.
fn held(s: &mut Session, holder: Value) -> Value {
    run(s, "inventory.get", json!({"entity": holder}))
}

/// The slot named `name` of an `inventory.get` answer.
fn slot_of<'a>(answer: &'a Value, name: &str) -> &'a Value {
    answer["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["name"] == name)
        .unwrap_or_else(|| panic!("no slot {name}: {answer}"))
}

/// The ids of the items in the slots of an `inventory.get` answer, in order.
fn item_ids(answer: &Value) -> Vec<u64> {
    answer["slots"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|slot| slot["items"].as_array().unwrap().iter())
        .map(|item| item["id"].as_u64().unwrap())
        .collect()
}

/// What a full 30-round magazine holds once `spent` (at most 25) rounds left it: the balls
/// fire first, the tracers stay for the end.
fn rounds_left(spent: usize) -> Value {
    json!([{"ammo": "ball_a", "n": 25 - spent}, {"ammo": "tracer_a", "n": 5}])
}

/// The rifleman of `weapon_kit`, not playing yet, beside an arsenal: a crate 1 m east whose
/// stock is endless, with a rack of weapons (a rifle, a full magazine in its well), spare
/// magazines, a box holding a magazine and a place for kits; and a limited `Locker` 1 m west
/// with one slot, within the rifleman's reach too. The rifleman's own rifle is in the locker,
/// so its primary slot (the held one) is free, and it has a `carry` slot for weapons.
fn rifleman_at_the_arsenal() -> Session {
    let mut s = crate::weapon_kit::rifleman();
    run(
        &mut s,
        "prefab.add",
        json!({"id": "box_a", "name": "Box A", "components": [
            {"type": "item", "mass_kg": 0.2, "volume_l": 2.0, "tags": ["box"]},
            {"type": "container", "slots": [{"name": "in", "accepts": {"all": ["mag.a"]},
                                             "max_count": 4}]}]}),
    );
    run(
        &mut s,
        "prefab.add",
        json!({"id": "kit_big", "name": "Big Kit", "components": [
            {"type": "item", "mass_kg": 0.1, "tags": ["kit"]},
            {"type": "container", "slots": [{"name": "in"}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Arsenal", "at": [1, 0], "components": [
            {"type": "container", "lootable": "always", "stock": "endless", "loot_prompt": "Take",
             "slots": [
                {"name": "rack", "accepts": {"all": ["weapon"]}, "max_count": 4},
                {"name": "mags", "accepts": {"all": ["mag.a"]}, "max_count": 8},
                {"name": "boxes", "accepts": {"all": ["box"]}, "max_count": 4},
                {"name": "kits", "accepts": {"all": ["kit"]}}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Locker", "at": [-1, 0], "components": [
            {"type": "container", "lootable": "always", "slots": [{"name": "in"}]}]}),
    );
    let (vest, own, pistol) = (
        item_of(&mut s, "Rifleman", "vest_a"),
        item_of(&mut s, "Rifleman", "rifle_a"),
        item_of(&mut s, "Rifleman", "pistol_a"),
    );
    run(
        &mut s,
        "inventory.move",
        json!({"item": own, "to": {"container": "Locker", "slot": "in"}}),
    );
    // The same slots with one more, `carry`. A component set replaces the slots whole, so
    // the vest and the pistol are listed again where they were.
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Rifleman", "component": {"type": "container",
            "reload_from": ["mag_1", "mag_2"], "held": "primary", "slots": [
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]},
                 "max_count": 1, "items": [vest]},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1},
                {"name": "sidearm", "weapon_key": 3, "accepts": {"all": ["weapon.short"]},
                 "max_count": 1, "items": [pistol]},
                {"name": "carry", "accepts": {"all": ["weapon"]}, "max_count": 2}]}}),
    );
    let rifle = put(&mut s, "rifle_a", json!("Arsenal"), "rack");
    put(&mut s, "mag_a_30", json!(rifle), "well");
    put(&mut s, "mag_a_30", json!("Arsenal"), "mags");
    put(&mut s, "mag_a_30", json!("Arsenal"), "mags");
    let box_id = put(&mut s, "box_a", json!("Arsenal"), "boxes");
    put(&mut s, "mag_a_30", json!(box_id), "in");
    s
}

/// The first spare magazine of the arsenal (the `mags` slot).
fn spare_mag(s: &mut Session) -> u64 {
    slot_of(&held(s, json!("Arsenal")), "mags")["items"][0]["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn inventory_get_entity_get_and_the_catalog_show_the_stock() {
    let mut s = rifleman_at_the_arsenal();
    assert_eq!(held(&mut s, json!("Arsenal"))["stock"], json!("endless"));
    assert_eq!(held(&mut s, json!("Locker"))["stock"], json!("limited"));
    let e = run(&mut s, "entity.get", json!({"id": "Arsenal"}));
    assert_eq!(e["inventory"]["stock"], json!("endless"));
    let e = run(&mut s, "entity.get", json!({"id": "Locker"}));
    assert_eq!(e["inventory"]["stock"], json!("limited"));
    // A container item says its own: the box in the endless crate and the rifle's well are
    // limited, whoever holds them.
    let deep = held(&mut s, json!("Arsenal"));
    let box_item = &slot_of(&deep, "boxes")["items"][0];
    assert_eq!(box_item["prefab"], json!("box_a"));
    assert_eq!(box_item["stock"], json!("limited"));
    assert_eq!(
        slot_of(&deep, "rack")["items"][0]["stock"],
        json!("limited")
    );
    // At depth 1 the slots of an item are not listed; its stock still is.
    let flat = run(
        &mut s,
        "inventory.get",
        json!({"entity": "Arsenal", "depth": 1}),
    );
    let rifle = &slot_of(&flat, "rack")["items"][0];
    assert_eq!(rifle["stock"], json!("limited"));
    assert!(rifle.get("slots").is_none(), "{rifle}");
    // A box that says so is endless, inside the crate. A component set replaces the slots
    // whole: its magazine is listed again.
    let box_id = box_item["id"].as_u64().unwrap();
    let box_mag = slot_of(box_item, "in")["items"][0]["id"].as_u64().unwrap();
    run(
        &mut s,
        "entity.set_component",
        json!({"id": box_id, "component": {"type": "container", "stock": "endless",
            "slots": [{"name": "in", "accepts": {"all": ["mag.a"]}, "max_count": 4,
                       "items": [box_mag]}]}}),
    );
    let deep = held(&mut s, json!("Arsenal"));
    assert_eq!(
        slot_of(&deep, "boxes")["items"][0]["stock"],
        json!("endless")
    );
    // Setting it kept what the box held.
    assert_eq!(
        slot_of(&deep, "boxes")["items"][0]["slots"][0]["items"][0]["rounds"],
        thirty()
    );
    // What is not a stock is refused, naming what is.
    let e = s
        .run(
            "entity.set_component",
            &json!({"id": "Locker", "component": {"type": "container", "stock": "infinite",
                "slots": [{"name": "in"}]}}),
        )
        .unwrap_err();
    assert!(e.to_string().contains("stock"), "{e}");
    assert!(e.to_string().contains("endless"), "{e}");
    // The file writes it only where it is endless, and reads back byte for byte.
    let text = s.document().to_json().unwrap();
    assert_eq!(text.matches("\"endless\"").count(), 2, "{text}");
    let back = gamecraft_world::World::from_json(&text).unwrap();
    assert_eq!(back.to_json().unwrap(), text);
    // The catalog names the field, and its example has it.
    let list = run(&mut s, "component.list", json!({}));
    let container = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["type"] == "container")
        .cloned()
        .unwrap_or_else(|| panic!("{list}"));
    let field = container["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "stock")
        .cloned()
        .unwrap_or_else(|| panic!("{container}"));
    assert_eq!(field["type"], json!("\"limited\"|\"endless\""), "{field}");
    assert!(field["doc"].as_str().unwrap().contains("copy"), "{field}");
    assert_eq!(
        container["example"]["stock"],
        json!("endless"),
        "{container}"
    );
    assert!(container["summary"].as_str().unwrap().contains("endless"));
}

#[test]
fn a_take_out_of_the_arsenal_lands_a_copy_and_the_crate_keeps_its_rifle() {
    let mut s = rifleman_at_the_arsenal();
    let (rifleman, arsenal) = (id_of(&s, "Rifleman"), id_of(&s, "Arsenal"));
    run(&mut s, "sim.start", json!({}));
    let crate_rifle = item_of(&mut s, "Arsenal", "rifle_a");
    // The first magazine found in the crate is the one in its rifle's well.
    let crate_mag = item_of(&mut s, "Arsenal", "mag_a_30");
    let next = s.current_world().next_entity_id().0;
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": crate_rifle,
               "to": {"container": "Rifleman", "slot": "primary"}}),
    );
    assert_eq!(r["copied"], json!(true), "{r}");
    assert_eq!(r["moving"], json!(true));
    assert_eq!(
        r["item"],
        json!(crate_rifle),
        "the item's own id while it is queued"
    );
    assert_eq!(ticks_of(r["done_at_s"].as_f64().unwrap()), 1, "{r}");
    let events = step(&mut s, 1);
    let moved = events_of(&events, "item_moved");
    assert_eq!(moved.len(), 1, "{events:?}");
    let copy = moved[0]["item"].as_u64().unwrap();
    assert_ne!(copy, crate_rifle);
    assert_eq!(copy, next, "the next free id");
    assert_eq!(moved[0]["who"], json!(rifleman));
    assert_eq!(moved[0]["from"]["container"], json!(arsenal));
    assert_eq!(moved[0]["from"]["slot"], json!("rack"));
    assert_eq!(moved[0]["to"]["container"], json!(rifleman));
    assert_eq!(moved[0]["to"]["slot"], json!("primary"));
    // The crate still holds the original, with its magazine and its rounds.
    let crate_now = held(&mut s, json!("Arsenal"));
    assert_eq!(crate_now["moving"], json!([]));
    let rifle_in_crate = &slot_of(&crate_now, "rack")["items"][0];
    assert_eq!(rifle_in_crate["id"], json!(crate_rifle));
    assert_eq!(
        slot_of(rifle_in_crate, "well")["items"][0]["id"],
        json!(crate_mag)
    );
    assert_eq!(
        slot_of(rifle_in_crate, "well")["items"][0]["rounds"],
        thirty()
    );
    // The copy is the rifleman's: a new id, the prefab's, a magazine of its own with the
    // rounds of the original, right after the rifle.
    let copy_get = run(&mut s, "entity.get", json!({"id": copy}));
    assert_eq!(copy_get["prefab"], json!("rifle_a"));
    assert_eq!(copy_get["inside"]["container"], json!(rifleman));
    assert_eq!(copy_get["inside"]["slot"], json!("primary"));
    assert_eq!(copy_get["moving"], json!(false));
    let copy_well = held(&mut s, json!(copy));
    let copy_mag = slot_of(&copy_well, "well")["items"][0]["id"]
        .as_u64()
        .unwrap();
    assert_eq!(copy_mag, next + 1);
    assert_ne!(copy_mag, crate_mag);
    assert_eq!(slot_of(&copy_well, "well")["items"][0]["rounds"], thirty());
    let original_get = run(&mut s, "entity.get", json!({"id": crate_rifle}));
    let launcher = |e: &Value| {
        e["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "launcher")
            .cloned()
            .unwrap()
    };
    assert_eq!(launcher(&original_get), launcher(&copy_get));
    assert_eq!(original_get["name"], copy_get["name"]);
    assert_eq!(
        original_get["components"].as_array().unwrap().len(),
        copy_get["components"].as_array().unwrap().len()
    );
    // The taker holds it: in the held slot, with a full magazine, and it fires.
    let c = rifleman_state(&mut s);
    assert_eq!(c["held"], json!("primary"));
    assert_eq!(c["magazine"]["left"], json!(30));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut fired = 0;
    for _ in 0..120 {
        fired += shots_in(&step(&mut s, 1));
        if fired > 0 {
            break;
        }
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    assert_eq!(fired, 1, "one shot of the copy");
    assert_eq!(rifleman_state(&mut s)["magazine"]["left"], json!(29));
    assert_eq!(
        slot_of(&held(&mut s, json!(copy)), "well")["items"][0]["rounds"],
        rounds_left(1)
    );
    let crate_now = held(&mut s, json!("Arsenal"));
    let rifle_in_crate = &slot_of(&crate_now, "rack")["items"][0];
    assert_eq!(
        slot_of(rifle_in_crate, "well")["items"][0]["rounds"],
        thirty(),
        "the crate's rifle lost nothing"
    );
    // Taken again: another copy, distinct from the first, into the carry slot; the crate as
    // it was.
    let before = item_ids(&crate_now);
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": crate_rifle,
               "to": {"container": "Rifleman", "slot": "carry"}}),
    );
    assert_eq!(r["copied"], json!(true));
    step(&mut s, 1);
    let carried = slot_of(&held(&mut s, json!("Rifleman")), "carry")["items"][0]["id"]
        .as_u64()
        .unwrap();
    assert_ne!(carried, copy);
    assert_ne!(carried, crate_rifle);
    assert_eq!(item_ids(&held(&mut s, json!("Arsenal"))), before);
    // The rifle, two spare magazines and the box: what it holds in its own slots.
    assert_eq!(before.len(), 4, "{before:?}");
}

#[test]
fn the_game_master_a_drop_and_a_throw_out_of_the_arsenal_land_copies() {
    let mut s = rifleman_at_the_arsenal();
    let locker = id_of(&s, "Locker");
    run(&mut s, "sim.start", json!({}));
    // The game master's move: a copy at once in the locker, the crate as it was.
    let box_id = item_of(&mut s, "Arsenal", "box_a");
    let before = item_ids(&held(&mut s, json!("Arsenal")));
    let next = s.current_world().next_entity_id().0;
    let r = run(
        &mut s,
        "inventory.move",
        json!({"item": box_id, "to": {"container": "Locker", "slot": "in"}}),
    );
    assert_eq!(r["copied"], json!(true), "{r}");
    let copy = r["item"].as_u64().unwrap();
    assert_eq!(copy, next, "the next id");
    assert_ne!(copy, box_id);
    assert_eq!(r["to"]["container"], json!(locker));
    // The locker's own slot holds the rifleman's rifle first: the copy is the one with the
    // copy's id.
    let in_locker = held(&mut s, json!("Locker"));
    let box_copy = slot_of(&in_locker, "in")["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == json!(copy))
        .unwrap_or_else(|| panic!("{in_locker}"));
    assert_eq!(box_copy["prefab"], json!("box_a"));
    // The box's magazine is a copy too, right after the box.
    let box_mag = slot_of(box_copy, "in")["items"][0]["id"].as_u64().unwrap();
    assert_eq!(box_mag, next + 1);
    assert_eq!(slot_of(box_copy, "in")["items"][0]["rounds"], thirty());
    let (crate_ids, copy_ids) = (
        item_ids(&held(&mut s, json!("Arsenal"))),
        item_ids(&in_locker),
    );
    assert_eq!(crate_ids, before, "the crate lost nothing");
    assert!(copy_ids.iter().all(|id| !crate_ids.contains(id)));
    // A drop by the character: the copy falls, the magazine stays in the crate.
    let mag = spare_mag(&mut s);
    let r = run(
        &mut s,
        "inventory.drop",
        json!({"who": "Rifleman", "item": mag, "at": [1.0, 0]}),
    );
    assert_eq!(r["copied"], json!(true), "{r}");
    assert_eq!(r["item"], json!(mag));
    let events = step(&mut s, 1);
    let dropped = events_of(&events, "item_dropped");
    assert_eq!(dropped.len(), 1, "{events:?}");
    let dropped_copy = dropped[0]["item"].as_u64().unwrap();
    assert_ne!(dropped_copy, mag);
    assert!(
        item_ids(&held(&mut s, json!("Arsenal"))).contains(&mag),
        "the crate keeps it"
    );
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": dropped_copy}))["inside"],
        Value::Null
    );
    // A throw: the same.
    let r = run(
        &mut s,
        "inventory.throw",
        json!({"who": "Rifleman", "item": mag, "speed_mps": 4, "toward": [4, 0.5, 0]}),
    );
    assert_eq!(r["copied"], json!(true), "{r}");
    let events = step(&mut s, 1);
    let thrown = events_of(&events, "item_thrown");
    assert_eq!(thrown.len(), 1, "{events:?}");
    assert_ne!(thrown[0]["item"].as_u64().unwrap(), mag);
    assert_ne!(thrown[0]["item"].as_u64().unwrap(), dropped_copy);
    assert!(item_ids(&held(&mut s, json!("Arsenal"))).contains(&mag));
    // The game master's drop: a copy on the ground.
    let r = run(
        &mut s,
        "inventory.drop",
        json!({"item": mag, "at": [0.5, 0]}),
    );
    assert_eq!(r["copied"], json!(true), "{r}");
    let ground = r["item"].as_u64().unwrap();
    assert_ne!(ground, mag);
    assert_ne!(ground, dropped_copy);
    assert!(item_ids(&held(&mut s, json!("Arsenal"))).contains(&mag));
}

#[test]
fn a_limited_container_still_moves_the_item_and_a_copy_is_an_item_like_any_other() {
    let mut s = rifleman_at_the_arsenal();
    run(&mut s, "sim.start", json!({}));
    let vest = item_of(&mut s, "Rifleman", "vest_a");
    // A magazine in the limited locker goes to a pouch of the vest and leaves the locker.
    let mag = put(&mut s, "mag_a_30", json!("Locker"), "in");
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": mag,
               "to": {"container": vest, "slot": "mag_1"}}),
    );
    assert!(r.get("copied").is_none(), "{r}");
    assert_eq!(r["item"], json!(mag));
    let lands = ticks_of(r["done_at_s"].as_f64().unwrap());
    assert_eq!(lands, 30, "0.5 s for the pouch: {r}");
    // A move under way is in neither slot for queries: the locker lists it under `moving`.
    let locker_now = held(&mut s, json!("Locker"));
    assert_eq!(locker_now["moving"][0]["id"], json!(mag), "{locker_now}");
    assert!(!item_ids(&locker_now).contains(&mag));
    assert!(events_of(&step(&mut s, lands - 1), "item_moved").is_empty());
    let events = step(&mut s, 1);
    let moved = events_of(&events, "item_moved");
    assert_eq!(moved.len(), 1, "{events:?}");
    assert_eq!(moved[0]["item"], json!(mag));
    assert!(item_ids(&held(&mut s, json!(vest))).contains(&mag));
    assert!(!item_ids(&held(&mut s, json!("Locker"))).contains(&mag));
    // The game master's move out of a limited container moves the item too.
    let r = run(
        &mut s,
        "inventory.move",
        json!({"item": mag, "to": {"container": "Locker", "slot": "in"}}),
    );
    assert!(r.get("copied").is_none(), "{r}");
    assert_eq!(r["item"], json!(mag));
    // A copy is an item like any other: once out of the endless crate, in the locker, taking
    // it moves it.
    let spare = spare_mag(&mut s);
    let copy = run(
        &mut s,
        "inventory.move",
        json!({"item": spare, "to": {"container": "Locker", "slot": "in"}}),
    )["item"]
        .as_u64()
        .unwrap();
    assert_ne!(copy, spare);
    let count = s.current_world().entity_count();
    let r = run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": copy,
               "to": {"container": vest, "slot": "mag_1"}}),
    );
    assert!(r.get("copied").is_none(), "{r}");
    assert_eq!(r["item"], json!(copy));
    step(&mut s, 30);
    assert!(item_ids(&held(&mut s, json!(vest))).contains(&copy));
    assert!(!item_ids(&held(&mut s, json!("Locker"))).contains(&copy));
    assert_eq!(
        s.current_world().entity_count(),
        count,
        "nothing was copied"
    );
    assert!(item_ids(&held(&mut s, json!("Arsenal"))).contains(&spare));
}

#[test]
fn a_journal_with_takes_out_of_the_arsenal_replays_to_the_same_hash() {
    let mut s = rifleman_at_the_arsenal();
    run(&mut s, "sim.start", json!({}));
    let crate_rifle = item_of(&mut s, "Arsenal", "rifle_a");
    let mag = spare_mag(&mut s);
    run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": crate_rifle,
               "to": {"container": "Rifleman", "slot": "primary"}}),
    );
    step(&mut s, 1);
    run(
        &mut s,
        "inventory.move",
        json!({"item": mag, "to": {"container": "Locker", "slot": "in"}}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    step(&mut s, 8);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    run(
        &mut s,
        "inventory.drop",
        json!({"who": "Rifleman", "item": mag, "at": [1.0, 0]}),
    );
    // A second and a half: the copy let go lies still long before that.
    step(&mut s, 90);
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert!(commands.contains(&"inventory.move"), "{commands:?}");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.current_world(), s.current_world());
    let back = gamecraft_engine::journal::Journal::from_json(&journal.to_json().unwrap()).unwrap();
    assert_eq!(back.replay(None).unwrap().divergence, None);
    assert_eq!(
        back.replay(None).unwrap().session.current_world(),
        s.current_world()
    );
}

#[test]
fn a_copy_over_its_cap_and_a_full_target_are_refused_and_copy_nothing() {
    let mut s = rifleman_at_the_arsenal();
    run(&mut s, "sim.start", json!({}));
    // A kit holding one more than a copy may be: refused, naming the kit, by whoever asks.
    let kit = put(&mut s, "kit_big", json!("Arsenal"), "kits");
    for _ in 0..gamecraft_world::STOCK_COPY_MAX_ENTITIES {
        put(&mut s, "mag_a_30", json!(kit), "in");
    }
    let count = s.current_world().entity_count();
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": kit, "to": {"container": "Locker", "slot": "in"}}),
        "too_large",
        &[
            "too_large",
            &format!("item {kit} (kit_big, tags kit)"),
            "256",
        ],
    );
    denied(
        &mut s,
        "inventory.move",
        json!({"item": kit, "to": {"container": "Locker", "slot": "in"}}),
        "too_large",
        &[&format!("item {kit} (kit_big,")],
    );
    denied(
        &mut s,
        "inventory.drop",
        json!({"who": "Rifleman", "item": kit, "at": [1.0, 0]}),
        "too_large",
        &[&format!("item {kit} (kit_big,")],
    );
    assert_eq!(s.current_world().entity_count(), count);
    // One magazine less is the cap exactly: it lands, all 256 of it.
    let last = *item_ids(&held(&mut s, json!(kit))).last().unwrap();
    run(&mut s, "inventory.remove", json!({"item": last}));
    let count = s.current_world().entity_count();
    let r = run(
        &mut s,
        "inventory.move",
        json!({"item": kit, "to": {"container": "Locker", "slot": "in"}}),
    );
    assert_eq!(r["copied"], json!(true));
    assert_ne!(r["item"].as_u64().unwrap(), kit);
    assert_eq!(
        s.current_world().entity_count(),
        count + gamecraft_world::STOCK_COPY_MAX_ENTITIES
    );
    // A full target: refused as for any move, and no copy was made.
    let vest = item_of(&mut s, "Rifleman", "vest_a");
    let mag = spare_mag(&mut s);
    let count = s.current_world().entity_count();
    denied(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": mag,
               "to": {"container": vest, "slot": "mag_2"}}),
        "full_count",
        &["mag_2"],
    );
    assert_eq!(s.current_world().entity_count(), count, "no copy was made");
    assert!(item_ids(&held(&mut s, json!("Arsenal"))).contains(&mag));
}

#[test]
fn a_reload_out_of_an_endless_pouch_copies_the_magazine() {
    let mut s = crate::weapon_kit::rifleman();
    let vest = item_of(&mut s, "Rifleman", "vest_a");
    // The same slots with endless stock. A component set replaces the slots whole, so the
    // three magazines are listed again where they were.
    let ids = item_ids(&held(&mut s, json!(vest)));
    assert_eq!(ids.len(), 3, "{ids:?}");
    run(
        &mut s,
        "entity.set_component",
        json!({"id": vest, "component": {"type": "container", "stock": "endless", "slots": [
            {"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5,
             "items": [ids[0]]},
            {"name": "mag_2", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5,
             "items": [ids[1], ids[2]]}]}}),
    );
    run(&mut s, "sim.start", json!({}));
    let rifle = item_of(&mut s, "Rifleman", "rifle_a");
    let old = slot_of(&held(&mut s, json!(rifle)), "well")["items"][0]["id"]
        .as_u64()
        .unwrap();
    let before = item_ids(&held(&mut s, json!(vest)));
    assert_eq!(
        before.len(),
        3,
        "two magazines in mag_2, one in mag_1: {before:?}"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut spent = 0;
    for _ in 0..20 {
        spent += shots_in(&step(&mut s, 1));
    }
    assert!(spent > 0, "the well's magazine was fired");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false, "reload": true}),
    );
    let mut reloaded = Vec::new();
    for _ in 0..200 {
        reloaded = events_of(&step(&mut s, 1), "reloaded");
        if !reloaded.is_empty() {
            break;
        }
    }
    assert_eq!(reloaded.len(), 1, "a reload ends in a reloaded event");
    let in_well = reloaded[0]["magazine"].as_u64().unwrap();
    assert!(
        !before.contains(&in_well),
        "a copy went to the well, not one of the pouch's: {reloaded:?}"
    );
    // The pouch keeps its three magazines, and took the old one in where there was room.
    let after = held(&mut s, json!(vest));
    let after_ids = item_ids(&after);
    assert!(
        before.iter().all(|id| after_ids.contains(id)),
        "{before:?} {after:?}"
    );
    assert_eq!(after_ids.len(), before.len() + 1);
    assert!(
        after_ids.contains(&old),
        "the old magazine went back to a pouch"
    );
    // Its fullest magazine is as it was.
    let fullest = slot_of(&after, "mag_2")["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["rounds"] == thirty())
        .unwrap_or_else(|| panic!("{after}"));
    assert!(before.contains(&fullest["id"].as_u64().unwrap()));
    // The well holds the copy, full; the state says thirty.
    let well = held(&mut s, json!(rifle));
    assert_eq!(slot_of(&well, "well")["items"][0]["id"], json!(in_well));
    assert_eq!(slot_of(&well, "well")["items"][0]["rounds"], thirty());
    assert_eq!(rifleman_state(&mut s)["magazine"]["left"], json!(30));
    // The old one kept what was left of it.
    let old_mag = after["slots"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|slot| slot["items"].as_array().unwrap())
        .find(|m| m["id"].as_u64() == Some(old))
        .cloned()
        .unwrap_or_else(|| panic!("{after}"));
    assert_eq!(old_mag["rounds"], rounds_left(spent));
}
