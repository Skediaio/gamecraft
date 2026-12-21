//! The sounds of a project's packs through the layered catalog
//! (`docs/design/projects.md`, *Layering*; `docs/design/sound.md`, *The samples a pack
//! gives*): a pack's own files, then those of its dependencies in load order, a later pack's
//! entry overriding an earlier one's by id; a dependency's ambience plays when the root pack
//! does not override it; a file no pack has refuses the open, naming the file and the packs
//! searched; an export with its assets carries the sounds of every pack, and the exported
//! file finds them again.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, err, host_in, ok};
use gamecraft_automation::Host;
use gamecraft_project::Manifest;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

/// A licence record for a sound file of these packs.
const RECORD: &str =
    r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/amb"}"#;

/// The project `map`: a small world saved as a pack, as the window's `project.new` makes one.
fn map_pack(dir: &TempDir) -> Host {
    let mut h = host_in(dir);
    ok(&mut h, "file.new", json!({"name": "Map", "seed": 3}));
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Hut", "position": [0, 0, 0], "layer": "village"}),
    );
    ok(
        &mut h,
        "project.new",
        json!({"path": "map", "id": "map", "name": "Map", "world": "village"}),
    );
    h
}

/// Writes the file `file` of the sounds of the pack `pack`, with its licence record.
fn sound(dir: &Path, pack: &str, file: &str, bytes: &[u8]) {
    let folder = dir.join(pack).join("assets/sounds");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(file), bytes).unwrap();
    fs::write(folder.join(format!("{file}.license.json")), RECORD).unwrap();
}

/// Puts `sounds` in the manifest of the pack `pack`.
fn sounds_of(dir: &Path, pack: &str, sounds: Value) {
    let path = dir.join(pack).join("pack.json");
    let mut manifest: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    manifest["sounds"] = sounds;
    fs::write(&path, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
}

/// A map pack with two ambience layers and a step, their files read from its own `assets/`.
fn map_with_sounds(dir: &TempDir) -> Host {
    let h = map_pack(dir);
    sounds_of(
        dir.path(),
        "map",
        json!({"ambience": [
            {"name": "wind", "files": ["assets/sounds/amb_wind.wav"], "fade_s": 2},
            {"name": "birds", "files": ["assets/sounds/amb_birds.wav"], "fade_s": 4}
        ], "step": "assets/sounds/step_gravel.wav"}),
    );
    sound(dir.path(), "map", "amb_wind.wav", b"RIFF-wind-of-the-map");
    sound(dir.path(), "map", "amb_birds.wav", b"RIFF-birds-of-the-map");
    sound(dir.path(), "map", "step_gravel.wav", b"RIFF-gravel");
    h
}

/// The scenario pack `scene`, which depends on the map: one world, and the `sounds` given.
fn scene(dir: &Path, sounds: Value) {
    fs::create_dir_all(dir.join("scene/worlds/village")).unwrap();
    let mut manifest: Value = serde_json::from_str(
        r#"{"gamecraft_pack": 1, "id": "scene", "name": "Scene",
            "depends": [{"id": "map", "path": "../map"}]}"#,
    )
    .unwrap();
    manifest["sounds"] = sounds;
    fs::write(
        dir.join("scene/pack.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("scene/worlds/village/world.json"),
        r#"{"gamecraft_world": 1}"#,
    )
    .unwrap();
}

/// The scenario's sounds: its own wind (quieter, its own file) in the place of the map's, a
/// river of its own; the map's birds stay. Outdoors the wind is dulled to 8 kHz.
fn scene_sounds() -> Value {
    json!({"ambience": [
        {"name": "wind", "files": ["assets/sounds/amb_wind_city.wav"], "volume_db": -3,
         "fade_s": 2, "environment": ["open", "street"],
         "by_environment": {"open": {"lowpass_hz": 8000}}},
        {"name": "river", "files": ["assets/sounds/amb_river.wav"], "fade_s": 1}
    ]})
}

/// The scenario pack with its sounds and their files.
fn scene_with_sounds(dir: &Path) {
    scene(dir, scene_sounds());
    sound(dir, "scene", "amb_wind_city.wav", b"RIFF-wind-of-the-scene");
    sound(dir, "scene", "amb_river.wav", b"RIFF-river");
}

/// The names of the layers of an `audio.ambience.state` answer.
fn names(state: &Value) -> Vec<&str> {
    state["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect()
}

/// The layer `name` of an `audio.ambience.state` answer.
fn layer<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == name)
        .unwrap_or_else(|| panic!("no layer {name} in {state}"))
}

