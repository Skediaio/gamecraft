//! A body that carries soil (`docs/design/soil.md`, *Bodies that carry*): a `tool` of kind
//! `body` takes what a bucket dumps over it, up to its capacity, and what it cannot hold falls
//! beside it; it weighs its load; tipped past its tip angle by an actuator it lets its load
//! out through its tail over a second, as a strip behind it, and not at all with its tail up;
//! a laden truck sits lower on its suspension and accelerates less than an empty one; and
//! volume is conserved at every tick.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_sim::{Sim, SimError, TOOL_BODY_DUMP_TICKS, VehicleInput};
use gamecraft_world::joint::{Fixed, Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Joint, JointKind, Layers,
    Shape, ShapeKind, SoilLoad, Terrain, TerrainSource, Tool, Vehicle, Wheel, World,
};

/// The ground's cell, metres.
const CELL: f64 = 0.25;
/// The truck body: 2.4 m wide, 0.2 m thick and 5.6 m long, its tail at its +z end.
const BED: [f64; 3] = [2.4, 0.2, 5.6];
/// The body's tail: along its rear end, at mid-thickness.
const TAIL: [[f64; 3]; 2] = [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]];
const SAND_KG_M3: f64 = 1600.0;
const MACHINE: &str = "machine";

fn machine_layer() -> Component {
    Component::Collision(Collision {
        layer: Some(MACHINE.to_owned()),
        collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
    })
}

