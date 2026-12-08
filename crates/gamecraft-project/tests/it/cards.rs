//! Every card reader of a pack refuses an unknown field of a card the same way: the project
//! does not open, and the sentence names the file, the card, the field and the fields that card
//! has (`docs/design/formats.md`, rule 6). Checked for every reader after a save of a pack
//! whose `ammo.json` carried a `meta` object did not replay (2026-12-07): the cause was not an
//! unknown field, which every reader refuses, but the text of a known one.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{pack, packs};
use gamecraft_project::{
    AmmoCatalog, AssetRecord, MarkingCatalog, PackSource, Project, hud::Profile,
    inventory_ui::Layout, menu::Menu,
};
use serde_json::{Value, json};

const PACK: &str = r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#;

/// A pack with one world `w` and `files` beside.
fn tiny(files: &[(&str, &str)]) -> PackSource {
    let mut all = vec![
        ("pack.json", PACK),
        ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
    ];
    all.extend_from_slice(files);
    pack("tiny", &all)
}

/// Why loading the pack `source` is refused.
fn load_err(source: &PackSource) -> String {
    match Project::load("tiny", &packs(vec![("tiny", source.clone())]), None) {
        Ok(_) => panic!("accepted"),
        Err(e) => e.to_string(),
    }
}

/// A file as JSON with `key: value` added at `path` (each step a key or an index in a list).
fn with(path: &[&str], key: &str, value: Value, text: &str) -> String {
    let mut file: Value = serde_json::from_str(text).unwrap();
    let mut at = &mut file;
    for step in path {
        at = match step.parse::<usize>() {
            Ok(index) => &mut at[index],
            Err(_) => &mut at[*step],
        };
    }
    at.as_object_mut()
        .unwrap_or_else(|| panic!("{path:?} is not an object in {text}"))
        .insert(key.into(), value);
    file.to_string()
}

/// A reader of cards: how it is read, a good file, where a card of it is, a field that card
/// has, and how its refusal names the card.
struct Reader {
    file: &'static str,
    read: fn(&str, &str) -> Result<(), String>,
    good: &'static str,
    card: &'static [&'static str],
    known: &'static str,
    named: &'static str,
}

const DIRECT: &[Reader] = &[
    Reader {
        file: "pack/ammo.json",
        read: |t, f| {
            AmmoCatalog::parse(t, f)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        good: r#"{"gamecraft_ammo": 1, "ammo": [{"id": "ball", "name": "a round", "calibre": "standard",
            "muzzle_velocity_mps": 800, "mass_kg": 0.01, "ballistic_coefficient": 200}]}"#,
        card: &["ammo", "0"],
        known: "calibre",
        named: "ammo[0] (\"ball\")",
    },
    Reader {
        file: "pack/markings.json",
        read: |t, f| {
            MarkingCatalog::parse(t, f)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        good: r#"{"gamecraft_markings": 1, "markings": [{"id": "zebra", "width_m": 0.3}]}"#,
        card: &["markings", "0"],
        known: "width_m",
        named: "markings[0] (\"zebra\")",
    },
    Reader {
        file: "pack/hud/x.json",
        read: |t, f| Profile::parse(t, f).map(|_| ()).map_err(|e| e.to_string()),
        good: r#"{"gamecraft_hud": 1, "id": "x", "widgets": [{"kind": "text", "anchor": "top_left",
            "offset": [0.02, 0.03], "size": 0.024, "bind": "var.hits", "format": "HITS {}"}]}"#,
        card: &["widgets", "0"],
        known: "anchor",
        named: "widgets[0]",
    },
    Reader {
        file: "pack/ui/inventory.json",
        read: |t, f| Layout::parse(t, f).map(|_| ()).map_err(|e| e.to_string()),
        good: r#"{"gamecraft_inventory": 1, "panes": {"own": {"slot_boxes": {"hands": [0.01, 0.5, 0.15, 0.1]}}}}"#,
        card: &["panes", "own"],
        known: "slot_boxes",
        named: "panes.own",
    },
    Reader {
        file: "pack/menus/x.json",
        read: |t, f| Menu::parse(t, f).map(|_| ()).map_err(|e| e.to_string()),
        good: r#"{"gamecraft_menu": 1, "id": "x", "screens": [{"id": "s", "title": {"key": "t"},
            "columns": [{"items": [{"kind": "text", "id": "why", "text": {"key": "why"}}]}]}]}"#,
        card: &["screens", "0", "columns", "0", "items", "0"],
        known: "text",
        named: "screens[0].columns[0].items[0]",
    },
    Reader {
        file: "pack/lang/en.json",
        read: |t, f| {
            gamecraft_project::locale::LangFile::parse(t, f)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        good: r#"{"gamecraft_lang": 1, "lang": "en", "messages": {"a.b": "c"}}"#,
        // A message is a string: the file is the card.
        card: &[],
        known: "messages",
        named: "lang/en.json",
    },
    Reader {
        file: "assets/a.png.license.json",
        read: |t, f| {
            AssetRecord::parse(t, f)
                .map(|_| ())
                .map_err(|e| e.to_string())
        },
        good: r#"{"gamecraft_asset_record": 1, "license": "CC0-1.0", "author": "X",
            "source_url": "https://example.test/a.png"}"#,
        card: &[],
        known: "author",
        named: "license.json",
    },
];

