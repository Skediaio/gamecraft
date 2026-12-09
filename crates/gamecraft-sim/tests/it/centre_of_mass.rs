//! A body's centre of mass, moved by its component's `centre_of_mass_offset_m`
//! (`docs/design/physics.md`, *The centre of mass*): the body reports the centre the offset
//! asks for, with the mass it had, whatever it carries and however it is turned; a plank on a
//! narrow support tips to the side its offset says, and stays when the centre is over the
//! support; a car braking from a known speed dives less with its centre lowered; an offset
//! that puts the centre far outside the body is said by name and the body left out; a
//! change while the world plays is taken over; and two runs agree on their hashes.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_shape, flat_world};
use gamecraft_sim::{GRAVITY_MPS2, Sim, VehicleInput};
use gamecraft_world::limits::BODY_CENTRE_BEYOND_BOUNDS_MAX_M;
use gamecraft_world::{
    Attachment, AttachmentCollider, Body, Component, EntityDraft, EntityId, Model, ModelBounds,
    ModelCollider, Shape, ShapeKind, Socket, Vehicle, Wheel, World,
};
use std::collections::BTreeMap;

const FIELD: &str = "body.centre_of_mass_offset_m";

/// A body of `mass_kg` whose centre of mass is moved by `offset_m`.
fn body(mass_kg: f64, offset_m: [f64; 3]) -> Body {
    Body {
        centre_of_mass_offset_m: offset_m,
        ..Body::of_mass(mass_kg)
    }
}

/// A box of `size` with `body`, its base at `position`, turned `yaw_deg` about Y.
fn body_box(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    yaw_deg: f64,
    body: Body,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    ..Shape::default()
                }),
                Component::Body(body),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Where the centre of mass of body `id` is, counted from its entity's base.
fn centre_from_base(sim: &Sim, id: EntityId) -> [f64; 3] {
    let rigid = sim.rigid_body(id).unwrap();
    [0, 1, 2].map(|i| rigid.centre_of_mass[i] - rigid.position[i])
}

fn near(got: [f64; 3], expected: [f64; 3], tolerance: f64) -> bool {
    got.into_iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() <= tolerance)
}

#[test]
fn a_body_reports_the_centre_its_offset_asks_for_with_the_mass_it_had() {
    // A cube of 1 m and 40 kg on the ground: its centre is half a metre above its base, and
    // the offset is added to that.
    let offset = [0.2, -0.3, 0.1];
    let mut world = flat_world(0.0);
    let plain = body_box(
        &mut world,
        "Plain",
        [1.0; 3],
        [0.0; 3],
        0.0,
        body(40.0, [0.0; 3]),
    );
    let moved = body_box(
        &mut world,
        "Moved",
        [1.0; 3],
        [5.0, 0.0, 0.0],
        0.0,
        body(40.0, offset),
    );
    // Turned a quarter about Y, the offset turns with the body: 0.2 m along its own x is 0.2
    // m along the world's z, one way or the other.
    let turned = body_box(
        &mut world,
        "Turned",
        [1.0; 3],
        [10.0, 0.0, 0.0],
        90.0,
        body(40.0, [0.2, 0.0, 0.0]),
    );
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // At once, before a tick, and after two seconds at rest.
    for ticks in [0, 120] {
        sim.step(ticks);
        assert!(
            near(centre_from_base(&sim, plain), [0.0, 0.5, 0.0], 2e-3),
            "{:?}",
            sim.rigid_body(plain)
        );
        assert!(
            near(centre_from_base(&sim, moved), [0.2, 0.2, 0.1], 2e-3),
            "{:?}",
            sim.rigid_body(moved)
        );
        let [x, y, z] = centre_from_base(&sim, turned);
        assert!(
            x.abs() < 2e-3 && (y - 0.5).abs() < 2e-3 && (z.abs() - 0.2).abs() < 2e-3,
            "{:?}",
            sim.rigid_body(turned)
        );
        for id in [plain, moved, turned] {
            let mass = sim.rigid_body(id).unwrap().mass_kg;
            assert!((mass - 40.0).abs() < 1e-9, "{mass}");
        }
    }
}

