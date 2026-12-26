//! The drivetrain of a vehicle whose component has a `drivetrain` block
//! (`docs/design/vehicle-dynamics.md`, *Step 3*): an engine that gives the torque of its
//! curve by its speed and its throttle, a clutch, a gearbox, and the differentials of the
//! axles and between them. The block is data ([`gamecraft_world::Drivetrain`]); this module
//! resolves it to numbers ([`DrivetrainModel::resolve`]), keeps what it keeps from tick to
//! tick ([`DrivetrainState`]) and solves each substep of the wheels' tick
//! ([`DrivetrainModel::solve`]) against the forces the tyres give, as the wheels' model has
//! them at the start of the substep.
//!
//! # The model
//!
//! - **The engine** turns its torque curve by its speed: the throttle's share of the curve,
//!   and a closed throttle its braking torque, growing from nothing at the idle to all of it at
//!   the limiter. At or over the limiter the fuel is cut and it gives its braking torque only.
//!   An engine under its idle is held there: the torque of the curve comes back over a quarter
//!   of the way down, whatever the throttle, so a closed throttle never stalls it. A hurt
//!   engine has less of its curve to give ([`Drive::power`], from its `engine` zones'
//!   `torque_at_health`): the throttle's share of what is left, its braking, idle and limiter
//!   being its own.
//! - **The clutch** carries a torque up to its capacity times how far it is engaged. Whether it
//!   holds is decided per substep: the torque that would keep the engine and the gearbox's
//!   input at one speed is worked out in closed form from where both stand and from what the
//!   tyres hold back; within its capacity the clutch is locked and carries exactly that, else it
//!   slips and carries its capacity from the faster side to the slower. Two bounds keep it
//!   sane: it never takes more from the engine than keeps that above its idle (a car in gear at
//!   a closed throttle holds still, to the bit), and never gives it more than keeps it under the
//!   limiter.
//! - **The launch** is a driver's or a converter's: under an open throttle, while the wheels
//!   turn slower than the engine's launch speed (where it pulls most), the clutch slips and
//!   keeps the engine there: open until the engine is up to it, then passing what holds it
//!   there, within its capacity. The wheels get the engine's pull from a standstill, so a
//!   heavy vehicle starts on a hill. The clutch never carries more than that capacity, and an
//!   engine over its limiter already, by its own throttle or by a shift, is the fuel cut's to
//!   slow: its excess never drives the wheels.
//! - **The gearbox** is one ratio at a time, with the final drive: -1 is reverse, 0 neutral, 1
//!   and up the forward gears. A shift opens the clutch for the shift time, cuts the throttle
//!   and changes the gear at half of it, and is rev-matched: over its second half the engine
//!   is brought to the new gear's input speed, so the clutch meets the wheels in step, not at
//!   its capacity. An automatic shifts up where its up-shift point lies, further along the more
//!   the throttle is open, and down under its down-shift point once the lower gear keeps the
//!   engine under the limiter; a throttle asking the other way takes it to reverse or to first
//!   under [`REVERSE_MPS`]. A manual takes `gear_up` and `gear_down`, on the press.
//! - **The differentials** share the torque: an open one evenly, whatever the wheels do; a
//!   limited-slip one moves a friction torque, capped at its bias ratio, from the faster side
//!   to the slower; a locked one turns both wheels together, their new spin in closed form from
//!   their momenta, their tyres' slip damping and their brakes. The transfer case between the
//!   axles is the same, between axle speeds, and a locked one puts every axle on one speed by
//!   momentum. `diff_lock`, on the press, locks and unlocks every differential marked lockable.
//! - **The engagement** the clutch gets is `1 - clutch` over a launch: a share of it at a
//!   standstill ([`LAUNCH_ENGAGEMENT_MIN`]), all of it once the wheels turn as fast as the idle
//!   in the gear, and nothing during a shift.

use gamecraft_world::limits::{
    CLUTCH_TORQUE_DEFAULT_NM, CLUTCH_TORQUE_MAX_NM, CLUTCH_TORQUE_MIN_NM,
    ENGINE_BRAKING_DEFAULT_NM, ENGINE_BRAKING_MAX_NM, ENGINE_CURVE_POINTS_MAX,
    ENGINE_INERTIA_DEFAULT_KG_M2, ENGINE_INERTIA_MAX_KG_M2, ENGINE_INERTIA_MIN_KG_M2,
    ENGINE_RPM_MAX,
};
use gamecraft_world::{Differential, DifferentialKind};

use super::vehicle_dynamics::{DynamicsError, ModelError, RIM_SPEED_MAX_MPS};
use crate::physics::DrivetrainSpec;

/// Revolutions per minute into radians per second.
const RAD_S_PER_RPM: f64 = core::f64::consts::TAU / 60.0;

/// The least of the clutch's capacity that engages at a standstill: a third is enough to
/// launch on and low enough for the engine to rev against.
pub const LAUNCH_ENGAGEMENT_MIN: f64 = 0.3;
/// How many times its idle an engine is launched at, at most: where a torque converter stalls
/// its engine, off the idle where an engine pulls little and under the peak-torque speed of a
/// petrol engine, where it would scream. A diesel's peak lies under it, a petrol's over it.
pub const LAUNCH_SPEED_OVER_IDLE: f64 = 2.5;

/// Where an automatic shifts at a closed throttle, as a share of its shift points: the
/// throttle open, it holds the gear up to the up-shift point itself and down to the
/// down-shift point. Both move together, so a gear it has just shifted down into is never
/// past its up-shift point: no shifting to and fro.
pub const SHIFT_POINT_CLOSED_THROTTLE_SHARE: f64 = 0.55;

/// The share of the limiter an automatic stays under in the lower gear before it shifts down.
pub const DOWNSHIFT_LIMITER_HEADROOM: f64 = 0.98;

/// How fast, metres per second, a car must go for an automatic to change between reverse and
/// a forward gear on the throttle's way.
pub const REVERSE_MPS: f64 = 0.5;

/// Beyond this share of the throttle an automatic counts the throttle as asking its way.
pub const DIRECTION_THROTTLE: f64 = 0.1;

/// Over how much of the way down to a standstill the idle holder's torque comes back.
const IDLE_HOLD_BAND: f64 = 0.25;

/// The clutch slips rather than dragging the engine past this share of its limiter.
const OVER_REV_SHARE: f64 = 1.1;

/// The engine's speed is kept within this share of its limiter, in both ways.
const HARD_LIMIT_SHARE: f64 = 2.0;

/// A limited-slip differential's friction torque for each radian per second its two sides
/// differ, before its bias ratio caps it: newton-metre seconds.
pub const LSD_STIFFNESS_NM_S: f64 = 20.0;

/// The bound the engine's own step must stay under: the steepest its torque changes with its
/// speed, times the substep, over its inertia.
const STABILITY_BOUND: f64 = 1.0;

/// An engine as numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineModel {
    /// The torque at full throttle over its speed: radians per second and newton-metres,
    /// rising; linear between the points, flat before the first and past the last.
    curve: Vec<[f64; 2]>,
    idle_rad_s: f64,
    limiter_rad_s: f64,
    inertia_kg_m2: f64,
    braking_nm: f64,
    /// Where it is launched: the lowest speed of its curve's greatest torque, at most
    /// [`LAUNCH_SPEED_OVER_IDLE`] times the idle, within the idle and the limiter.
    launch_rad_s: f64,
    /// The steepest its torque changes with its speed, newton-metres per radian per second:
    /// the curve's, the idle holder's and the engine braking's.
    steepest_nm_s_per_rad: f64,
}

impl EngineModel {
    fn resolve(engine: &gamecraft_world::Engine) -> Result<EngineModel, ModelError> {
        let at = "drivetrain.engine";
        let mut curve: Vec<[f64; 2]> = Vec::with_capacity(engine.torque_curve.len());
        for point in &engine.torque_curve {
            let speed = point.rpm * RAD_S_PER_RPM;
            if !(point.rpm.is_finite() && speed.is_finite() && point.torque_nm.is_finite()) {
                return Err(ModelError::Bad(format!(
                    "{at}.torque_curve has a point that is not a finite number"
                )));
            }
            if point.torque_nm < 0.0 {
                return Err(ModelError::Bad(format!(
                    "{at}.torque_curve has a torque of {} newton-metres at {} rpm; it must be \
                     0 or more",
                    point.torque_nm, point.rpm
                )));
            }
            if let Some(last) = curve.last()
                && speed <= last[0]
            {
                return Err(ModelError::Bad(format!(
                    "{at}.torque_curve must rise with the speed: {} rpm comes at or below {} \
                     rpm",
                    point.rpm,
                    last[0] / RAD_S_PER_RPM
                )));
            }
            curve.push([speed, point.torque_nm]);
        }
        if curve.is_empty() {
            return Err(ModelError::Bad(format!(
                "{at}.torque_curve needs 1 to {ENGINE_CURVE_POINTS_MAX} points"
            )));
        }
        let idle_rpm = engine.idle_rpm_or_first();
        let limiter_rpm = engine.limiter_rpm_or_last();
        let first_rpm = engine.torque_curve.first().map_or(0.0, |point| point.rpm);
        if !(idle_rpm.is_finite() && limiter_rpm.is_finite() && idle_rpm >= first_rpm) {
            return Err(ModelError::Bad(format!(
                "{at}.idle_rpm must be a finite number at or above the curve's first point"
            )));
        }
        if !(limiter_rpm > idle_rpm && limiter_rpm <= ENGINE_RPM_MAX) {
            return Err(ModelError::Bad(format!(
                "{at}.limiter_rpm must be above the idle and at most {ENGINE_RPM_MAX}"
            )));
        }
        let idle_rad_s = idle_rpm * RAD_S_PER_RPM;
        let limiter_rad_s = limiter_rpm * RAD_S_PER_RPM;
        let inertia_kg_m2 = engine.inertia_kg_m2.unwrap_or(ENGINE_INERTIA_DEFAULT_KG_M2);
        if !inertia_kg_m2.is_finite()
            || !(ENGINE_INERTIA_MIN_KG_M2..=ENGINE_INERTIA_MAX_KG_M2).contains(&inertia_kg_m2)
        {
            return Err(ModelError::Bad(format!(
                "{at}.inertia_kg_m2 must be from {ENGINE_INERTIA_MIN_KG_M2} to \
                 {ENGINE_INERTIA_MAX_KG_M2}"
            )));
        }
        let braking_nm = engine.braking_nm.unwrap_or(ENGINE_BRAKING_DEFAULT_NM);
        if !braking_nm.is_finite() || !(0.0..=ENGINE_BRAKING_MAX_NM).contains(&braking_nm) {
            return Err(ModelError::Bad(format!(
                "{at}.braking_nm must be from 0 to {ENGINE_BRAKING_MAX_NM}"
            )));
        }
        let mut steepest = 0.0_f64;
        for pair in curve.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            let [speed_a, torque_a] = *a;
            let [speed_b, torque_b] = *b;
            steepest = steepest.max(((torque_b - torque_a) / (speed_b - speed_a)).abs());
        }
        let idle = EngineModel {
            curve: curve.clone(),
            idle_rad_s,
            limiter_rad_s,
            inertia_kg_m2,
            braking_nm,
            launch_rad_s: idle_rad_s,
            steepest_nm_s_per_rad: 0.0,
        };
        let holder = idle.torque_at(idle_rad_s) / (IDLE_HOLD_BAND * idle_rad_s);
        let drag = braking_nm / (limiter_rad_s - idle_rad_s);
        let mut launch_rad_s = idle_rad_s;
        let mut most = 0.0_f64;
        for &[speed, torque] in &curve {
            if torque > most && speed >= idle_rad_s {
                most = torque;
                launch_rad_s = speed;
            }
        }
        Ok(EngineModel {
            steepest_nm_s_per_rad: steepest.max(holder).max(drag),
            launch_rad_s: launch_rad_s
                .min(LAUNCH_SPEED_OVER_IDLE * idle_rad_s)
                .max(idle_rad_s)
                .min(limiter_rad_s),
            ..idle
        })
    }

    /// The torque of the curve at `omega`, newton-metres: linear between the points, flat
    /// before the first and past the last; nothing at a speed that is not finite.
    fn torque_at(&self, omega: f64) -> f64 {
        let Some(first) = self.curve.first().copied() else {
            return 0.0;
        };
        if !omega.is_finite() {
            return 0.0;
        }
        if omega <= first[0] {
            return first[1];
        }
        for pair in self.curve.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            let [speed_a, torque_a] = *a;
            let [speed_b, torque_b] = *b;
            if omega <= speed_b {
                let share = (omega - speed_a) / (speed_b - speed_a);
                return torque_a + share * (torque_b - torque_a);
            }
        }
        self.curve.last().map_or(0.0, |last| last[1])
    }

    /// The torque the engine gives at `omega` with `share` of the throttle and `power` of
    /// its curve to give ([`Drive::power`]; a number that is not one of 0 to 1 is none),
    /// newton-metres: what accelerates the engine and its load.
    fn torque(&self, omega: f64, share: f64, power: f64) -> f64 {
        let curve = self.torque_at(omega);
        let under =
            ((self.idle_rad_s - omega) / (IDLE_HOLD_BAND * self.idle_rad_s)).clamp(0.0, 1.0);
        let holder = under * curve;
        if omega >= self.limiter_rad_s {
            return holder - self.braking_nm;
        }
        let share = share.clamp(0.0, 1.0);
        let power = if power.is_finite() {
            power.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let drag = (1.0 - share)
            * self.braking_nm
            * ((omega - self.idle_rad_s) / (self.limiter_rad_s - self.idle_rad_s)).clamp(0.0, 1.0);
        holder + share * power * curve - drag
    }
}

