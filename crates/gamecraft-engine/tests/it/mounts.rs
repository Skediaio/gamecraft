//! The ring mount commands (`docs/design/physics.md`, *A ring mount*): the mount is data of
//! the seat (vehicle.add and vehicle.set take it, `component.list` documents it) and its
//! faults are refused, naming the field and the nearest valid value; a gunner's `sim.input`
//! turns the mount and fires it; `vehicle.aim` turns it for an agent and refuses what is
//! outside the limits and every other fault by name; `vehicle.inspect`, `sim.state` and
//! `query.aim` show and solve for it; and the journal replays it to the same hash.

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

/// The mount of the gunner's seat as a document writes it: a ring and a cradle node, the
/// trunnion over the roof, the muzzle a metre ahead, a launcher without spread, and the sector
/// `traverse` (null: the ring goes round).
fn ring(traverse: Value) -> Value {
    json!({
        "ring": "ring", "cradle": "cradle",
        "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
        "launcher": {"muzzle_velocity_mps": 800, "ballistic_coefficient": 199.6,
                     "dispersion_mrad": 0, "magazine": 100},
        "traverse": traverse
    })
}

/// The seats of the car: a driver's and a gunner's, the gunner's with the mount `mount`
/// (null: none).
fn seats(mount: Option<Value>) -> Value {
    let mut gunner = json!({"id": "gunner", "role": "gunner", "position": [0.4, 0.1, 0.2],
                            "exit": [1.6, 0.0, 0.2]});
    if let Some(mount) = mount {
        gunner["mount"] = mount;
    }
    json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]},
        gunner
    ])
}

/// A flat world with a car on its wheels at (0, 100), facing north, with a driver's seat and
/// a gunner's that has the mount `mount`; a character beside each seat; and `Target`, 100 m
/// ahead of the car.
fn car_world(mount: Option<Value>) -> Session {
    car_world_in(World::new("mounts", 11), mount)
}

/// [`car_world`] over `world` (its ammunition catalog, say).
fn car_world_in(world: World, mount: Option<Value>) -> Session {
    let mut s = Session::new(world);
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Car", "at": [0, 100], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels(), "seats": seats(mount), "engine_force_n": 4000, "drag": 40}
        ]}),
    );
    run(
        "entity.add",
        json!({"name": "Driver", "at": [-1.6, 99.5], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Gunner", "at": [1.6, 100.2], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Target", "at": [2, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100}]}),
    );
    s
}

fn playing(mount: Option<Value>) -> Session {
    let mut s = car_world(mount);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s
}

fn step(s: &mut Session, ticks: u32) -> Value {
    s.run("sim.step", &json!({"ticks": ticks})).unwrap()
}

/// The mount of the gunner's seat as `vehicle.inspect` shows it.
fn mount(s: &mut Session) -> Value {
    s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()["seats"][1]["mount"].clone()
}

/// The gunner in its seat.
fn gunner_in(s: &mut Session) {
    let r = s
        .run(
            "vehicle.enter",
            &json!({"entity": "Gunner", "vehicle": "Car", "seat": "gunner"}),
        )
        .unwrap();
    assert_eq!(r["index"], 1, "{r}");
}