/// A car 1 x 1 x 1 m of 100 kg (its collider its asset's box) with a rack of 200 kg on its
/// roof, a box 0.8 x 0.2 x 0.8 m whose middle is 1.1 m up, and a body with `offset_m`.
fn with_rack(world: &mut World, offset_m: [f64; 3]) -> EntityId {
    let id = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.02, 0.0],
            components: vec![
                Component::Model(Model {
                    asset: "models/car.glb".into(),
                    scale: 1.0,
                    solid: true,
                    collider: ModelCollider::Box,
                    visible: true,
                    lod_distances_m: None,
                    draw_distance_m: None,
                    attachments: vec![Attachment {
                        mass_kg: Some(200.0),
                        collider: Some(AttachmentCollider::at([0.8, 0.2, 0.8], [0.0, 0.1, 0.0])),
                        ..Attachment::new("rack", "models/rack.glb")
                    }],
                    wears: Vec::new(),
                    emissive: None,
                }),
                Component::Body(Body {
                    friction: Some(1.0),
                    ..body(100.0, offset_m)
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.set_model_bounds(BTreeMap::from([(
        "models/car.glb".to_string(),
        ModelBounds {
            min: [-0.5, 0.0, -0.5],
            max: [0.5, 1.0, 0.5],
        },
    )]));
    world.set_model_sockets(BTreeMap::from([(
        "models/car.glb".to_string(),
        BTreeMap::from([(
            "rack".to_string(),
            Socket {
                position: [0.0, 1.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                hides: Vec::new(),
                joint: None,
                local: Default::default(),
                covers: Vec::new(),
            },
        )]),
    )]));
    id
}

#[test]
fn the_offset_is_added_to_the_centre_of_all_the_body_carries() {
    // 100 kg about 0.5 m and 200 kg about 1.1 m: 300 kg about 0.9 m. The offset takes that
    // centre 0.4 m down and 0.1 m to the side, and the body weighs what it did.
    let derived = (100.0 * 0.5 + 200.0 * 1.1) / 300.0;
    for (offset, expected) in [
        ([0.0; 3], [0.0, derived, 0.0]),
        ([0.1, -0.4, 0.0], [0.1, derived - 0.4, 0.0]),
    ] {
        let mut world = flat_world(0.0);
        let car = with_rack(&mut world, offset);
        let mut sim = Sim::new(world).unwrap();
        sim.step(120);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let rigid = sim.rigid_body(car).unwrap();
        assert!((rigid.mass_kg - 300.0).abs() < 1e-9, "{rigid:?}");
        assert!(
            near(centre_from_base(&sim, car), expected, 2e-3),
            "{rigid:?} against {expected:?}"
        );
    }
}

/// The support of the planks: 0.2 m wide along x, 1 m high.
const SUPPORT_HALF_M: f64 = 0.1;
const SUPPORT_TOP_M: f64 = 1.0;

/// A plank 2 m long along x, 0.2 m thick and 1 m deep, of 50 kg, lying with its middle on a
/// support `SUPPORT_HALF_M` to either side of x = `at_x`, its centre of mass `offset_x`
/// along the plank from its middle.
fn plank_on_a_support(world: &mut World, at_x: f64, offset_x: f64) -> EntityId {
    add_shape(
        world,
        ShapeKind::Box,
        [2.0 * SUPPORT_HALF_M, SUPPORT_TOP_M, 1.0],
        [at_x, 0.0, 0.0],
        0.0,
        true,
    );
    body_box(
        world,
        "Plank",
        [2.0, 0.2, 1.0],
        [at_x, SUPPORT_TOP_M, 0.0],
        0.0,
        body(50.0, [offset_x, 0.0, 0.0]),
    )
}

/// The greater of the two angles a body leans by, degrees.
fn lean_deg(sim: &Sim, id: EntityId) -> f64 {
    let o = sim.rigid_body(id).unwrap().orientation;
    o.pitch_deg.abs().max(o.roll_deg.abs())
}

#[test]
fn a_plank_on_a_support_tips_to_the_side_its_offset_puts_its_centre() {
    // A body rests on a support while its centre of mass is over it, and tips about the
    // support's edge once the centre is beyond it: the edge is 0.1 m from the middle.
    let mut world = flat_world(0.0);
    let over = plank_on_a_support(&mut world, 0.0, 0.05);
    let right = plank_on_a_support(&mut world, 10.0, 0.3);
    let left = plank_on_a_support(&mut world, 20.0, -0.3);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(180);
    // Over the support: it lies as it was put, its centre 0.05 m from its middle.
    let rested = sim.rigid_body(over).unwrap();
    assert!(lean_deg(&sim, over) < 0.5, "{rested:?}");
    assert!(
        (rested.position[1] - SUPPORT_TOP_M).abs() < 0.01 && rested.position[0].abs() < 0.01,
        "{rested:?}"
    );
    assert!(
        near(centre_from_base(&sim, over), [0.05, 0.1, 0.0], 5e-3),
        "{rested:?}"
    );
    // Beyond the edge: each went down on the side of its centre and came off the support's
    // top, the two of them to opposite sides.
    let fell_right = sim.rigid_body(right).unwrap();
    let fell_left = sim.rigid_body(left).unwrap();
    assert!(
        fell_right.centre_of_mass[0] - 10.0 > SUPPORT_HALF_M + 0.05
            && fell_right.centre_of_mass[1] < SUPPORT_TOP_M
            && lean_deg(&sim, right) > 10.0,
        "{fell_right:?}"
    );
    assert!(
        fell_left.centre_of_mass[0] - 20.0 < -(SUPPORT_HALF_M + 0.05)
            && fell_left.centre_of_mass[1] < SUPPORT_TOP_M
            && lean_deg(&sim, left) > 10.0,
        "{fell_left:?}"
    );
}

/// The car of the braking test: a box 1.8 m wide, 0.6 m high and 4 m long of 1200 kg on four
/// wheels 2.6 m apart, the steering ones in front (the entity's -z).
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const WHEELBASE_M: f64 = 2.6;
const MASS_KG: f64 = 1200.0;
const BRAKE_N: f64 = 6000.0;
/// The wheels' spring: 30 N per kilogram of the car per metre, a rest length of 0.3 m and a
/// radius of 0.35 m (the defaults).
const STIFFNESS: f64 = 30.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;

/// The car on flat ground with its centre of mass moved by `offset_m`, braking fully from
/// 10 m/s: the greatest angle its nose dives by during the stop, degrees, and how high its
/// centre of mass was above the ground when the brakes came on.
fn dive_under_braking(offset_m: [f64; 3]) -> (f64, f64) {
    let mut world = flat_world(0.0);
    let wheel = |x: f64, z: f64, front: bool| Wheel {
        steer: front,
        drive: !front,
        ..Wheel::at([x, 0.0, z])
    };
    let half = WHEELBASE_M / 2.0;
    let mut vehicle = Vehicle::on(vec![
        wheel(-0.8, -half, true),
        wheel(0.8, -half, true),
        wheel(-0.8, half, false),
        wheel(0.8, half, false),
    ]);
    vehicle.brake_force_n = BRAKE_N;
    vehicle.drag = 0.0;
    vehicle.rolling_resistance = 0.0;
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, REST_M + RADIUS_M, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(body(MASS_KG, offset_m)),
                Component::Vehicle(vehicle),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // Along its facing, at its centre of mass: it does not turn the body.
    sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 10.0], [0.0; 3], None)
        .unwrap();
    sim.step(10);
    let before = sim.rigid_body(car).unwrap();
    let level = before.orientation.pitch_deg;
    sim.set_vehicle_input(
        car,
        VehicleInput {
            brake: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    let mut dive: f64 = 0.0;
    let mut ticks = 0;
    while sim.vehicle(car).unwrap().speed_mps > 0.03 && ticks < 300 {
        sim.step(1);
        ticks += 1;
        let pitch = sim.rigid_body(car).unwrap().orientation.pitch_deg;
        dive = dive.max((pitch - level).abs());
    }
    assert!(ticks > 100 && ticks < 130, "{ticks} ticks to stop");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    (dive, before.centre_of_mass[1])
}

#[test]
fn a_car_dives_less_under_braking_with_its_centre_of_mass_lowered() {
    // Braking at `a` moves weight from the rear axle to the front one in proportion to the
    // height of the centre of mass: `m a / L` newtons for every metre of height, `L` the
    // wheelbase. Each axle's two springs give `2 x 30 m` newtons a metre, so for every metre
    // the centre is lowered the front sinks and the rear rises `a / (60 L)` less, and the
    // nose dives `a / (30 L^2)` radians less: 1.4 degrees a metre here, on the springs alone.
    // The slope holds wherever the wheel model takes the height from, so it is what is
    // measured: the peak of the dive with the centre where the box has it, 0.15 m lower and
    // 0.3 m lower.
    const STEP_M: f64 = 0.15;
    let dives = [0.0, -STEP_M, -2.0 * STEP_M].map(|y| dive_under_braking([0.0, y, 0.0]));
    // The centre of the box is 0.3 m above its base, which rides at the rest length and
    // the radius less the sag `g / (4 x 30)`; lowered, that much below it.
    let ride = REST_M + RADIUS_M - GRAVITY_MPS2 / (4.0 * STIFFNESS);
    for ((_, h), lowered) in dives.into_iter().zip([0.0, STEP_M, 2.0 * STEP_M]) {
        assert!(
            (h - (ride + 0.3 - lowered)).abs() < 0.02,
            "{h} m: {dives:?}"
        );
    }
    let [(plain, _), (lower, _), (lowest, _)] = dives;
    // It dives, and less with every step down.
    assert!(plain > 0.3 && lower < plain && lowest < lower, "{dives:?}");
    // In proportion to the height: the two steps take the same angle off, to within a
    // seventh.
    let (first, second) = (plain - lower, lower - lowest);
    assert!(
        (first - second).abs() < 0.15 * first,
        "{first} and {second} degrees less for {STEP_M} m each: {dives:?}"
    );
    // The springs alone give the most a step can take off: what else holds the body (the
    // dampers during the stop, the stops at the ends of the travel) makes it dive less, never
    // more. Measured, a step takes off 0.64 of the springs' closed form.
    let a = BRAKE_N / MASS_KG;
    let per_step = (a * STEP_M / (STIFFNESS * WHEELBASE_M * WHEELBASE_M)).to_degrees();
    for less in [first, second] {
        assert!(
            less > 0.4 * per_step && less < 1.1 * per_step,
            "{less} degrees less for {STEP_M} m, the springs alone say {per_step}: {dives:?}"
        );
    }
}

#[test]
fn a_centre_far_outside_the_body_is_said_by_name_and_the_body_left_out() {
    // A cube of 1 m reaches from its base to 1 m up, and its centre is 0.5 m up: an offset
    // of 1.5 m up puts the centre the most it may be above the cube, and 1.6 m is beyond.
    let most = 0.5 + BODY_CENTRE_BEYOND_BOUNDS_MAX_M;
    assert!(most < 1.6);
    let mut world = flat_world(0.0);
    let inside = body_box(
        &mut world,
        "Inside",
        [1.0; 3],
        [0.0; 3],
        0.0,
        body(40.0, [0.0, most - 0.01, 0.0]),
    );
    let outside = body_box(
        &mut world,
        "Outside",
        [1.0; 3],
        [5.0, 0.0, 0.0],
        0.0,
        body(40.0, [0.0, 1.6, 0.0]),
    );
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.rigid_body(inside).is_some());
    assert!(sim.rigid_body(outside).is_none());
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    let said = &sim.problems()[0];
    assert!(
        said.contains(FIELD)
            && said.contains(&format!("entity {outside}"))
            && said.contains("y is 1.6 m")
            && said.contains("nearest offset"),
        "{said}"
    );
    // It is not said again while nothing changes, and the entity stays where it was put.
    sim.step(60);
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    assert_eq!(common::pos(&sim, outside), [5.0, 0.0, 0.0]);
    // Given the nearest offset while the world plays, the body is made.
    let mut next = sim.world().clone();
    next.entity_mut(outside)
        .unwrap()
        .body_mut()
        .unwrap()
        .centre_of_mass_offset_m = [0.0, 1.4, 0.0];
    sim.replace_world(next).unwrap();
    sim.step(1);
    assert!(
        near(centre_from_base(&sim, outside), [0.0, 1.9, 0.0], 5e-3),
        "{:?}",
        sim.rigid_body(outside)
    );
}

#[test]
fn an_offset_changed_while_the_world_plays_is_taken_over_and_two_runs_agree() {
    let run = || {
        let mut world = flat_world(0.0);
        let cube = body_box(
            &mut world,
            "Cube",
            [1.0; 3],
            [0.0; 3],
            0.0,
            body(40.0, [0.0; 3]),
        );
        let plank = plank_on_a_support(&mut world, 10.0, 0.0);
        let mut sim = Sim::new(world).unwrap();
        let mut hashes = Vec::new();
        for _ in 0..60 {
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        // Balanced so far. The cube's centre goes down and aside, the plank's beyond its
        // support: the one reports it at once, the other tips.
        assert!(lean_deg(&sim, plank) < 0.5);
        let mut next = sim.world().clone();
        next.entity_mut(cube)
            .unwrap()
            .body_mut()
            .unwrap()
            .centre_of_mass_offset_m = [0.25, -0.25, 0.0];
        next.entity_mut(plank)
            .unwrap()
            .body_mut()
            .unwrap()
            .centre_of_mass_offset_m = [-0.4, 0.0, 0.0];
        sim.replace_world(next).unwrap();
        assert!(
            near(centre_from_base(&sim, cube), [0.25, 0.25, 0.0], 2e-3),
            "{:?}",
            sim.rigid_body(cube)
        );
        for _ in 0..180 {
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        let fell = sim.rigid_body(plank).unwrap();
        assert!(
            fell.centre_of_mass[0] - 10.0 < -(SUPPORT_HALF_M + 0.05)
                && lean_deg(&sim, plank) > 10.0,
            "{fell:?}"
        );
        // Taken off again, the cube's centre is its middle.
        let mut next = sim.world().clone();
        next.entity_mut(cube)
            .unwrap()
            .body_mut()
            .unwrap()
            .centre_of_mass_offset_m = [0.0; 3];
        sim.replace_world(next).unwrap();
        sim.step(1);
        hashes.push(sim.state_hash());
        assert!(
            near(centre_from_base(&sim, cube), [0.0, 0.5, 0.0], 2e-3),
            "{:?}",
            sim.rigid_body(cube)
        );
        hashes
    };
    assert_eq!(run(), run());
}

#[test]
fn a_body_that_names_no_offset_steps_as_one_that_never_had_the_field() {
    // The same world with the field left out and with it given as zero: the same hashes.
    let run = |offset: Option<[f64; 3]>| {
        let mut world = flat_world(0.0);
        let mut component = Body::of_mass(40.0);
        if let Some(offset) = offset {
            component.centre_of_mass_offset_m = offset;
        }
        body_box(
            &mut world,
            "Cube",
            [1.0; 3],
            [0.0, 3.0, 0.0],
            0.0,
            component,
        );
        plank_on_a_support(&mut world, 10.0, 0.0);
        let text = world.to_json().unwrap();
        assert!(!text.contains("centre_of_mass_offset_m"), "{text}");
        let mut sim = Sim::new(world).unwrap();
        (0..120)
            .map(|_| {
                sim.step(1);
                sim.state_hash()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(None), run(Some([0.0; 3])));
}
