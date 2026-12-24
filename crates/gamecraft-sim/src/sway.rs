//! The sway of the sight line: the slow wander of a character's aim while it holds a
//! launcher, in the simulation (`docs/design/ballistics.md`, *The sway of the sight line*).
//!
//! The wander is a function of time, the same on every platform: two sines of incommensurate
//! periods on each axis, phased by the world's seed and the character's id, so two characters
//! do not wander alike and the same character wanders the same every run. Its amplitude is
//! the character's, by stance (`gamecraft_world::Sway`: 2, 1.2 and 0.5 mrad standing,
//! crouched and prone when its document says nothing), times what the load it carries does to
//! its aim and the share of its dispersion its breath leaves ([`crate::weapon::Breath::spread`]):
//! steadied by a held breath, worse once it is spent; and by the character's own factors after
//! a run and at a walk ([`moving_factor`]). Every shot leaves along the look turned
//! by the offset of its tick; the window draws the same offset. Nothing of the wander is kept:
//! the offset follows from the tick, so no state hash moves but by the rounds that fly along
//! it. Only the shares of a run and of a walk are state, and only while they count.

use crate::DT;
use gamecraft_math::{Portable, Rng};
use gamecraft_world::EntityId;

/// The label of the sway's random stream (forked from the world seed, then by the character).
pub const LABEL_SWAY: u64 = 0x57A1_57A1_57A1_0001;
/// The period of the slow wander, seconds: a breath at rest.
pub const PERIOD_S: f64 = 4.0;
/// The period of the shorter wander, seconds: incommensurate with the slow one, so the
/// pattern does not repeat in a breath.
pub const PERIOD_SHORT_S: f64 = 1.3;
/// How much the shorter wander counts against the slow one: the sum is at most the amplitude.
pub const SHORT_SHARE: f64 = 0.4;

/// The offset of the sight line at `time_s` for a character whose wander has the amplitude
/// `amplitude_mrad`: `[pitch, yaw]` in milliradians, each within the amplitude. `seed` and
/// `id` phase the wander. Nothing with an amplitude that is not above 0 or a time that is
/// not a number.
pub fn offset_mrad(seed: u64, id: EntityId, time_s: f64, amplitude_mrad: f64) -> [f64; 2] {
    if !(amplitude_mrad.is_finite() && amplitude_mrad > 0.0) || !time_s.is_finite() {
        return [0.0; 2];
    }
    let mut rng = Rng::new(seed).fork(LABEL_SWAY).fork(id.0);
    let phase = |rng: &mut Rng| 2.0 * core::f64::consts::PI * rng.unit();
    let [pitch_phase, pitch_short, yaw_phase, yaw_short] = [
        phase(&mut rng),
        phase(&mut rng),
        phase(&mut rng),
        phase(&mut rng),
    ];
    let two_pi = 2.0 * core::f64::consts::PI;
    let wander = |t: f64, slow: f64, short: f64| {
        let s1 = (two_pi * t / PERIOD_S + slow).psin_cos().0;
        let s2 = (two_pi * t / PERIOD_SHORT_S + short).psin_cos().0;
        (s1 + SHORT_SHARE * s2) / (1.0 + SHORT_SHARE)
    };
    [
        amplitude_mrad * wander(time_s, pitch_phase, pitch_short),
        amplitude_mrad * wander(time_s, yaw_phase, yaw_short),
    ]
}

/// How long the share of the walk takes from standing to walking and back, seconds
/// ([`ease_moving`]): twelve ticks, so that a step does not jump the sight line.
pub const MOVING_EASE_S: f64 = 0.2;

/// The share of its walking speed a character moves at, 0 to 1: `speed_mps` over
/// `walk_speed_mps`, a run counting as a walk. 0 for numbers that make none.
pub fn moving_share(speed_mps: f64, walk_speed_mps: f64) -> f64 {
    if !(speed_mps.is_finite() && walk_speed_mps.is_finite() && walk_speed_mps > 0.0) {
        return 0.0;
    }
    (speed_mps / walk_speed_mps).clamp(0.0, 1.0)
}

