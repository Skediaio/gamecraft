//! A platformer's jump: the `jump` block of a character (`gamecraft_world::Jump`,
//! `docs/design/falls.md`, *A platformer's jump*): the height and the length of a held jump
//! in closed form, a tap a shorter hop, a fall under its own gravity, a press after an edge
//! within the grace still a jump (once), and a block that says nothing changing no bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{add_character_with, add_shape, flat_world, pos, settle};
use gamecraft_sim::{DT, GRAVITY_MPS2, Input, Sim};
use gamecraft_world::{Character, Jump, ShapeKind};

/// A platformer's character: 6 m/s, a jump of 7 m/s, a grace of 8 ticks, a rise let go at
/// 28 m/s² and a fall at 20 m/s².
const WALK_MPS: f64 = 6.0;
const JUMP_MPS: f64 = 7.0;
const GRACE: u32 = 8;
const RISE_MPS2: f64 = 28.0;
const FALL_MPS2: f64 = 20.0;

fn platformer(jump: Jump) -> Character {
    Character {
        walk_speed_mps: WALK_MPS,
        run_speed_mps: WALK_MPS,
        jump_speed_mps: JUMP_MPS,
        jump: Some(jump),
        ..Character::default()
    }
}

fn east() -> Input {
    Input {
        forward: 1.0,
        yaw_deg: -90.0,
        ..Input::default()
    }
}

