//! The drivetrain of a vehicle and its brakes: data of the `vehicle` component since step 3
//! of `docs/design/vehicle-dynamics.md`.
//!
//! A vehicle without a `drivetrain` block is driven as it was before: `engine_force_n` over
//! the wheels that `drive`, a force at each contact, and `brake_force_n` over all wheels. A
//! `drivetrain` block puts an engine behind the driven wheels: a torque curve, idle and
//! limiter speeds, the flywheel's inertia and engine braking; a clutch of a given capacity
//! that slips while it closes; a gearbox of ratios and a final drive, automatic or manual,
//! with a reverse gear; and per axle a differential, open, locked or limited-slip, with a
//! transfer case between the axles. A `brakes` block sizes the brakes as a torque on each
//! wheel, split front to rear by a bias, with a handbrake on the wheels it names, and says
//! whether the vehicle has a parking brake. Each
//! number left out takes a named default, so `"drivetrain": {}` is a small car's.

use crate::error::Ctx;
use crate::limits::{
    AXLES_MAX, BRAKE_BIAS_DEFAULT, BRAKE_BIAS_MAX, BRAKE_BIAS_MIN, BRAKE_HANDBRAKE_SHARE,
    BRAKE_TORQUE_DEFAULT_NM, BRAKE_TORQUE_MAX_NM, BRAKE_TORQUE_MIN_NM, CLUTCH_TORQUE_DEFAULT_NM,
    CLUTCH_TORQUE_MAX_NM, CLUTCH_TORQUE_MIN_NM, DIFF_BIAS_RATIO_DEFAULT, DIFF_BIAS_RATIO_MAX,
    ENGINE_BRAKING_MAX_NM, ENGINE_CURVE_POINTS_MAX, ENGINE_INERTIA_MAX_KG_M2,
    ENGINE_INERTIA_MIN_KG_M2, ENGINE_RPM_MAX, ENGINE_RPM_MIN, ENGINE_TORQUE_MAX_NM,
    FINAL_DRIVE_DEFAULT, GEAR_RATIO_MAX, GEAR_RATIO_MIN, GEAR_RATIOS_DEFAULT, GEARS_MAX,
    SHIFT_TIME_DEFAULT_S, SHIFT_TIME_MAX_S, SHIFT_TIME_MIN_S,
};
use crate::{Wheel, WorldError};
use serde::{Deserialize, Serialize};

/// A point of an engine's torque curve: what it gives at an engine speed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TorquePoint {
    /// The engine speed, rpm.
    pub rpm: f64,
    /// The torque it gives there at full throttle, newton-metres.
    pub torque_nm: f64,
}

/// The torque curve of a small car's engine when a vehicle's engine gives none: a 1.4 litre
/// four-cylinder petrol engine, its peak torque of 130 N·m at 3000 rpm and its peak power
/// of 66 kW at 6000, flat past 6500 rpm where the limiter cuts.
pub const TORQUE_CURVE_DEFAULT: [TorquePoint; 7] = [
    TorquePoint {
        rpm: 800.0,
        torque_nm: 105.0,
    },
    TorquePoint {
        rpm: 2000.0,
        torque_nm: 125.0,
    },
    TorquePoint {
        rpm: 3000.0,
        torque_nm: 130.0,
    },
    TorquePoint {
        rpm: 4000.0,
        torque_nm: 128.0,
    },
    TorquePoint {
        rpm: 5000.0,
        torque_nm: 120.0,
    },
    TorquePoint {
        rpm: 6000.0,
        torque_nm: 105.0,
    },
    TorquePoint {
        rpm: 6500.0,
        torque_nm: 92.0,
    },
];

/// An engine: a torque curve and what governs it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Engine {
    /// Its torque at full throttle, point by point over its speed, linear between the
    /// points and flat before the first and past the last; 1 to
    /// [`ENGINE_CURVE_POINTS_MAX`] points of a rising speed. Left out:
    /// [`TORQUE_CURVE_DEFAULT`]. Written only when given.
    #[serde(skip_serializing_if = "is_default_curve")]
    pub torque_curve: Vec<TorquePoint>,
    /// The speed it holds by itself, rpm: within the curve, at or above its first point.
    /// Left out: the first point's speed. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_rpm: Option<f64>,
    /// The speed past which it gives nothing (the fuel is cut), rpm: at or above the idle.
    /// Left out: the last point's speed. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limiter_rpm: Option<f64>,
    /// The inertia of the engine and its flywheel, kilograms times metres squared. Left
    /// out: [`ENGINE_INERTIA_DEFAULT_KG_M2`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia_kg_m2: Option<f64>,
    /// Its braking torque at a closed throttle at the limiter, newton-metres: nothing at
    /// idle, this at the limiter, linear between, and less the further the throttle is open.
    /// Left out: [`ENGINE_BRAKING_DEFAULT_NM`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub braking_nm: Option<f64>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine {
            torque_curve: TORQUE_CURVE_DEFAULT.to_vec(),
            idle_rpm: None,
            limiter_rpm: None,
            inertia_kg_m2: None,
            braking_nm: None,
        }
    }
}

