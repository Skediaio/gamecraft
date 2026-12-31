//! Assets of packs: the licence gate, the credits, and reading the demo pack's generated models
//! (triangle counts and bounds), with every truncation of them an error and never a panic. The
//! texture store: a model refers to its textures by a relative URI, and each has a record. A
//! game's own assets may carry any licence (`decisions.md`, 2026-12-04); this repository's own
//! records are held to CC0, CC-BY and OFL by a test here.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{pack, packs};
use gamecraft_project::textures::pack_glb;
use gamecraft_project::{
    AssetRecord, License, MAX_LICENSE_ID_CHARS, PackSource, Project, RECORD_SUFFIX, check_assets,
    credits, inspect,
    model::{references, resolve_uri, split_glb},
};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const CRATE: &[u8] = include_bytes!("../../../../examples/assets-demo/assets/models/crate.glb");
const FENCE: &[u8] = include_bytes!("../../../../examples/assets-demo/assets/models/fence.glb");

const CC0: &str = r#"{"license": "CC0-1.0", "author": "The GameCraft project", "source_url": "https://example.org/crate", "title": "Wooden crate"}"#;
const CCBY: &str = r#"{"license": "CC-BY-4.0", "author": "Ada", "source_url": "https://example.org/fence", "title": "Fence", "changes": "Scaled to metres"}"#;

const MANIFEST: &str = r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo", "worlds": ["main"]}"#;
const WORLD: &str = r#"{"gamecraft_world": 1}"#;

/// A pack with the given asset files (path, size) and texts (records, .gltf documents). A
/// `.glb`'s JSON chunk is the crate's, as a host hands it over.
fn with_assets(assets: &[(&str, u64)], texts: &[(&str, &str)]) -> PackSource {
    let mut files = vec![("pack.json", MANIFEST), ("worlds/main/world.json", WORLD)];
    files.extend_from_slice(texts);
    let mut p = pack("demo", &files);
    let crate_json = String::from_utf8(split_glb(CRATE).unwrap().0.to_vec()).unwrap();
    for (path, _) in assets {
        if path.ends_with(".glb") && !texts.iter().any(|(t, _)| t == path) {
            p.files.insert((*path).to_string(), crate_json.clone());
        }
    }
    p.assets = assets
        .iter()
        .map(|(p, s)| ((*p).to_string(), *s))
        .chain(
            texts
                .iter()
                .filter(|(p, _)| p.starts_with("assets/"))
                .map(|(p, t)| ((*p).to_string(), t.len() as u64)),
        )
        .collect();
    p
}

fn load(p: PackSource) -> Result<Project, String> {
    Project::load("demo", &packs(vec![("demo", p)]), None)
        .map(|(p, _)| p)
        .map_err(|e| e.to_string())
}

#[test]
fn the_generated_models_read_with_their_triangles_and_bounds() {
    let none = |_: &str| None;
    let c = inspect(CRATE, &none).unwrap();
    assert_eq!(c.triangles, 12);
    assert_eq!((c.meshes, c.materials, c.images), (1, 1, 1));
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
    assert!(close(c.bounds.min, [-0.45, 0.0, -0.45]), "{c:?}");
    assert!(close(c.bounds.max, [0.45, 0.9, 0.45]), "{c:?}");
    let f = inspect(FENCE, &none).unwrap();
    assert_eq!(f.triangles, 48);
    assert!(close(f.bounds.min, [-1.0, 0.0, -0.05]), "{f:?}");
    assert!(close(f.bounds.max, [1.0, 1.0, 0.05]), "{f:?}");
}

#[test]
fn a_broken_model_is_an_error_never_a_panic() {
    let none = |_: &str| None;
    for model in [CRATE, FENCE] {
        for cut in 0..model.len() {
            let _ = inspect(&model[..cut], &none);
        }
        // Flipped bytes everywhere in the header and JSON.
        for at in 0..model.len().min(2048) {
            let mut bad = model.to_vec();
            bad[at] ^= 0x5A;
            let _ = inspect(&bad, &none);
        }
    }
    assert!(inspect(&CRATE[..CRATE.len() / 2], &none).is_err());
    assert!(inspect(b"not a model", &none).is_err());
}

#[test]
fn a_gltf_reads_its_buffer_from_beside_it() {
    // The crate's JSON with its binary chunk as a file of its own.
    let json_len = u32::from_le_bytes(CRATE[12..16].try_into().unwrap()) as usize;
    let mut json: serde_json::Value = serde_json::from_slice(&CRATE[20..20 + json_len]).unwrap();
    let bin_start = 20 + json_len + 8;
    let bin = CRATE[bin_start..].to_vec();
    json["buffers"][0]["uri"] = "crate%20data.bin".into();
    let text = serde_json::to_vec(&json).unwrap();
    assert_eq!(
        references(&text).unwrap(),
        vec!["crate data.bin".to_string()]
    );
    let found = |p: &str| (p == "crate data.bin").then(|| bin.clone());
    assert_eq!(inspect(&text, &found).unwrap().triangles, 12);
    let e = inspect(&text, &|_: &str| None).unwrap_err();
    assert!(e.contains("crate data.bin") && e.contains("missing"), "{e}");
    // `..` is read and resolved against the model's folder: out of assets/ is refused there.
    json["buffers"][0]["uri"] = "../outside.bin".into();
    let refs = references(&serde_json::to_vec(&json).unwrap()).unwrap();
    assert_eq!(refs, ["../outside.bin"]);
    assert!(resolve_uri("", &refs[0]).is_err());
    assert_eq!(
        resolve_uri("models/", "../outside.bin").unwrap(),
        "outside.bin"
    );
}

