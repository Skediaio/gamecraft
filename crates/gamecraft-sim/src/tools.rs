//! Tools (`docs/design/soil.md`, *Tools*): the cutting edges that dig ground while the world
//! plays.
//!
//! A **tool** is data of the entity ([`gamecraft_world::Tool`]: its cutting edge in the
//! entity's own frame, a bucket or a blade, what it holds and when it lets it go); this
//! module is the running world's side of it. Each tick, before the physics steps, for the
//! buckets and blades in id order and then for the bodies (a body is read after every bucket
//! of the tick has let go):
//!
//! - **Who moves the edge.** The edge is where the entity's body has it. While a drive of
//!   the chain it hangs from is going somewhere (an actuator with an axis or with a target
//!   it has not reached, a motor), the edge goes the way the drives together send it: their
//!   commanded speeds through the chain's kinematics. Else, when the body the chain ends at
//!   (a machine driving, a falling body)
//!   carries the edge along, it goes as that body does. Else, in a chain drives hold, the
//!   edge stands still: what the solver reads of such a chain's speed is its settling, not a
//!   way. A chain without a drive goes as it is carried or as it falls, by what is measured.
//! - **The way.** Its *way* is the ground it is about to pass over: the band from where its
//!   edge was to where the edge ends the tick (cut to where the edge began left a bucket
//!   pushing into each tick's floor), the strip one cell ahead of it at the edge's height,
//!   the face before the body and the floor under it. Every sample of the soil layer's grid
//!   on the way that stands above the lowest of these is cut down to it
//!   ([`gamecraft_world::World::soil_lower`]): loose soil first, then the firm ground. The
//!   face is cut before the body's collider reaches it, so a bucket's box neither rides up
//!   the ground its edge has not passed nor chafes against it while the tool stands in it.
//!   The floor under the body is the body's own bottom: for a box, the lowest point of its
//!   downward faces straight over each sample ([`box_floor`]), a cell beyond the sides of a
//!   face that lies near level, so the mesh does not rise into them (cut to the edge's
//!   height, a block as deep as its edge took 3.2 m³ for one scoop). A tool that moves
//!   cuts [`TOOL_CUT_CLEARANCE_M`] under what is in the ground, and only there: an edge
//!   scraping the very floor it cut rang on its hinge. A tool that stands still has the face
//!   before its *facing* (from the body's base toward the middle of its edge) for its way:
//!   the ground yields where the edge has sunk, within what the tool can push with, and
//!   nothing more.
//! - **The resistance.** What the edge meets is the soil's resistance to cutting as a
//!   pressure over the edge: `cut_resistance_mpa` times the edge's length times the depth
//!   of the deepest point of its way below the ground. The depth is read where the edge is
//!   itself and one cell beyond the face, the ground the face is about to reach (the loose
//!   soil where any lies, else the soil of the firm ground): a tool in the trench it made
//!   meets the depth it is cutting through, tick after tick, not only on the ticks a sample
//!   of the grid comes within its face.
//! - **The capacity.** What moves the edge is the chain of joints it hangs from, read
//!   through the kinematics of that chain as the drive's limits seen at the edge: for every
//!   actuated joint, the moment arm of the edge's midpoint about a hinge's axis (or a
//!   slider's axis share along the way) turns its torque or force limit into a force at the
//!   edge, and together they are what the tool can push with along its way: a drive going
//!   somewhere pushes along the way only when its own motion is, and one holding its place
//!   with all it has. The joint's
//!   contact impulse is not read instead: a cutting edge has no contact to read once the
//!   ground ahead of it is cut, and every tool hangs from its machine through joints.
//! - **Cut or hold.** Resistance within the capacity: the way is cut. Above it: nothing is
//!   cut, the actuators of the chain are commanded to hold where they are, and the tool is
//!   **stalled** ([`ToolRead::stalled`]): rock stalls a bucket that sand lets pass. A way
//!   that comes out of the ground is never held: steeper than the plane the ground breaks
//!   along up to its surface (45 degrees less half its angle of repose), it lifts what lies
//!   on the tool; pressed down against its drives, the ground still carries it
//!   ([`crate::physics::Physics::bear_at`]). Held by the depth it stood at (until
//!   2026-12-24), a bucket sunk in firm ground stayed there for good, whatever its boom was
//!   asked. The ground holds the edge back in two cases: a tool that is held (stalled, or
//!   full), and one that something else than its own drives carries in (a blade on a body
//!   that falls or is driven, a bucket whose machine tips over). It is dry resistance, against the way the
//!   edge really moves, with the resistance or what stops the edge, whichever is less, and
//!   the solver works it out with the joints
//!   ([`crate::physics::Physics::resist_at`]).
//! - **What becomes of the ground.** A bucket keeps what it cuts as its `load`, up to its
//!   capacity; past it, and for a blade, the soil is set down one cell ahead of the face, as
//!   a ridge the tool pushes. A full bucket digs no more: the face before it is left, and
//!   while its edge and its body still make room for themselves (a curl that goes on, a
//!   lift out of the trench) what they take is a ridge before it, as a blade's. A bucket
//!   tilted past its dump angle lets its load go over [`TOOL_DUMP_TICKS`], under its opening,
//!   as a heap. A body weighs its load ([`crate::physics::Physics::weigh`]): a full bucket
//!   raises the boom's torque.
//! - **The ground follows.** What was set down is settled over the cells round it, so a
//!   ridge and a heap stand at their angle of repose; the ground a tick moved is rebuilt in
//!   place ([`gamecraft_world::World::reground_soil`]) and the terrain collider made again.
//! - **A body carries** (`kind: body`, since 2026-12-21; *Bodies that carry*): it cuts
//!   nothing. A bucket that dumps over its footprint fills its `load`, up to its capacity;
//!   what it cannot hold falls to the ground beyond its tail. Tipped by an actuator past its
//!   tip angle with the tail the low side, it lets its load out through the tail over a
//!   second ([`TOOL_BODY_DUMP_TICKS`]). Its body weighs its load, so a laden truck sits
//!   lower on its springs and accelerates less.
//! - **A load presses, and spills** (since 2026-12-21; *Bodies that carry*). The walls of a
//!   bucket or a body stand [`gamecraft_world::Tool::wall_m`] above its floor, by default as
//!   high as they hold its capacity level; what the load carries above them is a heap. In
//!   the body's frame the load lies under an effective gravity, gravity less the body's
//!   horizontal acceleration ([`press_of`]): the slope it sees is the floor's tilt and the
//!   lateral acceleration over gravity together. A free surface of loose soil holds while
//!   that slope is at most the tangent of its angle of repose (Coulomb's criterion, the
//!   standard approximation of a heap); past it the heap goes over the side it presses on
//!   most, a [`TOOL_SPILL_TICKS`]'th of it a tick ([`Sim::spill_heap`]), beside that wall.
//!   A body's tail is a side without a wall: past the soil's slope that way the whole load
//!   leaves through it, as a tip does. A bucket's lip holds to its dump angle: it digs with
//!   its lip low.
//! - **A tipped load lands as a heap.** What leaves a body's tail, a wall or a bucket's
//!   opening falls from its height and piles where it lands: each tick's share is laid as
//!   that share of the cone of the whole load at the soil's angle of repose
//!   ([`gamecraft_world::World::soil_pour_heap`]; [`heap_beyond`], [`heap_reach_m`]), so the
//!   heap grows as that cone, taller and narrower than the strip a tip used to lay down.
//!   The slump pass runs over it every tick and stays the one authority on slopes.
//! - **Nothing is hidden**: [`Sim::tool`] and [`Sim::tools`] say of each tool where its edge
//!   is, how deep its way lies below the ground, what it met, what it could push with,
//!   whether it is stalled, and what it cut, carried, pushed, received, dumped and spilled in
//!   the last tick, and how its load presses on its walls.
//! - **The hash.** Under a mark of its own, only while there is a tool: what each keeps
//!   (how long it stalled, what it lets go, its load) and the soil layer as it stands, which
//!   a world without tools hashes as it did before they existed, and a world where nothing
//!   spills as it did before spills were.

use gamecraft_math::{
    DQuat, DVec3, Portable, StateHasher, deg_to_rad, rad_to_deg, wrap_deg_signed,
};
use gamecraft_world::joint::JointKind;
use gamecraft_world::limits::ACTUATOR_CHAIN_MAX;
use gamecraft_world::{Component, Entity, EntityId, Footprint, Ground, Soil, SoilLoad, ToolKind};
use std::collections::{BTreeMap, BTreeSet};

use crate::derived::Derived;
use crate::physics::{Pose, Velocity};
use crate::{DT, GRAVITY_MPS2, Sim, settle_soil_keeping_off};

/// Marks what the tools keep in the state hash, written only while there is one.
pub const HASH_MARK_TOOLS: u64 = 0x7001_7001_70D1_0001;

/// Marks a tool's spill in progress in the hash (a world where nothing spills hashes as it
/// did before spills were).
pub const HASH_MARK_SPILLING: u8 = 0x5B;

/// Below this speed, metres per second, an edge is taken to stand still: it has no way and
/// cuts nothing; it meets only what it is buried in. A body at rest is not exactly still.
pub const TOOL_STILL_MPS: f64 = 0.002;

/// How far ahead of its end-of-tick position an edge's way reaches, in cells: one, so the
/// ground the edge is about to meet is cut to it before the body's collider reaches it.
pub const TOOL_LOOKAHEAD_CELLS: f64 = 1.0;

/// Most points along an edge its own burial is read at.
pub const TOOL_EDGE_SAMPLES_MAX: usize = 64;

/// Least moment arm of the edge about a joint's axis, metres, and least share of a slider's
/// axis along the way, for a joint to take part in the motion: below it the joint does not
/// move the edge along its way and neither limits nor drives it.
pub const TOOL_ARM_MIN: f64 = 1e-3;

/// The least moment arm the capacity reads a hinge's limit over, metres: an edge passing
/// near a hinge's axis does not turn its torque into an unbounded force. Below a fifth of a
/// metre, a bucket curling on 2 m cells read its capacity swing from 0.3 to 180 MN from tick
/// to tick, and was almost never held (2026-12-21). A slider's share of its axis is floored
/// by the same number, as a share.
pub const TOOL_ARM_FLOOR_M: f64 = 0.2;

/// What a full bucket may push before it as a ridge in a tick, as a share of what it holds:
/// a tenth, six times its own volume a second. A full bucket whose way would take more is
/// held instead: it cannot carry the ridge (on 2 m cells a full bucket that curled on pushed
/// 9 to 25 m³ in ten ticks, 2026-12-21).
pub const TOOL_FULL_PUSH_SHARE: f64 = 0.1;

/// How fast the ground under a body that stands on its own (a chassis, an undercarriage, a
/// vehicle on its wheels) may rise in a tick through what a tool sets down, metres a second:
/// a ridge or a dump that would raise it faster is set down elsewhere or not at all, and the
/// slump pass sends nothing under it. Ground that rose by metres under a machine's tracks
/// in a tick threw the machine (Spoilbank, 2026-12-21).
pub const TOOL_GROUND_RISE_MPS: f64 = 0.05;

/// The share of an edge's speed the body the chain ends at (the head: a machine driving, a
/// falling body) may account for at most, for the tool to be held to its chain's capacity:
/// a tool the head carries along its way, within this tenth of its speed, is held by the
/// chain's momentum alone.
pub const TOOL_DRIVEN_MIN_SHARE: f64 = 0.1;

/// How far from its target an actuator of a hinge may be, degrees, for the tool it moves to
/// count as holding still: nearer than that it arrives along its braking curve, and what is
/// asked of it from then on is its droop alone.
pub const TOOL_DRIVE_ARRIVED_DEG: f64 = 0.5;

/// [`TOOL_DRIVE_ARRIVED_DEG`] for a slider, metres.
pub const TOOL_DRIVE_ARRIVED_M: f64 = 0.005;

/// How far from its target an actuator of a hinge is at least, degrees, for a tool in the
/// ground to count as ordered out of it: a held arm gives about one under a machine that
/// leans on it.
pub const TOOL_ORDER_DEG: f64 = 2.0;

/// [`TOOL_ORDER_DEG`] for a slider, metres.
pub const TOOL_ORDER_M: f64 = 0.02;

/// How much lower than the edge a moving tool cuts the ground before it, metres: soil fails
/// a little under a cutting edge, and an edge that scrapes the very floor it cut drags on
/// it (a bucket at the end of its curl rang on its hinge, its actuator's droop estimate
/// growing under the friction until it swung 2 degrees past its target; 2026-12-21). Enough
/// for a tick of a tool that descends 2 cm a tick. A tool at rest cuts to its edge and its
/// body's own bottom: it settles into the ground by this much once, not tick after tick.
pub const TOOL_CUT_CLEARANCE_M: f64 = 0.02;

/// Over how many ticks a bucket lets its load go once it tilts past its dump angle: half a
/// second, so a heap forms as it falls.
pub const TOOL_DUMP_TICKS: f64 = 30.0;

/// Over how many ticks a body lets its load out once it tips past its tip angle: a second,
/// so the heap forms as a windrow behind it.
pub const TOOL_BODY_DUMP_TICKS: f64 = 60.0;

/// How far beyond a body's tail its load, or what a body cannot hold, is set down, metres:
/// clear of the tailgate and of the wheels behind a truck that overhangs it.
pub const TOOL_DUMP_GAP_M: f64 = 0.5;

/// How deep the strip a body's load leaves through its tail was laid, metres, before
/// 2026-12-21: a windrow as wide as the tail. A tip now lands as a heap (*Bodies that
/// carry*); the strip's height is what the heap is taller than.
pub const TOOL_DUMP_STRIP_M: f64 = 1.0;

/// Over how many ticks the heap above a tool's walls lets its surplus go once the soil's
/// slope that way passes its angle of repose: half a second, as a bucket's dump.
pub const TOOL_SPILL_TICKS: f64 = 30.0;

