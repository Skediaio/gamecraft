//! The wear of a vehicle's zones (`docs/design/physics.md`, *Vehicle damage*, *Partial
//! damage*): the curve of an engine's torque, a tyre's puncture and what a kept run leaves of
//! a zone are data of the vehicle (vehicle.add and vehicle.set take them, the document refuses
//! hostile values by name); `vehicle.inspect` and `sim.state` show the share of the torque an
//! engine has left and a tyre's pressure; `vehicle.repair` mends them; and `sim.stop` with
//! `keep` writes what the run left into the document, where a new start reads it.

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

const ENGINE_HEALTH: f64 = 4000.0;
const LEAK_KPA_PER_S: f64 = 20.0;

/// The truck's wheels, each with a tyre of the default pressure.
fn wheels() -> Value {
    json!([
        {"position": [-0.9, 0.41, -1.65], "radius_m": 0.47, "suspension_m": 0.35, "steer": true, "tyre_pressure_kpa": 220},
        {"position": [0.9, 0.41, -1.65], "radius_m": 0.47, "suspension_m": 0.35, "steer": true, "tyre_pressure_kpa": 220},
        {"position": [-0.9, 0.41, 1.65], "radius_m": 0.47, "suspension_m": 0.35, "drive": true, "tyre_pressure_kpa": 220},
        {"position": [0.9, 0.41, 1.65], "radius_m": 0.47, "suspension_m": 0.35, "drive": true, "tyre_pressure_kpa": 220}
    ])
}

/// The zones of a generic heavy four-by-four with wear: each wheel's tyre (1000), the front
/// left one puncturing below 90 % of its health at 20 kPa/s; the engine in front (10 mm of
/// armour, 4000) whose torque falls with its health; the tank behind on the left (6 mm, 300,
/// 95 litres, leaking 0.2 l/s).
fn zones() -> Value {
    json!([
        {"name": "front_left", "wheel": 0, "puncture_below": 0.9, "leak_kpa_per_s": 20.0, "health": 1000},
        {"name": "front_right", "wheel": 1, "health": 1000},
        {"name": "rear_left", "wheel": 2, "health": 1000},
        {"name": "rear_right", "wheel": 3, "health": 1000},
        {"name": "engine", "box": {"at": [0.0, 0.5, -1.85], "size": [1.6, 0.8, 1.0]},
         "part": "engine", "armour_mm": 10.0, "health": 4000.0,
         "torque_at_health": [[0.5, 0.6], [0.0, 0.0]]},
        {"name": "tank", "box": {"at": [-0.65, 0.4, 1.7], "size": [0.8, 0.6, 0.9]},
         "part": "fuel", "armour_mm": 6.0, "health": 300.0, "capacity_l": 95.0, "leak_l_per_s": 0.2}
    ])
}

/// A heavy machine gun's ball round on a post: 40 g at 820 m/s, its card 20 mm of armour at
/// 800 m/s, 0.1 of a zone's health for every joule it arrives with.
fn heavy(name: &str, at: [f64; 2], muzzle_height_m: f64) -> Value {
    json!({"name": name, "at": at, "components": [
        {"type": "launcher", "muzzle_velocity_mps": 820, "mass_kg": 0.04,
         "ballistic_coefficient": 500, "damage_per_joule": 0.1, "muzzle_height_m": muzzle_height_m,
         "penetration_mm": 20, "penetration_ref_mps": 800, "sound_range_m": 0}]})
}

/// A pistol-class round on a post: 8 g at 360 m/s, its card 10 mm at 360 m/s.
fn pistol() -> Value {
    json!({"name": "Pistol", "at": [-0.9, -6], "components": [
        {"type": "launcher", "muzzle_velocity_mps": 360, "mass_kg": 0.008,
         "ballistic_coefficient": 70, "damage_per_joule": 1.0, "muzzle_height_m": 0.47,
         "penetration_mm": 10, "penetration_ref_mps": 360, "sound_range_m": 0}]})
}

