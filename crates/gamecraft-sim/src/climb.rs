//! Climbing a ladder: the smallest climb a character makes over an off-mesh link of kind
//! `ladder` (`docs/design/navigation.md`, *Off-mesh links*).
//!
//! A ladder is a `nav_link` of a world with two points: where the character stands before it
//! and where it stands at the top. The behaviour, walking a route over the mesh, brings the
//! character within [`crate::walk::LINK_REACH_M`] of the first point and asks for the climb
//! every tick it is on it ([`crate::behaviour`]); the simulation carries the body from where
//! it stands to the landing in a straight line, at [`CLIMB_SPEED_MPS`], without gravity or
//! collisions, holds it [`CLIMB_TOP_TICKS`] at the top (a climb ends with a look around), and
//! puts it on its feet at the landing. When the ask stops before that (the character went
//! down, its behaviour changed), the body lets go and falls from where it is.
//!
//! The ladder itself is not modelled: no rung is checked, no hand holds the character. What
//! the climb moves is the body's position only, so the state hash covers it ([`Climb`] is in
//! the hash under its own mark, and only while somebody climbs).

use gamecraft_world::limits::NAV_LINK_LENGTH_MAX_M;

/// How fast a character climbs, metres per second: a ladder is slow next to walking.
pub const CLIMB_SPEED_MPS: f64 = 1.0;
/// How many ticks the character stands at the top of a ladder before it goes on: half a
/// second, as long as a look around takes.
pub const CLIMB_TOP_TICKS: u16 = 30;

/// A climb in progress: from where the character stood when it took the ladder to where it
/// gets off, how far it is along that line, and how long it waits at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Climb {
    /// Where the character stood when it took the ladder.
    pub from: [f64; 3],
    /// Where it gets off.
    pub to: [f64; 3],
    /// How far along the line it is, metres.
    pub gone_m: f64,
    /// The ticks left at the top, once it is there.
    pub top_ticks: u16,
}

impl Climb {
    /// The climb from `from` to `to`: `None` when either is not a finite place, when they
    /// are the same place (nothing to climb), or when the line is longer than a link may be
    /// ([`NAV_LINK_LENGTH_MAX_M`]).
    pub fn new(from: [f64; 3], to: [f64; 3]) -> Option<Climb> {
        let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
        let length = (dx * dx + dy * dy + dz * dz).sqrt();
        if ![from[0], from[1], from[2], to[0], to[1], to[2], length]
            .iter()
            .all(|v| v.is_finite())
            || length <= 1e-6
            || length > NAV_LINK_LENGTH_MAX_M
        {
            return None;
        }
        Some(Climb {
            from,
            to,
            gone_m: 0.0,
            top_ticks: 0,
        })
    }

    /// The length of the climb, metres.
    pub fn length_m(&self) -> f64 {
        let (dx, dy, dz) = (
            self.to[0] - self.from[0],
            self.to[1] - self.from[1],
            self.to[2] - self.from[2],
        );
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    /// Where the body is on the line.
    pub fn position(&self) -> [f64; 3] {
        let length = self.length_m();
        if !(length.is_finite() && length > 1e-6) {
            return self.from;
        }
        let t = (self.gone_m / length).clamp(0.0, 1.0);
        [
            self.from[0] + (self.to[0] - self.from[0]) * t,
            self.from[1] + (self.to[1] - self.from[1]) * t,
            self.from[2] + (self.to[2] - self.from[2]) * t,
        ]
    }

    /// Whether the body is at the top.
    pub fn at_top(&self) -> bool {
        self.gone_m >= self.length_m()
    }

    /// One tick of the climb: up the line, then the wait at the top. `true` when the climb is
    /// over and the body stands at the landing.
    pub fn advance(&mut self) -> bool {
        let length = self.length_m();
        if self.gone_m < length {
            self.gone_m = (self.gone_m + CLIMB_SPEED_MPS * crate::DT).min(length);
            if self.gone_m < length {
                return false;
            }
            // Arrived this tick; the wait starts next tick.
            self.top_ticks = CLIMB_TOP_TICKS;
            return false;
        }
        self.top_ticks = self.top_ticks.saturating_sub(1);
        self.top_ticks == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_climb_goes_up_at_its_speed_waits_at_the_top_and_ends_on_the_landing() {
        let mut climb = Climb::new([0.0, 0.0, 0.0], [0.5, 2.0, 0.0]).unwrap();
        assert!(!climb.at_top());
        let ticks_up = (2.06_f64 / CLIMB_SPEED_MPS / crate::DT).ceil() as u64;
        let mut ticks = 0;
        while !climb.at_top() {
            assert!(!climb.advance());
            ticks += 1;
            assert!(ticks < 1000);
        }
        // The line is 2.06 m long: that many seconds at the ladder's speed, in ticks.
        assert_eq!(ticks, ticks_up);
        let top = climb.position();
        assert!((top[0] - 0.5).abs() < 1e-9 && (top[1] - 2.0).abs() < 1e-9);
        // The wait at the top: CLIMB_TOP_TICKS ticks more, then it is over, at the landing.
        for _ in 0..u64::from(CLIMB_TOP_TICKS - 1) {
            assert!(!climb.advance());
        }
        assert!(climb.advance());
        assert_eq!(climb.position(), climb.to);
    }

    #[test]
    fn a_climb_refuses_what_is_not_a_line_to_climb() {
        assert!(Climb::new([0.0; 3], [0.0; 3]).is_none());
        assert!(Climb::new([f64::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]).is_none());
        assert!(Climb::new([0.0, 0.0, 0.0], [NAV_LINK_LENGTH_MAX_M + 1.0, 0.0, 0.0]).is_none());
        assert!(Climb::new([0.0, 0.0, 0.0], [NAV_LINK_LENGTH_MAX_M, 0.0, 0.0]).is_some());
    }
}
