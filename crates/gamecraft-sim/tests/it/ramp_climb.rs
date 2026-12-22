//! A dumper climbs a site ramp under `ai.drive` (`docs/design/ai.md`, *Driving*): the
//! Spoilbank check "can a loaded dumper drive up the pit's ring road?" from data alone, with
//! Spoilbank's own dumper (`examples/spoilbank/tools/machines.py`: a 12 t machine whose
//! `body` tool holds 12 m³) on a ramp of one in twelve, 80 m long, with a flat run-up. The
//! order drives it to a point on the flat top; it must get there in a time its power and its
//! mass bound, never roll back more than half a metre, keep its load, and stop within the
//! order's tolerance of its point. Four cases: empty or laden to capacity, on firm gravel or
//! on loose soil 0.3 m deep over the ramp.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::{DRIVE_ARRIVE_M, DT, Sim};
use gamecraft_world::joint::{Revolute, RotaryActuator};
use gamecraft_world::{
    Axle, Body, Brakes, Clutch, Collision, Component, Differential, DifferentialKind, Drivetrain,
    Engine, EntityDraft, EntityId, Gearbox, GearboxMode, Joint, JointKind, Layers, Material, Seat,
    Shape, ShapeKind, SoftGround, SoilLoad, Surface, Terrain, TerrainEdit, TerrainLayer,
    TerrainSource, Tool, TorquePoint, Vehicle, Wheel, World,
};

// ---------------------------------------------------------------- the site

/// The grade of the ramp: one in twelve, Spoilbank's at its steepest (`quarry.py`:
/// `ring_points`, "every piece turns the same and drops the same, so its grade is the same
/// (under a twelfth)").
const GRADE: f64 = 1.0 / 12.0;
/// The ramp from its foot to its top edge, metres along the ground.
const RAMP_M: f64 = 80.0;
/// The rise of the ramp, metres.
const RISE_M: f64 = RAMP_M * GRADE;
/// The flat run-up before the foot of the ramp, and how far onto the flat top the goal is.
const RUN_UP_M: f64 = 40.0;
const ON_TOP_M: f64 = 8.0;
/// The width of the ramp and of the flat top, metres: the haul road's (`quarry.py`,
/// `road_commands`).
const ROAD_M: f64 = 8.0;
/// The site's cell, metres: Spoilbank's (`quarry.py`: `CELL_M`).
pub(crate) const CELL_M: f64 = 2.0;
/// The site's side, metres.
pub(crate) const SIZE_M: f64 = 512.0;

/// The firm ground: the engine's `gravel`, the material of Spoilbank's ground and of the
/// paint along its roads (`quarry.py`: `terrain_command`, `paint_commands`). A tyre keeps
/// 0.6 of its grip and pays 0.025 of its weight to roll.
pub(crate) const GRAVEL: &str = "gravel";
/// Loose soil 0.3 m deep: the earth's loose softness, in full. On the line that has soil
/// under a wheel (`feat/loose-soil`), a layer as deep as `SOIL_LOOSE_DEPTH_M` (0.3 m) is all
/// the soil's and none of the ground's, and the earth's loose row there is the engine's mud
/// (`SoftGround::MUD`, Wong's sandy loam at 15 %). This line has no soil under a wheel, so
/// the ramp is painted with a surface of that row: the same sinkage, the same rut, the same
/// cap on grip.
const LOOSE_EARTH: &str = "loose_earth";
/// The collision layer of a machine's parts, as the pack's (`machines.py`: `MACHINE_LAYER`).
pub(crate) const MACHINE: &str = "machine";

// ---------------------------------------------------------------- the dumper

