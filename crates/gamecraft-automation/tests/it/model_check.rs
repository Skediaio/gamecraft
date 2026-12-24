//! `model.check`: one model file read headlessly, reported with a verdict; its picture through
//! the host's renderer (a fake one here) or skipped without one; bad parameters named; a file
//! cut short a report, never a crash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::models::glb;
use common::models::named_nodes_glb;
use common::*;
use serde_json::{Value, json};
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder holding the mannequin, the example weapon and a model cut short.
fn models() -> TempDir {
    let dir = TempDir::new("model-check");
    let body = std::fs::read(repo().join("examples/characters/mannequin.glb")).unwrap();
    std::fs::write(dir.join("mannequin.glb"), &body).unwrap();
    std::fs::write(dir.join("cut.glb"), &body[..body.len() / 3]).unwrap();
    std::fs::copy(
        repo().join("examples/models/example-weapon.glb"),
        dir.join("weapon.glb"),
    )
    .unwrap();
    dir
}

#[test]
fn the_mannequin_and_the_weapon_are_ok() {
    let dir = models();
    let mut h = host_in(&dir);
    let body = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    assert_eq!(body["verdict"], "ok", "{body}");
    assert_eq!(body["readable"], true);
    assert_eq!(body["skins"][0]["joints"], 74);
    assert_eq!(body["skins"][0]["missing"], json!([]));
    assert!(
        body["clips"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "pose_stand")
    );
    assert!(body.get("picture").is_none(), "no picture unless asked");
    let weapon = ok(&mut h, "model.check", json!({"path": "weapon.glb"}));
    assert_eq!(weapon["verdict"], "ok", "{weapon}");
    assert!(
        weapon["lod"]["levels"].as_u64().unwrap() >= 2,
        "{}",
        weapon["lod"]
    );
    // A joint map beside the model is applied and said.
    std::fs::write(
        dir.join("mannequin.glb.joints.json"),
        br#"{"pelvis": "pelvis"}"#,
    )
    .unwrap();
    let mapped = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    assert_eq!(mapped["joint_map"], true);
    assert_eq!(mapped["verdict"], "ok", "{mapped}");
}

#[test]
fn a_file_cut_short_is_refused_with_its_reason() {
    let dir = models();
    let mut h = host_in(&dir);
    let cut = ok(&mut h, "model.check", json!({"path": "cut.glb"}));
    assert_eq!(cut["verdict"], "refused", "{cut}");
    assert_eq!(cut["readable"], false);
    let said = cut["problems"][0].as_str().unwrap();
    assert!(
        said.contains("cut.glb") && said.contains("cannot be read"),
        "{said}"
    );
}

#[test]
fn bad_parameters_are_named() {
    let dir = models();
    let mut h = host_in(&dir);
    let e = err(&mut h, "model.check", json!({}));
    assert!(e.contains("path"), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "mannequin.obj"}));
    assert!(e.contains("path") && e.contains(".glb"), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "../mannequin.glb"}));
    assert!(e.contains(".."), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "missing.glb"}));
    assert!(e.contains("missing.glb"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true, "width": 3}),
    );
    assert!(e.contains("width") && e.contains("16"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": "yes"}),
    );
    assert!(e.contains("picture"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "colour": 1}),
    );
    assert!(e.contains("colour"), "{e}");
}

#[test]
fn the_picture_is_drawn_on_a_character_or_skipped() {
    let dir = models();
    // Without a renderer: skipped, the report stands.
    let mut h = host_in(&dir);
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true}),
    );
    assert_eq!(r["verdict"], "ok");
    assert!(
        r["picture"]["skipped"]
            .as_str()
            .unwrap()
            .contains("renderer"),
        "{r}"
    );
    // With one: a character on flat ground wears the model, framed by its box; the open
    // world is not the one drawn.
    let (mut h, seen) = host_with_pictures(host_in(&dir));
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true, "width": 320, "height": 240,
               "picture_path": "check.png"}),
    );
    assert_eq!(r["picture"]["width"], 320, "{r}");
    assert!(
        r["picture"]["path"]
            .as_str()
            .unwrap()
            .ends_with("check.png")
    );
    assert!(dir.join("check.png").is_file());
    let seen = seen.borrow();
    let last = seen.last().unwrap();
    assert_eq!(last.world.entity_count(), 1);
    let e = last.world.entities().next().unwrap();
    assert!(e.character().is_some());
    assert_eq!(e.model().unwrap().asset, "model-check/mannequin.glb");
    assert!(last.has_heights);
}

