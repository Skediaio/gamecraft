//! The fonts a pack gives its interface (`docs/design/ui.md`, *Fonts*): the structural check
//! of a font file on a real font, the fonts a manifest names resolved to their files at the
//! open of a project, the errors that name the pack and the file, and the fonts of a chain
//! of packs.

use crate::common;

use common::{pack, packs};
use gamecraft_project::{Manifest, Project, ProjectError, fonts};
use gamecraft_world::World;
use serde_json::Value;
use std::collections::BTreeMap;

/// A real font of the repository (the Skyllop example's, CC0): Aileron by Sora Sagano.
const AILERON: &[u8] =
    include_bytes!("../../../../examples/skyllop/project/assets/fonts/aileron-regular.ttf");
const AILERON_BOLD: &[u8] =
    include_bytes!("../../../../examples/skyllop/project/assets/fonts/aileron-bold.ttf");

const WORLD: &str = r#"{"gamecraft_world": 1}"#;
const RECORD: &str =
    r#"{"license": "CC0-1.0", "author": "A", "source_url": "https://example.invalid/f"}"#;

fn manifest(fonts: Value) -> String {
    let mut m: Value = serde_json::from_str(
        r#"{"gamecraft_pack": 1, "id": "game", "worlds": ["w"], "fonts": {}}"#,
    )
    .unwrap();
    m["fonts"] = fonts;
    m.to_string()
}

/// A pack `game` with the font files `fonts` (the id, the extension and the bytes) on disk,
/// their records, and the manifest `text`.
fn with_fonts(text: &str, fonts: &[(&str, &str, &[u8])]) -> gamecraft_project::PackSource {
    let mut files: Vec<(String, String)> = vec![
        ("pack.json".to_string(), text.to_string()),
        ("worlds/w/world.json".to_string(), WORLD.to_string()),
    ];
    let mut p = pack("game", &[]);
    for (id, extension, bytes) in fonts {
        let path = format!("assets/fonts/{id}.{extension}");
        p.assets.insert(path.clone(), bytes.len() as u64);
        p.binary.insert(path.clone(), bytes.to_vec());
        let record = format!("{path}.license.json");
        p.assets.insert(record.clone(), RECORD.len() as u64);
        files.push((record, RECORD.to_string()));
    }
    p.files = files.into_iter().collect();
    p
}

fn load(p: gamecraft_project::PackSource) -> Result<(Project, World), ProjectError> {
    Project::load("game", &packs(vec![("game", p)]), None)
}

fn opens(p: gamecraft_project::PackSource) -> Project {
    load(p)
        .unwrap_or_else(|e| panic!("the project does not open: {e}"))
        .0
}

#[test]
fn a_real_font_passes_the_check_and_says_what_it_is() {
    let regular = fonts::check(AILERON).unwrap();
    assert_eq!(
        regular,
        fonts::FontInfo {
            units_per_em: 1000,
            glyphs: 340,
            characters: 337,
            outlines: fonts::Outlines::Truetype,
            tables: 15,
        }
    );
    let bold = fonts::check(AILERON_BOLD).unwrap();
    assert_eq!(bold.outlines, fonts::Outlines::Truetype);
    assert_eq!(
        (bold.units_per_em, bold.glyphs, bold.characters),
        (1000, 340, 337)
    );
}

#[test]
fn a_pack_names_its_fonts_by_id_and_they_resolve_to_their_files() {
    let p = with_fonts(
        &manifest(serde_json::json!({
            "body": "round",
            "title": "round-bold"
        })),
        &[
            ("round", "ttf", AILERON),
            ("round-bold", "ttf", AILERON_BOLD),
        ],
    );
    let project = opens(p);
    let fonts = project.fonts().unwrap();
    assert_eq!(fonts.body.id, "round");
    assert_eq!(fonts.body.path, "fonts/round.ttf");
    assert_eq!(fonts.body.asset.bytes as usize, AILERON.len());
    assert_eq!(fonts.body.info.glyphs, 340);
    assert_eq!(fonts.title.as_ref().unwrap().id, "round-bold");
    assert_eq!(fonts.title_or_body().path, "fonts/round-bold.ttf");
    assert_eq!(fonts.body.asset.record.license.id(), "CC0-1.0");
    // Every font file of the packs is an asset of the project, with its record.
    let assets = project.font_assets();
    assert_eq!(assets.len(), 2);
    assert!(assets.iter().all(|a| a.pack == "game" && a.asset.is_font()));
    // `project.info` lists them with their licence and their use.
    let world = World::new("w", 0);
    let info = project.info(&world).unwrap();
    let listed = info["fonts"].as_array().unwrap();
    assert_eq!(listed.len(), 2, "{info}");
    let by_path: BTreeMap<&str, &Value> = listed
        .iter()
        .map(|f| (f["path"].as_str().unwrap(), f))
        .collect();
    assert_eq!(by_path["fonts/round.ttf"]["use"], "body");
    assert_eq!(by_path["fonts/round.ttf"]["license"], "CC0-1.0");
    assert_eq!(by_path["fonts/round.ttf"]["pack"], "game");
    assert_eq!(by_path["fonts/round.ttf"]["author"], "A");
    assert_eq!(by_path["fonts/round.ttf"]["bytes"], AILERON.len() as u64);
    assert_eq!(by_path["fonts/round-bold.ttf"]["use"], "title");
}