#[test]
fn the_mount_is_data_of_the_seat_and_its_faults_are_named() {
    let mut s = Session::new(World::new("mounts", 11));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    )
    .unwrap();
    let car = |mount: Value| {
        json!({"name": "Car", "at": [0, 100], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels(), "seats": seats(Some(mount))}
        ]})
    };
    let mut bad = ring(json!(null));
    bad["traverse"] = json!([-500.0, 120.0]);
    refuse(
        &mut s,
        "entity.add",
        car(bad),
        &["vehicle.seats[1].mount.traverse[0]", "-360 to 360"],
    );
    let mut bad = ring(json!(null));
    bad["elevation"] = json!([30.0, -5.0]);
    refuse(
        &mut s,
        "entity.add",
        car(bad),
        &[
            "vehicle.seats[1].mount.elevation[1]",
            "at least elevation[0]",
        ],
    );
    let mut bad = ring(json!(null));
    bad["muzzle"] = json!([0.0, 1.1, 0.2]);
    refuse(
        &mut s,
        "entity.add",
        car(bad),
        &["vehicle.seats[1].mount.muzzle", "ahead of its cradle"],
    );
    let mut bad = ring(json!(null));
    bad["traverse_deg_s"] = json!(0.0);
    refuse(
        &mut s,
        "entity.add",
        car(bad),
        &["vehicle.seats[1].mount.traverse_deg_s", "above 0"],
    );
    let mut bad = ring(json!(null));
    bad["launcher"]["rate_s"] = json!(0.0);
    refuse(
        &mut s,
        "entity.add",
        car(bad),
        &["vehicle.seats[1].mount.launcher.rate_s", "above 0"],
    );
    // A good one: in the document, as it was written, and documented.
    let mut s = car_world(Some(ring(json!([-120.0, 120.0]))));
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "max_steer_deg": 35.0}),
    )
    .unwrap();
    assert!(
        s.run("vehicle.inspect", &json!({"entity": "Car"})).is_err(),
        "inspect is a play command"
    );
    let got = s.run("entity.get", &json!({"id": "Car"})).unwrap();
    let text = got.to_string();
    assert!(
        text.contains("\"mount\"") && text.contains("\"ring\":\"ring\""),
        "{text}"
    );
    let list = s.run("component.list", &json!({})).unwrap();
    let text = list.to_string();
    assert!(
        text.contains("mount"),
        "component.list documents the mount: {text}"
    );
    // While nobody serves it, inspect shows it as its gunner will find it.
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 30);
    let m = mount(&mut s);
    assert_eq!(m["bearing_deg"], json!(0.0), "{m}");
    assert_eq!(m["elevation_deg"], json!(0.0));
    assert_eq!(m["target_bearing_deg"], json!(0.0));
    assert_eq!(m["magazine"]["left"], json!(100));
    assert!(!m["muzzle"].is_null() && !m["yaw_deg"].is_null(), "{m}");
    let driver =
        s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()["seats"][0]["mount"].clone();
    assert_eq!(driver, Value::Null, "a seat without a mount shows null");
    // `sim.state` says the same.
    let state = s.run("sim.state", &json!({})).unwrap();
    let shown = &state["vehicles"][0]["seats"][1]["mount"];
    assert_eq!(shown["bearing_deg"], json!(0.0), "{state}");
    // Without a mount: null, and the commands that need one say so.
    let mut bare = playing(None);
    assert_eq!(mount(&mut bare), Value::Null);
    refuse(
        &mut bare,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 90, "pitch_deg": 0}),
        &["no seat with a mount"],
    );
}

