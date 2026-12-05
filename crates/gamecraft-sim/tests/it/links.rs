//! Walking over off-mesh links (`gamecraft_sim::walk`, `docs/design/navigation.md`, *The
//! walk*): a patrol walks off a ledge and goes on, climbs a ladder at a ladder's speed with
//! a wait at the top, holds `vault` at a vault, and a link it does not cross in time blocks
//! its stretch with the reason; a steer crosses them the same way; the links are checked, and
//! the same walk gives the same hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle};
use gamecraft_sim::climb::{CLIMB_SPEED_MPS, CLIMB_TOP_TICKS};
use gamecraft_sim::walk::LINK_TRY_TICKS;
use gamecraft_sim::{DT, EventKind, LinkStart, Sim, SimError, Steer, Stretch};
use gamecraft_world::{
    Behaviour, BehaviourMode, Component, EntityDraft, EntityId, LinkKind, ShapeKind, WalkStyle,
};

fn horizontal(a: [f64; 3], b: [f64; 2]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[1]);
    (dx * dx + dz * dz).sqrt()
}

fn start(kind: LinkKind, landing: [f64; 3]) -> Option<LinkStart> {
    Some(LinkStart {
        kind,
        landing,
        entity: None,
    })
}

/// A patrol at `at` on the mesh, with `route`, over `world`.
fn patrolling(
    world: &mut gamecraft_world::World,
    at: [f64; 3],
    route: &[[f64; 2]],
) -> (Sim, EntityId) {
    let id = add_character(world, at);
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            mode: BehaviourMode::Patrol,
            route: route.to_vec(),
            path: WalkStyle::Nav,
            ..Behaviour::default()
        }));
    let mut sim = Sim::new(world.clone()).unwrap();
    settle(&mut sim);
    (sim, id)
}

/// A platform 1.5 m high: `size`, the centre of its base at (`x`, `z`).
fn platform(world: &mut gamecraft_world::World, x: f64, z: f64, size: [f64; 3]) {
    add_shape(world, ShapeKind::Box, size, [x, 0.0, z], 0.0, true);
}

#[test]
fn a_patrol_walks_off_a_ledge_and_goes_on() {
    let mut world = flat_world(0.0);
    platform(&mut world, 0.0, 5.5, [4.0, 1.5, 5.0]);
    let (mut sim, id) = patrolling(&mut world, [0.0, 1.5, 5.5], &[[0.0, -4.0]]);
    assert_eq!(pos(&sim, id)[1], 1.5, "on the platform");
    // Over the east side: the start of the jump on the platform, its landing on the ground
    // beyond the side at x = 2.
    sim.set_walk(
        id,
        vec![Stretch::linked(
            0,
            vec![[0.0, 5.5], [1.5, 5.5], [2.6, 5.5], [0.0, -4.0]],
            vec![None, start(LinkKind::Drop, [2.6, 0.0, 5.5]), None, None],
        )],
    )
    .unwrap();
    assert_eq!(
        sim.walk(id).unwrap().current().link_kinds(),
        vec![LinkKind::Drop]
    );
    let mut fell = false;
    let mut over = false;
    let mut ended = false;
    for tick in 0..2400 {
        sim.step(1);
        let p = pos(&sim, id);
        // On the platform past the start of the link, or in the air: the walk says it is
        // crossing the drop (until it is at its landing on the ground).
        if (p[1] == 1.5 && p[0] > 1.6) || (p[1] > 0.05 && p[1] < 1.49) {
            over = true;
            assert_eq!(
                sim.walk(id).unwrap().crossing().map(|c| c.corner),
                Some(1),
                "crossing the drop at tick {tick}: {p:?}"
            );
        }
        if p[1] > 0.05 && p[1] < 1.49 {
            fell = true;
        }
        if fell && sim.walk(id).unwrap().crossing().is_none() {
            ended = true;
        }
        assert!(p[1] >= -1e-9, "never below the ground: {p:?}");
    }
    assert!(fell && over, "it walked off the ledge over the link");
    assert!(ended, "the crossing ended");
    let p = pos(&sim, id);
    assert!(p[1] == 0.0, "on the ground: {p:?}");
    assert!(
        horizontal(p, [0.0, -4.0]) <= 1.0,
        "at the route point: {p:?}"
    );
    assert!(sim.walk(id).unwrap().crossing().is_none());
    assert!(sim.walk(id).unwrap().blocked().is_none());
}

