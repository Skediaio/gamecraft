//! A vehicle takes hits by zone (`docs/design/physics.md`, *Vehicle damage*): its zones are
//! data of the vehicle (vehicle.add and vehicle.set take them, the document refuses hostile
//! values by name), a round that meets one is a `vehicle_hit` event and a zone at no health a
//! `vehicle_disabled`; `vehicle.inspect` and `sim.state` show each zone's health and whether
//! the engine turns; `vehicle.repair` mends a zone or all, naming the parameter and the
//! nearest valid value when there is none such; a trigger fires on the events and its `do`
//! may repair; the journal records it and replays to the same hash.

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
use gamecraft_world::World;
use serde_json::{Value, json};

fn wheels() -> Value {
    json!([
        {"position": [-0.9, 0.41, -1.65], "radius_m": 0.47, "suspension_m": 0.35, "steer": true},
        {"position": [0.9, 0.41, -1.65], "radius_m": 0.47, "suspension_m": 0.35, "steer": true},
        {"position": [-0.9, 0.41, 1.65], "radius_m": 0.47, "suspension_m": 0.35, "drive": true},
        {"position": [0.9, 0.41, 1.65], "radius_m": 0.47, "suspension_m": 0.35, "drive": true}
    ])
}

/// The zones of a generic heavy four-by-four: each wheel's tyre, the engine in front (10 mm
/// of armour, 800), the tank behind on the left (6 mm, 300, 95 litres) and the cabin (6 mm).
fn zones() -> Value {
    json!([
        {"name": "front_left", "wheel": 0},
        {"name": "front_right", "wheel": 1},
        {"name": "rear_left", "wheel": 2},
        {"name": "rear_right", "wheel": 3},
        {"name": "engine", "box": {"at": [0.0, 0.5, -1.85], "size": [1.6, 0.8, 1.0]},
         "part": "engine", "armour_mm": 10.0, "health": 800.0},
        {"name": "tank", "box": {"at": [-0.65, 0.4, 1.7], "size": [0.8, 0.6, 0.9]},
         "part": "fuel", "armour_mm": 6.0, "health": 300.0, "capacity_l": 95.0},
        {"name": "crew", "box": {"at": [0.0, 0.55, -0.1], "size": [2.0, 0.9, 2.0]},
         "part": "crew", "armour_mm": 6.0, "health": 400.0}
    ])
}

/// A launcher on a post 100 m south of the vehicle, facing it: a heavy machine gun's ball
/// round, its card 20 mm of armour at 800 m/s.
fn gun() -> Value {
    json!({"type": "launcher", "muzzle_velocity_mps": 820, "mass_kg": 0.04,
        "ballistic_coefficient": 500, "damage_per_joule": 0.1, "muzzle_height_m": 1.0,
        "penetration_mm": 20, "penetration_ref_mps": 800, "sound_range_m": 0})
}

