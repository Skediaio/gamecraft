//! The vehicle commands (`docs/design/physics.md`, *Vehicles*): `vehicle.add`, `vehicle.set` and
//! `vehicle.remove` edit the document (one undo step each) and the running world; a vehicle is
//! driven by `sim.input` with `throttle`, `steer` and `brake`; `vehicle.inspect` and `sim.state`
//! read it while playing; `component.list` documents the component; hostile values are refused,
//! naming the field and the nearest valid value; and a vehicle's input is not a character's.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{Body, Component, Shape, ShapeKind, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The example world's crate.
const CRATE: &str = "Crate";

/// A flat world 256 m square with a car: a box of 1.8 x 0.6 x 4 m, 1200 kg, its steering wheels
/// before its middle and its driven wheels behind, standing on its wheels at (0, 0.65, 100).
fn world_with_car(name: &str) -> World {
    let mut world = World::new("cars", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut vehicle = gamecraft_world::Vehicle::on(car_wheels());
    vehicle.engine_force_n = 4000.0;
    vehicle.drag = 40.0;
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: name.into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(vehicle),
            ],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    world
}

/// Four wheels: steering at -1.3 m (before the middle, the way the entity faces), driven at
/// 1.3 m, 0.8 m from the middle line each side.
fn car_wheels() -> Vec<gamecraft_world::Wheel> {
    let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..gamecraft_world::Wheel::at([x, 0.0, z])
    };
    vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]
}

/// The example world with a body of 1200 kg on its crate, 4 m above the valley's ground: the
/// document before a session starts.
fn world_with_body() -> World {
    let mut world = gamecraft_engine::example_world();
    let ground = world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(-6.0, 4.0)
        .unwrap();
    let crate_entity = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_entity.position = [-6.0, ground + 4.0, 4.0];
    crate_entity.set_component(Component::Body(Body::of_mass(1200.0)));
    world.validate().unwrap();
    world
}

/// Whether two JSON values are the same, a number being a number whether written `0` or `0.0`.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// The wheels the commands' example gives, as the answers show them.
fn example_wheels() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "radius_m": 0.35, "suspension_m": 0.3, "stiffness": 30.0, "damping": 5.0, "friction_slip": 10.5, "drive": false, "steer": true},
        {"position": [0.8, 0.0, -1.3], "radius_m": 0.35, "suspension_m": 0.3, "stiffness": 30.0, "damping": 5.0, "friction_slip": 10.5, "drive": false, "steer": true},
        {"position": [-0.8, 0.0, 1.3], "radius_m": 0.35, "suspension_m": 0.3, "stiffness": 30.0, "damping": 5.0, "friction_slip": 10.5, "drive": true, "steer": false},
        {"position": [0.8, 0.0, 1.3], "radius_m": 0.35, "suspension_m": 0.3, "stiffness": 30.0, "damping": 5.0, "friction_slip": 10.5, "drive": true, "steer": false}
    ])
}

/// The example of `vehicle.add`.
fn example_add() -> Value {
    json!({"entity": CRATE, "wheels": [
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ], "max_steer_deg": 35, "engine_force_n": 4000, "drag": 40})
}

