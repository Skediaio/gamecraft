//! A page as a rollback peer at a relay (`docs/design/rollback.md`, *As built: the page as a
//! peer*), with the window's own code path standing in for the page, as `hearthward_pages`
//! stands in for two pages: the same join (`net.join {url, seat, peers, name}`), the same
//! script (`?script=`), the same hold at a tick (`?ticks=`) and the same frame loop a page in
//! Chromium runs (`game/net.rs`, `game.rs`). A native peer of the command line plays the other
//! seat over a real relay with delay, jitter and loss.
//!
//! The oracles: the rollback-seesaw scene ends on its pinned hash `138825fe3854d3c8` at tick 180
//! on both peers, the page's confirmed through 180 (its hash of the tick was told to the other
//! and matched); and a page that joins a running session late replays the confirmed ticks,
//! catches up with the present and ends on the native peer's hash at tick 300. The page in
//! headless Chromium plays the same two scenes in `browser-smoke/relay-smoke.mjs`, from the
//! scene files these tests keep in `out/relay-page/`: the two worlds and the two scripts.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

// What peers must end on, on any machine: the command line's relay tests ask the same.
#[path = "../../gamecraft-cli/tests/common/peers.rs"]
#[allow(dead_code)]
mod peers;

// `gamecraft-cli` beside the window's binary, refused with a sentence when it is stale or
// speaks another protocol (2026-12-30: a stale one looked like a hang).
#[path = "common/cli.rs"]
mod command_line;

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use command_line::cli;
use gamecraft::game::Game;
use gamecraft_world::EntityId;
use gamecraft_world::joint::{Joint, JointKind, Revolute};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use serde_json::{Value, json};

/// The hash every peer and one session of the seesaw end on at tick 180.
const SEESAW_HASH: &str = "138825fe3854d3c8";

/// How long a page stands in for before the test gives up, saying where it stands: many
/// times what the scenes need (the seesaw's 180 ticks are three seconds, the late join's 300
/// ticks five, the native peer settles ten seconds more).
const MOST_S: u64 = 90;

/// A quarter of a second: the long frame of the hold test. Its time really passes (the page
/// frames not at all meanwhile, as on a machine too busy to frame) and is then given as the
/// frame's time, so the page's clock says what its host lived. The page stands on the hold
/// for as long again, through one more such frame, with the tick confirmed.
const A_QUARTER: Duration = Duration::from_millis(250);

/// How long the page of the hold test has to stand on the hold, the native peer confirming
/// the tick, before the test gives up, saying where it stands: a frame or two are needed on a
/// quiet machine. The frames are given in real time, as a browser's are, for the native peer
/// runs in real time beside the page; a wait bounded by a count of frames would be a
/// wall-clock bound in disguise.
const HOLD_S: u64 = 30;

/// Keeps a scene's file for the browser smoke (`browser-smoke/relay-smoke.mjs --dir`), at
/// the workspace's `out/relay-page/`.
fn keep(name: &str, text: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../out/relay-page")
        .join(name);
    let _ = std::fs::create_dir_all(path.parent().unwrap());
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("`{}` was not kept: {e}", path.display());
    }
}

