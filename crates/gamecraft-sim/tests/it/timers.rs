//! Timers: a started countdown runs down with the ticks, gives one `timer` event when it
//! reaches zero, and is part of the state hash only from the moment it is started.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::flat_world;
use gamecraft_sim::{DT, EventKind, Sim, SimError, TimerRun};
use gamecraft_world::{Timer, World};

/// A flat world with two timers: a bell of 2 s and a long one of 5 s.
fn world() -> World {
    let mut world = flat_world(0.0);
    world.timers.push(Timer {
        id: "bell".into(),
        duration_s: 2.0,
    });
    world.timers.push(Timer {
        id: "long".into(),
        duration_s: 5.0,
    });
    world
}

#[test]
fn a_timer_counts_down_and_elapses_once() {
    let mut sim = Sim::new(world()).unwrap();
    assert_eq!(
        sim.timer_run("bell"),
        None,
        "nothing runs before it is started"
    );
    sim.start_timer("bell").unwrap();
    assert_eq!(
        sim.timer_run("bell"),
        Some(TimerRun::Running { ends_tick: 120 })
    );
    sim.step(119);
    assert!(sim.take_events().is_empty(), "not yet");
    assert_eq!(
        sim.timer_run("bell"),
        Some(TimerRun::Running { ends_tick: 120 })
    );
    sim.step(1);
    let events = sim.take_events();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].tick, 120);
    assert_eq!(
        events[0].kind,
        EventKind::Timer {
            timer: "bell".into()
        }
    );
    assert_eq!(events[0].kind.name(), "timer");
    assert_eq!(sim.timer_run("bell"), Some(TimerRun::Elapsed));
    // Once: it stays elapsed and gives no further event.
    sim.step(600);
    assert!(sim.take_events().is_empty());
    assert_eq!(sim.timer_run("bell"), Some(TimerRun::Elapsed));
    // The other timer was never touched.
    assert_eq!(sim.timer_run("long"), None);
}

#[test]
fn stopping_forgets_the_countdown_and_starting_begins_again() {
    let mut sim = Sim::new(world()).unwrap();
    sim.start_timer("long").unwrap();
    sim.step(120);
    assert_eq!(
        sim.timer_run("long"),
        Some(TimerRun::Running { ends_tick: 300 })
    );
    sim.stop_timer("long").unwrap();
    assert_eq!(sim.timer_run("long"), None);
    sim.step(1000);
    assert!(
        sim.take_events().is_empty(),
        "a stopped timer gives no event"
    );
    // Started again from its whole duration, from the tick it is started at.
    sim.start_timer("long").unwrap();
    assert_eq!(
        sim.timer_run("long"),
        Some(TimerRun::Running { ends_tick: 1420 })
    );
    // A stopped elapsed timer is idle again.
    sim.start_timer("bell").unwrap();
    sim.step(200);
    assert_eq!(sim.timer_run("bell"), Some(TimerRun::Elapsed));
    sim.stop_timer("bell").unwrap();
    assert_eq!(sim.timer_run("bell"), None);
    // Stopping what does not run changes nothing; a timer the world lacks is an error.
    sim.stop_timer("bell").unwrap();
    assert_eq!(sim.timer_run("bell"), None);
    assert_eq!(
        sim.stop_timer("none"),
        Err(SimError::NoTimer("none".into()))
    );
    assert_eq!(
        sim.start_timer("none"),
        Err(SimError::NoTimer("none".into()))
    );
    assert!(
        sim.stop_timer("none")
            .unwrap_err()
            .to_string()
            .contains("none")
    );
}

#[test]
fn a_started_timer_is_in_the_hash_until_it_is_stopped() {
    let plain = Sim::new(world()).unwrap();
    let hash0 = plain.state_hash();
    let mut running = Sim::new(world()).unwrap();
    running.start_timer("long").unwrap();
    assert_ne!(
        running.state_hash(),
        hash0,
        "starting a timer is a change of state"
    );
    let mut again = Sim::new(world()).unwrap();
    again.start_timer("long").unwrap();
    assert_eq!(
        running.state_hash(),
        again.state_hash(),
        "the same start, the same hash"
    );
    running.step(60);
    again.step(60);
    assert_eq!(running.state_hash(), again.state_hash());
    // A different duration left gives another state.
    let mut other = Sim::new(world()).unwrap();
    other.start_timer("bell").unwrap();
    other.step(60);
    assert_ne!(running.state_hash(), other.state_hash());
    // Stopped again, the state is the one of a world that never started a timer.
    let mut stopped = Sim::new(world()).unwrap();
    stopped.start_timer("long").unwrap();
    stopped.start_timer("bell").unwrap();
    stopped.step(30);
    stopped.stop_timer("long").unwrap();
    stopped.stop_timer("bell").unwrap();
    let mut untouched = Sim::new(world()).unwrap();
    untouched.step(30);
    assert_eq!(stopped.state_hash(), untouched.state_hash());
}

#[test]
fn a_changed_world_keeps_what_runs_and_forgets_a_removed_timer() {
    let mut sim = Sim::new(world()).unwrap();
    sim.start_timer("bell").unwrap();
    sim.step(10);
    let mut changed = sim.world().clone();
    changed.timers.remove(0);
    sim.replace_world(changed).unwrap();
    assert_eq!(sim.timer_run("bell"), None, "the timer is gone");
    sim.start_timer("long").unwrap();
    let mut changed = sim.world().clone();
    changed.timers[0].duration_s = 9.0;
    sim.replace_world(changed).unwrap();
    assert_eq!(
        sim.timer_run("long"),
        Some(TimerRun::Running { ends_tick: 310 }),
        "a running countdown keeps the end it was given"
    );
    sim.step(300);
    assert_eq!(sim.timer_run("long"), Some(TimerRun::Elapsed));
}

#[test]
fn a_duration_rounds_to_whole_ticks_and_never_to_zero() {
    let mut world = flat_world(0.0);
    world.timers.push(Timer {
        id: "blink".into(),
        duration_s: DT / 4.0,
    });
    let mut sim = Sim::new(world).unwrap();
    sim.start_timer("blink").unwrap();
    assert_eq!(
        sim.timer_run("blink"),
        Some(TimerRun::Running { ends_tick: 1 }),
        "a timer shorter than a tick still counts one tick"
    );
}
