//! Actuators (`docs/design/physics.md`, *Actuators*): the joints an input drives toward a
//! target, as a hydraulic cylinder or a slewing ring is driven. The actuator itself is data of
//! the joint ([`gamecraft_world::joint::Actuator`]: a speed and a limit); this module is the
//! running world's side of it.
//!
//! - **What the simulation keeps** of each: where it is going (the target, degrees of a hinge,
//!   metres of a slider, from the pose the joint was made at), the speed it last asked (the
//!   ramp: the next ask differs from it by at most the actuator's acceleration over a
//!   tick), how many ticks in a row it pushed at its limit, what change of speed it showed
//!   at its limit, and what the last step's readings were. Made when the simulation first sees the joint, kept from one
//!   take-over to the next, gone with the joint.
//! - **Each tick**, before the physics steps, the target is moved by the axes given to it
//!   ([`Sim::set_actuator_axes`], and what the seats that control it ask through their
//!   occupants' actions), brought within the joint's limits, and the joint is commanded the
//!   speed that closes on it in [`APPROACH_TICKS`], at most the actuator's speed, and at most
//!   what it can stop from within the least of its acceleration, what its limit gives the
//!   inertia it drives, and what it showed of its own braking (`brake`); and the speed asked
//!   moves from the last one asked by at most the actuator's acceleration over a tick, up and down alike, so an actuator starts and stops
//!   on a ramp (half a second to its speed unless the joint gives `accel_dps2` or
//!   `accel_mps2`) and nothing lying loose on what it drives is thrown
//!   ([`physics::Physics::drive_joint`]). The library's motor reaches that speed with at most
//!   the actuator's torque or force: it holds where it is put under a lesser load (what is
//!   left of the way is asked of it again and again), and yields under a greater one. After
//!   the step each actuator's push and its travel are read back: at its limit for
//!   [`STALL_TICKS`] ticks in a row without gaining a creep's worth on its target, it is
//!   **stalled** (a heavy swing coming up to speed pushes at its limit while it gains way,
//!   and is not stalled; a jib that yields under its load is); at its limit while it changes
//!   its speed toward its target, that change is what it is taken to be able to brake with
//!   from then on, so a weak one, a slewing ring under a long arm, is asked to slow down
//!   early enough and never swings past its target; slower than it was asked, it asks that
//!   much more from now on (`lag`, *How the motor is driven* in `physics.rs`), so it moves
//!   at its speed and rests at its target whatever it carries.
//! - **Nothing is hidden**: [`Sim::actuator`], [`Sim::actuators`] and [`Sim::actuators_of`]
//!   say of each where it is, where it is going, how hard it pushed in the last step and
//!   whether it is stalled; `joint.inspect`, `vehicle.inspect` and `sim.state` show it.
//! - **What hangs together weighs together**: [`Sim::assembly`] is a body with every body
//!   jointed below it and what it carries, its mass and its centre of mass, as the last step
//!   left them.
//! - **The hash.** What an actuator keeps is in the state hash under a mark of its own, only
//!   while there is one, and the axes only while any is on: a world without actuators hashes
//!   as it did before they existed.

use std::collections::BTreeMap;

use gamecraft_math::{StateHasher, deg_to_rad, rad_to_deg, wrap_deg_signed};
use gamecraft_world::limits::{JOINT_LIMIT_MAX_DEG, MAX_COORDINATE_M};
use gamecraft_world::{Entity, EntityId};

use crate::{DT, Sim, SimError, physics};

/// Marks what the actuators keep in the state hash, written only while there is one.
pub const HASH_MARK_ACTUATORS: u64 = 0xAC7A_AC7A_0A5A_0001;
/// Marks the axes the actuators were given, inside [`HASH_MARK_ACTUATORS`], only while any
/// is on.
pub const HASH_MARK_ACTUATOR_AXES: u64 = 0xAC7A_AC7A_0A5A_0002;

/// How many ticks in a row an actuator must push at its limit without gaining a creep's
/// worth ([`physics::ACTUATOR_CREEP_RADPS`], [`physics::ACTUATOR_CREEP_MPS`]) on its target
/// before it is said to be stalled: a quarter of a second.
pub const STALL_TICKS: u16 = 15;

