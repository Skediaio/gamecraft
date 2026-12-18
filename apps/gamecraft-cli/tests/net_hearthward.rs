//! The networked example over sockets (`docs/design/networking.md`, step 10):
//! `gamecraft-cli serve --net` plays `examples/hearthward`, an agent on the server's standard
//! input is the warden (a game master: it sets the ember down), and two `gamecraft-cli join`
//! clients follow the keepers' plans of `examples/hearthward/plans/`. The first takes the
//! ember and puts it down at the handing stone, the second takes it on and carries it into the
//! hearth; the round is won on the server and both clients' worlds say so. Every message the
//! server shows (a trigger's, the warden's own, a script's) reaches the clients over the
//! socket, each once (`docs/design/networking.md`, *As built: messages and a seat's role*).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

fn example() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.join("../../examples/hearthward")
}

fn path(relative: &str) -> String {
    example().join(relative).display().to_string()
}

fn send(stdin: &mut impl Write, id: u64, command: &str, params: &Value) {
    let line = json!({"id": id, "method": "engine.execute",
        "params": {"command": command, "params": params}});
    writeln!(stdin, "{line}").unwrap();
    stdin.flush().unwrap();
}

fn report(child: Child, server: &Log) -> Value {
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}\n{}\nthe server said: {server}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn hearthward_is_played_to_its_end_over_sockets_by_two_keepers_and_a_warden() {
    let world = path("world.gamecraft");
    let mut server = Command::new(BIN)
        .args([
            "serve",
            "--file",
            &world,
            "--net",
            "127.0.0.1:0",
            "--ticks",
            "5400",
        ])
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
    // Without --epoch-dir the server says that a long run drops its epochs.
    let mut warning = String::new();
    errors.read_line(&mut warning).unwrap();
    assert!(warning.contains("--epoch-dir"), "{warning}");
    // What else the server says is read to the end on a thread: the pipe keeps a reader, so
    // it neither fills nor breaks the server's next line to it.
    let log = Log::drain(errors);

    let join = |name: &str, plan: &str| {
        Command::new(BIN)
            .args([
                "join",
                &url,
                "--file",
                &world,
                "--name",
                name,
                "--ticks",
                "4800",
                "--plan",
                &path(&format!("plans/{plan}.json")),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = join("ana", "first-keeper");
    // The first to say hello is given the first character; the plans work either way.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let second = join("bo", "second-keeper");

    // The warden, on the server's standard input: the commands of its plan.
    std::thread::sleep(std::time::Duration::from_secs(1));
    let mut stdin = server.stdin.take().unwrap();
    let warden: Value =
        serde_json::from_str(&std::fs::read_to_string(path("plans/warden.json")).unwrap()).unwrap();
    let mut id = 0;
    for step in warden.as_array().unwrap() {
        if let Some(command) = step["request"].as_str() {
            id += 1;
            send(&mut stdin, id, command, &step["params"]);
        }
    }

    let (first, second) = (report(first, &log), report(second, &log));
    println!("first: {}\nsecond: {}", first["plan"], second["plan"]);
    for (who, r) in [("first", &first), ("second", &second)] {
        assert_eq!(r["net"]["state"], "seated", "{who}: {r}");
        assert_eq!(r["plan"]["done"], true, "{who}: {}", r["plan"]);
        // The round's end reached the client with the document.
        assert_eq!(r["vars"]["phase"], 3.0, "{who}: {}", r["vars"]);
        assert_eq!(r["vars"]["passes"], 1.0, "{who}: {}", r["vars"]);
        let hearth = r["objectives"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == "hearth")
            .unwrap();
        assert_eq!(hearth["status"], "done", "{who}: {hearth}");
    }
    let taken: Vec<&Value> = second["plan"]["log"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["did"] == "take")
        .collect();
    assert_eq!(taken.len(), 1, "{}", second["plan"]);
    for r in [&first, &second] {
        assert_eq!(r["net"]["role_changes"], 0, "{}", r["net"]);
    }
    // The second keeper plays to the end: it was given every message the server showed; the
    // first, whose plan ends earlier, at least the first three (the welcome, the placing and
    // the warden's line).
    let received = |r: &Value| r["net"]["notices_received"].as_u64().unwrap();
    assert!(received(&first) >= 3, "{}", first["net"]);
    assert!(received(&first) <= received(&second), "{}", second["net"]);

    // The server's own word: the objective is done, and its seats.
    id += 1;
    send(&mut stdin, id, "sim.state", &json!({}));
    id += 1;
    send(&mut stdin, id, "net.state", &json!({}));
    let mut replies = BufReader::new(server.stdout.take().unwrap());
    let mut answers: Vec<Value> = Vec::new();
    while answers.len() < id as usize {
        let mut reply = String::new();
        if replies.read_line(&mut reply).unwrap() == 0 {
            break;
        }
        answers.push(serde_json::from_str(&reply).unwrap());
    }
    assert_eq!(
        answers.len(),
        id as usize,
        "{answers:?}\nthe server said: {log}"
    );
    for answer in &answers[..answers.len() - 2] {
        assert_eq!(answer["ok"], true, "{answer}");
    }
    let state = &answers[answers.len() - 2]["result"];
    let objective = state["objectives"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "hearth")
        .unwrap();
    assert_eq!(objective["status"], "done", "{state}");
    let net = &answers[answers.len() - 1]["result"];
    assert_eq!(net["epochs"], json!({"dir": null, "dropped": 0}), "{net}");
    assert_eq!(net["notices_dropped"], 0, "{net}");
    let shown = net["notices"].as_u64().unwrap();
    assert!(shown >= 5, "{net}");
    assert_eq!(shown, received(&second), "second: {}", second["net"]);
    let _ = server.kill();
    let _ = server.wait();
}
