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
use gamecraft_math::Portable;
use gamecraft_world::{Body, Component, Shape, ShapeKind, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The example world's crate.
const CRATE: &str = "Crate";

/// A flat world 256 m square with a car: a box of 1.8 x 0.6 x 4 m, 1200 kg, its steering wheels
/// before its middle and its driven wheels behind, standing on its wheels at (0, 0.65, 100).
pub(crate) fn world_with_car(name: &str) -> World {
    world_with_car_at(name, 0.65, |_| {})
}

/// The car of `world_with_car`, its base `y` metres up, its vehicle as `tune` leaves it.
fn world_with_car_at(
    name: &str,
    y: f64,
    tune: impl FnOnce(&mut gamecraft_world::Vehicle),
) -> World {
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
    tune(&mut vehicle);
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: name.into(),
            position: [0.0, y, 100.0],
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
                "enter_prompt": "Get in",
                "wheel_substeps": 8.0,
                "anti_roll": [],
                "drivetrain": null,
                "brakes": null,
                "steering": null,
                "tracks": null,
                "zones": [],
                "sound": null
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
            "enter_prompt",
            "wheel_substeps",
            "anti_roll",
            "drivetrain",
            "brakes",
            "steering",
            "tracks",
            "zones",
            "sound"
        ]
    );
    assert!(
        vehicle["summary"]
            .as_str()
            .unwrap()
            .contains("vehicle.inspect")
    );
    // The wheels' entry documents the tyre and the strut's own numbers, with their ranges.
    let wheels = vehicle["fields"].as_array().unwrap()[0]["doc"]
        .as_str()
        .unwrap();
    for name in [
        "tyre_pressure_kpa",
        "tyre_sidewall_m",
        "wheel_mass_kg",
        "spring_n_per_m",
        "rebound_n_s_per_m",
        "travel_m",
        "bump_stop_m",
        "10000",
        "0.123",
    ] {
        assert!(wheels.contains(name), "{name}: {wheels}");
    }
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
    // The further example is a tracked machine, `tracks` being a field the example above
    // leaves out: a component entity.add accepts too, on a body of its own weight, and one
    // entity.set_component puts on an entity in place of the vehicle it had.
    let tracked = vehicle["examples"][0].clone();
    assert_eq!(tracked["tracks"]["left"]["wheels"][0], 0, "{tracked}");
    let mut s = Session::new(gamecraft_engine::example_world());
    let answer = s
        .run(
            "entity.add",
            &json!({"name": "Tracked", "position": [0, 0, 0], "components": [
                {"type": "shape", "kind": "box"},
                {"type": "body", "mass_kg": 30000},
                tracked
            ]}),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", vehicle["examples"][0]));
    let id = answer["id"].as_u64().unwrap();
    let mut with = tracked.clone();
    with["tracks"]["left"]["shear_m"] = json!(0.003);
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": with}),
    )
    .unwrap();
    let read = s.run("entity.get", &json!({"id": id})).unwrap();
    let vehicle_read = read["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "vehicle")
        .unwrap();
    assert_eq!(vehicle_read["tracks"]["left"]["shear_m"], 0.003, "{read}");
    assert_eq!(vehicle_read["tracks"]["right"]["wheels"][4], 9, "{read}");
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
    // The tyre's and the strut's numbers, and the bars.
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, 0], "tyre_pressue_kpa": 200}]}),
        &[
            "`wheels[0].tyre_pressue_kpa` is not a field of a wheel",
            "\"tyre_pressure_kpa\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, 0], "tyre_pressure_kpa": 5000}]}),
        &["vehicle.wheels[0].tyre_pressure_kpa", "1500"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, 0], "tyre_sidewall_m": 0.5}]}),
        &["vehicle.wheels[0].tyre_sidewall_m"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, 0], "bump_n_s_per_m": 2.0e6}]}),
        &["vehicle.wheels[0].bump_n_s_per_m"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, 0], "tyre_pressure_kpa": "high"}]}),
        &[
            "`wheels[0].tyre_pressure_kpa` must be a finite number",
            "a string",
        ],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "wheel_substeps": 0}),
        &["vehicle.wheel_substeps", "1 to 32"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": [{"position": [0, 0, -1]}], "wheel_substeps": 7.5}),
        &["`wheel_substeps` must be integer", "7.5"],
    );
    let barred = json!({"wheels": [{"position": [-0.8, 0, 0]}, {"position": [0.8, 0, 0]}]});
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": "front"}),
        &["`anti_roll` must be array", "the string"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": [0, 0], "n_per_m": 1000}]}),
        &["vehicle.anti_roll[0].wheels", "must be different"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": [0, 5], "n_per_m": 1000}]}),
        &["vehicle.anti_roll[0].wheels[1]", "give 0 to 1"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [
            {"wheels": [0, 1], "n_per_m": 1000}, {"wheels": [1, 0], "n_per_m": 1000}]}),
        &["vehicle.anti_roll[1].wheels[0]", "already on anti_roll[0]"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": [0, 1], "n_per_m": -1}]}),
        &["vehicle.anti_roll[0].n_per_m"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": [0, 1], "stiffness": 1000}]}),
        &["`anti_roll[0].stiffness` is not a field of an anti-roll bar"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": [0, 1]}]}),
        &["missing `anti_roll[0].n_per_m`"],
    );
    refuse(
        &mut s,
        "vehicle.add",
        json!({"entity": CRATE, "wheels": barred["wheels"], "anti_roll": [{"wheels": 1, "n_per_m": 1000}]}),
        &["`anti_roll[0].wheels` must be [i, j]"],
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
    // Left alone for two seconds it rests on its springs and sleeps (2026-12-22): what it
    // reads is what its last step awake read.
    assert_eq!(resting["sleeping"], true, "{resting}");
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
    // Full throttle: the answer is the input stored; after two seconds it goes 5.2 m/s (the
    // closed form of its engine force, drag and rolling resistance, with the spin its four
    // wheels must gain: `v inf tanh(drag v inf t / (m + 0.8 x 4 x 35 kg))`, within a
    // tenth).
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
    let v_inf = ((4000.0_f64 - 0.015 * 1200.0 * 9.81) / 40.0).sqrt();
    let after_two = v_inf * (40.0 * v_inf * 2.0 / (1200.0 + 112.0)).ptanh();
    assert!(
        (speed - after_two).abs() < 0.3,
        "{speed} against {after_two}"
    );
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
            "a vehicle takes `throttle`, `steer`, `brake`",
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

/// The wheels of a car on tyres, as the commands take them: at `pressure` kilopascals.
fn tyred_wheels_json(pressure: f64) -> Value {
    json!([
        {"position": [-0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": pressure},
        {"position": [0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": pressure},
        {"position": [-0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": pressure},
        {"position": [0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": pressure}
    ])
}

#[test]
fn a_tyre_and_its_struts_numbers_round_trip_through_the_commands() {
    let mut s = Session::new(world_with_body());
    let answer = s
        .run(
            "vehicle.add",
            &json!({"entity": CRATE, "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 200,
                 "wheel_mass_kg": 30, "spring_n_per_m": 40000, "bump_n_s_per_m": 2500,
                 "rebound_n_s_per_m": 3000, "travel_m": 0.25, "bump_stop_m": 0.04,
                 "tyre_width_m": 0.225, "tyre_sidewall_m": 0.11, "tyre_damping_n_s_per_m": 150},
                {"position": [0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 200,
                 "wheel_mass_kg": 30, "spring_n_per_m": 40000, "bump_n_s_per_m": 2500,
                 "rebound_n_s_per_m": 3000, "travel_m": 0.25, "bump_stop_m": 0.04,
                 "tyre_width_m": 0.225, "tyre_sidewall_m": 0.11, "tyre_damping_n_s_per_m": 150},
                {"position": [-0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 200,
                 "wheel_mass_kg": 30, "spring_n_per_m": 40000, "bump_n_s_per_m": 2500,
                 "rebound_n_s_per_m": 3000, "travel_m": 0.25, "bump_stop_m": 0.04,
                 "tyre_width_m": 0.225, "tyre_sidewall_m": 0.11, "tyre_damping_n_s_per_m": 150},
                {"position": [0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 200,
                 "wheel_mass_kg": 30, "spring_n_per_m": 40000, "bump_n_s_per_m": 2500,
                 "rebound_n_s_per_m": 3000, "travel_m": 0.25, "bump_stop_m": 0.04,
                 "tyre_width_m": 0.225, "tyre_sidewall_m": 0.11, "tyre_damping_n_s_per_m": 150}
            ], "wheel_substeps": 16, "anti_roll": [
                {"wheels": [0, 1], "n_per_m": 60000}, {"wheels": [2, 3], "n_per_m": 40000}
            ]}),
        )
        .unwrap();
    let wheel = &answer["vehicle"]["wheels"][0];
    for (name, value) in [
        ("tyre_pressure_kpa", json!(200.0)),
        ("wheel_mass_kg", json!(30.0)),
        ("spring_n_per_m", json!(40000.0)),
        ("bump_n_s_per_m", json!(2500.0)),
        ("rebound_n_s_per_m", json!(3000.0)),
        ("travel_m", json!(0.25)),
        ("bump_stop_m", json!(0.04)),
        ("tyre_width_m", json!(0.225)),
        ("tyre_sidewall_m", json!(0.11)),
        ("tyre_damping_n_s_per_m", json!(150.0)),
        ("stiffness", json!(30.0)),
        ("damping", json!(5.0)),
    ] {
        assert!(same(&wheel[name], &value), "{name}: {wheel}");
    }
    assert_eq!(answer["vehicle"]["wheel_substeps"], 16.0);
    assert_eq!(
        answer["vehicle"]["anti_roll"],
        json!([{"wheels": [0, 1], "n_per_m": 60000.0}, {"wheels": [2, 3], "n_per_m": 40000.0}])
    );
    // The document keeps what is not the default, and shows it again.
    let kept = crate_vehicle(&mut s).unwrap();
    assert_eq!(kept["wheel_substeps"], 16.0, "{kept}");
    assert_eq!(kept["anti_roll"][0]["wheels"], json!([0, 1]), "{kept}");
    assert_eq!(kept["wheels"][0]["tyre_pressure_kpa"], 200.0, "{kept}");
    assert_eq!(kept["wheels"][0]["tyre_width_m"], 0.225, "{kept}");
    // Set: the substeps left out keep their value; an empty list takes the bars off.
    let answer = s
        .run("vehicle.set", &json!({"entity": CRATE, "anti_roll": []}))
        .unwrap();
    assert_eq!(answer["vehicle"]["wheel_substeps"], 16.0);
    assert_eq!(answer["vehicle"]["anti_roll"], json!([]));
    assert_eq!(answer["vehicle"]["wheels"][0]["tyre_pressure_kpa"], 200.0);
    assert!(crate_vehicle(&mut s).unwrap().get("anti_roll").is_none());
    assert_eq!(undo_depth(&s), 2);
}

#[test]
fn a_tyres_pressure_changes_while_the_car_is_driven() {
    let mut s = Session::new(world_with_car_at("Car", 0.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
    }));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 240})).unwrap();
    let resting = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert_eq!(resting["substeps"], 8.0, "{resting}");
    assert!(resting["problem"].is_null(), "{resting}");
    for wheel in resting["wheels"].as_array().unwrap() {
        assert_eq!(wheel["cast"], "cylinder", "{wheel}");
        assert_eq!(wheel["tyre_pressure_kpa"], 220.0, "{wheel}");
        // `2.75 p sqrt(W D) + 33.8e3`, in millimetres, for a 205/60R15 tyre at 220 kPa.
        assert!(
            (wheel["tyre_stiffness_n_per_m"].as_f64().unwrap() - 237_501.8).abs() < 1.0,
            "{wheel}"
        );
        assert!(
            (wheel["compression_m"].as_f64().unwrap() - 9.81 / (4.0 * 30.0)).abs() < 0.001,
            "{wheel}"
        );
        assert!(
            (wheel["tyre_deflection_m"].as_f64().unwrap() - 0.0138).abs() < 0.001,
            "{wheel}"
        );
        assert_eq!(wheel["rim_strikes"], 0, "{wheel}");
        assert_eq!(wheel["skid"], 1.0, "{wheel}");
        assert!(
            (wheel["spring_force_n"].as_f64().unwrap() - 1200.0 * 9.81 / 4.0).abs() < 20.0,
            "{wheel}"
        );
        assert_eq!(wheel["stop_force_n"], 0.0, "{wheel}");
        assert_eq!(wheel["bar_force_n"], 0.0, "{wheel}");
    }
    let rode = resting["wheels"][0]["compression_m"].as_f64().unwrap();
    let before = s.run("sim.state", &json!({})).unwrap()["bodies"][0]["position"][1]
        .as_f64()
        .unwrap();
    // Half the pressure while it stands on its tyres: the wheels keep their travel (no jolt),
    // and the tyre takes up the difference by squashing further.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "wheels": tyred_wheels_json(110.0)}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let changed = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(changed["problem"].is_null(), "{changed}");
    for wheel in changed["wheels"].as_array().unwrap() {
        assert_eq!(wheel["tyre_pressure_kpa"], 110.0, "{wheel}");
        // The spring still carries the body: it eases a couple of millimetres as the softer
        // tyre gives (a reset travel would slam it 60 millimetres, at 1.6 m/s).
        assert!(
            (wheel["compression_m"].as_f64().unwrap() - rode).abs() < 0.004,
            "the spring's travel is kept: {wheel}"
        );
        assert!(wheel["rate_mps"].as_f64().unwrap().abs() < 0.3, "{wheel}");
    }
    s.run("sim.step", &json!({"ticks": 240})).unwrap();
    let lower = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    for wheel in lower["wheels"].as_array().unwrap() {
        assert!(
            (wheel["compression_m"].as_f64().unwrap() - rode).abs() < 0.001,
            "{wheel}"
        );
        // The same load on a tyre half as stiff: twice the squash, near enough.
        let ratio = wheel["tyre_deflection_m"].as_f64().unwrap()
            / resting["wheels"][0]["tyre_deflection_m"].as_f64().unwrap();
        assert!((ratio - 1.75).abs() < 0.1, "{wheel}");
        assert!(
            (wheel["tyre_stiffness_n_per_m"].as_f64().unwrap() - 135_651.0).abs() < 1.0,
            "{wheel}"
        );
    }
    let after = s.run("sim.state", &json!({})).unwrap()["bodies"][0]["position"][1]
        .as_f64()
        .unwrap();
    // It rides lower by the extra squash.
    let extra = lower["wheels"][0]["tyre_deflection_m"].as_f64().unwrap()
        - resting["wheels"][0]["tyre_deflection_m"].as_f64().unwrap();
    assert!(
        ((before - after) - extra).abs() < 0.002,
        "{before} {after} {extra}"
    );
    // The journal has the command, and the document has the new pressure.
    let id = crate_car_id(&s);
    let kept = crate_vehicle_document(&mut s, id);
    assert_eq!(kept["wheels"][0]["tyre_pressure_kpa"], 110.0, "{kept}");
}

/// The car's vehicle as the document shows it after a world command while playing.
fn crate_vehicle_document(s: &mut Session, id: u64) -> Value {
    let kept = s.run("entity.get", &json!({"id": id})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    kept.into_iter().find(|c| c["type"] == "vehicle").unwrap()
}

#[test]
fn a_drop_onto_the_rims_is_counted_in_the_readings() {
    // A car on tyres at a quarter of the default pressure, a metre in the air: it lands on
    // its rims, and every wheel says how often.
    let mut s = Session::new(world_with_car_at("Car", 1.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(55.0);
        }
    }));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"seconds": 3})).unwrap();
    let landed = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(landed["problem"].is_null(), "{landed}");
    assert!(
        landed["speed_mps"].as_f64().unwrap().abs() < 0.05,
        "{landed}"
    );
    for wheel in landed["wheels"].as_array().unwrap() {
        assert_eq!(wheel["contact"], true, "{wheel}");
        assert_eq!(wheel["on_rim"], false, "at rest it is on its tyre: {wheel}");
        assert!(
            wheel["rim_strikes"].as_u64().unwrap() >= 1,
            "it struck its rim landing: {wheel}"
        );
        assert_eq!(wheel["tyre_pressure_kpa"], 55.0, "{wheel}");
    }
    // A drop from a metre at the full pressure strikes nothing.
    let mut s = Session::new(world_with_car_at("Car", 1.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
    }));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"seconds": 3})).unwrap();
    let landed = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    for wheel in landed["wheels"].as_array().unwrap() {
        assert_eq!(wheel["rim_strikes"], 0, "{wheel}");
    }
}

#[test]
fn a_spring_too_stiff_for_its_steps_is_refused_by_name_while_playing() {
    let mut s = Session::new(world_with_car_at("Car", 0.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
    }));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    // The most stiffness the document takes, three hundred times the default, on the default
    // wheel at eight substeps: the wheel is too light for the spring, and the way out is named.
    let mut wheels = tyred_wheels_json(220.0);
    for wheel in wheels.as_array_mut().unwrap() {
        wheel["stiffness"] = json!(10000.0);
    }
    s.run("vehicle.set", &json!({"entity": "Car", "wheels": wheels}))
        .unwrap();
    let state = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let problems = state["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{state}");
    let problem = problems[0].as_str().unwrap();
    for part in [
        "entity",
        "'s vehicle was not made",
        "wheels[0].wheel_mass_kg",
        "give at least",
        "or wheel_substeps 16 or more",
    ] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
    // Until then the body has no vehicle: there is nothing to inspect.
    assert!(s.run("vehicle.inspect", &json!({"entity": "Car"})).is_err());
    // Sixteen substeps make it.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "wheel_substeps": 16}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let made = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert_eq!(made["substeps"], 16.0, "{made}");
    assert!(made["problem"].is_null(), "{made}");
}