/// The crate's vehicle as `entity.get` shows it, `None` without one.
fn crate_vehicle(s: &mut Session) -> Option<Value> {
    let components = s.run("entity.get", &json!({"id": CRATE})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    components.into_iter().find(|c| c["type"] == "vehicle")
}

#[test]
fn vehicle_add_set_and_remove_are_edits_of_the_document() {
    let mut s = Session::new(world_with_body());
    assert!(crate_vehicle(&mut s).is_none());
    let answer = s.run("vehicle.add", &example_add()).unwrap();
    assert_eq!(answer["entity"], 1);
    assert!(
        same(
            &answer["vehicle"],
            &json!({
                "wheels": example_wheels(),
                "max_steer_deg": 35.0,
                "engine_force_n": 4000.0,
                "brake_force_n": 10000.0,
                "rolling_resistance": 0.015,
                "drag": 40.0,
                "seats": [],
                "enter_reach_m": 3.0,
                "enter_prompt": "Get in"
            })
        ),
        "{}",
        answer["vehicle"]
    );
    // The document keeps only what is not the default, as it writes every component.
    let kept = crate_vehicle(&mut s).unwrap();
    assert!(
        same(
            &kept,
            &json!({"type": "vehicle", "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true},
                {"position": [0.8, 0.0, -1.3], "steer": true},
                {"position": [-0.8, 0.0, 1.3], "drive": true},
                {"position": [0.8, 0.0, 1.3], "drive": true}
            ], "max_steer_deg": 35.0, "engine_force_n": 4000.0, "drag": 40.0})
        ),
        "{kept}"
    );
    // Set: what is left out keeps its value.
    let answer = s
        .run(
            "vehicle.set",
            &json!({"entity": CRATE, "max_steer_deg": 30, "brake_force_n": 8000, "drag": 0}),
        )
        .unwrap();
    let vehicle = &answer["vehicle"];
    assert_eq!(vehicle["max_steer_deg"], 30.0);
    assert_eq!(vehicle["brake_force_n"], 8000.0);
    assert_eq!(vehicle["drag"], 0.0);
    assert_eq!(vehicle["engine_force_n"], 4000.0, "{vehicle}");
    assert!(same(&vehicle["wheels"], &example_wheels()), "{vehicle}");
    // The wheels replace the whole list.
    let answer = s
        .run(
            "vehicle.set",
            &json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1], "radius_m": 0.4}]}),
        )
        .unwrap();
    assert_eq!(answer["vehicle"]["wheels"].as_array().unwrap().len(), 1);
    assert_eq!(answer["vehicle"]["wheels"][0]["radius_m"], 0.4);
    assert_eq!(undo_depth(&s), 3);
    // Remove: off, and false the second time.
    let answer = s.run("vehicle.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer, json!({"entity": 1, "removed": true}));
    assert!(crate_vehicle(&mut s).is_none());
    let answer = s.run("vehicle.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer["removed"], false);
    assert_eq!(undo_depth(&s), 4);
    s.undo().unwrap();
    assert_eq!(
        crate_vehicle(&mut s).unwrap()["wheels"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_catalog_documents_the_vehicle() {
    let mut s = example();
    let list = s.run("component.list", &json!({})).unwrap();
    let kinds: Vec<&str> = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["type"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"vehicle"), "{kinds:?}");
    let vehicle = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["type"] == "vehicle")
        .unwrap();
    let fields: Vec<&str> = vehicle["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        vec![
            "wheels",
            "max_steer_deg",
            "engine_force_n",
            "brake_force_n",
            "rolling_resistance",
            "drag",
            "seats",
            "enter_reach_m",
            "enter_prompt"
        ]
    );
    assert!(
        vehicle["summary"]
            .as_str()
            .unwrap()
            .contains("vehicle.inspect")
    );
    assert!(vehicle["summary"].as_str().unwrap().contains("sim.input"));
    // The example is a component entity.add accepts on an entity with a shape and a body.
    let mut s = Session::new(gamecraft_engine::example_world());
    let components = vec![
        json!({"type": "shape", "kind": "box"}),
        json!({"type": "body", "mass_kg": 1200}),
        vehicle["example"].clone(),
    ];
    s.run(
        "entity.add",
        &json!({"position": [0, 0, 0], "components": components}),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", vehicle["example"]));
}

#[test]
fn a_vehicle_is_refused_by_name_with_the_nearest_valid_value() {
    // No body: the entity's own check.
    let mut bare = example();
    refuse(
        &mut bare,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}]}),
        &["components.vehicle", "`body`"],
    );
    let mut s = Session::new(world_with_body());
    // The list.
    refuse(&mut s, "vehicle.add", json!({"entity": CRATE}), &["wheels"]);
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": "four"}),
        &["`wheels` must be array", "the string"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": []}),
        &["vehicle.wheels", "at least one wheel"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [0.8]}),
        &["`wheels[0]` must be a wheel", "a number"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"radius_m": 0.3}]}),
        &["missing `wheels[0].position`"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, "up", 0]}]}),
        &["wheels[0].position[1]", "a string"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0]}]}),
        &["`wheels[0].position` must be [x, y, z]"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0, 0], "stifness": 30}]}),
        &[
            "`wheels[0].stifness` is not a field of a wheel",
            "\"stiffness\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0, 0], "drive": "yes"}]}),
        &["`wheels[0].drive` must be true or false", "a string"],
    );
    // The wheels' numbers, by the document's check.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0, 0], "radius_m": 0}]}),
        &["vehicle.wheels[0].radius_m", "0.01"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0, 0], "stiffness": 0}]}),
        &["vehicle.wheels[0].stiffness"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0.8, 0, 0], "friction_slip": 0}]}),
        &["vehicle.wheels[0].friction_slip", "0.1"],
    );
    // The vehicle's numbers.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "max_steer_deg": 100}),
        &["vehicle.max_steer_deg", "90"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "engine_force_n": -5}),
        &["vehicle.engine_force_n"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "rolling_resistance": 2}),
        &["vehicle.rolling_resistance"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "drag": -0.5}),
        &["vehicle.drag"],
    );
    // Set needs a vehicle; inspect a simulation.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": CRATE, "max_steer_deg": 30}),
        &["no vehicle", "vehicle.add"],
    );
    refuse(
        &mut s,
        "vehicle.inspect",
        json!({"entity": CRATE}),
        &["no simulation is running"],
    );
    s.run("vehicle.add", &example_add()).unwrap();
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": CRATE, "max_steer_deg": 120}),
        &["vehicle.max_steer_deg", "90"],
    );
    let kept = crate_vehicle(&mut s).unwrap();
    assert_eq!(
        kept["max_steer_deg"], 35.0,
        "nothing of the above changed it"
    );
}