#[test]
fn the_licence_gate() {
    let size = CRATE.len() as u64;
    // A model with its record loads, with the record.
    let p = load(with_assets(
        &[("assets/models/crate.glb", size)],
        &[("assets/models/crate.glb.license.json", CC0)],
    ))
    .unwrap();
    let a = &p.assets()["models/crate.glb"];
    assert_eq!(a.pack, "demo");
    assert_eq!(a.asset.record.license, License::Cc0);
    assert_eq!(a.asset.bytes, size);
    // No record.
    let e = load(with_assets(&[("assets/models/crate.glb", size)], &[])).unwrap_err();
    assert!(
        e.contains("assets/models/crate.glb") && e.contains("has no licence record"),
        "{e}"
    );
    // A licence that is not an id (a licence id has no space).
    let spacey = CC0.replace("CC0-1.0", "CC BY 4.0");
    let e = load(with_assets(
        &[("assets/models/crate.glb", size)],
        &[("assets/models/crate.glb.license.json", &spacey)],
    ))
    .unwrap_err();
    assert!(
        e.contains("crate.glb.license.json") && e.contains("`license`") && e.contains("SPDX"),
        "{e}"
    );
    // A record for another file.
    let e = load(with_assets(
        &[("assets/models/crate.glb", size)],
        &[
            ("assets/models/crate.glb.license.json", CC0),
            ("assets/models/barrel.glb.license.json", CC0),
        ],
    ))
    .unwrap_err();
    assert!(
        e.contains("barrel.glb.license.json") && e.contains("does not exist"),
        "{e}"
    );
    // A record without an author.
    let e = load(with_assets(
        &[("assets/models/crate.glb", size)],
        &[(
            "assets/models/crate.glb.license.json",
            r#"{"license": "CC0-1.0", "author": " ", "source_url": "x"}"#,
        )],
    ))
    .unwrap_err();
    assert!(e.contains("author"), "{e}");
    // A stray texture without a record, and a file name that is not a plain path.
    let e = load(with_assets(&[("assets/wood.png", 10)], &[])).unwrap_err();
    assert!(
        e.contains("wood.png") && e.contains("licence record"),
        "{e}"
    );
    let e = load(with_assets(&[("assets/my crate.glb", 10)], &[])).unwrap_err();
    assert!(e.contains("not a plain asset path"), "{e}");
}

/// The record of an asset made by Studio, under `license`, found at `source`.
fn any_record(license: &str, source: &str) -> String {
    serde_json::json!({
        "license": license, "author": "Studio", "source_url": source, "title": "Soldier"
    })
    .to_string()
}

/// The licence of the asset `path` of the loaded project, as its record writes it.
fn license_of(project: &Project, path: &str) -> String {
    project.assets()[path].asset.record.license.id().to_string()
}

#[test]
fn a_game_s_own_assets_may_carry_any_licence() {
    // An SPDX id the engine does not know, a licence of the game's own, proprietary art and a
    // non-free Creative Commons one: the pack loads, and each record keeps the id it was given.
    let source = with_assets(
        &[
            ("assets/a.glb", 1),
            ("assets/b.glb", 1),
            ("assets/c.glb", 1),
            ("assets/d.glb", 1),
            ("assets/e.glb", 1),
        ],
        &[
            (
                "assets/a.glb.license.json",
                &any_record("MIT", "https://example.org/a"),
            ),
            (
                "assets/b.glb.license.json",
                &any_record("LicenseRef-Studio-1", "https://example.org/studio-1"),
            ),
            // Proprietary art was made or bought: it may have no public source.
            ("assets/c.glb.license.json", &any_record("proprietary", "")),
            (
                "assets/d.glb.license.json",
                &any_record("CC-BY-NC-4.0", "https://example.org/nc"),
            ),
            ("assets/e.glb.license.json", CCBY),
        ],
    );
    let p = load(source).unwrap();
    assert_eq!(license_of(&p, "a.glb"), "MIT");
    assert_eq!(license_of(&p, "b.glb"), "LicenseRef-Studio-1");
    assert_eq!(license_of(&p, "c.glb"), "proprietary");
    assert_eq!(license_of(&p, "d.glb"), "CC-BY-NC-4.0");
    assert_eq!(license_of(&p, "e.glb"), "CC-BY-4.0");
    // The engine writes a credit line for the licences it knows only: here the CC-BY asset's.
    assert_eq!(
        credits(p.assets().values().map(|a| &a.asset)),
        "\"Fence\" by Ada, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), from \
         https://example.org/fence. Changes: Scaled to metres.\n"
    );
    for (path, id) in [
        ("a.glb", "MIT"),
        ("b.glb", "LicenseRef-Studio-1"),
        ("c.glb", "proprietary"),
        ("d.glb", "CC-BY-NC-4.0"),
    ] {
        let record = &p.assets()[path].asset.record;
        assert!(!record.license.needs_attribution(), "{id}");
        // The record as a file keeps the id as it was written.
        assert!(
            record.to_text().contains(&format!("\"license\": \"{id}\"")),
            "{id}"
        );
    }
    // Any other licence still names where the asset came from; the author is always named.
    let e = load(with_assets(
        &[("assets/a.glb", 1)],
        &[("assets/a.glb.license.json", &any_record("MIT", ""))],
    ))
    .unwrap_err();
    assert!(e.contains("source_url") && e.contains("proprietary"), "{e}");
    let e = load(with_assets(
        &[("assets/c.glb", 1)],
        &[(
            "assets/c.glb.license.json",
            r#"{"license": "proprietary", "author": " ", "source_url": ""}"#,
        )],
    ))
    .unwrap_err();
    assert!(e.contains("author"), "{e}");
}

