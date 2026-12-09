//! A prism with a `body` is a rigid body: the hull of its extrusion (the document refuses
//! one whose outline is concave or has holes), with the mass of its volume. It rests, it is
//! pushed and tumbles as that hull, and a ray meets it turned. A prism on the terrain
//! (`shape.base` `terrain`) is met where its walls go down to the ground under their corners:
//! a character, a ray and a body meet the walls the picture shows, and the collider follows
//! the ground when the ground is changed under it, as after a whole take-over.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{add_character, flat_world, pos, prism_distance, walk, world_rings};
use gamecraft_sim::{Groups, Sim, physics::Kind, ray};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Road, RoadFlatten, RoadProfile, Shape, ShapeKind,
    Terrain, TerrainSource, World, prism::Base,
};

const TOL: f64 = 1e-9;
/// The tangent of 12 degrees, to the last bit.
const TAN_12_DEG: f64 = 0.21255656167002213;

/// A square of half `half`, counter-clockwise.
fn square(half: f64) -> Vec<[f64; 2]> {
    vec![[-half, -half], [half, -half], [half, half], [-half, half]]
}

/// A prism `outline`, `height_m` high, on its base or on the terrain.
fn prism_shape(outline: Vec<[f64; 2]>, height_m: f64, base: Base) -> Shape {
    Shape {
        kind: ShapeKind::Prism,
        outline,
        holes: Vec::new(),
        height_m: Some(height_m),
        base,
        solid: true,
        visible: true,
        ..Shape::default()
    }
}

