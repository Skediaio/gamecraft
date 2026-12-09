//! Sight under water through the commands (`docs/design/water.md`, *Sight under water*):
//! `query.line_of_sight` says how many metres of its line lie under the surface of a water,
//! which waters they are and what they leave of the visibility; `water.add` and `water.set`
//! take `visibility_m` and refuse what is not a distance, naming it; `gm.sight` lists a diver
//! 3 m under clear water, with those metres, and not one 15 m under, while editing as while
//! playing; and the default is left out of the document, so a water written before reads and
//! is written as it was.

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

/// A flat field by day, 256 m square, without entities.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    ok(
        &mut s,
        "terrain.set",
        &json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: &Value) -> Value {
    s.run(c, p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A pond `level_m` deep from x = 10 to 40 and z = -5 to 5, `visibility_m` clear when said,
/// else the default.
fn pond(level_m: f64, visibility_m: Option<f64>) -> Value {
    let mut p = json!({
        "name": "Pond",
        "level_m": level_m,
        "outline": [[10, -5], [40, -5], [40, 5], [10, 5]],
    });
    if let Some(visibility_m) = visibility_m {
        p["visibility_m"] = json!(visibility_m);
    }
    p
}

/// `query.line_of_sight` from (0, `y`, 0) to (`to_x`, `y`, 0): the shore to a point in the
/// pond, at the height of a standing character's eyes unless said otherwise.
fn line(s: &mut Session, y: f64, to_x: f64) -> Value {
    ok(
        s,
        "query.line_of_sight",
        &json!({"from": [0, y, 0], "to": [to_x, y, 0]}),
    )
}

#[test]
fn a_line_of_sight_says_how_far_it_lies_under_water_and_what_the_water_leaves() {
    let mut s = field();
    // Without water: nothing of the line is under it, and the answer is as it was.
    let r = line(&mut s, 1.65, 25.0);
    assert_eq!(r["clear"], json!(true), "{r}");
    assert_eq!(r["distance_m"], json!(25.0));
    assert_eq!(r["visibility"], json!(1.0));
    assert_eq!(r["under_water_m"], json!(0.0));
    assert_eq!(r["water"], json!([]), "{r}");

    // A pond 3 m deep, clear (10 m): its answer says the default.
    let added = ok(&mut s, "water.add", &pond(3.0, None));
    assert_eq!(added["visibility_m"], json!(10.0), "{added}");
    let pond_id = added["id"].as_u64().unwrap();
    // From the shore to a point 15 m into it, 1.35 m under its surface: the line is clear (a
    // ray is not stopped by the surface), 15 m of it lie under water, a murk of 1.5, and
    // nothing of the visibility is left.
    let r = line(&mut s, 1.65, 25.0);
    assert_eq!(r["clear"], json!(true), "{r}");
    assert!(near(num(&r["under_water_m"]), 15.0), "{r}");
    assert_eq!(r["visibility"], json!(0.0), "{r}");
    let water = r["water"].as_array().unwrap();
    assert_eq!(water.len(), 1, "{r}");
    assert_eq!(water[0]["entity"], json!(pond_id));
    assert_eq!(water[0]["name"], json!("Pond"));
    assert!(near(num(&water[0]["length_m"]), 15.0), "{r}");
    assert_eq!(water[0]["visibility_m"], json!(10.0));
    // The reverse way, from under the water to the shore, is the same path.
    let back = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [25, 1.65, 0], "to": [0, 1.65, 0]}),
    );
    assert!(near(num(&back["under_water_m"]), 15.0), "{back}");
    assert_eq!(back["visibility"], json!(0.0), "{back}");
    assert_eq!(back["water"].as_array().unwrap().len(), 1);
    // A short path, 3 m under: a murk of 0.3, 0.7 of the visibility.
    let r = line(&mut s, 1.65, 13.0);
    assert!(near(num(&r["under_water_m"]), 3.0), "{r}");
    assert!(near(num(&r["visibility"]), 0.7), "{r}");
    // With plants asked for, the water counts the same.
    let with_plants = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [0, 1.65, 0], "to": [13, 1.65, 0], "plants": true}),
    );
    assert_eq!(with_plants["under_water_m"], r["under_water_m"]);
    assert_eq!(with_plants["visibility"], r["visibility"]);
    // Above the surface: no water, whatever lies below.
    let r = line(&mut s, 5.0, 25.0);
    assert_eq!(r["under_water_m"], json!(0.0), "{r}");
    assert_eq!(r["visibility"], json!(1.0));
    assert_eq!(r["water"], json!([]));
    // From the air down to half a metre above the pond's bed: under its surface from x = 10
    // (the middle of the way, where it crosses the level 3 m up: 2.5 m of 4.5 m) to the end:
    // sqrt(10^2 + 2.25^2) = 10.25 m, more than the 10 m the water is clear.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [0, 5, 0], "to": [20, 0.5, 0]}),
    );
    assert_eq!(r["clear"], json!(true), "{r}");
    assert!(near(num(&r["under_water_m"]), 106.0625f64.sqrt()), "{r}");
    assert_eq!(r["visibility"], json!(0.0), "{r}");
    // Across the shallow pond of the next one (1.2 m deep): the eyes are above its surface.
    let mut shallow = field();
    ok(&mut shallow, "water.add", &pond(1.2, None));
    let r = line(&mut shallow, 1.65, 25.0);
    assert_eq!(r["under_water_m"], json!(0.0), "{r}");
    assert_eq!(r["visibility"], json!(1.0), "{r}");
    assert_eq!(r["water"], json!([]));
    // Murky water (2 m): three metres of it leave nothing.
    let mut murky = field();
    ok(&mut murky, "water.add", &pond(3.0, Some(2.0)));
    let r = line(&mut murky, 1.65, 13.0);
    assert!(near(num(&r["under_water_m"]), 3.0), "{r}");
    assert_eq!(r["visibility"], json!(0.0), "{r}");
    assert_eq!(r["water"][0]["visibility_m"], json!(2.0), "{r}");
    let r = line(&mut murky, 1.65, 11.0);
    assert!(near(num(&r["visibility"]), 0.5), "{r}");
    // A wall in the way: the line is blocked, and the water is still said of it.
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Wall", "at": [5, 0], "components": [
            {"type": "shape", "kind": "box", "size": [1, 6, 10], "solid": true}]}),
    );
    let r = line(&mut s, 1.65, 25.0);
    assert_eq!(r["clear"], json!(false), "{r}");
    assert_eq!(r["blocked_by"]["name"], json!("Wall"), "{r}");
    assert!(near(num(&r["under_water_m"]), 15.0), "{r}");
    // Over the wall, above the water: clear, and no water on the line.
    let r = line(&mut s, 7.0, 25.0);
    assert_eq!(r["clear"], json!(true), "{r}");
    assert_eq!(r["under_water_m"], json!(0.0), "{r}");
}

