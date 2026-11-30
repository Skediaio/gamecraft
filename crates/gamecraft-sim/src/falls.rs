//! Falls: what a landing costs (`docs/design/falls.md`). A character that lands after a
//! fall, at `v` metres per second downwards (the speed at the end of the tick its feet reach
//! the ground), and has a `health`:
//!
//! - up to [`FALL_SAFE_MPS`]: nothing; a jump lands there;
//! - from there up to [`FALL_FATAL_MPS`]: it loses [`FALL_DAMAGE_PER_MPS`] * (`v` -
//!   [`FALL_SAFE_MPS`]) health, at most what it has, as a hit takes it ([`crate::combat`]):
//!   `armor` does not count, a vest stops no landing. The line reaches a full default health
//!   (100) at [`FALL_DOWN_MPS`]: a character with that health is down there, one with more
//!   stays up until its health is used up;
//! - from [`FALL_FATAL_MPS`]: it is down at once, whatever its health.
//!
//! A landing faster than [`FALL_SAFE_MPS`] is a `fall` event ([`crate::EventKind::Fall`]); a
//! fall that uses up the health is a `down` event too, as the hit that does is. The health is
//! in the state hash already, so a world in which nobody lands faster than [`FALL_SAFE_MPS`]
//! hashes as it did.

/// The vertical impact speed, metres per second, up to which a landing hurts nobody: a drop
/// of about 1.8 m (`v^2 / (2 g)`), a table, a wall, any jump.
pub const FALL_SAFE_MPS: f64 = 6.0;
/// The vertical impact speed at which a landing takes a full default health (100): a
/// character in full default health is downed. A drop of about 6.7 m, two storeys.
pub const FALL_DOWN_MPS: f64 = 11.5;
/// From this vertical impact speed on a landing downs at once, whatever the character's
/// health: a drop of about 13 m, four storeys.
pub const FALL_FATAL_MPS: f64 = 16.0;
/// The health a landing takes per metre per second over [`FALL_SAFE_MPS`]: a full default
/// health (100) over the span from [`FALL_SAFE_MPS`] to [`FALL_DOWN_MPS`].
pub const FALL_DAMAGE_PER_MPS: f64 = 100.0 / (FALL_DOWN_MPS - FALL_SAFE_MPS);

/// What a landing at `speed_mps` downwards takes from a character whose health is `current`
/// (above 0): the health lost, at most `current`; nothing at or below [`FALL_SAFE_MPS`].
pub(crate) fn lost(current: f64, speed_mps: f64) -> f64 {
    if !(speed_mps.is_finite() && speed_mps > FALL_SAFE_MPS) {
        return 0.0;
    }
    if speed_mps >= FALL_FATAL_MPS {
        return current;
    }
    (FALL_DAMAGE_PER_MPS * (speed_mps - FALL_SAFE_MPS)).min(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_feels_a_landing_at_or_below_the_safe_speed() {
        assert_eq!(lost(100.0, 0.0), 0.0);
        assert_eq!(lost(100.0, FALL_SAFE_MPS), 0.0);
        // A speed that is not finite is not a fall (the movement never lands at one).
        assert_eq!(lost(100.0, f64::NAN), 0.0);
        assert_eq!(lost(100.0, f64::INFINITY), 0.0);
    }

    #[test]
    fn the_damage_grows_linearly_to_a_full_health_at_the_down_speed() {
        let half = (FALL_SAFE_MPS + FALL_DOWN_MPS) / 2.0;
        assert!((lost(100.0, half) - 50.0).abs() < 1e-9);
        assert!((lost(100.0, FALL_DOWN_MPS) - 100.0).abs() < 1e-9);
        // Never more than the character has.
        assert_eq!(lost(30.0, FALL_DOWN_MPS), 30.0);
        // Linear beyond the down speed, for a character with more health than that: 150 at
        // one and a half times the span from the safe to the down speed (under the fatal speed).
        let beyond = FALL_SAFE_MPS + 1.5 * (FALL_DOWN_MPS - FALL_SAFE_MPS);
        assert!(beyond < FALL_FATAL_MPS);
        assert!((lost(1000.0, beyond) - 150.0).abs() < 1e-9);
    }

    #[test]
    fn from_the_fatal_speed_all_of_it() {
        let just_under = f64::from_bits(FALL_FATAL_MPS.to_bits() - 1);
        assert!(lost(1000.0, just_under) < 1000.0);
        assert_eq!(lost(1000.0, FALL_FATAL_MPS), 1000.0);
        assert_eq!(lost(1000.0, 100.0), 1000.0);
    }
}
