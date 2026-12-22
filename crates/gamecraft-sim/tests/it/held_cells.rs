//! The held check through the list by cell of the tick says what a walk over every character
//! says (`gamecraft_sim::held_back`, `HeldLookup`; 2026-12-22). Sixteen characters that walk
//! the mesh are sent home through a row of characters that stand, with a gap in the middle
//! of the row: they are held by those that stand and by each other, for most of the run. A
//! hundred and twenty more stand far away, in the open: the walk looks at them for every
//! character that stalled, the list never. Through the list and by the walk, every tick says
//! the same holds, by the same characters, and the run ends on the same hash; the list looks
//! at a fraction of the characters to say it. Who waits for whom is the walk's own reading
//! in both (`OnTheWay` is not the list's): a queue held by one still on its way is pinned by
//! `held.rs` of the engine's `it` suite, which runs with the list.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, settle};
use gamecraft_sim::held_back::{HeldBack, HeldLookup};
use gamecraft_sim::{Sim, TICK_HZ};
use gamecraft_world::{
    Behaviour, BehaviourMode, Component, EntityDraft, EntityId, Launcher, ShapeKind, WalkStyle,
    World,
};

/// The home seekers: two rows of eight.
const COLUMNS: usize = 8;
/// The characters that stand, in a row across the room: a metre apart, so a disc does not
/// pass between two of them, and none in the middle two metres: the gap the home seekers
/// queue up for.
const STANDERS: usize = 10;
/// The characters that stand far from the room, in the open: ten rows of twelve, two metres
/// apart. They never move and are never held: they are there to be looked at, or not.
const BYSTANDERS: [usize; 2] = [12, 10];
/// How long the run is: twenty seconds.
const TICKS: usize = 20 * TICK_HZ as usize;

/// A character that walks the mesh and goes home when it hears a shot.
fn home_seeker() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Idle,
        path: WalkStyle::Nav,
        search_s: 0.0,
        ..Behaviour::default()
    }
}

