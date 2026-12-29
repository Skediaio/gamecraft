//! A lying body is where it lies, for everything that asks (`docs/decisions.md`, 2026-12-28).
//! A man who is down sees from his head where it lies and is seen where his chest lies, and a
//! shot is heard from the head of a body that lies, walkers go round the whole of a body that
//! lies and step over it where there is no room, a closing door stops at a body's length, and
//! the queries meet a prone body along it.
//! The default character is 1.8 m tall and 0.3 m wide.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character_with, add_shape, flat_world, health, pos, settle};
use gamecraft_sim::aim::aim_point_at;
use gamecraft_sim::physics::Probe;
use gamecraft_sim::physics::{Groups, Pose};
use gamecraft_sim::walk::Stretch;
use gamecraft_sim::{Event, EventKind, Input, Met, Sim, SoundKind, Stance};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, Door, EntityDraft, EntityId, Launcher, Shape,
    ShapeKind, Sound, WalkStyle, World,
};

const TOUCH_EPSILON_M: f64 = 0.02;

// ---------------------------------------------------------------------------------------------
// Lying bodies

/// A character at `at`, facing `yaw_deg`, that lies where the simulation lays a body that is
/// down without a `collapse` block: on its left side, its head 1.8 m to the left of its feet,
/// its axis 0.3 m up.
fn dead_at(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    let id = add_character_with(world, at, Character::default());
    let entity = world.entity_mut(id).unwrap();
    entity.rotation_y_deg = yaw_deg;
    entity.set_component(Component::Health(health(0.0)));
    id
}

/// A wall `height_m` high and `thick` thick along z from `z0` to `z1` at `x`.
fn wall(world: &mut World, x: f64, z0: f64, z1: f64, height_m: f64, thick: f64) -> EntityId {
    add_shape(
        world,
        ShapeKind::Box,
        [thick, height_m, (z1 - z0).abs()],
        [x, 0.0, 0.5 * (z0 + z1)],
        0.0,
        true,
    )
}

fn prone_at(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    let id = add_character_with(world, at, Character::default());
    world.entity_mut(id).unwrap().rotation_y_deg = yaw_deg;
    id
}

/// Puts `id` prone by will, facing `yaw_deg`: on the ground along its facing, its head end
/// 1.2 m ahead of its feet, 0.33 m up.
fn lie_down(sim: &mut Sim, id: EntityId, yaw_deg: f64) {
    let prone = Input {
        stance: Stance::Prone,
        stance_height: 1.0,
        yaw_deg,
        ..Input::default()
    };
    sim.set_input(id, prone.clone()).unwrap();
    sim.step(240);
    assert!(sim.posture(id).unwrap().lying() > 0.999);
}

// ---------------------------------------------------------------------------------------------
// Eyes and chests (E1-E4)

/// A man down without a `collapse` block lies on his left side: feet at the origin facing
/// north, his head 1.8 m to the west, 0.3 m up, his eyes 1.65 m from his feet. A wall stands
/// half a metre west of his feet from half a metre north of him: from his head, west of it, he
/// sees the man to the north-west, whom the wall hid from where he stood; the man to the
/// north-east, whom he saw from where he stood, the wall now hides; and the man to the north
/// does not see him, whose chest the wall hides where it lies.
#[test]
fn a_man_who_is_down_sees_from_his_head_where_it_lies() {
    let mut world = flat_world(0.0);
    let down = dead_at(&mut world, [0.0, 0.0, 0.0], 0.0);
    wall(&mut world, -0.5, -5.0, -0.5, 2.0, 0.2);
    let west = add_character_with(&mut world, [-2.0, 0.0, -4.0], Character::default());
    let east = add_character_with(&mut world, [1.0, 0.0, -4.0], Character::default());
    let north = add_character_with(&mut world, [0.0, 0.0, -4.0], Character::default());
    world.entity_mut(north).unwrap().rotation_y_deg = 180.0;
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let eye = sim.eye(down).unwrap();
    assert!(
        (eye[0] + 1.65).abs() < 1e-9 && (eye[1] - 0.3).abs() < 1e-9 && eye[2].abs() < 1e-9,
        "the eye of a body that is down is where its head lies: {eye:?}"
    );
    assert!(
        sim.sees(down, west),
        "from his head past the wall's end he sees the man to the north-west"
    );
    assert!(
        !sim.sees(down, east),
        "the wall stands between his head and the man to the north-east"
    );
    // He is seen where his chest lies, 1.17 m from his feet along his side, 0.3 m up: behind
    // the wall, the man to the north does not see him.
    assert!(!sim.sees(north, down), "seen through the wall");
    // A shot aimed at him by name aims where his chest lies.
    let entity = sim.world().entity(down).unwrap().clone();
    let at = aim_point_at(&entity, sim.posture(down).unwrap());
    assert!(
        (at[0] + 1.17).abs() < 1e-9 && (at[1] - 0.3).abs() < 1e-9,
        "aimed at {at:?}"
    );
}

