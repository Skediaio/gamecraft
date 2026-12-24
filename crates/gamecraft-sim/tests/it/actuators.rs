//! Actuators in the simulation (`docs/design/physics.md`, *Actuators*): a joint with an
//! actuator goes to its target at its speed, holds it under a load below its limit and
//! stalls under one above; an axis moves the target and is let go; a chain of joints hangs
//! from one body, which alone drives it; what is refused is refused by name; the hash follows
//! the actuators and only them; a seat's controls drive an actuator through its occupant's
//! action; what hangs together is weighed together; and a take-over keeps what it should.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::common;
use gamecraft_sim::{GRAVITY_MPS2, Input, STALL_TICKS, Sim, SimError};
use gamecraft_world::joint::{Revolute, RotaryActuator};
use gamecraft_world::{
    Body, Component, Entity, EntityDraft, EntityId, Joint, JointKind, Seat, SeatControl, Shape,
    ShapeKind, Vehicle, Wheel, World,
};

const GROUND: f64 = 0.0;
/// The undercarriage: 2 x 1 x 2 m, 5000 kg, its base at the origin.
const SLEW_SIZE: [f64; 3] = [2.0, 1.0, 2.0];
const SLEW_KG: f64 = 5000.0;
/// The boom: 3 m along x, 0.3 m thick, its base at `[1.5, 2, 0]`, so it stands from the
/// world's y axis at 2 m up to `[3, 2, 0]`; hinged to the undercarriage about z at its left
/// end's middle, the world point `[0, 2.15, 0]`. Its weight turns it down with
/// `mass x 9.81 x 1.5` newton-metres while it stands level.
const BOOM_SIZE: [f64; 3] = [3.0, 0.3, 0.3];
const BOOM_AT: [f64; 3] = [1.5, 2.0, 0.0];
const BOOM_KG: f64 = 300.0;
/// The load of the level boom about its hinge, newton-metres.
const BOOM_LOAD_NM: f64 = BOOM_KG * GRAVITY_MPS2 * 1.5;
/// The bucket: a 0.8 m box of 100 kg hanging from the boom's far end.
const BUCKET_SIZE: [f64; 3] = [0.8, 0.8, 0.8];
const BUCKET_AT: [f64; 3] = [3.4, 1.75, 0.0];
const BUCKET_KG: f64 = 100.0;

/// A box with a body of `mass_kg`, its base (the entity's position, and so the body's) at the
/// middle of its bottom face, and the components given after the shape and the body.
fn box_body(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    mass_kg: f64,
    more: Vec<Component>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
    ];
    components.extend(more);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The undercarriage, a heavy box on the ground.
fn slew(world: &mut World) -> EntityId {
    box_body(
        world,
        "Slew",
        SLEW_SIZE,
        [0.0, GROUND, 0.0],
        SLEW_KG,
        Vec::new(),
    )
}

/// A boom hinged to `other` about z, with its actuator (`limit_nm`, 30 degrees a second) or
/// without one, within `limits_deg` (the test's range when left out): the test's, at
/// `BOOM_AT`, its pin at [0, 2.15, 0] of `other`.
fn boom(
    world: &mut World,
    other: EntityId,
    limit_nm: Option<f64>,
    limits: Option<[f64; 2]>,
) -> EntityId {
    boom_at(world, other, [0.0, 2.15, 0.0], BOOM_AT, limit_nm, limits)
}

/// The boom wherever its pin is: its rear end's centre meets `other_anchor` of `other`, with
/// its base at `at`.
fn boom_at(
    world: &mut World,
    other: EntityId,
    other_anchor: [f64; 3],
    at: [f64; 3],
    limit_nm: Option<f64>,
    limits: Option<[f64; 2]>,
) -> EntityId {
    box_body(
        world,
        "Boom",
        BOOM_SIZE,
        at,
        BOOM_KG,
        vec![Component::Joint(Joint {
            anchor: [-1.5, 0.15, 0.0],
            other_anchor: Some(other_anchor),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: limits.or(Some([-80.0, 60.0])),
                    motor: None,
                    actuator: limit_nm.map(|max_torque_nm| RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm,
                        accel_dps2: None,
                    }),
                }),
                other,
            )
        })],
    )
}

/// A bucket hinged to the boom's far end about z, with an actuator of 1500 N·m. The pin is
/// at the bucket's bottom left corner, under the boom's end: curled down, the bucket swings
/// clear of the boom (pinned through its middle, its lower half would turn into the boom's
/// end face).
fn bucket(world: &mut World, boom: EntityId) -> EntityId {
    box_body(
        world,
        "Bucket",
        BUCKET_SIZE,
        BUCKET_AT,
        BUCKET_KG,
        vec![Component::Joint(Joint {
            anchor: [-0.4, 0.0, 0.0],
            other_anchor: Some([1.5, -0.25, 0.0]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-90.0, 90.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 60.0,
                        max_torque_nm: 1500.0,
                        accel_dps2: None,
                    }),
                }),
                boom,
            )
        })],
    )
}

