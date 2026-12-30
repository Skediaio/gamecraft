//! The picture of a body that falls (`docs/design/death.md`, *The picture*, *State and picture*
//! and *Every fall ends in its own pose*).
//!
//! The simulation owns the fall: it chooses it, times it and lays a box by it
//! (`gamecraft_sim::collapse`); the host hands the record over as plain numbers ([`Fall`])
//! with the body each frame ([`crate::rig::BodyMotion::fall`]). This module turns the record
//! and the clock into a pose, and nothing else: every function is pure, nothing is hashed and
//! nothing reaches the simulation. The same record, the same clock and the same model give
//! the same bits, so a host that arrives after the fall draws what one that watched it draws.
//!
//! - **The box** is the body in every stage: across the body on its x, sole to crown on its y,
//!   out of its chest on -z, [`Fall::instance`] in the world. What a round, a door and an eye
//!   meet is the box, so the picture is drawn in it: the renderer's instance is the box.
//! - **With a clip of the pack** ([`of_clip`]) the clip plays from the tick the character went
//!   down in, on the simulation's clock, held on its last key. The file's own swing is taken
//!   out and the record's frame put in: the clip is re-placed, each frame, from the swing the
//!   simulation would give its box ([`Fall::swing`]: the same function of the ticks, in the
//!   model's frame) onto the record's box. In an undisturbed fall that is the clip as
//!   authored; afterwards the pose is carried by the box. The last key's own box, as the host
//!   measured it for the simulation ([`measure`]: the canonical joints and [`LIMB_RADIUS_M`]),
//!   is put exactly on the record's box, blending in over the fall, so what is drawn at rest
//!   is inside what was tested.
//! - **Without a clip** ([`of_own`]) the engine makes the fall from the skeleton, as it makes
//!   the breath and the get-up: the knees give, the trunk goes with the box to the heading and
//!   the arms follow, through three poses with small differences per body ([`own`]), ending in
//!   a pose that lies inside the default box. A body with no room slumps where it stands
//!   ([`own::huddle`]). The poses are made in the box's frame, so every heading and stance is
//!   the same poses turned by the box.
//! - **Down and alive** it breathes over the last key, towards the sky wherever the body lies
//!   ([`stirs`]); dead, it lies still. **The eye** goes with the box ([`eye_roll_deg`]): its
//!   roll is held to [`EYE_ROLL_MAX_DEG`] while the body moves and is free once it rests.
//!
//! Like the other pose modules this is `f32` `glam` over plain numbers, with `libm` through
//! `gamecraft_math::Portable`. A record or a clip that is not finite gives a pose that is.

use crate::downpose::{breath, screw};
use crate::keyframes::{Clip, Trs};
use crate::pose::{Pose, Skeleton, StancePose, matrix, matrix_to_trs, origin, rotate_node};
use gamecraft_math::noise::value2;
use gamecraft_math::{DQuat, DVec3, Portable, deg_to_rad, wrap_deg_signed, yaw_forward};
use gamecraft_sim::collapse::{CORPSE_THICKNESS_M, FallStage, SLUMP};
use gamecraft_world::limits::{FALL_BOX_MAX_M, FALL_BOX_MIN_M};
use gamecraft_world::{EntityId, LiesOn};
use glam::{Mat4, Quat, Vec3};

/// How thick a limb is about its joint, metres: what the box of a clip's last key is wider by
/// than its joints (`gamecraft_project::clip_falls::LIMB_RADIUS_M`, the host's measure).
pub const LIMB_RADIUS_M: f32 = 0.08;
/// How far the crown is over the joint at the base of the skull, metres (the host's measure).
const CROWN_M: f32 = 0.2;
/// How far a joint may be out of the box at rest and still be inside it: the oracle's margin.
pub const OUTSIDE_OK_M: f32 = 0.05;
/// The most the view rolls with a body while it falls, degrees.
pub const EYE_ROLL_MAX_DEG: f32 = 30.0;
/// Where the three poses of the engine's own fall are, as a share of the fall: the knees have
/// given by a third of it, the trunk is on its way by two thirds, and the body lies at the end.
pub const GIVES_AT: f32 = 0.34;
pub const ON_ITS_WAY_AT: f32 = 0.68;
/// The leg and the arm of the man the rest poses were written for, metres: every measure of
/// the engine's own poses is a share of the body's own bones of that.
const MAN_LEG_M: f32 = 0.88;

/// What the host hands over of the fall of a character that is down, as plain numbers from
/// `gamecraft_sim::Sim::fallen` ([`Fall::of`]): when it began, how long its swing is, where
/// its box is and how it is turned, and whether the engine's own fall or a clip plays. `None`
/// for a character that is up and for one whose `character` has no `collapse`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fall {
    /// The clip of the pack that plays, by the name the simulation chose; `None` for the
    /// engine's own fall.
    pub clip: Option<ClipName>,
    /// The tick the character went down in.
    pub since_tick: u64,
    /// Seconds from that tick until the body has reached the ground: the length of its swing.
    pub down_s: f32,
    /// The engine's own fall plays (`true`), or a clip of the pack named by the simulation.
    pub own: bool,
    /// It had no room for any fall and slumps where it stood (the engine's own, on a low box).
    pub slump: bool,
    /// Which way its head goes, as a yaw in degrees from the way the body faced when it went
    /// down: 0 ahead, 90 to its left, 180 back, -90 to its right.
    pub head_deg: f32,
    /// What it lies on at the end of the fall.
    pub lies: LiesOn,
    /// It lies still ([`FallStage::Resting`]): nothing of the fall moves any more.
    pub resting: bool,
    /// The body already lay prone when it went down ([`gamecraft_sim::collapse::Fallen::began_prone`]).
    pub began_prone: bool,
    /// The box the body began its fall in, across, sole to crown, back to chest, metres
    /// ([`gamecraft_sim::collapse::Fallen::began_in`]).
    pub began_in: [f64; 3],
    /// The middle of its box, world metres.
    pub centre: Vec3,
    /// How the box is turned: its +Y from sole to crown, its -Z out of the chest, its +X
    /// across the body to its right.
    pub turn: Quat,
    /// The box: across the body, sole to crown, back to chest, metres.
    pub size: Vec3,
}

impl Fall {
    /// The record of the simulation for a character that faces `yaw_deg`, as the picture takes
    /// it. Every number that is not one is made safe.
    pub fn of(fallen: &gamecraft_sim::collapse::Fallen, yaw_deg: f64) -> Fall {
        let [x, y, z, w] = fallen.pose.rotation.map(|v| v as f32);
        let head = fallen.to_deg - yaw_deg;
        Fall {
            clip: (!fallen.own).then(|| ClipName::new(&fallen.fall)).flatten(),
            since_tick: fallen.since_tick,
            down_s: fallen.down_s() as f32,
            own: fallen.own,
            slump: fallen.own && fallen.fall == SLUMP,
            head_deg: if head.is_finite() {
                wrap_deg_signed(head) as f32
            } else {
                0.0
            },
            lies: fallen.lies,
            resting: fallen.stage == FallStage::Resting,
            began_prone: fallen.began_prone(),
            began_in: fallen.began_in(),
            centre: Vec3::from_array(fallen.pose.position.map(|v| v as f32)),
            turn: Quat::from_xyzw(x, y, z, w),
            size: Vec3::from_array(fallen.size.map(|v| v as f32)),
        }
        .sane()
    }

    /// The same fall with every number made safe: a box that is not finite, or of no size, is
    /// a small box at the origin; a turn that is not a turn is upright; a swing that is not a
    /// number takes a second; a heading that is not a number is ahead.
    pub fn sane(self) -> Fall {
        let side = |v: f32| {
            if v.is_finite() {
                v.clamp(FALL_BOX_MIN_M as f32, FALL_BOX_MAX_M as f32)
            } else {
                FALL_BOX_MIN_M as f32
            }
        };
        let turn = if self.turn.is_finite() && self.turn.length_squared() > 1e-8 {
            self.turn.normalize()
        } else {
            Quat::IDENTITY
        };
        Fall {
            down_s: if self.down_s.is_finite() && self.down_s > 1e-3 {
                self.down_s
            } else {
                1.0
            },
            head_deg: if self.head_deg.is_finite() {
                wrap_deg_signed(f64::from(self.head_deg)) as f32
            } else {
                0.0
            },
            centre: if self.centre.is_finite() {
                self.centre
            } else {
                Vec3::ZERO
            },
            turn,
            size: Vec3::new(side(self.size.x), side(self.size.y), side(self.size.z)),
            began_in: self.began_in.map(|v| {
                if v.is_finite() {
                    v.clamp(FALL_BOX_MIN_M, FALL_BOX_MAX_M)
                } else {
                    FALL_BOX_MIN_M
                }
            }),
            ..self
        }
    }

    /// The box in the world: box coordinates (metres from the middle of the box, along its
    /// own axes) to world metres. What the picture draws the body in.
    pub fn instance(&self) -> Mat4 {
        Mat4::from_translation(self.centre) * Mat4::from_quat(self.turn)
    }

    /// This fall with the box a host has at a moment between two ticks: `laid` is where the
    /// body lies then, from the character's `position` ([`gamecraft_sim::stance::Laid`], as
    /// the display interpolates it), and the box and its turn are taken from it; everything
    /// else is the record's. So the box moves with the picture between two ticks, as every
    /// other body does, and not a tick at a time (`docs/design/death.md`, *The picture*). The
    /// record's own box for a `laid` that is not one.
    pub fn at(self, position: [f64; 3], laid: Option<gamecraft_sim::stance::Laid>) -> Fall {
        let Some(laid) = laid else {
            return self;
        };
        let at = Vec3::from_array(position.map(|v| v as f32));
        let up = Vec3::from_array(laid.up.map(|v| v as f32));
        let front = Vec3::from_array(laid.front.map(|v| v as f32));
        let size = Vec3::from_array(laid.size.map(|v| v as f32));
        let finite = |v: Vec3| v.is_finite();
        if ![at, up, front, size].into_iter().all(finite) {
            return self;
        }
        // The box's axes: +Y from sole to crown, -Z out of the chest, +X across the body to
        // its right, as the simulation turns it (the cross of front and up).
        let Some(x) = front.cross(up).try_normalize() else {
            return self;
        };
        let y = up.normalize_or_zero();
        let z = -front;
        let turn = Quat::from_mat3(&glam::Mat3::from_cols(x, y, z));
        Fall {
            centre: at + Vec3::from_array(laid.sole.map(|v| v as f32)) + up * (0.5 * size.y),
            turn,
            size,
            ..self
        }
    }

    /// Where a model with no skeleton of the engine's is drawn as a whole, turned with the
    /// box: its feet (`scale` metres to the model's unit) at the box's sole end, on its axis,
    /// shrunk to the box's length if the box is shorter than the model is tall (`model_m`,
    /// metres; 0 when that is not known). Multiplies the model's own placement.
    pub fn whole(&self, scale: Vec3, model_m: f32) -> Mat4 {
        let length = self.size.y.max(FALL_BOX_MIN_M as f32);
        let fit = if model_m > length && model_m > 1e-3 {
            length / model_m
        } else {
            1.0
        };
        Mat4::from_translation(Vec3::new(0.0, -0.5 * length, 0.0)) * Mat4::from_scale(scale * fit)
    }

    /// When the fall began on the picture's clock, seconds: the tick it went down in times the
    /// simulation's step.
    pub fn since_s(&self) -> f64 {
        self.since_tick as f64 * gamecraft_sim::DT
    }

    /// The same fall begun at `since_tick` on the clock the picture shows
    /// (`docs/design/networking.md`, *In a shared game*): everything else is the record's. A
    /// host that shows a server's world keeps its own clock, ahead of the server's by the
    /// round trip when it predicts or behind it by the interpolation when it shows the
    /// others, so the tick the body went down in is not the server's on that clock: the host
    /// says which it is, and the fall plays where the server had it play.
    pub fn begun_at(self, since_tick: u64) -> Fall {
        Fall { since_tick, ..self }
    }

    /// How far the fall is at `time_s`, 0 to 1: the simulation's own measure of it, the ticks
    /// since it began over the length of its swing. A time that is not a number is the end.
    pub fn share(&self, time_s: f64) -> f32 {
        let at = time_s - self.since_s();
        if !at.is_finite() {
            return 1.0;
        }
        (at / f64::from(self.down_s)).clamp(0.0, 1.0) as f32
    }

    /// How far the box has swung at the share `share`: the simulation eases it so that the
    /// head falls faster and faster (the square of the share).
    pub fn done(share: f32) -> f32 {
        let s = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            1.0
        };
        s * s
    }

    /// The box of this fall at the share `share`, in the frame of the body as it stood when the
    /// fall began (its feet at the origin, facing -Z, the ground at y = 0): box coordinates to
    /// that frame, metres. It is the swing the simulation makes of the same record: about the
    /// sole, by the square of the share, from the box the body stood in ([`Start`]) to the box
    /// it lies in, turned from the way it faced to the way it lies, and lifted out of the
    /// ground. A slump neither tips nor turns: its box sinks where it stands.
    pub fn swing(&self, share: f32, start: &Start) -> Swing {
        let done = f64::from(Self::done(share));
        let head = f64::from(self.head_deg);
        let from = if start.prone && !self.slump {
            90.0
        } else {
            0.0
        };
        let (tilt, yaw) = if self.slump {
            (0.0, 0.0)
        } else {
            (
                from + (90.0 - from) * done,
                f64::from(end_yaw(self.head_deg, self.lies)) * done,
            )
        };
        let turn = turned(axis_to(head), deg_to_rad(tilt)) * turned(DVec3::Y, deg_to_rad(yaw));
        let turn = if turn.is_finite() {
            turn.normalize()
        } else {
            DQuat::IDENTITY
        };
        let begin = start.box_();
        let size = DVec3::from(begin.map(f64::from)).lerp(self.size.as_dvec3(), done);
        let mut centre = turn * DVec3::new(0.0, 0.5 * size.y, 0.0);
        let half = size * 0.5;
        let mut lift = 0.0f64;
        for n in 0..8u8 {
            let sign = |bit: u8| if n & bit == 0 { -1.0 } else { 1.0 };
            let corner =
                centre + turn * DVec3::new(sign(1) * half.x, sign(2) * half.y, sign(4) * half.z);
            lift = lift.max(-corner.y);
        }
        centre.y += lift;
        let tilt = turned(axis_to(head), deg_to_rad(tilt));
        let tilt = if tilt.is_finite() {
            tilt.normalize()
        } else {
            DQuat::IDENTITY
        };
        Swing {
            frame: Mat4::from_translation(centre.as_vec3()) * Mat4::from_quat(turn.as_quat()),
            tilt: Mat4::from_quat(tilt.as_quat()),
            yaw: Mat4::from_quat(turned(DVec3::Y, deg_to_rad(yaw)).normalize().as_quat()),
            turn: turn.as_quat(),
            size: size.as_vec3(),
            lift: lift as f32,
        }
    }
}

