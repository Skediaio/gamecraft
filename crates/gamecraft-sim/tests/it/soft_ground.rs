//! Soft ground (`docs/design/vehicle-dynamics.md`, step 4): a parked car sinks into mud,
//! sand and deep mud as Bekker's relation gives for its wheels, then holds still in its ruts
//! as it does on a road; firm ground is unchanged (no rut, no sinkage, no soil under the
//! tyre); a driving car leaves a rut it pays for once and not again while it stands in it;
//! a rut holds a coasting car back harder than a road does; the default car drives on mud
//! and bogs down in deep mud, its driven wheels spinning; a rut springs back in about the
//! time its recovery names; the layer goes into the document with the run's world and comes
//! back from it; and two runs agree, to the bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::Portable;
use gamecraft_sim::physics::SOFT_SETTLE_TICKS;
use gamecraft_sim::vehicle_dynamics::{carcass_pressure_pa, sinkage};
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Shape, ShapeKind, SoftGround, Vehicle, Wheel,
};

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
const DEFAULT_BRAKE_N: f64 = 10_000.0;

/// A flat world whose ground is the engine's surface `material`.
fn ground(material: Option<&str>) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    if let Some(material) = material {
        // The ground's material is one of the world's (it stops projectiles too); the
        // surface a tyre finds under that name is the engine's.
        world.materials.insert(
            material.to_owned(),
            gamecraft_world::Material {
                spall: None,
                effect: None,
                resistance_mpa: 2.0,
                hard: false,
                ricochet_deg: 0.0,
                deflect_mrad_per_m: 0.0,
                density_kg_m3: Some(1600.0),
                wear: None,
            },
        );
        if let Some(terrain) = world.terrain.as_mut() {
            terrain.material = Some(material.to_owned());
        }
    }
    world
}

/// The car of `tyre_grip.rs`, as an entity: a box of `MASS_KG` on four tyred wheels at
/// 220 kPa, its steering wheels in front (the entity's -z, its facing) and its driven
/// wheels behind.
fn car(world: &mut gamecraft_world::World, position: [f64; 3]) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    brake_force_n: DEFAULT_BRAKE_N,
                    ..Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The car on `ground`, dropped from its wheels-just-touching height, and a simulation of
/// it, started.
fn sim_on(ground: Option<&str>) -> (Sim, EntityId) {
    sim_at(ground, REST_M + RADIUS_M)
}

/// Where the car rests on firm ground, its springs settled: a car set down there does not
/// fall onto its springs.
fn settled_y() -> f64 {
    let (mut sim, car) = sim_on(None);
    sim.step(180);
    sim.world().entity(car).unwrap().position[1]
}

/// The car as [`car`] makes it, with its tyres at `pressure_kpa`.
fn car_with_pressure(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    pressure_kpa: f64,
) -> EntityId {
    let id = car(world, position);
    if let Some(vehicle) = world.entity_mut(id).and_then(|entity| entity.vehicle_mut()) {
        for wheel in &mut vehicle.wheels {
            wheel.tyre_pressure_kpa = Some(pressure_kpa);
        }
    }
    id
}

