//! `query.aim`: the firing solution of a launcher against the air and wind of the current
//! world, and a shot fired with it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_sim::Posture;
use gamecraft_sim::aim::{solve, zero_elevation_deg};
use gamecraft_sim::combat::muzzle;
use gamecraft_world::{Component, World};
use serde_json::{Value, json};

/// A flat range with a west wind: `Shooter` (a rifle without spread) at the origin, `Target`
/// 150 m north, `Post` (a launcher on a post) and `Rock` (a shape) beside them.
fn range(wind_mps: f64) -> Session {
    let mut s = Session::new(World::new("Range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"wind_speed_mps": wind_mps, "wind_direction_deg": 270}),
    );
    run(
        "entity.add",
        // A sight line in a rest: the rifle is without spread, and these tests are the
        // sight's and the zero's (`docs/design/ballistics.md`, *The sway of the sight line*).
        json!({"name": "Shooter", "at": [0, 100], "components": [
            {"type": "character", "sway": {"stand_mrad": 0, "crouch_mrad": 0, "prone_mrad": 0}},
            {"type": "launcher", "dispersion_mrad": 0, "muzzle_velocity_mps": 800,
             "ballistic_coefficient": 199.6}]}),
    );
    run(
        "entity.add",
        json!({"name": "Target", "at": [0, -50], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100}]}),
    );
    run(
        "entity.add",
        json!({"name": "Mortar", "at": [5, 100], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 120, "dispersion_mrad": 0}]}),
    );
    run(
        "entity.add",
        json!({"name": "Rock", "at": [20, 100], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    );
    s
}

#[test]
fn the_solution_leads_into_the_wind_and_its_shot_hits() {
    let mut s = range(8.0);
    // It works while editing, on the document.
    let a = s
        .run("query.aim", &json!({"from": "Shooter", "to": "Target"}))
        .unwrap();
    assert_eq!(a["reachable"], json!(true), "{a}");
    let yaw = a["yaw_deg"].as_f64().unwrap();
    let pitch = a["pitch_deg"].as_f64().unwrap();
    assert!(yaw > 0.0 && yaw < 1.0, "{a}");
    // The chest is below the eyes: aimed down, but less than straight at it (the drop).
    let straight = rad_to_deg((1.8 * 0.65 - 1.65_f64).patan2(150.0));
    assert!(pitch > straight && pitch < 1.0, "{a} vs {straight}");
    for key in ["time_of_flight_s", "drop_m", "drift_m"] {
        assert!(a[key].as_f64().unwrap() > 0.0, "{key}: {a}");
    }
    assert!(a["miss_m"].as_f64().unwrap() <= 0.02, "{a}");
    assert_eq!(a["target"], json!([0.0, 0.0 + 1.8 * 0.65, -50.0]));
    // Fired as it says, it hits.
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "sim.fire",
        &json!({"entity": "Shooter", "yaw_deg": yaw, "pitch_deg": pitch}),
    )
    .unwrap();
    let r = s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
    let hit = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "hit")
        .unwrap_or_else(|| panic!("no hit: {r}"))
        .clone();
    assert_eq!(hit["target"], json!(2), "{hit}");
}

/// A range with a west wind whose `Shooter` carries a sight 6.5 cm over the bore of a 5.56 mm
/// round zeroed at 300 m; `Target` stands 150 m north.
fn zeroed_range(wind_mps: f64) -> Session {
    let mut s = Session::new(World::new("Zeroed", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"wind_speed_mps": wind_mps, "wind_direction_deg": 270}),
    );
    run(
        "entity.add",
        // A sight line in a rest: the rifle is without spread, and these tests are the
        // sight's and the zero's (`docs/design/ballistics.md`, *The sway of the sight line*).
        json!({"name": "Shooter", "at": [0, 100], "components": [
            {"type": "character", "sway": {"stand_mrad": 0, "crouch_mrad": 0, "prone_mrad": 0}},
            {"type": "launcher", "dispersion_mrad": 0, "muzzle_velocity_mps": 922,
             "ballistic_coefficient": 135, "sight_height_m": 0.065, "zero_m": 300}]}),
    );
    run(
        "entity.add",
        json!({"name": "Target", "at": [0, -50], "components": [
            {"type": "character"}, {"type": "health", "max": 10000, "current": 10000}]}),
    );
    s
}

