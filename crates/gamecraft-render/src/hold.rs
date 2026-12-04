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

use crate::keyframes::Trs;
use crate::pose::{
    Motion, Skeleton, StancePose, lying, matrix, matrix_to_trs, origin, rotate_node, rotation_of,
    two_bone,
};
use crate::reload::{self, Place};
use glam::{Mat4, Quat, Vec3};

/// The joint a weapon is held by, the weapon's node that goes into the fist and the one the
/// support hand cups, and the body's node of the left hand (the sockets' names without
/// `socket_`).
pub const RIGHT_HAND: &str = "hand_r";
pub const GRIP_SOCKET: &str = "grip_r";
pub const HANDGUARD_SOCKET: &str = "handguard";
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
/// The furthest the sight is from the eye in the third person, metres: the first person's
/// comfortable relief (`eye_relief_m`, 0.2) would put the stock behind the head.
pub const RELIEF_MAX_M: f32 = 0.10;
pub const RELIEF_STEP_M: f32 = 0.02;
/// The share of its length an arm is asked to stretch: further is a stated miss.
pub const REACH_SHARE: f32 = 0.97;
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

/// What the picture knows of the weapon in the right hand and of the hands, in the units of
/// the model: built by the renderer for a character from its weapon's sockets
/// (`socket_grip_r`, `socket_handguard`, the sight) and the frame the weapon is mounted at.
#[derive(Clone, Debug, PartialEq)]
pub struct HoldKit {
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
    /// The weapon's `socket_magazine_well`, in its own axes: where the support hand goes to
    /// draw and seat the magazine while it reloads. `None`: a reload moves nothing.
    pub well: Option<Mat4>,
    /// The weapon's `socket_charging_handle`, in its own axes: where the support hand goes to
    /// charge a weapon that ran empty. `None`: the handle is not pulled by hand.
    pub handle: Option<Mat4>,
}

/// A reload under way, as the third person plays it over the reload's own time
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
    /// [`HeldPose`] (the sight is put on its line).
    pub eye: Vec3,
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

/// An arm's nodes: the shoulder joint, the elbow, the wrist, and the finger joints with the
/// axis each closes about.
struct Arm {
    upper: usize,
    lower: usize,
    hand: usize,
    /// Each finger joint's node, with its place in its finger (0 to 2) and whether it is the
    /// thumb's.
    fingers: Vec<(usize, usize, bool)>,
    /// The axis the fingers close about, in the joints' frames (the model's at rest) and the
    /// thumb's.
    curl: Vec3,
    thumb_curl: Vec3,
}

