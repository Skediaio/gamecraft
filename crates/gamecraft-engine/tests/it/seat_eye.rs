//! The eye of the one in a seat, reported and read through the commands
//! (`docs/design/physics.md`, *Seats*; since 2026-12-09): `entity.get` (`seated.eye_m`) and
//! `vehicle.inspect` (the `eye_m` of a seat that is taken) say where the eyes of the one
//! seated are, as `Sim::eye` puts them (over a `cushion`, at a seat's `eye`), the same as
//! `sim.state` says of the character; `query.cover` hides from a seated threat where its eyes
//! are and weighs where a seated character sits as it sits; `gm.sight` looks from there.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

/// Where the wall between the car and the threat stands: its plane, 2.5 m north of the seats.
const WALL_Z: f64 = 17.0;
/// Where the threat sees from for the cover of the one seated: a standing character's eyes,
/// 12 m north of the wall.
const THREAT_AT: [f64; 3] = [0.0, 1.65, 5.0];
/// A default character's eyes and chest over its feet.
const EYE_M: f64 = 1.65;
const CHEST_M: f64 = 1.17;

fn wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

fn seats() -> Value {
    json!([
        {"id": "low", "position": [-1.3, 0.1, -0.5], "exit": [-2.6, 0.0, -0.5],
         "cushion": [-1.3, 0.15, -0.4]},
        {"id": "high", "position": [0.0, 0.1, 0.6], "exit": [1.6, 0.0, 0.6],
         "eye": [0.0, 2.4, 0.7]},
        {"id": "plain", "position": [1.3, 0.1, -0.5], "exit": [2.6, 0.0, -0.5]}
    ])
}

/// A flat world in daylight with a car on its wheels at (0, 20), facing north, with three
/// seats (a low cushioned bench and a plain seat, beside its body so a standing body fits on
/// the ground under them, and one behind with an `eye`), a wall of `wall_top` metres 3 m
/// north of it as asked, and: Low, High and Plain beside their seats, a red Enemy 15 m north
/// of the car, and a red Guard 12 m north of it, turned to face the car, with a behaviour
/// that keeps what it knows.
fn car_world(wall_top: Option<f64>) -> Session {
    let mut s = Session::new(World::new("seat-eye", 7));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body"},
            {"type": "vehicle", "wheels": wheels(), "seats": seats(),
             "engine_force_n": 4000, "drag": 40}
        ]}),
    );
    if let Some(top) = wall_top {
        run(
            "entity.add",
            json!({"name": "Wall", "position": [0.0, 0.0, WALL_Z], "components": [
                {"type": "shape", "kind": "box", "size": [8, top, 0.3]}
            ]}),
        );
    }
    for (name, at, tags) in [
        ("Low", [-2.6, 19.5], Some("blue")),
        ("High", [0.0, 22.2], None),
        ("Plain", [2.6, 19.5], None),
        ("Enemy", [0.0, 5.0], Some("red")),
    ] {
        let mut components = json!([{"type": "character"}]);
        if let Some(team) = tags {
            components
                .as_array_mut()
                .unwrap()
                .push(json!({"type": "tags", "tags": [format!("team:{team}")]}));
        }
        run(
            "entity.add",
            json!({"name": name, "at": at, "components": components}),
        );
    }
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0.0, 8.0], "rotation_y_deg": 180, "components": [
            {"type": "character"},
            {"type": "behaviour", "mode": "guard", "team": "red", "spot_time_s": 1},
            {"type": "tags", "tags": ["team:red"]}
        ]}),
    );
    s
}

/// The world, playing, settled.
fn playing(wall_top: Option<f64>) -> Session {
    let mut s = car_world(wall_top);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    s
}

fn entity(s: &mut Session, name: &str) -> Value {
    s.run("entity.get", &json!({"id": name})).unwrap()
}

/// What `sim.state` says of the character's eyes.
fn state_eye(s: &mut Session, id: u64) -> Value {
    s.run("sim.state", &json!({})).unwrap()["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"].as_u64() == Some(id))
        .unwrap_or_else(|| panic!("character {id} in sim.state"))["eye"]
        .clone()
}

fn seat(s: &mut Session, name: &str) {
    s.run(
        "vehicle.enter",
        &json!({"entity": name, "vehicle": "Car", "seat": name.to_lowercase()}),
    )
    .unwrap();
}

fn inspect(s: &mut Session) -> Value {
    s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()
}

fn at(value: &Value) -> [f64; 3] {
    let p = value.as_array().unwrap();
    [
        p[0].as_f64().unwrap(),
        p[1].as_f64().unwrap(),
        p[2].as_f64().unwrap(),
    ]
}

/// The height of the line from `a` to `b` where it crosses the plane `z`.
fn height_at(a: [f64; 3], b: [f64; 3], z: f64) -> f64 {
    let share = (z - a[2]) / (b[2] - a[2]);
    a[1] + (b[1] - a[1]) * share
}