#[test]
fn the_grip_of_a_tyre_is_data_through_the_commands_and_refused_by_name() {
    let mut s = Session::new(world_with_body());
    let grip = json!({"peak_friction": 1.2, "load_sensitivity": 0.05, "reference_load_n": 3500,
        "cornering_stiffness_n_per_rad": 50000, "slip_stiffness": 18, "relaxation_length_m": 0.3,
        "lateral_shape": 1.4, "lateral_curvature": -1, "longitudinal_shape": 1.5,
        "longitudinal_curvature": 0.5, "pneumatic_trail_m": 0.05});
    let mut front = json!({"position": [-0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 220});
    for (name, value) in grip.as_object().unwrap() {
        front[name] = value.clone();
    }
    let answer = s
        .run(
            "vehicle.add",
            &json!({"entity": CRATE, "wheels": [
                front,
                {"position": [0.8, 0.0, -1.3], "steer": true, "tyre_pressure_kpa": 220},
                {"position": [-0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 220},
                {"position": [0.8, 0.0, 1.3], "drive": true, "tyre_pressure_kpa": 220}
            ]}),
        )
        .unwrap();
    let wheel = &answer["vehicle"]["wheels"][0];
    for (name, value) in grip.as_object().unwrap() {
        assert!(same(&wheel[name], value), "{name}: {wheel}");
    }
    // A wheel without the field does not show it, as with the strut's numbers; the
    // document keeps what is not the default.
    assert!(
        answer["vehicle"]["wheels"][1]
            .get("peak_friction")
            .is_none()
    );
    let kept = crate_vehicle(&mut s).unwrap();
    assert_eq!(kept["wheels"][0]["relaxation_length_m"], 0.3, "{kept}");
    assert!(kept["wheels"][1].get("peak_friction").is_none(), "{kept}");
    // Out of range: by name, with the nearest valid value.
    let wheel = |field: &str, value: Value| {
        let mut w = json!({"position": [0.8, 0.0, -1.3], "steer": true});
        w[field] = value;
        w
    };
    for (field, value, expected) in [
        (
            "peak_friction",
            json!(0),
            vec!["vehicle.wheels[0].peak_friction", "0.01"],
        ),
        (
            "load_sensitivity",
            json!(3),
            vec!["vehicle.wheels[0].load_sensitivity", "1"],
        ),
        (
            "reference_load_n",
            json!(10),
            vec!["vehicle.wheels[0].reference_load_n", "100"],
        ),
        (
            "cornering_stiffness_n_per_rad",
            json!(0),
            vec!["vehicle.wheels[0].cornering_stiffness_n_per_rad", "100"],
        ),
        (
            "slip_stiffness",
            json!(600),
            vec!["vehicle.wheels[0].slip_stiffness", "500"],
        ),
        (
            "relaxation_length_m",
            json!(0),
            vec!["vehicle.wheels[0].relaxation_length_m", "0.01"],
        ),
        (
            "lateral_shape",
            json!(2.5),
            vec!["vehicle.wheels[0].lateral_shape", "2"],
        ),
        (
            "longitudinal_shape",
            json!(0.5),
            vec!["vehicle.wheels[0].longitudinal_shape", "1"],
        ),
        (
            "lateral_curvature",
            json!(1),
            vec!["vehicle.wheels[0].lateral_curvature", "0.9"],
        ),
        (
            "longitudinal_curvature",
            json!(-9),
            vec!["vehicle.wheels[0].longitudinal_curvature", "-5"],
        ),
        (
            "pneumatic_trail_m",
            json!(6.0),
            vec!["vehicle.wheels[0].pneumatic_trail_m", "5"],
        ),
        (
            "pneumatic_trail_m",
            json!(-0.1),
            vec!["vehicle.wheels[0].pneumatic_trail_m", "from 0 to"],
        ),
    ] {
        refuse(
            &mut s,
            "vehicle.add",
            json!({"entity": CRATE, "wheels": [wheel(field, value)]}),
            &expected,
        );
    }
    // `vehicle.set` takes them as `vehicle.add` does, on a wheel named by its place.
    let answer = s
        .run(
            "vehicle.set",
            &json!({"entity": CRATE, "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true, "peak_friction": 0.9},
                {"position": [0.8, 0.0, -1.3], "steer": true},
                {"position": [-0.8, 0.0, 1.3], "drive": true},
                {"position": [0.8, 0.0, 1.3], "drive": true}
            ]}),
        )
        .unwrap();
    assert_eq!(answer["vehicle"]["wheels"][0]["peak_friction"], 0.9);
}

#[test]
fn a_driven_car_s_tyres_read_their_slip_and_their_forces() {
    // The car on tyres; what its tyres do is read per wheel while it plays, in
    // `vehicle.inspect` and in `sim.state` alike.
    let mut s = Session::new(world_with_car_at("Car", 0.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
    }));
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let resting = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    for wheel in resting["wheels"].as_array().unwrap() {
        assert_eq!(wheel["skid"], 1.0, "{wheel}");
        assert!(
            wheel["slip_ratio"].as_f64().unwrap().abs() < 1.0e-6,
            "{wheel}"
        );
        assert!(
            wheel["slip_angle_deg"].as_f64().unwrap().abs() < 1.0e-4,
            "{wheel}"
        );
        assert!(
            wheel["lateral_force_n"].as_f64().unwrap().abs() < 1.0e-3,
            "{wheel}"
        );
    }
    // Full throttle from rest: the driven wheels read a slip ratio and push, the free
    // wheels in front roll with the car.
    s.run("sim.input", &json!({"entity": "Car", "throttle": 1}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    let driving = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(driving["speed_mps"].as_f64().unwrap() > 2.5, "{driving}");
    for wheel in &driving["wheels"].as_array().unwrap()[2..] {
        let ratio = wheel["slip_ratio"].as_f64().unwrap();
        assert!(ratio > 0.005 && ratio < 0.2, "{wheel}");
        assert!(
            wheel["longitudinal_force_n"].as_f64().unwrap() > 500.0,
            "{wheel}"
        );
        assert!(wheel["skid"].as_f64().unwrap() > 0.9, "{wheel}");
    }
    for wheel in &driving["wheels"].as_array().unwrap()[..2] {
        assert!(
            wheel["slip_ratio"].as_f64().unwrap().abs() < 0.02,
            "{wheel}"
        );
    }
    // `sim.state` says the same of every wheel.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(same(&state["vehicles"][0]["wheels"], &driving["wheels"]));
    // A turn to the left: every tyre slips towards the outside, a negative slip angle of
    // some tenths of a degree, and pushes to the left, into the turn; it holds.
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 0.4, "steer": 0.08}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 180})).unwrap();
    let turning = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(turning["yaw_rate_dps"].as_f64().unwrap() > 2.0, "{turning}");
    let side: f64 = turning["wheels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|wheel| wheel["lateral_force_n"].as_f64().unwrap())
        .sum();
    assert!(side > 400.0, "{side}");
    for wheel in turning["wheels"].as_array().unwrap() {
        let angle = wheel["slip_angle_deg"].as_f64().unwrap();
        assert!(angle < -0.05 && angle > -6.0, "{wheel}");
        assert!(wheel["lateral_force_n"].as_f64().unwrap() > 50.0, "{wheel}");
        assert!(wheel["skid"].as_f64().unwrap() > 0.9, "{wheel}");
    }
    // The brakes: the slip ratio turns negative, the force with it, and the car stops.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 0, "brake": 0.3, "steer": 0}),
    )
    .unwrap();
    let mut braked = false;
    let mut least = 0.0_f64;
    for _ in 0..240 {
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
        let now = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
        if now["speed_mps"].as_f64().unwrap() > 1.5 {
            let along: f64 = now["wheels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|wheel| wheel["longitudinal_force_n"].as_f64().unwrap())
                .sum();
            assert!(along < -200.0, "{now}");
            for wheel in now["wheels"].as_array().unwrap() {
                least = least.min(wheel["slip_ratio"].as_f64().unwrap());
            }
            braked = true;
        }
    }
    assert!(braked);
    assert!(least < -0.005, "{least}");
    assert!(braked);
    let stopped = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        stopped["speed_mps"].as_f64().unwrap().abs() < 0.05,
        "{stopped}"
    );
}