/// A flat world, 32 m square at cells of [`CELL`], whose ground is sand, with the collision
/// layer `machine` for the parts of a machine.
fn sand_world() -> World {
    let mut world = World::new("dump-body", 11);
    world.physics = Some(Layers {
        layers: vec![MACHINE.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: CELL,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world
}

/// What a body is made with, beside where it stands ([`body_in`]).
#[derive(Clone)]
struct BodySpec {
    size: [f64; 3],
    mass_kg: f64,
    capacity_m3: f64,
    tip_deg: f64,
    load: Option<SoilLoad>,
    /// Tilted as it stands, for a body fixed to the world.
    pitch_deg: f64,
    tail: [[f64; 3]; 2],
    /// Its joint: a hinge with an actuator, else fixed to the world.
    hinge: Option<Joint>,
}

impl Default for BodySpec {
    fn default() -> Self {
        BodySpec {
            size: BED,
            mass_kg: 800.0,
            capacity_m3: 4.0,
            tip_deg: 35.0,
            load: None,
            pitch_deg: 0.0,
            tail: TAIL,
            hinge: None,
        }
    }
}

/// A body: the box of `spec`, its base at `at`, fixed to the world where it stands (tilted by
/// `pitch_deg`) or on the hinge `spec` gives.
fn body_in(world: &mut World, name: &str, at: [f64; 3], spec: BodySpec) -> EntityId {
    let BodySpec {
        size,
        mass_kg,
        capacity_m3,
        tip_deg,
        load,
        pitch_deg,
        tail,
        hinge,
    } = spec;
    let mut tool = Tool::body(tail);
    tool.capacity_m3 = Some(capacity_m3);
    tool.dump_deg = tip_deg;
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
        machine_layer(),
    ];
    if let Some(load) = load {
        components.push(Component::Load(load));
    }
    components.push(match hinge {
        Some(joint) => Component::Joint(joint),
        None => Component::Joint(Joint::to_world(JointKind::Fixed(Fixed {}))),
    });
    components.push(Component::Tool(tool));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            pitch_deg,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A bucket of the tray's size, tilted `pitch_deg`, fixed to the world at `at`, holding
/// `load` m³ of sand: from its first tick it is tilted past its dump angle and lets go.
fn bucket_over(world: &mut World, at: [f64; 3], pitch_deg: f64, load: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: at,
            pitch_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0, 0.3, 0.5],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(50.0)),
                Component::Joint(Joint::to_world(JointKind::Fixed(Fixed {}))),
                Component::Tool(Tool::bucket([[-0.5, 0.0, -0.25], [0.5, 0.0, -0.25]])),
                Component::Load(SoilLoad::new(load, "sand", None)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The hinge of a body at its tail: about x, through the tail's midpoint at mid-thickness,
/// with an actuator of `speed_dps` and `torque_nm` within `limits_deg`, to the world. Tipped
/// by it, the body's front rises and its tail stays: the low side.
fn tail_hinge(limits_deg: [f64; 2], speed_dps: f64, torque_nm: f64, anchor: [f64; 3]) -> Joint {
    Joint {
        anchor,
        ..Joint::to_world(JointKind::Revolute(Revolute {
            axis: [1.0, 0.0, 0.0],
            limits_deg: Some(limits_deg),
            motor: None,
            actuator: Some(RotaryActuator {
                speed_dps,
                max_torque_nm: torque_nm,
                accel_dps2: None,
            }),
        }))
    }
}

/// The cut and the fill of the running world's soil layer, cubic metres.
fn ground(sim: &Sim) -> (f64, f64) {
    let (cut, fill, _) = sim.world().soil_volumes().unwrap();
    (cut, fill)
}

/// The load of `id`, cubic metres; 0 without one.
fn load_of(sim: &Sim, id: EntityId) -> f64 {
    sim.world()
        .entity(id)
        .and_then(|e| e.load())
        .map_or(0.0, |load| load.volume_m3)
}

/// The samples `[col, row]` with loose soil on them, with how high it lies.
fn loose(sim: &Sim) -> Vec<([u32; 2], f64)> {
    sim.world()
        .soil
        .as_ref()
        .map(|layer| {
            layer
                .iter()
                .filter(|s| s.fill_m > 0.0)
                .map(|s| (s.at, s.fill_m))
                .collect()
        })
        .unwrap_or_default()
}

/// The world `(x, z)` of a sample `[col, row]`.
fn world_at(at: [u32; 2]) -> [f64; 2] {
    [
        f64::from(at[0]) * CELL - 16.0,
        f64::from(at[1]) * CELL - 16.0,
    ]
}

#[test]
fn a_bucket_dumping_over_a_body_fills_it_and_nothing_reaches_the_ground() {
    // The body, a metre up, and a bucket above its middle that lets 0.3 m³ go from its
    // first tick. All of it lands in the body: the ground gets nothing.
    let mut world = sand_world();
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 1.0, 0.0],
        BodySpec {
            capacity_m3: 1.0,
            ..BodySpec::default()
        },
    );
    let bucket = bucket_over(&mut world, [0.3, 2.0, -0.4], 120.0, 0.3);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let mut taken = 0.0;
    for tick in 1..=120 {
        sim.step(1);
        let read = sim.tool(bed).unwrap();
        assert_eq!(read.kind, "body");
        assert!(
            read.cut_m3 == 0.0 && read.depth_m == 0.0,
            "a body cuts nothing: {read:?}"
        );
        assert!(
            read.dumped_m3 == 0.0,
            "upright, the body keeps its load: {read:?}"
        );
        taken += read.received_m3;
        let (cut, fill) = ground(&sim);
        assert_eq!(cut, 0.0, "tick {tick}");
        assert_eq!(
            fill, 0.0,
            "tick {tick}: soil reached the ground under the dump"
        );
        assert!(
            (load_of(&sim, bed) + load_of(&sim, bucket) - 0.3).abs() < 1e-9,
            "tick {tick}: {} in the body, {} in the bucket",
            load_of(&sim, bed),
            load_of(&sim, bucket)
        );
    }
    assert!(load_of(&sim, bucket).abs() < 1e-12, "the bucket is empty");
    assert!((load_of(&sim, bed) - 0.3).abs() < 1e-9, "{taken} received");
    assert!((taken - 0.3).abs() < 1e-9, "the body took {taken}");
    // The body weighs what it holds: its assembly is heavier by the load.
    let mass = sim.assembly(bed).unwrap().mass_kg;
    assert!(
        (mass - 800.0 - 0.3 * SAND_KG_M3).abs() < 1e-6,
        "the body's assembly weighs {mass}"
    );
}

#[test]
fn what_a_full_body_cannot_hold_falls_beside_it_and_a_dump_beside_the_body_stays_on_the_ground() {
    // A body of 0.2 m³ under a bucket that lets 0.3 m³ go: 0.2 is taken in and the rest
    // falls to the ground behind the tail, not under the body.
    let mut world = sand_world();
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 1.0, 0.0],
        BodySpec {
            capacity_m3: 0.2,
            ..BodySpec::default()
        },
    );
    let bucket = bucket_over(&mut world, [0.0, 2.0, 0.0], 120.0, 0.3);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let mut let_go = 0.0;
    for tick in 1..=90 {
        sim.step(1);
        let read = sim.tool(bucket).unwrap();
        let (_, fill) = ground(&sim);
        let_go += read.dumped_m3;
        assert!(
            (load_of(&sim, bed) + load_of(&sim, bucket) + fill - 0.3).abs() < 1e-9,
            "tick {tick}: {} in, {} held, {fill} on the ground",
            load_of(&sim, bed),
            load_of(&sim, bucket)
        );
    }
    assert!((load_of(&sim, bed) - 0.2).abs() < 1e-9, "the body is full");
    let (_, fill) = ground(&sim);
    assert!(
        (fill - 0.1).abs() < 1e-9,
        "{let_go} let go, {fill} on the ground"
    );
    let loose = loose(&sim);
    assert!(!loose.is_empty(), "the overflow is a heap behind the tail");
    for (at, height) in loose {
        let [x, z] = world_at(at);
        assert!(
            x.abs() <= 1.2 + CELL && z >= 2.8 + 0.5 - CELL,
            "soil lies under the body at [{x}, {z}]: {height}"
        );
    }

    // A bucket that lets go beside the body: all of it reaches the ground, the body takes
    // nothing.
    let mut world = sand_world();
    let bed = body_in(&mut world, "Bed", [0.0, 1.0, 0.0], BodySpec::default());
    let bucket = bucket_over(&mut world, [3.0, 2.0, 0.0], 120.0, 0.3);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    assert_eq!(load_of(&sim, bed), 0.0, "nothing was dumped over the body");
    assert!(load_of(&sim, bucket).abs() < 1e-12, "the bucket is empty");
    let (_, fill) = ground(&sim);
    assert!((fill - 0.3).abs() < 1e-9, "{fill}");
}