/// A gearbox as numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct GearboxModel {
    /// The ratio of each gear from the wheels to the engine's side of the clutch, the final
    /// drive included: the first is reverse's, negative; then the forward gears'.
    ratios: Vec<f64>,
    /// How many forward gears there are.
    forward: usize,
    automatic: bool,
    shift_up_rad_s: f64,
    shift_down_rad_s: f64,
    shift_time_s: f64,
}

impl GearboxModel {
    fn resolve(
        gearbox: &gamecraft_world::Gearbox,
        idle_rpm: f64,
        limiter_rpm: f64,
    ) -> Result<GearboxModel, ModelError> {
        let at = "drivetrain.gearbox";
        let final_drive = gearbox.final_drive_or_default();
        let reverse = -gearbox.reverse_or_first() * final_drive;
        if !(final_drive.is_finite() && final_drive > 0.0 && reverse.is_finite() && reverse < 0.0) {
            return Err(ModelError::Bad(format!(
                "{at}: the final drive and the reverse must be finite and above 0"
            )));
        }
        let mut ratios = vec![reverse];
        for ratio in &gearbox.ratios {
            let with_final = ratio * final_drive;
            if !(with_final.is_finite() && with_final > 0.0) {
                return Err(ModelError::Bad(format!(
                    "{at}.ratios must be finite and above 0"
                )));
            }
            ratios.push(with_final);
        }
        let shift_up_rad_s = gearbox.shift_up_rpm_or_default(idle_rpm, limiter_rpm) * RAD_S_PER_RPM;
        let shift_down_rad_s =
            gearbox.shift_down_rpm_or_default(idle_rpm, limiter_rpm) * RAD_S_PER_RPM;
        let shift_time_s = gearbox.shift_time_s_or_default();
        if !(shift_up_rad_s.is_finite()
            && shift_down_rad_s.is_finite()
            && shift_down_rad_s > 0.0
            && shift_up_rad_s > shift_down_rad_s)
        {
            return Err(ModelError::Bad(format!(
                "{at}: the up-shift point must be above the down-shift point, both above 0"
            )));
        }
        if !(shift_time_s.is_finite() && shift_time_s > 0.0) {
            return Err(ModelError::Bad(format!(
                "{at}.shift_time_s must be a finite number above 0"
            )));
        }
        let forward = ratios.len().saturating_sub(1);
        Ok(GearboxModel {
            ratios,
            forward,
            automatic: gearbox.mode == gamecraft_world::GearboxMode::Automatic,
            shift_up_rad_s,
            shift_down_rad_s,
            shift_time_s,
        })
    }

    /// The ratio of `gear` from the wheels to the engine's side of the clutch: -1 reverse, 0
    /// neutral (0), 1 and up the forward gears.
    fn ratio(&self, gear: i8) -> f64 {
        match gear {
            0 => 0.0,
            g if g < 0 => self.ratios.first().copied().unwrap_or(0.0),
            g => usize::try_from(g)
                .ok()
                .and_then(|g| self.ratios.get(g).copied())
                .unwrap_or(0.0),
        }
    }

    /// How many ticks a shift takes at `dt`.
    fn shift_ticks(&self, dt: f64) -> u32 {
        if dt.is_finite() && dt > 0.0 {
            (self.shift_time_s / dt).round().clamp(1.0, 600.0) as u32
        } else {
            1
        }
    }
}

/// A differential as numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
struct DiffModel {
    kind: DifferentialKind,
    bias_ratio: f64,
    /// Where its lock is kept in [`DrivetrainState::locks`], when the driver can lock it.
    slot: Option<usize>,
}

impl DiffModel {
    fn resolve(given: &Differential, slot: Option<usize>) -> Result<DiffModel, ModelError> {
        let bias_ratio = given.bias_ratio_or_default();
        if !(bias_ratio.is_finite() && bias_ratio >= 1.0) {
            return Err(ModelError::Bad(
                "drivetrain: a bias ratio must be a finite number from 1 up".to_owned(),
            ));
        }
        Ok(DiffModel {
            kind: given.kind,
            bias_ratio,
            slot,
        })
    }

    /// The most a limited-slip moves from one side to the other for a torque `carried`:
    /// its bias ratio over the even share.
    fn most_it_moves(&self, carried: f64) -> f64 {
        ((self.bias_ratio - 1.0) / (self.bias_ratio + 1.0) * carried.abs() * 0.5).max(0.0)
    }

    /// Whether it turns its two sides together now.
    fn is_locked(&self, state: &DrivetrainState) -> bool {
        self.kind == DifferentialKind::Locked
            || self.slot.and_then(|slot| state.locks.get(slot).copied()) == Some(true)
    }
}

/// A driven axle as numbers.
#[derive(Clone, Debug, PartialEq)]
struct AxleModel {
    /// Its wheel, or its two, by their place among the vehicle's wheels.
    wheels: Vec<usize>,
    differential: DiffModel,
}

impl Default for Drive {
    /// Nothing asked, of a whole engine ([`Drive::COAST`]).
    fn default() -> Drive {
        Drive::COAST
    }
}

/// What the driver asks of the drivetrain over a tick, as the vehicle's input gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// -1 to 1: the share of the engine's torque; its way picks nothing by itself, the gear
    /// does, and an automatic changes gear where the throttle asks the other way.
    pub throttle: f64,
    /// 0 to 1: how much of its curve the engine has to give, whatever the throttle: the least
    /// its `engine` zones' `torque_at_health` curves leave it as their health is
    /// ([`crate::vehicle_damage`]), 1 without such a curve. Only what the throttle asks of
    /// the curve is less: the engine's braking, its idle and its limiter are its own.
    pub power: f64,
    /// 0 to 1: the clutch pedal; 1 holds the clutch open.
    pub clutch: f64,
    /// The gear up button: it shifts once, when it turns true.
    pub gear_up: bool,
    /// The gear down button: to neutral and to reverse, once when it turns true.
    pub gear_down: bool,
    /// The differential lock button: it locks and unlocks every lockable differential, once
    /// when it turns true.
    pub diff_lock: bool,
    /// A press each of the three buttons made between two ticks, the stored input replaced
    /// by one with the button on after one with it off and no tick in between ([`Drive`]'s
    /// buttons are levels): the tick acts on it once, as on a button that turns true.
    pub pressed: [bool; 3],
}

impl Drive {
    /// Nothing asked: a coasting drivetrain.
    /// Nothing asked, of a whole engine.
    pub const COAST: Drive = Drive {
        pressed: [false; 3],
        throttle: 0.0,
        power: 1.0,
        clutch: 0.0,
        gear_up: false,
        gear_down: false,
        diff_lock: false,
    };
}

/// What the drivetrain keeps from tick to tick.
#[derive(Clone, Debug, PartialEq)]
pub struct DrivetrainState {
    /// How fast the engine turns, radians per second.
    pub engine_rad_s: f64,
    /// The gear: -1 reverse, 0 neutral, 1 and up the forward gears.
    pub gear: i8,
    /// How many ticks the shift still takes; 0 when none is under way.
    pub shift_left: u32,
    /// The gear the shift under way goes to.
    pub shift_to: i8,
    /// The buttons as they were last tick: one fires when it turns true.
    pub held: [bool; 3],
    /// Whether each lockable differential is locked by the driver: the axles' in their order,
    /// then the transfer case's.
    pub locks: Vec<bool>,
}

/// What one wheel gives the drivetrain at the start of a substep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelLoad {
    /// The inertia of the wheel and its tyre about its axle.
    pub inertia_kg_m2: f64,
    /// The tyre's moment arm, metres.
    pub arm_m: f64,
    /// How fast it turns, radians per second.
    pub spin_rad_s: f64,
    /// What its tyre gives along its rolling direction, newtons, at that spin.
    pub force_n: f64,
    /// The torque the brakes put on it, newton-metres.
    pub brake_torque_nm: f64,
    /// What the tyre's force grows by for each radian per second of spin: its slip damping.
    pub spin_damping: f64,
}

/// What a tick holds for the clutch: its engagement, the share of the engine's torque the
/// throttle asks for in the gear, and how much of its curve the engine has to give
/// ([`Drive::power`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub engagement: f64,
    pub share: f64,
    pub power: f64,
}

/// The drivetrain, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct DrivetrainModel {
    engine: EngineModel,
    clutch_torque_nm: f64,
    gearbox: GearboxModel,
    axles: Vec<AxleModel>,
    transfer: Option<DiffModel>,
    /// The driven wheels, by their place among the vehicle's wheels, ascending.
    driven: Vec<usize>,
    lockables: usize,
}