#[test]
fn a_title_font_may_be_the_body_s() {
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round", "title": "round"})),
        &[("round", "ttf", AILERON)],
    );
    let fonts = opens(p).fonts().unwrap().clone();
    assert!(fonts.title.is_none());
    assert_eq!(fonts.title_or_body().id, "round");
    // Only a body: the same.
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    let project = opens(p);
    assert!(project.fonts().unwrap().title.is_none());
    let world = World::new("w", 0);
    let info = project.info(&world).unwrap();
    assert_eq!(info["fonts"][0]["use"], "body");
}

#[test]
fn a_pack_without_fonts_and_a_manifest_without_the_key() {
    let p = with_fonts(
        r#"{"gamecraft_pack": 1, "id": "game", "worlds": ["w"]}"#,
        &[("round", "ttf", AILERON)],
    );
    let project = opens(p);
    assert!(project.fonts().is_none());
    // The font file is still an asset, listed as one nobody uses.
    assert_eq!(project.font_assets().len(), 1);
    let world = World::new("w", 0);
    let info = project.info(&world).unwrap();
    assert_eq!(info["fonts"].as_array().unwrap().len(), 1);
    assert_eq!(info["fonts"][0]["use"], Value::Null);
    // The manifest round-trips without the key.
    let m: Manifest = serde_json::from_str(r#"{"gamecraft_pack": 1, "id": "game"}"#).unwrap();
    assert!(m.fonts.is_none());
    assert!(!m.to_text().unwrap().contains("fonts"));
}

#[test]
fn a_font_that_is_missing_is_an_error_naming_the_pack_and_what_it_has() {
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("square", "ttf", AILERON)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/pack.json"), "{e}");
    assert!(
        e.contains("no file under assets/fonts/ is named \"round\""),
        "{e}"
    );
    assert!(e.contains("the pack has `square`"), "{e}");
    // Nothing at all.
    let p = with_fonts(&manifest(serde_json::json!({"body": "round"})), &[]);
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("\"round\""), "{e}");
    assert!(!e.contains("the pack has"), "{e}");
    // The title's font, missing.
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round", "title": "square"})),
        &[("round", "ttf", AILERON)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("is named \"square\""), "{e}");
}

#[test]
fn two_files_of_one_id_are_refused() {
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON), ("round", "otf", AILERON_BOLD)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/pack.json"), "{e}");
    assert!(
        e.contains("\"round\" names two files, `fonts/round.otf` and `fonts/round.ttf`"),
        "{e}"
    );
}

#[test]
fn a_font_over_the_cap_is_refused_naming_the_file() {
    let mut p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    let size = fonts::MAX_FONT_BYTES + 1;
    p.assets.insert("assets/fonts/round.ttf".into(), size);
    p.binary.remove("assets/fonts/round.ttf");
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/assets/fonts/round.ttf"), "{e}");
    assert!(e.contains(&format!("is {} KB", size / 1024)), "{e}");
    assert!(
        e.contains(&format!("at most {} KB", fonts::MAX_FONT_BYTES / 1024)),
        "{e}"
    );
    // Under the cap by one byte: read and checked.
    let mut p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    p.assets
        .insert("assets/fonts/round.ttf".into(), fonts::MAX_FONT_BYTES);
    assert!(load(p).is_ok());
}

#[test]
fn a_font_whose_bytes_were_not_read_is_refused_naming_the_file() {
    let mut p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    p.binary.clear();
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/assets/fonts/round.ttf"), "{e}");
    assert!(e.contains("was not read"), "{e}");
}

