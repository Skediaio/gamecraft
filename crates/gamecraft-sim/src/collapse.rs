//! A body that falls (`docs/design/death.md`, *Step 1*): a character whose `character` has a
//! `collapse` block falls the way it was hit when it goes down, stops at what is solid and comes
//! to lie on the ground.
//!
//! - **The record** ([`Fallen`], [`Sim::fallen`]). Made at the end of the tick the character went
//!   down in, however that came about, so every round of that tick met it standing; gone when it
//!   is up again or leaves the world. One seated in a vehicle falls once it is out of the seat.
//! - **The box.** One box stands for the body in every stage: across the body on its own x, sole
//!   to crown on y, and out of its chest on -z. Upright it is the standing man, laid down the
//!   corpse. What a round, a query, a door and the eye meet follows from it
//!   ([`crate::stance::Laid`]).
//! - **The choice** ([`Plan`]). Among the falls its model names, else the engine's own four, by
//!   its stance, the quarter the hit came from and whether it moved; then the first with room
//!   for the box, straight on or turned by up to 60 degrees; else it slumps where it stands.
//! - **The stages** ([`FallStage`]). Falling: the box swings about its sole by a function of the
//!   ticks alone. Settling: a dynamic box among the solids near it ([`crate::fall_world`]).
//!   Resting: no physics at all, until what it lies on goes or something comes onto it.
//!   Floating: in deep water, where it is carried as a body that is down always was.
//! - **The ground it reads** ([`Room::read_for`]). A body on the ground reads the surface:
//!   the ground its head comes to on a slope, however high, and what its corners are lifted
//!   out of. A body at the floor of the world ([`at_the_floor`]) reads the ground within reach
//!   of it only, as a character in the air does (`motion.rs`): the terrain a kilometre over
//!   it is nothing to it, its swing lies on the floor where it fell, and it is in no water
//!   over that terrain. Until 2026-12-28 the swing put the sole of the people of a vehicle
//!   that stopped at the floor on the terrain over them, and their bodies lay at the rim.
//!
//! A fallen body blocks nobody and moves nothing. Nothing here draws a random number but the
//! order of falls that suit equally well, from the world's seed, the entity and the tick.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gamecraft_math::{
    DQuat, DVec3, Portable, Rng, StateHasher, deg_to_rad, wrap_deg_signed, yaw_forward,
};
use gamecraft_world::limits::{FALL_BOX_MAX_M, FALL_BOX_MIN_M, FALL_DOWN_MAX_S, FALL_DOWN_MIN_S};
use gamecraft_world::{
    BodySide, Character, ClipFall, Collapse, Entity, EntityId, FallStance, HeightField, Lies,
    LiesOn, World,
};

use crate::fall_world::{Around, FallWorld, stood};
use crate::motion::Surroundings;
use crate::physics::{Groups, Pose, Velocity};
use crate::stance::{Laid, Posture, Stance};
use crate::water::{Waters, refused};
use crate::{DT, EventKind, FALL_FLOOR_M, STEP_HEIGHT_M, Sim, floor_of_the_world};

/// How thick the box of the engine's own fall is, back to chest, metres.
pub const CORPSE_THICKNESS_M: f64 = 0.25;
/// Most boxes the choices of one tick test against what is solid; past it the bodies slump.
pub const FALL_PROBES_A_TICK: u64 = 4096;
/// Most bodies that settle at once; past it a body rests where its fall ended.
pub const SETTLING_MAX: usize = 64;
/// Most ticks a body settles from the last time it was let go before it rests where it is
/// (2026-12-27). A body with ground under it rests within 150 ticks of its swing's end, and
/// one that stands on its end and is tipped may wait [`STILL_TICKS`] after each of its
/// [`TIPS_MAX`] tips and once more: 480 at the most. What is not at rest by 600 is not coming
/// to rest on its own: a body beyond the edge of the world, where nothing holds it, or one
/// that goes on sliding. It then rests where it is and costs nothing more, instead of falling
/// to [`FALL_FLOOR_M`] for 857 ticks. The tick it is counted from is the record's
/// ([`Fallen::settling_since`]), so it is in the state: a simulation built again from its
/// records counts from the same tick.
pub const SETTLING_TICKS_MAX: u64 = 600;
/// How long the engine's own falls take to reach the ground, and a slump, seconds.
const OWN_DOWN_S: f64 = 0.9;
const SLUMP_DOWN_S: f64 = 0.7;
/// Most falls looked at for room, and the turns off its way each is tried at, degrees.
const FALLS_TRIED: usize = 8;
const TURNS_DEG: [f64; 5] = [0.0, 30.0, -30.0, 60.0, -60.0];
/// The parts of the fall at which its room is looked at.
const ROOM_AT: [f64; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
/// Faster than this, metres per second, a character that goes down was moving.
const MOVING_MPS: f64 = 1.0;
/// Over how many seconds a body that was moving loses its speed, on its feet.
const WALK_ON_S: f64 = 0.4;
/// Fastest a body goes on as it falls, metres per second, whatever pushed it.
const DRIFT_MAX_MPS: f64 = 10.0;
/// How deep in a solid the box may be before it is met, metres.
const SKIN_M: f64 = 0.03;
/// Furthest a box is lifted out of the ground under it; a ground higher than that is met.
const LIFT_MAX_M: f64 = 0.9;
/// The steepest way up or down a fall ends on, as a share of the body's length.
const SLOPE_MAX: f64 = 0.7;
/// How fast a body tips over that has nothing to turn it, radians per second.
const TIP_RADPS: f64 = 1.5;
/// Steeper than this (the vertical part of its axis) a settled body stands on its end.
const ON_END: f64 = 0.94;
/// How often a body that stands on its end is tipped before it is left there.
const TIPS_MAX: u8 = 3;
/// A body that moved less than this in that many ticks rests, metres.
const STILL_M: f64 = 0.05;
const STILL_TICKS: u64 = 120;
/// How near a solid is what a body lies on, metres; and most of them it remembers.
const SUPPORT_M: f64 = 0.03;
const SUPPORTS_MAX: usize = 4;
/// How far the ground under a resting body may move before it settles again, metres.
const GROUND_MOVED_M: f64 = 0.01;
/// The seeded stream of the order among falls that suit equally well.
const LABEL_FALL: u64 = 0xFA11_0000_0000_0001;
/// The mark of the fallen in the state hash.
const HASH_MARK_FALLEN: u64 = 0xFA11_E400_0000_0001;
/// The name of the fall of a body without room for any.
pub const SLUMP: &str = "slump";

/// Where a fall is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallStage {
    /// It swings to the ground.
    Falling,
    /// It is a body of the physics.
    Settling,
    /// It lies still.
    Resting,
    /// Deep water carries it.
    Floating,
}

impl FallStage {
    /// The name as the commands say it.
    pub fn name(self) -> &'static str {
        match self {
            FallStage::Falling => "falling",
            FallStage::Settling => "settling",
            FallStage::Resting => "resting",
            FallStage::Floating => "floating",
        }
    }
}

/// How the box goes from standing to lying.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Swing {
    /// The sole when the fall began, and the way the body faced.
    sole: [f64; 3],
    yaw_deg: f64,
    /// Which way the head goes, as a yaw, and the way the body faces when it is there.
    to_deg: f64,
    end_yaw_deg: f64,
    /// How far from upright the box leans at the start and at the end, degrees.
    tilt_deg: [f64; 2],
    /// The box at the start and at the end.
    size: [[f64; 3]; 2],
    /// How fast the body went on when it began, metres per second along x and z.
    drift: [f64; 2],
    down_s: f64,
}

/// The box of a body at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    centre: DVec3,
    turn: DQuat,
    size: [f64; 3],
}

/// Where a solid stood when the body came to rest on it, and how it was turned
/// ([`crate::fall_world::stood`]).
type Stood = ([f64; 3], [f64; 3]);

/// The record of a character that has fallen ([module docs](self)).
#[derive(Clone, Debug, PartialEq)]
pub struct Fallen {
    /// The tick it went down in.
    pub since_tick: u64,
    /// The fall: the name of its model's clip, the engine's own of that name when `own`, or
    /// [`SLUMP`].
    pub fall: String,
    /// Whether it is the engine's own.
    pub own: bool,
    /// Which way its head goes, as a yaw in degrees.
    pub to_deg: f64,
    /// What it lies on at the end of the fall.
    pub lies: LiesOn,
    /// Where the fall is.
    pub stage: FallStage,
    /// The box: across the body, sole to crown, back to chest, metres.
    pub size: [f64; 3],
    /// The middle of the box, and how it is turned: its +Y from sole to crown, its -Z out of
    /// the chest.
    pub pose: Pose,
    /// How it moves.
    pub velocity: Velocity,
    /// Whether it was said to have come to rest: once for a fall.
    pub rested: bool,
    /// What it rests on, at most four, with where each stood.
    supports: Vec<(EntityId, Stood)>,
    /// The ground under the middle and the corners of the box when it came to rest.
    ground: [f64; 5],
    swing: Swing,
    /// Since when it has not moved, and where that is.
    still: (u64, [f64; 3]),
    /// The tick it began to settle at, the last time: what bounds its settling
    /// ([`SETTLING_TICKS_MAX`]). It is part of the record, so a simulation built again from
    /// its records (a save loaded, a state taken over) counts from the same tick.
    settling_since: u64,
    tips: u8,
    /// The position this gave its entity: another one is a command's.
    position: [f64; 3],
}

impl Fallen {
    /// The solids it rests on.
    pub fn rests_on(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.supports.iter().map(|(id, _)| *id)
    }

    /// When the body has reached the ground, seconds from the tick it went down in: the
    /// length of its swing ([`Swing::down_s`]). The picture swings a fall's clip in step
    /// with the box by it (`gamecraft-render`, `collapse_pose`); nothing in the simulation
    /// reads it back.
    pub fn down_s(&self) -> f64 {
        self.swing.down_s
    }

    /// Whether the body already lay prone when it went down: the simulation's own word for it
    /// (the first tilt of its swing is the one of a body that lies already). The picture
    /// begins a fall from the stance the body was in (`gamecraft-render`, `collapse_pose`),
    /// and a body that is down has the posture of one that lies: this says which it was.
    /// Nothing in the simulation reads it back.
    pub fn began_prone(&self) -> bool {
        self.swing.tilt_deg.first().is_some_and(|&tilt| tilt > 0.0)
    }

    /// The box the body began its fall in, from its feet to its crown: across, sole to
    /// crown, back to chest, metres, as the simulation swung it from ([`Swing::size`]). The
    /// picture swings a fall's clip from the same box (`gamecraft-render`,
    /// `collapse_pose`); a host that hands a body's fall over has only the posture of one
    /// that lies, so it cannot say how tall the body stood. Nothing in the simulation reads
    /// it back.
    pub fn began_in(&self) -> [f64; 3] {
        self.swing.size.first().copied().unwrap_or(self.size)
    }

    /// Where the entity of this body is, as the simulation writes it each tick ([`Sim::step`]):
    /// on the ground under the end of the box its sole is at. What a host places the entity by
    /// when it holds the record and the simulation does not.
    pub fn feet(&self) -> [f64; 3] {
        self.placed().feet()
    }

    /// The middle of the box, its x and z: what a drag moves ([`Sim::drag_fallen`] turns the
    /// box about it).
    pub(crate) fn centre_xz(&self) -> [f64; 2] {
        let c = self.placed().centre;
        [c.x, c.z]
    }

    /// The way the body faced when it went down, as a yaw in degrees: the yaw its entity keeps
    /// while it lies.
    pub fn yaw_deg(&self) -> f64 {
        self.swing.yaw_deg
    }

