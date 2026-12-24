//! Characters walk the navigation mesh (`docs/design/navigation.md`): `gm.order {path: "nav"}`
//! plans the route over the mesh and the simulation follows its corners. A squad walks round a
//! wall, a patrol goes through a gate, two patrols walk round a wall sunk into the ground, a
//! closed courtyard holds the character and the order and `gm.overview` say why, a wall
//! dropped on a route replans it, and the journal replays it all to the same hash.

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
use gamecraft_math::Portable;
use gamecraft_sim::Walk;
use gamecraft_sim::climb::Climb;
use gamecraft_world::{EntityId, WalkStyle, World};
use serde_json::{Value, json};

/// The state hash at the end of `a_squad_walks_round_a_wall_to_the_far_side`: the walk, the
/// wall, the three giving way to each other on the way and the simulation are the same on
/// every platform. Moved on 2026-12-04 with the avoidance for patrols (before, the three
/// walked through each other).
const PINNED_SQUAD: &str = "2deb4505bedfc39d";

/// A session on flat ground of `size_m`, 2 m cells.
fn flat(size_m: f64) -> Session {
    let mut s = Session::new(World::new("walk", 1));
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

fn step(s: &mut Session, seconds: u32) {
    s.run("sim.step", &json!({"seconds": seconds})).unwrap();
}

/// How far a point is from the wall of `size` centred on (`x`, `z`) (a box from y = 0).
fn clearance(p: [f64; 3], x: f64, z: f64, size: [f64; 3]) -> f64 {
    let dx = ((p[0] - x).abs() - size[0] / 2.0).max(0.0);
    let dz = ((p[2] - z).abs() - size[2] / 2.0).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

fn walk_of(s: &Session, name: &str) -> Walk {
    s.live().unwrap().walk(id(s, name)).unwrap().clone()
}

/// A closed courtyard of 20 m around the origin: four walls.
fn courtyard(s: &mut Session) {
    wall(s, "North", 0.0, -10.0, [21.0, 3.0, 1.0]);
    wall(s, "South", 0.0, 10.0, [21.0, 3.0, 1.0]);
    wall(s, "West", -10.0, 0.0, [1.0, 3.0, 20.0]);
    wall(s, "East", 10.0, 0.0, [1.0, 3.0, 20.0]);
}

/// A wall from z = -10 to 20 at x = 0, a squad of three 10 m west of it and the order to its
/// far side, `path` as given.
fn squad(path: Option<&str>) -> (Session, Value) {
    let mut s = flat(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    for (name, z) in [("One", -1.0), ("Two", 0.0), ("Three", 1.0)] {
        soldier(&mut s, name, [-10.0, z]);
    }
    s.run("sim.start", &json!({})).unwrap();
    let mut params = json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0]});
    if let Some(path) = path {
        params["path"] = json!(path);
    }
    let answer = s.run("gm.order", &params).unwrap();
    (s, answer)
}

const SQUAD: [&str; 3] = ["One", "Two", "Three"];