/// How fast an actuator's estimate of its own droop follows what the last step showed (0 to
/// 1): half of the difference each tick, so it is found in a few ticks and smooths the
/// solver's own step-to-step jitter.
pub const LAG_RATE: f64 = 0.5;

/// How far from its target an actuator of a hinge may be, degrees, and still be holding its
/// place and not going somewhere ([`Sim::drive_actuators`]): what it is told nearer than that
/// wakes nothing. The same half a degree within which a tool takes its drive to have arrived
/// ([`crate::tools::TOOL_DRIVE_ARRIVED_DEG`]).
pub const ACTUATOR_ARRIVED_DEG: f64 = 0.5;
/// [`ACTUATOR_ARRIVED_DEG`] for a slider, metres.
pub const ACTUATOR_ARRIVED_M: f64 = 0.005;

/// In how many ticks the speed asked of an actuator would close the way left to its target:
/// a tenth of a second. One tick would stop it on its target at once, which under a load
/// near its limit it cannot (it would swing past and back, a few times); in six it comes in
/// on a curve that needs a fifth of a radian per second squared to follow, well under what
/// an actuator has to spare, and is within half a degree as soon as the straight run at its
/// speed would have had it there. An actuator that showed less than that at its limit (a
/// slewing ring under a long arm) is asked no more than it can stop from ([`Kept::brake`]).
pub const APPROACH_TICKS: f64 = 6.0;

/// Within how many seconds an actuator is taken to be able to stop from its speed until it
/// shows less at its limit: the floor of [`Kept::brake`], so that a joint is never asked so
/// little that it would never come to its target. A ring of 1000 N·m under a 3 m boom shows
/// half a radian per second squared: under the floor by a third at 30 degrees a second.
pub const BRAKE_FLOOR_S: f64 = 2.0;

/// How much of the acceleration an actuator is taken to be able to slow down with when it
/// nears its target, the ramp's, its limit's or what it showed, whichever is least: four
/// fifths, so that it stops short of a swing past when its braking is a little under what
/// its coming up to speed was (measured 2026-12-20: a ring of 1000 N·m under a boom braked
/// with 0.70 rad/s² after it came up with 0.75).
pub const BRAKE_MARGIN: f64 = 0.8;

/// The least upward share of the push a body is given by the part of a vehicle it rests on
/// for it to be carried by it ([`Sim::assembly`]): more than a ramp of 20 degrees.
pub const CARRIED_UP_MIN: f64 = 0.34;
/// How fast a body may move against the part of a vehicle that pushes it up for it to count
/// as carried: half a metre a second, a shove, not a rest.
pub const CARRIED_SPEED_MAX_MPS: f64 = 0.5;

/// An actuator as the simulation reads it back after a step: where it is, where it is going,
/// and what it did in the last substep. Degrees and newton-metres of a hinge, metres and
/// newtons of a slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActuatorRead {
    /// The entity whose joint it is on.
    pub entity: EntityId,
    /// Whether it is a hinge's (`true`) or a slider's.
    pub rotary: bool,
    /// How fast it moves toward its target: degrees per second, metres per second.
    pub speed: f64,
    /// How fast its speed may change: degrees per second squared of a hinge, metres per
    /// second squared of a slider. Its own, or twice its speed (half a second to it).
    pub accel: f64,
    /// The most it pushes with: newton-metres, newtons.
    pub limit: f64,
    /// Where it is, from the pose the joint was made at.
    pub position: f64,
    /// Where it is going, within the joint's limits.
    pub target: f64,
    /// The axis it was last given by the body it hangs from ([`Sim::set_actuator_axes`]),
    /// -1 to 1; what the seats add is not in it.
    pub axis: f64,
    /// How hard it pushed along its axis in the last substep, the way a positive speed turns
    /// or slides: what it carries when it holds still, its limit when it is stalled.
    pub load: f64,
    /// Whether it has pushed at its limit for [`STALL_TICKS`] ticks in a row: what it drives
    /// takes more than it has.
    pub stalled: bool,
}

