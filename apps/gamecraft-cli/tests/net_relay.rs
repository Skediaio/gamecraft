//! The rollback peer mode over real sockets (`docs/design/rollback.md`, *The relay* and
//! *As built*): `gamecraft-cli serve --relay` is the relay (the server process in its relay
//! role: it forwards the peers' packets and simulates nothing), and two headless peers
//! (`gamecraft-cli join RELAY --file WORLD --peers 2 --seat S --script FILE`) play the
//! rollback scene over localhost, with delay, jitter and loss in the relay, to the hash one
//! session of the same records ends on (the scene `gamecraft-wasmcheck` pins natively and as
//! wasm: its world and records are copied here, and the hash proves the copy true). The relay
//! refuses a peer of another world, of another peers count or of a taken seat with a sentence
//! that names what differs, and a late joiner replays the confirmed ticks and ends on the
//! others' hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use gamecraft_world::joint::{Joint, JointKind, Revolute};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The hash every peer and one session of the scene end on at tick 180
/// (`docs/design/rollback.md`, *As built*).
const SEESAW_HASH: &str = "138825fe3854d3c8";

/// The ticks the scene steps.
const END_TICKS: u64 = 180;

/// The scene's world: two characters, `Ann` facing east and `Bob` two metres south of her, a
/// seesaw four metres east of them (a plank of 4 m on a hinge about z to the world at its
/// centre, 25 degrees each way) and a ball of 30 kg two metres above its far end, that falls
/// on it a second into the play. The same as `gamecraft-wasmcheck`'s `rollback_scene`.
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

/// The scene's record of a character at frame `at`: `Ann` walks east (forward 1, a run every
/// thirteenth frame) and jumps at frame 30; `Bob` walks sideways (forward 0.5, his footing
/// changing every frame, for a record that changes is the only one a peer sends) from frame
/// 20 and jumps at frames 45 and 100.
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

/// The script of a peer: the scene's records, each with the tick it is given before (the
/// frame of the scene is the tick that frame steps).
fn script(who: char, entity: u64) -> String {
    let records: Vec<Value> = (1..=END_TICKS)
        .filter_map(|at| {
            record(who, at).map(|mut input| {
                input["entity"] = json!(entity);
                json!({"tick": at, "input": input})
            })
        })
        .collect();
    serde_json::to_string(&records).unwrap()
}

/// A relay that runs, and what it says.
struct Relay {
    child: Child,
    url: String,
    log: Log,
}