const OUTSIDE: [f64; 3] = [30.0, 1.5, 0.0];

#[test]
fn a_dependency_s_ambience_plays_and_the_root_pack_s_layer_of_the_same_name_wins() {
    let dir = TempDir::new("pack-sounds");
    let mut h = map_with_sounds(&dir);
    scene_with_sounds(dir.path());
    let opened = ok(&mut h, "project.open", json!({"path": "scene"}));
    assert_eq!(opened["packs"], json!(["map", "scene"]), "{opened}");
    // What the project's sounds hold: each ambience layer with the pack that declared it.
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(
        info["sounds"],
        json!({
            "events": [],
            "ambience": [
                {"name": "wind", "pack": "scene"},
                {"name": "birds", "pack": "map"},
                {"name": "river", "pack": "scene"}
            ],
            "blast": 0,
            "crack": 0,
            "step": "assets/sounds/step_gravel.wav",
            "impact": null,
            "files": 5,
            "packs": ["map", "scene"]
        }),
        "{info}"
    );
    // Five files: the three of the map (the wind it no longer plays included) and the two of
    // the scenario.
    // The session reports the ambience of every pack: the dependency's birds without a copy
    // in the scenario, the scenario's wind in the place of the map's (quieter), the river.
    let outside = json!({"at": OUTSIDE});
    let state = ok(&mut h, "audio.ambience.state", outside.clone());
    assert_eq!(names(&state), ["wind", "birds", "river"], "{state}");
    assert!(state.get("why").is_none(), "{state}");
    assert_eq!(layer(&state, "wind")["volume_db"], -3.0);
    assert_eq!(layer(&state, "birds")["volume_db"], 0.0);
    // How a layer sounds where the listener stands: outdoors the wind is dulled, over its
    // crossfade; a layer without a place has no low-pass.
    assert_eq!(layer(&state, "wind")["lowpass_hz"], Value::Null, "{state}");
    ok(&mut h, "sim.start", json!({}));
    ok(&mut h, "sim.step", json!({"ticks": 120}));
    let state = ok(&mut h, "audio.ambience.state", outside.clone());
    assert_eq!(layer(&state, "wind")["lowpass_hz"], 8000.0, "{state}");
    assert_eq!(layer(&state, "river")["lowpass_hz"], Value::Null);
    // What the window makes its bank of: the sounds of every pack layered, and each file read
    // from the pack that has it last in load order.
    let files = h.sound_files().expect("the project's sounds");
    assert_eq!(
        files.sounds().step.as_deref(),
        Some("assets/sounds/step_gravel.wav")
    );
    assert_eq!(
        files
            .sounds()
            .ambience
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["wind", "birds", "river"]
    );
    assert_eq!(
        files.catalog().ambience_from("wind").map(|p| p.id.as_str()),
        Some("scene")
    );
    assert_eq!(
        files
            .catalog()
            .ambience_from("birds")
            .map(|p| p.id.as_str()),
        Some("map")
    );
    let source = |path: &str| {
        files
            .catalog()
            .source(path)
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .id
            .clone()
    };
    assert_eq!(source("sounds/amb_wind_city.wav"), "scene");
    assert_eq!(source("sounds/amb_river.wav"), "scene");
    assert_eq!(source("sounds/amb_birds.wav"), "map");
    assert_eq!(source("sounds/step_gravel.wav"), "map");
    assert_eq!(
        files.read("assets/sounds/amb_birds.wav").unwrap(),
        b"RIFF-birds-of-the-map"
    );
    assert_eq!(
        files.read("assets/sounds/amb_wind_city.wav").unwrap(),
        b"RIFF-wind-of-the-scene"
    );
    assert!(
        files
            .read("assets/sounds/nope.wav")
            .unwrap_err()
            .contains("`assets/sounds/nope.wav` is in none of the packs: map, scene")
    );
    // A world file inside the scenario pack, opened over a host that has no project: it
    // finds the pack above it, and with it the sounds of the whole chain.
    let path = "scene/worlds/village/night.gamecraft";
    ok(&mut h, "file.save", json!({"path": path}));
    let mut filed = host_in(&dir);
    let opened = ok(&mut filed, "file.open", json!({"path": path}));
    assert_eq!(opened["pack"]["found"], "above", "{opened}");
    assert_eq!(opened["pack"]["packs"], json!(["map", "scene"]));
    assert_eq!(
        names(&ok(&mut filed, "audio.ambience.state", outside.clone())),
        ["wind", "birds", "river"]
    );
    assert_eq!(
        filed
            .sound_files()
            .unwrap()
            .read("assets/sounds/amb_birds.wav")
            .unwrap(),
        b"RIFF-birds-of-the-map"
    );
}

