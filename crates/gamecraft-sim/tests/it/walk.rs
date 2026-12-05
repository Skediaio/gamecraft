//! A route of corners handed to a behaviour (`gamecraft_sim::walk`): the patrol follows it
//! corner after corner, the lap starts again, a blocked stretch holds the character, a move
//! that arrived is over, the walk belongs to its route, and it is in the state hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle, walk};
use gamecraft_sim::{Face, Input, MAX_WALK_CORNERS, Sim, SimError, Stretch, Walk};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, ShapeKind, VarValue,
    WalkStyle, World,
};

/// A flat world with a character at the origin that patrols `route` over the mesh.
fn patrolling(route: &[[f64; 2]]) -> (Sim, EntityId) {
    let mut world = flat_world(0.0);
    let id = add_character(&mut world, [0.0, 0.0, 0.0]);
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            mode: BehaviourMode::Patrol,
            route: route.to_vec(),
            path: WalkStyle::Nav,
            ..Behaviour::default()
        }));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    (sim, id)
}

fn stretch(to: usize, corners: &[[f64; 2]]) -> Stretch {
    Stretch {
        to,
        corners: corners.to_vec(),
        kinds: Vec::new(),
        blocked: None,
    }
}

fn blocked(to: usize, reason: &str) -> Stretch {
    Stretch {
        to,
        corners: Vec::new(),
        kinds: Vec::new(),
        blocked: Some(reason.to_owned()),
    }
}

fn horizontal(a: [f64; 3], b: [f64; 2]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[1]);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn a_patrol_follows_the_corners_and_the_lap_starts_again() {
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    sim.set_walk(
        id,
        vec![
            stretch(0, &[[0.0, 0.0], [0.0, 0.0]]),
            stretch(1, &[[0.0, 0.0], [3.0, 3.0], [6.0, 0.0]]),
            stretch(0, &[[6.0, 0.0], [3.0, -3.0], [0.0, 0.0]]),
        ],
    )
    .unwrap();
    assert_eq!(sim.walks().count(), 1);
    // The sides the character comes near, in order: home (where it stands), north, east,
    // south, home, and the lap again.
    let mut seen: Vec<char> = Vec::new();
    for _ in 0..3000 {
        sim.step(1);
        let p = pos(&sim, id);
        assert!(p[1].abs() < 1e-9, "on the ground: {p:?}");
        for (side, at) in [
            ('N', [3.0, 3.0]),
            ('E', [6.0, 0.0]),
            ('S', [3.0, -3.0]),
            ('W', [0.0, 0.0]),
        ] {
            if horizontal(p, at) <= 1.0 && seen.last() != Some(&side) {
                seen.push(side);
            }
        }
        if seen.len() >= 8 {
            break;
        }
    }
    assert_eq!(
        seen,
        vec!['W', 'N', 'E', 'S', 'W', 'N', 'E', 'S'],
        "{seen:?}"
    );
    assert_eq!(sim.walk(id).unwrap().current().to, 0, "on the lap again");
    assert_eq!(
        sim.brain(id).unwrap().waypoint,
        sim.walk(id).unwrap().point()
    );
}

#[test]
fn a_blocked_stretch_holds_the_character_where_it_gets() {
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    sim.set_walk(
        id,
        vec![stretch(0, &[[0.0, 0.0]]), blocked(1, "there is no way")],
    )
    .unwrap();
    assert_eq!(sim.walk(id).unwrap().blocked(), None);
    // The tick before the walk took one step towards the second point: it holds right there.
    let before = pos(&sim, id);
    for _ in 0..300 {
        sim.step(1);
        assert_eq!(pos(&sim, id), before, "it holds where it got to");
    }
    assert_eq!(sim.walk(id).unwrap().blocked(), Some("there is no way"));
    assert_eq!(sim.brain(id).unwrap().waypoint, 1);
    assert!(sim.walk(id).unwrap().blocked_ahead());
    assert_eq!(sim.walk(id).unwrap().target(), None);
}

