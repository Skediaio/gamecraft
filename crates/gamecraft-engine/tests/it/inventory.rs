//! Items and containers (`docs/design/inventory.md`): the commands, the refusals by name, the
//! mass of a rifleman's fighting load, the placement that survives the file format, and an
//! item in a slot that no ray meets. The ids are neutral (`rifle_a`, `mag_a_30`, `vest_a`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, snapshot, with_inventory};
use gamecraft_engine::{CommandError, Session};
use gamecraft_world::{Ammo, EntityId, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn ammo(id: &str, cartridge_kg: Option<f64>) -> Ammo {
    let mut card = json!({
        "id": id, "name": id, "calibre": "standard", "muzzle_velocity_mps": 800.0,
        "mass_kg": 0.01, "ballistic_coefficient": 200.0
    });
    if let Some(kg) = cartridge_kg {
        card["cartridge_mass_kg"] = json!(kg);
    }
    serde_json::from_value(card).unwrap()
}

/// The prefabs of a rifleman's kit, with neutral ids and the masses of the contract's worked
/// example (8.1), and the ammunition: 12.4 g a cartridge for the `a` rounds, 16.3 g for the
/// `b` ones.
const KIT: [(&str, f64, f64, &[&str]); 6] = [
    ("helmet_a", 1.45, 2.0, &["worn", "worn.helmet"]),
    ("pads_a", 0.50, 1.0, &["worn", "worn.pads"]),
    ("grenade_a", 0.40, 0.4, &["grenade"]),
    ("ifak_a", 1.08, 1.0, &["medical"]),
    ("canteen_a", 1.10, 1.0, &["canteen"]),
    ("tape_a", 0.0, 0.1, &["clothing"]),
];

fn kit_session() -> Session {
    let mut w = World::new("Kit", 3);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.set_ammo_catalog(vec![
        ammo("ball_a", Some(0.0124)),
        ammo("tracer_a", Some(0.0124)),
        ammo("ball_b", Some(0.0163)),
        ammo("ball_c", None),
    ]);
    let mut s = Session::new(w);
    s.run(
        "entity.add",
        &json!({"name": "Bin", "at": [20, 20], "components": [
            {"type": "container", "lootable": "always", "slots": [{"name": "in"}]}]}),
    )
    .unwrap();
    for (id, mass, volume, tags) in KIT {
        s.run(
            "prefab.add",
            &json!({"id": id, "name": id, "components": [
                {"type": "item", "mass_kg": mass, "volume_l": volume, "tags": tags}]}),
        )
        .unwrap();
    }
    let prefabs = [
        json!({"id": "mag_a_30", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.117, "volume_l": 0.25,
             "tags": ["magazine", "mag.a", "cal.a"]},
            {"type": "magazine", "capacity": 30,
             "rounds": [{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}]}]}),
        json!({"id": "mag_b_30", "name": "Magazine B", "components": [
            {"type": "item", "mass_kg": 0.33, "volume_l": 0.3,
             "tags": ["magazine", "mag.b", "cal.b"]},
            {"type": "magazine", "capacity": 30,
             "rounds": [{"ammo": "ball_b", "n": 27}, {"ammo": "tracer_a", "n": 3}]}]}),
        json!({"id": "belt_a", "name": "Belt A", "components": [
            {"type": "item", "mass_kg": 0.2, "volume_l": 1.0, "tags": ["belt"]},
            {"type": "magazine", "capacity": 10, "feed": "belt",
             "pattern": [{"ammo": "ball_a", "n": 4}, {"ammo": "tracer_a", "n": 1}]}]}),
        json!({"id": "rifle_a", "name": "Rifle A", "components": [
            {"type": "item", "mass_kg": 3.71, "volume_l": 4.5,
             "tags": ["weapon", "weapon.long"], "hold": {"draw_s": 1.2, "holster_s": 1.0}},
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.a"]}, "max_count": 1, "hidden": true}]}]}),
        json!({"id": "vest_a", "name": "Vest A", "components": [
            {"type": "item", "mass_kg": 7.4, "volume_l": 10.0, "tags": ["worn", "worn.armour"]},
            {"type": "container", "slots": [
                {"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.8},
                {"name": "mag_2", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.8},
                {"name": "mag_3", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.8},
                {"name": "grenade_l", "accepts": {"any": ["grenade"]}, "max_count": 1},
                {"name": "grenade_r", "accepts": {"any": ["grenade"]}, "max_count": 1},
                {"name": "ifak", "accepts": {"any": ["medical"]}, "max_count": 3,
                 "max_volume_l": 1.2},
                {"name": "canteen_l", "accepts": {"any": ["canteen"]}, "max_count": 1},
                {"name": "canteen_r", "accepts": {"any": ["canteen"]}, "max_count": 1}]}]}),
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 30.0, "tags": ["worn", "worn.back"]},
            {"type": "container", "slots": [
                {"name": "main", "accepts": {"none": ["weapon.long", "worn"]},
                 "max_volume_l": 25, "max_mass_kg": 20, "access_s": 4}]}]}),
        json!({"id": "bag_a", "name": "Bag A", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 1.0, "tags": ["bag"]},
            {"type": "container", "slots": [{"name": "in"}]}]}),
    ];
    for p in prefabs {
        s.run("prefab.add", &p).unwrap();
    }
    s.run(
        "entity.add",
        &json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "container", "lootable": "down", "slots": [
                {"name": "helmet", "worn": true, "accepts": {"any": ["worn.helmet"]},
                 "max_count": 1},
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]},
                 "max_count": 1},
                {"name": "pads", "worn": true, "accepts": {"any": ["worn.pads"]},
                 "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1},
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]},
                 "max_count": 1}]}]}),
    )
    .unwrap();
    s
}

/// Spawns `prefab` into slot `slot` of `container` (an id or a name); the new id.
fn put(s: &mut Session, prefab: &str, container: Value, slot: &str) -> u64 {
    let r = s
        .run(
            "inventory.spawn",
            &json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
        )
        .unwrap_or_else(|e| panic!("spawn {prefab} into {slot}: {e}"));
    r["id"].as_u64().unwrap()
}

