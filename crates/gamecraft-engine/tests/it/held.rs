//! A character held back by something the navigation mesh does not know
//! (`docs/design/navigation.md`, *Held back by what the mesh does not know*): a box dropped on
//! its path after the mesh was built holds it, it says so by that box, gets round it and
//! arrives; a guard or a crate in the only gate holds it and its order fails, saying by what;
//! a standing character where there is room is walked round and nobody is held; one that
//! waits for a character on its way is held by it and nothing is tried against it; `tries:
//! 0` only says so; a `held` block with bad numbers is refused naming the field. One that
//! does not walk the mesh says so too (2026-12-21): an order that walks straight to a point
//! behind a wall, and a player's character driven by input, are held by the wall and nothing
//! is tried for them; walking freely or standing by choice is never held.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;
use gamecraft_engine::Session;
use gamecraft_sim::Walk;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// The state hash at the end of `a_box_dropped_on_the_way_holds_the_scout_by_it_and_it_gets_round`:
/// the hold, the detour and the simulation are the same on every platform.
/// Repinned 2026-12-30 for the resting rule (`decisions.md`, a circle resting on a body is
/// not in it). The scout is held by the crate, a body, at the same place as before; on its
/// way round it, sliding along the crate's face and over its corner, the pass after the
/// bodies moved read its circle as in the crate by a rounding, tick by tick, and took the
/// way out by the crate's box: back to the west side's line (x -1.2856) at the fifth and the
/// seventh tick of the detour. Now it slides on where the step leaves it: 7 cm apart at
/// that seventh tick, 10 cm at the arrival, and the hash with it.
const PINNED_HELD: &str = "91f66d52024efe48";
/// The state hash at the end of `a_crate_in_the_only_gate_holds_the_scout_and_its_order_fails_saying_why`.
/// Repinned 2026-12-30 for the resting rule: held by the crate in the gate from 1.5 s on, its
/// x went 8.9500536652 and 8.9500536676 by turns as the way out by the crate's box was taken
/// and undone, every tick its resting circle read as in the crate; now it stays at
/// 8.9500536676. The hold, the tries and the failure are as they were.
const PINNED_CRATE: &str = "3ba32b4c6808a9e6";
/// The state hash at the end of `one_that_waits_for_a_character_on_its_way_is_held_by_it_and_nothing_is_tried`.
const PINNED_QUEUE: &str = "cbacba764f24212b";
/// The state hash at the end of `a_guard_in_the_only_gate_holds_the_scout_and_its_order_fails_naming_the_guard`.
const PINNED_GUARD: &str = "f0638e85ba1327d5";
/// The state hash at the end of `a_straight_order_to_a_point_behind_a_wall_says_so_and_nothing_is_tried`
/// (its first half: the scout held by the wall for a second more), pinned from the native run
/// on the build server on 2026-12-21.
const PINNED_STRAIGHT: &str = "ed1f1b281db86ba9";
/// The state hash at the end of `a_players_character_pushing_into_a_wall_is_held_by_it_and_a_trigger_hears_of_it`
/// (its first half: the player's character held by the wall for two seconds more), pinned
/// from the native run on the build server on 2026-12-21.
const PINNED_PLAYER: &str = "a9aedcb9eb005d63";

/// A session on flat ground of `size_m`, 2 m cells.
fn flat(size_m: f64) -> Session {
    let mut s = Session::new(World::new("held", 1));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": size_m, "cell_m": 2}),
    )
    .unwrap();
    s
}

/// A solid box of `size` with its base at y = 0, centred on (`x`, `z`).
fn wall(s: &mut Session, name: &str, x: f64, z: f64, size: [f64; 3]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": [x, 0, z],
            "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
        }),
    )
    .unwrap();
}

/// A character at the ground point `at`, with a behaviour of no team: it goes where it is
/// ordered and fights nobody.
fn soldier(s: &mut Session, name: &str, at: [f64; 2]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "at": at,
            "components": [{"type": "character"}, {"type": "behaviour"}],
        }),
    )
    .unwrap();
}

/// A character that stands where it is: no behaviour.
fn bystander(s: &mut Session, name: &str, at: [f64; 2]) {
    s.run(
        "entity.add",
        &json!({"name": name, "at": at, "components": [{"type": "character"}]}),
    )
    .unwrap();
}

/// A heavy crate of `size`, its centre at `at`: a rigid body nobody pushes aside.
fn heavy_crate(s: &mut Session, name: &str, at: [f64; 3], size: [f64; 3]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": at,
            "components": [
                {"type": "shape", "kind": "box", "size": size, "solid": true},
                {"type": "body", "mass_kg": 2000}
            ],
        }),
    )
    .unwrap();
}