/// A crate: a 0.5 m box of 50 kg with its base at `at`.
fn crate_on(world: &mut World, name: &str, at: [f64; 3]) -> EntityId {
    box_body(world, name, [0.5; 3], at, 50.0, Vec::new())
}

/// The scene with a boom of `limit_nm`, settled for 30 ticks, and the ids.
fn settled(limit_nm: f64) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let slew = slew(&mut world);
    let boom = boom(&mut world, slew, Some(limit_nm), None);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, slew, boom)
}

/// Changes the boom's hinge in the document `world` as `change` says.
fn set_kind(world: &mut World, boom: EntityId, change: impl FnOnce(&mut Revolute)) {
    let joint = world
        .entity_mut(boom)
        .and_then(Entity::joint_mut)
        .expect("the boom's joint");
    let JointKind::Revolute(revolute) = &mut joint.kind else {
        panic!("the boom's joint is a hinge");
    };
    change(revolute);
}

fn angle(sim: &Sim, boom: EntityId) -> f64 {
    sim.joint(boom).unwrap().angle_deg
}

/// Runs `ticks` one at a time, and returns the tick (from 1) at which `done` first held, if
/// it did.
fn run_until(sim: &mut Sim, ticks: u32, mut done: impl FnMut(&Sim) -> bool) -> Option<u32> {
    for tick in 1..=ticks {
        sim.step(1);
        if done(sim) {
            return Some(tick);
        }
    }
    None
}