#[test]
fn entity_get_and_vehicle_inspect_say_where_the_one_seated_has_its_eyes() {
    let mut s = playing(None);
    // On foot there is nothing to say.
    assert!(entity(&mut s, "Low")["seated"].is_null());
    assert!(inspect(&mut s)["seats"][0]["eye_m"].is_null());
    for name in ["Low", "High", "Plain"] {
        seat(&mut s, name);
    }
    for (index, name) in ["Low", "High", "Plain"].into_iter().enumerate() {
        let got = entity(&mut s, name);
        let eye = state_eye(&mut s, got["id"].as_u64().unwrap());
        // `entity.get`: the eye `Sim::eye` gives, in the block of the seat: over the cushion
        // for Low, at the seat's `eye` for High, a standing body's over the base for Plain.
        assert_eq!(got["seated"]["eye_m"], eye, "{name}");
        let base = at(&got["position"]);
        let seated = at(&eye);
        match name {
            "Low" => assert!(
                seated[1] < base[1] + EYE_M - 0.5,
                "{seated:?} over {base:?}"
            ),
            "High" => assert!(
                seated[1] > base[1] + EYE_M + 0.2,
                "{seated:?} over {base:?}"
            ),
            _ => assert_eq!(seated, [base[0], base[1] + EYE_M, base[2]]),
        }
        // `vehicle.inspect`: the same of the seat it sits in.
        let car = inspect(&mut s);
        assert_eq!(car["seats"][index]["occupant"], got["id"]);
        assert_eq!(car["seats"][index]["eye_m"], eye, "{name}");
    }
    // A seat left says nothing of an eye, and the one who left is on foot.
    s.run("vehicle.exit", &json!({"entity": "High"})).unwrap();
    let car = inspect(&mut s);
    assert!(
        car["seats"][1]["occupant"].is_null() && car["seats"][1]["eye_m"].is_null(),
        "{}",
        car["seats"][1]
    );
    assert!(entity(&mut s, "High")["seated"].is_null());
}

#[test]
fn query_cover_hides_from_a_seated_threat_where_its_eyes_are() {
    let mut s = playing(None);
    seat(&mut s, "Low");
    let low = entity(&mut s, "Low");
    let eye_m = low["seated"]["eye_m"].clone();
    // A threat named by its entity: the seated character's eyes.
    let r = s
        .run("query.cover", &json!({"entity": "Guard", "threat": "Low"}))
        .unwrap();
    assert_eq!(r["threats"][0]["entity"], low["id"]);
    assert_eq!(r["threats"][0]["point"], eye_m, "{}", r["threats"]);
    // A threat the guard's behaviour knows of: it sees from as high as those eyes, over where
    // it last knew the character (its seat's base).
    s.run("sim.step", &json!({"ticks": 3})).unwrap();
    let r = s.run("query.cover", &json!({"entity": "Guard"})).unwrap();
    let known = r["threats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["entity"] == low["id"])
        .expect("the guard knows the one in the seat");
    let (known, base) = (at(&known["point"]), at(&low["position"]));
    // The eyes of the tick the query answers in: where it last knew the character is written
    // in the tick the behaviour thinks in, and the car's body moves by a hair in a tick.
    let eye_m = at(&state_eye(&mut s, low["id"].as_u64().unwrap()));
    assert!(
        (known[1] - eye_m[1]).abs() < 1e-3 && known[0] == base[0],
        "{known:?}: the eyes {eye_m:?} over the base {base:?}"
    );
    assert!(
        eye_m[1] < base[1] + EYE_M - 0.5,
        "the threat looks from lower than a standing body's eyes over the seat"
    );
}

#[test]
fn query_cover_weighs_where_a_seated_character_sits_as_it_sits() {
    // The wall's top: over both lines from the threat to the seated body where they enter
    // the wall, and under the line to the eyes of a standing body on the ground under the
    // seat where it leaves it: that body is in view then, whatever its chest.
    let mut s = playing(None);
    seat(&mut s, "Low");
    let low = entity(&mut s, "Low");
    let base = at(&low["position"]);
    let eye = at(&low["seated"]["eye_m"]);
    let chest = [eye[0], eye[1] - (EYE_M - CHEST_M), eye[2]];
    let under = [eye, chest]
        .iter()
        .map(|to| height_at(THREAT_AT, *to, WALL_Z - 0.15))
        .fold(f64::MIN, f64::max);
    let over = height_at(THREAT_AT, [base[0], EYE_M, base[2]], WALL_Z + 0.15);
    assert!(under < over, "a wall fits between {under} and {over}");
    let mut s = playing(Some(0.5 * (under + over)));
    seat(&mut s, "Low");
    seat(&mut s, "Plain");
    let here = |s: &mut Session, who: &str| {
        s.run("query.cover", &json!({"entity": who, "threat": THREAT_AT}))
            .unwrap()["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["source"] == "here")
            .cloned()
            .unwrap_or_else(|| panic!("where {who} sits is a candidate"))
    };
    // Where it sits, it is hidden: its eyes and its chest are those of a seated body.
    let low = here(&mut s, "Low");
    assert_eq!(low["protection"], 1.0, "{low}");
    // The seat beside it, without the fields: a standing body's over the ground under the
    // seat, in plain view over the wall.
    let plain = here(&mut s, "Plain");
    assert_eq!(plain["protection"], 0.0, "{plain}");
}

#[test]
fn gm_sight_looks_from_where_the_one_seated_has_its_eyes() {
    let mut s = playing(None);
    seat(&mut s, "Low");
    let eye_m = at(&entity(&mut s, "Low")["seated"]["eye_m"]);
    let r = s.run("gm.sight", &json!({"from": "Low"})).unwrap();
    // The answer of `gm.sight` rounds its numbers to centimetres.
    let cm = |v: f64| (v * 100.0).round() / 100.0;
    assert_eq!(
        r["eye"],
        json!([cm(eye_m[0]), cm(eye_m[1]), cm(eye_m[2])]),
        "{}",
        r["eye"]
    );
    assert!(
        r["characters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "Enemy"),
        "it sees the enemy from there: {}",
        r["characters"]
    );
}
