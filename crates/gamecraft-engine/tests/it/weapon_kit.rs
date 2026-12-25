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
use gamecraft_engine::journal::Journal;
use gamecraft_world::{Ammo, Entity, EntityId, Terrain, TerrainSource, World};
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

/// [`launcher_c`] with `chamber: true`: a round kept in the chamber besides the magazine's.
fn chambered(muzzle_velocity_mps: f64, mode: &str) -> Value {
    let mut launcher = launcher_c(muzzle_velocity_mps, mode);
    launcher["chamber"] = json!(true);
    launcher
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

/// What the rifleman is built with.
#[derive(Clone, Copy, Default)]
struct Options {
    /// The rifle keeps a round in the chamber (`chamber: true`).
    chamber: bool,
    /// A third weapon slot, key 5, holding binoculars (an item that is no launcher).
    gadget: bool,
}

/// A rifleman: rifle_a on key 1 (a 30-round magazine, 25 ball then 5 tracer), pistol_a on
/// key 3 (8 rounds), a vest with a 30-round, a 10-round and a 20-round magazine.
pub(crate) fn rifleman() -> Session {
    rifleman_with(Options::default())
}

/// [`rifleman`], playing.
pub(crate) fn rifleman_playing() -> Session {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    s
}

/// [`rifleman`] as `options` says.
fn rifleman_with(options: Options) -> Session {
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
        json!({"id": "bino_a", "name": "Binoculars A", "components": [
            {"type": "item", "mass_kg": 0.3, "volume_l": 0.2, "tags": ["gadget"],
             "hold": {"draw_s": 0.4, "holster_s": 1.0}}]}),
    ] {
        run(&mut s, "prefab.add", p);
    }
    let gadget = options.gadget.then(|| {
        json!({"name": "gadget", "weapon_key": 5, "accepts": {"all": ["gadget"]}, "max_count": 1})
    });
    let mut slots = json!([
        {"name": "armour", "worn": true, "accepts": {"any": ["worn.armour"]}, "max_count": 1},
        {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]}, "max_count": 1},
        {"name": "sidearm", "weapon_key": 3, "accepts": {"all": ["weapon.short"]}, "max_count": 1}]);
    if let Some(gadget) = gadget {
        slots.as_array_mut().unwrap().push(gadget);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "container", "reload_from": ["mag_1", "mag_2"], "held": "primary",
             "slots": slots}]}),
    );
    let vest = put(&mut s, "vest_a", json!("Rifleman"), "armour");
    let rifle = if options.chamber {
        run(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "rifle_a", "into": {"container": "Rifleman", "slot": "primary"},
                   "overrides": [chambered(800.0, "auto")]}),
        )["id"]
            .as_u64()
            .unwrap()
    } else {
        put(&mut s, "rifle_a", json!("Rifleman"), "primary")
    };
    put(&mut s, "mag_a_30", json!(rifle), "well");
    let pistol = put(&mut s, "pistol_a", json!("Rifleman"), "sidearm");
    put(&mut s, "mag_p_8", json!(pistol), "well");
    if options.gadget {
        put(&mut s, "bino_a", json!("Rifleman"), "gadget");
    }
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
            // A trigger held through the switch fires nothing on the tick it lands either
            // (`a_trigger_held_through_a_switch_fires_nothing_until_pressed_again`).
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
    // A character with a plain launcher reloads it (`docs/design/ballistics.md`, *A
    // reload*, since 2026-12-06); one with no launcher at all is refused, naming the press.
    let mut s = Session::new(gamecraft_engine::example_world());
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Bystander", "at": [2, 2], "components": [{"type": "character"}]}),
    );
    let r = s
        .run("sim.input", &json!({"entity": "Scout", "reload": true}))
        .unwrap();
    assert_eq!(r["reload"], json!(true), "{r}");
    let e = s
        .run("sim.input", &json!({"entity": "Bystander", "reload": true}))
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

// --- Request 41 of the game built on the engine (2026-12-04): a fed weapon's shot replays,
// and the slice 2 points
// --- the developer decided with it (`docs/design/inventory.md`, *Weapons*).

