//! Assets through the host: the demo pack opens with its models measured, a solid crate stops a
//! character and a fence that is not solid lets one through, `asset.import` round trips into a
//! project, `asset.list` and `asset.credits`, the licence gate on open, the files a renderer is
//! handed, and hostile parameters. The texture store: models that share an image store it once.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::models::{
    embedded_image, glb, glb_json_only, glb_with_image, gltf_with_files, gltf_with_image_in_buffer,
    named_nodes_glb, skinned_plank,
};
use common::{PNG_1X1, TempDir, err, host_in, ok};
use gamecraft_automation::{Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::rc::Rc;

fn examples() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// The demo pack copied into a temporary folder and opened.
fn demo(tag: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    (dir, h)
}

fn z_of(h: &mut Host, name: &str) -> f64 {
    let e = ok(h, "entity.get", json!({"id": name}));
    e["position"][2].as_f64().unwrap()
}

#[test]
fn the_demo_pack_s_models_are_listed_with_triangles_and_bounds() {
    let (_dir, mut h) = demo("assets-list");
    let list = ok(&mut h, "asset.list", json!({}));
    let assets = list["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 2, "{list}");
    let crate_ = &assets[0];
    assert_eq!(crate_["path"], "models/crate.glb");
    assert_eq!(crate_["license"], "CC0-1.0");
    assert_eq!(crate_["author"], "The GameCraft project");
    assert_eq!(crate_["triangles"], 12);
    assert_eq!(crate_["used_by"], 3);
    assert!((crate_["bounds"]["max"][1].as_f64().unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(assets[1]["triangles"], 48);
    assert_eq!(list["missing"], json!([]));
    // One level, drawn as far as its size asks (0.9 m on a side: about 364 m).
    assert_eq!(crate_["lod_source"], Value::Null);
    assert_eq!(crate_["lod_warnings"], json!([]));
    assert_eq!(
        crate_["lods"],
        json!([{"level": 0, "triangles": 12, "until_m": crate_["draw_distance_m"].clone()}])
    );
    let draw = crate_["draw_distance_m"].as_f64().unwrap();
    assert!((364.0..366.0).contains(&draw), "{draw}");
    // CC0 only: nothing to credit, nothing under another licence.
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits, json!({"text": "", "assets": [], "other": []}));
}

#[test]
fn a_solid_crate_stops_a_character_and_a_fence_does_not() {
    let (_dir, mut h) = demo("assets-walk");
    ok(&mut h, "sim.start", json!({}));
    for who in ["Walker", "Hiker"] {
        ok(
            &mut h,
            "sim.input",
            json!({"entity": who, "forward": 1, "yaw_deg": 0}),
        );
    }
    ok(&mut h, "sim.step", json!({"ticks": 600}));
    // The crate is 0.9 m wide on its base: its south face is at z = 0.45.
    let walker = z_of(&mut h, "Walker");
    assert!((walker - (0.45 + 0.3)).abs() < 1e-6, "Walker at z {walker}");
    // The fence at z = 0 is not solid: the hiker walked on, 10 s at 1.6 m/s from z = 6.
    let hiker = z_of(&mut h, "Hiker");
    assert!((hiker - (6.0 - 16.0)).abs() < 1e-6, "Hiker at z {hiker}");
}

#[test]
fn import_round_trips_into_a_project_and_credits_name_cc_by() {
    let dir = TempDir::new("assets-import");
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    fs::create_dir_all(dir.join("downloads")).unwrap();
    fs::copy(
        examples().join("assets-demo/assets/models/fence.glb"),
        dir.join("downloads/fence.glb"),
    )
    .unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/fence.glb", "to": "props/fence.glb", "license": "CC-BY-4.0",
               "author": "Ada", "source_url": "https://example.org/fence", "title": "Fence"}),
    );
    assert_eq!(done["triangles"], 48);
    // Its image goes into the pack's texture store, once, with the model's record.
    let stored = done["textures"].as_array().unwrap();
    assert_eq!(stored.len(), 1, "{done}");
    let texture = stored[0]["path"].as_str().unwrap();
    assert!(
        texture.starts_with("textures/") && stored[0]["stored"] == true,
        "{done}"
    );
    assert_eq!(
        done["files"],
        json!([
            format!("assets/{texture}"),
            format!("assets/{texture}.license.json"),
            "assets/props/fence.glb",
            "assets/props/fence.glb.license.json"
        ])
    );
    assert!(dir.join("game/assets/props/fence.glb").is_file());
    let record = fs::read_to_string(dir.join("game/assets/props/fence.glb.license.json")).unwrap();
    assert!(
        record.contains("\"CC-BY-4.0\"") && record.contains("Ada"),
        "{record}"
    );
    // Listed and credited now, and again after opening the project from its files.
    for round in 0..2 {
        let list = ok(&mut h, "asset.list", json!({}));
        assert_eq!(list["assets"][0]["path"], "props/fence.glb", "{round}");
        let credits = ok(&mut h, "asset.credits", json!({}));
        let text = credits["text"].as_str().unwrap();
        assert!(
            text.contains("\"Fence\" by Ada, CC BY 4.0") && text.contains("example.org/fence"),
            "{text}"
        );
        ok(&mut h, "project.open", json!({"path": "game"}));
    }
    // A solid model of it collides at once (its bounds reached the session).
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Fence", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "props/fence.glb", "solid": true}]}),
    );
    assert!(
        h.session()
            .document()
            .model_bounds("props/fence.glb")
            .is_some()
    );
    // The same target again is refused, and so is a broken model, before anything is written.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/fence.glb", "to": "props/fence.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("exists already"), "{e}");
    fs::write(dir.join("downloads/broken.glb"), b"glTF\x02\0\0\0garbage").unwrap();
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/broken.glb", "to": "props/broken.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("not a model that can be used"), "{e}");
    assert!(!dir.join("game/assets/props/broken.glb").exists());
    // A licence that is not an id: refused, naming the parameter and what is allowed.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/fence.glb", "to": "props/f.glb", "license": "GPL 3.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("`license`") && e.contains("SPDX"), "{e}");
    assert!(!dir.join("game/assets/props/f.glb").exists());
}

#[test]
fn opening_a_pack_with_an_asset_without_a_record_is_refused() {
    let dir = TempDir::new("assets-gate");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let record = dir.join("demo/assets/models/fence.glb.license.json");
    fs::remove_file(&record).unwrap();
    let mut h = host_in(&dir);
    let e = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(
        e.contains("fence.glb") && e.contains("has no licence record"),
        "{e}"
    );
    // A record whose licence is not an id: refused too, naming the file and the field.
    fs::write(
        &record,
        r#"{"license": "CC BY-NC-4.0", "author": "x", "source_url": "y"}"#,
    )
    .unwrap();
    let e = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(
        e.contains("fence.glb.license.json") && e.contains("`license`") && e.contains("SPDX"),
        "{e}"
    );
    // A licence the engine does not credit is the game's business: the pack opens, and the
    // asset is listed and named under it, as written.
    fs::write(
        &record,
        r#"{"license": "CC-BY-NC-4.0", "author": "x", "source_url": "y"}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][1]["license"], "CC-BY-NC-4.0", "{list}");
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits["text"], "", "{credits}");
    assert_eq!(credits["assets"], json!([]), "{credits}");
    assert_eq!(credits["other"][0]["license"], "CC-BY-NC-4.0", "{credits}");
}

/// A game's own assets: the demo pack with its crate under MIT, its fence under a licence of
/// the game's own and a decal image that is proprietary. The pack opens, every listing names
/// each licence as it was written, `asset.import` takes such licences too, and a licence id
/// that is not one is refused by parameter.
#[test]
fn a_game_s_own_assets_load_under_any_licence_and_credits_list_them_as_written() {
    let dir = TempDir::new("assets-any-licence");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let record = |license: &str, source: &str| {
        json!({"license": license, "author": "Studio", "source_url": source, "title": "Piece"})
            .to_string()
    };
    let models = dir.join("demo/assets/models");
    fs::write(
        models.join("crate.glb.license.json"),
        record("MIT", "https://example.org/a"),
    )
    .unwrap();
    fs::write(
        models.join("fence.glb.license.json"),
        record("LicenseRef-Studio-1", "https://example.org/studio-1"),
    )
    .unwrap();
    // Proprietary art may say no source; its author is still named.
    fs::create_dir_all(dir.join("demo/assets/decals")).unwrap();
    fs::write(dir.join("demo/assets/decals/mud.png"), PNG_1X1).unwrap();
    fs::write(
        dir.join("demo/assets/decals/mud.png.license.json"),
        record("proprietary", ""),
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let listed = |path: &str| {
        let found = list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .unwrap_or_else(|| panic!("{path} is not listed: {list}"));
        found["license"].as_str().unwrap().to_string()
    };
    assert_eq!(listed("models/crate.glb"), "MIT");
    assert_eq!(listed("models/fence.glb"), "LicenseRef-Studio-1");
    assert_eq!(listed("decals/mud.png"), "proprietary");
    // The credits: the engine writes a line for the licences it knows only, and lists the rest
    // apart, as written, with what a game needs to declare them.
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(credits["text"], "", "{credits}");
    assert_eq!(credits["assets"], json!([]), "{credits}");
    let other: Vec<Value> = credits["other"].as_array().unwrap().clone();
    assert_eq!(
        other
            .iter()
            .map(|a| (a["path"].as_str().unwrap(), a["license"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("decals/mud.png", "proprietary"),
            ("models/crate.glb", "MIT"),
            ("models/fence.glb", "LicenseRef-Studio-1"),
        ],
        "{credits}"
    );
    assert_eq!(
        other[0],
        json!({
            "path": "decals/mud.png",
            "kind": "image",
            "title": "Piece",
            "author": "Studio",
            "license": "proprietary",
            "source_url": "",
            "changes": null,
        }),
        "{credits}"
    );
    // An import under such licences: written as given, and listed the same way.
    fs::create_dir_all(dir.join("downloads")).unwrap();
    fs::copy(models.join("crate.glb"), dir.join("downloads/loot.glb")).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/loot.glb", "to": "props/loot.glb", "license": "proprietary",
               "author": "Studio", "source_url": ""}),
    );
    assert_eq!(done["license"], "proprietary", "{done}");
    let written = fs::read_to_string(dir.join("demo/assets/props/loot.glb.license.json")).unwrap();
    assert!(
        written.contains("\"license\": \"proprietary\""),
        "{written}"
    );
    // The model and its image in the store (an asset of its own, under the model's record).
    let credits = ok(&mut h, "asset.credits", json!({}));
    let other = credits["other"].as_array().unwrap();
    assert_eq!(other.len(), 5, "{credits}");
    assert_eq!(other[1]["path"], "models/crate.glb", "{credits}");
    assert_eq!(other[3]["path"], "props/loot.glb", "{credits}");
    assert_eq!(other[3]["license"], "proprietary", "{credits}");
    assert_eq!(other[4]["kind"], "texture", "{credits}");
    assert_eq!(other[4]["license"], "proprietary", "{credits}");
    // Reopened from its files, the project reads the same.
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert_eq!(
        credits,
        json!({"text": "", "assets": [], "other": other}),
        "{credits}"
    );
    // A licence id that is not one is refused by parameter; nothing is written.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/loot.glb", "to": "props/loot2.glb", "license": "MIT License",
               "author": "Studio", "source_url": ""}),
    );
    assert!(e.contains("`license`") && e.contains("SPDX"), "{e}");
    assert!(!dir.join("demo/assets/props/loot2.glb").exists());
    // Any licence but a proprietary one names where the asset came from.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/loot.glb", "to": "props/loot3.glb", "license": "MIT",
               "author": "Studio", "source_url": ""}),
    );
    assert!(e.contains("source_url") && e.contains("proprietary"), "{e}");
    assert!(!dir.join("demo/assets/props/loot3.glb").exists());
}

/// The asset files a renderer was handed: a path inside `assets/` and its size, per hand-over.
type Handed = Rc<RefCell<Vec<(String, usize)>>>;

/// Remembers which asset files it was handed.
struct Keeper {
    given: Handed,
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

#[test]
fn the_renderer_is_handed_each_model_s_files_once() {
    let (dir, h) = demo("assets-provide");
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let crate_len = fs::metadata(dir.join("demo/assets/models/crate.glb"))
        .unwrap()
        .len() as usize;
    let got = given.borrow().clone();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.contains(&("models/crate.glb".to_string(), crate_len)));
}