#[test]
fn a_car_drives_while_playing_and_the_state_reads_it() {
    let mut s = Session::new(world_with_car("Car"));
    s.run("sim.start", &json!({})).unwrap();
    // Before the first step the wheels are not on the ground; after a few they are, and the
    // car rests on its springs at the sag its stiffness predicts.
    let before = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert_eq!(before["entity"].as_u64(), Some(crate_car_id(&s)));
    assert!(
        before["wheels"]
            .as_array()
            .unwrap()
            .iter()
            .all(|w| w["contact"] == false),
        "{before}"
    );
    assert!(before["input"].is_null(), "{before}");
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let resting = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        resting["speed_mps"].as_f64().unwrap().abs() < 0.05,
        "{resting}"
    );
    assert_eq!(resting["sleeping"], false, "{resting}");
    for wheel in resting["wheels"].as_array().unwrap() {
        assert_eq!(wheel["contact"], true, "{wheel}");
        assert!(wheel["on"].is_null(), "the terrain: {wheel}");
        assert!(
            (wheel["force_n"].as_f64().unwrap() - 1200.0 * 9.81 / 4.0).abs() < 50.0,
            "{wheel}"
        );
        assert!(
            (wheel["suspension_m"].as_f64().unwrap() - (0.3 - 9.81 / (4.0 * 30.0))).abs() < 0.005,
            "{wheel}"
        );
    }
    assert_eq!(resting["wheels"][0]["position"], json!([-0.8, 0.0, -1.3]));
    // Full throttle: the answer is the input stored; after two seconds it goes 5.5 m/s (the
    // closed form of its engine force, drag and rolling resistance, within a tenth).
    let answer = s
        .run("sim.input", &json!({"entity": "Car", "throttle": 1}))
        .unwrap();
    assert_eq!(
        answer,
        json!({"entity": crate_car_id(&s), "throttle": 1.0, "steer": 0.0, "brake": 0.0})
    );
    let step = s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let _ = step;
    let driving = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    let speed = driving["speed_mps"].as_f64().unwrap();
    assert!((speed - 5.5).abs() < 0.3, "{speed}");
    assert_eq!(driving["input"]["throttle"], 1.0);
    assert_eq!(driving["input"]["entity"], crate_car_id(&s));
    // `sim.state` lists it with the same reading.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["problems"].as_array().unwrap().is_empty(), "{state}");
    let vehicles = state["vehicles"].as_array().unwrap();
    assert_eq!(vehicles.len(), 1, "{state}");
    assert_eq!(vehicles[0]["entity"], driving["entity"]);
    assert_eq!(vehicles[0]["speed_mps"], driving["speed_mps"]);
    assert!(
        same(&vehicles[0]["wheels"], &driving["wheels"]),
        "{vehicles:?}"
    );
    // Steering left at half lock, gently (a car at full lock at speed turns over): it turns,
    // and the steering wheels say how far.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "steer": 0.5, "throttle": 0.3}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let turning = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(turning["yaw_rate_dps"].as_f64().unwrap() > 5.0, "{turning}");
    assert!(
        (turning["wheels"][0]["steer_deg"].as_f64().unwrap() - 22.5).abs() < 1e-9,
        "{turning}"
    );
    assert_eq!(turning["wheels"][2]["steer_deg"], 0.0, "{turning}");
    assert_eq!(
        turning["input"]["steer"], 0.5,
        "a field left out keeps its value"
    );
    // The lock narrowed while it drives: taken over, the wheels steer 15 degrees at half lock.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "max_steer_deg": 30}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 3})).unwrap();
    let narrowed = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        (narrowed["wheels"][0]["steer_deg"].as_f64().unwrap() - 15.0).abs() < 1e-9,
        "{narrowed}"
    );
    // Brakes: it stops within a second's distance and stays.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 0, "brake": 1, "steer": 0}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 4})).unwrap();
    let stopped = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        stopped["speed_mps"].as_f64().unwrap().abs() < 0.05,
        "{stopped}"
    );
    // The journal has the world command.
    let journal = s.run("journal.get", &json!({})).unwrap();
    assert!(
        journal["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["command"] == "vehicle.set")
    );
    // The vehicle off while playing: its input goes with it, the body drops to its collider
    // and rests on it, lower than it rode.
    s.run("vehicle.remove", &json!({"entity": "Car"})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["vehicles"].as_array().unwrap().is_empty(), "{state}");
    refuse(
        &mut s,
        "vehicle.inspect",
        json!({"entity": "Car"}),
        &["vehicle.add"],
    );
    let fallen = s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let y = fallen["bodies"][0]["position"][1].as_f64().unwrap();
    // The entity's position is its base: it rode 0.57 m up on its wheels, and rests with its
    // base on the ground now (asleep).
    assert_eq!(fallen["bodies"][0]["sleeping"], true, "{fallen}");
    assert!(y.abs() < 0.02, "{fallen}");
    // Giving it back starts from no input.
    s.run(
        "vehicle.add",
        &json!({"entity": "Car", "wheels": car_wheels_json()}),
    )
    .unwrap();
    let again = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(again["input"].is_null(), "{again}");
}

