//! The weapon pose: a soldier holds the weapon in his hands (M6, `docs/design/characters.md`,
//! *The weapon pose*; `docs/design/animation.md`).
//!
//! Layered on the pose a character already has (its stance pose or the clip its locomotion
//! plays, with the lean and the look), for a character that holds a weapon in its right
//! hand ([`HoldKit`]): the upper body turns and bends, the weapon is put where it is held (at
//! the hip in a low ready, or raised to the shoulder with its sight at the eye when the input
//! holds `aiming`, its bore following the simulation's aim), the right arm reaches the
//! weapon's grip, the left arm the handguard, both by the two-bone solver, and the fingers
//! close. The weapon itself is then drawn where the right hand is: the frame of the weapon
//! is the hand's frame times a constant ([`HoldKit::in_hand`]), so the grip is in the fist
//! whatever the arm could reach.
//!
//! A pure function of the posture the host hands over (stance, lean, look, `aiming`), the
//! weapon's measures and the pose before it, in `f32` `glam` with `libm` like [`crate::pose`]:
//! picture only, never hashed, never fed back into the simulation.

use crate::foot_ik::ElbowGround;
use crate::keyframes::Trs;
use crate::pose::{
    Motion, Skeleton, StancePose, lying, matrix, matrix_to_trs, origin, rotate_node, rotation_of,
    two_bone,
};
use crate::reload::{self, Place};
use gamecraft_math::Portable;
use gamecraft_world::held::Fingers;
use glam::{DVec3, Mat4, Quat, Vec3};

/// The joint a weapon is held by, the weapon's node that goes into the fist and the one the
/// support hand cups, and the body's node of the left hand (the sockets' names without
/// `socket_`).
pub const RIGHT_HAND: &str = "hand_r";
pub const GRIP_SOCKET: &str = "grip_r";
pub const HANDGUARD_SOCKET: &str = "handguard";
/// The palm on the magazine in its well and on the charging handle at its rest, as
/// `socket_handguard` is of the handguard ([`Grips`]); a weapon without them is held there the
/// engine's own way.
pub const MAGAZINE_GRIP_SOCKET: &str = "magazine_grip";
pub const HANDLE_GRIP_SOCKET: &str = "handle_grip";
pub const LEFT_SOCKET: &str = "hand_l";
/// The weapon's own sight socket: where it is aimed from when its hold declares no sight.
pub const SIGHT_SOCKET: &str = "sight";
/// How far the weapon turns while it reloads, as the support hand reaches the magazine well
/// and the charging handle ([`crate::reload`]): the reload's tilt, the whole of it.
pub const RELOAD_TILT: f32 = 1.0;

/// The time the weapon takes between the hip and the shoulder, seconds (the first person's
/// `AIM_TIME_S`, `design/held-weapon.md`).
pub const AIM_TIME_S: f32 = 0.25;
/// The furthest the bore turns from the facing, degrees, and up or down from level.
pub const AIM_YAW_MAX_DEG: f32 = 75.0;
pub const AIM_PITCH_MAX_DEG: f32 = 80.0;
/// Aimed, how far the chest turns from the bore, degrees: a right-handed shooter stands with
/// his left shoulder to the target (the chest faces to the right of the bore).
pub const BLADE_DEG: f32 = 30.0;
/// In the first person, at the hip, the chest turns towards the weapon's grip as far as this,
/// degrees: the weapon is where its hold puts it, and the support hand has to reach its
/// handguard from the left shoulder.
pub const FACE_MAX_DEG: f32 = 45.0;
/// Aimed, the share of the bore's pitch the spine bends, and the most it bends, degrees; the
/// arms and the weapon take the rest.
pub const TORSO_PITCH_SHARE: f32 = 0.4;
pub const TORSO_PITCH_MAX_DEG: f32 = 25.0;
/// At the low ready the muzzle points this far down from level (and follows half of the aim's
/// pitch) and is turned this far to the left, across the body, degrees: the support hand has
/// to reach the handguard from the left shoulder, and a weapon carried straight ahead is out
/// of its reach.
pub const LOW_PITCH_DEG: f32 = -30.0;
pub const LOW_YAW_DEG: f32 = 40.0;
/// At the low ready the right fist is this far from the middle of the shoulders: right, up and
/// forward, metres (the body faces -Z): at the right ribs, the stock beside the torso.
pub const LOW_GRIP_M: [f32; 3] = [0.32, -0.15, -0.09];
/// Lowered on a toggle (`docs/design/held-weapon.md`, *Lowered on a toggle*): the weapon low
/// against the chest, steeply down and turned across, the right hand in front of the lower
/// chest and the support hand on the handguard before the abdomen, as a patrol carry. Its
/// muzzle is this far down from level (and follows half of the aim's pitch) and this far
/// across, degrees; the right fist is this far from the middle of the shoulders. **Estimates**,
/// to be matched by a play test.
pub const LOWERED_PITCH_DEG: f32 = -65.0;
pub const LOWERED_YAW_DEG: f32 = 50.0;
pub const LOWERED_GRIP_M: [f32; 3] = [0.26, -0.12, -0.14];
/// The same crouched: its muzzle less steep and less across, beside the knees (they are
/// where it would point), the weapon a little further to the right; `[pitch, yaw]` degrees
/// and the grip. Met by the stance's upright share, crouched to standing.
pub const LOWERED_CROUCHED_DEG: [f32; 2] = [-50.0, 10.0];
pub const LOWERED_CROUCHED_GRIP_M: [f32; 3] = [0.30, -0.12, -0.12];
/// A weapon down comes towards the support hand's shoulder by steps of this many metres, at
/// most [`DOWN_FIT_STEPS`] of them, until the hand reaches its handguard.
const DOWN_FIT_STEP_M: f32 = 0.01;
const DOWN_FIT_STEPS: u32 = 8;
/// The run's pose (*The run pose*): low and across the chest, the muzzle down, as a runner
/// carries a weapon with both hands in front of the chest. **Estimates**.
pub const RUN_PITCH_DEG: f32 = -45.0;
pub const RUN_YAW_DEG: f32 = 65.0;
pub const RUN_GRIP_M: [f32; 3] = [0.18, -0.22, -0.16];
/// The nearest the sight comes to the eye when the support hand cannot reach otherwise, metres
/// (the weapon's own `eye_relief_m` when the arm reaches), and the step between the tries.
pub const RELIEF_MIN_M: f32 = 0.07;
/// The furthest the sight is from the eye in the third person for a weapon without a stock
/// to place (no [`HoldKit::butt`]), metres: the first person's comfortable relief
/// (`eye_relief_m`, 0.2) is not searched for.
pub const RELIEF_MAX_M: f32 = 0.18;
/// The furthest a stock pushes the sight from the eye in the third person, metres: aimed, the
/// relief that puts the butt in the shoulder pocket is taken up to this (a rear sight far down
/// a long stock), or up to the weapon's own `eye_relief_m` when that is larger
/// ([`stock_relief_max`]). It was [`RELIEF_MAX_M`] until 2026-12-09, which pulled a stock that
/// needs more into the body.
pub const RELIEF_STOCK_MAX_M: f32 = 0.35;
/// The largest relief any weapon declares, metres (`gamecraft_world::held::EYE_RELIEF_MAX_M`):
/// no stock pushes the sight further, whatever a kit says.
pub const RELIEF_LIMIT_M: f32 = gamecraft_world::held::EYE_RELIEF_MAX_M as f32;
pub const RELIEF_STEP_M: f32 = 0.02;
/// The most steps of [`RELIEF_STEP_M`] the relief gives way by while the support hand is out
/// of reach: more than [`RELIEF_LIMIT_M`] down to [`RELIEF_MIN_M`] takes.
const RELIEF_TRIES: u32 = 64;