/// A GLB with a box `Body` and two sockets, `socket_hand_r` and `socket_rail`, each carrying
/// what `extras` says beside its data.
fn with_sockets(hand: Value, rail: Value) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0,
        0.0,
    ] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [
            {"name": "Body", "mesh": 0},
            {"name": "socket_hand_r", "translation": [0.02, 0.05, 0.0], "extras": hand},
            {"name": "socket_rail", "translation": [0.0, 0.08, -0.04], "extras": rail},
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteLength": bin.len(), "target": 34962}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 6, "type": "VEC3",
                       "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]}],
    });
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// A socket node's key the engine does not read is said once by `model check`, under the
/// node, as information (2026-12-04, a game's request): not a problem, not a line among the
/// notes, and the verdict stays `ok`. A misspelling of `hides` or `covers` still warns, with
/// the nearest name.
#[test]
fn a_socket_s_unread_key_is_said_once_under_the_node_and_a_misspelling_warns() {
    let dir = TempDir::new("model-check-notes");
    std::fs::write(
        dir.join("noted.glb"),
        with_sockets(
            json!({"gamecraft": {"hand": "right", "source": "m249 v3"}}),
            json!({"gamecraft": {"hides": ["Body"]}}),
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("misspelt.glb"),
        with_sockets(json!({}), json!({"gamecraft": {"hide": ["Body"]}})),
    )
    .unwrap();
    let mut h = host_in(&dir);
    let report = ok(&mut h, "model.check", json!({"path": "noted.glb"}));
    assert_eq!(report["verdict"], "ok", "{report}");
    assert_eq!(report["problems"], json!([]), "{report}");
    assert_eq!(
        report["notes"],
        json!([]),
        "said under the node, not again: {report}"
    );
    let nodes = report["nodes"].as_array().unwrap();
    let hand = nodes.iter().find(|n| n["name"] == "socket_hand_r").unwrap();
    assert_eq!(
        hand["notes"],
        json!([
            "`extras.gamecraft.hand` is not read by the engine",
            "`extras.gamecraft.source` is not read by the engine"
        ]),
        "{hand}"
    );
    let rail = nodes.iter().find(|n| n["name"] == "socket_rail").unwrap();
    assert!(
        rail.get("notes").is_none(),
        "a socket that declares only what is read: {rail}"
    );
    let body = nodes.iter().find(|n| n["name"] == "Body").unwrap();
    assert!(body.get("notes").is_none(), "{body}");

    let report = ok(&mut h, "model.check", json!({"path": "misspelt.glb"}));
    assert_eq!(report["verdict"], "ok", "{report}");
    let notes = report["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1, "{report}");
    let said = notes[0].as_str().unwrap();
    assert!(
        said.contains("`socket_rail`")
            && said.contains("`extras.gamecraft.hide` is not read")
            && said.contains("did you mean `hides`?"),
        "{said}"
    );
}

/// `model check` reads a model through a link inside the read root (2026-12-04, a game's
/// request): a pack's `assets` may be a link to a folder elsewhere, as the game reads it; the
/// model's own folder is its target's. A path out of the root by `..`, by an absolute path
/// or through a folder that is not a link is still refused. Skipped, saying so, where
/// symlinks cannot be made.
#[test]
fn model_check_reads_a_model_through_a_link_inside_the_root() {
    let dir = TempDir::new("model-check-link");
    let elsewhere = TempDir::new("model-check-target");
    let weapon = std::fs::read(repo().join("examples/models/example-weapon.glb")).unwrap();
    std::fs::write(elsewhere.join("rifle.glb"), &weapon).unwrap();
    if std::os::unix::fs::symlink(elsewhere.path(), dir.join("assets")).is_err() {
        println!("skipped: this platform does not let the test make a symlink");
        return;
    }
    let mut h = host_in(&dir);
    let report = ok(&mut h, "model.check", json!({"path": "assets/rifle.glb"}));
    assert_eq!(report["verdict"], "ok", "{report}");
    assert_eq!(report["file"], "assets/rifle.glb");
    assert!(report["nodes"].as_array().unwrap().len() > 10, "{report}");
    // A link to one file, outside the root, from inside it.
    std::os::unix::fs::symlink(elsewhere.join("rifle.glb"), dir.join("linked.glb")).unwrap();
    let report = ok(&mut h, "model.check", json!({"path": "linked.glb"}));
    assert_eq!(report["verdict"], "ok", "{report}");
    // Out of the root by `..`, by an absolute path, or through a folder that is no link:
    // refused.
    let e = err(&mut h, "model.check", json!({"path": "../rifle.glb"}));
    assert!(e.contains("`..` is not allowed"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": elsewhere.path().join("rifle.glb").display().to_string()}),
    );
    assert!(e.contains("outside the read root"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "elsewhere/rifle.glb"}),
    );
    assert!(
        e.contains("does not exist") || e.contains("cannot be read"),
        "{e}"
    );
    // A link is no licence to write: `file.save` over a link out of the root is refused as
    // before.
    std::os::unix::fs::symlink(elsewhere.join("rifle.glb"), dir.join("linked.gamecraft")).unwrap();
    let e = err(
        &mut h,
        "file.save",
        json!({"path": "linked.gamecraft", "overwrite": true}),
    );
    assert!(e.contains("outside the write root"), "{e}");
}

/// A vehicle's model as the glTF conventions want it (`design/physics.md`, *Vehicles*, *The
/// model of a vehicle*): four wheels over their hubs, the driver's seat with its camera, the
/// passenger's, a collision node; `without` leaves nodes out, `extra` adds ones of its own.
/// Each node shows the same quad, so the file is a model the engine reads.
fn vehicle_glb(without: &[&str], extra: &[&str]) -> Vec<u8> {
    let all = [
        "hub_0",
        "wheel_0",
        "hub_1",
        "wheel_1",
        "hub_2",
        "wheel_2",
        "hub_3",
        "wheel_3",
        "socket_seat_driver",
        "socket_camera_driver",
        "socket_seat_passenger",
        "chassis_collider",
    ];
    let names: Vec<&str> = all
        .iter()
        .copied()
        .filter(|name| !without.contains(name))
        .chain(extra.iter().copied())
        .collect();
    let nodes: Vec<(&str, [f64; 3])> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, [i as f64, 0.0, 0.0]))
        .collect();
    named_nodes_glb(&nodes)
}