/// `bytes` with a node named `name` added to its scene: a socket's node (`socket_top`).
fn with_node(bytes: &[u8], name: &str) -> Vec<u8> {
    let word = |at: usize| {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
    };
    let json_len = word(12);
    let mut doc: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    let bin = bytes[20 + json_len + 8..].to_vec();
    let at = doc["nodes"].as_array().unwrap().len();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": name, "translation": [0.0, 0.1, 0.0]}));
    doc["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(at));
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// A project with a rifle whose model has the socket `top` (its node `socket_top`), a sight for
/// it with a socket of its own (`eye`, its node `socket_eye`) and a lens for that; nothing is
/// mounted yet.
fn rifle_and_sight(tag: &str) -> (TempDir, Host) {
    let (dir, mut h) = project(tag);
    let (wood, wood2) = demo_images();
    fs::write(
        dir.path().join("downloads/rifle.glb"),
        with_node(&glb_with_image(&wood, "rifle"), "socket_top"),
    )
    .unwrap();
    fs::write(
        dir.path().join("downloads/sight.glb"),
        with_node(&glb_with_image(&wood, "sight"), "socket_eye"),
    )
    .unwrap();
    fs::write(
        dir.path().join("downloads/lens.glb"),
        glb_with_image(&wood2, "lens"),
    )
    .unwrap();
    import(&mut h, "downloads/rifle.glb", "models/rifle.glb");
    import(&mut h, "downloads/sight.glb", "models/sight.glb");
    import(&mut h, "downloads/lens.glb", "models/lens.glb");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Rifle", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/rifle.glb"}]}),
    );
    (dir, h)
}

/// How many entities of the world use the model `path`, as `asset.list` says.
fn used_by(list: &Value, path: &str) -> u64 {
    list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == path)
        .unwrap_or_else(|| panic!("no asset {path}: {list}"))["used_by"]
        .as_u64()
        .unwrap()
}

#[test]
fn the_renderer_is_handed_the_files_of_an_attachment_s_model() {
    let (dir, mut h) = rifle_and_sight("assets-provide-attachment");
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "top", "asset": "models/sight.glb"}),
    );
    let len = |name: &str| {
        fs::metadata(dir.join(&format!("game/assets/models/{name}")))
            .unwrap()
            .len() as usize
    };
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    for name in ["models/rifle.glb", "models/sight.glb"] {
        assert!(
            got.contains(&(name.to_string(), len(&name["models/".len()..]))),
            "{name} was not handed over: {got:?}"
        );
        assert_eq!(
            got.iter().filter(|(p, _)| p == name).count(),
            1,
            "{name} once: {got:?}"
        );
    }
}

/// The models (`.glb`, `.gltf`) among the asset files the renderer was handed since the
/// `mark`th hand-over, by path inside `assets/`, each once, in order. The images of the store
/// are handed over with their models; the models are what these tests are about.
fn handed_since(given: &[(String, usize)], mark: usize) -> Vec<String> {
    let mut out: Vec<String> = given
        .iter()
        .skip(mark)
        .map(|(p, _)| p.clone())
        .filter(|p| p.ends_with(".glb") || p.ends_with(".gltf"))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `rifle_and_sight` with pictures that remember the asset files they are handed, after one
/// picture: the rifle's file was handed over and nothing else (nothing is mounted yet).
fn pictured(tag: &str) -> (TempDir, Host, Handed) {
    let (dir, h) = rifle_and_sight(tag);
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    assert_eq!(
        handed_since(&given.borrow(), 0),
        vec!["models/rifle.glb".to_string()],
        "nothing is mounted: only the rifle's file is handed over"
    );
    (dir, h, given)
}

/// One picture; the asset files the renderer was handed for it.
fn one_picture(h: &mut Host, given: &Handed) -> Vec<String> {
    let before = given.borrow().len();
    ok(h, "view.render", json!({"width": 32, "height": 32}));
    handed_since(&given.borrow(), before)
}

/// Found on showcase.8 by a game's probe: a model only an attachment names was handed over
/// when it was mounted before the first picture, and never when it was mounted after one. The
/// hand-over after a picture looks at the entities that changed since the last one, and it
/// looked at their own models only.
#[test]
fn an_attachment_mounted_after_a_picture_is_handed_over_at_the_next_one() {
    let (_dir, mut h, given) = pictured("assets-provide-mounted-later");
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "top", "asset": "models/sight.glb"}),
    );
    assert_eq!(
        one_picture(&mut h, &given),
        vec!["models/sight.glb".to_string()],
        "the sight was mounted since the last picture: its file is handed over now, by {:?}",
        given.borrow()
    );
    // Nothing changed since: nothing is handed over again.
    assert!(
        one_picture(&mut h, &given).is_empty(),
        "{:?}",
        given.borrow()
    );
}

/// The attachment of an attachment too: what the root entity shows since the change, at every
/// depth.
#[test]
fn an_attachment_mounted_on_an_attachment_after_a_picture_is_handed_over() {
    let (_dir, mut h, given) = pictured("assets-provide-nested-later");
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "top", "asset": "models/sight.glb"}),
    );
    assert_eq!(
        one_picture(&mut h, &given),
        vec!["models/sight.glb".to_string()]
    );
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "path": ["top"], "socket": "eye", "asset": "models/lens.glb"}),
    );
    assert_eq!(
        one_picture(&mut h, &given),
        vec!["models/lens.glb".to_string()],
        "the lens on the sight on the rifle: its file is handed over, by {:?}",
        given.borrow()
    );
}

/// What `attachment.set` puts in the place of another model after a picture.
#[test]
fn a_model_an_attachment_set_puts_after_a_picture_is_handed_over() {
    let (_dir, mut h, given) = pictured("assets-provide-set-later");
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "top", "asset": "models/sight.glb"}),
    );
    assert_eq!(
        one_picture(&mut h, &given),
        vec!["models/sight.glb".to_string()]
    );
    ok(
        &mut h,
        "attachment.set",
        json!({"entity": "Rifle", "path": ["top"], "asset": "models/lens.glb"}),
    );
    assert_eq!(
        one_picture(&mut h, &given),
        vec!["models/lens.glb".to_string()],
        "the lens took the sight's place since the last picture: its file is handed over, by {:?}",
        given.borrow()
    );
}

#[test]
fn used_by_counts_an_entity_whose_attachment_shows_the_model() {
    let (_dir, mut h) = rifle_and_sight("assets-used-by");
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        (
            used_by(&list, "models/rifle.glb"),
            used_by(&list, "models/sight.glb")
        ),
        (1, 0)
    );
    ok(
        &mut h,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "top", "asset": "models/sight.glb"}),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        (
            used_by(&list, "models/rifle.glb"),
            used_by(&list, "models/sight.glb")
        ),
        (1, 1)
    );
}

#[test]
fn asset_commands_take_hostile_parameters_without_panicking() {
    let (_dir, mut h) = demo("assets-hostile");
    let values = [
        json!(null),
        json!(""),
        json!("../../etc/passwd"),
        json!("/etc/passwd"),
        json!("a.glb"),
        json!("x".repeat(5000)),
        json!(-1),
        json!(1e308),
        json!([1, 2]),
        json!({"a": 1}),
        json!("CC0-1.0"),
        json!("\u{0}"),
    ];
    let keys = [
        "file",
        "to",
        "license",
        "author",
        "source_url",
        "title",
        "changes",
        "textures",
    ];
    for command in ["asset.import", "asset.list", "asset.credits"] {
        for key in keys {
            for v in &values {
                let mut params = json!({"file": "x.glb", "to": "m/x.glb", "license": "CC0-1.0",
                                         "author": "a", "source_url": "s"});
                params[key] = v.clone();
                let reply = common::execute(&mut h, command, params);
                let text = reply.to_string();
                assert!(!text.contains("internal error"), "{command} {key}: {text}");
            }
        }
    }
}

// ------------------------------------------------------------------------ the texture store

/// A new project `game` in a temporary folder, with a `downloads/` folder beside it.
fn project(tag: &str) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    let mut h = host_in(&dir);
    ok(&mut h, "file.new", json!({"name": "Game"}));
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    fs::create_dir_all(dir.join("downloads")).unwrap();
    (dir, h)
}

/// The images of the two demo models: the crate's wood and the fence's.
fn demo_images() -> (Vec<u8>, Vec<u8>) {
    let models = examples().join("assets-demo/assets/models");
    let crate_ = fs::read(models.join("crate.glb")).unwrap();
    let fence = fs::read(models.join("fence.glb")).unwrap();
    (embedded_image(&crate_), embedded_image(&fence))
}

/// The files of the project's texture store (`assets/textures/`), without the records, sorted.
fn textures(dir: &TempDir) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(dir.join("game/assets/textures"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| !n.ends_with(".license.json"))
        .collect();
    out.sort();
    out
}

/// `asset.import` of `file` to `to` as CC0 by Ada.
fn import(h: &mut Host, file: &str, to: &str) -> Value {
    ok(
        h,
        "asset.import",
        json!({"file": file, "to": to, "license": "CC0-1.0", "author": "Ada",
               "source_url": "https://example.org/models"}),
    )
}

#[test]
fn two_models_with_the_same_image_share_one_texture_file() {
    let (dir, mut h) = project("assets-shared");
    let (wood, _) = demo_images();
    fs::write(dir.join("downloads/a.glb"), glb_with_image(&wood, "a")).unwrap();
    fs::write(dir.join("downloads/b.glb"), glb_with_image(&wood, "b")).unwrap();
    let a = import(&mut h, "downloads/a.glb", "models/a.glb");
    let b = import(&mut h, "downloads/b.glb", "models/b.glb");
    // One texture in the store, with one record: a stored it, b reused it.
    let store = textures(&dir);
    assert_eq!(store.len(), 1, "{store:?}");
    let name = store[0].clone();
    assert!(name.ends_with(".png"), "{name}");
    assert_eq!(
        fs::read(dir.path().join(format!("game/assets/textures/{name}"))).unwrap(),
        wood
    );
    assert!(
        dir.path()
            .join(format!("game/assets/textures/{name}.license.json"))
            .is_file()
    );
    let record = format!("assets/textures/{name}.license.json");
    let path = format!("textures/{name}");
    assert_eq!(
        a["textures"],
        json!([{"path": path, "bytes": wood.len(), "stored": true, "record": record}])
    );
    assert_eq!(
        a["files"],
        json!([
            format!("assets/{path}"),
            record,
            "assets/models/a.glb",
            "assets/models/a.glb.license.json"
        ])
    );
    assert_eq!(b["textures"][0]["path"], path);
    assert_eq!(b["textures"][0]["stored"], false, "{b}");
    assert_eq!(
        b["files"],
        json!(["assets/models/b.glb", "assets/models/b.glb.license.json"])
    );
    // The stored models no longer hold the image.
    for m in ["a", "b"] {
        let stored = fs::metadata(dir.path().join(format!("game/assets/models/{m}.glb")))
            .unwrap()
            .len();
        let source = glb_with_image(&wood, m).len() as u64;
        assert!(
            stored + wood.len() as u64 <= source,
            "{m}: {stored} vs {source}"
        );
    }
    // Listed once, used by both; before and after reopening the project from its files.
    for _ in 0..2 {
        let list = ok(&mut h, "asset.list", json!({}));
        assert_eq!(
            list["textures"],
            json!([{
                "path": path,
                "pack": "game",
                "bytes": wood.len(),
                "license": "CC0-1.0",
                "author": "Ada",
                "source_url": "https://example.org/models",
                "title": null,
                "changes": null,
                "used_by": ["models/a.glb", "models/b.glb"],
                "used_by_roads": [],
                "used_by_layers": [],
                "used_by_menus": [],
            }]),
            "{list}"
        );
        let assets = list["assets"].as_array().unwrap();
        assert_eq!(assets.len(), 2, "{list}");
        for (i, m) in ["a", "b"].iter().enumerate() {
            assert_eq!(assets[i]["path"], format!("models/{m}.glb"));
            assert_eq!(assets[i]["kind"], "model");
            assert_eq!(assets[i]["triangles"], 1);
            assert_eq!(assets[i]["files"][1], format!("assets/{path}"));
        }
        ok(&mut h, "project.open", json!({"path": "game"}));
    }
}