#[test]
fn an_actuator_holds_its_start_under_its_limit_and_raises_the_boom_at_its_speed() {
    // 6000 N·m over a load of 4414 N·m.
    let (mut sim, slew, boom) = settled(6000.0);
    // Settled, the boom stands level: the actuator holds it there, carrying its weight.
    let held = sim.actuator(boom).unwrap();
    assert!(held.position.abs() < 0.05, "{held:?}");
    assert!(
        held.target.abs() < 1e-9 && held.axis == 0.0 && !held.stalled,
        "{held:?}"
    );
    assert_eq!((held.rotary, held.speed, held.limit), (true, 30.0, 6000.0));
    assert!(
        (held.load - BOOM_LOAD_NM).abs() < 0.1 * BOOM_LOAD_NM,
        "carries {} N·m",
        held.load
    );
    // To 40 degrees: the actuator ramps its speed, by default to its 30 degrees a second in
    // half a second (60 degrees a second squared: a degree a second a tick), so the start
    // takes 30 ticks and covers 7.5 degrees; it slows down on `sqrt(2 * 0.8 * accel * way
    // left)`, from 9.4 degrees out, which takes 0.625 s (37 ticks); the 23 degrees between
    // are run at its speed (46 ticks). So it is at its target at about tick 114, and within
    // half a degree eight ticks sooner; give or take the tick it lands on and the load that
    // lets up as it rises. (Before the ramp the start took 18 ticks and the arrival 11: it
    // was there at tick 94.)
    sim.set_actuator_targets(slew, BTreeMap::from([(boom, 40.0)]))
        .unwrap();
    assert_eq!(sim.actuator(boom).unwrap().target, 40.0);
    let reached = run_until(&mut sim, 180, |sim| angle(sim, boom) >= 39.5).unwrap();
    assert!((98..=114).contains(&reached), "reached at tick {reached}");
    let settled = run_until(&mut sim, 20, |sim| angle(sim, boom) >= 39.9)
        .expect("it settles within a tenth of a degree");
    assert!(settled <= 18, "settled after {settled} more ticks");
    // And it holds there for three seconds: no drift, carrying the load (4414 cos 40 =
    // 3383 N·m) without saturating.
    sim.step(60);
    let before = angle(&sim, boom);
    let mut widest = 0.0f64;
    for _ in 0..180 {
        sim.step(1);
        widest = widest.max((angle(&sim, boom) - before).abs());
    }
    let now = sim.actuator(boom).unwrap();
    assert!(widest < 0.1, "drifted {widest} degrees");
    assert!((now.position - 40.0).abs() < 0.1, "{now:?}");
    assert!(!now.stalled, "{now:?}");
    assert!(
        (now.load - BOOM_LOAD_NM * 0.766).abs() < 0.1 * BOOM_LOAD_NM,
        "carries {} N·m",
        now.load
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn an_actuator_stalls_under_a_load_above_its_limit() {
    // 3000 N·m under a load of 4414 N·m: it cannot hold the level boom, let alone raise it.
    let (mut sim, slew, boom) = settled(3000.0);
    sim.set_actuator_targets(slew, BTreeMap::from([(boom, 40.0)]))
        .unwrap();
    // Not stalled at once: the boom takes time to give way, and the count must fill.
    sim.step(5);
    let early = sim.actuator(boom).unwrap();
    assert!(early.position < 5.0, "{early:?}");
    sim.step(200);
    let now = sim.actuator(boom).unwrap();
    // It sags until the ground under its tip stops it (at about -43 degrees), pushing at its
    // limit all the way: 3000 N·m cannot hold 4414.
    assert!(now.stalled, "{now:?}");
    assert!(now.position < -35.0, "{now:?}");
    assert!(
        (now.load - 3000.0).abs() < 60.0,
        "pushes with {} N·m",
        now.load
    );
    assert_eq!(now.target, 40.0, "still going there");
    // Given back its 6000 N·m it lifts the boom off the ground and brings it to its target,
    // and the count empties on the way (it is not pushing at its limit any more).
    let mut next = sim.world().clone();
    set_kind(&mut next, boom, |revolute| {
        revolute.actuator = Some(RotaryActuator {
            speed_dps: 30.0,
            max_torque_nm: 6000.0,
            accel_dps2: None,
        });
    });
    sim.replace_world(next).unwrap();
    let reached =
        run_until(&mut sim, 320, |sim| angle(sim, boom) >= 39.5).expect("it reaches its target");
    // 82.5 degrees of way: 30 ticks of ramp, 7.5 degrees of it, and 37 of slowing down on
    // the last 9.4: about 180 (measured 182).
    assert!(reached >= 170, "from -43 degrees in {reached} ticks");
    sim.step(30);
    let now = sim.actuator(boom).unwrap();
    assert!(!now.stalled, "{now:?}");
    assert!((now.position - 40.0).abs() < 0.2, "{now:?}");
    assert!((now.load - 4414.0 * 0.766).abs() < 150.0, "{now:?}");
}

#[test]
fn an_axis_moves_the_target_at_the_speed_and_is_let_go_where_it_stands() {
    let (mut sim, slew, boom) = settled(6000.0);
    // Half an axis for half a second: the target goes 7.5 degrees, and the boom follows it
    // (ramping to the axis's 15 degrees a second in a quarter of a second, 1.9 degrees of
    // the way, and a degree behind while it moves: the curve it comes in on).
    sim.set_actuator_axes(slew, BTreeMap::from([(boom, 0.5)]))
        .unwrap();
    sim.step(30);
    let now = sim.actuator(boom).unwrap();
    assert!((now.target - 7.5).abs() < 1e-9, "{now:?}");
    assert_eq!(now.axis, 0.5);
    assert!(now.position > 3.5 && now.position < 6.2, "{now:?}");
    // Let go: the target stays where it is and the boom comes to rest there.
    sim.set_actuator_axes(slew, BTreeMap::new()).unwrap();
    let let_go = sim.actuator(boom).unwrap().target;
    assert_eq!(let_go, 7.5);
    sim.step(60);
    let now = sim.actuator(boom).unwrap();
    assert_eq!(now.target, let_go);
    assert_eq!(now.axis, 0.0);
    assert!((now.position - let_go).abs() < 0.1, "{now:?}");
    // The whole axis for a long while: the target stops at the joint's limit, and so does
    // the boom.
    sim.set_actuator_axes(slew, BTreeMap::from([(boom, 1.0)]))
        .unwrap();
    let mut widest = f64::NEG_INFINITY;
    for _ in 0..240 {
        sim.step(1);
        widest = widest.max(angle(&sim, boom));
    }
    let now = sim.actuator(boom).unwrap();
    assert_eq!(now.target, 60.0, "{now:?}");
    assert!(now.position > 59.5 && now.position <= 60.5, "{now:?}");
    assert!(widest <= 60.6, "never past its limit: {widest}");
}

#[test]
fn a_chain_of_joints_hangs_from_the_body_at_its_top_which_alone_drives_it() {
    let mut world = common::flat_world(GROUND);
    let slew = slew(&mut world);
    // 12 000 N·m: the boom carries the bucket too (7357 N·m together).
    let boom = boom(&mut world, slew, Some(12_000.0), None);
    let bucket = bucket(&mut world, boom);
    assert_eq!(world.actuator_head(boom), Some(slew));
    assert_eq!(world.actuator_head(bucket), Some(slew));
    assert_eq!(world.actuator_head(slew), None);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    // Both are the undercarriage's, in id order; the boom's own list is the bucket.
    let ids = |head: EntityId| {
        sim.actuators_of(head)
            .iter()
            .map(|read| read.entity)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(slew), vec![boom, bucket]);
    // Nothing hangs from the boom: the bucket's is the undercarriage's, as everything
    // below a body is driven by the body at the top of its chain.
    assert!(ids(boom).is_empty());
    assert_eq!(sim.actuators().count(), 2);
    // A bucket's own actuator carries the bucket, and is not stalled.
    assert!(!sim.actuator(bucket).unwrap().stalled);
    // Driving both from the undercarriage: the bucket's target runs at its own speed.
    sim.set_actuator_axes(slew, BTreeMap::from([(boom, 0.5), (bucket, -1.0)]))
        .unwrap();
    sim.step(30);
    let (a, b) = (sim.actuator(boom).unwrap(), sim.actuator(bucket).unwrap());
    assert!(
        (a.target - 7.5).abs() < 1e-9 && (b.target + 30.0).abs() < 1e-9,
        "{a:?} {b:?}"
    );
    // The bucket ramps to its 60 degrees a second over half a second too: 15 degrees of
    // the way by then, a degree or so behind the target.
    assert!(
        b.position < -13.0 && b.position > -17.0,
        "the bucket curls: {b:?}"
    );
}

#[test]
fn what_is_refused_is_refused_by_name_and_changes_nothing() {
    let (mut sim, slew, boom) = settled(6000.0);
    let slew_key = format!("`axes.{}`", slew.0);
    let boom_key = format!("`axes.{}`", boom.0);
    let said = |why: SimError| why.to_string();
    // Not an actuator of this body: the undercarriage has no joint at all.
    let why = said(
        sim.set_actuator_axes(slew, BTreeMap::from([(slew, 1.0)]))
            .unwrap_err(),
    );
    assert!(
        why.contains(&slew_key) && why.contains("no `actuator`"),
        "{why}"
    );
    // Not a body of the world.
    let nobody = EntityId(999_999);
    let why = sim
        .set_actuator_axes(nobody, BTreeMap::from([(boom, 1.0)]))
        .unwrap_err();
    assert!(
        matches!(why, SimError::NoEntity(id) if id == nobody),
        "{why}"
    );
    let why = said(
        sim.set_actuator_targets(slew, BTreeMap::from([(nobody, 1.0)]))
            .unwrap_err(),
    );
    assert!(why.contains(&format!("`targets.{}`", nobody.0)), "{why}");
    // Out of range: the range is named.
    for value in [1.5, -1.5, f64::NAN] {
        let why = said(
            sim.set_actuator_axes(slew, BTreeMap::from([(boom, value)]))
                .unwrap_err(),
        );
        assert!(
            why.contains(&boom_key) && why.contains("a number from -1 to 1"),
            "{why}"
        );
    }
    // A target beyond the joint's limits: the limits are named, and the target stands.
    let before = sim.actuator(boom).unwrap().target;
    let why = said(
        sim.set_actuator_targets(slew, BTreeMap::from([(boom, 61.0)]))
            .unwrap_err(),
    );
    assert!(
        why.contains(&format!("`targets.{}`", boom.0)) && why.contains("-80 to 60"),
        "{why}"
    );
    assert_eq!(sim.actuator(boom).unwrap().target, before);
    assert_eq!(sim.actuator_axes().count(), 0);
}

#[test]
fn the_hash_follows_the_actuators_and_the_same_inputs_give_the_same_bits() {
    let (mut a, slew_a, boom_a) = settled(6000.0);
    let (mut b, slew_b, boom_b) = settled(6000.0);
    let (plain, _, plain_boom) = {
        let mut world = common::flat_world(GROUND);
        let the_slew = slew(&mut world);
        let the_boom = boom(&mut world, the_slew, None, None);
        // Without an actuator the boom lies on the undercarriage: it swings down and rests
        // on its lower limit. Only the fact that it is not driven matters here.
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        (sim, the_slew, the_boom)
    };
    assert!(a.actuator(boom_a).is_some() && plain.actuator(plain_boom).is_none());
    // A target is state: the hash moves the moment it is set, before any tick.
    let before = a.state_hash();
    a.set_actuator_targets(slew_a, BTreeMap::from([(boom_a, 25.0)]))
        .unwrap();
    let after = a.state_hash();
    assert_ne!(before, after, "a target is in the hash");
    // An axis is state too, only while it is on.
    a.set_actuator_axes(slew_a, BTreeMap::from([(boom_a, 0.0)]))
        .unwrap();
    assert_eq!(a.state_hash(), after, "an axis of 0 is no axis");
    a.set_actuator_axes(slew_a, BTreeMap::from([(boom_a, 0.25)]))
        .unwrap();
    assert_ne!(a.state_hash(), after, "an axis that is on is in the hash");
    // The same inputs on the other simulation: the same bits, tick after tick.
    b.set_actuator_targets(slew_b, BTreeMap::from([(boom_b, 25.0)]))
        .unwrap();
    b.set_actuator_axes(slew_b, BTreeMap::from([(boom_b, 0.25)]))
        .unwrap();
    assert_eq!(a.state_hash(), b.state_hash());
    for _ in 0..120 {
        a.step(1);
        b.step(1);
        assert_eq!(a.state_hash(), b.state_hash());
    }
    // The two worlds differ: one's boom is driven, the other's falls.
    assert_ne!(a.state_hash(), plain.state_hash());
}

/// A car with a driver's seat whose controls name an actuator: the car of the seat tests,
/// 1.8 m wide, with four wheels.
fn car(world: &mut World, controls: Vec<SeatControl>) -> EntityId {
    let seat = |id: &str, role: &str, at: [f64; 3], exit: [f64; 3]| Seat {
        id: id.into(),
        role: role.into(),
        position: at,
        exit,
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: None,
        controls: controls.clone(),
    };
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -1.3])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, 1.3])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.65, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![seat(
                        "driver",
                        "driver",
                        [-0.4, 0.0, -0.5],
                        [-1.6, 0.0, -0.5],
                    )],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character.
