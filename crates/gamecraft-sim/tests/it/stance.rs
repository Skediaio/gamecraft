//! Stance, adjustable stance height, leaning and free look (`docs/design/stance.md`): the
//! ladder and its timing, the eye, the hit volume, the speed and the jump per stance, leaning
//! round a corner, free look, a low ceiling, the hash, and what is refused.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle};
use gamecraft_math::Portable;
use gamecraft_sim::stance::{LEAN_SHIFT_M, NOTCHES};
use gamecraft_sim::{DT, EventKind, Input, Sim, SimError, Stance};
use gamecraft_world::{
    Behaviour, Character, Component, EntityDraft, EntityId, GridHeights, Launcher, ShapeKind, Tags,
    Terrain, TerrainSource,
};

/// A character with a rifle: `dispersion_mrad` as given, no spread otherwise.
fn rifle(dispersion_mrad: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad,
        rate_s: 0.5,
        magazine: 5,
        reload_s: 2.0,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        sound_range_m: 400.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: None,
        penetrator: 1.0,
        tissue_depth_m: None,
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..Launcher::default()
    }
}

fn add_with(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    components: Vec<Component>,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "body".to_string(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

fn input(stance: Stance) -> Input {
    Input {
        stance,
        stance_height: stance.default_height(),
        ..Input::default()
    }
}

/// Steps until `ready` holds, at most `max` ticks; returns the ticks it took.
fn until(sim: &mut Sim, max: u32, mut ready: impl FnMut(&Sim) -> bool) -> u32 {
    for n in 0..max {
        if ready(sim) {
            return n;
        }
        sim.step(1);
    }
    assert!(ready(sim), "not ready after {max} ticks");
    max
}

fn arrived(sim: &Sim, id: EntityId, upright: f64) -> bool {
    sim.posture(id).is_some_and(|p| p.upright == upright)
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn the_ladder_has_nine_notches_in_three_stances() {
    assert_eq!(NOTCHES.len(), 9);
    assert_eq!(Stance::Prone.first_notch(), 0);
    assert_eq!(Stance::Crouch.first_notch(), 2);
    assert_eq!(Stance::Stand.first_notch(), 5);
    assert_eq!(Stance::Stand.default_notch(), 8, "standing tall");
    assert_eq!(Stance::Crouch.default_notch(), 3, "the middle crouch");
    assert_eq!(Stance::Prone.default_notch(), 1, "up on the elbows");
    assert_eq!(
        NOTCHES,
        [
            0.10,
            0.20,
            0.45,
            0.55,
            0.65,
            0.80,
            0.80 + 0.2 / 3.0,
            0.80 + 0.4 / 3.0,
            1.0
        ]
    );
    for (name, stance) in [
        ("stand", Stance::Stand),
        ("crouch", Stance::Crouch),
        ("prone", Stance::Prone),
    ] {
        assert_eq!(Stance::parse(name), Some(stance));
        assert_eq!(stance.name(), name);
    }
    assert_eq!(Stance::parse("sitting"), None);
}

#[test]
fn a_new_character_stands_tall_and_asks_for_nothing_else() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let posture = *sim.posture(a).unwrap();
    assert!(posture.is_default());
    assert_eq!(posture.stance(), Stance::Stand);
    assert_eq!(posture.stance_height(), 1.0);
    assert_eq!(posture.upright, 1.0);
    assert_eq!(posture.lean, 0.0);
    assert_eq!(sim.eye(a), Some([0.0, 1.65, 0.0]));
    assert_eq!(
        posture.capsule(pos(&sim, a), 0.0, &Character::default()),
        ([0.0, 0.3, 0.0], [0.0, 1.5, 0.0], 0.3),
        "the standing capsule is the one every world had"
    );
    assert_eq!(posture.speed_share(), 1.0);
    assert_eq!(posture.spread_share(), 1.0);
}

#[test]
fn a_crouch_takes_about_0_4_s_and_going_prone_about_1_2_s() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, input(Stance::Crouch)).unwrap();
    let ticks = until(&mut sim, 120, |s| arrived(s, a, NOTCHES[3]));
    let t = f64::from(ticks) * DT;
    assert!(
        (0.35..=0.45).contains(&t),
        "crouch after {t:.3} s ({ticks} ticks)"
    );
    assert_eq!(sim.posture(a).unwrap().stance(), Stance::Crouch);
    assert_eq!(sim.posture(a).unwrap().stance_height(), 0.5);
    sim.set_input(a, input(Stance::Stand)).unwrap();
    let up = until(&mut sim, 120, |s| arrived(s, a, 1.0));
    assert!(
        (0.35..=0.45).contains(&(f64::from(up) * DT)),
        "standing up again takes as long as sitting down"
    );
    sim.set_input(a, input(Stance::Prone)).unwrap();
    let ticks = until(&mut sim, 240, |s| arrived(s, a, NOTCHES[1]));
    let t = f64::from(ticks) * DT;
    assert!(
        (1.1..=1.3).contains(&t),
        "prone after {t:.3} s ({ticks} ticks)"
    );
    assert_eq!(sim.posture(a).unwrap().stance(), Stance::Prone);
    assert_eq!(sim.posture(a).unwrap().stance_height(), 1.0);
}