#[test]
fn a_squad_walks_round_a_wall_to_the_far_side() {
    // As before: in a straight line they end against the wall.
    let (mut s, answer) = squad(None);
    assert!(answer["ordered"][0].get("walk").is_none(), "{answer}");
    assert_eq!(answer["ordered"][0]["path"], "straight", "{answer}");
    step(&mut s, 20);
    for name in SQUAD {
        let p = position(&s, name);
        assert!(
            (-1.0..-0.5).contains(&p[0]),
            "{name} is stuck against the wall: {p:?}"
        );
    }
    // Over the mesh: round the wall, and to the point.
    let (mut s, answer) = squad(Some("nav"));
    let ordered = answer["ordered"].as_array().unwrap();
    assert_eq!(ordered.len(), 3);
    for o in ordered {
        assert_eq!(o["path"], "nav", "{o}");
        assert_eq!(o["walk"]["ok"], true, "{o}");
        assert!(o["walk"]["corners"].as_u64().unwrap() >= 3, "{o}");
        assert!(o["walk"]["length_m"].as_f64().unwrap() > 28.0, "{o}");
        assert_eq!(o["walk"]["stretches"], 1, "a move has one stretch: {o}");
    }
    let mut round_the_south_end = false;
    for _ in 0..40 {
        step(&mut s, 1);
        for name in SQUAD {
            let p = position(&s, name);
            assert!(
                clearance(p, 0.0, 5.0, [1.0, 3.0, 30.0]) >= 0.25,
                "{name} is in the wall's reach: {p:?}"
            );
            round_the_south_end |= p[2] < -10.0;
        }
    }
    assert!(round_the_south_end, "the short way is round the south end");
    // All three were sent to one point. The first walks up to it; the others give way to it
    // (they walk the mesh), cannot come closer than their discs allow, and count the point as
    // reached within a metre of the way's end, a little further from the point itself.
    let mut distances: Vec<f64> = Vec::new();
    for name in SQUAD {
        let d = far(position(&s, name), [10.0, 0.0]);
        assert!(d <= 1.2, "{name} did not arrive: {:?}", position(&s, name));
        distances.push(d);
    }
    assert!(
        distances[0] <= 0.5,
        "the first is at the point: {distances:?}"
    );
    // There, they stay, apart: the walk is over.
    step(&mut s, 5);
    for name in SQUAD {
        assert!(far(position(&s, name), [10.0, 0.0]) <= 1.2, "{name}");
        assert_eq!(walk_of(&s, name).target(), None);
    }
    for (i, a) in SQUAD.iter().enumerate() {
        for b in &SQUAD[i + 1..] {
            let (pa, pb) = (position(&s, a), position(&s, b));
            let (dx, dz) = (pa[0] - pb[0], pa[2] - pb[2]);
            let apart = (dx * dx + dz * dz).sqrt();
            assert!(apart >= 0.6 - 0.01, "{a} and {b} overlap: {pa:?} {pb:?}");
        }
    }
    let o = s.run("gm.overview", &json!({})).unwrap();
    let one = o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "One")
        .unwrap();
    assert_eq!(one["state"], "patrol", "{one}");
    assert_eq!(one["walk"]["to"], 0, "{one}");
    assert_eq!(
        one["walk"]["corner"], one["walk"]["corners"],
        "past its last corner: {one}"
    );
    assert!(one["walk"]["corners"].as_u64().unwrap() >= 3, "{one}");
    assert_eq!(one["walk"]["stretches"], 1, "{one}");
    assert_eq!(one["walk"]["blocked"], Value::Null, "{one}");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["hash"], PINNED_SQUAD);
}

#[test]
fn a_patrol_walks_through_a_gate() {
    let mut s = flat(80.0);
    // A wall along x = 0 with a 4 m gate at z = 0. The straight line from [-10, 10] to
    // [10, 10] runs into it; the way over the mesh goes through the gate.
    wall(&mut s, "North", 0.0, 16.0, [1.0, 3.0, 28.0]);
    wall(&mut s, "South", 0.0, -16.0, [1.0, 3.0, 28.0]);
    soldier(&mut s, "Scout", [-10.0, 10.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "patrol", "route": [[-10, 10], [10, 10]], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], true, "{answer}");
    assert_eq!(
        walk["stretches"], 3,
        "the lead and the two ways of the lap: {answer}"
    );
    assert!(walk["corners"].as_u64().unwrap() >= 6, "{answer}");
    // Where it comes, at each second: through the gate, to the far point, back through the
    // gate, home, and out again (home itself was left within the first second).
    let mut seen: Vec<char> = Vec::new();
    for _ in 0..120 {
        step(&mut s, 1);
        let p = position(&s, "Scout");
        let mut push = |side: char| {
            if seen.last() != Some(&side) {
                seen.push(side);
            }
        };
        if p[0] > -0.5 && p[0] < 0.5 {
            assert!(p[2].abs() <= 2.0, "through the wall: {p:?}");
            push('G');
        }
        if far(p, [10.0, 10.0]) <= 1.0 {
            push('E');
        }
        if far(p, [-10.0, 10.0]) <= 1.0 {
            push('W');
        }
        if seen.len() >= 5 {
            break;
        }
    }
    assert_eq!(seen, vec!['G', 'E', 'G', 'W', 'G'], "{seen:?}");
    let scout = walk_of(&s, "Scout");
    assert_eq!(scout.stretches().len(), 3);
    assert_eq!(scout.point(), 1, "out again, heading for the far point");
}