/// The files the project opens as a whole: the path in the pack, a good file (for one the
/// project writes itself: `None`, and the project's own file is the good one), where a card of
/// it is, and a field that card has.
const WHOLE: &[(&str, Option<&str>, &[&str], &str)] = &[
    (
        "prefabs/crate.json",
        Some(r#"{"gamecraft_prefab": 1, "id": "crate", "name": "Crate"}"#),
        &[],
        "name",
    ),
    (
        "worlds/w/layers/main.json",
        Some(r#"{"gamecraft_layer": 1, "entities": [{"id": "a", "name": "A"}]}"#),
        &["entities", "0"],
        "name",
    ),
    (
        "worlds/w/terrain/edits.json",
        None,
        &["edits", "0"],
        "radius_m",
    ),
    (
        "graphs/m.json",
        Some(
            r#"{"gamecraft_graph": 1, "id": "m", "name": "M", "start": "a",
                "states": [{"id": "a", "clip": "c"}],
            "transitions": []}"#,
        ),
        &["states", "0"],
        "clip",
    ),
];

/// A world with sculpted ground, as a project of one pack: its `terrain/edits.json` holds one
/// edit the engine wrote.
fn sculpted() -> PackSource {
    use gamecraft_world::{Terrain, TerrainEdit, TerrainSource};
    let mut world = gamecraft_world::World::new("w", 4);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed: 4,
            relief_m: 10.0,
            feature_m: 50.0,
            octaves: 3,
            roughness: 0.5,
        },
        edits: vec![TerrainEdit::Raise {
            center: [0.0, 0.0],
            radius_m: 5.0,
            strength_m: 2.0,
            falloff: 0.5,
        }]
        .into(),
        ..Default::default()
    });
    let (_, saving) = Project::create("tiny", "Tiny", "w", &world).unwrap();
    crate::common::pack_of("tiny", &saving.plan)
}

#[test]
fn every_card_reader_of_a_pack_refuses_an_unknown_field_naming_the_card() {
    for reader in DIRECT {
        let Reader {
            file,
            read,
            good,
            card,
            known,
            named,
        } = reader;
        // The good file reads.
        read(good, file).unwrap_or_else(|e| panic!("{file}: {e}"));
        // A card with a field it does not have is refused, naming the place.
        let bad = with(card, "bogus", json!(1), good);
        let error = read(&bad, file).unwrap_err();
        for needle in [*file, "bogus", *known, *named] {
            assert!(
                error.contains(needle),
                "{file}: `{error}` does not say `{needle}`"
            );
        }
        // The file itself too: a key it does not have is refused as a card's is.
        let bad = with(&[], "bogus", json!(1), good);
        let error = read(&bad, file).unwrap_err();
        assert!(
            error.contains(file) && error.contains("bogus"),
            "{file}: `{error}`"
        );
    }
    // The readers the project opens as a whole: the project does not open, and the sentence
    // names the file in the pack, the field and a field the card has.
    for (path, good, card, known) in WHOLE {
        let mut source = match good {
            Some(good) => tiny(&[(path, good)]),
            None => sculpted(),
        };
        Project::load("tiny", &packs(vec![("tiny", source.clone())]), None)
            .unwrap_or_else(|e| panic!("{path}: {e}"));
        let good = source.files[*path].clone();
        let bad = with(card, "bogus", json!(1), &good);
        source.files.insert((*path).to_owned(), bad);
        let error = load_err(&source);
        for needle in [
            format!("tiny/{path}"),
            "bogus".to_owned(),
            (*known).to_owned(),
        ] {
            assert!(
                error.contains(&needle),
                "{path}: `{error}` does not say `{needle}`"
            );
        }
    }
}