/// A launcher with a sight and a zero: `query.aim` starts from the bore and gives the pitch of
/// the sight line, the bore's solution less the elevation of the zero, so that a shot fired as
/// it says passes through the target in the wind, on the document and while it plays.
#[test]
fn a_zeroed_launcher_aims_through_its_solution() {
    let mut s = zeroed_range(8.0);
    let a = s
        .run("query.aim", &json!({"from": "Shooter", "to": "Target"}))
        .unwrap();
    assert_eq!(a["reachable"], json!(true), "{a}");
    assert!(
        (a["from"][1].as_f64().unwrap() - 1.585).abs() < 1e-12,
        "{a}"
    );
    assert!(a["miss_m"].as_f64().unwrap() <= 0.02, "{a}");
    // The same launcher without the zero, solved from the same bore, aims higher by the
    // elevation of its zero.
    let shooter = s
        .document()
        .entities()
        .find(|e| e.name == "Shooter")
        .unwrap();
    let launcher = shooter.launcher().unwrap().clone();
    let bore = muzzle(shooter, &launcher, &Posture::default());
    let mut unsighted = launcher.clone();
    unsighted.sight_height_m = None;
    unsighted.zero_m = None;
    let target = a["target"].as_array().unwrap();
    let to = [
        target[0].as_f64().unwrap(),
        target[1].as_f64().unwrap(),
        target[2].as_f64().unwrap(),
    ];
    let plain = solve(s.current_world(), s.current_heights(), bore, &unsighted, to);
    assert!(plain.reachable, "{plain:?}");
    let elevation = zero_elevation_deg(922.0, 135.0, 0.065, 300.0);
    assert!(elevation > 0.13 && elevation < 0.15, "{elevation}");
    let pitch = a["pitch_deg"].as_f64().unwrap();
    assert!(
        ((plain.pitch_deg - elevation) - pitch).abs() < 1e-9,
        "{} vs {pitch}",
        plain.pitch_deg - elevation
    );
    assert!(pitch < plain.pitch_deg, "{a}");
    // Fired as it says, it hits; the same answer while it plays.
    s.run("sim.start", &json!({})).unwrap();
    let live = s
        .run("query.aim", &json!({"from": "Shooter", "to": "Target"}))
        .unwrap();
    assert_eq!(live, a, "{live}");
    let yaw = a["yaw_deg"].as_f64().unwrap();
    s.run(
        "sim.fire",
        &json!({"entity": "Shooter", "yaw_deg": yaw, "pitch_deg": pitch}),
    )
    .unwrap();
    let r = s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
    let hit = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event"] == "hit")
        .unwrap_or_else(|| panic!("no hit: {r}"))
        .clone();
    assert_eq!(hit["target"], json!(2), "{hit}");
    assert!(
        (hit["point"][1].as_f64().unwrap() - to[1]).abs() < 0.1,
        "{hit} vs {to:?}"
    );

    // A new zero while it plays: the solution follows at once (a nearer zero raises the bore
    // less, so the sight line aims higher). The target keeps its feet through the hit (its
    // health is far from used up): a body that is down is aimed at where it lies, lower, and
    // that is `lying_rest.rs`'s to say.
    let mut rezeroed = launcher.clone();
    rezeroed.zero_m = Some(100.0);
    s.run(
        "entity.set_component",
        &json!({"id": "Shooter", "component": Component::Launcher(rezeroed)}),
    )
    .unwrap();
    let near = s
        .run("query.aim", &json!({"from": "Shooter", "to": "Target"}))
        .unwrap();
    assert!(near["pitch_deg"].as_f64().unwrap() > pitch, "{near} vs {a}");
}

/// `component.list` describes the sight and the zero of a launcher, and its example, which
/// sets both, is a component a world takes.
#[test]
fn component_list_describes_the_sight_and_the_zero() {
    let mut s = zeroed_range(0.0);
    let list = s.run("component.list", &json!({})).unwrap();
    let launcher = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "launcher")
        .unwrap();
    let field = |name: &str| {
        launcher["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap_or_else(|| panic!("no {name}: {launcher}"))
    };
    for name in ["sight_height_m", "zero_m"] {
        assert_eq!(field(name)["default"], Value::Null, "{name}");
        assert!(field(name)["unit"] == json!("m"), "{name}");
        assert!(launcher["example"][name].is_number(), "{name}");
    }
    let example = launcher["example"].clone();
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Gun", "at": [40, 0], "components": [example]}),
        )
        .unwrap();
    assert_eq!(id["id"], json!(3), "{id}");
}

#[test]
fn points_other_launchers_and_out_of_reach() {
    let mut s = range(0.0);
    // A point; the launcher of another entity, fired from `from`.
    let a = s
        .run(
            "query.aim",
            &json!({"from": "Shooter", "to": [0, 1.65, -300]}),
        )
        .unwrap();
    assert_eq!(a["reachable"], json!(true), "{a}");
    let slow = s
        .run(
            "query.aim",
            &json!({"from": "Shooter", "to": [0, 1.65, -300], "launcher": "Mortar"}),
        )
        .unwrap();
    assert_eq!(slow["reachable"], json!(true), "{slow}");
    assert!(
        slow["pitch_deg"].as_f64().unwrap() > a["pitch_deg"].as_f64().unwrap() * 5.0,
        "{slow} vs {a}"
    );
    // The mortar alone: from its post, but 3 km is beyond 120 m/s.
    let far = s
        .run("query.aim", &json!({"from": "Mortar", "to": [0, 0, -3000]}))
        .unwrap();
    assert_eq!(far["reachable"], json!(false), "{far}");
}

#[test]
fn bad_parameters_are_named() {
    let mut s = range(0.0);
    for (params, needles) in [
        (json!({"from": "Nobody", "to": [0, 0, 0]}), vec!["`from`"]),
        (
            json!({"from": "Rock", "to": [0, 0, 0]}),
            vec!["launcher", "Rock"],
        ),
        (json!({"from": "Target", "to": [0, 0, 0]}), vec!["launcher"]),
        (
            json!({"from": "Shooter", "to": [0, 0]}),
            vec!["`to`", "[x, y, z]"],
        ),
        (json!({"from": "Shooter", "to": true}), vec!["`to`"]),
        (
            json!({"from": "Shooter", "to": "Nobody"}),
            vec!["`to`", "Nobody"],
        ),
        (
            json!({"from": "Shooter", "to": "Shooter"}),
            vec!["`to`", "itself"],
        ),
        (
            json!({"from": "Shooter", "to": [0, 0, 0], "launcher": "Rock"}),
            vec!["`launcher`"],
        ),
        (json!({"from": "Shooter"}), vec!["`to`"]),
    ] {
        refuse(&mut s, "query.aim", params, &needles);
    }
}