#[test]
fn a_model_with_a_new_image_adds_one_texture() {
    let (dir, mut h) = project("assets-new-texture");
    let (wood, plank) = demo_images();
    for (n, image) in [("a", &wood), ("b", &wood), ("c", &plank)] {
        fs::write(
            dir.path().join(format!("downloads/{n}.glb")),
            glb_with_image(image, n),
        )
        .unwrap();
    }
    import(&mut h, "downloads/a.glb", "models/a.glb");
    import(&mut h, "downloads/b.glb", "models/b.glb");
    let c = import(&mut h, "downloads/c.glb", "models/c.glb");
    assert_eq!(c["textures"][0]["stored"], true, "{c}");
    let store = textures(&dir);
    assert_eq!(store.len(), 2, "{store:?}");
    let held: BTreeSet<Vec<u8>> = store
        .iter()
        .map(|n| fs::read(dir.path().join(format!("game/assets/textures/{n}"))).unwrap())
        .collect();
    assert_eq!(held, BTreeSet::from([wood.clone(), plank.clone()]));
    // A model with an image the pack has again adds nothing.
    import(&mut h, "downloads/c.glb", "models/d.glb");
    assert_eq!(textures(&dir).len(), 2);
    let list = ok(&mut h, "asset.list", json!({}));
    let t = list["textures"].as_array().unwrap();
    assert_eq!(t.len(), 2, "{list}");
    assert!(
        t.iter()
            .any(|x| x["used_by"] == json!(["models/a.glb", "models/b.glb"]))
    );
    assert!(
        t.iter()
            .any(|x| x["used_by"] == json!(["models/c.glb", "models/d.glb"]))
    );
}

#[test]
fn a_shared_cc_by_texture_is_credited_once() {
    let (dir, mut h) = project("assets-texture-credit");
    let (wood, _) = demo_images();
    fs::write(dir.join("downloads/a.glb"), glb_with_image(&wood, "a")).unwrap();
    fs::write(dir.join("downloads/b.glb"), glb_with_image(&wood, "b")).unwrap();
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/a.glb", "to": "models/a.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/a",
               "textures": {"license": "CC-BY-4.0", "author": "Poly Haven",
                            "source_url": "https://example.org/plaster", "title": "Plaster"}}),
    );
    // The texture a stored keeps its record; b's own (CC0, Bo) is not stamped on it.
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/b.glb", "to": "models/b.glb", "license": "CC0-1.0",
               "author": "Bo", "source_url": "https://example.org/b"}),
    );
    let name = textures(&dir)[0].clone();
    let record = fs::read_to_string(
        dir.path()
            .join(format!("game/assets/textures/{name}.license.json")),
    )
    .unwrap();
    assert!(
        record.contains("\"CC-BY-4.0\"")
            && record.contains("Poly Haven")
            && record.contains("Plaster"),
        "{record}"
    );
    for _ in 0..2 {
        let credits = ok(&mut h, "asset.credits", json!({}));
        assert_eq!(
            credits["assets"],
            json!([{"path": format!("textures/{name}"), "kind": "texture",
                    "title": "Plaster", "author": "Poly Haven", "license": "CC-BY-4.0",
                    "source_url": "https://example.org/plaster", "changes": null}]),
            "{credits}"
        );
        assert_eq!(
            credits["text"],
            "\"Plaster\" by Poly Haven, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), \
             from https://example.org/plaster.\n"
        );
        ok(&mut h, "project.open", json!({"path": "game"}));
    }
}

#[test]
fn a_gltf_with_its_image_beside_it_keeps_its_buffer_and_shares_its_image() {
    let (dir, mut h) = project("assets-gltf");
    let (wood, _) = demo_images();
    fs::create_dir_all(dir.join("downloads/tex")).unwrap();
    let (text, bin) = gltf_with_files("tex/wood.png", "house.bin", "house");
    fs::write(dir.join("downloads/house.gltf"), text).unwrap();
    fs::write(dir.join("downloads/house.bin"), bin).unwrap();
    fs::write(dir.join("downloads/tex/wood.png"), &wood).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/house.gltf", "to": "models/houses/house.gltf",
               "license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/house"}),
    );
    let name = textures(&dir)[0].clone();
    assert_eq!(
        done["files"],
        json!([
            format!("assets/textures/{name}"),
            format!("assets/textures/{name}.license.json"),
            "assets/models/houses/house.bin",
            "assets/models/houses/house.gltf",
            "assets/models/houses/house.gltf.license.json"
        ]),
        "{done}"
    );
    let stored = fs::read_to_string(dir.join("game/assets/models/houses/house.gltf")).unwrap();
    assert!(
        stored.contains(&format!("\"uri\":\"../../textures/{name}\""))
            && stored.contains("\"uri\":\"house.bin\""),
        "{stored}"
    );
    assert!(dir.join("game/assets/models/houses/house.bin").is_file());
    assert!(!dir.join("game/assets/textures/wood.png").exists());
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        list["textures"][0]["used_by"],
        json!(["models/houses/house.gltf"])
    );
    assert_eq!(list["assets"][0]["triangles"], 1);
    assert_eq!(
        list["assets"][0]["files"],
        json!([
            "assets/models/houses/house.gltf",
            "assets/models/houses/house.bin",
            format!("assets/textures/{name}")
        ])
    );
}

#[test]
fn a_missing_texture_file_is_a_clear_error() {
    let (dir, mut h) = project("assets-missing-texture");
    let (wood, _) = demo_images();
    fs::write(dir.join("downloads/a.glb"), glb_with_image(&wood, "a")).unwrap();
    import(&mut h, "downloads/a.glb", "models/a.glb");
    let name = textures(&dir)[0].clone();
    fs::remove_file(dir.path().join(format!("game/assets/textures/{name}"))).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains(&format!("textures/{name}"))
            && e.contains("models/a.glb")
            && e.contains("does not exist"),
        "{e}"
    );
    // A texture of the store without its record is refused like any asset.
    fs::write(
        dir.path().join(format!("game/assets/textures/{name}")),
        &wood,
    )
    .unwrap();
    fs::remove_file(
        dir.path()
            .join(format!("game/assets/textures/{name}.license.json")),
    )
    .unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains(&name) && e.contains("has no licence record"),
        "{e}"
    );
}

#[test]
fn an_embedded_model_still_loads_and_imports_into_the_store() {
    // The old way: the demo pack's models hold their images.
    let (_dir, mut h) = demo("assets-old-way");
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["textures"], json!([]), "{list}");
    assert_eq!(
        (
            list["assets"][0]["triangles"].clone(),
            list["assets"][1]["triangles"].clone()
        ),
        (json!(12), json!(48))
    );
    // Imported now, the crate's image goes to the store and the model measures the same.
    let (dir, mut h) = project("assets-old-import");
    let crate_ = fs::read(examples().join("assets-demo/assets/models/crate.glb")).unwrap();
    fs::write(dir.join("downloads/crate.glb"), &crate_).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/crate.glb", "to": "models/crate.glb",
               "license": "CC0-1.0", "author": "The GameCraft project",
               "source_url": "https://example.org/crate"}),
    );
    assert_eq!(done["triangles"], 12);
    assert_eq!(done["textures"].as_array().unwrap().len(), 1);
    let bounds = done["bounds"].clone();
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][0]["bounds"], bounds);
    assert_eq!(list["assets"][0]["triangles"], 12);
    assert_eq!(list["textures"][0]["used_by"], json!(["models/crate.glb"]));
}

#[test]
fn a_world_keeps_its_state_hash_whether_a_model_s_image_is_embedded_or_in_the_store() {
    // Two projects with the same crate: `old` as a pack from before the store keeps it (the
    // file and its record copied by hand, the image embedded), `new` as `asset.import` stores
    // it now (the image a file of the store). A world settles on the same hash in both.
    let (dir, mut h) = project("assets-hash");
    let models = examples().join("assets-demo/assets/models");
    let crate_ = fs::read(models.join("crate.glb")).unwrap();
    let record = fs::read_to_string(models.join("crate.glb.license.json")).unwrap();
    ok(
        &mut h,
        "project.new",
        json!({"path": "old", "id": "old", "name": "Old"}),
    );
    fs::create_dir_all(dir.path().join("old/assets/models")).unwrap();
    fs::write(dir.path().join("old/assets/models/crate.glb"), &crate_).unwrap();
    fs::write(
        dir.path().join("old/assets/models/crate.glb.license.json"),
        &record,
    )
    .unwrap();
    ok(
        &mut h,
        "project.new",
        json!({"path": "new", "id": "new", "name": "New"}),
    );
    fs::write(dir.path().join("downloads/crate.glb"), &crate_).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/crate.glb", "to": "models/crate.glb",
               "license": "CC0-1.0", "author": "The GameCraft project",
               "source_url": "https://example.org/crate"}),
    );
    assert_eq!(done["textures"].as_array().unwrap().len(), 1, "{done}");
    assert!(dir.path().join("new/assets/textures").is_dir());
    assert!(!dir.path().join("old/assets/textures").exists());
    // The same world in each: flat ground, a solid crate at the origin and a walker six metres
    // south of it, walking north for ten seconds.
    let settle = |h: &mut Host, path: &str| {
        ok(h, "project.open", json!({"path": path}));
        ok(
            h,
            "terrain.set",
            json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
        );
        ok(
            h,
            "entity.add",
            json!({"name": "Crate", "position": [0.0, 0.0, 0.0],
                   "components": [{"type": "model", "asset": "models/crate.glb", "solid": true,
                                   "collider": "box"}]}),
        );
        ok(
            h,
            "entity.add",
            json!({"name": "Walker", "position": [0.0, 0.0, 6.0],
                   "components": [{"type": "character"}]}),
        );
        ok(h, "sim.start", json!({}));
        ok(
            h,
            "sim.input",
            json!({"entity": "Walker", "forward": 1, "yaw_deg": 0}),
        );
        ok(h, "sim.step", json!({"ticks": 600}));
        ok(h, "sim.state", json!({}))["hash"].clone()
    };
    let old = settle(&mut h, "old");
    // Both walkers stop against the crate's south face (z = 0.45 + the character's 0.3 m).
    let z_old = z_of(&mut h, "Walker");
    assert!((z_old - 0.75).abs() < 1e-6, "z {z_old}");
    let new = settle(&mut h, "new");
    assert!((z_of(&mut h, "Walker") - z_old).abs() < 1e-6);
    assert_eq!(old, new, "the same world, the same hash");
    // The old pack's file is the one it always was.
    assert_eq!(
        fs::read(dir.path().join("old/assets/models/crate.glb")).unwrap(),
        crate_
    );
}

#[test]
fn the_renderer_is_handed_a_shared_texture_under_its_own_path() {
    let (dir, mut h) = project("assets-provide-texture");
    let (wood, _) = demo_images();
    for (i, m) in ["a", "b"].iter().enumerate() {
        fs::write(
            dir.path().join(format!("downloads/{m}.glb")),
            glb_with_image(&wood, m),
        )
        .unwrap();
        import(
            &mut h,
            &format!("downloads/{m}.glb"),
            &format!("models/{m}.glb"),
        );
        ok(
            &mut h,
            "entity.add",
            json!({"name": m.to_uppercase(), "position": [i * 2, 0, 0],
                   "components": [{"type": "model", "asset": format!("models/{m}.glb")}]}),
        );
    }
    let name = textures(&dir)[0].clone();
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert!(
        got.contains(&(format!("textures/{name}"), wood.len())),
        "{got:?}"
    );
    assert!(
        got.contains(&(
            "models/a.glb".to_string(),
            fs::metadata(dir.join("game/assets/models/a.glb"))
                .unwrap()
                .len() as usize
        )),
        "{got:?}"
    );
}

// ---------------------------------------------------------------- review round

#[test]
fn a_glb_without_a_binary_chunk_imports_and_the_project_reopens() {
    let (dir, mut h) = project("assets-glb-json-only");
    let (wood, _) = demo_images();
    fs::create_dir_all(dir.path().join("downloads/tex")).unwrap();
    let (model, bin) = glb_json_only("tex/wood.png", "house.bin", "house");
    fs::write(dir.path().join("downloads/house.glb"), model).unwrap();
    fs::write(dir.path().join("downloads/house.bin"), bin).unwrap();
    fs::write(dir.path().join("downloads/tex/wood.png"), &wood).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/house.glb", "to": "models/house.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/house"}),
    );
    let name = textures(&dir)[0].clone();
    assert_eq!(
        done["files"],
        json!([
            format!("assets/textures/{name}"),
            format!("assets/textures/{name}.license.json"),
            "assets/models/house.bin",
            "assets/models/house.glb",
            "assets/models/house.glb.license.json"
        ]),
        "{done}"
    );
    // Still a GLB (a JSON chunk only), which the host reads again on the next open.
    let stored = fs::read(dir.path().join("game/assets/models/house.glb")).unwrap();
    assert!(stored.starts_with(b"glTF"));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][0]["triangles"], 1, "{list}");
    assert_eq!(list["textures"][0]["used_by"], json!(["models/house.glb"]));
}

