//! A lying body is where it lies, for everything that asks (`docs/decisions.md`, 2026-12-28).
//! A man who is down sees from his head where it lies and is seen where his chest lies, and a
//! shot is heard from the head of a body that lies. The default character is 1.8 m tall and
//! 0.3 m wide.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character_with, add_shape, flat_world, health, settle};
use gamecraft_sim::aim::aim_point_at;
use gamecraft_sim::{Event, EventKind, Input, Sim, SoundKind, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, ShapeKind, Sound, World,
};

// ---------------------------------------------------------------------------------------------
// Lying bodies

/// A character at `at`, facing `yaw_deg`, that lies where the simulation lays a body that is
/// down without a `collapse` block: on its left side, its head 1.8 m to the left of its feet,
/// its axis 0.3 m up.
fn dead_at(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    let id = add_character_with(world, at, Character::default());
    let entity = world.entity_mut(id).unwrap();
    entity.rotation_y_deg = yaw_deg;
    entity.set_component(Component::Health(health(0.0)));
    id
}

/// A wall `height_m` high and `thick` thick along z from `z0` to `z1` at `x`.
fn wall(world: &mut World, x: f64, z0: f64, z1: f64, height_m: f64, thick: f64) -> EntityId {
    add_shape(
        world,
        ShapeKind::Box,
        [thick, height_m, (z1 - z0).abs()],
        [x, 0.0, 0.5 * (z0 + z1)],
        0.0,
        true,
    )
}

fn prone_at(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    let id = add_character_with(world, at, Character::default());
    world.entity_mut(id).unwrap().rotation_y_deg = yaw_deg;
    id
}

/// Puts `id` prone by will, facing `yaw_deg`: on the ground along its facing, its head end
/// 1.2 m ahead of its feet, 0.33 m up.
fn lie_down(sim: &mut Sim, id: EntityId, yaw_deg: f64) {
    let prone = Input {
        stance: Stance::Prone,
        stance_height: 1.0,
        yaw_deg,
        ..Input::default()
    };
    sim.set_input(id, prone.clone()).unwrap();
    sim.step(240);
    assert!(sim.posture(id).unwrap().lying() > 0.999);
}

// ---------------------------------------------------------------------------------------------
// Eyes and chests (E1-E4)

/// A man down without a `collapse` block lies on his left side: feet at the origin facing
/// north, his head 1.8 m to the west, 0.3 m up, his eyes 1.65 m from his feet. A wall stands
/// half a metre west of his feet from half a metre north of him: from his head, west of it, he
/// sees the man to the north-west, whom the wall hid from where he stood; the man to the
/// north-east, whom he saw from where he stood, the wall now hides; and the man to the north
/// does not see him, whose chest the wall hides where it lies.
#[test]
fn a_man_who_is_down_sees_from_his_head_where_it_lies() {
    let mut world = flat_world(0.0);
    let down = dead_at(&mut world, [0.0, 0.0, 0.0], 0.0);
    wall(&mut world, -0.5, -5.0, -0.5, 2.0, 0.2);
    let west = add_character_with(&mut world, [-2.0, 0.0, -4.0], Character::default());
    let east = add_character_with(&mut world, [1.0, 0.0, -4.0], Character::default());
    let north = add_character_with(&mut world, [0.0, 0.0, -4.0], Character::default());
    world.entity_mut(north).unwrap().rotation_y_deg = 180.0;
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let eye = sim.eye(down).unwrap();
    assert!(
        (eye[0] + 1.65).abs() < 1e-9 && (eye[1] - 0.3).abs() < 1e-9 && eye[2].abs() < 1e-9,
        "the eye of a body that is down is where its head lies: {eye:?}"
    );
    assert!(
        sim.sees(down, west),
        "from his head past the wall's end he sees the man to the north-west"
    );
    assert!(
        !sim.sees(down, east),
        "the wall stands between his head and the man to the north-east"
    );
    // He is seen where his chest lies, 1.17 m from his feet along his side, 0.3 m up: behind
    // the wall, the man to the north does not see him.
    assert!(!sim.sees(north, down), "seen through the wall");
    // A shot aimed at him by name aims where his chest lies.
    let entity = sim.world().entity(down).unwrap().clone();
    let at = aim_point_at(&entity, sim.posture(down).unwrap());
    assert!(
        (at[0] + 1.17).abs() < 1e-9 && (at[1] - 0.3).abs() < 1e-9,
        "aimed at {at:?}"
    );
}