/// The state hash at the end of `a_patrol_walks_round_a_wall_sunk_into_the_ground`: the two
/// walks, the wall, the two patrols giving way where they pass each other and the simulation
/// are the same on every platform. Moved on 2026-12-04 with the avoidance for patrols.
const PINNED_SUNK: &str = "3dd5bac8fd039b14";

/// A solid box of `size` with its base at y = `y`, centred on (`x`, `z`).
fn wall_at(s: &mut Session, name: &str, x: f64, y: f64, z: f64, size: [f64; 3]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": [x, y, z],
            "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
        }),
    )
    .unwrap();
}

#[test]
fn a_patrol_walks_round_a_wall_sunk_into_the_ground() {
    // A wall across the patrol's way, from z = -10 to 20 at x = 0, its base 5 cm under the
    // ground: as a wall laid out along a slope is at its upper end. The simulation holds a
    // character back with it. Until 2026-11-29 the mesh gave the ground under it room: on a
    // large map the way of one of two patrols was planned through such a wall, and the patrol,
    // pushed back by the solid every tick, stood still for good with nothing to say
    // (`blocked: null`). Two patrols, each the other way: both go round the wall's south end.
    let mut s = flat(128.0);
    wall_at(&mut s, "Wall", 0.0, -0.05, 5.0, [1.0, 3.05, 30.0]);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    soldier(&mut s, "Mate", [10.0, -2.0]);
    s.run("sim.start", &json!({})).unwrap();
    let routes = [
        ("Scout", json!([[-10, 0], [10, 0]])),
        ("Mate", json!([[10, -2], [-10, -2]])),
    ];
    for (name, route) in &routes {
        let answer = s
            .run(
                "gm.order",
                &json!({"entity": name, "order": "patrol", "route": route, "path": "nav"}),
            )
            .unwrap();
        let walk = &answer["ordered"][0]["walk"];
        assert_eq!(walk["ok"], true, "{answer}");
        assert!(
            walk["corners"].as_u64().unwrap() >= 3,
            "the way leads round the wall, not through it: {answer}"
        );
        assert!(walk["length_m"].as_f64().unwrap() > 28.0, "{answer}");
    }
    // Each reaches the far point of its route and comes home, never in the wall's reach (the
    // faster one may be out again by then).
    let way = [
        ("Scout", [-10.0, 0.0], [10.0, 0.0]),
        ("Mate", [10.0, -2.0], [-10.0, -2.0]),
    ];
    let mut seen: [Vec<char>; 2] = [Vec::new(), Vec::new()];
    for _ in 0..120 {
        step(&mut s, 1);
        for (i, (name, home, point)) in way.iter().enumerate() {
            let p = position(&s, name);
            if seen[i].len() >= 2 {
                continue;
            }
            assert!(
                clearance(p, 0.0, 5.0, [1.0, 3.05, 30.0]) >= 0.25,
                "{name} is in the wall's reach: {p:?}"
            );
            if seen[i].last() != Some(&'E') && far(p, *point) <= 1.0 {
                seen[i].push('E');
            } else if seen[i].last() == Some(&'E') && far(p, *home) <= 1.0 {
                seen[i].push('W');
            }
        }
        if seen.iter().all(|v| v.len() >= 2) {
            break;
        }
    }
    assert_eq!(seen, [vec!['E', 'W'], vec!['E', 'W']]);
    let o = s.run("gm.overview", &json!({})).unwrap();
    for (name, _) in &routes {
        let c = o["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == *name)
            .unwrap();
        assert_eq!(c["state"], "patrol", "{c}");
        assert_eq!(c["walk"]["blocked"], Value::Null, "{c}");
        assert!(
            walk_of(&s, name).target().is_some(),
            "{name} still has a way to go"
        );
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["hash"], PINNED_SUNK);
}

#[test]
fn no_path_into_a_closed_courtyard_says_so_and_the_character_holds() {
    let mut s = flat(80.0);
    courtyard(&mut s);
    soldier(&mut s, "Scout", [-25.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0, 0], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], false, "{answer}");
    let reason = walk["reason"].as_str().unwrap();
    assert!(reason.contains("not connected"), "{answer}");
    let before = position(&s, "Scout");
    step(&mut s, 5);
    assert_eq!(position(&s, "Scout"), before, "it holds where it stands");
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout = o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .unwrap();
    assert_eq!(scout["state"], "patrol", "{scout}");
    assert_eq!(scout["walk"]["blocked"], reason, "{scout}");
    assert_eq!(scout["walk"]["corners"], 0, "{scout}");
    assert_eq!(walk_of(&s, "Scout").blocked(), Some(reason));
    // The west wall stops being solid in the running world: the way is planned again, and
    // walked.
    s.run(
        "entity.set_component",
        &json!({"id": "West", "component": {"type": "shape", "kind": "box", "size": [1, 3, 20], "solid": false}}),
    )
    .unwrap();
    let again = walk_of(&s, "Scout");
    assert_eq!(again.blocked(), None, "planned again: {again:?}");
    assert!(again.corner_count() >= 2);
    step(&mut s, 30);
    let p = position(&s, "Scout");
    assert!(far(p, [0.0, 0.0]) <= 1.0, "inside at last: {p:?}");
}