#[test]
fn a_sound_file_no_pack_has_refuses_the_open_naming_the_file_and_the_packs_searched() {
    let dir = TempDir::new("pack-sounds-missing");
    let mut h = map_with_sounds(&dir);
    // The scenario names a file neither pack has: the packs searched, in load order.
    scene(dir.path(), scene_sounds());
    sound(
        dir.path(),
        "scene",
        "amb_wind_city.wav",
        b"RIFF-wind-of-the-scene",
    );
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(e.contains("scene/pack.json"), "{e}");
    assert!(
        e.contains(
            "`assets/sounds/amb_river.wav` (sounds.ambience[1].files[0]) is in none of the \
             packs: map, scene"
        ),
        "{e}"
    );
    // The open failed: the host keeps the project it had (the map's sounds, alone).
    let kept = h.sound_files().expect("the map is still open");
    assert_eq!(kept.catalog().packs()[0].id, "map");
    assert_eq!(kept.catalog().packs().len(), 1);
    // The file comes: the project opens.
    sound(dir.path(), "scene", "amb_river.wav", b"RIFF-river");
    ok(&mut h, "project.open", json!({"path": "scene"}));
    // A dependency's file that only the root pack has is not found: a pack resolves its
    // references in itself and in what it depends on.
    let gone = |pack: &str, file: &str| {
        let folder = dir.join(pack).join("assets/sounds");
        fs::remove_file(folder.join(file)).unwrap();
        fs::remove_file(folder.join(format!("{file}.license.json"))).unwrap();
    };
    gone("map", "amb_birds.wav");
    sound(
        dir.path(),
        "scene",
        "amb_birds.wav",
        b"RIFF-birds-of-the-scene",
    );
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(e.contains("map/pack.json"), "{e}");
    assert!(
        e.contains(
            "`assets/sounds/amb_birds.wav` (sounds.ambience[1].files[0]) is in none of the \
             packs: map"
        ),
        "{e}"
    );
    gone("scene", "amb_birds.wav");
    sound(dir.path(), "map", "amb_birds.wav", b"RIFF-birds-of-the-map");
    // A step no pack has: named by its field too.
    gone("map", "step_gravel.wav");
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(
        e.contains("`assets/sounds/step_gravel.wav` (sounds.step) is in none of the packs: map"),
        "{e}"
    );
    // A file without its licence record is refused by the gate as ever, naming the file.
    fs::write(
        dir.join("map/assets/sounds/step_gravel.wav"),
        b"RIFF-gravel",
    )
    .unwrap();
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(e.contains("step_gravel.wav"), "{e}");
}

#[test]
fn a_layer_s_place_is_checked_by_name_and_range_when_its_project_opens() {
    let dir = TempDir::new("pack-sounds-place");
    let mut h = map_with_sounds(&dir);
    let bad = |place: Value| {
        let mut sounds = scene_sounds();
        sounds["ambience"][0]["by_environment"] = json!({"open": place});
        sounds
    };
    scene(dir.path(), bad(json!({"volume_db": -81})));
    sound(
        dir.path(),
        "scene",
        "amb_wind_city.wav",
        b"RIFF-wind-of-the-scene",
    );
    sound(dir.path(), "scene", "amb_river.wav", b"RIFF-river");
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(
        e.contains("sounds.ambience[0].by_environment.open.volume_db is -81"),
        "{e}"
    );
    // A place that is no environment, and one naming neither figure.
    sounds_of(dir.path(), "scene", bad(json!({"lowpass_hz": 20001})));
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(
        e.contains("sounds.ambience[0].by_environment.open.lowpass_hz is 20001"),
        "{e}"
    );
    sounds_of(dir.path(), "scene", bad(json!({})));
    let e = err(&mut h, "project.open", json!({"path": "scene"}));
    assert!(
        e.contains(
            "sounds.ambience[0].by_environment.open names neither volume_db nor \
                    lowpass_hz"
        ),
        "{e}"
    );
    // Sound again: the open says what the places are.
    sounds_of(dir.path(), "scene", scene_sounds());
    ok(&mut h, "project.open", json!({"path": "scene"}));
    let state = ok(&mut h, "audio.ambience.state", json!({"at": OUTSIDE}));
    assert_eq!(layer(&state, "wind")["volume_db"], -3.0, "{state}");
}

