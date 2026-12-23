//! What a held character costs a tick, counted (AGENTS.md rule 18): 1, 10 and 100
//! characters, each pushing into a wall of a world full of walls for 600 ticks.
//!
//! The counters are the ones there are: walks over the entity store
//! (`gamecraft_world::entity_walks`), the solids the characters' steps test
//! (`TickWork::solid_tests`: the rounds of pushing out of the solids around, the tries of a
//! step up), the physics' own work (`physics::Work`), and two for the held check itself
//! (`TickWork::held_looks`, `TickWork::held_solid_tests`; 2026-12-22). Two things are held
//! to. The cost of a held character does not grow with the number of held characters: a tick
//! costs each at most a named constant of every count, the same for 1, 10 and 100. And it
//! does not grow with time: the last 60 of the 600 ticks cost no more than the first 60.
//! `nav.held` is raised once a hold, however long the hold lasts.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, settle, walk};
use gamecraft_sim::physics::Work;
use gamecraft_sim::{Event, EventKind, Sim};
use gamecraft_world::{
    Body, Character, Component, Entity, EntityDraft, EntityId, Shape, ShapeKind, World,
    entity_walks,
};

/// How long every character pushes: ten seconds.
const TICKS: usize = 600;
/// The first and the last stretch of the run that are compared: a second each.
const WINDOW: usize = 60;
/// The ticks without progress after which a character without a behaviour is held: the
/// engine's second (`gamecraft_world::HeldRule::default()`).
const HELD_AFTER_TICKS: u64 = 60;
/// A tick is stepped to settle new bodies before the input begins, so the tick of the
/// sixtieth without progress is one more.
const SETTLE_TICKS: u64 = 1;
/// A lane of the lattice, metres: the room a character stands in is as wide.
const LANE_M: f64 = 8.0;
/// A wall of the lattice, metres: 3 high and 0.3 thick.
const WALL_H_M: f64 = 3.0;
const WALL_T_M: f64 = 0.3;
/// The rooms of the lattice a side: 100 rooms of walls, 83 m square, on the 256 m of flat
/// ground.
const ROOMS: usize = 10;
/// The radius of a default character's disc.
fn radius_m() -> f64 {
    Character::default().radius_m
}

/// Most solids the steps of a held character may test in a tick, in this world. The step
/// wants to go into the wall and is pushed out of it: two rounds over every wall the index
/// finds in the cells around the character (32 m cells: from 8 walls around the corner room
/// to some 45 where two cells lie about a room), and a look at each for a step up. Measured:
/// 24 a character a tick with 1 held, 46 with 10 and 136 with 100.
const MAX_SOLID_TESTS_PER_HELD_TICK: u64 = 200;
/// Most characters the held check may look at for a held character in a tick. A tick in
/// which somebody makes no progress lists the characters by cell once (a look at every
/// character: one a held character here, where everybody is held), and each then looks at
/// those in the cells around it: only itself here, each stands alone in its room. Measured:
/// 2 a character a tick with 1, 10 and 100 held. Before the list (2026-12-22) the check
/// walked every character for each that stalled: 1, 10 and 100.
const MAX_HELD_LOOKS_PER_HELD_TICK: u64 = 4;
/// Most members of the index and solids the held check may look at and try for a held
/// character in a tick: those around the step it wanted, as the step's own. Measured: 17 a
/// character a tick with 1 held, 33 with 10 and 68 with 100.
const MAX_HELD_SOLID_TESTS_PER_HELD_TICK: u64 = 100;
/// Walks over the entity store a tick may make, however many are held: none. A tick reads
/// its characters from its own lists.
const MAX_WALKS_PER_TICK: u64 = 0;

/// The lattice's pitch: a lane and the wall after it.
fn pitch() -> f64 {
    LANE_M + WALL_T_M
}

/// Where the lattice begins: it is centred on the origin.
fn first() -> f64 {
    -(ROOMS as f64) * pitch() / 2.0
}

