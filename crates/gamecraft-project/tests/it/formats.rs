//! The versions of a pack's files (`docs/design/formats.md`): a file without the key that
//! says its version is version 1, a file of a newer version is refused naming both versions
//! and the engine, a saved file carries the version, and an unknown key says it may come from
//! a newer engine. Every reader is on the one framework (`gamecraft_world::format`): the
//! world's `world.json` and the manifest, and the other files of a pack: layer files, terrain
//! edits, the bake record, prefab files, licence records, the ammunition catalog, a sheet's
//! vector file, a model's joint map, a pack's language file and the player's settings.

// Test code: clippy.toml allows these inside `#[test]` functions only, not in the helpers of
// an integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{load_one, pack, pack_of, packs};
use gamecraft_project::{
    AmmoCatalog, AssetRecord, BakeRecord, LangFile, Manifest, PackSource, Project, Settings,
    rig_check,
};
use gamecraft_world::{ENGINE_VERSION, Terrain, TerrainEdit, TerrainSource, World};
use serde_json::Value;

/// This engine's version, as a refusal of a newer file names it.
const ENGINE: &str = env!("CARGO_PKG_VERSION");

const PACK: &str = r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#;

/// The error of loading a project of one pack.
fn load_err(source: &gamecraft_project::PackSource) -> String {
    match Project::load("tiny", &packs(vec![("tiny", source.clone())]), None) {
        Ok(_) => panic!("accepted"),
        Err(e) => e.to_string(),
    }
}

/// What the refusal of a newer file says: the key, the version found, the version this engine
/// reads, this engine's version, and that a newer engine wrote the file.
fn assert_newer_refusal(e: &str, key: &str, found: &str) {
    assert!(e.contains(key), "{e}");
    assert!(e.contains(&format!("is {found}")), "{e}");
    assert!(e.contains("version 1 only"), "{e}");
    assert!(e.contains(ENGINE), "{e}");
    assert!(e.contains("newer engine"), "{e}");
}

/// The refusal of a newer file of a kind this engine reads at `current`: the framework's whole
/// sentence, for any current version. `found` is above it.
fn assert_refused_newer(e: &str, key: &str, kind: &str, found: u32, current: u32) {
    assert!(
        e.contains(&format!(
            "{key} (the format version of {kind}) is {found}; this engine reads version \
             {current} only (GameCraft {ENGINE}), so a newer engine wrote the file: update \
             GameCraft to read it"
        )),
        "{e}"
    );
}

/// A pack `tiny` with one world `w` and the other `files` beside.
fn tiny(files: &[(&str, &str)]) -> PackSource {
    let mut all = vec![
        ("pack.json", PACK),
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
    ];
    all.extend_from_slice(files);
    pack("tiny", &all)
}

/// The text of `value` as a file: pretty JSON.
fn text_of(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap() + "\n"
}

/// `text` without its version key `key`.
fn without_key(text: &str, key: &str) -> String {
    let mut value: Value = serde_json::from_str(text).unwrap();
    assert!(
        value.as_object_mut().unwrap().remove(key).is_some(),
        "{text}"
    );
    text_of(&value)
}

/// The world of a layer file with one entity `a`.
const LAYER: &str = r#"{"gamecraft_layer": 1, "entities": [{"id": "a", "name": "A"}]}"#;

#[test]
fn a_world_json_without_its_version_is_version_1_and_says_it_once_saved() {
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            ("worlds/w/world.json", r#"{"seed": 4}"#),
            (
                "worlds/w/layers/main.json",
                r#"{"gamecraft_layer": 1, "entities": []}"#,
            ),
        ],
    );
    let (project, mut world) = load_one("tiny", &source);
    assert_eq!(world.seed, 4);
    assert_eq!(world.name, "w", "the world's name defaults to its folder");
    // An unchanged save leaves the file as it is: nothing is rewritten on read.
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A change writes it, with the version this engine writes.
    world.seed = 5;
    let saving = project.plan_save(&world).unwrap();
    let text = &saving.plan.writes["worlds/w/world.json"];
    assert!(text.starts_with("{\n  \"gamecraft_world\": 1,\n"), "{text}");
    assert!(text.contains("\"seed\": 5"), "{text}");
    assert_eq!(
        ENGINE, ENGINE_VERSION,
        "the engine's version is the crate's"
    );
}

