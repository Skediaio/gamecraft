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
    assert_eq!(blocks.len(), 3, "docs/agent.md has three worked examples");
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
            "cover_rays": 0,
            "cover_weighs": 0,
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

/// The third example, half a stack: a split is a command (`inventory.move` with `count` and
/// without `to`), and the screen's count entry sends exactly that (2026-12-08).
#[test]
fn the_half_a_stack_example_runs() {
    let blocks = example_blocks();
    let lines = &blocks[2];
    assert!(lines.len() >= 11, "{} lines", lines.len());
    let (host, replies, commands) = run(lines);
    assert!(!host.session().is_playing());
    for wanted in [
        "file.new",
        "prefab.add",
        "inventory.spawn",
        "inventory.move",
        "ui.open",
        "ui.act",
        "ui.state",
    ] {
        assert!(
            commands.iter().any(|c| c == wanted),
            "the example lacks {wanted}"
        );
    }
    // The reply of the nth line of a kind.
    fn reply_of<'a>(
        replies: &'a [Value],
        commands: &[String],
        command: &str,
        n: usize,
    ) -> &'a Value {
        replies
            .iter()
            .zip(commands)
            .filter(|(_, c)| c.as_str() == command)
            .map(|(r, _)| r)
            .nth(n)
            .unwrap_or_else(|| panic!("no {command} number {n}"))
    }
    let nth = |command: &str, n: usize| reply_of(&replies, &commands, command, n);
    // Line 6: thirty units off item 2 make item 3, beside it in the same slot.
    let split = nth("inventory.move", 0);
    assert_eq!(split["result"]["item"], serde_json::json!(3), "{split}");
    assert_eq!(
        split["result"]["to"],
        serde_json::json!({"container": 1, "slot": "pouch", "index": 1}),
        "{split}"
    );
    // Line 8 opens the count entry at half of item 3; line 9 moves the count to 20; nothing
    // is sent until line 10, which sends the command of line 6 with `who`.
    let pressed = nth("ui.act", 0);
    assert_eq!(
        pressed["result"]["sent"],
        serde_json::json!([]),
        "{pressed}"
    );
    assert_eq!(
        pressed["result"]["split"],
        serde_json::json!({"item": 3, "count": 15, "of": 30}),
        "{pressed}"
    );
    let counted = nth("ui.act", 1);
    assert_eq!(
        counted["result"]["split"]["count"],
        serde_json::json!(20),
        "{counted}"
    );
    let made = nth("ui.act", 2);
    let sent = &made["result"]["sent"];
    assert_eq!(sent.as_array().unwrap().len(), 1, "{made}");
    assert_eq!(
        sent[0]["command"],
        serde_json::json!("inventory.move"),
        "{made}"
    );
    assert_eq!(
        sent[0]["params"],
        serde_json::json!({"who": 1, "item": 3, "count": 20}),
        "{made}"
    );
    assert_eq!(sent[0]["ok"], serde_json::json!(true), "{made}");
    assert_eq!(sent[0]["result"]["item"], serde_json::json!(4), "{made}");
    assert_eq!(
        sent[0]["result"]["to"]["index"],
        serde_json::json!(2),
        "{made}"
    );
    assert!(made["result"]["split"].is_null(), "{made}");
    // Line 11: three stacks, 30, 10 and 20 rounds, and no entry and no refusal left.
    let state = nth("ui.state", 0);
    let pouch = &state["result"]["panes"]["own"]["slots"][0];
    assert_eq!(pouch["slot"], serde_json::json!("pouch"), "{state}");
    let held: Vec<(u64, u64)> = pouch["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["id"].as_u64().unwrap(), i["count"].as_u64().unwrap()))
        .collect();
    assert_eq!(held, vec![(2, 30), (3, 10), (4, 20)], "{state}");
    assert!(state["result"]["split"].is_null(), "{state}");
    assert!(state["result"]["refusal"].is_null(), "{state}");
}
