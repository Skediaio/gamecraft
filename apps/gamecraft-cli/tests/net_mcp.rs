//! `gamecraft-cli mcp --net ws://HOST:PORT/ --file WORLD`: the MCP server as a seat of the
//! session a server serves (`docs/design/networking.md`, step 5). Every tool call that is a
//! world's command goes to the server over its socket and its answer is the server's own: a
//! player's `entity.add` comes back as the server's refusal, in the server's words, and once
//! the host makes the seat a game master the crate is in the server's world. The host's own
//! commands (`net.state`, `net.profile`, `net.leave`) run in the seat's process, and after
//! `net.leave` its tools run on its own world again, which the server's changes never
//! touched. A seat that opens another world is refused, says why and exits 1.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{Log, Server, Temp, run};
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Flat land and two players six metres apart: what `net_play` serves.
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

/// A served world: the server's process, its standard input and output, the address it
/// is served at, and what it says on standard error.
struct Served {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    url: String,
    log: Log,
}

/// Starts `serve --net` on `file` and waits for the line that says where. What the server says
/// on standard error after it is read to the end on a thread of its own: the pipe keeps a
/// reader, so it neither fills nor breaks the server's next line (a reader that went away
/// killed the server until 2026-12-18).
fn served(file: &str, temp: &Temp) -> Served {
    let mut child = Command::new(common::BIN)
        .args([
            "serve",
            "--file",
            file,
            "--net",
            "127.0.0.1:0",
            "--ticks",
            "9000",
        ])
        .current_dir(&temp.0)
        .stdin(Stdio::piped())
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
    Served {
        stdin: child.stdin.take().unwrap(),
        stdout: BufReader::new(child.stdout.take().unwrap()),
        child,
        url,
        log,
    }
}

/// Asks the server `command` with `params` on its standard input, as an agent does.
fn ask(server: &mut Served, id: u64, command: &str, params: Value) {
    writeln!(
        server.stdin,
        "{}",
        json!({"id": id, "method": "engine.execute", "params": {"command": command, "params": params}})
    )
    .unwrap();
}

/// Reads the server's next reply.
fn reply(server: &mut Served) -> Value {
    let mut line = String::new();
    server.stdout.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("`{line}` is not JSON: {e}"))
}

