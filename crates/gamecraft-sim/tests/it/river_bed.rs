//! A river's bed in the simulation (`docs/design/water.md`, *A river cuts its bed*): the
//! simulation stands on the ground with the bed cut into it. A character wades in where the bed
//! is shallow and is refused where the water is deeper than wading depth; a swimmer floats
//! over the deep middle and crosses; a ray meets the bed and a vehicle's wheels rest on it; two
//! runs hash the same; and without a bed the ground is the terrain's own field, to the bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character_with, flat_world, pos, walk};
use gamecraft_sim::{DT, Sim, WADE_MAX_DEPTH_M, ray};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, River, RiverBed, Shape, ShapeKind, Swim,
    Vehicle, Wheel, World,
};

/// A spring of the tests' wheels: the defaults, a rest length of 0.3 m and a radius of 0.35 m.
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;

/// A flat world at 0 with a river along x, 12 m wide, its surface at 0, that cuts a bed 3 m
/// deep with banks of one in two: too narrow for a flat floor (6 m to the bank, 3 m at one
/// in two takes 6 m), so the bed is a V, half a metre down per metre out. At the terrain's
/// cells of 4 m the ground is known in closed form: the samples lie at z = 0 (3 m down), 4
/// (1 m down) and 8 (the bank); between them the mesh is straight. So within 4 m of the
/// centre line the mesh is the V itself, `z / 2 - 3`; from 4 to 8 m it rises a quarter of a
/// metre per metre (half a metre down at 6, where the V itself is at the surface), and the
/// ground beyond is flat. The water is 3 m deep in mid-stream, 1 m at 4 m out, half a metre at
/// 6 m, and 1.5 m, the wading depth, 3 m out.
fn brook(bed: Option<RiverBed>) -> World {
    let mut world = flat_world(0.0);
    let mut river = River::new(vec![[0.0, 0.0], [200.0, 0.0]], vec![0.0, 0.0]).with_width(12.0);
    river.bed = bed;
    world
        .add_entity(EntityDraft {
            name: "Brook".into(),
            position: [-100.0, 0.0, 0.0],
            components: vec![Component::Water(gamecraft_world::Water::with_river(river))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// The ground of the brook's bed at `z` metres from the centre line, as the mesh of the
/// terrain's cells gives it.
fn bed_at(z: f64) -> f64 {
    let z = z.abs();
    if z <= 4.0 {
        z / 2.0 - 3.0
    } else if z <= 8.0 {
        -1.0 + (z - 4.0) / 4.0
    } else {
        0.0
    }
}

fn close(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 1e-9, "{what}: {a} against {b}");
}

/// Steps one tick at a time until `ready` holds, at most `max` ticks.
fn until(sim: &mut Sim, max: u32, mut ready: impl FnMut(&Sim) -> bool) {
    for _ in 0..max {
        if ready(sim) {
            return;
        }
        sim.step(1);
    }
    assert!(
        ready(sim),
        "not ready after {max} ticks: {:?}",
        sim.state_hash()
    );
}

/// A character, a swimmer or not, on the south bank at `z` = 12, walking north (towards -z).
fn crossing(world: &mut World, swim: bool) -> EntityId {
    add_character_with(
        world,
        [0.0, 0.0, 12.0],
        Character {
            swim: swim.then(Swim::on),
            ..Character::default()
        },
    )
}

#[test]
fn a_character_wades_into_the_bed_and_is_refused_where_it_is_deeper_than_wading() {
    let mut world = brook(Some(RiverBed::new(3.0)));
    // Standing on the bed, where the water is half a metre and a metre deep.
    let shallow = add_character_with(&mut world, [0.0, bed_at(6.0), 6.0], Character::default());
    let waist = add_character_with(&mut world, [0.0, bed_at(4.0), 4.0], Character::default());
    let walker = crossing(&mut world, false);
    let mut sim = Sim::new(world).unwrap();
    // The simulation's ground is the bed: their feet are on it, to the bit of the rule above.
    let field = sim.heights().unwrap();
    for z in [0.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0] {
        close(
            field.height_at(0.0, z).unwrap(),
            bed_at(z),
            &format!("z = {z}"),
        );
    }
    for (who, z) in [(shallow, 6.0), (waist, 4.0)] {
        close(pos(&sim, who)[1], bed_at(z), "its feet are on the bed");
        close(
            sim.water_depth(who).unwrap(),
            -bed_at(z),
            "and the water is as deep as the bed",
        );
        assert_eq!(
            sim.swimming(who),
            None,
            "no swim block: it never floats, {:?}",
            pos(&sim, who)
        );
    }
    close(
        field.height_at(0.0, 0.0).unwrap(),
        -3.0,
        "3 m down in mid-stream",
    );
    // The walker crosses the dry bank (4 m) and wades in: slower as it deepens, and refused
    // where the water is deeper than 1.5 m, 3 m from the centre line. It never reaches the
    // middle.
    sim.set_input(walker, walk(0.0)).unwrap();
    sim.step(1200);
    let z = pos(&sim, walker)[2];
    assert!(z > WADE_MAX_DEPTH_M - 1.5 && z < 3.2, "stopped at z = {z}");
    assert!(
        (z - 3.0).abs() < 2.0 * DT * Character::default().walk_speed_mps,
        "within a step of the 1.5 m contour: z = {z}"
    );
    assert_eq!(sim.swimming(walker), None, "it never floats");
    let depth = sim.water_depth(walker).unwrap();
    assert!(
        (WADE_MAX_DEPTH_M - 0.05..=WADE_MAX_DEPTH_M + 0.01).contains(&depth),
        "at the contour: {depth}"
    );
    // Still there, tick after tick: the input holds and the step is refused.
    sim.step(600);
    close(pos(&sim, walker)[2], z, "it goes no further");
}

#[test]
fn a_swimmer_floats_over_the_deep_middle_at_the_surface_and_walks_out() {
    let mut world = brook(Some(RiverBed::new(3.0)));
    let swimmer = crossing(&mut world, true);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(swimmer, walk(0.0)).unwrap();
    // It wades the first two metres of water, then floats: its feet 1.5 m under the surface
    // (which is at 0), over a bed that is 3 m down there: it follows the surface, not the bed.
    until(&mut sim, 2400, |s| pos(s, swimmer)[2] < 0.5);
    let [_, y, z] = pos(&sim, swimmer);
    assert!(z > -0.5 && z < 0.5, "in mid-stream: z = {z}");
    assert_eq!(sim.swimming(swimmer), Some(true));
    close(y, -1.5, "its feet 1.5 m under the surface");
    close(
        sim.water_depth(swimmer).unwrap(),
        1.5,
        "it floats in water 3 m deep",
    );
    // And out on the other side: wading again where the bed comes up under 1.5 m, and dry
    // ground beyond the bank.
    until(&mut sim, 2400, |s| pos(s, swimmer)[2] < -3.5);
    let [_, y, z] = pos(&sim, swimmer);
    assert_eq!(
        sim.swimming(swimmer),
        Some(false),
        "{:?}",
        pos(&sim, swimmer)
    );
    close(y, bed_at(z), "its feet are on the bank of the bed");
    assert!(
        sim.water_depth(swimmer).unwrap() < 1.5,
        "wading where it came out"
    );
    until(&mut sim, 2400, |s| pos(s, swimmer)[2] < -12.0);
    close(pos(&sim, swimmer)[1], 0.0, "dry ground");
    assert_eq!(sim.water_depth(swimmer), None);
}

/// A car across the river (turned a right angle), 1.8 m wide, with its wheels just touching
/// the ground `at` its base stands over: the steering wheels in front and the driven ones
/// behind, as `vehicles.rs` makes one.
fn car(world: &mut World, at: [f64; 3]) -> EntityId {
    let wheel = |x: f64, z: f64, front: bool| Wheel {
        steer: front,
        drive: !front,
        ..Wheel::at([x, 0.0, z])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: at,
            rotation_y_deg: 90.0,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(Vehicle::on(vec![
                    wheel(-0.8, -1.3, true),
                    wheel(0.8, -1.3, true),
                    wheel(-0.8, 1.3, false),
                    wheel(0.8, 1.3, false),
                ])),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_ray_meets_the_bed_and_a_vehicle_s_wheels_rest_on_it() {
    let mut world = brook(Some(RiverBed::new(3.0)));
    // A car across the river at x = 10, its wheels 0.8 m either side of the centre line where
    // the bed is 2.6 m down, and the same car on the bank: both with their wheels just
    // touching.
    let touch = REST_M + RADIUS_M;
    let in_bed = car(&mut world, [10.0, -2.6 + touch, 0.0]);
    let on_bank = car(&mut world, [0.0, touch, 20.0]);
    let mut sim = Sim::new(world).unwrap();
    // A ray straight down in mid-stream, clear of both cars, meets the bed 3 m down, and the
    // flat ground on the bank beside the car that stands there.
    let field = sim.heights().unwrap();
    let down = [0.0, -1.0, 0.0];
    let hit = ray::cast(
        sim.world(),
        Some(field),
        [0.0, 50.0, 0.0],
        down,
        200.0,
        |_| false,
    )
    .unwrap();
    assert_eq!(hit.entity, None);
    close(50.0 - hit.hit.distance_m, -3.0, "the ray meets the bed");
    let bank = ray::cast(
        sim.world(),
        Some(field),
        [5.0, 50.0, 20.0],
        down,
        200.0,
        |_| false,
    )
    .unwrap();
    close(
        50.0 - bank.hit.distance_m,
        0.0,
        "and the ground on the bank",
    );
    // Both come to rest on their wheels, the one in the river on the bed, 2.6 m lower: a
    // touch less than the full 2.6, as the water bears a share of its weight.
    sim.step(300);
    let (in_river, bank) = (pos(&sim, in_bed), pos(&sim, on_bank));
    assert!(
        ((in_river[1] - bank[1]) + 2.6).abs() < 0.03,
        "the wheels rest on the bed: {in_river:?} against {bank:?}"
    );
    // And they stay there, to the bit, for the next three seconds.
    sim.step(180);
    assert_eq!(pos(&sim, in_bed), in_river);
    assert_eq!(pos(&sim, on_bank), bank);
}

#[test]
fn two_runs_over_a_bed_hash_the_same_and_the_bed_is_part_of_the_state() {
    let run = |depth: f64, yaw: f64| {
        let mut world = brook(Some(RiverBed::new(depth)));
        let walker = crossing(&mut world, false);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(walker, walk(yaw)).unwrap();
        sim.step(900);
        sim.state_hash()
    };
    assert_eq!(run(3.0, 0.0), run(3.0, 0.0));
    // The walker is stopped by the water at another place when the bed is another.
    assert_ne!(run(3.0, 0.0), run(2.0, 0.0));
}

#[test]
fn without_a_bed_the_ground_is_the_terrain_s_own_field() {
    let mut world = brook(None);
    let walker = crossing(&mut world, false);
    let mut sim = Sim::new(world.clone()).unwrap();
    let field = sim.heights().unwrap();
    let natural = world.terrain.as_ref().unwrap().build().unwrap();
    assert_eq!(*field, natural, "not one bit is cut");
    sim.set_input(walker, walk(0.0)).unwrap();
    // Water at the height of flat ground is no water: the walker crosses the river's course
    // as if it were a meadow, standing on the terrain's own ground.
    sim.step(600);
    let [_, y, z] = pos(&sim, walker);
    assert!(z < -3.0, "z = {z}");
    close(y, 0.0, "on the terrain's own ground");
    assert_eq!(sim.water_depth(walker), None);
    let mut twice = Sim::new(world).unwrap();
    twice.set_input(walker, walk(0.0)).unwrap();
    twice.step(600);
    assert_eq!(twice.state_hash(), sim.state_hash());
}