#[test]
fn a_malformed_licence_id_names_the_file_and_the_field() {
    // Not an id: empty, blank, with a space or another character outside SPDX's set, a
    // `LicenseRef-` with nothing after it, too long.
    let long = "L".repeat(200);
    for bad in [
        "",
        "   ",
        "MIT License",
        "CC-BY 4.0",
        "LicenseRef-",
        "LicenseRef- Studio",
        "-MIT",
        "+MIT",
        "MIT;DROP",
        "MIT/x",
        "MIT\n",
        " Licence",
        "Licence\u{e9}e",
        long.as_str(),
    ] {
        let text =
            serde_json::json!({"license": bad, "author": "Ada", "source_url": "x"}).to_string();
        let file = "demo/assets/models/crate.glb.license.json";
        let e = AssetRecord::parse(&text, file)
            .map_err(|e| e.to_string())
            .unwrap_err();
        assert!(
            e.contains(file)
                && e.contains("`license`")
                && e.contains("SPDX")
                && e.contains("proprietary"),
            "{bad:?}: {e}"
        );
        // Through the gate of a pack as well.
        let e = load(with_assets(
            &[("assets/models/crate.glb", CRATE.len() as u64)],
            &[("assets/models/crate.glb.license.json", &text)],
        ))
        .unwrap_err();
        assert!(
            e.contains("crate.glb.license.json") && e.contains("`license`"),
            "{bad:?}: {e}"
        );
    }
    // Plausible ids: the three the engine knows, others of the SPDX list (deprecated `+`
    // ones too), a reference of a game's own, and `proprietary`.
    for good in [
        "CC0-1.0",
        "CC-BY-4.0",
        "OFL-1.1",
        "MIT",
        "Apache-2.0",
        "GPL-3.0-only",
        "GPL-3.0+",
        "CC-BY-NC-SA-4.0",
        "0BSD",
        "CECILL-2.1",
        "Unicode-DFS-2016",
        "LicenseRef-Studio-1",
        "LicenseRef-scancode-ack-1.0",
        "proprietary",
    ] {
        assert_eq!(License::parse(good).unwrap().id(), good, "{good}");
    }
    // The maximum length is a boundary, not a guess.
    let limit = "L".repeat(MAX_LICENSE_ID_CHARS);
    assert!(License::parse(&limit).is_ok());
    assert!(License::parse(&format!("{limit}L")).is_err());
}

// ------------------------------------------------------ this repository's own records

/// The licences this repository's own assets may have (`AGENTS.md`, rule 15): CC0, CC-BY and,
/// for bitmap font images, OFL (that an OFL record is a font's is the gate's check when its
/// pack loads).
const REPOSITORY_LICENCES: [&str; 3] = ["CC0-1.0", "CC-BY-4.0", "OFL-1.1"];

/// Every licence record under `dir`, sorted by path: the folders a build makes are skipped and
/// links are not followed.
fn licence_records(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    const SKIP: [&str; 6] = [
        "target",
        "target-check",
        "node_modules",
        "dist",
        ".git",
        ".worktrees",
    ];
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            let skipped = path
                .file_name()
                .is_some_and(|name| SKIP.contains(&name.to_str().unwrap_or("")));
            if depth < 16 && !skipped {
                licence_records(&path, depth + 1, out);
            }
        } else if path.to_string_lossy().ends_with(RECORD_SUFFIX) {
            out.push(path);
        }
    }
}

/// Whether the record `text` of the file `shown` is one this repository may hold; the error
/// names the file, the field and the rule.
fn repository_record(text: &str, shown: &str) -> Result<(), String> {
    let record = AssetRecord::parse(text, shown).map_err(|e| e.to_string())?;
    let id = record.license.id();
    if REPOSITORY_LICENCES.contains(&id) {
        return Ok(());
    }
    Err(format!(
        "`{shown}`: `license` is {id:?}: this repository holds only CC0-1.0, CC-BY-4.0 and \
         OFL-1.1 (bitmap font images) assets (AGENTS.md, rule 15); a game's own packs may carry \
         any licence"
    ))
}

/// How many licence records `root` holds, and every one that is not allowed here, as sentences.
fn records_not_free(root: &Path) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    licence_records(root, 0, &mut found);
    found.sort();
    let wrong = found
        .iter()
        .filter_map(|path| {
            let shown = path
                .strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
                .replace('\\', "/");
            let text = fs::read_to_string(path).ok()?;
            repository_record(&text, &shown).err()
        })
        .collect();
    (found.len(), wrong)
}