    /// Whether the ordinary step of a character still moves it.
    fn walks(&self) -> bool {
        self.stage == FallStage::Floating
    }

    fn placed(&self) -> Placed {
        Placed {
            centre: DVec3::from_array(self.pose.position),
            turn: DQuat::from_array(self.pose.rotation),
            size: self.size,
        }
    }

    fn put(&mut self, placed: Placed) {
        self.pose = placed.pose();
        self.size = placed.size;
    }
}

impl Placed {
    fn pose(&self) -> Pose {
        Pose {
            position: self.centre.to_array(),
            rotation: self.turn.to_array(),
        }
    }

    fn is_finite(&self) -> bool {
        let most = gamecraft_world::limits::MAX_COORDINATE_M;
        self.pose().is_finite() && self.centre.abs().max_element() <= most
    }

    fn up(&self) -> DVec3 {
        self.turn * DVec3::Y
    }

    /// How far the box reaches up and down from its axis.
    fn half_height(&self) -> f64 {
        let [across, _, thick] = self.size;
        (self.turn * DVec3::X).y.abs() * 0.5 * across + (self.turn * DVec3::Z).y.abs() * 0.5 * thick
    }

    /// The position of a character whose body this is: on the ground under the sole.
    fn feet(&self) -> [f64; 3] {
        let sole = self.centre - self.up() * (0.5 * self.size[1]);
        [sole.x, sole.y - self.half_height(), sole.z]
    }

    /// The eight corners.
    fn corners(&self) -> impl Iterator<Item = DVec3> + '_ {
        let half = DVec3::from_array(self.size) * 0.5;
        (0..8u8).map(move |n| {
            let sign = |bit: u8| if n & bit == 0 { -1.0 } else { 1.0 };
            self.centre + self.turn * (half * DVec3::new(sign(1), sign(2), sign(4)))
        })
    }

    /// Lifts the box out of the ground `ground` gives under its corners; how far.
    fn lift(&mut self, ground: &dyn Fn(f64, f64) -> f64) -> f64 {
        let up = self
            .corners()
            .map(|corner| ground(corner.x, corner.z) - corner.y)
            .fold(0.0, f64::max);
        self.centre.y += up;
        up
    }
}

/// What a server says of a fall, in plain numbers: what [`Fallen::given`] makes the record of
/// on a client, beside the frame the replicas carry while the body moves
/// (`docs/design/networking.md`, *In a shared game*). The choice and what began it: what the
/// picture and the readings need and a client cannot derive from the document.
#[derive(Clone, Debug, PartialEq)]
pub struct FallSaid {
    /// The tick it went down in.
    pub since_tick: u64,
    /// The fall: the name of its model's clip, or of the engine's own when `own`.
    pub fall: String,
    /// Whether it is the engine's own.
    pub own: bool,
    /// Which way its head goes, as a yaw in degrees.
    pub to_deg: f64,
    /// The way the body faced when it went down, as a yaw in degrees: the yaw its entity keeps
    /// while it lies.
    pub yaw_deg: f64,
    /// What it lies on at the end of the fall.
    pub lies: LiesOn,
    /// The box: across the body, sole to crown, back to chest, metres.
    pub size: [f64; 3],
    /// When the body has reached the ground, seconds from the tick it went down in
    /// ([`Fallen::down_s`]).
    pub down_s: f64,
    /// Whether the body already lay prone when it went down ([`Fallen::began_prone`]).
    pub began_prone: bool,
    /// The box the body began its fall in ([`Fallen::began_in`]).
    pub began_in: [f64; 3],
}

impl FallSaid {
    /// Of a record of the simulation.
    pub fn of(fallen: &Fallen) -> FallSaid {
        FallSaid {
            since_tick: fallen.since_tick,
            fall: fallen.fall.clone(),
            own: fallen.own,
            to_deg: fallen.to_deg,
            yaw_deg: fallen.swing.yaw_deg,
            lies: fallen.lies,
            // The box the fall ends in: while the body swings the record's own is between
            // the one it began in and this one.
            size: fallen.swing.size[1],
            down_s: fallen.swing.down_s,
            began_prone: fallen.began_prone(),
            began_in: fallen.began_in(),
        }
    }

    /// The same with every number made safe: a way that is not a number is north, a box is
    /// never under [`FALL_BOX_MIN_M`] nor over [`FALL_BOX_MAX_M`] any way, and a swing is
    /// [`FALL_DOWN_MIN_S`] to [`FALL_DOWN_MAX_S`] seconds. What came over a wire is hostile.
    pub fn sane(self) -> FallSaid {
        let side = |v: f64| {
            if v.is_finite() {
                v.clamp(FALL_BOX_MIN_M, FALL_BOX_MAX_M)
            } else {
                FALL_BOX_MIN_M
            }
        };
        FallSaid {
            to_deg: if self.to_deg.is_finite() {
                self.to_deg
            } else {
                0.0
            },
            yaw_deg: if self.yaw_deg.is_finite() {
                self.yaw_deg
            } else {
                0.0
            },
            size: self.size.map(side),
            down_s: if self.down_s.is_finite() {
                self.down_s.clamp(FALL_DOWN_MIN_S, FALL_DOWN_MAX_S)
            } else {
                OWN_DOWN_S
            },
            began_in: self.began_in.map(side),
            ..self
        }
    }
}

impl Fallen {
    /// The record of a fall as its server said it ([`FallSaid`]), with its box at `pose` and
    /// moving at `velocity`, in `stage`: what a client's simulation holds, which never
    /// chooses a fall nor steps one ([`Sim::set_falls_given`]). Every number is made safe; what
    /// the simulation keeps for itself (what it lies on, how long it has been still) is empty,
    /// for nothing here reads it back.
    pub fn given(said: &FallSaid, stage: FallStage, pose: Pose, velocity: Velocity) -> Fallen {
        let said = said.clone().sane();
        let turn = DQuat::from_array(pose.rotation);
        let turn = if turn.is_finite() && turn.length_squared() > 1e-8 {
            turn.normalize()
        } else {
            DQuat::IDENTITY
        };
        let at = DVec3::from_array(pose.position);
        let at = if at.is_finite() {
            at.clamp(
                DVec3::splat(-gamecraft_world::limits::MAX_COORDINATE_M),
                DVec3::splat(gamecraft_world::limits::MAX_COORDINATE_M),
            )
        } else {
            DVec3::ZERO
        };
        let safe = |v: [f64; 3]| v.map(|x| if x.is_finite() { x } else { 0.0 });
        Fallen {
            since_tick: said.since_tick,
            fall: said.fall.clone(),
            own: said.own,
            to_deg: said.to_deg,
            lies: said.lies,
            stage,
            size: said.size,
            pose: Pose {
                position: at.to_array(),
                rotation: turn.to_array(),
            },
            velocity: Velocity {
                linear: safe(velocity.linear),
                angular: safe(velocity.angular),
            },
            rested: stage == FallStage::Resting,
            supports: Vec::new(),
            ground: [0.0; 5],
            // Nothing here settles a given fall: the server's own bound ends its settling.
            settling_since: said.since_tick,
            swing: Swing {
                sole: at.to_array(),
                yaw_deg: said.yaw_deg,
                to_deg: said.to_deg,
                end_yaw_deg: said.yaw_deg,
                // The first tilt says whether the body lay prone already ([`Fallen::began_prone`]).
                tilt_deg: [if said.began_prone { 90.0 } else { 0.0 }, 90.0],
                size: [said.began_in, said.size],
                drift: [0.0; 2],
                down_s: said.down_s,
            },
            still: (said.since_tick, at.to_array()),
            tips: 0,
            position: at.to_array(),
        }
    }
}

fn turned(axis: DVec3, angle: f64) -> DQuat {
    let (sin, cos) = (0.5 * angle).psin_cos();
    DQuat::from_xyzw(axis.x * sin, axis.y * sin, axis.z * sin, cos)
}

fn way(yaw_deg: f64) -> DVec3 {
    let f = yaw_forward(yaw_deg);
    DVec3::new(f.x, 0.0, f.z)
}

/// The axis a body turns about whose head goes `to_deg`.
fn axis_to(to_deg: f64) -> DVec3 {
    DVec3::Y.cross(way(to_deg))
}

impl Swing {
    /// How far the body went on by `at_s` seconds.
    fn went(&self, at_s: f64) -> [f64; 2] {
        let t = at_s.clamp(0.0, WALK_ON_S);
        let far = t - t * t / (2.0 * WALK_ON_S);
        self.drift.map(|v| v * far)
    }

    /// The box at the share `share` of the fall, its sole over `at` (x, z) on the ground, and
    /// how far it was lifted for its corners.
    fn place(
        &self,
        share: f64,
        at: [f64; 2],
        ground: &dyn Fn(f64, f64, f64) -> f64,
    ) -> (Placed, f64) {
        let share = share.clamp(0.0, 1.0);
        // The head falls faster and faster.
        let done = share * share;
        let mix = |a: f64, b: f64| a + (b - a) * done;
        let [from, to] = self.tilt_deg;
        let yaw = self.yaw_deg + wrap_deg_signed(self.end_yaw_deg - self.yaw_deg) * done;
        let turn = (turned(axis_to(self.to_deg), deg_to_rad(mix(from, to)))
            * turned(DVec3::Y, deg_to_rad(yaw)))
        .normalize();
        let [[w0, l0, t0], [w1, l1, t1]] = self.size;
        let size = [mix(w0, w1), mix(l0, l1), mix(t0, t1)];
        let reach = self.sole[1] + STEP_HEIGHT_M;
        let sole = DVec3::new(at[0], ground(at[0], at[1], reach), at[1]);
        let mut placed = Placed {
            centre: sole + turn * DVec3::Y * (0.5 * size[1]),
            turn,
            size,
        };
        let lifted = placed.lift(&|x, z| ground(x, z, reach));
        (placed, lifted)
    }
}

/// How a character goes down.
#[derive(Clone, Debug)]
struct Going {
    id: EntityId,
    sole: [f64; 3],
    yaw_deg: f64,
    /// How tall its body stands, and whether it lies prone already.
    height_m: f64,
    stance: FallStance,
    radius_m: f64,
    length_m: f64,
    /// Where the hit came from, on the ground plane.
    from: Option<BodySide>,
    moving: bool,
    drift: [f64; 2],
    groups: Groups,
}

/// A fall there is to choose.
#[derive(Clone, Debug, PartialEq)]
struct Candidate {
    name: String,
    own: bool,
    fall: ClipFall,
    /// The box it ends in, as large as the character's model is drawn.
    size: [f64; 3],
}

/// One try of a fall at a heading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tried {
    /// Which way the head would go, as a yaw in degrees.
    pub to_deg: f64,
    /// What the box met: `None` for room.
    pub met: Option<Blocked>,
}

/// What a fall has no room for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocked {
    /// The solid; `None` for the ground.
    pub by: Option<EntityId>,
    /// How far over the body was, degrees from upright.
    pub at_deg: f64,
}

/// A fall that was looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// Its name, and whether it is the engine's own.
    pub fall: String,
    pub own: bool,
    /// Whether it is for the stance, the side of the hit and the movement asked for.
    pub fits: [bool; 3],
    /// The headings tried, up to the first with room.
    pub tried: Vec<Tried>,
}

/// How a fall was chosen ([`Sim::inspect_collapse`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The side the hit came from; `None` for a death without a direction.
    pub from: Option<BodySide>,
    /// Whether the body was moving, and the stance it went down in.
    pub moving: bool,
    pub stance: FallStance,
    /// The falls in their order, up to the one chosen.
    pub falls: Vec<Looked>,
    /// The one chosen: its name, whether it is the engine's own, and where the head goes.
    pub fall: String,
    pub own: bool,
    pub to_deg: f64,
    /// How many boxes were tested.
    pub probes: u64,
}