/// Over how long the push on a load is read, seconds: loose soil slides only while it is
/// pushed past its friction, so one tick's jolt (a wheel that touches down takes half a metre
/// per second from the body in a tick, some 3 g) moves it a centimetre or two and lets
/// nothing go, while a steady push is read as it is a few ticks later. An estimate: a block
/// under one g on ground of 35 degrees slides that far in about as long.
pub const TOOL_PRESS_S: f64 = 0.1;

/// How much further than its foot a heap the slump passes stands from what it must stay
/// clear of, metres: the pass flattens a heap a cell or two wide at its foot, and the load
/// is poured that much further out, so none of it comes to lie under the body that dropped
/// it.
pub const TOOL_HEAP_SKIRT_M: f64 = 0.5;

/// The sides of a tool's box, as [`ToolRead::presses_on`] names them, in the order the
/// sides are numbered: the tail (where its edge is), the front, the left, the right.
pub const SIDES: [&str; 4] = ["tail", "front", "left", "right"];
/// The tail among [`SIDES`]: a body's side without a wall.
const TAIL: usize = 0;

/// The share of its depth that loose soil lying on the way counts for in what the edge
/// meets: it is broken already, and is pushed, not cut. A sixth.
pub const TOOL_LOOSE_RESISTANCE_SHARE: f64 = 1.0 / 6.0;

/// Least depth of a way worth cutting, metres: less is the play of a body in its joints
/// (a held tool bobs by a fraction of a millimetre), not ground the edge has come into.
pub const TOOL_CUT_MIN_M: f64 = 1e-3;

/// How many cells round what a tick set down the slump pass runs: a ridge's or a heap's
/// slope at an angle of repose stands within it.
pub const TOOL_SETTLE_RING_CELLS: f64 = 3.0;

/// On the ground's plane, this close to the border of the way is in it.
const ON_THE_EDGE_M: f64 = 1e-9;

/// A tool as the last step left it ([`Sim::tool`]). Readings: they follow from the bodies'
/// poses, the ground and the layer, and are not hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolRead {
    /// The entity whose tool it is.
    pub entity: EntityId,
    /// `bucket` or `blade`.
    pub kind: &'static str,
    /// The cutting edge in the world: its two ends, metres.
    pub edge: [[f64; 3]; 2],
    /// How fast the edge moves, metres per second: the mean of its two ends.
    pub motion_mps: f64,
    /// How far the tool is tilted from upright, degrees: between its own up and the world's.
    pub tilt_deg: f64,
    /// How deep the deepest point of the edge's way lies below the ground, metres; 0 while
    /// the edge is above the ground and stands still.
    pub depth_m: f64,
    /// What the edge meets along its way, newtons: the soil's resistance to cutting over the
    /// edge's length and the depth; 0 while there is nothing to cut.
    pub resistance_n: f64,
    /// The most the actuators of the tool's chain can push with along its way, newtons;
    /// `None` for a tool no actuator moves along it.
    pub capacity_n: Option<f64>,
    /// Whether the ground held the tool this tick: it met more than its chain can push
    /// through, or the ground ahead could not take what it would set down.
    pub held: bool,
    /// Whether the tool is stalled: held for [`crate::actuators::STALL_TICKS`] ticks in a row.
    pub stalled: bool,
    /// Ticks in a row the tool has been held.
    pub stall_ticks: u32,
    /// What the tick cut, cubic metres.
    pub cut_m3: f64,
    /// Of it, what went into the bucket, cubic metres.
    pub carried_m3: f64,
    /// Of it, what was set down ahead of the tool as a ridge, cubic metres.
    pub pushed_m3: f64,
    /// What the bucket let go this tick, cubic metres.
    pub dumped_m3: f64,
    /// What the bucket holds, cubic metres, and what it may hold.
    pub load_m3: f64,
    pub capacity_m3: f64,
    /// What a body took in this tick, cubic metres, from a bucket that dumped over it.
    pub received_m3: f64,
    /// What went over a wall this tick, cubic metres: the heap a tool carried above its
    /// walls, pressed that way past its soil's angle of repose.
    pub spilled_m3: f64,
    /// What the walls hold when the load lies level, cubic metres, and how high they stand
    /// above the floor, metres (0 without a shape to strike the level from).
    pub struck_m3: f64,
    pub wall_m: f64,
    /// The slope the load presses down, degrees: the floor's tilt and the body's lateral
    /// acceleration together, as the slope of a heap that would slide.
    pub slope_deg: f64,
    /// The side the load presses on most: `tail`, `front`, `left` or `right`; empty for a
    /// blade or a tool whose edge gives no way to a side.
    pub presses_on: &'static str,
}

/// Soil that left a tool in the last tick ([`Sim::soil_falls`]): how much, over which line,
/// where it lands and which soil. A reading for who shows it (`docs/design/effects.md`,
/// *Falling soil*): the soil itself is already where it goes, in the ground or in a load, and
/// nothing of this is hashed.
#[derive(Clone, Debug, PartialEq)]
pub struct SoilFall {
    /// The entity whose tool let it go.
    pub entity: EntityId,
    /// How it left.
    pub how: FallKind,
    /// The line it leaves over, its two ends in the world, metres: a bucket's lip, a body's
    /// tail, the top of a wall, the foot of the ridge before a blade.
    pub line: [[f64; 3]; 2],
    /// The middle of where it comes down, in the world, metres.
    pub lands: [f64; 3],
    /// How far round `lands` it comes down, metres.
    pub foot_m: f64,
    /// What left this tick, cubic metres.
    pub volume_m3: f64,
    pub soil: String,
    /// The body it falls into; `None` where it falls on the ground.
    pub onto: Option<EntityId>,
}

/// How soil left a tool ([`SoilFall`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FallKind {
    /// Let go by a bucket tilted past its dump angle, or through the tail of a body.
    Dump,
    /// Let go by a bucket over a body that has no room for it: past the body's tail.
    Beside,
    /// Over a wall, from the heap above it.
    Spill,
    /// Off the ridge a blade or a full bucket pushes before it.
    Push,
}

impl FallKind {
    /// Its name in an answer.
    pub fn name(self) -> &'static str {
        match self {
            FallKind::Dump => "dump",
            FallKind::Beside => "beside",
            FallKind::Spill => "spill",
            FallKind::Push => "push",
        }
    }
}

/// What the simulation keeps of a tool from one tick to the next: in the state hash under
/// [`HASH_MARK_TOOLS`] with the tool's load and the soil layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Kept {
    /// Ticks in a row the ground held it.
    pub stall_ticks: u16,
    /// The unit vector it last moved along: the way it pushes while it stands still.
    pub way: Option<[f64; 3]>,
    /// What a bucket lets go each tick while it dumps, cubic metres; `None` while it dumps
    /// nothing.
    pub dumping: Option<f64>,
    /// What a body took in since its last reading, cubic metres: a bucket's dump that landed
    /// over it ([`Sim::receive`]). Not hashed: it follows from the loads.
    pub received: f64,
    /// What the heap above the walls lets go each tick while it spills, cubic metres; `None`
    /// while it spills nothing.
    pub spilling: Option<f64>,
    /// The velocity the body's load has come up to, metres per second: it follows the body's
    /// own over [`TOOL_PRESS_S`], and what it lacks is the push on the load. Not hashed: it
    /// follows from the steps.
    pub load_velocity: Option<[f64; 3]>,
    /// The last tick's readings.
    pub read: Option<ToolRead>,
}

impl ToolRead {
    /// The reading of a tool `entity` carries that has done nothing: its edge at `edge` in
    /// the world, holding `load_m3`, its walls holding `struck_m3` and `wall_m` high.
    fn at_rest(
        entity: EntityId,
        tool: &gamecraft_world::Tool,
        edge: [[f64; 3]; 2],
        load_m3: f64,
        (struck_m3, wall_m): (f64, Option<f64>),
    ) -> ToolRead {
        ToolRead {
            entity,
            kind: tool.kind.name(),
            edge,
            motion_mps: 0.0,
            tilt_deg: 0.0,
            depth_m: 0.0,
            resistance_n: 0.0,
            capacity_n: None,
            held: false,
            stalled: false,
            stall_ticks: 0,
            cut_m3: 0.0,
            carried_m3: 0.0,
            pushed_m3: 0.0,
            dumped_m3: 0.0,
            load_m3,
            capacity_m3: tool.capacity_m3(),
            received_m3: 0.0,
            spilled_m3: 0.0,
            struck_m3,
            wall_m: wall_m.unwrap_or(0.0),
            slope_deg: 0.0,
            presses_on: "",
        }
    }
}

impl Kept {
    fn fresh() -> Kept {
        Kept {
            stall_ticks: 0,
            way: None,
            dumping: None,
            received: 0.0,
            spilling: None,
            load_velocity: None,
            read: None,
        }
    }

    /// The horizontal push on the load of a body that now moves at `velocity`, metres per
    /// second squared: the body's acceleration as its load feels it, over [`TOOL_PRESS_S`]
    /// (a first-order lag, exact for a steady acceleration). None before the first step.
    fn press_push(&mut self, velocity: &Velocity) -> [f64; 3] {
        let now = velocity.linear;
        let was = self.load_velocity.unwrap_or(now);
        let push = scale(sub(now, was), 1.0 / TOOL_PRESS_S);
        self.load_velocity = Some(add(was, scale(push, DT)));
        [push[0], 0.0, push[2]]
    }
}

/// One joint of the chain a tool hangs from: its entity and where that body stands.
struct Link {
    entity: EntityId,
    joint: gamecraft_world::Joint,
    pose: Option<Pose>,
}

/// The body a chain ends at, when no joint holds it: a vehicle, a free body.
struct Head {
    pose: Pose,
    velocity: Velocity,
}

impl Sim {
    /// Brings the tools up to date with the world just taken over, `touched` being the
    /// entities the change named: the entities with a `tool` and a `body`, in id order; what
    /// each kept is kept while it still has one. Every dynamic body is given what it carries
    /// to weigh, as a body made again is not.
    pub(crate) fn sync_tools(&mut self, touched: Option<&[EntityId]>) {
        let tooled = |entity: &Entity| entity.tool().is_some() && entity.body().is_some();
        match touched {
            Some(touched) => {
                for &id in touched {
                    if let (Err(at), Some(true)) = (
                        self.tool_ids.binary_search(&id),
                        self.world.entity(id).map(&tooled),
                    ) {
                        self.tool_ids.own().insert(at, id);
                    }
                }
            }
            None => {
                self.tool_ids = Derived::new(
                    self.world
                        .entities()
                        .filter(|entity| tooled(entity))
                        .map(|entity| entity.id)
                        .collect(),
                );
            }
        }
        let ids = std::mem::take(self.tool_ids.own());
        self.tool_ids = Derived::new(
            ids.into_iter()
                .filter(|id| self.world.entity(*id).is_some_and(&tooled))
                .collect(),
        );
        let tools = std::mem::take(&mut self.tools);
        self.tools = tools
            .into_iter()
            .filter(|(id, _)| self.tool_ids.binary_search(id).is_ok())
            .collect();
        let weights: Vec<(EntityId, f64)> = self
            .physics
            .dynamic_ids()
            .map(|id| (id, self.carried_kg(id)))
            .collect();
        for (id, mass_kg) in weights {
            if let Err(why) = self.physics.weigh(id, mass_kg) {
                self.problem(why.to_string());
            }
        }
    }

    /// What entity `id`'s load of soil weighs, kilograms; 0 without one.
    pub(crate) fn carried_kg(&self, id: EntityId) -> f64 {
        let Some(load) = self.world.entity(id).and_then(Entity::load) else {
            return 0.0;
        };
        load.weighs_kg(self.density_of(&load.soil))
    }

    /// A tool as the last step left it; `None` for an entity without a tool. Before the
    /// first step it has cut nothing and carries what the document gives it.
    pub fn tool(&self, id: EntityId) -> Option<ToolRead> {
        if self.tool_ids.binary_search(&id).is_err() {
            return None;
        }
        self.tools
            .get(&id)
            .and_then(|kept| kept.read)
            .or_else(|| self.at_rest(id))
    }

