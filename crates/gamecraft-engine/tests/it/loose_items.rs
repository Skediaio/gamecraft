//! A dropped or thrown item falls, tumbles and rests as a rigid body (`docs/design/inventory.md`,
//! *A dropped item falls*): the closed form of a fall, the rest on flat ground, on a table and
//! on two slopes, the ballistic distance of a throw, a pick up out of the air, the weight a
//! character passes a loose item under, the work of 200 dropped items and the refusals of a
//! throw. The ids are neutral (`Marine`, `Mag`, `Crate`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// Ticks in a second of the simulation.
const TICKS_PER_S: f64 = 60.0;
/// The physics' own gravity, metres per second squared.
const G: f64 = 9.81;
/// How far the tick a body touches down may be from the closed form of its fall, in ticks:
/// the simulation knows the ground only at the end of a tick.
const TOUCHDOWN_TICKS: f64 = 1.0;
/// How close the base of a cube at rest may be to what it lies on, in metres (the solver keeps
/// a contact a little apart).
const REST_M: f64 = 0.015;
/// How far a falling body's fastest speed may be from the closed form, relative: the speed is
/// read after every step, and the step it touches down in has already been slowed.
const SPEED_PART: f64 = 0.05;
/// How far the place a throw touches down may be from the ballistic one without drag, in
/// metres: a tick of flight at its speed, and the share of the tick the solver spent on it.
const THROW_M: f64 = 0.05;
/// How far the angles of a cube at rest may be from a face down, in degrees.
const FLAT_DEG: f64 = 2.0;
/// The volume of the items' cubes, litres.
const MAG_L: f64 = 0.25;
const GRENADE_L: f64 = 0.4;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The tick of the running world.
fn tick(s: &mut Session) -> u64 {
    run(s, "sim.state", json!({}))["tick"].as_u64().unwrap()
}

/// Steps `ticks` and returns the events of the answer.
fn step(s: &mut Session, ticks: u64) -> Vec<Value> {
    run(s, "sim.step", json!({"ticks": ticks}))["events"]
        .as_array()
        .unwrap()
        .clone()
}

/// Steps up to the tick `done_at_s` names (whole ticks) and returns the events.
fn step_to(s: &mut Session, done_at_s: f64) -> Vec<Value> {
    let done = (done_at_s * TICKS_PER_S).round() as u64;
    let now = tick(s);
    step(s, done.saturating_sub(now))
}

/// Steps `ticks` one at a time (a trigger fires in the step of its event) and returns what
/// fired, in order, and the events of them all.
fn step_fired(s: &mut Session, ticks: u64) -> (Vec<String>, Vec<Value>) {
    let mut fired = Vec::new();
    let mut events = Vec::new();
    for _ in 0..ticks {
        let r = run(s, "sim.step", json!({"ticks": 1}));
        events.extend(r["events"].as_array().unwrap().iter().cloned());
        fired.extend(
            r["fired"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| f["ok"] == json!(true))
                .map(|f| f["trigger"].as_str().unwrap().to_owned()),
        );
    }
    (fired, events)
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

fn point(v: &Value) -> [f64; 3] {
    let a = v.as_array().unwrap();
    [
        a[0].as_f64().unwrap(),
        a[1].as_f64().unwrap(),
        a[2].as_f64().unwrap(),
    ]
}

/// The side of the cube an item of `volume_l` litres is as a body, metres: the cube root by
/// Newton's method from 1 (the maths crate's own is not at hand here, and a plain `cbrt` is
/// refused: its last bits are the platform's).
fn side(volume_l: f64) -> f64 {
    let cubic_m = volume_l / 1000.0;
    let mut root = 1.0;
    for _ in 0..80 {
        root = (2.0 * root + cubic_m / (root * root)) / 3.0;
    }
    root
}

/// The world, not playing yet: flat ground, the `Marine` at the origin facing north with a
/// slot for one item in its hands and a pouch, and two item prefabs: a magazine and a grenade.
fn world() -> Session {
    let mut w = World::new("Loose items", 3);
    w.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut s = Session::new(w);
    for prefab in [
        json!({"id": "mag", "name": "Magazine", "components": [
            {"type": "item", "mass_kg": 0.5, "volume_l": MAG_L}]}),
        json!({"id": "grenade", "name": "Grenade", "components": [
            {"type": "item", "mass_kg": 0.4, "volume_l": GRENADE_L}]}),
    ] {
        run(&mut s, "prefab.add", prefab);
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "health"},
            {"type": "container", "slots": [
                {"name": "hands", "max_count": 1, "access_s": 0.2},
                {"name": "pouch", "access_s": 0.2, "max_count": 8, "max_volume_l": 60,
                 "max_mass_kg": 60}]}]}),
    );
    s
}