/// The side of a body that faces `yaw_deg` on which `(x, z)`, seen from it, lies.
pub fn side_of(yaw_deg: f64, x: f64, z: f64) -> Option<BodySide> {
    let f = yaw_forward(yaw_deg);
    let (ahead, right) = (x * f.x + z * f.z, z * f.x - x * f.z);
    if !(ahead.is_finite() && right.is_finite()) || (ahead == 0.0 && right == 0.0) {
        return None;
    }
    Some(if ahead.abs() >= right.abs() {
        if ahead > 0.0 {
            BodySide::Front
        } else {
            BodySide::Back
        }
    } else if right > 0.0 {
        BodySide::Right
    } else {
        BodySide::Left
    })
}

/// The yaw of a side of a body that faces `yaw_deg`.
fn yaw_of_side(yaw_deg: f64, side: BodySide) -> f64 {
    yaw_deg
        + match side {
            BodySide::Front => 0.0,
            BodySide::Back => 180.0,
            BodySide::Left => 90.0,
            BodySide::Right => -90.0,
        }
}

/// The way a body faces when its head has gone `to_deg` and it lies on `lies`: what it lies on
/// turns to the way it falls. On a side, the one that is nearer to how it faces.
fn end_yaw(yaw_deg: f64, to_deg: f64, lies: LiesOn) -> f64 {
    match lies {
        LiesOn::Prone => to_deg,
        LiesOn::Supine => to_deg + 180.0,
        LiesOn::Side => {
            let (left, right) = (to_deg - 90.0, to_deg + 90.0);
            if wrap_deg_signed(left - yaw_deg).abs() <= wrap_deg_signed(right - yaw_deg).abs() {
                left
            } else {
                right
            }
        }
    }
}

/// The falls of the engine for a model that names none: one for each way the head may go.
fn own_falls(length_m: f64, radius_m: f64) -> Vec<Candidate> {
    [
        BodySide::Back,
        BodySide::Front,
        BodySide::Left,
        BodySide::Right,
    ]
    .into_iter()
    .map(|head| Candidate {
        name: format!("fall_{}", head.name()),
        own: true,
        size: own_box(length_m, radius_m),
        fall: ClipFall {
            stance: vec![FallStance::Stand, FallStance::Crouch, FallStance::Prone],
            hit_from: vec![head.opposite()],
            moving: None,
            head,
            lies: if head == BodySide::Front {
                LiesOn::Prone
            } else {
                LiesOn::Supine
            },
            down_s: OWN_DOWN_S,
            size: None,
        },
    })
    .collect()
}

fn own_box(length_m: f64, radius_m: f64) -> [f64; 3] {
    let length = length_m.max(FALL_BOX_MIN_M);
    [
        (2.0 * radius_m).max(FALL_BOX_MIN_M),
        length,
        CORPSE_THICKNESS_M.min(length),
    ]
}

/// A box of the engine's own, no way of it under [`FALL_BOX_MIN_M`]: a smaller one the physics
/// could not hold on the ground.
fn held(size: [f64; 3]) -> [f64; 3] {
    size.map(|v| v.max(FALL_BOX_MIN_M))
}

/// The falls the model of `entity` names, else the engine's own; for a body that lies prone
/// those for a prone body alone, for no other keeps it down.
fn falls_of(world: &World, entity: &Entity, going: &Going) -> Vec<Candidate> {
    let scale = entity.model().map_or(1.0, |model| model.scale) * entity.scale.middle();
    let mut falls: Vec<Candidate> = entity
        .model()
        .and_then(|model| world.model_clips(&model.asset))
        .unwrap_or_default()
        .iter()
        .filter_map(|clip| {
            let fall = clip.fall.as_deref()?.clone();
            let size = fall
                .size
                .map(|size| size.map(|v| v * scale))
                .filter(|size| {
                    size.iter()
                        .all(|v| (FALL_BOX_MIN_M..=FALL_BOX_MAX_M).contains(v))
                });
            Some(Candidate {
                name: clip.name.clone(),
                own: false,
                size: size.unwrap_or_else(|| own_box(going.length_m, going.radius_m)),
                fall,
            })
        })
        .collect();
    if going.stance == FallStance::Prone {
        falls.retain(|c| {
            c.fall.stance.contains(&FallStance::Prone) && c.fall.head == BodySide::Front
        });
    }
    if falls.is_empty() {
        falls = own_falls(going.length_m, going.radius_m);
        if going.stance == FallStance::Prone {
            falls.retain(|c| c.fall.head == BodySide::Front);
        }
    }
    falls
}

/// The falls in their order: those that fit the stance, the side and the movement, then those
/// that miss the movement, then the side, then the stance; equal ones by a draw.
fn ordered(
    falls: Vec<Candidate>,
    going: &Going,
    seed: u64,
    tick: u64,
) -> Vec<(Candidate, [bool; 3])> {
    let rng = Rng::new(seed).fork(LABEL_FALL).fork(going.id.0).fork(tick);
    let mut keyed: Vec<_> = (0u64..)
        .zip(falls)
        .map(|(n, c)| {
            let fits = [
                c.fall.stance.contains(&going.stance),
                going
                    .from
                    .is_none_or(|side| c.fall.hit_from.contains(&side)),
                c.fall.moving.is_none_or(|moving| moving == going.moving),
            ];
            let [stance, side, moving] = fits.map(|fit| u8::from(!fit));
            ((stance, side, moving, rng.fork(n).next_u64(), n), (c, fits))
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, fall)| fall).collect()
}

/// Whether a body at `at` (its sole, its middle) is at the floor of the world: at or under
/// the floor under it. Such a body fell beyond the edge of the world, or was put under the
/// ground: the terrain over it is nothing to it.
fn at_the_floor(heights: Option<&HeightField>, at: DVec3) -> bool {
    at.y <= FALL_FLOOR_M && at.y <= floor_of_the_world(heights, at.to_array())
}

/// What the choice and the swing read.
struct Room<'a> {
    around: Around<'a>,
    /// The ground within reach of a body ([`motion::Surroundings::ground`]): for one at the
    /// floor of the world.
    ground: &'a dyn Fn(f64, f64, f64) -> f64,
    /// The surface however high ([`motion::Surroundings::surface`]): for a body on the ground.
    surface: &'a dyn Fn(f64, f64, f64) -> f64,
}

impl Room<'_> {
    /// What the fall of a body whose sole (middle) is `at` reads under any point: the surface,
    /// as it ever did, for a body on the ground; the ground within reach only for one at the
    /// floor of the world, whose swing then lies on the floor where it fell and is not lifted
    /// to the terrain over it.
    fn read_for(&self, at: DVec3) -> &dyn Fn(f64, f64, f64) -> f64 {
        if at_the_floor(self.around.heights.map(Arc::as_ref), at) {
            self.ground
        } else {
            self.surface
        }
    }

    /// The swing of `fall` with its head to `to_deg`: how it leans at the end follows from the
    /// ground its head comes to.
    fn swing(&self, going: &Going, candidate: &Candidate, to_deg: f64) -> Swing {
        let fall = &candidate.fall;
        let sole = going.sole;
        let end = self.went_to(going);
        let [_, length, _] = candidate.size;
        let head = way(to_deg) * length;
        let ground = self.read_for(DVec3::from_array(sole));
        let rise = ground(end[0] + head.x, end[1] + head.z, sole[1] + STEP_HEIGHT_M)
            - ground(end[0], end[1], sole[1] + STEP_HEIGHT_M);
        let most = SLOPE_MAX * length;
        let slope = gamecraft_math::rad_to_deg(rise.clamp(-most, most).patan2(length));
        let prone = going.stance == FallStance::Prone;
        let begin = own_box(going.height_m, going.radius_m);
        Swing {
            sole,
            yaw_deg: going.yaw_deg,
            to_deg,
            end_yaw_deg: end_yaw(going.yaw_deg, to_deg, fall.lies),
            tilt_deg: [if prone { 90.0 - slope } else { 0.0 }, 90.0 - slope],
            size: [
                if prone {
                    own_box(going.length_m, going.radius_m)
                } else {
                    begin
                },
                candidate.size,
            ],
            drift: going.drift,
            down_s: fall.down_s,
        }
    }

    /// Where the sole of a body that goes on is at the end.
    fn went_to(&self, going: &Going) -> [f64; 2] {
        let far = 0.5 * WALK_ON_S;
        [
            going.sole[0] + going.drift[0] * far,
            going.sole[2] + going.drift[1] * far,
        ]
    }

    /// What the box of `swing` meets at the share `share` of it.
    fn met(
        &self,
        fall_world: &FallWorld,
        near: &[EntityId],
        swing: &Swing,
        share: f64,
        groups: Groups,
    ) -> Option<Blocked> {
        let [dx, dz] = swing.went(share * swing.down_s);
        let at = [swing.sole[0] + dx, swing.sole[2] + dz];
        let ground = self.read_for(DVec3::from_array(swing.sole));
        let (placed, lifted) = swing.place(share, at, ground);
        let [from, to] = swing.tilt_deg;
        let at_deg = from + (to - from) * share * share;
        if lifted > LIFT_MAX_M || !inside_the_world(self.around.heights, &placed) {
            // Too far to lift, or the edge of the world: as a character's centre stays inside
            // the terrain (`Surroundings::clamp_horizontal`), a body stays inside it.
            return Some(Blocked { by: None, at_deg });
        }
        fall_world
            .blocked(near, inside(placed.size), placed.pose(), swing.sole, groups)
            .map(|by| Blocked {
                by: Some(by),
                at_deg,
            })
    }

    /// Chooses the fall of `going` among `falls` ([module docs](self)), with `probes` boxes
    /// left to test in the tick.
    fn choose(
        &self,
        fall_world: &mut FallWorld,
        going: &Going,
        falls: Vec<(Candidate, [bool; 3])>,
        probes: u64,
    ) -> (Plan, Swing, LiesOn) {
        let near = fall_world.gather(&self.around, going.sole);
        let mut plan = Plan {
            from: going.from,
            moving: going.moving,
            stance: going.stance,
            falls: Vec::new(),
            fall: SLUMP.to_owned(),
            own: true,
            to_deg: going.yaw_deg,
            probes: 0,
        };
        // One that lies already keeps its way.
        let turns: &[f64] = if going.stance == FallStance::Prone {
            &[0.0]
        } else {
            &TURNS_DEG
        };
        for (candidate, fits) in falls.into_iter().take(FALLS_TRIED) {
            plan.falls.push(Looked {
                fall: candidate.name.clone(),
                own: candidate.own,
                fits,
                tried: Vec::new(),
            });
            let head = yaw_of_side(going.yaw_deg, candidate.fall.head);
            for turn in turns {
                let to_deg = wrap_deg_signed(head + turn);
                let swing = self.swing(going, &candidate, to_deg);
                let mut met = None;
                for share in ROOM_AT {
                    if plan.probes >= probes {
                        return self.slump(going, plan);
                    }
                    plan.probes = plan.probes.saturating_add(1);
                    met = self.met(fall_world, &near, &swing, share, going.groups);
                    if met.is_some() {
                        break;
                    }
                }
                if let Some(looked) = plan.falls.last_mut() {
                    looked.tried.push(Tried { to_deg, met });
                }
                if met.is_none() {
                    plan.fall = candidate.name;
                    plan.own = candidate.own;
                    plan.to_deg = to_deg;
                    return (plan, swing, candidate.fall.lies);
                }
            }
        }
        self.slump(going, plan)
    }

    /// No room: the body sinks together where it stands, inside its own disc.
    fn slump(&self, going: &Going, plan: Plan) -> (Plan, Swing, LiesOn) {
        let side = (going.radius_m * std::f64::consts::SQRT_2).max(FALL_BOX_MIN_M);
        let swing = Swing {
            sole: going.sole,
            yaw_deg: going.yaw_deg,
            to_deg: going.yaw_deg,
            end_yaw_deg: going.yaw_deg,
            tilt_deg: [0.0; 2],
            size: [
                own_box(going.height_m, going.radius_m),
                held([side, (0.5 * going.length_m).min(going.height_m), side]),
            ],
            drift: [0.0; 2],
            down_s: SLUMP_DOWN_S,
        };
        (plan, swing, LiesOn::Side)
    }
}