/// The body as it went down, for the swing it begins with ([`Fall::swing`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Start {
    /// How tall its collider stood, metres: the upright share of its height.
    pub height_m: f32,
    /// How thick the box it began in is, metres.
    pub thick_m: f32,
    /// The radius of its capsule, metres.
    pub radius_m: f32,
    /// It already lay prone.
    pub prone: bool,
}

impl Start {
    /// From the record of the fall itself: the box the simulation swung the body from, and
    /// whether it lay prone already. What a host hands over of a body that is down is the
    /// posture of one that lies, so this, and not the motion, says how the body stood.
    pub fn of(fall: &Fall) -> Start {
        let [across, length, thick] = fall.began_in.map(|v| v as f32);
        let least = FALL_BOX_MIN_M as f32;
        Start {
            height_m: length.max(least),
            radius_m: (0.5 * across).max(0.5 * least),
            prone: fall.began_prone,
            thick_m: thick.max(least),
        }
    }

    /// From the motion the host hands over and the character's radius.
    pub fn new(motion: &crate::pose::Motion, radius_m: f32) -> Start {
        let m = motion.sane();
        let prone =
            crate::locomotion::Band::of_upright(m.upright) == crate::locomotion::Band::Prone;
        Start {
            thick_m: (CORPSE_THICKNESS_M as f32)
                .min(if prone {
                    m.height_m
                } else {
                    m.upright * m.height_m
                })
                .max(FALL_BOX_MIN_M as f32),
            // A body that lay prone begins in a box as long as it is tall: it lies already.
            height_m: (if prone {
                m.height_m
            } else {
                m.upright * m.height_m
            })
            .max(FALL_BOX_MIN_M as f32),
            radius_m: if radius_m.is_finite() && radius_m > 0.0 {
                radius_m
            } else {
                FALL_BOX_MIN_M as f32
            },
            prone,
        }
    }

    /// The box the body stood in: twice its radius across, its collider's height long (its
    /// whole height for one that lay prone), and
    /// [`CORPSE_THICKNESS_M`] thick, no way of it under the least the physics holds.
    fn box_(self) -> [f32; 3] {
        let least = FALL_BOX_MIN_M as f32;
        [
            (2.0 * self.radius_m).max(least),
            self.height_m.max(least),
            self.thick_m.max(least),
        ]
    }
}

/// The box at one moment of the swing ([`Fall::swing`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swing {
    /// Box coordinates to the body's frame at the start of the fall.
    pub frame: Mat4,
    /// The turn that tips the box from upright to lying, about the hinge at the feet.
    pub tilt: Mat4,
    /// The turn of the body about the vertical through its feet, to the way it lies.
    pub yaw: Mat4,
    /// The turn of the frame as a whole: the tilt about the axis its head goes round, then
    /// the yaw ([`Swing::inverse`]).
    pub turn: Quat,
    /// The box at this moment.
    pub size: Vec3,
    /// How far the box was lifted out of the ground for its corners.
    pub lift: f32,
}

impl Swing {
    /// The other way round of [`Self::frame`]: the rigid transform it is, inverted as one, the
    /// turn undone about the frame's origin and the frame's middle stepped back. Exactly
    /// affine, its last row 0, 0, 0, 1 to the bit: the general inverse of a rigid frame
    /// leaves 1.0000001 there for some turns, and the renderer refuses such a matrix (until
    /// 2026-12-30 that ended the window on some ticks of a fall in a clip of the pack).
    pub fn inverse(&self) -> Mat4 {
        Mat4::from_quat(self.turn.conjugate())
            * Mat4::from_translation(-self.frame.w_axis.truncate())
    }

    /// Where the middle of the box is in the frame of the body that turns with it (before its
    /// yaw and its tilt are undone): half the box's length up from the sole, and the lift, as
    /// that frame sees the world's up.
    pub fn centre_in_body(&self) -> Vec3 {
        Vec3::new(0.0, 0.5 * self.size.y, 0.0)
            + (self.yaw.inverse() * self.tilt.inverse())
                .transform_vector3(Vec3::new(0.0, self.lift, 0.0))
    }
}

/// The axis a body turns about whose head goes `head_deg` from its facing.
fn axis_to(head_deg: f64) -> DVec3 {
    let f = yaw_forward(head_deg);
    DVec3::Y.cross(DVec3::new(f.x, 0.0, f.z))
}

fn turned(axis: DVec3, angle: f64) -> DQuat {
    let (sin, cos) = (0.5 * angle).psin_cos();
    DQuat::from_xyzw(axis.x * sin, axis.y * sin, axis.z * sin, cos)
}

/// The yaw a body ends at whose head goes `head_deg` and that lies on `lies`, from the way it
/// faced when the fall began: what it lies on turns to the way it falls. On a side, the way of
/// facing that is nearer to its own (the simulation's own rule).
pub fn end_yaw(head_deg: f32, lies: LiesOn) -> f32 {
    let head = f64::from(head_deg);
    match lies {
        LiesOn::Prone => wrap_deg_signed(head) as f32,
        LiesOn::Supine => wrap_deg_signed(head + 180.0) as f32,
        LiesOn::Side => {
            let (left, right) = (wrap_deg_signed(head - 90.0), wrap_deg_signed(head + 90.0));
            if left.abs() <= right.abs() {
                left as f32
            } else {
                right as f32
            }
        }
    }
}

/// What is drawn of a fallen body: the pose, and the fit that puts the rig's space into the
/// box's ([`Fall::instance`] puts the box in the world).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Box coordinates from the rig's: what multiplies each joint's matrix.
    pub fit: Mat4,
    /// The local transform of every node.
    pub pose: Pose,
    /// How far the joint that is furthest out of the box is out of it, metres (0 when every
    /// joint is inside).
    pub outside_m: f32,
}

/// The canonical joints of `skeleton` that are not the root, with their nodes.
fn canonical(skeleton: &Skeleton) -> Vec<(usize, usize)> {
    skeleton
        .joints
        .iter()
        .enumerate()
        .filter(|(_, joint)| {
            gamecraft_project::canonical::is_canonical(&joint.name)
                && joint.name != gamecraft_project::canonical::ROOT
        })
        .filter_map(|(i, _)| skeleton.node(Some(i)).map(|node| (i, node)))
        .collect()
}

/// Where the canonical joints are under a fit, in the coordinates the fit ends in.
pub fn joints_in(skeleton: &Skeleton, globals: &[Mat4], fit: Mat4) -> Vec<Vec3> {
    canonical(skeleton)
        .iter()
        .map(|&(_, node)| fit.transform_point3(origin(globals, node)))
        .collect()
}

/// How far the point of `points` that is furthest out of the box of `size` is out of it,
/// metres: the box is about the origin, -half its size to +half on each axis. 0 when every
/// point is inside, or is not a point.
pub fn outside(points: &[Vec3], size: Vec3) -> f32 {
    let half = size * 0.5;
    points
        .iter()
        .filter(|p| p.is_finite())
        .map(|p| (p.abs() - half).max(Vec3::ZERO).max_element())
        .fold(0.0f32, f32::max)
        .max(0.0)
}

/// A pose's box as the host measures a clip's last key
/// (`gamecraft_project::clip_falls::last_key`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// Box coordinates (metres from the middle of the box) to the pose's frame.
    pub frame: Mat4,
    /// Across the body, sole to crown, back to chest.
    pub size: [f32; 3],
    /// What the body lies on in that frame (whose y is up).
    pub lies: LiesOn,
}

/// The box around a pose as the host measures a clip's last key: the canonical joints with
/// [`LIMB_RADIUS_M`] about each and the crown [`CROWN_M`] over the head, along the body's own
/// axes (from between the feet to the head, along the shoulders, and their cross). `scale`
/// puts the rig's units into metres. `None` for a body without a head, feet and a shoulder
/// line, or whose pose is not finite.
pub fn measure(skeleton: &Skeleton, globals: &[Mat4], scale: f32) -> Option<Measured> {
    if !(scale.is_finite() && scale > 1e-6) {
        return None;
    }
    let named = |name: &str| skeleton.joint(name).and_then(|j| skeleton.node(Some(j)));
    let head = skeleton
        .node(skeleton.roles.head)
        .or_else(|| named("head"))?;
    let foot_of = |i: usize| {
        skeleton
            .roles
            .legs
            .get(i)
            .and_then(|leg| skeleton.node(Some(leg.foot)))
    };
    let left_foot = foot_of(0).or_else(|| named("foot_l"))?;
    let right_foot = foot_of(1).or_else(|| named("foot_r"))?;
    let point = |node: usize| origin(globals, node) * scale;
    let (head, left, right) = (point(head), point(left_foot), point(right_foot));
    let up = (head - 0.5 * (left + right)).normalize();
    let shoulders = named("upperarm_r").zip(named("upperarm_l")).map_or_else(
        || {
            skeleton
                .node(skeleton.roles.chest)
                .map(|chest| matrix(globals, chest).transform_vector3(Vec3::X))
        },
        |(r, l)| Some(point(r) - point(l)),
    )?;
    let across = (shoulders - up * shoulders.dot(up)).normalize();
    if !(up.is_finite() && across.is_finite()) || up == Vec3::ZERO || across == Vec3::ZERO {
        return None;
    }
    let back = across.cross(up);
    let axes = [across, up, back];
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let crown = head + up * (CROWN_M - LIMB_RADIUS_M);
    for p in canonical(skeleton)
        .iter()
        .map(|&(_, node)| point(node))
        .chain([crown])
        .filter(|p| p.is_finite())
    {
        for k in 0..3 {
            if let (Some(axis), Some(lo), Some(hi)) = (axes.get(k), lo.get_mut(k), hi.get_mut(k)) {
                let v = p.dot(*axis);
                *lo = lo.min(v - LIMB_RADIUS_M);
                *hi = hi.max(v + LIMB_RADIUS_M);
            }
        }
    }
    if !(lo.iter().chain(&hi).all(|v| v.is_finite())) {
        return None;
    }
    let mut size = [0.0f32; 3];
    let mut centre = Vec3::ZERO;
    for k in 0..3 {
        if let (Some(l), Some(h), Some(out), Some(axis)) =
            (lo.get(k), hi.get(k), size.get_mut(k), axes.get(k))
        {
            *out = h - l;
            centre += *axis * (0.5 * (l + h));
        }
    }
    Some(Measured {
        frame: Mat4::from_cols(
            across.extend(0.0),
            up.extend(0.0),
            back.extend(0.0),
            centre.extend(1.0),
        ),
        size,
        lies: if back.y < -0.5 {
            LiesOn::Supine
        } else if back.y > 0.5 {
            LiesOn::Prone
        } else {
            LiesOn::Side
        },
    })
}

/// The fit for a clip of the pack: the clip at `time_s`, played from the tick the character
/// went down in and held on its last key, drawn in the record's box ([module docs](self)).
/// `scale` puts the rig's units into metres. `None` when the clip's pose is not finite or the
/// body has no box to measure: the engine's own fall stands in.
pub fn of_clip(
    skeleton: &Skeleton,
    fall: &Fall,
    start: &Start,
    clip: &Clip,
    time_s: f64,
    scale: f32,
) -> Option<Placed> {
    let rig = &skeleton.rig;
    let t = if time_s.is_finite() {
        (time_s - fall.since_s()).max(0.0)
    } else {
        f64::from(clip.duration)
    };
    let finite = |pose: &Pose| pose.locals.iter().all(Trs::is_finite);
    let pose = Pose::from_clip(rig, clip, t);
    let end = Pose::from_clip(rig, clip, f64::from(clip.duration));
    if !(finite(&pose) && finite(&end)) {
        return None;
    }
    let measured = measure(skeleton, &rig.space(&end.locals), scale)?;
    let share = fall.share(time_s);
    // What puts the clip's last key, measured, exactly on the record's box; blended in over
    // the fall, so at its end nothing of the file's own swing is left.
    let to_box = fall.swing(1.0, start).frame * measured.frame.inverse();
    let blend = screw(Mat4::IDENTITY, to_box, share).unwrap_or(Mat4::IDENTITY);
    // The frame's rigid inverse ([`Swing::inverse`]): the fit is affine to the bit.
    let fit = fall.swing(share, start).inverse() * blend * Mat4::from_scale(Vec3::splat(scale));
    let outside_m = outside(
        &joints_in(skeleton, &rig.space(&pose.locals), fit),
        fall.size,
    );
    (fit.is_finite() && outside_m.is_finite()).then_some(Placed {
        fit,
        pose,
        outside_m,
    })
}

