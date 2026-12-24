//! A vehicle's model carries the mass of the bodies jointed to its chassis
//! (`docs/design/vehicle-dynamics.md`, *A vehicle's jointed bodies*).
//!
//! Spoilbank's dumper with 12 m³ of earth in its hinged bed weighs 30 t where its tyres meet
//! the ground. Until the wheel model counted what the chassis carried, its copy of the
//! chassis was the chassis body alone, 10.5 t. The rolling resistance was a share of that
//! third of the weight; and pushed up by the struts with what the whole dumper weighs, the
//! copy accelerated at 15 m/s², in whose frame each wheel weighed 6.8 kN more, so the springs
//! settled 28 kN under the tyres. Here the dumper of `ramp_climb.rs` (the pack's numbers, no
//! pack import) is built two ways: with its bed hinged at the tail as the pack builds it, and
//! with the same mass on the chassis alone, at the centre of mass of the whole, on the same
//! springs (the engine scales a spring given per kilogram with the mass of the chassis body,
//! never with what a joint holds to it). What the two do on flat gravel must agree.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{DT, Sim, VehicleInput};
use gamecraft_world::{Component, EntityId, Layers, Terrain, TerrainSource, World};

use crate::ramp_climb::{
    BED, BED_Z_M, BODY_KG, CAPACITY_M3, CELL_M, CHASSIS, EARTH_KG_M3, FRONT_R_M, GRAVEL,
    LET_DOWN_TYRE_KPA, MACHINE, MASS_KG, MOUNT_FRONT_M, REST_M, SIZE_M, TYRE_KPA, Tuning, WHEEL_KG,
    define_material, dumper,
};

/// The engine's gravity, metres per second squared.
const G: f64 = 9.81;
/// The rolling resistance the engine's `gravel` names: 0.025 of the weight.
const GRAVEL_ROLLING: f64 = 0.025;
/// The mass of the dumper with its load, what its springs carry, kilograms.
const LADEN_KG: f64 = MASS_KG + CAPACITY_M3 * EARTH_KG_M3;

/// How the dumper is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Build {
    /// The bed hinges on the chassis' tail, as the pack builds it, with the load in it.
    Hinged,
    /// The same mass on the chassis alone: no bed, the whole of it where the assembly's
    /// centre of mass is, on the springs the hinged one had.
    Rigid,
}

impl Build {
    fn name(self) -> &'static str {
        match self {
            Build::Hinged => "hinged",
            Build::Rigid => "rigid",
        }
    }
}

/// The site, flat: level gravel, as the run-up of `ramp_climb.rs` without the ramp.
fn flat_gravel() -> World {
    let mut world = World::new("joint-load", 11);
    world.physics = Some(Layers {
        layers: vec![MACHINE.to_owned()],
        ..Layers::default()
    });
    define_material(&mut world, GRAVEL);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: CELL_M,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: Vec::new().into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: Some(GRAVEL.to_owned()),
    });
    world
}

/// Where the mass of the laden dumper is together, metres in the chassis' frame (its origin
/// the middle of its box's bottom face), closed form: the chassis 0.3 m under its box's
/// centre (`centre_of_mass_offset_m`), the bed at its box's centre, and the load there too,
/// for the engine spreads what a body carries over the body's own mass (a weighed body keeps
/// the centre its colliders give it).
fn assembly_centre(load_kg: f64) -> [f64; 3] {
    let chassis_kg = MASS_KG - BODY_KG;
    let on_bed_kg = BODY_KG + load_kg;
    let total_kg = chassis_kg + on_bed_kg;
    let moment = |kg: f64, y: f64, z: f64| [kg * y, kg * z];
    let a = moment(chassis_kg, CHASSIS[1] / 2.0 - 0.3, 0.0);
    let b = moment(on_bed_kg, CHASSIS[1] + BED[1] / 2.0, BED_Z_M);
    [0.0, (a[0] + b[0]) / total_kg, (a[1] + b[1]) / total_kg]
}

