//! Vaulting over a wall and climbing onto what is too high to step up onto
//! (`docs/design/vault.md`).
//!
//! A press of [`Input::vault`](crate::Input::vault) looks along the character's facing for an
//! obstacle whose top is more than a step and at most [`MAX_HEIGHT_M`] above its feet, entered
//! by its circle within [`REACH_M`]: a wall to go **over** when there is standing room within
//! [`ROOM_BEYOND_M`] beyond it, else a top to climb **onto** when its top can be walked. What
//! is found is a [`Vault`]: a path of fixed length and time, walked tick by tick. The same
//! numbers give the same path on every platform.

use gamecraft_math::{Portable, deg_to_rad};
use serde::{Deserialize, Serialize};

use crate::{STEP_HEIGHT_M, TICK_HZ};

/// How far ahead of its circle, metres, a character finds the obstacle it vaults.
pub const REACH_M: f64 = 0.8;
/// The highest top, metres above the feet, a character vaults: higher walls refuse (a ledge
/// grab may come later).
pub const MAX_HEIGHT_M: f64 = 1.3;
/// How far beyond the far side of the obstacle, metres, standing room is looked for to land
/// on: the nearest free place wins.
pub const ROOM_BEYOND_M: f64 = 1.5;
/// The steps, metres, the places beyond the obstacle are tried in, from the nearest.
pub const LAND_STEP_M: f64 = 0.1;
/// How far above the obstacle's top, metres, the feet pass.
pub const CLEARANCE_M: f64 = 0.1;
/// How much higher than that the feet rise, metres: the top of the arc.
pub const HUMP_M: f64 = 0.15;
/// The time the shortest vault takes, seconds (a top one step above a step).
pub const MIN_TIME_S: f64 = 0.6;
/// The time the highest vault takes, seconds (a top [`MAX_HEIGHT_M`] up).
pub const MAX_TIME_S: f64 = 1.2;
/// The share of the vault's ticks in which the feet rise, before the body crosses: a third.
pub const TAKEOFF_SHARE: f64 = 1.0 / 3.0;

/// Which side of the obstacle the character ends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultKind {
    /// Over it: the character lands on the ground beyond.
    Over,
    /// Onto it: its top is walked, and there was no room beyond.
    Onto,
}

impl VaultKind {
    /// The name, as a command's JSON shows it.
    pub fn name(self) -> &'static str {
        match self {
            VaultKind::Over => "over",
            VaultKind::Onto => "onto",
        }
    }
}

/// A vault in progress: the path the feet of one character follow from the press to the
/// landing ([`crate::Body::vaulting`]). The move has two parts. In the **take-off** (the
/// first [`Vault::takeoff_ticks`]) the feet rise from the ground to [`Vault::peak_y`] while
/// the body moves as far as [`Vault::takeoff_end_m`] along the path, as far as the obstacle's
/// near side and no further, so the eye never enters what it vaults. Then the body **crosses**
/// to the landing at an even pace, the feet at the peak until [`Vault::fall_start_m`] and
/// easing down to [`Vault::to`] from there. Every height between is a half cosine of the
/// way ([`ease`]), in the maths crate's own trigonometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vault {
    /// Where the feet left the ground, world metres.
    pub from: [f64; 3],
    /// The horizontal unit direction of the path.
    pub along: [f64; 2],
    /// How far the path reaches, metres.
    pub length_m: f64,
    /// How far along the path the take-off ends, metres: the obstacle's near side, or the
    /// landing when that is nearer.
    pub takeoff_end_m: f64,
    /// How far along the path the feet start to fall, metres.
    pub fall_start_m: f64,
    /// How high the feet are at the top of the arc, world metres.
    pub peak_y: f64,
    /// Where the feet land, world metres.
    pub to: [f64; 3],
    /// The top of the obstacle, world metres.
    pub top_y: f64,
    /// Over it, or onto it.
    pub kind: VaultKind,
    /// Ticks the take-off takes.
    pub takeoff_ticks: u32,
    /// Ticks the whole move takes.
    pub ticks: u32,
    /// Ticks walked so far.
    pub done: u32,
}