/// The fit for the engine's own fall ([`own`]): the poses the engine makes, in the record's
/// box. `from` is the stance the body was drawn in when it went down, `start` the body as it
/// went down, and `id` picks its small differences. `None` for a body without the joints to
/// pose, or whose stance is not finite.
pub fn of_own(
    skeleton: &Skeleton,
    fall: &Fall,
    from: &StancePose,
    start: &Start,
    id: EntityId,
    time_s: f64,
) -> Option<Placed> {
    let scale = from.fit.transform_vector3(Vec3::X).length();
    if !(scale.is_finite() && scale > 1e-6) || !from.pose.locals.iter().all(Trs::is_finite) {
        return None;
    }
    let share = fall.share(time_s);
    let keys = own::keys(skeleton, fall, from, start, id)?;
    let (locals, shift) = own::between(&keys, share);
    let pose = Pose { locals };
    // The end pose in the body's own frame, with its box: the correction that puts that box
    // on the record's box, blended in over the fall as the clip's is.
    let (end_locals, end_shift) = own::between(&keys, 1.0);
    let measured = measure(skeleton, &skeleton.rig.space(&end_locals), scale)?;
    let centre_end = fall.swing(1.0, start).centre_in_body();
    let to_box = measured.frame.inverse() * Mat4::from_translation(centre_end - scale * end_shift);
    let blend = screw(Mat4::IDENTITY, to_box, share).unwrap_or(Mat4::IDENTITY);
    let centre = fall.swing(share, start).centre_in_body();
    let mut fit = blend
        * Mat4::from_translation(-centre)
        * Mat4::from_scale(Vec3::splat(scale))
        * Mat4::from_translation(shift);
    let globals = skeleton.rig.space(&pose.locals);
    if fall.slump {
        // The slump's box is narrower than a body folds: what does not fit is made to, by one
        // scale about the ground under it.
        let points = joints_in(skeleton, &globals, fit);
        fit = own::fitted(
            fit,
            &points,
            fall.size,
            Vec3::new(0.0, -0.5 * fall.size.y, 0.0),
        )
        .0;
    }
    // A joint that is out of the box on one side, with room on the other: the body slides
    // over by as much as it takes (its box was measured about the limbs' thickness, and the
    // joints' own extent is not centred in it). Blended in with the fall, so that the first
    // frame is the stance the body stood in, to the bit.
    let points = joints_in(skeleton, &globals, fit);
    fit = Mat4::from_translation(own::settle(&points, fall.size) * Fall::done(share)) * fit;
    let outside_m = outside(&joints_in(skeleton, &globals, fit), fall.size);
    (fit.is_finite() && outside_m.is_finite()).then_some(Placed {
        fit,
        pose,
        outside_m,
    })
}

/// The engine's own fall ([`of_own`]): three poses made from the skeleton, with small
/// differences per body, in the frame of the box.
pub mod own {
    use super::*;