#[test]
fn a_route_is_planned_again_when_a_wall_is_dropped_on_it() {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["corners"], 2, "open ground: a straight way, {answer}");
    assert!(
        (walk["length_m"].as_f64().unwrap() - 20.0).abs() < 1e-9,
        "{answer}"
    );
    step(&mut s, 3);
    let p = position(&s, "Scout");
    assert!((-5.5..-5.0).contains(&p[0]), "{p:?}");
    let before = walk_of(&s, "Scout");
    assert_eq!(before.remaining().len(), 1, "the last corner: {before:?}");
    // A wall on the way, 4 m ahead of the scout.
    wall(&mut s, "Wall", 0.0, 0.0, [1.0, 3.0, 30.0]);
    let after = walk_of(&s, "Scout");
    assert_ne!(after, before, "planned again from where it stands");
    assert!(after.corner_count() >= 3, "{after:?}");
    let first = after.remaining()[0];
    assert!(
        far(p, first) < 0.2,
        "the way starts where it stands: {first:?}"
    );
    assert!(after.length_m() > 30.0, "round the south end: {after:?}");
    for _ in 0..60 {
        step(&mut s, 1);
        let p = position(&s, "Scout");
        assert!(
            clearance(p, 0.0, 0.0, [1.0, 3.0, 30.0]) >= 0.25,
            "in the wall's reach: {p:?}"
        );
    }
    let p = position(&s, "Scout");
    assert!(
        far(p, [10.0, 0.0]) <= 1.0,
        "arrived round the new wall: {p:?}"
    );
    // An edit that touches no tile of the walk leaves it as it is.
    let arrived = walk_of(&s, "Scout");
    wall(&mut s, "Far away", 50.0, 50.0, [1.0, 3.0, 10.0]);
    assert_eq!(walk_of(&s, "Scout"), arrived);
    // Another order plans again: back round the wall to where it came from.
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [-10, 0], "path": "nav"}),
        )
        .unwrap();
    assert!(
        answer["ordered"][0]["walk"]["corners"].as_u64().unwrap() >= 3,
        "round the wall again: {answer}"
    );
    step(&mut s, 40);
    let p = position(&s, "Scout");
    assert!(
        far(p, [-10.0, 0.0]) <= 1.0,
        "back where it came from: {p:?}"
    );
}

