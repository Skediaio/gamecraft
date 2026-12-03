//! `model.check`: one model file read headlessly, reported with a verdict; its picture through
//! the host's renderer (a fake one here) or skipped without one; bad parameters named; a file
//! cut short a report, never a crash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::*;
use serde_json::json;
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder holding the mannequin, the example weapon and a model cut short.
fn models() -> TempDir {
    let dir = TempDir::new("model-check");
    let body = std::fs::read(repo().join("examples/characters/mannequin.glb")).unwrap();
    std::fs::write(dir.join("mannequin.glb"), &body).unwrap();
    std::fs::write(dir.join("cut.glb"), &body[..body.len() / 3]).unwrap();
    std::fs::copy(
        repo().join("examples/models/example-weapon.glb"),
        dir.join("weapon.glb"),
    )
    .unwrap();
    dir
}

#[test]
fn the_mannequin_and_the_weapon_are_ok() {
    let dir = models();
    let mut h = host_in(&dir);
    let body = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    assert_eq!(body["verdict"], "ok", "{body}");
    assert_eq!(body["readable"], true);
    assert_eq!(body["skins"][0]["joints"], 74);
    assert_eq!(body["skins"][0]["missing"], json!([]));
    assert!(
        body["clips"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "pose_stand")
    );
    assert!(body.get("picture").is_none(), "no picture unless asked");
    let weapon = ok(&mut h, "model.check", json!({"path": "weapon.glb"}));
    assert_eq!(weapon["verdict"], "ok", "{weapon}");
    assert!(
        weapon["lod"]["levels"].as_u64().unwrap() >= 2,
        "{}",
        weapon["lod"]
    );
    // A joint map beside the model is applied and said.
    std::fs::write(
        dir.join("mannequin.glb.joints.json"),
        br#"{"pelvis": "pelvis"}"#,
    )
    .unwrap();
    let mapped = ok(&mut h, "model.check", json!({"path": "mannequin.glb"}));
    assert_eq!(mapped["joint_map"], true);
    assert_eq!(mapped["verdict"], "ok", "{mapped}");
}

#[test]
fn a_file_cut_short_is_refused_with_its_reason() {
    let dir = models();
    let mut h = host_in(&dir);
    let cut = ok(&mut h, "model.check", json!({"path": "cut.glb"}));
    assert_eq!(cut["verdict"], "refused", "{cut}");
    assert_eq!(cut["readable"], false);
    let said = cut["problems"][0].as_str().unwrap();
    assert!(
        said.contains("cut.glb") && said.contains("cannot be read"),
        "{said}"
    );
}

#[test]
fn bad_parameters_are_named() {
    let dir = models();
    let mut h = host_in(&dir);
    let e = err(&mut h, "model.check", json!({}));
    assert!(e.contains("path"), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "mannequin.obj"}));
    assert!(e.contains("path") && e.contains(".glb"), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "../mannequin.glb"}));
    assert!(e.contains(".."), "{e}");
    let e = err(&mut h, "model.check", json!({"path": "missing.glb"}));
    assert!(e.contains("missing.glb"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true, "width": 3}),
    );
    assert!(e.contains("width") && e.contains("16"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": "yes"}),
    );
    assert!(e.contains("picture"), "{e}");
    let e = err(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "colour": 1}),
    );
    assert!(e.contains("colour"), "{e}");
}

#[test]
fn the_picture_is_drawn_on_a_character_or_skipped() {
    let dir = models();
    // Without a renderer: skipped, the report stands.
    let mut h = host_in(&dir);
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true}),
    );
    assert_eq!(r["verdict"], "ok");
    assert!(
        r["picture"]["skipped"]
            .as_str()
            .unwrap()
            .contains("renderer"),
        "{r}"
    );
    // With one: a character on flat ground wears the model, framed by its box; the open
    // world is not the one drawn.
    let (mut h, seen) = host_with_pictures(host_in(&dir));
    let r = ok(
        &mut h,
        "model.check",
        json!({"path": "mannequin.glb", "picture": true, "width": 320, "height": 240,
               "picture_path": "check.png"}),
    );
    assert_eq!(r["picture"]["width"], 320, "{r}");
    assert!(
        r["picture"]["path"]
            .as_str()
            .unwrap()
            .ends_with("check.png")
    );
    assert!(dir.join("check.png").is_file());
    let seen = seen.borrow();
    let last = seen.last().unwrap();
    assert_eq!(last.world.entity_count(), 1);
    let e = last.world.entities().next().unwrap();
    assert!(e.character().is_some());
    assert_eq!(e.model().unwrap().asset, "model-check/mannequin.glb");
    assert!(last.has_heights);
}
