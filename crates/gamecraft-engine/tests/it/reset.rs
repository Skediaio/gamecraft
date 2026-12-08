//! `body.teleport` with `still: true`: the reset of a car that rolled or is stuck, a command
//! the window, a script and an agent can give while the world plays. The body arrives at rest
//! and its wheels forget what they were doing; without `still` the velocity stays, as before.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn ticks(s: &mut Session, n: u64) {
    run(s, "sim.step", json!({"ticks": n}));
}

/// A car on tyres on flat `ground` (a material the engine knows), a driver seated, playing.
fn car(ground: &str) -> Session {
    let mut s = Session::new(gamecraft_world::World::new("reset", 11));
    run(
        &mut s,
        "material.set",
        json!({"name": ground, "resistance_mpa": 2.0}),
    );
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4, "material": ground}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Car", "at": [0, 0], "offset_m": 1.0, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.7, 4.0]},
            {"type": "body", "mass_kg": 1300},
            {"type": "vehicle", "engine_force_n": 6000, "drag": 40, "seats": [
                {"id": "driver", "role": "driver", "position": [-0.4, 0.25, -0.3],
                 "exit": [-2.2, 0.0, -0.3]}], "wheels": [
                {"position": [-0.8, 0.0, -1.3], "steer": true, "radius_m": 0.4,
                 "suspension_m": 0.4, "tyre_pressure_kpa": 220},
                {"position": [0.8, 0.0, -1.3], "steer": true, "radius_m": 0.4,
                 "suspension_m": 0.4, "tyre_pressure_kpa": 220},
                {"position": [-0.8, 0.0, 1.3], "drive": true, "radius_m": 0.4,
                 "suspension_m": 0.4, "tyre_pressure_kpa": 220},
                {"position": [0.8, 0.0, 1.3], "drive": true, "radius_m": 0.4,
                 "suspension_m": 0.4, "tyre_pressure_kpa": 220}
            ]}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Driver", "at": [-3, 0], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    s
}

fn throttle(s: &mut Session, open: f64, n: u64) {
    run(
        s,
        "sim.input",
        json!({"entity": "Driver", "throttle": open, "steer": 0.0, "brake": 0.0}),
    );
    ticks(s, n);
}

