//! A guard holds his post, and nobody steps over a drop that hurts him
//! (`docs/design/ai.md`, *A post is held* and *The edge of a drop*).
//!
//! A guard on a roof, set not to search and not to take cover, was shot at from 175 m and
//! moved towards the shooter a step per shot, over the edge. The worlds here are that roof: a
//! box on flat ground, a guard near its edge, a shooter far to the north.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, flat_world, health, pos, settle, walk};
use gamecraft_sim::{BrainState, LinkStart, Sim, Stretch};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Launcher, LinkKind,
    ShapeKind, Tags, WalkStyle, World,
};

/// How high the roof is: a fall from it costs 88 of a health of 100.
const ROOF_M: f64 = 6.0;
/// The north edge of the roof, on z.
const EDGE_Z: f64 = -5.0;
/// How far north of the middle of the roof the shooter stands.
const SHOOTER_M: f64 = 175.0;

/// Flat ground with a roof 10 m by 10 m, `height_m` high, in the middle.
fn roof(height_m: f64) -> World {
    let mut world = flat_world(0.0);
    slab(&mut world, height_m, [0.0, 0.0], [10.0, 10.0]);
    world
}

/// A solid block `height_m` high of `size` (x, z) with its middle at `at` (x, z).
fn slab(world: &mut World, height_m: f64, at: [f64; 2], size: [f64; 2]) -> EntityId {
    add_shape(
        world,
        ShapeKind::Box,
        [size[0], height_m, size[1]],
        [at[0], 0.0, at[1]],
        0.0,
        true,
    )
}

/// A character of the blue side with a full health at `at`, facing north.
fn blue(world: &mut World, at: [f64; 3], behaviour: Behaviour) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "blue".into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(health(100.0)),
                Component::Behaviour(behaviour),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A shooter of the red side 175 m north, facing the roof: nothing hurts it, its shots carry
/// far, and it fires when it is told to.
fn shooter(world: &mut World) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "red".into(),
            position: [0.0, 0.0, -SHOOTER_M],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Tags(Tags {
                    tags: vec!["team:red".into()],
                }),
                Component::Launcher(Launcher {
                    magazine: 1000,
                    sound_range_m: 1000.0,
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A guard set to stay: no cover to look for, no search.
fn guard() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Guard,
        team: "blue".into(),
        search_s: 0.0,
        cover_search_m: 0.0,
        ..Behaviour::default()
    }
}

/// One that goes to look where it heard a shot, for a minute.
fn searcher() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Idle,
        team: "blue".into(),
        search_s: 60.0,
        view_range_m: 1.0,
        ..Behaviour::default()
    }
}