#[test]
fn a_ladder_is_climbed_at_its_speed_with_a_wait_at_the_top() {
    let mut world = flat_world(0.0);
    platform(&mut world, 3.0, 0.0, [4.0, 1.5, 4.0]);
    let (mut sim, id) = patrolling(&mut world, [0.0, 0.0, 0.0], &[[3.0, 0.0]]);
    let landing = [1.5, 1.5, 0.0];
    sim.set_walk(
        id,
        vec![Stretch::linked(
            0,
            vec![[0.0, 0.0], [1.5, 0.0], [3.0, 0.0]],
            vec![start(LinkKind::Ladder, landing), None, None],
        )],
    )
    .unwrap();
    // The character stands at the foot of the ladder (within reach of its start): the
    // climb starts at once, and it is in the state hash from then on (a world where nobody
    // climbs hashes as it did).
    let plain = {
        let mut w = flat_world(0.0);
        platform(&mut w, 3.0, 0.0, [4.0, 1.5, 4.0]);
        let (sim, _) = patrolling(&mut w, [0.0, 0.0, 0.0], &[[3.0, 0.0]]);
        sim
    };
    sim.step(1);
    assert!(sim.body(id).unwrap().climbing.is_some(), "climbing");
    assert_ne!(sim.state_hash(), plain.state_hash());
    // Up the line at the ladder's speed: after a second, about a metre along it.
    for _ in 0..60 {
        sim.step(1);
    }
    let p = pos(&sim, id);
    assert!((p[1] - 0.70).abs() < 0.06, "a metre along the line: {p:?}");
    assert!(
        !sim.body(id).unwrap().grounded,
        "not on the ground while climbing"
    );
    // At the top (the line is 2.12 m long: so many seconds at the ladder's speed): it
    // waits there CLIMB_TOP_TICKS, then stands on the landing.
    let up = (2.12_f64 / CLIMB_SPEED_MPS / DT).ceil() as u32;
    let mut ticks = 60;
    while !sim.body(id).unwrap().climbing.is_some_and(|c| c.at_top()) {
        sim.step(1);
        ticks += 1;
        assert!(ticks < up + 5, "not at the top after {ticks} ticks");
    }
    let top = pos(&sim, id);
    assert!(
        (top[1] - landing[1]).abs() < 1e-9 && (top[0] - landing[0]).abs() < 1e-9,
        "{top:?}"
    );
    assert!(
        sim.body(id)
            .unwrap()
            .climbing
            .is_some_and(|c| c.top_ticks > 0),
        "the wait at the top started"
    );
    for _ in 0..u32::from(CLIMB_TOP_TICKS) {
        sim.step(1);
    }
    assert!(
        sim.body(id).unwrap().climbing.is_none(),
        "the climb is over"
    );
    assert!(sim.body(id).unwrap().grounded);
    // And it walks on to the route point on the platform.
    for _ in 0..600 {
        sim.step(1);
    }
    let p = pos(&sim, id);
    assert!(p[1] == 1.5, "on the platform: {p:?}");
    assert!(
        horizontal(p, [3.0, 0.0]) <= 1.0,
        "at the route point: {p:?}"
    );
    assert!(sim.walk(id).unwrap().crossing().is_none());
    assert_eq!(sim.body(id).unwrap().climbing, None);
}

#[test]
fn a_vault_that_is_not_crossed_in_time_blocks_the_stretch_with_the_reason() {
    let mut world = flat_world(0.0);
    // A wall too high to vault: the character holds `vault` at it and never gets over.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [0.5, 3.0, 6.0],
        [0.0, 0.0, 0.0],
        0.0,
        true,
    );
    let (mut sim, id) = patrolling(&mut world, [-1.0, 0.0, 0.0], &[[1.5, 0.0]]);
    sim.set_walk(
        id,
        vec![Stretch::linked(
            0,
            vec![[-1.0, 0.0], [1.5, 0.0]],
            vec![start(LinkKind::Vault, [1.0, 0.0, 0.0]), None],
        )],
    )
    .unwrap();
    let mut vaults = Vec::new();
    for _ in 0..400 {
        sim.step(1);
        vaults.extend(sim.take_events().iter().filter_map(|e| match e.kind {
            EventKind::Vault { .. } => Some(e.tick),
            _ => None,
        }));
    }
    assert!(vaults.is_empty(), "nothing to vault over: {vaults:?}");
    let p = pos(&sim, id);
    assert!(p[0] < -0.5 && p[0] > -1.2, "held before the wall: {p:?}");
    let reason = sim.walk(id).unwrap().blocked().unwrap_or("").to_owned();
    assert!(
        reason.starts_with("the vault at [-1.00, 0.00] was not crossed in 3 s")
            && reason.contains("path: \"straight\""),
        "{reason}"
    );
    assert!(sim.walk(id).unwrap().crossing().is_none());
    // It holds from then on.
    for _ in 0..120 {
        sim.step(1);
        assert_eq!(pos(&sim, id), p);
    }
}

