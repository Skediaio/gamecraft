//! Taking a rigid body in the hands and throwing it (`gamecraft_sim::throw`,
//! `docs/design/physics.md`, *Pick up and throw*): a press of `interact` takes the light body
//! the character reaches and faces, in front of it, meeting nothing; a tap of the primary
//! action throws at the minimum speed, a full charge at the maximum, along the look raised by
//! the bias, and the body lands where the arc says; too heavy, too far, behind, jointed or
//! without the block are refusals that say why; a second press puts the body down; a command
//! on a held body is refused, a command that changes it frees it, a character that loses its
//! block lets go; and the state hash moves only while a body is in somebody's hands.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{add_character_with, flat_world, pos, settle};
use gamecraft_math::{DQuat, DVec3, Portable, deg_to_rad};
use gamecraft_sim::{DT, EventKind, GRAVITY_MPS2, Input, Sim, SimError, Thrown, arc};
use gamecraft_world::joint::Fixed;
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Joint, JointKind, Shape, ShapeKind, Tags,
    Throw,
};

/// The thrower's block: 20 kg at most, 5 to 18 m/s over a second, 10 degrees up.
fn thrower() -> Character {
    Character {
        throw: Some(Throw::new(20.0, 5.0, 18.0, 1.0, 10.0)),
        ..Character::default()
    }
}