/// A flat world with the zoned truck at the origin and the guns: a heavy gun 100 m before
/// it, a pistol 6 m before its left wheels and a heavy gun 100 m behind it, before the
/// simulation.
fn world() -> Session {
    let mut s = Session::new(World::new("wear", 11));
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
    run("entity.add", heavy("Heavy", [0.0, -100.0], 1.0));
    run("entity.add", pistol());
    // The tank's centre stands 0.81 m up; the round drops a little over 100 m.
    run("entity.add", heavy("Back", [-0.65, 100.0], 0.8));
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

/// The vehicle as `vehicle.inspect` shows it.
fn inspect(s: &mut Session, vehicle: &str) -> Value {
    run(s, "vehicle.inspect", json!({"entity": vehicle}))
}

/// The zone `zone` of the shown vehicle.
fn zone<'z>(shown: &'z Value, zone: &str) -> &'z Value {
    shown["zones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|z| z["name"] == zone)
        .unwrap_or_else(|| panic!("no zone {zone}: {shown}"))
}

fn step(s: &mut Session, ticks: u64) -> Vec<Value> {
    let r = run(s, "sim.step", json!({"ticks": ticks}));
    r["events"].as_array().cloned().unwrap_or_default()
}

/// Fires `gun` along `yaw` and steps `ticks`: more than its round's flight takes (a fifth
/// of a second at 100 m, a tick at 6 m), every event of it.
fn shoot(s: &mut Session, gun: &str, yaw: f64) -> Vec<Value> {
    run(
        s,
        "sim.fire",
        json!({"entity": gun, "yaw_deg": yaw, "pitch_deg": 0}),
    );
    step(s, 20)
}

/// The zone a shot reached first.
fn hit_zone(events: &[Value]) -> String {
    of(events, "vehicle_hit")[0]["zone"]
        .as_str()
        .unwrap_or_else(|| panic!("no vehicle_hit: {events:?}"))
        .to_owned()
}

fn of<'e>(events: &'e [Value], name: &str) -> Vec<&'e Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

/// The share of the engine's torque its curve leaves it at `share` of its whole health: the
/// truck's curve in closed form.
fn curve(share: f64) -> f64 {
    if share >= 0.5 {
        0.6 + (share - 0.5) * (0.4 / 0.5)
    } else {
        share * (0.6 / 0.5)
    }
}

