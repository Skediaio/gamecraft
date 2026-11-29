//! An entity's orientation: three angles in degrees, turned into vectors and quaternions.
//!
//! An entity is turned by a yaw about +Y, then a pitch about its own (turned) +X, then a roll
//! about its own (twice turned) +Z: intrinsic rotations, each positive one following the
//! right-hand rule (counter-clockwise seen from the positive end of its axis). So a yaw of 0
//! faces north (-Z) and 90 west ([`crate::yaw_forward`]), a positive pitch raises the front,
//! and a positive roll tips the top towards the entity's left (-X).
//!
//! Everything here is deterministic: the sines and cosines go through [`Portable`], so a
//! document gives the same vectors and the same quaternion on every platform. An orientation
//! without pitch or roll (*upright*) takes the paths every consumer had before the tilt
//! existed, to the bit, so a world with yaws only hashes and renders as it did.

use crate::Portable;
use crate::{deg_to_rad, rad_to_deg, wrap_deg, wrap_deg_signed};
use glam::DQuat;

/// The largest pitch or roll an entity's document holds, in degrees either way. A yaw is any
/// finite number, as it always was (it wraps).
pub const MAX_TILT_DEG: f64 = 180.0;

/// How an entity is turned: `yaw_deg` about +Y, then `pitch_deg` about its own +X, then
/// `roll_deg` about its own +Z. All zero faces north, upright.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Orientation {
    /// The turn about +Y, degrees counter-clockwise seen from above: 0 faces north (-Z).
    pub yaw_deg: f64,
    /// The pitch about the entity's own +X after the yaw, degrees: positive raises its front.
    /// 0 when the entity is not tilted.
    pub pitch_deg: f64,
    /// The roll about the entity's own +Z after the pitch, degrees: positive tips its top
    /// towards its left. 0 when the entity is not tilted.
    pub roll_deg: f64,
}

/// A unit quaternion as `[x, y, z, w]`.
type Quat = [f64; 4];

/// The Hamilton product `a * b`: the rotation `b` applied first, then `a`.
fn mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// `v` turned by the unit quaternion `q`.
fn rotate(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = q;
    let [vx, vy, vz] = v;
    // t = 2 (q.xyz x v); v' = v + w t + q.xyz x t.
    let (tx, ty, tz) = (
        2.0 * (y * vz - z * vy),
        2.0 * (z * vx - x * vz),
        2.0 * (x * vy - y * vx),
    );
    [
        vx + w * tx + (y * tz - z * ty),
        vy + w * ty + (z * tx - x * tz),
        vz + w * tz + (x * ty - y * tx),
    ]
}