impl Engine {
    /// The idle speed, rpm: the first point of the curve when the engine gives none.
    pub fn idle_rpm_or_first(&self) -> f64 {
        self.idle_rpm
            .or_else(|| self.torque_curve.first().map(|point| point.rpm))
            .unwrap_or(TORQUE_CURVE_DEFAULT[0].rpm)
    }

    /// The limiter's speed, rpm: the last point of the curve when the engine gives none.
    pub fn limiter_rpm_or_last(&self) -> f64 {
        self.limiter_rpm
            .or_else(|| self.torque_curve.last().map(|point| point.rpm))
            .unwrap_or(TORQUE_CURVE_DEFAULT[6].rpm)
    }

    /// Its torque at full throttle at `rpm`, newton-metres: linear between the points, flat
    /// before the first and past the last; nothing without a curve.
    pub fn torque_at(&self, rpm: f64) -> f64 {
        let points = &self.torque_curve;
        if points.is_empty() || !rpm.is_finite() {
            return 0.0;
        }
        let Some(first) = points.first().copied() else {
            return 0.0;
        };
        if rpm <= first.rpm {
            return first.torque_nm;
        }
        for pair in points.windows(2) {
            let [a, b] = pair else {
                continue;
            };
            if rpm <= b.rpm {
                if b.rpm <= a.rpm {
                    return a.torque_nm;
                }
                let share = (rpm - a.rpm) / (b.rpm - a.rpm);
                return a.torque_nm + share * (b.torque_nm - a.torque_nm);
            }
        }
        points.last().map_or(0.0, |point| point.torque_nm)
    }

    /// Its own numbers, each within its range and consistent: a curve of rising speeds,
    /// an idle within it and a limiter at or above the idle.
    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.drivetrain.engine.{field}");
        let points = &self.torque_curve;
        if points.is_empty() || points.len() > ENGINE_CURVE_POINTS_MAX {
            return Err(ctx.invalid(
                at("torque_curve"),
                format!("{} points", points.len()),
                format!(
                    "it must hold 1 to {ENGINE_CURVE_POINTS_MAX} points of {{rpm, torque_nm}}, \
                     such as [{{\"rpm\": 800, \"torque_nm\": 105}}]"
                ),
            ));
        }
        for (index, point) in points.iter().enumerate() {
            ctx.range(
                || at(&format!("torque_curve[{index}].rpm")),
                point.rpm,
                ENGINE_RPM_MIN,
                ENGINE_RPM_MAX,
                " rpm",
            )?;
            ctx.range(
                || at(&format!("torque_curve[{index}].torque_nm")),
                point.torque_nm,
                0.0,
                ENGINE_TORQUE_MAX_NM,
                " newton-metres",
            )?;
            if let Some(before) = index.checked_sub(1).and_then(|before| points.get(before))
                && point.rpm <= before.rpm
            {
                {
                    return Err(ctx.invalid(
                        at(&format!("torque_curve[{index}].rpm")),
                        point.rpm,
                        format!(
                            "it must be above the {} rpm of point {}: the curve rises with the \
                             speed",
                            before.rpm,
                            index - 1
                        ),
                    ));
                }
            }
        }
        // The idle sits within the curve, so against the curve's own ends, not against the
        // idle itself.
        let curve_first = points.first().map_or(ENGINE_RPM_MIN, |point| point.rpm);
        let curve_last = points.last().map_or(curve_first, |point| point.rpm);
        if let Some(rpm) = self.idle_rpm
            && !(rpm.is_finite() && rpm >= curve_first && rpm <= curve_last)
        {
            return Err(ctx.invalid(
                at("idle_rpm"),
                rpm,
                format!("it must be within the curve's speeds, {curve_first} to {curve_last} rpm"),
            ));
        }
        let first = self.idle_rpm_or_first();
        if let Some(rpm) = self.limiter_rpm
            && !(rpm.is_finite() && rpm >= first && rpm <= ENGINE_RPM_MAX)
        {
            return Err(ctx.invalid(
                at("limiter_rpm"),
                rpm,
                format!(
                    "it must be at or above the idle of {first} rpm and at most \
                     {ENGINE_RPM_MAX} rpm"
                ),
            ));
        }
        if let Some(v) = self.inertia_kg_m2 {
            ctx.range(
                || at("inertia_kg_m2"),
                v,
                ENGINE_INERTIA_MIN_KG_M2,
                ENGINE_INERTIA_MAX_KG_M2,
                " kilograms times metres squared",
            )?;
        }
        if let Some(v) = self.braking_nm {
            ctx.range(
                || at("braking_nm"),
                v,
                0.0,
                ENGINE_BRAKING_MAX_NM,
                " newton-metres",
            )?;
        }
        Ok(())
    }
}