#[test]
fn the_wear_of_a_zone_is_data_and_hostile_values_are_refused_by_name() {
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
    let bare = json!([{"position": [0.8, 0, -1.3]}]);
    let engine = |extra: Value| {
        let mut zone = json!({"name": "engine", "box": {"at": [0, 0.5, -1], "size": [1, 0.5, 1]},
            "part": "engine", "health": 800});
        for (key, value) in extra.as_object().unwrap() {
            zone[key] = value.clone();
        }
        zone
    };
    // A field that is not a zone's, with the nearest.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [engine(json!({"torque_curve": [[0.5, 0.6]]}))]}),
        &["`zones[0].torque_curve` is not a field of a zone: a zone has name, wheel, box, node"],
    );
    // Of the wrong shape, naming the zone and the field.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [engine(json!({"torque_at_health": "wilted"}))]}),
        &["`zones[0].torque_at_health` must be an array, got a string"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [engine(json!({"torque_at_health": [[0.5]]}))]}),
        &["zones[0].torque_at_health"],
    );
    // The document's check: a curve on a zone that is no engine, a health now past the
    // health, a pressure where no tyre punctures, fuel where there is no tank.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [
            {"name": "gearbox", "box": {"at": [0, 0.5, 0], "size": [1, 0.5, 1]},
             "torque_at_health": [[0.5, 0.6]]}]}),
        &[
            "vehicle.zones[0].torque_at_health is set",
            "only the torque of an engine falls with its health",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [engine(json!({"health_now": 800.5}))]}),
        &[
            "vehicle.zones[0].health_now is 800.5; it must be a finite number from 0 to the zone's health of 800",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [
            {"name": "spare", "wheel": 0, "tyre_pressure_kpa": 150.0}]}),
        &[
            "vehicle.zones[0].tyre_pressure_kpa is 150",
            "only a tyre that can puncture has a pressure of its own",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [engine(json!({"fuel_l": 1.0}))]}),
        &[
            "vehicle.zones[0].fuel_l is 1",
            "only the tank of a fuel zone holds fuel",
        ],
    );
    // A puncture is a threshold with a rate, on a wheel that has a tyre.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [{"name": "spare", "wheel": 0, "puncture_below": 0.8}]}),
        &[
            "vehicle.zones[0].puncture_below is 0.8",
            "`leak_kpa_per_s` names",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": bare, "zones": [{"name": "spare", "wheel": 0, "leak_kpa_per_s": 20.0}]}),
        &[
            "vehicle.zones[0].leak_kpa_per_s is 20",
            "has no tyre to lose air",
        ],
    );
    // Given well: shown as the document writes them, the curve by rising health, and the
    // zones with what a kept run leaves.
    let r = run(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": [
            {"position": [-0.8, 0, -1.3], "tyre_pressure_kpa": 220},
            {"position": [0.8, 0, -1.3], "tyre_pressure_kpa": 220}
        ], "zones": [
            {"name": "front_left", "wheel": 0, "health": 1000, "puncture_below": 0.8,
             "leak_kpa_per_s": 20.0, "health_now": 480.0, "tyre_pressure_kpa": 150.0},
            engine(json!({"torque_at_health": [[0.5, 0.6], [0.0, 0.0]], "health_now": 320.0})),
            {"name": "tank", "box": {"at": [-0.5, 0.5, 1.4], "size": [0.8, 0.6, 0.8]},
             "part": "fuel", "capacity_l": 95.0, "health_now": 0.0, "fuel_l": 47.5}
        ]}),
    );
    assert_eq!(
        r["vehicle"]["zones"],
        json!([
            {"name": "front_left", "wheel": 0, "health": 1000.0, "puncture_below": 0.8,
             "leak_kpa_per_s": 20.0, "health_now": 480.0, "tyre_pressure_kpa": 150.0},
            {"name": "engine", "box": {"at": [0.0, 0.5, -1.0], "size": [1.0, 0.5, 1.0]}, "part": "engine",
             "health": 800.0, "torque_at_health": [[0.0, 0.0], [0.5, 0.6]], "health_now": 320.0},
            {"name": "tank", "box": {"at": [-0.5, 0.5, 1.4], "size": [0.8, 0.6, 0.8]}, "part": "fuel",
             "capacity_l": 95.0, "health_now": 0.0, "fuel_l": 47.5}
        ]),
        "{}",
        r["vehicle"]["zones"]
    );
    // A set that gives a zone another `health_now` than the document says is the same list
    // otherwise: whole again where the field is left out.
    let r = run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Truck", "zones": [
            {"name": "front_left", "wheel": 0, "puncture_below": 0.8, "leak_kpa_per_s": 20.0}
        ]}),
    );
    assert_eq!(r["vehicle"]["zones"][0]["health_now"], Value::Null);
}