// Spoilbank's dumper, number for number from `examples/spoilbank/tools/machines.py` on
// `feat/spoilbank-real` (d3eb404): `dumper()` for the small dumper, `machine()` for its
// chassis and vehicle, `diesel()` for its drivetrain, `wheel()` and `mount()` for a wheel.
// `joint_load.rs` builds the same dumper from them.
/// `DUMPER_MASS_KG`: the machine with its body, empty.
pub(crate) const MASS_KG: f64 = 12_000.0;
/// `body_kg` of the small dumper: its bed, which hangs on the chassis by a hinge.
pub(crate) const BODY_KG: f64 = 1_500.0;
/// `DUMPER_CAPACITY_M3`: what the body holds.
pub(crate) const CAPACITY_M3: f64 = 12.0;
/// The density of the engine's earth, kilograms per cubic metre (`gamecraft-world`'s
/// `Soil::EARTH`).
pub(crate) const EARTH_KG_M3: f64 = 1500.0;
/// The tyres' radii, the strut's rest length, the track and where the axles stand
/// (`(front_r, rear_r, rest)`, `track`, `z_front`, `z_rear`).
pub(crate) const FRONT_R_M: f64 = 0.7;
const REAR_R_M: f64 = 0.85;
pub(crate) const REST_M: f64 = 0.5;
const TRACK_M: f64 = 1.3;
pub(crate) const Z_FRONT_M: f64 = -2.1;
pub(crate) const Z_REAR_M: f64 = 1.9;
/// `mount(front_r, rest, base)` and `mount(rear_r, rest, base)`, rounded as `r3` does.
pub(crate) const MOUNT_FRONT_M: f64 = 0.58;
const MOUNT_REAR_M: f64 = 0.73;
/// The chassis box `[x, y, z]`, and the body's: `[bed_w, floor, bed_len]` at `DUMPER_BODY_Z`.
pub(crate) const CHASSIS: [f64; 3] = [2.6, 1.3, 6.4];
pub(crate) const BED: [f64; 3] = [2.9, 0.25, 3.6];
pub(crate) const BED_Z_M: f64 = 1.2;
/// A spring and a damper for each kilogram of the chassis: `STIFFNESS x carries` and
/// `DAMPING x carries`, with `carries = mass_kg / chassis_kg`.
const STIFFNESS_PER_KG: f64 = 40.0;
const DAMPING_PER_KG: f64 = 5.714;
/// `anti_roll`: `ANTI_ROLL x STIFFNESS x chassis_kg` on each axle.
const ANTI_ROLL_N_PER_M: f64 = 110_250.0;
/// The diesel: its curve `[[600, 620], [1200, 1150], [1800, 1180], [2200, 820]]`, its idle the
/// first speed and its limiter the last, a flywheel of 3.2 kg·m² that brakes by 250 N·m, a
/// clutch of 3000 N·m, four gears over a final drive of 9.5 that shift up at 2000 rpm and
/// down at 1000.
const CURVE: [(f64, f64); 4] = [
    (600.0, 620.0),
    (1200.0, 1150.0),
    (1800.0, 1180.0),
    (2200.0, 820.0),
];
const INERTIA_KG_M2: f64 = 3.2;
const ENGINE_BRAKING_NM: f64 = 250.0;
const CLUTCH_NM: f64 = 3000.0;
const RATIOS: [f64; 4] = [2.5, 1.8, 1.35, 1.15];
const FINAL_DRIVE: f64 = 9.5;
const SHIFT_UP_RPM: f64 = 2000.0;
const SHIFT_DOWN_RPM: f64 = 1000.0;
const DIFF_BIAS: f64 = 2.0;
/// The brakes: 11 500 N·m with 0.6 to the front, the handbrake on the rear wheels.
const BRAKE_NM: f64 = 11_500.0;
const BRAKE_BIAS: f64 = 0.6;
/// The vehicle's own: a lock of 30 degrees, a drag of 1.5, a rolling resistance of 0.03 (the
/// ground's own stands in for it), 16 substeps and a reach of 4.5 m.
const MAX_STEER_DEG: f64 = 30.0;
const DRAG: f64 = 1.5;
const ROLLING: f64 = 0.03;
const SUBSTEPS: u32 = 16;
/// A wheel's tyre: 270 kg, 250 kPa, a width of 0.8 radii (0.56 and 0.68 m), a sidewall of
/// 0.45 radii (0.315 and 0.383 m), a peak friction of 1.4, a reference load of a quarter of
/// the weight (29 430 N) and 13 newtons per radian for each of it (382 590 N/rad).
pub(crate) const WHEEL_KG: f64 = 270.0;
pub(crate) const TYRE_KPA: f64 = 250.0;
const PEAK_FRICTION: f64 = 1.4;
const REFERENCE_LOAD_N: f64 = 29_430.0;
const CORNERING_N_PER_RAD: f64 = 382_590.0;
/// The driver's seat and where it is left (`seat(...)`).
const SEAT_AT: [f64; 3] = [-0.65, 1.3, -2.1];
const SEAT_EXIT: [f64; 3] = [-3.6, 0.0, 0.4];
/// The body's hinge: about x through a point 0.1 m above its floor and 0.05 m inside its
/// tail, to the chassis's rear end, from 0 to 60 degrees, tipped by 40 000 N·m at 15 a
/// second.
const HINGE_LIMITS_DEG: [f64; 2] = [0.0, 60.0];
const HINGE_SPEED_DPS: f64 = 15.0;
const HINGE_TORQUE_NM: f64 = 40_000.0;

/// What a case changes of the dumper's data: the pack's numbers unless said.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Tuning {
    /// Another pressure in its tyres, kilopascals: the pack's own ([`TYRE_KPA`]) when `None`.
    pub(crate) tyre_pressure_kpa: Option<f64>,
}

/// The ground under the wheels of the case: firm, or the ramp under loose soil.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ground {
    Gravel,
    LooseEarth,
}