#[test]
fn a_drop_nobody_reaches_in_time_blocks_the_stretch_too() {
    let mut world = flat_world(0.0);
    // A wall the character cannot pass between the start of the "drop" and its landing.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [0.5, 3.0, 4.0],
        [1.0, 0.0, 0.0],
        0.0,
        true,
    );
    let (mut sim, id) = patrolling(&mut world, [0.0, 0.0, 0.0], &[[6.0, 0.0]]);
    sim.set_walk(
        id,
        vec![Stretch::linked(
            0,
            vec![[0.0, 0.0], [0.0, 0.0], [2.0, 0.0], [6.0, 0.0]],
            vec![None, start(LinkKind::Drop, [2.0, 0.0, 0.0]), None, None],
        )],
    )
    .unwrap();
    let mut blocked_at = None;
    for tick in 0..LINK_TRY_TICKS + 60 {
        sim.step(1);
        if sim.walk(id).unwrap().blocked().is_some() {
            blocked_at = Some(tick);
            break;
        }
        if tick >= 1 {
            assert_eq!(
                sim.walk(id).unwrap().crossing().map(|c| c.corner),
                Some(1),
                "crossing from the second tick on"
            );
        }
    }
    let at = blocked_at.expect("blocked");
    assert!(
        at >= LINK_TRY_TICKS - 1,
        "not before the ticks it may take: {at}"
    );
    assert!(
        sim.walk(id)
            .unwrap()
            .blocked()
            .unwrap()
            .contains("the drop at [0.00, 0.00] was not crossed in 3 s")
    );
    assert!(sim.walk(id).unwrap().crossing().is_none());
}

#[test]
fn a_way_over_a_ladder_is_climbed_by_a_fighter_closing_on_its_enemy() {
    let on_the_mesh = Behaviour {
        mode: BehaviourMode::Idle,
        path: WalkStyle::Nav,
        team: "red".to_owned(),
        engage_range_m: 2.0,
        reaction_s: 0.0,
        search_s: 0.0,
        ..Behaviour::default()
    };
    let mut world = flat_world(0.0);
    platform(&mut world, 0.0, -1.0, [4.0, 1.5, 4.0]);
    let red = world
        .add_entity(EntityDraft {
            name: "red".into(),
            position: [0.0, 0.0, 6.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Behaviour(on_the_mesh.clone()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let blue = world
        .add_entity(EntityDraft {
            name: "blue".into(),
            position: [0.0, 1.5, -1.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Behaviour(Behaviour {
                    team: "blue".to_owned(),
                    ..on_the_mesh.clone()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let goal = pos(&sim, blue);
    sim.set_steer(
        red,
        Steer::linked(
            goal,
            vec![[0.0, 6.0], [0.0, 1.5], [0.0, -0.5]],
            vec![None, start(LinkKind::Ladder, [0.0, 1.5, -0.5]), None],
        ),
    )
    .unwrap();
    assert_eq!(sim.steer(red).unwrap().link_count(), 1);
    let mut climbed = false;
    for _ in 0..900 {
        sim.step(1);
        climbed |= sim.body(red).unwrap().climbing.is_some();
    }
    assert!(
        climbed,
        "it climbed the ladder: {:?} {:?} steer {:?}",
        pos(&sim, red),
        sim.brain(red).map(|b| b.state),
        sim.steer(red)
    );
    let p = pos(&sim, red);
    assert!(
        p[1] == 1.5,
        "on the platform: {p:?} body {:?} steer {:?} state {:?} sees {}",
        sim.body(red),
        sim.steer(red),
        sim.brain(red).map(|b| b.state),
        sim.sees(red, blue)
    );
    assert!(
        horizontal(p, [goal[0], goal[2]]) <= 2.2,
        "closed on its enemy: {p:?}"
    );
    assert!(sim.steer(red).unwrap().crossing().is_none());
}

#[test]
fn a_link_needs_a_corner_to_land_on_and_a_finite_landing() {
    let mut world = flat_world(0.0);
    let (mut sim, id) = patrolling(&mut world, [0.0, 0.0, 0.0], &[[2.0, 0.0]]);
    let err = sim
        .set_walk(
            id,
            vec![Stretch::linked(
                0,
                vec![[0.0, 0.0], [2.0, 0.0]],
                vec![None, start(LinkKind::Drop, [3.0, 0.0, 0.0])],
            )],
        )
        .unwrap_err();
    assert!(
        matches!(&err, SimError::BadWalk(why) if why.contains("stretches[0].corners[1] starts a link")),
        "{err}"
    );
    let err = sim
        .set_steer(
            id,
            Steer::linked(
                [4.0, 0.0, 0.0],
                vec![[0.0, 0.0], [2.0, 0.0]],
                vec![
                    Some(LinkStart {
                        kind: LinkKind::Ladder,
                        landing: [f64::NAN, 1.0, 0.0],
                        entity: None,
                    }),
                    None,
                ],
            ),
        )
        .unwrap_err();
    assert!(
        matches!(&err, SimError::BadSteer(why) if why.contains("landing is not a finite place")),
        "{err}"
    );
}

#[test]
fn the_same_walk_over_links_gives_the_same_hash() {
    let run = || {
        let mut world = flat_world(0.0);
        platform(&mut world, 3.0, 0.0, [4.0, 1.5, 4.0]);
        let (mut sim, id) = patrolling(&mut world, [0.0, 0.0, 0.0], &[[3.0, 0.0]]);
        sim.set_walk(
            id,
            vec![Stretch::linked(
                0,
                vec![[0.0, 0.0], [1.5, 0.0], [3.0, 0.0]],
                vec![start(LinkKind::Ladder, [1.5, 1.5, 0.0]), None, None],
            )],
        )
        .unwrap();
        let mut hashes = Vec::new();
        for _ in 0..400 {
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    assert_eq!(run(), run());
}
