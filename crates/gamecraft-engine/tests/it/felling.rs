//! The felling and breaking commands (`docs/design/physics.md`, *Felling and breaking*):
//! `plant.fell` and `entity.break` edit the document (one undo step each) and the running
//! world: a felled oak records its felling and gets a stump and a trunk that falls while the
//! world plays, until it lies; a breakable crate goes and its pieces fly, and one brought to
//! no health breaks by itself; what cannot be felled or broken is refused, naming the
//! parameter and the nearest valid value; an oak with `health` is shot down at its trunk by
//! `sim.input` fire and a trigger on its `plant_felled` fires, and one without `health` is
//! hit at its trunk all the same and takes nothing.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{example, playing, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{WOOD_DENSITY_DEFAULT_KG_M3, World};
use serde_json::{Value, json};

/// The example world's oak and crate.
const OAK: &str = "Oak";
const CRATE: &str = "Crate";

/// The `plant` component of the entity `name` as `entity.get` shows it.
fn plant_of(s: &mut Session, name: &str) -> Value {
    let components = s.run("entity.get", &json!({"id": name})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    components
        .into_iter()
        .find(|c| c["type"] == "plant")
        .expect("a plant component")
}

/// The `shape` component of the entity `name` as `entity.get` shows it, `None` without one.
fn shape_of(s: &mut Session, name: &str) -> Option<Value> {
    let components = s.run("entity.get", &json!({"id": name})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    components
        .into_iter()
        .find(|c| c["type"] == "shape")
        .map(|mut shape| {
            shape.as_object_mut().unwrap().remove("type");
            shape
        })
}

/// The body of the entity `id` in `sim.state`'s `bodies`.
fn body_of(s: &mut Session, id: u64) -> Value {
    let state = s.run("sim.state", &json!({})).unwrap();
    state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == id)
        .cloned()
        .unwrap_or_else(|| panic!("no body {id} in {}", state["bodies"]))
}

/// Steps until `done` says so, at most `most` ticks at a time; the ticks it took.
fn step_until(s: &mut Session, mut done: impl FnMut(&mut Session) -> bool, most: u32) -> u32 {
    let mut ticks = 0;
    while !done(s) && ticks < most {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
        ticks += 1;
    }
    ticks
}

/// A document with the crate on the ground, breakable into `count` pieces from `seed`, on a
/// session that is not playing.
fn with_breakable(count: u32, seed: u64) -> Session {
    let mut s = example();
    s.run("entity.snap_to_ground", &json!({"id": CRATE}))
        .unwrap();
    s.run(
        "entity.set_component",
        &json!({"id": CRATE, "component": {"type": "breakable", "count": count, "seed": seed}}),
    )
    .unwrap();
    s
}

#[test]
fn plant_fell_is_an_edit_of_the_document() {
    let mut s = example();
    assert!(plant_of(&mut s, OAK).get("felled").is_none());
    assert_eq!(undo_depth(&s), 0);
    let answer = s
        .run("plant.fell", &json!({"plant": OAK, "direction_deg": 90}))
        .unwrap();
    assert_eq!(answer["plant"], 2);
    let trunk = answer["trunk"].as_u64().unwrap();
    assert_eq!(answer["direction_deg"], 90.0);
    let length_m = answer["trunk_length_m"].as_f64().unwrap();
    let radius_m = answer["trunk_radius_m"].as_f64().unwrap();
    assert!(length_m > 2.0 && length_m < 40.0, "{answer}");
    assert!(radius_m > 0.05 && radius_m < 2.0, "{answer}");
    let mass_kg = answer["trunk_mass_kg"].as_f64().unwrap();
    let volume_m3 = std::f64::consts::PI * radius_m * radius_m * length_m;
    assert!(
        (mass_kg - volume_m3 * WOOD_DENSITY_DEFAULT_KG_M3).abs() < 1e-9 * mass_kg,
        "{mass_kg} for {volume_m3} m3"
    );
    assert!(
        answer["stump_height_m"].as_f64().unwrap() >= 0.3,
        "{answer}"
    );
    // The plant records its felling and is a stump: a solid cylinder as wide as the trunk.
    let plant = plant_of(&mut s, OAK);
    assert_eq!(plant["felled"]["direction_deg"], 90.0);
    assert_eq!(plant["felled"]["trunk"], trunk);
    assert!(plant.get("felled").unwrap().get("hinged").is_none());
    assert_eq!(plant["species"], "quercus-robur");
    let stump = shape_of(&mut s, OAK).unwrap();
    assert_eq!(stump["kind"], "cylinder");
    let width = stump["size"][0].as_f64().unwrap();
    assert!((width - 2.0 * radius_m).abs() < 1e-9, "{stump}");
    assert!(stump["solid"] == true, "{stump}");
    // The trunk is an entity of its own: a cylinder as long and as wide, with a body, on the
    // stump, leaning 5 degrees the way it falls.
    let trunk_entity = s.run("entity.get", &json!({"id": trunk})).unwrap();
    assert_eq!(trunk_entity["name"], "Oak trunk");
    let shape = shape_of(&mut s, &trunk.to_string()).unwrap();
    assert_eq!(shape["kind"], "cylinder");
    assert!(
        (shape["size"][1].as_f64().unwrap() - length_m).abs() < 1e-9,
        "{shape}"
    );
    assert!(
        (shape["size"][0].as_f64().unwrap() - 2.0 * radius_m).abs() < 1e-9,
        "{shape}"
    );
    let body = trunk_entity["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "body")
        .cloned()
        .unwrap();
    assert_eq!(body["mass_kg"], mass_kg);
    let oak = s.run("entity.get", &json!({"id": OAK})).unwrap();
    assert!(
        trunk_entity["position"][1].as_f64().unwrap() > oak["position"][1].as_f64().unwrap() + 0.3
    );
    assert_eq!(undo_depth(&s), 1);
    // The document keeps it, and one step takes it back and brings it again.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"felled\""), "the record is in the document");
    let count = s.document().entity_count();
    s.run("edit.undo", &json!({})).unwrap();
    assert!(plant_of(&mut s, OAK).get("felled").is_none());
    assert!(s.run("entity.get", &json!({"id": trunk})).is_err());
    assert!(
        shape_of(&mut s, OAK).is_none(),
        "the oak has its crown back"
    );
    s.run("edit.redo", &json!({})).unwrap();
    assert_eq!(plant_of(&mut s, OAK)["felled"]["trunk"], trunk);
    assert_eq!(s.document().entity_count(), count);
}

#[test]
fn a_felled_oak_falls_while_playing_until_it_lies() {
    let mut s = playing();
    let facing = s.run("entity.get", &json!({"id": OAK})).unwrap()["rotation_y_deg"]
        .as_f64()
        .unwrap();
    // A world without a felling has no `fellings` in its state: its text keeps its hash.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state.get("fellings").is_none(), "{state}");
    // Left out, the trunk falls the way the plant faces.
    let answer = s.run("plant.fell", &json!({"plant": OAK})).unwrap();
    assert_eq!(answer["direction_deg"], facing);
    let trunk = answer["trunk"].as_u64().unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["fellings"].as_array().unwrap().len(), 1);
    let felled = &state["fellings"][0];
    assert_eq!(felled["plant"], 2);
    assert_eq!(felled["trunk"], trunk);
    assert_eq!(felled["hinged"], true);
    // The oak's trunk is short and thick for its length: it starts past its balance, so the
    // lean is more than a slim trunk's 5 degrees.
    let start = felled["lean_deg"].as_f64().unwrap();
    assert!((4.9..45.0).contains(&start), "{felled}");
    assert_eq!(state["problems"], json!([]), "{}", state["problems"]);
    // It leans more and more, and is released once it lies: after a trunk of its length's
    // own time (the equation of a rod about the rim of its base), a few seconds for this one.
    let mut last = start;
    let ticks = step_until(
        &mut s,
        |s| {
            let state = s.run("sim.state", &json!({})).unwrap();
            let fellings = state["fellings"].as_array();
            if let Some(felled) = fellings.and_then(|fellings| fellings.first()) {
                let lean = felled["lean_deg"].as_f64().unwrap();
                assert!(
                    lean >= last - 1e-3,
                    "the trunk stood back up: {lean} from {last}"
                );
                last = lean;
                false
            } else {
                true
            }
        },
        900,
    );
    let fell_s = f64::from(ticks) / 60.0;
    assert!(
        fell_s > 0.5 && fell_s < 10.0,
        "the oak fell in {fell_s} s, {ticks} ticks"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        state.get("fellings").is_none(),
        "a released trunk is still listed: {state}"
    );
    assert_eq!(state["problems"], json!([]), "{}", state["problems"]);
    let plant = plant_of(&mut s, OAK);
    assert_eq!(plant["felled"]["hinged"], false, "released: {plant}");
    // It goes on as a free body, lands and lies: asleep, its top no higher than a trunk's
    // width over the ground it fell on.
    let settle = step_until(&mut s, |s| body_of(s, trunk)["sleeping"] == true, 600);
    assert!(settle < 600, "the trunk never came to rest");
    let body = body_of(&mut s, trunk);
    assert!(
        body["position"][1].as_f64().unwrap()
            < s.run("entity.get", &json!({"id": OAK})).unwrap()["position"][1]
                .as_f64()
                .unwrap()
                + 2.0,
        "the trunk hangs in the air: {body}"
    );
    let pitch = body["pitch_deg"].as_f64().unwrap();
    let roll = body["roll_deg"].as_f64().unwrap();
    assert!(
        pitch.abs() > 80.0 || roll.abs() > 80.0,
        "not lying: pitch {pitch}, roll {roll}"
    );
    // It is still in the document of the running world, released.
    let plant = plant_of(&mut s, OAK);
    assert_eq!(plant["felled"]["trunk"], trunk);
    assert_eq!(plant["felled"]["hinged"], false);
}

#[test]
fn plant_fell_at_takes_the_nearest_standing_plant() {
    let mut s = example();
    let oak = s.run("entity.get", &json!({"id": OAK})).unwrap();
    let [x, y, z] = [
        oak["position"][0].as_f64().unwrap(),
        oak["position"][1].as_f64().unwrap(),
        oak["position"][2].as_f64().unwrap(),
    ];
    // Too far: refused, naming the nearest plant and its distance; `reach_m` reaches it.
    let far = [x + 30.0, 0.0, z];
    let e = refuse(
        &mut s,
        "plant.fell",
        json!({"at": far}),
        &["`at`", "within 5 m", "2 (\"Oak\")", "30.0 m away"],
    );
    assert!(e.to_string().contains("reach_m"), "{e}");
    let answer = s
        .run(
            "plant.fell",
            &json!({"at": far, "reach_m": 31.0, "direction_deg": 0}),
        )
        .unwrap();
    assert_eq!(answer["plant"], 2);
    assert_eq!(answer["direction_deg"], 0.0);
    // Near: the one whose base is nearest, felled the way it faces.
    s.run("edit.undo", &json!({})).unwrap();
    let facing = oak["rotation_y_deg"].as_f64().unwrap();
    let answer = s
        .run("plant.fell", &json!({"at": [x + 2.0, y, z - 1.0]}))
        .unwrap();
    assert_eq!(answer["plant"], 2);
    assert_eq!(answer["direction_deg"], facing);
    // Felled, it is no standing plant: the point names nothing now.
    refuse(
        &mut s,
        "plant.fell",
        json!({"at": [x, y, z]}),
        &["`at`: the world has no standing plant with a trunk"],
    );
    // A world without a standing plant: the point names nothing.
    let mut bare = Session::new(gamecraft_world::World::new("Empty", 1));
    refuse(
        &mut bare,
        "plant.fell",
        json!({"at": [0.0, 0.0, 0.0]}),
        &["`at`", "no standing plant with a trunk"],
    );
}

#[test]
fn what_cannot_be_felled_is_refused_by_name_and_changes_nothing() {
    let mut s = example();
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": CRATE}),
        &["is no plant"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": 999}),
        &["`plant`", "999"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": OAK, "direction_deg": "north"}),
        &["`direction_deg` must be number, got the string"],
    );
    refuse(&mut s, "plant.fell", json!({}), &["give `plant`", "`at`"]);
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": OAK, "at": [8.0, 0.0, -10.0]}),
        &["not both"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"at": "Oak"}),
        &["`at` must be [x, y, z]"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"at": [8.0, 0.0, -10.0], "reach_m": 0}),
        &["`reach_m` must be a number above 0"],
    );
    // Felled once, it is a stump: a second felling would make a second trunk.
    s.run("plant.fell", &json!({"plant": OAK})).unwrap();
    let trunk = plant_of(&mut s, OAK)["felled"]["trunk"].as_u64().unwrap();
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": OAK, "direction_deg": 90}),
        &["felled already", "2 (\"Oak\")"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"at": [8.0, 0.0, -10.0]}),
        &["`at`: the world has no standing plant with a trunk"],
    );
    assert!(s.run("entity.get", &json!({"id": trunk})).is_ok());
    // A bush has no trunk: refused by name.
    let bush = gamecraft_engine::plants::species_table()
        .into_iter()
        .find(|(_, species)| species.trunk_radius_m.is_none())
        .map(|(id, _)| id)
        .expect("a species without a trunk");
    let mut s = example();
    s.run(
        "entity.add",
        &json!({"name": "Bush", "position": [20.0, 0.0, 20.0], "components": [{"type": "plant", "species": bush}]}),
    )
    .unwrap();
    let e = refuse(
        &mut s,
        "plant.fell",
        json!({"plant": "Bush"}),
        &["has no trunk to fell", "\"Bush\""],
    );
    assert!(e.to_string().contains("Bush"), "{e}");
}