/// Steps one tick at a time until an event named `event` comes, at most `limit` ticks: the
/// events of that tick (none at the limit), the rounds fired on the way, and the ticks stepped.
fn until(s: &mut Session, event: &str, limit: u32) -> (Vec<Value>, Vec<String>, u32) {
    let mut fired = Vec::new();
    for ticks in 1..=limit {
        let step = run(s, "sim.step", json!({"ticks": 1}));
        fired.extend(shots_in(&step));
        let found = events(&step, event);
        if !found.is_empty() {
            return (found, fired, ticks);
        }
    }
    (Vec::new(), fired, limit)
}

/// Fires `rounds` shots with the trigger held from a press of its own (let go first, so the
/// press starts now), one tick at a time, then lets go: the rounds. A launcher of the kit fires
/// every 6 ticks at the soonest, so 12 ticks a shot is a cap, never a wait.
fn fire(s: &mut Session, rounds: usize) -> Vec<String> {
    run(s, "sim.input", json!({"entity": "Rifleman", "fire": false}));
    run(s, "sim.step", json!({"ticks": 1}));
    run(s, "sim.input", json!({"entity": "Rifleman", "fire": true}));
    let mut fired = Vec::new();
    for _ in 0..(12 * rounds as u32).max(1) {
        fired.extend(shots_in(&run(s, "sim.step", json!({"ticks": 1}))));
        if fired.len() >= rounds {
            break;
        }
    }
    assert_eq!(fired.len(), rounds, "the shots the press fired");
    run(s, "sim.input", json!({"entity": "Rifleman", "fire": false}));
    run(s, "sim.step", json!({"ticks": 1}));
    fired
}

/// The ticks left of the switch under way, as `sim.state` says them in seconds.
fn left_s(s: &mut Session) -> f64 {
    state(s)["switching"]["left_s"]
        .as_f64()
        .expect("a switch under way")
}

/// Contract 4.4 and the game's request 41: a journal with shots from a fed weapon replays from
/// its file. The rounds of a fed weapon fly with the cards of the catalog the host handed
/// over, which the world's text does not hold: the journal embeds it (`ammo`), so the bare
/// replay of `gamecraft-cli replay FILE --check` fires the same shots and ends on the hash.
#[test]
fn a_journal_with_shots_from_a_fed_weapon_replays_from_its_file() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    assert_eq!(fire(&mut s, 4), ["ball_a"; 4]);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "reload": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    run(&mut s, "sim.step", json!({"ticks": 120}));
    assert_eq!(fire(&mut s, 1), ["ball_p"]);
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["characters"][0]["magazine"]["left"], 7);
    let journal = s.journal().expect("a journal while playing");
    // In memory the journal's world is the copy that kept the catalog.
    assert_eq!(journal.replay(None).unwrap().divergence, None);
    // From the file, as `gamecraft-cli replay` reads it: the same, shot for shot.
    let text = journal.to_json().unwrap();
    let saved = Journal::from_json(&text).unwrap();
    let replay = saved.replay(None).unwrap();
    assert_eq!(
        replay.divergence, None,
        "the replay of the saved journal: {:?}",
        replay.divergence
    );
    // Because the file keeps the catalog, on a line of its own; the world's text never does.
    assert_eq!(saved.ammo.len(), 3, "the catalog of the three rounds");
    assert!(saved.world.ammo("ball_a").is_none());
    assert!(
        text.contains("\n\"ammo\": ["),
        "the catalog on a line of its own"
    );
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        (replay.tick, replay.hash.as_str()),
        (
            state["tick"].as_u64().unwrap(),
            state["hash"].as_str().unwrap()
        )
    );
    // The replayed session holds what the recorded one did: the fullest magazine in the
    // rifle's well with its 30 rounds, the pistol's with 7.
    let mut again = replay.session;
    let after = run(&mut again, "sim.state", json!({}));
    assert_eq!(after["characters"][0]["magazine"]["left"], 7);
    assert_eq!(after["characters"][0]["held"], "sidearm");
    let world = again.current_world();
    let item = |prefab: &str| -> EntityId {
        world
            .entities()
            .find(|e| e.prefab.as_deref() == Some(prefab))
            .map(|e| e.id)
            .unwrap_or_else(|| panic!("no {prefab} in the replayed world"))
    };
    let in_the_well = |weapon: &str| -> u64 {
        world
            .entity(item(weapon))
            .and_then(Entity::container)
            .and_then(|c| c.slot("well"))
            .and_then(|slot| slot.items.first().copied())
            .and_then(|mag| world.entity(mag))
            .and_then(Entity::magazine)
            .map(|m| m.round_count())
            .unwrap_or_else(|| panic!("no magazine in the well of the {weapon}"))
    };
    assert_eq!(in_the_well("rifle_a"), 30, "the fullest one was taken");
    assert_eq!(in_the_well("pistol_a"), 7);
}