#[test]
fn the_journal_replays_a_walk_to_the_same_hash() {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
    )
    .unwrap();
    step(&mut s, 3);
    wall(&mut s, "Wall", 0.0, 0.0, [1.0, 3.0, 30.0]);
    step(&mut s, 40);
    s.run("gm.order", &json!({"entity": "Scout", "order": "patrol", "route": [[10, 0], [10, 20], [-10, 0]], "path": "nav"}))
        .unwrap();
    step(&mut s, 60);
    let journal = s.journal().expect("a journal while playing");
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "gm.order",
            "sim.step",
            "entity.add",
            "sim.step",
            "gm.order",
            "sim.step"
        ]
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(replay.session.current_world(), s.current_world());
    let walks = replay.session.live().unwrap().walks().count();
    assert_eq!(walks, 1);
    assert_eq!(
        replay.session.live().unwrap().walks().next().unwrap().1,
        s.live().unwrap().walks().next().unwrap().1
    );
}

/// A patrol resumed from a save plans its walk again at the next edit, as the uninterrupted
/// play does: the replay's navigation slot comes along with its simulation.
#[test]
fn a_patrol_resumed_from_a_save_replans_its_walk_at_the_next_edit() {
    let mut s = flat(128.0);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    // A crate off the route, in the tile the rest of the way crosses (z = -0.125 lies in the
    // tile row -1): gone, it marks that tile stale.
    wall(&mut s, "Crate", 5.0, -6.0, [1.0, 1.0, 1.0]);
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": "Scout", "order": "patrol", "route": [[-10, 0], [10, 0]], "path": "nav"}),
    )
    .unwrap();
    step(&mut s, 30);
    let planned = walk_of(&s, "Scout");
    let save = s.run("sim.save", &json!({})).unwrap();
    let mut resumed = Session::new(World::new("resumed", 0));
    resumed.run("sim.load", &json!({"save": save})).unwrap();
    assert_eq!(walk_of(&resumed, "Scout"), planned);
    s.run("entity.remove", &json!({"id": "Crate"})).unwrap();
    resumed
        .run("entity.remove", &json!({"id": "Crate"}))
        .unwrap();
    // An entity gone marks the tiles where it stood stale, and a walk over a stale tile of
    // the rest of its way is planned again from where the character stands.
    assert_ne!(walk_of(&s, "Scout"), planned);
    assert_eq!(walk_of(&resumed, "Scout"), walk_of(&s, "Scout"));
    for _ in 0..120 {
        let expected = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        let actual = resumed.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(expected["hash"], actual["hash"]);
    }
}

#[test]
fn an_order_given_before_the_start_is_walked_when_the_simulation_starts() {
    let mut s = flat(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
        )
        .unwrap();
    let scout = &answer["ordered"][0];
    assert_eq!(scout["path"], "nav");
    assert!(
        scout.get("walk").is_none(),
        "planned when the simulation starts: {answer}"
    );
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"path\": \"nav\""), "{text}");
    assert_eq!(
        s.document()
            .entity(id(&s, "Scout"))
            .unwrap()
            .behaviour()
            .unwrap()
            .path,
        WalkStyle::Nav
    );
    // One step back takes the order back.
    s.undo().unwrap();
    assert!(!s.document().to_json().unwrap().contains("\"path\""));
    s.redo().unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let walk = walk_of(&s, "Scout");
    assert!(walk.corner_count() >= 3, "{walk:?}");
    step(&mut s, 40);
    let p = position(&s, "Scout");
    assert!(far(p, [10.0, 0.0]) <= 1.0, "{p:?}");
}

