//! Characters steer towards what moves over the navigation mesh
//! (`docs/design/navigation.md`, *Steering towards what moves* and *Local avoidance*): a
//! behaviour with `path: "nav"` that fights, searches or returns has its way planned by the
//! engine between the ticks and walks it round walls and through gates; characters that steer
//! give way to one another and never walk through each other; a world where nobody steers
//! walks as before.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, snapshot};
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, WalkStyle, World};
use serde_json::{Value, json};

/// The hash of the squad of `tests/walk.rs` (`a_squad_walks_round_a_wall_to_the_far_side`),
/// pinned there: nobody in it steers; the three walk the mesh, so they give way to each
/// other since 2026-12-04 (before, only a character that steers did).
const PINNED_SQUAD: &str = "2deb4505bedfc39d";

/// Two discs of the default character (radius 0.3 m) are never allowed to overlap by more
/// than this, metres.
const TOUCH_EPSILON_M: f64 = 0.01;
/// A character's disc stays this far, at least, from what is not walkable.
const CLEARANCE_M: f64 = 0.25;

/// A session on flat ground of `size_m`, 2 m cells.
fn flat(size_m: f64) -> Session {
    let mut s = Session::new(World::new("steer", 3));
    flat_on(&mut s, size_m);
    s
}

/// The session of `tests/walk.rs` (`flat` there): the same world, name and seed, so its
/// pinned hash can be asked for here.
fn flat_of_walk(size_m: f64) -> Session {
    let mut s = Session::new(World::new("walk", 1));
    flat_on(&mut s, size_m);
    s
}

/// Flat ground of `size_m`, 2 m cells, under `s`.
fn flat_on(s: &mut Session, size_m: f64) {
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": size_m, "cell_m": 2}),
    )
    .unwrap();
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