/// Contract 3.1, decided 2026-12-04: with `chamber: true` the first load chambers the
/// magazine's first round, so a full 30-round magazine gives 30 shots (25 ball, then the 5
/// tracers) and no more.
#[test]
fn a_chambered_rifle_fires_the_30_rounds_of_a_full_magazine_and_no_more() {
    let mut s = rifleman_with(Options {
        chamber: true,
        ..Options::default()
    });
    run(&mut s, "sim.start", json!({}));
    let c = state(&mut s);
    assert_eq!(
        (
            c["chambered"].clone(),
            c["magazine"]["left"].clone(),
            c["magazine"]["round"].clone()
        ),
        (json!("ball_a"), json!(30), json!("ball_a"))
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut rounds = Vec::new();
    let mut emptied = 0;
    for _ in 0..400 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        rounds.extend(shots_in(&step));
        emptied += events(&step, "emptied").len();
        if emptied > 0 {
            break;
        }
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    assert_eq!(emptied, 1, "the last round says emptied");
    assert_eq!(rounds.len(), 30, "{rounds:?}");
    assert_eq!(&rounds[..25], &["ball_a"; 25][..]);
    assert_eq!(&rounds[25..], &["tracer_a"; 5][..]);
    let c = state(&mut s);
    assert_eq!(
        (c["chambered"].clone(), c["magazine"]["left"].clone()),
        (json!(null), json!(0))
    );
}

/// Contract 3.1, decided 2026-12-04: a reload while a round is in the chamber keeps that
/// round, so a fresh full magazine then gives 30 + 1 = 31 shots.
#[test]
fn a_reload_with_a_round_chambered_gives_31_shots() {
    let mut s = rifleman_with(Options {
        chamber: true,
        ..Options::default()
    });
    run(&mut s, "sim.start", json!({}));
    // Five shots: the chamber is fed from the magazine after each; 25 rounds left in all.
    assert_eq!(fire(&mut s, 5), ["ball_a"; 5]);
    let c = state(&mut s);
    assert_eq!(
        (c["chambered"].clone(), c["magazine"]["left"].clone()),
        (json!("ball_a"), json!(25))
    );
    // A reload while a round is chambered: the fullest magazine of the vest (30) goes into
    // the well and the round in the chamber stays: 31.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "reload": true}),
    );
    let (reloaded, _, ticks) = until(&mut s, "reloaded", 200);
    assert_eq!(reloaded.len(), 1, "{reloaded:?}");
    // reload_s 1.0 + the pouch's access_s 0.5 is 90 ticks; the tick after the press takes it.
    assert_eq!(ticks, 91);
    let c = state(&mut s);
    assert_eq!(
        (
            c["chambered"].clone(),
            c["magazine"]["left"].clone(),
            c["pouch"].clone()
        ),
        (json!("ball_a"), json!(31), json!([24, 20, 10])),
        "the old magazine went back with its 24 rounds"
    );
    // All 31 go: the chambered one and the new magazine's 25 ball, then its 5 tracers.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut rest = Vec::new();
    let mut emptied = 0;
    for _ in 0..400 {
        let step = run(&mut s, "sim.step", json!({"ticks": 1}));
        rest.extend(shots_in(&step));
        emptied += events(&step, "emptied").len();
        if emptied > 0 {
            break;
        }
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    assert_eq!(rest.len(), 31, "{rest:?}");
    assert_eq!(&rest[..26], &["ball_a"; 26][..]);
    assert_eq!(&rest[26..], &["tracer_a"; 5][..]);
    let c = state(&mut s);
    assert_eq!(
        (c["chambered"].clone(), c["magazine"]["left"].clone()),
        (json!(null), json!(0))
    );
}

/// Contract 3.2, decided 2026-12-04: during a switch, pressing the slot being left or the
/// slot being drawn does nothing: the switch is not called off, takes no longer, and says
/// one event when it lands.
#[test]
fn pressing_the_slot_left_or_the_slot_drawn_during_a_switch_does_nothing() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    // holster_s 1.0 + draw_s 0.4 = 84 ticks.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(state(&mut s)["switching"]["to"], "sidearm");
    assert_eq!(left_s(&mut s), 55.0 * gamecraft_sim::DT);
    // The slot being left, pressed: the switch goes on.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 1}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = state(&mut s);
    assert_eq!(
        c["switching"]["to"], "sidearm",
        "the slot left, pressed during the switch: {c}"
    );
    assert_eq!(c["switching"]["left_s"], json!(54.0 * gamecraft_sim::DT));
    assert_eq!(c["held"], "primary", "the rifle is still in the hands");
    assert!(events(&step, "weapon_switched").is_empty());
    // The slot being drawn, pressed again: the switch goes on to its first end.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(events(&step, "weapon_switched").is_empty());
    assert_eq!(left_s(&mut s), 53.0 * gamecraft_sim::DT);
    let (found, _, ticks) = until(&mut s, "weapon_switched", 60);
    assert_eq!(found.len(), 1, "one event when it lands: {found:?}");
    assert_eq!(ticks, 53, "the switch takes no longer than its 84 ticks");
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("primary"), json!("sidearm"))
    );
    let c = state(&mut s);
    assert_eq!(
        (c["held"].clone(), c["held_item"].clone()),
        (json!("sidearm"), json!(found[0]["item"]))
    );
    assert!(c.get("switching").is_none(), "{c}");
}