    /// A pose of the fall at its share of it, and where the body's frame is under it (model
    /// units): the stance's shift when it went down, which the poses keep.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Key {
        /// The share of the fall the pose is at.
        pub at: f32,
        /// The local transforms.
        pub locals: Vec<Trs>,
        /// The shift, model units.
        pub shift: Vec3,
    }

    /// The poses of the engine's own fall in order. `None` for a body without a pelvis.
    pub fn keys(
        skeleton: &Skeleton,
        fall: &Fall,
        from: &StancePose,
        start: &Start,
        id: EntityId,
    ) -> Option<Vec<Key>> {
        skeleton.node(skeleton.roles.hips)?;
        // A body that lay prone is turned back into the box's frame, standing on its feet in
        // the frame the box is laid out in (its box never tips); its stance's shift with it.
        let tipped = start.prone && !fall.slump;
        // The stance's shift, in the rig's units: its fit is a scale times a shift.
        let scale = from.fit.x_axis.x;
        let shift = if scale.is_finite() && scale.abs() > 1e-6 {
            from.fit.w_axis.truncate() / scale
        } else {
            Vec3::ZERO
        };
        let (start, shift) = if tipped {
            let mut p = Poseur::new(skeleton, from.pose.locals.clone());
            let hips = skeleton.node(skeleton.roles.hips).unwrap_or(0);
            p.turn_about(
                hips,
                Vec3::ZERO,
                Quat::from_rotation_x(core::f32::consts::FRAC_PI_2),
            );
            (p.locals, Vec3::new(0.0, -shift.z, shift.y))
        } else {
            (from.pose.locals.clone(), shift)
        };
        let rest = skeleton.rig.rest.clone();
        let lying = rest_pose(skeleton, &rest, fall.lies == LiesOn::Prone, id);
        let end = if fall.slump {
            huddle(skeleton, &rest, id)
        } else {
            lying.clone()
        };
        let gives = gives(skeleton, &start, tipped);
        let on_its_way = if fall.slump || tipped {
            if fall.slump {
                gives.clone()
            } else {
                lying.clone()
            }
        } else {
            on_its_way(skeleton, &start, id)
        };
        Some(vec![
            Key {
                at: 0.0,
                locals: start,
                shift,
            },
            Key {
                at: GIVES_AT,
                locals: gives,
                shift,
            },
            Key {
                at: ON_ITS_WAY_AT,
                locals: on_its_way,
                shift: if tipped { Vec3::ZERO } else { shift },
            },
            Key {
                at: 1.0,
                locals: end,
                shift: if tipped { Vec3::ZERO } else { shift },
            },
        ])
    }

    /// The pose between the keys at the share `share`, eased in and out, and the body's shift.
    pub fn between(keys: &[Key], share: f32) -> (Vec<Trs>, Vec3) {
        let Some(first) = keys.first() else {
            return (Vec::new(), Vec3::ZERO);
        };
        let share = if share.is_finite() { share } else { 1.0 };
        let (a, b) = keys
            .iter()
            .zip(keys.iter().skip(1))
            .find(|(_, b)| share <= b.at)
            .unwrap_or((first, keys.last().unwrap_or(first)));
        let t = if b.at > a.at {
            ((share - a.at) / (b.at - a.at)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let t = t * t * (3.0 - 2.0 * t);
        let pose = Pose {
            locals: a.locals.clone(),
        }
        .blend(
            &Pose {
                locals: b.locals.clone(),
            },
            t,
        );
        (pose.locals, a.shift.lerp(b.shift, t))
    }

    /// The least one scale that puts every point of `points` inside the box grown by
    /// [`OUTSIDE_OK_M`], about `about`: the fit with it (never larger than the fit itself) and
    /// the scale.
    pub fn fitted(fit: Mat4, points: &[Vec3], size: Vec3, about: Vec3) -> (Mat4, f32) {
        let allowed = size * 0.5 + Vec3::splat(OUTSIDE_OK_M);
        let mut k = 1.0f32;
        for p in points.iter().filter(|p| p.is_finite()) {
            let far = (p - about).abs();
            let need = |v: f32, a: f32| if v > a && v > 1e-6 { a / v } else { 1.0 };
            k = k
                .min(need(far.x, allowed.x))
                .min(need(far.y, allowed.y))
                .min(need(far.z, allowed.z));
        }
        let about = Mat4::from_translation(about)
            * Mat4::from_scale(Vec3::splat(k))
            * Mat4::from_translation(-about);
        (about * fit, k)
    }

    /// The least shift that brings every point of `points` that is out of the box of `size`
    /// on one side, with room on the other, into it; a body out on both sides of an axis is
    /// centred on it. Zero where everything is inside.
    pub fn settle(points: &[Vec3], size: Vec3) -> Vec3 {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for p in points.iter().filter(|p| p.is_finite()) {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        if !(lo.is_finite() && hi.is_finite()) {
            return Vec3::ZERO;
        }
        let (lo, hi, half) = (lo.to_array(), hi.to_array(), (size * 0.5).to_array());
        let mut out = [0.0f32; 3];
        for k in 0..3 {
            let (Some(l), Some(h), Some(a), Some(slot)) =
                (lo.get(k), hi.get(k), half.get(k), out.get_mut(k))
            else {
                continue;
            };
            *slot = if *l < -*a && *h <= *a {
                -*a - *l
            } else if *h > *a && *l >= -*a {
                *a - *h
            } else if *h > *a && *l < -*a {
                -0.5 * (l + h)
            } else {
                0.0
            };
        }
        Vec3::from_array(out)
    }

    /// A body that lies still, in the frame of the box (standing on its feet in it, the sky
    /// on -Z): the arms come in from the rest pose's spread to lie beside it, the feet turn
    /// out, the head turns a little to one side. `prone` lays the arms wider beside the body,
    /// the toes on the ground and the face turned to a side (the sky is on +Z then).
    fn rest_pose(skeleton: &Skeleton, rest: &[Trs], prone: bool, id: EntityId) -> Vec<Trs> {
        let mut p = Poseur::new(skeleton, rest.to_vec());
        for side in [1.0f32, -1.0] {
            let Some(chain) = p.arm(side) else {
                continue;
            };
            let (l1, l2) = p.lengths(chain);
            let at = p.at(chain[0]).unwrap_or(Vec3::ZERO);
            let (out, bent) = (0.03 * draw(id, 1), 0.06 * draw(id, 2));
            let (towards_elbow, towards_hand, pole) = if prone {
                (
                    Vec3::new(side * (0.16 + out), -0.98, -0.12),
                    Vec3::new(side * (0.08 + bent), -0.99, -0.06),
                    Vec3::new(side, 0.0, -0.3),
                )
            } else {
                (
                    Vec3::new(side * (0.12 + out), -0.96, 0.2),
                    Vec3::new(side * (0.05 + bent), -1.0, -0.02),
                    Vec3::new(side, 0.0, 0.6),
                )
            };
            let elbow = at + towards_elbow.normalize_or_zero() * l1;
            let hand = elbow + towards_hand.normalize_or_zero() * l2;
            p.solve(chain, pole, hand);
            p.fingers_along(chain, side);
        }
        legs(skeleton, &mut p, prone, id);
        head(&mut p, prone, id);
        if prone && let Some(spine) = spine(skeleton) {
            p.curl(&spine, 2.0);
        }
        p.locals
    }

    /// The knees give: the pelvis drops and goes back a little, the feet stay where they were
    /// and the trunk curls forward over them. A body that lay prone sinks from its elbows
    /// towards the ground instead.
    fn gives(skeleton: &Skeleton, start: &[Trs], tipped: bool) -> Vec<Trs> {
        let mut p = Poseur::new(skeleton, start.to_vec());
        if tipped {
            if let Some(spine) = spine(skeleton) {
                p.curl(&spine, -10.0);
            }
            if let Some(hips) = skeleton.node(skeleton.roles.hips)
                && let Some(at) = p.at(hips)
                && at.y < 0.3
            {
                p.move_to(hips, at - Vec3::new(0.0, 0.5 * at.y, 0.0));
            }
            return p.locals;
        }
        p.drop_pelvis(0.3, 0.05);
        if let Some(spine) = spine(skeleton) {
            p.curl(&spine, -14.0);
        }
        if let Some(neck) = neck(skeleton) {
            p.curl(&neck, 14.0);
        }
        p.locals
    }

    /// The trunk is on its way to the heading: the body straightens over its legs as the box
    /// tips, a little curled, and the arms swing out and back behind it.
    fn on_its_way(skeleton: &Skeleton, start: &[Trs], id: EntityId) -> Vec<Trs> {
        let mut p = Poseur::new(skeleton, start.to_vec());
        p.drop_pelvis(0.1, 0.0);
        if let Some(spine) = spine(skeleton) {
            p.curl(&spine, -18.0);
        }
        for side in [1.0f32, -1.0] {
            if let Some(chain) = p.arm(side) {
                let turn = Quat::from_rotation_x((-(20.0 + draw(id, 3) * 8.0)).to_radians())
                    * Quat::from_rotation_z((side * (30.0 + draw(id, 4) * 8.0)).to_radians());
                p.turn(chain[0], turn);
            }
        }
        p.locals
    }

    /// No room anywhere: the body sinks together where it stands, into a huddle over its
    /// feet: the knees drawn up to the chest, the trunk curled over them, the head hanging,
    /// the forearms across the shins. Written for a man of [`MAN_LEG_M`] legs, and made to
    /// the body's own by the share of its leg.
    pub fn huddle(skeleton: &Skeleton, rest: &[Trs], id: EntityId) -> Vec<Trs> {
        let mut p = Poseur::new(skeleton, rest.to_vec());
        let unit = p.leg() / MAN_LEG_M;
        if let Some(hips) = skeleton.node(skeleton.roles.hips) {
            p.move_to(hips, Vec3::new(0.0, 0.16, -0.06) * unit);
        }
        for (leg, side) in skeleton.roles.legs.iter().zip([1.0f32, -1.0]) {
            let chain = p.leg_chain(leg);
            let (Some(hip), Some(knee), Some(foot)) = (chain[0], chain[1], chain[2]) else {
                continue;
            };
            p.solve(
                [hip, knee, foot],
                Vec3::new(0.0, 1.0, -0.3),
                Vec3::new(side * 0.14, 0.13, -0.03) * unit,
            );
            p.turn(
                foot,
                Quat::from_rotation_x((50.0 + draw(id, 5) * 10.0).to_radians()),
            );
        }
        if let Some(all) = spine(skeleton)
            && let Some(half) = all.len().checked_div(2)
            && let (Some(lower), Some(upper)) = (all.get(..half), all.get(half..))
        {
            p.curl(lower, -10.0);
            p.curl(upper, 8.0);
        }
        if let Some(neck) = neck(skeleton) {
            p.curl(&neck, -30.0);
        }
        if let Some(head) = skeleton.node(skeleton.roles.head) {
            p.turn(
                head,
                Quat::from_rotation_x((-15.0 + draw(id, 6) * 6.0).to_radians())
                    * Quat::from_rotation_y((draw(id, 7) * 12.0).to_radians()),
            );
        }
        for side in [1.0f32, -1.0] {
            if let Some(chain) = p.arm(side) {
                let (l1, l2) = p.lengths(chain);
                let at = p.at(chain[0]).unwrap_or(Vec3::ZERO);
                let elbow = at + Vec3::new(side * 0.18 * l1, -0.95 * l1, -0.25 * l1);
                let hand = elbow + Vec3::new(-side * 0.25 * l1, 0.28 * l2, -0.6 * l2);
                p.solve(chain, Vec3::new(side * 0.3, 0.0, 1.0), hand);
                p.fingers_along(chain, side);
            }
        }
        p.locals
    }

    /// The legs of a body at rest: a little apart, the knees up (on its back) or towards the
    /// body's back (face down), each leg turned out by its own share; face down, the toes to
    /// the ground.
    fn legs(skeleton: &Skeleton, p: &mut Poseur<'_>, prone: bool, id: EntityId) {
        for (leg, side) in skeleton.roles.legs.iter().zip([1.0f32, -1.0]) {
            let chain = p.leg_chain(leg);
            let (Some(hip), Some(knee), Some(foot)) = (chain[0], chain[1], chain[2]) else {
                continue;
            };
            let Some(was) = p.at(foot) else {
                continue;
            };
            let ankle = Vec3::new(was.x + side * 0.04, was.y, was.z);
            let pole = if prone { Vec3::Z } else { Vec3::NEG_Z };
            p.solve([hip, knee, foot], pole, ankle);
            // On its back the feet fall outwards, away from each other; face down the toes come
            // in and the heels out, which is the other way round for the body, so the leg turns
            // the other way in its own frame (the box's left is the body's right then). Measured
            // by `the_feet_of_a_body_at_rest_point_the_way_a_lying_body_s_do`.
            let (out, way) = if prone {
                (
                    (45.0 + draw(id, 8 + u32::from(side < 0.0)) * 15.0) * 0.4,
                    1.0,
                )
            } else {
                (45.0 + draw(id, 8 + u32::from(side < 0.0)) * 15.0, -1.0)
            };
            p.turn(knee, Quat::from_rotation_y((way * side * out).to_radians()));
            // The foot lets go at the ankle: face down, the toes to the ground; on its back, the
            // toes fall away from the body towards the ground they point at, each foot by its
            // own share, so that it does not stand on its toes in the air.
            let slack = draw(id, 10) * 10.0;
            p.turn(
                foot,
                Quat::from_rotation_x(
                    (if prone { -(70.0 + slack) } else { 18.0 + slack }).to_radians(),
                ),
            );
        }
    }

    /// The head at rest: turned to one side, a little extended on its back or tucked face down.
    fn head(p: &mut Poseur<'_>, prone: bool, id: EntityId) {
        let side = if draw(id, 11) < 0.0 { -1.0 } else { 1.0 };
        let turn = if prone {
            Quat::from_rotation_y((side * (65.0 + draw(id, 12) * 10.0)).to_radians())
                * Quat::from_rotation_x(-8.0f32.to_radians())
        } else {
            Quat::from_rotation_y((side * (18.0 + draw(id, 12) * 12.0)).to_radians())
                * Quat::from_rotation_x(8.0f32.to_radians())
        };
        p.turn_role(p.skeleton.roles.head, turn);
    }

    /// The joints of the spine, from the pelvis up (each its node's joint), and of the neck.
    fn spine(skeleton: &Skeleton) -> Option<Vec<usize>> {
        let mut joints = skeleton.chain_under(skeleton.roles.hips?, skeleton.roles.chest?);
        joints.reverse();
        Some(joints)
    }

    fn neck(skeleton: &Skeleton) -> Option<Vec<usize>> {
        let mut joints = skeleton.chain_under(skeleton.roles.chest?, skeleton.roles.head?);
        joints.push(skeleton.roles.head?);
        Some(joints)
    }

    /// Poses a body a joint at a time, keeping its model-space matrices in step with every
    /// turn, so the next is taken from where the last left it.
    struct Poseur<'a> {
        skeleton: &'a Skeleton,
        locals: Vec<Trs>,
        globals: Vec<Mat4>,
    }

    impl<'a> Poseur<'a> {
        fn new(skeleton: &'a Skeleton, locals: Vec<Trs>) -> Self {
            let globals = skeleton.rig.space(&locals);
            Poseur {
                skeleton,
                locals,
                globals,
            }
        }

        fn at(&self, node: usize) -> Option<Vec3> {
            self.globals
                .get(node)
                .map(|m| m.transform_point3(Vec3::ZERO))
        }

        fn refresh(&mut self) {
            self.globals = self.skeleton.rig.space(&self.locals);
        }

        /// Turns the node, and what is under it, about its own place.
        fn turn(&mut self, node: usize, turn: Quat) -> bool {
            let Some(at) = self.at(node) else {
                return false;
            };
            self.turn_about(node, at, turn)
        }

        /// Turns a joint by its role, about its own place.
        fn turn_role(&mut self, joint: Option<usize>, turn: Quat) -> bool {
            match self.skeleton.node(joint) {
                Some(node) => self.turn(node, turn),
                None => false,
            }
        }

        fn turn_about(&mut self, node: usize, pivot: Vec3, turn: Quat) -> bool {
            let ok = rotate_node(
                &self.skeleton.rig,
                &mut self.locals,
                &self.globals,
                node,
                pivot,
                turn,
            );
            if ok {
                self.refresh();
            }
            ok
        }

        /// Puts the node at `at` in model space, keeping how it is turned.
        fn move_to(&mut self, node: usize, at: Vec3) -> bool {
            let (Some(was), Some(local)) = (self.at(node), self.locals.get(node).copied()) else {
                return false;
            };
            let parent = self
                .skeleton
                .rig
                .parents
                .get(node)
                .copied()
                .flatten()
                .and_then(|p| self.globals.get(p).copied())
                .unwrap_or(Mat4::IDENTITY);
            let m =
                Mat4::from_translation(at - was) * parent * crate::keyframes::trs_matrix(&local);
            let Some(slot) = self.locals.get_mut(node) else {
                return false;
            };
            *slot = matrix_to_trs(m);
            self.refresh();
            true
        }

        /// Bends the chain `chain` (root, middle, end) so that its end is at `target`, its
        /// middle towards `pole`.
        fn solve(&mut self, chain: [usize; 3], pole: Vec3, target: Vec3) {
            self.skeleton.plant_leg_by(
                chain,
                Vec3::ZERO,
                pole,
                target,
                &mut self.locals,
                &self.globals,
            );
            self.refresh();
        }

        /// Turns the hand at the end of `chain` (`side` 1 right, -1 left) so that its middle
        /// finger lies along its forearm, as a hand at rest does, whatever way the stance had
        /// it: the hand keeps the turn it was given while the arm was bent to its place.
        fn fingers_along(&mut self, chain: [usize; 3], side: f32) -> bool {
            let suffix = if side < 0.0 { "l" } else { "r" };
            let rest = self.skeleton.rig.rest_space();
            let wrist_rest = matrix(&rest, chain[2]);
            let tip = self
                .skeleton
                .joint(&format!("middle_03_{suffix}"))
                .and_then(|j| self.skeleton.node(Some(j)))
                .map(|node| {
                    matrix(&rest, node).transform_point3(Vec3::ZERO)
                        - wrist_rest.transform_point3(Vec3::ZERO)
                })
                .map(|tip| wrist_rest.inverse().transform_vector3(tip));
            let (Some(wrist), Some(elbow), Some(tip)) = (self.at(chain[2]), self.at(chain[1]), tip)
            else {
                return false;
            };
            let fingers = matrix(&self.globals, chain[2])
                .transform_vector3(tip)
                .normalize_or_zero();
            let forearm = (wrist - elbow).normalize_or_zero();
            if !(fingers.is_finite() && forearm.is_finite())
                || fingers.length_squared() < 1e-6
                || forearm.length_squared() < 1e-6
            {
                return false;
            }
            self.turn(chain[2], Quat::from_rotation_arc(fingers, forearm))
        }

        /// Curls each joint of `joints` by its share of `deg` about the body's right
        /// (negative: forward).
        fn curl(&mut self, joints: &[usize], each_of: f32) {
            let Some(n) = joints.len().checked_sub(0).filter(|n| *n > 0) else {
                return;
            };
            for &joint in joints {
                if let Some(node) = self.skeleton.node(Some(joint)) {
                    self.turn(
                        node,
                        Quat::from_rotation_x((each_of / n as f32).to_radians()),
                    );
                }
            }
        }

        /// Drops the pelvis by `share` of the leg and `back` of it behind, the feet planted.
        fn drop_pelvis(&mut self, share: f32, back: f32) {
            let (Some(hips), Some(at)) = (
                self.skeleton.node(self.skeleton.roles.hips),
                self.skeleton
                    .node(self.skeleton.roles.hips)
                    .and_then(|n| self.at(n)),
            ) else {
                return;
            };
            let leg = self.leg();
            let planted: Vec<Vec3> = self
                .skeleton
                .roles
                .legs
                .iter()
                .filter_map(|leg| self.leg_chain(leg).get(2).copied())
                .flatten()
                .filter_map(|foot| self.at(foot))
                .collect();
            self.move_to(hips, at - Vec3::new(0.0, share * leg, back * leg));
            for (leg, planted) in self.skeleton.roles.legs.iter().zip(&planted) {
                let chain = self.leg_chain(leg);
                if let (Some(hip), Some(knee), Some(foot)) = (chain[0], chain[1], chain[2]) {
                    self.solve([hip, knee, foot], Vec3::NEG_Z, *planted);
                }
            }
        }

        /// The nodes of a leg: hip, knee, ankle.
        fn leg_chain(&self, leg: &crate::pose::Leg) -> [Option<usize>; 3] {
            [
                self.skeleton.node(Some(leg.hip)),
                self.skeleton.node(Some(leg.knee)),
                self.skeleton.node(Some(leg.foot)),
            ]
        }

        /// The nodes of an arm (`side` 1 right, -1 left): upper arm, forearm, hand, by name.
        fn arm(&self, side: f32) -> Option<[usize; 3]> {
            let suffix = if side < 0.0 { "l" } else { "r" };
            let named = |name: String| {
                self.skeleton
                    .joint(&name)
                    .and_then(|j| self.skeleton.node(Some(j)))
            };
            Some([
                named(format!("upperarm_{suffix}"))?,
                named(format!("lowerarm_{suffix}"))?,
                named(format!("hand_{suffix}"))?,
            ])
        }

        /// The lengths of a chain's two bones.
        fn lengths(&self, chain: [usize; 3]) -> (f32, f32) {
            let at = |n: usize| self.at(n).unwrap_or(Vec3::ZERO);
            (
                (at(chain[1]) - at(chain[0])).length().max(1e-3),
                (at(chain[2]) - at(chain[1])).length().max(1e-3),
            )
        }

        /// The length of the first leg.
        fn leg(&self) -> f32 {
            let Some(chain) = self
                .skeleton
                .roles
                .legs
                .first()
                .map(|leg| self.leg_chain(leg))
            else {
                return MAN_LEG_M;
            };
            let (Some(hip), Some(knee), Some(foot)) = (chain[0], chain[1], chain[2]) else {
                return MAN_LEG_M;
            };
            let (Some(a), Some(b), Some(c)) = (self.at(hip), self.at(knee), self.at(foot)) else {
                return MAN_LEG_M;
            };
            let length = (b - a).length() + (c - b).length();
            if length.is_finite() && length > 1e-3 {
                length
            } else {
                MAN_LEG_M
            }
        }
    }
}

/// The most bytes a clip's name has that a [`Fall`] can carry.
pub const CLIP_NAME_MAX: usize = 31;

/// The name of a clip of the pack, as the simulation chose it: short enough to travel in the
/// motion a host hands over without owning anything ([`BodyMotion`](crate::rig::BodyMotion)
/// is `Copy`). A name of more than [`CLIP_NAME_MAX`] bytes does not fit ([`ClipName::new`]
/// gives `None`), and the engine's own fall stands in for the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipName {
    bytes: [u8; CLIP_NAME_MAX],
    len: u8,
}

impl ClipName {
    /// The name, or `None` for one too long to carry.
    pub fn new(name: &str) -> Option<ClipName> {
        let mut bytes = [0u8; CLIP_NAME_MAX];
        if name.len() > CLIP_NAME_MAX {
            return None;
        }
        for (to, from) in bytes.iter_mut().zip(name.as_bytes()) {
            *to = *from;
        }
        Some(ClipName {
            bytes,
            len: name.len() as u8,
        })
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        self.bytes
            .get(..usize::from(self.len))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or("")
    }
}

