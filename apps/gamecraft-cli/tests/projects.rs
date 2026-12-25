//! The Skirmish as a project and its night mod, through the built binary: the project is the
//! committed world, the mod changes exactly what it says, an edit of a game entity is saved
//! into the mod, the playthrough still wins, and the index finds the enemies near the village.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use gamecraft_world::{Spawn, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn examples() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|p| p.parent())
        .unwrap()
        .join("examples")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

/// Runs the binary; it must exit with code 0 and print one JSON answer.
fn json_of(args: &[&str]) -> Value {
    let ran = run(args);
    assert_eq!(ran.code, 0, "{args:?}: {}{}", ran.out, ran.err);
    serde_json::from_str(ran.out.trim()).unwrap_or_else(|e| panic!("{args:?}: not JSON: {e}"))
}

/// The world a project resolves to, through `project export`.
fn exported(project: &Path, temp: &Temp) -> World {
    let out = temp.path("export.gamecraft");
    json_of(&["project", "export", &text(project), "--out", &text(&out)]);
    World::from_json(&std::fs::read_to_string(&out).unwrap()).unwrap()
}

/// A pack's folder as the host hands it to the project crate: its files by relative path.
fn pack_of(dir: &Path) -> gamecraft_project::PackSource {
    gamecraft_project::PackSource {
        location: text(dir),
        files: files(dir)
            .into_iter()
            .map(|(p, t)| {
                let rel = p
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                (rel, t)
            })
            .collect(),
        assets: BTreeMap::new(),
        binary: BTreeMap::new(),
    }
}

/// `w` without layers and with its prefabs sorted by id.
fn without_layers(mut w: World) -> World {
    let ids: Vec<_> = w.entities().map(|e| e.id).collect();
    for id in ids {
        w.entity_mut(id).unwrap().layer = None;
    }
    w.prefabs.sort_by(|a, b| a.id.cmp(&b.id));
    w
}

/// Copies the folder `from` to `to`, recursively (without an index).
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".gamecraft-index" {
            continue;
        }
        let target = to.join(&name);
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every file under `dir` with its text.
fn files(dir: &Path) -> BTreeMap<PathBuf, String> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            // The index and the terrain's tile cache are derived, ignored by git.
            if path.ends_with(".gamecraft-index") || path.ends_with("terrain/cache") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else {
                // Model assets are binary: compared as bytes, shown lossily.
                let bytes = std::fs::read(&path).unwrap();
                out.insert(path.clone(), String::from_utf8_lossy(&bytes).into_owned());
            }
        }
    }
    out
}

/// The Skirmish and its mod copied into a temporary folder, side by side as in `examples/`.
fn copied(tag: &str) -> Temp {
    let temp = Temp::new(tag);
    copy(
        &examples().join("skirmish/project"),
        &temp.path("skirmish/project"),
    );
    copy(
        &examples().join("skirmish-night-mod"),
        &temp.path("skirmish-night-mod"),
    );
    temp
}

#[test]
fn the_skirmish_project_resolves_to_the_committed_world() {
    let temp = Temp::new("skirmish-project");
    let project = exported(&examples().join("skirmish/project"), &temp);
    let committed = World::from_json(
        &std::fs::read_to_string(examples().join("skirmish/world.gamecraft")).unwrap(),
    )
    .unwrap();
    // The layers keep the committed order, so even the runtime ids are the same.
    assert_eq!(without_layers(project.clone()), without_layers(committed));
    let layer_of = |name: &str| {
        project
            .entity(project.find(name).unwrap())
            .unwrap()
            .layer
            .clone()
    };
    assert_eq!(layer_of("Oak 1").as_deref(), Some("terrain-features"));
    assert_eq!(layer_of("Wall 3").as_deref(), Some("terrain-features"));
    // `village` is the project's default layer (its world.json names it): an entity of its
    // file is on the default layer, which the document shows as no layer at all.
    assert_eq!(layer_of("House 2"), None);
    assert_eq!(layer_of("Patrol Alpha").as_deref(), Some("enemies"));
}

/// A world as JSON without what layering changes: the entities (compared by name apart), the
/// next id, and the camera's target as the name of its entity (a project writes the target by
/// name, because it numbers its entities by layer).
fn the_game(world: &World) -> serde_json::Value {
    let mut json: serde_json::Value = serde_json::from_str(&world.to_json().unwrap()).unwrap();
    let object = json.as_object_mut().unwrap();
    for key in ["entities", "next_entity_id"] {
        object.remove(key);
    }
    let target = world
        .view
        .camera
        .as_ref()
        .and_then(|c| c.target.as_ref())
        .and_then(|t| match t {
            gamecraft_world::CameraTarget::Id(id) => world.entity(*id).map(|e| e.name.clone()),
            gamecraft_world::CameraTarget::Reference(name) => Some(name.clone()),
        });
    if let Some(target) = target
        && let Some(camera) = object
            .get_mut("view")
            .and_then(|v| v.get_mut("camera"))
            .and_then(|c| c.as_object_mut())
    {
        camera.insert("target".into(), serde_json::Value::String(target));
    }
    json
}

/// The entities of a world by name, without their ids and layers, those of one name sorted by
/// their text (a name is not unique: the doorsteps are all called Doorstep).
fn entities_by_name(world: &World) -> std::collections::BTreeMap<String, Vec<serde_json::Value>> {
    let mut by_name: std::collections::BTreeMap<String, Vec<serde_json::Value>> =
        std::collections::BTreeMap::new();
    for e in world.entities() {
        let mut json = serde_json::to_value(e).unwrap();
        let object = json.as_object_mut().unwrap();
        for key in ["id", "layer"] {
            object.remove(key);
        }
        by_name.entry(e.name.clone()).or_default().push(json);
    }
    for list in by_name.values_mut() {
        list.sort_by_key(|entity| entity.to_string());
    }
    by_name
}