#[test]
fn a_hurt_engine_shows_the_torque_it_has_left_and_a_punctured_tyre_its_air() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    // Whole: the whole torque, and the air the tyres start with.
    let whole = inspect(&mut s, "Truck");
    assert_eq!(zone(&whole, "engine")["torque"], 1.0);
    assert_eq!(zone(&whole, "engine")["tyre_pressure_kpa"], Value::Null);
    assert_eq!(zone(&whole, "front_left")["tyre_pressure_kpa"], 220.0);
    assert_eq!(zone(&whole, "front_left")["wheel"], 0);
    assert_eq!(zone(&whole, "front_left")["part"], "wheel");
    assert_eq!(zone(&whole, "front_left")["flat"], false);
    assert_eq!(whole["wheels"][0]["tyre_pressure_kpa"], 220.0);
    // A heavy round leaves the engine at some 2700 of 4000: the curve says what it has left.
    let events = shoot(&mut s, "Heavy", 180.0);
    let hits = of(&events, "vehicle_hit");
    assert_eq!(hits.len(), 1, "{events:?}");
    assert_eq!(hits[0]["zone"], "engine");
    assert!(of(&events, "vehicle_disabled").is_empty(), "{events:?}");
    let hurt = inspect(&mut s, "Truck");
    let health = zone(&hurt, "engine")["health"].as_f64().unwrap();
    let share = health / ENGINE_HEALTH;
    assert!(share > 0.6 && share < 0.8, "{share}");
    let torque = zone(&hurt, "engine")["torque"].as_f64().unwrap();
    assert!(
        (torque - curve(share)).abs() < 1e-12,
        "{torque} against {}",
        curve(share)
    );
    assert_eq!(hurt["engine_runs"], true);
    // The same in `sim.state`.
    let listed = state(&mut s, "Truck");
    assert_eq!(listed["zones"][4]["torque"], hurt["zones"][4]["torque"]);
    assert_eq!(listed["zones"][4]["health"], hurt["zones"][4]["health"]);

    // A pistol round through the front-left tyre: below 90 % of its health, it loses air
    // from the tick it was hit: at most 20 ticks of it by the next reading.
    let events = shoot(&mut s, "Pistol", 180.0);
    assert_eq!(hit_zone(&events), "front_left");
    let leaking = inspect(&mut s, "Truck");
    let tyre = zone(&leaking, "front_left");
    assert!(tyre["health"].as_f64().unwrap() < 800.0, "{tyre}");
    assert_eq!(tyre["flat"], false, "hurt, with its air in");
    let start = tyre["tyre_pressure_kpa"].as_f64().unwrap();
    assert!(
        start < 220.0 && start > 220.0 - LEAK_KPA_PER_S * 21.0 / 60.0,
        "{start}"
    );
    assert_eq!(
        leaking["wheels"][0]["tyre_pressure_kpa"],
        tyre["tyre_pressure_kpa"]
    );
    // A second: 20 kilopascals gone, in the zone and on the wheel.
    step(&mut s, 60);
    let after = inspect(&mut s, "Truck");
    let pressure = zone(&after, "front_left")["tyre_pressure_kpa"]
        .as_f64()
        .unwrap();
    assert!(
        (start - pressure - LEAK_KPA_PER_S).abs() < 1e-9,
        "{start} to {pressure}"
    );
    assert_eq!(after["wheels"][0]["tyre_pressure_kpa"], pressure);
    assert_eq!(
        zone(&after, "front_right")["tyre_pressure_kpa"],
        Value::Null
    );
    // Eleven seconds more: no air, flat, and the engine still turns.
    step(&mut s, 660);
    let flat = inspect(&mut s, "Truck");
    assert_eq!(zone(&flat, "front_left")["tyre_pressure_kpa"], 0.0);
    assert_eq!(zone(&flat, "front_left")["flat"], true);
    assert_eq!(flat["wheels"][0]["flat"], true);
    assert_eq!(flat["wheels"][0]["tyre_pressure_kpa"], 0.0);
    assert_eq!(flat["engine_runs"], true);
    assert_eq!(zone(&flat, "engine")["torque"], hurt["zones"][4]["torque"]);
    // Mending the tyre alone: whole and inflated; the engine as it was.
    let r = run(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Truck", "zone": "front_left"}),
    );
    assert_eq!(r["repaired"], json!(["front_left"]));
    assert_eq!(zone(&r, "front_left")["tyre_pressure_kpa"], 220.0);
    assert_eq!(zone(&r, "front_left")["health"], 1000.0);
    assert_eq!(zone(&r, "front_left")["flat"], false);
    assert_eq!(r["zones"][4]["torque"], hurt["zones"][4]["torque"]);
    let whole = inspect(&mut s, "Truck");
    assert_eq!(whole["wheels"][0]["flat"], false);
    assert_eq!(
        whole["wheels"][0]["tyre_pressure_kpa"], 220.0,
        "inflated as it is read"
    );
    // Every zone: the engine's whole torque again.
    let r = run(&mut s, "vehicle.repair", json!({"entity": "Truck"}));
    assert_eq!(r["repaired"].as_array().unwrap().len(), 6);
    assert_eq!(zone(&r, "engine")["torque"], 1.0);
    assert_eq!(zone(&r, "engine")["health"], ENGINE_HEALTH);
}