#[test]
fn a_buffer_file_that_held_the_image_is_rewritten_without_it() {
    let (dir, mut h) = project("assets-bin-image");
    let (wood, _) = demo_images();
    // The model's one buffer file holds the geometry and the image.
    let (text, bin) = gltf_with_image_in_buffer(&wood, "house.bin", "house");
    fs::write(dir.path().join("downloads/house.gltf"), &text).unwrap();
    fs::write(dir.path().join("downloads/house.bin"), &bin).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/house.gltf", "to": "models/house.gltf",
               "license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/house"}),
    );
    assert_eq!(done["triangles"], 1, "{done}");
    assert_eq!(done["files"].as_array().unwrap().len(), 5, "{done}");
    let kept = fs::read(dir.path().join("game/assets/models/house.bin")).unwrap();
    assert_eq!(kept.len(), 42, "the geometry alone: {} bytes", kept.len());
    let stored: Value = serde_json::from_str(
        &fs::read_to_string(dir.path().join("game/assets/models/house.gltf")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["buffers"][0]["byteLength"], 42);
    assert_eq!(
        stored["images"][0]["uri"],
        format!("../textures/{}", textures(&dir)[0])
    );
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(list["assets"][0]["triangles"], 1, "{list}");
    assert_eq!(list["assets"][0]["files"][1], "assets/models/house.bin");
}

#[test]
fn a_store_file_replaced_by_hand_is_refused() {
    let (dir, mut h) = project("assets-replaced");
    let (wood, plank) = demo_images();
    fs::write(
        dir.path().join("downloads/a.glb"),
        glb_with_image(&wood, "a"),
    )
    .unwrap();
    fs::write(
        dir.path().join("downloads/b.glb"),
        glb_with_image(&wood, "b"),
    )
    .unwrap();
    import(&mut h, "downloads/a.glb", "models/a.glb");
    let name = textures(&dir)[0].clone();
    // Someone replaced the texture with other bytes under the same name.
    fs::write(
        dir.path().join(format!("game/assets/textures/{name}")),
        &plank,
    )
    .unwrap();
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/b.glb", "to": "models/b.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/models"}),
    );
    assert!(
        e.contains(&format!("textures/{name}")) && e.contains("other bytes"),
        "{e}"
    );
    assert!(
        !dir.path().join("game/assets/models/b.glb").exists(),
        "nothing is written"
    );
}

#[test]
fn a_buffer_outside_the_model_s_folder_is_refused_and_nothing_is_written() {
    let (dir, mut h) = project("assets-buffer-outside");
    let (wood, _) = demo_images();
    // The source model in its own folder, its buffer one folder up.
    fs::create_dir_all(dir.path().join("downloads/src/tex")).unwrap();
    fs::create_dir_all(dir.path().join("downloads/shared")).unwrap();
    let (text, bin) = gltf_with_files("tex/wood.png", "../shared/house.bin", "house");
    fs::write(dir.path().join("downloads/src/house.gltf"), &text).unwrap();
    fs::write(dir.path().join("downloads/shared/house.bin"), &bin).unwrap();
    fs::write(dir.path().join("downloads/src/tex/wood.png"), &wood).unwrap();
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/src/house.gltf", "to": "models/house.gltf",
               "license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org/house"}),
    );
    assert!(
        e.contains("shared/house.bin") && e.contains("beside the model"),
        "{e}"
    );
    // Nothing was written: not the buffer, not the model, not the texture.
    assert!(!dir.path().join("game/assets/shared").exists());
    assert!(!dir.path().join("game/assets/models").exists());
    assert!(!dir.path().join("game/assets/textures").exists());
    let list = ok(&mut h, "asset.list", json!({}));
    assert_eq!(
        (
            list["assets"].as_array().unwrap().len(),
            list["textures"].as_array().unwrap().len()
        ),
        (0, 0)
    );
}