fn person(world: &mut World, name: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_seats_controls_drive_an_actuator_through_its_occupants_actions() {
    let mut world = common::flat_world(GROUND);
    let car = car(&mut world, Vec::new());
    // A light boom over the car's right side, its base 1.3 m up so it clears the car's top
    // (the car's base is at 0.65 m and it is 0.6 m high), hinged to the car about z: the car
    // faces -z, so z is its roll axis, and raising the boom rolls it a little on its
    // springs (2500 N·m under the 10595 N·m its weight holds it with). 100 kg, 2500 N·m.
    let boom = box_body(
        &mut world,
        "Boom",
        BOOM_SIZE,
        [BOOM_AT[0], 1.3, BOOM_AT[2] + 100.0],
        100.0,
        vec![Component::Joint(Joint {
            anchor: [-1.5, 0.15, 0.0],
            other_anchor: Some([0.0, 0.8, 0.0]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-10.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: 2500.0,
                        accel_dps2: None,
                    }),
                }),
                car,
            )
        })],
    );
    // The seat's control names the boom.
    world
        .entity_mut(car)
        .and_then(Entity::vehicle_mut)
        .expect("the car")
        .seats[0]
        .controls = vec![SeatControl {
        axis: "boom_up".into(),
        actuator: boom,
    }];
    let driver = person(&mut world, "driver", [-1.6, GROUND, 99.5]);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(30);
    // The boom hangs from the car, and the car alone has its list.
    assert_eq!(sim.actuators_of(car).len(), 1);
    // The driver sits down; its action moves the boom while it is on, and stops when off.
    sim.enter(driver, car, Some("driver")).unwrap();
    let on = Input {
        actions: BTreeMap::from([("boom_up".to_owned(), 1.0)]),
        ..Input::default()
    };
    sim.set_input(driver, on.clone()).unwrap();
    sim.step(30);
    let now = sim.actuator(boom).unwrap();
    assert!((now.target - 15.0).abs() < 1e-9, "{now:?}");
    assert_eq!(now.axis, 0.0, "the car was given no axis");
    let off = Input::default();
    sim.set_input(driver, off).unwrap();
    sim.step(90);
    let now = sim.actuator(boom).unwrap();
    assert!((now.target - 15.0).abs() < 1e-9, "{now:?}");
    assert!((now.position - 15.0).abs() < 0.2, "{now:?}");
    // Half the other way: the target comes back at half the speed.
    let half = Input {
        actions: BTreeMap::from([("boom_up".to_owned(), -0.5)]),
        ..Input::default()
    };
    sim.set_input(driver, half).unwrap();
    sim.step(30);
    assert!((sim.actuator(boom).unwrap().target - 7.5).abs() < 1e-9);
    // Out of the seat, the same input moves nothing.
    sim.exit(driver).unwrap();
    sim.set_input(driver, on).unwrap();
    sim.step(30);
    assert!((sim.actuator(boom).unwrap().target - 7.5).abs() < 1e-9);
}

