//! A body that rests on a vehicle, with no joint, weighs on its suspension
//! (`docs/design/vehicle-dynamics.md`, *A resting load*).
//!
//! The wheel model steps a copy of the chassis: the chassis with every dynamic body a joint
//! holds to it. A crate in a truck's bed is held by nothing but its weight and its friction:
//! the library carries it on the chassis through their contacts, and the copy has to feel
//! those contacts too, or its struts hold the truck alone while the truck holds the crate.
//! Here a flatbed of 6 t on four struts carries a loose box of 2 t on its deck. The oracles
//! are closed forms: the struts sag by the load over the number of struts and their rate,
//! the ground carries the truck, its wheels and the load, a load behind the middle loads the
//! rear axle by the lever, the brakes stop the whole mass, and the struts come back up when
//! the load is lifted off.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::{Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Vehicle, Wheel};

/// The flatbed's box: 2.4 m wide, 1.0 m high, 7 m long, its base at the entity's position;
/// its deck is the top face.
const FLATBED: [f64; 3] = [2.4, 1.0, 7.0];
/// The flatbed's body, kilograms.
const TRUCK_KG: f64 = 6000.0;
/// Each wheel's own mass, kilograms.
const WHEEL_KG: f64 = 100.0;
/// The wheels' radius and the struts' rest length, metres.
const RADIUS_M: f64 = 0.5;
const REST_M: f64 = 0.3;
/// The spring rate per kilogram of the body (the default): each strut is
/// `STIFFNESS x TRUCK_KG` newtons per metre.
const STIFFNESS: f64 = 30.0;
/// The tyres, kilopascals.
const TYRE_KPA: f64 = 500.0;
/// Half the track and half the wheelbase, metres: the front axle at -z (the facing).
const HALF_TRACK_M: f64 = 1.0;
const HALF_BASE_M: f64 = 2.5;
/// The load: a box of 1.6 x 1.0 x 1.6 m and 2 t.
const LOAD: [f64; 3] = [1.6, 1.0, 1.6];
const LOAD_KG: f64 = 2000.0;
/// The friction of the load on the deck.
const LOAD_FRICTION: f64 = 0.8;
/// Where the flatbed stands: its wheels just touching the ground.
const START: [f64; 3] = [0.0, REST_M + RADIUS_M, 0.0];
/// How long a scene settles before it is read, ticks.
const SETTLE: u32 = 480;
/// How long it is read over, ticks: the mean.
const OVER: u32 = 60;
/// The brakes: a force over all wheels, newtons.
const BRAKE_N: f64 = 25_200.0;
/// The engine: a force over the two driven wheels, newtons, well within what their tyres
/// hold, so they do not spin up under it.
const ENGINE_N: f64 = 12_000.0;
/// The rolling resistance of the coasting test: a share of the weight on the tyres.
const ROLLING: f64 = 0.08;

/// Each strut's rate, newtons per metre.
fn strut_n_per_m() -> f64 {
    STIFFNESS * TRUCK_KG
}