/// A `.gltf` of unit cubes with its buffer beside it: one mesh per count in `boxes` (its
/// cubes side by side), named `<object>_LOD<n>` by `names`, showing `roots`.
fn write_levels(dir: &Path, object: &str, boxes: &[usize], roots: &[usize], extras: Value) {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    for &count in boxes {
        let offset = bin.len();
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for b in 0..count {
            for face in 0..6 {
                for corner in 0..6 {
                    // A unit cube standing on y = 0: six corners per side.
                    let p = cube_corner(face, corner, b);
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                        bin.extend_from_slice(&p[k].to_le_bytes());
                    }
                }
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1,
            "componentType": 5126,
            "count": count * 36,
            "type": "VEC3",
            "min": lo,
            "max": hi
        }));
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": accessors.len() - 1}}]}));
    }
    let nodes: Vec<Value> = boxes
        .iter()
        .enumerate()
        .map(|(level, _)| json!({"name": format!("{object}_LOD{level}"), "mesh": level}))
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{"uri": "thing.bin", "byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors
    });
    if !extras.is_null() {
        doc["asset"]["extras"] = extras;
    }
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("thing.gltf"), serde_json::to_vec(&doc).unwrap()).unwrap();
    fs::write(dir.join("thing.bin"), &bin).unwrap();
    fs::write(
        dir.join("thing.gltf.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
}

/// A model of one triangle with two node animations (`design/clips.md`, *Looping clips and
/// blends*): `spin` (the node's rotation, 2 s) and `wave` (its translation, 1 s), as a GLB in
/// `dir`. `spin`'s `extras.gamecraft` says it loops and blends over 0.3 s; the asset's names
/// `autoplay` as the clip that plays from the start of the world.
fn write_windmill(dir: &Path, autoplay: &str) {
    let f32s = |values: &[f32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut push = |bytes: &[u8], kind: &str, count: usize, bounds: Option<Value>| -> usize {
        let at = bin.len();
        bin.extend_from_slice(bytes);
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": bytes.len()}));
        let mut accessor = json!({
            "bufferView": views.len() - 1, "componentType": 5126, "count": count, "type": kind,
        });
        if let Some(bounds) = bounds {
            accessor["min"] = bounds[0].clone();
            accessor["max"] = bounds[1].clone();
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let position = push(
        &f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
        "VEC3",
        3,
        Some(json!([[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]])),
    );
    let spin_times = push(&f32s(&[0.0, 2.0]), "SCALAR", 2, None);
    let spin_keys = push(
        &f32s(&[0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0]),
        "VEC4",
        2,
        None,
    );
    let wave_times = push(&f32s(&[0.0, 1.0]), "SCALAR", 2, None);
    let wave_keys = push(&f32s(&[0.0, 0.0, 0.0, 0.0, 0.2, 0.0]), "VEC3", 2, None);
    let doc = json!({
        "asset": {"version": "2.0", "extras": {"gamecraft": {"autoplay": autoplay}}},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "sail", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": position}}]}],
        "animations": [
            {
                "name": "spin",
                "extras": {"gamecraft": {"loop": true, "blend_s": 0.3}},
                "channels": [{"sampler": 0, "target": {"node": 0, "path": "rotation"}}],
                "samplers": [{"input": spin_times, "output": spin_keys, "interpolation": "LINEAR"}],
            },
            {
                "name": "wave",
                "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}],
                "samplers": [{"input": wave_times, "output": wave_keys, "interpolation": "LINEAR"}],
            },
        ],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("windmill.glb"),
        glb(&serde_json::to_vec(&doc).unwrap(), &bin),
    )
    .unwrap();
    fs::write(
        dir.join("windmill.glb.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
}

/// A model's row says what its clips and its asset declare in `extras.gamecraft`
/// (`design/clips.md`, *Looping clips and blends*): whether each animation loops and over how
/// many seconds it blends (`blend_s`, null for the engine's own), and the clip the asset
/// autoplays (`autoplay`: the name as the file gives it, whether or not the file has a clip
/// of it; null for none).
#[test]
fn a_model_s_row_says_what_its_clips_loop_and_blend_and_what_it_autoplays() {
    let dir = TempDir::new("assets-clips");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    let row_of = |h: &mut Host| {
        ok(h, "project.open", json!({"path": "demo"}));
        let list = ok(h, "asset.list", json!({}));
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == "models/windmill.glb")
            .cloned()
            .unwrap_or_else(|| panic!("no windmill: {list}"))
    };
    write_windmill(&models, "spin");
    let mut h = host_in(&dir);
    let row = row_of(&mut h);
    assert_eq!(
        row["animations"],
        json!([
            {"name": "spin", "duration_s": 2.0, "channels": 1, "joints": 0, "loop": true, "blend_s": 0.3},
            {"name": "wave", "duration_s": 1.0, "channels": 1, "joints": 0, "loop": false, "blend_s": null}
        ]),
        "{row}"
    );
    assert_eq!(row["autoplay"], json!("spin"), "{row}");
    // The name is the file's, whether or not the file has a clip of it.
    write_windmill(&models, "spn");
    let row = row_of(&mut h);
    assert_eq!(row["autoplay"], json!("spn"), "{row}");
}

/// Corner `corner` (0 to 5) of side `face` of a unit cube at `x = b`, standing on y = 0.
fn cube_corner(face: usize, corner: usize, b: usize) -> [f32; 3] {
    let (axis, sign) = [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ][face];
    let (a, c) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let (u, v) = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 0.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ][corner];
    let mut p = [0.0; 3];
    p[axis] = sign;
    p[a] = u;
    p[c] = v;
    p[0] += b as f32;
    p
}

#[test]
fn a_model_with_levels_of_detail_lists_them_with_their_distances() {
    let dir = TempDir::new("assets-lods");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    write_levels(
        &models,
        "Thing",
        &[3, 2, 1],
        &[0, 1, 2],
        json!({"gamecraft": {"draw_distance_m": 900}}),
    );
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let thing = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "models/thing.gltf")
        .cloned()
        .unwrap();
    assert_eq!(thing["triangles"], 36, "{thing}");
    assert_eq!(thing["lod_source"], "names");
    assert_eq!(thing["lod_warnings"], json!([]));
    let lods = thing["lods"].as_array().unwrap();
    assert_eq!(lods.len(), 3, "{thing}");
    assert_eq!(
        (
            lods[0]["level"].clone(),
            lods[0]["triangles"].clone(),
            lods[1]["triangles"].clone(),
            lods[2]["triangles"].clone()
        ),
        (json!(0), json!(36), json!(24), json!(12))
    );
    // The file says how far it is drawn; from its size (sqrt(11) m across) it changes level
    // at about 11.5 m and 46 m.
    let until: Vec<f64> = lods
        .iter()
        .map(|l| l["until_m"].as_f64().unwrap())
        .collect();
    assert!((11.4..11.6).contains(&until[0]), "{until:?}");
    assert!((45.8..46.1).contains(&until[1]), "{until:?}");
    assert_eq!(thing["draw_distance_m"], 900.0);
    assert_eq!(until[2], 900.0);
    // A broken set says so.
    write_levels(&models, "Thing", &[1, 3], &[0, 1], Value::Null);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let thing = &list["assets"].as_array().unwrap()[2];
    assert_eq!(thing["path"], "models/thing.gltf");
    assert_eq!(thing["lods"].as_array().unwrap().len(), 2);
    assert!(
        thing["lod_warnings"].as_array().unwrap().iter().any(|w| w
            .as_str()
            .unwrap()
            .contains("level 1 has more triangles (36) than level 0 (12)")),
        "{thing}"
    );
    // A level without a mesh is left out; as the last one it ends the model where it would
    // have started, and the rows keep the levels' numbers.
    let file = models.join("thing.gltf");
    let mut doc: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    doc["nodes"] = json!([
        {"name": "Thing_LOD0", "mesh": 0},
        {"name": "Thing_LOD1", "mesh": 1},
        {"name": "Thing_LOD2"}
    ]);
    fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let thing = &list["assets"].as_array().unwrap()[2];
    assert_eq!(thing["path"], "models/thing.gltf");
    let lods = thing["lods"].as_array().unwrap();
    assert_eq!(lods.len(), 2, "{thing}");
    assert_eq!(
        (lods[0]["level"].clone(), lods[1]["level"].clone()),
        (json!(0), json!(1))
    );
    assert_eq!(thing["draw_distance_m"], lods[1]["until_m"]);
    assert!(thing["lod_warnings"].as_array().unwrap().iter().any(|w| {
        w.as_str()
            .unwrap()
            .contains("level 2 has no geometry and is left out: nothing of the model is drawn")
    }));
}

#[test]
fn asset_list_names_a_model_s_nodes_and_what_each_of_its_sockets_hides_and_covers() {
    let dir = TempDir::new("assets-nodes");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    write_levels(
        &models,
        "Thing",
        &[3, 2, 1],
        &[0, 1, 2],
        json!({"gamecraft": {"draw_distance_m": 900}}),
    );
    // A second model of the same levels, with a socket beside them that hides the thing, and
    // a rail socket that covers that one while something is mounted on it (and names a socket
    // the model has not: said, and left out).
    let mut doc: Value =
        serde_json::from_slice(&fs::read(models.join("thing.gltf")).unwrap()).unwrap();
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "socket_side", "extras": {"gamecraft": {"hides": ["Thing"]}}}));
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "socket_rail",
        "extras": {"gamecraft": {"hides": ["Thing"], "covers": ["side", "nope"]}}
    }));
    doc["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(3));
    doc["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(4));
    doc["buffers"][0]["uri"] = json!("threaded.bin");
    fs::write(
        models.join("threaded.gltf"),
        serde_json::to_vec(&doc).unwrap(),
    )
    .unwrap();
    fs::copy(models.join("thing.bin"), models.join("threaded.bin")).unwrap();
    fs::write(
        models.join("threaded.gltf.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let asset = |path: &str| {
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .cloned()
            .unwrap_or_else(|| panic!("no asset {path}: {list}"))
    };
    let threaded = asset("models/threaded.gltf");
    assert_eq!(
        threaded["nodes"],
        json!([
            "Thing_LOD0",
            "Thing_LOD1",
            "Thing_LOD2",
            "socket_side",
            "socket_rail"
        ]),
        "{threaded}"
    );
    assert_eq!(threaded["sockets"], json!(["rail", "side"]), "{threaded}");
    assert_eq!(
        threaded["hides"],
        json!({"rail": ["Thing"], "side": ["Thing"]}),
        "{threaded}"
    );
    assert_eq!(threaded["covers"], json!({"rail": ["side"]}), "{threaded}");
    assert_eq!(
        threaded["lod_warnings"],
        json!([
            "node 4 (`socket_rail`): extras.gamecraft.covers names what is not another socket \
             of this model (`nope`); they are ignored"
        ]),
        "{threaded}"
    );
    assert_eq!(
        threaded["triangles"], 36,
        "the declaration hides nothing by itself"
    );
    let thing = asset("models/thing.gltf");
    assert_eq!(
        thing["nodes"],
        json!(["Thing_LOD0", "Thing_LOD1", "Thing_LOD2"]),
        "{thing}"
    );
    assert_eq!(thing["sockets"], json!([]), "{thing}");
    assert_eq!(
        thing["hides"],
        json!({}),
        "no socket declares anything: {thing}"
    );
    assert_eq!(thing["covers"], json!({}), "{thing}");
    // The host hands the declaration over with the sockets it measured.
    let sockets = h
        .session()
        .current_world()
        .model_sockets("models/threaded.gltf")
        .cloned()
        .expect("the sockets are measured");
    assert_eq!(sockets["side"].hides, vec!["Thing".to_string()]);
    assert!(sockets["side"].covers.is_empty());
    assert_eq!(sockets["rail"].covers, vec!["side".to_string()]);
}

#[test]
fn asset_list_shows_a_model_s_skeleton_and_its_animations() {
    let dir = TempDir::new("assets-skin");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    fs::write(models.join("plank.glb"), skinned_plank()).unwrap();
    fs::write(
        models.join("plank.glb.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let asset = |path: &str| {
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .cloned()
            .unwrap_or_else(|| panic!("no asset {path}: {list}"))
    };
    let plank = asset("models/plank.glb");
    assert_eq!(
        plank["skeleton"],
        json!({
            "skins": [{"name": "PlankSkin", "joints": 2, "root": "Armature", "depth": 1, "refused": null}],
            "joints": 2,
            "root": "Armature",
            "depth": 1,
            "names": ["joint_a", "joint_b"],
            "influences": 2,
            "bind_is_rest": true,
            "warnings": [],
        }),
        "{plank}"
    );
    assert_eq!(
        plank["animations"],
        json!([
            {"name": "nod", "duration_s": 1.5, "channels": 1, "joints": 1, "loop": false, "blend_s": null}
        ]),
        "{plank}"
    );
    assert_eq!(plank["autoplay"], json!(null), "{plank}");
    // Measured in the bind pose, which is the rest pose here: the raw positions (single
    // precision, as the file gives them).
    let max = plank["bounds"]["max"].as_array().unwrap();
    assert_eq!(plank["bounds"]["min"], json!([0.0, 0.0, 0.0]), "{plank}");
    for (got, want) in max.iter().zip([2.0f64, 0.2, 0.1]) {
        assert!((got.as_f64().unwrap() - want).abs() < 1e-6, "{plank}");
    }
    assert_eq!(plank["triangles"], 12);
    assert_eq!(plank["warnings"], json!([]), "{plank}");
    // A model without skins has no skeleton and no animations.
    let crate_ = asset("models/crate.glb");
    assert_eq!(crate_["skeleton"], json!(null), "{crate_}");
    assert_eq!(crate_["animations"], json!([]), "{crate_}");
    // The socket under the joint says so, and `attachment.list` shows it once an entity
    // shows the model.
    let sockets = h
        .session()
        .current_world()
        .model_sockets("models/plank.glb")
        .cloned()
        .expect("the sockets are measured");
    assert_eq!(sockets["hand"].joint.as_deref(), Some("joint_b"));
    let added = ok(
        &mut h,
        "entity.add",
        json!({"name": "Plank", "position": [0, 0, 0], "components": [
            {"type": "model", "asset": "models/plank.glb"}]}),
    );
    let id = added["id"].clone();
    let tree = ok(&mut h, "attachment.list", json!({"entity": id}));
    assert_eq!(tree["entities"][0]["sockets"], json!(["hand"]));
    assert_eq!(
        tree["entities"][0]["under_joint"],
        json!({"hand": "joint_b"})
    );
}

#[test]
fn asset_list_names_the_reticles_a_model_declares_and_what_is_broken_in_them() {
    let dir = TempDir::new("assets-reticles");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    write_levels(&models, "Tube", &[1], &[0], Value::Null);
    let tube: Value =
        serde_json::from_slice(&fs::read(models.join("thing.gltf")).unwrap()).unwrap();
    // An optic: the tube, and a node inside its front that declares the reticle.
    let optic = |reticle: Value, file: &str| {
        let mut doc = tube.clone();
        doc["nodes"].as_array_mut().unwrap().push(json!({
            "name": "reticle",
            "translation": [0.0, 0.25, -0.5],
            "extras": {"gamecraft": {"reticle": reticle}},
        }));
        doc["scenes"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!(1));
        doc["buffers"][0]["uri"] = json!(format!("{file}.bin"));
        fs::write(
            models.join(format!("{file}.gltf")),
            serde_json::to_vec(&doc).unwrap(),
        )
        .unwrap();
        fs::copy(models.join("thing.bin"), models.join(format!("{file}.bin"))).unwrap();
        fs::write(
            models.join(format!("{file}.gltf.license.json")),
            r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
        )
        .unwrap();
    };
    optic(
        json!({
            "shape": "dot",
            "radius_moa": 2,
            "color_srgb": [255, 40, 30],
            "brightness": 0.8,
            "aperture_m": 0.013,
        }),
        "optic",
    );
    // The same optic with a radius that is not a number: the default, and a warning.
    optic(json!({"radius_moa": "big", "aperture_m": 0.013}), "broken");
    // A node whose reticle cannot be drawn: a warning, and none.
    optic(json!({"shape": "ring", "aperture_m": 0.013}), "ring");
    // An optic that declares its focus: through it the view does not zoom, and the weapon is
    // held to a quarter of its sway (`design/held-weapon.md`, *Focus*).
    optic(
        json!({"aperture_m": 0.013, "focus_zoom": 1.0, "focus_steady": 0.25}),
        "focused",
    );
    // One whose focus is out of range or not a number: the defaults, and a warning each.
    optic(
        json!({"aperture_m": 0.013, "focus_zoom": 0.2, "focus_steady": "lots"}),
        "badfocus",
    );
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let asset = |path: &str| {
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .cloned()
            .unwrap_or_else(|| panic!("no asset {path}: {list}"))
    };
    let sight = asset("models/optic.gltf");
    assert_eq!(
        sight["reticles"],
        json!([{
            "node": "reticle",
            "shape": "dot",
            "radius_moa": 2.0,
            "color_srgb": [255, 40, 30],
            "brightness": 0.8,
            "aperture_m": 0.013,
            "position": [0.0, 0.25, -0.5],
            "axis": [0.0, 0.0, -1.0],
            "focus_zoom": 0.67,
            "focus_steady": 1.0,
        }]),
        "{sight}"
    );
    assert_eq!(
        sight["held"]["lens_focus"],
        json!({"zoom": 0.67, "steady": 1.0}),
        "nothing declared: the defaults, with the lens"
    );
    assert_eq!(sight["warnings"], json!([]), "{sight}");
    assert_eq!(sight["triangles"], 12, "the declaration draws no triangle");
    assert_eq!(asset("models/crate.glb")["reticles"], json!([]));
    let broken = asset("models/broken.gltf");
    assert_eq!(broken["reticles"][0]["radius_moa"], json!(2.0), "{broken}");
    assert_eq!(broken["reticles"][0]["brightness"], json!(0.8), "{broken}");
    let warnings = broken["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{broken}");
    assert!(
        warnings[0]
            .as_str()
            .unwrap()
            .contains("extras.gamecraft.reticle.radius_moa"),
        "{warnings:?}"
    );
    let ring = asset("models/ring.gltf");
    assert_eq!(ring["reticles"], json!([]), "{ring}");
    let warning = ring["warnings"][0].as_str().unwrap();
    assert!(
        warning.contains("extras.gamecraft.reticle.shape") && warning.contains("\"ring\""),
        "{warning}"
    );
    // The focus round-trips: what the file declares is what the listing says.
    let focused = asset("models/focused.gltf");
    assert_eq!(
        (
            focused["reticles"][0]["focus_zoom"].clone(),
            focused["reticles"][0]["focus_steady"].clone(),
            focused["held"]["lens_focus"].clone(),
            focused["warnings"].clone()
        ),
        (
            json!(1.0),
            json!(0.25),
            json!({"zoom": 1.0, "steady": 0.25}),
            json!([])
        ),
        "{focused}"
    );
    let bad = asset("models/badfocus.gltf");
    assert_eq!(
        bad["reticles"][0]["focus_zoom"],
        json!(0.67),
        "out of range: refused, the default"
    );
    assert_eq!(
        bad["reticles"][0]["focus_steady"],
        json!(1.0),
        "not a number: refused, the default"
    );
    assert_eq!(
        bad["held"]["lens_focus"],
        json!({"zoom": 0.67, "steady": 1.0})
    );
    let warnings = bad["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    for (field, said) in [
        ("focus_zoom", "is 0.2, not a number from 0.3 to 1"),
        ("focus_steady", "is \"lots\", not a number from 0 to 1"),
    ] {
        let warning = warnings
            .iter()
            .filter_map(Value::as_str)
            .find(|w| w.contains(&format!("extras.gamecraft.reticle.{field}")))
            .unwrap_or_else(|| panic!("no warning names {field}: {warnings:?}"));
        assert!(
            warning.contains(said) && warning.contains("default"),
            "{warning}"
        );
    }
}

// ------------------------------------------------- a road's images are assets

#[test]
fn a_road_s_images_are_assets_like_a_model_s_textures() {
    let (dir, mut h) = project("assets-road");
    fs::write(dir.join("downloads/asphalt.png"), common::PNG_1X1).unwrap();
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/asphalt.png", "to": "roads/asphalt.png", "license": "CC-BY-4.0",
               "author": "Ada", "source_url": "https://example.org/asphalt", "title": "Asphalt"}),
    );
    assert_eq!(done["asset"], "roads/asphalt.png");
    assert_eq!(done["triangles"], Value::Null);
    assert_eq!(done["bounds"], Value::Null);
    assert_eq!(done["textures"], json!([]));
    assert_eq!(done["license"], "CC-BY-4.0");
    assert_eq!(done["bytes"], common::PNG_1X1.len());
    assert_eq!(
        done["files"],
        json!([
            "assets/roads/asphalt.png",
            "assets/roads/asphalt.png.license.json"
        ])
    );
    assert_eq!(
        fs::metadata(dir.join("game/assets/roads/asphalt.png"))
            .unwrap()
            .len() as usize,
        common::PNG_1X1.len()
    );
    let record =
        fs::read_to_string(dir.join("game/assets/roads/asphalt.png.license.json")).unwrap();
    assert!(
        record.contains("\"CC-BY-4.0\"") && record.contains("Ada"),
        "{record}"
    );
    // A road names it, and an image no pack has.
    let id = ok(
        &mut h,
        "entity.add",
        json!({"name": "Lane", "position": [0, 0, 0],
               "components": [{"type": "road", "points": [[0, 0], [10, 0]],
                               "material": {"base": "roads/asphalt.png", "normal": "textures/0123abcd.png"}}]}),
        )["id"]
        .as_u64()
        .unwrap();
    let list = ok(&mut h, "asset.list", json!({}));
    let asset = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "roads/asphalt.png")
        .unwrap_or_else(|| panic!("{list}"));
    // An image is an asset of its own kind, a road's as a decal's.
    assert_eq!(asset["kind"], "image");
    assert_eq!(asset["license"], "CC-BY-4.0");
    assert_eq!(asset["author"], "Ada");
    assert_eq!(asset["title"], "Asphalt");
    assert_eq!(asset["used_by"], 1);
    assert_eq!(asset["triangles"], Value::Null);
    assert_eq!(asset["files"], json!(["assets/roads/asphalt.png"]));
    assert_eq!(
        list["missing"],
        json!([{"asset": "textures/0123abcd.png", "entities": [id]}])
    );
    // Credited, as a model's textures are.
    let credits = ok(&mut h, "asset.credits", json!({}));
    let text = credits["text"].as_str().unwrap();
    assert!(
        text.contains("\"Asphalt\" by Ada, CC BY 4.0") && text.contains("example.org/asphalt"),
        "{text}"
    );
    // Handed to the renderer once, under its own path; an export needs it with its record.
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got.contains(&("roads/asphalt.png".to_string(), common::PNG_1X1.len())));
    let out = ok(&mut h, "project.export", json!({"path": "lane.gamecraft"}));
    let needs = out["needs"].as_array().unwrap();
    assert!(
        needs.contains(&json!("assets/roads/asphalt.png"))
            && needs.contains(&json!("assets/roads/asphalt.png.license.json")),
        "{out}"
    );
    // The file is there again when the project is reopened.
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    assert!(
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["path"] == "roads/asphalt.png"),
        "{list}"
    );
    // What is refused, before anything is written.
    fs::write(dir.join("downloads/fake.png"), b"not a png at all").unwrap();
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/fake.png", "to": "roads/fake.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("not a png image"), "{e}");
    assert!(!dir.join("game/assets/roads/fake.png").exists());
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/asphalt.png", "to": "textures/x.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("texture store"), "{e}");
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/asphalt.png", "to": "roads/a.jpg", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("must end in .jpg"), "{e}");
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/asphalt.png", "to": "roads/asphalt.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    assert!(e.contains("exists already"), "{e}");
    assert!(!dir.join("game/assets/roads/a.jpg").exists());
    // A road's image without its licence record: the pack is refused, naming it.
    fs::remove_file(dir.join("game/assets/roads/asphalt.png.license.json")).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("asphalt.png") && e.contains("has no licence record"),
        "{e}"
    );
}