fn left(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// The ticks between two shots of the shooter: three seconds, one more than a shot shows who
/// fired it. So who has nobody else in view sees the shooter, loses it and hears it again, shot
/// after shot.
const BETWEEN_SHOTS: u32 = 180;

/// Runs `sim` for `shots` shots of `red`, [`BETWEEN_SHOTS`] apart, over the head of `id`; says every
/// state `id` was in on a tick it moved over the ground, with how far, and how far it is
/// from where it stood at the end.
fn shot_at(sim: &mut Sim, red: EntityId, id: EntityId, shots: u32) -> (Vec<(String, f64)>, f64) {
    let stood = pos(sim, id);
    let apart = |a: [f64; 3], b: [f64; 3]| {
        let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
        (dx * dx + dz * dz).sqrt()
    };
    let mut moved: Vec<(String, f64)> = Vec::new();
    for _ in 0..shots {
        sim.fire(red, None, Some(20.0)).unwrap();
        for _ in 0..BETWEEN_SHOTS {
            let before = pos(sim, id);
            sim.step(1);
            let far = apart(before, pos(sim, id));
            if far > 0.0 {
                let state = sim.brain(id).unwrap().state.name().to_owned();
                match moved.last_mut() {
                    Some((last, sum)) if *last == state => *sum += far,
                    _ => moved.push((state, far)),
                }
            }
        }
    }
    (moved, apart(stood, pos(sim, id)))
}

/// A guard on the roof 0.5 m from its north edge, shot at twenty times.
fn guard_shot_at(behaviour: Behaviour) {
    let mut world = roof(ROOF_M);
    let id = blue(&mut world, [0.0, ROOF_M, EDGE_Z + 0.5], behaviour);
    let red = shooter(&mut world);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let stood = pos(&sim, id);
    let (moved, far) = shot_at(&mut sim, red, id, 20);
    assert!(
        moved.is_empty() && pos(&sim, id) == stood && left(&sim, id) == 100.0,
        "it left its post by {far:.3} m, to {:?}, with {} health; the states it moved in: \
         {moved:?}",
        pos(&sim, id),
        left(&sim, id)
    );
}

#[test]
fn a_guard_that_hears_the_shots_and_sees_nobody_stays_on_its_post() {
    guard_shot_at(Behaviour {
        view_range_m: 100.0,
        ..guard()
    });
}

#[test]
fn a_guard_with_the_skill_numbers_that_hears_the_shots_stays_on_its_post() {
    guard_shot_at(Behaviour {
        view_range_m: 100.0,
        spot_time_s: 2.0,
        ..guard()
    });
}

#[test]
fn a_guard_that_sees_its_enemy_out_of_range_stays_on_its_post() {
    guard_shot_at(Behaviour {
        view_range_m: 1000.0,
        engage_range_m: 100.0,
        ..guard()
    });
}

#[test]
fn a_guard_that_stays_turns_to_the_shot_and_to_its_enemy() {
    for view_range_m in [100.0, 1000.0] {
        let mut world = roof(ROOF_M);
        let id = blue(
            &mut world,
            [0.0, ROOF_M, 0.0],
            Behaviour {
                view_range_m,
                fov_deg: 360.0,
                engage_range_m: 100.0,
                ..guard()
            },
        );
        world.entity_mut(id).unwrap().rotation_y_deg = 90.0;
        let red = shooter(&mut world);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.fire(red, None, Some(20.0)).unwrap();
        let mut faced = false;
        for _ in 0..60 {
            sim.step(1);
            let yaw = sim.world().entity(id).unwrap().rotation_y_deg;
            faced |= yaw.abs() < 1.0;
        }
        assert!(faced, "it never faced the shooter (sees {view_range_m} m)");
        assert_eq!(pos(&sim, id), [0.0, ROOF_M, 0.0]);
    }
}

#[test]
fn a_guard_that_may_search_still_leaves_its_post() {
    let mut world = flat_world(0.0);
    let id = blue(
        &mut world,
        [0.0; 3],
        Behaviour {
            view_range_m: 100.0,
            search_s: 5.0,
            ..guard()
        },
    );
    let red = shooter(&mut world);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let (_, far) = shot_at(&mut sim, red, id, 4);
    assert!(far > 2.0, "it went to look: {far}");
}

/// A searcher in the middle of the roof of `world`, sent north by a shot, for ten seconds:
/// the simulation and it.
fn sent_north(mut world: World, at: [f64; 3]) -> (Sim, EntityId) {
    let id = blue(&mut world, at, searcher());
    let red = shooter(&mut world);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.fire(red, None, Some(20.0)).unwrap();
    sim.step(600);
    assert!(
        matches!(sim.brain(id).unwrap().state, BrainState::Search { .. }),
        "it is searching: {:?}",
        sim.brain(id).unwrap().state
    );
    (sim, id)
}

#[test]
fn one_that_searches_stops_at_the_edge_of_a_drop_that_hurts() {
    let (sim, id) = sent_north(roof(ROOF_M), [0.0, ROOF_M, 0.0]);
    let p = pos(&sim, id);
    assert_eq!(left(&sim, id), 100.0, "unhurt, at {p:?}");
    assert_eq!(p[1], ROOF_M, "still on the roof: {p:?}");
    assert!(p[2] < EDGE_Z + 0.2, "it went as far as the edge: {p:?}");
}

#[test]
fn one_that_searches_goes_down_a_drop_that_costs_nothing() {
    let (sim, id) = sent_north(roof(1.5), [0.0, 1.5, 0.0]);
    let p = pos(&sim, id);
    assert_eq!(left(&sim, id), 100.0);
    assert!(p[1] == 0.0 && p[2] < EDGE_Z - 5.0, "down and on: {p:?}");
}

#[test]
fn a_crack_between_two_roofs_is_walked_over_and_a_street_is_not() {
    for (gap_m, crosses) in [(0.3, true), (3.0, false)] {
        let mut world = roof(ROOF_M);
        slab(
            &mut world,
            ROOF_M,
            [0.0, EDGE_Z - gap_m - 50.0],
            [10.0, 100.0],
        );
        let (sim, id) = sent_north(world, [0.0, ROOF_M, 0.0]);
        let p = pos(&sim, id);
        assert_eq!(p[1], ROOF_M, "on a roof, gap {gap_m}: {p:?}");
        assert_eq!(left(&sim, id), 100.0);
        assert_eq!(p[2] < EDGE_Z - gap_m, crosses, "gap {gap_m}: {p:?}");
    }
}

#[test]
fn a_low_ledge_over_a_deep_drop_is_not_stepped_down_to_and_over() {
    // A sill 1 m under the roof and 0.4 m wide: who runs off the roof flies past it.
    let mut world = roof(ROOF_M);
    slab(&mut world, ROOF_M - 1.0, [0.0, EDGE_Z - 0.2], [10.0, 0.4]);
    let (sim, id) = sent_north(world, [0.0, ROOF_M, 0.0]);
    assert_eq!(left(&sim, id), 100.0, "at {:?}", pos(&sim, id));
    assert!(pos(&sim, id)[1] >= ROOF_M - 1.0, "{:?}", pos(&sim, id));
}

#[test]
fn a_jump_down_its_way_means_is_taken_whatever_it_costs() {
    let mut world = roof(4.0);
    let id = blue(
        &mut world,
        [0.0, 4.0, 0.0],
        Behaviour {
            mode: BehaviourMode::Patrol,
            route: vec![[0.0, -12.0]],
            path: WalkStyle::Nav,
            ..Behaviour::default()
        },
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let drop = LinkStart {
        kind: LinkKind::Drop,
        landing: [0.0, 0.0, -5.6],
        entity: None,
    };
    sim.set_walk(
        id,
        vec![Stretch::linked(
            0,
            vec![[0.0, 0.0], [0.0, -4.5], [0.0, -5.6], [0.0, -12.0]],
            vec![None, Some(drop), None, None],
        )],
    )
    .unwrap();
    sim.step(900);
    let p = pos(&sim, id);
    assert!(p[1] == 0.0 && p[2] < -10.0, "down and on its way: {p:?}");
    assert!(left(&sim, id) < 100.0, "and it felt the landing");
}

#[test]
fn a_player_walks_off_the_roof_if_that_is_what_it_asks() {
    let mut world = roof(ROOF_M);
    let id = blue(&mut world, [0.0, ROOF_M, 0.0], guard());
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(600);
    assert!(pos(&sim, id)[1] == 0.0 && left(&sim, id) < 100.0);
}

#[test]
fn a_guard_pushed_over_the_edge_falls() {
    let mut world = roof(ROOF_M);
    let id = blue(&mut world, [0.0, ROOF_M, EDGE_Z + 0.5], guard());
    let wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [2.0, 2.0, 1.0],
        [0.0, ROOF_M, EDGE_Z + 1.5],
        0.0,
        true,
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    for _ in 0..60 {
        let mut next = sim.world().clone();
        next.entity_mut(wall).unwrap().position[2] -= 0.03;
        sim.replace_world(next).unwrap();
        sim.step(1);
    }
    sim.step(120);
    assert!(
        pos(&sim, id)[1] == 0.0 && left(&sim, id) < 100.0,
        "{:?}",
        pos(&sim, id)
    );
}