#[test]
fn a_move_that_arrived_is_over() {
    let (mut sim, id) = patrolling(&[[6.0, 0.0]]);
    sim.set_walk(id, vec![stretch(0, &[[0.0, 0.0], [6.0, 0.0]])])
        .unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    let p = pos(&sim, id);
    assert!(horizontal(p, [6.0, 0.0]) <= 1.0, "{p:?}");
    assert_eq!(sim.walk(id).unwrap().target(), None, "the walk is over");
    let walk = sim.walk(id).unwrap();
    assert!((walk.length_m() - 6.0).abs() < 1e-9);
    assert_eq!(walk.corner_count(), 2);
    assert_eq!(walk.remaining(), Vec::<[f64; 2]>::new());
}

#[test]
fn a_walk_belongs_to_its_route_and_is_checked() {
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    let e = sim
        .set_walk(id, vec![stretch(2, &[[0.0, 0.0]])])
        .unwrap_err();
    assert_eq!(
        e,
        SimError::BadWalk("stretches[0] leads to point 3 of a route of 2 points".to_owned())
    );
    let e = sim
        .set_walk(id, vec![stretch(1, &[[0.0, f64::NAN]])])
        .unwrap_err();
    assert!(
        e.to_string().contains("stretches[0].corners[0][1] is NaN"),
        "{e}"
    );
    let e = sim
        .set_walk(
            id,
            vec![Stretch {
                to: 1,
                corners: vec![[0.0, 0.0]],
                kinds: Vec::new(),
                blocked: Some("no way".to_owned()),
            }],
        )
        .unwrap_err();
    assert!(
        e.to_string().contains("is blocked and still has 1 corners"),
        "{e}"
    );
    let e = sim
        .set_walk(
            id,
            vec![stretch(1, &vec![[0.0, 0.0]; MAX_WALK_CORNERS + 1])],
        )
        .unwrap_err();
    assert!(e.to_string().contains("more than 4096 corners"), "{e}");
    let e = sim.set_walk(id, Vec::new()).unwrap_err();
    assert!(e.to_string().contains("at least one stretch"), "{e}");
    assert!(sim.walk(id).is_none(), "a refused walk changes nothing");

    // Only a patrolling character takes one.
    let mut world = sim.world().clone();
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            mode: BehaviourMode::Idle,
            route: vec![],
            ..Behaviour::default()
        }));
    sim.replace_world(world).unwrap();
    let e = sim
        .set_walk(id, vec![stretch(0, &[[0.0, 0.0]])])
        .unwrap_err();
    assert_eq!(e, SimError::NotPatrolling(id));
    assert!(e.to_string().contains("does not patrol"), "{e}");
    let mut world = sim.world().clone();
    world.entity_mut(id).unwrap().remove_component("behaviour");
    sim.replace_world(world).unwrap();
    let e = sim
        .set_walk(id, vec![stretch(0, &[[0.0, 0.0]])])
        .unwrap_err();
    assert_eq!(e, SimError::NoBehaviour(id));
    assert!(e.to_string().contains("no `behaviour` component"), "{e}");

    // Handed for a patrol: kept while the route stays, dropped when it changes.
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    sim.set_walk(
        id,
        vec![
            stretch(0, &[[0.0, 0.0]]),
            stretch(1, &[[0.0, 0.0], [6.0, 0.0]]),
        ],
    )
    .unwrap();
    let mut same = sim.world().clone();
    same.vars.insert("score".to_owned(), VarValue::Number(1.0));
    sim.replace_world(same).unwrap();
    assert!(sim.walk(id).is_some(), "the same route keeps its walk");
    // A whole take-over (a prefab, the terrain or the assets changed) keeps it by the same rule.
    let same = sim.world().clone();
    sim.replace_world_whole(same).unwrap();
    assert!(
        sim.walk(id).is_some(),
        "a whole take-over keeps the walk of the same route"
    );
    let mut other = sim.world().clone();
    let mut b = other.entity(id).unwrap().behaviour().unwrap().clone();
    b.route = vec![[6.0, 0.0], [0.0, 0.0]];
    other
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(b));
    sim.replace_world(other).unwrap();
    assert!(sim.walk(id).is_none(), "another route drops it");
    sim.clear_walk(id);
}