/// A flat world with the zoned vehicle at the origin and the gun, before the simulation.
fn world() -> Session {
    let mut s = Session::new(World::new("hits", 11));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 1024, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Truck", "at": [0, 0], "offset_m": 0.41, "components": [
            {"type": "shape", "kind": "box", "size": [2.3, 1.0, 4.8]},
            {"type": "body", "mass_kg": 5500},
            {"type": "vehicle", "wheels": wheels(), "zones": zones(), "engine_force_n": 16000, "drag": 8}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Gun", "at": [0, -100], "components": [gun()]}),
    );
    run(
        "entity.add",
        json!({"name": "Bare", "at": [30, 0], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": [
                {"position": [-0.8, 0.0, -1.3]}, {"position": [0.8, 0.0, -1.3]},
                {"position": [-0.8, 0.0, 1.3]}, {"position": [0.8, 0.0, 1.3]}
            ]}
        ]}),
    );
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The vehicle's state as `sim.state` lists it.
fn state(s: &mut Session, name: &str) -> Value {
    let id = run(s, "entity.get", json!({"id": name}))["id"]
        .as_u64()
        .unwrap();
    let state = run(s, "sim.state", json!({}));
    state["vehicles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["entity"].as_u64() == Some(id))
        .cloned()
        .unwrap_or_else(|| panic!("no vehicle {name}: {state}"))
}

/// The zone `zone` of the vehicle as `vehicle.inspect` shows it.
fn zone(s: &mut Session, vehicle: &str, zone: &str) -> Value {
    let shown = run(s, "vehicle.inspect", json!({"entity": vehicle}));
    shown["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["name"] == zone)
        .cloned()
        .unwrap_or_else(|| panic!("no zone {zone}: {shown}"))
}

fn step(s: &mut Session, ticks: u64) -> Vec<Value> {
    let r = run(s, "sim.step", json!({"ticks": ticks}));
    r["events"].as_array().cloned().unwrap_or_default()
}

fn of<'e>(events: &'e [Value], name: &str) -> Vec<&'e Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

#[test]
fn zones_are_data_of_the_vehicle_and_hostile_values_are_refused_by_name() {
    let mut s = Session::new(World::new("data", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Truck", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [2.3, 1.0, 4.8]},
            {"type": "body", "mass_kg": 5500}
        ]}),
    );
    // A field that is not a zone's, with the nearest.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "engine", "box": {"at": [0, 0.5, -1], "size": [1, 0.5, 1]}, "armour": 6}]}),
        &[
            "`zones[0].armour` is not a field of a zone",
            "the nearest is \"armour_mm\"",
        ],
    );
    // Of the wrong shape, naming the zone and the field.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "engine", "box": {"at": [0, 0.5, -1], "size": [1, 0.5, 1]}, "health": "much"}]}),
        &["`zones[0].health` must be a number, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}], "zones": {"name": "engine"}}),
        &["`zones` must be array, got an object"],
    );
    // The document's check: a wheel that is not there, a number out of its range, two of one
    // name, and neither a wheel nor a box.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "spare", "wheel": 1}]}),
        &["vehicle.zones[0].wheel", "below the vehicle's 1 wheels"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "engine", "box": {"at": [0, 0.5, -1], "size": [1, 0.5, 1]}, "armour_mm": 2000.0}]}),
        &["vehicle.zones[0].armour_mm"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "a", "wheel": 0}, {"name": "a", "wheel": 0}]}),
        &["vehicle.zones[1].name"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
            "zones": [{"name": "engine", "part": "engine"}]}),
        &["vehicle.zones[0]"],
    );
    // A launcher's card is both of its fields or neither.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "penetration_ref_mps": 800}]}),
        &[
            "launcher.penetration_ref_mps",
            "it needs `launcher.penetration_mm`",
        ],
    );
    // Given well: shown as the document writes them, and taken away with null.
    let r = run(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [{"position": [0.8, 0, -1.3]}],
        "zones": [
            {"name": "front_right", "wheel": 0},
            {"name": "engine", "box": {"at": [0, 0.5, -1], "size": [1, 0.5, 1]}, "part": "engine",
             "armour_mm": 6, "faces_mm": {"front": 12.0}, "health": 800, "ricochet_deg": 0}
        ]}),
    );
    assert_eq!(
        r["vehicle"]["zones"],
        json!([
            {"name": "front_right", "wheel": 0},
            {"name": "engine", "box": {"at": [0.0, 0.5, -1.0], "size": [1.0, 0.5, 1.0]}, "part": "engine",
             "armour_mm": 6.0, "faces_mm": {"front": 12.0}, "ricochet_deg": 0.0, "health": 800.0}
        ])
    );
    let r = run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Truck", "zones": null}),
    );
    assert_eq!(r["vehicle"]["zones"], json!([]));
    let shown = run(&mut s, "entity.get", json!({"id": "Truck"}));
    assert!(
        !shown.to_string().contains("\"zones\""),
        "an empty list is not written: {shown}"
    );
}