/// The mass of the dumper's chassis body alone, kilograms: its springs and dampers are given
/// per kilogram of it.
const CHASSIS_KG: f64 = MASS_KG - BODY_KG;

/// Takes the bed from the dumper and puts its mass and its load's on the chassis, at the
/// centre of the assembly. The springs and the dampers are given for each kilogram of the
/// body, and this body weighs more: they are written out as what they were for the chassis
/// alone, so that the dumper keeps the suspension it had (the engine scales them with the
/// mass of the chassis body, never with what a joint holds to it).
fn unbolt(world: &mut World, chassis: EntityId, bed: EntityId, load_kg: f64) {
    assert!(world.remove_entity(bed).is_some());
    let centre = assembly_centre(load_kg);
    let entity = world.entity_mut(chassis).unwrap();
    for component in &mut entity.components {
        match component {
            Component::Body(body) => {
                body.mass_kg = Some(MASS_KG + load_kg);
                body.centre_of_mass_offset_m = [0.0, centre[1] - CHASSIS[1] / 2.0, centre[2]];
            }
            Component::Vehicle(vehicle) => {
                let per_kg_of_the_body = CHASSIS_KG / (MASS_KG + load_kg);
                for wheel in &mut vehicle.wheels {
                    wheel.stiffness *= per_kg_of_the_body;
                    wheel.damping *= per_kg_of_the_body;
                }
            }
            _ => {}
        }
    }
}

/// A dumper standing on the flat: its simulation, and what it read over the second that
/// followed its first four.
struct Standing {
    sim: Sim,
    chassis: EntityId,
    /// Its bed, with one.
    bed: Option<EntityId>,
    /// What each wheel gave the ground a second, newtons: the mean over the second.
    loads: Vec<f64>,
    /// What the ground gave the dumper's own parts a second, newtons: the mean over the
    /// second.
    on_parts: f64,
}