#[test]
fn back_at_its_point_another_way_it_goes_on_with_the_next_stretch() {
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    sim.set_walk(
        id,
        vec![
            stretch(0, &[[0.0, 0.0]]),
            stretch(1, &[[0.0, 0.0], [0.0, 6.0], [6.0, 0.0]]),
            stretch(0, &[[6.0, 0.0], [3.0, -3.0], [0.0, 0.0]]),
        ],
    )
    .unwrap();
    sim.step(60);
    // An agent takes it over and walks it straight to the second point of the route.
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            face: Some(Face::Point([6.0, 0.0])),
            ..Input::default()
        },
    )
    .unwrap();
    let mut there = false;
    for _ in 0..600 {
        sim.step(1);
        if horizontal(pos(&sim, id), [6.0, 0.0]) <= 0.5 {
            there = true;
            break;
        }
    }
    assert!(there, "{:?}", pos(&sim, id));
    sim.release(id).unwrap();
    // It was on its way to that point: there, it goes on to the next stretch, not back over
    // its corners.
    let before = pos(&sim, id);
    sim.step(30);
    let p = pos(&sim, id);
    assert!(p[0] < before[0], "on to [3, -3] and home: {p:?}");
    assert_eq!(sim.walk(id).unwrap().point(), 0);
    assert!(
        !(4.0..6.0).contains(&p[2]),
        "not back north over the stretch: {p:?}"
    );
}

#[test]
fn the_walk_is_in_the_state_hash() {
    // Two corners on the straight line: the character walks the same way with and without
    // the walk, so only the walk itself tells the two apart.
    let (mut a, id_a) = patrolling(&[[6.0, 0.0]]);
    a.set_walk(id_a, vec![stretch(0, &[[0.0, 0.0], [6.0, 0.0]])])
        .unwrap();
    let (mut b, id_b) = patrolling(&[[6.0, 0.0]]);
    for _ in 0..120 {
        a.step(1);
        b.step(1);
        assert_eq!(pos(&a, id_a), pos(&b, id_b), "the same way");
    }
    assert_ne!(a.state_hash(), b.state_hash(), "the walk is hashed");
    let (mut c, id_c) = patrolling(&[[6.0, 0.0]]);
    c.set_walk(id_c, vec![stretch(0, &[[0.0, 0.0], [6.0, 0.0]])])
        .unwrap();
    c.step(120);
    assert_eq!(
        a.state_hash(),
        c.state_hash(),
        "the same walk, the same hash"
    );
}

#[test]
fn without_a_walk_the_patrol_goes_straight() {
    let (mut sim, id) = patrolling(&[[0.0, 0.0], [6.0, 0.0]]);
    let mut arrived = false;
    for _ in 0..300 {
        sim.step(1);
        let p = pos(&sim, id);
        assert!(
            p[2].abs() < 1e-9 && p[1].abs() < 1e-9,
            "straight along x: {p:?}"
        );
        if horizontal(p, [6.0, 0.0]) <= 1.0 {
            arrived = true;
            break;
        }
    }
    assert!(
        arrived,
        "it gets there in a straight line: {:?}",
        pos(&sim, id)
    );
    assert!(sim.walk(id).is_none());
    assert_eq!(sim.brain(id).unwrap().waypoint, 1);
    assert_eq!(
        sim.world().entity(id).unwrap().behaviour().unwrap().path,
        WalkStyle::Nav,
        "asking for the mesh without a walk is straight"
    );
    let _: Option<Walk> = sim.walk(id).cloned();
}

// Giving way

/// Two discs of the default character (radius 0.3 m) are never allowed to overlap by more
/// than this, metres.
const TOUCH_EPSILON_M: f64 = 0.01;

