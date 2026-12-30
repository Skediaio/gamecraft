//! A character that walks into a solid never moves in one tick further than its own step
//! plus the depth it was in (2026-12-30). Found with a car: a character walking straight
//! into the nose of a still car was carried 0.8 m sideways to the car's side in the tick it
//! touched the nose, and was put back 0.29 m every few ticks while it walked along the side.
//! The cause is in the pass after the bodies moved ([`gamecraft_sim::motion`],
//! `Surroundings::after_bodies`): the circle resting on a body is a rounding short of
//! touching it, which reads as an overlap, its own correction leaves it where it is, and the
//! way out by the box's sides carries it off. A circle resting on a body is no overlap
//! since ([`gamecraft_sim::solid`], `RESTING_ON_A_BODY_M`); a body that really moves into a
//! character still makes room, as ever, and a place counts as clear only when every solid
//! around it says so, so a body that squeezes a character against a wall does not push it
//! into the wall. The way out of a pinch between two bodies is a card of its own.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::{add_shape, box_distance, pos};
use gamecraft_math::yaw_forward;
use gamecraft_sim::{DT, Input, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};

/// A flat plain of `size_m` in cells of `cell_m`.
fn plain(size_m: f64, cell_m: f64) -> World {
    let mut world = World::new("the nose", 2026_1230);
    world.terrain = Some(Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// A flat plain of 256 m: every walk here stays within 5 m of where it started.
fn small_plain() -> World {
    plain(256.0, 4.0)
}

/// Dead at once at 0 health: no incapacitation.
fn dead_health() -> Health {
    Health {
        max: 100.0,
        current: 0.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// A character at `at` with the components `more` beside its `character`.
fn person(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    character: Character,
    more: Vec<Component>,
) -> EntityId {
    let mut components = vec![Component::Character(character)];
    components.extend(more);
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The hull of the finding: a box 1.8 x 0.6 x 4 m, its size and its half extents on the ground.
const HULL_SIZE: [f64; 3] = [1.8, 0.6, 4.0];
const HULL_HALF: [f64; 2] = [0.9, 2.0];
/// A default character's circle.
const RADIUS: f64 = 0.3;
/// The car's mass.
const CAR_MASS_KG: f64 = 1200.0;

/// The car of `drag.rs`: a hull box 1.8 x 0.6 x 4 m on four wheels, a body, standing on
/// `at` (x, z) turned by `yaw_deg`, its driver's seat at [-0.4, 0, -0.5] in its frame.
fn car(world: &mut World, at: [f64; 2], yaw_deg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [at[0], 0.65, at[1]],
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: HULL_SIZE,
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(CAR_MASS_KG)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    wheels: vec![
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            steer: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, -1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([-0.8, 0.0, 1.3])
                        },
                        gamecraft_world::Wheel {
                            drive: true,
                            ..gamecraft_world::Wheel::at([0.8, 0.0, 1.3])
                        },
                    ],
                    seats: vec![gamecraft_world::Seat::at(
                        "driver",
                        [-0.4, 0.0, -0.5],
                        [-1.6, 0.0, -0.5],
                    )],
                    ..gamecraft_world::Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A heavy cube of 1 m on the ground at (`x`, `z`): a body too heavy for a character to push.
fn heavy_cube(world: &mut World, x: f64, z: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Cube".into(),
            position: [x, 0.0, z],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(2000.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A record that walks `forward` at `yaw` (the record's forward is the way the body travels),
/// running when `run`.
fn walking(forward: f64, yaw: f64, run: bool) -> Input {
    Input {
        forward,
        yaw_deg: yaw,
        run,
        ..Input::default()
    }
}

/// How far a character may be moved in a tick over its own step (or the step of the body that
/// pushes it) and the depth it was in.
const OVER_STEP_M: f64 = 0.02;
/// How far a character's circle may be in a solid at the end of a tick: the rounding of a push.
const INSIDE_TOLERANCE_M: f64 = 1e-6;

/// The world of the finding: the car with its dead driver, and a default character at `at`
/// facing `yaw`. The simulation one tick in.
fn found(at: [f64; 3], yaw: f64) -> (Sim, EntityId) {
    let mut world = small_plain();
    let car = car(&mut world, [0.0, 0.0], 0.0);
    person(
        &mut world,
        "Driver",
        [-0.4, 0.65, -0.5],
        Character {
            seated: Some(gamecraft_world::SeatTaken {
                vehicle: car,
                seat: "driver".into(),
            }),
            ..Character::default()
        },
        vec![Component::Health(dead_health())],
    );
    let walker = person(&mut world, "Walker", at, Character::default(), vec![]);
    world.entity_mut(walker).unwrap().rotation_y_deg = yaw;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, walker)
}

/// How far the circle at `p` (x, z) is in the box of half extents `half` centred on
/// `centre`, turned by `yaw_deg`: 0 where it only rests on it or is clear of it.
fn depth_in(p: [f64; 2], centre: [f64; 2], half: [f64; 2], yaw_deg: f64) -> f64 {
    (RADIUS - box_distance(p, centre, half, yaw_deg)).max(0.0)
}

/// How far apart two places are on the ground, metres.
fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn a_character_walking_straight_into_the_nose_of_a_still_car_stops_at_the_nose() {
    for (forward, yaw, how) in [(1.0, 180.0, "walking"), (-1.0, 0.0, "backing")] {
        let (mut sim, walker) = found([-0.4, 0.0, -2.5], yaw);
        sim.set_input(walker, walking(forward, yaw, false)).unwrap();
        let mut before = pos(&sim, walker);
        for tick in 2..=30 {
            sim.step(1);
            let now = pos(&sim, walker);
            let step = apart(now, before);
            assert!(
                step <= 1.6 * DT + OVER_STEP_M,
                "{how} in, tick {tick}: moved {step:.4} m, more than its step {:?}: {before:?} \
                 -> {now:?}",
                1.6 * DT
            );
            before = now;
        }
        // It stops at the nose, where its circle touches it: never at the side, x -1.2.
        let now = pos(&sim, walker);
        assert!(
            (now[0] + 0.4).abs() < 1e-9 && (now[2] + 2.3).abs() < INSIDE_TOLERANCE_M,
            "{how} in: after 30 ticks at {now:?}, not resting at the nose [-0.4, -2.3]"
        );
    }
}

/// What a character walks into: the car (its hull a body), a static box of the hull's size,
/// and one turned by 30 degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Obstacle {
    /// The car, turned by `turn_deg`.
    Car {
        turn_deg: f64,
    },
    Box,
    Turned,
}

/// A walk into an obstacle: the places the character stood at the end of every tick, and
/// where the obstacle's footprint is (its centre on the ground, its half extents, its yaw).
struct Walk {
    places: Vec<[f64; 3]>,
    centre: [f64; 2],
    half: [f64; 2],
    yaw_deg: f64,
}

/// Where `thing` stands on the ground: its centre (x, z), its half extents and its yaw.
fn footprint_of(sim: &Sim, thing: EntityId) -> ([f64; 2], [f64; 2], f64) {
    let thing = sim.world().entity(thing).unwrap();
    (
        [thing.position[0], thing.position[2]],
        HULL_HALF,
        thing.rotation_y_deg,
    )
}

/// Walks into `obstacle` in `world`, facing `yaw_deg`, from `lateral` metres to the right of
/// the line through `at` (x, z), running when `run`, for 140 ticks. The car settles on its
/// springs first.
fn walk_into(
    world: World,
    obstacle: Obstacle,
    at: [f64; 2],
    yaw_deg: f64,
    lateral: f64,
    run: bool,
) -> Walk {
    let mut world = world;
    let thing = match obstacle {
        Obstacle::Car { turn_deg } => car(&mut world, at, turn_deg),
        Obstacle::Box => add_shape(
            &mut world,
            ShapeKind::Box,
            HULL_SIZE,
            [at[0], 0.0, at[1]],
            0.0,
            true,
        ),
        Obstacle::Turned => add_shape(
            &mut world,
            ShapeKind::Box,
            HULL_SIZE,
            [at[0], 0.0, at[1]],
            30.0,
            true,
        ),
    };
    let f = yaw_forward(yaw_deg);
    // The facing turned 90 degrees clockwise seen from above.
    let (rx, rz) = (-f.z, f.x);
    let start = [
        at[0] - f.x * 3.3 + rx * lateral,
        0.0,
        at[1] - f.z * 3.3 + rz * lateral,
    ];
    let walker = person(&mut world, "Walker", start, Character::default(), vec![]);
    world.entity_mut(walker).unwrap().rotation_y_deg = yaw_deg;
    let mut sim = Sim::new(world).unwrap();
    sim.step(if matches!(obstacle, Obstacle::Car { .. }) {
        90
    } else {
        1
    });
    sim.set_input(walker, walking(1.0, yaw_deg, run)).unwrap();
    let mut places = Vec::new();
    for _ in 0..140 {
        sim.step(1);
        places.push(pos(&sim, walker));
    }
    let (centre, half, yaw_deg) = footprint_of(&sim, thing);
    Walk {
        places,
        centre,
        half,
        yaw_deg,
    }
}

/// The walk's first tick that carried the character further than `speed` allows, and how far
/// its circle is in the obstacle at the end: what the oracle refuses.
fn faults(walk: &Walk, speed: f64) -> Vec<String> {
    let mut out = Vec::new();
    for (tick, pair) in walk.places.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let moved = apart(b, a);
        if moved > speed * DT + OVER_STEP_M {
            out.push(format!(
                "tick {}: moved {moved:.4} m, its step {:.4}: {a:?} -> {b:?}",
                tick + 2,
                speed * DT
            ));
            break;
        }
    }
    let last = walk.places.last().copied().unwrap_or([0.0; 3]);
    let depth = depth_in([last[0], last[2]], walk.centre, walk.half, walk.yaw_deg);
    if depth > INSIDE_TOLERANCE_M {
        out.push(format!(
            "ends {depth:.6} m in it at {last:?} (from {:?})",
            walk.places.first()
        ));
    }
    out
}

/// The table of the walks into one obstacle: every yaw, every lateral offset, walking and
/// running; the red cells.
fn red_cells(
    world: fn() -> World,
    obstacle: Obstacle,
    at: [f64; 2],
    laterals: &[f64],
) -> Vec<String> {
    let mut red = Vec::new();
    for step in 0..16 {
        let yaw = f64::from(step) * 22.5;
        for &lateral in laterals {
            for run in [false, true] {
                let speed = if run { 5.0 } else { 1.6 };
                let walk = walk_into(world(), obstacle, at, yaw, lateral, run);
                let faults = faults(&walk, speed);
                if !faults.is_empty() {
                    red.push(format!(
                        "{} at {at:?} yaw {yaw} lateral {lateral} {}: {}",
                        match obstacle {
                            Obstacle::Car { turn_deg } => {
                                format!("the car turned {turn_deg}")
                            }
                            Obstacle::Box => "the box".into(),
                            Obstacle::Turned => "the turned box".into(),
                        },
                        if run { "running" } else { "walking" },
                        faults.join("; ")
                    ));
                }
            }
        }
    }
    red
}

#[test]
fn walking_into_every_side_and_corner_of_a_still_car_and_two_boxes_never_carries_the_walker() {
    // 16 yaws x 5 laterals x 2 speeds x 3 obstacles.
    let cells = 16 * 5 * 2 * 3;
    let laterals = [-1.1, -0.55, 0.0, 0.55, 1.1];
    let mut red = Vec::new();
    for obstacle in [
        Obstacle::Car { turn_deg: 0.0 },
        Obstacle::Box,
        Obstacle::Turned,
    ] {
        red.extend(red_cells(small_plain, obstacle, [0.0, 0.0], &laterals));
    }
    assert!(
        red.is_empty(),
        "{} of {cells} cells red:\n{}",
        red.len(),
        red.join("\n")
    );
}

#[test]
fn a_car_far_from_the_origin_and_turned_does_not_carry_the_walker_either() {
    // The farthest the terrain reaches: its side is 16 384 m, so 8 000 m from the origin is
    // near its rim. There a coordinate's rounding is 2e-12, on a turned hull a few times
    // that: a circle resting on it is still resting, not in it.
    let at = [8000.0, 8000.0];
    let cells = 4 * 16 * 2;
    let mut red = Vec::new();
    for turn in [0.0, 30.0, 45.0, 137.0] {
        red.extend(red_cells(
            || plain(16384.0, 64.0),
            Obstacle::Car { turn_deg: turn },
            at,
            &[0.0],
        ));
    }
    assert!(
        red.is_empty(),
        "{} of {cells} cells red:\n{}",
        red.len(),
        red.join("\n")
    );
}

/// A car rolling at `speed_mps` along the world way `way` into a character standing at
/// `at`: the simulation, the car and the character, the car settled and launched.
fn rolling(
    speed_mps: f64,
    way: [f64; 2],
    at: [f64; 3],
    car_yaw_deg: f64,
) -> (Sim, EntityId, EntityId) {
    let mut world = small_plain();
    let car = car(&mut world, [0.0, 0.0], car_yaw_deg);
    let walker = person(&mut world, "Walker", at, Character::default(), vec![]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(90);
    sim.set_body_velocity(car, [way[0] * speed_mps, 0.0, way[1] * speed_mps], [0.0; 3])
        .unwrap();
    (sim, car, walker)
}

/// Steps `sim` and refuses any tick that moved the character further than the car's own step
/// and the depth it was in, and any end to a tick with it in the car. Also says what the
/// solids cost a tick while the car was in the character and a tick while it was not.
fn rolled_evenly(
    sim: &mut Sim,
    car: EntityId,
    walker: EntityId,
    ticks: usize,
) -> (Vec<String>, String) {
    let mut red = Vec::new();
    let mut car_before = pos(sim, car);
    let mut car_yaw_before = sim.world().entity(car).unwrap().rotation_y_deg;
    let mut before = pos(sim, walker);
    let (mut clear_tests, mut clear_ticks) = (0_u64, 0_u64);
    let (mut in_tests, mut in_ticks) = (0_u64, 0_u64);
    let mut tests_at = sim.solid_tests();
    for tick in 1..=ticks {
        sim.step(1);
        let tests = sim.solid_tests() - tests_at;
        tests_at += tests;
        let car_now = pos(sim, car);
        let car_yaw_now = sim.world().entity(car).unwrap().rotation_y_deg;
        let now = pos(sim, walker);
        let car_step = apart(car_now, car_before);
        let moved = apart(now, before);
        let was_in = depth_in(
            [before[0], before[2]],
            [car_before[0], car_before[2]],
            HULL_HALF,
            car_yaw_before,
        );
        if moved > car_step + was_in + OVER_STEP_M {
            red.push(format!(
                "tick {tick}: moved {moved:.4} m, the car {car_step:.4} and it was in \
                 {was_in:.4}: {before:?} -> {now:?} (car {car_before:?} -> {car_now:?})"
            ));
            break;
        }
        let depth = depth_in(
            [now[0], now[2]],
            [car_now[0], car_now[2]],
            HULL_HALF,
            car_yaw_now,
        );
        if depth > INSIDE_TOLERANCE_M {
            red.push(format!(
                "tick {tick}: ends {depth:.6} m in the car at {now:?} (car {car_now:?})"
            ));
            break;
        }
        if was_in > 1e-9 || depth > 1e-9 {
            in_tests += tests;
            in_ticks += 1;
        } else {
            clear_tests += tests;
            clear_ticks += 1;
        }
        car_before = car_now;
        car_yaw_before = car_yaw_now;
        before = now;
    }
    (
        red,
        format!(
            "{} solid tests a tick while the car was clear of the character ({} ticks), {} a \
             tick while it was in it ({} ticks)",
            clear_tests / clear_ticks.max(1),
            clear_ticks,
            in_tests / in_ticks.max(1),
            in_ticks
        ),
    )
}

#[test]
fn a_car_rolling_into_a_standing_character_pushes_it_along_never_to_another_side() {
    for speed_mps in [0.5, 3.0] {
        // Head on: the character half a metre ahead of the nose, off the car's centre line
        // as the finding's was. The car rolls its way, -z.
        let (mut sim, car, walker) = rolling(speed_mps, [0.0, -1.0], [-0.4, 0.0, -2.8], 0.0);
        let (red, cost) = rolled_evenly(&mut sim, car, walker, 240);
        eprintln!("{speed_mps} m/s head on: {cost}");
        assert!(
            red.is_empty(),
            "{speed_mps} m/s head on: {}",
            red.join("; ")
        );
        // Pushed along ahead of the nose, never carried to a side: its place in the car's
        // frame is in front of the nose, within the car's width.
        let now = pos(&sim, walker);
        let car_at = pos(&sim, car);
        let (lx, lz) = (now[0] - car_at[0], now[2] - car_at[2]);
        assert!(
            lz <= -2.3 + INSIDE_TOLERANCE_M && lx.abs() <= 0.9 + INSIDE_TOLERANCE_M,
            "{speed_mps} m/s head on: after 240 ticks at {now:?}, the car at {car_at:?}: not \
             ahead of the nose (local [{lx}, {lz}])"
        );

        // Brushing along its side: the car turned round, rolling +z past a character whose
        // circle is 5 cm over its side's line.
        let (mut sim, car, walker) = rolling(speed_mps, [0.0, 1.0], [-1.15, 0.0, 3.0], 180.0);
        let (red, cost) = rolled_evenly(&mut sim, car, walker, 240);
        eprintln!("{speed_mps} m/s brushing: {cost}");
        assert!(
            red.is_empty(),
            "{speed_mps} m/s brushing: {}",
            red.join("; ")
        );
        // It was let out of the side's way by those 5 cm, no further.
        let now = pos(&sim, walker);
        assert!(
            ((-1.2 - INSIDE_TOLERANCE_M)..=(-1.1 + INSIDE_TOLERANCE_M)).contains(&now[0]),
            "{speed_mps} m/s brushing: after 240 ticks at {now:?}, not let out of the side's \
             way to x -1.2"
        );
    }
}

#[test]
fn a_character_in_a_gap_just_wide_enough_between_two_bodies_stays() {
    let mut world = small_plain();
    let west = heavy_cube(&mut world, -0.8, 0.0);
    let east = heavy_cube(&mut world, 0.8, 0.0);
    let walker = person(
        &mut world,
        "Walker",
        [0.0, 0.0, 0.0],
        Character::default(),
        vec![],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let start = pos(&sim, walker);
    let mut cubes_before = [pos(&sim, west), pos(&sim, east)];
    let mut before = start;
    for tick in 31..=150 {
        sim.step(1);
        let now = pos(&sim, walker);
        let cubes_now = [pos(&sim, west), pos(&sim, east)];
        let moved = apart(now, before);
        // The cubes creep nanometres while they settle; the character gives them that and
        // no more: never a carry.
        let creep = cubes_now
            .iter()
            .zip(cubes_before)
            .map(|(a, b)| apart(*a, b))
            .fold(0.0_f64, f64::max);
        let was_in = cubes_before
            .iter()
            .map(|at| {
                (RADIUS - box_distance([before[0], before[2]], [at[0], at[2]], [0.5, 0.5], 0.0))
                    .max(0.0)
            })
            .fold(0.0_f64, f64::max);
        assert!(
            moved <= creep + was_in + OVER_STEP_M,
            "tick {tick}: moved {moved:e} m, the cubes {creep:e} and it was in {was_in:e}: \
             {before:?} -> {now:?}"
        );
        let drifted = apart(now, start);
        assert!(
            drifted <= INSIDE_TOLERANCE_M,
            "tick {tick}: drifted {drifted:e} m in the gap: {start:?} -> {now:?}"
        );
        for at in cubes_now {
            let depth =
                (RADIUS - box_distance([now[0], now[2]], [at[0], at[2]], [0.5, 0.5], 0.0)).max(0.0);
            assert!(
                depth <= INSIDE_TOLERANCE_M,
                "tick {tick}: {depth:.6} m in the cube at {at:?}, the character at {now:?}"
            );
        }
        cubes_before = cubes_now;
        before = now;
    }
}

/// A cube slides east at `speed_mps` into a character with a wall behind it, `thickness` m
/// thick with its near face at x 0.3 (the circle rests on it): steps `ticks`, printing where
/// each is and what the solids cost; the worst depth of the circle in the wall, whether it
/// ever got past the wall's far face, the worst depth in the cube, and the solid tests while
/// the cube was in the character against those before it came.
fn squeeze_against_a_wall(
    thickness: f64,
    speed_mps: f64,
    ticks: usize,
) -> (f64, bool, f64, String) {
    let mut world = small_plain();
    add_shape(
        &mut world,
        ShapeKind::Box,
        [thickness, 2.0, 4.0],
        [0.3 + thickness / 2.0, 0.0, 0.0],
        0.0,
        true,
    );
    // The cube west of the character, its face 1 mm from the circle.
    let cube = heavy_cube(&mut world, -0.801, 0.0);
    let walker = person(
        &mut world,
        "Walker",
        [0.0, 0.0, 0.0],
        Character::default(),
        vec![],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.set_body_velocity(cube, [speed_mps, 0.0, 0.0], [0.0; 3])
        .unwrap();
    let far_face = 0.3 + thickness;
    let (mut in_wall, mut in_cube) = (0.0_f64, 0.0_f64);
    let mut past = false;
    // The solids a tick costs before the cube reaches the character, and while it is in it.
    let (mut before_tests, mut touching_tests, mut touching_ticks) = (0_u64, 0_u64, 0_u64);
    let mut tests_at = sim.solid_tests();
    let (mut cube_before, mut before) = (pos(&sim, cube), pos(&sim, walker));
    for tick in 1..=ticks {
        sim.step(1);
        let now = pos(&sim, walker);
        let at = pos(&sim, cube);
        let tests = sim.solid_tests() - tests_at;
        tests_at += tests;
        let wall = box_distance(
            [now[0], now[2]],
            [0.3 + thickness / 2.0, 0.0],
            [thickness / 2.0, 2.0],
            0.0,
        );
        let cube_depth =
            (RADIUS - box_distance([now[0], now[2]], [at[0], at[2]], [0.5, 0.5], 0.0)).max(0.0);
        // The cube really overlaps the character: at the start of the tick or at its end.
        let was_in = (RADIUS
            - box_distance(
                [before[0], before[2]],
                [cube_before[0], cube_before[2]],
                [0.5, 0.5],
                0.0,
            ))
        .max(0.0);
        let touching = was_in > 1e-9 || cube_depth > 1e-9;
        if touching {
            touching_tests += tests;
            touching_ticks += 1;
        } else {
            before_tests = tests;
        }
        eprintln!(
            "squeeze tick {tick}: cube x {:.4}, character {now:?}, {cube_depth:.4} in the cube, \
             {:.4} in the wall, {tests} solid tests",
            at[0],
            (RADIUS - wall).max(0.0)
        );
        in_wall = in_wall.max((RADIUS - wall).max(0.0));
        past |= now[0] >= far_face;
        in_cube = in_cube.max(cube_depth);
        cube_before = at;
        before = now;
    }
    (
        in_wall,
        past,
        in_cube,
        format!(
            "{before_tests} solid tests a tick before the cube came, {} a tick over \
             {touching_ticks} ticks with it in the character",
            touching_tests / touching_ticks.max(1)
        ),
    )
}

/// A body that squeezes a character against a wall never pushes it into the wall, whatever
/// the wall's thickness, nor through it (2026-12-30). The push off the body has no room;
/// the place the push pass ends on is in the wall, and until this rule it counted as clear of
/// every solid (the pass alternates between the two and ends on the last one's push), so a
/// cube at 1 m/s pushed the character 1.5 cm a tick into the wall, 9.9 cm by the time it
/// stopped. Now that place is refused, and the way out by the cube's box takes the free
/// side, as before the resting rule: the character is put aside, in the clear.
#[test]
fn a_body_squeezing_a_character_against_a_wall_never_pushes_it_into_the_wall() {
    for (thickness, speed_mps) in [(1.0, 1.0), (1.0, 3.0), (0.1, 1.0), (0.1, 3.0)] {
        let (in_wall, past, in_cube, cost) = squeeze_against_a_wall(thickness, speed_mps, 60);
        eprintln!("wall {thickness} m, cube at {speed_mps} m/s: {cost}");
        assert!(
            in_wall <= INSIDE_TOLERANCE_M && !past,
            "wall {thickness} m, cube at {speed_mps} m/s: the circle was {in_wall:.4} m in \
             the wall{}",
            if past { ", and past its far face" } else { "" }
        );
        assert!(
            in_cube <= INSIDE_TOLERANCE_M,
            "wall {thickness} m, cube at {speed_mps} m/s: the circle was {in_cube:.4} m in \
             the cube at the end of a tick"
        );
    }
}

/// The pinch, a case of its own (2026-12-30, the squeeze card): two cubes land beside a
/// character in a gap just wide enough and slide a couple of millimetres into it; the push
/// off one has no room, and the way out by the cube's box puts the character 0.8 m aside in
/// one tick, as before the resting rule. Prints it tick by tick; asserts nothing. Run with
/// `--ignored -- --nocapture`.
#[ignore = "a measurement of the pinch: it asserts nothing"]
#[test]
fn measure_two_cubes_landing_beside_a_character_in_a_gap() {
    let mut world = small_plain();
    let west = heavy_cube(&mut world, -0.8, 0.0);
    let east = heavy_cube(&mut world, 0.8, 0.0);
    for cube in [west, east] {
        world.entity_mut(cube).unwrap().position[1] = 0.5;
    }
    let walker = person(
        &mut world,
        "Walker",
        [0.0, 0.0, 0.0],
        Character::default(),
        vec![],
    );
    let mut sim = Sim::new(world).unwrap();
    let mut cubes_before = [pos(&sim, west), pos(&sim, east)];
    let mut before = pos(&sim, walker);
    let (mut worst, mut worst_tick, mut worst_at) = (0.0_f64, 0usize, [0.0; 3]);
    for tick in 1..=60 {
        sim.step(1);
        let cubes_now = [pos(&sim, west), pos(&sim, east)];
        let now = pos(&sim, walker);
        let moved = apart(now, before);
        let creep = cubes_now
            .iter()
            .zip(cubes_before)
            .map(|(a, b)| apart(*a, b))
            .fold(0.0_f64, f64::max);
        let was_in = cubes_before
            .iter()
            .map(|at| {
                (RADIUS - box_distance([before[0], before[2]], [at[0], at[2]], [0.5, 0.5], 0.0))
                    .max(0.0)
            })
            .fold(0.0_f64, f64::max);
        eprintln!(
            "landing tick {tick}: cubes {cubes_now:?} (creep {creep:.5}), character {now:?} \
             (moved {moved:.4}, was in {was_in:.5})"
        );
        if moved > worst {
            worst = moved;
            worst_tick = tick;
            worst_at = now;
        }
        cubes_before = cubes_now;
        before = now;
    }
    eprintln!(
        "the pinch between two landing cubes: the worst tick is {worst_tick}, the character \
         moved {worst:.4} m to {worst_at:?}; the cubes end at {:?}, the character at {:?}",
        [pos(&sim, west), pos(&sim, east)],
        pos(&sim, walker)
    );
}