/// The furthest the stock of a weapon with the eye relief `eye_relief_m` may push its sight
/// from the eye in the aimed third person, metres: the larger of [`RELIEF_STOCK_MAX_M`] and
/// the weapon's own relief, never past [`RELIEF_LIMIT_M`]. A relief that is not a number
/// counts as none.
pub fn stock_relief_max(eye_relief_m: f32) -> f32 {
    if eye_relief_m.is_finite() {
        eye_relief_m.clamp(RELIEF_STOCK_MAX_M, RELIEF_LIMIT_M)
    } else {
        RELIEF_STOCK_MAX_M
    }
}
/// The share of its length an arm is asked to stretch: further is a stated miss.
pub const REACH_SHARE: f32 = 0.97;
/// Aimed, how far the sight is beside the `eyes` joint, metres, along the head's own right:
/// the right eye looks through it, as a cheek weld has it (the sandbox game's estimate, kept:
/// 0.032 is half the distance between the pupils on the mannequin).
pub const WELD_EYE_ASIDE_M: f32 = 0.032;
/// Aimed, where the stock's butt sits: from the right shoulder joint (`upperarm_r`), in the
/// posed chest's axes (right, up, forward), metres. Inboard of the joint, a little below and
/// ahead of it: the shoulder pocket, where the head of the humerus meets the chest (the
/// sandbox game's estimate, 0.06 m inboard, kept).
pub const POCKET_M: [f32; 3] = [-0.06, -0.02, 0.02];
/// Aimed in the third person, where the stock's butt sits on a shoulder that is not shrugged
/// (the first person's [`POCKET_M`] goes with [`WELD_SHRUG_DEG`]): high in the pocket, the
/// centre of the butt at the collarbone's height and its toe in the pocket below, as a modern
/// stance has it, so that the head comes down to the stock and the shoulder stays low behind
/// it. From the right shoulder joint, in the posed chest's axes (right, up, forward), metres.
pub const POCKET_HIGH_M: [f32; 3] = [-0.07, 0.08, 0.02];
/// Aimed in the first person, the right clavicle's shrug, degrees: the shoulder rises towards
/// the stock (7 cm on the mannequin at 30). The third person's shoulder stays down
/// ([`POCKET_HIGH_M`]).
pub const WELD_SHRUG_DEG: f32 = 30.0;
/// Aimed, the head's roll towards the stock about the bore through the base of the neck,
/// degrees (the sandbox game estimated 30; on the mannequin 40 brings the eye over a stock
/// that sits in the pocket).
pub const WELD_HEAD_ROLL_DEG: f32 = 40.0;
/// Aimed, the most the chin tucks, degrees: the head nods over the stock from the base of the
/// neck and keeps looking along the bore (a stock with a low sight, an M16's, needs it all).
pub const WELD_TUCK_MAX_DEG: f32 = 45.0;
/// Aimed, the left clavicle's swing forward, degrees: the support hand reaches a handguard
/// further ahead with the stock in the pocket (9 cm of reach on the mannequin).
pub const PROTRACT_DEG: f32 = 30.0;
/// Aimed, how much further the left clavicle swings when the support hand is still short of
/// the handguard with the stock in the pocket, at most: the share of a clavicle's length it
/// is short, as an angle, up to this, before the relief gives way instead.
pub const PROTRACT_MORE_DEG: f32 = 30.0;
/// Aimed in the third person, how far the trigger arm's elbow hangs below the horizontal
/// through its shoulder, degrees: a modern stance's low elbow, the upper arm along the body's
/// side and the shoulder low behind the stock, not winged out and up.
pub const AIM_ELBOW_BELOW_DEG: f32 = 45.0;
/// The clavicle's length on the mannequin, metres: how far a swing of the shoulder moves the
/// support hand's reach.
pub const CLAVICLE_M: f32 = 0.18;
/// How far from the pocket the butt of a stock is allowed to end, metres, aimed: the pose is
/// one pass, and a stock that is not shaped like the example's leaves a few centimetres.
pub const WELD_TOLERANCE_M: f32 = 0.05;
/// The furthest the viewer's eye may be from the body's right eye for the body to be moved
/// onto it in the first person, metres ([`Skeleton::hold_given`]): a camera further away is
/// not a view through the character's eyes, and the body stays where its stance has it.
pub const VIEW_EYE_MAX_M: f64 = 1.0;
/// Lying in the first person, how far the weapon comes towards the eye along its bore for the
/// support hand to reach its handguard, at most, metres (as the third person's relief gives
/// way): a steep look down carries the handguard further from the shoulder than the arm
/// reaches, with the shoulders under the eye. The sight keeps a weld's least distance
/// ([`RELIEF_MIN_M`]) from the eye.
pub const LYING_PULL_MAX_M: f32 = 0.12;
/// Lying in the first person, how far the support shoulder drops, degrees at most: its
/// clavicle turns about the chest's forward axis so that the shoulder comes under the view's
/// eye again when a lean or a slope has it above it (a body that leans on its side rolls its
/// upper shoulders up: the support shoulder stands over the eye, and its upper arm crosses
/// the upper view). It drops as far as brings it level with the eye, no further.
pub const LYING_SHOULDER_SAG_MAX_DEG: f32 = 45.0;
/// ... and how far from the view's eye a shoulder stays when the body lies, metres: the eye
/// hangs between the shoulders, and a shoulder's skin (a forearm's radius round its joint)
/// must keep the skin's clearance from it (7 cm, `weapon_hold.rs`). An **estimate**.
pub const LYING_SHOULDER_OFF_EYE_M: f32 = 0.115;
/// ... and how far under the view's eye it is brought, metres, so that the top of its upper
/// arm is under the middle of the view too.
pub const LYING_SHOULDER_UNDER_EYE_M: f32 = 0.01;
/// Lying in the first person, how far under the view's eye the base of the neck is brought
/// once the body is under the eye, metres, and at most how far the body sinks for it: brought
/// forward level, the chest of a clip whose head lies nearly flat stands round the eye (its
/// skin 0 mm away, where `weapon_hold.rs` keeps 7 cm standing and crouched). The body sinks
/// from the eye until the neck's base is this far under it, as a shooter's chest is under
/// the head; the weapon stays where the view drew it.
/// Lying in the first person, how far the head lifts on its neck, degrees: pitched up about
/// the base of the neck so that its eye rises over the chest (the prone clip's neck lies along
/// the ground, the eye a centimetre over the neck's base). The head and the neck are not drawn
/// in the first person; in the third person the head is the clip's.
pub const LYING_HEAD_LIFT_DEG: f32 = 42.0;
/// From this share of lying on ([`lying`]) the first person leaves the upper body out
/// ([`Skeleton::lying_hidden`]): the hidden set is one thing or another, so it changes once,
/// halfway down, where the chest is furthest from the view and nothing of it is in the
/// picture (the pictures of the ticks round it: `tests/prone_forearm_picture.rs`).
pub const LYING_HIDDEN_FROM: f32 = 0.5;

/// Whether the first person leaves a body's upper body out with its head now: the body lies
/// by [`LYING_HIDDEN_FROM`] or more, **as it is posed** (`globals`, and the joint of its hips)
/// and not as a hold reports it. A body that lies without a weapon has no hold to say so, and
/// is a lying body's still; the renderer asks this of every body it poses, held or not.
pub fn lying_hidden_now(globals: &[Mat4], hips: Option<usize>) -> bool {
    crate::pose::lying(globals, hips) >= LYING_HIDDEN_FROM
}
/// The tries of the way the weapon gives way ([`LYING_PULL_MAX_M`]): a step of what the hand
/// is short each, as the handguard comes nearer with the weapon.
const LYING_PULL_TRIES: u32 = 4;
/// How far the elbow's joint stays over the ground it rests on ([`ElbowRest`]), metres: a
/// forearm's radius on a body 1.8 m tall, 4.5 cm, and a centimetre of margin. An **estimate**.
pub const ELBOW_CLEARANCE_M: f32 = 0.055;
/// The share of the hand's turn about the forearm's axis that the forearm takes (the rest
/// bends the wrist): the wrist never twists through a half turn.
pub const FOREARM_ROLL_SHARE: f32 = 0.6;
/// How far each joint of a finger closes round a grip (the first joint of the finger, the
/// second, the third), degrees, and of a thumb.
pub const FINGER_CURL_DEG: [f32; 3] = [55.0, 70.0, 45.0];
pub const THUMB_CURL_DEG: [f32; 3] = [15.0, 25.0, 20.0];
/// How the support hand is turned on the magazine while it reloads, and on the charging
/// handle, in the weapon's axes: the handguard's grip turned a quarter about the weapon's
/// fore-and-aft axis, so that the palm, up on the handguard, faces the weapon's right side
/// and the fingers still point forward. An **estimate**, to be matched by looking at the
/// picture.
const MAGAZINE_PALM: Quat = Quat::from_xyzw(
    -core::f32::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
    core::f32::consts::FRAC_1_SQRT_2,
);
const HANDLE_PALM: Quat = MAGAZINE_PALM;
/// The spine joints the upper body turns on, lowest first.
const SPINE: [&str; 4] = ["spine_02", "spine_03", "spine_04", "spine_05"];
/// The fingers of a hand, each as its three joints.
const FINGERS: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];

/// How a weapon says it is held, beyond where its grip and its handguard are
/// (`docs/design/held-weapon.md`, *Hands on a weapon*): the palm's frame on its magazine and
/// its charging handle (`socket_magazine_grip`, `socket_handle_grip`, as `socket_handguard`
/// is: the palm's place and its turning), and how the fingers close at each of the four. The
/// default says nothing, and the weapon is held the engine's own way.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grips {
    /// The left palm on the magazine in its well, in the weapon's own axes.
    pub magazine: Option<Mat4>,
    /// The left palm on the charging handle at its rest.
    pub handle: Option<Mat4>,
    /// The right hand's fingers round the grip.
    pub right_fingers: Fingers,
    /// The left hand's round the handguard, the magazine and the charging handle.
    pub handguard_fingers: Fingers,
    pub magazine_fingers: Fingers,
    pub handle_fingers: Fingers,
}

impl HoldKit {
    /// The left palm's frame at a place of a reload, in the weapon's own axes: on the palm
    /// the weapon gives ([`Grips`]), else at the socket of the part with the engine's own
    /// turning. `None` for a place the weapon has no socket for.
    pub(crate) fn palm_on(&self, place: &Place) -> Option<Mat4> {
        match place {
            Place::Handguard => self.handguard,
            Place::Magazine { .. } | Place::Pouch => match self.grips.magazine {
                Some(palm) => Some(Mat4::from_translation(place.magazine_offset()) * palm),
                None => {
                    let at = self.well?.w_axis.truncate()
                        + place.magazine_offset()
                        + Vec3::new(0.0, -reload::MAGAZINE_HOLD_M, 0.0);
                    Some(Mat4::from_rotation_translation(MAGAZINE_PALM, at))
                }
            },
            Place::Handle { pull } => {
                let pulled = Vec3::new(0.0, 0.0, reload::HANDLE_PULL_M * pull);
                match self.grips.handle {
                    Some(palm) => Some(Mat4::from_translation(pulled) * palm),
                    None => {
                        let at = self.handle?.w_axis.truncate() + pulled;
                        Some(Mat4::from_rotation_translation(HANDLE_PALM, at))
                    }
                }
            }
        }
    }

    /// How the left hand's fingers close at a place of a reload.
    pub(crate) fn fingers_on(&self, place: &Place) -> &Fingers {
        match place {
            Place::Handguard => &self.grips.handguard_fingers,
            Place::Magazine { .. } | Place::Pouch => &self.grips.magazine_fingers,
            Place::Handle { .. } => &self.grips.handle_fingers,
        }
    }
}

/// What the picture knows of the weapon in the right hand and of the hands, in the units of
/// the model: built by the renderer for a character from its weapon's sockets
/// (`socket_grip_r`, `socket_handguard`, the sight) and the frame the weapon is mounted at.
#[derive(Clone, Debug, PartialEq)]
pub struct HoldKit {
    /// How the hands hold it where the weapon says so itself ([`Grips`]).
    pub grips: Grips,
    /// The frame of the weapon's origin in the right hand's joint: the weapon is drawn at the
    /// hand joint's model-space matrix times this. It puts the weapon's `socket_grip_r` (the
    /// weapon's origin without one) on the hand's `socket_hand_r`.
    pub in_hand: Mat4,
    /// The weapon's `socket_grip_r`, in the weapon's own axes (the identity without one).
    pub grip: Mat4,
    /// The weapon's `socket_handguard`, in its own axes: the centre of the left palm. `None`:
    /// the weapon is held in the right hand only.
    pub handguard: Option<Mat4>,
    /// The body's `socket_hand_l` in the left hand's joint.
    pub left_socket: Mat4,
    /// The sight point, in the weapon's own axes.
    pub sight: Vec3,
    /// How far the eye is behind the sight point when aimed and the arm reaches, metres.
    pub eye_relief_m: f32,
    /// The centre of the stock's rear face, in the weapon's own axes: the model's rearmost
    /// `z` at half the sight's height. `None` without a box: aimed, the relief is the hold's
    /// own then and the stock is not put in a pocket.
    pub butt: Option<Vec3>,
    /// The weapon's `socket_magazine_well`, in its own axes: where the support hand goes to
    /// draw and seat the magazine while it reloads. `None`: a reload moves nothing.
    pub well: Option<Mat4>,
    /// The weapon's `socket_charging_handle`, in its own axes: where the support hand goes to
    /// charge a weapon that ran empty. `None`: the handle is not pulled by hand.
    pub handle: Option<Mat4>,
}