/// A world full of walls: a lattice of 100 closed rooms, 8 m wide, their walls 3 m high and
/// 0.3 m thick, each stretch between two crossings a box of its own (220 of them), on flat
/// ground.
fn walled_world() -> World {
    let mut world = flat_world(0.0);
    for line in 0..=ROOMS {
        for stretch in 0..ROOMS {
            // A wall along x on the line `line`, from crossing `stretch` to the next.
            add_shape(
                &mut world,
                ShapeKind::Box,
                [pitch(), WALL_H_M, WALL_T_M],
                [
                    first() + (stretch as f64 + 0.5) * pitch(),
                    WALL_H_M / 2.0,
                    first() + line as f64 * pitch(),
                ],
                0.0,
                true,
            );
            // A wall along z on the line `line`.
            add_shape(
                &mut world,
                ShapeKind::Box,
                [WALL_T_M, WALL_H_M, pitch()],
                [
                    first() + line as f64 * pitch(),
                    WALL_H_M / 2.0,
                    first() + (stretch as f64 + 0.5) * pitch(),
                ],
                0.0,
                true,
            );
        }
    }
    world
}

/// Where character `n` stands: in the room `n` of the lattice (a row of rooms at a time),
/// touching the south face of the room's north wall, which it walks into.
fn against_the_wall(n: usize) -> [f64; 3] {
    let (column, row) = (n % ROOMS, n / ROOMS);
    [
        first() + (column as f64 + 0.5) * pitch(),
        0.0,
        first() + row as f64 * pitch() + WALL_T_M / 2.0 + radius_m(),
    ]
}

/// The middle of the room `n`.
fn mid_room(n: usize) -> [f64; 3] {
    let (column, row) = (n % ROOMS, n / ROOMS);
    [
        first() + (column as f64 + 0.5) * pitch(),
        0.0,
        first() + (row as f64 + 0.5) * pitch(),
    ]
}

/// What one tick was counted at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counted {
    /// Walks over the entity store in the tick.
    walks: u64,
    /// The solids the characters' steps tested.
    solid_tests: u64,
    /// The characters the held check looked at.
    held_looks: u64,
    /// The members of the index the held check looked at and the solids it tried.
    held_solid_tests: u64,
    /// The physics' work.
    physics: Work,
}

/// What a run of `held` characters pushing for [`TICKS`] ticks came to.
struct Played {
    /// The characters, and the wall each pushes into.
    held: Vec<(EntityId, EntityId)>,
    /// Every tick's counts, from the first.
    ticks: Vec<Counted>,
    /// The `nav.held` events: the tick, who, and by what.
    events: Vec<(u64, EntityId, Option<EntityId>)>,
    /// Whether the other counts of the tick were zero in every tick: the characters the
    /// projectiles tested, the tasks looked at, the cover cast and weighed, the water.
    rest_zero: bool,
    /// The simulation at the end.
    sim: Sim,
}

/// Plays the world once with `held` characters: each stands touching a wall from the first
/// tick and walks into it (yaw 0, north), so every tick is one without progress.
fn play(held: usize) -> Played {
    let mut world = walled_world();
    let mut characters = Vec::new();
    for n in 0..held {
        let at = against_the_wall(n);
        let id = add_character(&mut world, at);
        // The wall it walks into: the box on the room's north line, the nearest entity.
        let wall = world
            .entities()
            .filter(|e| e.shape().is_some())
            .min_by(|a, b| {
                let far = |e: &Entity| {
                    let (dx, dz) = (e.position[0] - at[0], e.position[2] - at[2]);
                    dx * dx + dz * dz
                };
                far(a).total_cmp(&far(b))
            })
            .expect("the walls")
            .id;
        characters.push((id, wall));
    }
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let _ = sim.take_events();
    for &(id, _) in &characters {
        sim.set_input(id, walk(0.0)).unwrap();
    }
    let mut ticks = Vec::with_capacity(TICKS);
    let mut events = Vec::new();
    let mut rest_zero = true;
    for _ in 0..TICKS {
        let before = entity_walks();
        sim.step(1);
        let work = sim.tick_work();
        ticks.push(Counted {
            walks: entity_walks() - before,
            solid_tests: work.solid_tests,
            held_looks: work.held_looks,
            held_solid_tests: work.held_solid_tests,
            physics: work.physics,
        });
        rest_zero &= work.character_tests == 0
            && work.task_looks == 0
            && work.cover_rays == 0
            && work.cover_weighs == 0
            && work.runoff_cells == 0
            && work.runoff_visits == 0;
        for Event { tick, kind, .. } in sim.take_events() {
            if let EventKind::NavHeld { who, target, .. } = kind {
                events.push((tick, who, target));
            }
        }
    }
    Played {
        held: characters,
        ticks,
        events,
        rest_zero,
        sim,
    }
}

