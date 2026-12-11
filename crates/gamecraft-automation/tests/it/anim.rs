//! `anim.import`, `anim.list`, `anim.get` and `anim.check`: a BVH motion and the same walk as a
//! glTF animation read onto the canonical skeleton and onto a model's; a clip list written
//! beside a model and read back by the commands and by `model.check`; a clip file; bad
//! parameters named with the nearest valid value; a capture enters a pack by command and its
//! clip list is handed to the renderer with the model; hostile parameters never a crash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../../gamecraft-project/tests/common/walk.rs"]
#[allow(dead_code)]
mod walk;

use crate::common;
use common::*;
use gamecraft_automation::{Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder holding the walk as a BVH file and as a glTF file, and the mannequin.
fn motions() -> TempDir {
    let dir = TempDir::new("anim");
    std::fs::write(dir.join("walk.bvh"), walk::bvh()).unwrap();
    std::fs::write(dir.join("walk.glb"), walk::gltf()).unwrap();
    std::fs::copy(
        repo().join("examples/characters/mannequin.glb"),
        dir.join("mannequin.glb"),
    )
    .unwrap();
    dir
}

/// The walk read onto a skeleton: the numbers both readers of a motion must give.
fn assert_the_walk(body: &Value) {
    assert_eq!(body["scheme"], "cmu", "{body}");
    assert!(
        (body["scale"].as_f64().unwrap() - 1.0).abs() < 1e-4,
        "{}",
        body["scale"]
    );
    assert!(
        (body["speed_mps"].as_f64().unwrap() - walk::SPEED_MPS).abs() < 0.02,
        "{}",
        body["speed_mps"]
    );
    assert_eq!(body["frames"], walk::FRAMES as u64, "{body}");
    assert!(
        body["mapped"]
            .as_array()
            .unwrap()
            .contains(&json!(["LeftFoot", "foot_l"])),
        "{}",
        body["mapped"]
    );
    assert_eq!(body["clip"]["loop"], true, "{body}");
}

/// What the import of the walk says of its check.
fn assert_the_walk_checks(body: &Value) {
    assert_eq!(body["check"]["ok"], true, "{}", body["check"]);
    assert_eq!(
        body["check"]["planted"].as_array().unwrap().len(),
        2,
        "{body}"
    );
}

#[test]
fn a_motion_is_imported_onto_the_canonical_skeleton_and_onto_a_model_s() {
    let dir = motions();
    let mut h = host_in(&dir);
    let bvh = ok(&mut h, "anim.import", json!({"path": "walk.bvh"}));
    assert_the_walk(&bvh);
    assert_eq!(bvh["skeleton"], "canonical", "{bvh}");
    assert_eq!(bvh["clip"]["name"], "walk", "{bvh}");
    assert_the_walk_checks(&bvh);
    assert_eq!(bvh["facing_deg"], 180.0, "{bvh}");
    // The glTF walk is the BVH walk: another unit, other rest rotations, a wrapper node.
    let gltf = ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.glb", "animation": "walk"}),
    );
    assert_the_walk(&gltf);
    assert_eq!(gltf["skeleton"], "canonical", "{gltf}");
    assert_eq!(gltf["clip"]["name"], "walk", "{gltf}");
    assert_the_walk_checks(&gltf);
    assert!(
        (gltf["facing_deg"].as_f64().unwrap()).abs() < 1e-6,
        "{gltf}"
    );
    assert!(
        (gltf["speed_mps"].as_f64().unwrap() - bvh["speed_mps"].as_f64().unwrap()).abs() < 1e-5,
        "{gltf}"
    );
    // Onto the mannequin's skeleton: its joint map beside it is applied when there is one.
    let model = ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "name": "stride"}),
    );
    assert_the_walk(&model);
    assert_eq!(model["skeleton"], json!({"model": "mannequin.glb"}));
    assert_eq!(model["clip"]["name"], "stride", "{model}");
    assert_the_walk_checks(&model);
    assert!(
        (model["skeleton_leg_m"].as_f64().unwrap() - walk::MANNEQUIN_LEG_M).abs() < 1e-5,
        "{}",
        model["skeleton_leg_m"]
    );
    // A number given wins over the one found: a capture in place with its speed.
    let told = ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "speed_mps": 1.5, "facing_deg": 90.0}),
    );
    assert_eq!(told["speed_mps"], 1.5, "{told}");
    assert_eq!(told["facing_deg"], 90.0, "{told}");
    assert_eq!(told["facing_from"], "given", "{told}");
    // The world does not change: the document is the same before and after.
    let before = ok(&mut h, "world.inspect", json!({}));
    ok(&mut h, "anim.import", json!({"path": "walk.bvh"}));
    let after = ok(&mut h, "world.inspect", json!({}));
    assert_eq!(before, after);
}

