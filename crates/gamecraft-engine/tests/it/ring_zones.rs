//! A hit zone under a mount's node (`docs/design/physics.md`, *Vehicle damage*): `on` is data
//! of the zone (vehicle.add takes it, the document refuses by name what hangs under nothing),
//! `vehicle.inspect` and `sim.state` show it, a mount is never taken away from under a zone
//! while the world plays, a round meets the shield where the mount turned it, and a kept
//! world keeps `on`.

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

/// The mount of the gunner's seat: a ring and a cradle node, the trunnion over the roof, the
/// muzzle ahead of it, a launcher without spread; the ring goes round.
fn ring(nodes: Option<(&str, &str)>) -> Value {
    let (ring, cradle) = nodes.unwrap_or(("ring", "cradle"));
    json!({
        "ring": ring, "cradle": cradle,
        "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
        "launcher": {"muzzle_velocity_mps": 800, "ballistic_coefficient": 199.6,
                     "dispersion_mrad": 0, "magazine": 100}
    })
}

/// The seats of the car: a driver's and a gunner's, the gunner's with the mount `mount`
/// (null: none); `second` adds a loader's seat with a mount of its own.
fn seats(mount: Option<Value>, second: Option<Value>) -> Value {
    let mut gunner = json!({"id": "gunner", "role": "gunner", "position": [0.4, 0.1, 0.2],
                            "exit": [1.6, 0.0, 0.2]});
    if let Some(mount) = mount {
        gunner["mount"] = mount;
    }
    let mut seats = vec![
        json!({"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]}),
        gunner,
    ];
    if let Some(mount) = second {
        seats.push(
            json!({"id": "loader", "role": "gunner", "position": [-0.4, 0.1, 0.2],
                          "exit": [-1.6, 0.0, 0.2], "mount": mount}),
        );
    }
    Value::Array(seats)
}

/// The shield: a plate ahead of the ring's axis, 50 mm on its front face, under `on`'s node
/// where `on` says one.
fn shield(on: Option<&str>) -> Value {
    let mut zone = json!({"name": "shield", "box": {"at": [0.0, 1.25, -0.75], "size": [1.0, 0.6, 0.04]},
                          "faces_mm": {"front": 50.0}, "health": 5000.0});
    if let Some(on) = on {
        zone["on"] = json!(on);
    }
    zone
}

/// The engine of the hull: it does not turn.
fn engine() -> Value {
    json!({"name": "engine", "box": {"at": [0.0, 0.3, -1.85], "size": [1.6, 0.6, 1.0]},
           "part": "engine", "armour_mm": 10.0, "health": 800.0})
}

/// The car of `entity.add`: at (0, 100), on its wheels, with `seats` and `zones`.
fn car(seats: Value, zones: Value) -> Value {
    json!({"name": "Car", "at": [0, 100], "offset_m": 0.65, "components": [
        {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
        {"type": "body"},
        {"type": "vehicle", "wheels": wheels(), "seats": seats, "zones": zones, "drag": 40}
    ]})
}

/// A heavy machine gun's ball round on a post, its card 20 mm of armour at 800 m/s, going
/// `height` metres up from where it stands and hurting a zone hardly at all.
fn gun(height: f64) -> Value {
    json!({"type": "launcher", "muzzle_velocity_mps": 820, "mass_kg": 0.04,
        "ballistic_coefficient": 500, "damage_per_joule": 0.001, "muzzle_height_m": height,
        "penetration_mm": 20, "penetration_ref_mps": 800, "sound_range_m": 0})
}

/// The world height of a round over the middle of the shield.
const SHIELD_ROUND_Y: f64 = 1.9;

/// A flat world with the car, the gunner beside its door, a gun 20 m ahead of the car and one
/// 20 m behind it, both firing along the car's length over the shield; before the simulation.
fn world(seats: Value, zones: Value) -> Session {
    let mut s = Session::new(World::new("ring-zones", 11));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run("entity.add", car(seats, zones));
    run(
        "entity.add",
        json!({"name": "Gunner", "at": [1.6, 100.2], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Front", "at": [-0.3, 80], "components": [gun(SHIELD_ROUND_Y)]}),
    );
    run(
        "entity.add",
        json!({"name": "Behind", "at": [-0.3, 120], "components": [gun(SHIELD_ROUND_Y)]}),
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

/// The `vehicle_hit` events.
fn hits(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|e| e["event"] == "vehicle_hit")
        .collect()
}

#[test]
fn a_zone_under_a_mount_s_node_is_data_and_its_faults_are_named() {
    let mut s = Session::new(World::new("data", 7));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    // Under the ring or under the cradle: data of the zone, shown by entity.get.
    for on in ["ring", "cradle"] {
        run(
            &mut s,
            "entity.add",
            car(
                seats(Some(ring(None)), None),
                json!([shield(Some(on)), engine()]),
            ),
        );
        let shown = run(&mut s, "entity.get", json!({"id": "Car"}));
        let zones = shown["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "vehicle")
            .map(|v| v["zones"].clone())
            .unwrap();
        assert_eq!(zones[0]["on"], json!(on), "{zones}");
        assert!(zones[1].get("on").is_none(), "{zones}");
        run(&mut s, "entity.remove", json!({"id": "Car"}));
    }
    // A node no mount names, with the nodes the mounts name and the seat.
    refuse(
        &mut s,
        "entity.add",
        car(
            seats(Some(ring(None)), None),
            json!([shield(Some("turret"))]),
        ),
        &[
            "zones[0].on",
            "\"turret\"",
            "\"ring\"",
            "\"cradle\"",
            "gunner",
        ],
    );
    // No seat with a mount.
    refuse(
        &mut s,
        "entity.add",
        car(seats(None, None), json!([shield(Some("ring"))])),
        &["zones[0].on", "no seat with a mount"],
    );
    // A tyre hangs under nothing.
    refuse(
        &mut s,
        "entity.add",
        car(
            seats(Some(ring(None)), None),
            json!([{"name": "fl", "wheel": 0, "on": "ring"}]),
        ),
        &["zones[0].on", "tyre"],
    );
    // Two seats' mounts with the same node: the zone cannot say which.
    refuse(
        &mut s,
        "entity.add",
        car(
            seats(Some(ring(None)), Some(ring(None))),
            json!([shield(Some("ring"))]),
        ),
        &["zones[0].on", "\"gunner\"", "\"loader\"", "two seats"],
    );
    // Each mount with its own node names: found.
    run(
        &mut s,
        "entity.add",
        car(
            seats(Some(ring(None)), Some(ring(Some(("ring_b", "cradle_b"))))),
            json!([shield(Some("ring")), shield_b("cradle_b")]),
        ),
    );
}

/// A second shield, under `on`'s node.
fn shield_b(on: &str) -> Value {
    let mut zone = shield(Some(on));
    zone["name"] = json!("shield_b");
    zone
}

#[test]
fn while_playing_the_mount_stays_under_the_zone_and_the_inspections_say_on() {
    let mut s = world(
        seats(Some(ring(None)), None),
        json!([shield(Some("ring")), engine()]),
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    // The inspections: `on` where it is set, and nothing where it is not.
    let shown = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    assert_eq!(shown["zones"][0]["on"], json!("ring"), "{}", shown["zones"]);
    assert!(shown["zones"][1].get("on").is_none(), "{}", shown["zones"]);
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["vehicles"][0]["zones"][0]["on"],
        json!("ring"),
        "{state}"
    );
    assert!(
        state["vehicles"][0]["zones"][1].get("on").is_none(),
        "{state}"
    );
    // The mount cannot be taken from under the shield while the world plays.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "seats": [seats(None, None)[0].clone(), {
            "id": "gunner", "role": "gunner", "position": [0.4, 0.1, 0.2], "exit": [1.6, 0.0, 0.2]}]}),
        &["zones[0].on", "no seat with a mount"],
    );
    let mount =
        run(&mut s, "vehicle.inspect", json!({"entity": "Car"}))["seats"][1]["mount"].clone();
    assert!(mount.is_object(), "{mount}");
    // At rest the shield is ahead: the front gun's round stops in its thick face.
    let front = shoot(&mut s, "Front", 180.0);
    let front = hits(&front);
    assert_eq!(front.len(), 1, "{front:?}");
    assert_eq!(front[0]["zone"], json!("shield"));
    assert_eq!(front[0]["outcome"], json!("stops"));
    // The gunner sits and turns the ring half way: now the rear gun's round is stopped and
    // the front gun's goes through the plate's bare back.
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Gunner", "vehicle": "Car", "seat": "gunner"}),
    );
    run(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 180, "pitch_deg": 0}),
    );
    s.run("sim.step", &json!({"ticks": 400})).unwrap();
    let events = shoot(&mut s, "Behind", 0.0);
    let behind = hits(&events);
    assert_eq!(behind.len(), 1, "{behind:?}");
    assert_eq!(behind[0]["zone"], json!("shield"));
    assert_eq!(behind[0]["outcome"], json!("stops"));
    let events = shoot(&mut s, "Front", 180.0);
    let front = hits(&events);
    assert_eq!(front.len(), 1, "{front:?}");
    assert_eq!(front[0]["zone"], json!("shield"));
    assert_eq!(front[0]["outcome"], json!("through"));
    // Kept: the document still says where the shield hangs, and the text round-trips.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"on\": \"ring\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
}
