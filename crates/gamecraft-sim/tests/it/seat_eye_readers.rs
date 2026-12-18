//! What the one in a seat sees, is seen from, hears from and is aimed from
//! (`docs/design/physics.md`, *Seats*; `decisions.md`, 2026-12-09): the eyes of a character in
//! a seat with a `cushion` (or an `eye`) are where `Sim::eye` puts them, and perception, cover
//! and sound take them from there, as the first-person camera and the shots of its own weapon
//! do. Its chest is as far from its eyes as a standing body's. A seat without them is seen
//! from, heard from and aimed from as it always was.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use gamecraft_math::DVec3;
use gamecraft_sim::aim::aim_point;
use gamecraft_sim::behaviour::aim_pitch_deg;
use gamecraft_sim::cover::{CoverAsk, CoverSource, Threat};
use gamecraft_sim::{EventKind, Posture, Sim, ai};
use gamecraft_world::{
    Behaviour, BehaviourMode, Body, Character, Component, EntityDraft, EntityId, Launcher, Seat,
    Shape, ShapeKind, Sound, Tags, Vehicle, Wheel,
};

const GROUND: f64 = 0.0;
/// The car's box: 1.8 m wide, 0.6 m high, 4 m long, its base at the entity's position.
const CAR: [f64; 3] = [1.8, 0.6, 4.0];
const START_Y: f64 = GROUND + 0.3 + 0.35;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
const CAR_AT: [f64; 3] = [0.0, START_Y, 0.0];
/// A low seat: its floor at the box's base, its cushion 0.3 m over it.
const LOW_SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const LOW_CUSHION: [f64; 3] = [-0.4, 0.3, -0.4];
/// A seat with neither, beside the low one.
const PLAIN_SEAT: [f64; 3] = [0.4, 0.0, -0.5];
/// A seat behind them with an `eye` 2.6 m over its base, as high as a periscope's.
const HIGH_SEAT: [f64; 3] = [0.0, 0.0, 0.6];
const HIGH_EYE: [f64; 3] = [0.0, 2.6, 0.5];
/// Where a wall stands between the car and the target: its plane.
const WALL_Z: f64 = -5.0;
/// The target: on foot, north of the wall, facing the car.
const TARGET_AT: [f64; 3] = [0.0, GROUND, -12.0];
/// A guard on foot, beyond the target: it looks south at the car.
const GUARD_AT: [f64; 3] = [0.0, GROUND, -20.0];

/// A rifle without a sight and without a zero, so its bore is the eye and nothing raises it.
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.0,
        max_flight_s: 2.0,
        ..Launcher::default()
    }
}

/// Who of the scene behaves: nobody; the one in the low seat, a red guard with a rifle (the
/// target then is blue); or a guard on foot north of the target's line, who sees the one in
/// the low seat (then blue).
#[derive(Clone, Copy, PartialEq)]
enum Guard {
    None,
    Seated,
    OnFoot,
}

