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

use common::{add_character, flat_world, pos, settle};
use gamecraft_sim::{Face, Input, MAX_WALK_CORNERS, Sim, SimError, Stretch, Walk};
use gamecraft_world::{Behaviour, BehaviourMode, Component, EntityId, VarValue, WalkStyle};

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
        blocked: None,
    }
}

fn blocked(to: usize, reason: &str) -> Stretch {
    Stretch {
        to,
        corners: Vec::new(),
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