fn id(s: &Session, name: &str) -> EntityId {
    s.current_world().find(name).unwrap()
}

fn position(s: &Session, name: &str) -> [f64; 3] {
    s.current_world().entity(id(s, name)).unwrap().position
}

/// Horizontal distance between a position and a ground point.
fn far(p: [f64; 3], [x, z]: [f64; 2]) -> f64 {
    let (dx, dz) = (p[0] - x, p[2] - z);
    (dx * dx + dz * dz).sqrt()
}

/// How far a point is from the box of `size` centred on (`x`, `z`), from y = 0 when the box
/// stands on the ground.
fn clearance(p: [f64; 3], x: f64, z: f64, size: [f64; 3]) -> f64 {
    let dx = ((p[0] - x).abs() - size[0] / 2.0).max(0.0);
    let dz = ((p[2] - z).abs() - size[2] / 2.0).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

fn step(s: &mut Session, seconds: u32) -> Value {
    s.run("sim.step", &json!({"seconds": seconds})).unwrap()
}

/// A tenth of a second: the steps the holds are watched in.
fn tick(s: &mut Session) -> Value {
    s.run("sim.step", &json!({"ticks": 6})).unwrap()
}

fn walk_of(s: &Session, name: &str) -> Walk {
    s.live().unwrap().walk(id(s, name)).unwrap().clone()
}

/// The report of one character in the answer of `sim.state`.
fn character<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {state}"))
}

/// Whether two reports say the same hold: by whom, since when (each command rounds as it
/// likes), how often it was tried, and whether that one is on its way.
fn same_hold(a: &Value, b: &Value) -> bool {
    let close = |x: &Value, y: &Value| {
        x.as_f64()
            .zip(y.as_f64())
            .is_some_and(|(x, y)| (x - y).abs() <= 0.011)
    };
    a["by"] == b["by"]
        && a["tries"] == b["tries"]
        && a["blocker_on_its_way"] == b["blocker_on_its_way"]
        && close(&a["since_s"], &b["since_s"])
        && a["at"]
            .as_array()
            .zip(b["at"].as_array())
            .is_some_and(|(x, y)| x.len() == y.len() && x.iter().zip(y).all(|(x, y)| close(x, y)))
}

/// The report of one character in the answer of `gm.overview`.
fn overview_character<'a>(overview: &'a Value, name: &str) -> &'a Value {
    overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no {name} in {overview}"))
}