/// Spawns an item of `prefab` into the Marine's pouch; its id.
fn spawn(s: &mut Session, prefab: &str) -> Value {
    run(
        s,
        "inventory.spawn",
        json!({"prefab": prefab, "into": {"container": "Marine", "slot": "pouch"}}),
    )["id"]
        .clone()
}

/// Drops `item` out of the slot it is in, steps to the tick it leaves the hand and returns
/// the `item_dropped` event.
fn dropped(s: &mut Session, item: &Value) -> Value {
    let r = run(s, "inventory.drop", json!({"who": "Marine", "item": item}));
    let events = step_to(s, r["done_at_s"].as_f64().unwrap());
    let down = named(&events, "item_dropped");
    assert_eq!(down.len(), 1, "{events:?}");
    assert_eq!(down[0]["item"], *item);
    assert_ne!(down[0]["from"], Value::Null, "{}", down[0]);
    no_problems(s);
    down[0].clone()
}

/// The simulation could do everything it was asked.
fn no_problems(s: &mut Session) {
    let problems = run(s, "sim.state", json!({}))["problems"].clone();
    assert_eq!(problems, json!([]), "{problems}");
}

/// Whether the entity has a component of `kind`.
fn has(s: &mut Session, id: &Value, kind: &str) -> bool {
    run(s, "entity.get", json!({"id": id}))["components"]
        .as_array()
        .is_some_and(|list| list.iter().any(|c| c["type"] == kind))
}

/// The position of the entity, world metres.
fn position(s: &mut Session, id: &Value) -> [f64; 3] {
    point(&run(s, "entity.get", json!({"id": id}))["position"])
}

/// The loose items of `sim.state`.
fn loose(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))["loose_items"].clone()
}

/// Steps one tick at a time until the base of the item (its entity's position) is within
/// [`REST_M`] of `level`, the surface it comes down on, giving the tick it was and the events
/// on the way. `None` when it never came down.
fn touch_down(
    s: &mut Session,
    item: &Value,
    level: f64,
    max_ticks: u64,
) -> Option<(u64, Vec<Value>)> {
    let rest = level;
    let mut events = Vec::new();
    for _ in 0..max_ticks {
        events.extend(step(s, 1));
        let y = position(s, item)[1];
        if (y - rest).abs() <= REST_M {
            return Some((tick(s), events));
        }
    }
    None
}

/// Steps until `item` lands, giving its `item_landed` event and the events from `so_far` on.
fn landed(s: &mut Session, item: &Value, so_far: Vec<Value>) -> (Value, Vec<Value>) {
    let mut events = so_far;
    for _ in 0..20 {
        events.extend(step(s, TICKS_PER_S as u64));
        let found: Vec<&Value> = named(&events, "item_landed")
            .into_iter()
            .filter(|e| e["item"] == *item)
            .collect();
        if let Some(event) = found.first() {
            return ((*event).clone(), events);
        }
    }
    panic!("{item} never landed: {events:?}");
}

/// How far each of an entity's pitch and roll is from a multiple of 90 degrees.
fn off_face(s: &mut Session, item: &Value) -> f64 {
    let e = run(s, "entity.get", json!({"id": item}));
    let off = |v: &Value| {
        let deg = v.as_f64().unwrap().abs() % 90.0;
        deg.min(90.0 - deg)
    };
    off(&e["pitch_deg"]).max(off(&e["roll_deg"]))
}

