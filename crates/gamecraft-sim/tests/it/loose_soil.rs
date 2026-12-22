//! Loose soil under a wheel (`docs/design/soil.md`, *Loose soil under a wheel*): where the
//! soil layer lies deep enough, a wheel finds the soil's own softness as loose ground,
//! Bekker's relation and all, over firm ground and over a soft surface alike; a dressing too
//! thin to hold a rut is not felt, and between the two the loose soil counts more the deeper
//! it lies; the rut a heap takes springs back at the soil's rate; the world's entry of the
//! soil is what its heap has; a car is held back more by a deep heap than by a thin one; and
//! two runs agree, to the bit.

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
use gamecraft_sim::vehicle_dynamics::{carcass_pressure_pa, sinkage};
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::limits::{SOIL_LOOSE_DEPTH_M, SOIL_LOOSE_FADE_M};
use gamecraft_world::loose_share;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Shape, ShapeKind, SoftGround, SoftGroundEntry, Soil,
    SoilEntry, SoilLayer, SoilSample, Vehicle, Wheel,
};

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
const DEFAULT_BRAKE_N: f64 = 10_000.0;
/// Where the car stands and where it drives (it faces -z). The flat world's samples are a
/// 256 m square about the origin, 4 m apart, so the heap covers the samples of these columns
/// and rows: 20 m either side of the car, and from 32 m to 112 m north.
const CAR_Z: f64 = 100.0;
const HEAP_ROWS: std::ops::RangeInclusive<u32> = 40..=60;
const HEAP_COLS: std::ops::RangeInclusive<u32> = 30..=34;