type Count = dyn Fn(&Counted) -> u64;

/// The most a count stands at in the ticks, a held character a tick (rounded up).
fn most_a_held(ticks: &[Counted], held: usize, of: &Count) -> u64 {
    let held = u64::try_from(held).unwrap();
    ticks
        .iter()
        .map(|t| of(t).div_ceil(held))
        .max()
        .unwrap_or(0)
}

/// The counts of the run, one line for the report.
fn report(held: usize, played: &Played) {
    let ticks = &played.ticks;
    let per = |of: &Count| ticks.iter().map(of).sum::<u64>() as f64 / (held * TICKS) as f64;
    let most = |of: &Count| most_a_held(ticks, held, of);
    println!(
        "held: {held} characters pushing into a wall for {TICKS} ticks. A tick, a character: \
         {:.0} solid tests (at most {}), {:.2} characters looked at by the held check (at most \
         {}), {:.0} members of the index and solids tried by it (at most {}), {:.3} walks of \
         the entity store (at most {})",
        per(&|t| t.solid_tests),
        most(&|t| t.solid_tests),
        per(&|t| t.held_looks),
        most(&|t| t.held_looks),
        per(&|t| t.held_solid_tests),
        most(&|t| t.held_solid_tests),
        per(&|t| t.walks),
        most(&|t| t.walks),
    );
    // What a whole tick cost, in the first 60 ticks and in the last 60.
    for (name, of) in COUNTS {
        let (a, b): (u64, u64) = (
            ticks[..WINDOW].iter().map(of).sum(),
            ticks[TICKS - WINDOW..].iter().map(of).sum(),
        );
        println!(
            "  {name}, a whole tick: {a} in the first {WINDOW}, {b} in the last {WINDOW} \
             ({:.0} and {:.0} a tick)",
            a as f64 / WINDOW as f64,
            b as f64 / WINDOW as f64,
        );
    }
}

/// Every count the test holds to, with its name.
const COUNTS: [(&str, &Count); 4] = [
    ("solid tests", &|t| t.solid_tests),
    ("held looks", &|t| t.held_looks),
    ("held solid tests", &|t| t.held_solid_tests),
    ("walks of the entity store", &|t| t.walks),
];

/// Plays `held` characters and holds their cost to the two rules.
fn check(held: usize) -> Played {
    let played = play(held);
    report(held, &played);
    let Played {
        held: characters,
        ticks,
        events,
        rest_zero,
        sim,
    } = &played;
    assert!(
        *rest_zero,
        "a held character shoots nobody, looks for no work and for no cover"
    );
    assert!(
        ticks.iter().all(|t| t.physics == Work::ZERO),
        "the physics does not step: nothing in a world without a dynamic body, held or not"
    );
    // 1. Bounded, and by the same constants however many are held.
    let most = |of: &Count| most_a_held(ticks, characters.len(), of);
    let at_most = |name: &str, of: &Count, max: u64| {
        assert!(
            most(of) <= max,
            "{name}: {} a held character a tick, at most {max}",
            most(of)
        );
    };
    at_most(
        "solid tests",
        &|t| t.solid_tests,
        MAX_SOLID_TESTS_PER_HELD_TICK,
    );
    at_most(
        "characters the held check looked at",
        &|t| t.held_looks,
        MAX_HELD_LOOKS_PER_HELD_TICK,
    );
    at_most(
        "members of the index and solids the held check tried",
        &|t| t.held_solid_tests,
        MAX_HELD_SOLID_TESTS_PER_HELD_TICK,
    );
    assert!(
        ticks.iter().all(|t| t.walks == MAX_WALKS_PER_TICK),
        "a tick walks the entity store: {:?}",
        ticks.iter().map(|t| t.walks).max()
    );
    // 2. Not growing with time: the last 60 ticks cost no more than the first 60, count by
    //    count, in a tick and altogether.
    let (first, last) = (&ticks[..WINDOW], &ticks[TICKS - WINDOW..]);
    for (name, of) in COUNTS {
        let (a, b) = (
            most_a_held(first, characters.len(), of),
            most_a_held(last, characters.len(), of),
        );
        assert!(
            b <= a,
            "{name}: the last {WINDOW} ticks cost {b} a held character a tick at most, the \
             first {WINDOW} {a}"
        );
        let (a, b): (u64, u64) = (first.iter().map(of).sum(), last.iter().map(of).sum());
        assert!(
            b <= a,
            "{name}: the last {WINDOW} ticks cost {b}, the first {WINDOW} {a}"
        );
    }
    // Held at the end, by the wall each walks into, and still against it: a hold is no
    // drift into the wall.
    for &(id, wall) in characters {
        let held_back = sim.held_back(id).expect("held at the end");
        assert_eq!(held_back.by, Some(wall));
        let n = characters
            .iter()
            .position(|&(c, _)| c == id)
            .expect("listed");
        let at = sim.world().entity(id).unwrap().position;
        let began = against_the_wall(n);
        assert!(
            (at[2] - began[2]).abs() < 1e-9 && (at[0] - began[0]).abs() < 1e-9,
            "it stands where it began: {at:?}"
        );
    }
    assert_eq!(
        events.len(),
        characters.len(),
        "one `nav.held` for each character, none more"
    );
    played
}