fn is_default_curve(curve: &Vec<TorquePoint>) -> bool {
    curve.as_slice() == TORQUE_CURVE_DEFAULT
}

/// The clutch between the engine and the gearbox: a friction clutch of a given capacity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Clutch {
    /// The most it holds while it slips, newton-metres: a torque above this in the gear
    /// leaves it slipping. Left out: [`CLUTCH_TORQUE_DEFAULT_NM`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torque_nm: Option<f64>,
}

impl Clutch {
    /// Its capacity, newton-metres.
    pub fn torque_nm_or_default(&self) -> f64 {
        self.torque_nm.unwrap_or(CLUTCH_TORQUE_DEFAULT_NM)
    }

    fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if let Some(v) = self.torque_nm {
            ctx.range(
                || "vehicle.drivetrain.clutch.torque_nm".to_string(),
                v,
                CLUTCH_TORQUE_MIN_NM,
                CLUTCH_TORQUE_MAX_NM,
                " newton-metres",
            )?;
        }
        Ok(())
    }
}

/// Who changes the gears: the gearbox by its shift points, or the driver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GearboxMode {
    /// The gearbox shifts up and down by its engine speed and the throttle.
    #[default]
    Automatic,
    /// The driver shifts with `gear_up` and `gear_down`.
    Manual,
}

/// A gearbox: its ratios and how it is shifted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gearbox {
    /// The forward gears' ratios, lowest first, each [`GEAR_RATIO_MIN`] to
    /// [`GEAR_RATIO_MAX`]; 1 to [`GEARS_MAX`]. Left out: [`GEAR_RATIOS_DEFAULT`]. Written
    /// only when given.
    #[serde(skip_serializing_if = "is_default_ratios")]
    pub ratios: Vec<f64>,
    /// The reverse gear's ratio, the same range (its sign is the gearbox's: the engine
    /// still turns its own way). Left out: the first gear's. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reverse: Option<f64>,
    /// The final drive: the axle's ratio, after the gearbox. Left out:
    /// [`FINAL_DRIVE_DEFAULT`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_drive: Option<f64>,
    /// Who shifts. Left out: automatic. Written only when manual.
    #[serde(skip_serializing_if = "is_automatic")]
    pub mode: GearboxMode,
    /// The engine speed, rpm, the automatic shifts up at under full throttle (less of it
    /// under a lighter throttle); within the idle and the limiter. Left out: the idle plus
    /// 85 percent of the way to the limiter. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_up_rpm: Option<f64>,
    /// The engine speed, rpm, the automatic shifts down at; within the idle and the
    /// up-shift speed. Left out: the idle plus a quarter of the way to the limiter. Written
    /// only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_down_rpm: Option<f64>,
    /// How long a gear change takes, seconds: the clutch opens, the gear engages at half
    /// way and the clutch closes again. Left out: [`SHIFT_TIME_DEFAULT_S`]. Written only
    /// when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift_time_s: Option<f64>,
}

impl Default for Gearbox {
    fn default() -> Self {
        Gearbox {
            ratios: GEAR_RATIOS_DEFAULT.to_vec(),
            reverse: None,
            final_drive: None,
            mode: GearboxMode::Automatic,
            shift_up_rpm: None,
            shift_down_rpm: None,
            shift_time_s: None,
        }
    }
}

fn is_default_ratios(ratios: &Vec<f64>) -> bool {
    ratios.as_slice() == GEAR_RATIOS_DEFAULT
}

fn is_automatic(mode: &GearboxMode) -> bool {
    *mode == GearboxMode::Automatic
}

impl Gearbox {
    /// The reverse gear's ratio.
    pub fn reverse_or_first(&self) -> f64 {
        self.reverse
            .or_else(|| self.ratios.first().copied())
            .unwrap_or(GEAR_RATIOS_DEFAULT[0])
    }

    /// The final drive's ratio.
    pub fn final_drive_or_default(&self) -> f64 {
        self.final_drive.unwrap_or(FINAL_DRIVE_DEFAULT)
    }