/// Courier as a project: its pack's sounds, HUD, menus and controls aside, it is the committed
/// world. Its entities lie on twelve layers, and a project gives them string ids and numbers
/// them in the order of its layers, so the world and the project are compared apart from ids,
/// and the project's state hash is its own (pinned here). It plays the same game: the
/// playthrough wins with the same objectives, and its camera follows the courier.
#[test]
fn the_courier_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("courier-project");
    let dir = examples().join("courier");
    let project = exported(&dir.join("project"), &temp);
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    assert!(
        project.sound.is_some(),
        "the project keeps the sound settings"
    );
    assert_eq!(the_game(&project), the_game(&committed));
    assert_eq!(entities_by_name(&project), entities_by_name(&committed));
    assert_eq!(project.entities().count(), 110);
    assert_eq!(
        project.view.camera.as_ref().and_then(|c| c.target.as_ref()),
        Some(&gamecraft_world::CameraTarget::Reference("Player".into())),
        "the project's camera follows the courier by name"
    );
    let played = json_of(&[
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "290",
    ]);
    let lone = json_of(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "290",
    ]);
    // Moved on 2026-12-06 with the navigation's exact marking of a removed entity, and again
    // the same day when a patrol held back by what the mesh does not know began to say so
    // (`tests/prototypes.rs`, `COURIER_HASH`).
    assert_eq!(played["hash"], json!("2733bb7699a7a5fd"), "{played}");
    assert_eq!(
        played["objectives"], lone["objectives"],
        "the same game: {played}"
    );
    let won = |state: &serde_json::Value| {
        state["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["key"] == "courier.won")
            .map(|m| m["text"].clone())
    };
    assert_eq!(
        won(&played),
        Some(json!(
            "Every parcel delivered: you win. Press F6 to run again."
        )),
        "the project's words are in its language"
    );
    assert_eq!(
        won(&lone),
        Some(json!("courier.won")),
        "a world file alone has no language: the key is shown"
    );
    assert!(
        played["messages"].to_string().contains("you win"),
        "the message is in the language of the project: {}",
        played["messages"]
    );
}

/// Stackfall as a project: its pack's HUD, menus and keys aside, it is the committed world,
/// its camera included, and it plays the same.
#[test]
fn the_stackfall_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("stackfall-project");
    let dir = examples().join("stackfall");
    let project = exported(&dir.join("project"), &temp);
    assert_eq!(
        project.view.camera.clone().unwrap().projection,
        gamecraft_world::CameraProjection::Orthographic,
        "the project keeps the orthographic camera"
    );
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    assert_eq!(without_layers(project.clone()), without_layers(committed));
    let played = json_of(&[
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "10",
    ]);
    let lone = json_of(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "10",
    ]);
    assert_eq!(played["hash"], lone["hash"], "{played}");
    assert_eq!(played["objectives"][0]["status"], json!("done"), "{played}");
}

/// Mirror Garden as a project: its pack's HUD, menus and keys aside, it is the committed world,
/// its camera and its rule of turns included, and it plays the same, turn by turn.
#[test]
fn the_mirror_garden_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("mirror-garden-project");
    let dir = examples().join("mirror-garden");
    let project = exported(&dir.join("project"), &temp);
    assert_eq!(
        project.view.camera.clone().unwrap().projection,
        gamecraft_world::CameraProjection::Orthographic,
        "the project keeps the orthographic camera"
    );
    assert!(
        project.view.turn_based,
        "the project keeps the rule of turns"
    );
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    assert_eq!(without_layers(project.clone()), without_layers(committed));
    let played = json_of(&[
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--ticks",
        "0",
    ]);
    let lone = json_of(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--ticks",
        "0",
    ]);
    assert_eq!(played["hash"], lone["hash"], "{played}");
    assert_eq!(played["objectives"][0]["status"], json!("done"), "{played}");
}

/// The state hash of the Lamplighter Drift project after the playthrough and 40 s in all. It is
/// not the lone world's (`LAMPLIGHTER_WON_HASH` in `prototypes.rs`): a project's world.json
/// names the camera's target (`Focus`) where the world file gives its id, and the camera is
/// document text, hashed as every camera field is (`design/camera.md`, *Look*).
const LAMPLIGHTER_PROJECT_HASH: &str = "be16337ee4f4ab96";

/// Lamplighter Drift as a project: its sheets came along (a project's world.json keeps them,
/// `worlds/drift/world.json` says all nine), its side-on camera too, it is the committed
/// world and it plays the same game.
#[test]
fn the_lamplighter_drift_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("lamplighter-project");
    let dir = examples().join("lamplighter-drift");
    let project = exported(&dir.join("project"), &temp);
    assert_eq!(project.sheets.len(), 9, "the project keeps its sheets");
    assert!(project.sheet("town").is_some() && project.sheet("glider").is_some());
    let camera = project
        .view
        .camera
        .clone()
        .expect("the project keeps its camera");
    assert_eq!(
        camera.projection,
        gamecraft_world::CameraProjection::Orthographic,
        "the project keeps the side-on camera of the world"
    );
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    // The project names the camera's target (`Focus`), the committed file gives its id: the
    // same entity, so the target is compared apart from the rest.
    let (project_focus, committed_focus) = (
        project
            .view
            .camera
            .as_ref()
            .and_then(|c| c.resolve_target(&project))
            .map(|e| e.id),
        committed
            .view
            .camera
            .as_ref()
            .and_then(|c| c.resolve_target(&committed))
            .map(|e| e.id),
    );
    assert_eq!(
        project_focus, committed_focus,
        "the camera follows the same entity"
    );
    let as_json = |w: &World| {
        let mut v: Value =
            serde_json::from_str(&without_layers(w.clone()).to_json().unwrap()).unwrap();
        v["view"]["camera"]["target"] = json!("apart");
        v
    };
    assert_eq!(
        as_json(&project),
        as_json(&committed),
        "the project is the committed world"
    );
    let args = [
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "40",
    ];
    let first = json_of(&args);
    let second = json_of(&args);
    assert_eq!(first["objectives"][0]["status"], json!("done"), "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(
        first["hash"], second["hash"],
        "the project plays the same twice"
    );
    assert_eq!(
        first["hash"], LAMPLIGHTER_PROJECT_HASH,
        "golden hash changed"
    );
}