#[test]
fn entity_break_replaces_a_breakable_by_its_pieces() {
    let mut s = with_breakable(5, 3);
    let color = shape_of(&mut s, CRATE).unwrap()["color"].clone();
    let answer = s.run("entity.break", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer["entity"], 1);
    assert_eq!(answer["name"], CRATE);
    assert_eq!(answer["volume_m3"], 1.0);
    let pieces = answer["pieces"].as_array().unwrap();
    assert_eq!(pieces.len(), 5);
    let summed: f64 = pieces
        .iter()
        .map(|p| p["volume_m3"].as_f64().unwrap())
        .sum();
    assert_eq!(summed, 1.0, "the volumes add up to the crate's, to the bit");
    assert!(s.run("entity.get", &json!({"id": CRATE})).is_err());
    assert_eq!(
        undo_depth(&s),
        3,
        "the ground, the component and the breaking"
    );
    for piece in pieces {
        let id = piece["entity"].as_u64().unwrap();
        let e = s.run("entity.get", &json!({"id": id})).unwrap();
        assert!(
            e["name"].as_str().unwrap().starts_with("Crate piece "),
            "{}",
            e["name"]
        );
        assert!(
            e["position"][0].as_f64().unwrap() >= -7.5
                && e["position"][0].as_f64().unwrap() <= -4.5
                && e["position"][2].as_f64().unwrap() >= 2.5
                && e["position"][2].as_f64().unwrap() <= 5.5,
            "a piece left the crate's place: {e}"
        );
        let side_m = piece["side_m"].as_f64().unwrap();
        assert!(side_m > 0.3 && side_m < 1.1, "{piece}");
        let shape = shape_of(&mut s, &id.to_string()).unwrap();
        assert_eq!(shape["kind"], "box");
        assert_eq!(shape["size"], json!([side_m, side_m, side_m]));
        assert_eq!(shape["color"], color);
        let body = e["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "body")
            .unwrap();
        // A body without a mass of its own (500 kg/m3): the material is left out.
        assert_eq!(body["mass_kg"], Value::Null, "{body}");
    }
    // One undo step takes the crate back and the pieces away; redo brings them again.
    let ids: Vec<u64> = pieces
        .iter()
        .map(|p| p["entity"].as_u64().unwrap())
        .collect();
    s.run("edit.undo", &json!({})).unwrap();
    assert!(s.run("entity.get", &json!({"id": CRATE})).is_ok());
    assert!(s.run("entity.get", &json!({"id": ids[0]})).is_err());
    s.run("edit.redo", &json!({})).unwrap();
    assert!(s.run("entity.get", &json!({"id": ids[0]})).is_ok());
    // The same seed: the same pieces.
    let again = with_breakable(5, 3);
    let mut again = again;
    let second = again
        .run("entity.break", &json!({"entity": CRATE}))
        .unwrap();
    assert_eq!(second, answer);
}

#[test]
fn pieces_fly_while_playing_and_a_breakable_at_no_health_breaks_by_itself() {
    let mut s = with_breakable(8, 0);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s.run("entity.break", &json!({"entity": CRATE})).unwrap();
    let pieces = answer["pieces"].as_array().unwrap();
    assert_eq!(pieces.len(), 8);
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    for piece in pieces {
        let body = body_of(&mut s, piece["entity"].as_u64().unwrap());
        assert_eq!(body["sleeping"], false, "{piece}");
        let speed: f64 = (0..3)
            .map(|at| body["velocity_mps"][at].as_f64().unwrap())
            .map(|v| v * v)
            .sum::<f64>()
            .sqrt();
        assert!(speed > 0.5, "{piece} at rest: {body}");
    }
    // They land and lie.
    let ticks = step_until(
        &mut s,
        |s| {
            pieces
                .iter()
                .all(|piece| body_of(s, piece["entity"].as_u64().unwrap())["sleeping"] == true)
        },
        900,
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        ticks < 900,
        "a piece never came to rest after {ticks} ticks: {}",
        state["bodies"]
    );
    assert_eq!(state["problems"], json!([]), "{}", state["problems"]);

    // A breakable brought to no health by a hit breaks by itself.
    let mut s = with_breakable(4, 1);
    s.run(
        "entity.set_component",
        &json!({"id": CRATE, "component": {"type": "health", "max": 100, "current": 100}}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(s.run("entity.get", &json!({"id": CRATE})).is_ok());
    // A hit's result, as the running world gets it: its health at 0.
    s.run(
        "entity.set_component",
        &json!({"id": CRATE, "component": {"type": "health", "max": 100, "current": 0}}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert!(s.run("entity.get", &json!({"id": CRATE})).is_err());
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(
        state["bodies"].as_array().unwrap().len(),
        4,
        "four pieces are bodies: {}",
        state["bodies"]
    );
    assert_eq!(state["problems"], json!([]), "{}", state["problems"]);
}

#[test]
fn what_cannot_be_broken_is_refused_by_name_and_changes_nothing() {
    let mut s = example();
    let e = refuse(
        &mut s,
        "entity.break",
        json!({"entity": CRATE}),
        &["not breakable", "1 (\"Crate\")", "breakable"],
    );
    assert!(e.to_string().contains("component"), "{e}");
    refuse(
        &mut s,
        "entity.break",
        json!({"entity": 999}),
        &["`entity`", "999"],
    );
    refuse(&mut s, "entity.break", json!({}), &["missing `entity`"]);
    // What has no shape to share out cannot be made breakable: the document refuses it, so
    // there is nothing for entity.break to meet.
    s.run(
        "entity.remove_component",
        &json!({"id": CRATE, "type": "shape"}),
    )
    .unwrap();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": CRATE, "component": {"type": "breakable"}}),
        &["shape"],
    );
    // The character is not breakable either.
    let mut s = example();
    refuse(
        &mut s,
        "entity.break",
        json!({"entity": "Scout"}),
        &["not breakable"],
    );
}

#[test]
fn the_catalog_documents_the_breakable_and_the_felled_plant() {
    let mut s = example();
    let list = s.run("component.list", &json!({})).unwrap();
    let kind = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == json!("breakable"))
        .unwrap();
    assert_eq!(
        kind["example"],
        json!({"type": "breakable", "count": 12, "seed": 4, "material": "granite"})
    );
    let fields = kind["fields"].as_array().unwrap();
    let names: Vec<&str> = fields.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["count", "seed", "material"]);
    let default =
        |name: &str| fields.iter().find(|f| f["name"] == json!(name)).unwrap()["default"].clone();
    assert_eq!(default("count"), json!(8));
    assert_eq!(default("seed"), json!(0));
    assert_eq!(default("material"), Value::Null);
    assert!(kind["summary"].as_str().unwrap().contains("entity.break"));
    // The minimal component and the example are accepted by entity.add, on an entity with a
    // shape, as they are.
    let mut with = example();
    let added = |with: &mut Session, name: &str, component: Value| {
        with.run(
            "entity.add",
            &json!({"name": name, "position": [0, 0, 0], "components": [{"type": "shape", "kind": "box"}, component]}),
        )
        .unwrap()["id"]
        .clone()
    };
    let minimal = added(&mut with, "Block", json!({"type": "breakable"}));
    let r = with.run("entity.get", &json!({"id": minimal})).unwrap();
    // The count and the seed are always written, as the engine writes a breakable back.
    assert_eq!(
        r["components"][1],
        json!({"type": "breakable", "count": 8, "seed": 0}),
        "{r}"
    );
    let rock = added(&mut with, "Rock", kind["example"].clone());
    let r = with.run("entity.get", &json!({"id": rock})).unwrap();
    assert_eq!(r["components"][1], kind["example"].clone(), "{r}");
    // The plant's felling is a field of the plant, and the two are commands.
    assert!(list.to_string().contains("felled"));
    let names: Vec<&str> = s.specs().iter().map(|spec| spec.name.as_str()).collect();
    assert!(names.contains(&"plant.fell") && names.contains(&"entity.break"));
}

/// The events of the kind `name` in a step's answer, in order.
fn events_of(step: &Value, name: &str) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == name)
        .cloned()
        .collect()
}