#[test]
fn a_round_that_goes_through_a_zone_is_an_event_the_state_shows_and_repair_mends() {
    let mut s = world();
    // While editing: nothing to mend.
    refuse(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Truck"}),
        &["no simulation is running"],
    );
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    // Whole: the state lists each zone and the engine turns.
    let whole = state(&mut s, "Truck");
    assert_eq!(whole["engine_runs"], true);
    assert_eq!(whole["zones"].as_array().unwrap().len(), 7);
    assert_eq!(whole["zones"][5]["fuel_l"], 95.0);
    assert_eq!(whole["zones"][5]["leaked_l"], 0.0);
    assert_eq!(whole["wheels"][0]["flat"], false);
    // The vehicle without zones shows none of it.
    let bare = state(&mut s, "Bare");
    assert!(bare["zones"].is_null());
    assert!(bare["engine_runs"].is_null());
    assert_eq!(bare["wheels"][0]["flat"], false);
    // A heavy round at 100 m, head-on, goes through the engine's 10 mm and takes its health.
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 180, "pitch_deg": 0}),
    );
    let events = step(&mut s, 200);
    let hits = of(&events, "vehicle_hit");
    assert_eq!(hits.len(), 1, "{events:?}");
    assert_eq!(
        hits[0]["target"],
        run(&mut s, "entity.get", json!({"id": "Truck"}))["id"]
    );
    assert_eq!(hits[0]["zone"], "engine");
    assert_eq!(hits[0]["penetrated"], true);
    assert_eq!(hits[0]["outcome"], "through");
    // It ends in the engine and leaves it all it had going in: 12.6 kJ at 0.1 a joule.
    let damage = hits[0]["damage"].as_f64().unwrap();
    assert!(damage > 1000.0 && damage < 1500.0, "damage {damage}");
    let disabled = of(&events, "vehicle_disabled");
    assert_eq!(disabled.len(), 1, "{events:?}");
    assert_eq!(disabled[0]["zone"], "engine");
    assert_eq!(disabled[0]["target"], hits[0]["target"]);
    assert_eq!(disabled[0]["who"], hits[0]["shooter"]);
    // The hit that ended the round says the vehicle and its zone, after the vehicle_hit.
    let names: Vec<&str> = events.iter().filter_map(|e| e["event"].as_str()).collect();
    let at_hit = names.iter().position(|n| *n == "hit").unwrap();
    let at_zone = names.iter().position(|n| *n == "vehicle_hit").unwrap();
    assert!(at_zone < at_hit, "{names:?}");
    let hurt = state(&mut s, "Truck");
    assert_eq!(hurt["engine_runs"], false);
    assert_eq!(hurt["zones"][4]["health"], 0.0);
    assert_eq!(
        zone(&mut s, "Truck", "engine")["health"],
        hurt["zones"][4]["health"]
    );
    // Mending a zone that is not there names the parameter and the nearest.
    refuse(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Truck", "zone": "engin"}),
        &[
            "`zone`",
            "no zone named \"engin\"",
            "the nearest is \"engine\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Bare", "zone": "engine"}),
        &["`zone`: the vehicle of entity", "has no zones"],
    );
    // The engine alone, then the wheels are still as they were.
    let r = run(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Truck", "zone": "engine"}),
    );
    assert_eq!(r["zone"], "engine");
    assert_eq!(r["repaired"], json!(["engine"]));
    assert_eq!(r["engine_runs"], true);
    assert_eq!(zone(&mut s, "Truck", "engine")["health"], 800.0);
    assert_eq!(r["zones"][5]["fuel_l"], 95.0);
    // Every zone: all of them, named in order.
    let r = run(&mut s, "vehicle.repair", json!({"entity": "Truck"}));
    assert!(r["zone"].is_null());
    assert_eq!(
        r["repaired"],
        json!([
            "front_left",
            "front_right",
            "rear_left",
            "rear_right",
            "engine",
            "tank",
            "crew"
        ])
    );
}

#[test]
fn triggers_fire_on_the_events_and_a_trigger_may_repair_and_the_journal_replays() {
    let mut s = world();
    run(&mut s, "var.set", json!({"name": "hits", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "hit", "once": false, "when": {"event": "vehicle_hit", "target": "Truck"},
                "do": [{"command": "var.set", "params": {"name": "hits", "add": 1}}]}),
    );
    // A game master's trigger mends whatever was disabled, the tick it happens in.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "mend", "once": false, "when": {"event": "vehicle_disabled", "who": "Gun"},
                "do": [{"command": "vehicle.repair", "params": {"entity": "$target", "zone": "engine"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 180, "pitch_deg": 0}),
    );
    step(&mut s, 200);
    let vars = |s: &Session, name: &str| s.current_world().vars[name].clone();
    assert_eq!(vars(&s, "hits"), gamecraft_world::VarValue::Number(1.0));
    // The trigger's repair ran in the tick of the event: the engine turns again, whole.
    assert_eq!(zone(&mut s, "Truck", "engine")["health"], 800.0);
    assert_eq!(state(&mut s, "Truck")["engine_runs"], true);
    // Recorded and replayed to the same hash.
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        ["sim.step", "sim.fire", "sim.step"],
        "the trigger's repair is not recorded: {commands:?}"
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

#[test]
fn a_repair_by_hand_is_recorded_and_replays() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    run(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Truck", "zone": "front_left"}),
    );
    step(&mut s, 1);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(commands, ["sim.step", "vehicle.repair", "sim.step"]);
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

/// A round that strikes a zone of a vehicle raises a burst there, as one that strikes anything
/// else that is nobody's body: until 2026-12-25 a hit with a zone raised none, whatever had it.
#[test]
fn a_hit_on_a_zone_of_a_vehicle_raises_a_burst() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 180, "pitch_deg": 0}),
    );
    let events = step(&mut s, 20);
    let hit = of(&events, "hit")
        .first()
        .copied()
        .cloned()
        .unwrap_or_else(|| panic!("the vehicle is struck: {events:?}"));
    assert_eq!(hit["zone"], "engine", "{hit}");
    let runs = run(&mut s, "query.particles", json!({}));
    let burst = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "impact")
        .unwrap_or_else(|| panic!("no burst of {hit}: {runs}"));
    for k in 0..3 {
        let (at, point) = (&burst["at"][k], &hit["point"][k]);
        assert!(
            (at.as_f64().unwrap() - point.as_f64().unwrap()).abs() < 1e-6,
            "{burst} for {hit}"
        );
    }
}
