//! Sight under water (`docs/design/water.md`, *Sight under water*;
//! `gamecraft_sim::perception`): the metres of a line of sight under the surface of a water
//! take `1 / visibility_m` of the range each, from either side of the surface. A guard sees a
//! diver 3 m under clear water and not one 15 m under, a behaviour notices the one and not
//! the other, the eyes above a shallow pond see across it, murky water hides sooner, a shot
//! shows through the murk while the water leaves anything of the line, two sessions hash the
//! same, and a world without water sees as it did.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::settle;
use gamecraft_sim::perception::{SightLine, effective_range_m};
use gamecraft_sim::{BrainState, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher, Tags,
    Terrain, TerrainSource, Water, World,
};

/// A flat field of 300 m square at height 0, by day, without wind.
fn field() -> World {
    let mut world = World::new("sight-water", 17);
    world.terrain = Some(Terrain {
        size_m: 300.0,
        cell_m: 300.0 / 64.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world
}

/// A pond `level_m` deep, `visibility_m` clear, from x = 10 to 40 and z = -5 to 5: its entity
/// stands at the middle of its outline, on the surface.
fn pond(world: &mut World, level_m: f64, visibility_m: f64) -> EntityId {
    let outline = [[10.0, -5.0], [40.0, -5.0], [40.0, 5.0], [10.0, 5.0]];
    let offsets: Vec<[f64; 2]> = outline.iter().map(|&[x, z]| [x - 25.0, z]).collect();
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [25.0, level_m, 0.0],
            components: vec![Component::Water(
                Water::new(0.0, offsets).with_visibility_m(visibility_m),
            )],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn add(
    world: &mut World,
    name: &str,
    position: [f64; 3],
    yaw_deg: f64,
    components: Vec<Component>,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: yaw_deg,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A default character facing `yaw_deg` (counter-clockwise from north; -90 is east).
fn character_at(world: &mut World, name: &str, position: [f64; 3], yaw_deg: f64) -> EntityId {
    add(
        world,
        name,
        position,
        yaw_deg,
        vec![Component::Character(Character::default())],
    )
}

/// A pond `level_m` deep and `visibility_m` clear east of a guard at the origin facing east,
/// and a diver standing on its bed at (`diver_x`, 0, 0) facing west: the line from the guard's
/// eyes (1.65 m up, as the diver's) to the diver's runs under the surface from x = 10 to the
/// diver. A simulation that settled.
fn guard_and_diver(level_m: f64, visibility_m: f64, diver_x: f64) -> (Sim, EntityId, EntityId) {
    let mut world = field();
    pond(&mut world, level_m, visibility_m);
    let guard = character_at(&mut world, "Guard", [0.0, 0.0, 0.0], -90.0);
    let diver = character_at(&mut world, "Diver", [diver_x, 0.0, 0.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    (sim, guard, diver)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// What [`Sim::sight_line`] says, with both numbers rounded, for a readable assertion.
fn said(line: Option<SightLine>) -> (f64, f64) {
    let line = line.unwrap();
    (
        (line.visibility * 1e9).round() / 1e9,
        (line.under_water_m * 1e9).round() / 1e9,
    )
}

#[test]
fn a_guard_sees_a_diver_three_metres_under_clear_water_and_not_one_fifteen_metres_under() {
    // Clear water (10 m): fifteen metres of the line under the surface is a murk of 1.5:
    // nothing of the range is left.
    let (sim, guard, diver) = guard_and_diver(3.0, 10.0, 25.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.0, 15.0));
    assert!(!sim.sees(guard, diver), "15 m under clear water: not seen");
    let (back_visibility, back_under) = said(sim.sight_line(diver, guard));
    assert!(
        near(back_under, 15.0) && back_visibility == 0.0,
        "the same path both ways: the diver sees no more of the guard"
    );
    assert!(!sim.sees(diver, guard));
    // Three metres of it: a murk of 0.3, 0.7 of the 300 m range.
    let (sim, guard, diver) = guard_and_diver(3.0, 10.0, 13.0);
    let (visibility, under) = said(sim.sight_line(guard, diver));
    assert!(
        near(under, 3.0) && near(visibility, 0.7),
        "{visibility} {under}"
    );
    assert!(near(sim.visibility(guard, diver).unwrap(), 0.7));
    assert!(sim.sees(guard, diver), "3 m under: seen");
    assert!(sim.sees(diver, guard), "and the diver sees the guard");
    // Exactly visibility_m metres of it: nothing is seen, whatever the range; a decimetre
    // less leaves a hundredth of it, 3 m here: not as far as the diver is.
    let (sim, guard, diver) = guard_and_diver(3.0, 10.0, 20.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.0, 10.0));
    assert!(!sim.sees(guard, diver), "10 m under clear water: not seen");
    let (sim, guard, diver) = guard_and_diver(3.0, 10.0, 19.9);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.01, 9.9));
    assert!(
        !sim.sees(guard, diver),
        "0.01 of the range is 3 m, less than 19.9"
    );
    // Murky water (2 m): three metres of it hides the diver, one metre leaves half.
    let (sim, guard, diver) = guard_and_diver(3.0, 2.0, 13.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.0, 3.0));
    assert!(!sim.sees(guard, diver), "3 m under murky water: not seen");
    let (sim, guard, diver) = guard_and_diver(3.0, 2.0, 11.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.5, 1.0));
    assert!(
        sim.sees(guard, diver),
        "1 m under murky water: seen within 150 m"
    );
    // A ray is not stopped by the surface: the line is clear, only the sight is short.
    let line = gamecraft_sim::ray::line_of_sight_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        [0.0, 1.65, 0.0],
        [11.0, 1.65, 0.0],
        |_| false,
    );
    assert!(line.is_some_and(|l| l.blocked_by.is_none()));
}