/// What the simulation keeps of an actuator from one tick to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Kept {
    /// Where it is going, from the pose the joint was made at.
    pub target: f64,
    /// The speed the simulation last asked of the joint, radians per second (metres per
    /// second): the next one asked differs from it by at most the actuator's acceleration
    /// over a tick (the ramp, up and down alike); and it is asked again only when the next
    /// speed differs by more than the band
    /// ([`gamecraft_sim::physics::ACTUATOR_BAND_RADPS`]), so a joint holding still is left
    /// alone and its bodies may sleep.
    pub commanded: f64,
    /// How much slower the joint moved last than it was asked while carrying its load,
    /// radians per second (metres per second), as a running estimate: the library's motor is
    /// a spring on the speed error, so under a load the joint trails the speed it is asked by
    /// the load over the spring. It is added to every speed asked from then on (the module
    /// docs, *How*), so the actuator moves at its speed and rests at its target whatever it
    /// carries. Zero while it is stalled (nothing can be told then) and halved each tick it
    /// is.
    pub lag: f64,
    /// Where the joint was before the last step, as the actuator counts it: what the step
    /// moved is read against it.
    pub position_before: f64,
    /// How fast the joint moved in the step before the last, radians per second (metres per
    /// second): what the last step changed its speed by is read against it.
    pub speed_before: f64,
    /// The change of speed, radians per second per second (metres per second per second),
    /// the joint showed at its limit while it came up to speed or slowed down toward its
    /// target: half the last step's and half what was kept before, and never under its speed
    /// over [`BRAKE_FLOOR_S`] (the floor only keeps a joint from being asked a crawl).
    /// Positive infinity until it showed any; the ramp's acceleration bounds it from above
    /// (a joint that follows its ramp can stop within it), so it is the lesser one for a
    /// joint that showed less than its ramp at its limit. From its speed `v` it needs
    /// `v^2 / (2 brake)` of the way to stop, and it is asked no speed it could not
    /// stop from in the way left, less [`BRAKE_MARGIN`].
    pub brake: f64,
    /// Ticks in a row it pushed at its limit without coming a creep's worth closer to its
    /// target.
    pub stall_ticks: u16,
    /// The force of the last substep along its axis (a reading, not hashed: the bodies'
    /// poses are the state).
    pub load: f64,
    /// Where it was going when it was last looked at ([`Sim::drive_actuators`]): an actuator
    /// whose bodies sleep is left alone, its joint untouched and nothing of it counted, until
    /// its target is another or its axis is given, and then it is told and its bodies wake
    /// (`docs/design/physics.md`, *Bodies that rest*). Not hashed: it is the target while
    /// the actuator is looked at.
    pub looked_target: Option<f64>,
}

impl Kept {
    /// An actuator as the simulation first sees it: going nowhere, where the joint was made,
    /// or to the end of its limits nearest that when they leave it out.
    fn fresh(limits: Option<[f64; 2]>) -> Kept {
        Kept {
            target: 0.0_f64.clamp(
                limits.map_or(f64::NEG_INFINITY, |[low, _]| low),
                limits.map_or(f64::INFINITY, |[_, high]| high),
            ),
            commanded: 0.0,
            lag: 0.0,
            position_before: 0.0,
            speed_before: 0.0,
            brake: f64::INFINITY,
            stall_ticks: 0,
            load: 0.0,
            looked_target: None,
        }
    }
}

/// A body with every body jointed below it and what it carries, as the last step left them
/// ([`Sim::assembly`]): a vehicle's mass and centre of mass follow the pose of its tools.
#[derive(Clone, Debug, PartialEq)]
pub struct Assembly {
    /// The body itself and every body whose chain of joints ends at it, the head first.
    pub parts: Vec<EntityId>,
    /// What the parts weigh together, kilograms, and what they carry ([`Assembly::carried`]).
    pub mass_kg: f64,
    /// Where their centre of mass is, metres on the world axes.
    pub centre_of_mass: [f64; 3],
    /// The bodies it carries: not jointed to it, resting on a part of it that pushes them up,
    /// and moving with it. In id order.
    pub carried: Vec<EntityId>,
    /// What they weigh together, kilograms.
    pub carried_kg: f64,
}

/// The limits an actuator's target is brought within when the joint has none: a hinge's
/// range of the document, the world's width for a slider.
fn free_limits(rotary: bool) -> [f64; 2] {
    if rotary {
        [-JOINT_LIMIT_MAX_DEG, JOINT_LIMIT_MAX_DEG]
    } else {
        [-MAX_COORDINATE_M, MAX_COORDINATE_M]
    }
}

