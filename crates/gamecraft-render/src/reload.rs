//! A visible reload (`docs/design/held-weapon.md`, *A visible reload*): the pose a picture
//! plays over a reload's own time, as key points on the reload's phase. The simulation keeps
//! the reload (its time is `reload_s` or `reload_empty_s`, plus the `access_s` of the slot the
//! magazine comes from) and says how far it is; the picture, in both persons, plays this
//! sequence over it: the weapon tilts, the support hand leaves the handguard for the magazine
//! well, draws the magazine, carries it to the pouch and comes back with the full one, seats
//! it, and, when the weapon was empty, goes on to the charging handle, pulls it and lets go.
//! A weapon whose file has a clip named `reload` (or `reload_empty`) plays that clip instead,
//! fitted to the reload's time as a shot's clip is to its cycle.
//!
//! A pure function of the phase and of whether the weapon was empty: picture only, never
//! hashed, never fed back into the simulation. In `f32` like [`crate::hold`].

use glam::{Quat, Vec3};

/// The reload's key points, as shares of its whole time: the weapon is tilted by [`TILTED`];
/// the support hand reaches the magazine at [`TO_MAGAZINE`], has drawn it at [`DRAWN`],
/// reaches the pouch at [`AT_POUCH`] and is back at the well with the new magazine at
/// [`BACK`] (the half of the reload), has seated it at [`SEATED`]; for a weapon that ran
/// empty it reaches the charging handle at [`AT_HANDLE`], has pulled it at [`PULLED`] and
/// let it go at [`RELEASED`]; it is back on the handguard and the weapon is level at 1.
pub const TILTED: f32 = 0.10;
pub const TO_MAGAZINE: f32 = 0.16;
pub const DRAWN: f32 = 0.28;
pub const AT_POUCH: f32 = 0.36;
pub const BACK: f32 = 0.50;
pub const SEATED: f32 = 0.64;
pub const AT_HANDLE: f32 = 0.76;
pub const PULLED: f32 = 0.86;
pub const RELEASED: f32 = 0.93;
/// From where the weapon comes back level: after the hand is back on the handguard, or on the
/// handle it still pulls.
pub const UNTILTING: f32 = 0.90;

/// How far the magazine comes out of the well, metres: a 20 cm magazine shows clear of it,
/// and the arm reaches. An **estimate**, to be matched by a play test.
pub const MAGAZINE_OUT_M: f32 = 0.16;
/// Where the support hand holds a magazine: this far under its seat, on its lower half.
pub const MAGAZINE_HOLD_M: f32 = 0.10;
/// From the magazine's seat to the pouch, in the well's axes (left, down and back towards
/// the body), metres: where the support hand carries the old magazine and takes the new one.
pub const POUCH_FROM_WELL_M: [f32; 3] = [-0.10, -0.16, 0.08];
/// How far the charging handle is pulled, metres, along the bore towards the stock.
pub const HANDLE_PULL_M: f32 = 0.10;

/// Where the weapon is brought while it reloads, in the body's axes (left, up and back, as
/// the body faces -Z), the whole of it at [`TILTED`]: in towards the middle, that the support
/// hand reaches the well and the charging handle. Metres.
pub const PULL_M: [f32; 3] = [-0.12, 0.08, 0.06];
/// The weapon's tilt while it reloads, degrees: turned to the left and up, as the support
/// hand has to reach the well from the left shoulder, and rolled so that the well faces it.
/// An **estimate**, to be matched by a play test.
pub const TILT_YAW_DEG: f32 = 20.0;
pub const TILT_PITCH_DEG: f32 = 30.0;
pub const TILT_ROLL_DEG: f32 = -25.0;
/// The same through the eyes, where the weapon is near and the hand is not drawn: less up
/// (the muzzle stays near the view's middle) and more rolled, that the well shows; and
/// brought left and a little down and back, towards where the magazine is changed, instead
/// of in towards a shoulder. An **estimate**.
pub const TILT_FIRST_YAW_DEG: f32 = 20.0;
pub const TILT_FIRST_PITCH_DEG: f32 = 10.0;
pub const TILT_FIRST_ROLL_DEG: f32 = -35.0;
pub const PULL_FIRST_M: [f32; 3] = [-0.05, -0.02, 0.02];

/// The weapon's nodes and sockets a reload moves, by the agreed names: the magazine (the node
/// [`gamecraft_world::Drops`] names, `magazine` when a launcher declares none), the charging
/// handle, and their sockets.
pub const MAGAZINE_NODE: &str = "magazine";
pub const HANDLE_NODE: &str = "charging_handle";
pub const WELL_SOCKET: &str = "magazine_well";
pub const HANDLE_SOCKET: &str = "charging_handle";