fn add_flatbed(world: &mut gamecraft_world::World, rolling: f64) -> EntityId {
    let wheel = |x: f64, z: f64, front: bool| Wheel {
        steer: front,
        drive: !front,
        radius_m: RADIUS_M,
        suspension_m: REST_M,
        wheel_mass_kg: Some(WHEEL_KG),
        tyre_pressure_kpa: Some(TYRE_KPA),
        ..Wheel::at([x, 0.0, z])
    };
    let mut vehicle = Vehicle::on(vec![
        wheel(-HALF_TRACK_M, -HALF_BASE_M, true),
        wheel(HALF_TRACK_M, -HALF_BASE_M, true),
        wheel(-HALF_TRACK_M, HALF_BASE_M, false),
        wheel(HALF_TRACK_M, HALF_BASE_M, false),
    ]);
    vehicle.brake_force_n = BRAKE_N;
    vehicle.engine_force_n = ENGINE_N;
    vehicle.rolling_resistance = rolling;
    vehicle.drag = 0.0;
    world
        .add_entity(EntityDraft {
            name: "Flatbed".into(),
            position: START,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: FLATBED,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(TRUCK_KG)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The load on the deck, `z` metres behind the flatbed's middle (positive: towards the
/// rear), dropped from a centimetre over the deck of a flatbed that stands at `deck_y`.
fn add_load(world: &mut gamecraft_world::World, z: f64, deck_y: f64) -> EntityId {
    let mut body = Body::of_mass(LOAD_KG);
    body.friction = Some(LOAD_FRICTION);
    world
        .add_entity(EntityDraft {
            name: "Load".into(),
            position: [START[0], deck_y + 0.01, START[2] + z],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: LOAD,
                    ..Shape::default()
                }),
                Component::Body(body),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// How a flatbed stands, the mean over [`OVER`] ticks: each strut's compression and what
/// each wheel gives the ground.
#[derive(Clone, Debug)]
struct Stand {
    compression_m: Vec<f64>,
    ground_n: Vec<f64>,
}

impl Stand {
    fn read(sim: &mut Sim, truck: EntityId) -> Stand {
        let mut stand = Stand {
            compression_m: vec![0.0; 4],
            ground_n: vec![0.0; 4],
        };
        for _ in 0..OVER {
            sim.step(1);
            let now = sim.vehicle(truck).unwrap();
            for (i, wheel) in now.wheels.iter().enumerate() {
                stand.compression_m[i] += wheel.compression_m / f64::from(OVER);
                stand.ground_n[i] += wheel.ground_force_n / f64::from(OVER);
            }
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        stand
    }

    fn mean_compression(&self) -> f64 {
        self.compression_m.iter().sum::<f64>() / 4.0
    }

    fn ground(&self) -> f64 {
        self.ground_n.iter().sum()
    }

    fn rear(&self) -> f64 {
        self.ground_n[2] + self.ground_n[3]
    }
}

/// The height of the flatbed's deck once it stands, metres.
fn deck_y(sim: &Sim, truck: EntityId) -> f64 {
    common::pos(sim, truck)[1] + FLATBED[1]
}

/// A flatbed that stood [`SETTLE`] ticks, and its simulation.
fn settled() -> (Sim, EntityId) {
    settled_on(0.0)
}

/// A flatbed whose tyres roll with `rolling` of their load, that stood [`SETTLE`] ticks.
fn settled_on(rolling: f64) -> (Sim, EntityId) {
    let mut world = common::flat_world(0.0);
    let truck = add_flatbed(&mut world, rolling);
    let mut sim = Sim::new(world).unwrap();
    sim.step(SETTLE);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    (sim, truck)
}

/// Puts the load on the deck of a standing flatbed, `z` behind its middle, and lets it all
/// settle again.
fn loaded(sim: &mut Sim, truck: EntityId, z: f64) -> EntityId {
    let mut next = sim.world().clone();
    let load = add_load(&mut next, z, deck_y(sim, truck));
    sim.replace_world(next).unwrap();
    sim.step(SETTLE);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    load
}

#[test]
fn a_load_resting_on_the_deck_sags_the_struts_and_loads_the_tyres() {
    let (mut sim, truck) = settled();
    let empty = Stand::read(&mut sim, truck);
    let load = loaded(&mut sim, truck, 0.0);
    let laden = Stand::read(&mut sim, truck);
    let sag = laden.mean_compression() - empty.mean_compression();
    let expected = LOAD_KG * GRAVITY_MPS2 / (4.0 * strut_n_per_m());
    let whole = (TRUCK_KG + 4.0 * WHEEL_KG + LOAD_KG) * GRAVITY_MPS2;
    eprintln!(
        "empty: compression {:?} m, ground {:?} N ({:.0} N); laden: compression {:?} m, \
         ground {:?} N ({:.0} N); sag {:.4} m against {:.4} m; the ground should carry \
         {whole:.0} N; the load at {:?}",
        empty.compression_m,
        empty.ground_n,
        empty.ground(),
        laden.compression_m,
        laden.ground_n,
        laden.ground(),
        sag,
        expected,
        common::pos(&sim, load),
    );
    // The load is on the deck: not slid off, not sunk in.
    let at = common::pos(&sim, load);
    let truck_at = common::pos(&sim, truck);
    assert!(
        (at[1] - deck_y(&sim, truck)).abs() < 0.02 && (at[2] - truck_at[2]).abs() < 0.05,
        "the load rests on the deck: {at:?}, the truck at {truck_at:?}"
    );
    eprintln!(
        "the copy's load: {:?} N",
        sim.vehicle(truck).unwrap().load_n
    );
    assert!(
        ((sag - expected) / expected).abs() < 0.10,
        "each strut sags by the load over four struts: {sag} m against {expected} m"
    );
    for (i, (laden, empty)) in laden
        .compression_m
        .iter()
        .zip(&empty.compression_m)
        .enumerate()
    {
        assert!(
            ((laden - empty - expected) / expected).abs() < 0.10,
            "strut {i} sags by a quarter of the load: {} m against {expected} m",
            laden - empty
        );
    }
    // The brief asks for 2 percent; the tyres read the weight to a part in a thousand once
    // the copy feels the load, and 1.6 percent over it while it did not (the copy, pushed
    // up by struts that hold the load, accelerates upward in every tick). Half a percent.
    assert!(
        ((laden.ground() - whole) / whole).abs() < 0.005,
        "the tyres carry the truck, its wheels and the load: {} N against {whole} N",
        laden.ground()
    );
    // The copy reads the load's weight.
    let load_n = sim.vehicle(truck).unwrap().load_n;
    assert!(
        (load_n[1] + LOAD_KG * GRAVITY_MPS2).abs() < 0.01 * LOAD_KG * GRAVITY_MPS2,
        "{load_n:?}"
    );
}

#[test]
fn a_load_behind_the_middle_loads_the_rear_axle_by_its_lever() {
    // The load 2 m behind the middle, the rear axle 2.5 m behind it and the front 2.5 m
    // ahead: the rear axle takes (2 + 2.5) / 5 of the load, the front the rest.
    const BEHIND_M: f64 = 2.0;
    let (mut sim, truck) = settled();
    let empty = Stand::read(&mut sim, truck);
    let load = loaded(&mut sim, truck, BEHIND_M);
    let laden = Stand::read(&mut sim, truck);
    let weight = LOAD_KG * GRAVITY_MPS2;
    let rear_share = (BEHIND_M + HALF_BASE_M) / (2.0 * HALF_BASE_M);
    let rear = laden.rear() - empty.rear();
    let front = (laden.ground() - laden.rear()) - (empty.ground() - empty.rear());
    eprintln!(
        "load {:?}: rear axle +{rear:.0} N against {:.0}, front +{front:.0} N against {:.0}",
        common::pos(&sim, load),
        rear_share * weight,
        (1.0 - rear_share) * weight,
    );
    let at = common::pos(&sim, load);
    let truck_at = common::pos(&sim, truck);
    assert!(
        (at[2] - truck_at[2] - BEHIND_M).abs() < 0.05,
        "the load stays where it was put on the deck: {at:?}, the truck at {truck_at:?}"
    );
    // The brief asks for 10 percent; the lever holds to 1.3 once the copy feels the load,
    // and the rear took 9.6 percent too much while it did not. Five percent.
    assert!(
        ((rear - rear_share * weight) / (rear_share * weight)).abs() < 0.05,
        "the rear axle takes {rear_share} of the load: {rear} N"
    );
    // The front's share is a tenth of the load: within a tenth of the load.
    assert!(
        (front - (1.0 - rear_share) * weight).abs() < 0.10 * weight,
        "the front axle takes the rest: {front} N"
    );
    // The rear struts sag by their share, the front ones by theirs.
    let k = strut_n_per_m();
    let rear_sag = (laden.compression_m[2] + laden.compression_m[3]
        - empty.compression_m[2]
        - empty.compression_m[3])
        / 2.0;
    let expected = rear_share * weight / (2.0 * k);
    assert!(
        ((rear_sag - expected) / expected).abs() < 0.10,
        "the rear struts sag {rear_sag} m against {expected} m"
    );
}

/// A flatbed whose tyres roll with `rolling`, laden or not, driven up to 10 m/s: its
/// simulation, the truck and the load.
fn driven(laden: bool, rolling: f64) -> (Sim, EntityId, Option<EntityId>) {
    let (mut sim, truck) = settled_on(rolling);
    let load = laden.then(|| loaded(&mut sim, truck, 0.0));
    let drive = VehicleInput {
        throttle: 1.0,
        ..VehicleInput::ZERO
    };
    let mut ticks = 0;
    while sim.vehicle(truck).unwrap().speed_mps < 10.0 {
        sim.set_vehicle_input(truck, drive).unwrap();
        sim.step(1);
        ticks += 1;
        assert!(ticks < 3000, "the flatbed reaches 10 m/s");
    }
    eprintln!("laden {laden}: 10 m/s after {ticks} ticks of throttle");
    (sim, truck, load)
}

/// Where the load stands on the deck, along it, metres from the truck's middle.
fn on_deck(sim: &Sim, truck: EntityId, load: Option<EntityId>) -> Option<f64> {
    load.map(|load| common::pos(sim, load)[2] - common::pos(sim, truck)[2])
}

/// A flatbed, laden or not, driven up to 10 m/s and braked to a stop: the speed it braked
/// from, how far it went while it braked, and how far the load slid on the deck meanwhile.
fn braked(laden: bool) -> (f64, f64, f64) {
    let (mut sim, truck, load) = driven(laden, 0.0);
    let from = sim.vehicle(truck).unwrap().speed_mps;
    let start = common::pos(&sim, truck);
    let before = on_deck(&sim, truck, load);
    let brake = VehicleInput {
        brake: 1.0,
        ..VehicleInput::ZERO
    };
    let mut ticks = 0;
    while sim.vehicle(truck).unwrap().speed_mps > 0.05 {
        sim.set_vehicle_input(truck, brake).unwrap();
        sim.step(1);
        ticks += 1;
        if ticks == 30 {
            let now = sim.vehicle(truck).unwrap();
            for wheel in &now.wheels {
                eprintln!(
                    "braking at {:.2} m/s: brake {:.0} N m, along {:.0} N, ground {:.0} N, \
                     slip {:.3}, skid {:.2}, spin {:.2} rad/s",
                    now.speed_mps,
                    wheel.brake_torque_nm,
                    wheel.longitudinal_force_n,
                    wheel.ground_force_n,
                    wheel.slip_ratio,
                    wheel.skid,
                    wheel.spin_rad_s
                );
            }
        }
        assert!(ticks < 3000, "the flatbed stops");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    eprintln!("laden {laden}: stopped after {ticks} ticks of brake");
    let end = common::pos(&sim, truck);
    let (dx, dz) = (end[0] - start[0], end[2] - start[2]);
    let went = (dx * dx + dz * dz).sqrt();
    let slid = match (before, on_deck(&sim, truck, load)) {
        (Some(before), Some(after)) => (after - before).abs(),
        _ => 0.0,
    };
    (from, went, slid)
}

#[test]
fn the_brakes_stop_the_load_with_the_truck() {
    // The brakes are a force over the wheels: `d = v^2 m / (2 F)` for the mass they stop,
    // the truck, its wheels and the load, while the tyres hold (3 m/s^2, well within) and
    // the load holds on the deck (3 m/s^2 against its friction of 0.8 g).
    let (from, went, slid) = braked(true);
    let mass = TRUCK_KG + 4.0 * WHEEL_KG + LOAD_KG;
    let expected = from * from * mass / (2.0 * BRAKE_N);
    let (empty_from, empty_went, _) = braked(false);
    let empty_expected = empty_from * empty_from * (mass - LOAD_KG) / (2.0 * BRAKE_N);
    eprintln!(
        "laden from {from:.2} m/s: {went:.2} m against {expected:.2} m, the load slid {slid:.3} m; \
         empty from {empty_from:.2} m/s: {empty_went:.2} m against {empty_expected:.2} m"
    );
    assert!(
        slid < 0.05,
        "the load holds on the deck under the brakes: it slid {slid} m"
    );
    assert!(
        ((went - expected) / expected).abs() < 0.10,
        "the laden flatbed stops in {went} m against {expected} m"
    );
    assert!(
        ((empty_went - empty_expected) / empty_expected).abs() < 0.10,
        "the empty flatbed stops in {empty_went} m against {empty_expected} m"
    );
}

/// A flatbed whose tyres roll with [`ROLLING`], laden or not, driven up to 10 m/s and let
/// coast: how long it takes to lose 5 m/s, seconds, and how far the load slid meanwhile.
fn coasted(laden: bool) -> (f64, f64) {
    let (mut sim, truck, load) = driven(laden, ROLLING);
    let from = sim.vehicle(truck).unwrap().speed_mps;
    let before = on_deck(&sim, truck, load);
    let mut ticks = 0u32;
    while sim.vehicle(truck).unwrap().speed_mps > from - 5.0 {
        sim.set_vehicle_input(truck, VehicleInput::ZERO).unwrap();
        sim.step(1);
        ticks += 1;
        assert!(ticks < 6000, "the flatbed slows down");
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let slid = match (before, on_deck(&sim, truck, load)) {
        (Some(before), Some(after)) => (after - before).abs(),
        _ => 0.0,
    };
    (f64::from(ticks) * gamecraft_sim::DT, slid)
}

#[test]
fn the_tyres_roll_under_the_load() {
    // Rolling resistance is a share of the weight on the tyres: the truck's and the load's.
    // It slows the whole mass, wheels included: `t = dv (M + m + wheels) / (c g (M + m))`.
    let (laden, slid) = coasted(true);
    let (empty, _) = coasted(false);
    let rolls = |kg: f64| ROLLING * GRAVITY_MPS2 * kg;
    let expected = 5.0 * (TRUCK_KG + 4.0 * WHEEL_KG + LOAD_KG) / rolls(TRUCK_KG + LOAD_KG);
    let empty_expected = 5.0 * (TRUCK_KG + 4.0 * WHEEL_KG) / rolls(TRUCK_KG);
    eprintln!(
        "coasting from 10 to 5 m/s: laden {laden:.2} s against {expected:.2} s (the load slid \
         {slid:.3} m), empty {empty:.2} s against {empty_expected:.2} s"
    );
    assert!(slid < 0.05, "the load holds on the deck: it slid {slid} m");
    assert!(
        ((empty - empty_expected) / empty_expected).abs() < 0.10,
        "the empty flatbed coasts {empty} s against {empty_expected} s"
    );
    assert!(
        ((laden - expected) / expected).abs() < 0.10,
        "the laden flatbed coasts {laden} s against {expected} s"
    );
}

#[test]
fn lifting_the_load_off_lets_the_struts_back_up() {
    let (mut sim, truck) = settled();
    let empty = Stand::read(&mut sim, truck);
    let load = loaded(&mut sim, truck, 0.0);
    let laden = Stand::read(&mut sim, truck);
    let mut next = sim.world().clone();
    assert!(next.remove_entity(load).is_some());
    sim.replace_world(next).unwrap();
    sim.step(SETTLE);
    let after = Stand::read(&mut sim, truck);
    let expected = LOAD_KG * GRAVITY_MPS2 / (4.0 * strut_n_per_m());
    eprintln!(
        "empty {:?}, laden {:?}, lifted {:?} m",
        empty.compression_m, laden.compression_m, after.compression_m
    );
    // Laden, the struts were down; lifted, they stand where they stood empty.
    assert!(
        laden.mean_compression() - empty.mean_compression() > 0.5 * expected,
        "the load sagged the struts first: {:?} against {:?}",
        laden.compression_m,
        empty.compression_m
    );
    for (i, (after, empty)) in after
        .compression_m
        .iter()
        .zip(&empty.compression_m)
        .enumerate()
    {
        assert!(
            (after - empty).abs() < 0.05 * expected,
            "strut {i} is back where it stood empty: {after} m against {empty} m"
        );
    }
    assert!(
        ((after.ground() - empty.ground()) / empty.ground()).abs() < 0.005,
        "the tyres carry the truck alone again: {} N against {} N",
        after.ground(),
        empty.ground()
    );
}