/// A reload under way, as a picture plays it over the reload's own time, in both persons
/// (`docs/design/held-weapon.md`, *A visible reload*).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reload {
    /// How far the reload is: 0 as it starts, 1 as it ends.
    pub done: f32,
    /// The weapon was empty: the charging handle is pulled at the end.
    pub empty: bool,
}

/// How far the weapon is down ([`crate::WorldRenderer::set_down`]): the simulation's
/// `weapon_down` as amounts the picture draws, 0 (up) to 1, each met over the weapon's raise
/// time as it comes up (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run
/// pose*). The run's pose is drawn where both are on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Down {
    /// Lowered on a toggle: low against the chest, the muzzle down.
    pub lowered: f32,
    /// Down because the character runs: low and across the chest.
    pub run: f32,
}

impl Down {
    /// Up.
    pub const UP: Down = Down {
        lowered: 0.0,
        run: 0.0,
    };

    /// The amounts, each 0 to 1, and 0 where not finite.
    fn sane(self) -> Down {
        let one = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        Down {
            lowered: one(self.lowered),
            run: one(self.run),
        }
    }

    /// Whether the weapon is up (both amounts 0).
    pub fn is_up(&self) -> bool {
        self.lowered <= 0.0 && self.run <= 0.0
    }
}

/// What a weapon pose did: how far the hands are from where the weapon asks them, in the
/// units of the model.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoldReport {
    /// How far the right hand's socket is from the weapon's grip.
    pub right_miss_m: f32,
    /// How far the left hand's socket is from the handguard; 0 with none.
    pub left_miss_m: f32,
    /// The weapon has a handguard the left hand holds.
    pub supported: bool,
    /// The left arm reached the handguard within [`REACH_SHARE`] of its length.
    pub left_reached: bool,
    /// The weapon is at the shoulder: 0 at the hip, 1 aimed.
    pub aim: f32,
    /// The reload under way, as it was played: the weapon tilted and the support hand where
    /// the reload has it.
    pub reload: Option<Reload>,
    /// How far the weapon was drawn down, as it was handed over.
    pub down: Down,
    /// The eye relief the aimed weapon took, metres.
    pub relief_m: f32,
    /// Where the eye was: in the body's own axes from `Skeleton::hold`, in the world in a
    /// [`HeldPose`] (the sight is put on its line). Aimed, the right eye: [`WELD_EYE_ASIDE_M`]
    /// beside the `eyes` joint.
    pub eye: Vec3,
    /// Aimed, how far the stock's butt is from the shoulder pocket ([`POCKET_M`]), metres:
    /// `None` at the hip or for a weapon without a butt.
    pub butt_miss_m: Option<f32>,
    /// The head's roll towards the stock, degrees: 0 at the hip.
    pub roll_deg: f32,
    /// The chin's tuck, degrees: 0 at the hip.
    pub tuck_deg: f32,
    /// How far the body was moved so that its right eye is where the viewer's eye is (the
    /// first person, [`Skeleton::hold_given`]; the fit carries it): 0 in the third person and
    /// at the hip, aimed the distance between the two before the move.
    pub eye_shift_m: f32,
    /// Lying in the first person, from [`LYING_HIDDEN_FROM`] of lying on: the head lifted on
    /// its neck and the body set under the eye for it ([`LYING_HEAD_LIFT_DEG`]), and the
    /// picture leaves the upper body out ([`Skeleton::lying_hidden`]). False standing, in the
    /// third person and before that share.
    pub lying: bool,
    /// Lying in the first person, how far the weapon came towards the eye along its bore for
    /// the support hand to reach its handguard ([`LYING_PULL_MAX_M`] at most), metres.
    pub pull_m: f32,
    /// Lying in the first person, how far the support shoulder dropped for its upper arm to
    /// stay out of the upper view ([`LYING_SHOULDER_SAG_MAX_DEG`] at most), degrees.
    pub shoulder_sag_deg: f32,
    /// The reload the body plays by a clip of its own ([`crate::reload_clip`]); `None` while
    /// it plays none.
    pub reloaded: Option<crate::reload_clip::Reloaded>,
}

/// What the last frame or picture did for a character that holds a weapon in its right hand
/// ([`crate::WorldRenderer::hold_of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldPose {
    /// What the pose did.
    pub report: HoldReport,
    /// Where the weapon was drawn: world space from the weapon's own axes.
    pub weapon: Mat4,
}

/// What the cheek weld did to a body ([`Skeleton::weld`]).
struct Weld {
    /// The right eye.
    eye: Vec3,
    /// The shoulder pocket, when the body has a chest and a right shoulder.
    pocket: Option<Vec3>,
    /// The head's roll, degrees.
    roll_deg: f32,
    /// The chin's tuck, degrees.
    tuck_deg: f32,
    /// The left clavicle's joint and the chest's up axis: for the support shoulder's further
    /// swing.
    left_clavicle: Option<usize>,
    up: Vec3,
}

/// An arm's nodes: the shoulder joint, the elbow, the wrist, and the finger joints with the
/// axis each closes about.
pub(crate) struct Arm {
    pub(crate) upper: usize,
    pub(crate) lower: usize,
    pub(crate) hand: usize,
    /// Each finger joint's node, with its place in its finger (0 to 2) and the finger
    /// ([`FINGERS`]: 0 is the thumb).
    pub(crate) fingers: Vec<(usize, usize, usize)>,
    /// The axis the fingers close about, in the joints' frames (the model's at rest) and the
    /// thumb's.
    curl: Vec3,
    thumb_curl: Vec3,
}

impl Arm {
    /// The nodes of the arm of `side` (`l` or `r`), `None` when the skeleton lacks one.
    pub(crate) fn of(skeleton: &Skeleton, side: char) -> Option<Arm> {
        let node = |name: String| skeleton.node(skeleton.joint(&name));
        let upper = node(format!("upperarm_{side}"))?;
        let lower = node(format!("lowerarm_{side}"))?;
        let hand = node(format!("hand_{side}"))?;
        let rest = skeleton.rig.rest_space();
        let mut fingers = Vec::new();
        for (f, finger) in FINGERS.iter().enumerate() {
            for k in 0..3 {
                if let Some(n) = node(format!("{finger}_{:02}_{side}", k + 1)) {
                    fingers.push((n, k, f));
                }
            }
        }
        // The palm faces the body's inside at rest: -X for the right hand, +X for the left.
        let palm = Vec3::new(if side == 'r' { -1.0 } else { 1.0 }, 0.0, 0.0);
        let axis = |finger: &str| -> Vec3 {
            let (Some(a), Some(b)) = (
                node(format!("{finger}_01_{side}")),
                node(format!("{finger}_03_{side}")),
            ) else {
                return Vec3::ZERO;
            };
            let along = origin(&rest, b) - origin(&rest, a);
            along.cross(palm).normalize_or_zero()
        };
        Some(Arm {
            upper,
            lower,
            hand,
            fingers,
            curl: axis("middle"),
            thumb_curl: axis("thumb"),
        })
    }
}

/// The rotation that turns the bore (-Z) `yaw_deg` to the left and `pitch_deg` up, level.
fn aim_turn(yaw_deg: f32, pitch_deg: f32) -> Quat {
    Quat::from_rotation_y(yaw_deg.to_radians()) * Quat::from_rotation_x(pitch_deg.to_radians())
}

/// A frame with its scale taken out.
pub(crate) fn rigid(m: Mat4) -> Mat4 {
    Mat4::from_rotation_translation(rotation_of(m), m.w_axis.truncate())
}