/// The clips a weapon's file may hold for a reload, by name: the one for a weapon that ran
/// empty where the file has it, else the one for any reload ([`clip_name`]).
pub const CLIP: &str = "reload";
pub const CLIP_EMPTY: &str = "reload_empty";

/// A reload under way for a picture, from what the simulation says
/// (`gamecraft_sim::Sim::reload_of`): handed to [`crate::WorldRenderer::set_reloads`] every
/// frame. Nothing of it is kept in a document or hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReloadPose {
    /// How far the reload is: 0 as it starts, 1 as it ends.
    pub done: f64,
    /// The weapon was empty when the reload began: the charging handle is pulled at the end.
    pub empty: bool,
    /// The reload's whole time, seconds: what a clip of the weapon's file is fitted to.
    pub total_s: f64,
}

/// A place the support hand holds during a reload.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// The handguard, as it holds the weapon.
    Handguard,
    /// The magazine in the well, `out_m` under its seat: the hand is drawing it or seating
    /// it, and the magazine moves with it.
    Magazine { out_m: f32 },
    /// The pouch, with a magazine: the old one put away, the new one taken.
    Pouch,
    /// The charging handle, pulled `pull` of [`HANDLE_PULL_M`] back (0 to 1).
    Handle { pull: f32 },
}

impl Place {
    /// The magazine's displacement from its seat, in the well's axes, while the hand is
    /// here: none from the handguard and the handle, down the well as it is drawn, and on to
    /// the pouch from there.
    pub fn magazine_offset(&self) -> Vec3 {
        match self {
            Place::Handguard | Place::Handle { .. } => Vec3::ZERO,
            Place::Magazine { out_m } => Vec3::new(0.0, -out_m, 0.0),
            Place::Pouch => Vec3::new(0.0, -MAGAZINE_OUT_M, 0.0) + Vec3::from(POUCH_FROM_WELL_M),
        }
    }

    /// How far the charging handle is pulled back, 0 to 1.
    pub fn pull(&self) -> f32 {
        match self {
            Place::Handle { pull } => *pull,
            _ => 0.0,
        }
    }
}

/// Where the support hand is: at `to`, or on its way from `from` to it, `part` of the way (0
/// to 1). What moves (the magazine, the handle) is where `from` has it, and goes with the
/// hand to where `to` has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    pub from: Place,
    pub to: Place,
    pub part: f32,
}

impl Hand {
    /// The magazine's displacement from its seat, in the well's axes.
    pub fn magazine_offset(&self) -> Vec3 {
        self.from
            .magazine_offset()
            .lerp(self.to.magazine_offset(), self.part)
    }

    /// How far the charging handle is pulled back, 0 to 1.
    pub fn pull(&self) -> f32 {
        self.from.pull() + (self.to.pull() - self.from.pull()) * self.part
    }
}

/// What a reload does at a phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// How far the weapon is tilted for the reload, 0 to 1 ([`tilt`]).
    pub tilt: f32,
    /// Where the support hand is.
    pub hand: Hand,
}

impl Pose {
    /// The magazine's displacement from its seat, in the well's axes.
    pub fn magazine_offset(&self) -> Vec3 {
        self.hand.magazine_offset()
    }

    /// The charging handle's displacement from its rest, in the weapon's axes.
    pub fn handle_offset(&self) -> Vec3 {
        Vec3::new(0.0, 0.0, HANDLE_PULL_M * self.hand.pull())
    }
}

