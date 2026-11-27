//! `asset.reimport`: over one server, on the GPU, the picture of a world whose pack still kept
//! its models' images is the same, pixel for pixel, once they are in the texture store, and the
//! models are drawn from the store. That needs the CLI's pictures to take files handed over an
//! open renderer into the next picture without a change of the world (before 2026-11-27 they
//! synced on the world's revision only, and the rewritten models were not drawn until the
//! document changed). And `gamecraft-cli asset reimport DIR`, the same command from the
//! command line. Without an adapter the GPU test prints one line and passes, unless
//! `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

/// The small glTF models the automation crate's tests build with (two of them, here).
#[allow(dead_code)]
#[path = "../../../crates/gamecraft-automation/tests/common/models.rs"]
mod models;

use common::*;
use serde_json::{Value, json};
use std::path::Path;

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

/// A project `game` in `dir` whose pack is from before the store: two models that embed the
/// demo crate's image, with their records. Made with the binary.
fn old_project(dir: &Temp) {
    let examples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo/assets/models");
    let made = run_in(
        &dir.0,
        &["project", "new", "game", "--id", "game", "--name", "Game"],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let wood = models::embedded_image(&std::fs::read(examples.join("crate.glb")).unwrap());
    let models_dir = dir.path("game/assets/models");
    std::fs::create_dir_all(&models_dir).unwrap();
    for m in ["a", "b"] {
        std::fs::write(
            models_dir.join(format!("{m}.glb")),
            models::glb_with_image(&wood, m),
        )
        .unwrap();
        std::fs::write(
            models_dir.join(format!("{m}.glb.license.json")),
            r#"{"license": "CC0-1.0", "author": "The GameCraft project", "source_url": "https://example.org/models"}"#,
        )
        .unwrap();
    }
}

/// One picture of the scene, written to `name` in the temporary folder: the whole reply.
fn shot(s: &mut Server, name: &str) -> Value {
    s.reply(
        "view.render",
        json!({
            "width": 320,
            "height": 180,
            "path": name,
            "camera": {"position": [0, 1.4, 2.6], "target": [0, 0.5, 0], "fov_y_deg": 50},
        }),
    )
}

/// One picture that must succeed: what the renderer said about it.
fn picture(s: &mut Server, name: &str) -> Value {
    let reply = shot(s, name);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

/// (Pixels that differ, the largest difference of one channel, bytes that differ) between two
/// PNG files.
fn diff(dir: &Temp, a: &str, b: &str) -> (usize, u8, usize) {
    let decode = |name: &str| -> Vec<u8> {
        let mut reader =
            png::Decoder::new(std::io::Cursor::new(std::fs::read(dir.path(name)).unwrap()))
                .read_info()
                .unwrap();
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        buf
    };
    let (pa, pb) = (decode(a), decode(b));
    assert_eq!(pa.len(), pb.len(), "{a} and {b} are not the same size");
    let (mut pixels, mut largest, mut bytes) = (0, 0u8, 0);
    for (x, y) in pa
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pb.as_chunks::<4>().0.iter())
    {
        let mut differs = false;
        for k in 0..4 {
            if x[k] != y[k] {
                differs = true;
                bytes += 1;
                largest = largest.max(x[k].abs_diff(y[k]));
            }
        }
        pixels += usize::from(differs);
    }
    (pixels, largest, bytes)
}

#[test]
fn the_picture_is_the_same_pixel_for_pixel_after_a_reimport() {
    let dir = Temp::new("reimport");
    let root = dir.0.display().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    // A pack from before the store: two models that embed the same image (the demo crate's).
    old_project(&dir);
    s.ok("project.open", json!({"path": "game"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    // The first picture a renderer draws differs from every later one by one step of 8-bit
    // colour: it is the warm-up, not a reference.
    let warm = shot(&mut s, "warm.png");
    if warm["ok"] != true && !has_gpu(warm["error"].as_str().unwrap_or("")) {
        assert!(s.finish());
        return;
    }
    assert_eq!(warm["ok"], true, "{warm}");
    // The ground alone: what the two models add to it is what the store has to draw the same.
    picture(&mut s, "empty.png");
    for (i, m) in ["a", "b"].iter().enumerate() {
        s.ok(
            "entity.add",
            json!({"name": m.to_uppercase(), "position": [-0.55 + i as f64 * 1.1, 0, 0],
                   "components": [{"type": "model", "asset": format!("models/{m}.glb")}]}),
        );
    }
    let before = picture(&mut s, "before.png");
    let before_again = picture(&mut s, "before2.png");
    assert_eq!(before_again["stats"], before["stats"]);
    // The models are in the picture, and both are drawn.
    let models = diff(&dir, "empty.png", "before.png").0;
    println!(
        "the models cover {models} pixels; warm-up vs empty: {:?}",
        diff(&dir, "warm.png", "empty.png")
    );
    assert!(models > 50, "the models are not in the picture");
    let drawn: Vec<&str> = before["stats"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["drawn"].as_u64().unwrap() > 0)
        .map(|m| m["asset"].as_str().unwrap())
        .collect();
    assert_eq!(
        drawn,
        ["models/a.glb", "models/b.glb"],
        "{}",
        before["stats"]
    );

    let done = s.ok("asset.reimport", json!({}));
    assert_eq!(done["dry_run"], false, "{done}");
    let changed: Vec<&str> = done["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["changed"] == true)
        .map(|m| m["path"].as_str().unwrap())
        .collect();
    assert_eq!(changed, ["models/a.glb", "models/b.glb"], "{done}");
    assert_eq!(done["textures"].as_array().unwrap().len(), 1, "{done}");
    let store = stored(&dir);
    assert_eq!(store.len(), 1, "one texture in the store: {store:?}");

    // The same picture, pixel for pixel, from the store; the same counts.
    let after = picture(&mut s, "after.png");
    assert_eq!(after["stats"], before["stats"], "what was drawn changed");
    assert_eq!(after["problems"], before["problems"]);
    let after_again = picture(&mut s, "after2.png");
    assert_eq!(after_again["stats"], before["stats"]);
    // And once more after a dry run, which changes nothing.
    let dry = s.ok("asset.reimport", json!({"dry_run": true}));
    assert_eq!(dry["files"], json!([]), "{dry}");
    picture(&mut s, "again.png");
    assert!(s.finish());

    // Pixel for pixel, byte for byte: the picture after the reimport is the picture before,
    // the first after it as the later ones, and the one after a dry run too.
    for (what, a, b) in [
        ("before, before again", "before.png", "before2.png"),
        ("before, after", "before.png", "after.png"),
        ("before, after again", "before.png", "after2.png"),
        ("before, after the dry run", "before.png", "again.png"),
    ] {
        let d = diff(&dir, a, b);
        println!("diff {what}: {d:?}");
        assert_eq!(d, (0, 0, 0), "{what}: the picture changed");
    }
}

/// The texture files of the project in `dir`, sorted.
fn stored(dir: &Temp) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir.path("game/assets/textures"))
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

#[test]
fn asset_reimport_opens_the_project_and_answers_as_the_command_does() {
    let dir = Temp::new("reimport-cli");
    old_project(&dir);
    // A dry run says what would happen and writes nothing.
    let dry = run_in(&dir.0, &["asset", "reimport", "game", "--dry-run"]);
    assert_eq!(dry.code, 0, "{}", dry.err);
    let dry = &dry.json_lines()[0];
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert_eq!(dry["pack"], "game");
    let changed: Vec<&str> = dry["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["changed"] == true)
        .map(|m| m["path"].as_str().unwrap())
        .collect();
    assert_eq!(changed, ["models/a.glb", "models/b.glb"], "{dry}");
    assert_eq!(dry["textures"].as_array().unwrap().len(), 1, "{dry}");
    assert!(stored(&dir).is_empty());
    // Mistakes in the command line are usage errors (exit 2); a bad model is a failure (1).
    for args in [
        vec!["asset", "reimport"],
        vec!["asset", "frobnicate"],
        vec!["asset", "reimport", "game", "--dry-run=yes"],
    ] {
        let r = run_in(&dir.0, &args);
        assert_eq!(r.code, 2, "{args:?}: {}", r.err);
    }
    let bad = run_in(
        &dir.0,
        &["asset", "reimport", "game", "--path", "models/none.glb"],
    );
    assert_eq!(bad.code, 1);
    assert!(bad.err.contains("is not an asset"), "{}", bad.err);
    assert!(stored(&dir).is_empty());
    // One model, then the rest: the same files the command writes.
    let one = run_in(
        &dir.0,
        &["asset", "reimport", "game", "--path", "models/a.glb"],
    );
    assert_eq!(one.code, 0, "{}", one.err);
    let one = &one.json_lines()[0];
    let paths: Vec<&str> = one["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["models/a.glb"], "{one}");
    assert_eq!(stored(&dir).len(), 1);
    let rest = run_in(&dir.0, &["asset", "reimport", "game"]);
    assert_eq!(rest.code, 0, "{}", rest.err);
    let rest = &rest.json_lines()[0];
    assert_eq!(rest["dry_run"], false, "{rest}");
    assert_eq!(rest["textures"][0]["stored"], false, "{rest}");
    assert_eq!(rest["files"], json!(["assets/models/b.glb"]), "{rest}");
    assert_eq!(stored(&dir).len(), 1);
    // The help says how.
    let help = run_in(&dir.0, &["asset", "--help"]);
    assert_eq!(help.code, 0);
    assert!(
        help.out
            .contains("asset reimport DIR [--path P] [--dry-run]")
    );
    assert!(run(&["help", "asset"]).out.contains("--dry-run"));
}