impl Vault {
    /// The vault from the feet at `from`, along the horizontal unit direction `along`
    /// (x, z), to the feet at `to`, over an obstacle whose top is `top_y`: the feet rise
    /// during the take-off, by `takeoff_end_m` along the path at most, hold the peak until
    /// `fall_start_m`, and land. Its time is [`Vault::ticks_for`] the rise. `None` when the
    /// numbers make no path: something not finite, a direction that is not unit, a landing
    /// no further than the start or not along the direction, marks out of order, or no
    /// rise to vault.
    pub fn new(
        from: [f64; 3],
        along: [f64; 2],
        to: [f64; 3],
        top_y: f64,
        kind: VaultKind,
        takeoff_end_m: f64,
        fall_start_m: f64,
    ) -> Option<Vault> {
        let numbers = [
            from[0],
            from[1],
            from[2],
            along[0],
            along[1],
            to[0],
            to[1],
            to[2],
            top_y,
            takeoff_end_m,
            fall_start_m,
        ];
        if !numbers.iter().all(|v| v.is_finite()) {
            return None;
        }
        let length_sq = along[0] * along[0] + along[1] * along[1];
        if (length_sq - 1.0).abs() > 1e-9 {
            return None;
        }
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        let length_m = (dx * dx + dz * dz).sqrt();
        if length_m.is_nan() || length_m <= 0.0 || (dx / length_m - along[0]).abs() > 1e-9 {
            return None;
        }
        if !(0.0 <= takeoff_end_m && takeoff_end_m <= fall_start_m && fall_start_m <= length_m) {
            return None;
        }
        let ticks = Self::ticks_for(top_y - from[1]);
        (ticks > 0).then_some(Vault {
            from,
            along,
            length_m,
            takeoff_end_m,
            fall_start_m,
            peak_y: top_y + CLEARANCE_M + HUMP_M,
            to,
            top_y,
            kind,
            takeoff_ticks: (f64::from(ticks) * TAKEOFF_SHARE).round().max(1.0) as u32,
            ticks,
            done: 0,
        })
    }

    /// How many ticks a vault over a top `height_m` above the feet takes: [`MIN_TIME_S`] at
    /// a step ([`STEP_HEIGHT_M`]), growing to [`MAX_TIME_S`] at [`MAX_HEIGHT_M`], rounded
    /// to whole ticks; 0 without a rise.
    pub fn ticks_for(height_m: f64) -> u32 {
        if !height_m.is_finite() || height_m <= STEP_HEIGHT_M {
            return 0;
        }
        let share = ((height_m - STEP_HEIGHT_M) / (MAX_HEIGHT_M - STEP_HEIGHT_M)).clamp(0.0, 1.0);
        let seconds = MIN_TIME_S + (MAX_TIME_S - MIN_TIME_S) * share;
        (seconds * f64::from(TICK_HZ)).round().max(1.0) as u32
    }

    /// How far the feet rise, metres: the obstacle's top over where they left the ground.
    pub fn height_m(&self) -> f64 {
        self.top_y - self.from[1]
    }

    /// Whether the move is over.
    pub fn is_done(&self) -> bool {
        self.done >= self.ticks
    }

    /// Where the feet are `done` ticks into the move: along the path and up its arc. `None`
    /// when the numbers give nothing finite (the caller ends the move where it stands).
    pub fn point_at(&self, done: u32) -> Option<[f64; 3]> {
        let [fx, fy, fz] = self.from;
        let takeoff = f64::from(self.takeoff_ticks.min(self.ticks.max(1)));
        let (s, y) = if f64::from(done) <= takeoff || takeoff <= 0.0 {
            let v = (f64::from(done) / takeoff).clamp(0.0, 1.0);
            (self.takeoff_end_m * v, fy + (self.peak_y - fy) * ease(v))
        } else {
            let crossing = f64::from(self.ticks) - takeoff;
            let w = ((f64::from(done) - takeoff) / crossing).clamp(0.0, 1.0);
            let s = self.takeoff_end_m + (self.length_m - self.takeoff_end_m) * w;
            (s, self.height_at(s))
        };
        let point = [
            fx + self.along[0] * s,
            if done >= self.ticks { self.to[1] } else { y },
            fz + self.along[1] * s,
        ];
        point.iter().all(|v| v.is_finite()).then_some(point)
    }

    /// The height of the feet `s` metres along the path once the body crosses: the peak
    /// until [`Vault::fall_start_m`], then easing down to the landing.
    fn height_at(&self, s: f64) -> f64 {
        let span = self.length_m - self.fall_start_m;
        if s < self.fall_start_m || span <= 0.0 {
            return self.peak_y;
        }
        self.peak_y + (self.to[1] - self.peak_y) * ease((s - self.fall_start_m) / span)
    }
}