/// A body that fell by its `collapse` block lies in its box: its chest is on the ground where
/// the box is, not a metre up over its feet. Behind a wall high enough to hide a body on the
/// ground, it is not seen.
#[test]
fn the_chest_of_a_fallen_body_is_where_it_lies() {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    // Shot from behind, he falls north of his feet: his box lies on the ground from the origin
    // to 1.8 m north.
    let man = add_character_with(&mut world, [0.0, 0.0, 0.0], Character::falling());
    world
        .entity_mut(man)
        .unwrap()
        .set_component(Component::Health(health(100.0)));
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, 0.36],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    // A wall 1.1 m high across x at z = 1: it hides a body on the ground, not a standing one's
    // chest 1.17 m up over its feet, seen from 2 m further south.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [6.0, 1.1, 0.2],
        [0.0, 0.0, 1.0],
        0.0,
        true,
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(sim.world().entity(man).unwrap().is_down());
    let laid = sim.posture(man).unwrap().laid.expect("it fell");
    assert!(laid.up[1] < 0.3, "it lies on the ground: {:?}", laid.up);
    let mut next = sim.world().clone();
    let enemy = add_character_with(&mut next, [0.0, 0.0, 3.0], Character::default());
    sim.replace_world(next).unwrap();
    assert!(
        !sim.sees(enemy, man),
        "seen over the wall by a chest nobody left standing"
    );
}

// ---------------------------------------------------------------------------------------------
// Blasts: a shot is heard from the head of a body that lies (B1)

/// The blast `listener` heard: the muzzle report, not the crack that reaches the ear first.
fn blast_heard_by(events: &[Event], listener: EntityId) -> Option<(SoundKind, f64, f64)> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::Heard {
            who: Some(who),
            kind: Some(kind),
            level_db: Some(level_db),
            distance_m: Some(distance_m),
            ..
        } if *who == listener && *kind == SoundKind::Blast => Some((*kind, *level_db, *distance_m)),
        _ => None,
    })
}