/// Half of a box, less the skin it may be in a solid by.
fn inside(size: [f64; 3]) -> [f64; 3] {
    size.map(|v| (0.5 * v - SKIN_M).max(0.25 * v))
}

/// Whether the whole box `placed` lies inside the terrain square, a skin over its border at
/// most: where a walking character's centre stays (`Surroundings::clamp_horizontal`), made
/// for a box, which a wall just outside the ground holds wholly inside
/// ([`crate::fall_world`]). Without a terrain it lies inside everywhere, and a square that is
/// no square (`min` past `max`) holds nobody in.
fn inside_the_world(heights: Option<&Arc<HeightField>>, placed: &Placed) -> bool {
    heights.is_none_or(|h| {
        let [x0, z0] = h.min();
        let [x1, z1] = h.max();
        if !(x0 <= x1 && z0 <= z1) {
            return true;
        }
        let (x0, x1, z0, z1) = (x0 - SKIN_M, x1 + SKIN_M, z0 - SKIN_M, z1 + SKIN_M);
        placed.corners().all(|corner| {
            corner.x.is_finite()
                && corner.z.is_finite()
                && x0 <= corner.x
                && corner.x <= x1
                && z0 <= corner.z
                && corner.z <= z1
        })
    })
}

/// Whether any of the bodies still swings or settles.
fn any_moves(fallen: &BTreeMap<EntityId, Fallen>) -> bool {
    fallen
        .values()
        .any(|f| matches!(f.stage, FallStage::Falling | FallStage::Settling))
}

/// How a box moved from `before` to `now` in a tick.
fn moved(before: &Placed, now: &Placed) -> Velocity {
    let turn = now.turn * before.turn.conjugate();
    let sign = if turn.w < 0.0 { -2.0 } else { 2.0 };
    Velocity {
        linear: ((now.centre - before.centre) / DT).to_array(),
        angular: (DVec3::new(turn.x, turn.y, turn.z) * (sign / DT)).to_array(),
    }
}

/// The turn that tips a box over whose head is to go `to_deg`.
fn tipping(placed: &Placed, to_deg: f64) -> Velocity {
    let angular = axis_to(to_deg) * TIP_RADPS;
    Velocity {
        linear: angular
            .cross(placed.up() * (0.5 * placed.size[1]))
            .to_array(),
        angular: angular.to_array(),
    }
}

impl Sim {
    /// The record of the character `id` while it has fallen (`docs/design/death.md`): `None`
    /// for one that is up, and for one whose `character` has no `collapse`.
    pub fn fallen(&self, id: EntityId) -> Option<&Fallen> {
        self.fallen.get(&id)
    }

    /// Everybody that has fallen, in id order.
    pub fn all_fallen(&self) -> &BTreeMap<EntityId, Fallen> {
        &self.fallen
    }

    /// How many records were written into the bodies in all since the simulation began: one
    /// write of a body per record a write of the fallen holds. For a host that gives what a
    /// server said ([`Sim::give_falls`]): written once a tick, not once a record.
    pub fn fallen_writes(&self) -> u64 {
        self.fallen_writes
    }

    /// Whether the falls of this simulation are **given**: no character that goes down is
    /// made to fall in it, no body that fell is swung, settled or rested by it, and the records
    /// it holds were written by its host ([`Sim::give_fall`]) from what a server said. A
    /// client's simulation is one, for the server decides how a body falls
    /// (`docs/design/networking.md`, *In a shared game*); a server's and a single player's make
    /// their own.
    pub fn falls_given(&self) -> bool {
        self.falls_given
    }

    /// Makes the falls given ([`Sim::falls_given`]), or the simulation's own again: what was
    /// given is dropped then, and a character that is down falls in the next tick.
    pub fn set_falls_given(&mut self, given: bool) {
        if self.falls_given == given {
            return;
        }
        self.falls_given = given;
        if !given {
            self.fallen.clear();
            for body in self.bodies.values_mut() {
                body.posture.laid = None;
            }
        }
    }

    /// Writes what its server said of the fall of the character `id` into a simulation whose
    /// falls are given: the record is held from now on, and the entity and its body lie where
    /// its box is at once. A name that is no fall of its model is the engine's own, named by
    /// where the head lies. `false` and nothing held when the falls are the simulation's own,
    /// or `id` is no character that is down with a `collapse` block: the server's word is then
    /// not this world's yet.
    pub fn give_fall(&mut self, id: EntityId, record: &Fallen) -> bool {
        if !self.falls_given || !self.hold_fall(id, record.clone()) {
            return false;
        }
        self.write_fallen();
        true
    }

    /// Takes all the records `falls` holds in place of what was given: a record whose
    /// character is not among them is taken away ([`Sim::take_fall`]), every other is held as
    /// [`Sim::give_fall`] holds one, and the bodies are written once at the end. Only while
    /// the falls are given; `false` when they are the simulation's own.
    pub fn give_falls(&mut self, falls: BTreeMap<EntityId, Fallen>) -> bool {
        if !self.falls_given {
            return false;
        }
        let over: Vec<EntityId> = self
            .all_fallen()
            .keys()
            .filter(|id| !falls.contains_key(*id))
            .copied()
            .collect();
        let taken = !over.is_empty();
        for id in over {
            self.take_fall(id);
        }
        let mut held = false;
        for (id, record) in falls {
            if self.hold_fall(id, record) {
                held = true;
            }
        }
        if held || taken {
            self.write_fallen();
        }
        held
    }

    /// Holds the record `record` of `id` without writing the bodies: [`Sim::give_fall`] for a
    /// host that gives many at once ([`Sim::give_falls`] writes them once).
    fn hold_fall(&mut self, id: EntityId, mut record: Fallen) -> bool {
        let Some(entity) = self.world.entity(id).filter(|e| e.is_down()) else {
            return false;
        };
        let Some(character) = entity.character().filter(|c| c.collapse.is_some()) else {
            return false;
        };
        if !self.bodies.contains_key(&id) {
            return false;
        }
        if !record.own && !names_a_fall(&self.world, entity, &record.fall) {
            record.own = true;
            record.fall = own_name(&record.placed(), entity, character);
        }
        self.fallen.insert(id, record);
        true
    }

    /// Takes the record of `id` away: its server said the body is up again, or that it holds
    /// none. Its body stands as it did. Nothing when the falls are the simulation's own.
    pub fn take_fall(&mut self, id: EntityId) {
        if !self.falls_given {
            return;
        }
        if self.fallen.remove(&id).is_some()
            && let Some(body) = self.bodies.get_mut(&id)
        {
            body.posture.laid = None;
        }
    }

    /// Whether the body of `id` is where its fall has it: no step of a character moves it.
    pub(crate) fn lies_fallen(&self, id: EntityId) -> bool {
        self.fallen.get(&id).is_some_and(|f| !f.walks())
            && self.world.entity(id).is_some_and(Entity::is_down)
    }

    /// Notes the momentum of the round that downed `id` in this tick, newton-seconds.
    pub(crate) fn note_struck(&mut self, id: EntityId, momentum: [f64; 3]) {
        self.struck.entry(id).or_insert(momentum);
    }

    /// How a fall of the character `id` would be chosen if it went down now, hit from the way
    /// `from_deg` (a yaw in degrees; `None`: by nothing with a direction): every fall that is
    /// looked at, what stood in its way, and the one chosen. Changes nothing. `None` for an
    /// entity that is no character on its feet, or whose `character` has no `collapse`.
    pub fn inspect_collapse(&self, id: EntityId, from_deg: Option<f64>) -> Option<Plan> {
        let entity = self.world.entity(id)?;
        if entity.is_down() {
            return None;
        }
        let came = from_deg.map(|deg| -way(deg));
        let going = self.going(entity, came, [0.0; 3])?;
        let falls = ordered(
            falls_of(&self.world, entity, &going),
            &going,
            self.world.seed,
            self.tick,
        );
        self.with_room(|room| {
            let mut fall_world = FallWorld::default();
            Some(
                room.choose(&mut fall_world, &going, falls, FALL_PROBES_A_TICK)
                    .0,
            )
        })
    }