/// One tick of the eased share of the walk: from `before` towards `target` (both 0 to 1), at
/// most a tick's worth of [`MOVING_EASE_S`].
pub fn ease_moving(before: f64, target: f64) -> f64 {
    let step = DT / MOVING_EASE_S;
    if target > before {
        (before + step).min(target)
    } else {
        (before - step).max(target)
    }
}

/// What the amplitude is multiplied by at the eased share `share` of the walk, for a character
/// whose block says `moving` at a whole walk: exactly 1 at a share of 0 and for a factor of 1.
pub fn moving_factor(moving: f64, share: f64) -> f64 {
    let factor = 1.0 + (moving - 1.0) * share;
    if factor.is_finite() {
        factor.max(0.0)
    } else {
        1.0
    }
}

/// The simulation's time of `tick`, seconds.
pub fn time_of_tick(tick: u64) -> f64 {
    tick as f64 * DT
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_share_of_the_walk_is_bounded_eased_and_nothing_for_numbers_that_are_none() {
        assert_eq!(moving_share(0.8, 1.6), 0.5);
        assert_eq!(moving_share(5.0, 1.6), 1.0, "a run is a whole walk");
        for (speed, walk) in [(f64::NAN, 1.6), (1.0, f64::NAN), (1.0, 0.0), (1.0, -1.0)] {
            assert_eq!(moving_share(speed, walk), 0.0);
        }
        // From standing to a walk in MOVING_EASE_S, never past the target, and back.
        let mut share = 0.0;
        for _ in 0..12 {
            let next = ease_moving(share, 1.0);
            assert!(next > share && next - share <= DT / MOVING_EASE_S + 1e-12);
            share = next;
        }
        assert!((share - 1.0).abs() < 1e-9);
        assert_eq!(ease_moving(0.49, 0.5), 0.5);
        assert_eq!(ease_moving(0.01, 0.0), 0.0);
        // The factor: 1 at rest and for a block that says 1, to the bit.
        assert_eq!(moving_factor(3.0, 0.0), 1.0);
        assert_eq!(moving_factor(1.0, 0.37), 1.0);
        assert_eq!(moving_factor(3.0, 0.5), 2.0);
        assert_eq!(moving_factor(f64::NAN, 0.5), 1.0);
    }

    #[test]
    fn the_wander_is_bounded_seeded_and_still_at_rest() {
        let id = EntityId(7);
        assert_eq!(offset_mrad(3, id, 1.0, 0.0), [0.0; 2]);
        assert_eq!(offset_mrad(3, id, 1.0, f64::NAN), [0.0; 2]);
        assert_eq!(offset_mrad(3, id, f64::NAN, 2.0), [0.0; 2]);
        // Within the amplitude, the same for the same seed, other for another seed or
        // character, and moving from tick to tick.
        let a = offset_mrad(3, id, 1.0, 2.0);
        let b = offset_mrad(3, id, 1.0 + DT, 2.0);
        assert!(a[0].abs() <= 2.0 && a[1].abs() <= 2.0);
        assert_eq!(a, offset_mrad(3, id, 1.0, 2.0));
        assert_ne!(a, offset_mrad(4, id, 1.0, 2.0));
        assert_ne!(a, offset_mrad(3, EntityId(8), 1.0, 2.0));
        assert_ne!(a, b, "it wanders");
        // Twice the amplitude is twice the offset.
        let double = offset_mrad(3, id, 1.0, 4.0);
        assert!((double[0] - 2.0 * a[0]).abs() < 1e-12);
        assert!((double[1] - 2.0 * a[1]).abs() < 1e-12);
        // Over a long stretch each axis comes near both ends of its range.
        let mut low = f64::MAX;
        let mut high = f64::MIN;
        for tick in 0..6000u64 {
            let [pitch, _] = offset_mrad(3, id, time_of_tick(tick), 2.0);
            low = low.min(pitch);
            high = high.max(pitch);
        }
        assert!(low < -1.2 && high > 1.2, "{low} {high}");
    }
}
