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
//! - `focus_zoom` and `focus_steady`: how the view focuses with the model in hand, while the
//!   aim button is held past a click ([`Focus`]): at the hip, and through its own sights when
//!   no optic is mounted. An optic declares the same two in its `reticle`, for the sight
//!   picture through it.
//!
//! An optic declares its lens with a node carrying `extras.gamecraft.reticle` (the collimated
//! reticle of `docs/design/attachments.md`): the node's origin is the centre of the lens, and
//! the line through it along the optic's forward is the sight line the weapon is aimed on. Of
//! several such nodes the first whose reticle can be drawn is the lens; a reticle that cannot
//! be drawn is none. The same declaration says what the lens is as a telescope ([`Lens`]):
//! its magnification or its true field of view, the image of its reticle, the clear diameter of
//! its eyepiece and its own eye relief.
//!
//! - `reload_clip` and `reload_empty_clip`: the clips of the **character's** model its upper
//!   body plays while it reloads this weapon ([`HeldModel::reload_clip_of`]).
//!
//! Where a hand holds the weapon is a socket of it: the place of the palm and its turning
//! (`socket_grip_r` in the right hand, `socket_handguard` in the left, and in a reload
//! `socket_magazine_grip` and `socket_handle_grip`). How far the fingers close round it there
//! is said on the same node, joint by joint from the knuckle to the tip, in degrees
//! ([`Fingers`]):
//!
//! ```json
//! {"name": "socket_handguard", "extras": {"gamecraft": {"fingers": {
//!   "thumb": [10, 15, 10], "index": [40, 50, 30]}}}}
//! ```
//!
//! All of this is derived data, measured by the host ([`HeldModel`]) and handed over with the
//! sockets ([`crate::World::set_model_holds`]): it is in no file of a world, it changes no
//! state hash, and the simulation knows nothing of it (a shot leaves along the look, whatever
//! the picture shows).

use serde::{Deserialize, Serialize};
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
/// The share of the field of view left while the view focuses (`focus_zoom`), when nothing
/// declares it: an **estimate** (2026-12-01), to be matched by a play test.
pub const FOCUS_ZOOM_DEFAULT: f64 = 0.67;
/// The smallest share of the field of view a `focus_zoom` may leave (a zoom of 3.3 times at
/// the most).
pub const FOCUS_ZOOM_MIN: f64 = 0.3;
/// The largest share of the field of view a `focus_zoom` may leave: 1 is no zoom at all (a
/// red dot the game decides should not zoom).
pub const FOCUS_ZOOM_MAX: f64 = 1.0;
/// The share of the weapon's sway a `focus_steady` may leave at the least (none: the weapon
/// is held perfectly still while focusing).
pub const FOCUS_STEADY_MIN: f64 = 0.0;
/// The share of the weapon's sway `focus_steady` leaves when nothing declares it: all of it.
pub const FOCUS_STEADY_MAX: f64 = 1.0;
/// Smallest and largest magnification a lens may declare (a held view's `zoom` allows the
/// same: 1 magnifies nothing, 50 is a spotting scope).
pub const LENS_MAGNIFICATION_MIN: f64 = 1.0;
pub const LENS_MAGNIFICATION_MAX: f64 = 50.0;
/// Smallest and largest true vertical field of view a lens may declare, degrees (as a held
/// view's `fov_deg`).
pub const LENS_FIELD_OF_VIEW_MIN_DEG: f64 = 1.0;
pub const LENS_FIELD_OF_VIEW_MAX_DEG: f64 = 120.0;
/// Smallest and largest clear diameter of an eyepiece a lens may declare, metres (2 mm to
/// 10 cm across).
pub const EYEPIECE_DIAMETER_MIN_M: f64 = 0.002;
pub const EYEPIECE_DIAMETER_MAX_M: f64 = 0.1;