impl Arm {
    /// The nodes of the arm of `side` (`l` or `r`), `None` when the skeleton lacks one.
    fn of(skeleton: &Skeleton, side: char) -> Option<Arm> {
        let node = |name: String| skeleton.node(skeleton.joint(&name));
        let upper = node(format!("upperarm_{side}"))?;
        let lower = node(format!("lowerarm_{side}"))?;
        let hand = node(format!("hand_{side}"))?;
        let rest = skeleton.rig.rest_space();
        let mut fingers = Vec::new();
        for (f, finger) in FINGERS.iter().enumerate() {
            for k in 0..3 {
                if let Some(n) = node(format!("{finger}_{:02}_{side}", k + 1)) {
                    fingers.push((n, k, f == 0));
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
fn rigid(m: Mat4) -> Mat4 {
    Mat4::from_rotation_translation(rotation_of(m), m.w_axis.truncate())
}

/// The turn of `q` about the unit `axis` (its swing taken out), the identity when it has none.
fn twist_about(q: Quat, axis: Vec3) -> Quat {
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
    /// share of its pitch) and the head keeps looking where it did; the weapon's frame is
    /// worked out (aimed: its sight [`HoldKit::eye_relief_m`] in front of the eye along the
    /// bore, nearer, down to [`RELIEF_MIN_M`], until the support hand reaches; at the hip: the
    /// grip at [`LOW_GRIP_M`] from the shoulders, the muzzle [`LOW_PITCH_DEG`] down and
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
        let m = motion.sane();
        let right = Arm::of(self, 'r')?;
        let left = Arm::of(self, 'l')?;
        let eye = self.node(self.roles.eye)?;
        let hips = self.node(self.roles.hips);
        let head = self.node(self.roles.head);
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
        let torso_yaw = a * (0.5 * yaw - BLADE_DEG);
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
        let eye_at = origin(&globals, eye);
        let shoulder_l = origin(&globals, left.upper);
        let shoulder_r = origin(&globals, right.upper);
        let l_left = (origin(&globals, left.lower) - shoulder_l).length()
            + (origin(&globals, left.hand) - origin(&globals, left.lower)).length();
        let aimed_turn = aim_turn(yaw, pitch);
        let aimed = |relief: f32| {
            let dir = aimed_turn * Vec3::NEG_Z;
            frame(
                aimed_turn,
                eye_at + dir * relief - aimed_turn * (kit.sight * sk),
            )
        };
        // The support hand's frame on the handguard of a weapon at `w`.
        let on_handguard_at = |w: &Mat4| -> Option<Mat4> {
            Some(rigid(*w * kit.handguard?) * kit.left_socket.inverse())
        };
        let mut relief = kit.eye_relief_m.clamp(RELIEF_MIN_M, RELIEF_MAX_M);
        for _ in 0..32 {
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
        let lowered_yaw = LOWERED_YAW_DEG + (LOWERED_CROUCHED_DEG[1] - LOWERED_YAW_DEG) * crouched;
        let lowered_grip = Vec3::from(LOWERED_GRIP_M)
            + (Vec3::from(LOWERED_CROUCHED_GRIP_M) - Vec3::from(LOWERED_GRIP_M)) * crouched;
        let lowered_turn = aim_turn(
            lowered_yaw + 0.3 * yaw,
            (lowered_pitch + 0.5 * pitch).clamp(-85.0, 15.0),
        );
        let lowered_at = middle + lowered_grip - lowered_turn * (kit.grip.w_axis.truncate() * sk);
        let run_turn = aim_turn(RUN_YAW_DEG, RUN_PITCH_DEG);
        let run_at = middle + Vec3::from(RUN_GRIP_M) - run_turn * (kit.grip.w_axis.truncate() * sk);
        // A weapon down comes towards the support hand's shoulder, a step at a time, until
        // the hand reaches its handguard (as far as it goes, else).
        let fitted = |turn: Quat, mut at: Vec3| {
            for _ in 0..DOWN_FIT_STEPS {
                let Some(target) = on_handguard_at(&frame(turn, at)) else {
                    break;
                };
                if (target.w_axis.truncate() - shoulder_l).length() <= REACH_SHARE * l_left {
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
        let (lowered_at, run_at) = (fitted(lowered_turn, lowered_at), fitted(run_turn, run_at));
        let mut weapon = frame(
            low_turn
                .slerp(aim_q, a)
                .slerp(lowered_turn, down_l)
                .slerp(run_turn, down_r),
            low_at
                .lerp(aim_t, a)
                .lerp(lowered_at, down_l)
                .lerp(run_at, down_r),
        );

        // A reload under way: the weapon tilts about its grip, so the right hand keeps it.
        let phase = reload.map(|r| reload::pose_at(r.done, r.empty));
        if let Some(phase) = phase {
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
                Place::Magazine { .. } | Place::Pouch => {
                    let well = kit.well?;
                    let at = well.w_axis.truncate()
                        + place.magazine_offset()
                        + Vec3::new(0.0, -reload::MAGAZINE_HOLD_M, 0.0);
                    let palm = Mat4::from_rotation_translation(MAGAZINE_PALM, at);
                    Some(rigid(weapon * palm) * kit.left_socket.inverse())
                }
                Place::Handle { pull } => {
                    let handle = kit.handle?;
                    let at = handle.w_axis.truncate()
                        + Vec3::new(0.0, 0.0, reload::HANDLE_PULL_M * pull);
                    let palm = Mat4::from_rotation_translation(HANDLE_PALM, at);
                    Some(rigid(weapon * palm) * kit.left_socket.inverse())
                }
            }
        };
        let left_target = match phase {
            None => on_handguard(),
            Some(phase) => match (hand_at(&phase.hand.from), hand_at(&phase.hand.to)) {
                (Some(from), Some(to)) => {
                    let part = phase.hand.part.clamp(0.0, 1.0);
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
        let right_miss = self.reach(&mut pose.locals, &mut globals, &right, right_target, 1.0)?;
        let mut left_miss = 0.0;
        let mut left_reached = true;
        let supported = kit.handguard.is_some();
        if let Some(target) = left_target {
            left_miss = self.reach(&mut pose.locals, &mut globals, &left, target, -1.0)?;
            left_reached = left_miss < 0.01;
        }
        self.close_fingers(&mut pose.locals, &right);
        if supported {
            self.close_fingers(&mut pose.locals, &left);
        }
        let solved = self.rig.space(&pose.locals);
        if !solved.iter().all(|m| m.is_finite()) {
            return None;
        }
        drawn.pose = pose;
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
        })
    }

    /// Reaches the hand of `arm` to the frame `target` (the hand joint's model-space matrix):
    /// the two-bone solver puts the wrist on its place as far as the bones reach, a forearm
    /// takes [`FOREARM_ROLL_SHARE`] of the turn the hand needs about it, and the hand takes
    /// the rest of the frame's rotation. Returns how far the wrist ends from its place;
    /// `None`, nothing written, when the arm cannot be solved.
    fn reach(
        &self,
        locals: &mut [Trs],
        globals: &mut Vec<Mat4>,
        arm: &Arm,
        target: Mat4,
        side: f32,
    ) -> Option<f32> {
        let (u, l, h) = (arm.upper, arm.lower, arm.hand);
        let (root, knee, end) = (origin(globals, u), origin(globals, l), origin(globals, h));
        let want = target.w_axis.truncate();
        let pole = Vec3::new(side * 0.45, -1.0, 0.35);
        let solved = two_bone(root, knee, end, want, pole, rotation_of(matrix(globals, u)))?;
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
    fn close_fingers(&self, locals: &mut [Trs], arm: &Arm) {
        for &(node, k, thumb) in &arm.fingers {
            let (curls, axis) = if thumb {
                (THUMB_CURL_DEG, arm.thumb_curl)
            } else {
                (FINGER_CURL_DEG, arm.curl)
            };
            let Some(deg) = curls.get(k) else { continue };
            if axis == Vec3::ZERO {
                continue;
            }
            let Some(slot) = locals.get_mut(node) else {
                continue;
            };
            let rest = self
                .rig
                .rest
                .get(node)
                .map_or(Quat::IDENTITY, |r| Quat::from_array(r.rotation));
            let turned = rest * Quat::from_axis_angle(axis, deg.to_radians());
            if turned.is_finite() {
                slot.rotation = turned.normalize().to_array();
            }
        }
    }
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