/// Contract 3.2, decided 2026-12-04: `weapon_previous` during a switch does nothing; after
/// the switch it goes back to the slot held before.
#[test]
fn weapon_previous_during_a_switch_does_nothing() {
    let mut s = rifleman_with(Options {
        gadget: true,
        ..Options::default()
    });
    run(&mut s, "sim.start", json!({}));
    // primary -> sidearm -> gadget: the slot held before is the sidearm.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_switch": true}),
    );
    let (found, _, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("primary"), json!("sidearm"))
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_switch": true}),
    );
    let (found, _, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found[0]["to_slot"], "gadget");
    // The rifle by key: the binoculars' holster_s 1.0 + the rifle's draw_s 1.2 = 132 ticks.
    // `weapon_previous` while it runs would name the sidearm, neither the slot in the hands
    // nor the one being drawn: it does nothing all the same.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(state(&mut s)["switching"]["to"], "primary");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_previous": true}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = state(&mut s);
    assert_eq!(
        c["switching"]["to"], "primary",
        "weapon_previous during the switch: {c}"
    );
    assert!(events(&step, "weapon_switched").is_empty());
    let (found, _, ticks) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        ticks, 102,
        "the press tick, 132 ticks of switch, 31 stepped before"
    );
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("gadget"), json!("primary"))
    );
    // Once it landed, `weapon_previous` goes back to the slot held before: the gadget.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_previous": true}),
    );
    let (found, _, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("primary"), json!("gadget"))
    );
}