/// Runs east and jumps the first tick with `hold` ticks of `jump` held (at least 1), and
/// answers (apex above the ground, the tick it landed on counted from the take-off, where it
/// landed).
fn jump_run(world_jump: Option<Jump>, hold: u32) -> (f64, u64, f64) {
    let mut world = flat_world(0.0);
    let id = add_character_with(
        &mut world,
        [0.0, 0.0, 0.0],
        Character {
            jump: world_jump,
            ..platformer(Jump::default())
        },
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let mut input = east();
    input.jump = true;
    sim.set_input(id, input.clone()).unwrap();
    let mut apex = 0.0_f64;
    let mut airborne = 0_u64;
    let mut landed: Option<u64> = None;
    let mut where_landed = 0.0;
    for tick in 1..=400_u64 {
        sim.step(1);
        if tick == u64::from(hold) {
            input.jump = false;
            sim.set_input(id, input.clone()).unwrap();
        }
        let body = sim.body(id).unwrap();
        if !body.grounded {
            airborne += 1;
            apex = apex.max(pos(&sim, id)[1]);
        } else if airborne > 0 && landed.is_none() {
            landed = Some(tick);
            where_landed = pos(&sim, id)[0];
        }
    }
    (apex, landed.expect("it lands"), where_landed)
}

/// The height a held jump reaches after `k` ticks under semi-implicit Euler: the velocity
/// first (`v_k = v0 - k g dt`), then the place.
fn rise_height(v0: f64, g: f64, k: u64) -> f64 {
    let k = k as f64;
    DT * (k * v0 - g * DT * k * (k + 1.0) / 2.0)
}

#[test]
fn a_held_jump_reaches_its_closed_form_height_and_length() {
    // The last tick of the rise is the last `k` with `v0 - k g dt` above 0.
    let rising = (JUMP_MPS / (GRAVITY_MPS2 * DT)).floor() as u64;
    assert!(JUMP_MPS - rising as f64 * GRAVITY_MPS2 * DT > 0.0);
    let (apex, landed, x) = jump_run(None, 400);
    assert!(
        (apex - rise_height(JUMP_MPS, GRAVITY_MPS2, rising)).abs() < 1e-9,
        "apex {apex} vs {}",
        rise_height(JUMP_MPS, GRAVITY_MPS2, rising)
    );
    // The whole jump under the world's gravity: the first tick at which the place is not
    // above the ground is `2 v0 / (g dt) - 1` rounded up, and it lands there.
    let air = ((2.0 * JUMP_MPS / (GRAVITY_MPS2 * DT) - 1.0).ceil()) as u64;
    assert_eq!(
        landed, air,
        "the take-off is tick 1, the landing tick {landed}"
    );
    // Its length: the walking speed over every tick of it.
    assert!((x - WALK_MPS * air as f64 * DT).abs() < 1e-6, "x {x}");
    assert!(
        (apex - 2.44).abs() < 0.1 && air.abs_diff(85) <= 1,
        "about 2.4 m high, 85 ticks"
    );
}

#[test]
fn a_fall_takes_the_falls_gravity_in_closed_form() {
    // Dropped from rest 10 m up: the place after j ticks is `H - g dt² j (j + 1) / 2`, so it
    // lands on the first j with that not above 0.
    let height = 10.0;
    let j = ((-1.0 + (1.0 + 8.0 * height / (FALL_MPS2 * DT * DT)).sqrt()) / 2.0).ceil() as u64;
    let land = |fall: Option<f64>| {
        let mut world = flat_world(0.0);
        let id = add_character_with(
            &mut world,
            [0.0, height, 0.0],
            Character {
                jump: fall.map(|fall| Jump {
                    fall_gravity_mps2: Some(fall),
                    ..Jump::default()
                }),
                ..platformer(Jump::default())
            },
        );
        let mut sim = Sim::new(world).unwrap();
        for tick in 1..=200_u64 {
            sim.step(1);
            if sim.body(id).unwrap().grounded {
                return tick;
            }
        }
        panic!("it never lands");
    };
    assert_eq!(land(Some(FALL_MPS2)), j);
    // Under the world's gravity the same fall takes longer.
    let plain = ((-1.0 + (1.0 + 8.0 * height / (GRAVITY_MPS2 * DT * DT)).sqrt()) / 2.0).ceil();
    assert_eq!(land(None), plain as u64);
    assert!(j < plain as u64, "{j} < {plain}");
}

#[test]
fn a_tap_is_a_short_hop_and_a_held_button_the_whole_jump() {
    let (held, _, _) = jump_run(
        Some(Jump {
            rise_gravity_mps2: Some(RISE_MPS2),
            ..Jump::default()
        }),
        400,
    );
    let (tap, _, _) = jump_run(
        Some(Jump {
            rise_gravity_mps2: Some(RISE_MPS2),
            ..Jump::default()
        }),
        1,
    );
    assert!(tap < 0.4 * held, "a tap reaches {tap}, a held jump {held}");
    let (long_press, _, _) = jump_run(
        Some(Jump {
            rise_gravity_mps2: Some(RISE_MPS2),
            ..Jump::default()
        }),
        20,
    );
    assert!(
        tap < long_press && long_press < held,
        "{tap} < {long_press} < {held}"
    );
    // Without a rise gravity the button changes nothing.
    let (plain_tap, _, _) = jump_run(Some(Jump::default()), 1);
    assert!((plain_tap - held).abs() < 1e-9);
}

#[test]
fn a_press_within_the_grace_after_an_edge_still_jumps_once() {
    // A slab 4 m by 4 m, its top 2 m up; the character walks east off it.
    let run = |extra: u32, jump: Jump| -> (f64, f64, bool) {
        let mut world = flat_world(0.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [4.0, 2.0, 4.0],
            [0.0, 0.0, 0.0],
            0.0,
            true,
        );
        let id = add_character_with(&mut world, [0.0, 2.0, 0.0], platformer(jump));
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(id, east()).unwrap();
        let mut left: Option<u64> = None;
        for tick in 1..=200_u64 {
            sim.step(1);
            if !sim.body(id).unwrap().grounded && left.is_none() {
                left = Some(tick);
                break;
            }
        }
        left.expect("it walks off the slab");
        for _ in 0..extra {
            sim.step(1);
        }
        // One tick with the button down: a jump or no jump.
        let mut input = east();
        input.jump = true;
        sim.set_input(id, input.clone()).unwrap();
        sim.step(1);
        let rose = sim.body(id).unwrap().velocity[1] > 0.0;
        let y = pos(&sim, id)[1];
        // The button held on: in the air it is no second jump.
        sim.step(1);
        sim.step(1);
        let vy = sim.body(id).unwrap().velocity[1];
        (y, vy, rose)
    };
    let tuned = || Jump {
        coyote_ticks: GRACE,
        ..Jump::default()
    };
    // The tick it leaves the slab the grace counts 1, so `GRACE - 1` ticks later a press
    // still jumps...
    let (_, vy, rose) = run(GRACE - 1, tuned());
    assert!(rose, "within the grace");
    assert!(
        vy > 0.0 && vy < JUMP_MPS - 2.0 * GRAVITY_MPS2 * DT,
        "one jump, rising: {vy}"
    );
    // ...and `GRACE` ticks later it does not.
    let (_, vy, rose) = run(GRACE, tuned());
    assert!(!rose, "past the grace");
    assert!(vy < 0.0, "it falls on: {vy}");
    // Without a grace, never.
    let (_, _, rose) = run(0, Jump::default());
    assert!(!rose, "no grace, no jump off an edge");
    // The grace is spent by the jump: the button let go and pressed again in the air is no
    // second jump.
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [4.0, 2.0, 4.0],
        [0.0, 0.0, 0.0],
        0.0,
        true,
    );
    let id = add_character_with(&mut world, [0.0, 2.0, 0.0], platformer(tuned()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(id, east()).unwrap();
    while sim.body(id).unwrap().grounded {
        sim.step(1);
    }
    let mut input = east();
    input.jump = true;
    sim.set_input(id, input.clone()).unwrap();
    sim.step(1);
    let rising = sim.body(id).unwrap().velocity[1];
    assert!(rising > 0.0, "the grace jump: {rising}");
    input.jump = false;
    sim.set_input(id, input.clone()).unwrap();
    sim.step(1);
    input.jump = true;
    sim.set_input(id, input.clone()).unwrap();
    sim.step(1);
    let vy = sim.body(id).unwrap().velocity[1];
    assert!(
        vy < rising && vy > 0.0,
        "a second press in the air rises no more: {vy} after {rising}"
    );
    assert!(sim.body(id).unwrap().off_ground_ticks > GRACE);
}

#[test]
fn a_block_that_says_nothing_moves_as_no_block() {
    // The same jump and the same walk off a slab, with no block and with an empty block: the
    // same places every tick, and nothing counted. (The state hash covers the document, so
    // it differs for the block alone; what keeps every existing hash is that a world without
    // the field is written and hashed as before.)
    let trace = |jump: Option<Jump>| {
        let mut world = flat_world(0.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [4.0, 2.0, 4.0],
            [0.0, 0.0, 0.0],
            0.0,
            true,
        );
        let id = add_character_with(
            &mut world,
            [-1.5, 2.0, 0.0],
            Character {
                jump,
                ..platformer(Jump::default())
            },
        );
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let mut input = east();
        input.jump = true;
        sim.set_input(id, input.clone()).unwrap();
        let mut trace = Vec::new();
        for tick in 1..=120_u64 {
            if tick == 10 {
                input.jump = false;
                sim.set_input(id, input.clone()).unwrap();
            }
            sim.step(1);
            trace.push((pos(&sim, id), sim.body(id).unwrap().off_ground_ticks));
        }
        trace
    };
    let plain = trace(None);
    let empty = trace(Some(Jump::default()));
    assert_eq!(plain.len(), empty.len());
    for (a, b) in plain.iter().zip(&empty) {
        assert_eq!(a.0, b.0, "the place of tick");
        assert_eq!(a.1, 0, "nothing counts without a grace");
        assert_eq!(b.1, 0, "nothing counts without a grace");
    }
    assert!(plain.iter().any(|t| t.0[1] > 2.5), "it jumped");
    assert!(plain.iter().any(|t| t.0[1] < 1.0), "it walked off and fell");
}

#[test]
fn the_grace_counts_the_ticks_off_the_ground() {
    // Walking off a slab and on over the ground: (the count, on the ground, the place), tick
    // by tick, for a character with a grace and for one without.
    let walk_off = |jump: Jump| {
        let mut world = flat_world(0.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [4.0, 2.0, 4.0],
            [0.0, 0.0, 0.0],
            0.0,
            true,
        );
        let id = add_character_with(&mut world, [1.5, 2.0, 0.0], platformer(jump));
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        sim.set_input(id, east()).unwrap();
        let mut trace = Vec::new();
        for _ in 0..120 {
            sim.step(1);
            let body = sim.body(id).unwrap();
            trace.push((body.off_ground_ticks, body.grounded, pos(&sim, id)));
        }
        trace
    };
    let grace = Jump {
        coyote_ticks: GRACE,
        ..Jump::default()
    };
    let tuned = walk_off(grace);
    let plain = walk_off(Jump::default());
    // The same places all along: the grace moves nobody.
    for (a, b) in tuned.iter().zip(&plain) {
        assert_eq!(a.2, b.2);
        assert_eq!(b.0, 0, "nothing counts without a grace");
    }
    // On the ground the count is 0; off the slab it counts up from 1; back on the ground it
    // is 0 again.
    let air = tuned.iter().filter(|t| !t.1).count();
    assert!(air > 10, "it fell for {air} ticks");
    let mut expected = 0_u32;
    for a in &tuned {
        if a.1 {
            assert_eq!(a.0, 0, "on the ground: {a:?}");
            expected = 0;
        } else {
            expected += 1;
            assert_eq!(a.0, expected, "the ticks off the ground: {a:?}");
        }
    }
}
