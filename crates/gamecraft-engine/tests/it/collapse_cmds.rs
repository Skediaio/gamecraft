//! `collapse.inspect`, the `fallen` of the answers, the `came_to_rest` event and trigger, and a
//! kept world that has its dead where they lay (`docs/design/death.md`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn err(s: &mut Session, c: &str, p: Value) -> String {
    s.run(c, &p)
        .expect_err(&format!("{c} {p}: the command refuses"))
        .to_string()
}

/// A man facing north with a wall 0.75 m south of him.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Man", "at": [0, 0], "components": [
            {"type": "character", "collapse": {}},
            {"type": "health", "max": 100, "current": 100}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Old", "at": [9, 0], "components": [{"type": "character"}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "at": [0, 0.85], "components": [
            {"type": "shape", "kind": "box", "size": [8, 3, 0.2], "solid": true}]}),
    );
    s
}

fn down(s: &mut Session) {
    ok(
        s,
        "entity.set_component",
        json!({"id": "Man", "component": {"type": "health", "max": 100, "current": 0}}),
    );
}

#[test]
fn inspect_says_what_was_in_the_way_and_what_is_chosen() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    let r = ok(
        &mut s,
        "collapse.inspect",
        json!({"entity": "Man", "from_deg": 0}),
    );
    assert_eq!(r["down"], false, "{r}");
    assert!(r.get("fallen").is_none(), "{r}");
    let plan = &r["plan"];
    assert_eq!(plan["from"], "front", "{plan}");
    let first = &plan["falls"][0];
    assert_eq!(first["fall"], "fall_back", "{plan}");
    assert_eq!(first["tried"][0]["room"], false, "{plan}");
    assert_eq!(first["tried"][0]["by"], 3, "the wall: {plan}");
    assert_ne!(plan["fall"], "slump", "{plan}");
    assert!(plan["probes"].as_u64().unwrap() > 0);
    // The wall is not in the way of a fall to the front.
    let r = ok(
        &mut s,
        "collapse.inspect",
        json!({"entity": "Man", "from_deg": 180}),
    );
    assert_eq!(r["plan"]["fall"], "fall_front", "{r}");
    assert_eq!(r["plan"]["falls"].as_array().unwrap().len(), 1, "{r}");
}

#[test]
fn inspect_refuses_what_does_not_fall() {
    let mut s = field();
    // While nothing plays the plan is the document's, as every query's is: the wall is in
    // the way of a fall onto it, as it is while playing.
    let r = ok(
        &mut s,
        "collapse.inspect",
        json!({"entity": "Man", "from_deg": 0}),
    );
    assert_eq!(r["down"], false, "{r}");
    assert_eq!(r["plan"]["falls"][0]["fall"], "fall_back", "{r}");
    assert_eq!(r["plan"]["falls"][0]["tried"][0]["by"], 3, "{r}");
    ok(&mut s, "sim.start", json!({}));
    let e = err(&mut s, "collapse.inspect", json!({"entity": "Wall"}));
    assert!(e.contains("`entity`") && e.contains("character"), "{e}");
    let e = err(&mut s, "collapse.inspect", json!({"entity": "Old"}));
    assert!(e.contains("`collapse`"), "{e}");
    let e = err(
        &mut s,
        "collapse.inspect",
        json!({"entity": "Man", "from_deg": "north"}),
    );
    assert!(e.contains("from_deg"), "{e}");
}

#[test]
fn a_fall_is_listed_said_once_and_kept() {
    let mut s = field();
    ok(&mut s, "var.set", json!({"name": "rested", "value": 0}));
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "at_rest", "when": {"event": "came_to_rest", "who": "Man"},
            "do": [{"command": "var.set", "params": {"name": "rested", "add": 1}}], "once": false}),
    );
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    down(&mut s);
    ok(&mut s, "sim.step", json!({"ticks": 10}));
    let listed = |s: &mut Session| ok(s, "entity.get", json!({"id": "Man"}))["fallen"].clone();
    assert_eq!(listed(&mut s)["stage"], "falling");
    let step = ok(&mut s, "sim.step", json!({"ticks": 390}));
    let said: Vec<&Value> = step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "came_to_rest")
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["who"], 1);
    let fallen = listed(&mut s);
    assert_eq!(fallen["stage"], "resting", "{fallen}");
    assert_eq!(
        ok(&mut s, "collapse.inspect", json!({"entity": "Man"}))["fallen"],
        fallen
    );
    let state = ok(&mut s, "sim.state", json!({}));
    let man = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == 1)
        .unwrap()
        .clone();
    assert_eq!(man["fallen"], fallen);
    let master = ok(&mut s, "gm.overview", json!({}));
    assert!(master["characters"].to_string().contains("\"fallen\""));
    let vars = ok(&mut s, "gm.overview", json!({}))["vars"].clone();
    assert_eq!(vars["rested"], 1.0, "{vars}");
    // A clip over a body that is down is refused, as for one without the block.
    let e = err(
        &mut s,
        "anim.play",
        json!({"entity": "Man", "clip": "wave"}),
    );
    assert!(e.contains("down"), "{e}");
    ok(&mut s, "sim.stop", json!({"keep": true}));
    let kept = ok(&mut s, "entity.get", json!({"id": "Man"}));
    assert!(kept.to_string().contains("\"lies\""), "{kept}");
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    let again = listed(&mut s);
    assert_eq!(again["at"], fallen["at"], "{again}");
    assert_eq!(again["stage"], "resting");
}