/// A scout at [-10, 0] with the order to walk the mesh to [10, 0], and a heavy crate parked
/// far from the way: the mesh was built for the route, the crate is not on it.
fn scout_and_crate() -> (Session, Value) {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    heavy_crate(&mut s, "Crate", [40.0, 1.0, 40.0], [2.0, 2.0, 2.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
        )
        .unwrap();
    (s, answer)
}

#[test]
fn a_box_dropped_on_the_way_holds_the_scout_by_it_and_it_gets_round() {
    let (mut s, answer) = scout_and_crate();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["corners"], 2, "open ground: a straight way, {answer}");
    step(&mut s, 3);
    let p = position(&s, "Scout");
    assert!((-5.5..-5.0).contains(&p[0]), "{p:?}");
    let before = walk_of(&s, "Scout");
    // Dropped on the way, 5 m up: it falls and lands on the route. Nothing edited the
    // world: the mesh is not told, and the route is as it was.
    s.run(
        "body.teleport",
        &json!({"entity": "Crate", "position": [0, 5, 0]}),
    )
    .unwrap();
    assert_eq!(walk_of(&s, "Scout"), before, "the mesh does not know");
    let (scout, crate_id) = (id(&s, "Scout"), id(&s, "Crate"));
    // Within the named time (a second at less than a quarter of its progress) after it
    // stands against the crate it says so, and names the crate: `sim.state`, `entity.get`
    // and `gm.overview` alike, and the `nav.held` event says it once.
    let mut held_at_s = None;
    let mut events: Vec<Value> = Vec::new();
    for tenth in 0..120 {
        let r = tick(&mut s);
        events.extend(r["events"].as_array().cloned().unwrap_or_default());
        let p = position(&s, "Scout");
        assert!(clearance(p, 0.0, 0.0, [2.0, 2.0, 2.0]) >= 0.25, "{p:?}");
        if s.live().unwrap().held_back(scout).is_some() {
            held_at_s = Some(f64::from(tenth) / 10.0);
            break;
        }
    }
    let held_at_s = held_at_s.expect("the scout was never held");
    assert!(
        (3.0..=4.6).contains(&held_at_s),
        "held about a second after it reached the crate, at {held_at_s} s"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = character(&state, "Scout")["nav.held"].clone();
    assert_eq!(held["by"]["id"], json!(crate_id.0), "{held}");
    assert_eq!(held["by"]["name"], "Crate", "{held}");
    assert!(
        (6.0..=7.6).contains(&held["since_s"].as_f64().unwrap()),
        "{held}"
    );
    assert_eq!(held["at"].as_array().unwrap().len(), 3, "{held}");
    assert_eq!(
        held["blocker_on_its_way"], false,
        "a crate is not on its way: {held}"
    );
    // `entity.get` and `gm.overview` say the same (each rounds the place its own way).
    let e = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    let o = s.run("gm.overview", &json!({})).unwrap();
    for said in [&e["nav.held"], &overview_character(&o, "Scout")["nav.held"]] {
        assert!(same_hold(said, &held), "{said} and {held}");
    }
    // Then it gets round it and arrives, never in the crate's reach, and is held no longer.
    let mut arrived = false;
    for _ in 0..300 {
        let r = tick(&mut s);
        events.extend(r["events"].as_array().cloned().unwrap_or_default());
        let p = position(&s, "Scout");
        assert!(clearance(p, 0.0, 0.0, [2.0, 2.0, 2.0]) >= 0.25, "{p:?}");
        if far(p, [10.0, 0.0]) <= 1.0 {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "not arrived: {:?}", position(&s, "Scout"));
    let raised: Vec<&Value> = events.iter().filter(|e| e["event"] == "nav.held").collect();
    assert_eq!(raised.len(), 1, "held once: {events:?}");
    assert_eq!(raised[0]["who"], json!(scout.0));
    assert_eq!(raised[0]["target"], json!(crate_id.0));
    assert_eq!(
        raised[0]["tick"].as_f64().unwrap(),
        held["since_s"].as_f64().unwrap() * 60.0,
        "{raised:?}"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Scout").get("nav.held").is_none(),
        "no longer held: {}",
        character(&state, "Scout")
    );
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout = overview_character(&o, "Scout");
    assert!(scout.get("nav.held").is_none(), "{scout}");
    assert_eq!(scout["walk"]["blocked"], Value::Null, "{scout}");
    assert_eq!(state["hash"], PINNED_HELD);
}

#[test]
fn a_trigger_waits_for_the_hold_and_names_who_and_what() {
    let (mut s, _) = scout_and_crate();
    // Tags what held the scout, the tick the hold is said.
    s.run(
        "trigger.add",
        &json!({"id": "marked", "when": {"event": "nav.held", "who": "Scout", "target": "Crate"},
                "do": [{"command": "entity.set_component", "params": {"id": "$target",
                    "component": {"type": "tags", "tags": ["in_the_way"]}}}]}),
    )
    .unwrap();
    // A filter that does not match: nothing runs.
    s.run(
        "trigger.add",
        &json!({"id": "never", "when": {"event": "nav.held", "who": "Crate"},
                "do": [{"command": "var.set", "params": {"name": "nope", "value": 1}}]}),
    )
    .unwrap();
    step(&mut s, 3);
    s.run(
        "body.teleport",
        &json!({"entity": "Crate", "position": [0, 5, 0]}),
    )
    .unwrap();
    let crate_id = id(&s, "Crate");
    let mut fired: Vec<String> = Vec::new();
    for _ in 0..120 {
        let r = tick(&mut s);
        fired.extend(
            r["fired"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| f["trigger"].as_str().unwrap_or_default().to_owned()),
        );
        if !fired.is_empty() {
            break;
        }
    }
    assert_eq!(fired, ["marked"]);
    let world = s.current_world();
    assert!(world.entity(crate_id).unwrap().has_tag("in_the_way"));
    assert!(!world.vars.contains_key("nope"));
    // The event is among the recent ones of `gm.overview`, and says who and what.
    let overview = s.run("gm.overview", &json!({})).unwrap();
    let recent = overview["events"].to_string();
    assert!(
        recent.contains("\"event\":\"nav.held\"") && recent.contains("\"who\":1"),
        "{recent}"
    );
}

#[test]
fn a_standing_character_where_there_is_room_is_walked_round_and_nobody_is_held() {
    // Avoidance knows the character, where the mesh does not: the scout curves round the
    // guard, and nothing says held.
    let mut s = flat(64.0);
    soldier(&mut s, "Scout", [-6.0, 0.0]);
    bystander(&mut s, "Guard", [0.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [6, 0], "path": "nav"}),
        )
        .unwrap();
    assert_eq!(answer["ordered"][0]["walk"]["corners"], 2, "{answer}");
    let guard = position(&s, "Guard");
    let mut arrived = false;
    for _ in 0..150 {
        tick(&mut s);
        assert!(
            s.live().unwrap().held_backs().next().is_none(),
            "nobody is held: {:?}",
            s.live().unwrap().held_backs().collect::<Vec<_>>()
        );
        if far(position(&s, "Scout"), [6.0, 0.0]) <= 1.0 {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "not round the guard: {:?}", position(&s, "Scout"));
    let p = position(&s, "Scout");
    let (dx, dz) = (p[0] - guard[0], p[2] - guard[2]);
    assert!(
        (dx * dx + dz * dz).sqrt() >= 0.55,
        "through the guard: {p:?}"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(character(&state, "Scout").get("nav.held").is_none());
    let o = s.run("gm.overview", &json!({})).unwrap();
    assert_eq!(
        overview_character(&o, "Scout")["walk"]["blocked"],
        Value::Null,
        "{o}"
    );
}

#[test]
fn one_that_waits_for_a_character_on_its_way_is_held_by_it_and_nothing_is_tried() {
    // A corridor 1.5 m wide, too narrow for two: one goes east to its end, two comes west.
    // Two gives way to one and is held by it, but one is on its way: nothing is planned
    // against it, and the hold says so.
    let mut s = flat(64.0);
    soldier(&mut s, "One", [-8.0, 0.0]);
    soldier(&mut s, "Two", [8.0, 0.0]);
    wall(&mut s, "North", 0.0, -1.25, [40.0, 3.0, 1.0]);
    wall(&mut s, "South", 0.0, 1.25, [40.0, 3.0, 1.0]);
    s.run(
        "ai.set",
        &json!({"entity": ["One", "Two"], "held_after_s": 0.3}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    for (name, point) in [("One", [20, 0]), ("Two", [-8, 0])] {
        s.run(
            "gm.order",
            &json!({"entity": name, "order": "move", "point": point, "path": "nav"}),
        )
        .unwrap();
    }
    let (one, two) = (id(&s, "One"), id(&s, "Two"));
    let mut waited = false;
    for _ in 0..110 {
        tick(&mut s);
        if let Some(held) = s.live().unwrap().held_back(two) {
            assert_eq!(held.by, Some(one), "{held:?}");
            assert!(held.blocker_on_its_way, "one walks: {held:?}");
            assert_eq!(
                s.live().unwrap().walk(two).unwrap().chain().tries,
                0,
                "nothing is tried against one on its way"
            );
            waited = true;
        }
    }
    assert!(waited, "two never gave way to one on its way");
    // One went east the while; two is held by it, and the reports say so.
    let p = position(&s, "One");
    assert!(p[0] > 8.0, "one walked on: {p:?}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Two")["nav.held"];
    assert_eq!(held["by"]["id"], json!(one.0), "{held}");
    assert_eq!(held["by"]["name"], "One", "{held}");
    assert_eq!(held["tries"], 0, "{held}");
    assert_eq!(held["blocker_on_its_way"], true, "{held}");
    assert!(
        character(&state, "One").get("nav.held").is_none(),
        "{state}"
    );
    let o = s.run("gm.overview", &json!({})).unwrap();
    assert!(
        same_hold(&overview_character(&o, "Two")["nav.held"], held),
        "{o}"
    );
    assert_eq!(state["hash"], PINNED_QUEUE);
    // Then one goes on to its point and two to its own: neither holds for good.
    let mut both = false;
    for _ in 0..600 {
        tick(&mut s);
        if far(position(&s, "One"), [20.0, 0.0]) <= 1.0
            && far(position(&s, "Two"), [-8.0, 0.0]) <= 1.0
        {
            both = true;
            break;
        }
    }
    assert!(
        both,
        "one at {:?}, two at {:?}",
        position(&s, "One"),
        position(&s, "Two")
    );
    assert!(s.live().unwrap().held_backs().next().is_none());
}

/// A closed courtyard of 20 m around the origin, with a gate `wide` metres wide in its east
/// wall.
fn courtyard(s: &mut Session, wide: f64) {
    wall(s, "North", 0.0, -10.0, [21.0, 3.0, 1.0]);
    wall(s, "South", 0.0, 10.0, [21.0, 3.0, 1.0]);
    wall(s, "West", -10.0, 0.0, [1.0, 3.0, 20.0]);
    let half = (10.0 + wide / 2.0) / 2.0;
    let length = 10.0 - wide / 2.0;
    wall(s, "East North", 10.0, -half, [1.0, 3.0, length]);
    wall(s, "East South", 10.0, half, [1.0, 3.0, length]);
}

#[test]
fn a_guard_in_the_only_gate_holds_the_scout_and_its_order_fails_naming_the_guard() {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-8.0, 0.0]);
    courtyard(&mut s, 1.5);
    bystander(&mut s, "Guard", [10.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [14, 0], "path": "nav"}),
        )
        .unwrap();
    // The mesh knows the gate, not the guard in it: the way goes straight through.
    assert_eq!(answer["ordered"][0]["walk"]["corners"], 2, "{answer}");
    let (scout, guard) = (id(&s, "Scout"), id(&s, "Guard"));
    let mut held_since = None;
    let mut failed = None;
    for tenth in 0..200 {
        tick(&mut s);
        let sim = s.live().unwrap();
        if let Some(held) = sim.held_back(scout)
            && held_since.is_none()
        {
            assert_eq!(held.by, Some(guard), "{held:?}");
            assert!(!held.blocker_on_its_way, "the guard stands: {held:?}");
            held_since = Some(held.since);
        }
        let walk = sim.walk(scout).unwrap();
        if let Some(reason) = walk.blocked() {
            failed = Some((
                f64::from(tenth) / 10.0,
                reason.to_owned(),
                walk.chain().clone(),
            ));
            break;
        }
    }
    let (at_s, reason, chain) = failed.expect("the order never failed");
    let since = held_since.expect("the scout was never held by the guard");
    assert!(
        reason.contains(&format!(
            "held back by the character `Guard` (id {}): no way round it with it kept out",
            guard.0
        )),
        "{reason}"
    );
    assert_eq!(chain.tries, 2, "a sidestep, then a new way: {chain:?}");
    assert_eq!(chain.blockers, vec![guard], "{chain:?}");
    assert!((11.0..=16.0).contains(&at_s), "failed at {at_s} s");
    // It holds where it is, in front of the guard, and the hold stays: `sim.state` and
    // `gm.overview` say by whom and how often it was tried.
    let p = position(&s, "Scout");
    assert!(p[0] < 10.0 && p[0] > 8.5, "{p:?}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Scout")["nav.held"];
    assert_eq!(
        held["by"],
        json!({"id": guard.0, "name": "Guard"}),
        "{held}"
    );
    assert_eq!(held["tries"], 2, "{held}");
    assert_eq!(
        held["since_s"].as_f64().unwrap() * 60.0,
        since as f64,
        "{held}"
    );
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout = overview_character(&o, "Scout");
    assert_eq!(scout["walk"]["blocked"], json!(reason), "{scout}");
    assert!(same_hold(&scout["nav.held"], held), "{scout}");
    // The state hash is the same on every platform.
    assert_eq!(state["hash"], PINNED_GUARD);
}

#[test]
fn a_crate_in_the_only_gate_holds_the_scout_and_its_order_fails_saying_why() {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-8.0, 0.0]);
    courtyard(&mut s, 2.0);
    // A crate parked far from the courtyard, narrower than the gate.
    heavy_crate(&mut s, "Crate", [40.0, 0.0, 40.0], [1.5, 2.0, 1.8]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [14, 0], "path": "nav"}),
        )
        .unwrap();
    // The mesh knows the gate: the way goes through it.
    assert_eq!(answer["ordered"][0]["walk"]["corners"], 2, "{answer}");
    step(&mut s, 9);
    let before = walk_of(&s, "Scout");
    // The crate lands in the gate: the mesh does not know, and the route is as it was.
    s.run(
        "body.teleport",
        &json!({"entity": "Crate", "position": [10, 0, 0]}),
    )
    .unwrap();
    assert_eq!(walk_of(&s, "Scout"), before, "the mesh does not know");
    let crate_id = id(&s, "Crate");
    let mut failed = None;
    let mut held_since = None;
    for tenth in 0..150 {
        tick(&mut s);
        let sim = s.live().unwrap();
        let (scout, walk) = (id(&s, "Scout"), sim.walk(id(&s, "Scout")).unwrap());
        if let (Some(held), None) = (sim.held_back(scout), held_since) {
            assert_eq!(held.by, Some(crate_id), "{held:?}");
            held_since = Some(held.since);
        }
        if let Some(reason) = walk.blocked() {
            let scout = json!({
                "held": sim.held_back(scout).map(|h| (h.by, h.since)),
                "tries": walk.chain().tries,
            });
            failed = Some((f64::from(tenth) / 10.0, reason.to_owned(), scout));
            break;
        }
    }
    let (at_s, reason, scout) = failed.expect("the order never failed");
    assert!(
        reason.contains(&format!(
            "held back by the entity `Crate` (id {}): no way round it with it kept out",
            crate_id.0
        )),
        "{reason}"
    );
    assert_eq!(scout["tries"], 2, "{scout}: a sidestep, then a new way");
    assert_eq!(
        scout["held"][0],
        json!(crate_id.0),
        "still held by the crate: {scout}"
    );
    assert_eq!(
        scout["held"][1],
        json!(held_since.unwrap()),
        "the same hold: {scout}"
    );
    assert!((1.0..=5.0).contains(&at_s), "failed at {at_s} s");
    // It holds where it is, against the crate, and the hold stays: `sim.state` and
    // `gm.overview` say why.
    let p = position(&s, "Scout");
    assert!(clearance(p, 10.0, 0.0, [1.5, 2.0, 1.8]) >= 0.25, "{p:?}");
    assert!(p[0] < 10.0 && p[0] > 7.5, "{p:?}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Scout")["nav.held"];
    assert_eq!(held["tries"], 2, "{held}");
    assert_eq!(held["by"]["name"], "Crate", "{held}");
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout = overview_character(&o, "Scout");
    assert_eq!(scout["walk"]["blocked"], json!(reason), "{scout}");
    // The state hash is the same on every platform.
    assert_eq!(state["hash"], PINNED_CRATE);
}

