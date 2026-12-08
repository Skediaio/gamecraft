//! A pack's effect presets (`effects.json`): the file is read, checked and named field by
//! field; layered by id, a pack's preset stands in for one of the engine's and a mod's for the
//! pack's; an entry builds on what is already there.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{pack, packs};
use gamecraft_project::{EFFECTS_FILE, EffectCatalog, PackSource, Project};
use gamecraft_world::{Emission, EntityId, is_preset_id, preset};
use serde_json::{Value, json};

const CATALOG: &str = r#"{
  "gamecraft_effects": 1,
  "presets": [
    {"id": "campfire", "preset": "smoke", "per_s": 30, "size_m": [0.4, 1.6]},
    {"id": "embers", "preset": "campfire", "per_s": 8, "gravity": 0.2},
    {"id": "sparks", "preset": "sparks", "count": 50, "color": [[1.0, 0.2, 0.1, 1.0]]}
  ]
}"#;

fn source(effects: Option<&str>) -> PackSource {
    let mut source = pack(
        "game",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack":1,"id":"game","worlds":["w"]}"#,
            ),
            ("worlds/w/world.json", r#"{"gamecraft_world":1}"#),
        ],
    );
    if let Some(text) = effects {
        source.files.insert(EFFECTS_FILE.into(), text.into());
    }
    source
}

/// A mod of `game` with its own `effects.json`.
fn mod_source(effects: &str) -> PackSource {
    pack(
        "mod",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#,
            ),
            (EFFECTS_FILE, effects),
        ],
    )
}

fn load(
    root: &str,
    list: Vec<(&str, PackSource)>,
) -> Result<(Project, gamecraft_world::World), gamecraft_project::ProjectError> {
    Project::load(root, &packs(list), None)
}

#[test]
fn a_catalog_is_read_and_its_presets_layered_by_id() {
    let catalog = EffectCatalog::parse(CATALOG, "game/effects.json").unwrap();
    assert_eq!(catalog.presets.len(), 3);
    assert_eq!(catalog.get("embers").unwrap().effect.preset, "campfire");
    assert!(catalog.get("missing").is_none());
    let (project, _) = load("game", vec![("game", source(Some(CATALOG)))]).unwrap();
    let presets = project.effect_presets();
    let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["campfire", "embers", "sparks"]);
    // The chain: embers builds on campfire (30 a second, 40 cm to 1.6 m), with its own rate
    // and gravity over it.
    let embers = presets.iter().find(|p| p.id == "embers").unwrap();
    assert_eq!(embers.pack, "game");
    assert_eq!(embers.emitter.emission, Emission::Rate { per_s: 8.0 });
    assert_eq!(embers.emitter.size_m, [0.4, 1.6]);
    assert_eq!(embers.emitter.gravity, 0.2);
    // A pack's `sparks` stands in for the engine's.
    let sparks = presets.iter().find(|p| p.id == "sparks").unwrap();
    assert_eq!(sparks.emitter.emission, Emission::Burst { count: 50 });
    assert_eq!(sparks.emitter.color, vec![[1.0, 0.2, 0.1, 1.0]]);
    assert_eq!(
        sparks.emitter.speed_mps,
        preset("sparks").unwrap().speed_mps
    );
    assert_eq!(
        project.packs()[0]
            .effect_presets
            .get("campfire")
            .unwrap()
            .id,
        "campfire"
    );
    // A pack without the file gives none.
    let (project, _) = load("game", vec![("game", source(None))]).unwrap();
    assert!(project.effect_presets().is_empty());
}

#[test]
fn a_mod_s_preset_stands_in_for_the_pack_s_and_may_remove_one() {
    let mod_effects = r#"{
      "presets": [
        {"id": "sparks", "preset": "sparks", "count": 70},
        {"id": "campfire", "removed": true},
        {"id": "welding", "preset": "embers", "count": 12}
      ]
    }"#;
    let (project, _) = load(
        "mod",
        vec![
            ("game", source(Some(CATALOG))),
            ("mod", mod_source(mod_effects)),
        ],
    )
    .unwrap();
    let presets = project.effect_presets();
    let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["embers", "sparks", "welding"]);
    // The mod's `sparks` builds on the one that stands there when it is read, the game's (in
    // the engine's place): its colour stays, its count is the mod's; from then on it is the
    // mod's. The mod's `welding` builds on the pack's `embers`, a rate, as a burst of 12.
    let sparks = presets.iter().find(|p| p.id == "sparks").unwrap();
    assert_eq!(sparks.pack, "mod");
    assert_eq!(sparks.emitter.emission, Emission::Burst { count: 70 });
    assert_eq!(sparks.emitter.color, vec![[1.0, 0.2, 0.1, 1.0]]);
    let welding = presets.iter().find(|p| p.id == "welding").unwrap();
    assert_eq!(welding.pack, "mod");
    assert_eq!(welding.emitter.emission, Emission::Burst { count: 12 });
    assert_eq!(
        welding.emitter.size_m,
        [0.4, 1.6],
        "embers' fields, over campfire's"
    );
    assert_eq!(welding.emitter.gravity, 0.2);
    assert_eq!(welding.emitter.sprite, preset("smoke").unwrap().sprite);
}