/// The car with three seats and a character beside each, a target to the north and, as asked,
/// a wall between them. The simulation, settled, with the three seated. The ids: the car,
/// `[low, high, plain]`, the target, and the guard on foot when there is one.
fn scene(
    wall_top: Option<f64>,
    sounding: bool,
    guard: Guard,
) -> (Sim, EntityId, [EntityId; 3], EntityId, Option<EntityId>) {
    let mut world = common::flat_world(GROUND);
    world.environment.time_of_day_h = 12.0;
    if sounding {
        world.sound = Some(Sound {
            air_db_per_km: 0.0,
            ..Sound::default()
        });
    }
    if let Some(top) = wall_top {
        common::add_shape(
            &mut world,
            ShapeKind::Box,
            [8.0, top, 0.3],
            [0.0, GROUND, WALL_Z],
            0.0,
            true,
        );
    }
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    let mut high = Seat::at("high", HIGH_SEAT, [1.6, 0.0, 0.6]);
    high.eye = Some(HIGH_EYE);
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![
                        Seat::at("low", LOW_SEAT, [-1.6, 0.0, -0.5])
                            .with_cushion(LOW_CUSHION, None),
                        high,
                        Seat::at("plain", PLAIN_SEAT, [1.6, 0.0, -0.5]),
                    ],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let blue = || {
        Component::Tags(Tags {
            tags: vec!["team:blue".to_owned()],
        })
    };
    let person = |world: &mut gamecraft_world::World,
                  name: &str,
                  at: [f64; 3],
                  yaw_deg: f64,
                  extra: Vec<Component>| {
        let mut components = vec![Component::Character(Character::default())];
        components.extend(extra);
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                rotation_y_deg: yaw_deg,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let low = person(
        &mut world,
        "low",
        [-2.2, GROUND, -0.5],
        0.0,
        match guard {
            Guard::None => Vec::new(),
            Guard::Seated => vec![
                Component::Launcher(rifle()),
                Component::Behaviour(guard_of()),
            ],
            Guard::OnFoot => vec![blue()],
        },
    );
    let high = person(&mut world, "high", [0.0, GROUND, 2.4], 0.0, Vec::new());
    let plain = person(&mut world, "plain", [2.2, GROUND, -0.5], 0.0, Vec::new());
    let target = person(
        &mut world,
        "target",
        TARGET_AT,
        180.0,
        [
            vec![Component::Launcher(rifle())],
            match guard {
                Guard::Seated => vec![blue()],
                Guard::None | Guard::OnFoot => Vec::new(),
            },
        ]
        .concat(),
    );
    let on_foot = (guard == Guard::OnFoot).then(|| {
        person(
            &mut world,
            "guard",
            GUARD_AT,
            180.0,
            vec![
                Component::Launcher(rifle()),
                Component::Behaviour(Behaviour {
                    spot_time_s: 1.0,
                    ..guard_of()
                }),
            ],
        )
    });
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(low, car, Some("low")).unwrap();
    sim.enter(high, car, Some("high")).unwrap();
    sim.enter(plain, car, Some("plain")).unwrap();
    (sim, car, [low, high, plain], target, on_foot)
}

/// A red guard that reacts at once and aims without error.
fn guard_of() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Guard,
        team: "red".into(),
        aim_error_mrad: 0.0,
        reaction_s: 0.0,
        ..Behaviour::default()
    }
}

/// Where a standing body's eyes and chest are over where the character stands: its posture's
/// (a seated character's is a standing body's, over its seat's base).
fn standing(sim: &Sim, id: EntityId) -> ([f64; 3], [f64; 3]) {
    let e = sim.world().entity(id).unwrap();
    let c = e.character().unwrap();
    (
        Posture::default().eye(e.position, e.rotation_y_deg, c),
        Posture::default().chest(e.position, e.rotation_y_deg, c),
    )
}

/// `point` moved as the eyes moved from `standing` to `eye`: the torso is rigid, its chest
/// goes where its eyes go.
fn follows(point: [f64; 3], eye: [f64; 3], standing: [f64; 3]) -> [f64; 3] {
    [
        point[0] + eye[0] - standing[0],
        point[1] + eye[1] - standing[1],
        point[2] + eye[2] - standing[2],
    ]
}

/// The height of the line from `a` to `b` where it crosses the plane `z`.
fn height_at(a: [f64; 3], b: [f64; 3], z: f64) -> f64 {
    let share = (z - a[2]) / (b[2] - a[2]);
    a[1] + (b[1] - a[1]) * share
}

/// The top of a wall that every line in `hidden` passes under and every line in `clear`
/// passes over, where they cross the plane `z`: the middle between the highest of the first
/// and the lowest of the second. Both must be finite.
fn wall_top_between(hidden: &[[[f64; 3]; 2]; 4], clear: &[[[f64; 3]; 2]; 4], z: f64) -> f64 {
    let under = hidden
        .iter()
        .map(|[a, b]| height_at(*a, *b, z))
        .fold(f64::MIN, f64::max);
    let over = clear
        .iter()
        .map(|[a, b]| height_at(*a, *b, z))
        .fold(f64::MAX, f64::min);
    assert!(
        under < over,
        "a wall fits between {under} and {over} at z = {z}"
    );
    0.5 * (under + over)
}