#[test]
fn a_tyre_reads_the_surface_under_it_and_the_rain() {
    // A world whose ground is ice, a material it defines, and that gives gravel a share of
    // its own: `world.inspect` lists the world's surfaces. While the car plays, every wheel
    // reads the material under it and the share of its grip that surface leaves, 0.1 on ice;
    // under full rain 0.7 of that. A world that names no material reads none and keeps the
    // whole of its grip.
    let mut plain = Session::new(world_with_car("Car"));
    let shown = plain.run("world.inspect", &json!({})).unwrap();
    assert!(shown.get("surfaces").is_none(), "{shown}");
    let mut world = world_with_car_at("Car", 0.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
    });
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("ice".into());
    }
    world.materials.insert(
        "ice".into(),
        gamecraft_world::Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
    world
        .surfaces
        .insert("gravel".into(), gamecraft_world::Surface::grip(0.55));
    let mut s = Session::new(world);
    let shown = s.run("world.inspect", &json!({})).unwrap();
    assert_eq!(
        shown["surfaces"],
        json!({"gravel": {"friction": 0.55}}),
        "{shown}"
    );
    assert_eq!(shown["terrain"]["material"], "ice", "{shown}");
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    let resting = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    for wheel in resting["wheels"].as_array().unwrap() {
        assert_eq!(wheel["surface"], "ice", "{wheel}");
        assert!(
            (wheel["grip"].as_f64().unwrap() - 0.1).abs() < 1e-12,
            "{wheel}"
        );
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(same(&state["vehicles"][0]["wheels"], &resting["wheels"]));
    // Full throttle on ice: the driven wheels spin, reading a slip ratio near one, and the
    // car has moved a few tenths of a metre in a second.
    s.run("sim.input", &json!({"entity": "Car", "throttle": 1}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    let driving = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        driving["speed_mps"].as_f64().unwrap() < 0.5,
        "{} on ice",
        driving["speed_mps"]
    );
    // The rain wets the ice further: a tenth of the grip less 30 percent of it. The ground
    // is soaked at once (`wetness`; the rain alone is followed over a minute: `wetness.rs`).
    s.run("environment.set", &json!({"rain": 1.0, "wetness": 1.0}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    let wet = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    for wheel in wet["wheels"].as_array().unwrap() {
        assert!(
            (wheel["grip"].as_f64().unwrap() - 0.07).abs() < 1e-12,
            "{wheel}"
        );
    }
}

#[test]
fn a_steering_block_is_data_through_the_commands_and_a_steering_let_go_comes_back() {
    let steering =
        |rate_dps: f64, inertia_kg_m2: f64, damping_nm_s: f64| gamecraft_world::Steering {
            rate_dps,
            half_rate_mps: gamecraft_world::limits::STEER_HALF_RATE_DEFAULT_MPS,
            inertia_kg_m2,
            damping_nm_s,
        };
    let mut s = Session::new(world_with_car_at("Car", 0.65, |vehicle| {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(220.0);
        }
        vehicle.steering = Some(steering(
            120.0,
            gamecraft_world::limits::STEER_INERTIA_DEFAULT_KG_M2,
            gamecraft_world::limits::STEER_DAMPING_DEFAULT_NM_S,
        ));
    }));
    // The block is written as the document writes it: its inertia and damping only when given.
    let steering_of = |s: &mut Session| {
        s.run("entity.get", &json!({"id": "Car"})).unwrap()["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "vehicle")
            .unwrap()["steering"]
            .clone()
    };
    assert_eq!(steering_of(&mut s), json!({"rate_dps": 120.0}));
    let given = json!({"rate_dps": 120.0, "inertia_kg_m2": 2.5, "damping_nm_s": 0.0});
    let answer = s
        .run("vehicle.set", &json!({"entity": "Car", "steering": given}))
        .unwrap();
    assert_eq!(answer["vehicle"]["steering"], given, "{answer}");
    assert_eq!(steering_of(&mut s), given);
    // Unknown by the nearest, out of range by name with the range: the document's check.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "steering": {"rate_dps": 60.0, "dampening": 4.0}}),
        &[
            "`steering.dampening` is not a field of `steering`",
            "it has rate_dps, half_rate_mps, inertia_kg_m2, damping_nm_s",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "steering": {"rate_dps": 60.0, "inertia_kg_m2": 0.0}}),
        &["vehicle.steering.inertia_kg_m2 is 0", "0.05 to 1000"],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "steering": {"rate_dps": 60.0, "damping_nm_s": -1.0}}),
        &["vehicle.steering.damping_nm_s is -1", "from 0 to"],
    );
    // With no damping the steering weaves: the default's for the drive.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "steering": {"rate_dps": 120.0}}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 1.0, "steer": 0.0}),
    )
    .unwrap();
    let mut speed = 0.0;
    for _ in 0..20 {
        s.run("sim.step", &json!({"seconds": 1})).unwrap();
        speed = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap()["speed_mps"]
            .as_f64()
            .unwrap();
        if speed >= 9.0 {
            break;
        }
    }
    assert!(speed >= 9.0, "{speed} m/s");
    // Half a lock held: the wheels are there, and their tyres' moment turns them back.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 1.0, "steer": 0.5}),
    )
    .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let held = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    let moment = |read: &Value| {
        read["wheels"][0]["aligning_torque_nm"].as_f64().unwrap()
            + read["wheels"][1]["aligning_torque_nm"].as_f64().unwrap()
    };
    let held_deg = held["steer_deg"].as_f64().unwrap();
    assert!(held_deg > 20.0, "{held}");
    assert!(moment(&held) <= 0.0, "never further out: {held}");
    // Let go: it comes back towards straight as the car rolls, its tyres' moment with it:
    // on its way after three seconds, home within two degrees after six. At this lock the
    // front tyres start at their peak, where the trail is nothing, so the steering waits
    // for the car to slow a little first.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "throttle": 1.0, "steer": 0.0}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 3})).unwrap();
    let on_the_way = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        on_the_way["steer_deg"].as_f64().unwrap() < held_deg - 0.5 && moment(&on_the_way) <= 0.0,
        "three seconds on it is on its way back: {on_the_way}"
    );
    s.run("sim.step", &json!({"seconds": 3})).unwrap();
    let back = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    assert!(
        back["steer_deg"].as_f64().unwrap().abs() < 2.0,
        "let go, the steering comes back: {back}"
    );
    assert!(back["speed_mps"].as_f64().unwrap() > 2.0, "{back}");
    // A steering too light for its tyres is refused while playing, naming the field and the
    // least inertia.
    s.run(
        "vehicle.set",
        &json!({"entity": "Car", "steering": {"rate_dps": 60.0, "inertia_kg_m2": 0.05,
            "damping_nm_s": 200.0}}),
    )
    .unwrap();
    let state = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let problems = state["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{state}");
    let problem = problems[0].as_str().unwrap();
    for part in [
        "'s vehicle was not made",
        "steering.inertia_kg_m2",
        "would ring on it at 8 substeps: give at least",
    ] {
        assert!(problem.contains(part), "{part}: {problem}");
    }
}