#[test]
fn what_hangs_together_is_weighed_together() {
    let mut world = common::flat_world(GROUND);
    let slew = slew(&mut world);
    let boom = boom(&mut world, slew, Some(6000.0), None);
    // A crate on the undercarriage's top, and one on the ground beside it.
    let on_top = crate_on(&mut world, "CrateOnTop", [0.6, 1.0, 0.6]);
    let beside = crate_on(&mut world, "CrateBeside", [5.0, GROUND, 5.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let assembly = sim.assembly(slew).unwrap();
    assert_eq!(assembly.parts, vec![slew, boom]);
    assert_eq!(assembly.carried, vec![on_top]);
    assert!(
        (assembly.carried_kg - 50.0).abs() < 1.0,
        "{}",
        assembly.carried_kg
    );
    let whole = SLEW_KG + BOOM_KG + 50.0;
    assert!(
        (assembly.mass_kg - whole).abs() < 1.0,
        "{}",
        assembly.mass_kg
    );
    // The centre of mass: the undercarriage's at 0.5 m up, the level boom's at [1.5, 2.15,
    // 0] and the crate's at [0.6, 1.25, 0.6], weighted.
    let centre = assembly.centre_of_mass;
    let expected = [
        (BOOM_KG * 1.5 + 50.0 * 0.6) / whole,
        (SLEW_KG * 0.5 + BOOM_KG * 2.15 + 50.0 * 1.25) / whole,
        50.0 * 0.6 / whole,
    ];
    for (got, want) in centre.iter().zip(expected) {
        assert!((got - want).abs() < 0.02, "{centre:?} vs {expected:?}");
    }
    // Raised, the boom's mass moves with it.
    sim.set_actuator_targets(slew, BTreeMap::from([(boom, 60.0)]))
        .unwrap();
    sim.step(200);
    let raised = sim.assembly(slew).unwrap().centre_of_mass;
    // The boom is a seventeenth of the mass: its rise lifts the whole by 7 cm.
    assert!(raised[1] > centre[1] + 0.05, "{raised:?} vs {centre:?}");
    // The boom's own assembly is itself and what it carries; a crate on the ground is no
    // part of anything.
    assert_eq!(sim.assembly(boom).unwrap().parts, vec![boom]);
    assert!(sim.assembly(beside).unwrap().carried.is_empty());
    // Before the physics holds a body there is no assembly.
    let empty = Sim::new(common::flat_world(GROUND)).unwrap();
    assert!(empty.assembly(slew).is_none());
}

#[test]
fn a_take_over_keeps_a_kept_actuator_and_forgets_one_that_goes() {
    let (mut sim, slew, boom) = settled(6000.0);
    sim.set_actuator_axes(slew, BTreeMap::from([(boom, 1.0)]))
        .unwrap();
    sim.step(30);
    let (target, axis) = (sim.actuator(boom).unwrap().target, 1.0);
    assert!(target > 10.0);
    // The joint's limits change and the actuator stays: it goes on from where it was.
    let mut next = sim.world().clone();
    set_kind(&mut next, boom, |revolute| {
        revolute.limits_deg = Some([-80.0, 50.0])
    });
    sim.replace_world(next).unwrap();
    let now = sim.actuator(boom).unwrap();
    assert_eq!(now.target, target.min(50.0));
    assert_eq!(now.axis, axis);
    sim.step(30);
    // The actuator taken off the joint: its target and its axes are gone.
    let mut next = sim.world().clone();
    set_kind(&mut next, boom, |revolute| revolute.actuator = None);
    sim.replace_world(next).unwrap();
    assert!(sim.actuator(boom).is_none());
    assert_eq!(sim.actuator_axes().count(), 0);
    assert!(sim.actuators_of(slew).is_empty());
    // And put back: it starts going nowhere.
    let mut next = sim.world().clone();
    set_kind(&mut next, boom, |revolute| {
        revolute.actuator = Some(RotaryActuator {
            speed_dps: 30.0,
            max_torque_nm: 6000.0,
            accel_dps2: None,
        });
    });
    sim.replace_world_whole(next).unwrap();
    let now = sim.actuator(boom).unwrap();
    assert_eq!(now.target, 0.0, "{now:?}");
    assert!(!now.stalled);
}

#[test]
fn a_stalled_actuator_is_said_so_after_a_quarter_of_a_second_at_its_limit() {
    // One that holds its start (6000 N·m), weakened to 3000 N·m by a take-over: from the next
    // tick it pushes at its limit, and says so once it has for a quarter of a second.
    let (mut sim, slew, boom) = settled(6000.0);
    let mut next = sim.world().clone();
    set_kind(&mut next, boom, |revolute| {
        revolute.actuator = Some(RotaryActuator {
            speed_dps: 30.0,
            max_torque_nm: 3000.0,
            accel_dps2: None,
        });
    });
    sim.replace_world(next).unwrap();
    assert!(!sim.actuator(boom).unwrap().stalled);
    let mut first_stalled = None;
    for tick in 1..=(STALL_TICKS as u32 + 6) {
        sim.step(1);
        if first_stalled.is_none() && sim.actuator(boom).unwrap().stalled {
            first_stalled = Some(tick);
        }
    }
    let first = first_stalled.expect("it stalls in the end");
    // The count fills in 15 ticks of pushing at the limit, from the first step on.
    assert!(
        (STALL_TICKS as u32..=STALL_TICKS as u32 + 2).contains(&first),
        "stalled at tick {first}"
    );
    // The load is its limit, positive: it pushes up with all it has.
    let now = sim.actuator(boom).unwrap();
    assert!(now.stalled);
    assert!((now.load - 3000.0).abs() < 60.0, "{}", now.load);
    let _ = slew;
}

#[test]
fn an_actuator_coming_up_to_speed_at_its_limit_is_not_stalled() {
    // The boom with 5000 N·m under its 4414 N·m: ordered up, the 586 N·m over the load
    // give its 904 kg·m2 half a radian per second squared, under the 1.05 the ramp asks, so
    // it pushes at its limit for the second it takes to come up to speed while it gains way.
    // It comes closer to its target all that time, so it is not stalled: a heavy swing
    // coming up to speed is no stall.
    let (mut sim, slew, boom) = settled(5000.0);
    sim.set_actuator_targets(slew, BTreeMap::from([(boom, 40.0)]))
        .unwrap();
    let mut stalled_on = None;
    let mut at_limit = 0;
    for tick in 1..=200 {
        sim.step(1);
        let now = sim.actuator(boom).unwrap();
        if now.load >= 4990.0 {
            at_limit += 1;
        }
        if stalled_on.is_none() && now.stalled {
            stalled_on = Some(tick);
        }
    }
    assert_eq!(stalled_on, None, "not stalled while it comes up to speed");
    // It did push at its limit for longer than the stall count allows.
    assert!(
        at_limit > STALL_TICKS.into(),
        "{at_limit} ticks at its limit"
    );
    assert!(angle(&sim, boom) > 39.5, "{}", angle(&sim, boom));
    assert!(!sim.actuator(boom).unwrap().stalled);
}

/// An upper of 1200 kg on a slewing ring about y over the undercarriage, 5 cm above its top
/// (set down on it, the faces' friction would brake the ring), with an actuator of
/// `limit_nm` at 30 degrees a second.
fn upper(world: &mut World, slew: EntityId, limit_nm: f64) -> EntityId {
    box_body(
        world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, GROUND + 1.05, 0.0],
        1200.0,
        vec![Component::Joint(Joint {
            anchor: [0.0, -0.05, 0.0],
            other_anchor: Some([0.0, 1.0, 0.0]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 1.0, 0.0],
                    limits_deg: Some([-180.0, 180.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: limit_nm,
                        accel_dps2: None,
                    }),
                }),
                slew,
            )
        })],
    )
}