/// The car's rigid body as `sim.state` lists it.
fn body(s: &mut Session) -> Value {
    let state = run(s, "sim.state", json!({"for": "Driver", "hash": false}));
    state["bodies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == "Car")
        .unwrap_or_else(|| panic!("no body of the Car in {state}"))
        .clone()
}

/// How fast a body `sim.state` lists moves, in m/s.
fn speed(body: &Value) -> f64 {
    let v = body["velocity_mps"].as_array().unwrap();
    let (x, y, z) = (
        v[0].as_f64().unwrap(),
        v[1].as_f64().unwrap(),
        v[2].as_f64().unwrap(),
    );
    (x * x + y * y + z * z).sqrt()
}

/// Whether a body `sim.state` lists is at rest, to the bit.
fn at_rest(body: &Value) -> bool {
    ["velocity_mps", "angular_velocity_dps"]
        .iter()
        .all(|field| {
            body[field]
                .as_array()
                .is_some_and(|v| v.iter().all(|c| c.as_f64() == Some(0.0)))
        })
}

fn wheels(s: &mut Session) -> Vec<Value> {
    run(s, "vehicle.inspect", json!({"entity": "Car"}))["wheels"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn a_teleport_without_still_keeps_the_velocity_as_before() {
    let mut s = car("asphalt");
    throttle(&mut s, 1.0, 120);
    let before = body(&mut s);
    assert!(speed(&before) > 3.0, "{before}");
    let after = run(
        &mut s,
        "body.teleport",
        json!({"entity": "Car", "position": [0, 1.0, 20]}),
    );
    assert!(
        (speed(&after["body"]) - speed(&before)).abs() < 1e-9,
        "{after}"
    );
    assert!(!at_rest(&after["body"]), "{after}");
}

#[test]
fn a_still_teleport_stops_the_car_its_wheels_and_what_they_sank_into() {
    let mut s = car("mud");
    throttle(&mut s, 1.0, 150);
    let moving = body(&mut s);
    assert!(speed(&moving) > 2.0, "{moving}");
    let spun = wheels(&mut s);
    assert!(
        spun.iter()
            .any(|w| w["spin_rad_s"].as_f64().unwrap().abs() > 5.0),
        "{spun:?}"
    );
    assert!(
        spun.iter().any(|w| w["sinkage_m"].as_f64().unwrap() > 0.01),
        "{spun:?}"
    );
    // The reset: back on its wheels where it started, at rest.
    let reset = run(
        &mut s,
        "body.teleport",
        json!({"entity": "Car", "position": [0, 1.0, 0], "yaw_deg": 0, "pitch_deg": 0,
               "roll_deg": 0, "still": true}),
    );
    let stopped = &reset["body"];
    assert!(at_rest(stopped), "{reset}");
    assert_eq!(stopped["roll_deg"], json!(0.0), "{reset}");
    let still = wheels(&mut s);
    for wheel in &still {
        assert_eq!(wheel["spin_rad_s"], json!(0.0), "{wheel}");
        assert_eq!(wheel["sinkage_m"], json!(0.0), "{wheel}");
        assert_eq!(wheel["slip_mps"], json!(0.0), "{wheel}");
        assert_eq!(wheel["slip_ratio"], json!(0.0), "{wheel}");
    }
    // And it stays: its wheels start unloaded, so it settles onto its springs, and with no
    // input it does not roll away over the next six seconds.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Driver", "throttle": 0.0, "steer": 0.0, "brake": 1.0}),
    );
    ticks(&mut s, 360);
    let after = body(&mut s);
    assert!(speed(&after) < 1e-4, "{after}");
    assert!(
        (after["position"][2].as_f64().unwrap()).abs() < 0.05,
        "{after}"
    );
    // Throttle moves it again: the wheels and the drivetrain were reset, not broken.
    throttle(&mut s, 1.0, 120);
    assert!(speed(&body(&mut s)) > 2.0);
}

#[test]
fn still_alone_stops_the_car_where_it_is_and_nothing_given_is_refused() {
    let mut s = car("asphalt");
    throttle(&mut s, 1.0, 120);
    let before = body(&mut s);
    let after = run(
        &mut s,
        "body.teleport",
        json!({"entity": "Car", "still": true}),
    );
    assert!(at_rest(&after["body"]), "{after}");
    assert_eq!(after["body"]["position"], before["position"]);
    let mut s = car("asphalt");
    let error = s
        .run("body.teleport", &json!({"entity": "Car", "still": false}))
        .unwrap_err();
    let said = error.to_string();
    assert!(
        said.contains("give `position`, `yaw_deg`, `pitch_deg`, `roll_deg` or `still: true`"),
        "{said}"
    );
}

/// A rule reads a car as it drives (`speed`, `tilt`, `facing`, 2026-12-07): what a course's
/// script needs to time a run, see a roll and know the way a car points.
#[test]
fn expressions_read_a_car_s_speed_tilt_and_facing() {
    let mut s = car("asphalt");
    run(&mut s, "var.set", json!({"name": "go", "value": 0}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "read", "when": {"event": "var", "name": "go"}, "once": false, "do": [
            {"command": "var.set", "params": {"name": "v",
             "value": {"expr": "speed(\"Car\")"}}},
            {"command": "var.set", "params": {"name": "lean",
             "value": {"expr": "tilt(\"Car\")"}}},
            {"command": "var.set", "params": {"name": "fx",
             "value": {"expr": "facing(\"Car\")[0]"}}},
            {"command": "var.set", "params": {"name": "fz",
             "value": {"expr": "facing(\"Car\")[2]"}}},
            {"command": "var.set", "params": {"name": "walker",
             "value": {"expr": "speed(\"Driver\")"}}},
            {"command": "var.set", "params": {"name": "box",
             "value": {"expr": "speed(\"Car\") + tilt(\"Car\")"}}}
        ]}),
    );
    // A trigger fires at the tick after the variable changed.
    run(&mut s, "var.set", json!({"name": "go", "value": 1}));
    ticks(&mut s, 1);
    let read = |s: &Session, name: &str| s.current_world().vars[name].clone();
    // Standing at the start: still, upright, facing north.
    assert!(matches!(read(&s, "v"), gamecraft_world::VarValue::Number(v) if v < 0.01));
    assert!(matches!(read(&s, "lean"), gamecraft_world::VarValue::Number(t) if t.abs() < 1e-6));
    assert!(matches!(read(&s, "fx"), gamecraft_world::VarValue::Number(x) if x.abs() < 1e-6));
    assert!(
        matches!(read(&s, "fz"), gamecraft_world::VarValue::Number(z) if (z + 1.0).abs() < 1e-6)
    );
    // A character's body is read too.
    assert!(matches!(read(&s, "walker"), gamecraft_world::VarValue::Number(v) if v < 0.01));
    // Driving north: the speed is the body's, as vehicle.inspect reads it.
    throttle(&mut s, 1.0, 150);
    run(&mut s, "var.set", json!({"name": "go", "value": 2}));
    ticks(&mut s, 1);
    let shown = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}))["speed_mps"]
        .as_f64()
        .unwrap();
    assert!(shown > 3.0, "{shown}");
    let read = |s: &Session, name: &str| s.current_world().vars[name].clone();
    // The body's speed, with its vertical part and as the physics left it after the model's
    // step: close to what the dashboard reads, not the same number.
    let v = match read(&s, "v") {
        gamecraft_world::VarValue::Number(v) => v,
        other => panic!("{other:?}"),
    };
    assert!((v - shown).abs() < 0.1 * shown.max(1.0), "{v} vs {shown}");
    // Turned east and laid on its side: facing east, tilted 90 (a tick later the car on its
    // side has started to move, so the way it points is read to a hundredth).
    run(
        &mut s,
        "body.teleport",
        json!({"entity": "Car", "yaw_deg": -90, "roll_deg": 90}),
    );
    run(&mut s, "var.set", json!({"name": "go", "value": 3}));
    ticks(&mut s, 1);
    let read = |s: &Session, name: &str| s.current_world().vars[name].clone();
    assert!(
        matches!(read(&s, "lean"), gamecraft_world::VarValue::Number(t) if (t - 90.0).abs() < 1e-6),
        "{:?}",
        read(&s, "lean")
    );
    assert!(
        matches!(read(&s, "fx"), gamecraft_world::VarValue::Number(x) if (x - 1.0).abs() < 0.01),
        "{:?}",
        read(&s, "fx")
    );
    assert!(
        matches!(read(&s, "fz"), gamecraft_world::VarValue::Number(z) if z.abs() < 0.05),
        "{:?}",
        read(&s, "fz")
    );
    // expr.check knows them, and a typo is told the nearest.
    let listed = run(
        &mut s,
        "expr.check",
        json!({"source": "tilt(\"Car\") + facing(\"Car\")[1]"}),
    );
    let functions: Vec<&str> = listed["functions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert_eq!(functions, ["facing", "tilt"]);
    let error = s
        .run("expr.check", &json!({"source": "sped(\"Car\")"}))
        .unwrap();
    assert_eq!(error["ok"], json!(false), "{error}");
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("unknown function `sped`; did you mean `speed`?"),
        "{error}"
    );
}

