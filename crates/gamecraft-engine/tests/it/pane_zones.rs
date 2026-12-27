//! A zone that is an opening in the wall of another (`docs/design/physics.md`, *Vehicle
//! damage*): `opens` is data of the zone (vehicle.add and vehicle.set take it, and the
//! document refuses by name an opening that opens nothing, itself, another opening or a
//! tyre), `vehicle.inspect` and `sim.state` show it, the wall is never renamed or taken away
//! from under an opening while the world plays, a round through the windscreen pays the
//! windscreen and names it and then the zone it is in, and a kept world keeps `opens`.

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
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

/// The cab: 2 m wide, 0.9 m high and 2 m long, its front wall at z = -1.1, of 17 mm of steel
/// with a crew; called `name`.
fn cab_named(name: &str) -> Value {
    json!({"name": name, "box": {"at": [0.0, 0.55, -0.1], "size": [2.0, 0.9, 2.0]},
           "part": "crew", "armour_mm": 17.0, "health": 400.0})
}

fn cab() -> Value {
    cab_named("cab")
}

/// The windscreen: 17 mm of glass, 1 m by 0.4 m, flush in the cab's front wall, called `name`,
/// opening `opens`.
fn pane_named(name: &str, opens: Option<&str>) -> Value {
    let mut zone = json!({"name": name, "box": {"at": [0.0, 0.7, -1.1 + 0.017 / 2.0],
                               "size": [1.0, 0.4, 0.017]},
                          "armour_mm": 17.0, "health": 100.0});
    if let Some(opens) = opens {
        zone["opens"] = json!(opens);
    }
    zone
}

fn pane(opens: Option<&str>) -> Value {
    pane_named("windscreen", opens)
}

/// The car of `entity.add`: at (0, 100), on its wheels, with `zones` and no seats.
fn car(zones: Value) -> Value {
    json!({"name": "Car", "at": [0, 100], "offset_m": 0.65, "components": [
        {"type": "shape", "kind": "box", "size": [2.3, 1.0, 4.8]},
        {"type": "body"},
        {"type": "vehicle", "wheels": wheels(), "seats": [], "zones": zones, "drag": 40}
    ]})
}

/// A heavy machine gun's ball round on a post, its card 25 mm of armour at 800 m/s: it goes
/// through 17 mm and not through 34. It goes `height` metres up from where it stands.
fn gun(height: f64) -> Value {
    json!({"type": "launcher", "muzzle_velocity_mps": 800, "mass_kg": 0.04,
         "ballistic_coefficient": 500, "damage_per_joule": 0.1, "muzzle_height_m": height,
         "penetration_mm": 25, "penetration_ref_mps": 800, "sound_range_m": 0})
}

/// The world height of a round over the middle of the windscreen, the car settled on its
/// springs (some 8 cm below where the document puts it).
const PANE_ROUND_Y: f64 = 0.65 - 0.08 + 0.7;