/// The value of the variable `name` of the running world.
fn var(s: &Session, name: &str) -> gamecraft_world::VarValue {
    s.current_world().vars[name].clone()
}

/// A session of the example world, playing, with three triggers: one on `plant_felled` for
/// the oak, one on `trunk_landed` for the oak, one on `entity_broken` for the crate by name,
/// each counting into a variable.
fn counting() -> Session {
    let mut s = with_breakable(8, 0);
    for name in ["oaks_down", "oaks_lying", "crates_broken"] {
        s.run("var.set", &json!({"name": name, "value": 0}))
            .unwrap();
    }
    for (id, event, target, var_name) in [
        ("cut", "plant_felled", OAK, "oaks_down"),
        ("lying", "trunk_landed", OAK, "oaks_lying"),
        ("broke", "entity_broken", CRATE, "crates_broken"),
    ] {
        s.run(
            "trigger.add",
            &json!({"id": id, "once": false, "when": {"event": event, "target": target},
                    "do": [{"command": "var.set", "params": {"name": var_name, "add": 1}}]}),
        )
        .unwrap();
    }
    s.run("sim.start", &json!({})).unwrap();
    s
}

#[test]
fn plant_fell_and_entity_break_are_said_once_and_triggers_match_them_by_name() {
    let mut s = counting();
    // The cut is said on the tick of the command, with the next events: once.
    let answer = s
        .run("plant.fell", &json!({"plant": OAK, "direction_deg": 90}))
        .unwrap();
    let trunk = answer["trunk"].as_u64().unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let felled = events_of(&step, "plant_felled");
    assert_eq!(felled.len(), 1, "{}", step["events"]);
    assert_eq!(
        felled[0]["tick"], 0,
        "said on the tick of the cut: {felled:?}"
    );
    assert_eq!(felled[0]["target"], 2, "{felled:?}");
    assert_eq!(felled[0]["trunk"], trunk, "{felled:?}");
    assert_eq!(felled[0]["direction_deg"], 90.0, "{felled:?}");
    assert!(felled[0].get("who").is_none(), "{felled:?}");
    assert_eq!(var(&s, "oaks_down"), gamecraft_world::VarValue::Number(1.0));
    // The trunk lands: said once, on the tick it first sleeps, and the trigger counts it.
    let mut landings = Vec::new();
    let mut awake_before = true;
    let mut ticks = 0;
    while ticks < 900 && landings.is_empty() {
        awake_before = body_of(&mut s, trunk)["sleeping"] == false;
        let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        landings.extend(events_of(&step, "trunk_landed"));
        ticks += 1;
    }
    assert_eq!(
        landings.len(),
        1,
        "the trunk never landed once: {landings:?}"
    );
    assert_eq!(landings[0]["target"], 2, "{landings:?}");
    assert_eq!(landings[0]["trunk"], trunk, "{landings:?}");
    // Events of a step carry the tick it stepped to: one more than the steps before it.
    let landed_on = ticks + 1;
    assert_eq!(landings[0]["tick"], landed_on, "{landings:?}");
    assert_eq!(body_of(&mut s, trunk)["sleeping"], true);
    assert!(awake_before, "the trunk slept before it was said to land");
    assert_eq!(
        var(&s, "oaks_lying"),
        gamecraft_world::VarValue::Number(1.0)
    );
    assert_eq!(
        events_of(
            &s.run("sim.step", &json!({"ticks": 60})).unwrap(),
            "trunk_landed"
        )
        .len(),
        0,
        "said again while it lies"
    );
    assert_eq!(
        var(&s, "oaks_lying"),
        gamecraft_world::VarValue::Number(1.0)
    );
    // The crate breaks: said on the tick of the command, with the next events, naming the
    // crate, its name and its pieces; the trigger matches it by name although the crate is
    // gone.
    let tick_before = s.live().map(|sim| sim.tick()).unwrap();
    let answer = s.run("entity.break", &json!({"entity": CRATE})).unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let broken = events_of(&step, "entity_broken");
    assert_eq!(broken.len(), 1, "{}", step["events"]);
    assert_eq!(broken[0]["target"], answer["entity"], "{broken:?}");
    assert_eq!(broken[0]["target"], 1, "{broken:?}");
    assert_eq!(broken[0]["name"], CRATE, "{broken:?}");
    assert_eq!(
        broken[0]["pieces"],
        answer["pieces"].as_array().unwrap().len()
    );
    assert_eq!(broken[0]["pieces"], 8, "{broken:?}");
    assert!(broken[0].get("who").is_none(), "{broken:?}");
    assert_eq!(broken[0]["tick"], tick_before, "{broken:?}");
    assert!(s.run("entity.get", &json!({"id": CRATE})).is_err());
    assert_eq!(
        var(&s, "crates_broken"),
        gamecraft_world::VarValue::Number(1.0)
    );
    // Nothing more of the three kinds while the pieces fly and lie.
    let step = s.run("sim.step", &json!({"ticks": 240})).unwrap();
    for event in ["plant_felled", "trunk_landed", "entity_broken"] {
        assert!(
            events_of(&step, event).is_empty(),
            "{event}: {}",
            step["events"]
        );
    }
    assert_eq!(
        var(&s, "crates_broken"),
        gamecraft_world::VarValue::Number(1.0)
    );
    // The game master's overview lists them.
    let overview = s.run("gm.overview", &json!({})).unwrap();
    let listed: Vec<&str> = overview["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["event"].as_str())
        .collect();
    assert!(listed.contains(&"plant_felled"), "{listed:?}");
    assert!(listed.contains(&"trunk_landed"), "{listed:?}");
    assert!(listed.contains(&"entity_broken"), "{listed:?}");
    // Recorded and replayed to the same hash.
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

#[test]
fn the_who_of_plant_fell_and_entity_break_is_the_character_that_did_it() {
    let mut s = with_breakable(4, 1);
    s.run("var.set", &json!({"name": "scout_did", "value": 0}))
        .unwrap();
    for event in ["plant_felled", "entity_broken"] {
        s.run(
            "trigger.add",
            &json!({"id": event, "once": false, "when": {"event": event, "who": "Scout"},
                    "do": [{"command": "var.set", "params": {"name": "scout_did", "add": 1}}]}),
        )
        .unwrap();
    }
    s.run("sim.start", &json!({})).unwrap();
    let scout = s.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("plant.fell", &json!({"plant": OAK, "who": "Scout"}))
        .unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let felled = events_of(&step, "plant_felled");
    assert_eq!(felled.len(), 1, "{}", step["events"]);
    assert_eq!(felled[0]["who"], scout, "{felled:?}");
    assert_eq!(var(&s, "scout_did"), gamecraft_world::VarValue::Number(1.0));
    s.run("entity.break", &json!({"entity": CRATE, "who": "Scout"}))
        .unwrap();
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let broken = events_of(&step, "entity_broken");
    assert_eq!(broken.len(), 1, "{}", step["events"]);
    assert_eq!(broken[0]["who"], scout, "{broken:?}");
    assert_eq!(broken[0]["pieces"], 4, "{broken:?}");
    assert_eq!(var(&s, "scout_did"), gamecraft_world::VarValue::Number(2.0));
    // A `who` that is no character is refused, naming it and the game master; an unknown one
    // is refused naming it too.
    let mut s = with_breakable(4, 1);
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": OAK, "who": CRATE}),
        &["`who`", "is no character", "game master"],
    );
    refuse(
        &mut s,
        "entity.break",
        json!({"entity": CRATE, "who": OAK}),
        &["`who`", "is no character", "game master"],
    );
    refuse(
        &mut s,
        "plant.fell",
        json!({"plant": OAK, "who": 999}),
        &["`who`", "999"],
    );
    // A trigger on the events may use `$who` and `$target`; one on `trunk_landed` has no
    // `$who`, and its `do` is refused naming it.
    s.run(
        "trigger.add",
        &json!({"id": "cut", "when": {"event": "plant_felled", "who": "Scout"},
                "do": [{"command": "message.show", "params": {"text": "cut", "to": "$who"}}]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "lying", "when": {"event": "trunk_landed"},
               "do": [{"command": "message.show", "params": {"text": "down", "to": "$who"}}]}),
        &[
            "step 1 (`message.show`)",
            "`$who` has no value",
            "`trunk_landed` event",
        ],
    );
    s.run(
        "trigger.add",
        &json!({"id": "lying", "when": {"event": "trunk_landed"},
                "do": [{"command": "message.show", "params": {"text": "down", "to": "$target"}}]}),
    )
    .unwrap();
}

#[test]
fn a_trigger_on_the_felling_events_with_bad_references_names_the_field() {
    let mut s = example();
    for (when, needles) in [
        (
            json!({"event": "plant_felled", "target": ""}),
            vec!["when.target", "empty"],
        ),
        (
            json!({"event": "plant_felled", "who": "tag:"}),
            vec!["when.who", "tag:"],
        ),
        (
            json!({"event": "trunk_landed", "target": " "}),
            vec!["when.target", "empty"],
        ),
        (
            json!({"event": "entity_broken", "who": ""}),
            vec!["when.who", "empty"],
        ),
        (
            json!({"event": "entity_broken", "target": "tag:crate"}),
            vec!["when.target", "a tag cannot name it", "id or the name"],
        ),
        (
            json!({"event": "trunk_landed", "who": "Scout"}),
            vec!["unknown field `who`"],
        ),
    ] {
        refuse(
            &mut s,
            "trigger.add",
            json!({"id": "t", "when": when, "do": []}),
            &needles,
        );
    }
    // A `who` or `target` the world does not have is refused when the trigger runs, not now:
    // entity references are resolved then.
    s.run(
        "trigger.add",
        &json!({"id": "cut", "when": {"event": "plant_felled", "target": "Nowhere"}, "do": []}),
    )
    .unwrap();
}

/// The `health` of the entity `name` as `entity.get` shows it (`Null` without one).
fn health_of(s: &mut Session, name: &str) -> Value {
    s.run("entity.get", &json!({"id": name})).unwrap()["health"].clone()
}

/// A flat range for shooting at the oak: `Oak` (`quercus-robur`: its trunk 0.704 m wide and
/// 3.08 m long) at the origin, with `health` of `health` when it has some, and `Scout` 8 m
/// south of it, facing it, with the default launcher (10 g at 800 m/s: 0.05 health a joule,
/// about 160 a hit) without spread or sway. A trigger on `plant_felled` for the oak counts
/// into `oaks_shot_down`. Not playing yet.
fn oak_range(health: Option<f64>) -> Session {
    let mut s = Session::new(World::new("Oak range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    run("environment.set", json!({"wind_speed_mps": 0}));
    let mut components = vec![json!({"type": "plant", "species": "quercus-robur"})];
    if let Some(health) = health {
        components.push(json!({"type": "health", "max": health, "current": health}));
    }
    run(
        "entity.add",
        json!({"name": OAK, "at": [0, 0], "components": components}),
    );
    run(
        "entity.add",
        json!({"name": "Scout", "at": [0, 8], "components": [
            {"type": "character", "sway": {"stand_mrad": 0, "crouch_mrad": 0, "prone_mrad": 0}},
            {"type": "launcher", "dispersion_mrad": 0},
            {"type": "health"}]}),
    );
    run("var.set", json!({"name": "oaks_shot_down", "value": 0}));
    run(
        "trigger.add",
        json!({"id": "oak-shot-down", "when": {"event": "plant_felled", "target": OAK},
               "do": [{"command": "var.set", "params": {"name": "oaks_shot_down", "add": 1}}]}),
    );
    s
}

#[test]
fn an_oak_with_health_is_shot_down_at_its_trunk_by_sim_input_and_a_trigger_on_its_plant_felled_fires()
 {
    // Two rounds of the default launcher bring 300 down.
    let mut s = oak_range(Some(300.0));
    let oak = s.run("entity.get", &json!({"id": OAK})).unwrap()["id"]
        .as_u64()
        .unwrap();
    let scout = s.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(health_of(&mut s, OAK)["current"], 300.0);
    let trunk = gamecraft_engine::plants::trunk("quercus-robur").expect("the oak has a trunk");
    assert!(
        (trunk.radius_m - 0.704).abs() < 1e-3 && (trunk.height_m - 3.08).abs() < 0.02,
        "{trunk:?}"
    );
    // While the world is not playing, no capsule is in the way. The column a round stops at
    // is the column the query reports: from the Scout's eyes the oak is hit as its trunk, its
    // near side a trunk's radius short of its axis, and without `plants` the same ray passes
    // through it.
    let mut ray = json!({"origin": [0.0, 1.65, 8.0], "direction": [0, 0, -1], "plants": true});
    let hit = s.run("query.raycast", &ray).unwrap();
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["kind"], "entity", "{hit}");
    assert_eq!(hit["entity"], oak, "{hit}");
    assert_eq!(
        hit["plant"],
        json!({"species": "quercus-robur", "cylinder": "trunk"}),
        "{hit}"
    );
    assert!(
        (hit["distance_m"].as_f64().unwrap() - (8.0 - trunk.radius_m)).abs() < 1e-3,
        "{hit}"
    );
    ray["plants"] = json!(false);
    let through = s.run("query.raycast", &ray).unwrap();
    assert_eq!(
        through["hit"], false,
        "a ray without plants met the oak: {through}"
    );
    s.run("sim.start", &json!({})).unwrap();
    // The Scout holds its fire: every round stops in the trunk and takes its health down.
    s.run("sim.input", &json!({"entity": "Scout", "fire": true}))
        .unwrap();
    let (mut hits, mut cut, mut after_first) = (Vec::new(), None, false);
    for _ in 0..60 {
        let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        for event in step["events"].as_array().into_iter().flatten() {
            match event["event"].as_str().unwrap_or("") {
                "hit" => hits.push(event.clone()),
                "plant_felled" => {
                    assert!(cut.is_none(), "said twice: {event}");
                    cut = Some(event.clone());
                }
                _ => {}
            }
        }
        if hits.len() == 1 && !after_first {
            let taken = hits[0]["energy_j"].as_f64().unwrap() * 0.05;
            let left = health_of(&mut s, OAK)["current"].as_f64().unwrap();
            assert!(
                (left - (300.0 - taken)).abs() < 1e-6,
                "{left} left after {taken}"
            );
            assert!(left > 0.0 && left < 200.0, "{left}");
            assert!(
                plant_of(&mut s, OAK).get("felled").is_none(),
                "felled by a round that left health"
            );
            assert!(cut.is_none(), "said before the health was used up");
            after_first = true;
        }
        if cut.is_some() {
            break;
        }
    }
    let cut = cut.expect("the oak was never shot down: a round does not meet its trunk");
    assert!(after_first, "two rounds in one tick: {hits:?}");
    assert_eq!(
        hits.len(),
        2,
        "said to fall after a round that left health: {hits:?}"
    );
    for hit in &hits {
        assert_eq!(
            (hit["shooter"].clone(), hit["target"].clone()),
            (json!(scout), json!(oak)),
            "{hit}"
        );
        assert!(hit.get("material").is_none(), "{hit}");
        let point = &hit["point"];
        assert!(
            (point[2].as_f64().unwrap() - trunk.radius_m).abs() < 1e-3
                && point[1].as_f64().unwrap() > 1.5
                && point[1].as_f64().unwrap() < 1.7,
            "not on the trunk: {hit}"
        );
    }
    // The cut: in the tick of the round that reached zero, after its hit, by the Scout, and
    // the trigger on `plant_felled` for the oak counted it.
    assert_eq!(
        (
            cut["target"].clone(),
            cut["who"].clone(),
            cut["tick"].clone()
        ),
        (json!(oak), json!(scout), hits[1]["tick"].clone()),
        "{cut}"
    );
    assert_eq!(
        var(&s, "oaks_shot_down"),
        gamecraft_world::VarValue::Number(1.0)
    );
    let record = plant_of(&mut s, OAK)["felled"].clone();
    assert_eq!(record["trunk"], cut["trunk"], "{record}");
    // `hinged` is written only once it is released: left out, it hangs on its stump.
    assert!(record.get("hinged").is_none(), "{record}");
    assert_eq!(health_of(&mut s, OAK)["current"], 0.0);
    // The Scout lets go; the trunk falls while the world plays and lies, and nothing is said
    // again.
    s.run("sim.input", &json!({"entity": "Scout", "fire": false}))
        .unwrap();
    let trunk = cut["trunk"].as_u64().unwrap();
    let ticks = step_until(&mut s, |s| body_of(s, trunk)["sleeping"] == true, 900);
    assert!(ticks < 900, "the trunk never came to rest");
    let step = s.run("sim.step", &json!({"ticks": 60})).unwrap();
    assert!(
        events_of(&step, "plant_felled").is_empty(),
        "{}",
        step["events"]
    );
    assert_eq!(
        var(&s, "oaks_shot_down"),
        gamecraft_world::VarValue::Number(1.0)
    );
    // Recorded and replayed to the same hash.
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

#[test]
fn an_oak_without_health_is_hit_at_its_trunk_takes_nothing_and_stands() {
    // Every tree of every example: the query reports its trunk, and a round stops there too,
    // health or no health (`decisions.md`, 2026-12-21). The hit is against the tree and takes
    // nothing from it: it has no `health` to lose, it is not felled, and no trigger on
    // `plant_felled` fires.
    let mut s = oak_range(None);
    let oak = s.run("entity.get", &json!({"id": OAK})).unwrap()["id"]
        .as_u64()
        .unwrap();
    let scout = s.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(health_of(&mut s, OAK), Value::Null);
    let trunk = gamecraft_engine::plants::trunk("quercus-robur").expect("the oak has a trunk");
    let hit = s
        .run(
            "query.raycast",
            &json!({"origin": [0.0, 1.65, 8.0], "direction": [0, 0, -1], "plants": true}),
        )
        .unwrap();
    assert_eq!(
        (hit["hit"].clone(), hit["entity"].clone()),
        (json!(true), json!(oak))
    );
    assert_eq!(hit["plant"]["cylinder"], "trunk", "{hit}");
    s.run("sim.start", &json!({})).unwrap();
    // A whole magazine, one round every 0.1 s: every round stops in the trunk, on its near
    // side a trunk's radius short of its axis, in no material and at no depth.
    s.run("sim.input", &json!({"entity": "Scout", "fire": true}))
        .unwrap();
    let step = s.run("sim.step", &json!({"ticks": 150})).unwrap();
    let hits = events_of(&step, "hit");
    assert_eq!(hits.len(), 10, "the magazine's rounds: {}", step["events"]);
    for hit in &hits {
        assert_eq!(
            (hit["shooter"].clone(), hit["target"].clone()),
            (json!(scout), json!(oak)),
            "{hit}"
        );
        assert!(
            hit.get("material").is_none() && hit.get("depth_m").is_none(),
            "{hit}"
        );
        let point = &hit["point"];
        assert!(
            point[0].as_f64().unwrap().abs() < 1e-3
                && (point[2].as_f64().unwrap() - trunk.radius_m).abs() < 1e-3
                && point[1].as_f64().unwrap() > 1.5
                && point[1].as_f64().unwrap() < 1.7,
            "not on the trunk: {hit}"
        );
    }
    // The tree took nothing: no health, no felling, nothing said of it, no trigger fired.
    assert!(
        events_of(&step, "plant_felled").is_empty(),
        "{}",
        step["events"]
    );
    assert!(events_of(&step, "down").is_empty(), "{}", step["events"]);
    assert_eq!(health_of(&mut s, OAK), Value::Null);
    assert!(plant_of(&mut s, OAK).get("felled").is_none());
    assert_eq!(
        var(&s, "oaks_shot_down"),
        gamecraft_world::VarValue::Number(0.0)
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        state["projectiles"].as_array().is_none_or(|p| p.is_empty()),
        "{}",
        state["projectiles"]
    );
    assert_eq!(state["problems"], json!([]), "{}", state["problems"]);
    // Recorded and replayed to the same hash.
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, journal.end.clone().unwrap().hash);
}

#[test]
fn a_felled_tree_takes_the_marks_on_its_trunk_down_with_it() {
    let mut s = oak_range(None);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.fire", &json!({"entity": "Scout"})).unwrap();
    s.run("sim.step", &json!({"ticks": 20})).unwrap();
    let before = s.placed_marks();
    assert_eq!(before.len(), 1, "{before:?}");
    let high = before[0].point[1];
    assert!(high > 1.0, "the round met the trunk: {before:?}");
    let answer = s
        .run("plant.fell", &json!({"plant": OAK, "direction_deg": 90}))
        .unwrap();
    // At the cut the mark is where it was, but for the few degrees the trunk is made to lean.
    let cut = s.placed_marks();
    assert!(
        cut[0]
            .point
            .iter()
            .zip(before[0].point)
            .all(|(a, b)| (a - b).abs() < 0.4),
        "{cut:?} {before:?}"
    );
    // How far the mark is from the middle of the trunk's base.
    let trunk = answer["trunk"].as_u64().unwrap();
    let from_base = |s: &mut Session, mark: [f64; 3]| {
        let body = s.run("entity.get", &json!({"id": trunk})).unwrap();
        let base = body["position"].as_array().unwrap();
        let apart: Vec<f64> = mark
            .iter()
            .zip(base)
            .map(|(a, b)| a - b.as_f64().unwrap())
            .collect();
        apart.iter().map(|d| d * d).sum::<f64>().sqrt()
    };
    let stood = from_base(&mut s, cut[0].point);
    // The trunk lies: so does the mark, on its bark still.
    s.run("sim.step", &json!({"seconds": 15})).unwrap();
    let lies = s.placed_marks();
    assert!(
        lies[0].point[0] < before[0].point[0] - 0.5,
        "it went over towards -x: {lies:?}"
    );
    assert!((from_base(&mut s, lies[0].point) - stood).abs() < 1e-3);
    // The trunk is hauled away, and the mark with it.
    s.run("entity.remove", &json!({"id": trunk})).unwrap();
    assert!(s.placed_marks().is_empty());
}