#[test]
fn without_terrain_the_order_walks_straight_and_says_so() {
    let mut s = Session::new(World::new("empty", 1));
    s.run(
        "entity.add",
        &json!({"name": "Scout", "position": [0, 0, 0], "components": [
            {"type": "character"}, {"type": "behaviour"}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["straight"], true, "{answer}");
    assert!(
        walk["reason"].as_str().unwrap().contains("no terrain"),
        "{answer}"
    );
    assert!(s.live().unwrap().walk(id(&s, "Scout")).is_none());
    step(&mut s, 3);
    assert!(position(&s, "Scout")[0] > 1.0, "it walks straight");
}

#[test]
fn a_patrol_that_stops_patrolling_loses_its_walk_and_gets_it_back() {
    let mut s = flat(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    soldier(&mut s, "Scout", [-10.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": "Scout", "order": "patrol", "route": [[-10, 0], [10, 0]], "path": "nav"}),
    )
    .unwrap();
    assert!(walk_of(&s, "Scout").corner_count() >= 3);
    // Hold: no route to walk.
    s.run("gm.order", &json!({"entity": "Scout", "order": "hold"}))
        .unwrap();
    assert!(s.live().unwrap().walk(id(&s, "Scout")).is_none());
    let p = position(&s, "Scout");
    step(&mut s, 2);
    assert_eq!(position(&s, "Scout"), p, "it holds");
    // Patrol again, the route it has: the style stayed, the way is planned again.
    s.run("gm.order", &json!({"entity": "Scout", "order": "patrol"}))
        .unwrap();
    let o = s.run("gm.overview", &json!({})).unwrap();
    let scout = o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .unwrap();
    assert!(scout["walk"]["stretches"].as_u64().unwrap() >= 3, "{scout}");
    assert!(scout["walk"]["blocked"].is_null(), "{scout}");
    let mut there = false;
    for _ in 0..60 {
        step(&mut s, 1);
        there |= far(position(&s, "Scout"), [10.0, 0.0]) <= 1.0;
    }
    assert!(there, "it walks round the wall to the far point again");
}

#[test]
fn bad_parameters_name_what_is_wrong() {
    let mut s = flat(64.0);
    soldier(&mut s, "Scout", [0.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "Scout", "order": "move", "point": [10, 0], "path": "x"}),
        &["`path` must be one of \"straight\", \"nav\", got \"x\""],
    );
    // `path` is for every order (a guard that fights steers too: tests/steer.rs); a route
    // is for a patrol, and a point for a move.
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "Scout", "order": "hold", "route": [[10, 0]], "path": "nav"}),
        &["`route` is for the order patrol, not hold"],
    );
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "Scout", "order": "guard", "point": [10, 0], "path": "nav"}),
        &["`point` is for the order move, not guard"],
    );
    // Nothing changed.
    assert_eq!(
        s.current_world()
            .entity(id(&s, "Scout"))
            .unwrap()
            .behaviour()
            .unwrap()
            .path,
        WalkStyle::Straight
    );
}

#[test]
fn a_move_over_the_mesh_jumps_down_a_ledge() {
    let mut s = flat(80.0);
    // A platform 1.5 m high: the character starts on top of it, the point is on the ground
    // north of it. The way over the mesh jumps off the ledge.
    wall_at(&mut s, "Platform", 0.0, 0.0, 5.5, [4.0, 1.5, 5.0]);
    s.run(
        "entity.add",
        &json!({
            "name": "Scout",
            "position": [0, 1.5, 5.5],
            "components": [{"type": "character"}, {"type": "behaviour"}],
        }),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0, -4], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], true, "{answer}");
    assert_eq!(walk["links"], 1, "{answer}");
    let scout = walk_of(&s, "Scout");
    assert_eq!(scout.link_count(), 1);
    assert_eq!(
        scout.stretches()[0].link_kinds(),
        vec![gamecraft_world::LinkKind::Drop]
    );
    let mut fell = false;
    let mut crossed = false;
    let mut seen_overview = false;
    for _ in 0..60 {
        step(&mut s, 1);
        let p = position(&s, "Scout");
        if p[1] > 0.05 && p[1] < 1.45 {
            fell = true;
            let scout = walk_of(&s, "Scout");
            assert_eq!(
                scout.crossing().map(|c| c.corner),
                Some(1),
                "the walk says it is over the link"
            );
            // So does the overview.
            let overview = s
                .run("gm.overview", &json!({"near": [0, 5.5], "radius_m": 30}))
                .unwrap();
            let entry = overview["characters"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["name"] == "Scout")
                .unwrap();
            assert_eq!(entry["walk"]["links"], 1, "{overview}");
            assert_eq!(entry["walk"]["crossing"], 1, "{overview}");
            seen_overview = true;
        }
        assert!(p[1] >= 0.0, "never below the ground: {p:?}");
        if fell && walk_of(&s, "Scout").crossing().is_none() {
            crossed = true;
        }
    }
    assert!(fell && crossed && seen_overview, "it jumped off the ledge");
    let p = position(&s, "Scout");
    assert!(
        p[1] == 0.0 && far(p, [0.0, -4.0]) <= 1.0,
        "at the point: {p:?}"
    );
    assert!(walk_of(&s, "Scout").blocked().is_none());
}