/// A flat world with the car of `zones` and a gun 20 m ahead of it, firing over the middle of
/// its front wall; before the simulation.
fn world(zones: Value) -> Session {
    let mut s = Session::new(World::new("pane-zones", 11));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run("entity.add", car(zones));
    run(
        "entity.add",
        json!({"name": "Front", "at": [0, 80], "components": [gun(PANE_ROUND_Y)]}),
    );
    s
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// Fires one round from the gun `name` along `yaw` and steps until no round flies: the events.
fn shoot(s: &mut Session, name: &str, yaw: f64) -> Vec<Value> {
    let id = run(s, "entity.get", json!({"id": name}))["id"]
        .as_u64()
        .unwrap();
    run(
        s,
        "sim.fire",
        json!({"entity": id, "yaw_deg": yaw, "pitch_deg": 0}),
    );
    let mut events = Vec::new();
    for steps in 0..660 {
        let r = run(s, "sim.step", json!({"ticks": 1}));
        events.extend(r["events"].as_array().cloned().unwrap_or_default());
        let flying = r["projectiles"].as_array().is_some_and(|p| !p.is_empty());
        if !flying && steps > 0 {
            break;
        }
    }
    events
}

/// The `vehicle_hit` events, as (zone, outcome, damage).
fn hits(events: &[Value]) -> Vec<(String, String, f64)> {
    events
        .iter()
        .filter(|e| e["event"] == "vehicle_hit")
        .map(|e| {
            (
                e["zone"].as_str().unwrap().to_owned(),
                e["outcome"].as_str().unwrap().to_owned(),
                e["damage"].as_f64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_zone_s_opens_is_data_and_its_faults_are_named() {
    let mut s = Session::new(World::new("data", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    // The windscreen in the cab's wall, whichever comes first: data of the zone, shown by
    // entity.get.
    for zones in [
        json!([cab(), pane(Some("cab"))]),
        json!([pane(Some("cab")), cab()]),
    ] {
        run(&mut s, "entity.add", car(zones));
        let shown = run(&mut s, "entity.get", json!({"id": "Car"}));
        let zones = shown["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "vehicle")
            .map(|v| v["zones"].clone())
            .unwrap();
        let pane = zones
            .as_array()
            .unwrap()
            .iter()
            .position(|z| z["name"] == "windscreen")
            .unwrap();
        assert_eq!(zones[pane]["opens"], json!("cab"), "{zones}");
        for (index, zone) in zones.as_array().unwrap().iter().enumerate() {
            if index != pane {
                assert!(zone.get("opens").is_none(), "{zones}");
            }
        }
        run(&mut s, "entity.remove", json!({"id": "Car"}));
    }
    // vehicle.add takes it too.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Truck", "at": [10, 100], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [2.3, 1.0, 4.8]}, {"type": "body"}
        ]}),
    );
    run(
        &mut s,
        "vehicle.add",
        json!({"entity": "Truck", "wheels": wheels(), "zones": [cab(), pane(Some("cab"))]}),
    );
    let shown = run(&mut s, "entity.get", json!({"id": "Truck"}));
    let zones = shown["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .map(|v| v["zones"].clone())
        .unwrap();
    assert_eq!(zones[1]["opens"], json!("cab"), "{zones}");
    run(&mut s, "entity.remove", json!({"id": "Truck"}));

    // A zone it opens that is not there, with the names that are.
    refuse(
        &mut s,
        "entity.add",
        car(json!([cab(), pane(Some("bonnet"))])),
        &["zones[1].opens", "\"bonnet\"", "\"cab\""],
    );
    // Itself.
    refuse(
        &mut s,
        "entity.add",
        car(json!([cab(), pane(Some("windscreen"))])),
        &["zones[1].opens", "another zone"],
    );
    // A chain: a pane in a pane.
    refuse(
        &mut s,
        "entity.add",
        car(json!([
            cab(),
            pane(Some("cab")),
            pane_named("slit", Some("windscreen"))
        ])),
        &["zones[2].opens", "\"windscreen\"", "itself an opening"],
    );
    // A tyre is no opening, and no wall.
    refuse(
        &mut s,
        "entity.add",
        car(json!([cab(), {"name": "fl", "wheel": 0, "opens": "cab"}])),
        &["zones[1].opens", "tyre"],
    );
    refuse(
        &mut s,
        "entity.add",
        car(json!([{"name": "fl", "wheel": 0}, pane(Some("fl"))])),
        &["zones[1].opens", "tyre"],
    );
    // Not a name.
    refuse(
        &mut s,
        "entity.add",
        car(json!([cab(), pane(Some("Cab"))])),
        &["zones[1].opens"],
    );
    // A field that is not a zone's: entity.add reads the component itself, and the name of
    // the field is said with the nearest real one among the valid ones.
    let mut typo = pane(None);
    typo["openss"] = json!("cab");
    refuse(
        &mut s,
        "entity.add",
        car(json!([cab(), typo])),
        &["components[2]", "openss", "unknown field", "`opens`"],
    );
}

#[test]
fn while_playing_the_inspections_say_opens_and_the_wall_stays_under_the_opening() {
    let mut s = world(json!([cab(), pane(Some("cab"))]));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // The inspections: `opens` where it is set, and nothing where it is not.
    let shown = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    assert_eq!(
        shown["zones"][1]["opens"],
        json!("cab"),
        "{}",
        shown["zones"]
    );
    assert!(
        shown["zones"][0].get("opens").is_none(),
        "{}",
        shown["zones"]
    );
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["vehicles"][0]["zones"][1]["opens"],
        json!("cab"),
        "{state}"
    );
    assert!(
        state["vehicles"][0]["zones"][0].get("opens").is_none(),
        "{state}"
    );
    // The wall cannot be renamed or taken away from under the windscreen while the world
    // plays; taking the whole list away takes the opening with it.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "zones": [cab_named("cabin"), pane(Some("cab"))]}),
        &["zones[1].opens", "\"cab\"", "\"cabin\""],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "zones": [pane(Some("cab"))]}),
        &["zones[0].opens", "\"cab\""],
    );
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "zones": null}),
    );
    assert_eq!(
        run(&mut s, "vehicle.inspect", json!({"entity": "Car"}))["zones"],
        Value::Null
    );
    run(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "zones": [cab(), pane(Some("cab"))]}),
    );
    // The windscreen is paid and named first, and then the cab, crossed for nothing: before,
    // the round paid the cab's 17 mm too, 34 in all, and stopped where it should be inside.
    let events = shoot(&mut s, "Front", 180.0);
    let hits = hits(&events);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0].0, "windscreen");
    assert_eq!(hits[0].1, "through");
    assert!(hits[0].2 > 800.0 && hits[0].2 < 950.0, "{}", hits[0].2);
    assert_eq!(hits[1].0, "cab");
    assert_eq!(hits[1].1, "through");
    assert_eq!(hits[1].2, 0.0, "no wall paid twice");
    if let Some(end) = events.iter().find(|e| e["event"] == "hit") {
        assert!(
            end["target"].is_null(),
            "the round went on through the cab and off: {end}"
        );
    }
    // Shot out: said once, and the reading shows it.
    let disabled: Vec<&Value> = events
        .iter()
        .filter(|e| e["event"] == "vehicle_disabled")
        .collect();
    assert_eq!(disabled.len(), 1, "{disabled:?}");
    assert_eq!(disabled[0]["zone"], "windscreen");
    let shown = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    assert_eq!(shown["zones"][1]["health"], 0.0, "{}", shown["zones"]);
    assert_eq!(
        shown["zones"][1]["opens"],
        json!("cab"),
        "{}",
        shown["zones"]
    );
    assert_eq!(shown["zones"][0]["health"], 400.0, "{}", shown["zones"]);
    // A repair's zones say it too.
    let repaired = run(
        &mut s,
        "vehicle.repair",
        json!({"entity": "Car", "zone": "windscreen"}),
    );
    assert_eq!(repaired["zones"][1]["opens"], json!("cab"), "{repaired}");
    assert_eq!(repaired["zones"][1]["health"], 100.0, "{repaired}");
    // Kept: the document still says what the windscreen opens, and the text round-trips.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"opens\": \"cab\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
}
