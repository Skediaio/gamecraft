//! Rigid bodies in the simulation: a `body` component makes an entity fall, land and sleep
//! on the engine's own ground, with its pose written into the entity every tick; the state
//! hash covers the bodies and nothing else moves; a world without a body has no physics at
//! all; a change to a body's entity starts it again at rest while the others fly on; a
//! model becomes a body once its asset is measured; and a body that leaves the world is
//! taken out.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, noise_world, pos, walk};
use gamecraft_math::Portable as _;
use gamecraft_sim::{DT, GRAVITY_MPS2, Sim, collisions_pass_over};
use gamecraft_world::{
    Body, Collision, Component, EntityDraft, EntityId, Layers, Model, ModelBounds, Scale, Shape,
    ShapeKind, TerrainSource, World,
};
use std::collections::BTreeMap;

const GROUND: f64 = 0.0;

/// A box of `size` with a `body` component, its base at `position`, turned by the angles.
fn body_box(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    angles: [f64; 3],
    body: Body,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: angles[0],
            pitch_deg: angles[1],
            roll_deg: angles[2],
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

/// A cube of 1 m with a body of `mass_kg`, its base `bottom_m` above the ground at (0, 0).
fn cube(world: &mut World, mass_kg: f64, bottom_m: f64) -> EntityId {
    body_box(
        world,
        "Cube",
        [1.0; 3],
        [0.0, GROUND + bottom_m, 0.0],
        [0.0; 3],
        Body::of_mass(mass_kg),
    )
}

/// The base of a body's entity.
fn base(sim: &Sim, id: EntityId) -> [f64; 3] {
    pos(sim, id)
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn a_world_without_a_body_has_no_physics_and_keeps_its_tick() {
    let mut world = flat_world(GROUND);
    let hero = add_character(&mut world, [0.0, GROUND, 0.0]);
    common::add_shape(
        &mut world,
        ShapeKind::Box,
        [2.0, 1.0, 2.0],
        [3.0, GROUND, 0.0],
        0.0,
        true,
    );
    let mut sim = Sim::new(world).unwrap();
    assert!(!sim.physics().has_dynamic());
    assert!(!sim.physics().has_terrain());
    assert_eq!(sim.physics().fixed_ids().count(), 0);
    assert_eq!(sim.rigid_bodies().count(), 0);
    assert!(sim.problems().is_empty());
    sim.set_input(hero, walk(0.0)).unwrap();
    for _ in 0..120 {
        sim.step(1);
        assert!(!sim.physics().has_dynamic());
        assert!(!sim.physics().has_terrain(), "no statics are made");
    }
    // A shape that is not a body stays where the document put it, and a character walks
    // where it stood: the tick has no physics.
    assert_eq!(pos(&sim, EntityId(2)), [3.0, GROUND, 0.0]);
    assert!(!sim.physics().has_dynamic());
}

#[test]
fn a_cube_falls_the_closed_form_distance_before_it_lands() {
    let mut world = flat_world(GROUND);
    let cube = cube(&mut world, 1.0, 9.5);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.physics().has_dynamic());
    assert!(sim.physics().has_terrain());
    let start = base(&sim, cube);
    assert_eq!(start, [0.0, 9.5, 0.0]);
    const TICKS: u64 = 30;
    for _ in 0..TICKS {
        sim.step(1);
    }
    let t = DT * TICKS as f64;
    let closed_form = 0.5 * GRAVITY_MPS2 * t * t;
    let fallen = start[1] - base(&sim, cube)[1];
    // The library integrates in substeps with the velocity first (semi-implicit Euler),
    // which leads the closed form by less than one substep of travel.
    let lead = GRAVITY_MPS2 * t * (DT / 4.0);
    assert!(
        (fallen - closed_form).abs() <= lead,
        "after {t} s the cube fell {fallen} m; the closed form says {closed_form} m, and the \
         integrator may lead it by at most {lead} m"
    );
    let body = sim.rigid_body(cube).unwrap();
    let speed = body.velocity_mps[1].abs();
    let full_speed = GRAVITY_MPS2 * t;
    assert!(
        (speed - full_speed).abs() <= GRAVITY_MPS2 * (DT / 4.0),
        "after {t} s the cube falls at {speed} m/s; the closed form says {full_speed} m/s"
    );
    // The x and z stay, and the angles are the document's.
    let e = sim.world().entity(cube).unwrap();
    assert_eq!((e.position[0], e.position[2]), (0.0, 0.0));
    assert_eq!((e.rotation_y_deg, e.pitch_deg, e.roll_deg), (0.0, 0.0, 0.0));
}

#[test]
fn a_cube_dropped_from_two_metres_comes_to_rest_and_sleeps() {
    // Stated: within five seconds (300 ticks), with the library's own sleep settings; and
    // not before it can have fallen (0.64 s: tick 38).
    const WITHIN_TICKS: u64 = 300;
    const EARLIEST_TICK: u64 = 38;
    let mut world = flat_world(GROUND);
    let cube = cube(&mut world, 10.0, 2.0);
    let mut sim = Sim::new(world).unwrap();
    let mut slept_at_tick = None;
    for tick in 1..=WITHIN_TICKS {
        sim.step(1);
        if sim.rigid_body(cube).unwrap().sleeping {
            slept_at_tick = Some(tick);
            break;
        }
    }
    let slept_at_tick = slept_at_tick.unwrap_or_else(|| {
        panic!(
            "the cube was still awake after {WITHIN_TICKS} ticks: {:?}",
            sim.rigid_body(cube)
        )
    });
    assert!(
        slept_at_tick >= EARLIEST_TICK,
        "asleep at tick {slept_at_tick}"
    );
    // Its entity is where the cube is: on the ground, within a centimetre, unturned.
    let b = base(&sim, cube);
    assert!(
        close(b[1], GROUND, 0.01),
        "the cube sleeps with its base at {}, not on the ground ({GROUND})",
        b[1]
    );
    let e = sim.world().entity(cube).unwrap();
    assert_eq!(
        (e.pitch_deg, e.roll_deg),
        (0.0, 0.0),
        "no tilt is written for a flat rest"
    );
    assert!(
        sim.world().validate().is_ok(),
        "{:?}",
        sim.world().validate()
    );
    // And it stays there, bit for bit, while nothing touches it.
    let text = format!("{:?}", sim.rigid_body(cube));
    sim.step(120);
    assert_eq!(
        format!("{:?}", sim.rigid_body(cube)),
        text,
        "a sleeping cube moved"
    );
}

#[test]
fn a_pushed_cube_slides_and_stops() {
    // 4 m/s on flat ground: Coulomb friction 0.5 (the mean of the cube's 0.5 and the
    // terrain's 0.5) would stop it in v^2 / (2 * 0.5 * g) = 1.63 m. Stated: it travels
    // between 1.0 m and 2.5 m, and sleeps within five seconds.
    let mut world = flat_world(GROUND);
    let pushed = cube(&mut world, 5.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    assert!(sim.rigid_body(pushed).unwrap().sleeping, "at rest first");
    sim.set_body_velocity(pushed, [4.0, 0.0, 0.0], [0.0; 3])
        .unwrap();
    assert!(!sim.rigid_body(pushed).unwrap().sleeping);
    let (mut slept_at, mut farthest): (Option<u64>, f64) = (None, 0.0);
    for tick in 1..=300u64 {
        sim.step(1);
        farthest = farthest.max(base(&sim, pushed)[0]);
        if sim.rigid_body(pushed).unwrap().sleeping {
            slept_at = Some(tick);
            break;
        }
    }
    let slept_at = slept_at.expect("the pushed cube comes to rest within 300 ticks");
    let travelled = base(&sim, pushed)[0];
    assert!(
        travelled <= farthest && farthest - travelled < 0.01,
        "it does not roll back: farthest {farthest}, at rest {travelled}"
    );
    assert!(
        (1.0..=2.5).contains(&travelled),
        "the cube travelled {travelled} m; Coulomb friction says about 1.63 m"
    );
    assert!(slept_at >= 12, "asleep at tick {slept_at}: it slides first");
    let v = sim.rigid_body(pushed).unwrap().velocity_mps;
    assert!(v.iter().all(|c| c.abs() < 0.1), "{v:?}");
    // The cube's own friction matters: ice (0.02) lets it travel about twice as far.
    let mut ice = flat_world(GROUND);
    let slick_cube = cube(&mut ice, 5.0, 0.0);
    ice.entity_mut(slick_cube)
        .unwrap()
        .body_mut()
        .unwrap()
        .friction = Some(0.02);
    let mut sim = Sim::new(ice).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    sim.set_body_velocity(slick_cube, [4.0, 0.0, 0.0], [0.0; 3])
        .unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    let slick = base(&sim, slick_cube)[0];
    // The grip between two surfaces is the mean of their frictions (0.26 against 0.5): about
    // twice as far.
    assert!(
        slick > 2.5,
        "on its own ice the cube travelled {slick} m; with friction 0.5 it did {travelled} m"
    );
}

#[test]
fn the_pose_of_a_tilted_scaled_body_is_written_back_as_angles() {
    // A crate of 2 x 1 x 0.6 m, scaled 2 on y, tipped 30 degrees forward and yawed 90
    // degrees: it falls onto an edge and comes to rest lying, and what is written is three
    // angles in their ranges and a finite position the document accepts.
    let mut world = flat_world(GROUND);
    let crate_id = body_box(
        &mut world,
        "Crate",
        [2.0, 1.0, 0.6],
        [4.0, GROUND + 0.5, 0.0],
        [90.0, 30.0, 0.0],
        Body::of_mass(30.0),
    );
    world.entity_mut(crate_id).unwrap().scale = Scale::per_axis(1.0, 2.0, 1.0);
    let mut sim = Sim::new(world).unwrap();
    let before = sim.state_hash();
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.rigid_body(crate_id).unwrap().sleeping);
    let e = sim.world().entity(crate_id).unwrap();
    assert!(e.position.iter().all(|v| v.is_finite()), "{:?}", e.position);
    assert!((e.rotation_y_deg, e.pitch_deg, e.roll_deg) != (90.0, 30.0, 0.0));
    assert!((0.0..360.0).contains(&e.rotation_y_deg));
    assert!((-90.0..=90.0).contains(&e.pitch_deg));
    assert!((-180.0..=180.0).contains(&e.roll_deg));
    assert_ne!(sim.state_hash(), before);
    sim.world()
        .validate()
        .expect("the running world is a valid document");
    // The stopped world is a document: it reads back from its own text.
    let rest = e.position;
    let stopped = sim.into_world();
    let text = stopped.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, stopped);
    let mut again = Sim::new(back).unwrap();
    again.step(300);
    assert!(
        again.rigid_body(crate_id).unwrap().sleeping,
        "a body that was at rest lies still again"
    );
    assert!(
        again
            .world()
            .entity(crate_id)
            .unwrap()
            .position
            .iter()
            .zip(rest)
            .all(|(a, b)| close(*a, b, 0.01)),
        "it does not move from where it rested"
    );
}

