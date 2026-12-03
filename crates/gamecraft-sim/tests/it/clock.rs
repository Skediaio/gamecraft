//! The clock of a running world: with a date the time of day runs with the ticks, the date
//! rolls over at midnight, the time scale sets the rate and 0 freezes it, a change of the
//! running world sets the clock, and the state hash covers the clock where it runs.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world};
use gamecraft_sim::Sim;
use gamecraft_world::{Date, World};

/// Ticks of the simulation in an hour: the clock is whole ticks of game time.
const TICKS_PER_HOUR: f64 = 60.0 * 3600.0;
/// Ticks in a second.
const TICKS_PER_SECOND: i64 = 60;

/// The date of the running world as text.
fn date(sim: &Sim) -> Option<String> {
    sim.world().environment.date.map(|d| d.to_text())
}

/// The time of day of the running world in whole ticks: how the clock counts it.
fn ticks(sim: &Sim) -> i64 {
    (sim.world().environment.time_of_day_h * TICKS_PER_HOUR).round() as i64
}

/// The ticks of `h` hours, `m` minutes and `s` seconds into the day.
fn at(h: i64, m: i64, s: i64) -> i64 {
    (h * 3600 + m * 60 + s) * TICKS_PER_SECOND
}

/// A flat world with a character, dated the evening of 8 November 2004 at `time_of_day_h`.
fn dated(time_of_day_h: f64, time_scale: f64) -> World {
    let mut world = flat_world(0.0);
    world.environment.date = Some(Date::parse("2004-11-08").unwrap());
    world.environment.day_of_year = 313;
    world.environment.time_of_day_h = time_of_day_h;
    world.environment.time_scale = time_scale;
    add_character(&mut world, [0.0, 0.0, 0.0]);
    world
}

/// A flat world with a character, without a date, at `time_of_day_h`.
fn undated(time_of_day_h: f64) -> World {
    let mut world = flat_world(0.0);
    world.environment.day_of_year = 313;
    world.environment.time_of_day_h = time_of_day_h;
    add_character(&mut world, [0.0, 0.0, 0.0]);
    world
}

#[test]
fn a_dated_world_s_time_runs_with_the_ticks() {
    let mut sim = Sim::new(dated(22.0, 1.0)).unwrap();
    assert_eq!(ticks(&sim), at(22, 0, 0));
    sim.step(1);
    assert_eq!(ticks(&sim), at(22, 0, 0) + 1, "one tick is one second");
    sim.step(59);
    assert_eq!(ticks(&sim), at(22, 0, 1));
    assert_eq!(date(&sim).as_deref(), Some("2004-11-08"));
    sim.step(3600);
    assert_eq!(ticks(&sim), at(22, 1, 1));
    assert_eq!(date(&sim).as_deref(), Some("2004-11-08"));
    assert_eq!(sim.world().environment.day_of_year, 313);
    assert!(sim.clock_runs());
}

#[test]
fn sixty_ticks_at_sixty_times_the_speed_advance_a_minute() {
    let mut sim = Sim::new(dated(22.0, 60.0)).unwrap();
    sim.step(60);
    // Exactly: the clock is whole ticks of game time from where it was set, never a sum of
    // rounded steps.
    assert_eq!(ticks(&sim), at(22, 1, 0));
    sim.step(60 * 60);
    assert_eq!(ticks(&sim), at(23, 1, 0));
    sim.step(59 * 60);
    assert_eq!(ticks(&sim), at(0, 0, 0));
    assert_eq!(date(&sim).as_deref(), Some("2004-11-09"));
}

#[test]
fn many_ticks_in_one_call_equal_one_tick_per_call() {
    let world = dated(17.0, 2.5);
    let mut one = Sim::new(world.clone()).unwrap();
    let mut two = Sim::new(world).unwrap();
    one.step(6000);
    for _ in 0..600 {
        two.step(10);
    }
    assert_eq!(ticks(&one), ticks(&two));
    assert_eq!(date(&one), date(&two));
    assert_eq!(one.state_hash(), two.state_hash());
    // 6000 ticks of 1/60 s at 2.5: 250 s of game time.
    assert_eq!(ticks(&one), at(17, 4, 10));
}