/// A new, empty folder under the system's temporary one.
fn scratch(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let dir = std::env::temp_dir().join(format!(
        "gamecraft-project-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn this_repository_holds_only_free_assets() {
    // The checker, over a folder that holds a proprietary record, one under MIT, a record that
    // is not one and one under a build's folder: the first three are named with what is wrong,
    // in path order; the fourth is not read.
    let dir = scratch("repository-licences");
    let write = |relative: &str, text: &str| {
        let path = dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "examples/game/assets/models/b.glb.license.json",
        &any_record("proprietary", ""),
    );
    write(
        "examples/game/assets/models/c.glb.license.json",
        &any_record("MIT", "https://example.org/c"),
    );
    write(
        "examples/game/assets/textures/a.png.license.json",
        &any_record("CC0-1.0", "https://example.org/a"),
    );
    write("examples/zz-fixtures/d.png.license.json", "not json");
    write(
        "examples/target/e.glb.license.json",
        &any_record("proprietary", ""),
    );
    let (found, wrong) = records_not_free(&dir);
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(found, 4, "a build's folder is skipped");
    assert_eq!(wrong.len(), 3, "{}", wrong.join("\n"));
    assert!(
        wrong[0].contains("examples/game/assets/models/b.glb.license.json")
            && wrong[0].contains("\"proprietary\"")
            && wrong[0].contains("CC0-1.0"),
        "{}",
        wrong[0]
    );
    assert!(
        wrong[1].contains("models/c.glb.license.json") && wrong[1].contains("\"MIT\""),
        "{}",
        wrong[1]
    );
    assert!(
        wrong[2].contains("zz-fixtures/d.png.license.json") && wrong[2].contains("JSON"),
        "{}",
        wrong[2]
    );
    // The repository itself: every record under its root is read (the engine's, `examples/`
    // and the fixtures with records), and each is one of the three.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (found, wrong) = records_not_free(&root);
    assert!(
        found >= 26,
        "the records of examples/ were not found under {}: {found}",
        root.display()
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_gltf_s_files_are_covered_by_its_record() {
    let gltf = r#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "crate.bin", "byteLength": 4}], "images": [{"uri": "tex/wood.png"}]}"#;
    let source = with_assets(
        &[("assets/m/crate.bin", 4), ("assets/m/tex/wood.png", 100)],
        &[
            ("assets/m/crate.gltf", gltf),
            ("assets/m/crate.gltf.license.json", CCBY),
        ],
    );
    let assets = check_assets(&source).unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(
        assets[0].files,
        [
            "assets/m/crate.gltf",
            "assets/m/crate.bin",
            "assets/m/tex/wood.png"
        ]
    );
    assert_eq!(assets[0].bytes, gltf.len() as u64 + 104);
    // The image is missing.
    let source = with_assets(
        &[("assets/m/crate.bin", 4)],
        &[
            ("assets/m/crate.gltf", gltf),
            ("assets/m/crate.gltf.license.json", CCBY),
        ],
    );
    let e = check_assets(&source).unwrap_err().to_string();
    assert!(
        e.contains("tex/wood.png") && e.contains("does not exist"),
        "{e}"
    );
}

#[test]
fn a_later_pack_s_asset_replaces_an_earlier_one_s() {
    let size = CRATE.len() as u64;
    let base = {
        let mut p = with_assets(
            &[("assets/models/crate.glb", size)],
            &[("assets/models/crate.glb.license.json", CC0)],
        );
        p.files.insert(
            "pack.json".into(),
            r#"{"gamecraft_pack": 1, "id": "base", "name": "Base", "worlds": ["main"]}"#.into(),
        );
        p.location = "base".into();
        p
    };
    let mut modded = with_assets(
        &[("assets/models/crate.glb", 7)],
        &[("assets/models/crate.glb.license.json", CCBY)],
    );
    modded.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo", "depends": [{"id": "base"}]}"#
            .into(),
    );
    modded.files.remove("worlds/main/world.json");
    let (p, _) =
        Project::load("demo", &packs(vec![("base", base), ("demo", modded)]), None).unwrap();
    let a = &p.assets()["models/crate.glb"];
    assert_eq!((a.pack.as_str(), a.asset.bytes), ("demo", 7));
}

#[test]
fn the_assets_of_a_chain_of_packs_without_a_world() {
    // The same two packs as above, read for their assets alone: a world file inside the mod
    // takes the base pack's crate as the mod's (its file is the one that counts).
    let size = CRATE.len() as u64;
    let mut base = with_assets(
        &[("assets/models/crate.glb", size)],
        &[("assets/models/crate.glb.license.json", CC0)],
    );
    base.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack": 1, "id": "base", "name": "Base"}"#.into(),
    );
    base.files.remove("worlds/main/world.json");
    base.location = "base".into();
    let mut modded = with_assets(
        &[("assets/models/crate.glb", 7)],
        &[("assets/models/crate.glb.license.json", CCBY)],
    );
    modded.files.insert(
        "pack.json".into(),
        r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo", "depends": [{"id": "base"}]}"#
            .into(),
    );
    modded.files.remove("worlds/main/world.json");
    let sources = packs(vec![("base", base), ("demo", modded)]);
    let assets = gamecraft_project::pack_assets("demo", &sources).unwrap();
    assert_eq!(assets.len(), 1, "{assets:?}");
    let a = &assets["models/crate.glb"];
    assert_eq!((a.pack.as_str(), a.asset.bytes), ("demo", 7));
    assert_eq!(a.asset.record.license, License::CcBy);
    // From the base pack alone there is the base's crate; a root that is missing, a pack
    // without its manifest and a broken gate are errors that name what is wrong.
    let assets = gamecraft_project::pack_assets("base", &sources).unwrap();
    assert_eq!(assets["models/crate.glb"].asset.bytes, size);
    let e = gamecraft_project::pack_assets("nowhere", &sources)
        .unwrap_err()
        .to_string();
    assert!(e.contains("nowhere"), "{e}");
    let mut bare = pack("bare", &[]);
    bare.location = "bare".into();
    let e = gamecraft_project::pack_assets("bare", &packs(vec![("bare", bare)]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("bare/pack.json"), "{e}");
    let mut broken = with_assets(&[("assets/models/crate.glb", size)], &[]);
    broken.location = "broken".into();
    let e = gamecraft_project::pack_assets("demo", &packs(vec![("demo", broken)]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("has no licence record"), "{e}");
}

#[test]
fn the_languages_of_a_chain_of_packs_without_a_world_are_each_pack_s_in_load_order() {
    // A world file inside the mod finds the chain: the base's language files and the mod's,
    // each as that pack's tables, in load order (what a host layers over the engine's own).
    let mut base = pack(
        "base",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "base", "name": "Base"}"#,
            ),
            (
                "lang/en.json",
                r#"{"gamecraft_lang": 1, "lang": "en", "messages": {"pack.word": "Base"}}"#,
            ),
        ],
    );
    base.location = "base".into();
    let mut modded = pack(
        "demo",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo", "depends": [{"id": "base"}]}"#,
            ),
            (
                "lang/nl-BE.json",
                r#"{"gamecraft_lang": 1, "lang": "nl-BE", "messages": {"pack.word": "Woord"}}"#,
            ),
            (
                "lang/en.json",
                r#"{"gamecraft_lang": 1, "lang": "en", "messages": {"pack.word": "Mod"}}"#,
            ),
        ],
    );
    modded.location = "demo".into();
    let sources = packs(vec![("base", base), ("demo", modded)]);
    let layered = gamecraft_project::pack_layer("demo", &sources).unwrap();
    assert_eq!(layered.locale.len(), 2, "a layer a pack, the base first");
    assert_eq!(layered.locale[0]["en"]["pack.word"], "Base");
    assert_eq!(layered.locale[1]["nl-BE"]["pack.word"], "Woord");
    assert_eq!(layered.locale[1]["en"]["pack.word"], "Mod");
    // What an export writes beside a world file: the packs' texts layered, the mod's over the
    // base's.
    let tables = gamecraft_project::locale::packs_layered(&layered.locale);
    assert_eq!(tables["en"]["pack.word"], "Mod");
    assert_eq!(tables["nl-BE"]["pack.word"], "Woord");
    // The base alone: its own, and a pack without language files gives an empty layer.
    let layered = gamecraft_project::pack_layer("base", &sources).unwrap();
    assert_eq!(layered.locale.len(), 1);
    assert_eq!(layered.locale[0]["en"]["pack.word"], "Base");
    // A broken language file of a pack the chain reads is an error naming it.
    let mut broken = pack(
        "demo",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo"}"#,
            ),
            ("lang/en.json", "{"),
        ],
    );
    broken.location = "demo".into();
    let e = gamecraft_project::pack_layer("demo", &packs(vec![("demo", broken)]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("demo/lang/en.json"), "{e}");
}