/// The horizontal distance between two points.
fn flat_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The seconds a throw or a fall of `v_y` from `from_y` takes to bring the base of a body to
/// the ground, without drag: the positive root of `from_y + v_y t - g t^2 / 2 = 0`.
fn flight_s(from_y: f64, v_y: f64) -> f64 {
    (v_y + (v_y * v_y + 2.0 * G * from_y).sqrt()) / G
}

#[test]
fn a_dropped_item_falls_the_closed_form_and_rests_flat() {
    let mut s = world();
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    let down = dropped(&mut s, &mag);
    let from = point(&down["from"]);
    // It leaves the hand well above the ground, aimed 0.8 m ahead on the ground.
    assert!(from[1] > 0.5, "{down}");
    let aimed = point(&down["position"]);
    assert!((aimed[2] + 0.8).abs() < 1e-9 && aimed[1] == 0.0, "{down}");
    let velocity = point(&down["velocity"]);
    let seconds = flight_s(from[1], 0.0);
    // The hand is still: a drop adds no vertical speed, and horizontally what brings the
    // item down at the aimed place in the time of the closed form.
    assert!(velocity[1] == 0.0, "a drop adds no vertical speed: {down}");
    assert!(
        (velocity[0] - (aimed[0] - from[0]) / seconds).abs() < 1e-9
            && (velocity[2] - (aimed[2] - from[2]) / seconds).abs() < 1e-9,
        "{down}"
    );
    let released = tick(&mut s);
    // While it moves it is listed.
    step(&mut s, 3);
    let listed = loose(&mut s);
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed[0]["item"], mag);
    assert!(has(&mut s, &mag, "body"), "a body while it moves");
    // It touches down within a tick of the closed form.
    let (touched, _) = touch_down(&mut s, &mag, 0.0, 240).expect("never came down");
    let fell = touched as f64 - released as f64;
    assert!(
        (fell - seconds * TICKS_PER_S).abs() <= TOUCHDOWN_TICKS,
        "touched down after {fell} ticks, the closed form {}",
        seconds * TICKS_PER_S
    );
    let (land, _) = landed(&mut s, &mag, Vec::new());
    let at = point(&land["position"]);
    assert!((at[1]).abs() <= REST_M, "rests on the ground: {land}");
    assert!(off_face(&mut s, &mag) <= FLAT_DEG, "not flat: {land}");
    assert_eq!(
        land["who"],
        run(&mut s, "entity.get", json!({"id": "Marine"}))["id"]
    );
    assert!(
        ((land["speed_mps"].as_f64().unwrap() - G * seconds) / (G * seconds)).abs() <= SPEED_PART,
        "{}",
        land["speed_mps"]
    );
    // Lying in the world again: no body, not loose, found and pickable under its own id.
    assert!(!has(&mut s, &mag, "body"), "still a body after landing");
    assert_eq!(loose(&mut s), json!([]));
    let found = run(&mut s, "inventory.find", json!({"who": "Marine"}));
    assert_eq!(found["ground"], json!([mag]), "{found}");
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": mag}),
    );
    assert_eq!(r["item"], mag);
    // The same play twice gives the same hash.
    let state = run(&mut s, "sim.state", json!({}));
    let mut replay = s.journal().unwrap().clone().replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.session.run("sim.state", &json!({})).unwrap(), state);
}

