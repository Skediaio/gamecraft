//! A pack's `materials.json`: read, layered by name, known to the worlds of the project, carried
//! by a bundle and written into a world that leaves its packs behind.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{pack, packs};
use gamecraft_project::{Bundled, MaterialCatalog, Project, ProjectError, standalone};
use gamecraft_world::World;

const TENTS: &str = r#"{"gamecraft_materials": 1, "materials": {
  "canvas": {"resistance_mpa": 5, "density_kg_m3": 500, "effect": {"preset": "chaff", "count": 7}},
  "rope": {"resistance_mpa": 20}}}"#;
const CHAFF: &str = r#"{"presets": [{"id": "chaff", "preset": "dust", "lit": false}]}"#;

/// A world whose wall is made of the pack's canvas and whose door says `door`.
fn load(
    materials: &str,
    game_materials: &str,
    door: &str,
) -> Result<(Project, World), ProjectError> {
    let layer = format!(
        r#"{{"gamecraft_layer": 1, "entities": [
        {{"id": "wall", "components": [{{"type": "shape", "kind": "box", "size": [4, 3, 0.1]}},
            {{"type": "material", "material": "canvas"}}]}},
        {{"id": "door", "components": [{{"type": "shape", "kind": "box", "size": [1, 2, 0.1]}},
            {{"type": "material", "material": "{door}"}}]}}]}}"#
    );
    let tents = pack(
        "tents",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "tents", "worlds": []}"#,
            ),
            ("materials.json", materials),
            ("effects.json", CHAFF),
        ],
    );
    let game = pack(
        "game",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "game", "depends": [{"id": "tents"}], "worlds": ["w"]}"#,
            ),
            ("materials.json", game_materials),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "layers": ["main"]}"#,
            ),
            ("worlds/w/layers/main.json", &layer),
        ],
    );
    Project::load("game", &packs(vec![("tents", tents), ("game", game)]), None)
}

#[test]
fn the_materials_of_the_packs_are_layered_and_a_world_may_name_them() {
    let over = r#"{"materials": {"rope": {"resistance_mpa": 90}}}"#;
    let (project, world) = load(TENTS, over, "rope").unwrap();
    assert_eq!(project.packs()[0].materials.materials.len(), 2);
    let resistance = |name| world.material(name).map(|m| m.resistance_mpa);
    assert_eq!(resistance("canvas"), Some(5.0));
    assert_eq!(resistance("rope"), Some(90.0), "the later pack's");
    assert!(
        world.materials.is_empty(),
        "nothing is written in the world"
    );
    assert_eq!(&project.catalogs().materials, world.pack_materials());

    let e = load(TENTS, "{}", "canvs").unwrap_err().to_string();
    assert!(e.contains("canvs") && e.contains("canvas, rope"), "{e}");
}

#[test]
fn a_bad_catalog_is_refused_by_its_file_and_material() {
    let canvas = r#"{"materials": {"canvas": {"resistance_mpa": 5}, "x": "#;
    for (rest, needles) in [
        (
            r#"{"resistance_mpa": -1}}}"#,
            vec!["materials.json", "materials.x.resistance_mpa"],
        ),
        (
            r#"{"resistance": 1}}}"#,
            vec!["materials.json", "materials.x", "resistance"],
        ),
        (
            r#"{"resistance_mpa": 1, "effect": {"preset": "chaf"}}}}"#,
            vec!["materials.json", "materials.x.effect", "chaf"],
        ),
    ] {
        let e = load(&format!("{canvas}{rest}"), "{}", "canvas")
            .unwrap_err()
            .to_string();
        for needle in needles {
            assert!(e.contains(needle), "{rest}: {e}");
        }
    }
    let e = MaterialCatalog::parse(r#"{"gamecraft_materials": 2, "new": 1}"#, "materials.json")
        .unwrap_err()
        .to_string();
    assert!(e.contains("materials.json") && e.contains("version"), "{e}");
    assert!(MaterialCatalog::parse("[1]", "materials.json").is_err());
}

#[test]
fn a_bundle_gives_the_same_materials() {
    let (project, _) = load(TENTS, "{}", "rope").unwrap();
    let bundle = project.bundle("export", "One").unwrap();
    let mut files = bundle.files;
    files.insert("pack.json".into(), bundle.manifest.to_text().unwrap());
    let read = Bundled::read("out", files).unwrap();
    assert_eq!(read.catalogs.materials, project.catalogs().materials);
}

#[test]
fn a_world_that_leaves_its_packs_behind_takes_their_materials_along() {
    let (_, mut world) = load(TENTS, "{}", "rope").unwrap();
    let mut own = world.material("rope").unwrap().clone();
    own.resistance_mpa = 33.0;
    world.materials.insert("rope".into(), own);
    assert!(World::from_json(&world.to_json().unwrap()).is_err());

    let alone = World::from_json(&standalone(&world).to_json().unwrap()).unwrap();
    let canvas = alone.material("canvas").unwrap();
    assert_eq!(
        (canvas.resistance_mpa, canvas.density_kg_m3),
        (5.0, Some(500.0))
    );
    assert_eq!(alone.material("rope").unwrap().resistance_mpa, 33.0);
    // The effect it names is a preset of the pack: written out, it is the same emitter.
    let emitter = |world: &World| {
        let effect = world.material("canvas").unwrap().effect.clone().unwrap();
        world.resolve_effect(&effect).unwrap()
    };
    assert_eq!(emitter(&alone), emitter(&world));
}