#[test]
fn what_is_wrong_with_a_catalog_names_the_file_the_preset_and_the_field() {
    let file = "game/effects.json";
    let base: Value = serde_json::from_str(CATALOG).unwrap();
    let mut bad = base.clone();
    bad["colour"] = json!(1);
    let e = EffectCatalog::parse(&bad.to_string(), file)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("game/effects.json") && e.contains("unknown field `colour`"),
        "{e}"
    );
    for (set, part) in [
        (
            (|v: &mut Value| v["presets"][1]["colr"] = json!(1)) as fn(&mut Value),
            "`colr`",
        ),
        (
            (|v: &mut Value| v["presets"][0]["per_s"] = json!(0)) as fn(&mut Value),
            "per_s",
        ),
        (
            (|v: &mut Value| v["presets"][2]["size_m"] = json!([0.001, 0.3])) as fn(&mut Value),
            "size_m[0]",
        ),
        (
            (|v: &mut Value| v["presets"][0]["offset_m"] = json!([1, 0, 0])) as fn(&mut Value),
            "offset_m",
        ),
    ] {
        let mut bad = base.clone();
        set(&mut bad);
        let e = EffectCatalog::parse(&bad.to_string(), file)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("game/effects.json") && e.contains("presets[") && e.contains(part),
            "{e}"
        );
    }
    // An entry that is no object, an id that is not a name, a base that is none, a duplicate
    // id, a removal that holds more than its id.
    let cases: Vec<(Value, &str)> = vec![
        (json!({"presets": [7]}), "presets[0]"),
        (json!({"presets": [{"preset": "smoke"}]}), "`id` is missing"),
        (
            json!({"presets": [{"id": "a b", "preset": "smoke"}]}),
            "a b",
        ),
        (
            json!({"presets": [{"id": "a", "count": 3}]}),
            "`preset` is missing",
        ),
        (
            json!({"presets": [{"id": "none", "preset": "smoke"}]}),
            "not \"none\"",
        ),
        (
            json!({"presets": [{"id": "x", "preset": "none"}]}),
            "already there",
        ),
        (
            json!({"presets": [{"id": "a", "preset": "smoke"}, {"id": "a", "preset": "dust"}]}),
            "already presets[0]",
        ),
        (
            json!({"presets": [{"id": "a", "preset": "smoke"}, {"id": "a", "removed": true, "per_s": 3}]}),
            "a removal is exactly",
        ),
        (
            json!({"presets": [{"id": "a", "removed": "yes"}]}),
            "`removed` is",
        ),
        (
            json!({"presets": [{"id": "a", "preset": "smoke", "count": 5, "per_s": 3}]}),
            "not both",
        ),
    ];
    for (bad, part) in cases {
        let e = EffectCatalog::parse(&bad.to_string(), file)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("game/effects.json") && e.contains(part),
            "{part}: {e}"
        );
    }
    // A newer file is refused as such, before anything else of it is read.
    let mut newer = base.clone();
    newer["gamecraft_effects"] = json!(2);
    let e = EffectCatalog::parse(&newer.to_string(), file)
        .unwrap_err()
        .to_string();
    assert!(e.contains("version") && e.contains("2"), "{e}");
    // Most presets a pack lists.
    let many = json!({"presets": (0..129).map(|i| json!({"id": format!("p{i}"), "preset": "smoke"})).collect::<Vec<_>>()});
    let e = EffectCatalog::parse(&many.to_string(), file)
        .unwrap_err()
        .to_string();
    assert!(e.contains("128"), "{e}");
    assert!(is_preset_id("campfire-1") && !is_preset_id("with space"));
    // The chain is resolved when the packs are read together: a base of a later entry or of
    // another pack that is not there is refused, naming the file and the entry.
    let backwards = r#"{"presets": [{"id": "b", "preset": "a"}, {"id": "a", "preset": "smoke"}]}"#;
    let e = load("game", vec![("game", source(Some(backwards)))])
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("game/effects.json") && e.contains("presets[0] (\"b\")") && e.contains("\"a\""),
        "{e}"
    );
    let removes_engine = r#"{"presets": [{"id": "smoke", "removed": true}]}"#;
    let e = load("game", vec![("game", source(Some(removes_engine)))])
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("the engine's presets are not removed"), "{e}");
    // A mod's base may be the pack's, and its removal may take the pack's away: both found.
    let ok = r#"{"presets": [{"id": "b", "preset": "embers", "per_s": 2}, {"id": "campfire", "removed": true}]}"#;
    let (project, _) = load(
        "mod",
        vec![("game", source(Some(CATALOG))), ("mod", mod_source(ok))],
    )
    .unwrap();
    let ids: Vec<&str> = project
        .effect_presets()
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(ids, ["b", "embers", "sparks"]);
}

#[test]
fn a_world_s_effect_may_name_a_preset_of_its_pack() {
    // A component in a layer names the pack's preset: the loader hands the world its packs'
    // presets before it checks the entities, so the world reads and resolves it.
    let layer = r#"{"gamecraft_layer":1,"entities":[{"id":"fire","position":[0,0,0],"components":[{"type":"effect","preset":"campfire"}]}]}"#;
    let mut with = source(Some(CATALOG));
    with.files
        .insert("worlds/w/layers/main.json".into(), layer.into());
    let (project, world) = load("game", vec![("game", with)]).unwrap();
    // The engine's four (the pack's `sparks` in the engine's place) and its own two beside.
    let own = project
        .effect_presets()
        .iter()
        .filter(|p| preset(&p.id).is_none())
        .count();
    assert_eq!(world.effect_presets().len(), own + 4);
    let fire = world.entity(EntityId(1)).unwrap();
    let emitter = world
        .resolve_effect(fire.effect().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(emitter.emission, Emission::Rate { per_s: 30.0 });
    // A pack that gives no presets: the same line is refused by name, in its file.
    let mut without = source(None);
    without
        .files
        .insert("worlds/w/layers/main.json".into(), layer.into());
    let e = load("game", vec![("game", without)])
        .err()
        .unwrap()
        .to_string();
    assert!(
        e.contains("game/worlds/w/layers/main.json")
            && e.contains("the entity `fire`")
            && e.contains("effect.preset is \"campfire\"")
            && e.contains("no pack gives another"),
        "{e}"
    );
}