#[test]
fn a_tipped_body_lets_its_load_out_through_its_tail_over_a_second() {
    // A body of 1.2 m³ of sand, hinged to the world at its tail and tipped by its actuator
    // to 50 degrees at 15 a second. Past 35 its load leaves through the tail, a sixtieth of
    // what it held each tick, onto a strip behind it; the body is empty after a second and
    // the heap is what it held.
    let mut world = sand_world();
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 1.6, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(1.2, "sand", None)),
            hinge: Some(tail_hinge([0.0, 60.0], 15.0, 200_000.0, [0.0, 0.1, 2.75])),
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    assert_eq!(load_of(&sim, bed), 1.2, "upright, it holds its load");
    assert!(sim.world().soil.is_none());
    sim.set_actuator_targets(bed, BTreeMap::from([(bed, 50.0)]))
        .unwrap();
    let mut dumped = 0.0;
    let mut first: Option<(u64, f64)> = None;
    let mut last = 0;
    let mut ticks_dumping = 0;
    for tick in 1..=400 {
        sim.step(1);
        let read = sim.tool(bed).unwrap();
        let actuator = sim.actuator(bed).unwrap();
        assert!(
            !actuator.stalled,
            "the actuator tips the laden bed: {actuator:?}"
        );
        let (_, fill) = ground(&sim);
        dumped += read.dumped_m3;
        if read.dumped_m3 > 0.0 {
            if first.is_none() {
                first = Some((tick, read.tilt_deg));
            }
            last = tick;
            ticks_dumping += 1;
            // A sixtieth of what it held, less the last tick's remainder.
            assert!(
                read.dumped_m3 <= 1.2 / TOOL_BODY_DUMP_TICKS + 1e-12,
                "tick {tick}: {} let go",
                read.dumped_m3
            );
        } else if first.is_some() {
            break;
        }
        assert!(
            (load_of(&sim, bed) + fill - 1.2).abs() < 1e-9,
            "tick {tick}: {} held, {fill} on the ground, {dumped} let go",
            load_of(&sim, bed)
        );
    }
    let Some((tick, tilt)) = first else {
        panic!("the tipped body never let its load go");
    };
    assert!(
        (35.0..36.5).contains(&tilt),
        "it lets go at {tilt} degrees, tick {tick}"
    );
    assert_eq!(ticks_dumping, TOOL_BODY_DUMP_TICKS as u32, "over a second");
    assert!(last < 260, "done by tick {last}");
    assert!(
        (dumped - 1.2).abs() < 1e-9 && load_of(&sim, bed) == 0.0,
        "{dumped} let go"
    );
    let (_, fill) = ground(&sim);
    assert!((fill - 1.2).abs() < 1e-9, "the heap is the load: {fill}");
    let loose = loose(&sim);
    assert!(
        loose.len() >= 8,
        "a strip, not a point: {} samples",
        loose.len()
    );
    for (at, height) in &loose {
        let [x, z] = world_at(*at);
        assert!(
            x.abs() <= 1.2 + 2.0 && z >= 2.0,
            "the heap lies behind the tail, not under the body: [{x}, {z}] {height}"
        );
    }
    let apex = loose.iter().map(|(_, h)| *h).fold(0.0, f64::max);
    assert!(apex > 0.2 && apex < 1.5, "apex {apex}");
    // The body is lighter for it.
    let mass = sim.assembly(bed).unwrap().mass_kg;
    assert!((mass - 800.0).abs() < 1e-6, "the empty body weighs {mass}");

    // The same body with its tail at the front end, which the hinge raises: the tail is the
    // high side, and the load stays.
    let mut world = sand_world();
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 1.6, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(1.2, "sand", None)),
            tail: [[-1.2, 0.1, -2.8], [1.2, 0.1, -2.8]],
            hinge: Some(tail_hinge([0.0, 60.0], 15.0, 200_000.0, [0.0, 0.1, 2.75])),
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.set_actuator_targets(bed, BTreeMap::from([(bed, 50.0)]))
        .unwrap();
    sim.step(300);
    let read = sim.tool(bed).unwrap();
    assert!(read.tilt_deg > 45.0, "tipped: {read:?}");
    assert_eq!(
        load_of(&sim, bed),
        1.2,
        "the load stays with the tail up: {read:?}"
    );
    assert!(sim.world().soil.is_none());
}