/// The dashboard on the HUD (`vehicle.speed_kmh` and its kin, 2026-12-07): what a seated
/// driver's HUD reads of the vehicle, as `vehicle.inspect` does.
#[test]
fn the_hud_shows_the_seated_driver_s_speed_and_gear() {
    use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
    use std::sync::Arc;

    let mut s = car("asphalt");
    let profile = Profile::parse(
        &json!({"gamecraft_hud": 1, "id": "dash", "widgets": [
            {"kind": "text", "bind": "vehicle.speed_kmh"},
            {"kind": "text", "bind": "vehicle.speed_mps"},
            {"kind": "text", "bind": "vehicle.gear"},
            {"kind": "text", "bind": "vehicle.engine_rpm"}]})
        .to_string(),
        "dash.json",
    )
    .unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(profile),
            pack: None,
        }],
        default: Some("dash".into()),
    });
    let shown = |s: &mut Session| -> Vec<Value> {
        s.run("hud.state", &json!({"for": "Driver"})).unwrap()["widgets"]
            .as_array()
            .unwrap()
            .clone()
    };
    let of = |widgets: &[Value], bind: &str| -> Value {
        widgets
            .iter()
            .find(|w| w["bind"] == bind)
            .unwrap_or_else(|| panic!("no widget bound to {bind}"))["value"]
            .clone()
    };
    // On foot: nothing of a vehicle.
    run(&mut s, "vehicle.exit", json!({"entity": "Driver"}));
    assert_eq!(of(&shown(&mut s), "vehicle.speed_kmh"), Value::Null);
    run(
        &mut s,
        "vehicle.enter",
        json!({"entity": "Driver", "vehicle": "Car"}),
    );
    throttle(&mut s, 1.0, 150);
    let car = run(&mut s, "vehicle.inspect", json!({"entity": "Car"}));
    let widgets = shown(&mut s);
    let mps = car["speed_mps"].as_f64().unwrap();
    assert!(mps > 3.0, "{car}");
    let read = of(&widgets, "vehicle.speed_mps").as_f64().unwrap();
    assert!((read - mps).abs() < 1e-9, "{widgets:?}");
    let read = of(&widgets, "vehicle.speed_kmh").as_f64().unwrap();
    assert!((read - mps * 3.6).abs() < 1e-9, "{widgets:?}");
    // A vehicle without a drivetrain has no gear and no engine speed to show.
    assert!(car["drivetrain"].is_null(), "{car}");
    assert_eq!(of(&widgets, "vehicle.gear"), Value::Null, "{widgets:?}");
    assert_eq!(
        of(&widgets, "vehicle.engine_rpm"),
        Value::Null,
        "{widgets:?}"
    );
}