#[test]
fn to_true_writes_a_recipe_beside_the_model_that_every_reader_builds() {
    let dir = motions();
    let mut h = host_in(&dir);
    // Without a model there is no list to write to.
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "to": true}),
    );
    assert!(e.contains("`model`"), "{e}");
    let body = ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "to": true}),
    );
    assert_eq!(
        body["list"],
        json!({"path": "mannequin.glb.clips.json", "clips": ["walk"]})
    );
    let list = std::fs::read_to_string(dir.join("mannequin.glb.clips.json")).unwrap();
    assert!(list.contains("\"gamecraft_clips\": 1"), "{list}");
    assert!(list.contains("\"source\": \"walk.bvh\""), "{list}");
    assert!(list.contains("\"scheme\": \"cmu\""), "{list}");
    // The list is read back as it is written: no parameter shapes it.
    let listed = ok(&mut h, "anim.list", json!({"path": "mannequin.glb"}));
    assert_eq!(listed["kind"], "model", "{listed}");
    assert_eq!(listed["clip_list"][0]["name"], "walk", "{listed}");
    assert_eq!(
        listed["clip_list"][0]["recipe"]["source"], "walk.bvh",
        "{listed}"
    );
    let got = ok(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json"}),
    );
    assert_the_walk(&got);
    assert_eq!(got["skeleton"], json!({"model": "mannequin.glb"}));
    assert_eq!(got["name"], "walk", "{got}");
    assert!(got["tracks"].as_array().unwrap().len() >= 20, "{got}");
    let checked = ok(
        &mut h,
        "anim.check",
        json!({"path": "mannequin.glb.clips.json", "name": "Walk"}),
    );
    assert_eq!(checked["ok"], true, "{checked}");
    let e = err(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "scheme": "cmu"}),
    );
    assert!(e.contains("`scheme`") && e.contains("clip list"), "{e}");
    // `model.check` builds the list as the renderer does.
    let report = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    assert_eq!(report["clip_list"]["clips"][0]["name"], "walk", "{report}");
    assert!(
        (report["clip_list"]["clips"][0]["speed_mps"]
            .as_f64()
            .unwrap()
            - 1.2)
            .abs()
            < 0.02,
        "{report}"
    );
    assert_eq!(report["clip_list"]["problems"], json!([]), "{report}");
    // A second clip is added; a clip of the same name replaces the one there.
    ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.glb", "model": "mannequin.glb", "to": true, "name": "glide"}),
    );
    ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "to": true, "speed_mps": 1.4}),
    );
    let listed = ok(
        &mut h,
        "anim.list",
        json!({"path": "mannequin.glb.clips.json"}),
    );
    assert_eq!(listed["kind"], "clip list", "{listed}");
    let names: Vec<&str> = listed["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["walk", "glide"], "{listed}");
    let got = ok(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "walk"}),
    );
    assert_eq!(got["speed_mps"], 1.4, "{got}");
}