#[test]
fn a_held_block_with_bad_numbers_is_refused_naming_the_field() {
    let mut s = flat(16.0);
    soldier(&mut s, "Scout", [0.0, 0.0]);
    // In the document, the block is validated with the behaviour.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "at": [2, 2], "components": [
            {"type": "character"},
            {"type": "behaviour", "path": "nav", "held": {"after_s": 0.0}}
        ]}),
        &["behaviour.held.after_s"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "at": [2, 2], "components": [
            {"type": "character"},
            {"type": "behaviour", "path": "nav", "held": {"tries": 11}}
        ]}),
        &["behaviour.held.tries"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "at": [2, 2], "components": [
            {"type": "character"},
            {"type": "behaviour", "path": "nav", "held": {"last_s": 1}}
        ]}),
        &["unknown field `last_s`", "after_s", "tries"],
    );
    // By command, the same numbers name the parameter.
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Scout", "held_after_s": 0.0}),
        &["`held_after_s` is 0"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Scout", "held_after_s": 61.0}),
        &["held_after_s"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Scout", "held_tries": 11}),
        &["held_tries"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Scout", "held_tries": 1.5}),
        &["whole number"],
    );
    // The defaults are written by nobody: the block reads as it was given.
    let e = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    assert!(
        e["components"].to_string().find("\"held\"").is_none(),
        "{e}"
    );
    let answer = s
        .run("ai.set", &json!({"entity": "Scout", "held_tries": 0}))
        .unwrap();
    assert_eq!(
        answer["set"][0]["behaviour"]["held"]["tries"], 0,
        "{answer}"
    );
    let e = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    let held = e["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c.get("held"))
        .next()
        .unwrap();
    assert_eq!(held, &json!({"tries": 0}), "{e}");
    // What is left out keeps what the block had.
    let answer = s
        .run("ai.set", &json!({"entity": "Scout", "held_after_s": 2.5}))
        .unwrap();
    assert_eq!(
        answer["set"][0]["behaviour"]["held"],
        json!({"after_s": 2.5, "tries": 0}),
        "{answer}"
    );
}

#[test]
fn a_held_block_only_says_so_when_tries_is_zero() {
    // `tries: 0`: the character says it is held, and nobody plans for it: the scout stays
    // in front of the guard until the game master moves it.
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-8.0, 0.0]);
    courtyard(&mut s, 1.5);
    bystander(&mut s, "Guard", [10.0, 0.0]);
    s.run(
        "ai.set",
        &json!({"entity": "Scout", "held_tries": 0, "held_after_s": 0.5}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": "Scout", "order": "move", "point": [14, 0], "path": "nav"}),
    )
    .unwrap();
    let (scout, guard) = (id(&s, "Scout"), id(&s, "Guard"));
    let mut held_since = None;
    for _ in 0..160 {
        tick(&mut s);
        if let Some(held) = s.live().unwrap().held_back(scout)
            && held_since.is_none()
        {
            held_since = Some(held.since);
        }
    }
    let since = held_since.expect("the scout was never held");
    let sim = s.live().unwrap();
    let held = sim
        .held_back(scout)
        .expect("still held: nobody got it round the guard");
    assert_eq!(held.by, Some(guard), "{held:?}");
    assert_eq!(sim.walk(scout).unwrap().chain().tries, 0);
    assert!(
        sim.walk(scout).unwrap().blocked().is_none(),
        "the order stands"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Scout")["nav.held"];
    assert_eq!(held["by"]["name"], "Guard", "{held}");
    assert_eq!(held["tries"], 0, "{held}");
    assert_eq!(
        held["since_s"].as_f64().unwrap() * 60.0,
        since as f64,
        "{held}"
    );
    let p = position(&s, "Scout");
    assert!(p[0] < 10.0 && p[0] > 8.5, "{p:?}");
    // The game master moves the guard out of the gate, and the scout walks on.
    s.run(
        "entity.set",
        &json!({"id": "Guard", "position": [12, 0, 3]}),
    )
    .unwrap();
    let mut arrived = false;
    for _ in 0..100 {
        tick(&mut s);
        if far(position(&s, "Scout"), [14.0, 0.0]) <= 1.0 {
            arrived = true;
            break;
        }
    }
    assert!(arrived, "not through the gate: {:?}", position(&s, "Scout"));
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Scout").get("nav.held").is_none(),
        "{state}"
    );
}

/// A wall across the north of a flat world, its south face 2.5 m from the origin: one at the
/// origin that walks north (yaw 0) stands against it.
fn north_wall(s: &mut Session) -> EntityId {
    wall(s, "Wall", 0.0, -3.0, [6.0, 3.0, 1.0]);
    id(s, "Wall")
}

/// The first `nav.held` event of `who` among `events`.
fn held_event(events: &[Value], who: EntityId) -> Option<&Value> {
    events
        .iter()
        .find(|e| e["event"] == "nav.held" && e["who"] == json!(who.0))
}

#[test]
fn a_straight_order_to_a_point_behind_a_wall_says_so_and_nothing_is_tried() {
    // The order without `path: "nav"`: the scout walks straight, as it always did, and the
    // wall stops it. From here it says so, by the wall, and the order stands: there is no
    // way to plan for a straight walk, and nothing fails.
    let mut s = flat(64.0);
    soldier(&mut s, "Scout", [0.0, 0.0]);
    let wall = north_wall(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0, -10]}),
        )
        .unwrap();
    assert_eq!(answer["ordered"][0]["path"], "straight", "{answer}");
    let scout = id(&s, "Scout");
    let mut events: Vec<Value> = Vec::new();
    let mut held_at_s = None;
    for tenth in 0..150 {
        let r = tick(&mut s);
        events.extend(r["events"].as_array().cloned().unwrap_or_default());
        if s.live().unwrap().held_back(scout).is_some() {
            held_at_s = Some(f64::from(tenth) / 10.0);
            break;
        }
    }
    let held_at_s = held_at_s.expect("the scout was never held by the wall");
    assert!(
        (2.3..=3.0).contains(&held_at_s),
        "held about a second after it reached the wall, at {held_at_s} s"
    );
    let raised = held_event(&events, scout).expect("no `nav.held` event");
    assert_eq!(raised["target"], json!(wall.0), "{raised}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Scout")["nav.held"];
    assert_eq!(held["by"], json!({"id": wall.0, "name": "Wall"}), "{held}");
    assert_eq!(
        held["tries"], 0,
        "nothing is tried for a straight walk: {held}"
    );
    assert_eq!(held["blocker_on_its_way"], false, "{held}");
    let e = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout_report = overview_character(&o, "Scout");
    assert!(
        same_hold(&e["nav.held"], held),
        "{} and {held}",
        e["nav.held"]
    );
    assert!(
        same_hold(&scout_report["nav.held"], held),
        "{}",
        scout_report["nav.held"]
    );
    // It goes on trying, standing against the wall: no plan was handed it, nothing failed,
    // and the hold stays while it pushes.
    for _ in 0..60 {
        tick(&mut s);
    }
    let sim = s.live().unwrap();
    assert!(sim.walk(scout).is_none(), "no route over the mesh");
    assert!(sim.steer(scout).is_none(), "no way over the mesh");
    assert!(sim.held_back(scout).is_some(), "held while it pushes");
    let p = position(&s, "Scout");
    assert!(p[2] <= -2.19 && p[2] > -2.3, "{p:?}");
    let o = s.run("gm.overview", &json!({})).unwrap();
    assert_eq!(overview_character(&o, "Scout")["order"], "move", "{o}");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["hash"], PINNED_STRAIGHT);
    // The `held` block of its behaviour is its rule: half a second says so in half the time.
    let mut s = flat(64.0);
    soldier(&mut s, "Scout", [0.0, 0.0]);
    north_wall(&mut s);
    s.run(
        "ai.set",
        &json!({"entity": "Scout", "held_after_s": 0.5, "held_tries": 0}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": "Scout", "order": "move", "point": [0, -10]}),
    )
    .unwrap();
    let mut held_at_s = None;
    for tenth in 0..150 {
        tick(&mut s);
        if s.live().unwrap().held_back(scout).is_some() {
            held_at_s = Some(f64::from(tenth) / 10.0);
            break;
        }
    }
    let held_at_s = held_at_s.expect("never held");
    assert!(
        (1.8..=2.5).contains(&held_at_s),
        "held half a second after it reached the wall, at {held_at_s} s"
    );
}