#[test]
fn a_cushioned_seat_s_occupant_sees_from_its_seated_eyes_and_is_seen_there() {
    // Nothing in the way: seated or not, each sees the other.
    let (sim, _, [low, _, plain], target, _) = scene(None, false, Guard::None);
    assert!(sim.sees(low, target));
    assert!(sim.sees(target, low));
    assert!(sim.sees(plain, target) && sim.sees(target, plain));
    let seated = sim.eye(low).unwrap();
    let (over_base, chest_over_base) = standing(&sim, low);
    assert!(
        seated[1] < over_base[1] - 0.5,
        "the seated eye {seated:?} is lower than a standing one over the seat, {over_base:?}"
    );
    let seated_chest = follows(chest_over_base, seated, over_base);
    let (their_eye, their_chest) = standing(&sim, target);
    // A wall whose top lies between every line of the seated body and every line of a
    // standing one over the same base, both ways.
    let top = wall_top_between(
        &[
            [seated, their_eye],
            [seated, their_chest],
            [their_eye, seated],
            [their_eye, seated_chest],
        ],
        &[
            [over_base, their_eye],
            [over_base, their_chest],
            [their_eye, over_base],
            [their_eye, chest_over_base],
        ],
        WALL_Z,
    );
    let (sim, _, [low, _, plain], target, _) = scene(Some(top), false, Guard::None);
    let before = sim.state_hash();
    assert!(
        !sim.sees(low, target),
        "it looks from under the wall's top: it does not see over it"
    );
    assert!(
        !sim.sees(target, low),
        "its eyes and its chest are under the wall's top: it is not seen over it"
    );
    assert_eq!(sim.state_hash(), before, "asking is no simulation state");
    // The seat beside it, without the fields: over the wall, both ways, as ever.
    assert!(sim.sees(plain, target));
    assert!(sim.sees(target, plain));
}

#[test]
fn a_seat_s_eye_is_where_its_occupant_sees_from_and_is_seen_from() {
    let (sim, _, [_, high, _], target, _) = scene(None, false, Guard::None);
    let (over_base, chest_over_base) = standing(&sim, high);
    let eye = sim.eye(high).unwrap();
    assert!(
        eye[1] > over_base[1] + 0.5,
        "the seat's eye {eye:?} is higher than a standing one over the seat, {over_base:?}"
    );
    let chest = follows(chest_over_base, eye, over_base);
    let (their_eye, their_chest) = standing(&sim, target);
    // A wall that hides a standing body's eyes and chest over the seat, and not the seat's.
    let top = wall_top_between(
        &[
            [over_base, their_eye],
            [over_base, their_chest],
            [their_eye, over_base],
            [their_eye, chest_over_base],
        ],
        &[
            [eye, their_eye],
            [eye, their_chest],
            [their_eye, eye],
            [their_eye, chest],
        ],
        WALL_Z,
    );
    let (sim, _, [_, high, plain], target, _) = scene(Some(top), false, Guard::None);
    assert!(sim.sees(high, target), "it looks from the seat's eye");
    assert!(sim.sees(target, high), "and is seen there");
    assert!(
        !sim.sees(plain, target),
        "a standing body's eyes are under the top"
    );
    assert!(!sim.sees(target, plain));
}

#[test]
fn a_seated_body_s_chest_is_as_far_from_its_eyes_as_a_standing_one_s() {
    let (sim, _, [low, _, plain], _, _) = scene(None, false, Guard::None);
    let body = sim
        .seated_body(low)
        .expect("a seat with a cushion gives its occupant's body");
    assert_eq!(body.eye, sim.eye(low).unwrap());
    let (over_base, chest_over_base) = standing(&sim, low);
    for i in 0..3 {
        assert!(
            ((body.chest[i] - body.eye[i]) - (chest_over_base[i] - over_base[i])).abs() < 1e-12,
            "the chest keeps its distance from the eyes, {}",
            i
        );
    }
    assert!(body.chest[1] < chest_over_base[1] - 0.5);
    assert_eq!(
        sim.seated_body(plain),
        None,
        "a seat without them: a standing body's over the seat's base, as ever"
    );
    assert_eq!(sim.seated_body(EntityId(999)), None);
    let before = sim.state_hash();
    let _ = (sim.seated_body(low), sim.seated_body(plain));
    assert_eq!(sim.state_hash(), before, "asking is no simulation state");
}

#[test]
fn a_behaviour_in_a_cushioned_seat_aims_from_where_its_round_leaves() {
    let (mut sim, _, [low, _, _], target, _) = scene(None, false, Guard::Seated);
    let mut aimed = None;
    for _ in 0..300 {
        sim.step(1);
        if sim.last_shot(low).is_some() {
            aimed = Some(sim.input(low).unwrap().pitch_deg);
            break;
        }
    }
    let pitch = aimed.expect("the seated guard fires at the enemy in plain view");
    // The pitch is the one that carries its bore to the enemy's chest: the bore its round
    // left from (the rifle has no sight: its seated eyes).
    let bore = sim.last_shot(low).unwrap().point;
    let eye = sim.eye(low).unwrap();
    assert!(
        DVec3::from_array(bore).distance(DVec3::from_array(eye)) < 1e-9,
        "{bore:?} against {eye:?}"
    );
    let chest = aim_point(sim.world().entity(target).unwrap());
    let want = aim_pitch_deg(bore, chest, 800.0);
    // A hair apart, not exactly equal: it aims from the eye of the tick it thinks in, and the
    // bore is read after that tick, in which the car's body moved by a hair.
    assert!((pitch - want).abs() < 1e-3, "{pitch} against {want}");
    // Aimed from a standing body's eyes over the seat's base, the pitch is another one.
    let (over_base, _) = standing(&sim, low);
    let wide = aim_pitch_deg(over_base, chest, 800.0);
    assert!(
        (wide - want).abs() > 0.1,
        "{wide} against {want}: the two bores are not the same point"
    );
}

