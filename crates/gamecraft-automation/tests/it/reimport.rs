//! `asset.reimport`: a pack from before the texture store (its models keep their own copies of
//! their images) is brought into it. Two models with the same image end up with one texture
//! file; the records are the model's; the document, the state hash and what the renderer is
//! handed stay right; a dry run writes nothing; a model without an image of its own is left
//! byte for byte; a hash collision is refused; an image file beside a `.gltf` goes once
//! nobody reads it; hostile parameters never panic.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::models::{glb_with_image, gltf_with_files};
use common::{TempDir, err, host_in, ok};
use gamecraft_automation::{Access, Host, Pictures, RenderRequest, Rendered};
use gamecraft_project::textures::{Imported, content_hash, texture_name};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Ada's record for every model the pack from before the store holds.
const RECORD: &str =
    r#"{"license": "CC-BY-4.0", "author": "Ada", "source_url": "https://example.org/models"}"#;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// The demo crate, a real model with 12 triangles and an embedded image.
fn demo_crate() -> Vec<u8> {
    fs::read(examples().join("assets-demo/assets/models/crate.glb")).unwrap()
}

/// The images of the two demo models: the crate's wood and the fence's.
fn demo_images() -> (Vec<u8>, Vec<u8>) {
    let models = examples().join("assets-demo/assets/models");
    let crate_ = fs::read(models.join("crate.glb")).unwrap();
    let fence = fs::read(models.join("fence.glb")).unwrap();
    (
        common::models::embedded_image(&crate_),
        common::models::embedded_image(&fence),
    )
}

/// A GLB with one grey triangle and no image at all, named `name`.
fn glb_plain(name: &str) -> Vec<u8> {
    let mut positions = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        positions.extend_from_slice(&f.to_le_bytes());
    }
    let mut indices = Vec::new();
    for i in [0u16, 1, 2] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    let mut bin = Vec::new();
    bin.extend_from_slice(&positions);
    bin.extend_from_slice(&indices);
    let doc = json!({
        "asset": {"version": "2.0"},
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": positions.len()},
            {"buffer": 0, "byteOffset": positions.len(), "byteLength": indices.len()}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "materials": [{
            "name": "wall",
            "pbrMetallicRoughness": {"baseColorFactor": [0.5, 0.5, 0.5, 1.0]}
        }],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
        "nodes": [{"mesh": 0, "name": name}],
        "scenes": [{"nodes": [0]}],
        "scene": 0,
        "buffers": [{"byteLength": bin.len()}]
    });
    common::models::glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// A new project `game` in a temporary folder (not opened again after files were put in it).
fn project(tag: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    (dir, h)
}

/// Puts a model of a pack from before the store into the project: `assets/models/<name>`
/// with its bytes and Ada's record beside it.
fn put(dir: &TempDir, name: &str, bytes: &[u8]) {
    let path = dir.path().join(format!("game/assets/models/{name}"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    fs::write(
        dir.path()
            .join(format!("game/assets/models/{name}.license.json")),
        RECORD,
    )
    .unwrap();
}

/// Writes a file of the pack's `assets/` (`inside`: its path there).
fn write(dir: &TempDir, inside: &str, bytes: &[u8]) {
    let path = dir.path().join(format!("game/assets/{inside}"));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
}

/// Every file under a folder, its path below it and its bytes.
fn walk(folder: &Path, prefix: &str) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return out;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let inside = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            out.extend(walk(&path, &inside));
        } else {
            out.insert(inside, fs::read(&path).unwrap());
        }
    }
    out
}

/// Every file under the project's `assets/`: its path inside `assets/` and its bytes.
fn assets(dir: &TempDir) -> BTreeMap<String, Vec<u8>> {
    walk(&dir.path().join("game/assets"), "")
}