#[test]
fn a_velocity_an_impulse_and_a_teleport_act_between_ticks() {
    let mut world = flat_world(GROUND);
    let cube = cube(&mut world, 4.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    let before = sim.state_hash();
    // What is beyond a body is refused by name, and changes nothing.
    let e = sim
        .set_body_velocity(cube, [1.0e300, 0.0, 0.0], [0.0; 3])
        .unwrap_err()
        .to_string();
    assert!(e.contains("linear velocity") && e.contains("400"), "{e}");
    let e = sim
        .impulse_body(cube, [0.0; 3], [0.0; 3], None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("does nothing"), "{e}");
    let e = sim
        .impulse_body(cube, [4001.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("linear velocity"), "{e}");
    let e = sim
        .teleport_body(cube, Some([f64::NAN, 0.0, 0.0]), None)
        .unwrap_err()
        .to_string();
    assert!(e.contains("position"), "{e}");
    let e = sim
        .teleport_body(
            cube,
            None,
            Some(gamecraft_math::Orientation {
                yaw_deg: 0.0,
                pitch_deg: f64::NAN,
                roll_deg: 0.0,
            }),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("pitch"), "{e}");
    assert_eq!(
        sim.state_hash(),
        before,
        "a refused change changed the state"
    );
    assert_eq!(
        sim.set_body_velocity(EntityId(99), [0.0; 3], [0.0; 3]),
        Err(gamecraft_sim::SimError::NoBody(EntityId(99)))
    );
    // A velocity: the entity's pose is still the old one until the next tick, the state
    // (the velocity) is new, and from the next tick it moves.
    let resting = sim.world().entity(cube).unwrap().position;
    sim.set_body_velocity(cube, [2.0, 0.0, 0.0], [0.0, 90.0, 0.0])
        .unwrap();
    let body = sim.rigid_body(cube).unwrap();
    assert_eq!(body.velocity_mps, [2.0, 0.0, 0.0]);
    assert!((body.angular_velocity_dps[1] - 90.0).abs() < 1e-9);
    assert_eq!(
        body.position, resting,
        "the entity's pose is the one it had"
    );
    assert!(!body.sleeping);
    assert_ne!(sim.state_hash(), before);
    sim.step(1);
    assert!(base(&sim, cube)[0] > 0.02);
    // An impulse of 4 N·s on 4 kg is 1 m/s more.
    sim.impulse_body(cube, [4.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    // The push was 1 m/s; friction took a little off in the tick before.
    let v = sim.rigid_body(cube).unwrap().velocity_mps;
    assert!((2.9..=3.0).contains(&v[0]), "{v:?}");
    // A teleport writes the entity's pose at once. The cube stops spinning first, so that
    // its yaw stays where the teleport put it.
    sim.set_body_velocity(cube, [0.0; 3], [0.0; 3]).unwrap();
    let x = base(&sim, cube)[0];
    sim.teleport_body(
        cube,
        Some([x, GROUND + 5.0, 3.0]),
        Some(gamecraft_math::Orientation::yaw(45.0)),
    )
    .unwrap();
    assert_eq!(base(&sim, cube), [x, GROUND + 5.0, 3.0]);
    assert_eq!(sim.world().entity(cube).unwrap().rotation_y_deg, 45.0);
    // The angles left out stay.
    sim.teleport_body(cube, Some([x, GROUND + 5.0, 3.0]), None)
        .unwrap();
    assert_eq!(sim.world().entity(cube).unwrap().rotation_y_deg, 45.0);
    // Read back from the physics after a tick, the yaw is 45 degrees to within rounding.
    sim.step(1);
    let yaw = sim.world().entity(cube).unwrap().rotation_y_deg;
    assert!((yaw - 45.0).abs() < 1e-9, "{yaw}");
}

#[test]
fn while_a_body_exists_the_terrain_and_the_solids_are_its_colliders() {
    let mut world = noise_world(7, 6.0, 40.0);
    let ground = world.build_ground().unwrap().unwrap().field;
    let heights = |x: f64, z: f64| ground.height_at(x, z).unwrap();
    // A wall, a low table and a solid model with bounds; a plant and a non-solid shape.
    let wall = common::add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 0.5],
        [0.0, heights(0.0, -5.0), -5.0],
        0.0,
        true,
    );
    let table = common::add_shape(
        &mut world,
        ShapeKind::Box,
        [3.0, 0.5, 3.0],
        [8.0, heights(8.0, 8.0), 8.0],
        30.0,
        true,
    );
    let model = world
        .add_entity(EntityDraft {
            name: "Barn".into(),
            position: [-20.0, heights(-20.0, 20.0), 20.0],
            components: vec![
                Component::Model(Model {
                    solid: true,
                    ..Model::of("models/barn.glb")
                }),
                Component::Tags(gamecraft_world::Tags {
                    tags: vec!["building".into()],
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.set_model_bounds(BTreeMap::from([(
        "models/barn.glb".to_string(),
        ModelBounds {
            min: [-4.0, 0.0, -6.0],
            max: [4.0, 5.0, 6.0],
        },
    )]));
    let loose = common::add_shape(
        &mut world,
        ShapeKind::Sphere,
        [1.0; 3],
        [40.0, 0.0, 40.0],
        0.0,
        false,
    );
    let cube = cube(&mut world, 1.0, 3.0);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.physics().has_terrain());
    let fixed: Vec<EntityId> = sim.physics().fixed_ids().collect();
    assert_eq!(fixed, [wall, table, model], "the solids, in id order");
    // The library's ground is the engine's, on this terrain too, cell by cell.
    let [x0, z0] = ground.min();
    let top = f64::from(ground.height_range().1) + 10.0;
    let mut worst = 0.0f64;
    for row in 0..ground.rows() - 1 {
        for col in 0..ground.cols() - 1 {
            for (fu, fv) in [(0.5, 0.5), (0.8, 0.2), (0.2, 0.8)] {
                let x = x0 + (col as f64 + fu) * ground.cell_m();
                let z = z0 + (row as f64 + fv) * ground.cell_m();
                let hit = sim
                    .physics()
                    .ray_against_terrain([x, top, z], [0.0, -1.0, 0.0], 1000.0)
                    .unwrap();
                worst = worst.max((top - hit - heights(x, z)).abs());
            }
        }
    }
    assert!(
        worst <= 1.0e-6,
        "the library's ground is {worst} m from the engine's"
    );
    // The cube falls until the terrain stops it: never through it (its base is not below
    // the ground under it by more than the solver's tolerance), and not hanging above it.
    // It may go on sliding down the slope.
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(
        !sim.problems().iter().any(|p| p.contains("left the world")),
        "{:?}",
        sim.problems()
    );
    let b = base(&sim, cube);
    let above = b[1] - heights(b[0], b[2]);
    assert!(
        (-0.02..=0.6).contains(&above),
        "the cube rests at {b:?}; the ground under it is {}",
        heights(b[0], b[2])
    );
    // A shape that is not solid (the loose sphere) has no collider; a body's own shape is
    // not a fixed one.
    assert!(!fixed.contains(&loose) && !fixed.contains(&cube));
}

/// A world with two cubes and a wall for the take-over tests.
fn pair() -> (Sim, Sim, EntityId, EntityId) {
    let mut world = flat_world(GROUND);
    let a = body_box(
        &mut world,
        "A",
        [1.0; 3],
        [0.0, GROUND + 6.0, 0.0],
        [0.0; 3],
        Body::of_mass(2.0),
    );
    let b = body_box(
        &mut world,
        "B",
        [0.5; 3],
        [5.0, GROUND + 4.0, 5.0],
        [20.0, 10.0, 0.0],
        Body::default(),
    );
    common::add_shape(
        &mut world,
        ShapeKind::Box,
        [3.0, 1.0, 3.0],
        [-6.0, GROUND, -6.0],
        0.0,
        true,
    );
    let listed = Sim::new(world.clone()).unwrap();
    let whole = Sim::new(world).unwrap();
    (listed, whole, a, b)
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
    let bodies = |sim: &Sim| sim.rigid_bodies().collect::<Vec<_>>();
    assert_eq!(bodies(listed), bodies(whole), "{what}: the bodies");
    assert_eq!(listed.problems(), whole.problems(), "{what}: the problems");
    let fixed = |sim: &Sim| sim.physics().fixed_ids().collect::<Vec<_>>();
    assert_eq!(fixed(listed), fixed(whole), "{what}: the fixed colliders");
    assert_eq!(
        listed.physics().has_terrain(),
        whole.physics().has_terrain(),
        "{what}: the terrain"
    );
}

/// Both take `next` over (the one as the change it is, the other whole), agree, run `just_after`
/// on the one that took the change over as what it touched, and still agree after the same
/// ticks: the physics sees the same operations in the same order.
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

/// [`both_with`] without a look in between.
fn both(listed: &mut Sim, whole: &mut Sim, change: impl FnOnce(&mut World), what: &str) {
    both_with(listed, whole, change, what, |_| ());
}

/// After 30 ticks from rest a body falls at g * 30 * DT, metres per second.
const AFTER_30_TICKS_MPS: f64 = GRAVITY_MPS2 * 30.0 * DT;

#[test]
fn a_change_to_a_body_starts_it_again_at_rest_and_the_others_fly_on() {
    let (mut listed, mut whole, a, b) = pair();
    agree(&listed, &whole, "the start");
    // Both fall for a while.
    for sim in [&mut listed, &mut whole] {
        sim.step(20);
    }
    agree(&listed, &whole, "tick 20");
    let flying = listed.rigid_body(b).unwrap();
    assert!(flying.velocity_mps[1] < -2.0, "{flying:?}");
    // A wall moved: neither body is touched, and both go on flying, velocity and all.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(EntityId(3)).unwrap().position[0] += 1.0;
        },
        "a wall moved",
        |sim| {
            let gone_on = sim.rigid_body(b).unwrap();
            assert_eq!(
                gone_on.velocity_mps, flying.velocity_mps,
                "B goes on flying"
            );
            assert_eq!(gone_on.position, flying.position);
            assert!(!gone_on.sleeping);
        },
    );
    // A body's entity edited by hand (its name): it starts again at rest where the world
    // puts it (it has fallen 30 ticks from rest when the steps are done); B flies on.
    let b_before = listed.rigid_body(b).unwrap();
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(a).unwrap().name = "Anna".into();
        },
        "a body renamed",
        |sim| {
            let again = sim.rigid_body(a).unwrap();
            assert_eq!(again.velocity_mps, [0.0; 3], "A starts again at rest");
            assert!(!again.sleeping);
            assert_eq!(
                sim.rigid_body(b).unwrap().velocity_mps,
                b_before.velocity_mps
            );
        },
    );
    let fallen = listed.rigid_body(a).unwrap().velocity_mps[1];
    assert!((fallen + AFTER_30_TICKS_MPS).abs() < 1e-9, "{fallen}");
    // Moved by hand: from there, at rest.
    let y = listed.world().entity(a).unwrap().position[1];
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(a).unwrap().position = [2.0, y, 2.0];
        },
        "a body moved by hand",
        |sim| {
            assert_eq!(base(sim, a), [2.0, y, 2.0]);
            assert_eq!(sim.rigid_body(a).unwrap().velocity_mps, [0.0; 3]);
        },
    );
    // The component taken off: it is no longer a body, and the physics forgot it.
    let y = base(&listed, a)[1];
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(a).unwrap().remove_component("body");
        },
        "a body removed",
        |sim| {
            assert!(sim.rigid_body(a).is_none());
            assert_eq!(sim.rigid_bodies().count(), 1);
            assert!(sim.physics().kind(a) != Some(gamecraft_sim::Kind::Dynamic));
            // Its box is solid, so from now on it is a fixed collider where it was left.
            assert!(
                sim.physics()
                    .kind(a)
                    .is_some_and(|k| k == gamecraft_sim::Kind::Fixed)
            );
            assert!(sim.physics().fixed_ids().any(|id| id == a));
            assert_eq!(base(sim, a), [2.0, y, 2.0]);
        },
    );
    // Given back: it falls from where it stands, at rest.
    let y = base(&listed, a)[1];
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(a)
                .unwrap()
                .set_component(Component::Body(Body::of_mass(2.0)));
        },
        "a body given back",
        |sim| {
            let back = sim.rigid_body(a).unwrap();
            assert_eq!(
                (back.position, back.velocity_mps),
                ([2.0, y, 2.0], [0.0; 3])
            );
            assert!(!sim.physics().fixed_ids().any(|id| id == a));
        },
    );
    // A solid added while bodies fly: a fixed collider from then on, in both.
    both(
        &mut listed,
        &mut whole,
        |w| {
            common::add_shape(
                w,
                ShapeKind::Cylinder,
                [1.0, 2.0, 1.0],
                [10.0, GROUND, 10.0],
                0.0,
                true,
            );
        },
        "a solid added",
    );
    assert_eq!(listed.physics().fixed_ids().count(), 2);
    // A solid that becomes a body while others fly: its fixed collider makes way for the
    // body (the body is made, not lost with the collider), where it is.
    let wall_top = base(&listed, EntityId(3))[1];
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(EntityId(3))
                .unwrap()
                .set_component(Component::Body(Body::of_mass(100.0)));
        },
        "a solid made a body",
        |sim| {
            assert_eq!(sim.rigid_bodies().count(), 3, "{:?}", sim.problems());
            assert_eq!(
                sim.physics().kind(EntityId(3)),
                Some(gamecraft_sim::Kind::Dynamic)
            );
            assert!(!sim.physics().fixed_ids().any(|id| id == EntityId(3)));
            assert_eq!(base(sim, EntityId(3))[1], wall_top);
        },
    );
    // A body made a solid again: the other way round.
    both_with(
        &mut listed,
        &mut whole,
        |w| {
            w.entity_mut(EntityId(3)).unwrap().remove_component("body");
        },
        "a body made a solid",
        |sim| {
            assert_eq!(sim.rigid_bodies().count(), 2);
            assert_eq!(
                sim.physics().kind(EntityId(3)),
                Some(gamecraft_sim::Kind::Fixed)
            );
        },
    );
    // The last body gone: nothing steps, the fixed colliders are not kept any more.
    for sim in [&mut listed, &mut whole] {
        let mut next = sim.world().clone();
        for id in [a, b] {
            next.entity_mut(id).unwrap().remove_component("body");
        }
        sim.replace_world(next).unwrap();
        assert!(!sim.physics().has_dynamic());
        assert!(!sim.physics().has_terrain());
        assert_eq!(sim.physics().fixed_ids().count(), 0);
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
    agree(&listed, &whole, "no bodies left");
}