/// The turn of `q` about the unit `axis` (its swing taken out), the identity when it has none.
pub(crate) fn twist_about(q: Quat, axis: Vec3) -> Quat {
    let along = axis * axis.dot(Vec3::new(q.x, q.y, q.z));
    let twist = Quat::from_xyzw(along.x, along.y, along.z, q.w);
    if twist.length_squared() > 1e-9 && twist.is_finite() {
        twist.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// The scale of a frame along its first axis, 1 when it has none.
fn scale_of(m: Mat4) -> f32 {
    let s = m.x_axis.truncate().length();
    if s.is_finite() && s > 1e-3 { s } else { 1.0 }
}

impl Skeleton {
    /// Puts the weapon of `kit` in the hands of the character posed by `drawn`: `aim` (0 at
    /// the hip, 1 at the shoulder; a lying body is always at the shoulder) says how far the
    /// weapon is raised, `motion` carries the bore's aim (`head_yaw_deg`, `head_pitch_deg`).
    /// In order: the upper body turns (the chest blades away from the bore, the spine bends a
    /// share of its pitch) and the head keeps looking where it did; aimed, the body takes the
    /// cheek weld ([`Skeleton::weld`]: the shoulders, the head's roll and tuck, the right eye
    /// and the shoulder pocket); the weapon's frame is worked out (aimed: its sight in front
    /// of the right eye along the bore, the relief that puts the stock's butt in the pocket
    /// ([`HoldKit::butt`], up to [`stock_relief_max`]), else [`HoldKit::eye_relief_m`] (up to
    /// [`RELIEF_MAX_M`]), nearer, down to [`RELIEF_MIN_M`],
    /// once the support shoulder has swung forward, until the support hand reaches; at the hip:
    /// the grip at [`LOW_GRIP_M`] from the shoulders, the muzzle [`LOW_PITCH_DEG`] down and
    /// [`LOW_YAW_DEG`] across); the right arm reaches the hand frame that puts the grip in the fist and the left
    /// the handguard, a forearm taking [`FOREARM_ROLL_SHARE`] of the wrist's turn; the fingers
    /// close. A reload under way ([`Reload`]) tilts the weapon about its grip and sends the
    /// support hand to the magazine well and, for a weapon that ran empty, to the charging
    /// handle ([`crate::reload`]). [`Down`] draws the weapon low against the chest (lowered on
    /// a toggle) or low and across it (the run's pose), off the sights whatever the aim says,
    /// the support hand still on its handguard; a body that lies is never down. `None` (and
    /// `drawn` as it was) for a skeleton without arms, eyes or a pelvis. The weapon is drawn at
    /// the right hand's joint times [`HoldKit::in_hand`].
    pub fn hold(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        kit: &HoldKit,
        aim: f32,
        reload: Option<Reload>,
        down: Down,
    ) -> Option<HoldReport> {
        self.solve(drawn, motion, kit, aim, None, None, reload, down, None)
    }

    /// [`Skeleton::hold`] for the character the view is through, whose weapon is drawn where
    /// its hold puts it (`design/held-weapon.md`) and not by its hand: `weapon` is the frame
    /// the weapon was drawn at, in the body's own axes (the world's frame undone by the
    /// stance pose's fit). The body takes the pose of that weapon: at the hip the chest turns
    /// towards the grip ([`FACE_MAX_DEG`] at most), aimed it is the third person's pose; the
    /// eye relief is not searched (the weapon is where it is) and is reported as it comes
    /// out. A weapon given is never blended with the low ready: it is drawn as given.
    ///
    /// `eye` is where the viewer's eye is, in the model's frame after the fit
    /// ([`StancePose::fit`]): the camera. Aimed, the body is moved by the difference between
    /// it and its own right eye, so that the eye the weapon is aimed by is the one the view
    /// looks through ([`HoldReport::eye_shift_m`]): the fit carries the move, by the aim's
    /// share, and the weapon is as far from the body again. Without an eye (a third person,
    /// a camera further than [`VIEW_EYE_MAX_M`] from where the body's eye is) nothing moves.
    ///
    /// A reload under way is the third person's ([`Reload`]): the weapon is tilted where the
    /// view drew it, and the support hand goes to the reload's places on it. A weapon down
    /// ([`Down`]: lowered on a toggle, or by a run) is where the view's own pose put it, and
    /// the body is off the sights as the third person is, its hands on that weapon.
    #[allow(clippy::too_many_arguments)]
    pub fn hold_given(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        kit: &HoldKit,
        weapon: Mat4,
        aim: f32,
        eye: Option<DVec3>,
        reload: Option<Reload>,
        down: Down,
    ) -> Option<HoldReport> {
        self.hold_given_on(drawn, motion, kit, weapon, aim, eye, reload, down, None)
    }

    /// [`Skeleton::hold_given`] with the ground under the body's support elbow
    /// ([`ElbowGround`], as the host hands it over for the viewer's own body: one ground
    /// height a frame). Lying by `share` ([`crate::pose::lying`]), the body is brought forward
    /// under the view until its shoulders are under its eye, as far as its head allows, and
    /// the weapon gives way towards the eye as far as the support hand is short of its
    /// handguard; the elbows bend towards the ground and rest on it where the circle of their
    /// bend reaches it, each to its arm's outer side, and otherwise as low as the arm allows.
    /// Standing and crouched nothing of this counts, to the bit, and without a ground the
    /// elbows bend as low as the arm allows with nothing to rest on.
    #[allow(clippy::too_many_arguments)]
    pub fn hold_given_on(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        kit: &HoldKit,
        weapon: Mat4,
        aim: f32,
        eye: Option<DVec3>,
        reload: Option<Reload>,
        down: Down,
        elbow_ground: Option<ElbowGround>,
    ) -> Option<HoldReport> {
        self.solve(
            drawn,
            motion,
            kit,
            aim,
            Some(rigid(weapon)),
            eye,
            reload,
            down,
            elbow_ground,
        )
    }

    /// The joints of the body its own first person leaves out: the head's subtree (the eyes,
    /// a jaw, among them) and the neck between the chest and the head (`neck_01` to `neck_03`
    /// on the mannequin: the chest's joint is the base of the neck). The chest's own joint
    /// stays, so the body closes where the neck began instead of ending in an open ring
    /// ([`Skeleton::palette_hiding`]). Empty for a skeleton without a head or a chest.
    pub fn head_and_neck(&self) -> Vec<usize> {
        let joint = |role: Option<usize>| {
            role.and_then(|node| self.joints.iter().position(|j| j.node == node))
        };
        let (Some(head), Some(chest)) = (
            joint(self.node(self.roles.head)),
            joint(self.node(self.roles.chest)),
        ) else {
            return Vec::new();
        };
        let mut out = self.chain_under(chest, head);
        out.extend(self.under(head));
        out
    }

    /// The joints the first person leaves out of a body that **lies** ([`Self::head_and_neck`]
    /// and more): the head and the neck, the whole spine from the hips up to the chest, and
    /// the clavicles, with what is worn on them (a carrier is bound to a spine joint). Lying,
    /// the eye hangs over the shoulders' breadth: the chest and what it wears stand round the
    /// lens (their surface 4 cm from the eye, 5–12 % of the picture), and the loins come
    /// round it when the body leans to its stock's side, where standing the chest is under
    /// the eye and unseen. The arms from the shoulder on stay (the mannequin's upper arm is
    /// bound to no clavicle), the legs stay (they lie behind the eye), the shadow keeps the
    /// whole body, and the third person sees all. A hidden joint's skin shrinks into a point
    /// at the joint, so the body closes where each part began instead of ending in an open
    /// ring.
    pub fn lying_hidden(&self) -> Vec<usize> {
        let joint = |role: Option<usize>| {
            role.and_then(|node| self.joints.iter().position(|j| j.node == node))
        };
        let (Some(hips), Some(chest)) = (
            joint(self.node(self.roles.hips)),
            joint(self.node(self.roles.chest)),
        ) else {
            return self.head_and_neck();
        };
        let mut out = self.head_and_neck();
        // The whole spine from the hips up to the chest: lying, the loins come round the eye
        // too when the body leans to its stock's side (2 % of the picture).
        out.extend(self.chain_under(hips, chest));
        // The clavicles: the chest's own children that are not the neck (the arms hang from
        // them).
        let chest_node = self.node(Some(chest));
        for (j, joint) in self.joints.iter().enumerate() {
            if self.rig.parents.get(joint.node) == Some(&chest_node) && !out.contains(&j) {
                out.push(j);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// What [`Skeleton::hold`] and [`Skeleton::hold_given`] share: `given`, the frame of a
    /// weapon already placed (the first person's), `None` for one the pose places itself.
    #[allow(clippy::too_many_arguments)]
    fn solve(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        kit: &HoldKit,
        aim: f32,
        given: Option<Mat4>,
        viewer: Option<DVec3>,
        reload: Option<Reload>,
        down: Down,
        elbow_ground: Option<ElbowGround>,
    ) -> Option<HoldReport> {
        let m = motion.sane();
        let right = Arm::of(self, 'r')?;
        let left = Arm::of(self, 'l')?;
        let eye = self.node(self.roles.eye)?;
        let hips = self.node(self.roles.hips);
        let head = self.node(self.roles.head);
        let chest = self.node(self.roles.chest);
        let mut pose = drawn.pose.clone();
        let mut globals = self.rig.space(&pose.locals);
        let lie = lying(&globals, hips);
        let aim = if aim.is_finite() {
            aim.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = aim + (1.0 - aim) * lie;
        // Down: a body that lies never is.
        let down = down.sane();
        let (down_l, down_r) = (down.lowered * (1.0 - lie), down.run * (1.0 - lie));
        let a = a * (1.0 - down_l.max(down_r));

        // The upper body: blades away from the bore and bends a share of its pitch, a little
        // at each joint of the spine; the head keeps looking where the clip and the look had
        // it.
        let yaw = m.head_yaw_deg.clamp(-AIM_YAW_MAX_DEG, AIM_YAW_MAX_DEG);
        let pitch = m
            .head_pitch_deg
            .clamp(-AIM_PITCH_MAX_DEG, AIM_PITCH_MAX_DEG);
        let torso_yaw = a * (0.5 * yaw - BLADE_DEG)
            + (1.0 - a)
                * given
                    .and_then(|w| {
                        // The chest's bearing on the grip, left positive.
                        let chest = self.node(self.roles.chest)?;
                        let grip = (w * kit.grip).w_axis.truncate();
                        let d = grip - origin(&globals, chest);
                        Some(
                            d.x.patan2(-d.z)
                                .to_degrees()
                                .clamp(-FACE_MAX_DEG, FACE_MAX_DEG),
                        )
                    })
                    .map_or(0.0, |face| -face);
        let torso_pitch = a
            * (1.0 - 0.7 * lie)
            * (TORSO_PITCH_SHARE * pitch).clamp(-TORSO_PITCH_MAX_DEG, TORSO_PITCH_MAX_DEG);
        let spine: Vec<usize> = SPINE
            .iter()
            .filter_map(|n| self.node(self.joint(n)))
            .collect();
        if !spine.is_empty() {
            let share = 1.0 / spine.len() as f32;
            let part = Quat::IDENTITY.slerp(aim_turn(torso_yaw, torso_pitch), share);
            let mut total = Quat::IDENTITY;
            for node in &spine {
                let at = origin(&globals, *node);
                if rotate_node(&self.rig, &mut pose.locals, &globals, *node, at, part) {
                    globals = self.rig.space(&pose.locals);
                    total = part * total;
                }
            }
            if let Some(head) = head {
                let at = origin(&globals, head);
                if rotate_node(
                    &self.rig,
                    &mut pose.locals,
                    &globals,
                    head,
                    at,
                    total.inverse(),
                ) {
                    globals = self.rig.space(&pose.locals);
                }
            }
        }
        // The weapon's frame, in the model's axes.
        let sk = scale_of(kit.in_hand);
        let frame = |rotation: Quat, translation: Vec3| {
            Mat4::from_scale_rotation_translation(Vec3::splat(sk), rotation, translation)
        };
        // The support hand's frame on the handguard of a weapon at `w`.
        let on_handguard_at = |w: &Mat4| -> Option<Mat4> {
            Some(rigid(*w * kit.handguard?) * kit.left_socket.inverse())
        };
        let aimed_turn = aim_turn(yaw, pitch);
        // The cheek weld, aimed: the shoulders, the head's roll and its tuck, and with them
        // where the right eye and the shoulder pocket are.
        let turn = given.map_or(aimed_turn, rotation_of);
        let dir = turn * Vec3::NEG_Z;
        let weld = (a > 0.0).then(|| {
            self.weld(
                &mut pose.locals,
                &mut globals,
                &right,
                &left,
                head,
                chest,
                eye,
                kit,
                turn,
                dir,
                a,
                sk,
                given.is_some(),
            )
        });
        let mut given = given;
        let scale = scale_of(drawn.fit);
        // Lying in the first person, the head lifts on its neck ([`LYING_HEAD_LIFT_DEG`]): the
        // neck's joints and the head turn up about the base of the neck, as a shooter's head is
        // raised from the ground behind a rifle. The prone clip's neck lies along the ground
        // with the head nearly on the chest, its eye a centimetre over the neck's base, so that
        // a view through that eye is inside the chest as soon as the body is under it. Lifted,
        // the eye rises over the chest, and the move for the eye below sets the body that much
        // lower, the chest under the head. Nothing of the head or the neck is drawn in the
        // first person; in the third person the head is the clip's. By the share the body lies.
        let mut head_lift_deg = 0.0f32;
        if viewer.is_some()
            && scale.is_finite()
            && scale > 1e-3
            && lie > 0.0
            && let Some(chest) = chest
            && let Some(head) = self.node(self.roles.head)
        {
            head_lift_deg = LYING_HEAD_LIFT_DEG * lie;
            let base = self
                .node(Some(chest))
                .map_or(Vec3::ZERO, |node| origin(&globals, node));
            let turn = Quat::from_axis_angle(Vec3::X, head_lift_deg.to_radians());
            let neck = self.joints.iter().find(|j| j.node == head);
            let chain: Vec<usize> = neck
                .map(|h| {
                    self.chain_under(
                        chest,
                        self.joints
                            .iter()
                            .position(|j| j.node == h.node)
                            .unwrap_or(usize::MAX),
                    )
                })
                .unwrap_or_default();
            let mut lifted = true;
            let nodes: Vec<Option<usize>> = chain
                .iter()
                .filter_map(|&joint| self.node(Some(joint)))
                .chain(self.node(self.roles.head))
                .map(Some)
                .collect();
            for node in nodes.into_iter().flatten() {
                if !rotate_node(&self.rig, &mut pose.locals, &globals, node, base, turn) {
                    lifted = false;
                    break;
                }
                globals = self.rig.space(&pose.locals);
            }
            if !lifted {
                head_lift_deg = 0.0;
            }
        }
        // The first person: the viewer's eye (`viewer`, over the entity, where the camera is)
        // is the body's right eye, as the pose has it after the head lifted. The body takes the
        // difference between the two, by the aim's share (at the hip it stands where its
        // stance has it): the fit carries the move, so all that follows the pose moves with
        // it, and the weapon, given in the rig's axes, is as far from the body again, where
        // the view drew it.
        // (A lifted head has its eye where the pose has it now, not where the weld put it.)
        let eye_at = if head_lift_deg > 0.0 {
            origin(&globals, eye)
        } else {
            weld.as_ref().map_or(origin(&globals, eye), |w| w.eye)
        };
        let mut eye_shift_m = 0.0;
        if let (Some(_), Some(viewer)) = (given.as_ref(), viewer) {
            let drawn_eye = drawn.fit.as_dmat4().transform_point3(eye_at.as_dvec3());
            let difference = viewer - drawn_eye;
            let far = difference.length();
            if far.is_finite() && far <= VIEW_EYE_MAX_M {
                let shift = difference * f64::from(a);
                eye_shift_m = shift.length() as f32;
                drawn.fit = Mat4::from_translation(shift.as_vec3()) * drawn.fit;
                let back = (shift / f64::from(scale)).as_vec3();
                if let Some(w) = given.as_mut() {
                    *w = Mat4::from_translation(-back) * *w;
                }
            }
        }
        let mut shoulder_sag_deg = 0.0f32;
        let camera = viewer
            .filter(|_| scale.is_finite() && scale > 1e-3)
            .map(|viewer| {
                drawn
                    .fit
                    .as_dmat4()
                    .inverse()
                    .transform_point3(viewer)
                    .as_vec3()
            });
        // ... and a shoulder drops when it comes near the view's eye
        // ([`LYING_SHOULDER_OFF_EYE_M`]): lying, the eye hangs between the shoulders, over the
        // shoulders' breadth (their skin stands 6 cm from an eye between them, where
        // `weapon_hold.rs` keeps 7 cm standing), and a lean rolls the stock's shoulder up
        // under the head, a stance the support one over it. Each shoulder by its own distance
        // from the eye, about the body's own long axis (the chest's up, pelvis to head): the
        // clavicle turns round the body, and the shoulder comes down to the ground the body
        // lies on, whichever way the body is rolled. The support shoulder's is reported; at
        // most [`LYING_SHOULDER_SAG_MAX_DEG`] each.
        if let (Some(_), Some(camera)) = (given.as_ref(), camera)
            && lie > 0.0
        {
            let chest_rot = chest.map_or(Quat::IDENTITY, |c| rotation_of(matrix(&globals, c)));
            let along = chest_rot * Vec3::Y;
            for (arm, sense) in [(&left, -1.0f32), (&right, 1.0f32)] {
                let Some(cl) = self.rig.parents.get(arm.upper).copied().flatten() else {
                    continue;
                };
                let at_eye = origin(&globals, arm.upper) - camera;
                // How far the shoulder must come down for the eye to be clear of its skin:
                // the leg it lacks under the circle of the clearance round the eye.
                let clear = LYING_SHOULDER_OFF_EYE_M / scale;
                let aside = Vec3::new(at_eye.x, 0.0, at_eye.z).length();
                let under = if at_eye.y > 0.0 || aside >= clear {
                    at_eye.y
                } else {
                    -(clear * clear - aside * aside).max(0.0).sqrt()
                };
                let over = at_eye.y - under + LYING_SHOULDER_UNDER_EYE_M / scale;
                if !(over.is_finite() && over > 0.0) {
                    continue;
                }
                let deg = (over / CLAVICLE_M).clamp(0.0, 1.0).asin().to_degrees();
                // Not by the share the body lies: a shoulder is as near the eye on the way
                // down as under it, and a stance's lean rolls it there before the body lies.
                let deg = deg.min(LYING_SHOULDER_SAG_MAX_DEG);
                if sense < 0.0 {
                    shoulder_sag_deg = deg;
                }
                let at = origin(&globals, cl);
                let turn = Quat::from_axis_angle(along, sense * deg.to_radians());
                if turn.is_finite()
                    && rotate_node(&self.rig, &mut pose.locals, &globals, cl, at, turn)
                {
                    globals = self.rig.space(&pose.locals);
                }
            }
        }
        // Lying, the weapon comes towards the eye along its bore as far as the support hand is
        // short of its handguard ([`LYING_PULL_MAX_M`] at most), a step of the shortage at a
        // time; the sight keeps a weld's least distance ([`RELIEF_MIN_M`]) from the eye.
        let mut pull_m = 0.0;
        if let (Some(w), Some(viewer)) = (given.as_mut(), viewer)
            && lie > 0.0
            && kit.handguard.is_some()
            && scale.is_finite()
            && scale > 1e-3
        {
            let shoulder = origin(&globals, left.upper);
            let reach = REACH_SHARE
                * ((origin(&globals, left.lower) - shoulder).length()
                    + (origin(&globals, left.hand) - origin(&globals, left.lower)).length());
            for _ in 0..LYING_PULL_TRIES {
                let left_m = LYING_PULL_MAX_M - pull_m;
                let Some(target) = on_handguard_at(w).filter(|_| left_m > 1e-4) else {
                    break;
                };
                let short = (target.w_axis.truncate() - shoulder).length() - reach;
                if short <= 1e-4 {
                    break;
                }
                // Towards the eye along the bore: the weapon's own +Z, its axes being the
                // model's.
                let along = rotation_of(*w) * Vec3::Z;
                let sight_at = drawn
                    .fit
                    .as_dmat4()
                    .transform_point3((w.transform_point3(kit.sight * sk)).as_dvec3());
                // How far the sight is ahead of the eye along the bore: the weapon's +Z
                // points back at the shooter, so the way ahead is against it.
                let ahead = (viewer - sight_at).dot(along.as_dvec3());
                let room = if ahead.is_finite() {
                    ahead - f64::from(RELIEF_MIN_M)
                } else {
                    0.0
                };
                let step = short
                    .min(left_m / scale)
                    .min((room / f64::from(scale)) as f32);
                if step <= 1e-4 {
                    break;
                }
                *w = Mat4::from_translation(along * step) * *w;
                pull_m += step * scale;
            }
        }
        // The ground the elbows rest on, a plane in the model's axes: through the ground under
        // where the support elbow stood, with the ground's normal, as the fit has the body now.
        let rest = elbow_ground.map(|g| ElbowRest {
            point: drawn
                .fit
                .as_dmat4()
                .inverse()
                .transform_point3(DVec3::new(
                    f64::from(g.at.x),
                    f64::from(g.under.height_m),
                    f64::from(g.at.z),
                ))
                .as_vec3(),
            normal: Vec3::from(g.under.normal),
            clearance: ELBOW_CLEARANCE_M / scale,
            share: lie,
            // A shooter who lies puts the support elbow under the weapon: inwards, in the first
            // person, at every look. It comes in with the share the body lies, as the rest does.
            inward: if g.inwards.unwrap_or(viewer.is_some()) {
                1.0
            } else {
                0.0
            },
        });
        let mut shoulder_l = origin(&globals, left.upper);
        let shoulder_r = origin(&globals, right.upper);
        let l_left = (origin(&globals, left.lower) - shoulder_l).length()
            + (origin(&globals, left.hand) - origin(&globals, left.lower)).length();
        let aimed = |relief: f32| {
            let dir = aimed_turn * Vec3::NEG_Z;
            frame(
                aimed_turn,
                eye_at + dir * relief - aimed_turn * (kit.sight * sk),
            )
        };
        let mut relief = kit.eye_relief_m.clamp(RELIEF_MIN_M, RELIEF_MAX_M);
        // Aimed in the third person, the stock decides the relief: the one that puts its butt
        // in the pocket, as far as the stock needs ([`stock_relief_max`]) and the arm allows.
        if given.is_none()
            && let (Some(pocket), Some(butt)) = (weld.as_ref().and_then(|w| w.pocket), kit.butt)
        {
            let to_butt = turn * ((butt - kit.sight) * sk);
            let raw = (pocket - eye_at - to_butt).dot(dir);
            if raw.is_finite() {
                relief = raw.clamp(RELIEF_MIN_M, stock_relief_max(kit.eye_relief_m));
            }
        }
        // The support shoulder swings further forward, as far as that closes the distance the
        // support hand is short with the stock in the pocket, before the relief gives way.
        if given.is_none()
            && let Some(w) = weld.as_ref()
            && let (Some(target), Some(cl)) = (on_handguard_at(&aimed(relief)), w.left_clavicle)
        {
            let short = (target.w_axis.truncate() - shoulder_l).length() - REACH_SHARE * l_left;
            if short.is_finite() && short > 0.0 {
                let deg = (short / CLAVICLE_M)
                    .pasin()
                    .to_degrees()
                    .min(PROTRACT_MORE_DEG)
                    * a;
                let at = origin(&globals, cl);
                let nod = Quat::from_axis_angle(w.up, -deg.to_radians());
                if nod.is_finite()
                    && rotate_node(&self.rig, &mut pose.locals, &globals, cl, at, nod)
                {
                    globals = self.rig.space(&pose.locals);
                    shoulder_l = origin(&globals, left.upper);
                }
            }
        }
        for _ in 0..RELIEF_TRIES {
            if given.is_some() {
                break;
            }
            let reaches = match on_handguard_at(&aimed(relief)) {
                Some(t) => (t.w_axis.truncate() - shoulder_l).length() <= REACH_SHARE * l_left,
                None => true,
            };
            if reaches || relief <= RELIEF_MIN_M {
                break;
            }
            relief = (relief - RELIEF_STEP_M).max(RELIEF_MIN_M);
        }
        let w_aimed = aimed(relief);
        let low_turn = aim_turn(
            LOW_YAW_DEG + 0.3 * yaw,
            (LOW_PITCH_DEG + 0.5 * pitch).clamp(-60.0, 15.0),
        );
        let middle = (shoulder_l + shoulder_r) * 0.5;
        let low_at = middle + Vec3::from(LOW_GRIP_M) - low_turn * (kit.grip.w_axis.truncate() * sk);
        let (aim_q, aim_t) = (rotation_of(w_aimed), w_aimed.w_axis.truncate());
        // The weapon: the first person's, where its view drew it (the relief as it comes out:
        // the eye behind the sight along the weapon's bore); else the pose's own, between the
        // low ready and the shoulder by the aim, then low against the chest (lowered on a
        // toggle) and low and across it (the run's pose) by the down amounts, off the sights
        // whatever the aim says.
        let mut weapon = match given {
            Some(w) => {
                let sight_at = w.transform_point3(kit.sight * sk);
                relief = (sight_at - eye_at).dot(rotation_of(w) * Vec3::NEG_Z);
                w
            }
            None => {
                // Crouched, a weapon lowered is less steep and less across, beside the knees: its
                // muzzle would find them. Met by the stance's upright share.
                let upright = if m.upright.is_finite() {
                    m.upright.clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let crouched = 1.0 - ((upright - 0.55) / 0.45).clamp(0.0, 1.0);
                let lowered_pitch =
                    LOWERED_PITCH_DEG + (LOWERED_CROUCHED_DEG[0] - LOWERED_PITCH_DEG) * crouched;
                let lowered_yaw =
                    LOWERED_YAW_DEG + (LOWERED_CROUCHED_DEG[1] - LOWERED_YAW_DEG) * crouched;
                let lowered_grip = Vec3::from(LOWERED_GRIP_M)
                    + (Vec3::from(LOWERED_CROUCHED_GRIP_M) - Vec3::from(LOWERED_GRIP_M)) * crouched;
                let lowered_turn = aim_turn(
                    lowered_yaw + 0.3 * yaw,
                    (lowered_pitch + 0.5 * pitch).clamp(-85.0, 15.0),
                );
                let lowered_at =
                    middle + lowered_grip - lowered_turn * (kit.grip.w_axis.truncate() * sk);
                let run_turn = aim_turn(RUN_YAW_DEG, RUN_PITCH_DEG);
                let run_at =
                    middle + Vec3::from(RUN_GRIP_M) - run_turn * (kit.grip.w_axis.truncate() * sk);
                // A weapon down comes towards the support hand's shoulder, a step at a time, until
                // the hand reaches its handguard (as far as it goes, else).
                let fitted = |turn: Quat, mut at: Vec3| {
                    for _ in 0..DOWN_FIT_STEPS {
                        let Some(target) = on_handguard_at(&frame(turn, at)) else {
                            break;
                        };
                        if (target.w_axis.truncate() - shoulder_l).length() <= REACH_SHARE * l_left
                        {
                            break;
                        }
                        let towards = Vec3::new(shoulder_l.x - at.x, 0.0, shoulder_l.z - at.z);
                        if towards.length_squared() < 1e-12 {
                            break;
                        }
                        at += towards.normalize() * DOWN_FIT_STEP_M;
                    }
                    at
                };
                let (lowered_at, run_at) =
                    (fitted(lowered_turn, lowered_at), fitted(run_turn, run_at));
                frame(
                    low_turn
                        .slerp(aim_q, a)
                        .slerp(lowered_turn, down_l)
                        .slerp(run_turn, down_r),
                    low_at
                        .lerp(aim_t, a)
                        .lerp(lowered_at, down_l)
                        .lerp(run_at, down_r),
                )
            }
        };

        // A reload under way: the weapon tilts about its grip, so the right hand keeps it.
        // The first person's weapon is tilted where its view drew it, and is as it is.
        let phase = reload.map(|r| reload::pose_at(r.done, r.empty));
        if let (Some(phase), None) = (phase, given) {
            let tilt = phase.tilt * RELOAD_TILT;
            let grip_at = weapon.transform_point3(kit.grip.w_axis.truncate() * sk);
            let pull = Vec3::from(reload::PULL_M) * tilt;
            weapon = Mat4::from_translation(pull)
                * Mat4::from_rotation_translation(reload::tilt(tilt), grip_at)
                * Mat4::from_translation(-grip_at)
                * weapon;
        }
        // The support hand's frames, in the model's axes: on the handguard, and where a reload
        // sends it (the magazine in the well, the pouch, the charging handle), between two of
        // them by the reload's share.
        let on_handguard = || on_handguard_at(&weapon);
        let hand_at = |place: &Place| -> Option<Mat4> {
            match place {
                Place::Handguard => on_handguard(),
                _ => Some(rigid(weapon * kit.palm_on(place)?) * kit.left_socket.inverse()),
            }
        };
        // The fingers go with the hand, from one place's to the other's.
        let guard = kit.fingers_on(&Place::Handguard);
        let mut left_fingers = (guard, guard, 0.0);
        let left_target = match phase {
            None => on_handguard(),
            Some(phase) => match (hand_at(&phase.hand.from), hand_at(&phase.hand.to)) {
                (Some(from), Some(to)) => {
                    let part = phase.hand.part.clamp(0.0, 1.0);
                    left_fingers = (
                        kit.fingers_on(&phase.hand.from),
                        kit.fingers_on(&phase.hand.to),
                        part,
                    );
                    Some(Mat4::from_rotation_translation(
                        rotation_of(from).slerp(rotation_of(to), part),
                        from.w_axis.truncate().lerp(to.w_axis.truncate(), part),
                    ))
                }
                // A place the weapon has no socket for (no well, no handle): the handguard.
                _ => on_handguard(),
            },
        };

        // The hands.
        let right_target = rigid(weapon * kit.in_hand.inverse());
        // Aimed in the third person the trigger elbow hangs low; the first person's arm is as
        // its view has always had it.
        let hang = if given.is_none() { a } else { 0.0 };
        let right_miss = self.reach(
            &mut pose.locals,
            &mut globals,
            &right,
            right_target,
            &Elbow::bending(1.0, hang, rest.as_ref()),
        )?;
        let mut left_miss = 0.0;
        let mut left_reached = true;
        let supported = kit.handguard.is_some();
        if let Some(target) = left_target {
            left_miss = self.reach(
                &mut pose.locals,
                &mut globals,
                &left,
                target,
                &Elbow::bending(-1.0, 0.0, rest.as_ref()),
            )?;
            left_reached = left_miss < 0.01;
        }
        let grip = &kit.grips.right_fingers;
        self.close_fingers(&mut pose.locals, &right, (grip, grip, 0.0));
        if supported {
            self.close_fingers(&mut pose.locals, &left, left_fingers);
        }
        let solved = self.rig.space(&pose.locals);
        if !solved.iter().all(|m| m.is_finite()) {
            return None;
        }
        drawn.pose = pose;
        // How far the stock's butt is from the pocket, with the weapon as drawn.
        let butt_miss_m = match (weld.as_ref().and_then(|w| w.pocket), kit.butt) {
            (Some(pocket), Some(butt)) => {
                Some((weapon.transform_point3(butt * sk) - pocket).length())
            }
            _ => None,
        };
        Some(HoldReport {
            right_miss_m: right_miss,
            left_miss_m: left_miss,
            supported,
            left_reached,
            aim: a,
            reload,
            down,
            relief_m: relief,
            eye: eye_at,
            butt_miss_m,
            roll_deg: weld.as_ref().map_or(0.0, |w| w.roll_deg),
            tuck_deg: weld.as_ref().map_or(0.0, |w| w.tuck_deg),
            eye_shift_m,
            lying: head_lift_deg > 0.0 && lie >= LYING_HIDDEN_FROM,
            pull_m,
            shoulder_sag_deg,
            reloaded: None,
        })
    }

    /// The cheek weld, aimed, for a weapon raised by `share` (0 to 1) with its bore along
    /// `dir` and its turn `turn`: the left shoulder swings forward
    /// ([`PROTRACT_DEG`]) and, in the first person (`shrug`), the right one shrugs
    /// ([`WELD_SHRUG_DEG`]); the neck and the head
    /// roll towards the stock about the bore through the base of the neck
    /// ([`WELD_HEAD_ROLL_DEG`]); the chin tucks, the head keeping its look, as far as brings
    /// the right eye ([`WELD_EYE_ASIDE_M`] beside the `eyes` joint) onto the line from the
    /// shoulder pocket ([`POCKET_M`]) to the stock's butt, at most [`WELD_TUCK_MAX_DEG`]: one
    /// solve and one correction from where the nod put the eye. Every angle is scaled by
    /// `share`, so the hip is untouched.
    #[allow(clippy::too_many_arguments)]
    fn weld(
        &self,
        locals: &mut [Trs],
        globals: &mut Vec<Mat4>,
        right: &Arm,
        left: &Arm,
        head: Option<usize>,
        chest: Option<usize>,
        eye: usize,
        kit: &HoldKit,
        turn: Quat,
        dir: Vec3,
        share: f32,
        sk: f32,
        shrug: bool,
    ) -> Weld {
        let rest = self.rig.rest_space();
        let mut out = Weld {
            eye: origin(globals, eye),
            pocket: None,
            roll_deg: 0.0,
            tuck_deg: 0.0,
            left_clavicle: None,
            up: Vec3::Y,
        };
        let turn_by =
            |locals: &mut [Trs], globals: &mut Vec<Mat4>, node: usize, axis: Vec3, deg: f32| {
                let at = globals
                    .get(node)
                    .map_or(Vec3::ZERO, |m| m.w_axis.truncate());
                let q = Quat::from_axis_angle(axis, deg.to_radians());
                if q.is_finite() && rotate_node(&self.rig, locals, globals, node, at, q) {
                    *globals = self.rig.space(locals);
                }
            };
        // The turn of a joint since its rest pose.
        let since_rest = |globals: &[Mat4], node: usize| -> Quat {
            match (globals.get(node), rest.get(node)) {
                (Some(g), Some(r)) => rotation_of(*g) * rotation_of(*r).inverse(),
                _ => Quat::IDENTITY,
            }
        };
        let chest_rot = chest.map_or(Quat::IDENTITY, |c| since_rest(globals, c));
        let (rightv, upv, fwdv) = (
            chest_rot * Vec3::X,
            chest_rot * Vec3::Y,
            chest_rot * Vec3::NEG_Z,
        );
        let above = |arm: &Arm| self.rig.parents.get(arm.upper).copied().flatten();
        out.left_clavicle = above(left);
        out.up = upv;
        // The support shoulder swings forward. In the first person the right one rises towards
        // the stock; in the third it stays down behind it, the head coming to the stock.
        if let Some(cl) = above(left) {
            turn_by(locals, globals, cl, upv, -PROTRACT_DEG * share);
        }
        if shrug && let Some(cl) = above(right) {
            turn_by(locals, globals, cl, fwdv, -WELD_SHRUG_DEG * share);
        }
        // The base of the neck: the joint of the neck's chain right under the chest.
        let joint =
            |node: Option<usize>| node.and_then(|n| self.joints.iter().position(|j| j.node == n));
        let neck = match (joint(chest), joint(head)) {
            (Some(c), Some(h)) => self
                .chain_under(c, h)
                .last()
                .and_then(|&j| self.joints.get(j))
                .map(|j| j.node),
            _ => None,
        };
        let Some(neck) = neck.filter(|&n| globals.get(n).is_some()) else {
            return out;
        };
        turn_by(locals, globals, neck, dir, WELD_HEAD_ROLL_DEG * share);
        out.roll_deg = WELD_HEAD_ROLL_DEG * share;
        // The right eye: beside the `eyes` joint, along the head's own right.
        let right_eye = |globals: &[Mat4]| -> Vec3 {
            let head_right = head.map_or(Vec3::X, |h| {
                rotation_of(globals.get(h).copied().unwrap_or(Mat4::IDENTITY)) * Vec3::X
            });
            origin(globals, eye) + head_right * (WELD_EYE_ASIDE_M * share)
        };
        let neck_right =
            rotation_of(globals.get(neck).copied().unwrap_or(Mat4::IDENTITY)) * Vec3::X;
        let shoulder = origin(globals, right.upper);
        let at = if shrug { POCKET_M } else { POCKET_HIGH_M };
        let pocket = shoulder + rightv * at[0] + upv * at[1] + fwdv * at[2];
        out.pocket = Some(pocket);
        let to_butt = kit.butt.map(|b| turn * ((b - kit.sight) * sk));
        if to_butt.is_none() {
            out.eye = right_eye(globals);
            return out;
        }
        let to_butt = to_butt.unwrap_or(Vec3::ZERO);
        // The chin's tuck that brings the eye onto the pocket's line, from where the eye is
        // now: the nod moves the eye along `-neck_right x (eye - neck)`, so the share of what
        // the eye lacks along that path is the angle, in radians.
        let solve = |globals: &[Mat4]| -> f32 {
            let eye = right_eye(globals);
            let lack = pocket - eye - to_butt;
            let lack = lack - dir * lack.dot(dir);
            let neck_at = globals
                .get(neck)
                .map_or(Vec3::ZERO, |m| m.w_axis.truncate());
            let path = -neck_right.cross(eye - neck_at);
            if path.length_squared() > 1e-8 && lack.is_finite() {
                (lack.dot(path) / path.length_squared()).to_degrees()
            } else {
                0.0
            }
        };
        let nod = |locals: &mut [Trs], globals: &mut Vec<Mat4>, deg: f32| {
            turn_by(locals, globals, neck, neck_right, -deg);
            if let Some(h) = head {
                turn_by(locals, globals, h, neck_right, deg);
            }
        };
        let most = WELD_TUCK_MAX_DEG * share;
        let first = solve(globals).clamp(0.0, most);
        if first > 0.0 {
            nod(locals, globals, first);
        }
        // One correction from where the nod put the eye.
        let total = (first + solve(globals)).clamp(0.0, most);
        if (total - first).abs() > 1e-4 {
            nod(locals, globals, total - first);
        }
        out.tuck_deg = total;
        out.eye = right_eye(globals);
        out
    }

    /// Reaches the hand of `arm` to the frame `target` (the hand joint's model-space matrix):
    /// the two-bone solver puts the wrist on its place as far as the bones reach, a forearm
    /// takes [`FOREARM_ROLL_SHARE`] of the turn the hand needs about it, and the hand takes
    /// the rest of the frame's rotation; `hang` (0 to 1) is the share by which the elbow hangs
    /// [`AIM_ELBOW_BELOW_DEG`] below its shoulder ([`hanging_pole`]) rather than bends towards
    /// the at-ease pole; `rest` ([`ElbowRest`]) bends it towards the ground it rests on
    /// ([`ground_pole`]) by the share the body lies, over the other two. Returns how far the
    /// wrist ends from its place; `None`, nothing written, when the arm cannot be solved.
    pub(crate) fn reach(
        &self,
        locals: &mut [Trs],
        globals: &mut Vec<Mat4>,
        arm: &Arm,
        target: Mat4,
        elbow: &Elbow,
    ) -> Option<f32> {
        let (side, hang, rest) = (elbow.side, elbow.hang, elbow.rest);
        let (u, l, h) = (arm.upper, arm.lower, arm.hand);
        let (root, knee, end) = (origin(globals, u), origin(globals, l), origin(globals, h));
        let want = target.w_axis.truncate();
        let at_ease = Vec3::new(side * 0.45, -1.0, 0.35);
        // The shoulder's and the elbow's own rotations: the elbow keeps its turn through the
        // solve (the forearm is not given the upper arm's).
        let (upper, lower) = (
            rotation_of(matrix(globals, u)),
            rotation_of(matrix(globals, l)),
        );
        // The pole the elbow bends towards: the at-ease one, by the hang towards a hanging
        // elbow, and the rest bends it towards the ground by the share the body lies. A solve
        // that fails (a pole along the arm) falls back to the at-ease one.
        let at_low = (hang > 0.0)
            .then(|| hanging_pole(root, knee, end, want, side))
            .flatten()
            .map(|low| at_ease.normalize().lerp(low, hang.min(1.0)));
        let base = at_low.and_then(|pole| two_bone(root, knee, end, want, pole, upper, lower));
        // The rest bends the elbow towards the ground, outwards, or inwards under the weapon
        // when the rest says so ([`ElbowRest::inward`]): the pole is the one of that rest.
        let rested = rest.and_then(|rest| {
            ground_pole(root, knee, end, want, side, rest).and_then(|low| {
                let share = rest.share.clamp(0.0, 1.0);
                let pole = if share >= 1.0 {
                    low
                } else {
                    at_low.unwrap_or(at_ease).lerp(low, share)
                };
                two_bone(root, knee, end, want, pole, upper, lower)
            })
        });
        let solved = match rested.or(base) {
            Some(solved) => solved,
            None => two_bone(root, knee, end, want, at_ease, upper, lower)?,
        };
        let above = self
            .rig
            .parents
            .get(u)
            .copied()
            .flatten()
            .map_or(Mat4::IDENTITY, |p| matrix(globals, p));
        let hand_rot = rotation_of(target);
        let along = Vec3::from(locals.get(h)?.translation).normalize_or_zero();
        let twist = twist_about(solved.lower.inverse() * hand_rot, along);
        let roll = Quat::IDENTITY.slerp(twist, FOREARM_ROLL_SHARE);
        let upper_at = Mat4::from_rotation_translation(solved.upper, root);
        let lower_at =
            Mat4::from_rotation_translation(solved.lower, solved.knee) * Mat4::from_quat(roll);
        let hand_at = Mat4::from_rotation_translation(hand_rot, solved.reached);
        let written = [
            (u, above.inverse() * upper_at),
            (l, upper_at.inverse() * lower_at),
            (h, lower_at.inverse() * hand_at),
        ];
        if !written.iter().all(|(_, m)| m.is_finite()) {
            return None;
        }
        for (node, m) in written {
            if let Some(slot) = locals.get_mut(node) {
                *slot = matrix_to_trs(m);
            }
        }
        *globals = self.rig.space(locals);
        Some((solved.reached - want).length())
    }

    /// Closes the fingers of `arm` round a grip: each joint turns about the axis the fingers
    /// close about by its share of [`FINGER_CURL_DEG`] (the thumb's [`THUMB_CURL_DEG`]), on
    /// top of its rest rotation.
    ///
    /// `fingers`: how the weapon says they close, `part` of the way (0 to 1) from the first to
    /// the second; a finger one leaves out closes as above.
    fn close_fingers(
        &self,
        locals: &mut [Trs],
        arm: &Arm,
        (from, to, part): (&Fingers, &Fingers, f32),
    ) {
        for &(node, k, finger) in &arm.fingers {
            let (curls, axis) = if finger == 0 {
                (THUMB_CURL_DEG, arm.thumb_curl)
            } else {
                (FINGER_CURL_DEG, arm.curl)
            };
            let Some(&own) = curls.get(k) else { continue };
            let said = |by: &Fingers| {
                by.deg
                    .get(finger)
                    .copied()
                    .flatten()
                    .and_then(|joints| joints.get(k).copied())
                    .map_or(own, |deg| deg as f32)
            };
            let deg = said(from) + (said(to) - said(from)) * part;
            let Some(slot) = locals.get_mut(node) else {
                continue;
            };
            if let Some(turned) = self.curled(node, axis, deg) {
                slot.rotation = turned.to_array();
            }
        }
    }

    /// A finger joint's own rotation, turned `deg` about `axis` from its rest.
    fn curled(&self, node: usize, axis: Vec3, deg: f32) -> Option<Quat> {
        if axis == Vec3::ZERO {
            return None;
        }
        let rest = self
            .rig
            .rest
            .get(node)
            .map_or(Quat::IDENTITY, |r| Quat::from_array(r.rotation));
        let turned = rest * Quat::from_axis_angle(axis, deg.to_radians());
        turned.is_finite().then(|| turned.normalize())
    }

    /// Turns the fingers of `arm` that `fingers` names to where it has them, by `share` (0 to
    /// 1) from where the pose has them; the others stay.
    pub(crate) fn curl_to(&self, locals: &mut [Trs], arm: &Arm, fingers: &Fingers, share: f32) {
        for &(node, k, finger) in &arm.fingers {
            let axis = if finger == 0 {
                arm.thumb_curl
            } else {
                arm.curl
            };
            let said = fingers.deg.get(finger).copied().flatten();
            if let Some(deg) = said.and_then(|joints| joints.get(k).copied())
                && let Some(turned) = self.curled(node, axis, deg as f32)
                && let Some(slot) = locals.get_mut(node)
            {
                slot.rotation = Quat::from_array(slot.rotation)
                    .slerp(turned, share)
                    .to_array();
            }
        }
    }
}

/// The pole that bends the arm `root`–`knee`–`end`, reaching for `want`, so that its elbow
/// hangs [`AIM_ELBOW_BELOW_DEG`] below the horizontal through the shoulder (`root`), on the
/// outer side (`side`: 1 the right arm, -1 the left): the elbow lies on a circle about the line
/// from the shoulder to the hand, and the point of that circle at the wanted height is chosen,
/// the lowest one when it hangs higher than that, the highest when lower. `None` for an arm
/// with no bend (straight, or no length) or a reach straight up or down.
fn hanging_pole(root: Vec3, knee: Vec3, end: Vec3, want: Vec3, side: f32) -> Option<Vec3> {
    let (l1, l2) = ((knee - root).length(), (end - knee).length());
    let to = want - root;
    let d = to.length().clamp((l1 - l2).abs(), l1 + l2);
    if !(l1 > 1e-6 && l2 > 1e-6 && d > 1e-6 && to.is_finite()) {
        return None;
    }
    let dir = to.normalize_or_zero();
    // The elbow's place: `dir * cos_a + bend * sin_a` times the upper arm.
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    // The plane across the reach: `out` level and to the arm's outer side, `down` below it.
    let out = dir.cross(Vec3::Y) * side;
    let flat = out.length();
    if !(sin_a > 1e-3 && flat > 1e-3) {
        return None;
    }
    let out = out / flat;
    let down = (dir * dir.y - Vec3::Y) / flat;
    // bend = out cos(phi) + down sin(phi); its height is `down.y sin(phi)`, `down.y` = -flat.
    let below = AIM_ELBOW_BELOW_DEG.to_radians().psin();
    let s = ((dir.y * cos_a + below) / (flat * sin_a)).clamp(-1.0, 1.0);
    let c = (1.0 - s * s).max(0.0).sqrt();
    let pole = out * c + down * s;
    pole.is_finite().then_some(pole)
}

/// How an arm's elbow bends for a reach ([`Skeleton::reach`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Elbow<'a> {
    /// The arm's own side: 1 the right arm, -1 the left.
    side: f32,
    /// The share by which the elbow hangs below its shoulder ([`hanging_pole`]), 0 to 1.
    hang: f32,
    /// The ground the elbow rests on, for a body that lies.
    rest: Option<&'a ElbowRest>,
}

impl<'a> Elbow<'a> {
    /// An elbow bending towards the at-ease pole of its `side`, `hang` towards a hanging
    /// elbow, and towards the ground of `rest` by the share the body lies.
    pub(crate) fn bending(side: f32, hang: f32, rest: Option<&'a ElbowRest>) -> Elbow<'a> {
        Elbow { side, hang, rest }
    }
}

/// Where the elbows of a body that lies rest ([`Skeleton::hold_given_on`], from the host's
/// [`ElbowGround`]): the ground as a plane in the model's axes, how far the elbow's joint
/// stays over it, and how far the rule counts (the share the body lies).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ElbowRest {
    /// A point of the ground.
    point: Vec3,
    /// The ground's unit outward normal.
    normal: Vec3,
    /// How far the elbow's joint stays over the ground it rests on.
    clearance: f32,
    /// How far the rule counts, 0 to 1.
    share: f32,
    /// Whether the elbow rests towards the body's inside, under the weapon, instead of
    /// outwards: 1 inwards, 0 outwards. A shooter who lies puts the support elbow there, and
    /// the forearm comes to the hand from under it ([`Skeleton::hold_given_on`]).
    inward: f32,
}

impl ElbowRest {
    /// The ground's height in the model's axes under `at`: the plane's, and level where the
    /// normal is too flat for the plane to say.
    fn under(&self, at: Vec3) -> f32 {
        if self.normal.y > 0.1 {
            self.point.y
                - (self.normal.x * (at.x - self.point.x) + self.normal.z * (at.z - self.point.z))
                    / self.normal.y
        } else {
            self.point.y
        }
    }
}

/// The pole that bends the arm `root`–`knee`–`end`, reaching for `want`, so that its elbow
/// rests on the ground of `rest` ([`ElbowRest`]). The elbow lies on a circle about the line
/// from the shoulder to the hand: of that circle, the point at the ground's height under the
/// circle's centre, on the arm's outer side (`side`: 1 the right arm, -1 the left), when the
/// circle reaches that height; its lowest point when it does not (the elbow as low as the arm
/// allows), and no further than level with the line from the shoulder to the hand when the
/// ground stands over the whole circle (a forearm rises to the weapon from below: the elbow
/// then stays under the line, over the ground). `None` for a rule that counts nothing, an arm
/// with no bend, and a reach straight up or down (the circle is level then, and no point of
/// it is lower).
fn ground_pole(
    root: Vec3,
    knee: Vec3,
    end: Vec3,
    want: Vec3,
    side: f32,
    rest: &ElbowRest,
) -> Option<Vec3> {
    let (l1, l2) = ((knee - root).length(), (end - knee).length());
    let to = want - root;
    let d = to.length().clamp((l1 - l2).abs(), l1 + l2);
    if !(rest.share > 0.0 && l1 > 1e-6 && l2 > 1e-6 && d > 1e-6 && to.is_finite()) {
        return None;
    }
    let dir = to.normalize_or_zero();
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    // The plane across the reach holds this much of the vertical.
    let upright = (1.0 - dir.y * dir.y).sqrt();
    if !(sin_a > 1e-4 && upright > 1e-4) {
        return None;
    }
    // In that plane: `down` the most downward way, `out` the one square to it, to the arm's
    // outer side (the model faces -Z, its right is +X).
    let down = (dir * dir.y - Vec3::Y) / upright;
    // The side the elbow bends towards: the arm's own when the rest is outwards, the body's
    // inside, under the weapon, when it is inwards ([`ElbowRest::inward`]).
    let mut out = dir.cross(down);
    if (out.x * side < 0.0) != (rest.inward >= 0.5) {
        out = -out;
    }
    let side_axis = out;
    let centre = root + dir * (cos_a * l1);
    let r = sin_a * l1;
    // From the circle's lowest point, the angle towards the outer side at which the elbow
    // rests on the ground. The ground is taken as it stands under the shoulder (the body lies
    // on it, the elbow beside it): a slope that rises ahead of the body lifts the ground under
    // the elbow's circle, not the elbow, and the forearm rises from below to the weapon. The
    // elbow goes level with the line from the shoulder to the hand at most, for a lower elbow
    // alone; but never through the ground where it stands: when that stands over the whole
    // circle the elbow rests on it as low as the arm allows, over the line.
    // The ground the elbow rests on: as it stands under the shoulder (the body lies on it,
    // the elbow beside it), and never lower than where it stands under the elbow's own
    // circle, so that the elbow never goes through a slope that rises ahead of the body.
    // The ground under the three places the elbow can take: beside the shoulder, under the
    // circle's centre, and under its lowest point (which on a slope ahead stands further than
    // the centre). The highest of them is the ground the elbow rests on, and never below.
    let lowest = centre - down * r;
    let outer = centre + side_axis * r;
    let under = rest
        .under(root)
        .max(rest.under(centre))
        .max(rest.under(lowest))
        .max(rest.under(outer));
    let wanted = under + rest.clearance;
    let reach = r * upright;
    let cos_phi = if reach.is_finite() && reach > 1e-6 {
        let over = (centre.y - wanted) / reach;
        if !over.is_finite() {
            1.0
        } else if wanted >= centre.y {
            // The ground over the whole circle: the elbow rests on it, over the line, as
            // low as the arm allows.
            over.clamp(-1.0, 1.0)
        } else {
            // A forearm rises to the weapon from below: level with the line from the
            // shoulder to the hand at most, for a lower elbow alone.
            over.clamp(0.0, 1.0)
        }
    } else {
        1.0
    };
    let sin_phi = (1.0 - cos_phi * cos_phi).max(0.0).sqrt();
    let pole = down * cos_phi + side_axis * sin_phi;
    (pole.is_finite() && pole.length_squared() > 1e-8).then_some(pole)
}

/// Moves `amount` towards `target` by at most `dt_s` over [`AIM_TIME_S`]: how far a weapon
/// has been raised after `dt_s`.
pub fn raise(amount: f32, target: bool, dt_s: f64) -> f32 {
    let goal = if target { 1.0 } else { 0.0 };
    let step = if dt_s.is_finite() && dt_s > 0.0 {
        (dt_s as f32 / AIM_TIME_S).min(1.0)
    } else {
        0.0
    };
    let amount = if amount.is_finite() { amount } else { goal };
    if (goal - amount).abs() <= step {
        goal
    } else {
        amount + step * (goal - amount).signum()
    }
}