    /// Every tool as the last step left it, in id order.
    pub fn tools(&self) -> impl Iterator<Item = ToolRead> + '_ {
        self.tool_ids
            .iter()
            .filter_map(|id| self.tool(*id))
            .collect::<Vec<_>>()
            .into_iter()
    }

    /// The soil that left the tools in the last tick, in the order they let it go; empty in a
    /// tick in which none did.
    pub fn soil_falls(&self) -> &[SoilFall] {
        &self.soil_falls
    }

    /// A tool's reading before its first step: where its edge is, what it may hold, and
    /// nothing done.
    fn at_rest(&self, id: EntityId) -> Option<ToolRead> {
        let entity = self.world.entity(id)?;
        let tool = entity.tool()?;
        let load_m3 = entity.load().map_or(0.0, |load| load.volume_m3);
        let mut edge = tool.edge;
        if let Ok(pose) = self.physics.pose(id) {
            let turn = DQuat::from_xyzw(
                pose.rotation[0],
                pose.rotation[1],
                pose.rotation[2],
                pose.rotation[3],
            );
            edge = [
                add(pose.position, rotate(turn, edge[0])),
                add(pose.position, rotate(turn, edge[1])),
            ];
        }
        Some(ToolRead::at_rest(
            id,
            tool,
            edge,
            load_m3,
            self.struck_of(id, tool),
        ))
    }

    /// What the tools keep, under [`HASH_MARK_TOOLS`], only while there is one: how long
    /// each has been held, what each lets go and carries, and the soil layer as it stands
    /// (the ground a tick moved, which no change of the document lists).
    pub(crate) fn hash_tools(&self, hasher: &mut StateHasher) {
        if self.tool_ids.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_TOOLS);
        for id in self.tool_ids.iter() {
            hasher.write_u64(id.0);
            let fresh = Kept::fresh();
            let kept = self.tools.get(id).unwrap_or(&fresh);
            hasher.write_u64(u64::from(kept.stall_ticks));
            hasher.write_f64(kept.dumping.unwrap_or(0.0));
            if let Some(spilling) = kept.spilling {
                hasher.write_u8(HASH_MARK_SPILLING);
                hasher.write_f64(spilling);
            }
            match self.world.entity(*id).and_then(Entity::load) {
                Some(load) => {
                    hasher.write_f64(load.volume_m3);
                    hasher.write_f64(load.mass_kg.unwrap_or(0.0));
                    hasher.write_str(&load.soil);
                }
                None => {
                    hasher.write_f64(0.0);
                    hasher.write_f64(0.0);
                    hasher.write_str("");
                }
            }
        }
        if let Some(layer) = &self.world.soil {
            for sample in layer.iter() {
                hasher.write_u32(sample.at[0]);
                hasher.write_u32(sample.at[1]);
                hasher.write_f64(sample.cut_m);
                hasher.write_f64(sample.fill_m);
                match &sample.soil {
                    Some(soil) => {
                        hasher.write_bool(true);
                        hasher.write_str(soil);
                    }
                    None => hasher.write_bool(false),
                }
            }
        }
    }

    /// Before the step: every tool, the buckets and blades in id order and then the bodies,
    /// dumps, cuts, carries, pushes, receives or is held (the module's docs); then what was
    /// set down is settled and the ground follows.
    pub(crate) fn step_tools(&mut self) {
        self.soil_falls.clear();
        if self.tool_ids.is_empty() {
            return;
        }
        let Some(heights) = self.heights.clone() else {
            for kept in self.tools.values_mut() {
                *kept = Kept::fresh();
            }
            return;
        };
        let firm = self.firm.clone().unwrap_or_else(|| heights.clone());
        let layer_before = self.world.soil.clone();
        let cell = heights.cell_m();
        let [min_x, min_z] = heights.min();
        let (cols, rows) = (heights.cols(), heights.rows());
        let mut ground_moved = false;
        let mut settle_round: Vec<([f64; 2], f64)> = Vec::new();
        let mut weigh: Vec<EntityId> = Vec::new();
        let mut ids: Vec<EntityId> = Vec::new();
        let mut bodies: Vec<EntityId> = Vec::new();
        for id in self.tool_ids.iter() {
            let body = self
                .world
                .entity(*id)
                .and_then(Entity::tool)
                .is_some_and(|tool| tool.kind == ToolKind::Body);
            if body {
                bodies.push(*id);
            } else {
                ids.push(*id);
            }
        }
        // The buckets and blades in id order, then the bodies in id order: what a bucket lets
        // go over a body is in the body's load, and in its reading, before the body is read.
        ids.extend(bodies);
        for id in ids {
            let Some(tool) = self.world.entity(id).and_then(|e| e.tool().cloned()) else {
                continue;
            };
            if self.physics.is_dynamic(id) != Some(true) {
                continue;
            }
            let (Ok(pose), Ok(velocity)) = (self.physics.pose(id), self.physics.velocity(id))
            else {
                continue;
            };
            let turn = DQuat::from_xyzw(
                pose.rotation[0],
                pose.rotation[1],
                pose.rotation[2],
                pose.rotation[3],
            );
            let a = to_world(&pose, tool.edge[0]);
            let b = to_world(&pose, tool.edge[1]);
            let length = tool.length_m();
            let middle = scale(add(a, b), 0.5);
            let mut kept = self.tools.get(&id).copied().unwrap_or_else(Kept::fresh);
            kept.read = None;

            // A body cuts nothing: it takes what a bucket dumps over it, and lets its load
            // out through its tail (`docs/design/soil.md`, *Bodies that carry*): tipped past
            // its tip angle with the tail the low side, as before; and past the soil's own
            // slope, for the tail is a side without a wall: once the load presses that way
            // down a slope steeper than its soil's angle of repose, by tilt or by a lateral
            // acceleration, it goes. What the load carries above the walls presses on them
            // the same way, and goes over the wall it presses on most. It is read after
            // every bucket of the tick has let go.
            if tool.kind == ToolKind::Body {
                let up = rotate(turn, [0.0, 1.0, 0.0]);
                let tilt_deg = rad_to_deg(up[1].clamp(-1.0, 1.0).pacos());
                let load = self.world.entity(id).and_then(|e| e.load().cloned());
                let load_now = load.as_ref().map_or(0.0, |load| load.volume_m3);
                let soil = load
                    .as_ref()
                    .map_or_else(|| "earth".to_owned(), |load| load.soil.clone());
                let (struck, wall_m) = self.struck_of(id, &tool);
                let surplus = (load_now - struck).max(0.0);
                // The way to the tail from the body's base; a tail under its middle is the
                // way the body was drawn, -z.
                let facing = unit(xz_flat(sub(middle, pose.position)))
                    .or_else(|| unit(xz_flat(rotate(turn, [0.0, 0.0, -1.0]))));
                let push = kept.press_push(&velocity);
                let press = facing.map(|facing| press_of(turn, push, facing));
                // The tail is the low side: it stands below the body's base, as a bed hinged
                // at its tail does once its front rises. Tipped the other way, the tip angle
                // lets nothing go; the soil's slope may.
                let tail_low = unit(xz_flat(sub(middle, pose.position)))
                    .filter(|_| middle[1] < pose.position[1]);
                let tan_repose = tan_repose_of(self, &soil);
                let by_the_soil = press.is_some_and(|press| {
                    press.toward_slope.is_infinite()
                        || (press.toward == TAIL && press.toward_slope > tan_repose)
                });
                let by_the_tip = tail_low.is_some() && up[1] < deg_to_rad(tool.dump_deg).pcos();
                let mut dumped = 0.0;
                let mut spilled = 0.0;
                if load_now > 0.0 && (by_the_tip || by_the_soil) {
                    let rate = kept.dumping.unwrap_or(load_now / TOOL_BODY_DUMP_TICKS);
                    let out = load_now.min(rate);
                    // The whole heap the tip lays down, and its foot: every tick's share is
                    // that share of its cone, so the load lands as a heap at the soil's
                    // angle of repose, beyond the tail.
                    let whole = rate * TOOL_BODY_DUMP_TICKS;
                    let reach = heap_reach_m(whole, tan_repose).max(cell * 0.5);
                    let centre = heap_beyond(middle, facing.unwrap_or([0.0, 0.0, -1.0]), reach);
                    match self.world.soil_pour_heap(centre, reach, out, &soil) {
                        Ok(_) => {
                            dumped = out;
                            kept.dumping = Some(rate);
                            ground_moved = true;
                            self.soil_falls.push(SoilFall {
                                entity: id,
                                how: FallKind::Dump,
                                line: [a, b],
                                lands: [centre[0], middle[1], centre[1]],
                                foot_m: reach,
                                volume_m3: out,
                                soil: soil.clone(),
                                onto: None,
                            });
                            settle_round.push(pour_round(centre, reach, cell));
                            self.let_go_of_load(id, out, load_now);
                            weigh.push(id);
                        }
                        Err(why) => {
                            kept.dumping = None;
                            self.problem(format!(
                                "the load of entity {id}, tipped past {} degrees, could not be \
                                 set down: {why}",
                                tool.dump_deg
                            ));
                        }
                    }
                } else if let Some(press) = press {
                    // The heap above the walls goes over the wall it presses on most (not
                    // the tail: past the repose that way, the whole load went above).
                    let (out, moved) = self.spill_heap(
                        id,
                        &mut kept,
                        &Heap {
                            surplus,
                            load_now,
                            soil: soil.clone(),
                            tan_repose,
                        },
                        press,
                        &Frame {
                            pose: &pose,
                            turn,
                            cell,
                            facing: facing.unwrap_or([0.0, 0.0, -1.0]),
                        },
                        &mut settle_round,
                    );
                    spilled = out;
                    ground_moved |= moved;
                    if spilled > 0.0 {
                        weigh.push(id);
                    }
                }
                let (va, vb) = (at_point(&velocity, &pose, a), at_point(&velocity, &pose, b));
                let received = kept.received;
                kept.received = 0.0;
                kept.read = Some(ToolRead {
                    entity: id,
                    kind: tool.kind.name(),
                    edge: [a, b],
                    motion_mps: length_of(scale(add(va, vb), 0.5)),
                    tilt_deg,
                    depth_m: 0.0,
                    resistance_n: 0.0,
                    capacity_n: None,
                    held: false,
                    stalled: false,
                    stall_ticks: 0,
                    cut_m3: 0.0,
                    carried_m3: 0.0,
                    pushed_m3: 0.0,
                    dumped_m3: dumped,
                    spilled_m3: spilled,
                    load_m3: self
                        .world
                        .entity(id)
                        .and_then(Entity::load)
                        .map_or(0.0, |load| load.volume_m3),
                    capacity_m3: tool.capacity_m3(),
                    struck_m3: struck,
                    wall_m: wall_m.unwrap_or(0.0),
                    slope_deg: press.map_or(0.0, |press| press.slope_deg()),
                    presses_on: press.map_or("", |press| press.side_name()),
                    received_m3: received,
                });
                self.tools.insert(id, kept);
                continue;
            }

            // What the chain's drives are asked to make of the edge this tick: each
            // actuated link's commanded speed, by how that link moves the edge.
            let (links, head) = self.chain_of(id);
            let mut asked: [f64; 3] = [0.0; 3];
            for link in &links {
                let Some(link_pose) = link.pose else {
                    continue;
                };
                asked = add(
                    asked,
                    scale(
                        motion_of(&link.joint, &link_pose, middle),
                        asked_of(self, link),
                    ),
                );
            }
            // Who moves the edge, and so how: its drives, while one is asked to; else the
            // body the chain ends at, when that carries the edge along (within a tenth of
            // its speed); else, in a chain drives hold, nobody: what the solver reads of
            // such a chain's speed is its settling (a boom gives a few millimetres under a
            // load), and along a way that is not a drive's the chain seems to have capacity
            // it has not. A chain without a drive goes as it is carried or as it falls:
            // its measured speed is its way.
            let asked_speed = length_of(asked);
            let driven = asked_speed > TOOL_STILL_MPS;
            let (va, vb) = (at_point(&velocity, &pose, a), at_point(&velocity, &pose, b));
            let measured = scale(add(va, vb), 0.5);
            let measured_speed = length_of(measured);
            let of_the_head = head
                .as_ref()
                .map_or(0.0, |head| {
                    let towards = unit(measured).unwrap_or([0.0; 3]);
                    dot(at_point(&head.velocity, &head.pose, middle), towards).abs()
                })
                .min(measured_speed);
            let drives = links.iter().any(|link| drive_of(self, link).is_some());
            let carried_along = measured_speed > TOOL_STILL_MPS
                && (!drives || of_the_head > (1.0 - TOOL_DRIVEN_MIN_SHARE) * measured_speed);
            let (va, vb, mean, speed) = if driven {
                (asked, asked, asked, asked_speed)
            } else if carried_along {
                (va, vb, measured, measured_speed)
            } else {
                ([0.0; 3], [0.0; 3], [0.0; 3], 0.0)
            };
            let moving = speed > TOOL_STILL_MPS;
            if moving {
                kept.way = Some(scale(mean, 1.0 / speed));
            }

            // The tilt, and the dump.
            let up = rotate(turn, [0.0, 1.0, 0.0]);
            let tilt_deg = rad_to_deg(up[1].clamp(-1.0, 1.0).pacos());
            let dump_cos = deg_to_rad(tool.dump_deg).pcos();
            let load_now = self
                .world
                .entity(id)
                .and_then(Entity::load)
                .map_or(0.0, |load| load.volume_m3);
            // What the walls hold and what lies above them; the way to the lip from the
            // body's base; and how the load presses on it, as a body's does.
            let (struck, wall_m) = self.struck_of(id, &tool);
            let facing = unit(xz_flat(sub(middle, pose.position)))
                .or_else(|| unit(xz_flat(rotate(turn, [0.0, 0.0, -1.0]))));
            let push = kept.press_push(&velocity);
            let press = facing.map(|facing| press_of(turn, push, facing));
            // Whether the tool has room for more: a full one digs no more (the face before
            // it is left; what its edge and body make room for is pushed on before it).
            let room = tool.capacity_m3.unwrap_or(f64::INFINITY) - load_now > 1e-9;
            let mut dumped = 0.0;
            let mut spilled = 0.0;
            let soil_now = self
                .world
                .entity(id)
                .and_then(Entity::load)
                .map_or_else(|| "earth".to_owned(), |load| load.soil.clone());
            let mut cut = 0.0;
            let mut carried = 0.0;
            let mut pushed = 0.0;
            if tool.holds() && load_now > 0.0 && up[1] < dump_cos {
                let rate = kept.dumping.unwrap_or(load_now / TOOL_DUMP_TICKS);
                let out = load_now.min(rate);
                // Poured at a point under the opening: the soil falls from the lip and
                // piles where it lands, as the cone of the whole dump at the soil's angle
                // of repose, each tick's share of it.
                let soil = self
                    .world
                    .entity(id)
                    .and_then(Entity::load)
                    .map_or_else(|| "earth".to_owned(), |load| load.soil.clone());
                let whole = rate * TOOL_DUMP_TICKS;
                let reach = heap_reach_m(whole, tan_repose_of(self, &soil)).max(cell * 0.5);
                let centre = [pose.position[0], pose.position[2]];
                // A body under the opening takes what it can hold of the load, and the rest
                // falls beside it, beyond its tail (`docs/design/soil.md`, *Bodies that
                // carry*). With no body there, the heap lies under the opening.
                let aimed = self.body_under(centre, pose.position[1], id);
                let (centre, into, body) = match aimed {
                    Some((body, room)) => {
                        let centre = self.beside(body, reach).unwrap_or(centre);
                        (centre, out.min(room), Some(body))
                    }
                    None => (centre, 0.0, None),
                };
                // What a cubic metre of the load weighs, read while the load is whole.
                let per_m3 = self
                    .world
                    .entity(id)
                    .and_then(Entity::load)
                    .map(|load| load.weighs_kg(self.density_of(&load.soil)))
                    .unwrap_or(0.0)
                    / load_now;
                let rest = out - into;
                let before_dump = (rest > 0.0).then(|| self.world.soil.clone());
                let set_down = if rest > 0.0 {
                    self.world
                        .soil_pour_heap(centre, reach, rest, &soil)
                        .map(|_| ())
                        .map_err(Some)
                } else {
                    Ok(())
                };
                // A heap that would raise the ground under a body that stands on its own (a
                // chassis, a truck beside the one it aims for) is not let go: the load stays
                // in the bucket until the ground under the opening is clear.
                let set_down = match (set_down, before_dump) {
                    (Ok(()), Some(before))
                        if self.rises_under(layer_before.as_ref(), &self.kept_off(&[id])) =>
                    {
                        self.world.soil = before;
                        Err(None)
                    }
                    (set_down, _) => set_down,
                };
                match set_down {
                    Err(None) => {}
                    Ok(()) => {
                        dumped = out;
                        kept.dumping = Some(rate);
                        if rest > 0.0 {
                            ground_moved = true;
                            settle_round.push(pour_round(centre, reach, cell));
                            self.soil_falls.push(SoilFall {
                                entity: id,
                                how: if body.is_some() {
                                    FallKind::Beside
                                } else {
                                    FallKind::Dump
                                },
                                line: [a, b],
                                lands: [centre[0], middle[1], centre[1]],
                                foot_m: reach,
                                volume_m3: rest,
                                soil: soil.clone(),
                                onto: None,
                            });
                        }
                        self.let_go_of_load(id, out, load_now);
                        weigh.push(id);
                        if let Some(body) = body
                            && into > 0.0
                        {
                            self.receive(body, into, &soil, per_m3 * into, &mut weigh);
                            self.soil_falls.push(SoilFall {
                                entity: id,
                                how: FallKind::Dump,
                                line: [a, b],
                                lands: pose.position,
                                foot_m: heap_reach_m(whole, tan_repose_of(self, &soil)),
                                volume_m3: into,
                                soil: soil.clone(),
                                onto: Some(body),
                            });
                        }
                    }
                    Err(Some(why)) => {
                        kept.dumping = None;
                        self.problem(format!(
                            "the load of entity {id}, tilted past {} degrees, could not be set \
                             down: {why}",
                            tool.dump_deg
                        ));
                    }
                }
            }
            // A bucket's lip holds its load up to its dump angle (a bucket digs with its lip
            // low); what it carries above its walls goes over the wall it presses on most,
            // past the soil's angle of repose.
            if dumped == 0.0
                && let Some(press) = press
            {
                let load_now = self
                    .world
                    .entity(id)
                    .and_then(Entity::load)
                    .map_or(0.0, |load| load.volume_m3);
                let surplus = (load_now - struck).max(0.0);
                let tan_repose = tan_repose_of(self, &soil_now);
                let (out, moved) = self.spill_heap(
                    id,
                    &mut kept,
                    &Heap {
                        surplus,
                        load_now,
                        soil: soil_now,
                        tan_repose,
                    },
                    press,
                    &Frame {
                        pose: &pose,
                        turn,
                        cell,
                        facing: facing.unwrap_or([0.0, 0.0, -1.0]),
                    },
                    &mut settle_round,
                );
                spilled = out;
                ground_moved |= moved;
                if spilled > 0.0 {
                    weigh.push(id);
                }
            }

            // The way it lies on: where it moves, else where it last moved, else where its
            // face is (the way to its edge from the middle of its body).
            let flat = moving
                .then(|| unit(xz_flat(mean)))
                .flatten()
                .or_else(|| kept.way.and_then(|w| unit(xz_flat(w))))
                .or(facing);
            // The way it is pushed back along: where it moves, else where it last moved,
            // else where its face is.
            let way_push = if moving {
                Some(scale(mean, 1.0 / speed))
            } else {
                kept.way.or(flat)
            };
            let look = TOOL_LOOKAHEAD_CELLS * cell;
            let a1 = add(a, scale(va, DT));
            let b1 = add(b, scale(vb, DT));

            // The faces of the body's box that look down, each where it ends the tick and
            // which way it looks: the body stands, over a point of the ground, above the
            // highest of them ([`box_floor`]). The floor under the body is cut to that, not
            // to the edge's height: a bucket curling through the ground scoops what its
            // edge and its faces sweep, a V as wide as the box, and not a block as deep as
            // its edge over all the box's footprint (3.2 m³ for one scoop of a 1 m bucket,
            // measured 2026-12-21, against a third of a cubic metre of edge). Each face is
            // taken where it descends to in the tick, as the edge is ([`Sim::step_tools`]),
            // so the box never meets a floor a tick behind it.
            let box_faces = self.world.entity(id).and_then(Entity::shape).map(|shape| {
                let centre = to_world(&pose, [0.0, shape.size[1] * 0.5, 0.0]);
                let axis_of = |axis: usize| -> [f64; 3] {
                    match axis {
                        0 => [1.0, 0.0, 0.0],
                        1 => [0.0, 1.0, 0.0],
                        _ => [0.0, 0.0, 1.0],
                    }
                };
                let half_of = |axis: usize| shape.size.get(axis).copied().unwrap_or(0.0) * 0.5;
                let mut faces: Vec<DownFace> = Vec::new();
                for axis in 0..3 {
                    for sign in [-1.0, 1.0] {
                        let normal = rotate(turn, scale(axis_of(axis), sign));
                        if normal[1] < -1.0e-9 {
                            let at = add(centre, scale(normal, half_of(axis)));
                            let (along, across) = match axis {
                                0 => (1, 2),
                                1 => (2, 0),
                                _ => (0, 1),
                            };
                            let along_of = rotate(turn, axis_of(along));
                            let across_of = rotate(turn, axis_of(across));
                            let along_half = half_of(along);
                            let across_half = half_of(across);
                            // How far the face descends in the tick: the most of its
                            // corners (a box that turns has its corners coming down
                            // faster than the middle of a face).
                            let mut descends = 0.0_f64;
                            for (s1, s2) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
                                let corner = add(
                                    add(at, scale(along_of, s1 * along_half)),
                                    scale(across_of, s2 * across_half),
                                );
                                descends = descends
                                    .max((-at_point(&velocity, &pose, corner)[1]).max(0.0) * DT);
                            }
                            faces.push(DownFace {
                                at,
                                normal,
                                along: along_of,
                                along_half,
                                across: across_of,
                                across_half,
                                descends,
                            });
                        }
                    }
                }
                faces
            });

            // The tool's footprint on the ground: its shape's and every cell it touches (a
            // cell out, so a sample beyond each of its sides is cut and the ground is flat
            // under them: the mesh rises from a sample to its neighbour, and a tool whose
            // sides stand where the rise begins is wedged into its trench); without a shape,
            // as wide as its edge and as deep as the body behind it.
            // A sample stands for the cell round it: a tool narrower than a cell cuts only
            // its share of the sample's column in a tick, the area of the tool's largest face
            // over the cell's (on 2 m cells a 1 m bucket took a 2 by 2 m column whole, and
            // its way 9 to 57 m³ a chunk, 2026-12-21). Where the tool is as wide as a cell or
            // wider, the sample is cut down to its way, as before.
            let own_area =
                self.world
                    .entity(id)
                    .and_then(Entity::shape)
                    .map_or(length * length, |shape| {
                        let [x, y, z] = shape.size;
                        (x * y).max(y * z).max(x * z)
                    });
            let sample_share = if own_area.is_finite() && own_area > 0.0 && cell > 0.0 {
                (own_area / (cell * cell)).min(1.0)
            } else {
                1.0
            };
            // A tool narrower than a cell has no ring: no hole the mesh can make fits it, and
            // a ring a cell wide cut the ground beside a machine's tracks on 2 m cells (its
            // undercarriage slid toward the trench, 2026-12-21).
            let spread = if sample_share < 1.0 {
                0.0
            } else {
                cell + 1.0e-6
            };
            let footprint = self
                .world
                .entity(id)
                .and_then(Entity::shape)
                .map(|shape| box_corners(&pose, turn, shape.size, spread))
                .or_else(|| {
                    flat.map(|flat| {
                        let back = scale(flat, -reach_behind(pose.position, middle, flat));
                        let out = cell * 0.5;
                        let across =
                            unit([b[0] - a[0], 0.0, b[2] - a[2]]).unwrap_or([1.0, 0.0, 0.0]);
                        let wide = |p: [f64; 3]| add(p, scale(across, out));
                        let narrow = |p: [f64; 3]| sub(p, scale(across, out));
                        [narrow(add(a, back)), wide(add(b, back)), wide(b), narrow(a)]
                    })
                });
            // How far the way reaches before the middle of the edge along the way, and how
            // wide it is across the edge: the footprint's; without a shape, the strip below
            // is a cell wide, half a cell out either side of the edge.
            let across_unit = unit([b[0] - a[0], 0.0, b[2] - a[2]]);
            let (reach, half_width) = match (&footprint, flat) {
                (Some(corners), Some(flat)) => {
                    let from_middle = |c: [f64; 3], u: [f64; 3]| {
                        dot([c[0] - middle[0], 0.0, c[2] - middle[2]], u)
                    };
                    let reach = corners
                        .iter()
                        .map(|c| from_middle(*c, flat))
                        .fold(0.0, f64::max)
                        .max(0.0);
                    let half = across_unit.map_or(length * 0.5, |u| {
                        corners
                            .iter()
                            .map(|c| from_middle(*c, u).abs())
                            .fold(0.0, f64::max)
                    });
                    (reach, half)
                }
                _ => (0.0, length * 0.5 + cell * 0.5),
            };

            // The depth of the way: at the edge itself, and a cell beyond the farthest the
            // way reaches before it, the ground the face is about to reach. Loose soil lying
            // there is broken already: it counts for [`TOOL_LOOSE_RESISTANCE_SHARE`] of its
            // depth, the firm ground for all of its own.
            let mut deepest = 0.0;
            let mut deepest_soil: Option<String> = None;
            let depth_at =
                |p: [f64; 3], way_y: f64, deepest: &mut f64, soil: &mut Option<String>| {
                    let Some(ground) = heights.height_at(p[0], p[2]) else {
                        return;
                    };
                    let depth = ground - way_y;
                    if depth <= 0.0 {
                        return;
                    }
                    let node = match (
                        sample_of(min_x, cell, cols, p[0]),
                        sample_of(min_z, cell, rows, p[2]),
                    ) {
                        (Some(col), Some(row)) => Some([col as u32, row as u32]),
                        _ => None,
                    };
                    let Some(at) = node else {
                        return;
                    };
                    let loose = self
                        .world
                        .soil
                        .as_ref()
                        .and_then(|layer| layer.get(at))
                        .map_or(0.0, |sample| sample.fill_m)
                        .clamp(0.0, depth);
                    let met = depth - loose * (1.0 - TOOL_LOOSE_RESISTANCE_SHARE);
                    if met > *deepest {
                        *deepest = met;
                        *soil = Some(self.soil_at(&firm, at));
                    }
                };
            let points = TOOL_EDGE_SAMPLES_MAX
                .min(length.max(1.0).ceil() as usize)
                .max(2);
            for k in 0..points {
                let p = lerp3(a, b, k as f64 / (points - 1) as f64);
                depth_at(p, p[1], &mut deepest, &mut deepest_soil);
            }
            if let Some(flat) = flat {
                let beyond = scale(flat, reach + look + cell);
                let a3 = add(a1, beyond);
                let b3 = add(b1, beyond);
                let line = (half_width * 2.0).max(length);
                let stops = TOOL_EDGE_SAMPLES_MAX
                    .min(line.max(1.0).ceil() as usize)
                    .max(2);
                for k in 0..stops {
                    let t = k as f64 / (stops - 1) as f64;
                    let p = lerp3(a3, b3, t);
                    let way_y = lerp3(a1, b1, t)[1];
                    depth_at(p, way_y, &mut deepest, &mut deepest_soil);
                }
            }

            // The way on the ground, all of it down to the edge's height: the band the edge
            // moves through this tick; the strip one cell before the edge; the footprint a
            // cell before where it stands (the face: the ground the body is about to pass
            // into, as wide as the body); and the floor under the body, where the tool stands
            // on what its edge has passed.
            let mut ways: BTreeMap<[u32; 2], f64> = BTreeMap::new();
            let mut ahead: Option<([f64; 2], f64)> = None;
            // The edge as it ends the tick, for a tool that moves: the ground is cut to
            // where the edge will be, so the collider meets a floor already at its own
            // height at every substep of the step. Cut to where the edge was, a bucket
            // curling 2 cm a tick pushed into each tick's floor, was thrown up out of its
            // trench and jammed its stick 8 degrees past its target (2026-12-21).
            let (e0, e1) = if moving { (a1, b1) } else { (a, b) };
            let along = sub(e1, e0);
            let along_edge = |p: [f64; 3]| -> f64 {
                (dot(sub(p, e0), along) / dot(along, along).max(1.0e-12)).clamp(0.0, 1.0)
            };
            let edge_height = |p: [f64; 3]| lerp3(e0, e1, along_edge(p))[1];
            let shift = flat.map(|flat| scale(flat, look));
            let band = moving.then_some([a, b, b1, a1]);
            let strip = shift.map(|shift| [e0, e1, add(e1, shift), add(e0, shift)]);
            let face = match (footprint, shift) {
                (Some(q), Some(shift)) => Some(q.map(|corner| add(corner, shift))),
                _ => None,
            };
            // The lowest of what the patches over a sample ask of it: the band, from where
            // the edge was to where it ends; the strip one cell before it; the face and
            // the floor under the body, at the edge's own height along the edge.
            let clearance = if moving { TOOL_CUT_CLEARANCE_M } else { 0.0 };
            let height_of = |p: [f64; 3], ground: f64| -> Option<f64> {
                let mut lowest: Option<f64> = None;
                // The clearance is under what is in the ground; ground a part of the tool
                // stands above is left as it is.
                let mut take = |height: f64| {
                    let cut = if height < ground {
                        height - clearance
                    } else {
                        height
                    };
                    lowest = Some(lowest.map_or(cut, |low: f64| low.min(cut)));
                };
                // A full tool digs no more: the face before it is not cut (that swath is
                // what fills it). Its edge's way and the floor under its body are still
                // cut, so that it is never wedged in the ground: what they take is pushed
                // on before it, as a blade's ridge.
                if let Some([q0, q1, q2, q3]) = band
                    && in_patch(p, q0, q1, q2, q3)
                {
                    take(patch_height(p, q0, q1, q3, q2));
                }
                if let Some([q0, q1, q2, q3]) = strip
                    && in_patch(p, q0, q1, q2, q3)
                {
                    take(patch_height(p, q0, q1, q3, q2));
                }
                // The floor under the body, and the face before it: where the body's own
                // bottom is above the sample (the edge's height without a shape); the face
                // never lower than the edge, which leads it.
                let bottom = box_faces
                    .as_ref()
                    .and_then(|faces| box_floor(p, faces, cell));
                if room
                    && let Some([q0, q1, q2, q3]) = face
                    && in_patch(p, q0, q1, q2, q3)
                {
                    take(bottom.unwrap_or_else(|| edge_height(p)).max(edge_height(p)));
                }
                if let Some(bottom) = bottom
                    && let Some([q0, q1, q2, q3]) = footprint
                    && in_patch(p, q0, q1, q2, q3)
                {
                    take(bottom);
                }
                lowest
            };
            let mut quads: Vec<[[f64; 3]; 4]> = Vec::new();
            if let (Some(flat), Some(shift)) = (flat, shift) {
                quads.push([a, b, add(a1, shift), add(b1, shift)]);
                // Where what is pushed goes: half a cell beyond the farthest the way reaches
                // before the edge, along the way, as wide as the way.
                let ahead_by = reach + look + cell * 0.5;
                let centre = [
                    middle[0] + flat[0] * ahead_by,
                    middle[2] + flat[2] * ahead_by,
                ];
                if let Some(heading) = unit([b[0] - a[0], 0.0, b[2] - a[2]]) {
                    ahead = Some((centre, rad_to_deg((-heading[2]).patan2(heading[0]))));
                }
            }
            quads.extend(face);
            quads.extend(footprint);
            // Every sample under one of them, once: what it is cut to follows from where it
            // lies, not from which of them reached it.
            let mut nodes: BTreeSet<[u32; 2]> = BTreeSet::new();
            for quad in quads {
                for (col, row) in samples_under(quad, min_x, min_z, cell, cols, rows) {
                    nodes.insert([col as u32, row as u32]);
                }
            }
            let own_box = self
                .world
                .entity(id)
                .and_then(Entity::shape)
                .map(|shape| box_corners(&pose, turn, shape.size, 0.0));
            for at in nodes {
                let p = [
                    min_x + f64::from(at[0]) * cell,
                    0.0,
                    min_z + f64::from(at[1]) * cell,
                ];
                let Some(ground) = heights.sample(at[0] as usize, at[1] as usize) else {
                    continue;
                };
                let Some(height) = height_of(p, f64::from(ground)) else {
                    continue;
                };
                // Under the box itself the sample is cut whole, to the box's floor: else the
                // box stays in the ground's mesh and its collider levers the machine (the
                // boom lifting a full bucket raised its undercarriage 10 cm, 2026-12-21).
                let under_box = own_box.is_some_and(|[q0, q1, q2, q3]| in_patch(p, q0, q1, q2, q3));
                let height = if sample_share < 1.0 && !under_box && height < f64::from(ground) {
                    f64::from(ground) - (f64::from(ground) - height) * sample_share
                } else {
                    height
                };
                if f64::from(ground) - height > TOOL_CUT_MIN_M {
                    ways.entry(at).or_insert(height);
                }
            }

            let depth_m = deepest.max(0.0);
            let met = self
                .world
                .soil(deepest_soil.as_deref().unwrap_or("earth"))
                .unwrap_or(Soil::EARTH);
            let resistance = met.cut_resistance_mpa * 1.0e6 * length * depth_m;
            // Whether its drives bring the tool out of the ground: up a way steeper than the
            // plane ground breaks along to its surface when it is pushed (45 degrees less half
            // its angle of repose), it lifts what lies on it and cuts nothing on its way.
            let breaks_at = deg_to_rad(45.0 - 0.5 * met.repose_deg).max(0.0).psin();
            let comes_out = way_push.is_some_and(|u| u[1] > breaks_at)
                && links.iter().any(|link| ordered_up(self, link, middle));

            // What the chain can push with along the way, and whether it is the chain's
            // actuators that move the edge along it: the head of the chain (the body no
            // joint holds) accounts for the edge's speed otherwise.
            let capacity = match way_push {
                Some(u) => self.capacity_along(&links, middle, u),
                None => f64::INFINITY,
            };
            let by_actuators =
                capacity.is_finite() && of_the_head <= (1.0 - TOOL_DRIVEN_MIN_SHARE) * speed;
            let mut held = false;
            // Whether the ground carries it from below and leaves its way up free.
            let mut borne = false;
            // Whether the ground is cut by a chain no drive of its own moves along the way.
            let mut carried_in = false;
            if depth_m > 0.0
                && resistance > 0.0
                && let Some(u) = way_push
            {
                let past_its_drives = by_actuators && resistance > capacity;
                if past_its_drives && !comes_out {
                    // Held: the actuators are told to hold where they are, and nothing is
                    // cut.
                    held = true;
                    for link in &links {
                        hold_link(self, link, middle, u);
                    }
                } else if past_its_drives {
                    // Asked up out of ground it cannot cut: its way up is free, and what
                    // presses it down (a machine that tips onto its bucket) the ground carries.
                    held = measured[1] <= TOOL_STILL_MPS;
                    borne = true;
                } else if !ways.is_empty() {
                    let layer_was = self.world.soil.clone();
                    let moved_before = ground_moved;
                    let mut taken = self.world.soil_lower(&firm, &ways);
                    // On cells coarser than the tool (a sample is a column wider than it),
                    // what a bucket can take in a tick: what it has room for (at most its fill
                    // rate), and a tenth of
                    // what it holds pushed before it as a ridge. A way that would take more
                    // is cut by that share of its depth; a full bucket whose way goes on into
                    // the ground and would push more than the tenth is held: it cannot carry
                    // the ridge. One that rises out of the ground is cut to the tenth: what
                    // it scrapes off falls aside (never under a body), and it is never held
                    // in its trench.
                    let room_now = (tool.capacity_m3() - load_now).max(0.0);
                    // It fills no faster than it lets go: its capacity over
                    // [`TOOL_DUMP_TICKS`] a tick (a whole sample's share filled a bucket on
                    // 2 m cells in one tick, and the stick that held it sagged 7 degrees
                    // under the sudden load, 2026-12-21).
                    let most = room_now.min(tool.capacity_m3() / TOOL_DUMP_TICKS)
                        + tool.capacity_m3() * TOOL_FULL_PUSH_SHARE;
                    let mut full_held = false;
                    let rising_full = room_now <= 1e-9 && u[1] > 0.0;
                    if tool.holds()
                        && sample_share < 1.0
                        && most.is_finite()
                        && let Ok(took) = &taken
                        && took.volume_m3 > most
                    {
                        self.world.soil = layer_was.clone();
                        if room_now <= 1e-9 && !rising_full {
                            full_held = true;
                        } else {
                            let share = most / took.volume_m3;
                            let scaled: BTreeMap<[u32; 2], f64> = ways
                                .iter()
                                .filter_map(|(at, way)| {
                                    let ground =
                                        f64::from(heights.sample(at[0] as usize, at[1] as usize)?);
                                    Some((*at, ground - (ground - way) * share))
                                })
                                .collect();
                            taken = self.world.soil_lower(&firm, &scaled);
                        }
                    }
                    // Held: nothing is cut. Its drives are not told to hold, as for rock: the
                    // ground is not what stops a full bucket.
                    if full_held {
                        held = true;
                    }
                    match (!full_held).then_some(taken) {
                        None => {}
                        Some(Ok(taken)) if taken.volume_m3 > 0.0 => {
                            ground_moved = true;
                            cut = taken.volume_m3;
                            let room = if tool.holds() {
                                (tool.capacity_m3() - load_now).max(0.0)
                            } else {
                                0.0
                            };
                            carried = taken.volume_m3.min(room);
                            pushed = taken.volume_m3 - carried;
                            let mut set_down = true;
                            // What the bucket held before the cut: given back to it when
                            // nothing can be set down and nothing is cut.
                            let load_was = self.world.entity(id).and_then(Entity::load).cloned();
                            if carried > 0.0 {
                                let mass = taken.mass_kg * (carried / taken.volume_m3);
                                let was = self
                                    .world
                                    .entity(id)
                                    .and_then(Entity::load)
                                    .map(|load| load.weighs_kg(self.density_of(&load.soil)))
                                    .unwrap_or(0.0);
                                if let Some(entity) = self.world.entity_mut(id) {
                                    match entity.load_mut() {
                                        Some(load) => {
                                            load.volume_m3 += carried;
                                            load.mass_kg = Some(was + mass);
                                        }
                                        None => entity.set_component(Component::Load(
                                            SoilLoad::new(carried, taken.soil.clone(), Some(mass)),
                                        )),
                                    }
                                }
                                weigh.push(id);
                            }
                            if pushed > 0.0 {
                                // Where what is pushed goes: ahead of the edge, half a cell
                                // beyond the farthest the way reaches before it, as wide as
                                // the way: a blade's ridge, and a full bucket's too (it digs
                                // no more, and what its edge and body make room for is a
                                // ridge before it, taken and set down again as it goes).
                                let share = pushed / taken.volume_m3;
                                let put = |sim: &mut Self,
                                           at: [f64; 2],
                                           size_m: [f64; 2],
                                           heading: f64,
                                           share: f64,
                                           settle_round: &mut Vec<([f64; 2], f64)>|
                                 -> bool {
                                    let footprint = Footprint::Box {
                                        center: at,
                                        size_m,
                                        rotation_deg: heading,
                                        falloff: 0.0,
                                    };
                                    let mut ok = true;
                                    for (soil, volume) in &taken.by_soil {
                                        if sim
                                            .world
                                            .soil_put(&footprint, volume * share, soil)
                                            .is_err()
                                        {
                                            ok = false;
                                            break;
                                        }
                                    }
                                    if ok {
                                        settle_round.push((
                                            at,
                                            footprint.radius() + TOOL_SETTLE_RING_CELLS * cell,
                                        ));
                                    }
                                    ok
                                };
                                // Never under a body that stands on its own: a ridge that
                                // would raise the ground under one (a curling bucket's lies
                                // toward its own machine) goes beside the edge instead, as a
                                // heap at the soil's angle, either side, clear of the edge
                                // by the dump's gap and skirt; with no room there either,
                                // nothing is cut and the tool is held.
                                let off = self.kept_off(&[id]);
                                let before_put = self.world.soil.clone();
                                let rounds = settle_round.len();
                                set_down = match ahead {
                                    Some((centre, heading)) => put(
                                        self,
                                        centre,
                                        [(half_width + cell * 0.5) * 2.0, cell],
                                        heading,
                                        share,
                                        &mut settle_round,
                                    ),
                                    None => false,
                                };
                                if set_down && self.rises_under(layer_before.as_ref(), &off) {
                                    self.world.soil = before_put.clone();
                                    settle_round.truncate(rounds);
                                    set_down = false;
                                }
                                if set_down
                                    && moving
                                    && let Some((centre, _)) = ahead
                                {
                                    // From before the edge, up on to the ridge.
                                    self.soil_falls.push(SoilFall {
                                        entity: id,
                                        how: FallKind::Push,
                                        line: [a, b],
                                        lands: [centre[0], middle[1], centre[1]],
                                        foot_m: cell * 0.5,
                                        volume_m3: pushed,
                                        soil: taken.soil.clone(),
                                        onto: None,
                                    });
                                }
                                if !set_down && let Some(across) = across_unit {
                                    let tan = tan_repose_of(self, &taken.soil);
                                    // At least a cell: a disc of half a cell may hold no
                                    // sample of a coarse grid.
                                    let reach = heap_reach_m(pushed, tan).max(cell);
                                    let at =
                                        half_width + TOOL_DUMP_GAP_M + reach + TOOL_HEAP_SKIRT_M;
                                    for sign in [1.0, -1.0] {
                                        let centre = [
                                            middle[0] + across[0] * sign * at,
                                            middle[2] + across[2] * sign * at,
                                        ];
                                        let poured = taken.by_soil.iter().all(|(soil, volume)| {
                                            self.world
                                                .soil_pour_heap(centre, reach, volume * share, soil)
                                                .is_ok()
                                        });
                                        if poured && !self.rises_under(layer_before.as_ref(), &off)
                                        {
                                            settle_round.push(pour_round(centre, reach, cell));
                                            set_down = true;
                                            break;
                                        }
                                        self.world.soil = before_put.clone();
                                    }
                                }
                            }
                            if !set_down {
                                // The ground ahead takes nothing: nothing is cut either, and
                                // the bucket keeps what it held.
                                self.world.soil = layer_was;
                                if let Some(entity) = self.world.entity_mut(id) {
                                    match load_was {
                                        Some(load) => entity.set_component(Component::Load(load)),
                                        None => {
                                            entity.remove_component("load");
                                        }
                                    }
                                }
                                ground_moved = moved_before;
                                cut = 0.0;
                                carried = 0.0;
                                pushed = 0.0;
                                held = true;
                            } else if !by_actuators {
                                carried_in = true;
                            }
                        }
                        Some(Ok(_)) => {}
                        Some(Err(why)) => {
                            self.problem(format!("entity {id}'s tool cannot cut the ground: {why}"))
                        }
                    }
                }
                // The ground holds the edge back where something else than the tool's own
                // drives carries it in (a blade that falls or is driven, a machine that tips
                // over its bucket), and where it cannot be cut: against the way the edge
                // really moves, which need not be the way its drives are asked to go.
                if borne {
                    if let Err(why) = self.physics.bear_at(id, middle) {
                        self.problem(why.to_string());
                    }
                } else if held || carried_in {
                    let against = if measured_speed > TOOL_STILL_MPS {
                        measured
                    } else {
                        u
                    };
                    self.hold_back(id, against, resistance, middle);
                }
            }
            let stall_ticks = if held {
                kept.stall_ticks.saturating_add(1)
            } else {
                0
            };
            kept.stall_ticks = stall_ticks;
            let load_after = self
                .world
                .entity(id)
                .and_then(Entity::load)
                .map_or(0.0, |load| load.volume_m3);
            kept.read = Some(ToolRead {
                entity: id,
                kind: tool.kind.name(),
                edge: [a, b],
                motion_mps: speed,
                tilt_deg,
                depth_m,
                resistance_n: resistance,
                capacity_n: by_actuators.then_some(capacity),
                held,
                stalled: stall_ticks >= crate::actuators::STALL_TICKS,
                stall_ticks: u32::from(stall_ticks),
                cut_m3: cut,
                carried_m3: carried,
                pushed_m3: pushed,
                dumped_m3: dumped,
                spilled_m3: spilled,
                load_m3: load_after,
                capacity_m3: tool.capacity_m3(),
                struck_m3: struck,
                wall_m: wall_m.unwrap_or(0.0),
                slope_deg: press.map_or(0.0, |press| press.slope_deg()),
                presses_on: press.map_or("", |press| press.side_name()),
                received_m3: 0.0,
            });
            self.tools.insert(id, kept);
        }
        // What was set down stands at its angle, nothing of it slumping under a body that
        // stands on its own; the ground follows the layer.
        let off = if settle_round.is_empty() {
            BTreeSet::new()
        } else {
            self.kept_off(&[])
        };
        for (centre, radius_m) in settle_round {
            self.settle_round(centre, radius_m, &firm, &off);
        }
        if ground_moved {
            self.reground(layer_before.as_ref());
        }
        self.land_the_falls();
        for id in weigh {
            let mass_kg = self.carried_kg(id);
            if let Err(why) = self.physics.weigh(id, mass_kg) {
                self.problem(why.to_string());
            }
        }
    }

    /// How high what fell this tick comes down, once the ground is the tick's: on the ground,
    /// on the box of the body it falls into, and off the crest of the ridge a tool pushes.
    fn land_the_falls(&mut self) {
        let mut falls = std::mem::take(&mut self.soil_falls);
        let ground = |x: f64, z: f64| self.heights.as_ref().and_then(|h| h.height_at(x, z));
        for fall in &mut falls {
            if fall.how == FallKind::Push {
                for end in &mut fall.line {
                    if let Some(y) = ground(end[0], end[2]) {
                        end[1] = y;
                    }
                }
            }
            let height = match fall.onto {
                Some(body) => self.physics.pose(body).ok().map(|pose| {
                    let tall = self
                        .world
                        .entity(body)
                        .and_then(Entity::shape)
                        .map_or(0.0, |shape| shape.size[1]);
                    to_world(&pose, [0.0, tall, 0.0])[1]
                }),
                None => ground(fall.lands[0], fall.lands[2]),
            };
            if let Some(height) = height {
                fall.lands[1] = height;
            }
        }
        self.soil_falls = falls;
    }

    /// What the walls of `id`'s tool hold when its load lies level, cubic metres, and how
    /// high they stand, metres (from the tool's `wall_m`, else its capacity over the area of
    /// its shape's box; `None` without a shape or for a blade).
    fn struck_of(&self, id: EntityId, tool: &gamecraft_world::Tool) -> (f64, Option<f64>) {
        let footprint = self.world.entity(id).and_then(Entity::shape).map(|shape| {
            shape.size.first().copied().unwrap_or(0.0) * shape.size.get(2).copied().unwrap_or(0.0)
        });
        (tool.struck_m3(footprint), tool.wall_height_m(footprint))
    }

    /// The heap a tool carries above its walls (`heap`) goes over the wall it presses on
    /// most, a [`TOOL_SPILL_TICKS`]'th of it a tick once the soil's slope that way passes
    /// its angle of repose ([`Press::toward_slope`]), and is set down beside that wall, in
    /// the body's `frame`, clear of it by [`TOOL_DUMP_GAP_M`]; a spill once begun goes on at
    /// the rate it began with. What left this tick, and whether the ground moved. Nothing
    /// leaves past the tail's slope without the whole load going ([`Sim::step_tools`]), so
    /// the tail is never the side here.
    fn spill_heap(
        &mut self,
        id: EntityId,
        kept: &mut Kept,
        heap: &Heap,
        press: Press,
        frame: &Frame<'_>,
        settle_round: &mut Vec<([f64; 2], f64)>,
    ) -> (f64, bool) {
        if heap.surplus <= 1e-12 || press.toward_slope <= heap.tan_repose || press.toward == TAIL {
            return (0.0, false);
        }
        let rate = kept.spilling.unwrap_or(heap.surplus / TOOL_SPILL_TICKS);
        let out = heap.surplus.min(rate);
        // The whole heap the spill lays down and its foot: each tick's share is that share
        // of its cone, beside the wall.
        let whole = rate * TOOL_SPILL_TICKS;
        let reach = heap_reach_m(whole, heap.tan_repose).max(frame.cell * 0.5);
        let side = side_normal(press.toward, frame.facing);
        let beside = self.world.entity(id).and_then(|entity| {
            let size = entity.shape()?.size;
            let centre = beside_side(frame.pose, frame.turn, size, side, reach);
            let wall = entity
                .tool()
                .and_then(|tool| self.struck_of(id, tool).1)
                .unwrap_or(size[1]);
            Some((centre, wall_top(frame.pose, size, side, wall)))
        });
        let Some((centre, line)) = beside else {
            return (0.0, false);
        };
        match self.world.soil_pour_heap(centre, reach, out, &heap.soil) {
            Ok(_) => {
                kept.spilling = Some(rate);
                settle_round.push(pour_round(centre, reach, frame.cell));
                self.let_go_of_load(id, out, heap.load_now);
                self.soil_falls.push(SoilFall {
                    entity: id,
                    how: FallKind::Spill,
                    line,
                    lands: [centre[0], line[0][1], centre[1]],
                    foot_m: reach,
                    volume_m3: out,
                    soil: heap.soil.clone(),
                    onto: None,
                });
                (out, true)
            }
            Err(why) => {
                kept.spilling = None;
                self.problem(format!(
                    "the heap of entity {id}, pressed on its {}, could not be set down beside \
                     it: {why}",
                    side_name(press.toward)
                ));
                (0.0, false)
            }
        }
    }

    /// The density of the soil `name`, kilograms per cubic metre.
    fn density_of(&self, name: &str) -> f64 {
        self.world
            .soil(name)
            .map_or(Soil::EARTH.density_kg_m3, |soil| soil.density_kg_m3)
    }

    /// The soil the edge meets at the sample `at` of the layer's grid: the loose soil lying
    /// there, else the soil of the firm ground (`firm`: the ground before the layer).
    fn soil_at(&self, firm: &gamecraft_world::HeightField, at: [u32; 2]) -> String {
        let loose = self
            .world
            .soil
            .as_ref()
            .and_then(|layer| layer.get(at))
            .filter(|sample| sample.fill_m > 0.0)
            .and_then(|sample| sample.soil.clone());
        loose.unwrap_or_else(|| {
            self.world
                .ground_soil(firm, at[0] as usize, at[1] as usize)
                .to_owned()
        })
    }

    /// The chain of the tool `id`: its joint, and each joint above it up to the body it
    /// hangs from ([`gamecraft_world::World::actuator_head`]), at most
    /// [`ACTUATOR_CHAIN_MAX`] links; and the body the chain ends at when no joint holds it.
    fn chain_of(&self, id: EntityId) -> (Vec<Link>, Option<Head>) {
        let mut links = Vec::new();
        let mut head = None;
        let mut entity = id;
        for _ in 0..ACTUATOR_CHAIN_MAX {
            let Some(entity_now) = self.world.entity(entity) else {
                break;
            };
            let Some(joint) = entity_now.joint() else {
                if let (Ok(pose), Ok(velocity)) =
                    (self.physics.pose(entity), self.physics.velocity(entity))
                {
                    head = Some(Head { pose, velocity });
                }
                break;
            };
            links.push(Link {
                entity,
                joint: *joint,
                pose: self.physics.pose(entity).ok(),
            });
            match joint.other {
                Some(other) => entity = other,
                None => break,
            }
        }
        (links, head)
    }

    /// What the actuated joints of the chain can push with at `middle` along `u`, together:
    /// for each joint whose axis moves `middle` along `u`, its drive's limit over that
    /// moment arm (a hinge) or that share of its axis (a slider). A drive going somewhere
    /// pushes along the way only when its own motion is along it; one holding its place
    /// resists any way with all it has. The least of them was taken before 2026-12-21, and
    /// a bucket at the end of its curl, where its own hinge barely moves the edge downward,
    /// was held by 9 kN while its stick could push with 140 (and both, told to hold,
    /// stayed stalled for good). A joint a body the physics holds none for is left out;
    /// with none, what cannot be withstood is not bounded.
    fn capacity_along(&self, links: &[Link], middle: [f64; 3], u: [f64; 3]) -> f64 {
        let mut capacity: Option<f64> = None;
        for link in links {
            let Some(pose) = link.pose else {
                continue;
            };
            let arm = arm_along(&link.joint, &pose, middle, u);
            if arm.abs() <= TOOL_ARM_MIN {
                continue;
            }
            let Some((limit, _)) = drive_of(self, link) else {
                continue;
            };
            let asked = asked_of(self, link);
            capacity = Some(
                capacity.unwrap_or(0.0)
                    + if asked == 0.0 || arm * asked > 0.0 {
                        limit / arm.abs().max(TOOL_ARM_FLOOR_M)
                    } else {
                        0.0
                    },
            );
        }
        capacity.unwrap_or(f64::INFINITY)
    }

    /// Dry resistance on the tool's body along `way`, over the next step.
    fn hold_back(&mut self, id: EntityId, way: [f64; 3], most_n: f64, at: [f64; 3]) {
        if let Err(why) = self.physics.resist_at(id, way, most_n, at) {
            self.problem(why.to_string());
        }
    }

    /// Takes `out` cubic metres out of the load of `id`, which held `load_now`: the load keeps
    /// what each of its cubic metres weighed; a load that holds nothing is removed.
    fn let_go_of_load(&mut self, id: EntityId, out: f64, load_now: f64) {
        let left = load_now - out;
        let was = self
            .world
            .entity(id)
            .and_then(Entity::load)
            .map(|load| load.weighs_kg(self.density_of(&load.soil)))
            .unwrap_or(0.0);
        if let Some(entity) = self.world.entity_mut(id) {
            if left > 1e-9
                && let Some(load) = entity.load_mut()
            {
                load.volume_m3 = left;
                load.mass_kg = Some(was * (left / load_now));
            } else {
                entity.remove_component("load");
            }
        }
    }

    /// Gives the body `body` `into` cubic metres of `soil`, which weighed `mass_kg`: added to
    /// its load, or a load made for it; it weighs it from now on, and its next reading says
    /// it took it.
    fn receive(
        &mut self,
        body: EntityId,
        into: f64,
        soil: &str,
        mass_kg: f64,
        weigh: &mut Vec<EntityId>,
    ) {
        let density = self.density_of(soil);
        if let Some(entity) = self.world.entity_mut(body) {
            match entity.load_mut() {
                Some(load) => {
                    load.volume_m3 += into;
                    load.mass_kg = Some(load.weighs_kg(density) + mass_kg);
                }
                None => {
                    entity.set_component(Component::Load(SoilLoad::new(into, soil, Some(mass_kg))))
                }
            }
        }
        weigh.push(body);
        // The body's own reading comes after every bucket's of the tick; until it is first
        // made, what it took is kept for it.
        self.tools.entry(body).or_insert_with(Kept::fresh).received += into;
    }

    /// The body a load set down at `over` (on the ground's plane), falling from `height` up,
    /// lands in: the first body in id order, other than `from`, whose box's footprint holds
    /// the point and whose base is below `height`; with its room, cubic metres. `None` without
    /// one.
    fn body_under(&self, over: [f64; 2], height: f64, from: EntityId) -> Option<(EntityId, f64)> {
        self.tool_ids
            .iter()
            .copied()
            .filter(|id| *id != from)
            .find_map(|id| {
                let entity = self.world.entity(id)?;
                let tool = entity.tool()?;
                if tool.kind != ToolKind::Body {
                    return None;
                }
                let shape = entity.shape()?;
                let pose = self.physics.pose(id).ok()?;
                if pose.position[1] >= height {
                    return None;
                }
                let corners = box_corners(&pose, turn_of(&pose), shape.size, 0.0);
                in_patch(
                    [over[0], 0.0, over[1]],
                    corners[0],
                    corners[1],
                    corners[2],
                    corners[3],
                )
                .then(|| {
                    let load = entity.load().map_or(0.0, |load| load.volume_m3);
                    (id, (tool.capacity_m3() - load).max(0.0))
                })
            })
    }

    /// Where what the body cannot hold falls: the centre of a heap of `radius_m` beyond its
    /// tail, clear of the tail by [`TOOL_DUMP_GAP_M`] and of the body's footprint; `None` for
    /// a body without a shape or whose tail is under its middle.
    fn beside(&self, body: EntityId, radius_m: f64) -> Option<[f64; 2]> {
        let entity = self.world.entity(body)?;
        let tool = entity.tool()?;
        let shape = entity.shape()?;
        let pose = self.physics.pose(body).ok()?;
        let turn = turn_of(&pose);
        let middle = scale(
            add(to_world(&pose, tool.edge[0]), to_world(&pose, tool.edge[1])),
            0.5,
        );
        let facing = unit(xz_flat(sub(middle, pose.position)))?;
        let reach = box_corners(&pose, turn, shape.size, 0.0)
            .iter()
            .map(|corner| dot_xz(sub(*corner, middle), facing))
            .fold(0.0, f64::max)
            .max(0.0);
        let at = TOOL_DUMP_GAP_M + radius_m + reach;
        Some([middle[0] + facing[0] * at, middle[2] + facing[2] * at])
    }

    /// The samples of the ground a tool keeps what it sets down off: those within a cell of
    /// the footprint of every body that stands on its own (a dynamic body with a shape that
    /// no joint holds: a chassis, an undercarriage, a vehicle on its wheels, a crate), but
    /// those of `except`. Within a cell, because the ground's mesh rises from a sample to its
    /// neighbours: a sample a cell from a body's side lifts the ground under that side.
    fn kept_off(&self, except: &[EntityId]) -> BTreeSet<[u32; 2]> {
        let mut off = BTreeSet::new();
        let Some(heights) = &self.heights else {
            return off;
        };
        let cell = heights.cell_m();
        let [min_x, min_z] = heights.min();
        let (cols, rows) = (heights.cols(), heights.rows());
        for entity in self.world.entities() {
            if except.contains(&entity.id)
                || entity.joint().is_some()
                || self.physics.is_dynamic(entity.id) != Some(true)
            {
                continue;
            }
            let (Some(shape), Ok(pose)) = (entity.shape(), self.physics.pose(entity.id)) else {
                continue;
            };
            let corners = box_corners(&pose, turn_of(&pose), shape.size, cell);
            for (col, row) in samples_under(corners, min_x, min_z, cell, cols, rows) {
                let p = [min_x + col as f64 * cell, 0.0, min_z + row as f64 * cell];
                if in_patch(p, corners[0], corners[1], corners[2], corners[3]) {
                    off.insert([col as u32, row as u32]);
                }
            }
        }
        off
    }

    /// Whether the layer as it stands raises a sample of `off` by more than
    /// [`TOOL_GROUND_RISE_MPS`] allows in a tick over `before`, the layer as the tick began.
    fn rises_under(
        &self,
        before: Option<&gamecraft_world::SoilLayer>,
        off: &BTreeSet<[u32; 2]>,
    ) -> bool {
        let surface = |layer: Option<&gamecraft_world::SoilLayer>, at: [u32; 2]| {
            layer
                .and_then(|layer| layer.get(at))
                .map_or(0.0, |sample| sample.fill_m - sample.cut_m)
        };
        let budget = TOOL_GROUND_RISE_MPS * DT;
        off.iter().any(|at| {
            let rise = surface(self.world.soil.as_ref(), *at) - surface(before, *at);
            !rise.is_finite() || rise > budget
        })
    }

    /// The slump pass over the disc of `radius_m` round `centre`: what a tick set down
    /// stands at its angle of repose, nothing of it flowing onto the samples `off`.
    fn settle_round(
        &mut self,
        centre: [f64; 2],
        radius_m: f64,
        firm: &gamecraft_world::HeightField,
        off: &BTreeSet<[u32; 2]>,
    ) {
        let Some(mut layer) = self.world.soil.take() else {
            return;
        };
        let known: Vec<(String, Soil)> = Soil::NAMES
            .iter()
            .map(|name| (*name).to_owned())
            .chain(self.world.soils.keys().cloned())
            .map(|name| {
                let soil = self.world.soil(&name).unwrap_or(Soil::EARTH);
                (name, soil)
            })
            .collect();
        let settled = settle_soil_keeping_off(
            &mut layer,
            firm,
            |name| {
                known
                    .iter()
                    .find(|(known, _)| known == name)
                    .map_or(Soil::EARTH, |(_, soil)| *soil)
            },
            Some((centre, radius_m)),
            &|at| off.contains(&at),
        );
        if let Err(why) = settled {
            self.problem(format!(
                "the ground a tool moved could not be settled: {why}"
            ));
        }
        self.world.soil = (!layer.is_empty()).then_some(layer);
    }

    /// The ground after a tick of digging: rebuilt in place from the layer as it was, the
    /// terrain collider made again, and the water on the ground reading the ground the tool
    /// moved again, in this tick: the cut, what a bucket set down, the ridge a blade pushes
    /// and the slump all change the soil layer, so all come out here
    /// ([`gamecraft_world::HeightField::moved_from`]; `run-water.md`, *The ground moves*).
    fn reground(&mut self, layer_before: Option<&gamecraft_world::SoilLayer>) {
        let Some(heights) = self.heights.clone() else {
            return;
        };
        let before = Ground::shared(heights.clone(), self.natural.clone(), self.firm.clone());
        match self.world.reground_soil(layer_before, &before) {
            Ok(Some(ground)) => {
                let moved = ground.field.moved_from(&heights, &ground.tiles);
                self.heights = Some(ground.field);
                self.natural = ground.natural;
                self.firm = ground.firm;
                self.sync_terrain();
                self.runoff.ground_moved(
                    &self.world,
                    self.heights.as_deref(),
                    self.water.areas(),
                    &moved,
                );
            }
            Ok(None) => {}
            Err(why) => self.problem(format!(
                "the ground a tool moved could not be rebuilt: {why}"
            )),
        }
    }
}