#[test]
fn water_add_and_water_set_take_the_visibility_and_refuse_what_is_not_a_distance() {
    let mut s = field();
    // Said: in the answer, on the entity, and in the document.
    let added = ok(&mut s, "water.add", &pond(3.0, Some(2.5)));
    assert_eq!(added["visibility_m"], json!(2.5), "{added}");
    let e = ok(&mut s, "entity.get", &json!({"id": "Pond"}));
    assert_eq!(e["components"][0]["visibility_m"], json!(2.5), "{e}");
    assert!(
        s.document()
            .to_json()
            .unwrap()
            .contains(r#""visibility_m": 2.5"#),
        "said, so it is in the file"
    );
    // Changed alone, and kept when something else changes.
    let edited = ok(
        &mut s,
        "water.set",
        &json!({"id": "Pond", "visibility_m": 1.5}),
    );
    assert_eq!(edited["visibility_m"], json!(1.5), "{edited}");
    let edited = ok(&mut s, "water.set", &json!({"id": "Pond", "level_m": 3.2}));
    assert_eq!(edited["level_m"], json!(3.2));
    assert_eq!(edited["visibility_m"], json!(1.5), "kept: {edited}");
    // The default is not said: left out of the document, so every water made before is the
    // text it was.
    let mut brook = pond(0.5, None);
    brook["name"] = json!("Brook");
    let added = ok(&mut s, "water.add", &brook);
    assert_eq!(
        added["visibility_m"],
        json!(10.0),
        "the default is answered"
    );
    let e = ok(&mut s, "entity.get", &json!({"id": "Brook"}));
    assert!(e["components"][0].get("visibility_m").is_none(), "{e}");
    // A river's is the water's too: said beside its block, kept through its fields, and kept
    // when it becomes an area.
    let added = ok(
        &mut s,
        "water.add",
        &json!({"name": "River", "level_m": 1, "visibility_m": 3, "river": {
            "points": [[50, -20], [50, 20]], "levels_m": [0, -1]}}),
    );
    assert_eq!(added["visibility_m"], json!(3.0), "{added}");
    let e = ok(&mut s, "entity.get", &json!({"id": "River"}));
    assert_eq!(e["components"][0]["visibility_m"], json!(3.0), "{e}");
    let edited = ok(
        &mut s,
        "water.set",
        &json!({"id": "River", "river": {"speed_mps": 1}}),
    );
    assert_eq!(edited["visibility_m"], json!(3.0), "{edited}");
    let edited = ok(
        &mut s,
        "water.set",
        &json!({"id": "River", "visibility_m": 4}),
    );
    assert_eq!(edited["visibility_m"], json!(4.0), "{edited}");
    let edited = ok(
        &mut s,
        "water.set",
        &json!({"id": "River", "outline": [[45, -2], [55, -2], [55, 2], [45, 2]]}),
    );
    assert_eq!(edited["area_m2"], json!(40.0), "{edited}");
    assert_eq!(edited["visibility_m"], json!(4.0), "{edited}");
    // Setting the default back takes it out of the document again.
    ok(
        &mut s,
        "water.set",
        &json!({"id": "River", "visibility_m": 10}),
    );
    let e = ok(&mut s, "entity.get", &json!({"id": "River"}));
    assert!(e["components"][0].get("visibility_m").is_none(), "{e}");
    // Not a distance, out of range, or not a number: refused, the field named, and nothing
    // changes.
    let text = s.document().to_json().unwrap();
    for (command, params, needles) in [
        (
            "water.add",
            json!({"name": "Bad", "visibility_m": 0, "outline": pond(1.0, None)["outline"].clone()}),
            &["`visibility_m` is 0", "0.1 to 1000"][..],
        ),
        (
            "water.add",
            json!({"name": "Bad", "visibility_m": -1, "outline": pond(1.0, None)["outline"].clone()}),
            &["`visibility_m` is -1"][..],
        ),
        (
            "water.add",
            json!({"name": "Bad", "visibility_m": 1001}),
            &["`visibility_m` is 1001", "1000"][..],
        ),
        (
            "water.add",
            json!({"name": "Bad", "visibility_m": "three"}),
            &["visibility_m"][..],
        ),
        (
            "water.set",
            json!({"id": "Pond", "visibility_m": 0.05}),
            &["`visibility_m` is 0.05", "0.1 to 1000"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water",
                "visibility_m": -1}]}),
            &["water.visibility_m", "0.1 to 1000"][..],
        ),
        (
            "entity.set_component",
            json!({"id": "Pond", "component": {"type": "water", "visibility_m": 1001}}),
            &["water.visibility_m", "0.1 to 1000"][..],
        ),
    ] {
        refuse(&mut s, command, params, needles);
    }
    assert_eq!(s.document().to_json().unwrap(), text);
}