fn line(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn tool(id: u64, name: &str, arguments: Value) -> String {
    line(
        id,
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    )
}

fn text(reply: &Value) -> String {
    reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// `command_run` of one command: `(isError, text)`.
fn call(s: &mut Server, id: u64, command: &str, params: Value) -> (bool, String) {
    let reply = s.raw(&tool(
        id,
        "command_run",
        json!({"id": command, "params": params}),
    ));
    assert_eq!(reply["id"], id, "{reply}");
    (reply["result"]["isError"] == true, text(&reply))
}

/// `command_run` that must succeed: its result.
fn ran(s: &mut Server, id: u64, command: &str, params: Value) -> Value {
    let (is_error, text) = call(s, id, command, params);
    assert!(!is_error, "{command}: {text}");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{command}: `{text}` is not JSON: {e}"))
}

/// `net.state` of the seat once `ready` accepts it; `log` is what the server said meanwhile.
fn once_seated(s: &mut Server, log: &Log, ready: impl Fn(&Value) -> bool) -> Value {
    let started = Instant::now();
    loop {
        let state = ran(s, 100, "net.state", json!({}));
        if ready(&state) {
            return state;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the seat is still `{}` after 20 s: {state}\nthe server said: {log}",
            state["state"]
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_mcp_server_is_a_seat_whose_tools_answer_from_the_server() {
    let temp = Temp::new("net-mcp");
    let file = temp.write("arena.gamecraft", &world("arena"));
    let file = file.to_str().unwrap();
    let mut server = served(file, &temp);
    let mut agent = Server::start(
        "mcp",
        &["--net", &server.url, "--file", file, "--name", "agent"],
        &temp.0,
    );
    let init = agent.raw(&line(1, "initialize", json!({})));
    assert!(init["result"]["instructions"].as_str().is_some(), "{init}");

    // The server gives the seat a character.
    let state = once_seated(&mut agent, &server.log, |state| state["state"] == "seated");
    assert_eq!(state["role"], "client", "{state}");
    assert_eq!(state["seat"], 1, "{state}");
    assert!(
        state["entities"].as_array().is_some_and(|e| !e.is_empty()),
        "{state}"
    );

    // A player's seat is refused a change of the world, in the server's own words.
    let (refused, message) = call(
        &mut agent,
        2,
        "entity.add",
        json!({"name": "AgentCrate", "at": [62, 62]}),
    );
    assert!(refused, "{message}");
    assert!(
        message.starts_with("entity.add: refused for seat 1:") && message.contains("game master"),
        "{message}"
    );

    // The host makes the seat a game master, on the server's standard input.
    ask(
        &mut server,
        1,
        "net.role",
        json!({"seat": 1, "role": "game_master"}),
    );
    let state = once_seated(&mut agent, &server.log, |state| {
        state["seat_role"] == "game_master"
    });
    assert_eq!(state["role_changes"], 1, "{state}");

    // Its tools answer from the server: the crate is added there, and read there.
    let added = ran(
        &mut agent,
        3,
        "entity.add",
        json!({"name": "AgentCrate", "at": [62, 62]}),
    );
    assert!(added["id"].is_u64(), "{added}");
    let got = ran(&mut agent, 4, "entity.get", json!({"id": "AgentCrate"}));
    assert!(got.to_string().contains("AgentCrate"), "{got}");
    let profile = ran(&mut agent, 5, "net.profile", json!({}));
    assert_eq!(profile["role"], "client", "{profile}");
    assert_eq!(profile["seat"], 1, "{profile}");
    assert_eq!(profile["state"], "seated", "{profile}");
    let counted = |way: &str| {
        profile["counted"]["packets"][way]
            .as_u64()
            .filter(|n| *n > 0)
            .unwrap_or_else(|| panic!("no packets {way}: {profile}"))
    };
    counted("sent");
    counted("received");
    assert!(
        profile["counted"]["bytes"]["received"]
            .as_u64()
            .is_some_and(|n| n > 0),
        "{profile}"
    );

    // The server's answers: the role was given, and the crate is in its world.
    ask(&mut server, 2, "entity.get", json!({"id": "AgentCrate"}));
    let role = reply(&mut server);
    assert_eq!(role["result"]["role"], "game_master", "{role}");
    let crate_there = reply(&mut server);
    assert_eq!(crate_there["ok"], true, "{crate_there}");
    assert!(
        crate_there["result"].to_string().contains("AgentCrate"),
        "{crate_there}"
    );

    // `net.leave`: the seat's process is in no session, and its tools run on its own world,
    // which the server's changes never touched.
    let left = ran(&mut agent, 6, "net.leave", json!({}));
    assert_eq!(left["left"], "client", "{left}");
    let (is_error, message) = call(&mut agent, 7, "net.state", json!({}));
    assert!(
        is_error && message.contains("no network session"),
        "{message}"
    );
    let own = ran(&mut agent, 8, "world.inspect", json!({"limit": 100}));
    assert!(
        !own.to_string().contains("AgentCrate"),
        "the seat's own world: {own}"
    );
    assert!(agent.finish(), "standard input ending leaves the session");

    // The server saw the seat go, and keeps the crate.
    std::thread::sleep(Duration::from_millis(300));
    ask(&mut server, 3, "net.state", json!({}));
    let state = reply(&mut server);
    let seats = state["result"]["seats"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        seats.iter().all(|seat| seat["state"] != "connected"),
        "{state}"
    );
    let Served {
        stdin,
        child: mut server_child,
        ..
    } = server;
    drop(stdin);
    let _ = server_child.kill();
    let _ = server_child.wait();
}

#[test]
fn a_seat_that_opens_another_world_is_refused_and_says_so() {
    let temp = Temp::new("net-mcp-other");
    let file = temp.write("arena.gamecraft", &world("arena"));
    let other = temp.write("other.gamecraft", &world("other"));
    let server = served(file.to_str().unwrap(), &temp);
    let stranger = run(&[
        "mcp",
        "--net",
        &server.url,
        "--file",
        other.to_str().unwrap(),
    ]);
    assert_eq!(
        stranger.code, 1,
        "{}\nthe server said: {}",
        stranger.err, server.log
    );
    assert!(
        stranger.err.contains("refused this seat") && stranger.err.contains("fingerprint"),
        "{}\nthe server said: {}",
        stranger.err,
        server.log
    );
    let Served {
        stdin,
        child: mut server_child,
        ..
    } = server;
    drop(stdin);
    let _ = server_child.kill();
    let _ = server_child.wait();
}

#[test]
fn a_server_is_joined_from_mcp_and_served_from_serve() {
    let url = "ws://127.0.0.1:1/";
    let served = run(&["serve", "--net", url, "--file", "x.gamecraft"]);
    assert_eq!(served.code, 2, "{}", served.err);
    assert!(served.err.contains("joined from mcp"), "{}", served.err);
    let no_world = run(&["mcp", "--net", url]);
    assert_eq!(no_world.code, 2, "{}", no_world.err);
    assert!(no_world.err.contains("--file WORLD"), "{}", no_world.err);
    let address = run(&["mcp", "--net", "8000"]);
    assert_eq!(address.code, 2, "{}", address.err);
    assert!(address.err.contains("from `serve`"), "{}", address.err);
    let role = run(&["mcp", "--net", url, "--file", "x", "--role", "boss"]);
    assert_eq!(role.code, 2, "{}", role.err);
    assert!(
        role.err.contains("player, spectator or game_master"),
        "{}",
        role.err
    );
    let bridged = run(&[
        "mcp",
        "--net",
        url,
        "--file",
        "x",
        "--bridge",
        "window.sock",
    ]);
    assert_eq!(bridged.code, 2, "{}", bridged.err);
    assert!(bridged.err.contains("--bridge"), "{}", bridged.err);
    let epochs = run(&["mcp", "--net", url, "--file", "x", "--epoch-dir", "epochs"]);
    assert_eq!(epochs.code, 2, "{}", epochs.err);
    assert!(epochs.err.contains("--epoch-dir"), "{}", epochs.err);
    let named = run(&["mcp", "--name", "agent"]);
    assert_eq!(named.code, 2, "{}", named.err);
    assert!(named.err.contains("--net ws://"), "{}", named.err);
    let serve_role = run(&["serve", "--role", "game_master"]);
    assert_eq!(serve_role.code, 2, "{}", serve_role.err);
    let help = run(&["mcp", "--help"]);
    assert_eq!(help.code, 0);
    for word in ["--net URL", "--name NAME", "--role ROLE", "mcp --net ws://"] {
        assert!(help.out.contains(word), "`{word}` missing from mcp --help");
    }
}

/// A seat's loop counts ticks of time, not turns (2026-12-27). With standard input closed the
/// loop used to spin: `recv_timeout` returned Disconnected at once, and six hundred turns
/// passed in under a second, so a join whose server had not answered yet ended as "stopped
/// waiting" long before its ten seconds. And a line an agent sent took its tick early, so an
/// agent that talks a lot while its seat still connects cut its own join short. The server
/// here listens and says nothing: the hello's limit is the only end.
#[test]
fn a_seat_whose_input_closed_or_that_hears_many_lines_waits_its_whole_ten_seconds() {
    let temp = Temp::new("net-mcp-patience");
    let file = temp.write("arena.gamecraft", &world("arena"));
    let silent = gamecraft_net::Listener::bind("127.0.0.1:0").expect("a listener");
    let url = silent.url();
    // Input closed from the start: the seat hears SEATED_WITHIN_S (five seconds) whether the
    // server takes it, then leaves well (an agent that closed its input is gone). Before the
    // repair the loop spun, and those five seconds were a fraction of one.
    let started = Instant::now();
    let ran = run(&["mcp", "--net", &url, "--file", file.to_str().unwrap()]);
    let seconds = started.elapsed().as_secs_f64();
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(
        (4.5..7.0).contains(&seconds),
        "a seat whose input closed hears five seconds of time, and left after {seconds:.1} s: {}",
        ran.err
    );
    // Many lines while the seat still connects: none takes a tick, and the seat outlives
    // them all, to the same limit. Every answer is read as it comes, so no pipe fills.
    let mut seat = Server::spawn(
        "mcp",
        &["--net", &url, "--file", file.to_str().unwrap()],
        &temp.0,
        Stdio::piped(),
    );
    let started = Instant::now();
    for id in 0..700u64 {
        let reply = seat.raw(&line(
            id,
            "engine.commands",
            json!({"filter": "net.", "brief": true}),
        ));
        assert_eq!(reply["id"], id, "{reply}");
    }
    let talked = started.elapsed().as_secs_f64();
    assert!(talked < 9.5, "the lines went in {talked:.1} s: {talked}");
    // A while later the seat is still waiting, not cut off by the lines it answered, and
    // it ends by its limit alone (input stays open).
    std::thread::sleep(Duration::from_millis(1000));
    assert!(
        seat.running(),
        "seven hundred lines took no tick: the seat still connects"
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while seat.running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    let seconds = started.elapsed().as_secs_f64();
    assert!(!seat.running(), "the seat never ended: {seconds:.1} s");
    assert!(
        seconds >= 9.5,
        "the seat ended after {seconds:.1} s: its limit is ten seconds of time"
    );
    seat.kill();
}
