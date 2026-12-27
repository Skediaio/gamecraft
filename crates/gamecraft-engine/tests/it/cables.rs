//! Cables through the commands: `entity.add`, `entity.set_component` and `entity.get` carry a
//! cable and the file keeps it; `component.list` describes it; a bad cable is refused naming
//! the field and changes nothing; a cable collides with nothing and no ray hits it; a world
//! without cables keeps its state hash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse};
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A pole: a box 0.3 m wide and 8 m tall standing on the ground at (`x`, 0, `z`); its id.
fn pole(s: &mut Session, name: &str, x: f64, z: f64) -> Value {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": [x, 0, z],
            "components": [{"type": "shape", "kind": "box", "size": [0.3, 8, 0.3],
                            "color": [0.4, 0.3, 0.2]}],
        }),
    )
    .unwrap()["id"]
        .clone()
}

/// A colour as the file writes it: `f32`, widened to the `f64` of JSON.
fn rgb(c: [f32; 3]) -> Value {
    Value::Array(c.iter().map(|&v| json!(f64::from(v))).collect())
}

fn component_of(s: &mut Session, id: &Value) -> Value {
    s.run("entity.get", &json!({"id": id})).unwrap()["components"][0].clone()
}

#[test]
fn entity_add_set_and_get_carry_a_cable_and_the_file_keeps_it() {
    let mut s = flat();
    let a = pole(&mut s, "Pole a", 0.0, 0.0);
    let b = pole(&mut s, "Pole b", 30.0, 0.0);
    let line = s
        .run(
            "entity.add",
            &json!({
                "name": "Line",
                "position": [15, 0, 0],
                "components": [{"type": "cable", "from_entity": a, "from": [0, 8, 0],
                                "to_entity": b, "to": [0, 8, 0], "sag_m": 1.5,
                                "color": [0.02, 0.02, 0.02]}],
            }),
        )
        .unwrap();
    let id = &line["id"];
    assert_eq!(
        component_of(&mut s, id),
        json!({
            "type": "cable",
            "from_entity": a,
            "from": [0.0, 8.0, 0.0],
            "to_entity": b,
            "to": [0.0, 8.0, 0.0],
            "sag_m": 1.5,
            "radius_m": 0.02,
            "color": rgb([0.02; 3]),
        }),
        "{line}"
    );
    // entity.set_component replaces it where it is; undo takes that back.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "cable", "from_entity": a, "from": [0, 8, 0],
                                        "to_entity": b, "to": [0, 8, 0], "sag_m": 2.5}}),
    )
    .unwrap();
    let cable = component_of(&mut s, id);
    assert_eq!(cable["sag_m"], json!(2.5));
    assert_eq!(cable["color"], rgb([0.05; 3]), "the default again");
    s.undo().unwrap();
    assert_eq!(component_of(&mut s, id)["sag_m"], json!(1.5));
    // entity.set moves the cable's own entity (not its ends) as any other.
    s.run("entity.set", &json!({"id": id, "position": [15, 1, 4]}))
        .unwrap();
    assert_eq!(component_of(&mut s, id)["to_entity"], b);
    // The file keeps it, and reads back as the same document.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"type\": \"cable\""), "{text}");
    assert_eq!(World::from_json(&text).unwrap(), *s.document());
    // Off with its component alone; the entity stays.
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "cable"}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"], json!([]), "{e}");
    assert_eq!(e["name"], json!("Line"));
    s.undo().unwrap();
    assert_eq!(component_of(&mut s, id)["type"], json!("cable"));
}

#[test]
fn a_cable_whose_end_entity_is_not_in_the_world_is_kept() {
    // A cable may name an entity that is gone (a pole removed) or not there yet: the document
    // keeps it, and only the picture says that it is not drawn.
    let mut s = flat();
    let line = s
        .run(
            "entity.add",
            &json!({"name": "Drop", "position": [0, 0, 0], "components": [
                {"type": "cable", "to_entity": 4242, "to": [0, 4, 0]}]}),
        )
        .unwrap();
    assert_eq!(component_of(&mut s, &line["id"])["to_entity"], json!(4242));
    assert_eq!(s.document().entity_count(), 1);
    // Removing a pole its cable hangs on does not take the cable: it is simply not drawn.
    let a = pole(&mut s, "Pole", 0.0, 0.0);
    let drop_line = s
        .run(
            "entity.add",
            &json!({"name": "Drop", "position": [2, 0, 0], "components": [
                {"type": "cable", "from_entity": a, "from": [0, 8, 0]}]}),
        )
        .unwrap();
    s.run("entity.remove", &json!({"id": a})).unwrap();
    let kept = component_of(&mut s, &drop_line["id"]);
    assert_eq!(kept["from_entity"], a, "{kept}");
}