/// The drive of a link's joint, where it has one: its actuator's limit and the speed the
/// simulation last asked of it, or its motor's torque and its speed. Radians and
/// newton-metres for a hinge, metres and newtons for a slider.
fn drive_of(sim: &Sim, link: &Link) -> Option<(f64, f64)> {
    let commanded = || sim.actuators.get(&link.entity).map(|kept| kept.commanded);
    match &link.joint.kind {
        JointKind::Revolute(revolute) => match (&revolute.actuator, &revolute.motor) {
            (Some(actuator), _) => Some((actuator.max_torque_nm, commanded()?)),
            (None, Some(motor)) => Some((motor.max_torque_nm, deg_to_rad(motor.target_dps))),
            (None, None) => None,
        },
        JointKind::Prismatic(prismatic) => prismatic
            .actuator
            .as_ref()
            .map(|actuator| (actuator.max_force_n, commanded().unwrap_or(0.0))),
        _ => None,
    }
}

/// Whether the actuator of `link` is going somewhere: its target is further from where its
/// joint is than [`TOOL_DRIVE_ARRIVED_DEG`] ([`TOOL_DRIVE_ARRIVED_M`] for a slider). An
/// axis moves the target every tick, and so does a target the actuator has not reached; one
/// at its target holds, whatever it is asked to correct its droop with. Read from the axis
/// alone (until 2026-12-21), a bucket sent by `sim.input`'s `targets` cut nothing and
/// curled into the ground uncut.
fn driving(sim: &Sim, link: &Link, rotary: bool) -> bool {
    let Some(kept) = sim.actuators.get(&link.entity) else {
        return false;
    };
    let Ok(now) = sim.physics.joint(link.entity) else {
        return false;
    };
    if rotary {
        wrap_deg_signed(kept.target - now.angle_deg).abs() > TOOL_DRIVE_ARRIVED_DEG
    } else {
        (kept.target - now.offset_m).abs() > TOOL_DRIVE_ARRIVED_M
    }
}