#[test]
fn a_pack_json_without_its_version_is_version_1_and_says_it_once_saved() {
    let manifest = Manifest::parse(r#"{"id": "tiny", "worlds": ["w"]}"#, "pack.json").unwrap();
    assert_eq!(manifest.gamecraft_pack, 1);
    let text = manifest.to_text().unwrap();
    assert!(text.starts_with("{\n  \"gamecraft_pack\": 1,\n"), "{text}");
    // Through a project too.
    let source = pack(
        "tiny",
        &[
            ("pack.json", r#"{"id": "tiny", "worlds": ["w"]}"#),
            ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ],
    );
    let (_, world) = load_one("tiny", &source);
    assert_eq!(world.name, "w");
    // Saved, the manifest is the text of the one that says its version, byte for byte.
    let with_version = Manifest::parse(PACK, "pack.json")
        .unwrap()
        .to_text()
        .unwrap();
    assert_eq!(text, with_version);
}

#[test]
fn a_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    // A pack.json: nothing else of the file is read, so its unknown key is not reported.
    let e = Manifest::parse(
        r#"{"gamecraft_pack": 2, "id": "tiny", "bogus": 1}"#,
        "pack.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("`pack.json`"), "{e}");
    assert_newer_refusal(&e, "gamecraft_pack", "2");
    assert!(!e.contains("bogus"), "{e}");
    for found in [3, 99] {
        let e = Manifest::parse(
            &format!(r#"{{"gamecraft_pack": {found}, "id": "tiny"}}"#),
            "pack.json",
        )
        .unwrap_err()
        .to_string();
        assert_newer_refusal(&e, "gamecraft_pack", &found.to_string());
    }
    for (found, needle) in [
        (r#""gamecraft_pack": "1""#, "is \"1\""),
        (r#""gamecraft_pack": 1.5"#, "is 1.5"),
        (r#""gamecraft_pack": null"#, "is null"),
        (r#""gamecraft_pack": -1"#, "is -1"),
        (r#""gamecraft_pack": 4294967296"#, "is 4294967296"),
    ] {
        let e = Manifest::parse(&format!("{{{found}, \"id\": \"tiny\"}}"), "pack.json")
            .unwrap_err()
            .to_string();
        assert!(e.contains("gamecraft_pack") && e.contains(needle), "{e}");
        assert!(
            e.contains("version 1 only") && !e.contains("newer engine"),
            "{e}"
        );
    }
    // Below the first version there is nothing to bring up.
    let e = Manifest::parse(r#"{"gamecraft_pack": 0, "id": "tiny"}"#, "pack.json")
        .unwrap_err()
        .to_string();
    assert!(e.contains("is 0") && e.contains("start at 1"), "{e}");
    assert!(e.contains("version 1 only"), "{e}");

    // A world.json and a pack.json through a project: the file is named.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 3, "bogus": 1}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(e.contains("`tiny/worlds/w/world.json`"), "{e}");
    assert_newer_refusal(&e, "gamecraft_world", "3");
    assert!(!e.contains("bogus"), "{e}");
    let source = pack(
        "tiny",
        &[(
            "pack.json",
            r#"{"gamecraft_pack": 2, "id": "tiny", "bogus": 1}"#,
        )],
    );
    let e = load_err(&source);
    assert!(e.contains("pack.json"), "{e}");
    assert_newer_refusal(&e, "gamecraft_pack", "2");
    assert!(!e.contains("bogus"), "{e}");
}

#[test]
fn an_unknown_key_says_it_may_come_from_a_newer_engine() {
    // Version 1 is a family of layouts that differ by optional keys (`decisions.md`): a key
    // this engine does not know is a misspelling, or was written by a newer engine.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "timers2": []}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(e.contains("unknown field `timers2`"), "{e}");
    assert!(e.contains("newer engine") && e.contains(ENGINE), "{e}");
    let e = Manifest::parse(
        r#"{"gamecraft_pack": 1, "id": "tiny", "bogus": 1}"#,
        "pack.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `bogus`"), "{e}");
    assert!(e.contains("newer engine"), "{e}");
    // A misspelt key of a world.json is refused like any other.
    let source = pack(
        "tiny",
        &[
            ("pack.json", PACK),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "timres": []}"#,
            ),
        ],
    );
    let e = load_err(&source);
    assert!(
        e.contains("unknown field `timres`") && e.contains(", timers"),
        "{e}"
    );
}

#[test]
fn a_layer_file_without_its_version_is_version_1_and_is_saved_with_it() {
    let source = |layer: &str| tiny(&[("worlds/w/layers/main.json", layer)]);
    let (project, world) = load_one("tiny", &source(&without_key(LAYER, "gamecraft_layer")));
    // The same world as the file that says its version.
    let said = load_one("tiny", &source(LAYER)).1;
    assert_eq!(world.to_json().unwrap(), said.to_json().unwrap());
    // An unchanged save leaves the file as it is: nothing is rewritten on read.
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A changed layer is saved, and the file says its version first.
    let mut world = world;
    let a = world.find("a").unwrap();
    world.entity_mut(a).unwrap().name = "B".into();
    let saving = project.plan_save(&world).unwrap();
    let text = &saving.plan.writes["worlds/w/layers/main.json"];
    assert!(text.starts_with("{\n  \"gamecraft_layer\": 1,\n"), "{text}");
    assert!(text.contains("\"name\":\"B\""), "{text}");
}

#[test]
fn a_layer_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    // Nothing else of the file is read: a key this engine does not know is not reported.
    let e = load_err(&tiny(&[(
        "worlds/w/layers/main.json",
        r#"{"gamecraft_layer": 2, "entities": [], "later": 1}"#,
    )]));
    assert!(e.contains("`tiny/worlds/w/layers/main.json`"), "{e}");
    assert_refused_newer(&e, "gamecraft_layer", "a layer file", 2, 1);
    assert!(!e.contains("later"), "{e}");
    // A cell file of a layer split into cells is a layer file too.
    let e = load_err(&tiny(&[(
        "worlds/w/layers/main/0_0.json",
        r#"{"gamecraft_layer": 7, "entities": []}"#,
    )]));
    assert_refused_newer(&e, "gamecraft_layer", "a layer file", 7, 1);
}

/// A world with sculpted ground: one terrain edit in its file.
fn sculpted() -> (PackSource, String) {
    let mut world = World::new("w", 4);
    let mut terrain = Terrain::new(
        64.0,
        2.0,
        TerrainSource::Noise {
            seed: 4,
            relief_m: 10.0,
            feature_m: 50.0,
            octaves: 3,
            roughness: 0.5,
        },
    );
    terrain.edits = vec![TerrainEdit::Raise {
        center: [0.0, 0.0],
        radius_m: 5.0,
        strength_m: 2.0,
        falloff: 0.5,
    }]
    .into();
    world.terrain = Some(terrain);
    let (_, saving) = Project::create("tiny", "Tiny", "w", &world).unwrap();
    let source = pack_of("tiny", &saving.plan);
    let text = source.files["worlds/w/terrain/edits.json"].clone();
    (source, text)
}

#[test]
fn terrain_edits_without_their_version_are_version_1_and_are_saved_with_it() {
    let (with, text) = sculpted();
    let path = "worlds/w/terrain/edits.json";
    let mut without = with.clone();
    without
        .files
        .insert(path.into(), without_key(&text, "gamecraft_terrain_edits"));
    let (project, world) = load_one("tiny", &without);
    assert_eq!(
        world.to_json().unwrap(),
        load_one("tiny", &with).1.to_json().unwrap()
    );
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A changed list is saved, and the file says its version first.
    let mut world = world;
    let Some(terrain) = world.terrain.as_mut() else {
        panic!("the world has a terrain");
    };
    terrain.edits.clear();
    let saving = project.plan_save(&world).unwrap();
    let text = &saving.plan.writes[path];
    assert!(
        text.starts_with("{\n  \"gamecraft_terrain_edits\": 1,\n"),
        "{text}"
    );
}

#[test]
fn terrain_edits_of_a_newer_version_are_refused_naming_both_versions_and_the_engine() {
    let (mut source, _) = sculpted();
    source.files.insert(
        "worlds/w/terrain/edits.json".into(),
        r#"{"gamecraft_terrain_edits": 2, "edits": [], "later": 1}"#.into(),
    );
    let e = load_err(&source);
    assert!(e.contains("terrain/edits.json"), "{e}");
    assert_refused_newer(&e, "gamecraft_terrain_edits", "a terrain edits file", 2, 1);
    assert!(!e.contains("later"), "{e}");
}

#[test]
fn a_bake_record_without_its_version_is_a_record_of_the_first_format() {
    // The bake record has two versions: 1 held the layers and the terrain edits, 2 adds the
    // prefabs. A file without the key is version 1, brought up on read.
    let first = br#"{"gamecraft_bake": 1, "layers": ["main"], "terrain_edits": [0, 2]}"#;
    let without = br#"{"layers": ["main"], "terrain_edits": [0, 2]}"#;
    assert_eq!(
        BakeRecord::parse(without).unwrap(),
        BakeRecord::parse(first).unwrap()
    );
    // A record of the second version, and what it is written as.
    let second = br#"{"gamecraft_bake": 2, "layers": ["main"], "prefabs": ["crate"], "terrain_edits": [0, 2]}"#;
    let record = BakeRecord::parse(second).unwrap();
    let text = record.to_text();
    assert!(text.starts_with("{\n  \"gamecraft_bake\": 2,\n"), "{text}");
    assert_eq!(BakeRecord::parse(text.as_bytes()).unwrap(), record);
}

#[test]
fn a_bake_record_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let e = BakeRecord::parse(
        br#"{"gamecraft_bake": 3, "layers": [], "prefabs": [], "terrain_edits": [0, 0]}"#,
    )
    .unwrap_err();
    assert_refused_newer(&e, "gamecraft_bake", "a bake record", 3, 2);
    // A value that is not a version is refused naming it, not as newer.
    let e = BakeRecord::parse(br#"{"gamecraft_bake": "2", "layers": []}"#).unwrap_err();
    assert!(e.contains("is \"2\"") && e.contains("whole number"), "{e}");
    assert!(!e.contains("newer engine"), "{e}");
}

#[test]
fn a_prefab_file_without_its_version_is_version_1_and_is_saved_with_it() {
    const SAID: &str = r#"{"gamecraft_prefab": 1, "id": "crate", "name": "Crate"}"#;
    let source = |prefab: &str| tiny(&[("prefabs/crate.json", prefab)]);
    let (project, world) = load_one("tiny", &source(&without_key(SAID, "gamecraft_prefab")));
    assert_eq!(world.prefab("crate").unwrap().name, "Crate");
    assert_eq!(
        world.to_json().unwrap(),
        load_one("tiny", &source(SAID)).1.to_json().unwrap()
    );
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A changed prefab is saved, and the file says its version first: the key is the file's,
    // not the prefab's, which the world document holds without it.
    let mut world = world;
    let mut prefab = world.remove_prefab("crate").unwrap();
    assert!(!world.to_json().unwrap().contains("gamecraft_prefab"));
    prefab.name = "Box".into();
    world.put_prefab(prefab).unwrap();
    let saving = project.plan_save(&world).unwrap();
    let text = &saving.plan.writes["prefabs/crate.json"];
    assert!(
        text.starts_with(
            "{\n  \"gamecraft_prefab\": 1,\n  \"id\": \"crate\",\n  \"name\": \"Box\",\n"
        ),
        "{text}"
    );
}

#[test]
fn a_removal_marker_says_the_prefab_files_version() {
    // A pack above removes the prefab of the pack below; its marker is a prefab file too.
    let base = tiny(&[("prefabs/crate.json", r#"{"id": "crate", "name": "Crate"}"#)]);
    let mut above = tiny(&[]);
    above.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack": 1, "id": "above", "depends": [{"id": "tiny"}], "worlds": ["w"]}"#
            .into(),
    );
    let load = |marker: &str| {
        let mut above = above.clone();
        above
            .files
            .insert("prefabs/crate.json".into(), marker.into());
        Project::load(
            "above",
            &packs(vec![("tiny", base.clone()), ("above", above)]),
            None,
        )
    };
    for marker in [
        r#"{"id": "crate", "removed": true}"#,
        r#"{"gamecraft_prefab": 1, "id": "crate", "removed": true}"#,
    ] {
        let (_, world) = load(marker).unwrap();
        assert!(world.prefab("crate").is_none(), "{marker}");
    }
    // The version is read first: a newer marker is refused as such.
    let e = load(r#"{"gamecraft_prefab": 2, "id": "crate", "removed": true}"#)
        .unwrap_err()
        .to_string();
    assert_refused_newer(&e, "gamecraft_prefab", "a prefab file", 2, 1);
    // Anything else in a marker is still refused.
    let e = load(r#"{"gamecraft_prefab": 1, "id": "crate", "removed": true, "x": 1}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("a removal is"), "{e}");
    // Written too: a prefab of a pack below that the world loses is removed by a marker that
    // says the version first, and the marker reads back as the removal it is.
    let both = |above: PackSource| packs(vec![("tiny", base.clone()), ("above", above)]);
    let (project, mut world) = Project::load("above", &both(above.clone()), None).unwrap();
    assert!(world.prefab("crate").is_some());
    world.remove_prefab("crate").unwrap();
    let saving = project.plan_save(&world).unwrap();
    let marker = &saving.plan.writes["prefabs/crate.json"];
    assert!(
        marker.starts_with("{\n  \"gamecraft_prefab\": 1,\n"),
        "{marker}"
    );
    assert!(marker.contains("\"removed\": true"), "{marker}");
    let mut saved = above;
    saved
        .files
        .insert("prefabs/crate.json".into(), marker.clone());
    let (_, world) = Project::load("above", &both(saved), None).unwrap();
    assert!(world.prefab("crate").is_none());
}

#[test]
fn a_prefab_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let e = load_err(&tiny(&[(
        "prefabs/crate.json",
        r#"{"gamecraft_prefab": 2, "id": "crate", "name": "Crate", "later": 1}"#,
    )]));
    assert!(e.contains("`tiny/prefabs/crate.json`"), "{e}");
    assert_refused_newer(&e, "gamecraft_prefab", "a prefab file", 2, 1);
    assert!(!e.contains("later"), "{e}");
}

const RECORD: &str = r#"{"gamecraft_asset_record": 1, "license": "CC0-1.0", "author": "X", "source_url": "https://example.test/a.png"}"#;

#[test]
fn a_licence_record_without_its_version_is_version_1_and_says_it_once_written() {
    let file = "assets/a.png.license.json";
    let record = AssetRecord::parse(&without_key(RECORD, "gamecraft_asset_record"), file).unwrap();
    assert_eq!(record, AssetRecord::parse(RECORD, file).unwrap());
    let text = record.to_text();
    assert!(
        text.starts_with("{\n  \"gamecraft_asset_record\": 1,\n"),
        "{text}"
    );
    assert_eq!(AssetRecord::parse(&text, file).unwrap(), record);
}

#[test]
fn a_licence_record_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let e = AssetRecord::parse(
        r#"{"gamecraft_asset_record": 2, "license": "CC0-1.0", "later": 1}"#,
        "assets/a.png.license.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("assets/a.png.license.json"), "{e}");
    assert_refused_newer(&e, "gamecraft_asset_record", "a licence record", 2, 1);
    assert!(!e.contains("later"), "{e}");
}

const AMMO: &str = r#"{"gamecraft_ammo": 1, "ammo": [{"id": "ball", "name": "a round", "calibre": "standard", "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0}]}"#;

#[test]
fn an_ammo_catalog_without_its_version_is_version_1() {
    // The engine never writes the catalog: a pack brings it, and an export copies it as it
    // is. So there is no round trip, only the two files that are the same catalog.
    let without = AmmoCatalog::parse(&without_key(AMMO, "gamecraft_ammo"), "ammo.json").unwrap();
    assert_eq!(without, AmmoCatalog::parse(AMMO, "ammo.json").unwrap());
    assert_eq!(without.ammo.len(), 1);
}

#[test]
fn an_ammo_catalog_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let e = AmmoCatalog::parse(
        r#"{"gamecraft_ammo": 2, "ammo": [], "later": 1}"#,
        "tiny/ammo.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("tiny/ammo.json"), "{e}");
    assert_refused_newer(&e, "gamecraft_ammo", "an ammunition catalog", 2, 1);
    assert!(!e.contains("later"), "{e}");
}

/// A pack whose one sheet takes its features from the file `maps/survey.json`.
fn vector_pack(vector: &str) -> PackSource {
    tiny(&[
        (
            "pack.json",
            r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"], "maps": [{"name": "survey", "grid": {"origin_m": [0, 0], "square_m": 100, "figures": 6}, "vector": "maps/survey.json"}]}"#,
        ),
        ("maps/survey.json", vector),
    ])
}

const VECTOR: &str =
    r#"{"gamecraft_map_vector": 1, "extent_m": [[-10, -20], [100, 200]], "features": []}"#;

#[test]
fn a_vector_file_without_its_version_is_version_1() {
    // The engine never writes the file: a sheet takes its features from it as they are. Both
    // files give the same manifest, sheets and all.
    let read = |vector: &str| {
        load_one("tiny", &vector_pack(vector))
            .0
            .manifest()
            .unwrap()
            .to_text()
            .unwrap()
    };
    assert_eq!(
        read(&without_key(VECTOR, "gamecraft_map_vector")),
        read(VECTOR)
    );
    assert!(read(VECTOR).contains("\"vector\": \"maps/survey.json\""));
}

#[test]
fn a_vector_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let source = vector_pack(
        r#"{"gamecraft_map_vector": 2, "extent_m": [[-10, -20], [100, 200]], "features": [], "later": 1}"#,
    );
    let e = load_err(&source);
    assert!(e.contains("maps/survey.json"), "{e}");
    assert_refused_newer(&e, "gamecraft_map_vector", "a vector map layer", 2, 1);
    assert!(!e.contains("later"), "{e}");
    // A sheet's own vector, written inside the manifest, has no key of its own: the
    // manifest's version is its version.
    let mut inline = tiny(&[]);
    inline.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"], "maps": [{"name": "survey", "grid": {"origin_m": [0, 0], "square_m": 100, "figures": 6}, "vector": {"gamecraft_map_vector": 1, "extent_m": [[-10, -20], [100, 200]], "features": []}}]}"#.into(),
    );
    let e = load_err(&inline);
    assert!(e.contains("maps[0].vector.gamecraft_map_vector"), "{e}");
    assert!(e.contains("not a known field"), "{e}");
}

#[test]
fn a_joint_map_without_its_version_is_version_1() {
    // The engine never writes the file. The key sits beside the entries, which are the map.
    const SAID: &str = r#"{"gamecraft_joint_map": 1, "hips": "pelvis", "spine_02": "spine_01"}"#;
    let read = |text: &str| {
        let mut problems = Vec::new();
        let map = rig_check::read_joint_map(text.as_bytes(), &mut problems).unwrap();
        assert!(problems.is_empty(), "{text}: {problems:?}");
        map
    };
    let without = read(&without_key(SAID, "gamecraft_joint_map"));
    assert_eq!(without["hips"], "pelvis");
    assert_eq!(read(SAID), without);
}

#[test]
fn a_joint_map_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let mut problems = Vec::new();
    let e = rig_check::read_joint_map(
        br#"{"gamecraft_joint_map": 2, "hips": "pelvis"}"#,
        &mut problems,
    )
    .unwrap_err();
    assert_refused_newer(&e, "gamecraft_joint_map", "a joint map", 2, 1);
    assert!(problems.is_empty(), "{problems:?}");
    // A value that is not a version is refused naming it.
    let e = rig_check::read_joint_map(
        br#"{"gamecraft_joint_map": "1", "hips": "pelvis"}"#,
        &mut problems,
    )
    .unwrap_err();
    assert!(e.contains("is \"1\"") && e.contains("whole number"), "{e}");
}

// The two readers the localisation work added to the integration branch (2026-12-04) were
// written on the framework from the start; these say so.

const LANG: &str =
    r#"{"gamecraft_lang": 1, "lang": "nl-BE", "messages": {"hud.rounds": "Rondes"}}"#;

#[test]
fn a_language_file_without_its_version_is_version_1() {
    let file = "lang/nl-BE.json";
    let without = LangFile::parse(&without_key(LANG, "gamecraft_lang"), file).unwrap();
    assert_eq!(without, LangFile::parse(LANG, file).unwrap());
    assert_eq!(without.messages["hud.rounds"], "Rondes");
}

#[test]
fn a_language_file_of_a_newer_version_is_refused_naming_both_versions_and_the_engine() {
    let e = LangFile::parse(
        r#"{"gamecraft_lang": 2, "lang": "nl-BE", "messages": {}, "later": 1}"#,
        "lang/nl-BE.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("`lang/nl-BE.json`"), "{e}");
    assert_refused_newer(&e, "gamecraft_lang", "a language file", 2, 1);
    assert!(!e.contains("later"), "{e}");
}

const SETTINGS: &str = r#"{"gamecraft_settings": 1, "lang": "nl-BE", "ui_scale": 1.25}"#;

#[test]
fn settings_without_their_version_are_version_1_and_say_it_once_written() {
    let without = Settings::parse(&without_key(SETTINGS, "gamecraft_settings"))
        .unwrap()
        .unwrap();
    assert_eq!(without, Settings::parse(SETTINGS).unwrap().unwrap());
    let text = without.to_text();
    assert!(
        text.starts_with("{\n  \"gamecraft_settings\": 1,\n"),
        "{text}"
    );
    assert_eq!(Settings::parse(&text).unwrap().unwrap(), without);
}

#[test]
fn settings_of_a_newer_version_are_refused_naming_both_versions_and_the_engine() {
    let e =
        Settings::parse(r#"{"gamecraft_settings": 2, "lang": "nl-BE", "later": 1}"#).unwrap_err();
    assert_refused_newer(&e, "gamecraft_settings", "a settings file", 2, 1);
    assert!(!e.contains("later"), "{e}");
}
