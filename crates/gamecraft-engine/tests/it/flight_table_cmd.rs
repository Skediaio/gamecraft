//! The flight table query exposes the simulation's level-shot samples.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_sim::ballistics::{air_at, flight_table};
use gamecraft_world::{Environment, World};
use serde_json::{Value, json};

fn launcher() -> Value {
    json!({"type": "launcher", "muzzle_velocity_mps": 900, "ballistic_coefficient": 150})
}

#[test]
fn component_table_matches_simulation() {
    let mut session = Session::new(World::new("Range", 1));
    let result = session
        .run("query.flight_table", &json!({"launcher": launcher()}))
        .unwrap();
    let rows = result["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 11);
    assert_eq!(result["muzzle_velocity_mps"], json!(900.0));
    assert_eq!(result["ballistic_coefficient"], json!(150.0));
    let air = air_at(&Environment::default(), None, [0.0; 3]);
    let expected = flight_table(900.0, 150.0, &air, 100.0, 1000.0);
    let row = &rows[1];
    for (field, value) in [
        ("range_m", expected[1].range_m),
        ("time_s", expected[1].time_s),
        ("speed_mps", expected[1].speed_mps),
        ("drop_m", expected[1].drop_m),
    ] {
        assert!((row[field].as_f64().unwrap() - value).abs() < 1e-12);
    }
    assert_eq!(rows[10]["range_m"], json!(1000.0));
}

#[test]
fn entity_and_world_air_work_while_editing_and_playing() {
    let mut session = Session::new(World::new("Range", 1));
    session
        .run(
            "terrain.set",
            &json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
        )
        .unwrap();
    session
        .run(
            "entity.add",
            &json!({"name": "Holder", "at": [0, 0], "components": [launcher()]}),
        )
        .unwrap();
    session
        .run(
            "environment.set",
            &json!({"temperature_c": 40, "sea_level_m": 2000, "wind_speed_mps": 20}),
        )
        .unwrap();
    let standard = session
        .run("query.flight_table", &json!({"launcher": "Holder"}))
        .unwrap();
    let air = air_at(&session.current_world().environment, None, [0.0; 3]);
    let expected = flight_table(900.0, 150.0, &air, 100.0, 1000.0);
    let world = session
        .run(
            "query.flight_table",
            &json!({"launcher": "Holder", "air": "world"}),
        )
        .unwrap();
    assert!(
        (world["rows"][1]["speed_mps"].as_f64().unwrap() - expected[1].speed_mps).abs() < 1e-12
    );
    assert_ne!(standard["rows"][1], world["rows"][1]);
    session.run("sim.start", &json!({})).unwrap();
    assert_eq!(
        session
            .run(
                "query.flight_table",
                &json!({"launcher": "Holder", "air": "world"}),
            )
            .unwrap(),
        world
    );
}

#[test]
fn invalid_parameters_name_the_field() {
    let mut session = Session::new(World::new("Range", 1));
    session
        .run(
            "entity.add",
            &json!({"name": "Empty", "position": [0, 0, 0]}),
        )
        .unwrap();
    for (params, field) in [
        (json!({}), "launcher"),
        (json!({"launcher": "Empty"}), "launcher"),
        (json!({"launcher": "Missing"}), "launcher"),
        (json!({"launcher": {"type": "character"}}), "launcher"),
        (
            json!({"launcher": {"type": "launcher", "ballistic_coefficient": 0}}),
            "ballistic_coefficient",
        ),
        (
            json!({"launcher": {"type": "launcher", "muzzle_velocity_mps": 0}}),
            "muzzle_velocity_mps",
        ),
        (json!({"launcher": launcher(), "step_m": 0}), "step_m"),
        (json!({"launcher": launcher(), "step_m": -1}), "step_m"),
        (
            json!({"launcher": launcher(), "step_m": 200, "max_range_m": 100}),
            "max_range_m",
        ),
        (
            json!({"launcher": launcher(), "max_range_m": 5001}),
            "max_range_m",
        ),
        (json!({"launcher": launcher(), "air": "other"}), "air"),
    ] {
        refuse(&mut session, "query.flight_table", params, &[field]);
    }
}