#[test]
fn a_change_mid_transition_is_followed_from_where_the_body_is() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Half way down to prone, stand up again: from where the body is, never a jump.
    sim.set_input(a, input(Stance::Prone)).unwrap();
    sim.step(20);
    let midway = sim.posture(a).unwrap().upright;
    assert!(
        midway > NOTCHES[1] && midway < 1.0,
        "still going down: {midway}"
    );
    sim.set_input(a, input(Stance::Stand)).unwrap();
    let mut last = midway;
    for _ in 0..120 {
        sim.step(1);
        let now = sim.posture(a).unwrap().upright;
        assert!(now >= last, "rising, never a step back: {now} after {last}");
        last = now;
        if now == 1.0 {
            break;
        }
    }
    assert_eq!(last, 1.0, "standing tall in the end");
    // Half way up to standing, back down to the lowest crouch.
    sim.set_input(a, input(Stance::Prone)).unwrap();
    sim.step(40);
    sim.set_input(
        a,
        Input {
            stance: Stance::Crouch,
            stance_height: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[2]));
    assert_eq!(sim.posture(a).unwrap().stance(), Stance::Crouch);
    assert_eq!(sim.posture(a).unwrap().stance_height(), 0.0);
    assert_eq!(sim.posture(a).unwrap().upright, NOTCHES[2]);
}

#[test]
fn the_eye_and_the_hit_volume_follow_the_notch() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let c = Character::default();
    // Standing, one notch down.
    sim.set_input(
        a,
        Input {
            stance: Stance::Stand,
            stance_height: 0.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 120, |s| arrived(s, a, NOTCHES[5]));
    let p = *sim.posture(a).unwrap();
    assert_eq!(p.stance(), Stance::Stand);
    assert_eq!(p.stance_height(), 0.0);
    assert!(near(p.upright, 0.8, 1e-12));
    assert!(near(sim.eye(a).unwrap()[1], 0.8 * 1.65, 1e-12));
    let (_, top, r) = p.capsule([0.0; 3], 0.0, &c);
    assert_eq!((r, top[1]), (0.3, f64::max(0.8 * 1.8 - 0.3, 0.3)));
    // Crouched, middle notch.
    sim.set_input(a, input(Stance::Crouch)).unwrap();
    until(&mut sim, 120, |s| arrived(s, a, NOTCHES[3]));
    assert_eq!(sim.posture(a).unwrap().stance_height(), 0.5);
    let p = *sim.posture(a).unwrap();
    assert!(near(sim.eye(a).unwrap()[1], 0.55 * 1.65, 1e-12));
    assert!(near(p.collider_height(&c), 0.55 * 1.8, 1e-12));
    // Prone: low, thin and lying along the facing.
    sim.set_input(a, input(Stance::Prone)).unwrap();
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[1]));
    let p = *sim.posture(a).unwrap();
    assert!(near(p.collider_height(&c), 0.36, 1e-12));
    let eye = sim.eye(a).unwrap();
    assert!(
        near(eye[1], 0.2 * 1.65, 1e-12),
        "the eye is 0.33 m up: {eye:?}"
    );
    assert!(
        near(eye[2], -(1.8 - 2.0 * 0.3), 1e-12),
        "1.2 m ahead of the feet"
    );
    assert_eq!(eye[0], 0.0);
    let (feet_end, head_end, r) = p.capsule([0.0; 3], 0.0, &c);
    assert!(
        near(r, 0.18, 1e-12),
        "a lying body is thinner than a standing one: {r}"
    );
    assert!(near(feet_end[1], 0.18, 1e-12) && feet_end[0] == 0.0 && feet_end[2] == 0.0);
    assert!(near(head_end[1], 0.18, 1e-12) && near(head_end[2], -1.2, 1e-12) && head_end[0] == 0.0);
}

