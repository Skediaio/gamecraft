//! The walking pace (`docs/design/stance.md`, *The pace*): a share of the walking speed set
//! by the input, moved in steps along a ladder; `run` overrides it and the stance's share
//! multiplies it; a slower pace shoots steadier and takes fewer steps; it is hashed only when
//! it is not the default; and what is refused.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, pos, settle, walk};
use gamecraft_math::Portable;
use gamecraft_sim::pace::{DEFAULT, SLOWEST, STEPS};
use gamecraft_sim::sound::footstep_level_db;
use gamecraft_sim::stance::NOTCHES;
use gamecraft_sim::{DT, EventKind, Input, Sim, SimError, SoundKind, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, Sound, World,
};

const TOL: f64 = 1e-9;

fn character() -> Character {
    crate::common::at_rest(Character::default())
}

/// How far `id` went between two calls: its position before, then after `ticks`.
fn gone(sim: &mut Sim, id: EntityId, ticks: u32) -> f64 {
    let [x0, _, z0] = pos(sim, id);
    sim.step(ticks);
    let [x1, _, z1] = pos(sim, id);
    let (dx, dz) = (x1 - x0, z1 - z0);
    (dx * dx + dz * dz).sqrt()
}

fn with_pace(pace: f64) -> Input {
    Input { pace, ..walk(0.0) }
}