#[test]
fn the_hud_profiles_and_the_menus_of_a_chain_of_packs_without_a_world_are_layered_by_id() {
    let profile = |id: &str, words: &str| {
        format!(
            r#"{{"gamecraft_hud": 1, "id": "{id}", "widgets": [{{"kind": "text", "anchor": "top", "size": 0.03, "format": "{words}"}}]}}"#
        )
    };
    let menu = |id: &str, title: &str| {
        format!(
            r#"{{"gamecraft_menu": 1, "id": "{id}", "screens": [{{"id": "{id}", "title": "{title}", "columns": [{{"items": [{{"kind": "button", "id": "quit", "text": {{"key": "menu.quit"}}, "act": {{"op": "quit"}}}}]}}]}}]}}"#
        )
    };
    let mut base = pack(
        "base",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "base", "name": "Base",
                    "hud": {"profiles": ["hud/plain.json", "hud/own.json"], "default": "plain"}}"#,
            ),
            ("hud/plain.json", &profile("plain", "BASE")),
            ("hud/own.json", &profile("own", "OWN")),
            ("menus/won.json", &menu("won", "Base won")),
            ("menus/lost.json", &menu("lost", "Base lost")),
        ],
    );
    base.location = "base".into();
    let mut modded = pack(
        "demo",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "demo", "name": "Demo", "depends": [{"id": "base"}],
                    "hud": {"profiles": ["hud/other-file.json"]}}"#,
            ),
            ("hud/other-file.json", &profile("plain", "MOD")),
            ("menus/won.json", &menu("won", "Mod won")),
        ],
    );
    modded.location = "demo".into();
    let sources = packs(vec![("base", base), ("demo", modded.clone())]);
    // A world file inside the mod finds the chain: the mod's profile and menu of an id stand
    // in for the base's, in their place, and the base's default stays.
    let layered = gamecraft_project::pack_layer("demo", &sources).unwrap();
    let profiles: Vec<(&str, Option<&str>)> = layered
        .hud
        .profiles
        .iter()
        .map(|e| (e.profile.id.as_str(), e.pack.as_deref()))
        .collect();
    assert_eq!(profiles, [("plain", Some("demo")), ("own", Some("base"))]);
    assert_eq!(layered.hud.default.as_deref(), Some("plain"));
    assert_eq!(
        layered.menus.get("won").unwrap().pack.as_deref(),
        Some("demo")
    );
    assert_eq!(
        layered.menus.get("lost").unwrap().pack.as_deref(),
        Some("base")
    );
    assert_eq!(
        layered.menus.get("pause").unwrap().pack,
        None,
        "the engine's own under them"
    );
    // A pack without any: the engine's menus, no profile.
    let bare = pack(
        "bare",
        &[(
            "pack.json",
            r#"{"gamecraft_pack": 1, "id": "bare", "name": "Bare"}"#,
        )],
    );
    let layered = gamecraft_project::pack_layer("bare", &packs(vec![("bare", bare)])).unwrap();
    assert!(layered.hud.profiles.is_empty() && layered.hud.default.is_none());
    assert_eq!(layered.menus, gamecraft_project::menu::Catalog::engine());
    // What is wrong is an error naming the file: a profile the manifest names that is not
    // there, a menu that does not parse, a default that is no profile.
    let mut missing = modded.clone();
    missing.files.remove("hud/other-file.json");
    let e = gamecraft_project::pack_layer(
        "demo",
        &packs(vec![("base", sources["base"].clone()), ("demo", missing)]),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("hud/other-file.json") && e.contains("missing"),
        "{e}"
    );
    // A broken menu file refuses nothing (2026-12-22): the menu before it stays, and is said.
    let mut broken = modded.clone();
    broken.files.insert("menus/won.json".into(), "{".into());
    let layered = gamecraft_project::pack_layer(
        "demo",
        &packs(vec![("base", sources["base"].clone()), ("demo", broken)]),
    )
    .unwrap();
    assert_eq!(
        layered.menus.get("won").unwrap().pack.as_deref(),
        Some("base")
    );
    assert!(
        layered.menus.problems[0].contains("demo/menus/won.json"),
        "{:?}",
        layered.menus.problems
    );
    let mut defaulted = pack(
        "solo",
        &[(
            "pack.json",
            r#"{"gamecraft_pack": 1, "id": "solo", "name": "Solo", "hud": {"profiles": [], "default": "nowhere"}}"#,
        )],
    );
    defaulted.location = "solo".into();
    let e = gamecraft_project::pack_layer("solo", &packs(vec![("solo", defaulted)]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("hud.default"), "{e}");
}