/// What a lens declares of itself as a telescope, in its reticle
/// (`extras.gamecraft.reticle`, `docs/design/attachments.md`, *A reticle*; built 2026-12-04
/// for a game's request): every field is optional and refused when out of range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    /// Its magnification, [`LENS_MAGNIFICATION_MIN`] to [`LENS_MAGNIFICATION_MAX`]: aimed
    /// through it, an object is this many times as many pixels as in the same aimed view at
    /// 1x. Default 1 (a red dot magnifies nothing).
    pub magnification: f64,
    /// The true vertical field of view of the lens, degrees: when it is declared, the view
    /// aimed through the lens has that field, whatever the magnification says.
    pub field_of_view_deg: Option<f64>,
    /// An image of the pack (its path inside `assets/`, a PNG with alpha) drawn fixed in the
    /// sight, its centre on the sight line: the reticle. Then the dot is not drawn.
    pub reticle_image: Option<String>,
    /// The clear diameter of the eyepiece, metres: while the eye looks through it, the view
    /// ends in a dark round edge of that diameter seen from the eye relief, and is black
    /// outside it.
    pub eyepiece_diameter_m: Option<f64>,
    /// The optic's own eye relief, metres: how far the eye is behind the lens when the weapon
    /// is aimed through it. `None`: the hold of the weapon it is mounted on gives it.
    pub eye_relief_m: Option<f64>,
}

/// The default is [`Lens::PLAIN`]: a lens that magnifies nothing.
impl Default for Lens {
    fn default() -> Self {
        Lens::PLAIN
    }
}

impl Lens {
    /// A lens that magnifies nothing: every field at its default, nothing declared.
    pub const PLAIN: Lens = Lens {
        magnification: LENS_MAGNIFICATION_MIN,
        field_of_view_deg: None,
        reticle_image: None,
        eyepiece_diameter_m: None,
        eye_relief_m: None,
    };

    /// Whether anything is declared at all (a reticle that is no telescope is none).
    pub fn is_declared(&self) -> bool {
        self.magnification != LENS_MAGNIFICATION_MIN
            || self.field_of_view_deg.is_some()
            || self.reticle_image.is_some()
            || self.eyepiece_diameter_m.is_some()
            || self.eye_relief_m.is_some()
    }

    /// Whether the view through this lens is looked through as a telescope's: it has a
    /// reticle image or an eyepiece, so its own model is left out of the first person while
    /// the eye is at it.
    pub fn is_telescopic(&self) -> bool {
        self.reticle_image.is_some() || self.eyepiece_diameter_m.is_some()
    }

    /// Whether every declared number is finite and within its range and the image is the path
    /// of a PNG of a pack (a reticle has alpha).
    pub fn is_valid(&self) -> bool {
        self.magnification.is_finite()
            && (LENS_MAGNIFICATION_MIN..=LENS_MAGNIFICATION_MAX).contains(&self.magnification)
            && self.field_of_view_deg.is_none_or(|f| {
                f.is_finite()
                    && (LENS_FIELD_OF_VIEW_MIN_DEG..=LENS_FIELD_OF_VIEW_MAX_DEG).contains(&f)
            })
            && self.eyepiece_diameter_m.is_none_or(|d| {
                d.is_finite() && (EYEPIECE_DIAMETER_MIN_M..=EYEPIECE_DIAMETER_MAX_M).contains(&d)
            })
            && self
                .eye_relief_m
                .is_none_or(|r| r.is_finite() && (EYE_RELIEF_MIN_M..=EYE_RELIEF_MAX_M).contains(&r))
            && self
                .reticle_image
                .as_deref()
                .is_none_or(|image| crate::is_image_path(image) && image.ends_with(".png"))
    }
}

/// How the view focuses while the aim button is held past a click (`docs/design/held-weapon.md`,
/// *Focus*): the share of the field of view that is left, and the share of the weapon's sway.
/// Declared by a weapon's hold (at the hip and through its own sights) and by an optic's
/// reticle (through that optic); every field has a stated default. A hook for a stamina
/// limit later: nothing of the simulation reads it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    /// The share of the view's field of view that is left while focusing, [`FOCUS_ZOOM_MIN`]
    /// to [`FOCUS_ZOOM_MAX`] (1: no zoom). Default [`FOCUS_ZOOM_DEFAULT`].
    pub zoom: f64,
    /// The share of the weapon's sway that is left while focusing, [`FOCUS_STEADY_MIN`] to
    /// [`FOCUS_STEADY_MAX`]. Default [`FOCUS_STEADY_MAX`]: no change.
    pub steady: f64,
}