/// Where the joint of entity `id` is, as its actuator counts it: the angle of a hinge,
/// degrees, the offset of a slider, metres.
fn position_of(sim: &Sim, id: EntityId, rotary: bool) -> Option<f64> {
    let now = sim.physics.joint(id).ok()?;
    Some(if rotary { now.angle_deg } else { now.offset_m })
}

/// Why an entity cannot be driven as an actuator of `head`: the sentence.
fn not_an_actuator(sim: &Sim, field: &str, head: EntityId, actuator: EntityId) -> SimError {
    let name = format!("`{field}.{}`", actuator.0);
    match sim.world.entity(actuator) {
        None => SimError::BadInput(format!(
            "{name}: no entity of this world has that id; name an entity whose `joint` has an \
             `actuator` and that hangs from entity {head}"
        )),
        Some(entity) if entity.joint().and_then(|joint| joint.actuator()).is_none() => {
            SimError::BadInput(format!(
                "{name}: entity {actuator}'s `joint` has no `actuator`; give it one with \
                 joint.set, or name another"
            ))
        }
        Some(_) => match sim.world.actuator_head(actuator) {
            Some(there) if there == actuator => SimError::BadInput(format!(
                "{name}: entity {actuator} is jointed to the world, so it hangs from no other \
                 body; drive it with sim.input naming entity {actuator}"
            )),
            Some(there) => SimError::BadInput(format!(
                "{name}: entity {actuator} hangs from entity {there}, not from entity {head}; \
                 an input drives the actuators of the body it names"
            )),
            None => SimError::BadInput(format!(
                "{name}: the chain of joints holding entity {actuator} is a loop or too long; \
                 it hangs from nothing"
            )),
        },
    }
}

impl Sim {
    /// Brings the actuators up to date with the joints just taken over ([`Sim::sync_joints`]):
    /// those whose joint still has one are kept, going where they were going; a joint that
    /// gained one starts going nowhere; the rest go, with their axes.
    pub(crate) fn keep_actuators(&mut self) {
        let old = std::mem::take(&mut self.actuators);
        let mut kept = BTreeMap::new();
        for &id in self.joints.iter() {
            let Some(joint) = self.world.entity(id).and_then(Entity::joint) else {
                continue;
            };
            if joint.actuator().is_some() {
                kept.insert(
                    id,
                    old.get(&id)
                        .copied()
                        .unwrap_or_else(|| Kept::fresh(joint.limits())),
                );
            }
        }
        self.actuators = kept;
        self.actuator_axes
            .retain(|id, _| self.actuators.contains_key(id));
    }

    /// The actuator of entity `id`, if it has one, forgets where it was going and what it was
    /// last given: it holds where its joint was made ([`Sim::right_vehicle`]).
    pub(crate) fn rest_actuator(&mut self, id: EntityId) {
        let limits = self
            .world
            .entity(id)
            .and_then(Entity::joint)
            .and_then(gamecraft_world::Joint::limits);
        if let Some(kept) = self.actuators.get_mut(&id) {
            *kept = Kept::fresh(limits);
        }
        self.actuator_axes.remove(&id);
    }

    /// The axis an actuator is given this tick: what the body it hangs from was last given
    /// ([`Sim::set_actuator_axes`]) and what each seat that controls it asks through its
    /// occupant's actions, summed and clamped to -1 to 1.
    pub(crate) fn actuator_axis_of(&self, actuator: EntityId) -> f64 {
        let mut sum = self.actuator_axes.get(&actuator).copied().unwrap_or(0.0);
        for (who, body) in &self.bodies {
            let Some(seated) = body.seated else {
                continue;
            };
            // The seat of one that is down asks nothing of its controls
            // ([`Sim::seats_of_the_down_let_go`]).
            if self.world.entity(*who).is_some_and(Entity::is_down) {
                continue;
            }
            let Some((_, seat)) = self.seat_of(seated) else {
                continue;
            };
            for control in &seat.controls {
                if control.actuator == actuator
                    && let Some(value) = self
                        .inputs
                        .get(who)
                        .and_then(|input| input.actions.get(&control.axis))
                {
                    sum += value;
                }
            }
        }
        sum.clamp(-1.0, 1.0)
    }