/// Whether the actuator of `link` has an order that lifts the point `middle`: an axis given
/// that way (a key held), or a target that lies further than [`TOOL_ORDER_DEG`]
/// ([`TOOL_ORDER_M`] for a slider) that way. Nearer than that is what a drive gives under a
/// load, not an order.
fn ordered_up(sim: &Sim, link: &Link, middle: [f64; 3]) -> bool {
    let (Some(pose), Some(kept), Ok(now)) = (
        link.pose,
        sim.actuators.get(&link.entity),
        sim.physics.joint(link.entity),
    ) else {
        return false;
    };
    let (way, least) = match &link.joint.kind {
        JointKind::Revolute(_) => (wrap_deg_signed(kept.target - now.angle_deg), TOOL_ORDER_DEG),
        _ => (kept.target - now.offset_m, TOOL_ORDER_M),
    };
    let axis = sim.actuator_axis_of(link.entity);
    let ordered = if axis != 0.0 {
        axis
    } else if way.abs() > least {
        way
    } else {
        0.0
    };
    ordered * motion_of(&link.joint, &pose, middle)[1] > 0.0
}

/// The speed a link's drive is asked to go at this tick, in the joint's own units (radians
/// or metres a second): an actuator's while it is going somewhere ([`driving`]), and a
/// motor's target. An actuator at its target holds its place, correcting its droop by small
/// speeds: it is not driving. On the first tick of an order the actuator's speed is still
/// zero (it ramps): then the sign of the way to its target is given, so that a drive told
/// to pull back along a way is known to before it moves.
fn asked_of(sim: &Sim, link: &Link) -> f64 {
    let towards = |rotary: bool| -> Option<f64> {
        let drive = sim.actuators.get(&link.entity)?;
        if drive.commanded != 0.0 {
            return Some(drive.commanded);
        }
        let now = sim.physics.joint(link.entity).ok()?;
        let gap = if rotary {
            wrap_deg_signed(drive.target - now.angle_deg)
        } else {
            drive.target - now.offset_m
        };
        Some(if gap > 0.0 {
            1.0
        } else if gap < 0.0 {
            -1.0
        } else {
            0.0
        })
    };
    match &link.joint.kind {
        JointKind::Revolute(revolute) => match (&revolute.actuator, &revolute.motor) {
            (Some(_), _) if driving(sim, link, true) => towards(true).unwrap_or(0.0),
            (None, Some(motor)) => deg_to_rad(motor.target_dps),
            _ => 0.0,
        },
        JointKind::Prismatic(prismatic) if driving(sim, link, false) => match &prismatic.actuator {
            Some(_) => towards(false).unwrap_or(0.0),
            None => 0.0,
        },
        _ => 0.0,
    }
}