/// The half cosine: 0 at 0, 1 at 1, flat at both ends.
fn ease(v: f64) -> f64 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (1.0 - deg_to_rad(180.0 * v).pcos()) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_grows_with_the_height_and_is_whole_ticks() {
        assert_eq!(Vault::ticks_for(0.35), 0, "a step is not vaulted");
        assert_eq!(Vault::ticks_for(f64::NAN), 0);
        assert_eq!(Vault::ticks_for(0.35 + 1e-9), 36, "0.6 s at a step");
        assert_eq!(Vault::ticks_for(MAX_HEIGHT_M), 72, "1.2 s at the highest");
        assert_eq!(Vault::ticks_for(2.0), 72, "clamped");
        let wall = Vault::ticks_for(1.0);
        assert!(wall > 36 && wall < 72, "{wall}");
    }

    #[test]
    fn the_arc_rises_holds_and_falls_onto_its_landing() {
        // Over a wall 1 m up, 0.2 m thick, touched by the circle: 0.6 m of path.
        let v = Vault::new(
            [0.0, 0.0, 0.0],
            [0.0, -1.0],
            [0.0, 0.0, -0.6],
            1.0,
            VaultKind::Over,
            0.0,
            0.2,
        )
        .unwrap();
        assert_eq!(v.ticks, 61);
        assert_eq!(v.takeoff_ticks, 20);
        assert_eq!(v.peak_y, 1.0 + CLEARANCE_M + HUMP_M);
        assert_eq!(v.point_at(0), Some([0.0, 0.0, 0.0]));
        // The take-off: straight up, no way along the path (the wall is touched).
        let top = v.point_at(20).unwrap();
        assert_eq!(top, [0.0, v.peak_y, 0.0]);
        let half = v.point_at(10).unwrap();
        assert!((half[1] - 0.625).abs() < 1e-9 && half[2] == 0.0, "{half:?}");
        // The crossing: the peak while the body is over the wall, easing down after.
        let early = v.point_at(27).unwrap();
        assert!(
            early[2] < 0.0 && early[2] > -0.2 && early[1] == v.peak_y,
            "{early:?}"
        );
        let late = v.point_at(54).unwrap();
        assert!(
            late[2] < -0.2 && late[1] < v.peak_y && late[1] > 0.0,
            "{late:?}"
        );
        assert_eq!(v.point_at(61), Some(v.to), "lands exactly");
        // Never below the top while the feet are over the wall, never through it.
        for k in 1..=61 {
            let p = v.point_at(k).unwrap();
            if p[2] < 0.0 && p[2] > -0.2 {
                assert!(p[1] >= 1.0, "{k}: {p:?}");
            }
        }
    }

    #[test]
    fn a_take_off_may_move_as_far_as_the_near_side() {
        let v = Vault::new(
            [1.0, 2.0, 3.0],
            [1.0, 0.0],
            [2.5, 2.0, 3.0],
            2.5,
            VaultKind::Onto,
            0.5,
            1.0,
        )
        .unwrap();
        let a = v.point_at(v.takeoff_ticks).unwrap();
        assert!(
            (a[0] - 1.5).abs() < 1e-12 && (a[1] - v.peak_y).abs() < 1e-12,
            "{a:?}"
        );
        assert!(v.height_m() > 0.0 && v.height_m() < 1.0);
    }

    #[test]
    fn bad_numbers_make_no_vault() {
        assert!(
            Vault::new(
                [0.0; 3],
                [0.0, 2.0],
                [0.0, 0.0, -1.0],
                1.0,
                VaultKind::Over,
                0.0,
                0.2
            )
            .is_none()
        );
        assert!(
            Vault::new(
                [0.0; 3],
                [0.0, -1.0],
                [0.0, 0.0, 0.0],
                1.0,
                VaultKind::Over,
                0.0,
                0.2
            )
            .is_none()
        );
        assert!(
            Vault::new(
                [f64::NAN, 0.0, 0.0],
                [0.0, -1.0],
                [0.0, 0.0, -1.0],
                1.0,
                VaultKind::Over,
                0.0,
                0.2
            )
            .is_none()
        );
        assert!(
            Vault::new(
                [0.0; 3],
                [0.0, -1.0],
                [1.0, 0.0, 0.0],
                1.0,
                VaultKind::Over,
                0.0,
                0.2
            )
            .is_none()
        );
        assert!(
            Vault::new(
                [0.0; 3],
                [0.0, -1.0],
                [0.0, 0.0, -1.0],
                0.2,
                VaultKind::Over,
                0.0,
                0.2
            )
            .is_none()
        );
        assert!(
            Vault::new(
                [0.0; 3],
                [0.0, -1.0],
                [0.0, 0.0, -1.0],
                1.0,
                VaultKind::Over,
                0.5,
                0.2
            )
            .is_none()
        );
        assert_eq!(VaultKind::Over.name(), "over");
        assert_eq!(VaultKind::Onto.name(), "onto");
    }
}