    /// Calls `f` with what the falls read of the running world.
    fn with_room<T>(&self, f: impl FnOnce(&Room<'_>) -> T) -> T {
        let tests = std::cell::Cell::new(0);
        let surroundings = Surroundings {
            heights: self.heights.as_deref(),
            solids: &self.solids,
            index: &self.index,
            tests: &tests,
            water: &self.water,
            runoff: &self.runoff,
        };
        let ground = |x: f64, z: f64, reach: f64| surroundings.ground(x, z, reach);
        let surface = |x: f64, z: f64, reach: f64| surroundings.surface(x, z, reach);
        let groups_of = |entity: &Entity| self.groups_of(entity);
        f(&Room {
            around: Around {
                world: &self.world,
                heights: self.heights.as_ref(),
                index: &self.index,
                plants: &self.plants,
                physics: &self.physics,
                rigids: &self.rigids,
                groups_of: &groups_of,
            },
            ground: &ground,
            surface: &surface,
        })
    }

    /// How `entity` goes down: hit by something that went the way `came`, and given the speed
    /// `push`. `None` without a `collapse` block, and in a seat.
    fn going(&self, entity: &Entity, came: Option<DVec3>, push: [f64; 3]) -> Option<Going> {
        let character = entity.character()?;
        character.collapse.as_ref()?;
        let body = self.bodies.get(&entity.id)?;
        if body.seated.is_some() || !entity.position.iter().all(|v| v.is_finite()) {
            return None;
        }
        let [vx, _, vz] = body.velocity;
        let moving = (vx * vx + vz * vz).sqrt() > MOVING_MPS;
        let yaw_deg = entity.rotation_y_deg;
        // From where it came: the other way than it went. Without a hit a body that moved
        // falls the way it went, as one hit from behind.
        let from = match came {
            Some(way) => side_of(yaw_deg, -way.x, -way.z),
            None => moving.then(|| side_of(yaw_deg, -vx, -vz)).flatten(),
        };
        let drift = [vx + push[0], vz + push[2]];
        let speed = (drift[0] * drift[0] + drift[1] * drift[1]).sqrt();
        // A speed that is not a number carries nobody on.
        let drift = if drift.iter().all(|v| v.is_finite()) {
            let share = if speed > 0.0 {
                (DRIFT_MAX_MPS / speed).min(1.0)
            } else {
                0.0
            };
            drift.map(|v| v * share)
        } else {
            [0.0; 2]
        };
        let stance = match body.posture.stance() {
            Stance::Stand => FallStance::Stand,
            Stance::Crouch => FallStance::Crouch,
            Stance::Prone => FallStance::Prone,
        };
        Some(Going {
            id: entity.id,
            sole: entity.position,
            yaw_deg,
            height_m: body.posture.collider_height(character),
            stance,
            radius_m: character.radius_m,
            length_m: character.height_m,
            from,
            moving,
            drift,
            groups: self.groups_of(entity),
        })
    }

    /// The falls of the tick that just ended ([module docs](self)): who is up again stands,
    /// who went down begins to fall, and every body that has not come to rest goes on. What
    /// came to rest is said, in id order; and how many boxes the choices tested.
    pub(crate) fn step_falls(&mut self) -> (Vec<EventKind>, u64) {
        if self.falls_given {
            // Nobody falls here ([`Sim::set_falls_given`]): a record whose character is up
            // again or gone goes, and every other lies where its host put it.
            self.stand_risen();
            if !self.fallen.is_empty() {
                self.write_fallen();
            }
            return (Vec::new(), 0);
        }
        let struck = std::mem::take(&mut self.struck);
        self.stand_risen();
        let new: Vec<EntityId> = self
            .characters
            .iter()
            .copied()
            .filter(|id| !self.fallen.contains_key(id))
            .filter(|id| {
                self.world.entity(*id).is_some_and(|e| {
                    e.is_down() && e.character().is_some_and(|c| c.collapse.is_some())
                })
            })
            .collect();
        if new.is_empty() && self.fallen.is_empty() {
            return (Vec::new(), 0);
        }
        // Both out of the simulation while they are stepped: everything else is only read.
        let mut fall_world = std::mem::take(&mut self.fall_world);
        let mut fallen = std::mem::take(&mut self.fallen);
        let mut probes = 0u64;
        for id in new {
            let left = FALL_PROBES_A_TICK.saturating_sub(probes);
            if let Some((record, used)) = self.fall(&mut fall_world, id, struck.get(&id), left) {
                probes = probes.saturating_add(used);
                fallen.insert(id, record);
            }
        }
        let movers = self.what_moved(&fallen);
        let events =
            self.with_room(|room| self.advance(room, &mut fall_world, &mut fallen, &movers));
        if !any_moves(&fallen) {
            fall_world.clear();
        }
        self.fall_world = fall_world;
        self.fallen = fallen;
        self.write_fallen();
        (events, probes)
    }

    /// The characters that have a record and are up again, or gone: their records go, and one
    /// that is up stands on the nearest free ground to its sole.
    fn stand_risen(&mut self) {
        let risen: Vec<EntityId> = self
            .fallen
            .keys()
            .copied()
            .filter(|id| {
                !self.world.entity(*id).is_some_and(|e| {
                    e.is_down() && e.character().is_some_and(|c| c.collapse.is_some())
                })
            })
            .collect();
        for id in risen {
            self.fallen.remove(&id);
            self.fall_world.take(id);
            if let Some(body) = self.bodies.get_mut(&id) {
                body.posture.laid = None;
            }
            // A simulation that makes its own falls stands it on the nearest free ground; one
            // whose falls are given leaves it where its host has it, for the server stood it.
            if !self.falls_given {
                let at = self
                    .world
                    .entity(id)
                    .filter(|e| !e.is_down())
                    .and_then(|e| self.free_place(e));
                if let (Some(at), Some(entity)) = (at, self.world.entity_mut(id)) {
                    entity.position = at;
                }
            }
        }
    }

    /// The fall of the character `id`, down since this tick: its record, and how many boxes
    /// were tested for it.
    fn fall(
        &self,
        fall_world: &mut FallWorld,
        id: EntityId,
        struck: Option<&[f64; 3]>,
        probes: u64,
    ) -> Option<(Fallen, u64)> {
        let entity = self.world.entity(id)?;
        let collapse: Collapse = entity.character()?.collapse?;
        let push = struck.map_or([0.0; 3], |p| {
            p.map(|v| v * collapse.push / collapse.mass_kg)
        });
        let came = struck.map(|p| DVec3::from_array(*p));
        let going = self.going(entity, came, push)?;
        let body = self.bodies.get(&id)?;
        let falls = ordered(
            falls_of(&self.world, entity, &going),
            &going,
            self.world.seed,
            self.tick,
        );
        let (plan, swing, lies) =
            self.with_room(|room| room.choose(fall_world, &going, falls, probes));
        let mut record = Fallen {
            since_tick: self.tick,
            fall: plan.fall,
            own: plan.own,
            to_deg: plan.to_deg,
            lies,
            stage: FallStage::Falling,
            size: swing.size[0],
            pose: Pose {
                position: going.sole,
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            velocity: Velocity::default(),
            rested: false,
            supports: Vec::new(),
            ground: [0.0; 5],
            swing,
            still: (self.tick, going.sole),
            settling_since: self.tick,
            tips: 0,
            position: entity.position,
        };
        let on_feet = body.grounded || body.swimming;
        // A body at the floor of the world is under no water: the water over the terrain a
        // kilometre over it is nothing to it.
        let at_the_floor = at_the_floor(self.heights.as_deref(), DVec3::from_array(going.sole));
        if !at_the_floor && self.deep(going.sole) {
            record.stage = FallStage::Floating;
        } else if !on_feet {
            // Off the ground: it falls as it is, at its full length, turning over.
            let turn = turned(DVec3::Y, deg_to_rad(going.yaw_deg));
            let mut placed = Placed {
                centre: DVec3::from_array(going.sole),
                turn,
                size: own_box(going.length_m, going.radius_m),
            };
            placed.centre.y += 0.5 * placed.size[1];
            record.put(placed);
            record.velocity = tipping(&placed, record.to_deg);
            let fall = DVec3::from_array(record.velocity.linear)
                + DVec3::from_array(body.velocity)
                + DVec3::from_array(push);
            record.velocity.linear = fall.to_array();
            record.stage = FallStage::Settling;
        } else {
            // Down when the run began: it lies where its fall ends, and settles from there.
            let begun = self.tick <= 1 && struck.is_none();
            let share = if begun { 1.0 } else { 0.0 };
            let placed = self.with_room(|room| {
                let [dx, dz] = record.swing.went(share * record.swing.down_s);
                let at = [going.sole[0] + dx, going.sole[2] + dz];
                record
                    .swing
                    .place(share, at, room.read_for(DVec3::from_array(going.sole)))
                    .0
            });
            record.put(placed);
            if begun {
                record.stage = FallStage::Settling;
            } else {
                // It goes on at the speed it had ([`Swing::went`]), said from this tick on:
                // the swing itself has not moved yet, and shows it from the next.
                record.velocity.linear = [going.drift[0], 0.0, going.drift[1]];
            }
        }
        Some((record, plan.probes))
    }

    /// Whether the water over the ground at `at` is too deep to stand in.
    fn deep(&self, at: [f64; 3]) -> bool {
        let depth = Waters::depth_with(&self.water, &self.runoff, at[0], at[2], at[1]);
        refused(depth)
    }

    /// The solids that moved in this tick and may come onto a body that rests: the rigid
    /// bodies that are awake and the doors on their swing.
    fn what_moved(&self, fallen: &BTreeMap<EntityId, Fallen>) -> BTreeSet<EntityId> {
        if !fallen.values().any(|f| f.stage == FallStage::Resting) {
            return BTreeSet::new();
        }
        self.rigids
            .iter()
            .copied()
            .filter(|id| self.physics.is_sleeping(*id) == Ok(false))
            .chain(self.doors_moving())
            .collect()
    }

    /// Every body one tick on.
    fn advance(
        &self,
        room: &Room<'_>,
        fall_world: &mut FallWorld,
        fallen: &mut BTreeMap<EntityId, Fallen>,
        movers: &BTreeSet<EntityId>,
    ) -> Vec<EventKind> {
        let mut settling = fallen
            .values()
            .filter(|f| f.stage == FallStage::Settling)
            .count();
        for (&id, record) in fallen.iter_mut() {
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            self.follow(entity, record);
            let groups = self.groups_of(entity);
            let before = record.stage;
            match record.stage {
                FallStage::Falling => self.swing_on(room, fall_world, record, groups),
                FallStage::Resting => {
                    if self.disturbed(room, fall_world, record, movers, groups) {
                        self.settle_again(record);
                    }
                }
                FallStage::Floating => self.float_on(entity, record),
                FallStage::Settling => {}
            }
            if record.stage == FallStage::Settling && before != FallStage::Settling {
                if settling >= SETTLING_MAX {
                    self.rest(room, fall_world, id, record, groups);
                    continue;
                }
                settling = settling.saturating_add(1);
            }
            if record.stage == FallStage::Settling {
                fall_world.gather(&room.around, record.pose.position);
                if !fall_world.has(id) {
                    let mass_kg = entity
                        .character()
                        .and_then(|c| c.collapse)
                        .unwrap_or_default()
                        .mass_kg;
                    let let_go = fall_world.let_go(
                        id,
                        record.pose,
                        record.size,
                        mass_kg,
                        record.velocity,
                        groups,
                    );
                    if !let_go {
                        self.rest(room, fall_world, id, record, groups);
                    }
                }
            }
        }
        fall_world.step();
        let mut events = Vec::new();
        for (&id, record) in fallen.iter_mut() {
            if record.stage == FallStage::Settling {
                let groups = self.world.entity(id).map(|e| self.groups_of(e));
                self.settle(
                    room,
                    fall_world,
                    id,
                    record,
                    groups.unwrap_or(Groups::EVERYWHERE),
                );
            }
            if record.stage == FallStage::Resting && !record.rested {
                record.rested = true;
                events.push(EventKind::CameToRest {
                    who: id,
                    position: record.placed().feet(),
                });
            }
        }
        events
    }

    /// A body whose entity a command put elsewhere goes there, and settles.
    fn follow(&self, entity: &Entity, record: &mut Fallen) {
        if record.walks() || entity.position == record.position {
            return;
        }
        let off = DVec3::from_array(entity.position) - DVec3::from_array(record.position);
        if !off.is_finite() {
            return;
        }
        record.pose.position = (DVec3::from_array(record.pose.position) + off).to_array();
        self.settle_again(record);
    }

    /// A body that is dragged, as a box ([`crate::drag`]): moved by `by` (x and z, metres)
    /// and turned about the world's up by `turn` degrees, then put on the ground under it and
    /// left to settle from there. The turn is refused where the turned box would meet what is
    /// solid: then it slides as it lies. `false` when neither was possible (the box would be
    /// in what is solid either way): it stays where it is. A body that floats or is on its
    /// way down is not moved: the water and its swing have it.
    pub(crate) fn drag_fallen(&mut self, id: EntityId, by: [f64; 2], turn: f64) -> bool {
        let Some(record) = self.fallen.get(&id) else {
            return false;
        };
        let Some(entity) = self.world.entity(id) else {
            return false;
        };
        let placed = record.placed();
        if record.walks() || record.stage == FallStage::Falling || !placed.is_finite() {
            return false;
        }
        let groups = self.groups_of(entity);
        if by == [0.0, 0.0] && turn == 0.0 {
            return true;
        }
        let Some(moved) = self.dragged_to(placed, by, Some(turn), groups) else {
            // The turn refused: slide as it lies, if that has room.
            return if turn != 0.0 {
                self.drag_fallen(id, by, 0.0)
            } else {
                false
            };
        };
        let feet = moved.feet();
        self.settle_at(id, moved, feet)
    }

    /// Puts the box of `id` where a drag left it ([`Sim::drag_fallen`]) and lets it settle
    /// from there; the entity follows the box, as the write of every tick does.
    fn settle_at(&mut self, id: EntityId, moved: Placed, feet: [f64; 3]) -> bool {
        let Some(mut record) = self.fallen.remove(&id) else {
            return false;
        };
        record.put(moved);
        record.position = feet;
        self.settle_again(&mut record);
        let pose = record.pose;
        self.fallen.insert(id, record);
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = feet;
        }
        // The box is a body of the fall's physics while it settles, and that body is where the
        // last tick left it: it goes where the drag put the record, at rest, or the settling
        // would read the old place back and the box would never move.
        if self.fall_world.has(id) {
            let _ = self.fall_world.teleport_still(id, pose);
        }
        true
    }

    /// The box `placed` moved by `by` and turned by `turn` degrees about the world's up, on
    /// the ground under it; `None` where it would meet what is solid, or leave the world.
    fn dragged_to(
        &self,
        placed: Placed,
        by: [f64; 2],
        turn: Option<f64>,
        groups: Groups,
    ) -> Option<Placed> {
        let mut moved = placed;
        moved.centre.x += by[0];
        moved.centre.z += by[1];
        if let Some(turn) = turn
            && turn != 0.0
            && turn.is_finite()
        {
            moved.turn = (turned(DVec3::Y, deg_to_rad(turn)) * moved.turn).normalize();
        }
        if !moved.is_finite() {
            return None;
        }
        self.with_room(|room| {
            let mut fall_world = FallWorld::default();
            let near = fall_world.gather(&room.around, moved.pose().position);
            if fall_world
                .met(&near, inside(moved.size), moved.pose(), groups)
                .is_some()
            {
                return None;
            }
            let centre = moved.centre;
            moved.lift(&|x, z| (room.read_for(centre))(x, z, centre.y));
            moved.is_finite().then_some(moved)
        })
    }

    /// Back to a body of the physics, from where it is.
    fn settle_again(&self, record: &mut Fallen) {
        record.stage = FallStage::Settling;
        record.velocity = Velocity::default();
        record.supports.clear();
        record.still = (self.tick, record.pose.position);
        record.settling_since = self.tick;
        record.tips = 0;
    }

    /// One tick of the swing: to its next place when that is free, else it settles from the
    /// last one that was.
    fn swing_on(
        &self,
        room: &Room<'_>,
        fall_world: &mut FallWorld,
        record: &mut Fallen,
        groups: Groups,
    ) {
        let at_s = self.tick.saturating_sub(record.since_tick) as f64 * DT;
        let share = (at_s / record.swing.down_s).clamp(0.0, 1.0);
        let near = fall_world.gather(&room.around, record.pose.position);
        let before = record.placed();
        let sole = record.swing.sole;
        let here = before.feet();
        let [dx, dz] = record.swing.went(at_s);
        let on = [sole[0] + dx, sole[2] + dz];
        let ground = room.read_for(DVec3::from_array(sole));
        let free = |at: [f64; 2]| {
            let (placed, lifted) = record.swing.place(share, at, ground);
            let whole = placed.is_finite()
                && lifted <= LIFT_MAX_M
                && inside_the_world(room.around.heights, &placed);
            // Before the first part whose room was looked at, the box is where it stood.
            let met = share >= ROOM_AT[0]
                && fall_world
                    .met(&near, inside(placed.size), placed.pose(), groups)
                    .is_some();
            (whole && !met).then_some(placed)
        };
        // Over an edge the ground is gone from under it.
        let under = ground(on[0], on[1], sole[1] + STEP_HEIGHT_M);
        let over_an_edge = under < here[1] - STEP_HEIGHT_M;
        let next = if over_an_edge {
            None
        } else if let Some(placed) = free(on) {
            Some((placed, false))
        } else {
            // Something is in its way: it stops going on, and falls where it is.
            free([here[0], here[2]]).map(|placed| (placed, true))
        };
        match next {
            Some((placed, stopped)) => {
                if stopped {
                    record.swing.drift = [0.0; 2];
                    record.swing.sole = [here[0], sole[1], here[2]];
                }
                if at_s > 0.0 {
                    record.velocity = moved(&before, &placed);
                }
                record.put(placed);
                if share >= 1.0 {
                    // The ground took what speed it had.
                    self.settle_again(record);
                }
            }
            None => {
                record.stage = FallStage::Settling;
                record.still = (self.tick, record.pose.position);
                record.settling_since = self.tick;
            }
        }
    }

    /// A body deep water carries: it lies along its way at the surface, where the step of the
    /// character has it, and settles where the water is shallow.
    fn float_on(&self, entity: &Entity, record: &mut Fallen) {
        let size = record.swing.size[1];
        let to = way(record.to_deg);
        let turn = (turned(axis_to(record.to_deg), std::f64::consts::FRAC_PI_2)
            * turned(DVec3::Y, deg_to_rad(record.to_deg + 180.0)))
        .normalize();
        let mut placed = Placed {
            centre: DVec3::from_array(entity.position) + to * (0.5 * size[1]),
            turn,
            size,
        };
        placed.centre.y += placed.half_height();
        record.put(placed);
        record.position = entity.position;
        let ground = self.with_room(|room| {
            let at = DVec3::from_array(entity.position);
            (room.read_for(at))(at.x, at.z, at.y)
        });
        if !self.deep([entity.position[0], ground, entity.position[2]]) {
            self.settle_again(record);
        }
    }

    /// Whether what a resting body lies on went or moved, the ground under it changed, or
    /// something that moved came onto it.
    fn disturbed(
        &self,
        room: &Room<'_>,
        fall_world: &mut FallWorld,
        record: &Fallen,
        movers: &BTreeSet<EntityId>,
        groups: Groups,
    ) -> bool {
        let stands = |id: &EntityId| self.world.entity(*id).map(stood);
        if record
            .supports
            .iter()
            .any(|(id, was)| stands(id) != Some(*was))
        {
            return true;
        }
        let placed = record.placed();
        if self
            .ground_under(&placed)
            .iter()
            .zip(&record.ground)
            .any(|(now, was)| (now - was).abs() > GROUND_MOVED_M)
        {
            return true;
        }
        let (mut lo, mut hi) = (placed.centre, placed.centre);
        for corner in placed.corners() {
            lo = lo.min(corner);
            hi = hi.max(corner);
        }
        let came: Vec<EntityId> = movers
            .iter()
            .copied()
            .filter(|id| {
                let found = self.world.entity(*id);
                found
                    .and_then(|e| crate::index::footprint(&self.world, e))
                    .is_some_and(|([x0, z0], [x1, z1])| {
                        x0 <= hi.x && x1 >= lo.x && z0 <= hi.z && z1 >= lo.z
                    })
            })
            .filter(|id| fall_world.stand(&room.around, *id))
            .collect();
        !came.is_empty()
            && fall_world
                .met(&came, inside(placed.size), placed.pose(), groups)
                .is_some()
    }

    /// The terrain under the middle and the four corners of the box that lie lowest and
    /// widest: what is compared to know that the ground moved.
    fn ground_under(&self, placed: &Placed) -> [f64; 5] {
        let height = |p: DVec3| {
            self.heights
                .as_deref()
                .and_then(|h| h.height_at(p.x, p.z))
                .unwrap_or(FALL_FLOOR_M)
        };
        let mut out = [height(placed.centre); 5];
        for (slot, corner) in out.iter_mut().skip(1).zip(placed.corners().step_by(2)) {
            *slot = height(corner);
        }
        out
    }

    /// Reads the box of a settling body after the step, and says whether it has come to rest
    /// or into deep water.
    fn settle(
        &self,
        room: &Room<'_>,
        fall_world: &mut FallWorld,
        id: EntityId,
        record: &mut Fallen,
        groups: Groups,
    ) {
        let Some((pose, velocity, sleeping)) = fall_world.read(id) else {
            self.rest(room, fall_world, id, record, groups);
            return;
        };
        let now = Placed {
            centre: DVec3::from_array(pose.position),
            turn: DQuat::from_array(pose.rotation),
            size: record.size,
        };
        if !now.is_finite() {
            // Out of the world: it stays where it last was in it.
            self.rest(room, fall_world, id, record, groups);
            return;
        }
        if at_the_floor(self.heights.as_deref(), DVec3::from_array(now.feet())) {
            // On the floor of the world: it rests where it is, on the floor. (Until 2026-12-28
            // a body whose middle was under FALL_FLOOR_M rested where it was, in the air too,
            // on a terrain lower than that.)
            self.rest(room, fall_world, id, record, groups);
            return;
        }
        record.pose = pose;
        record.velocity = velocity;
        if self.tick.saturating_sub(record.settling_since) >= SETTLING_TICKS_MAX {
            // Long enough: it rests where it is, whatever holds it or does not.
            self.rest(room, fall_world, id, record, groups);
            return;
        }
        let ground = (room.read_for(DVec3::from_array(now.feet())))(
            now.centre.x,
            now.centre.z,
            now.centre.y,
        );
        // A body at the floor of the world is under no water (as in `fall`): the water over
        // the terrain over it is nothing to it, and it is not lifted to that surface. Its
        // feet say whether it is there, not its middle: a body stood on its end there has
        // its middle a metre over the floor.
        let depth = if at_the_floor(self.heights.as_deref(), DVec3::from_array(now.feet())) {
            None
        } else {
            Waters::depth_with(
                &self.water,
                &self.runoff,
                now.centre.x,
                now.centre.z,
                ground,
            )
        };
        if refused(depth) && depth.is_some_and(|d| ground + d > now.centre.y) {
            fall_world.take(id);
            record.stage = FallStage::Floating;
            record.velocity = Velocity::default();
            return;
        }
        if (now.centre - DVec3::from_array(record.still.1)).length() > STILL_M {
            record.still = (self.tick, pose.position);
        }
        if !(sleeping || self.tick.saturating_sub(record.still.0) >= STILL_TICKS) {
            return;
        }
        let on_end = now.up().y.abs() > ON_END && record.fall != SLUMP;
        if on_end && record.tips < TIPS_MAX {
            record.tips = record.tips.saturating_add(1);
            record.still = (self.tick, pose.position);
            fall_world.tip(id, tipping(&now, record.to_deg));
            return;
        }
        self.rest(room, fall_world, id, record, groups);
    }

    /// The body comes to rest where it is: it leaves the physics and remembers what it lies on.
    fn rest(
        &self,
        room: &Room<'_>,
        fall_world: &mut FallWorld,
        id: EntityId,
        record: &mut Fallen,
        groups: Groups,
    ) {
        fall_world.take(id);
        record.stage = FallStage::Resting;
        record.velocity = Velocity::default();
        let placed = record.placed();
        let near = fall_world.gather(&room.around, record.pose.position);
        let around = placed.size.map(|v| 0.5 * v + SUPPORT_M);
        record.supports = near
            .iter()
            .filter(|id| {
                fall_world
                    .met(std::slice::from_ref(id), around, placed.pose(), groups)
                    .is_some()
            })
            .filter_map(|id| Some((*id, stood(self.world.entity(*id)?))))
            .take(SUPPORTS_MAX)
            .collect();
        record.ground = self.ground_under(&placed);
    }

    /// Writes where every fallen body is: the position of its entity, and what is met of it.
    fn write_fallen(&mut self) {
        self.fallen_writes = self.fallen_writes.saturating_add(self.fallen.len() as u64);
        for (id, record) in &mut self.fallen {
            let placed = record.placed();
            if !record.walks()
                || self
                    .world
                    .entity(*id)
                    .is_none_or(|e| e.position != record.position)
            {
                record.position = placed.feet();
            }
            let at = DVec3::from_array(record.position);
            let up = placed.up();
            let laid = Laid {
                sole: (placed.centre - up * (0.5 * placed.size[1]) - at).to_array(),
                up: up.to_array(),
                front: (placed.turn * DVec3::NEG_Z).to_array(),
                size: placed.size,
            };
            if let Some(entity) = self.world.entity_mut(*id) {
                entity.position = record.position;
            }
            if let Some(body) = self.bodies.get_mut(id) {
                body.posture.laid = Some(laid);
                body.vaulting = None;
                body.climbing = None;
                if !record.walks() {
                    body.velocity = [0.0; 3];
                    body.grounded = true;
                    body.swimming = false;
                }
            }
        }
    }

    /// After a take-over: the solids it touched (`None`: any of them) are read again, and a
    /// resting body that has lost one it lay on, or has one over it now, settles again.
    pub(crate) fn falls_after_change(&mut self, touched: Option<&[EntityId]>) {
        self.stand_risen();
        if self.falls_given {
            return;
        }
        match touched {
            Some(ids) => ids.iter().for_each(|id| self.fall_world.forget(*id)),
            None => self.fall_world.forget_all(),
        }
        if self.fallen.is_empty() {
            return;
        }
        let mut fallen = std::mem::take(&mut self.fallen);
        let mut fall_world = std::mem::take(&mut self.fall_world);
        self.with_room(|room| {
            for (id, record) in &mut fallen {
                if record.stage != FallStage::Resting {
                    continue;
                }
                let Some(entity) = self.world.entity(*id) else {
                    continue;
                };
                let groups = self.groups_of(entity);
                let movers: BTreeSet<EntityId> = match touched {
                    Some(ids) => ids.iter().copied().collect(),
                    None => fall_world
                        .gather(&room.around, record.pose.position)
                        .into_iter()
                        .collect(),
                };
                // What it lay on may have another shape in the same place.
                let placed = record.placed();
                let around = placed.size.map(|v| 0.5 * v + SUPPORT_M);
                let lost = record.supports.iter().any(|(on, _)| {
                    movers.contains(on)
                        && !(fall_world.stand(&room.around, *on)
                            && fall_world
                                .met(std::slice::from_ref(on), around, placed.pose(), groups)
                                .is_some())
                });
                if lost || self.disturbed(room, &mut fall_world, record, &movers, groups) {
                    self.settle_again(record);
                }
            }
        });
        // Nothing falls: what was looked at is not kept.
        if !any_moves(&fallen) {
            fall_world.clear();
        }
        self.fall_world = fall_world;
        self.fallen = fallen;
    }

    /// Discs along the axis of the fallen body of `id`, for the sweep of a door; `None` when it
    /// has not fallen.
    pub(crate) fn fallen_discs(&self, id: EntityId) -> Option<Vec<gamecraft_world::Disc>> {
        let placed = self.fallen.get(&id).filter(|f| !f.walks())?.placed();
        let [across, length, thick] = placed.size;
        let radius_m = 0.5 * across.min(length).max(thick);
        let foot = placed.centre - placed.up() * (0.5 * length);
        let half = placed.half_height();
        let count = (length / radius_m.max(SKIN_M)).ceil().clamp(1.0, 64.0) as usize;
        Some(
            (0..=count)
                .map(|n| {
                    let along = radius_m.min(0.5 * length)
                        + (length - 2.0 * radius_m.min(0.5 * length)) * n as f64 / count as f64;
                    let at = foot + placed.up() * along;
                    gamecraft_world::Disc {
                        centre: [at.x, at.y - half, at.z],
                        radius_m,
                        height_m: 2.0 * half,
                    }
                })
                .collect(),
        )
    }

    /// Writes where every body that has come to rest lies into the document of the running
    /// world, as a kept world keeps it (`character.lies`).
    pub(crate) fn keep_falls_in_document(&mut self) {
        for (id, record) in &self.fallen {
            if record.stage == FallStage::Floating {
                continue;
            }
            if let Some(character) = self.world.entity_mut(*id).and_then(Entity::character_mut) {
                character.lies = Some(Lies {
                    // The engine's own is named too: where the head lies may be another way
                    // than the one it went, once the body settled.
                    fall: Some(record.fall.clone()),
                    on: record.lies,
                    at: record.pose.position,
                    rotation: record.pose.rotation,
                    size: record.size,
                });
            }
        }
    }

    /// Lays the characters whose body a take-over made where the document they came from had
    /// them lie ([`Sim::keep_falls_in_document`]): at rest, with nothing said.
    pub(crate) fn restore_falls(&mut self, kept: Vec<(EntityId, Lies)>) {
        for (id, lies) in kept {
            let Some(entity) = self.world.entity(id).filter(|e| e.is_down()) else {
                continue;
            };
            let Some(character) = entity.character().filter(|c| c.collapse.is_some()) else {
                continue;
            };
            let placed = Placed {
                centre: DVec3::from_array(lies.at),
                turn: DQuat::from_array(lies.rotation),
                size: lies.size,
            };
            let own = match lies.fall.as_deref() {
                // A file that keeps no name: the engine's own, by where its head lies.
                None => true,
                Some(name) => !names_a_fall(&self.world, entity, name),
            };
            let mut record = Fallen {
                since_tick: self.tick,
                fall: lies
                    .fall
                    .unwrap_or_else(|| own_name(&placed, entity, character)),
                own,
                to_deg: gamecraft_math::yaw_of(placed.up().x, placed.up().z)
                    .unwrap_or(entity.rotation_y_deg),
                lies: lies.on,
                stage: FallStage::Resting,
                size: lies.size,
                pose: placed.pose(),
                velocity: Velocity::default(),
                rested: true,
                supports: Vec::new(),
                ground: self.ground_under(&placed),
                swing: Swing {
                    sole: entity.position,
                    yaw_deg: entity.rotation_y_deg,
                    to_deg: entity.rotation_y_deg,
                    end_yaw_deg: entity.rotation_y_deg,
                    tilt_deg: [0.0; 2],
                    size: [lies.size; 2],
                    drift: [0.0; 2],
                    down_s: OWN_DOWN_S,
                },
                still: (self.tick, lies.at),
                settling_since: self.tick,
                tips: 0,
                position: entity.position,
            };
            let mut fall_world = std::mem::take(&mut self.fall_world);
            let groups = self.groups_of(entity);
            self.with_room(|room| self.rest(room, &mut fall_world, id, &mut record, groups));
            fall_world.clear();
            self.fallen.insert(id, record);
        }
        self.write_fallen();
    }

    /// Feeds everybody that has fallen to `hasher`, under a mark of its own and only while
    /// there is anybody: where the box is and how it moves, the fall, and what decides when it
    /// rests. What it lies on is left out: it follows.
    pub(crate) fn hash_fallen(&self, hasher: &mut StateHasher) {
        if self.fallen.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_FALLEN);
        hasher.write_u64(self.fallen.len() as u64);
        for (id, f) in &self.fallen {
            hasher.write_u64(id.0);
            hasher.write_u64(f.since_tick);
            hasher.write_str(&f.fall);
            hasher.write_bool(f.own);
            hasher.write_str(f.lies.name());
            hasher.write_str(f.stage.name());
            hasher.write_bool(f.rested);
            hasher.write_u64(u64::from(f.tips));
            hasher.write_u64(f.still.0);
            if f.stage == FallStage::Settling {
                // The bound follows from the state only while it can still end the settling.
                hasher.write_u64(f.settling_since);
            }
            let s = &f.swing;
            let numbers = [f.to_deg, s.yaw_deg, s.to_deg, s.end_yaw_deg, s.down_s];
            for v in numbers
                .iter()
                .chain(&f.size)
                .chain(&f.pose.position)
                .chain(&f.pose.rotation)
                .chain(&f.velocity.linear)
                .chain(&f.velocity.angular)
                .chain(&f.still.1)
                .chain(&f.position)
                .chain(&s.sole)
                .chain(&s.tilt_deg)
                .chain(&s.drift)
                .chain(s.size.iter().flatten())
            {
                hasher.write_f64(*v);
            }
        }
    }
}