/// How the point `at` moves per unit of the joint's own motion, on the world axes: a
/// slider's axis, or the turn of `at` about a hinge's axis through its anchor; nothing for
/// a joint that lets nothing move.
fn motion_of(joint: &gamecraft_world::Joint, pose: &Pose, at: [f64; 3]) -> [f64; 3] {
    let turn = DQuat::from_xyzw(
        pose.rotation[0],
        pose.rotation[1],
        pose.rotation[2],
        pose.rotation[3],
    );
    match &joint.kind {
        JointKind::Revolute(revolute) => {
            let axis = rotate(turn, revolute.axis);
            let anchor = to_world(pose, joint.anchor);
            cross(axis, sub(at, anchor))
        }
        JointKind::Prismatic(prismatic) => rotate(turn, prismatic.axis),
        _ => [0.0; 3],
    }
}

/// How a point `middle` moves along `u` per unit of the joint's own motion: the moment arm
/// of `middle` about a hinge's axis, signed, metres; a slider's axis share along `u`.
fn arm_along(joint: &gamecraft_world::Joint, pose: &Pose, middle: [f64; 3], u: [f64; 3]) -> f64 {
    dot(motion_of(joint, pose, middle), u)
}

/// Commands an actuated joint of a held tool's chain that moves `middle` along `u` to hold
/// where it is, this tick.
fn hold_link(sim: &mut Sim, link: &Link, middle: [f64; 3], u: [f64; 3]) {
    let Some(pose) = link.pose else {
        return;
    };
    let arm = arm_along(&link.joint, &pose, middle, u);
    if arm.abs() <= TOOL_ARM_MIN || drive_of(sim, link).is_none() {
        return;
    }
    // A drive going somewhere that pulls the edge back along the way helps against the
    // ground: it is left going.
    let asked = asked_of(sim, link);
    if asked != 0.0 && arm * asked <= 0.0 {
        return;
    }
    if link.joint.actuator().is_some() {
        if let Err(why) = sim.physics.drive_joint(link.entity, 0.0, true) {
            sim.problem(why.to_string());
        }
        if let Some(kept) = sim.actuators.get_mut(&link.entity) {
            kept.commanded = 0.0;
        }
    }
}