/// The car's id in the session's world.
fn crate_car_id(s: &Session) -> u64 {
    s.current_world()
        .entities()
        .find(|e| e.name == "Car")
        .map(|e| e.id.0)
        .unwrap()
}

/// The car's wheels as `vehicle.add` takes them.
fn car_wheels_json() -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true},
        {"position": [0.8, 0.0, -1.3], "steer": true},
        {"position": [-0.8, 0.0, 1.3], "drive": true},
        {"position": [0.8, 0.0, 1.3], "drive": true}
    ])
}

#[test]
fn a_vehicles_input_is_not_a_characters_and_the_other_way_round() {
    let mut s = Session::new(world_with_car("Car"));
    s.run(
        "entity.add",
        &json!({"name": "Walker", "position": [5.0, 0.0, 100.0], "components": [{"type": "character"}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "forward": 1}),
        &[
            "`forward` is a character's input",
            "`throttle`, `steer` and `brake`",
        ],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "throttle": 2}),
        &["`throttle`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Car", "brake": -1}),
        &["`brake`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Walker", "throttle": 1}),
        &["`throttle`", "driver's seat", "sits in no seat"],
    );
    // An entity that is neither takes nothing.
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [7.0, 0.0, 100.0]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Rock", "throttle": 1}),
        &["`throttle` is a vehicle's input"],
    );
    // Nothing of the above was stored.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["vehicles"][0]["input"].is_null(), "{state}");
}