/// The `vehicle` parameter of a four-wheeled car with a driver and a passenger, as
/// `vehicle.add` takes the component.
fn car() -> Value {
    json!({
        "wheels": [{"position": [-0.8, 0, -1.3]}, {"position": [0.8, 0, -1.3]},
                   {"position": [-0.8, 0, 1.3], "drive": true}, {"position": [0.8, 0, 1.3], "drive": true}],
        "seats": [{"id": "driver", "role": "driver", "position": [-0.4, 0.5, 0], "exit": [-1.5, 0, 0]},
                  {"id": "passenger", "position": [0.4, 0.5, 0], "exit": [1.5, 0, 0]}],
        "engine_force_n": 4000,
    })
}

#[test]
fn a_vehicle_model_is_checked_against_its_component() {
    let dir = TempDir::new("model-check-vehicle");
    std::fs::write(dir.join("car.glb"), vehicle_glb(&[], &[])).unwrap();
    // Without `vehicle`: a plain model, nothing of a vehicle in the report.
    let mut h = host_in(&dir);
    let plain = ok(&mut h, "model.check", json!({"path": "car.glb"}));
    assert_eq!(plain["verdict"], "ok", "{plain}");
    assert!(plain.get("vehicle").is_none(), "{plain}");
    // With it: every wheel and seat found, the collision node listed, the passenger's camera
    // a note.
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": car()}),
    );
    assert_eq!(r["verdict"], "ok", "{r}");
    let v = &r["vehicle"];
    assert_eq!(v["wheels"].as_array().unwrap().len(), 4, "{v}");
    assert_eq!(v["wheels"][3]["wheel"], "wheel_3");
    assert_eq!(v["wheels"][3]["hub"], "hub_3");
    assert_eq!(v["seats"][0]["seat"], "socket_seat_driver");
    assert_eq!(v["seats"][0]["camera"], "socket_camera_driver");
    assert_eq!(v["seats"][1]["camera"], Value::Null);
    assert_eq!(v["colliders"], json!(["chassis_collider"]));
    assert_eq!(v["problems"], json!([]), "{v}");
    assert_eq!(v["notes"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(r["problems"], json!([]), "{r}");
    // The document form, with its `type`, is taken too.
    let mut typed = car();
    typed["type"] = json!("vehicle");
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": typed}),
    );
    assert_eq!(r["verdict"], "ok", "{r}");
}