#[test]
fn a_whole_take_over_keeps_a_body_whose_entity_and_asset_are_the_same() {
    let (mut listed, mut whole, a, b) = pair();
    for sim in [&mut listed, &mut whole] {
        sim.step(15);
    }
    let before = whole.rigid_body(b).unwrap();
    // The same world taken over whole: a prefab edit would; nothing of the bodies changed,
    // so both go on flying.
    let same = whole.world().clone();
    whole.replace_world_whole(same).unwrap();
    assert_eq!(whole.rigid_body(b).unwrap(), before);
    assert_eq!(whole.rigid_body(a).unwrap(), listed.rigid_body(a).unwrap());
    assert!(whole.physics().has_terrain());
    // The ground changed under them (another height field): the terrain collider is made
    // again, the bodies go on.
    let mut lower = whole.world().clone();
    lower.terrain.as_mut().unwrap().source = TerrainSource::Flat { height_m: 7.0 };
    whole.replace_world_whole(lower).unwrap();
    assert!(whole.physics().has_terrain());
    assert_eq!(
        whole.rigid_body(b).unwrap().velocity_mps,
        before.velocity_mps
    );
}

#[test]
fn a_model_becomes_a_body_once_its_asset_is_measured() {
    let mut world = flat_world(GROUND);
    let barn = world
        .add_entity(EntityDraft {
            name: "Barn".into(),
            position: [0.0, GROUND + 5.0, 0.0],
            components: vec![
                Component::Model(Model {
                    solid: true,
                    ..Model::of("models/barn.glb")
                }),
                Component::Body(Body::of_mass(1000.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    assert!(!sim.physics().has_dynamic());
    assert!(sim.rigid_body(barn).is_none());
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    let why = sim.problems().first().unwrap();
    assert!(
        why.contains("models/barn.glb") && why.contains("bounding box"),
        "{why}"
    );
    // A world command in between that does not touch the barn does not say it again.
    let mut next = sim.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [30.0, GROUND, 30.0],
        0.0,
        false,
    );
    sim.replace_world(next).unwrap();
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    // The host measured the asset: the model is a body from now on, its box standing on the
    // entity's base.
    let mut measured = sim.world().clone();
    measured.set_model_bounds(BTreeMap::from([(
        "models/barn.glb".to_string(),
        ModelBounds {
            min: [-2.0, 0.0, -3.0],
            max: [2.0, 4.0, 3.0],
        },
    )]));
    sim.replace_world(measured).unwrap();
    assert!(sim.rigid_body(barn).is_some());
    assert_eq!(base(&sim, barn), [0.0, GROUND + 5.0, 0.0]);
    // It falls 5 m onto the ground and rests with its base there.
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.rigid_body(barn).unwrap().sleeping);
    assert!(close(base(&sim, barn)[1], GROUND, 0.02));
    // Scaled: its collider grows with the entity, and it starts again at rest where it is.
    let rest = base(&sim, barn);
    let mut scaled = sim.world().clone();
    scaled.entity_mut(barn).unwrap().scale = Scale::uniform(2.0);
    sim.replace_world(scaled).unwrap();
    let body = sim.rigid_body(barn).unwrap();
    assert_eq!((body.position, body.velocity_mps), (rest, [0.0; 3]));
    // With a box twice the size it rests on the ground as before: the box stands on the base.
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.rigid_body(barn).unwrap().sleeping);
    assert!(close(base(&sim, barn)[1], GROUND, 0.02));
}

#[test]
fn a_character_stops_at_a_heavy_body_without_waking_it() {
    let mut world = flat_world(GROUND);
    let hero = add_character(&mut world, [-2.0, GROUND, 0.0]);
    let cube = cube(&mut world, 2000.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(300);
    assert!(sim.rigid_body(cube).unwrap().sleeping);
    let rest = base(&sim, cube);
    // The character walks east into a crate too heavy to push.
    sim.set_input(hero, walk(270.0)).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    assert!(
        close(pos(&sim, hero)[0], -0.8, 0.01),
        "{:?}",
        pos(&sim, hero)
    );
    assert_eq!(base(&sim, cube), rest);
    assert!(sim.rigid_body(cube).unwrap().sleeping);
    assert_eq!(sim.rigid_bodies().count(), 1);
    // The hash covers the body and the character each.
    let hash = sim.state_hash();
    sim.impulse_body(cube, [2.0, 0.0, 0.0], [0.0; 3], None)
        .unwrap();
    assert_ne!(sim.state_hash(), hash);
}

/// A character at (0, 0, 6) that collides with the default layer only, in a flat world with
/// the layer `ghost`.
fn picky_walker_world() -> (World, EntityId) {
    let mut world = flat_world(GROUND);
    world.physics = Some(Layers::of(&["ghost"]));
    let walker = add_character(&mut world, [0.0, GROUND, 6.0]);
    world
        .entity_mut(walker)
        .unwrap()
        .components
        .push(Component::Collision(Collision {
            layer: None,
            collides_with: Some(vec!["default".to_string()]),
        }));
    (world, walker)
}

/// The walker of a [`picky_walker_world`] after walking north for ten seconds into the
/// `obstacle` it adds: where it is on z.
fn walked_into(obstacle: impl FnOnce(&mut World) -> EntityId) -> f64 {
    let (mut world, walker) = picky_walker_world();
    obstacle(&mut world);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.set_input(walker, walk(0.0)).unwrap();
    sim.step(600);
    pos(&sim, walker)[2]
}

/// What a character's collisions pass over is one rule for its walk and for a host that asks
/// on the character's behalf (`gamecraft_sim::collisions_pass_over`: the ground under its
/// feet, a held weapon's ray): a fixed solid shape is met; a shape that is not solid, a
/// `nav_link`, another character and the character itself are passed over; a body is met
/// unless the collision layers keep them apart, and the walk then goes through it.
#[test]
fn what_a_character_s_collisions_pass_over_is_one_rule() {
    use gamecraft_world::layers::LayerTable;
    use gamecraft_world::{LinkKind, NavLink, ShapeKind};
    let (mut world, hero) = picky_walker_world();
    let wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [0.0, GROUND, 0.0],
        0.0,
        true,
    );
    let pane = add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [10.0, GROUND, 0.0],
        0.0,
        false,
    );
    let ghost_wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 3.0, 1.0],
        [20.0, GROUND, 0.0],
        0.0,
        true,
    );
    world
        .entity_mut(ghost_wall)
        .unwrap()
        .components
        .push(Component::Collision(Collision::on("ghost")));
    let link = world
        .add_entity(EntityDraft {
            name: "Link".into(),
            position: [30.0, GROUND, 0.0],
            components: vec![Component::NavLink(NavLink::between(
                LinkKind::Ladder,
                [0.0, 0.0, 0.0],
                [0.0, 2.0, 0.0],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let other = add_character(&mut world, [0.0, GROUND, 4.0]);
    let cube = cube_at(&mut world, "Crate", [40.0, GROUND, 0.0], None);
    let ghost_cube = cube_at(&mut world, "Ghost cube", [50.0, GROUND, 0.0], Some("ghost"));
    let plain = add_character(&mut world, [60.0, GROUND, 6.0]);

    let layers = LayerTable::of(&world);
    let over = |id| collisions_pass_over(&world, &layers, hero, id);
    assert!(!over(wall), "a fixed solid shape is met");
    assert!(over(pane), "a shape that is not solid is passed over");
    assert!(!over(ghost_wall), "a fixed solid is met whatever its layer");
    assert!(over(link), "a nav link is passed over");
    assert!(over(other), "another character is passed over");
    assert!(over(hero), "the character itself is passed over");
    assert!(!over(cube), "a body on a layer they share is met");
    assert!(
        over(ghost_cube),
        "a body the layers keep apart is passed over"
    );
    assert!(
        over(EntityId(9999)),
        "what is not in the world is passed over"
    );
    assert!(collisions_pass_over(&world, &layers, EntityId(9999), wall));
    // A character without a `collision` component is on every layer: it meets the ghost cube.
    assert!(!collisions_pass_over(&world, &layers, plain, ghost_cube));

    // The walk agrees: it stops at the wall and at the crate (a metre box: half a metre and
    // the character's radius away), and goes through the ghost cube, as the rule says.
    let stops_at = 0.8;
    for (what, z) in [
        (
            "the wall",
            walked_into(|world| {
                add_shape(
                    world,
                    ShapeKind::Box,
                    [4.0, 3.0, 1.0],
                    [0.0, GROUND, 0.0],
                    0.0,
                    true,
                )
            }),
        ),
        (
            "the crate",
            walked_into(|world| cube_at(world, "Crate", [0.0, GROUND, 0.0], None)),
        ),
    ] {
        assert!(
            (z - stops_at).abs() < 0.05,
            "{what}: the walker is at z = {z}, expected about {stops_at}"
        );
    }
    let z = walked_into(|world| cube_at(world, "Ghost cube", [0.0, GROUND, 0.0], Some("ghost")));
    println!("through the ghost cube: the walker is at z = {z}");
    assert!(
        (z + 10.0).abs() < 0.3,
        "through the ghost cube: the walker is at z = {z}"
    );
}

/// A cube of 1 m with a body too heavy to push, its base at `position`, on the layer `layer`
/// (the default layer without one).
fn cube_at(world: &mut World, name: &str, position: [f64; 3], layer: Option<&str>) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: [1.0; 3],
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(2000.0)),
    ];
    if let Some(layer) = layer {
        components.push(Component::Collision(Collision::on(layer)));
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

#[test]
fn a_capped_world_says_so_once_and_steps_the_bodies_it_has() {
    // A world over the physics' cap of bodies: every solid beyond it is left out with one
    // sentence, and the bodies that are there still step.
    let mut world = flat_world(GROUND);
    let mut last = EntityId(0);
    for n in 0..gamecraft_sim::physics::MAX_BODIES + 5 {
        let x = (n % 200) as f64 * 2.0;
        let z = (n / 200) as f64 * 2.0;
        last = common::add_shape(
            &mut world,
            ShapeKind::Box,
            [0.5; 3],
            [x, GROUND - 50.0, z],
            0.0,
            true,
        );
    }
    let cube = cube(&mut world, 1.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.rigid_body(cube).is_some(), "the body comes first");
    assert!(sim.physics().has_dynamic());
    assert!(sim.physics().fixed_ids().count() < gamecraft_sim::physics::MAX_BODIES);
    let said = sim
        .problems()
        .iter()
        .filter(|p| p.contains(&gamecraft_sim::physics::MAX_BODIES.to_string()))
        .count();
    assert_eq!(said, 1, "{:?}", sim.problems());
    // The fixed colliders stop where the cap is: the last solid is not among them.
    assert!(!sim.physics().fixed_ids().any(|id| id == last));
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(
        sim.rigid_body(cube).unwrap().sleeping,
        "{:?}",
        sim.problems()
    );
}

/// The edge of a world: a body whose pose is further from the origin than this is taken out.
const EDGE_M: f64 = gamecraft_world::limits::MAX_COORDINATE_M;

/// Puts the body `id` just inside the edge of the world along x, at the height it has.
fn to_the_edge(sim: &mut Sim, id: EntityId) {
    let here = pos(sim, id);
    sim.teleport_body(id, Some([EDGE_M - 0.5, here[1], 0.0]), None)
        .unwrap();
}

/// Makes the body `id` leave the world in the next tick: just inside the edge of it, and
/// flying out at the most a body is given (400 m/s is 6.7 m in a tick).
fn out_of_the_world(sim: &mut Sim, id: EntityId) {
    to_the_edge(sim, id);
    sim.set_body_velocity(id, [400.0, 0.0, 0.0], [0.0; 3])
        .unwrap();
}

#[test]
fn a_lost_body_is_a_fixed_collider_from_that_tick_on_whatever_take_over_follows() {
    // A slab with a body and, above it, a cube with a body: both fall. The slab is sent out
    // of the world: it is taken out for good, and its entity stays where it was last put, in
    // the air. Without the component the slab is what it is: a solid shape, so a fixed
    // collider there from that tick on, and the cube lands on it.
    //
    // From there the same change, taken over as what it touched and whole, must leave the
    // same state. Before the fix only the whole take-over gave the slab its collider: the
    // cube fell through it in one simulation and landed on it in the other, and the hashes
    // split.
    fn scene() -> (Sim, EntityId, EntityId, EntityId) {
        let mut world = flat_world(GROUND);
        let slab = body_box(
            &mut world,
            "Slab",
            [4.0, 1.0, 4.0],
            [0.0, GROUND + 6.0, 0.0],
            [0.0; 3],
            Body::of_mass(10.0),
        );
        let cube = body_box(
            &mut world,
            "Cube",
            [1.0; 3],
            [0.0, GROUND + 10.0, 0.0],
            [0.0; 3],
            Body::of_mass(1.0),
        );
        let wall = common::add_shape(
            &mut world,
            ShapeKind::Box,
            [3.0, 1.0, 3.0],
            [-6.0, GROUND, -6.0],
            0.0,
            true,
        );
        let mut sim = Sim::new(world).unwrap();
        sim.step(5);
        (sim, slab, cube, wall)
    }
    let (mut listed, slab, cube, wall) = scene();
    let (mut whole, _, _, _) = scene();
    agree(&listed, &whole, "tick 5");
    let mut after_the_loss = Vec::new();
    for sim in [&mut listed, &mut whole] {
        // Both just inside the edge of the world, the slab under the cube; the slab flies out.
        out_of_the_world(sim, slab);
        to_the_edge(sim, cube);
        sim.step(1);
        assert!(sim.rigid_body(slab).is_none(), "the slab left the world");
        assert!(sim.world().entity(slab).unwrap().body().is_none());
        assert!(sim.rigid_body(cube).is_some(), "the cube stays");
        assert!(
            sim.problems().iter().any(|p| p.contains("taken out")),
            "{:?}",
            sim.problems()
        );
        after_the_loss.push(sim.physics().kind(slab));
    }
    let left_at = listed.world().entity(slab).unwrap().position;
    assert!(left_at[1] > GROUND + 5.0, "in the air: {left_at:?}");
    // The same change: the wall moves.
    let mut next = listed.world().clone();
    next.entity_mut(wall).unwrap().position[0] += 1.0;
    listed.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    agree(&listed, &whole, "a wall moved after the loss");
    listed.step(300);
    whole.step(300);
    agree(&listed, &whole, "300 ticks after the change");
    for sim in [&listed, &whole] {
        assert!(
            sim.rigid_body(cube).unwrap().sleeping,
            "the cube came to rest"
        );
        let b = base(sim, cube);
        assert!(
            (b[1] - left_at[1] - 1.0).abs() < 0.02,
            "the cube rests on the slab (its top is 1 m above its base, at {}): it is at {b:?}",
            left_at[1]
        );
    }
    // The slab had its fixed collider from the tick it was lost in, in both.
    assert_eq!(after_the_loss, [Some(gamecraft_sim::Kind::Fixed); 2]);
}

/// A box of 1 m with a body whose shape is no solid: once the body is lost, nothing of the
/// entity collides, so it takes none of the room it had in the physics.
fn loose_cube(world: &mut World, name: &str, position: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    solid: false,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The bodies added to a full world: more than the problem list keeps, so some sentences
/// are counted and not kept.
const LATE_BODIES: usize = gamecraft_sim::MAX_PROBLEMS + 5;

#[test]
fn a_body_that_could_not_be_built_is_tried_again_at_every_take_over() {
    // A world at the physics' cap: two bodies are built, the terrain and the solids fill
    // the world (eight solids are left out, the first said once), and the bodies added while
    // it is full cannot be built. The rule: a body that could not be built is tried again at
    // every take-over, as what the change touched or whole, and what fails again as before
    // is not said twice. Before the fix a listed take-over forgot a body it could not build,
    // so only a whole one tried again, and said the dropped ones again.
    let mut world = flat_world(GROUND);
    let first = loose_cube(&mut world, "First", [0.0, GROUND, 0.0]);
    // A second body: with it the fixed colliders stay while the first one is gone.
    let second = loose_cube(&mut world, "Second", [5.0, GROUND, 5.0]);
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
    let make = || {
        let mut sim = Sim::new(world.clone()).unwrap();
        assert!(sim.rigid_body(first).is_some(), "the bodies come first");
        assert!(sim.rigid_body(second).is_some());
        assert!(!sim.physics().has_room(), "the world is full");
        // Bodies added while the world is full: none can be built, each said once.
        let mut next = sim.world().clone();
        let mut late = Vec::new();
        for n in 0..LATE_BODIES {
            late.push(body_box(
                &mut next,
                "Late",
                [1.0; 3],
                [
                    50.0 + (n % 16) as f64 * 2.0,
                    GROUND,
                    50.0 + (n / 16) as f64 * 2.0,
                ],
                [0.0; 3],
                Body::of_mass(1.0),
            ));
        }
        sim.replace_world(next).unwrap();
        (sim, late)
    };
    let (mut listed, late) = make();
    let (mut whole, _) = make();
    agree(&listed, &whole, "the world is full");
    let said = |sim: &Sim| (sim.problems().len(), sim.problems_dropped());
    // One sentence for the solids (the first left out was said at the start; the seven
    // others wait unsaid) and 105 for the bodies: six more than the list keeps, and counted.
    let full = (
        gamecraft_sim::MAX_PROBLEMS,
        (1 + LATE_BODIES - gamecraft_sim::MAX_PROBLEMS) as u64,
    );
    assert_eq!(said(&listed), full, "{:?}", listed.problems());
    for sim in [&listed, &whole] {
        assert!(late.iter().all(|id| sim.rigid_body(*id).is_none()));
    }
    // A change that touches none of them: nothing is built, and nothing is said again.
    let mut next = listed.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [30.0, GROUND, 30.0],
        0.0,
        false,
    );
    listed.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    agree(&listed, &whole, "a shape added while the world is full");
    assert_eq!(said(&listed), full, "as what it touched: not said twice");
    assert_eq!(said(&whole), full, "whole: not said twice");
    // Room is freed outside a take-over: the first body leaves the world in a tick. The
    // second one keeps the fixed colliders, and the sentence of the loss is counted: the
    // list is full.
    for sim in [&mut listed, &mut whole] {
        out_of_the_world(sim, first);
        sim.step(1);
        assert!(sim.rigid_body(first).is_none(), "the first body left");
        assert!(sim.rigid_body(second).is_some());
        assert!(sim.physics().has_terrain(), "the statics stay");
        assert!(sim.physics().has_room(), "{:?}", sim.problems());
    }
    let after_the_loss = (full.0, full.1 + 1);
    // The same change: the first of them in id order is built, in both; the others are
    // tried again and left out without a word.
    let mut next = listed.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [40.0, GROUND, 40.0],
        0.0,
        false,
    );
    listed.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    agree(&listed, &whole, "room was freed in a tick");
    for sim in [&listed, &whole] {
        assert!(
            sim.rigid_body(late[0]).is_some(),
            "the first in id order is built; {:?}",
            sim.problems()
        );
        assert!(late[1..].iter().all(|id| sim.rigid_body(*id).is_none()));
        assert!(!sim.physics().has_room(), "full again");
        assert_eq!(said(sim), after_the_loss, "nothing is said again");
    }
    listed.step(30);
    whole.step(30);
    agree(&listed, &whole, "30 ticks after");
}

/// A world over the physics' cap: `bodies` cubes and `solids` solids (the cap leaves the
/// rest without a collider), for the tests of what waits for room.
fn capped(bodies: usize, solids: usize) -> (World, Vec<EntityId>) {
    let mut world = flat_world(GROUND);
    let mut cubes = Vec::new();
    for n in 0..bodies {
        let x = -9.0 + 3.0 * n as f64;
        cubes.push(body_box(
            &mut world,
            "Cube",
            [1.0; 3],
            [x, GROUND, x],
            [0.0; 3],
            Body::of_mass(1.0),
        ));
    }
    for n in 0..solids {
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
    (world, cubes)
}

/// A world over the physics' cap with three bodies and a pile of solids.
fn over_the_cap() -> (World, Vec<EntityId>) {
    capped(3, gamecraft_sim::physics::MAX_BODIES + 5)
}

#[test]
fn a_change_in_a_world_over_the_cap_does_not_walk_the_waiting_solids() {
    // A change costs what it touched (AGENTS.md rule 18). In a world over the cap five
    // thousand solids wait for room: a change that touches one entity must not walk them.
    // (The first cut of the retry rule joined them into every change: twice their number
    // a time.) With room they are walked, once, until the room is gone; a whole take-over
    // walks every entity up to the first solid the full physics refuses.
    const WAITING: usize = 5_000;
    let (world, bodies) = capped(3, gamecraft_sim::physics::MAX_BODIES + WAITING - 7);
    let mut sim = Sim::new(world).unwrap();
    assert!(!sim.physics().has_room());
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    // A change that touches one entity, with nothing to gain: that one is looked at.
    let mut next = sim.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [30.0, GROUND, 30.0],
        0.0,
        false,
    );
    sim.replace_world(next).unwrap();
    let reads = sim.takeover_colliders();
    assert!(
        reads <= 2,
        "a change touched one entity and cost {reads} entity reads"
    );
    assert!(!sim.physics().has_room());
    // The same world whole: the walk runs to the first solid without room and the rest waits.
    let same = sim.world().clone();
    sim.replace_world_whole(same).unwrap();
    assert!(
        sim.takeover_colliders() >= WAITING,
        "{}",
        sim.takeover_colliders()
    );
    assert_eq!(sim.problems().len(), 1, "said once still");
    // Room again, by a change: two bodies removed give two solids their colliders, the
    // first in id order, and the walk stops at the third: the waiting list is walked once.
    let mut next = sim.world().clone();
    next.remove_entities(&bodies[1..]);
    sim.replace_world(next).unwrap();
    assert!(!sim.physics().has_room(), "full again");
    assert_eq!(sim.problems().len(), 2, "{:?}", sim.problems());
    let made: Vec<EntityId> = sim
        .physics()
        .fixed_ids()
        .filter(|id| id.0 >= gamecraft_sim::physics::MAX_BODIES as u64)
        .collect();
    assert_eq!(made.len(), 2, "{made:?}");
    let reads = sim.takeover_colliders();
    assert!(
        (WAITING..2 * WAITING).contains(&reads),
        "the waiting list is walked once: {reads}"
    );
    // And the next change, with nothing to gain again, costs what it touched.
    let mut next = sim.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [40.0, GROUND, 40.0],
        0.0,
        false,
    );
    sim.replace_world(next).unwrap();
    assert!(
        sim.takeover_colliders() <= 2,
        "{}",
        sim.takeover_colliders()
    );
}

#[test]
fn a_solid_refused_for_the_first_time_is_said_once_whatever_waited_before_it() {
    // Two loose shapes of low ids are made solid while the world is full: the first is
    // refused and said once, the second is left unsaid behind it, whatever waited before
    // (the waiting solids have higher ids, and the first of those was refused before). With
    // room for one, the first is made and the second is refused for the first time: said
    // once, and not again. (The flag of the next waiting entry was taken for its own, once.)
    let mut world = flat_world(GROUND);
    let mut loose = Vec::new();
    for x in [-30.0, -40.0] {
        loose.push(common::add_shape(
            &mut world,
            ShapeKind::Box,
            [1.0; 3],
            [x, GROUND, x],
            0.0,
            false,
        ));
    }
    let mut bodies = Vec::new();
    for n in 0..3 {
        let x = -9.0 + 3.0 * n as f64;
        bodies.push(body_box(
            &mut world,
            "Cube",
            [1.0; 3],
            [x, GROUND, x],
            [0.0; 3],
            Body::of_mass(1.0),
        ));
    }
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
    assert!(!sim.physics().has_room());
    assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
    let [first, second] = [loose[0], loose[1]];
    assert!(first < second);
    // Both made solid while the world is full: the first refused and said, the second not.
    let mut next = sim.world().clone();
    for id in loose {
        if let Some(shape) = next.entity_mut(id).unwrap().shape_mut() {
            shape.solid = true;
        }
    }
    sim.replace_world(next).unwrap();
    assert_eq!(sim.problems().len(), 2, "{:?}", sim.problems());
    assert!(
        sim.problems()[1].contains(&format!("entity {first}")),
        "{}",
        sim.problems()[1]
    );
    assert!(!sim.problems()[1].contains(&format!("entity {second}")));
    // Room for one (a body removed with its entity): the first is made, the second is
    // refused for the first time and said once.
    let mut next = sim.world().clone();
    next.remove_entities(&bodies[1..2]);
    sim.replace_world(next).unwrap();
    assert!(!sim.physics().has_room(), "full again");
    assert!(sim.physics().fixed_ids().any(|id| id == first));
    assert!(!sim.physics().fixed_ids().any(|id| id == second));
    assert_eq!(sim.problems().len(), 3, "{:?}", sim.problems());
    assert!(
        sim.problems()[2].contains(&format!("entity {second}")),
        "{}",
        sim.problems()[2]
    );
    // Not said again at the next change.
    let mut next = sim.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [40.0, GROUND, 40.0],
        0.0,
        false,
    );
    sim.replace_world(next).unwrap();
    assert_eq!(sim.problems().len(), 3, "{:?}", sim.problems());
}