/// Ten road wheels for a tracked machine: the left band's 0 to 4 at x -1.25 and the right
/// band's 5 to 9 at x 1.25, a pitch of 0.84 m apart, all driven.
fn track_wheels() -> Value {
    let mut wheels = Vec::new();
    for x in [-1.25, 1.25] {
        for index in 0..5 {
            wheels.push(json!({
                "position": [x, 0.0, (index as f64 - 2.0) * 0.84],
                "drive": true
            }));
        }
    }
    Value::Array(wheels)
}

/// The `tracks` block of a tracked machine over [`track_wheels`]: bands 4.2 m long and
/// 0.5 wide, both with `shear_m`.
fn tracks_block(shear_m: f64) -> Value {
    let band = |first: usize| {
        json!({
            "wheels": (first..first + 5).collect::<Vec<_>>(),
            "length_m": 4.2,
            "width_m": 0.5,
            "shear_m": shear_m
        })
    };
    json!({"left": band(0), "right": band(5)})
}

/// A named entity's vehicle as `entity.get` shows it, `None` without one.
fn vehicle_named(s: &mut Session, name: &str) -> Option<Value> {
    let components = s.run("entity.get", &json!({"id": name})).unwrap()["components"]
        .as_array()
        .unwrap()
        .clone();
    components.into_iter().find(|c| c["type"] == "vehicle")
}