#[test]
fn a_wheel_node_and_a_seat_socket_missing_are_problems_with_the_nearest() {
    let dir = TempDir::new("model-check-vehicle-missing");
    std::fs::write(
        dir.join("car.glb"),
        vehicle_glb(
            &["wheel_2", "socket_seat_passenger"],
            &["socket_seat_gunner"],
        ),
    )
    .unwrap();
    let mut h = host_in(&dir);
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": car()}),
    );
    assert_eq!(r["verdict"], "drawn_with_problems", "{r}");
    let problems = r["problems"].as_array().unwrap();
    let said: Vec<&str> = problems.iter().map(|p| p.as_str().unwrap()).collect();
    assert!(
        said.iter().any(|p| p.contains(
            "car.glb has no node `wheel_2` for wheel 2 of the vehicle: the picture draws that \
             wheel as a plain cylinder"
        )),
        "{said:?}"
    );
    assert!(
        said.iter().any(|p| p.contains(
            "car.glb has no socket `socket_seat_passenger` for the vehicle's seat `passenger`"
        ) && p.contains("the nearest socket is `socket_seat_gunner`")),
        "{said:?}"
    );
    assert!(
        said.iter().any(|p| p.contains(
            "car.glb has a seat socket `socket_seat_gunner`, which names no seat of this \
             vehicle (its seats: driver, passenger); the nearest is `socket_seat_driver`"
        )),
        "{said:?}"
    );
    assert_eq!(r["vehicle"]["wheels"][2]["wheel"], Value::Null, "{r}");
    assert_eq!(r["vehicle"]["wheels"][2]["hub"], "hub_2");
    // The vehicle's problems are the report's.
    assert_eq!(r["vehicle"]["problems"], r["problems"]);
}

#[test]
fn a_model_without_the_vehicle_s_nodes_is_still_a_model() {
    let dir = TempDir::new("model-check-vehicle-plain");
    std::fs::write(
        dir.join("crate.glb"),
        vehicle_glb(
            &[
                "hub_0",
                "wheel_0",
                "hub_1",
                "wheel_1",
                "hub_2",
                "wheel_2",
                "hub_3",
                "wheel_3",
                "socket_seat_driver",
                "socket_camera_driver",
                "socket_seat_passenger",
            ],
            &["Crate"],
        ),
    )
    .unwrap();
    let mut h = host_in(&dir);
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "crate.glb", "vehicle": car()}),
    );
    assert_eq!(r["readable"], true, "{r}");
    assert_eq!(r["verdict"], "drawn_with_problems", "{r}");
    assert_eq!(r["vehicle"]["wheels"].as_array().unwrap().len(), 4, "{r}");
    // Four wheels without their nodes, two seats without their sockets.
    assert_eq!(r["vehicle"]["problems"].as_array().unwrap().len(), 6, "{r}");
}