/// A temporary folder, removed when it goes out of scope.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir =
            std::env::temp_dir().join(format!("gamecraft-relay-page-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a process said on its standard error, drained on its own thread (a pipe nobody
/// reads would end the process on its next line).
#[derive(Clone)]
struct Log(Arc<Mutex<String>>);

impl Log {
    fn drain(stderr: impl Read + Send + 'static) -> Log {
        let text = Arc::new(Mutex::new(String::new()));
        let kept = Arc::clone(&text);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                kept.lock().unwrap().push_str(&line);
                line.clear();
            }
        });
        Log(text)
    }

    fn text(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

/// A relay that runs (`gamecraft-cli serve --relay`), and what it says.
struct Relay {
    child: Child,
    url: String,
    log: Log,
}

impl Relay {
    /// Starts `serve --relay --world FILE` for the world in `file`, with `args`, on any free
    /// port, and reads its address.
    fn start(file: &str, args: &[&str]) -> Relay {
        let mut child = Command::new(cli())
            .args(["serve", "--relay", "--world", file, "--net", "127.0.0.1:0"])
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut errors = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        errors.read_line(&mut line).unwrap();
        let url = line
            .split_whitespace()
            .find(|word| word.starts_with("ws://"))
            .unwrap_or_else(|| panic!("no address in `{line}`"))
            .to_string();
        let log = Log::drain(errors);
        Relay { child, url, log }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A headless peer of the command line at the relay.
fn peer(relay: &Relay, file: &str, seat: &str, args: &[&str]) -> Child {
    Command::new(cli())
        .args([
            "join",
            &relay.url,
            "--file",
            file,
            "--peers",
            "2",
            "--seat",
            seat,
            "--name",
            &format!("peer{seat}"),
        ])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// What a peer printed and said, and how it ended.
fn report(child: Child) -> (Value, String, bool) {
    let out = child.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let report = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "a peer printed `{}`: {e}\n{said}",
            String::from_utf8_lossy(&out.stdout)
        )
    });
    (report, said, out.status.success())
}

/// The command `command` with `params` on the window's own session, as a line of its control
/// channel; must succeed.
fn run(window: &mut Game, command: &str, params: Value) -> Value {
    let line = json!({"id": 0, "method": "engine.execute", "params": {"command": command, "params": params}});
    let reply: Value = serde_json::from_str(&window.control(&line.to_string()).expect("a reply"))
        .expect("the reply is JSON");
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

/// The scene's world (`gamecraft-wasmcheck`'s `rollback-seesaw`, copied: the hash proves the
/// copy true): two characters, `Ann` facing east and `Bob` two metres south of her, a seesaw
/// four metres east of them and a ball of 30 kg two metres above its far end, on flat ground.
fn seesaw_world() -> (World, u64, u64) {
    let mut world = World::new("rollback-seesaw", 0xbb67_ae85_84ca_a73b);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let character = |name: &str, position: [f64; 3], rotation_y_deg: f64| EntityDraft {
        name: name.into(),
        position,
        rotation_y_deg,
        components: vec![Component::Character(Character::default())],
        ..EntityDraft::default()
    };
    let ann = world.add_entity(character("Ann", [0.0; 3], 90.0)).unwrap();
    let bob = world
        .add_entity(character("Bob", [0.0, 0.0, 2.0], 0.0))
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Plank".into(),
            position: [6.0, 0.3, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [4.0, 0.1, 0.6],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(20.0)),
                Component::Joint(Joint::to_world(JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-25.0, 25.0]),
                    motor: None,
                    actuator: None,
                }))),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Ball".into(),
            position: [7.6, 2.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [0.3; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(30.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    (world, ann.0, bob.0)
}

/// The scene's record of a character before frame `at`: `Ann` walks east (forward 1, a run
/// every thirteenth frame) and jumps at frame 30; `Bob` walks sideways (forward 0.5, his
/// footing changing every frame) from frame 20 and jumps at frames 45 and 100.
fn record(who: char, at: u64) -> Option<Value> {
    match who {
        'a' => Some(if at == 30 {
            json!({"forward": 1, "jump": true})
        } else {
            json!({"forward": 1, "run": at.is_multiple_of(13)})
        }),
        _ => {
            if at < 20 {
                None
            } else if at == 45 || at == 100 {
                Some(json!({"forward": 0.5, "right": 1, "jump": true}))
            } else {
                Some(
                    json!({"forward": 0.5, "right": if at.is_multiple_of(2) { 1.0 } else { 0.75 }}),
                )
            }
        }
    }
}

/// The script of a peer as the page and the command line read it: the scene's records, each
/// with the tick it is given before. The command line's peer names its character in every
/// record (`entity`); the page's script names none: the window plays its own.
fn script(who: char, entity: Option<u64>) -> Value {
    Value::Array(
        (1..=180)
            .filter_map(|at| {
                record(who, at).map(|mut input| {
                    if let Some(entity) = entity {
                        input["entity"] = json!(entity);
                    }
                    json!({"tick": at, "input": input})
                })
            })
            .collect(),
    )
}

/// Flat land and two players, for a session a page joins late.
fn walkers_world() -> World {
    walkers_world_at(60.0, 66.0)
}

/// [`walkers_world`] with `ana` at `ana_x` and `ben` at `ben_x`: both inside the terrain
/// (128 metres, so 64 from its middle), where the simulation keeps a character.
fn walkers_world_at(ana_x: f64, ben_x: f64) -> World {
    let mut world = World::new("two-walkers", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for (name, x) in [("ana", ana_x), ("ben", ben_x)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 60.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.validate().unwrap();
    world
}

/// The page's stand-in at the relay: the window over `world`, playing at once, following
/// `script` and holding at `tick`, joined as `seat` of `peers` peers named `name`.
fn page(world: World, relay: &Relay, seat: u8, script: Option<Value>, tick: u64) -> Game {
    let mut page = Game::new(world);
    if let Some(script) = script {
        page.follow_script(&script)
            .expect("the window follows the script");
    }
    page.hold_at(Some(tick));
    page.join_peers(&relay.url, seat, 2, "page")
        .expect("the window joins the relay");
    page
}

/// Frames the page as a browser does, until its session of peers says it stepped `tick`
/// ticks and confirmed them, or ended: the frame's time is the wall time that passed since
/// the frame before (the link's clock is wall time in ticks, so a page that frames without
/// waiting would run ahead of the relay), a millisecond of sleep between two, as a fast
/// browser's frames. Returns the `net.state` it ended on and the lines it told.
fn play_until(page: &mut Game, tick: u64) -> (Value, Vec<String>) {
    let mut told = Vec::new();
    let started = Instant::now();
    let mut last = 0.0;
    let mut last_told = 0;
    loop {
        let now = started.elapsed().as_secs_f64();
        page.frame(now - last);
        last = now;
        told.extend(page.take_notices());
        let state = match page.net_role() {
            Some(_) => run(page, "net.state", json!({})),
            None => panic!(
                "the page is in no session after a frame (it was refused or left):\n  {}",
                told.join("\n  ")
            ),
        };
        let phase = state["phase"].as_str().unwrap_or("");
        if matches!(phase, "refused" | "failed" | "left") {
            panic!(
                "the page's session ended at phase {phase} ({}) after tick {}:\n  {}",
                state["reason"],
                state["tick"],
                told.join("\n  ")
            );
        }
        if phase == "running"
            && state["tick"].as_u64() == Some(tick)
            && state["confirmed_tick"]
                .as_u64()
                .is_some_and(|confirmed| confirmed >= tick)
        {
            return (state, told);
        }
        assert!(
            started.elapsed() < Duration::from_secs(MOST_S),
            "the page did not reach tick {tick} with it confirmed in {MOST_S} s: {state}\n  {}",
            told.join("\n  ")
        );
        // A line a second, for the log: where the page stands.
        if started.elapsed().as_secs() > last_told {
            last_told = started.elapsed().as_secs();
            println!(
                "  [{last_told:>3} s] tick {}, confirmed {}, catch-up {}, waiting {:?}, phase \
                 {phase}",
                state["tick"],
                state["confirmed_tick"],
                state["catch_up_ticks"],
                state["waiting_for"]
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The page as a peer, the window's code path standing in for the browser's page, and a
/// native peer play the seesaw over a lossy relay to the hash one session of the scene ends
/// on: the page follows the scene's script and holds at tick 180, so its hash of the tick is
/// read while it stands. Nothing is told on the way but what the session says.
#[test]
fn a_page_and_a_cli_peer_play_the_seesaw_over_a_lossy_relay_to_the_pinned_hash() {
    let temp = Temp::new("seesaw");
    let (world, ann, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let script_a = script('a', Some(ann));
    keep("seesaw.gamecraft", &world.to_json().unwrap());
    keep("a.json", &script_a.to_string());
    keep("b.json", &script('b', None).to_string());
    let script_a = temp.write("a.json", &script_a.to_string());
    let script_b = script('b', None);
    let session_log = temp.0.join("log.json");
    // Every forwarded frame takes three to five ticks, a tenth is lost and a fiftieth comes
    // twice. The session waits for the page: it says hello once its frames run steady, a
    // minute or two into a software adapter's first frame.
    let relay = Relay::start(
        file.to_str().unwrap(),
        &[
            "--delay",
            "3",
            "--jitter",
            "2",
            "--loss",
            "100",
            "--dup",
            "20",
            "--start-wait",
            "36000",
        ],
    );
    let native = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &[
            "--ticks",
            "180",
            "--settle",
            "600",
            "--wait",
            "36000",
            "--script",
            script_a.to_str().unwrap(),
            "--log",
            session_log.to_str().unwrap(),
        ],
    );
    let mut page = page(world, &relay, 1, Some(script_b), 180);
    assert_eq!(page.net_role(), Some("peer"));
    let (state, told) = play_until(&mut page, 180);
    println!("page: {state}\n  {}", told.join("\n  "));
    assert!(
        told.iter().all(|line| !line.starts_with("Error")),
        "{}",
        told.join("\n  ")
    );
    let brief = page.net_brief();
    println!("brief: {brief}");
    let (native, said, ok) = report(native);
    println!("native: {native}\n  {said}\nrelay: {}", relay.log.text());
    assert!(ok, "the native peer did not end well: {said}");
    assert_eq!(native["ended"], Value::Null, "{native}");
    assert_eq!(native["net"]["confirmed_tick"], 180, "{native}");
    assert_eq!(native["net"]["desync"], Value::Null, "{native}");
    assert!(
        native["net"]["links"]
            .as_array()
            .unwrap()
            .iter()
            .any(|link| link["seat"] == 1 && link["joined"] == true),
        "the native peer did not know the page: {}",
        native["net"]
    );
    // The page: running, at 180, confirmed through 180 (its hash of the tick was told and
    // matched), the rollbacks of a link of three to five ticks, and the pinned hash while it
    // holds.
    assert_eq!(state["role"], "peer", "{state}");
    assert_eq!(state["mode"], "relay", "{state}");
    assert_eq!(state["tick"], 180, "{state}");
    assert_eq!(state["confirmed_tick"], 180, "{state}");
    assert_eq!(state["desync"], Value::Null, "{state}");
    assert!(
        state["rollbacks"].as_u64().unwrap_or(0) >= 1,
        "the page stepped nothing again over a link of three to five ticks: {state}"
    );
    assert!(
        state["packets_received"].as_u64().unwrap_or(0) > 100,
        "the page received too few packets: {state}"
    );
    assert_eq!(brief["role"], "peer", "{brief}");
    assert_eq!(brief["peer"]["phase"], "running", "{brief}");
    assert_eq!(brief["peer"]["tick"], 180, "{brief}");
    assert_eq!(brief["peer"]["holding"], true, "{brief}");
    peers::assert_end_as_one(
        &file,
        &peers::log_of(&session_log),
        180,
        SEESAW_HASH,
        [
            &native,
            &json!({"hash": brief["peer"]["hash"], "net": state}),
        ],
    );
    assert_eq!(brief["script"]["done"], true, "{brief}");
    assert_eq!(
        page.session()
            .live()
            .map(|sim| format!("{:016x}", sim.state_hash())),
        native["hash"].as_str().map(str::to_string),
        "the hash of the world the page shows while it holds"
    );
    let log = relay.log.text();
    assert!(
        log.contains("Peer 0 (`peer0`) is seated") && log.contains("Peer 1 (`page`) is seated"),
        "{log}"
    );
    assert!(log.contains("The session starts with peers 0, 1"), "{log}");
}

/// A page that joins a running session late: its world stepped before it joined, so it starts
/// over from tick 0, replays the confirmed ticks to the relay's head, catches up with the
/// present without input, and ends on the native peer's hash at tick 300.
#[test]
fn a_page_that_joins_late_catches_up_to_the_head_and_ends_on_the_native_peers_hash() {
    let temp = Temp::new("late");
    let world = walkers_world();
    keep("walkers.gamecraft", &world.to_json().unwrap());
    let file = temp.write("walkers.gamecraft", &world.to_json().unwrap());
    // The session starts a second and a half after the first hello with whoever is there.
    let relay = Relay::start(
        file.to_str().unwrap(),
        &[
            "--start-wait",
            "90",
            "--delay",
            "2",
            "--jitter",
            "1",
            "--loss",
            "50",
        ],
    );
    let native = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &["--ticks", "300", "--settle", "600", "--walk", "90"],
    );
    std::thread::sleep(Duration::from_millis(2500));
    let mut page = Game::new(world);
    // The page played its own world for a moment before it joined, as a page does while its
    // frames run steady: the join starts it over from tick 0.
    for _ in 0..10 {
        page.frame(1.0 / 60.0);
    }
    let before = page.session().live().map_or(0, |sim| sim.tick());
    assert!(before > 0, "the page's world stepped before it joined");
    page.hold_at(Some(300));
    page.join_peers(&relay.url, 1, 2, "page")
        .expect("the window joins the relay");
    assert_eq!(
        page.session().live().map_or(0, |sim| sim.tick()),
        0,
        "the join started the world over from tick 0"
    );
    let (state, told) = play_until(&mut page, 300);
    println!("page: {state}\n  {}", told.join("\n  "));
    assert!(
        told.iter().all(|line| !line.starts_with("Error")),
        "{}",
        told.join("\n  ")
    );
    let brief = page.net_brief();
    let (native, said, ok) = report(native);
    println!("native: {native}\n  {said}\nrelay: {}", relay.log.text());
    assert!(ok, "the native peer did not end well: {said}");
    assert_eq!(native["ended"], Value::Null, "{native}");
    assert_eq!(native["net"]["tick"], 300, "{native}");
    assert_eq!(native["net"]["desync"], Value::Null, "{native}");
    assert_ne!(native["hash"], Value::Null);
    assert_eq!(state["tick"], 300, "{state}");
    assert_eq!(state["confirmed_tick"], 300, "{state}");
    assert_eq!(state["desync"], Value::Null, "{state}");
    let start = state["start_tick"].as_u64().unwrap_or(0);
    let caught_up = state["catch_up_ticks"].as_u64().unwrap_or(0);
    assert!(start > 0, "the page was not welcomed late: {state}");
    assert!(
        caught_up >= start,
        "the page replayed {caught_up} ticks where its head was {start}: {state}"
    );
    assert_eq!(brief["peer"]["hash"], native["hash"], "{brief} vs {native}");
    assert!(
        told.iter()
            .any(|line| line.contains("were replayed to tick")),
        "{}",
        told.join("\n  ")
    );
    let log = relay.log.text();
    assert!(log.contains("The session starts with peer 0"), "{log}");
    assert!(
        log.contains("Peer 1 joined late and stands at tick"),
        "{log}"
    );
}

/// A script is a peer's: the window keeps it from before it is one, as a plan is kept for a
/// client, refuses one that is not a script naming what is wrong, and refuses one while it
/// serves a server (a script says every record of the window's player, and a server plays it).
#[test]
fn a_script_is_kept_until_the_window_is_a_peer_and_refused_while_it_serves() {
    let mut window = Game::new(walkers_world());
    let script = json!([{"tick": 1, "input": {"forward": 1}}]);
    window
        .follow_script(&script)
        .expect("kept until the window is a peer");
    for (bad, said) in [
        (json!({"tick": 1}), "not a JSON list of {tick, input}"),
        (
            json!([{"tick": 1, "input": "walk"}]),
            "has no `input` object",
        ),
    ] {
        let e = window.follow_script(&bad).unwrap_err();
        assert!(e.contains(said), "{bad}: {e}");
    }
    window.serve(0).expect("the window serves its world");
    let e = window.follow_script(&script).unwrap_err();
    assert!(e.contains("serves"), "{e}");
    window.leave().expect("net.leave");
    window
        .follow_script(&script)
        .expect("kept again once the window is in no session");
}

/// Frames a page that asks a relay until it is refused, saying why on the page and on the
/// console: the lines kept for the page (`take_peer_lines`, what `?relay=`'s page shows) and
/// those told (`take_notices`). Panics with what was said when no refusal came in time.
fn refuse(page: &mut Game) -> (Vec<String>, Vec<String>) {
    let started = Instant::now();
    let mut last = 0.0;
    let (mut told, mut shown) = (Vec::<String>::new(), Vec::<String>::new());
    while !shown.iter().any(|line| line.contains("refused")) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the relay refused nothing in 30 s:\n  {}",
            told.join("\n  ")
        );
        let now = started.elapsed().as_secs_f64();
        page.frame(now - last);
        last = now;
        told.extend(page.take_notices());
        shown.extend(page.take_peer_lines());
        std::thread::sleep(Duration::from_millis(1));
    }
    (shown, told)
}

/// A page of another world ends on the relay's card, before it says hello: the page is told
/// why, in a line kept for the page, and goes on playing its own world in no session.
#[test]
fn a_page_of_another_world_is_refused_by_the_relays_card_and_shows_why() {
    let temp = Temp::new("another-world");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let relay = Relay::start(file.to_str().unwrap(), &[]);
    let mut page = Game::new(walkers_world());
    page.join_peers(&relay.url, 1, 2, "page")
        .expect("the window opens its link to the relay");
    let (shown, told) = refuse(&mut page);
    let line = shown
        .iter()
        .find(|line| line.contains("refused"))
        .expect("the refusal");
    assert!(
        line.starts_with("The relay refused this window: the world differs"),
        "{line}"
    );
    assert!(
        told.iter().any(|said| said == line),
        "the console was not told:\n  {}",
        told.join("\n  ")
    );
    assert_eq!(page.net_role(), None, "the page is in no session");
    assert_eq!(
        page.net_brief()["peer"],
        Value::Null,
        "{:?}",
        page.net_brief()
    );
    let relay_log = relay.log.text();
    assert!(
        !relay_log.contains("(`page`) is seated"),
        "the stranger was seated:\n{relay_log}"
    );
    // The world goes on as it stands: the page plays its own world.
    let tick = run(&mut page, "sim.state", json!({}))["tick"]
        .as_u64()
        .expect("a tick");
    page.frame(0.1);
    let after = run(&mut page, "sim.state", json!({}))["tick"]
        .as_u64()
        .expect("a tick");
    assert!(after > tick, "{tick} then {after}");
}

/// A page that asks a seat that is taken is refused at its hello, with the sentence of the
/// relay, and the page shows it.
#[test]
fn a_page_that_asks_a_taken_seat_is_refused_and_shows_why() {
    let temp = Temp::new("taken-seat");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let relay = Relay::start(file.to_str().unwrap(), &["--start-wait", "36000"]);
    let mut native = peer(
        &relay,
        file.to_str().unwrap(),
        "1",
        &["--ticks", "1", "--settle", "600"],
    );
    let seated = Instant::now();
    while !relay.log.text().contains("Peer 1 (`peer1`) is seated") {
        assert!(
            seated.elapsed() < Duration::from_secs(30),
            "the native peer was not seated:\n{}",
            relay.log.text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut page = Game::new(world);
    page.join_peers(&relay.url, 1, 2, "page")
        .expect("the window opens its link to the relay");
    let (shown, _) = refuse(&mut page);
    let line = shown
        .iter()
        .find(|line| line.contains("refused"))
        .expect("the refusal");
    assert!(
        line.contains("seat 1 is taken") && line.contains("peer1"),
        "{line}"
    );
    assert_eq!(page.net_role(), None, "the page is in no session");
    let _ = native.kill();
    let _ = native.wait();
}

/// Where the character `id` stands in the window's simulation.
fn shown(game: &Game, id: EntityId) -> [f64; 3] {
    game.session()
        .live()
        .and_then(|sim| sim.character_state(id))
        .expect("the character is simulated")
        .position
}

/// A page at a relay of another protocol version is told why and ends: the window's code
/// path of the page ends on the relay's card, before it says hello, or on its welcome, with
/// the sentence that names both versions and what to do, in a line kept for the page and
/// told on the console; it is in no session again and goes on playing its own world. The
/// relay is a listener of this machine that says a card and a welcome as a build of another
/// version writes them: one of the version after this one's, and one of a build older than
/// the field, without it. An old relay cannot refuse a peer of a newer version, so the peer
/// ends itself (2026-12-30: until then both were seated, sent their packets for ever and
/// received none, and stood).
#[test]
fn a_page_at_a_relay_of_another_protocol_version_is_told_why_and_ends() {
    use gamecraft_net::Link;
    use gamecraft_net::relay::Message;
    use gamecraft_net::{PROTOCOL_VERSION, engine, fingerprint};

    let world = walkers_world();
    let newer = PROTOCOL_VERSION.wrapping_add(1);
    let with_version = |mut message: Value, protocol: Option<u8>| {
        if let Some(protocol) = protocol {
            message["protocol"] = json!(protocol);
        }
        message.to_string().into_bytes()
    };
    let card = || {
        json!({
            "type": "relay", "seats": 2, "input_delay_ticks": 2,
            "fingerprint": fingerprint(&world), "engine": engine(), "started": false,
        })
    };
    let welcome = || {
        json!({
            "type": "welcome", "seat": 1, "peers": 2, "input_delay_ticks": 2,
            "others": [{"seat": 0, "entities": null, "epoch": 1}],
            "late": false, "token": 7, "epoch": 1, "empty": [],
        })
    };
    for (which, theirs, protocol, at_the) in [
        (
            "newer",
            format!("and the relay {newer};"),
            Some(newer),
            "card",
        ),
        (
            "older",
            "and the relay an older one that does not say its version".to_string(),
            None,
            "card",
        ),
        (
            "newer",
            format!("and the relay {newer};"),
            Some(newer),
            "welcome",
        ),
        (
            "older",
            "and the relay an older one that does not say its version".to_string(),
            None,
            "welcome",
        ),
    ] {
        let mut listener = gamecraft_net::Listener::bind("127.0.0.1:0").expect("a listener");
        let mut page = Game::new(world.clone());
        page.join_peers(&listener.url(), 1, 2, "page")
            .expect("the window opens its link to the relay");
        assert_eq!(page.net_role(), Some("peer"));
        let (mut told, mut shown) = (Vec::<String>::new(), Vec::<String>::new());
        let mut hellos = Vec::new();
        let began = Instant::now();
        let mut last = 0.0;
        // The listener's link lives until the page ended, so its end cannot overtake what
        // it said.
        let mut kept = None;
        // Frames the page as a browser does, in real time, until it is in no session; the
        // listener answers the connection when it comes.
        while let Some(role) = page.net_role() {
            assert_eq!(role, "peer");
            let now = began.elapsed().as_secs_f64();
            page.frame(now - last);
            last = now;
            told.extend(page.take_notices());
            shown.extend(page.take_peer_lines());
            if let Some((_, mut relay)) = listener.accept() {
                let said = if at_the == "card" {
                    with_version(card(), protocol)
                } else {
                    // A card of this build's version: the page says hello.
                    let frame = with_version(card(), Some(PROTOCOL_VERSION));
                    let _ = relay.send(0, frame);
                    let hello = loop {
                        if let Some(frame) = relay.receive(0) {
                            break frame;
                        }
                        let now = began.elapsed().as_secs_f64();
                        page.frame(now - last);
                        last = now;
                        told.extend(page.take_notices());
                        shown.extend(page.take_peer_lines());
                        assert!(
                            began.elapsed() < Duration::from_secs(10),
                            "{which}: the page said no hello within 10 s:\n  {}",
                            told.join("\n  ")
                        );
                        std::thread::sleep(Duration::from_millis(1));
                    };
                    hellos.push(hello);
                    with_version(welcome(), protocol)
                };
                let _ = relay.send(0, said);
                kept = Some(relay);
            }
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "{which}, at the {at_the}: the page is in the session still ({}) after 10 \
                 s:\n  {}",
                page.net_brief()["peer"]["phase"],
                told.join("\n  ")
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        drop(kept);
        let line = shown
            .iter()
            .find(|line| line.contains("refused"))
            .unwrap_or_else(|| {
                panic!(
                    "{which}, at the {at_the}: no refusal was shown:\n  {}",
                    told.join("\n  ")
                )
            });
        assert!(
            line.starts_with("The relay refused this window: the protocol version differs"),
            "{which}, at the {at_the}: {line}"
        );
        assert!(
            line.contains(theirs.as_str())
                && line.contains(&format!("protocol {PROTOCOL_VERSION}"))
                && line.contains("run the same version on every window and the relay"),
            "{which}, at the {at_the}: {line}"
        );
        assert!(
            told.iter().any(|said| said == line),
            "{which}: the console was not told:\n  {}",
            told.join("\n  ")
        );
        // The card ended the page before its hello; the welcome after it, and that hello
        // said this build's version.
        assert_eq!(
            hellos.len(),
            if at_the == "welcome" { 1 } else { 0 },
            "{which}, at the {at_the}"
        );
        for hello in &hellos {
            let hello = match Message::decode(hello) {
                Ok(hello @ Message::Hello { .. }) => serde_json::to_value(&hello).unwrap(),
                other => panic!("not a hello: {other:?}"),
            };
            assert_eq!(hello["protocol"], PROTOCOL_VERSION, "{hello}");
        }
        assert_eq!(
            page.net_brief()["peer"],
            Value::Null,
            "{:?}",
            page.net_brief()
        );
        // The world goes on as it stands: the page plays its own world.
        let tick = run(&mut page, "sim.state", json!({}))["tick"]
            .as_u64()
            .expect("a tick");
        page.frame(0.1);
        let after = run(&mut page, "sim.state", json!({}))["tick"]
            .as_u64()
            .expect("a tick");
        assert!(
            after > tick,
            "{which}, at the {at_the}: {tick} then {after}"
        );
    }
}

/// How far `a` stands from `b`, on the ground.
fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The session's pace makes a peer that steps on regardless wait for a slow one. The page's
/// script runs north for forty ticks, then turns (`yaw_deg` 90). With the pace (net.open's
/// `pace`, 2 by default and with `join --pace 2`) the native peer steps only while the page
/// stands no more than two ticks behind it: the session plays at the page's pace, every
/// record is given for its tick, and the page's character ends where it does in a session of
/// fast frames. With `--pace 0` the native peer steps on regardless: the page falls behind
/// the present, catches up without input and gives the empty record for those ticks, and says
/// so (`net.state`'s `ungiven_ticks` and `warning`, the line the window tells); the native
/// peer stepped the page's last record again and again meanwhile, and rolled those repeats
/// back when the empty records came (`repeats`); the page's character ends elsewhere than
/// the reference, and not where it would with the engine keeping the last record for good.
#[test]
fn a_slow_page_plays_its_script_beside_a_native_peer_at_the_sessions_pace() {
    let start = [46.0, 0.0, 60.0];
    let script = Value::Array(
        (1..=120)
            .map(|tick| {
                json!({
                    "tick": tick,
                    "input": {
                        "forward": 1.0,
                        "run": true,
                        "yaw_deg": if tick <= 40 { 0.0 } else { 90.0 }
                    }
                })
            })
            .collect(),
    );
    // The oracle: the same seat in a session of frames at sixty a second, every record on
    // time. The other seat stands.
    let reference = {
        let temp = Temp::new("reference");
        let world = walkers_world_at(40.0, 46.0);
        let file = temp.write("walkers.gamecraft", &world.to_json().unwrap());
        let relay = Relay::start(file.to_str().unwrap(), &[]);
        let mut opener = page(world.clone(), &relay, 0, None, u64::MAX);
        let mut joiner = page(world, &relay, 1, Some(script.clone()), u64::MAX);
        loop {
            opener.frame(1.0 / 60.0);
            joiner.frame(1.0 / 60.0);
            if run(&mut joiner, "net.state", json!({}))["tick"].as_u64() >= Some(125) {
                break;
            }
        }
        let ended = shown(&joiner, joiner.player().expect("a character"));
        assert!(
            ended[0] < start[0] - 0.2 && ended[2] < start[2] - 0.2,
            "in the reference the character ran north and turned west: {ended:?}"
        );
        ended
    };

    // The pace as the CLI leaves it (the session's default), as it sets it to the default,
    // and off.
    for (name, pace) in [
        ("default", None),
        ("--pace 2", Some("2")),
        ("--pace 0", Some("0")),
    ] {
        let temp = Temp::new(&name.trim_start_matches("--").replace(' ', "-"));
        let world = walkers_world_at(40.0, 46.0);
        let file = temp.write("walkers.gamecraft", &world.to_json().unwrap());
        let relay = Relay::start(file.to_str().unwrap(), &[]);
        let mut args = vec!["--ticks", "120", "--settle", "240", "--walk", "90"];
        if let Some(pace) = pace {
            args.extend(["--pace", pace]);
        }
        let mut native = peer(&relay, file.to_str().unwrap(), "0", &args);
        let mut page = page(world, &relay, 1, Some(script.clone()), u64::MAX);
        let own = page.player().expect("the page plays its seat's character");
        // Frames of half a second, the wall time slept between two, until the native ended.
        let began = Instant::now();
        let mut last = 0.0;
        let mut told = Vec::new();
        // A frame a line: the page's tick, the native peer's as its packets said, and where
        // the character stands.
        let mut frames = Vec::new();
        // Where the character stands once the page stepped the reference's last tick (125):
        // the native ends at its `--ticks`, and the page goes a few ticks on until it sees
        // that, walking on the while.
        let mut at_reference = None;
        let mut reference_tick = 125_u64;
        while native.try_wait().unwrap().is_none() {
            assert!(
                began.elapsed() < Duration::from_secs(MOST_S),
                "the native peer did not end in {MOST_S} s:\n  {}",
                told.join("\n  ")
            );
            let now = began.elapsed().as_secs_f64();
            page.frame(now - last);
            last = now;
            told.extend(page.take_notices());
            let state = run(&mut page, "net.state", json!({}));
            let at = shown(&page, own);
            if at_reference.is_none()
                && state["tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= reference_tick)
            {
                at_reference = Some(at);
                reference_tick = u64::MAX;
            }
            frames.push(format!(
                "{}:{}@{:.2},{:.2}",
                state["tick"], state["links"][0]["known_tick"], at[0], at[2]
            ));
            std::thread::sleep(Duration::from_millis(500));
        }
        let (report, said, _) = report(native);
        assert_eq!(report["ended"], Value::Null, "{report}\n{said}");
        let ended = shown(&page, own);
        let state = run(&mut page, "net.state", json!({}));
        let ended = at_reference.unwrap_or(ended);
        let (tick, ungiven, warning) = (
            state["tick"].as_u64().expect("a tick"),
            state["ungiven_ticks"].as_u64().expect("counted"),
            state["warning"].as_str().unwrap_or_default().to_owned(),
        );
        // What the native peer stepped again on a repeat of the page's last record.
        let repeats = report["net"]["links"][1]["repeats"]
            .as_u64()
            .expect("counted");
        let how = format!(
            "{name}: the character ended at {ended:?}, in the reference session at \
             {reference:?} (the page at tick {tick}, the native {}); a frame a line, the \
             page's tick, the native's as its packets said and where the character stands: \
             {}\n  {}",
            report["net"]["tick"],
            frames.join(" "),
            told.join("\n  ")
        );
        if pace == Some("0") {
            assert!(ungiven > 0, "the page's input was never let go: {how}");
            assert!(
                warning.contains("empty record"),
                "net.state does not say it: {warning:?}\n  {how}"
            );
            assert!(
                told.iter().any(|line| line.contains("empty record")),
                "the window did not tell it:\n  {}",
                told.join("\n  ")
            );
            assert!(repeats > 0, "no repeat was rolled back: {how}");
            assert!(
                apart(ended, reference) >= 0.5,
                "the page ended as the reference though its input was let go: {how}"
            );
        } else {
            assert_eq!(ungiven, 0, "the page's input was let go: {how}");
            assert_eq!(repeats, 0, "a repeat was stepped and rolled back: {how}");
            assert!(warning.is_empty(), "{warning}\n  {how}");
            assert!(apart(ended, reference) < 0.5, "paced {name}: {how}");
        }
    }
}

/// A page that reaches the tick it holds at stands on it, whatever the length of its frame:
/// a long frame (a machine too busy to frame for a while) and a catch-up step are up to four
/// ticks, and the loop used to run over the hold with them, so the hash of the tick was never
/// read while the page stood (a run of the socket suites under load, 2026-12-19). The page
/// holds at the tick before first, so that it stands there exactly. Then the hold moves one
/// tick on and a quarter of a second passes in which the page frames not at all: the native
/// peer steps on meanwhile, within the pace's reach of a page that sends nothing. One frame
/// of that quarter of a second has four ticks due, and the page stands on the hold, never
/// over it; it stands there through one more such frame, and the native peer confirms the
/// tick. The time of a long frame really passes and is then given as the frame's time, and
/// the other frames are given in real time, as a browser's are ([`HOLD_S`]): the native peer
/// runs in real time beside the page, and its packets are what let a page the pace kept step
/// on. Until 2026-12-21 the frames after the long one were a fixed 120 of a sixtieth of a
/// second, each given in a fraction of a millisecond: a frame or two were meant, a
/// wall-clock bound was written. On a fast desktop they passed in 26 ms, less than the two
/// of the peer's packets the page waited for, and the page stood on the tick before the hold
/// (5 of 5 runs, on main too); the page's clock, which ran 120 ticks in that time, also made
/// the peer out to have stopped, which took from it the credit that lets a page step on with
/// one packet.
#[test]
fn a_page_that_reaches_the_tick_it_holds_at_stands_on_it_whatever_the_length_of_its_frame() {
    let temp = Temp::new("hold");
    let (world, ann, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let script_a = temp.write("a.json", &script('a', Some(ann)).to_string());
    let relay = Relay::start(file.to_str().unwrap(), &["--start-wait", "36000"]);
    let native = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &[
            "--ticks",
            "300",
            "--settle",
            "600",
            "--wait",
            "36000",
            "--script",
            script_a.to_str().unwrap(),
        ],
    );
    let hold = 60;
    // The page holds just before the tick first, so that it stands there exactly.
    let mut page = page(world, &relay, 1, Some(script('b', None)), hold - 1);
    let (state, told) = play_until(&mut page, hold - 1);
    assert_eq!(state["tick"], hold - 1, "{state}\n  {}", told.join("\n  "));
    let mut told = told;
    // The hold moves one tick on, and a quarter of a second passes in which the page frames
    // not at all: the native peer steps on meanwhile, as far as the pace lets it beside a
    // page that sends nothing. Then the frame of that time is given: four ticks are due, and
    // the most a frame runs is four.
    page.hold_at(Some(hold));
    std::thread::sleep(A_QUARTER);
    page.frame(A_QUARTER.as_secs_f64());
    let mut state = run(&mut page, "net.state", json!({}));
    println!("after the long frame: {state}\n  {}", told.join("\n  "));
    assert!(
        state["tick"].as_u64().is_some_and(|tick| tick <= hold),
        "the page ran over the tick it holds at: {state}"
    );
    // Frames as a fast browser's, in real time, until the page stood on the hold with the
    // native peer's confirmation of the tick for a quarter of a second, through one long
    // frame more, or [`HOLD_S`] passed: on every frame the page is on the hold or below it,
    // never over it. Should the long frame have found the native peer too far behind (it
    // frames in real time too, and under load its packets come late), the page stands on
    // the tick before until the peer's packets let it step on, as a player's page does.
    let began = Instant::now();
    let (mut last, mut frames) = (0.0, 0_u64);
    let (mut on_hold_since, mut long_again) = (Option::<Instant>::None, true);
    loop {
        let Some(_) = page.net_role() else {
            panic!(
                "the page is in no session after a frame (it was refused or left):\n  {}",
                told.join("\n  ")
            );
        };
        let phase = state["phase"].as_str().unwrap_or("");
        if matches!(phase, "refused" | "failed" | "left") {
            panic!(
                "the page's session ended at phase {phase} ({}) after tick {}:\n  {}",
                state["reason"],
                state["tick"],
                told.join("\n  ")
            );
        }
        let tick = state["tick"].as_u64().expect("a tick");
        let confirmed = state["confirmed_tick"].as_u64();
        assert!(
            tick <= hold,
            "after {frames} frames the page ran over the tick it holds at: {state}"
        );
        if tick == hold {
            if confirmed.is_some_and(|confirmed| confirmed >= hold) {
                if long_again {
                    // It stands there, the tick confirmed: one more frame of a quarter of a
                    // second, really passed, and it stands on the hold still.
                    std::thread::sleep(A_QUARTER);
                    page.frame(A_QUARTER.as_secs_f64());
                    frames += 1;
                    told.extend(page.take_notices());
                    if page.net_role().is_none() {
                        panic!(
                            "the page is in no session after its long frame (it was refused or \
                             left):\n  {}",
                            told.join("\n  ")
                        );
                    }
                    state = run(&mut page, "net.state", json!({}));
                    long_again = false;
                    on_hold_since = Some(Instant::now());
                    assert_eq!(
                        state["tick"], hold,
                        "the page left the tick it holds at through a long frame: {state}"
                    );
                    continue;
                }
                if on_hold_since.is_some_and(|since| since.elapsed() >= A_QUARTER) {
                    break;
                }
            }
            on_hold_since.get_or_insert_with(Instant::now);
        } else {
            on_hold_since = None;
        }
        assert!(
            began.elapsed() < Duration::from_secs(HOLD_S),
            "the page did not stand on the hold with it confirmed within {HOLD_S} s ({frames} \
             frames): {state}\n  {}\nrelay: {}",
            told.join("\n  "),
            relay.log.text()
        );
        let now = began.elapsed().as_secs_f64();
        page.frame(now - last);
        last = now;
        frames += 1;
        told.extend(page.take_notices());
        state = run(&mut page, "net.state", json!({}));
        std::thread::sleep(Duration::from_millis(1));
    }
    println!(
        "on the hold after {frames} frames: {state}\n  {}",
        told.join("\n  ")
    );
    // The page stands on the hold, the native peer told the hash of the tick and it matched
    // this page's, and no tick they both confirmed differed.
    assert_eq!(state["tick"], hold, "{state}");
    assert!(
        state["confirmed_tick"]
            .as_u64()
            .is_some_and(|confirmed| confirmed >= hold),
        "the native peer did not confirm the tick the page holds at: {state}"
    );
    assert_eq!(state["desync"], Value::Null, "{state}");
    drop(native);
}
