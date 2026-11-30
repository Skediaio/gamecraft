//! The clock of a running world: with a date (or a time scale other than 1) the time of day
//! runs with the ticks and the date rolls over at midnight (`docs/design/clock.md`). The clock
//! is whole ticks of game time from where it was set, never a sum of rounded steps, so the
//! same history gives the same time on every platform; the state hash writes it, and only
//! where it runs, so a world without a clock hashes as it did before the clock existed.

use gamecraft_world::{Date, Environment};

/// Ticks of the simulation in an hour.
pub const TICKS_PER_HOUR: i64 = (crate::TICK_HZ as i64) * 3600;

/// Ticks in a day.
pub const TICKS_PER_DAY: i64 = 24 * TICKS_PER_HOUR;

/// The tick of the midnight a date starts, within what an `i64` holds.
fn midnight_of(date: &Date) -> i64 {
    date.days().saturating_mul(TICKS_PER_DAY)
}

/// The first tick the clock can name: 0001-01-01 00:00:00.
fn first_tick() -> i64 {
    midnight_of(&Date {
        year: 1,
        month: 1,
        day: 1,
    })
}

/// The last tick the clock can name: 9999-12-31 23:59:59.9 (a tick short of 10000-01-01).
fn last_tick() -> i64 {
    midnight_of(&Date {
        year: 9999,
        month: 12,
        day: 31,
    })
    .saturating_add(TICKS_PER_DAY - 1)
}

/// Ticks of local time since 1970-01-01 00:00 at the world's date and time, rounded to the
/// tick. Without a date the day of the year is read as one of the year 2000, as the sky reads
/// it: the clock then has no day to roll over, only a time of day to move.
fn start_of(env: &Environment) -> i64 {
    let midnight = match env.date {
        Some(date) => midnight_of(&date),
        None => Date::from_day_of_year(2000, env.day_of_year).map_or(0, |d| midnight_of(&d)),
    };
    let into_day = (env.time_of_day_h * TICKS_PER_HOUR as f64).round();
    let into_day = if into_day.is_finite() {
        into_day as i64
    } else {
        0
    };
    midnight.saturating_add(into_day)
}

/// The clock of a running world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Clock {
    /// Ticks of local time since 1970-01-01 00:00 at `set_tick`, within the calendar.
    base: i64,
    /// The tick the clock reads `base`.
    set_tick: u64,
    /// Game seconds per real second, as the document says.
    scale: f64,
}

impl Clock {
    /// The clock of the environment of a world at `tick`; `None` where the clock does not run
    /// ([`Environment::clock_runs`]).
    pub(crate) fn of(env: &Environment, tick: u64) -> Option<Clock> {
        env.clock_runs().then_some(Clock {
            base: start_of(env).clamp(first_tick(), last_tick()),
            set_tick: tick,
            scale: env.time_scale,
        })
    }

    /// Ticks of local time since 1970-01-01 00:00 at `tick`.
    pub(crate) fn now(&self, tick: u64) -> i64 {
        let gone = tick.saturating_sub(self.set_tick);
        // Whole ticks of game time from where the clock was set: one multiplication and one
        // rounding, the same on every platform. The conversion saturates, and NaN reads 0.
        let advance = (gone as f64 * self.scale).round() as i64;
        self.base
            .saturating_add(advance)
            .clamp(first_tick(), last_tick())
    }

    /// Writes the time at `tick` into the environment of the running world: the time of day,
    /// and the date (with the day of the year it gives) when the day changed.
    pub(crate) fn write(&self, env: &mut Environment, tick: u64) {
        let now = self.now(tick);
        let day = now.div_euclid(TICKS_PER_DAY);
        env.time_of_day_h = (now.rem_euclid(TICKS_PER_DAY) as f64) / (TICKS_PER_HOUR as f64);
        if let Some(date) = env.date
            && date.days() != day
            && let Some(rolled) = Date::from_days(day)
        {
            env.date = Some(rolled);
            env.day_of_year = rolled.day_of_year();
        }
    }
}
