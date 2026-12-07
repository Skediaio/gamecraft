//! Tasks and workers (`docs/design/tasks.md`).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{EventKind, Sim, TICK_HZ};
use gamecraft_world::{
    Behaviour, Character, Component, EntityDraft, EntityId, Task, Terrain, TerrainSource,
    WalkStyle, Worker, World,
};

/// Flat ground of `size_m`, 2 m cells, without wind.
fn flat(name: &str, seed: u64, size_m: f64) -> World {
    let mut w = World::new(name, seed);
    w.terrain = Some(Terrain {
        size_m,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A character `name` at the ground point `at`, a worker with `jobs`, walking `path`.
fn worker(w: &mut World, name: &str, at: [f64; 2], jobs: &[&str], path: WalkStyle) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.to_string(),
        position: [at[0], 0.0, at[1]],
        components: vec![
            Component::Character(Character::default()),
            Component::Behaviour(Behaviour {
                path,
                ..Behaviour::default()
            }),
            Component::Worker(Worker::of(jobs)),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A task `kind` lasting `duration_s` at the ground point `at`, on an entity of its own.
fn task(w: &mut World, name: &str, at: [f64; 2], kind: &str, duration_s: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.to_string(),
        position: [at[0], 0.0, at[1]],
        components: vec![Component::Task(Task {
            duration_s,
            ..Task::of(kind)
        })],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A worker walks straight to its task, works for the duration and raises `task_started`,
/// then `task_done` one work later; the task that does not repeat is used up.
#[test]
fn a_worker_walks_to_its_task_works_and_raises_task_done() {
    let mut w = flat("field", 5, 256.0);
    let digger = worker(&mut w, "Digger", [0.0, 0.0], &["haul"], WalkStyle::Straight);
    let heap = task(&mut w, "Heap", [4.0, 0.0], "haul", 2.0);
    let mut sim = Sim::new(w).unwrap();
    let (mut started, mut done) = (None, None);
    for _ in 0..40 {
        sim.step(60);
        for e in sim.take_events() {
            match e.kind {
                EventKind::TaskStarted { who, target, kind } => {
                    assert_eq!((who, target, kind.as_str()), (digger, heap, "haul"));
                    started = Some(e.tick);
                }
                EventKind::TaskDone { who, target, kind } => {
                    assert_eq!((who, target, kind.as_str()), (digger, heap, "haul"));
                    done = Some(e.tick);
                }
                _ => {}
            }
        }
    }
    let started = started.expect("the work began");
    let done = done.expect("the work was done");
    // One work of 2 s, in whole ticks, from the tick it began.
    assert_eq!(done, started + 2 * u64::from(TICK_HZ));
    assert!(sim.is_task_done(heap), "used up");
    assert!(sim.task_mind(digger).is_none(), "it holds nothing any more");
    let p = sim.world().entity(digger).unwrap().position;
    assert!(p[0] > 1.9 && p[0] < 2.6 && p[2].abs() < 1e-9, "{p:?}");
}

/// A worker with no job for a task takes none; the state hash says so only while some
/// worker exists.
#[test]
fn a_worker_without_the_job_stands_and_the_hash_follows_the_workers() {
    let mut w = flat("idle", 5, 256.0);
    let idle = worker(&mut w, "Idle", [0.0, 0.0], &["dig"], WalkStyle::Straight);
    let heap = task(&mut w, "Heap", [4.0, 0.0], "haul", 2.0);
    let mut sim = Sim::new(w).unwrap();
    sim.step(600);
    assert!(sim.take_events().is_empty());
    assert!(sim.task_mind(idle).is_none());
    assert!(!sim.is_task_done(heap));
    let p = sim.world().entity(idle).unwrap().position;
    assert_eq!(p, [0.0, 0.0, 0.0]);
    let with_worker = sim.state_hash();
    // The same ticks without the worker component: another hash, and nothing of tasks in it.
    let mut w = flat("idle", 5, 256.0);
    task(&mut w, "Heap", [4.0, 0.0], "haul", 2.0);
    let mut sim = Sim::new(w).unwrap();
    sim.step(600);
    assert_ne!(sim.state_hash(), with_worker);
}

/// Workers looking for work look only at what can be taken (`tasks::OpenTasks`, counted by
/// `Sim::tick_work`): 144 workers each on a task of its own, used up after a second. From
/// then on they look at nothing; with one task left to take far off, each looks at that one
/// a tick, and at no other. Before the open list (2026-12-06) each idle worker looked at
/// every task each tick, with three map lookups a pair.
#[test]
fn idle_workers_look_only_at_what_can_be_taken() {
    const SIDE: usize = 12;
    const WORKERS: usize = SIDE * SIDE;

    fn colony(far_heap: bool) -> Sim {
        let mut w = flat("looks", 7, 400.0);
        for k in 0..WORKERS {
            let at = [(k % SIDE) as f64 * 3.0, (k / SIDE) as f64 * 3.0];
            worker(
                &mut w,
                &format!("Worker {k}"),
                at,
                &["dig", "haul"],
                WalkStyle::Straight,
            );
            task(&mut w, &format!("Dig {k}"), at, "dig", 1.0);
        }
        if far_heap {
            task(&mut w, "Far heap", [300.0, 300.0], "haul", 2.0);
        }
        Sim::new(w).unwrap()
    }

    // The first tick: every worker looks over every task there is, and takes its own.
    let mut sim = colony(true);
    sim.step(1);
    assert_eq!(
        sim.tick_work().task_looks,
        (WORKERS * (WORKERS + 1)) as u64,
        "the first tick looks at every task"
    );
    // All the digging is done: only the heap far off may still be taken, by one of them.
    sim.step(3 * TICK_HZ);
    let looks = sim.tick_work().task_looks;
    assert!(
        looks == WORKERS as u64 || looks == (WORKERS - 1) as u64,
        "one look each, not {looks}"
    );
    // Nothing left that any of them may take: no look at all.
    let mut sim = colony(false);
    sim.step(3 * TICK_HZ);
    assert_eq!(sim.tick_work().task_looks, 0, "nothing to look at");
}