/// The engine's own fall that ends as `placed` lies, by where its head lies: for a kept world
/// that keeps no name of one.
fn own_name(placed: &Placed, entity: &Entity, character: &Character) -> String {
    let up = placed.up();
    if up.y.abs() > ON_END && placed.size[1] < character.height_m {
        return SLUMP.to_owned();
    }
    let side = side_of(entity.rotation_y_deg, up.x, up.z).unwrap_or(BodySide::Back);
    format!("fall_{}", side.name())
}

/// Whether the model of `entity` names a fall called `name`: a clip with a `fall` block.
fn names_a_fall(world: &World, entity: &Entity, name: &str) -> bool {
    entity
        .model()
        .and_then(|model| world.model_clips(&model.asset))
        .is_some_and(|clips| {
            clips
                .iter()
                .any(|clip| clip.name == name && clip.fall.is_some())
        })
}

/// The distance from `eye` to the nearest point of the axis of a fallen body whose character is
/// at `position`: what a hand reaches it by.
pub(crate) fn reach_to(posture: &Posture, position: [f64; 3], eye: [f64; 3]) -> Option<f64> {
    let laid = posture.laid.as_ref()?;
    let (from, eye) = (
        DVec3::from_array(laid.at(position, 0.0)),
        DVec3::from_array(eye),
    );
    let along = (eye - from).dot(DVec3::from_array(laid.up));
    let nearest = DVec3::from_array(laid.at(position, along.clamp(0.0, laid.size[1])));
    let far = (eye - nearest).length();
    far.is_finite().then_some(far)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Health, Terrain, TerrainSource};

    /// A flat world with one character that has `collapse`, on its feet, one tick in.
    fn live_man(collapse: Collapse) -> (Sim, EntityId) {
        let mut world = World::new("hostile", 5);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let mut character = Character::falling();
        character.collapse = Some(collapse);
        let id = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![
                    Component::Character(character),
                    Component::Health(Health {
                        max: 100.0,
                        current: 100.0,
                        armor: 0.0,
                        blood_volume_ml: None,
                        bleed_down_share: None,
                        incapacitation: None,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        (sim, id)
    }

    /// Downs it by a command, as `entity.set_component` does.
    fn kill(sim: &mut Sim, id: EntityId) {
        let mut next = sim.world().clone();
        next.entity_mut(id)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(next).unwrap();
    }

    /// Whether every number of a record is a number.
    fn sound(f: &Fallen) -> bool {
        let mut numbers: Vec<f64> = Vec::new();
        numbers.extend(f.size);
        numbers.extend(f.pose.position);
        numbers.extend(f.pose.rotation);
        numbers.extend(f.velocity.linear);
        numbers.extend(f.velocity.angular);
        numbers.extend(f.position);
        numbers.extend(f.swing.sole);
        numbers.extend(f.swing.tilt_deg);
        numbers.extend(f.swing.drift);
        numbers.extend(f.swing.size.iter().flatten().copied());
        numbers.extend([
            f.to_deg,
            f.swing.yaw_deg,
            f.swing.end_yaw_deg,
            f.swing.down_s,
        ]);
        numbers.iter().all(|v| v.is_finite())
    }

    #[test]
    fn a_momentum_that_is_not_a_number_carries_nobody_on() {
        let (mut sim, id) = live_man(Collapse::default());
        sim.note_struck(id, [f64::NAN, f64::INFINITY, -f64::NAN]);
        kill(&mut sim, id);
        sim.step(600);
        let f = sim.fallen(id).expect("it fell");
        assert!(sound(f), "{f:?}");
        assert_eq!(f.stage, FallStage::Resting);
        assert!(
            sim.world()
                .entity(id)
                .is_some_and(|e| e.position.iter().all(|v| v.is_finite()))
        );
    }

    #[test]
    fn a_velocity_that_is_not_a_number_is_nobodys_drift() {
        let (mut sim, id) = live_man(Collapse::default());
        for body in sim.bodies.values_mut() {
            body.velocity = [f64::NAN; 3];
        }
        let going = sim
            .going(
                sim.world().entity(id).unwrap(),
                Some(DVec3::new(1.0, 0.0, 0.0)),
                [0.0; 3],
            )
            .expect("it has the block and stands on its feet");
        assert!(!going.moving);
        assert!(going.drift.iter().all(|v| v.is_finite()), "{going:?}");
        assert!(going.sole.iter().all(|v| v.is_finite()));
    }

    /// What a server says of the man of [`live_man`], hit from the north so that his head goes
    /// south: the engine's own `fall_back`, in the box that fall ends in.
    fn said() -> FallSaid {
        FallSaid {
            since_tick: 1,
            fall: "fall_back".into(),
            own: true,
            to_deg: 180.0,
            yaw_deg: 0.0,
            lies: LiesOn::Supine,
            size: [0.42, 1.8, CORPSE_THICKNESS_M],
            down_s: OWN_DOWN_S,
            began_prone: false,
            began_in: [0.42, 1.8, CORPSE_THICKNESS_M],
        }
    }

    /// The record of [`said`] at rest: on its back, its chest to the sky, its head end to the
    /// south, its sole end at the origin and the box on the ground.
    fn given_rest() -> Fallen {
        Fallen::given(
            &said(),
            FallStage::Resting,
            Pose {
                position: [0.0, 0.125, 0.9],
                rotation: turned(DVec3::X, deg_to_rad(90.0)).to_array(),
            },
            Velocity::ZERO,
        )
    }

    /// Downs it by a command, as `entity.set_component` does; `heal` stands it up again.
    fn heal(sim: &mut Sim, id: EntityId) {
        let mut next = sim.world().clone();
        next.entity_mut(id)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 100.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(next).unwrap();
    }

    /// Whether two places are the same to a nanometre.
    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn a_simulation_whose_falls_are_given_makes_none_and_holds_what_its_host_writes() {
        let (mut sim, id) = live_man(Collapse::default());
        assert!(!sim.falls_given());
        sim.set_falls_given(true);
        kill(&mut sim, id);
        sim.step(30);
        assert!(
            sim.fallen(id).is_none(),
            "a client never chooses a fall: {:?}",
            sim.fallen(id)
        );
        // The server's word: it lies at rest.
        assert!(sim.give_fall(id, &given_rest()));
        assert_eq!(
            sim.fallen(id).expect("the record is held").stage,
            FallStage::Resting
        );
        // The entity is where the box has its feet, and its body lies in the box.
        let feet = [0.0, 0.0, 0.0];
        assert!(
            near(sim.world().entity(id).unwrap().position, feet),
            "{:?}",
            sim.world().entity(id).unwrap().position
        );
        let laid = sim
            .body(id)
            .and_then(|body| body.posture.laid.as_ref())
            .expect("it lies");
        assert!((laid.up[2] - 1.0).abs() < 1e-9, "{}", laid.up[2]);
        // No tick moves it, settles it or rests it again: the host's word is where it lies.
        sim.step(300);
        let record = sim.fallen(id).expect("still held");
        assert_eq!(record.stage, FallStage::Resting);
        assert_eq!(record.pose.position, given_rest().pose.position);
        assert!(near(sim.world().entity(id).unwrap().position, feet));
        // The server says it holds nothing of it any more.
        sim.take_fall(id);
        assert!(sim.fallen(id).is_none());
        assert!(sim.body(id).unwrap().posture.laid.is_none());
    }

    #[test]
    fn a_given_record_moves_only_as_its_host_moves_it() {
        let (mut sim, id) = live_man(Collapse::default());
        sim.set_falls_given(true);
        kill(&mut sim, id);
        sim.step(2);
        // Falling: upright where it stood, as the swing begins.
        let start = Fallen::given(
            &said(),
            FallStage::Falling,
            Pose {
                position: [0.0, 0.9, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            Velocity::ZERO,
        );
        assert!(sim.give_fall(id, &start));
        sim.step(10);
        let held = sim.fallen(id).expect("held");
        assert_eq!(held.stage, FallStage::Falling);
        assert_eq!(held.pose.position, [0.0, 0.9, 0.0], "nothing swung it");
        assert_eq!(held.since_tick, said().since_tick);
        // The host writes where the server has it now.
        let midway = Fallen::given(
            &said(),
            FallStage::Settling,
            given_rest().pose,
            Velocity {
                linear: [0.0, -0.5, 0.0],
                angular: [0.0; 3],
            },
        );
        assert!(sim.give_fall(id, &midway));
        assert_eq!(sim.fallen(id).unwrap().stage, FallStage::Settling);
        // Left there, it never comes to rest by itself, nor moves.
        sim.step(600);
        let held = sim.fallen(id).expect("held");
        assert_eq!(held.stage, FallStage::Settling);
        assert_eq!(held.pose.position, given_rest().pose.position);
    }

    #[test]
    fn a_simulation_that_makes_its_own_falls_takes_none() {
        let (mut sim, id) = live_man(Collapse::default());
        kill(&mut sim, id);
        assert!(!sim.give_fall(id, &given_rest()), "it makes its own");
        sim.step(3);
        let own = sim.fallen(id).expect("it fell by itself").clone();
        assert_eq!(own.stage, FallStage::Falling);
        sim.take_fall(id);
        assert!(
            sim.fallen(id).is_some(),
            "a record the simulation made is not the host's to take"
        );
    }

    #[test]
    fn a_simulation_that_makes_its_own_falls_again_drops_what_was_given() {
        let (mut sim, id) = live_man(Collapse::default());
        sim.set_falls_given(true);
        kill(&mut sim, id);
        sim.step(2);
        assert!(sim.give_fall(id, &given_rest()));
        sim.set_falls_given(false);
        assert!(sim.fallen(id).is_none());
        assert!(sim.body(id).unwrap().posture.laid.is_none());
        sim.step(5);
        assert_eq!(
            sim.fallen(id).expect("it falls by itself now").stage,
            FallStage::Falling
        );
    }

    #[test]
    fn what_a_server_says_of_a_record_makes_that_record_again() {
        let (mut sim, id) = live_man(Collapse::default());
        kill(&mut sim, id);
        sim.step(600);
        let own = sim.fallen(id).expect("at rest").clone();
        assert_eq!(own.stage, FallStage::Resting);
        let again = Fallen::given(&FallSaid::of(&own), own.stage, own.pose, own.velocity);
        assert_eq!(again.since_tick, own.since_tick);
        assert_eq!(again.fall, own.fall);
        assert_eq!(again.own, own.own);
        assert_eq!(again.to_deg, own.to_deg);
        assert_eq!(again.lies, own.lies);
        assert_eq!(again.stage, own.stage);
        assert_eq!(again.size, own.size);
        assert_eq!(again.pose.position, own.pose.position);
        assert_eq!(again.velocity.linear, own.velocity.linear);
        assert_eq!(again.down_s(), own.down_s());
        assert_eq!(again.began_prone(), own.began_prone());
        assert_eq!(again.began_in(), own.began_in());
        for (x, y) in again.pose.rotation.iter().zip(own.pose.rotation) {
            let same = (x - y).abs() < 1e-12 || (x + y).abs() < 1e-12;
            assert!(same, "{x} against {y}");
        }
        // It lies as the simulation has it: the same feet, the same sole.
        let (a, b) = (again.placed(), own.placed());
        for (x, y) in a.feet().iter().zip(b.feet()) {
            assert!((x - y).abs() < 1e-9, "{} against {}", x, y);
        }
        assert!((a.up() - b.up()).length() < 1e-9);
    }

    #[test]
    fn a_fall_that_is_not_a_number_is_made_safe_and_no_name_is_trusted() {
        let wild = FallSaid {
            to_deg: f64::NAN,
            yaw_deg: f64::INFINITY,
            size: [f64::NAN, 1.0e300, -5.0],
            down_s: f64::NAN,
            began_in: [0.0; 3],
            ..said()
        };
        let record = Fallen::given(
            &wild,
            FallStage::Resting,
            Pose {
                position: [f64::NAN; 3],
                rotation: [0.0; 4],
            },
            Velocity {
                linear: [f64::INFINITY; 3],
                angular: [f64::NEG_INFINITY; 3],
            },
        );
        assert!(sound(&record), "{record:?}");
        assert_eq!(record.to_deg, 0.0);
        assert_eq!(
            record.size,
            [FALL_BOX_MIN_M, FALL_BOX_MAX_M, FALL_BOX_MIN_M]
        );
        assert_eq!(record.down_s(), OWN_DOWN_S);
        assert_eq!(record.pose.position, [0.0; 3]);
        assert_eq!(record.pose.rotation, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(record.velocity.linear, [0.0; 3]);
        // A swing out of the range is held into it.
        let held = FallSaid {
            down_s: 30.0,
            ..said()
        }
        .sane();
        assert_eq!(held.down_s, FALL_DOWN_MAX_S);
        // A name no model names is the engine's own, by where the head lies.
        let (mut sim, id) = live_man(Collapse::default());
        sim.set_falls_given(true);
        kill(&mut sim, id);
        sim.step(2);
        let stray = FallSaid {
            fall: "a_clip_of_nobody".into(),
            own: false,
            ..said()
        };
        assert!(sim.give_fall(
            id,
            &Fallen::given(
                &stray,
                FallStage::Resting,
                given_rest().pose,
                Velocity::ZERO
            )
        ));
        let held = sim.fallen(id).expect("held");
        assert!(held.own, "{}", held.fall);
        assert_eq!(held.fall, "fall_back");
    }

    #[test]
    fn a_given_record_leaves_when_its_character_is_up_again_and_the_body_is_not_moved() {
        let (mut sim, id) = live_man(Collapse::default());
        sim.set_falls_given(true);
        kill(&mut sim, id);
        sim.step(2);
        assert!(sim.give_fall(id, &given_rest()));
        let before = sim.world().entity(id).unwrap().position;
        heal(&mut sim, id);
        sim.step(3);
        assert!(sim.fallen(id).is_none());
        assert!(sim.body(id).unwrap().posture.laid.is_none());
        // A simulation that makes its own falls stands a risen character on the nearest free
        // ground; one whose falls are given leaves it where its host has it.
        assert!(near(sim.world().entity(id).unwrap().position, before));
        // Nor does it take a fall for one that is up.
        assert!(!sim.give_fall(id, &given_rest()));
    }
    /// Sixty-four bodies down, each told its record once: the records are written once, not once
    /// per record given (a write rewrites every record the simulation holds). Until 2026-12-27
    /// `give_fall` wrote all of them for each one given, every tick: 4096 writes for 64 bodies.
    #[test]
    fn sixty_four_bodies_given_their_records_write_them_once() {
        let mut world = World::new("hostile", 11);
        world.terrain = Some(Terrain {
            size_m: 256.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let mut ids = Vec::new();
        for n in 0..64 {
            let at = [2.0 * (n % 8) as f64, 0.0, 2.0 * (n / 8) as f64];
            ids.push(
                world
                    .add_entity(EntityDraft {
                        name: format!("man{n}"),
                        position: at,
                        components: vec![
                            Component::Character(Character::falling()),
                            Component::Health(Health {
                                max: 100.0,
                                current: 0.0,
                                armor: 0.0,
                                blood_volume_ml: None,
                                bleed_down_share: None,
                                incapacitation: None,
                            }),
                        ],
                        ..EntityDraft::default()
                    })
                    .unwrap(),
            );
        }
        let mut sim = Sim::new(world).unwrap();
        sim.set_falls_given(true);
        sim.step(1);
        let falls: BTreeMap<EntityId, Fallen> = ids
            .iter()
            .map(|id| {
                let mut record = given_rest();
                record.position = [
                    2.0 * ((id.0 - 1) % 8) as f64,
                    0.0,
                    2.0 * ((id.0 - 1) / 8) as f64,
                ];
                (*id, record)
            })
            .collect();
        let before = sim.fallen_writes();
        sim.give_falls(falls);
        assert_eq!(
            sim.fallen_writes() - before,
            64,
            "each record written once, not 64 times"
        );
        assert_eq!(sim.all_fallen().len(), 64);
    }
}