#[test]
fn midnight_rolls_the_date_over_as_the_calendar_says() {
    // An hour of game time a second: sixty ticks take the evening past midnight.
    let mut sim = Sim::new(dated(23.0, 3600.0)).unwrap();
    sim.step(60);
    assert_eq!(ticks(&sim), at(0, 0, 0));
    assert_eq!(date(&sim).as_deref(), Some("2004-11-09"));
    assert_eq!(sim.world().environment.day_of_year, 314);
    sim.step(24 * 60);
    assert_eq!(date(&sim).as_deref(), Some("2004-11-10"));
    assert_eq!(sim.world().environment.day_of_year, 315);

    let evening = |day: &str| {
        let mut world = dated(23.0, 3600.0);
        world.environment.date = Some(Date::parse(day).unwrap());
        Sim::new(world).unwrap()
    };
    let mut sim = evening("2004-12-31");
    sim.step(60);
    assert_eq!(date(&sim).as_deref(), Some("2005-01-01"));
    assert_eq!(sim.world().environment.day_of_year, 1);
    let mut sim = evening("2004-02-28");
    sim.step(60);
    assert_eq!(date(&sim).as_deref(), Some("2004-02-29"));
    assert_eq!(sim.world().environment.day_of_year, 60);
    sim.step(24 * 60);
    assert_eq!(date(&sim).as_deref(), Some("2004-03-01"));
    sim.step(24 * 60);
    assert_eq!(date(&sim).as_deref(), Some("2004-03-02"));
    let mut sim = evening("2100-02-28");
    sim.step(60);
    assert_eq!(date(&sim).as_deref(), Some("2100-03-01"));
    // At the last second of the last day of the calendar the clock stops: it never overflows
    // and never writes a date that does not exist.
    let mut world = dated(23.0, 3600.0);
    world.environment.date = Some(Date::parse("9999-12-31").unwrap());
    let mut sim = Sim::new(world).unwrap();
    sim.step(60 * 24 * 400);
    assert_eq!(date(&sim).as_deref(), Some("9999-12-31"));
    assert_eq!(ticks(&sim), at(24, 0, 0) - 1);
    assert_eq!(sim.world().validate(), Ok(()));
}

#[test]
fn a_time_scale_of_zero_freezes_the_clock() {
    let mut sim = Sim::new(dated(22.0, 0.0)).unwrap();
    assert!(sim.world().environment.clock_runs(), "frozen, but a clock");
    sim.step(60 * 60 * 5);
    assert_eq!(ticks(&sim), at(22, 0, 0));
    assert_eq!(date(&sim).as_deref(), Some("2004-11-08"));
}

#[test]
fn a_world_without_a_date_keeps_its_time_while_it_plays() {
    let mut sim = Sim::new(undated(22.0)).unwrap();
    assert!(!sim.world().environment.clock_runs());
    sim.step(60 * 60);
    assert_eq!(ticks(&sim), at(22, 0, 0));
    assert_eq!(date(&sim), None);
    assert_eq!(sim.world().environment.day_of_year, 313);
    assert!(!sim.clock_runs());

    // A time scale other than 1 alone moves the time of day; without a date nothing rolls over.
    let mut world = undated(22.0);
    world.environment.time_scale = 60.0;
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.world().environment.clock_runs());
    assert!(sim.clock_runs());
    sim.step(60);
    assert_eq!(ticks(&sim), at(22, 1, 0));
    sim.step(59 * 60);
    assert_eq!(ticks(&sim), at(23, 0, 0));
    sim.step(60 * 60);
    assert_eq!(ticks(&sim), at(0, 0, 0), "the time of day wraps");
    sim.step(60);
    assert_eq!(ticks(&sim), at(0, 1, 0));
    assert_eq!(date(&sim), None);
    assert_eq!(
        sim.world().environment.day_of_year,
        313,
        "no date, no new day"
    );
    assert_eq!(sim.world().validate(), Ok(()));
}