impl DrivetrainModel {
    /// Resolves the drivetrain of a vehicle with `wheels` wheels: every number checked again
    /// at the fence, whatever the document's validation says.
    pub fn resolve(spec: &DrivetrainSpec, wheels: usize) -> Result<DrivetrainModel, ModelError> {
        let engine = EngineModel::resolve(&spec.given.engine)?;
        let clutch_torque_nm = spec
            .given
            .clutch
            .torque_nm
            .unwrap_or(CLUTCH_TORQUE_DEFAULT_NM);
        if !clutch_torque_nm.is_finite()
            || !(CLUTCH_TORQUE_MIN_NM..=CLUTCH_TORQUE_MAX_NM).contains(&clutch_torque_nm)
        {
            return Err(ModelError::Bad(format!(
                "drivetrain.clutch.torque_nm must be from {CLUTCH_TORQUE_MIN_NM} to \
                 {CLUTCH_TORQUE_MAX_NM}"
            )));
        }
        let gearbox = GearboxModel::resolve(
            &spec.given.gearbox,
            engine.idle_rad_s / RAD_S_PER_RPM,
            engine.limiter_rad_s / RAD_S_PER_RPM,
        )?;
        let mut lockables = 0usize;
        let mut axles: Vec<AxleModel> = Vec::with_capacity(spec.axles.len());
        let mut driven: Vec<usize> = Vec::new();
        for axle in &spec.axles {
            for &wheel in &axle.wheels {
                if wheel >= wheels {
                    return Err(ModelError::Bad(format!(
                        "drivetrain.axles name wheel {wheel}, and the vehicle has {wheels}"
                    )));
                }
                if driven.contains(&wheel) {
                    return Err(ModelError::Bad(format!(
                        "drivetrain.axles: wheel {wheel} is on two axles"
                    )));
                }
                driven.push(wheel);
            }
            let slot = axle.differential.lockable.then_some(lockables);
            lockables = lockables.saturating_add(usize::from(axle.differential.lockable));
            axles.push(AxleModel {
                wheels: axle.wheels.clone(),
                differential: DiffModel::resolve(&axle.differential, slot)?,
            });
        }
        let transfer = spec
            .given
            .transfer
            .as_ref()
            .map(|given| {
                let slot = given.lockable.then_some(lockables);
                lockables = lockables.saturating_add(usize::from(given.lockable));
                DiffModel::resolve(given, slot)
            })
            .transpose()?;
        if axles.is_empty() || driven.is_empty() {
            return Err(ModelError::Bad(
                "drivetrain: a drivetrain needs at least one driven wheel".to_owned(),
            ));
        }
        driven.sort_unstable();
        Ok(DrivetrainModel {
            engine,
            clutch_torque_nm,
            gearbox,
            axles,
            transfer,
            driven,
            lockables,
        })
    }

    /// The drivetrain's state at the start: the engine at its idle, an automatic in first, a
    /// manual in first too, nothing shifting, nothing locked by the driver.
    pub fn new_state(&self) -> DrivetrainState {
        DrivetrainState {
            engine_rad_s: self.engine.idle_rad_s,
            gear: i8::from(self.gearbox.forward >= 1),
            shift_left: 0,
            shift_to: 1,
            held: [false; 3],
            locks: vec![false; self.lockables],
        }
    }

    /// Whether the engine's own step is sound at the substep `h`: the steepest its torque
    /// changes with its speed, times the substep, over its inertia, under
    /// [`STABILITY_BOUND`]. An error names the inertia and the least that would do.
    pub fn check(&self, h: f64) -> Result<(), ModelError> {
        if !(h.is_finite() && h > 0.0) {
            return Ok(());
        }
        let rate = self.engine.steepest_nm_s_per_rad / self.engine.inertia_kg_m2;
        if h * rate <= STABILITY_BOUND {
            return Ok(());
        }
        Err(ModelError::Unstable {
            field: "drivetrain.engine.inertia_kg_m2".to_owned(),
            message: format!(
                "the engine's torque changes by up to {} newton-metres per radian per second, \
                 and on an inertia of {} kg m2 it would ring at this substep: give at least {} \
                 kg m2, or wheel_substeps to shorten the substep",
                self.engine.steepest_nm_s_per_rad,
                self.engine.inertia_kg_m2,
                (h * self.engine.steepest_nm_s_per_rad / STABILITY_BOUND * 100.0).ceil() / 100.0
            ),
        })
    }

    /// The ratio from the wheels to the engine's side of the clutch in `gear`.
    pub fn ratio(&self, gear: i8) -> f64 {
        self.gearbox.ratio(gear)
    }

    /// The driven wheels, by their place among the vehicle's wheels.
    pub fn driven(&self) -> &[usize] {
        &self.driven
    }

    /// How many forward gears the gearbox has.
    pub fn forward_gears(&self) -> usize {
        self.gearbox.forward
    }

    /// Whether the gearbox shifts by itself.
    pub fn is_automatic(&self) -> bool {
        self.gearbox.automatic
    }

    /// Whether each differential turns its two sides together now, the axles' in their
    /// order and then the transfer case's.
    pub fn locked_now(&self, state: &DrivetrainState) -> Vec<bool> {
        let axles = self
            .axles
            .iter()
            .map(|axle| axle.differential.is_locked(state));
        let transfer = self
            .transfer
            .iter()
            .map(|transfer| transfer.is_locked(state));
        axles.chain(transfer).collect()
    }