/// The samples `[col, row]` of a grid whose positions lie under the points, and a cell
/// round them.
fn samples_under(
    points: [[f64; 3]; 4],
    min_x: f64,
    min_z: f64,
    cell: f64,
    cols: usize,
    rows: usize,
) -> Vec<(usize, usize)> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in points {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[2]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[2]);
    }
    let mut out = Vec::new();
    let (Some(c0), Some(r0)) = (
        sample_of(min_x, cell, cols, lo[0] - cell),
        sample_of(min_z, cell, rows, lo[1] - cell),
    ) else {
        return out;
    };
    for row in r0..rows {
        let z = min_z + row as f64 * cell;
        if z > hi[1] + cell {
            break;
        }
        for col in c0..cols {
            let x = min_x + col as f64 * cell;
            if x > hi[0] + cell {
                break;
            }
            out.push((col, row));
        }
    }
    out
}

/// The sample nearest `x` on an axis that starts at `min` with samples `cell` apart, `n`
/// of them; `None` when `x` is a cell or more outside them.
fn sample_of(min: f64, cell: f64, n: usize, x: f64) -> Option<usize> {
    if !(cell > 0.0 && x.is_finite()) || n == 0 {
        return None;
    }
    let at = ((x - min) / cell).round();
    if at < -1.0 {
        return None;
    }
    let at = if at < 0.0 { 0.0 } else { at };
    usize::try_from(at as i64).ok().filter(|at| *at < n)
}