#[test]
fn a_source_is_named_relative_to_the_model_with_dots_for_a_folder_beside_its() {
    let dir = motions();
    std::fs::create_dir_all(dir.join("characters")).unwrap();
    std::fs::create_dir_all(dir.join("motions/nested")).unwrap();
    std::fs::copy(dir.join("walk.bvh"), dir.join("motions/walk.bvh")).unwrap();
    std::fs::copy(dir.join("walk.bvh"), dir.join("motions/nested/walk.bvh")).unwrap();
    std::fs::copy(dir.join("walk.glb"), dir.join("characters/walk.glb")).unwrap();
    std::fs::copy(
        repo().join("examples/characters/mannequin.glb"),
        dir.join("characters/mannequin.glb"),
    )
    .unwrap();
    let mut h = host_in(&dir);
    // Below the model's folder (the model is at the root): named as it stands.
    let body = ok(
        &mut h,
        "anim.import",
        json!({"path": "motions/nested/walk.bvh", "model": "mannequin.glb", "to": true}),
    );
    assert_eq!(body["list"]["path"], "mannequin.glb.clips.json");
    let list = std::fs::read_to_string(dir.join("mannequin.glb.clips.json")).unwrap();
    assert!(
        list.contains("\"source\": \"motions/nested/walk.bvh\""),
        "{list}"
    );
    // In a folder beside the model's: `..`, as a stored `.gltf` refers to `../textures/`;
    // and beside the model itself: as it stands.
    for (path, name, source) in [
        ("motions/walk.bvh", "from_beside", "../motions/walk.bvh"),
        ("characters/walk.glb", "beside", "walk.glb"),
    ] {
        let body = ok(
            &mut h,
            "anim.import",
            json!({"path": path, "model": "characters/mannequin.glb", "to": true, "name": name}),
        );
        assert_eq!(body["list"]["path"], "characters/mannequin.glb.clips.json");
        let list =
            std::fs::read_to_string(dir.join("characters/mannequin.glb.clips.json")).unwrap();
        assert!(list.contains(&format!("\"{source}\"")), "{list}");
    }
    // Both read back from the list.
    for name in ["from_beside", "beside"] {
        let got = ok(
            &mut h,
            "anim.get",
            json!({"path": "characters/mannequin.glb.clips.json", "name": name}),
        );
        assert_eq!(got["name"], name, "{got}");
        assert_the_walk(&got);
    }
    // A recipe that climbs out of the read root is refused when it is read.
    let outside =
        json!({"gamecraft_clips": 1, "clips": [{"name": "out", "source": "../../walk.bvh"}]});
    std::fs::write(
        dir.join("characters/mannequin.glb.clips.json"),
        serde_json::to_vec(&outside).unwrap(),
    )
    .unwrap();
    let e = err(
        &mut h,
        "anim.get",
        json!({"path": "characters/mannequin.glb.clips.json"}),
    );
    assert!(e.contains("outside the read root"), "{e}");
}

