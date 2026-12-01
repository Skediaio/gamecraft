//! The walking pace (`docs/design/stance.md`, *The pace*): how fast a character walks as a
//! share of its walking speed, set by its input.
//!
//! The pace is state of the input ([`Input`](crate::Input) `pace`), not of the document: 1 is
//! the character's whole walking speed, the default, so a world that never sets it moves and
//! hashes as it did. It multiplies what the posture leaves of the walking speed ([`stance`]:
//! a prone character crawls slower at a lower pace too); `run` overrides it while held.
//!
//! # The ladder
//!
//! Four steps, quarters of the walking speed ([`STEPS`]). An input gives the pace outright or
//! moves it a step at a time with `pace_adjust`, from the step nearest to where it is: one
//! step a tick while it is set, as far as the ends. A player binds that to the wheel, an agent
//! gives 1 or -1 for a tick per step.

use std::cmp::Ordering;

/// The steps of the ladder, shares of the character's walking speed, from the slowest to the
/// whole walk.
pub const STEPS: [f64; 4] = [0.25, 0.5, 0.75, 1.0];
/// The default pace: the whole walking speed, the top of the ladder.
pub const DEFAULT: f64 = 1.0;
/// The slowest pace: a quarter of the walking speed, the bottom of the ladder.
pub const SLOWEST: f64 = 0.25;

/// The pace as the simulation keeps an input's: a share of the walking speed from
/// [`SLOWEST`] to [`DEFAULT`]; further is clamped to it, and a number that is not finite is
/// the default (the simulation refuses such an input before this).
pub fn clamp(pace: f64) -> f64 {
    if pace.is_finite() {
        pace.clamp(SLOWEST, DEFAULT)
    } else {
        DEFAULT
    }
}

/// The step of the ladder nearest to `pace`: half way between two steps, the higher one.
fn nearest(pace: f64) -> usize {
    let pace = clamp(pace);
    let mut best = 0usize;
    for k in 1..STEPS.len() {
        let (Some(step), Some(below)) = (STEPS.get(k), STEPS.get(best)) else {
            continue;
        };
        if pace >= (step + below) * 0.5 {
            best = k;
        }
    }
    best
}

/// The pace one step of the ladder faster (1) or slower (-1) from `pace`: from the step
/// nearest to it, as far as the ends of the ladder. 0 keeps the pace as it is.
pub fn stepped(pace: f64, step: i8) -> f64 {
    let now = nearest(pace);
    let next = match step.cmp(&0) {
        Ordering::Less => now.checked_sub(1),
        Ordering::Greater => Some((now + 1).min(STEPS.len() - 1)),
        Ordering::Equal => None,
    };
    next.and_then(|k| STEPS.get(k).copied())
        .unwrap_or_else(|| clamp(pace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ladder_is_four_quarters_with_the_whole_walk_on_top() {
        assert_eq!(STEPS.len(), 4);
        assert_eq!(STEPS[0], SLOWEST);
        assert_eq!(STEPS[3], DEFAULT);
        assert_eq!(clamp(7.0), DEFAULT);
        assert_eq!(clamp(0.1), SLOWEST);
        assert_eq!(clamp(f64::NAN), DEFAULT);
        assert_eq!(clamp(0.6), 0.6, "between steps it stays as given");
    }

    #[test]
    fn a_step_goes_from_the_nearest_step_and_stops_at_the_ends() {
        // Down from the whole walk, a step a tick, to the bottom: no further.
        let mut pace = DEFAULT;
        for expected in [0.75, 0.5, 0.25, 0.25] {
            pace = stepped(pace, -1);
            assert_eq!(pace, expected);
        }
        // And up again.
        let mut pace = SLOWEST;
        for expected in [0.5, 0.75, 1.0, 1.0] {
            pace = stepped(pace, 1);
            assert_eq!(pace, expected);
        }
        // Between two steps the nearest one says where a step goes from: 0.6 is nearer 0.5.
        assert_eq!(stepped(0.6, 1), 0.75);
        assert_eq!(stepped(0.6, -1), 0.25);
        assert_eq!(stepped(0.7, -1), 0.5, "0.7 is nearer 0.75");
        // Half way is the higher step.
        assert_eq!(stepped(0.625, 1), 1.0);
        assert_eq!(stepped(0.625, -1), 0.5);
        // Nothing asked: as it is, clamped.
        assert_eq!(stepped(0.6, 0), 0.6);
        assert_eq!(stepped(3.0, 0), DEFAULT);
        assert_eq!(
            stepped(f64::NAN, 1),
            1.0,
            "not a number is the walk: no further up"
        );
    }
}