#[test]
fn a_held_character_costs_a_tick_the_same_however_many_are_held() {
    for held in [1, 10, 100] {
        check(held);
    }
}

#[test]
fn nav_held_is_raised_once_a_hold_however_long_it_lasts() {
    for held in [1, 10, 100] {
        let Played {
            held: characters,
            events,
            sim,
            ..
        } = check(held);
        // The engine's rule, without a behaviour: held at the sixtieth tick without
        // progress, said once in ten seconds, by the wall. One tick settled first, so that is
        // the tick 61 of the simulation, as the existing `held_back.rs` says.
        for &(id, wall) in &characters {
            let said: Vec<(u64, Option<EntityId>)> = events
                .iter()
                .filter(|&&(_, who, _)| who == id)
                .map(|&(tick, _, target)| (tick, target))
                .collect();
            assert_eq!(
                said,
                vec![(HELD_AFTER_TICKS + SETTLE_TICKS, Some(wall))],
                "{held} held: one `nav.held`, at tick {}, by its wall",
                HELD_AFTER_TICKS + SETTLE_TICKS
            );
            assert_eq!(
                sim.held_back(id).map(|held| held.since),
                Some(HELD_AFTER_TICKS + SETTLE_TICKS),
                "held since the tick {}",
                HELD_AFTER_TICKS + SETTLE_TICKS
            );
        }
    }
}

#[test]
fn a_held_character_adds_nothing_to_the_work_of_the_physics() {
    // The lattice with four crates in four of its rooms: the physics steps, and its work is
    // the crates', the same tick by tick whether 1 or 100 characters push into the walls.
    let mut runs = Vec::new();
    for held in [1, 100] {
        let mut world = walled_world();
        for n in 0..held {
            add_character(&mut world, against_the_wall(n));
        }
        for room in [0, ROOMS - 1, ROOMS * (ROOMS - 1), ROOMS * ROOMS - 1] {
            let at = mid_room(room);
            world
                .add_entity(EntityDraft {
                    name: "Crate".into(),
                    position: [at[0], 0.0, at[2]],
                    components: vec![
                        Component::Shape(Shape {
                            kind: ShapeKind::Box,
                            size: [0.6; 3],
                            ..Shape::default()
                        }),
                        Component::Body(Body::default()),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let ids: Vec<EntityId> = sim.bodies().map(|(id, _)| id).collect();
        assert_eq!(ids.len(), held);
        for id in ids {
            sim.set_input(id, walk(0.0)).unwrap();
        }
        let mut work = Vec::new();
        for _ in 0..TICKS {
            sim.step(1);
            work.push(sim.tick_work().physics);
        }
        runs.push(work);
    }
    let (one, hundred) = (&runs[0], &runs[1]);
    assert_eq!(
        one, hundred,
        "the physics' work is the crates', the same for 1 and 100 held"
    );
    let last = one.last().copied().expect("ticks");
    assert_eq!(
        (last.awake_bodies, last.sleeping_bodies),
        (0, 4),
        "the four crates sleep: {last:?}"
    );
    println!("the physics with four crates asleep: {last:?}, the same with 1 and with 100 held");
}