/// Contract 3.5, decided 2026-12-04: `weapon_switched` names the slot a weapon was held in
/// before (`from_slot`), whatever was pressed on the way; it is null only from empty hands.
#[test]
fn every_switch_of_a_character_that_held_a_weapon_names_the_slot_it_came_from() {
    let mut s = rifleman_with(Options {
        gadget: true,
        ..Options::default()
    });
    run(&mut s, "sim.start", json!({}));
    let mut seen: Vec<(Value, Value)> = Vec::new();
    // A press, then `ticks` ticks, each `weapon_switched` of them kept as (from, to).
    fn go(s: &mut Session, input: Value, ticks: u32, seen: &mut Vec<(Value, Value)>) {
        run(s, "sim.input", input);
        for _ in 0..ticks {
            for e in events(&run(s, "sim.step", json!({"ticks": 1})), "weapon_switched") {
                seen.push((e["from_slot"].clone(), e["to_slot"].clone()));
            }
        }
    }
    // A switch to the sidearm, the slot left and `weapon_previous` pressed while it runs.
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_slot": 3}),
        20,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_slot": 1}),
        20,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_previous": true}),
        100,
        &mut seen,
    );
    // The next slot by key, `weapon_previous` pressed while it runs.
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_switch": true}),
        20,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_previous": true}),
        200,
        &mut seen,
    );
    // Back by `weapon_previous`, by key, and the slot drawn pressed again while it runs.
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_previous": true}),
        200,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_slot": 1}),
        200,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_slot": 3}),
        20,
        &mut seen,
    );
    go(
        &mut s,
        json!({"entity": "Rifleman", "weapon_slot": 3}),
        200,
        &mut seen,
    );
    assert_eq!(
        seen,
        [
            (json!("primary"), json!("sidearm")),
            (json!("sidearm"), json!("gadget")),
            (json!("gadget"), json!("sidearm")),
            (json!("sidearm"), json!("primary")),
            (json!("primary"), json!("sidearm")),
        ],
        "five switches, each from the slot in the hands"
    );
}

/// Contract 3.5: from empty hands the first weapon drawn is a switch from no slot
/// (`from_slot` null); the one after names the slot it came from.
#[test]
fn from_empty_hands_the_switch_names_no_slot_it_came_from() {
    let mut s = rifleman();
    // The same container without `held`: its items stay where they are.
    let got = run(&mut s, "entity.get", json!({"id": "Rifleman"}));
    let mut container = got["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "container")
        .expect("the Rifleman's container")
        .clone();
    container.as_object_mut().unwrap().remove("held");
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Rifleman", "component": container}),
    );
    run(&mut s, "sim.start", json!({}));
    let c = state(&mut s);
    assert_eq!(
        (
            c["held"].clone(),
            c["held_item"].clone(),
            c["magazine"].clone()
        ),
        (json!(null), json!(null), json!(null))
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 1}),
    );
    let (found, _, ticks) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!(null), json!("primary"))
    );
    assert_eq!(ticks, 73, "the rifle's draw_s 1.2 alone");
    assert_eq!(
        state(&mut s)["magazine"]["left"],
        30,
        "the rifle is in the hands"
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    let (found, _, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("primary"), json!("sidearm"))
    );
}

/// Decided 2026-12-04 (the game's request 41): a trigger held through a switch does not fire
/// the weapon drawn when the switch lands: it fires on a press that starts after the switch.
#[test]
fn a_trigger_held_through_a_switch_fires_nothing_until_pressed_again() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true, "weapon_slot": 3}),
    );
    let (found, fired, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1);
    assert!(found[0]["from_slot"].is_string());
    assert!(
        fired.is_empty(),
        "nothing fires on the tick the switch lands: {fired:?}"
    );
    // The trigger is still held a second later: the semi pistol has fired nothing.
    let step = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(shots_in(&step).is_empty());
    assert_eq!(state(&mut s)["magazine"]["left"], 8);
    // Let go and press: one shot, as a press of a semi weapon does.
    assert_eq!(fire(&mut s, 1), ["ball_p"]);
    let step = run(&mut s, "sim.step", json!({"ticks": 12}));
    assert!(shots_in(&step).is_empty());
    assert_eq!(state(&mut s)["magazine"]["left"], 7);
    // Back to the automatic rifle with the trigger held: it waits for a press too.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true, "weapon_slot": 1}),
    );
    let (found, fired, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(fired.is_empty(), "{fired:?}");
    let step = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(shots_in(&step).is_empty());
    assert_eq!(state(&mut s)["magazine"]["left"], 30);
    // Let go and hold: the automatic rifle fires from the press.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    let mut fired = Vec::new();
    for _ in 0..13 {
        fired.extend(shots_in(&run(&mut s, "sim.step", json!({"ticks": 1}))));
    }
    assert!(
        (2..=4).contains(&fired.len()) && fired.iter().all(|r| r == "ball_a"),
        "it fires while it is held: {fired:?}"
    );
}

