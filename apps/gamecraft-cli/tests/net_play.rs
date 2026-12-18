//! The network over sockets (`docs/design/networking.md`, step 5): `gamecraft-cli serve --net`
//! plays a world and serves it over WebSocket on this machine; two `gamecraft-cli join`
//! clients open the same world file, take a seat each, walk away from each other for seven
//! seconds and see each other walk. A client of another world is refused with a sentence; a
//! plain HTTP request is answered 400; an agent steers the served world on the server's
//! standard input while it is played, and `net.state` reports the seats. What the agent shows
//! and the role it gives reach the clients: a line shown by the host is on both clients, and
//! the seat made a game master reports it without a refusal first (`docs/design/networking.md`,
//! *As built: messages and a seat's role*).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Command, Stdio};

/// Flat land and two players six metres apart.
fn world(name: &str) -> String {
    let mut world = World::new(name, 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    for (name, x) in [("ana", 60.0), ("ben", 66.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 60.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.to_json().unwrap()
}

fn position(report: &Value, name: &str) -> [f64; 3] {
    let entity = report["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {report}"));
    serde_json::from_value(entity["position"].clone()).unwrap()
}

fn position_of(report: &Value, id: u64) -> [f64; 3] {
    let entity = report["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no entity {id} in {report}"));
    serde_json::from_value(entity["position"].clone()).unwrap()
}

#[test]
fn two_clients_join_a_served_world_walk_and_see_each_other() {
    let temp = Temp::new("net-play");
    let file = temp.write("arena.gamecraft", &world("arena"));
    let other = temp.write("other.gamecraft", &world("other"));
    let file = file.to_str().unwrap();
    let mut server = Command::new(BIN)
        .args([
            "serve",
            "--file",
            file,
            "--net",
            "127.0.0.1:0",
            "--ticks",
            "1800",
        ])
        .current_dir(&temp.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut errors = BufReader::new(server.stderr.take().unwrap());
    let mut line = String::new();
    errors.read_line(&mut line).unwrap();
    let url = line
        .split_whitespace()
        .find(|word| word.starts_with("ws://"))
        .unwrap_or_else(|| panic!("no address in `{line}`"))
        .to_string();
    // What else the server says is read to the end on a thread: the pipe keeps a reader, so
    // it neither fills nor breaks the server's next line to it.
    let log = Log::drain(errors);

    // A plain HTTP request is refused at the handshake, with a sentence.
    let authority = url.trim_start_matches("ws://").trim_end_matches('/');
    let mut plain = TcpStream::connect(authority).unwrap();
    plain
        .write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    let mut answer = String::new();
    plain.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");
    assert!(answer.contains("WebSocket"), "{answer}");

    let join = |name: &str, world: &str, walk: &str| {
        Command::new(BIN)
            .args([
                "join", &url, "--file", world, "--name", name, "--ticks", "420", "--walk", walk,
            ])
            .current_dir(&temp.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    // Ana walks north (-Z), Ben south; a third client opened another world.
    let ana = join("ana", file, "0");
    let ben = join("ben", file, "180");
    let stranger = join("eve", other.to_str().unwrap(), "0");

    // While they play, an agent adds a crate on the server's standard input.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let mut stdin = server.stdin.take().unwrap();
    writeln!(
        stdin,
        r#"{{"id": 1, "method": "engine.execute", "params": {{"command": "entity.add", "params": {{"name": "crate", "position": [63, 0, 50]}}}}}}"#
    )
    .unwrap();
    writeln!(
        stdin,
        r#"{{"id": 2, "method": "engine.execute", "params": {{"command": "net.state", "params": {{}}}}}}"#
    )
    .unwrap();
    // The host makes the first seat a game master, and refuses a seat that does not exist.
    writeln!(
        stdin,
        r#"{{"id": 3, "method": "engine.execute", "params": {{"command": "net.role", "params": {{"seat": 1, "role": "game_master"}}}}}}"#
    )
    .unwrap();
    writeln!(
        stdin,
        r#"{{"id": 4, "method": "engine.execute", "params": {{"command": "net.kick", "params": {{"seat": 99}}}}}}"#
    )
    .unwrap();
    // The host shows a line, for everyone, that stays a while.
    writeln!(
        stdin,
        r#"{{"id": 5, "method": "engine.execute", "params": {{"command": "message.show", "params": {{"text": "Mind the crate.", "seconds": 60}}}}}}"#
    )
    .unwrap();

    let report = |child: std::process::Child| -> Value {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}\nthe server said: {log}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let (ana, ben, stranger) = (report(ana), report(ben), report(stranger));
    println!("ana: {ana}\nben: {ben}\neve: {}", stranger["net"]);

    for (who, r) in [("ana", &ana), ("ben", &ben)] {
        assert_eq!(r["net"]["state"], "seated", "{who}: {r}");
        assert_eq!(r["closed"], false, "{who}");
        // The host's line reached it once, and still shows with its time left.
        assert_eq!(r["net"]["notices_received"], 1, "{who}: {}", r["net"]);
        let messages = r["net"]["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 1, "{who}: {messages:?}");
        assert_eq!(messages[0]["text"], "Mind the crate.");
        assert_eq!(messages[0]["to"], Value::Null);
        let left = messages[0]["left_s"].as_f64().unwrap();
        assert!((0.0..=60.0).contains(&left), "{who}: {left}");
    }
    // The seat the host made a game master reports the role it was given, once; the other
    // is still a player and was told nothing.
    let role = |r: &Value| r["net"]["seat_role"].as_str().unwrap().to_string();
    let mut roles = vec![role(&ana), role(&ben)];
    roles.sort();
    assert_eq!(
        roles,
        ["game_master", "player"],
        "ana: {}, ben: {}",
        ana["net"],
        ben["net"]
    );
    let (master, player) = if role(&ana) == "game_master" {
        (&ana, &ben)
    } else {
        (&ben, &ana)
    };
    assert_eq!(master["net"]["role_changes"], 1, "{}", master["net"]);
    assert_eq!(player["net"]["role_changes"], 0, "{}", player["net"]);
    // Each sees the other where the other walked, and itself where it walked. A seat is
    // given the first free character, whichever client came first: each report names the
    // one it plays.
    let start_z = 60.0;
    let own = |r: &Value| r["net"]["entities"][0].as_u64().unwrap();
    let (ana_own, ben_own) = (own(&ana), own(&ben));
    assert_ne!(ana_own, ben_own);
    assert!(position_of(&ana, ana_own)[2] < start_z - 2.0, "{ana}");
    assert!(position_of(&ana, ben_own)[2] > start_z + 2.0, "{ana}");
    assert!(position_of(&ben, ben_own)[2] > start_z + 2.0, "{ben}");
    assert!(position_of(&ben, ana_own)[2] < start_z - 2.0, "{ben}");
    // The agent's crate reached both, through the document stream.
    assert_eq!(position(&ana, "crate"), [63.0, 0.0, 50.0]);
    assert_eq!(position(&ben, "crate"), [63.0, 0.0, 50.0]);
    // The other world was refused with a sentence that says so.
    assert_eq!(stranger["net"]["state"], "refused", "{stranger}");

    // The server's answers: the crate added, and the seats.
    let mut replies = BufReader::new(server.stdout.take().unwrap());
    let mut first = String::new();
    replies.read_line(&mut first).unwrap();
    let mut second = String::new();
    replies.read_line(&mut second).unwrap();
    let added: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(added["ok"], true, "{added}");
    let state: Value = serde_json::from_str(&second).unwrap();
    assert_eq!(state["ok"], true, "{state}");
    let mut third = String::new();
    replies.read_line(&mut third).unwrap();
    let role: Value = serde_json::from_str(&third).unwrap();
    assert_eq!(role["result"]["role"], "game_master", "{role}");
    let mut fourth = String::new();
    replies.read_line(&mut fourth).unwrap();
    let kick: Value = serde_json::from_str(&fourth).unwrap();
    assert!(
        kick["error"].as_str().unwrap().contains("no seat 99"),
        "{kick}"
    );
    let mut fifth = String::new();
    replies.read_line(&mut fifth).unwrap();
    let shown: Value = serde_json::from_str(&fifth).unwrap();
    assert_eq!(shown["ok"], true, "{shown}\nthe server said: {log}");
    let _ = server.kill();
    let _ = server.wait();
}

/// A server nobody reads the standard error of keeps serving: what it says there (its address,
/// its note on epochs) is a diagnostic, not a lifeline. Its standard error is a pipe whose
/// reading end is gone before it starts, so every write to it fails; the address is asked with
/// `net.state` instead. Until 2026-12-18 `eprintln!` panicked on the broken pipe, and a test
/// that had read the address line and dropped the pipe was then refused its seat's connection
/// on a slow runner.
#[test]
fn a_server_nobody_reads_the_standard_error_of_keeps_serving() {
    let temp = Temp::new("net-unread-stderr");
    let file = temp.write("arena.gamecraft", &world("arena"));
    let file = file.to_str().unwrap();
    let (unread, errors) = std::io::pipe().unwrap();
    drop(unread);
    let mut server = Server::spawn(
        "serve",
        &["--file", file, "--net", "127.0.0.1:0", "--ticks", "1800"],
        &temp.0,
        Stdio::from(errors),
    );
    let state = server.ok("net.state", json!({}));
    let url = state["url"]
        .as_str()
        .unwrap_or_else(|| panic!("no address in {state}"));
    let player = Command::new(BIN)
        .args(["join", url, "--file", file, "--ticks", "60"])
        .current_dir(&temp.0)
        .output()
        .unwrap();
    assert!(
        player.status.success(),
        "{}",
        String::from_utf8_lossy(&player.stderr)
    );
    let report: Value = serde_json::from_slice(&player.stdout).unwrap();
    assert_eq!(report["net"]["state"], "seated", "{report}");
    assert!(server.running(), "the server stopped");
    server.kill();
}