#[test]
fn the_eyes_above_a_shallow_pond_see_across_it() {
    // A pond 1.2 m deep: the eyes (1.65 m) are above its surface, the chest (1.17 m) is under
    // it. The eye line meets no water and is the best line; the chest line, 15 m under water
    // at 10 m clear, leaves nothing, and is not chosen.
    let (sim, guard, diver) = guard_and_diver(1.2, 10.0, 25.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (1.0, 0.0));
    assert!(sim.sees(guard, diver), "across a shallow pond: seen");
    assert!(sim.sees(diver, guard));
    // A wader's chest under water and its eyes above: seen by the eye line, as far as ever.
    let (sim, guard, diver) = guard_and_diver(1.5, 10.0, 25.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (1.0, 0.0));
    assert!(sim.sees(guard, diver));
    // With its eyes 5 cm under (the surface at 1.7): 15 m of the eye line and of the chest
    // line under water: not seen, shallow as the pond is.
    let (sim, guard, diver) = guard_and_diver(1.7, 10.0, 25.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.0, 15.0));
    assert!(!sim.sees(guard, diver));
}

/// A red guard at the origin facing north, with `view_range_m`, and a blue diver with a rifle,
/// standing on the bed of a pond `visibility_m` clear north of it (`under_m` of the line under
/// water); a simulation that settled.
fn post(view_range_m: f64, under_m: f64, visibility_m: f64) -> (Sim, EntityId, EntityId) {
    let mut world = field();
    // The pond from z = -40 to -10: the line runs under water from z = -10 to the diver.
    let outline = [[-5.0, -40.0], [5.0, -40.0], [5.0, -10.0], [-5.0, -10.0]];
    let offsets: Vec<[f64; 2]> = outline.iter().map(|&[x, z]| [x, z + 25.0]).collect();
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [0.0, 3.0, -25.0],
            components: vec![Component::Water(
                Water::new(0.0, offsets).with_visibility_m(visibility_m),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let guard = add(
        &mut world,
        "guard",
        [0.0, 0.0, 0.0],
        0.0,
        vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: "red".into(),
                view_range_m,
                ..Behaviour::default()
            }),
        ],
    );
    let diver = add(
        &mut world,
        "diver",
        [0.0, 0.0, -10.0 - under_m],
        180.0,
        vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::Tags(Tags {
                tags: vec!["team:blue".into()],
            }),
            Component::Launcher(Launcher::default()),
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    (sim, guard, diver)
}

/// The brain of the guard, and whether it is on the diver.
fn on_diver(sim: &Sim, guard: EntityId, diver: EntityId) -> bool {
    matches!(
        sim.brain(guard).map(|b| &b.state),
        Some(BrainState::Alert { target, .. } | BrainState::Engage { target }) if *target == diver
    )
}