    /// The engine speed the automatic shifts up at, rpm, for an engine whose idle is
    /// `idle_rpm` and limiter `limiter_rpm`.
    pub fn shift_up_rpm_or_default(&self, idle_rpm: f64, limiter_rpm: f64) -> f64 {
        self.shift_up_rpm
            .unwrap_or(idle_rpm + SHIFT_UP_SHARE * (limiter_rpm - idle_rpm))
    }

    /// The engine speed the automatic shifts down at, rpm, the same way.
    pub fn shift_down_rpm_or_default(&self, idle_rpm: f64, limiter_rpm: f64) -> f64 {
        self.shift_down_rpm
            .unwrap_or(idle_rpm + SHIFT_DOWN_SHARE * (limiter_rpm - idle_rpm))
    }

    /// How long a gear change takes, seconds.
    pub fn shift_time_s_or_default(&self) -> f64 {
        self.shift_time_s.unwrap_or(SHIFT_TIME_DEFAULT_S)
    }

    fn validate(&self, ctx: Ctx, idle_rpm: f64, limiter_rpm: f64) -> Result<(), WorldError> {
        let at = |field: &str| format!("vehicle.drivetrain.gearbox.{field}");
        if self.ratios.is_empty() || self.ratios.len() > GEARS_MAX {
            return Err(ctx.invalid(
                at("ratios"),
                format!("{} gears", self.ratios.len()),
                format!(
                    "it must hold 1 to {GEARS_MAX} forward gears, lowest first, such as [3.5, \
                     2.0, 1.4, 1.0, 0.8]"
                ),
            ));
        }
        for (index, ratio) in self.ratios.iter().enumerate() {
            ctx.range(
                || at(&format!("ratios[{index}]")),
                *ratio,
                GEAR_RATIO_MIN,
                GEAR_RATIO_MAX,
                "",
            )?;
        }
        if let Some(v) = self.reverse {
            ctx.range(|| at("reverse"), v, GEAR_RATIO_MIN, GEAR_RATIO_MAX, "")?;
        }
        if let Some(v) = self.final_drive {
            ctx.range(|| at("final_drive"), v, GEAR_RATIO_MIN, GEAR_RATIO_MAX, "")?;
        }
        if let Some(rpm) = self.shift_up_rpm
            && !(rpm.is_finite() && rpm >= idle_rpm && rpm <= limiter_rpm)
        {
            {
                return Err(ctx.invalid(
                    at("shift_up_rpm"),
                    rpm,
                    format!(
                        "it must be within the engine's idle and limiter, {idle_rpm} to \
                         {limiter_rpm} rpm"
                    ),
                ));
            }
        }
        if let Some(rpm) = self.shift_down_rpm {
            let up = self.shift_up_rpm_or_default(idle_rpm, limiter_rpm);
            if !(rpm.is_finite() && rpm >= idle_rpm && rpm <= up) {
                return Err(ctx.invalid(
                    at("shift_down_rpm"),
                    rpm,
                    format!(
                        "it must be within the engine's idle ({idle_rpm} rpm) and the up-shift \
                         speed ({up} rpm)"
                    ),
                ));
            }
        }
        if let Some(v) = self.shift_time_s {
            ctx.range(
                || at("shift_time_s"),
                v,
                SHIFT_TIME_MIN_S,
                SHIFT_TIME_MAX_S,
                " seconds",
            )?;
        }
        Ok(())
    }
}

/// Where on its way from the idle to the limiter the automatic shifts up when the gearbox
/// gives no speed: a sporting shift, near the power peak of a typical curve.
pub const SHIFT_UP_SHARE: f64 = 0.85;
/// Where on that way it shifts down when the gearbox gives no speed.
pub const SHIFT_DOWN_SHARE: f64 = 0.25;

/// How a differential shares what it is given between its two sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifferentialKind {
    /// Open: each side the same torque, whatever their speeds; a wheel in the air spins
    /// and the other gets no more than half.
    #[default]
    Open,
    /// Locked: both sides turn together, whatever it takes.
    Locked,
    /// Limited-slip: open, but a friction torque that grows with the torque through it, up
    /// to its bias ratio, goes from the faster side to the slower.
    LimitedSlip,
}