#[test]
fn a_terrain_layer_s_images_are_assets_no_entity_uses() {
    let (dir, mut h) = project("assets-layer");
    fs::write(dir.join("downloads/turf.png"), common::PNG_1X1).unwrap();
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/turf.png", "to": "terrain/turf.png",
               "license": "CC-BY-4.0", "author": "Ada",
               "source_url": "https://example.org/turf", "title": "Turf"}),
    );
    let layers = |material: Value| {
        json!({"layers": [
            {"name": "grass", "color": [0.1, 0.2, 0.05], "material": material},
            {"name": "rock", "color": [0.3, 0.3, 0.3], "roughness": 0.8},
            {"name": "dirt", "color": [0.2, 0.15, 0.095]}
        ]})
    };
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut h,
        "terrain.layers",
        layers(json!({"base": "terrain/turf.png"})),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    let asset = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "terrain/turf.png")
        .unwrap_or_else(|| panic!("{list}"));
    // Used by no entity, by a layer; credited as the rest.
    assert_eq!(asset["used_by"], 0);
    assert_eq!(asset["used_by_layers"], json!(["grass"]));
    assert!(
        !list["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| { m["asset"] == "terrain/turf.png" })
    );
    let credits = ok(&mut h, "asset.credits", json!({}));
    assert!(
        credits["text"]
            .as_str()
            .unwrap()
            .contains("\"Turf\" by Ada, CC BY 4.0"),
        "{credits}"
    );
    // Handed to the renderer once, under its own path; an export needs it with its record.
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert!(
        got.contains(&("terrain/turf.png".to_string(), common::PNG_1X1.len())),
        "{got:?}"
    );
    // An image imported and named after the first picture is handed over at the next one:
    // a layer is no entity, so the walk of the changed entities would miss it.
    fs::write(dir.join("downloads/stones.png"), common::PNG_1X1).unwrap();
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/stones.png", "to": "terrain/stones.png", "license": "CC0-1.0",
               "author": "Ada", "source_url": "x"}),
    );
    ok(
        &mut h,
        "terrain.layers",
        layers(json!({"base": "terrain/turf.png", "normal": "terrain/stones.png"})),
    );
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let got = given.borrow().clone();
    assert!(
        got.contains(&("terrain/stones.png".to_string(), common::PNG_1X1.len())),
        "{got:?}"
    );
    // A layer's image no pack has is missing, used by no entity, and the rest is still needed.
    ok(
        &mut h,
        "terrain.layers",
        json!({"layers": [
            {"name": "grass", "color": [0.1, 0.2, 0.05],
             "material": {"base": "terrain/turf.png", "normal": "terrain/stones.png"}},
            {"name": "rock", "color": [0.3, 0.3, 0.3], "roughness": 0.8,
             "material": {"base": "terrain/nowhere.png"}},
            {"name": "dirt", "color": [0.2, 0.15, 0.095]}
        ]}),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    assert!(
        list["missing"]
            .as_array()
            .unwrap()
            .contains(&json!({"asset": "terrain/nowhere.png", "entities": []})),
        "{list}"
    );
    let out = ok(&mut h, "project.export", json!({"path": "field.gamecraft"}));
    let needs = out["needs"].as_array().unwrap();
    assert!(
        needs.contains(&json!("assets/terrain/turf.png"))
            && needs.contains(&json!("assets/terrain/turf.png.license.json"))
            && needs.contains(&json!("assets/terrain/stones.png")),
        "{out}"
    );
    // An OFL image is for fonts: a layer that names one is refused by the asset commands,
    // naming the field.
    fs::write(dir.join("downloads/font.png"), common::PNG_1X1).unwrap();
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/font.png", "to": "terrain/font.png", "license": "OFL-1.1",
               "author": "Ada", "source_url": "x"}),
    );
    ok(
        &mut h,
        "terrain.layers",
        layers(json!({"base": "terrain/font.png"})),
    );
    let e = err(&mut h, "asset.list", json!({}));
    assert!(
        e.contains("font.png") && e.contains("terrain.layers[0].material.base"),
        "{e}"
    );
    ok(
        &mut h,
        "terrain.layers",
        layers(json!({"base": "terrain/turf.png", "normal": "terrain/stones.png"})),
    );
    // An image without its licence record: the pack is refused, naming it.
    fs::remove_file(dir.join("game/assets/terrain/turf.png.license.json")).unwrap();
    let e = err(&mut h, "project.open", json!({"path": "game"}));
    assert!(
        e.contains("turf.png") && e.contains("has no licence record"),
        "{e}"
    );
}

#[test]
fn ofl_bitmap_fonts_are_credited_and_restricted_to_font_fields() {
    let (dir, mut h) = demo("ofl-fonts");
    let path = "font.png";
    fs::write(dir.join("demo/assets/font.png"), b"atlas").unwrap();
    let record = json!({
        "license": "OFL-1.1", "author": "Ada", "title": "Digits",
        "source_url": "https://example.org/font", "copyright": "Copyright 2026 Ada"
    });
    let parsed = gamecraft_project::AssetRecord::parse(&record.to_string(), "font.png").unwrap();
    assert_eq!(parsed.license.id(), "OFL-1.1");
    fs::write(
        dir.join("demo/assets/font.png.license.json"),
        record.to_string(),
    )
    .unwrap();

    let manifest = dir.join("demo/pack.json");
    let mut pack: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    pack["maps"] = json!([{
        "name": "sheet", "image": "map.png", "font": {"image": path, "chars": "0123456789"},
        "world_to_image": {"a": [0, 0], "b": [10, 0], "a_px": [0, 0], "b_px": [10, 0]},
        "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}
    }]);
    fs::write(&manifest, pack.to_string()).unwrap();
    let prefab = dir.join("demo/prefabs/font_fixture.json");
    fs::create_dir_all(prefab.parent().unwrap()).unwrap();
    fs::write(
        &prefab,
        json!({"id": "font_fixture", "components": [{
            "type": "model", "asset": "models/crate.glb", "attachments": [{
                "socket": "mount", "asset": "models/crate.glb",
                "held_view": {"zoom": 2, "font": {"image": path, "chars": "0123456789"}}
            }]
        }]})
        .to_string(),
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let credits = ok(&mut h, "asset.credits", json!({}));
    for expected in [
        "Digits",
        "Ada",
        "SIL OFL 1.1",
        "https://openfontlicense.org",
        "https://example.org/font",
        "Copyright 2026 Ada",
    ] {
        assert!(
            credits["text"].as_str().unwrap().contains(expected),
            "{credits}"
        );
    }

    assert_eq!(credits["assets"][0]["copyright"], "Copyright 2026 Ada");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Invalid decal", "position": [0, 0, 0],
               "components": [{"type": "decal", "image": path, "size_m": [1, 1]}]}),
    );
    let problem = err(&mut h, "asset.list", json!({}));
    assert!(
        problem.contains(path) && problem.contains("decal.image"),
        "{problem}"
    );

    pack["maps"][0]["image"] = json!(path);
    fs::write(&manifest, pack.to_string()).unwrap();
    let problem = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(
        problem.contains(path)
            && problem.contains("maps[0].image")
            && problem.contains("OFL-1.1 covers fonts"),
        "{problem}"
    );

    pack["maps"][0]["image"] = json!("map.png");
    fs::write(&manifest, pack.to_string()).unwrap();
    fs::write(
        dir.join("demo/assets/model.gltf"),
        json!({
            "asset": {"version": "2.0"}, "images": [{"uri": path}]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        dir.join("demo/assets/model.gltf.license.json"),
        json!({"license": "CC0-1.0", "author": "Ada", "source_url": "fixture"}).to_string(),
    )
    .unwrap();
    let problem = err(&mut h, "project.open", json!({"path": "demo"}));
    assert!(
        problem.contains(path)
            && problem.contains("model.gltf")
            && problem.contains("images[0].uri")
            && problem.contains("OFL-1.1 covers fonts"),
        "{problem}"
    );
}

/// `asset.list`'s `warnings` say what a model's file leaves out, in the words of `model.check`
/// (`design/projects.md`, *What a glTF file may assume*): an extension the engine does not
/// read. Nothing is left out silently. The file's emissive texture is read (2026-12-06): it
/// is `model.check`'s `emissive` texture of the material and no warning.
#[test]
fn asset_list_says_what_a_model_s_file_leaves_out() {
    let dir = TempDir::new("assets-features");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    let whole = glb_with_image(
        &embedded_image(&fs::read(models.join("crate.glb")).unwrap()),
        "lamp",
    );
    let json_len = u32::from_le_bytes(whole[12..16].try_into().unwrap()) as usize;
    let mut doc: Value = serde_json::from_slice(&whole[20..20 + json_len]).unwrap();
    let bin = whole[20 + json_len + 8..].to_vec();
    let material = &mut doc["materials"][0];
    material["name"] = json!("lamp");
    material["emissiveFactor"] = json!([1.0, 0.1, 0.0]);
    material["emissiveTexture"] = material["pbrMetallicRoughness"]["baseColorTexture"].clone();
    doc["extensionsUsed"] = json!(["KHR_materials_unlit"]);
    fs::write(
        models.join("lamp.glb"),
        glb(&serde_json::to_vec(&doc).unwrap(), &bin),
    )
    .unwrap();
    fs::write(
        models.join("lamp.glb.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let lamp = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "models/lamp.glb")
        .cloned()
        .unwrap_or_else(|| panic!("no asset models/lamp.glb: {list}"));
    assert_eq!(lamp["problem"], json!(null), "{lamp}");
    let unlit = "the file uses the extension `KHR_materials_unlit`, which the engine does not \
                read: an unlit material is drawn as a lit one; export without it";
    assert_eq!(lamp["warnings"], json!([unlit]), "{lamp}");
    // `model.check` says the same of the file, with the file named.
    let report = ok(
        &mut h,
        "model.check",
        json!({"path": "demo/assets/models/lamp.glb"}),
    );
    assert_eq!(report["verdict"], json!("drawn_with_problems"), "{report}");
    assert_eq!(
        report["extensions"]["left_out"],
        json!(["KHR_materials_unlit"])
    );
    // The emissive texture is read: reported among the material's textures, no problem.
    assert_eq!(
        report["materials"][0]["textures"]["emissive"],
        json!("image 0")
    );
    assert_eq!(report["materials"][0]["name"], json!("lamp"));
    let problems = report["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    for (problem, warning) in problems.iter().zip([unlit]) {
        let problem = problem.as_str().unwrap();
        assert!(
            problem.ends_with(warning) && problem.starts_with("demo/assets/models/lamp.glb: "),
            "{problem}"
        );
    }
}

#[test]
fn an_import_for_a_vehicle_says_what_its_model_has_and_refuses_nothing() {
    let (dir, mut h) = project("assets-vehicle");
    // A model with two of a car's four wheels and a socket no seat has: imported all the same.
    let nodes: Vec<(&str, [f64; 3])> =
        ["hub_0", "wheel_0", "hub_1", "wheel_1", "socket_seat_gunner"]
            .iter()
            .enumerate()
            .map(|(i, name)| (*name, [i as f64, 0.0, 0.0]))
            .collect();
    fs::write(dir.join("downloads/car.glb"), named_nodes_glb(&nodes)).unwrap();
    let vehicle = json!({
        "wheels": [{"position": [-0.8, 0, -1.3], "steer": true}, {"position": [0.8, 0, -1.3], "steer": true},
                   {"position": [-0.8, 0, 1.3], "drive": true}, {"position": [0.8, 0, 1.3], "drive": true}],
        "seats": [{"id": "driver", "position": [-0.4, 0.5, 0], "exit": [-1.5, 0, 0]}],
    });
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/car.glb", "to": "vehicles/car.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/car", "vehicle": vehicle}),
    );
    assert!(dir.join("game/assets/vehicles/car.glb").is_file(), "{done}");
    let v = &done["vehicle"];
    assert_eq!(v["wheels"].as_array().unwrap().len(), 4, "{done}");
    assert_eq!(v["wheels"][0]["wheel"], "wheel_0");
    assert_eq!(v["wheels"][3]["wheel"], Value::Null, "{done}");
    assert_eq!(v["seats"][0]["seat"], Value::Null, "{done}");
    let problems: Vec<&str> = v["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("vehicles/car.glb has no node `wheel_2`")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("seat socket `socket_seat_gunner`")
                && p.contains("nearest is `socket_seat_driver`")),
        "{problems:?}"
    );
    // Without `vehicle`, nothing of the kind is said.
    let done = ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/car.glb", "to": "vehicles/again.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/car"}),
    );
    assert!(done.get("vehicle").is_none(), "{done}");
    // A bad `vehicle` is refused before anything is written.
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "downloads/car.glb", "to": "vehicles/third.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/car", "vehicle": {"wheels": []}}),
    );
    assert!(e.contains("`vehicle.wheels` is empty"), "{e}");
    assert!(!dir.join("game/assets/vehicles/third.glb").exists());
}