/// Down from the first tick (`design/death.md`): while its body still falls, a character is down
/// for its team's count.
#[test]
fn a_falling_body_is_down_for_its_team_from_the_first_tick() {
    let mut s = Session::new(World::new("Teams", 3));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    for (name, at) in [("One", [0, 0]), ("Two", [5, 0])] {
        ok(
            &mut s,
            "entity.add",
            json!({"name": name, "at": at, "components": [
                {"type": "character", "collapse": {}},
                {"type": "health", "max": 100, "current": 100},
                {"type": "behaviour", "mode": "guard", "team": "blue"}]}),
        );
    }
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let teams = |s: &mut Session| ok(s, "gm.overview", json!({}))["teams"].clone();
    assert_eq!(
        teams(&mut s),
        json!([{"team": "blue", "alive": 2, "down": 0}])
    );
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": "One", "component": {"type": "health", "max": 100, "current": 0}}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        teams(&mut s),
        json!([{"team": "blue", "alive": 1, "down": 1}])
    );
    let overview = ok(&mut s, "gm.overview", json!({}));
    let one = overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "One")
        .unwrap();
    assert_eq!(one["down"], true, "{one}");
    assert_eq!(one["fallen"]["stage"], "falling", "{one}");
    ok(&mut s, "sim.step", json!({"ticks": 400}));
    assert_eq!(
        teams(&mut s),
        json!([{"team": "blue", "alive": 1, "down": 1}])
    );
}

/// Two who go down in one tick, six metres apart on flat ground, each come to rest on the
/// ground within the settling, and stay there: neither sinks, whatever tick they went down
/// in. A body whose head goes over the edge of the world has no ground to lie on and goes on
/// falling: that is the world's fault, not the fall's, so they stand well inside it.
#[test]
fn two_who_go_down_in_one_tick_each_rest_on_the_ground_within_the_settling() {
    for down_at in [5_u64, 6, 7, 32, 33, 34, 35, 60, 61] {
        let mut s = Session::new(World::new("Two", 9));
        ok(
            &mut s,
            "terrain.set",
            json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
        );
        for (name, at) in [
            ("Ana", [0.0, 0.0, 0.0]),
            ("Ben", [-6.0, 0.0, 0.0]),
            ("Cy", [6.0, 0.0, 0.0]),
        ] {
            ok(
                &mut s,
                "entity.add",
                json!({"name": name, "position": at, "components": [
                    {"type": "character", "collapse": {}},
                    {"type": "health", "max": 100, "current": 100}]}),
            );
        }
        ok(&mut s, "sim.start", json!({}));
        ok(&mut s, "sim.step", json!({"ticks": down_at - 1}));
        for name in ["Ben", "Cy"] {
            ok(
                &mut s,
                "entity.set_component",
                json!({"id": name, "component": {"type": "health", "max": 100, "current": 0}}),
            );
        }
        ok(&mut s, "sim.step", json!({"ticks": 1}));
        ok(&mut s, "sim.step", json!({"ticks": 420}));
        for name in ["Ben", "Cy"] {
            let fallen = ok(&mut s, "entity.get", json!({"id": name}))["fallen"].clone();
            assert_eq!(
                fallen["stage"],
                json!("resting"),
                "down at {down_at}, {name}: {fallen}"
            );
            let y = fallen["at"][1].as_f64().unwrap();
            assert!(
                (0.05..=0.3).contains(&y),
                "down at {down_at}, {name}: the box at {y} m"
            );
        }
    }
}