#[test]
fn a_dropped_item_rests_on_a_table_and_on_a_slope_it_grips() {
    // A table 0.8 m ahead of the Marine, its top at 0.8 m: the drop lands on it.
    let mut s = world();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Table", "position": [0, 0, -0.8], "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.8, 1]}]}),
    );
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    dropped(&mut s, &mag);
    let (land, _) = landed(&mut s, &mag, Vec::new());
    let at = point(&land["position"]);
    assert!((at[1] - 0.8).abs() <= REST_M, "not on the table: {land}");
    assert!(at[0].abs() <= 0.5 && (at[2] + 0.8).abs() <= 0.5, "{land}");

    // A ramp of 15 degrees (a friction of 0.5 grips up to 26.6 degrees): the drop stays on it.
    let mut s = world();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Ramp", "position": [0, 0.25, -1.2], "pitch_deg": -15, "components": [
            {"type": "shape", "kind": "box", "size": [2, 0.1, 2.5]}]}),
    );
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    dropped(&mut s, &mag);
    let (land, _) = landed(&mut s, &mag, Vec::new());
    let at = point(&land["position"]);
    assert!(at[1] > 0.2, "not on the ramp: {land}");
    assert!((-2.4..=0.0).contains(&at[2]), "off the ramp: {land}");
}

#[test]
fn a_dropped_item_slides_off_a_steep_slope_and_stops() {
    // 35 degrees: past what a friction of 0.5 grips. The ramp runs out under the ground ahead,
    // so the item leaves it and goes on over the flat ground until it stops.
    let mut s = world();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Ramp", "position": [0, 0.25, -1.2], "pitch_deg": -35, "components": [
            {"type": "shape", "kind": "box", "size": [2, 0.1, 2.5]}]}),
    );
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    // On the ramp first: a base well above the ground.
    dropped(&mut s, &mag);
    let mut on_ramp = false;
    let mut so_far = Vec::new();
    for _ in 0..90 {
        so_far.extend(step(&mut s, 1));
        on_ramp |= position(&mut s, &mag)[1] > 10.0 * REST_M;
    }
    assert!(on_ramp, "never lay on the ramp");
    let (land, _) = landed(&mut s, &mag, so_far);
    let at = point(&land["position"]);
    // On the ground, on a face (it may have turned over on the way): the base of the cube is
    // then at 0, half a side or a side.
    let side_ = side(MAG_L);
    assert!(
        [0.0, side_ / 2.0, side_]
            .iter()
            .any(|h| (at[1] - h).abs() <= REST_M),
        "not on the ground at the end: {land}"
    );
    // Past the foot of the ramp, where its surface meets the ground 1.64 m ahead of the
    // Marine, and stopped within a couple of metres of it.
    assert!(at[2] < -1.7, "did not slide off the ramp: {land}");
    assert!(at[2] > -4.0, "went too far to have stopped: {land}");
    assert!(off_face(&mut s, &mag) <= FLAT_DEG, "{land}");
}

#[test]
fn a_thrown_item_reaches_the_ballistic_distance() {
    let mut s = world();
    let grenade = spawn(&mut s, "grenade");
    run(&mut s, "sim.start", json!({}));
    let r = run(
        &mut s,
        "inventory.throw",
        json!({"who": "Marine", "item": grenade, "speed_mps": 10.0, "toward": [0, 1.2, -10]}),
    );
    assert_eq!(r["moving"], json!(true));
    assert_eq!(r["speed_mps"], json!(10.0));
    let events = step_to(&mut s, r["done_at_s"].as_f64().unwrap());
    let thrown = named(&events, "item_thrown");
    assert_eq!(thrown.len(), 1, "{events:?}");
    no_problems(&mut s);
    assert!(named(&events, "item_dropped").is_empty(), "{events:?}");
    let from = point(&thrown[0]["from"]);
    let v = point(&thrown[0]["velocity"]);
    let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    assert!((speed - 10.0).abs() < 1e-9, "{thrown:?}");
    assert!(v[2] < -9.0, "along the line to `toward`: {thrown:?}");
    let released = tick(&mut s);
    let seconds = flight_s(from[1], v[1]);
    let flat_speed = (v[0] * v[0] + v[2] * v[2]).sqrt();
    let (touched, _) = touch_down(&mut s, &grenade, 0.0, 240).expect("never came down");
    let flew = touched as f64 - released as f64;
    assert!(
        (flew - seconds * TICKS_PER_S).abs() <= TOUCHDOWN_TICKS,
        "touched down after {flew} ticks, the closed form {}",
        seconds * TICKS_PER_S
    );
    let reached = position(&mut s, &grenade);
    let distance = flat_distance(from, reached);
    assert!(
        (distance - flat_speed * seconds).abs() <= flat_speed / TICKS_PER_S + THROW_M,
        "reached {distance} m, the ballistic one {}",
        flat_speed * seconds
    );
    let (land, _) = landed(&mut s, &grenade, Vec::new());
    // It went on sliding after it touched down, and lies still further still.
    let at = point(&land["position"]);
    assert!(flat_distance(from, at) > distance, "{land}");
    assert!(
        land["speed_mps"].as_f64().unwrap() >= speed - 1e-9,
        "{land}"
    );
}