#[test]
fn a_patrol_jumps_down_a_ledge_and_climbs_back_up_a_ladder() {
    let mut s = flat(80.0);
    wall_at(&mut s, "Platform", 0.0, 0.0, 5.5, [4.0, 1.5, 5.0]);
    // A ladder from the ground east of the platform onto its top.
    s.run(
        "entity.add",
        &json!({
            "name": "Ladder",
            "position": [0, 0, 0],
            "components": [{"type": "nav_link", "kind": "ladder", "from": [2.5, 0, 5.5], "to": [1, 1.5, 5.5]}],
        }),
    )
    .unwrap();
    // A character on the platform that drops (the default 2 m) and climbs.
    s.run(
        "entity.add",
        &json!({
            "name": "Scout",
            "position": [0, 1.5, 5.5],
            "components": [
                {"type": "character", "can": ["drop", "ladder"]},
                {"type": "behaviour"}
            ],
        }),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "patrol", "route": [[0, 5.5], [0, -4]], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], true, "{answer}");
    // Down the ledge (cheaper than the ladder), back up the ladder: two links.
    assert_eq!(walk["links"], 2, "{answer}");
    let scout = walk_of(&s, "Scout");
    assert_eq!(
        scout.stretches()[1].link_kinds(),
        vec![gamecraft_world::LinkKind::Drop],
        "down"
    );
    assert_eq!(
        scout.stretches()[2].link_kinds(),
        vec![gamecraft_world::LinkKind::Ladder],
        "up"
    );
    // One lap: off the ledge, to the point, back to the ladder, up it (climbing, with a wait
    // at the top), and home on the platform. The lap is sampled every second, but the climb by
    // the tick: its wait at the top lasts half a second, which a sample a second apart misses
    // or sees by the phase of the walk alone (until 2026-12-05 it saw it, with the longer way
    // to the ladder the path search took before it crossed each portal where the walk comes
    // nearest to it).
    let mut fell = false;
    let mut climbed = false;
    let mut waited = false;
    let mut home = false;
    let mut point = false;
    let mut orders: Vec<char> = Vec::new();
    let push = |orders: &mut Vec<char>, what: char| {
        if orders.last() != Some(&what) {
            orders.push(what);
        }
    };
    let scout = id(&s, "Scout");
    for _ in 0..240 {
        step(&mut s, 1);
        let p = position(&s, "Scout");
        let body = s.live().unwrap().body(scout).unwrap();
        if p[1] > 0.05 && p[1] < 1.45 && body.climbing.is_none() {
            fell = true;
            push(&mut orders, 'D');
        }
        if body.climbing.is_some() {
            climbed = true;
            let mut ticks = 0_u32;
            let mut wait: Option<Climb> = None;
            loop {
                let climbing = s.live().unwrap().body(scout).unwrap().climbing;
                let Some(climb) = climbing else {
                    break;
                };
                if climb.at_top() && wait.is_none() {
                    wait = Some(climb);
                }
                s.run("sim.step", &json!({"ticks": 1})).unwrap();
                ticks += 1;
                assert!(ticks < 600, "the climb does not end: {climb:?}");
            }
            let wait = wait.expect("the climb waits at the top: half a second, 30 ticks");
            assert!(wait.top_ticks > 0, "{wait:?}");
            waited = true;
            push(&mut orders, 'L');
        }
        // The patrol turns at the route point within a metre of it, sampled every second.
        if far(p, [0.0, -4.0]) <= 1.4 {
            point = true;
            push(&mut orders, 'P');
        }
        // Home: on the top, off the ladder, past the link.
        if fell
            && point
            && p[1] == 1.5
            && far(p, [0.0, 5.5]) <= 1.0
            && s.live().unwrap().body(scout).unwrap().climbing.is_none()
            && walk_of(&s, "Scout").crossing().is_none()
        {
            home = true;
            push(&mut orders, 'H');
        }
        if home {
            break;
        }
    }
    assert!(fell && climbed && waited && point && home, "{orders:?}");
    assert_eq!(orders, vec!['D', 'P', 'L', 'H'], "{orders:?}");
    let p = position(&s, "Scout");
    assert!(p[1] == 1.5, "back on the platform: {p:?}");
    let scout = walk_of(&s, "Scout");
    assert!(scout.crossing().is_none());
    assert!(
        scout.blocked().is_none(),
        "{}",
        scout.blocked().unwrap_or("")
    );
}