#[test]
fn a_players_character_pushing_into_a_wall_is_held_by_it_and_a_trigger_hears_of_it() {
    // A character without a behaviour, driven as a window or an agent drives one: two
    // seconds against the wall and it says so, by the wall, after the engine's second.
    let mut s = flat(64.0);
    bystander(&mut s, "Player", [0.0, 0.0]);
    let wall = north_wall(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "stuck", "when": {"event": "nav.held", "who": "Player", "target": "Wall"},
                "do": [{"command": "var.set", "params": {"name": "stuck", "value": 1}}]}),
    )
    .unwrap();
    let player = id(&s, "Player");
    s.run("sim.input", &json!({"entity": "Player", "forward": 1}))
        .unwrap();
    let mut events: Vec<Value> = Vec::new();
    let mut held_at_s = None;
    for tenth in 0..120 {
        let r = tick(&mut s);
        events.extend(r["events"].as_array().cloned().unwrap_or_default());
        if s.live().unwrap().held_back(player).is_some() {
            held_at_s = Some(f64::from(tenth) / 10.0);
            break;
        }
    }
    let held_at_s = held_at_s.expect("the player's character was never held by the wall");
    assert!(
        (2.3..=3.0).contains(&held_at_s),
        "held about a second after it reached the wall, at {held_at_s} s"
    );
    let raised = held_event(&events, player).expect("no `nav.held` event");
    assert_eq!(raised["target"], json!(wall.0), "{raised}");
    // Two seconds on it is still held, by the wall's entity, and nobody plans anything.
    step(&mut s, 2);
    let state = s.run("sim.state", &json!({})).unwrap();
    let held = &character(&state, "Player")["nav.held"];
    assert_eq!(held["by"], json!({"id": wall.0, "name": "Wall"}), "{held}");
    assert_eq!(held["tries"], 0, "{held}");
    let e = s.run("entity.get", &json!({"id": "Player"})).unwrap();
    let o = s.run("gm.overview", &json!({})).unwrap();
    assert!(same_hold(&e["nav.held"], held), "{}", e["nav.held"]);
    assert!(
        same_hold(&overview_character(&o, "Player")["nav.held"], held),
        "{}",
        overview_character(&o, "Player")
    );
    assert!(
        s.current_world().vars.contains_key("stuck"),
        "the trigger heard of it: {:?}",
        s.current_world().vars
    );
    assert_eq!(state["hash"], PINNED_PLAYER);
    // It steps back and the hold is over by progress; the reports say nothing of a hold.
    s.run("sim.input", &json!({"entity": "Player", "yaw_deg": 180}))
        .unwrap();
    let mut over = false;
    for _ in 0..30 {
        tick(&mut s);
        if s.live().unwrap().held_back(player).is_none() {
            over = true;
            break;
        }
    }
    assert!(over, "the hold never ended");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Player").get("nav.held").is_none(),
        "{state}"
    );
}

#[test]
fn a_players_character_walking_freely_or_standing_by_choice_is_never_held() {
    let mut s = flat(64.0);
    bystander(&mut s, "Player", [0.0, 0.0]);
    north_wall(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    // Open ground, south: nothing in its way.
    s.run(
        "sim.input",
        &json!({"entity": "Player", "forward": 1, "yaw_deg": 180}),
    )
    .unwrap();
    for _ in 0..60 {
        tick(&mut s);
        assert!(
            s.live().unwrap().held_backs().next().is_none(),
            "walking freely is not held"
        );
    }
    // Six seconds at 1.6 m/s is 9.6 m.
    assert!(
        position(&s, "Player")[2] > 9.5,
        "{:?}",
        position(&s, "Player")
    );
    // Standing still where it is, with the stick at 0: never held.
    s.run("sim.input", &json!({"entity": "Player", "forward": 0}))
        .unwrap();
    for _ in 0..60 {
        tick(&mut s);
        assert!(
            s.live().unwrap().held_backs().next().is_none(),
            "standing by choice is not held"
        );
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Player").get("nav.held").is_none(),
        "{state}"
    );
}