#[test]
fn a_kept_run_writes_what_the_zones_lost_and_a_new_start_reads_it() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    for (gun, yaw, reached) in [
        ("Heavy", 180.0, "engine"),
        ("Pistol", 180.0, "front_left"),
        ("Back", 0.0, "tank"),
    ] {
        let events = shoot(&mut s, gun, yaw);
        assert_eq!(hit_zone(&events), reached, "{gun}: {events:?}");
    }
    step(&mut s, 60);
    let left = inspect(&mut s, "Truck");
    let engine = zone(&left, "engine")["health"].as_f64().unwrap();
    let pressure = zone(&left, "front_left")["tyre_pressure_kpa"]
        .as_f64()
        .unwrap();
    let (fuel, gone) = (
        zone(&left, "tank")["fuel_l"].as_f64().unwrap(),
        zone(&left, "tank")["leaked_l"].as_f64().unwrap(),
    );
    assert!(engine < 0.8 * ENGINE_HEALTH && pressure < 200.0 && pressure > 20.0);
    assert!(gone > 0.0 && fuel < 95.0, "{fuel} {gone}");
    assert_eq!(zone(&left, "tank")["health"], 0.0);

    // Kept: the document says what the run left, each the number the simulation read.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let shown = run(&mut s, "entity.get", json!({"id": "Truck"}));
    let text = shown.to_string();
    let (health_now, pressure_now, fuel_now) = (
        format!("\"health_now\":{engine}"),
        format!("\"tyre_pressure_kpa\":{pressure}"),
        format!("\"fuel_l\":{fuel}"),
    );
    assert!(text.contains(&health_now), "{text}");
    assert!(text.contains(&pressure_now), "{text}");
    assert!(text.contains(&fuel_now), "{text}");
    assert!(text.contains("\"name\":\"tank\"") && text.contains("\"health_now\":0.0"));
    // A new start reads it: the same zones, to the number, and the leak and the tank go on
    // from there.
    run(&mut s, "sim.start", json!({}));
    let again = inspect(&mut s, "Truck");
    assert_eq!(zone(&again, "engine")["health"], engine);
    assert_eq!(
        zone(&again, "engine")["torque"],
        zone(&left, "engine")["torque"]
    );
    assert_eq!(zone(&again, "front_left")["tyre_pressure_kpa"], pressure);
    assert_eq!(
        again["wheels"][0]["tyre_pressure_kpa"], pressure,
        "its tyre is the softer one before the first step"
    );
    assert_eq!(zone(&again, "tank")["fuel_l"], fuel);
    assert_eq!(zone(&again, "tank")["health"], 0.0);
    step(&mut s, 60);
    let going = inspect(&mut s, "Truck");
    let lost = pressure
        - zone(&going, "front_left")["tyre_pressure_kpa"]
            .as_f64()
            .unwrap();
    assert!((lost - LEAK_KPA_PER_S).abs() < 1e-9, "{lost}");
    assert!(zone(&going, "tank")["fuel_l"].as_f64().unwrap() < fuel);

    // A set while playing that says else of a zone's `health_now`: heard from the next step.
    let zones = shown["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap()["zones"]
        .clone();
    let mut said = zones.clone();
    said[4]["health_now"] = json!(1000.0);
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Truck", "zones": said}),
    );
    let heard = inspect(&mut s, "Truck");
    assert_eq!(zone(&heard, "engine")["health"], 1000.0);
    assert_eq!(zone(&heard, "engine")["torque"], curve(0.25));
    assert_eq!(
        zone(&heard, "front_left")["tyre_pressure_kpa"],
        zone(&going, "front_left")["tyre_pressure_kpa"],
        "the rest is the run's"
    );
    // Mended and kept: nothing of the wear is left in the document.
    run(&mut s, "vehicle.repair", json!({"entity": "Truck"}));
    run(&mut s, "sim.stop", json!({"keep": true}));
    let shown = run(&mut s, "entity.get", json!({"id": "Truck"}));
    let text = shown.to_string();
    assert!(
        !text.contains(&health_now) && !text.contains(&pressure_now),
        "{text}"
    );
    assert!(!text.contains("\"fuel_l\""), "{text}");
    assert!(text.contains("\"torque_at_health\"") && text.contains("\"leak_kpa_per_s\""));
}