#[test]
fn a_solid_left_out_for_want_of_room_is_tried_again_at_every_take_over() {
    // The solids beyond the cap wait, and the first of them is said once. Room that a change
    // frees (two bodies removed) goes to the first of them in id order, in the listed
    // take-over and in the whole one alike, and the next one is refused, said once. Before
    // the fix only the whole take-over tried again: the two paths left different fixed
    // colliders, and the whole one said the dropped sentences again at every change.
    let (world, bodies) = over_the_cap();
    let mut listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    let mut first = EntityId(0);
    for sim in [&listed, &whole] {
        assert!(!sim.physics().has_room(), "the world is full");
        let made = sim.physics().fixed_ids().count() as u64;
        first = EntityId(bodies.len() as u64 + made + 1);
        assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
        assert!(
            sim.problems()[0].contains(&format!("entity {first}")),
            "{}",
            sim.problems()[0]
        );
        assert!(!sim.physics().fixed_ids().any(|id| id == first));
    }
    // A change that touches none of them: nothing is made, nothing is said again.
    let mut next = listed.world().clone();
    common::add_shape(
        &mut next,
        ShapeKind::Sphere,
        [1.0; 3],
        [30.0, GROUND, 30.0],
        0.0,
        false,
    );
    listed.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    agree(&listed, &whole, "a shape added while the world is full");
    for sim in [&listed, &whole] {
        assert_eq!(sim.problems().len(), 1, "{:?}", sim.problems());
        assert_eq!(sim.problems_dropped(), 0);
    }
    // Room that the change frees: the first two waiting solids get their colliders, the
    // third is refused and said once.
    let mut next = listed.world().clone();
    next.remove_entities(&bodies[1..]);
    listed.replace_world(next.clone()).unwrap();
    whole.replace_world_whole(next).unwrap();
    agree(&listed, &whole, "two bodies removed from a full world");
    let second = EntityId(first.0 + 1);
    let third = EntityId(first.0 + 2);
    for sim in [&listed, &whole] {
        assert!(!sim.physics().has_room(), "full again");
        assert!(sim.physics().fixed_ids().any(|id| id == first));
        assert!(sim.physics().fixed_ids().any(|id| id == second));
        assert!(!sim.physics().fixed_ids().any(|id| id == third));
        assert_eq!(sim.problems().len(), 2, "{:?}", sim.problems());
        assert!(
            sim.problems()[1].contains(&format!("entity {third}")),
            "{}",
            sim.problems()[1]
        );
        assert_eq!(sim.problems_dropped(), 0);
    }
    listed.step(30);
    whole.step(30);
    agree(&listed, &whole, "30 ticks after");
}