/// A guard at the origin facing north, with a behaviour, and a pond 3 m deep and
/// `visibility_m` clear from z = -40 to -10; two blue divers on its bed, one 3 m and one 15 m
/// of the line under water.
fn guard_over_a_pond(visibility_m: Option<f64>) -> Session {
    let mut s = field();
    let mut water = json!({
        "name": "Pond",
        "level_m": 3,
        "outline": [[-5, -40], [5, -40], [5, -10], [-5, -10]],
    });
    if let Some(visibility_m) = visibility_m {
        water["visibility_m"] = json!(visibility_m);
    }
    ok(&mut s, "water.add", &water);
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Guard", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Near", "at": [0, -13], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:blue"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        &json!({"name": "Far", "at": [0, -25], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:blue"]}]}),
    );
    s
}

/// The characters `gm.sight` lists, by name: (name, visibility, metres under water).
fn seen(s: &mut Session) -> Vec<(String, f64, f64)> {
    ok(s, "gm.sight", &json!({"from": "Guard"}))["characters"]
        .as_array()
        .cloned()
        .unwrap()
        .into_iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_owned(),
                num(&c["visibility"]),
                num(&c["under_water_m"]),
            )
        })
        .collect()
}

#[test]
fn gm_sight_lists_a_diver_near_under_water_and_not_one_far_under() {
    // While editing.
    let mut s = guard_over_a_pond(None);
    assert_eq!(
        seen(&mut s),
        vec![("Near".to_owned(), 0.7, 3.0)],
        "15 m under clear water is not seen; 3 m leaves 0.7 of the range"
    );
    // And while playing.
    ok(&mut s, "sim.start", &json!({}));
    ok(&mut s, "sim.step", &json!({"seconds": 1}));
    assert_eq!(seen(&mut s), vec![("Near".to_owned(), 0.7, 3.0)]);
    // The simulation's own perception agrees: the overview says the guard sees the near
    // diver and nobody else.
    let near = ok(&mut s, "entity.get", &json!({"id": "Near"}))["id"].clone();
    let o = ok(&mut s, "gm.overview", &json!({}));
    let guard = o["characters"]
        .as_array()
        .and_then(|cs| cs.iter().find(|c| c["name"] == json!("Guard")))
        .cloned()
        .unwrap_or(Value::Null);
    assert_eq!(guard["sees"], json!([near]), "{guard}");
    // Murky water (2 m): the near one is hidden too.
    let mut s = guard_over_a_pond(Some(2.0));
    assert_eq!(seen(&mut s), vec![], "3 m under murky water: nothing seen");
}