/// The rotation that undoes `q`: the conjugate of a unit quaternion.
fn undo(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// `(sin, cos)` of half the angle, in degrees.
fn half_sin_cos(deg: f64) -> (f64, f64) {
    (deg_to_rad(deg) * 0.5).psin_cos()
}

impl Orientation {
    /// Turned by `yaw_deg` about +Y only.
    pub const fn yaw(yaw_deg: f64) -> Self {
        Orientation {
            yaw_deg,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        }
    }

    /// Whether neither pitch nor roll is given (a negative zero counts as none): the
    /// orientation every entity had before the tilt existed.
    pub fn is_upright(&self) -> bool {
        self.pitch_deg == 0.0 && self.roll_deg == 0.0
    }

    /// Whether every angle is a finite number.
    pub fn is_finite(&self) -> bool {
        self.yaw_deg.is_finite() && self.pitch_deg.is_finite() && self.roll_deg.is_finite()
    }

    /// `(sin, cos)` of the yaw: what a consumer that turns about +Y only takes.
    pub fn yaw_sin_cos(&self) -> (f64, f64) {
        deg_to_rad(self.yaw_deg).psin_cos()
    }

    /// The unit quaternion `[x, y, z, w]` of the three turns: yaw about Y, then pitch about
    /// X, then roll about Z.
    fn quat(&self) -> Quat {
        if self.is_upright() {
            let (s, c) = half_sin_cos(self.yaw_deg);
            return [0.0, s, 0.0, c];
        }
        let (sy, cy) = half_sin_cos(self.yaw_deg);
        let (sx, cx) = half_sin_cos(self.pitch_deg);
        let (sz, cz) = half_sin_cos(self.roll_deg);
        mul(
            mul([0.0, sy, 0.0, cy], [sx, 0.0, 0.0, cx]),
            [0.0, 0.0, sz, cz],
        )
    }

    /// The same rotation as a glam quaternion: what a glTF node and VisionCraft take
    /// (`[x, y, z, w]`), the same as `DQuat::from_euler(EulerRot::YXZ, yaw, pitch, roll)`
    /// with the angles in radians. An upright orientation gives exactly
    /// `DQuat::from_rotation_y(yaw)`.
    pub fn quaternion(&self) -> DQuat {
        if self.is_upright() {
            return DQuat::from_rotation_y(deg_to_rad(self.yaw_deg));
        }
        let [x, y, z, w] = self.quat();
        DQuat::from_xyzw(x, y, z, w)
    }

    /// The orientation of a unit quaternion: the angles whose [`Orientation::quaternion`] it
    /// is, the yaw in 0 to 360, the pitch in -90 to 90 and the roll in -180 to 180 (at a
    /// pitch of exactly 90 the yaw and the roll describe one turn, and the roll is read as
    /// 0). Only a unit quaternion describes a rotation: of any other the angles mean
    /// nothing (a non-finite one gives non-finite angles); nothing panics.
    pub fn of_quaternion(q: DQuat) -> Orientation {
        Self::of_quat([q.x, q.y, q.z, q.w])
    }

    /// [`Orientation::of_quaternion`] of a `[x, y, z, w]` quaternion.
    fn of_quat(q: Quat) -> Orientation {
        // The images of the entity's own axes are the columns of the rotation matrix.
        let col_x = rotate(q, [1.0, 0.0, 0.0]);
        let col_y = rotate(q, [0.0, 1.0, 0.0]);
        let col_z = rotate(q, [0.0, 0.0, 1.0]);
        // R[1][2] = -sin(pitch); R[0][2] = sin(yaw) cos(pitch); R[2][2] = cos(yaw)
        // cos(pitch); R[1][0] = cos(pitch) sin(roll); R[1][1] = cos(pitch) cos(roll).
        // The pitch comes from its sine against the length of the other two (its cosine,
        // 0 or more): an inverse sine loses half its digits straight up and down.
        let cos_pitch = col_z[0].phypot(col_z[2]);
        let pitch = (-col_z[1]).patan2(cos_pitch);
        let (yaw, roll) = if cos_pitch > 1e-12 {
            (col_z[0].patan2(col_z[2]), col_x[1].patan2(col_y[1]))
        } else {
            // Straight up or down: R[0][0] = cos(yaw - roll), R[2][0] = -sin(yaw - roll).
            ((-col_x[2]).patan2(col_x[0]), 0.0)
        };
        Orientation {
            yaw_deg: wrap_deg(rad_to_deg(yaw)),
            pitch_deg: rad_to_deg(pitch),
            roll_deg: wrap_deg_signed(rad_to_deg(roll)),
        }
    }

    /// A point of the entity's own frame, in world axes: turned by the three angles.
    pub fn turn(&self, v: [f64; 3]) -> [f64; 3] {
        if self.is_upright() {
            let (s, c) = self.yaw_sin_cos();
            let [x, y, z] = v;
            return [x * c + z * s, y, -x * s + z * c];
        }
        rotate(self.quat(), v)
    }

    /// A world point in the entity's own frame: the inverse of [`Orientation::turn`].
    pub fn unturn(&self, v: [f64; 3]) -> [f64; 3] {
        if self.is_upright() {
            let (s, c) = self.yaw_sin_cos();
            let [x, y, z] = v;
            return [x * c - z * s, y, x * s + z * c];
        }
        rotate(undo(self.quat()), v)
    }

    /// The orientation of something turned by `local` in this entity's frame: the
    /// orientation of a child at `local` relative to a parent turned like this.
    pub fn then(&self, local: Orientation) -> Orientation {
        if self.is_upright() && local.is_upright() {
            return Orientation {
                yaw_deg: self.yaw_deg + local.yaw_deg,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            };
        }
        Orientation::of_quat(mul(self.quat(), local.quat()))
    }

    /// This orientation in the frame of `base`: what a child turned like this is relative
    /// to a parent turned like `base`. The inverse of [`Orientation::then`]:
    /// `base.then(o.relative_to(base))` turns as `o`.
    pub fn relative_to(&self, base: Orientation) -> Orientation {
        if self.is_upright() && base.is_upright() {
            return Orientation {
                yaw_deg: self.yaw_deg - base.yaw_deg,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            };
        }
        Orientation::of_quat(mul(undo(base.quat()), self.quat()))
    }

    /// An upright thing laid onto a slope whose unit normal is `normal`: turned from upright
    /// towards the downhill of that normal by `lean_deg` (at most 90), so its +Y is the
    /// leaning up axis, and then turned `yaw_deg` about that axis, as [`Orientation::yaw`]
    /// turns an upright thing about +Y. The lean is the ground's and the yaw is the thing's
    /// own, whatever the slope: the lean without a yaw is the same turn for a given normal and
    /// lean, and in the frame of that leaning copy a yawed one has a yaw only.
    ///
    /// Only the downhill of `normal` counts: the direction of its horizontal part, which for
    /// the normal of a plane points downhill. A `normal` that is not finite or has no
    /// horizontal part (flat
    /// ground), and a `lean_deg` that is not finite or not above 0, give [`Orientation::yaw`]
    /// of `yaw_deg`, to the bit. Nothing here panics; a `yaw_deg` that is not a number gives
    /// angles that are not numbers.
    pub fn leaning(normal: [f64; 3], lean_deg: f64, yaw_deg: f64) -> Orientation {
        let downhill = normal[0].phypot(normal[2]);
        if !(normal.iter().all(|v| v.is_finite())
            && lean_deg.is_finite()
            && lean_deg > 0.0
            && downhill > 0.0)
        {
            return Orientation::yaw(yaw_deg);
        }
        let lean_deg = lean_deg.min(90.0);
        let (dx, dz) = (normal[0] / downhill, normal[2] / downhill);
        // The lean: the shortest arc from +Y to the leaning up axis, a turn about the
        // horizontal axis perpendicular to the downhill, (dz, 0, -dx).
        let (s, c) = half_sin_cos(lean_deg);
        let lean = [s * dz, 0.0, -s * dx, c];
        // The yaw: a turn about the leaning up axis.
        let [ux, uy, uz] = rotate(lean, [0.0, 1.0, 0.0]);
        let (sy, cy) = half_sin_cos(yaw_deg);
        Orientation::of_quat(mul([ux * sy, uy * sy, uz * sy, cy], lean))
    }
}