    /// Decides the tick before its substeps: the presses (one each time a button turns
    /// true), the gear, the locks and the engagement. `case_rad_s` is the mean spin of the
    /// driven wheels at the start of the tick and `road_mps` the vehicle's speed by them.
    pub fn before_tick(
        &self,
        state: &mut DrivetrainState,
        drive: &Drive,
        case_rad_s: f64,
        road_mps: f64,
        dt: f64,
    ) -> Held {
        let fires = |was: bool, now: bool, pressed: bool| (now && !was) || pressed;
        let (up, down, lock) = (
            fires(state.held[0], drive.gear_up, drive.pressed[0]),
            fires(state.held[1], drive.gear_down, drive.pressed[1]),
            fires(state.held[2], drive.diff_lock, drive.pressed[2]),
        );
        state.held = [drive.gear_up, drive.gear_down, drive.diff_lock];
        if lock {
            for held in &mut state.locks {
                *held = !*held;
            }
        }
        let ticks = self.gearbox.shift_ticks(dt);
        if state.shift_left > 0 {
            state.shift_left = state.shift_left.saturating_sub(1);
            if state.shift_left == ticks / 2 {
                state.gear = state.shift_to;
            }
            // Rev-matched: over the second half of the shift, once the gear is in, the
            // engine is brought to the new gear's input speed and keeps to it, as a box
            // with a blipping throttle would have it, so the clutch meets the wheels in
            // step instead of at its full capacity. It never goes under its idle.
            if state.shift_left <= ticks / 2 {
                let into = (self.gearbox.ratio(state.gear) * case_rad_s).abs();
                if into.is_finite() && into > 0.0 {
                    state.engine_rad_s = into.max(self.engine.idle_rad_s);
                }
            }
        }
        // The gear a shift goes to: the one under way counts down, and the gear changes at
        // half of its time; a free gearbox takes the automatic's choice or a button.
        let mut to = None;
        if state.shift_left == 0 {
            let gear = state.gear;
            let rho = self.gearbox.ratio(gear);
            // The input speed of the box, signed as the gear turns: negative while the
            // wheels turn against the gear's way (a car in a forward gear rolling back down
            // a hill), when no gear is changed upwards and the lower one is taken.
            let w_in = (rho * case_rad_s).max(0.0);
            let forward = self.gearbox.forward;
            let in_forward = usize::try_from(gear).unwrap_or(0);
            if self.gearbox.automatic {
                let open = drive.throttle.abs().clamp(0.0, 1.0);
                let along = SHIFT_POINT_CLOSED_THROTTLE_SHARE
                    + (1.0 - SHIFT_POINT_CLOSED_THROTTLE_SHARE) * open;
                let up_at = self.gearbox.shift_up_rad_s * along;
                let down_at = self.gearbox.shift_down_rad_s * along;
                let lower = self.gearbox.ratio(gear.saturating_sub(1));
                if gear >= 1 && in_forward < forward && w_in >= up_at {
                    to = Some(gear.saturating_add(1));
                } else if gear > 1
                    && w_in <= down_at
                    && lower > 0.0
                    && rho > 0.0
                    && w_in * lower / rho <= DOWNSHIFT_LIMITER_HEADROOM * self.engine.limiter_rad_s
                {
                    to = Some(gear.saturating_sub(1));
                } else if gear >= 0
                    && drive.throttle < -DIRECTION_THROTTLE
                    && road_mps < REVERSE_MPS
                {
                    to = Some(-1);
                } else if gear == -1
                    && drive.throttle > DIRECTION_THROTTLE
                    && road_mps < REVERSE_MPS
                {
                    to = Some(1);
                }
            } else if up && gear >= 0 && in_forward < forward {
                to = Some(gear.saturating_add(1));
            } else if down && gear > -1 {
                to = Some(gear.saturating_sub(1));
            }
        }
        if let Some(to) = to {
            state.shift_left = ticks;
            state.shift_to = to;
        }
        let shifting = state.shift_left > 0;
        let gear = state.gear;
        let rho = self.gearbox.ratio(gear);
        let throttle = if drive.throttle.is_finite() {
            drive.throttle.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        // During a shift the throttle is cut, as an automatic's is: the engine falls towards
        // the idle instead of flaring while the clutch is open.
        let share = if shifting {
            0.0
        } else {
            match gear {
                0 => throttle.abs(),
                g if g < 0 => (-throttle).max(0.0),
                _ => throttle.max(0.0),
            }
        };
        let pedal = if drive.clutch.is_finite() {
            drive.clutch.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let engagement = if shifting {
            0.0
        } else {
            (1.0 - pedal)
                * (LAUNCH_ENGAGEMENT_MIN
                    + (1.0 - LAUNCH_ENGAGEMENT_MIN)
                        * ((rho * case_rad_s).max(0.0) / self.engine.idle_rad_s).clamp(0.0, 1.0))
        };
        Held {
            engagement,
            share,
            power: drive.power,
        }
    }

    /// Solves one substep `h`: the engine, the clutch and the differentials against the
    /// `wheels` as they stand. Each driven wheel's drive torque is written to `drive_nm` (a
    /// torque about its axle), and where a lock fixes a wheel's spin outright (a locked
    /// differential) that spin is written to `final_spin` instead, with the wheel's brake
    /// applied; the wheels' model steps the rest with its own `spin_after`. `sums` collects
    /// the means over the tick. Whether the clutch is locked, in which case the engine
    /// follows the wheels once they have stepped: [`DrivetrainModel::settle`].
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &self,
        state: &mut DrivetrainState,
        held: Held,
        wheels: &[WheelLoad],
        h: f64,
        drive_nm: &mut [f64],
        final_spin: &mut [Option<f64>],
        sums: &mut Sums,
    ) -> Result<bool, DynamicsError> {
        let rho = self.gearbox.ratio(state.gear);
        let inertia = self.engine.inertia_kg_m2;
        if !(h.is_finite() && h > 0.0 && state.engine_rad_s.is_finite() && rho.is_finite()) {
            return Err(DynamicsError::NotFinite);
        }
        let t_e = self
            .engine
            .torque(state.engine_rad_s, held.share, held.power);
        // Each driven wheel: its inertia with its tyre's slip damping taken at the end of
        // the substep, and what holds it back: its tyre, and its brake against the way it
        // turns. The brake counts here too: a braked wheel in gear slows the engine with it,
        // and the flywheel being spun down pushes the wheels forward, it does not drag them.
        let count = self.driven.len();
        let mut eff: Vec<f64> = Vec::with_capacity(count);
        let mut hold: Vec<f64> = Vec::with_capacity(count);
        for &wheel in &self.driven {
            let Some(load) = wheels.get(wheel) else {
                return Err(DynamicsError::Mismatch);
            };
            let g = (h * load.arm_m * load.spin_damping / load.inertia_kg_m2).max(0.0);
            let effective = load.inertia_kg_m2 * (1.0 + g);
            if !(effective.is_finite()
                && effective > 0.0
                && load.spin_rad_s.is_finite()
                && load.force_n.is_finite()
                && load.arm_m.is_finite()
                && load.arm_m > 0.0
                && load.brake_torque_nm.is_finite())
            {
                return Err(DynamicsError::NotFinite);
            }
            eff.push(effective);
            hold.push(load.arm_m * load.force_n + load.brake_torque_nm * load.spin_rad_s.signum());
        }
        // The place of a wheel among the driven.
        let at = |wheel: usize| self.driven.iter().position(|w| *w == wheel);
        // Each axle: how its speed answers a torque over the substep (the inverse of an
        // inertia), what its tyres hold per that inertia, and how fast it turns.
        let axles = self.axles.len();
        let mut give: Vec<f64> = Vec::with_capacity(axles);
        let mut load_over: Vec<f64> = Vec::with_capacity(axles);
        let mut speed: Vec<f64> = Vec::with_capacity(axles);
        let mut pair_locked: Vec<bool> = Vec::with_capacity(axles);
        for axle in &self.axles {
            let sides = axle.wheels.len();
            let locked = axle.differential.is_locked(state);
            let mut give_a = 0.0;
            let mut load_a = 0.0;
            let mut speed_a = 0.0;
            for &wheel in &axle.wheels {
                let Some(at) = at(wheel) else {
                    return Err(DynamicsError::Mismatch);
                };
                let (Some(e), Some(l), Some(load)) = (eff.get(at), hold.get(at), wheels.get(wheel))
                else {
                    return Err(DynamicsError::Mismatch);
                };
                if locked {
                    give_a += e;
                    load_a += l;
                } else {
                    give_a += 1.0 / e;
                    load_a += l / e;
                }
                speed_a += load.spin_rad_s;
            }
            if locked {
                give.push(1.0 / give_a);
                load_over.push(load_a / give_a);
            } else {
                let sides = sides as f64;
                give.push(give_a / (sides * sides));
                load_over.push(load_a / sides);
            }
            speed.push(speed_a / sides as f64);
            pair_locked.push(locked);
        }
        let centre_locked = self
            .transfer
            .as_ref()
            .is_some_and(|transfer| transfer.is_locked(state));
        // What the wheels are to the clutch: the inertia they reflect through the gear, and
        // the torque the tyres hold, through the gear.
        let (inv_reflect, t_load) = if centre_locked {
            let inertia: f64 = give.iter().map(|g| 1.0 / g).sum();
            let loads: f64 = give.iter().zip(load_over.iter()).map(|(g, l)| l / g).sum();
            (rho * rho / inertia, loads / rho)
        } else {
            let reflected = rho * rho / (axles * axles) as f64 * give.iter().sum::<f64>();
            let through = rho / axles as f64 * load_over.iter().sum::<f64>();
            (
                reflected,
                if reflected > 0.0 {
                    through / reflected
                } else {
                    0.0
                },
            )
        };
        let w_in = rho * speed.iter().sum::<f64>() / axles as f64;
        let d_omega = state.engine_rad_s - w_in;
        let idle = self.engine.idle_rad_s;
        let limiter = self.engine.limiter_rad_s;
        // The torque that would lock the clutch over this substep, and whether it holds.
        let t_lock =
            (d_omega / h + t_e / inertia + t_load * inv_reflect) / (inv_reflect + 1.0 / inertia);
        let cap = held.engagement.clamp(0.0, 1.0) * self.clutch_torque_nm;
        let stall = t_e + inertia * (state.engine_rad_s - idle) / h;
        let over = t_e - inertia * (OVER_REV_SHARE * limiter - state.engine_rad_s) / h;
        // The launch: under an open throttle, while the wheels turn slower than the engine's
        // launch speed in the gear, the clutch slips and keeps the engine there, where it
        // pulls most. Up to that speed it is open and the engine comes up by its own torque,
        // as a driver revs it before the clutch bites and a converter's pump spins it up;
        // from there it passes what holds the engine there, within its capacity, so the
        // wheels get the engine's pull from a standstill and a heavy vehicle starts on a hill.
        let launching = held.share > 0.0 && w_in < self.engine.launch_rad_s;
        let (mut t_c, mut locked) = if rho == 0.0
            || (launching && state.engine_rad_s < self.engine.launch_rad_s)
        {
            (0.0, false)
        } else if t_lock.abs() <= cap && w_in >= 0.0 {
            (t_lock, true)
        } else if launching {
            // The whole capacity, not the pedal's share: a converter holds its engine at
            // its stall speed whatever a driver's foot does with the lock-up clutch. The
            // lock-up comes where the wheels are near the engine, as a converter's does.
            (
                self.clutch_torque_nm.min(
                    (t_e + inertia * (state.engine_rad_s - self.engine.launch_rad_s) / h).max(0.0),
                ),
                false,
            )
        } else {
            (cap.copysign(d_omega), false)
        };
        let bounded = if over > stall {
            stall
        } else {
            t_c.clamp(over, stall)
        };
        // The bound that keeps the engine under its limiter eases how hard the clutch holds
        // the wheels back and no more: an engine over it already (a shift rev-matched to
        // wheels that overrun it, its own throttle) is the fuel cut's to slow. Handed to the
        // wheels, its excess was a spike past anything the clutch can hold.
        let bounded = if bounded > t_c {
            bounded.min(t_c.max(0.0))
        } else {
            bounded
        };
        if bounded != t_c {
            t_c = bounded;
            locked = false;
        }
        // The torque to the wheels, shared over the axles; a limited-slip transfer case
        // moves part of it from the fastest axle to the slowest.
        let out = t_c * rho;
        let mut axle_torque = vec![out / axles as f64; axles];
        if let Some(transfer) = &self.transfer
            && transfer.kind == DifferentialKind::LimitedSlip
            && axles >= 2
        {
            let fastest = speed
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| a.total_cmp(b))
                .map_or(0, |(index, _)| index);
            let slowest = speed
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| a.total_cmp(b))
                .map_or(0, |(index, _)| index);
            if fastest != slowest {
                let most = transfer.most_it_moves(out / axles as f64);
                let differ = speed.get(fastest).copied().unwrap_or(0.0)
                    - speed.get(slowest).copied().unwrap_or(0.0);
                let friction = (LSD_STIFFNESS_NM_S * differ).clamp(-most, most);
                if let Some(torque) = axle_torque.get_mut(fastest) {
                    *torque -= friction;
                }
                if let Some(torque) = axle_torque.get_mut(slowest) {
                    *torque += friction;
                }
            }
        }
        // Each wheel's drive torque; a limited-slip differential moves a friction torque
        // from its faster wheel to its slower. Kept for the locks: each wheel's free spin,
        // each axle's inertia and, for a locked one, the one spin of its wheels.
        let mut frees: Vec<Vec<f64>> = Vec::with_capacity(axles);
        let mut inertia_of: Vec<f64> = Vec::with_capacity(axles);
        let mut common: Vec<f64> = Vec::with_capacity(axles);
        for (index, axle) in self.axles.iter().enumerate() {
            let Some(t_a) = axle_torque.get(index).copied() else {
                return Err(DynamicsError::Mismatch);
            };
            let sides = axle.wheels.len();
            let per = t_a / sides as f64;
            let locked = pair_locked.get(index).copied().unwrap_or(false);
            let limited =
                axle.differential.kind == DifferentialKind::LimitedSlip && sides == 2 && !locked;
            let most = if limited {
                axle.differential.most_it_moves(t_a)
            } else {
                0.0
            };
            let first_spin = axle
                .wheels
                .first()
                .and_then(|wheel| wheels.get(*wheel))
                .map_or(0.0, |load| load.spin_rad_s);
            let last_spin = axle
                .wheels
                .last()
                .and_then(|wheel| wheels.get(*wheel))
                .map_or(0.0, |load| load.spin_rad_s);
            let friction = if limited {
                (LSD_STIFFNESS_NM_S * (first_spin - last_spin)).clamp(-most, most)
            } else {
                0.0
            };
            let mut free: Vec<f64> = Vec::with_capacity(sides);
            let mut with_inertia: Vec<(f64, f64)> = Vec::with_capacity(sides);
            let mut inertia_sum = 0.0;
            let mut brake_sum = 0.0;
            for (side, &wheel) in axle.wheels.iter().enumerate() {
                let (Some(at), Some(load), Some(slot)) =
                    (at(wheel), wheels.get(wheel), drive_nm.get_mut(wheel))
                else {
                    return Err(DynamicsError::Mismatch);
                };
                let (Some(e), Some(l)) = (eff.get(at).copied(), hold.get(at).copied()) else {
                    return Err(DynamicsError::Mismatch);
                };
                // The first wheel of the axle is its left side: the friction torque leaves
                // the faster side and goes to the slower.
                let torque = match side {
                    0 => per - friction,
                    _ => per + friction,
                };
                *slot = torque;
                if let Some(sum) = sums.drive.get_mut(wheel) {
                    *sum += torque * h;
                }
                let spin = load.spin_rad_s + h * (torque - l) / e;
                free.push(spin);
                with_inertia.push((spin, e));
                inertia_sum += e;
                brake_sum += load.brake_torque_nm;
            }
            if locked && inertia_sum > 0.0 {
                // Both wheels as one: their momenta with what each took and gave, over
                // their inertia; then their brakes, together.
                let one = with_inertia.iter().map(|(spin, e)| spin * e).sum::<f64>() / inertia_sum;
                let brake = brake_sum * h / inertia_sum;
                common.push(one - one.clamp(-brake, brake));
            } else {
                common.push(free.iter().sum::<f64>() / sides as f64);
            }
            frees.push(free);
            inertia_of.push(inertia_sum);
        }
        if centre_locked && axles >= 2 {
            // Every axle on one speed, by momentum: each axle's free speed weighs its inertia.
            let total: f64 = inertia_of.iter().sum();
            let all = if total > 0.0 {
                common
                    .iter()
                    .zip(inertia_of.iter())
                    .map(|(one, inertia)| one * inertia)
                    .sum::<f64>()
                    / total
            } else {
                0.0
            };
            for (index, axle) in self.axles.iter().enumerate() {
                let locked = pair_locked.get(index) == Some(&true);
                let Some(free) = frees.get(index) else {
                    return Err(DynamicsError::Mismatch);
                };
                let mean = free.iter().sum::<f64>() / free.len() as f64;
                for (side, &wheel) in axle.wheels.iter().enumerate() {
                    let Some(slot) = final_spin.get_mut(wheel) else {
                        return Err(DynamicsError::Mismatch);
                    };
                    let arm = wheels.get(wheel).map_or(0.0, |load| load.arm_m);
                    let spin = if locked {
                        all
                    } else {
                        // The axle keeps the difference of its wheels and takes the common
                        // speed; its own brake holds its wheel.
                        let base = free.get(side).copied().unwrap_or(0.0) + (all - mean);
                        let brake = wheels
                            .get(wheel)
                            .map_or(0.0, |load| load.brake_torque_nm * h / load.inertia_kg_m2);
                        base - base.clamp(-brake, brake)
                    };
                    *slot = Some(rim(spin, arm));
                }
            }
        } else {
            for (index, axle) in self.axles.iter().enumerate() {
                if pair_locked.get(index) != Some(&true) {
                    continue;
                }
                let Some(one) = common.get(index).copied() else {
                    return Err(DynamicsError::Mismatch);
                };
                for &wheel in &axle.wheels {
                    let Some(slot) = final_spin.get_mut(wheel) else {
                        return Err(DynamicsError::Mismatch);
                    };
                    let arm = wheels.get(wheel).map_or(0.0, |load| load.arm_m);
                    *slot = Some(rim(one, arm));
                }
            }
        }
        // The engine: locked, it follows the wheels once they have stepped; slipping, it
        // takes the difference of the torques.
        if !locked {
            state.engine_rad_s = (state.engine_rad_s + h * (t_e - t_c) / inertia)
                .clamp(0.0, HARD_LIMIT_SHARE * limiter);
            if let Some(engine) = sums.engine_rad_s.as_mut() {
                *engine += state.engine_rad_s * h;
            }
        }
        sums.engine_torque_nm += t_e * h;
        sums.clutch_torque_nm += t_c * h;
        sums.slipping |= !locked && rho != 0.0;
        Ok(locked)
    }

    /// The engine follows the wheels after a substep in which the clutch held: its speed is
    /// the mean spin of the driven wheels through the gear.
    pub fn settle(&self, state: &mut DrivetrainState, spins: &[f64], h: f64, sums: &mut Sums) {
        let rho = self.gearbox.ratio(state.gear);
        let mut mean = 0.0;
        let mut seen = 0usize;
        for &wheel in &self.driven {
            if let Some(spin) = spins.get(wheel) {
                mean += spin;
                seen += 1;
            }
        }
        if seen > 0 {
            let limiter = self.engine.limiter_rad_s;
            state.engine_rad_s = (rho * mean / seen as f64).clamp(0.0, HARD_LIMIT_SHARE * limiter);
        }
        if let Some(engine) = sums.engine_rad_s.as_mut() {
            *engine += state.engine_rad_s * h;
        }
    }
}