#[test]
fn a_shot_over_a_prone_character_misses_where_it_hits_a_standing_one() {
    for (stance, hit) in [(Stance::Stand, true), (Stance::Prone, false)] {
        let mut world = flat_world(0.0);
        let target = add_character(&mut world, [0.0, 0.0, 0.0]);
        let shooter = add_with(
            &mut world,
            [0.0, 0.0, 10.0],
            vec![
                Component::Character(Character::default()),
                Component::Launcher(rifle(0.0)),
            ],
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(target, input(stance)).unwrap();
        until(&mut sim, 240, |s| {
            arrived(s, target, NOTCHES[stance.default_notch()])
        });
        sim.take_events();
        sim.set_input(
            shooter,
            Input {
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                fire: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(30);
        let hits: Vec<Option<EntityId>> = sim
            .take_events()
            .into_iter()
            .filter_map(|e| match e.kind {
                EventKind::Hit { target, .. } => Some(target),
                _ => None,
            })
            .collect();
        assert_eq!(hits.contains(&Some(target)), hit, "{stance:?}: {hits:?}");
    }
}

#[test]
fn crouched_is_slower_prone_crawls_and_neither_runs_nor_jumps() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let mut x = 0.0;
    for (stance, upright, share) in [
        (Stance::Stand, 1.0, 1.0),
        (Stance::Crouch, NOTCHES[3], 0.6),
        (Stance::Prone, NOTCHES[1], 0.25),
    ] {
        sim.set_input(
            a,
            Input {
                stance,
                stance_height: stance.default_height(),
                run: true,
                forward: 1.0,
                yaw_deg: 90.0,
                ..Input::default()
            },
        )
        .unwrap();
        until(&mut sim, 240, |s| arrived(s, a, upright));
        // Walk a second due west (yaw 90).
        sim.set_input(
            a,
            Input {
                stance,
                stance_height: stance.default_height(),
                forward: 1.0,
                yaw_deg: 90.0,
                ..Input::default()
            },
        )
        .unwrap();
        let from = pos(&sim, a)[0];
        sim.step(60);
        let walked = (pos(&sim, a)[0] - from).abs();
        assert!(
            near(walked, 1.6 * share, 1e-9),
            "{stance:?}: walked {walked} m in a second, not {}",
            1.6 * share
        );
        // Running changes nothing but standing.
        sim.set_input(
            a,
            Input {
                stance,
                stance_height: stance.default_height(),
                forward: 1.0,
                run: true,
                yaw_deg: 90.0,
                ..Input::default()
            },
        )
        .unwrap();
        let from = pos(&sim, a)[0];
        sim.step(60);
        let run = (pos(&sim, a)[0] - from).abs();
        let expected = if stance == Stance::Stand {
            5.0
        } else {
            1.6 * share
        };
        assert!(
            near(run, expected, 1e-9),
            "{stance:?}: ran {run} m, not {expected}"
        );
        x += walked;
    }
    let _ = x;
    // A jump needs the standing stance (once the body is in the stance it asked for).
    let cases = [
        (Stance::Stand, true),
        (Stance::Crouch, false),
        (Stance::Prone, false),
    ];
    for (stance, leaves) in cases {
        sim.set_input(a, input(stance)).unwrap();
        until(&mut sim, 240, |s| {
            arrived(s, a, NOTCHES[stance.default_notch()])
        });
        assert!(sim.body(a).unwrap().grounded, "{stance:?}: on the ground");
        sim.set_input(
            a,
            Input {
                jump: true,
                ..input(stance)
            },
        )
        .unwrap();
        sim.step(1);
        let body = *sim.body(a).unwrap();
        assert_eq!(body.velocity[1] > 0.0, leaves, "{stance:?}: jumps");
        until(&mut sim, 240, |s| s.body(a).is_some_and(|b| b.grounded));
    }
}

#[test]
fn leaning_moves_the_eye_and_the_shoulders_not_the_feet() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [1.0, 0.0, 2.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            lean: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 1.0)
    });
    assert_eq!(pos(&sim, a), [1.0, 0.0, 2.0], "the feet stay");
    let eye = sim.eye(a).unwrap();
    assert!(
        near(eye[0], 1.0 + LEAN_SHIFT_M, 1e-12),
        "the eye goes right: {eye:?}"
    );
    assert_eq!((eye[1], eye[2]), (1.65, 2.0));
    let (_, top, _) = sim
        .posture(a)
        .unwrap()
        .capsule(pos(&sim, a), 0.0, &Character::default());
    assert!(
        near(top[0], 1.0 + LEAN_SHIFT_M, 1e-12),
        "the shoulders lean: {top:?}"
    );
    // To the left.
    sim.set_input(
        a,
        Input {
            lean: -1.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == -1.0)
    });
    assert!(near(sim.eye(a).unwrap()[0], 1.0 - LEAN_SHIFT_M, 1e-12));
    assert_eq!(pos(&sim, a), [1.0, 0.0, 2.0]);
}