#[test]
fn anim_list_says_what_each_file_holds() {
    let dir = motions();
    let mut h = host_in(&dir);
    let bvh = ok(&mut h, "anim.list", json!({"path": "walk.bvh"}));
    assert_eq!(bvh["kind"], "motion", "{bvh}");
    assert_eq!(bvh["format"], "bvh", "{bvh}");
    assert_eq!(bvh["frames"], walk::FRAMES as u64, "{bvh}");
    assert!(
        (bvh["fps"].as_f64().unwrap() - 30.0).abs() < 1e-4,
        "{}",
        bvh["fps"]
    );
    assert!(
        bvh["joints"]
            .as_array()
            .unwrap()
            .contains(&json!("LeftFoot")),
        "{bvh}"
    );
    assert!(bvh["unit"].as_str().unwrap().contains("0.01"), "{bvh}");
    let model = ok(&mut h, "anim.list", json!({"path": "mannequin.glb"}));
    assert_eq!(model["kind"], "model", "{model}");
    let names: Vec<&str> = model["animations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"walk") && names.contains(&"run"), "{model}");
    assert!(model.get("clip_list").is_none(), "no list beside it yet");
    let motion = ok(&mut h, "anim.list", json!({"path": "walk.glb"}));
    assert_eq!(motion["animations"][0]["name"], "walk", "{motion}");
    assert!(
        (motion["animations"][0]["duration_s"].as_f64().unwrap() - 1.0).abs() < 1e-5,
        "{motion}"
    );
    assert!(
        motion["animations"][0]["channels"].as_u64().unwrap() > 10,
        "{motion}"
    );
}

#[test]
fn a_clip_file_is_read_and_checked_as_it_is() {
    let dir = motions();
    std::fs::write(
        dir.join("nod.clip.json"),
        r#"{"gamecraft_clip": 1, "name": "nod", "speed_mps": 0, "times": [0, 0.5, 1.0],
            "tracks": [{"joint": "head", "rotation": [[0, 0, 0, 1], [0.087, 0, 0, 0.996], [0, 0, 0, 1]]},
                       {"joint": "pelvis", "translation": [[0, 0.9, 0], [0, 0.9, 0], [0, 0.9, 0]]}]}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    let listed = ok(&mut h, "anim.list", json!({"path": "nod.clip.json"}));
    assert_eq!(listed["kind"], "clip file", "{listed}");
    assert_eq!(listed["clip"]["name"], "nod", "{listed}");
    assert_eq!(listed["tracks"][0]["joint"], "head", "{listed}");
    assert!(
        (listed["tracks"][0]["turns_deg"].as_f64().unwrap() - 10.0).abs() < 0.2,
        "{listed}"
    );
    let got = ok(
        &mut h,
        "anim.get",
        json!({"path": "nod.clip.json", "full": true}),
    );
    assert_eq!(got["name"], "nod", "{got}");
    assert_eq!(got["skeleton"], "canonical", "{got}");
    assert!(
        got.get("report").is_none(),
        "a clip file has no retargeting"
    );
    assert_eq!(
        got["tracks"][0]["rotation"].as_array().unwrap().len(),
        3,
        "{got}"
    );
    assert_eq!(got["times"], json!([0.0, 0.5, 1.0]), "{got}");
    // `full` also gives the clip as a clip file: saved beside the others, it reads back the
    // same clip. Without `full` the answer has no file.
    let file = got["file"].clone();
    assert_eq!(file["gamecraft_clip"], 1, "{file}");
    assert_eq!(file["name"], "nod", "{file}");
    std::fs::write(
        dir.join("again.clip.json"),
        serde_json::to_vec_pretty(&file).unwrap(),
    )
    .unwrap();
    let again = ok(
        &mut h,
        "anim.get",
        json!({"path": "again.clip.json", "full": true}),
    );
    assert_eq!(again["name"], "nod", "{again}");
    assert_eq!(again["times"], got["times"], "{again}");
    assert_eq!(again["tracks"], got["tracks"], "{again}");
    let brief = ok(&mut h, "anim.get", json!({"path": "nod.clip.json"}));
    assert!(brief.get("file").is_none(), "{brief}");
    let checked = ok(&mut h, "anim.check", json!({"path": "nod.clip.json"}));
    assert_eq!(checked["clip"]["name"], "nod", "{checked}");
    // The feet keep their rest pose under a pelvis 6 cm low: both planted for the whole
    // clip, still, and the clip sinks: a problem in a sentence.
    assert_eq!(checked["ok"], false, "{checked}");
    assert_eq!(checked["planted"].as_array().unwrap().len(), 2, "{checked}");
    assert!(
        checked["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p.as_str().unwrap().contains("under the ground")),
        "{checked}"
    );
    // A track naming no joint of the skeleton: the nearest is said, nothing crashes.
    std::fs::write(
        dir.join("hed.clip.json"),
        r#"{"gamecraft_clip": 1, "name": "hed", "times": [0, 1],
            "tracks": [{"joint": "hed", "rotation": [[0, 0, 0, 1], [0, 0, 0, 1]]}]}"#,
    )
    .unwrap();
    let e = err(&mut h, "anim.check", json!({"path": "hed.clip.json"}));
    assert!(e.contains("`hed`") && e.contains("head"), "{e}");
    let e = err(&mut h, "anim.import", json!({"path": "nod.clip.json"}));
    assert!(e.contains("`path`") && e.contains("motion"), "{e}");
}

/// A recipe of a clip file renames the clip it takes (`decisions.md`, 2026-12-11): the list
/// beside the model plays the file's clip under the recipe's `name`, so `anim.get`,
/// `anim.check` and `model.check` say that name, the clip as a file carries it, and one file
/// gives two clips. The file read by itself keeps the name it has.
#[test]
fn a_recipe_of_a_clip_file_renames_its_clip() {
    let dir = motions();
    let nod = r#"{"gamecraft_clip": 1, "name": "nod", "speed_mps": 0, "times": [0, 0.5, 1.0],
        "tracks": [{"joint": "head", "rotation": [[0, 0, 0, 1], [0.087, 0, 0, 0.996], [0, 0, 0, 1]]},
                   {"joint": "pelvis", "translation": [[0, 0.9, 0], [0, 0.9, 0], [0, 0.9, 0]]}]}"#;
    std::fs::write(dir.join("nod.clip.json"), nod).unwrap();
    std::fs::create_dir_all(dir.join("clips")).unwrap();
    std::fs::write(dir.join("clips/nod.clip.json"), nod).unwrap();
    std::fs::write(
        dir.join("mannequin.glb.clips.json"),
        r#"{"gamecraft_clips": 1, "clips": [
            {"name": "bow", "clip": "nod.clip.json"},
            {"name": "nod", "clip": "nod.clip.json"},
            {"name": "curtsy", "clip": "clips/nod.clip.json"}]}"#,
    )
    .unwrap();
    let mut h = host_in(&dir);
    // The clip plays under the recipe's name: the answer, its clip and the clip as a file
    // all say it, and the report says the name the file has.
    let got = ok(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "bow", "full": true}),
    );
    assert_eq!(got["name"], "bow", "{got}");
    assert_eq!(got["clip"]["name"], "bow", "{got}");
    assert_eq!(got["file"]["name"], "bow", "{got}");
    assert_eq!(got["scheme"], "clip file", "{got}");
    let said: Vec<&str> = got["notes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    assert!(
        said.iter()
            .any(|n| n.contains("`nod`") && n.contains("`bow`")),
        "{said:?}"
    );
    assert_eq!(got["tracks"][0]["joint"], "head", "{got}");
    // One file, three names: the recipe that gives the file's own name has nothing to say.
    let same = ok(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "nod"}),
    );
    assert_eq!(same["clip"]["name"], "nod", "{same}");
    assert_eq!(
        same["notes"],
        json!(["nod.clip.json is a clip file: it is played as it is"]),
        "{same}"
    );
    let curtsy = ok(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "curtsy"}),
    );
    assert_eq!(curtsy["clip"]["name"], "curtsy", "{curtsy}");
    let checked = ok(
        &mut h,
        "anim.check",
        json!({"path": "mannequin.glb.clips.json", "name": "bow"}),
    );
    assert_eq!(checked["clip"]["name"], "bow", "{checked}");
    // A name that is a recipe's is a clip of the list, whichever its file says.
    let e = err(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "captured"}),
    );
    assert!(e.contains("`bow`") && e.contains("`curtsy`"), "{e}");
    // `model.check` builds the list as the renderer does, and the list is read as written.
    let report = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    let names: Vec<&str> = report["clip_list"]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["bow", "nod", "curtsy"], "{report}");
    assert_eq!(
        report["clip_list"]["clips"][0]["clip_file"], "nod.clip.json",
        "{report}"
    );
    assert_eq!(report["clip_list"]["problems"], json!([]), "{report}");
    let listed = ok(
        &mut h,
        "anim.list",
        json!({"path": "mannequin.glb.clips.json"}),
    );
    let names: Vec<&str> = listed["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["bow", "nod", "curtsy"], "{listed}");
    // The file by itself keeps the name it has: the list is what renames.
    let own = ok(&mut h, "anim.get", json!({"path": "nod.clip.json"}));
    assert_eq!(own["name"], "nod", "{own}");
    assert_eq!(own["clip"]["name"], "nod", "{own}");
    let beside = ok(&mut h, "anim.list", json!({"path": "mannequin.glb"}));
    assert_eq!(beside["clip_list"][2]["name"], "curtsy", "{beside}");
}