#[test]
fn a_soldier_walks_up_a_ramp_of_a_trimesh_model_to_the_deck() {
    // A model with the `trimesh` collider: a ramp of 20 degrees, within the character's 45,
    // 2 m wide, rising 1.2 m onto a deck with a wall round it, open only where the ramp lands.
    // Nobody fits under a deck that low, so the order's point, given as `x, z`, is the deck.
    // The mesh plans the way over the ramp (until 2026-12-21 it was a block, and the deck had
    // no way onto it) and the simulation walks it: up the ramp's own triangles, onto the deck,
    // to the point.
    let mut s = flat(64.0);
    let rise = 1.2;
    let run = common::add_dock_rise(&mut s, 20.0, rise, [0.0; 3]);
    soldier(&mut s, "Scout", [2.5, -2.5]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0, run + 2.0], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], true, "{answer}");
    // Walking all the way: no jump down in the way, as the walk says.
    assert_eq!(walk["links"], 0, "{walk}");
    let k = gamecraft_math::deg_to_rad(20.0).ptan();
    // Where it stands after every second: on the ramp it is on the plane of its triangles,
    // inside their width; it gets there, and arrives on the deck.
    let mut on_ramp = 0;
    for _ in 0..40 {
        step(&mut s, 1);
        let p = position(&s, "Scout");
        if p[2] > 0.5 && p[2] < run - 0.5 {
            assert!((p[1] - p[2] * k).abs() < 0.1, "off the ramp's plane: {p:?}");
            assert!(p[0].abs() <= 1.0 + 1e-3, "off the ramp's width: {p:?}");
            on_ramp += 1;
        }
        if far(p, [0.0, run + 2.0]) <= 1.0 {
            break;
        }
    }
    assert!(on_ramp >= 1, "it never stood on the ramp");
    let p = position(&s, "Scout");
    assert!(far(p, [0.0, run + 2.0]) <= 1.2, "it did not arrive: {p:?}");
    assert!((p[1] - rise).abs() < 0.05, "not on the deck: {p:?}");
    assert!(walk_of(&s, "Scout").blocked().is_none());
    // The same dock with a ramp of 60 degrees, over the character's 45: the ramp is a block
    // and there is no way onto the deck. The order says why and the scout holds where it
    // stands.
    let mut s = flat(64.0);
    let run = common::add_dock_rise(&mut s, 60.0, rise, [0.0; 3]);
    soldier(&mut s, "Scout", [2.5, -2.5]);
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0, run + 2.0], "path": "nav"}),
        )
        .unwrap();
    let walk = &answer["ordered"][0]["walk"];
    assert_eq!(walk["ok"], false, "{answer}");
    let reason = walk["reason"].as_str().unwrap();
    assert!(reason.contains("not connected"), "{answer}");
    let before = position(&s, "Scout");
    step(&mut s, 5);
    assert_eq!(position(&s, "Scout"), before, "it holds where it stands");
    assert_eq!(walk_of(&s, "Scout").blocked(), Some(reason));
}
