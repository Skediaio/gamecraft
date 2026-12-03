//! Several weapons per character (`docs/design/inventory.md`, *Weapons*): a weapon is an item
//! with a launcher and a magazine well, the character holds one of its weapon slots, switches
//! by key and reloads from the slots its container names. Neutral ids throughout.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{Ammo, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn ammo(id: &str) -> Ammo {
    serde_json::from_value(json!({
        "id": id, "name": id, "calibre": "standard", "muzzle_velocity_mps": 800.0,
        "mass_kg": 0.01, "ballistic_coefficient": 200.0
    }))
    .unwrap()
}

fn launcher_c(muzzle_velocity_mps: f64, mode: &str) -> Value {
    json!({"type": "launcher", "muzzle_velocity_mps": muzzle_velocity_mps,
        "dispersion_mrad": 0, "rate_s": 0.1, "reload_s": 1.0, "ballistic_coefficient": 200.0,
        "fire_modes": [mode]})
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn put(s: &mut Session, prefab: &str, container: Value, slot: &str) -> u64 {
    run(
        s,
        "inventory.spawn",
        json!({"prefab": prefab, "into": {"container": container, "slot": slot}}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A rifleman: rifle_a on key 1 (a 30-round magazine, 25 ball then 5 tracer), pistol_a on
/// key 3 (8 rounds), a vest with a 30-round, a 10-round and a 20-round magazine.
fn rifleman() -> Session {
    let mut w = World::new("Kit", 3);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.set_ammo_catalog(vec![ammo("ball_a"), ammo("tracer_a"), ammo("ball_p")]);
    let mut s = Session::new(w);
    for p in [
        json!({"id": "mag_a_30", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30,
             "rounds": [{"ammo": "ball_a", "n": 25}, {"ammo": "tracer_a", "n": 5}]}]}),
        json!({"id": "mag_a_10", "name": "Magazine A, 10", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball_a", "n": 10}]}]}),
        json!({"id": "mag_a_20", "name": "Magazine A, 20", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball_a", "n": 20}]}]}),
        json!({"id": "mag_p_8", "name": "Magazine P", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.1, "tags": ["magazine", "mag.p"]},
            {"type": "magazine", "capacity": 8, "rounds": [{"ammo": "ball_p", "n": 8}]}]}),
        json!({"id": "rifle_a", "name": "Rifle A", "components": [
            {"type": "item", "mass_kg": 3.7, "volume_l": 4.5, "tags": ["weapon", "weapon.long"],
             "hold": {"draw_s": 1.2, "holster_s": 1.0}},
            launcher_c(800.0, "auto"),
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.a"]}, "max_count": 1, "hidden": true}]}]}),
        json!({"id": "pistol_a", "name": "Pistol A", "components": [
            {"type": "item", "mass_kg": 0.9, "volume_l": 0.8, "tags": ["weapon", "weapon.short"],
             "hold": {"draw_s": 0.4, "holster_s": 0.3}},
            launcher_c(360.0, "semi"),
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.p"]}, "max_count": 1, "hidden": true}]}]}),
        json!({"id": "vest_a", "name": "Vest A", "components": [
            {"type": "item", "mass_kg": 2.0, "volume_l": 10.0, "tags": ["worn", "worn.armour"]},
            {"type": "container", "slots": [
                {"name": "mag_1", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5},
                {"name": "mag_2", "accepts": {"all": ["mag.a"]}, "max_count": 2, "access_s": 0.5}]}]}),
    ] {
        run(&mut s, "prefab.add", p);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "container", "reload_from": ["mag_1", "mag_2"], "held": "primary", "slots": [
                {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]},
                 "max_count": 1},
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1},
                {"name": "sidearm", "weapon_key": 3, "accepts": {"all": ["weapon.short"]},
                 "max_count": 1}]}]}),
    );
    let vest = put(&mut s, "vest_a", json!("Rifleman"), "armour");
    let rifle = put(&mut s, "rifle_a", json!("Rifleman"), "primary");
    put(&mut s, "mag_a_30", json!(rifle), "well");
    let pistol = put(&mut s, "pistol_a", json!("Rifleman"), "sidearm");
    put(&mut s, "mag_p_8", json!(pistol), "well");
    put(&mut s, "mag_a_10", json!(vest), "mag_1");
    put(&mut s, "mag_a_20", json!(vest), "mag_2");
    put(&mut s, "mag_a_30", json!(vest), "mag_2");
    s
}

fn state(s: &mut Session) -> Value {
    let st = run(s, "sim.state", json!({}));
    st["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Rifleman" || c["held"].is_string())
        .cloned()
        .unwrap()
}

fn shots_in(step: &Value) -> Vec<String> {
    step["shots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            s["shot"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x == "fire"))
        })
        .map(|s| s["round"].as_str().unwrap_or("").to_owned())
        .collect()
}

fn events(step: &Value, name: &str) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == name)
        .cloned()
        .collect()
}