#[test]
fn bad_parameters_are_named_with_the_nearest_valid_value() {
    let dir = motions();
    let mut h = host_in(&dir);
    let e = err(&mut h, "anim.import", json!({}));
    assert!(e.contains("`path`"), "{e}");
    let e = err(&mut h, "anim.import", json!({"path": "notes.txt"}));
    assert!(e.contains("`path`") && e.contains(".bvh"), "{e}");
    let e = err(&mut h, "anim.import", json!({"path": "missing.bvh"}));
    assert!(e.contains("missing.bvh"), "{e}");
    let e = err(&mut h, "anim.import", json!({"path": "../walk.bvh"}));
    assert!(e.contains(".."), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "scheme": "unreal"}),
    );
    assert!(e.contains("`scheme`") && e.contains("cmu"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "map": {"Hips": 5}}),
    );
    assert!(e.contains("`map`") && e.contains("Hips"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "walk.bvh"}),
    );
    assert!(e.contains("`model`") && e.contains(".glb"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "missing.glb"}),
    );
    assert!(e.contains("missing.glb"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "speed_mps": -1.0}),
    );
    assert!(e.contains("speed_mps"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "unit_m": "one"}),
    );
    assert!(e.contains("unit_m"), "{e}");
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.glb", "animation": "runn"}),
    );
    assert!(e.contains("animation") && e.contains("`walk`"), "{e}");
    let e = err(&mut h, "anim.get", json!({"path": "walk.bvh", "colour": 1}));
    assert!(e.contains("colour"), "{e}");
    ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "to": true}),
    );
    let e = err(
        &mut h,
        "anim.get",
        json!({"path": "mannequin.glb.clips.json", "name": "wlak"}),
    );
    assert!(e.contains("`name`") && e.contains("`walk`"), "{e}");
    // A list that is not one is refused as a file to write over.
    std::fs::write(dir.join("mannequin.glb.clips.json"), "{ not json").unwrap();
    let e = err(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "to": true}),
    );
    assert!(e.contains("mannequin.glb.clips.json"), "{e}");
    let e = err(
        &mut h,
        "anim.list",
        json!({"path": "mannequin.glb.clips.json"}),
    );
    assert!(e.contains("clips.json"), "{e}");
}