/// A character at the ground point `at`, facing `yaw_deg`, whose behaviour is `fields` with
/// its `type` (a behaviour of no team that fights nobody unless the fields say so).
fn soldier(s: &mut Session, name: &str, at: [f64; 2], yaw_deg: f64, fields: Value) {
    let mut component = fields;
    if let Some(map) = component.as_object_mut() {
        map.insert("type".to_owned(), json!("behaviour"));
    }
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "at": at,
            "rotation_y_deg": yaw_deg,
            "components": [{"type": "character"}, component],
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

/// Horizontal distance between two characters.
fn apart(s: &Session, a: &str, b: &str) -> f64 {
    let (pa, pb) = (position(s, a), position(s, b));
    let (dx, dz) = (pa[0] - pb[0], pa[2] - pb[2]);
    (dx * dx + dz * dz).sqrt()
}

fn step(s: &mut Session, seconds: u32) {
    s.run("sim.step", &json!({"seconds": seconds})).unwrap();
}

fn tick(s: &mut Session) {
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
}

/// How far a point is from the box of `size` centred on (`x`, `z`) (a box from y = 0).
fn clearance(p: [f64; 3], x: f64, z: f64, size: [f64; 3]) -> f64 {
    let dx = ((p[0] - x).abs() - size[0] / 2.0).max(0.0);
    let dz = ((p[2] - z).abs() - size[2] / 2.0).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

/// Whether `p` is in the opening of a wall along z = 0 (a gate from -`half` to `half` in x):
/// between the wall's faces in z, and clear of both parts in x.
fn in_the_gate(p: [f64; 3], half: f64) -> bool {
    p[2].abs() <= 0.6 && p[0].abs() <= half
}

/// The two parts of [`parapet_with_a_gate`]: (x, z, size).
const PARAPET: [(f64, f64, [f64; 3]); 2] = [
    (-32.0, 0.0, [62.0, 1.2, 1.0]),
    (32.0, 0.0, [62.0, 1.2, 1.0]),
];

/// A parapet along z = 0, 1.2 m high (seen over, not walked through), from rim to rim of the
/// terrain with a gate 2 m wide at the origin: the only way through.
fn parapet_with_a_gate(s: &mut Session) {
    for (i, (x, z, size)) in PARAPET.into_iter().enumerate() {
        wall(s, if i == 0 { "West" } else { "East" }, x, z, size);
    }
}

/// A fighter south of the parapet and its enemy north of it, both east of the gate: the
/// enemy faces away and never moves; the fighter is 5 m from it when it engages. The enemy
/// is seen over the parapet, and the straight line to it slides along the wall westwards,
/// away from the gate.
fn hunter_and_prey(s: &mut Session, path: &str) {
    soldier(
        s,
        "Hunter",
        [20.0, 16.0],
        0.0,
        json!({"team": "red", "path": path, "engage_range_m": 5, "reaction_s": 0.5}),
    );
    soldier(s, "Prey", [16.0, -4.0], 0.0, json!({"team": "blue"}));
}

/// What `gm.overview` says of one character.
fn overview_of(s: &mut Session, name: &str) -> Value {
    let o = s.run("gm.overview", &json!({})).unwrap();
    o["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

/// A character without a team that asks for the mesh, standing at `home`: it fights nobody,
/// and when it hears a shot it turns straight back (`search_s` 0) to where it stands now.
fn walker(s: &mut Session, name: &str, home: [f64; 2]) {
    soldier(s, name, home, 0.0, json!({"path": "nav", "search_s": 0}));
}

/// A launcher nobody carries, off in a corner: its shot sends every character that hears it
/// home.
fn gun(s: &mut Session) {
    s.run(
        "entity.add",
        &json!({
            "name": "Gun",
            "position": [60, 0, -60],
            "components": [{"type": "launcher"}],
        }),
    )
    .unwrap();
}

/// Moves character `name` to the ground point `at` by hand (it keeps its post: where it stood
/// when the simulation started).
fn move_to(s: &mut Session, name: &str, at: [f64; 2]) {
    s.run(
        "entity.set",
        &json!({"id": name, "position": [at[0], 0.0, at[1]]}),
    )
    .unwrap();
}

#[test]
fn a_fighter_whose_target_is_behind_a_wall_goes_through_the_gate() {
    // In a straight line it ends against the parapet, far from the gate.
    let mut s = flat(128.0);
    parapet_with_a_gate(&mut s);
    hunter_and_prey(&mut s, "straight");
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 6);
    let p = position(&s, "Hunter");
    assert!(
        (0.7..0.95).contains(&p[2]) && p[0] > 2.0,
        "stuck against the wall, east of the gate: {p:?}"
    );
    let straight = overview_of(&mut s, "Hunter");
    assert!(straight.get("steer").is_none(), "{straight}");
    // Over the mesh: through the gate, never in the wall's reach, then within range.
    let mut s = flat(128.0);
    parapet_with_a_gate(&mut s);
    hunter_and_prey(&mut s, "nav");
    s.run("sim.start", &json!({})).unwrap();
    let prey = position(&s, "Prey");
    let mut through_the_gate = false;
    let mut in_range = false;
    for _ in 0..20 * 60 {
        tick(&mut s);
        let p = position(&s, "Hunter");
        for (x, z, size) in PARAPET {
            assert!(
                clearance(p, x, z, size) >= CLEARANCE_M,
                "in the wall's reach: {p:?}"
            );
        }
        through_the_gate |= in_the_gate(p, 1.0);
        if far(p, [prey[0], prey[2]]) <= 5.0 {
            in_range = true;
            break;
        }
    }
    assert!(through_the_gate, "it did not go through the gate");
    assert!(in_range, "it never closed on its enemy");
    // The enemy it does not touch: nobody steered into it, and it was never moved.
    assert_eq!(position(&s, "Prey"), prey);
    let hunter = overview_of(&mut s, "Hunter");
    assert_eq!(hunter["state"], "engage", "{hunter}");
    assert!(
        hunter["steer"]["corners"].as_u64().unwrap() >= 3,
        "{hunter}"
    );
    assert!(hunter["steer"]["blocked"].is_null(), "{hunter}");
}

#[test]
fn a_searcher_reaches_the_last_place_it_saw_its_enemy_through_the_gate() {
    let mut s = flat(128.0);
    parapet_with_a_gate(&mut s);
    // A crate north of the parapet, tall enough to hide behind.
    wall(&mut s, "Crate", -3.0, -10.0, [3.0, 3.0, 3.0]);
    // The seeker waits long before it engages: while it sees its enemy it only stands.
    soldier(
        &mut s,
        "Seeker",
        [4.0, 16.0],
        0.0,
        json!({"team": "red", "path": "nav", "engage_range_m": 5, "reaction_s": 30.0}),
    );
    soldier(&mut s, "Target", [-3.0, -4.0], 0.0, json!({"team": "blue"}));
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 1);
    assert_eq!(overview_of(&mut s, "Seeker")["state"], "alert");
    // The enemy steps behind the crate: seen no longer. Where it was last seen is north of
    // the parapet, and the straight line to it runs into the wall west of the gate.
    move_to(&mut s, "Target", [-3.0, -11.3]);
    step(&mut s, 1);
    let seeker = overview_of(&mut s, "Seeker");
    assert_eq!(seeker["state"], "search", "{seeker}");
    let walls: [(f64, f64, [f64; 3]); 3] = [PARAPET[0], PARAPET[1], (-3.0, -10.0, [3.0, 3.0, 3.0])];
    let mut through_the_gate = false;
    let mut arrived = false;
    for _ in 0..15 * 60 {
        tick(&mut s);
        let p = position(&s, "Seeker");
        for (x, z, size) in walls {
            assert!(clearance(p, x, z, size) >= CLEARANCE_M, "in a wall: {p:?}");
        }
        through_the_gate |= in_the_gate(p, 1.0);
        if far(p, [-3.0, -4.0]) <= 1.0 {
            arrived = true;
            break;
        }
    }
    assert!(through_the_gate, "it did not go through the gate");
    assert!(arrived, "it never reached the last place it saw its enemy");
    let seeker = overview_of(&mut s, "Seeker");
    assert_eq!(seeker["state"], "search", "{seeker}");
    assert_eq!(seeker["steer"]["blocked"], Value::Null, "{seeker}");
}

#[test]
fn a_fighter_with_no_way_holds_and_says_why_until_the_wall_goes() {
    let mut s = flat(128.0);
    // A parapet from beyond one rim of the terrain to beyond the other: no way round.
    wall(&mut s, "Wall", 0.0, 0.0, [200.0, 1.2, 1.0]);
    hunter_and_prey(&mut s, "nav");
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 1);
    let holds = position(&s, "Hunter");
    step(&mut s, 5);
    let p = position(&s, "Hunter");
    assert_eq!(p, holds, "it holds where it got to");
    let hunter = overview_of(&mut s, "Hunter");
    assert_eq!(hunter["state"], "engage", "{hunter}");
    let reason = hunter["steer"]["blocked"].as_str().unwrap();
    assert!(reason.contains("not connected"), "{hunter}");
    assert_eq!(hunter["steer"]["corners"], 0, "{hunter}");
    // The parapet stops being solid: the way is planned again, and walked.
    s.run(
        "entity.set_component",
        &json!({"id": "Wall", "component": {"type": "shape", "kind": "box", "size": [200, 1.2, 1], "solid": false}}),
    )
    .unwrap();
    let hunter = overview_of(&mut s, "Hunter");
    assert_eq!(hunter["steer"]["blocked"], Value::Null, "{hunter}");
    let prey = position(&s, "Prey");
    let mut in_range = false;
    for _ in 0..10 * 60 {
        tick(&mut s);
        in_range |= far(position(&s, "Hunter"), [prey[0], prey[2]]) <= 5.0;
    }
    assert!(
        in_range,
        "it never closed on its enemy once there was a way"
    );
}

/// A corridor 3 m wide along x from -15 to 15: two walls.
fn corridor(s: &mut Session) {
    wall(s, "North", 0.0, -2.0, [30.0, 3.0, 1.0]);
    wall(s, "South", 0.0, 2.0, [30.0, 3.0, 1.0]);
}

#[test]
fn two_that_meet_head_on_in_a_corridor_pass_without_overlapping() {
    let mut s = flat(128.0);
    corridor(&mut s);
    walker(&mut s, "West", [-10.0, -0.1]);
    walker(&mut s, "East", [10.0, 0.1]);
    gun(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    // Sent to the far ends of the corridor by hand; a shot sends both home through it.
    move_to(&mut s, "West", [9.0, -0.1]);
    move_to(&mut s, "East", [-9.0, 0.1]);
    s.run("sim.fire", &json!({"entity": "Gun"})).unwrap();
    let (west, east) = (position(&s, "West"), position(&s, "East"));
    assert!(west[0] > east[0]);
    let mut passed = false;
    let mut home_ticks = 0;
    for ticks in 1..=30 * 60 {
        tick(&mut s);
        let (w, e) = (position(&s, "West"), position(&s, "East"));
        assert!(
            apart(&s, "West", "East") >= 0.6 - TOUCH_EPSILON_M,
            "their discs overlap at tick {ticks}: {w:?} {e:?}"
        );
        for p in [w, e] {
            assert!(
                clearance(p, 0.0, -2.0, [30.0, 3.0, 1.0]) >= CLEARANCE_M
                    && clearance(p, 0.0, 2.0, [30.0, 3.0, 1.0]) >= CLEARANCE_M,
                "in a wall: {p:?}"
            );
        }
        passed |= w[0] < e[0];
        if far(w, [-10.0, -0.1]) <= 1.0 && far(e, [10.0, 0.1]) <= 1.0 {
            home_ticks = ticks;
            break;
        }
    }
    assert!(passed, "they never passed each other");
    assert!(home_ticks > 0, "they never got home");
    assert!(home_ticks <= 20 * 60, "home only after {home_ticks} ticks");
    // Home at the next decision.
    tick(&mut s);
    for name in ["West", "East"] {
        assert_eq!(overview_of(&mut s, name)["state"], "idle", "{name} is home");
    }
}

#[test]
fn four_through_one_doorway_all_pass_within_twenty_seconds() {
    let mut s = flat(128.0);
    // A wall along x = 0 with a doorway 2.5 m wide at the origin.
    wall(&mut s, "North", 0.0, -16.375, [1.0, 3.0, 30.25]);
    wall(&mut s, "South", 0.0, 16.375, [1.0, 3.0, 30.25]);
    walker(&mut s, "West 1", [-8.0, -0.6]);
    walker(&mut s, "West 2", [-8.0, 0.6]);
    walker(&mut s, "East 1", [8.0, -0.6]);
    walker(&mut s, "East 2", [8.0, 0.6]);
    gun(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    // Two on each side, all sent home through the doorway at once.
    move_to(&mut s, "West 1", [6.0, -0.4]);
    move_to(&mut s, "West 2", [9.0, -0.4]);
    move_to(&mut s, "East 1", [-6.0, 0.4]);
    move_to(&mut s, "East 2", [-9.0, 0.4]);
    s.run("sim.fire", &json!({"entity": "Gun"})).unwrap();
    let names = ["West 1", "West 2", "East 1", "East 2"];
    let homes: [[f64; 2]; 4] = [[-8.0, -0.6], [-8.0, 0.6], [8.0, -0.6], [8.0, 0.6]];
    let mut crossed = [false; 4];
    let mut home_tick = 0;
    for ticks in 1..=40 * 60 {
        tick(&mut s);
        let p: Vec<[f64; 3]> = names.iter().map(|n| position(&s, n)).collect();
        for i in 0..4 {
            assert!(
                clearance(p[i], 0.0, -16.375, [1.0, 3.0, 30.25]) >= CLEARANCE_M
                    && clearance(p[i], 0.0, 16.375, [1.0, 3.0, 30.25]) >= CLEARANCE_M,
                "{} in a wall: {:?}",
                names[i],
                p[i]
            );
            for j in 0..i {
                let (dx, dz) = (p[i][0] - p[j][0], p[i][2] - p[j][2]);
                let d = (dx * dx + dz * dz).sqrt();
                assert!(
                    d >= 0.6 - TOUCH_EPSILON_M,
                    "{} and {} overlap at tick {ticks}: {:?} {:?}",
                    names[j],
                    names[i],
                    p[j],
                    p[i]
                );
            }
            crossed[i] |= p[i][0].abs() <= 1.0;
        }
        if names
            .iter()
            .zip(homes)
            .all(|(n, h)| far(position(&s, n), h) <= 1.0)
        {
            home_tick = ticks;
            break;
        }
    }
    assert!(
        crossed.iter().all(|&c| c),
        "not all went through the doorway"
    );
    assert!(home_tick > 0, "they never all got home");
    assert!(home_tick <= 20 * 60, "home only after {home_tick} ticks");
}

#[test]
fn the_journal_replays_a_fight_over_the_mesh_to_the_same_hash() {
    let mut s = flat(128.0);
    parapet_with_a_gate(&mut s);
    hunter_and_prey(&mut s, "nav");
    s.run("sim.start", &json!({})).unwrap();
    step(&mut s, 4);
    s.run("sim.step", &json!({"seconds": 6})).unwrap();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    assert_eq!(replay.session.current_world(), s.current_world());
    let steers = |s: &Session| {
        s.clone().run("gm.overview", &json!({})).unwrap()["characters"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["name"].clone(), c.get("steer").cloned()))
            .collect::<Vec<_>>()
    };
    assert_eq!(steers(&replay.session), steers(&s));
    assert!(steers(&s)[0].1.is_some(), "the hunter has a way");
}

#[test]
fn a_squad_that_walks_the_mesh_gives_way_and_nobody_steers() {
    // The squad of tests/walk.rs: three that walk a move over the mesh to one point. Nobody
    // steers; the three give way to each other, so they end apart, and the hash is the one
    // pinned there.
    let mut s = flat_of_walk(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    for (name, z) in [("One", -1.0), ("Two", 0.0), ("Three", 1.0)] {
        soldier(&mut s, name, [-10.0, z], 0.0, json!({}));
    }
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "gm.order",
        &json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0], "path": "nav"}),
    )
    .unwrap();
    step(&mut s, 40);
    step(&mut s, 5);
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["hash"], PINNED_SQUAD, "a squad that walks the mesh");
    for name in ["One", "Two", "Three"] {
        let c = overview_of(&mut s, name);
        assert!(c.get("steer").is_none(), "{name} does not steer: {c}");
    }
}