/// A differential: of an axle, or the transfer case between the axles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Differential {
    /// Its kind. Left out: open. Written only when another.
    #[serde(skip_serializing_if = "is_open")]
    pub kind: DifferentialKind,
    /// Of a limited-slip: the most its sides' torques may differ, the greater over the
    /// smaller, 1 to [`DIFF_BIAS_RATIO_MAX`]. Left out:
    /// [`DIFF_BIAS_RATIO_DEFAULT`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bias_ratio: Option<f64>,
    /// Whether the driver may lock it while driving, with `diff_lock`. Left out: false.
    /// Written only when true.
    #[serde(skip_serializing_if = "is_false")]
    pub lockable: bool,
}

impl Default for Differential {
    fn default() -> Self {
        Differential {
            kind: DifferentialKind::Open,
            bias_ratio: None,
            lockable: false,
        }
    }
}

fn is_false(set: &bool) -> bool {
    !*set
}

fn is_open(kind: &DifferentialKind) -> bool {
    *kind == DifferentialKind::Open
}

impl Differential {
    /// Its bias ratio.
    pub fn bias_ratio_or_default(&self) -> f64 {
        self.bias_ratio.unwrap_or(DIFF_BIAS_RATIO_DEFAULT)
    }

    fn validate(&self, ctx: Ctx, at: &dyn Fn(&str) -> String) -> Result<(), WorldError> {
        if let Some(v) = self.bias_ratio {
            ctx.range(|| at("bias_ratio"), v, 1.0, DIFF_BIAS_RATIO_MAX, "")?;
            if self.kind != DifferentialKind::LimitedSlip {
                return Err(ctx.invalid(
                    at("bias_ratio"),
                    v,
                    "only a limited_slip differential has a bias ratio; an open one shares \
                     evenly and a locked one turns both sides together",
                ));
            }
        }
        Ok(())
    }
}

/// A driven axle: the wheel, or the two wheels, its differential drives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Axle {
    /// Its wheels by their places in the vehicle's `wheels`, one or two: a wheel with
    /// `drive` true, on no other axle. Required.
    pub wheels: Vec<usize>,
    /// Its differential. Left out: open. Written only when it is another or may be locked.
    #[serde(default, skip_serializing_if = "is_open_differential")]
    pub differential: Differential,
}

fn is_open_differential(differential: &Differential) -> bool {
    *differential == Differential::default()
}

/// The drivetrain: an engine, a clutch, a gearbox and the axles it drives.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Drivetrain {
    /// The engine. Left out: a small car's. Written only when given.
    #[serde(skip_serializing_if = "is_default_engine")]
    pub engine: Engine,
    /// The clutch. Left out: a car's. Written only when given.
    #[serde(skip_serializing_if = "is_default_clutch")]
    pub clutch: Clutch,
    /// The gearbox. Left out: a car's five gears, automatic. Written only when given.
    #[serde(skip_serializing_if = "is_default_gearbox")]
    pub gearbox: Gearbox,
    /// The driven axles, 1 to [`AXLES_MAX`]. Left out: the wheels with `drive` true, those at
    /// the same place along the vehicle on one axle, each open. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub axles: Option<Vec<Axle>>,
    /// The transfer case between the axles, when there are two or more. Left out: open,
    /// which shares evenly. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer: Option<Differential>,
}

fn is_default_engine(engine: &Engine) -> bool {
    *engine == Engine::default()
}

fn is_default_clutch(clutch: &Clutch) -> bool {
    *clutch == Clutch::default()
}

fn is_default_gearbox(gearbox: &Gearbox) -> bool {
    *gearbox == Gearbox::default()
}