    /// Before the step: each actuator's target is moved by its axis at its speed and brought
    /// within the joint's limits, and the joint is commanded the speed that closes on the
    /// target in a tick, at most the actuator's speed. A joint the physics holds none for is
    /// left alone until it does.
    pub(crate) fn drive_actuators(&mut self) {
        if self.actuators.is_empty() {
            return;
        }
        let ids: Vec<EntityId> = self.actuators.keys().copied().collect();
        for id in ids {
            let Some(joint) = self.world.entity(id).and_then(Entity::joint) else {
                continue;
            };
            let Some(actuator) = joint.actuator() else {
                continue;
            };
            let rotary = actuator.is_rotary();
            let [low, high] = joint.limits().unwrap_or_else(|| free_limits(rotary));
            let Some(position) = position_of(self, id, rotary) else {
                continue;
            };
            let axis = self.actuator_axis_of(id);
            // An actuator whose bodies sleep is left alone while it is asked nothing new: no
            // axis, and the target it had when it was last looked at. One asked something is
            // told at once, which wakes its bodies and every body jointed to them.
            let asleep = self.physics.is_sleeping(id) == Ok(true);
            let Some(kept) = self.actuators.get_mut(&id) else {
                continue;
            };
            if asleep && axis == 0.0 && kept.looked_target == Some(kept.target) {
                continue;
            }
            if axis != 0.0 {
                kept.target = (kept.target + actuator.speed() * axis * DT).clamp(low, high);
            }
            kept.looked_target = Some(kept.target);
            // A hinge's angle is read -180 to 180: the target goes the short way round.
            let error = if rotary {
                wrap_deg_signed(kept.target - position)
            } else {
                kept.target - position
            };
            let speed = if rotary {
                deg_to_rad(actuator.speed())
            } else {
                actuator.speed()
            };
            let accel = if rotary {
                deg_to_rad(actuator.accel())
            } else {
                actuator.accel()
            };
            let error = if rotary { deg_to_rad(error) } else { error };
            // The speed that closes on the target in `APPROACH_TICKS`, at most the
            // actuator's, and the droop the last steps showed on top: under a load the joint
            // trails the speed it is asked by that much, so asked for its speed and the
            // droop it moves at its speed.
            let curve = (error / (APPROACH_TICKS * DT)).clamp(-speed, speed);
            // And no more than it can stop from in the way left: from speed `v` it needs
            // `v^2 / (2 a)` of the way for an acceleration `a` it can hold, a fifth held in
            // reserve. What it can hold is its ramp's, or what its limit gives the inertia it
            // drives, or less once it showed less at its limit (a joint under a load).
            let able = self
                .physics
                .driven_inertia(id)
                .map_or(f64::INFINITY, |inertia| actuator.limit() / inertia);
            let holds = BRAKE_MARGIN * able.min(kept.brake).min(accel);
            // The two meet where both ask the same braking: `error` over the approach's time
            // from the speed that braking takes off in that time.
            let close = APPROACH_TICKS * DT;
            let braking = if error.abs() > holds * close * close {
                (2.0 * holds * (error.abs() - 0.5 * holds * close * close)).sqrt()
            } else {
                error.abs() / close
            };
            let wanted = curve.clamp(-braking, braking) + kept.lag;
            // The ramp: the speed asked moves from the last one asked by at most the
            // acceleration over a tick, up and down alike.
            let step = accel * DT;
            // A ramp slower than the band would never move: the asked speed would stay within
            // a band of the last one asked for ever. So the joint is told whenever the ramp
            // carried the ask, and else only when it moved by more than the band.
            let ramping = (wanted - kept.commanded).abs() > step;
            let asked = wanted.clamp(kept.commanded - step, kept.commanded + step);
            kept.position_before = position;
            // The joint is told when the ramp carried the speed asked, and else only when it
            // moved by more than the band: one holding still asks the same within it, tick
            // after tick, and is left alone.
            let band = if rotary {
                physics::ACTUATOR_BAND_RADPS
            } else {
                physics::ACTUATOR_BAND_MPS
            };
            if ramping || (asked - kept.commanded).abs() > band || asleep {
                kept.commanded = asked;
                // Going somewhere wakes the chain: an axis given, or a target further off
                // than where an actuator has arrived. Holding its place, the motor is told
                // what it holds with and nothing is woken: the corrections of an actuator
                // that holds were a machine's whole reason to stay awake (2.8 a tick on four
                // idle machines with seven actuators, measured 2026-12-22).
                let arrived = if rotary {
                    deg_to_rad(ACTUATOR_ARRIVED_DEG)
                } else {
                    ACTUATOR_ARRIVED_M
                };
                let going = axis != 0.0 || error.abs() > arrived;
                self.actuator_commands = self.actuator_commands.saturating_add(1);
                let _ = self.physics.drive_joint(id, asked, going || asleep);
            }
        }
    }