#[test]
fn credits_name_every_cc_by_asset() {
    let source = with_assets(
        &[("assets/a.glb", 1), ("assets/b.glb", 1)],
        &[
            ("assets/a.glb.license.json", CC0),
            ("assets/b.glb.license.json", CCBY),
        ],
    );
    let assets = check_assets(&source).unwrap();
    assert_eq!(
        credits(&assets),
        "\"Fence\" by Ada, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), from \
         https://example.org/fence. Changes: Scaled to metres.\n"
    );
    assert_eq!(credits(&assets[..1]), "");
    let r = AssetRecord::parse(CCBY, "x").unwrap();
    assert_eq!(AssetRecord::parse(&r.to_text(), "x").unwrap(), r);
}

// ------------------------------------------------------------------------ the texture store

/// The JSON chunk of the GLB `glb`, as text.
fn json_of(glb: &[u8]) -> &str {
    std::str::from_utf8(split_glb(glb).unwrap().0).unwrap()
}

/// A GLB of one textured triangle whose image is the file `uri` beside it, as a model refers
/// to the pack's texture store.
fn glb_referring(uri: &str) -> Vec<u8> {
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "images": [{"uri": uri}],
        "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}]
    });
    pack_glb(&serde_json::to_vec(&doc).unwrap(), None).unwrap()
}