impl Default for Focus {
    fn default() -> Focus {
        Focus {
            zoom: FOCUS_ZOOM_DEFAULT,
            steady: FOCUS_STEADY_MAX,
        }
    }
}

impl Focus {
    /// Whether both numbers are finite and within their range.
    pub fn is_valid(&self) -> bool {
        self.zoom.is_finite()
            && (FOCUS_ZOOM_MIN..=FOCUS_ZOOM_MAX).contains(&self.zoom)
            && self.steady.is_finite()
            && (FOCUS_STEADY_MIN..=FOCUS_STEADY_MAX).contains(&self.steady)
    }
}

/// How a model is held, as its file declares it in `extras.gamecraft.hold` (every field has
/// a stated default).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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
    /// How the view focuses with the model in hand ([`Focus`]): at the hip, and through its
    /// own sights when no optic is mounted.
    pub focus: Focus,
}

impl Default for Hold {
    fn default() -> Hold {
        Hold {
            hip_m: DEFAULT_HIP_M,
            hip_deg: DEFAULT_HIP_DEG,
            eye_relief_m: DEFAULT_EYE_RELIEF_M,
            sight_m: DEFAULT_SIGHT_M,
            focus: Focus::default(),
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
            && self.focus.is_valid()
    }
}

/// The fingers of a hand, in the order of [`Fingers::deg`].
pub const FINGER_NAMES: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
/// Smallest and largest turn of a finger's joint, degrees: a little past straight, and past
/// closed.
pub const FINGER_MIN_DEG: f64 = -45.0;
pub const FINGER_MAX_DEG: f64 = 120.0;
/// Most characters in the name of a reload's clip.
pub const MAX_RELOAD_CLIP_CHARS: usize = 128;

/// How far the fingers of a hand close round what it holds at a socket
/// (`extras.gamecraft.fingers` of the socket's node): per finger ([`FINGER_NAMES`]) its three
/// joints from the knuckle to the tip, degrees from the hand's rest. A finger left out closes
/// as the engine closes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fingers {
    /// Per finger its joints; `None`: the engine's own.
    pub deg: [Option<[f64; 3]>; 5],
}

impl Fingers {
    /// Whether every number is finite and from [`FINGER_MIN_DEG`] to [`FINGER_MAX_DEG`].
    pub fn is_valid(&self) -> bool {
        self.deg
            .iter()
            .flatten()
            .flatten()
            .all(|v| (FINGER_MIN_DEG..=FINGER_MAX_DEG).contains(v))
    }
}

/// What the host measured of a model asset for the first person: its hold, if its file
/// declares one, and its lens. Derived data, never written to a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HeldModel {
    /// How the model is held, when its file says (`extras.gamecraft.hold`); `None` leaves
    /// every number at its default.
    pub hold: Option<Hold>,
    /// The centre of its lens, metres in its own axes: the origin of the node of the first
    /// reticle the host lists for the model (a reticle that cannot be drawn is none).
    /// `None` for a model that is not an optic with a lens.
    pub lens_m: Option<[f64; 3]>,
    /// How the view focuses through that lens: the `focus_zoom` and `focus_steady` of the
    /// reticle that is the lens (the defaults when it declares none). `None` without a lens.
    pub lens_focus: Option<Focus>,
    /// What the lens declares of itself as a telescope ([`Lens`]): `None` for a lens that
    /// declares nothing of the kind (a red dot) and without a lens.
    pub lens: Option<Lens>,
    /// How the fingers close at its sockets, by socket name: only the ones that say so.
    pub fingers: BTreeMap<String, Fingers>,
    /// The clip of the character's model its upper body plays while it reloads this weapon
    /// (`hold.reload_clip`); `None`: the engine's own reload.
    pub reload_clip: Option<String>,
    /// The one for a weapon that ran empty (`hold.reload_empty_clip`); `None`: the other.
    pub reload_empty_clip: Option<String>,
}

impl HeldModel {
    /// The clip the character plays for a reload of this weapon, that was `empty` or not.
    pub fn reload_clip_of(&self, empty: bool) -> Option<&str> {
        self.reload_empty_clip
            .as_deref()
            .filter(|_| empty)
            .or(self.reload_clip.as_deref())
    }

