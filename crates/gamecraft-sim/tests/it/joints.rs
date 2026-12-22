//! Joints in the simulation: a `joint` component holds a body to another or to the world
//! while a simulation runs, made where the bodies stand; what a joint measures and carries
//! is read back; a joint added or changed while playing is taken over, and what it measures
//! goes on counted from the same pose; the take-over of the change is the whole take-over to
//! the bit; a joint goes with its entity, with the other's entity, and with a body that is
//! lost; and a joint that cannot be made yet is said once and tried again.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{GRAVITY_MPS2, Sim};
use gamecraft_world::joint::{Distance, Fixed, Revolute};
use gamecraft_world::limits::MAX_COORDINATE_M;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Joint, JointKind, Shape, ShapeKind, World,
};

const GROUND: f64 = 0.0;

/// A box with a body of `mass_kg`, and a joint when one is given: its base (the entity's
/// position, and so the body's) at the middle of its bottom face.
fn box_body(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    mass_kg: f64,
    joint: Option<Joint>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
    ];
    if let Some(joint) = joint {
        components.push(Component::Joint(joint));
    }
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A door: 1 m wide, 2 m high, 4 cm thick, 20 kg, hanging 2 cm above the ground, its base
/// at `[0.5, 0.02, 0]`, so its left edge stands on the world's y axis: hinged to the world
/// about Y at that edge, the hinge at `[0, 0, 0]`. `limits_deg` when it stops somewhere.
fn door(world: &mut gamecraft_world::World, limits_deg: Option<[f64; 2]>) -> EntityId {
    box_body(
        world,
        "Door",
        [1.0, 2.0, 0.04],
        [0.5, 0.02, 0.0],
        20.0,
        Some(Joint {
            anchor: [-0.5, 0.0, 0.0],
            ..Joint::to_world(JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg,
                motor: None,
                actuator: None,
            }))
        }),
    )
}

/// Pushes the door's free edge towards -z: it swings open (a positive angle about +Y).
fn push(sim: &mut Sim, door: EntityId, impulse_ns: f64) {
    sim.impulse_body(
        door,
        [0.0, 0.0, -impulse_ns],
        [0.0; 3],
        Some([1.0, 1.0, 0.02]),
    )
    .unwrap();
}

/// A world with a door, and two simulations of it for the take-over tests.
fn pair(limits_deg: Option<[f64; 2]>) -> (Sim, Sim, EntityId) {
    let mut world = common::flat_world(GROUND);
    let door = door(&mut world, limits_deg);
    let listed = Sim::new(world.clone()).unwrap();
    let whole = Sim::new(world).unwrap();
    (listed, whole, door)
}