#[test]
fn a_character_at_half_pace_covers_half_the_distance_of_one_at_the_whole_walk() {
    let mut world = flat_world(0.0);
    let full = add_character(&mut world, [0.0, 0.0, 0.0]);
    let half = add_character(&mut world, [200.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(full, walk(0.0)).unwrap();
    sim.set_input(half, with_pace(0.5)).unwrap();
    sim.step(600);
    let walk_speed = character().walk_speed_mps;
    // Closed form: speed times time, no inertia.
    let [_, y, z] = pos(&sim, full);
    assert!(
        (z + walk_speed * 600.0 * DT).abs() < TOL,
        "the whole walk: z {z}"
    );
    assert!(y.abs() < TOL, "on the ground: y {y}");
    let [_, y, z] = pos(&sim, half);
    assert!(
        (z + 0.5 * walk_speed * 600.0 * DT).abs() < TOL,
        "half the pace: z {z}"
    );
    assert!(y.abs() < TOL, "on the ground: y {y}");
    // Each step of the ladder, over the same ticks.
    for pace in STEPS {
        let mut world = flat_world(0.0);
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(a, with_pace(pace)).unwrap();
        sim.step(600);
        let [_, _, z] = pos(&sim, a);
        assert!(
            (z + pace * walk_speed * 600.0 * DT).abs() < TOL,
            "pace {pace}: z {z}"
        );
    }
}

#[test]
fn pace_adjust_steps_a_ladder_step_a_tick_and_clamps_at_both_ends() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(a, Input::default()).unwrap();
    assert_eq!(
        sim.input(a).unwrap().pace,
        DEFAULT,
        "the whole walk by default"
    );
    sim.set_input(
        a,
        Input {
            pace_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    for expected in [0.75, 0.5, SLOWEST] {
        sim.step(1);
        assert_eq!(sim.input(a).unwrap().pace, expected, "one step a tick");
    }
    // Still held: no further than the slowest step.
    sim.step(5);
    assert_eq!(sim.input(a).unwrap().pace, SLOWEST);
    // Back up from where it is (a new record says its own pace: the step keeps it), as far as
    // the whole walk.
    let bottom = sim.input(a).unwrap().pace;
    assert_eq!(bottom, SLOWEST);
    sim.set_input(
        a,
        Input {
            pace: bottom,
            pace_adjust: 1,
            ..Input::default()
        },
    )
    .unwrap();
    for expected in [0.5, 0.75, DEFAULT, DEFAULT, DEFAULT] {
        sim.step(1);
        assert_eq!(sim.input(a).unwrap().pace, expected);
    }
    // 0 stops it where it is.
    sim.set_input(
        a,
        Input {
            pace: 0.5,
            pace_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.input(a).unwrap().pace, SLOWEST);
    sim.set_input(
        a,
        Input {
            pace: 0.5,
            pace_adjust: 0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(30);
    assert_eq!(sim.input(a).unwrap().pace, 0.5);
    // A pace between two steps steps from the nearest one.
    for (from, expected_down, expected_up) in [(0.6, 0.25, 0.75), (0.7, 0.5, 1.0)] {
        sim.set_input(
            a,
            Input {
                pace: from,
                pace_adjust: -1,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        assert_eq!(
            sim.input(a).unwrap().pace,
            expected_down,
            "down from {from}"
        );
        sim.set_input(
            a,
            Input {
                pace: from,
                pace_adjust: 1,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        assert_eq!(sim.input(a).unwrap().pace, expected_up, "up from {from}");
    }
    // The pace the character walks at follows the step at once: 0.5 for three seconds.
    sim.set_input(
        a,
        Input {
            forward: 1.0,
            pace: 0.5,
            pace_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    // The tick that reads the step walks at the slowest step already.
    let way = gone(&mut sim, a, 180);
    let expected = SLOWEST * character().walk_speed_mps * 180.0 * DT;
    assert!((way - expected).abs() < TOL, "{way} vs {expected}");
}

#[test]
fn run_overrides_the_pace_and_the_stance_share_multiplies_it() {
    // Standing: run is the run, whatever the pace.
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            run: true,
            pace: SLOWEST,
            ..walk(0.0)
        },
    )
    .unwrap();
    sim.step(600);
    let [_, _, z] = pos(&sim, a);
    let run = character().run_speed_mps * 600.0 * DT;
    assert!((z + run).abs() < TOL, "z {z} vs -{run}");
    // Let go of run: the slowest pace, at once.
    sim.set_input(a, with_pace(SLOWEST)).unwrap();
    let way = gone(&mut sim, a, 60);
    assert!(
        (way - SLOWEST * character().walk_speed_mps * 60.0 * DT).abs() < TOL,
        "{way}"
    );
    // Crouched and prone: the stance's share times the pace. Run counts for nothing there.
    for (stance, share) in [(Stance::Crouch, 0.60), (Stance::Prone, 0.25)] {
        let mut world = flat_world(0.0);
        let a = add_character(&mut world, [0.0, 0.0, 0.0]);
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(
            a,
            Input {
                stance,
                stance_height: stance.default_height(),
                pace: 0.5,
                ..walk(0.0)
            },
        )
        .unwrap();
        // Wait until the body is on the notch, walking.
        for _ in 0..240 {
            sim.step(1);
            if sim.posture(a).unwrap().upright == NOTCHES[stance.default_notch()] {
                break;
            }
        }
        assert_eq!(
            sim.posture(a).unwrap().upright,
            NOTCHES[stance.default_notch()]
        );
        let way = gone(&mut sim, a, 60);
        let expected = share * 0.5 * character().walk_speed_mps * 60.0 * DT;
        assert!(
            (way - expected).abs() < TOL,
            "{stance:?}: {way} vs {expected}"
        );
    }
}

#[test]
fn a_character_that_is_down_takes_no_pace_step() {
    let mut world = flat_world(0.0);
    let a = world
        .add_entity(EntityDraft {
            name: "down".to_string(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(character()),
                Component::Health(Health {
                    max: 100.0,
                    current: 0.0,
                    armor: 0.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            pace_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(10);
    assert_eq!(sim.input(a).unwrap().pace, DEFAULT);
}

#[test]
fn the_pace_is_hashed_only_when_it_is_not_the_default() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut plain = Sim::new(world.clone()).unwrap();
    let mut asking = Sim::new(world.clone()).unwrap();
    let mut slow = Sim::new(world.clone()).unwrap();
    let mut stepping = Sim::new(world).unwrap();
    settle(&mut plain);
    settle(&mut asking);
    settle(&mut slow);
    settle(&mut stepping);
    plain.set_input(a, walk(0.0)).unwrap();
    asking.set_input(a, with_pace(DEFAULT)).unwrap();
    slow.set_input(a, with_pace(0.75)).unwrap();
    // A step down on the first tick is the pace set outright: the same state ever after.
    stepping
        .set_input(
            a,
            Input {
                pace_adjust: -1,
                ..walk(0.0)
            },
        )
        .unwrap();
    for s in [&mut plain, &mut asking, &mut slow, &mut stepping] {
        s.step(1);
    }
    stepping.set_input(a, with_pace(0.75)).unwrap();
    assert_ne!(
        plain.state_hash(),
        stepping.state_hash(),
        "the step is asked"
    );
    for _ in 0..120 {
        for s in [&mut plain, &mut asking, &mut slow, &mut stepping] {
            s.step(1);
        }
    }
    assert_eq!(
        plain.state_hash(),
        asking.state_hash(),
        "asking for the default pace adds nothing"
    );
    assert_eq!(
        stepping.state_hash(),
        slow.state_hash(),
        "a step and the pace set outright are the same state"
    );
    assert_ne!(plain.state_hash(), slow.state_hash());
    // The same history twice gives the same hash.
    let mut w1 = flat_world(0.0);
    let c = add_character(&mut w1, [0.0, 0.0, 0.0]);
    let mut w2 = flat_world(0.0);
    let b = add_character(&mut w2, [0.0, 0.0, 0.0]);
    let mut first = Sim::new(w1).unwrap();
    let mut again = Sim::new(w2).unwrap();
    settle(&mut first);
    settle(&mut again);
    first
        .set_input(
            c,
            Input {
                pace_adjust: -1,
                ..walk(0.0)
            },
        )
        .unwrap();
    again
        .set_input(
            b,
            Input {
                pace_adjust: -1,
                ..walk(0.0)
            },
        )
        .unwrap();
    for s in [&mut first, &mut again] {
        s.step(3);
    }
    first.set_input(c, with_pace(0.5)).unwrap();
    again.set_input(b, with_pace(0.5)).unwrap();
    for _ in 0..77 {
        for s in [&mut first, &mut again] {
            s.step(1);
        }
    }
    assert_eq!(first.state_hash(), again.state_hash());
    assert_eq!(first.input(c).unwrap().pace, 0.5);
}

/// The first shot's sideways deviation from the line of aim, milliradians (gravity does not
/// touch it): the cone of dispersion, drawn from the same seed.
fn miss(pace: f64, walking: bool) -> f64 {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    let a = add_with(
        &mut world,
        [0.0, 0.0, 0.0],
        vec![
            Component::Character(character()),
            Component::Launcher(Launcher {
                dispersion_mrad: 2.0,
                rate_s: 0.5,
                magazine: 5,
                ..Launcher::default()
            }),
        ],
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(
        a,
        Input {
            fire: true,
            forward: if walking { 1.0 } else { 0.0 },
            pace,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let v = sim.projectiles().first().unwrap().velocity;
    v[0].abs().patan2(-v[2]) * 1000.0
}

fn add_with(world: &mut World, position: [f64; 3], components: Vec<Component>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "body".to_string(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_slower_pace_shoots_steadier_and_steps_sofoter_and_less_often() {
    // The shot: the dispersion follows the real speed. Walking at half the pace moves the
    // cone half as much again less: x1.25 against x1.5 for the whole walk, x1 standing still.
    let still = miss(DEFAULT, false);
    let whole = miss(DEFAULT, true);
    let half = miss(0.5, true);
    let quarter = miss(SLOWEST, true);
    assert!(
        (quarter / still - 1.125).abs() < 1e-4,
        "{quarter} vs {still}"
    );
    assert!(still > 0.0, "the shot is scattered: {still}");
    assert!((whole / still - 1.5).abs() < 1e-4, "{whole} vs {still}");
    assert!((half / still - 1.25).abs() < 1e-4, "{half} vs {still}");
    // The step: its level is the walk's for any speed up to the walk (there is no slope below
    // it), rises to the run's between the walk and the run, and at a slower pace is the
    // walk's less 20 log10 of the pace (design/sound.md, *A step*).
    let c = character();
    let posture = gamecraft_sim::Posture::default();
    let settings = Sound::default();
    let (walk, run) = (c.walk_speed_mps, c.run_speed_mps);
    for speed in [SLOWEST * walk, 0.5 * walk, walk] {
        assert_eq!(
            footstep_level_db(&settings, &posture, speed, &c, DEFAULT),
            Some(settings.footstep.walk_db),
            "at {speed} m/s"
        );
    }
    let mid = 0.5 * (settings.footstep.walk_db + settings.footstep.run_db);
    assert_eq!(
        footstep_level_db(&settings, &posture, 0.5 * (walk + run), &c, DEFAULT),
        Some(mid)
    );
    assert_eq!(
        footstep_level_db(&settings, &posture, 0.5 * walk, &c, 0.5),
        Some(settings.footstep.walk_db + 20.0 * 0.5f64.plog10())
    );
    // The run above the walk keeps its level at any pace.
    assert_eq!(
        footstep_level_db(&settings, &posture, 0.5 * (walk + run), &c, SLOWEST),
        Some(mid)
    );
    // So a slower pace steps softer and less often: a step every 0.75 m of the way, the way
    // as short as the pace makes it; a half pace carries 5 m (54 dB at 1 m against 40), so
    // of the ten steps of 8 m the listener at 2 m beside the way hears the last six.
    assert_eq!(steps_heard(DEFAULT), 21, "16 m of way, a step every 0.75 m");
    assert_eq!(steps_heard(0.5), 6, "8 m of way, the first four beyond 5 m");
}

/// The footsteps a character walking north from the origin at `pace` takes in ten seconds, as
/// a listener 2 m beside its way hears them (every step of it, from 2 to 8.3 m away).
fn steps_heard(pace: f64) -> usize {
    let mut world = flat_world(0.0);
    world.sound = Some(Sound::default());
    let listener = add_character(&mut world, [2.0, 0.0, -8.0]);
    let walker = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(walker, with_pace(pace)).unwrap();
    sim.take_events();
    let mut heard = 0;
    for _ in 0..600 {
        sim.step(1);
        for e in sim.take_events() {
            let EventKind::Heard {
                who,
                target,
                kind: Some(SoundKind::Footstep),
                ..
            } = e.kind
            else {
                continue;
            };
            if who == Some(listener) {
                assert_eq!(target, walker, "nobody else is in the world");
                heard += 1;
            }
        }
    }
    heard
}

#[test]
fn bad_pace_input_names_the_field() {
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    for (field, input) in [
        (
            "pace",
            Input {
                pace: f64::NAN,
                ..Input::default()
            },
        ),
        (
            "pace",
            Input {
                pace: f64::INFINITY,
                ..Input::default()
            },
        ),
        (
            "pace_adjust",
            Input {
                pace_adjust: 2,
                ..Input::default()
            },
        ),
        (
            "pace_adjust",
            Input {
                pace_adjust: -2,
                ..Input::default()
            },
        ),
    ] {
        let err = sim.set_input(a, input).unwrap_err();
        match &err {
            SimError::BadInput(why) => assert!(why.contains(&format!("`{field}`")), "{why}"),
            other => panic!("{field}: {other:?}"),
        }
    }
    // Out of range is clamped, not refused; the steps themselves are allowed.
    sim.set_input(a, with_pace(7.0)).unwrap();
    assert_eq!(sim.input(a).unwrap().pace, DEFAULT);
    sim.set_input(a, with_pace(-1.0)).unwrap();
    assert_eq!(sim.input(a).unwrap().pace, SLOWEST);
    sim.set_input(
        a,
        Input {
            pace_adjust: -1,
            ..Input::default()
        },
    )
    .unwrap();
    assert_eq!(sim.input(a).unwrap().pace_adjust, -1);
    assert_eq!(
        sim.input(a).unwrap().pace,
        DEFAULT,
        "the step waits for its tick"
    );
}

#[test]
fn a_world_without_a_pace_hashes_as_before() {
    // The posture, the walk and a run, exactly as before the pace existed: the same play by
    // two simulations, one told the default pace in as many words, is one state.
    let mut world = flat_world(0.0);
    let a = add_character(&mut world, [0.0, 0.0, 0.0]);
    let b = add_character(&mut world, [50.0, 0.0, 0.0]);
    let mut told = Sim::new(world.clone()).unwrap();
    let mut untold = Sim::new(world).unwrap();
    settle(&mut told);
    settle(&mut untold);
    untold
        .set_input(
            a,
            Input {
                run: true,
                ..walk(0.0)
            },
        )
        .unwrap();
    untold
        .set_input(
            b,
            Input {
                stance: Stance::Crouch,
                stance_height: Stance::Crouch.default_height(),
                forward: 1.0,
                yaw_deg: 90.0,
                ..Input::default()
            },
        )
        .unwrap();
    told.set_input(
        a,
        Input {
            run: true,
            pace: DEFAULT,
            ..walk(0.0)
        },
    )
    .unwrap();
    told.set_input(
        b,
        Input {
            stance: Stance::Crouch,
            stance_height: Stance::Crouch.default_height(),
            forward: 1.0,
            yaw_deg: 90.0,
            pace: DEFAULT,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..300 {
        told.step(1);
        untold.step(1);
        assert_eq!(told.state_hash(), untold.state_hash());
    }
}