#[test]
fn a_gunners_look_turns_the_mount_at_its_rates_and_its_fire_fires_it() {
    let mut s = playing(Some(ring(json!(null))));
    gunner_in(&mut s);
    // Nothing looked: nothing moves.
    step(&mut s, 60);
    assert_eq!(mount(&mut s)["bearing_deg"], json!(0.0));
    s.run(
        "sim.input",
        &json!({"entity": "Gunner", "yaw_deg": 90, "pitch_deg": 0}),
    )
    .unwrap();
    step(&mut s, 1);
    let m = mount(&mut s);
    assert_eq!(m["target_bearing_deg"], json!(90.0), "{m}");
    assert_eq!(m["bearing_deg"], json!(0.5), "{m}");
    step(&mut s, 179);
    let m = mount(&mut s);
    assert!(
        (m["bearing_deg"].as_f64().unwrap() - 90.0).abs() < 1e-6,
        "{m}"
    );
    // The gunner turns with the ring.
    let gunner = s.run("entity.get", &json!({"id": "Gunner"})).unwrap();
    assert!(
        (gunner["rotation_y_deg"].as_f64().unwrap() - 90.0).abs() < 1e-6,
        "{gunner}"
    );
    // Its fire is the mount's: one round, one shot event, the magazine one down.
    s.run(
        "sim.input",
        &json!({"entity": "Gunner", "yaw_deg": 90, "pitch_deg": 0, "fire": true}),
    )
    .unwrap();
    let r = step(&mut s, 1);
    assert_eq!(mount(&mut s)["magazine"]["left"], json!(99));
    let shots = r["shots"].as_array().unwrap();
    assert_eq!(shots.len(), 1, "{r}");
    let gunner = s.run("entity.get", &json!({"id": "Gunner"})).unwrap()["id"].clone();
    assert_eq!(shots[0]["entity"], gunner, "{r}");
    assert_eq!(shots[0]["shot"], json!(["fire"]), "{r}");
    // sim.fire on the gunner says how a mount is fired.
    refuse(
        &mut s,
        "sim.fire",
        json!({"entity": "Gunner"}),
        &["ring mount", "sim.input", "vehicle.aim"],
    );
    // A reload press is the mount's.
    s.run(
        "sim.input",
        &json!({"entity": "Gunner", "yaw_deg": 90, "pitch_deg": 0, "reload": true}),
    )
    .unwrap();
    step(&mut s, 1);
    assert_eq!(mount(&mut s)["magazine"]["reloading"], json!(true));
}

#[test]
fn vehicle_aim_turns_the_mount_and_refuses_what_is_outside_by_name() {
    let mut s = car_world(Some(ring(json!([-120.0, 120.0]))));
    // While editing.
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 90, "pitch_deg": 0}),
        &["no simulation is running"],
    );
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 30);
    // Nobody in the seat.
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 90, "pitch_deg": 0}),
        &["nobody sits in the seat \"gunner\"", "vehicle.enter"],
    );
    gunner_in(&mut s);
    step(&mut s, 1);
    // Outside the sector and past the limits: refused, naming the parameter and the nearest.
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 170, "pitch_deg": 0}),
        &["yaw_deg 170", "-120 to 120", "nearest it reaches is 120"],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 0, "pitch_deg": 75}),
        &["pitch_deg 75", "-10 to 60", "nearest it reaches is 60"],
    );
    // The parameters' faults.
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": 90}),
        &["`yaw_deg` and `pitch_deg` together"],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "at": [1, 2]}),
        &["`at`", "[x, y, z]"],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "at": 99}),
        &["`at`", "no entity"],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "seat": "driver", "yaw_deg": 90, "pitch_deg": 0}),
        &["`seat` is \"driver\"", "mounts are on \"gunner\""],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Gunner", "yaw_deg": 90, "pitch_deg": 0}),
        &["not a vehicle"],
    );
    refuse(
        &mut s,
        "vehicle.aim",
        json!({"vehicle": "Car", "yaw_deg": "west", "pitch_deg": 0}),
        &["`yaw_deg`"],
    );
    // Inside: the mount goes there, and the answer says where it stands and is going.
    let r = s
        .run(
            "vehicle.aim",
            &json!({"vehicle": "Car", "seat": "gunner", "yaw_deg": 90, "pitch_deg": 20}),
        )
        .unwrap();
    assert_eq!(r["seat"], json!("gunner"));
    assert_eq!(r["index"], json!(1));
    assert_eq!(r["look"]["yaw_deg"], json!(90.0));
    assert_eq!(r["mount"]["target_bearing_deg"], json!(90.0), "{r}");
    assert_eq!(r["mount"]["target_elevation_deg"], json!(20.0));
    step(&mut s, 200);
    let m = mount(&mut s);
    assert!(
        (m["bearing_deg"].as_f64().unwrap() - 90.0).abs() < 1e-6
            && (m["elevation_deg"].as_f64().unwrap() - 20.0).abs() < 1e-6,
        "{m}"
    );
    // At a point and at an entity: the same look, from the muzzle. Target is dead ahead and
    // below the muzzle.
    let r = s
        .run("vehicle.aim", &json!({"vehicle": "Car", "at": "Target"}))
        .unwrap();
    let yaw = r["look"]["yaw_deg"].as_f64().unwrap();
    let pitch = r["look"]["pitch_deg"].as_f64().unwrap();
    assert!(yaw < 2.0 || yaw > 358.0, "{r}");
    assert!(pitch < -0.5 && pitch > -2.0, "{r}");
    let point = s
        .run(
            "vehicle.aim",
            &json!({"vehicle": "Car", "at": [2.0, 1.17, 0.0]}),
        )
        .unwrap();
    assert!(
        (point["look"]["yaw_deg"].as_f64().unwrap() - yaw).abs() < 0.05
            && (point["look"]["pitch_deg"].as_f64().unwrap() - pitch).abs() < 0.05,
        "{point} vs {r}"
    );
    // Left out: the mount keeps going where it was.
    let same = s.run("vehicle.aim", &json!({"vehicle": "Car"})).unwrap();
    assert_eq!(
        same["mount"]["target_bearing_deg"],
        point["mount"]["target_bearing_deg"]
    );
}