/// A wheel's spin kept within the rim's speed limit over the ground.
fn rim(spin: f64, arm_m: f64) -> f64 {
    if arm_m > 0.0 {
        (spin * arm_m).clamp(-RIM_SPEED_MAX_MPS, RIM_SPEED_MAX_MPS) / arm_m
    } else {
        0.0
    }
}

/// What the drivetrain did over a tick, summed over its substeps.
#[derive(Clone, Debug, PartialEq)]
pub struct Sums {
    /// The engine's speed, times time.
    pub engine_rad_s: Option<f64>,
    /// Its torque, times time.
    pub engine_torque_nm: f64,
    /// The clutch's torque, times time.
    pub clutch_torque_nm: f64,
    /// Whether the clutch slipped in any substep.
    pub slipping: bool,
    /// Each wheel's drive torque, times time.
    pub drive: Vec<f64>,
}

impl Sums {
    /// Nothing yet, for a vehicle with `wheels` wheels.
    pub fn new(wheels: usize) -> Sums {
        Sums {
            engine_rad_s: Some(0.0),
            engine_torque_nm: 0.0,
            clutch_torque_nm: 0.0,
            slipping: false,
            drive: vec![0.0; wheels],
        }
    }

    /// The means over a tick of `dt`.
    pub fn read(&self, dt: f64, engagement: f64) -> DrivetrainTick {
        let over = if dt.is_finite() && dt > 0.0 { dt } else { 1.0 };
        DrivetrainTick {
            engine_rad_s: self.engine_rad_s.unwrap_or(0.0) / over,
            engine_torque_nm: self.engine_torque_nm / over,
            clutch_torque_nm: self.clutch_torque_nm / over,
            engagement,
            slipping: self.slipping,
            drive_torque_nm: self.drive.iter().map(|sum| sum / over).collect(),
        }
    }
}