#[test]
fn a_model_refers_to_a_texture_of_the_store_which_has_a_record_of_its_own() {
    let glb = glb_referring("../textures/0123456789abcdef.png");
    let source = with_assets(
        &[
            ("assets/models/a.glb", glb.len() as u64),
            ("assets/textures/0123456789abcdef.png", 100),
        ],
        &[
            ("assets/models/a.glb", json_of(&glb)),
            ("assets/models/a.glb.license.json", CC0),
            ("assets/textures/0123456789abcdef.png.license.json", CCBY),
        ],
    );
    let model_size = source.assets["assets/models/a.glb"];
    let assets = check_assets(&source).unwrap();
    assert_eq!(assets.len(), 2);
    let (model, texture) = (&assets[0], &assets[1]);
    assert_eq!(model.kind(), "model");
    assert_eq!(
        model.files,
        [
            "assets/models/a.glb",
            "assets/textures/0123456789abcdef.png"
        ]
    );
    // A texture is counted once, as its own asset's bytes.
    assert_eq!(model.bytes, model_size);
    assert_eq!(texture.bytes, 100);
    assert_eq!(texture.kind(), "texture");
    assert_eq!(texture.record.license, License::CcBy);
    assert_eq!(texture.files, ["assets/textures/0123456789abcdef.png"]);
    // The texture is credited once, whoever uses it.
    assert_eq!(
        credits(&assets),
        "\"Fence\" by Ada, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), from \
         https://example.org/fence. Changes: Scaled to metres.\n"
    );
    // A model at the top of assets/ names it without climbing.
    let top = with_assets(
        &[
            ("assets/a.glb", 1),
            ("assets/textures/0123456789abcdef.png", 100),
        ],
        &[
            (
                "assets/a.glb",
                json_of(&glb_referring("textures/0123456789abcdef.png")),
            ),
            ("assets/a.glb.license.json", CC0),
            ("assets/textures/0123456789abcdef.png.license.json", CC0),
        ],
    );
    assert_eq!(check_assets(&top).unwrap().len(), 2);
    // The texture is missing.
    let e = check_assets(&with_assets(
        &[("assets/models/a.glb", glb.len() as u64)],
        &[
            ("assets/models/a.glb", json_of(&glb)),
            ("assets/models/a.glb.license.json", CC0),
        ],
    ))
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("models/a.glb")
            && e.contains("assets/textures/0123456789abcdef.png")
            && e.contains("does not exist"),
        "{e}"
    );
    // The texture is there but has no record: a model's record does not cover it.
    let e = check_assets(&with_assets(
        &[
            ("assets/models/a.glb", glb.len() as u64),
            ("assets/textures/0123456789abcdef.png", 100),
        ],
        &[
            ("assets/models/a.glb", json_of(&glb)),
            ("assets/models/a.glb.license.json", CC0),
        ],
    ))
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("textures/0123456789abcdef.png")
            && e.contains("has no licence record")
            && e.contains("texture store"),
        "{e}"
    );
    // A record for a texture that is not there.
    let e = check_assets(&with_assets(
        &[],
        &[("assets/textures/0123456789abcdef.png.license.json", CC0)],
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains("which does not exist"), "{e}");
}

#[test]
fn a_model_may_not_refer_out_of_the_pack_s_assets() {
    for uri in ["../../x.png", "/x.png", "http://x/y.png", "a//b.png"] {
        let glb = glb_referring(uri);
        let e = load(with_assets(
            &[("assets/models/a.glb", 1)],
            &[
                ("assets/models/a.glb", json_of(&glb)),
                ("assets/models/a.glb.license.json", CC0),
            ],
        ))
        .unwrap_err();
        assert!(e.contains("models/a.glb") && e.contains(uri), "{uri}: {e}");
    }
    // A .glb whose JSON chunk the host did not hand over.
    let mut source = with_assets(
        &[("assets/models/crate.glb", CRATE.len() as u64)],
        &[("assets/models/crate.glb.license.json", CC0)],
    );
    source.files.remove("assets/models/crate.glb");
    let e = check_assets(&source).unwrap_err().to_string();
    assert!(e.contains("was not read") && e.contains("crate.glb"), "{e}");
    // A .glb that is not one.
    let mut source = with_assets(
        &[("assets/models/bad.glb", 4)],
        &[("assets/models/bad.glb.license.json", CC0)],
    );
    source
        .files
        .insert("assets/models/bad.glb".into(), "not json".into());
    let e = check_assets(&source).unwrap_err().to_string();
    assert!(e.contains("bad.glb") && e.contains("glTF"), "{e}");
}

