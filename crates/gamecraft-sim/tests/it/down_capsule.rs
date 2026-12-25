//! What a round, a query and the physics meet of a character that is down: its body where the
//! picture draws it, on its left side with its feet at its position
//! (`docs/design/ballistics.md`, *A body that is down is hit where it lies*), and nothing where
//! it stood. The default character is 1.8 m tall and 0.3 m wide: facing north at the origin its
//! capsule lies from x = 0 to x = -1.8, from the ground to 0.6 m up, 0.3 m to the north and to
//! the south.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character_with, flat_world, pos};
use gamecraft_sim::{Event, EventKind, Groups, Input, Met, Pose, Probe, Sim, Stance};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Health, HitZone, HitZones, Launcher, Shape,
    ShapeKind, World,
};

const EVERYWHERE: Groups = Groups::EVERYWHERE;

/// The range with a character at the origin facing `yaw_deg`, with `health` of 100.
fn range(yaw_deg: f64, health: f64, zones: bool) -> (World, EntityId) {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    let id = add_character_with(&mut world, [0.0; 3], Character::default());
    let body = world.entity_mut(id).unwrap();
    body.rotation_y_deg = yaw_deg;
    body.set_component(Component::Health(Health {
        max: 100.0,
        current: health,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }));
    if zones {
        body.set_component(Component::HitZones(HitZones {
            zones: HitZone::defaults().to_vec(),
        }));
    }
    (world, id)
}