/// The files of a pack's texture store (`<assets>/textures/`), without the records, sorted.
fn textures_in(assets: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(assets.join("textures"))
        .map(|entries| {
            entries
                .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
                .filter(|n| !n.ends_with(".license.json"))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The files of the project's texture store, without the records, sorted.
fn textures(dir: &TempDir) -> Vec<String> {
    textures_in(&dir.path().join("game/assets"))
}

/// A file of the project's `assets/`.
fn read(dir: &TempDir, inside: &str) -> Vec<u8> {
    fs::read(dir.path().join(format!("game/assets/{inside}"))).unwrap()
}

/// The paths of a command's `models` rows.
fn paths(done: &Value) -> Vec<&str> {
    done["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["path"].as_str().unwrap())
        .collect()
}

/// Remembers which asset files it was handed.
struct Keeper {
    given: Rc<RefCell<Vec<(String, usize)>>>,
}

impl Pictures for Keeper {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Ok(Rendered {
            png: common::PNG_1X1.to_vec(),
            info: Value::Null,
        })
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.given
            .borrow_mut()
            .push((path.to_string(), bytes.len()));
    }
}

/// Steps the running simulation `ticks` ticks; the state hash after.
fn step(h: &mut Host, ticks: u64) -> String {
    let state = ok(h, "sim.step", json!({"ticks": ticks}));
    state["hash"].as_str().unwrap().to_string()
}

/// The same pack from before the store in two projects: the crate, and two models that embed
/// the same wood; flat ground, the crate solid at z = -3, the two models shown, Walker at the
/// origin walking towards it (yaw 0 walks along -z), the simulation started.
fn two_packs(tag: &str) -> [(TempDir, Host); 2] {
    let (wood, _) = demo_images();
    let crate_ = demo_crate();
    let mut out = Vec::new();
    for i in 0..2 {
        let (dir, mut h) = project(&format!("{tag}-{i}"));
        put(&dir, "crate.glb", &crate_);
        put(&dir, "a.glb", &glb_with_image(&wood, "a"));
        put(&dir, "b.glb", &glb_with_image(&wood, "b"));
        ok(&mut h, "project.open", json!({"path": "game"}));
        ok(
            &mut h,
            "terrain.set",
            json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
        );
        ok(
            &mut h,
            "entity.add",
            json!({"name": "Crate", "at": [0, -3], "components": [
                {"type": "model", "asset": "models/crate.glb", "solid": true}]}),
        );
        for (j, m) in ["a", "b"].iter().enumerate() {
            ok(
                &mut h,
                "entity.add",
                json!({"name": m.to_uppercase(), "position": [2 + j * 2, 0, 0],
                       "components": [{"type": "model", "asset": format!("models/{m}.glb")}]}),
            );
        }
        ok(
            &mut h,
            "entity.add",
            json!({"name": "Walker", "at": [0, 0], "components": [{"type": "character"}]}),
        );
        ok(&mut h, "sim.start", json!({}));
        ok(
            &mut h,
            "sim.input",
            json!({"entity": "Walker", "forward": 1, "yaw_deg": 0}),
        );
        out.push((dir, h));
    }
    [out.remove(0), out.remove(0)]
}

#[test]
fn a_pack_from_before_the_store_shares_its_images_and_keeps_its_document_and_hash() {
    let (wood, _) = demo_images();
    let [(dir, mut h), (_other, mut control)] = two_packs("reimport-shared");
    let name = texture_name(content_hash(&wood), "png");
    let texture = format!("textures/{name}");
    let record = format!("assets/{texture}.license.json");
    // A second of play in both worlds gives one hash; then only one pack is reimported, while
    // it plays, and the two settle on the same hash again.
    assert_eq!(step(&mut h, 60), step(&mut control, 60));
    let before = ok(&mut h, "world.inspect", json!({}));
    let done = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(done["dry_run"], false, "{done}");
    assert_eq!(done["pack"], "game");
    assert_eq!(
        paths(&done),
        ["models/a.glb", "models/b.glb", "models/crate.glb"]
    );
    let models = done["models"].as_array().unwrap();
    assert!(
        models
            .iter()
            .all(|m| m["changed"] == true && m["reason"].is_null()),
        "{done}"
    );
    // One texture, stored once; the three rewritten models; nothing removed.
    assert_eq!(
        done["textures"],
        json!([{"path": texture, "bytes": wood.len(), "stored": true, "record": record}]),
        "{done}"
    );
    assert_eq!(
        done["files"],
        json!([
            format!("assets/{texture}"),
            record,
            "assets/models/a.glb",
            "assets/models/b.glb",
            "assets/models/crate.glb"
        ]),
        "{done}"
    );
    assert_eq!(
        models[0]["files"],
        json!([format!("assets/{texture}"), record, "assets/models/a.glb"])
    );
    assert_eq!(models[1]["files"], json!(["assets/models/b.glb"]));
    assert_eq!(models[2]["files"], json!(["assets/models/crate.glb"]));
    assert_eq!(done["removed"], json!([]), "{done}");
    let saved = done["bytes_saved"].as_i64().unwrap();
    assert!(
        saved > 2 * wood.len() as i64,
        "three copies leave and one comes back: {done}"
    );
    assert_eq!(
        done["bytes_before"].as_i64().unwrap() - done["bytes_after"].as_i64().unwrap(),
        saved
    );
    // On disk: the store holds the wood once with the model's licence, author and source; the
    // models no longer hold it and name the store.
    assert_eq!(textures(&dir), [name.as_str()]);
    assert_eq!(read(&dir, &texture), wood);
    let text = fs::read_to_string(dir.path().join(format!("game/{record}"))).unwrap();
    assert!(
        text.contains("\"CC-BY-4.0\"")
            && text.contains("Ada")
            && text.contains("https://example.org/models")
            && !text.contains("title"),
        "{text}"
    );
    for m in ["a", "b", "crate"] {
        let stored = read(&dir, &format!("models/{m}.glb"));
        assert!(
            !stored.windows(wood.len()).any(|w| w == wood.as_slice()),
            "{m} still embeds the image"
        );
        assert!(
            String::from_utf8_lossy(&stored).contains(&format!("../textures/{name}")),
            "{m}"
        );
    }
    // The document did not change.
    assert_eq!(ok(&mut h, "world.inspect", json!({})), before);
    // Listed once, used by the three; credited once, beside the models.
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        list["textures"],
        json!([{
            "path": texture,
            "pack": "game",
            "bytes": wood.len(),
            "license": "CC-BY-4.0",
            "author": "Ada",
            "source_url": "https://example.org/models",
            "title": null,
            "changes": null,
            "used_by": ["models/a.glb", "models/b.glb", "models/crate.glb"],
            "used_by_roads": [],
            "used_by_layers": [],
            "used_by_menus": [],
        }]),
        "{list}"
    );
    let listed = list["assets"].as_array().unwrap();
    assert_eq!(listed.len(), 3, "{list}");
    assert_eq!(
        (
            listed[0]["triangles"].clone(),
            listed[2]["triangles"].clone()
        ),
        (json!(1), json!(12))
    );
    for a in listed {
        assert_eq!(
            a["files"].as_array().unwrap().last().unwrap(),
            &json!(format!("assets/{texture}")),
            "{a}"
        );
        assert_eq!(a["license"], "CC-BY-4.0");
    }
    let credits = ok(&mut h, "asset.credits", json!({}));
    let credited: Vec<&str> = credits["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        credited,
        [
            "models/a.glb",
            "models/b.glb",
            "models/crate.glb",
            texture.as_str()
        ]
    );
    // The simulation goes on to the hash of the world whose pack was not touched: the crate
    // still stops Walker where it did.
    assert_eq!(step(&mut h, 600), step(&mut control, 600));
    for same in [&mut h, &mut control] {
        let z = ok(same, "entity.get", json!({"id": "Walker"}))["position"][2]
            .as_f64()
            .unwrap();
        // The crate's face at z = -2.55 and Walker's radius of 0.3 m.
        assert!((z + 2.25).abs() < 1e-6, "Walker at z {z}");
    }
    // The renderer is handed the rewritten models, and the texture under its own path.
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert!(got.contains(&(texture.clone(), wood.len())), "{got:?}");
    assert!(
        got.contains(&(
            "models/crate.glb".to_string(),
            read(&dir, "models/crate.glb").len()
        )),
        "{got:?}"
    );
    // The project opens again from its files and says the same.
    ok(&mut h, "project.open", json!({"path": "game"}));
    let again = ok(&mut h, "asset.list", json!({}));
    assert_eq!(again["textures"], list["textures"], "{again}");
    assert_eq!(again["assets"][2]["triangles"], 12);
}

#[test]
fn a_dry_run_changes_nothing_and_says_what_the_run_then_does() {
    let (wood, _) = demo_images();
    let (dir, mut h) = project("reimport-dry");
    put(&dir, "a.glb", &glb_with_image(&wood, "a"));
    put(&dir, "b.glb", &glb_with_image(&wood, "b"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let snapshot = assets(&dir);
    let dry = ok(&mut h, "asset.reimport", json!({"dry_run": true}));
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(paths(&dry), ["models/a.glb", "models/b.glb"]);
    assert_eq!(dry["files"].as_array().unwrap().len(), 4, "{dry}");
    assert_eq!(textures(&dir), Vec::<String>::new());
    // No texture yet (the models it names are the files it would overwrite).
    assert!(!dir.path().join("game/assets/textures").exists());
    for file in dry["files"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        assert!(
            file.starts_with("assets/textures/")
                || snapshot.contains_key(file.strip_prefix("assets/").unwrap()),
            "{file}"
        );
    }
    assert_eq!(assets(&dir), snapshot, "a dry run writes nothing");
    assert_eq!(ok(&mut h, "asset.list", json!({}))["textures"], json!([]));
    // The run then does exactly what the dry run said: the same answer, and on disk what it
    // counts.
    let done = ok(&mut h, "asset.reimport", json!({}));
    let mut expected = dry.clone();
    expected["dry_run"] = json!(false);
    assert_eq!(done, expected);
    let mut on_disk = 0u64;
    for file in done["files"].as_array().unwrap() {
        on_disk += fs::metadata(dir.path().join("game").join(file.as_str().unwrap()))
            .unwrap()
            .len();
    }
    assert_eq!(done["bytes_after"].as_u64().unwrap(), on_disk, "{done}");
    let name = textures(&dir)[0].clone();
    assert_eq!(
        on_disk,
        read(&dir, "models/a.glb").len() as u64
            + read(&dir, "models/b.glb").len() as u64
            + wood.len() as u64
            + fs::metadata(
                dir.path()
                    .join(format!("game/assets/textures/{name}.license.json"))
            )
            .unwrap()
            .len()
    );
    // Nothing is left to do: a second run changes no file.
    let snapshot = assets(&dir);
    let again = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(again["files"], json!([]), "{again}");
    assert_eq!(again["removed"], json!([]));
    assert_eq!(again["bytes_saved"], 0);
    assert!(
        again["models"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["changed"] == false && m["textures"] == json!([]))
    );
    assert_eq!(assets(&dir), snapshot);
}

#[test]
fn a_model_without_an_image_of_its_own_is_left_byte_for_byte() {
    let (wood, _) = demo_images();
    let (dir, mut h) = project("reimport-untouched");
    put(&dir, "a.glb", &glb_with_image(&wood, "a"));
    put(&dir, "c.glb", &glb_plain("c"));
    // A model the store already serves, as an import wrote it, with a record of its own for
    // its texture (Bo's).
    let Imported {
        model,
        textures: d_textures,
        ..
    } = gamecraft_project::textures::import(
        &glb_with_image(&wood, "d"),
        &|_: &str| None,
        "models/d.glb",
    )
    .unwrap();
    put(&dir, "d.glb", &model);
    let t = d_textures[0].path.clone();
    write(&dir, &t, &wood);
    write(
        &dir,
        &format!("{t}.license.json"),
        b"{\n  \"license\": \"CC-BY-4.0\",\n  \"author\": \"Bo\",\n  \"source_url\": \
         \"https://example.org/d\",\n  \"title\": \"Plaster\"\n}\n",
    );
    ok(&mut h, "project.open", json!({"path": "game"}));
    let name = t.strip_prefix("textures/").unwrap().to_string();
    assert_eq!(name, texture_name(content_hash(&wood), "png"));
    let (c_before, d_before, record_before) = (
        read(&dir, "models/c.glb"),
        read(&dir, "models/d.glb"),
        read(&dir, &format!("{t}.license.json")),
    );
    let done = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(
        paths(&done),
        ["models/a.glb", "models/c.glb", "models/d.glb"]
    );
    let models = done["models"].as_array().unwrap();
    assert_eq!(
        (
            models[0]["changed"].clone(),
            models[1]["changed"].clone(),
            models[2]["changed"].clone()
        ),
        (json!(true), json!(false), json!(false)),
        "{done}"
    );
    assert_eq!(
        models[1]["reason"],
        "its images are textures of the store already, or it has none"
    );
    for m in [models[1].clone(), models[2].clone()] {
        assert_eq!(m["files"], json!([]));
        assert_eq!(m["bytes_before"], m["bytes_after"]);
        assert_eq!(m["textures"], json!([]));
    }
    assert_eq!(
        done["files"],
        json!(["assets/models/a.glb"]),
        "nothing else is written: {done}"
    );
    // The texture a's image shares is the one d's import stored, with Bo's record kept.
    assert_eq!(done["textures"][0]["path"], t);
    assert_eq!(done["textures"][0]["stored"], false);
    assert_eq!(textures(&dir), [name.as_str()]);
    assert_eq!(
        (
            read(&dir, "models/c.glb"),
            read(&dir, "models/d.glb"),
            read(&dir, &format!("{t}.license.json")),
            read(&dir, &t)
        ),
        (c_before, d_before, record_before, wood)
    );
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        list["textures"][0]["used_by"],
        json!(["models/a.glb", "models/d.glb"])
    );
    assert_eq!(list["textures"][0]["author"], "Bo");
    assert_eq!(list["textures"][0]["title"], "Plaster");
    assert_eq!(
        list["assets"][1]["triangles"], 1,
        "the plain model still reads"
    );
    ok(&mut h, "project.open", json!({"path": "game"}));
}

#[test]
fn a_store_file_that_holds_other_bytes_is_refused_and_nothing_is_written() {
    let (wood, plank) = demo_images();
    let (dir, mut h) = project("reimport-collision");
    put(&dir, "a.glb", &glb_with_image(&wood, "a"));
    put(&dir, "b.glb", &glb_with_image(&wood, "b"));
    // Someone put another image under the name of the wood's hash, with a record.
    let name = texture_name(content_hash(&wood), "png");
    write(&dir, &format!("textures/{name}"), &plank);
    write(
        &dir,
        &format!("textures/{name}.license.json"),
        b"{\n  \"license\": \"CC0-1.0\",\n  \"author\": \"Bo\",\n  \"source_url\": \
         \"https://example.org/plank\"\n}\n",
    );
    ok(&mut h, "project.open", json!({"path": "game"}));
    let snapshot = assets(&dir);
    for params in [
        json!({}),
        json!({"path": "models/b.glb"}),
        json!({"dry_run": true}),
    ] {
        let e = err(&mut h, "asset.reimport", params.clone());
        assert!(
            e.contains(&format!("textures/{name}"))
                && e.contains("other bytes")
                && e.contains("nothing is written"),
            "{params}: {e}"
        );
    }
    assert_eq!(assets(&dir), snapshot, "nothing is written");
    assert_eq!(
        ok(&mut h, "asset.list", json!({}))["textures"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn one_model_is_reimported_on_its_own_and_a_bad_path_is_refused() {
    let (wood, _) = demo_images();
    let (dir, mut h) = project("reimport-one");
    put(&dir, "a.glb", &glb_with_image(&wood, "a"));
    put(&dir, "b.glb", &glb_with_image(&wood, "b"));
    put(&dir, "c.glb", &glb_plain("c"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let a_before = read(&dir, "models/a.glb");
    let done = ok(&mut h, "asset.reimport", json!({"path": "models/b.glb"}));
    assert_eq!(paths(&done), ["models/b.glb"]);
    let name = textures(&dir)[0].clone();
    assert_eq!(
        done["files"],
        json!([
            format!("assets/textures/{name}"),
            format!("assets/textures/{name}.license.json"),
            "assets/models/b.glb"
        ]),
        "{done}"
    );
    assert_eq!(read(&dir, "models/a.glb"), a_before);
    assert_eq!(
        ok(&mut h, "asset.list", json!({}))["textures"][0]["used_by"],
        json!(["models/b.glb"])
    );
    // Then the rest: a's image is the pack's now, c has none of its own.
    let rest = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(
        paths(&rest),
        ["models/a.glb", "models/b.glb", "models/c.glb"]
    );
    assert_eq!(
        (
            rest["models"][0]["changed"].clone(),
            rest["models"][1]["changed"].clone(),
            rest["models"][2]["changed"].clone()
        ),
        (json!(true), json!(false), json!(false)),
        "{rest}"
    );
    assert_eq!(rest["textures"][0]["stored"], false);
    assert_eq!(rest["files"], json!(["assets/models/a.glb"]));
    assert_eq!(textures(&dir).len(), 1);
    // What is not a model of the pack is refused by name, and nothing changes.
    let snapshot = assets(&dir);
    for (params, said) in [
        (json!({"path": "models/none.glb"}), "is not an asset"),
        (
            json!({"path": format!("textures/{name}")}),
            "is not a model but a texture",
        ),
        (
            json!({"path": "models/none.glb.license.json"}),
            "is not an asset",
        ),
    ] {
        let e = err(&mut h, "asset.reimport", params.clone());
        assert!(e.contains(said), "{params}: {e}");
    }
    assert_eq!(assets(&dir), snapshot);
}

#[test]
fn an_image_file_beside_a_gltf_is_removed_once_no_model_reads_it() {
    let (wood, stone) = demo_images();
    let (dir, mut h) = project("reimport-beside");
    let houses = "models/houses";
    // Three models in one folder: two read the same image beside them, the third one with a
    // record of its own.
    let (house, bin) = gltf_with_files("tex/wood.png", "house.bin", "house");
    let (shed, shed_bin) = gltf_with_files("tex/wood.png", "shed.bin", "shed");
    let (well, well_bin) = gltf_with_files("tex/stone.png", "well.bin", "well");
    write(&dir, &format!("{houses}/house.gltf"), house.as_bytes());
    write(&dir, &format!("{houses}/house.bin"), &bin);
    write(&dir, &format!("{houses}/shed.gltf"), shed.as_bytes());
    write(&dir, &format!("{houses}/shed.bin"), &shed_bin);
    write(&dir, &format!("{houses}/well.gltf"), well.as_bytes());
    write(&dir, &format!("{houses}/well.bin"), &well_bin);
    write(&dir, &format!("{houses}/tex/wood.png"), &wood);
    write(&dir, &format!("{houses}/tex/stone.png"), &stone);
    write(
        &dir,
        &format!("{houses}/tex/stone.png.license.json"),
        b"{\n  \"license\": \"CC0-1.0\",\n  \"author\": \"Bo\",\n  \"source_url\": \
         \"https://example.org/stone\"\n}\n",
    );
    for m in ["house", "shed", "well"] {
        write(
            &dir,
            &format!("{houses}/{m}.gltf.license.json"),
            RECORD.as_bytes(),
        );
    }
    ok(&mut h, "project.open", json!({"path": "game"}));
    let wood_name = texture_name(content_hash(&wood), "png");
    let wood_t = format!("textures/{wood_name}");
    let (bin_before, stone_before) = (
        read(&dir, &format!("{houses}/house.bin")),
        read(&dir, &format!("{houses}/tex/stone.png")),
    );
    // The house alone: its image is stored, and the file beside it stays: the shed reads it.
    let house_path = format!("{houses}/house.gltf");
    let one = ok(&mut h, "asset.reimport", json!({"path": &house_path}));
    assert_eq!(paths(&one), [house_path.as_str()]);
    assert_eq!(one["textures"][0]["path"], wood_t);
    assert_eq!(one["removed"], json!([]), "{one}");
    assert_eq!(
        one["files"],
        json!([
            format!("assets/{wood_t}"),
            format!("assets/{wood_t}.license.json"),
            format!("assets/{house_path}")
        ]),
        "{one}"
    );
    let stored = String::from_utf8(read(&dir, &house_path)).unwrap();
    assert!(
        stored.contains(&format!("\"uri\":\"../../textures/{wood_name}\"")),
        "{stored}"
    );
    assert_eq!(read(&dir, &format!("{houses}/house.bin")), bin_before);
    // The rest: the shed's image is the pack's now, and nobody reads `tex/wood.png` any more:
    // it goes. The stone has a record of its own and stays.
    let rest = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(
        paths(&rest),
        [
            house_path.as_str(),
            format!("{houses}/shed.gltf").as_str(),
            format!("{houses}/well.gltf").as_str()
        ]
    );
    assert_eq!(
        (
            rest["models"][0]["changed"].clone(),
            rest["models"][1]["changed"].clone(),
            rest["models"][2]["changed"].clone()
        ),
        (json!(false), json!(true), json!(true)),
        "{rest}"
    );
    assert_eq!(
        rest["removed"],
        json!([format!("assets/{houses}/tex/wood.png")]),
        "{rest}"
    );
    assert_eq!(
        rest["models"][1]["removed"],
        json!([format!("assets/{houses}/tex/wood.png")])
    );
    assert!(
        !dir.path()
            .join(format!("game/assets/{houses}/tex/wood.png"))
            .exists()
    );
    assert_eq!(read(&dir, &format!("{houses}/tex/stone.png")), stone_before);
    assert_eq!(textures(&dir).len(), 2);
    // The pack opens without the file that lost its last reader, and lists the three right.
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let wood_row = list["textures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["path"] == wood_t)
        .cloned()
        .unwrap();
    assert_eq!(
        wood_row["used_by"],
        json!([house_path, format!("{houses}/shed.gltf")])
    );
    let house = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == house_path)
        .cloned()
        .unwrap();
    assert_eq!(
        house["files"],
        json!([
            format!("assets/{house_path}"),
            format!("assets/{houses}/house.bin"),
            format!("assets/{wood_t}")
        ]),
        "{house}"
    );
    assert_eq!(house["triangles"], 1);
    let files: Vec<&str> = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["path"].as_str().unwrap())
        .collect();
    assert!(
        files.contains(&format!("{houses}/tex/stone.png").as_str()),
        "{files:?}"
    );
}

#[test]
fn reimport_needs_a_pack_and_its_folder_inside_the_write_root() {
    // Without a project or a world file's pack there is nothing to reimport.
    let dir = TempDir::new("reimport-none");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    let e = err(&mut h, "asset.reimport", json!({}));
    assert!(e.contains("no project is open"), "{e}");
    // A world file inside a pack finds it: the pack's one model is reimported.
    let (wood, _) = demo_images();
    let pack = dir.path().join("pack");
    fs::create_dir_all(pack.join("assets/models")).unwrap();
    fs::write(
        pack.join("pack.json"),
        r#"{"gamecraft_pack": 1, "id": "loose", "name": "Loose", "version": "0.1.0", "worlds": ["main"]}"#,
    )
    .unwrap();
    fs::write(pack.join("assets/models/a.glb"), glb_with_image(&wood, "a")).unwrap();
    fs::write(pack.join("assets/models/a.glb.license.json"), RECORD).unwrap();
    ok(
        &mut h,
        "file.save",
        json!({"path": "pack/w.gamecraft", "overwrite": true}),
    );
    let opened = ok(&mut h, "file.open", json!({"path": "pack/w.gamecraft"}));
    assert_eq!(opened["pack"]["found"], "above", "{opened}");
    let done = ok(&mut h, "asset.reimport", json!({}));
    assert_eq!(done["pack"], "loose");
    assert_eq!(paths(&done), ["models/a.glb"]);
    assert_eq!(
        textures_in(&pack.join("assets")),
        [texture_name(content_hash(&wood), "png")]
    );
    // A pack outside the write root is read, not changed.
    let out = dir.path().join("out");
    fs::create_dir_all(&out).unwrap();
    let mut ro = Host::new(
        gamecraft_engine::example_world(),
        Access {
            read_root: Some(dir.path().to_path_buf()),
            write_root: Some(out),
            max_world_bytes: None,
            cache_beside_files: false,
        },
    );
    ok(&mut ro, "file.open", json!({"path": "pack/w.gamecraft"}));
    let e = err(&mut ro, "asset.reimport", json!({}));
    assert!(e.contains("not inside the write root"), "{e}");
}

#[test]
fn reimport_takes_hostile_parameters_without_panicking() {
    let (wood, _) = demo_images();
    let (dir, mut h) = project("reimport-hostile");
    put(&dir, "a.glb", &glb_with_image(&wood, "a"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let values = [
        json!(null),
        json!(""),
        json!("../../etc/passwd"),
        json!("/etc/passwd"),
        json!("models/a.glb"),
        json!("models/a.glb\0"),
        json!("x".repeat(5000)),
        json!(-1),
        json!(1e308),
        json!([1, 2]),
        json!({"a": 1}),
        json!("true"),
        json!(true),
        json!(false),
    ];
    for key in ["path", "dry_run"] {
        for v in &values {
            let reply = common::execute(&mut h, "asset.reimport", json!({key: v}));
            let text = reply.to_string();
            assert!(!text.contains("internal error"), "{key} {v}: {text}");
        }
    }
    // The pack still opens after all of that, with the image in the store.
    let name = texture_name(content_hash(&wood), "png");
    assert_eq!(textures(&dir), [name]);
    ok(&mut h, "project.open", json!({"path": "game"}));
}