    /// The hold of a model: the one it declares, else the default.
    pub fn hold(&self) -> Hold {
        self.hold.unwrap_or_default()
    }

    /// Whether nothing was measured (no hold, no lens, no fingers): such an asset is not
    /// listed.
    pub fn is_empty(&self) -> bool {
        self.hold.is_none()
            && self.lens_m.is_none()
            && self.lens.is_none()
            && self.fingers.is_empty()
            && self.reload_clip.is_none()
            && self.reload_empty_clip.is_none()
    }

    /// Whether everything measured is finite and within its range (what
    /// [`crate::World::set_model_holds`] keeps).
    pub fn is_valid(&self) -> bool {
        self.hold.is_none_or(|h| h.is_valid())
            && self.lens_m.is_none_or(|p| p.iter().all(|v| v.is_finite()))
            && self.lens_focus.is_none_or(|focus| focus.is_valid())
            && self.lens.as_ref().is_none_or(Lens::is_valid)
            && self.fingers.values().all(Fingers::is_valid)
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
        assert_eq!(Hold::default().focus, Focus::default());
        assert!(Focus::default().is_valid());
        for bad in [
            Focus {
                zoom: f64::NAN,
                ..Focus::default()
            },
            Focus {
                zoom: 0.29,
                ..Focus::default()
            },
            Focus {
                zoom: 1.01,
                ..Focus::default()
            },
            Focus {
                steady: -0.1,
                ..Focus::default()
            },
            Focus {
                steady: f64::INFINITY,
                ..Focus::default()
            },
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
            assert!(
                !Hold {
                    focus: bad,
                    ..Hold::default()
                }
                .is_valid()
            );
        }
        assert!(
            !HeldModel {
                lens_focus: Some(Focus {
                    zoom: 2.0,
                    ..Focus::default()
                }),
                ..HeldModel::default()
            }
            .is_valid()
        );
        assert!(HeldModel::default().is_empty());
        assert!(HeldModel::default().is_valid());
        assert_eq!(Lens::default(), Lens::PLAIN);
        assert!(!Lens::PLAIN.is_declared() && !Lens::PLAIN.is_telescopic());
        let telescope = Lens {
            magnification: 2.7,
            field_of_view_deg: Some(13.0),
            reticle_image: Some("ui/reticles/crosshair.png".into()),
            eyepiece_diameter_m: Some(0.03),
            eye_relief_m: Some(0.07),
        };
        assert!(telescope.is_declared() && telescope.is_telescopic() && telescope.is_valid());
        assert!(
            !HeldModel {
                lens: Some(telescope.clone()),
                ..HeldModel::default()
            }
            .is_empty()
        );
        for bad in [
            Lens {
                magnification: 0.5,
                ..Lens::default()
            },
            Lens {
                magnification: f64::NAN,
                ..Lens::default()
            },
            Lens {
                field_of_view_deg: Some(0.5),
                ..Lens::default()
            },
            Lens {
                field_of_view_deg: Some(f64::INFINITY),
                ..Lens::default()
            },
            Lens {
                eyepiece_diameter_m: Some(0.5),
                ..Lens::default()
            },
            Lens {
                eye_relief_m: Some(0.0),
                ..Lens::default()
            },
            Lens {
                reticle_image: Some("../outside.png".into()),
                ..Lens::default()
            },
            Lens {
                reticle_image: Some("ui/reticle.jpg".into()),
                ..Lens::default()
            },
        ] {
            assert!(!bad.is_valid(), "{bad:?}");
            assert!(
                !HeldModel {
                    lens: Some(bad),
                    ..HeldModel::default()
                }
                .is_valid()
            );
        }
        assert_eq!(HeldModel::default().hold(), Hold::default());
        // A declared hold without a sight node keeps the default sight line.
        let declared = HeldModel {
            hold: Some(Hold {
                hip_m: [0.1, -0.1, -0.3],
                ..Hold::default()
            }),
            lens_m: Some([0.0, 0.034, -0.039]),
            lens_focus: Some(Focus::default()),
            ..HeldModel::default()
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