/// What the drivetrain did in a tick, as the wheels' tick reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct DrivetrainTick {
    /// How fast the engine turned, radians per second, the mean over the tick.
    pub engine_rad_s: f64,
    /// The torque it gave, newton-metres, the mean over the tick.
    pub engine_torque_nm: f64,
    /// The torque the clutch carried, newton-metres, the mean over the tick.
    pub clutch_torque_nm: f64,
    /// How far the clutch was engaged in the tick, 0 to 1.
    pub engagement: f64,
    /// Whether the clutch slipped in the tick.
    pub slipping: bool,
    /// Each wheel's drive torque, newton-metres, the mean over the tick; 0 for a wheel the
    /// drivetrain does not drive.
    pub drive_torque_nm: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{
        Axle, Clutch, DifferentialKind, Drivetrain, Engine, Gearbox, GearboxMode, TorquePoint,
    };

    const DT: f64 = 1.0 / 60.0;
    const H: f64 = 1.0 / 240.0;
    /// The default engine's idle and limiter, radians per second.
    const IDLE: f64 = 800.0 * RAD_S_PER_RPM;
    const LIMITER: f64 = 6500.0 * RAD_S_PER_RPM;
    /// A wheel with its tyre: the default car's rear wheel.
    const WHEEL: WheelLoad = WheelLoad {
        inertia_kg_m2: 3.43,
        arm_m: 0.33,
        spin_rad_s: 0.0,
        force_n: 0.0,
        brake_torque_nm: 0.0,
        spin_damping: 0.0,
    };

    fn rear() -> Axle {
        axle(vec![2, 3], Differential::default())
    }

    fn axle(wheels: Vec<usize>, differential: Differential) -> Axle {
        Axle {
            wheels,
            differential,
        }
    }

    /// A drivetrain over the default car's four wheels, the rear two on `axle`.
    fn resolve(given: Drivetrain, axle: Axle) -> Result<DrivetrainModel, ModelError> {
        DrivetrainModel::resolve(
            &DrivetrainSpec {
                given,
                axles: vec![axle],
            },
            4,
        )
    }

    fn default_model() -> DrivetrainModel {
        resolve(Drivetrain::default(), rear()).expect("the default drivetrain resolves")
    }

    #[test]
    fn the_engine_gives_its_curve_by_its_speed_and_the_throttle() {
        let model = default_model();
        let engine = &model.engine;
        assert_eq!(engine.idle_rad_s, IDLE);
        assert_eq!(engine.limiter_rad_s, LIMITER);
        assert_eq!(engine.inertia_kg_m2, ENGINE_INERTIA_DEFAULT_KG_M2);
        assert_eq!(engine.braking_nm, ENGINE_BRAKING_DEFAULT_NM);

        let at = |rpm: f64| engine.torque_at(rpm * RAD_S_PER_RPM);
        assert_eq!(at(800.0), 105.0);
        assert_eq!(at(0.0), 105.0, "flat before the first point");
        assert!(
            (at(2500.0) - 127.5).abs() < 1e-12,
            "halfway between two points"
        );
        assert_eq!(at(3000.0), 130.0);
        assert_eq!(at(6500.0), 92.0);
        assert_eq!(at(9000.0), 92.0, "flat past the last point");
        assert_eq!(engine.torque_at(f64::NAN), 0.0);
        assert_eq!(
            engine.torque_at(f64::INFINITY),
            0.0,
            "a speed that is not a number gives nothing"
        );

        let full = |rpm: f64| engine.torque(rpm * RAD_S_PER_RPM, 1.0, 1.0);
        let shut = |rpm: f64| engine.torque(rpm * RAD_S_PER_RPM, 0.0, 1.0);
        assert_eq!(
            full(800.0),
            105.0,
            "the throttle's share of the curve at the idle"
        );
        assert!((full(3000.0) - 130.0).abs() < 1e-12);
        assert!((full(3650.0) - 128.7).abs() < 1e-9, "{}", full(3650.0));
        assert_eq!(shut(800.0), 0.0, "no engine braking at the idle");
        assert!(
            (shut(3650.0) + 20.0).abs() < 1e-9,
            "halfway to the limiter, half the braking: {}",
            shut(3650.0)
        );
        assert!(
            (shut(6000.0) + 40.0 * 5200.0 / 5700.0).abs() < 1e-9,
            "past half way, more of it"
        );
        assert!(
            (full(6500.0) + 40.0).abs() < 1e-9,
            "at the limiter the fuel is cut"
        );
        assert!((full(8000.0) + 40.0).abs() < 1e-9, "and past it");
        // Under the idle the holder brings the curve back over a quarter of the way down,
        // whatever the throttle.
        assert!((shut(720.0) - 0.4 * 105.0).abs() < 1e-9, "{}", shut(720.0));
        assert!(
            (shut(600.0) - 105.0).abs() < 1e-12,
            "a quarter under: all of it"
        );
        assert!((shut(0.0) - 105.0).abs() < 1e-12);
        assert!(
            (full(720.0) - 1.4 * 105.0).abs() < 1e-12,
            "holder and throttle add to the curve"
        );
        assert_eq!(
            engine.torque(IDLE, 2.0, 1.0),
            engine.torque(IDLE, 1.0, 1.0),
            "the share is clamped"
        );
        assert_eq!(
            engine.torque(IDLE, -1.0, 1.0),
            engine.torque(IDLE, 0.0, 1.0)
        );
    }

    #[test]
    fn the_fence_names_what_it_refuses() {
        fn refuses(given: Drivetrain, axle: Axle, needles: &[&str]) {
            let error = resolve(given, axle)
                .expect_err("the drivetrain is refused")
                .message()
                .to_owned();
            for needle in needles {
                assert!(error.contains(needle), "{error}: it does not name {needle}");
            }
        }
        let point = |rpm: f64, torque_nm: f64| TorquePoint { rpm, torque_nm };
        let differential = |kind: DifferentialKind, bias_ratio: Option<f64>| {
            axle(
                vec![2, 3],
                Differential {
                    kind,
                    bias_ratio,
                    ..Differential::default()
                },
            )
        };
        let engine = |engine: Engine| Drivetrain {
            engine,
            ..Drivetrain::default()
        };
        refuses(
            engine(Engine {
                torque_curve: vec![point(2000.0, 100.0), point(1000.0, 100.0)],
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.torque_curve", "rise"],
        );
        refuses(
            engine(Engine {
                torque_curve: vec![point(1000.0, -1.0)],
                ..Engine::default()
            }),
            rear(),
            &["torque_curve", "0 or more"],
        );
        refuses(
            engine(Engine {
                torque_curve: vec![point(f64::NAN, 1.0)],
                ..Engine::default()
            }),
            rear(),
            &["torque_curve", "finite"],
        );
        refuses(
            engine(Engine {
                torque_curve: vec![],
                ..Engine::default()
            }),
            rear(),
            &["torque_curve", "points"],
        );
        refuses(
            engine(Engine {
                idle_rpm: Some(500.0),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.idle_rpm"],
        );
        refuses(
            engine(Engine {
                idle_rpm: Some(f64::NAN),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.idle_rpm"],
        );
        refuses(
            engine(Engine {
                limiter_rpm: Some(700.0),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.limiter_rpm"],
        );
        refuses(
            engine(Engine {
                limiter_rpm: Some(ENGINE_RPM_MAX * 2.0),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.limiter_rpm"],
        );
        refuses(
            engine(Engine {
                inertia_kg_m2: Some(0.001),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.inertia_kg_m2"],
        );
        refuses(
            engine(Engine {
                braking_nm: Some(-1.0),
                ..Engine::default()
            }),
            rear(),
            &["drivetrain.engine.braking_nm"],
        );
        let gearbox = |gearbox: Gearbox| Drivetrain {
            gearbox,
            ..Drivetrain::default()
        };
        refuses(
            Drivetrain {
                clutch: Clutch {
                    torque_nm: Some(0.0),
                },
                ..Drivetrain::default()
            },
            rear(),
            &["drivetrain.clutch.torque_nm"],
        );
        refuses(
            Drivetrain {
                clutch: Clutch {
                    torque_nm: Some(f64::NAN),
                },
                ..Drivetrain::default()
            },
            rear(),
            &["drivetrain.clutch.torque_nm"],
        );
        refuses(
            gearbox(Gearbox {
                final_drive: Some(-1.0),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox"],
        );
        refuses(
            gearbox(Gearbox {
                reverse: Some(0.0),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox"],
        );
        refuses(
            gearbox(Gearbox {
                ratios: vec![0.0],
                reverse: Some(3.5),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox.ratios"],
        );
        refuses(
            gearbox(Gearbox {
                ratios: vec![f64::INFINITY],
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox"],
        );
        refuses(
            gearbox(Gearbox {
                shift_time_s: Some(0.0),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox.shift_time_s"],
        );
        refuses(
            gearbox(Gearbox {
                shift_up_rpm: Some(1000.0),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox", "up-shift point"],
        );
        refuses(
            gearbox(Gearbox {
                shift_down_rpm: Some(f64::NAN),
                ..Gearbox::default()
            }),
            rear(),
            &["drivetrain.gearbox", "up-shift point"],
        );
        refuses(
            Drivetrain::default(),
            differential(DifferentialKind::LimitedSlip, Some(0.5)),
            &["drivetrain", "bias ratio"],
        );
        refuses(
            Drivetrain::default(),
            axle(vec![4], Differential::default()),
            &["drivetrain.axles name wheel 4", "has 4"],
        );
        refuses(
            Drivetrain::default(),
            axle(vec![usize::MAX, 3], Differential::default()),
            &["drivetrain.axles name wheel"],
        );
        let twice = DrivetrainSpec {
            given: Drivetrain::default(),
            axles: vec![
                rear(),
                Axle {
                    wheels: vec![3],
                    ..axle(vec![], Differential::default())
                },
            ],
        };
        let error = DrivetrainModel::resolve(&twice, 4)
            .expect_err("a wheel on two axles is refused")
            .message()
            .to_owned();
        assert!(error.contains("wheel 3 is on two axles"), "{error}");
        let none = DrivetrainSpec {
            given: Drivetrain::default(),
            axles: vec![],
        };
        let error = DrivetrainModel::resolve(&none, 4)
            .expect_err("a drivetrain without an axle is refused")
            .message()
            .to_owned();
        assert!(error.contains("at least one driven wheel"), "{error}");
    }

    #[test]
    fn the_stability_fence_names_the_inertia_and_the_least_that_would_do() {
        let model = default_model();
        assert!(model.check(H).is_ok());
        assert!(
            model.check(DT).is_ok(),
            "the engine's slope over the default inertia is sound at 60 Hz"
        );
        assert!(model.check(1.0 / 20.0).is_err());
        assert!(model.check(0.0).is_ok(), "no time, nothing to check");
        assert!(model.check(f64::NAN).is_ok());
        assert!(model.check(-1.0).is_ok());
        let light = resolve(
            Drivetrain {
                engine: Engine {
                    inertia_kg_m2: Some(0.05),
                    ..Engine::default()
                },
                ..Drivetrain::default()
            },
            rear(),
        )
        .expect("0.05 kg m2 is within the range");
        assert!(light.check(H).is_ok(), "sound at four substeps");
        let error = light
            .check(DT)
            .expect_err("it would ring at 60 Hz in one substep");
        let ModelError::Unstable { field, message } = error else {
            panic!("the error is not Unstable");
        };
        assert_eq!(field, "drivetrain.engine.inertia_kg_m2");
        assert!(message.contains("wheel_substeps"), "{message}");
        assert!(message.contains("at least 0.09 kg m2"), "{message}");
    }

    #[test]
    fn the_gearbox_has_its_ratios_and_the_automatic_shifts_at_its_points() {
        let model = default_model();
        assert_eq!(model.forward_gears(), 5);
        assert!(model.is_automatic());
        assert_eq!(model.driven(), [2, 3]);
        let final_drive = 3.9;
        assert!(
            (model.ratio(-1) + 3.5 * final_drive).abs() < 1e-12,
            "reverse is the first gear's, negative"
        );
        assert!((model.ratio(1) - 3.5 * final_drive).abs() < 1e-12);
        assert!((model.ratio(5) - 0.8 * final_drive).abs() < 1e-12);
        assert_eq!(model.ratio(0), 0.0, "neutral");
        assert_eq!(model.ratio(6), 0.0, "past the last gear");
        assert_eq!(
            model.ratio(-2),
            model.ratio(-1),
            "any reverse gear is the one"
        );

        let mut state = model.new_state();
        assert_eq!(state.gear, 1, "an automatic starts in first");
        assert_eq!(state.engine_rad_s, IDLE, "at its idle");
        assert!(state.locks.is_empty(), "nothing is lockable in the default");
        assert_eq!(
            model.locked_now(&state),
            [false],
            "the open axle is not locked"
        );

        // Wide open: the up-shift lies at the point itself, 5645 rpm at the input.
        let wot = Drive {
            throttle: 1.0,
            ..Drive::COAST
        };
        let case = |rpm: f64| rpm * RAD_S_PER_RPM / model.ratio(1);
        let held = model.before_tick(&mut state, &wot, case(5600.0), 30.0, DT);
        assert_eq!(
            held,
            Held {
                engagement: 1.0,
                share: 1.0,
                power: 1.0
            }
        );
        assert_eq!((state.shift_left, state.gear), (0, 1));
        model.before_tick(&mut state, &wot, case(5700.0), 30.0, DT);
        assert_eq!(
            (state.shift_left, state.shift_to, state.gear),
            (15, 2, 1),
            "the shift takes 0.25 s and the gear changes at half of it"
        );
        for _ in 0..7 {
            let held = model.before_tick(&mut state, &wot, case(5700.0), 30.0, DT);
            assert_eq!(
                held,
                Held {
                    engagement: 0.0,
                    share: 0.0,
                    power: 1.0
                },
                "the clutch is open and the throttle cut during a shift"
            );
            assert_eq!(state.gear, 1);
        }
        assert_eq!(state.shift_left, 8);
        model.before_tick(&mut state, &wot, case(5700.0), 30.0, DT);
        assert_eq!(state.gear, 2, "changed at half of the shift");
        assert_eq!(state.shift_left, 7);
        // Rev-matched: from there the engine keeps to the new gear's input speed.
        let into = model.ratio(2) * case(5700.0);
        assert!(
            (state.engine_rad_s - into).abs() < 1e-9,
            "{} against {into}",
            state.engine_rad_s
        );
        model.before_tick(&mut state, &wot, case(5800.0), 30.0, DT);
        assert!((state.engine_rad_s - model.ratio(2) * case(5800.0)).abs() < 1e-9);

        // It shifts down under its down-shift point, 2225 rpm, once the lower gear keeps the
        // engine under the limiter; it never shifts down into reverse or below first.
        let mut state = model.new_state();
        state.gear = 3;
        let in_third = |rpm: f64| rpm * RAD_S_PER_RPM / model.ratio(3);
        // Wide open it shifts down under 2225 rpm; at 2300 it holds.
        model.before_tick(&mut state, &wot, in_third(2300.0), 0.0, DT);
        assert_eq!(state.shift_left, 0);
        model.before_tick(&mut state, &wot, in_third(2100.0), 0.0, DT);
        assert_eq!((state.shift_left, state.shift_to, state.gear), (15, 2, 3));
        // A closed throttle moves the down-shift point with the up-shift point, to 0.55 of
        // it: at 1300 rpm it holds third, at 1100 it shifts down...
        let mut state = model.new_state();
        state.gear = 3;
        model.before_tick(&mut state, &Drive::COAST, in_third(1300.0), 0.0, DT);
        assert_eq!(state.shift_left, 0);
        model.before_tick(&mut state, &Drive::COAST, in_third(1100.0), 0.0, DT);
        assert_eq!((state.shift_left, state.shift_to, state.gear), (15, 2, 3));
        // ...and second is not past its up-shift point there: no shifting back.
        // (1100 rpm in third is 1571 rpm in second: the same wheels.)
        let in_second = 1100.0 * RAD_S_PER_RPM * model.ratio(2) / model.ratio(3) / model.ratio(2);
        for _ in 0..16 {
            model.before_tick(&mut state, &Drive::COAST, in_second, 0.0, DT);
        }
        assert_eq!((state.shift_left, state.gear), (0, 2));
        // A closed throttle is not far from the up-shift point in first: 3105 rpm.
        let mut state = model.new_state();
        model.before_tick(&mut state, &Drive::COAST, case(3000.0), 15.0, DT);
        assert_eq!(state.shift_left, 0);
        model.before_tick(&mut state, &Drive::COAST, case(3200.0), 15.0, DT);
        assert_eq!((state.shift_left, state.shift_to), (15, 2));
        // Rev-matched down: at the gear change the engine is brought up to second's input
        // speed, the blip; rolling slowly it is not brought under its idle.
        for _ in 0..8 {
            model.before_tick(&mut state, &Drive::COAST, in_third(2100.0), 0.0, DT);
        }
        assert_eq!(state.gear, 2);
        let blip = model.ratio(2) * in_third(2100.0);
        assert!(
            (state.engine_rad_s - blip).abs() < 1e-9,
            "{} against {blip}",
            state.engine_rad_s
        );
        assert!(
            blip < LIMITER,
            "the blip stays under the limiter: {}",
            blip / RAD_S_PER_RPM
        );
        let mut state = model.new_state();
        model.before_tick(
            &mut state,
            &Drive {
                throttle: -1.0,
                ..Drive::COAST
            },
            0.0,
            0.3,
            DT,
        );
        for _ in 0..8 {
            model.before_tick(
                &mut state,
                &Drive {
                    throttle: -1.0,
                    ..Drive::COAST
                },
                0.0,
                0.3,
                DT,
            );
        }
        assert_eq!(state.gear, -1);
        assert_eq!(
            state.engine_rad_s, IDLE,
            "into reverse at a crawl the engine stays at its idle"
        );
        state.shift_left = 0;
        state.gear = 1;
        model.before_tick(&mut state, &wot, 0.0, 0.0, DT);
        model.before_tick(&mut state, &wot, case(5700.0), 30.0, DT);
        for _ in 0..8 {
            model.before_tick(&mut state, &wot, 0.0, 0.0, DT);
        }
        assert_eq!(
            state.engine_rad_s, IDLE,
            "the wheels stopped during the shift: under its idle it is held there"
        );
        state.shift_left = 0;
        state.gear = 1;
        model.before_tick(&mut state, &Drive::COAST, 0.0, 0.0, DT);
        assert_eq!(state.shift_left, 0, "first is the lowest forward gear");

        // The throttle asking the other way takes it to reverse or to first, under 0.5 m/s.
        let mut state = model.new_state();
        model.before_tick(
            &mut state,
            &Drive {
                throttle: -1.0,
                ..Drive::COAST
            },
            0.0,
            0.3,
            DT,
        );
        assert_eq!((state.shift_left, state.shift_to), (15, -1));
        state.shift_left = 0;
        state.gear = 1;
        model.before_tick(
            &mut state,
            &Drive {
                throttle: -1.0,
                ..Drive::COAST
            },
            0.0,
            5.0,
            DT,
        );
        assert_eq!(state.shift_left, 0, "not at 5 m/s");
        model.before_tick(
            &mut state,
            &Drive {
                throttle: -0.05,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        assert_eq!(
            state.shift_left, 0,
            "a brush of the throttle does not ask the other way"
        );
        state.gear = -1;
        model.before_tick(
            &mut state,
            &Drive {
                throttle: 1.0,
                ..Drive::COAST
            },
            0.0,
            -0.2,
            DT,
        );
        assert_eq!(
            (state.shift_left, state.shift_to),
            (15, 1),
            "back to first from reverse"
        );
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        throttle: f64::NAN,
                        ..Drive::COAST
                    },
                    0.0,
                    0.0,
                    DT
                )
                .share,
            0.0,
            "a throttle that is not a number asks nothing"
        );

        // The engagement over a launch: a share at a standstill, all of it once the wheels
        // turn as fast as the idle in the gear, less by the pedal.
        let mut state = model.new_state();
        let idle_case = IDLE / model.ratio(1);
        assert_eq!(
            model
                .before_tick(&mut state, &Drive::COAST, 0.0, 0.0, DT)
                .engagement,
            LAUNCH_ENGAGEMENT_MIN
        );
        assert!(
            (model
                .before_tick(&mut state, &Drive::COAST, idle_case * 0.5, 0.0, DT)
                .engagement
                - 0.65)
                .abs()
                < 1e-12
        );
        assert_eq!(
            model
                .before_tick(&mut state, &Drive::COAST, idle_case * 2.0, 0.0, DT)
                .engagement,
            1.0
        );
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        clutch: 1.0,
                        ..Drive::COAST
                    },
                    idle_case,
                    0.0,
                    DT
                )
                .engagement,
            0.0,
            "the pedal holds the clutch open"
        );
        assert!(
            (model
                .before_tick(
                    &mut state,
                    &Drive {
                        clutch: 0.5,
                        ..Drive::COAST
                    },
                    idle_case,
                    0.0,
                    DT
                )
                .engagement
                - 0.5)
                .abs()
                < 1e-12
        );
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        clutch: f64::NAN,
                        ..Drive::COAST
                    },
                    idle_case,
                    0.0,
                    DT
                )
                .engagement,
            1.0
        );
        // The share follows the gear: forward gears want the throttle forward, reverse wants it back, neutral either way.
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        throttle: -1.0,
                        ..Drive::COAST
                    },
                    0.0,
                    0.0,
                    DT
                )
                .share,
            0.0
        );
        state.gear = -1;
        state.shift_left = 0;
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        throttle: -1.0,
                        ..Drive::COAST
                    },
                    0.0,
                    0.0,
                    DT
                )
                .share,
            1.0
        );
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        throttle: 1.0,
                        ..Drive::COAST
                    },
                    0.0,
                    0.0,
                    DT
                )
                .share,
            0.0
        );
        state.gear = 0;
        state.shift_left = 0;
        assert_eq!(
            model
                .before_tick(
                    &mut state,
                    &Drive {
                        throttle: -1.0,
                        ..Drive::COAST
                    },
                    0.0,
                    5.0,
                    DT
                )
                .share,
            1.0,
            "neutral takes the throttle either way"
        );
    }

    #[test]
    fn a_manual_shifts_once_per_press_and_the_lock_button_toggles() {
        let manual = resolve(
            Drivetrain {
                gearbox: Gearbox {
                    mode: GearboxMode::Manual,
                    ..Gearbox::default()
                },
                ..Drivetrain::default()
            },
            axle(
                vec![2, 3],
                Differential {
                    lockable: true,
                    ..Differential::default()
                },
            ),
        )
        .expect("a manual resolves");
        assert!(!manual.is_automatic());
        let mut state = manual.new_state();
        assert_eq!(state.gear, 1, "a manual starts in first too");
        assert_eq!(state.locks, [false], "one lockable differential");
        let up = Drive {
            gear_up: true,
            ..Drive::COAST
        };
        for _ in 0..3 {
            manual.before_tick(&mut state, &up, 0.0, 0.0, DT);
        }
        assert_eq!(
            (state.shift_left, state.shift_to, state.gear),
            (13, 2, 1),
            "held for three ticks, it shifts once"
        );
        state.shift_left = 0;
        state.gear = 2;
        manual.before_tick(&mut state, &up, 0.0, 0.0, DT);
        assert_eq!(state.shift_left, 0, "still held after the shift: nothing");
        manual.before_tick(&mut state, &Drive::COAST, 0.0, 0.0, DT);
        assert_eq!(state.shift_left, 0);
        manual.before_tick(&mut state, &up, 0.0, 0.0, DT);
        assert_eq!(
            (state.shift_left, state.shift_to),
            (15, 3),
            "released and pressed again"
        );
        // The automatic's rules do not apply: a manual holds any gear at any speed.
        state.shift_left = 0;
        state.gear = 5;
        for _ in 0..3 {
            manual.before_tick(
                &mut state,
                &Drive {
                    throttle: -1.0,
                    ..Drive::COAST
                },
                200.0,
                0.0,
                DT,
            );
        }
        assert_eq!(state.shift_left, 0);
        manual.before_tick(&mut state, &up, 200.0, 0.0, DT);
        assert_eq!(state.shift_left, 0, "no gear above the last");
        // Down: to neutral, to reverse, and no further.
        state.gear = 1;
        manual.before_tick(
            &mut state,
            &Drive {
                gear_down: true,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        assert_eq!((state.shift_left, state.shift_to), (15, 0));
        state.shift_left = 0;
        state.gear = 0;
        manual.before_tick(
            &mut state,
            &Drive {
                gear_down: true,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        assert_eq!(state.shift_left, 0, "held: no second shift");
        manual.before_tick(
            &mut state,
            &Drive {
                gear_down: false,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        manual.before_tick(
            &mut state,
            &Drive {
                gear_down: true,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        assert_eq!(state.shift_to, -1);
        state.shift_left = 0;
        state.gear = -1;
        manual.before_tick(
            &mut state,
            &Drive {
                gear_down: true,
                ..Drive::COAST
            },
            0.0,
            0.0,
            DT,
        );
        assert_eq!(state.shift_left, 0, "reverse is the last gear down");

        // The lock button turns every lockable differential, once per press.
        let lock = Drive {
            diff_lock: true,
            ..Drive::COAST
        };
        manual.before_tick(&mut state, &lock, 0.0, 0.0, DT);
        assert_eq!(manual.locked_now(&state), [true]);
        manual.before_tick(&mut state, &lock, 0.0, 0.0, DT);
        assert_eq!(manual.locked_now(&state), [true], "held: it stays locked");
        manual.before_tick(&mut state, &Drive::COAST, 0.0, 0.0, DT);
        assert_eq!(manual.locked_now(&state), [true]);
        manual.before_tick(&mut state, &lock, 0.0, 0.0, DT);
        assert_eq!(manual.locked_now(&state), [false]);
        // The lock button works while a shift is under way.
        manual.before_tick(&mut state, &Drive::COAST, 0.0, 0.0, DT);
        state.shift_left = 15;
        manual.before_tick(&mut state, &lock, 0.0, 0.0, DT);
        assert_eq!(
            manual.locked_now(&state),
            [true],
            "the lock button works during a shift"
        );
    }

    #[test]
    fn the_clutch_never_stalls_the_engine_of_a_parked_car() {
        let model = default_model();
        let parked = [WHEEL; 4];
        let mut state = model.new_state();
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        let before = state.engine_rad_s;
        let locked = model
            .solve(
                &mut state,
                Held {
                    engagement: LAUNCH_ENGAGEMENT_MIN,
                    share: 0.0,
                    power: 1.0,
                },
                &parked,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums,
            )
            .expect("the substep solves");
        assert!(
            !locked,
            "a third of the clutch cannot hold the engine at a standstill"
        );
        assert_eq!(
            state.engine_rad_s, before,
            "the engine stays at its idle, to the bit"
        );
        assert_eq!(drive_nm, [0.0; 4], "nothing reaches the wheels");
        assert_eq!(sums.clutch_torque_nm, 0.0);
        assert_eq!(sums.engine_torque_nm, 0.0, "no engine braking at the idle");
        assert_eq!(final_spin, [None; 4]);

        // Throttle open at a standstill: the launch. Under its launch speed the clutch is
        // open: the engine comes up by its own torque and nothing reaches the wheels.
        let mut state = model.new_state();
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        let idle_torque = model.engine.torque(IDLE, 1.0, 1.0);
        let locked = model
            .solve(
                &mut state,
                Held {
                    engagement: LAUNCH_ENGAGEMENT_MIN,
                    share: 1.0,
                    power: 1.0,
                },
                &parked,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums,
            )
            .expect("the substep solves");
        assert!(!locked);
        assert_eq!(drive_nm, [0.0; 4]);
        assert_eq!(sums.clutch_torque_nm, 0.0, "open under the launch speed");
        assert!(
            (state.engine_rad_s - (IDLE + H * idle_torque / ENGINE_INERTIA_DEFAULT_KG_M2)).abs()
                < 1e-9,
            "the engine revs up by its own torque: {}",
            state.engine_rad_s
        );

        // Up to its launch speed the clutch holds the engine there: it passes what the engine
        // pulls with there, within its capacity, so the wheels get the engine's pull and the
        // engine stays, to the bit.
        let launch = model.engine.launch_rad_s;
        assert!(launch > IDLE && launch <= LAUNCH_SPEED_OVER_IDLE * IDLE);
        let mut state = DrivetrainState {
            engine_rad_s: launch,
            ..model.new_state()
        };
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        let locked = model
            .solve(
                &mut state,
                Held {
                    engagement: LAUNCH_ENGAGEMENT_MIN,
                    share: 1.0,
                    power: 1.0,
                },
                &parked,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums,
            )
            .expect("the substep solves");
        assert!(!locked, "the wheels stand still: it slips");
        let pull = model.engine.torque(launch, 1.0, 1.0);
        assert!(
            pull < CLUTCH_TORQUE_DEFAULT_NM,
            "within the clutch's capacity"
        );
        assert!(
            (sums.clutch_torque_nm / H - pull).abs() < 1e-9,
            "the clutch passes the engine's pull: {}",
            sums.clutch_torque_nm / H
        );
        assert_eq!(
            state.engine_rad_s, launch,
            "the engine stays there, to the bit"
        );
        let to_each = pull * model.ratio(1) / 2.0;
        assert!((drive_nm[2] - to_each).abs() < 1e-9 && (drive_nm[3] - to_each).abs() < 1e-9);
        assert_eq!(
            (drive_nm[0], drive_nm[1]),
            (0.0, 0.0),
            "the front wheels are not driven"
        );

        // Neutral: nothing crosses the clutch, whatever it does.
        let mut state = model.new_state();
        state.gear = 0;
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        let locked = model
            .solve(
                &mut state,
                Held {
                    engagement: 1.0,
                    share: 1.0,
                    power: 1.0,
                },
                &parked,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums,
            )
            .expect("the substep solves");
        assert!(!locked);
        assert_eq!(drive_nm, [0.0; 4]);
        assert_eq!(sums.clutch_torque_nm, 0.0);
    }

    /// An engine that turns past its limiter as the clutch closes (a shift down or up while
    /// the wheels overrun it) never drives the wheels: open, the clutch carries nothing;
    /// closed, it only holds back wheels that are the faster side, and never carries more
    /// than its capacity. Spoilbank's excavator, on a slope of 20 degrees, had its tracks
    /// spun up to 212 m/s by such a shift (2026-12-24).
    #[test]
    fn an_engine_past_its_limiter_never_drives_the_wheels() {
        let model = default_model();
        let rho = model.ratio(1);
        for share in [0.0, 1.0] {
            for engagement in [0.0, 0.5, 1.0] {
                for (engine, input) in [(1.3, 1.3), (1.3, 1.35), (1.15, 1.6), (1.3, 1.2)] {
                    let wheel = WheelLoad {
                        spin_rad_s: input * LIMITER / rho,
                        spin_damping: 1500.0,
                        ..WHEEL
                    };
                    let mut state = DrivetrainState {
                        engine_rad_s: engine * LIMITER,
                        ..model.new_state()
                    };
                    let mut drive_nm = [0.0; 4];
                    let mut final_spin = [None; 4];
                    let mut sums = Sums::new(4);
                    model
                        .solve(
                            &mut state,
                            Held {
                                engagement,
                                share,
                                power: 1.0,
                            },
                            &[WHEEL, WHEEL, wheel, wheel],
                            H,
                            &mut drive_nm,
                            &mut final_spin,
                            &mut sums,
                        )
                        .expect("the substep solves");
                    let clutch = sums.clutch_torque_nm / H;
                    let at = format!(
                        "share {share}, engagement {engagement}, engine {engine}, wheels \
                         {input}: {clutch} N m"
                    );
                    assert!(
                        clutch.abs() <= engagement * model.clutch_torque_nm * (1.0 + 1.0e-9),
                        "past the clutch's capacity: {at}"
                    );
                    if input >= engine {
                        assert!(
                            clutch <= 0.0,
                            "the engine drives wheels that overrun it: {at}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_locked_clutch_turns_the_engine_exactly_with_the_wheels() {
        let model = default_model();
        let rho = model.ratio(1);
        let case = 40.0;
        let engine_rad_s = rho * case;
        // Both rear wheels on the ground, their tyres driving with 3000 N each, which holds
        // them back; the engine and the wheels in step.
        let driving = WheelLoad {
            spin_rad_s: case,
            force_n: 3000.0,
            spin_damping: 1500.0,
            ..WHEEL
        };
        let wheels = [WHEEL, WHEEL, driving, driving];
        let mut state = DrivetrainState {
            engine_rad_s,
            ..model.new_state()
        };
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        let locked = model
            .solve(
                &mut state,
                Held {
                    engagement: 1.0,
                    share: 1.0,
                    power: 1.0,
                },
                &wheels,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums,
            )
            .expect("the substep solves");
        assert!(
            locked,
            "a engaged clutch holds an engine in step with its wheels"
        );
        assert_eq!(
            state.engine_rad_s, engine_rad_s,
            "locked, the engine waits for the wheels"
        );
        assert!(!sums.slipping);
        let t_e = model.engine.torque(engine_rad_s, 1.0, 1.0);
        let t_c = sums.clutch_torque_nm / H;
        assert!((sums.engine_torque_nm / H - t_e).abs() < 1e-9);
        // The engine's acceleration is the gear times the case's, with the tyre's slip
        // damping taken at the end of the substep.
        let g = H * WHEEL.arm_m * driving.spin_damping / WHEEL.inertia_kg_m2;
        let effective = WHEEL.inertia_kg_m2 * (1.0 + g);
        let hold = WHEEL.arm_m * 3000.0;
        let alpha_engine = (t_e - t_c) / ENGINE_INERTIA_DEFAULT_KG_M2;
        // The torque the wheels got is what makes their new spin.
        let per_wheel = drive_nm[2];
        assert!(
            (drive_nm[3] - per_wheel).abs() < 1e-12,
            "an open differential shares evenly"
        );
        let new_spin = case + H * (per_wheel - hold) / effective;
        assert!(
            (alpha_engine - rho * (new_spin - case) / H).abs() < 1e-6,
            "{} {}",
            alpha_engine,
            rho * (new_spin - case) / H
        );
        // Once the wheels have stepped, the engine follows: the mean spin through the gear.
        model.settle(&mut state, &[0.0, 0.0, new_spin, new_spin], H, &mut sums);
        assert!((state.engine_rad_s - rho * new_spin).abs() < 1e-9);
    }

    #[test]
    fn a_locked_differential_turns_its_two_wheels_as_one_and_an_open_one_shares_evenly() {
        for (kind, as_one) in [
            (DifferentialKind::Open, false),
            (DifferentialKind::Locked, true),
        ] {
            let model = resolve(
                Drivetrain::default(),
                Axle {
                    wheels: vec![2, 3],
                    differential: Differential {
                        kind,
                        ..gamecraft_world::Differential::default()
                    },
                },
            )
            .expect("it resolves");
            // The axle's mean spin just over the engine's launch speed through first gear, so
            // the throttle open is not a launch (which lets the clutch go until the engine is
            // up to that speed).
            let mean = (model.engine.launch_rad_s / model.ratio(1)).ceil() + 1.0;
            let mut state = DrivetrainState {
                engine_rad_s: model.ratio(1) * mean,
                ..model.new_state()
            };
            // The left wheel on the ground and rolling at twice the mean, the right in the
            // air and still; the engine in step with their mean.
            let left = WheelLoad {
                spin_rad_s: 2.0 * mean,
                spin_damping: 1500.0,
                ..WHEEL
            };
            let wheels = [WHEEL, WHEEL, left, WHEEL];
            let mut drive_nm = [0.0; 4];
            let mut final_spin = [None; 4];
            let mut sums = Sums::new(4);
            let locked = model
                .solve(
                    &mut state,
                    Held {
                        engagement: 1.0,
                        share: 1.0,
                        power: 1.0,
                    },
                    &wheels,
                    H,
                    &mut drive_nm,
                    &mut final_spin,
                    &mut sums,
                )
                .expect("the substep solves");
            assert!(
                locked,
                "the clutch holds: the engine is in step with the axle's mean"
            );
            assert_eq!(model.locked_now(&state), [as_one]);
            assert_eq!((final_spin[0], final_spin[1]), (None, None));
            if as_one {
                let (Some(a), Some(b)) = (final_spin[2], final_spin[3]) else {
                    panic!("a locked axle fixes both its wheels' spin");
                };
                assert!((a - b).abs() < 1e-9, "{a} against {b}");
                assert!(
                    a > 0.0 && a < 2.0 * mean,
                    "between the two by momentum: {a}"
                );
            } else {
                assert_eq!(
                    (final_spin[2], final_spin[3]),
                    (None, None),
                    "an open differential leaves each wheel to its own step"
                );
            }
            assert!(
                (drive_nm[2] - drive_nm[3]).abs() < 1e-9,
                "both kinds share the torque evenly"
            );
            assert!(drive_nm[2] > 0.0, "the engine's torque, shared");
        }
    }

    #[test]
    fn a_wheel_that_is_not_finite_is_refused_rather_than_stepped() {
        let model = default_model();
        let mut state = model.new_state();
        let wheels = [
            WHEEL,
            WHEEL,
            WheelLoad {
                spin_rad_s: f64::NAN,
                ..WHEEL
            },
            WHEEL,
        ];
        let mut drive_nm = [0.0; 4];
        let mut final_spin = [None; 4];
        let mut sums = Sums::new(4);
        assert!(matches!(
            model.solve(
                &mut state,
                Held {
                    engagement: 1.0,
                    share: 1.0,
                    power: 1.0
                },
                &wheels,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums
            ),
            Err(DynamicsError::NotFinite)
        ));
        let wheels = [WHEEL, WHEEL, WHEEL, WHEEL];
        assert!(matches!(
            model.solve(
                &mut state,
                Held {
                    engagement: 1.0,
                    share: 1.0,
                    power: 1.0
                },
                &wheels,
                f64::NAN,
                &mut drive_nm,
                &mut final_spin,
                &mut sums
            ),
            Err(DynamicsError::NotFinite)
        ));
        let two = [WHEEL; 2];
        assert!(matches!(
            model.solve(
                &mut state,
                Held {
                    engagement: 1.0,
                    share: 1.0,
                    power: 1.0
                },
                &two,
                H,
                &mut drive_nm,
                &mut final_spin,
                &mut sums
            ),
            Err(DynamicsError::Mismatch)
        ));
    }

    #[test]
    fn the_engine_stays_when_no_driven_wheel_reports() {
        let model = default_model();
        let mut sums = Sums::new(4);
        let mut state = model.new_state();
        model.settle(&mut state, &[0.0; 2], H, &mut sums);
        assert_eq!(
            state.engine_rad_s, IDLE,
            "no driven wheel seen: the engine stays"
        );
    }
}