#[test]
fn anim_commands_take_hostile_parameters_without_panicking() {
    let dir = motions();
    let mut h = host_in(&dir);
    ok(
        &mut h,
        "anim.import",
        json!({"path": "walk.bvh", "model": "mannequin.glb", "to": true}),
    );
    let values = [
        json!(null),
        json!(""),
        json!("../../etc/passwd"),
        json!("/etc/passwd"),
        json!("a.bvh"),
        json!("x".repeat(5000)),
        json!("\u{0}"),
        json!(-1),
        json!(1e308),
        json!(0),
        json!(1e-300),
        json!([1, 2]),
        json!({"a": 1}),
        json!({"Hips": null}),
        json!(true),
    ];
    let keys = [
        "path",
        "model",
        "name",
        "animation",
        "unit_m",
        "fps",
        "scheme",
        "map",
        "facing_deg",
        "loop",
        "speed_mps",
        "scale",
        "contact_speed_mps",
        "contact_height_m",
        "to",
        "full",
    ];
    for command in ["anim.import", "anim.list", "anim.get", "anim.check"] {
        for key in keys {
            for v in &values {
                let mut params = json!({"path": "walk.bvh", "model": "mannequin.glb"});
                params[key] = v.clone();
                let reply = common::execute(&mut h, command, params);
                let text = reply.to_string();
                assert!(!text.contains("internal error"), "{command} {key}: {text}");
            }
        }
    }
    // A file that is no motion at all, cut short or empty.
    std::fs::write(dir.join("empty.bvh"), "").unwrap();
    std::fs::write(dir.join("junk.bvh"), "HIERARCHY ROOT {").unwrap();
    std::fs::write(dir.join("junk.glb"), [0u8, 1, 2, 3]).unwrap();
    std::fs::write(dir.join("junk.clips.json"), "[]").unwrap();
    std::fs::write(dir.join("junk.clip.json"), "3").unwrap();
    for path in [
        "empty.bvh",
        "junk.bvh",
        "junk.glb",
        "junk.clips.json",
        "junk.clip.json",
    ] {
        for command in ["anim.list", "anim.get", "anim.check", "anim.import"] {
            let reply = common::execute(&mut h, command, json!({"path": path}));
            assert!(
                !reply.to_string().contains("internal error"),
                "{command} {path}: {reply}"
            );
        }
    }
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
            png: PNG_1X1.to_vec(),
            info: Value::Null,
        })
    }

    fn provide_asset(&mut self, path: &str, bytes: Vec<u8>) {
        self.given
            .borrow_mut()
            .push((path.to_string(), bytes.len()));
    }
}