#[test]
fn a_seated_body_hears_from_where_its_eyes_are() {
    let (mut sim, _, [low, _, _], target, _) = scene(None, true, Guard::None);
    // The target fires straight up: nothing is hit, and the blast reaches the car.
    sim.take_events();
    sim.fire(target, Some(0.0), Some(80.0)).unwrap();
    let mut heard: Option<([f64; 3], f64)> = None;
    for _ in 0..120 {
        if heard.is_some() {
            break;
        }
        sim.step(1);
        for event in sim.take_events() {
            if let EventKind::Heard {
                who: Some(who),
                point,
                distance_m: Some(distance_m),
                ..
            } = event.kind
                && who == low
            {
                heard = Some((point, distance_m));
            }
        }
    }
    let (point, distance_m) = heard.expect("the one in the cushioned seat hears the blast");
    let eye = DVec3::from_array(sim.eye(low).unwrap());
    let want = eye.distance(DVec3::from_array(point));
    // A hair apart at most: the ear of the tick the sound arrives in, read after that tick,
    // in which the car's body moved by a hair.
    assert!(
        (distance_m - want).abs() < 1e-3,
        "heard from its eyes: {distance_m} against {want} (eye {eye:?})"
    );
    // Not from a standing body's eye over the seat's base, where its ear was until
    // 2026-12-09.
    let (over_base, _) = standing(&sim, low);
    let base = sim.world().entity(low).unwrap().position;
    let was = DVec3::new(base[0], over_base[1], base[2]).distance(DVec3::from_array(point));
    assert!(
        (distance_m - was).abs() > 0.1,
        "{distance_m}: not the {was} of a standing body's eye over {base:?}"
    );
}

#[test]
fn a_behaviour_judges_its_cover_from_where_a_seated_enemy_s_eyes_are() {
    let (mut sim, _, [low, _, plain], target, guard) = scene(None, false, Guard::OnFoot);
    let guard = guard.expect("a guard on foot");
    sim.step(1);
    let known = sim
        .ai(guard)
        .expect("a behaviour with skill numbers keeps what it knows");
    let threats = known.threats(|id| sim.eye_rise(id));
    let threat = threats
        .iter()
        .find(|t| t.entity == Some(low))
        .expect("it knows the one in the seat");
    // Where it last knew the enemy is a standing body's chest over the seat's base; the rise
    // takes that to the enemy's seated eyes.
    let base = sim.world().entity(low).unwrap().position;
    assert_eq!([threat.point[0], threat.point[2]], [base[0], base[2]]);
    // A hair apart at most: where it last knew the enemy is written in the tick the behaviour
    // thinks in, and the eyes are read after that tick's step, in which the car's body moved
    // by a hair.
    let eye = sim.eye(low).unwrap();
    assert!(
        (threat.point[1] - eye[1]).abs() < 1e-3,
        "the threat sees from {:?}, the body {:?}",
        threat.point[1],
        sim.seated_body(low)
    );
    // A seat without them, and a character on foot: a standing body's rise, as ever.
    for id in [plain, target] {
        assert_eq!(
            sim.eye_rise(id),
            ai::eye_rise(sim.world().entity(id).unwrap())
        );
    }
    assert_eq!(sim.eye_rise(EntityId(999)), 0.0);
}

/// A bench beside the car's body, its cushion a hand over the base: where its occupant sits
/// is a place a standing body fits on the ground under it, so it is a candidate of a cover
/// query.
const BENCH_SEAT: [f64; 3] = [-1.3, 0.0, 0.0];
const BENCH_CUSHION: [f64; 3] = [-1.3, 0.05, 0.0];
/// Where a threat sees from: a standing character's eyes 3 m north of the bench.
const THREAT_AT: [f64; 3] = [-1.3, 1.65, -3.0];
/// The wall between them: its near face (towards the threat) and its far face.
const WALL_NEAR_Z: f64 = -0.7;
const WALL_FAR_Z: f64 = -0.5;
/// How wide the wall is, and where it stands across: over the bench's line only, clear of the
/// car's box (x from -0.9 to 0.9), which it would else shove while the world settles.
const WALL_HALF_X: f64 = 0.7;
const WALL_AT_X: f64 = -1.7;

