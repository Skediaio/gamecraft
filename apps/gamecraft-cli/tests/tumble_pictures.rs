//! Tumble's two stills: the yard before the first throw and after the last, each with the
//! game's own HUD profile over it. They need a GPU. Without an adapter these tests print one
//! line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a
//! failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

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

type Picture = (u32, u32, Vec<u8>);

/// Decodes a PNG into (width, height, RGBA pixels).
fn decode_rgba(bytes: &[u8]) -> Picture {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let step = info.color_type.samples();
    let rgba: Vec<u8> = data
        .chunks_exact(step)
        .flat_map(|p| {
            let mut px = vec![p[0], p[1], p[2], 255];
            if step == 4 {
                px[3] = p[3];
            }
            px
        })
        .collect();
    (info.width, info.height, rgba)
}

/// Pixels of a rectangle that differ between two pictures.
fn differing(a: &Picture, b: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if a.2[i..i + 4] != b.2[i..i + 4] {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle in the blue of the balls (lit or in shadow).
fn blue(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if b > r + 40 && b > g + 20 {
                n += 1;
            }
        }
    }
    n
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn example(name: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join(name)
}

fn widgets(state: &Value, bind: &str) -> Value {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))["value"]
        .clone()
}

#[test]
fn the_stills_show_the_stack_the_balls_and_the_counters() {
    let dir = Temp::new("tumble-stills");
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
    copy_tree(&example("tumble"), &dir.path("tumble"));
    s.ok("project.open", json!({"path": "tumble"}));
    s.ok("sim.start", json!({}));
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "tumble"});
    let before = s.reply("view.render", still("before.png"));
    if before["ok"] != true && !has_gpu(before["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(
        before["result"]["hud"],
        json!({"profile": "tumble", "drawn": 4})
    );
    assert_eq!(before["result"]["problems"], json!([]), "{before}");
    let state = s.ok("hud.state", json!({"profile": "tumble"}));
    assert_eq!(widgets(&state, "var.balls_left"), json!(3.0), "{state}");
    assert_eq!(widgets(&state, "var.crates_on"), json!(11.0), "{state}");

    // The playthrough, command by command, then four seconds for everything to come to rest.
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("tumble").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    for step in script.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 240}));
    let after = s.ok("view.render", still("after.png"));
    assert_eq!(
        after["hud"],
        json!({"profile": "tumble", "drawn": 4}),
        "{after}"
    );
    assert_eq!(after["problems"], json!([]), "{after}");
    let state = s.ok("hud.state", json!({"profile": "tumble"}));
    assert_eq!(widgets(&state, "var.balls_left"), json!(0.0), "{state}");
    assert_eq!(widgets(&state, "var.crates_on"), json!(0.0), "{state}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (before, after) = (pic("before.png"), pic("after.png"));
    // The counters at the top left: every count changed.
    let hud = differing(&before, &after, (0, 0, 400, 140));
    // The stack on the plinth: the crates are gone.
    let stack = differing(&before, &after, (680, 215, 800, 335));
    // The throwing spot: the three blue balls lay here.
    let (balls_before, balls_after) = (
        blue(&before, (390, 440, 610, 575)),
        blue(&after, (390, 440, 610, 575)),
    );
    println!(
        "stills: hud pixels changed {hud}, stack pixels changed {stack}, blue on the spot before {balls_before}, after {balls_after}"
    );
    assert!(hud > 2000, "the counters did not change: {hud}");
    assert!(
        stack > 100 * 120 * 6 / 10,
        "the stack still stands: {stack}"
    );
    assert!(
        balls_before > 800,
        "no balls on the spot before: {balls_before}"
    );
    assert!(balls_after < 50, "balls left on the spot: {balls_after}");
}
