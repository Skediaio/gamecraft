//! The GameCraft simulation (layer L2): a world that runs.
//!
//! A [`Sim`] owns a copy of a world document and advances it in fixed steps of [`DT`] seconds.
//! Characters move because of [`Input`] records, whoever wrote them (a keyboard, a script, an
//! agent, the network). The same world and the same inputs give bit-identical state on every
//! platform; [`Sim::state_hash`] is the oracle for that (AGENTS.md, rule 3).
//!
//! A running world can be changed between two ticks with [`Sim::replace_world`]: that is the
//! game master's hand (AGENTS.md, rule 6). The take-over costs what the change touched, and
//! gives the same state as one of the whole world ([`Sim::replace_world_whole`]).
//!
//! # Scenario events
//!
//! After the characters have moved, every tick detects [`Event`]s and keeps them until
//! [`Sim::take_events`] hands them out:
//!
//! - **time**: the end of the tick (`tick * DT`) reached the `at_s` of an enabled `time`
//!   trigger of the world, which the tick before had not (an `at_s` of 0 fires on the first
//!   tick);
//! - **enter** and **leave**: a character came inside, or is no longer inside, the zone of an
//!   entity with a `zone` component (see [`gamecraft_world::Zone`]). Membership is kept from
//!   tick to tick, starting empty, so a character inside a zone at the start enters on the
//!   first tick. A removed zone or character drops its membership without an event;
//! - **interact**: a character's input `interact` went from false to true (held, it fires
//!   once) and an `interactable` is within reach of its eye and faced, within 45 degrees; the
//!   event names the nearest one;
//! - **timer**: a timer started with [`Sim::start_timer`] ran down to zero ([`TimerRun`]), once
//!   each time it is started, in the order of the timers' ids.
//!
//! The events of a tick are ordered by time first (by `at_s`), then the timers (by id), then
//! by the acting character's id, then by the zone's or target's id (leave, enter, then
//! interact for the same pair). The state hash covers zone membership, the held interaction
//! and the timers that were started, not the events waiting to be taken. Lights and tags do
//! not affect the simulation.
//!
//! # Projectiles, health and behaviour
//!
//! Every tick runs, in this order: the clocks of wounds ([`PendingDown`]) that count to this
//! tick down their characters, the behaviours decide ([`behaviour`] docs: they write the
//! input of their characters), the characters move (a character that is down takes no input; a
//! landing from a fall costs health: [`falls`]), the rigid bodies move (one step of the
//! physics, then each body's pose is written into its entity; [`physics`], *Rigid bodies*
//! below), the children of what moved are carried at their place in its frame (`hierarchy`),
//! the launchers fire (inputs holding `fire`; [`combat`] docs), and the projectiles
//! fly ([`ballistics`] for the flight, [`combat`] for hits, damage and `down`; the characters a
//! segment may hit are found through the cells of the tick, [`cells`]). Then the events
//! above are detected. The events of a tick are the scenario events above, then the `down` of
//! the clocks that ran out at its start (in id order), then the vaults started, then the
//! events of the landings that hurt (a `fall`, with the `down` of a fall that used up a
//! health; in id order of the characters), then `heard`, `hit`, `wounded`, `bleeding` and `down` in
//! the order they happened (shots in id order of the shooter, projectiles in id order). A shot
//! of [`Sim::fire`] (between two ticks) is heard at once. An input that holds `aiming` fires
//! down the sights: the same draw in a quarter of the cone.
//!
//! A fall hurts ([`falls`]): a character with a `health` that lands faster than
//! [`FALL_SAFE_MPS`] loses health, from [`FALL_FATAL_MPS`] all of it.
//!
//! A wound takes a character out after seconds, not at once ([`combat`] docs, *A wound's
//! clock*): a hit in a zone with `down_after_s` starts a clock, the character fights on until
//! the tick it counts to, and is down from that tick on with a `delayed` `down` event, unless
//! it went down earlier. So does bleeding ([`bleed`] docs): a hit in a zone with
//! `bleed_ml_per_min` opens a wound, every tick costs blood at the rates of the wounds added
//! up, and when the loss reaches `bleed_down_share` of the character's blood it is down from
//! that tick on, `delayed` and `cause: bleed`, unless it went down earlier. A character can
//! treat a wound as an input ([`treat`] docs): a tourniquet, a dressing, a splint or a heal,
//! an item's data or a tourniquet's seconds, applied over whole ticks by a treater that
//! stands still within reach, changes the body from the tick it is done (a heal restores from
//! the next tick on), with `treating`, `treated`, `treatment_interrupted` and
//! `treatment_dropped` events.
//!
//! In a world with `sound` settings every sound is heard by level at the ear ([`sound`]), and
//! when it reaches it: a sound's `heard` events are given out in the tick the sound arrives,
//! a shot's as `blast` events with their band, a round faster than sound that passes near an
//! ear as a `crack` before the blast, each with when it arrived, from how far and from where;
//! within a tick they come last, in the order they arrived. A world without them hears a shot
//! within the launcher's `sound_range_m` as it always did, as the shot is made, and nothing
//! else sounds. The host may listen with an ear of its own ([`Sim::listen`]).
//!
//! A character carries either a `launcher` or `weapons`: named slots, each with its own
//! launcher, one of them in its hands ([`weapons`] docs, *Carried weapons*). Wherever the
//! simulation reads a character's launcher it takes the one in the hands
//! ([`Sim::launcher_of`]); an input's `weapon` switches to another slot (the next, the
//! previous, one by name or index), which takes the slot drawn's `switch_s`, during which the
//! character fires nothing; each slot keeps its own magazine, fire mode and zero; and a
//! `weapon` event says who switched from which to which. The held parts of a weapon
//! ([`parts`]) are those of the launcher in the hands as well: a switch starts the parts of
//! the slot drawn where it declares them, its selector lever at that slot's fire mode.
//!
//! Perception (what a character sees) is described in [`perception`]; the ray maths it shares
//! with the engine's queries is [`ray`]; the leaves of the plants along the line shorten the
//! range ([`vegetation`]), a moving target is seen farther and a shot reveals its shooter for
//! a while. Water is [`water`]: a character whose feet are under
//! the surface wades, slower by depth, and water deeper than [`water::WADE_MAX_DEPTH_M`] is
//! refused, unless its `character` has a `swim` block on: then it floats at the surface and
//! swims across ([`water`], *Swimming*), dives by its input and holds its breath under water
//! ([`dive`]).
//!
//! A behaviour whose `path` is `nav` walks the corners of a route over the navigation mesh
//! that the engine hands the simulation ([`walk`]: [`Sim::set_walk`]); one without a walk goes
//! in a straight line. The same behaviour, fighting, searching or returning, walks the way
//! towards its goal the engine hands it ([`steer`]: [`Sim::set_steer`]), asks for one every
//! tick it has none for where it heads ([`Sim::wanted`]), and gives way to other characters
//! as it walks ([`avoid`]).
//!
//! No GPU, no files, no clock, no threads.
//!
//! # The model (M0: characters on terrain among solid shapes)
//!
//! Every tick steps the characters one by one in id order:
//!
//! 1. **Facing.** With an input record the entity's `rotation_y_deg` becomes the input's
//!    (wrapped) `yaw_deg`. Without one the character keeps its rotation and wants no motion.
//!    An input that holds a [`Face`] turns first: at the start of every tick, after the
//!    behaviours decided and before anybody moves, characters in id order get the `yaw_deg`
//!    that faces the point, or the entity's [`aim::aim_point`] (a character's chest), from
//!    where they stand; with [`Face::Entity`] `pitch` and a launcher, also the `pitch_deg`
//!    that allows for the drop in a vacuum from the bore
//!    ([`behaviour::aim_pitch_deg`], as behaviours aim; [`aim::solve`] gives the exact
//!    solution against drag and wind), less the elevation of the launcher's zero (`aim` docs,
//!    *The elevation of a zero*). A point under the character's feet, or an entity that
//!    no longer exists, leaves the facing as it was. A character that is down does not turn.
//! 2. **Wanted horizontal velocity.** `yaw_forward(yaw) * forward + right * right`, the
//!    `(forward, right)` pair clamped to the unit disc, times `run_speed_mps` when running
//!    and `walk_speed_mps` otherwise, by the posture's share of it ([`stance`]) and the
//!    input's pace ([`pace`]); "right" is the facing turned 90 degrees clockwise seen from
//!    above. It applies at once, on the ground and in the air: there is **no inertia or
//!    friction** in M0. [`Body::velocity`] holds this wanted horizontal velocity, even on a
//!    tick a wall or a slope held the character back.
//! 3. **Jump and gravity.** A grounded character with `jump` gets `jump_speed_mps` upwards and
//!    leaves the ground. In the air `vy -= GRAVITY_MPS2 * DT`, then `y += vy * DT`
//!    (semi-implicit Euler: velocity first). A character whose `character` has a `jump` block
//!    jumps as a platformer's does ([`gamecraft_world::Jump`], *A platformer's jump*): within
//!    `coyote_ticks` of walking off an edge a press still jumps (once), a rise with the button
//!    let go and a fall take the block's gravities. Without the block nothing of this counts,
//!    and the character moves as it did before the block existed, to the bit.
//! 4. **Slope limit.** A character standing on the terrain does not take a horizontal step
//!    over which the terrain rises more than `tan(max_slope_deg)` per metre; it stays where it
//!    is that tick. Downhill is always allowed, and there is no sliding: a character without
//!    input stands still on any slope.
//! 5. **Water.** A character whose feet are below the surface of a water area (a `water`
//!    component: [`gamecraft_world::water`]) wades: it keeps the ground under the water and
//!    goes slower by the depth at its feet, its full speed up to [`water::WADE_FREE_DEPTH_M`]
//!    (0.5 m), [`water::WADE_SLOWEST_SHARE`] (0.4) of it from [`water::WADE_MAX_DEPTH_M`]
//!    (1.5 m), linearly in between. Water deeper than 1.5 m is refused: a character on dry or
//!    wadeable ground does not step into it (the step is not taken); one that is in it wades
//!    at the slowest share until it is out. A character whose `character` has a `swim` block
//!    on swims instead ([`water`], *Swimming*): in water deeper than 1.5 m it floats, its
//!    feet `float_depth_m` under the surface (the water is ground to it: it follows the
//!    surface, not the bed, lands on it after a fall and stands up as it goes), moves at
//!    `speed_mps`, fires nothing, and walks out where the water is wadeable again. A `water`
//!    that flows (`flow`) carries what is in it ([`water`], *Flow*): a swimmer at the whole
//!    flow, a wader at a share of it that grows with the depth, and a rigid body in the water
//!    by drag towards the flow's velocity. The crouch input takes a swimmer under and the jump
//!    brings it up, and under water it spends its breath and drowns when it is spent
//!    ([`dive`]). Rays pass through water; projectiles do not since 2026-12-08
//!    ([`ballistics`], *In water*), and lines of sight are shortened by the metres of their way
//!    under the surface since 2026-12-09 ([`perception`], *Sight under water*).
//! 6. **Solids block.** A solid model with a `box` collider counts as a solid box: its asset's
//!    bounding box ([`gamecraft_world::ModelBox`], derived by the host), scaled and turned by
//!    its entity. A model whose asset has no bounds does not collide. With the `trimesh`
//!    collider a model is the triangles of its collision meshes (`solid::Mesh`), where their
//!    nodes place them: surfaces to stand on, to be roofed by and to be stopped at. They have
//!    no inside: a wall pushes a circle off it, and nothing is pushed out of a corner or from
//!    under a deck. A solid box, sphere or
//!    cylinder (turned by its entity's yaw, and tipped by its pitch and roll where it has
//!    them: a tipped box by its corners; sized by `size * scale`, standing on its entity's
//!    position) whose
//!    vertical span overlaps the character's (feet to feet + `height_m`) and whose top is more
//!    than [`STEP_HEIGHT_M`] above the feet pushes the character's circle (`radius_m`) out of
//!    its footprint: circle against rotated rectangle for a box, circle against circle for a
//!    cylinder or a sphere (the sphere's widest circle within the overlap). Up to
//!    [`MAX_PUSH_ITERATIONS`] rounds; two coinciding centres push along +X. A grounded
//!    character that a solid holds back from where it wanted to go **steps up**: when its
//!    circle there meets a step (a box or a cylinder whose top is above its feet and at most
//!    [`STEP_HEIGHT_M`] above them, and whose body the character overlaps where it stands),
//!    it is lifted onto the lowest of them on which the whole capsule fits, as no solid pushes
//!    its circle there once it stands on it. So a slab above a stair, a wall from the tread
//!    the walker stands on and a step from the next one, no longer holds it at that next
//!    tread's face. Otherwise the character stays where the solid pushed it.
//! 7. **Ground.** The ground under the character's centre is the highest of the terrain and
//!    the tops of the solid boxes and cylinders whose footprint contains the centre and whose
//!    top is at most [`STEP_HEIGHT_M`] above the feet (so a low box is a step to stand on). A
//!    falling character whose feet reach the ground lands (`vy = 0`, grounded), at the speed
//!    it had at the end of that tick; faster than [`FALL_SAFE_MPS`] the landing costs a
//!    character with a `health` some of it ([`falls`]). A fall into water deep enough to swim
//!    in is by the speed the feet crossed the surface with, and costs nothing up to
//!    [`falls::WATER_SAFE_ENTRY_MPS`]. A grounded
//!    character follows the ground up, and down by at most [`STEP_HEIGHT_M`] per tick; a
//!    larger drop makes it fall from the next tick on. It is not lowered off the top its
//!    circle still rests on (a box's or a cylinder's top at its feet) when a solid would push
//!    it at the lower level: it stays on that edge until its circle leaves it or the ground
//!    under its centre comes up to it.
//!    What is put under the ground comes up on it; what falls past the ground (near the floor
//!    of the world, or faster than 10 m/s) reads the ground within reach of it only and
//!    lands on the floor of the world (`motion.rs` docs, 2026-12-28).
//! 8. **The edge of the world.** With a terrain, the centre stays inside the terrain square.
//!    Without any ground within reach beneath, a character falls to [`FALL_FLOOR_M`] (the
//!    floor under a terrain that lies lower) and rests there, and the terrain over it is
//!    nothing to it: who falls beyond the edge lies on the floor where they fell. Positions
//!    also stay within the world document's coordinate limit, and no non-finite number is
//!    ever written.
//!
//! 9. **Posture.** Before it moves, a character's posture moves towards what its input asks
//!    ([`stance`] docs): the stance and its height, the lean and where the head looks, each at
//!    a limited rate. The posture sets this tick's speed (a crouch is slower, prone crawls,
//!    neither runs nor jumps), the height of the collider the solids push, the eye (and so
//!    the muzzle and what the character sees) and how steadily it shoots. A body rises only
//!    as far as the ceiling above it allows, and a lean or a rise stops where the eye would
//!    come within [`stance::EYE_CLEARANCE_M`] of what is solid (a wall beside the character,
//!    the ground).
//! 10. **Vault.** A press of `vault` ([`vault`] docs) finds the obstacle along the facing
//!     and starts a move along a fixed path over or onto it: the feet rise, the body crosses,
//!     and it lands whole. Until it lands the body is off the ground, takes no walking or
//!     jumping, fires nothing and stands up as it goes.
//!
//! Characters walk through each other, with one exception: a behaviour that steers over the
//! navigation mesh towards what moves gives way to other characters and is kept out of theirs
//! ([`avoid`]); nobody else is ever moved by another character. What M0 leaves out: a shape
//! on a character's own entity is ignored as an obstacle; a character's entity `scale` does
//! not change its size or speed; spheres block but are not ground to stand on; plants are
//! no obstacles; there are no rigid bodies, inertia or friction.
//!
//! # Rigid bodies (M4: entities a `body` component makes dynamic)
//!
//! An entity with a `body` component is a rigid body while the simulation runs: its `shape`
//! (a box, a cylinder or a sphere), or without one its `model`'s bounding box, is a dynamic
//! body of the physics behind [`physics`], at the entity's pose. Every tick, after the
//! characters have moved, the physics steps once ([`DT`] in four substeps) and each body's
//! position and three angles are written into its entity, so everything that reads entities
//! sees bodies where they are ([`Sim::rigid_bodies`] lists them with their velocities). A
//! body is moved by `body.set_velocity`, `body.impulse` and `body.teleport` between two
//! ticks, and by a World command: a change that touches a body's entity starts it again at
//! rest where the document puts it; the others go on flying.
//!
//! While the world has a dynamic body, the terrain and the solid shapes and models are fixed
//! colliders of the physics, and bodies land on them; a world without one keeps none of
//! that, and its tick has no physics at all. Walkers meet the current solids of bodies,
//! ride their supports, and act on light bodies through kinematic capsules and bounded pushes.
//! The state hash gains every dynamic body's pose, velocity and sleeping flag, written only
//! when there is one, so a world without bodies hashes as before. What could not be done is
//! in [`Sim::problems`]: a body that could not be built (a model whose asset was not measured
//! yet, a world over the physics' cap) is left out until the next change, and a body whose
//! pose leaves the world is taken out for good, its entity keeping its last pose.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use gamecraft_math::{
    DQuat, Orientation, Portable, StateHasher, deg_to_rad, rad_to_deg, wrap_deg, yaw_of,
};
use gamecraft_world::layers::{LayerMasks, LayerTable};
use gamecraft_world::limits::{MAX_COORDINATE_M, SOIL_COMPACT_MIN_SETTLE_M};
use gamecraft_world::statemachine::Machine;
use gamecraft_world::{
    Deformation, Entity, EntityId, Factors, FireMode, Ground, HeightField, Launcher, LinkKind,
    LoadFactors, Part, PartRole, PartStates, Relation, Rest, RestStance, SeatTaken, Task,
    WalkStyle, World,
};
pub use index::SpatialIndex;
mod origin;
pub use origin::LayerOrigin;
use serde::{Deserialize, Serialize};

use crate::bleed::Bleeding;
use crate::derived::{Copies, Derived};
use crate::physics::{MAX_MESH_TRIANGLES, MAX_MESH_VERTICES, TERRAIN_FRICTION};
use crate::treat::Treatment;
pub mod actions;
pub mod actuators;
pub mod ai;
pub mod aim;
pub mod avoid;
pub mod ballistics;
pub mod behaviour;
mod bleed;
/// Breaking: an entity with a `breakable` component replaced by its pieces as bodies.
pub mod breaking;
pub mod burst;
pub mod carry;
pub mod cells;
mod chain;
pub mod climb;
pub mod clips;
mod clock;
pub mod collapse;
mod colliders;
pub mod combat;
pub mod compaction;
pub mod cover;
mod decompose;
mod derived;
mod dive;
mod doors;
pub mod drag;
pub mod drive;
pub mod drivetrain;
mod events;
mod fall_world;
pub mod falls;
/// Felling: a tree that is cut falls as a body, hinged to its stump while it falls.
pub mod felling;
pub mod held_back;
mod hierarchy;
mod incapacity;
pub mod index;
mod ischaemia;
mod kit;
pub mod loose;
mod lower;
mod motion;
pub mod mounts;
pub mod pace;
mod parts;
pub mod patrol;
pub mod penetrate;
pub mod perception;
pub mod physics;
pub mod placed;
pub mod placement;
pub mod profile;
mod queries;
pub mod ray;
pub mod reports;
pub mod righting;
mod runoff;
mod ruts;
mod seats;
pub mod soil;
mod solid;
pub mod sound;
pub mod stance;
pub mod steer;
mod still;
pub mod sway;
pub mod tasks;
pub mod teams;
pub mod thing_cells;
pub mod throw;
pub mod tools;
pub mod tracks;
mod transfer;
pub mod treat;
pub mod vault;
pub mod vegetation;
pub mod vehicle_damage;
pub mod vehicle_dynamics;
pub mod walk;
pub mod water;
pub mod weapon;
pub mod weapons;
pub mod wear;
mod wetness;
pub mod zones;

pub use actuators::{
    ActuatorRead, Assembly, CARRIED_SPEED_MAX_MPS, CARRIED_UP_MIN, HASH_MARK_ACTUATOR_AXES,
    HASH_MARK_ACTUATORS, STALL_TICKS,
};
pub use ai::{Ai, CoverNow, CoverPhase, CoverWhy, Expected, InCover, Knowledge};
pub use ballistics::{
    Medium, WATER_DENSITY_KG_M3, WATER_RICOCHET_DEG, WATER_RICOCHET_TURN, WATER_SPENT_MPS,
    WATER_TUMBLE_DRAG,
};
pub use behaviour::{
    Brain, BrainState, DOINGS, Doing, GRAPH_ID as BEHAVIOUR_GRAPH_ID, GraphRun, Graphs,
    HASH_MARK_GRAPHS, Rhythm,
};
pub use bleed::{Blood, TICKS_PER_MINUTE, WoundState};
pub use breaking::{Broken, Piece, Planned, break_entity, plan, shares_out, volume_of};
pub use carry::Reload;
pub use clips::{
    ClipEnd, ClipError, ClipLayer, ClipPhase, ClipPlay, ClipPlaying, DEFAULT_BLEND_S, MAX_BLEND_S,
    MAX_CLIP_DURATION_S, MAX_CLIP_NAME_CHARS,
};
pub use clock::{TICKS_PER_DAY, TICKS_PER_HOUR};
pub use combat::{Fired, Magazine, Projectile, Streak};
pub use compaction::{
    Compaction, CompactionWork, HASH_MARK_COMPACTION,
    WRITE_EVERY_TICKS as COMPACTION_WRITE_EVERY_TICKS,
};
pub use derived::{copied_elements, sim_copies};
pub use dive::{
    BREATH_RECOVER_S, DIVE_BUOYANCY_MPS, DIVE_SPEED_MPS, DROWN_DAMAGE_PER_S, DROWNED_FLOAT_DEPTH_M,
    Diving,
};
pub use doors::{DoorState, door_stands_open, doors_standing_open, world_with_doors_standing};
pub use drag::{DRAG_HANDS_AHEAD_M, Dragging};
pub use drive::{
    DRIVE_ARRIVE_M, DRIVE_GIVE_UP_S, DRIVE_SPEED_DEFAULT_MPS, DRIVE_SPEED_MAX_MPS, DriveOrder,
};
pub use events::{Again, Cause, Event, EventKind, ItemPlace, VehicleOutcome};
pub use falls::{
    FALL_DAMAGE_PER_MPS, FALL_DOWN_MPS, FALL_FATAL_MPS, FALL_SAFE_MPS, WATER_FATAL_ENTRY_MPS,
    WATER_SAFE_ENTRY_MPS,
};
pub use felling::{
    BASE_CLEARANCE_M, FelledTrunk, Trunk, Trunkless, fell, felled_event, lean_deg, stump_height_m,
    stump_top, trunk_of,
};
pub use held_back::{
    Chain, HASH_MARK_CHAIN, HELD_MIN_SPEED_MPS, HELD_SHARE, HELD_TOUCH_M, HeldBack,
    MAX_CHAIN_BLOCKERS, SIDESTEP_M, Stall, after_ticks,
};
pub use incapacity::{DeathCause, Downed};
/// What it costs the body, in health points, when the blood comes back to a limb that was
/// `without_blood` whole ticks without it ([`ischaemia`] docs, *Reperfusion*): the closed form
/// of the zone's `reperfusion` block, for a picture, a check or a pack's own rule.
pub use ischaemia::release_damage;
pub use kit::{Kit, KitReload, KitState, KitSwitch, is_kit};
pub use loose::{
    HASH_MARK_LOOSE_ITEMS, LooseItem, is_loose_item, item_mass_kg, loose_item_passed_over,
};
pub use lower::{DownBy, WeaponDown};
pub use mounts::{HASH_MARK_MOUNTS, MountAim, MountAt, MountState};
pub use parts::{LABEL_THROW, LOOSE_BIT, Loose, PartClip};
pub use patrol::{Noise, Patrol, PatrolMode};
pub use physics::{
    Actuator, AntiRollSpec, Cast, CharacterCapsule, Drive, DrivetrainSpec, Dynamic, Frames, Groups,
    Impulse, JointSpec, JointState, Kind, Link, Material, PEDAL_STOP_MPS, Pose, Probe, Shape,
    Strike, Touch, VehicleInput, VehicleSpec, VehicleState, Velocity, WheelSpec, WheelState, meet,
    on_layers, pedals,
};
pub use queries::{Contact, Met, QueryHit, no_layer, query_groups};
pub use runoff::{
    HASH_MARK_RUNOFF, HASH_MARK_SHEET, Ledger, RAIN_VISITS_PER_STEP, RELIEF_STEPS, RUNOFF_STEP_DT,
    RUNOFF_STEP_TICKS, Runoff, RunoffError, RunoffRead, RunoffView, RunoffViewCell, SheetView,
    Work, relief_m, sheet_dry_looks,
};
pub use ruts::{HASH_MARK_RUTS, RutRead, Ruts};
pub use seats::{
    BodyPlace, EXIT_DROP_MAX_M, EXIT_SEARCH_MAX_M, HASH_MARK_SEATS, SEATED_CAPSULE_MAX_HEIGHTS,
    SEATED_CAPSULE_OVER_EYE_M, SLUMPED_CHEST_SHARE, SLUMPED_HEAD_DROP_M, SeatPlace, SeatPose,
    SeatedBody, SeatedPlace,
};
pub use soil::{Settled, settle as settle_soil, settle_keeping_off as settle_soil_keeping_off};
pub use sound::{Arrival, Audible, DistanceBand, SoundKind, SoundSource};
pub use stance::{Posture, Stance};
pub use steer::Steer;
pub use still::static_bytes_hashed;
pub use sway::{LABEL_SWAY, offset_mrad as sway_offset_mrad};
pub use tasks::TaskMind;
pub use teams::{
    CONTACT_LOST_S, LINE_SIDE_SHARE, Overwatch, WAIT_FOR_M, WAIT_MAX_S, WAIT_UNTIL_M,
    WEDGE_BACK_SHARE, WEDGE_SIDE_SHARE, WaitingFor, offsets,
};
pub use throw::{
    ARC_MAX_POINTS, ARC_STEP_M, CHARGE_MAX_TICKS, Carry, HOLD_AHEAD_M, HOLD_BELOW_EYE_M,
    HOLD_LOWEST_M, Held, LET_GO_AHEAD_M, THROW_PITCH_MAX_DEG, Thrown, arc, charge_after,
    charge_ticks, direction, hand_point,
};
pub use tools::{
    FallKind, SIDES, SoilFall, TOOL_BODY_DUMP_TICKS, TOOL_CUT_CLEARANCE_M, TOOL_DUMP_GAP_M,
    TOOL_DUMP_STRIP_M, TOOL_DUMP_TICKS, TOOL_HEAP_SKIRT_M, TOOL_SPILL_TICKS, ToolRead,
};
pub use treat::{
    DropReason, HEAVY_BLEED_DOWN_MIN, InterruptReason, MAX_TREAT_S, Treat, TreatKind, TreatPhase,
    TreatSite, Treating,
};
pub use vault::{Vault, VaultKind};
pub use vegetation::PlantSpecies;
pub use vehicle_damage::{
    ARMOUR_DEFLECT_MRAD_PER_MM, FLAT_DRAG_SHARE, FLAT_GRIP_SHARE, FLAT_RADIUS_SHARE,
    OPENING_IN_WALL_M, ZoneCard, ZoneRead,
};
pub use walk::{LinkStart, MAX_WALK_CORNERS, MAX_WALK_REASON_CHARS, Stretch, Walk};
pub use water::{
    FLOW_DRAG_PER_S, SPLASH_MIN_MPS, WADE_FLOW_SHARE, WADE_FREE_DEPTH_M, WADE_MAX_DEPTH_M,
    WADE_SLOWEST_SHARE, refused, wade_flow_share, wade_share,
};
pub use weapon::{Breath, Kick, Settings};
pub use weapons::{Carried, SlotAsk, Switch, Switching};
pub use wear::{MAX_PLATE_SPOTS, WornPlate, WornPlates};
pub use zones::{BodySpot, Spot};

use climb::Climb;
use motion::{State, Stepped, Surroundings, clamp_to_disc};
pub use zones::Limbs;

thread_local! {
    /// How many times [`Sim::sees`] was asked on this thread ([`sees_asked`]).
    static SEES_ASKED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times a host asked whether one character sees another ([`Sim::sees`]) on this
/// thread since it started: a measure for tests that assert an answer costs in proportion to
/// what was asked for and not to the square of the characters (AGENTS.md rule 18). The
/// simulation's own perception in a tick is not counted. It never affects a world and is not
/// part of any state.
pub fn sees_asked() -> u64 {
    SEES_ASKED.with(std::cell::Cell::get)
}

/// Whether `entity` is a solid the physics gives a fixed collider: a `shape` with `solid`, or
/// a `model` with collider boxes (once the host handed its parts over). Not a character, and
/// not a body (its collider moves with it: [`Sim::is_body`]).
pub fn is_solid(world: &World, entity: &Entity) -> bool {
    colliders::fixed(world, entity, None).is_some()
}

/// Whether the collisions of the character `character` pass over the entity `id` of `world`:
/// whether it is no obstacle to the character's walk, the one rule for the walk itself
/// ([`Sim::step`]) and for a host that asks on the character's behalf (the ground under its
/// feet, a held weapon's ray), so the two cannot disagree. Passed over: the character itself,
/// another character (characters do not collide with each other), anything that is no
/// collider at all (a `shape` that is not solid, a `nav_link`, a trigger, a zone, a model
/// without boxes), a loose item light enough to be passed over
/// ([`loose_item_passed_over`], by its mass and the world's `physics.loose_items`), a body
/// whose `collision` component and the character's do not let each other through
/// ([`physics::meet`], by the `layers` of the world), and an entity that is not in the world.
/// Met: a fixed solid, whatever its layer (the walk's circle stops at it whatever the
/// capsule's pairs), a heavier loose item, and a body on a layer they share. `character` not
/// being in the world passes over everything.
pub fn collisions_pass_over(
    world: &World,
    layers: &LayerTable,
    character: EntityId,
    id: EntityId,
) -> bool {
    let Some(me) = world.entity(character) else {
        return true;
    };
    let Some(other) = world.entity(id) else {
        return true;
    };
    if other.character().is_some() {
        return true;
    }
    if other.body().is_none() {
        return !is_solid(world, other);
    }
    // A loose item light enough to be passed over is no obstacle, whatever the layers say
    // (`loose` docs); its body is kept from the capsules too.
    if loose_item_passed_over(world, other) {
        return true;
    }
    !physics::meet(
        groups_of_masks(layers.masks(me.collision())),
        groups_of_masks(layers.masks(other.collision())),
    )
}

/// The collision layers of one collider from the table's masks.
fn groups_of_masks(masks: LayerMasks) -> Groups {
    Groups {
        on: masks.on,
        with: masks.with,
    }
}

/// Simulation ticks per second.
pub const TICK_HZ: u32 = 60;
/// Seconds per tick.
pub const DT: f64 = 1.0 / 60.0;
/// Downward acceleration in m/s2.
pub const GRAVITY_MPS2: f64 = 9.81;
/// Most ticks one call to [`Sim::step`] advances (ten minutes); more is clamped.
pub const MAX_STEP_TICKS: u32 = 36_000;
/// Highest rise, metres, a character steps up (or follows down) without jumping or falling.
pub const STEP_HEIGHT_M: f64 = 0.35;
/// Most rounds of pushing a character out of solid shapes per tick.
pub const MAX_PUSH_ITERATIONS: u32 = 4;
/// Without any ground within reach beneath it, a character falls until here and is put to
/// rest, metres: beyond the edge of a terrain, without one, or under it for a body that fell
/// past the ground (a terrain that lies lower than this has its floor 1,000 m under its
/// ground, `floor_of_the_world`).
pub const FALL_FLOOR_M: f64 = -1000.0;
/// Most events kept until [`Sim::take_events`], with the sounds on their way to an ear; later
/// ones are dropped and counted ([`Sim::dropped_events`]).
pub const MAX_PENDING_EVENTS: usize = 100_000;

/// Substeps of a projectile's flight per tick: a shot at 900 m/s moves at most about 2 m per
/// substep.
pub const PROJECTILE_SUBSTEPS: u32 = 8;
/// Steepest aim of an input's `pitch_deg`, up or down, degrees.
pub const MAX_PITCH_DEG: f64 = 89.0;
/// Steepest aim of [`Sim::fire`], up or down, degrees (straight up is allowed).
pub const MAX_FIRE_PITCH_DEG: f64 = 90.0;
/// Share of its launcher's cone of dispersion that a character's shots disperse while its
/// input holds `aiming` (aiming down the sights): hip fire is four times as wide. A stated
/// number, the same for every launcher until a pack has a reason to make it data.
pub const AIM_DISPERSION_SHARE: f64 = 0.25;

/// Marks the projectiles, launchers, health, behaviours and aim in the state hash.
const HASH_MARK_COMBAT: u64 = 0xC0BA_7C0B_A7C0_BA7C;
/// The mark of the held parts of launchers in the state hash (`gamecraft_sim::parts`).
const HASH_MARK_HELD_PARTS: u64 = 0xDE2D_AEDD_4E2D_A37D;
const HASH_MARK_SWITCH_PARTS: u64 = 0x5A17_C4A2_7155_0E01;
/// Marks the zone memberships in the state hash.
const HASH_MARK_INSIDE: u64 = 0x5A0E_5A0E_5A0E_5A0E;
/// Marks the held interactions in the state hash.
const HASH_MARK_HELD: u64 = 0x1A7E_1A7E_1A7E_1A7E;
/// Marks the held facings in the state hash.
const HASH_MARK_FACE: u64 = 0xFACE_FACE_FACE_FACE;
/// Marks the seat buttons held at the end of a tick in the state hash (only while any is).
const HASH_MARK_SEAT_BUTTONS: u64 = 0x5EA7_5EA7_0000_0005;
/// Marks the timers that were started in the state hash.
const HASH_MARK_TIMERS: u64 = 0x7135_7135_7135_7135;
/// Marks the stance, the lean and the free look of characters that are not at the default
/// posture in the state hash.
const HASH_MARK_STANCE: u64 = 0x57A6_CE5E_57A6_CE5E;
/// Marks the inputs holding `aiming` in the state hash.
const HASH_MARK_AIMING: u64 = 0xA161_6169_6D69_6E67;
/// Marks how far each character has gone since its last step in the state hash (a world with
/// `sound` settings only).
const HASH_MARK_SOUND: u64 = 0x50A1_5D5E_90A7_5E17;
/// Marks the flybys rounds raised for characters in the state hash (a world with `sound`
/// settings, where a round passed near a character, only).
const HASH_MARK_FLYBY: u64 = 0xF1B7_6B07_F1B7_6B07;
/// Marks the vaults in progress in the state hash.
const HASH_MARK_VAULT: u64 = 0x7A17_007A_17C0_7A17;
/// Marks the bodies in the hands of characters in the state hash: written only while anybody
/// holds one.
const HASH_MARK_HOLDING: u64 = 0x401D_401D_5E1D_5E1D;
/// The ladders being climbed: written only while somebody climbs.
const HASH_MARK_CLIMB: u64 = 0xC11B_0C11_B0C1_1B0C;

/// What the state hash writes before the characters that swim, and whether each does
/// ([`Sim::hash_swim`]): only while the document has a `swim` block, so every world without
/// one keeps its hash.
const HASH_MARK_SWIM: u64 = 0x5D1B_5D1B_5A1B_5A1B;
/// What the state hash writes before the characters that are falling under the surface of
/// deep water, with the speed each entered it at ([`Sim::hash_water_entries`]): only while
/// anybody is, so every world where nobody falls into water keeps its hash.
const HASH_MARK_WATER_ENTRY: u64 = 0xFA11_1A7E_5E17_0A7A;
/// Marks the pace of characters whose input is not at the default pace in the state hash.
const HASH_MARK_PACE: u64 = 0x9ACE_9ACE_9ACE_9ACE;
/// Most elevations of a zero kept at once ([`Sim::zero_elevation_deg`]), one per distinct
/// round, sight height and zero range: a script that keeps changing a zero by hand solves
/// instead of growing this without end.
pub const ZERO_CACHE_MAX_ENTRIES: usize = 256;
/// Marks the surfaces that turned the projectiles in flight in the state hash.
const HASH_MARK_AMMO: u64 = 0xA110_A110_A110_9A11;
const HASH_MARK_TURNS: u64 = 0x7A59_5A5E_7A59_5A5E;
/// Marks the limbs of characters that a round wounded in the state hash.
const HASH_MARK_LIMBS: u64 = 0x11B5_11B5_11B5_11B5;
/// Marks the broken bones of characters in the state hash.
const HASH_MARK_FRACTURE: u64 = 0xB20C_3E5E_B20C_3E5E;
/// Marks the depth the rounds in flight have left in tissue in the state hash.
const HASH_MARK_TISSUE: u64 = 0x7155_0E00_7155_0E00;
/// Marks the rounds in flight that broke up in a body in the state hash.
const HASH_MARK_BROKEN: u64 = 0xB406_3E47_B406_3E47;
/// Marks the incapacitations a wound's clock still counts down to in the state hash.
const HASH_MARK_PENDING_DOWN: u64 = 0xDA7A_CC10_5C0C_DA7A;
/// Marks the characters that bleed in the state hash.
const HASH_MARK_BLEED: u64 = 0xB1EE_D5B1_EED5_B1EE;
/// Marks the tourniquets and the treatments in progress in the state hash.
const HASH_MARK_TREAT: u64 = 0x70EA_770E_A77E_47EA;
/// Marks the dressings on wounds and the splints on limbs in the state hash (only while any
/// is, so every world without them hashes as it did).
const HASH_MARK_DRESSED: u64 = 0xD8E5_5ED0_5B17_5B17;
/// The mark of the ticks limbs were without blood under a tourniquet, and of the limbs lost
/// to that ([`Sim::hash_ischaemia`]), written only while any limb remembers: ischaemia,
/// `15CA`.
const HASH_MARK_ISCHAEMIA: u64 = 0x15CA_E51A_15CA_E51A;
/// Marks the actions a pack declares that are on for a character in the state hash (only
/// while any is, so every world without them hashes as it did).
const HASH_MARK_ACTIONS: u64 = 0xAC70_1A5A_C70A_1C75;
/// Marks the damage of the plates that wear in the state hash (only while any plate took
/// anything, so every world without plate wear hashes as it did).
const HASH_MARK_WEAR: u64 = 0x9BEA_7200_9BEA_7200;
/// Marks the settings of the launchers whose fire mode or zero an action set, and their
/// triggers, in the state hash (only where any is kept).
const HASH_MARK_SETTINGS: u64 = 0x5E77_1156_5E77_1156;
/// Marks the breath held by characters and their recovery in the state hash (only while any
/// is).
const HASH_MARK_BREATH: u64 = 0xB8EA_7B8E_A7B8_EA70;
/// Marks the kick the shots of a launcher with recoil gave its shooter's aim in the state
/// hash (only while any is kicked).
const HASH_MARK_KICK: u64 = 0x71C4_71C4_71C4_0001;
/// Marks the trigger rhythm of the behaviours that select their fire mode in the state hash
/// (only while any keeps one).
const HASH_MARK_RHYTHM: u64 = 0x7D17_4C0C_7D17_0001;
/// Marks how much of a run's extra sway the characters still carry in the state hash (only
/// while anybody does).
const HASH_MARK_WIND: u64 = 0x7A11_41A7_7A11_0001;
/// How fast a character may still move over the ground with its weapon rested
/// ([`Sim::rested`]), metres per second: a body that settles, not one that crawls.
pub const REST_SPEED_MPS: f64 = 0.05;
/// Marks how much of its walk each character sways by in the state hash (only while anybody
/// whose `sway` block says `moving` does).
const HASH_MARK_WALK_SHARES: u64 = 0x57A1_41D3_57A1_0001;
/// Marks the lamps the simulation switched, against the document's word, in the state hash
/// (only while any is).
const HASH_MARK_LAMPS: u64 = 0x1A3D_1A3D_C0FF_EE01;
/// Marks, per body, the ticks a character with a jump grace has been off the ground (only
/// while it is not 0, so every other world hashes as before the grace existed).
const HASH_MARK_OFF_GROUND: u64 = 0x0FF_6200_0DDE_6201;

/// The grace's count of a character's body, written only while it counts (off the ground,
/// a character with a grace): so every other world hashes as before the grace existed.
fn write_off_ground(hasher: &mut StateHasher, body: &Body) {
    if body.off_ground_ticks != 0 {
        hasher.write_u64(HASH_MARK_OFF_GROUND);
        hasher.write_u64(u64::from(body.off_ground_ticks));
    }
}
/// Marks the slot in the hands of the characters that carry `weapons` (only where it is not
/// the document's or a switch runs), the switches under way and what each slot keeps, in the
/// state hash (only while any is).
const HASH_MARK_WEAPONS: u64 = 0x5E0A_F015_5107_5E01;

/// Where a timer's countdown stands ([`Sim::start_timer`], [`Sim::stop_timer`]). Not in the
/// document: a stopped simulation keeps none of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerRun {
    /// Counts down, and elapses when the simulation reaches the tick `ends_tick`.
    Running {
        /// The tick the timer's event happens in.
        ends_tick: u64,
    },
    /// Ran down to zero; its event happened. It stays so until it is started or stopped again.
    Elapsed,
}
/// Marks the routes handed to the behaviours in the state hash.
const HASH_MARK_WALK: u64 = 0x7A1C_07A1_C07A_1C07;
/// Marks the ways towards what moves handed to the behaviours in the state hash.
const HASH_MARK_STEER: u64 = 0x57EE_7057_EE70_57EE;
/// The links on routes and ways ([`walk::LinkStart`]) and the crossings in progress: written
/// only for a world where a route has any, so every other world hashes as it did.
const HASH_MARK_LINKS: u64 = 0x11A6_11A6_11A6_ED11;
/// Marks whose sound each was, of the sounds a character heard since it last decided, in the
/// state hash: written only for a listener that decides by it ([`Sim::listens_for_a_source`]),
/// so every other world hashes as it did.
const HASH_MARK_HEARD_FROM: u64 = 0x4EA2_DF20_4EA2_DF20;
/// Marks the rigid bodies in the state hash.
const HASH_MARK_RIGIDS: u64 = 0xB0D1_B0D1_B0D1_B0D1;
/// Marks the inputs of the vehicles in the state hash, written only where a vehicle was
/// given one, so every other world hashes as it did.
const HASH_MARK_VEHICLES: u64 = 0xFE11_1C1E_FE11_1C1E;
/// The mark of the pedals and the buttons a vehicle's input gained with step 3.
const HASH_MARK_VEHICLE_PEDALS: u64 = 0xFE11_1C1E_0000_0003;
/// The mark of what the hit zones of the vehicles keep (vehicle damage), written only while
/// any zone is hurt or any tank is not full, so every world without a hurt vehicle hashes as
/// it did before.
const HASH_MARK_VEHICLE_DAMAGE: u64 = 0xFE11_1C1E_0DA4_A6E0;
/// The mark of the vehicles on their parking brake, written only while any is, so every world
/// where none is hashes as it did before.
const HASH_MARK_PARKING_BRAKE: u64 = 0xFE11_1C1E_5A2D_B2A7;
/// Marks the time of the clock in the state hash, written only where the clock runs.
const HASH_MARK_CLOCK: u64 = 0xC10C_C10C_C10C_C10C;
/// Marks the wetness of the ground in the state hash, written only while it differs from the
/// rain.
const HASH_MARK_WETNESS: u64 = 0x8EE7_8EE7_01D5_01D5;
/// The mark of the bodies at the floor of the world, written only while any is, so every
/// world where nothing fell off hashes as before.
const HASH_MARK_AT_THE_FLOOR: u64 = 0xF100_F100_5A0F_5A0F;
/// How far under a terrain's lowest point a body that sank under the terrain (it is above it
/// in x and z) stops: the floor of the world is 1,000 m under the sea, and a terrain may lie
/// lower than that, so a bound of its own, well under anything a level builds.
const FLOOR_UNDER_TERRAIN_M: f64 = 1000.0;

/// The floor of the world under `at`, a function of the ground as it is now (nothing of it is
/// remembered, so a tool that digs and a ground command that digs give the same answer, and
/// no hot path reads the whole field): the ground is the terrain's height at the point
/// nearest to `at` in x and z, clamped into its square, one sample; `FALL_FLOOR_M` without a
/// terrain. That ground above `FALL_FLOOR_M`: the floor is `FALL_FLOOR_M`, as in every
/// ordinary world and as for a character. Else it is the ground less
/// [`FLOOR_UNDER_TERRAIN_M`]: a terrain may lie anywhere down to 1,000,000 m, and a crate
/// that sank under one it is above in x and z fell for ever before. Asked only for a body at
/// or under `FALL_FLOOR_M` ([`Sim::floor_under`], [`motion::Surroundings::at_the_floor`]):
/// nothing is read in an ordinary world.
pub(crate) fn floor_of_the_world(heights: Option<&HeightField>, at: [f64; 3]) -> f64 {
    let Some(field) = heights else {
        return FALL_FLOOR_M;
    };
    let [x0, z0] = field.min();
    let [x1, z1] = field.max();
    let (x, z) = (at[0].clamp(x0, x1), at[2].clamp(z0, z1));
    let Some(ground) = field.height_at(x, z) else {
        return FALL_FLOOR_M;
    };
    if ground > FALL_FLOOR_M {
        FALL_FLOOR_M
    } else {
        ground - FLOOR_UNDER_TERRAIN_M
    }
}

/// An angle of a rigid body, degrees, below this is written into its entity as 0: the solver
/// leaves a body resting on a face with a pitch or a roll of about a millionth of a degree
/// (a micron over a metre), which is no tilt and would only dirty the document. The state
/// hash takes the physics' own quaternion.
pub const ANGLE_NOISE_DEG: f64 = 1.0e-4;

/// Most problem sentences a simulation keeps ([`Sim::problems`]); later ones are counted
/// ([`Sim::problems_dropped`]).
pub const MAX_PROBLEMS: usize = 100;

/// A rigid body of the running world as [`Sim::rigid_bodies`] lists it: where its entity is
/// (its pose of the last tick or command), how fast it moves and whether it sleeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Rigid {
    /// The entity.
    pub id: EntityId,
    /// Where its base is, metres.
    pub position: [f64; 3],
    /// How it is turned.
    pub orientation: Orientation,
    /// Metres per second, on the world axes.
    pub velocity_mps: [f64; 3],
    /// Degrees per second, on the world axes.
    pub angular_velocity_dps: [f64; 3],
    /// At rest, and not stepped until something touches it.
    pub sleeping: bool,
    /// What it weighs, kilograms: its own mass and that of every collider mounted on it (the
    /// colliders of its model's attachments that declare one and a `mass_kg`), as the
    /// physics holds it.
    pub mass_kg: f64,
    /// Where its centre of mass is, metres on the world axes: the body's own and what the
    /// mounted colliders weigh make it, so a heavy rack on top lifts it.
    pub centre_of_mass: [f64; 3],
}

/// What a character keeps facing, turned towards at the start of every tick (see the crate
/// docs, *Facing*).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Face {
    /// A point of the ground plane, `[x, z]`.
    Point([f64; 2]),
    /// An entity's aim point ([`aim::aim_point`]: a character's chest).
    Entity {
        /// The entity.
        id: EntityId,
        /// Also aim the pitch at it, when the character has a launcher.
        pitch: bool,
    },
}

/// What a character is asked to do, until the record is replaced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Input {
    /// -1 (back) to 1 (forward), along the facing.
    pub forward: f64,
    /// -1 (left) to 1 (right), across the facing.
    pub right: f64,
    /// The facing: becomes the entity's `rotation_y_deg` (0 faces north, -Z; counter-clockwise
    /// seen from above).
    pub yaw_deg: f64,
    /// Run instead of walk.
    pub run: bool,
    /// Held: a jump starts on every tick the character stands on the ground.
    pub jump: bool,
    /// Held: an interaction happens once, on the tick it goes from false to true.
    pub interact: bool,
    /// Where the character aims, degrees up from level, -89 to 89 (clamped). It does not turn
    /// the body.
    pub pitch_deg: f64,
    /// Held: the character's launcher fires every `rate_s` (while it has shots).
    pub fire: bool,
    /// Held: the character aims down its sights. Its launcher's shots then disperse over
    /// [`AIM_DISPERSION_SHARE`] of the cone its posture and motion leave. It does not turn the
    /// body, and it is not part of the state hash while false.
    pub aiming: bool,
    /// Held: what the character keeps turning towards, every tick; `None` keeps `yaw_deg`.
    pub face: Option<Face>,
    /// The stance the body goes to (`stand`, `crouch`, `prone`), at `stance_height` within
    /// it. Default standing tall.
    pub stance: Stance,
    /// The height asked for within `stance`: 0 its lowest notch, 1 its highest, linear in
    /// between ([`stance`] docs). Default 1. [`Input::stance_adjust`] moves it a notch a tick.
    pub stance_height: f64,
    /// -1 (one notch lower), 0 or 1 (one notch higher): every tick it is set, the notch asked
    /// for moves one step along the ladder, as far as it goes. Default 0.
    pub stance_adjust: i8,
    /// The lean the character keeps, -1 (left) to 1 (right) (clamped). Default 0.
    pub lean: f64,
    /// -1 (on to the left), 0 or 1 (on to the right): held, the character leans on from
    /// `lean` towards that side at -1 or 1; let go and it returns to `lean`. Default 0.
    pub lean_adjust: i8,
    /// Where the head looks apart from the body's facing, degrees counter-clockwise from it
    /// (negative turns the head to the right), within the stance's limit (clamped): 100
    /// standing or crouched, 60 prone. The eye and what the character sees follow; the body,
    /// the feet and the muzzle do not. Default 0.
    pub head_yaw_deg: f64,
    /// Where the head looks, degrees up from level, -89 to 89 (clamped). Default 0.
    pub head_pitch_deg: f64,
    /// A press: the character vaults over or climbs onto the obstacle along its facing
    /// ([`vault`] docs). True for the tick it is tried, whether or not a vault started: it is
    /// cleared then, so a press held on does nothing more until it is true again. Default
    /// false; a world that never presses keeps its hash.
    pub vault: bool,
    /// The walking pace: a share of the character's walking speed, from [`pace::SLOWEST`]
    /// (a quarter) to 1, the whole walk. It multiplies what the posture leaves of the walking
    /// speed ([`stance`] docs), so a prone character crawls slower at a lower pace too; `run`
    /// overrides it while the character may run. Default 1.
    pub pace: f64,
    /// -1 (a step slower), 0 or 1 (a step faster): every tick it is set, [`Input::pace`]
    /// moves one step of the ladder ([`pace::STEPS`]) from the step nearest to it, as far as
    /// the ends. Default 0.
    pub pace_adjust: i8,
    /// A press: the character's launcher steps to its next fire mode
    /// (`docs/design/ballistics.md`, *Fire modes and zeroes*). True for the tick it is tried
    /// and cleared then, whether or not the launcher has modes; a launcher without them keeps
    /// firing as it did. Not part of the state hash: what it set is. Default false.
    pub fire_mode: bool,
    /// -1 (one setting nearer), 0 or 1 (one setting further): every tick it is set, the zero
    /// of the character's launcher moves one setting along the list it declares
    /// (`zeros_m`), as far as its ends; nothing without a list. Default 0.
    pub zero_adjust: i8,
    /// Held: the character holds its breath while it aims ([`weapon::BREATH_LIMIT_S`]): its
    /// shots steady, then sway worse until its breath is back ([`weapon`] docs). Default
    /// false.
    pub hold_breath: bool,
    /// A press: the character switches the `light` it carries on or off
    /// (`docs/design/controls.md`, *The flashlight*). True for the tick it is tried and
    /// cleared then, whether or not it carries one. Default false.
    pub flashlight: bool,
    /// The actions a pack declares that are on ([`actions`] docs): a button that is on is 1,
    /// a held axis its value, a relative axis its change over the tick; one that is off is
    /// absent. The whole set is the record's and holds until replaced. Empty by default, and
    /// part of the state hash only while any is on for any character.
    pub actions: actions::On,
    /// A press: the character switches the weapon it carries to another slot
    /// (`weapons` docs): the next or the previous one, around to the first, or one by its
    /// name or its index. True for the tick it is tried and cleared then, a switch or none;
    /// a character with a plain `launcher` has nothing to switch. An input naming a slot the
    /// character does not carry is refused when it is stored. Never part of the state hash:
    /// the slot in the hands and the switch under way are ([`Sim::carried`]). Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<Switch>,
    /// A press, for a character whose container has weapon slots ([`kit`] docs): the weapon
    /// slot with this key (1 to 8) is drawn, the one in the hands put away. An empty slot, the
    /// slot in the hands and the one being drawn do nothing. Spent in the tick that takes it
    /// and never part of the state hash. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon_slot: Option<u8>,
    /// A press, as `weapon_slot`: the next non-empty weapon slot by key, around to the first.
    /// Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub weapon_switch: bool,
    /// A press, as `weapon_slot`: the weapon slot held before the last switch. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub weapon_previous: bool,
    /// A press, for a character with a fed weapon in its hands ([`kit`] docs): a reload from
    /// the slots its container's `reload_from` names, when one has a fuller magazine than the
    /// well's. Spent in the tick that takes it. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub reload: bool,
    /// A press: the weapon in the character's hands is lowered against its chest or, lowered,
    /// comes up again over its `raise_s` (a toggle, [`lower`] docs); while it is down, or down
    /// because the character runs, nothing fires until it is up and a shot asked for meanwhile
    /// fires once it is. True for the tick it is tried and cleared then, whether or not the
    /// character has a weapon; the ticks that follow do not ask it again. What it set is part
    /// of the state hash, only while a weapon is down. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub raise_held: bool,
    /// Of a character seated in a driver's seat of a vehicle ([`seats`]): the share of the
    /// vehicle's engine force, -1 (reverse) to 1, as the vehicle's own input
    /// ([`physics::VehicleInput`]). Refused for a character in no driver's seat; it holds
    /// until replaced and goes when the character leaves the seat. Default 0; part of the
    /// state hash only while the character is seated.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub throttle: f64,
    /// Of a seated driver: the share of the steering wheels' lock, -1 (right) to 1 (left).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub steer: f64,
    /// Of a seated driver: the share of the brakes' force, 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub brake: f64,
    /// Of a seated driver: the handbrake, 0 to 1, as the vehicle's own input
    /// ([`physics::VehicleInput`]) has it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub handbrake: f64,
    /// Of a seated driver: the clutch pedal, 0 to 1.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clutch: f64,
    /// Of a seated driver: the gear up button; it shifts once, when it turns true.
    #[serde(default, skip_serializing_if = "is_off")]
    pub gear_up: bool,
    /// Of a seated driver: the gear down button, to neutral and to reverse.
    #[serde(default, skip_serializing_if = "is_off")]
    pub gear_down: bool,
    /// Of a seated driver: the differential lock button, a toggle on the press.
    #[serde(default, skip_serializing_if = "is_off")]
    pub diff_lock: bool,
    /// Of a character seated in a vehicle: the button that moves it to the next seat of the
    /// vehicle, once, when it turns true ([`seats`], *Changing seats*).
    #[serde(default, skip_serializing_if = "is_off")]
    pub seat_next: bool,
    /// Of a character seated in a vehicle: the button that moves it to the previous seat,
    /// once, when it turns true.
    #[serde(default, skip_serializing_if = "is_off")]
    pub seat_previous: bool,
    /// A press: the character takes hold of the nearest character that is down within its
    /// reach and in front of it, to drag it, or lets go of the one it holds
    /// ([`drag`] docs; a character whose `character` has a `drag` block). True for the tick it
    /// is tried and cleared then, whether or not anything was taken; the ticks that follow do
    /// not ask it again. Written only when it is true, never part of the state hash (what it
    /// set is: the drag itself). Default false; a world that never presses keeps its hash.
    #[serde(default, skip_serializing_if = "is_off")]
    pub grab: bool,
}

impl Input {
    /// The three buttons of a driver as they stand: gear up, gear down, the differential
    /// lock.
    pub fn buttons(&self) -> [bool; 3] {
        [self.gear_up, self.gear_down, self.diff_lock]
    }
}

impl Input {
    /// Whether no control of the record is on: nothing pressed, held or moved. Where the
    /// character looks is not a control (`yaw_deg`, `pitch_deg`, `head_yaw_deg`,
    /// `head_pitch_deg`), nor are the levels it keeps (`stance`, `stance_height`, `pace`).
    /// An idle record is not a move for a turn-based world: a button let go gives no tick
    /// (`docs/design/turns.md`). A command that leaves such a record is none either.
    ///
    /// Whether two records have the same controls on: where they look and the levels they keep
    /// ([`Input::is_idle`]'s exceptions) are left out of the comparison, so a look that
    /// changes while a button is held is no new move.
    pub fn same_controls(&self, other: &Input) -> bool {
        let mut a = self.clone();
        let mut b = other.clone();
        for record in [&mut a, &mut b] {
            record.yaw_deg = 0.0;
            record.pitch_deg = 0.0;
            record.head_yaw_deg = 0.0;
            record.head_pitch_deg = 0.0;
        }
        a == b
    }

    /// This record with every control let go, as a player who presses nothing asks: the
    /// buttons off, the axes at rest, the presses spent, and a held `face` let go (it keeps
    /// `yaw_deg`). Where the character looks and the levels it keeps stay (`is_idle`'s
    /// exceptions): it stands as it stood, facing where it faced. A record that is idle
    /// already, or differs from one only in where it looks, is its own released record.
    pub fn released(&self) -> Input {
        Input {
            forward: 0.0,
            right: 0.0,
            run: false,
            jump: false,
            interact: false,
            fire: false,
            aiming: false,
            face: None,
            stance_adjust: 0,
            lean: 0.0,
            lean_adjust: 0,
            vault: false,
            pace_adjust: 0,
            fire_mode: false,
            zero_adjust: 0,
            hold_breath: false,
            flashlight: false,
            actions: actions::On::default(),
            weapon: None,
            weapon_slot: None,
            weapon_switch: false,
            weapon_previous: false,
            reload: false,
            raise_held: false,
            throttle: 0.0,
            steer: 0.0,
            brake: 0.0,
            handbrake: 0.0,
            clutch: 0.0,
            gear_up: false,
            gear_down: false,
            diff_lock: false,
            seat_next: false,
            seat_previous: false,
            grab: false,
            ..self.clone()
        }
    }

    pub fn is_idle(&self) -> bool {
        self.forward == 0.0
            && self.right == 0.0
            && !self.run
            && !self.jump
            && !self.interact
            && !self.fire
            && !self.aiming
            && self.face.is_none()
            && self.stance_adjust == 0
            && self.lean == 0.0
            && self.lean_adjust == 0
            && !self.vault
            && self.pace_adjust == 0
            && !self.fire_mode
            && self.zero_adjust == 0
            && !self.hold_breath
            && !self.flashlight
            && self.actions.values().all(|on| *on == 0.0)
            && self.weapon.is_none()
            && self.weapon_slot.is_none()
            && !self.weapon_switch
            && !self.weapon_previous
            && !self.reload
            && !self.raise_held
            && self.throttle == 0.0
            && self.steer == 0.0
            && self.brake == 0.0
            && !self.seat_next
            && !self.seat_previous
            && !self.grab
    }
}

/// Whether a number is 0: only another is written.
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Whether a flag is off: only an on flag is written.
fn is_off(set: &bool) -> bool {
    !*set
}

/// The characters a round hit, a round went through or a fall hurt in this tick, from the
/// events of it: who treats is interrupted by it ([`treat`] docs).
fn hurt_of(hits: &[EventKind], falls: &[EventKind]) -> Vec<EntityId> {
    hits.iter().chain(falls).fold(Vec::new(), |mut hurt, kind| {
        let id = match kind {
            EventKind::Hit {
                target: Some(id), ..
            }
            | EventKind::Fall { who: id, .. } => Some(*id),
            EventKind::Penetrate { target: id, .. } => Some(*id),
            EventKind::Burst { hurt: by_it, .. } => {
                for one in by_it {
                    if !hurt.contains(&one.target) {
                        hurt.push(one.target);
                    }
                }
                None
            }
            _ => None,
        };
        if let Some(id) = id.filter(|id| !hurt.contains(id)) {
            hurt.push(id);
        }
        hurt
    })
}

/// Where the round whose events are `events` struck, for the burst it carries: what, the point
/// off its surface, and the name of the surface ([`burst::surface_of_hit`]). `None` when its
/// flight ended without a hit.
fn struck_at(
    world: &World,
    events: &[EventKind],
) -> Option<(Option<EntityId>, [f64; 3], Option<String>)> {
    events.iter().find_map(|e| match e {
        EventKind::Hit {
            target,
            point,
            normal,
            material,
            plate,
            ..
        } => {
            let surface =
                burst::surface_of_hit(world, *target, material.as_deref(), plate.as_deref());
            Some((
                *target,
                ray::along(*point, *normal, burst::OFF_SURFACE_M),
                surface.map(str::to_owned),
            ))
        }
        _ => None,
    })
}

/// The sound of a splash in `world`: a level by what went in and how fast
/// ([`sound::splash_level_db`]: `landing` is a character that landed, else a round), starting
/// where it met the surface, caused by the shooter or by the one who landed, and naming the
/// material of the water area. A landing is heard by the one who landed; a round's splash is
/// not heard by its shooter. `None` in a world without `sound` settings, or for a speed
/// nothing went in at.
fn splash_source(
    world: &World,
    who: EntityId,
    target: EntityId,
    point: [f64; 3],
    speed_mps: f64,
    landing: bool,
    tick: u64,
) -> Option<SoundSource> {
    world.sound.as_ref()?;
    Some(SoundSource {
        kind: SoundKind::Splash,
        source: who,
        point,
        level_db: sound::splash_level_db(landing, speed_mps)?,
        tick,
        // Heard with the tick's sounds, from the start of the tick.
        start_tick: tick.saturating_sub(1),
        until_tick: 0,
        round: None,
        surface: world
            .entity(target)
            .and_then(Entity::made_of)
            .map(|made_of| made_of.material.clone()),
        event: None,
        own_hears: landing,
        ai_hears: true,
    })
}

impl Default for Input {
    /// Standing still, facing north, standing tall at the top notch of the ladder (a derived
    /// default would ask for the lowest one).
    fn default() -> Input {
        Input {
            forward: 0.0,
            right: 0.0,
            yaw_deg: 0.0,
            run: false,
            jump: false,
            interact: false,
            pitch_deg: 0.0,
            fire: false,
            aiming: false,
            face: None,
            stance: Stance::Stand,
            stance_height: 1.0,
            stance_adjust: 0,
            lean: 0.0,
            lean_adjust: 0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            vault: false,
            pace: pace::DEFAULT,
            pace_adjust: 0,
            fire_mode: false,
            zero_adjust: 0,
            hold_breath: false,
            flashlight: false,
            actions: actions::On::new(),
            weapon: None,
            weapon_slot: None,
            weapon_switch: false,
            weapon_previous: false,
            reload: false,
            raise_held: false,
            throttle: 0.0,
            steer: 0.0,
            brake: 0.0,
            handbrake: 0.0,
            clutch: 0.0,
            gear_up: false,
            gear_down: false,
            diff_lock: false,
            seat_next: false,
            seat_previous: false,
            grab: false,
        }
    }
}

/// What a tick of a character's movement reads and writes: the position and the yaw of its
/// entity and its [`Body`]. A client that predicts its own character compares the server's
/// with its own and writes the server's into a copy of its simulation
/// (`docs/design/networking.md`, *Prediction and reconciliation*).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CharacterState {
    /// Where its base is, metres.
    pub position: [f64; 3],
    /// Its yaw, degrees.
    pub rotation_y_deg: f64,
    /// Its body.
    pub body: Body,
}

/// The moving state of one character that is not in the document. A new body is at rest and
/// not yet grounded: it settles on the ground in its first tick, with sound limbs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// Metres per second, world axes.
    pub velocity: [f64; 3],
    /// Standing on the ground or on a solid, or floating in deep water ([`water`], *Swimming*).
    pub grounded: bool,
    /// Whether the character is swimming: its feet are in water deeper than it wades and it
    /// floats at the surface ([`water`] docs, *Swimming*). Always false for a character
    /// without a `swim` block.
    pub swimming: bool,
    /// How upright the body is, how far it leans and where the head looks ([`stance`] docs).
    pub posture: Posture,
    /// How well its limbs still work: a round that went through a limb's zone lowers it
    /// ([`zones`] docs).
    pub limbs: Limbs,
    /// The vault in progress, from the tick a press of `vault` starts it to the tick its feet
    /// land ([`vault`] docs); `None` while the character walks, stands or falls.
    pub vaulting: Option<Vault>,
    /// The climb of a ladder in progress, from the tick the behaviour asks for it at the
    /// foot of the link to the tick the character stands at its landing ([`climb`] docs);
    /// `None` while the character walks, stands, vaults or falls.
    pub climbing: Option<Climb>,
    /// How many ticks the feet have been off the ground since they left it by walking off an
    /// edge, for the grace of a jump (`gamecraft_world::Jump`, *A platformer's jump*): counted
    /// only for a character whose `character` has a `jump` block with a grace above 0, 0 for
    /// every other and while it stands on the ground, and spent (over the grace) by a jump.
    /// Part of the state hash only while it is not 0, so every other world hashes as before.
    pub off_ground_ticks: u32,
    /// The seat of a vehicle the character sits in, while it does ([`seats`] docs); `None`
    /// while it is on foot.
    pub seated: Option<Seated>,
}

/// Where a character sits: the vehicle and the place of its seat in the vehicle's list
/// ([`seats`] docs). State of the simulation while the world plays; a run kept with
/// [`Sim::into_world`] writes it into the document, by the seat's id
/// (`gamecraft_world::SeatTaken`), and the next start seats the character there again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Seated {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The index of the seat in the vehicle's `seats`.
    pub index: usize,
}

/// The incapacitation a wound counts down to ([`zones`] docs, [`bleed`] docs): a hit left
/// enough energy in a zone with `down_after_s` to start its clock, or the character's bleeding
/// will have cost it [`bleed_down_share`](gamecraft_world::Health::bleed_down_share) of its
/// blood by then. From [`at_tick`](Self::at_tick) on the character is down, as a hit that used
/// up its health leaves it; until then it fights on as the wound left it. The earliest clock of
/// a character is the one kept ([`Sim::pending_down`]). State of the simulation, not of the
/// document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDown {
    /// The tick the character goes down in: the tick of the hit plus `down_after_s` in whole
    /// ticks, or the tick the blood loss reaches the share.
    pub at_tick: u64,
    /// The zone of the hit that started it: the `down` event names it. For a bleeding, the
    /// zone that bled most when the wound was opened; the event names the one that bled most
    /// by then.
    pub zone: String,
    /// The one whose round started it: the `down` event's `who`.
    pub shooter: EntityId,
    /// What counts down: the clock of a zone, or the character's bleeding ([`Cause`]). The
    /// `down` event says `bleed` for the second and nothing for the first, as it always did.
    pub cause: Cause,
}

impl PendingDown {
    /// The clock `clock` that the round of `shooter` started with its hit in the tick
    /// `hit_tick`: it counts `down_after_s` in whole ticks, rounded up. `None` for seconds that
    /// are not a finite number above 0 (the document refuses those; a world built in code may
    /// hold them).
    pub(crate) fn started(
        shooter: EntityId,
        clock: &zones::Clock,
        hit_tick: u64,
    ) -> Option<PendingDown> {
        let ticks = (clock.after_s / DT).ceil();
        if !(ticks.is_finite() && ticks >= 1.0 && ticks <= f64::from(u32::MAX)) {
            return None;
        }
        Some(PendingDown {
            at_tick: hit_tick.saturating_add(ticks as u64),
            zone: clock.zone.clone(),
            shooter,
            cause: Cause::Clock,
        })
    }
}

/// Why the simulation refused something. `Display` gives a sentence an agent can act on.
#[derive(Clone, Debug, PartialEq)]
pub enum SimError {
    /// The world is not valid, or its terrain cannot be built.
    World(String),
    /// No entity with this id.
    NoEntity(EntityId),
    /// The entity has no `character` component, so it takes no input.
    NotACharacter(EntityId),
    /// An input field is not a finite number.
    BadInput(String),
    /// The entity has no `launcher` component.
    NoLauncher(EntityId),
    /// The launcher cannot fire yet: why, as a sentence.
    NotReady(String),
    /// The entity is down and does nothing.
    Down(EntityId),
    /// No timer of the running world has this id.
    NoTimer(String),
    /// The entity has no `behaviour` component, so there is no route to walk.
    NoBehaviour(EntityId),
    /// The entity's behaviour does not patrol, so it has no route to walk.
    NotPatrolling(EntityId),
    /// A route of corners handed over ([`Sim::set_walk`]) is not valid: why, as a sentence.
    BadWalk(String),
    /// The entity's behaviour does not ask for the navigation mesh, so there is no way to
    /// hand it towards what moves.
    NotSteering(EntityId),
    /// A way towards a goal handed over ([`Sim::set_steer`]) is not valid: why, as a sentence.
    BadSteer(String),
    /// The entity has no rigid body in the physics world ([`physics`]).
    NoBody(EntityId),
    /// The entity has no joint in the physics world ([`physics`]).
    NoJoint(EntityId),
    /// The entity is not a vehicle of the running world.
    NotAVehicle(EntityId),
    /// The entity has no vehicle in the physics world ([`physics`]).
    NoVehicle(EntityId),
    /// The world has no `sound` settings, so a sound a command starts would not be heard
    /// ([`Sim::emit_sound`]).
    NoSound,
    /// A door does not move as asked ([`Sim::door_move`]): the sentence says why (no door,
    /// out of reach, locked without the key).
    Door(String),
    /// A body cannot be taken in the hands, put down or thrown ([`throw`] docs): the sentence
    /// says why and names the mass and the limit, the distance and the reach, or what stands
    /// in the way.
    Throw(String),
    /// A body that is down cannot be taken hold of or let go of ([`drag`] docs): the sentence
    /// says why, naming the distance and the reach, the vehicle and its speed, or the seat
    /// whose exit has no free ground.
    Drag(String),
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::World(why) => f.write_str(why),
            Self::NoEntity(id) => write!(f, "no entity {id} in the running world"),
            Self::NotACharacter(id) => write!(
                f,
                "entity {id} has no `character` component, so it takes no input"
            ),
            Self::BadInput(why) => write!(f, "bad input: {why}"),
            Self::NoLauncher(id) => write!(
                f,
                "entity {id} has no `launcher` component, so it cannot fire; add one with \
                 entity.set_component"
            ),
            Self::NotReady(why) => f.write_str(why),
            Self::Down(id) => write!(f, "entity {id} is down (its health is 0) and does nothing"),
            Self::NoTimer(id) => write!(
                f,
                "no timer of the running world has the id {id:?}; add one with timer.add"
            ),
            Self::NoBehaviour(id) => write!(
                f,
                "entity {id} has no `behaviour` component, so there is no route to walk; \
                 give it one with gm.order or entity.set_component"
            ),
            Self::NotPatrolling(id) => write!(
                f,
                "entity {id} does not patrol (its behaviour's mode is not patrol, or it has \
                 no route); a route of corners is for a patrol"
            ),
            Self::BadWalk(why) => write!(f, "bad walk: {why}"),
            Self::NotSteering(id) => write!(
                f,
                "entity {id} does not walk the navigation mesh (its behaviour's `path` is \
                 not `nav`), so there is no way to hand it; order it with gm.order {{path: \
                 \"nav\"}} or set the component first"
            ),
            Self::BadSteer(why) => write!(f, "bad steer: {why}"),
            Self::NoBody(id) => write!(
                f,
                "entity {id} has no rigid body in the physics world; give it a `body` \
                 component with body.add"
            ),
            Self::NoJoint(id) => write!(
                f,
                "entity {id} has no joint in the physics world; give it a `joint` component \
                 with joint.add"
            ),
            Self::NotAVehicle(id) => write!(f, "entity {id} is not a vehicle"),
            Self::NoVehicle(id) => write!(
                f,
                "entity {id} has no vehicle in the physics world; give it a `vehicle` component \
                 with vehicle.add"
            ),
            Self::NoSound => write!(
                f,
                "the world has no sound settings, so nothing is heard by level and a sound a \
                 command starts would reach no ear; give them with sound.set"
            ),
            Self::Door(why) => f.write_str(why),
            Self::Throw(why) => f.write_str(why),
            Self::Drag(why) => f.write_str(why),
        }
    }
}

/// The sentence of a launcher that names a round the host handed no card of.
fn unknown_round(entity: EntityId, round: &str) -> String {
    format!(
        "the launcher of entity {entity} names ammunition \"{round}\" for its next shot, which \
         no catalog the host handed over has; open the project the world is part of \
         (project.open, which hands its ammo.json over), or name a round of it"
    )
}

impl std::error::Error for SimError {}

/// What one launcher did in one tick, as [`Sim::take_fired`] hands it out.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shots {
    /// The entity with the launcher.
    pub entity: EntityId,
    /// The tick it happened in (the time is the tick times the step).
    pub tick: u64,
    /// What it did.
    pub fired: Fired,
    /// Where its muzzle was, world metres: where a flash shows.
    pub point: [f64; 3],
    /// The fire mode the selector lever moved to, while `fired` says `selector`
    /// ([`Fired::SELECTOR`]): the picture plays the lever's clip of that mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selector: Option<FireMode>,
    /// The ammunition the launcher named for the shot, when it names a round for it (a
    /// projectile, a blank or an inert round cycled out); `None` when it names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<String>,
    /// The launcher was the mount of the vehicle's seat `entity` sits on, not its own:
    /// `point` is the mount's muzzle, and what `entity` carries did nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mount: bool,
}

/// How the substeps of projectiles find the characters they may hit. The two give the same
/// hits, so no state hash depends on which is used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CharacterLookup {
    /// Through the cells of the tick ([`cells`]): the characters near each segment.
    #[default]
    Cells,
    /// By a walk over every character of the running world: what the flight did before the
    /// cells, kept as the reference they are checked against. It costs what it did (with
    /// 200 rounds in flight, 1600 walks over every character per tick).
    Walk,
}

/// The work of the last tick stepped (AGENTS.md rule 18): what the tick did, as counts a
/// machine can check on every target, since the simulation reads no clock ([`Sim::tick_work`]).
/// The same counts tick by tick are the oracle of a run as much as its hash: two runs that
/// agree agree on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickWork {
    /// How many solids the steps of the characters tested ([`Sim::solid_tests`]): the work
    /// of character collision in the tick.
    pub solid_tests: u64,
    /// How many characters the substeps of projectiles tested for a hit
    /// ([`Sim::character_tests`]): the work of the flight in the tick.
    pub character_tests: u64,
    /// What the physics' step of the tick did: the bodies awake and asleep, the contact pairs,
    /// the joints and the wheel casts ([`physics::Work`]). Nothing in a tick the physics did
    /// not step (a world without a dynamic body).
    pub physics: physics::Work,
    /// How many tasks the workers looked at to find work in the tick ([`tasks`]): the work
    /// of choosing. Nothing in a world without a worker looking.
    pub task_looks: u64,
    /// The lines the cover queries of the behaviours cast in the tick
    /// ([`cover::CoverWork::rays`]): of sight, of the way and of a peek. Nothing in a tick
    /// nobody looked for cover in (2026-12-11).
    pub cover_rays: u64,
    /// The places those queries weighed in the tick ([`cover::CoverWork::weighs`]): a
    /// candidate each, and more for a low wall's or a trunk's places.
    pub cover_weighs: u64,
    /// The cells of water on the ground the tick's step of the runoff layer went through
    /// ([`runoff`]): nothing in the two ticks of every three without a step, and in a world
    /// without water on the ground.
    pub runoff_cells: u64,
    /// The cells of the terrain the rain's sweep visited in the tick, at most
    /// [`runoff::RAIN_VISITS_PER_STEP`] in a step.
    pub runoff_visits: u64,
    /// How many characters the held check looked at in the tick ([`held_back`]): for each
    /// character that set out to walk and made no progress, the characters it looked through
    /// to find the one with the right of way whose disc touches its own, and those it followed
    /// to say whether that one is on its way. Through the list by cell of the tick
    /// ([`held_back::Nearby`]) that is one look at every character the first time the question
    /// is asked in the tick, then the characters around each stalled one; by the walk
    /// ([`held_back::HeldLookup::Walk`]) every character, for each. Nothing in a tick nobody
    /// stalled in (2026-12-22).
    pub held_looks: u64,
    /// How many members of the index the held check looked at and how many solids it tested
    /// in the tick ([`held_back`]): for each such character, those around the step it wanted,
    /// for the first solid it was pushed out of. Nothing in a tick nobody stalled in
    /// (2026-12-22).
    pub held_solid_tests: u64,
    /// How many rigid bodies' poses the tick wrote into their entities
    /// ([`Sim::settle_rigids`]): a body whose pose is the one written before is not written
    /// again, so a world whose bodies all rest or sleep writes none, and whoever draws the
    /// running world has nothing to follow (`docs/design/physics.md`, *Bodies that rest*).
    pub poses_written: u64,
    /// How many actuators' motors the tick told a speed ([`Sim::drive_actuators`]): an
    /// actuator that holds still is left alone, and one whose bodies sleep is not looked at.
    pub actuator_commands: u64,
    /// How many boxes the falls that began in the tick were tested with, to find one with room
    /// ([`collapse`]): at most [`collapse::FALL_PROBES_A_TICK`]. Nothing in a tick nobody went
    /// down in.
    pub fall_probes: u64,
}

impl TickWork {
    /// The work of no tick.
    pub const ZERO: TickWork = TickWork {
        solid_tests: 0,
        character_tests: 0,
        physics: physics::Work::ZERO,
        task_looks: 0,
        cover_rays: 0,
        cover_weighs: 0,
        runoff_cells: 0,
        runoff_visits: 0,
        held_looks: 0,
        held_solid_tests: 0,
        poses_written: 0,
        actuator_commands: 0,
        fall_probes: 0,
    };
}

/// Whether the entity `id` of `world` is a vehicle whose `brakes` block gives it a parking
/// brake ([`Brakes::parking_brake`]).
fn has_parking_brake(world: &World, id: EntityId) -> bool {
    world
        .entity(id)
        .and_then(Entity::vehicle)
        .and_then(|vehicle| vehicle.brakes.as_ref())
        .is_some_and(|brakes| brakes.has_parking_brake())
}

/// Whether the ground is another within [`physics::VEHICLE_WAKE_REACH_M`] of the point `at`
/// in `now` than it was in `before`: the height at the point or at one of the eight points
/// around it differs, or one of them left or entered the terrain. What wakes a vehicle that
/// sleeps with a wheel there ([`physics::Physics::wake_vehicles_where`]).
fn ground_moved_at(before: &HeightField, now: &HeightField, at: [f64; 3]) -> bool {
    let reach = physics::VEHICLE_WAKE_REACH_M;
    [-reach, 0.0, reach].into_iter().any(|dx| {
        [-reach, 0.0, reach].into_iter().any(|dz| {
            let (x, z) = (at[0] + dx, at[2] + dz);
            before.height_at(x, z) != now.height_at(x, z)
        })
    })
}

/// A running world.
///
/// What it derives from the world (the characters, the things a looker sees, the solids
/// made once, the spatial index, the children, ...) is shared by its copies (`derived.rs`):
/// a copy of a simulation is a pointer a list, and a list is copied only by a simulation
/// that changes something in it, at a take-over or in a tick that moves what the index
/// holds. The world is cheap to copy (its entities share their nodes); the physics is
/// copied collider by collider, which is what a copy costs in a world with a dynamic body.
#[derive(Clone, Debug)]
pub struct Sim {
    world: World,
    /// The ground: the terrain's height field with every road that flattens it applied.
    heights: Option<Arc<HeightField>>,
    /// The terrain's own field while roads flatten the ground (what a rebuild levels again).
    natural: Option<Arc<HeightField>>,
    /// The ground before the soil layer while the world has moved ground
    /// (`gamecraft_world::Ground::firm`): what the slump pass reads.
    firm: Option<Arc<HeightField>>,
    /// The two fields the retaining walls' colliders were made from, if any
    /// ([`Sim::sync_walls`]): made again when either is another field.
    walls_of: Option<(Arc<HeightField>, Arc<HeightField>)>,
    /// The roads whose walls stand as a collider in the physics.
    wall_roads: Derived<Vec<EntityId>>,
    /// The ground the colliders of the prisms on the terrain were made from
    /// ([`Sim::sync_footing`]): made again when it is another field.
    feet_of: Option<Arc<HeightField>>,
    /// The ruts the wheels left in soft ground ([`ruts`]): state of the running world, hashed
    /// with it and written into the document only by [`Sim::into_world`]. Made from the
    /// document's layer when the simulation starts, kept as it is by a take-over between
    /// ticks, as the wheels' own state is.
    ruts: Ruts,
    /// The layer as a host draws it, shared ([`Sim::ruts_view`]): made again when the layer
    /// changed since.
    ruts_view: Option<(u64, Option<Arc<gamecraft_world::Deformation>>)>,
    /// The water on the ground ([`runoff`]): state of the running world, stepped every
    /// [`runoff::RUNOFF_STEP_TICKS`] ticks, hashed with it under its own mark and written into
    /// the document only by [`Sim::into_world`]. Made from the document's cells when the
    /// simulation starts, kept as it is by a take-over between ticks.
    runoff: runoff::Runoff,
    /// The loose soil the wheels packed since the document's soil layer was last written
    /// ([`compaction`]): per sample how deep the ruts reached, written into the layer at
    /// [`COMPACTION_WRITE_EVERY_TICKS`] where it settles the ground enough. State of the
    /// running world, hashed with it; let go when the layer changes under it.
    compaction: Compaction,
    tick: u64,
    /// Counts the copies of this simulation ([`crate::sim_copies`]): a field for the count
    /// alone, so that the derived `Clone` counts every copy, of whatever else it is made.
    /// It is never read, which the lint cannot see past for a field without a size.
    #[allow(dead_code)]
    copies: Copies,
    bodies: BTreeMap<EntityId, Body>,
    inputs: BTreeMap<EntityId, Input>,
    /// Whether an input record stored since the last tick has a control on
    /// ([`Sim::move_pending`]): what a turn-based world steps on. Cleared as each tick begins.
    move_pending: bool,
    /// The solid shapes of `world`, derived by [`Sim::replace_world`], and the index of
    /// what a ray or a character can meet ([`Sim::index`]).
    solids: solid::Solids,
    index: Derived<SpatialIndex>,
    /// The plant species the engine handed over ([`Sim::set_plant_species`]): what the index
    /// holds the plants by, the crowns that hide a character ([`vegetation`]) and the trunk a
    /// round meets of a standing plant that has one, health or no health
    /// (`combat::standing_trunk`]); empty for a simulation on its own, which then sees through
    /// every plant and shoots through it.
    plants: Arc<BTreeMap<String, PlantSpecies>>,
    /// The water areas of `world`, derived by [`Sim::replace_world`] ([`water`]).
    water: Derived<water::Waters>,
    /// The characters of the running world, in id order: they move every tick. The same
    /// entities as [`Sim::bodies`] names, as a list.
    characters: Derived<Vec<EntityId>>,
    /// The things a looker sees besides the characters ([`Sim::things`]; `perception`,
    /// *Things*), in id order: the entities with a shape, a zone, an interactable or a light
    /// and no `character` component. Listed when the world is taken over, as the characters
    /// are, never by walking it.
    things: Derived<Vec<EntityId>>,
    /// The things by the cell their middle lies in ([`thing_cells`]): what
    /// [`Sim::things_near`] reads, so that a question of who sees what looks at the things
    /// around the eye. Derived from `things` and the world at every take-over, never part of
    /// the state hash; the cells are shared between the copies of a simulation until a
    /// take-over moves a thing.
    thing_cells: thing_cells::ThingCells,
    /// The characters of the running world that carry `weapons`, in id order: the ones whose
    /// slot in the hands acts ([`weapons`] docs), listed when the world is taken over as
    /// [`Sim::bodies`] names the characters.
    slotted: Derived<Vec<EntityId>>,
    /// The entities of the running world a launcher can act for and that wear a model, in id
    /// order: a launcher, a carrier of `weapons` or a character (who may hold a weapon item or
    /// sit at a mount), each with a `model`. The only ones whose magazine can show a top round
    /// ([`Sim::out_nodes`]), listed when the world is taken over as [`Sim::bodies`] names the
    /// characters, so that a picture asks them and not every entity.
    armed: Derived<Vec<EntityId>>,
    /// The characters of the running world whose `character` has a `swim` block, on or off,
    /// in id order: the ones [`Sim::state_hash`] writes the swimming of, so it never walks the
    /// world ([`water`], *Swimming*). Listed when the world is taken over, as [`Sim::bodies`]
    /// names the characters.
    swimmers: Derived<Vec<EntityId>>,
    /// The characters by cell for the projectiles of a tick that flies any
    /// ([`cells`]): made again from the bodies after they moved, once per tick.
    character_cells: cells::CharacterCells,
    /// How projectiles find the characters they may hit ([`Sim::character_lookup`]).
    character_lookup: CharacterLookup,
    /// How the held check finds the characters around a character that made no progress
    /// ([`Sim::held_lookup`]).
    held_lookup: held_back::HeldLookup,
    /// The entities of the running world with a `health` component, in id order: what
    /// [`Sim::state_hash`] reads of the world besides the characters, so it never walks
    /// the world.
    healths: Derived<Vec<EntityId>>,
    /// The entities of the running world with a `team` component, in id order: the teams the
    /// tick acts on ([`teams`]), found when the world is taken over, never by walking it.
    team_entities: Derived<Vec<EntityId>>,
    /// How many solids the steps have tested so far: the work ([`Sim::solid_tests`]).
    solid_tests: u64,
    /// How many characters the substeps of projectiles have tested for a hit so far: the
    /// work of the flight ([`Sim::character_tests`]).
    character_tests: u64,
    /// How many entities the substeps of projectiles were held against so far: a count of the
    /// work of the flight ([`Sim::round_entity_tests`]).
    round_entity_tests: u64,
    /// How many rigid bodies' poses the steps have written into their entities so far
    /// ([`TickWork::poses_written`]).
    poses_written: u64,
    /// How many actuators' motors the steps have told a speed so far
    /// ([`TickWork::actuator_commands`]).
    actuator_commands: u64,
    /// What the cover queries of the behaviours did in the ticks so far, count by count: the
    /// work of a run ([`Sim::cover_work`]; its rays and weighs are [`Sim::cover_rays`] and
    /// [`Sim::cover_weighs`]). A query of a caller's is a read and is not counted.
    cover_work: cover::CoverWork,
    /// What they did in the last tick, count by count ([`Sim::tick_cover_work`]).
    tick_cover: cover::CoverWork,
    /// What the lines of sight stopped at in the ticks before: where the next look first. No
    /// state ([`perception::Stopped`]).
    stopped: perception::Stopped,
    /// How many characters the held check has looked at so far: the work
    /// ([`Sim::held_looks`]).
    held_looks: u64,
    /// How many members of the index the held check has looked at, and how many solids it has
    /// tested, so far: the work ([`Sim::held_solid_tests`]).
    held_solid_tests: u64,
    /// What the avoidance has asked so far: the looks at another body and the point tests on
    /// them ([`avoid::AvoidWork`]; [`Sim::avoid_looks`], [`Sim::avoid_points`]).
    avoid_work: avoid::AvoidWork,
    /// The work of the last tick stepped ([`Sim::tick_work`]).
    tick_work: TickWork,
    /// The work of the physics of every tick since the start, summed tick by tick
    /// ([`Sim::physics_work`]).
    physics_work: physics::Work,
    /// How many layers of material projectiles have gone through so far: the work
    /// ([`Sim::layers_crossed`]).
    layers_crossed: u64,
    /// How many entities the last take-over looked at: the work ([`Sim::takeover_reads`]).
    takeover_reads: usize,
    /// How many entities the last take-over's fixed colliders cost: those it looked at to
    /// give a collider and the waiting entries it carried ([`Sim::takeover_colliders`]).
    collider_reads: usize,
    /// What the static hash is taken of, kept from one take-over to the next (`still`):
    /// the running world's text in pieces and the assets that collide. Shared while the
    /// simulation is only copied.
    still: Option<Arc<still::Still>>,
    /// The actions a pack declares that are on for a character, in id order, kept from the
    /// tick that saw them on ([`actions`]): only the characters with any. Part of the state
    /// hash only while there is any ([`Sim::actions_on`]).
    on: BTreeMap<EntityId, actions::On>,
    /// The actions that turned on in the tick that just ran, `(who, name)`: what a trigger's
    /// `action_went_on` reads ([`Sim::action_went_on`]). The tick's own; never hashed.
    went_on: BTreeSet<(EntityId, String)>,
    /// The settings of a launcher whose fire mode or zero an action set, or whose trigger
    /// counts a burst, in id order ([`weapon::Settings`]): only where any is kept.
    settings: BTreeMap<EntityId, Settings>,
    /// The breath held by a character and its recovery ([`weapon::Breath`]): only the
    /// characters with any.
    breaths: BTreeMap<EntityId, Breath>,
    /// The breath of a character under water, a diver's or a wader's, from the tick its head
    /// went under water until it is whole again ([`dive`]): only the characters with any, so
    /// every world where no head goes under hashes as it did.
    divers: BTreeMap<EntityId, dive::Diver>,
    /// The speed a character that is falling under the surface of deep water entered it
    /// with, metres per second, by character ([`falls`]): from the tick its feet crossed the
    /// surface going down to the tick it lands. Only the characters in such a fall, and in the
    /// state hash only while there is any, so every other world hashes as it did.
    water_entries: BTreeMap<EntityId, f64>,
    /// The kick the shots of a launcher with `recoil` gave a character's aim
    /// ([`weapon::Kick`]): only the characters with any left.
    kicks: BTreeMap<EntityId, Kick>,
    /// How much of the run's extra sway a character still carries, 0 to 1 ([`Sim::after_run`]):
    /// only the characters with any.
    wind: BTreeMap<EntityId, f64>,
    /// The eased share of its walking speed a character moves at, 0 to 1 ([`Sim::moving`]):
    /// only the characters whose `sway` block says a `moving` other than 1, while it is not 0.
    walk_shares: BTreeMap<EntityId, f64>,
    /// The speed, sway and fatigue factors the carried load makes of a character whose
    /// `load` curve gives any other than 1, in id order ([`transfer`]): derived when what the
    /// character carries changes, never hashed.
    loads: BTreeMap<EntityId, LoadFactors>,
    /// The lamps the simulation switched against the document's word (`on`), by entity: what
    /// [`Sim::lamp_on`] answers over the `light` component's own `on`. A lamp the document
    /// says another thing of than it did goes back to the document's word.
    lamps: BTreeMap<EntityId, bool>,
    /// The clock of the running world while it runs ([`clock`]): `None` for a world without a
    /// date and with the time scale 1, whose time stands still as it always did.
    clock: Option<clock::Clock>,
    /// The zones, interactables and trigger times of `world`, derived by
    /// [`Sim::replace_world`].
    watch: Derived<events::Watch>,
    /// Which characters are inside which zones: (character, zone).
    inside: BTreeSet<(EntityId, EntityId)>,
    /// Characters whose input held `interact` at the end of the last tick.
    held: BTreeSet<EntityId>,
    /// For each character whose input held a seat button at the end of the last tick, which:
    /// [`Input::seat_next`], [`Input::seat_previous`]. A button acts when it turns true, once.
    seat_held: BTreeMap<EntityId, [bool; 2]>,
    /// The weapons that are lowered on a toggle or down by a run, coming up, or have a shot
    /// asked for while down ([`lower`] docs).
    pub(crate) lower: lower::State,
    /// Events waiting for [`Sim::take_events`].
    events: Vec<Event>,
    /// Events dropped because more than [`MAX_PENDING_EVENTS`] were waiting or on their way.
    dropped_events: u64,
    /// Projectiles in flight, in id order.
    projectiles: Vec<Projectile>,
    /// The id of the next projectile.
    next_projectile: u64,
    /// The state of every launcher of the running world.
    magazines: BTreeMap<EntityId, Magazine>,
    /// The ring mounts a gunner has sat at ([`mounts`]): where each stands and is going, and
    /// its launcher's state.
    mounts: BTreeMap<MountAt, MountState>,
    /// The slot in the hands of the characters that carry `weapons`, and the switch under
    /// way: only where the slot is not the document's `active` or a switch runs
    /// ([`weapons`] docs).
    carried: BTreeMap<EntityId, Carried>,
    /// The state of the launcher of a slot a character drew (as [`Sim::magazines`] is a
    /// plain launcher's): only where it is not as it started, in `(entity, slot)` order.
    slot_magazines: BTreeMap<weapons::SlotKey, Magazine>,
    /// The characters of the running world with weapon slots in their container, in id order
    /// ([`kit`] docs), listed when the world is taken over.
    kit_ids: Derived<Vec<EntityId>>,
    /// The switch and the reload under way of those characters, and the slot held before:
    /// only where any is.
    kits: BTreeMap<EntityId, kit::Kit>,
    /// The timing and shot count of the launcher of a weapon item that has fired, by item:
    /// only where it is not as it started.
    item_magazines: BTreeMap<EntityId, Magazine>,
    /// The fire mode, zero and trigger of a weapon item's launcher: only where any is kept.
    item_settings: BTreeMap<EntityId, Settings>,
    /// The round in the chamber of a weapon item whose launcher has one ([`kit`] docs): absent
    /// while it is as it starts (the first round of the magazine).
    chambers: BTreeMap<EntityId, Option<String>>,
    /// Magazines dropped from a weapon whose loose part is still in flight.
    dropped: Vec<kit::Dropped>,
    /// What the weapon slots said in the tick, for the end of it ([`Sim::take_kit_events`]).
    kit_events: Vec<EventKind>,
    /// The settings of a slot's launcher that an input set, or its trigger: only where any
    /// is kept, in `(entity, slot)` order.
    slot_settings: BTreeMap<weapons::SlotKey, Settings>,
    /// What each launcher did since the host last asked ([`Sim::take_fired`]): its latest
    /// shot, or else a pull on an empty magazine.
    fired: BTreeMap<EntityId, Shots>,
    /// Launchers whose trigger is held on an empty magazine: a pull is told once.
    dry_pulled: BTreeSet<EntityId>,
    /// Launchers that named a round the host handed no card of, with the round: the problem
    /// is said once for each. Not in the state hash.
    unnamed_ammo: BTreeSet<(EntityId, String)>,
    /// The state of each held part of every launcher that declares any ([`parts`]): the
    /// cover, the bolt, the selector. Empty for a world without, which hashes as before.
    part_states: BTreeMap<EntityId, PartStates>,
    /// The outgoing weapon's picture while its switch is in the first half.
    switch_parts: BTreeMap<EntityId, (Vec<PartClip>, Vec<String>)>,
    /// The loose parts of the launchers that throw any, and the small physics world they
    /// are bodies of: nothing at all while none is loose ([`parts::LooseWorld`]).
    loose: parts::LooseWorld,
    /// The state of every behaviour of a character of the running world.
    brains: BTreeMap<EntityId, Brain>,
    /// The behaviour machines a pack gave, by id, beside the engine's own
    /// ([`Sim::set_behaviour_graphs`]): what a behaviour's `graph` may name.
    graphs: behaviour::Graphs,
    /// Whether the graphs were handed over ([`Sim::set_behaviour_graphs`]): until then a
    /// behaviour that names one that is not there is not said (the engine hands them over
    /// before the first step).
    graphs_handed: bool,
    /// Whether what a behaviour names and cannot run was said for a simulation nobody handed
    /// graphs ([`Sim::step`], once).
    refusals_said: bool,
    /// What the simulation keeps of every team of the running world with a member that acts
    /// ([`teams`]): its overwatch. Empty for a world without teams, which hashes as before.
    teams: BTreeMap<EntityId, teams::TeamMind>,
    /// What is kept to say `contact` and `contact_lost` once each, and which enemies of a
    /// contact were reported, for every team and every behaviour on its own ([`teams`],
    /// [`reports`]): a report of the state, in no hash.
    contacts: teams::Contacts,
    /// What each worker does with the task it holds ([`tasks`]): the entity carrying it, the
    /// task as it was taken and its stand point.
    task_minds: BTreeMap<EntityId, TaskMind>,
    /// The tasks used up, by entity: one that does not repeat, as its component was when a
    /// worker finished it, until that component changes.
    tasks_done: BTreeMap<EntityId, Task>,
    /// The tasks nobody is to take before a tick, by entity ([`tasks::STALL_TICKS`]).
    tasks_stalled: BTreeMap<EntityId, u64>,
    /// The characters of the running world with a `worker` component, in id order: who does
    /// tasks ([`tasks`]), found when the world is taken over, never by walking it.
    workers: Derived<Vec<EntityId>>,
    /// The entities of the running world with a `task` component, in id order ([`tasks`]).
    task_entities: Derived<Vec<EntityId>>,
    /// The tasks that may have a place as the tick stands ([`tasks::OpenTasks`]): kept
    /// between the looks of one tick, never hashed.
    tasks_open: tasks::OpenTasks,
    /// How many tasks the workers have looked at to find work so far ([`Sim::tick_work`]).
    task_looks: u64,
    /// The route of corners over the navigation mesh of every character handed one
    /// ([`walk`]).
    walks: BTreeMap<EntityId, Walk>,
    /// The way towards its goal of every character that fights, searches or returns over the
    /// navigation mesh, handed one ([`steer`]).
    steers: BTreeMap<EntityId, Steer>,
    /// The ways the behaviours asked for in the last tick ([`Sim::wanted`]): character and
    /// goal. Asked again every tick; not in the state hash.
    wanted: BTreeMap<EntityId, [f64; 3]>,
    /// The characters that give way this tick, with the enemy each closes on, if any
    /// ([`avoid`]): they walk over the mesh towards something. Decided every tick; not in
    /// the state hash.
    steering: BTreeMap<EntityId, Option<EntityId>>,
    /// The characters whose step this tick is their behaviour's own and not on a link its way
    /// means: they step over no drop that would hurt them (`docs/design/ai.md`, *The edge of a
    /// drop*). Decided every tick; not in the state hash.
    minds_the_drop: BTreeSet<EntityId>,
    /// The characters held back by something the navigation mesh does not know, since when
    /// and by what ([`held_back`]): runtime state, in the state hash under its own mark and
    /// only while there are any. One that walks straight or as its input says is among them.
    held_back: BTreeMap<EntityId, held_back::HeldBack>,
    /// The ticks without progress of every character that set out to walk and is not held
    /// yet ([`held_back`]): runtime state, not in the state hash (the holds are).
    stalls: BTreeMap<EntityId, held_back::Stall>,
    /// The characters whose behaviour asks for a ladder this tick, with the landing of the
    /// link they reached ([`climb`]). Decided every tick; not in the state hash (the climb
    /// itself is).
    climb_asks: BTreeMap<EntityId, [f64; 3]>,
    /// The doors of the running world, by entity: where each panel is on its swing
    /// ([`doors`]). In the state hash; the pose the ticks write into the entity is not in the
    /// static text.
    doors: BTreeMap<EntityId, doors::DoorMind>,
    /// The characters whose behaviour asks for a door this tick, with the door it reached on
    /// its route ([`doors`]). Decided every tick; not in the state hash (the swing is).
    door_asks: BTreeMap<EntityId, doors::DoorAsk>,
    /// Characters with a behaviour whose input an agent took over.
    taken_over: BTreeSet<EntityId>,
    /// Sounds heard since the listeners last decided: (listener, whose sound, where it
    /// started), in order. The state hash holds the listener and the place of each, and whose
    /// sound it was only for a listener that decides by it ([`Sim::listens_for_a_source`]).
    sounds: Vec<(EntityId, EntityId, [f64; 3])>,
    /// How far each character on the ground has gone since its last step, metres, in a world
    /// with `sound` settings ([`sound`]); empty otherwise.
    strides: BTreeMap<EntityId, f64>,
    /// The sounds [`Sim::audible`] lists, in the order they started: each until it has reached
    /// every ear that could hear it and a second passed ([`sound::audible_until`]), at most
    /// [`sound::MAX_AUDIBLE_SOUNDS`] of them. Not in the state hash: they follow from what was
    /// started, which a journal replays.
    recent: Vec<SoundSource>,
    /// The surfaces the echoes of commanded sounds came back from ([`Sim::emit_sound`]), each
    /// shown until its tick ([`Sim::reveals`]), in the order they were found, at most
    /// [`sound::MAX_REVEALS`] of them. Not in the state hash: they follow from the sounds,
    /// which a journal replays.
    reveals: Vec<sound::Reveal>,
    /// Sounds started since the last tick began: the cap of [`sound::MAX_SOURCES_PER_TICK`].
    started: usize,
    /// Sounds on their way to an ear in a world with `sound` settings, by the tick they reach
    /// it ([`sound::Arrival`]): each with how far into the tick, in the order they started.
    /// Given out as `heard` events when their tick comes ([`Sim::flush_arrivals`]). Not in the
    /// state hash: they follow from the shots and the flight, which a journal replays.
    pending: BTreeMap<u64, Vec<(f64, EventKind)>>,
    /// How many sounds are on their way ([`Sim::pending`]): the cap of [`MAX_PENDING_EVENTS`].
    pending_count: usize,
    /// Where the host listens, an ear without a body ([`Sim::listen`]): it hears as a character
    /// does, in `heard` events without a `who`. Not in the state hash: it is nobody's.
    ear: Option<[f64; 3]>,
    /// The stretches of flight of the tick being stepped, whose cracks and flybys are heard
    /// once the tick ended ([`Sim::hear_passes`]): filled by [`Sim::fly`], emptied every tick.
    cracks: Vec<FlightStretch>,
    /// The flybys raised, by round, with the characters that heard each: once per round and
    /// listener. Part of the state hash only while any is there, so a world where no round
    /// passed near a character hashes as it did; emptied as its rounds are gone.
    flybys: BTreeMap<u64, BTreeSet<EntityId>>,
    /// The rounds whose flyby the host's ear heard: once per round. Not in the state hash:
    /// the ear is nobody's ([`Sim::listen`]).
    ear_flybys: BTreeSet<u64>,
    /// Sounds left out because more than [`sound::MAX_SOURCES_PER_TICK`] started in a tick.
    sounds_dropped: u64,
    /// The shooters a shot reveals ([`perception::REVEAL_S`]), each until the first tick it no
    /// longer does. Not in the state hash: it follows from the shots, which a journal replays.
    revealed: BTreeMap<EntityId, u64>,
    /// The countdown of every timer that was started and not stopped since, by id.
    timers: BTreeMap<String, TimerRun>,
    /// The clip every character plays ([`clips`]), by character. In the state hash only
    /// while there is any.
    clips: BTreeMap<EntityId, ClipPlay>,
    /// The incapacitation a wound's clock counts down to, by character ([`PendingDown`]):
    /// at most one each, the earliest. In the state hash only while there is any.
    pending_downs: BTreeMap<EntityId, PendingDown>,
    /// The characters down and alive on their clock, and those that died of it, by character
    /// ([`incapacitation`] docs): made where one with the block goes down, gone when it is
    /// revived. In the state hash only while there is any.
    downs: BTreeMap<EntityId, Downed>,
    /// The characters whose body fell ([`collapse`]): where each lies and how far its fall is.
    fallen: BTreeMap<EntityId, collapse::Fallen>,
    /// Whether the falls are given to this simulation by its host, from what a server said, so
    /// that it makes and steps none ([`collapse::FallSaid`]).
    falls_given: bool,
    /// How many records a write of the fallen wrote in all (`collapse::Sim::fallen_writes`):
    /// counted, to prove a host's word is written once.
    fallen_writes: u64,
    /// The physics the falling bodies meet: derived from the world, and nothing while nobody
    /// falls.
    fall_world: fall_world::FallWorld,
    /// The momentum of the round that downed each character of the tick: spent at its end.
    struck: BTreeMap<EntityId, [f64; 3]>,
    /// What the bleeding wounds of a character add up to, by character ([`bleed`] docs):
    /// made by the first wound that bleeds, gone when the character dies, goes down at once
    /// or leaves (a character down and alive keeps it: [`incapacitation`]). In
    /// the state hash only while there is any.
    bleeds: BTreeMap<EntityId, Bleeding>,
    /// The tick each character that was down and alive came back up in, by character
    /// ([`Sim::up_since_tick`]): a revive, or a command that gave it its health again. Kept
    /// half a minute, for a picture that blends its getting up from it; not in the state hash:
    /// the `revived` event and the journal say the tick, and nothing in the simulation acts on
    /// it.
    ups: BTreeMap<EntityId, u64>,
    /// What the plates that wear took, by character ([`wear`] docs): made by the first hit
    /// on such a plate or by `plate.set_wear`, gone when the plate is replaced or the
    /// character leaves. In the state hash only while there is any.
    wear: BTreeMap<EntityId, WornPlates>,
    /// The treatments being applied, by treater ([`treat`] docs): one application per
    /// character at a time, from the tick it was asked for to the tick it is done or dropped
    /// at. In the state hash only while there is any.
    treatments: BTreeMap<EntityId, Treatment>,
    /// The elevation of every zero solved so far, by the numbers it was solved from
    /// ([`aim::Zero::key`]): derived data, kept from the first shot that needed it, never
    /// hashed.
    zeros: BTreeMap<aim::ZeroKey, f64>,
    /// The rigid bodies of the running world ([`physics`]): the library's sets behind the
    /// entity ids of the world's `body` components. Derived and mutable: rebuilt from the
    /// document at every start, thrown away at every stop, never saved.
    physics: physics::Physics,
    /// The entities of the running world with a `body` component, in id order.
    rigids: Derived<Vec<EntityId>>,
    /// The bodies that passed [`FALL_FLOOR_M`] and stopped there, in id order: out of the
    /// physics, their entities at rest at the floor, until a command moves one
    /// ([`Sim::settle_rigids`]).
    at_the_floor: BTreeSet<EntityId>,
    /// The entities of the running world that have a parent, by parent: the children of
    /// each, in id order ([`hierarchy`]). Brought up to date for the entities a take-over
    /// touched, made again by a whole one.
    children: Derived<BTreeMap<EntityId, Vec<EntityId>>>,
    /// The children the ticks carry ([`hierarchy`]): the children of the movers first, then
    /// theirs, at most [`gamecraft_world::limits::MAX_HIERARCHY_DEPTH`] levels, each level
    /// in id order. Made again at every take-over, from the movers and `children`.
    carried_levels: Derived<Vec<Vec<EntityId>>>,
    /// How each carried child stands in its parent's frame, and where it and its parent
    /// stood at the last pass ([`hierarchy`]): by entity. In the state hash under a mark,
    /// through where each child stands.
    carries: BTreeMap<EntityId, hierarchy::Carry>,
    /// The entities with a joint, in id order ([`Sim::sync_joints`]).
    joints: Derived<Vec<EntityId>>,
    /// What each joint measures from: the frames it was made with, kept from one take-over
    /// to the next while the joint's anchors, axis and other stay the same.
    joint_frames: BTreeMap<EntityId, Frames>,
    /// What each vehicle of the running world was asked last ([`VehicleInput`]), by entity:
    /// read by every tick's step, kept from one take-over to the next while the entity is
    /// still a vehicle.
    vehicle_inputs: BTreeMap<EntityId, VehicleInput>,
    /// The vehicles of the running world on their parking brake, by entity
    /// (`docs/design/vehicle-dynamics.md`, *The parking brake*): on from the tick the last
    /// driver got out of one that has a parking brake until its input asks throttle or works
    /// the handbrake, and by `vehicle.park`. Read by every tick's step, kept from one
    /// take-over to the next while the entity is still a vehicle with a parking brake.
    parking_brakes: BTreeSet<EntityId>,
    /// What each actuator of the running world keeps ([`actuators`]'s module docs): where it is
    /// going and how long it has pushed at its limit, by entity, kept from one take-over to
    /// the next while the joint still has one.
    actuators: BTreeMap<EntityId, actuators::Kept>,
    /// The axes the actuators were given by the body they hang from
    /// ([`Sim::set_actuator_axes`]), by actuator, those that are on: read by every tick's
    /// step, kept from one take-over to the next while the joint still has its actuator.
    actuator_axes: BTreeMap<EntityId, f64>,
    /// The entities with a tool on a body, in id order ([`Sim::sync_tools`]).
    tool_ids: Derived<Vec<EntityId>>,
    /// What each tool of the running world keeps ([`tools`]'s module docs): how long the
    /// ground held it, its way and what it lets go, by entity, kept from one take-over to
    /// the next while the entity still has its tool.
    tools: BTreeMap<EntityId, tools::Kept>,
    /// The soil that left the tools in the last tick ([`Sim::soil_falls`]). Not hashed.
    soil_falls: Vec<SoilFall>,
    /// The presses of the three driver's buttons made between two ticks, by sender (a
    /// vehicle or a seated driver): a button that turned on as its stored input was replaced
    /// reaches the next tick whole, even when the input is replaced again, off, before a tick
    /// reads it. Folded into that tick's vehicle inputs and gone with it; not hashed.
    presses: BTreeMap<EntityId, [bool; 3]>,
    /// The orders that drive, by driver ([`drive`]): read by every tick's step, gone with
    /// the driver's seat or the driver.
    drives: BTreeMap<EntityId, drive::DriveOrder>,
    /// The rigid body in the hands of each character that holds one, by character
    /// ([`throw`] docs): part of the state hash while there is any.
    holding: BTreeMap<EntityId, throw::Holding>,
    /// The character that is down each character drags, by the one that drags it
    /// ([`drag`] docs): part of the state hash while there is any.
    dragging: BTreeMap<EntityId, EntityId>,
    /// The items a character dropped or threw and that are still moving, by item ([`loose`]
    /// docs): part of the state hash while there is any.
    loose_items: BTreeMap<EntityId, loose::Loose>,
    /// The fuzes that run and the bursts that wait ([`burst`] docs).
    bursts: burst::Bursts,
    /// The trunks still hinged to their stumps with their plants, by trunk, in id order
    /// ([`felling`] docs): derived from the document, the hinge itself lives in the physics.
    fellings: Vec<(EntityId, EntityId)>,
    /// The trunks released from their stumps and not yet at rest, in id order ([`felling`]
    /// docs): their roll is damped until they lie still, and each is said to land once.
    settling: Vec<felling::Settling>,
    /// The way the rounds that hit a standing plant this tick were going, by plant, for the
    /// felling damage brings about ([`Sim::fell_damaged`]); spent within the tick.
    fell_directions: BTreeMap<EntityId, f64>,
    /// The entities a round hit this tick, or a change taken over brought to no health, that
    /// a `breakable` or a standing plant with a `health` component is ([`Sim::at_stake`]):
    /// what a tick breaks or fells is chosen from these, never from a walk of the world.
    /// Spent within the tick.
    at_stake: Vec<EntityId>,
    /// The shooter of the last round that hit each entity at stake this tick, by entity: the
    /// `who` of the `entity_broken` or `plant_felled` the tick says for it; spent with the
    /// list.
    at_stake_by: BTreeMap<EntityId, EntityId>,
    /// The bodies in somebody's hands that a take-over made again, in id order: let go of
    /// once the physics is brought up to date ([`Sim::take_over`]).
    unheld: Vec<EntityId>,
    /// The collision layers of the running world by bit ([`gamecraft_world::LayerTable`]),
    /// made at every take-over.
    layers: Derived<LayerTable>,
    /// The pairs (lower id, higher id) that touched after the tick before, among which a
    /// body asked for events: what the `contact` events of a tick are read against. `None`
    /// when nothing is known (the tick after bodies began asking for events): pairs are
    /// remembered then, and no event is raised.
    touching_before: Option<BTreeSet<(EntityId, Option<EntityId>)>>,
    /// The entities with a fixed collider in the physics world, in id order: the solid
    /// shapes and models, from the moment the world has a dynamic body.
    statics: Derived<Vec<EntityId>>,
    /// Whether the fixed colliders of the world were made.
    statics_made: bool,
    /// The entities that may be solids the physics had no room for ([`Waiting`]), in id
    /// order: tried again at every take-over ([`Sim::sync_statics`]).
    waiting: Derived<Vec<Waiting>>,
    /// The height field the terrain collider was made from.
    terrain_of: Option<Arc<HeightField>>,
    /// The terrain kept for the queries in a world the physics holds no collider for, with
    /// the field it was made from.
    spare_terrain: Option<(Arc<HeightField>, physics::Standing)>,
    /// The pose of each rigid body as it was last written into its entity.
    written: BTreeMap<EntityId, physics::Pose>,
    /// What could not be done, as sentences an agent can act on.
    problems: Vec<String>,
    /// Problem sentences not kept because more than [`MAX_PROBLEMS`] came.
    problems_dropped: u64,
}

/// The stretch of a round's flight during one tick, for the crack and the flyby it may give
/// ([`Sim::hear_passes`]).
#[derive(Clone, Copy, Debug)]
struct FlightStretch {
    /// Who fired it.
    shooter: EntityId,
    /// The round's number ([`crate::Projectile::id`]): its flyby is raised once per listener.
    round: u64,
    /// Where it was at the start of the tick, and where it came: where it hit, else where it
    /// was at the end of the tick.
    from: [f64; 3],
    to: [f64; 3],
    /// The simulation's time at the start of the tick, seconds: the stretch of flight runs
    /// from it to a tick later. When the round was fired this tick, it is when a sound of the
    /// shot starts.
    t_from_s: f64,
    /// The mass of the round, kilograms: its calibre when its launcher is gone.
    mass_kg: f64,
}

/// The `heard` event of the crack of the round of `stretch` at the ear `at`, with when it
/// reaches it, when its level there is above the threshold; `None` when the shock wave swept
/// no such ear in the stretch, or the crack is not heard. `who` is the character that hears
/// it (`None`: the host's ear), whose own entity is not a solid in the way.
fn crack_event(
    field: &combat::Field<'_>,
    stretch: &FlightStretch,
    at: [f64; 3],
    who: Option<EntityId>,
    calibre_mm: f64,
    sound: &gamecraft_world::Sound,
) -> Option<(Arrival, EventKind)> {
    let crack = sound::crack_on_segment(
        at,
        stretch.from,
        stretch.to,
        stretch.t_from_s,
        stretch.t_from_s + DT,
    )?;
    let (level_db, _) = sound::crack_at_ear(field, &crack, calibre_mm, sound, at, |other| {
        Some(other) == who
    });
    if level_db <= sound.threshold_db {
        return None;
    }
    let arrival = Arrival::at_time(crack.at_s)?;
    Some((
        arrival,
        EventKind::Heard {
            who,
            target: stretch.shooter,
            point: crack.point,
            kind: Some(SoundKind::Crack),
            level_db: Some(level_db),
            arrive_tick: Some(arrival.tick),
            arrive_offset_s: Some(arrival.offset_s),
            distance_m: Some(crack.travel_m),
            direction_deg: yaw_of(crack.point[0] - at[0], crack.point[2] - at[2]),
            distance_band: None,
            miss_m: Some(crack.miss_m),
            round: None,
            speed_mps: None,
            surface: None,
            sound_event: None,
        },
    ))
}

/// The `heard` event of the flyby of the round of `stretch` at the ear `at`, with when it
/// reaches it, when the round passed within the world's `flyby_m` of the ear in this stretch
/// and its level there is above the threshold ([`sound::flyby_on_segment`]); `None` otherwise.
/// `who` is the character that hears it (`None`: the host's ear), whose own entity is not a
/// solid in the way.
fn flyby_event(
    field: &combat::Field<'_>,
    stretch: &FlightStretch,
    at: [f64; 3],
    who: Option<EntityId>,
    calibre_mm: f64,
    sound: &gamecraft_world::Sound,
) -> Option<(Arrival, EventKind)> {
    let flyby = sound::flyby_on_segment(
        at,
        stretch.from,
        stretch.to,
        stretch.t_from_s,
        stretch.t_from_s + DT,
        sound.flyby_m,
    )?;
    let (level_db, _) = sound::flyby_at_ear(field, &flyby, calibre_mm, sound, at, |other| {
        Some(other) == who
    });
    if level_db <= sound.threshold_db {
        return None;
    }
    let arrival = Arrival::at_time(flyby.at_s)?;
    Some((
        arrival,
        EventKind::Heard {
            who,
            target: stretch.shooter,
            point: flyby.point,
            kind: Some(SoundKind::Flyby),
            level_db: Some(level_db),
            arrive_tick: Some(arrival.tick),
            arrive_offset_s: Some(arrival.offset_s),
            distance_m: Some(flyby.miss_m),
            direction_deg: yaw_of(flyby.point[0] - at[0], flyby.point[2] - at[2]),
            distance_band: None,
            miss_m: Some(flyby.miss_m),
            round: None,
            speed_mps: Some(flyby.speed_mps),
            surface: None,
            sound_event: None,
        },
    ))
}

impl Sim {
    /// Starts a simulation of `world` at tick 0: validates it, builds its ground, and
    /// gives every character a body at rest; one a kept world has seated
    /// (`Character::seated`) begins in that seat ([`Sim::restore_seats`]).
    pub fn new(world: World) -> Result<Sim, SimError> {
        Sim::with_ground(world, None)
    }

    /// [`Sim::new`] with the world's ground when the caller has it (it must be what
    /// [`World::build_ground`] gives; a session keeps it for its document), so a large terrain
    /// is not built again.
    pub fn with_ground(world: World, ground: Option<Ground>) -> Result<Sim, SimError> {
        Sim::with_plants(world, ground, Arc::default())
    }

    /// [`Sim::with_ground`] with the plant species handed over from the start
    /// ([`Sim::set_plant_species`]), so that the index is built once, with the plants in it.
    pub fn with_plants(
        world: World,
        ground: Option<Ground>,
        plants: Arc<BTreeMap<String, PlantSpecies>>,
    ) -> Result<Sim, SimError> {
        // The index starts with the plants it was given, so that the take-over below enters
        // them as members.
        let index = SpatialIndex::build_with_plants(&World::new("", 0), Arc::clone(&plants));
        let mut sim = Sim {
            world: World::new("", 0),
            heights: None,
            natural: None,
            firm: None,
            walls_of: None,
            wall_roads: Derived::default(),
            feet_of: None,
            ruts: Ruts::empty(),
            ruts_view: None,
            runoff: Runoff::empty(),
            compaction: Compaction::new(),
            tick: 0,
            bodies: BTreeMap::new(),
            inputs: BTreeMap::new(),
            copies: Copies,
            move_pending: false,
            solids: solid::Solids::default(),
            index: Derived::new(index),
            plants,
            water: Derived::default(),
            characters: Derived::default(),
            things: Derived::default(),
            thing_cells: thing_cells::ThingCells::default(),
            character_cells: cells::CharacterCells::default(),
            character_lookup: CharacterLookup::default(),
            held_lookup: held_back::HeldLookup::default(),
            healths: Derived::default(),
            team_entities: Derived::default(),
            solid_tests: 0,
            character_tests: 0,
            round_entity_tests: 0,
            poses_written: 0,
            actuator_commands: 0,
            cover_work: cover::CoverWork::ZERO,
            tick_cover: cover::CoverWork::ZERO,
            stopped: perception::Stopped::default(),
            held_looks: 0,
            held_solid_tests: 0,
            avoid_work: avoid::AvoidWork::default(),
            tick_work: TickWork::ZERO,
            physics_work: physics::Work::ZERO,
            layers_crossed: 0,
            takeover_reads: 0,
            collider_reads: 0,
            still: None,
            clock: None,
            watch: Derived::default(),
            inside: BTreeSet::new(),
            held: BTreeSet::new(),
            seat_held: BTreeMap::new(),
            lower: lower::State::default(),
            events: Vec::new(),
            dropped_events: 0,
            projectiles: Vec::new(),
            next_projectile: 1,
            magazines: BTreeMap::new(),
            on: BTreeMap::new(),
            went_on: BTreeSet::new(),
            settings: BTreeMap::new(),
            breaths: BTreeMap::new(),
            divers: BTreeMap::new(),
            water_entries: BTreeMap::new(),
            kicks: BTreeMap::new(),
            wind: BTreeMap::new(),
            walk_shares: BTreeMap::new(),
            loads: BTreeMap::new(),
            lamps: BTreeMap::new(),
            fired: BTreeMap::new(),
            dry_pulled: BTreeSet::new(),
            part_states: BTreeMap::new(),
            switch_parts: BTreeMap::new(),
            loose: parts::LooseWorld::default(),
            carried: BTreeMap::new(),
            slot_magazines: BTreeMap::new(),
            slot_settings: BTreeMap::new(),
            mounts: BTreeMap::new(),
            kit_ids: Derived::default(),
            kits: BTreeMap::new(),
            item_magazines: BTreeMap::new(),
            item_settings: BTreeMap::new(),
            chambers: BTreeMap::new(),
            dropped: Vec::new(),
            kit_events: Vec::new(),
            slotted: Derived::default(),
            armed: Derived::default(),
            swimmers: Derived::default(),
            brains: BTreeMap::new(),
            graphs: behaviour::Graphs::default(),
            graphs_handed: false,
            refusals_said: false,
            teams: BTreeMap::new(),
            contacts: teams::Contacts::default(),
            task_minds: BTreeMap::new(),
            tasks_done: BTreeMap::new(),
            tasks_stalled: BTreeMap::new(),
            workers: Derived::default(),
            task_entities: Derived::default(),
            tasks_open: tasks::OpenTasks::default(),
            task_looks: 0,
            walks: BTreeMap::new(),
            steers: BTreeMap::new(),
            wanted: BTreeMap::new(),
            steering: BTreeMap::new(),
            minds_the_drop: BTreeSet::new(),
            held_back: BTreeMap::new(),
            stalls: BTreeMap::new(),
            climb_asks: BTreeMap::new(),
            doors: BTreeMap::new(),
            door_asks: BTreeMap::new(),
            taken_over: BTreeSet::new(),
            sounds: Vec::new(),
            strides: BTreeMap::new(),
            recent: Vec::new(),
            reveals: Vec::new(),
            started: 0,
            pending: BTreeMap::new(),
            pending_count: 0,
            ear: None,
            cracks: Vec::new(),
            flybys: BTreeMap::new(),
            ear_flybys: BTreeSet::new(),
            sounds_dropped: 0,
            revealed: BTreeMap::new(),
            timers: BTreeMap::new(),
            clips: BTreeMap::new(),
            pending_downs: BTreeMap::new(),
            downs: BTreeMap::new(),
            fallen: BTreeMap::new(),
            falls_given: false,
            fallen_writes: 0,
            fall_world: fall_world::FallWorld::default(),
            struck: BTreeMap::new(),
            bleeds: BTreeMap::new(),
            ups: BTreeMap::new(),
            wear: BTreeMap::new(),
            treatments: BTreeMap::new(),
            zeros: BTreeMap::new(),
            physics: physics::Physics::new(),
            rigids: Derived::default(),
            at_the_floor: BTreeSet::new(),
            children: Derived::default(),
            carried_levels: Derived::default(),
            carries: BTreeMap::new(),
            joints: Derived::default(),
            joint_frames: BTreeMap::new(),
            vehicle_inputs: BTreeMap::new(),
            parking_brakes: BTreeSet::new(),
            actuators: BTreeMap::new(),
            actuator_axes: BTreeMap::new(),
            tool_ids: Derived::default(),
            tools: BTreeMap::new(),
            soil_falls: Vec::new(),
            presses: BTreeMap::new(),
            drives: BTreeMap::new(),
            holding: BTreeMap::new(),
            dragging: BTreeMap::new(),
            loose_items: BTreeMap::new(),
            bursts: burst::Bursts::default(),
            fellings: Vec::new(),
            settling: Vec::new(),
            fell_directions: BTreeMap::new(),
            at_stake: Vec::new(),
            at_stake_by: BTreeMap::new(),
            unheld: Vec::new(),
            layers: Derived::default(),
            touching_before: None,
            statics: Derived::default(),
            statics_made: false,
            waiting: Derived::default(),
            terrain_of: None,
            spare_terrain: None,
            written: BTreeMap::new(),
            problems: Vec::new(),
            problems_dropped: 0,
            unnamed_ammo: BTreeSet::new(),
        };
        // The layer of water on the ground before the take-over, which reads the ground under
        // the document's cells.
        sim.runoff = Runoff::of(&mut sim.world, sim.heights.as_deref());
        if let (Some(terrain), Some(ground)) = (&world.terrain, ground) {
            // Taken over as built: the empty world's terrain differs, so replace_world would
            // build it again; set both first so it sees the ground as unchanged.
            sim.world.terrain = Some(terrain.clone());
            sim.heights = Some(ground.field);
            sim.natural = ground.natural;
            sim.firm = ground.firm;
            sim.take_over(world, None, true)?;
        } else {
            sim.replace_world(world)?;
        }
        // The ruts the document keeps are the run's from its first tick.
        sim.ruts = Ruts::from_document(sim.world.deformation.as_ref());
        Ok(sim)
    }

    /// The running world: every character's `position` and `rotation_y_deg` are current, and
    /// so is every rigid body's pose.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// Ends the simulation and hands back the running world, with the ruts its wheels left in
    /// soft ground as they stand (AGENTS.md rule 6: the document keeps the result of the run
    /// where the session says so), and what the run left of every vehicle's zones
    /// ([`crate::vehicle_damage`]): a hurt zone's `health_now`, a tank's `fuel_l` and a
    /// punctured tyre's `tyre_pressure_kpa`, each the number the simulation kept, and none of
    /// them where the zone is whole. And who sits where ([`seats`] docs): each character the
    /// run leaves in a seat gets `character.seated {vehicle, seat}`, the seat by its id, the
    /// characters in id order, and no character the run leaves on foot has the field.
    pub fn into_world(mut self) -> World {
        if let Some(world) = self.compacted_world(0.0) {
            self.world = world;
        }
        self.compaction.clear();
        self.world.deformation = self.ruts.document(self.tick);
        let Sim { physics, world, .. } = &mut self;
        for (id, damage, cards) in physics.with_zones() {
            if let Some(vehicle) = world.entity_mut(id).and_then(Entity::vehicle_mut) {
                damage.document(cards, &mut vehicle.zones);
            }
        }
        self.keep_seats_in_document();
        self.keep_falls_in_document();
        self.keep_drags_in_document();
        self.world.runoff = self.runoff.document();
        self.world
    }

    /// Writes who sits where into the document of the running world, as a kept world keeps
    /// it ([`Sim::into_world`]; `docs/design/physics.md`, *Seats*): for every seated body,
    /// in id order, the `seated` of its entity's `character`, the seat named by its id. The
    /// running document had none of it ([`Sim::take_kept_seats`]): this is the one place the
    /// field is written.
    fn keep_seats_in_document(&mut self) {
        let riders: Vec<(EntityId, Seated)> = self
            .bodies
            .iter()
            .filter_map(|(who, body)| body.seated.map(|seated| (*who, seated)))
            .collect();
        for (who, seated) in riders {
            // The id of the seat as the vehicle's component has it now: stable while the
            // list changes, where the index is not.
            let Some(id) = self.seat_of(seated).map(|(_, seat)| seat.id.clone()) else {
                continue;
            };
            if let Some(character) = self.world.entity_mut(who).and_then(Entity::character_mut) {
                character.seated = Some(SeatTaken {
                    vehicle: seated.vehicle,
                    seat: id,
                });
            }
        }
    }

    /// What the wheels packed and the document does not say yet: the ruts that reached the
    /// loose soil since the soil layer was written, per sample ([`compaction`]).
    pub fn compaction(&self) -> &Compaction {
        &self.compaction
    }

    /// How deep the wheels' ruts reached at sample `at` of the terrain since the soil layer
    /// was written there, metres; 0 where none did or it is written. A wheel that comes now
    /// finds the sample as if it were written.
    pub fn unwritten_at(&self, at: [u32; 2]) -> f64 {
        self.compaction.depth_at(at)
    }

    /// The running world with the ruts' compaction written into its soil layer where it
    /// settles the ground by at least `min_settle_m`, and the notes written taken out; the
    /// world as it is when nothing is. What a write inside a tick and [`Sim::into_world`]
    /// both use; the latter writes all of it, so a document a run ends on keeps everything
    /// its wheels packed.
    fn compacted_world(&mut self, min_settle_m: f64) -> Option<World> {
        let field = self.heights.as_deref()?;
        let layer = self.world.soil.as_ref().filter(|s| !s.is_empty())?;
        // Each sample keeps the share of its volume its own soil keeps.
        let world = &self.world;
        let (after, _) = self.compaction.write(layer, min_settle_m, field, &|name| {
            world.packed_volume_share(name)
        })?;
        let mut world = self.world.clone();
        world.soil = (!after.is_empty()).then_some(after);
        Some(world)
    }

    /// Writes the ruts' compaction into the document at the simulation's pace
    /// ([`COMPACTION_WRITE_EVERY_TICKS`], and only where the ground settles by
    /// [`gamecraft_world::limits::SOIL_COMPACT_MIN_SETTLE_M`]): a change of the running
    /// world's soil layer as a `soil.take` is one, so the ground, its collider and the chunks
    /// are rebuilt where the samples moved and nothing else is, and the notes that settled
    /// too little to be written stay for the next one. A write the take-over refuses is said
    /// in `problems` once and its notes are let go.
    fn write_compaction(&mut self) {
        if !self.tick.is_multiple_of(COMPACTION_WRITE_EVERY_TICKS) || self.compaction.is_empty() {
            return;
        }
        let Some(world) = self.compacted_world(SOIL_COMPACT_MIN_SETTLE_M) else {
            return;
        };
        // The take-over lets go of the notes when the layer changes under them; the ones it
        // did not write are still true where they are (their samples did not move).
        let rest = self.compaction.clone();
        if let Err(why) = self.replace_world(world) {
            self.problem(format!(
                "the compaction of the wheels' ruts was not written into the soil layer: {why}"
            ));
            self.compaction.clear();
        } else {
            self.compaction = rest;
        }
    }

    /// The deformation layer of the running world: the cells its wheels pressed, as they
    /// stand at the current tick ([`Ruts::read`]).
    pub fn ruts(&self) -> &Ruts {
        &self.ruts
    }

    /// How deep the ground is sank at the point `x`, `z` of the ground plane, metres: 0
    /// where no wheel went or the rut sprang back.
    pub fn rut_depth_at(&self, x: f64, z: f64) -> f64 {
        Deformation::cell_of(x, z).map_or(0.0, |cell| self.ruts.depth_at(cell, self.tick))
    }

    /// The deformation layer to draw or to hand over, shared, as it stood when it last
    /// changed: the same `Arc` until a wheel presses a cell or a rut springs back whole.
    pub fn ruts_view(&mut self) -> Option<Arc<Deformation>> {
        let revision = self.ruts.revision();
        if let Some((seen, _)) = &self.ruts_view
            && *seen == revision
        {
            return self.ruts_view.as_ref().and_then(|(_, view)| view.clone());
        }
        let view = self.ruts.document(self.tick).map(Arc::new);
        self.ruts_view = Some((revision, view.clone()));
        view
    }

    /// The water on the ground of the running world, as it stands at the current tick
    /// ([`Runoff::read`], [`Runoff::depth_at`], [`Runoff::wetness_at`]).
    pub fn runoff(&self) -> &Runoff {
        &self.runoff
    }

    /// The water on the ground, to let go of the step's arrays for a test
    /// ([`Runoff::forget_the_arrays`]).
    #[doc(hidden)]
    pub fn runoff_mut(&mut self) -> &mut Runoff {
        &mut self.runoff
    }

    /// Pours `volume_m3` of water on the ground at the point `at` of the ground plane
    /// ([`Runoff::pour`], the `water.pour` command): into the cell the layer holds there, else
    /// where the ground is and no water stands. An error names what is wrong and gives nothing.
    pub fn pour_water(&mut self, at: [f64; 2], volume_m3: f64) -> Result<(), RunoffError> {
        self.runoff.pour(
            at,
            volume_m3,
            &self.world,
            self.heights.as_deref(),
            self.water.areas(),
        )
    }

    /// How deep the water stands on the ground at the point `x`, `z` of the ground plane,
    /// metres: 0 where no water runs.
    pub fn runoff_depth_at(&self, x: f64, z: f64) -> f64 {
        self.runoff.depth_at(x, z)
    }

    /// What the ground is at the point `x`, `z` of the ground plane for a tyre and a wading
    /// character: dry, wet or mud ([`gamecraft_world::CellState`]), by the water on the
    /// ground there and the rain's own wetting.
    pub fn runoff_state_at(&self, x: f64, z: f64) -> gamecraft_world::CellState {
        let soft = self
            .heights
            .as_deref()
            .and_then(|h| self.world.ground_material_at(h, x, z))
            .or_else(|| self.world.ground_material_name())
            .is_some_and(|material| self.world.surface(Some(material)).soft.is_some());
        self.runoff
            .state_at(x, z, soft, self.world.environment.ground_wetness())
    }

    /// The layer of water on the ground to draw or to hand over, as it stands: its cells
    /// with their revision, which moves whenever water is given, flows, soaks or dries, so a
    /// host that draws it makes its picture again only then ([`RunoffView::revision`]).
    pub fn runoff_view(&self) -> Option<Arc<RunoffView>> {
        self.runoff.view()
    }

    /// The ground of the running world: the height field and, while roads flatten it, the
    /// terrain's own field, to rebuild it in place from ([`World::rebuild_ground`]). `None`
    /// without terrain. It does not say which tiles were last computed.
    pub fn ground(&self) -> Option<Ground> {
        Some(Ground::shared(
            self.heights.clone()?,
            self.natural.clone(),
            self.firm.clone(),
        ))
    }

    /// The height field of the running world's ground (the terrain's, levelled under the
    /// roads that flatten it), `None` without terrain.
    pub fn heights(&self) -> Option<&HeightField> {
        self.heights.as_deref()
    }

    /// Hands out the events detected since the last call, in order, and forgets them.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Events dropped since the start because more than [`MAX_PENDING_EVENTS`] were waiting.
    pub fn dropped_events(&self) -> u64 {
        self.dropped_events
    }

    /// Which characters are inside which zones, as (character, zone), in id order.
    pub fn inside(&self) -> impl Iterator<Item = (EntityId, EntityId)> + '_ {
        self.inside.iter().copied()
    }

    /// What the launchers did since the last call, in entity order: for each launcher the
    /// tick of its latest shot (with the reload it may have started), or else of its pull on
    /// an empty magazine. For the picture only ([`crate::combat::Fired`]): the state hash
    /// leaves it out, and whether a host asks or not changes nothing.
    pub fn take_fired(&mut self) -> Vec<Shots> {
        std::mem::take(&mut self.fired).into_values().collect()
    }

    /// The state of each held part of the launcher that acts for the `entity`
    /// ([`gamecraft_world::PartStates`]: for a character that carries `weapons`, the slot in
    /// its hands), or `None` when it has no launcher or declares no held part.
    pub fn part_states(&self, entity: EntityId) -> Option<&PartStates> {
        self.part_states.get(&entity)
    }

    /// Every launcher with held parts and the state of each, in id order.
    pub fn held_parts(&self) -> impl Iterator<Item = (EntityId, &PartStates)> {
        self.part_states.iter().map(|(id, states)| (*id, states))
    }

    /// Sets the held part `role` of the launcher `entity` to the state `state`
    /// (`launcher.part`): a state the part declares, and the rest pose for the cover's
    /// `closed` and the bolt's `home` when their file has no clip for it. The launcher is the
    /// one that acts for the entity ([`Sim::launcher_of`]: for a character that carries
    /// `weapons`, the slot in its hands). Without a running simulation of that launcher, or
    /// without such a part, the error says what it found.
    pub fn set_part(
        &mut self,
        entity: EntityId,
        role: PartRole,
        state: &str,
    ) -> Result<(), SimError> {
        let launcher = self
            .launcher_of(entity)
            .ok_or_else(|| SimError::BadInput(no_launcher(entity)))?;
        let Some((node, states)) = launcher.part(role) else {
            return Err(SimError::BadInput(format!(
                "launcher {entity} has no {} part; declare launcher.parts.{} first",
                role.name(),
                role.name()
            )));
        };
        let rest = matches!(
            (role, state),
            (PartRole::Cover, Part::CLOSED) | (PartRole::Bolt, Part::HOME)
        );
        if !rest && !states.contains_key(state) {
            return Err(SimError::BadInput(format!(
                "launcher {entity}: `{state}` is not a state of its {} part `{node}`; it \
                 holds {}",
                role.name(),
                known_states(states, role),
            )));
        }
        let Some(states_of) = self.part_states.get_mut(&entity) else {
            return Err(SimError::BadInput(format!(
                "launcher {entity} is not running; start the simulation (sim.start) to move \
                 its {}",
                role.name()
            )));
        };
        states_of.insert(role, state.to_string());
        Ok(())
    }

    /// Sends the bolt of the launcher `entity` home (`launcher.charge`): out of the `back`
    /// it holds on an empty magazine. The launcher is the one that acts for the entity
    /// ([`Sim::launcher_of`]). Without a running simulation of that launcher, or without a
    /// bolt, the error says what it found.
    pub fn charge(&mut self, entity: EntityId) -> Result<(), SimError> {
        let launcher = self
            .launcher_of(entity)
            .ok_or_else(|| SimError::BadInput(no_launcher(entity)))?;
        if launcher.part(PartRole::Bolt).is_none() {
            return Err(SimError::BadInput(format!(
                "launcher {entity} has no bolt part; declare launcher.parts.bolt first"
            )));
        }
        let Some(states) = self.part_states.get_mut(&entity) else {
            return Err(SimError::BadInput(format!(
                "launcher {entity} is not running; start the simulation (sim.start) to \
                 charge it"
            )));
        };
        states.insert(PartRole::Bolt, Part::HOME.to_string());
        Ok(())
    }

    /// The loose parts of the running world, in id order: what the picture draws where they
    /// lie ([`Loose::pose`]) and what the state hash takes.
    pub fn loose_parts(&self) -> &[Loose] {
        self.loose.parts()
    }

    /// The nodes of each launcher's model that are out in the world, by base name, for
    /// whoever draws (`docs/design/clips.md`, *Loose parts*): the node it ejects while a case
    /// of it is loose, the node it drops from the shot that emptied its magazine until that
    /// reload ends and the new one is in, and the top round's variants that are not the next
    /// round ([`Self::top_round`]; with the top round itself while the magazine is empty). A
    /// world without loose parts or top rounds has none.
    pub fn out_nodes(&self) -> BTreeMap<EntityId, Vec<String>> {
        self.out_nodes_among(self.armed.iter().filter_map(|id| self.world.entity(*id)))
    }

    /// [`Sim::out_nodes`] asked of every entity of the world by a walk over it, as it was
    /// asked before the simulation kept [`Sim::armed`]: the answer the kept list must give,
    /// for the tests that hold the two equal after every way the world changes.
    pub fn out_nodes_by_a_walk(&self) -> BTreeMap<EntityId, Vec<String>> {
        self.out_nodes_among(self.world.entities())
    }

    /// The entities of the running world a launcher can act for and that wear a model, in id
    /// order: a launcher, a carrier of `weapons` or a character, each with a `model`. Kept
    /// level with the world at every take-over; the same entities in the same order as a
    /// walk over the world for those components gives (AGENTS.md rule 18).
    pub fn armed(&self) -> &[EntityId] {
        &self.armed
    }

    /// [`Sim::out_nodes`] with the top rounds asked of `entities`.
    fn out_nodes_among<'a>(
        &'a self,
        entities: impl Iterator<Item = &'a Entity>,
    ) -> BTreeMap<EntityId, Vec<String>> {
        let mut out: BTreeMap<EntityId, Vec<String>> = BTreeMap::new();
        for part in self.loose.parts() {
            let ejects = self
                .launcher_of(part.entity)
                .and_then(|l| l.ejects.as_ref())
                .map(|e| e.node.as_str());
            // A case stands for the launcher's node from whatever asset it is drawn.
            let stands_for = ejects.is_some_and(|node| Some(node) == part.stands_for.as_deref());
            if ejects == Some(part.node.as_str()) || stands_for {
                let node = ejects.unwrap_or(part.node.as_str()).to_string();
                out.entry(part.entity).or_default().push(node);
            }
        }
        // The magazine of the launcher that acts for each entity: its own, or the slot in the
        // hands of a character that carries `weapons`.
        let ids: Vec<EntityId> = self
            .magazines
            .keys()
            .copied()
            .chain(self.slotted.iter().copied())
            .collect();
        for id in ids {
            let Some(magazine) = self
                .acting_slot(id)
                .and_then(|keeping| self.magazine_kept(id, keeping))
            else {
                continue;
            };
            if !magazine.reloading || magazine.left != 0 {
                continue;
            }
            let node = self
                .launcher_of(id)
                .and_then(|l| l.drops.as_ref())
                .map(|d| d.node.clone())
                .unwrap_or_default();
            if node.is_empty() {
                continue;
            }
            let nodes = out.entry(id).or_default();
            if !nodes.contains(&node) {
                nodes.push(node);
            }
        }
        // The magazine's visible top round shows the next round (*The round in the shot*):
        // of a model's `round_top.<ammo id>` variants the one of the next round stays and the
        // others go out; an empty magazine takes every variant and the top round itself out.
        // Asked of the entities a launcher can act for and that wear a model (`Sim::armed`
        // lists them): no other has a magazine, or a model to show its top round on.
        for entity in entities {
            let Some(magazine) = self.magazine_of(entity.id) else {
                continue;
            };
            let Some(asset) = parts::top_round_model(&self.world, entity) else {
                continue;
            };
            let Some(measured) = self.world.model_nodes(&asset) else {
                continue;
            };
            let left = magazine.left;
            let next = (left > 0)
                .then(|| self.next_round(entity.id))
                .flatten()
                .map(str::to_owned);
            let nodes = out.entry(entity.id).or_default();
            for name in measured.keys() {
                match name.strip_prefix(parts::TOP_ROUND_VARIANT) {
                    Some(variant) if Some(variant) != next.as_deref() => {
                        nodes.push(name.clone());
                    }
                    _ => {}
                }
            }
            if left == 0 && measured.contains_key(parts::TOP_ROUND) {
                nodes.push(parts::TOP_ROUND.to_string());
            }
        }
        out.retain(|_, nodes| {
            nodes.sort();
            nodes.dedup();
            !nodes.is_empty()
        });
        out
    }

    /// The ammunition the top round of the launcher `id`'s magazine shows ([`Self::next_round`]
    /// where its model has variants for, else the plain top round), and whether the top round
    /// is out: `(the round shown, whether the top round is drawn)`. `None` for an entity
    /// without a launcher, a launcher without a next round or a model without a top round.
    pub fn top_round(&self, id: EntityId) -> Option<(Option<String>, bool)> {
        let entity = self.world.entity(id)?;
        let magazine = self.magazine_of(id)?;
        let asset = parts::top_round_model(&self.world, entity)?;
        self.world.model_nodes(&asset)?;
        let left = magazine.left;
        let next = (left > 0).then(|| self.next_round(id)).flatten();
        Some((next.map(str::to_owned), left > 0))
    }

    /// The held parts of every launcher as a picture draws them, by entity and in id order:
    /// for each, the node's base name and the clip whose last pose it holds (`None`: a state
    /// that is data only, drawn as the node rests). Empty while no launcher holds a part.
    pub fn part_clips(&self) -> Vec<(EntityId, Vec<PartClip>)> {
        let mut out = Vec::new();
        for (id, states) in &self.part_states {
            // The launcher that acts: the slot in the hands of a character that carries
            // `weapons`, else its own.
            let Some(launcher) = self.launcher_of(*id) else {
                continue;
            };
            let parts: Vec<PartClip> = states
                .iter()
                .filter_map(|(role, state)| {
                    let (node, declared) = launcher.part(*role)?;
                    Some(PartClip {
                        node: node.to_string(),
                        clip: declared.get(state).cloned().flatten(),
                    })
                })
                .collect();
            if !parts.is_empty() {
                out.push((*id, parts));
            }
        }
        out
    }

    /// The parts of the weapon visible during each half of a switch, for a picture.
    pub fn picture_part_clips(&self) -> Vec<(EntityId, Vec<PartClip>)> {
        let mut out: BTreeMap<_, _> = self.part_clips().into_iter().collect();
        for (&id, carried) in &self.carried {
            if carried.switching.is_some_and(|s| s.progress() < 0.5) {
                out.remove(&id);
                if let Some((parts, _)) = self.switch_parts.get(&id)
                    && !parts.is_empty()
                {
                    out.insert(id, parts.clone());
                }
            }
        }
        out.into_iter().collect()
    }

    /// Nodes out of the weapon visible during each half of a switch, for a picture.
    pub fn picture_out_nodes(&self) -> BTreeMap<EntityId, Vec<String>> {
        let mut out = self.out_nodes();
        for (&id, carried) in &self.carried {
            if carried.switching.is_some_and(|s| s.progress() < 0.5) {
                out.remove(&id);
                if let Some((_, nodes)) = self.switch_parts.get(&id)
                    && !nodes.is_empty()
                {
                    out.insert(id, nodes.clone());
                }
            }
        }
        out
    }

    /// Keeps what the held parts of `entity` were (`before`: what they were at the take-over
    /// before) or starts them where the launcher that acts for it declares they start
    /// ([`Sim::launcher_of`]: for a character that carries `weapons`, the launcher of the
    /// slot in its hands): for a launcher with held parts, and for no other entity.
    fn keep_held(&mut self, entity: &Entity, before: Option<&PartStates>) {
        // The world taken over is not the simulation's yet: the launcher is read of the
        // entity itself, at the slot the simulation has in its hands ([`Sim::take_over`]
        // settles those before it calls this).
        let hands = self.slot_in_hands(entity.id);
        let Some(launcher) = launcher_of_entity(&self.world, entity, hands) else {
            self.part_states.remove(&entity.id);
            return;
        };
        let Some(start) = launcher.start_states() else {
            self.part_states.remove(&entity.id);
            return;
        };
        let states = self.part_states.entry(entity.id).or_insert(start);
        // A part the launcher no longer declares is no longer kept; a state it no longer
        // holds is where it starts.
        states.retain(|role, _| launcher.part(*role).is_some());
        if let Some(before) = before {
            for (role, state) in before {
                if let Some((_, declared)) = launcher.part(*role)
                    && declared.contains_key(state)
                {
                    states.insert(*role, state.clone());
                }
            }
        }
        for role in PartRole::ALL {
            if launcher.part(role).is_some()
                && let Some(state) = launcher.start_states().and_then(|s| s.get(&role).cloned())
            {
                states.entry(role).or_insert(state);
            }
        }
        // At the start of a world the selector lever is where the launcher's first fire mode
        // puts it, when the launcher has modes and the lever a state of that mode; `at_start`
        // stands for a launcher without modes or without that state, and at a take-over the
        // lever is where it was.
        if before.is_none() && launcher.fire_modes.is_some() {
            let mode = Settings::new(launcher).mode(launcher);
            parts::follow_selector(&mut self.part_states, entity.id, launcher, mode);
        }
    }

    /// Notes what launcher `id` did in `tick`, with the round it named for it (if any).
    fn record(
        &mut self,
        id: EntityId,
        tick: u64,
        fired: combat::Fired,
        point: [f64; 3],
        round: Option<String>,
    ) {
        self.record_shots(Shots {
            entity: id,
            tick,
            fired,
            point,
            selector: None,
            round,
            mount: false,
        });
    }

    /// Notes what a launcher did, for the host ([`Self::take_fired`]).
    fn record_shots(&mut self, shots: Shots) {
        // The latest shot stands for the period, and so does a dry pull that cycles an inert
        // round out (it takes a round off the magazine as a shot does); a pull on an empty
        // magazine is told only while nothing was fired since the host last asked.
        if shots.fired.fires() || shots.round.is_some() || !self.fired.contains_key(&shots.entity) {
            self.fired.insert(shots.entity, shots);
        }
    }

    /// What the host was last told of launcher `id` ([`Self::take_fired`] hands it over
    /// later): its latest shot, or else its pull on an empty magazine.
    pub fn last_shot(&self, id: EntityId) -> Option<&Shots> {
        self.fired.get(&id)
    }

    /// What the host is not told of yet, over every launcher, by entity: the shots `sim.fire`
    /// fired in the tick the world stands on, which the next step reports. A picture taken
    /// before that step shows them.
    pub fn shots_pending(&self) -> impl Iterator<Item = &Shots> {
        self.fired.values()
    }

    /// The ammunition the launcher of `id` fires next out of its magazine, when it names a
    /// round for it and the magazine has one: the id in its catalog. `None` for a launcher
    /// that names none, an empty magazine, or an entity without a launcher in the running
    /// world. The same round [`gamecraft_world::round_at`] gives for the magazine's count.
    pub fn next_round(&self, id: EntityId) -> Option<&str> {
        if let Some(weapon) = self.weapon_for(id)
            && self.world.entity(weapon).is_some_and(Entity::is_fed)
        {
            return self.weapon_front(weapon);
        }
        self.next_round_of(id)
            .and_then(|(launcher, index)| gamecraft_world::round_at(launcher, index))
    }

    /// The card of the next shot of the launcher that acts for `id`, as the simulation
    /// flies it ([`gamecraft_sim::combat::Card`]): the round its magazine names next, at the
    /// launcher's barrel, else its own round at it; where that round flies nothing (a blank, an
    /// inert round, one without a card) or the magazine is empty, the launcher's own. `None`
    /// when no launcher acts for the entity. Its speed is what `query.aim` solves with and
    /// `sim.state` says as `muzzle_velocity_mps`.
    pub fn next_card(&self, id: EntityId) -> Option<combat::Card> {
        let launcher = self.launcher_of(id)?;
        let index = self.next_round_of(id).map_or(0, |(_, index)| index);
        Some(combat::shot_card(self.world(), launcher, index))
    }

    /// The speed the next shot of the launcher that acts for `id` leaves its barrel at,
    /// metres per second ([`Self::next_card`]); `None` when no launcher acts for the entity.
    pub fn shot_velocity_mps(&self, id: EntityId) -> Option<f64> {
        self.next_card(id).map(|card| card.muzzle_velocity_mps)
    }

    /// The launcher of `id` and the index of its magazine's next round, when it has a round.
    fn next_round_of(&self, id: EntityId) -> Option<(&Launcher, u32)> {
        let launcher = self.launcher_of(id)?;
        let magazine = self.magazine_of(id)?;
        (magazine.left > 0).then(|| (launcher, magazine.next_round(launcher)))
    }

    /// What the host is told when the selector lever of launcher `id` moved to the fire mode
    /// `mode` in `tick` ([`combat::Fired::SELECTOR`]): told like a pull on an empty magazine,
    /// only while nothing was fired since the host last asked.
    fn selector_shots(id: EntityId, tick: u64, mode: FireMode, point: [f64; 3]) -> Shots {
        Shots {
            entity: id,
            tick,
            fired: combat::Fired::SELECTOR,
            point,
            selector: Some(mode),
            round: None,
            mount: false,
        }
    }

    /// Ticks stepped since the start.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Whether a move is pending: an input record stored since the last tick changed into one
    /// that is not [`Input::is_idle`] (a button pressed, an axis moved), or a host said so
    /// with [`Sim::note_move`]. A turn-based world steps a tick for it and for nothing else
    /// (`docs/design/turns.md`). An idle record (a button let go, a look alone) is not a move.
    /// The flag is not part of the state hash.
    pub fn move_pending(&self) -> bool {
        self.move_pending
    }

    /// Says that the record just stored for a character is a move, though it is the one
    /// already stored: a host that sends a held button again asks for a new move (the engine
    /// does it for a `sim.input` that names a control and leaves a record that is not
    /// [`Input::is_idle`]).
    pub fn note_move(&mut self) {
        self.move_pending = true;
    }

    /// Simulated seconds since the start: `tick * DT`.
    pub fn time_s(&self) -> f64 {
        self.tick as f64 * DT
    }

    /// How wet the ground is, 0 (dry) to 1 (soaked): what a tyre's grip reads in place of the
    /// rain ([`gamecraft_world::Environment::ground_wetness`] of the running world). A world
    /// loads as wet as it rains, and every tick moves it towards the rain at the world's
    /// rates (`design/vehicle-dynamics.md`, *Step 2*).
    pub fn wetness(&self) -> f64 {
        self.world.environment.ground_wetness()
    }

    /// The wetness of the ground while it differs from the rain: what the state hash writes
    /// and `sim.state` lists. `None` where the ground is as wet as it rains, as in every world
    /// of steady rain, whose hash is the one it always had.
    pub fn wetness_apart_from_rain(&self) -> Option<f64> {
        wetness::apart_from_rain(&self.world.environment)
    }

    /// The record the simulation stores for `input` of the character `id`
    /// ([`Sim::set_input`]): checked, and within its ranges as `set_input` brings it.
    /// `forward` and `right` are brought onto the unit disc, `yaw_deg` is wrapped into 0 to
    /// 360, the pitch, the lean, the stance's height, the head's yaw and pitch and the pace
    /// are clamped to theirs, and an action that is 0 is off. Nothing is stored; what depends
    /// on the character's state (the weapon a press names, its kit, the seat it sits in)
    /// `set_input` checks when it stores. A host that keeps a record for a tick to come, as a
    /// peer of a session does, keeps this one: given again, it is what the tick would have
    /// anyway, not a change every time the simulation stored it otherwise than it was given
    /// (2026-12-21: a held action of 0 made a new record every few ticks).
    pub fn tidied_input(&self, id: EntityId, input: &Input) -> Result<Input, SimError> {
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if entity.character().is_none() {
            return Err(SimError::NotACharacter(id));
        }
        for (field, value) in [
            ("forward", input.forward),
            ("right", input.right),
            ("yaw_deg", input.yaw_deg),
            ("pitch_deg", input.pitch_deg),
        ] {
            if !value.is_finite() {
                return Err(SimError::BadInput(format!(
                    "`{field}` of the input for entity {id} is {value}; it must be a finite \
                     number ({})",
                    if field == "yaw_deg" {
                        "degrees, any value; it is wrapped into 0 to 360"
                    } else if field == "pitch_deg" {
                        "degrees up from level, -89 to 89"
                    } else {
                        "-1 to 1; longer (forward, right) pairs are scaled onto the unit disc"
                    }
                )));
            }
        }
        match input.face {
            Some(Face::Point([x, z])) if !(x.is_finite() && z.is_finite()) => {
                return Err(SimError::BadInput(format!(
                    "`face` of the input for entity {id} is [{x}, {z}]; it must be a point \
                     [x, z] of finite metres"
                )));
            }
            Some(Face::Entity { id: target, .. }) if self.world.entity(target).is_none() => {
                return Err(SimError::NoEntity(target));
            }
            _ => {}
        }
        for (field, value, valid) in [
            ("lean", input.lean, "-1 to 1; further is clamped to it"),
            (
                "stance_height",
                input.stance_height,
                "0 to 1 within the stance; further is clamped to it",
            ),
            (
                "head_yaw_deg",
                input.head_yaw_deg,
                "degrees from the body's facing; a turn beyond what the stance allows is \
                 clamped to it",
            ),
            (
                "head_pitch_deg",
                input.head_pitch_deg,
                "degrees up from level, -89 to 89",
            ),
            (
                "pace",
                input.pace,
                "a share of the walking speed, 0.25 to 1; further is clamped to it",
            ),
        ] {
            if !value.is_finite() {
                return Err(SimError::BadInput(format!(
                    "`{field}` of the input for entity {id} is {value}; it must be a finite \
                     number ({valid})"
                )));
            }
        }
        let actions = actions::clean(&input.actions).map_err(SimError::BadInput)?;
        for (field, value) in [
            ("stance_adjust", input.stance_adjust),
            ("lean_adjust", input.lean_adjust),
            ("pace_adjust", input.pace_adjust),
            ("zero_adjust", input.zero_adjust),
        ] {
            if !(-1..=1).contains(&value) {
                return Err(SimError::BadInput(format!(
                    "`{field}` of the input for entity {id} is {value}; it must be -1, 0 or 1"
                )));
            }
        }
        let (forward, right) = clamp_to_disc(input.forward, input.right);
        let record = Input {
            forward,
            right,
            yaw_deg: wrap_deg(input.yaw_deg),
            pitch_deg: input.pitch_deg.clamp(-MAX_PITCH_DEG, MAX_PITCH_DEG),
            stance_height: if input.stance_height.is_finite() {
                input.stance_height.clamp(0.0, 1.0)
            } else {
                1.0
            },
            lean: if input.lean.is_finite() {
                input.lean.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            head_yaw_deg: if input.head_yaw_deg.is_finite() {
                input
                    .head_yaw_deg
                    .clamp(-stance::HEAD_YAW_LIMIT_DEG, stance::HEAD_YAW_LIMIT_DEG)
            } else {
                0.0
            },
            head_pitch_deg: if input.head_pitch_deg.is_finite() {
                input.head_pitch_deg.clamp(-MAX_PITCH_DEG, MAX_PITCH_DEG)
            } else {
                0.0
            },
            pace: if input.pace.is_finite() {
                pace::clamp(input.pace)
            } else {
                pace::DEFAULT
            },
            actions,
            ..input.clone()
        };
        Ok(record)
    }

    /// Stores the input of a character; it holds until replaced. The record stored is
    /// [`Sim::tidied_input`] of it: `forward` and `right` on the unit disc, `yaw_deg`
    /// wrapped and `pitch_deg` clamped to [`MAX_PITCH_DEG`]; a non-finite field (or `face`
    /// point) or a `face` entity that does not exist is an error. A held `face` turns the
    /// stored input at once, and again every tick. A character with a behaviour is taken
    /// over: its behaviour stops deciding until [`Sim::release`].
    pub fn set_input(&mut self, id: EntityId, input: Input) -> Result<(), SimError> {
        let behaves = self
            .world
            .entity(id)
            .is_some_and(|entity| entity.behaviour().is_some());
        let record = self.tidied_input(id, &input)?;
        // A press of `weapon` names a slot the character carries, by name or by index; a
        // character with a plain launcher carries nothing to switch.
        if let Some(ask) = &input.weapon {
            self.check_switch(id, ask)?;
        }
        self.check_kit_input(id, &input)?;
        self.check_seat_input(id, &input)?;
        // An input of a driver's own ends its order to drive ([`drive`]): the input drives.
        self.drives.remove(&id);
        let before = self.inputs.get(&id).map(Input::buttons);
        // A move for a turn-based world: the record's controls changed into ones that are
        // not all off. A host that sends a held button again for a new move says so with
        // [`Sim::note_move`].
        self.move_pending |= self
            .inputs
            .get(&id)
            .is_none_or(|old| !old.same_controls(&record))
            && !record.is_idle();
        self.inputs.insert(id, record);
        if behaves {
            self.taken_over.insert(id);
        }
        let after = self.inputs.get(&id).map(Input::buttons);
        self.note_presses(id, before, after);
        self.turn(id);
        Ok(())
    }

    /// Notes the presses made as the stored input of `id` went from the buttons `before` to
    /// `after`: each that turned on reaches the next tick ([`Sim::presses`]).
    fn note_presses(&mut self, id: EntityId, before: Option<[bool; 3]>, after: Option<[bool; 3]>) {
        let (Some(before), Some(after)) = (before, after) else {
            return;
        };
        let rose: Vec<usize> = before
            .iter()
            .zip(after.iter())
            .enumerate()
            .filter_map(|(i, (was, now))| (*now && !*was).then_some(i))
            .collect();
        if rose.is_empty() {
            return;
        }
        let latched = self.presses.entry(id).or_insert([false; 3]);
        for (button, latched) in latched.iter_mut().enumerate() {
            if rose.contains(&button) {
                *latched = true;
            }
        }
    }

    /// The vehicle a sender of a press drives: itself when it is a vehicle, else the vehicle
    /// of its seat. The press of a seat's occupant that is down reaches nothing: its seat
    /// asks nothing ([`seats`]).
    fn pressed_vehicle(&self, sender: EntityId) -> Option<EntityId> {
        if self.vehicle_inputs.contains_key(&sender) {
            return Some(sender);
        }
        let seated = self.seated(sender)?;
        if self.world.entity(sender).is_some_and(Entity::is_down) {
            return None;
        }
        Some(seated.vehicle)
    }

    /// Turns the input of `id` towards what it holds in `face`, if anything (see the crate
    /// docs, *Facing*).
    fn turn(&mut self, id: EntityId) {
        let Some(input) = self.inputs.get(&id).cloned() else {
            return;
        };
        let Some(face) = input.face else {
            return;
        };
        if matches!(face, Face::Entity { pitch: true, .. }) {
            // Before `me` is borrowed: the elevation of the launcher's zero is solved and kept.
            let zero = self.zero_in_use(id);
            self.cached_elevation(zero);
        }
        let Some(me) = self.world.entity(id) else {
            return;
        };
        if me.is_down() {
            return;
        }
        let (to, pitch) = match face {
            Face::Point([x, z]) => ([x, me.position[1], z], false),
            Face::Entity { id: target, pitch } => match self.world.entity(target) {
                Some(t) => (self.aim_point(t), pitch),
                None => return,
            },
        };
        let mut turned = input.clone();
        if let Some(yaw) = behaviour::yaw_towards(me.position, to) {
            turned.yaw_deg = yaw;
        }
        if pitch && let Some(launcher) = launcher_in(&self.world, self.slot_in_hands(id), id) {
            let from = self.bore(me, launcher, &self.posture_or_default(id));
            // The allowance is the bore's; a zero already raises the bore over the look.
            let elevation = self.zero_elevation_deg(id, launcher);
            turned.pitch_deg =
                behaviour::aim_pitch_deg(from, to, launcher.own_muzzle_velocity_mps()) - elevation;
        }
        if turned != input {
            self.inputs.insert(id, turned);
        }
    }

    /// Every input holding a `face` turns, in id order.
    fn turn_all(&mut self) {
        let facing: Vec<EntityId> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.face.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in facing {
            self.turn(id);
        }
    }

    /// Hands a character taken over by [`Sim::set_input`] back to its behaviour, which decides
    /// again from the next tick. Releasing a character that is not taken over changes nothing.
    pub fn release(&mut self, id: EntityId) -> Result<(), SimError> {
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if entity.character().is_none() {
            return Err(SimError::NotACharacter(id));
        }
        self.taken_over.remove(&id);
        Ok(())
    }

    /// Whether an agent's input took over this character's behaviour.
    pub fn is_taken_over(&self, id: EntityId) -> bool {
        self.taken_over.contains(&id)
    }

    /// Starts the timer `id` again from its whole `duration_s`, rounded to whole ticks and
    /// never less than one: it elapses (a `timer` event) when the simulation reaches the tick
    /// `duration_s` from now, which is returned. A running timer starts over; an elapsed or
    /// stopped one runs again. An error when the running world has no such timer.
    pub fn start_timer(&mut self, id: &str) -> Result<u64, SimError> {
        let duration_s = self
            .world
            .timer(id)
            .map(|t| t.duration_s)
            .ok_or_else(|| SimError::NoTimer(id.to_string()))?;
        let ticks = ((duration_s * f64::from(TICK_HZ)).round() as u64).max(1);
        let ends_tick = self.tick.saturating_add(ticks);
        self.timers
            .insert(id.to_string(), TimerRun::Running { ends_tick });
        Ok(ends_tick)
    }

    /// Stops the timer `id`: it counts no longer and gives no event. Stopping a timer that
    /// does not run changes nothing. An error when the running world has no such timer.
    pub fn stop_timer(&mut self, id: &str) -> Result<(), SimError> {
        if self.world.timer(id).is_none() {
            return Err(SimError::NoTimer(id.to_string()));
        }
        self.timers.remove(id);
        Ok(())
    }

    /// Where the countdown of the timer `id` stands: `None` when it is not running and did
    /// not elapse since it was last started.
    pub fn timer_run(&self, id: &str) -> Option<TimerRun> {
        self.timers.get(id).copied()
    }

    /// Every timer that was started and not stopped since, with its countdown, by id.
    pub fn timers_run(&self) -> impl Iterator<Item = (&str, TimerRun)> + '_ {
        self.timers.iter().map(|(id, run)| (id.as_str(), *run))
    }

    /// The behaviour state of a character, `None` without a behaviour.
    pub fn brain(&self, id: EntityId) -> Option<&Brain> {
        self.brains.get(&id)
    }

    /// Every behaviour's state, in id order.
    pub fn brains(&self) -> impl Iterator<Item = (EntityId, &Brain)> {
        self.brains.iter().map(|(id, b)| (*id, b))
    }

    /// What the character's behaviour knows and feels while it plays ([`ai`]): its knowledge
    /// of every enemy, its alertness, its stress and how settled its aim is. `None` while
    /// nothing runs, for a character without a behaviour, and for one whose behaviour sets
    /// none of the skill numbers (then it knows an enemy at first sight and feels nothing).
    pub fn ai(&self, id: EntityId) -> Option<&Ai> {
        self.brains.get(&id).and_then(|b| b.ai.as_ref())
    }

    /// The bounding overwatch of the team `team` (the entity carrying its `team` component)
    /// as the last tick left it ([`teams`]): `None` before the first tick and for a team
    /// without a member that acts.
    pub fn overwatch(&self, team: EntityId) -> Option<Overwatch> {
        self.teams.get(&team).map(|m| m.overwatch)
    }

    /// Every team of the running world with a member that acts, by the id of its entity, with
    /// its overwatch as the last tick left it ([`Sim::overwatch`]).
    pub fn teams(&self) -> impl Iterator<Item = (EntityId, Overwatch)> + '_ {
        self.teams.iter().map(|(id, mind)| (*id, mind.overwatch))
    }

    /// The members of the team `team` that acted at the last tick, by id, and who led: as
    /// [`Sim::overwatch`] reads them.
    pub fn team_members(&self, team: EntityId) -> Option<(Vec<EntityId>, EntityId)> {
        self.teams.get(&team).map(|m| (m.members.clone(), m.leader))
    }

    /// The follower the leader of the team `team` waits for, out of contact, and since which
    /// tick ([`teams::waiting`]): `None` while it leads on, before the first tick and for a
    /// team without a member that acts.
    pub fn waiting_for(&self, team: EntityId) -> Option<teams::WaitingFor> {
        self.teams.get(&team).and_then(|m| m.waiting)
    }

    /// What the worker `id` does with the task it holds, as the last tick left it
    /// ([`tasks`]): `None` before the first tick, and while it holds no task.
    pub fn task_mind(&self, id: EntityId) -> Option<&TaskMind> {
        self.task_minds.get(&id)
    }

    /// Every worker that holds a task, in id order, with what it does ([`Sim::task_mind`]).
    pub fn task_minds(&self) -> impl Iterator<Item = (EntityId, &TaskMind)> {
        self.task_minds.iter().map(|(id, m)| (*id, m))
    }

    /// The workers of the running world, in id order ([`tasks`]).
    pub fn workers(&self) -> &[EntityId] {
        &self.workers
    }

    /// How many workers hold the task on the entity `id`, as the last tick left it.
    pub fn task_claims(&self, id: EntityId) -> u32 {
        u32::try_from(self.task_minds.values().filter(|m| m.target == id).count())
            .unwrap_or(u32::MAX)
    }

    /// Whether the task on the entity `id` is used up: a worker finished it, it does not
    /// repeat, and its component has not changed since ([`tasks`]).
    pub fn is_task_done(&self, id: EntityId) -> bool {
        self.tasks_done.contains_key(&id)
    }

    /// Until which tick nobody takes the task on the entity `id`: `None` when it is not
    /// stalled ([`tasks`]).
    pub fn task_stalled_until(&self, id: EntityId) -> Option<u64> {
        self.tasks_stalled
            .get(&id)
            .copied()
            .filter(|until| *until > self.tick)
    }

    /// The state of the entity's own `launcher` component, `None` without one (a character
    /// that carries `weapons` has none: [`Sim::magazine_of`] and [`Sim::slot_magazine`]).
    pub fn magazine(&self, id: EntityId) -> Option<&Magazine> {
        self.magazines.get(&id)
    }

    /// The launcher that acts for the entity `id` while the world plays ([`weapons`] docs):
    /// its own `launcher`, or for a character that carries `weapons` the launcher of the slot
    /// in its hands ([`Sim::carried`]); `None` when it has neither. What its shots, its
    /// magazine, its fire mode, its zero and `query.aim` are those of.
    pub fn launcher_of(&self, id: EntityId) -> Option<&Launcher> {
        if let Some(at) = self.mount_at(id) {
            return self
                .world
                .entity(at.vehicle)
                .and_then(|e| e.vehicle())
                .and_then(|v| v.seats.get(at.seat))
                .and_then(|seat| seat.mount.as_ref())
                .map(|mount| &mount.launcher);
        }
        launcher_in(&self.world, self.slot_in_hands(id), id)
    }

    /// The slot in the hands of the entity `id` where the simulation keeps it (`None`: the
    /// document's `active`, or no `weapons`).
    fn slot_in_hands(&self, id: EntityId) -> Option<usize> {
        self.carried.get(&id).map(|kept| kept.active)
    }

    /// The slot in the hands of a character that carries `weapons`: where a switch put it,
    /// else the document's `active`.
    fn active_slot(&self, id: EntityId, weapons: &gamecraft_world::Weapons) -> usize {
        self.carried
            .get(&id)
            .map_or(weapons.active, |kept| kept.active)
    }

    /// The slot of the `weapons` the entity `id` carries that is in its hands while the world
    /// plays: the document's `active` until a switch moves it ([`Sim::carried`]); `None` for
    /// an entity without `weapons`.
    pub fn weapon_in_hands(&self, id: EntityId) -> Option<&gamecraft_world::WeaponSlot> {
        let weapons = self.world.entity(id)?.weapons()?;
        weapons.slots.get(self.active_slot(id, weapons))
    }

    /// The weapons a character carries while the world plays ([`weapons`] docs): the slot
    /// in its hands and the switch under way, if any; `None` without a `weapons` component.
    pub fn carried(&self, id: EntityId) -> Option<Carried> {
        let weapons = self.world.entity(id)?.weapons()?;
        let active = self.active_slot(id, weapons);
        Some(Carried {
            active,
            switching: self.carried.get(&id).and_then(|kept| kept.switching),
        })
    }

    /// The carried weapons of characters, in entity order.
    pub fn carried_weapons(&self) -> impl Iterator<Item = (EntityId, Carried)> + '_ {
        self.slotted
            .iter()
            .filter_map(|&id| self.carried(id).map(|state| (id, state)))
    }

    /// The state of the launcher of the character's slot `slot`: as the simulation keeps it,
    /// else as it starts (full and ready, as a slot never drawn is). `None` when the entity
    /// is not a character that carries that slot.
    pub fn slot_magazine(&self, id: EntityId, slot: usize) -> Option<Magazine> {
        let launcher = &self.world.entity(id)?.weapons()?.slots.get(slot)?.launcher;
        Some(
            self.slot_magazines
                .get(&weapons::key_of(id, slot)?)
                .copied()
                .unwrap_or_else(|| Magazine::full(launcher)),
        )
    }

    /// The state of the launcher that acts for the entity `id` ([`Sim::launcher_of`]): the
    /// rounds left, the shots fired and how long it waits; for a slot never drawn, as it
    /// starts. `None` without a launcher to act.
    pub fn magazine_of(&self, id: EntityId) -> Option<Magazine> {
        let entity = self.world.entity(id)?;
        if let Some(at) = self.mount_at(id) {
            return self.mounts.get(&at).map(|state| state.magazine);
        }
        if let Some(weapon) = self.weapon_for(id) {
            return self.weapon_magazine(weapon, id);
        }
        if let Some(weapons) = entity.weapons() {
            return self.slot_magazine(id, self.active_slot(id, weapons));
        }
        let launcher = entity.launcher()?;
        Some(
            self.magazines
                .get(&id)
                .copied()
                .unwrap_or_else(|| Magazine::full(launcher)),
        )
    }

    /// Where the launcher that acts for `id` keeps its state ([`Keeping`]); `None` when
    /// nothing acts for it.
    fn acting_slot(&self, id: EntityId) -> Option<Keeping> {
        keeping_of(&self.world, self.world.entity(id)?, self.slot_in_hands(id))
    }

    /// The magazine kept for the launcher of `id` that acts ([`Sim::acting_slot`]), `None`
    /// when nothing is kept (a slot never drawn).
    fn magazine_kept(&self, id: EntityId, keeping: Keeping) -> Option<Magazine> {
        match keeping {
            Keeping::Own => self.magazines.get(&id).copied(),
            Keeping::Slot(slot) => self
                .slot_magazines
                .get(&weapons::key_of(id, slot)?)
                .copied(),
            Keeping::Item(weapon) => self.item_magazines.get(&weapon).copied(),
        }
    }

    /// Starts the reload of the launcher that acts for the character `id` as a magazine's
    /// (`docs/design/ballistics.md`, *A reload*): a plain `launcher`'s, a `weapons` slot's,
    /// or a held item's without a magazine well (one with a well takes magazines,
    /// [`kit`] docs). With rounds left the reload takes `reload_s` and tops the magazine up;
    /// empty, `reload_empty_s` (else `reload_s`), never less than `rate_s`, as the reload
    /// after the last round does. Nothing fires until it is done, `sim.state` says how far
    /// it is ([`carry::Reload`]), and a press changes nothing while one is under way, while
    /// a switch is, or when the magazine is full (`manual`); a character that is down
    /// reloads nothing. Rounds come from what the carrier has: without an inventory, as many
    /// as the magazine takes.
    fn reload_magazine(&mut self, id: EntityId, manual: bool) {
        if !self
            .world
            .entity(id)
            .is_some_and(|entity| !entity.is_down())
        {
            return;
        }
        if self.kit_busy(id)
            || self
                .carried(id)
                .is_some_and(|kept| kept.switching.is_some())
        {
            return;
        }
        let Some(keeping) = self.acting_slot(id) else {
            return;
        };
        let Some(launcher) = launcher_in(&self.world, self.slot_in_hands(id), id) else {
            return;
        };
        // A weapon held as an item with a magazine well is the fed weapons' business.
        if matches!(keeping, Keeping::Item(weapon) if self.world.entity(weapon).is_some_and(Entity::is_fed))
        {
            return;
        }
        let Some(mut magazine) = self.magazine_kept(id, keeping) else {
            return;
        };
        if magazine.reloading || (manual && magazine.left >= launcher.magazine) {
            return;
        }
        let seconds = if magazine.left == 0 {
            combat::empty_reload_s(launcher).max(launcher.rate_s)
        } else {
            launcher.reload_s
        };
        magazine.reloading = true;
        magazine.ready_in_s = seconds;
        self.put_magazine(id, keeping, magazine, false);
    }

    /// Keeps `magazine` for the launcher of `id` that acts; a slot's (`fresh`: as it
    /// started, [`weapons::is_fresh`]) is kept only while it is not.
    fn put_magazine(&mut self, id: EntityId, keeping: Keeping, magazine: Magazine, fresh: bool) {
        match keeping {
            Keeping::Own => {
                self.magazines.insert(id, magazine);
            }
            Keeping::Slot(slot) => {
                if let Some(key) = weapons::key_of(id, slot) {
                    if fresh {
                        self.slot_magazines.remove(&key);
                    } else {
                        self.slot_magazines.insert(key, magazine);
                    }
                }
            }
            Keeping::Item(weapon) => {
                if fresh {
                    self.item_magazines.remove(&weapon);
                } else {
                    self.item_magazines.insert(weapon, magazine);
                }
            }
        }
    }

    /// The settings kept for the launcher of `id` that acts: the ones an input set or a
    /// trigger counts, `None` while none is.
    fn settings_kept(&self, id: EntityId, keeping: Keeping) -> Option<Settings> {
        match keeping {
            Keeping::Own => self.settings.get(&id).copied(),
            Keeping::Slot(slot) => self.slot_settings.get(&weapons::key_of(id, slot)?).copied(),
            Keeping::Item(weapon) => self.item_settings.get(&weapon).copied(),
        }
    }

    /// Keeps `settings` for the launcher of `id` that acts.
    fn put_settings(&mut self, id: EntityId, keeping: Keeping, settings: Settings) {
        match keeping {
            Keeping::Own => {
                self.settings.insert(id, settings);
            }
            Keeping::Slot(slot) => {
                if let Some(key) = weapons::key_of(id, slot) {
                    self.slot_settings.insert(key, settings);
                }
            }
            Keeping::Item(weapon) => {
                self.item_settings.insert(weapon, settings);
            }
        }
    }

    /// Whether the `weapon` press `ask` names a slot the character `id` carries: refused, as
    /// a sentence naming the press, the character and the slots, when it does not, and when
    /// the character has no `weapons` to switch.
    fn check_switch(&self, id: EntityId, ask: &Switch) -> Result<(), SimError> {
        let who = match self.world.entity(id).map(|entity| entity.name.as_str()) {
            Some(name) if !name.is_empty() => format!("{id} (\"{name}\")"),
            _ => format!("{id}"),
        };
        let Some(weapons) = self.world.entity(id).and_then(Entity::weapons) else {
            return Err(SimError::BadInput(format!(
                "`weapon` of the input for entity {who} asks for {}, but the entity has no \
                 `weapons` component, so it carries nothing to switch; give it one with \
                 entity.set_component",
                ask.name()
            )));
        };
        let names: Vec<&str> = weapons
            .slots
            .iter()
            .map(|slot| slot.name.as_str())
            .collect();
        match ask {
            Switch::Next | Switch::Previous => Ok(()),
            Switch::Slot(SlotAsk::Name(name)) if weapons.index_of(name).is_some() => Ok(()),
            Switch::Slot(SlotAsk::Index(index)) if weapons.slots.get(*index).is_some() => Ok(()),
            Switch::Slot(SlotAsk::Name(name)) => Err(SimError::BadInput(format!(
                "`weapon` of the input for entity {who} names the slot `{name}`, which it does \
                 not carry; its slots are {}",
                names
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
            Switch::Slot(SlotAsk::Index(index)) => Err(SimError::BadInput(format!(
                "`weapon` of the input for entity {who} is the slot {index}; it carries {} \
                 slots, 0 to {}",
                weapons.slots.len(),
                weapons.slots.len().saturating_sub(1)
            ))),
        }
    }

    /// The `weapon` press `ask` of the character `id`, taken this tick: the slot in the hands
    /// becomes the one asked (the next, the previous, or the one named) from this tick on, the
    /// switch takes the slot drawn's `switch_s` during which nothing fires, the reload of the
    /// slot put away is cancelled, and the event says who and the two slots by name. Nothing
    /// (and no event) for the slot already in the hands, a character that is down or one
    /// without `weapons`.
    fn switch_weapon(&mut self, id: EntityId, ask: &Switch) -> Option<EventKind> {
        let entity = self.world.entity(id).filter(|e| !e.is_down())?;
        let weapons = entity.weapons()?;
        let from = self.active_slot(id, weapons);
        let to = match ask {
            Switch::Next => weapons.next_index(from),
            Switch::Previous => weapons.previous_index(from),
            Switch::Slot(SlotAsk::Name(name)) => weapons.index_of(name.as_str())?,
            Switch::Slot(SlotAsk::Index(index)) => {
                weapons.slots.get(*index)?;
                *index
            }
        };
        if to == from {
            return None;
        }
        let ticks_total = weapons::switch_ticks(weapons.slots.get(to)?.switch_s);
        let from_name = weapons.slots.get(from)?.name.clone();
        let to_name = weapons.slots.get(to)?.name.clone();
        let parts = self
            .part_clips()
            .into_iter()
            .find_map(|(entity, parts)| (entity == id).then_some(parts))
            .unwrap_or_default();
        let nodes = self.out_nodes().remove(&id).unwrap_or_default();
        if parts.is_empty() && nodes.is_empty() {
            self.switch_parts.remove(&id);
        } else {
            self.switch_parts.insert(id, (parts, nodes));
        }
        let carried = self.carried.entry(id).or_insert(Carried {
            active: from,
            switching: None,
        });
        carried.active = to;
        carried.switching = Some(Switching {
            from,
            to,
            ticks_left: ticks_total,
            ticks_total,
        });
        // The reload of the slot put away is cancelled: it starts again once that slot is
        // drawn empty ([`Sim::count_switches`]).
        if let Some(key) = weapons::key_of(id, from)
            && let Some(magazine) = self.slot_magazines.get_mut(&key)
            && magazine.reloading
        {
            magazine.reloading = false;
            magazine.ready_in_s = 0.0;
        }
        // The held parts are the slot drawn's from now on.
        self.draw_parts(id, to);
        Some(EventKind::Weapon {
            who: id,
            from: from_name,
            to: to_name,
        })
    }

    /// The held parts of the character `id` become those of the slot `slot` it draws
    /// ([`Sim::switch_weapon`]): started where the slot's launcher declares they start, as
    /// what the slot keeps of its magazine says (the cover open where it has fired, the bolt
    /// back where the magazine is empty), and the selector lever at that slot's fire mode
    /// ([`Sim::fire_mode`]: the one an input stepped it to, else its first). The parts of the
    /// slot put away are not kept: a part `launcher.part` set is where it started again once
    /// the slot is drawn again. A slot whose launcher declares no held part has none.
    fn draw_parts(&mut self, id: EntityId, slot: usize) {
        let Some(launcher) = self
            .world
            .entity(id)
            .and_then(Entity::weapons)
            .and_then(|weapons| weapons.slots.get(slot))
            .map(|carried| &carried.launcher)
        else {
            return;
        };
        let Some(mut states) = launcher.start_states() else {
            self.part_states.remove(&id);
            return;
        };
        let magazine = self.slot_magazine(id, slot);
        if launcher.part(PartRole::Cover).is_some()
            && magazine.as_ref().is_some_and(|m| m.shots > 0)
        {
            states.insert(PartRole::Cover, Part::OPEN.to_string());
        }
        if launcher.part(PartRole::Bolt).is_some() && magazine.as_ref().is_some_and(|m| m.left == 0)
        {
            states.insert(PartRole::Bolt, Part::BACK.to_string());
        }
        let mode = self
            .settings_kept(id, Keeping::Slot(slot))
            .unwrap_or_else(|| Settings::new(launcher))
            .mode(launcher);
        self.part_states.insert(id, states);
        parts::follow_selector(&mut self.part_states, id, launcher, mode);
    }

    /// One tick of every switch under way: the last tick of one puts the slot drawn in the
    /// hands, and a slot drawn empty starts its reload then (its reload was cancelled when it
    /// was put away; a launcher always reloads when it is empty), said for the picture. The
    /// slot in the hands is kept only while it is not the document's `active` or a switch
    /// runs: back on the document's word, nothing is kept (or hashed) for it.
    fn count_switches(&mut self) {
        let done: Vec<EntityId> = self
            .carried
            .iter()
            .filter(|(_, kept)| kept.switching.is_some_and(|s| s.ticks_left <= 1))
            .map(|(id, _)| *id)
            .collect();
        for kept in self.carried.values_mut() {
            if let Some(switching) = &mut kept.switching {
                switching.ticks_left = switching.ticks_left.saturating_sub(1);
            }
        }
        self.switch_parts.retain(|id, _| {
            self.carried
                .get(id)
                .and_then(|c| c.switching)
                .is_some_and(|s| s.progress() < 0.5)
        });
        for id in done {
            // Over from this tick on, whatever the document says of the slots now.
            let Some(kept) = self.carried.get_mut(&id) else {
                continue;
            };
            let Some(switching) = kept.switching.take() else {
                continue;
            };
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let Some(launcher) = entity
                .weapons()
                .and_then(|weapons| weapons.slots.get(switching.to))
                .map(|slot| &slot.launcher)
            else {
                continue;
            };
            let Some(key) = weapons::key_of(id, switching.to) else {
                continue;
            };
            let mut magazine = self
                .slot_magazines
                .get(&key)
                .copied()
                .unwrap_or_else(|| Magazine::full(launcher));
            if magazine.left == 0 && !magazine.reloading {
                magazine.reloading = true;
                magazine.ready_in_s = launcher.reload_s.max(launcher.rate_s);
                let point = self.bore(entity, launcher, &self.posture_or_default(id));
                self.slot_magazines.insert(key, magazine);
                self.record(
                    id,
                    self.tick.saturating_add(1),
                    combat::Fired::RELOAD,
                    point,
                    None,
                );
            }
        }
        // Back on the document's word with no switch running: nothing is kept.
        self.carried.retain(|id, kept| {
            kept.switching.is_some()
                || !self
                    .world
                    .entity(*id)
                    .and_then(Entity::weapons)
                    .is_some_and(|weapons| weapons.active == kept.active)
        });
    }

    /// The projectiles in flight, in id order.
    pub fn projectiles(&self) -> &[Projectile] {
        &self.projectiles
    }

    /// Puts the projectile `id` in flight at `position` with `velocity`: from the next step it
    /// flies from there, its age, card and shooter unchanged (a network server's lag
    /// compensation, `projectile.place`). A position or velocity that is not finite is
    /// refused, and so is a projectile that is not in flight.
    pub fn place_projectile(
        &mut self,
        id: u64,
        position: [f64; 3],
        velocity: [f64; 3],
    ) -> Result<(), SimError> {
        if !position
            .iter()
            .chain(velocity.iter())
            .all(|v| v.is_finite())
        {
            return Err(SimError::BadInput(
                "a round is placed at a finite position with a finite velocity".into(),
            ));
        }
        let round = self
            .projectiles
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| {
                SimError::BadInput(format!(
                    "no round {id} is in flight; sim.state lists the projectiles"
                ))
            })?;
        round.position = position;
        round.velocity = velocity;
        Ok(())
    }

    /// The running world as its sight tests take it ([`perception::Sight`]).
    fn sight(&self) -> perception::Sight<'_> {
        perception::Sight {
            world: &self.world,
            heights: self.heights.as_deref(),
            index: &self.index,
            bodies: &self.bodies,
            plants: &self.plants,
            waters: &self.water,
            revealed: &self.revealed,
            tick: self.tick,
            moment: None,
            solids: &self.solids,
        }
    }

    /// The cover query of [`cover`] in the running world: where a character (or a character
    /// standing at `ask.feet`) can take cover from `ask.threats`, best first. A read: nothing
    /// changes, the hash included.
    pub fn cover(&self, ask: &cover::CoverAsk<'_>) -> Vec<cover::CoverPoint> {
        self.cover_counted(ask).0
    }

    /// [`Sim::cover`], and what the query did ([`cover::CoverWork`]): how many places it
    /// weighed and how many rays it cast. A query of a caller's is a read: its work is not
    /// added to the run's ([`Sim::cover_rays`], [`Sim::cover_weighs`]), which count what the
    /// behaviours' queries did in the ticks.
    pub fn cover_counted(
        &self,
        ask: &cover::CoverAsk<'_>,
    ) -> (Vec<cover::CoverPoint>, cover::CoverWork) {
        let mut work = cover::CoverWork::ZERO;
        let found = cover::evaluate(
            &self.world,
            self.heights.as_deref(),
            Some(index::Standing {
                index: &self.index,
                everywhere: &self.index.standing_everywhere(&self.world),
            }),
            &self.solids,
            &self.plants,
            ask,
            &mut work,
        );
        (found, work)
    }

    /// Whether the launcher in the hands of `id` has nothing to fire: it is empty, and is being
    /// reloaded or has nothing to be reloaded from. False without a launcher, and for an empty
    /// one with a magazine at hand (the next pull reloads it).
    fn out_of_rounds(&self, id: EntityId) -> bool {
        let Some(keeping) = self.acting_slot(id) else {
            return false;
        };
        let magazine = match keeping {
            Keeping::Item(weapon) => self.weapon_magazine(weapon, id),
            _ => self.magazine_kept(id, keeping),
        };
        magazine.is_some_and(|m| m.left == 0)
            && (magazine.is_some_and(|m| m.reloading)
                || self
                    .world
                    .entity(id)
                    .is_none_or(|e| kit::pouch(&self.world, e).iter().all(|rounds| *rounds == 0)))
    }

    /// What holds now of the behaviour of `id` in its cover: which of the threats it knows see
    /// it where it is, each from where it was last known to be, and why it moves or stays
    /// ([`CoverWhy`]). `None` without a cover. A read: nothing changes, and its rays count
    /// nowhere.
    pub fn cover_now(&self, id: EntityId) -> Option<CoverNow> {
        let ai = self.ai(id)?;
        let c = ai.cover?;
        let me = self.world.entity(id)?;
        let character = me.character()?;
        let threats = ai.threats(|t| self.eye_rise(t));
        let eye = self.eye(id)?;
        let chest = self.posture_or_default(id).body_chest(
            me.position,
            me.rotation_y_deg,
            character,
            seats::place_of(&self.world, &self.bodies, id),
        );
        let standing = index::Standing {
            index: &self.index,
            everywhere: &self.index.standing_everywhere(&self.world),
        };
        let seen: Vec<&cover::Threat> = threats
            .iter()
            .filter(|t| {
                let heights = self.heights.as_deref();
                let _casting = crate::placed::casting(crate::placed::Caster::Sight);
                cover::sees_body(
                    &self.world,
                    heights,
                    standing,
                    id,
                    t,
                    [eye, chest],
                    Some(&self.solids),
                )
                .0
            })
            .collect();
        let off = |to: [f64; 3]| {
            let (dx, dz) = (to[0] - me.position[0], to[2] - me.position[2]);
            (dx * dx + dz * dz).sqrt()
        };
        let wounded_below = me
            .behaviour()
            .map_or(gamecraft_world::DEFAULT_WOUNDED_BELOW, |b| b.wounded_below);
        let wounded = me
            .health()
            .is_some_and(|h| h.max > 0.0 && h.current / h.max < wounded_below);
        let why = match c.phase {
            CoverPhase::Move { .. } => CoverWhy::ToCover,
            CoverPhase::Peek { .. } => {
                if off(c.at.peek.unwrap_or(c.at.point)) > ai::COVER_ARRIVE_M {
                    CoverWhy::StepOut
                } else {
                    CoverWhy::AtPeek
                }
            }
            CoverPhase::Hide { .. } if c.concealed() => CoverWhy::InLeaves,
            CoverPhase::Hide { .. } if c.open => CoverWhy::NothingHidesIt,
            CoverPhase::Hide { .. } if off(c.at.point) > ai::COVER_SETTLE_M => CoverWhy::StepBack,
            CoverPhase::Hide { .. } if ai.stress >= ai::SUPPRESSED_AT => CoverWhy::Suppressed,
            CoverPhase::Hide { .. } if self.out_of_rounds(id) => CoverWhy::NoRounds,
            CoverPhase::Hide { .. } if wounded => CoverWhy::Wounded,
            CoverPhase::Hide { .. } if ai.expects.is_some() => CoverWhy::Expects,
            CoverPhase::Hide { .. } if c.at.peek.is_none() => CoverWhy::NoPeek,
            CoverPhase::Hide { .. } => CoverWhy::Pause,
        };
        Some(CoverNow {
            seen_by: seen.into_iter().filter_map(|t| t.entity).collect(),
            why,
        })
    }

    /// Whether character `a` sees character `b` now ([`perception`]). False when either is not
    /// a character of the running world.
    pub fn sees(&self, a: EntityId, b: EntityId) -> bool {
        SEES_ASKED.with(|asked| asked.set(asked.get().saturating_add(1)));
        match (self.world.entity(a), self.world.entity(b)) {
            (Some(a), Some(b)) => perception::sees(&self.sight(), a, b),
            _ => false,
        }
    }

    /// What the sight of the character `a` leaves of its best line to the character `b` (the
    /// clearest of the line from its eyes to those of `b` and the line to `b`'s chest): the
    /// visibility, 0 to 1, 1 with no leaf and no water in the way, the share of `a`'s range
    /// within which `b` can then be seen ([`vegetation::visibility`], shortened by the metres
    /// of the line under water, [`perception`], *Sight under water*), and those metres. It
    /// does not say whether the line is clear: `None` when either is not a character.
    pub fn sight_line(&self, a: EntityId, b: EntityId) -> Option<perception::SightLine> {
        match (self.world.entity(a), self.world.entity(b)) {
            (Some(a), Some(b)) => perception::best_line(&self.sight(), a, b),
            _ => None,
        }
    }

    /// The visibility of [`Sim::sight_line`]: what the plants and the water leave on the best
    /// of the lines from the eyes of the character `a` to those of the character `b` and to
    /// its chest, 0 to 1.
    pub fn visibility(&self, a: EntityId, b: EntityId) -> Option<f64> {
        self.sight_line(a, b).map(|line| line.visibility)
    }

    /// Whether a shot of the entity `id` was fired less than [`perception::REVEAL_S`] ago:
    /// until then it is seen within [`perception::REVEAL_RANGE_M`] where the line is clear,
    /// whatever the light and the leaves, and through water while the water leaves anything
    /// of the line.
    pub fn is_revealed(&self, id: EntityId) -> bool {
        self.revealed
            .get(&id)
            .is_some_and(|until| *until > self.tick)
    }

    /// A shot of the launcher `id` reveals its shooter for [`perception::REVEAL_S`] from now.
    fn reveal(&mut self, id: EntityId) {
        let until = self.tick.saturating_add(perception::REVEAL_TICKS);
        self.revealed.insert(id, until);
    }

    /// The posture of a character of the running world, `None` when it is not one.
    pub fn posture(&self, id: EntityId) -> Option<&Posture> {
        self.bodies.get(&id).map(|body| &body.posture)
    }

    /// The vault the character `id` is on, `None` when it is not vaulting (or no character).
    pub fn vault(&self, id: EntityId) -> Option<Vault> {
        self.bodies.get(&id).and_then(|body| body.vaulting)
    }

    /// The posture of `entity` as the simulation knows it: its body's when it is a character
    /// of the running world, the default (standing tall) for anything else.
    pub(crate) fn posture_or_default(&self, id: EntityId) -> Posture {
        self.posture(id).copied().unwrap_or_default()
    }

    /// The interactable character `id` would reach and face now if it pressed `interact`: the
    /// nearest by distance from its eye ([`events::reached`]); `None` when there is none or
    /// `id` is no character. A read: nothing in the state changes, the hash included.
    pub fn reached_interactable(&self, id: EntityId) -> Option<EntityId> {
        let who = self.world.entity(id)?;
        events::reached(
            &self.world,
            who,
            &self.posture_or_default(id),
            &self.watch.interactables,
            |vehicle, from| self.seat_to_enter(vehicle, from),
        )
    }

    /// The prompt of the interactable character `id` would reach and face now: the one its
    /// `interact` acts on ([`Sim::reached_interactable`], the same reach), so the prompt a HUD
    /// shows is the one the press uses. The `interactable`'s own, an item on the ground's
    /// `pickup_prompt`, a lootable container's `loot_prompt` ([`events::interaction_prompt`]);
    /// `None` when there is none or `id` is no character. A read: nothing changes.
    pub fn reached_prompt(&self, id: EntityId) -> Option<&str> {
        let target = self.reached_interactable(id)?;
        events::interaction_prompt(&self.world, self.world.entity(target)?)
            .filter(|p| !p.is_empty())
    }

    /// The aim point of `entity` in the running world: a character's chest where its body is
    /// ([`aim::aim_point_in`]: its posture's, and in a seat the seated chest, lower while it
    /// slumps, since 2026-12-28). A read: asking changes no state.
    pub fn aim_point(&self, entity: &Entity) -> [f64; 3] {
        aim::aim_point_in(
            entity,
            &self.posture_or_default(entity.id),
            seats::place_of(&self.world, &self.bodies, entity.id),
        )
    }

    /// Where the launcher of `entity` fires from, its bore ([`combat::muzzle`]): a character
    /// seated in a seat with a `cushion` aims from its seated eyes ([`Sim::fitted_seat_eye`],
    /// since 2026-12-09), `sight_height_m` lower with a sight; anybody else as ever.
    pub(crate) fn bore(&self, entity: &Entity, launcher: &Launcher, posture: &Posture) -> [f64; 3] {
        match self.fitted_seat_eye(entity.id) {
            Some(eye) if entity.character().is_some() => combat::lower_to_bore(eye, launcher),
            _ => combat::muzzle(entity, launcher, posture),
        }
    }

    /// Where the body of the character `id` is, as every reader of a body takes it
    /// ([`BodyPlace`]; `docs/design/physics.md`, *Seats*, *A body in a seat*): on foot, or in
    /// a seat, where it stays up or down and slumps. The one place that knows a seat
    /// ([`seats::place_of`]): what a round, a query, the eye, the chest others aim at, the ear,
    /// a medic's reach, a door, a walker's avoidance and a mark on the body read. `BodyPlace`
    /// is `Copy` plain numbers; a read, asking changes no state. `None` for what is not a
    /// character the simulation has a body for.
    pub fn body_place(&self, id: EntityId) -> Option<BodyPlace> {
        self.bodies
            .contains_key(&id)
            .then(|| seats::place_of(&self.world, &self.bodies, id))
    }

    /// [`Sim::body_place`] with the word of the caller on whether the body is down: a round
    /// that downs a character in a tick leaves it standing to the other rounds and the marks
    /// of that tick.
    pub fn body_place_as(&self, id: EntityId, down: bool) -> BodyPlace {
        seats::place_of_down(&self.world, &self.bodies, id, down)
    }

    /// Where the body of the character `id` is while it sits in a seat ([`SeatedPlace`]):
    /// what a host needs to read a mark on the body where the picture has it. `None` on foot.
    pub fn seated_place(&self, id: EntityId) -> Option<SeatedPlace> {
        match self.body_place(id) {
            Some(BodyPlace::Seated(seat)) => Some(seat),
            _ => None,
        }
    }

    /// Where the eyes of the character `id` are, world metres: over its feet by its stance,
    /// ahead of them when it lies, and sideways with its lean ([`Posture::eye`]). Its
    /// launcher's sight line passes through them; its bore is the same point, `sight_height_m`
    /// lower with a sight. `None` when it is not a character. In a seat with an `eye`
    /// ([`Seat::eye`], since 2026-12-08), or over the `cushion` of one that has it (since
    /// 2026-12-09), the eyes are there, where the vehicle stands and as it is turned
    /// ([`Sim::seat_eye`]). The one place every reader of a character's eyes asks: the
    /// first-person camera, the sight, perception ([`perception`]), a cover query
    /// ([`cover`]) and what hears ([`sound`]).
    pub fn eye(&self, id: EntityId) -> Option<[f64; 3]> {
        seats::eye_of(&self.world, &self.bodies, id)
    }

    /// Where the character `id` looks: its facing turned by its head (free look), degrees.
    /// `None` when it is not a character.
    pub fn looking_deg(&self, id: EntityId) -> Option<f64> {
        let entity = self.world.entity(id)?;
        entity.character()?;
        Some(stance::look_yaw_deg(
            entity.rotation_y_deg,
            &self.posture_or_default(id),
        ))
    }

    /// Where the character `id` looks while the world plays: the unit vector of its facing
    /// turned with its head ([`Sim::looking_deg`]) and the tilt of its stored input
    /// (`pitch_deg`), level without one; `None` when it is not a character. What the spot it
    /// carries points along ([`Sim::lamps_switched`]).
    pub fn look(&self, id: EntityId) -> Option<[f64; 3]> {
        let yaw = self.looking_deg(id)?;
        let pitch = self.inputs.get(&id).map_or(0.0, |i| {
            if i.pitch_deg.is_finite() {
                i.pitch_deg
            } else {
                0.0
            }
        });
        Some(combat::aim_direction(yaw, pitch))
    }

    /// The elevation of the zero of the launcher of entity `id`, degrees: how far its bore is
    /// raised over the look so that its shot crosses the sight line at the zero in use
    /// (`zero_m`, or the setting of `zeros_m` the character's `zero_up` and `zero_down` chose:
    /// [`Sim::zero_in_use`]) in still standard air ([`aim::zero_elevation_deg`]); 0 without a
    /// zero. Solved the first time these numbers are asked for and kept from then on
    /// ([`aim::Zero`]); derived data, never part of the state hash.
    pub fn zero_elevation_deg(&self, id: EntityId, launcher: &Launcher) -> f64 {
        self.zero_in_use_with(id, launcher).map_or(0.0, |zero| {
            self.zeros
                .get(&zero.key())
                .copied()
                .unwrap_or_else(|| zero.elevation_deg())
        })
    }

    /// The zero the launcher of entity `id` aims with: the setting of its `zeros_m` the
    /// character chose ([`weapon::Settings`]), else `zero_m`; `None` when it has neither or
    /// when what the character chose is past the list.
    fn zero_in_use_with(&self, id: EntityId, launcher: &Launcher) -> Option<aim::Zero> {
        if let Some(at) = self.mount_at(id) {
            return self.mount_zero(at, launcher);
        }
        // Without kept settings the character is on the ones it starts on: the launcher's own
        // zero, else the first of its list.
        let kept = self
            .acting_slot(id)
            .and_then(|keeping| self.settings_kept(id, keeping));
        let zero_m = match kept {
            Some(settings) => settings.zero_m(launcher)?,
            None => Settings::new(launcher).zero_m(launcher)?,
        };
        Some(aim::Zero::at(launcher, zero_m))
    }

    /// [`Sim::zero_in_use_with`] for the launcher that acts for the entity.
    fn zero_in_use(&self, id: EntityId) -> Option<aim::Zero> {
        self.launcher_of(id)
            .and_then(|launcher| self.zero_in_use_with(id, launcher))
    }

    /// The range of the zero the launcher of entity `id` aims with, metres: the setting of its
    /// `zeros_m` the character's `zero_up` and `zero_down` chose, else its `zero_m`; `None`
    /// without a zero.
    pub fn zero_range(&self, id: EntityId) -> Option<f64> {
        self.zero_in_use(id).map(|zero| zero.zero_m)
    }

    /// [`Sim::zero_elevation_deg`] from the numbers of a zero (`None`: nothing to raise),
    /// solved and kept when it is not kept yet.
    fn cached_elevation(&mut self, zero: Option<aim::Zero>) -> f64 {
        let Some(zero) = zero else {
            return 0.0;
        };
        if let Some(elevation) = self.zeros.get(&zero.key()) {
            return *elevation;
        }
        let elevation = zero.elevation_deg();
        if self.zeros.len() < ZERO_CACHE_MAX_ENTRIES {
            self.zeros.insert(zero.key(), elevation);
        }
        elevation
    }

    /// The running world as its shots meet it.
    fn field(&self) -> combat::Field<'_> {
        combat::Field {
            world: &self.world,
            heights: self.heights.as_deref(),
            index: &self.index,
            standing: None,
            characters: &self.characters,
            bodies: &self.bodies,
            // Only a round in flight meets the zones: nothing is met while a shot is made.
            zoned: &[],
            mounts: &self.mounts,
            zone_health: None,
            plants: &self.plants,
            down: &[],
            solids: &self.solids,
        }
    }

    /// The limbs of the character `id` (sound for anything else).
    fn limbs_of(&self, id: EntityId) -> Limbs {
        self.bodies.get(&id).copied().unwrap_or_default().limbs
    }

    /// The dispersion of the next shot of the character `id`: its launcher's own, by its
    /// posture and its motion ([`Posture::spread`]); the launcher's own for anything else.
    fn spread(&self, id: EntityId) -> f64 {
        let Some(body) = self.bodies.get(&id) else {
            return 1.0;
        };
        let speed =
            (body.velocity[0] * body.velocity[0] + body.velocity[2] * body.velocity[2]).sqrt();
        let load = self.load_factors(id);
        let walk = self
            .world
            .entity(id)
            .and_then(Entity::character)
            .map_or(0.0, |c| c.walk_speed_mps * load.speed);
        // The breath the character holds: a share of exactly 1 with nothing held and nothing
        // to recover, so a world that never holds it shoots as it did, bit for bit. The load it
        // carries sways the aim by its factor (1 without a `load` curve).
        body.posture.spread(speed, walk) * self.breath_share(id) * load.sway
    }

    /// The multiple of the spread the character `id`'s shots take from its breath
    /// ([`weapon::Breath::spread`]): exactly 1 while it holds none and has none to recover.
    fn breath_share(&self, id: EntityId) -> f64 {
        self.breaths.get(&id).map_or(1.0, Breath::spread)
    }

    /// The index of what a ray or a character can meet in the running world
    /// ([`index`]): what [`ray::cast_in`] and the simulation's own rays and collisions use.
    pub fn index(&self) -> &SpatialIndex {
        &self.index
    }

    /// Hands over the plant library's species (by id: their mature size, where their leaves
    /// begin and how thick these are), so that the index also holds the plants, a query with
    /// `plants: true` finds them while playing, and the crowns hide a character from another
    /// ([`vegetation`]). The index is built again. The rays of sight never hit plants; a round
    /// stops at the trunk of every standing plant that has one, health or no health
    /// (`combat::standing_trunk`; since 2026-12-20 for a plant with `health`, 2026-12-21 for
    /// every tree). What a character sees may
    /// change from its next decision; nothing of the seeing is written into the state hash.
    pub fn set_plant_species(&mut self, plants: Arc<BTreeMap<String, PlantSpecies>>) {
        self.plants = plants;
        self.index = Derived::new(SpatialIndex::build_with_plants(
            &self.world,
            Arc::clone(&self.plants),
        ));
    }

    /// Hands over the state machines a project's packs gave, by id (`graph.list`), that a
    /// behaviour's `graph` may name, and puts every behaviour on the one it names: on the
    /// state that does what it was doing. A behaviour that names a graph that is not there,
    /// or that a behaviour cannot decide with (a state naming a doing the engine has not, a
    /// cycle without conditions), keeps the engine's own; each is said in [`Sim::problems`],
    /// and all of them together are the error here, for a host that refuses them (the engine
    /// does not: it says them and the world plays; `docs/design/state-machines.md`, *A
    /// behaviour's graph*). From then on a behaviour that names one it cannot run is said
    /// when the running world changes too.
    pub fn set_behaviour_graphs(
        &mut self,
        packs: Vec<(String, Arc<Machine>)>,
    ) -> Result<(), String> {
        self.graphs.set(packs);
        let mut said = Vec::new();
        for (id, brain) in &mut self.brains {
            let Some(behaviour) = self.world.entity(*id).and_then(Entity::behaviour) else {
                continue;
            };
            brain.adapt(behaviour, &self.graphs);
            if let Some(why) = &brain.graph.refused
                && !said.contains(why)
            {
                said.push(why.clone());
            }
        }
        self.graphs_handed = true;
        self.refusals_said = true;
        self.say_graphs_refused(&said);
        if said.is_empty() {
            Ok(())
        } else {
            Err(said.join("; "))
        }
    }

    /// Keeps each refusal of a graph as a problem sentence, once each.
    fn say_graphs_refused(&mut self, said: &[String]) {
        for why in said {
            self.problem(why.clone());
        }
    }

    /// The machine the behaviour of `id` decides with and where it is in it, `None` for a
    /// character without a behaviour (`graph.state {graph: "behaviour"}`).
    pub fn behaviour_graph(&self, id: EntityId) -> Option<&behaviour::GraphRun> {
        self.brains.get(&id).map(|b| &b.graph)
    }

    /// How many solids the steps have tested so far: a count of the work of character
    /// collision (AGENTS.md rule 18).
    pub fn solid_tests(&self) -> u64 {
        self.solid_tests
    }

    /// How many characters the substeps of projectiles have tested for a hit so far: a count
    /// of the work of the flight (AGENTS.md rule 18). Each substep of each projectile tests
    /// the capsules of the characters it is offered: through the cells ([`cells`]) the ones
    /// near its segment, by the walk every character.
    pub fn character_tests(&self) -> u64 {
        self.character_tests
    }

    /// How many entities the substeps of projectiles have been held against for their
    /// surfaces so far (AGENTS.md rule 18): those of the cells a segment crosses whose box it
    /// meets, and of what is found everywhere the same. A character that is only a body is
    /// none of them ([`Sim::character_tests`] counts those).
    pub fn round_entity_tests(&self) -> u64 {
        self.round_entity_tests
    }

    /// The work of the last tick stepped ([`TickWork`]): the solids the characters' steps
    /// tested, the characters the projectiles' substeps tested, the tasks the workers looked
    /// at, the rays the cover queries cast and the places they weighed in that tick, what the
    /// held check looked at, and what the physics' step of it did. All zero before the first
    /// tick. The same for two runs that agree, as the hash is (AGENTS.md rule 18).
    pub fn tick_work(&self) -> TickWork {
        self.tick_work
    }

    /// The lines the cover queries of the behaviours have asked in the ticks since the start
    /// ([`cover::CoverWork::rays`]): the work of a run, for a test that divides by its
    /// ticks, as [`Sim::solid_tests`] is read. The ticks' [`TickWork::cover_rays`] added up;
    /// a query of a caller's ([`Sim::cover`], `query.cover`) is a read and counts nowhere.
    pub fn cover_rays(&self) -> u64 {
        self.cover_work.rays
    }

    /// The places the cover queries of the behaviours have weighed in the ticks since the
    /// start ([`cover::CoverWork::weighs`]): the work of a run. The ticks'
    /// [`TickWork::cover_weighs`] added up.
    pub fn cover_weighs(&self) -> u64 {
        self.cover_work.weighs
    }

    /// The solids the behaviours' cover queries have looked at since the start
    /// ([`cover::CoverWork::solids`]): the work of a run, in no hash.
    pub fn cover_solids(&self) -> u64 {
        self.cover_work.solids
    }

    /// What the behaviours' cover queries did in the ticks since the start, count by count
    /// ([`cover::CoverWork`]): the lines by the question they ask, what they looked at, how
    /// many were asked before in a tick. The work of a run, in no hash; the rays and weighs
    /// are [`Sim::cover_rays`] and [`Sim::cover_weighs`].
    pub fn cover_work(&self) -> cover::CoverWork {
        self.cover_work
    }

    /// What the behaviours' cover queries did in the last tick, count by count
    /// ([`cover::CoverWork`]): the run's before it taken from the run's after it. Nothing
    /// before the first tick ([`cover::CoverWork::ZERO`]).
    pub fn tick_cover_work(&self) -> cover::CoverWork {
        self.tick_cover
    }

    /// How many characters the held check has looked at in the ticks since the start
    /// ([`TickWork::held_looks`]): the work of a run, for a test that divides by its ticks,
    /// as [`Sim::solid_tests`] is read. Not in any hash and not listed by `sim.state`.
    pub fn held_looks(&self) -> u64 {
        self.held_looks
    }

    /// How many members of the index the held check has looked at, and how many solids it
    /// has tested, in the ticks since the start ([`TickWork::held_solid_tests`]): the work of
    /// a run. Not in any hash and not listed by `sim.state`.
    pub fn held_solid_tests(&self) -> u64 {
        self.held_solid_tests
    }

    /// How many other bodies the avoidance has looked at in the ticks since the start: one a
    /// body on the same layer, for every character that walks the mesh ([`avoid`]). The work
    /// of a run, beside [`Sim::avoid_points`], for a test that counts what a crowd costs. Not
    /// in any hash and not listed by `sim.state`.
    pub fn avoid_looks(&self) -> u64 {
        self.avoid_work.looks
    }

    /// How many closest approaches the avoidance has measured in the ticks since the start: a
    /// disc one, a body that lies its bounding disc and, where that may conflict, its length
    /// ([`avoid`]). Not in any hash and not listed by `sim.state`.
    pub fn avoid_points(&self) -> u64 {
        self.avoid_work.points
    }

    /// How many height samples the terrain collider was built from since the simulation was
    /// made ([`physics::Physics::terrain_samples_built`]): the whole field each time a change
    /// of the ground made it again.
    pub fn terrain_samples_built(&self) -> u64 {
        self.physics.terrain_samples_built()
    }

    /// The physics' work of every tick since the start, summed tick by tick
    /// ([`physics::Work`]): the work of a run, for a test that divides by its ticks, as
    /// [`Sim::solid_tests`] is read. The awake bodies it counts are body-steps: 1,000 awake
    /// bodies for 60 ticks are 60,000.
    pub fn physics_work(&self) -> physics::Work {
        self.physics_work
    }

    /// How projectiles find the characters they may hit ([`CharacterLookup`]): through the
    /// cells of the tick unless [`Sim::set_character_lookup`] said otherwise.
    pub fn character_lookup(&self) -> CharacterLookup {
        self.character_lookup
    }

    /// How projectiles find the characters they may hit from the next tick on. The hits are
    /// the same either way, so no state hash changes: it is for the tests that compare the
    /// two.
    pub fn set_character_lookup(&mut self, lookup: CharacterLookup) {
        self.character_lookup = lookup;
    }

    /// How many layers of material projectiles have gone through so far ([`penetrate`]): a
    /// count of the work of a world with materials (AGENTS.md rule 18). Each layer is one
    /// more cast through the index.
    pub fn layers_crossed(&self) -> u64 {
        self.layers_crossed
    }

    /// How many entities the last take-over ([`Sim::replace_world`]) looked at one by one:
    /// what it checked, hashed and gathered its lists and solids from. A whole take-over
    /// reads them all; one for the entities a change touched reads those, and the entities a
    /// removal left referring to a gone entity (AGENTS.md rule 18).
    pub fn takeover_reads(&self) -> usize {
        self.takeover_reads
    }

    /// How many entities the last take-over's making of fixed colliders looked at: the work
    /// (AGENTS.md rule 18). Every entity it tried to give a collider, and every entry of the
    /// list of solids waiting for room that it carried over or wrote again. A whole
    /// take-over walks every entity up to the first solid the full physics refuses; a change
    /// looks at the entities it touched, and at the waiting solids only when the physics has
    /// room for one of them.
    pub fn takeover_colliders(&self) -> usize {
        self.collider_reads
    }

    /// How many pieces of the static hash's text the last take-over
    /// ([`Sim::replace_world`]) wrote: one per entity written on its own that differs from
    /// the world the text was as (the change's entities and those the ticks moved or hurt
    /// since), the instance it belongs to included. A whole take-over writes them all.
    pub fn takeover_pieces(&self) -> usize {
        self.still.as_ref().map_or(0, |s| s.written())
    }

    /// The depth of the water the character `id` stands in, metres: `None` for a character on
    /// dry land (or no character). What the next tick's wading reads: the deeper of a water
    /// area's water and the water on the ground ([`Sim::runoff`]).
    pub fn water_depth(&self, id: EntityId) -> Option<f64> {
        let e = self.world.entity(id)?;
        e.character()?;
        water::Waters::depth_with(
            &self.water,
            &self.runoff,
            e.position[0],
            e.position[2],
            e.position[1],
        )
    }

    /// The medium the projectile `p` of [`Sim::projectiles`] flies through at its position:
    /// [`Medium::Water`] under the surface of a water area that lies over the ground there
    /// (`Waters::submerged` of `water`), `None` in the air. Derived, not stored: what
    /// `sim.state` says of a round as `medium` (`docs/design/ballistics.md`, *In water*).
    pub fn projectile_medium(&self, p: &Projectile) -> Option<Medium> {
        self.water
            .submerged(p.position, self.heights.as_deref())
            .map(|_| Medium::Water)
    }

    /// Whether the running world has water ([`water`]).
    pub fn has_water(&self) -> bool {
        !self.water.is_empty()
    }

    /// The flow of the water the character `id` stands in, `[x, z]` metres per second on the
    /// world axes: `[0, 0]` in still water, and `None` on dry land (or for no character), as
    /// [`Sim::water_depth`] is. What the next tick's push reads.
    pub fn water_flow(&self, id: EntityId) -> Option<[f64; 2]> {
        self.water_depth(id)?;
        let e = self.world.entity(id)?;
        self.water.flow_at(e.position[0], e.position[2])
    }

    /// Whether the character `id` is swimming: its feet are in water deeper than it wades and
    /// it floats at the surface ([`water`] docs, *Swimming*). `None` for a character whose
    /// `character` has no `swim` block (it never swims) and for anything that is not one.
    pub fn swimming(&self, id: EntityId) -> Option<bool> {
        self.swimmers
            .binary_search(&id)
            .is_ok()
            .then(|| self.bodies.get(&id).is_some_and(|b| b.swimming))
    }

    /// The speed the character `id` entered deep water with in the fall it is in, metres per
    /// second downwards: from the tick its feet crossed the surface going down to the tick it
    /// lands, and what that landing costs by ([`falls`]). `None` for every other character,
    /// and from the landing on.
    pub fn water_entry(&self, id: EntityId) -> Option<f64> {
        self.water_entries.get(&id).copied()
    }

    /// The sounds of the last [`sound::AUDIBLE_TICKS`] that a listener at `at` would notice
    /// now, in the order they started, within `radius_m` of `at` when it is given: where
    /// each comes from (distance and direction, degrees counter-clockwise from north),
    /// its level at `at` and how many solids the line from it crosses
    /// ([`sound`]). Empty in a world without `sound` settings, which hears shots by
    /// `sound_range_m` only, and before anything sounded.
    pub fn audible(&self, at: [f64; 3], radius_m: Option<f64>) -> Vec<Audible> {
        self.audible_in(at, radius_m, None)
    }

    /// The level at `ear` of a continuous sound of `level_db` at 1 m that sounds from `point`,
    /// and how many solids the way from there to the ear crosses: the rule every sound
    /// follows ([`sound`]: 20 dB less per tenfold distance, the air's and the solids' loss),
    /// by the world's settings or, in a world without any, by their defaults. The entities
    /// `skip` names are not solids in the way (the source's own and the listener's own, as
    /// for a `heard` event). What a vehicle's engine sounds like to a listener is asked of
    /// it; nothing of that is a `heard` event or in any state hash.
    pub fn sound_level_at(
        &self,
        point: [f64; 3],
        ear: [f64; 3],
        level_db: f64,
        skip: impl Fn(EntityId) -> bool,
    ) -> (f64, usize) {
        self.sound_level_through(point, ear, level_db, || self.sound_way(point, ear, skip))
    }

    /// [`Sim::sound_level_at`] with the solids in the way counted by `solids`, which is asked
    /// only when the sound would be heard with nothing in the way: for a caller that keeps
    /// the count of [`Sim::sound_way`] while the world is the one it was counted in. With
    /// that count the answer is [`Sim::sound_level_at`]'s.
    pub fn sound_level_through(
        &self,
        point: [f64; 3],
        ear: [f64; 3],
        level_db: f64,
        solids: impl FnOnce() -> usize,
    ) -> (f64, usize) {
        if !point.iter().chain(ear.iter()).all(|c| c.is_finite()) {
            return (f64::NEG_INFINITY, 0);
        }
        match self.world.sound.as_ref() {
            Some(settings) => sound::level_through(point, level_db, settings, ear, solids),
            None => sound::level_through(
                point,
                level_db,
                &gamecraft_world::Sound::default(),
                ear,
                solids,
            ),
        }
    }

    /// How many solids the way from `point` to `ear` crosses, the entities `skip` names
    /// aside ([`Sim::sound_level_at`]): a line through the world. It follows from the world
    /// alone, so it holds for as long as the world is the same.
    pub fn sound_way(
        &self,
        point: [f64; 3],
        ear: [f64; 3],
        skip: impl Fn(EntityId) -> bool,
    ) -> usize {
        sound::count_way();
        sound::solids_between(&self.field(), point, ear, skip)
    }

    /// [`Sim::audible`], and with `window` the sounds that reach `at` within it, in the order
    /// they arrive, from all it keeps ([`sound::audible_until`]): what arrives around a tick,
    /// not only what started in the last second.
    pub fn audible_in(
        &self,
        at: [f64; 3],
        radius_m: Option<f64>,
        window: Option<(u64, u64)>,
    ) -> Vec<Audible> {
        match self.world.sound.as_ref() {
            Some(settings) if !self.recent.is_empty() => sound::audible_at(
                &self.field(),
                settings,
                &self.recent,
                at,
                radius_m,
                self.tick,
                window.map(|(from_tick, to_tick)| sound::ArrivalWindow { from_tick, to_tick }),
            ),
            _ => Vec::new(),
        }
    }

    /// Sounds left out since the start because more than
    /// [`sound::MAX_SOURCES_PER_TICK`] started in a tick (the shots first, then the
    /// impacts and the splashes of rounds, then the steps, then the splashes of landings). 0
    /// in a world without `sound` settings.
    pub fn sounds_dropped(&self) -> u64 {
        self.sounds_dropped
    }

    /// Fires the launcher of `id` now, between two ticks: along `yaw_deg` (default: the
    /// entity's rotation) and `pitch_deg` (default: a character's input pitch, else 0; -90 to
    /// 90), with its dispersion. The projectile flies from the next tick; the shot is heard at
    /// once. Returns the projectile's id, or `None` when nothing left the muzzle: the round
    /// was a blank (the report of a shot, nothing that flies) or an inert one (a dry pull
    /// that cycled it out; [`Sim::last_shot`] says which, naming the round). The projectile
    /// leaves at the speed of the launcher's own round at its barrel, or of the round its
    /// magazine names at it (`docs/design/ballistics.md`, *The barrel*). An error when the
    /// entity has no launcher, is down, the launcher is not ready (it names how long to
    /// wait), the launcher names a round the host handed no card of (it names the round), the
    /// round would leave the launcher's barrel at nothing (it names the round and the
    /// barrel), the character serves a ring mount (it says how the mount is fired) or sits in
    /// a seat whose `weapons` is false (it names the seat; [`Sim::may_use_own_weapon`]).
    pub fn fire(
        &mut self,
        id: EntityId,
        yaw_deg: Option<f64>,
        pitch_deg: Option<f64>,
    ) -> Result<Option<u64>, SimError> {
        // Before the entity is borrowed: the elevation of its zero is solved and kept.
        let zero = self.zero_in_use(id);
        let elevation_deg = self.cached_elevation(zero);
        let kick = self.kick(id).map_or([0.0; 2], |k| [k.up_mrad, k.side_mrad]);
        let sway = self.sway_mrad(id);
        let [recoil_scale, _] = self.handling_of(id);
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if kit::is_kit(entity) || (entity.item().is_some() && entity.launcher().is_some()) {
            return Err(SimError::NotReady(format!(
                "entity {id} carries its weapons as items: the weapon fires while a character \
                 holds it and its input holds `fire`, not by sim.fire"
            )));
        }
        // A gunner serving a ring mount fires the mount from its input, whatever launcher it
        // carries of its own (`docs/design/physics.md`, *A ring mount*).
        if let Some(at) = self.mount_at(id) {
            return Err(SimError::NotReady(format!(
                "entity {id} serves the ring mount of the seat {} of entity {}: it fires while \
                 the character's input holds `fire` (sim.input), from the mount's muzzle along \
                 its bore, and its own launcher stays quiet until it leaves the seat; \
                 vehicle.aim turns the mount",
                self.world
                    .entity(at.vehicle)
                    .and_then(|e| e.vehicle())
                    .and_then(|v| v.seats.get(at.seat))
                    .map_or("", |seat| seat.id.as_str()),
                at.vehicle
            )));
        }
        // A seat whose `weapons` is false keeps the character's own weapon quiet while it
        // sits there (`docs/design/physics.md`, *Seats*): said here, where a command asks for
        // a shot; its stored `fire` is simply not acted on.
        if !self.may_use_own_weapon(id)
            && let Some(seated) = self.seated(id)
            && let Some((vehicle, seat)) = self.seat_of(seated)
        {
            return Err(SimError::NotReady(format!(
                "entity {id} sits in seat \"{}\" of entity {}, whose `weapons` is false: the one \
                 seated there cannot use its own weapon. It fires again once it leaves the seat \
                 (vehicle.exit), and the seat lets it with `weapons` true (vehicle.set)",
                seat.id, vehicle.id
            )));
        }
        let keeping = self.acting_slot(id);
        let launcher =
            launcher_in(&self.world, self.slot_in_hands(id), id).ok_or(SimError::NoLauncher(id))?;
        if entity.is_down() {
            return Err(SimError::Down(id));
        }
        if let Some(switching) = self.carried(id).and_then(|kept| kept.switching) {
            return Err(SimError::NotReady(format!(
                "the launcher of entity {id} is being switched to the slot \"{}\": it can \
                 fire in {:.3} s",
                entity
                    .weapons()
                    .and_then(|weapons| weapons.slots.get(switching.to))
                    .map_or("", |slot| slot.name.as_str()),
                switching.left_s()
            )));
        }
        let yaw = yaw_deg.unwrap_or(entity.rotation_y_deg);
        let pitch = pitch_deg
            .or_else(|| self.inputs.get(&id).map(|i| i.pitch_deg))
            .unwrap_or(0.0);
        // What the launcher throws and how fast it moves, read before anything else of `self`
        // is borrowed.
        let (ejects, drops) = (launcher.ejects.is_some(), launcher.drops.is_some());
        let carrying = self.bodies.get(&id).map_or([0.0; 3], |b| b.velocity);
        for (field, value) in [("yaw_deg", yaw), ("pitch_deg", pitch)] {
            if !value.is_finite() {
                return Err(SimError::BadInput(format!(
                    "`{field}` of the shot of entity {id} is {value}; it must be a finite number \
                     of degrees"
                )));
            }
        }
        if pitch.abs() > MAX_FIRE_PITCH_DEG {
            return Err(SimError::BadInput(format!(
                "`pitch_deg` of the shot of entity {id} is {pitch}; it must be from \
                 -{MAX_FIRE_PITCH_DEG} to {MAX_FIRE_PITCH_DEG} degrees"
            )));
        }
        if self.projectiles.len() >= combat::MAX_PROJECTILES {
            return Err(SimError::NotReady(format!(
                "{} projectiles are in flight, the most there can be; step until some land",
                combat::MAX_PROJECTILES
            )));
        }
        let capacity = launcher.magazine;
        // The recoil of the shot, read before the shot: a round that leaves kicks the aim.
        let recoil = launcher.recoil.as_deref().copied();
        let mut magazine = keeping
            .and_then(|keeping| self.magazine_kept(id, keeping))
            .unwrap_or_else(|| Magazine::full(launcher));
        let number = magazine.shots;
        if !magazine.ready() {
            let what = if magazine.reloading {
                "it is reloading"
            } else {
                "it fired a moment ago"
            };
            return Err(SimError::NotReady(format!(
                "the launcher of entity {id} is not ready: {what}; ready in {:.3} s",
                magazine.ready_in_s
            )));
        }
        let projectile_id = self.next_projectile;
        let posture = self.posture_or_default(id);
        let point = self.bore(entity, launcher, &posture);
        let shot = match combat::try_fire(
            &self.field(),
            entity,
            launcher,
            &mut magazine,
            combat::Shot {
                shooter: id,
                from: point,
                yaw_deg: wrap_deg(yaw),
                pitch_deg: pitch,
                number: 0,
                id: projectile_id,
                spread: self.spread(id) * self.limbs_of(id).spread_share(),
                aiming: false,
                elevation_deg,
                kick_mrad: kick,
                sway_mrad: sway,
                // A character on foot: its own motion is not added.
                inherit: [0.0; 3],
            },
            0.0,
        ) {
            Some(Ok(shot)) => shot,
            Some(Err(combat::Refusal::Unknown(round))) => {
                return Err(SimError::BadInput(unknown_round(id, &round)));
            }
            Some(Err(combat::Refusal::Speed(why))) => return Err(SimError::BadInput(why)),
            None => {
                return Err(SimError::NotReady(format!(
                    "the launcher of entity {id} is not ready"
                )));
            }
        };
        let combat::PulledShot {
            pulled,
            fired,
            round,
            case,
        } = shot;
        // While the launcher is still borrowed: the sound of the shot, with its round.
        let source = self.shot_source(entity, launcher, point, round.as_deref());
        self.record(id, self.tick, fired, point, round.clone());
        self.put_magazine(
            id,
            keeping.unwrap_or(Keeping::Own),
            magazine,
            weapons::is_fresh(&magazine, capacity),
        );
        // A round that left kicked the aim where the launcher has recoil ([`weapon::Kick`]),
        // by the share the mounts of the weapon and its rest leave of it
        // ([`Sim::handling_of`]).
        if fired.fires()
            && let Some(recoil) = recoil
        {
            let [up, side] = weapon::kick_of(self.world.seed, id, number, &recoil);
            self.kicks.entry(id).or_default().kicked(
                up * recoil_scale,
                side * recoil_scale,
                recoil.recovery_s,
            );
        }
        let flies = matches!(pulled, combat::Pulled::Projectile(_));
        let blank = matches!(pulled, combat::Pulled::Blank);
        if let combat::Pulled::Projectile(projectile) = pulled {
            self.next_projectile = self.next_projectile.saturating_add(1);
            self.projectiles.push(*projectile);
        }
        if flies || blank {
            self.reveal(id);
        }
        // The held parts move with the shot, and a launcher that throws parts throws them.
        if let Some(states) = self.part_states.get_mut(&id) {
            parts::on_shot(states, fired);
        }
        let thrown: Vec<_> = parts::thrown(parts::ThrowOf {
            entity: id,
            tick: self.tick,
            fired,
            ejects,
            drops,
            carrying,
            number: magazine.shots,
            case_of: case,
            posture,
        })
        .collect();
        for t in &thrown {
            self.throw(t);
        }
        let tick = self.tick;
        // A blank sounds as a shot does; an inert round cycled out sounds as a dry pull.
        if flies || blank {
            for kind in self.start(Some(id), point, source, tick, round.as_deref()) {
                self.note_sound(&kind);
                self.push_event(tick, kind);
            }
        }
        // A blast that reaches an ear at once (the ear at the muzzle) is heard at once.
        self.flush_arrivals();
        Ok((flies).then_some(projectile_id))
    }

    /// The sound of a shot of `launcher` on `entity` starting at `point`: `None` in a world
    /// without `sound` settings, which hears a shot within `sound_range_m`.
    fn shot_source(
        &self,
        entity: &Entity,
        launcher: &Launcher,
        point: [f64; 3],
        round: Option<&str>,
    ) -> Option<SoundSource> {
        self.world.sound.as_ref().map(|_| SoundSource {
            kind: SoundKind::Shot,
            source: entity.id,
            point,
            level_db: sound::shot_level_db(entity, launcher),
            tick: self.tick,
            // Heard from the start of the tick it was fired in, when the round starts flying.
            start_tick: self.tick,
            until_tick: 0,
            round: round.map(str::to_owned),
            surface: None,
            event: None,
            own_hears: false,
            ai_hears: true,
        })
    }

    /// Starts the sound `source`, which starts at the end of tick `tick` (the tick its
    /// events are stamped with), when the cap of [`sound::MAX_SOURCES_PER_TICK`] allows: it
    /// is kept for [`Sim::audible`], and its `heard` events are put on their way to every ear
    /// that will hear it ([`Sim::arrive`]). `None` (a world without `sound` settings):
    /// `shooter` is a launcher that fired, and the `heard` events are the ones its shot has
    /// within its `sound_range_m`, given out now, as they always were; nothing sounds for a
    /// step or an impact.
    fn start(
        &mut self,
        shooter: Option<EntityId>,
        point: [f64; 3],
        source: Option<SoundSource>,
        tick: u64,
        round: Option<&str>,
    ) -> Vec<EventKind> {
        let Some(mut source) = source else {
            let Some(shooter) = shooter else {
                return Vec::new();
            };
            let range_m = self.launcher_of(shooter).map_or(0.0, |l| l.sound_range_m);
            return combat::heard_within(
                &self.field(),
                shooter,
                point,
                range_m,
                round.map(str::to_owned),
            );
        };
        if self.started >= sound::MAX_SOURCES_PER_TICK {
            self.sounds_dropped = self.sounds_dropped.saturating_add(1);
            return Vec::new();
        }
        self.started += 1;
        let Some(settings) = self.world.sound.as_ref() else {
            return Vec::new();
        };
        // How long it stays listed: until it reached every ear that could hear it.
        source.until_tick = sound::audible_until(source.level_db, settings, tick);
        self.recent.push(source.clone());
        if self.recent.len() > sound::MAX_AUDIBLE_SOUNDS {
            let oldest = self.recent.len() - sound::MAX_AUDIBLE_SOUNDS;
            self.recent.drain(..oldest);
        }
        let ear = self.ear;
        for (arrival, kind) in sound::heard(&self.field(), &source, settings, tick, ear) {
            self.arrive(arrival, kind);
        }
        Vec::new()
    }

    /// Starts a sound of `level_db` at 1 m at the entity `source`, between two ticks or in a
    /// command's own time: a `signal` ([`SoundKind::Signal`]) heard by every ear that its
    /// level reaches, the entity's own included (a character that rings a bell hears it), and
    /// named by `event` for the window, as a launcher's `sound_event` names its shot. With
    /// `echo` the surfaces around it are found ([`sound::reflect`]) and each one's echo is
    /// heard ([`SoundKind::Echo`]) by every ear it comes back to, arriving by the length of
    /// its way; the surfaces are shown until `reveal_ticks` after ([`Sim::reveals`]). The
    /// sound is kept for [`Sim::audible`]. Nothing of it is in the state hash. The answer is
    /// what the echo found, in the order of its directions. It starts `height_m` over the
    /// entity's position (a bell is rung at hand height, not at the feet).
    ///
    /// `NoEntity` for an entity the running world has not, `NoSound` for a world without
    /// `sound` settings, `BadInput` for a level that is not 0 to 200, a height that is not 0
    /// to 100, an echo whose reach is not above 0 or whose count of rays is above
    /// [`sound::MAX_ECHO_RAYS`], or a position that is not a finite point.
    pub fn emit_sound(
        &mut self,
        source: EntityId,
        height_m: f64,
        level_db: f64,
        event: Option<&str>,
        echo: Option<sound::Echo>,
    ) -> Result<Vec<sound::Reflected>, SimError> {
        let Some(entity) = self.world.entity(source) else {
            return Err(SimError::NoEntity(source));
        };
        if !(height_m.is_finite() && (0.0..=100.0).contains(&height_m)) {
            return Err(SimError::BadInput(format!(
                "the sound starts {height_m} over the entity; it must be a number of metres \
                 from 0 to 100"
            )));
        }
        let at = entity.position;
        let point = [at[0], at[1] + height_m, at[2]];
        self.emit(
            SoundKind::Signal,
            source,
            point,
            level_db,
            event,
            echo,
            true,
        )
    }

    /// Starts a sound a command asks for, at the world point `point`: a `kind` of
    /// [`SoundKind::Signal`] or [`SoundKind::Voice`], as [`Sim::emit_sound`] starts one.
    ///
    /// `source` is whose it is: its `heard` events name it as their `target`, a trigger may
    /// wait for it, and a behaviour does not go looking for its own.
    /// [`EntityId::NOBODY`]: a sound at a point, of nobody. A voice says it is somebody's, and
    /// a behaviour takes it by the side of the character it came from ([`Sim::note_sound`]):
    /// a friend's does not move it. `NotACharacter` for a voice of an entity that is no
    /// character. With `ai_hears` false no character with a `behaviour` hears it nor its
    /// echo, so none goes looking for it: a sound for the players and the host's ear.
    #[allow(clippy::too_many_arguments)]
    pub fn emit(
        &mut self,
        kind: SoundKind,
        source: EntityId,
        point: [f64; 3],
        level_db: f64,
        event: Option<&str>,
        echo: Option<sound::Echo>,
        ai_hears: bool,
    ) -> Result<Vec<sound::Reflected>, SimError> {
        let entity = self.world.entity(source);
        if entity.is_none() && source != EntityId::NOBODY {
            return Err(SimError::NoEntity(source));
        }
        if kind == SoundKind::Voice && entity.is_none_or(|e| e.character().is_none()) {
            return Err(SimError::NotACharacter(source));
        }
        if !point.iter().all(|c| c.is_finite()) {
            return Err(SimError::BadInput(format!(
                "the sound starts at {point:?}; it must be a point of three finite numbers"
            )));
        }
        if !(level_db.is_finite() && (0.0..=200.0).contains(&level_db)) {
            return Err(SimError::BadInput(format!(
                "the level of the sound is {level_db}; it must be a number of decibels from 0 \
                 to 200"
            )));
        }
        if let Some(echo) = &echo
            && (!(echo.max_m.is_finite() && echo.max_m > 0.0) || echo.rays > sound::MAX_ECHO_RAYS)
        {
            return Err(SimError::BadInput(format!(
                "the echo reaches nothing: echo_max_m must be above 0 and echo_rays at most {}",
                sound::MAX_ECHO_RAYS
            )));
        }
        let Some(settings) = self.world.sound.clone() else {
            return Err(SimError::NoSound);
        };
        let mut started = sound::SoundSource {
            kind,
            source,
            point,
            level_db,
            // Heard from the start of the tick the command runs in, as a shot is.
            tick: self.tick,
            start_tick: self.tick,
            until_tick: 0,
            round: None,
            surface: None,
            event: event.map(str::to_owned),
            own_hears: true,
            ai_hears,
        };
        started.until_tick = sound::audible_until(level_db, &settings, self.tick);
        self.recent.push(started.clone());
        if self.recent.len() > sound::MAX_AUDIBLE_SOUNDS {
            let oldest = self.recent.len() - sound::MAX_AUDIBLE_SOUNDS;
            self.recent.drain(..oldest);
        }
        let ear = self.ear;
        for (arrival, kind) in sound::heard(&self.field(), &started, &settings, self.tick, ear) {
            self.arrive(arrival, kind);
        }
        let Some(echo) = echo else {
            return Ok(Vec::new());
        };
        let surfaces = sound::reflect(&self.field(), &started, &settings, &echo);
        for (arrival, kind) in sound::echo_heard(
            &self.field(),
            &started,
            &settings,
            &surfaces,
            self.tick,
            ear,
        ) {
            self.arrive(arrival, kind);
        }
        let tick = self.tick;
        self.reveals
            .extend(surfaces.iter().map(|found| sound::Reveal {
                point: found.point,
                normal: found.normal,
                entity: found.entity,
                born_tick: tick,
                until_tick: tick.saturating_add(echo.reveal_ticks),
                level_db: found.level_db,
                color: echo.color,
            }));
        let over = self.reveals.len().saturating_sub(sound::MAX_REVEALS);
        if over > 0 {
            self.reveals.drain(..over);
        }
        Ok(surfaces)
    }

    /// The surfaces the echoes of sounds showed that are still shown at the current tick, in
    /// the order they were found ([`Sim::emit_sound`]): what a picture lights as lights that
    /// fade, each by [`sound::Reveal::share`]. Not in the state hash.
    pub fn reveals(&self) -> impl Iterator<Item = sound::Reveal> + '_ {
        self.reveals
            .iter()
            .filter(|r| r.until_tick > self.tick)
            .copied()
    }

    /// Puts a `heard` event on its way to the ear that hears it, to be given out in the tick
    /// it arrives ([`Sim::flush_arrivals`]); a sound that does not fit
    /// ([`MAX_PENDING_EVENTS`], with the events waiting) is dropped and counted like one.
    fn arrive(&mut self, arrival: Arrival, kind: EventKind) {
        if self.events.len().saturating_add(self.pending_count) >= MAX_PENDING_EVENTS {
            self.dropped_events = self.dropped_events.saturating_add(1);
            return;
        }
        let due = self.pending.entry(arrival.tick).or_default();
        due.push((arrival.offset_s, kind));
        self.pending_count = self.pending_count.saturating_add(1);
    }

    /// Gives out the sounds that reach their ears in the tick that just ended (the current
    /// tick), in the order they arrived: their `heard` events, kept for their listeners'
    /// next decision as any ([`Sim::note_sound`]). A character that went down, or was taken
    /// out of the world, before the sound reached it hears nothing; the host's ear always
    /// does.
    fn flush_arrivals(&mut self) {
        let Some(mut due) = self.pending.remove(&self.tick) else {
            return;
        };
        self.pending_count = self.pending_count.saturating_sub(due.len());
        due.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, kind) in due {
            let EventKind::Heard { who: Some(id), .. } = kind else {
                self.note_sound(&kind);
                self.push_event(self.tick, kind);
                continue;
            };
            let hears = self
                .world
                .entity(id)
                .is_some_and(|e| e.character().is_some() && !e.is_down());
            if hears {
                self.note_sound(&kind);
                self.push_event(self.tick, kind);
            }
        }
    }

    /// How many sounds are on their way to an ear, waiting for the tick they reach it.
    pub fn pending(&self) -> usize {
        self.pending_count
    }

    /// Where the host listens: an ear without a body at `at`, which hears what a character
    /// there would (its `heard` events have no `who`, and fire no trigger), until it is moved
    /// or taken away with `None`. It is nobody's: it never sounds, is nobody's source, and is
    /// not part of the state hash. An error for a point that is not three finite numbers.
    pub fn listen(&mut self, at: Option<[f64; 3]>) -> Result<(), SimError> {
        if let Some(at) = at
            && !at.iter().all(|c| c.is_finite())
        {
            return Err(SimError::BadInput(
                "`at` of the host's ear is not a point of three finite numbers".to_owned(),
            ));
        }
        self.ear = at;
        Ok(())
    }

    /// Where the host listens ([`Sim::listen`]); `None` when it does not.
    pub fn ear(&self) -> Option<[f64; 3]> {
        self.ear
    }

    /// Keeps a `heard` event for its listener's next decision: a shot, as always; a step of a
    /// character of another team, or of none (its own team's steps it lets pass); a signal
    /// that is not the listener's own; a voice of anybody who is not its friend, while a voice
    /// of its side it keeps instead ([`behaviour::Brain::voice`]) and does not go looking
    /// for, and its own neither (`docs/design/sound.md`, *A voice*); never an impact, which
    /// is the shot's consequence and was heard or not.
    fn note_sound(&mut self, kind: &EventKind) {
        let EventKind::Heard {
            who: Some(who),
            target,
            point,
            kind,
            ..
        } = kind
        else {
            return;
        };
        if !self.brains.contains_key(who) || self.sounds.len() >= MAX_PENDING_EVENTS {
            return;
        }
        // A voice of its side moves a behaviour not at all: it is kept for `ai.inspect`, for
        // a behaviour that goes to help, and looked for by nobody. By the sides the sight
        // uses, never by a name; a character's own voice is nobody's to go looking for.
        if matches!(kind, Some(SoundKind::Voice))
            && *who != *target
            && self.are_friends(*who, *target)
        {
            if let Some(brain) = self.brains.get_mut(who) {
                brain.voice = Some(ai::VoiceHeard {
                    who: *target,
                    point: *point,
                    tick: self.tick,
                });
            }
            return;
        }
        let kept = match kind {
            // An impact, a crack, a flyby, an echo and a splash are a sound's consequence,
            // or the fall's or the shot's: what caused it was heard or was not (a
            // character's own splash it hears itself, and does not go looking for). A
            // sound a command started is a thing's own: the character it came from does
            // not go looking for it.
            Some(
                SoundKind::Impact
                | SoundKind::Crack
                | SoundKind::Flyby
                | SoundKind::Echo
                | SoundKind::Splash,
            ) => false,
            Some(SoundKind::Footstep) => !self.are_friends(*who, *target),
            Some(SoundKind::Signal | SoundKind::Voice | SoundKind::Burst) => *who != *target,
            _ => true,
        };
        if kept {
            self.sounds.push((*who, *target, *point));
        }
    }

    /// Whether `id` decides by *whose* sound it heard: a character whose behaviour searches
    /// for cover listens for an enemy that comes round it ([`Sim::think`]). Every other
    /// character asks of a sound only where it started, so the state hash writes whose sound
    /// it was for these listeners only ([`Sim::hash_combat`]).
    fn listens_for_a_source(&self, id: EntityId) -> bool {
        self.world
            .entity(id)
            .and_then(Entity::behaviour)
            .is_some_and(|b| b.cover_search_m > 0.0)
    }

    /// Whether two characters are friends by their sides: of the same side, or of two that
    /// stand to each other as `friend` ([`behaviour::stand_of`]). A character without a side
    /// is nobody's friend.
    fn are_friends(&self, a: EntityId, b: EntityId) -> bool {
        match (self.world.entity(a), self.world.entity(b)) {
            (Some(a), Some(b)) => behaviour::stand_of(&self.world, a, b) == Relation::Friend,
            _ => false,
        }
    }

    /// Keeps an event for [`Sim::take_events`], or counts it as dropped.
    fn push_event(&mut self, tick: u64, kind: EventKind) {
        if self.events.len() < MAX_PENDING_EVENTS {
            self.events.push(Event { tick, kind });
        } else {
            self.dropped_events = self.dropped_events.saturating_add(1);
        }
    }

    /// The behaviours decide: each writes its character's input, and so does each worker
    /// ([`tasks`]): the task it goes to or works on. What the teams and the workers raised
    /// comes back: `contact`, `contact_lost`, `report`, `task_started`, `task_done`.
    fn think(&mut self) -> Vec<EventKind> {
        let mut raised = Vec::new();
        let sounds = std::mem::take(&mut self.sounds);
        let mut decided = Vec::new();
        // Where the behaviours that fight from cover chose to stand, as decided before: what
        // this tick's cover queries keep their friends apart from.
        let covers: Vec<(EntityId, [f64; 2])> = self
            .brains
            .iter()
            .filter_map(|(id, brain)| {
                brain
                    .ai
                    .as_ref()?
                    .cover
                    .map(|c| (*id, [c.at.point[0], c.at.point[2]]))
            })
            .collect();
        // The teams tell their members what they know, and move their overwatch on by a tick
        // (`teams`): from what the behaviours knew at the end of the tick before, so every
        // member decides on the same telling.
        let teams = teams::views(&self.world, &self.team_entities);
        teams::share(
            &teams,
            &self.world,
            &mut self.brains,
            &self.taken_over,
            self.tick,
        );
        teams::overwatch(
            &teams,
            &self.world,
            &self.brains,
            &self.taken_over,
            &mut self.teams,
        );
        // Out of contact, a leader that waits for a follower stands this tick; and what the
        // teams and the behaviours on their own came to know says `contact` once.
        teams::waiting(
            &teams,
            &self.world,
            &self.brains,
            &self.taken_over,
            &mut self.teams,
            self.tick,
        );
        raised.extend(self.contacts.report(
            &teams,
            &self.world,
            &self.brains,
            &self.taken_over,
            self.tick,
        ));
        profile::mark("think: teams");
        // How many workers hold each task, as the tick began: kept as they take and let go.
        let mut claims: BTreeMap<EntityId, u32> = BTreeMap::new();
        for held in self.task_minds.values() {
            *claims.entry(held.target).or_default() += 1;
        }
        let default_behaviour = gamecraft_world::Behaviour::default();
        // What the decisions' cover queries do ([`cover::CoverWork`]): read after the loop,
        // while no decision borrows the world any more.
        let mut cover_work = cover::CoverWork::ZERO;
        let mut ids: Vec<EntityId> = self
            .brains
            .keys()
            .copied()
            .chain(self.workers.iter().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        // The searches for cover share the lines of a tick ([`ai::COVER_RAYS_PER_TICK`]): who
        // waits its turn decides first, the longest waiting first. A decision reads what the
        // tick before left, so the order says who searches and nothing else.
        let waits = |id: &EntityId| {
            let ai = self.brains.get(id)?.ai.as_ref()?;
            ai.cover_waits_since
        };
        ids.sort_by_key(|id| waits(id).unwrap_or(u64::MAX));
        let cover_rays_left = core::cell::Cell::new(ai::COVER_RAYS_PER_TICK);
        let stopped = core::cell::RefCell::new(std::mem::take(&mut self.stopped));
        let moment = perception::Moment::new(&stopped);
        for id in ids {
            if self.taken_over.contains(&id) {
                continue;
            }
            // Before `me` is borrowed: the elevation of its zero is solved and kept.
            let zero = self.zero_in_use(id);
            let elevation_deg = self.cached_elevation(zero);
            let brain = self.brains.get(&id);
            let Some(me) = self.world.entity(id) else {
                continue;
            };
            // A worker without a behaviour walks straight: a behaviour only says how it walks.
            let Some(behaviour) = me
                .behaviour()
                .or_else(|| me.worker().map(|_| &default_behaviour))
            else {
                continue;
            };
            if me.character().is_none() || me.is_down() {
                continue;
            }
            let heard = sounds
                .iter()
                .rev()
                .find(|(who, _, _)| *who == id)
                .map(|(_, _, p)| *p);
            // Who hides behind a cover listens for whoever comes round it.
            let heard_enemy = if self.listens_for_a_source(id) {
                sounds
                    .iter()
                    .filter(|(who, source, _)| {
                        *who == id
                            && self.world.entity(*source).is_some_and(|other| {
                                behaviour::stand_of(&self.world, me, other) == Relation::Enemy
                            })
                    })
                    .map(|(_, _, p)| *p)
                    .min_by(|a, b| {
                        behaviour::horizontal(me.position, *a)
                            .total_cmp(&behaviour::horizontal(me.position, *b))
                    })
            } else {
                None
            };
            let mind = behaviour::Mind {
                world: &self.world,
                heights: self.heights.as_deref(),
                index: &self.index,
                characters: &self.characters,
                me,
                behaviour,
                muzzle_velocity_mps: launcher_in(&self.world, self.slot_in_hands(id), id)
                    .map(Launcher::own_muzzle_velocity_mps),
                launcher: launcher_in(&self.world, self.slot_in_hands(id), id),
                mode: self.fire_mode(id),
                ready_in_s: self
                    .acting_slot(id)
                    .and_then(|keeping| self.magazine_kept(id, keeping))
                    .map_or(0.0, |m| m.ready_in_s),
                sight_height_m: launcher_in(&self.world, self.slot_in_hands(id), id)
                    .and_then(|l| l.sight_height_m)
                    .unwrap_or(0.0),
                elevation_deg,
                shots: self
                    .acting_slot(id)
                    .and_then(|keeping| self.magazine_kept(id, keeping))
                    .map_or(0, |m| m.shots),
                rounds_left: self
                    .acting_slot(id)
                    .and_then(|keeping| self.magazine_kept(id, keeping))
                    .map_or(0, |m| m.left),
                out_of_rounds: self.out_of_rounds(id),
                heard,
                heard_enemy,
                bodies: &self.bodies,
                plants: &self.plants,
                water: &self.water,
                revealed: &self.revealed,
                inputs: &self.inputs,
                solids: &self.solids,
                doors: &self.doors,
                covers: &covers,
                tick: self.tick,
                teams: &teams,
                minds: &self.teams,
                work: core::cell::Cell::new(cover::CoverWork::ZERO),
                cover_rays_left: &cover_rays_left,
                waits_since: brain.and_then(|b| b.ai.as_ref()?.cover_waits_since),
                moment: &moment,
            };
            let mut next = brain.cloned();
            // It keeps its turn by asking again.
            if let Some(ai) = next.as_mut().and_then(|b| b.ai.as_mut()) {
                ai.cover_waits_since = None;
            }
            let walk = self.walks.get_mut(&id);
            // Its way, out of the map for the decision and back in after it: the decision
            // walks it on.
            let mut steer = self.steers.remove(&id);
            let decision = if let Some(worker) = me.worker() {
                tasks::Tasks {
                    minds: &mut self.task_minds,
                    done: &mut self.tasks_done,
                    stalled: &mut self.tasks_stalled,
                    claims: &mut claims,
                    entities: &self.task_entities,
                    open: &mut self.tasks_open,
                    looks: &mut self.task_looks,
                }
                .work(&mind, worker, &mut steer, &mut raised)
            } else if let Some(next) = next.as_mut() {
                mind.decide(next, walk, steer.as_mut())
            } else {
                continue;
            };
            profile::mark("think: what it does");
            cover_work = cover_work.plus(mind.work.get());
            decided.push((id, next, decision, steer));
        }
        self.stopped = stopped.into_inner();
        decided.sort_unstable_by_key(|(id, ..)| *id);
        // The cover queries of the tick's decisions are the run's sums' ([`Sim::cover_work`]).
        self.cover_work = self.cover_work.plus(cover_work);
        // Asked for, giving way and climbing again from this tick on: what the last tick
        // asked is gone.
        self.wanted.clear();
        self.steering.clear();
        self.minds_the_drop.clear();
        self.climb_asks.clear();
        self.door_asks.clear();
        for (id, brain, decision, steer) in decided {
            if let Some(brain) = brain {
                self.brains.insert(id, brain);
            }
            for said in &decision.problems {
                self.problem(format!("the behaviour of entity {id} found {said}"));
            }
            let input = decision.input;
            let finite = [input.forward, input.right, input.yaw_deg, input.pitch_deg]
                .iter()
                .all(|v| v.is_finite());
            if finite {
                self.inputs.insert(id, input);
            }
            if let Some(goal) = decision.wanted {
                self.wanted.insert(id, goal);
            }
            if decision.gives_way {
                self.steering.insert(id, decision.closes_on);
            }
            if decision.link.is_none() {
                self.minds_the_drop.insert(id);
            }
            if let Some(link) = decision.link
                && link.kind == LinkKind::Ladder
            {
                self.climb_asks.insert(id, link.landing);
            }
            if let Some(link) = decision.link
                && link.kind == LinkKind::Door
                && let Some(door) = link.entity
            {
                self.door_asks.insert(
                    id,
                    doors::DoorAsk {
                        door,
                        landing: link.landing,
                    },
                );
            }
            if let Some(steer) = steer {
                self.steers.insert(id, steer);
            }
        }
        raised
    }

    /// The launchers wait a tick, and those whose character holds `fire` shoot: as their mode
    /// says ([`weapon::Trigger::pull`]) where they declare modes, else while `fire` is held.
    /// The entity's own launchers first, in id order, then the slot in the hands of each
    /// character that carries `weapons` ([`weapons`] docs): a switch under way fires nothing.
    fn shoot(&mut self) -> Vec<EventKind> {
        // The ring mounts fire first; the launchers of their gunners stay quiet (`live`
        // below).
        let mut events = self.shoot_mounts();
        let mut thrown = Vec::new();
        let mut acted_on: Vec<(EntityId, combat::Fired)> = Vec::new();
        // The weapons of characters with weapon slots that fired or ran dry: settled after the
        // loop, where the world may change.
        let mut fed_shots: Vec<(EntityId, EntityId)> = Vec::new();
        let mut fed_dry: Vec<EntityId> = Vec::new();
        let ids: Vec<EntityId> = self
            .magazines
            .keys()
            .copied()
            .chain(self.slotted.iter().copied())
            .chain(self.kit_ids.iter().copied())
            .collect();
        for id in ids {
            // Before the entity is borrowed: the elevation of its zero is solved and kept
            // (`None`: a launcher without a zero raises its bore by nothing), and the aim
            // is where the shots before kicked it and where the sway of the sight line has
            // it this tick.
            let zero = self.zero_in_use(id);
            let elevation_deg = self.cached_elevation(zero);
            let kick = self.kick(id).map_or([0.0; 2], |k| [k.up_mrad, k.side_mrad]);
            let sway = self.sway_mrad(id);
            let [recoil_scale, _] = self.handling_of(id);
            let Some(keeping) = self.acting_slot(id) else {
                continue;
            };
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let Some(launcher) = launcher_in(&self.world, self.slot_in_hands(id), id) else {
                self.lower.forget(id);
                continue;
            };
            // A fed weapon fires the rounds of its magazine, the front one first: its launcher
            // is, for this tick, a magazine of the rounds there are in the order they fire.
            let weapon = match keeping {
                Keeping::Item(weapon) => Some(weapon),
                _ => None,
            };
            let fed = weapon.and_then(|w| kit::fed(&self.world, w, &self.chambers));
            let synthetic = fed.as_ref().map(|f| f.launcher(launcher));
            let launcher = synthetic.as_ref().unwrap_or(launcher);
            let (capacity, rate_s) = (launcher.magazine, launcher.rate_s);
            // The recoil of a shot, read before anything of `self` is written.
            let recoil = launcher.recoil.as_deref().copied();
            let Some(mut magazine) = self
                .magazine_kept(id, keeping)
                .or_else(|| Some(Magazine::full(launcher)))
            else {
                continue;
            };
            if let Some(fed) = &fed {
                magazine.left = fed.total();
                magazine.reloading = false;
            }
            // What the launcher throws and how fast it moves, read before anything else of
            // `self` is borrowed. A fed weapon drops its magazine itself ([`kit`] docs).
            let (ejects, drops) = (
                launcher.ejects.is_some(),
                launcher.drops.is_some() && fed.is_none(),
            );
            let carrying = self.bodies.get(&id).map_or([0.0; 3], |b| b.velocity);
            // A character with a transfer under way does not reload: the wait of a reload
            // stands still until it is done.
            let transferring = self.world.is_transferring(id);
            let overshoot_s = if !(transferring && magazine.reloading) {
                magazine.wait(DT, launcher)
            } else {
                0.0
            };
            // The number of the shot this pull fires, if it does: the recoil's draw is
            // numbered by it, as the dispersion's is.
            let number = magazine.shots;
            let mut acted: Option<combat::Fired> = None;
            let input = self.inputs.get(&id).cloned();
            let posture = self.posture_or_default(id);
            let limbs = self.limbs_of(id);
            // The weapon down (lowered on a toggle, or by a run) and coming up: nothing fires
            // until it is up, and a shot asked for while it was down fires in the tick it is
            // ([`lower`] docs). A run is the posture's and the limbs' to allow: a leg with a
            // broken bone runs not, splinted or not ([`Limbs::may_run`]), so it lowers nothing.
            let gate = self.lower.gate(
                id,
                input.as_ref(),
                posture.may_run() && limbs.may_run(),
                lower::raise_ticks_of(launcher),
            );
            // A wounded arm shoots worse and cannot aim; sound limbs change nothing (a share
            // of exactly 1). The breath the character holds steadies the shot, or sways it
            // once spent.
            let spread = self.spread(id) * limbs.spread_share();
            // A body on a vault fires nothing and aims at nothing; nor does one in deep water:
            // it swims, and keeps its weapon up ([`water`] docs, *Swimming*).
            // With a body in its hands the primary action charges a throw, not a shot.
            // With a body that is down in its hold, both hands on its shoulders, it fires
            // nothing ([`drag`] docs).
            let off_hands = self
                .bodies
                .get(&id)
                .is_some_and(|b| b.vaulting.is_some() || b.swimming)
                || self.holding.contains_key(&id)
                || self.dragging.contains_key(&id);
            // A switch under way (a character that carries weapons) fires nothing.
            let switching = keeping != Keeping::Own
                && self
                    .carried
                    .get(&id)
                    .is_some_and(|kept| kept.switching.is_some());
            // A switch or a reload of a character with weapon slots fires nothing.
            let busy = self.kit_busy(id);
            // A gunner serving a ring mount fires the mount's launcher, not its own, and a
            // seat whose `weapons` is false keeps the character's own weapon quiet
            // (`Sim::may_use_own_weapon`; `docs/design/physics.md`, *Seats*).
            let live = entity.character().is_some()
                && !entity.is_down()
                && !off_hands
                && self.mount_at(id).is_none()
                && self.may_use_own_weapon(id)
                && !switching
                && !busy
                && !transferring
                && self.projectiles.len() < combat::MAX_PROJECTILES;
            // A trigger held as the switch that put this weapon in the hands ended was pressed
            // before it was: nothing fires from that hold, only from a press that starts after
            // the switch (`kit::Kit::trigger_held_through`).
            let through = weapon.is_some()
                && self
                    .kits
                    .get(&id)
                    .is_some_and(|kit| kit.trigger_held_through);
            // A shot asked for while the weapon was down fires in the tick the weapon is up,
            // whether the trigger was a click or is held ([`lower`] docs), for a player. A
            // character whose behaviour decides its input (not taken over) holds or pulls its
            // trigger by that decision of the tick: the asked shot fires only if it pulls then
            // (2026-12-07: a soldier that held its fire for a team mate beside it still fired
            // the shot it had asked for while it ran to its cover).
            let decides = self.brains.contains_key(&id) && !self.taken_over.contains(&id);
            let held = (gate.fires && !decides)
                || (gate.up && !through && input.as_ref().is_some_and(|i| i.fire));
            // A launcher with fire modes has a trigger: what its mode makes of the press and
            // the hold. It is kept (and hashed) from the first tick `fire` is held.
            let mut trigger: Option<(Settings, weapon::Pull, bool)> = None;
            let kept = self.settings_kept(id, keeping);
            let wants = if launcher.fire_modes.is_some() && (held || kept.is_some()) {
                let mut kept = kept.unwrap_or_else(|| Settings::new(launcher));
                let pull = kept
                    .trigger
                    .pull(held, kept.mode(launcher), launcher.burst());
                let fires = live && pull.fires();
                trigger = Some((kept, pull, fires));
                fires
            } else {
                live && held
            };
            let pulled = if wants && let Some(i) = input.as_ref() {
                combat::try_fire(
                    &self.field(),
                    entity,
                    launcher,
                    &mut magazine,
                    combat::Shot {
                        shooter: id,
                        from: self.bore(entity, launcher, &posture),
                        yaw_deg: i.yaw_deg,
                        pitch_deg: i.pitch_deg,
                        number: 0,
                        id: self.next_projectile,
                        spread,
                        aiming: i.aiming && limbs.may_aim() && !off_hands && !busy && !transferring,
                        elevation_deg,
                        kick_mrad: kick,
                        sway_mrad: sway,
                        // A character on foot: its own motion is not added.
                        inherit: [0.0; 3],
                    },
                    overshoot_s,
                )
            } else {
                None
            };
            let mut unknown: Option<String> = None;
            // What the pull did: a shot, of the launcher's own round or of the one its
            // magazine names; the name of a round the host handed no card of, or the sentence
            // that refuses a round which would leave at nothing; nothing when nothing was
            // pulled.
            let pulled: Option<combat::PulledShot> = match pulled {
                Some(Ok(shot)) => Some(shot),
                // The launcher names a round the host handed no card of, or names one that
                // would leave its barrel at nothing: said once for a launcher and a round,
                // and the magazine stands until the world is mended.
                Some(Err(refusal)) => {
                    unknown = Some(match refusal {
                        combat::Refusal::Unknown(round) => unknown_round(id, &round),
                        combat::Refusal::Speed(why) => why,
                    });
                    None
                }
                None => None,
            };
            let flies = pulled
                .as_ref()
                .is_some_and(|s| matches!(s.pulled, combat::Pulled::Projectile(_)));
            let blank = matches!(
                pulled.as_ref().map(|s| &s.pulled),
                Some(combat::Pulled::Blank)
            );
            if let Some(combat::PulledShot {
                pulled: what,
                fired,
                round,
                case,
            }) = pulled
            {
                let point = self.bore(entity, launcher, &posture);
                let source = self.shot_source(entity, launcher, point, round.as_deref());
                if let combat::Pulled::Projectile(projectile) = what {
                    self.next_projectile = self.next_projectile.saturating_add(1);
                    self.projectiles.push(*projectile);
                }
                if let Some((kept, pull, _)) = trigger.as_mut() {
                    kept.trigger.shot(*pull);
                }
                if let (Some(weapon), Some(_)) = (weapon, &fed) {
                    fed_shots.push((id, weapon));
                }
                self.record(id, self.tick.saturating_add(1), fired, point, round.clone());
                // The shot kicked the shooter's aim where its launcher has recoil: the next
                // leaves along it, and it comes back from now ([`weapon::Kick`]), by the
                // share the mounts of the weapon and its rest leave of it
                // ([`Sim::handling_of`]).
                if fired.fires()
                    && let Some(recoil) = recoil
                {
                    let [up, side] = weapon::kick_of(self.world.seed, id, number, &recoil);
                    self.kicks.entry(id).or_default().kicked(
                        up * recoil_scale,
                        side * recoil_scale,
                        recoil.recovery_s,
                    );
                }
                // The held parts move with what it did, and a launcher that throws parts
                // throws them: once the shooter is no longer borrowed.
                acted = Some(fired);
                let tick = self.tick.saturating_add(1);
                thrown.extend(parts::thrown(parts::ThrowOf {
                    entity: id,
                    tick,
                    fired,
                    ejects,
                    drops,
                    carrying,
                    number: magazine.shots,
                    case_of: case,
                    posture,
                }));
                if flies || blank {
                    self.reveal(id);
                    // Heard from the start of the tick, when the round starts flying.
                    events.extend(self.start(Some(id), point, source, self.tick, round.as_deref()));
                }
            } else if let Some(round) = unknown {
                if self.unnamed_ammo.insert((id, round.clone())) {
                    self.problem(unknown_round(id, &round));
                }
            } else if wants && magazine.left == 0 {
                // Pulled on an empty weapon with magazines to take: it is reloaded.
                if fed.is_some() {
                    fed_dry.push(id);
                }
                // Pulled on an empty magazine: said once per pull, while it lasts.
                if self.dry_pulled.insert(id) {
                    let point = self.bore(entity, launcher, &posture);
                    self.record(
                        id,
                        self.tick.saturating_add(1),
                        combat::Fired::DRY,
                        point,
                        None,
                    );
                }
            } else {
                self.dry_pulled.remove(&id);
            }
            // A fed weapon never reloads by itself in its timing: the reload is the character's
            // ([`kit`] docs), and what a shot left of the wait is the rate.
            let fresh = if fed.is_some() {
                if acted.is_some() {
                    magazine.ready_in_s = combat::next_wait_s(overshoot_s, rate_s);
                }
                magazine.reloading = false;
                magazine.shots == 0 && magazine.ready_in_s == 0.0
            } else {
                weapons::is_fresh(&magazine, capacity)
            };
            if let Some((kept, _, _)) = trigger {
                self.put_settings(id, keeping, kept);
            }
            self.put_magazine(id, keeping, magazine, fresh);
            if let Some(fired) = acted {
                acted_on.push((id, fired));
            }
        }
        for (id, fired) in acted_on {
            if let Some(states) = self.part_states.get_mut(&id) {
                parts::on_shot(states, fired);
            }
        }
        // The rounds a fed weapon fired leave its magazine; the last one empties it, and the
        // reload that takes the next magazine begins.
        for (id, weapon) in fed_shots {
            if kit::consume(&mut self.world, &mut self.chambers, weapon) == 0 {
                self.kit_events.push(EventKind::Emptied { who: id, weapon });
                self.begin_reload(id, false);
            }
        }
        for id in fed_dry {
            self.begin_reload(id, false);
        }
        // What the shots threw, from the world as it stands: the parts are bodies of their
        // own world from the next tick on.
        for t in &thrown {
            self.throw(t);
        }
        events
    }

    /// Throws the part of `t` from its launcher's model ([`parts::LooseWorld::throw`]); a
    /// refusal of the physics is said once.
    fn throw(&mut self, t: &parts::Thrown) {
        let Some(entity) = self.world.entity(t.entity) else {
            return;
        };
        // The launcher that throws: the character's own, or the weapon item it holds.
        let held = kit::held_weapon(&self.world, entity).and_then(|w| self.world.entity(w));
        let Some(launcher) = held.unwrap_or(entity).launcher() else {
            return;
        };
        if let Some(why) = self.loose.throw(
            &self.world,
            self.heights.as_deref(),
            &self.index,
            entity,
            launcher,
            t,
        ) {
            self.problem(why);
        }
    }

    /// The projectiles fly one tick: their events, those that went through a layer counted.
    fn fly(&mut self) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.projectiles.is_empty() {
            return events;
        }
        let cast = match self.character_lookup {
            CharacterLookup::Walk => combat::Cast::Walk,
            // The characters moved before this, and nothing moves them again until the next
            // tick; what a round can still change is a body's posture (a broken leg drops
            // it where it stands), which the list holds a capsule for too: the cells are
            // made once, for every substep of every projectile.
            CharacterLookup::Cells => {
                self.character_cells
                    .rebuild(&self.world, &self.characters, &self.bodies);
                combat::Cast::Cells(&self.character_cells)
            }
        };
        let heights = self.heights.clone();
        let mut flying = std::mem::take(&mut self.projectiles);
        // The entities found everywhere, once for every round of the tick: those a round may
        // meet, by their boxes. The walk asks each of every ray, as it asks every character.
        let everywhere = match self.character_lookup {
            CharacterLookup::Walk => None,
            CharacterLookup::Cells => Some(self.index.standing_for_rounds(&self.world)),
        };
        let mut tests = combat::FlightTests::default();
        // The vehicles with hit zones, once for every round of the tick.
        let zoned: Vec<EntityId> = self.physics.zoned().collect();
        // Who lies on the ground for every round of the tick.
        let down: Vec<EntityId> = self
            .characters
            .iter()
            .copied()
            .filter(|id| self.world.entity(*id).is_some_and(|e| e.is_down()))
            .collect();
        // Where each round was at the start of the tick and where it came: its crack.
        let mut stretches = Vec::new();
        // The rounds that burst where they struck.
        let mut going_off: Vec<burst::Pending> = Vec::new();
        // Who a round downed, with what momentum it came ([`collapse`]).
        let mut struck: Vec<(EntityId, [f64; 3])> = Vec::new();
        let listening = self.world.sound.is_some() || self.any_feels();
        // The tick being stepped: the one the hit's events are stamped with, and the one a
        // wound's clock counts from.
        let tick = self.tick.saturating_add(1);
        flying.retain_mut(|p| {
            let (from, t_from_s) = (p.position, self.tick as f64 * DT);
            let momentum = p.velocity.map(|v| v * p.mass_kg);
            let (mine, flies) = combat::fly(
                &mut self.world,
                heights.as_deref(),
                &self.index,
                everywhere.as_deref().map(|everywhere| index::Standing {
                    index: &self.index,
                    everywhere,
                }),
                &self.plants,
                &self.characters,
                &down,
                &mut self.bodies,
                &mut self.pending_downs,
                &mut self.bleeds,
                &mut self.wear,
                &mut self.physics,
                &zoned,
                &self.mounts,
                &self.solids,
                &mut self.downs,
                &self.water,
                &cast,
                &mut tests,
                tick,
                p,
            );
            // A round that struck something armed goes off there, off the surface it struck.
            if !flies
                && let Some(contact) = p.bursts.take()
                && let Some((target, point, surface)) = struck_at(&self.world, &mine)
            {
                going_off.push(burst::Pending {
                    cause: burst::Cause::Shot(p.shooter, p.number),
                    who: p.shooter,
                    point,
                    burst: contact.burst,
                    projectile: Some(p.id),
                    round: p.round.clone(),
                    item: None,
                    target,
                    surface,
                    within: None,
                });
            }
            // A fragment is no round of anybody's that passes an ear: its burst was heard.
            if listening && p.burst.is_none() {
                let hit = mine.iter().find_map(|e| match e {
                    EventKind::Hit { point, .. } => Some(*point),
                    _ => None,
                });
                stretches.push(FlightStretch {
                    shooter: p.shooter,
                    round: p.id,
                    from,
                    to: hit.unwrap_or(p.position),
                    t_from_s,
                    mass_kg: p.mass_kg,
                });
            }
            self.layers_crossed = self.layers_crossed.saturating_add(
                u64::try_from(
                    mine.iter()
                        .filter(|e| matches!(e, EventKind::Penetrate { .. }))
                        .count(),
                )
                .unwrap_or(u64::MAX),
            );
            for kind in &mine {
                if let EventKind::Down { target, .. } = kind {
                    struck.push((*target, momentum));
                }
            }
            events.extend(mine);
            flies
        });
        for (target, momentum) in struck {
            self.note_struck(target, momentum);
        }
        // What a round hit, for the break or the felling damage brings about
        // ([`Sim::what_damage_brought_about`]): a breakable or a standing plant with a
        // `health` component is noted here, from the hit, and a plant the way the round was
        // going, from the hit and the shooter's place.
        for kind in &events {
            if let EventKind::Hit {
                shooter,
                target: Some(target),
                point,
                ..
            } = kind
                && self.world.entity(*target).is_some_and(|e| {
                    e.health().is_some()
                        && (e.breakable().is_some()
                            || e.plant().is_some_and(|plant| plant.felled.is_none()))
                })
            {
                self.at_stake.push(*target);
                if *shooter != EntityId::NOBODY {
                    self.at_stake_by.insert(*target, *shooter);
                }
                let from = self.world.entity(*shooter).map(|e| e.position);
                if let Some(from) = from
                    && self
                        .world
                        .entity(*target)
                        .is_some_and(|e| e.plant().is_some_and(|p| p.felled.is_none()))
                {
                    self.note_felling_direction(
                        *target,
                        [point[0] - from[0], 0.0, point[2] - from[2]],
                    );
                }
            }
        }
        self.projectiles = flying;
        self.know_impact_effects(&events);
        for pending in going_off {
            self.round_bursts(pending);
        }
        self.character_tests = self.character_tests.saturating_add(tests.characters);
        self.round_entity_tests = self.round_entity_tests.saturating_add(tests.entities);
        self.cracks = stretches;
        events
    }

    /// The stored input of a character, `None` when it never got one.
    pub fn input(&self, id: EntityId) -> Option<&Input> {
        self.inputs.get(&id)
    }

    /// Every stored input, by character: what the next tick reads, as a save keeps them.
    pub fn inputs(&self) -> &BTreeMap<EntityId, Input> {
        &self.inputs
    }

    /// The body of a character, `None` when the entity is not one.
    pub fn body(&self, id: EntityId) -> Option<&Body> {
        self.bodies.get(&id)
    }

    /// The state a tick of the character `id`'s movement reads and writes; `None` when the
    /// entity is not a character of the running world.
    pub fn character_state(&self, id: EntityId) -> Option<CharacterState> {
        let body = *self.bodies.get(&id)?;
        let entity = self.world.entity(id)?;
        Some(CharacterState {
            position: entity.position,
            rotation_y_deg: entity.rotation_y_deg,
            body,
        })
    }

    /// Puts the character `id` in `state`, as a tick would leave it: its entity's position and
    /// yaw, and its body. A character is looked up everywhere it may be (the spatial index
    /// tests it always), so nothing else needs to follow. Refused, with nothing changed, for
    /// an entity that is not a character of the running world and for a position, a yaw or a
    /// velocity that is not finite.
    pub fn set_character_state(
        &mut self,
        id: EntityId,
        state: &CharacterState,
    ) -> Result<(), SimError> {
        if self.world.entity(id).is_none() {
            return Err(SimError::NoEntity(id));
        }
        if !self.bodies.contains_key(&id) {
            return Err(SimError::NotACharacter(id));
        }
        let numbers = state
            .position
            .iter()
            .chain(state.body.velocity.iter())
            .chain(std::iter::once(&state.rotation_y_deg));
        if numbers.into_iter().any(|n| !n.is_finite()) {
            return Err(SimError::BadInput(format!(
                "the state of character {id} has a position, yaw or velocity that is not a \
                 finite number: {:?}, {}, {:?}",
                state.position, state.rotation_y_deg, state.body.velocity
            )));
        }
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = state.position;
            entity.rotation_y_deg = state.rotation_y_deg;
        }
        self.bodies.insert(id, state.body);
        Ok(())
    }

    /// The actions a pack declares that are on for the character `id`, by name with their
    /// values ([`actions`] docs); `None` while none is.
    pub fn actions_on(&self, id: EntityId) -> Option<&actions::On> {
        self.on.get(&id)
    }

    /// The value of the action `name` of the character `id`: 1 for a button that is on, an
    /// axis's value, 0 when it is off or the entity is no character.
    pub fn action_value(&self, id: EntityId, name: &str) -> f64 {
        self.on
            .get(&id)
            .and_then(|on| on.get(name))
            .copied()
            .unwrap_or(0.0)
    }

    /// Whether the action `name` of the character `id` turned on in the tick that just ran
    /// ([`Sim::step`]): false before the first tick, for one that stayed on, and for one that
    /// is off.
    pub fn action_went_on(&self, id: EntityId, name: &str) -> bool {
        self.went_on.contains(&(id, name.to_string()))
    }

    /// Every `(character, name)` of the actions that turned on in the tick that just ran, in
    /// id and name order: what an expression's `action_went_on` reads.
    pub fn actions_went_on(&self) -> &BTreeSet<(EntityId, String)> {
        &self.went_on
    }

    /// The settings of the launcher of entity `id` as far as an action set them or its
    /// trigger counts ([`weapon::Settings`]): `None` while none is kept (nothing was pressed
    /// and `fire` was never held with modes declared).
    pub fn settings(&self, id: EntityId) -> Option<Settings> {
        if let Some(settings) = self.mount_settings_of(id) {
            return Some(settings);
        }
        self.acting_slot(id)
            .and_then(|keeping| self.settings_kept(id, keeping))
    }

    /// The fire mode the launcher that acts for entity `id` is on ([`Sim::launcher_of`]):
    /// the first of its `fire_modes`, or the one the `fire_mode` action stepped to; `None`
    /// for a launcher without modes.
    pub fn fire_mode(&self, id: EntityId) -> Option<gamecraft_world::FireMode> {
        let launcher = self.launcher_of(id)?;
        launcher.fire_modes.as_ref()?;
        let settings = self
            .mount_settings_of(id)
            .or_else(|| {
                self.acting_slot(id)
                    .and_then(|keeping| self.settings_kept(id, keeping))
            })
            .unwrap_or_else(|| Settings::new(launcher));
        Some(settings.mode(launcher))
    }

    /// The breath of the character `id`: how long it has held it and how long before it is
    /// back ([`weapon::Breath`]); `None` while nothing is held and nothing is to recover.
    pub fn breath(&self, id: EntityId) -> Option<Breath> {
        self.breaths.get(&id).copied()
    }

    /// The kick the shots of its launcher gave the aim of the character `id`
    /// ([`weapon::Kick`]): how far up and sideways its aim is off its look, in milliradians;
    /// `None` while nothing is kicked (no recoil, or fully recovered).
    pub fn kick(&self, id: EntityId) -> Option<Kick> {
        self.kicks.get(&id).copied()
    }

    /// What the attachments of the weapon of the entity `id` change about it
    /// ([`gamecraft_world::Factors`]; `docs/design/attachments.md`, *What an attachment
    /// changes about its weapon*): the factors of every mount of the weapon's tree, multiplied
    /// in the order of the tree. The weapon is the launcher that acts for the entity
    /// ([`Sim::launcher_of`]): the mounts of the entity's own `model`, of the weapon item in
    /// its hands (the item's `model`) or of the `weapons` slot in its hands (the slot's
    /// `attachments`). A gunner serving a ring mount fires the mount's launcher, which has no
    /// mounts; nothing acts for an entity without a launcher. Read from the document every
    /// time, so a mount added, swapped or taken off while the world plays changes the factors
    /// from the next shot, the next tick's sway and the next frame's view; without such a
    /// mount every factor is 1 and nothing is as it was not, bit for bit.
    pub fn weapon_factors(&self, id: EntityId) -> Factors {
        if self.mount_at(id).is_some() {
            return Factors::NONE;
        }
        let Some(entity) = self.world.entity(id) else {
            return Factors::NONE;
        };
        let nothing: &[gamecraft_world::Attachment] = &[];
        let mounts = match keeping_of(&self.world, entity, self.slot_in_hands(id)) {
            Some(Keeping::Own) => entity
                .model()
                .map_or(nothing, |model| model.attachments.as_slice()),
            Some(Keeping::Slot(slot)) => entity
                .weapons()
                .and_then(|weapons| weapons.slots.get(slot))
                .map_or(nothing, |slot| slot.attachments.as_slice()),
            Some(Keeping::Item(weapon)) => self
                .world
                .entity(weapon)
                .and_then(Entity::model)
                .map_or(nothing, |model| model.attachments.as_slice()),
            None => return Factors::NONE,
        };
        Factors::of(mounts)
    }

    /// The rest of the weapon in the hands of the character `id` while it is rested
    /// ([`gamecraft_world::Rest`]; `docs/design/ballistics.md`, *A rested weapon*): the `rest`
    /// of the launcher that acts for it, while the character is on foot on the ground in one of
    /// its stances and does not move (at most [`REST_SPEED_MPS`] over the ground). `None`
    /// otherwise, for a launcher without a `rest`, and for a gunner serving a ring mount.
    /// Nothing of it is kept: it follows from the document and the body.
    pub fn rested(&self, id: EntityId) -> Option<&Rest> {
        if self.mount_at(id).is_some() {
            return None;
        }
        let rest = self.launcher_of(id)?.rest.as_deref()?;
        let body = self.bodies.get(&id)?;
        let [vx, _, vz] = body.velocity;
        let still = body.grounded
            && !body.swimming
            && body.vaulting.is_none()
            && body.climbing.is_none()
            && body.seated.is_none()
            && (vx * vx + vz * vz).sqrt() <= REST_SPEED_MPS;
        let stance = match body.posture.stance() {
            Stance::Stand => RestStance::Stand,
            Stance::Crouch => RestStance::Crouch,
            Stance::Prone => RestStance::Prone,
        };
        (still && rest.stances.contains(&stance)).then_some(rest)
    }

    /// What is left of the kick of a shot and of the sway of the sight line of the entity `id`,
    /// `[recoil, sway]`: what the mounts of its weapon leave ([`Sim::weapon_factors`]) and, at
    /// rest, what the rest leaves of that ([`Sim::rested`], [`Rest::share`]). Exactly the
    /// mounts' own while nothing is rested.
    fn handling_of(&self, id: EntityId) -> [f64; 2] {
        let mounts = self.weapon_factors(id);
        match self.rested(id) {
            Some(rest) => [
                Rest::share(mounts.recoil_scale, rest.recoil_scale),
                Rest::share(mounts.sway_scale, rest.sway_scale),
            ],
            None => [mounts.recoil_scale, mounts.sway_scale],
        }
    }

    /// The magnification of the first-person view while the entity `id` aims through the
    /// weapon in its hands: the `aim_zoom` of the mounts of its weapon, combined
    /// ([`Sim::weapon_factors`]); 1 without such a mount, and for anything that carries no
    /// weapon. The view's field of view is narrowed through the tangent by it, as a lens's
    /// magnification is (`gamecraft_render::held`), met along the aim's way.
    pub fn aim_zoom(&self, id: EntityId) -> f64 {
        self.weapon_factors(id).aim_zoom
    }

    /// The amplitude of the sway of the sight line of the character `id`, milliradians: its
    /// `sway` by the stance it is in, times what its load does to its aim, the share of
    /// its dispersion its breath leaves, the run it took, the walk it is at ([`Sim::moving`])
    /// and what the mounts of its weapon and its rest leave of it ([`sway`] docs;
    /// [`Sim::weapon_factors`], [`Sim::rested`]).
    /// 0 for anything that is not a character with a body, or with its sway set to nothing.
    pub fn sway_amplitude_mrad(&self, id: EntityId) -> f64 {
        let Some(body) = self.bodies.get(&id) else {
            return 0.0;
        };
        let Some(character) = self.world.entity(id).and_then(Entity::character) else {
            return 0.0;
        };
        let sway = character.sway_mrad();
        let stance = match body.posture.stance() {
            Stance::Stand => sway.stand_mrad,
            Stance::Crouch => sway.crouch_mrad,
            Stance::Prone => sway.prone_mrad,
        };
        let load = self.load_factors(id);
        // After a run the sway is greater by the run's factor, in the share of it the
        // character still carries ([`Sim::after_run`]).
        let after_run = 1.0 + (sway.after_run - 1.0) * self.after_run(id);
        // What the mounts of the weapon in the hands and its rest leave of the sway: 1 without
        // either, and then the product is the one it was, bit for bit.
        let [_, sway_scale] = self.handling_of(id);
        // At a walk the sway is greater by the block's `moving`, in the share of the walk the
        // character moves at: exactly 1 without it.
        let moving = sway::moving_factor(sway.moving, self.moving(id));
        let amplitude =
            stance * self.breath_share(id) * load.sway * after_run * sway_scale * moving;
        if amplitude.is_finite() {
            amplitude.max(0.0)
        } else {
            0.0
        }
    }

    /// How much of the run's extra sway the character `id` carries, 0 to 1: it builds up
    /// while it runs on the ground and wears off over the `fade_s` of its `sway` block, by the
    /// same rate, once it stops ([`Sim::sway_amplitude_mrad`]). 0 without a body.
    pub fn after_run(&self, id: EntityId) -> f64 {
        self.wind.get(&id).copied().unwrap_or(0.0)
    }

    /// How much of its walk the character `id` sways by, 0 (standing) to 1 (at its walking
    /// speed or faster): the share of its walking speed it moves at on the ground, eased over
    /// [`sway::MOVING_EASE_S`]. Kept only for a character whose `sway` block says a `moving`
    /// other than 1, 0 for every other ([`Sim::sway_amplitude_mrad`]).
    pub fn moving(&self, id: EntityId) -> f64 {
        self.walk_shares.get(&id).copied().unwrap_or(0.0)
    }

    /// The offset of the sight line of the character `id` at the simulation's time, in
    /// milliradians `[pitch, yaw]` ([`sway::offset_mrad`] with [`Sim::sway_amplitude_mrad`]):
    /// what its shots leave along, and what the window draws. `[0, 0]` for anything that
    /// does not sway.
    pub fn sway_mrad(&self, id: EntityId) -> [f64; 2] {
        self.sway_at(id, self.tick as f64 * DT)
    }

    /// [`Sim::sway_mrad`] at `time_s` instead of the simulation's time: the window's, between
    /// two ticks.
    pub fn sway_at(&self, id: EntityId, time_s: f64) -> [f64; 2] {
        sway::offset_mrad(self.world.seed, id, time_s, self.sway_amplitude_mrad(id))
    }

    /// Whether the lamp of entity `id` shines while the world plays: the word of the
    /// simulation where the `flashlight` action switched it, else the `light` component's own
    /// `on`; `false` without a light.
    pub fn lamp_on(&self, id: EntityId) -> bool {
        self.lamp_on_in(&self.world, id)
    }

    /// [`Sim::lamp_on`] of the entities of `world` as it stands.
    fn lamp_on_in(&self, world: &gamecraft_world::World, id: EntityId) -> bool {
        self.lamps.get(&id).copied().unwrap_or_else(|| {
            world
                .entity(id)
                .and_then(Entity::light)
                .is_some_and(|light| light.on)
        })
    }

    /// Every lamp the simulation switched against the document's word, by entity with whether
    /// it shines: what whoever draws the running world asks [`Sim::lamp_on`] with.
    pub fn lamps_switched(&self) -> &BTreeMap<EntityId, bool> {
        &self.lamps
    }

    /// The incapacitation a wound's clock counts down to for the character `id`
    /// ([`PendingDown`]): `None` while none runs for it (sound, or down already).
    pub fn pending_down(&self, id: EntityId) -> Option<&PendingDown> {
        self.pending_downs.get(&id)
    }

    /// How much the character `id` has bled and how fast it bleeds now ([`bleed`] docs):
    /// `None` while it keeps no record of blood lost (no wound that bleeds and no tourniquet,
    /// or down already). With every bleeding wound under a tourniquet the rate is 0 and the
    /// loss is what stayed. What it lost is counted to the end of the last tick.
    pub fn bleeding(&self, id: EntityId) -> Option<Blood> {
        self.bleeds.get(&id).map(Bleeding::blood)
    }

    /// Every character's body, in id order: the characters of the running world, kept as a
    /// list by [`Sim::replace_world`]. What whoever shows the running world iterates to find
    /// its characters, the same entities in the same order as a search of the world for its
    /// `character` components gives, without walking it (AGENTS.md rule 18).
    pub fn bodies(&self) -> impl Iterator<Item = (EntityId, &Body)> {
        self.bodies.iter().map(|(id, body)| (*id, body))
    }

    /// The things a looker sees besides the characters, in id order: the entities with a
    /// shape, a zone, an interactable or a light and no `character` component
    /// ([`perception::thing_kind`]), each looked up. What whoever asks who sees what iterates
    /// to find them, the same entities in the same order as a search of the world for those
    /// components gives, without walking it (AGENTS.md rule 18). An item in a slot of a
    /// container is among them: that it has no place in the world is asked of the world then
    /// ([`gamecraft_world::World::is_stowed`]).
    pub fn things(&self) -> impl Iterator<Item = &Entity> + '_ {
        self.things
            .iter()
            .filter_map(|id| self.world.entity(*id))
            .inspect(|_| perception::visited_thing())
    }

    /// The things that may have their middle ([`aim::aim_point`]) within `reach_m` metres of
    /// the point `at`, in id order, each looked up: every thing of [`Sim::things`] that has,
    /// and others near it (the things of the cells the reach covers and the things the ticks
    /// changed since the last take-over, wherever they stand: [`thing_cells`]). What a
    /// question of who sees what iterates instead of every thing: it measures each as it
    /// would have measured them all and finds the same, having looked at the few around the
    /// eye (AGENTS.md rule 18; [`perception::things_visited`] counts them). Where the cells
    /// have no answer (an eye or a reach that is not finite, a reach that covers the world)
    /// these are all the things, as [`Sim::things`] gives them.
    pub fn things_near(&self, at: [f64; 3], reach_m: f64) -> impl Iterator<Item = &Entity> + '_ {
        let [x, _, z] = at;
        let ids: std::borrow::Cow<'_, [EntityId]> =
            match self
                .thing_cells
                .near(&self.world, &self.things, [x, z], reach_m)
            {
                Some(near) => std::borrow::Cow::Owned(near),
                None => std::borrow::Cow::Borrowed(self.things.as_slice()),
            };
        let world = &self.world;
        (0..ids.len())
            .filter_map(move |i| world.entity(*ids.get(i)?))
            .inspect(|_| perception::visited_thing())
    }

    /// What the cells of the things hold ([`thing_cells`]): each cell `[x, z]` of the grid
    /// with the things whose middle lay in it at the last take-over, in id order, the cells
    /// in order, and last, under `None`, the things every question is given. The same after a
    /// listed take-over as after a whole one, so two simulations are compared on it.
    pub fn things_by_cell(&self) -> Vec<(Option<[i64; 2]>, Vec<EntityId>)> {
        self.thing_cells.holds()
    }

    /// Advances `ticks` fixed steps (at most [`MAX_STEP_TICKS`]). Never fails and never writes
    /// a non-finite number into the world.
    pub fn step(&mut self, ticks: u32) {
        if !self.refusals_said {
            // A simulation nobody handed graphs (the engine does, before the first step): a
            // behaviour naming a graph that is not there is said once, here.
            self.refusals_said = true;
            let refused: Vec<String> = self
                .brains
                .values()
                .filter_map(|b| b.graph.refused.clone())
                .collect();
            self.say_graphs_refused(&refused);
        }
        let ids: Vec<EntityId> = self.bodies.keys().copied().collect();
        for _ in 0..ticks.min(MAX_STEP_TICKS) {
            // What this tick does is counted as it goes ([`Sim::tick_work`]): what the counters
            // stood at when it began.
            let (solids_before, characters_before) = (self.solid_tests, self.character_tests);
            let looks_before = self.task_looks;
            let poses_before = self.poses_written;
            let commands_before = self.actuator_commands;
            let cover_before = self.cover_work;
            let (held_looks_before, held_tests_before) = (self.held_looks, self.held_solid_tests);
            // The tick being stepped. A clock that counts to it downs its character first,
            // before anything is decided or moved: from this tick on the character is down.
            let stepping = self.tick.saturating_add(1);
            // This tick is the one a record with a control on asked for, if any did: from here
            // on a change belongs to the next tick.
            self.move_pending = false;
            // The transfers that land in this tick land first, before anyone fires or moves.
            let transfers = self.finish_transfers(stepping);
            // What cannot hold a body any longer lets go of it first.
            let mut let_go = self.keep_holdings();
            // And what cannot go on dragging a body lets go of it ([`drag`]).
            let let_drag: Vec<EventKind> = self.keep_drags();
            let mut downs = self.expire_pending(stepping);
            // Then the characters down and alive whose clock ran out die.
            downs.extend(self.expire_downs(stepping));
            // The actions that turn on in this tick are this tick's.
            self.went_on.clear();
            // What went down since, by a clock just now or by a command, treats nobody and
            // is not treated; then what is done at the start of this tick is applied.
            let mut treatments = self.drop_broken_treatments(stepping);
            treatments.extend(self.finish_treatments(stepping));
            // What a tourniquet left on costs the limb it is on, counted from the tick it
            // went on ([`ischaemia`]), after the applications of this tick.
            treatments.extend(self.starve_limbs());
            // A reveal ends with the tick it was counted to.
            self.revealed.retain(|_, until| *until > self.tick);
            // The switches under way count down: the one that ends in this tick puts its slot
            // in the hands before anybody fires.
            self.count_switches();
            self.count_kits();
            profile::mark("clocks and treatments");
            // What the workers begin and finish is said before anything moves on it.
            for kind in self.think() {
                self.push_event(stepping, kind);
            }
            profile::mark("think: applied");
            // The seats of the characters that are down let go of what they held: from this
            // tick a driver that is down asks nothing of its vehicle ([`seats`]).
            self.seats_of_the_down_let_go();
            self.drive_all();
            self.swing_doors();
            self.turn_all();
            self.adjust_stances();
            self.adjust_paces();
            self.adjust_zeroes();
            self.recover_aims();
            self.breathe();
            self.wind_down();
            self.ease_walk_shares();
            self.stand_to_jump();
            profile::mark("controls");
            // The characters that steer give way to the others this tick ([`avoid`]).
            let crowd = avoid::Crowd::gather(
                &self.world,
                &self.bodies,
                &self.inputs,
                &self.characters,
                &self.steering,
                &self.loads,
            );
            if let Some(crowd) = &crowd {
                let work = crowd.work();
                self.avoid_work.looks = self.avoid_work.looks.saturating_add(work.looks);
                self.avoid_work.points = self.avoid_work.points.saturating_add(work.points);
            }
            // The characters move; the index of what can be met is theirs to keep current.
            self.started = 0;
            // The pulls of this tick, before anyone moves: a body that is dragged goes
            // towards its holder's hands ([`Sim::drag_pulls`]), through its own step below.
            let pulls = self.drag_pulls();
            // Who set out to walk and what came of it ([`held_back`]).
            let mut walked: Vec<crate::held_back::Walked> = Vec::new();
            let mut progresses: BTreeMap<EntityId, f64> = BTreeMap::new();
            let tests = Cell::new(0u64);
            let mut vaults: Vec<EventKind> = Vec::new();
            // The throws of this tick: spent in the loop, said after it.
            let mut throws: Vec<EventKind> = Vec::new();
            // The characters whose jump begins this tick.
            let mut jumped_now: Vec<EntityId> = Vec::new();
            // The lamps the `flashlight` action switched in this tick.
            let mut lamps: Vec<EventKind> = Vec::new();
            // The `weapon` presses of this tick and the fire mode presses of characters that
            // carry weapons: spent in the loop, made after it.
            let mut switches: Vec<(EntityId, Switch)> = Vec::new();
            let mut modes: Vec<EntityId> = Vec::new();
            // The presses of characters with weapon slots: a switch, and a reload.
            let mut kit_asks: Vec<(EntityId, kit::Ask)> = Vec::new();
            let mut kit_reloads: Vec<EntityId> = Vec::new();
            // The presses of `reload` of the characters without weapon slots: a launcher's.
            let mut plain_reloads: Vec<EntityId> = Vec::new();
            // The presses of `raise_held`, spent after the loop: a weapon lowered or raised.
            let mut lower_asks: Vec<EntityId> = Vec::new();
            // Who landed from a fall in this tick, and how fast.
            let mut landings: Vec<(EntityId, falls::Landing)> = Vec::new();
            // The landings in water, that splash ([`water`], *Splashes*).
            let mut splashes: Vec<EventKind> = Vec::new();
            let mut pushes = Vec::new();
            // The loose items every character passes over are no obstacle for any walk in
            // this loop, and nothing anybody stands on: out of the solids until it stepped.
            profile::mark("avoidance");
            let loose = self.take_out_loose();
            for &id in &ids {
                let Some(entity) = self.world.entity(id) else {
                    continue;
                };
                let Some(character) = entity.character() else {
                    continue;
                };
                // A seated character does not walk: its seat moves it, after the vehicles did
                // ([`Sim::seat_riders`]), and its input drives the vehicle.
                if self
                    .bodies
                    .get(&id)
                    .is_some_and(|body| body.seated.is_some())
                {
                    continue;
                }
                // One whose body fell lies where its fall has it ([`Sim::step_falls`]).
                if self.lies_fallen(id) {
                    continue;
                }
                // The bodies the layers keep from this character are no obstacles for its
                // walk: out of the solids until it stepped.
                let through =
                    walked_through(&self.world, &self.layers, &self.rigids, &self.solids, id);
                for body in &through {
                    self.solids.remove_body(*body);
                }
                let around = Surroundings {
                    heights: self.heights.as_deref(),
                    solids: &self.solids,
                    index: &self.index,
                    tests: &tests,
                    water: &self.water,
                    runoff: &self.runoff,
                };
                let mut state = State {
                    position: entity.position,
                    rotation_y_deg: entity.rotation_y_deg,
                    body: self.bodies.get(&id).copied().unwrap_or_default(),
                };
                // A character that is down takes no input; a vault it was on ends where it
                // stands, a ladder it was on is let go, and it falls from there.
                let input = if entity.is_down() {
                    state.body.vaulting = None;
                    state.body.climbing = None;
                    None
                } else {
                    // One that drags a body walks backwards, facing it, and runs, jumps and
                    // vaults not ([`drag`] docs).
                    self.inputs
                        .get(&id)
                        .map(|stored| self.drag_input(id, stored))
                };
                // A ladder: the behaviour asks for the climb of the link it reached, and the
                // body goes up from where it stands ([`climb`]) until it lets go (the ask
                // stops) or stands at the landing.
                if let Some(&landing) = self.climb_asks.get(&id) {
                    if state.body.climbing.is_none()
                        && state.body.grounded
                        && state.body.vaulting.is_none()
                        && let Some(climb) = Climb::new(state.position, landing)
                    {
                        state.body.climbing = Some(climb);
                    }
                } else if state.body.climbing.is_some() {
                    state.body.climbing = None;
                    state.body.grounded = false;
                    state.body.velocity = [0.0; 3];
                }
                // A jump asks for a vault first (`docs/design/vault.md`): an obstacle it may
                // take in reach ahead is taken instead of the jump; none, and it jumps.
                if let Some(i) = input.as_ref()
                    && (i.vault || i.jump)
                {
                    // The press is spent on this tick, a vault or none: held on, it does
                    // nothing until it is true again.
                    if let Some(stored) = self.inputs.get_mut(&id) {
                        stored.vault = false;
                    }
                    let lying = state.body.posture.stance() == Stance::Prone;
                    if state.body.vaulting.is_none()
                        && state.body.grounded
                        && !lying
                        && let Some((obstacle, vault)) =
                            around.find_vault(&state, character, i.yaw_deg)
                    {
                        vaults.push(EventKind::Vault {
                            who: id,
                            target: obstacle,
                            kind: vault.kind,
                            height_m: vault.height_m(),
                        });
                        state.body.vaulting = Some(vault);
                    }
                }
                // The presses of the fire mode and of the lamp are spent on this tick, a
                // change or none: held on, they do nothing until they are true again.
                if let Some(i) = input.as_ref() {
                    if i.fire_mode
                        && let Some(launcher) = entity.launcher()
                        && launcher.fire_modes.is_some()
                    {
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.fire_mode = false;
                        }
                        let mut settings = self
                            .settings
                            .get(&id)
                            .copied()
                            .unwrap_or_else(|| Settings::new(launcher));
                        settings.next_mode(launcher);
                        let mode = settings.mode(launcher);
                        self.settings.insert(id, settings);
                        // The selector lever follows the fire mode where the launcher declares
                        // it, and the picture is told, to play the lever's clip.
                        if parts::follow_selector(&mut self.part_states, id, launcher, mode) {
                            let posture = self.posture_or_default(id);
                            let point = self.bore(entity, launcher, &posture);
                            let tick = self.tick.saturating_add(1);
                            self.fired
                                .entry(id)
                                .or_insert_with(|| Self::selector_shots(id, tick, mode, point));
                        }
                    } else if i.fire_mode && (entity.weapons().is_some() || kit::is_kit(entity)) {
                        // The slot in the hands steps its own mode, after the loop (where
                        // the selector lever follows it too).
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.fire_mode = false;
                        }
                        modes.push(id);
                    }
                    if let Some(ask) = &i.weapon
                        && entity.weapons().is_some()
                    {
                        // The press is spent on this tick, a switch or none: the switch is
                        // made after the loop.
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.weapon = None;
                        }
                        switches.push((id, ask.clone()));
                    }
                    // A press of `reload` is spent on this tick, a reload or none: the fed
                    // weapon in the hands takes a magazine ([`kit`] docs), and any other
                    // launcher in the hands, a plain one's or a slot's, refills with rounds
                    // left or empty ([`Sim::begin_reload`]).
                    if i.reload {
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.reload = false;
                        }
                        if kit::is_kit(entity) {
                            kit_reloads.push(id);
                        } else {
                            plain_reloads.push(id);
                        }
                    }
                    if kit::is_kit(entity) {
                        // The presses are spent on this tick, a switch or none: made after
                        // the loop.
                        let ask = match (i.weapon_slot, i.weapon_switch, i.weapon_previous) {
                            (Some(key), _, _) => Some(kit::Ask::Slot(key)),
                            (None, true, _) => Some(kit::Ask::Next),
                            (None, false, true) => Some(kit::Ask::Previous),
                            (None, false, false) => None,
                        };
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.weapon_slot = None;
                            stored.weapon_switch = false;
                            stored.weapon_previous = false;
                        }
                        kit_asks.extend(ask.map(|ask| (id, ask)));
                    }
                    if i.flashlight && entity.light().is_some() {
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.flashlight = false;
                        }
                        let on = !self.lamp_on_in(&self.world, id);
                        // Back on the document's word: nothing is kept (or hashed) for it.
                        if entity.light().is_some_and(|light| light.on == on) {
                            self.lamps.remove(&id);
                        } else {
                            self.lamps.insert(id, on);
                        }
                        lamps.push(EventKind::Lamp {
                            who: id,
                            target: id,
                            on,
                        });
                    }
                    // A press of `raise_held` is spent on this tick, a toggle or none: made
                    // after the loop.
                    if i.raise_held {
                        if let Some(stored) = self.inputs.get_mut(&id) {
                            stored.raise_held = false;
                        }
                        lower_asks.push(id);
                    }
                }
                // One that gives way walks the course chosen for it and is kept out of the
                // characters with the right of way over it; every other moves as before.
                // A body that is dragged moves by its pull alone ([`Sim::drag_pulls`]).
                let (led, discs) = match (pulls.get(&id), crowd.as_ref().and_then(|c| c.course(id)))
                {
                    (Some(pull), _) => (motion::Led::Pull(*pull), Vec::new()),
                    (None, Some(course)) => {
                        let feet = state.position[1];
                        let top = feet + state.body.posture.collider_height(character);
                        let discs = crowd
                            .as_ref()
                            .map_or_else(Vec::new, |c| c.right_of_way(id, feet, top));
                        (motion::Led::Course(course), discs)
                    }
                    (None, None) => (motion::Led::None, Vec::new()),
                };
                let hurts = |landing| falls::would_hurt(entity, landing);
                let minds = self
                    .minds_the_drop
                    .contains(&id)
                    .then_some(&hurts as &dyn Fn(falls::Landing) -> bool);
                let Stepped {
                    state: next,
                    landing_mps,
                    push,
                    jumped,
                    wanted,
                } = around.step(
                    state,
                    &self.loaded_for_a_drag(id, character),
                    input.as_ref(),
                    led,
                    &discs,
                    dive::Under {
                        // A diver: its eye was under water at the end of the last tick
                        // ([`dive`]).
                        diver: self.divers.get(&id).is_some_and(|diver| diver.under),
                        // Down, dead or alive: in deep water it floats at the surface.
                        down: entity.is_down(),
                    },
                    minds,
                );
                // On its feet, not on a vault or a ladder before the step: a body in
                // the air, or carried over a link, makes no progress to count.
                let on_foot = state.body.grounded
                    && state.body.vaulting.is_none()
                    && state.body.climbing.is_none();
                let stood = [state.position[0], state.position[1], state.position[2]];
                let height = state.body.posture.collider_height(character);
                let radius_m = character.radius_m;
                // One that is down and falls goes on at the speed it had before this step
                // ([`collapse`]): a step without input stops a body at once, and whether it
                // moved, and how it carries on, is read at the end of the tick, when its fall
                // is chosen. It stood still this tick; from the next the fall carries it.
                let falls_now = entity.is_down()
                    && character.collapse.is_some()
                    && !self.fallen.contains_key(&id)
                    && !self.falls_given;
                if let Some(entity) = self.world.entity_mut(id) {
                    entity.position = next.position;
                    entity.rotation_y_deg = next.rotation_y_deg;
                }
                let mut body = next.body;
                if falls_now {
                    [body.velocity[0], body.velocity[2]] =
                        [state.body.velocity[0], state.body.velocity[2]];
                }
                self.bodies.insert(id, body);
                // What it set out to do and what came of it, for who is held back
                // ([`held_back`]): read after its place moved and after every character did.
                // A character that walks the mesh this tick set out along the course
                // avoidance chose for it; every other (one that walks straight, or as its
                // input says: a player's, an agent's) set out along the step its input asks
                // for, or did not set out at all.
                let on_the_mesh = crowd.as_ref().and_then(|crowd| crowd.intent(id));
                let own = if on_the_mesh.is_some() {
                    None
                } else {
                    avoid::Intent::set_out(wanted)
                };
                let set_out = on_the_mesh.or(own);
                let (speed, dir) = match set_out {
                    Some(set_out) => (set_out.speed, set_out.dir),
                    None => (0.0, (0.0, 0.0)),
                };
                let (dx, dz) = (next.position[0] - stood[0], next.position[2] - stood[2]);
                let progress = if speed >= crate::held_back::HELD_MIN_SPEED_MPS {
                    dx * dir.0 + dz * dir.1
                } else {
                    0.0
                };
                progresses.insert(id, progress);
                let landed = next.body.grounded
                    && next.body.vaulting.is_none()
                    && next.body.climbing.is_none();
                if let (Some(intent), true, true) = (set_out, on_foot, landed) {
                    walked.push(crate::held_back::Walked {
                        id,
                        from: [stood[0], stood[2]],
                        intent,
                        walks_the_mesh: on_the_mesh.is_some(),
                        feet: stood[1],
                        height,
                        radius: radius_m,
                    });
                }
                // With a body in its hands, the primary action charges a throw and letting it
                // go throws the body along the look ([`throw`] docs).
                if let Some(i) = input.as_ref()
                    && let Some(kind) = self.hold_tick(id, i.fire)
                {
                    throws.push(kind);
                }
                // A press of `grab`: the character takes hold of the nearest body that is down
                // or lets go of the one it drags ([`drag`] docs). Spent on this tick, whether
                // or not anything was taken. Its event is this tick's.
                if input.as_ref().is_some_and(|i| i.grab)
                    && let Some(stored) = self.inputs.get_mut(&id)
                {
                    stored.grab = false;
                    if let Some(kind) = self.press_grab(id) {
                        let_go.push(kind);
                    }
                }
                // A jump that begins this tick may make a carrier let go ([`Sim::fumbles`]).
                if jumped {
                    jumped_now.push(id);
                }
                // The tick the feet of a body cross the surface of a water area going down, in
                // a fall or by landing in it: the speed it enters the water with is kept
                // until it lands, and is what a landing in water deep enough to swim in costs
                // by ([`falls`]).
                let under = self
                    .water
                    .landing(next.position[0], next.position[2], next.position[1])
                    .is_some();
                let crossing = under && self.water.landing(stood[0], stood[2], stood[1]).is_none();
                let entry_mps = if next.body.grounded {
                    landing_mps
                } else if next.body.velocity[1] < 0.0 {
                    Some(-next.body.velocity[1])
                } else {
                    None
                };
                if crossing && let Some(entry_mps) = entry_mps {
                    self.water_entries.insert(id, entry_mps);
                }
                // What a landing costs by ([`falls`]): the speed of the fall when the feet
                // reach the ground, or the bed under water too shallow to swim in; in water
                // deep enough to swim in, where a swimmer lands on the surface and anybody
                // else on the bed under it, the speed the body entered the water with.
                if let Some(speed_mps) = landing_mps {
                    let deep = next.body.swimming
                        || self
                            .water
                            .depth_at(next.position[0], next.position[2], next.position[1])
                            .is_some_and(|depth| depth > water::WADE_MAX_DEPTH_M);
                    landings.push((
                        id,
                        falls::Landing {
                            speed_mps,
                            entry_mps: if deep {
                                self.water_entries.get(&id).copied()
                            } else {
                                None
                            },
                        },
                    ));
                }
                // The entry is spent by the landing, and kept no longer than the body is under
                // a surface, falling.
                if self.water_entries.contains_key(&id) && (next.body.grounded || !under) {
                    self.water_entries.remove(&id);
                }
                // A landing in water splashes where the feet went in, swimmer or wader alike.
                if let Some(speed_mps) = landing_mps.filter(|s| *s > water::SPLASH_MIN_MPS)
                    && let Some((area, level)) =
                        self.water
                            .landing(next.position[0], next.position[2], next.position[1])
                {
                    splashes.push(EventKind::Splash {
                        projectile: None,
                        who: id,
                        target: area,
                        point: [next.position[0], level, next.position[2]],
                        speed_mps,
                    });
                }
                pushes.extend(push);
                for body in &through {
                    self.solids.update_body(&self.world, *body);
                }
            }
            self.put_back_loose(&loose);
            // What the presses of the loop asked of a character's slots: the fire mode of the
            // one in the hands, then the switches, in id order of the characters.
            for id in modes {
                let Some(keeping) = self.acting_slot(id) else {
                    continue;
                };
                let Some(launcher) = launcher_in(&self.world, self.slot_in_hands(id), id)
                    .filter(|launcher| launcher.fire_modes.is_some())
                else {
                    continue;
                };
                let mut settings = self
                    .settings_kept(id, keeping)
                    .unwrap_or_else(|| Settings::new(launcher));
                settings.next_mode(launcher);
                let mode = settings.mode(launcher);
                // The selector lever follows the fire mode where the launcher declares it,
                // and the picture is told, to play the lever's clip (as its own launcher's
                // does in the loop).
                let moved = parts::follow_selector(&mut self.part_states, id, launcher, mode);
                if moved && let Some(entity) = self.world.entity(id) {
                    let posture = self.posture_or_default(id);
                    let point = self.bore(entity, launcher, &posture);
                    let tick = self.tick.saturating_add(1);
                    self.fired
                        .entry(id)
                        .or_insert_with(|| Self::selector_shots(id, tick, mode, point));
                }
                self.put_settings(id, keeping, settings);
            }
            let mut switched: Vec<EventKind> = Vec::new();
            for (id, ask) in switches {
                if let Some(kind) = self.switch_weapon(id, &ask) {
                    switched.push(kind);
                }
            }
            for (id, ask) in kit_asks {
                self.kit_switch(id, ask);
            }
            for id in kit_reloads.into_iter().chain(plain_reloads) {
                self.begin_reload(id, true);
            }
            for id in lower_asks {
                self.toggle_lowered(id);
            }
            self.solid_tests = self.solid_tests.saturating_add(tests.get());
            for (id, wanted) in pushes {
                self.physics.push_from_character(id, wanted);
            }
            // Every character moved: a carrier that jumped, or that another ran into, lets go
            // of what it holds when its block says so ([`throw`], *A fumble*); then who is
            // held back, and by what, is read from all of them.
            for kind in self.fumbles(&jumped_now) {
                throws.push(kind);
            }
            let held_events = self.note_held_back(&walked, &progresses, crowd.as_ref(), stepping);
            profile::mark("character movement");
            let ran_out = self.step_rigids();
            profile::mark("physics: settle");
            self.contact_hits();
            // The felled trunks that have fallen past horizontal are released from their
            // stumps and go on as free bodies; those that came to rest are said to land.
            let trunks_landed = self.settle_fellings();
            // The loose items that came to rest in the step lie still from now on.
            let landed = self.settle_loose();
            // The landings hurt, in id order of the characters that landed; then the shots.
            let mut falls = Vec::new();
            for (id, landing) in landings {
                falls.extend(self.landed(id, landing));
            }
            // The sounds of the tick: the shots, then each impact where it hit, then the steps
            // taken this tick (gathered first, started last, so the cap counts the shots and
            // the impacts before them).
            profile::mark("contacts and landings");
            let steps = self.footsteps();
            let actions = self.sync_actions();
            // The mounts turn towards where their gunners look, now the vehicles moved.
            self.step_mounts();
            // Now that every mover has stepped, the children of what moved are carried.
            self.carry_children();
            profile::mark("footsteps, actions, mounts, children");
            let shots = self.shoot();
            let mut hits = self.fly();
            // What goes off sees the bodies where the tick put them, after the rounds.
            hits.extend(self.go_off());
            profile::mark("weapons and projectiles");
            // What a hit broke or brought down: a breakable at no health, a tree used up,
            // each said with the one whose round did it.
            let at_stake_by = std::mem::take(&mut self.at_stake_by);
            let brought_about = self.what_damage_brought_about(&at_stake_by);
            // Who a round hit or a fall hurt in this tick, before the events go their way:
            // it interrupts whoever treats among them.
            let hurt = hurt_of(&hits, &falls);
            let cracks = std::mem::take(&mut self.cracks);
            self.tick = self.tick.saturating_add(1);
            // The parts thrown in this tick fall from now on.
            let rested = self.loose.step(self.tick);
            self.settle_dropped(rested);
            // Who went down in the tick begins to fall, and the bodies that fell go on.
            let (rests, fall_probes) = self.step_falls();
            // The tick is over: what bleeds has bled a tick's worth, and the plates that
            // wear are brought in line with the world (a character gone, a plate swapped).
            self.bleed_a_tick();
            // Who went under water and who came out, and what a spent breath cost
            // ([`dive`], *Diving and breath*), after the characters moved.
            let tick = self.tick;
            for kind in self.dive_tick(tick) {
                self.push_event(tick, kind);
            }
            self.sync_wear();
            // The clock stands at its end (a world without one keeps its time), and the
            // ground has wet or dried by this tick's rain, for the next tick's wheels.
            if let Some(clock) = &self.clock {
                clock.write(&mut self.world.environment, self.tick);
            }
            wetness::step(&mut self.world.environment);
            profile::mark("damage, loose items, bleeding, wear, clock");
            // The water on the ground runs, soaks and dries every third tick: between the
            // ground's own wetting and drying, which it reads, and the wheels that read it.
            let runoff_stepped = self.tick.is_multiple_of(RUNOFF_STEP_TICKS);
            if runoff_stepped {
                self.runoff
                    .step(&self.world, self.heights.as_deref(), self.water.areas());
            }
            // What the wheels packed is written into the document at its pace.
            self.write_compaction();
            profile::mark("soil and runoff");
            self.detect(&ids);
            profile::mark("triggers: zones, timers, interactions");
            for kind in transfers {
                self.push_event(tick, kind);
            }
            for kind in held_events {
                self.push_event(tick, kind);
            }
            // The tyres that ran out of air in the step, each once.
            for kind in ran_out {
                self.push_event(tick, kind);
            }
            for kind in landed {
                self.push_event(tick, kind);
            }
            for kind in rests {
                self.push_event(tick, kind);
            }
            for kind in trunks_landed {
                self.push_event(tick, kind);
            }
            for kind in downs.drain(..) {
                self.push_event(tick, kind);
            }
            for kind in treatments {
                self.push_event(tick, kind);
            }
            for kind in let_go.drain(..) {
                self.push_event(tick, kind);
            }
            for kind in let_drag {
                self.push_event(tick, kind);
            }
            for kind in vaults {
                self.push_event(tick, kind);
            }
            for kind in throws {
                self.push_event(tick, kind);
            }
            for kind in actions {
                self.push_event(tick, kind);
            }
            for kind in lamps {
                self.push_event(tick, kind);
            }
            let kit_said = self.take_kit_events();
            for kind in switched.into_iter().chain(kit_said) {
                self.push_event(tick, kind);
            }
            // A splash of a landing of the tick is one of the tick's sounds: they are made
            // before anything more is given out, and said after the landings they came of.
            let sounds = self.sounds_of(steps, shots, hits, &splashes);
            for kind in falls.into_iter().chain(splashes) {
                self.push_event(tick, kind);
            }
            for kind in sounds {
                self.note_sound(&kind);
                self.push_event(tick, kind);
            }
            // What a round of this tick broke or brought down: said after the round's `hit`.
            for kind in brought_about {
                self.push_event(tick, kind);
            }
            // What a round or a landing of this tick did to who treats or is treated: said
            // after their `down`. Then what those and the ticks' inputs ended: a treater
            // that was hit or hurt, that moved or fired, or a target out of its reach.
            for kind in self.drop_broken_treatments(tick) {
                self.push_event(tick, kind);
            }
            for kind in self.interrupt_treatments(tick, &hurt) {
                self.push_event(tick, kind);
            }
            profile::mark("events and sounds");
            self.feel(&cracks);
            self.hear_passes(cracks);
            // What reached the ears in this tick, after everything else that happened in it.
            self.flush_arrivals();
            profile::mark("perception");
            // What reached every ear that could hear it, and a second passed, is not listed.
            self.recent.retain(|s| s.until_tick > self.tick);
            // A surface an echo showed is shown no longer once its tick passed.
            if self
                .reveals
                .first()
                .is_some_and(|r| r.until_tick <= self.tick)
            {
                self.reveals.retain(|r| r.until_tick > self.tick);
            }
            // The tick is over: its work is the difference ([`TickWork`]), kept for
            // `sim.state` and added to the run's.
            self.tick_work = TickWork {
                solid_tests: self.solid_tests.saturating_sub(solids_before),
                character_tests: self.character_tests.saturating_sub(characters_before),
                physics: self.physics.last_work(),
                task_looks: self.task_looks.saturating_sub(looks_before),
                cover_rays: self.cover_work.rays.saturating_sub(cover_before.rays),
                cover_weighs: self.cover_work.weighs.saturating_sub(cover_before.weighs),
                runoff_cells: if runoff_stepped {
                    self.runoff.work().cells as u64
                } else {
                    0
                },
                runoff_visits: if runoff_stepped {
                    self.runoff.work().visits as u64
                } else {
                    0
                },
                held_looks: self.held_looks.saturating_sub(held_looks_before),
                held_solid_tests: self.held_solid_tests.saturating_sub(held_tests_before),
                poses_written: self.poses_written.saturating_sub(poses_before),
                actuator_commands: self.actuator_commands.saturating_sub(commands_before),
                fall_probes,
            };
            self.tick_cover = self.cover_work.minus(cover_before);
            self.physics_work = self.physics_work.plus(self.tick_work.physics);
            profile::mark("tick end");
        }
    }

    /// The steps taken in the tick that just moved the characters, in id order of who took
    /// them (a world with `sound` settings; nothing otherwise): a character on the ground
    /// that went, at the speed it goes, past another stride since its last step. How far it
    /// has gone since then is kept per character ([`Sim::strides`]) and is part of the state
    /// hash. The characters have moved: a step is where the character stands now.
    fn footsteps(&mut self) -> Vec<SoundSource> {
        let Some(settings) = self.world.sound.clone() else {
            return Vec::new();
        };
        let stride = settings.footstep.stride_m;
        let tick = self.tick.saturating_add(1);
        let mut out = Vec::new();
        let ids: Vec<EntityId> = self.bodies.keys().copied().collect();
        for id in ids {
            let Some(body) = self.bodies.get(&id).copied() else {
                continue;
            };
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let [vx, _, vz] = body.velocity;
            let speed = (vx * vx + vz * vz).sqrt();
            // On the ground, not in the water: a swimmer's strokes are not steps (the sound
            // of water is a splash's, [`Sim::sounds_of`]).
            if !body.grounded || body.swimming {
                continue;
            }
            // The pace of its input, when it gave one.
            let pace = self.inputs.get(&id).map_or(pace::DEFAULT, |i| i.pace);
            let Some(level_db) =
                sound::footstep_level_db(&settings, &body.posture, speed, character, pace)
            else {
                continue;
            };
            let gone = self.strides.get(&id).copied().unwrap_or(0.0) + speed * DT;
            if gone < stride {
                self.strides.insert(id, gone);
                continue;
            }
            // One step a tick, however far the way was (a character carried along).
            let steps = (gone / stride).floor();
            let left = if steps.is_finite() && steps >= 1.0 {
                gone - steps * stride
            } else {
                0.0
            };
            // The surface under the foot, before the step is kept.
            let surface = self.surface_under(id, entity.position);
            self.strides.insert(id, left);
            out.push(SoundSource {
                kind: SoundKind::Footstep,
                source: id,
                point: entity.position,
                level_db,
                tick,
                // Heard with the tick's sounds, from the start of the tick.
                start_tick: tick.saturating_sub(1),
                until_tick: 0,
                round: None,
                surface,
                event: None,
                own_hears: false,
                ai_hears: true,
            });
        }
        out
    }

    /// The events of the sounds of the tick that just ended: those of the shots (as they
    /// were heard), then each `hit` and what follows it with the `heard` of its impact's
    /// sound and each `splash` of a round with the `heard` of its own, then the `heard` of
    /// the steps, then those of the `splashes` of the landings of the tick. The cap on sounds
    /// counts them in that order.
    fn sounds_of(
        &mut self,
        steps: Vec<SoundSource>,
        shots: Vec<EventKind>,
        hits: Vec<EventKind>,
        splashes: &[EventKind],
    ) -> Vec<EventKind> {
        let mut out = shots;
        // The sources are of the tick that just ended; the sounds started with the tick
        // (as the round of a shot does, whose age is 0 then).
        let tick = self.tick;
        let started = tick.saturating_sub(1);
        for kind in hits {
            let source = match &kind {
                EventKind::Burst { .. } => self.burst_source(&kind),
                // A fragment's impact and that of a round that bursts are one with the burst.
                EventKind::Hit { burst: Some(_), .. } | EventKind::Hit { bursts: true, .. } => None,
                EventKind::Hit {
                    shooter,
                    target,
                    point,
                    normal,
                    material,
                    plate,
                    round,
                    ..
                } => self.world.sound.as_ref().map(|settings| SoundSource {
                    kind: SoundKind::Impact,
                    source: *shooter,
                    point: ray::along(*point, *normal, sound::IMPACT_OFF_SURFACE_M),
                    level_db: settings.impact_db,
                    tick,
                    start_tick: tick.saturating_sub(1),
                    until_tick: 0,
                    round: None,
                    surface: None,
                    // What its card says of that surface, when it says anything.
                    event: round
                        .as_deref()
                        .and_then(|id| self.world.ammo(id)?.impact.as_deref())
                        .and_then(|impact| {
                            let on = burst::surface_of_hit(
                                &self.world,
                                *target,
                                material.as_deref(),
                                plate.as_deref(),
                            );
                            impact.sound_event_on(on).map(str::to_owned)
                        }),
                    own_hears: false,
                    ai_hears: true,
                }),
                // A round's splash sounds where it met the surface of the water, before the
                // impact of what it hit further on: as its event is said before that.
                EventKind::Splash {
                    projectile: Some(_),
                    who,
                    target,
                    point,
                    speed_mps,
                    ..
                } => splash_source(&self.world, *who, *target, *point, *speed_mps, false, tick),
                _ => None,
            };
            out.push(kind);
            if let Some(source) = source {
                let point = source.point;
                out.extend(self.start(None, point, Some(source), started, None));
            }
        }
        for source in steps {
            let point = source.point;
            out.extend(self.start(None, point, Some(source), started, None));
        }
        // The splashes of the landings of the tick, where the feet went in: after the steps.
        for kind in splashes {
            if let EventKind::Splash {
                who,
                target,
                point,
                speed_mps,
                ..
            } = kind
                && let Some(source) =
                    splash_source(&self.world, *who, *target, *point, *speed_mps, true, tick)
            {
                let point = source.point;
                out.extend(self.start(None, point, Some(source), started, None));
            }
        }
        out
    }

    /// Whether any behaviour keeps what it knows and feels ([`ai`]): then the stretches of
    /// flight are kept for the near misses, whether or not the world hears by level.
    fn any_feels(&self) -> bool {
        self.brains.values().any(|b| b.ai.is_some())
    }

    /// What the rounds that flew in the tick that just ended did to the behaviours that feel
    /// ([`ai`] docs; `stretches` as [`Sim::fly`] kept them): each round of someone else that
    /// passed within [`ai::NEAR_MISS_M`] of a character's chest adds to its stress by its
    /// closeness and its courage, and an enemy's round makes it know the shooter at least as
    /// one to react to, where the shooter stands. Every stress recovers a tick's worth first,
    /// whether or not a round flew. Then the alertness is derived again, so it also follows a
    /// near miss for a character an agent drives, whose behaviour decides nothing. Nothing for
    /// a behaviour that sets none of the skill numbers, nor for a character that is down.
    fn feel(&mut self, stretches: &[FlightStretch]) {
        for (id, brain) in &mut self.brains {
            let state = brain.state;
            let Some(ai) = brain.ai.as_mut() else {
                continue;
            };
            let Some(me) = self.world.entity(*id) else {
                continue;
            };
            if me.is_down() {
                continue;
            }
            let posture = self
                .bodies
                .get(id)
                .map_or_else(Posture::default, |body| body.posture);
            let at = me.character().map_or(me.position, |c| {
                posture.chest(me.position, me.rotation_y_deg, c)
            });
            let courage = me.behaviour().map_or(1.0, |b| b.courage);
            let floor = me
                .behaviour()
                .map_or(gamecraft_world::Alertness::Safe, |b| b.alertness);
            let mut stress = Vec::new();
            let mut shooters = Vec::new();
            for stretch in stretches {
                if stretch.shooter == *id {
                    continue;
                }
                if let Some(d) = ai::near_miss_distance(stretch.from, stretch.to, at) {
                    stress.push(ai::stress_of_near_miss(d, courage));
                    shooters.push(stretch.shooter);
                }
            }
            ai.stress = ai::recover(ai.stress, stress);
            ai.alertness = ai::alertness_of(
                ai.best_known(),
                ai.stress,
                ai.patrol.noise.is_some(),
                state,
                floor,
            );
            for shooter in shooters {
                let Some(enemy) = self.world.entity(shooter) else {
                    continue;
                };
                if enemy.character().is_none()
                    || enemy.is_down()
                    || !behaviour::near_miss_is_known(&self.world, me, enemy)
                {
                    continue;
                }
                let posture = self
                    .bodies
                    .get(&shooter)
                    .map_or_else(Posture::default, |body| body.posture);
                let where_it_stands = enemy.character().map_or(enemy.position, |c| {
                    posture.chest(enemy.position, enemy.rotation_y_deg, c)
                });
                let known = ai
                    .knowledge
                    .entry(shooter)
                    .or_insert_with(|| Knowledge::first(0.0, where_it_stands, self.tick));
                known.knowledge = known.knowledge.max(ai::REACT_KNOWLEDGE);
                known.last_known = where_it_stands;
            }
        }
    }

    /// The surface under the feet of the character `id` at `position`: the material of what
    /// a projectile would strike coming down from within its own capsule
    /// ([`sound::SURFACE_PROBE_UP_M`] above its feet) to [`sound::SURFACE_PROBE_DOWN_M`]
    /// below them, as the impacts name it: the terrain's, a road's (the terrain's), the
    /// `material` of an entity's shape or of the part of a model's collider it stands on.
    /// `None` when nothing is under it within that, or the surface names no material. The
    /// character's own entity is not a surface.
    pub fn surface_under(&self, id: EntityId, position: [f64; 3]) -> Option<String> {
        let _casting = crate::placed::casting(crate::placed::Caster::Ground);
        let origin = [
            position[0],
            position[1] + sound::SURFACE_PROBE_UP_M,
            position[2],
        ];
        if !origin.iter().all(|c| c.is_finite()) {
            return None;
        }
        ray::strike_in_solids(
            &self.world,
            self.heights.as_deref(),
            Some(&self.index),
            None,
            Some(&self.solids),
            origin,
            [0.0, -1.0, 0.0],
            sound::SURFACE_PROBE_UP_M + sound::SURFACE_PROBE_DOWN_M,
            |other| other == id,
            &|_| None,
        )
        .0
        .and_then(|struck| struck.material.map(str::to_owned))
    }

    /// Whether the round `round` raised its flyby for the ear `who` (`None`: the host's ear).
    fn flyby_raised(&self, round: u64, who: Option<EntityId>) -> bool {
        match who {
            Some(who) => self
                .flybys
                .get(&round)
                .is_some_and(|listeners| listeners.contains(&who)),
            None => self.ear_flybys.contains(&round),
        }
    }

    /// Notes that the round `round` raised its flyby for the ear `who` (`None`: the host's).
    fn raise_flyby(&mut self, round: u64, who: Option<EntityId>) {
        match who {
            Some(who) => self.flybys.entry(round).or_default().insert(who),
            None => self.ear_flybys.insert(round),
        };
    }

    /// The cracks and the flybys of the rounds that flew the tick that just ended, in a world
    /// with `sound` settings ([`sound::crack_on_segment`], [`sound::flyby_on_segment`]): for
    /// every character of the running world but the shooter, not down, and for the host's
    /// ear, whose ear a round's shock wave swept in this tick's stretch of its flight, the
    /// `heard` event of the crack; and where a round passed within the world's `flyby_m` of
    /// an ear, the `heard` event of its flyby, once per round and listener ([`Sim::flybys`]).
    /// Each is put on its way to the tick it reaches that ear. `stretches` say, per round,
    /// where it was at the start of the tick and where it came (where it hit), with the
    /// simulation's time at the start: the tick's stretch of its flight, in the timeline a
    /// sound starts in. A round whose shooter is gone from the world cracks with the calibre
    /// of its mass. The flybys of rounds that are gone are forgotten.
    fn hear_passes(&mut self, stretches: Vec<FlightStretch>) {
        if stretches.is_empty() {
            return;
        }
        let Some(settings) = self.world.sound.clone() else {
            return;
        };
        let ear = self.ear;
        let field = self.field();
        // The ears: every character's (not down), then the host's.
        let mut ears: Vec<(Option<EntityId>, [f64; 3])> = Vec::new();
        for &id in self.characters.iter() {
            let Some(e) = self.world.entity(id) else {
                continue;
            };
            if e.is_down() {
                continue;
            }
            let Some(at) = field.ear(e) else {
                continue;
            };
            ears.push((Some(id), at));
        }
        if let Some(at) = ear {
            ears.push((None, at));
        }
        let mut out = Vec::new();
        let mut raised: Vec<(u64, Option<EntityId>)> = Vec::new();
        for stretch in &stretches {
            let calibre = match self.launcher_of(stretch.shooter) {
                Some(launcher) => sound::calibre_mm(launcher),
                None => sound::CALIBRE_PER_CBRT_MASS * stretch.mass_kg.pcbrt(),
            };
            for &(who, at) in &ears {
                if who == Some(stretch.shooter) {
                    continue;
                }
                if let Some(reached) = crack_event(&field, stretch, at, who, calibre, &settings) {
                    out.push(reached);
                }
                if !self.flyby_raised(stretch.round, who)
                    && let Some(reached) = flyby_event(&field, stretch, at, who, calibre, &settings)
                {
                    raised.push((stretch.round, who));
                    out.push(reached);
                }
            }
        }
        for (round, who) in raised {
            self.raise_flyby(round, who);
        }
        for (arrival, kind) in out {
            self.arrive(arrival, kind);
        }
        if !self.flybys.is_empty() || !self.ear_flybys.is_empty() {
            let flying = |round: u64| self.projectiles.iter().any(|p| p.id == round);
            self.flybys.retain(|round, _| flying(*round));
            self.ear_flybys.retain(|round| flying(*round));
        }
    }

    /// The character `id` landed after a fall ([`falls::Landing`]): what it costs its health
    /// and the events of it ([`falls`]). The one place a landing hurts. Nothing for a
    /// character without a `health`, one that is down already, or a landing nobody feels: no
    /// event either. A landing that downs it drops the clock a wound had started for it.
    fn landed(&mut self, id: EntityId, landing: falls::Landing) -> Vec<EventKind> {
        let mut events = Vec::new();
        let down = {
            let Some(entity) = self.world.entity_mut(id) else {
                return events;
            };
            // What the body wears and where a landing goes on it, read before the health is
            // taken to change: a body with hit zones takes the loss on its legs, and a leg
            // with a boot is armour a landing meets ([`falls`]).
            let zones = entity.has_zones().then(|| entity.zones());
            let legs = zones.as_deref().and_then(falls::legs);
            let boots = falls::wears_boots(entity, legs.as_ref());
            let head = zones
                .as_ref()
                .is_some_and(|zones| zones.iter().any(|zone| zone.name == "head"));
            let Some(health) = entity.health_mut() else {
                return events;
            };
            if health.is_down() {
                return events;
            }
            let falls::Cost {
                speed_mps,
                at_once,
                lost,
            } = falls::cost(health, boots, landing);
            if lost <= 0.0 {
                return events;
            }
            health.current = (health.current - lost).max(0.0);
            events.push(EventKind::Fall {
                who: id,
                speed_mps,
                damage: lost,
            });
            // Each leg loses, of its function, what its zones took over the health's maximum.
            if let (Some(legs), Some(body)) = (&legs, self.bodies.get_mut(&id)) {
                let over = if health.max.is_finite() && health.max > 0.0 {
                    lost / health.max
                } else {
                    0.0
                };
                for (_, limb, share) in &legs.zones {
                    body.limbs.wound(*limb, *share * over);
                }
            }
            // The `down` of a fall from the fatal speed is the head's, on a body that has a
            // zone saying so; one through the health is the leg's that took most.
            let zone = legs.map(|legs| {
                if at_once && head {
                    "head".to_owned()
                } else {
                    legs.most
                }
            });
            (zone, health.is_down())
        };
        let (zone, down) = down;
        if down {
            self.goes_down(id, id, zone.clone(), self.tick.saturating_add(1));
            events.push(EventKind::Down {
                who: id,
                target: id,
                zone,
                delayed: false,
                cause: None,
            });
        }
        events
    }

    /// The clocks of wounds ([`Sim::pending_downs`]) that count to `tick` or to a tick before
    /// it: their characters go down now, as a hit that used up their health leaves them, each
    /// with a `down` event that says the zone of the hit and is `delayed`; for a bleeding the
    /// zone is the one that bled most and the event says `cause: bleed`. A character that went
    /// down by something else since (a hit, a fall, a command) loses its clock and its bleeding
    /// without an event. From that tick a character bleeds no more: its record goes. In id order.
    fn expire_pending(&mut self, tick: u64) -> Vec<EventKind> {
        if self.pending_downs.is_empty() {
            return Vec::new();
        }
        let due: Vec<EntityId> = self
            .pending_downs
            .iter()
            .filter(|(_, pending)| pending.at_tick <= tick)
            .map(|(id, _)| *id)
            .collect();
        let mut events = Vec::new();
        for id in due {
            let Some(pending) = self.pending_downs.remove(&id) else {
                continue;
            };
            let top = self
                .bleeds
                .get(&id)
                .and_then(Bleeding::top)
                .map(|z| (z.name.clone(), z.shooter));
            let Some(health) = self.world.entity_mut(id).and_then(Entity::health_mut) else {
                continue;
            };
            if health.is_down() {
                self.bleeds.remove(&id);
                continue;
            }
            health.current = 0.0;
            // A bleeding downs the character with the zone that bled most by now and whose
            // round opened it; what the slot says stands when the record is gone.
            let (zone, shooter, cause) = match (pending.cause, top) {
                (Cause::Bleed, Some((name, shooter))) => {
                    (name, shooter.unwrap_or(pending.shooter), Some(Cause::Bleed))
                }
                _ => (pending.zone, pending.shooter, None),
            };
            // Down: alive on its clock with the block (its bleeding is kept), else as before.
            self.goes_down(id, shooter, Some(zone.clone()), tick);
            events.push(EventKind::Down {
                who: shooter,
                target: id,
                zone: Some(zone),
                delayed: true,
                cause,
            });
        }
        events
    }

    /// One tick of bleeding for every character that bleeds ([`bleed`] docs): the whole and
    /// each zone lose a tick's worth at their rates. A character that is down or gone since
    /// (a command between two ticks) loses its record first: nothing bleeds on after a down,
    /// but for one that is down and alive: its wounds are still open
    /// ([`incapacitation`]). Nothing is done while nobody bleeds.
    fn bleed_a_tick(&mut self) {
        if self.bleeds.is_empty() {
            return;
        }
        // One that is down and alive goes on bleeding (its loss grows, to be dressed or healed
        // back); one that died bleeds no more, and one that went down at once lost its record.
        let open: Vec<EntityId> = self
            .bleeds
            .keys()
            .copied()
            .filter(|id| {
                self.world
                    .entity(*id)
                    .and_then(Entity::health)
                    .is_some_and(|h| !h.is_down())
                    || self.down_alive(*id)
            })
            .collect();
        self.bleeds.retain(|id, _| open.contains(id));
        for bleeding in self.bleeds.values_mut() {
            bleeding.tick();
        }
    }

    /// Moves the notch every input with `stance_adjust` set asks for, one step along the
    /// ladder (as far as its ends), before anybody moves: the stored `stance` and
    /// `stance_height` say the notch from now on. A character that is down takes no input.
    fn adjust_stances(&mut self) {
        let stepped: Vec<(EntityId, Stance, f64)> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.stance_adjust != 0)
            .filter(|(id, _)| self.world.entity(**id).is_some_and(|e| !e.is_down()))
            .filter_map(|(id, i)| {
                let now = stance::notch_of(i.stance, i.stance_height);
                let next = if i.stance_adjust < 0 {
                    now.checked_sub(1)?
                } else if now + 1 < stance::NOTCHES.len() {
                    now + 1
                } else {
                    return None;
                };
                let band = Stance::ALL.into_iter().find(|s| {
                    let (first, count) = s.notches();
                    next >= first && next < first + count
                })?;
                Some((*id, band, stance::notch_height(next)))
            })
            .collect();
        for (id, stance, height) in stepped {
            if let Some(input) = self.inputs.get_mut(&id) {
                input.stance = stance;
                input.stance_height = height;
            }
        }
    }

    /// Moves the pace every input with `pace_adjust` set asks for, one step of the ladder
    /// ([`pace::stepped`]) from the step nearest to it, as far as the ends, before anybody
    /// moves: the stored `pace` says the speed from now on. A character that is down takes no
    /// input.
    fn adjust_paces(&mut self) {
        let stepped: Vec<(EntityId, f64)> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.pace_adjust != 0)
            .filter(|(id, _)| self.world.entity(**id).is_some_and(|e| !e.is_down()))
            .map(|(id, i)| (*id, pace::stepped(i.pace, i.pace_adjust)))
            .collect();
        for (id, pace) in stepped {
            if let Some(input) = self.inputs.get_mut(&id) {
                input.pace = pace;
            }
        }
    }

    /// Every tick an input holds `zero_adjust`, the zero of its character's launcher moves one
    /// setting along the list the launcher declares, as far as its ends ([`weapon`] docs). A
    /// launcher without a list keeps its fixed zero, and nothing is kept for it. A seat whose
    /// `weapons` is false keeps the zero of the one in it where it is
    /// ([`Sim::may_use_own_weapon`]); the launcher of a seat's mount is another's, stepped
    /// where the mount is served (`mounts.rs`).
    fn adjust_zeroes(&mut self) {
        let steps: Vec<(EntityId, i8)> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.zero_adjust != 0)
            .filter(|(id, _)| self.may_use_own_weapon(**id))
            .filter(|(id, _)| self.world.entity(**id).is_some_and(|e| !e.is_down()))
            .map(|(id, i)| (*id, i.zero_adjust))
            .collect();
        for (id, step) in steps {
            let Some(launcher) = launcher_in(&self.world, self.slot_in_hands(id), id) else {
                continue;
            };
            if launcher.zeros_m.is_none() {
                continue;
            }
            let Some(keeping) = self.acting_slot(id) else {
                continue;
            };
            let mut settings = self
                .settings_kept(id, keeping)
                .unwrap_or_else(|| Settings::new(launcher));
            settings.step_zero(launcher, step);
            self.put_settings(id, keeping, settings);
        }
    }

    /// Every character that holds its breath, or has a breath to get back, takes one tick of
    /// it ([`weapon::Breath::step`]): the breath steadies while the character holds it and
    /// aims, and is spent and recovered as its own rule says. A character that is down holds
    /// nothing. A breath back to nothing is not kept.
    /// Every character whose aim a shot kicked takes one tick of its coming back
    /// ([`weapon::Kick::step`]): the kick of the latest shot is nothing `recovery_s` after it.
    /// A kick that is nothing is not kept, so the hash of a world returns to the one of a
    /// world without recoil.
    fn recover_aims(&mut self) {
        for kick in self.kicks.values_mut() {
            kick.step();
        }
        self.kicks.retain(|_, kick| !kick.is_default());
    }

    /// Every character's exertion after a run takes one tick ([`Sim::after_run`]): while it
    /// moves on the ground faster than it walks, its share rises by what `fade_s` of its
    /// `sway` block allows in a tick, at most to 1; otherwise it falls by the same step. A
    /// share that is nothing is not kept, so the hash of a world returns to the one of a world
    /// where nobody ran.
    fn wind_down(&mut self) {
        let steps: Vec<(EntityId, bool, f64)> = self
            .bodies
            .iter()
            .filter(|(id, body)| {
                body.velocity.iter().any(|v| *v != 0.0) || self.wind.contains_key(id)
            })
            .filter_map(|(id, body)| {
                let character = self.world.entity(*id)?.character()?;
                let sway = character.sway_mrad();
                let [vx, _, vz] = body.velocity;
                let speed = (vx * vx + vz * vz).sqrt();
                let running = body.grounded
                    && !body.swimming
                    && body.vaulting.is_none()
                    && body.seated.is_none()
                    && speed > character.walk_speed_mps * 1.05;
                Some((*id, running, sway.fade_s.max(1e-9)))
            })
            .collect();
        for (id, running, fade_s) in steps {
            let step = (DT / fade_s).clamp(0.0, 1.0);
            let before = self.wind.get(&id).copied().unwrap_or(0.0);
            let after = if running {
                (before + step).min(1.0)
            } else {
                before - step
            };
            if after > 0.0 && before != after {
                self.wind.insert(id, after);
            } else if after <= 0.0 {
                self.wind.remove(&id);
            }
        }
    }

    /// The share of its walking speed each character sways by takes one tick
    /// ([`Sim::moving`]) towards what it moves at now: for the characters whose `sway` block
    /// says a `moving` other than 1, on foot on the ground. A share that is nothing is not
    /// kept, and nobody else has one, so every other world hashes as it did.
    fn ease_walk_shares(&mut self) {
        let steps: Vec<(EntityId, f64)> = self
            .bodies
            .iter()
            .filter(|(id, body)| {
                body.velocity.iter().any(|v| *v != 0.0) || self.walk_shares.contains_key(id)
            })
            .filter_map(|(id, body)| {
                let character = self.world.entity(*id)?.character()?;
                if character.sway_mrad().moving == 1.0 {
                    return Some((*id, None));
                }
                let [vx, _, vz] = body.velocity;
                let on_foot = body.grounded
                    && !body.swimming
                    && body.vaulting.is_none()
                    && body.climbing.is_none()
                    && body.seated.is_none();
                let target = if on_foot {
                    let walk = character.walk_speed_mps * self.load_factors(*id).speed;
                    sway::moving_share((vx * vx + vz * vz).sqrt(), walk)
                } else {
                    0.0
                };
                Some((*id, Some(target)))
            })
            .map(|(id, target)| {
                let before = self.moving(id);
                (id, target.map_or(0.0, |t| sway::ease_moving(before, t)))
            })
            .collect();
        for (id, share) in steps {
            if share > 0.0 {
                self.walk_shares.insert(id, share);
            } else {
                self.walk_shares.remove(&id);
            }
        }
    }

    fn breathe(&mut self) {
        let steps: Vec<(EntityId, bool)> = self
            .inputs
            .iter()
            .filter(|(id, i)| i.hold_breath || self.breaths.contains_key(id))
            .filter(|(id, i)| {
                !i.hold_breath || self.world.entity(**id).is_some_and(|e| !e.is_down())
            })
            .map(|(id, i)| {
                (
                    *id,
                    // The aim steadies a shot that can leave: a seat that refuses the
                    // character its own weapon is no aim, and holds no breath for it.
                    i.hold_breath
                        && i.aiming
                        && self.may_use_own_weapon(*id)
                        && !self.world.is_transferring(*id),
                )
            })
            .collect();
        for (id, holding) in steps {
            let mut breath = self.breaths.get(&id).copied().unwrap_or_default();
            breath.step(holding, self.load_factors(id).fatigue);
            if breath.is_default() {
                self.breaths.remove(&id);
            } else {
                self.breaths.insert(id, breath);
            }
        }
    }

    /// The actions a pack declares, brought up to date with the inputs of the tick: what is
    /// on for each character is kept ([`Sim::actions_on`]), and for every action that turned
    /// on or off since the tick before an `action` event, in id order of the characters and
    /// name order within one. A character that is down has none on. The ones that turned on
    /// are this tick's ([`Sim::action_went_on`]).
    fn sync_actions(&mut self) -> Vec<EventKind> {
        let mut events = Vec::new();
        let ids: Vec<EntityId> = self
            .bodies
            .keys()
            .copied()
            .chain(self.on.keys().copied())
            .collect::<BTreeSet<EntityId>>()
            .into_iter()
            .collect();
        for id in ids {
            let after = match self.world.entity(id).filter(|e| !e.is_down()) {
                Some(_) => self.inputs.get(&id).map_or_default(|i| i.actions.clone()),
                None => actions::On::new(),
            };
            let before = self.on.get(&id).cloned().unwrap_or_default();
            for (name, on, value) in actions::edges(&before, &after) {
                if on {
                    self.went_on.insert((id, name.clone()));
                }
                events.push(EventKind::Action {
                    who: id,
                    name,
                    on,
                    value,
                });
            }
            if after.is_empty() {
                self.on.remove(&id);
            } else {
                self.on.insert(id, after);
            }
        }
        events
    }

    /// `jump` held while the stance asked for is not standing asks for standing tall instead,
    /// by the path `stance: "stand"` takes: the stored `stance` and `stance_height` become the
    /// standing ones. So a crouched or prone character that is told to jump straightens up at
    /// its own pace, and the jump itself waits for a body that stands: this tick's does
    /// nothing (the owner's play test: Space did nothing for a character on the ground). A
    /// character that is down takes no input; one on a vault is not asked for anything.
    fn stand_to_jump(&mut self) {
        let standing: Vec<EntityId> = self
            .inputs
            .iter()
            .filter(|(id, i)| i.jump && i.stance != Stance::Stand && !self.is_vaulting(**id))
            .filter(|(id, _)| self.world.entity(**id).is_some_and(|e| !e.is_down()))
            .map(|(id, _)| *id)
            .collect();
        for id in standing {
            if let Some(input) = self.inputs.get_mut(&id) {
                input.stance = Stance::Stand;
                input.stance_height = Stance::Stand.default_height();
            }
        }
    }

    /// Whether the character `id` is on a vault.
    fn is_vaulting(&self, id: EntityId) -> bool {
        self.bodies.get(&id).is_some_and(|b| b.vaulting.is_some())
    }

    /// Detects the events of the tick that just ended (see the crate docs) and updates zone
    /// membership and the held interactions.
    fn detect(&mut self, characters: &[EntityId]) {
        let mut found: Vec<EventKind> = self
            .watch
            .times_of(self.tick, DT)
            .map(|at_s| EventKind::Time { at_s })
            .collect();
        found.extend(self.elapse());
        found.extend(self.advance_clips());
        let now = events::memberships(&self.world, characters, &self.watch.zones);
        let mut held = BTreeSet::new();
        let mut seat_held = BTreeMap::new();
        for &id in characters {
            let mut mine: Vec<(EntityId, u8, EventKind)> = Vec::new();
            for &(who, zone) in self
                .inside
                .range((id, EntityId(0))..=(id, EntityId(u64::MAX)))
            {
                if !now.contains(&(who, zone)) {
                    mine.push((zone, 0, EventKind::Leave { who, zone }));
                }
            }
            for &(who, zone) in now.range((id, EntityId(0))..=(id, EntityId(u64::MAX))) {
                if !self.inside.contains(&(who, zone)) {
                    mine.push((zone, 1, EventKind::Enter { who, zone }));
                }
            }
            // The seat buttons act when they turn true: a seated character moves to the
            // next or the previous seat of its vehicle ([`Sim::change_seat`]), or the problem
            // says why not. Both at once is the next.
            let buttons = self
                .inputs
                .get(&id)
                .map_or([false; 2], |i| [i.seat_next, i.seat_previous]);
            let before = self.seat_held.get(&id).copied().unwrap_or([false; 2]);
            if buttons != [false; 2] {
                seat_held.insert(id, buttons);
            }
            if (buttons[0] && !before[0] || buttons[1] && !before[1])
                && self
                    .bodies
                    .get(&id)
                    .is_some_and(|body| body.seated.is_some())
                && let Err(why) = self.change_seat(id, buttons[0] && !before[0])
            {
                self.problem(why.to_string());
            }
            let pressing = self.inputs.get(&id).is_some_and(|i| i.interact);
            if pressing {
                held.insert(id);
                let first_press = !self.held.contains(&id);
                let seated = self
                    .bodies
                    .get(&id)
                    .is_some_and(|body| body.seated.is_some());
                let character = self
                    .world
                    .entity(id)
                    .is_some_and(|e| e.character().is_some());
                if first_press && seated {
                    // A press while seated is `vehicle.exit` ([`seats`]): it leaves, or the
                    // problem says why not.
                    if let Err(why) = self.exit(id) {
                        self.problem(why.to_string());
                    }
                } else if first_press
                    && character
                    && let Some(who) = self.world.entity(id)
                    && let Some(target) = events::reached(
                        &self.world,
                        who,
                        &self.posture_or_default(id),
                        &self.watch.interactables,
                        |vehicle, from| self.seat_to_enter(vehicle, from),
                    )
                {
                    // A door is worked by the press: it swings open or closed from the next
                    // tick, or the refusal is the event's to say (locked: `door_locked_refused`).
                    if is_door(&self.world, target) {
                        let _ = self.door_move(id, target, gamecraft_world::DoorWant::Toggle);
                        if self
                            .world
                            .entity(target)
                            .is_some_and(|e| e.interactable().is_some())
                        {
                            mine.push((target, 2, EventKind::Interact { who: id, target }));
                        }
                    } else {
                        // A press beside a vehicle with seats is `vehicle.enter`: the nearest free
                        // seat in reach, or the problem says why not.
                        let vehicle = self
                            .world
                            .entity(target)
                            .is_some_and(|e| events::is_a_seat_holder(&self.world, e));
                        if vehicle {
                            if let Err(why) = self.enter(id, target, None) {
                                self.problem(why.to_string());
                            }
                        } else {
                            mine.push((target, 2, EventKind::Interact { who: id, target }));
                        }
                    }
                } else if first_press && character {
                    // With nothing to interact with in reach, a press takes the nearest light
                    // body the character reaches into its hands, or puts the body in them
                    // down ([`throw`] docs). Nothing in reach does nothing.
                    if let Some(kind) = self.press_hold(id)
                        && let Some(subject) = kind.target()
                    {
                        mine.push((subject, 2, kind));
                    }
                }
            }
            mine.sort_by_key(|(subject, order, _)| (*subject, *order));
            found.extend(mine.into_iter().map(|(_, _, kind)| kind));
        }
        self.inside = now;
        self.held = held;
        self.seat_held = seat_held;
        let tick = self.tick;
        for kind in found {
            self.push_event(tick, kind);
        }
    }

    /// The timers that reached zero on the tick that just ended, in id order; each is
    /// elapsed from now on, until it is started or stopped again.
    fn elapse(&mut self) -> Vec<EventKind> {
        let tick = self.tick;
        let done: Vec<String> = self
            .timers
            .iter()
            .filter_map(|(id, run)| match run {
                TimerRun::Running { ends_tick } if *ends_tick <= tick => Some(id.clone()),
                _ => None,
            })
            .collect();
        for id in &done {
            self.timers.insert(id.clone(), TimerRun::Elapsed);
        }
        done.into_iter()
            .map(|timer| EventKind::Timer { timer })
            .collect()
    }

    /// Takes over a changed world between two ticks. The tick is kept. A character that exists
    /// in both keeps its body and its input, a new one gets a body at rest, a removed one loses
    /// both; positions come from the new world (so a character can be moved by hand). The
    /// height field is rebuilt only when the ground changed: the terrain, or a road that
    /// flattens it ([`gamecraft_world::World::same_ground`]). Projectiles fly on; a launcher
    /// and a behaviour that exist in both keep their state, new ones start fresh (a full
    /// magazine; the base state, with the entity's place as its post); a behaviour whose route
    /// changed walks to the new route's first point next, in a straight line until the engine
    /// hands it a new route of corners ([`walk`]). A rigid body the change touched starts
    /// again at rest where the new world puts it; the others go on flying, and after a whole
    /// take-over only those whose entity or asset is not the very one they were built from
    /// do. On an error nothing changes.
    ///
    /// What it costs is what changed. The world is validated as a change of the running world
    /// (which is valid: it started from a world that passed and the steps keep it so), the
    /// lists, the solids, the water, the spatial index and the text of the static hash are
    /// brought up to date for the entities the change touched or drove out
    /// ([`World::changes_since`]), and their pieces of that text are the ones written again:
    /// [`Sim::takeover_reads`] says how many entities that was. What cannot be listed that way
    /// is a whole take-over ([`Sim::replace_world_whole`]): a prefab changed, an entity got
    /// another parent, the terrain or the bounds or the parts of the assets changed (they are
    /// in every entity's ground, solids and footprint). Both give the same state.
    pub fn replace_world(&mut self, world: World) -> Result<(), SimError> {
        match self.listed(&world) {
            Some(changes) => self.take_over(world, Some(changes), false),
            None => self.replace_world_whole(world),
        }
    }

    /// After the sides' relations changed ([`Sim::replace_world`] with another `sides`
    /// section): what a behaviour knew of those who are no enemy of its side any more is
    /// dropped at once, with the aim it was settling on them. Else it would fade over
    /// `calm_s` like a lost enemy's, and a friend or a neutral is nobody to be alarmed about:
    /// a character that was fighting them searches where they were, as after any lost enemy,
    /// and returns. Nothing changes for a character without a side: it knew nobody.
    fn forget_non_enemies(&mut self, world: &World) {
        for (id, brain) in &mut self.brains {
            let entity = world.entity(*id);
            let side = entity.and_then(behaviour::team_of).map(str::to_owned);
            let still_enemy = |other: EntityId| {
                side.as_deref().is_some_and(|mine| {
                    world
                        .entity(other)
                        .is_some_and(|e| behaviour::enemy_of(world, mine, e))
                })
            };
            // A fight with a side it no longer fights ends as a lost enemy's does: it searches
            // where the other was for its behaviour's `search_s`, and returns. Without the
            // skill numbers too: the state machine is every character's.
            let fighting = match brain.state {
                behaviour::BrainState::Alert { target, .. }
                | behaviour::BrainState::Engage { target } => Some(target),
                _ => None,
            };
            if let Some(target) = fighting.filter(|target| !still_enemy(*target)) {
                let point = brain
                    .last_seen
                    .map(|p| [p[0], p[2]])
                    .or_else(|| world.entity(target).map(|e| [e.position[0], e.position[2]]))
                    .unwrap_or([brain.post[0], brain.post[2]]);
                brain.state = behaviour::BrainState::Search {
                    point,
                    left_s: entity
                        .and_then(gamecraft_world::Entity::behaviour)
                        .map_or(0.0, |b| b.search_s),
                };
                brain.graph.enter(behaviour::Doing::Search);
            }
            let Some(ai) = brain.ai.as_mut() else {
                continue;
            };
            ai.knowledge.retain(|other, _| still_enemy(*other));
            if ai.aim_target.is_some_and(|target| !still_enemy(target)) {
                ai.aim_target = None;
                ai.aim_settled_s = 0.0;
            }
        }
    }

    /// [`Sim::replace_world`] keeping nothing of the take-over before: every entity is looked
    /// at, the text of the static hash is written again, and the ground is rebuilt as the
    /// terrain, the roads that flatten it and the assets demand. What [`Sim::replace_world`]
    /// falls back to, and what a test compares it with: for the same world both leave the
    /// simulation in the same state, to the bit.
    pub fn replace_world_whole(&mut self, world: World) -> Result<(), SimError> {
        self.take_over(world, None, false)
    }

    /// The change from the running world to `world`, when the take-over can be kept to what
    /// it touched: the entities it changed or drove out can be listed
    /// ([`World::changes_since`]) and the terrain, the bounds and the parts of the assets are
    /// the same.
    fn listed(&self, world: &World) -> Option<gamecraft_world::Changes> {
        let changes = world.changes_since(&self.world)?;
        // What the host measured for the colliders: one piece each that a world and its
        // copies share, so a world command is told to have left them alone without a look at
        // a triangle.
        let same_assets = gamecraft_world::Measure::COLLIDERS
            .iter()
            .all(|what| world.measured().same(*what, self.world.measured()));
        (world.terrain == self.world.terrain && same_assets).then_some(changes)
    }

    /// Takes the `seated` off the characters of `world` that a kept world has seated
    /// (`Character::seated`; `docs/design/physics.md`, *Seats*): from the start on the seat is
    /// the run's, and the running document has none of it ([`Sim::keep_seats_in_document`]
    /// writes it back when the run is kept). What is taken is handed back, in id order, as
    /// the characters whose body this take-over makes: everybody at a start, and a character
    /// new to a running world; one the running world already has keeps the seat the run gave
    /// it, and its document's word is dropped. `touched` is what a listed change touched
    /// (the running world needs no look); `None` is every entity.
    fn take_kept_seats(
        &self,
        world: &mut World,
        touched: Option<&[EntityId]>,
    ) -> Vec<(EntityId, SeatTaken)> {
        let mut taken = Vec::new();
        let ids: Vec<EntityId> = touched.map_or_else(
            || world.entities().map(|entity| entity.id).collect(),
            |touched| touched.to_vec(),
        );
        for id in ids {
            let Some(character) = world.entity_mut(id).and_then(Entity::character_mut) else {
                continue;
            };
            if let Some(seat) = character.seated.take()
                && !self.bodies.contains_key(&id)
            {
                taken.push((id, seat));
            }
        }
        taken
    }

    /// Takes the `lies` off the characters of `world` that a kept world has lying
    /// (`Character::lies`; `docs/design/death.md`), as [`Sim::take_kept_seats`] takes the
    /// seats: from the start on where a body lies is the run's.
    fn take_kept_falls(
        &self,
        world: &mut World,
        touched: Option<&[EntityId]>,
    ) -> Vec<(EntityId, gamecraft_world::Lies)> {
        let has = |entity: &Entity| entity.character().is_some_and(|c| c.lies.is_some());
        let ids: Vec<EntityId> = match touched {
            Some(touched) => touched.to_vec(),
            None => world.entities().filter(|e| has(e)).map(|e| e.id).collect(),
        };
        let mut taken = Vec::new();
        for id in ids {
            if !world.entity(id).is_some_and(has) {
                continue;
            }
            let lies = world
                .entity_mut(id)
                .and_then(Entity::character_mut)
                .and_then(|character| character.lies.take());
            if let Some(lies) = lies
                && !self.bodies.contains_key(&id)
            {
                taken.push((id, lies));
            }
        }
        taken
    }

    /// Seats the characters whose body a take-over made where the document they came from
    /// had them sit, as a kept world keeps it ([`Sim::take_kept_seats`]): posed by the seat
    /// as an entry poses ([`Sim::seat_body`]), moving with the vehicle, and with no event,
    /// for nobody got in.
    /// A seat the vehicle has not cannot be: the document was validated. A vehicle the physics
    /// could not make leaves the character on its feet where the document put it, and says so.
    fn restore_seats(&mut self, kept: Vec<(EntityId, SeatTaken)>) {
        for (who, taken) in kept {
            let index = self
                .world
                .entity(taken.vehicle)
                .and_then(Entity::vehicle)
                .and_then(|vehicle| vehicle.seat(&taken.seat))
                .map(|(index, _)| index);
            let Some(index) = index else {
                self.problem(format!(
                    "entity {who} was left seated in seat {:?} of entity {}, which has no such \
                     seat; it stands where the document put it",
                    taken.seat, taken.vehicle
                ));
                continue;
            };
            if self.physics.vehicle(taken.vehicle).is_err() {
                self.problem(format!(
                    "entity {who} was left seated in seat {:?} of entity {}, whose vehicle is \
                     not in the physics (vehicle.inspect says why); it stands where the \
                     document put it",
                    taken.seat, taken.vehicle
                ));
                continue;
            }
            if let Err(why) = self.seat_body(who, taken.vehicle, index) {
                self.problem(format!(
                    "entity {who} could not be seated in seat {:?} of entity {} as its \
                     document has it ({why}); it stands where the document put it",
                    taken.seat, taken.vehicle
                ));
            }
        }
    }

    /// The take-over (see [`Sim::replace_world`]): of the change `changes` from the running
    /// world, or of everything when it is `None`; with `keep_ground` the ground is taken as
    /// it stands (the caller hands over the world it was built for).
    fn take_over(
        &mut self,
        world: World,
        changes: Option<gamecraft_world::Changes>,
        keep_ground: bool,
    ) -> Result<(), SimError> {
        let mut world = world;
        // A rain that moved takes the ground's wetness from where it stood, where the change
        // says nothing of it, but not before the first tick: a rain set while the world has
        // not stepped yet is the weather it starts in, and the ground is as wet as it rains,
        // at once. And a wetness the change says that is the rain's own means nothing, as in
        // a document: both said before anything is derived from the world (the text of the
        // static hash).
        if self.tick > 0 {
            wetness::carry_over(&self.world.environment, &mut world.environment);
        }
        wetness::settle(&mut world.environment);
        let to_sim = |e: gamecraft_world::WorldError| SimError::World(e.to_string());
        let checked = match &changes {
            // The running world is valid, so what it validated before needs no look again.
            Some(_) => world.validate_change(&self.world).map_err(to_sim)?,
            None => world
                .validate()
                .map_err(to_sim)
                .map(|()| world.entity_count())?,
        };
        // The seats a kept world gives its characters (`docs/design/physics.md`, *Seats*) are
        // read here, where the world is validated and nothing is derived from it yet: out of
        // the document before the still hash is taken (a kept world hashes as the same world
        // without the field), and seated again once the bodies are made ([`Sim::restore_seats`]).
        let kept_seats =
            self.take_kept_seats(&mut world, changes.as_ref().map(|c| c.changed.as_slice()));
        let kept_falls =
            self.take_kept_falls(&mut world, changes.as_ref().map(|c| c.changed.as_slice()));
        // And the holds a kept world has on bodies that are down (`docs/design/physics.md`,
        // *Dragging a body*), read the same way.
        let kept_drags =
            self.take_kept_drags(&mut world, changes.as_ref().map(|c| c.changed.as_slice()));
        // `None`: keep the current ground. It is taken as it stands when the caller hands it
        // over as built, and it is the same when it follows from the same recipe: the same
        // terrain and, for every entity the change touched, the same flattening road or none.
        // The terrain is the same under a listed change, so its list says so in proportion
        // to what it touched ([`World::same_roads`]); a whole take-over asks
        // [`World::same_ground`]. A changed ground is rebuilt in the tiles its change
        // touches only.
        let same_ground = keep_ground
            || match &changes {
                Some(changes) => world.same_roads(&self.world, &changes.touched()),
                None => world.same_ground(&self.world),
            };
        let rebuilt = if same_ground {
            None
        } else {
            match (&world.terrain, self.ground()) {
                // A heightmap the host has not handed the samples of yet: no ground until
                // then.
                (Some(terrain), _) if terrain.needs_samples() => Some(None),
                (Some(_), Some(before)) => {
                    Some(world.rebuild_ground(&self.world, &before).map_err(to_sim)?)
                }
                (Some(_), _) => Some(world.build_ground().map_err(to_sim)?),
                // A world without a terrain: rebuilt, to no ground. What hung on the ground
                // goes with it (below, where the fields are taken over).
                (None, _) => Some(None),
            }
        };
        // The convex parts of every model that takes the `decomposed` collider: made from the
        // triangles the host handed over, once for an asset and a group of settings, and
        // handed to the world before anything below reads them (the static hash, the
        // colliders).
        // The world the simulation derived everything last, at the take-over before (what
        // the static hash's text is as): what the ticks changed since is brought along too.
        let as_of = self.still.as_ref().map(|still| still.as_of().clone());
        // What differs from that world, under a listed change: the entities the change
        // touched or drove out and those the ticks changed, made or took away since. `None`
        // when it cannot be listed, and under a whole take-over: every entity then.
        let since = changes.as_ref().and_then(|changes| {
            let since = as_of
                .as_ref()
                .and_then(|as_of| world.changes_since(as_of))?;
            Some(
                changes
                    .touched()
                    .into_iter()
                    .chain(since.changed)
                    .chain(since.removed)
                    .collect::<BTreeSet<EntityId>>()
                    .into_iter()
                    .collect::<Vec<EntityId>>(),
            )
        });
        self.provide_decompositions(&mut world, since.as_deref());
        // The static hash: of the running world's text in pieces and of the assets that
        // collide, brought up to date from the world they are as where the change lets it
        // be (a character the ticks moved or hurt is among what it writes again).
        match &changes {
            Some(_) => {
                let kept = match &mut self.still {
                    Some(still) => {
                        Arc::make_mut(still).update(&world)?;
                        true
                    }
                    None => false,
                };
                if !kept {
                    self.still = Some(Arc::new(still::Still::of(&world)?));
                }
            }
            None => self.still = Some(Arc::new(still::Still::of(&world)?)),
        }
        // The world before the take-over.
        let running = self.world.clone();
        // What a vehicle stands on is the document's too: its surfaces, its soils and its
        // materials. A change of any wakes every vehicle that sleeps, which reads them again
        // (`docs/design/physics.md`, *Bodies that rest*).
        if running.surfaces != world.surfaces
            || running.soils != world.soils
            || running.materials != world.materials
        {
            self.physics.wake_vehicles_where(|_| true);
        }
        // Whether the water on the ground must read the ground under every cell again: a
        // whole take-over, or ground that moved all over or nobody knows where. Ground that
        // moved in places under a listed change is named below instead, and the layer reads
        // those cells only; so (set where the solids are renewed) a respaved ground or a
        // `water` that came, moved or left is read all over.
        let mut runoff_refresh = true;
        // Notes of ruts are taken on the soil layer as it was: another layer, and they are
        // let go (a command that moves ground under a rut decides what is there).
        if world.soil != running.soil {
            self.compaction.clear();
        }
        // The doors: where each panel is on its swing is kept, and written where the panel
        // stands into the world taken over, before anything below reads it.
        self.sync_doors(
            Some(&running),
            changes
                .as_ref()
                .map(gamecraft_world::Changes::touched)
                .as_deref(),
            &mut world,
        );
        // The weapons a character carries go with its `weapons` component: the slot in the
        // hands and a switch under way stay where a switch put them, unless the document
        // moved `active` itself (a command set it) or no longer has that slot: then the
        // document's word is followed again and nothing is kept. What a slot keeps goes with
        // the slot and its launcher's declarations, and never holds more rounds than it may.
        // Settled before anything is read of the taken-over world: the held parts of a
        // character ([`Sim::keep_held`]) start at the slot that will be in its hands.
        let weapons_of = |id: EntityId| world.entity(id).and_then(Entity::weapons);
        self.carried.retain(|id, kept| {
            let Some(weapons) = weapons_of(*id) else {
                return false;
            };
            let moved = running
                .entity(*id)
                .and_then(Entity::weapons)
                .is_none_or(|before| before.active != weapons.active);
            !moved && kept.active < weapons.slots.len()
        });
        self.switch_parts.retain(|id, _| {
            self.carried
                .get(id)
                .and_then(|carried| carried.switching)
                .is_some_and(|switch| switch.progress() < 0.5)
        });
        self.slot_settings.retain(|(id, slot), _| {
            weapons_of(*id)
                .and_then(|weapons| weapons.slots.get(usize::from(*slot)))
                .is_some_and(|slot| {
                    slot.launcher.fire_modes.is_some() || slot.launcher.zeros_m.is_some()
                })
        });
        self.slot_magazines.retain(|(id, slot), magazine| {
            let Some(carried) =
                weapons_of(*id).and_then(|weapons| weapons.slots.get(usize::from(*slot)))
            else {
                return false;
            };
            magazine.left = magazine.left.min(carried.launcher.magazine);
            !weapons::is_fresh(magazine, carried.launcher.magazine)
        });
        let read = match &changes {
            // Everything: the entities in id order, each with what was kept of it.
            None => {
                let (mut old_bodies, mut old_inputs) = (
                    std::mem::take(&mut self.bodies),
                    std::mem::take(&mut self.inputs),
                );
                let (mut old_magazines, mut old_brains) = (
                    std::mem::take(&mut self.magazines),
                    std::mem::take(&mut self.brains),
                );
                let old_held = std::mem::take(&mut self.part_states);
                // Made again, every one: fresh lists, which copy nothing of the old.
                self.characters = Derived::default();
                self.things = Derived::default();
                self.slotted = Derived::default();
                self.armed = Derived::default();
                self.swimmers = Derived::default();
                self.rigids = Derived::default();
                self.joints = Derived::default();
                self.healths = Derived::default();
                self.team_entities = Derived::default();
                self.workers = Derived::default();
                self.task_entities = Derived::default();
                self.watch = Derived::default();
                self.solids = solid::Solids::default();
                let mut ids = Vec::with_capacity(world.entity_count());
                for entity in world.entities() {
                    ids.push(entity.id);
                    let kept = (
                        old_bodies.remove(&entity.id),
                        old_inputs.remove(&entity.id),
                        old_magazines.remove(&entity.id),
                        old_brains.remove(&entity.id),
                    );
                    self.keep_held(entity, old_held.get(&entity.id));
                    gather(
                        &mut self.bodies,
                        &mut self.inputs,
                        &mut self.magazines,
                        &mut self.brains,
                        &mut self.characters,
                        &mut self.things,
                        &mut self.slotted,
                        &mut self.armed,
                        &mut self.swimmers,
                        &mut self.rigids,
                        &mut self.healths,
                        &mut self.team_entities,
                        &mut self.workers,
                        &mut self.task_entities,
                        &mut self.watch,
                        &self.world,
                        entity,
                        kept,
                        &self.graphs,
                    );
                }
                self.solids.renew(&world, &ids);
                self.water = Derived::new(water::Waters::of(&world));
                ids.len()
            }
            // The entities the change touched or drove out, in id order: what was kept of
            // each comes out and goes back in as what it is now.
            Some(changes) => {
                runoff_refresh = false;
                let touched = changes.touched();
                // What else differs from the world the solids, the water and the index are
                // as (the take-over before): the ticks move and hurt characters, and water
                // on a character moves with it, as after a whole take-over.
                let derived: Vec<EntityId> = as_of
                    .as_ref()
                    .and_then(|as_of| world.changes_since(as_of))
                    .map(|since| {
                        touched
                            .iter()
                            .copied()
                            .chain(since.changed)
                            .collect::<BTreeSet<EntityId>>()
                            .into_iter()
                            .collect()
                    })
                    .unwrap_or(touched.clone());
                for &id in &touched {
                    let held = self.part_states.remove(&id);
                    let kept = (
                        self.bodies.remove(&id),
                        self.inputs.remove(&id),
                        self.magazines.remove(&id),
                        self.brains.remove(&id),
                    );
                    // Out of every list it is in. A list it is not in is left as it is: a
                    // copy's list is made this simulation's own only where something changes.
                    for list in [
                        &mut self.characters,
                        &mut self.things,
                        &mut self.slotted,
                        &mut self.armed,
                        &mut self.swimmers,
                        &mut self.rigids,
                        &mut self.healths,
                        &mut self.team_entities,
                        &mut self.workers,
                        &mut self.task_entities,
                    ] {
                        let at = list.partition_point(|&there| there < id);
                        if list.get(at) == Some(&id) {
                            list.own().remove(at);
                        }
                    }
                    let zone = self.watch.zones.partition_point(|&there| there < id);
                    let switch = self
                        .watch
                        .interactables
                        .partition_point(|&there| there < id);
                    let in_zones = self.watch.zones.get(zone) == Some(&id);
                    let in_interactables = self.watch.interactables.get(switch) == Some(&id);
                    if in_zones || in_interactables {
                        let watch = self.watch.own();
                        if in_zones {
                            watch.zones.remove(zone);
                        }
                        if in_interactables {
                            watch.interactables.remove(switch);
                        }
                    }
                    if let Some(entity) = world.entity(id) {
                        self.keep_held(entity, held.as_ref());
                        gather(
                            &mut self.bodies,
                            &mut self.inputs,
                            &mut self.magazines,
                            &mut self.brains,
                            &mut self.characters,
                            &mut self.things,
                            &mut self.slotted,
                            &mut self.armed,
                            &mut self.swimmers,
                            &mut self.rigids,
                            &mut self.healths,
                            &mut self.team_entities,
                            &mut self.workers,
                            &mut self.task_entities,
                            &mut self.watch,
                            &self.world,
                            entity,
                            kept,
                            &self.graphs,
                        );
                    }
                }
                self.solids.renew(&world, &derived);
                self.water.own().renew(&world, &derived);
                // Water that came, moved or left changes what the runoff holds under it; so
                // does a respaved ground.
                runoff_refresh |= world.surfaces != running.surfaces;
                runoff_refresh |= derived.iter().any(|id| {
                    running.entity(*id).and_then(Entity::water).is_some()
                        || world.entity(*id).and_then(Entity::water).is_some()
                });
                touched.len().max(checked)
            }
        };
        self.sync_door_solids(&world);
        // The index starts from the world it is as too (the simulation's while nothing was
        // derived since).
        let index_from: &World = match &changes {
            Some(_) => as_of.as_ref().unwrap_or(&running),
            None => &running,
        };
        self.taken_over.retain(|id| self.brains.contains_key(id));
        // A behaviour that names a graph that is not there or cannot be run keeps the engine's
        // own, and says so once: with the graphs as they were handed over (before that, the
        // engine still has to say which there are).
        if self.graphs_handed {
            let refused: Vec<String> = self
                .brains
                .values()
                .filter_map(|b| b.graph.refused.clone())
                .collect();
            self.say_graphs_refused(&refused);
        }
        self.sounds
            .retain(|(id, _, _)| self.brains.contains_key(id));
        // How far characters have gone towards their next step is for a world that hears
        // steps, and for the characters it still has.
        if world.sound.is_none() {
            self.strides.clear();
            // Nothing is on its way to an ear in a world that does not hear by level, and
            // nothing is listed or raised.
            self.pending.clear();
            self.pending_count = 0;
            self.recent.clear();
            self.flybys.clear();
            self.ear_flybys.clear();
        }
        self.strides.retain(|id, _| self.bodies.contains_key(id));
        self.revealed.retain(|id, _| world.entity(*id).is_some());
        self.wanted
            .retain(|id, _| self.brains.contains_key(id) || self.workers.contains(id));
        // What a team kept goes with its component.
        self.teams
            .retain(|id, _| world.entity(*id).and_then(Entity::team).is_some());
        // What a worker does goes with its component, and the task it holds with its own,
        // as it was taken; a task used up or stalled with its component.
        self.task_minds.retain(|id, held| {
            world
                .entity(*id)
                .is_some_and(|e| e.character().is_some() && e.worker().is_some())
                && world
                    .entity(held.target)
                    .and_then(Entity::task)
                    .is_some_and(|task| task == &held.task)
        });
        self.tasks_done
            .retain(|id, task| world.entity(*id).and_then(Entity::task) == Some(task));
        self.tasks_stalled
            .retain(|id, _| world.entity(*id).and_then(Entity::task).is_some());
        self.steering
            .retain(|id, _| self.brains.contains_key(id) || self.workers.contains(id));
        // Who is held back goes with the character: a character the new world no longer
        // has is not held, and its count of ticks without progress goes with it.
        let still_characters: BTreeSet<EntityId> = self
            .characters
            .iter()
            .copied()
            .filter(|id| world.entity(*id).is_some_and(|e| e.character().is_some()))
            .collect();
        self.held_back.retain(|id, _| still_characters.contains(id));
        self.stalls.retain(|id, _| still_characters.contains(id));
        self.climb_asks.retain(|id, _| self.brains.contains_key(id));
        // A way towards what moves belongs to a behaviour that asks for the mesh: it goes
        // with the character, its behaviour or its `path`.
        self.steers.retain(|id, steer| {
            world
                .entity(*id)
                .filter(|e| e.character().is_some())
                .and_then(Entity::behaviour)
                .is_some_and(|b| b.path == WalkStyle::Nav && steer.next <= steer.corners.len())
        });
        let times = events::Watch::times_of_rules(&world);
        if times != self.watch.times {
            self.watch.own().times = times;
        }
        // A timer the new world no longer has loses its countdown; one it keeps, runs on to
        // the end it was given, whatever its duration now.
        self.timers.retain(|id, _| world.timer(id).is_some());
        // The clock of a wound belongs to the character it will down: it goes with the
        // character, and with a character the new world shows as down already (it went down
        // by another cause).
        self.pending_downs.retain(|id, _| {
            self.bodies.contains_key(id) && !world.entity(*id).is_some_and(Entity::is_down)
        });
        // A character down and alive keeps its clock over a take-over, one shown up again
        // loses it and one shown down with the block on and no clock gets one from here.
        self.sync_downs(&world);
        // The same for what a character bleeds: it goes with the character, and with a
        // character the new world shows as down already, but for one that is down and alive:
        // its wounds are still open.
        let open: Vec<EntityId> = self
            .bleeds
            .keys()
            .copied()
            .filter(|id| {
                self.bodies.contains_key(id)
                    && (world.entity(*id).is_some_and(|e| !e.is_down()) || self.down_alive(*id))
            })
            .collect();
        self.bleeds.retain(|id, _| open.contains(id));
        // A route of corners belongs to the route it was planned for ([`walk`]): the engine
        // plans again for a route that changed. The walk is kept while its character still
        // patrols that route, and goes with the character, its behaviour or the route.
        self.walks.retain(|id, walk| {
            world
                .entity(*id)
                .filter(|e| e.character().is_some())
                .and_then(Entity::behaviour)
                .is_some_and(|b| walk.is_for(&b.route))
        });
        let zone_ids: BTreeSet<EntityId> = self.watch.zones.iter().copied().collect();
        self.inside
            .retain(|(who, zone)| self.bodies.contains_key(who) && zone_ids.contains(zone));
        // The actions on for a character, its breath and its launcher's settings belong to
        // what still has them; the settings of a launcher that no longer declares modes or
        // zeroes are not kept.
        self.on
            .retain(|id, on| !on.is_empty() && self.bodies.contains_key(id));
        self.breaths
            .retain(|id, b| !b.is_default() && self.bodies.contains_key(id));
        // The breath of a character under water belongs to a character that is still there,
        // with the `swim` block or without ([`dive`]).
        self.divers.retain(|id, _| self.bodies.contains_key(id));
        // The speed of an entry into deep water belongs to the fall a body is in: a character
        // the change wrote on its own starts another ([`falls`]).
        let written = changes.as_ref().map(|c| c.changed.clone());
        self.water_entries.retain(|id, _| {
            self.bodies.contains_key(id) && written.as_ref().is_none_or(|ids| !ids.contains(id))
        });
        self.wind.retain(|id, _| self.bodies.contains_key(id));
        self.walk_shares
            .retain(|id, _| self.bodies.contains_key(id));
        self.settings.retain(|id, _| {
            world
                .entity(*id)
                .and_then(Entity::launcher)
                .is_some_and(|l| l.fire_modes.is_some() || l.zeros_m.is_some())
        });
        // A lamp the simulation switched follows the document again when the document says
        // another thing than it did (a command set the light), or the entity lost its light.
        self.lamps.retain(|id, on| {
            let Some(light) = world.entity(*id).and_then(Entity::light) else {
                return false;
            };
            if *on == light.on {
                return false;
            }
            !running
                .entity(*id)
                .and_then(Entity::light)
                .is_some_and(|before| before.on != light.on)
        });
        self.held.retain(|who| self.bodies.contains_key(who));
        self.seat_held
            .retain(|who, _| self.bodies.contains_key(who));
        self.lower
            .retain(|who| self.bodies.contains_key(&who) && world.entity(who).is_some());
        // The damage of a plate goes with the character that still wears that plate: a plate
        // another took the place of, or whose material no longer wears, starts fresh (below,
        // once the world is taken over).
        self.wear
            .retain(|id, _| self.bodies.contains_key(id) && world.entity(*id).is_some());
        // The index changes only for the entities the change touched, and is built again
        // when nothing can be kept.
        let mut index = std::mem::take(&mut self.index);
        index.own().update(index_from, &world);
        self.sync_clock(&world.environment);
        // How the sides stand to each other changed (a `side.relation` while the world plays):
        // a behaviour forgets at once whom it knew who is no enemy of its side any more.
        if world.sides != running.sides {
            self.forget_non_enemies(&world);
        }
        self.world = world;
        let touched_for_loads = changes.as_ref().map(gamecraft_world::Changes::touched);
        self.sync_loads(touched_for_loads.as_deref());
        // Where the ground moved, when ground is all that moved: with the terrain and the
        // surfaces as they were, the new field is the old one with other heights or weights
        // in the tiles computed again, and the water on the ground reads its cells over
        // those rectangles alone, on the tick the change lands.
        let ground_only = changes.is_some()
            && self.world.terrain == running.terrain
            && self.world.surfaces == running.surfaces
            && self.heights.is_some()
            && !self.runoff.is_empty();
        let field_before = self.heights.clone();
        // Rebuilt, to a ground or to none (a world without a terrain): the ground changed
        // either way.
        let rebuilt_ground = rebuilt.is_some();
        let rebuilt = rebuilt.flatten();
        let moved: Vec<gamecraft_world::MovedRect> = match (&rebuilt, field_before.as_deref()) {
            (Some(ground), Some(before)) if ground_only => {
                ground.field.moved_from(before, &ground.tiles)
            }
            _ => Vec::new(),
        };
        if let Some(ground) = rebuilt {
            self.heights = Some(ground.field);
            self.natural = ground.natural;
            self.firm = ground.firm;
        } else if rebuilt_ground {
            // The terrain is gone, and the ground goes with it (2026-12-28: until then a
            // take-over to a world without a terrain kept the ground it had, and the
            // simulation walked on a ground the document did not have): the fields, the ruts
            // the wheels pressed into that ground and the soil they packed. The water that
            // lay on it is read again below, all of it, and spilled: there is no ground to
            // stand on.
            self.heights = None;
            self.natural = None;
            self.firm = None;
            self.ruts = Ruts::empty();
            self.ruts_view = None;
            self.compaction.clear();
        }
        // Without those rectangles a rebuilt ground is read all over (a whole take-over, the
        // terrain or the surfaces changed, no ground before to compare, no water to read for).
        runoff_refresh |= rebuilt_ground && moved.is_empty() && !ground_only;
        // The water on the ground as the world now is: the cells the document names leave it,
        // the layer reads the ground again where it was deformed, respaved or watered (all of
        // it where nobody knows where it moved), and what left the terrain, came under a
        // water or lost its ground is spilled.
        self.runoff.take_over(
            &mut self.world,
            self.heights.as_deref(),
            self.water.areas(),
            runoff_refresh,
            &moved,
            since.as_deref(),
        );
        self.index = index;
        self.sync_kits();
        // The collision layers of the world just taken over, by bit.
        self.layers = Derived::new(LayerTable::of(&self.world));
        // Whether a body asks for contact events went from none to some: what touches then
        // is not known to have begun, so nothing is raised for it.
        // Asked only while something is remembered to touch: there is nothing to forget
        // otherwise, and a world in which no body asks is not walked for it.
        let asks = |world: &World| world.entities().any(queries::asks_contacts);
        if self.touching_before.is_some() && !asks(&running) && asks(&self.world) {
            self.touching_before = None;
        }
        // The physics world last: the rigid bodies from the world just taken over, then the
        // fixed colliders, which exist while a body does. `running` is the world before.
        let touched = changes.as_ref().map(gamecraft_world::Changes::touched);
        self.sync_physics(&running, touched.as_deref());
        // Who a kept world has seated, where the physics holds the vehicle now.
        self.restore_seats(kept_seats);
        self.restore_drags(kept_drags);
        self.move_door_colliders();
        // Who a kept world has lying, and the bodies whose ground or wall the change touched.
        self.restore_falls(kept_falls);
        self.falls_after_change(touched.as_deref());
        // The children the ticks carry, below the movers of the world taken over.
        self.sync_carries(&running, touched.as_deref());
        // A body in somebody's hands that the change made again is where the world puts it
        // now: it leaves the hands, said as the tick that just ended.
        for body in std::mem::take(&mut self.unheld) {
            if let Some(who) = self.holder_of(body) {
                let event = self.let_go(who);
                self.push_event(self.tick, event);
            }
        }
        // Another table of layers gives every named layer another bit: every collider takes
        // the layers its entity names now.
        if running.physics != self.world.physics {
            self.re_layer();
            // The bodies in the hands meet nothing, whatever layers were given again.
            self.rehold();
            // A loose item is passed over by its mass against the limit as it stands now.
            self.reloose();
        }
        // What cannot hold any longer lets go.
        for kind in self.keep_holdings() {
            self.push_event(self.tick, kind);
        }
        // And what cannot drag any longer ([`drag`]).
        for kind in self.keep_drags() {
            self.push_event(self.tick, kind);
        }
        self.takeover_reads = read;
        // What the change did to who treats or is treated (a character removed, one shown
        // down) is said now, between the ticks, as the tick that just ended.
        for kind in self.drop_broken_treatments(self.tick.saturating_add(1)) {
            self.push_event(self.tick, kind);
        }
        self.sync_wear();
        // The things by cell, last: as the world stands once everything is taken over. A
        // listed take-over brings along what differs from the world the cells were as (the
        // change, and what the ticks moved since) and what the change listed again.
        match &touched {
            Some(touched) => {
                self.thing_cells.update(&self.world, &self.things, touched);
            }
            None => {
                self.thing_cells = thing_cells::ThingCells::build(&self.world, &self.things);
            }
        }
        Ok(())
    }

    /// Keeps the clock over a take-over: the running clock stays, also when the change is
    /// handed over from the running world itself (whose time the ticks moved), unless the
    /// change moved what the clock is set by (the date, the time of day or the time scale):
    /// then the clock is set to the new time at this tick and runs on from there. A world
    /// whose clock does not run ([`gamecraft_world::Environment::clock_runs`]) has none.
    fn sync_clock(&mut self, incoming: &gamecraft_world::Environment) {
        if !incoming.clock_runs() {
            self.clock = None;
        } else if !self
            .clock
            .is_some_and(|_| self.world.environment.same_clock_setting(incoming))
        {
            self.clock = clock::Clock::of(incoming, self.tick);
        }
    }

    /// Whether the time of the running world runs with the ticks: a world with a date, or with
    /// a time scale other than 1 ([`gamecraft_world::Environment::clock_runs`]). Where it does
    /// not, the time of day is the document's for the whole play.
    pub fn clock_runs(&self) -> bool {
        self.clock.is_some()
    }

    /// The rigid bodies of the running world, in id order: the entities with a `body`
    /// component the physics holds. What `sim.state` lists and what whoever shows the
    /// running world iterates to find its bodies.
    pub fn rigid_bodies(&self) -> impl Iterator<Item = Rigid> + '_ {
        self.rigids.iter().filter_map(|id| self.rigid_body(*id))
    }

    /// The entities with a joint in the running world, in id order: those with a `joint`
    /// component and a `body` the physics holds a joint for.
    pub fn jointed(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.physics.joint_ids()
    }

    /// The joint of entity `id` as the last step left it: what it measures and what it
    /// carried ([`JointState`]). [`SimError::NoJoint`] when the physics holds none.
    pub fn joint(&self, id: EntityId) -> Result<JointState, SimError> {
        self.physics.joint(id)
    }

    /// The entities with a vehicle in the running world, in id order: those with a `vehicle`
    /// component and a `body` the physics made a vehicle of.
    pub fn vehicles(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.physics.vehicle_ids()
    }

    /// The hit zones of the vehicle `id` as they are ([`vehicle_damage`]): each zone's health
    /// and each tank's litres, in the component's order; `None` where the physics holds no
    /// vehicle with zones for it.
    pub fn vehicle_zones(&self, id: EntityId) -> Option<Vec<ZoneRead>> {
        self.physics.vehicle_zones(id)
    }

    /// Whether the engine of the vehicle `id` gives torque: `None` where the physics holds no
    /// vehicle with zones for it.
    pub fn engine_runs(&self, id: EntityId) -> Option<bool> {
        self.physics.engine_runs(id)
    }

    /// The names of the hit zones of the vehicle `id`, in the component's order; empty where
    /// the physics holds no vehicle with zones for it.
    pub fn vehicle_zone_names(&self, id: EntityId) -> Vec<&str> {
        self.physics.zone_names(id)
    }

    /// Mends the hit zones of the vehicle `id` ([`vehicle_damage`]): the zone at `zone` of
    /// its list, or every zone; the names of the ones it mended. A mended zone is whole
    /// again and a tank full. [`SimError::NoVehicle`] where the physics holds no vehicle with
    /// zones for it, or no zone at `zone`.
    pub fn repair_vehicle(
        &mut self,
        id: EntityId,
        zone: Option<usize>,
    ) -> Result<Vec<String>, SimError> {
        self.physics.repair_vehicle(id, zone)
    }

    /// The vehicle of entity `id` as the last step left it ([`VehicleState`]): its speed,
    /// how fast it turns and its wheels. [`SimError::NoVehicle`] when the physics holds none.
    pub fn vehicle(&self, id: EntityId) -> Result<VehicleState, SimError> {
        let mut state = self.physics.vehicle(id)?;
        state.mounts = self.mount_states(id);
        Ok(state)
    }

    /// Stores the input of a vehicle; it holds until replaced, and every tick reads it.
    /// Each share must be finite and within its range (`throttle` and `steer` -1 to 1,
    /// `brake` 0 to 1), or nothing changes.
    pub fn set_vehicle_input(&mut self, id: EntityId, input: VehicleInput) -> Result<(), SimError> {
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        if entity.vehicle().is_none() {
            return Err(SimError::NotAVehicle(id));
        }
        let input = physics::check_vehicle_input(id, input)?;
        let before = self.vehicle_inputs.get(&id).map(VehicleInput::buttons);
        // A move for a turn-based world, as for a character: the input changed into one with
        // a share that is not 0.
        self.move_pending |=
            self.vehicle_inputs.get(&id) != Some(&input) && input != physics::VehicleInput::ZERO;
        self.vehicle_inputs.insert(id, input);
        let after = self.vehicle_inputs.get(&id).map(VehicleInput::buttons);
        self.note_presses(id, before, after);
        Ok(())
    }

    /// The input of the vehicle `id` stored last, `None` without one.
    pub fn vehicle_input(&self, id: EntityId) -> Option<&VehicleInput> {
        self.vehicle_inputs.get(&id)
    }

    /// Whether the vehicle `id` is on its parking brake
    /// (`docs/design/vehicle-dynamics.md`, *The parking brake*): it comes on when the last
    /// driver gets out of a vehicle whose `brakes` block has one, and by
    /// [`Sim::set_parking_brake`], and goes off when the vehicle's input asks throttle or
    /// works the handbrake. While it is on the vehicle's brakes are at full and it is held
    /// where it stands, under what its tyres' grip can hold. False for a vehicle without the
    /// block or whose block says `parking_brake` false. [`SimError::NoVehicle`] when the
    /// physics holds none for it. A read: asking changes no state.
    pub fn parking_brake(&self, id: EntityId) -> Result<bool, SimError> {
        if !self.physics.vehicle_ids().any(|vehicle| vehicle == id) {
            return Err(SimError::NoVehicle(id));
        }
        Ok(self.parking_brakes.contains(&id))
    }

    /// Puts the parking brake of the vehicle `id` on, or lets it go with `on` false
    /// (`vehicle.park`; `docs/design/vehicle-dynamics.md`, *The parking brake*): on, the
    /// vehicle's brakes are at full from the next tick and it holds where it stands; let go,
    /// the next tick steps it as its input asks. Refused, naming the block, for a vehicle
    /// whose `brakes` block says `parking_brake` false or that has none, and for an entity
    /// that is no vehicle. Letting one go that was on is a move for a turn-based world, as a
    /// vehicle set in motion is.
    pub fn set_parking_brake(&mut self, id: EntityId, on: bool) -> Result<(), SimError> {
        let brakes = self
            .world
            .entity(id)
            .ok_or(SimError::NoEntity(id))?
            .vehicle()
            .and_then(|vehicle| vehicle.brakes.as_ref());
        let Some(brakes) = brakes else {
            return Err(SimError::BadInput(format!(
                "entity {id} has no parking brake: it has no `brakes` block. Give it one with \
                 vehicle.set {{brakes: {{}}}}, or park a vehicle that has one"
            )));
        };
        if !brakes.has_parking_brake() {
            return Err(SimError::BadInput(format!(
                "entity {id} has no parking brake: its `brakes` block says `parking_brake` \
                 false. Give it one with vehicle.set {{brakes: {{parking_brake: true, ...}}}}, \
                 or park a vehicle that has one"
            )));
        }
        let was = self.parking_brakes.contains(&id);
        if on {
            self.parking_brakes.insert(id);
        } else {
            self.parking_brakes.remove(&id);
        }
        self.move_pending |= was && !on;
        Ok(())
    }

    /// Whether the entity `id` is a vehicle whose `brakes` block gives it a parking brake.
    fn has_parking_brake(&self, id: EntityId) -> bool {
        has_parking_brake(&self.world, id)
    }

    /// The vehicles on their parking brake whose input of this tick lets it go
    /// ([`Sim::parking_brake`]): one that asks throttle, either way, or works the handbrake,
    /// whoever asks, a driver seated in it or its own input. In id order.
    fn parking_brakes_released(&self, inputs: &BTreeMap<EntityId, VehicleInput>) -> Vec<EntityId> {
        self.parking_brakes
            .iter()
            .filter(|id| {
                inputs
                    .get(*id)
                    .is_some_and(|input| input.throttle != 0.0 || input.handbrake > 0.0)
            })
            .copied()
            .collect()
    }

    /// The inputs of the tick as the vehicles take them with `parked` on their parking
    /// brake: each of those with its brake and its handbrake at full, whatever its input
    /// asks under that. `None` when none is, so the tick reads the inputs it was given.
    fn with_parking_brakes(
        &self,
        inputs: &BTreeMap<EntityId, VehicleInput>,
        parked: &BTreeSet<EntityId>,
    ) -> Option<BTreeMap<EntityId, VehicleInput>> {
        if parked.is_empty() {
            return None;
        }
        let mut braked = inputs.clone();
        for id in parked {
            let input = braked.entry(*id).or_insert(VehicleInput::ZERO);
            input.brake = input.brake.max(1.0);
            input.handbrake = input.handbrake.max(1.0);
        }
        Some(braked)
    }

    /// The rigid body of entity `id`, `None` when the physics holds none for it.
    pub fn rigid_body(&self, id: EntityId) -> Option<Rigid> {
        self.physics.is_dynamic(id)?;
        let entity = self.world.entity(id)?;
        let rigid = self.physics.rigid(id).ok()?;
        let (mass_kg, centre_of_mass) = self.physics.mass_properties(id).ok()?;
        Some(Rigid {
            id,
            position: entity.position,
            orientation: entity.orientation(),
            velocity_mps: rigid.velocity.linear,
            angular_velocity_dps: degrees_per_second(rigid.velocity.angular),
            sleeping: rigid.sleeping,
            mass_kg,
            centre_of_mass,
        })
    }

    /// The physics world behind its adapter ([`physics`]): what the tests of the ground ask.
    pub fn physics(&self) -> &physics::Physics {
        &self.physics
    }

    /// What could not be done since the start, as sentences an agent can act on: a body
    /// that could not be built, a solid the physics has no room for, a body that left the
    /// world. Each is kept once, at most [`MAX_PROBLEMS`] of them, in order.
    /// The bodies that passed the floor of the world and stopped there, in id order: out of
    /// the physics, their entities at rest at the floor, until a command moves them
    /// ([`EventKind::CameToFloor`]; `docs/design/physics.md`, *The edge of the world*).
    pub fn at_the_floor(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.at_the_floor.iter().copied()
    }

    /// What could not be done since the start, as sentences an agent can act on: a body
    /// that could not be built, a solid the physics has no room for, a body that left the
    /// world. Each is kept once, at most [`MAX_PROBLEMS`] of them, in order.
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Problem sentences not kept because more than [`MAX_PROBLEMS`] came.
    pub fn problems_dropped(&self) -> u64 {
        self.problems_dropped
    }

    /// Gives the rigid body of entity `id` another velocity, metres per second and degrees
    /// per second on the world axes, between two ticks; it wakes the body. A speed beyond
    /// what a body is given is refused before anything changes, naming it.
    pub fn set_body_velocity(
        &mut self,
        id: EntityId,
        velocity_mps: [f64; 3],
        angular_velocity_dps: [f64; 3],
    ) -> Result<(), SimError> {
        self.check_not_held(id)?;
        self.physics.set_velocity(
            id,
            Velocity {
                linear: velocity_mps,
                angular: radians_per_second(angular_velocity_dps),
            },
        )
    }

    /// Gives the rigid body of entity `id` an impulse between two ticks: newton-seconds and
    /// a torque impulse in newton-metres-seconds on the world axes, at a world point when
    /// one is given (the centre of mass otherwise). The velocity changes at once and the
    /// body moves with it from the next tick. What would make the body faster, or turn it
    /// quicker, than a body is given is refused before anything changes, naming it.
    pub fn impulse_body(
        &mut self,
        id: EntityId,
        impulse_ns: [f64; 3],
        torque_nms: [f64; 3],
        at: Option<[f64; 3]>,
    ) -> Result<(), SimError> {
        self.check_not_held(id)?;
        self.physics.apply_impulse(
            id,
            Impulse {
                linear: impulse_ns,
                torque: torque_nms,
                at,
            },
        )
    }

    /// Puts the rigid body of entity `id` at once somewhere else between two ticks: at
    /// `position` (its base) when given, turned like `orientation` when given; what is left
    /// out stays. Its velocity stays and it wakes. The entity's pose is written now, with
    /// the angles as they were given.
    pub fn teleport_body(
        &mut self,
        id: EntityId,
        position: Option<[f64; 3]>,
        orientation: Option<Orientation>,
    ) -> Result<(), SimError> {
        self.teleport_body_still(id, position, orientation, false)
    }

    /// [`Sim::teleport_body`]; with `still`, the body arrives at rest: its velocity and its
    /// turn are nought, and a vehicle's wheels stop spinning and forget the slip each tyre
    /// stored and the ground they sank in (a reset after a roll, 2026-12-07).
    pub fn teleport_body_still(
        &mut self,
        id: EntityId,
        position: Option<[f64; 3]>,
        orientation: Option<Orientation>,
        still: bool,
    ) -> Result<(), SimError> {
        self.check_not_held(id)?;
        let entity = self.world.entity(id).ok_or(SimError::NoEntity(id))?;
        let position = position.unwrap_or(entity.position);
        let turned = orientation.unwrap_or_else(|| entity.orientation());
        if !turned.is_finite() {
            return Err(SimError::BadInput(format!(
                "the orientation of entity {id} is not three finite angles (yaw {}, pitch \
                 {}, roll {}); give degrees",
                turned.yaw_deg, turned.pitch_deg, turned.roll_deg
            )));
        }
        let q = turned.quaternion();
        let pose = Pose {
            position,
            rotation: [q.x, q.y, q.z, q.w],
        };
        // A body at the floor of the world is not in the physics: the teleport lifts it off
        // the floor, and its body is built again where the world puts it, with the fixed
        // colliders a world keeps while it has a dynamic body.
        if self.at_the_floor.contains(&id) {
            // The place is checked before anything is built, so a refused teleport leaves
            // the thing at the floor as it was.
            physics::check_pose(id, pose)?;
            let before = self.world.clone();
            self.build_body(id);
            if self.physics.is_dynamic(id) != Some(true) {
                // Its body could not be built: it stays at the floor, and the command says so.
                return Err(SimError::NoBody(id));
            }
            self.at_the_floor.remove(&id);
            self.ground_and_statics_again(&before, Some(std::slice::from_ref(&id)));
        }
        self.physics.teleport_still(id, pose, still)?;
        // The entity gets the angles as they were given, not read back from the quaternion.
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = position;
            if let Some(orientation) = orientation {
                entity.set_orientation(orientation);
            }
        }
        self.written.insert(id, pose);
        self.update_moving_body(id);
        Ok(())
    }

    /// Builds the rigid body of entity `id` again where the world puts it, as a change that
    /// touched it does ([`Sim::sync_rigids`]): what takes a body off the floor of the world.
    fn build_body(&mut self, id: EntityId) {
        let Some(entity) = self.world.entity(id) else {
            return;
        };
        let groups = self.groups_of(entity);
        let made = colliders::dynamic(&self.world, entity).and_then(|spec| {
            self.physics
                .add_dynamic_mounted(
                    id,
                    spec.pose,
                    spec.shape,
                    spec.at,
                    Dynamic {
                        mass_kg: spec.mass_kg,
                        velocity: Velocity::ZERO,
                    },
                    spec.material,
                    &spec.mounted,
                )
                .and_then(|()| {
                    self.physics
                        .shift_centre_of_mass(id, spec.centre_of_mass_offset_m)
                })
                .and_then(|()| self.physics.set_groups(id, groups))
                .map(|()| spec.pose)
        });
        if let Ok(pose) = made {
            self.written.insert(id, pose);
            self.rigids.own().push(id);
            self.rigids.own().sort_unstable();
            self.item_layers(id);
        }
    }

    /// The flow of the water carries every rigid body in it ([`water`] docs, *Flow*): a body
    /// whose base is under a flowing surface gets the flow as drag towards the flow's velocity
    /// ([`physics::Physics::drift`]), in id order, before the step. Nothing in a world without
    /// a flowing area, which takes none of this path.
    fn carry_rigids(&mut self) {
        if !self.water.has_flow() {
            return;
        }
        for &id in self.rigids.iter() {
            let Ok(pose) = self.physics.pose(id) else {
                continue;
            };
            let [x, y, z] = pose.position;
            let Some(flow) = self.water.flow_over(x, y, z) else {
                continue;
            };
            // A body the physics holds none for has nothing to carry: the step that takes it
            // out says so. The flow and the drag are the document's and the engine's own
            // numbers, so nothing else is refused here.
            let _ = self.physics.drift(id, flow, FLOW_DRAG_PER_S);
        }
    }

    /// The rigid bodies move: one step of the physics, then every body's pose is written
    /// into its entity ([`Sim::settle_rigids`]). What the step hands back: the tyres that ran
    /// out of air in it ([`crate::physics::Physics::take_flat_tyres`]), to be said in the
    /// tick as `vehicle_tyre_flat`.
    fn step_rigids(&mut self) -> Vec<EventKind> {
        if !self.physics.has_dynamic() {
            // Nothing stepped: the tick's work of the physics is none, not what the last
            // step it ever made did.
            self.physics.stepped_nothing();
            return Vec::new();
        }
        let riders = self.place_character_colliders();
        self.carry_rigids();
        self.drive_actuators();
        self.step_tools();
        // What a driver seated in a vehicle asks of it adds itself to the vehicle's own input.
        let drivers = self.driver_inputs();
        let merged = (!drivers.is_empty()).then(|| self.merged_vehicle_inputs(&drivers));
        // The presses made between two ticks reach this one, each sender's to its vehicle.
        let presses = std::mem::take(&mut self.presses);
        let folded = (!presses.is_empty()).then(|| {
            let mut folded = merged.as_ref().unwrap_or(&self.vehicle_inputs).clone();
            for (sender, pressed) in &presses {
                if let Some(vehicle) = self.pressed_vehicle(*sender)
                    && let Some(input) = folded.get_mut(&vehicle)
                {
                    input
                        .pressed
                        .iter_mut()
                        .zip(pressed)
                        .for_each(|(to, made)| *to |= *made);
                }
            }
            folded
        });
        // The parking brakes of the tick (`docs/design/vehicle-dynamics.md`, *The parking
        // brake*): one whose input of this tick asks throttle or works the handbrake is let
        // go, from this tick; the others brake at full, and the step holds them where they
        // stand.
        let released = {
            let inputs = folded
                .as_ref()
                .or(merged.as_ref())
                .unwrap_or(&self.vehicle_inputs);
            self.parking_brakes_released(inputs)
        };
        for id in released {
            self.parking_brakes.remove(&id);
        }
        let parked = self.parking_brakes.clone();
        profile::mark("physics: prepare");
        self.physics.step_parked(&parked);
        profile::mark("physics: step");
        self.read_actuators();
        let inputs = folded
            .as_ref()
            .or(merged.as_ref())
            .unwrap_or(&self.vehicle_inputs);
        let braked = self.with_parking_brakes(inputs, &parked);
        let inputs = braked.as_ref().unwrap_or(inputs);
        profile::mark("vehicles");
        self.physics.step_vehicles(
            inputs,
            &self.world,
            self.heights.as_deref(),
            &mut self.ruts,
            &self.runoff,
            &mut self.compaction,
            self.tick,
        );
        // The tyres that ran out of air in the step: said once, in this tick.
        let ran_out: Vec<EventKind> = self
            .physics
            .take_flat_tyres()
            .into_iter()
            .map(|flat| EventKind::VehicleTyreFlat {
                target: flat.vehicle,
                zone: flat.zone,
                wheel: flat.wheel,
            })
            .collect();
        // The ruts that sprang back whole leave the layer.
        profile::mark("vehicles");
        self.ruts.recover(self.tick);
        // The bodies in the hands go back in front of their holders, where they are written.
        self.place_holdings();
        self.settle_rigids();
        self.carry_characters(&riders);
        self.seat_riders();
        ran_out
    }

    /// The vehicle's own input with what its drivers ask added, each share clamped.
    fn merged_vehicle_inputs(
        &self,
        drivers: &BTreeMap<EntityId, VehicleInput>,
    ) -> BTreeMap<EntityId, VehicleInput> {
        let mut merged = self.vehicle_inputs.clone();
        for (vehicle, ask) in drivers {
            let own = merged.entry(*vehicle).or_insert(VehicleInput::ZERO);
            *own = VehicleInput {
                throttle: own.throttle + ask.throttle,
                steer: own.steer + ask.steer,
                brake: own.brake + ask.brake,
                handbrake: (own.handbrake + ask.handbrake).clamp(0.0, 1.0),
                clutch: (own.clutch + ask.clutch).clamp(0.0, 1.0),
                gear_up: own.gear_up || ask.gear_up,
                gear_down: own.gear_down || ask.gear_down,
                diff_lock: own.diff_lock || ask.diff_lock,
                pressed: [false; 3],
            }
            .clamped();
        }
        merged
    }

    /// Takes the loose items every character passes over out of the solids, for the whole
    /// pass over the characters that follows: no obstacle for anybody's walk, and nothing
    /// anybody stands on. [`Sim::put_back_loose`] makes them solids again when it is done.
    fn take_out_loose(&mut self) -> Vec<EntityId> {
        let passed = loose_passed_over(&self.world, &self.rigids, &self.solids);
        for body in &passed {
            self.solids.remove_body(*body);
        }
        passed
    }

    /// Makes the loose items [`Sim::take_out_loose`] took out solids again.
    fn put_back_loose(&mut self, passed: &[EntityId]) {
        for body in passed {
            self.solids.update_body(&self.world, *body);
        }
    }

    /// Place the kinematic capsules and record the supports before the bodies move.
    fn place_character_colliders(&mut self) -> BTreeMap<EntityId, (EntityId, [f64; 3])> {
        let loose = self.take_out_loose();
        let world = &self.world;
        // A seated character has no capsule of its own: it neither collides with its
        // vehicle nor stands on anything ([`seats`] docs).
        self.physics.retain_characters(|id| {
            world
                .entity(id)
                .is_some_and(|entity| entity.character().is_some())
                && !self
                    .bodies
                    .get(&id)
                    .is_some_and(|body| body.seated.is_some())
                // A body that fell pushes nothing ([`collapse`]).
                && !self.fallen.contains_key(&id)
        });
        let tests = Cell::new(0);
        let mut riders = BTreeMap::new();
        for (&id, body) in &self.bodies {
            if body.seated.is_some() || self.fallen.contains_key(&id) {
                continue;
            }
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let Some(character) = entity.character() else {
                continue;
            };
            let groups = self.groups_of(entity);
            self.physics.place_character(
                id,
                CharacterCapsule::of(entity, character, &body.posture),
                groups,
                entity.is_down(),
            );
            // A body the layers keep from this character cannot be what it stands on.
            let through = walked_through(&self.world, &self.layers, &self.rigids, &self.solids, id);
            for body in &through {
                self.solids.remove_body(*body);
            }
            let around = Surroundings {
                heights: self.heights.as_deref(),
                solids: &self.solids,
                index: &self.index,
                tests: &tests,
                water: &self.water,
                runoff: &self.runoff,
            };
            if body.grounded
                && let Some(support) = around.riding(entity.position, character.radius_m)
                && let Ok(pose) = self.physics.pose(support)
            {
                riders.insert(id, (support, pose.position));
            }
            for body in &through {
                self.solids.update_body(&self.world, *body);
            }
        }
        self.put_back_loose(&loose);
        self.solid_tests = self.solid_tests.saturating_add(tests.get());
        riders
    }

    /// Carry grounded characters by their support's translation, then make room for a
    /// solid that moved into anyone's movement footprint during the rigid-body step.
    fn carry_characters(&mut self, riders: &BTreeMap<EntityId, (EntityId, [f64; 3])>) {
        let loose = self.take_out_loose();
        let tests = Cell::new(0);
        for (&id, body) in &mut self.bodies {
            if body.seated.is_some() || self.fallen.contains_key(&id) {
                continue;
            }
            let Some((character, position, down)) = self.world.entity(id).and_then(|entity| {
                entity
                    .character()
                    .map(|character| (character, entity.position, entity.is_down()))
            }) else {
                continue;
            };
            // The bodies the layers keep from this character do not make room for it: out of
            // the solids until it was carried.
            let through = walked_through(&self.world, &self.layers, &self.rigids, &self.solids, id);
            for body in &through {
                self.solids.remove_body(*body);
            }
            let around = Surroundings {
                heights: self.heights.as_deref(),
                solids: &self.solids,
                index: &self.index,
                tests: &tests,
                water: &self.water,
                runoff: &self.runoff,
            };
            let support = riders.get(&id).and_then(|&(support, previous)| {
                let pose = self.physics.pose(support).ok()?;
                Some((support, previous, pose.position))
            });
            let carried = support.map_or(position, |(_, previous, current)| {
                let [x, y, z] = position;
                let [px, py, pz] = previous;
                let [cx, cy, cz] = current;
                [x + (cx - px), y + (cy - py), z + (cz - pz)]
            });
            let (position, landed) = around.after_bodies(
                position,
                carried,
                character,
                &body.posture,
                support.map(|(id, _, _)| id),
                down,
            );
            if let Some(entity) = self.world.entity_mut(id) {
                entity.position = position;
            }
            if landed && body.velocity[1] <= 0.0 {
                body.grounded = true;
                body.velocity[1] = 0.0;
                body.off_ground_ticks = 0;
            }
            for body in &through {
                self.solids.update_body(&self.world, *body);
            }
        }
        self.put_back_loose(&loose);
        self.solid_tests = self.solid_tests.saturating_add(tests.get());
    }

    /// Update the moving solid and its spatial membership after a body changes pose.
    fn update_moving_body(&mut self, id: EntityId) {
        self.solids.update_body(&self.world, id);
        if let Some(entity) = self.world.entity(id) {
            self.index.own().insert(&self.world, entity);
        }
    }

    /// Writes every body's pose into its entity, and only when it changed since the one
    /// before (a body at rest keeps the document's own angles). A body whose pose is not a
    /// finite place within the world is taken out; nothing of it is written. A body at or under
    /// the floor under it stops there ([`Sim::stop_at_the_floor`]).
    fn settle_rigids(&mut self) {
        let ids: Vec<EntityId> = self.physics.dynamic_ids().collect();
        for id in ids {
            match self.physics.pose(id) {
                // A finite place within the world first: a pose that is not, is a body that
                // left the world, under the floor or not, and is taken out as it always was.
                Ok(pose) if in_the_world(&pose) => {
                    if pose.position[1] <= FALL_FLOOR_M
                        && pose.position[1] <= self.floor_under(pose.position)
                    {
                        let floor = self.floor_under(pose.position);
                        self.stop_at_the_floor(id, floor, pose);
                    } else if self.written.get(&id) != Some(&pose) {
                        self.write_pose(id, pose);
                        self.poses_written = self.poses_written.saturating_add(1);
                    }
                }
                _ => self.lose_body(id),
            }
        }
        // The last body gone in the tick: the fixed colliders go with it.
        if !self.physics.has_dynamic() {
            self.drop_statics();
        }
    }

    /// The floor under a body at `at` (`floor_of_the_world`): asked only for a middle at or under
    /// `FALL_FLOOR_M`, so nothing is read in an ordinary world.
    fn floor_under(&self, at: [f64; 3]) -> f64 {
        floor_of_the_world(self.heights.as_deref(), at)
    }

    /// What the edge of the world is for a thing ([`FALL_FLOOR_M`] docs; `docs/design/physics.md`,
    /// *The edge of the world*): a body whose middle passed the floor has no ground under it
    /// and stops there. It is put with its lowest point on the floor, taken out of the physics
    /// and of the solids, and its entity lies there at rest with its `body`, as a character at
    /// that floor does, until a command moves it: a change that touches its entity builds its
    /// body again where the world puts it ([`Sim::sync_rigids`]). Said once, in this tick,
    /// with the entity and where it stopped ([`EventKind::CameToFloor`]). Who sat in it
    /// stands where they were, as when a vehicle's body goes for any reason, and meets the
    /// floor as a character does: it lands there, and the landing is a `fall` if it hurts.
    fn stop_at_the_floor(&mut self, id: EntityId, floor: f64, pose: Pose) {
        // Its underside on the floor, as a character's feet are.
        let under = self.physics.lowest_under(id).unwrap_or(0.0);
        let pose = Pose {
            position: [pose.position[0], floor + under, pose.position[2]],
            rotation: pose.rotation,
        };
        self.write_pose(id, pose);
        self.poses_written = self.poses_written.saturating_add(1);
        self.physics.remove(id);
        self.solids.remove_body(id);
        self.at_the_floor.insert(id);
        self.rigids.own().retain(|rigid| *rigid != id);
        self.joints.own().retain(|joint| *joint != id);
        self.joint_frames.remove(&id);
        self.vehicle_inputs.remove(&id);
        self.parking_brakes.remove(&id);
        self.unseat_riders_of(id);
        let position = pose.position;
        self.push_event(
            self.tick,
            EventKind::CameToFloor {
                target: id,
                position,
            },
        );
    }

    /// The terrain for the queries in a world the physics holds no collider for: the shape the
    /// terrain's collider is made from, kept apart from the physics world so that nothing is
    /// inserted in it behind the simulation's back. Made again when the ground is another
    /// field than the one it was made from.
    fn keep_spare_terrain(&mut self) {
        let Some(field) = self.heights.clone() else {
            self.spare_terrain = None;
            return;
        };
        if self
            .spare_terrain
            .as_ref()
            .is_some_and(|(from, _)| Arc::ptr_eq(from, &field))
        {
            return;
        }
        // A ground the library refuses is not kept: the sentence is said by the terrain the
        // physics gets once a body is there.
        self.spare_terrain = physics::Physics::spare_terrain(&field)
            .ok()
            .map(|standing| (Arc::clone(&field), standing));
    }

    /// Takes the fixed colliders out of the physics world: what a world without a dynamic
    /// body keeps of its solids.
    fn drop_statics(&mut self) {
        self.keep_spare_terrain();
        self.physics.retain_characters(|_| false);
        if self.statics_made {
            self.physics.remove_statics();
            self.statics = Derived::default();
            self.statics_made = false;
            self.waiting = Derived::default();
            self.terrain_of = None;
            self.feet_of = None;
        }
    }

    /// Writes `pose` into the entity of the body `id` and remembers it as written.
    fn write_pose(&mut self, id: EntityId, pose: Pose) {
        let orientation = read_angles(pose.rotation);
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = pose.position;
            entity.set_orientation(orientation);
        }
        self.written.insert(id, pose);
        self.update_moving_body(id);
    }

    /// Takes the body of entity `id` out for good: of the physics, of the lists and of its
    /// entity's components. Its entity keeps its last pose, and is from now on what it is
    /// without the component: a solid shape or model is a fixed collider there, made at once
    /// while the fixed colliders exist, so the world of the next tick is what any take-over
    /// would make of it, listed or whole.
    fn lose_body(&mut self, id: EntityId) {
        self.physics.remove(id);
        self.solids.remove_body(id);
        self.written.remove(&id);
        self.rigids.own().retain(|rigid| *rigid != id);
        // Its joints went with its body, its own and those of entities held to it, and its
        // vehicle: a vehicle is the body.
        self.joints.own().retain(|joint| *joint != id);
        self.joint_frames.remove(&id);
        self.vehicle_inputs.remove(&id);
        self.parking_brakes.remove(&id);
        self.unseat_riders_of(id);
        // A joint joins two bodies: its own joint, and those that held other bodies to it,
        // go with the body, so the running world stays one a document may hold.
        let held_to_it = self.world.jointed_to(&[id]);
        if let Some(entity) = self.world.entity_mut(id) {
            entity.remove_component("body");
            entity.remove_component("joint");
            entity.remove_component("vehicle");
        }
        for jointed in held_to_it {
            if let Some(entity) = self.world.entity_mut(jointed) {
                entity.remove_component("joint");
            }
            self.joint_frames.remove(&jointed);
        }
        self.solids.renew(&self.world, &[id]);
        if self.statics_made {
            self.static_now(id);
        }
        self.problem(format!(
            "entity {id}'s rigid body is no longer at a finite place within the world and was \
             taken out of the physics; its entity keeps its last pose and no longer has a \
             `body` component, and the joints that held it, or held other bodies to it, and \
             its vehicle went with it"
        ));
    }

    /// Keeps a problem sentence (once: the same thing gone wrong again after a change is
    /// not said twice), or counts it when the list is full.
    fn problem(&mut self, why: impl Into<String>) {
        let why = why.into();
        if self.problems.contains(&why) {
            return;
        }
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(why);
        } else {
            self.problems_dropped = self.problems_dropped.saturating_add(1);
        }
    }

    /// Brings the physics world ([`physics`]) up to date with the world just taken over,
    /// `before` being the running world as it was: the rigid bodies first, in id order, then
    /// the fixed colliders, which exist while a body does. The operations reach the library
    /// in the same order for a change taken over as what it touched ([`touched`]) and for
    /// the whole world, so both give the same state to the bit.
    fn sync_physics(&mut self, before: &World, touched: Option<&[EntityId]>) {
        // What no longer is an entity with a body is no body at the floor: the list and the
        // hash forget it, and nothing builds it.
        self.at_the_floor.retain(|id| {
            self.world
                .entity(*id)
                .is_some_and(|entity| entity.body().is_some())
        });
        self.sync_rigids(before, touched);
        self.sync_joints(before, touched);
        self.sync_fellings(touched);
        self.note_brought_down(touched);
        self.keep_actuators();
        self.sync_tools(touched);
        self.sync_vehicles(touched);
        self.keep_seats(before);
        self.keep_mounts(before);
        self.solids.clear_bodies();
        for id in self.physics.dynamic_ids() {
            self.solids.update_body(&self.world, id);
        }
        // The solids of the prisms on the terrain, from the ground there is now.
        self.solids.set_ground(self.heights.clone(), &self.world);
        if !self.physics.has_dynamic() {
            // Nothing steps and nothing collides: the fixed colliders are not kept. The
            // queries still answer for the ground, off a terrain kept apart
            // ([`Sim::keep_spare_terrain`]).
            self.drop_statics();
            return;
        }
        self.spare_terrain = None;
        self.sync_terrain();
        self.sync_walls();
        self.sync_statics(before, touched);
        self.sync_footing();
    }

    /// The ground and the fixed colliders of a world that has a dynamic body again after
    /// it had none ([`Sim::drop_statics`]): what a body taken off the floor of the world
    /// needs, as a change that gives the world its first body has them made
    /// ([`Sim::sync_physics`]). `before` is the world as it was.
    fn ground_and_statics_again(&mut self, before: &World, touched: Option<&[EntityId]>) {
        self.spare_terrain = None;
        self.sync_terrain();
        self.sync_walls();
        self.sync_statics(before, touched);
        self.sync_footing();
    }

    /// The prisms on the terrain (`shape.base` `terrain`), whose walls are taken down to
    /// the ground. The solids the characters meet are made again from another ground
    /// ([`solid::Solids::set_ground`]); the colliders are made again when the ground is
    /// another field than the one they were made from (another terrain, or a road that
    /// starts or stops levelling it): every fixed collider, in id order, as a whole
    /// take-over makes them, so the library holds them in the same order after either. An
    /// entity a whole take-over finds unchanged keeps its collider, so a prism on the
    /// terrain would else meet the ground there was. The ground is the same under a change
    /// that does not touch it, and a world without a prism on the terrain never makes a
    /// collider again for it.
    fn sync_footing(&mut self) {
        let Some(field) = self.heights.clone() else {
            self.feet_of = None;
            return;
        };
        if self
            .feet_of
            .as_ref()
            .is_some_and(|from| Arc::ptr_eq(from, &field))
        {
            return;
        }
        // Colliders kept from another ground (when nothing was kept, as after the first
        // take-over, all were made from this ground).
        let kept = self.feet_of.is_some() && self.statics_made;
        self.feet_of = Some(field);
        if !kept || !self.stands_on_the_ground() {
            return;
        }
        for id in self.statics.iter().copied() {
            self.physics.remove(id);
        }
        // Every collider is made again: fresh lists, which copy nothing of the old.
        self.statics = Derived::default();
        let order: Vec<EntityId> = self.world.entities().map(|e| e.id).collect();
        let waited = std::mem::take(&mut self.waiting);
        self.make_statics(&order, true, waited);
    }

    /// Whether any entity is a prism on the terrain (`shape.base` `terrain`), whose collider
    /// follows the ground.
    fn stands_on_the_ground(&self) -> bool {
        self.world.entities().any(|entity| {
            entity.shape().is_some_and(|shape| {
                shape.kind == gamecraft_world::ShapeKind::Prism && !shape.base.is_flat()
            })
        })
    }

    /// The colliders of the retaining walls of the roads with a `wall`
    /// (`gamecraft_world::World::retaining_walls_over`), one fixed triangle mesh per road,
    /// made again when the ground or the terrain's own field is another one than the ones
    /// they were made from; without either, none. The walls are nobody's collider: they are
    /// not bodies, so they are not in the state the hash writes. A refusal leaves the walls
    /// there were and says why once; the next change tries again.
    fn sync_walls(&mut self) {
        let (Some(field), Some(natural)) = (self.heights.clone(), self.natural.clone()) else {
            self.remove_walls();
            return;
        };
        if let Some((made_of, made_from)) = &self.walls_of
            && Arc::ptr_eq(made_of, &field)
            && Arc::ptr_eq(made_from, &natural)
        {
            return;
        }
        self.remove_walls();
        let walls = match self.world.retaining_walls_over(&natural, &field) {
            Ok(walls) => walls,
            Err(why) => {
                self.problem(format!(
                    "the retaining walls of the roads are not solid: {why}"
                ));
                return;
            }
        };
        if walls.is_empty() {
            self.walls_of = Some((field, natural));
            return;
        }
        // Every wall of a road as one mesh: a few thousand triangles a side, as one collider.
        let mut meshes: BTreeMap<EntityId, WallMesh> = BTreeMap::new();
        for wall in &walls {
            let mesh = match wall.surface() {
                Ok(mesh) => mesh,
                Err(why) => {
                    self.problem(format!("a retaining wall is not solid: {why}"));
                    continue;
                }
            };
            let Some(entry) = meshes.get_mut(&wall.road) else {
                meshes.insert(wall.road, (mesh.positions, triangles_of(&mesh.indices)));
                continue;
            };
            let Ok(base) = u32::try_from(entry.0.len()) else {
                continue;
            };
            for position in &mesh.positions {
                if entry.0.len() >= MAX_MESH_VERTICES {
                    break;
                }
                entry.0.push(*position);
            }
            for triangle in triangles_of(&mesh.indices) {
                if entry.1.len() >= MAX_MESH_TRIANGLES {
                    break;
                }
                if let Some([a, b, c]) = triangle
                    .iter()
                    .map(|&i| i.checked_add(base))
                    .collect::<Option<Vec<_>>>()
                    .and_then(|v| <[u32; 3]>::try_from(v).ok())
                {
                    entry.1.push([a, b, c]);
                }
            }
        }
        for (road, (positions, triangles)) in meshes {
            match self.physics.add_fixed_trimesh(
                road,
                &positions,
                &triangles,
                crate::physics::Material {
                    friction: TERRAIN_FRICTION,
                    restitution: 0.0,
                },
            ) {
                Ok(()) => self.wall_roads.own().push(road),
                Err(why) => self.problem(format!(
                    "the retaining walls of entity {road} are not solid: {why}"
                )),
            }
        }
        self.walls_of = Some((field, natural));
    }

    /// Takes every wall collider out of the physics.
    fn remove_walls(&mut self) {
        for road in self.wall_roads.own().drain(..) {
            self.physics.remove_ground(road);
        }
        self.walls_of = None;
    }

    /// The dynamic bodies of the world: in id order, each kept when it goes on flying and
    /// made again otherwise, at rest where the world puts it; a body that could not be built
    /// is tried again at every take-over, as what the change touched or whole; then out what
    /// is a body in the physics but no longer one of the world.
    fn sync_rigids(&mut self, before: &World, touched: Option<&[EntityId]>) {
        let ids = std::mem::take(self.rigids.own());
        let mut kept = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let built = self.physics.is_dynamic(id) == Some(true);
            // A body at the floor of the world stays there until a command moves its entity:
            // a change that touched it builds it again where the world puts it.
            if self.at_the_floor.contains(&id) {
                // A change that touched its entity, or a whole take-over that puts its entity
                // elsewhere, builds it again where the world puts it; a whole take-over that
                // kept its entity leaves it at the floor.
                let moved = match touched {
                    Some(touched) => sorted_has(touched, id),
                    None => before.entity(id) != Some(entity),
                };
                if !moved {
                    kept.push(id);
                    continue;
                }
                self.at_the_floor.remove(&id);
            }
            // A change that did not touch the entity leaves a body that was built alone: it
            // goes on flying.
            if let Some(touched) = touched
                && !sorted_has(touched, id)
                && built
            {
                kept.push(id);
                continue;
            }
            // Whether the entity is the very one of the world before, the box of its model
            // too: what a body goes on flying on after a whole take-over, and what a body
            // that could not be built is tried again as.
            let unchanged = before.entity(id) == Some(entity)
                && self.same_box(before, entity)
                && self.same_model_collider(before, entity);
            let goes_on = built && touched.is_none() && unchanged;
            if goes_on {
                kept.push(id);
                continue;
            }
            // Tried again: a body that could not be built, as what it was. Room may have been
            // freed since, by a body that left the world in a tick. It fails as it did, to the
            // same sentence, which was said when it was first tried: not said twice.
            let again = !built && unchanged;
            self.physics.remove(id);
            self.written.remove(&id);
            // What it meets: its collision layers, given as soon as it exists.
            let groups = self.groups_of(entity);
            // A body of a `convex` model whose hull is not there is its box, and one of a
            // `decomposed` model without its parts: said once, below.
            let trouble = self
                .world
                .model_hull_trouble(entity)
                .or_else(|| self.world.model_decomposition_trouble(entity));
            let made = colliders::dynamic(&self.world, entity).and_then(|spec| {
                self.physics
                    .add_dynamic_mounted(
                        id,
                        spec.pose,
                        spec.shape,
                        spec.at,
                        Dynamic {
                            mass_kg: spec.mass_kg,
                            velocity: Velocity::ZERO,
                        },
                        spec.material,
                        &spec.mounted,
                    )
                    // Its centre of mass where the component puts it; a body whose centre
                    // cannot be there is left out, as one that could not be built.
                    .and_then(|()| {
                        self.physics
                            .shift_centre_of_mass(id, spec.centre_of_mass_offset_m)
                            .inspect_err(|_| {
                                self.physics.remove(id);
                            })
                    })
                    .and_then(|()| self.physics.set_groups(id, groups))
                    .map(|()| spec.pose)
            });
            match made {
                Ok(pose) => {
                    self.written.insert(id, pose);
                    kept.push(id);
                    // A loose item light enough is kept from the characters (`loose` docs).
                    self.item_layers(id);
                    // A body in somebody's hands that the change made again starts where the
                    // world puts it: out of the hands, once the take-over is done.
                    if self.holder_of(id).is_some() {
                        self.unheld.push(id);
                    }
                }
                // Left out, it stays among the bodies: it is tried again at the next take-over.
                Err(why) => {
                    if !again {
                        self.problem(why.to_string());
                    }
                    kept.push(id);
                }
            }
            if let Some(trouble) = trouble {
                self.problem(trouble);
            }
        }
        self.rigids = Derived::new(kept);
        let stray: Vec<EntityId> = self
            .physics
            .dynamic_ids()
            .filter(|id| !sorted_has(&self.rigids, *id))
            .collect();
        for id in stray {
            self.physics.remove(id);
            self.written.remove(&id);
        }
    }

    /// The joints of the world, in id order, after the bodies ([`Sim::sync_rigids`]): each
    /// one whose entity no longer has it, or whose body went, is taken out; each one made
    /// again when the change touched its entity or the other it holds on to, or when the
    /// physics holds none for it (its bodies could not be made before), is made with the
    /// frames it was made with before as long as its anchors, axis and other are the same,
    /// so what it measures goes on counted from the same pose; a new one joins the list.
    /// Whole, the list is every joint of the world again. A joint that could not be made
    /// stays among them, to be tried again at the next take-over.
    fn sync_joints(&mut self, before: &World, touched: Option<&[EntityId]>) {
        let jointed = |entity: &Entity| entity.joint().is_some() && entity.body().is_some();
        match touched {
            Some(touched) => {
                for &id in touched {
                    if !sorted_has(&self.joints, id)
                        && let Some(entity) = self.world.entity(id)
                        && jointed(entity)
                    {
                        insert_sorted(self.joints.own(), id);
                    }
                }
            }
            None => {
                self.joints = Derived::new(
                    self.world
                        .entities()
                        .filter(|entity| jointed(entity))
                        .map(|entity| entity.id)
                        .collect(),
                );
            }
        }
        let ids = std::mem::take(self.joints.own());
        let mut kept = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(entity) = self.world.entity(id) else {
                self.joint_frames.remove(&id);
                continue;
            };
            let Some(joint) = entity.joint().filter(|_| entity.body().is_some()) else {
                self.physics.remove_joint(id);
                self.joint_frames.remove(&id);
                continue;
            };
            let other = joint.other;
            // A joint of a thing at the floor of the world, or to one, is not made: the thing
            // is out of the physics on purpose ([`Sim::stop_at_the_floor`]) until a command
            // moves it, and that is no fault of the world to say. It stays one of the
            // world's joints, and is made at the take-over after the move.
            if self.at_the_floor.contains(&id)
                || other.is_some_and(|o| self.at_the_floor.contains(&o))
            {
                kept.push(id);
                continue;
            }
            let again = !self.physics.has_joint(id)
                || match touched {
                    Some(touched) => {
                        sorted_has(touched, id) || other.is_some_and(|o| sorted_has(touched, o))
                    }
                    None => {
                        before.entity(id) != Some(entity)
                            || other.is_some_and(|o| before.entity(o) != self.world.entity(o))
                    }
                };
            if !again {
                kept.push(id);
                continue;
            }
            let frames = self
                .joint_frames
                .get(&id)
                .copied()
                .filter(|_| same_joint(before.entity(id).and_then(Entity::joint), Some(joint)));
            match self.physics.set_joint(id, other, joint_spec(joint), frames) {
                Ok(()) => {
                    if frames.is_none()
                        && let Some(made) = self.physics.joint_frames(id)
                    {
                        self.joint_frames.insert(id, made);
                    }
                    kept.push(id);
                }
                Err(why) => {
                    // Said once for the same thing gone wrong; tried again next time.
                    let to = match other {
                        Some(other) => format!("entity {other}"),
                        None => "the world".to_owned(),
                    };
                    self.problem(format!("entity {id}'s joint to {to} was not made: {why}"));
                    kept.push(id);
                }
            }
        }
        self.joints = Derived::new(kept);
        self.joint_frames
            .retain(|id, _| sorted_has(&self.joints, *id));
        // Out what is a joint in the physics but no longer one of the world, but for the
        // hinge of a felled trunk, which is the simulation's own ([`Sim::sync_fellings`]).
        let stray: Vec<EntityId> = self
            .physics
            .joint_ids()
            .filter(|id| !sorted_has(&self.joints, *id) && !self.hinged(*id))
            .collect();
        for id in stray {
            self.physics.remove_joint(id);
        }
    }

    /// Whether the trunk `id` hangs on its stump: it is among the felled trunks ([`felling`]).
    fn hinged(&self, id: EntityId) -> bool {
        self.fellings
            .binary_search_by(|&(trunk, _)| trunk.cmp(&id))
            .is_ok()
    }

    /// The vehicles of the world, after the bodies ([`Sim::sync_rigids`]): each entity with
    /// a `vehicle` component and a `body` the physics holds gets its controller, made again
    /// when its body was made again (a body that starts again at rest, as after a change to
    /// its entity) or when the component changed, and kept otherwise, with how far its wheels
    /// have rolled ([`physics::Physics::sync_vehicle`]); one whose component or body went
    /// loses it. Whole, every vehicle of the world is looked at; listed, the entities the
    /// change touched and those the physics holds. A vehicle that could not be made is said
    /// once and tried again at the next take-over. Its input is kept while the entity is
    /// still a vehicle.
    fn sync_vehicles(&mut self, touched: Option<&[EntityId]>) {
        let world = &self.world;
        let is_vehicle = |id: EntityId| world.entity(id).is_some_and(|e| e.vehicle().is_some());
        // A parking brake stays while the entity is a vehicle that has one: a `brakes` block
        // that says so, whatever else changed in it.
        self.parking_brakes = self
            .parking_brakes
            .iter()
            .copied()
            .filter(|id| is_vehicle(*id) && has_parking_brake(world, *id))
            .collect();
        let mut seen: BTreeSet<EntityId> = self.physics.vehicle_ids().collect();
        match touched {
            Some(touched) => seen.extend(touched.iter().copied().filter(|&id| is_vehicle(id))),
            None => seen.extend(
                world
                    .entities()
                    .filter(|entity| entity.vehicle().is_some())
                    .map(|entity| entity.id),
            ),
        }
        // What inputs stay: those of entities that are still vehicles, whether or not the
        // physics could make them.
        let still: BTreeSet<EntityId> = self
            .vehicle_inputs
            .keys()
            .copied()
            .filter(|&id| is_vehicle(id))
            .collect();
        for id in seen {
            let spec = self
                .world
                .entity(id)
                .filter(|entity| entity.body().is_some())
                .and_then(|entity| entity.vehicle())
                .map(vehicle_spec);
            let Some(spec) = spec else {
                self.physics.remove_vehicle(id);
                self.unseat_riders_of(id);
                continue;
            };
            // A vehicle at the floor of the world has no body on purpose
            // ([`Sim::stop_at_the_floor`]): there is nothing to make a vehicle of until a
            // command moves it, and that is no fault of the world to say.
            if self.at_the_floor.contains(&id) {
                continue;
            }
            if let Err(why) = self.physics.sync_vehicle(id, spec) {
                // Said once for the same thing gone wrong; tried again next time.
                self.problem(format!("entity {id}'s vehicle was not made: {why}"));
            }
        }
        self.vehicle_inputs.retain(|id, _| still.contains(id));
        let world = &self.world;
        self.physics.forget_parked(|id| {
            world
                .entity(id)
                .is_some_and(|entity| entity.vehicle().is_some() && entity.body().is_some())
        });
    }

    /// Whether the model of `entity` has the bounding box now that it had in `before`: what
    /// a dynamic model is built from.
    fn same_box(&self, before: &World, entity: &Entity) -> bool {
        entity.model().is_none_or(|model| {
            before.model_bounds(&model.asset) == self.world.model_bounds(&model.asset)
        })
    }

    /// Whether the model of `entity` has the collider data now that it had in `before`: the
    /// default collider of its file when it says `auto`, the hulls of its asset when its
    /// collider is `convex` and the meshes of its asset when it is `trimesh` (a comparison of
    /// the hulls and the meshes themselves, so only where each is one).
    fn same_model_collider(&self, before: &World, entity: &Entity) -> bool {
        let Some(model) = entity.model() else {
            return true;
        };
        let asset = &model.asset;
        if model.collider == gamecraft_world::ModelCollider::Auto
            && before.model_default(asset) != self.world.model_default(asset)
        {
            return false;
        }
        let convex = |w: &World| {
            matches!(
                w.model_collider(entity),
                Some(gamecraft_world::ModelCollider::Convex { .. })
            )
        };
        let trimesh =
            |w: &World| w.model_collider(entity) == Some(&gamecraft_world::ModelCollider::Trimesh);
        if (convex(&self.world) || convex(before))
            && before.model_hulls(asset) != self.world.model_hulls(asset)
        {
            return false;
        }
        if (trimesh(&self.world) || trimesh(before))
            && before.model_meshes(asset) != self.world.model_meshes(asset)
        {
            return false;
        }
        let decomposed = |w: &World| {
            matches!(
                w.model_collider(entity),
                Some(gamecraft_world::ModelCollider::Decomposed(_))
            )
        };
        !((decomposed(&self.world) || decomposed(before))
            && before.model_decompositions(asset) != self.world.model_decompositions(asset))
    }

    /// Makes the convex parts of every model of `world` that takes the `decomposed`
    /// collider, from the triangles the host handed over for the `trimesh` collider: once
    /// for an asset and a group of settings ([`decompose`]). A decomposition already in
    /// `world` that was made from the very triangles the asset has now is kept; one the
    /// running world has, made from those same triangles, is carried over; any other is made
    /// now and handed to the world ([`World::set_model_decompositions`]) in place of the one
    /// made with the same settings. A model whose asset has no triangles handed over gets
    /// none, and [`World::model_decomposition_trouble`] says so.
    fn provide_decompositions(&self, world: &mut World, since: Option<&[EntityId]>) {
        let mut wanted: Vec<(String, gamecraft_world::Decompose)> = Vec::new();
        let mut want = |entity: &Entity| {
            let Some(model) = entity.model() else {
                return;
            };
            let Some(gamecraft_world::ModelCollider::Decomposed(settings)) =
                world.model_collider(entity)
            else {
                return;
            };
            let key = (model.asset.clone(), *settings);
            if !wanted.contains(&key) {
                wanted.push(key);
            }
        };
        match since {
            Some(ids) => ids
                .iter()
                .filter_map(|id| world.entity(*id))
                .for_each(&mut want),
            None => world.entities().for_each(&mut want),
        }
        let mut fresh: Vec<(String, gamecraft_world::ModelDecomposition)> = Vec::new();
        for (asset, settings) in wanted {
            let meshes = world.model_meshes_of(&asset);
            let same_triangles = |made: &gamecraft_world::ModelDecomposition| {
                !meshes.is_empty() && made.meshes.as_slice() == meshes
            };
            if world
                .model_decomposition(&asset, settings)
                .is_some_and(&same_triangles)
            {
                continue;
            }
            // The running world's, made from the very same triangles.
            if let Some(made) = self
                .world
                .model_decomposition(&asset, settings)
                .filter(|made| same_triangles(made))
            {
                fresh.push((asset, made.clone()));
                continue;
            }
            // Nothing to make them from: said by `model_decomposition_trouble`.
            if meshes.is_empty() {
                continue;
            }
            fresh.push((asset, decompose::decompose_meshes(meshes, settings)));
        }
        if fresh.is_empty() {
            return;
        }
        let mut all = world.all_model_decompositions().clone();
        for (asset, made) in fresh {
            let list = all.entry(asset).or_default();
            list.retain(|other| {
                other.resolution != made.resolution || other.max_parts != made.max_parts
            });
            list.push(made);
        }
        world.set_model_decompositions(all);
    }

    /// The terrain collider, made again when the ground is another height field than the one
    /// it was made from.
    fn sync_terrain(&mut self) {
        match self.heights.clone() {
            Some(field) => {
                if self
                    .terrain_of
                    .as_ref()
                    .is_some_and(|from| Arc::ptr_eq(from, &field))
                {
                    return;
                }
                // Made from the field only when the library took it: a refusal leaves the
                // collider there was and the field it was made from, so the next change
                // tries again; the sentence is said once.
                match self.physics.set_terrain(&field) {
                    Ok(()) => {
                        // A vehicle that sleeps stands on its wheels' casts, which nothing
                        // makes while it sleeps: the ground that moved under a wheel wakes it
                        // (`docs/design/physics.md`, *Bodies that rest*). Without the field
                        // the collider was made from, every one wakes.
                        let before = self.terrain_of.take();
                        self.physics.wake_vehicles_where(|at| match &before {
                            Some(before) => ground_moved_at(before, &field, at),
                            None => true,
                        });
                        self.terrain_of = Some(field);
                    }
                    Err(why) => self.problem(why.to_string()),
                }
            }
            None => {
                if self.terrain_of.take().is_some() {
                    self.physics.remove_terrain();
                    self.physics.wake_vehicles_where(|_| true);
                }
            }
        }
    }

    /// The fixed colliders: out those of the entities the change touched, or (after a whole
    /// take-over) whose entity or asset is not the very ones they were built from; then in
    /// every entity that is solid and has none, in id order, until the physics has no room
    /// left. From there the entities wait ([`Sim::waiting`]) and are tried again at the next
    /// take-over. All the entities the first time and after a whole take-over; the entities
    /// the change touched and those that waited otherwise, which are together every solid
    /// entity without a collider, so both paths make the same colliders in the same order.
    fn sync_statics(&mut self, before: &World, touched: Option<&[EntityId]>) {
        // A door whose panel is the same keeps its fixed collider, wherever the panel stands
        // on its swing: it is moved ([`Sim::move_door_colliders`]), not made again, so the
        // order of the colliders in the library is the same after a change as after a whole
        // take-over.
        let same_panel = |now: &World, id: EntityId| {
            now.entity(id).zip(before.entity(id)).is_some_and(|(a, b)| {
                a.door().is_some()
                    && b.door().is_some()
                    && a.shape() == b.shape()
                    && a.scale == b.scale
            })
        };
        let renewed: Vec<EntityId> = match touched {
            Some(touched) => self
                .statics
                .iter()
                .copied()
                .filter(|id| sorted_has(touched, *id) && !same_panel(&self.world, *id))
                .collect(),
            None => self
                .statics
                .iter()
                .copied()
                .filter(|id| self.static_changed(before, *id) && !same_panel(&self.world, *id))
                .collect(),
        };
        for id in &renewed {
            // A body the change made of the entity took the collider's place already
            // ([`Sim::sync_rigids`]); what is left to take out is the fixed collider.
            if self.physics.kind(*id) != Some(Kind::Dynamic) {
                self.physics.remove(*id);
            }
        }
        // Only what renews leaves the list: a copy's list is made this simulation's own only
        // when something does.
        if !renewed.is_empty() {
            self.statics.own().retain(|id| !sorted_has(&renewed, *id));
        }
        self.collider_reads = 0;
        // Whether the fixed colliders are kept at all: a world without a dynamic body keeps
        // none ([`Sim::drop_statics`]), so the change that gives it its first one makes every
        // entity's again, in id order, as a whole take-over would.
        let none_kept = !self.statics_made;
        if none_kept || touched.is_none() || self.physics.has_room() {
            self.statics_made = true;
            // Every entity the first time and after a whole take-over; a change joins the
            // entities it touched and those that waited when the physics has room for one.
            let waited = std::mem::take(&mut self.waiting);
            self.collider_reads = self.collider_reads.saturating_add(waited.len());
            let order = match touched {
                None => self.world.entities().map(|e| e.id).collect(),
                Some(touched) if !none_kept => {
                    merged_ids(touched.to_vec(), waited.iter().map(|w| w.id).collect())
                }
                Some(_) => self.world.entities().map(|e| e.id).collect(),
            };
            self.make_statics(&order, true, waited);
        } else {
            // No room: nothing that waits can be made, and a world over the cap has many
            // waiting. They are not walked; the entities the change touched are, and a solid
            // among them refused now joins the waiting.
            let order: Vec<EntityId> = touched.unwrap_or_default().to_vec();
            let waited = std::mem::take(&mut self.waiting);
            self.make_statics(&order, false, waited);
        }
    }

    /// Whether the fixed collider of entity `id` is out of date for the world just taken
    /// over: its entity is not the very one of `before`, or the bounds or the parts of its
    /// model's asset are not.
    fn static_changed(&self, before: &World, id: EntityId) -> bool {
        let Some(entity) = self.world.entity(id) else {
            return true;
        };
        if before.entity(id) != Some(entity) {
            return true;
        }
        entity.model().is_some_and(|model| {
            before.model_bounds(&model.asset) != self.world.model_bounds(&model.asset)
                || before.model_parts(&model.asset) != self.world.model_parts(&model.asset)
                || !self.same_model_collider(before, entity)
        })
    }

    /// Gives every entity of `order` (in id order) the fixed collider it has as a solid
    /// without one, and stops where the physics has no room left: from there the entities
    /// wait for the next take-over, and the one refused now is said once, unless it was
    /// refused before (among what waited at the take-over before). What is no longer solid,
    /// or gone, simply drops out. With `joined`, `order` holds every entity that waited:
    /// what is not refused is made or drops out, so nothing waits after it; without, only
    /// the entities a change touched are in `order`, and what waited waits on unless it is
    /// refused now. `waited` is what waited at the take-over before, put back as it is when
    /// nothing is refused: shared with the copies of the simulation as it was. The dynamic
    /// bodies come first: they were made in [`Sim::sync_rigids`].
    fn make_statics(&mut self, order: &[EntityId], joined: bool, waited: Derived<Vec<Waiting>>) {
        for (n, &id) in order.iter().enumerate() {
            self.collider_reads = self.collider_reads.saturating_add(1);
            let refused_before = waited_tried(&waited, id);
            if let Err(why) = self.try_static(id) {
                // No room: this one and the rest wait, tried again at every take-over.
                let rest = order.get(n..).unwrap_or(&[]);
                self.collider_reads = self.collider_reads.saturating_add(rest.len());
                self.waiting = Derived::new(waiting_from(&waited, rest));
                if !refused_before {
                    self.problem(why);
                }
                return;
            }
        }
        if !joined {
            self.waiting = waited;
        }
    }

    /// Gives entity `id` its fixed collider between two ticks, as a solid without a body
    /// is: made now when the physics has room. Refused for want of room, it waits for the
    /// next take-over, said once now unless it was refused before.
    fn static_now(&mut self, id: EntityId) {
        let refused_before = waited_tried(&self.waiting, id);
        match self.try_static(id) {
            Ok(()) => {
                let at = self.waiting.partition_point(|waiting| waiting.id < id);
                if self.waiting.get(at).is_some_and(|waiting| waiting.id == id) {
                    self.waiting.own().retain(|waiting| waiting.id != id);
                }
            }
            Err(why) => {
                let at = self.waiting.partition_point(|w| w.id < id);
                let entry = Waiting { id, tried: true };
                let list = self.waiting.own();
                if list.get(at).is_some_and(|w| w.id == id) {
                    if let Some(slot) = list.get_mut(at) {
                        *slot = entry;
                    }
                } else {
                    list.insert(at, entry);
                }
                if !refused_before {
                    self.problem(why);
                }
            }
        }
    }

    /// Gives entity `id` its fixed collider when it is solid and has none, keeping `statics`
    /// in id order; nothing to do for anything else. A collider refused for another reason
    /// is a problem, said once. `Err` (the sentence) when the physics has no room left: then
    /// nothing is made and nothing is said here.
    fn try_static(&mut self, id: EntityId) -> Result<(), String> {
        if sorted_has(&self.statics, id) {
            return Ok(());
        }
        // A `convex` collider whose hulls are not there, or a `trimesh` collider whose
        // meshes are not, meets as the box: said once, naming the entity and the mesh. A
        // `decomposed` collider whose parts are not made, likewise.
        if let Some(trouble) = self
            .world
            .entity(id)
            .and_then(|entity| self.world.model_hull_trouble(entity))
        {
            self.problem(trouble);
        }
        if let Some(trouble) = self
            .world
            .entity(id)
            .and_then(|entity| self.world.model_decomposition_trouble(entity))
        {
            self.problem(trouble);
        }
        if let Some(trouble) = self
            .world
            .entity(id)
            .and_then(|entity| self.world.model_mesh_trouble(entity))
        {
            self.problem(trouble);
        }
        let Some(entity) = self.world.entity(id) else {
            return Ok(());
        };
        // An item in a slot has no place in the world: it is no collider.
        if self.world.is_stowed(id) {
            return Ok(());
        }
        let Some(fixed) = colliders::fixed(&self.world, entity, self.heights.as_deref()) else {
            return Ok(());
        };
        if !self.physics.has_room() {
            return Err(physics::too_full(id).to_string());
        }
        let material = Material {
            friction: colliders::FIXED_FRICTION,
            restitution: 0.0,
        };
        // What it meets: the entity's collision layers.
        let groups = self.groups_of(entity);
        let made = match fixed {
            colliders::Fixed::Shape { pose, shape, at } => {
                self.physics.add_fixed(id, pose, shape, at, material)
            }
            colliders::Fixed::Boxes { boxes, own } => self
                .physics
                .add_fixed_cuboids_mounted(id, &boxes, own, material),
            colliders::Fixed::Hulls { hulls, mounted } => {
                self.physics.add_fixed_hulls(id, &hulls, &mounted, material)
            }
            colliders::Fixed::Meshes { meshes, mounted } => self
                .physics
                .add_fixed_meshes(id, &meshes, &mounted, material),
            colliders::Fixed::Prism { pose, mesh } => {
                self.physics.add_fixed_prism(id, pose, &mesh, material)
            }
        }
        .and_then(|()| self.physics.set_groups(id, groups));
        match made {
            Ok(()) => {
                if !sorted_has(&self.statics, id) {
                    insert_sorted(self.statics.own(), id);
                }
            }
            Err(why) => self.problem(why.to_string()),
        }
        Ok(())
    }

    /// A hash of everything that moves or decides what moves next: the tick, the running world,
    /// every character's body and input, in id order, and (when there are any) which
    /// characters are inside which zones and which hold `interact`, the inputs' held facings,
    /// every rigid body's pose, velocity and sleeping flag in id order (from the physics'
    /// own state, not the angles written into the entity); and, when there are any,
    /// the projectiles in flight, the launchers' magazines, every health, the behaviours'
    /// states, the inputs' aim and fire, the agents' take-overs, the shots heard but not yet
    /// acted on, the timers that were started and not stopped since, the routes of corners
    /// handed to the behaviours ([`walk`]) and the ways towards what moves handed to them
    /// ([`steer`]), the vaults in progress ([`vault`]), the pace of the characters not at
    /// the default one ([`pace`]), the time of the clock where the clock runs ([`clock`])
    /// and, while any run, the clocks of wounds ([`PendingDown`]), what the characters that
    /// bleed have lost ([`bleed`]) and the tourniquets and treatments in progress
    /// ([`treat`]), the slot in the hands of the characters that carry `weapons` where it is
    /// not the document's, their switches under way and what each slot keeps
    /// ([`weapons`] docs), and what the behaviours that set a skill number know and feel
    /// ([`ai`]), and the children the ticks carry, each with its parent and where it stands
    /// ([`hierarchy`]). Events waiting to be
    /// taken,
    /// the problem sentences ([`Sim::problems`]) and the elevations of
    /// zeros ([`Sim::zero_elevation_deg`], derived data) are not part of it. Equal histories
    /// give equal hashes on every platform.
    pub fn state_hash(&self) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_u64(self.tick);
        hasher.write_u64(self.still.as_ref().map_or(0, |s| s.hash()));
        // The time of the clock, written only where the clock runs, so a world without one
        // hashes as it did before the clock existed.
        if let Some(clock) = &self.clock {
            hasher.write_u64(HASH_MARK_CLOCK);
            hasher.write_i64(clock.now(self.tick));
        }
        // The wetness of the ground, written only while it differs from the rain, so a world
        // of steady rain (as every world was before the ground could dry) hashes as it did.
        if let Some(wetness) = wetness::apart_from_rain(&self.world.environment) {
            hasher.write_u64(HASH_MARK_WETNESS);
            hasher.write_f64(wetness);
        }
        for (id, body) in &self.bodies {
            hasher.write_u64(id.0);
            if let Some(entity) = self.world.entity(*id) {
                for v in entity.position {
                    hasher.write_f64(v);
                }
                hasher.write_f64(entity.rotation_y_deg);
            }
            for v in body.velocity {
                hasher.write_f64(v);
            }
            hasher.write_bool(body.grounded);
            write_off_ground(&mut hasher, body);
            match self.inputs.get(id) {
                Some(input) => {
                    hasher.write_bool(true);
                    hasher.write_f64(input.forward);
                    hasher.write_f64(input.right);
                    hasher.write_f64(input.yaw_deg);
                    hasher.write_bool(input.run);
                    hasher.write_bool(input.jump);
                }
                None => hasher.write_bool(false),
            }
        }
        // Written only when there is one, so a world without bodies hashes as before.
        if self.physics.has_dynamic() {
            hasher.write_u64(HASH_MARK_RIGIDS);
            self.physics.write_state(&mut hasher);
            // The ruts of the run, under a mark of their own, only while there are any: a
            // world on firm ground hashes as before step 4.
            if !self.ruts.is_empty() {
                hasher.write_u64(HASH_MARK_RUTS);
                self.ruts.write_hash(&mut hasher);
            }
            // What the wheels packed and the document does not say yet, only while there is
            // any: a world on firm ground, or one whose wheels wrote all, hashes as before.
            if !self.compaction.is_empty() {
                hasher.write_u64(HASH_MARK_COMPACTION);
                self.compaction.write_hash(&mut hasher);
            }
        }
        // The water on the ground, under a mark of its own, only while it holds any: a
        // world without water on the ground hashes as before.
        if !self.runoff.is_empty() {
            hasher.write_u64(HASH_MARK_RUNOFF);
            self.runoff.write_hash(&mut hasher);
        }
        // Written only while a vehicle was given an input, so a world without one hashes as
        // before: the bodies of the vehicles are in the bodies' mark.
        if !self.vehicle_inputs.is_empty() {
            hasher.write_u64(HASH_MARK_VEHICLES);
            for (id, input) in &self.vehicle_inputs {
                hasher.write_u64(id.0);
                hasher.write_f64(input.throttle);
                hasher.write_f64(input.steer);
                hasher.write_f64(input.brake);
                // The rest only while any is asked, so an input of the first three hashes as
                // before step 3.
                if input.handbrake != 0.0
                    || input.clutch != 0.0
                    || input.gear_up
                    || input.gear_down
                    || input.diff_lock
                {
                    hasher.write_u64(HASH_MARK_VEHICLE_PEDALS);
                    hasher.write_f64(input.handbrake);
                    hasher.write_f64(input.clutch);
                    hasher.write_bool(input.gear_up);
                    hasher.write_bool(input.gear_down);
                    hasher.write_bool(input.diff_lock);
                }
            }
        }
        // The bodies at the floor of the world, only while any is, so a world where nothing
        // fell off hashes as before: they are out of the physics, so no body's mark has them.
        if !self.at_the_floor.is_empty() {
            hasher.write_u64(HASH_MARK_AT_THE_FLOOR);
            for id in &self.at_the_floor {
                hasher.write_u64(id.0);
            }
        }
        // The vehicles on their parking brake, only while any is, so a world where none is
        // hashes as before: the vehicle's body is in the bodies' mark.
        if !self.parking_brakes.is_empty() {
            hasher.write_u64(HASH_MARK_PARKING_BRAKE);
            for id in &self.parking_brakes {
                hasher.write_u64(id.0);
            }
        }
        // Written only while a zone of a vehicle is hurt or a tank is not full, so a world
        // without a hurt vehicle hashes as before: the vehicle's body is in the bodies' mark.
        let damaged: Vec<(EntityId, &crate::vehicle_damage::VehicleDamage, &[ZoneCard])> =
            self.physics.damaged().collect();
        if !damaged.is_empty() {
            hasher.write_u64(HASH_MARK_VEHICLE_DAMAGE);
            for (id, damage, _) in damaged {
                hasher.write_u64(id.0);
                damage.write(&mut hasher);
            }
        }
        // Written only while anybody sits in a seat, so a world where nobody does hashes as
        // before: the vehicle's body is in the bodies' mark.
        self.hash_seats(&mut hasher);
        self.hash_drives(&mut hasher);
        // Written only while anybody drags a body that is down ([`drag`] docs).
        self.hash_drags(&mut hasher);
        // Written only while any item a character let go of is still moving, so a world where
        // nobody drops anything hashes as it did before the mechanism existed (`loose` docs):
        // the item's own pose is in the bodies' mark.
        self.hash_loose(&mut hasher);
        // Written only once anything of a burst happened ([`burst`] docs).
        self.hash_bursts(&mut hasher);
        // Written only while anybody holds a body in its hands, so a world where nobody does
        // hashes as it did before the mechanism existed: the body's own pose is in the
        // bodies' mark.
        if !self.holding.is_empty() {
            hasher.write_u64(HASH_MARK_HOLDING);
            for (who, kept) in &self.holding {
                hasher.write_u64(who.0);
                hasher.write_u64(kept.body.0);
                hasher.write_u64(u64::from(kept.ticks));
                hasher.write_bool(kept.charging);
            }
        }
        // Written only when present, so a world without scenario state hashes as before.
        if !self.inside.is_empty() {
            hasher.write_u64(HASH_MARK_INSIDE);
            for (who, zone) in &self.inside {
                hasher.write_u64(who.0);
                hasher.write_u64(zone.0);
            }
        }
        let pressing: Vec<EntityId> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.interact)
            .map(|(id, _)| *id)
            .collect();
        if !pressing.is_empty() || !self.held.is_empty() {
            hasher.write_u64(HASH_MARK_HELD);
            for id in &pressing {
                hasher.write_u64(id.0);
            }
            hasher.write_u64(u64::MAX);
            for id in &self.held {
                hasher.write_u64(id.0);
            }
        }
        let facing: Vec<(EntityId, Face)> = self
            .inputs
            .iter()
            .filter_map(|(id, i)| i.face.map(|f| (*id, f)))
            .collect();
        if !facing.is_empty() {
            hasher.write_u64(HASH_MARK_FACE);
            for (id, face) in facing {
                hasher.write_u64(id.0);
                match face {
                    Face::Point([x, z]) => {
                        hasher.write_u64(0);
                        hasher.write_f64(x);
                        hasher.write_f64(z);
                    }
                    Face::Entity { id: target, pitch } => {
                        hasher.write_u64(1);
                        hasher.write_u64(target.0);
                        hasher.write_bool(pitch);
                    }
                }
            }
        }
        self.hash_combat(&mut hasher);
        self.hash_timers(&mut hasher);
        self.hash_clips(&mut hasher);
        self.hash_stance(&mut hasher);
        self.hash_pace(&mut hasher);
        self.hash_aiming(&mut hasher);
        self.hash_actions(&mut hasher);
        self.hash_settings(&mut hasher);
        self.hash_breaths(&mut hasher);
        self.hash_kicks(&mut hasher);
        self.hash_wind(&mut hasher);
        self.hash_walk_shares(&mut hasher);
        self.hash_rhythms(&mut hasher);
        self.hash_lamps(&mut hasher);
        self.hash_mounts(&mut hasher);
        self.hash_actuators(&mut hasher);
        self.hash_tools(&mut hasher);
        self.hash_weapons(&mut hasher);
        self.hash_kits(&mut hasher);
        self.hash_limbs(&mut hasher);
        self.hash_fractures(&mut hasher);
        self.hash_splints(&mut hasher);
        self.hash_ischaemia(&mut hasher);
        self.hash_reperfusion(&mut hasher);
        self.hash_pending_downs(&mut hasher);
        self.hash_downs(&mut hasher);
        self.hash_fallen(&mut hasher);
        self.hash_bleeding(&mut hasher);
        self.hash_treatments(&mut hasher);
        self.hash_sound(&mut hasher);
        self.hash_vault(&mut hasher);
        self.hash_climb(&mut hasher);
        self.hash_swim(&mut hasher);
        self.hash_divers(&mut hasher);
        self.hash_water_entries(&mut hasher);
        self.hash_doors(&mut hasher);
        self.hash_carried(&mut hasher);
        self.lower.write_hash(&mut hasher);
        self.hash_wear(&mut hasher);
        // Last, and only while a seat button is held, so that every other world hashes as
        // before the buttons existed.
        if !self.seat_held.is_empty() {
            hasher.write_u64(HASH_MARK_SEAT_BUTTONS);
            for (id, buttons) in &self.seat_held {
                hasher.write_u64(id.0);
                hasher.write_u8(u8::from(buttons[0]) | (u8::from(buttons[1]) << 1));
            }
        }
        hasher.finish()
    }

    /// The damage of every plate that wears, by character in id order and by place, written
    /// only while any plate took anything, so a world without plate wear hashes as it did: the
    /// share lost everywhere, the hits, the energy, whether it failed, and per spot where it
    /// landed and what it took off there.
    fn hash_wear(&self, hasher: &mut StateHasher) {
        let worn: Vec<(EntityId, &WornPlates)> = self
            .wear
            .iter()
            .filter(|(_, worn)| !worn.is_empty())
            .map(|(id, worn)| (*id, worn))
            .collect();
        if worn.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_WEAR);
        hasher.write_u64(worn.len() as u64);
        for (id, plates) in worn {
            hasher.write_u64(id.0);
            for (place, record) in plates.iter() {
                hasher.write_u64(*place as u64);
                hasher.write_f64(record.uniform);
                hasher.write_u64(u64::from(record.hits));
                hasher.write_f64(record.absorbed_j);
                hasher.write_bool(record.failed);
                hasher.write_u64(record.spots.len() as u64);
                for spot in &record.spots {
                    hasher.write_f64(spot.along);
                    hasher.write_f64(spot.right);
                    hasher.write_f64(spot.front);
                    hasher.write_f64(spot.lost_m);
                }
            }
        }
    }
    /// The limbs of every character below sound, in id order, written only when there are any,
    /// so a world where nobody was wounded in a limb hashes as it did before hit zones.
    fn hash_limbs(&self, hasher: &mut StateHasher) {
        let wounded: Vec<(EntityId, [f64; 4])> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                let l = body.limbs;
                l.wounded()
                    .then_some((*id, [l.arm_left, l.arm_right, l.leg_left, l.leg_right]))
            })
            .collect();
        if wounded.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_LIMBS);
        hasher.write_u64(wounded.len() as u64);
        for (id, limbs) in wounded {
            hasher.write_u64(id.0);
            for v in limbs {
                hasher.write_f64(v);
            }
        }
    }

    /// The whole ticks each limb was without blood under a tourniquet, and which limbs are
    /// lost to that, of every character that remembers any, in id order, written only while
    /// any does, so every world where no limb ever starves hashes as it did: what a limb works
    /// at is written by `hash_limbs`, but a count that cost nothing yet is state all the same.
    fn hash_ischaemia(&self, hasher: &mut StateHasher) {
        let starved: Vec<(EntityId, [u64; 4], [bool; 4])> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                body.limbs.remembers_starvation().then_some((
                    *id,
                    body.limbs.without_blood_counts(),
                    body.limbs.lost_flags(),
                ))
            })
            .collect();
        if starved.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_ISCHAEMIA);
        hasher.write_u64(starved.len() as u64);
        for (id, ticks, lost) in starved {
            hasher.write_u64(id.0);
            for t in ticks {
                hasher.write_u64(t);
            }
            for l in lost {
                hasher.write_bool(l);
            }
        }
    }

    /// The limbs whose bone a round broke, of every character with one, in id order, written
    /// only when there are any: a world where no bone broke (none declares one) hashes as it
    /// did. A broken limb's function, 0, is written by `hash_limbs` already; the bone
    /// is its own fact, since it holds the body prone when nothing else would.
    fn hash_fractures(&self, hasher: &mut StateHasher) {
        let broken: Vec<(EntityId, [bool; 4])> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                body.limbs
                    .any_broken()
                    .then_some((*id, body.limbs.broken_flags()))
            })
            .collect();
        if broken.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_FRACTURE);
        hasher.write_u64(broken.len() as u64);
        for (id, flags) in broken {
            hasher.write_u64(id.0);
            for flag in flags {
                hasher.write_u64(u64::from(flag));
            }
        }
    }

    /// The clocks of wounds still running, in id order, written only when there are any, so a
    /// world where no wound ever started one hashes as it did: for each character the tick it
    /// will go down in, the zone of the hit and whose round it was.
    fn hash_pending_downs(&self, hasher: &mut StateHasher) {
        if self.pending_downs.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_PENDING_DOWN);
        hasher.write_u64(self.pending_downs.len() as u64);
        for (id, pending) in &self.pending_downs {
            hasher.write_u64(id.0);
            hasher.write_u64(pending.at_tick);
            hasher.write_str(&pending.zone);
            hasher.write_u64(pending.shooter.0);
            // A clock's bytes are as they were; a bleeding's slot says what counts down.
            if pending.cause == Cause::Bleed {
                hasher.write_u64(1);
            }
        }
    }

    /// What every character that bleeds has lost and at what rates, in id order, written only
    /// when anybody does, so a world where nobody bleeds hashes as it did: per character its
    /// rate and its loss, and per zone the name, the rate, the loss and whose round opened it.
    fn hash_bleeding(&self, hasher: &mut StateHasher) {
        if self.bleeds.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_BLEED);
        hasher.write_u64(self.bleeds.len() as u64);
        for (id, bleeding) in &self.bleeds {
            hasher.write_u64(id.0);
            hasher.write_u64(bleeding.rate_ul_per_min);
            hasher.write_u64(bleeding.credit);
            hasher.write_u64(bleeding.zones.len() as u64);
            for zone in &bleeding.zones {
                hasher.write_str(&zone.name);
                hasher.write_u64(zone.rate_ul_per_min());
                hasher.write_u64(zone.credit);
                hasher.write_u64(zone.shooter.map_or(0, |s| s.0));
            }
        }
    }

    /// The limbs a splint is on, of every character with one, in id order, written only when
    /// there are any: the splint decides what a broken leg carries and what the function
    /// means, which the function alone would not say.
    fn hash_splints(&self, hasher: &mut StateHasher) {
        let splinted: Vec<(EntityId, [bool; 4])> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                let flags = body.limbs.splint_flags();
                flags.iter().any(|f| *f).then_some((*id, flags))
            })
            .collect();
        if splinted.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DRESSED);
        hasher.write_u64(splinted.len() as u64);
        for (id, flags) in splinted {
            hasher.write_u64(id.0);
            for flag in flags {
                hasher.write_bool(flag);
            }
        }
    }

    /// The treatments in progress, in id order of the treater (who is treated, the zone, the
    /// kind, the tick it started and the tick it will be done), then the zones a tourniquet
    /// is on, per character in id order, written only when there is any of either, so a world
    /// where nobody treats hashes as it did: the mark on a zone decides what a later wound
    /// there does, which the rate of 0 alone would not say. An application that is not a plain
    /// tourniquet writes what makes it another one after them: whether it takes one off, the
    /// item it uses and the numbers of its effect. The zones a dressing is on are written
    /// after the tourniquets under their own mark, each with what it stops: what a
    /// tourniquet taken off gives back depends on it. An application whose item comes out of
    /// a slot with an `access_s` writes the tick it is out after all that, and only then (since
    /// 2026-12-09): a world whose slots say no `access_s` writes the bytes it always wrote.
    fn hash_treatments(&self, hasher: &mut StateHasher) {
        let tied: Vec<EntityId> = self
            .bleeds
            .iter()
            .filter(|(_, b)| b.tourniquets().next().is_some())
            .map(|(id, _)| *id)
            .collect();
        let dressed: Vec<EntityId> = self
            .bleeds
            .iter()
            .filter(|(_, b)| b.dressed_zones().next().is_some())
            .map(|(id, _)| *id)
            .collect();
        if self.treatments.is_empty() && tied.is_empty() && dressed.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_TREAT);
        hasher.write_u64(self.treatments.len() as u64);
        for (treater, t) in &self.treatments {
            hasher.write_u64(treater.0);
            hasher.write_u64(t.target.0);
            hasher.write_str(&t.zone);
            hasher.write_u64(t.data.kind as u64);
            hasher.write_u64(t.started_tick);
            hasher.write_u64(t.done_at_tick);
            if t.remove || t.data.kind != TreatKind::Tourniquet {
                hasher.write_u64(u64::from(t.remove));
                hasher.write_u64(t.item.map_or(0, |i| i.0));
                for v in [
                    t.data.stop_share,
                    t.data.function_share,
                    t.data.health_per_s,
                    t.data.blood_ml_per_s,
                    t.data.up_to,
                ] {
                    hasher.write_bool(v.is_some());
                    if let Some(v) = v {
                        hasher.write_f64(v);
                    }
                }
            }
            if t.out_at_tick != t.started_tick {
                // The access part: written only where there is one.
                hasher.write_u64(t.out_at_tick);
            }
        }
        hasher.write_u64(tied.len() as u64);
        for id in tied {
            let Some(bleeding) = self.bleeds.get(&id) else {
                continue;
            };
            hasher.write_u64(id.0);
            let zones: Vec<&str> = bleeding.tourniquets().collect();
            hasher.write_u64(zones.len() as u64);
            for zone in zones {
                hasher.write_str(zone);
            }
        }
        // Only where there is any: the bytes before are those a world without dressings
        // always wrote.
        if !dressed.is_empty() {
            hasher.write_u64(HASH_MARK_DRESSED);
            hasher.write_u64(dressed.len() as u64);
            for id in dressed {
                let Some(bleeding) = self.bleeds.get(&id) else {
                    continue;
                };
                hasher.write_u64(id.0);
                let zones: Vec<(&str, u64)> = bleeding
                    .zones
                    .iter()
                    .filter(|z| z.dressed)
                    .map(|z| (z.name.as_str(), z.dressed_ul_per_min))
                    .collect();
                hasher.write_u64(zones.len() as u64);
                for (zone, stopped) in zones {
                    hasher.write_str(zone);
                    hasher.write_u64(stopped);
                }
            }
        }
    }

    /// How far each character has gone since its last step ([`Sim::footsteps`]), in id order,
    /// written only in a world with `sound` settings, so every other world hashes as it did.
    fn hash_sound(&self, hasher: &mut StateHasher) {
        if self.world.sound.is_none() {
            return;
        }
        hasher.write_u64(HASH_MARK_SOUND);
        hasher.write_u64(self.strides.len() as u64);
        for (id, gone) in &self.strides {
            hasher.write_u64(id.0);
            hasher.write_f64(*gone);
        }
        // The flybys raised for characters, by round then listener, only while any is: a
        // world where no round passed near a character hashes as it did before them. The
        // host's ear's are nobody's and are not hashed.
        if !self.flybys.is_empty() {
            hasher.write_u64(HASH_MARK_FLYBY);
            hasher.write_u64(self.flybys.len() as u64);
            for (round, listeners) in &self.flybys {
                hasher.write_u64(*round);
                hasher.write_u64(listeners.len() as u64);
                for id in listeners {
                    hasher.write_u64(id.0);
                }
            }
        }
    }

    /// The characters on a ladder, in id order, with the whole of their climb, written only
    /// while anybody climbs: a world where nobody climbs hashes as it did.
    fn hash_climb(&self, hasher: &mut StateHasher) {
        let climbing: Vec<(EntityId, Climb)> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| body.climbing.map(|c| (*id, c)))
            .collect();
        if climbing.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_CLIMB);
        hasher.write_u64(climbing.len() as u64);
        for (id, c) in climbing {
            hasher.write_u64(id.0);
            for w in [c.from, c.to] {
                for x in w {
                    hasher.write_f64(x);
                }
            }
            hasher.write_f64(c.gone_m);
            hasher.write_u64(u64::from(c.top_ticks));
        }
    }

    /// The characters on a vault, in id order, with the whole of their path, written only
    /// while there are any: a world where nobody vaults hashes as it did before. The press
    /// itself is spent on its tick and is not hashed: it decided nothing that the vault in
    /// progress does not say.
    fn hash_vault(&self, hasher: &mut StateHasher) {
        let vaulting: Vec<(EntityId, Vault)> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| body.vaulting.map(|v| (*id, v)))
            .collect();
        if vaulting.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_VAULT);
        hasher.write_u64(vaulting.len() as u64);
        for (id, v) in vaulting {
            hasher.write_u64(id.0);
            for w in [v.from, v.to] {
                for x in w {
                    hasher.write_f64(x);
                }
            }
            for x in [
                v.along[0],
                v.along[1],
                v.length_m,
                v.takeoff_end_m,
                v.fall_start_m,
                v.peak_y,
                v.top_y,
            ] {
                hasher.write_f64(x);
            }
            hasher.write_u64(match v.kind {
                VaultKind::Over => 0,
                VaultKind::Onto => 1,
            });
            hasher.write_u64(u64::from(v.takeoff_ticks));
            hasher.write_u64(u64::from(v.ticks));
            hasher.write_u64(u64::from(v.done));
        }
    }

    /// The characters whose `character` has a `swim` block, in id order, and whether each is
    /// swimming, written only when the document has the block ([`water`] docs, *Swimming*):
    /// so every world without it hashes as it did. Whether one floats follows from where it
    /// stands, which the hash writes too, but a replay that ended with one swimming and one
    /// wading at the same place would otherwise be the same state.
    fn hash_swim(&self, hasher: &mut StateHasher) {
        if self.swimmers.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_SWIM);
        hasher.write_u64(self.swimmers.len() as u64);
        for id in self.swimmers.iter() {
            hasher.write_u64(id.0);
            hasher.write_bool(self.bodies.get(id).is_some_and(|b| b.swimming));
        }
    }

    /// The speed each character falling under the surface of deep water entered it with
    /// ([`falls`]), in id order, written only while anybody is in such a fall: what the
    /// landing will be by, and otherwise the same state as a body that fell through air.
    fn hash_water_entries(&self, hasher: &mut StateHasher) {
        if self.water_entries.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_WATER_ENTRY);
        hasher.write_u64(self.water_entries.len() as u64);
        for (id, speed_mps) in &self.water_entries {
            hasher.write_u64(id.0);
            hasher.write_f64(*speed_mps);
        }
    }

    /// The posture of every character that is not at the default, and the stance, lean and
    /// head its input asks for when that is not the default either ([`stance`] docs), written
    /// only when there is any, so a world that never bends keeps the hash it had.
    fn hash_stance(&self, hasher: &mut StateHasher) {
        let bent: Vec<Bent> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                let input = self.inputs.get(id).cloned().unwrap_or_default();
                let asked = input.stance != Stance::Stand
                    || input.stance_height != 1.0
                    || input.stance_adjust != 0
                    || input.lean != 0.0
                    || input.lean_adjust != 0
                    || input.head_yaw_deg != 0.0
                    || input.head_pitch_deg != 0.0;
                if body.posture.is_default() && !asked {
                    return None;
                }
                Some(Bent {
                    id: *id,
                    posture: body.posture,
                    input,
                })
            })
            .collect();
        if bent.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_STANCE);
        hasher.write_u64(bent.len() as u64);
        for bent in bent {
            let input = bent.input;
            hasher.write_u64(bent.id.0);
            for v in [
                bent.posture.upright,
                bent.posture.lean,
                bent.posture.head_yaw_deg,
                bent.posture.head_pitch_deg,
            ] {
                hasher.write_f64(v);
            }
            hasher.write_u64(input.stance as u64);
            for v in [
                input.stance_height,
                input.lean,
                input.head_yaw_deg,
                input.head_pitch_deg,
            ] {
                hasher.write_f64(v);
            }
            for step in [input.stance_adjust, input.lean_adjust] {
                hasher.write_u64(step as u64);
            }
        }
    }

    /// The pace of every character whose input is not at the default pace, in id order, with
    /// the step it asks for, written only when there is any ([`pace`] docs): a world where
    /// nobody changes pace keeps the hash it had.
    fn hash_pace(&self, hasher: &mut StateHasher) {
        let paced: Vec<(EntityId, &Input)> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.pace != pace::DEFAULT || i.pace_adjust != 0)
            .map(|(id, i)| (*id, i))
            .collect();
        if paced.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_PACE);
        hasher.write_u64(paced.len() as u64);
        for (id, input) in paced {
            hasher.write_u64(id.0);
            hasher.write_f64(input.pace);
            hasher.write_u64(input.pace_adjust as u64);
        }
    }

    /// The characters whose input holds `aiming`, in id order, written only when there are
    /// any: a world where nobody aims (every script before the field existed) hashes as it
    /// did before.
    fn hash_aiming(&self, hasher: &mut StateHasher) {
        let aiming: Vec<EntityId> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.aiming)
            .map(|(id, _)| *id)
            .collect();
        if aiming.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_AIMING);
        for id in &aiming {
            hasher.write_u64(id.0);
        }
    }

    /// The actions a pack declares that are on for a character, in id order with each name and
    /// value in name order, written only while any is on: a world, script or journal without
    /// them hashes as it did before they existed ([`actions`] docs).
    fn hash_actions(&self, hasher: &mut StateHasher) {
        if self.on.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_ACTIONS);
        hasher.write_u64(self.on.len() as u64);
        for (id, on) in &self.on {
            hasher.write_u64(id.0);
            hasher.write_u64(on.len() as u64);
            for (name, value) in on {
                hasher.write_str(name);
                hasher.write_f64(*value);
            }
        }
    }

    /// The settings of the launchers whose fire mode or zero an action set, and their
    /// triggers, in id order, written only where any is kept: a world that never presses them
    /// hashes as it did ([`weapon::Settings`]).
    fn hash_settings(&self, hasher: &mut StateHasher) {
        if self.settings.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_SETTINGS);
        hasher.write_u64(self.settings.len() as u64);
        for (id, settings) in &self.settings {
            hasher.write_u64(id.0);
            hasher.write_u64(u64::from(settings.mode));
            hasher.write_u64(u64::from(settings.zero));
            hasher.write_bool(settings.trigger.held_before);
            hasher.write_u64(u64::from(settings.trigger.burst_left));
        }
    }

    /// The breath held by each character and its recovery, in id order, written only while any
    /// is: a world that never holds its breath hashes as it did ([`weapon::Breath`]).
    fn hash_breaths(&self, hasher: &mut StateHasher) {
        if self.breaths.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_BREATH);
        hasher.write_u64(self.breaths.len() as u64);
        for (id, breath) in &self.breaths {
            hasher.write_u64(id.0);
            hasher.write_f64(breath.held_s);
            hasher.write_f64(breath.recover_s);
            // The steadiness a release before the limit left, only while it eases out: a
            // breath held to its end or still held hashes as it did before the pause existed.
            if breath.ease > 0.0 {
                hasher.write_u64(1);
                hasher.write_f64(breath.ease);
            }
        }
    }

    /// When each behaviour that selects its fire mode pressed `fire` last, in id order,
    /// written only while any keeps a rhythm: a world without rules hashes as it did
    /// ([`behaviour::Rhythm`]).
    fn hash_rhythms(&self, hasher: &mut StateHasher) {
        let rhythms: Vec<(EntityId, Option<u64>)> = self
            .brains
            .iter()
            .filter_map(|(id, brain)| brain.rhythm.map(|rhythm| (*id, rhythm.pressed_tick)))
            .collect();
        if rhythms.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_RHYTHM);
        hasher.write_u64(rhythms.len() as u64);
        for (id, pressed) in rhythms {
            hasher.write_u64(id.0);
            match pressed {
                Some(tick) => {
                    hasher.write_u64(1);
                    hasher.write_u64(tick);
                }
                None => hasher.write_u64(0),
            }
        }
    }

    /// How much of the run's extra sway each character still carries, in id order, written
    /// only while anybody does: a world where nobody runs hashes as it did
    /// ([`Sim::after_run`]).
    fn hash_wind(&self, hasher: &mut StateHasher) {
        if self.wind.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_WIND);
        hasher.write_u64(self.wind.len() as u64);
        for (id, wind) in &self.wind {
            hasher.write_u64(id.0);
            hasher.write_f64(*wind);
        }
    }

    /// The share of its walk each character sways by, in id order, written only while anybody
    /// has any ([`Sim::moving`]): a world whose characters say no `moving` hashes as it did.
    fn hash_walk_shares(&self, hasher: &mut StateHasher) {
        if self.walk_shares.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_WALK_SHARES);
        hasher.write_u64(self.walk_shares.len() as u64);
        for (id, share) in &self.walk_shares {
            hasher.write_u64(id.0);
            hasher.write_f64(*share);
        }
    }

    /// The kick the shots of a launcher with recoil gave each character's aim, in id order,
    /// written only while any is kicked: a world without recoil hashes as it did
    /// ([`weapon::Kick`]).
    fn hash_kicks(&self, hasher: &mut StateHasher) {
        if self.kicks.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_KICK);
        hasher.write_u64(self.kicks.len() as u64);
        for (id, kick) in &self.kicks {
            hasher.write_u64(id.0);
            hasher.write_f64(kick.up_mrad);
            hasher.write_f64(kick.side_mrad);
        }
    }

    /// The slot in the hands of each character that carries `weapons` off the document's word
    /// or with a switch under way (the slot put away and how many ticks remain, of how many),
    /// then what each slot keeps (its magazine, its settings and its trigger), in id order
    /// and by slot, written only while there is any of it: every world without a switch
    /// hashes as it did ([`weapons`] docs).
    fn hash_weapons(&self, hasher: &mut StateHasher) {
        if self.carried.is_empty()
            && self.slot_magazines.is_empty()
            && self.slot_settings.is_empty()
        {
            return;
        }
        hasher.write_u64(HASH_MARK_WEAPONS);
        hasher.write_u64(self.carried.len() as u64);
        for (id, kept) in &self.carried {
            hasher.write_u64(id.0);
            hasher.write_u64(kept.active as u64);
            match kept.switching {
                Some(s) => {
                    hasher.write_u64(s.from as u64);
                    hasher.write_u64(s.to as u64);
                    hasher.write_u64(u64::from(s.ticks_left));
                    hasher.write_u64(u64::from(s.ticks_total));
                }
                None => hasher.write_u64(u64::MAX),
            }
        }
        hasher.write_u64(self.slot_magazines.len() as u64);
        for ((id, slot), m) in &self.slot_magazines {
            hasher.write_u64(id.0);
            hasher.write_u64(u64::from(*slot));
            hasher.write_u64(u64::from(m.left));
            hasher.write_u64(m.shots);
            hasher.write_f64(m.ready_in_s);
            hasher.write_bool(m.reloading);
        }
        hasher.write_u64(self.slot_settings.len() as u64);
        for ((id, slot), settings) in &self.slot_settings {
            hasher.write_u64(id.0);
            hasher.write_u64(u64::from(*slot));
            hasher.write_u64(u64::from(settings.mode));
            hasher.write_u64(u64::from(settings.zero));
            hasher.write_bool(settings.trigger.held_before);
            hasher.write_u64(u64::from(settings.trigger.burst_left));
        }
    }

    /// The lamps the simulation switched against the document's word, in id order, written
    /// only while any is: a world where nobody switches a lamp hashes as it did.
    fn hash_lamps(&self, hasher: &mut StateHasher) {
        if self.lamps.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_LAMPS);
        hasher.write_u64(self.lamps.len() as u64);
        for (id, on) in &self.lamps {
            hasher.write_u64(id.0);
            hasher.write_bool(*on);
        }
    }

    /// The timers that were started and not stopped since ([`TimerRun`]), written only when
    /// there are any, so a world whose timers never ran (or were stopped again) hashes as it
    /// did before timers existed.
    fn hash_timers(&self, hasher: &mut StateHasher) {
        if self.timers.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_TIMERS);
        hasher.write_u64(self.timers.len() as u64);
        for (id, run) in &self.timers {
            hasher.write_str(id);
            match run {
                TimerRun::Running { ends_tick } => {
                    hasher.write_u64(0);
                    hasher.write_u64(*ends_tick);
                }
                TimerRun::Elapsed => hasher.write_u64(1),
            }
        }
    }

    /// The combat part of [`Sim::state_hash`], written only when there is any, so a world
    /// without it hashes as before.
    fn hash_combat(&self, hasher: &mut StateHasher) {
        // The entities with health are listed when the world is taken over: the same
        // entities in the same (id) order as a search of the world for its `health`
        // components would give, without walking it.
        let healths: Vec<(EntityId, f64)> = self
            .healths
            .iter()
            .filter_map(|id| {
                let health = self.world.entity(*id)?.health()?;
                Some((*id, health.current))
            })
            .collect();
        let aims: Vec<(EntityId, &Input)> = self
            .inputs
            .iter()
            .filter(|(_, i)| i.fire || i.pitch_deg != 0.0)
            .map(|(id, i)| (*id, i))
            .collect();
        let any = !self.projectiles.is_empty()
            || !self.part_states.is_empty()
            || !self.loose.is_empty()
            || !self.magazines.is_empty()
            || !healths.is_empty()
            || !self.brains.is_empty()
            || !aims.is_empty()
            || !self.taken_over.is_empty()
            || !self.sounds.is_empty()
            || !self.walks.is_empty()
            || !self.steers.is_empty()
            || self.next_projectile != 1;
        if !any {
            return;
        }
        hasher.write_u64(HASH_MARK_COMBAT);
        hasher.write_u64(self.next_projectile);
        hasher.write_u64(self.projectiles.len() as u64);
        for p in &self.projectiles {
            hasher.write_u64(p.id);
            hasher.write_u64(p.shooter.0);
            for v in p.position.iter().chain(&p.velocity) {
                hasher.write_f64(*v);
            }
            for v in [
                p.age_s,
                p.mass_kg,
                p.ballistic_coefficient,
                p.damage_per_joule,
                p.max_flight_s,
            ] {
                hasher.write_f64(v);
            }
        }
        hasher.write_u64(self.magazines.len() as u64);
        for (id, m) in &self.magazines {
            hasher.write_u64(id.0);
            hasher.write_u64(u64::from(m.left));
            hasher.write_u64(m.shots);
            hasher.write_f64(m.ready_in_s);
            hasher.write_bool(m.reloading);
        }
        // The ammunition the launchers name, under their own mark and only where any does:
        // the next round of each magazine whose launcher names ammunition, and the round of
        // each projectile that was named one. A world without ammunition hashes as before.
        let named: Vec<(EntityId, Option<&str>)> = self
            .magazines
            .keys()
            .copied()
            .chain(self.slotted.iter().copied())
            .filter_map(|id| {
                let launcher = self.launcher_of(id)?;
                launcher.names_ammo().then(|| (id, self.next_round(id)))
            })
            .collect();
        let rounds: Vec<(u64, Option<&str>)> = self
            .projectiles
            .iter()
            .filter(|p| p.round.is_some())
            .map(|p| (p.id, p.round.as_deref()))
            .collect();
        if !named.is_empty() || !rounds.is_empty() {
            hasher.write_u64(HASH_MARK_AMMO);
            hasher.write_u64(named.len() as u64);
            for (id, round) in named {
                hasher.write_u64(id.0);
                write_opt_str(hasher, round);
            }
            hasher.write_u64(rounds.len() as u64);
            for (id, round) in rounds {
                hasher.write_u64(id);
                write_opt_str(hasher, round);
            }
        }
        // The held parts of the launchers that declare any, by role in order, under their
        // own mark; and the loose parts' bodies under theirs. A world without either writes
        // nothing more, and hashes as it always did.
        if !self.part_states.is_empty() {
            hasher.write_u64(HASH_MARK_HELD_PARTS);
            hasher.write_u64(self.part_states.len() as u64);
            for (id, states) in &self.part_states {
                hasher.write_u64(id.0);
                hasher.write_u64(states.len() as u64);
                for (role, state) in states {
                    hasher.write_u64(*role as u64);
                    hasher.write_str(state);
                }
            }
        }
        if !self.switch_parts.is_empty() {
            hasher.write_u64(HASH_MARK_SWITCH_PARTS);
            hasher.write_u64(self.switch_parts.len() as u64);
            for (id, (parts, nodes)) in &self.switch_parts {
                hasher.write_u64(id.0);
                hasher.write_u64(parts.len() as u64);
                for part in parts {
                    hasher.write_str(&part.node);
                    hasher.write_bool(part.clip.is_some());
                    if let Some(clip) = &part.clip {
                        hasher.write_str(clip);
                    }
                }
                hasher.write_u64(nodes.len() as u64);
                for node in nodes {
                    hasher.write_str(node);
                }
            }
        }
        if !self.loose.is_empty() {
            self.loose.write_state(hasher);
        }
        hasher.write_u64(healths.len() as u64);
        for (id, current) in healths {
            hasher.write_u64(id.0);
            hasher.write_f64(current);
        }
        hasher.write_u64(self.brains.len() as u64);
        for (id, b) in &self.brains {
            hasher.write_u64(id.0);
            hasher.write_str(b.state.name());
            match b.state {
                BrainState::Alert { target, wait_s } => {
                    hasher.write_u64(target.0);
                    hasher.write_f64(wait_s);
                }
                BrainState::Engage { target } => hasher.write_u64(target.0),
                BrainState::Search { point, left_s } => {
                    for v in point {
                        hasher.write_f64(v);
                    }
                    hasher.write_f64(left_s);
                }
                BrainState::Idle | BrainState::Patrol | BrainState::Guard | BrainState::Return => {}
            }
            hasher.write_u64(b.waypoint as u64);
            for v in b.post {
                hasher.write_f64(v);
            }
            hasher.write_f64(b.post_yaw_deg);
            match b.last_seen {
                Some(p) => {
                    hasher.write_bool(true);
                    for v in p {
                        hasher.write_f64(v);
                    }
                }
                None => hasher.write_bool(false),
            }
        }
        hasher.write_u64(aims.len() as u64);
        for (id, i) in aims {
            hasher.write_u64(id.0);
            hasher.write_f64(i.pitch_deg);
            hasher.write_bool(i.fire);
        }
        hasher.write_u64(self.taken_over.len() as u64);
        for id in &self.taken_over {
            hasher.write_u64(id.0);
        }
        hasher.write_u64(self.sounds.len() as u64);
        for (id, _, p) in &self.sounds {
            hasher.write_u64(id.0);
            for v in p {
                hasher.write_f64(*v);
            }
        }
        // Whose sound it was, under their own mark and only for a listener that decides by it
        // ([`Sim::listens_for_a_source`]): two such states that heard another source act
        // apart, so they hash apart. Every other world hashes as it did.
        let from: Vec<(EntityId, EntityId, [f64; 3])> = self
            .sounds
            .iter()
            .filter(|(who, _, _)| self.listens_for_a_source(*who))
            .map(|(who, source, p)| (*who, *source, *p))
            .collect();
        if !from.is_empty() {
            hasher.write_u64(HASH_MARK_HEARD_FROM);
            hasher.write_u64(from.len() as u64);
            for (who, source, p) in from {
                hasher.write_u64(who.0);
                hasher.write_u64(source.0);
                for v in p {
                    hasher.write_f64(v);
                }
            }
        }
        // The routes of corners, under their own mark and only when there are any, so every
        // world without them hashes as it did.
        if !self.walks.is_empty() {
            hasher.write_u64(HASH_MARK_WALK);
            hasher.write_u64(self.walks.len() as u64);
        }
        for (id, walk) in &self.walks {
            hasher.write_u64(id.0);
            hasher.write_u64(walk.route.len() as u64);
            for point in &walk.route {
                hasher.write_f64(point[0]);
                hasher.write_f64(point[1]);
            }
            hasher.write_u64(walk.stretches.len() as u64);
            for stretch in &walk.stretches {
                hasher.write_u64(stretch.to as u64);
                match &stretch.blocked {
                    Some(reason) => {
                        hasher.write_u64(u64::MAX);
                        hasher.write_str(reason);
                    }
                    None => hasher.write_u64(stretch.corners.len() as u64),
                }
                for corner in &stretch.corners {
                    hasher.write_f64(corner[0]);
                    hasher.write_f64(corner[1]);
                }
            }
            hasher.write_u64(walk.next as u64);
            hasher.write_u64(walk.corner as u64);
            crate::held_back::write_chain(hasher, &walk.chain);
        }
        // The links on routes, and the crossings in progress, under their own mark and only
        // for a world where a route has any: every other world hashes as it did.
        let linked = self.walks.iter().any(|(_, walk)| {
            walk.crossing.is_some() || walk.stretches.iter().any(|s| !s.kinds.is_empty())
        });
        if linked {
            hasher.write_u64(HASH_MARK_LINKS);
            hasher.write_u64(self.walks.len() as u64);
            for (id, walk) in &self.walks {
                hasher.write_u64(id.0);
                hasher.write_u64(walk.stretches.len() as u64);
                for stretch in &walk.stretches {
                    hasher.write_u64(stretch.kinds.len() as u64);
                    for link in &stretch.kinds {
                        match link {
                            Some(link) => {
                                hasher.write_u64(u64::from(link.kind.index()));
                                for v in link.landing {
                                    hasher.write_f64(v);
                                }
                            }
                            None => hasher.write_u64(u64::MAX),
                        }
                    }
                }
                match walk.crossing {
                    Some(c) => {
                        hasher.write_u64(c.corner as u64);
                        hasher.write_u64(c.since);
                    }
                    None => hasher.write_u64(u64::MAX),
                }
            }
        }
        // Written only for rounds a surface turned: a world without materials hashes as before.
        let turned: Vec<(u64, u32)> = self
            .projectiles
            .iter()
            .filter(|p| p.turns > 0)
            .map(|p| (p.id, p.turns))
            .collect();
        if !turned.is_empty() {
            hasher.write_u64(HASH_MARK_TURNS);
            for (id, turns) in turned {
                hasher.write_u64(id);
                hasher.write_u32(turns);
            }
        }
        // Written only for rounds that have been through tissue: a world without hit zones
        // hashes as before.
        let in_tissue: Vec<(u64, f64)> = self
            .projectiles
            .iter()
            .filter_map(|p| {
                let left = p.tissue_left_m?;
                (left.is_finite() && Some(left) != p.tissue_depth_m).then_some((p.id, left))
            })
            .collect();
        if !in_tissue.is_empty() {
            hasher.write_u64(HASH_MARK_TISSUE);
            for (id, left) in in_tissue {
                hasher.write_u64(id);
                hasher.write_f64(left);
            }
        }
        // Written only for rounds that broke up in a body: a world without fragmentation
        // hashes as before.
        let broken: Vec<u64> = self
            .projectiles
            .iter()
            .filter(|p| p.fragmented)
            .map(|p| p.id)
            .collect();
        if !broken.is_empty() {
            hasher.write_u64(HASH_MARK_BROKEN);
            for id in broken {
                hasher.write_u64(id);
            }
        }
        // The ways towards what moves, under their own mark and only when there are any.
        if !self.steers.is_empty() {
            hasher.write_u64(HASH_MARK_STEER);
            hasher.write_u64(self.steers.len() as u64);
        }
        for (id, steer) in &self.steers {
            hasher.write_u64(id.0);
            for v in steer.goal {
                hasher.write_f64(v);
            }
            hasher.write_u64(steer.corners.len() as u64);
            for corner in &steer.corners {
                hasher.write_f64(corner[0]);
                hasher.write_f64(corner[1]);
            }
            match &steer.blocked {
                Some(reason) => {
                    hasher.write_u64(u64::MAX);
                    hasher.write_str(reason);
                }
                None => hasher.write_u64(steer.next as u64),
            }
        }
        for (id, steer) in &self.steers {
            if !steer.chain.is_empty() {
                hasher.write_u64(id.0);
                crate::held_back::write_chain(hasher, &steer.chain);
            }
        }
        // Who is held back by what the mesh does not know, under its own mark and only while
        // anybody is.
        self.write_held_back(hasher);
        // The links on ways and the crossings in progress, as for routes.
        let linked = self
            .steers
            .iter()
            .any(|(_, steer)| steer.crossing.is_some() || !steer.kinds.is_empty());
        if linked {
            hasher.write_u64(HASH_MARK_LINKS);
            hasher.write_u64(self.steers.len() as u64);
            for (id, steer) in &self.steers {
                hasher.write_u64(id.0);
                hasher.write_u64(steer.kinds.len() as u64);
                for link in &steer.kinds {
                    match link {
                        Some(link) => {
                            hasher.write_u64(u64::from(link.kind.index()));
                            for v in link.landing {
                                hasher.write_f64(v);
                            }
                        }
                        None => hasher.write_u64(u64::MAX),
                    }
                }
                match steer.crossing {
                    Some(c) => {
                        hasher.write_u64(c.corner as u64);
                        hasher.write_u64(c.since);
                    }
                    None => hasher.write_u64(u64::MAX),
                }
            }
        }
        // What the behaviours know and feel, under their own mark and only where any does: a
        // world whose behaviours set no skill number hashes as it did.
        let minds: Vec<(EntityId, &Ai)> = self
            .brains
            .iter()
            .filter_map(|(id, b)| b.ai.as_ref().map(|ai| (*id, ai)))
            .collect();
        if !minds.is_empty() {
            hasher.write_u64(ai::HASH_MARK_AI);
            hasher.write_u64(minds.len() as u64);
            for (id, mind) in minds {
                hasher.write_u64(id.0);
                mind.write_hash(hasher);
            }
        }
        // What the teams do and were told, under their own mark and only where a team has a
        // member that acts: a world without teams hashes as it did.
        if !self.teams.is_empty() {
            hasher.write_u64(teams::HASH_MARK_TEAMS);
            hasher.write_u64(self.teams.len() as u64);
            for (id, mind) in &self.teams {
                hasher.write_u64(id.0);
                mind.write_hash(hasher, &self.brains);
            }
        }
        // What the workers do, and the tasks used up or stalled, under their own mark and
        // only while some exists: a world without workers hashes as it did.
        if !(self.task_minds.is_empty()
            && self.tasks_done.is_empty()
            && self.tasks_stalled.is_empty())
        {
            hasher.write_u64(tasks::HASH_MARK_TASKS);
            hasher.write_u64(self.task_minds.len() as u64);
            for (id, held) in &self.task_minds {
                hasher.write_u64(id.0);
                held.write_hash(hasher);
            }
            hasher.write_u64(self.tasks_done.len() as u64);
            for (id, task) in &self.tasks_done {
                hasher.write_u64(id.0);
                hasher.write_str(&task.kind);
            }
            hasher.write_u64(self.tasks_stalled.len() as u64);
            for (id, until) in &self.tasks_stalled {
                hasher.write_u64(id.0);
                hasher.write_u64(*until);
            }
        }
        // What the patrols remember, under their own mark and only where a patrol heard a
        // shot, paused or searched: every other world hashes as it did.
        let patrols: Vec<(EntityId, &Patrol)> = self
            .brains
            .iter()
            .filter_map(|(id, b)| b.ai.as_ref().map(|ai| (*id, &ai.patrol)))
            .filter(|(_, p)| !p.is_empty())
            .collect();
        if !patrols.is_empty() {
            hasher.write_u64(patrol::HASH_MARK_PATROL);
            hasher.write_u64(patrols.len() as u64);
            for (id, p) in patrols {
                hasher.write_u64(id.0);
                p.write_hash(hasher);
            }
        }
        // The voices of their side the behaviours remember, under their own mark and only
        // while any does: a world where nobody hears one hashes as it did.
        let voices: Vec<(EntityId, &ai::VoiceHeard)> = self
            .brains
            .iter()
            .filter_map(|(id, b)| b.voice.as_ref().map(|v| (*id, v)))
            .collect();
        if !voices.is_empty() {
            hasher.write_u64(ai::HASH_MARK_VOICE);
            hasher.write_u64(voices.len() as u64);
            for (id, v) in voices {
                hasher.write_u64(id.0);
                hasher.write_u64(v.who.0);
                for x in v.point {
                    hasher.write_f64(x);
                }
                hasher.write_u64(v.tick);
            }
        }
        // Where the behaviours on a pack's graph are in it, under their own mark and only
        // where any is: the state of one on the engine's own is the doing, which the brain's
        // state already says above, so a world without a pack's graph hashes as it did.
        let packed: Vec<(EntityId, &behaviour::GraphRun)> = self
            .brains
            .iter()
            .filter_map(|(id, b)| (!b.graph.own).then_some((*id, &b.graph)))
            .collect();
        if !packed.is_empty() {
            hasher.write_u64(behaviour::HASH_MARK_GRAPHS);
            hasher.write_u64(packed.len() as u64);
            for (id, run) in packed {
                hasher.write_u64(id.0);
                run.instance.write_hash(hasher);
            }
        }
    }
}

/// Gathers what the simulation keeps of `entity` of `world`, the world taken over, from what
/// it kept of the entity before (`kept`: its body, input, magazine and brain; the entity as it
/// was is in `old`): the lists in id order (the characters, the things a looker sees, the
/// entities with health or a team, ...), a character's body and input, a launcher's
/// magazine, a behaviour's brain, and the list of the rigid bodies. Called for the entities of
/// `world` in id order, or for
/// the entities a change touched in id order; the lists come out the same.
#[allow(clippy::too_many_arguments)]
fn gather(
    bodies: &mut BTreeMap<EntityId, Body>,
    inputs: &mut BTreeMap<EntityId, Input>,
    magazines: &mut BTreeMap<EntityId, Magazine>,
    brains: &mut BTreeMap<EntityId, Brain>,
    characters: &mut Derived<Vec<EntityId>>,
    things: &mut Derived<Vec<EntityId>>,
    slotted: &mut Derived<Vec<EntityId>>,
    armed: &mut Derived<Vec<EntityId>>,
    swimmers: &mut Derived<Vec<EntityId>>,
    rigids: &mut Derived<Vec<EntityId>>,
    healths: &mut Derived<Vec<EntityId>>,
    team_entities: &mut Derived<Vec<EntityId>>,
    workers: &mut Derived<Vec<EntityId>>,
    task_entities: &mut Derived<Vec<EntityId>>,
    watch: &mut Derived<events::Watch>,
    old: &World,
    entity: &Entity,
    kept: (Option<Body>, Option<Input>, Option<Magazine>, Option<Brain>),
    graphs: &behaviour::Graphs,
) {
    let (body, input, magazine, brain) = kept;
    if let Some(character) = entity.character() {
        insert_sorted(characters.own(), entity.id);
        bodies.insert(entity.id, body.unwrap_or_default());
        if let Some(input) = input {
            inputs.insert(entity.id, input);
        }
        if entity.weapons().is_some() {
            insert_sorted(slotted.own(), entity.id);
        }
        if character.swim.is_some() {
            insert_sorted(swimmers.own(), entity.id);
        }
    }
    if perception::thing_kind(entity).is_some() {
        insert_sorted(things.own(), entity.id);
    }
    if entity.model().is_some()
        && (entity.launcher().is_some()
            || entity.weapons().is_some()
            || entity.character().is_some())
    {
        insert_sorted(armed.own(), entity.id);
    }
    if entity.body().is_some() {
        insert_sorted(rigids.own(), entity.id);
    }
    if entity.health().is_some() {
        insert_sorted(healths.own(), entity.id);
    }
    if entity.team().is_some() {
        insert_sorted(team_entities.own(), entity.id);
    }
    if entity.worker().is_some() && entity.character().is_some() {
        insert_sorted(workers.own(), entity.id);
    }
    if entity.task().is_some() {
        insert_sorted(task_entities.own(), entity.id);
    }
    if entity.zone().is_some() {
        insert_sorted(&mut watch.own().zones, entity.id);
    }
    if entity.interactable().is_some() || events::may_interact_implicitly(entity) {
        insert_sorted(&mut watch.own().interactables, entity.id);
    }
    // A weapon item is no launcher of its own: the character that holds it fires it.
    if let Some(launcher) = entity.launcher().filter(|_| entity.item().is_none()) {
        let mut magazine = magazine.unwrap_or_else(|| Magazine::full(launcher));
        magazine.left = magazine.left.min(launcher.magazine);
        magazines.insert(entity.id, magazine);
    }
    if let (Some(behaviour), Some(_)) = (entity.behaviour(), entity.character()) {
        let mut brain = brain.unwrap_or_else(|| Brain::new(entity, behaviour, graphs));
        let old_route = old
            .entity(entity.id)
            .and_then(Entity::behaviour)
            .map(|b| b.route.as_slice());
        if old_route.is_some_and(|r| r != behaviour.route.as_slice()) {
            // A new route starts at its first point.
            brain.waypoint = 0;
        }
        brain.adapt(behaviour, graphs);
        brains.insert(entity.id, brain);
    }
}

/// An entity that may be a solid the physics had no room for: refused for want of room
/// (`tried`), or never tried after that one. It is tried again at the next take-over, in id
/// order with the entities the change touched ([`Sim::make_statics`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Waiting {
    /// The entity.
    id: EntityId,
    /// Whether its collider was refused for want of room (then that was said once).
    tried: bool,
}

/// Whether the sorted list of waiting entities holds `id` as one whose collider was refused.
/// An optional text in the state hash: a count (0 for none) and its bytes.
fn write_opt_str(hasher: &mut StateHasher, text: Option<&str>) {
    match text {
        Some(text) => {
            hasher.write_u64(text.len() as u64);
            hasher.write_str(text);
        }
        None => hasher.write_u64(0),
    }
}

fn waited_tried(list: &[Waiting], id: EntityId) -> bool {
    list.binary_search_by(|waiting| waiting.id.cmp(&id))
        .is_ok_and(|at| list.get(at).is_some_and(|waiting| waiting.tried))
}

/// What waits after a take-over that refused the first of `rest`: the entities of `rest`
/// (in id order; its first was refused for want of room now, so it is one that was tried)
/// joined with what waited before, each keeping its own flag. Both are in id order, so one
/// pass joins them.
fn waiting_from(waited: &[Waiting], rest: &[EntityId]) -> Vec<Waiting> {
    let mut out = Vec::with_capacity(waited.len().saturating_add(rest.len()));
    let mut before = waited.iter().copied().peekable();
    for (n, &id) in rest.iter().enumerate() {
        while before.peek().is_some_and(|waiting| waiting.id < id) {
            if let Some(waiting) = before.next() {
                out.push(waiting);
            }
        }
        let tried = n == 0
            || before
                .peek()
                .is_some_and(|waiting| waiting.id == id && waiting.tried);
        if before.peek().is_some_and(|waiting| waiting.id == id) {
            before.next();
        }
        out.push(Waiting { id, tried });
    }
    out.extend(before);
    out
}

/// Two lists of ids in id order, each without a double, as one list in id order without
/// doubles.
fn merged_ids(mut a: Vec<EntityId>, mut b: Vec<EntityId>) -> Vec<EntityId> {
    a.append(&mut b);
    a.sort_unstable();
    a.dedup();
    a
}

/// Where the launcher that acts for a character keeps its state while the world plays: the
/// entity's own launcher, or a slot of the `weapons` it carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keeping {
    /// The entity's own `launcher`.
    Own,
    /// The slot (by index) of the `weapons` the character carries.
    Slot(usize),
    /// The weapon item a character with weapon slots holds ([`kit`] docs).
    Item(EntityId),
}

/// The launcher that acts for the entity `id` of `world` ([`Sim::launcher_of`]): the one of
/// the slot the simulation has in the character's hands (`hands`: `None` is the document's
/// `active`), else the entity's own.
fn launcher_in(world: &World, hands: Option<usize>, id: EntityId) -> Option<&Launcher> {
    launcher_of_entity(world, world.entity(id)?, hands)
}

/// [`launcher_in`] for the entity itself, of the world taken over ([`Sim::keep_held`]): the
/// launcher of the slot `hands` of the `weapons` it carries (`None`: its `active`), else its
/// own; `None` when it has neither.
fn launcher_of_entity<'a>(
    world: &'a World,
    entity: &'a Entity,
    hands: Option<usize>,
) -> Option<&'a Launcher> {
    if let Some(weapons) = entity.weapons() {
        return weapons
            .slots
            .get(hands.unwrap_or(weapons.active))
            .map(|slot| &slot.launcher);
    }
    if kit::is_kit(entity) {
        return world
            .entity(kit::held_weapon(world, entity)?)
            .and_then(Entity::launcher);
    }
    entity.launcher()
}

/// Where the launcher that acts for the entity keeps its state ([`Keeping`]): the slot
/// `hands` of the `weapons` it carries (`None`: its `active`), else its own launcher; `None`
/// when nothing acts for it.
fn keeping_of(world: &World, entity: &Entity, hands: Option<usize>) -> Option<Keeping> {
    if let Some(weapons) = entity.weapons() {
        return Some(Keeping::Slot(hands.unwrap_or(weapons.active)));
    }
    if kit::is_kit(entity) {
        return kit::held_weapon(world, entity).map(Keeping::Item);
    }
    entity.launcher().is_some().then_some(Keeping::Own)
}

/// A character that is not at the default posture, or whose input asks for another: what
/// [`Sim::hash_stance`] writes.
struct Bent {
    id: EntityId,
    posture: Posture,
    input: Input,
}

/// Puts `id` in the list of ids in id order, once.
/// The vehicle component as the simulation hands it over to the physics ([`VehicleSpec`]):
/// degrees become radians.
fn vehicle_spec(vehicle: &gamecraft_world::Vehicle) -> VehicleSpec {
    VehicleSpec {
        wheels: vehicle
            .wheels
            .iter()
            .map(|wheel| WheelSpec {
                position: wheel.position,
                radius: wheel.radius_m,
                rest_length: wheel.suspension_m,
                stiffness: wheel.stiffness,
                damping: wheel.damping,
                friction_slip: wheel.friction_slip,
                drive: wheel.drive,
                steer: wheel.steer,
                spring_n_per_m: wheel.spring_n_per_m,
                bump_n_s_per_m: wheel.bump_n_s_per_m,
                rebound_n_s_per_m: wheel.rebound_n_s_per_m,
                travel_m: wheel.travel_m,
                bump_stop_m: wheel.bump_stop_m,
                wheel_mass_kg: wheel.wheel_mass_kg,
                tyre_pressure_kpa: wheel.tyre_pressure_kpa,
                tyre_width_m: wheel.tyre_width_m,
                tyre_sidewall_m: wheel.tyre_sidewall_m,
                tyre_damping_n_s_per_m: wheel.tyre_damping_n_s_per_m,
                peak_friction: wheel.peak_friction,
                load_sensitivity: wheel.load_sensitivity,
                reference_load_n: wheel.reference_load_n,
                cornering_stiffness_n_per_rad: wheel.cornering_stiffness_n_per_rad,
                slip_stiffness: wheel.slip_stiffness,
                relaxation_length_m: wheel.relaxation_length_m,
                lateral_shape: wheel.lateral_shape,
                lateral_curvature: wheel.lateral_curvature,
                longitudinal_shape: wheel.longitudinal_shape,
                longitudinal_curvature: wheel.longitudinal_curvature,
                pneumatic_trail_m: wheel.pneumatic_trail_m,
            })
            .collect(),
        substeps: vehicle.wheel_substeps,
        anti_roll: vehicle
            .anti_roll
            .iter()
            .map(|bar| AntiRollSpec {
                wheels: bar.wheels,
                n_per_m: bar.n_per_m,
            })
            .collect(),
        max_steer: deg_to_rad(vehicle.max_steer_deg),
        engine_force_n: vehicle.engine_force_n,
        brake_force_n: vehicle.brake_force_n,
        rolling_resistance: vehicle.rolling_resistance,
        drag: vehicle.drag,
        drivetrain: vehicle.drivetrain.as_ref().map(|given| DrivetrainSpec {
            // The axles as resolved over the wheels: the block's own, or its driven wheels
            // grouped by their place along the vehicle. The document was validated, so the
            // grouping cannot fail here; an empty list is refused by the model's fence.
            axles: given.axles_over(&vehicle.wheels).unwrap_or_default(),
            given: given.clone(),
        }),
        brakes: vehicle.brakes.clone(),
        steering: vehicle.steering,
        zones: vehicle
            .zones
            .iter()
            .map(|zone| {
                crate::vehicle_damage::ZoneCard::of(
                    zone,
                    zone.wheel.and_then(|index| vehicle.wheels.get(index)),
                )
            })
            .collect(),
        tracks: vehicle.tracks.clone(),
    }
}

/// The joint component as the simulation hands it over to the physics ([`JointSpec`]):
/// degrees become radians.
fn joint_spec(joint: &gamecraft_world::Joint) -> JointSpec {
    use gamecraft_world::{JointKind, JointMotor};
    let limits = |limits: Option<[f64; 2]>| {
        limits.map(|[least, most]| [deg_to_rad(least), deg_to_rad(most)])
    };
    let motor = |motor: &JointMotor| Drive {
        target_radps: deg_to_rad(motor.target_dps),
        max_torque_nm: motor.max_torque_nm,
    };
    let link = match &joint.kind {
        JointKind::Fixed(_) => Link::Fixed,
        JointKind::Revolute(revolute) => Link::Revolute {
            axis: revolute.axis,
            limits: limits(revolute.limits_deg),
            motor: revolute.motor.as_ref().map(motor),
            actuator: revolute
                .actuator
                .map(|actuator| Actuator::rotary(actuator.max_torque_nm)),
        },
        JointKind::Prismatic(prismatic) => Link::Prismatic {
            axis: prismatic.axis,
            limits: prismatic.limits_m,
            actuator: prismatic
                .actuator
                .map(|actuator| Actuator::linear(actuator.max_force_n)),
        },
        JointKind::Spherical(spherical) => Link::Spherical {
            axis: spherical.axis.unwrap_or([0.0, 1.0, 0.0]),
            cone: spherical.cone_deg.map(deg_to_rad),
        },
        JointKind::Distance(distance) => Link::Distance {
            limits: [distance.min_m.unwrap_or(0.0), distance.max_m],
        },
    };
    JointSpec {
        link,
        anchor: joint.anchor,
        other_anchor: joint.other_anchor,
    }
}

/// Whether two joints of one entity measure from the same pose: the same kind, axis, other
/// and anchors (what sets the frames), whatever their limits, cone or motor.
fn same_joint(
    before: Option<&gamecraft_world::Joint>,
    now: Option<&gamecraft_world::Joint>,
) -> bool {
    use gamecraft_world::JointKind;
    let (Some(before), Some(now)) = (before, now) else {
        return false;
    };
    if before.other != now.other
        || before.anchor != now.anchor
        || before.other_anchor != now.other_anchor
    {
        return false;
    }
    let same_axis = |a: [f64; 3], b: [f64; 3]| a == b;
    match (&before.kind, &now.kind) {
        (JointKind::Fixed(_), JointKind::Fixed(_))
        | (JointKind::Distance(_), JointKind::Distance(_)) => true,
        (JointKind::Revolute(a), JointKind::Revolute(b)) => same_axis(a.axis, b.axis),
        (JointKind::Prismatic(a), JointKind::Prismatic(b)) => same_axis(a.axis, b.axis),
        (JointKind::Spherical(a), JointKind::Spherical(b)) => {
            // The frame's z is the cone's middle only when there is a cone.
            a.cone_deg.is_some() == b.cone_deg.is_some() && a.axis == b.axis
        }
        _ => false,
    }
}

fn insert_sorted(list: &mut Vec<EntityId>, id: EntityId) {
    let at = list.partition_point(|&there| there < id);
    if list.get(at) != Some(&id) {
        list.insert(at, id);
    }
}

/// The bodies a character's walk takes no notice of by the collision layers
/// ([`collisions_pass_over`]): the rigid bodies the layers keep from it. They are no
/// obstacles for its circle: it neither stops at them nor pushes them, and the physics gives
/// its capsule no pair with them either. Only bodies that are among the solids; in id order.
/// The loose items every character passes over are not among them: those are taken out of
/// the solids once around a whole pass ([`Sim::take_out_loose`]), never once a character, or
/// a world of many characters and many dropped items would make and unmake every item's
/// solid for every character.
fn walked_through(
    world: &World,
    layers: &LayerTable,
    rigids: &[EntityId],
    solids: &solid::Solids,
    character: EntityId,
) -> Vec<EntityId> {
    if world.entity(character).is_none() {
        return Vec::new();
    }
    rigids
        .iter()
        .copied()
        .filter(|id| {
            solids.is_moving(*id)
                && world
                    .entity(*id)
                    .is_some_and(|entity| !loose_item_passed_over(world, entity))
                && collisions_pass_over(world, layers, character, *id)
        })
        .collect()
}

/// The loose items every character passes over, whatever the layers
/// ([`loose_item_passed_over`]): among the solids, in id order.
fn loose_passed_over(world: &World, rigids: &[EntityId], solids: &solid::Solids) -> Vec<EntityId> {
    rigids
        .iter()
        .copied()
        .filter(|id| {
            solids.is_moving(*id)
                && world
                    .entity(*id)
                    .is_some_and(|entity| loose_item_passed_over(world, entity))
        })
        .collect()
}

/// Whether the sorted list of ids holds `id`.
fn sorted_has(list: &[EntityId], id: EntityId) -> bool {
    list.binary_search(&id).is_ok()
}

/// The sentence of a command that names an entity without a launcher.
fn no_launcher(entity: EntityId) -> String {
    format!("entity {entity} has no launcher component; add one with component.add")
}

/// The states a part holds, as a sentence for the nearest valid value: the declared ones,
/// and for the cover and the bolt the rest pose's.
fn known_states(states: &BTreeMap<String, Option<String>>, role: PartRole) -> String {
    let mut known: Vec<&str> = states.keys().map(String::as_str).collect();
    match role {
        PartRole::Cover => known.push(Part::CLOSED),
        PartRole::Bolt => known.push(Part::HOME),
        PartRole::Selector => {}
    }
    known.sort_unstable();
    known.dedup();
    known.join(", ")
}

/// Whether a body's pose is a finite place within the world's coordinate limit.
fn in_the_world(pose: &Pose) -> bool {
    pose.is_finite() && pose.position.iter().all(|v| v.abs() <= MAX_COORDINATE_M)
}

/// The angles of a body's unit quaternion `(x, y, z, w)` as they are written into its
/// entity: yaw in 0 to 360, pitch and roll in their ranges, with solver noise
/// ([`ANGLE_NOISE_DEG`]) read as no tilt.
fn read_angles(q: [f64; 4]) -> Orientation {
    let [x, y, z, w] = q;
    let angles = Orientation::of_quaternion(DQuat::from_xyzw(x, y, z, w));
    Orientation {
        yaw_deg: angles.yaw_deg,
        pitch_deg: if angles.pitch_deg.abs() < ANGLE_NOISE_DEG {
            0.0
        } else {
            angles.pitch_deg
        },
        roll_deg: if angles.roll_deg.abs() < ANGLE_NOISE_DEG {
            0.0
        } else {
            angles.roll_deg
        },
    }
}

/// Degrees per second as radians per second, axis by axis.
fn radians_per_second(dps: [f64; 3]) -> [f64; 3] {
    dps.map(deg_to_rad)
}

/// Radians per second as degrees per second, axis by axis.
fn degrees_per_second(radians: [f64; 3]) -> [f64; 3] {
    radians.map(rad_to_deg)
}

/// Whether `target` is a door of `world`: the entity has a `door` component.
fn is_door(world: &World, target: EntityId) -> bool {
    world.entity(target).is_some_and(|e| e.door().is_some())
}

/// The vertices and triangles of one wall collider.
type WallMesh = (Vec<[f64; 3]>, Vec<[u32; 3]>);

/// The indices of a mesh, three by three, as triangles; a rest of one or two is left out.
fn triangles_of(indices: &[u32]) -> Vec<[u32; 3]> {
    indices.as_chunks::<3>().0.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;
    use gamecraft_world::{Body, Component, EntityDraft, Shape, Terrain, TerrainSource};

    /// A flat world with a wall and one cube of a body standing on the ground.
    fn with_cube() -> (Sim, EntityId) {
        let mut world = World::new("cube", 7);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let cube = world
            .add_entity(EntityDraft {
                name: "Cube".into(),
                position: [0.0, 0.0, 0.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.0; 3],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(5.0)),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let wall = world
            .add_entity(EntityDraft {
                name: "Wall".into(),
                position: [5.0, 0.0, 0.0],
                components: vec![Component::Shape(Shape {
                    kind: gamecraft_world::ShapeKind::Box,
                    size: [1.0, 2.0, 4.0],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let _ = wall;
        let mut sim = Sim::new(world).expect("a valid world");
        sim.step(120);
        (sim, cube)
    }

    #[test]
    fn a_released_record_lets_every_control_go_and_keeps_where_the_character_looks() {
        let idle = Input::default();
        assert_eq!(idle.released(), idle, "an idle record is its own");
        let mut everything = Input {
            yaw_deg: 123.0,
            pitch_deg: -20.0,
            head_yaw_deg: 30.0,
            head_pitch_deg: 10.0,
            stance: Stance::Crouch,
            stance_height: 0.25,
            pace: 0.5,
            forward: 1.0,
            right: -0.5,
            run: true,
            jump: true,
            interact: true,
            fire: true,
            aiming: true,
            face: Some(Face::Point([4.0, 4.0])),
            stance_adjust: 1,
            lean: 0.4,
            lean_adjust: -1,
            vault: true,
            pace_adjust: 1,
            fire_mode: true,
            zero_adjust: -1,
            hold_breath: true,
            flashlight: true,
            throttle: 0.7,
            steer: 0.2,
            brake: 0.3,
            handbrake: 1.0,
            clutch: 0.4,
            gear_up: true,
            diff_lock: true,
            seat_next: true,
            reload: true,
            raise_held: true,
            ..Input::default()
        };
        everything.actions.insert("sprint".to_owned(), 1.0);
        let released = everything.released();
        assert!(released.is_idle(), "a control stayed on: {released:?}");
        // What is not a control stays: where it looks and the levels it keeps.
        assert_eq!(released.yaw_deg, 123.0);
        assert_eq!(released.pitch_deg, -20.0);
        assert_eq!(released.head_yaw_deg, 30.0);
        assert_eq!(released.head_pitch_deg, 10.0);
        assert_eq!(released.stance, Stance::Crouch);
        assert_eq!(released.stance_height, 0.25);
        assert_eq!(released.pace, 0.5);
        assert_eq!(
            released.released(),
            released,
            "released once, released for good"
        );
    }

    #[test]
    fn a_body_whose_pose_is_not_a_place_in_the_world_is_taken_out_and_nothing_of_it_is_written() {
        for gone in [
            [f64::NAN, 0.0, 0.0],
            [0.0, f64::INFINITY, 0.0],
            [MAX_COORDINATE_M * 2.0, 0.0, 0.0],
        ] {
            let (mut sim, cube) = with_cube();
            let before = sim.world().entity(cube).expect("the cube").position;
            assert!(before.iter().all(|v| v.is_finite()));
            assert!(sim.rigid_body(cube).is_some());
            // The library's state goes wrong, as a solver gone bad would leave it.
            sim.physics.break_pose(cube, gone);
            assert!(sim.physics.pose(cube).is_ok(), "the library still holds it");
            sim.settle_rigids();
            // Nothing of it reached the world; the body is out for good, and said.
            let e = sim.world().entity(cube).expect("the entity stays");
            assert_eq!(e.position, before);
            assert!(e.body().is_none());
            assert!(sim.rigid_body(cube).is_none());
            assert!(!sim.physics.has_dynamic());
            assert!(sim.rigid_bodies().next().is_none());
            assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
            assert!(
                sim.problems()[0].contains(&format!("entity {cube}")),
                "{}",
                sim.problems()[0]
            );
            sim.world()
                .validate()
                .expect("a valid document without the body");
            // The world goes on: the wall is still a solid for characters, nothing steps,
            // and the entity stays where it was.
            let before = sim.world().entity(cube).expect("the entity stays").clone();
            sim.step(30);
            assert_eq!(sim.world().entity(cube).expect("the entity stays"), &before);
            assert!(!sim.physics.has_dynamic());
            assert!(!sim.physics.has_terrain());
            assert_eq!(sim.problems().len(), 1);
        }
    }

    /// A world with a car: a box of 1200 kg on four wheels, flat ground.
    fn with_car() -> (Sim, EntityId) {
        let mut world = World::new("car", 3);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
            drive: z > 0.0,
            steer: z < 0.0,
            ..gamecraft_world::Wheel::at([x, 0.0, z])
        };
        let car = world
            .add_entity(EntityDraft {
                name: "Car".into(),
                position: [0.0, 0.66, 0.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(1200.0)),
                    Component::Vehicle(gamecraft_world::Vehicle::on(vec![
                        wheel(-0.8, -1.3),
                        wheel(0.8, -1.3),
                        wheel(-0.8, 1.3),
                        wheel(0.8, 1.3),
                    ])),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a valid world");
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .expect("the car takes an input");
        sim.step(30);
        (sim, car)
    }

    #[test]
    fn a_body_lost_takes_its_vehicle_and_its_input_along() {
        let (mut sim, car) = with_car();
        assert!(sim.vehicles().eq([car]));
        assert!(sim.vehicle_input(car).is_some());
        assert!(sim.vehicle(car).expect("the car").speed_mps > 0.1);
        // The library's state goes wrong, as a solver gone bad would leave it.
        sim.physics.break_pose(car, [f64::NAN, 0.0, 0.0]);
        sim.settle_rigids();
        let e = sim.world().entity(car).expect("the entity stays");
        assert!(e.body().is_none() && e.vehicle().is_none());
        assert_eq!(sim.vehicles().count(), 0);
        assert!(sim.vehicle_input(car).is_none());
        assert!(sim.vehicle(car).is_err());
        assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
        assert!(
            sim.problems()[0].contains("its vehicle went with it"),
            "{}",
            sim.problems()[0]
        );
        // The world is a document again.
        sim.world().validate().expect("a valid document");
    }

    /// A 20 degree slope (128 m at 1 m cells) with a road cut into it under a grade, a wall
    /// holding the ground beside the cut, and a crate on the held ground with its weight over
    /// the edge.
    fn with_walled_cut() -> (Sim, EntityId, EntityId) {
        const TAN_20: f64 = 0.363_970_234_266_202_34;
        let h = 64.0 * TAN_20;
        let mut world = World::new("cut", 7);
        world.terrain = Some(Terrain::new(
            128.0,
            1.0,
            TerrainSource::Grid {
                cols: 2,
                rows: 2,
                heights: gamecraft_world::GridHeights::from(vec![-h, -h, h, h]),
            },
        ));
        let mut road = gamecraft_world::Road::new(vec![[0.0, -40.0], [0.0, 40.0]]);
        road.width_m = 5.0;
        road.flatten = Some(
            serde_json::from_value(serde_json::json!({
                "shoulder_m": 3,
                "profile": "balanced",
                "max_grade": 8,
                "wall": {"above_m": 0.5}
            }))
            .expect("a valid flatten"),
        );
        let cut = world
            .add_entity(EntityDraft {
                name: "Cut".into(),
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .expect("a valid road");
        let crate_ = world
            .add_entity(EntityDraft {
                name: "Crate".into(),
                // At z = 31 the slope is 11.3 m high: the wall stands at x = 3, a cell
                // beyond the road's edge (its half width is 2.5), and the crate stands on the
                // held ground behind it, its weight past the wall.
                position: [2.9, 31.0 * TAN_20 + 0.5, 31.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.0; 3],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(50.0)),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid crate");
        let sim = Sim::new(world).expect("a valid world");
        (sim, cut, crate_)
    }

    #[test]
    fn the_walls_of_a_road_are_colliders_made_again_with_the_ground() {
        let (mut sim, cut, crate_) = with_walled_cut();
        assert!(
            sim.natural.is_some(),
            "the road flattens the ground, so the terrain keeps its own field"
        );
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        assert!(sim.physics.has_ground(cut), "the walls are one collider");
        assert!(!sim.physics.has_ground(crate_), "a body is no ground");
        // The crate tips over the wall into the cut: it ends lower than it started, on
        // the bed, and inside the cut still.
        sim.step(120);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let at = sim
            .world()
            .entity(crate_)
            .expect("the crate stays")
            .position;
        assert!(at[1] < 31.0 * 0.363_970_234_266_202_34, "{at:?}");
        assert!(at[0].abs() < 10.0 && (at[2] - 31.0).abs() < 10.0, "{at:?}");
        // The ground changes: the walls are made again, not added twice.
        let made = sim.walls_of.clone();
        assert!(made.is_some());
        assert!(
            sim.walls_of.as_ref().is_some_and(|(f, n)| {
                made.as_ref()
                    .is_some_and(|(mf, mn)| Arc::ptr_eq(f, mf) && Arc::ptr_eq(n, mn))
            }),
            "the same two fields keep the colliders"
        );
        // Without the terrain's own field there is no wall to stand in the physics.
        sim.natural = None;
        sim.sync_walls();
        assert!(!sim.physics.has_ground(cut), "the wall collider went");
        assert!(sim.wall_roads.is_empty());
    }

    #[test]
    fn a_terrain_the_library_refuses_leaves_the_old_one_and_is_tried_again() {
        let (mut sim, _) = with_cube();
        // The terrain was made from the ground's field.
        let made_from = Arc::clone(sim.terrain_of.as_ref().expect("the terrain was made"));
        assert!(sim.physics.has_terrain());
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        // Another ground, which the library refuses: the collider that stayed is the old one,
        // so the field it was made from stays the old one too (the new one is tried again at
        // the next change), and the refusal is said once.
        let mut other = sim.world().terrain.clone().expect("a terrain");
        other.source = TerrainSource::Flat { height_m: 3.0 };
        let refused = Arc::new(other.build().expect("the other ground builds"));
        sim.heights = Some(Arc::clone(&refused));
        sim.physics.refuse_next_terrain();
        sim.sync_terrain();
        assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
        assert!(sim.physics.has_terrain(), "the old collider stays");
        assert!(
            sim.terrain_of
                .as_ref()
                .is_some_and(|from| Arc::ptr_eq(from, &made_from)),
            "the terrain is still the one made from the first field, as the collider is"
        );
        // The next change tries again, and now the library takes it: said once still.
        sim.sync_terrain();
        assert!(
            sim.terrain_of
                .as_ref()
                .is_some_and(|from| Arc::ptr_eq(from, &refused)),
            "the terrain was made from the refused field at the second try"
        );
        assert!(sim.physics.has_terrain());
        assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    }

    #[test]
    fn the_angles_of_a_body_are_read_without_solver_noise() {
        let plain = read_angles([0.0, 0.0, 0.0, 1.0]);
        assert_eq!(plain, Orientation::yaw(0.0));
        // sin(15 degrees), cos(15 degrees): a yaw of 30 degrees comes back as 30.
        let yawed = read_angles([0.0, 0.258_819_045_102_520_74, 0.0, 0.965_925_826_289_068_3]);
        assert!((yawed.yaw_deg - 30.0).abs() < 1e-12, "{yawed:?}");
        assert_eq!((yawed.pitch_deg, yawed.roll_deg), (0.0, 0.0));
        // A pitch of a millionth of a degree is no tilt; a thousandth of one is a tilt.
        let (s, c) = (deg_to_rad(1.0e-6) * 0.5).psin_cos();
        let noise = read_angles([s, 0.0, 0.0, c]);
        assert_eq!(noise.pitch_deg, 0.0, "{noise:?}");
        let (s, c) = (deg_to_rad(1.0e-3) * 0.5).psin_cos();
        let slight = read_angles([s, 0.0, 0.0, c]);
        assert_eq!(slight.pitch_deg, 1.0e-3);
        let (s, c) = (deg_to_rad(1.0) * 0.5).psin_cos();
        let tilted = read_angles([s, 0.0, 0.0, c]);
        assert_eq!(tilted.pitch_deg, 1.0);
        assert!((radians_per_second([180.0, 0.0, 0.0])[0] - core::f64::consts::PI).abs() < 1e-15);
        assert_eq!(
            degrees_per_second([0.0, core::f64::consts::PI, 0.0])[1],
            180.0
        );
    }

    /// The grace's count is written only while it is not 0: a body at 0 hashes as a body
    /// before the count existed, and two counts differ.
    #[test]
    fn the_grace_count_is_hashed_only_while_it_counts() {
        let mut plain = StateHasher::new();
        plain.write_u64(7);
        let mut zero = StateHasher::new();
        zero.write_u64(7);
        write_off_ground(&mut zero, &crate::Body::default());
        assert_eq!(plain.finish(), zero.finish(), "0 writes nothing");
        let mut three = StateHasher::new();
        three.write_u64(7);
        write_off_ground(
            &mut three,
            &crate::Body {
                off_ground_ticks: 3,
                ..crate::Body::default()
            },
        );
        assert_ne!(three.finish(), plain.finish(), "3 is in the hash");
        let mut four = StateHasher::new();
        four.write_u64(7);
        write_off_ground(
            &mut four,
            &crate::Body {
                off_ground_ticks: 4,
                ..crate::Body::default()
            },
        );
        assert_ne!(four.finish(), three.finish(), "counts differ");
    }

    /// The speed a body entered deep water with is in the state hash from the tick it is
    /// kept, and nowhere while nobody's is: every other world hashes as it did.
    #[test]
    fn an_entry_into_water_is_hashed_only_while_anybody_is_in_such_a_fall() {
        let mut world = World::new("entry", 7);
        let faller = world
            .add_entity(EntityDraft {
                name: "Faller".into(),
                position: [0.0, 0.0, 0.0],
                components: vec![Component::Character(gamecraft_world::Character::default())],
                ..EntityDraft::default()
            })
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a world the simulation takes");
        let untouched = sim.clone();
        let before = sim.state_hash();
        sim.water_entries.insert(faller, 12.5);
        assert_ne!(sim.state_hash(), before);
        let first = sim.state_hash();
        sim.water_entries.insert(faller, 13.5);
        assert_ne!(sim.state_hash(), first);
        sim.water_entries.clear();
        assert_eq!(sim.state_hash(), untouched.state_hash());
    }

    /// A flat world with `red`, who searches for cover within `cover_search_m`, and behind
    /// him a `blue` of another side and a `mate` of his own, neither of whom searches.
    fn with_a_man_who_takes_cover(cover_search_m: f64) -> (Sim, EntityId, EntityId, EntityId) {
        let mut world = World::new("heard", 7);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let mut man = |name: &str, team: &str, at: [f64; 3], cover: f64| {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: at,
                    components: vec![
                        Component::Character(gamecraft_world::Character::default()),
                        Component::Health(gamecraft_world::Health {
                            max: 100.0,
                            current: 100.0,
                            ..gamecraft_world::Health::default()
                        }),
                        Component::Behaviour(gamecraft_world::Behaviour {
                            team: team.into(),
                            cover_search_m: cover,
                            ..gamecraft_world::Behaviour::default()
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .expect("a valid character")
        };
        let red = man("Red", "red", [0.0, 0.0, 0.0], cover_search_m);
        let blue = man("Blue", "blue", [0.0, 0.0, -20.0], 0.0);
        let mate = man("Mate", "red", [6.0, 0.0, 4.0], 0.0);
        let sim = Sim::new(world).expect("a world the simulation takes");
        (sim, red, blue, mate)
    }

    /// Whose sound was heard is in the state hash for a listener that turns to an enemy it
    /// hears come round its cover, and for nobody else: two simulations that differ in nothing
    /// but who made the sound act apart, so they hash apart; a listener who does not search
    /// for cover hashes as he did; and a copy, as a rollback keeps one, holds whose sound it
    /// was.
    #[test]
    fn whose_sound_was_heard_is_hashed_for_one_who_turns_to_an_enemy() {
        let (mut sim, red, blue, mate) = with_a_man_who_takes_cover(15.0);
        assert!(
            sim.listens_for_a_source(red),
            "he turns to an enemy he hears"
        );
        assert!(
            sim.brains.contains_key(&red),
            "and has a brain to decide with"
        );
        let (me, enemy, friend) = (
            sim.world.entity(red).expect("red"),
            sim.world.entity(blue).expect("blue"),
            sim.world.entity(mate).expect("the mate"),
        );
        assert_eq!(behaviour::stand_of(&sim.world, me, enemy), Relation::Enemy);
        assert_ne!(behaviour::stand_of(&sim.world, me, friend), Relation::Enemy);
        let at = [3.0, 0.0, 6.0];
        let none = sim.state_hash();
        sim.sounds.push((red, blue, at));
        let from_enemy = sim.state_hash();
        assert_ne!(from_enemy, none, "a sound heard is in the hash");
        // A copy, as the ring of a rollback keeps one, holds whose sound it was with the sound.
        let kept = sim.clone();
        sim.sounds.clear();
        sim.sounds.push((red, mate, at));
        let from_mate = sim.state_hash();
        assert_ne!(
            from_enemy, from_mate,
            "he turns to the one and not to the other: the two hash apart"
        );
        assert_eq!(
            kept.state_hash(),
            from_enemy,
            "a copy keeps whose sound it was"
        );
        // One who does not search for cover asks of a sound only where it started.
        let (mut plain, red, blue, mate) = with_a_man_who_takes_cover(0.0);
        assert!(!plain.listens_for_a_source(red));
        plain.sounds.push((red, blue, at));
        let enemy = plain.state_hash();
        plain.sounds.clear();
        plain.sounds.push((red, mate, at));
        assert_eq!(
            plain.state_hash(),
            enemy,
            "a listener who does not take cover hashes as he did"
        );
    }
}