/// The reset of a car is a rule of a pack (`examples/ridgeback-run`): a trigger's `do` and a
/// script's steps may run `body.teleport`, the command that puts a body somewhere else between
/// two ticks (2026-12-07). Before, both refused it as a play command a rule may not run.
#[test]
fn a_rule_of_the_pack_puts_the_car_back_on_the_road() {
    let teleport = json!({"entity": "Car", "position": [4, 1.0, 30], "yaw_deg": 90, "still": true});
    for how in ["trigger", "script"] {
        let mut s = car("asphalt");
        run(&mut s, "var.set", json!({"name": "penalty_s", "value": 0}));
        let when = json!({"event": "var", "name": "reset"});
        match how {
            "trigger" => run(
                &mut s,
                "trigger.add",
                json!({"id": "reset", "when": when, "once": false, "do": [
                    {"command": "body.teleport", "params": teleport},
                    {"command": "var.set", "params": {"name": "penalty_s", "add": 10}}]}),
            ),
            _ => run(
                &mut s,
                "script.add",
                json!({"id": "reset", "when": when, "source": r#"
if variable("reset") == 1 {
  emit("body.teleport", #{entity: "Car", position: [4, 1.0, 30], yaw_deg: 90.0, still: true});
  emit("var.set", #{name: "penalty_s", add: 10});
}"#}),
            ),
        };
        throttle(&mut s, 1.0, 120);
        let moving = body(&mut s);
        assert!(speed(&moving) > 3.0, "{how}: {moving}");
        // R: the car is back on the road, at rest, the way the course runs, for ten seconds.
        run(&mut s, "var.set", json!({"name": "reset", "value": 1}));
        ticks(&mut s, 1);
        let state = run(&mut s, "sim.state", json!({"for": "Driver", "hash": false}));
        assert_eq!(state["trigger_errors"], json!([]), "{how}: {state}");
        let back = body(&mut s);
        // A tick later the car has started to settle onto its springs: nearly at rest.
        assert!(speed(&back) < 0.5, "{how}: {back}");
        let at = back["position"].as_array().unwrap();
        assert!(
            (at[0].as_f64().unwrap() - 4.0).abs() < 1e-6,
            "{how}: {back}"
        );
        assert!(
            (at[2].as_f64().unwrap() - 30.0).abs() < 1e-6,
            "{how}: {back}"
        );
        assert!(
            (back["rotation_y_deg"].as_f64().unwrap() - 90.0).abs() < 1e-6,
            "{how}: {back}"
        );
        assert!(
            matches!(s.current_world().vars["penalty_s"], gamecraft_world::VarValue::Number(p) if p == 10.0),
            "{how}: {:?}",
            s.current_world().vars["penalty_s"]
        );
    }
}