#[test]
fn a_tracks_block_is_data_through_the_commands_and_its_bands_are_read() {
    // The block is set and read like the wheels' data (`docs/design/vehicle-dynamics.md`,
    // *Tracks*): written as the document writes it, null taking it away, and a fault refused
    // by name with the nearest valid value.
    let mut s = Session::new(world_with_car_at("Car", 0.6, |vehicle| {
        let wheels: Vec<gamecraft_world::Wheel> = (0..10)
            .map(|i| {
                let x = if i < 5 { -1.25 } else { 1.25 };
                gamecraft_world::Wheel {
                    drive: true,
                    ..gamecraft_world::Wheel::at([x, 0.0, ((i % 5) as f64 - 2.0) * 0.84])
                }
            })
            .collect();
        let band = |first: usize| gamecraft_world::Band {
            wheels: (first..first + 5).collect(),
            ..gamecraft_world::Band::default()
        };
        *vehicle = gamecraft_world::Vehicle {
            tracks: Some(gamecraft_world::Tracks {
                left: band(0),
                right: band(5),
            }),
            ..gamecraft_world::Vehicle::on(wheels)
        };
        // An engine under the bands' grip (0.8 of 11.8 kN), so that they roll with the
        // machine instead of spinning: a force over the grip is a burn-out.
        vehicle.engine_force_n = 6000.0;
        vehicle.brake_force_n = 0.8 * 1200.0 * 9.81;
    }));
    // Set over the wheels by the command, read back as it was given.
    let answer = s
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "wheels": track_wheels(), "tracks": {
                "left": {"wheels": [0, 1, 2, 3, 4], "length_m": 4.2, "width_m": 0.5,
                         "sprocket_radius_m": 0.3, "peak_friction": 0.7},
                "right": {"wheels": [5, 6, 7, 8, 9], "length_m": 4.2, "width_m": 0.5,
                          "sprocket_radius_m": 0.3}
            }}),
        )
        .unwrap();
    assert_eq!(
        answer["vehicle"]["tracks"]["left"]["length_m"], 4.2,
        "{answer}"
    );
    assert_eq!(answer["vehicle"]["tracks"]["left"]["peak_friction"], 0.7);
    // The document keeps only what is not the default.
    let kept = vehicle_named(&mut s, "Car").unwrap()["tracks"].clone();
    assert_eq!(
        kept,
        json!({"left": {"wheels": [0, 1, 2, 3, 4], "length_m": 4.2, "width_m": 0.5,
                        "sprocket_radius_m": 0.3, "peak_friction": 0.7},
               "right": {"wheels": [5, 6, 7, 8, 9], "length_m": 4.2, "width_m": 0.5,
                         "sprocket_radius_m": 0.3}}),
        "{kept}"
    );
    // The whole block is replaced: a band without its road wheels is refused.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "tracks": {"left": {"shear_m": 0.003},
                                             "right": {"wheels": [5, 6, 7, 8, 9]}}}),
        &[
            "`tracks.left` is missing `wheels`",
            "such as [0, 1, 2, 3, 4]",
        ],
    );
    // Unknown by the nearest, out of range by name with the range: the document's check.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "tracks": {"left": {"wheels": [0, 1, 2, 3, 4], "lenght_m": 5.0},
                                             "right": {"wheels": [5, 6, 7, 8, 9]}}}),
        &[
            "`tracks.left.lenght_m` is not a field of `tracks.left`",
            "the nearest is \"length_m\"",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "tracks": {"left": {"wheels": [0, 1, 2, 3, 4], "shear_m": 0.0},
                                             "right": {"wheels": [5, 6, 7, 8, 9]}}}),
        &["vehicle.tracks.left.shear_m is 0", "0.0001 to 0.05"],
    );
    // A wheel on two bands, and one that is not there: the second band that names it is
    // refused, by name with where the wheel sits already.
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "tracks": {"left": {"wheels": [0, 1, 2, 3, 4]},
                                             "right": {"wheels": [5, 6, 7, 8, 4]}}}),
        &[
            "vehicle.tracks.right.wheels[4] is 4",
            "wheel 4 is a road wheel of tracks.left already",
        ],
    );
    refuse(
        &mut s,
        "vehicle.set",
        json!({"entity": "Car", "tracks": {"left": {"wheels": [0, 1, 2, 3, 10]},
                                             "right": {"wheels": [5, 6, 7, 8, 9]}}}),
        &["vehicle.tracks.left.wheels[4] is 10", "give 0 to 9"],
    );
    // Set: the whole block, both bands' shear.
    let answer = s
        .run(
            "vehicle.set",
            &json!({"entity": "Car", "tracks": tracks_block(0.003)}),
        )
        .unwrap();
    assert_eq!(answer["vehicle"]["tracks"]["right"]["shear_m"], 0.003);
    // While it plays the bands are read a side: what they carry, the pressure that gives,
    // and their sprockets, which lay the bands as fast as the machine runs.
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let read = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    let bands = read["bands"].as_array().unwrap();
    assert_eq!(bands.len(), 2, "{read}");
    assert_eq!(bands[0]["name"], "left");
    assert_eq!(bands[1]["name"], "right");
    let carried: f64 = bands.iter().map(|b| b["load_n"].as_f64().unwrap()).sum();
    let weight = 1200.0 * 9.81;
    assert!(
        (carried - weight).abs() < 0.01 * weight,
        "carried {carried} of {weight}"
    );
    // `W / (2 L b)` with the block the vehicle was given: 4.2 m long and 0.5 wide.
    let pressure = weight / (2.0 * 4.2 * 0.5);
    for band in bands {
        assert!(
            ((band["ground_pressure_pa"].as_f64().unwrap() - pressure) / pressure).abs() < 0.01,
            "{band}"
        );
        assert!(
            band["sprocket_mps"].as_f64().unwrap().abs() < 1.0e-6,
            "{band}"
        );
    }
    s.run("sim.input", &json!({"entity": "Car", "throttle": 1.0}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    let read = s.run("vehicle.inspect", &json!({"entity": "Car"})).unwrap();
    let speed = read["speed_mps"].as_f64().unwrap();
    assert!(speed > 0.5, "{read}");
    for band in read["bands"].as_array().unwrap() {
        let sprocket = band["sprocket_mps"].as_f64().unwrap();
        assert!(
            (sprocket - speed).abs() < 0.1 * speed,
            "{band} of {speed} m/s"
        );
    }
    // Null takes the block away.
    let answer = s
        .run("vehicle.set", &json!({"entity": "Car", "tracks": null}))
        .unwrap();
    assert_eq!(answer["vehicle"]["tracks"], Value::Null, "{answer}");
    assert_eq!(
        vehicle_named(&mut s, "Car").unwrap().get("tracks"),
        None,
        "the document keeps the block"
    );
}