#[test]
fn lean_adjust_is_progressive_and_letting_go_returns_to_the_set_lean() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            lean_adjust: 1,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let one = sim.posture(a).unwrap().lean;
    assert!(one > 0.0 && one < 0.2, "a little after one tick: {one}");
    sim.step(1);
    let two = sim.posture(a).unwrap().lean;
    assert!(two > one && two < 0.4, "a little more each tick: {two}");
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 1.0)
    });
    // Held past the end: stays at 1.
    sim.step(5);
    assert_eq!(sim.posture(a).unwrap().lean, 1.0);
    // Let go: back to the set lean, 0 here.
    sim.set_input(a, Input::default()).unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 0.0)
    });
    // With a set lean of 0.5, holding left leans to -0.5, and letting go returns to 0.5.
    sim.set_input(
        a,
        Input {
            lean: 0.5,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 0.5)
    });
    sim.set_input(
        a,
        Input {
            lean: 0.5,
            lean_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == -0.5)
    });
    sim.set_input(
        a,
        Input {
            lean: 0.5,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 0.5)
    });
    assert_eq!(sim.posture(a).unwrap().lean, 0.5, "not to 0");
}

#[test]
fn a_lean_peeks_round_a_corner() {
    let mut world = flat_world(0.0);
    // A wall west of the character, from beside it to 3 m ahead.
    add_shape(
        &mut world,
        ShapeKind::Box,
        [1.8, 2.5, 3.0],
        [-1.1, 1.25, -1.5],
        0.0,
        true,
    );
    let a = add_character(&mut world, [0.2, 0.0, 0.0]);
    let enemy = add_character(&mut world, [-0.8, 0.0, -6.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(!sim.sees(a, enemy), "the wall is in the way");
    sim.set_input(
        a,
        Input {
            lean: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 60, |s| {
        s.posture(a).is_some_and(|p| p.lean == 1.0)
    });
    assert!(sim.sees(a, enemy), "leaning right, the corner is passed");
}

#[test]
fn free_look_turns_the_head_not_the_body_or_the_muzzle() {
    let mut world = flat_world(0.0);
    let a = add_with(
        &mut world,
        [0.0, 0.0, 0.0],
        vec![
            Component::Character(Character::default()),
            Component::Launcher(rifle(0.0)),
        ],
    );
    let enemy = add_character(&mut world, [8.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(
        !sim.sees(a, enemy),
        "east is outside the facing's field of view"
    );
    sim.set_input(
        a,
        Input {
            head_yaw_deg: -90.0,
            ..Input::default()
        },
    )
    .unwrap();
    let ticks = until(&mut sim, 120, |s| {
        s.posture(a).is_some_and(|p| p.head_yaw_deg == -90.0)
    });
    assert!(
        f64::from(ticks) * DT <= 0.3,
        "a quarter turn in {} ticks",
        ticks
    );
    assert!(sim.sees(a, enemy), "the head looks east");
    assert_eq!(pos(&sim, a), [0.0, 0.0, 0.0]);
    assert_eq!(
        sim.world().entity(a).unwrap().rotation_y_deg,
        0.0,
        "the body keeps facing north"
    );
    assert_eq!(
        sim.eye(a),
        Some([0.0, 1.65, 0.0]),
        "the muzzle is where it was"
    );
    assert_eq!(sim.looking_deg(a), Some(-90.0));
    // The limit clamps.
    sim.set_input(
        a,
        Input {
            head_yaw_deg: -150.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 120, |s| {
        s.posture(a).is_some_and(|p| p.head_yaw_deg == -100.0)
    });
    sim.set_input(
        a,
        Input {
            head_yaw_deg: 150.0,
            head_pitch_deg: 120.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| {
        let p = s.posture(a).unwrap();
        p.head_yaw_deg == 100.0 && p.head_pitch_deg == 89.0
    });
    // Less when prone, and the head comes back as far as it may.
    sim.set_input(
        a,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            head_yaw_deg: 150.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| {
        s.posture(a).is_some_and(|p| p.head_yaw_deg == 60.0)
    });
    sim.set_input(
        a,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            head_yaw_deg: 20.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| {
        s.posture(a).is_some_and(|p| p.head_yaw_deg == 20.0)
    });
    assert!(
        !sim.sees(a, enemy),
        "20 degrees right of north does not reach east"
    );
}

#[test]
fn stance_adjust_steps_one_notch_a_tick_and_clamps_at_both_ends() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            stance_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let asked = sim.input(a).unwrap();
    assert_eq!(
        (asked.stance, asked.stance_height),
        (Stance::Stand, 2.0 / 3.0)
    );
    until(&mut sim, 120, |s| arrived(s, a, NOTCHES[7]));
    // Still held: another notch every tick, down to the ground.
    sim.step(9);
    let asked = sim.input(a).unwrap();
    assert_eq!((asked.stance, asked.stance_height), (Stance::Prone, 0.0));
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[0]));
    sim.step(3);
    assert_eq!(
        sim.input(a).unwrap().stance_height,
        0.0,
        "no further than flat"
    );
    // Back up: clamps at standing tall.
    sim.set_input(
        a,
        Input {
            stance_adjust: 1,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(12);
    let asked = sim.input(a).unwrap();
    assert_eq!((asked.stance, asked.stance_height), (Stance::Stand, 1.0));
    until(&mut sim, 240, |s| arrived(s, a, 1.0));
}

#[test]
fn standing_up_under_a_low_ceiling_is_refused_until_there_is_room() {
    let mut world = flat_world(0.0);
    // A slab from 1.4 to 1.6 m over 4 by 4 m around the origin (a box stands on its position).
    add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 0.2, 4.0],
        [0.0, 1.4, 0.0],
        0.0,
        true,
    );
    let a = add_character(&mut world, [0.0, 0.0, 3.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Crawl under it.
    sim.set_input(
        a,
        Input {
            stance: Stance::Prone,
            stance_height: 1.0,
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[1]));
    until(&mut sim, 900, |s| pos(s, a)[2] < 0.0);
    sim.set_input(a, input(Stance::Prone)).unwrap();
    sim.step(30);
    assert!(
        pos(&sim, a)[2] <= 0.0 && pos(&sim, a)[2] > -0.5,
        "under the slab: {:?}",
        pos(&sim, a)
    );
    // Ask to stand: the head stops at the slab.
    sim.set_input(a, input(Stance::Stand)).unwrap();
    sim.step(120);
    let p = *sim.posture(a).unwrap();
    assert!(
        near(p.upright, 1.4 / 1.8, 1e-9),
        "the head stops at 1.4 m: {}",
        p.upright
    );
    assert_eq!(sim.input(a).unwrap().stance, Stance::Stand, "the ask stays");
    // Crawl out northwards: the body rises the moment there is room.
    sim.set_input(
        a,
        Input {
            stance: Stance::Stand,
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 900, |s| pos(s, a)[2] < -2.6);
    until(&mut sim, 240, |s| arrived(s, a, 1.0));
    assert!(pos(&sim, a)[2] < -2.4);
}

#[test]
fn prone_on_a_slope_keeps_the_body_on_the_ground() {
    let slope = 20.0_f64.to_radians().ptan() * 128.0;
    let mut world = flat_world(0.0);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 3,
            rows: 3,
            heights: GridHeights::from(vec![
                slope, slope, slope, 0.0, 0.0, 0.0, -slope, -slope, -slope,
            ]),
        },
        ..Default::default()
    });
    // The grid's first row is the north edge (z = -128), so the ground rises to the north.
    let a = add_character(&mut world, [3.0, 0.0, 20.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, input(Stance::Prone)).unwrap();
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[1]));
    sim.step(10);
    let feet = pos(&sim, a);
    let ground = sim.heights().unwrap().height_at(feet[0], feet[2]).unwrap();
    assert!(feet[1] >= ground, "never sunk: {feet:?} vs {ground}");
    // The rise of the slope under the head end (0.44 m), less the eye height (0.33 m), plus
    // the clearance the eye keeps over the ground.
    assert!(
        feet[1] - ground < 0.17,
        "the feet stay on the ground: {:?} is {:.3} over it",
        feet,
        feet[1] - ground
    );
    let eye = sim.eye(a).unwrap();
    let under_eye = sim.heights().unwrap().height_at(eye[0], eye[2]).unwrap();
    assert!(
        eye[1] > under_eye,
        "the head end is not buried: {eye:?} vs {under_eye}"
    );
}

#[test]
fn the_stance_state_is_hashed_only_when_it_is_not_the_default() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut plain = Sim::new(world.clone()).unwrap();
    let mut asking = Sim::new(world.clone()).unwrap();
    let mut crouched = Sim::new(world).unwrap();
    settle(&mut plain);
    settle(&mut asking);
    settle(&mut crouched);
    plain.set_input(a, Input::default()).unwrap();
    asking.set_input(a, input(Stance::Stand)).unwrap();
    crouched.set_input(a, input(Stance::Crouch)).unwrap();
    sim_step_all(&mut [&mut plain, &mut asking, &mut crouched], 5);
    assert_eq!(
        plain.state_hash(),
        asking.state_hash(),
        "asking for the default adds nothing"
    );
    assert_ne!(plain.state_hash(), crouched.state_hash());
    // Leaning and the head count too.
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut base = Sim::new(world.clone()).unwrap();
    let mut lean = Sim::new(world.clone()).unwrap();
    let mut head = Sim::new(world).unwrap();
    lean.set_input(
        a,
        Input {
            lean: 0.3,
            ..Input::default()
        },
    )
    .unwrap();
    head.set_input(
        a,
        Input {
            head_yaw_deg: 20.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim_step_all(&mut [&mut base, &mut lean, &mut head], 20);
    assert_ne!(base.state_hash(), lean.state_hash());
    assert_ne!(base.state_hash(), head.state_hash());
    // The same history gives the same hash.
    let mut w1 = flat_world(0.0);
    let c = add_character(&mut w1, [0.0, 0.0, 0.0]);
    let mut w2 = flat_world(0.0);
    let b = add_character(&mut w2, [0.0, 0.0, 0.0]);
    let mut first = Sim::new(w1).unwrap();
    let mut again = Sim::new(w2).unwrap();
    settle(&mut first);
    settle(&mut again);
    first.set_input(c, input(Stance::Crouch)).unwrap();
    again.set_input(b, input(Stance::Crouch)).unwrap();
    sim_step_all(&mut [&mut again, &mut first], 77);
    assert_eq!(again.state_hash(), first.state_hash());
}

fn sim_step_all(sims: &mut [&mut Sim], ticks: u32) {
    for _ in 0..ticks {
        for s in sims.iter_mut() {
            s.step(1);
        }
    }
}

#[test]
fn a_kept_body_keeps_its_posture_over_a_take_over() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, input(Stance::Prone)).unwrap();
    until(&mut sim, 240, |s| arrived(s, a, NOTCHES[1]));
    let mut changed = sim.world().clone();
    let e = changed.entity_mut(a).unwrap();
    e.name = "renamed".to_string();
    sim.replace_world(changed).unwrap();
    assert_eq!(sim.posture(a).unwrap().upright, NOTCHES[1]);
    assert_eq!(sim.input(a).unwrap().stance, Stance::Prone);
}

#[test]
fn prone_shoots_steadier_and_moving_shoots_worse() {
    /// The first shot's sideways deviation from the line of aim, milliradians (gravity does
    /// not touch it).
    fn miss(stance: Stance, walking: bool) -> f64 {
        let mut world = flat_world(0.0);
        world.environment.wind_speed_mps = 0.0;
        let a = add_with(
            &mut world,
            [0.0, 0.0, 0.0],
            vec![
                Component::Character(crate::common::at_rest(Character::default())),
                Component::Launcher(rifle(2.0)),
            ],
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(a, input(stance)).unwrap();
        until(&mut sim, 240, |s| {
            arrived(s, a, NOTCHES[stance.default_notch()])
        });
        sim.set_input(
            a,
            Input {
                stance,
                stance_height: stance.default_height(),
                forward: if walking { 1.0 } else { 0.0 },
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                fire: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        let v = sim.projectiles().first().unwrap().velocity;
        v[0].abs().patan2(-v[2]) * 1000.0
    }
    let standing = miss(Stance::Stand, false);
    let prone = miss(Stance::Prone, false);
    let walking = miss(Stance::Stand, true);
    assert!(standing > 0.0, "the shot is scattered: {standing}");
    assert!(
        (prone / standing - 0.5).abs() < 1e-4,
        "prone is half: {prone} vs {standing}"
    );
    assert!(
        (walking / standing - 1.5).abs() < 1e-4,
        "walking is half again: {walking} vs {standing}"
    );
}

#[test]
fn bad_posture_input_names_the_field() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let bad: [(&str, Input); 7] = [
        (
            "lean",
            Input {
                lean: f64::NAN,
                ..Input::default()
            },
        ),
        (
            "stance_height",
            Input {
                stance_height: f64::INFINITY,
                ..Input::default()
            },
        ),
        (
            "head_yaw_deg",
            Input {
                head_yaw_deg: f64::NEG_INFINITY,
                ..Input::default()
            },
        ),
        (
            "head_pitch_deg",
            Input {
                head_pitch_deg: f64::NAN,
                ..Input::default()
            },
        ),
        (
            "stance_adjust",
            Input {
                stance_adjust: 2,
                ..Input::default()
            },
        ),
        (
            "stance_adjust",
            Input {
                stance_adjust: -2,
                ..Input::default()
            },
        ),
        (
            "lean_adjust",
            Input {
                lean_adjust: 3,
                ..Input::default()
            },
        ),
    ];
    for (field, input) in bad {
        let err = sim.set_input(a, input).unwrap_err();
        match &err {
            SimError::BadInput(why) => assert!(why.contains(&format!("`{field}`")), "{why}"),
            other => panic!("{field}: {other:?}"),
        }
    }
    // The steps themselves are allowed, and out of range is clamped, not refused.
    sim.set_input(
        a,
        Input {
            lean: 7.0,
            stance_height: 4.0,
            head_pitch_deg: 200.0,
            head_yaw_deg: 400.0,
            stance_adjust: -1,
            lean_adjust: 1,
            ..Input::default()
        },
    )
    .unwrap();
    let stored = sim.input(a).unwrap().clone();
    assert_eq!((stored.lean, stored.stance_height), (1.0, 1.0));
    assert_eq!(stored.head_pitch_deg, 89.0);
    assert_eq!(stored.head_yaw_deg, 100.0);
    assert_eq!((stored.stance_adjust, stored.lean_adjust), (-1, 1));
}

#[test]
fn a_behaviour_keeps_the_stance_of_its_order_and_stands_without_one() {
    for (tags, stance) in [
        (vec!["stance:prone"], Stance::Prone),
        (vec![], Stance::Stand),
        (vec!["stance:sitting"], Stance::Stand),
    ] {
        let mut world = flat_world(0.0);
        let a = add_with(
            &mut world,
            [0.0, 0.0, 0.0],
            vec![
                Component::Character(Character::default()),
                Component::Behaviour(Behaviour::default()),
                Component::Tags(Tags {
                    tags: tags.iter().map(|t| t.to_string()).collect(),
                }),
            ],
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.step(120);
        assert_eq!(sim.input(a).unwrap().stance, stance, "{tags:?}");
        assert_eq!(sim.posture(a).unwrap().stance(), stance, "{tags:?}");
    }
}