/// A capture enters a pack by command with its licence record, `anim.import` writes its clip
/// list beside the model in the pack, and from then on the renderer is handed the list and
/// the motion file with the model. The pack opens again: the list needs no record of its own.
#[test]
fn a_capture_enters_a_pack_by_command_and_its_clip_list_is_handed_over_with_the_model() {
    let dir = motions();
    let mut h = host_in(&dir);
    ok(
        &mut h,
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game", "world": "village"}),
    );
    // A broken motion is refused and nothing is written; a font's licence is not a capture's.
    std::fs::write(dir.join("junk.bvh"), "HIERARCHY {").unwrap();
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "junk.bvh", "to": "motions/junk.bvh", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/j"}),
    );
    assert!(e.contains("junk.bvh") && e.contains("BVH"), "{e}");
    assert!(!dir.join("game/assets/motions").exists(), "nothing written");
    let e = err(
        &mut h,
        "asset.import",
        json!({"file": "walk.bvh", "to": "motions/walk.bvh", "license": "OFL-1.1",
               "author": "Ada", "source_url": "https://example.org/w"}),
    );
    assert!(e.contains("OFL"), "{e}");
    let motion = ok(
        &mut h,
        "asset.import",
        json!({"file": "walk.bvh", "to": "motions/walk.bvh", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/walk"}),
    );
    assert_eq!(motion["asset"], "motions/walk.bvh", "{motion}");
    assert!(dir.join("game/assets/motions/walk.bvh").is_file());
    assert!(
        dir.join("game/assets/motions/walk.bvh.license.json")
            .is_file(),
        "the capture's record"
    );
    ok(
        &mut h,
        "asset.import",
        json!({"file": "mannequin.glb", "to": "models/mannequin.glb", "license": "CC0-1.0",
               "author": "Ada", "source_url": "https://example.org/m"}),
    );
    // A character shows the model.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Walker", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/mannequin.glb"},
                              {"type": "character"}]}),
    );
    let given = Rc::new(RefCell::new(Vec::new()));
    let mut h = h.with_pictures(Box::new(Keeper {
        given: given.clone(),
    }));
    let handed = |given: &Rc<RefCell<Vec<(String, usize)>>>| -> Vec<String> {
        given.borrow().iter().map(|(p, _)| p.clone()).collect()
    };
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let first = handed(&given);
    assert!(
        first.contains(&"models/mannequin.glb".to_string()),
        "{first:?}"
    );
    assert!(
        !first.iter().any(|p| p.ends_with(".clips.json")),
        "no list yet: {first:?}"
    );
    // The clip list beside the model in the pack, from the motion in the pack.
    let body = ok(
        &mut h,
        "anim.import",
        json!({"path": "game/assets/motions/walk.bvh",
               "model": "game/assets/models/mannequin.glb", "to": true}),
    );
    assert_eq!(
        body["list"]["path"],
        "game/assets/models/mannequin.glb.clips.json"
    );
    let list =
        std::fs::read_to_string(dir.join("game/assets/models/mannequin.glb.clips.json")).unwrap();
    assert!(
        list.contains("\"source\": \"../motions/walk.bvh\""),
        "{list}"
    );
    // Handed over at the next picture: the list and the motion file, with the model.
    ok(&mut h, "view.render", json!({"width": 32, "height": 32}));
    let then = handed(&given);
    for name in ["models/mannequin.glb.clips.json", "motions/walk.bvh"] {
        assert!(
            then.contains(&name.to_string()),
            "{name} was not handed over: {then:?}"
        );
    }
    // Read back from the pack: the model beside the list is the skeleton.
    let got = ok(
        &mut h,
        "anim.get",
        json!({"path": "game/assets/models/mannequin.glb.clips.json"}),
    );
    assert_eq!(
        got["skeleton"],
        json!({"model": "game/assets/models/mannequin.glb"})
    );
    assert_the_walk(&got);
    let report = ok(
        &mut h,
        "model.check",
        json!({"path": "game/assets/models/mannequin.glb"}),
    );
    assert_eq!(report["clip_list"]["clips"][0]["name"], "walk", "{report}");
    assert_eq!(report["clip_list"]["problems"], json!([]), "{report}");
    // The pack is well formed: it opens again, the capture under its licence, the list a
    // file of the model's asset.
    ok(&mut h, "file.new", json!({}));
    ok(&mut h, "project.open", json!({"path": "game"}));
    let list = ok(&mut h, "asset.list", json!({}));
    let assets = list["assets"].as_array().unwrap();
    let motion = assets
        .iter()
        .find(|a| a["path"] == "motions/walk.bvh")
        .unwrap_or_else(|| panic!("the capture is an asset: {list}"));
    assert_eq!(motion["license"], "CC0-1.0", "{motion}");
    let listed = ok(
        &mut h,
        "anim.list",
        json!({"path": "game/assets/models/mannequin.glb"}),
    );
    assert_eq!(listed["clip_list"][0]["name"], "walk", "{listed}");
}