/// A flat world whose ground is the engine's surface `material` (as `soft_ground.rs` has it).
fn ground(material: Option<&str>) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    if let Some(material) = material {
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

/// The car of `soft_ground.rs`: a box of `MASS_KG` on four tyred wheels at 220 kPa, its
/// steering wheels in front (the entity's -z, its facing) and its driven wheels behind.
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
    let mut world = self::ground(ground);
    let car = car(&mut world, [0.0, REST_M + RADIUS_M, CAR_Z]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// Where the car rests on firm ground, its springs settled.
fn settled_y() -> f64 {
    let (mut sim, car) = sim_on(None);
    sim.step(180);
    sim.world().entity(car).unwrap().position[1]
}

/// `ground` with `fill_m` of loose `soil` lying on every sample of the heap, and `entry` over
/// the engine's soil of that name when given.
fn heaped(
    material: Option<&str>,
    soil: &str,
    fill_m: f64,
    entry: Option<SoilEntry>,
) -> gamecraft_world::World {
    let mut world = ground(material);
    if let Some(entry) = entry {
        world.soils.insert(soil.to_owned(), entry);
    }
    let mut layer = SoilLayer::new();
    if fill_m > 0.0 {
        for row in HEAP_ROWS.clone() {
            for col in HEAP_COLS.clone() {
                layer.put(SoilSample::new([col, row], 0.0, fill_m, Some(soil)));
            }
        }
    }
    world.soil = Some(layer);
    assert!(world.validate().is_ok());
    world
}

/// A loaded dump truck: 30 t on six tyres 0.6 m wide and 0.55 m in radius at 300 kPa (a
/// wheel with its tyre 150 kg), two steering wheels in front and four driven behind, its
/// engine pushing with half its weight (a loaded haul truck's gradeability), in a body of
/// 3.5 x 1.6 x 9 m whose underside clears the ground by the wheels' radius less their
/// suspension.
fn truck(world: &mut gamecraft_world::World, position: [f64; 3]) -> EntityId {
    let wheel = |x: f64, z: f64, steer: bool| Wheel {
        position: [x, 0.0, z],
        radius_m: 0.55,
        steer,
        drive: !steer,
        tyre_pressure_kpa: Some(300.0),
        tyre_width_m: Some(0.6),
        wheel_mass_kg: Some(150.0),
        ..Wheel::default()
    };
    world
        .add_entity(EntityDraft {
            name: "Truck".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [3.5, 1.6, 9.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(30_000.0)),
                Component::Vehicle(Vehicle {
                    brake_force_n: 100_000.0,
                    engine_force_n: 150_000.0,
                    ..Vehicle::on(vec![
                        wheel(-1.4, -3.2, true),
                        wheel(1.4, -3.2, true),
                        wheel(-1.4, 1.5, false),
                        wheel(1.4, 1.5, false),
                        wheel(-1.4, 3.0, false),
                        wheel(1.4, 3.0, false),
                    ])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Where the truck rests on firm ground, its springs settled.
fn truck_settled_y() -> f64 {
    let mut world = ground(None);
    let truck = truck(&mut world, [0.0, 0.3 + 0.55, CAR_Z]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    sim.world().entity(truck).unwrap().position[1]
}

/// The car on the heap of `fill_m` of `soil` over `ground`, set down where its wheels just
/// touch the heap, and a simulation of it, started.
fn sim_on_heap(
    material: Option<&str>,
    soil: &str,
    fill_m: f64,
    entry: Option<SoilEntry>,
) -> (Sim, EntityId) {
    let mut world = heaped(material, soil, fill_m, entry);
    let car = car(&mut world, [0.0, settled_y() + fill_m, CAR_Z]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// The truck on the heap of `fill_m` of `soil` over `ground`, set down where its wheels just
/// touch the heap, settled for two seconds, and a simulation of it.
fn truck_on_heap(
    material: Option<&str>,
    soil: &str,
    fill_m: f64,
    entry: Option<SoilEntry>,
) -> (Sim, EntityId) {
    let mut world = heaped(material, soil, fill_m, entry);
    let truck = truck(&mut world, [0.0, truck_settled_y() + fill_m, CAR_Z]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    (sim, truck)
}

/// What Bekker's relation gives for a wheel of this car under `load_n` on `ground`.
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

fn near(found: f64, want: f64, what: &str) {
    assert!(
        (found - want).abs() < 2.0e-3,
        "{what}: {found} is not {want}"
    );
}

/// A hash of the physics alone: every body's pose, velocity and sleeping flag, and what the
/// wheels keep, their sinkage with it.
fn physics_hash(sim: &Sim) -> u64 {
    let mut hasher = gamecraft_math::StateHasher::new();
    sim.physics().write_state(&mut hasher);
    hasher.finish()
}

/// Parks the car on the heap for four seconds and says, per wheel, where its sinkage stands
/// against what Bekker's relation gives under its load for `loose`: the band a set-down car
/// digs ([`gentle`, `shaken`], as `soft_ground.rs` reads it), the rut it stands in, and the
/// pressure the ground carries.
fn parked_where(
    material: Option<&str>,
    soil: &str,
    fill_m: f64,
    entry: Option<SoilEntry>,
    loose: SoftGround,
    label: &str,
) {
    let y = settled_y() + fill_m;
    let (mut sim, car) = sim_on_heap(material, soil, fill_m, entry);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(240);
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        let load = wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n;
        let gentle = bekker(loose, load);
        let shaken = bekker(loose, 1.35 * load);
        let deepest = shaken.depth_m.max(gentle.depth_m);
        assert!(
            wheel.sinkage_m >= gentle.depth_m - 1.0e-6 && wheel.sinkage_m <= deepest + 1.0e-6,
            "{label} sinkage {} vs {} under {load} N",
            wheel.sinkage_m,
            gentle.depth_m
        );
        near(wheel.rut_depth_m, wheel.sinkage_m, &format!("{label} rut"));
        let pressure = if gentle.flat {
            220_000.0 + carcass_pressure_pa(load, 2.0 * RADIUS_M)
        } else {
            loose.modulus_pa(0.205) * gentle.depth_m.ppowf(loose.n)
        };
        assert!(
            (wheel.ground_pressure_pa - pressure).abs() < 2.0,
            "{label}: the ground carries {} Pa, the relation {pressure}",
            wheel.ground_pressure_pa
        );
        assert!(wheel.soil_friction.is_some(), "{label}");
    }
    assert_eq!(sim.ruts().len(), 4, "{label}");
    let rear = state.wheels[3].rut_depth_m;
    let sank = y - sim.world().entity(car).unwrap().position[1];
    assert!(
        sank > 0.5 * rear && sank < 1.5 * rear,
        "{label}: the body sank {sank}"
    );
}

#[test]
fn a_wheel_on_a_deep_heap_finds_the_soil_s_own_softness_over_firm_ground_and_over_mud() {
    // A metre of loose sand on firm grass: each wheel sinks to what Bekker's relation gives
    // for the soil's loose softness, as it does on the engine's sand surface, and stands in
    // the rut it dug; the grass under it counts for nothing.
    parked_where(None, "sand", 1.0, None, Soil::SAND.soft, "sand on grass");
    // The same over mud: with the loose soil all there is under the wheel, the surface's own
    // softness under it counts for nothing.
    parked_where(
        Some("mud"),
        "sand",
        1.0,
        None,
        Soil::SAND.soft,
        "sand on mud",
    );
    // Exactly at the depth from which the loose soil is all: the same.
    parked_where(
        None,
        "topsoil",
        SOIL_LOOSE_DEPTH_M,
        None,
        Soil::TOPSOIL.soft,
        "topsoil at the depth",
    );
    // A heap of fresh snow is not the packed snow of a road: the car is in it to its hubs.
    let (mut sim, car) = sim_on_heap(None, "snow", 1.0, None);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(240);
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        let load = wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n;
        let gentle = bekker(Soil::SNOW.soft, load);
        assert!(
            gentle.depth_m > 2.0 * bekker(SoftGround::SNOW, load).depth_m,
            "fresh snow is far softer than a snow road: {}",
            gentle.depth_m
        );
        assert!(
            wheel.sinkage_m >= gentle.depth_m.min(RADIUS_M) - 1.0e-6
                && wheel.sinkage_m <= RADIUS_M + 1.0e-6,
            "in fresh snow: {:?}",
            state.wheels
        );
    }
}

#[test]
fn a_dressing_too_thin_to_hold_a_rut_is_not_felt_and_between_it_counts_by_a_smoothed_share() {
    let y = settled_y();
    // Less loose soil than a rut is deep: the wheel crosses it as if it were not there. (The
    // car is set down 4 cm into it, and the firm ground underneath just pushes it out.)
    let (mut sim, car) = sim_on_heap(None, "sand", 0.04, None);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(240);
    let state = sim.vehicle(car).unwrap();
    for wheel in &state.wheels {
        assert!(wheel.sinkage_m < 1.0e-9, "{wheel:?}");
        assert!(wheel.ground_pressure_pa.abs() < 1.0e-9, "{wheel:?}");
        assert!(wheel.soil_friction.is_none(), "{wheel:?}");
    }
    assert!(sim.ruts().is_empty(), "{:?}", rut_depths(&mut sim));
    let sank = y + 0.04 - sim.world().entity(car).unwrap().position[1];
    assert!(
        sank.abs() < 2.0e-3,
        "the car stands on the firm ground: {sank}"
    );

    // 20 cm of sand: the loose soil counts for `loose_share` of the ground, over firm grass
    // and over mud alike, and what the wheel sinks is the two answers so shared.
    let share = loose_share(0.2);
    assert!(share > 0.5 && share < 0.8, "{share}");
    let band = |material: Option<&str>, own: Option<SoftGround>, label: &str| {
        let (mut sim, car) = sim_on_heap(material, "sand", 0.2, None);
        sim.set_vehicle_input(car, stopped()).unwrap();
        sim.step(240);
        let state = sim.vehicle(car).unwrap();
        for wheel in &state.wheels {
            let load = wheel.spring_force_n + wheel.stop_force_n + wheel.bar_force_n;
            let found = bekker(Soil::SAND.soft, load).depth_m;
            let own_depth = own.map_or(0.0, |own| bekker(own, load).depth_m);
            let gentle = own_depth + (found - own_depth) * share;
            let found_shaken = bekker(Soil::SAND.soft, 1.35 * load).depth_m;
            let own_shaken = own.map_or(0.0, |own| bekker(own, 1.35 * load).depth_m);
            let deepest = gentle.max(own_shaken + (found_shaken - own_shaken) * share);
            assert!(
                wheel.sinkage_m >= gentle - 1.0e-6 && wheel.sinkage_m <= deepest + 1.0e-6,
                "{label}: sinkage {} vs {gentle} (loose alone {found}, own {own_depth})",
                wheel.sinkage_m
            );
            assert!(
                wheel.sinkage_m < 0.85 * found,
                "{label}: a fifth of a metre is not a metre: {}",
                wheel.sinkage_m
            );
            near(wheel.rut_depth_m, wheel.sinkage_m, label);
        }
        let rear = state.wheels[3].rut_depth_m;
        let sank = y + 0.2 - sim.world().entity(car).unwrap().position[1];
        assert!(
            sank > 0.5 * rear && sank < 1.5 * rear,
            "{label}: the body sank {sank}"
        );
    };
    band(None, None, "20 cm of sand on grass");
    band(Some("mud"), Some(SoftGround::MUD), "20 cm of sand on mud");
    // Over mud the band's own answer shows: on 20 cm of sand the wheel sinks less than on
    // the mud surface alone where sand is the firmer of the two.
    let (mut sim, car) = sim_on_heap(Some("mud"), "gravel", 0.2, None);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(240);
    let on_both = sim.vehicle(car).unwrap().wheels[3].sinkage_m;
    let (mut sim, _) = sim_on(Some("mud"));
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(240);
    let on_mud = sim.vehicle(car).unwrap().wheels[3].sinkage_m;
    assert!(
        on_both < on_mud - 2.0e-3,
        "gravel over mud {on_both} vs mud alone {on_mud}"
    );
    // The share: nothing at a rut's depth, all from SOIL_LOOSE_DEPTH_M, eased in between.
    assert_eq!(loose_share(SOIL_LOOSE_FADE_M), 0.0);
    assert_eq!(loose_share(SOIL_LOOSE_DEPTH_M), 1.0);
    assert!((loose_share(0.5 * (SOIL_LOOSE_FADE_M + SOIL_LOOSE_DEPTH_M)) - 0.5).abs() < 1e-12);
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
fn the_rut_a_heap_takes_springs_back_at_the_soil_s_rate() {
    // A heap of topsoil (the tilled loam: a rut of 2 cm, which the car drives on) whose entry
    // says how fast its rut springs back.
    let drive_off = |recovery_mps: f64| {
        let entry = SoilEntry {
            soft: SoftGroundEntry {
                recovery_mps: Some(recovery_mps),
                ..SoftGroundEntry::default()
            },
            ..SoilEntry::default()
        };
        let (mut sim, car) = sim_on_heap(None, "topsoil", 1.0, Some(entry));
        let start_z = sim.world().entity(car).unwrap().position[2];
        sim.step(60);
        // Parked three seconds: the wheels sink into the loose soil and press their cells.
        sim.set_vehicle_input(car, stopped()).unwrap();
        sim.step(180);
        let cell_z = start_z + WHEELBASE_M / 2.0;
        let pressed = sim.rut_depth_at(0.8, cell_z);
        assert!(pressed > 0.01, "the rut is {pressed} deep");
        // It drives off the cells it pressed, and they spring back at the soil's rate: none
        // at all where the soil's entry says so, a fifth of a millimetre a second otherwise
        // (6 mm in the thirty seconds it waits).
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(300);
        sim.set_vehicle_input(car, VehicleInput::ZERO).unwrap();
        assert!(
            travelled(&sim, car, start_z) > 6.0,
            "the car drove {} m off its ruts",
            travelled(&sim, car, start_z)
        );
        let left = sim.rut_depth_at(0.8, cell_z);
        assert!(left > 0.01, "the rut it left is {left} deep");
        sim.step(30 * 60);
        let later = sim.rut_depth_at(0.8, cell_z);
        (left, later)
    };
    let (left, later) = drive_off(0.0);
    assert!(
        (left - later).abs() < 1.0e-9,
        "{left} to {later}: a rut that does not spring back"
    );
    let (left, later) = drive_off(0.0002);
    assert!(
        left - later > 0.0002 * 25.0,
        "0.2 mm a second for thirty seconds: {left} to {later}"
    );
    assert!(
        later >= left - 0.0002 * 30.0 - 1.0e-9,
        "and no faster: {left} to {later}"
    );
}

#[test]
fn the_world_s_entry_of_the_soil_is_what_its_heap_has_and_two_runs_agree_to_the_bit() {
    let entry = SoilEntry {
        soft: SoftGroundEntry {
            n: Some(1.0),
            k_phi_pa: Some(3.0e6),
            ..SoftGroundEntry::default()
        },
        ..SoilEntry::default()
    };
    let sand = gamecraft_world::SoftGround {
        n: 1.0,
        k_phi_pa: 3.0e6,
        ..Soil::SAND.soft
    };
    parked_where(None, "sand", 1.0, Some(entry), sand, "a world's sand");
    // The heap of a soil the engine does not know is as soft as earth, and says so.
    let lump = SoilEntry {
        density_kg_m3: Some(1800.0),
        repose_deg: Some(30.0),
        cut_resistance_mpa: Some(6.0),
        ..SoilEntry::default()
    };
    parked_where(
        None,
        "ballast",
        1.0,
        Some(lump),
        Soil::EARTH.soft,
        "ballast as earth",
    );
    // Two runs agree, to the bit.
    let run = || {
        let (mut sim, car) = sim_on_heap(Some("mud"), "topsoil", 0.2, None);
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(300);
        sim.set_vehicle_input(car, stopped()).unwrap();
        sim.step(180);
        physics_hash(&sim)
    };
    assert_eq!(run(), run());
}

#[test]
fn a_deep_heap_holds_the_car_back_and_a_heap_of_sand_stops_it() {
    let drive = |soil: &str, fill_m: f64| {
        let (mut sim, car) = sim_on_heap(Some("asphalt"), soil, fill_m, None);
        let start_z = sim.world().entity(car).unwrap().position[2];
        // Settled on the heap before it sets off, as it is on the road.
        sim.step(120);
        sim.set_vehicle_input(car, full_throttle()).unwrap();
        sim.step(300);
        let state = sim.vehicle(car).unwrap();
        assert!(
            sim.problems().is_empty(),
            "{soil} {fill_m}: {:?}",
            sim.problems()
        );
        (
            start_z - sim.world().entity(car).unwrap().position[2],
            state.speed_mps,
        )
    };
    let (road, road_mps) = drive("sand", 0.0);
    let (thin, _) = drive("earth", 0.1);
    let (thick, thick_mps) = drive("earth", 1.0);
    let (sand, sand_mps) = drive("sand", 1.0);
    assert!(road > 35.0, "on the road the car drove {road} m in 5 s");
    assert!(road_mps > 8.0, "{}", road_mps);
    // A metre of loose earth (the loam of the engine's mud) holds the car to a quarter of
    // the road, but it crosses: the default car is no off-roader, and it is in it to 3 cm.
    assert!(
        thick > 5.0 && thick < 0.5 * road,
        "through a metre of earth the car drove {thick} m, on the road {road}"
    );
    assert!(thick_mps > 3.0, "{}", thick_mps);
    // A dressing of 10 cm counts for a tenth: it costs the car a few percent at most.
    assert!(
        thin > 0.9 * road && thin < thick + road,
        "thin {thin}, thick {thick}, road {road}"
    );
    assert!(thin > thick, "thin {thin}, thick {thick}");
    // Dry sand loose is the engine's own sand: a rut of 12 cm, and the car is stopped by it
    // within its own length, its wheels turning.
    assert!(
        sand < 2.5 && sand_mps < 0.5,
        "through a metre of sand the car drove {sand} m at {sand_mps} m/s"
    );
}

#[test]
fn a_loaded_truck_sinks_into_a_heap_of_earth_and_crosses_it_but_bogs_down_in_clay_and_snow() {
    // The brief's test: at a fixed throttle the truck crosses firm ground, and on a deep
    // heap of the softest soils it bogs down (it moves less than its own length in five
    // seconds). On a heap of earth it sinks in visibly, to its tyres' bottoms, and crosses.
    let drive = |soil: &str, fill_m: f64| {
        let (mut sim, truck) = truck_on_heap(Some("asphalt"), soil, fill_m, None);
        let start_z = sim.world().entity(truck).unwrap().position[2];
        sim.set_vehicle_input(truck, full_throttle()).unwrap();
        sim.step(300);
        let state = sim.vehicle(truck).unwrap();
        assert!(
            sim.problems().is_empty(),
            "{soil} {fill_m}: {:?}",
            sim.problems()
        );
        (
            start_z - sim.world().entity(truck).unwrap().position[2],
            state.speed_mps,
            state
                .wheels
                .iter()
                .map(|wheel| wheel.sinkage_m)
                .fold(f64::INFINITY, f64::min),
            // How far the truck sat down in all, from where it was set down: its wheels'
            // ruts, and the snow and the clay its wheels packed, which settled under it
            // (`docs/design/soil.md`, *Compaction by wheels*).
            truck_settled_y() + fill_m - sim.world().entity(truck).unwrap().position[1],
        )
    };
    let (road, road_mps, road_sink, road_drop) = drive("sand", 0.0);
    let (earth, earth_mps, earth_sink, _) = drive("earth", 1.0);
    let (clay, clay_mps, clay_sink, _) = drive("clay", 1.0);
    let (snow, _, snow_sink, snow_drop) = drive("snow", 1.0);
    assert!(road > 20.0, "on the road the truck drove {road} m in 5 s");
    assert!(road_mps > 5.0, "{}", road_mps);
    assert_eq!(road_sink, 0.0);
    assert!(
        road_drop < 0.01,
        "the truck sat down {road_drop} m on the road"
    );
    // A heap of earth: every wheel in it to its tyre's bottom and more, and the truck
    // crosses it, slower than the road.
    assert!(
        earth_sink > 0.05,
        "the truck sank {earth_sink} m into the earth"
    );
    assert!(
        earth > 0.5 * road && earth_mps > 0.5 * road_mps,
        "through a metre of earth the truck drove {earth} m at {earth_mps} m/s, on the road \
         {road} m at {road_mps} m/s"
    );
    // The softest soils: a saturated clay with no shear to speak of, and fresh snow, stop it
    // within its own length.
    assert!(
        clay < 4.0 && clay_mps < 0.5 && clay_sink > 0.05,
        "in a metre of clay the truck drove {clay} m at {clay_mps} m/s (sunk {clay_sink})"
    );
    // In fresh snow the truck is in to its hubs: sat down over half a metre, its wheels
    // packed what they went through and the snow settled under the body, so a wheel the
    // body took the load of reads less than its tyre's height while the body lies in it.
    assert!(
        snow < 4.0 && snow_sink > 0.05 && snow_drop > 0.5,
        "in a metre of snow the truck drove {snow} m (sunk {snow_sink}, sat down {snow_drop})"
    );
}

fn travelled(sim: &Sim, car: EntityId, from_z: f64) -> f64 {
    from_z - sim.world().entity(car).unwrap().position[2]
}