/// A patrol over the mesh of `route` standing at `at`.
fn patroller(world: &mut World, name: &str, at: [f64; 3], route: &[[f64; 2]]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Patrol,
                    route: route.to_vec(),
                    path: WalkStyle::Nav,
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

/// A corridor 3 m wide along x from -15 to 15 with two patrols over the mesh whose ways go
/// from one end of it to the other (West along z -0.1 eastwards, East along z 0.1 westwards),
/// handed to them as walks; with `player`, the player's character (no behaviour) at
/// `[-4, 0, 0]`, facing east.
fn corridor(player: bool) -> (Sim, EntityId, EntityId, Option<EntityId>) {
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [30.0, 3.0, 1.0],
        [0.0, 0.0, -2.0],
        0.0,
        true,
    );
    add_shape(
        &mut world,
        ShapeKind::Box,
        [30.0, 3.0, 1.0],
        [0.0, 0.0, 2.0],
        0.0,
        true,
    );
    let west_route = [[-10.0, -0.1], [10.0, -0.1]];
    let east_route = [[10.0, 0.1], [-10.0, 0.1]];
    let west = patroller(&mut world, "west", [-10.0, 0.0, -0.1], &west_route);
    let east = patroller(&mut world, "east", [10.0, 0.0, 0.1], &east_route);
    let player = player.then(|| add_character(&mut world, [-4.0, 0.0, 0.0]));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_walk(
        west,
        vec![
            stretch(1, &[[-10.0, -0.1], [10.0, -0.1]]),
            stretch(0, &[[10.0, -0.1], [-10.0, -0.1]]),
        ],
    )
    .unwrap();
    sim.set_walk(
        east,
        vec![
            stretch(1, &[[10.0, 0.1], [-10.0, 0.1]]),
            stretch(0, &[[-10.0, 0.1], [10.0, 0.1]]),
        ],
    )
    .unwrap();
    (sim, west, east, player)
}

#[test]
fn two_patrols_that_meet_in_a_corridor_pass_without_overlapping() {
    // A patrol gives way too (since 2026-12-04): of two, the one with the higher id does.
    let (mut sim, west, east, _) = corridor(false);
    let mut passed = false;
    let mut out_at = 0;
    for ticks in 1..=40 * 60 {
        sim.step(1);
        let (w, e) = (pos(&sim, west), pos(&sim, east));
        assert!(
            apart(w, e) >= 0.6 - TOUCH_EPSILON_M,
            "their discs overlap at tick {ticks}: {w:?} {e:?}"
        );
        assert!(
            w[2].abs() <= 1.5 && e[2].abs() <= 1.5,
            "in the corridor: {w:?} {e:?}"
        );
        passed |= w[0] > e[0];
        if horizontal(w, [10.0, -0.1]) <= 1.0 && horizontal(e, [-10.0, 0.1]) <= 1.0 {
            out_at = ticks;
            break;
        }
    }
    assert!(passed, "they never passed each other");
    assert!(out_at > 0 && out_at <= 30 * 60, "out at tick {out_at}");
    // On their ways still: the lap goes on.
    assert!(sim.walk(west).unwrap().target().is_some());
    assert!(sim.walk(east).unwrap().target().is_some());
}

#[test]
fn a_patrol_gives_way_to_the_player_and_never_moves_it() {
    // The player's character walks east down the corridor, straight into East's way: East
    // gives way (the player never does), and the player is where it would be without it.
    let trace = |with_patrols: bool| {
        let (mut sim, west, east, player) = corridor(true);
        let player = player.unwrap();
        if !with_patrols {
            let mut next = sim.world().clone();
            next.remove_entity(west).unwrap();
            next.remove_entity(east).unwrap();
            sim.replace_world(next).unwrap();
        }
        let mut trace = Vec::new();
        for _ in 0..12 * 60 {
            sim.set_input(player, walk(-90.0)).unwrap();
            sim.step(1);
            let p = pos(&sim, player);
            if with_patrols {
                for other in [west, east] {
                    assert!(
                        apart(p, pos(&sim, other)) >= 0.6 - TOUCH_EPSILON_M,
                        "the patrol walks through the player: {p:?} {:?}",
                        pos(&sim, other)
                    );
                }
            }
            trace.push(p);
        }
        trace
    };
    let alone = trace(false);
    assert!(
        alone[0][0] < -4.0 + 0.1 && alone.last().unwrap()[0] > 10.0,
        "{:?}",
        alone.last()
    );
    assert_eq!(trace(true), alone, "the patrols moved the player");
}