/// A gun on a post 10 m south of the body, `x` east of it, that fires north from `height`.
fn gun(world: &mut World, x: f64, height: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [x, 0.0, 10.0],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                ballistic_coefficient: 135.0,
                dispersion_mrad: 0.0,
                magazine: 30,
                damage_per_joule: 0.1,
                muzzle_height_m: height,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// One round of every one of `guns`, and what it hit of `target`: where, and in which zone.
fn shots(sim: &mut Sim, guns: &[EntityId], target: EntityId) -> Vec<([f64; 3], Option<String>)> {
    for id in guns {
        sim.fire(*id, Some(0.0), Some(0.0)).unwrap();
    }
    let mut out = Vec::new();
    for _ in 0..12 {
        sim.step(1);
        for Event { kind, .. } in sim.take_events() {
            if let EventKind::Hit {
                target: Some(met),
                point,
                zone,
                ..
            } = kind
                && met == target
            {
                out.push((point, zone));
            }
        }
    }
    out
}

fn at(position: [f64; 3]) -> Pose {
    Pose {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// What a ray straight down at (`x`, `z`) meets of a moving thing, and how high.
fn from_above(sim: &Sim, x: f64, z: f64) -> Option<(Met, f64)> {
    sim.raycast_moving([x, 5.0, z], [0.0, -1.0, 0.0], 10.0, EVERYWHERE)
        .map(|hit| (hit.met, hit.point[1]))
}

/// A box with a body of `mass_kg`, its base at `position`.
fn add_box(world: &mut World, size: [f64; 3], position: [f64; 3], mass_kg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "box".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_round_meets_a_body_that_is_down_where_it_lies_and_nothing_where_it_stood() {
    // Along the body, each over the middle of what lies there.
    for x in [-0.3, -0.9, -1.5] {
        let (mut world, id) = range(0.0, 0.0, false);
        let gun = gun(&mut world, x, 0.3);
        let mut sim = Sim::new(world).unwrap();
        let hits = shots(&mut sim, &[gun], id);
        assert_eq!(hits.len(), 1, "a round {x} m along the body: {hits:?}");
        let [px, py, pz] = hits[0].0;
        assert!((px - x).abs() < 0.01 && (py - 0.3).abs() < 0.02, "{hits:?}");
        // Its south side is met first, 0.3 m from its axis.
        assert!((pz - 0.3).abs() < 0.01, "{hits:?}");
    }
    // Where its chest was while it stood.
    let (mut world, id) = range(0.0, 0.0, false);
    let gun = gun(&mut world, 0.0, 1.3);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(shots(&mut sim, &[gun], id), vec![]);
}

#[test]
fn a_round_through_a_body_that_is_down_meets_the_zone_that_lies_there() {
    // Sole to crown along x: the head's band is the last 14 %, the thigh's middle is some
    // 0.7 m from the sole. The body's right leg is the upper one, 0.105 m over the axis.
    for (x, height, zone) in [
        (-1.68, 0.3, "head"),
        (-1.3, 0.3, "thorax"),
        (-0.4, 0.405, "leg_right"),
        (-0.4, 0.195, "leg_left"),
    ] {
        let (mut world, id) = range(0.0, 0.0, true);
        let gun = gun(&mut world, x, height);
        let mut sim = Sim::new(world).unwrap();
        let hits = shots(&mut sim, &[gun], id);
        assert_eq!(
            hits.first().and_then(|(_, zone)| zone.as_deref()),
            Some(zone),
            "a round {x} m along the body, {height} m up: {hits:?}"
        );
    }
    let (mut world, id) = range(0.0, 0.0, true);
    let gun = gun(&mut world, 0.0, 1.3);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(shots(&mut sim, &[gun], id), vec![]);
}

#[test]
fn two_rounds_of_the_tick_a_character_goes_down_in_both_meet_it_standing() {
    // It falls at the end of the tick: which of the two flies first changes nothing.
    let (mut world, id) = range(0.0, 100.0, false);
    let guns = [gun(&mut world, 0.1, 1.3), gun(&mut world, -0.1, 1.3)];
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(shots(&mut sim, &guns, id).len(), 2);
    assert!(sim.world().entity(id).unwrap().is_down());
    // And from then on it lies there.
    assert_eq!(
        from_above(&sim, -1.5, 0.0).map(|(met, _)| met),
        Some(Met::Character(id))
    );
}

#[test]
fn the_queries_meet_a_body_that_is_down_where_it_lies_whatever_it_faces() {
    // Yaw 0 faces north and lies to the west; a quarter turn left faces west and lies south.
    for (yaw_deg, along) in [(0.0, [-1.0, 0.0]), (90.0, [0.0, 1.0])] {
        let (world, id) = range(yaw_deg, 0.0, false);
        let mut sim = Sim::new(world).unwrap();
        sim.step(2);
        let on = |m: f64| [along[0] * m, along[1] * m];
        for m in [0.3, 0.9, 1.5] {
            let [x, z] = on(m);
            let (met, top) = from_above(&sim, x, z).expect("the body lies there");
            assert_eq!(met, Met::Character(id));
            assert!((top - 0.6).abs() < 1e-6, "{top} at {m} m, facing {yaw_deg}");
        }
        // Past its crown, and beside its feet on the other side: nothing.
        for m in [1.85, -0.05] {
            let [x, z] = on(m);
            assert_eq!(from_above(&sim, x, z), None, "{m} m, facing {yaw_deg}");
        }
        // A level ray where its chest was.
        let [x, z] = [-3.0 * along[1], -3.0 * along[0]];
        let way = [along[1], 0.0, along[0]];
        assert!(
            sim.raycast_moving([x, 1.3, z], way, 10.0, EVERYWHERE)
                .is_none()
        );
        // A ball let down on its chest, and one that overlaps it; none where it stood.
        let ball = Probe::Ball { radius: 0.1 };
        let [x, z] = on(1.2);
        let hit = sim
            .shape_cast(&ball, at([x, 3.0, z]), [x, 0.2, z], EVERYWHERE)
            .unwrap()
            .expect("the ball meets the chest");
        assert_eq!(hit.met, Met::Character(id));
        let over = |p| sim.overlap(&ball, at(p), EVERYWHERE).unwrap().0;
        assert_eq!(over([x, 0.4, z]), vec![(id, Met::Character(id))]);
        assert_eq!(over([0.0, 1.3, 0.0]), vec![]);
    }
}

#[test]
fn a_box_let_fall_on_a_body_that_is_down_comes_to_rest_on_it() {
    let (mut world, _) = range(0.0, 0.0, false);
    // A board across the body at its waist, and a box over the place where its head was.
    let board = add_box(&mut world, [0.4, 0.1, 1.6], [-0.9, 1.0, 0.0], 5.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(40);
    let base = pos(&sim, board)[1];
    assert!((base - 0.6).abs() < 0.03, "the board is {base} m up");
}

#[test]
fn a_body_goes_down_in_the_stance_it_had() {
    // Prone it is as thin as it lay (0.18 m), its head end ahead of its feet as it was; on its
    // side, that body is over its left, its axis a body's radius up.
    let (world, id) = range(0.0, 100.0, false);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(
        id,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(240);
    let posture = *sim.posture(id).unwrap();
    assert!(posture.lying() > 0.999);
    let mut health = sim.world().entity(id).unwrap().health().unwrap().clone();
    health.current = 0.0;
    let mut world = sim.world().clone();
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Health(health));
    sim.replace_world(world).unwrap();
    sim.step(1);
    assert!(sim.world().entity(id).unwrap().is_down());
    let (met, top) = from_above(&sim, -0.18, -0.9).expect("its back");
    assert_eq!(met, Met::Character(id));
    assert!((top - 0.48).abs() < 1e-6, "{top}");
}

/// What a body that falls beside a loaded crate does to it: the capsule of a body that is down
/// is a moving solid to the rigid bodies, and appears where the picture lays it.
#[test]
fn a_body_that_falls_into_a_crate_beside_it_does_not_throw_it() {
    let (mut world, id) = range(0.0, 100.0, false);
    let crate_ = add_box(&mut world, [1.0, 1.0, 1.0], [-0.9, 0.0, 0.0], 60.0);
    let gun = gun(&mut world, 0.2, 1.4);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let before = pos(&sim, crate_);
    shots(&mut sim, &[gun], id);
    assert!(sim.world().entity(id).unwrap().is_down());
    let mut fastest: f64 = 0.0;
    let mut last = pos(&sim, crate_);
    for _ in 0..180 {
        sim.step(1);
        let now = pos(&sim, crate_);
        let d: f64 = (0..3)
            .map(|i| (now[i] - last[i]) * (now[i] - last[i]))
            .sum();
        fastest = fastest.max(d.sqrt() * 60.0);
        last = now;
    }
    println!("the crate went from {before:?} to {last:?}, at most {fastest} m/s");
    assert!(fastest < 2.0, "{fastest} m/s, from {before:?} to {last:?}");
}