/// Everything two simulations must agree on after the same take-over.
fn agree(listed: &Sim, whole: &Sim, what: &str) {
    assert_eq!(listed.tick(), whole.tick(), "{what}: the tick");
    assert_eq!(
        listed.state_hash(),
        whole.state_hash(),
        "{what}: the state hash"
    );
    assert_eq!(listed.world(), whole.world(), "{what}: the world");
    let joints = |sim: &Sim| {
        sim.jointed()
            .map(|id| (id, sim.joint(id).unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(joints(listed), joints(whole), "{what}: the joints");
    assert_eq!(listed.problems(), whole.problems(), "{what}: the problems");
}

/// Both take `next` over (the one as the change it is, the other whole), agree, run
/// `just_after` on the one that took the change over as what it touched, and still agree
/// after the same ticks.
fn both_with(
    listed: &mut Sim,
    whole: &mut Sim,
    change: impl FnOnce(&mut World),
    what: &str,
    just_after: impl FnOnce(&Sim),
) {
    let mut next = listed.world().clone();
    change(&mut next);
    listed
        .replace_world(next.clone())
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    whole
        .replace_world_whole(next)
        .unwrap_or_else(|e| panic!("{what}, whole: {e}"));
    agree(listed, whole, what);
    just_after(listed);
    listed.step(30);
    whole.step(30);
    agree(listed, whole, &format!("{what}, after ticks"));
}

#[test]
fn a_door_hinged_to_the_world_swings_open_and_stops_at_its_limit() {
    let (mut sim, _, door) = pair(Some([0.0, 90.0]));
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![door]);
    let start = sim.joint(door).unwrap();
    assert!(start.angle_deg.abs() < 1e-9, "{start:?}");
    push(&mut sim, door, 40.0);
    let mut widest: f64 = 0.0;
    for _ in 0..60 {
        sim.step(1);
        let now = sim.joint(door).unwrap();
        widest = widest.max(now.angle_deg);
        let base = common::pos(&sim, door);
        // The base swings on a circle of half a metre about the hinge, and hangs there.
        assert!(
            ((base[0] * base[0] + base[2] * base[2]).sqrt() - 0.5).abs() < 0.01,
            "{base:?}"
        );
        assert!((base[1] - 0.02).abs() < 0.01, "{base:?}");
    }
    let now = sim.joint(door).unwrap();
    // 40 N·m·s about the hinge is 6 rad/s on 6.67 kg·m2: 90 degrees in 0.26 s, and there it
    // stays.
    assert!(now.angle_deg > 85.0 && now.angle_deg <= 90.5, "{now:?}");
    // The limit is not infinitely stiff: slammed at 6 rad/s the door goes under a degree
    // past it, and comes back.
    assert!(widest <= 91.0, "never past its limit: {widest}");
    assert!(now.offset_m.abs() < 1e-3 && now.length_m < 1e-3, "{now:?}");
    assert!((now.force_n - 20.0 * GRAVITY_MPS2).abs() < 2.0, "{now:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_joint_changed_while_playing_goes_on_measuring_from_the_same_pose() {
    let (mut listed, mut whole, door) = pair(None);
    for sim in [&mut listed, &mut whole] {
        sim.step(5);
        push(sim, door, 8.0);
        sim.step(20);
    }
    agree(&listed, &whole, "swinging");
    let swung = listed.joint(door).unwrap().angle_deg;
    assert!(swung > 10.0, "{swung}");
    // Limits given: the door (started again at rest by the change, as any body is) keeps its
    // angle; the limits count from where the joint was first made.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(door).unwrap().joint_mut().unwrap().kind = JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some([0.0, 120.0]),
                motor: None,
                actuator: None,
            });
        },
        "limits given to a swinging door",
        |sim| {
            let now = sim.joint(door).unwrap();
            assert!(
                (now.angle_deg - swung).abs() < 1.0,
                "{} against {swung}",
                now.angle_deg
            );
            let rigid = sim.rigid_body(door).unwrap();
            assert_eq!(rigid.velocity_mps, [0.0; 3], "at rest where it stood");
        },
    );
    // Another geometry (the anchor moved): made again where the bodies stand.
    let before = listed.joint(door).unwrap().angle_deg;
    let mut next = listed.world().clone();
    next.entity_mut(door).unwrap().joint_mut().unwrap().anchor = [-0.25, 0.0, 0.0];
    listed.replace_world(next).unwrap();
    let now = listed.joint(door).unwrap();
    assert!(now.angle_deg.abs() < 1.0, "{} was {before}", now.angle_deg);
}

#[test]
fn a_joint_added_while_playing_is_made_where_the_body_stands() {
    let mut world = common::flat_world(GROUND);
    let crate_ = box_body(
        &mut world,
        "Crate",
        [0.5; 3],
        [3.0, GROUND, 0.0],
        10.0,
        None,
    );
    let listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    let mut listed = listed;
    for sim in [&mut listed, &mut whole] {
        sim.step(30);
    }
    let at = common::pos(&listed, crate_);
    // Pinned to the world where it rests: a push no longer moves it.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(crate_)
                .unwrap()
                .set_component(Component::Joint(Joint::to_world(JointKind::Fixed(
                    Fixed {},
                ))));
        },
        "a fixed joint added",
        |sim| {
            assert!(sim.jointed().eq([crate_]));
            assert!(sim.physics().has_joint(crate_));
        },
    );
    for sim in [&mut listed, &mut whole] {
        sim.impulse_body(crate_, [100.0, 0.0, 0.0], [0.0; 3], None)
            .unwrap();
        sim.step(30);
    }
    agree(&listed, &whole, "pushed");
    let now = common::pos(&listed, crate_);
    assert!(
        (now[0] - at[0]).abs() < 1e-3 && (now[2] - at[2]).abs() < 1e-3,
        "{now:?} against {at:?}"
    );
    // Taken off: it is a free body again.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(crate_).unwrap().remove_component("joint");
        },
        "the joint removed",
        |sim| {
            assert_eq!(sim.jointed().count(), 0);
        },
    );
    // (A change to the entity starts its body again at rest, as any body does.) A push now
    // sends it sliding.
    for sim in [&mut listed, &mut whole] {
        sim.impulse_body(crate_, [100.0, 0.0, 0.0], [0.0; 3], None)
            .unwrap();
        sim.step(3);
    }
    agree(&listed, &whole, "pushed again");
    let free = listed.rigid_body(crate_).unwrap();
    assert!(free.velocity_mps[0] > 0.1, "{free:?}");
}