/// How far `x` has gone from `from` to `to`: 0 up to `from`, 1 from `to`, a number that is
/// not finite counts as 0.
fn ramp(x: f32, from: f32, to: f32) -> f32 {
    if !(x.is_finite() && from.is_finite() && to.is_finite()) {
        return 0.0;
    }
    if to <= from {
        return f32::from(x >= to);
    }
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// The hand on the segments of the reload: each from a phase to one up to it (`since` below
/// `until`), from a place to another, `part` of the way between the two; past the last, at
/// the last segment's end.
fn on_segments(done: f32, segments: &[(f32, f32, Place, Place)]) -> Hand {
    let (since, until, from, to) = segments
        .iter()
        .find(|(_, until, _, _)| done < *until)
        .or_else(|| segments.last())
        .copied()
        .unwrap_or((0.0, 1.0, Place::Handguard, Place::Handguard));
    let part = ramp(done, since, until);
    if from == to {
        Hand {
            from,
            to,
            part: 0.0,
        }
    } else if part <= 0.0 {
        Hand {
            from,
            to: from,
            part: 0.0,
        }
    } else if part >= 1.0 {
        Hand {
            from: to,
            to,
            part: 0.0,
        }
    } else {
        Hand { from, to, part }
    }
}

/// The pose of a reload at `done` (0 to 1, clamped) of its time, for a weapon that was empty
/// (`empty`: the charging handle is pulled at the end) or not. Finite for any phase.
pub fn pose_at(done: f32, empty: bool) -> Pose {
    let done = if done.is_finite() {
        done.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let tilt = ramp(done, 0.0, TILTED) * (1.0 - ramp(done, UNTILTING, 1.0));
    let guard = Place::Handguard;
    let well = Place::Magazine { out_m: 0.0 };
    let out = Place::Magazine {
        out_m: MAGAZINE_OUT_M,
    };
    let pouch = Place::Pouch;
    // The magazine: the hand comes to it, draws it, carries it to the pouch, comes back with
    // the new one and seats it.
    let magazine = [
        (0.0, TILTED * 0.4, guard, guard),
        (TILTED * 0.4, TO_MAGAZINE, guard, well),
        (TO_MAGAZINE, DRAWN, well, out),
        (DRAWN, AT_POUCH, out, pouch),
        (AT_POUCH, BACK, pouch, out),
        (BACK, SEATED, out, well),
    ];
    let hand = if done < SEATED {
        on_segments(done, &magazine)
    } else {
        // Seated. A weapon that had rounds: the hand goes back to the handguard. One that ran
        // empty: on to the charging handle, pull it, let it go, then the handguard.
        let held = Place::Handle { pull: 0.0 };
        let pulled = Place::Handle { pull: 1.0 };
        let after = if empty {
            [
                (SEATED, AT_HANDLE, well, held),
                (AT_HANDLE, PULLED, held, pulled),
                (PULLED, RELEASED, pulled, held),
                (RELEASED, (RELEASED + 0.07).min(1.0), held, guard),
                ((RELEASED + 0.07).min(1.0), 1.0, guard, guard),
            ]
        } else {
            [
                (SEATED, SEATED + 0.10, well, guard),
                (SEATED + 0.10, 1.0, guard, guard),
                (1.0, 1.0, guard, guard),
                (1.0, 1.0, guard, guard),
                (1.0, 1.0, guard, guard),
            ]
        };
        on_segments(done, &after)
    };
    Pose { tilt, hand }
}

/// The weapon's tilt for the reload, `tilt` of the whole way (0 to 1, clamped): a unit
/// rotation in the weapon's own axes.
pub fn tilt(tilt: f32) -> Quat {
    turned(tilt, TILT_YAW_DEG, TILT_PITCH_DEG, TILT_ROLL_DEG)
}

/// [`tilt`] as the first person plays it ([`TILT_FIRST_YAW_DEG`] and its kin).
pub fn tilt_first_person(tilt: f32) -> Quat {
    turned(
        tilt,
        TILT_FIRST_YAW_DEG,
        TILT_FIRST_PITCH_DEG,
        TILT_FIRST_ROLL_DEG,
    )
}

fn turned(tilt: f32, yaw_deg: f32, pitch_deg: f32, roll_deg: f32) -> Quat {
    let tilt = if tilt.is_finite() {
        tilt.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Quat::from_euler(
        glam::EulerRot::YXZ,
        (yaw_deg * tilt).to_radians(),
        (pitch_deg * tilt).to_radians(),
        (roll_deg * tilt).to_radians(),
    )
}

/// The clip a weapon's file plays for a reload, `has` saying which clips it has: `reload_empty`
/// for a weapon that ran empty where the file has it, else `reload`; `None` where it has
/// neither, and the picture plays the procedural sequence.
pub fn clip_name(empty: bool, has: impl Fn(&str) -> bool) -> Option<&'static str> {
    if empty && has(CLIP_EMPTY) {
        Some(CLIP_EMPTY)
    } else if has(CLIP) {
        Some(CLIP)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn at(place: Place) -> Hand {
        Hand {
            from: place,
            to: place,
            part: 0.0,
        }
    }

    fn between(a: Place, b: Place) -> impl Fn(&Hand) -> bool {
        move |h: &Hand| h.from == a && h.to == b && h.part > 0.0 && h.part < 1.0
    }

    /// The sequence in order: the hand on the handguard, to the magazine, drawing it, away to
    /// the pouch and back (halfway it is at the well with the new magazine), seating it, and
    /// back to the handguard; the magazine is out of the well while the swap is made and
    /// seated again at the end.
    #[test]
    fn the_hand_goes_through_the_sequence_over_the_reload() {
        let well = Place::Magazine { out_m: 0.0 };
        let out = Place::Magazine {
            out_m: MAGAZINE_OUT_M,
        };
        let start = pose_at(0.0, false);
        assert_eq!(start.hand, at(Place::Handguard));
        assert_eq!(start.tilt, 0.0);
        assert_eq!(start.magazine_offset(), Vec3::ZERO);
        assert_eq!(pose_at(TILTED, false).tilt, 1.0);
        assert!(between(Place::Handguard, well)(
            &pose_at(TILTED, false).hand
        ));
        assert_eq!(pose_at(TO_MAGAZINE, false).hand, at(well));
        assert!(between(well, out)(
            &pose_at((TO_MAGAZINE + DRAWN) * 0.5, false).hand
        ));
        let drawing = pose_at((TO_MAGAZINE + DRAWN) * 0.5, false).magazine_offset();
        assert!(drawing.y < 0.0 && drawing.y > -MAGAZINE_OUT_M, "{drawing}");
        assert_eq!(pose_at(AT_POUCH, false).hand, at(Place::Pouch));
        let swap = pose_at(AT_POUCH, false).magazine_offset();
        assert!(
            swap.length() > MAGAZINE_OUT_M && swap.y < 0.0 && swap.x < 0.0,
            "away from the well, down and to the left: {swap}"
        );
        // Halfway, the hand is back at the well with the new magazine.
        assert_eq!(pose_at(0.5, false).hand, at(out));
        assert!(close(
            pose_at(0.5, false).magazine_offset().y,
            -MAGAZINE_OUT_M
        ));
        assert_eq!(pose_at(SEATED, false).hand, at(well));
        assert_eq!(pose_at(SEATED, false).magazine_offset(), Vec3::ZERO);
        assert!(between(well, Place::Handguard)(
            &pose_at(SEATED + 0.05, false).hand
        ));
        assert_eq!(pose_at(0.8, false).hand, at(Place::Handguard));
        assert_eq!(pose_at(1.0, false).hand, at(Place::Handguard));
        assert_eq!(pose_at(1.0, false).tilt, 0.0);
        // The offset only ever moves the magazine along the way out and back: never up.
        for step in 0..=100 {
            let offset = pose_at(step as f32 / 100.0, false).magazine_offset();
            assert!(offset.y <= 0.0 && offset.is_finite(), "{offset}");
        }
    }

    /// A weapon that ran empty has its charging handle pulled after the magazine is seated,
    /// and let go before the end; one that had rounds goes back to the handguard.
    #[test]
    fn only_an_empty_weapon_is_charged() {
        let held = Place::Handle { pull: 0.0 };
        let pulled = Place::Handle { pull: 1.0 };
        assert!(between(Place::Magazine { out_m: 0.0 }, held)(
            &pose_at(0.7, true).hand
        ));
        assert_eq!(pose_at(PULLED, true).hand, at(pulled));
        assert!(close(
            pose_at(PULLED, true).handle_offset().z,
            HANDLE_PULL_M
        ));
        assert_eq!(pose_at(PULLED, true).magazine_offset(), Vec3::ZERO);
        assert!(between(pulled, held)(&pose_at(0.9, true).hand));
        assert!(between(held, Place::Handguard)(&pose_at(0.95, true).hand));
        assert_eq!(pose_at(1.0, true).hand, at(Place::Handguard));
        assert_eq!(pose_at(1.0, true).tilt, 0.0);
        assert_eq!(pose_at(PULLED, false).hand, at(Place::Handguard));
        assert_eq!(pose_at(PULLED, false).handle_offset(), Vec3::ZERO);
    }

    /// A phase that is not a number is the start; the tilt never leaves 0 to 1 and the offsets
    /// are finite.
    #[test]
    fn any_phase_gives_a_finite_pose() {
        for done in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY, -1.0, 2.0] {
            let pose = pose_at(done, true);
            assert!((0.0..=1.0).contains(&pose.tilt), "{done}");
            assert!(pose.magazine_offset().is_finite() && pose.handle_offset().is_finite());
            assert!((0.0..=1.0).contains(&pose.hand.part));
            assert!(tilt(pose.tilt).is_finite());
        }
    }

    /// A file with both clips plays the one for the reload; one clip plays for both; a file
    /// without them plays the procedural sequence.
    #[test]
    fn the_clip_is_chosen_by_what_the_file_has() {
        let both = |n: &str| n == CLIP || n == CLIP_EMPTY;
        let plain = |n: &str| n == CLIP;
        let none = |_: &str| false;
        assert_eq!(clip_name(true, both), Some(CLIP_EMPTY));
        assert_eq!(clip_name(false, both), Some(CLIP));
        assert_eq!(clip_name(true, plain), Some(CLIP));
        assert_eq!(clip_name(true, none), None);
    }
}
