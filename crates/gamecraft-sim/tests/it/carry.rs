//! What the picture reads of the weapon a character holds (`docs/design/held-weapon.md`, *A
//! visible reload*): the reload under way as a share of its own time, following the reload's
//! ticks. It reads what the simulation keeps; it adds no state, so no hash moves.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{DT, Input, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Terrain, TerrainSource, World,
};

/// A rifle of three rounds, one every 0.1 s, reloaded in 2 s.
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 3,
        reload_s: 2.0,
        max_flight_s: 2.0,
        ..Launcher::default()
    }
}

fn world() -> World {
    let mut w = World::new("carry", 61);
    w.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.add_entity(EntityDraft {
        name: "rifleman".into(),
        components: vec![
            Component::Character(Character::default()),
            Component::Launcher(rifle()),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn named(w: &World, name: &str) -> EntityId {
    w.entities().find(|e| e.name == name).unwrap().id
}

/// Steps one tick.
fn step(sim: &mut Sim) {
    sim.step(1);
    let _ = sim.take_events();
    sim.take_fired();
}

#[test]
fn the_phase_follows_the_reload_s_ticks() {
    let w = world();
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.reload_of(id), None, "nothing is under way at the start");
    sim.set_input(
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    // Three rounds, one every 0.1 s (six ticks): the last starts the reload.
    let mut shots = 0;
    while !sim.magazine_of(id).unwrap().reloading && shots < 30 {
        step(&mut sim);
        shots += 1;
    }
    assert_eq!(shots, 13, "the third shot went at tick 13");
    sim.set_input(
        id,
        Input {
            fire: false,
            ..Input::default()
        },
    )
    .unwrap();
    let magazine = sim.magazine_of(id).unwrap();
    assert!(magazine.reloading, "the magazine ran empty: {magazine:?}");
    // The reload of a plain launcher takes `reload_s` where that is longer than the rate:
    // 2 s is 120 ticks.
    let total_ticks = 120u32;
    let mut phases = Vec::new();
    for counted in 0..total_ticks {
        let reload = sim
            .reload_of(id)
            .unwrap_or_else(|| panic!("the reload is under way after {counted} ticks"));
        assert_eq!(
            reload.total_s, 2.0,
            "reload_s, as the plain launcher reloads"
        );
        assert!(reload.empty, "the weapon ran empty");
        let expected = counted as f64 * DT / 2.0;
        assert!(
            (reload.done - expected).abs() < 1e-9,
            "after {counted} ticks the phase is {}, not {expected}",
            reload.done
        );
        assert!(
            (reload.left_s - (2.0 - counted as f64 * DT)).abs() < 1e-9,
            "after {counted} ticks {} s are left",
            reload.left_s
        );
        phases.push(reload.done);
        step(&mut sim);
    }
    assert!(
        phases.last().unwrap() > &0.99,
        "the last phase is nearly the end: {:?}",
        phases.last()
    );
    assert!(
        phases.windows(2).all(|p| p[0] < p[1]),
        "the phase only grows"
    );
    assert_eq!(sim.reload_of(id), None, "the reload is over");
    assert_eq!(sim.magazine_of(id).unwrap().left, 3, "the magazine is full");
}

#[test]
fn a_launcher_that_waits_after_a_shot_is_not_reloading() {
    let w = world();
    let id = named(&w, "rifleman");
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    step(&mut sim);
    sim.set_input(
        id,
        Input {
            fire: false,
            ..Input::default()
        },
    )
    .unwrap();
    let magazine = sim.magazine_of(id).unwrap();
    assert_eq!(magazine.left, 2, "one round went");
    assert!(magazine.ready_in_s > 0.0, "it waits for its cycle");
    assert_eq!(
        sim.reload_of(id),
        None,
        "the wait of the cycle is no reload"
    );
}
