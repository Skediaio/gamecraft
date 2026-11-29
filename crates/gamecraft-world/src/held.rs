//! What a character carries in the first person: how a model is held at the hip and where
//! its sight is (`docs/design/held-weapon.md`).
//!
//! What is mounted on a character's model (a rifle on its `rifle` socket, an optic on the
//! rifle's rail) is drawn relative to the eye in a first-person view, not relative to the body:
//! it turns with the look and sits at a hip offset, or is aimed so that its sight line is the
//! eye's. The numbers are the model's to declare, on a node of its glTF file:
//!
//! ```json
//! {"name": "rifle", "extras": {"gamecraft": {"hold": {"hip_m": [0.14, -0.2, -0.2],
//!   "hip_deg": [0, 2, 4], "eye_relief_m": 0.2, "sight": "rear_sight"}}}}
//! ```
//!
//! - `hip_m`: where the model's origin sits at the hip, metres in the view's axes (glTF's:
//!   +X right, +Y up, -Z forward). Default [`DEFAULT_HIP_M`].
//! - `hip_deg`: its turn there, `[pitch, yaw, roll]` about the view's X, Y and Z (pitch up,
//!   yaw to the left, roll with the top to the left, all counter-clockwise), applied as yaw,
//!   then pitch, then roll. Default [`DEFAULT_HIP_DEG`].
//! - `eye_relief_m`: aimed, how far the eye is behind the sight point. Default
//!   [`DEFAULT_EYE_RELIEF_M`].
//! - `sight`: the name of the node whose origin is the model's sight point, on its sight line
//!   (the line through it along the model's forward, -Z). Without it, and without a mounted
//!   optic that declares a lens, the sight line is the bore with a stated height
//!   ([`DEFAULT_SIGHT_M`]).
//!
//! An optic declares its lens with a node carrying `extras.gamecraft.reticle` (the collimated
//! reticle of `docs/design/attachments.md`): the node's origin is the centre of the lens, and
//! the line through it along the optic's forward is the sight line the weapon is aimed on. Of
//! several such nodes the first whose reticle can be drawn is the lens; a reticle that cannot
//! be drawn is none.
//!
//! All of this is derived data, measured by the host ([`HeldModel`]) and handed over with the
//! sockets ([`crate::World::set_model_holds`]): it is in no file of a world, it changes no
//! state hash, and the simulation knows nothing of it (a shot leaves along the look, whatever
//! the picture shows).

use std::collections::BTreeMap;

/// Where a model's origin sits at the hip by default, metres in the view's axes: to the
/// right, below and a little ahead of the eye, muzzle forward along the look, so the middle of
/// the view is free.
pub const DEFAULT_HIP_M: [f64; 3] = [0.14, -0.2, -0.2];
/// How a model is turned at the hip by default: level, its muzzle converging 2 degrees to the
/// left and its top tilted 4 degrees towards the eye.
pub const DEFAULT_HIP_DEG: [f64; 3] = [0.0, 2.0, 4.0];
/// Aimed, how far the eye is behind the sight point by default, metres: twice the near plane
/// of a view through the eyes, so the rear of a sight up to 10 cm deep stays in the picture.
pub const DEFAULT_EYE_RELIEF_M: f64 = 0.2;
/// The sight point of a model that declares none and carries no optic, metres in its own axes:
/// on its forward axis, this far above its origin (where the iron sights of a rifle meet the
/// eye; the origin of most weapon models is on or just under the bore).
pub const DEFAULT_SIGHT_M: [f64; 3] = [0.0, 0.07, 0.0];
/// Furthest any part of a hip offset or a sight point from the model's origin, metres.
pub const MAX_HOLD_OFFSET_M: f64 = 2.0;
/// Largest angle of a hip turn, degrees.
pub const MAX_HIP_DEG: f64 = 180.0;
/// Smallest and largest eye relief, metres.
pub const EYE_RELIEF_MIN_M: f64 = 0.01;
pub const EYE_RELIEF_MAX_M: f64 = 1.0;
/// Most characters in the name of a sight node.
pub const MAX_SIGHT_NAME_CHARS: usize = 128;

