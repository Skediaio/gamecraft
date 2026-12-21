//! A late joiner of a Kindle Isle round reaches the opener's hash through the built command
//! line (`gamecraft-cli join` at a relay, `docs/design/rollback.md`): the opener is a headless
//! peer seat 0, the session starts with it alone, and a second peer joins the running round
//! late (`tests/net_relay.rs` does the same on the walkers world). The records of the
//! confirmed ticks replay to the opener's hash while the judge's scripts run every sixth tick
//! (2026-12-21: red on main `14e433e`, where the replay stepped from outside any command and
//! the gate of the session refused every `var.set` the judge emitted).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::*;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// The example's directory, which is its project.
fn game() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join("kindle-isle")
}

fn text(path: &std::path::Path) -> String {
    path.display().to_string()
}

/// A relay that runs, and what it says.
struct Relay {
    child: Child,
    url: String,
    log: Log,
}

impl Relay {
    /// Starts `serve --relay --world WORLD` with `args` on any free port, and reads its
    /// address.
    fn start(world: &str, args: &[&str]) -> Relay {
        let mut child = Command::new(BIN)
            .args(["serve", "--relay", "--world", world, "--net", "127.0.0.1:0"])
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

/// The ticks both peers run to.
const END_TICKS: &str = "300";

/// Starts a headless peer of the relay at `seat`, playing nobody's keys: the round is the
/// judge's own.
fn peer(relay: &Relay, file: &str, seat: &str) -> Child {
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
            if seat == "0" { "Liese" } else { "Senne" },
            "--ticks",
            END_TICKS,
            "--settle",
            "60",
        ])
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

/// The opener plays alone from the relay's start; the joiner comes a second and a half later,
/// replays the confirmed ticks, steps the ticks it is behind without input, and both end on
/// one hash, past the start of the round (the judge's clock: tick 120).
#[test]
fn a_late_joiner_of_a_kindle_isle_round_reaches_the_opener_s_hash() {
    let world = text(&game());
    let file = text(&game().join("world.gamecraft"));
    // The session starts a second and a half after the first hello with whoever is there.
    let relay = Relay::start(&world, &["--seats", "2", "--start-wait", "90"]);
    let opener = peer(&relay, &file, "0");
    std::thread::sleep(Duration::from_millis(2500));
    let joiner = peer(&relay, &file, "1");
    let (opener, opener_said, opener_ok) = report(opener);
    let (joiner, joiner_said, joiner_ok) = report(joiner);
    println!(
        "opener: {opener}\njoiner: {joiner}\nrelay: {}",
        relay.log.text()
    );
    for (who, report, said, ok) in [
        ("opener", &opener, &opener_said, opener_ok),
        ("joiner", &joiner, &joiner_said, joiner_ok),
    ] {
        assert!(ok, "{who} did not end well: {said}");
        assert_eq!(report["ended"], Value::Null, "{who}: {report}");
        assert_eq!(report["net"]["tick"], 300, "{who}: {report}");
        assert_eq!(report["net"]["phase"], "running", "{who}: {report}");
        assert_eq!(report["net"]["desync"], Value::Null, "{who}: {report}");
    }
    assert_ne!(opener["hash"], Value::Null, "{opener}");
    assert_eq!(
        joiner["hash"], opener["hash"],
        "the late joiner ended on another hash: {} vs {}",
        joiner["hash"], opener["hash"]
    );
    let caught_up = joiner["net"]["catch_up_ticks"].as_u64().unwrap_or(0);
    assert!(caught_up > 0, "joiner: {joiner}");
    assert!(caught_up >= joiner["net"]["start_tick"].as_u64().unwrap());
    let links = opener["net"]["links"].as_array().unwrap();
    assert!(
        links
            .iter()
            .any(|link| link["seat"] == 1 && link["joined"] == true),
        "{}",
        opener["net"]
    );
    let log = relay.log.text();
    assert!(
        log.contains("Peer 1 joined late and stands at tick"),
        "{log}"
    );
    assert!(
        log.contains("is asked for the records peer 1 replays"),
        "{log}"
    );
}