#[test]
fn a_joint_goes_with_its_entity_and_with_the_other_entity() {
    let mut world = common::flat_world(GROUND);
    let a = box_body(
        &mut world,
        "A",
        [0.5; 3],
        [3.0, GROUND, 0.0],
        10.0,
        Some(Joint::to_world(JointKind::Fixed(Fixed {}))),
    );
    let b = box_body(
        &mut world,
        "B",
        [0.5; 3],
        [4.0, GROUND, 0.0],
        10.0,
        Some(Joint::to_entity(JointKind::Fixed(Fixed {}), a)),
    );
    let c = box_body(
        &mut world,
        "C",
        [0.5; 3],
        [6.0, GROUND, 0.0],
        10.0,
        Some(Joint::to_entity(
            JointKind::Distance(Distance {
                min_m: None,
                max_m: 2.0,
            }),
            b,
        )),
    );
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![a, b, c]);
    sim.step(5);
    // B's entity out: C's joint to it goes with it (the document takes it along), A goes on
    // pinned and C is a free body.
    let mut next = sim.world().clone();
    next.remove_entity(b);
    sim.replace_world(next).unwrap();
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![a]);
    assert!(sim.world().entity(c).unwrap().joint().is_none());
    assert!(!sim.physics().has_joint(c));
    sim.step(30);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // A's entity out: nothing is jointed.
    let mut next = sim.world().clone();
    next.remove_entity(a);
    sim.replace_world(next).unwrap();
    assert_eq!(sim.jointed().count(), 0);
}

/// Sends a body out of the world: to the edge, then on at 400 m/s.
fn out_of_the_world(sim: &mut Sim, id: EntityId) {
    let here = common::pos(sim, id);
    sim.teleport_body(id, Some([MAX_COORDINATE_M - 0.5, here[1], 0.0]), None)
        .unwrap();
    sim.set_body_velocity(id, [400.0, 0.0, 0.0], [0.0; 3])
        .unwrap();
}

#[test]
fn a_joint_goes_with_a_lost_body_its_own_and_those_that_held_other_bodies_to_it() {
    // C hangs from the world on a long rope, B from A on another: both can still be sent
    // out of the world. A body that leaves is taken out for good; a joint joins two bodies,
    // so C's own joint goes with C, and B's joint to A goes with A: the running world stays
    // one a document may hold.
    let mut world = common::flat_world(GROUND);
    let a = box_body(&mut world, "A", [0.5; 3], [3.0, GROUND, 0.0], 10.0, None);
    let b = box_body(
        &mut world,
        "B",
        [0.5; 3],
        [4.0, GROUND, 0.0],
        10.0,
        Some(Joint::to_entity(
            JointKind::Distance(Distance {
                min_m: None,
                max_m: 2.0,
            }),
            a,
        )),
    );
    let c = box_body(
        &mut world,
        "C",
        [0.5; 3],
        [6.0, GROUND, 0.0],
        10.0,
        Some(Joint {
            other_anchor: Some([6.0, GROUND + 100.0, 0.0]),
            ..Joint::to_world(JointKind::Distance(Distance {
                min_m: None,
                max_m: 100.0,
            }))
        }),
    );
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![b, c]);
    sim.step(5);
    out_of_the_world(&mut sim, c);
    for _ in 0..10 {
        sim.step(1);
    }
    assert!(sim.rigid_body(c).is_none(), "C left the world");
    assert!(
        sim.world().entity(c).unwrap().joint().is_none(),
        "its joint went with it"
    );
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![b]);
    out_of_the_world(&mut sim, a);
    for _ in 0..10 {
        sim.step(1);
    }
    assert!(sim.rigid_body(a).is_none(), "A left the world");
    assert!(
        sim.world().entity(b).unwrap().joint().is_none(),
        "B's joint to A went with A"
    );
    assert_eq!(sim.jointed().count(), 0);
    assert_eq!(sim.problems().len(), 2, "{:?}", sim.problems());
    assert!(
        sim.problems().iter().all(|p| p.contains("joints")),
        "{:?}",
        sim.problems()
    );
    // The running world is one a document may hold: it would start again.
    sim.world().validate().unwrap();
}