/// The document of a small world as it was written before `water.visibility_m` existed.
const BEFORE_VISIBILITY: &str = r#"{"gamecraft": 1, "name": "Before", "seed": 3,
  "next_entity_id": 2, "entities": [
    {"id": 1, "name": "Pond", "position": [25.0, 3.0, 0.0], "rotation_y_deg": 0.0, "scale": 1.0,
     "components": [{"type": "water", "outline": [[-15.0, -5.0], [15.0, -5.0], [15.0, 5.0], [-15.0, 5.0]],
                     "flow": [0.5, 0.0]}]}
  ]}"#;

#[test]
fn a_water_from_before_the_visibility_keeps_its_text() {
    let mut s = Session::new(World::from_json(BEFORE_VISIBILITY).unwrap());
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("visibility_m"), "{text}");
    // The line over it is read with the default: 10 m clear.
    let r = ok(
        &mut s,
        "query.line_of_sight",
        &json!({"from": [0, 1.65, 0], "to": [25, 1.65, 0]}),
    );
    assert!(near(num(&r["under_water_m"]), 15.0), "{r}");
    assert_eq!(r["water"][0]["visibility_m"], json!(10.0), "{r}");
    // Said once, it is in the file after the flow, and it reads back.
    ok(
        &mut s,
        "water.set",
        &json!({"id": "Pond", "visibility_m": 2}),
    );
    let text = s.document().to_json().unwrap();
    let at_flow = text.find(r#""flow""#).unwrap();
    let at_visibility = text.find(r#""visibility_m": 2.0"#).unwrap();
    assert!(at_flow < at_visibility, "after the flow: {text}");
    let again = World::from_json(&text).unwrap();
    assert_eq!(again.to_json().unwrap(), text);
    assert_eq!(
        again
            .entity(gamecraft_world::EntityId(1))
            .and_then(|e| e.water())
            .map(|w| w.visibility_m),
        Some(2.0)
    );
}