/// The dumper with `load_m3` of earth in its bed, standing on the flat, built as `build`
/// says, on tyres at `pressure_kpa`: four seconds after it was set down, and what it read
/// over the second after them.
fn standing(build: Build, pressure_kpa: f64, load_m3: f64) -> Standing {
    let mut world = flat_gravel();
    let (chassis, bed) = dumper(
        &mut world,
        [0.0, FRONT_R_M + REST_M - MOUNT_FRONT_M, 0.0],
        load_m3,
        Tuning {
            tyre_pressure_kpa: Some(pressure_kpa),
        },
    );
    let bed = match build {
        Build::Hinged => Some(bed),
        Build::Rigid => {
            unbolt(&mut world, chassis, bed, load_m3 * EARTH_KG_M3);
            None
        }
    };
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(240);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // How it stands, for the log: where the chassis and the bed are and how they are turned.
    let (chassis_body, bed_body) = (
        sim.rigid_body(chassis).unwrap(),
        bed.and_then(|bed| sim.rigid_body(bed)),
    );
    eprintln!(
        "{} with {load_m3} m3 at {pressure_kpa} kPa stands: chassis at {:?}, pitch {:+.2} deg, \
         its body weighing {} kg; bed {:?}",
        build.name(),
        chassis_body.position,
        chassis_body.orientation.pitch_deg,
        chassis_body.mass_kg,
        bed_body.map(|bed| (bed.position, bed.orientation.pitch_deg, bed.mass_kg)),
    );
    // What it reads while it stands, meaned over a second: a second of it is still, where
    // something rests on the ground beside the tyres.
    const OVER: u64 = 60;
    let mut mean = vec![0.0; 4];
    let mut on_parts = 0.0;
    for _ in 0..OVER {
        sim.step(1);
        for (mean, of) in mean.iter_mut().zip(loads(&sim, chassis)) {
            *mean += of / OVER as f64;
        }
        on_parts += ground_carried(&sim, chassis, bed) / OVER as f64;
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    Standing {
        sim,
        chassis,
        bed,
        loads: mean,
        on_parts,
    }
}

/// What each wheel gave the ground in the last step, newtons.
fn loads(sim: &Sim, chassis: EntityId) -> Vec<f64> {
    sim.vehicle(chassis)
        .unwrap()
        .wheels
        .iter()
        .map(|wheel| wheel.ground_force_n)
        .collect()
}

/// The share of the dumper's sprung weight on its rear axle, from where it stands: the
/// centre of the assembly between the two axles' contact points, on the flat.
fn rear_share(sim: &Sim, chassis: EntityId) -> f64 {
    let wheels = &sim.vehicle(chassis).unwrap().wheels;
    let axle = |of: &[usize]| -> f64 {
        of.iter().map(|&i| wheels[i].point[2]).sum::<f64>() / of.len() as f64
    };
    let (front, rear) = (axle(&[0, 1]), axle(&[2, 3]));
    let centre = sim.assembly(chassis).unwrap().centre_of_mass;
    (centre[2] - front) / (rear - front)
}

/// Where the dumper's centre of mass stands from the middle of its wheels' contact points on
/// the flat (x and z), and how high it is above the ground (y): how it stands, wherever it
/// rolled to while it settled.
fn stood_centre(sim: &Sim, chassis: EntityId) -> [f64; 3] {
    let wheels = &sim.vehicle(chassis).unwrap().wheels;
    let mean = |of: usize| -> f64 {
        wheels.iter().map(|wheel| wheel.point[of]).sum::<f64>() / wheels.len() as f64
    };
    let centre = sim.assembly(chassis).unwrap().centre_of_mass;
    [centre[0] - mean(0), centre[1], centre[2] - mean(2)]
}

/// What the ground gave the dumper's own parts with, newtons, in the last step: the chassis
/// and the bed, where they touch the ground. Nothing while it stands on its tyres.
fn ground_carried(sim: &Sim, chassis: EntityId, bed: Option<EntityId>) -> f64 {
    sim.physics()
        .touching()
        .iter()
        .filter(|touch| touch.b.is_none())
        .filter(|touch| {
            touch.a == chassis || bed.is_some_and(|bed| touch.a == bed || touch.b == Some(bed))
        })
        .map(|touch| touch.impulse_ns / DT)
        .sum()
}

#[test]
fn the_jointed_load_stands_on_its_tyres_like_the_same_mass_on_the_chassis() {
    // The ground carries the whole dumper, its wheels' own weight included, within a
    // percent, and both dumpers stand the same way: each axle within two percent of the
    // other's, their centres of mass within two centimetres of each other's, each from the
    // middle of its own wheels (the assembly's is 0.78 m behind the middle of the chassis).
    // Let down to 120 kPa with 12 m³ in the bed, the dumper
    // squats until the rear edge of its chassis box rests on the ground, hinged or bolted
    // alike: the geometry of the pack, which carries part of the weight there instead of on
    // its tyres.
    let laden = LADEN_KG * G;
    let whole = (LADEN_KG + 4.0 * WHEEL_KG) * G;
    assert!(
        (assembly_centre(CAPACITY_M3 * EARTH_KG_M3)[2] - 0.78).abs() < 0.001,
        "{:?}",
        assembly_centre(CAPACITY_M3 * EARTH_KG_M3)
    );
    let front = |of: &[f64]| of[0] + of[1];
    let rear = |of: &[f64]| of[2] + of[3];
    let within = |got: f64, want: f64, share: f64| (got - want).abs() <= share * want;
    for pressure in [TYRE_KPA, LET_DOWN_TYRE_KPA] {
        let hinged = standing(Build::Hinged, pressure, CAPACITY_M3);
        let rigid = standing(Build::Rigid, pressure, CAPACITY_M3);
        let (hinged_sim, rigid_sim) = (&hinged.sim, &rigid.sim);
        let (a, b) = (hinged.loads.clone(), rigid.loads.clone());
        let (sum_a, sum_b) = (a.iter().sum::<f64>(), b.iter().sum::<f64>());
        let (on_a, on_b) = (hinged.on_parts, rigid.on_parts);
        let (share_a, share_b) = (
            rear_share(hinged_sim, hinged.chassis),
            rear_share(rigid_sim, rigid.chassis),
        );
        let (of_hinged, of_rigid) = (
            stood_centre(hinged_sim, hinged.chassis),
            stood_centre(rigid_sim, rigid.chassis),
        );
        eprintln!(
            "at {pressure} kPa, meaned over a second: hinged loads {:?} kN (front {:.1}, rear \
             {:.1}, its centre {share_a:.3} of the way to the rear axle), the ground carries its \
             parts {on_a:.0} N; rigid {:?} kN (front {:.1}, rear {:.1}, {share_b:.3}), the \
             ground carries its parts {on_b:.0} N; the sprung dumper weighs {laden:.0} N, with \
             its wheels {whole:.0} N",
            a.iter().map(|n| n / 1000.0).collect::<Vec<_>>(),
            front(&a) / 1000.0,
            rear(&a) / 1000.0,
            b.iter().map(|n| n / 1000.0).collect::<Vec<_>>(),
            front(&b) / 1000.0,
            rear(&b) / 1000.0,
        );
        // What the ground gives it altogether, against its weight: on its tyres alone
        // within a percent. Resting on the edge of its chassis too, within five: a body the
        // ground holds still is kept where it landed, and its springs never settle the last
        // three percent (hinged and bolted alike; the joint load report names it).
        let slack = if pressure == TYRE_KPA { 0.01 } else { 0.05 };
        assert!(
            within(sum_a + on_a, whole, slack),
            "the ground carries the hinged dumper with {} N, the dumper weighs {whole} N",
            sum_a + on_a
        );
        assert!(
            within(sum_b + on_b, whole, slack),
            "the ground carries the rigid dumper with {} N, the dumper weighs {whole} N",
            sum_b + on_b
        );
        assert!(
            within(front(&a), front(&b), 0.02),
            "the front axle carries {} hinged and {} rigid",
            front(&a),
            front(&b)
        );
        assert!(
            within(rear(&a), rear(&b), 0.02),
            "the rear axle carries {} hinged and {} rigid",
            rear(&a),
            rear(&b)
        );
        for axis in 0..3 {
            assert!(
                (of_hinged[axis] - of_rigid[axis]).abs() < 0.02,
                "axis {axis}: the hinged dumper's centre of mass stands {of_hinged:?} from \
                 the middle of its wheels and above the ground, the rigid one's {of_rigid:?}: \
                 they do not stand the same way"
            );
        }
        if pressure == TYRE_KPA {
            assert!(
                on_a < 1.0 && on_b < 1.0,
                "on the pack's tyres nothing else touches"
            );
            assert!(
                within(sum_a, whole, 0.01) && within(sum_b, whole, 0.01),
                "on the pack's tyres the wheels carry {} hinged and {} rigid; the dumper weighs \
                 {whole} N",
                sum_a,
                sum_b
            );
        }
        // The bed and its load are the assembly's: the chassis and the bed, 30 t together,
        // and the bed weighs its load.
        let assembly = hinged_sim.assembly(hinged.chassis).unwrap();
        assert_eq!(assembly.parts.len(), 2, "{:?}", assembly.parts);
        assert!(
            (assembly.mass_kg - LADEN_KG).abs() < 1.0e-6,
            "the assembly weighs {}",
            assembly.mass_kg
        );
        let bed = hinged.bed.unwrap();
        assert!(
            (hinged_sim.rigid_body(bed).unwrap().mass_kg - BODY_KG - CAPACITY_M3 * EARTH_KG_M3)
                .abs()
                < 1.0e-6,
            "the bed weighs {}",
            hinged_sim.rigid_body(bed).unwrap().mass_kg
        );
    }
}

/// Full throttle on the dumper, held until replaced.
fn full_throttle(sim: &mut Sim, chassis: EntityId) {
    sim.set_vehicle_input(
        chassis,
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
}

/// What the assembly weighs along the dumper's facing (its -z), kilograms times metres a
/// second: the chassis and, when there is one, the bed, each at its centre of mass.
fn momentum(sim: &Sim, chassis: EntityId, bed: Option<EntityId>) -> f64 {
    let along = |id: EntityId| -> f64 {
        let body = sim.rigid_body(id).unwrap();
        -body.mass_kg * body.velocity_mps[2]
    };
    along(chassis) + bed.map_or(0.0, along)
}

/// One line of what a launch reads, every `every` ticks since the one before.
fn trace(
    sim: &Sim,
    chassis: EntityId,
    bed: Option<EntityId>,
    sprung_kg: f64,
    tick: u64,
    every: u64,
    before: f64,
) {
    let state = sim.vehicle(chassis).unwrap();
    let sum =
        |of: fn(&gamecraft_sim::WheelState) -> f64| -> f64 { state.wheels.iter().map(of).sum() };
    let chassis_body = sim.rigid_body(chassis).unwrap();
    let gained = (momentum(sim, chassis, bed) - before) / (every as f64 * DT);
    let pull = sum(|wheel| wheel.longitudinal_force_n);
    let carried = ground_carried(sim, chassis, bed);
    let (gear, rpm, slipping) = state.drivetrain.as_ref().map_or((0, 0.0, false), |d| {
        (d.gear, d.engine_rpm, d.clutch_slipping)
    });
    eprintln!(
        "t {:5.2}s v {:5.2} gear {gear} rpm {:4.0} {} | pull {:5.1} kN, gained {:5.1} kN, \
         rolling {:4.2} kN, gone {:5.1} kN | loads {:6.1} springs {:6.1} kN | y {:.4}, vx \
         {:+.4} | the ground carries its parts {:5.1} kN, touching {}",
        tick as f64 * DT,
        state.speed_mps,
        rpm,
        if slipping { "slip" } else { "lock" },
        pull / 1000.0,
        gained / 1000.0,
        GRAVEL_ROLLING * sprung_kg * G / 1000.0,
        (pull - gained - GRAVEL_ROLLING * sprung_kg * G) / 1000.0,
        sum(|wheel| wheel.ground_force_n) / 1000.0,
        sum(|wheel| wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n) / 1000.0,
        chassis_body.position[1],
        chassis_body.velocity_mps[0],
        carried / 1000.0,
        sim.physics_work().touching_pairs,
    );
}

/// What a launch from rest at full throttle came to.
#[derive(Debug)]
struct Launch {
    /// How fast the dumper went one second and five seconds after the throttle, metres a
    /// second.
    v1: f64,
    v5: f64,
    /// How far it went in five seconds, metres.
    metres: f64,
    /// The most the ground gave the dumper's own parts with over the launch, newtons.
    carried: f64,
}

/// The dumper with `load_m3` of earth launched from rest at full throttle for five seconds, a
/// line of what it read every half second.
fn launch(build: Build, pressure_kpa: f64, load_m3: f64) -> Launch {
    const EVERY: u64 = 30;
    let Standing {
        mut sim,
        chassis,
        bed,
        ..
    } = standing(build, pressure_kpa, load_m3);
    let sprung_kg = MASS_KG + load_m3 * EARTH_KG_M3;
    let start = sim.world().entity(chassis).unwrap().position;
    full_throttle(&mut sim, chassis);
    let mut before = momentum(&sim, chassis, bed);
    let (mut v1, mut v5) = (0.0, 0.0);
    let mut carried = ground_carried(&sim, chassis, bed);
    for tick in 1..=300u64 {
        sim.step(1);
        carried = carried.max(ground_carried(&sim, chassis, bed));
        if tick.is_multiple_of(EVERY) {
            trace(&sim, chassis, bed, sprung_kg, tick, EVERY, before);
            before = momentum(&sim, chassis, bed);
        }
        if tick == 60 {
            v1 = sim.vehicle(chassis).unwrap().speed_mps;
        }
        if tick == 300 {
            v5 = sim.vehicle(chassis).unwrap().speed_mps;
        }
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let end = sim.world().entity(chassis).unwrap().position;
    for (i, wheel) in sim.vehicle(chassis).unwrap().wheels.iter().enumerate() {
        eprintln!(
            "   wheel {i}: along {:5.1} kN load {:6.1} kN spring {:6.1} kN | compression {:.3} \
             squash {:.3} | slip {:.3}",
            wheel.longitudinal_force_n / 1000.0,
            wheel.ground_force_n / 1000.0,
            wheel.spring_force_n / 1000.0,
            wheel.compression_m,
            wheel.tyre_deflection_m,
            wheel.slip_ratio,
        );
    }
    eprintln!(
        "{} with {load_m3} m3 at {pressure_kpa} kPa: {:.2} m/s at 1 s, {:.2} at 5 s ({:.3} \
         m/s2), {:.1} m in 5 s, the ground carried its parts with at most {:.1} kN",
        build.name(),
        v1,
        v5,
        (v5 - v1) / 4.0,
        start[2] - end[2],
        carried / 1000.0,
    );
    Launch {
        v1,
        v5,
        metres: start[2] - end[2],
        carried,
    }
}

#[test]
fn the_jointed_load_accelerates_like_the_same_mass_on_the_chassis() {
    // Full throttle on flat gravel, 12 m³ in the bed, tyres at 120 kPa: from the first second
    // to the fifth the dumper with the hinged bed gains speed as the one with the same mass
    // on its chassis, within five percent.
    let hinged = launch(Build::Hinged, LET_DOWN_TYRE_KPA, CAPACITY_M3);
    let rigid = launch(Build::Rigid, LET_DOWN_TYRE_KPA, CAPACITY_M3);
    let (a, b) = ((hinged.v5 - hinged.v1) / 4.0, (rigid.v5 - rigid.v1) / 4.0);
    assert!(
        (a - b).abs() <= 0.05 * b,
        "the hinged dumper gains {a:.3} m/s2 and the rigid one {b:.3} m/s2 ({:.1} m against \
         {:.1} m in five seconds)",
        hinged.metres,
        rigid.metres
    );
}

#[test]
fn nothing_of_the_laden_dumper_touches_the_ground_but_its_tyres() {
    // On the pack's own tyres, standing and launched at full throttle on the flat with 12 m³
    // in the bed, the dumper's chassis and bed stay off the ground. Let down to 120 kPa they
    // do not: the dumper squats until the rear edge of its chassis box rests on the ground,
    // and the friction of that edge holds it back. That is the geometry of the pack, the
    // same with the mass bolted on (the edge carries the same share hinged and bolted),
    // named for the pack's tuning and not changed here.
    let pressure = TYRE_KPA;
    let still = standing(Build::Hinged, pressure, CAPACITY_M3);
    let on_tyres = still.on_parts;
    let run = launch(Build::Hinged, pressure, CAPACITY_M3);
    assert!(
        on_tyres < 1.0 && run.carried < 1.0,
        "at {pressure} kPa the ground gives the dumper's parts {on_tyres:.0} N standing and \
         {:.0} N launched",
        run.carried
    );
    let pressure = LET_DOWN_TYRE_KPA;
    let hinged = standing(Build::Hinged, pressure, CAPACITY_M3);
    let rigid = standing(Build::Rigid, pressure, CAPACITY_M3);
    let (on_hinged, on_rigid) = (hinged.on_parts, rigid.on_parts);
    let let_down = launch(Build::Hinged, pressure, CAPACITY_M3);
    eprintln!(
        "let down to {pressure} kPa, standing: the rear edge of the chassis rests on the ground \
         with {on_hinged:.0} N hinged and {on_rigid:.0} N bolted; launched, the tyres carry \
         {:.0} kN and the edge {:.0} kN at most",
        hinged.loads.iter().sum::<f64>() / 1000.0,
        let_down.carried / 1000.0,
    );
    assert!(
        on_hinged > 1.0 && on_rigid > 1.0,
        "let down, the edge rests on the ground: {on_hinged} N hinged, {on_rigid} N bolted"
    );
    assert!(
        (on_hinged - on_rigid).abs() <= 0.25 * on_rigid,
        "let down, the edge carries {on_hinged} N hinged and {on_rigid} N bolted"
    );
}

/// How long the dumper with `load_m3` of earth coasts from 6 to 5 m/s, seconds: brought
/// above 6.5 m/s at full throttle, then let go with the clutch down, so that neither the
/// engine's pull nor its braking is in it and the ground alone holds it.
fn coast_seconds(build: Build, pressure_kpa: f64, load_m3: f64) -> f64 {
    let (from, to) = (6.0, 5.0);
    let Standing {
        mut sim, chassis, ..
    } = standing(build, pressure_kpa, load_m3);
    full_throttle(&mut sim, chassis);
    let mut tick = 0u64;
    while tick < 1800 && sim.vehicle(chassis).unwrap().speed_mps < from + 0.5 {
        sim.step(1);
        tick += 1;
    }
    assert!(tick < 1800, "{}: it never reached 6.5 m/s", build.name());
    sim.set_vehicle_input(
        chassis,
        VehicleInput {
            throttle: 0.0,
            clutch: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    let mut previous = sim.vehicle(chassis).unwrap().speed_mps;
    let (mut at_from, mut at_to) = (None, None);
    while tick < 5400 && at_to.is_none() {
        sim.step(1);
        tick += 1;
        let speed = sim.vehicle(chassis).unwrap().speed_mps;
        let crossed =
            |level: f64| tick as f64 * DT - DT + (previous - level) / (previous - speed) * DT;
        if at_from.is_none() && previous >= from && speed < from {
            at_from = Some(crossed(from));
        }
        if at_from.is_some() && at_to.is_none() && previous >= to && speed < to {
            at_to = Some(crossed(to));
        }
        previous = speed;
    }
    let (at_from, at_to) = (
        at_from.unwrap_or_else(|| panic!("{}: it never came down to 6 m/s", build.name())),
        at_to.unwrap_or_else(|| panic!("{}: it never came down to 5 m/s", build.name())),
    );
    eprintln!(
        "{} with {load_m3} m3 at {pressure_kpa} kPa coasts from 6 to 5 m/s in {:.2} s ({:.4} \
         m/s2)",
        build.name(),
        at_to - at_from,
        1.0 / (at_to - at_from)
    );
    at_to - at_from
}

#[test]
fn the_jointed_load_rolls_down_like_the_same_mass_on_the_chassis() {
    // Let go at 6 m/s on flat gravel, the dumper with the hinged bed loses its last metre a
    // second in the time the one with the same mass on its chassis does, within two percent:
    // the rolling resistance is a share of the weight the tyres carry. Laden, on the pack's
    // tyres; and empty on tyres let down to 120 kPa, where with the load in the bed the
    // rear edge of the chassis would rest on the ground.
    for (pressure, load_m3) in [(TYRE_KPA, CAPACITY_M3), (LET_DOWN_TYRE_KPA, 0.0)] {
        let (a, b) = (
            coast_seconds(Build::Hinged, pressure, load_m3),
            coast_seconds(Build::Rigid, pressure, load_m3),
        );
        assert!(
            (a - b).abs() <= 0.02 * b,
            "at {pressure} kPa with {load_m3} m3 the hinged dumper coasts {a:.2} s and the \
             rigid one {b:.2} s"
        );
    }
}