/// A draw of the entity `id` for `salt`: -1 to 1, the integer hash of `gamecraft_math::noise`
/// at a lattice node, so the same body always falls the same and no random source is drawn
/// from.
fn draw(id: EntityId, salt: u32) -> f32 {
    let v = value2(id.0, f64::from(salt), 0.0);
    if v.is_finite() {
        (v as f32).clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// The breath and the small movement of a character down and alive over its fall's last key
/// ([`crate::downpose`]'s own, by the same clock): the ribcage turns so that the base of the
/// shoulder line rises [`crate::downpose::BREATH_RISE_M`] towards the sky, about the axis
/// across the spine and the sky (on its back the chest arches up, on a side the shoulder line
/// rises), and what [`crate::downpose::fidget`] names moves by its amount. `sky` is the
/// world's up in the coordinates the pose is in (the box's). `false` when nothing moved.
pub fn stirs(
    skeleton: &Skeleton,
    drawn: &mut StancePose,
    sky: Vec3,
    id: EntityId,
    time_s: f64,
) -> bool {
    let sky = if sky.is_finite() && sky.length_squared() > 1e-6 {
        sky.normalize()
    } else {
        return false;
    };
    let (Some(hips), Some(chest)) = (skeleton.roles.hips, skeleton.roles.chest) else {
        return false;
    };
    let Some(chest_node) = skeleton.node(Some(chest)) else {
        return false;
    };
    let mut locals = drawn.pose.locals.clone();
    let mut globals = skeleton.rig.space(&locals);
    let mut moved = false;
    let top = breath(time_s, crate::downpose::phase(id));
    let spine = skeleton.chain_under(hips, chest);
    let ribcage = spine
        .get(spine.len() / 2)
        .copied()
        .or(Some(chest))
        .and_then(|joint| skeleton.node(Some(joint)));
    if top > 0.0
        && let Some(ribcage) = ribcage
    {
        let pivot = origin(&globals, ribcage);
        let arm = origin(&globals, chest_node) - pivot;
        let scale = drawn.fit.transform_vector3(Vec3::Y).length();
        let axis = arm.cross(sky);
        if scale.is_finite() && scale > 1e-6 && arm.length() > 1e-3 && axis.length_squared() > 1e-8
        {
            // A turn about the axis carries the chest towards the sky (the cross of the arm
            // and the axis is the sky's way, or the opposite: the sign follows it).
            let along = axis.normalize().cross(arm.normalize()).dot(sky);
            let rise = (crate::downpose::BREATH_RISE_M / scale).min(0.5 * arm.length());
            let angle = (rise / arm.length()).clamp(-1.0, 1.0).pasin()
                * top
                * if along >= 0.0 { 1.0 } else { -1.0 };
            if angle != 0.0
                && rotate_node(
                    &skeleton.rig,
                    &mut locals,
                    &globals,
                    ribcage,
                    pivot,
                    Quat::from_axis_angle(axis.normalize(), angle),
                )
            {
                globals = skeleton.rig.space(&locals);
                moved = true;
            }
        }
    }
    let stir = crate::downpose::fidget(id, time_s);
    if stir.amount != 0.0 {
        use crate::downpose::Part;
        let movement = match stir.part {
            Part::Head => skeleton.node(skeleton.roles.head).map(|node| {
                let turn = stir.amount * crate::downpose::FIDGET_HEAD_DEG.to_radians();
                (
                    node,
                    origin(&globals, node),
                    Quat::from_rotation_y(turn) * Quat::from_rotation_x(turn / 3.0),
                )
            }),
            Part::HandLeft | Part::HandRight => {
                let side = if stir.part == Part::HandLeft {
                    "l"
                } else {
                    "r"
                };
                skeleton
                    .joint(&format!("hand_{side}"))
                    .and_then(|j| skeleton.node(Some(j)))
                    .and_then(|hand| skeleton.rig.parents.get(hand).copied().flatten())
                    .filter(|&forearm| forearm < globals.len())
                    .map(|forearm| {
                        (
                            forearm,
                            origin(&globals, forearm),
                            Quat::from_rotation_x(
                                stir.amount * crate::downpose::FIDGET_HAND_DEG.to_radians(),
                            ),
                        )
                    })
            }
            Part::None => None,
        };
        if let Some((node, pivot, turn)) = movement
            && rotate_node(&skeleton.rig, &mut locals, &globals, node, pivot, turn)
        {
            moved = true;
        }
    }
    if !moved {
        return false;
    }
    drawn.pose.locals = locals;
    true
}

/// How far the view of a body that falls rolls with it, degrees: the box's tilt about its own
/// length, as the line of its shoulders leans from the horizon; held to [`EYE_ROLL_MAX_DEG`]
/// while the body moves, and level once it rests (the view is free then). Positive rolls the
/// body's right ear down.
pub fn eye_roll_deg(fall: &Fall) -> f32 {
    if fall.resting {
        return 0.0;
    }
    let across = fall.turn * Vec3::X;
    let roll = (-across.y).clamp(-1.0, 1.0).pasin().to_degrees();
    if roll.is_finite() {
        roll.clamp(-EYE_ROLL_MAX_DEG, EYE_ROLL_MAX_DEG)
    } else {
        0.0
    }
}

/// The eye of a fallen body on the free side of a wall. `eye` is where the simulation has it
/// (on the box's axis, at the height of its head end). `clear` says of a way out of the box,
/// in world metres from the box's middle, how much room there is before what is solid
/// (`None`: nothing known). When one side of the body has more room than the other the eye
/// moves from the axis towards it, by as far as the box is thick and no further than the room
/// there: a box end by a wall keeps the eye off the wall.
pub fn eye_off_the_wall(fall: &Fall, eye: Vec3, clear: &dyn Fn(Vec3) -> Option<f32>) -> Vec3 {
    let across = fall.turn * Vec3::X;
    let half = 0.5 * fall.size.x;
    let (right, left) = (clear(across * half), clear(-across * half));
    let (way, room) = match (right, left) {
        (Some(r), Some(l)) if (r - l).abs() < 1e-3 => return eye,
        (Some(r), Some(l)) => {
            if r > l {
                (across, r)
            } else {
                (-across, l)
            }
        }
        (Some(r), None) => (across, r),
        (None, Some(l)) => (-across, l),
        (None, None) => return eye,
    };
    if !(way.is_finite() && room.is_finite()) {
        return eye;
    }
    let step = (0.5 * fall.size.z).min(room.max(0.0));
    eye + way.normalize_or_zero() * step
}

/// [`eye_off_the_wall`] for a host, in world metres with the ray the engine casts
/// ([`crate::obstruct::solid_cast`]): `eye` is where the simulation has the eye, `cast` finds
/// what is solid from a point along a way up to a reach and says how far it is. The eye on the
/// free side of the box, as the function above; the eye as it was for a box without a side to
/// go to.
pub fn eye_off_the_wall_in(
    fall: &Fall,
    eye: [f64; 3],
    cast: &dyn Fn([f64; 3], [f64; 3], f64) -> Option<f64>,
) -> [f64; 3] {
    let reach = 2.0;
    let clear = |way: Vec3| -> Option<f32> {
        // A ray that finds nothing within its reach has that much room: more than any wall.
        Some(
            cast(
                eye,
                [f64::from(way.x), f64::from(way.y), f64::from(way.z)],
                reach,
            )
            .unwrap_or(reach) as f32,
        )
    };
    let moved = eye_off_the_wall(
        fall,
        Vec3::new(eye[0] as f32, eye[1] as f32, eye[2] as f32),
        &clear,
    );
    [f64::from(moved.x), f64::from(moved.y), f64::from(moved.z)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyframes::{Channel, Interpolation, Path, Rig};
    use crate::pose::{Joint, Leg, Limits, POSE_STAND, Roles, StanceClips};
    use gamecraft_project::canonical::{JOINTS, REST};

    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() <= 2.0e-3, "{what}: {a} against {b}");
    }

    /// The mannequin's skeleton, on the canonical joints at their rest places: 1.8 m tall,
    /// the feet at the origin, facing -Z.
    fn mannequin() -> Skeleton {
        let mut rest = Vec::new();
        let mut parents = Vec::new();
        for (i, &(_, parent)) in JOINTS.iter().enumerate() {
            let own = REST[i].map(|v| v as f32);
            let above = parent.map_or([0.0; 3], |p| REST[p].map(|v| v as f32));
            rest.push(Trs {
                translation: [own[0] - above[0], own[1] - above[1], own[2] - above[2]],
                ..Trs::IDENTITY
            });
            parents.push(parent);
        }
        let rig = Rig { rest, parents };
        let space = rig.rest_space();
        let joints: Vec<Joint> = (1..JOINTS.len())
            .map(|node| Joint {
                node,
                name: JOINTS[node].0.to_string(),
                inverse_bind: space[node].inverse(),
            })
            .collect();
        let joint = |name: &str| gamecraft_project::canonical::index_of(name).map(|i| i - 1);
        let skeleton = Skeleton {
            rig,
            joints,
            roles: Roles {
                hips: joint("pelvis"),
                chest: joint("neck_01"),
                head: joint("head"),
                eye: joint("eyes"),
                legs: vec![
                    Leg {
                        hip: joint("thigh_l").unwrap(),
                        knee: joint("calf_l").unwrap(),
                        foot: joint("foot_l").unwrap(),
                    },
                    Leg {
                        hip: joint("thigh_r").unwrap(),
                        knee: joint("calf_r").unwrap(),
                        foot: joint("foot_r").unwrap(),
                    },
                ],
            },
            head_centre: Vec3::new(0.0, 1.686, -0.046),
            head_radius: 0.114,
            limits: Limits::default(),
        };
        skeleton.check().expect("a sound skeleton");
        skeleton
    }

    fn stance_of(skeleton: &Skeleton, locals: &[Trs]) -> StanceClips {
        let clip = Clip {
            name: POSE_STAND.to_string(),
            duration: 0.0,
            channels: locals
                .iter()
                .enumerate()
                .flat_map(|(node, trs)| {
                    [
                        (Path::Translation, trs.translation.to_vec()),
                        (Path::Rotation, trs.rotation.to_vec()),
                    ]
                    .map(move |(path, values)| Channel {
                        node,
                        path,
                        interpolation: Interpolation::Linear,
                        times: vec![0.0],
                        values,
                    })
                })
                .collect(),
        };
        StanceClips::from_clips(&skeleton.rig, &[clip], &[])
    }

    fn fall(head_deg: f32, lies: LiesOn) -> Fall {
        Fall {
            began_prone: false,
            began_in: [0.6, 1.8, gamecraft_sim::collapse::CORPSE_THICKNESS_M],
            clip: None,
            since_tick: 10,
            down_s: 0.9,
            own: true,
            slump: false,
            head_deg,
            lies,
            resting: false,
            centre: Vec3::new(0.0, 0.125, 0.9),
            turn: Quat::IDENTITY,
            size: Vec3::new(0.6, 1.8, 0.25),
        }
    }

    /// The start of the tests' `fall()`: a body 1.8 m tall that stood, from its own record.
    fn standing() -> Start {
        Start::of(&fall(180.0, LiesOn::Supine))
    }

    /// Where the canonical joints are for the engine's own fall at `share`, and how far the
    /// furthest is out of the box.
    fn own_joints(
        skeleton: &Skeleton,
        fall: &Fall,
        start: &Start,
        id: EntityId,
        share: f32,
    ) -> (Vec<Vec3>, f32, String) {
        let stance = stance_of(skeleton, &skeleton.rig.rest);
        let from = skeleton.stance(&stance, &crate::pose::Motion::default());
        let time = fall.since_s() + f64::from(share * fall.down_s);
        let placed = of_own(skeleton, fall, &from, start, id, time).expect("a posed fall");
        let points = joints_in(
            skeleton,
            &skeleton.rig.space(&placed.pose.locals),
            placed.fit,
        );
        let out = outside(&points, fall.size);
        let worst = canonical(skeleton)
            .iter()
            .zip(&points)
            .map(|(&(joint, _), p)| {
                let o = (p.abs() - fall.size * 0.5).max(Vec3::ZERO).max_element();
                (o, format!("{} at {p}", skeleton.joints[joint].name))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map_or_else(|| "none".to_string(), |w| w.1);
        let high = canonical(skeleton)
            .iter()
            .zip(&points)
            .max_by(|a, b| a.1.z.total_cmp(&b.1.z))
            .map_or(String::new(), |(&(joint, _), p)| {
                format!("; highest z: {} at {p}", skeleton.joints[joint].name)
            });
        let worst = format!(
            "{worst}{high}; settles by {:?}",
            own::settle(&points, fall.size)
        );
        (points, out, worst)
    }

    /// The own fall's oracle: every joint inside the box and [`OUTSIDE_OK_M`] of it.
    fn inside(skeleton: &Skeleton, fall: &Fall, start: &Start, id: EntityId, share: f32) {
        let (points, out, worst) = own_joints(skeleton, fall, start, id, share);
        assert!(out <= OUTSIDE_OK_M, "{id:?} at {share}: {worst}");
        assert!(points.iter().all(|p| p.is_finite()), "finite at {share}");
    }

    /// Where the toes point, at rest: the sideways component from the ankle to the ball of the
    /// foot, in metres along the box's x (the body's left is +x), per foot: `(along x, along
    /// y)` of the ball from the ankle. `(0, 0)` for a skeleton without that foot's joints.
    fn toes_point(
        skeleton: &Skeleton,
        fall: &Fall,
        start: &Start,
        id: EntityId,
    ) -> [(f32, f32); 2] {
        let stance = stance_of(skeleton, &skeleton.rig.rest);
        let from = skeleton.stance(&stance, &crate::pose::Motion::default());
        let time = fall.since_s() + f64::from(fall.down_s);
        let placed = of_own(skeleton, fall, &from, start, id, time).expect("a posed fall");
        let globals = skeleton.rig.space(&placed.pose.locals);
        let points = joints_in(skeleton, &globals, placed.fit);
        let names = canonical(skeleton);
        let of = |name: &str| {
            skeleton
                .joint(name)
                .and_then(|j| names.iter().position(|&(c, _)| c == j))
                .and_then(|at| points.get(at).copied())
        };
        let mut out = [(0.0f32, 0.0f32); 2];
        for (k, (foot, ball)) in [("foot_l", "ball_l"), ("foot_r", "ball_r")]
            .into_iter()
            .enumerate()
        {
            if let (Some(ankle), Some(toe)) = (of(foot), of(ball)) {
                out[k] = (toe.x - ankle.x, toe.y - ankle.y);
            }
        }
        out
    }

    /// The box of a fall at a moment between two ticks, from where the body lies then
    /// ([`Fall::at`]): the box the simulation lays for a record is the record's own box, turned
    /// and placed as it was, for any turn and any place; a body without one keeps the record's.
    #[test]
    fn the_box_of_a_fall_at_a_moment_is_the_box_the_body_lies_in_then() {
        for head_deg in [0.0f32, 37.0, 90.0, 180.0, 290.0] {
            for lies in [LiesOn::Supine, LiesOn::Prone, LiesOn::Side] {
                let f = fall(head_deg, lies);
                let position = [3.0f64, 0.5, -2.0];
                // As the simulation lays it (`collapse.rs`): sole, up, front and size.
                let up = f.turn * Vec3::Y;
                let front = f.turn * Vec3::NEG_Z;
                let laid = gamecraft_sim::stance::Laid {
                    sole: (f.centre
                        - up * (0.5 * f.size.y)
                        - Vec3::from_array(position.map(|v| v as f32)))
                    .to_array()
                    .map(f64::from),
                    up: up.to_array().map(f64::from),
                    front: front.to_array().map(f64::from),
                    size: f.size.to_array().map(f64::from),
                };
                let at = f.at(position, Some(laid));
                near(
                    (at.centre - f.centre).length(),
                    0.0,
                    &format!("the middle of the box, {lies:?} head {head_deg}"),
                );
                near(
                    (at.turn * Vec3::Y - up).length(),
                    0.0,
                    "its +Y from sole to crown",
                );
                near(
                    (at.turn * Vec3::NEG_Z - front).length(),
                    0.0,
                    "its -Z out of the chest",
                );
                near(
                    (at.turn * Vec3::X - front.cross(up)).length(),
                    0.0,
                    "its +X across the body to its right",
                );
                assert_eq!(at.size, f.size, "the size");
                assert_eq!(
                    (at.clip, at.since_tick, at.down_s, at.own, at.resting),
                    (f.clip, f.since_tick, f.down_s, f.own, f.resting),
                    "the rest is the record's"
                );
                // A body that lies nowhere: the record's box.
                assert_eq!(f.at(position, None), f, "no box laid, the record's");
            }
        }
        // Half a tick on: the box is between.
        let f = fall(0.0, LiesOn::Supine);
        let a = f.at(
            [0.0; 3],
            Some(gamecraft_sim::stance::Laid {
                sole: [0.0; 3],
                up: [0.0, 0.0, 1.0],
                front: [0.0, 1.0, 0.0],
                size: [0.6, 1.8, 0.25],
            }),
        );
        let b = f.at(
            [1.0, 0.0, 0.0],
            Some(gamecraft_sim::stance::Laid {
                sole: [0.0; 3],
                up: [0.0, 0.0, 1.0],
                front: [0.0, 1.0, 0.0],
                size: [0.6, 1.8, 0.25],
            }),
        );
        near(a.centre.x, 0.0, "on the tick: at the origin");
        near(b.centre.x, 1.0, "on the next tick: a metre on");
    }

    /// On its back a body's feet fall outwards, away from each other; face down the toes come
    /// in and the heels out (`docs/design/death.md`, *Every fall ends in its own pose*). The
    /// sideways component from the ankle to the ball of each foot, measured, for both feet and
    /// for every way the head goes: positive outwards.
    #[test]
    fn the_feet_of_a_body_at_rest_point_the_way_a_lying_body_s_do() {
        let skeleton = mannequin();
        let mut bad = Vec::new();
        for head_deg in [0.0f32, 37.0, 90.0, 143.0, 180.0, 244.0, 290.0] {
            for (lies, wants_out) in [(LiesOn::Supine, true), (LiesOn::Prone, false)] {
                let fall = fall(head_deg, lies);
                let start = standing();
                let [(l, _), (r, _)] = toes_point(&skeleton, &fall, &start, EntityId(7));
                let left = if wants_out { l } else { -l };
                let right = if wants_out { -r } else { r };
                if !(left > 0.02 && right > 0.02) {
                    bad.push(format!(
                        "{lies:?}, head {head_deg}: the left foot's toes go {l:.3} and the \
                         right's {:.3} along x; they must point {}",
                        r,
                        if wants_out {
                            "out, away from each other"
                        } else {
                            "in, heels out"
                        }
                    ));
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("; "));
    }

    /// The length of every bone, joint to parent joint, in model metres: at rest in the file
    /// against at rest after the fall, for its own fall and the slump. A pose turns its joints
    /// and never moves one from its parent; the slump may scale the body by one factor, which
    /// is every bone the same share, and is taken out. Within a millimetre.
    #[test]
    fn every_bone_keeps_its_length_through_the_fall() {
        let skeleton = mannequin();
        let rest = skeleton.globals(&Pose {
            locals: skeleton.rig.rest.clone(),
        });
        // The nearest joint above each joint, through the nodes between.
        let joint_of_node: Vec<Option<usize>> = (0..skeleton.rig.parents.len())
            .map(|node| skeleton.joints.iter().position(|j| j.node == node))
            .collect();
        let parent_joint = |k: usize| -> Option<usize> {
            let mut node = skeleton
                .rig
                .parents
                .get(skeleton.joints[k].node)
                .copied()
                .flatten();
            while let Some(n) = node {
                if let Some(j) = joint_of_node.get(n).copied().flatten() {
                    return Some(j);
                }
                node = skeleton.rig.parents.get(n).copied().flatten();
            }
            None
        };
        let bones = |globals: &[Mat4]| -> Vec<(String, f32)> {
            (0..skeleton.joints.len())
                .filter_map(|k| {
                    let parent = parent_joint(k)?;
                    let a = globals.get(k)?;
                    let b = globals.get(parent)?;
                    Some((
                        skeleton.joints[k].name.clone(),
                        (a.transform_point3(Vec3::ZERO) - b.transform_point3(Vec3::ZERO)).length(),
                    ))
                })
                .collect()
        };
        let rest_bones = bones(&rest);
        assert!(
            rest_bones.len() > 50,
            "the mannequin's bones: {}",
            rest_bones.len()
        );
        let mut worst = (0.0f32, String::new());
        for head_deg in [0.0f32, 90.0, 180.0, 290.0] {
            for lies in [LiesOn::Supine, LiesOn::Prone, LiesOn::Side] {
                for slump in [false, true] {
                    let mut f = fall(head_deg, lies);
                    if slump {
                        f.slump = true;
                        f.size = Vec3::new(0.42, 0.9, 0.42);
                    }
                    let start = standing();
                    let id = EntityId(11);
                    let stance = stance_of(&skeleton, &skeleton.rig.rest);
                    let from = skeleton.stance(&stance, &crate::pose::Motion::default());
                    let time = f.since_s() + f64::from(f.down_s);
                    let placed =
                        of_own(&skeleton, &f, &from, &start, id, time).expect("a posed fall");
                    let now = bones(&skeleton.globals(&placed.pose));
                    // The slump's one factor: the hips' bone against its rest.
                    let factor = now
                        .iter()
                        .zip(&rest_bones)
                        .find(|(a, b)| a.0 == b.0 && a.0 == "pelvis")
                        .map_or(1.0, |(a, b)| if b.1 > 1e-6 { a.1 / b.1 } else { 1.0 });
                    for ((name, was), (name_now, is)) in rest_bones.iter().zip(&now) {
                        assert_eq!(name, name_now);
                        let apart = (is - was * factor).abs();
                        if apart > worst.0 {
                            worst = (
                                apart,
                                format!(
                                    "{name} at {lies:?} head {head_deg} slump {slump}: {is} against {was} × {factor}"
                                ),
                            );
                        }
                    }
                }
            }
        }
        assert!(
            worst.0 <= 0.001,
            "a bone changed length by more than a millimetre: {}",
            worst.1
        );
    }

    /// A clip of one second, from the rest pose to the body lying on its back with its hips
    /// at `hips` and its trunk along +Z.
    fn back_fall(skeleton: &Skeleton, hips: [f32; 3]) -> Clip {
        let rig = &skeleton.rig;
        let mut end = rig.rest.clone();
        let node = skeleton.node(skeleton.roles.hips).unwrap();
        end[node].translation = hips;
        end[node].rotation = Quat::from_rotation_x(core::f32::consts::FRAC_PI_2).to_array();
        // The rest pose's arms stand out from the body: brought in beside it, they lie on
        // the ground with it.
        for (name, sign) in [("upperarm_l", 1.0f32), ("upperarm_r", -1.0f32)] {
            if let Some(arm) = skeleton.node(skeleton.joint(name)) {
                end[arm].rotation = Quat::from_rotation_z(sign * 0.75).to_array();
            }
        }
        Clip {
            name: "fall_back".to_string(),
            duration: 1.0,
            channels: (0..rig.parents.len())
                .flat_map(|node| {
                    let (a, b) = (&rig.rest[node], &end[node]);
                    [
                        (Path::Translation, [a.translation, b.translation].concat()),
                        (Path::Rotation, [a.rotation, b.rotation].concat()),
                    ]
                    .map(|(path, values)| Channel {
                        node,
                        path,
                        interpolation: Interpolation::Linear,
                        times: vec![0.0, 1.0],
                        values,
                    })
                })
                .collect(),
        }
    }

    /// The simulation's end yaw, from the way the body faced: the head's way, turned by what
    /// it lies on.
    #[test]
    fn the_body_ends_facing_the_way_it_lies() {
        near(end_yaw(180.0, LiesOn::Supine), 0.0, "back, on its back");
        near(end_yaw(0.0, LiesOn::Prone), 0.0, "ahead, face down");
        near(
            end_yaw(90.0, LiesOn::Side),
            0.0,
            "to its left, on its side: the nearer way",
        );
        near(
            end_yaw(-90.0, LiesOn::Side),
            0.0,
            "to its right, on its side",
        );
        near(
            end_yaw(90.0, LiesOn::Supine),
            -90.0,
            "to its left, on its back",
        );
        near(
            end_yaw(-150.0, LiesOn::Prone),
            -150.0,
            "ahead-right, face down",
        );
    }

    /// The swing is the simulation's: about the sole, by the square of the share, lifted out
    /// of the ground.
    #[test]
    fn the_swing_is_the_simulation_s() {
        let start = standing();
        let f = fall(180.0, LiesOn::Supine);
        let at = |s: f32| f.swing(s, &start);
        let c0 = at(0.0).frame.transform_point3(Vec3::ZERO);
        near(
            c0.y,
            0.9,
            "upright, the middle of the box is half its height up",
        );
        near(c0.z, 0.0, "over the feet");
        let c1 = at(1.0).frame.transform_point3(Vec3::ZERO);
        near(c1.y, 0.125, "lying, the middle is half its thickness up");
        near(c1.z, 0.9, "and half its length behind the feet");
        let c = at(0.5).frame.transform_point3(Vec3::ZERO);
        let tilt = at(0.5).tilt.transform_vector3(Vec3::Y);
        near(
            tilt.y,
            22.5f32.to_radians().cos(),
            "a quarter of the turn at half the fall: eased",
        );
        assert!(c.y > c1.y && c.z > 0.0, "between");
        assert!(at(0.3).lift >= 0.0, "never under the ground");
        let left = fall(90.0, LiesOn::Supine).swing(0.5, &start);
        near(
            left.yaw.transform_vector3(Vec3::X).z.abs(),
            22.5f32.to_radians().sin(),
            "turned by the square of the share",
        );
        let prone = fall(0.0, LiesOn::Prone).swing(
            0.0,
            &Start {
                prone: true,
                ..start
            },
        );
        near(
            prone.frame.transform_vector3(Vec3::Y).y,
            0.0,
            "a prone body's box lies from the first tick",
        );
        // A slump neither tips nor turns: it sinks.
        let mut slump = fall(0.0, LiesOn::Side);
        slump.slump = true;
        slump.size = Vec3::new(0.42, 0.9, 0.42);
        let sunk = slump.swing(1.0, &start);
        near(
            sunk.frame.transform_point3(Vec3::ZERO).y,
            0.45,
            "sunk to half the height",
        );
    }

    #[test]
    fn a_hostile_record_is_made_safe_and_finite() {
        let bad = Fall {
            began_prone: false,
            began_in: [0.6, 1.8, gamecraft_sim::collapse::CORPSE_THICKNESS_M],
            clip: None,
            since_tick: 3,
            down_s: f32::NAN,
            own: false,
            slump: false,
            head_deg: f32::INFINITY,
            lies: LiesOn::Side,
            resting: false,
            centre: Vec3::NAN,
            turn: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            size: Vec3::new(-1.0, f32::INFINITY, 0.0),
        };
        let safe = bad.sane();
        assert!(safe.instance().is_finite(), "the box is a place");
        assert_eq!(safe.down_s, 1.0);
        assert_eq!(safe.head_deg, 0.0);
        assert_eq!(safe.turn, Quat::IDENTITY);
        assert!(safe.size.min_element() >= FALL_BOX_MIN_M as f32);
        near(
            safe.share(f64::NAN),
            1.0,
            "a time that is not a number is the end",
        );
        near(
            safe.share(3.0 * gamecraft_sim::DT),
            0.0,
            "the tick it went down in",
        );
        near(
            safe.share(3.0 * gamecraft_sim::DT + 0.5),
            0.5,
            "half a second of a one-second swing",
        );
        near(safe.share(1.0e9), 1.0, "long after");
    }

    /// The oracle: at rest, every joint of the engine's own fall is inside its box and
    /// [`OUTSIDE_OK_M`] of it, for every way the head goes and from every stance.
    #[test]
    fn the_engine_s_own_fall_ends_inside_its_box_for_every_heading_and_stance() {
        let skeleton = mannequin();
        for (head, lies) in [
            (180.0, LiesOn::Supine),
            (150.0, LiesOn::Supine),
            (120.0, LiesOn::Supine),
            (-120.0, LiesOn::Supine),
            (0.0, LiesOn::Prone),
            (30.0, LiesOn::Prone),
            (90.0, LiesOn::Supine),
            (-90.0, LiesOn::Supine),
        ] {
            let f = fall(head, lies);
            for id in [EntityId(1), EntityId(2), EntityId(3), EntityId(4096)] {
                let (_, out, worst) = own_joints(&skeleton, &f, &standing(), id, 1.0);
                assert!(out <= OUTSIDE_OK_M, "head {head}, {id:?}: {worst}");
            }
            // Straight back, the default body lies wholly inside its box.
            let (_, out, worst) = own_joints(
                &skeleton,
                &fall(180.0, LiesOn::Supine),
                &standing(),
                EntityId(1),
                1.0,
            );
            assert!(out <= 1.0e-3, "{worst}");
            // The fall is finite all the way down, and the body stays near its box.
            for share in [0.1, 0.34, 0.5, 0.68, 0.9] {
                let (points, out, worst) =
                    own_joints(&skeleton, &f, &standing(), EntityId(7), share);
                assert!(points.iter().all(|p| p.is_finite()), "finite at {share}");
                assert!(out < 0.6, "head {head} at {share}: {worst}");
            }
        }
    }

    #[test]
    fn the_engine_s_own_fall_starts_as_the_stance_drew_the_body() {
        let skeleton = mannequin();
        let stance = stance_of(&skeleton, &skeleton.rig.rest);
        let from = skeleton.stance(&stance, &crate::pose::Motion::default());
        let mut f = fall(180.0, LiesOn::Supine);
        // The record at the tick the body went down: its box standing over the feet.
        f.centre = f.swing(0.0, &standing()).frame.transform_point3(Vec3::ZERO);
        let time = f.since_s();
        let placed = of_own(&skeleton, &f, &from, &standing(), EntityId(9), time).expect("posed");
        // In the world: the box upright over the feet, the body where the stance had it.
        let world = f.instance() * placed.fit;
        // The stance drew the body with its own fit, at the entity's position.
        let stand = from.fit;
        for name in ["head", "hand_l", "foot_r", "pelvis"] {
            let node = skeleton.node(skeleton.joint(name)).unwrap();
            let a = world.transform_point3(origin(&skeleton.rig.space(&placed.pose.locals), node));
            let b = stand.transform_point3(origin(&skeleton.rig.space(&from.pose.locals), node));
            near(
                (a - b).length(),
                0.0,
                &format!(
                    "the first frame of the fall is the stance: {name}; {}",
                    own_joints(&skeleton, &f, &standing(), EntityId(9), 0.0).2
                ),
            );
        }
    }

    /// How the body stood is the record's to say. A host hands over the posture of a body that
    /// lies (`upright` 0): taken from that, every fall would begin as one of a body that lay
    /// prone, and a body that fell on its back would end with a leg a metre from its box.
    #[test]
    fn the_stance_a_fall_begins_in_is_the_record_s_and_not_the_posture_of_a_body_that_lies() {
        let skeleton = mannequin();
        let stance = stance_of(&skeleton, &skeleton.rig.rest);
        let lying = crate::pose::Motion {
            upright: 0.0,
            ..crate::pose::Motion::default()
        };
        let from_standing = skeleton.stance(&stance, &crate::pose::Motion::default());
        let from_lying = skeleton.stance(&stance, &lying);
        // What comes of the posture the host has now.
        let wrong = Start::new(&lying, 0.3);
        assert!(wrong.prone, "a body that lies reads as one that lay prone");
        // The record: a body that stood, 1.8 m tall in a box 0.25 m thick.
        let mut f = fall(180.0, LiesOn::Supine);
        f.centre = f.swing(0.0, &standing()).frame.transform_point3(Vec3::ZERO);
        let start = Start::of(&f);
        assert!(!start.prone, "it stood");
        near(start.box_()[1], 1.8, "its begin box is as tall as it stood");
        near(start.box_()[2], 0.25, "and a corpse's thickness");
        let time = f.since_s();
        let stood = crate::pose::Motion {
            upright: if start.prone { 0.2 } else { 1.0 },
            ..lying
        };
        let from = skeleton.stance(&stance, &stood.sane());
        let placed = of_own(&skeleton, &f, &from, &start, EntityId(9), time).expect("posed");
        let world = f.instance() * placed.fit;
        for name in ["head", "hand_l", "foot_r", "pelvis"] {
            let node = skeleton.node(skeleton.joint(name)).unwrap();
            let a = world.transform_point3(origin(&skeleton.rig.space(&placed.pose.locals), node));
            let b = from_standing.fit.transform_point3(origin(
                &skeleton.rig.space(&from_standing.pose.locals),
                node,
            ));
            near(
                (a - b).length(),
                0.0,
                &format!("the first frame is the standing stance: {name}"),
            );
        }
        // What comes of the posture the host has now: a fall that begins as one of a body that
        // lay prone, and so is not the picture of the body that stood.
        let node = skeleton.node(skeleton.joint("foot_r")).unwrap();
        let foot = world.transform_point3(origin(&skeleton.rig.space(&placed.pose.locals), node));
        let foot_wrong = f.instance()
            * (of_own(&skeleton, &f, &from_lying, &wrong, EntityId(9), time)
                .expect("posed")
                .fit
                * origin(&skeleton.rig.space(&from_lying.pose.locals), node).extend(1.0));
        let foot_wrong = foot_wrong.truncate();
        assert!(
            (foot_wrong - foot).length() > 0.3,
            "from the lying posture the foot would be elsewhere: {} against {foot}",
            foot_wrong
        );
        // At rest, every limb inside the box.
        inside(&skeleton, &f, &start, EntityId(9), 1.0);
    }

    /// A crouched body falls from its crouch, and one that lay prone ends flat inside its box.
    #[test]
    fn the_engine_s_own_fall_begins_from_the_stance_the_body_was_in() {
        let skeleton = mannequin();
        let mut crouch = skeleton.rig.rest.clone();
        let hips = skeleton.node(skeleton.roles.hips).unwrap();
        crouch[hips].translation = [0.0, 0.6, 0.0];
        let stance = stance_of(&skeleton, &crouch);
        let motion = crate::pose::Motion {
            upright: 0.55,
            ..crate::pose::Motion::default()
        };
        let from = skeleton.stance(&stance, &motion);
        let mut f = fall(180.0, LiesOn::Supine);
        let start = Start::new(&motion, 0.3);
        let standing_box = f.swing(0.0, &start).frame;
        f.centre = standing_box.transform_point3(Vec3::ZERO);
        f.turn = Quat::from_mat4(&standing_box);
        let placed = of_own(&skeleton, &f, &from, &start, EntityId(2), f.since_s()).expect("posed");
        let hips_at = (f.instance() * placed.fit)
            .transform_point3(origin(&skeleton.rig.space(&placed.pose.locals), hips));
        let hips_stance = from
            .fit
            .transform_point3(origin(&skeleton.rig.space(&from.pose.locals), hips));
        near(
            hips_at.y,
            hips_stance.y,
            "crouched at the start, where the stance drew it",
        );
        assert!(
            hips_stance.y < 0.4,
            "the stance has it crouched: {}",
            hips_stance.y
        );
        inside(&skeleton, &f, &start, EntityId(2), 1.0);

        // One that lay prone starts from where it lay, in the box that lies already. The
        // host hands the simulation's reach over: a prone body's eyes are 1.2 m ahead.
        let prone = crate::pose::Motion {
            upright: 0.2,
            reach_m: 1.2,
            ..crate::pose::Motion::default()
        };
        let mut lie = skeleton.rig.rest.clone();
        lie[hips].translation = [0.0, 0.1, -0.85];
        lie[hips].rotation = Quat::from_rotation_x(-core::f32::consts::FRAC_PI_2).to_array();
        let stance = stance_of(&skeleton, &lie);
        let from = skeleton.stance(&stance, &prone);
        let mut f = fall(0.0, LiesOn::Prone);
        let start = Start::new(&prone, 0.3);
        let lying_box = f.swing(0.0, &start).frame;
        f.centre = lying_box.transform_point3(Vec3::ZERO);
        f.turn = Quat::from_mat4(&lying_box);
        let placed = of_own(&skeleton, &f, &from, &start, EntityId(3), f.since_s()).expect("posed");
        let node = skeleton.node(skeleton.roles.head).unwrap();
        let a = (f.instance() * placed.fit)
            .transform_point3(origin(&skeleton.rig.space(&placed.pose.locals), node));
        let b = from
            .fit
            .transform_point3(origin(&skeleton.rig.space(&from.pose.locals), node));
        assert!(
            b.z < -0.8 && b.y < 0.5,
            "the stance has it lying ahead: {b}"
        );
        near(
            (a - b).length(),
            0.0,
            "a prone body starts where it lay, to the bit",
        );
        inside(&skeleton, &f, &start, EntityId(3), 1.0);
    }

    #[test]
    fn a_slump_ends_inside_its_low_box_and_is_never_made_larger() {
        let skeleton = mannequin();
        let mut f = fall(0.0, LiesOn::Side);
        f.slump = true;
        f.size = Vec3::new(0.42, 0.9, 0.42);
        f.down_s = 0.7;
        for id in [EntityId(1), EntityId(5), EntityId(99)] {
            let (points, out, worst) = own_joints(&skeleton, &f, &standing(), id, 1.0);
            assert!(
                out <= OUTSIDE_OK_M,
                "{id:?}: a slump ends in its box: {worst}"
            );
            assert!(
                points.iter().filter(|p| p.is_finite()).all(|p| p.y > -0.46),
                "above the ground"
            );
        }
    }

    #[test]
    fn every_body_falls_a_little_differently_but_always_the_same() {
        let skeleton = mannequin();
        let f = fall(180.0, LiesOn::Supine);
        let a = own_joints(&skeleton, &f, &standing(), EntityId(1), 1.0).0;
        let again = own_joints(&skeleton, &f, &standing(), EntityId(1), 1.0).0;
        assert_eq!(a, again, "the same body, the same fall");
        let b = own_joints(&skeleton, &f, &standing(), EntityId(2), 1.0).0;
        assert_ne!(a, b, "another body falls another way");
        let apart = a
            .iter()
            .zip(&b)
            .map(|(x, y)| (x - y).length())
            .fold(0.0f32, f32::max);
        assert!(apart > 0.01 && apart < 0.2, "small differences: {apart} m");
    }

    /// With a clip: the last key's own box is put exactly on the record's box, and the clip
    /// plays from the tick the body went down in.
    #[test]
    fn a_clip_s_last_key_lies_exactly_in_the_record_s_box() {
        let skeleton = mannequin();
        let rig = &skeleton.rig;
        // A clip that ends with the body lying on its back, head towards +Z: the hips on
        // the ground, the trunk along +Z.
        let clip = back_fall(&skeleton, [0.05, 0.12, 0.9]);
        let mut f = fall(180.0, LiesOn::Supine);
        f.own = false;
        // The simulation's box of a clip is the one measured round its last key.
        let measured = measure(
            &skeleton,
            &rig.space(&Pose::from_clip(rig, &clip, 1.0).locals),
            1.0,
        )
        .expect("measured");
        f.size = Vec3::from_array(measured.size);
        // The record's box somewhere else entirely: against a wall, turned, tipped.
        f.centre = Vec3::new(3.0, 0.15, -2.0);
        f.turn = Quat::from_rotation_y(0.7) * Quat::from_rotation_z(-0.2);
        f.resting = true;
        let time = f.since_s() + 10.0;
        let placed = of_clip(&skeleton, &f, &standing(), &clip, time, 1.0).expect("posed");
        let points = joints_in(&skeleton, &rig.space(&placed.pose.locals), placed.fit);
        near(
            outside(&points, f.size),
            0.0,
            "every joint inside the record's box",
        );
        assert!(placed.outside_m <= 1.0e-3);
        // The measured box of the last key is the record's box: its middle is the origin.
        let in_box = placed.fit * measured.frame;
        near(
            in_box.transform_point3(Vec3::ZERO).length(),
            0.0,
            "the middle of the body's box on the middle of the record's",
        );
        near(
            in_box.transform_vector3(Vec3::Y).normalize().dot(Vec3::Y),
            1.0,
            "sole to crown along the box",
        );
        // Held on its last key: long after, the same pose; before, the clip's first.
        let later = of_clip(&skeleton, &f, &standing(), &clip, time + 50.0, 1.0).expect("posed");
        assert_eq!(later.pose, placed.pose, "held on its last key");
        let first = of_clip(&skeleton, &f, &standing(), &clip, f.since_s(), 1.0).expect("posed");
        assert_eq!(
            first.pose.locals, rig.rest,
            "at the tick it went down, the clip's first key"
        );
        // A clip that is not finite is no clip to draw.
        let mut bad = clip.clone();
        bad.channels.first_mut().unwrap().values = vec![f32::NAN; 6];
        assert!(of_clip(&skeleton, &f, &standing(), &bad, time, 1.0).is_none());
        assert!(
            of_clip(&skeleton, &f, &standing(), &clip, f64::NAN, 1.0).is_some(),
            "a time that is not a number holds the last key"
        );
    }

    /// An undisturbed fall shows the clip as it was authored: the record's box being the
    /// swing, nothing of the clip is moved.
    #[test]
    fn an_undisturbed_fall_shows_the_clip_as_authored() {
        let skeleton = mannequin();
        let rig = &skeleton.rig;
        let clip = back_fall(&skeleton, [0.0, 0.12, 0.9]);
        let mut f = fall(180.0, LiesOn::Supine);
        f.own = false;
        f.down_s = 1.0;
        f.size = Vec3::from_array(
            measure(
                &skeleton,
                &rig.space(&Pose::from_clip(rig, &clip, 1.0).locals),
                1.0,
            )
            .expect("measured")
            .size,
        );
        let start = standing();
        let mut error = |share: f32| {
            let time = f.since_s() + f64::from(share * f.down_s);
            // The record's box is the swing of this fall at that moment.
            let swing = f.swing(share, &start);
            f.centre = swing.frame.transform_point3(Vec3::ZERO);
            f.turn = Quat::from_mat4(&swing.frame);
            let placed = of_clip(&skeleton, &f, &start, &clip, time, 1.0).expect("posed");
            let world = f.instance() * placed.fit;
            let globals = rig.space(&placed.pose.locals);
            let authored = rig.space(&Pose::from_clip(rig, &clip, f64::from(share)).locals);
            ["head", "hand_r", "foot_l"]
                .into_iter()
                .map(|name| {
                    let node = skeleton.node(skeleton.joint(name)).unwrap();
                    (world.transform_point3(origin(&globals, node)) - origin(&authored, node))
                        .length()
                })
                .fold(0.0f32, f32::max)
        };
        // At the first tick the clip is where the file has it, to the bit. The clip's last
        // key lies 1.5 degrees off flat, so the record's box, which is flat, straightens the
        // body by the end; that correction blends in with the share, and no faster.
        near(error(0.0), 0.0, "the first tick: the clip as authored");
        let end = error(1.0);
        assert!(
            end < 0.12,
            "a clip that lies nearly flat is hardly moved: {end}"
        );
        for share in [0.25f32, 0.5, 0.75] {
            let err = error(share);
            assert!(
                err <= share * end + 0.015,
                "at {share}: {err} m, more than the share {share} of {end}"
            );
        }
    }

    /// The last row of `m`, as bits: what the renderer sees of it.
    fn last_row(m: &Mat4) -> [f32; 4] {
        [m.x_axis.w, m.y_axis.w, m.z_axis.w, m.w_axis.w]
    }

    /// The fit of a clip, for a fall whose head goes `head_deg` and that lies on `lies`, for
    /// a body that stood `height_m` tall with `radius_m`, at the tick `tick` of its fall.
    fn clip_fit(
        skeleton: &Skeleton,
        clip: &Clip,
        head_deg: f32,
        lies: LiesOn,
        height_m: f32,
        radius_m: f32,
        tick: u64,
    ) -> Option<Mat4> {
        let mut f = fall(head_deg, lies);
        f.own = false;
        f.down_s = 1.0;
        f.size = Vec3::from_array(
            measure(
                skeleton,
                &skeleton
                    .rig
                    .space(&Pose::from_clip(&skeleton.rig, clip, 1.0).locals),
                1.0,
            )?
            .size,
        );
        let start = Start {
            height_m,
            thick_m: 0.25,
            radius_m,
            prone: false,
        };
        let time = f.since_s() + (tick as f64) * gamecraft_sim::DT;
        of_clip(skeleton, &f, &start, clip, time, 1.0).map(|placed| placed.fit)
    }

    /// The fit of a clip is affine to the bit at every tick of every fall: its last row is
    /// exactly 0, 0, 0, 1, as the renderer wants an instance matrix. Until 2026-12-30 the
    /// frame's general f32 inverse left 1.0000001 there on some ticks (the sweep below found
    /// it first at the seventh tick of a body falling ahead, on its side), and the renderer's
    /// assertion on a matrix that is not affine ended the window.
    #[test]
    fn the_fit_of_a_clip_is_affine_to_the_bit() {
        let skeleton = mannequin();
        let clip = back_fall(&skeleton, [0.05, 0.12, 0.9]);
        // The numbers the sweep found, kept.
        let fit = clip_fit(&skeleton, &clip, 0.0, LiesOn::Side, 1.8, 0.3, 7).expect("posed");
        assert_eq!(last_row(&fit), [0.0, 0.0, 0.0, 1.0], "affine to the bit");
        // The sweep: 24 headings, three sides, two bodies, 61 ticks, every fit affine and finite.
        let mut count = 0;
        for head_deg in (0..360).step_by(15) {
            for lies in [LiesOn::Side, LiesOn::Supine, LiesOn::Prone] {
                for (height_m, radius_m) in [(1.8f32, 0.3f32), (1.65, 0.25)] {
                    for tick in 0..=60u64 {
                        let Some(fit) = clip_fit(
                            &skeleton,
                            &clip,
                            head_deg as f32,
                            lies,
                            height_m,
                            radius_m,
                            tick,
                        ) else {
                            continue;
                        };
                        assert!(
                            fit.is_finite() && last_row(&fit) == [0.0, 0.0, 0.0, 1.0],
                            "head {head_deg}, {lies:?}, {height_m} m of radius {radius_m}, tick \
                             {tick}: {:?}",
                            last_row(&fit)
                        );
                        count += 1;
                    }
                }
            }
        }
        assert_eq!(count, 24 * 3 * 2 * 61, "every fit was posed");
    }

    #[test]
    fn the_eye_rolls_with_the_box_but_only_so_far_and_free_at_rest() {
        let mut f = fall(90.0, LiesOn::Side);
        f.turn = Quat::from_rotation_z(-core::f32::consts::FRAC_PI_2);
        near(
            eye_roll_deg(&f),
            30.0,
            "the right ear down, held to thirty degrees",
        );
        f.turn = Quat::from_rotation_z(core::f32::consts::FRAC_PI_2);
        near(eye_roll_deg(&f), -30.0, "the left ear down: the other way");
        f.turn = Quat::from_rotation_z(-0.2);
        near(
            eye_roll_deg(&f),
            0.2f32.to_degrees(),
            "a small roll is the body's own",
        );
        f.resting = true;
        near(eye_roll_deg(&f), 0.0, "free once it rests");
    }

    #[test]
    fn the_eye_keeps_off_a_wall_beside_the_body() {
        let f = fall(180.0, LiesOn::Supine);
        let eye = f.instance().transform_point3(Vec3::new(0.0, 0.6, 0.0));
        let wall_on_the_left = |way: Vec3| Some(if way.x < 0.0 { 0.0 } else { 2.0 });
        let moved = eye_off_the_wall(&f, eye, &wall_on_the_left);
        assert!(
            moved.x > eye.x,
            "towards the free side: {moved:?} from {eye:?}"
        );
        let open = |_| Some(3.0);
        assert_eq!(
            eye_off_the_wall(&f, eye, &open),
            eye,
            "as much room on both sides"
        );
        let unknown = |_| None;
        assert_eq!(eye_off_the_wall(&f, eye, &unknown), eye, "nothing known");
    }

    #[test]
    fn a_point_outside_the_box_is_how_far_out() {
        let size = Vec3::new(0.6, 1.8, 0.25);
        near(
            outside(&[Vec3::ZERO, Vec3::new(0.2, 0.5, 0.1)], size),
            0.0,
            "inside",
        );
        near(
            outside(&[Vec3::new(0.36, 0.0, 0.0)], size),
            0.06,
            "out of the side",
        );
        near(
            outside(&[Vec3::new(0.0, 0.5, -0.2)], size),
            0.075,
            "out of the chest",
        );
        near(outside(&[Vec3::NAN], size), 0.0, "a point that is not one");
    }

    #[test]
    fn what_is_out_on_one_side_slides_over_to_where_the_room_is() {
        let size = Vec3::new(0.6, 1.8, 0.25);
        near(
            own::settle(&[Vec3::new(0.0, 0.0, 0.14)], size).z,
            -0.015,
            "out at the back: forward",
        );
        near(
            own::settle(&[Vec3::new(0.0, 0.0, -0.14)], size).z,
            0.015,
            "out at the chest: back",
        );
        near(
            own::settle(
                &[Vec3::new(0.0, 0.0, 0.14), Vec3::new(0.0, 0.0, -0.02)],
                size,
            )
            .z,
            -0.015,
            "by as much as it takes",
        );
        near(
            own::settle(
                &[Vec3::new(0.0, 0.0, 0.2), Vec3::new(0.0, 0.0, -0.14)],
                size,
            )
            .z,
            -0.03,
            "out on both sides: centred",
        );
        assert_eq!(
            own::settle(&[Vec3::new(0.1, 0.5, 0.0), Vec3::NAN], size),
            Vec3::ZERO,
            "inside, or nothing to move"
        );
    }

    #[test]
    fn what_does_not_fit_is_made_to_by_one_scale_about_the_ground() {
        let size = Vec3::new(0.42, 0.9, 0.42);
        let ground = Vec3::new(0.0, -0.45, 0.0);
        let (fit, k) = own::fitted(
            Mat4::IDENTITY,
            &[ground, Vec3::new(0.3, -0.1, 0.0)],
            size,
            ground,
        );
        assert!(k < 1.0 && k > 0.5, "shrunk a little: {k}");
        let p = fit.transform_point3(Vec3::new(0.3, -0.1, 0.0));
        assert!(p.x <= 0.21 + OUTSIDE_OK_M + 1e-4, "inside: {p}");
        near(
            fit.transform_point3(ground).y,
            ground.y,
            "the ground stays on the ground",
        );
        let (same, k) = own::fitted(Mat4::IDENTITY, &[Vec3::new(0.1, -0.4, 0.0)], size, ground);
        assert_eq!((k, same), (1.0, Mat4::IDENTITY), "what fits is not touched");
    }

    #[test]
    fn a_clip_s_name_travels_whole_or_does_not_travel() {
        let name = ClipName::new("fall_front_left").expect("short enough");
        assert_eq!(name.as_str(), "fall_front_left");
        let longest = "x".repeat(CLIP_NAME_MAX);
        assert_eq!(
            ClipName::new(&longest).map(|n| n.as_str().len()),
            Some(CLIP_NAME_MAX)
        );
        assert!(
            ClipName::new(&(longest + "x")).is_none(),
            "too long to carry"
        );
        let empty = ClipName::new("").expect("a name of nothing");
        assert_eq!(empty.as_str(), "");
    }

    #[test]
    fn a_draw_is_the_same_for_the_same_body_and_small() {
        let id = EntityId(77);
        for salt in 0..8u32 {
            let a = draw(id, salt);
            assert!((-1.0..=1.0).contains(&a), "{a}");
            assert_eq!(a, draw(id, salt), "the same again");
        }
        assert_ne!(draw(EntityId(1), 3), draw(EntityId(2), 3), "another body");
    }

    #[test]
    fn the_breath_of_a_body_on_its_back_lifts_its_chest_towards_the_sky() {
        let skeleton = mannequin();
        let stance = stance_of(&skeleton, &skeleton.rig.rest);
        let chest = skeleton.roles.chest.unwrap();
        let rise = |drawn: &StancePose, at: f64, sky: Vec3| {
            let before = skeleton
                .joint_position(&skeleton.globals(&drawn.pose), drawn.fit, chest)
                .unwrap();
            let mut posed = drawn.clone();
            assert!(
                stirs(&skeleton, &mut posed, sky, EntityId(5), at),
                "it breathes"
            );
            let after = skeleton
                .joint_position(&skeleton.globals(&posed.pose), posed.fit, chest)
                .unwrap();
            (after - before).dot(sky)
        };
        // The top of a breath of this body, found on the clock.
        let phase = crate::downpose::phase(EntityId(5));
        let top = (0..2000)
            .map(|k| 0.005 * f64::from(k))
            .find(|t| breath(*t, phase) > 0.999)
            .expect("a body breathes");
        let drawn = skeleton.stance(&stance, &crate::pose::Motion::default());
        let up = rise(&drawn, top, Vec3::NEG_Z);
        assert!(
            up > 0.004 && up < 0.05,
            "the chest rises towards the sky: {up}"
        );
        let sideways = rise(&drawn, top, Vec3::X);
        assert!(
            sideways > 0.004 && sideways < 0.05,
            "on its side the shoulder line rises: {sideways}"
        );
        assert!(
            !stirs(&skeleton, &mut drawn.clone(), Vec3::NAN, EntityId(5), top),
            "a sky that is not one"
        );
    }

    /// A fall retimed onto another clock plays there as it did on its own: at the clock's
    /// `t + shift` the pose is the original's at `t`, for the engine's own fall and for a clip,
    /// and before the shift the body stands as it did when it went down.
    #[test]
    fn a_fall_begun_at_another_tick_plays_there_as_it_did_on_its_own_clock() {
        let skeleton = mannequin();
        let rig = &skeleton.rig;
        let shift = 37_u64;
        // The engine's own fall.
        let own = fall(180.0, LiesOn::Supine);
        let moved = own.begun_at(own.since_tick + shift);
        assert_eq!(moved.since_tick, own.since_tick + shift);
        for share in [0.0, 0.25, 0.5, 0.75, 1.0, 1.4] {
            let t = own.since_s() + f64::from(share * own.down_s);
            let (points, _, _) = own_joints(&skeleton, &own, &standing(), EntityId(1), share);
            let placed = of_own(
                &skeleton,
                &moved,
                &skeleton.stance(
                    &stance_of(&skeleton, &rig.rest),
                    &crate::pose::Motion::default(),
                ),
                &standing(),
                EntityId(1),
                t + (shift as f64) * gamecraft_sim::DT,
            )
            .expect("posed");
            let again = joints_in(&skeleton, &rig.space(&placed.pose.locals), placed.fit);
            for (a, b) in points.iter().zip(&again) {
                for (x, y) in a.to_array().into_iter().zip(b.to_array()) {
                    near(x, y, &format!("the own fall at {share}"));
                }
            }
        }
        // On the moved clock, before the tick it went down in, nothing has given way.
        let standing_pose = of_own(
            &skeleton,
            &moved,
            &skeleton.stance(
                &stance_of(&skeleton, &rig.rest),
                &crate::pose::Motion::default(),
            ),
            &standing(),
            EntityId(1),
            moved.since_s() - 1.0,
        )
        .expect("posed");
        assert_eq!(
            standing_pose.pose.locals, rig.rest,
            "the body stands until the fall begins on this clock"
        );
        // A clip of the pack.
        let clip = back_fall(&skeleton, [0.05, 0.12, 0.9]);
        let mut f = fall(180.0, LiesOn::Supine);
        f.own = false;
        let measured = measure(
            &skeleton,
            &rig.space(&Pose::from_clip(rig, &clip, 1.0).locals),
            1.0,
        )
        .expect("measured");
        f.size = Vec3::from_array(measured.size);
        let moved = f.begun_at(f.since_tick + shift);
        let time = f.since_s() + 0.3;
        let here = of_clip(&skeleton, &f, &standing(), &clip, time, 1.0).expect("posed");
        let there = of_clip(
            &skeleton,
            &moved,
            &standing(),
            &clip,
            time + (shift as f64) * gamecraft_sim::DT,
            1.0,
        )
        .expect("posed");
        assert_eq!(
            here.pose, there.pose,
            "the clip at the same moment of the fall"
        );
        for (a, b) in here
            .fit
            .to_cols_array()
            .iter()
            .zip(there.fit.to_cols_array())
        {
            near(*a, b, "the same frame");
        }
    }
}