#[test]
fn a_trigger_waits_for_a_throw_and_for_a_landing() {
    let mut s = world();
    run(
        &mut s,
        "objective.add",
        json!({"id": "grenade-away", "title": "Get the grenade away"}),
    );
    run(
        &mut s,
        "objective.add",
        json!({"id": "grenade-still", "title": "Wait for the grenade to lie still"}),
    );
    for (id, event, objective) in [
        ("it-left-the-hand", "item_thrown", "grenade-away"),
        ("it-lies-still", "item_landed", "grenade-still"),
    ] {
        run(
            &mut s,
            "trigger.add",
            json!({"id": id, "when": {"event": event, "item": "prefab:grenade"},
                   "do": [{"command": "objective.set",
                           "params": {"id": objective, "status": "done"}}]}),
        );
    }
    let grenade = spawn(&mut s, "grenade");
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    // Another prefab, dropped, comes to rest: neither fires.
    dropped(&mut s, &mag);
    let r = run(&mut s, "sim.step", json!({"seconds": 2}));
    assert_eq!(r["fired"], json!([]), "{}", r["fired"]);
    let status = |s: &mut Session, id: &str| s.current_world().objective(id).unwrap().status;
    assert_eq!(
        status(&mut s, "grenade-away"),
        gamecraft_world::ObjectiveStatus::Open
    );
    assert_eq!(
        status(&mut s, "grenade-still"),
        gamecraft_world::ObjectiveStatus::Open
    );
    // The throw fires on the tick it leaves the hand, the landing when it lies still.
    let r = run(
        &mut s,
        "inventory.throw",
        json!({"who": "Marine", "item": grenade, "speed_mps": 10.0, "toward": [0, 1.2, -10]}),
    );
    let done = (r["done_at_s"].as_f64().unwrap() * TICKS_PER_S).round() as u64;
    let now = tick(&mut s);
    let (fired, events) = step_fired(&mut s, done.saturating_sub(now));
    assert_eq!(named(&events, "item_thrown").len(), 1, "{events:?}");
    no_problems(&mut s);
    assert_eq!(
        fired,
        ["it-left-the-hand"],
        "on the tick it leaves the hand"
    );
    assert_eq!(
        status(&mut s, "grenade-away"),
        gamecraft_world::ObjectiveStatus::Done
    );
    assert_eq!(
        status(&mut s, "grenade-still"),
        gamecraft_world::ObjectiveStatus::Open
    );
    let mut still = false;
    for _ in 0..10 {
        let (fired, events) = step_fired(&mut s, TICKS_PER_S as u64);
        if fired.iter().any(|t| t == "it-lies-still") {
            assert_eq!(named(&events, "item_landed").len(), 1, "{events:?}");
            still = true;
            break;
        }
    }
    assert!(still, "the grenade never came to rest");
    assert_eq!(
        status(&mut s, "grenade-still"),
        gamecraft_world::ObjectiveStatus::Done
    );
}