/// Contract 3.2, unchanged by the rules above: a press of another slot during a switch still
/// replaces the target, counted from the item still in the hands.
#[test]
fn another_slot_pressed_during_a_switch_still_replaces_its_target() {
    let mut s = rifleman_with(Options {
        gadget: true,
        ..Options::default()
    });
    run(&mut s, "sim.start", json!({}));
    // primary -> sidearm under way (84 ticks); 20 ticks in the gadget (key 5) is pressed:
    // the target is replaced, from the rifle still in the hands: 1.0 + 0.4 = 84 ticks again.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    run(&mut s, "sim.step", json!({"ticks": 20}));
    assert_eq!(state(&mut s)["switching"]["to"], "sidearm");
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 5}),
    );
    let step = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(events(&step, "weapon_switched").is_empty());
    let c = state(&mut s);
    assert_eq!(c["switching"]["to"], "gadget", "{c}");
    assert_eq!(c["switching"]["left_s"], json!(84.0 * gamecraft_sim::DT));
    let (found, _, ticks) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(ticks, 84, "the replaced switch takes its whole time");
    assert_eq!(
        (found[0]["from_slot"].clone(), found[0]["to_slot"].clone()),
        (json!("primary"), json!("gadget"))
    );
}

/// Decided 2026-12-04: the rule holds for a weapon without fire modes too. Such a launcher
/// fires while `fire` is held; held through the switch that draws it, it fires nothing until
/// the trigger is let go and pressed again.
#[test]
fn a_weapon_without_fire_modes_waits_for_a_press_after_its_switch_too() {
    let mut s = rifleman();
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Pistol A", "component": {"type": "launcher", "muzzle_velocity_mps": 360.0,
            "dispersion_mrad": 0, "rate_s": 0.1, "reload_s": 1.0, "ballistic_coefficient": 200.0}}),
    );
    run(&mut s, "sim.start", json!({}));
    // Drawn with the trigger at rest: it fires while `fire` is held, two shots here.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    assert_eq!(until(&mut s, "weapon_switched", 200).0.len(), 1);
    let c = state(&mut s);
    assert!(c.get("fire_mode").is_none(), "no modes: {c}");
    assert_eq!(fire(&mut s, 2), ["ball_p"; 2]);
    assert_eq!(state(&mut s)["magazine"]["left"], 6);
    // Away to the rifle and back with the trigger held: nothing fires on the tick it lands
    // nor while the trigger stays held.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true, "weapon_slot": 1}),
    );
    assert_eq!(until(&mut s, "weapon_switched", 200).0.len(), 1);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
    );
    let (found, fired, _) = until(&mut s, "weapon_switched", 200);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(fired.is_empty(), "{fired:?}");
    let step = run(&mut s, "sim.step", json!({"ticks": 30}));
    assert!(shots_in(&step).is_empty());
    assert_eq!(state(&mut s)["magazine"]["left"], 6);
    // Let go and hold: it fires while it is held.
    assert_eq!(fire(&mut s, 2), ["ball_p"; 2]);
    assert_eq!(state(&mut s)["magazine"]["left"], 4);
}

/// The reload as a picture reads it (`sim.state`'s `reload`: `design/held-weapon.md`, *A
/// visible reload*): its phase follows the reload's ticks, its time is the weapon's own
/// (`reload_s` plus the `access_s` of the slot the magazine comes from), and `empty` says
/// whether the weapon ran empty.
#[test]
fn the_reload_is_listed_with_its_phase_following_its_ticks() {
    let mut s = rifleman();
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    for _ in 0..20 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
    }
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false, "reload": true}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let reload = state(&mut s)["reload"].clone();
    assert_eq!(
        reload["total_s"],
        json!(1.5),
        "reload_s plus the vest slot's access_s"
    );
    assert_eq!(reload["empty"], json!(false), "the rifle still had rounds");
    assert_eq!(
        reload["done"],
        json!(0.0),
        "the tick of the press started it"
    );
    // 1.5 s is 90 ticks: the phase is the ticks counted over them, until the reload ends.
    for counted in 1..90 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
        let c = state(&mut s);
        let done = c["reload"]["done"].as_f64().unwrap();
        assert!(
            (done - f64::from(counted) / 90.0).abs() < 1e-9,
            "after {counted} ticks the phase is {done}, not {}",
            f64::from(counted) / 90.0
        );
        assert!(c["reloading_s"].is_number(), "{c}");
    }
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let c = state(&mut s);
    assert!(c.get("reload").is_none(), "the reload is over: {c}");
    assert_eq!(c["magazine"]["left"], 30);
}

