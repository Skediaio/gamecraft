//! The felling and breaking commands (`docs/design/physics.md`, *Felling and breaking*):
//! `plant.fell` and `entity.break` edit the document (one undo step each) and the running
//! world: a felled oak records its felling and gets a stump and a trunk that falls while the
//! world plays, until it lies; a breakable crate goes and its pieces fly, and one brought to
//! no health breaks by itself; what cannot be felled or broken is refused, naming the
//! parameter and the nearest valid value.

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
use gamecraft_world::WOOD_DENSITY_DEFAULT_KG_M3;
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