/// The car with the bench and one character beside it, a wall as asked. The simulation,
/// settled, the character seated; the car and the one seated.
fn bench(wall_top: Option<f64>) -> (Sim, EntityId, EntityId) {
    let mut world = common::flat_world(GROUND);
    world.environment.time_of_day_h = 12.0;
    if let Some(top) = wall_top {
        common::add_shape(
            &mut world,
            ShapeKind::Box,
            [2.0 * WALL_HALF_X, top, WALL_FAR_Z - WALL_NEAR_Z],
            [WALL_AT_X, GROUND, 0.5 * (WALL_NEAR_Z + WALL_FAR_Z)],
            0.0,
            true,
        );
    }
    let wheel = |x: f64, z: f64| Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..Wheel::at([x, 0.0, z])
    };
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![
                        wheel(-0.8, -WHEELBASE_M / 2.0),
                        wheel(0.8, -WHEELBASE_M / 2.0),
                        wheel(-0.8, WHEELBASE_M / 2.0),
                        wheel(0.8, WHEELBASE_M / 2.0),
                    ],
                    seats: vec![
                        Seat::at("bench", BENCH_SEAT, [-2.6, 0.0, 0.0])
                            .with_cushion(BENCH_CUSHION, None),
                    ],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let seated = world
        .add_entity(EntityDraft {
            name: "seated".into(),
            position: [-3.2, GROUND, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(seated, car, Some("bench")).unwrap();
    (sim, car, seated)
}

#[test]
fn where_it_sits_is_weighed_as_it_sits() {
    // The lines from the threat to the seated body's eyes and chest must pass under the
    // wall's top where they enter it, and the one to a standing body's eyes over the ground
    // under the seat over the top where it leaves it: that body is in view then, whatever
    // its chest.
    let (sim, _, seated) = bench(None);
    let e = sim.world().entity(seated).unwrap();
    let c = e.character().unwrap();
    let body = sim
        .seated_body(seated)
        .expect("the bench has a cushion: its occupant has a seated body");
    let on_foot = Posture::default();
    let over_ground = [e.position[0], GROUND, e.position[2]];
    let standing = (
        on_foot.eye(over_ground, 0.0, c),
        on_foot.chest(over_ground, 0.0, c),
    );
    let under = [[THREAT_AT, body.eye], [THREAT_AT, body.chest]]
        .iter()
        .map(|[a, b]| height_at(*a, *b, WALL_NEAR_Z))
        .fold(f64::MIN, f64::max);
    let over = height_at(THREAT_AT, standing.0, WALL_FAR_Z);
    assert!(under < over, "a wall fits between {under} and {over}");
    let (sim, _, seated) = bench(Some(0.5 * (under + over)));
    let e = sim.world().entity(seated).unwrap().clone();
    let c = e.character().unwrap().clone();
    let posture = Posture::default();
    let threat = Threat {
        point: THREAT_AT,
        entity: None,
    };
    let ask = CoverAsk {
        me: Some(seated),
        feet: e.position,
        height_m: posture.collider_height(&c),
        chest_m: posture.chest([0.0; 3], 0.0, &c)[1],
        eye_m: posture.eye_height(&c),
        radius_m: c.radius_m,
        search_m: 15.0,
        threats: &[threat],
        friends: &[],
        concealment_weight: 0.5,
        towards: None,
        upright: posture.upright,
        seated: sim.seated_body(seated),
    };
    let here = |ask: &CoverAsk<'_>| {
        sim.cover(ask)
            .into_iter()
            .find(|point| point.source == CoverSource::Here)
    };
    let as_it_sits = here(&ask).expect("where it sits is a candidate");
    assert_eq!(as_it_sits.protection, 1.0, "{as_it_sits:?}");
    // Weighed as a standing body over the ground under the seat, it is in plain view.
    let as_standing = here(&CoverAsk {
        seated: None,
        ..ask
    })
    .expect("where it sits is a candidate");
    assert_eq!(as_standing.protection, 0.0, "{as_standing:?}");
}