/// Names `material` in the world, as a material the ground and a solid may be made of.
pub(crate) fn define_material(world: &mut World, name: &str) {
    world.materials.insert(
        name.to_owned(),
        Material {
            resistance_mpa: 100.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
}

/// The site: level gravel, a ramp of one in twelve from `[0, 0]` to the top edge at
/// `[0, -RAMP_M]`, `ROAD_M` wide with round ends, and a level top beyond it, as terrain
/// edits make Spoilbank's roads. With `loose` the ramp is painted with loose earth.
fn site(ground: Ground) -> World {
    let cell_m = CELL_M;
    let mut world = World::new("ramp-climb", 11);
    world.physics = Some(Layers {
        layers: vec![MACHINE.to_owned()],
        ..Layers::default()
    });
    define_material(&mut world, GRAVEL);
    // A layer of loose earth over the gravel, the first layer, which covers whatever is
    // not painted.
    let mut layers = Vec::new();
    if ground == Ground::LooseEarth {
        define_material(&mut world, LOOSE_EARTH);
        world.surfaces.insert(
            LOOSE_EARTH.to_owned(),
            Surface::soft(0.6, 0.02, SoftGround::MUD),
        );
        layers.push(TerrainLayer {
            name: GRAVEL.to_owned(),
            color: [0.46, 0.4, 0.33],
            roughness: 0.9,
            material: None,
            made_of: Some(GRAVEL.to_owned()),
        });
        layers.push(TerrainLayer {
            name: LOOSE_EARTH.to_owned(),
            color: [0.48, 0.37, 0.25],
            roughness: 0.95,
            material: None,
            made_of: Some(LOOSE_EARTH.to_owned()),
        });
    }
    let mut edits = vec![
        TerrainEdit::Ramp {
            from: [0.0, 0.0],
            to: [0.0, -RAMP_M],
            width_m: ROAD_M,
            from_height_m: 0.0,
            to_height_m: RISE_M,
            strength: 1.0,
            falloff: 0.0,
        },
        TerrainEdit::Flatten {
            center: [0.0, -RAMP_M - ON_TOP_M - 16.0],
            radius_m: 24.0,
            height_m: RISE_M,
            strength: 1.0,
            falloff: 0.0,
        },
    ];
    if ground == Ground::LooseEarth {
        // The ramp's whole surface: discs of the road's half diagonal, a road's width apart.
        let reach = (ROAD_M / 2.0) * 2.0f64.sqrt();
        let mut z = -4.0;
        while z > -RAMP_M {
            edits.push(TerrainEdit::Paint {
                layer: LOOSE_EARTH.to_owned(),
                center: [0.0, z],
                radius_m: reach,
                strength: 1.0,
                falloff: 0.0,
            });
            z -= 8.0;
        }
    }
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: layers.into(),
        paint_rules: Vec::new().into(),
        edits: edits.into(),
        material: Some(GRAVEL.to_owned()),
    });
    world
}

/// The collider of a machine's part: it meets the ground and not the machine's other parts.
fn machine_part() -> Component {
    Component::Collision(Collision {
        layer: Some(MACHINE.to_owned()),
        collides_with: Some(vec!["default".to_owned()]),
    })
}

/// The small dumper's drivetrain (`machines.py`: `diesel(curve, 3.2, [2.5, 1.8, 1.35,
/// 1.15], 9.5)`): all four wheels driven, over limited-slip differentials of bias 2 on both
/// axles and between them.
fn drivetrain() -> Drivetrain {
    let ratios = RATIOS.to_vec();
    let limited = || Differential {
        kind: DifferentialKind::LimitedSlip,
        bias_ratio: Some(DIFF_BIAS),
        lockable: false,
    };
    Drivetrain {
        engine: Engine {
            torque_curve: CURVE
                .iter()
                .map(|&(rpm, torque_nm)| TorquePoint { rpm, torque_nm })
                .collect(),
            idle_rpm: Some(CURVE[0].0),
            limiter_rpm: Some(CURVE[CURVE.len() - 1].0),
            inertia_kg_m2: Some(INERTIA_KG_M2),
            braking_nm: Some(ENGINE_BRAKING_NM),
        },
        clutch: Clutch {
            torque_nm: Some(CLUTCH_NM),
        },
        gearbox: Gearbox {
            ratios,
            reverse: None,
            final_drive: Some(FINAL_DRIVE),
            mode: GearboxMode::Automatic,
            shift_up_rpm: Some(SHIFT_UP_RPM),
            shift_down_rpm: Some(SHIFT_DOWN_RPM),
            shift_time_s: None,
        },
        axles: Some(vec![
            Axle {
                wheels: vec![0, 1],
                differential: limited(),
            },
            Axle {
                wheels: vec![2, 3],
                differential: limited(),
            },
        ]),
        transfer: Some(limited()),
    }
}

/// One of the dumper's wheels (`machines.py`: `wheel(...)` with `mass_kg`, at the height
/// `mount` gives): its tyre, its spring and its damper, driven, steering in front.
fn dumper_wheel(x: f64, front: bool, tuning: Tuning) -> Wheel {
    let (radius, mount) = if front {
        (FRONT_R_M, MOUNT_FRONT_M)
    } else {
        (REAR_R_M, MOUNT_REAR_M)
    };
    Wheel {
        radius_m: radius,
        suspension_m: REST_M,
        stiffness: STIFFNESS_PER_KG,
        damping: DAMPING_PER_KG,
        drive: true,
        steer: front,
        wheel_mass_kg: Some(WHEEL_KG),
        tyre_pressure_kpa: tuning.tyre_pressure_kpa.or(Some(TYRE_KPA)),
        tyre_width_m: Some((0.8 * radius).min(2.0)),
        tyre_sidewall_m: Some(0.45 * radius),
        peak_friction: Some(PEAK_FRICTION),
        reference_load_n: Some(REFERENCE_LOAD_N),
        cornering_stiffness_n_per_rad: Some(CORNERING_N_PER_RAD),
        ..Wheel::at([x, mount, if front { Z_FRONT_M } else { Z_REAR_M }])
    }
}