#[test]
fn a_file_that_is_no_font_is_refused_naming_the_file_and_what_it_is() {
    let png: &[u8] = &[
        0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", png)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/assets/fonts/round.ttf"), "{e}");
    assert!(e.contains("is not a TrueType or OpenType font"), "{e}");
    // Cut short.
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", &AILERON[..40])],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/assets/fonts/round.ttf"), "{e}");
    // Its directory names a table that is not there any more (or ends before it: cut short).
    assert!(e.contains("table `") || e.contains("cut short"), "{e}");
}

#[test]
fn a_font_without_a_record_is_refused_by_the_asset_gate() {
    let mut p = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    p.files.remove("assets/fonts/round.ttf.license.json");
    p.assets.remove("assets/fonts/round.ttf.license.json");
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("assets/fonts/round.ttf"), "{e}");
    assert!(e.to_lowercase().contains("record"), "{e}");
}

#[test]
fn an_id_that_is_not_a_plain_name_is_refused_naming_the_field() {
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round.ttf"})),
        &[("round", "ttf", AILERON)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("game/pack.json"), "{e}");
    assert!(e.contains("fonts.body is \"round.ttf\""), "{e}");
    let p = with_fonts(
        &manifest(serde_json::json!({"body": "round", "title": "../x"})),
        &[("round", "ttf", AILERON)],
    );
    let e = load(p).unwrap_err().to_string();
    assert!(e.contains("fonts.title is \"../x\""), "{e}");
}

#[test]
fn the_last_pack_in_load_order_names_the_fonts() {
    // The game names a body; a mod names another, with a title: the mod's replace the game's.
    let game = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    let mod_manifest: Value = serde_json::from_str(
        r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}],
           "fonts": {"body": "square", "title": "square-bold"}}"#,
    )
    .unwrap();
    let mut m = with_fonts(
        &mod_manifest.to_string(),
        &[
            ("square", "ttf", AILERON_BOLD),
            ("square-bold", "ttf", AILERON),
        ],
    );
    m.location = "mod".into();
    let p = Project::load("mod", &packs(vec![("game", game), ("mod", m)]), None)
        .unwrap()
        .0;
    let fonts = p.fonts().unwrap();
    assert_eq!(fonts.body.id, "square");
    assert_eq!(fonts.title.as_ref().unwrap().id, "square-bold");
    // Both packs' font files are assets of the project, each from its own pack.
    let assets = p.font_assets();
    assert_eq!(assets.len(), 3, "{assets:?}");
    assert!(
        assets
            .iter()
            .any(|a| a.asset.path == "fonts/round.ttf" && a.pack == "game")
    );
    assert!(
        assets
            .iter()
            .any(|a| a.asset.path == "fonts/square.ttf" && a.pack == "mod")
    );
    // A mod without fonts leaves the game's.
    let game = with_fonts(
        &manifest(serde_json::json!({"body": "round"})),
        &[("round", "ttf", AILERON)],
    );
    let plain: Value =
        serde_json::from_str(r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#)
            .unwrap();
    let mut m = with_fonts(&plain.to_string(), &[]);
    m.location = "mod".into();
    let p = Project::load("mod", &packs(vec![("game", game), ("mod", m)]), None)
        .unwrap()
        .0;
    assert_eq!(p.fonts().unwrap().body.id, "round");
}

#[test]
fn the_skyllop_example_names_fonts_it_has_with_records() {
    // The example that uses the feature (the brief's): its manifest's fonts are on disk, under
    // the cap, with a record each that the repository's licence gate accepts.
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skyllop/project");
    let text = std::fs::read_to_string(dir.join("pack.json")).unwrap();
    let m: Manifest = serde_json::from_str(&text).unwrap();
    let fonts = m.fonts.as_ref().expect("the example names fonts");
    assert_eq!(fonts.body, "aileron-regular");
    assert_eq!(fonts.title.as_deref(), Some("aileron-bold"));
    for id in fonts.ids() {
        let path = dir.join("assets/fonts").join(format!("{id}.ttf"));
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() as u64 <= fonts::MAX_FONT_BYTES);
        fonts::check(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let record: Value = serde_json::from_str(
            &std::fs::read_to_string(
                dir.join("assets/fonts")
                    .join(format!("{id}.ttf.license.json")),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(record["license"], "CC0-1.0", "{record}");
        assert_eq!(record["author"], "Sora Sagano", "{record}");
        assert!(
            record["source_url"]
                .as_str()
                .unwrap()
                .starts_with("https://"),
            "{record}"
        );
        assert!(!record["title"].as_str().unwrap().is_empty());
    }
}