#[test]
fn nobody_that_does_not_walk_the_mesh_is_moved_by_one_that_does() {
    // Three walk a move in a straight line (not over the mesh) and end against the wall; a
    // fourth walks the mesh to where they stand. They end exactly where they end without it:
    // a character that does not walk the mesh is never moved by one that does, only avoided.
    let run = |fourth: bool| -> Vec<[f64; 3]> {
        let mut s = flat(128.0);
        wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
        for (name, z) in [("One", -1.0), ("Two", 0.0), ("Three", 1.0)] {
            soldier(&mut s, name, [-10.0, z], 0.0, json!({"path": "straight"}));
        }
        if fourth {
            soldier(&mut s, "Four", [10.0, 0.0], 180.0, json!({"path": "nav"}));
        }
        s.run("sim.start", &json!({})).unwrap();
        s.run(
            "gm.order",
            &json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0]}),
        )
        .unwrap();
        if fourth {
            s.run(
                "gm.order",
                &json!({"entity": "Four", "order": "move", "point": [-2, 0], "path": "nav"}),
            )
            .unwrap();
        }
        step(&mut s, 45);
        ["One", "Two", "Three"]
            .iter()
            .map(|name| position(&s, name))
            .collect()
    };
    let alone = run(false);
    assert_eq!(alone, run(true), "the fourth moved one of the three");
    for (i, p) in alone.iter().enumerate() {
        assert!(p[0] < -0.5, "{i} is not against the wall: {p:?}");
    }
}

#[test]
fn any_order_takes_the_path_and_bad_ones_say_what_is_wrong() {
    let mut s = flat(64.0);
    soldier(&mut s, "Guard", [0.0, 0.0], 0.0, json!({}));
    s.run("sim.start", &json!({})).unwrap();
    for order in ["hold", "guard"] {
        let answer = s
            .run(
                "gm.order",
                &json!({"entity": "Guard", "order": order, "path": "nav"}),
            )
            .unwrap();
        assert_eq!(answer["ordered"][0]["path"], "nav", "{answer}");
        assert_eq!(
            s.current_world()
                .entity(id(&s, "Guard"))
                .unwrap()
                .behaviour()
                .unwrap()
                .path,
            WalkStyle::Nav
        );
    }
    let before = snapshot(&s);
    for (order, path) in [("hold", "x"), ("guard", "sideways")] {
        let e = s
            .run(
                "gm.order",
                &json!({"entity": "Guard", "order": order, "path": path}),
            )
            .expect_err("a bad path is refused");
        assert!(e.to_string().contains("`path` must be one of"), "{e}");
    }
    assert_eq!(snapshot(&s), before);
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "Guard", "order": "hold", "route": [[4, 4]]}),
        &["`route` is for the order patrol, not hold"],
    );
}