/// A rifle that ran empty reloads over `reload_empty_s` plus the access time, and says so.
#[test]
fn an_empty_rifle_s_reload_takes_its_empty_time_and_is_empty() {
    let mut s = rifleman();
    let mut launcher = launcher_c(800.0, "auto");
    launcher["reload_empty_s"] = json!(2.0);
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Rifle A", "component": launcher}),
    );
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
    );
    // 30 rounds every 0.1 s, then the reload that starts on its own.
    let mut found = None;
    for _ in 0..260 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
        let c = state(&mut s);
        if c.get("reload").is_some() {
            found = Some(c["reload"].clone());
            break;
        }
    }
    let reload = found.expect("the empty rifle reloads with the trigger held");
    assert_eq!(
        reload["total_s"],
        json!(2.5),
        "reload_empty_s plus access_s"
    );
    assert_eq!(reload["empty"], json!(true));
    assert_eq!(reload["done"], json!(0.0));
}

/// The simulation keeps the entities a launcher can act for and that wear a model
/// (`Sim::armed`), and a picture asks the nodes out of the models of those. The kept list is
/// the one a fresh walk over the world gives after every way it can change: a model given and
/// taken, a weapon given, moved to the vest, dropped, another drawn, an entity removed, the
/// world taken over for something else, a save loaded, a start anew, an undo.
#[test]
fn the_armed_the_simulation_keeps_are_a_fresh_walk_s_after_every_change() {
    use crate::common::armed_as_a_walk;
    use gamecraft_world::{NodeBounds, NodePart};
    const RIFLE: &str = "models/rifle_a.glb";
    const BODY: &str = "models/body_a.glb";
    let mut s = rifleman();
    let node = NodePart {
        position: [0.0, 1.0, -0.1],
        rotation: [0.0, 0.0, 0.0, 1.0],
        bounds: Some(NodeBounds {
            min: [-0.005, 0.99, -0.11],
            max: [0.005, 1.01, -0.09],
        }),
    };
    s.set_model_nodes(
        [(
            RIFLE.to_string(),
            [
                ("round_top".to_string(), node),
                ("round_top.ball_a".to_string(), node),
                ("round_top.tracer_a".to_string(), node),
            ]
            .into(),
        )]
        .into(),
    );
    let model = |asset: &str| json!({"type": "model", "asset": asset});
    let rifleman = s.current_world().find("Rifleman").unwrap().0;
    let rifle = crate::transfer::item_of(&mut s, "Rifleman", "rifle_a");
    let pistol = crate::transfer::item_of(&mut s, "Rifleman", "pistol_a");
    let vest = crate::transfer::item_of(&mut s, "Rifleman", "vest_a");
    // Things that wear a model and are not armed, and one that is armed without a model.
    for i in 0..30 {
        run(
            &mut s,
            "entity.add",
            json!({"name": format!("Crate {i}"), "at": [10 + i, 4], "components": [model(RIFLE)]}),
        );
    }
    run(
        &mut s,
        "entity.set_component",
        json!({"id": rifle, "component": model(RIFLE)}),
    );
    run(&mut s, "sim.start", json!({}));
    assert_eq!(armed_as_a_walk(&s, "the start"), 1, "the rifle");
    assert!(
        !s.live().unwrap().out_nodes().is_empty(),
        "the rifle's top round shows one of its variants"
    );
    let after = |s: &mut Session, command: &str, params: Value, ticks: u32| -> Value {
        let answer = run(s, command, params.clone());
        armed_as_a_walk(s, &format!("{command} {params}"));
        if ticks > 0 {
            run(s, "sim.step", json!({"ticks": ticks}));
            armed_as_a_walk(s, &format!("{command} {params} and {ticks} ticks"));
        }
        answer
    };
    // A model given to the character and to the pistol, and taken off the pistol again.
    after(
        &mut s,
        "entity.set_component",
        json!({"id": rifleman, "component": model(BODY)}),
        1,
    );
    after(
        &mut s,
        "entity.set_component",
        json!({"id": pistol, "component": model(RIFLE)}),
        1,
    );
    assert_eq!(armed_as_a_walk(&s, "three models"), 3);
    after(
        &mut s,
        "entity.remove_component",
        json!({"id": pistol, "type": "model"}),
        1,
    );
    assert_eq!(armed_as_a_walk(&s, "the pistol's model taken"), 2);
    // A weapon given: another rifle, with a model, on the ground and into the world.
    let second = after(
        &mut s,
        "entity.add",
        json!({"name": "Second", "at": [2, 2], "components": [
            model(RIFLE), {"type": "launcher"}]}),
        1,
    )["id"]
        .as_u64()
        .unwrap();
    assert_eq!(armed_as_a_walk(&s, "a second weapon"), 3);
    // The world taken over for something else: a crate moves, a variable is set.
    after(
        &mut s,
        "entity.set",
        json!({"id": "Crate 3", "position": [40.0, 0.0, 9.0]}),
        1,
    );
    after(&mut s, "var.set", json!({"name": "kitted", "value": 3}), 1);
    // Fired: the top round changes as the magazine empties, the list does not.
    after(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": true}),
        10,
    );
    after(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "fire": false}),
        2,
    );
    // Another weapon drawn: the pistol on key 3.
    after(
        &mut s,
        "sim.input",
        json!({"entity": "Rifleman", "weapon_slot": 3}),
        120,
    );
    // A save of this, to come back to.
    let save = run(&mut s, "sim.save", json!({}));
    // The rifle taken out of the hands into the world: dropped on the ground.
    after(
        &mut s,
        "inventory.drop",
        json!({"who": "Rifleman", "item": rifle, "at": [1.0, 0]}),
        30,
    );
    assert_eq!(armed_as_a_walk(&s, "the rifle dropped"), 3);
    // A magazine moved within the vest, which takes its seconds.
    let spare = crate::transfer::item_of(&mut s, "Rifleman", "mag_a_20");
    after(
        &mut s,
        "inventory.move",
        json!({"who": "Rifleman", "item": spare, "to": {"container": vest, "slot": "mag_1"}}),
        120,
    );
    // Entities removed: the second weapon, the dropped rifle, a crate.
    after(&mut s, "entity.remove", json!({"id": second}), 1);
    after(&mut s, "entity.remove", json!({"id": rifle}), 1);
    after(&mut s, "entity.remove", json!({"id": "Crate 5"}), 1);
    assert_eq!(
        armed_as_a_walk(&s, "the weapons removed"),
        1,
        "the character"
    );
    // The save loaded: the rifle, the second weapon and the crate are back.
    after(&mut s, "sim.load", json!({"save": save}), 3);
    assert_eq!(armed_as_a_walk(&s, "the save loaded"), 3);
    // Stopped and started anew, from the document.
    run(&mut s, "sim.stop", json!({}));
    run(&mut s, "sim.start", json!({}));
    assert_eq!(
        armed_as_a_walk(&s, "a new start"),
        1,
        "as the document has it"
    );
    // An undo of an edit made while nothing played, and the start after it.
    run(&mut s, "sim.stop", json!({}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": rifleman, "component": model(BODY)}),
    );
    run(&mut s, "sim.start", json!({}));
    assert_eq!(armed_as_a_walk(&s, "the character's model"), 2);
    run(&mut s, "sim.stop", json!({}));
    run(&mut s, "edit.undo", Value::Null);
    run(&mut s, "sim.start", json!({}));
    assert_eq!(armed_as_a_walk(&s, "the undo"), 1);
}