/// How a model is held, as its file declares it in `extras.gamecraft.hold` (every field has
/// a stated default).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hold {
    /// Where the model's origin sits at the hip, metres in the view's axes (+X right, +Y up,
    /// -Z forward).
    pub hip_m: [f64; 3],
    /// Its turn at the hip, `[pitch, yaw, roll]` degrees about the view's X, Y and Z.
    pub hip_deg: [f64; 3],
    /// Aimed, how far the eye is behind the sight point, metres.
    pub eye_relief_m: f64,
    /// The sight point, metres in the model's own axes: the origin of the node `sight` names,
    /// or the default height when the file names none.
    pub sight_m: [f64; 3],
}

impl Default for Hold {
    fn default() -> Hold {
        Hold {
            hip_m: DEFAULT_HIP_M,
            hip_deg: DEFAULT_HIP_DEG,
            eye_relief_m: DEFAULT_EYE_RELIEF_M,
            sight_m: DEFAULT_SIGHT_M,
        }
    }
}

impl Hold {
    /// Whether every number is finite and within its range ([`MAX_HOLD_OFFSET_M`],
    /// [`MAX_HIP_DEG`], [`EYE_RELIEF_MIN_M`] to [`EYE_RELIEF_MAX_M`]).
    pub fn is_valid(&self) -> bool {
        self.hip_m
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_HOLD_OFFSET_M)
            && self
                .hip_deg
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_HIP_DEG)
            && self
                .sight_m
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_HOLD_OFFSET_M)
            && (EYE_RELIEF_MIN_M..=EYE_RELIEF_MAX_M).contains(&self.eye_relief_m)
    }
}

/// What the host measured of a model asset for the first person: its hold, if its file
/// declares one, and its lens. Derived data, never written to a file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldModel {
    /// How the model is held, when its file says (`extras.gamecraft.hold`); `None` leaves
    /// every number at its default.
    pub hold: Option<Hold>,
    /// The centre of its lens, metres in its own axes: the origin of the node of the first
    /// reticle the host lists for the model (a reticle that cannot be drawn is none).
    /// `None` for a model that is not an optic with a lens.
    pub lens_m: Option<[f64; 3]>,
}

impl HeldModel {
    /// The hold of a model: the one it declares, else the default.
    pub fn hold(&self) -> Hold {
        self.hold.unwrap_or_default()
    }

    /// Whether nothing was measured (no hold, no lens): such an asset is not listed.
    pub fn is_empty(&self) -> bool {
        self.hold.is_none() && self.lens_m.is_none()
    }

    /// Whether everything measured is finite (what [`crate::World::set_model_holds`] keeps).
    pub fn is_valid(&self) -> bool {
        self.hold.is_none_or(|h| h.is_valid())
            && self.lens_m.is_none_or(|p| p.iter().all(|v| v.is_finite()))
    }
}

/// What the host measured of every model asset that declares a hold or a lens, by asset path.
pub type HeldModels = BTreeMap<String, HeldModel>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_valid_and_an_empty_model_is_empty() {
        assert!(Hold::default().is_valid());
        assert!(HeldModel::default().is_empty());
        assert!(HeldModel::default().is_valid());
        assert_eq!(HeldModel::default().hold(), Hold::default());
        // A declared hold without a sight node keeps the default sight line.
        let declared = HeldModel {
            hold: Some(Hold {
                hip_m: [0.1, -0.1, -0.3],
                ..Hold::default()
            }),
            lens_m: Some([0.0, 0.034, -0.039]),
        };
        assert!(!declared.is_empty());
        assert!(declared.is_valid());
        assert_eq!(declared.hold().sight_m, DEFAULT_SIGHT_M);
        for bad in [
            Hold {
                eye_relief_m: 0.0,
                ..Hold::default()
            },
            Hold {
                eye_relief_m: f64::NAN,
                ..Hold::default()
            },
            Hold {
                hip_deg: [0.0, 181.0, 0.0],
                ..Hold::default()
            },
            Hold {
                hip_m: [0.0, f64::INFINITY, 0.0],
                ..Hold::default()
            },
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
        }
    }
}