#[test]
fn a_model_covers_only_the_files_in_its_own_folder() {
    // `models/a.gltf` refers to files beside it and above it.
    let gltf = r#"{"asset": {"version": "2.0"}, "buffers": [{"uri": "../shared/a.bin", "byteLength": 4}], "images": [{"uri": "tex/wood.png"}, {"uri": "../sounds/x.ogg"}]}"#;
    let files = [
        ("assets/models/a.gltf", 10),
        ("assets/models/tex/wood.png", 100),
        ("assets/shared/a.bin", 4),
        ("assets/sounds/x.ogg", 8),
    ];
    // Neither file outside the model's folder is covered by its record.
    let e = check_assets(&with_assets(
        &files,
        &[
            ("assets/models/a.gltf", gltf),
            ("assets/models/a.gltf.license.json", CCBY),
        ],
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains("has no licence record"), "{e}");
    assert!(
        e.contains("shared/a.bin") || e.contains("sounds/x.ogg"),
        "{e}"
    );
    // With records of their own they are assets; the one in the model's folder stays covered.
    let assets = check_assets(&with_assets(
        &files,
        &[
            ("assets/models/a.gltf", gltf),
            ("assets/models/a.gltf.license.json", CCBY),
            ("assets/shared/a.bin.license.json", CC0),
            ("assets/sounds/x.ogg.license.json", CC0),
        ],
    ))
    .unwrap();
    assert_eq!(assets.len(), 3, "{assets:?}");
    assert_eq!(assets[0].path, "models/a.gltf");
    assert_eq!(
        assets[0].files,
        [
            "assets/models/a.gltf",
            "assets/shared/a.bin",
            "assets/models/tex/wood.png",
            "assets/sounds/x.ogg"
        ]
    );
    assert_eq!(assets[1].path, "shared/a.bin");
    assert_eq!(assets[2].path, "sounds/x.ogg");
    // A model at the top of assets/ has every other folder as its folder.
    let top = with_assets(
        &[("assets/a.gltf", 10), ("assets/sounds/x.ogg", 8)],
        &[
            (
                "assets/a.gltf",
                r#"{"asset": {"version": "2.0"}, "images": [{"uri": "sounds/x.ogg"}]}"#,
            ),
            ("assets/a.gltf.license.json", CC0),
        ],
    );
    assert_eq!(check_assets(&top).unwrap().len(), 1);
}

/// An image under a font's licence is a font's: whatever other field of a component names it is
/// refused by its name, in an entity and in a prefab. Only a held view's `font` may.
#[test]
fn an_image_under_a_font_licence_is_refused_wherever_a_component_names_it() {
    use gamecraft_project::assets::check_font_uses;
    use gamecraft_world::{Component, EntityDraft, World};
    use serde_json::json;
    const OFL: &str = "digits.png";
    let mount = |view: serde_json::Value| json!([{"socket": "top", "asset": "sight.glb", "held_view": view}]);
    let overlay = mount(json!({"zoom": 2, "overlay": OFL}));
    let font = mount(json!({"zoom": 2, "font": {"image": OFL, "chars": "0123456789"}}));
    let needle = mount(
        json!({"zoom": 2, "needle": {"image": OFL, "centre": [0.5, 0.5],
        "radius": 0.1, "turns_with": "heading"}}),
    );
    let model = |mounts: &serde_json::Value| {
        json!({"type": "model", "asset": "a.glb",
        "attachments": mounts})
    };
    let slot = |mounts: &serde_json::Value| {
        json!({"type": "weapons", "slots": [{"name": "rifle",
        "launcher": {}, "model": "a.glb", "attachments": mounts}]})
    };
    let road = |more: serde_json::Value| {
        let mut road = json!({"type": "road", "points": [[0, 0], [10, 0]]});
        for (key, value) in more.as_object().unwrap() {
            road[key] = value.clone();
        }
        road
    };
    let cases = [
        (
            json!({"type": "decal", "image": OFL, "size_m": [1, 1]}),
            Some("decal.image"),
        ),
        (
            model(&overlay),
            Some("model.attachments[].held_view.overlay"),
        ),
        (
            model(&needle),
            Some("model.attachments[].held_view.needle.image"),
        ),
        (model(&font), None),
        (
            slot(&overlay),
            Some("weapons.slots[].attachments[].held_view.overlay"),
        ),
        (slot(&font), None),
        (
            road(json!({"material": {"base": OFL}})),
            Some("road.material.base"),
        ),
        (
            road(json!({"material": {"base": "a.png", "normal": OFL}})),
            Some("road.material.normal"),
        ),
        (
            road(json!({"flatten": {"shoulder_m": 2, "wall": {"above_m": 0.5,
                "material": {"base": OFL}}}})),
            Some("road.flatten.wall.material.base"),
        ),
        (
            road(json!({"markings": [{"kind": "arrow"}]})),
            Some("road.markings[].kind"),
        ),
        (
            json!({"type": "sprite", "sheet": "town", "size_m": [1, 1]}),
            Some("sprite.sheet"),
        ),
        (json!({"type": "item", "icon": OFL}), Some("item.icon")),
        // An item's view of its own is as a mount's: only its font may name a font's image.
        (
            json!({"type": "item", "held_view": {"zoom": 2, "overlay": OFL}}),
            Some("item.held_view.overlay"),
        ),
        (
            json!({"type": "item", "held_view": {"zoom": 2, "needle": {"image": OFL,
                "centre": [0.5, 0.5], "radius": 0.1, "turns_with": "heading"}}}),
            Some("item.held_view.needle.image"),
        ),
        (
            json!({"type": "item", "held_view": {"zoom": 2,
                "font": {"image": OFL, "chars": "0123456789"}}}),
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (component, field) in cases {
        let component: Component = serde_json::from_value(component).unwrap();
        for in_prefab in [false, true] {
            let mut world = World::new("fonts", 1);
            world.sheets.insert(
                "town".into(),
                serde_json::from_value(json!({"image": OFL, "grid": [1, 1]})).unwrap(),
            );
            world.set_marking_catalog(vec![
                serde_json::from_value(json!({"id": "arrow", "image": OFL, "width_m": 0.5}))
                    .unwrap(),
            ]);
            if in_prefab {
                let mut prefab: gamecraft_world::Prefab =
                    serde_json::from_value(json!({"id": "thing", "components": []})).unwrap();
                prefab.components.push(component.clone());
                world.prefabs.push(prefab);
            } else {
                world
                    .add_entity(EntityDraft {
                        name: "Thing".into(),
                        components: vec![component.clone()],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
            let got = check_font_uses(&world, |path| path == OFL).map_err(|e| e.to_string());
            let right = match (field, &got) {
                (None, Ok(())) => true,
                (Some(field), Err(why)) => why.contains(&format!("`{field}`")) && why.contains(OFL),
                _ => false,
            };
            if !right {
                wrong.push(format!("{field:?}, in a prefab: {in_prefab}: {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