#[test]
fn a_bad_cable_is_refused_naming_the_field() {
    let mut s = flat();
    for (cable, needles) in [
        (
            json!({"type": "cable", "to": [10, 0, 0], "sag_m": -0.5}),
            &["cable.sag_m"][..],
        ),
        (
            json!({"type": "cable", "to": [10, 0, 0], "radius_m": 0}),
            &["cable.radius_m"][..],
        ),
        (
            json!({"type": "cable", "to": [10, 0, 0], "color": [2, 0, 0]}),
            &["cable.color[0]"][..],
        ),
        // Both ends the entity's own position.
        (json!({"type": "cable"}), &["cable.to", "same point"][..]),
        // An unknown field, and a wrong shape.
        (
            json!({"type": "cable", "to": [10, 0, 0], "material": "copper"}),
            &["cable", "material"][..],
        ),
        (json!({"type": "cable", "to": [10, 0]}), &["cable"][..]),
    ] {
        refuse(
            &mut s,
            "entity.add",
            json!({"position": [0, 0, 0], "components": [cable]}),
            needles,
        );
    }
    // The nearest known type is offered for a misspelt one.
    refuse(
        &mut s,
        "entity.add",
        json!({"position": [0, 0, 0], "components": [{"type": "cabble", "to": [1, 0, 0]}]}),
        &["cabble", "cable"],
    );
}

#[test]
fn component_list_describes_the_cable() {
    let mut s = example();
    let list = s.run("component.list", &json!({})).unwrap();
    let cable = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "cable")
        .unwrap_or_else(|| panic!("{list}"));
    let field = |name: &str| -> Value {
        cable["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == json!(name))
            .unwrap_or_else(|| panic!("{name}: {cable}"))
            .clone()
    };
    assert_eq!(field("from")["default"], json!([0.0, 0.0, 0.0]));
    assert_eq!(field("to")["default"], json!([0.0, 0.0, 0.0]));
    assert_eq!(field("sag_m")["default"], json!(0.0));
    assert_eq!(field("sag_m")["unit"], json!("m"));
    assert_eq!(field("radius_m")["default"], json!(0.02));
    assert_eq!(field("radius_m")["unit"], json!("m"));
    assert_eq!(field("color")["default"], rgb([0.05; 3]));
    // An end's entity is left out for the cable's own: the doc says so.
    for name in ["from_entity", "to_entity"] {
        assert_eq!(field(name)["default"], json!(null), "{name}");
        assert!(
            field(name)["doc"]
                .as_str()
                .unwrap()
                .contains("the cable's own entity"),
            "{}",
            field(name)["doc"]
        );
    }
    assert!(
        cable["summary"]
            .as_str()
            .unwrap()
            .contains("no ray hits it")
    );
    // The example is one entity.add takes, and shows every field.
    let names: Vec<&str> = cable["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    for name in &names {
        assert!(cable["example"].get(name).is_some(), "{name}");
    }
    let added = s.run(
        "entity.add",
        &json!({"position": [0, 0, 0], "components": [cable["example"].clone()]}),
    );
    assert!(
        added.is_ok(),
        "{}",
        added.err().map(|e| e.to_string()).unwrap_or_default()
    );
}