// ---- What a body carries: the colliders of its model's attachments ----

/// A car 1 x 1 x 1 m (its base the origin, its collider the asset's bounding box) with a
/// `body` of `mass_kg` that grips (friction 1.0), and on its roof a rack: a 0.8 x 0.2 x 0.8 m
/// box from the roof up (its middle 1.1 m up), that weighs `rack_kg` when given. Turned by
/// the angles.
fn with_rack(world: &mut World, mass_kg: f64, rack_kg: Option<f64>, angles: [f64; 3]) -> EntityId {
    let id = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.02, 0.0],
            rotation_y_deg: angles[0],
            pitch_deg: angles[1],
            roll_deg: angles[2],
            components: vec![
                Component::Model(Model {
                    asset: "models/car.glb".into(),
                    scale: 1.0,
                    solid: true,
                    collider: gamecraft_world::ModelCollider::Box,
                    visible: true,
                    lod_distances_m: None,
                    draw_distance_m: None,
                    attachments: vec![gamecraft_world::Attachment {
                        mass_kg: rack_kg,
                        collider: Some(gamecraft_world::AttachmentCollider::at(
                            [0.8, 0.2, 0.8],
                            [0.0, 0.1, 0.0],
                        )),
                        ..gamecraft_world::Attachment::new("rack", "models/rack.glb")
                    }],
                    wears: Vec::new(),
                    emissive: None,
                }),
                Component::Body(Body {
                    mass_kg: Some(mass_kg),
                    friction: Some(1.0),
                    ..Body::default()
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
            gamecraft_world::Socket {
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

/// A ground that rises to the north at `slope_deg`, over 256 m.
fn rising(slope_deg: f64) -> World {
    let half = 128.0 * slope_deg.to_radians().ptan();
    let mut world = flat_world(0.0);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 3,
            rows: 2,
            heights: gamecraft_world::GridHeights::from(vec![
                half, half, half, -half, -half, -half,
            ]),
        },
        ..Default::default()
    });
    world
}

/// The car on level ground, at rest: its body in the simulation.
fn resting(rack_kg: Option<f64>) -> (Sim, EntityId) {
    let mut world = flat_world(0.0);
    let car = with_rack(&mut world, 100.0, rack_kg, [0.0; 3]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(240);
    (sim, car)
}

#[test]
fn a_body_weighs_what_its_attachments_declare_and_its_centre_of_mass_is_where_that_lies() {
    // 100 kg about its middle, 0.5 m up, without the rack's weight.
    let (sim, car) = resting(None);
    let bare = sim.rigid_body(car).unwrap();
    assert!((bare.mass_kg - 100.0).abs() < 1e-9, "{bare:?}");
    assert!(
        (bare.centre_of_mass[1] - bare.position[1] - 0.5).abs() < 1e-6,
        "{bare:?}"
    );
    // With 200 kg on the roof, its middle 1.1 m up: 300 kg, the centre of mass at (100 x 0.5 +
    // 200 x 1.1) / 300 = 0.9 m, as computed.
    let (sim, car) = resting(Some(200.0));
    let loaded = sim.rigid_body(car).unwrap();
    assert_eq!(loaded.mass_kg, 300.0, "{loaded:?}");
    let expected = (100.0 * 0.5 + 200.0 * 1.1) / 300.0;
    assert!(
        (loaded.centre_of_mass[1] - loaded.position[1] - expected).abs() < 1e-6,
        "{loaded:?} {expected}"
    );
    // The collider is the body's too: a ray from above meets the rack's top at 1.2 m, naming
    // the mount.
    let hit = sim
        .raycast_moving(
            [0.0, 5.0, 0.0],
            [0.0, -1.0, 0.0],
            10.0,
            gamecraft_sim::Groups::EVERYWHERE,
        )
        .unwrap();
    assert_eq!(hit.met, gamecraft_sim::Met::Body(car));
    assert!((hit.point[1] - 1.2).abs() < 1e-4, "{hit:?}");
    assert_eq!(hit.attachment.as_deref(), Some(&["rack".to_string()][..]));
    // Taken off while the world runs: the body weighs 100 kg about its middle again, and the
    // ray meets the roof.
    let mut sim = sim;
    let mut next = sim.world().clone();
    next.entity_mut(car)
        .unwrap()
        .model_mut()
        .unwrap()
        .attachments
        .clear();
    sim.replace_world(next).unwrap();
    sim.step(120);
    let again = sim.rigid_body(car).unwrap();
    assert_eq!(again.mass_kg, 100.0, "{again:?}");
    assert!(
        (again.centre_of_mass[1] - again.position[1] - 0.5).abs() < 1e-6,
        "{again:?}"
    );
    let hit = sim
        .raycast_moving(
            [0.0, 5.0, 0.0],
            [0.0, -1.0, 0.0],
            10.0,
            gamecraft_sim::Groups::EVERYWHERE,
        )
        .unwrap();
    assert_eq!(hit.attachment, None);
    assert!((hit.point[1] - 1.0).abs() < 1e-4, "{hit:?}");
}

#[test]
fn a_car_with_a_heavy_rack_tips_on_a_slope_where_the_bare_one_stands() {
    // The tilt test: a box tips on a slope steeper than the angle from its bottom edge up to
    // its centre of mass. The bare car's is atan(0.5 / 0.5) = 45 degrees; with 200 kg on the
    // roof atan(0.5 / 0.9) = 29 degrees. On a slope of 35 degrees the bare one stands,
    // the loaded one falls onto its back. The ground grips enough for neither to slide
    // (tan 35 = 0.70 against a friction of 0.75).
    let slope: f64 = 35.0;
    assert!(45.0_f64.to_radians().ptan() > slope.to_radians().ptan());
    let loaded_tip = (0.5_f64 / 0.9).patan().to_degrees();
    assert!(loaded_tip < slope - 5.0, "{loaded_tip}");
    let run = |rack_kg: Option<f64>| {
        let mut world = rising(slope);
        let car = with_rack(&mut world, 100.0, rack_kg, [0.0, slope, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.step(400);
        sim.world().entity(car).unwrap().clone()
    };
    let bare = run(None);
    assert!(
        close(bare.pitch_deg, slope, 3.0) && bare.roll_deg.abs() < 3.0,
        "the bare car stands on the slope: {} {} {}",
        bare.rotation_y_deg,
        bare.pitch_deg,
        bare.roll_deg
    );
    assert!(
        bare.position[0].abs() < 0.3 && bare.position[2].abs() < 8.0,
        "{bare:?}"
    );
    let loaded = run(Some(200.0));
    assert!(
        loaded.pitch_deg < 0.0,
        "the loaded car fell back: {} {} {}",
        loaded.rotation_y_deg,
        loaded.pitch_deg,
        loaded.roll_deg
    );
    // A state hash follows the difference: the same world with another rack is another world.
    let a = resting(None).0.state_hash();
    let b = resting(Some(200.0)).0.state_hash();
    assert_ne!(a, b);
}