/// The truck: a chassis of 6000 kg, 2.4 m wide, 0.8 m high and 5 m long, on four tyres of
/// 0.5 m at a wheelbase of 3.2 m, its steering wheels in front, 15 kN of engine and 40 kN
/// of brakes; a body of 800 kg on top of it, its tail 0.9 m behind the chassis's rear,
/// hinged at the tail to the chassis and tipped by an actuator. `load` is what the body
/// starts with.
fn truck(world: &mut World, at: [f64; 3], load: Option<SoilLoad>) -> (EntityId, EntityId) {
    let front = |x: f64| Wheel {
        steer: true,
        radius_m: 0.5,
        ..Wheel::at([x, 0.0, -1.6])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        radius_m: 0.5,
        ..Wheel::at([x, 0.0, 1.6])
    };
    let mut vehicle = Vehicle::on(vec![front(-1.0), front(1.0), rear(-1.0), rear(1.0)]);
    vehicle.engine_force_n = 15_000.0;
    vehicle.brake_force_n = 40_000.0;
    let chassis = world
        .add_entity(EntityDraft {
            name: "TruckChassis".into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.4, 0.8, 5.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(6000.0)),
                machine_layer(),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut tool = Tool::body(TAIL);
    tool.capacity_m3 = Some(4.0);
    tool.dump_deg = 35.0;
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: BED,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(800.0)),
        machine_layer(),
        Component::Joint(Joint {
            anchor: [0.0, 0.1, 2.75],
            other_anchor: Some([0.0, 0.9, 3.35]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [1.0, 0.0, 0.0],
                    limits_deg: Some([0.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 15.0,
                        max_torque_nm: 200_000.0,
                        accel_dps2: None,
                    }),
                }),
                chassis,
            )
        }),
        Component::Tool(tool),
    ];
    if let Some(load) = load {
        components.push(Component::Load(load));
    }
    let bed = world
        .add_entity(EntityDraft {
            name: "TruckBed".into(),
            position: [at[0], at[1] + 0.8, at[2] + 0.6],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (chassis, bed)
}

/// Holds a truck's throttle at `throttle`.
fn throttle(sim: &mut Sim, chassis: EntityId, throttle: f64) -> Result<(), SimError> {
    sim.set_vehicle_input(
        chassis,
        VehicleInput {
            throttle,
            ..Default::default()
        },
    )
}

#[test]
fn a_laden_truck_sits_lower_and_accelerates_less() {
    // Two trucks, one with 1.2 m³ of sand (1920 kg) in its body: it sits lower on its
    // springs, weighs more, and gets less far in the same time at the same throttle.
    let run = |laden: bool| -> (f64, f64, f64) {
        let mut world = sand_world();
        let load = laden.then(|| SoilLoad::new(1.2, "sand", None));
        let (chassis, bed) = truck(&mut world, [0.0, 0.8, 0.0], load);
        world.validate().unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(180);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let settled = sim.world().entity(chassis).unwrap().position[1];
        let mass = sim.assembly(chassis).unwrap().mass_kg;
        let angle = sim.actuator(bed).unwrap().position;
        assert!(
            angle.abs() < 0.5,
            "the body rests on its hinge: {angle} degrees"
        );
        throttle(&mut sim, chassis, 1.0).unwrap();
        sim.step(240);
        sim.set_vehicle_input(
            chassis,
            VehicleInput {
                brake: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        sim.step(180);
        let travelled = sim.world().entity(chassis).unwrap().position[2].abs();
        (settled, mass, travelled)
    };
    let (empty_y, empty_kg, empty_m) = run(false);
    let (laden_y, laden_kg, laden_m) = run(true);
    let load_kg = 1.2 * SAND_KG_M3;
    assert!(
        (laden_kg - empty_kg - load_kg).abs() < 1e-6,
        "the truck weighs {empty_kg} empty and {laden_kg} laden: {} looked for",
        empty_kg + load_kg
    );
    assert!(
        empty_y - laden_y > 0.02,
        "the laden truck sits lower: {empty_y} empty, {laden_y} laden"
    );
    assert!(
        laden_m < 0.9 * empty_m,
        "the laden truck accelerates less: {empty_m} m empty, {laden_m} m laden in four seconds"
    );
}