#[test]
fn a_weak_slewing_ring_stops_at_its_target_without_swinging_past() {
    // An upper with the boom on it (about 1900 kg·m2 about the ring's axis) and 1000 N·m:
    // the ring comes up to its 30 degrees a second over a second, covering 15 degrees of
    // the way, and, gravity helping it none, needs as long to stop: more than the six
    // ticks of the approach curve give it. Ordered round 60 degrees, it is asked to slow
    // down from what it showed of its own braking (the change of speed it managed at its
    // limit), so it never passes its target by half a degree.
    let mut world = common::flat_world(GROUND);
    let slew = slew(&mut world);
    let upper = upper(&mut world, slew, 1000.0);
    let boom = boom_at(
        &mut world,
        upper,
        [0.0, 2.15, 0.0],
        [1.5, 3.05, 0.0],
        Some(6000.0),
        None,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let ring = |sim: &Sim| sim.joint(upper).unwrap().angle_deg;
    assert!(ring(&sim).abs() < 0.05, "{}", ring(&sim));
    sim.set_actuator_targets(slew, BTreeMap::from([(upper, 60.0)]))
        .unwrap();
    let mut widest = f64::NEG_INFINITY;
    let mut lowest = f64::INFINITY;
    let mut reached = None;
    for tick in 1..=600 {
        sim.step(1);
        let now = ring(&sim);
        widest = widest.max(now);
        if reached.is_none() && (now - 60.0).abs() < 0.5 {
            reached = Some(tick);
        }
        if reached.is_some() {
            lowest = lowest.min(now);
        }
    }
    assert!(widest <= 60.5, "swung past its target to {widest}");
    let tick = reached.expect("within half a degree of its target in ten seconds");
    // Sixty degrees at thirty a second is 120 ticks; a second to come up to speed and a
    // second to stop, the first and the last 15 degrees: about 180.
    assert!((120..=260).contains(&tick), "reached at tick {tick}");
    assert!(lowest >= 59.5, "swung back to {lowest} after it got there");
    sim.step(120);
    assert!((ring(&sim) - 60.0).abs() < 0.1, "{}", ring(&sim));
    assert!(!sim.actuator(upper).unwrap().stalled);
    let _ = boom;
}

/// The scene with a boom of 6000 N·m whose actuator ramps at `accel_dps2`, settled for 30
/// ticks, and the ids.
fn settled_ramping(accel_dps2: f64) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    let slew = slew(&mut world);
    let boom = box_body(
        &mut world,
        "Boom",
        BOOM_SIZE,
        BOOM_AT,
        BOOM_KG,
        vec![Component::Joint(Joint {
            anchor: [-1.5, 0.15, 0.0],
            other_anchor: Some([0.0, 2.15, 0.0]),
            ..Joint::to_entity(
                JointKind::Revolute(Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: Some([-80.0, 60.0]),
                    motor: None,
                    actuator: Some(RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: 6000.0,
                        accel_dps2: Some(accel_dps2),
                    }),
                }),
                slew,
            )
        })],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    (sim, slew, boom)
}