/// Every example's `controls.json` is used, and binds the keys its start screen names. A
/// controls file with one wrong entry is refused as a whole, with a warning, and the engine's
/// defaults play instead: Stackfall's and Skyllop's files named an engine action (`move_right`,
/// `move_back`), so their arrow and A/D keys did nothing in the window while every test,
/// which sends `sim.input`, stayed green (2026-12-05).
///
/// The three games no longer unbind the look to keep their view still (2026-12-06): the mouse
/// is bound to `look_x` and `look_y` and Alt to `free_look` as the engine binds them, their
/// cameras (`fixed`, `follow`, `top_down`) take none of it, and their controls lists leave
/// the three out (`design/camera.md`, *Look*).
#[test]
fn every_example_controls_file_is_used_and_binds_the_keys_its_screen_names() {
    let temp = Temp::new("example-controls");
    let root = text(&examples());
    let mut server = Server::start("serve", &["--automation-read-root", &root], &temp.0);
    let binding = |actions: &Value, action: &str, input: &str, scale: f64| {
        actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == action)
            .unwrap_or_else(|| panic!("no action {action}: {actions}"))["bindings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["input"] == input && b["scale"].as_f64() == Some(scale))
    };
    let none = |actions: &Value, action: &str| {
        let bindings = &actions
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == action)
            .unwrap_or_else(|| panic!("no action {action}: {actions}"))["bindings"];
        assert!(
            bindings.as_array().is_none_or(Vec::is_empty),
            "{action} is bound: {bindings}"
        );
    };
    // The look, bound as the engine binds it: the camera, not the pack, says it is not used.
    let bound_look = [
        ("look_x", "MouseX", 1.0),
        ("look_y", "MouseY", 1.0),
        ("free_look", "AltLeft", 1.0),
    ];
    for (game, bound, unbound) in [
        (
            "skyllop",
            vec![
                ("move_forward", "KeyD", 1.0),
                ("move_forward", "ArrowRight", 1.0),
                ("move_forward", "KeyA", -1.0),
                ("move_forward", "ArrowLeft", -1.0),
                ("jump", "Space", 1.0),
            ],
            vec!["fire", "map", "weapon_slot_1"],
        ),
        // Lamplighter Drift declares its own action, `pitch` (an axis): the arrow keys and W/S
        // pull up and dive, and nothing of a walker's is bound.
        (
            "lamplighter-drift",
            vec![
                ("pitch", "ArrowUp", 1.0),
                ("pitch", "KeyW", 1.0),
                ("pitch", "ArrowDown", -1.0),
                ("pitch", "KeyS", -1.0),
            ],
            vec!["move_forward", "jump", "fire", "map"],
        ),
        // Ridgeback Run drives: the engine's driving actions as the pack binds them (the
        // walking keys and the arrow keys), its own `reset`, and nothing of a walker's: the
        // gearbox shifts by itself, so the arrows do not shift.
        (
            "ridgeback-run",
            vec![
                ("throttle", "KeyW", 1.0),
                ("throttle", "ArrowUp", 1.0),
                ("throttle", "KeyS", -1.0),
                ("throttle", "ArrowDown", -1.0),
                ("steer", "KeyA", 1.0),
                ("steer", "ArrowLeft", 1.0),
                ("steer", "KeyD", -1.0),
                ("steer", "ArrowRight", -1.0),
                ("brake", "Space", 1.0),
                ("handbrake", "KeyH", 1.0),
                ("reset", "KeyR", 1.0),
                ("pause", "KeyP", 1.0),
                ("mute", "KeyM", 1.0),
                ("release", "Escape", 1.0),
            ],
            vec![
                "move_forward",
                "move_right",
                "run",
                "jump",
                "interact",
                "fire",
                "map",
                "map_tool",
                "map_erase",
                "restart",
                "quick_save",
                "quick_load",
                "gear_up",
                "gear_down",
                "clutch",
            ],
        ),
        (
            "stackfall",
            vec![
                ("shift_left", "ArrowLeft", 1.0),
                ("shift_right", "ArrowRight", 1.0),
                ("rotate", "ArrowUp", 1.0),
                ("soft_drop", "ArrowDown", 1.0),
                ("hard_drop", "Space", 1.0),
            ],
            vec!["jump", "fire", "map"],
        ),
        (
            "mirror-garden",
            vec![
                ("select_next", "ArrowRight", 1.0),
                ("select_prev", "ArrowLeft", 1.0),
                ("turn_cw", "ArrowUp", 1.0),
                ("turn_ccw", "ArrowDown", 1.0),
            ],
            vec!["jump", "fire", "map"],
        ),
        (
            "courier",
            vec![
                ("move_forward", "KeyW", 1.0),
                ("move_forward", "KeyS", -1.0),
                ("move_right", "KeyD", 1.0),
                ("move_right", "KeyA", -1.0),
                ("run", "ShiftLeft", 1.0),
                ("crouch", "KeyC", 1.0),
                ("interact", "KeyE", 1.0),
            ],
            vec!["map", "map_tool", "map_erase", "fire", "jump"],
        ),
    ] {
        let opened = server.ok(
            "project.open",
            json!({"path": format!("{root}/{game}/project")}),
        );
        let warnings = opened["warnings"].to_string();
        assert!(
            !warnings.contains("controls.json"),
            "{game}: its controls file is not used: {warnings}"
        );
        let actions = server.ok("input.actions", json!({}))["actions"].clone();
        for (action, input, scale) in bound {
            assert!(
                binding(&actions, action, input, scale),
                "{game}: {action} is not bound to {input} ({scale}): {actions}"
            );
        }
        for (action, input, scale) in bound_look {
            assert!(
                binding(&actions, action, input, scale),
                "{game}: {action} is not bound to {input} ({scale}): the pack unbinds the look \
                 to keep its view still, which its camera says since 2026-12-06: {actions}"
            );
        }
        for action in unbound {
            none(&actions, action);
        }
        // The pause menu's controls list is what the game uses: the look its camera does not
        // take is not in it, bound or not.
        let pause = server.ok("ui.open", json!({"menu": "pause"}));
        let mut lists = 0;
        for column in pause["columns"].as_array().into_iter().flatten() {
            for element in column.as_array().into_iter().flatten() {
                if element["kind"] != "bindings" {
                    continue;
                }
                lists += 1;
                let rows = element["rows"].to_string();
                for action in ["look_x", "look_y", "free_look"] {
                    assert!(
                        !element["rows"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|row| row["id"] == action),
                        "{game}: its controls list shows {action}, which its camera does not use: {rows}"
                    );
                }
            }
        }
        assert!(
            lists > 0,
            "{game}: its pause menu has no controls list: {pause}"
        );
        server.ok("ui.close", json!({}));
    }
    assert!(server.finish());
}