// ------------------------------------------------------------------------ late assets

/// A project whose pack has a file for every way an entity can name one, a rifle in the world,
/// and pictures that remember what they are handed.
fn late_project(tag: &str) -> (TempDir, Host, Handed) {
    let (dir, mut h) = rifle_and_sight(tag);
    let (wood, _) = demo_images();
    for name in ["slot", "gear", "spawned", "case", "case2"] {
        let file = format!("downloads/{name}.glb");
        fs::write(dir.join(&file), glb_with_image(&wood, name)).unwrap();
        import(&mut h, &file, &format!("models/{name}.glb"));
    }
    fs::write(dir.join("downloads/image.png"), PNG_1X1).unwrap();
    for name in ["decal", "road", "wall", "arrow", "town", "icon", "overlay"] {
        import(&mut h, "downloads/image.png", &format!("images/{name}.png"));
    }
    fs::write(
        dir.join("game/markings.json"),
        r#"{"markings": [{"id": "arrow", "image": "images/arrow.png", "width_m": 0.5}]}"#,
    )
    .unwrap();
    fs::write(
        dir.join("game/ammo.json"),
        r#"{"ammo": [
            {"id": "blank", "name": "Blank", "calibre": "standard", "fires": "blank",
             "case": {"asset": "models/case.glb"}},
            {"id": "other", "name": "Other", "calibre": "standard", "fires": "blank",
             "case": {"asset": "models/case2.glb"}}]}"#,
    )
    .unwrap();
    ok(&mut h, "project.open", json!({"path": "game"}));
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    ok(
        &mut h,
        "sheet.add",
        json!({"name": "town", "image": "images/town.png", "grid": [1, 1]}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Soldier", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "model", "asset": "models/rifle.glb"}]}),
    );
    let given = Rc::new(RefCell::new(Vec::new()));
    let h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    (dir, h, given)
}

/// One picture; every file handed over for it but the shared textures of the models.
fn files_of_a_picture(h: &mut Host, given: &Handed) -> BTreeSet<String> {
    let before = given.borrow().len();
    ok(h, "view.render", json!({"width": 32, "height": 32}));
    given
        .borrow()
        .iter()
        .skip(before)
        .map(|(path, _)| path.clone())
        .filter(|path| !path.starts_with("textures/"))
        .collect()
}

/// A weapon slot with a model and a sight mounted on it.
fn weapon() -> Value {
    json!({"type": "weapons", "slots": [{
        "name": "rifle", "launcher": {}, "model": "models/slot.glb", "held_socket": "hand_r",
        "attachments": [{"socket": "top", "asset": "models/sight.glb"}]}]})
}

/// Every way an entity names a file of the pack, as the components that do, with the files.
fn ways() -> Vec<(&'static str, Value, Vec<&'static str>)> {
    let on_rifle = |more: Value| {
        let mut model = json!({"type": "model", "asset": "models/rifle.glb"});
        for (key, value) in more.as_object().unwrap() {
            model[key] = value.clone();
        }
        model
    };
    let road = |more: Value| {
        let mut road = json!({"type": "road", "points": [[0, 0], [10, 0]]});
        for (key, value) in more.as_object().unwrap() {
            road[key] = value.clone();
        }
        json!([road])
    };
    vec![
        (
            "a model",
            json!([{"type": "model", "asset": "models/spawned.glb"}]),
            vec!["models/spawned.glb"],
        ),
        (
            "attachments, one on another",
            json!([on_rifle(
                json!({"attachments": [{"socket": "top", "asset": "models/sight.glb",
                "attachments": [{"socket": "eye", "asset": "models/lens.glb"}]}]})
            )]),
            vec!["models/sight.glb", "models/lens.glb"],
        ),
        (
            "an attachment's held view",
            json!([on_rifle(
                json!({"attachments": [{"socket": "top", "asset": "models/sight.glb",
                "held_view": {"zoom": 2, "overlay": "images/overlay.png"}}]})
            )]),
            vec!["models/sight.glb", "images/overlay.png"],
        ),
        (
            "gear",
            json!([{"type": "character"}, on_rifle(json!({"wears": [
                {"id": "vest", "slot": "armour", "mesh": "models/gear.glb"}]}))]),
            vec!["models/gear.glb"],
        ),
        (
            "a weapon slot with a mount",
            json!([{"type": "character"}, on_rifle(json!({})), weapon()]),
            vec!["models/slot.glb", "models/sight.glb"],
        ),
        (
            "the cases of a launcher's rounds",
            json!([on_rifle(json!({})), {"type": "launcher", "ammo": "blank",
                "pattern": [{"ammo": "other", "n": 1}]}]),
            vec!["models/case.glb", "models/case2.glb"],
        ),
        (
            "the cases of a magazine's rounds",
            json!([{"type": "item"}, {"type": "magazine", "capacity": 5,
                "rounds": [{"ammo": "other", "n": 5}]}]),
            vec!["models/case2.glb"],
        ),
        (
            "an item's icon and model",
            json!([{"type": "item", "icon": "images/icon.png"},
                {"type": "model", "asset": "models/spawned.glb"}]),
            vec!["images/icon.png", "models/spawned.glb"],
        ),
        (
            "an item's view of its own",
            json!([{"type": "item", "mass_kg": 0.5, "held_view": {"zoom": 2,
                "overlay": "images/overlay.png"}}]),
            vec!["images/overlay.png"],
        ),
        (
            "a decal",
            json!([{"type": "decal", "image": "images/decal.png", "size_m": [1, 1]}]),
            vec!["images/decal.png"],
        ),
        (
            "a road's material",
            road(json!({"material": {"base": "images/road.png"}})),
            vec!["images/road.png"],
        ),
        (
            "a road's wall",
            road(json!({"flatten": {"shoulder_m": 2, "wall": {"above_m": 0.5,
                "material": {"base": "images/wall.png"}}}})),
            vec!["images/wall.png"],
        ),
        (
            "a road's marking",
            road(json!({"markings": [{"kind": "arrow"}]})),
            vec!["images/arrow.png"],
        ),
        (
            "a sprite",
            json!([{"type": "sprite", "sheet": "town", "size_m": [1, 1]}]),
            vec!["images/town.png"],
        ),
    ]
}

/// The bug of 2026-12-23: a weapon given through `weapons` after a picture was drawn as a
/// magenta box, its file never handed over.
#[test]
fn a_weapon_given_after_a_picture_is_handed_over_edited_or_playing() {
    for playing in [false, true] {
        let (_dir, mut h, given) = late_project("late-weapon");
        if playing {
            ok(&mut h, "sim.start", json!({}));
        }
        let first = files_of_a_picture(&mut h, &given);
        assert!(!first.contains("models/slot.glb"), "{first:?}");
        ok(
            &mut h,
            "entity.set_component",
            json!({"id": "Soldier", "component": weapon()}),
        );
        assert_eq!(
            files_of_a_picture(&mut h, &given),
            BTreeSet::from(["models/slot.glb".into(), "models/sight.glb".into()]),
            "playing: {playing}"
        );
        assert!(files_of_a_picture(&mut h, &given).is_empty(), "once");
    }
}