#[test]
fn an_export_with_its_assets_carries_the_sounds_of_every_pack_and_the_file_plays_them_again() {
    let dir = TempDir::new("pack-sounds-export");
    let mut h = map_with_sounds(&dir);
    scene_with_sounds(dir.path());
    fs::create_dir_all(dir.join("out")).unwrap();
    fs::create_dir_all(dir.join("bare")).unwrap();
    // A file only a music track names (the catalog is read at the open).
    sound(dir.path(), "map", "menu_theme.wav", b"RIFF-theme");
    ok(&mut h, "project.open", json!({"path": "scene"}));
    ok(
        &mut h,
        "music.add",
        json!({"id": "menu", "files": ["assets/sounds/menu_theme.wav"], "loop": true}),
    );
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/climb.gamecraft", "with_assets": true}),
    );
    // The files of the world's music tracks are carried too, from the pack that has them;
    // they are the world's, not among the packs' sounds.
    assert_eq!(with["missing"], json!([]), "{with}");
    assert!(
        with["needs"]
            .as_array()
            .unwrap()
            .contains(&json!("assets/sounds/menu_theme.wav"))
            && with["needs"]
                .as_array()
                .unwrap()
                .contains(&json!("assets/sounds/menu_theme.wav.license.json")),
        "{with}"
    );
    assert_eq!(
        fs::read(dir.join("out/assets/sounds/menu_theme.wav")).unwrap(),
        b"RIFF-theme"
    );
    assert!(
        !with["sounds"]["files"]
            .as_array()
            .unwrap()
            .contains(&json!("assets/sounds/menu_theme.wav")),
        "{with}"
    );
    // A track whose file no pack has is in `missing`, with its track.
    ok(
        &mut h,
        "music.add",
        json!({"id": "lost", "files": ["assets/sounds/nowhere.wav"]}),
    );
    let again = ok(
        &mut h,
        "project.export",
        json!({"path": "out/again.gamecraft", "with_assets": true}),
    );
    assert_eq!(
        again["missing"],
        json!([{"asset": "assets/sounds/nowhere.wav", "music": "lost"}]),
        "{again}"
    );
    // The answer: the manifest written beside the file, and the files, with their records.
    assert_eq!(with["sounds"]["manifest"], "pack.json", "{with}");
    assert_eq!(with["sounds"]["packs"], json!(["map", "scene"]));
    let files = with["sounds"]["files"].as_array().unwrap().clone();
    assert_eq!(
        files,
        [
            "assets/sounds/amb_birds.wav",
            "assets/sounds/amb_birds.wav.license.json",
            "assets/sounds/amb_river.wav",
            "assets/sounds/amb_river.wav.license.json",
            "assets/sounds/amb_wind.wav",
            "assets/sounds/amb_wind.wav.license.json",
            "assets/sounds/amb_wind_city.wav",
            "assets/sounds/amb_wind_city.wav.license.json",
            "assets/sounds/step_gravel.wav",
            "assets/sounds/step_gravel.wav.license.json",
        ]
        .map(|f| json!(f)),
        "{with}"
    );
    let needs = with["needs"].as_array().unwrap();
    for file in &files {
        assert!(needs.contains(file), "{file}: {with}");
    }
    // The manifest is not an asset: said under `sounds`, not under the assets written.
    let written = with["assets"]["files"].as_array().unwrap();
    assert!(!written.contains(&json!("pack.json")), "{with}");
    // Every file is beside the exported world, as it is in the pack that has it.
    for (file, from, bytes) in [
        (
            "assets/sounds/amb_birds.wav",
            "map",
            &b"RIFF-birds-of-the-map"[..],
        ),
        (
            "assets/sounds/amb_wind_city.wav",
            "scene",
            &b"RIFF-wind-of-the-scene"[..],
        ),
        ("assets/sounds/step_gravel.wav", "map", &b"RIFF-gravel"[..]),
    ] {
        assert_eq!(
            fs::read(dir.join("out").join(file)).unwrap(),
            bytes,
            "{file}"
        );
        assert_eq!(
            fs::read(dir.join("out").join(format!("{file}.license.json"))).unwrap(),
            fs::read(dir.join(from).join(format!("{file}.license.json"))).unwrap(),
            "{file}"
        );
    }
    // The manifest is a pack's: the pack `export`, with the sounds of every pack layered.
    let manifest = Manifest::parse(
        &fs::read_to_string(dir.join("out/pack.json")).unwrap(),
        "pack.json",
    )
    .unwrap();
    assert_eq!(manifest.id, "export");
    assert_eq!(
        manifest
            .sounds
            .ambience
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["wind", "birds", "river"]
    );
    assert_eq!(manifest.sounds.ambience[0].volume_db, -3.0);
    assert_eq!(
        manifest.sounds.step.as_deref(),
        Some("assets/sounds/step_gravel.wav")
    );
    // The exported file, opened again without a project: it finds its pack above it, and
    // plays the dependency's ambience as the project did.
    let mut again = host_in(&dir);
    let opened = ok(
        &mut again,
        "file.open",
        json!({"path": "out/climb.gamecraft"}),
    );
    assert_eq!(opened["pack"]["found"], "above", "{opened}");
    assert_eq!(opened["pack"]["id"], "export");
    assert_eq!(opened["pack"]["packs"], json!(["export"]));
    assert_eq!(
        opened["pack"]["sounds"]["ambience"],
        json!([
            {"name": "wind", "pack": "export"},
            {"name": "birds", "pack": "export"},
            {"name": "river", "pack": "export"}
        ]),
        "{opened}"
    );
    let state = ok(&mut again, "audio.ambience.state", json!({"at": OUTSIDE}));
    assert_eq!(names(&state), ["wind", "birds", "river"], "{state}");
    assert_eq!(layer(&state, "wind")["volume_db"], -3.0);
    let files = again.sound_files().unwrap();
    assert_eq!(
        files.read("assets/sounds/amb_birds.wav").unwrap(),
        b"RIFF-birds-of-the-map"
    );
    assert_eq!(
        files.catalog().source("sounds/amb_birds.wav").unwrap().id,
        "export"
    );
    // Without the flag nothing is written beside the file: the files are named still, and
    // the answer says no manifest. (An export leaves the exported file open: the project is
    // opened again.)
    ok(&mut h, "project.open", json!({"path": "scene"}));
    let plain = ok(
        &mut h,
        "project.export",
        json!({"path": "bare/climb.gamecraft"}),
    );
    assert_eq!(plain["sounds"]["manifest"], Value::Null, "{plain}");
    assert_eq!(plain["sounds"]["files"], with["sounds"]["files"]);
    assert!(!dir.join("bare/pack.json").exists());
    assert!(!dir.join("bare/assets").exists());
}

