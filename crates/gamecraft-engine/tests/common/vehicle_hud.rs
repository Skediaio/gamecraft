//! A world for the HUD of a camera that follows a vehicle, shared by the engine's tests and
//! the automation's (which includes this file by path): the commands that make it, in order,
//! each of which must succeed.
//!
//! A flat range with a car on its wheels at (0, 20), facing north, with a drivetrain, so its
//! dashboard has a gear. Its seats, in seat order: a passenger's (`passenger`), the driver's
//! (`driver`) and a bench behind them (`bench`), so the driver's seat is not the first of the
//! list. Three characters stand beside it, `Scout` first in id order (so the world's player
//! character, the one the window follows), then `Driver` and `Passenger`; each carries a
//! launcher whose magazine holds 6, 12 and 3 rounds, so the built-in HUD says whose it is by
//! `weapon.magazine.rounds` (the dashboard is the car's, the same for whoever sits in it). The
//! simulation is not started.

use serde_json::{Value, json};

/// The commands that make the world, in order.
pub fn steps() -> Vec<(&'static str, Value)> {
    vec![
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
        ),
        (
            "entity.add",
            json!({"name": "Car", "at": [0, 20], "offset_m": 0.65, "components": [
                {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                {"type": "body", "mass_kg": 1200},
                {"type": "vehicle", "wheels": [
                    {"position": [-0.8, 0.0, -1.3], "steer": true},
                    {"position": [0.8, 0.0, -1.3], "steer": true},
                    {"position": [-0.8, 0.0, 1.3], "drive": true},
                    {"position": [0.8, 0.0, 1.3], "drive": true}],
                 "seats": [
                    {"id": "passenger", "position": [0.4, 0.1, -0.5],
                     "exit": [1.6, 0.0, -0.5]},
                    {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5],
                     "exit": [-1.6, 0.0, -0.5]},
                    {"id": "bench", "position": [0.0, 0.1, 0.6], "exit": [0.0, 0.0, 2.5]}],
                 "engine_force_n": 4000, "drag": 40, "drivetrain": {}, "brakes": {}}]}),
        ),
        (
            "entity.add",
            json!({"name": "Scout", "at": [0, 23], "components": [
                {"type": "character"},
                {"type": "launcher", "dispersion_mrad": 10, "rate_s": 0.2, "magazine": 6}]}),
        ),
        (
            "entity.add",
            json!({"name": "Driver", "at": [-1.6, 19.5], "components": [
                {"type": "character"},
                {"type": "launcher", "dispersion_mrad": 10, "rate_s": 0.2, "magazine": 12}]}),
        ),
        (
            "entity.add",
            json!({"name": "Passenger", "at": [1.6, 19.5], "components": [
                {"type": "character"},
                {"type": "launcher", "dispersion_mrad": 10, "rate_s": 0.2, "magazine": 3}]}),
        ),
    ]
}