#[test]
fn twenty_five_shots_leave_the_tracer_on_top() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut rounds = Vec::new();
    while rounds.len() < 25 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        rounds.extend(shots_in(&step));
    }
    assert!(rounds.iter().all(|r| r == "ball_a"), "{rounds:?}");
    let c = state(&mut s);
    assert_eq!(c["magazine"]["left"], 5);
    assert_eq!(
        c["magazine"]["round"], "tracer_a",
        "the next one is the tracer"
    );
    let mut next = Vec::new();
    while next.is_empty() {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        next.extend(shots_in(&step));
    }
    assert_eq!(next, ["tracer_a"]);
}

#[test]
fn a_reload_takes_the_fullest_magazine_and_puts_the_old_one_back() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    let c = state(&mut s);
    assert_eq!(c["pouch"], json!([30, 20, 10]));
    assert_eq!(c["held"], "primary");
    // Spend a few rounds so the well's magazine has fewer than the pouch's best.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut spent = 0;
    for _ in 0..20 {
        spent += shots_in(&run(&mut s, "sim.step", json!({"ticks": 1}))).len();
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false, "reload": true}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(step["characters"][0].is_object() || step["characters"].is_array());
    let mut reloaded = events(&step, "reloaded");
    let mut tries = 0;
    while reloaded.is_empty() && tries < 200 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        reloaded = events(&step, "reloaded");
        tries += 1;
    }
    assert_eq!(reloaded.len(), 1, "a reload ends in a reloaded event");
    let c = state(&mut s);
    assert_eq!(
        c["magazine"]["left"], 30,
        "the fullest magazine is in the well"
    );
    // The old one (with what was left of it) is in the pouches again.
    let pouch = c["pouch"].as_array().unwrap();
    assert_eq!(pouch.len(), 3, "{pouch:?}");
    assert_eq!(
        pouch,
        &vec![json!(30 - spent), json!(20), json!(10)],
        "{pouch:?}"
    );
}

#[test]
fn key_three_draws_the_pistol_in_whole_ticks_without_a_shot() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true, "weapon_slot": 3}),
    );
    // holster_s 1.0 + draw_s 0.4 = 1.4 s = 84 ticks at 60 Hz.
    let mut fired = 0;
    let mut switched = None;
    for tick in 1..=200u32 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        if let Some(e) = events(&step, "weapon_switched").first() {
            // The pistol may fire from the tick it is in the hands.
            switched = Some((tick, e.clone()));
            break;
        }
        fired += shots_in(&step).len();
    }
    let (tick, e) = switched.expect("the switch ends");
    assert_eq!(e["to_slot"], "sidearm");
    assert_eq!(e["from_slot"], "primary");
    assert!((83..=86).contains(&tick), "ended at tick {tick}");
    assert_eq!(fired, 0, "nothing fires while a weapon is switched");
}

#[test]
fn a_bad_key_and_a_character_without_weapon_slots_are_named() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    for bad in [0, 9, 300] {
        let e = s
            .run(
                "sim.input",
                &json!({"entity": "Rifleman", "weapon_slot": bad}),
            )
            .unwrap_err();
        assert!(e.to_string().contains("weapon_slot"), "{e}");
    }
    let mut s = Session::new(gamecraft_engine::example_world());
    run(&mut s, "sim.start", json!({}));
    let e = s
        .run("sim.input", &json!({"entity": "Scout", "reload": true}))
        .unwrap_err();
    assert!(e.to_string().contains("reload"), "{e}");
}