#[test]
fn a_trigger_waits_for_a_tyre_that_runs_out_of_air_and_the_journal_replays() {
    let mut s = world();
    // The event is about the vehicle and nobody acts: its trigger has no `who`, and `$who`
    // has no value in what it does.
    let refused = s
        .run(
            "trigger.add",
            &json!({"id": "x", "when": {"event": "vehicle_tyre_flat", "who": "Gun"}, "do": []}),
        )
        .unwrap_err();
    assert!(
        refused.to_string().contains("unknown field `who`"),
        "{refused}"
    );
    let refused = s
        .run(
            "trigger.add",
            &json!({"id": "bad", "when": {"event": "vehicle_tyre_flat"},
                     "do": [{"command": "vehicle.repair", "params": {"entity": "$who"}}]}),
        )
        .unwrap_err();
    assert!(refused.to_string().contains("$who"), "{refused}");
    // A rule of the world counts them, once each time it happens, and a game master's
    // trigger mends the tyre the tick it is said.
    run(&mut s, "var.set", json!({"name": "flats", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "flat", "once": false, "when": {"event": "vehicle_tyre_flat", "target": "Truck"},
                "do": [{"command": "var.set", "params": {"name": "flats", "add": 1}}]}),
    );
    run(
        &mut s,
        "trigger.add",
        json!({"id": "mend", "once": false, "when": {"event": "vehicle_tyre_flat"},
                "do": [{"command": "vehicle.repair", "params": {"entity": "$target",
                                                                 "zone": "front_left"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 30);
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Pistol", "yaw_deg": 180, "pitch_deg": 0}),
    );
    // Tick by tick: the tick the round is booked, the tick the tyre is said, what the
    // triggers did in it and what the tyre reads in it; then long after.
    let (mut hit, mut said) = (None, None);
    let (mut fired, mut mended) = (Vec::new(), Value::Null);
    let mut all = Vec::new();
    for _ in 0..760 {
        let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
        let events = answer["events"].as_array().cloned().unwrap_or_default();
        for event in &events {
            match event["event"].as_str().unwrap_or("") {
                "vehicle_hit" if hit.is_none() => hit = Some(event["tick"].as_u64().unwrap()),
                "vehicle_tyre_flat" => {
                    said = Some(event.clone());
                    fired = answer["fired"].as_array().cloned().unwrap_or_default();
                    let shown = inspect(&mut s, "Truck");
                    mended = zone(&shown, "front_left").clone();
                }
                _ => {}
            }
        }
        all.extend(events);
    }
    let hit = hit.expect("the round reached the tyre");
    let said = said.expect("a vehicle_tyre_flat");
    // The closed form: 220 kilopascals at 20 a second is 660 ticks after the leak began,
    // which is the tick after the round was booked; said once in all that time.
    assert_eq!(said["tick"], json!(hit + 660), "{said}");
    assert_eq!(
        said,
        json!({"tick": hit + 660, "event": "vehicle_tyre_flat",
                            "target": run(&mut s, "entity.get", json!({"id": "Truck"}))["id"],
                            "zone": "front_left", "wheel": 0})
    );
    assert_eq!(of(&all, "vehicle_tyre_flat").len(), 1, "{all:?}");
    // Both triggers ran in that tick, and the tyre reads whole and inflated in it.
    let ran: Vec<&str> = fired
        .iter()
        .filter(|f| f["ok"] == true)
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    assert_eq!(ran, ["flat", "mend"], "{fired:?}");
    assert_eq!(mended["health"], 1000.0);
    assert_eq!(mended["tyre_pressure_kpa"], 220.0);
    assert_eq!(mended["flat"], false);
    let vars = |s: &Session, name: &str| s.current_world().vars[name].clone();
    assert_eq!(vars(&s, "flats"), gamecraft_world::VarValue::Number(1.0));
    // Mended, it holds: nothing more is said, and the tyre is whole long after.
    let whole = inspect(&mut s, "Truck");
    assert_eq!(zone(&whole, "front_left")["tyre_pressure_kpa"], 220.0);
    assert_eq!(zone(&whole, "front_left")["flat"], false);
    // Recorded and replayed to the same hash; the replay says it again: its rule ran
    // and its game master mended.
    let journal = s.journal().expect("a journal while playing");
    let mut replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
    assert_eq!(
        vars(&replay.session, "flats"),
        gamecraft_world::VarValue::Number(1.0)
    );
    let replayed = run(
        &mut replay.session,
        "vehicle.inspect",
        json!({"entity": "Truck"}),
    );
    assert_eq!(zone(&replayed, "front_left")["health"], 1000.0);
    assert_eq!(zone(&replayed, "front_left")["tyre_pressure_kpa"], 220.0);
}