#[test]
fn bad_vehicle_parameters_are_named() {
    let dir = TempDir::new("model-check-vehicle-bad");
    std::fs::write(dir.join("car.glb"), vehicle_glb(&[], &[])).unwrap();
    let mut h = host_in(&dir);
    let mut v = |vehicle: Value| {
        err(
            &mut h,
            "model.check",
            json!({"path": "car.glb", "vehicle": vehicle}),
        )
    };
    assert!(
        v(json!(3)).contains("`vehicle` must be object"),
        "{}",
        v(json!(3))
    );
    let e = v(json!({}));
    assert!(e.contains("`vehicle.wheels` is missing"), "{e}");
    let e = v(json!({"wheels": []}));
    assert!(e.contains("`vehicle.wheels` is empty"), "{e}");
    let e = v(json!({"wheels": [1]}));
    assert!(
        e.contains("`vehicle.wheels[0]` must be an object, got a number"),
        "{e}"
    );
    let e = v(json!({"wheels": "four"}));
    assert!(e.contains("`vehicle.wheels` must be an array"), "{e}");
    let e = v(json!({"wheels": vec![json!({"position": [0, 0, 0]}); 33]}));
    assert!(e.contains("33 wheels") && e.contains("at most 32"), "{e}");
    let e = v(json!({"wheels": [{"position": [0, 0, 0]}], "seats": [{"role": "driver"}]}));
    assert!(e.contains("`vehicle.seats[0].id` is missing"), "{e}");
    let e = v(json!({"wheels": [{"position": [0, 0, 0]}], "seats": [{"id": " "}]}));
    assert!(e.contains("`vehicle.seats[0].id` is empty"), "{e}");
    let e = v(json!({"wheels": [{"position": [0, 0, 0]}], "colour": 1}));
    assert!(e.contains("unknown field `colour`"), "{e}");
    let e = v(json!({"wheels": [{"position": [0, 0, 0]}], "seats": [{"id": "driver", "seat": 1}]}));
    assert!(e.contains("unknown field `seat`"), "{e}");
    // A cut file is refused as any model is, with the vehicle given or not.
    std::fs::write(dir.join("cut.glb"), &vehicle_glb(&[], &[])[..40]).unwrap();
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "cut.glb", "vehicle": car()}),
    );
    assert_eq!(r["verdict"], "refused", "{r}");
    assert!(r.get("vehicle").is_none(), "{r}");
}

/// The `vehicle` parameter with every field `vehicle.add` takes since vehicle dynamics
/// step 1 (`design/vehicle-dynamics.md`): the strut's and the tyre's numbers on each wheel,
/// and the vehicle's `wheel_substeps` and `anti_roll`. Only the wheels' count and the seats'
/// ids are read, so none of them may make a check refuse or warn.
fn step_one_car() -> Value {
    let mut v = car();
    v["wheel_substeps"] = json!(16);
    v["anti_roll"] = json!([{"wheels": [0, 1], "n_per_m": 15000.0}]);
    for wheel in v["wheels"].as_array_mut().unwrap() {
        wheel["spring_n_per_m"] = json!(36000.0);
        wheel["bump_n_s_per_m"] = json!(1500.0);
        wheel["rebound_n_s_per_m"] = json!(2000.0);
        wheel["travel_m"] = json!(0.2);
        wheel["bump_stop_m"] = json!(0.05);
        wheel["wheel_mass_kg"] = json!(35.0);
        wheel["tyre_pressure_kpa"] = json!(220.0);
        wheel["tyre_width_m"] = json!(0.205);
        wheel["tyre_sidewall_m"] = json!(0.123);
        wheel["tyre_damping_n_s_per_m"] = json!(200.0);
    }
    v
}

