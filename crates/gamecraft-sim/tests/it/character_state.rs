//! A character's state read and written (`Sim::character_state`, `Sim::set_character_state`):
//! what a client that predicts its own character writes into a copy of its simulation when the
//! server's state differs (`docs/design/networking.md`, *Prediction and reconciliation*). A
//! state written into another simulation of the same world goes on as the original, to the bit.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Input, Sim, SimError};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};

fn world() -> (World, EntityId, EntityId) {
    let mut world = World::new("state", 5);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let walker = world
        .add_entity(EntityDraft {
            name: "walker".into(),
            position: [40.0, 0.0, 40.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let post = world
        .add_entity(EntityDraft {
            name: "post".into(),
            position: [10.0, 0.0, 10.0],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, walker, post)
}

fn walk(tick: u64) -> Input {
    Input {
        forward: 1.0,
        yaw_deg: tick as f64 * 0.5,
        ..Input::default()
    }
}

#[test]
fn a_state_written_into_another_simulation_goes_on_as_the_original() {
    let (world, walker, _) = world();
    let mut a = Sim::new(world.clone()).unwrap();
    for tick in 1..=40 {
        a.set_input(walker, walk(tick)).unwrap();
        a.step(1);
    }
    let state = a.character_state(walker).unwrap();
    assert!(state.body.grounded);
    assert!(state.position[2] != 40.0 || state.position[0] != 40.0);
    // Another simulation of the same world, standing still all along, takes the state.
    let mut b = Sim::new(world).unwrap();
    b.step(40);
    b.set_input(walker, walk(40)).unwrap();
    b.set_character_state(walker, &state).unwrap();
    assert_eq!(b.character_state(walker), Some(state));
    for tick in 41..=100 {
        a.set_input(walker, walk(tick)).unwrap();
        b.set_input(walker, walk(tick)).unwrap();
        a.step(1);
        b.step(1);
        assert_eq!(
            a.character_state(walker),
            b.character_state(walker),
            "tick {tick}"
        );
    }
}

#[test]
fn a_state_that_is_not_a_character_s_or_not_finite_is_refused_and_changes_nothing() {
    let (world, walker, post) = world();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let before = sim.character_state(walker).unwrap();
    assert_eq!(sim.character_state(post), None);
    assert!(matches!(
        sim.set_character_state(post, &before),
        Err(SimError::NotACharacter(_))
    ));
    assert!(matches!(
        sim.set_character_state(EntityId(999), &before),
        Err(SimError::NoEntity(_))
    ));
    for bad in [f64::NAN, f64::INFINITY] {
        let mut state = before;
        state.position[1] = bad;
        assert!(matches!(
            sim.set_character_state(walker, &state),
            Err(SimError::BadInput(_))
        ));
        let mut state = before;
        state.body.velocity[0] = bad;
        assert!(sim.set_character_state(walker, &state).is_err());
        let mut state = before;
        state.rotation_y_deg = bad;
        assert!(sim.set_character_state(walker, &state).is_err());
    }
    assert_eq!(sim.character_state(walker), Some(before));
}
