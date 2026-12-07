//! Aiming in the simulation: an input holding `aiming` narrows its launcher's cone of
//! dispersion by a stated share (`AIM_DISPERSION_SHARE`) and is part of the state hash; a shot
//! that is not aimed (no input holds `aiming`, or `sim.fire` fired it) disperses as before, so
//! a world and a script without the field keep every hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use crate::common;

use common::flat_world;
use gamecraft_math::Portable;
use gamecraft_sim::{AIM_DISPERSION_SHARE, Input, Sim};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Launcher, World};

/// The angle between two unit vectors, radians.
fn angle_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dot: f64 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    (cross.iter().map(|v| v * v).sum::<f64>().sqrt()).patan2(dot)
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let len = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    v.map(|x| x / len)
}

/// A world with one shooter whose launcher disperses widely (20 mrad), on flat ground.
fn world() -> (World, EntityId) {
    let mut w = flat_world(0.0);
    // No wind: the first tick of flight then only drops the shot, by the same for both.
    w.environment.wind_speed_mps = 0.0;
    let id = w
        .add_entity(EntityDraft {
            name: "shooter".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(crate::common::at_rest(Character {
                    eye_height_m: 1.6,
                    ..Character::default()
                })),
                Component::Launcher(Launcher {
                    dispersion_mrad: 20.0,
                    muzzle_velocity_mps: 800.0,
                    mass_kg: 0.01,
                    ballistic_coefficient: 200.0,
                    rate_s: 0.1,
                    magazine: 30,
                    reload_s: 2.0,
                    damage_per_joule: 0.05,
                    muzzle_height_m: 1.6,
                    max_flight_s: 10.0,
                    sound_range_m: 400.0,
                    sight_height_m: None,
                    zero_m: None,
                    diameter_mm: None,
                    penetrator: 1.0,
                    tissue_depth_m: None,
                    parts: None,
                    ejects: None,
                    drops: None,
                    sound_db: None,
                    fragmentation: None,
                    sound_event: None,
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, id)
}

/// The shooter fires one shot with `input` (its `aiming` as given): the direction the
/// projectile left in, as a unit vector, and the state hash after the tick.
fn shot(input: Input) -> ([f64; 3], u64) {
    let (w, id) = world();
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(id, input).unwrap();
    sim.step(2);
    let projectile = sim.projectiles().first().expect("a shot was fired");
    (unit(projectile.velocity), sim.state_hash())
}

fn aiming(aiming: bool) -> Input {
    Input {
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        fire: true,
        aiming,
        ..Input::default()
    }
}

#[test]
fn aiming_narrows_the_dispersion_by_the_stated_share_in_the_same_direction() {
    let (hip, _) = shot(aiming(false));
    let (aimed, _) = shot(aiming(true));
    // Gravity bends both shots down by the same amount in the tick they fly, so the share is
    // read off the horizontal offset, which it does not touch: the yaw of the cone's draw,
    // turned into the shot's yaw.
    let sideways = |v: [f64; 3]| v[0].patan2(-v[2]);
    let hip_side = sideways(hip);
    let aimed_side = sideways(aimed);
    assert!(hip_side.abs() > 1e-4, "the hip shot disperses: {hip_side}");
    assert!(
        aimed_side * hip_side > 0.0,
        "the same draw, the same side: {aimed_side} against {hip_side}"
    );
    let ratio = aimed_side / hip_side;
    assert!(
        (ratio - AIM_DISPERSION_SHARE).abs() < 1e-9,
        "hip {hip_side} rad, aimed {aimed_side} rad: share {ratio}"
    );
    // Pitched too: the aimed shot is nearer the axis altogether.
    let along = [0.0, 0.0, -1.0];
    assert!(
        angle_between(aimed, along) < angle_between(hip, along) / 2.0,
        "{} against {}",
        angle_between(aimed, along),
        angle_between(hip, along)
    );
}

#[test]
fn the_hash_moves_with_aiming_and_only_with_it() {
    let (_, hip_hash) = shot(aiming(false));
    let (_, aimed_hash) = shot(aiming(true));
    assert_ne!(hip_hash, aimed_hash, "aiming is part of the state");
    // Without the field the hash is the one a script always had: the same input, `aiming`
    // false, is the input the field never mentioned.
    let (w, id) = world();
    let mut plain = Sim::new(w.clone()).unwrap();
    plain.set_input(id, Input::default()).unwrap();
    plain.step(5);
    let mut explicit = Sim::new(w).unwrap();
    explicit
        .set_input(
            id,
            Input {
                aiming: false,
                ..Input::default()
            },
        )
        .unwrap();
    explicit.step(5);
    assert_eq!(plain.state_hash(), explicit.state_hash());
    explicit
        .set_input(
            id,
            Input {
                aiming: true,
                ..Input::default()
            },
        )
        .unwrap();
    assert_ne!(plain.state_hash(), explicit.state_hash());
    // Let go: back to the hash of the input that never aimed.
    explicit.set_input(id, Input::default()).unwrap();
    assert_eq!(plain.state_hash(), explicit.state_hash());
}

#[test]
fn a_shot_of_sim_fire_is_never_aimed() {
    let (w, id) = world();
    let mut held = Sim::new(w.clone()).unwrap();
    held.set_input(id, aiming(true)).unwrap();
    held.step(2);
    let held_dir = unit(held.projectiles()[0].velocity);
    let mut fired = Sim::new(w).unwrap();
    fired.step(1);
    fired.fire(id, None, None).unwrap();
    let fired_dir = unit(fired.projectiles()[0].velocity);
    let sideways = |v: [f64; 3]| v[0].patan2(-v[2]);
    assert!(
        sideways(fired_dir).abs() > sideways(held_dir).abs() * 2.0,
        "sim.fire disperses by the launcher's cone: {} against {}",
        sideways(fired_dir).abs(),
        sideways(held_dir).abs()
    );
}
