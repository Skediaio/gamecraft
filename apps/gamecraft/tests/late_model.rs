//! A page of a web export and a native window in one session, where a model comes late: a
//! script names it while the game is played, so the page fetches its file only then. The
//! export carries what was measured of it (`gamecraft_world::ModelMeasurements`), so the page
//! collides with it from the tick it is there, as the native window does, and both stand on
//! one hash (`docs/design/projects.md`, *Named only in play*).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::{Game, Start};
use gamecraft::late::Wanted;
use gamecraft_automation::{Access, Host};
use gamecraft_net::Relay;
use gamecraft_sim::DT;
use gamecraft_world::{MEASURED_FILE, ModelMeasurements, World};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
const RECORD: &str = r#"{"license": "CC0-1.0", "author": "Ada", "title": "Crate",
    "source_url": "https://example.org/crate"}"#;
/// When the ball has long come to rest on what lies under it.
const TICKS: u64 = 150;

/// A project whose script puts a solid crate under a falling ball once it is played, and its
/// export, in a folder of the test's own.
struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(host: &mut Host, command: &str, params: Value) -> Value {
    let line = json!({"id": 1, "method": "engine.execute",
        "params": {"command": command, "params": params}});
    let reply = gamecraft_automation::rpc::handle_line(host, &line.to_string()).expect("an answer");
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

fn made(name: &str) -> Made {
    let made = Made(std::env::temp_dir().join(format!("late-model-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&made.0);
    std::fs::create_dir_all(made.0.join("out")).unwrap();
    let root = Some(std::fs::canonicalize(&made.0).unwrap());
    let access = Access {
        read_root: root.clone(),
        write_root: root,
        ..Access::default()
    };
    let mut host = Host::new(World::new("late", 5), access);
    let script = "emit(\"entity.add\", #{name: \"Crate\", at: [0, 0], components: \
                  [#{type: \"model\", asset: \"models/crate.glb\", solid: true}]});";
    let ball = json!({"name": "Ball", "position": [0.1, 6, 0.05], "components": [
        {"type": "shape", "kind": "sphere", "size": [0.5, 0.5, 0.5], "color": [1, 0, 0]},
        {"type": "body", "mass_kg": 5}]});
    for (command, params) in [
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
        ),
        ("entity.add", ball),
        (
            "entity.add",
            json!({"name": "Ana", "at": [10, 0], "components": [{"type": "character"}]}),
        ),
        (
            "entity.add",
            json!({"name": "Ben", "at": [14, 0], "components": [{"type": "character"}]}),
        ),
        (
            "script.add",
            json!({"id": "late", "when": {"event": "start"}, "source": script}),
        ),
        (
            "project.new",
            json!({"path": "game", "id": "late", "name": "Late", "world": "main"}),
        ),
    ] {
        run(&mut host, command, params);
    }
    let models = made.0.join("game/assets/models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("crate.glb"), CRATE).unwrap();
    std::fs::write(models.join("crate.glb.license.json"), RECORD).unwrap();
    run(&mut host, "project.open", json!({"path": "game"}));
    let answer = run(
        &mut host,
        "project.export",
        json!({"path": "out/late.gamecraft", "with_assets": true}),
    );
    assert_eq!(answer["measured"], MEASURED_FILE, "{answer}");
    made
}

/// The world plays at once, as it must before a session of peers.
fn playing() -> Start {
    Start {
        menu: false,
        ..Start::default()
    }
}

fn native(made: &Made) -> Game {
    Game::from_project(&made.0.join("game"), &playing()).expect("the project opens")
}

/// A window with what the page has of the export when it starts: the world file, the files
/// that world names, and, with `measured`, the measurements of those it does not.
fn page(made: &Made, measured: bool) -> Game {
    let out = made.0.join("out");
    let read = |path: &Path| std::fs::read(path).map_err(|e| e.to_string());
    let text = std::fs::read_to_string(out.join("late.gamecraft")).unwrap();
    let mut world = World::from_json(&text).unwrap();
    let wanted = Wanted::of_world(&world);
    assert!(
        wanted.models.is_empty(),
        "the crate comes late: {:?}",
        wanted.models
    );
    let assets = out.join("assets");
    let loaded = pollster::block_on(gamecraft::assets::load(wanted.models, |path: String| {
        std::future::ready(read(&assets.join(path)))
    }));
    let mut given = ModelMeasurements::default();
    if measured {
        given = ModelMeasurements::from_bytes(&read(&out.join(MEASURED_FILE)).unwrap()).unwrap();
    }
    given.extend(loaded.measured);
    given.give(&mut world);
    Game::open(world, &playing()).expect("the page opens the world")
}

fn tick(game: &Game) -> u64 {
    game.session().live().map_or(0, |sim| sim.tick())
}

fn hash(game: &Game) -> u64 {
    game.session().live().map_or(0, |sim| sim.state_hash())
}

fn ball_height(game: &Game) -> f64 {
    let world = game.session().current_world();
    let id = world.find("Ball").unwrap();
    world.entity(id).unwrap().position[1]
}

#[test]
fn a_page_and_a_native_window_agree_on_a_model_that_comes_late() {
    let made = made("peers");
    let (mut window, mut page) = (native(&made), page(&made, true));
    let mut relay = Relay::bind("127.0.0.1:0", 2, window.session().document()).unwrap();
    let url = relay.url();
    window.join_peers(&url, 0, 2, "window").unwrap();
    page.join_peers(&url, 1, 2, "page").unwrap();
    let mut now = 0;
    while tick(&window) < TICKS || tick(&page) < TICKS || tick(&window) != tick(&page) {
        now += 1;
        assert!(
            now < 5000,
            "the window is at {}, the page at {}: {:?} {:?}",
            tick(&window),
            tick(&page),
            window.take_peer_lines(),
            page.take_peer_lines()
        );
        relay.pump(now);
        // Who is ahead waits, so that both come to stand on one tick.
        let (at_window, at_page) = (tick(&window), tick(&page));
        if at_window <= at_page {
            window.frame(DT);
        }
        if at_page <= at_window {
            page.frame(DT);
        }
        std::thread::yield_now();
    }
    assert_eq!(hash(&window), hash(&page), "at tick {}", tick(&window));
    assert!(ball_height(&page) > 0.8, "the ball lies on the crate");
}

/// Why the export carries them: without, the ball falls through the crate on the page alone.
#[test]
fn without_the_measurements_the_page_s_world_parts_from_the_native_one() {
    let made = made("alone");
    let play = |mut game: Game| {
        let line = json!({"id": 1, "method": "engine.execute",
            "params": {"command": "sim.step", "params": {"ticks": TICKS}}});
        game.control(&line.to_string()).unwrap();
        assert_eq!(tick(&game), TICKS);
        (hash(&game), ball_height(&game))
    };
    let window = play(native(&made));
    assert_eq!(play(page(&made, true)), window);
    let bare = play(page(&made, false));
    assert_ne!(bare.0, window.0);
    assert!(bare.1 < 0.5 && window.1 > 0.8, "{bare:?} {window:?}");
}