/// A ball (a sphere of `diameter_m`) with a body of `mass_kg`, its base at `position`.
fn ball(
    world: &mut gamecraft_world::World,
    name: &str,
    diameter_m: f64,
    mass_kg: f64,
    position: [f64; 3],
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [diameter_m; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A yard: flat ground, a thrower at the origin facing north, a ball of 10 kg and 0.4 m at
/// (0.3, 0, -0.8), settled. The simulation and the two ids.
fn yard(character: Character) -> (Sim, EntityId, EntityId) {
    let mut world = flat_world(0.0);
    let hero = add_character_with(&mut world, [0.0, 0.0, 0.0], character);
    let ball = ball(&mut world, "Ball", 0.4, 10.0, [0.3, 0.0, -0.8]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.take_events();
    (sim, hero, ball)
}

/// Presses `interact` (a press: one tick on, one tick off).
fn press(sim: &mut Sim, hero: EntityId) {
    sim.set_input(
        hero,
        Input {
            interact: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
}

/// The events of the ticks stepped since the last look.
fn kinds(sim: &mut Sim) -> Vec<EventKind> {
    sim.take_events()
        .into_iter()
        .map(|event| event.kind)
        .collect()
}

/// The centre of the collider of the body `id` as the physics holds it.
fn centre(sim: &Sim, id: EntityId, radius_m: f64) -> [f64; 3] {
    let pose = sim.physics().pose(id).unwrap();
    (DVec3::from_array(pose.position)
        + DQuat::from_array(pose.rotation) * DVec3::new(0.0, radius_m, 0.0))
    .to_array()
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    (a[0] - b[0]).abs() <= tolerance
        && (a[1] - b[1]).abs() <= tolerance
        && (a[2] - b[2]).abs() <= tolerance
}

fn refusal(result: Result<impl Sized, SimError>) -> String {
    match result {
        Ok(_) => panic!("it was not refused"),
        Err(SimError::Throw(why)) => why,
        Err(other) => panic!("another error: {other}"),
    }
}

#[test]
fn a_press_takes_the_light_ball_in_front_of_the_character_where_it_meets_nothing() {
    let (mut sim, hero, ball) = yard(thrower());
    let before = sim.state_hash();
    assert_eq!(sim.holding(hero), None);
    assert_eq!(sim.reachable_body(hero), Some(ball));
    press(&mut sim, hero);
    // The event, the holding, and the ball at chest height, 0.60 m ahead: the capsule's
    // radius, `HOLD_AHEAD_M` and the ball's own radius (where the arms hold it, since
    // 2026-12-19; 0.75 m before).
    let events = kinds(&mut sim);
    assert!(
        events.contains(&EventKind::PickedUp {
            who: hero,
            target: ball
        }),
        "{events:?}"
    );
    let held = sim.holding(hero).unwrap();
    assert_eq!(held.body, ball);
    assert_eq!((held.ticks, held.charge, held.speed_mps), (0, 0.0, 5.0));
    assert_eq!(sim.holder_of(ball), Some(hero));
    assert!(close(centre(&sim, ball, 0.2), [0.0, 1.25, -0.6], 1e-9));
    assert_eq!(sim.rigid_body(ball).unwrap().velocity_mps, [0.0; 3]);
    assert_ne!(
        sim.state_hash(),
        before,
        "the hands are state: the hash moved"
    );
    // It stays there: not falling, though nothing is under it.
    for _ in 0..120 {
        sim.step(1);
        assert!(close(centre(&sim, ball, 0.2), [0.0, 1.25, -0.6], 1e-9));
        assert_eq!(sim.rigid_body(ball).unwrap().velocity_mps, [0.0; 3]);
    }
    // The character walks east and the ball goes along, in front of it.
    sim.set_input(
        hero,
        Input {
            forward: 1.0,
            yaw_deg: -90.0,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        sim.step(1);
        let hero_at = pos(&sim, hero);
        let ball_at = centre(&sim, ball, 0.2);
        assert!(
            (ball_at[0] - hero_at[0] - 0.6).abs() < 0.05
                && (ball_at[1] - 1.25).abs() < 1e-9
                && (ball_at[2] - hero_at[2]).abs() < 0.02,
            "{hero_at:?} {ball_at:?}"
        );
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_tap_throws_at_the_minimum_speed_a_full_charge_at_the_maximum_along_the_biased_look() {
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    kinds(&mut sim);
    // Held for 30 ticks: half a charge, 11.5 m/s.
    sim.set_input(
        hero,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    for tick in 1..=30_u32 {
        sim.step(1);
        assert_eq!(sim.holding(hero).unwrap().ticks, tick);
    }
    let held = sim.holding(hero).unwrap();
    assert!((held.charge - 0.5).abs() < 1e-12 && (held.speed_mps - 11.5).abs() < 1e-12);
    // Not thrown yet: the primary action is still held.
    assert!(kinds(&mut sim).is_empty());
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    let EventKind::Thrown {
        who,
        target,
        speed_mps,
    } = events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!((who, target), (hero, ball));
    assert!((speed_mps - 11.5).abs() < 1e-9, "{speed_mps}");
    assert_eq!(sim.holding(hero), None);
    assert_eq!(sim.holder_of(ball), None);
    // The velocity the physics holds after one step: the throw's, less a tick of gravity.
    let velocity = sim.rigid_body(ball).unwrap().velocity_mps;
    let (sin, cos) = deg_to_rad(10.0).psin_cos();
    let expected = [0.0, 11.5 * sin, -11.5 * cos];
    assert!(
        (velocity[0] - expected[0]).abs() < 1e-9
            && (velocity[1] + GRAVITY_MPS2 * DT - expected[1]).abs() < 1e-9
            && (velocity[2] - expected[2]).abs() < 1e-9,
        "{velocity:?} {expected:?}"
    );

    // A tap: one tick of the action is the minimum speed and a sixtieth of the range.
    let (mut sim, hero, _ball) = yard(thrower());
    press(&mut sim, hero);
    kinds(&mut sim);
    sim.set_input(
        hero,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    let EventKind::Thrown { speed_mps, .. } = events[0] else {
        panic!("{events:?}");
    };
    assert!(
        (speed_mps - (5.0 + 13.0 / 60.0)).abs() < 1e-9,
        "{speed_mps}"
    );

    // A full charge: 60 ticks held is the maximum speed; more ticks change nothing.
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    kinds(&mut sim);
    sim.set_input(
        hero,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(90);
    assert_eq!(sim.holding(hero).unwrap().ticks, 90);
    assert!((sim.holding(hero).unwrap().charge - 1.0).abs() < 1e-12);
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    let EventKind::Thrown {
        speed_mps, target, ..
    } = events[0]
    else {
        panic!("{events:?}");
    };
    assert_eq!(target, ball);
    assert!((speed_mps - 18.0).abs() < 1e-9, "{speed_mps}");
}

#[test]
fn a_thrown_ball_lands_where_the_arc_says_and_the_arc_starts_in_the_hands() {
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    kinds(&mut sim);
    // Aim 20 degrees up: with the bias the throw leaves 30 degrees up at the full charge.
    sim.set_input(
        hero,
        Input {
            pitch_deg: 20.0,
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(60);
    let points = sim.throw_arc(hero).unwrap();
    let from = [0.0, 1.25, -0.6];
    assert!(close(points[0], from, 1e-9));
    assert!(points.len() > 10);
    let end = *points.last().unwrap();
    assert!((end[1] - 0.2).abs() < 1e-9, "{end:?}");
    sim.set_input(
        hero,
        Input {
            pitch_deg: 20.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert!(sim.throw_arc(hero).is_none());
    // Where it first meets the ground, interpolated between the two ticks as the arc does.
    let mut previous = centre(&sim, ball, 0.2);
    let mut landing = None;
    for _ in 0..240 {
        sim.step(1);
        let now = centre(&sim, ball, 0.2);
        if now[1] - 0.2 <= 0.0 {
            let above = previous[1] - 0.2;
            let below = 0.2 - now[1];
            let share = above / (above + below);
            landing = Some([
                previous[0] + (now[0] - previous[0]) * share,
                0.2,
                previous[2] + (now[2] - previous[2]) * share,
            ]);
            break;
        }
        previous = now;
    }
    let landing = landing.expect("it lands");
    assert!(
        close(landing, end, 0.02),
        "landed at {landing:?}, the arc ends at {end:?}"
    );
    // The same arc from the pure function.
    let (sin, cos) = deg_to_rad(30.0).psin_cos();
    let again = arc(from, [0.0, 18.0 * sin, -18.0 * cos], 0.2, &|_, _| Some(0.0));
    assert_eq!(again.last().unwrap(), points.last().unwrap());
}

#[test]
fn too_heavy_too_far_behind_jointed_or_without_the_block_are_refused_saying_why() {
    let mut world = flat_world(0.0);
    let hero = add_character_with(&mut world, [0.0, 0.0, 0.0], thrower());
    let light = ball(&mut world, "Light", 0.4, 10.0, [0.3, 0.0, -0.8]);
    let heavy = ball(&mut world, "Heavy", 0.6, 30.0, [-0.4, 0.0, -0.9]);
    let far = ball(&mut world, "Far", 0.4, 1.0, [0.0, 0.0, -3.5]);
    let behind = ball(&mut world, "Behind", 0.4, 1.0, [0.0, 0.0, 1.0]);
    let tied = world
        .add_entity(EntityDraft {
            name: "Tied".into(),
            position: [0.5, 0.0, -0.7],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [0.4; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
                Component::Joint(Joint::to_world(JointKind::Fixed(Fixed::default()))),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // The nearest body that may be taken is the light one.
    assert_eq!(sim.reachable_body(hero), Some(light));
    let why = refusal(sim.pick_up(hero, Some(heavy)));
    assert!(
        why.contains("30 kg") && why.contains("20 kg") && why.contains("max_mass_kg"),
        "{why}"
    );
    let why = refusal(sim.pick_up(hero, Some(far)));
    assert!(why.contains("reach") && why.contains("2 m"), "{why}");
    let why = refusal(sim.pick_up(hero, Some(behind)));
    assert!(why.contains("not in front"), "{why}");
    let why = refusal(sim.pick_up(hero, Some(tied)));
    assert!(why.contains("joint"), "{why}");
    assert_eq!(sim.holding(hero), None);
    // Already in another's hands.
    let mut world = sim.world().clone();
    let other = add_character_with(&mut world, [2.0, 0.0, 0.0], thrower());
    sim.replace_world(world).unwrap();
    settle(&mut sim);
    assert!(sim.pick_up(hero, Some(light)).unwrap());
    let why = refusal(sim.pick_up(other, Some(light)));
    assert!(why.contains("already in the hands"), "{why}");
    let why = refusal(sim.pick_up(hero, Some(tied)));
    assert!(why.contains("already holds"), "{why}");
    // Without the block a character takes nothing, and nothing is refused by a press.
    let mut plain = yard(Character::default());
    let (plain_hero, plain_ball) = (plain.1, plain.2);
    assert_eq!(plain.0.reachable_body(plain_hero), None);
    let why = refusal(plain.0.pick_up(plain_hero, Some(plain_ball)));
    assert!(why.contains("no `throw` block"), "{why}");
    press(&mut plain.0, plain_hero);
    assert_eq!(plain.0.holding(plain_hero), None);
    assert!(kinds(&mut plain.0).is_empty());
}

#[test]
fn nothing_in_reach_does_nothing_and_a_second_press_puts_the_body_down() {
    let mut world = flat_world(0.0);
    let hero = add_character_with(&mut world, [0.0, 0.0, 0.0], thrower());
    let far = ball(&mut world, "Far", 0.4, 10.0, [0.0, 0.0, -6.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(!sim.pick_up(hero, None).unwrap());
    press(&mut sim, hero);
    assert_eq!(sim.holding(hero), None);
    assert!(kinds(&mut sim).is_empty());
    assert!(
        close(pos(&sim, far), [0.0, 0.0, -6.0], 1e-3),
        "{:?}",
        pos(&sim, far)
    );
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());

    // Put down: the ball falls from the hands to the ground and meets it again.
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    assert!(sim.holding(hero).is_some());
    kinds(&mut sim);
    press(&mut sim, hero);
    let events = kinds(&mut sim);
    assert!(
        events.contains(&EventKind::PutDown {
            who: hero,
            target: ball
        }),
        "{events:?}"
    );
    assert_eq!(sim.holding(hero), None);
    // Still in front, a tick of falling lower.
    assert!(close(centre(&sim, ball, 0.2), [0.0, 1.25, -0.6], 0.01));
    for _ in 0..60 {
        sim.step(1);
    }
    assert!((centre(&sim, ball, 0.2)[1] - 0.2).abs() < 1e-3);
    // And it is taken again.
    assert_eq!(sim.reachable_body(hero), Some(ball));
}

#[test]
fn a_command_on_a_held_body_is_refused_and_a_command_that_changes_it_frees_it() {
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    let why = refusal(sim.impulse_body(ball, [0.0, 60.0, -20.0], [0.0; 3], None));
    assert!(
        why.contains("in the hands") && why.contains("body.throw"),
        "{why}"
    );
    let why = refusal(sim.set_body_velocity(ball, [0.0; 3], [0.0; 3]));
    assert!(why.contains("in the hands"), "{why}");
    let why = refusal(sim.teleport_body(ball, Some([1.0, 0.0, 1.0]), None));
    assert!(why.contains("in the hands"), "{why}");
    // A change that touches another entity leaves the ball in the hands.
    let mut world = sim.world().clone();
    world
        .entity_mut(hero)
        .unwrap()
        .set_component(Component::Tags(Tags {
            tags: vec!["hero".into()],
        }));
    sim.replace_world(world).unwrap();
    assert_eq!(sim.holding(hero).unwrap().body, ball);
    assert!(close(centre(&sim, ball, 0.2), [0.0, 1.25, -0.6], 1e-9));
    // A change that moves the ball frees it where the world puts it.
    let mut world = sim.world().clone();
    world.entity_mut(ball).unwrap().position = [3.0, 0.0, 3.0];
    sim.replace_world(world).unwrap();
    let events = kinds(&mut sim);
    assert!(
        events.contains(&EventKind::PutDown {
            who: hero,
            target: ball
        }),
        "{events:?}"
    );
    assert_eq!(sim.holding(hero), None);
    assert_eq!(pos(&sim, ball), [3.0, 0.0, 3.0]);
    sim.impulse_body(ball, [0.0, 60.0, -20.0], [0.0; 3], None)
        .unwrap();
    // A character whose block a change takes away lets go.
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    let mut world = sim.world().clone();
    let plain = Character {
        throw: None,
        ..Character::default()
    };
    world
        .entity_mut(hero)
        .unwrap()
        .set_component(Component::Character(plain));
    sim.replace_world(world).unwrap();
    assert_eq!(sim.holding(hero), None);
    // The ball meets the world again: it falls.
    for _ in 0..60 {
        sim.step(1);
    }
    assert!(
        (centre(&sim, ball, 0.2)[1] - 0.2).abs() < 1e-3,
        "{:?} {:?} {:?}",
        centre(&sim, ball, 0.2),
        sim.rigid_body(ball).unwrap().velocity_mps,
        sim.problems()
    );
}

#[test]
fn a_walking_throw_carries_the_thrower_s_motion() {
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    kinds(&mut sim);
    sim.set_input(
        hero,
        Input {
            forward: 1.0,
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    let walking = sim.body(hero).unwrap().velocity;
    assert!(walking[2] < -1.0, "{walking:?}");
    sim.set_input(
        hero,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    let EventKind::Thrown { speed_mps, .. } = events[0] else {
        panic!("{events:?}");
    };
    assert!(speed_mps > 11.5 + 1.0, "{speed_mps}");
    let thrown = sim.throw_body(ball, None);
    // It is in nobody's hands now.
    assert!(thrown.is_err());
}

#[test]
fn body_throw_and_body_put_down_are_the_commands() {
    let (mut sim, hero, ball) = yard(thrower());
    assert!(sim.pick_up(hero, None).unwrap());
    let thrown: Thrown = sim.throw_body(ball, Some(0.25)).unwrap();
    assert_eq!((thrown.who, thrown.body), (hero, ball));
    assert!((thrown.speed_mps - 8.25).abs() < 1e-9, "{thrown:?}");
    assert!(close(thrown.from, [0.0, 1.25, -0.6], 1e-9));
    assert_eq!(sim.holding(hero), None);
    // A full throw by default.
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    let thrown = sim.throw_body(ball, None).unwrap();
    assert!((thrown.speed_mps - 18.0).abs() < 1e-9);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    assert_eq!(sim.put_down(ball).unwrap(), hero);
    assert_eq!(sim.holding(hero), None);
    assert_eq!(sim.holder_of(ball), None);
    let why = refusal(sim.put_down(ball));
    assert!(why.contains("nobody's hands"), "{why}");
}

#[test]
fn a_block_nobody_uses_moves_nobody_and_the_hands_are_state_only_while_they_hold() {
    // A world with the block and one without walk alike while nobody takes anything: the
    // same places all along (the block is data of the document; the hands add nothing to
    // the hash while they are empty).
    let (mut with, with_hero, _) = yard(thrower());
    let (mut without, without_hero, _) = yard(Character::default());
    for _ in 0..120 {
        with.set_input(
            with_hero,
            Input {
                forward: 1.0,
                ..Input::default()
            },
        )
        .unwrap();
        without
            .set_input(
                without_hero,
                Input {
                    forward: 1.0,
                    ..Input::default()
                },
            )
            .unwrap();
        with.step(1);
        without.step(1);
        assert_eq!(pos(&with, with_hero), pos(&without, without_hero));
        assert_eq!(with.holding(with_hero), None);
    }
    // Holding a body is state: two runs that hold alike hash alike, and differ from one
    // that holds nothing; the charge is state too.
    let (mut a, hero_a, ball_a) = yard(thrower());
    let (mut b, hero_b, ball_b) = yard(thrower());
    assert!(a.pick_up(hero_a, Some(ball_a)).unwrap());
    assert!(b.pick_up(hero_b, Some(ball_b)).unwrap());
    a.step(10);
    b.step(10);
    assert_eq!(a.state_hash(), b.state_hash());
    let (mut c, _, _) = yard(thrower());
    c.step(10);
    assert_ne!(a.state_hash(), c.state_hash());
    let at_rest = a.state_hash();
    a.set_input(
        hero_a,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    a.step(10);
    assert_ne!(a.state_hash(), b.state_hash());
    assert_ne!(a.state_hash(), at_rest);
}

#[test]
fn the_same_run_twice_hashes_alike_to_the_end_of_a_throw() {
    fn run() -> (u64, [f64; 3]) {
        let (mut sim, hero, ball) = yard(thrower());
        press(&mut sim, hero);
        sim.set_input(
            hero,
            Input {
                pitch_deg: 5.0,
                fire: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(45);
        sim.set_input(
            hero,
            Input {
                pitch_deg: 5.0,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(180);
        (sim.state_hash(), centre(&sim, ball, 0.2))
    }
    assert_eq!(run(), run());
}

/// A carrier that fumbles: the thrower's block, and a jump or a bump of 3 m/s makes it let
/// go of what it holds (`Throw::drop_on_jump`, `Throw::drop_on_bump_mps`).
fn fumbler(bump_mps: f64) -> Character {
    Character {
        throw: Some(Throw {
            drop_on_jump: Some(true),
            drop_on_bump_mps: Some(bump_mps),
            ..thrower().throw.unwrap()
        }),
        ..Character::default()
    }
}

/// A lane: the hero at the origin with `carrier`'s block, facing north, a runner with the
/// default character `gap` metres from it (north of it, in front, or south of it, behind), and
/// the ball at (0.3, 0, -0.8), settled. The simulation and the three ids.
fn lane(carrier: Character, gap: f64, behind: bool) -> (Sim, EntityId, EntityId, EntityId) {
    let mut world = flat_world(0.0);
    let hero = add_character_with(&mut world, [0.0, 0.0, 0.0], carrier);
    let runner = add_character_with(
        &mut world,
        [0.0, 0.0, if behind { gap } else { -gap }],
        Character::default(),
    );
    let ball = ball(&mut world, "Ball", 0.4, 10.0, [0.3, 0.0, -0.8]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.take_events();
    (sim, hero, runner, ball)
}

/// Makes the runner run straight at the hero.
fn charge(sim: &mut Sim, runner: EntityId, behind: bool, run: bool) {
    sim.set_input(
        runner,
        Input {
            forward: 1.0,
            yaw_deg: if behind { 0.0 } else { 180.0 },
            run,
            ..Input::default()
        },
    )
    .unwrap();
}

/// Steps until the hero puts the ball down, and says the tick; `None` when it never does
/// within `ticks`.
fn dropped_at(sim: &mut Sim, hero: EntityId, ball: EntityId, ticks: u64) -> Option<i64> {
    for tick in 1..=ticks {
        sim.step(1);
        if kinds(sim).contains(&EventKind::PutDown {
            who: hero,
            target: ball,
        }) {
            return Some(i64::try_from(tick).unwrap_or(i64::MAX));
        }
    }
    None
}

#[test]
fn a_carrier_that_jumps_drops_what_it_holds_when_its_block_says_so() {
    // With the block's word: the ball leaves the hands on the tick of the jump, where they
    // are, and falls to the ground.
    let (mut sim, hero, ball) = yard(fumbler(3.0));
    press(&mut sim, hero);
    assert_eq!(sim.holding(hero).map(|held| held.body), Some(ball));
    sim.set_input(
        hero,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    assert!(
        events.contains(&EventKind::PutDown {
            who: hero,
            target: ball
        }),
        "{events:?}"
    );
    assert_eq!(sim.holding(hero), None);
    assert_eq!(sim.holder_of(ball), None);
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(120);
    let at = centre(&sim, ball, 0.2);
    assert!(
        (at[1] - 0.2).abs() < 0.02,
        "the ball did not come to rest: {at:?}"
    );
    // Without the block's word the carrier keeps the ball through its jump.
    let (mut sim, hero, ball) = yard(thrower());
    press(&mut sim, hero);
    sim.set_input(
        hero,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    let events = kinds(&mut sim);
    assert!(
        !events.contains(&EventKind::PutDown {
            who: hero,
            target: ball
        }),
        "{events:?}"
    );
    assert_eq!(sim.holding(hero).map(|held| held.body), Some(ball));
}

#[test]
fn a_carrier_that_is_run_into_drops_what_it_holds_above_the_block_s_speed() {
    let default = Character::default();
    // The lane's ball is 0.4 m across (`ball`): its radius is 0.2.
    let (run, radius, ball_radius) = (default.run_speed_mps, default.radius_m, 0.2);
    assert!(
        run > 3.5,
        "the default run is {run} m/s: a run would never be a bump"
    );
    // In front: the hero holds the ball where it lies, in front of it, and a runner comes
    // south at a run from three metres away. Characters do not collide with each other, but
    // the runner's capsule is stopped by the held ball: the charge counts from the tick the
    // runner's disc touches the ball round the held body (its radius and the touch), on a
    // course at the hero.
    let (mut sim, hero, runner, ball) = lane(fumbler(3.0), 3.0, false);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    let held = sim.world().entity(ball).unwrap().position;
    let reach = radius + ball_radius + gamecraft_sim::throw::BUMP_TOUCH_M;
    let along = reach * reach - held[0] * held[0];
    assert!(along > 0.0, "the ball is not in the runner's way: {held:?}");
    let touch: i64 = ((3.0 + held[2] - along.sqrt()) / (run * DT)).ceil() as i64;
    charge(&mut sim, runner, false, true);
    let tick = dropped_at(&mut sim, hero, ball, 90).expect("the runner never made the hero fumble");
    assert_eq!(
        tick, touch,
        "the drop is on the tick the runner touches the ball round the held body (held at \
         {held:?}, reach {reach})"
    );
    assert_eq!(sim.holding(hero), None);

    // From behind: nothing in between, so the charge counts from the tick the two capsules
    // touch, and the runner goes on through the hero.
    let (mut sim, hero, runner, ball) = lane(fumbler(3.0), 3.0, true);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    let touch: i64 =
        ((3.0 - 2.0 * radius - gamecraft_sim::throw::BUMP_TOUCH_M) / (run * DT)).ceil() as i64;
    charge(&mut sim, runner, true, true);
    let tick = dropped_at(&mut sim, hero, ball, 90).expect("the runner never made the hero fumble");
    assert_eq!(tick, touch, "the drop is on the tick the capsules touch");
    assert_eq!(sim.holding(hero), None);

    // A walk is no bump: the walker goes through the hero, who holds on to the ball.
    let (mut sim, hero, walker, ball) = lane(fumbler(3.0), 3.0, true);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    charge(&mut sim, walker, true, false);
    assert_eq!(dropped_at(&mut sim, hero, ball, 120), None);
    assert!(sim.holding(hero).is_some());

    // Above the block's speed a run is no bump either.
    let (mut sim, hero, runner, ball) = lane(fumbler(run + 1.0), 3.0, true);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    charge(&mut sim, runner, true, true);
    assert_eq!(dropped_at(&mut sim, hero, ball, 120), None);
    assert!(sim.holding(hero).is_some());

    // Only the charger's motion counts: a carrier that runs into somebody keeps what it
    // holds. The hero holds the ball and runs north; the runner stands a metre ahead.
    let (mut sim, hero, stander, ball) = lane(fumbler(3.0), 1.0, false);
    assert!(sim.pick_up(hero, Some(ball)).unwrap());
    charge(&mut sim, hero, true, true);
    assert!(sim.holding(stander).is_none());
    assert_eq!(dropped_at(&mut sim, hero, ball, 60), None);
    assert!(
        sim.holding(hero).is_some(),
        "the hero dropped the ball by running"
    );
}

#[test]
fn a_bump_speed_out_of_range_is_refused_naming_the_field() {
    let mut world = flat_world(0.0);
    let error = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0; 3],
            components: vec![Component::Character(Character {
                throw: Some(Throw {
                    drop_on_bump_mps: Some(0.1),
                    ..Throw::default()
                }),
                ..Character::default()
            })],
            ..EntityDraft::default()
        })
        .expect_err("a bump of 0.1 m/s was accepted");
    let error = error.to_string();
    assert!(
        error.contains("character.throw.drop_on_bump_mps")
            && error.contains("0.5 to 30 metres per second"),
        "{error}"
    );
}