/// Orders the boom to the top of its range and returns how far it got in each of the first
/// `ticks` ticks after, degrees.
fn way_per_tick(sim: &mut Sim, slew: EntityId, boom: EntityId, ticks: u32) -> Vec<f64> {
    sim.set_actuator_targets(slew, BTreeMap::from([(boom, 60.0)]))
        .unwrap();
    let mut was = angle(sim, boom);
    let mut way = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        let now = angle(sim, boom);
        way.push(now - was);
        was = now;
    }
    way
}

#[test]
fn an_actuator_comes_up_to_its_speed_over_half_a_second() {
    // Left to itself the actuator ramps to its speed in half a second: the speed asked
    // changes by a degree a second each tick, so in its tenth tick it goes 10 degrees a
    // second (a sixth of a degree), in its fifteenth 15 (a quarter), and in its thirtieth it
    // has just got to 30; by then it has covered 7.5 degrees, where a start at full speed
    // covers 15. A load lying on what it drives is then shoved with a third as much.
    let (mut sim, slew, boom) = settled_ramping(60.0);
    assert_eq!(sim.actuator(boom).unwrap().accel, 60.0);
    let way = way_per_tick(&mut sim, slew, boom, 60);
    let per_second = |tick: usize| way[tick - 1] * 60.0;
    for (tick, speed) in [(5, 5.0), (10, 10.0), (15, 15.0), (29, 29.0)] {
        let got = per_second(tick);
        assert!(
            (got - speed).abs() <= 1.5,
            "tick {tick}: {got} degrees a second, not {speed}"
        );
    }
    // The default, for one that gives no acceleration: the same ramp.
    let (mut other, other_slew, other_boom) = settled(6000.0);
    assert_eq!(other.actuator(other_boom).unwrap().accel, 60.0);
    let other_way = way_per_tick(&mut other, other_slew, other_boom, 30);
    for (a, b) in way.iter().zip(&other_way) {
        assert!((a - b).abs() < 1e-9, "{a} vs {b}");
    }
    let gone: f64 = way[..30].iter().sum();
    assert!((gone - 7.5).abs() < 0.5, "{gone} degrees in half a second");
    // At its speed from then on: half a degree a tick.
    for tick in [40, 50, 60] {
        assert!(
            (per_second(tick) - 30.0).abs() <= 1.0,
            "tick {tick}: {}",
            per_second(tick)
        );
    }
    assert!(!sim.actuator(boom).unwrap().stalled);
}