#[test]
fn a_change_of_the_running_world_sets_the_clock_and_it_runs_on() {
    let mut sim = Sim::new(dated(22.0, 1.0)).unwrap();
    sim.step(60);
    assert_eq!(ticks(&sim), at(22, 0, 1));

    // The game master moves the time: the clock is set to it and runs on from there.
    let mut moved = sim.world().clone();
    moved.environment.time_of_day_h = 6.0;
    sim.replace_world(moved).unwrap();
    assert_eq!(ticks(&sim), at(6, 0, 0));
    sim.step(60);
    assert_eq!(ticks(&sim), at(6, 0, 1));

    // Only the rate changes: the time stands where it is.
    let mut faster = sim.world().clone();
    faster.environment.time_scale = 60.0;
    sim.replace_world(faster).unwrap();
    assert_eq!(ticks(&sim), at(6, 0, 1));
    sim.step(60);
    assert_eq!(ticks(&sim), at(6, 1, 1));

    // An unrelated change does not move the clock.
    let mut other = sim.world().clone();
    other.name = "renamed".into();
    sim.replace_world(other).unwrap();
    assert_eq!(ticks(&sim), at(6, 1, 1));
    sim.step(60);
    assert_eq!(ticks(&sim), at(6, 2, 1));

    // Another date, the same time: the day is the one given.
    let mut other = sim.world().clone();
    other.environment.date = Some(Date::parse("2004-11-10").unwrap());
    other.environment.day_of_year = 315;
    sim.replace_world(other).unwrap();
    assert_eq!(date(&sim).as_deref(), Some("2004-11-10"));
    assert_eq!(ticks(&sim), at(6, 2, 1));
    sim.step(60);
    assert_eq!(ticks(&sim), at(6, 3, 1));
    assert_eq!(sim.world().environment.day_of_year, 315);

    // Taking the date away leaves the clock running while the rate is not 1: the time of day
    // moves, no day rolls over.
    let mut undated = sim.world().clone();
    undated.environment.date = None;
    sim.replace_world(undated).unwrap();
    assert!(sim.world().environment.clock_runs());
    assert!(sim.clock_runs());
    sim.step(60);
    assert_eq!(ticks(&sim), at(6, 4, 1));
    assert_eq!(date(&sim), None);
    // Back to real time and no date: the clock stops where it stands.
    let mut stopped = sim.world().clone();
    stopped.environment.time_scale = 1.0;
    sim.replace_world(stopped).unwrap();
    assert!(!sim.world().environment.clock_runs());
    assert!(!sim.clock_runs());
    sim.step(60 * 60);
    assert_eq!(ticks(&sim), at(6, 4, 1));
    assert_eq!(sim.world().environment.day_of_year, 315);
}

#[test]
fn the_clock_is_in_the_state_hash_only_where_it_runs() {
    // Two simulations at the same tick with the same document text, one with its clock set
    // back to the document's time and one that ran on: the hash tells them apart.
    let mut ran = Sim::new(dated(22.0, 1.0)).unwrap();
    let mut set_back = Sim::new(dated(22.0, 1.0)).unwrap();
    ran.step(60);
    set_back.step(60);
    assert_eq!(ran.state_hash(), set_back.state_hash());
    let mut back = set_back.world().clone();
    back.environment.time_of_day_h = 22.0;
    set_back.replace_world(back).unwrap();
    assert_eq!(ticks(&set_back), at(22, 0, 0));
    assert_eq!(ticks(&ran), at(22, 0, 1));
    assert_ne!(ran.state_hash(), set_back.state_hash());

    // The same history gives the same hash.
    let mut again = Sim::new(dated(22.0, 1.0)).unwrap();
    again.step(60);
    let mut back = again.world().clone();
    back.environment.time_of_day_h = 22.0;
    again.replace_world(back).unwrap();
    assert_eq!(again.state_hash(), set_back.state_hash());

    // A frozen clock is hashed too: the same world with its clock frozen is another state.
    let mut frozen = Sim::new(dated(22.0, 1.0)).unwrap();
    frozen.step(60);
    let mut still = frozen.world().clone();
    still.environment.time_of_day_h = 22.0;
    still.environment.time_scale = 0.0;
    frozen.replace_world(still).unwrap();
    assert_ne!(frozen.state_hash(), set_back.state_hash());
    frozen.step(600);
    let still_hash = frozen.state_hash();
    let mut twice = Sim::new(dated(22.0, 1.0)).unwrap();
    twice.step(60);
    let mut still = twice.world().clone();
    still.environment.time_of_day_h = 22.0;
    still.environment.time_scale = 0.0;
    twice.replace_world(still).unwrap();
    twice.step(600);
    assert_eq!(twice.state_hash(), still_hash);
}

#[test]
fn the_world_a_stopped_simulation_hands_back_has_the_time_it_stopped_at() {
    let mut sim = Sim::new(dated(23.5, 1.0)).unwrap();
    sim.step(60);
    let world = sim.into_world();
    assert_eq!(
        (world.environment.time_of_day_h * TICKS_PER_HOUR).round() as i64,
        at(23, 30, 1)
    );
    assert_eq!(
        world.environment.date.map(|d| d.to_text()),
        Some("2004-11-08".into())
    );
    assert!(world.environment.clock_runs());
    // It is a document like any other: it validates, and reading it back starts the clock
    // where it stopped.
    assert_eq!(world.validate(), Ok(()));
    let mut again = Sim::new(world).unwrap();
    assert_eq!(ticks(&again), at(23, 30, 1));
    // Half an hour of game time at real time, in three calls (a call steps at most 36000
    // ticks).
    for _ in 0..3 {
        again.step(36_000);
    }
    assert_eq!(ticks(&again), at(0, 0, 1));
    assert_eq!(date(&again).as_deref(), Some("2004-11-09"));
}