#[test]
fn query_aim_solves_for_the_mount_and_the_shot_hits() {
    let mut s = playing(Some(ring(json!(null))));
    gunner_in(&mut s);
    step(&mut s, 1);
    let a = s
        .run("query.aim", &json!({"from": "Gunner", "to": "Target"}))
        .unwrap();
    assert_eq!(a["reachable"], json!(true), "{a}");
    // From the mount's muzzle, over the roof, with the vehicle's velocity.
    let m = mount(&mut s);
    for i in 0..3 {
        // (The car still settles a hair between the two reads.)
        assert!(
            (a["from"][i].as_f64().unwrap() - m["muzzle"][i].as_f64().unwrap()).abs() < 0.05,
            "{a} vs {m}"
        );
    }
    assert_eq!(a["mount"]["seat"], json!("gunner"));
    // The car stands still: its velocity is nothing, to the hair it settles by.
    for c in a["mount"]["velocity"].as_array().unwrap() {
        assert!(c.as_f64().unwrap().abs() < 0.05, "{a}");
    }
    let yaw = a["yaw_deg"].as_f64().unwrap();
    let pitch = a["pitch_deg"].as_f64().unwrap();
    let bearing = a["bearing_deg"].as_f64().unwrap();
    let elevation = a["elevation_deg"].as_f64().unwrap();
    // The car faces north and is level: the look in its own frame is the look in the world.
    // (The bearing is signed, the yaw 0 to 360.)
    assert!(
        (bearing - (yaw - 360.0)).abs() < 1e-6 && (elevation - pitch).abs() < 1e-6,
        "{a}"
    );
    // The target stands 2 m to the car's right, its chest 0.6 m under the muzzle: the look is
    // a hair to the right (a negative bearing) and a hair down.
    assert!(
        bearing < -0.5 && bearing > -1.5 && elevation < -0.1 && elevation > -1.0,
        "{a}"
    );
    // Aimed as it says, the mount's bore is the solution's and its shot hits.
    s.run(
        "vehicle.aim",
        &json!({"vehicle": "Car", "yaw_deg": yaw, "pitch_deg": pitch}),
    )
    .unwrap();
    for _ in 0..20 {
        step(&mut s, 30);
        let m = mount(&mut s);
        let arrived = (m["bearing_deg"].as_f64().unwrap()
            - m["target_bearing_deg"].as_f64().unwrap())
        .abs()
            < 1e-9
            && (m["elevation_deg"].as_f64().unwrap() - m["target_elevation_deg"].as_f64().unwrap())
                .abs()
                < 1e-9;
        if arrived {
            break;
        }
    }
    let m = mount(&mut s);
    assert!(
        (m["yaw_deg"].as_f64().unwrap() - yaw).abs() < 1e-4
            && (m["pitch_deg"].as_f64().unwrap() - a["pitch_deg"].as_f64().unwrap()).abs() < 1e-4,
        "the bore is the solution's: {m} vs {a}"
    );
    s.run(
        "sim.input",
        &json!({"entity": "Gunner", "yaw_deg": yaw, "pitch_deg": pitch, "fire": true}),
    )
    .unwrap();
    let mut hit = None;
    for _ in 0..60 {
        let r = step(&mut s, 1);
        hit = r["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["event"] == "hit")
            .cloned();
        if hit.is_some() {
            break;
        }
    }
    let hit = hit.unwrap_or_else(|| panic!("no hit"));
    let target = s.run("entity.get", &json!({"id": "Target"})).unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(hit["target"], json!(target), "{hit}");
    assert_eq!(hit["shooter"], json!(3), "{hit}");
}

#[test]
fn the_journal_records_aiming_and_replays_to_the_same_hash() {
    let mut s = playing(Some(ring(json!(null))));
    gunner_in(&mut s);
    step(&mut s, 1);
    s.run(
        "vehicle.aim",
        &json!({"vehicle": "Car", "yaw_deg": 90, "pitch_deg": 10}),
    )
    .unwrap();
    let a = step(&mut s, 240);
    s.run(
        "sim.input",
        &json!({"entity": "Gunner", "yaw_deg": 90, "pitch_deg": 10, "fire": true}),
    )
    .unwrap();
    let b = step(&mut s, 12);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "sim.step",
            "vehicle.enter",
            "sim.step",
            "vehicle.aim",
            "sim.step",
            "sim.input",
            "sim.step"
        ],
        "{commands:?}"
    );
    let end = b["hash"].as_str().unwrap();
    assert_eq!(journal.end.clone().unwrap().hash, end);
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, end);
    let _ = a;
}

