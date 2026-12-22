//! Held back in a character that does not walk the mesh (`gamecraft_sim::held_back`;
//! `docs/design/navigation.md`, *Held back by what the mesh does not know*): a character
//! driven by input (a player's, an agent's) that pushes into a wall is held by it after the
//! engine's second, and the `nav.held` event says so once; one that walks freely is never
//! held, and one that stands still by choice is never held, wall or no wall; one that walks
//! straight to a point behind a wall (a behaviour with `path: straight`) is held after the
//! seconds of its `held` block; and a hold ends by progress.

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
use gamecraft_sim::{Event, EventKind, Input, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, HeldRule, ShapeKind,
    WalkStyle, World,
};

/// A solid wall across the north, its south face 2.5 m from the origin: a character at the
/// origin walking north (yaw 0) reaches it and is held by it.
fn wall_world() -> (World, EntityId) {
    let mut w = flat_world(0.0);
    let wall = add_shape(
        &mut w,
        ShapeKind::Box,
        [6.0, 3.0, 1.0],
        [0.0, 1.5, -3.0],
        0.0,
        true,
    );
    (w, wall)
}

/// A character with a behaviour that walks straight to one point and stays there.
fn add_straight(w: &mut World, at: [f64; 3], held: Option<HeldRule>) -> EntityId {
    w.add_entity(EntityDraft {
        name: "walker".to_string(),
        position: at,
        components: vec![
            Component::Character(Character::default()),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Patrol,
                route: vec![[0.0, -10.0]],
                path: WalkStyle::Straight,
                held,
                ..Behaviour::default()
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Steps `ticks` one at a time and returns the tick (from 1) at which `who` was first held,
/// with what was said then; `None` when it never was. The `nav.held` events are counted.
fn first_held(sim: &mut Sim, who: EntityId, ticks: u32) -> (Option<(u32, Option<EntityId>)>, u32) {
    let mut first = None;
    let mut raised = 0;
    for tick in 1..=ticks {
        sim.step(1);
        for Event { kind, .. } in sim.take_events() {
            if let EventKind::NavHeld { who: of, .. } = kind
                && of == who
            {
                raised += 1;
            }
        }
        if first.is_none()
            && let Some(held) = sim.held_back(who)
        {
            first = Some((tick, held.by));
        }
    }
    (first, raised)
}

#[test]
fn a_character_driven_by_input_pushing_into_a_wall_is_held_by_it_after_a_second() {
    let (mut w, wall) = wall_world();
    let hero = add_character(&mut w, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let _ = sim.take_events();
    sim.set_input(hero, walk(0.0)).unwrap();
    // 2.2 m to the wall at 1.6 m/s is 1.4 s; a second against it without progress, then it
    // says so: by the wall, once.
    let (first, raised) = first_held(&mut sim, hero, 200);
    let (at, by) = first.expect("never held by the wall it pushes against");
    assert_eq!(by, Some(wall));
    assert!(
        (138..=150).contains(&at),
        "held at tick {at}, not about a second after it reached the wall"
    );
    assert_eq!(raised, 1, "one `nav.held` event for one hold");
    // It is still held while it pushes, and it stands against the wall.
    let held = sim.held_back(hero).expect("still held while it pushes");
    assert_eq!(held.by, Some(wall));
    assert!(pos(&sim, hero)[2] <= -2.19, "{:?}", pos(&sim, hero));
    assert!(!held.blocker_on_its_way, "a wall is not on its way");
}

#[test]
fn a_character_without_a_behaviour_is_held_at_the_sixtieth_tick_without_progress() {
    let (mut w, wall) = wall_world();
    // Touching the wall from the first tick on: every tick is one without progress.
    let hero = add_character(&mut w, [0.0, 0.0, -2.2]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(hero, walk(0.0)).unwrap();
    let mut held_at = None;
    for tick in 1..=70u32 {
        sim.step(1);
        if held_at.is_none()
            && let Some(held) = sim.held_back(hero)
        {
            held_at = Some((tick, held.by, held.since));
        }
    }
    let (at, by, since) = held_at.expect("never held");
    assert_eq!(
        (at, by),
        (60, Some(wall)),
        "the engine's second is 60 ticks"
    );
    assert_eq!(
        since,
        60 + 1,
        "the tick of the step that held it (one settled first)"
    );
}

#[test]
fn a_character_walking_freely_is_never_held() {
    let mut w = flat_world(0.0);
    let hero = add_character(&mut w, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(hero, walk(0.0)).unwrap();
    let (first, raised) = first_held(&mut sim, hero, 300);
    assert_eq!(first, None, "nobody holds a character on open ground");
    assert_eq!(raised, 0);
    assert!(pos(&sim, hero)[2] < -7.9, "{:?}", pos(&sim, hero));
}

#[test]
fn a_character_standing_still_by_choice_is_never_held() {
    // Against the wall, with no input at all, and with the stick at 0: standing is not a
    // tick without progress.
    for stick in [None, Some(Input::default())] {
        let (mut w, _wall) = wall_world();
        let hero = add_character(&mut w, [0.0, 0.0, -2.2]);
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        let with_stick = stick.is_some();
        if let Some(stick) = stick {
            sim.set_input(hero, stick).unwrap();
        }
        sim.step(240);
        assert!(
            sim.held_back(hero).is_none(),
            "standing still by choice (a stored input: {with_stick}) is not held"
        );
        assert!(sim.held_backs().next().is_none());
        assert!(sim.stalls().next().is_none());
    }
}

#[test]
fn a_straight_walk_to_a_point_behind_a_wall_is_held_by_it_after_its_rules_seconds() {
    for (after_s, from, to) in [(0.5, 108, 120), (1.0, 138, 150)] {
        let (mut w, wall) = wall_world();
        let walker = add_straight(
            &mut w,
            [0.0, 0.0, 0.0],
            Some(HeldRule {
                after_s,
                ..HeldRule::default()
            }),
        );
        let mut sim = Sim::new(w).unwrap();
        settle(&mut sim);
        let _ = sim.take_events();
        let (first, raised) = first_held(&mut sim, walker, 200);
        let (at, by) = first.expect("never held by the wall it was sent through");
        assert_eq!(by, Some(wall));
        assert_eq!(raised, 1);
        assert!(
            (from..=to).contains(&at),
            "with after_s {after_s}: held at tick {at}, not in {from}..={to}"
        );
        // It walks on trying: nothing fails a straight order, and no plan is handed it.
        assert!(sim.walk(walker).is_none());
        assert!(sim.steer(walker).is_none());
        assert!(pos(&sim, walker)[2] <= -2.19, "{:?}", pos(&sim, walker));
    }
}

#[test]
fn a_hold_ends_by_progress() {
    let (mut w, _wall) = wall_world();
    let hero = add_character(&mut w, [0.0, 0.0, -2.2]);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    sim.set_input(hero, walk(0.0)).unwrap();
    let (first, _) = first_held(&mut sim, hero, 90);
    assert!(first.is_some(), "held first");
    // It turns round and walks off: as many good ticks as the rule waited, and the hold is
    // over.
    sim.set_input(hero, walk(180.0)).unwrap();
    let mut over_at = None;
    for tick in 1..=90u32 {
        sim.step(1);
        if sim.held_back(hero).is_none() {
            over_at = Some(tick);
            break;
        }
    }
    let over_at = over_at.expect("the hold never ended");
    assert_eq!(
        over_at, 60,
        "a hold ends after as many good ticks as it took to begin"
    );
    assert!(sim.stalls().next().is_none());
}