/// The fighting load of contract 8.1, without the clothing: helmet, armour with the pouches
/// filled, pads, the rifle with a magazine in its well. Returns the ids: (vest, rifle).
fn rifleman(s: &mut Session) -> (u64, u64) {
    put(s, "helmet_a", json!("Rifleman"), "helmet");
    let vest = put(s, "vest_a", json!("Rifleman"), "armour");
    put(s, "pads_a", json!("Rifleman"), "pads");
    let rifle = put(s, "rifle_a", json!("Rifleman"), "primary");
    put(s, "mag_a_30", json!(rifle), "well");
    for slot in ["mag_1", "mag_1", "mag_2", "mag_2", "mag_3", "mag_3"] {
        put(s, "mag_a_30", json!(vest), slot);
    }
    for slot in ["grenade_l", "grenade_r"] {
        put(s, "grenade_a", json!(vest), slot);
    }
    put(s, "ifak_a", json!(vest), "ifak");
    for slot in ["canteen_l", "canteen_r"] {
        put(s, "canteen_a", json!(vest), slot);
    }
    (vest, rifle)
}

/// A refused command: the error is a refusal whose first word is `reason`, naming `needles`,
/// and nothing changed.
fn denied(s: &mut Session, command: &str, params: Value, reason: &str, needles: &[&str]) {
    let before = snapshot(s);
    let e = s.run(command, &params).expect_err("should be refused");
    assert!(matches!(e, CommandError::Refused(_)), "{e:?}");
    let message = e.to_string();
    assert!(
        message.starts_with(&format!("{reason}: item ")),
        "`{message}` does not start with `{reason}: item `"
    );
    for n in needles {
        assert!(message.contains(n), "`{message}` does not contain `{n}`");
    }
    assert_eq!(snapshot(s), before, "{command} changed the session");
}

fn total(s: &Session, entity: u64) -> f64 {
    let mut s = s.clone();
    s.run("inventory.get", &json!({"entity": entity})).unwrap()["mass_kg"]
        .as_f64()
        .unwrap()
}