/// A world of [`car_world`] with a rifleman beside the gunner's seat who holds a rifle (an
/// item in the `held` slot of his container, 30 rounds of `ball_a` in its well), as every
/// kitted character of a game does.
fn with_rifleman() -> Session {
    let mut world = World::new("mounts", 11);
    world.set_ammo_catalog(vec![
        serde_json::from_value(json!({
            "id": "ball_a", "name": "ball_a", "calibre": "standard", "muzzle_velocity_mps": 800.0,
            "mass_kg": 0.01, "ballistic_coefficient": 200.0
        }))
        .unwrap(),
    ]);
    let mut s = car_world_in(world, Some(ring(json!(null))));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "prefab.add",
        json!({"id": "mag_a", "name": "Magazine A", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.25, "tags": ["magazine", "mag.a"]},
            {"type": "magazine", "capacity": 30, "rounds": [{"ammo": "ball_a", "n": 30}]}]}),
    );
    run(
        "prefab.add",
        json!({"id": "rifle_a", "name": "Rifle A", "components": [
            {"type": "item", "mass_kg": 3.7, "volume_l": 4.5, "tags": ["weapon", "weapon.long"]},
            {"type": "launcher", "muzzle_velocity_mps": 800, "dispersion_mrad": 0, "rate_s": 0.1,
             "reload_s": 1.0, "ballistic_coefficient": 200.0, "fire_modes": ["auto"]},
            {"type": "container", "slots": [
                {"name": "well", "accepts": {"all": ["mag.a"]}, "max_count": 1, "hidden": true}]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Rifleman", "at": [1.6, 101.0], "components": [
            {"type": "character"},
            {"type": "container", "held": "primary", "slots": [
                {"name": "primary", "weapon_key": 1, "accepts": {"all": ["weapon.long"]},
                 "max_count": 1}]}]}),
    );
    let rifle = run(
        "inventory.spawn",
        json!({"prefab": "rifle_a", "into": {"container": "Rifleman", "slot": "primary"}}),
    )["id"]
        .clone();
    run(
        "inventory.spawn",
        json!({"prefab": "mag_a", "into": {"container": rifle, "slot": "well"}}),
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s
}

/// The rifleman as `sim.state` lists him.
fn rifleman(s: &mut Session) -> Value {
    let state = s.run("sim.state", &json!({})).unwrap();
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Rifleman")
        .cloned()
        .unwrap_or_else(|| panic!("no rifleman in {state}"))
}

/// The shots of a step's answer that fired: (who, which round).
fn fired(step: &Value) -> Vec<(Value, String)> {
    step["shots"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["shot"] == json!(["fire"]))
        .map(|s| {
            (
                s["entity"].clone(),
                s["round"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

/// Request 110: a gunner with a rifle in his hands serves the mount. Seated, `fire` fires the
/// mount (its magazine counts down, one shot a press, its own round) and never the rifle,
/// which is down while he sits there; `sim.state` says the mount is his weapon. Out of the
/// seat the rifle fires again, and the mount is left alone.
#[test]
fn a_gunner_with_a_rifle_in_his_hands_fires_the_mount_and_the_rifle_once_out() {
    let mut s = with_rifleman();
    let me = rifleman(&mut s);
    assert_eq!(me["held"], "primary", "the rifle is in his hands: {me}");
    let r = s
        .run(
            "vehicle.enter",
            &json!({"entity": "Rifleman", "vehicle": "Car", "seat": "gunner"}),
        )
        .unwrap();
    assert_eq!(r["index"], 1, "{r}");
    // Seated: the mount is the weapon he serves, and his rifle is down while he sits there.
    let me = rifleman(&mut s);
    assert_eq!(me["seated"]["active_weapon"], "mount", "{me}");
    assert_eq!(me["weapon_down"]["by"], "seat", "{me}");
    assert_eq!(me["held"], "primary", "the rifle stays in the slot: {me}");
    let id = me["id"].clone();
    // One press of `fire`: one shot, the mount's, from its magazine of 100.
    let pressed = s
        .run(
            "sim.input",
            &json!({"entity": "Rifleman", "yaw_deg": 0, "pitch_deg": 0, "fire": true}),
        )
        .unwrap();
    assert!(pressed.get("note").is_none(), "{pressed}");
    let stepped = step(&mut s, 1);
    assert_eq!(
        fired(&stepped),
        vec![(id.clone(), String::new())],
        "{stepped}"
    );
    assert_eq!(mount(&mut s)["magazine"]["left"], json!(99));
    assert_eq!(stepped["shots"][0]["mount"], json!(true), "{stepped}");
    // Held on: the mount goes on at its rate, the rifle never fires.
    let stepped = step(&mut s, 12);
    let shots = fired(&stepped);
    assert!(
        !shots.is_empty()
            && shots
                .iter()
                .all(|(who, round)| *who == id && round.is_empty()),
        "{stepped}"
    );
    let left = mount(&mut s)["magazine"]["left"].as_u64().unwrap();
    assert_eq!(left, 99 - shots.len() as u64, "{stepped}");
    s.run(
        "sim.input",
        &json!({"entity": "Rifleman", "yaw_deg": 0, "pitch_deg": 0, "fire": false}),
    )
    .unwrap();
    step(&mut s, 30);
    // Out of the seat: his rifle is up and fires its own round, and the mount stays as it was.
    s.run("vehicle.exit", &json!({"entity": "Rifleman"}))
        .unwrap();
    step(&mut s, 60);
    let me = rifleman(&mut s);
    assert!(me.get("seated").is_none(), "{me}");
    assert!(me.get("weapon_down").is_none(), "{me}");
    s.run(
        "sim.input",
        &json!({"entity": "Rifleman", "yaw_deg": 0, "pitch_deg": 0, "fire": true}),
    )
    .unwrap();
    let stepped = step(&mut s, 1);
    assert_eq!(
        fired(&stepped),
        vec![(id, "ball_a".to_owned())],
        "{stepped}"
    );
    assert_eq!(mount(&mut s)["magazine"]["left"], json!(left));
}
