//! `view.stats` on a host without a window: the pictures it draws are its frames. Needs a
//! GPU; without an adapter the test prints one line and passes, unless
//! `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};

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

/// A headless host measures what a scene costs: two pictures of a world, then `view.stats`
/// answers the draws, the triangles and the processor's time of them under the window's
/// names, leaves out what a picture does not have (absent, never 0) and names it.
#[test]
fn a_host_without_a_window_measures_the_pictures_it_draws() {
    let dir = Temp::new("head-stats");
    let mut s = Server::start("serve", &[], &dir.0);
    s.ok("file.new", json!({"name": "Yard"}));
    s.ok(
        "terrain.set",
        json!({"kind": "noise", "size_m": 64, "cell_m": 2, "relief_m": 3, "seed": 2}),
    );
    for i in 0..12 {
        s.ok(
            "entity.add",
            json!({"name": format!("Crate {i}"), "at": [i * 2 - 12, 6],
                   "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
        );
    }
    // Nothing drawn yet: nothing to tell, and the error says what to do.
    let none = s.reply("view.stats", json!({}));
    assert_eq!(none["ok"], false, "{none}");
    let why = none["error"].as_str().unwrap();
    assert!(
        why.contains("view.stats") && why.contains("view.render"),
        "{why}"
    );

    let shot = json!({"width": 240, "height": 135,
                      "camera": {"position": [0, 6, -14], "target": [0, 0, 6], "fov_y_deg": 50}});
    let first = s.reply("view.render", shot.clone());
    if first["ok"] != true && !has_gpu(first["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(first["ok"], true, "{first}");
    let first = &first["result"];
    let second = s.ok("view.render", shot.clone());
    let stats = s.ok("view.stats", json!({}));
    println!("{stats:#}");

    assert_eq!(stats["frames_are"], "pictures", "{stats}");
    assert_eq!(stats["frames"], 2, "{stats}");
    assert_eq!(stats["since_reset"], 2, "{stats}");
    assert_eq!(stats["size"], json!([240, 135]), "{stats}");
    // The work is the pictures' own counts.
    let triangles = |of: &Value| of["stats"]["triangles"].as_u64().unwrap();
    assert!(triangles(&second) > 0);
    assert_eq!(
        stats["work_max"]["triangles"].as_u64().unwrap(),
        triangles(first).max(triangles(&second)),
        "{stats}"
    );
    assert_eq!(
        stats["work"]["triangles"].as_f64().unwrap(),
        (triangles(first) + triangles(&second)) as f64 / 2.0,
        "{stats}"
    );
    assert!(stats["work_max"]["calls"].as_u64().unwrap() > 0, "{stats}");
    assert!(
        stats["work_max"]["instances"].as_u64().unwrap() > 0,
        "{stats}"
    );
    let passes = stats["passes"].as_array().unwrap();
    assert!(
        passes.iter().any(|p| p["draws"].as_u64().unwrap() > 0),
        "{stats}"
    );
    // No map over these pictures: its counters are there and say so.
    assert_eq!(stats["work_max"]["map_quads"], 0, "{stats}");
    assert_eq!(stats["work_max"]["sheet_bytes"], 0, "{stats}");
    assert_eq!(
        stats["sheet_images"],
        json!({"there": 0, "coming": 0}),
        "{stats}"
    );
    // The first picture built the scene, the second drew the scene that stood.
    assert_eq!(stats["work_max"]["rebuilds"], 1, "{stats}");
    assert_eq!(stats["work"]["rebuilds"], 0.5, "{stats}");
    assert_eq!(stats["scene"]["rebuilds"], 1, "{stats}");
    // The processor's time, whole and by stage.
    let frame = &stats["frame_ms"];
    assert!(frame["last"].as_f64().unwrap() > 0.0, "{stats}");
    assert!(frame["max"].as_f64().unwrap() >= frame["avg"].as_f64().unwrap());
    for stage in ["sync", "build", "plants", "pose", "draw"] {
        let of = &stats["stages_ms"][stage];
        assert!(
            of["avg"].is_number() && of["max"].is_number(),
            "{stage}: {stats}"
        );
    }
    assert!(stats["stages_ms"]["sync"]["max"].as_f64().unwrap() > 0.0);
    assert!(stats["stages_ms"]["draw"]["avg"].as_f64().unwrap() > 0.0);
    let stages: f64 = ["sync", "pose", "draw"]
        .iter()
        .map(|stage| stats["stages_ms"][stage]["avg"].as_f64().unwrap())
        .sum();
    assert!(
        stages <= frame["avg"].as_f64().unwrap() * 1.001,
        "the stages are parts of the frame: {stats}"
    );
    // What a picture does not have is absent and named.
    let left: Vec<&str> = stats["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    for name in [
        "fps",
        "stages_ms.tick",
        "stages_ms.world",
        "stages_ms.frame",
        "stages_ms.encode",
        "stages_ms.wait",
        "stages_ms.present",
        "work.ticks",
        "work_max.ticks",
        "gpu_ms",
    ] {
        assert!(left.contains(&name), "{name} is not named: {stats}");
        let pointer = format!("/{}", name.replace('.', "/"));
        assert_eq!(stats.pointer(&pointer), None, "{name} is there: {stats}");
    }

    // A reset forgets them after answering; a bad parameter names itself.
    let kept = s.ok("view.stats", json!({"reset": true}));
    assert_eq!(kept["frames"], 2, "{kept}");
    let gone = s.reply("view.stats", json!({}));
    assert_eq!(gone["ok"], false, "{gone}");
    s.ok("view.render", shot);
    let again = s.ok("view.stats", json!({}));
    assert_eq!(again["frames"], 1, "{again}");
    assert_eq!(again["work"]["rebuilds"], 0.0, "{again}");
    let bad = s.reply("view.stats", json!({"reset": "yes"}));
    assert_eq!(bad["ok"], false, "{bad}");
    assert!(bad["error"].as_str().unwrap().contains("`reset`"), "{bad}");
    assert!(s.finish());
}