/// Spoilbank's dumper with its driver's seat, facing -z, its base at `at`: the chassis and
/// the bed hinged at its tail, with `load_m3` of earth in the body. Its ids.
pub(crate) fn dumper(
    world: &mut World,
    at: [f64; 3],
    load_m3: f64,
    tuning: Tuning,
) -> (EntityId, EntityId) {
    let mut seat = Seat::at("driver", SEAT_AT, SEAT_EXIT);
    seat.role = "driver".to_owned();
    let chassis = world
        .add_entity(EntityDraft {
            name: "Dumper".into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CHASSIS,
                    ..Shape::default()
                }),
                Component::Body(Body {
                    mass_kg: Some(MASS_KG - BODY_KG),
                    centre_of_mass_offset_m: [0.0, -0.3, 0.0],
                    ..Body::default()
                }),
                machine_part(),
                Component::Vehicle(Vehicle {
                    wheels: vec![
                        dumper_wheel(-TRACK_M, true, tuning),
                        dumper_wheel(TRACK_M, true, tuning),
                        dumper_wheel(-TRACK_M, false, tuning),
                        dumper_wheel(TRACK_M, false, tuning),
                    ],
                    max_steer_deg: MAX_STEER_DEG,
                    rolling_resistance: ROLLING,
                    drag: DRAG,
                    seats: vec![seat],
                    enter_reach_m: 4.5,
                    wheel_substeps: SUBSTEPS,
                    anti_roll: vec![
                        gamecraft_world::AntiRollBar {
                            wheels: [0, 1],
                            n_per_m: ANTI_ROLL_N_PER_M,
                        },
                        gamecraft_world::AntiRollBar {
                            wheels: [2, 3],
                            n_per_m: ANTI_ROLL_N_PER_M,
                        },
                    ],
                    drivetrain: Some(drivetrain()),
                    brakes: Some(Brakes {
                        torque_nm: Some(BRAKE_NM),
                        bias: Some(BRAKE_BIAS),
                        front_wheels: Vec::new(),
                        handbrake_wheels: vec![2, 3],
                        handbrake_torque_nm: None,
                        parking_brake: true,
                    }),
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let half = BED[2] / 2.0;
    let top = CHASSIS[1];
    let mut tool = Tool::body([[-BED[0] / 2.0, 0.1, half], [BED[0] / 2.0, 0.1, half]]);
    tool.capacity_m3 = Some(CAPACITY_M3);
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: BED,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(BODY_KG)),
        machine_part(),
        Component::Joint(Joint {
            anchor: [0.0, 0.1, half - 0.05],
            other_anchor: Some([0.0, top + 0.1, BED_Z_M + half - 0.05]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [1.0, 0.0, 0.0],
                    limits_deg: Some(HINGE_LIMITS_DEG),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: HINGE_SPEED_DPS,
                        max_torque_nm: HINGE_TORQUE_NM,
                        accel_dps2: None,
                    }),
                }),
                chassis,
            )
        }),
        Component::Tool(tool),
    ];
    if load_m3 > 0.0 {
        components.push(Component::Load(SoilLoad::new(load_m3, "earth", None)));
    }
    let bed = world
        .add_entity(EntityDraft {
            name: "Dumper body".into(),
            position: [at[0], at[1] + top, at[2] + BED_Z_M],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (chassis, bed)
}

// ---------------------------------------------------------------- the bound

/// The engine's rated power, watts: the greatest torque times angular speed on its curve.
fn rated_power_w() -> f64 {
    CURVE
        .iter()
        .map(|&(rpm, torque_nm)| torque_nm * rpm * core::f64::consts::TAU / 60.0)
        .fold(0.0, f64::max)
}

/// The dumper's pull in first gear from a standstill, newtons, closed form: the engine's
/// torque where its clutch holds it on a launch (the speed of its curve's greatest torque,
/// at most two and a half times the idle: 1500 rpm, 1165 N·m), through first gear and the
/// final drive, the same share to each axle and so over each axle's tyre at its radius.
fn launch_pull_n() -> f64 {
    let launch_rpm = CURVE[CURVE.len() - 2].0.min(2.5 * CURVE[0].0);
    let torque_nm = CURVE
        .windows(2)
        .find_map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            (launch_rpm >= a.0 && launch_rpm <= b.0)
                .then(|| a.1 + (launch_rpm - a.0) / (b.0 - a.0) * (b.1 - a.1))
        })
        .unwrap_or(CURVE[0].1);
    torque_nm * RATIOS[0] * FINAL_DRIVE * (1.0 / FRONT_R_M + 1.0 / REAR_R_M) / 2.0
}

/// The least work of the way from the start to the goal, joules: the mass raised over the
/// ramp, and the rolling resistance of firm gravel (0.025 of the weight, the engine's
/// surface) over the whole way.
fn work_j(mass_kg: f64) -> f64 {
    let way_m = RUN_UP_M + RAMP_M + ON_TOP_M;
    mass_kg * 9.81 * (RISE_M + 0.025 * way_m)
}

/// The time bound, seconds, closed form: the way over the speed of the order, plus three
/// times the ideal time, the work over the rated power.
///
/// ```text
/// t_max = s / v_order + 3 * m * g * (h + 0.025 * s) / P_rated
/// ```
///
/// The first term no run beats: the order never lets the machine go faster than it asks. The
/// second is what the engine and the mass allow: three times, because an engine does not
/// work at its rated power from a standstill (in first gear its power grows with its speed
/// until the gear's force meets it), on the grade it works near its peak only around its
/// best point, and the stop at the top throws its kinetic energy away.
fn bound_s(mass_kg: f64, speed_mps: f64) -> f64 {
    let way_m = RUN_UP_M + RAMP_M + ON_TOP_M;
    way_m / speed_mps + 3.0 * work_j(mass_kg) / rated_power_w()
}