#[test]
fn a_launcher_beside_weapon_slots_is_refused_naming_both() {
    let mut s = rifleman();
    let e = s
        .run(
            "entity.set_component",
            &json!({"id": "Rifleman", "component": {"type": "launcher"}}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("launcher") && e.contains("weapon"), "{e}");
}

#[test]
fn an_empty_magazine_is_dropped_on_the_ground_as_an_item() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut emptied = 0;
    for _ in 0..400 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        emptied += events(&step, "emptied").len();
        if emptied > 0 && !events(&step, "reloaded").is_empty() {
            break;
        }
    }
    assert_eq!(emptied, 1, "the last round says emptied");
    // The reload took the fullest of what was left (the pouch's 30).
    let c = state(&mut s);
    assert!(c["magazine"]["left"].as_u64().unwrap() > 0, "{c}");
    // The empty magazine is an item on the ground with no rounds, outside every container.
    run(&mut s, "sim.step", json!({"ticks": 120}));
    let found = run(&mut s, "entity.find", json!({"component": "magazine"}));
    let mut grounded = Vec::new();
    for e in found["entities"].as_array().unwrap() {
        let got = run(&mut s, "entity.get", json!({"id": e["id"]}));
        if got["inside"].is_null() {
            grounded.push(got);
        }
    }
    assert_eq!(grounded.len(), 1, "{grounded:?}");
    let mag = grounded[0]["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "magazine")
        .unwrap();
    assert_eq!(mag["rounds"], json!([]), "{grounded:?}");
}

#[test]
fn bad_component_fields_are_refused_naming_them() {
    let mut s = rifleman();
    let refused = |s: &mut Session, id: &str, comp: Value, needle: &str| {
        let e = s
            .run(
                "entity.set_component",
                &json!({"id": id, "component": comp}),
            )
            .unwrap_err()
            .to_string();
        assert!(e.contains(needle), "{needle}: {e}");
    };
    run(
        &mut s,
        "entity.add",
        json!({"name": "Post", "at": [9, 9], "components": [{"type": "launcher"}]}),
    );
    refused(
        &mut s,
        "Post",
        json!({"type": "launcher", "reload_empty_s": 4000.0}),
        "launcher.reload_empty_s",
    );
    // A fed launcher takes no magazine of its own.
    refused(
        &mut s,
        "Rifle A",
        json!({"type": "launcher", "magazine": 20, "muzzle_velocity_mps": 800}),
        "launcher.magazine",
    );
    // The container's own fields.
    for (container, needle) in [
        (
            json!({"type": "container", "held": "nowhere", "slots": [{"name": "a", "weapon_key": 1}]}),
            "held",
        ),
        (
            json!({"type": "container", "reload_from": ["a", "a"], "slots": [{"name": "a"}]}),
            "reload_from",
        ),
        (
            json!({"type": "container", "reload_from": ["Bad Name"], "slots": [{"name": "a"}]}),
            "reload_from",
        ),
    ] {
        refused(&mut s, "Post", container, needle);
    }
}

#[test]
fn a_reload_stands_still_while_a_transfer_is_under_way() {
    // Slices 2 and 3 meet here: a character with a transfer under way does not reload, so the
    // reload of a weapon in a weapon slot waits for the transfer to land.
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    for _ in 0..5 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false, "reload": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let before = state(&mut s)["reloading_s"]
        .as_f64()
        .expect("a reload under way");
    // The 20-round magazine moves from the vest's second pouch to its first: 0.5 s + 0.5 s.
    let world = s.current_world();
    let item = |prefab: &str| {
        world
            .entities()
            .find(|e| e.prefab.as_deref() == Some(prefab))
            .map(|e| e.id.0)
            .unwrap()
    };
    let (mag, vest) = (item("mag_a_20"), item("vest_a"));
    let moved = run(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": mag, "to": {"container": vest, "slot": "mag_1"}}),
    );
    assert!(moved.to_string().contains("done_at_s"), "{moved}");
    for _ in 0..10 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        assert!(
            events(&step, "reloaded").is_empty(),
            "reloaded during a transfer"
        );
    }
    let during = state(&mut s)["reloading_s"].as_f64().unwrap();
    assert_eq!(during, before, "the reload went on during a transfer");
    let mut reloaded = Vec::new();
    for _ in 0..400 {
        reloaded = events(&run(&mut s, "sim.step", json!({"ticks": 1})), "reloaded");
        if !reloaded.is_empty() {
            break;
        }
    }
    assert_eq!(
        reloaded.len(),
        1,
        "the reload ends once the transfer landed"
    );
}