#[test]
fn the_fields_of_vehicle_dynamics_step_1_are_the_component_s_own_and_refuse_nothing() {
    let dir = TempDir::new("model-check-vehicle-step-1");
    std::fs::write(dir.join("car.glb"), vehicle_glb(&[], &[])).unwrap();
    let mut h = host_in(&dir);
    let full = step_one_car();
    // As any vehicle: checked against its wheels and seats, nothing wrong with it, and the
    // report is the one of the same component without those fields.
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": full.clone()}),
    );
    assert_eq!(r["verdict"], "ok", "{r}");
    assert_eq!(r["vehicle"]["wheels"].as_array().unwrap().len(), 4, "{r}");
    assert_eq!(r["vehicle"]["wheels"][3]["hub"], "hub_3", "{r}");
    assert_eq!(
        r["vehicle"]["seats"][0]["camera"], "socket_camera_driver",
        "{r}"
    );
    assert_eq!(r["vehicle"]["problems"], json!([]), "{r}");
    let plain = ok(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": car()}),
    );
    assert_eq!(
        r["vehicle"], plain["vehicle"],
        "the fields of step 1 change nothing"
    );
    assert_eq!(r["problems"], plain["problems"]);
    assert_eq!(r["notes"], plain["notes"]);
    // A field of the component that does not exist is still refused by name.
    let mut typo = step_one_car();
    typo["wheel_substep"] = json!(8);
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "car.glb", "vehicle": typo}),
    );
    assert!(e.contains("unknown field `wheel_substep`"), "{e}");
    // The same through an import: the model is imported and its wheels are said.
    let dir = TempDir::new("model-check-vehicle-step-1-import");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    std::fs::create_dir_all(dir.join("downloads")).unwrap();
    std::fs::write(
        dir.join("downloads/car.glb"),
        vehicle_glb(&["wheel_2"], &[]),
    )
    .unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/car.glb", "to": "vehicles/car.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/car", "vehicle": full}),
    );
    assert!(dir.join("game/assets/vehicles/car.glb").is_file(), "{done}");
    assert_eq!(done["vehicle"]["wheels"][2]["wheel"], Value::Null, "{done}");
    assert!(
        done["vehicle"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p.as_str().unwrap().contains("has no node `wheel_2`")),
        "{done}"
    );
}

/// The example weapon saying how it is held and which clips of a body reload it.
fn reloaded_by(clip: &str) -> Vec<u8> {
    let bytes = std::fs::read(repo().join("examples/models/example-weapon.glb")).unwrap();
    let (doc, bin) = gamecraft_project::model::split_glb(&bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(doc).unwrap();
    for node in doc["nodes"].as_array_mut().unwrap() {
        if node["name"] == "socket_handguard" {
            node["extras"]["gamecraft"] = json!({
                "fingers": {"index": [40, 50, 30]},
                "hold": {"reload_clip": clip},
            });
        }
    }
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap()
}

#[test]
fn a_weapon_is_checked_in_the_hands_of_a_body() {
    let dir = models();
    std::fs::write(dir.join("rifle.glb"), reloaded_by("walk")).unwrap();
    std::fs::write(dir.join("lost.glb"), reloaded_by("reload_rifle")).unwrap();
    let mut h = host_in(&dir);
    let check = |h: &mut _, path: &str, body: &str| {
        ok(h, "model.check", json!({"path": path, "body": body}))
    };
    let fine = check(&mut h, "rifle.glb", "mannequin.glb");
    assert_eq!(fine["verdict"], "ok", "{fine}");
    assert_eq!(
        fine["reload"]["clips"],
        json!([{"name": "walk", "empty": false, "found": true, "left_hand": []}])
    );
    assert_eq!(fine["reload"]["body"], "mannequin.glb");

    let lost = check(&mut h, "lost.glb", "mannequin.glb");
    assert_eq!(lost["verdict"], "drawn_with_problems");
    let said = lost["problems"].to_string();
    assert!(
        said.contains(
            "lost.glb: its reload names the clip `reload_rifle`, which mannequin.glb does not \
             have (its clips are: crawl, "
        ),
        "{said}"
    );

    // A body without arms and fingers.
    let odd = check(&mut h, "rifle.glb", "weapon.glb");
    let said = odd["reload"]["problems"].to_string();
    assert!(said.contains("weapon.glb has no skin"), "{said}");
    assert!(said.contains("weapon.glb has no `socket_hand_l`"), "{said}");

    // A weapon that names no clip is only a note, and nothing is checked without a body.
    let plain = check(&mut h, "weapon.glb", "mannequin.glb");
    assert_eq!(plain["verdict"], "ok", "{plain}");
    assert!(
        plain["notes"]
            .to_string()
            .contains("names no `reload_clip`")
    );
    let alone = ok(&mut h, "model.check", json!({"path": "lost.glb"}));
    assert!(alone.get("reload").is_none());

    let cut = check(&mut h, "rifle.glb", "cut.glb");
    assert!(
        cut["reload"]["problems"]
            .to_string()
            .contains("cut.glb cannot be read")
    );
    let bad = err(
        &mut h,
        "model.check",
        json!({"path": "rifle.glb", "body": "body.txt"}),
    );
    assert!(bad.contains("`body`"), "{bad}");
}
