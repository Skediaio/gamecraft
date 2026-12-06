//! The worked examples of `docs/agent.md` run: every line of their `jsonl gamecraft-example`
//! blocks goes through the JSON-lines server on a fresh host and must succeed.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_automation::{Access, Host, rpc};
use gamecraft_world::World;
use serde_json::Value;

const GUIDE: &str = include_str!("../../../../docs/agent.md");

/// The lines of the fenced blocks tagged `jsonl gamecraft-example`.
fn example_blocks() -> Vec<Vec<&'static str>> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in GUIDE.lines() {
        let trimmed = line.trim();
        match &mut current {
            None if trimmed == "```jsonl gamecraft-example" => current = Some(Vec::new()),
            None => {}
            Some(_) if trimmed == "```" => blocks.extend(current.take()),
            Some(_) if trimmed.is_empty() => {}
            Some(lines) => lines.push(line),
        }
    }
    assert!(current.is_none(), "an example block is not closed");
    blocks
}

/// The lines of one example block on a fresh host: every reply was `ok`.
fn run(lines: &[&str]) -> (Host, Vec<Value>, Vec<String>) {
    let mut host = Host::new(World::new("Untitled", 0), Access::default());
    let mut replies = Vec::new();
    for line in lines {
        assert!(
            !line.contains("view.render"),
            "no pictures in the example: {line}"
        );
        assert!(
            !line.contains("\"path\""),
            "no file paths in the example: {line}"
        );
        let reply = rpc::handle_line(&mut host, line).expect("a reply");
        let reply: Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["ok"], true, "{line}\n-> {reply}");
        replies.push(reply);
    }
    let commands: Vec<String> = lines
        .iter()
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            v["params"]["command"]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect();
    (host, replies, commands)
}

#[test]
fn the_worked_example_runs() {
    let blocks = example_blocks();
    assert_eq!(blocks.len(), 2, "docs/agent.md has two worked examples");
    let lines = &blocks[0];
    assert!(lines.len() >= 12, "{} lines", lines.len());
    let (host, replies, commands) = run(lines);
    for wanted in [
        "file.new",
        "terrain.set",
        "entity.add",
        "sim.start",
        "sim.input",
        "sim.step",
        "sim.state",
        "sim.stop",
    ] {
        assert!(
            commands.iter().any(|c| c == wanted),
            "the example lacks {wanted}"
        );
    }
    assert!(!host.session().is_playing());

    // The character moved north, and the wall dropped in its way stopped it.
    let steps: Vec<&Value> = replies
        .iter()
        .zip(&commands)
        .filter(|(_, c)| *c == "sim.step")
        .map(|(r, _)| r)
        .collect();
    let scout_z = |r: &Value| {
        r["result"]["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Scout")
            .unwrap()["position"][2]
            .as_f64()
            .unwrap()
    };
    let first = scout_z(steps[0]);
    let last = scout_z(steps.last().unwrap());
    assert!(first < -2.0, "the scout walked north: z {first}");
    assert!(last < first, "the scout kept walking: z {first} -> {last}");
    assert!(last > -7.8, "the wall at z -8 stopped the scout: z {last}");
}

/// The second example, the crate yard: what a tick did is in `sim.state`, as counts.
#[test]
fn the_crate_yard_example_runs() {
    let blocks = example_blocks();
    let lines = &blocks[1];
    assert!(lines.len() >= 10, "{} lines", lines.len());
    let (host, replies, commands) = run(lines);
    assert!(!host.session().is_playing());
    assert_eq!(commands.iter().filter(|c| *c == "sim.state").count(), 3);
    let work = |r: &Value| r["result"]["work"].clone();

    // How many crates the scatter placed: every one is a body.
    let placed = replies
        .iter()
        .zip(&commands)
        .find(|(_, c)| *c == "entity.scatter")
        .map(|(r, _)| r["result"]["placed"].as_u64().unwrap())
        .unwrap();
    assert!(placed >= 300, "{placed} crates");

    // The states: before the first tick, after one tick, two seconds on.
    let states: Vec<&Value> = replies
        .iter()
        .zip(&commands)
        .filter(|(_, c)| *c == "sim.state")
        .map(|(r, _)| r)
        .collect();
    assert_eq!(states.len(), 3);
    assert_eq!(
        states[0]["result"]["work"],
        serde_json::json!({
            "solid_tests": 0,
            "character_tests": 0,
            "task_looks": 0,
            "physics": {
                "awake_bodies": 0,
                "sleeping_bodies": 0,
                "contact_pairs": 0,
                "touching_pairs": 0,
                "joints": 0,
                "wheel_casts": 0,
            }
        }),
        "nothing stepped, nothing counted: {}",
        states[0]
    );
    let counts = |r: &Value| {
        let physics = &r["result"]["work"]["physics"];
        (
            physics["awake_bodies"].as_u64().unwrap(),
            physics["sleeping_bodies"].as_u64().unwrap(),
            physics["contact_pairs"].as_u64().unwrap(),
        )
    };
    let first = states[1];
    assert_eq!(
        (counts(first).0, counts(first).1),
        (placed, 0),
        "after one tick every crate is awake: {}",
        work(first)
    );
    assert_eq!(states[1]["result"]["work"]["solid_tests"], 0);
    assert_eq!(states[1]["result"]["work"]["physics"]["joints"], 0);
    assert_eq!(states[1]["result"]["work"]["physics"]["wheel_casts"], 0);
    // Two seconds on, every crate sleeps on the ground: nothing is stepped, and the pairs
    // it lies in are still counted.
    let (awake, asleep, pairs) = counts(states[2]);
    assert_eq!((awake, asleep), (0, placed));
    assert!(pairs >= placed, "{}", work(states[2]));
}