/// A project whose packs name no sound: an export writes no manifest and says `null`; the
/// exported file finds the assets beside it, as before.
#[test]
fn an_export_of_a_project_without_sounds_writes_no_manifest() {
    let dir = TempDir::new("pack-sounds-quiet");
    let mut h = map_pack(&dir);
    fs::create_dir_all(dir.join("out")).unwrap();
    ok(&mut h, "project.open", json!({"path": "map"}));
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/quiet.gamecraft", "with_assets": true}),
    );
    assert_eq!(with["sounds"], Value::Null, "{with}");
    assert!(!dir.join("out/pack.json").exists());
    assert!(dir.join("out/quiet.gamecraft").is_file());
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["sounds"]["ambience"], json!([]), "{info}");
    assert_eq!(info["sounds"]["packs"], json!(["map"]));
    // The ambience of no pack: none, and the state says why.
    let state = ok(&mut h, "audio.ambience.state", json!({"at": OUTSIDE}));
    assert_eq!(state["layers"], json!([]), "{state}");
    assert!(
        state["why"].as_str().unwrap().contains("no ambience layer"),
        "{state}"
    );
}

#[test]
fn the_loops_of_a_vehicle_s_sound_block_are_read_from_its_pack_and_carried_by_an_export() {
    let dir = TempDir::new("vehicle-sound");
    let mut h = map_with_sounds(&dir);
    // A file only a vehicle's `sound` block names, as an asset of the map with its record.
    sound(dir.path(), "map", "veh_800.wav", b"RIFF-engine");
    ok(&mut h, "project.open", json!({"path": "map"}));
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Car", "position": [4, 0, 4], "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "wheels": [{"position": [0.8, 0.0, -1.3]}], "sound": {"engine": {
                "loops": [{"rpm": 800.0, "off_load": "assets/sounds/veh_800.wav"}],
                "starter": "assets/sounds/veh_start.wav"}}}
        ]}),
    );
    let car = added["id"].as_u64().unwrap();
    // The window's reader reads it from the pack that has it; a file no pack has is still an
    // error naming it.
    let files = h.sound_files().expect("the project's sounds");
    assert_eq!(
        files.read("assets/sounds/veh_800.wav").unwrap(),
        b"RIFF-engine"
    );
    let e = files.read("assets/sounds/veh_none.wav").unwrap_err();
    assert!(
        e.contains("`assets/sounds/veh_none.wav` is in none of the packs"),
        "{e}"
    );
    assert_eq!(
        files.read("assets/sounds/amb_wind.wav").unwrap(),
        b"RIFF-wind-of-the-map"
    );
    // An export with its assets carries it, with its record; a loop no pack has is in
    // `missing`, with the vehicle that names it.
    fs::create_dir_all(dir.join("out")).unwrap();
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/ride.gamecraft", "with_assets": true}),
    );
    assert_eq!(
        with["missing"],
        json!([{"asset": "sounds/veh_start.wav", "entities": [car]}]),
        "{with}"
    );
    assert!(
        with["needs"]
            .as_array()
            .unwrap()
            .contains(&json!("assets/sounds/veh_800.wav")),
        "{with}"
    );
    assert_eq!(
        fs::read(dir.join("out/assets/sounds/veh_800.wav")).unwrap(),
        b"RIFF-engine"
    );
}