/// The car on `ground` at height `y`, and a simulation of it, started.
fn sim_at(ground: Option<&str>, y: f64) -> (Sim, EntityId) {
    let mut world = self::ground(ground);
    let car = car(&mut world, [0.0, y, 100.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// What Bekker's relation gives for a wheel of this car under `load_n` on `ground`: the
/// model's own closed form, as the oracle of what the simulation sinks.
fn bekker(ground: SoftGround, load_n: f64) -> gamecraft_sim::vehicle_dynamics::Sinkage {
    sinkage(
        load_n,
        0.205,
        2.0 * RADIUS_M,
        220_000.0,
        carcass_pressure_pa(load_n, 2.0 * RADIUS_M),
        ground.modulus_pa(0.205),
        ground.n,
    )
}

/// The ground of the engine's surface `name`.
fn soil(name: &str) -> SoftGround {
    gamecraft_world::Surface::named(name).unwrap().soft.unwrap()
}

/// How far the car travelled, metres: along its facing, which is -z.
fn travelled(sim: &Sim, car: EntityId, from_z: f64) -> f64 {
    from_z - sim.world().entity(car).unwrap().position[2]
}

fn full_throttle() -> VehicleInput {
    VehicleInput {
        throttle: 1.0,
        ..VehicleInput::ZERO
    }
}

fn stopped() -> VehicleInput {
    VehicleInput {
        brake: 1.0,
        ..VehicleInput::ZERO
    }
}

/// Steps until the car's speed is under `speed_mps` or `max_ticks` passed: the ticks it took.
fn until_slow(sim: &mut Sim, car: EntityId, speed_mps: f64, max_ticks: u64) -> u64 {
    let mut ticks = 0;
    while ticks < max_ticks && sim.vehicle(car).unwrap().speed_mps >= speed_mps {
        sim.step(1);
        ticks += 1;
    }
    ticks
}

fn near(found: f64, want: f64, what: &str) {
    assert!(
        (found - want).abs() < 2.0e-3,
        "{what}: {found} is not {want}"
    );
}

/// A hash of the physics alone: every body's pose, velocity and sleeping flag, and what the
/// wheels keep, their sinkage with it. The simulation's state hash counts the tick, so it
/// never holds still.
fn physics_hash(sim: &Sim) -> u64 {
    let mut hasher = gamecraft_math::StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// Every cell of the layer with its depth, as it stands.
fn rut_depths(sim: &mut Sim) -> Vec<([i64; 2], f64)> {
    sim.ruts_view()
        .as_ref()
        .map(|layer| {
            layer
                .cells
                .iter()
                .map(|cell| (cell.cell, cell.depth_m))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_parked_car_sinks_as_bekker_says_and_then_holds_still() {
    // A car set down on soft ground with its springs settled: each wheel sinks to what
    // Bekker's relation gives under its own load, and the rut is as deep as the sinkage.
    let y = settled_y();
    for material in ["mud", "sand", "deep_mud", "ploughed_field", "snow"] {
        let (mut sim, car) = sim_at(Some(material), y);
        sim.set_vehicle_input(car, stopped()).unwrap();
        sim.step(240);
        let state = sim.vehicle(car).unwrap();
        for wheel in &state.wheels {
            let load = wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n;
            // A car set down from its height on a road falls onto its springs, and the rut it
            // digs at its fall it keeps: between what its load sinks and a third more load.
            // What the ground carries under it is what the relation gives for the rut it
            // stands in, to the pascal.
            let ground = soil(material);
            let gentle = bekker(ground, load);
            // (Flat, the carcass carries less of a heavier load: there the gentle load's rut
            // is the deeper one.)
            let shaken = bekker(ground, 1.35 * load);
            let deepest = shaken.depth_m.max(gentle.depth_m);
            assert!(
                wheel.sinkage_m >= gentle.depth_m - 1.0e-6 && wheel.sinkage_m <= deepest + 1.0e-6,
                "{material} sinkage {} vs {} under {load} N",
                wheel.sinkage_m,
                gentle.depth_m
            );
            near(
                wheel.rut_depth_m,
                wheel.sinkage_m,
                &format!("{material} rut"),
            );
            // (The pressure is the relation's for the load's own sinkage: in a rut deeper
            // than the load digs, the ground was packed before the wheel came.)
            let pressure = if gentle.flat {
                220_000.0 + carcass_pressure_pa(load, 2.0 * RADIUS_M)
            } else {
                ground.modulus_pa(0.205) * gentle.depth_m.ppowf(ground.n)
            };
            assert!(
                (wheel.ground_pressure_pa - pressure).abs() < 2.0,
                "{material}: the ground carries {} Pa, the relation {pressure}",
                wheel.ground_pressure_pa
            );
            assert!(
                wheel.compaction_n.abs() < 2.0,
                "{material}: a parked wheel still compacts: {wheel:?}"
            );
            assert!(wheel.soil_friction.is_some(), "{material}");
            assert!(wheel.ground_pressure_pa > 1000.0, "{material}: no pressure");
        }
        // Four wheels in four cells of the layer, and the ground under one reads its rut.
        assert_eq!(sim.ruts().len(), 4, "{material}");
        let z = sim.world().entity(car).unwrap().position[2];
        let under = sim.rut_depth_at(0.8, z + WHEELBASE_M / 2.0);
        let rear = state.wheels[3].rut_depth_m;
        // (At most a tick's recovery behind: a wheel that left the ground for a tick does
        // not press.)
        assert!(
            under <= rear + 1.0e-9 && under >= rear - 2.0e-5,
            "{material}: {under} vs {rear}"
        );
        // The body sits lower than on firm ground, by its rear wheels' rut.
        let sank = y - sim.world().entity(car).unwrap().position[1];
        assert!(
            sank > 0.5 * rear && sank < 1.5 * rear,
            "{material}: the body sank {sank}"
        );
        // Parked in its ruts, the car holds still to the bit, as it does on a road, and its
        // ruts hold with it.
        sim.step(u32::try_from(SOFT_SETTLE_TICKS + 60).unwrap());
        let (before, ruts) = (physics_hash(&sim), rut_depths(&mut sim));
        sim.step(180);
        assert_eq!(
            physics_hash(&sim),
            before,
            "{material}: a parked car's state moved"
        );
        assert_eq!(
            rut_depths(&mut sim),
            ruts,
            "{material}: a parked car's ruts moved"
        );
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

#[test]
fn a_car_dropped_on_mud_digs_no_deeper_than_its_settle_shakes_it() {
    // The car of the scenes starts with its wheels just touching the ground and falls onto
    // its springs: the load the ground answers at follows at its rate, so the rut is the
    // settled load's, within a third, on every soft ground.
    for material in ["mud", "sand", "ploughed_field", "snow"] {
        let (mut sim, car) = sim_on(Some(material));
        sim.set_vehicle_input(car, stopped()).unwrap();
        sim.step(240);
        let state = sim.vehicle(car).unwrap();
        for wheel in &state.wheels {
            let load = wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n;
            let settled = bekker(soil(material), load).depth_m;
            assert!(
                wheel.sinkage_m >= settled - 1.0e-6 && wheel.sinkage_m <= 1.33 * settled,
                "{material}: {} vs the settled {}",
                wheel.sinkage_m,
                settled
            );
        }
    }
}

#[test]
fn firm_ground_leaves_no_sinkage_and_no_rut() {
    for ground in [None, Some("asphalt"), Some("gravel")] {
        let (mut sim, car) = sim_on(ground);
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(180);
        sim.set_vehicle_input(car, stopped()).unwrap();
        until_slow(&mut sim, car, 0.01, 600);
        assert!(sim.ruts().is_empty(), "{ground:?}");
        for wheel in sim.vehicle(car).unwrap().wheels {
            assert_eq!(wheel.sinkage_m, 0.0, "{ground:?}");
            assert_eq!(wheel.rut_depth_m, 0.0);
            assert_eq!(wheel.compaction_n, 0.0);
            assert_eq!(wheel.ground_pressure_pa, 0.0);
            assert_eq!(wheel.soil_friction, None);
        }
        assert!(sim.into_world().deformation.is_none());
    }
}

#[test]
fn a_driving_car_pays_for_its_rut_once_and_stands_in_it_after() {
    let (mut sim, car) = sim_on(Some("mud"));
    let start_z = sim.world().entity(car).unwrap().position[2];
    sim.set_vehicle_input(car, full_throttle()).unwrap();
    // Fresh ground: as it rolls, every wheel pays for its rut.
    let mut compacting = [false; 4];
    for _ in 0..30 {
        sim.step(1);
        for (seen, wheel) in compacting.iter_mut().zip(sim.vehicle(car).unwrap().wheels) {
            *seen |= wheel.compaction_n > 100.0;
        }
    }
    assert!(compacting.iter().all(|seen| *seen), "{compacting:?}");
    sim.step(90);
    let mid = sim.ruts().len();
    assert!(mid > 8, "the car left {mid} ruts");
    // It stops in its own ruts: nothing left to compact.
    sim.set_vehicle_input(car, stopped()).unwrap();
    until_slow(&mut sim, car, 0.01, 600);
    let mut quiet = Vec::new();
    for _ in 0..12 {
        sim.step(60);
        quiet.push(
            sim.vehicle(car)
                .unwrap()
                .wheels
                .iter()
                .map(|wheel| wheel.compaction_n.abs())
                .fold(0.0, f64::max),
        );
    }
    let parked = sim.vehicle(car).unwrap();
    for wheel in &parked.wheels {
        assert!(
            quiet.last().copied().unwrap_or(1.0) < 1.0,
            "a wheel in its own rut still compacts: {quiet:?} {wheel:?}"
        );
        assert!(
            (wheel.rut_depth_m - wheel.sinkage_m).abs() < 1.0e-6,
            "the rut under the wheel: {wheel:?}"
        );
    }
    let driven = travelled(&sim, car, start_z);
    assert!(driven > 1.5, "the car drove {driven} m in 2 s");
    assert!(
        driven < 6.0,
        "on mud the car drove {driven} m in 2 s, as on a road"
    );
    // A rut behind the car is still there.
    let behind = sim.rut_depth_at(0.8, start_z + WHEELBASE_M / 2.0);
    assert!(behind > 0.005, "the rut behind the car is {behind} deep");
    // Paid once: the work of the four ruts is what fresh ground costs, over the way.
    let work: f64 = sim
        .vehicle(car)
        .unwrap()
        .wheels
        .iter()
        .map(|wheel| wheel.compaction_n)
        .sum();
    assert!(work.abs() < 4.0, "a parked car still pays {work} N");
    // The layer goes into the document with the run's world, and comes back from it.
    let ruts = sim.ruts().len();
    let depth = sim.rut_depth_at(0.8, start_z + WHEELBASE_M / 2.0);
    let world = sim.into_world();
    let deformation = world
        .deformation
        .as_ref()
        .expect("the document keeps the ruts");
    assert_eq!(deformation.cells.len(), ruts);
    let again = Sim::new(world).unwrap();
    assert_eq!(again.ruts().len(), ruts);
    assert!((again.rut_depth_at(0.8, start_z + WHEELBASE_M / 2.0) - depth).abs() < 1.0e-9);
}

#[test]
fn a_rut_holds_a_coasting_car_back_harder_than_a_road() {
    let stop = |ground: Option<&str>| {
        let (mut sim, car) = sim_on(ground);
        let start_z = sim.world().entity(car).unwrap().position[2];
        sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 10.0], [0.0; 3], None)
            .unwrap();
        until_slow(&mut sim, car, 0.05, 60 * 120);
        travelled(&sim, car, start_z)
    };
    let road = stop(None);
    let mud = stop(Some("mud"));
    let sand = stop(Some("sand"));
    assert!(mud < 0.8 * road, "mud {mud} m vs road {road} m");
    assert!(sand < mud, "sand {sand} m vs mud {mud} m");
}

#[test]
fn the_default_car_drives_on_mud_and_bogs_down_in_deep_mud() {
    let drive = |ground: &str, ticks| {
        let (mut sim, car) = sim_on(Some(ground));
        let start_z = sim.world().entity(car).unwrap().position[2];
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(ticks);
        let state = sim.vehicle(car).unwrap();
        (travelled(&sim, car, start_z), state)
    };
    let (mud, on_mud) = drive("mud", 300);
    assert!(mud > 8.0, "on mud the car drove {mud} m in 5 s");
    assert!(on_mud.speed_mps > 2.0, "on mud: {}", on_mud.speed_mps);
    // On a road it is far faster: the rut is what holds it back.
    let (road, _) = drive("asphalt", 300);
    assert!(mud < 0.7 * road, "mud {mud} m vs road {road} m in 5 s");
    let (deep, on_deep) = drive("deep_mud", 300);
    assert!(
        deep < 0.6 * mud,
        "in deep mud the car drove {deep} m in 5 s, on mud {mud} m"
    );
    // To its hubs: the engine asks less of the driven wheels than the soil still leaves them,
    // so they turn slowly, and the rut is what holds the car.
    for (i, wheel) in on_deep.wheels.iter().enumerate() {
        // The fronts, lighter, to 16 cm; the rears to their hubs.
        assert!(
            wheel.sinkage_m > if i < 2 { 0.12 } else { 0.25 },
            "in deep mud: {:?}",
            on_deep.wheels
        );
        assert!(
            wheel.sinkage_m <= RADIUS_M,
            "a wheel sinks at most to its hub"
        );
    }
    assert!(
        on_deep.speed_mps < 0.6 * on_mud.speed_mps,
        "in deep mud {} m/s against {} on mud",
        on_deep.speed_mps,
        on_mud.speed_mps
    );
    assert!(sim_problems_are_empty("deep_mud"));
}

/// Whether a run on `ground` at full throttle for five seconds ends without problems.
fn sim_problems_are_empty(ground: &str) -> bool {
    let (mut sim, car) = sim_on(Some(ground));
    sim.set_vehicle_input(car, full_throttle()).unwrap();
    sim.step(300);
    sim.problems().is_empty()
}

#[test]
fn a_rut_springs_back_in_the_time_its_recovery_names() {
    let (mut sim, car) = sim_on(Some("mud"));
    let start_z = sim.world().entity(car).unwrap().position[2];
    sim.step(240);
    let depth = sim.rut_depth_at(0.8, start_z + WHEELBASE_M / 2.0);
    assert!(depth > 0.02, "the rut is {depth} deep");
    // The car drives off; behind it the rut springs back at half a millimetre a second:
    // its 3 to 6 cm in two minutes, and whole in three.
    sim.set_vehicle_input(car, full_throttle()).unwrap();
    sim.step(240);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(60 * 150);
    assert_eq!(sim.rut_depth_at(0.8, start_z + WHEELBASE_M / 2.0), 0.0);
}

#[test]
fn a_lower_tyre_pressure_sinks_less_where_the_tyre_is_the_softer() {
    // The oracle of the design, through the simulation: on a ploughed field the tyre is round
    // at 220 kPa (a rut of 1.5 cm) and flattens at 110 kPa, under what the ground bears, and
    // sinks 0.6 cm; on sand it stays round at either pressure: the same rut.
    let y = settled_y();
    for (material, less) in [("ploughed_field", true), ("sand", false)] {
        let sinks = |pressure_kpa: f64| {
            let mut world = ground(Some(material));
            let car = car_with_pressure(&mut world, [0.0, y, 100.0], pressure_kpa);
            let mut sim = Sim::new(world).unwrap();
            sim.step(240);
            sim.vehicle(car).unwrap().wheels[3].sinkage_m
        };
        let full = sinks(220.0);
        let half = sinks(110.0);
        if less {
            assert!(half < 0.5 * full, "{material}: {full} vs {half}");
        } else {
            // The same rut, as far as the springs' own give under the other tyre.
            assert!(
                (full - half).abs() < 0.03 * full,
                "{material}: {full} vs {half}"
            );
        }
    }
}

#[test]
fn two_runs_on_soft_ground_agree_to_the_bit() {
    let mut hashes = Vec::new();
    for _ in 0..2 {
        let (mut sim, car) = sim_on(Some("mud"));
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(90);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.5,
                steer: 0.3,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        let mut run = Vec::new();
        for _ in 0..180 {
            sim.step(1);
            run.push(sim.state_hash());
        }
        hashes.push(run);
    }
    assert_eq!(hashes[0], hashes[1]);
}

#[test]
fn the_self_aligning_torque_is_read_and_turns_with_the_slip() {
    let (mut sim, car) = sim_on(Some("mud"));
    sim.set_vehicle_input(
        car,
        VehicleInput {
            throttle: 0.8,
            steer: 0.25,
            ..VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(300);
    let state = sim.vehicle(car).unwrap();
    assert!(state.speed_mps > 2.0, "{}", state.speed_mps);
    // Steering left (positive): each front tyre's trail drags its sideways force behind
    // its centre, a moment against the steer: together clearly to the right. (With parallel
    // steering the inner tyre scrubs outwards in a tight turn, and its moment is the other
    // way and small: the axle's is what the driver feels.)
    let fronts: f64 = state
        .wheels
        .iter()
        .take(2)
        .map(|wheel| wheel.aligning_torque_nm)
        .sum();
    assert!(
        fronts < -2.0,
        "a left turn gives a moment to the right: {fronts}"
    );
    // It moves nothing at the back: no wheel there steers (and this car has no steering
    // block, so the front's steering is not a state either).
    assert!(
        state
            .wheels
            .iter()
            .skip(2)
            .all(|wheel| wheel.steer_deg == 0.0)
    );
}

#[test]
fn the_wheels_that_follow_in_a_rut_pay_only_what_they_sink_beyond_it() {
    use gamecraft_sim::vehicle_dynamics::compaction_n;
    // Launched at 10 m/s without throttle on mud, the rear wheels follow in the front
    // wheels' ruts: what they pay for is the depth they sink beyond the fronts', and less
    // than half of what the fronts pay for their own.
    let (mut sim, car) = sim_on(Some("mud"));
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 10.0], [0.0; 3], None)
        .unwrap();
    let mut paid = [0.0; 4];
    let mut way = 0.0;
    for _ in 0..120 {
        sim.step(1);
        let state = sim.vehicle(car).unwrap();
        way += state.speed_mps / 60.0;
        for (sum, wheel) in paid.iter_mut().zip(&state.wheels) {
            *sum += wheel.compaction_n * state.speed_mps / 60.0;
        }
    }
    assert!(way > 10.0, "the car rolled {way} m");
    for (i, sum) in paid.iter().enumerate() {
        eprintln!("wheel {i}: {:.0} N on average", sum / way);
    }
    assert!(paid[0] / way > 250.0, "the fronts paid {:?}", paid);
    assert!(paid[2] < 0.5 * paid[0], "the rears paid {:?}", paid);
    assert!(
        (paid[2] / way) > 20.0,
        "the rears sank deeper than the fronts: {:?}",
        paid
    );
    // The oracle for a front wheel: the work of its rut is what compaction gives for the
    // depth it stands in, less what it had sunk when it started.
    let state = sim.vehicle(car).unwrap();
    let mud = soil("mud");
    let front = state.wheels[0].sinkage_m;
    let whole = compaction_n(
        front,
        0.0,
        0.205,
        mud.modulus_pa(0.205),
        mud.n,
        state.wheels[0].ground_pressure_pa,
        false,
    );
    assert!(
        paid[0] / way > 0.6 * whole && paid[0] / way < 1.1 * whole,
        "the fronts paid {} on average for a rut of {} N",
        paid[0] / way,
        whole
    );
    let _ = compaction_n(
        front,
        front,
        0.205,
        mud.modulus_pa(0.205),
        mud.n,
        1.0,
        false,
    );
}

#[test]
fn a_wheel_on_soft_ground_settles_still_on_the_weakest_ground() {
    // Deep mud is the weakest ground the engine names, where the ground's answer moves most
    // for a change of load: a car set down on it still comes to rest, to the bit, without
    // rocking, and its wheels stand within the radius of their hubs.
    let y = settled_y();
    let (mut sim, car) = sim_at(Some("deep_mud"), y);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(600);
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        assert!(
            wheel.sinkage_m > 0.2 && wheel.sinkage_m <= RADIUS_M,
            "{wheel:?}"
        );
    }
    let before = physics_hash(&sim);
    sim.step(180);
    assert_eq!(
        physics_hash(&sim),
        before,
        "a parked car's state moved on deep mud"
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}