#[test]
fn a_loose_item_is_taken_out_of_the_air_and_never_lands() {
    let mut s = world();
    let mag = spawn(&mut s, "mag");
    run(&mut s, "sim.start", json!({}));
    dropped(&mut s, &mag);
    step(&mut s, 5);
    assert_eq!(loose(&mut s)[0]["item"], mag);
    let r = run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Marine", "item": mag, "to": {"container": "Marine", "slot": "hands"}}),
    );
    assert!(
        r["to"]["index"].is_null(),
        "queued, not landed at once: {r}"
    );
    let events = step_to(&mut s, r["done_at_s"].as_f64().unwrap());
    assert_eq!(named(&events, "item_picked").len(), 1, "{events:?}");
    assert!(named(&events, "item_landed").is_empty(), "{events:?}");
    assert_eq!(loose(&mut s), json!([]));
    let events = step(&mut s, 10 * TICKS_PER_S as u64);
    assert!(named(&events, "item_landed").is_empty(), "{events:?}");
    let held = run(&mut s, "inventory.get", json!({"entity": "Marine"}));
    assert_eq!(held["slots"][0]["name"], json!("hands"));
    assert_eq!(held["slots"][0]["items"][0]["id"], mag, "{held}");
    assert!(!has(&mut s, &mag, "body"));
}

#[test]
fn a_character_passes_a_light_item_over_and_meets_a_heavy_one() {
    // Three lanes: a magazine (0.5 kg) is passed over and not touched, a crate (20 kg) is met
    // and pushed ahead of the walker, and a case of 6 kg in 8 l is met because a body on an
    // item weighs the item (6 kg is over the limit of 5, where its volume at the default
    // density would be 4 kg).
    let mut s = world();
    for (lane, name, kg, litres) in [
        (0, "Mag", 0.5, MAG_L),
        (4, "Crate", 20.0, 8.0),
        (8, "Case", 6.0, 8.0),
    ] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "at": [0, lane], "components": [
                {"type": "item", "mass_kg": kg, "volume_l": litres}, {"type": "body"}]}),
        );
        run(
            &mut s,
            "entity.add",
            json!({"name": format!("Walker {lane}"), "at": [-2, lane], "components": [
                {"type": "character"}]}),
        );
    }
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 2 * TICKS_PER_S as u64);
    let x = |s: &mut Session, name: &str| position(s, &json!(name))[0];
    let before: Vec<f64> = ["Mag", "Crate", "Case"]
        .iter()
        .map(|n| x(&mut s, n))
        .collect();
    for lane in [0, 4, 8] {
        run(
            &mut s,
            "sim.input",
            json!({"entity": format!("Walker {lane}"), "forward": 1, "yaw_deg": -90}),
        );
    }
    step(&mut s, 4 * TICKS_PER_S as u64);
    // The magazine: not touched, and walked over.
    let (mag_x, walker) = (x(&mut s, "Mag"), x(&mut s, "Walker 0"));
    assert!(
        (mag_x - before[0]).abs() < 1e-3,
        "the magazine moved: {mag_x}"
    );
    assert!(
        walker > mag_x + 0.3,
        "the walker stopped at the magazine: {walker}"
    );
    // The crate and the case: each still ahead of its walker, pushed or not passed.
    for (i, lane, name) in [(1, 4, "Crate"), (2, 8, "Case")] {
        let met_x = x(&mut s, name);
        let walker = x(&mut s, &format!("Walker {lane}"));
        assert!(walker > -1.7, "the walker never moved: {walker}");
        assert!(
            (met_x - before[i]).abs() > 0.05 || walker < met_x - 0.3,
            "the {name} was passed untouched: walker {walker}, {name} {met_x}"
        );
        assert!(
            walker < met_x + 0.3,
            "the walker went through the {name}: {walker} {met_x}"
        );
    }

    // The limit is data: with none, a light sack is met and pushed. (A magazine on the ground
    // is a step, not an obstacle, whatever the limit: the capsule's foot is round.)
    let mut s = world();
    run(&mut s, "physics.set", json!({"layers": ["props"]}));
    let r = run(&mut s, "physics.set", json!({"pass_over_kg": 0}));
    assert_eq!(r["physics"]["layers"], json!(["default", "props"]), "{r}");
    assert_eq!(r["physics"]["pass_over_kg"].as_f64(), Some(0.0));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Sack", "at": [0, 0], "components": [
            {"type": "item", "mass_kg": 2.0, "volume_l": 30.0}, {"type": "body"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Walker 0", "at": [-2, 0], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    step(&mut s, 2 * TICKS_PER_S as u64);
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Walker 0", "forward": 1, "yaw_deg": -90}),
    );
    step(&mut s, 4 * TICKS_PER_S as u64);
    let sack_x = x(&mut s, "Sack");
    let walker = x(&mut s, "Walker 0");
    assert!(walker > -1.7, "the walker never moved: {walker}");
    assert!(
        sack_x > 0.05 || walker < sack_x - 0.3,
        "the sack was passed untouched: walker {walker}, sack {sack_x}"
    );
    for (bad, needle) in [
        (json!(-1), "0 to 100"),
        (json!(101), "0 to 100"),
        (json!("heavy"), "must be number"),
    ] {
        let e = refuse(
            &mut s,
            "physics.set",
            json!({"pass_over_kg": bad}),
            &["pass_over_kg"],
        );
        assert!(e.to_string().contains(needle), "{e}");
    }
}