/// The Hollow Bell as a project: its pack's sounds, HUD and controls aside, it is the
/// committed world, its sound settings included (a project's `world.json` keeps them since
/// 2026-12-05) and it plays the same.
#[test]
fn the_hollow_bell_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("hollow-bell-project");
    let dir = examples().join("hollow-bell");
    let project = exported(&dir.join("project"), &temp);
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    assert!(
        project.sound.is_some(),
        "the project keeps the sound settings"
    );
    assert_eq!(without_layers(project.clone()), without_layers(committed));
    let played = json_of(&[
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "50",
    ]);
    let lone = json_of(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "50",
    ]);
    assert_eq!(played["hash"], lone["hash"], "{played}");
    assert_eq!(
        played["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["status"].as_str().unwrap())
            .collect::<Vec<_>>(),
        lone["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["status"].as_str().unwrap())
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_night_mod_changes_exactly_what_it_says() {
    let temp = Temp::new("night-mod");
    let base = exported(&examples().join("skirmish/project"), &temp);
    let night = exported(&examples().join("skirmish-night-mod"), &temp);
    let mut expected = base.clone();
    expected.environment.time_of_day_h = 23.0;
    expected.environment.mist = 0.5;
    expected.environment.cloud_cover = 0.6;
    // The mod's prefab as the engine reads its file: a prefab file says the format version,
    // which is the file's, not the prefab's, so the text of the file is not a `Prefab` alone.
    let packs = BTreeMap::from([
        (
            "skirmish".to_string(),
            pack_of(&examples().join("skirmish/project")),
        ),
        (
            "skirmish-night".to_string(),
            pack_of(&examples().join("skirmish-night-mod")),
        ),
    ]);
    let (_, mod_world) =
        gamecraft_project::Project::load("skirmish-night", &packs, Some("village")).unwrap();
    let lit = mod_world.prefab("enemy-soldier").unwrap().clone();
    assert!(lit.component("light").is_some());
    expected.put_prefab(lit).unwrap();
    expected
        .spawn_prefab(
            "enemy-soldier",
            Spawn {
                name: Some("Night Watch".into()),
                position: [4.0, 5.0, -62.0],
                rotation_y_deg: 180.0,
                layer: Some("night-watch".into()),
                ..Spawn::default()
            },
        )
        .unwrap();
    assert_eq!(night, expected);
    let lanterns = night
        .entities()
        .filter(|e| e.has_tag("enemy") && e.light().is_some())
        .count();
    assert_eq!(
        lanterns, 5,
        "four enemies and the night watch carry lanterns"
    );
    let sun = night.environment.sun();
    assert!(sun.elevation_deg < 0.0, "night: the sun is down ({sun:?})");
}

#[test]
fn an_edit_of_a_game_entity_is_saved_into_the_mod_never_the_game() {
    let temp = copied("night-save");
    let game_before = files(&temp.path("skirmish/project"));
    let mod_before = files(&temp.path("skirmish-night-mod"));
    let root = text(&temp.0);
    let mut server = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &temp.0,
    );
    // Opened and saved unchanged, neither project writes a file.
    let opened = server.ok("project.open", json!({"path": "skirmish/project"}));
    assert_eq!(opened["entities"], json!(58));
    assert_eq!(
        server.ok("project.save", json!({}))["unchanged"],
        json!(true)
    );
    let opened = server.ok("project.open", json!({"path": "skirmish-night-mod"}));
    assert_eq!(opened["packs"], json!(["skirmish", "skirmish-night"]));
    assert_eq!(opened["entities"], json!(59));
    assert_eq!(
        server.ok("project.save", json!({}))["unchanged"],
        json!(true)
    );
    assert_eq!(files(&temp.path("skirmish/project")), game_before);
    assert_eq!(files(&temp.path("skirmish-night-mod")), mod_before);
    // The guard moves: the override goes into the mod.
    server.ok(
        "entity.set",
        json!({"id": "Village Guard", "position": [-6.0, 3.6, -57.0]}),
    );
    let saved = server.ok("project.save", json!({}));
    assert_eq!(
        saved["written"],
        json!(["worlds/village/layers/enemies.json"])
    );
    assert_eq!(
        files(&temp.path("skirmish/project")),
        game_before,
        "the game is untouched"
    );
    let layer =
        std::fs::read_to_string(temp.path("skirmish-night-mod/worlds/village/layers/enemies.json"))
            .unwrap();
    let lines: Vec<&str> = layer.lines().filter(|l| l.contains("\"id\"")).collect();
    assert_eq!(lines.len(), 1, "{layer}");
    assert!(lines[0].contains("\"id\":\"village-guard\"") && lines[0].contains("-57.0"));
    // Opened again, the mod has the moved guard and the game has it where it was.
    let reopened = server.ok("project.open", json!({"path": "skirmish-night-mod"}));
    assert_eq!(reopened["entities"], json!(59));
    let guard = server.ok("entity.get", json!({"id": "Village Guard"}));
    assert_eq!(guard["position"], json!([-6.0, 3.6, -57.0]));
    server.ok("project.open", json!({"path": "skirmish/project"}));
    let guard = server.ok("entity.get", json!({"id": "Village Guard"}));
    assert_eq!(guard["position"][0], json!(-8.0));
    assert!(server.finish());
}

#[test]
fn the_playthrough_still_wins_on_the_base_game_project() {
    let project = examples().join("skirmish/project");
    let script = text(&examples().join("skirmish/playthrough.json"));
    let state = json_of(&[
        "play",
        &text(&project),
        "--script",
        &script,
        "--seconds",
        "60",
    ]);
    for id in ["clear", "alive"] {
        let status = state["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == id)
            .unwrap()["status"]
            .clone();
        assert_eq!(status, json!("done"), "{id}: {state}");
    }
    let player = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Player")
        .unwrap()
        .clone();
    assert_eq!(player["health"]["down"], json!(false));
}

#[test]
fn a_query_finds_the_four_enemies_near_the_village() {
    let temp = copied("query");
    let project = temp.path("skirmish/project");
    let sql = "SELECT e.name FROM entities e JOIN entity_tags t ON t.entity_id = e.id \
               WHERE t.tag = 'enemy' \
               AND (e.x - (SELECT avg(x) FROM entities WHERE prefab = 'house')) \
                 * (e.x - (SELECT avg(x) FROM entities WHERE prefab = 'house')) \
               + (e.z - (SELECT avg(z) FROM entities WHERE prefab = 'house')) \
                 * (e.z - (SELECT avg(z) FROM entities WHERE prefab = 'house')) <= 100 * 100 \
               ORDER BY e.name";
    let answer = json_of(&["project", "query", &text(&project), sql]);
    assert_eq!(answer["columns"], json!(["name"]));
    assert_eq!(
        answer["rows"],
        json!([
            ["Hill Sentry"],
            ["Patrol Alpha"],
            ["Patrol Bravo"],
            ["Village Guard"]
        ]),
        "{answer}"
    );
    assert!(project.join(".gamecraft-index/index.db").exists());
    let by_layer = json_of(&[
        "project",
        "query",
        &text(&project),
        "SELECT layer, count(*) FROM entities GROUP BY layer ORDER BY layer",
    ]);
    assert_eq!(
        by_layer["rows"],
        json!([["enemies", 4], ["terrain-features", 47], ["village", 7]])
    );
    // The mod's index knows the packs.
    let packs = json_of(&[
        "project",
        "query",
        &text(&temp.path("skirmish-night-mod")),
        "SELECT pack, count(*) FROM entities GROUP BY pack ORDER BY pack",
    ]);
    assert_eq!(
        packs["rows"],
        json!([["skirmish", 58], ["skirmish-night", 1]])
    );
    let refused = run(&["project", "query", &text(&project), "DELETE FROM entities"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(refused.err.contains("only one SELECT"), "{}", refused.err);
}

#[test]
fn run_info_and_project_new_take_projects() {
    let temp = Temp::new("project-cli");
    let project = examples().join("skirmish/project");
    let info = json_of(&["info", &text(&project)]);
    assert_eq!(info["entity_count"], json!(58));
    let ran = run(&[
        "run",
        &text(&project),
        "--cmd",
        "entity.get",
        "--params",
        r#"{"id": "Barn"}"#,
    ]);
    assert_eq!(ran.code, 0, "{}", ran.err);
    // `village` is the Skirmish's default layer (`project.info` names it), and the default
    // layer is no layer in the document: the file an entity is saved to is `project.info`'s.
    assert!(ran.out.contains("\"layer\":null"), "{}", ran.out);
    let made = json_of(&[
        "project",
        "new",
        &text(&temp.path("copy")),
        "--id",
        "copy",
        "--name",
        "Copy",
        "--world",
        "village",
        "--from",
        &text(&examples().join("skirmish/world.gamecraft")),
    ]);
    assert_eq!(made["id"], json!("copy"));
    let info = json_of(&["project", "info", &text(&temp.path("copy"))]);
    assert_eq!(info["entities"], json!(58));
    assert_eq!(info["changes"]["files"], json!([]));
    let bad = run(&["project", "frobnicate"]);
    assert_eq!(bad.code, 2);
}

#[test]
fn the_committed_layer_and_prefab_files_are_in_the_form_a_save_writes() {
    let dir = examples().join("skirmish/project");
    let source = gamecraft_project::PackSource {
        location: text(&dir),
        files: files(&dir)
            .into_iter()
            .map(|(p, t)| {
                let rel = p
                    .strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                (rel, t)
            })
            .collect(),
        assets: BTreeMap::new(),
        binary: BTreeMap::new(),
    };
    let packs = BTreeMap::from([("skirmish".to_string(), source.clone())]);
    let (project, mut world) = gamecraft_project::Project::load("skirmish", &packs, None).unwrap();
    // A new project's default layer is `main` and the Skirmish's is `village`: an entity of
    // that layer has no layer once loaded. Give the layer its name back, so the new project
    // gets the Skirmish's three layer files and each can be compared with what is committed.
    for (id, source) in &project.provenance().entities {
        if source.layer == project.default_layer() {
            world.entity_mut(*id).unwrap().layer = Some(source.layer.clone());
        }
    }
    let (_, saving) =
        gamecraft_project::Project::create("skirmish", "Skirmish", "village", &world).unwrap();
    let mut compared = 0;
    for (path, written) in &saving.plan.writes {
        if path.starts_with("prefabs/") || path.contains("/layers/") {
            assert_eq!(
                source.files.get(path),
                Some(written),
                "{path} is not in the form a save writes, so an edit would rewrite more than \
                 its line"
            );
            compared += 1;
        }
    }
    assert_eq!(compared, 5, "three layers and two prefabs");
}

/// One `project query` through the binary: the project is opened first, so the rows were
/// made or found current before the query ran.
fn asked(project: &Path, sql: &str) -> Value {
    let answer = json_of(&["project", "query", &text(project), sql]);
    assert_eq!(
        answer["index"]["rebuilt"],
        json!(false),
        "the open before the query made or found the rows: {answer}"
    );
    assert_eq!(answer["truncated"], json!(false), "{sql}: {answer}");
    answer
}

/// The suite: every table of the index whole (counts, grouped) and, in pages of 1000 rows by
/// entity id (the most one query answers), every row; one answer per query.
fn suite(project: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    for sql in [
        "SELECT count(*) AS n, max(id) AS top, min(id) AS low FROM entities",
        "SELECT count(*) AS n FROM entity_tags",
        "SELECT count(*) AS n, sum(length(data)) AS bytes FROM entity_components",
        "SELECT * FROM prefabs ORDER BY id",
        "SELECT layer, pack, prefab, count(*) AS n FROM entities GROUP BY layer, pack, prefab ORDER BY layer, pack, prefab",
        "SELECT tag, count(*) AS n FROM entity_tags GROUP BY tag ORDER BY tag",
        "SELECT type, count(*) AS n FROM entity_components GROUP BY type ORDER BY type",
    ] {
        out.push(asked(project, sql));
    }
    let top = out[0]["rows"][0][1].as_u64().unwrap();
    let low = out[0]["rows"][0][2].as_u64().unwrap();
    let mut from = low.saturating_sub(1);
    while from < top {
        let to = from + 1000;
        for sql in [
            format!(
                "SELECT id, key, name, layer, pack, prefab, parent, x, y, z, rotation_y_deg, \
                 pitch_deg, roll_deg, scale, tags, components FROM entities WHERE id > {from} \
                 AND id <= {to} ORDER BY id"
            ),
            format!(
                "SELECT t.entity_id, t.tag FROM entity_tags t JOIN entities e ON e.id = \
                 t.entity_id WHERE e.id > {from} AND e.id <= {to} ORDER BY t.entity_id, t.tag"
            ),
            format!(
                "SELECT c.entity_id, c.type, c.data FROM entity_components c JOIN entities e ON \
                 e.id = c.entity_id WHERE e.id > {from} AND e.id <= {to} ORDER BY c.entity_id, \
                 c.type"
            ),
        ] {
            out.push(asked(project, &sql));
        }
        from = to;
    }
    out
}

/// The file under `dir` whose text holds `needle`; it must be exactly one.
fn file_holding(dir: &Path, needle: &str) -> PathBuf {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with(".gamecraft-index") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if std::fs::read_to_string(&path).is_ok_and(|text| text.contains(needle)) {
                found.push(path);
            }
        }
    }
    assert_eq!(found.len(), 1, "one file holds {needle:?}: {found:?}");
    found[0].clone()
}

/// What `project open` answers about the index.
fn opened(project: &Path) -> Value {
    let answer = json_of(&["project", "open", &text(project)]);
    assert!(answer["index"]["ms"].is_number(), "{answer}");
    answer["index"].clone()
}

/// `rebuilt`, `reused`, `written`, `removed` and (when it rebuilt) `anew` of an index report.
fn facts(index: &Value) -> (bool, bool, u64, u64, Option<bool>) {
    let flag = |name: &str| {
        assert!(index[name].is_boolean(), "`{name}` of {index}");
        index[name] == json!(true)
    };
    // The counts are there when it rebuilt; a reused index wrote nothing.
    let number = |name: &str| index.get(name).and_then(Value::as_u64).unwrap_or(0);
    (
        flag("rebuilt"),
        flag("reused"),
        number("written"),
        number("removed"),
        index.get("anew").map(|a| *a == json!(true)),
    )
}

fn index_file(project: &Path) -> PathBuf {
    project.join(".gamecraft-index").join("index.db")
}

/// The cold, the warm and the changed open of one project, with the suite as the oracle:
/// `change` alters one entity in the files.
fn kept_while_the_files_are_the_same(project: &Path, change: impl FnOnce()) {
    let _ = std::fs::remove_dir_all(project.join(".gamecraft-index"));
    let cold = opened(project);
    let entities = cold["entities"]
        .as_u64()
        .unwrap_or_else(|| panic!("{cold}"));
    assert_eq!(
        facts(&cold),
        (true, false, entities, 0, Some(true)),
        "{cold}"
    );
    let warm = opened(project);
    assert_eq!(facts(&warm), (false, true, 0, 0, None), "{warm}");
    let before = suite(project);
    change();
    let changed = opened(project);
    assert_eq!(
        facts(&changed),
        (true, false, 1, 0, Some(false)),
        "one entity differs, so its rows are written alone: {changed}"
    );
    let after = suite(project);
    assert_ne!(before, after, "the change is in the answers");
    // The oracle: an index made anew of the same files answers the same.
    let _ = std::fs::remove_dir_all(project.join(".gamecraft-index"));
    let anew = opened(project);
    assert_eq!(
        facts(&anew),
        (true, false, entities, 0, Some(true)),
        "{anew}"
    );
    assert_eq!(suite(project), after, "kept up to date reads as made anew");
    // A file that is no database at all is removed and made anew, and says so.
    std::fs::write(index_file(project), b"not a database\n").unwrap();
    let repaired = opened(project);
    assert_eq!(
        facts(&repaired),
        (true, false, entities, 0, Some(true)),
        "{repaired}"
    );
    assert!(
        repaired["warning"]
            .as_str()
            .is_some_and(|w| w.contains("could not be read") && w.contains("made anew")),
        "{repaired}"
    );
    assert_eq!(suite(project), after);
    // Current again at the next open, with no warning.
    let again = opened(project);
    assert_eq!(facts(&again), (false, true, 0, 0, None), "{again}");
    assert!(again.get("warning").is_none(), "{again}");
}

#[test]
fn the_index_of_the_skirmish_is_kept_while_the_files_are_the_same() {
    let temp = copied("index-skirmish");
    let project = temp.path("skirmish/project");
    kept_while_the_files_are_the_same(&project, || {
        let layer = file_holding(&project, "\"id\":\"barn\"");
        let text = std::fs::read_to_string(&layer).unwrap();
        std::fs::write(
            &layer,
            text.replace("\"name\":\"Barn\"", "\"name\":\"Barn II\""),
        )
        .unwrap();
    });
    // The night mod's index knows the game's files too: a change there is a change here,
    // while the mod's own files are the same.
    let mod_dir = temp.path("skirmish-night-mod");
    let first = opened(&mod_dir);
    assert!(facts(&first).0, "{first}");
    assert_eq!(facts(&first).4, Some(true), "{first}");
    let reused = opened(&mod_dir);
    assert_eq!(facts(&reused), (false, true, 0, 0, None), "{reused}");
    let layer = file_holding(&project, "\"id\":\"barn\"");
    let text = std::fs::read_to_string(&layer).unwrap();
    std::fs::write(
        &layer,
        text.replace("\"name\":\"Barn II\"", "\"name\":\"Barn\""),
    )
    .unwrap();
    let changed = opened(&mod_dir);
    assert_eq!(
        facts(&changed),
        (true, false, 1, 0, Some(false)),
        "{changed}"
    );
}

#[test]
fn the_index_of_a_town_in_cells_is_kept_while_the_files_are_the_same() {
    let temp = Temp::new("index-town");
    let file = temp.write("town.gamecraft", &town(600).to_json().unwrap());
    let project = temp.path("town");
    let made = json_of(&[
        "project",
        "new",
        &text(&project),
        "--id",
        "town",
        "--name",
        "Town",
        "--from",
        &text(&file),
        "--cell-size-m",
        "256",
    ]);
    assert_eq!(made["index"]["anew"], json!(true), "{made}");
    kept_while_the_files_are_the_same(&project, || {
        let layer = file_holding(&project, "\"House 2\"");
        let text = std::fs::read_to_string(&layer).unwrap();
        std::fs::write(&layer, text.replace("House 2\"", "House Two\"")).unwrap();
    });
}

/// A town of `houses` houses (a prefab with four walls, its instances on two layers, tilted
/// and scaled) and crates with tags, in cells: a row of every kind the index holds.
fn town(houses: usize) -> World {
    use gamecraft_world::{
        Component, EntityDraft, Prefab, PrefabChild, Shape, ShapeKind, Spawn, Tags,
    };
    let mut world = World::new("Town", 7);
    world
        .put_prefab(Prefab {
            id: "house".into(),
            name: "House".into(),
            components: Vec::new(),
            children: (0..4)
                .map(|i| PrefabChild {
                    name: format!("Wall {i}"),
                    offset: [5.0 * (i % 2) as f64, 0.0, 5.0 * (i / 2) as f64],
                    rotation_y_deg: 90.0 * i as f64,
                    prefab: None,
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [10.0, 3.0, 0.2],
                        color: [0.5, 0.4, 0.3],
                        solid: true,
                        ..Shape::default()
                    })],
                })
                .collect(),
        })
        .unwrap();
    for i in 0..houses {
        world
            .spawn_prefab(
                "house",
                Spawn {
                    name: Some(format!("House {i}")),
                    position: [(i % 25) as f64 * 300.0, 0.0, (i / 25) as f64 * 300.0],
                    rotation_y_deg: 45.0 * (i % 4) as f64,
                    pitch_deg: if i % 7 == 0 { 5.0 } else { 0.0 },
                    scale: gamecraft_world::Scale::uniform(1.0 + 0.1 * (i % 3) as f64),
                    layer: Some(if i % 2 == 0 { "village" } else { "suburb" }.into()),
                    ..Spawn::default()
                },
            )
            .unwrap();
    }
    for i in 0..40 {
        world
            .add_entity(EntityDraft {
                name: format!("Crate {i}"),
                position: [
                    (i % 8) as f64 * 700.0 + 13.0,
                    0.5,
                    (i / 8) as f64 * 700.0 + 17.0,
                ],
                components: vec![
                    Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [1.0, 1.0, 1.0],
                        color: [0.3, 0.6, 0.2],
                        solid: true,
                        ..Shape::default()
                    }),
                    Component::Tags(Tags {
                        tags: vec![format!("crate-{}", i % 4), "\"odd\"".into()],
                    }),
                ],
                layer: Some("props".into()),
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// Skyllop as a project: its pack's HUD, menus and keys aside, it is the committed world, its
/// camera included, and it plays the same.
#[test]
fn the_skyllop_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("skyllop-project");
    let dir = examples().join("skyllop");
    let project = exported(&dir.join("project"), &temp);
    let camera = project
        .view
        .camera
        .clone()
        .expect("the project keeps its camera");
    assert_eq!(
        camera.mode,
        gamecraft_world::CameraMode::Follow,
        "the project keeps the side-on follow camera"
    );
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    assert_eq!(without_layers(project.clone()), without_layers(committed));
    let played = json_of(&[
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "35",
    ]);
    let lone = json_of(&[
        "play",
        &text(&dir.join("world.gamecraft")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "35",
    ]);
    assert_eq!(played["hash"], lone["hash"], "{played}");
    assert_eq!(played["objectives"][0]["status"], json!("done"), "{played}");
}

/// The state hash of the Ridgeback Run project after the playthrough and 97 s in all. It is
/// not the lone world's (`RIDGEBACK_WON_HASH` in `prototypes.rs`): a project's world.json names
/// the camera's target (`Car`) where the world file gives its id, and the camera is document
/// text, hashed as every camera field is.
/// Re-pinned 2026-12-23, first moved where a brake brings a vehicle to a stand or holds one
/// there: a braked tyre holds its place (`docs/design/vehicle-dynamics.md`). What it does at
/// speed is as before, to the bit.
/// Re-pinned 2026-12-25: its trees are of sixteen seeds a species (`entity.scatter`'s
/// `variants`), and a plant's seed is hashed; the run is the same to the bit but for the seeds.
const RIDGEBACK_PROJECT_HASH: &str = "a105b2a6f580f971";

/// Ridgeback Run as a project: the camera behind the car came along, the ground with its
/// edits and its layers too, it is the committed world and it plays the same race.
#[test]
fn the_ridgeback_run_project_is_the_committed_world_and_plays_the_same() {
    let temp = Temp::new("ridgeback-project");
    let dir = examples().join("ridgeback-run");
    let project = exported(&dir.join("project"), &temp);
    assert!(
        project.sheets.is_empty(),
        "a world of shapes and models: no sheets"
    );
    let camera = project
        .view
        .camera
        .clone()
        .expect("the project keeps its camera");
    assert_eq!(
        camera.mode,
        gamecraft_world::CameraMode::Follow,
        "the project keeps the camera that follows the car: {camera:?}"
    );
    assert_eq!(camera.turn_with_entity, Some(true), "{camera:?}");
    assert_eq!(camera.offset, Some([0.0, 2.0, 8.0]), "{camera:?}");
    let committed =
        World::from_json(&std::fs::read_to_string(dir.join("world.gamecraft")).unwrap()).unwrap();
    // The ground came along with what was done to it, read through the CLI: the hollow is
    // mud, the track dirt and the meadow grass, at the same heights as the committed world.
    let ground = |file: &str| {
        let mut server = Server::start(
            "serve",
            &[
                "--file",
                file,
                "--automation-read-root",
                &text(dir.parent().unwrap()),
            ],
            &temp.0,
        );
        let found = server.ok(
            "query.ground",
            json!({"points": [[-30.0, -20.0], [-52.0, 20.0], [204.0, -138.0], [-160.0, 60.0]]}),
        );
        assert!(server.finish());
        found["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                (
                    g["material"].as_str().unwrap().to_string(),
                    g["height_m"].as_f64().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    let project_ground = ground(&text(&dir.join("project")));
    assert_eq!(project_ground, ground(&text(&dir.join("world.gamecraft"))));
    assert_eq!(
        project_ground
            .iter()
            .map(|(m, _)| m.as_str())
            .collect::<Vec<_>>(),
        ["mud", "gravel", "gravel", "grass"],
        "{project_ground:?}"
    );
    // The project names the camera's target (`Car`), the committed file gives its id: the
    // same entity, so the target is compared apart from the rest.
    let (project_focus, committed_focus) = (
        project
            .view
            .camera
            .as_ref()
            .and_then(|c| c.resolve_target(&project))
            .map(|e| e.id),
        committed
            .view
            .camera
            .as_ref()
            .and_then(|c| c.resolve_target(&committed))
            .map(|e| e.id),
    );
    assert_eq!(
        project_focus, committed_focus,
        "the camera follows the same entity"
    );
    let as_json = |w: &World| {
        let mut v: Value =
            serde_json::from_str(&without_layers(w.clone()).to_json().unwrap()).unwrap();
        v["view"]["camera"]["target"] = json!("apart");
        v
    };
    assert_eq!(
        as_json(&project),
        as_json(&committed),
        "the project is the committed world"
    );
    let args = [
        "play",
        &text(&dir.join("project")),
        "--script",
        &text(&dir.join("playthrough.json")),
        "--seconds",
        "97",
    ];
    let first = json_of(&args);
    let second = json_of(&args);
    assert_eq!(first["objectives"][0]["status"], json!("done"), "{first}");
    assert_eq!(first["trigger_errors"], json!([]), "{first}");
    assert_eq!(
        first["hash"], second["hash"],
        "the project plays the same twice"
    );
    assert_eq!(first["hash"], RIDGEBACK_PROJECT_HASH, "golden hash changed");
}