/// Two seconds of play: the first tick at which the guard is on the diver, if it ever is.
fn noticed_within_two_seconds(sim: &mut Sim, guard: EntityId, diver: EntityId) -> Option<u64> {
    (0..120).find(|_| {
        sim.step(1);
        on_diver(sim, guard, diver)
    })
}

#[test]
fn a_behaviour_notices_a_diver_near_under_water_and_not_one_far_under() {
    // Fifteen metres under clear water: the guard never notices the diver.
    let (mut sim, guard, diver) = post(300.0, 15.0, 10.0);
    assert!(!sim.sees(guard, diver));
    assert!(
        noticed_within_two_seconds(&mut sim, guard, diver).is_none(),
        "15 m under: not noticed: {:?}",
        sim.brain(guard).map(|b| &b.state)
    );
    // Three metres under: noticed within two seconds, and it stays noticed.
    let (mut sim, guard, diver) = post(300.0, 3.0, 10.0);
    assert!(sim.sees(guard, diver));
    assert!(
        noticed_within_two_seconds(&mut sim, guard, diver).is_some(),
        "3 m under: noticed: {:?}",
        sim.brain(guard).map(|b| &b.state)
    );
    sim.step(120);
    assert!(on_diver(&sim, guard, diver), "and still");
    // Murky water of 2 m: three metres of it hides the diver from the behaviour too.
    let (mut sim, guard, diver) = post(300.0, 3.0, 2.0);
    assert!(
        noticed_within_two_seconds(&mut sim, guard, diver).is_none(),
        "murky: not noticed"
    );
}

#[test]
fn a_shot_shows_its_shooter_through_the_murk_while_the_water_leaves_anything_of_the_line() {
    // A guard that sees 15 m: the diver 13 m off, 3 m under clear water, is beyond the 10.5 m
    // the water leaves of that range.
    let (mut sim, guard, diver) = post(15.0, 3.0, 10.0);
    assert!(near(
        effective_range_m(&sim.world().environment, 15.0),
        15.0
    ));
    assert_eq!(said(sim.sight_line(guard, diver)), (0.7, 3.0));
    assert!(!sim.sees(guard, diver));
    sim.fire(diver, Some(180.0), None).unwrap();
    assert!(sim.is_revealed(diver));
    assert!(
        sim.sees(guard, diver),
        "the flash is seen through water that leaves something of the line"
    );
    // Nothing through visibility_m metres of it, flash or not.
    let (mut sim, guard, diver) = post(300.0, 10.0, 10.0);
    assert_eq!(said(sim.sight_line(guard, diver)), (0.0, 10.0));
    sim.fire(diver, Some(180.0), None).unwrap();
    assert!(sim.is_revealed(diver));
    assert!(!sim.sees(guard, diver), "nothing is left of the line");
}

#[test]
fn two_sessions_of_sight_under_water_hash_the_same() {
    // The world of the test above, twice: the guard notices the diver only through its flash.
    let (world, guard, diver) = {
        let (sim, guard, diver) = post(15.0, 3.0, 10.0);
        (sim.world().clone(), guard, diver)
    };
    let mut a = Sim::new(world.clone()).unwrap();
    let mut b = Sim::new(world.clone()).unwrap();
    for second in 0..10 {
        for sim in [&mut a, &mut b] {
            if second == 1 {
                sim.fire(diver, Some(180.0), None).unwrap();
            }
            sim.step(60);
        }
        assert_eq!(a.state_hash(), b.state_hash(), "second {second}");
        assert_eq!(a.sees(guard, diver), b.sees(guard, diver));
    }
    assert_ne!(
        a.state_hash(),
        Sim::new(world).unwrap().state_hash(),
        "the play moved on"
    );
}

#[test]
fn a_world_without_water_sees_as_it_did() {
    // No water: the sight line is the leaves' visibility, 1, and no metre under water.
    let mut world = field();
    let guard = character_at(&mut world, "Guard", [0.0, 0.0, 0.0], -90.0);
    let diver = character_at(&mut world, "Diver", [250.0, 0.0, 0.0], 90.0);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(
        sim.sight_line(guard, diver),
        Some(SightLine {
            visibility: 1.0,
            under_water_m: 0.0
        })
    );
    assert!(sim.sees(guard, diver));
    assert_eq!(sim.visibility(guard, diver), Some(1.0));
}