impl Drivetrain {
    /// Its axles over `wheels`: those it names, or the driven wheels grouped by their place
    /// along the vehicle (their `position`'s third part: two driven wheels at the same place
    /// on one axle), each with the differential it names or an open one. A driven wheel
    /// that is on no axle it names, a wheel of two axles, a wheel without `drive`, three on
    /// one place or a transfer case with one axle is refused by name.
    pub fn axles_over(&self, wheels: &[Wheel]) -> Result<Vec<Axle>, WorldError> {
        let ctx = Ctx::WORLD;
        if wheels.is_empty() {
            return Err(ctx.invalid(
                "vehicle.drivetrain.axles",
                "a vehicle without wheels",
                "a drivetrain drives wheels: give the vehicle at least one wheel with drive \
                 true, or leave the drivetrain out",
            ));
        }
        let axles = match &self.axles {
            Some(given) => {
                if given.is_empty() || given.len() > AXLES_MAX {
                    return Err(ctx.invalid(
                        "vehicle.drivetrain.axles",
                        format!("{} axles", given.len()),
                        format!(
                            "it must hold 1 to {AXLES_MAX} axles, each the wheel or the two \
                             wheels it drives, such as [{{\"wheels\": [2, 3]}}]; left out, every \
                             wheel with drive true, those at the same place on one axle"
                        ),
                    ));
                }
                given.clone()
            }
            None => {
                let mut grouped: Vec<Axle> = Vec::new();
                for (index, wheel) in wheels.iter().enumerate() {
                    if !wheel.drive {
                        continue;
                    }
                    match grouped.iter_mut().find(|axle| {
                        axle.wheels
                            .first()
                            .and_then(|first| wheels.get(*first))
                            .is_some_and(|first| first.position[2] == wheel.position[2])
                    }) {
                        Some(axle) => axle.wheels.push(index),
                        None => grouped.push(Axle {
                            wheels: vec![index],
                            differential: Differential::default(),
                        }),
                    }
                }
                grouped
            }
        };
        if axles.is_empty() {
            return Err(ctx.invalid(
                "vehicle.drivetrain.axles",
                "none",
                "a drivetrain needs at least one driven axle: give axles, or drive true on the \
                 wheels it drives, such as wheels [{\"position\": [0.8, 0, 1.3], \"drive\": \
                 true}]"
                    .to_string(),
            ));
        }
        let mut on: Vec<Option<usize>> = vec![None; wheels.len()];
        for (index, axle) in axles.iter().enumerate() {
            let at = |field: &str| format!("vehicle.drivetrain.axles[{index}].{field}");
            if axle.wheels.is_empty() || axle.wheels.len() > 2 {
                return Err(ctx.invalid(
                    at("wheels"),
                    format!("{} wheels", axle.wheels.len()),
                    "an axle drives one wheel or two: the places of its wheels in wheels, such \
                     as [2, 3]"
                        .to_string(),
                ));
            }
            for (side, &wheel) in axle.wheels.iter().enumerate() {
                if wheel >= wheels.len() {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{side}]")),
                        wheel,
                        format!(
                            "it must be the place of a wheel, below the vehicle's {} wheels: \
                             give 0 to {}",
                            wheels.len(),
                            wheels.len().saturating_sub(1)
                        ),
                    ));
                }
                if !wheels.get(wheel).is_some_and(|driven| driven.drive) {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{side}]")),
                        wheel,
                        format!(
                            "wheel {wheel} is on no engine's side: a wheel an axle names \
                             has drive true; give drive true on wheels[{wheel}] or name \
                             another"
                        ),
                    ));
                }
                if let Some(Some(other)) = on.get(wheel) {
                    return Err(ctx.invalid(
                        at(&format!("wheels[{side}]")),
                        wheel,
                        format!(
                            "wheel {wheel} is already on axles[{other}]: a wheel is on at most \
                             one axle"
                        ),
                    ));
                }
                if let Some(slot) = on.get_mut(wheel) {
                    *slot = Some(index);
                }
            }
            axle.differential
                .validate(ctx, &|field| at(&format!("differential.{field}")))?;
        }
        for (index, wheel) in wheels.iter().enumerate() {
            if wheel.drive && on.get(index).copied().flatten().is_none() {
                return Err(ctx.invalid(
                    "vehicle.drivetrain.axles",
                    format!("{index} driven wheels, wheel {index} on no axle"),
                    format!(
                        "wheel {index} has drive true and is on no axle the drivetrain names: \
                         name it in an axle's wheels, or give drive false"
                    ),
                ));
            }
        }
        if let Some(transfer) = &self.transfer {
            if axles.len() < 2 {
                return Err(ctx.invalid(
                    "vehicle.drivetrain.transfer",
                    "a transfer case",
                    format!(
                        "it needs two axles or more to share between, and the drivetrain has \
                         {}: give axles for the front and the rear wheels, or leave transfer out",
                        axles.len()
                    ),
                ));
            }
            transfer.validate(ctx, &|field| format!("vehicle.drivetrain.transfer.{field}"))?;
        }
        Ok(axles)
    }

    /// Its own numbers, each within its range, and its axles over `wheels`.
    pub(crate) fn validate(&self, ctx: Ctx, wheels: &[Wheel]) -> Result<(), WorldError> {
        self.engine.validate(ctx)?;
        let idle = self.engine.idle_rpm_or_first();
        let limiter = self.engine.limiter_rpm_or_last();
        self.clutch.validate(ctx)?;
        self.gearbox.validate(ctx, idle, limiter)?;
        self.axles_over(wheels)?;
        Ok(())
    }
}