impl Relay {
    /// Starts `serve --relay --world FILE` with `args` on any free port, and reads its
    /// address.
    fn start(file: &str, args: &[&str]) -> Relay {
        let mut child = Command::new(BIN)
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

/// Starts a headless peer of the relay.
fn peer(relay: &Relay, file: &str, seat: &str, args: &[&str]) -> Child {
    Command::new(BIN)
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

#[test]
fn two_peers_play_the_seesaw_over_a_lossy_relay_to_the_pinned_hash() {
    let temp = Temp::new("net-relay");
    let (world, ann, bob) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let script_a = temp.write("a.json", &script('a', ann));
    let script_b = temp.write("b.json", &script('b', bob));
    let log = temp.path("log.json");
    // Every forwarded frame takes three to five ticks, a tenth is lost and a fiftieth comes
    // twice: the records of a peer come late, the others predict them and step again.
    let relay = Relay::start(
        file.to_str().unwrap(),
        &[
            "--delay", "3", "--jitter", "2", "--loss", "100", "--dup", "20",
        ],
    );
    let a = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &[
            "--ticks",
            "180",
            "--settle",
            "60",
            "--script",
            script_a.to_str().unwrap(),
            "--log",
            log.to_str().unwrap(),
        ],
    );
    let b = peer(
        &relay,
        file.to_str().unwrap(),
        "1",
        &[
            "--ticks",
            "180",
            "--settle",
            "60",
            "--script",
            script_b.to_str().unwrap(),
        ],
    );
    let (a, a_said, a_ok) = report(a);
    let (b, b_said, b_ok) = report(b);
    println!("a: {a}\nb: {b}\nrelay: {}", relay.log.text());
    for (who, report, said, ok) in [("a", &a, &a_said, a_ok), ("b", &b, &b_said, b_ok)] {
        assert!(ok, "{who} did not end well: {said}");
        assert_eq!(report["ended"], Value::Null, "{who}: {report}");
        assert_eq!(report["ticks"], 180, "{who}: {report}");
        let net = &report["net"];
        assert_eq!(net["role"], "peer", "{who}: {net}");
        assert_eq!(net["mode"], "relay", "{who}: {net}");
        assert_eq!(net["phase"], "running", "{who}: {net}");
        assert_eq!(net["peers"], 2, "{who}: {net}");
        assert_eq!(net["tick"], 180, "{who}: {net}");
        assert_eq!(net["confirmed_tick"], 180, "{who}: {net}");
        assert_eq!(net["desync"], Value::Null, "{who}: {net}");
        assert!(
            net["rollbacks"].as_u64().unwrap_or(0) >= 1,
            "{who} stepped nothing again over a link of three to five ticks: {net}"
        );
        assert!(
            net["packets_received"].as_u64().unwrap_or(0) > 100,
            "{who} received too few packets: {net}"
        );
    }
    peers::assert_end_as_one(
        &file,
        &peers::log_of(&log),
        END_TICKS,
        SEESAW_HASH,
        [&a, &b],
    );
    // The relay's card says who was present at a peer's welcome: whichever peer said hello
    // second found the first one there, and the first found nobody.
    let present = |report: &Value| {
        report["net"]["relay"]["present_at_welcome"]
            .as_array()
            .map(Vec::len)
            .unwrap_or(0)
    };
    assert!(
        (present(&a) == 0 && present(&b) == 1) || (present(&a) == 1 && present(&b) == 0),
        "a: {} b: {}",
        present(&a),
        present(&b)
    );
    let log = relay.log.text();
    assert!(
        log.contains("Peer 0 (`peer0`) is seated") && log.contains("Peer 1 (`peer1`) is seated"),
        "{log}"
    );
    assert!(log.contains("The session starts with peers 0, 1"), "{log}");
    assert!(!log.contains("refused"), "{log}");
}

/// A peer the machine holds up for half a second misses ticks: the round is another than the
/// scripts', and both peers still end on the hash of a session alone on the records they gave.
/// A log with one record changed gives another hash, so the log is what decides.
#[cfg(unix)]
#[test]
fn peers_of_which_one_is_held_up_end_on_the_hash_of_the_records_they_gave() {
    let temp = Temp::new("net-relay-held-up");
    let (world, ann, bob) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let log = temp.path("log.json");
    let relay = Relay::start(file.to_str().unwrap(), &[]);
    // Without a pace the other steps on, as far as the rollback window lets it.
    let start = |seat: &str, script: &Path, log: &Path| {
        peer(
            &relay,
            file.to_str().unwrap(),
            seat,
            &[
                "--ticks",
                "180",
                "--settle",
                "60",
                "--pace",
                "0",
                "--script",
                script.to_str().unwrap(),
                "--log",
                log.to_str().unwrap(),
            ],
        )
    };
    let a = start("0", &temp.write("a.json", &script('a', ann)), &log);
    let b = start(
        "1",
        &temp.write("b.json", &script('b', bob)),
        &temp.path("other.json"),
    );
    let started = Instant::now();
    while !relay.log.text().contains("The session starts") {
        assert!(started.elapsed() < Duration::from_secs(60), "no start");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(700));
    peers::hold_up(&b, Duration::from_millis(500));
    let (a, a_said, a_ok) = report(a);
    let (b, b_said, b_ok) = report(b);
    println!("a: {a}\nb: {b}");
    assert!(a_ok && b_ok, "{a_said}{b_said}");
    for report in [&a, &b] {
        assert_eq!(report["ticks"], END_TICKS, "{report}");
        assert_eq!(report["net"]["confirmed_tick"], END_TICKS, "{report}");
        assert_eq!(report["net"]["desync"], Value::Null, "{report}");
    }
    assert!(peers::ungiven(&b) > 0, "it missed nothing: {b}");
    let mut log = peers::log_of(&log);
    peers::assert_end_as_one(&file, &log, END_TICKS, SEESAW_HASH, [&a, &b]);
    // One record of the log changed: Ann stands still from a tick on which she walked.
    let changed = log
        .iter_mut()
        .flat_map(|changes| changes.records.iter_mut())
        .find(|record| record.entity.0 == ann && record.input.forward != 0.0)
        .unwrap();
    changed.input.forward = 0.0;
    assert_ne!(json!(peers::alone(&file, &log, END_TICKS)), a["hash"]);
}

#[test]
fn a_peer_of_another_world_or_peers_count_is_refused_naming_what_differs() {
    let temp = Temp::new("net-relay-refused");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let mut other = world.clone();
    other.name = "another-world".into();
    let other = temp.write("other.gamecraft", &other.to_json().unwrap());
    let relay = Relay::start(file.to_str().unwrap(), &[]);
    // The relay is told the world, so the stranger is refused whichever hello comes first;
    // here the opener says hello first. It waits for the second seat, and gives up after
    // 400 frames (nobody comes).
    let opener = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &["--ticks", "5", "--wait", "400", "--walk", "0"],
    );
    std::thread::sleep(Duration::from_millis(400));
    let stranger = peer(
        &relay,
        other.to_str().unwrap(),
        "1",
        &["--ticks", "30", "--walk", "0"],
    );
    let (stranger, said, ok) = report(stranger);
    assert!(
        !ok,
        "a peer of another world was not refused: {stranger}\n{said}"
    );
    assert!(
        stranger["ended"]
            .as_str()
            .unwrap_or("")
            .contains("the world differs"),
        "{}",
        stranger["ended"]
    );
    // The relay's card says whose session it is: the peer sees the difference before it
    // says hello, and ends on it.
    assert!(said.contains("the world differs"), "{said}");
    let counted = peer(
        &relay,
        file.to_str().unwrap(),
        "1",
        &["--ticks", "30", "--walk", "0", "--delay", "5"],
    );
    let (counted, said, ok) = report(counted);
    assert!(
        !ok,
        "a peer of another input delay was not refused: {counted}\n{said}"
    );
    assert!(
        counted["ended"]
            .as_str()
            .unwrap_or("")
            .contains("the session's input delay is 2 ticks and this peer's is 5"),
        "{}",
        counted["ended"]
    );
    let taken = peer(
        &relay,
        file.to_str().unwrap(),
        "0",
        &["--ticks", "30", "--walk", "0"],
    );
    let (taken, _, ok) = report(taken);
    assert!(!ok, "a peer of a taken seat was not refused: {taken}");
    assert!(
        taken["ended"]
            .as_str()
            .unwrap_or("")
            .contains("seat 0 is taken, by `peer0`"),
        "{}",
        taken["ended"]
    );
    let (opener, said, ok) = report(opener);
    assert!(
        !ok,
        "the opener was started without a second peer: {opener}"
    );
    assert!(
        opener["ended"]
            .as_str()
            .unwrap_or("")
            .contains("did not start the session within 400 frames (net.state says `waiting`)"),
        "{opener}\n{said}"
    );
    assert_eq!(opener["ticks"], 0, "{opener}");
    assert_eq!(opener["net"]["phase"], "waiting", "{opener}");
    // The relay's log: the two that read its card and left without a hello, and the one
    // that asked for a taken seat.
    let log = relay.log.text();
    let left = log
        .lines()
        .filter(|line| line.contains("was refused: it left before its hello"))
        .count();
    assert_eq!(left, 2, "{log}");
    assert!(
        log.contains("was refused: seat 0 is taken, by `peer0`"),
        "{log}"
    );
}

#[test]
fn a_relay_that_stops_prints_its_state() {
    let temp = Temp::new("net-relay-state");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let ran = run(&[
        "serve",
        "--relay",
        "--world",
        file.to_str().unwrap(),
        "--net",
        "127.0.0.1:0",
        "--ticks",
        "5",
    ]);
    assert!(ran.code == 0, "{}", ran.err);
    let state: Value =
        serde_json::from_str(ran.out.trim()).unwrap_or_else(|e| panic!("`{}`: {e}", ran.out));
    assert_eq!(state["role"], "relay", "{state}");
    assert_eq!(state["seats"], 2, "{state}");
    assert_eq!(state["started"], false, "{state}");
    assert!(ran.err.contains("ws://127.0.0.1:"), "{}", ran.err);
    // Without --world the relay does not start: it must know the world it keeps others out
    // for.
    let ran = run(&["serve", "--relay", "--net", "127.0.0.1:0", "--ticks", "5"]);
    assert!(ran.code != 0, "{}", ran.out);
    assert!(
        ran.err
            .contains("name the world the session plays with --world WORLD"),
        "{}",
        ran.err
    );
}

/// A stranger at the relay before any peer of the world came (CI run 50486896804: on a slow,
/// loaded runner the stranger's hello was the first the relay took): it is refused all the
/// same, naming the world, and never steps. Before the relay was told the world, the first
/// hello was the session's and the stranger opened it.
#[test]
fn a_stranger_whose_hello_is_the_first_is_refused_by_the_relay_told_the_world() {
    let temp = Temp::new("net-relay-stranger-first");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let mut other = world.clone();
    other.name = "another-world".into();
    let other = temp.write("other.gamecraft", &other.to_json().unwrap());
    let relay = Relay::start(file.to_str().unwrap(), &["--start-wait", "60"]);
    // No peer of the world is there: the stranger's hello is the relay's first.
    let stranger = peer(
        &relay,
        other.to_str().unwrap(),
        "1",
        &["--ticks", "300", "--settle", "600", "--walk", "90"],
    );
    let (stranger, said, ok) = report(stranger);
    assert!(
        !ok,
        "a peer of another world was not refused: {stranger}\n{said}"
    );
    assert!(
        stranger["ended"]
            .as_str()
            .unwrap_or("")
            .contains("the world differs"),
        "{}",
        stranger["ended"]
    );
    assert!(
        stranger["net"]["tick"].as_u64().unwrap_or(999) < 60,
        "the stranger played: {stranger}"
    );
    // The stranger ended on the relay's card, before it said hello; the relay sees the
    // connection go without a hello and says so, and nothing started.
    let mut log = relay.log.text();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !log.contains("was refused: it left before its hello") {
        assert!(
            std::time::Instant::now() < deadline,
            "the relay did not say the stranger left within 5 s: {log}"
        );
        std::thread::sleep(Duration::from_millis(20));
        log = relay.log.text();
    }
    assert!(
        !log.contains("was seated") && !log.contains("The session starts"),
        "{log}"
    );
}

/// `--net ADDR` is the address the relay listens on. A game's start menu names it (Kindle Isle's
/// says `ws://127.0.0.1:7100/`), so a relay given an address is found there, and one given an
/// address somebody listens on says so instead of relaying elsewhere. (`--relay` was parsed
/// as a flag with a value until 2026-12-19, and it swallowed `--net`: every relay listened on
/// a port of the system's choice.)
#[test]
fn a_relay_listens_on_the_address_it_is_given() {
    let temp = Temp::new("net-relay-address");
    let (world, _, _) = seesaw_world();
    let file = temp.write("seesaw.gamecraft", &world.to_json().unwrap());
    let world = file.to_str().unwrap();
    let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = probe.local_addr().unwrap().port();
    let taken = run(&[
        "serve",
        "--relay",
        "--world",
        world,
        "--net",
        &format!("127.0.0.1:{port}"),
        "--ticks",
        "5",
    ]);
    assert!(
        taken.code != 0,
        "a relay listened on a port somebody holds: {}{}",
        taken.out,
        taken.err
    );
    assert!(
        taken
            .err
            .contains(&format!("cannot relay on 127.0.0.1:{port}")),
        "{}",
        taken.err
    );
    drop(probe);
    let ran = run(&[
        "serve",
        "--relay",
        "--world",
        world,
        "--net",
        &format!("127.0.0.1:{port}"),
        "--ticks",
        "5",
    ]);
    assert!(ran.code == 0, "{}{}", ran.out, ran.err);
    assert!(
        ran.err.contains(&format!("on ws://127.0.0.1:{port}/")),
        "{}",
        ran.err
    );
}

#[test]
fn a_late_joiner_replays_the_confirmed_ticks_and_ends_on_the_others_hash() {
    let temp = Temp::new("net-relay-late");
    // Three characters on flat ground, for three seats.
    let mut world = World::new("three-walkers", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for (name, x, z) in [
        ("ana", 60.0, 60.0),
        ("ben", 66.0, 60.0),
        ("cyd", 63.0, 66.0),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, z],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let file = temp.write("walkers.gamecraft", &world.to_json().unwrap());
    // The session starts a second and a half after the first hello with whoever is there.
    let relay = Relay::start(
        file.to_str().unwrap(),
        &[
            "--seats",
            "3",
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
    let join = |seat: &str, yaw: &str| {
        Command::new(BIN)
            .args([
                "join",
                &relay.url,
                "--file",
                file.to_str().unwrap(),
                "--peers",
                "3",
                "--seat",
                seat,
                "--name",
                &format!("peer{seat}"),
                "--ticks",
                "300",
                "--settle",
                "60",
                "--walk",
                yaw,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let ana = join("0", "90");
    let ben = join("1", "0");
    std::thread::sleep(Duration::from_millis(2500));
    let cyd = join("2", "180");
    let (ana, ana_said, ana_ok) = report(ana);
    let (ben, ben_said, ben_ok) = report(ben);
    let (cyd, cyd_said, cyd_ok) = report(cyd);
    println!(
        "ana: {ana}\nben: {ben}\ncyd: {cyd}\nrelay: {}",
        relay.log.text()
    );
    for (who, report, said, ok) in [
        ("ana", &ana, &ana_said, ana_ok),
        ("ben", &ben, &ben_said, ben_ok),
        ("cyd", &cyd, &cyd_said, cyd_ok),
    ] {
        assert!(ok, "{who} did not end well: {said}");
        assert_eq!(report["ended"], Value::Null, "{who}: {report}");
        assert_eq!(report["net"]["tick"], 300, "{who}: {report}");
        assert_eq!(report["net"]["phase"], "running", "{who}: {report}");
        assert_eq!(report["net"]["desync"], Value::Null, "{who}: {report}");
    }
    assert_eq!(
        ana["hash"], ben["hash"],
        "ana: {}, ben: {}",
        ana["hash"], ben["hash"]
    );
    assert_eq!(
        cyd["hash"], ana["hash"],
        "the late joiner ended on another hash: {} vs {}",
        cyd["hash"], ana["hash"]
    );
    assert_ne!(ana["hash"], Value::Null);
    // The joiner replayed the confirmed ticks to its head, and stepped the ticks it was
    // behind after them without input; the others were told.
    let caught_up = cyd["net"]["catch_up_ticks"].as_u64().unwrap_or(0);
    assert!(caught_up > 0, "cyd: {cyd}");
    assert!(
        cyd["ticks"].as_u64().unwrap() < 300 && cyd["ticks"].as_u64().unwrap() > 0,
        "{cyd}"
    );
    assert!(
        caught_up >= cyd["net"]["start_tick"].as_u64().unwrap(),
        "{cyd}"
    );
    for other in [&ana, &ben] {
        let links = other["net"]["links"].as_array().unwrap();
        assert!(
            links
                .iter()
                .any(|link| link["seat"] == 2 && link["joined"] == true),
            "{}",
            other["net"]
        );
    }
    let log = relay.log.text();
    assert!(log.contains("The session starts with peers 0, 1"), "{log}");
    assert!(
        log.contains("Peer 2 joined late and stands at tick"),
        "{log}"
    );
    assert!(
        log.contains("Peer 0 is asked for the records peer 2 replays"),
        "{log}"
    );
}