/// A man prone by will lies along x facing east, his feet at x = -1.2 and his head at the
/// origin; a gun fires 5 m south of his head, and a wall stands between the gun and his head
/// only: the line to his feet passes west of it. The shot reaches his ear from where his head
/// lies, through the wall.
#[test]
fn a_prone_man_hears_a_shot_from_his_head_where_it_lies() {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    world.sound = Some(Sound {
        air_db_per_km: 0.0,
        solid_db: 20.0,
        ..Sound::default()
    });
    let prone = prone_at(&mut world, [-1.2, 0.0, 0.0], 270.0);
    // The wall: 0.6 m wide about x = 0, at z = -2.5.
    wall(&mut world, 0.0, -2.55, -2.45, 2.0, 0.6);
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, -5.0],
            components: vec![Component::Launcher(Launcher {
                max_flight_s: 0.01,
                rate_s: 1000.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    lie_down(&mut sim, prone, 270.0);
    let head = sim.eye(prone).unwrap();
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(80.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..900 {
        sim.step(1);
        events.extend(
            sim.take_events()
                .into_iter()
                .filter(|e| matches!(e.kind, EventKind::Heard { .. })),
        );
    }
    let (kind, level_db, distance_m) = blast_heard_by(&events, prone).expect("he hears the shot");
    assert_eq!(kind, SoundKind::Blast);
    let muzzle = [0.0, 1.5, -5.0];
    let to_head = {
        let d = [
            head[0] - muzzle[0],
            head[1] - muzzle[1],
            head[2] - muzzle[2],
        ];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    assert!(
        (distance_m - to_head).abs() < 0.05,
        "heard from {distance_m} m: the head lies {to_head} m from the muzzle"
    );
    // Through the wall: 20 dB less than the open would give.
    assert!(
        level_db < 135.0,
        "the wall stood between the gun and his head: {level_db} dB at his ear"
    );
}

fn lying_line(sim: &Sim, id: EntityId) -> ([f64; 2], [f64; 2], f64) {
    let entity = sim.world().entity(id).unwrap();
    let character = entity.character().unwrap();
    let posture = *sim.posture(id).unwrap();
    let (a, b, radius) = posture.body_capsule(
        entity.position,
        entity.rotation_y_deg,
        character,
        gamecraft_sim::BodyPlace::on_foot(entity.is_down()),
    );
    ([a[0], a[2]], [b[0], b[2]], radius)
}

/// The distance on the ground from `p` to the segment `a`-`b`.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
    let (px, pz) = (p[0] - a[0], p[1] - a[1]);
    let length2 = ex * ex + ez * ez;
    let k = if length2 > 0.0 {
        ((px * ex + pz * ez) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qz) = (a[0] + ex * k, a[1] + ez * k);
    ((p[0] - qx) * (p[0] - qx) + (p[1] - qz) * (p[1] - qz)).sqrt()
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

// ---------------------------------------------------------------------------------------------
// Avoidance (A1-A3)

fn home_seeker() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Idle,
        path: WalkStyle::Nav,
        search_s: 0.0,
        ..Behaviour::default()
    }
}

fn add(w: &mut World, name: &str, at: [f64; 3], yaw_deg: f64, behaviour: Behaviour) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components: vec![
            Component::Character(Character::default()),
            Component::Behaviour(behaviour),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A corridor `wide` m wide along x from -15 to 15, with West whose home is its west end
/// (walking the mesh), the body `lying` puts in the middle of it, and a gun in a corner. West
/// is sent to the east end by hand and goes home from there.
fn corridor_with(
    wide: f64,
    lying: impl FnOnce(&mut World) -> EntityId,
) -> (Sim, EntityId, EntityId, EntityId) {
    let mut w = flat_world(0.0);
    for z in [-wide / 2.0 - 0.5, wide / 2.0 + 0.5] {
        add_shape(
            &mut w,
            ShapeKind::Box,
            [30.0, 3.0, 1.0],
            [0.0, 0.0, z],
            0.0,
            true,
        );
    }
    add(&mut w, "west", [-10.0, 0.0, -0.1], 0.0, home_seeker());
    let body = lying(&mut w);
    let gun = w
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [120.0, 0.0, -120.0],
            components: vec![Component::Launcher(Launcher::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    let west = sim
        .world()
        .entities()
        .find(|e| e.name == "west")
        .unwrap()
        .id;
    let mut next = sim.world().clone();
    next.entity_mut(west).unwrap().position = [9.0, 0.0, -0.1];
    sim.replace_world(next).unwrap();
    (sim, west, body, gun)
}

/// Walks West home, and hands out whether it came there, when, and the least distance its feet
/// kept from the body on the ground.
fn walk_home(sim: &mut Sim, west: EntityId, body: EntityId, gun: EntityId) -> (bool, u32, f64) {
    let (a, b, _) = lying_line(sim, body);
    sim.fire(gun, None, None).unwrap();
    let mut least = f64::INFINITY;
    for ticks in 1..=60 * 60 {
        sim.step(1);
        let p = pos(sim, west);
        if horizontal(p, [-10.0, 0.0, -0.1]) <= 1.0 {
            return (true, ticks, least);
        }
        least = least.min(to_segment([p[0], p[2]], a, b));
    }
    (false, 60 * 60, least)
}

/// A body down without a `collapse` block lies across a corridor with room to pass: the walker
/// goes round the whole of it, not through its torso round its feet.
#[test]
fn a_walker_goes_round_a_body_that_is_down_and_not_through_its_torso() {
    // Facing east, it lies to the north: from z = 1.2 to z = -0.6, at x = 0. West walks home
    // along z = -0.1, straight through it.
    let (mut sim, west, body, gun) = corridor_with(5.0, |w| dead_at(w, [0.0, 0.0, 1.2], 270.0));
    assert!(sim.world().entity(body).unwrap().is_down());
    let (home, ticks, least) = walk_home(&mut sim, west, body, gun);
    assert!(home, "West never came home");
    assert!(ticks < 40 * 60, "home at tick {ticks}");
    assert!(
        least >= 0.3 + 0.3 - TOUCH_EPSILON_M,
        "West's feet came {least} m from the body's axis"
    );
}

/// The same of a body prone by will: facing north with its feet at z = 1.2, it lies from
/// z = 1.2 to z = 0 across West's way.
#[test]
fn a_walker_goes_round_a_body_that_is_prone_and_not_over_its_back() {
    let (mut sim, west, body, gun) = corridor_with(5.0, |w| prone_at(w, [0.0, 0.0, 1.2], 0.0));
    lie_down(&mut sim, body, 0.0);
    let (home, ticks, least) = walk_home(&mut sim, west, body, gun);
    assert!(home, "West never came home");
    assert!(ticks < 40 * 60, "home at tick {ticks}");
    assert!(
        least >= 0.3 + 0.18 - TOUCH_EPSILON_M,
        "West's feet came {least} m from the body's axis"
    );
}

/// A body across a passage too narrow to pass it: the walker does not freeze, it steps over
/// the body as it always did.
#[test]
fn a_walker_steps_over_a_body_that_blocks_a_narrow_passage_and_goes_on() {
    // A corridor 2 m wide; the body from z = 0.9 to z = -0.9: no way round within the
    // clearance.
    let (mut sim, west, body, gun) = corridor_with(2.0, |w| dead_at(w, [0.0, 0.0, 0.9], 270.0));
    let (home, ticks, _) = walk_home(&mut sim, west, body, gun);
    assert!(
        home,
        "West never came home: it froze at a body it cannot pass"
    );
    assert!(ticks < 40 * 60, "home at tick {ticks}");
}

/// The same when the body is prone.
#[test]
fn a_walker_steps_over_a_prone_body_that_blocks_a_narrow_passage() {
    // Facing north with its feet at z = 0.9: it lies from z = 0.9 to z = -0.3.
    let (mut sim, west, body, gun) = corridor_with(2.0, |w| prone_at(w, [0.0, 0.0, 0.9], 0.0));
    lie_down(&mut sim, body, 0.0);
    let (home, ticks, _) = walk_home(&mut sim, west, body, gun);
    assert!(
        home,
        "West never came home: it froze at a body it cannot pass"
    );
    assert!(ticks < 40 * 60, "home at tick {ticks}");
}

/// What a walker steps over is decided from the geometry alone, each tick, so a simulation
/// made from the world as it stands (a joiner, a kept run played on: nothing the first kept)
/// goes on as the first did. A walker beside a body across a narrow corridor, against the
/// wall and within a hand of its capsule, and one half over its footprint: both were pushed
/// back there by a push out of the whole body, and froze. A joiner finds them there and walks
/// them on, home.
#[test]
fn a_joiner_finds_a_walker_at_a_body_and_walks_it_on() {
    for at in [[0.52, 0.0, 0.7], [-0.2, 0.0, 0.66]] {
        // The corridor 2 m wide; the body from z = 0.4 to z = -0.8 at x = 0, lying still.
        let (mut sim, west, body, gun) = corridor_with(2.0, |w| dead_at(w, [0.0, 0.0, 0.9], 270.0));
        let (a, b, _) = lying_line(&sim, body);
        assert!(
            to_segment([at[0], at[2]], a, b) < 0.65,
            "{at:?}: not at the body"
        );
        // The joiner: West where the first left it, in the world and nowhere else.
        let mut next = sim.world().clone();
        next.entity_mut(west).unwrap().position = at;
        sim.replace_world(next).unwrap();
        let (home, ticks, _) = walk_home(&mut sim, west, body, gun);
        assert!(home, "{at:?}: the walker froze at the body");
        assert!(ticks < 40 * 60, "{at:?}: home at tick {ticks}");
    }
}

/// What avoidance costs in a crowd of 500 with 50 lying, counted (AGENTS.md rule 18): the
/// looks at another body are one a body on the same layer, as before, and the point tests
/// measured on them no more than 5 % more than those. The bodies lie along the way in the
/// walkers' own columns, so every walker behind one comes at its length within the horizon.
#[test]
fn a_crowd_of_five_hundred_with_fifty_lying_costs_at_most_five_percent_more() {
    let mut w = flat_world(0.0);
    let mut walkers = Vec::new();
    for i in 0..500u32 {
        let at = [
            -40.0 + f64::from(i % 50) * 1.6,
            0.0,
            -40.0 + f64::from(i / 50) * 1.6,
        ];
        if i % 10 == 0 {
            dead_at(&mut w, at, 0.0);
        } else {
            let route = [[at[0], at[2]], [at[0], at[2] - 12.0]];
            walkers.push((add(&mut w, "walker", at, 0.0, patroller(&route)), route));
        }
    }
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    for &(id, route) in &walkers {
        sim.set_walk(
            id,
            vec![
                Stretch {
                    to: 1,
                    corners: route.to_vec(),
                    kinds: Vec::new(),
                    blocked: None,
                },
                Stretch {
                    to: 0,
                    corners: route.to_vec(),
                    kinds: Vec::new(),
                    blocked: None,
                },
            ],
        )
        .unwrap();
    }
    let (looks0, points0) = (sim.avoid_looks(), sim.avoid_points());
    sim.step(90);
    let looks = sim.avoid_looks() - looks0;
    let points = sim.avoid_points() - points0;
    println!("a crowd of 500 with 50 lying, 90 ticks: {looks} looks, {points} point tests");
    assert!(looks > 1_000_000, "{looks} looks: nobody walked the mesh");
    assert!(
        points * 100 <= looks * 105,
        "{points} point tests for {looks} looks: more than 5 % more work"
    );
}

/// A patrol that walks the mesh along its route.
fn patroller(route: &[[f64; 2]]) -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Patrol,
        route: route.to_vec(),
        path: WalkStyle::Nav,
        ..Behaviour::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Doors (D1)

/// A door standing across x at the origin (its panel along x, 0.9 m wide, 2 m high, 4 cm
/// thick), facing -z, with a wall on each side of it: as `tests/it/doors.rs` has it.
fn doorway(world: &mut World, door: Door) -> EntityId {
    let id = world
        .add_entity(EntityDraft {
            name: "Door".into(),
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    ..Shape::default()
                }),
                Component::Door(door),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    for x in [-3.45, 3.45] {
        world
            .add_entity(EntityDraft {
                name: "Wall".into(),
                position: [x, 0.0, 0.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [6.0, 3.0, 0.3],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    id
}

/// A body whose feet are clear of the sweep of the closing door but whose length lies in it:
/// the door is said to be blocked by it, stops at it, and never moves it.
fn closing_door_stops_at(
    body: impl FnOnce(&mut World) -> EntityId,
    put: impl FnOnce(&mut Sim, EntityId),
) {
    let mut world = flat_world(0.0);
    let door = doorway(
        &mut world,
        Door {
            open: true,
            ..Door::new()
        },
    );
    // The hero stands north of the doorway, within the 2 m reach of the door and out of the
    // way of every body the tests lay.
    let hero = add_character_with(&mut world, [-1.2, 0.0, 0.2], Character::default());
    let body = body(&mut world);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    put(&mut sim, body);
    // The feet are clear of the sweep: a standing body there would not hold the door.
    let entity = sim.world().entity(door).unwrap();
    let (closed, panel, door_component) = (
        gamecraft_world::Door::closed_of(entity),
        gamecraft_world::Door::panel(entity).unwrap(),
        *entity.door().unwrap(),
    );
    let feet = sim.world().entity(body).unwrap().position;
    assert!(
        !gamecraft_world::sweep_meets_from(
            &door_component,
            &closed,
            &panel,
            90.0,
            0.0,
            gamecraft_world::Disc {
                centre: feet,
                radius_m: 0.3,
                height_m: 1.8,
            },
        ),
        "the feet disc is in the sweep: the test proves nothing"
    );
    assert_eq!(
        sim.door_blocked_by(door),
        Some(body),
        "the body lies in the sweep"
    );
    let before = pos(&sim, body);
    sim.door_move(hero, door, gamecraft_world::DoorWant::Close)
        .unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    let state = sim.door(door).unwrap();
    assert_eq!(state.held_by, Some(body), "{state:?}");
    assert!(state.angle_deg > 0.0 && state.angle_deg < 89.0, "{state:?}");
    assert_eq!(pos(&sim, body), before, "the door moved the body");
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::DoorClosed { .. })),
        "the door closed through the body"
    );
}

fn nothing(_: &mut Sim, _: EntityId) {}

/// Facing east with its feet at (0.3, 0, 0.4), south-east of the hinge, a body lies to the
/// north: from z = 0.4 to z = -1.4 at x = 0.3. Its feet are outside the sweep (the quarter
/// circle from north to east about the hinge, 0.9 m), its torso is in it: the door closes from
/// open and stops at its torso, before it is shut.
#[test]
fn a_closing_door_stops_at_a_body_that_is_down_and_not_only_at_its_feet() {
    closing_door_stops_at(|w| dead_at(w, [0.3, 0.0, 0.4], 270.0), nothing);
}

/// The same of a body prone by will: facing north with its feet at (0.3, 0, 0.2), it lies
/// from z = 0.2 to z = -1.0 at x = 0.3, its head end across the sweep.
#[test]
fn a_closing_door_stops_at_a_body_that_is_prone() {
    closing_door_stops_at(
        |w| prone_at(w, [0.3, 0.0, 0.2], 0.0),
        |sim, id| lie_down(sim, id, 0.0),
    );
}

// ---------------------------------------------------------------------------------------------
// The queries meet a prone body along its length (Q1)

/// A pose at `at`, turned nothing.
fn rest(at: [f64; 3]) -> Pose {
    Pose {
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// A level ray through the back of a prone body, and a ball let down on it, meet the
/// character, as a round does.
#[test]
fn the_queries_meet_a_prone_body_along_its_length() {
    let mut world = flat_world(0.0);
    let prone = prone_at(&mut world, [0.0, 0.0, 0.0], 0.0);
    let mut sim = Sim::new(world).unwrap();
    lie_down(&mut sim, prone, 0.0);
    // Facing north: its back from z = -0.3 to z = -1.2, 0.18 m high.
    let hit = sim
        .raycast_moving([-3.0, 0.1, -0.7], [1.0, 0.0, 0.0], 6.0, Groups::EVERYWHERE)
        .expect("the ray meets the back");
    assert_eq!(hit.met, Met::Character(prone));
    let ball = Probe::Ball { radius: 0.05 };
    let (met, _) = sim
        .overlap(&ball, rest([0.0, 0.1, -0.7]), Groups::EVERYWHERE)
        .unwrap();
    assert_eq!(
        met.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![prone],
        "a ball on its back meets it"
    );
}