/// A point in the entity's own frame, in the world.
fn to_world(pose: &Pose, own: [f64; 3]) -> [f64; 3] {
    add(pose.position, rotate(turn_of(pose), own))
}

/// How the body is turned.
fn turn_of(pose: &Pose) -> DQuat {
    DQuat::from_xyzw(
        pose.rotation[0],
        pose.rotation[1],
        pose.rotation[2],
        pose.rotation[3],
    )
}

/// The corners of a box's footprint on the ground's plane, `out` beyond its sides: the box
/// of `size` whose base is the pose's position, turned as the body is.
fn box_corners(pose: &Pose, turn: DQuat, size: [f64; 3], out: f64) -> [[f64; 3]; 4] {
    let (hx, hz) = (size[0] * 0.5 + out, size[2] * 0.5 + out);
    [
        [-hx, 0.0, -hz],
        [hx, 0.0, -hz],
        [hx, 0.0, hz],
        [-hx, 0.0, hz],
    ]
    .map(|corner| add(pose.position, rotate(turn, corner)))
}

/// What a tool's load presses on, in the body's own frame (`docs/design/soil.md`, *Bodies
/// that carry*): the effective gravity is gravity less the body's horizontal acceleration,
/// turned into the body's frame; its share along the floor over its share across it is the
/// slope a heap on the floor lies on (the floor's tilt, and the lateral acceleration over
/// gravity), and the heap slides toward the side of the box that slope points to most. A
/// free surface of loose soil holds while that slope is at most the tangent of its angle of
/// repose: the standard approximation of a granular heap, a Coulomb material whose friction
/// is its repose.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    /// The tangent of the effective slope toward the body's own +x and +z.
    slope: [f64; 2],
    /// The side the load presses on most: an index into [`SIDES`].
    toward: usize,
    /// The effective slope toward that side, as a tangent; infinite when the floor faces
    /// down under the effective gravity and nothing holds the load.
    toward_slope: f64,
}

impl Press {
    /// The effective slope, degrees: the angle whose tangent is the slope's size.
    fn slope_deg(&self) -> f64 {
        let [sx, sz] = self.slope;
        rad_to_deg((sx * sx + sz * sz).sqrt().patan())
    }

    /// The side the load presses on most ([`side_name`]), once it presses at all: a level
    /// tool at rest presses on no side, and names none.
    fn side_name(&self) -> &'static str {
        let [sx, sz] = self.slope;
        if sx * sx + sz * sz > 1e-24 {
            side_name(self.toward)
        } else {
            ""
        }
    }
}

/// The press of a load in a body turned `turn`, accelerating at `accel` (metres per second
/// squared, the world's axes; only its horizontal part counts), whose tail lies toward
/// `facing` (a unit vector of the body's own frame, on its floor).
fn press_of(turn: DQuat, accel: [f64; 3], facing: [f64; 3]) -> Press {
    let gravity = sub([0.0, -GRAVITY_MPS2, 0.0], accel);
    let own = rotate(turn.conjugate(), gravity);
    let [gx, gy, gz] = own;
    let across = -gy;
    let (slope, inverted) = if across > 1e-9 {
        ([gx / across, gz / across], false)
    } else {
        ([0.0; 2], true)
    };
    let mut press = Press {
        slope,
        toward: TAIL,
        toward_slope: f64::NEG_INFINITY,
    };
    if inverted {
        press.toward_slope = f64::INFINITY;
        return press;
    }
    let [sx, sz] = slope;
    for (side, normal) in (0..SIDES.len()).map(|side| (side, side_normal(side, facing))) {
        let toward = sx * normal[0] + sz * normal[2];
        if toward > press.toward_slope {
            press.toward = side;
            press.toward_slope = toward;
        }
    }
    press
}

/// The outward normal of the side `side` of a tool's box ([`SIDES`]) in the body's own
/// frame, on its floor: the tail lies toward `facing`; the front is opposite; the right is
/// the tail's way turned a quarter turn counter-clockwise seen from above (up cross facing),
/// and the left is opposite.
fn side_normal(side: usize, facing: [f64; 3]) -> [f64; 3] {
    let [fx, _, fz] = facing;
    match side {
        TAIL => facing,
        1 => [-fx, 0.0, -fz],
        2 => [-fz, 0.0, fx],
        _ => [fz, 0.0, -fx],
    }
}

/// The name of the side `side` ([`SIDES`]); empty for a number that is not one.
fn side_name(side: usize) -> &'static str {
    SIDES.get(side).copied().unwrap_or("")
}

/// A tool's load above its walls, as [`Sim::spill_heap`] reads it.
struct Heap {
    /// What the load carries above the walls, cubic metres.
    surplus: f64,
    /// The whole load, cubic metres.
    load_now: f64,
    /// The soil of the load.
    soil: String,
    /// The tangent of that soil's angle of repose.
    tan_repose: f64,
}

/// Where a tool stands this tick, as [`Sim::spill_heap`] sets soil down beside it.
struct Frame<'a> {
    pose: &'a Pose,
    turn: DQuat,
    /// The ground's cell, metres.
    cell: f64,
    /// The way to the tool's edge from its base, on its floor (its own frame).
    facing: [f64; 3],
}

/// Where a body's load lands when it tips: the middle of the tail's edge, `radius_m` (the
/// foot of the heap), [`TOOL_DUMP_GAP_M`] and [`TOOL_HEAP_SKIRT_M`] more beyond it, on the
/// ground. The soil leaves at the tail's edge, falls from its height and piles where it
/// lands, clear of the body.
fn heap_beyond(middle: [f64; 3], facing: [f64; 3], radius_m: f64) -> [f64; 2] {
    let at = TOOL_DUMP_GAP_M + radius_m + TOOL_HEAP_SKIRT_M;
    [middle[0] + facing[0] * at, middle[2] + facing[2] * at]
}

/// Where a heap above a tool's walls lands when it goes over the side of the box whose
/// outward normal is `side` (the body's own frame): the middle of that side, `radius_m` (the
/// foot of the heap), [`TOOL_DUMP_GAP_M`] and [`TOOL_HEAP_SKIRT_M`] more beyond it, clear of
/// the wall.
fn beside_side(
    pose: &Pose,
    turn: DQuat,
    size: [f64; 3],
    side: [f64; 3],
    radius_m: f64,
) -> [f64; 2] {
    let half = [
        side[0] * size.first().copied().unwrap_or(0.0) * 0.5,
        0.0,
        side[2] * size.get(2).copied().unwrap_or(0.0) * 0.5,
    ];
    let face = to_world(pose, half);
    let out = unit(xz_flat(rotate(turn, side)))
        .or_else(|| unit(xz_flat(rotate(turn, [0.0, 0.0, -1.0]))))
        .unwrap_or([0.0, 0.0, -1.0]);
    let at = TOOL_DUMP_GAP_M + radius_m + TOOL_HEAP_SKIRT_M;
    [face[0] + out[0] * at, face[2] + out[2] * at]
}

/// The top of the wall a heap goes over, its two ends in the world: `wall_m` over the floor
/// of the box of `size` at `pose`, on the side whose outward normal is `side`.
fn wall_top(pose: &Pose, size: [f64; 3], side: [f64; 3], wall_m: f64) -> [[f64; 3]; 2] {
    let (hx, hz) = (size[0] * 0.5, size[2] * 0.5);
    [1.0, -1.0].map(|end| {
        to_world(
            pose,
            [
                side[0] * hx + end * side[2] * hx,
                wall_m,
                side[2] * hz - end * side[0] * hz,
            ],
        )
    })
}

/// The slump pass round what a tick poured: the heap's disc, grown by
/// [`TOOL_SETTLE_RING_CELLS`], so what the heap meets on the ground moves with it.
fn pour_round(centre: [f64; 2], radius_m: f64, cell: f64) -> ([f64; 2], f64) {
    (centre, radius_m + TOOL_SETTLE_RING_CELLS * cell)
}

/// The radius of the foot of a heap of `volume_m3` at a slope of `tan`: that of a cone of
/// the volume, `(3V / (pi tan))^(1/3)`; 0 for nothing.
fn heap_reach_m(volume_m3: f64, tan: f64) -> f64 {
    if !(volume_m3 > 0.0 && tan > 0.0 && tan.is_finite()) {
        return 0.0;
    }
    (3.0 * volume_m3 / (std::f64::consts::PI * tan)).pcbrt()
}

/// The tangent of the angle of repose of the soil `name` as the world knows it.
fn tan_repose_of(sim: &Sim, name: &str) -> f64 {
    deg_to_rad(sim.world.soil(name).unwrap_or(Soil::EARTH).repose_deg).ptan()
}

/// How a point of a body moves with it.
fn at_point(velocity: &Velocity, pose: &Pose, p: [f64; 3]) -> [f64; 3] {
    add(
        velocity.linear,
        cross(velocity.angular, sub(p, pose.position)),
    )
}

/// Whether `p` lies in the patch with the corners `a`, `b`, `c`, `d` in order, on the
/// ground's plane; a patch flattened to a line is its line.
fn in_patch(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> bool {
    in_triangle(xz(p), xz(a), xz(b), xz(c)) || in_triangle(xz(p), xz(a), xz(c), xz(d))
}

/// The height of the patch with the line `a`-`b` and the line `c`-`d` at `p`, on the
/// ground's plane: along the lines as `p` is along them, and between them as `p` is between
/// them, both kept to the patch.
fn patch_height(p: [f64; 3], a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> f64 {
    let m0 = scale(add(a, b), 0.5);
    let e = scale(add(sub(b, a), sub(d, c)), 0.5);
    let n = dot_xz(e, e);
    let s = if n > 1e-12 {
        (dot_xz(sub(p, m0), e) / n).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let l0 = lerp3(a, b, s);
    let l1 = lerp3(c, d, s);
    let m = sub(l1, l0);
    let n = dot_xz(m, m);
    let t = if n > 1e-12 {
        (dot_xz(sub(p, l0), m) / n).clamp(0.0, 1.0)
    } else {
        0.0
    };
    l0[1] + (l1[1] - l0[1]) * t
}

/// A face of a tool's box that looks downward: the centre of the face, its outward
/// normal, its two sides (directions and half lengths) and how far its corners descend in
/// the tick.
struct DownFace {
    at: [f64; 3],
    normal: [f64; 3],
    along: [f64; 3],
    along_half: f64,
    across: [f64; 3],
    across_half: f64,
    descends: f64,
}

/// A face within this much of straight down is a floor: the ground under it is cut a cell
/// beyond its sides too, so the mesh does not rise into them.
const FLOOR_LIKE: f64 = 0.5;

/// The lowest point of a box straight over the ground's point `p`: where its downward
/// faces are over `p`, at the point of the face that a vertical line through `p` meets
/// (a face that stands nearly upright is met by few samples); the lowest of those, less
/// how far the face descends in the tick. None where no face is over `p`: the sample is
/// beside the box.
fn box_floor(p: [f64; 3], faces: &[DownFace], cell: f64) -> Option<f64> {
    faces
        .iter()
        .filter_map(|face| {
            let normal = face.normal;
            // A vertical face has no floor: where its plane is over a sample is nowhere.
            if normal[1] > -0.2 {
                return None;
            }
            let slope = normal[0] * (p[0] - face.at[0]) + normal[2] * (p[2] - face.at[2]);
            let y = face.at[1] - slope / normal[1];
            let over = [p[0], y, p[2]];
            let du = dot(sub(over, face.at), face.along);
            let dv = dot(sub(over, face.at), face.across);
            let floor_like = if normal[1] <= -FLOOR_LIKE { cell } else { 0.0 };
            let within = du.abs() <= face.along_half + floor_like
                && dv.abs() <= face.across_half + floor_like;
            (within && y.is_finite()).then_some(y - face.descends)
        })
        .reduce(f64::min)
}

/// Whether `p` lies in the triangle `(a, b, c)` on the plane, or on one of its sides: a
/// patch flattened to a line is its line.
fn in_triangle(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
    const EPSILON: f64 = 1e-12;
    let side = |from: [f64; 2], to: [f64; 2]| {
        let u = [to[0] - from[0], to[1] - from[1]];
        let v = [p[0] - from[0], p[1] - from[1]];
        u[0] * v[1] - u[1] * v[0]
    };
    let d = [side(a, b), side(b, c), side(c, a)];
    if !(d.iter().any(|d| *d < -EPSILON) && d.iter().any(|d| *d > EPSILON)) {
        return true;
    }
    dist_to_segment(p, a, b) <= ON_THE_EDGE_M
        || dist_to_segment(p, b, c) <= ON_THE_EDGE_M
        || dist_to_segment(p, c, a) <= ON_THE_EDGE_M
}

/// The distance from `p` to the segment `a`-`b` on the plane.
fn dist_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let n = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if n > 0.0 {
        (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / n).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    ((p[0] - q[0]) * (p[0] - q[0]) + (p[1] - q[1]) * (p[1] - q[1])).sqrt()
}

/// How far the tool's body reaches behind the middle of its edge along the ground, away
/// from `flat` (the way it faces): from the edge to the body's base.
fn reach_behind(base: [f64; 3], middle: [f64; 3], flat: [f64; 3]) -> f64 {
    dot(sub(base, middle), [-flat[0], 0.0, -flat[2]])
        .max(0.0)
        .clamp(0.0, gamecraft_world::limits::TOOL_EDGE_MAX_M)
}

/// The ground's plane of a point.
fn xz(p: [f64; 3]) -> [f64; 2] {
    [p[0], p[2]]
}

/// A direction kept to the ground's plane.
fn xz_flat(p: [f64; 3]) -> [f64; 3] {
    [p[0], 0.0, p[2]]
}

fn dot_xz(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[2] * b[2]
}

fn rotate(turn: DQuat, v: [f64; 3]) -> [f64; 3] {
    (turn * DVec3::from_array(v)).to_array()
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length_of(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = length_of(a);
    (length > 1e-12).then(|| scale(a, 1.0 / length))
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