#[test]
fn an_actuator_with_an_acceleration_of_its_own_ramps_at_it() {
    // 80 degrees a second squared, under the 100 that the 1586 N·m over its load give the
    // boom's 904 kg·m2, so the ramp is the limit and not the torque: at its speed in
    // 0.375 s, 22 and a half ticks, 5.6 degrees of the way; by tick 30, 9.4 degrees. And
    // 6: five seconds to its speed, so at tick 30 it goes 3 degrees a second, after 0.75
    // degrees. (Asked for 600, the boom still went at its torque's 100: the acceleration
    // asked is a ceiling, and the motor gives what it has.)
    let (mut sim, slew, boom) = settled_ramping(80.0);
    assert_eq!(sim.actuator(boom).unwrap().accel, 80.0);
    let way = way_per_tick(&mut sim, slew, boom, 30);
    for (tick, speed) in [(1, 1.33), (10, 13.33), (22, 29.33), (30, 30.0)] {
        let got = way[tick - 1] * 60.0;
        assert!(
            (got - speed).abs() <= 1.0,
            "tick {tick}: {got} degrees a second, not {speed}"
        );
    }
    let gone: f64 = way.iter().sum();
    assert!((gone - 9.4).abs() < 0.6, "{gone} degrees in half a second");
    let (mut slow, slow_slew, slow_boom) = settled_ramping(6.0);
    let way = way_per_tick(&mut slow, slow_slew, slow_boom, 30);
    assert!(
        (way[29] * 60.0 - 3.0).abs() <= 0.4,
        "tick 30: {}",
        way[29] * 60.0
    );
    let gone: f64 = way.iter().sum();
    assert!(
        (gone - 0.75).abs() < 0.15,
        "{gone} degrees in half a second"
    );
}