/// The brakes as a torque on each wheel: sized by a torque and split by a bias, with a
/// handbrake on the wheels it names. Without this block the brakes are `brake_force_n`,
/// a force split evenly over the wheels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Brakes {
    /// The brake torque of a front wheel at `brake` 1, newton-metres, 1 to
    /// [`BRAKE_TORQUE_MAX_NM`]; a wheel that is not a front one gets its share of the rest
    /// by the bias. Left out: [`BRAKE_TORQUE_DEFAULT_NM`]. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torque_nm: Option<f64>,
    /// The share of the whole brake torque the front wheels take, [`BRAKE_BIAS_MIN`] to
    /// [`BRAKE_BIAS_MAX`] (0.65 a car's: the front locks first under a nose dive). Left
    /// out: 0.5, even. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bias: Option<f64>,
    /// The front wheels by their places in `wheels`; needed when the bias is not 0.5. Left
    /// out: none. Written only when given.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub front_wheels: Vec<usize>,
    /// The wheels the handbrake holds, by their places in `wheels`. Left out: the wheels
    /// furthest back, as they are without the block. Written only when given.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub handbrake_wheels: Vec<usize>,
    /// The handbrake's torque on each of its wheels at `handbrake` 1, newton-metres, 0 to
    /// [`BRAKE_TORQUE_MAX_NM`]. Left out: twice the brake's `torque_nm`, enough to lock the
    /// rear tyres on dry ground. Written only when given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handbrake_torque_nm: Option<f64>,
    /// Whether the vehicle has a parking brake (since 2026-12-22;
    /// `docs/design/vehicle-dynamics.md`, *The parking brake*): it comes on when the last
    /// driver gets out and stays on until a driver gives throttle or works the handbrake, or
    /// a command lets it go (`vehicle.park`), so the vehicle stays where it was left. `false`
    /// for a trailer, or a vehicle a game wants to roll: nothing comes on by itself, and
    /// `vehicle.park` is refused for it. Left out: true. Written only when false.
    #[serde(default = "yes")]
    #[serde(skip_serializing_if = "is_true")]
    pub parking_brake: bool,
}

impl Default for Brakes {
    /// Every number left out, and a parking brake.
    fn default() -> Self {
        Self {
            torque_nm: None,
            bias: None,
            front_wheels: Vec::new(),
            handbrake_wheels: Vec::new(),
            handbrake_torque_nm: None,
            parking_brake: true,
        }
    }
}

/// Whether a flag is on: a flag that is on by default is written only when off.
fn is_true(set: &bool) -> bool {
    *set
}

/// The default of a flag that is on.
fn yes() -> bool {
    true
}

impl Brakes {
    /// Whether the vehicle has a parking brake ([`Brakes::parking_brake`]).
    pub fn has_parking_brake(&self) -> bool {
        self.parking_brake
    }

    /// The brake torque of a front wheel at full brake, newton-metres.
    pub fn torque_nm_or_default(&self) -> f64 {
        self.torque_nm.unwrap_or(BRAKE_TORQUE_DEFAULT_NM)
    }

    /// The front's share of the brakes.
    pub fn bias_or_default(&self) -> f64 {
        self.bias.unwrap_or(BRAKE_BIAS_DEFAULT)
    }

    /// The handbrake's torque on each of its wheels at full handbrake, newton-metres.
    pub fn handbrake_torque_nm_or_default(&self) -> f64 {
        self.handbrake_torque_nm
            .unwrap_or_else(|| BRAKE_HANDBRAKE_SHARE * self.torque_nm_or_default())
    }