// ---------------------------------------------------------------- the run

/// What a run came to.
#[derive(Debug)]
struct Outcome {
    /// The tick the dumper's base passed the ramp's top edge.
    top_tick: Option<u64>,
    /// The tick the order was over (`arrived`), and whether it gave up.
    arrived_tick: Option<u64>,
    gave_up: bool,
    /// The most it rolled back after its furthest point so far, metres.
    rollback_m: f64,
    /// How far it was from the goal and how fast it went when the run ended.
    distance_m: f64,
    speed_mps: f64,
    /// The deepest a wheel sank, metres, and the most the rut's compaction held it back,
    /// newtons.
    sinkage_m: f64,
    compaction_n: f64,
    /// The most its wheels pulled on the ramp and the mean the rut took of them there while
    /// it rolled, newtons (read of a run; what it can pull is [`launch_pull_n`]), and where
    /// along the way (metres driven from the start) it stood when the run ended.
    pull_peak_n: f64,
    rut_mean_n: f64,
    stopped_m: f64,
    /// Whether a tyre came down on its rim.
    on_rim: bool,
}

/// Drives the dumper from the start, under `ai.drive` to the goal on the top at
/// `speed_mps`, for at most `bound` seconds; every tick its load must be what it was and
/// nothing may reach the ground. A line of what it did is printed every half second.
fn climb(ground: Ground, laden: bool, speed_mps: f64, tuning: Tuning) -> Outcome {
    let load_m3 = if laden { CAPACITY_M3 } else { 0.0 };
    let mut world = site(ground);
    // Where the machine stands for its tyres to just touch the ground on its springs at
    // rest: it sags onto them under its own weight and nothing drops.
    let (machine, bed) = dumper(
        &mut world,
        [0.0, FRONT_R_M + REST_M - MOUNT_FRONT_M, RUN_UP_M],
        load_m3,
        tuning,
    );
    let driver = crate::common::add_character(&mut world, [-2.0, 0.0, RUN_UP_M + Z_FRONT_M]);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.enter(driver, machine, Some("driver")).unwrap();
    let goal = [0.0, -RAMP_M - ON_TOP_M];
    sim.set_drive(driver, Some(goal), Some(speed_mps)).unwrap();
    let mass_kg = if laden {
        MASS_KG + CAPACITY_M3 * EARTH_KG_M3
    } else {
        MASS_KG
    };
    let bound_ticks = (bound_s(mass_kg, speed_mps) / DT).ceil() as u64;
    let mut outcome = Outcome {
        top_tick: None,
        arrived_tick: None,
        gave_up: false,
        rollback_m: 0.0,
        distance_m: f64::INFINITY,
        speed_mps: f64::NAN,
        sinkage_m: 0.0,
        compaction_n: 0.0,
        pull_peak_n: 0.0,
        rut_mean_n: 0.0,
        stopped_m: f64::NAN,
        on_rim: false,
    };
    // What the rut took on the ramp, newton-seconds, over the seconds it rolled there.
    let mut rut_on_ramp_ns = 0.0f64;
    let mut rolled_on_ramp_s = 0.0f64;
    let mut best_progress = 0.0f64;
    // What the ruts took since the last line, newton-seconds, and how far it rolled.
    let mut rut_ns = 0.0f64;
    let mut since_z = RUN_UP_M;
    let mut tick = 0u64;
    while tick < bound_ticks {
        sim.step(1);
        tick += 1;
        let z = sim.world().entity(machine).unwrap().position[2];
        let progress = RUN_UP_M - z;
        if progress > best_progress {
            best_progress = progress;
        } else {
            outcome.rollback_m = outcome.rollback_m.max(best_progress - progress);
        }
        if outcome.top_tick.is_none() && z <= -RAMP_M {
            outcome.top_tick = Some(tick);
        }
        let load = sim.world().entity(bed).unwrap().load();
        let volume = load.map_or(0.0, |load| load.volume_m3);
        assert!(
            volume == load_m3,
            "tick {tick}: the body holds {volume} m3, not {load_m3}"
        );
        let (_, fill, _) = sim.world().soil_volumes().unwrap();
        assert_eq!(fill, 0.0, "tick {tick}: soil reached the ground");
        let read = sim.tool(bed).unwrap();
        assert_eq!(read.dumped_m3, 0.0, "tick {tick}: the body let go");
        // On the grade the body leans with its machine, 4.76 degrees; far from the 35 at
        // which it would let its load go.
        assert!(
            read.tilt_deg.abs() < 10.0,
            "tick {tick}: the body tilts {} degrees",
            read.tilt_deg
        );
        let state = sim.vehicle(machine).unwrap();
        let pull_n: f64 = state.wheels.iter().map(|w| w.longitudinal_force_n).sum();
        let compaction_n: f64 = state.wheels.iter().map(|w| w.compaction_n).sum();
        for wheel in &state.wheels {
            outcome.sinkage_m = outcome.sinkage_m.max(wheel.sinkage_m);
            outcome.compaction_n = outcome.compaction_n.max(wheel.compaction_n);
            rut_ns += wheel.compaction_n * DT;
            outcome.on_rim |= wheel.on_rim;
        }
        if z < 0.0 && z > -RAMP_M {
            outcome.pull_peak_n = outcome.pull_peak_n.max(pull_n);
            if state.speed_mps > 0.2 {
                rut_on_ramp_ns += compaction_n * DT;
                rolled_on_ramp_s += DT;
            }
        }
        let drive = sim.drive(driver).unwrap();
        if drive.arrived && outcome.arrived_tick.is_none() {
            outcome.arrived_tick = Some(tick);
        }
        if tick.is_multiple_of(30) || drive.arrived || drive.gave_up {
            let ask = sim.input(driver).unwrap();
            let (gear, rpm, slipping) = state.drivetrain.as_ref().map_or((0, 0.0, false), |d| {
                (d.gear, d.engine_rpm, d.clutch_slipping)
            });
            let rear = &state.wheels[2];
            let rolled_m = (since_z - z).abs();
            let rut_mean_n = if rolled_m > 0.5 {
                rut_ns / (rolled_m / state.speed_mps.max(0.1))
            } else {
                0.0
            };
            eprintln!(
                "t {:5.1}s z {:7.2} v {:5.2} thr {:.2} brk {:.2} | gear {} rpm {:4.0} clutch {} \
                 pull {:5.1} kN rut {:4.1} kN rut~ {:4.1} kN sink {:.3} | on {:?} dist {:.1} \
                 arrived {} gave_up {} | rear: load {:4.1} kN rut {:.3} soil {:?} slip {:.2} \
                 squash {:.3} rim {}",
                tick as f64 * DT,
                z,
                state.speed_mps,
                ask.throttle,
                ask.brake,
                gear,
                rpm,
                if slipping { "slip" } else { "lock" },
                pull_n / 1000.0,
                compaction_n / 1000.0,
                rut_mean_n / 1000.0,
                state.wheels.iter().map(|w| w.sinkage_m).fold(0.0, f64::max),
                rear.surface,
                ((z - goal[1]) * (z - goal[1])).sqrt(),
                drive.arrived,
                drive.gave_up,
                rear.ground_force_n / 1000.0,
                rear.rut_depth_m,
                rear.soil_friction,
                rear.slip_ratio,
                rear.tyre_deflection_m,
                rear.rim_strikes,
            );
            if tick.is_multiple_of(450) {
                for (i, wheel) in state.wheels.iter().enumerate() {
                    let arm = if i < 2 { FRONT_R_M } else { REAR_R_M } - wheel.tyre_deflection_m;
                    eprintln!(
                        "   wheel {i}: along {:6.1} kN across {:6.1} kN load {:6.1} kN | rim \
                         {:.2} m/s drive {:6.1} kNm brake {:.1} | slip {:.3} tangent {:.1} \
                         spin {:.1} | squash {:.3} sink {:.3} rut {:.3}",
                        wheel.longitudinal_force_n / 1000.0,
                        wheel.lateral_force_n / 1000.0,
                        wheel.ground_force_n / 1000.0,
                        wheel.spin_rad_s * arm,
                        wheel.drive_torque_nm / 1000.0,
                        wheel.brake_torque_nm,
                        wheel.slip_ratio,
                        wheel.slip_angle,
                        wheel.spin_rad_s,
                        wheel.tyre_deflection_m,
                        wheel.sinkage_m,
                        wheel.rut_depth_m,
                    );
                }
            }
            rut_ns = 0.0;
            since_z = z;
        }
        if drive.arrived || drive.gave_up {
            outcome.gave_up = drive.gave_up;
            break;
        }
    }
    outcome.rut_mean_n = rut_on_ramp_ns / rolled_on_ramp_s.max(DT);
    outcome.stopped_m = RUN_UP_M - sim.world().entity(machine).unwrap().position[2];
    // However it ended, the brake holds it for two more seconds where the order left it.
    sim.step(120);
    let z = sim.world().entity(machine).unwrap().position[2];
    outcome.distance_m = (z - goal[1]).abs();
    outcome.speed_mps = sim.vehicle(machine).unwrap().speed_mps;
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    eprintln!(
        "end: top at {:?}, arrived at {:?}, gave up {}, rollback {:.2} m, {:.2} m from the goal \
         at {:.2} m/s, sunk {:.3} m, rut {:.1} kN (mean {:.1} kN on the ramp, against a pull \
         of at most {:.1} kN), on rim {}; bound {} s",
        outcome.top_tick.map(|t| t as f64 * DT),
        outcome.arrived_tick.map(|t| t as f64 * DT),
        outcome.gave_up,
        outcome.rollback_m,
        outcome.distance_m,
        outcome.speed_mps,
        outcome.sinkage_m,
        outcome.compaction_n / 1000.0,
        outcome.rut_mean_n / 1000.0,
        outcome.pull_peak_n / 1000.0,
        outcome.on_rim,
        bound_s(mass_kg, speed_mps),
    );
    outcome
}