#[test]
fn the_fighting_load_weighs_what_the_contract_says() {
    let mut s = kit_session();
    rifleman(&mut s);
    let r = s
        .run("inventory.get", &json!({"entity": "Rifleman"}))
        .unwrap();
    let mass = r["mass_kg"].as_f64().unwrap();
    // 20.57 kg in the worked example, with its magazines rounded to 0.49 kg.
    assert!((mass - 20.57).abs() < 0.01, "{mass}");
    assert_eq!(r["warnings"], json!([]));
    assert_eq!(r["lootable"], json!("down"));
    // The vest's slots, with what they hold.
    let armour = r["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["name"] == "armour")
        .unwrap();
    assert_eq!(armour["items"].as_array().unwrap().len(), 1);
    let vest = &armour["items"][0];
    assert_eq!(vest["prefab"], json!("vest_a"));
    let mag_1 = vest["slots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|slot| slot["name"] == "mag_1")
        .unwrap();
    assert_eq!(mag_1["used"]["count"], json!(2));
    assert_eq!(mag_1["items"][0]["round_top"], json!("ball_a"));
    assert_eq!(
        mag_1["items"][0]["rounds"],
        json!([{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}])
    );
    // A shallower look lists no slots of the vest.
    let shallow = s
        .run("inventory.get", &json!({"entity": "Rifleman", "depth": 1}))
        .unwrap();
    assert!(shallow["slots"][1]["items"][0].get("slots").is_none());
}

#[test]
fn the_sum_is_the_same_whatever_the_order_it_was_built_in() {
    let (mut a, mut b) = (kit_session(), kit_session());
    rifleman(&mut a);
    // The same load, the pouches filled in the other order.
    put(&mut b, "helmet_a", json!("Rifleman"), "helmet");
    let vest = put(&mut b, "vest_a", json!("Rifleman"), "armour");
    put(&mut b, "pads_a", json!("Rifleman"), "pads");
    for slot in ["canteen_r", "canteen_l"] {
        put(&mut b, "canteen_a", json!(vest), slot);
    }
    put(&mut b, "ifak_a", json!(vest), "ifak");
    for slot in ["grenade_r", "grenade_l"] {
        put(&mut b, "grenade_a", json!(vest), slot);
    }
    for slot in ["mag_3", "mag_3", "mag_2", "mag_2", "mag_1", "mag_1"] {
        put(&mut b, "mag_a_30", json!(vest), slot);
    }
    let rifle = put(&mut b, "rifle_a", json!("Rifleman"), "primary");
    put(&mut b, "mag_a_30", json!(rifle), "well");
    let (ma, mb) = (total(&a, 4), total(&b, 4));
    // Sums in slot order then index: slots are in the order of the container, so what was
    // put first does not matter beyond the order inside one slot.
    assert!((ma - mb).abs() < 1e-9, "{ma} {mb}");
}

#[test]
fn an_unweighed_round_warns_once_and_counts_nothing() {
    let mut s = kit_session();
    s.run(
        "prefab.add",
        &json!({"id": "mag_c", "components": [
            {"type": "item", "mass_kg": 0.1},
            {"type": "magazine", "capacity": 20,
             "rounds": [{"ammo": "ball_c", "n": 10}, {"ammo": "tracer_a", "n": 5},
                        {"ammo": "ball_c", "n": 5}]}]}),
    )
    .unwrap();
    put(&mut s, "mag_c", json!("Bin"), "in");
    let r = s.run("inventory.get", &json!({"entity": "Bin"})).unwrap();
    // The 5 tracer rounds weigh 5 x 12.4 g; the 15 rounds of a card without a mass nothing.
    let mass = r["mass_kg"].as_f64().unwrap();
    assert!((mass - (0.1 + 5.0 * 0.0124)).abs() < 1e-12, "{mass}");
    // One warning for the card, though two runs name it.
    let warnings = r["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].as_str().unwrap().contains("\"ball_c\""),
        "{warnings:?}"
    );
    assert!(
        warnings[0].as_str().unwrap().contains("cartridge_mass_kg"),
        "{warnings:?}"
    );
    // A round the catalog does not have is refused at spawn, naming the catalog.
    s.run(
        "prefab.add",
        &json!({"id": "mag_z", "components": [
            {"type": "item"}, {"type": "magazine", "rounds": [{"ammo": "ball_z", "n": 1}]}]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_z", "at": [1, 1]}),
        &["\"ball_z\"", "ammunition catalog", "ball_a"],
    );
}

#[test]
fn the_refusals_name_their_reason_the_item_the_slot_and_the_rule() {
    let mut s = kit_session();
    let (vest, rifle) = rifleman(&mut s);
    // An item of another kind (the rifle's slot takes anything long, so a magazine of the
    // other kind goes into the Bin first) in a magazine pouch.
    let other = put(&mut s, "mag_b_30", json!("Bin"), "in");
    denied(
        &mut s,
        "inventory.move",
        json!({"item": other, "to": {"container": vest, "slot": "mag_1"}}),
        "not_accepted",
        &[
            &format!("item {other} (mag_b_30, tags magazine, mag.b, cal.b)"),
            &format!("does not match slot mag_1 of {vest} (vest_a)"),
            "all [mag.a]",
        ],
    );
    denied(
        &mut s,
        "inventory.move",
        json!({"item": other, "to": {"container": rifle, "slot": "well"}}),
        "not_accepted",
        &["slot well", "(rifle_a)"],
    );
    // A third magazine in a pouch of two.
    let third = put(&mut s, "mag_a_30", json!("Bin"), "in");
    denied(
        &mut s,
        "inventory.move",
        json!({"item": third, "to": {"container": vest, "slot": "mag_1"}}),
        "full_count",
        &["slot mag_1", "it holds 2 of at most 2"],
    );
}

#[test]
fn a_container_never_goes_inside_itself_and_nests_four_deep() {
    let mut s = kit_session();
    rifleman(&mut s);
    let pack = put(&mut s, "pack_a", json!("Rifleman"), "back");
    denied(
        &mut s,
        "inventory.move",
        json!({"item": pack, "to": {"container": pack, "slot": "main"}}),
        "cycle",
        &["slot main", "lies inside it"],
    );
    // A bag in a bag in a bag: the character, the bag, the bag, the bag are four containers.
    s.run(
        "entity.add",
        &json!({"name": "Crate", "at": [3, 3], "components": [
        {"type": "container", "slots": [{"name": "in"}]}]}),
    )
    .unwrap();
    let one = put(&mut s, "bag_a", json!("Crate"), "in");
    let two = put(&mut s, "bag_a", json!(one), "in");
    let three = put(&mut s, "bag_a", json!(two), "in");
    // Anything that is no container goes in the fourth.
    put(&mut s, "canteen_a", json!(three), "in");
    let four = s
        .run("inventory.spawn", &json!({"prefab": "bag_a", "at": [5, 5]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    denied(
        &mut s,
        "inventory.move",
        json!({"item": four, "to": {"container": three, "slot": "in"}}),
        "too_deep",
        &["5 containers deep", "at most 4"],
    );
    // And a bag with a bag in it is deeper than its own slot says.
    put(&mut s, "bag_a", json!(four), "in");
    denied(
        &mut s,
        "inventory.move",
        json!({"item": four, "to": {"container": two, "slot": "in"}}),
        "too_deep",
        &["at most 4"],
    );
}

#[test]
fn the_volume_and_the_mass_of_a_slot_are_limits() {
    let mut s = kit_session();
    let pack = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "pack_a", "at": [3, 3]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // 25 litres: ten canteens of 1 l fit, with room for one 0.4 l grenade too.
    for _ in 0..10 {
        put(&mut s, "canteen_a", json!(pack), "main");
    }
    s.run(
        "prefab.add",
        &json!({"id": "log_a", "components": [
            {"type": "item", "mass_kg": 19.0, "volume_l": 1.0, "tags": ["log"]}]}),
    )
    .unwrap();
    s.run(
        "prefab.add",
        &json!({"id": "slab_a", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 20.0, "tags": ["slab"]}]}),
    )
    .unwrap();
    let slab = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "slab_a", "at": [6, 6]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    denied(
        &mut s,
        "inventory.move",
        json!({"item": slab, "to": {"container": pack, "slot": "main"}}),
        "full_volume",
        &["slot main", "it holds 10 l of at most 25 l", "needs 20 l"],
    );
    let log = s
        .run("inventory.spawn", &json!({"prefab": "log_a", "at": [7, 6]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    denied(
        &mut s,
        "inventory.move",
        json!({"item": log, "to": {"container": pack, "slot": "main"}}),
        "full_mass",
        &["slot main", "of at most 20 kg", "weighs 19 kg"],
    );
}

#[test]
fn a_move_is_one_place_at_a_time_and_a_stack_splits() {
    let mut s = kit_session();
    s.run(
        "prefab.add",
        &json!({"id": "bandage_a", "components": [
            {"type": "item", "mass_kg": 0.05, "volume_l": 0.1, "tags": ["medical"],
             "stack_max": 20}]}),
    )
    .unwrap();
    let (vest, _) = rifleman(&mut s);
    let r = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "bandage_a", "count": 6,
                    "into": {"container": vest, "slot": "ifak"}}),
        )
        .unwrap_err();
    // The slot holds three units at most: six do not fit.
    assert!(r.to_string().starts_with("full_count: item"), "{r}");
    put_count(&mut s, "bandage_a", 2, json!(vest), "ifak");
    let ifak_box = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "bandage_a", "count": 5, "at": [2, 2]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    // Another place for the same item: the first slot lets go of it.
    let moved = s
        .run(
            "inventory.move",
            &json!({"item": "Rifleman", "to": {"container": vest, "slot": "ifak"}}),
        )
        .unwrap_err();
    assert!(moved.to_string().contains("no `item` component"), "{moved}");
    let r = s
        .run(
            "inventory.move",
            &json!({"item": ifak_box, "count": 2, "to": {"container": "Rifleman", "slot": "back"}}),
        )
        .unwrap_err();
    // `back` accepts bags with `worn.back` only.
    assert!(r.to_string().starts_with("not_accepted"), "{r}");
    let pack = put(&mut s, "pack_a", json!("Rifleman"), "back");
    let r = s
        .run(
            "inventory.move",
            &json!({"item": ifak_box, "count": 2, "to": {"container": pack, "slot": "main"}}),
        )
        .unwrap();
    let split = r["item"].as_u64().unwrap();
    assert_ne!(split, ifak_box, "a split makes a new item");
    assert_eq!(r["from"], Value::Null);
    assert_eq!(r["to"]["container"], json!(pack));
    let rest = s.run("entity.get", &json!({"id": ifak_box})).unwrap();
    assert_eq!(rest["components"][0]["count"], json!(3));
    assert_eq!(rest["inside"], Value::Null);
    let part = s.run("entity.get", &json!({"id": split})).unwrap();
    assert_eq!(part["components"][0]["count"], json!(2));
    assert_eq!(part["inside"]["slot"], json!("main"));
    // Moving it on takes it out of `main`: it is in one place.
    let r = s
        .run(
            "inventory.move",
            &json!({"item": split, "to": {"container": "Bin", "slot": "in"}}),
        )
        .unwrap();
    assert_eq!(r["from"]["slot"], json!("main"));
    let pack_now = s.run("inventory.get", &json!({"entity": pack})).unwrap();
    assert_eq!(pack_now["slots"][0]["items"], json!([]));
}

/// [`put`] for a stack of `count`.
fn put_count(s: &mut Session, prefab: &str, count: u64, container: Value, slot: &str) -> u64 {
    s.run(
        "inventory.spawn",
        &json!({"prefab": prefab, "count": count, "into": {"container": container, "slot": slot}}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_belt_is_filled_from_its_pattern_at_spawn() {
    let mut s = kit_session();
    let id = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "belt_a", "at": [2, 2]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    let magazine = e["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "magazine")
        .unwrap();
    assert_eq!(magazine["feed"], json!("belt"));
    // Four ball and one tracer, repeated to the capacity of ten.
    assert_eq!(
        magazine["rounds"],
        json!([
            {"ammo": "ball_a", "n": 4}, {"ammo": "tracer_a", "n": 1},
            {"ammo": "ball_a", "n": 4}, {"ammo": "tracer_a", "n": 1}
        ])
    );
    // The instance keeps them as an override of its prefab.
    assert_eq!(e["overrides"].as_array().unwrap().len(), 1);
}

#[test]
fn a_rounds_list_survives_the_file_format() {
    let mut s = kit_session();
    let (vest, rifle) = rifleman(&mut s);
    let mag =
        s.run("inventory.get", &json!({"entity": rifle})).unwrap()["slots"][0]["items"][0]["id"]
            .as_u64()
            .unwrap();
    let text = s.document().to_json().unwrap();
    let reopened = World::from_json(&text).unwrap();
    assert_eq!(reopened.to_json().unwrap(), text);
    assert_eq!(reopened.entity_count(), s.document().entity_count());
    // Where the items are is read back: from the slots that list them.
    let inside = reopened.inside(EntityId(mag)).unwrap();
    assert_eq!(inside.container, EntityId(rifle));
    assert!(reopened.is_stowed(EntityId(mag)));
    let mut again = Session::new(reopened);
    again.set_ammo_catalog(vec![
        ammo("ball_a", Some(0.0124)),
        ammo("tracer_a", Some(0.0124)),
        ammo("ball_b", Some(0.0163)),
    ]);
    let r = again
        .run("inventory.get", &json!({"entity": vest}))
        .unwrap();
    assert_eq!(
        r["slots"][0]["items"][0]["rounds"],
        json!([{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}])
    );
    // The instances are two short lines each in the file: the prefab, and the placement.
    // The instances are short: the rounds are the prefab's, not written again for each of
    // the seven magazines.
    assert!(
        text.matches("\"ball_a\"").count() < 7,
        "{}",
        text.matches("\"ball_a\"").count()
    );
}

#[test]
fn the_world_refuses_a_document_that_lists_a_missing_item() {
    let mut s = kit_session();
    rifleman(&mut s);
    let text = s.document().to_json().unwrap();
    let broken = text.replacen("\"items\": [", "\"items\": [99999,", 1);
    assert_ne!(broken, text);
    let e = World::from_json(&broken).unwrap_err().to_string();
    assert!(
        e.contains("99999") && e.contains("no entity has that id"),
        "{e}"
    );
}

#[test]
fn removing_a_container_takes_what_it_holds_and_an_item_leaves_its_slot() {
    let mut s = kit_session();
    let (vest, rifle) = rifleman(&mut s);
    let before = s.document().entity_count();
    // The vest holds eleven items: six magazines, two grenades, an ifak, two canteens.
    s.run("inventory.remove", &json!({"item": vest})).unwrap();
    assert_eq!(s.document().entity_count(), before - 12);
    assert!(s.document().entity(EntityId(vest)).is_none());
    let r = s
        .run("inventory.get", &json!({"entity": "Rifleman"}))
        .unwrap();
    let armour = &r["slots"][1];
    assert_eq!(armour["items"], json!([]));
    // An item leaves the slot it was in when entity.remove takes it.
    s.run("entity.remove", &json!({"id": rifle})).unwrap();
    let r = s
        .run("inventory.get", &json!({"entity": "Rifleman"}))
        .unwrap();
    assert_eq!(r["slots"][3]["items"], json!([]));
    s.undo().unwrap();
    s.undo().unwrap();
    assert!(s.document().entity(EntityId(vest)).is_some());
    s.document().validate().unwrap();
    // inventory.remove removes items only.
    refuse(
        &mut s,
        "inventory.remove",
        json!({"item": "Rifleman"}),
        &["no `item` component"],
    );
}

#[test]
fn entity_get_and_find_know_where_an_item_is() {
    let mut s = with_inventory(false);
    let locker = s.run("entity.find", &json!({"name": "Locker"})).unwrap()["entities"][0]["id"]
        .as_u64()
        .unwrap();
    let spare = s.run("entity.find", &json!({"name": "Spare"})).unwrap()["entities"][0]["id"]
        .as_u64()
        .unwrap();
    let item = s.run("entity.get", &json!({"id": spare})).unwrap();
    assert_eq!(
        item["inside"],
        json!({"container": locker, "slot": "shelf", "index": 0})
    );
    let holder = s.run("entity.get", &json!({"id": locker})).unwrap();
    assert_eq!(holder["inside"], Value::Null);
    assert_eq!(
        holder["inventory"]["slots"][0]["items"][0]["id"],
        json!(spare)
    );
    // The items of a container.
    let r = s.run("entity.find", &json!({"in": locker})).unwrap();
    assert_eq!(r["total"], json!(1));
    assert_eq!(r["entities"][0]["id"], json!(spare));
    // No spatial query finds an item in a slot, whatever its own position says.
    let near = s
        .run(
            "entity.find",
            &json!({"component": "item", "near": [0, 0], "radius_m": 100000}),
        )
        .unwrap();
    // Only the loose magazine on the ground, never the one in the locker.
    assert_eq!(near["total"], json!(1));
    assert_eq!(near["entities"][0]["name"], json!("Loose Magazine"));
    s.run(
        "inventory.spawn",
        &json!({"prefab": "mag_a_30", "at": [4, 4]}),
    )
    .unwrap();
    let near = s
        .run(
            "entity.find",
            &json!({"component": "item", "near": [4, 4], "radius_m": 5}),
        )
        .unwrap();
    assert_eq!(near["total"], json!(1));
    refuse(
        &mut s,
        "entity.find",
        json!({"in": locker, "near": [0, 0]}),
        &["`in`", "`near`"],
    );
    refuse(
        &mut s,
        "entity.find",
        json!({"in": "Spare Magazine"}),
        &["no `container`"],
    );
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = with_inventory(false);
    refuse(
        &mut s,
        "inventory.get",
        json!({"entity": "Spare Magazine"}),
        &["no `container`"],
    );
    refuse(
        &mut s,
        "inventory.get",
        json!({"entity": "Locker", "depth": 9}),
        &["`depth`", "1 to 4"],
    );
    refuse(
        &mut s,
        "inventory.get",
        json!({"entity": "Nobody"}),
        &["Nobody"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30"}),
        &["`into`", "`at`"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30", "at": [1, 1], "into": {"container": "Locker", "slot": "box"}}),
        &["not both"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "nope", "at": [1, 1]}),
        &["\"nope\"", "mag_a_30"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "marker", "at": [1, 1]}),
        &["no `item` component"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30", "at": [1, 1], "count": 2}),
        &["`count`", "stack_max"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30", "into": {"container": "Locker", "slot": "bax"}}),
        &["no slot named \"bax\"", "nearest is \"box\""],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30", "into": {"container": "Locker", "shelf": 1}}),
        &["`into`", "\"shelf\""],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "mag_a_30", "into": {"slot": "box"}}),
        &["`into`", "container"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}, "who": "Nobody"}),
        &["Nobody"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}, "count": 5}),
        &["`count`", "stack of 1"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Crate", "to": {"container": "Locker", "slot": "box"}}),
        &["no `item` component"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Spare Magazine", "to": {"container": "Crate", "slot": "x"}}),
        &["no `container` component"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Spare Magazine", "to": "box"}),
        &["`to`", "object"],
    );
    refuse(
        &mut s,
        "inventory.remove",
        json!({"item": "Crate"}),
        &["no `item` component"],
    );
}

#[test]
fn bad_components_are_refused_naming_the_field() {
    let mut s = common::example();
    for (component, needle) in [
        (json!({"type": "item", "mass_kg": -1}), "item.mass_kg"),
        (json!({"type": "item", "volume_l": 1e9}), "item.volume_l"),
        (json!({"type": "item", "tags": ["Bad Tag"]}), "item.tags[0]"),
        (json!({"type": "item", "tags": ["a", "a"]}), "item.tags[1]"),
        (json!({"type": "item", "stack_max": 0}), "item.stack_max"),
        (
            json!({"type": "item", "stack_max": 2, "count": 3}),
            "item.count",
        ),
        (json!({"type": "item", "icon": "../x.png"}), "item.icon"),
        (
            json!({"type": "item", "hold": {"draw_s": 99}}),
            "item.hold.draw_s",
        ),
        (
            json!({"type": "magazine", "capacity": 0}),
            "magazine.capacity",
        ),
        (
            json!({"type": "magazine", "capacity": 3, "rounds": [{"ammo": "a", "n": 4}]}),
            "magazine.rounds[0].n",
        ),
        (
            json!({"type": "magazine", "capacity": 3,
                   "rounds": [{"ammo": "a", "n": 2}, {"ammo": "b", "n": 2}]}),
            "magazine.rounds",
        ),
        (
            json!({"type": "magazine", "pattern": []}),
            "magazine.pattern",
        ),
        (
            json!({"type": "container", "slots": [{"name": "a"}, {"name": "a"}]}),
            "container.slots[1].name",
        ),
        (
            json!({"type": "container", "slots": [{"name": "A b"}]}),
            "container.slots[0].name",
        ),
        (
            json!({"type": "container", "slots": [{"name": "a", "max_count": 0}]}),
            "container.slots[0].max_count",
        ),
        (
            json!({"type": "container", "slots": [{"name": "a", "max_volume_l": -2}]}),
            "container.slots[0].max_volume_l",
        ),
        (
            json!({"type": "container", "slots": [{"name": "a", "weapon_key": 9}]}),
            "container.slots[0].weapon_key",
        ),
        (
            json!({"type": "container", "slots": [{"name": "a", "accepts": {"all": ["Q"]}}]}),
            "container.slots[0].accepts.all[0]",
        ),
    ] {
        let r = s.run(
            "entity.add",
            &json!({"name": "X", "at": [1, 1], "components": [component.clone()]}),
        );
        let e = r.expect_err(&component.to_string()).to_string();
        assert!(e.contains(needle), "{component}: `{e}` lacks `{needle}`");
    }
}

#[test]
fn a_running_world_takes_the_same_commands_and_the_document_is_left_alone() {
    let mut s = with_inventory(true);
    let document = s.document().clone();
    let r = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "mag_a_30", "into": {"container": "Locker", "slot": "box"}}),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    s.run(
        "inventory.move",
        &json!({"item": id, "to": {"container": "Locker", "slot": "shelf"}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    let live = s.live().unwrap().world();
    assert_eq!(live.inside(EntityId(id)).unwrap().index, 1);
    assert_eq!(*s.document(), document);
    // Keeping the result makes the running world the document.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert!(s.document().entity(EntityId(id)).is_some());
}

#[test]
fn the_state_hash_follows_where_the_items_are() {
    let step = |s: &mut Session| {
        s.run("sim.step", &json!({"ticks": 3})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (mut a, mut b) = (with_inventory(true), with_inventory(true));
    assert_eq!(step(&mut a), step(&mut b));
    b.run(
        "inventory.move",
        &json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}}),
    )
    .unwrap();
    assert_ne!(step(&mut a), step(&mut b), "the placement is in the hash");
    a.run(
        "inventory.move",
        &json!({"item": "Spare Magazine", "to": {"container": "Locker", "slot": "box"}}),
    )
    .unwrap();
    assert_eq!(step(&mut a), step(&mut b));
}

#[test]
fn an_item_in_a_slot_is_met_by_no_ray_and_found_by_no_query() {
    let mut s = Session::new({
        let mut w = World::new("Ray", 1);
        w.terrain = Some(Terrain {
            size_m: 128.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        w
    });
    s.run(
        "prefab.add",
        &json!({"id": "block_a", "name": "Block", "components": [
            {"type": "item", "mass_kg": 5, "volume_l": 20, "tags": ["block"]},
            {"type": "shape", "kind": "box", "size": [2, 2, 2]}]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Shelf", "at": [30, 30], "components": [
            {"type": "container", "slots": [{"name": "top"}]}]}),
    )
    .unwrap();
    let block = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "block_a", "at": [0, -6]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let ray = json!({"origin": [0, 1, 0], "direction": [0, 0, -1], "max_m": 50});
    let hit = |s: &mut Session| s.run("query.raycast", &ray).unwrap();
    let on_ground = hit(&mut s);
    assert_eq!(on_ground["entity"], json!(block), "{on_ground}");
    // In a slot: no hit, in the document...
    s.run(
        "inventory.move",
        &json!({"item": block, "to": {"container": "Shelf", "slot": "top"}}),
    )
    .unwrap();
    let stowed = hit(&mut s);
    assert_ne!(stowed["entity"], json!(block), "{stowed}");
    // ...and the same on a running world, in both directions.
    s.run("sim.start", &Value::Null).unwrap();
    assert_ne!(hit(&mut s)["entity"], json!(block));
    s.run(
        "inventory.spawn",
        &json!({"prefab": "block_a", "at": [0, -8]}),
    )
    .unwrap();
    let second = hit(&mut s);
    assert_eq!(second["kind"], json!("entity"));
    assert_ne!(second["entity"], json!(block));
    let shelf = s.run("entity.find", &json!({"name": "Shelf"})).unwrap()["entities"][0]["id"]
        .as_u64()
        .unwrap();
    s.run(
        "inventory.move",
        &json!({"item": second["entity"], "to": {"container": shelf, "slot": "top"}}),
    )
    .unwrap();
    assert_ne!(hit(&mut s)["kind"], json!("entity"));
}

/// A stack splits in its own slot (2026-12-08): `inventory.move` with `count` and without
/// `to` takes units off a stack into a new item beside it. For the game master's hand: at
/// once, and undo puts the stack together again. Everything else is refused naming `count`
/// and the nearest valid value, and nothing changes.
#[test]
fn a_stack_splits_in_its_own_slot_by_count_without_to() {
    let mut s = kit_session();
    s.run(
        "prefab.add",
        &json!({"id": "bandage_a", "components": [
            {"type": "item", "mass_kg": 0.05, "volume_l": 0.1, "tags": ["medical"],
             "stack_max": 20}]}),
    )
    .unwrap();
    let (vest, _) = rifleman(&mut s);
    // The vest's ifak slot: the kit's ifak and a stack of two bandages beside it (three units,
    // the most the slot holds).
    let stack = put_count(&mut s, "bandage_a", 2, json!(vest), "ifak");
    let count = |s: &mut Session, id: u64| {
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0]["count"].clone()
    };
    assert_eq!(count(&mut s, stack), json!(2));

    // One unit off: a new item beside the stack, in the same slot, and the stack keeps one.
    let r = s
        .run("inventory.move", &json!({"item": stack, "count": 1}))
        .unwrap();
    let new = r["item"].as_u64().unwrap();
    assert_ne!(new, stack, "a split makes a new item");
    assert_eq!(
        r["from"],
        json!({"container": vest, "slot": "ifak", "index": 1}),
        "{r}"
    );
    assert_eq!(
        r["to"],
        json!({"container": vest, "slot": "ifak", "index": 2}),
        "{r}"
    );
    assert_eq!(r["done_at_s"], json!(0.0));
    assert!(r.get("copied").is_none());
    assert_eq!(count(&mut s, stack), json!(1));
    assert_eq!(count(&mut s, new), json!(1));
    let part = s.run("entity.get", &json!({"id": new})).unwrap();
    assert_eq!(part["inside"]["slot"], json!("ifak"));
    assert_eq!(
        part["components"][0]["type"],
        json!("item"),
        "a copy of the stack"
    );
    // A slot that fit the stack fits its two halves: nothing else moved.
    let r = s.run("inventory.get", &json!({"entity": vest})).unwrap();
    let ifak = &r["slots"][5];
    assert_eq!(ifak["items"].as_array().unwrap().len(), 3, "{ifak}");
    // Undo puts the stack together again, and the new item is gone; redo splits again.
    s.undo().unwrap();
    assert_eq!(count(&mut s, stack), json!(2));
    assert!(s.run("entity.get", &json!({"id": new})).is_err());
    s.redo().unwrap();
    assert_eq!(
        (count(&mut s, stack), count(&mut s, new)),
        (json!(1), json!(1))
    );

    // Refused, naming `count` and the nearest valid value: none, a single unit, the whole
    // stack, more than it has, a number past u32, a fraction, one that is no item and an
    // item on the ground; nothing changes.
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": stack, "count": 0}),
        &["`count` is 0", "from 1 to 1"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": stack, "count": 1}),
        &["`count` is 1", "is one unit, not a stack"],
    );
    let pack = put(&mut s, "pack_a", json!("Rifleman"), "back");
    let whole = put_count(&mut s, "bandage_a", 5, json!(pack), "main");
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": whole, "count": 5}),
        &[
            "`count` is 5",
            "is a stack of 5",
            "takes 1 to 4 units off it (give `to` to move the whole stack)",
        ],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": whole, "count": 6}),
        &["`count` is 6", "from 1 to 5"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": whole, "count": u64::from(u32::MAX) + 1}),
        &["`count` is 4294967296", "from 1 to 5"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": whole, "count": -1}),
        &["count"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": whole, "count": 2.5}),
        &["count"],
    );
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": "Rifleman", "count": 1}),
        &["no `item` component"],
    );
    let gone = s
        .run("entity.add", &json!({"name": "Cup", "at": [1, 1]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("entity.remove", &json!({"id": gone})).unwrap();
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": gone, "count": 1}),
        &["no entity has the id"],
    );
    // The kit's own ifak in the vest is one unit: there is nothing to split.
    let single = s.run("inventory.get", &json!({"entity": vest})).unwrap()["slots"][5]["items"][0]
        ["id"]
        .as_u64()
        .unwrap();
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": single, "count": 1}),
        &["`count` is 1", "is one unit, not a stack"],
    );
    let on_ground = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "bandage_a", "count": 5, "at": [2, 2]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    refuse(
        &mut s,
        "inventory.move",
        json!({"item": on_ground, "count": 2}),
        &["is on the ground; a split takes units off a stack in a slot"],
    );
    // With `to`, part of it moves off the ground as before.
    s.run(
        "inventory.move",
        &json!({"item": on_ground, "count": 2, "to": {"container": "Bin", "slot": "in"}}),
    )
    .unwrap();
    assert_eq!(count(&mut s, on_ground), json!(3));
}

/// While the simulation runs the split is the character's own move (2026-12-08): accepted at
/// once, landed after the slot's access time, journaled, and the state hash moves with it. A
/// stack removed before the move lands fails as `missing` and leaves the world be.
#[test]
fn a_split_in_its_own_slot_is_the_character_s_timed_move_while_playing() {
    let mut s = kit_session();
    s.run(
        "prefab.add",
        &json!({"id": "bandage_a", "components": [
            {"type": "item", "mass_kg": 0.05, "volume_l": 0.1, "tags": ["medical"],
             "stack_max": 20}]}),
    )
    .unwrap();
    rifleman(&mut s);
    let pack = put(&mut s, "pack_a", json!("Rifleman"), "back");
    let stack = put_count(&mut s, "bandage_a", 10, json!(pack), "main");
    let count = |s: &mut Session, id: u64| {
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0]["count"].clone()
    };
    s.run("sim.start", &json!({})).unwrap();
    let hash_before = s.run("sim.state", &json!({"hash": true})).unwrap()["hash"].clone();

    // Out of the pack and into it again: 4 s plus 4 s of access, in whole ticks.
    let r = s
        .run(
            "inventory.move",
            &json!({"who": "Rifleman", "item": stack, "count": 3}),
        )
        .unwrap();
    assert_eq!(r["moving"], json!(true), "{r}");
    assert_eq!(r["to"]["container"], json!(pack));
    assert_eq!(r["to"]["slot"], json!("main"));
    assert_eq!(r["done_at_s"], json!(8.0), "{r}");
    assert_eq!(count(&mut s, stack), json!(10), "nothing moved yet");
    s.run("sim.step", &json!({"ticks": 479})).unwrap();
    assert_eq!(count(&mut s, stack), json!(10), "not landed a tick early");
    let answer = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let moved: Vec<&Value> = answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "item_moved")
        .collect();
    assert_eq!(moved.len(), 1, "{answer}");
    let new = moved[0]["item"].as_u64().unwrap();
    assert_ne!(new, stack, "the split is a new entity");
    assert_eq!(moved[0]["to"]["container"], json!(pack));
    assert_eq!(
        (count(&mut s, stack), count(&mut s, new)),
        (json!(7), json!(3))
    );
    let part = s.run("entity.get", &json!({"id": new})).unwrap();
    assert_eq!(part["inside"]["container"], json!(pack));
    assert_eq!(part["inside"]["slot"], json!("main"));
    assert!(s.run("sim.state", &json!({"hash": true})).unwrap()["hash"] != hash_before);

    // The same refusal as the hand's, before anything is queued.
    let e = s
        .run(
            "inventory.move",
            &json!({"who": "Rifleman", "item": stack, "count": 7}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`count` is 7") && e.contains("takes 1 to 6 units"),
        "{e}"
    );
    let e = s
        .run(
            "inventory.move",
            &json!({"who": "Rifleman", "item": stack, "count": 8}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`count` is 8") && e.contains("from 1 to 7"),
        "{e}"
    );

    // A stack removed before its split lands: the move fails as `missing`, and nothing is
    // made.
    let r = s
        .run(
            "inventory.move",
            &json!({"who": "Rifleman", "item": stack, "count": 2}),
        )
        .unwrap();
    assert_eq!(r["moving"], json!(true));
    s.run("entity.remove", &json!({"id": stack})).unwrap();
    let lands = (r["done_at_s"].as_f64().unwrap() * 60.0) as u64;
    let answer = s.run("sim.step", &json!({"ticks": lands + 2})).unwrap();
    let failed: Vec<&Value> = answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "inventory_failed")
        .collect();
    assert_eq!(failed.len(), 1, "{answer}");
    assert_eq!(failed[0]["reason"], json!("missing"), "{answer}");
    assert!(
        answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["event"] != "item_moved")
    );
    assert!(s.run("entity.get", &json!({"id": stack})).is_err());
    assert_eq!(count(&mut s, new), json!(3));
}

// ---- an item's view of its own (`item.held_view`, 2026-12-31) ----

/// The `item` component among `components` (a list's, an entity's answer), `Null` without one.
fn item_component(components: &Value) -> Value {
    components
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|c| c.get("type").is_some_and(|t| t == "item"))
                .cloned()
        })
        .unwrap_or(Value::Null)
}

/// The `item` component of entity `id` as `entity.get` writes it.
fn item_of(s: &mut Session, id: u64) -> Value {
    let got = s.run("entity.get", &json!({"id": id})).unwrap();
    item_component(&got["components"])
}

/// An item declares a view of its own as data, as an attachment does: on a prefab, on an
/// instance's overrides, or set on the component. What is broken is refused naming the item's
/// field, and nothing changes. An item without one, or with `null`, writes nothing.
#[test]
fn an_item_declares_a_view_of_its_own_as_data() {
    let mut s = kit_session();
    let view = json!({"fov_deg": 8.0, "overlay": "ui/binocular_reticle.png"});
    // A zoom is written as 1.0: the same number the file has.
    let compass = json!({"zoom": 1.0, "needle": {"image": "ui/compass_card.png",
        "centre": [0.5, 0.5], "radius": 0.4, "turns_with": "heading"},
        "readouts": [{"value": "heading_deg", "at": [0.5, 0.82]}],
        "font": {"image": "ui/digits.png", "chars": "0123456789"}});
    // The prefab's own: listed as given, and an instance of it has it.
    s.run(
        "prefab.add",
        &json!({"id": "binoculars_a", "name": "Binoculars A", "components": [
            {"type": "item", "mass_kg": 0.65, "volume_l": 0.9, "tags": ["optic"], "held_view": view},
            {"type": "model", "asset": "models/binoculars.glb"}]}),
    )
    .unwrap();
    let list = s.run("prefab.list", &json!({})).unwrap();
    let prefab = list["prefabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!("binoculars_a"))
        .cloned()
        .unwrap_or(Value::Null);
    let item = item_component(&prefab["components"]);
    assert_eq!(item["held_view"], view, "{item}");
    let binoculars = put(&mut s, "binoculars_a", json!("Bin"), "in");
    let got = s.run("entity.get", &json!({"id": binoculars})).unwrap();
    assert_eq!(got["prefab"], json!("binoculars_a"));
    assert_eq!(item_of(&mut s, binoculars)["held_view"], view);
    // An override replaces the prefab's component: a compass in its stead, with a view of
    // its own that a mount's never had (a card and readouts).
    let compass_a = s
        .run(
            "inventory.spawn",
            &json!({"prefab": "binoculars_a", "into": {"container": "Bin", "slot": "in"},
                     "overrides": [
                {"type": "item", "mass_kg": 0.2, "volume_l": 0.2, "tags": ["optic"],
                 "held_view": compass}]}),
        )
        .unwrap();
    let compass_id = compass_a["id"].as_u64().unwrap();
    let item = item_of(&mut s, compass_id);
    assert_eq!(item["held_view"], compass, "{item}");
    let text = s.document().to_json().unwrap();
    let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        flat.contains(r#""held_view":{"zoom":1.0,"needle":{"image":"ui/compass_card.png""#),
        "the instance's view is the document's: {text}"
    );
    // Set on the component while the world plays; null is as none, and nothing is written.
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": compass_id, "component": {"type": "item", "mass_kg": 0.2,
            "volume_l": 0.2, "tags": ["optic"], "held_view": null}}),
    )
    .unwrap();
    let item = item_of(&mut s, compass_id);
    assert!(item.get("held_view").is_none(), "{item}");
    // What is broken is refused naming the item's field, with the attachment's words, and
    // nothing changes.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Optic", "at": [0, 0], "components": [{"type": "item", "mass_kg": 0.5,
            "held_view": {"fov_deg": 8.0, "zoom": 2.0}}]}),
        &["item.held_view.zoom", "exactly one"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Optic", "at": [0, 0], "components": [{"type": "item", "mass_kg": 0.5,
            "held_view": {"overlay": "ui/x.png"}}]}),
        &["item.held_view", "fov_deg"],
    );
    refuse(
        &mut s,
        "inventory.spawn",
        json!({"prefab": "canteen_a", "into": {"container": "Bin", "slot": "in"},
               "overrides": [{"type": "item", "mass_kg": 0.5,
                              "held_view": {"zoom": 1, "readouts": [{"value": "grid", "at": [0.5, 0.8]}]}}]}),
        &["unknown variant `grid`"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": binoculars, "component": {"type": "item", "mass_kg": 0.65,
            "held_view": {"zoom": 1, "readouts": [{"value": "heading_deg", "at": [0.5, 0.8]}]}}}),
        &["item.held_view.font", "readouts"],
    );
    let item = item_of(&mut s, binoculars);
    assert_eq!(
        item["held_view"], view,
        "the refused set changed nothing: {item}"
    );
    // The field is documented among the item's, with the view of a thing one looks through
    // as its example.
    let list = s.run("component.list", &json!({})).unwrap();
    let item = item_component(&list["components"]);
    let field = item["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == json!("held_view"))
        .cloned()
        .unwrap_or(Value::Null);
    assert!(
        field["doc"].as_str().unwrap_or("").contains("raise_held"),
        "{field}"
    );
    assert!(
        item["examples"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e.get("held_view").is_some()),
        "{item}"
    );
}