#[test]
fn the_sounds_of_a_tool_and_of_an_actuator_are_read_from_their_pack_and_carried_by_an_export() {
    let dir = TempDir::new("tool-sound");
    let mut h = map_with_sounds(&dir);
    // Files only a tool's `sound` block and an actuator's sound name, as assets of the map
    // with their records.
    sound(dir.path(), "map", "dig_cut.wav", b"RIFF-cut");
    sound(dir.path(), "map", "dig_hydraulics.wav", b"RIFF-oil");
    ok(&mut h, "project.open", json!({"path": "map"}));
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Bucket", "position": [4, 1, 4], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0]},
            {"type": "body", "mass_kg": 150},
            {"type": "joint", "kind": "revolute", "axis": [0, 0, 1],
             "actuator": {"speed_dps": 30, "max_torque_nm": 120000}},
            {"type": "actuator_sound", "loop": {"file": "assets/sounds/dig_hydraulics.wav"},
             "end_stop": {"file": "assets/sounds/dig_clunk.wav"}},
            {"type": "tool", "edge": [[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]], "sound": {
                "cut": [{"file": "assets/sounds/dig_cut.wav"}],
                "dump": {"file": "assets/sounds/dig_dump.wav"}}}
        ]}),
    );
    let bucket = added["id"].as_u64().unwrap();
    // The window's reader reads them from the pack that has them.
    let files = h.sound_files().expect("the project's sounds");
    assert_eq!(
        files.read("assets/sounds/dig_cut.wav").unwrap(),
        b"RIFF-cut"
    );
    assert_eq!(
        files.read("assets/sounds/dig_hydraulics.wav").unwrap(),
        b"RIFF-oil"
    );
    // An export with its assets carries them; a file no pack has is in `missing`, with the
    // entity that names it.
    fs::create_dir_all(dir.join("out")).unwrap();
    let with = ok(
        &mut h,
        "project.export",
        json!({"path": "out/dig.gamecraft", "with_assets": true}),
    );
    let mut missing = with["missing"].as_array().unwrap().clone();
    missing.sort_by_key(|m| m["asset"].as_str().unwrap().to_owned());
    assert_eq!(
        json!(missing),
        json!([
            {"asset": "sounds/dig_clunk.wav", "entities": [bucket]},
            {"asset": "sounds/dig_dump.wav", "entities": [bucket]}
        ]),
        "{with}"
    );
    for file in [
        "assets/sounds/dig_cut.wav",
        "assets/sounds/dig_hydraulics.wav",
    ] {
        assert!(
            with["needs"].as_array().unwrap().contains(&json!(file)),
            "{with}"
        );
    }
    assert_eq!(
        fs::read(dir.join("out/assets/sounds/dig_cut.wav")).unwrap(),
        b"RIFF-cut"
    );
}