/// What every case asks of the order.
fn check(ground: Ground, laden: bool, speed_mps: f64, tuning: Tuning) -> Outcome {
    let outcome = climb(ground, laden, speed_mps, tuning);
    let what = format!("{ground:?}, {}", if laden { "laden" } else { "empty" });
    assert!(!outcome.gave_up, "{what}: the order gave up");
    let arrived = outcome
        .arrived_tick
        .unwrap_or_else(|| panic!("{what}: it never arrived"));
    assert!(
        outcome.top_tick.is_some(),
        "{what}: it never reached the top"
    );
    assert!(
        outcome.rollback_m <= 0.5,
        "{what}: it rolled back {:.2} m",
        outcome.rollback_m
    );
    assert!(
        outcome.distance_m <= DRIVE_ARRIVE_M,
        "{what}: it stands {:.2} m from the goal",
        outcome.distance_m
    );
    assert!(
        outcome.speed_mps.abs() < 0.05,
        "{what}: it still moves at {:.2} m/s",
        outcome.speed_mps
    );
    let mass_kg = if laden {
        MASS_KG + CAPACITY_M3 * EARTH_KG_M3
    } else {
        MASS_KG
    };
    assert!(
        (arrived as f64 * DT) <= bound_s(mass_kg, speed_mps),
        "{what}: it arrived after {:.1} s, the bound is {:.1} s",
        arrived as f64 * DT,
        bound_s(mass_kg, speed_mps)
    );
    let top = outcome
        .top_tick
        .unwrap_or_else(|| panic!("{what}: it never reached the top"));
    assert!(
        (top as f64 * DT) <= bound_s(mass_kg, speed_mps),
        "{what}: it reached the top after {:.1} s, the bound is {:.1} s",
        top as f64 * DT,
        bound_s(mass_kg, speed_mps)
    );
    outcome
}