/// Whatever way an entity names a file, one that comes after a picture has it handed over at
/// the next, and one that was there before the first picture too: the look over what changed
/// and the look over the world find the same.
#[test]
fn every_way_an_entity_names_a_file_is_found_late_and_at_the_first_look() {
    let mut wrong = Vec::new();
    for (way, components, files) in ways() {
        let expected: BTreeSet<String> = files.iter().map(|f| f.to_string()).collect();
        let entity = json!({"name": "Late", "position": [0, 0, 4], "components": components});
        let (_dir, mut h, given) = late_project("late-ways");
        files_of_a_picture(&mut h, &given);
        ok(&mut h, "entity.add", entity.clone());
        let late = files_of_a_picture(&mut h, &given);
        let (_dir, mut h, given) = late_project("late-ways-first");
        ok(&mut h, "entity.add", entity);
        let mut first = files_of_a_picture(&mut h, &given);
        first.remove("models/rifle.glb");
        for (look, got) in [("late", late), ("first", first)] {
            if got != expected {
                wrong.push(format!("{way}, {look}: {got:?} for {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A prefab's weapon is handed over with the prefab, so spawning one while playing needs
/// nothing more.
#[test]
fn a_prefab_s_weapon_is_handed_over_before_it_is_spawned_while_playing() {
    let (_dir, mut h, given) = late_project("late-prefab");
    files_of_a_picture(&mut h, &given);
    ok(
        &mut h,
        "prefab.add",
        json!({"id": "guard", "components": [{"type": "character"},
            {"type": "model", "asset": "models/spawned.glb"}, weapon()]}),
    );
    assert_eq!(
        files_of_a_picture(&mut h, &given),
        BTreeSet::from([
            "models/slot.glb".into(),
            "models/sight.glb".into(),
            "models/spawned.glb".into(),
        ])
    );
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "prefab.spawn",
        json!({"prefab": "guard", "at": [4, 0]}),
    );
    assert!(files_of_a_picture(&mut h, &given).is_empty());
}

/// A round or a marking kind the catalogs change names its file while no entity changed: the
/// next picture has it.
#[test]
fn a_catalog_that_changes_hands_over_what_its_users_name_now() {
    for playing in [false, true] {
        let (_dir, mut h, given) = late_project("late-catalogs");
        ok(
            &mut h,
            "entity.add",
            json!({"name": "Armed", "position": [0, 0, 4], "components": [
                {"type": "model", "asset": "models/rifle.glb"},
                {"type": "launcher", "ammo": "blank"}]}),
        );
        ok(
            &mut h,
            "entity.add",
            json!({"name": "Street", "position": [0, 0, 0], "components": [
                {"type": "road", "points": [[0, 0], [10, 0]], "markings": [{"kind": "arrow"}]}]}),
        );
        if playing {
            ok(&mut h, "sim.start", json!({}));
        }
        let first = files_of_a_picture(&mut h, &given);
        assert!(first.contains("models/case.glb"), "{first:?}");
        assert!(first.contains("images/arrow.png"), "{first:?}");
        h.session_mut()
            .set_ammo_catalog(blanks_with("models/case2.glb"));
        assert_eq!(
            files_of_a_picture(&mut h, &given),
            BTreeSet::from(["models/case2.glb".to_string()]),
            "a round, playing: {playing}"
        );
        h.session_mut()
            .set_marking_catalog(arrows_with("images/wall.png"));
        assert_eq!(
            files_of_a_picture(&mut h, &given),
            BTreeSet::from(["images/wall.png".to_string()]),
            "a marking, playing: {playing}"
        );
    }
}

/// The same when a prefab alone uses them, though no prefab changed; and a picture after
/// which nothing changed reads no prefab.
#[test]
fn a_catalog_that_changes_hands_over_what_a_prefab_names_now() {
    let (_dir, mut h, given) = late_project("late-prefab-catalogs");
    ok(
        &mut h,
        "prefab.add",
        json!({"id": "street", "components": [
            {"type": "model", "asset": "models/rifle.glb"},
            {"type": "launcher", "ammo": "blank"},
            {"type": "road", "points": [[0, 0], [10, 0]], "markings": [{"kind": "arrow"}]}]}),
    );
    let first = files_of_a_picture(&mut h, &given);
    assert!(first.contains("models/case.glb"), "{first:?}");
    assert!(first.contains("images/arrow.png"), "{first:?}");
    let read = gamecraft_automation::prefab_asset_reads();
    assert!(files_of_a_picture(&mut h, &given).is_empty());
    assert_eq!(gamecraft_automation::prefab_asset_reads(), read);
    h.session_mut()
        .set_ammo_catalog(blanks_with("models/case2.glb"));
    assert_eq!(
        files_of_a_picture(&mut h, &given),
        BTreeSet::from(["models/case2.glb".to_string()]),
        "a round"
    );
    h.session_mut()
        .set_marking_catalog(arrows_with("images/wall.png"));
    assert_eq!(
        files_of_a_picture(&mut h, &given),
        BTreeSet::from(["images/wall.png".to_string()]),
        "a marking"
    );
}

/// An ammunition catalog of a blank whose case is `asset`.
fn blanks_with(asset: &str) -> Vec<gamecraft_world::Ammo> {
    let blank = json!({"id": "blank", "name": "Blank", "calibre": "standard", "fires": "blank",
                       "case": {"asset": asset}});
    vec![serde_json::from_value(blank).unwrap()]
}

/// A catalog of a marking kind `arrow` drawn with `image`.
fn arrows_with(image: &str) -> Vec<gamecraft_world::MarkingKind> {
    let arrow = json!({"id": "arrow", "image": image, "width_m": 0.5});
    vec![serde_json::from_value(arrow).unwrap()]
}

/// What the look over the changes is for: a frame in which one character walked looks at that
/// character alone, however many entities stand in the world.
#[test]
fn a_picture_looks_at_the_entities_that_changed_only() {
    let (_dir, mut h, given) = late_project("late-looks");
    for i in 0..200 {
        ok(
            &mut h,
            "entity.add",
            json!({"name": format!("Rock {i}"), "position": [i % 20, 0, 10 + i / 20],
                   "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
        );
    }
    ok(&mut h, "sim.start", json!({}));
    files_of_a_picture(&mut h, &given);
    // The soldier and the rocks.
    assert_eq!(h.asset_looks(), 201, "the first look is over the world");
    let looks = |h: &mut Host| {
        let before = h.asset_looks();
        files_of_a_picture(h, &given);
        h.asset_looks() - before
    };
    assert_eq!(looks(&mut h), 0, "nothing changed");
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Soldier", "forward": 1}),
    );
    for _ in 0..5 {
        ok(&mut h, "sim.step", json!({"ticks": 1}));
        assert_eq!(looks(&mut h), 1, "the one who walked");
    }
    ok(
        &mut h,
        "entity.set_component",
        json!({"id": "Rock 7", "component": {"type": "model", "asset": "models/spawned.glb"}}),
    );
    assert_eq!(looks(&mut h), 1, "the rock that got a model");
    // A catalog that changed may name a file for any entity: every one, once.
    h.session_mut()
        .set_ammo_catalog(blanks_with("models/spawned.glb"));
    assert_eq!(looks(&mut h), 201, "the rounds changed");
    assert_eq!(looks(&mut h), 0, "and are looked after");
    h.session_mut()
        .set_marking_catalog(arrows_with("images/wall.png"));
    assert_eq!(looks(&mut h), 201, "the markings changed");
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    assert_eq!(looks(&mut h), 1, "the one who walks, again");
}

#[test]
fn asset_list_says_how_hands_hold_a_weapon_and_what_a_body_reloads_it_by() {
    let dir = TempDir::new("assets-hands");
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    let models = dir.join("demo/assets/models");
    write_levels(&models, "Tube", &[1], &[0], Value::Null);
    let path = models.join("thing.gltf");
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "socket_handguard",
        "translation": [0.0, 0.1, -0.3],
        "extras": {"gamecraft": {
            "fingers": {"thumb": [10, 15, 10], "index": [40, 50, 30]},
            "hold": {"reload_clip": "reload_rifle"},
        }},
    }));
    doc["scenes"][0]["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!(1));
    fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
    fs::write(
        models.join("thing.gltf.license.json"),
        r#"{"license": "CC0-1.0", "author": "a", "source_url": "u"}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let held = |path: &str| {
        let assets = list["assets"].as_array().unwrap();
        assets.iter().find(|a| a["path"] == path).unwrap()["held"].clone()
    };
    let said = held("models/thing.gltf");
    assert_eq!(
        said["fingers"],
        json!({"handguard": {"thumb": [10.0, 15.0, 10.0], "index": [40.0, 50.0, 30.0]}}),
        "{said}"
    );
    assert_eq!(said["reload_clip"], "reload_rifle");
    assert!(said.get("reload_empty_clip").is_none());
    let plain = held("models/crate.glb");
    assert!(plain.get("fingers").is_none() && plain.get("reload_clip").is_none());
}

/// The paths of a listing's assets and textures together, in the order of the listing.
fn listed(list: &Value) -> Vec<String> {
    let of = |key: &str| {
        let rows = list[key].as_array().unwrap();
        rows.iter()
            .map(|a| a["path"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let mut out = of("assets");
    out.extend(of("textures"));
    out.sort();
    out
}

#[test]
fn asset_list_gives_a_part_by_pack_kind_path_and_use() {
    let (_dir, mut h) = rifle_and_sight("asset-list-parts");
    let whole = ok(&mut h, "asset.list", json!({}));
    let all = listed(&whole);
    assert!(all.len() > 3, "{all:?}");
    assert_eq!(whole["total"], json!(all.len()));
    assert_eq!(whole["next"], Value::Null);
    let models = ok(&mut h, "asset.list", json!({"kind": "model"}));
    let rows = models["assets"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.len() < all.len());
    assert!(rows.iter().all(|a| a["kind"] == json!("model")));
    // A filter leaves the rows as they are in the whole.
    for row in rows {
        assert!(whole["assets"].as_array().unwrap().contains(row));
    }
    let start = ok(&mut h, "asset.list", json!({"path": "models/ri"}));
    assert_eq!(listed(&start), ["models/rifle.glb"]);
    let pack = rows[0]["pack"].as_str().unwrap().to_string();
    assert_eq!(
        listed(&ok(&mut h, "asset.list", json!({"pack": pack}))),
        all
    );
    // The rifle is placed, and both textures are of a model of the store.
    let unused = ok(&mut h, "asset.list", json!({"unused": true}));
    assert_eq!(listed(&unused), ["models/lens.glb", "models/sight.glb"]);
    let both = ok(
        &mut h,
        "asset.list",
        json!({"unused": true, "kind": "model", "path": "models/s", "short": true}),
    );
    assert_eq!(listed(&both), ["models/sight.glb"]);
    assert_eq!(both["total"], json!(1));
    let textures = ok(&mut h, "asset.list", json!({"kind": "texture"}));
    assert_eq!(textures["assets"], json!([]));
    assert_eq!(textures["textures"], whole["textures"]);
}

#[test]
fn asset_list_s_pages_are_the_whole_once_in_one_order_and_the_short_form_is_small() {
    let (_dir, mut h) = rifle_and_sight("asset-list-pages");
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Ghost", "position": [5, 0, 0],
               "components": [{"type": "model", "asset": "models/gone.glb"}]}),
    );
    let whole = ok(&mut h, "asset.list", json!({}));
    let all = listed(&whole);
    let mut seen = Vec::new();
    let mut after = Value::Null;
    loop {
        let mut asked = json!({"limit": 2});
        if !after.is_null() {
            asked["after"] = after.clone();
        }
        let page = ok(&mut h, "asset.list", asked);
        let paths = listed(&page);
        assert!(paths.len() <= 2, "{paths:?}");
        assert_eq!(page["total"], json!(all.len()), "of all the pages");
        let missing = page["missing"].as_array().unwrap().len();
        assert_eq!(missing, usize::from(after.is_null()), "the first page's");
        seen.extend(paths);
        after = page["next"].clone();
        if after.is_null() {
            break;
        }
        assert_eq!(after.as_str(), seen.last().map(String::as_str));
        assert!(seen.len() <= all.len());
    }
    assert_eq!(seen, all);
    let short = ok(&mut h, "asset.list", json!({"short": true}));
    assert_eq!(listed(&short), all);
    for (row, of) in short["assets"]
        .as_array()
        .unwrap()
        .iter()
        .zip(whole["assets"].as_array().unwrap())
    {
        for gone in ["collider", "animations", "skeleton", "nodes", "lods"] {
            assert!(row.get(gone).is_none(), "{gone}: {row}");
        }
        for (key, value) in row.as_object().unwrap() {
            assert_eq!(value, &of[key], "{key}");
        }
        assert!(row.get("problem").is_some() && row.get("bytes").is_some());
    }
    assert!(short.to_string().len() * 2 < whole.to_string().len());
}

#[test]
fn asset_list_refuses_a_wrong_filter_naming_it() {
    let (_dir, mut h) = rifle_and_sight("asset-list-bad");
    for (params, says) in [
        (
            json!({"kind": "modle"}),
            ["`kind`", "the nearest is \"model\""],
        ),
        (json!({"kind": 3}), ["kind", "string"]),
        (json!({"pack": "nobody"}), ["`pack`", "packs with assets"]),
        (json!({"limit": 0}), ["`limit`", "1 to 10000"]),
        (json!({"limit": 2.5}), ["`limit`", "integer"]),
        (json!({"limit": -1}), ["`limit`", "1 to 10000"]),
        (json!({"after": 7}), ["after", "string"]),
        (json!({"unused": "yes"}), ["unused", "boolean"]),
        (json!({"short": 1}), ["short", "boolean"]),
        (json!({"prefix": "models/"}), ["prefix", "path"]),
    ] {
        let e = err(&mut h, "asset.list", params.clone());
        for part in says {
            assert!(e.contains(part), "{params}: {e} lacks {part}");
        }
    }
}