/// A body that fell by its `collapse` block lies in its box: its chest is on the ground where
/// the box is, not a metre up over its feet. Behind a wall high enough to hide a body on the
/// ground, it is not seen.
#[test]
fn the_chest_of_a_fallen_body_is_where_it_lies() {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    // Shot from behind, he falls north of his feet: his box lies on the ground from the origin
    // to 1.8 m north.
    let man = add_character_with(&mut world, [0.0, 0.0, 0.0], Character::falling());
    world
        .entity_mut(man)
        .unwrap()
        .set_component(Component::Health(health(100.0)));
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, 0.36],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    // A wall 1.1 m high across x at z = 1: it hides a body on the ground, not a standing one's
    // chest 1.17 m up over its feet, seen from 2 m further south.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [6.0, 1.1, 0.2],
        [0.0, 0.0, 1.0],
        0.0,
        true,
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(sim.world().entity(man).unwrap().is_down());
    let laid = sim.posture(man).unwrap().laid.expect("it fell");
    assert!(laid.up[1] < 0.3, "it lies on the ground: {:?}", laid.up);
    let mut next = sim.world().clone();
    let enemy = add_character_with(&mut next, [0.0, 0.0, 3.0], Character::default());
    sim.replace_world(next).unwrap();
    assert!(
        !sim.sees(enemy, man),
        "seen over the wall by a chest nobody left standing"
    );
}

// ---------------------------------------------------------------------------------------------
// Blasts: a shot is heard from the head of a body that lies (B1)

/// The blast `listener` heard: the muzzle report, not the crack that reaches the ear first.
fn blast_heard_by(events: &[Event], listener: EntityId) -> Option<(SoundKind, f64, f64)> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::Heard {
            who: Some(who),
            kind: Some(kind),
            level_db: Some(level_db),
            distance_m: Some(distance_m),
            ..
        } if *who == listener && *kind == SoundKind::Blast => Some((*kind, *level_db, *distance_m)),
        _ => None,
    })
}

/// A man prone by will lies along x facing east, his feet at x = -1.2 and his head at the
/// origin; a gun fires 5 m south of his head, and a wall stands between the gun and his head
/// only: the line to his feet passes west of it. The shot reaches his ear from where his head
/// lies, through the wall.
#[test]
fn a_prone_man_hears_a_shot_from_his_head_where_it_lies() {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    world.sound = Some(Sound {
        air_db_per_km: 0.0,
        solid_db: 20.0,
        ..Sound::default()
    });
    let prone = prone_at(&mut world, [-1.2, 0.0, 0.0], 270.0);
    // The wall: 0.6 m wide about x = 0, at z = -2.5.
    wall(&mut world, 0.0, -2.55, -2.45, 2.0, 0.6);
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, -5.0],
            components: vec![Component::Launcher(Launcher {
                max_flight_s: 0.01,
                rate_s: 1000.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    lie_down(&mut sim, prone, 270.0);
    let head = sim.eye(prone).unwrap();
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(80.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..900 {
        sim.step(1);
        events.extend(
            sim.take_events()
                .into_iter()
                .filter(|e| matches!(e.kind, EventKind::Heard { .. })),
        );
    }
    let (kind, level_db, distance_m) = blast_heard_by(&events, prone).expect("he hears the shot");
    assert_eq!(kind, SoundKind::Blast);
    let muzzle = [0.0, 1.5, -5.0];
    let to_head = {
        let d = [
            head[0] - muzzle[0],
            head[1] - muzzle[1],
            head[2] - muzzle[2],
        ];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    assert!(
        (distance_m - to_head).abs() < 0.05,
        "heard from {distance_m} m: the head lies {to_head} m from the muzzle"
    );
    // Through the wall: 20 dB less than the open would give.
    assert!(
        level_db < 135.0,
        "the wall stood between the gun and his head: {level_db} dB at his ear"
    );
}