/// The speed of the pack's own orders (`examples/spoilbank/tools/make_playthrough.py`:
/// `DRIVE_MPS` for the dumper, `LADEN_MPS` with a load).
const DRIVE_MPS: f64 = 6.0;
const LADEN_MPS: f64 = 5.0;

/// The mass of the laden dumper, kilograms.
const LADEN_KG: f64 = MASS_KG + CAPACITY_M3 * EARTH_KG_M3;

#[test]
fn the_empty_dumper_climbs_the_gravel_ramp() {
    check(Ground::Gravel, false, DRIVE_MPS, Tuning::default());
}

#[test]
fn the_laden_dumper_climbs_the_gravel_ramp() {
    check(Ground::Gravel, true, LADEN_MPS, Tuning::default());
}

#[test]
fn the_empty_dumper_climbs_the_ramp_under_loose_soil() {
    check(Ground::LooseEarth, false, DRIVE_MPS, Tuning::default());
}

#[test]
fn the_ramp_is_what_its_numbers_say() {
    // The bound is a closed form of power and mass: the rated power of the diesel (1180 N·m
    // at 1800 rpm), the work of the climb for each load, and the speed of the order.
    assert!(
        (rated_power_w() - 222_424.76).abs() < 0.01,
        "{} W",
        rated_power_w()
    );
    let empty = bound_s(MASS_KG, DRIVE_MPS);
    let laden = bound_s(LADEN_KG, LADEN_MPS);
    assert!((empty - 37.0).abs() < 0.01, "{empty}");
    assert!((laden - 64.775).abs() < 0.01, "{laden}");
    // The pull from a standstill: 1165 N·m over 23.75 is 27.7 kN·m an axle's share, 19.8 kN
    // on a front tyre's radius and 16.3 kN on a rear one's.
    assert!(
        (launch_pull_n() - 36_039.1).abs() < 0.1,
        "{} N",
        launch_pull_n()
    );
}

/// What holds the laden dumper on the ramp, newtons: the grade on its whole mass, the
/// rolling resistance of the surface (0.025 on gravel, 0.02 on loose earth) over its whole
/// mass too, as the engine scales it since it counts what a chassis carries (2026-12-21,
/// `joint_load`; until then over the chassis body alone, 10.5 t of the 30), and the mean the
/// rut took in a run.
fn holding_n(rolling: f64, rut_mean_n: f64) -> f64 {
    let (sin, cos) = (
        GRADE / (1.0 + GRADE * GRADE).sqrt(),
        1.0 / (1.0 + GRADE * GRADE).sqrt(),
    );
    LADEN_KG * 9.81 * (sin + rolling * cos) + rut_mean_n
}

/// Bekker's depth of the dumper's rear tyre in the ground of the engine's soft soil, metres:
/// its pressure over the ground's stiffness (its cohesion over the smallest dimension of the
/// contact, and its friction) to the power of 1/n.
fn bekker_depth_m(pressure_kpa: f64) -> f64 {
    let mud = SoftGround::MUD;
    (pressure_kpa * 1000.0 / (mud.k_c_pa / (0.8 * REAR_R_M) + mud.k_phi_pa)).ppowf(1.0 / mud.n)
}

/// The pack's tyres let down for loose ground, kilopascals, from the pack's 250: a tyre's
/// rut is its width times its pressure times its depth, and Bekker's depth goes with the
/// pressure to the power of 1/n (n 0.7 for the engine's mud), so at 120 kPa the dumper's
/// rear tyre sinks 2.6 cm instead of 7.6, and its rut takes a third of what it took.
pub(crate) const LET_DOWN_TYRE_KPA: f64 = 120.0;

