//! Water with a flow (`docs/design/water.md`, *Flow*): a swimmer is carried by the whole
//! flow and one that swims against a faster flow loses ground; a wading character is pushed
//! by a share of the flow that grows with the depth, and deep water ahead holds it on the
//! bank, push included; a rigid body in the water drifts towards the flow's velocity; of two
//! areas that overlap the highest surface's flow counts; still water changes nothing, to the
//! bit; two runs end on the same hash; hostile flows are refused before the simulation.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_character_with, flat_world, pos, walk};
use gamecraft_sim::{Sim, WADE_FLOW_SHARE, WADE_MAX_DEPTH_M, wade_flow_share};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Swim, Water, World,
};

/// A flat world with water `level` deep over it everywhere within ±`half` metres of the
/// origin, flowing at `flow` metres per second on the world axes (`[0, 0]`: still).
fn river(level: f64, half: f64, flow: [f64; 2]) -> World {
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            position: [0.0, level, 0.0],
            components: vec![Component::Water(
                Water::new(
                    0.0,
                    vec![[-half, -half], [half, -half], [half, half], [-half, half]],
                )
                .with_flow(flow),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A still pool from x = 4 to x = 100, `level` deep, over the same bed.
fn pool(world: &mut World, level: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Pool".into(),
            position: [52.0, level, 0.0],
            components: vec![Component::Water(Water::new(
                0.0,
                vec![
                    [-48.0, -100.0],
                    [48.0, -100.0],
                    [48.0, 100.0],
                    [-48.0, 100.0],
                ],
            ))],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A swimmer with the block on (its defaults: 1 m/s, hanging 1.5 m under the surface) at
/// `position`.
fn swimmer(world: &mut World, position: [f64; 3]) -> EntityId {
    add_character_with(
        world,
        position,
        Character {
            swim: Some(Swim::on()),
            ..Character::default()
        },
    )
}

/// A ball `diameter` metres wide weighing `mass_kg`, its base at `position`: a rigid body
/// that rolls.
fn a_ball(world: &mut World, position: [f64; 3], diameter: f64, mass_kg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Ball".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [diameter; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A crate `size` metres on a side weighing `mass_kg`, its base at `position`: a rigid body
/// that slides or stays.
fn a_crate(world: &mut World, position: [f64; 3], size: f64, mass_kg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [size; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn a_swimmer_that_holds_still_is_carried_ten_metres_in_ten_seconds_by_a_one_metre_flow() {
    let mut world = river(2.0, 100.0, [1.0, 0.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(
        sim.water_flow(id),
        Some([1.0, 0.0]),
        "the flow where it stands"
    );
    // 10 s: carried 10 m downstream (1 m/s), to within a nanometre of the sum of 600 ticks;
    // it floats with its feet 1.5 m under the surface and swims the while.
    sim.step(600);
    let [x, y, z] = pos(&sim, id);
    assert!(close(x, 10.0, 1e-9), "x {x}");
    assert!(close(y, 0.5, 1e-9), "y {y}");
    assert!(close(z, 0.0, 1e-9), "z {z}");
    assert_eq!(sim.swimming(id), Some(true));
    let body = sim.body(id).unwrap();
    assert!(
        close(body.velocity[0], 1.0, 1e-12) && close(body.velocity[2], 0.0, 1e-12),
        "it moves at the flow: {:?}",
        body.velocity
    );
    assert_eq!(sim.water_flow(id), Some([1.0, 0.0]));
    // 5 s more: 15 m. The flow is the whole of its motion: it stands still in the water.
    sim.step(300);
    assert!(
        close(pos(&sim, id)[0], 15.0, 1e-9),
        "x {}",
        pos(&sim, id)[0]
    );
    // Across the river instead: a flow north carries it north, and nothing east.
    let mut world = river(2.0, 100.0, [0.0, -1.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(600);
    let [x, _, z] = pos(&sim, id);
    assert!(close(x, 0.0, 1e-9) && close(z, -10.0, 1e-9), "x {x}, z {z}");
    // The named maximum carries it to the river's edge in 5 s and out of the water: on dry
    // land nothing carries it, so it stops just past the edge, never out of the world.
    let mut world = river(2.0, 100.0, [20.0, 0.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(600);
    let [x, y, z] = pos(&sim, id);
    assert!(
        x.is_finite() && y.is_finite() && z.is_finite(),
        "{x} {y} {z}"
    );
    assert!((100.0..100.5).contains(&x), "x {x}");
    assert_eq!(sim.water_flow(id), None, "dry land: no flow");
}

#[test]
fn a_swimmer_against_a_flow_faster_than_it_swims_loses_ground() {
    // The swimmer swims west (1 m/s) in a river flowing east at 3 m/s: it goes east at 2 m/s,
    // downstream, however it swims. After 5 s: 10 m downstream of where it started.
    let mut world = river(2.0, 100.0, [3.0, 0.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(90.0)).unwrap();
    sim.step(300);
    let [x, _, z] = pos(&sim, id);
    assert!(close(x, 10.0, 1e-9), "x {x}: it lost 10 m");
    assert!(close(z, 0.0, 1e-9), "z {z}");
    let body = sim.body(id).unwrap();
    assert!(
        close(body.velocity[0], 2.0, 1e-12),
        "its velocity is the swim and the flow: {:?}",
        body.velocity
    );
    // Against a slower flow (0.5 m/s) it gains, at the difference: 5 m upstream in 10 s.
    let mut world = river(2.0, 100.0, [0.5, 0.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(90.0)).unwrap();
    sim.step(600);
    let [x, _, _] = pos(&sim, id);
    assert!(close(x, -5.0, 1e-9), "x {x}: it gained 5 m");
    // Across the flow: north at its own 1 m/s while the river takes it east at 1 m/s, so in
    // 10 s it is as far north as in still water, and 10 m downstream besides.
    let mut world = river(2.0, 100.0, [1.0, 0.0]);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut still = river(2.0, 100.0, [0.0, 0.0]);
    let calm_id = swimmer(&mut still, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    let mut calm = Sim::new(still).unwrap();
    sim.set_input(id, walk(0.0)).unwrap();
    calm.set_input(calm_id, walk(0.0)).unwrap();
    sim.step(600);
    calm.step(600);
    let [x, _, z] = pos(&sim, id);
    let [cx, _, cz] = pos(&calm, calm_id);
    assert!(close(x, 10.0, 1e-9), "x {x}");
    assert!(close(z, cz, 1e-9), "z {z} vs {cz} in still water");
    assert!(close(cx, 0.0, 1e-9), "still water: x {cx}");
}

#[test]
fn a_wader_is_pushed_by_a_share_of_the_flow_that_grows_with_the_depth() {
    // The share: nothing at the surface, half (`WADE_FLOW_SHARE`) in water as deep as it wades
    // and beyond, in proportion in between.
    for (depth, share) in [
        (0.0, 0.0),
        (WADE_MAX_DEPTH_M, WADE_FLOW_SHARE),
        (5.0, WADE_FLOW_SHARE),
    ] {
        assert!(
            close(wade_flow_share(Some(depth)), share, 1e-12),
            "{depth}: {}",
            wade_flow_share(Some(depth))
        );
    }
    assert!(close(
        wade_flow_share(Some(0.5)),
        WADE_FLOW_SHARE / 3.0,
        1e-12
    ));
    // A river 2 m/s fast. A character that holds still in it is pushed east at the flow times
    // the share for its depth: in 5 s, 1.67 m where it is knee-deep (0.5 m), 3.33 m where it
    // is waist-deep (1.0 m) and 5 m where the water is as deep as it wades (1.5 m).
    for (level, expected) in [(0.5, 5.0 / 3.0), (1.0, 10.0 / 3.0), (1.5, 5.0)] {
        let mut world = river(level, 100.0, [2.0, 0.0]);
        let id = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.step(300);
        let [x, y, z] = pos(&sim, id);
        assert!(
            close(x, expected, 1e-9),
            "{level} m deep: x {x}, expected {expected}"
        );
        assert!(
            close(y, 0.0, 1e-9) && close(z, 0.0, 1e-9),
            "{level}: {x} {y} {z}"
        );
        assert_eq!(sim.water_flow(id), Some([2.0, 0.0]));
        assert_eq!(sim.water_depth(id), Some(level));
        assert_eq!(sim.swimming(id), None, "no block: it never swims");
    }
    // Walking north through waist-deep water: its own 0.7 of 1.6 m/s north, and the push east
    // on top: in 5 s, 5.6 m north and 3.33 m downstream. (The push is not slowed by the
    // water: what its legs ask is.)
    let mut world = river(1.0, 100.0, [2.0, 0.0]);
    let id = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(300);
    let [x, _, z] = pos(&sim, id);
    assert!(
        close(x, 10.0 / 3.0, 1e-9) && close(z, -0.7 * 1.6 * 5.0, 1e-9),
        "x {x}, z {z}"
    );
    let body = sim.body(id).unwrap();
    assert!(
        close(body.velocity[0], 2.0 / 3.0, 1e-12) && close(body.velocity[2], -1.12, 1e-12),
        "{:?}",
        body.velocity
    );
    // Out of the water, no push: the same walk on dry land is 8 m north and nothing else.
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            position: [50.0, 1.0, 50.0],
            components: vec![Component::Water(
                Water::new(
                    0.0,
                    vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                )
                .with_flow([2.0, 0.0]),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let id = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.water_flow(id), None);
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(300);
    let [x, _, z] = pos(&sim, id);
    assert!(
        close(x, 0.0, 1e-9) && close(z, -1.6 * 5.0, 1e-9),
        "dry land: x {x}, z {z}"
    );
}

#[test]
fn deep_water_ahead_holds_a_wader_on_the_bank_push_included() {
    // The river is 1 m deep and flows east at 2 m/s; a pool 2.5 m deep begins at x = 4 (a
    // higher surface over the same bed: the water that counts there). The push would take
    // the wader in at 0.67 m/s; the step that lands in the pool is refused, as it always was,
    // so the wader stops at the pool's edge and stays there.
    let mut world = river(1.0, 100.0, [2.0, 0.0]);
    pool(&mut world, 2.5);
    let id = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.water_flow(id), Some([2.0, 0.0]));
    sim.step(600);
    let [x, y, z] = pos(&sim, id);
    assert!(
        (3.98..=4.0 + 1e-9).contains(&x),
        "held at the pool's edge: x {x}"
    );
    assert!(close(y, 0.0, 1e-9) && close(z, 0.0, 1e-9), "{x} {y} {z}");
    assert_eq!(
        sim.water_depth(id),
        Some(1.0),
        "still in the river, not in the pool"
    );
    // A swimmer, for whom no water is refused, is carried into the pool by the river, and
    // floats there, higher (the pool's level less 1.5); the pool is still, so it stays.
    let mut world = river(1.6, 100.0, [2.0, 0.0]);
    pool(&mut world, 2.5);
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let [x, y, _] = pos(&sim, id);
    assert!(close(x, 2.0, 1e-9) && close(y, 0.1, 1e-9), "1 s: {x} {y}");
    assert_eq!(sim.water_flow(id), Some([2.0, 0.0]));
    sim.step(100);
    let [x, y, _] = pos(&sim, id);
    // 2.5 s at 2 m/s is 5 m: the pool's edge is at 4 m, and at most one pushed step more
    // lands in it, where it floats from then on.
    assert!((4.0 - 1e-9..4.05).contains(&x), "x {x}");
    assert!(close(y, 1.0, 1e-9), "y {y}: the pool's float level");
    assert_eq!(sim.water_flow(id), Some([0.0, 0.0]), "the pool is still");
    sim.step(120);
    assert_eq!(pos(&sim, id)[0], x, "it stays: still water carries nothing");
}

#[test]
fn a_dropped_ball_drifts_with_the_flow_and_a_crate_needs_a_faster_one() {
    // A ball dropped into a river flowing at 1 m/s is carried along: it lands, and rolls
    // downstream, never faster than the water.
    let mut world = river(1.0, 100.0, [1.0, 0.0]);
    let ball = a_ball(&mut world, [0.0, 1.5, 0.0], 0.2, 1.0);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.rigid_body(ball).is_some(), "a body");
    sim.step(300);
    let [x, y, z] = pos(&sim, ball);
    assert!(
        (1.0..5.0).contains(&x),
        "5 s in a 1 m/s flow: it drifted, and no faster than the water: x {x}"
    );
    assert!(
        close(y, 0.0, 1e-2) && close(z, 0.0, 1e-3),
        "on the bed, downstream: {x} {y} {z}"
    );
    let rolling = sim.rigid_body(ball).unwrap();
    assert!(
        (0.5..=1.0 + 1e-9).contains(&rolling.velocity_mps[0]),
        "rolling with the flow: {:?}",
        rolling.velocity_mps
    );
    assert!(!rolling.sleeping, "flowing water wakes what is in it");
    // In still water the same ball lands and does not move.
    let mut still = river(1.0, 100.0, [0.0, 0.0]);
    let calm_ball = a_ball(&mut still, [0.0, 1.5, 0.0], 0.2, 1.0);
    let mut calm = Sim::new(still).unwrap();
    for _ in 0..5 {
        calm.step(60);
        let [x, _, z] = pos(&calm, calm_ball);
        assert!(x == 0.0 && z == 0.0, "still water: {x} {z}");
    }
    // A crate on the bed keeps most of the drag out with its friction: in a slow current
    // (0.4 m/s) it only creeps (0.13 m in 5 s, where the water went 2 m), and it slides in a
    // fast one.
    let mut world = river(0.6, 100.0, [0.4, 0.0]);
    let held = a_crate(&mut world, [0.0, 0.5, 0.0], 1.0, 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(300);
    let [x, y, _] = pos(&sim, held);
    assert!(
        (0.0..0.5).contains(&x) && close(y, 0.0, 1e-2),
        "a slow current: it creeps, no more, on the bed: {x} {y}"
    );
    let mut world = river(0.6, 100.0, [3.0, 0.0]);
    let slid = a_crate(&mut world, [0.0, 0.5, 0.0], 1.0, 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(300);
    let x = pos(&sim, slid)[0];
    assert!(x > 1.0, "slid downstream: x {x}");
    // A body over the water (falling towards it from above the surface) is not in it yet:
    // nothing pushes it until its base is under the surface.
    let mut world = river(0.6, 100.0, [3.0, 0.0]);
    let above = a_crate(&mut world, [0.0, 5.0, 0.0], 1.0, 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    let [x, y, _] = pos(&sim, above);
    assert!(x == 0.0 && y > 0.6, "falling, not pushed: {x} {y}");
}

#[test]
fn still_water_changes_nothing_to_the_bit() {
    // The same walk with and without a flow of 0 written on the pond, and with a pond that
    // does not flow while another area far away does: every position and the state hash are
    // the same, tick by tick.
    let mut plain = flat_world(0.0);
    let a = add_character(&mut plain, [-3.0, 0.0, 0.0]);
    let pond = |flow: Option<[f64; 2]>| {
        let mut water = Water::new(
            0.0,
            vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
        );
        if let Some(flow) = flow {
            water.flow = flow;
        }
        EntityDraft {
            name: "Pond".into(),
            position: [7.0, 1.0, 0.0],
            components: vec![Component::Water(water)],
            ..EntityDraft::default()
        }
    };
    let mut still = plain.clone();
    still.add_entity(pond(None)).unwrap();
    let mut zero = plain.clone();
    zero.add_entity(pond(Some([0.0, 0.0]))).unwrap();
    let mut elsewhere = plain.clone();
    elsewhere.add_entity(pond(None)).unwrap();
    elsewhere
        .add_entity(EntityDraft {
            name: "Brook".into(),
            position: [100.0, 0.3, 100.0],
            components: vec![Component::Water(
                Water::new(
                    0.0,
                    vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                )
                .with_flow([0.0, 1.0]),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(
        zero.to_json().unwrap(),
        still.to_json().unwrap(),
        "a flow of 0 is not written"
    );
    let mut sims = [
        Sim::new(still).unwrap(),
        Sim::new(zero).unwrap(),
        Sim::new(elsewhere).unwrap(),
    ];
    for s in &mut sims {
        s.set_input(a, walk(-90.0)).unwrap();
    }
    for _ in 0..10 {
        for s in &mut sims {
            s.step(60);
        }
        // The pond and the same pond with a flow of 0 written: the same, to the hash. The
        // brook elsewhere changes the document, and the hash counts the document; nothing
        // else does: the walker goes exactly as it does without it.
        let first = (pos(&sims[0], a), sims[0].state_hash());
        assert_eq!(
            (pos(&sims[1], a), sims[1].state_hash()),
            first,
            "a flow of 0 is still water, at tick {}",
            sims[1].tick()
        );
        for (n, s) in sims.iter().enumerate() {
            assert_eq!(pos(s, a), first.0, "run {n} at tick {}", s.tick());
            // In the water it is asked of, the flow is 0; on dry land there is none.
            assert_eq!(s.water_flow(a), s.water_depth(a).map(|_| [0.0, 0.0]));
        }
    }
}

#[test]
fn two_runs_of_a_flow_end_on_the_same_hash() {
    let make = || {
        let mut world = river(2.0, 100.0, [1.5, -0.5]);
        let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
        let dropped = a_ball(&mut world, [3.0, 1.0, 3.0], 0.3, 2.0);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(-45.0)).unwrap();
        (sim, id, dropped)
    };
    let (mut one, id, dropped) = make();
    let (mut two, _, _) = make();
    for _ in 0..10 {
        one.step(60);
        two.step(60);
        assert_eq!(one.state_hash(), two.state_hash(), "tick {}", one.tick());
        assert_eq!(pos(&one, dropped), pos(&two, dropped));
    }
    // And the run with the flow is not the run without it: the flow is data, and it carried
    // them.
    let mut world = river(2.0, 100.0, [0.0, 0.0]);
    let calm_id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let mut calm = Sim::new(world).unwrap();
    calm.set_input(calm_id, walk(-45.0)).unwrap();
    calm.step(600);
    assert_ne!(one.state_hash(), calm.state_hash());
    assert_ne!(pos(&one, id), pos(&calm, calm_id));
}

#[test]
fn of_two_areas_that_overlap_the_highest_surface_s_flow_counts() {
    // A river 1.6 m deep flowing east at 1 m/s, and over the middle of it a pool of a higher
    // surface (1.9 m) flowing north at 2 m/s: where the pool is, its flow counts, for a
    // swimmer and for a body alike. The swimmer is taken north for 2.5 s (5 m, the pool's
    // edge), and from there east by the river, floating at the river's level.
    let mut world = river(1.6, 100.0, [1.0, 0.0]);
    world
        .add_entity(EntityDraft {
            name: "Pool".into(),
            position: [0.0, 1.9, 0.0],
            components: vec![Component::Water(
                Water::new(
                    0.0,
                    vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                )
                .with_flow([0.0, -2.0]),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let id = swimmer(&mut world, [0.0, 0.0, 0.0]);
    let dropped = a_ball(&mut world, [2.0, 0.0, 2.0], 0.2, 1.0);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(
        sim.water_flow(id),
        Some([0.0, -2.0]),
        "the pool's flow counts"
    );
    sim.step(60);
    let [x, y, z] = pos(&sim, id);
    assert!(close(x, 0.0, 1e-9), "no eastward flow in the pool: x {x}");
    assert!(close(z, -2.0, 1e-9), "taken north by the pool: z {z}");
    assert!(
        close(y, 0.4, 1e-9),
        "it floats at the pool's level less 1.5: y {y}"
    );
    let push = sim.rigid_body(dropped).unwrap().velocity_mps;
    assert!(
        push[2] < -1.0 && push[0].abs() < 1e-3,
        "the ball is taken north too: {push:?}"
    );
    sim.step(240);
    let [x, y, z] = pos(&sim, id);
    assert!(
        (2.45..2.55).contains(&x),
        "2.5 s in the river at 1 m/s from the pool's edge: x {x}"
    );
    assert!(
        (-5.05..-4.99).contains(&z),
        "z {z}: out of the pool, the river has no northward flow"
    );
    assert!(close(y, 0.1, 1e-9), "the river's float level: y {y}");
    assert_eq!(
        sim.water_flow(id),
        Some([1.0, 0.0]),
        "the river's flow counts now"
    );
}

#[test]
fn the_flow_is_asked_of_a_character_and_refused_before_the_simulation() {
    let mut world = river(1.0, 10.0, [1.0, -1.0]);
    let wet = add_character(&mut world, [0.0, 0.0, 0.0]);
    let dry = add_character(&mut world, [50.0, 0.0, 50.0]);
    let sim = Sim::new(world).unwrap();
    assert_eq!(sim.water_flow(wet), Some([1.0, -1.0]));
    assert_eq!(sim.water_flow(dry), None, "dry land");
    // A flow that is not a number or beyond the maximum never reaches the simulation: the
    // document refuses it, naming the axis, and nothing is added.
    let mut w = World::new("bad", 1);
    for (flow, axis) in [
        ([f64::NAN, 0.0], "water.flow[0]"),
        ([0.0, f64::INFINITY], "water.flow[1]"),
        ([0.0, 1e9], "water.flow[1]"),
    ] {
        let e = w
            .add_entity(EntityDraft {
                name: "Bad".into(),
                components: vec![Component::Water(Water::default().with_flow(flow))],
                ..EntityDraft::default()
            })
            .unwrap_err()
            .to_string();
        assert!(e.contains(axis), "{e}");
        assert!(e.contains("metres per second"), "{e}");
    }
    assert!(w.entities().next().is_none(), "nothing was added");
}