#[test]
fn two_hundred_dropped_items_are_counted_within_the_budget() {
    // Two hundred characters each drop a magazine, all let go on one tick (a character lands
    // its transfers one after another, so one character cannot let go of eight at once):
    // 200 loose items fall from the hands together, a fifth of the pile the physics' budget
    // names (`docs/design/physics.md`, *The budget*: the gate is the count, not the clock).
    let droppers = 200_u32;
    let slots = json!([
        {"name": "hands", "access_s": 0.2},
        {"name": "pouch", "access_s": 0.2, "max_count": 1}]);
    let mut s = world();
    for n in 0..droppers {
        let name = format!("Dropper {n}");
        let at = [(n % 20) as f64 * 3.0 - 28.5, (n / 20) as f64 * 3.0 - 13.5];
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "at": at, "components": [
                {"type": "character"},
                {"type": "container", "slots": slots}]}),
        );
        run(
            &mut s,
            "inventory.spawn",
            json!({"prefab": "mag", "into": {"container": name, "slot": "pouch"}}),
        );
    }
    run(&mut s, "sim.start", json!({}));
    let mut mags = Vec::new();
    for n in 0..droppers {
        let name = format!("Dropper {n}");
        let held = run(&mut s, "inventory.get", json!({"entity": name}));
        let item = held["slots"][1]["items"][0]["id"].clone();
        run(&mut s, "inventory.drop", json!({"who": name, "item": item}));
        mags.push(item);
    }
    // The hand's access time is twelve ticks: on the thirteenth every item is loose, falling
    // and awake, and none has come down.
    let t = std::time::Instant::now();
    let events = step(&mut s, 13);
    eprintln!(
        "200 loose items released: {:.3} ms a tick over 13 ticks, 201 characters (not a gate)",
        t.elapsed().as_secs_f64() * 1000.0 / 13.0
    );
    assert_eq!(
        named(&events, "item_dropped").len() as u32,
        droppers,
        "{}",
        events.len()
    );
    assert!(named(&events, "item_landed").is_empty(), "{events:?}");
    let state = run(&mut s, "sim.state", json!({}));
    let work = state["work"]["physics"].clone();
    assert_eq!(work["awake_bodies"].as_u64().unwrap(), 200, "{work}");
    assert_eq!(
        loose(&mut s).as_array().unwrap().len() as u32,
        droppers,
        "every one is loose"
    );
    // Falling: the tick with 200 loose items in it, looked at and not asserted.
    let t = std::time::Instant::now();
    let mut events = step(&mut s, 12);
    eprintln!(
        "200 loose items falling: {:.3} ms a tick (not a gate)",
        t.elapsed().as_secs_f64() * 1000.0 / 12.0
    );
    // Within ten seconds every one lies still: said with `item_landed`, out of the loose
    // items, its body gone, and nothing awake.
    events.extend(step(&mut s, 10 * TICKS_PER_S as u64));
    assert_eq!(
        named(&events, "item_landed").len() as u32,
        droppers,
        "{}",
        events.len()
    );
    assert_eq!(loose(&mut s), json!([]));
    for mag in &mags {
        assert!(!has(&mut s, mag, "body"), "{mag} is still a body");
    }
    let state = run(&mut s, "sim.state", json!({}));
    let work = state["work"]["physics"].clone();
    assert_eq!(work["awake_bodies"].as_u64().unwrap(), 0, "{work}");
    no_problems(&mut s);
    // Once they lie still a tick costs what a world without loose items does.
    let t = std::time::Instant::now();
    let events = step(&mut s, TICKS_PER_S as u64);
    eprintln!(
        "200 dropped items at rest: {:.3} ms a tick (not a gate)",
        t.elapsed().as_secs_f64() * 1000.0 / TICKS_PER_S
    );
    assert!(named(&events, "item_landed").is_empty(), "{events:?}");
}