#[test]
fn the_laden_dumper_climbs_the_ramp_under_loose_soil_on_the_packs_tyres() {
    // Bekker: the rear tyre sinks 7.6 cm into the mud at 250 kPa.
    let depth = bekker_depth_m(TYRE_KPA);
    assert!((depth - 0.0758).abs() < 0.001, "{depth}");
    let climbed = check(Ground::LooseEarth, true, LADEN_MPS, Tuning::default());
    // No wheel sinks further than a fifth over Bekker's depth: its slip digs a little past it.
    assert!(
        climbed.sinkage_m <= depth * 1.2,
        "a wheel sank {:.3} m, Bekker says {:.3} m",
        climbed.sinkage_m,
        depth
    );
    assert!(!climbed.on_rim, "a tyre came down on its rim");
    // What the ramp takes of its first gear's pull: the rut is a third of it.
    let (pull_n, holding) = (launch_pull_n(), holding_n(0.02, climbed.rut_mean_n));
    eprintln!(
        "the pack's tyres on loose earth: the rut takes {:.1} kN, the grade and the rolling \
         {:.1} kN, against a pull of {:.1} kN; sunk {:.3} m",
        climbed.rut_mean_n / 1000.0,
        (holding - climbed.rut_mean_n) / 1000.0,
        pull_n / 1000.0,
        climbed.sinkage_m,
    );
}

#[test]
fn tyres_let_down_to_120_kpa_take_most_of_the_rut_from_the_laden_dumper_on_loose_soil() {
    // Bekker: at 120 kPa the rear tyre sinks 2.6 cm: under the 7.6 of the pack's tyres over 2.5.
    let (deep, shallow) = (bekker_depth_m(TYRE_KPA), bekker_depth_m(LET_DOWN_TYRE_KPA));
    assert!((shallow - 0.0265).abs() < 0.001, "{shallow}");
    assert!(shallow < deep / 2.5, "{shallow} over {deep}");
    let climbed = check(
        Ground::LooseEarth,
        true,
        LADEN_MPS,
        Tuning {
            tyre_pressure_kpa: Some(LET_DOWN_TYRE_KPA),
        },
    );
    assert!(
        climbed.sinkage_m <= shallow * 1.2,
        "a wheel sank {:.3} m, Bekker says {:.3} m",
        climbed.sinkage_m,
        shallow
    );
    assert!(!climbed.on_rim, "a tyre came down on its rim");
    // The rut: a third of what the pack's own tyres take, and what holds the dumper is now
    // under what its first gear pulls: 34 of its 36 kN, where it was 30 of 36 while the
    // engine scaled the rolling resistance with the chassis body alone.
    let pack = the_pack_on_loose_earth();
    assert!(
        climbed.rut_mean_n < 0.4 * pack.rut_mean_n,
        "the rut still takes {:.1} kN, the pack's tyres took {:.1} kN",
        climbed.rut_mean_n / 1000.0,
        pack.rut_mean_n / 1000.0,
    );
    let (pull_n, holding) = (launch_pull_n(), holding_n(0.02, climbed.rut_mean_n));
    eprintln!(
        "the tyres let down on loose earth: the rut takes {:.1} kN, the grade and the rolling \
         {:.1} kN, against a pull of {:.1} kN; sunk {:.3} m",
        climbed.rut_mean_n / 1000.0,
        (holding - climbed.rut_mean_n) / 1000.0,
        pull_n / 1000.0,
        climbed.sinkage_m,
    );
    assert!(
        holding < 0.95 * pull_n,
        "the ramp holds it with {:.1} kN, it pulls {:.1} kN",
        holding / 1000.0,
        pull_n / 1000.0,
    );
}

/// The laden dumper's climb on the pack's own tyres, read again where a case compares with it.
fn the_pack_on_loose_earth() -> Outcome {
    check(Ground::LooseEarth, true, LADEN_MPS, Tuning::default())
}

#[test]
fn a_tyre_squashed_deep_reads_the_flat_run_up_as_flat() {
    // Tyres let down squat by a third of a radius, and their tread then meets the ground
    // over several triangles of it at once. Under full throttle on the flat run-up every
    // wheel reads the ground within half a degree of up on every tick. Before the engine
    // read the face under the wheel's centre (a ray down the strut), the cast of the
    // cylinder answered with the normal of an edge between two triangles: a wheel read the
    // flat ground tilted by up to 16 degrees on 79 of 360 ticks, lost its load each time,
    // and the laden dumper stopped on the loose ramp that it climbs.
    let mut world = site(Ground::Gravel);
    let (machine, _bed) = dumper(
        &mut world,
        [0.0, FRONT_R_M + REST_M - MOUNT_FRONT_M, RUN_UP_M],
        CAPACITY_M3,
        Tuning {
            tyre_pressure_kpa: Some(LET_DOWN_TYRE_KPA),
        },
    );
    let driver = crate::common::add_character(&mut world, [-2.0, 0.0, RUN_UP_M + Z_FRONT_M]);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.enter(driver, machine, Some("driver")).unwrap();
    sim.set_input(
        driver,
        gamecraft_sim::Input {
            throttle: 1.0,
            ..gamecraft_sim::Input::default()
        },
    )
    .unwrap();
    let mut worst = 0.0f64;
    let mut deepest = 0.0f64;
    for _ in 0..360 {
        sim.step(1);
        for wheel in sim.vehicle(machine).unwrap().wheels {
            worst = worst.max(wheel.normal[0].abs().max(wheel.normal[2].abs()));
            deepest = deepest.max(wheel.tyre_deflection_m);
        }
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert!(
        deepest > REAR_R_M / 3.0,
        "no tyre squashed by a third of its radius: {deepest:.3} m"
    );
    assert!(
        worst < 0.0087,
        "a wheel read the flat ground as tilted by {worst:.4}"
    );
}