    /// After the step: what each actuator pushed with in the last substep and whether that
    /// was its limit, and for how many ticks in a row it has been.
    pub(crate) fn read_actuators(&mut self) {
        if self.actuators.is_empty() {
            return;
        }
        let ids: Vec<EntityId> = self.actuators.keys().copied().collect();
        for id in ids {
            // What sleeps was not stepped: there is nothing to read, and what the actuator
            // keeps stays as it is.
            if self.physics.is_sleeping(id) == Ok(true) {
                continue;
            }
            let Ok((load, saturated)) = self.physics.actuation(id) else {
                continue;
            };
            let joint = self.world.entity(id).and_then(Entity::joint);
            let rotary = joint
                .and_then(|joint| joint.actuator())
                .is_some_and(|a| a.is_rotary());
            let speed = joint
                .and_then(|joint| joint.actuator())
                .map_or(0.0, |actuator| {
                    if rotary {
                        deg_to_rad(actuator.speed())
                    } else {
                        actuator.speed()
                    }
                });
            let Some(moved) = position_of(self, id, rotary) else {
                continue;
            };
            if let Some(kept) = self.actuators.get_mut(&id) {
                kept.load = load;
                // What the step gained on the target and how much slower it was than asked (a
                // hinge's angle is read -180 to 180): the estimate follows it while the
                // actuator has something to say, and drains while it is stalled.
                let (gain, moved, creep_step) = if rotary {
                    let gain = wrap_deg_signed(moved - kept.position_before);
                    let way = wrap_deg_signed(kept.target - kept.position_before);
                    let creep_step = rad_to_deg(physics::ACTUATOR_CREEP_RADPS) * DT;
                    (
                        if way >= 0.0 { gain } else { -gain },
                        deg_to_rad(gain) / DT,
                        creep_step,
                    )
                } else {
                    let gain = moved - kept.position_before;
                    let way = kept.target - kept.position_before;
                    (
                        if way >= 0.0 { gain } else { -gain },
                        gain / DT,
                        physics::ACTUATOR_CREEP_MPS * DT,
                    )
                };
                // At its limit, it is stalled only when it gains nothing on its target: one
                // still coming up to speed under all it has comes closer every tick. That
                // change of speed toward its target is what it is taken to be able to brake
                // with: half the last step's and half what was kept, never under its speed
                // over `BRAKE_FLOOR_S`.
                kept.stall_ticks = if saturated && gain < creep_step {
                    kept.stall_ticks.saturating_add(1)
                } else {
                    0
                };
                let last = kept.speed_before;
                kept.speed_before = moved;
                if saturated && gain > 0.0 {
                    let change = (moved - last).abs();
                    let creep = if rotary {
                        physics::ACTUATOR_CREEP_RADPS
                    } else {
                        physics::ACTUATOR_CREEP_MPS
                    };
                    if change > creep {
                        kept.brake = if kept.brake.is_finite() {
                            0.5 * kept.brake + 0.5 * change / DT
                        } else {
                            change / DT
                        };
                    }
                }
                if kept.brake.is_finite() {
                    kept.brake = kept.brake.max(speed / BRAKE_FLOOR_S);
                }
                if saturated {
                    kept.lag *= 1.0 - LAG_RATE;
                } else {
                    kept.lag += LAG_RATE * (kept.commanded - moved - kept.lag);
                }
                if !kept.lag.is_finite() {
                    kept.lag = 0.0;
                }
                kept.lag = kept.lag.clamp(-speed, speed);
            }
        }
    }

    /// An actuator as the last step left it; `None` for an entity without a joint that has
    /// one.
    pub fn actuator(&self, id: EntityId) -> Option<ActuatorRead> {
        let joint = self.world.entity(id)?.joint()?;
        let actuator = joint.actuator()?;
        let rotary = actuator.is_rotary();
        let kept = self.actuators.get(&id)?;
        Some(ActuatorRead {
            entity: id,
            rotary,
            speed: actuator.speed(),
            accel: actuator.accel(),
            limit: actuator.limit(),
            position: position_of(self, id, rotary).unwrap_or(0.0),
            target: kept.target,
            axis: self.actuator_axes.get(&id).copied().unwrap_or(0.0),
            load: kept.load,
            stalled: kept.stall_ticks >= STALL_TICKS,
        })
    }