fn add(w: &mut World, name: &str, at: [f64; 3], behaviour: Behaviour) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components: vec![
            Component::Character(Default::default()),
            Component::Behaviour(behaviour),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The `x` of column `c` of the seekers.
fn column(c: usize) -> f64 {
    -5.25 + 1.5 * c as f64
}

/// The `x` of the stander `s`: five on each side of the gap.
fn stander_x(s: usize) -> f64 {
    if s < STANDERS / 2 {
        -(STANDERS as f64 / 2.0) + s as f64
    } else {
        1.0 + (s - STANDERS / 2) as f64
    }
}

/// A room 14 m square: sixteen home seekers whose homes are its north half (two rows of
/// eight), ten characters that stand in a row across its middle with no behaviour, a gun in
/// its south half, and the bystanders a hundred metres east and south of it.
fn room() -> (World, Vec<EntityId>, Vec<EntityId>, EntityId) {
    let mut w = flat_world(0.0);
    for (size, at) in [
        ([14.0, 3.0, 1.0], [0.0, 1.5, -6.5]),
        ([14.0, 3.0, 1.0], [0.0, 1.5, 6.5]),
        ([1.0, 3.0, 14.0], [-6.5, 1.5, 0.0]),
        ([1.0, 3.0, 14.0], [6.5, 1.5, 0.0]),
    ] {
        add_shape(&mut w, ShapeKind::Box, size, at, 0.0, true);
    }
    let mut seekers = Vec::new();
    for z in [-4.5, -3.0] {
        for c in 0..COLUMNS {
            seekers.push(add(
                &mut w,
                &format!("seeker {}", seekers.len() + 1),
                [column(c), 0.0, z],
                home_seeker(),
            ));
        }
    }
    let mut standers = Vec::new();
    for s in 0..STANDERS {
        standers.push(add_character(&mut w, [stander_x(s), 0.0, 0.0]));
    }
    for row in 0..BYSTANDERS[1] {
        for col in 0..BYSTANDERS[0] {
            standers.push(add_character(
                &mut w,
                [100.0 + 2.0 * col as f64, 0.0, 100.0 + 2.0 * row as f64],
            ));
        }
    }
    let gun = w
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, 5.5],
            components: vec![Component::Launcher(Launcher::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, seekers, standers, gun)
}

/// What a run came to.
struct Ran {
    /// Who was held back at every tick, and by what.
    holds: Vec<Vec<(EntityId, HeldBack)>>,
    /// The state hash at the end.
    hash: u64,
    /// The characters the held check looked at over the run, and the members of the index
    /// and the solids it tried.
    looks: u64,
    solid_tests: u64,
    /// The ticks in which somebody was held by a character, and the ticks in which somebody
    /// waited for a character still on its way.
    by_a_character: usize,
    waiting_for_one_on_its_way: usize,
    /// How many were held at the end.
    held_at_the_end: usize,
}

/// The seekers sent to the south half of the room by hand (their homes stay where they
/// stood), the gun fired, and the room played for [`TICKS`] with the held check finding the
/// characters around a stalled one as `lookup` says.
fn play(lookup: HeldLookup) -> Ran {
    let (w, seekers, _standers, gun) = room();
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let mut next = sim.world().clone();
    for (n, &id) in seekers.iter().enumerate() {
        let (c, row) = (n % COLUMNS, n / COLUMNS);
        next.entity_mut(id).unwrap().position = [column(c), 0.0, 3.0 + 1.5 * row as f64];
    }
    sim.replace_world(next).unwrap();
    sim.set_held_lookup(lookup);
    assert_eq!(sim.held_lookup(), lookup);
    sim.fire(gun, None, None).unwrap();
    let _ = sim.take_events();
    let mut holds = Vec::with_capacity(TICKS);
    let (mut by_a_character, mut waiting) = (0, 0);
    for _ in 0..TICKS {
        sim.step(1);
        let _ = sim.take_events();
        let now: Vec<(EntityId, HeldBack)> =
            sim.held_backs().map(|(id, held)| (id, *held)).collect();
        by_a_character += usize::from(now.iter().any(|(_, held)| {
            held.by.is_some_and(|by| {
                sim.world()
                    .entity(by)
                    .is_some_and(|e| e.character().is_some())
            })
        }));
        waiting += usize::from(now.iter().any(|(_, held)| held.blocker_on_its_way));
        holds.push(now);
    }
    let held_at_the_end = sim.held_backs().count();
    Ran {
        holds,
        hash: sim.state_hash(),
        looks: sim.held_looks(),
        solid_tests: sim.held_solid_tests(),
        by_a_character,
        waiting_for_one_on_its_way: waiting,
        held_at_the_end,
    }
}

#[test]
fn the_list_by_cell_and_the_walk_say_the_same_holds() {
    let cells = play(HeldLookup::Cells);
    let walk = play(HeldLookup::Walk);
    println!(
        "the room, {} characters in all, for {TICKS} ticks: held by a character in {} ticks, \
         waiting for one on its way in {}, {} held at the end; the held check looked at {} \
         characters through the list and {} by the walk (a {:.1}th), and tried {} and {} \
         members of the index and solids",
        COLUMNS * 2 + STANDERS + BYSTANDERS[0] * BYSTANDERS[1],
        cells.by_a_character,
        cells.waiting_for_one_on_its_way,
        cells.held_at_the_end,
        cells.looks,
        walk.looks,
        walk.looks as f64 / cells.looks as f64,
        cells.solid_tests,
        walk.solid_tests
    );
    // The crowd does what the test needs it to: it is held by characters, characters that
    // stand and characters that walk, for most of the run.
    assert!(
        cells.by_a_character >= TICKS / 2,
        "{} ticks held by a character",
        cells.by_a_character
    );
    assert!(cells.held_at_the_end > 0, "nobody held at the end");
    // The same holds, tick by tick, by the same characters, and the same hash.
    assert_eq!(cells.holds.len(), TICKS);
    for (tick, (a, b)) in cells.holds.iter().zip(&walk.holds).enumerate() {
        assert_eq!(a, b, "tick {}", tick + 1);
    }
    assert_eq!(cells.hash, walk.hash, "the state hash");
    assert_eq!(cells.solid_tests, walk.solid_tests, "the solids tried");
    // The list looks at fewer characters: not every one of the world for each that stalled.
    // With 146 characters and a dozen stalled, a fifth: the listing of the tick is one look
    // at every character, and each stalled one looks at the crowd around it.
    assert!(
        cells.looks * 3 < walk.looks,
        "{} looks through the list, {} by the walk",
        cells.looks,
        walk.looks
    );
}