    /// The front wheels, by their places: those the block names or, named none, those that
    /// steer among `steers` (each wheel's `steer`); none where neither says.
    pub fn front_over<'a>(&'a self, steers: &[bool]) -> std::borrow::Cow<'a, [usize]> {
        if !self.front_wheels.is_empty() {
            return std::borrow::Cow::Borrowed(self.front_wheels.as_slice());
        }
        if !steers.iter().any(|steer| *steer) {
            return std::borrow::Cow::Borrowed(&[]);
        }
        std::borrow::Cow::Owned(
            steers
                .iter()
                .enumerate()
                .filter(|(_, steer)| **steer)
                .map(|(index, _)| index)
                .collect(),
        )
    }

    /// The wheels the handbrake holds, by their places: those the block names or, named
    /// none, those furthest back among `zs` (each wheel's z), as the handbrake acts without
    /// the block. Two at the same z are both furthest back.
    pub fn handbrake_over<'a>(&'a self, zs: &[f64]) -> std::borrow::Cow<'a, [usize]> {
        if !self.handbrake_wheels.is_empty() {
            return std::borrow::Cow::Borrowed(self.handbrake_wheels.as_slice());
        }
        let back = zs.iter().copied().fold(None::<f64>, |most, z| {
            Some(match most {
                Some(most) if most > z => most,
                _ => z,
            })
        });
        std::borrow::Cow::Owned(
            zs.iter()
                .enumerate()
                .filter(|(_, z)| back.is_some_and(|most| **z == most))
                .map(|(index, _)| index)
                .collect(),
        )
    }

    /// The brake torque of wheel `index` at `brake` 1, newton-metres, among `wheels` wheels
    /// whose front ones are `front` ([`Brakes::front_over`]): a front wheel's is the torque,
    /// each of the others gets the rest of the whole split evenly between them, so the front
    /// takes its share. With no front wheels every wheel gets the same.
    pub fn torque_at(&self, index: usize, wheels: usize, front: &[usize]) -> f64 {
        let torque = self.torque_nm_or_default();
        let count = front.len();
        if count == 0 || count >= wheels {
            return torque;
        }
        if front.contains(&index) {
            torque
        } else {
            let bias = self.bias_or_default().clamp(BRAKE_BIAS_MIN, BRAKE_BIAS_MAX);
            // The front takes `bias` of the whole; with a front torque of `torque` each
            // the whole is `torque x front / bias`.
            torque * ((1.0 - bias) / bias) * (count as f64 / (wheels - count) as f64)
        }
    }

    /// Its own numbers, each within its range, and its wheels places in a vehicle of
    /// `wheels`, none twice.
    pub(crate) fn validate(&self, ctx: Ctx, wheels: &[Wheel]) -> Result<(), WorldError> {
        let steers: Vec<bool> = wheels.iter().map(|wheel| wheel.steer).collect();
        let wheels = wheels.len();
        if let Some(v) = self.torque_nm {
            ctx.range(
                || "vehicle.brakes.torque_nm".to_string(),
                v,
                BRAKE_TORQUE_MIN_NM,
                BRAKE_TORQUE_MAX_NM,
                " newton-metres",
            )?;
        }
        let bias = self.bias_or_default();
        if let Some(v) = self.bias {
            ctx.range(
                || "vehicle.brakes.bias".to_string(),
                v,
                BRAKE_BIAS_MIN,
                BRAKE_BIAS_MAX,
                " (the front's share of the whole)",
            )?;
        }
        if (bias - 0.5).abs() > 1.0e-12 && self.front_over(&steers).is_empty() {
            return Err(ctx.invalid(
                "vehicle.brakes.front_wheels",
                "none",
                format!(
                    "a bias of {bias} needs the front wheels: give their places in wheels, \
                     such as [0, 1], or steer them, or leave the bias at 0.5 for brakes split \
                     evenly"
                ),
            ));
        }
        for (name, list) in [
            ("front_wheels", &self.front_wheels),
            ("handbrake_wheels", &self.handbrake_wheels),
        ] {
            for (side, &wheel) in list.iter().enumerate() {
                if wheel >= wheels {
                    return Err(ctx.invalid(
                        format!("vehicle.brakes.{name}[{side}]"),
                        wheel,
                        format!(
                            "it must be the place of a wheel, below the vehicle's {wheels} \
                             wheels: give 0 to {}",
                            wheels.saturating_sub(1)
                        ),
                    ));
                }
                if list.iter().take(side).any(|named| *named == wheel) {
                    return Err(ctx.invalid(
                        format!("vehicle.brakes.{name}[{side}]"),
                        wheel,
                        format!("wheel {wheel} is named twice; give each wheel once"),
                    ));
                }
            }
        }
        if let Some(v) = self.handbrake_torque_nm {
            ctx.range(
                || "vehicle.brakes.handbrake_torque_nm".to_string(),
                v,
                0.0,
                BRAKE_TORQUE_MAX_NM,
                " newton-metres",
            )?;
        }
        Ok(())
    }
}

/// The notation of a differential in the parameters' documentation.
pub const DIFFERENTIAL_DOC: &str = "{kind: open | locked | limited_slip, bias_ratio?, lockable?}";
/// The notation of the drivetrain in the parameters' documentation.
pub const DRIVETRAIN_DOC: &str = "{engine: {torque_curve: [{rpm, torque_nm}], idle_rpm?, \
     limiter_rpm?, inertia_kg_m2?, braking_nm?}, clutch: {torque_nm?}, gearbox: {ratios?, \
     reverse?, final_drive?, mode?, shift_up_rpm?, shift_down_rpm?, shift_time_s?}, axles?: \
     [{wheels, differential?}], transfer?}";
/// The notation of the brakes in the parameters' documentation.
pub const BRAKES_DOC: &str = "{torque_nm?, bias?, front_wheels?, handbrake_wheels?, \
     handbrake_torque_nm?, parking_brake?}";