    /// Every actuator of the running world, in id order.
    pub fn actuators(&self) -> impl Iterator<Item = ActuatorRead> + '_ {
        self.actuators.keys().filter_map(|id| self.actuator(*id))
    }

    /// The actuators that hang from the body `head` ([`gamecraft_world::World::actuator_head`]),
    /// in id order.
    pub fn actuators_of(&self, head: EntityId) -> Vec<ActuatorRead> {
        self.actuators()
            .filter(|read| self.world.actuator_head(read.entity) == Some(head))
            .collect()
    }

    /// Gives the actuators that hang from the body `head` their axes, -1 to 1 each: every
    /// tick, an axis moves its actuator's target at its speed. The whole set replaces what
    /// `head`'s actuators were given: an actuator left out is let go (its target stays where
    /// it is), `{}` lets all go. What the seats of a vehicle add is not replaced. Refused,
    /// naming `axes.<id>`, for a value that is not a finite number from -1 to 1, and for an
    /// entity that is not an actuator hanging from `head`; nothing changes then.
    pub fn set_actuator_axes(
        &mut self,
        head: EntityId,
        axes: BTreeMap<EntityId, f64>,
    ) -> Result<(), SimError> {
        if self.world.entity(head).is_none() {
            return Err(SimError::NoEntity(head));
        }
        for (&actuator, &value) in &axes {
            if self.world.actuator_head(actuator) != Some(head) {
                return Err(not_an_actuator(self, "axes", head, actuator));
            }
            if !value.is_finite() || value < -1.0 || value > 1.0 {
                return Err(SimError::BadInput(format!(
                    "`axes.{}` is {value}; an axis is a number from -1 to 1",
                    actuator.0
                )));
            }
        }
        let mut next: BTreeMap<EntityId, f64> = self
            .actuator_axes
            .iter()
            .filter(|(id, _)| self.world.actuator_head(**id) != Some(head))
            .map(|(id, value)| (*id, *value))
            .collect();
        for (actuator, value) in axes {
            if value != 0.0 {
                next.insert(actuator, value);
            }
        }
        self.move_pending |= next != self.actuator_axes;
        self.actuator_axes = next;
        Ok(())
    }

    /// Sets the targets of actuators that hang from the body `head`, now: each goes where it
    /// is told, at its speed. Degrees of a hinge, metres of a slider, from the pose the joint
    /// was made at. Refused, naming `targets.<id>`, for a value that is not a finite number
    /// or lies outside the joint's limits (the nearest is named), and for an entity that is
    /// not an actuator hanging from `head`; nothing changes then. A move for a turn-based
    /// world.
    pub fn set_actuator_targets(
        &mut self,
        head: EntityId,
        targets: BTreeMap<EntityId, f64>,
    ) -> Result<(), SimError> {
        if self.world.entity(head).is_none() {
            return Err(SimError::NoEntity(head));
        }
        for (&actuator, &target) in &targets {
            if self.world.actuator_head(actuator) != Some(head) {
                return Err(not_an_actuator(self, "targets", head, actuator));
            }
            let joint = self.world.entity(actuator).and_then(Entity::joint);
            let Some(joint) = joint else {
                return Err(not_an_actuator(self, "targets", head, actuator));
            };
            let rotary = joint
                .actuator()
                .is_some_and(|actuator| actuator.is_rotary());
            let [low, high] = joint.limits().unwrap_or_else(|| free_limits(rotary));
            if !target.is_finite() || target < low || target > high {
                return Err(SimError::BadInput(format!(
                    "`targets.{}` is {target}; it must be a finite number from {low} to {high} \
                     (the joint's limits; give joint.set `limits_deg` or `limits_m` to widen \
                     them)",
                    actuator.0
                )));
            }
        }
        let mut moved = false;
        for (actuator, target) in targets {
            if let Some(kept) = self.actuators.get_mut(&actuator) {
                moved |= kept.target != target;
                kept.target = target;
            }
        }
        self.move_pending |= moved;
        Ok(())
    }

    /// The axes the actuators were last given, by actuator, in id order, those that are on.
    pub fn actuator_axes(&self) -> impl Iterator<Item = (EntityId, f64)> + '_ {
        self.actuator_axes.iter().map(|(id, value)| (*id, *value))
    }

    /// What the actuators keep, in the state hash (the module docs, *The hash*).
    pub(crate) fn hash_actuators(&self, hasher: &mut StateHasher) {
        if self.actuators.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_ACTUATORS);
        for (id, kept) in &self.actuators {
            hasher.write_u64(id.0);
            hasher.write_f64(kept.target);
            hasher.write_f64(kept.commanded);
            hasher.write_f64(kept.lag);
            hasher.write_u64(u64::from(kept.stall_ticks));
            match kept.brake {
                brake if brake.is_finite() => {
                    hasher.write_u64(1);
                    hasher.write_f64(brake);
                }
                _ => hasher.write_u64(0),
            }
        }
        let on: Vec<(EntityId, f64)> = self
            .actuator_axes
            .iter()
            .filter(|(_, value)| **value != 0.0)
            .map(|(id, value)| (*id, *value))
            .collect();
        if !on.is_empty() {
            hasher.write_u64(HASH_MARK_ACTUATOR_AXES);
            for (id, value) in on {
                hasher.write_u64(id.0);
                hasher.write_f64(value);
            }
        }
    }

    /// The body `head` with every body jointed below it and what it carries, as the last step
    /// left them: the parts' mass and centre of mass summed, and the dynamic bodies a part
    /// pushes up ([`CARRIED_UP_MIN`] of its push) that move with it (within
    /// [`CARRIED_SPEED_MAX_MPS`]). `None` when the physics holds no body for `head`.
    pub fn assembly(&self, head: EntityId) -> Option<Assembly> {
        let (mass, centre) = self.physics.mass_properties(head).ok()?;
        let mut parts = vec![head];
        let mut total = mass;
        let mut moment = [0.0f64; 3];
        for (value, coordinate) in moment.iter_mut().zip(centre) {
            *value = coordinate * mass;
        }
        for &id in self.joints.iter() {
            if id == head || self.world.joint_head(id) != Some(head) {
                continue;
            }
            let Ok((part_mass, part_centre)) = self.physics.mass_properties(id) else {
                continue;
            };
            parts.push(id);
            total += part_mass;
            for (value, coordinate) in moment.iter_mut().zip(part_centre) {
                *value += coordinate * part_mass;
            }
        }
        // What it carries: bodies a part pushes up and that move with the part.
        let mut carried: Vec<EntityId> = Vec::new();
        let mut carried_kg = 0.0;
        for touch in self.physics.touching() {
            // The normal is the way `a` is pushed, away from `b`: the one that is no part is
            // pushed up by the part when its own push points up, or when the part's points
            // down.
            let (other, part, up) = match (parts.contains(&touch.a), touch.b) {
                (true, Some(b)) if !parts.contains(&b) => (b, touch.a, -touch.normal[1]),
                (false, Some(b)) if parts.contains(&b) => (touch.a, b, touch.normal[1]),
                _ => continue,
            };
            if up < CARRIED_UP_MIN || carried.contains(&other) {
                continue;
            }
            let (Ok(rests), Ok(moves)) =
                (self.physics.velocity(other), self.physics.velocity(part))
            else {
                continue;
            };
            let relative: f64 = rests
                .linear
                .iter()
                .zip(moves.linear)
                .map(|(a, b)| (a - b) * (a - b))
                .sum::<f64>()
                .sqrt();
            if relative > CARRIED_SPEED_MAX_MPS {
                continue;
            }
            let Ok((weighs, _)) = self.physics.mass_properties(other) else {
                continue;
            };
            carried.push(other);
            carried_kg += weighs;
        }
        carried.sort_unstable();
        // What is carried counts where it is, part by part in id order.
        for &id in &carried {
            if let Ok((weighs, centre)) = self.physics.mass_properties(id) {
                for (value, coordinate) in moment.iter_mut().zip(centre) {
                    *value += coordinate * weighs;
                }
            }
        }
        let weight = total + carried_kg;
        for value in moment.iter_mut() {
            *value /= weight;
        }
        Some(Assembly {
            parts,
            mass_kg: total + carried_kg,
            centre_of_mass: moment,
            carried,
            carried_kg,
        })
    }
}