#[test]
fn a_joint_that_cannot_be_made_yet_is_said_once_and_made_when_it_can_be() {
    // A world at the physics' cap: the body a new joint holds on to cannot be built, so the
    // joint cannot be made; it is said once, and made at the take-over that frees room.
    let mut world = common::flat_world(GROUND);
    let first = box_body(&mut world, "First", [0.5; 3], [0.0, GROUND, 0.0], 1.0, None);
    let second = box_body(
        &mut world,
        "Second",
        [0.5; 3],
        [5.0, GROUND, 5.0],
        1.0,
        None,
    );
    for n in 0..gamecraft_sim::physics::MAX_BODIES + 5 {
        let x = (n % 200) as f64 * 2.0;
        let z = (n / 200) as f64 * 2.0;
        common::add_shape(
            &mut world,
            ShapeKind::Box,
            [0.5; 3],
            [x, GROUND - 50.0, z],
            0.0,
            true,
        );
    }
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.rigid_body(first).is_some() && sim.rigid_body(second).is_some());
    assert!(!sim.physics().has_room(), "the world is full");
    let mut next = sim.world().clone();
    // First is jointed to a body that cannot be built while the world is full.
    let late = box_body(&mut next, "Late", [1.0; 3], [50.0, GROUND, 50.0], 1.0, None);
    next.entity_mut(first)
        .unwrap()
        .set_component(Component::Joint(Joint::to_entity(
            JointKind::Distance(Distance {
                min_m: None,
                max_m: 3.0,
            }),
            late,
        )));
    sim.replace_world(next).unwrap();
    assert!(sim.rigid_body(late).is_none(), "no room for it");
    assert!(!sim.physics().has_joint(first));
    let problems = sim.problems().to_vec();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("joint to entity") && p.contains("not made")),
        "{problems:?}"
    );
    // Said once, whatever take-over follows.
    let mut again = sim.world().clone();
    again.entity_mut(second).unwrap().name = "Second, renamed".into();
    sim.replace_world(again).unwrap();
    assert_eq!(sim.problems(), problems, "not said twice");
    // Room made: the joint is made at last.
    // The solids are the shapes without a body: ten of them out makes room.
    let mut roomy = sim.world().clone();
    let solids: Vec<EntityId> = roomy
        .entities()
        .filter(|e| e.body().is_none() && e.shape().is_some())
        .map(|e| e.id)
        .take(10)
        .collect();
    for id in solids {
        roomy.remove_entity(id);
    }
    sim.replace_world(roomy).unwrap();
    // The bodies are built before the fixed colliders of a change are dropped, so the room
    // shows at the next take-over: there the body is built, and the joint with it.
    assert!(!sim.physics().has_joint(first), "{:?}", sim.problems());
    let again = sim.world().clone();
    sim.replace_world(again).unwrap();
    assert!(sim.rigid_body(late).is_some(), "built now");
    assert!(sim.physics().has_joint(first), "{:?}", sim.problems());
    assert_eq!(sim.jointed().collect::<Vec<_>>(), vec![first]);
}

#[test]
fn two_runs_of_a_jointed_world_agree_on_their_hashes_and_readings() {
    let run = || {
        let (mut sim, _, door) = pair(Some([0.0, 90.0]));
        push(&mut sim, door, 40.0);
        let mut readings = Vec::new();
        let mut hashes = Vec::new();
        for _ in 0..90 {
            sim.step(1);
            readings.push(sim.joint(door).unwrap());
            hashes.push(sim.state_hash());
        }
        (readings, hashes)
    };
    assert_eq!(run(), run());
}