/// A rigid prism `outline`, `height_m` high, with a body of 1 kg, its base at `at`.
fn rigid_prism(world: &mut World, outline: Vec<[f64; 2]>, height_m: f64, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "prism".into(),
            position: at,
            components: vec![
                Component::Shape(prism_shape(outline, height_m, Base::Flat)),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A cube of 1 m with a body of 1 kg, its base at `bottom`.
fn cube(world: &mut World, bottom: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "cube".into(),
            position: bottom,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The ground of a 12-degree slope rising along x.
fn ground(x: f64) -> f64 {
    x * TAN_12_DEG
}

/// A world on a 12-degree slope rising along x, 256 m square, cells of 2 m: two nodes a
/// side, the ground at x is `x * tan 12`.
fn slope_world() -> World {
    let mut world = World::new("slope", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![ground(-128.0), ground(128.0), ground(-128.0), ground(128.0)].into(),
        },
        ..Default::default()
    });
    world
}

/// A prism 12 m along x and 6 m along z, 4 m high, from world x = -2 to 10: its base at
/// the ground of its high end, so its low end stands 2.55 m over the ground, more than a
/// character is tall. On the terrain (`on_it`) its walls go down to the ground there.
fn ramp_prism(world: &mut World, on_it: bool) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "ramp".into(),
            position: [4.0, ground(10.0), 0.0],
            components: vec![Component::Shape(prism_shape(
                vec![[-6.0, -3.0], [6.0, -3.0], [6.0, 3.0], [-6.0, 3.0]],
                4.0,
                if on_it { Base::Terrain } else { Base::Flat },
            ))],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_rigid_prism_is_the_hull_of_its_extrusion_and_rests() {
    let mut world = flat_world(0.0);
    // A wedge: a right triangle of 3 m legs, 1 m high. Its centre of mass is the centroid of
    // the triangle, half way up.
    let wedge = rigid_prism(
        &mut world,
        vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]],
        1.0,
        [0.0; 3],
    );
    let tall = rigid_prism(&mut world, square(0.5), 3.0, [10.0, 2.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    // The tall one falls 2 m: after half a second it is 1.23 m down (half g t-squared), to
    // the step of the library, and nothing turns it as it falls on its flat bottom.
    for _ in 0..30 {
        sim.step(1);
    }
    let falling = sim.rigid_body(tall).unwrap();
    let closed_form = 2.0 - 0.5 * 9.81 * 0.25;
    assert!(
        (falling.position[1] - closed_form).abs() < 0.06,
        "{falling:?} against {closed_form}"
    );
    assert!(
        falling.orientation.pitch_deg.abs() < 0.01 && falling.orientation.roll_deg.abs() < 0.01,
        "{falling:?}"
    );
    for _ in 0..270 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    for id in [wedge, tall] {
        assert_eq!(sim.physics().kind(id), Some(Kind::Dynamic));
        let rest = sim.rigid_body(id).expect("a body");
        assert!(rest.position[1].abs() < 1e-3, "{id}: {rest:?}");
        assert!(
            rest.orientation.pitch_deg.abs() < 0.01 && rest.orientation.roll_deg.abs() < 0.01,
            "{id}: {rest:?}"
        );
        assert_eq!(rest.mass_kg, 1.0);
        assert!(rest.sleeping, "{id}: not asleep at rest: {rest:?}");
    }
    // The wedge's centre of mass is the centroid of its triangle, half way up; the tall
    // one's is its middle, 1.5 m up.
    let rest = sim.rigid_body(wedge).unwrap();
    assert!(
        (rest.centre_of_mass[0] - 2.0).abs() < 1e-3
            && (rest.centre_of_mass[1] - 0.5).abs() < 1e-3
            && (rest.centre_of_mass[2] - 1.0).abs() < 1e-3,
        "the centroid of the triangle: {rest:?}"
    );
    let rest = sim.rigid_body(tall).unwrap();
    // (A fall of 2 m lands it a few millimetres from where it fell.)
    assert!(
        (rest.centre_of_mass[0] - 10.0).abs() < 5e-3
            && (rest.centre_of_mass[1] - 1.5).abs() < 1e-3
            && rest.centre_of_mass[2].abs() < 5e-3,
        "the middle of the tall prism: {rest:?}"
    );
    // Without its `body` the same wedge is a fixed surface, as it always was.
    let mut world = flat_world(0.0);
    let fixed = world
        .add_entity(EntityDraft {
            name: "wedge".into(),
            components: vec![Component::Shape(prism_shape(
                vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]],
                1.0,
                Base::Flat,
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    cube(&mut world, [1.0, 2.0, 1.0]);
    let sim = Sim::new(world).unwrap();
    assert_eq!(sim.physics().kind(fixed), Some(Kind::Fixed));
}

#[test]
fn a_rigid_prism_pushed_high_up_tumbles_and_lands_on_a_face() {
    let mut world = flat_world(0.0);
    let tall = rigid_prism(&mut world, square(0.5), 3.0, [0.0; 3]);
    let mut sim = Sim::new(world).unwrap();
    common::settle(&mut sim);
    // A push of 2 N·s at the top edge towards +x, on 1 kg: it tips past its base and falls.
    sim.impulse_body(tall, [2.0, 0.0, 0.0], [0.0; 3], Some([0.0, 3.0, 0.0]))
        .unwrap();
    let corners = |half: f64, height: f64| -> Vec<[f64; 3]> {
        let mut corners = Vec::new();
        for x in [-half, half] {
            for z in [-half, half] {
                for y in [0.0, height] {
                    corners.push([x, y, z]);
                }
            }
        }
        corners
    };
    let mut lowest = f64::INFINITY;
    let mut tipped = false;
    for _ in 0..600 {
        sim.step(1);
        let body = sim.rigid_body(tall).unwrap();
        for c in corners(0.5, 3.0) {
            let turned = body.orientation.turn(c);
            lowest = lowest.min(body.position[1] + turned[1]);
        }
        let (pitch, roll) = (body.orientation.pitch_deg, body.orientation.roll_deg);
        if pitch.abs() > 45.0 || roll.abs() > 45.0 {
            tipped = true;
        }
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert!(tipped, "it never tipped over");
    // The library lets a corner sink a little into the ground as the body lands.
    assert!(lowest > -0.06, "a corner went {lowest} m below the ground");
    let rest = sim.rigid_body(tall).unwrap();
    let (pitch, roll) = (rest.orientation.pitch_deg, rest.orientation.roll_deg);
    assert!(
        (pitch.abs() - 90.0).abs() < 3.0 || (roll.abs() - 90.0).abs() < 3.0,
        "not on a side face: {rest:?}"
    );
    // On its side face: its axis half a metre up, towards +x from where it stood, still on
    // the line z = 0, and at rest.
    assert!((rest.position[1] - 0.5).abs() < 0.02, "{rest:?}");
    assert!(rest.position[0] > 0.2 && rest.position[0] < 2.0, "{rest:?}");
    assert!(rest.position[2].abs() < 0.02, "{rest:?}");
    assert!(rest.velocity_mps.iter().all(|v| v.abs() < 0.01), "{rest:?}");
}

#[test]
fn a_ray_meets_a_tilted_prism_as_the_hull_of_its_extrusion() {
    let mut world = flat_world(0.0);
    // Lying along z: turned a quarter about the x axis, the square of its base facing the
    // ray, from half a metre under its origin to half a metre over it.
    let tilted = world
        .add_entity(EntityDraft {
            name: "lying".into(),
            pitch_deg: 90.0,
            roll_deg: 0.0,
            components: vec![
                Component::Shape(prism_shape(square(0.5), 4.0, Base::Flat)),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let none = |_| false;
    let hit = ray::cast(&world, None, [-3.0, 0.25, 2.0], [1.0, 0.0, 0.0], 10.0, none)
        .expect("the ray meets the side of the lying prism");
    assert_eq!(hit.entity, Some(tilted));
    assert!((hit.hit.distance_m - 2.5).abs() < TOL, "{hit:?}");
    // 3.5 m up: where the upright prism stood, over the lying one.
    assert!(
        ray::cast(&world, None, [-3.0, 3.5, 2.0], [1.0, 0.0, 0.0], 10.0, none).is_none(),
        "the ray met what is not there"
    );
}

#[test]
fn a_character_is_stopped_by_a_prism_on_the_terrain_where_its_wall_goes_down() {
    // On its base: the low end of the prism stands 2.55 m over the ground, and a character
    // walks in under it, through where its wall is drawn from the base up.
    let mut world = slope_world();
    ramp_prism(&mut world, false);
    let id = add_character(&mut world, [-6.0, ground(-6.0), 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(-90.0)).unwrap();
    let mut under = false;
    for _ in 0..400 {
        sim.step(1);
        let p = pos(&sim, id);
        if p[0] > -1.0 {
            under = true;
        }
    }
    assert!(
        under,
        "it never came past the wall's place: {:?}",
        pos(&sim, id)
    );

    // On the terrain: the wall goes down to the ground under it, and the character stops a
    // radius from it, every tick outside the footprint.
    let mut world = slope_world();
    let prism = ramp_prism(&mut world, true);
    let rings = world_rings(world.entity(prism).unwrap());
    let id = add_character(&mut world, [-6.0, ground(-6.0), 0.0]);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.set_input(id, walk(-90.0)).unwrap();
    for _ in 0..600 {
        sim.step(1);
        let p = pos(&sim, id);
        let d = prism_distance([p[0], p[2]], &rings);
        assert!(d >= 0.3 - TOL, "distance {d} at {p:?}");
        assert!((p[1] - ground(p[0])).abs() < 1e-6, "off the ground: {p:?}");
    }
    let end = pos(&sim, id);
    assert!((end[0] - (-2.0 - 0.3)).abs() < TOL, "{end:?}");
}

#[test]
fn a_body_and_a_ray_meet_a_prism_on_the_terrain_under_its_base() {
    let mut world = slope_world();
    let prism = ramp_prism(&mut world, true);
    // A ray a quarter metre up, into the wall at x = -2 where the ground is 0.43 m below:
    // over the ground it meets the wall; without the ground the prism stands on its base,
    // 2.13 m up, and the ray passes under it.
    let none = |_| false;
    assert!(
        ray::cast(&world, None, [-5.0, 0.25, 0.0], [1.0, 0.0, 0.0], 10.0, none).is_none(),
        "met the prism on its base"
    );
    let mut sim = Sim::new(world).unwrap();
    let hit = ray::cast(
        sim.world(),
        sim.heights(),
        [-5.0, 0.25, 0.0],
        [1.0, 0.0, 0.0],
        10.0,
        none,
    )
    .expect("the wall goes down to the ground");
    assert_eq!(hit.entity, Some(prism));
    assert!((hit.hit.distance_m - 3.0).abs() < TOL, "{hit:?}");

    // A cube sent uphill at the buried wall stops against it: under the base of the prism,
    // where the wall goes down to the ground. A second world takes every change over whole,
    // and must step to the same state.
    let mut world = slope_world();
    ramp_prism(&mut world, true);
    let sent = cube(&mut world, [-4.0, ground(-4.0), 0.0]);
    let mut sim = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    // With a body in the world the physics keeps the fixed colliders.
    assert_eq!(sim.physics().kind(prism), Some(Kind::Fixed));
    for s in [&mut sim, &mut whole] {
        common::settle(s);
        s.set_body_velocity(sent, [6.0, 0.0, 0.0], [0.0; 3])
            .unwrap();
    }
    let mut furthest = f64::NEG_INFINITY;
    for _ in 0..240 {
        sim.step(1);
        whole.step(1);
        let p = pos(&sim, sent);
        furthest = furthest.max(p[0] + 0.5);
        assert!(p[0] + 0.5 <= -2.0 + 0.05, "through the wall: {p:?}");
    }
    assert!(furthest > -2.3, "it never came to the wall: {furthest}");
    let rest = pos(&sim, sent);
    assert!(rest[0] + 0.5 <= -2.0 + 0.02, "{rest:?}");
    assert_eq!(sim.state_hash(), whole.state_hash());

    // The ground under it is made twice as steep: the collider follows, as after a whole
    // take-over, and the two step to the same state.
    let mut steeper = sim.world().clone();
    let terrain = steeper.terrain.take().unwrap();
    steeper.terrain = Some(Terrain {
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![
                ground(-128.0) * 2.0,
                ground(128.0) * 2.0,
                ground(-128.0) * 2.0,
                ground(128.0) * 2.0,
            ]
            .into(),
        },
        ..terrain
    });
    steeper.validate().unwrap();
    sim.replace_world(steeper.clone()).unwrap();
    whole.replace_world_whole(steeper).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert_eq!(sim.state_hash(), whole.state_hash());
    sim.step(30);
    whole.step(30);
    assert_eq!(sim.state_hash(), whole.state_hash());
    assert_eq!(sim.world(), whole.world());
    // The cube, on ground that dropped under it, is not under the ground nor in the wall.
    let p = pos(&sim, sent);
    assert!(p[0] + 0.5 <= -2.0 + 0.02, "{p:?}");
    assert!(p[1] >= ground(p[0]) * 2.0 - 0.05, "{p:?}");
}

#[test]
fn a_prism_on_the_terrain_follows_a_ground_a_road_levels_under_a_running_world() {
    // A road that starts to level the ground changes it under a change the take-over keeps
    // to what was touched: the collider of a prism on the terrain follows, as after a whole
    // take-over, and the two step to the same state.
    let mut world = slope_world();
    let ramp = ramp_prism(&mut world, true);
    cube(&mut world, [-40.0, ground(-40.0), 40.0]);
    let mut sim = Sim::new(world).unwrap();
    let mut whole = Sim::new(sim.world().clone()).unwrap();
    common::settle(&mut sim);
    common::settle(&mut whole);
    assert_eq!(sim.state_hash(), whole.state_hash());
    let mut next = sim.world().clone();
    next.add_entity(EntityDraft {
        name: "level".into(),
        components: vec![Component::Road(Road {
            flatten: Some(RoadFlatten {
                profile: RoadProfile::Balanced,
                ..RoadFlatten::new(4.0, None)
            }),
            ..Road::new(vec![[-20.0, 0.0], [20.0, 0.0]])
        })],
        ..EntityDraft::default()
    })
    .unwrap();
    sim.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    assert_eq!(sim.state_hash(), whole.state_hash());
    // The bottom of the ramp's low wall (at x = -2, from z = -3 to 3) is straight between
    // the ground under its ends: at the ground of the slope there before, at the levelled
    // ground now.
    let bottom = |sim: &Sim| -> f64 {
        let field = sim.heights().expect("a ground");
        let under = |z: f64| field.height_at(-2.0, z).expect("on the terrain");
        (under(-3.0) + under(3.0)) / 2.0
    };
    let before = ground(-2.0);
    let now = bottom(&sim);
    assert!(
        (now - before).abs() > 0.05,
        "the road did not level the ground at the ramp's wall: {now} against {before}"
    );
    assert_eq!(
        now,
        bottom(&whole),
        "the ground of the change is the ground of the whole take-over"
    );
    // A ray uphill from x = -5 into the wall of the ramp, in the physics itself: the wall
    // stands from the new ground up, so a ray under it meets nothing of the ramp and a ray
    // over it meets the wall 3 m on, as after the whole take-over.
    let mid = (now + before) / 2.0;
    for h in [now - 0.05, mid, now + 0.05] {
        let origin = [-5.0, h, 0.0];
        let listed =
            sim.physics()
                .ray_against(ramp, origin, [1.0, 0.0, 0.0], 10.0, Groups::EVERYWHERE);
        let entire =
            whole
                .physics()
                .ray_against(ramp, origin, [1.0, 0.0, 0.0], 10.0, Groups::EVERYWHERE);
        assert_eq!(listed.is_some(), entire.is_some(), "at {h} m");
        assert_eq!(
            listed.is_some(),
            h >= now,
            "at {h} m, the wall from {now} up"
        );
        if let Some(strike) = listed {
            assert!((strike.at - 3.0).abs() < 1e-3, "at {h} m: {strike:?}");
            assert!((strike.normal[0] + 1.0).abs() < 1e-6, "{strike:?}");
        }
    }
    // A ray just over the new bottom of the wall, under the old one: the simulation's own
    // ray over its solids, beside the road (4 m wide, whose levelled surface a ray along
    // its middle meets first), meets the wall there too.
    let hit = ray::cast(
        sim.world(),
        sim.heights(),
        [-5.0, now + 0.05, 2.6],
        [1.0, 0.0, 0.0],
        10.0,
        |_| false,
    )
    .expect("the wall goes down to the new ground");
    assert_eq!(hit.entity, Some(ramp));
    assert!((hit.hit.distance_m - 3.0).abs() < TOL, "{hit:?}");
    sim.step(30);
    whole.step(30);
    assert_eq!(sim.state_hash(), whole.state_hash());
}

#[test]
fn two_runs_of_a_tumbling_prism_end_on_the_same_hash_and_its_removal_is_quiet() {
    let mut world = flat_world(0.0);
    let tall = rigid_prism(&mut world, square(0.5), 3.0, [0.0; 3]);
    let mut a = Sim::new(world.clone()).unwrap();
    let mut b = Sim::new(world).unwrap();
    let start = a.state_hash();
    assert_eq!(start, b.state_hash());
    for s in [&mut a, &mut b] {
        s.impulse_body(tall, [2.0, 0.0, 0.0], [0.0; 3], Some([0.0, 3.0, 0.0]))
            .unwrap();
    }
    for _ in 0..240 {
        a.step(1);
        b.step(1);
    }
    assert_ne!(a.state_hash(), start, "it never moved");
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.world(), b.world());
    // Taken out between ticks: the ticks that follow step without it and say nothing.
    let mut without = a.world().clone();
    without.remove_entity(tall).unwrap();
    a.replace_world(without).unwrap();
    for _ in 0..60 {
        a.step(1);
    }
    assert!(a.problems().is_empty(), "{:?}", a.problems());
    assert!(a.rigid_body(tall).is_none());
    assert!(a.world().entity(tall).is_none());
}