#[test]
fn a_cable_is_hit_by_no_ray_and_blocks_no_one() {
    // A wire at chest height across the walker's path, from x = -5 to x = 5.
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "Wire", "position": [0, 1, 0], "components": [
            {"type": "cable", "from": [-5, 0, 0], "to": [5, 0, 0], "sag_m": 0.2,
             "radius_m": 0.3}]}),
    )
    .unwrap();
    let hit = s
        .run(
            "query.raycast",
            &json!({"origin": [-10, 1, 0], "direction": [1, 0, 0], "max_m": 20}),
        )
        .unwrap();
    assert_eq!(
        hit,
        json!({"hit": false}),
        "a ray passes through a cable: {hit}"
    );
    let sight = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10, 1, 0], "to": [10, 1, 0]}),
        )
        .unwrap();
    assert_eq!(sight["clear"], json!(true), "{sight}");
    assert!(sight.get("blocked_by").is_none(), "{sight}");
    assert_eq!(sight["distance_m"], json!(20.0), "{sight}");
    // A character walks through it as if it were not there: the same walk, to the bit.
    let walker =
        json!({"name": "Walker", "position": [-3, 0, 0], "components": [{"type": "character"}]});
    s.run("entity.add", &walker).unwrap();
    let mut reference = flat();
    reference.run("entity.add", &walker).unwrap();
    for t in [&mut s, &mut reference] {
        t.run("sim.start", &json!({})).unwrap();
        t.run(
            "sim.input",
            &json!({"entity": "Walker", "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
        t.run("sim.step", &json!({"seconds": 3})).unwrap();
    }
    let now = s.run("sim.state", &json!({})).unwrap();
    let then = reference.run("sim.state", &json!({})).unwrap();
    let a = &now["characters"][0];
    let b = &then["characters"][0];
    for key in ["position", "velocity", "grounded"] {
        assert_eq!(a[key], b[key], "{key}");
    }
    assert!(
        a["position"][0].as_f64().unwrap() > 1.0,
        "past the wire: {a}"
    );
}

#[test]
fn the_game_master_hangs_a_cable_while_playing() {
    let mut s = example();
    s.run("sim.start", &json!({})).unwrap();
    let a = s
        .run(
            "entity.add",
            &json!({"name": "Pole", "at": [20, 20], "components": [
                {"type": "shape", "kind": "cylinder", "size": [0.3, 8, 0.3]}]}),
        )
        .unwrap();
    let b = s
        .run(
            "entity.add",
            &json!({"name": "Pole", "at": [20, 40], "components": [
                {"type": "shape", "kind": "cylinder", "size": [0.3, 8, 0.3]}]}),
        )
        .unwrap();
    let line = s
        .run(
            "entity.add",
            &json!({"name": "Line", "at": [20, 30], "components": [
                {"type": "cable", "from_entity": a["id"], "from": [0, 8, 0],
                 "to_entity": b["id"], "to": [0, 8, 0], "sag_m": 1}]}),
        )
        .unwrap();
    let e = s.run("entity.get", &json!({"id": line["id"]})).unwrap();
    assert_eq!(e["components"][0]["type"], json!("cable"));
    // It is on the running world, not in the document, and the ticks go on.
    assert_eq!(s.document().entity_count(), example_world().entity_count());
    let state = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert_eq!(state["tick"], json!(30));
}

/// The hash of the example world after 120 ticks of play, as the code gave it before the
/// `cable` component existed (the test failed on that code with this value, twice), with the
/// `collapse` block taken off its character (`design/death.md`, 2026-12-25): the document is in
/// the state hash, and the block is the only thing the example gained. With the block the play
/// gives [`HASH_WITH_THE_FALL`]. A world without cables must keep the first.
const HASH_BEFORE_CABLES: &str = "65917cbe9107d60d";
const HASH_WITH_THE_FALL: &str = "623bb1a1527974ac";

#[test]
fn a_world_without_cables_keeps_its_state_hash() {
    for ticks in [1, 120] {
        let mut s = example();
        s.run("sim.start", &json!({})).unwrap();
        let state = s.run("sim.step", &json!({"ticks": ticks})).unwrap();
        assert_eq!(state["tick"], json!(ticks));
        if ticks == 120 {
            assert_eq!(state["hash"], json!(HASH_WITH_THE_FALL));
        }
    }
    let mut world = example_world();
    let men: Vec<_> = world
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect();
    for id in men {
        world
            .entity_mut(id)
            .and_then(|e| e.character_mut())
            .unwrap()
            .collapse = None;
    }
    let mut s = Session::new(world);
    s.run("sim.start", &json!({})).unwrap();
    let state = s.run("sim.step", &json!({"ticks": 120})).unwrap();
    assert_eq!(state["hash"], json!(HASH_BEFORE_CABLES));
}