#[test]
fn a_throw_names_what_is_wrong_with_it() {
    let mut s = world();
    let mag = spawn(&mut s, "mag");
    // Nothing falls on a document.
    let e = refuse(
        &mut s,
        "inventory.throw",
        json!({"who": "Marine", "item": mag, "speed_mps": 10}),
        &["inventory.throw", "running simulation"],
    );
    assert!(e.to_string().contains("sim.start"), "{e}");
    run(&mut s, "sim.start", json!({}));
    for (params, needle) in [
        (json!({"who": "Marine", "item": mag}), "speed_mps"),
        (
            json!({"who": "Marine", "item": mag, "speed_mps": 0}),
            "speed_mps",
        ),
        (
            json!({"who": "Marine", "item": mag, "speed_mps": 61}),
            "speed_mps",
        ),
        (
            json!({"who": "Marine", "item": mag, "speed_mps": "fast"}),
            "speed_mps",
        ),
        (
            json!({"who": "Marine", "item": mag, "speed_mps": 10, "toward": [1, 2]}),
            "toward",
        ),
        (
            json!({"who": "Marine", "item": mag, "speed_mps": 10, "toward": [0, 0.2, 0.1]}),
            "toward",
        ),
        (json!({"who": "Marine", "speed_mps": 10}), "item"),
        (json!({"speed_mps": 10, "item": mag}), "who"),
        (
            json!({"who": "Marine", "item": "Nobody", "speed_mps": 10}),
            "Nobody",
        ),
    ] {
        let e = refuse(&mut s, "inventory.throw", params.clone(), &[needle]);
        if needle == "speed_mps" && params.get("speed_mps").is_some_and(|v| v.is_number()) {
            assert!(e.to_string().contains("0.1 to 60"), "{e}");
        }
    }
}

#[test]
fn the_first_body_of_a_running_world_meets_the_fixed_solids() {
    // A world without a dynamic body keeps no fixed colliders in the physics; the change that
    // gives it its first body makes every one of them again (2026-12-07: before, only what the
    // change touched was made, and that first body fell through every table, ramp and floor).
    let mut s = world();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Table", "position": [0, 0, -0.8], "components": [
            {"type": "shape", "kind": "box", "size": [1, 0.8, 1]}]}),
    );
    run(&mut s, "sim.start", json!({}));
    let crate_ = run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "position": [0.3, 1.5, -0.8], "components": [
            {"type": "shape", "kind": "box", "size": [0.2, 0.2, 0.2]}, {"type": "body"}]}),
    )["id"]
        .clone();
    step(&mut s, 3 * TICKS_PER_S as u64);
    let at = position(&mut s, &crate_);
    assert!(
        (at[1] - 0.8).abs() <= REST_M,
        "fell through the table: {at:?}"
    );
    no_problems(&mut s);
}
