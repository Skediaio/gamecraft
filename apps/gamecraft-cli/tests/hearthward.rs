//! Hearthward, the networked example of `examples/hearthward`, through the built binary: the
//! world is what its `build.json` builds, its project opens, and a world nobody directs is
//! not left without an ember once it is played: fifteen seconds after Play the warden's
//! stand-in sets the ember down and the round's clock starts, with no trigger failing (and
//! nothing runs before Play: a server waits for its players). The round itself is played over the network
//! (`crates/gamecraft-net/tests/hearthward.rs`, `tests/net_hearthward.rs`).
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

fn game() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join("hearthward")
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn hearthward_world_is_what_its_build_script_builds() {
    let dir = game();
    let temp = Temp::new("hearthward-build");
    let built = temp.path("world.gamecraft");
    let ran = run(&[
        "run",
        "--new",
        r#"{"name": "Hearthward", "seed": 11}"#,
        "--script",
        &text(&dir.join("build.json")),
        "--out",
        &text(&built),
    ]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let fresh = run(&["info", &text(&built)]);
    let committed = run(&["info", &text(&dir.join("world.gamecraft"))]);
    assert_eq!(fresh.code, 0, "{}", fresh.err);
    assert_eq!(committed.code, 0, "{}", committed.err);
    assert!(
        fresh.out == committed.out,
        "hearthward: world.gamecraft is not what build.json builds; rebuild it with \
         tools/make_project.sh"
    );
}

#[test]
fn without_a_warden_the_stand_in_sets_the_ember_down_and_the_clock_starts() {
    let temp = Temp::new("hearthward-alone");
    // Play, as the start menu's button does; then nobody directs the game.
    let script = temp.write(
        "idle.json",
        r#"[["var.set", {"name": "phase", "value": 1}]]"#,
    );
    for world in [game().join("world.gamecraft"), game().join("project")] {
        let ran = run(&[
            "play",
            &text(&world),
            "--script",
            &text(&script),
            "--seconds",
            "20",
        ]);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        let state: Value = serde_json::from_str(&ran.out).unwrap();
        assert_eq!(state["trigger_errors"], json!([]), "{state}");
        assert_eq!(state["problems"], json!([]), "{state}");
        let hearth = state["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "hearth")
            .unwrap();
        assert_eq!(hearth["status"], "open", "{state}");
        let fired: Vec<&str> = state["fired"]
            .as_array()
            .map(|f| f.iter().filter_map(|t| t["trigger"].as_str()).collect())
            .unwrap_or_default();
        let round = state["timers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == "round")
            .unwrap();
        assert_eq!(round["state"], "running", "{state} (fired {fired:?})");
    }
}
