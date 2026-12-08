//! Swimming (`docs/design/water.md`, *Swimming*): a character with the `swim` block on
//! crosses deep water at its swimming speed, floats with its feet a `float_depth_m` under the
//! surface (and follows the surface, not the bed), lands in it after a fall without a
//! scratch, does not crouch, lie down, sprint, jump or fire while it swims, and walks out
//! where the water is wadeable; a character without the block, or with it off, is refused as
//! before, to the bit.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{flat_world, pos, settle, walk};
use gamecraft_sim::{
    DIVE_SPEED_MPS, DT, EventKind, FALL_DAMAGE_PER_MPS, FALL_SAFE_MPS, GRAVITY_MPS2, Input, Sim,
    Stance, WADE_MAX_DEPTH_M, WADE_SLOWEST_SHARE,
};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, GridHeights, Health, Launcher, Swim, Terrain,
    TerrainSource, Water, World,
};

/// A default character's walking speed, metres per second.
fn walking() -> f64 {
    Character::default().walk_speed_mps
}

/// The swimming speed of the `swim` block at its defaults, metres per second.
fn swimming() -> f64 {
    Swim::on().speed_mps
}

/// The pond of `water.rs`: water `level` deep from x = 2 to x = 12, z from -20 to 20, over
/// flat ground at 0. Its edges are at x = 2 and x = 12.
fn pond(level: f64) -> World {
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [7.0, level, 0.0],
            components: vec![Component::Water(Water::new(
                0.0,
                vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A character with the given `swim` block at `position`.
fn swimmer_at(world: &mut World, position: [f64; 3], swim: Option<Swim>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "swimmer".into(),
            position,
            components: vec![Component::Character(Character {
                swim,
                ..Character::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character with `swim` and `health` at `position`.
fn faller(world: &mut World, position: [f64; 3], swim: Option<Swim>) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "faller".into(),
            position,
            components: vec![
                Component::Character(Character {
                    swim,
                    ..Character::default()
                }),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Steps one tick at a time until `ready` holds, at most `max` ticks; the ticks it took.
fn until(sim: &mut Sim, max: u32, mut ready: impl FnMut(&mut Sim) -> bool) -> u32 {
    for n in 0..max {
        if ready(sim) {
            return n;
        }
        sim.step(1);
    }
    assert!(ready(sim), "not ready after {max} ticks");
    max
}

/// The health of a character.
fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// Lets a faller land, and gives the events seen meanwhile.
fn land(sim: &mut Sim, id: EntityId) -> Vec<gamecraft_sim::Event> {
    assert!(!sim.body(id).unwrap().grounded, "it starts in the air");
    let mut events = Vec::new();
    until(sim, 400, |s| {
        events.extend(s.take_events());
        s.body(id).unwrap().grounded
    });
    events.extend(sim.take_events());
    events
}

#[test]
fn a_swimmer_crosses_deep_water_at_its_speed_and_floats_under_the_surface() {
    let mut world = pond(2.0);
    let id = swimmer_at(&mut world, [-3.0, 0.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world.clone()).unwrap();
    // The same run twice, for the hash.
    let mut twice = Sim::new(world).unwrap();
    assert_eq!(sim.swimming(id), Some(false), "not in the water yet");
    for s in [&mut sim, &mut twice] {
        s.set_input(id, walk(-90.0)).unwrap();
    }
    // 5 m of dry land at 1.6 m/s is 187.5 ticks: the 188th ends past the pond's edge (x = 2),
    // where the water is 2 m deep. It is refused no longer and floats at once, its feet
    // 1.5 m under the surface (the block's default): at y = 0.5, on the ground as far as its
    // body is concerned.
    sim.step(188);
    twice.step(188);
    let [x, y, _] = pos(&sim, id);
    let entered = -3.0 + 188.0 * DT * walking();
    assert!(
        (x - entered).abs() < 1e-9 && (y - 0.5).abs() < 1e-9,
        "x {x} (expected {entered}), y {y}"
    );
    assert_eq!(sim.swimming(id), Some(true));
    assert_eq!(sim.water_depth(id), Some(1.5));
    assert!(sim.body(id).unwrap().grounded, "the water is ground to it");
    assert_eq!(sim.state_hash(), twice.state_hash());
    // 599 ticks more at its swimming speed, 1 m/s: still at the surface, 0.013 m short of
    // the pond's far edge (x = 12), to the tick.
    sim.step(599);
    let [x, y, _] = pos(&sim, id);
    let before_exit = entered + 599.0 * DT * swimming();
    assert!(
        (x - before_exit).abs() < 1e-9,
        "x {x}, expected {before_exit}"
    );
    assert!((y - 0.5).abs() < 1e-9, "y {y}");
    assert_eq!(sim.swimming(id), Some(true));
    assert_eq!(sim.water_depth(id), Some(1.5));
    twice.step(599);
    assert_eq!(sim.state_hash(), twice.state_hash(), "the same run twice");
    // The 788th tick ends past the far edge: the water ends, it comes down the 0.5 m to the
    // bed, walks on at its walking speed and is swimming no more.
    let ticks = until(&mut sim, 100, |s| s.swimming(id) == Some(false));
    assert_eq!(ticks, 1, "the next tick ends past the edge");
    assert!(!sim.body(id).unwrap().grounded, "it comes down");
    until(&mut sim, 60, |s| s.body(id).unwrap().grounded);
    let [x, y, _] = pos(&sim, id);
    assert!(x > 12.1 && x < 13.0 && y.abs() < 1e-9, "x {x}, y {y}");
    assert_eq!(sim.water_depth(id), None);
    let x0 = x;
    sim.step(100);
    let [x, _, _] = pos(&sim, id);
    assert!(
        (x - x0 - 100.0 * DT * walking()).abs() < 1e-9,
        "x {x}: full speed on dry land"
    );
    // Never under the surface, never in the ground: over the same crossing, tick by tick,
    // the feet stay at the float level and the eye (1.65 over the feet) over the surface.
    let mut again = pond(2.0);
    let one = swimmer_at(&mut again, [-3.0, 0.0, 0.0], Some(Swim::on()));
    let mut again = Sim::new(again).unwrap();
    again.set_input(one, walk(-90.0)).unwrap();
    let mut wet_ticks = 0;
    for _ in 0..788 {
        again.step(1);
        if again.swimming(one) == Some(true) {
            wet_ticks += 1;
            let feet = pos(&again, one)[1];
            let eye = again.eye(one).unwrap()[1];
            assert!(
                (feet - 0.5).abs() < 1e-9,
                "the feet at the float level: {feet}"
            );
            assert!(eye >= 2.0 - 1e-9, "the eye over the surface: {eye}");
        } else {
            assert!(pos(&again, one)[1] >= -1e-9, "never in the ground");
        }
    }
    assert_eq!(
        wet_ticks, 600,
        "from the tick it entered to the one before the far edge"
    );
}

#[test]
fn it_floats_where_it_is_refused_and_hangs_at_its_own_depth() {
    // A shore: the ground slopes down to the east, 2 m at x = -128, 0 at x = 0 and -6 m at
    // x = 128; the sea covers everything at y = 0.5.
    let mut world = World::new("shore", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 3,
            rows: 3,
            heights: GridHeights::from(vec![2.0, 0.0, -6.0, 2.0, 0.0, -6.0, 2.0, 0.0, -6.0]),
        },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Sea".into(),
            position: [0.0, 0.5, 0.0],
            components: vec![Component::Water(Water::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    // A character that hangs 1.0 m under the surface, at 1 m/s.
    let id = swimmer_at(
        &mut world,
        [-100.0, 1.5625, 0.0],
        Some(Swim {
            enabled: true,
            speed_mps: 1.0,
            float_depth_m: 1.0,
            breath_s: None,
        }),
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let [x, y, _] = pos(&sim, id);
    assert!(
        (x + 100.0).abs() < 1e-9 && (y - 1.5625).abs() < 1e-9,
        "on the shore: {x} {y}"
    );
    sim.set_input(id, walk(-90.0)).unwrap();
    // The ground is -x / 64 west of 0 and -3x / 64 east of it: the water begins at x = -32,
    // and is `0.5 + 3x / 64` m deep east of 0: 1.5 m deep, where it is refused if it does not
    // swim, at x = 21.33. There it floats, whatever its float depth, and hangs 1 m under the
    // surface: half a metre over the bed. It follows the surface, not the bed.
    let ticks = until(&mut sim, 8000, |s| s.swimming(id) == Some(true));
    let [x0, y, _] = pos(&sim, id);
    assert!((x0 - 21.33).abs() < 0.1, "x {x0} after {ticks} ticks");
    assert!((y + 0.5).abs() < 1e-9, "it floats at 0.5 - 1.0: y {y}");
    assert_eq!(sim.water_depth(id), Some(1.0));
    let bed = sim.heights().unwrap().height_at(x0, 0.0).unwrap();
    assert!((bed + 1.0).abs() < 0.01, "over the bed: {bed}, y {y}");
    // 30 s east at 1 m/s: the bed drops nearly 1.5 m under it; it stays at the surface.
    for _ in 0..1800 {
        sim.step(1);
        let [_, y, _] = pos(&sim, id);
        assert!((y + 0.5).abs() < 1e-9, "y {y}");
        assert_eq!(sim.swimming(id), Some(true));
    }
    let [x, y, _] = pos(&sim, id);
    assert!(
        (x - x0 - 1800.0 * DT).abs() < 1e-6,
        "30 m east: x {x} from {x0}"
    );
    let bed = sim.heights().unwrap().height_at(x, 0.0).unwrap();
    assert!(bed < -1.8, "the bed is deep below it: {bed}, y {y}");
    assert_eq!(sim.water_depth(id), Some(1.0));
    // Back west it wades ashore: the bed takes over where the water is wadeable again (it
    // comes down the 0.5 m from the float level to it), and it walks on, on the ground.
    sim.set_input(id, walk(90.0)).unwrap();
    until(&mut sim, 8000, |s| s.swimming(id) == Some(false));
    assert!(!sim.body(id).unwrap().grounded, "a small drop onto the bed");
    until(&mut sim, 60, |s| s.body(id).unwrap().grounded);
    let [x, y, _] = pos(&sim, id);
    let ground = sim.heights().unwrap().height_at(x, 0.0).unwrap();
    assert!(
        (y - ground).abs() < 0.02,
        "on the bed: y {y}, ground {ground}"
    );
    assert!(
        sim.water_depth(id).is_some_and(|d| d > 1.4 && d <= 1.5),
        "where it wades the water is just wadeable: {:?}",
        sim.water_depth(id)
    );
    until(&mut sim, 8000, |s| s.water_depth(id).is_none());
    let [x, y, _] = pos(&sim, id);
    assert!(x < -32.0 && y > 0.5, "ashore: {x} {y}");
}

#[test]
fn a_swimmer_does_not_climb_a_cliff() {
    // A lake 3 m deep beside a cliff: the bed is -3 up to x = 0 and +30 from x = 4 on (as the
    // height field samples it), a rise of 8 m per metre, far steeper than anyone walks. The
    // swimmer is stopped at the foot of it, where the water is wadeable and the bank too steep,
    // and goes on along it.
    let mut world = World::new("cliff", 7);
    let heights: Vec<f64> = (0..3)
        .flat_map(|_| (0..129).map(|c| if c <= 64 { -3.0 } else { 30.0 }))
        .collect();
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 129,
            rows: 3,
            heights: GridHeights::from(heights),
        },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Sea".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Water(Water::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let id = swimmer_at(&mut world, [-10.0, -1.5, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_input(id, walk(-90.0)).unwrap();
    // 12 s: 12 m east, up to the cliff and stopped at its foot: never above the float level
    // by more than a step, never up the cliff.
    sim.step(720);
    let [x, y, _] = pos(&sim, id);
    assert!(x > -0.1 && x < 0.2, "held at the foot of the cliff: x {x}");
    assert!(
        (y + 1.5).abs() < 1e-9 || (y > -1.5 && y <= -1.5 + 0.35),
        "at the foot of the cliff, never up it: y {y}"
    );
    let held = pos(&sim, id);
    sim.step(120);
    let now = pos(&sim, id);
    assert!(
        (now[0] - held[0]).abs() < 1e-9 && (now[1] - held[1]).abs() < 1e-9,
        "held: {now:?}"
    );
    // North, along the foot of the cliff, it goes on freely.
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(300);
    let [x, y, z] = pos(&sim, id);
    assert!(z < -2.5 && y < -1.0, "along it to the north: {x} {y} {z}");
}

#[test]
fn the_wading_limit_decides_where_it_floats_and_the_float_depth_how_deep_it_hangs() {
    // Water 1.6 m deep is deeper than it wades: it floats, 0.1 m under the surface.
    let mut world = pond(1.6);
    let id = swimmer_at(&mut world, [7.0, 0.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let [_, y, _] = pos(&sim, id);
    assert!(
        (y - 0.1).abs() < 1e-9 && sim.swimming(id) == Some(true),
        "y {y}"
    );
    // Water 1.4 m deep is not: it wades on the bed at the wading share, as anyone does.
    let mut world = pond(1.4);
    let id = swimmer_at(&mut world, [7.0, 0.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let [_, y, _] = pos(&sim, id);
    assert!(y.abs() < 1e-9 && sim.swimming(id) == Some(false), "y {y}");
    sim.set_input(id, walk(-90.0)).unwrap();
    sim.step(300);
    let [x, _, _] = pos(&sim, id);
    let wading = walking() * gamecraft_sim::wade_share(Some(1.4)) * 300.0 * DT;
    assert!((x - 7.0 - wading).abs() < 1e-9, "x {x}");
}

#[test]
fn it_does_not_lie_down_sprint_or_jump_while_it_swims_and_a_crouch_is_a_dive() {
    // In the middle of the pond. A sprint: it swims on, standing, at its swimming speed; the
    // ask stays, and counts again on the shore. (A crouch is a dive since 2026-12-08, and
    // lies where the diving is: `dive.rs`.)
    let mut world = pond(2.0);
    let id = swimmer_at(&mut world, [7.0, 0.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.swimming(id), Some(true));
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            yaw_deg: -90.0,
            run: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(240);
    let [x, y, _] = pos(&sim, id);
    assert!(
        (x - 7.0 - 240.0 * DT * swimming()).abs() < 1e-9,
        "x {x}: 1 m/s for 4 s, whatever it asks about sprinting"
    );
    assert!((y - 0.5).abs() < 1e-9, "y {y}");
    assert!(sim.body(id).unwrap().grounded && sim.swimming(id) == Some(true));
    assert_eq!(
        sim.posture(id).unwrap().stance(),
        Stance::Stand,
        "ignored: it stands as it swims"
    );
    assert!(sim.input(id).unwrap().run, "the ask stays");
    // Prone: the same.
    sim.set_input(
        id,
        Input {
            stance: Stance::Prone,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(10);
    assert_eq!(sim.posture(id).unwrap().stance(), Stance::Stand);
    assert!((pos(&sim, id)[1] - 0.5).abs() < 1e-9);
    // A crouch: it goes under, a third of a metre in a third of a second, standing as ever
    // (the stance is the dive's to refuse or take).
    sim.set_input(
        id,
        Input {
            stance: Stance::Crouch,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(20);
    assert!(
        (pos(&sim, id)[1] - 0.5 + 20.0 * DT * DIVE_SPEED_MPS).abs() < 1e-9,
        "a dive: {}",
        pos(&sim, id)[1]
    );
    assert_eq!(sim.posture(id).unwrap().stance(), Stance::Stand);
    // A jump from under: it rises at its diving speed and comes no higher than the surface.
    // No jump out of the water.
    sim.set_input(
        id,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(40);
    let body = *sim.body(id).unwrap();
    assert!(body.grounded && body.swimming, "no jump out of the water");
    assert!((pos(&sim, id)[1] - 0.5).abs() < 1e-9);
    assert!(
        sim.input(id).unwrap().jump,
        "the press is left as it was asked"
    );
    // The same asks on dry land are honoured: a jump at once, and a crouch.
    let mut world = flat_world(0.0);
    let dry = swimmer_at(&mut world, [-40.0, 0.0, 0.0], Some(Swim::on()));
    let mut land = Sim::new(world).unwrap();
    settle(&mut land);
    land.set_input(
        dry,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    land.step(1);
    assert!(!land.body(dry).unwrap().grounded, "a jump on land");
    until(&mut land, 120, |s| s.body(dry).unwrap().grounded);
    land.set_input(
        dry,
        Input {
            stance: Stance::Crouch,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut land, 120, |s| {
        s.posture(dry).unwrap().stance() == Stance::Crouch
    });
    // And the stance it asks for counts again on the shore: still asked for, it crouches as
    // it comes out of the pond.
    sim.set_input(
        id,
        Input {
            stance: Stance::Crouch,
            forward: 1.0,
            yaw_deg: -90.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 1200, |s| s.swimming(id) == Some(false));
    assert_eq!(
        sim.posture(id).unwrap().stance(),
        Stance::Stand,
        "still standing as it leaves"
    );
    until(&mut sim, 120, |s| {
        s.posture(id).unwrap().stance() == Stance::Crouch
    });
    assert!(sim.swimming(id) == Some(false));
}

#[test]
fn nothing_fires_while_it_swims() {
    let mut world = pond(2.0);
    let id = world
        .add_entity(EntityDraft {
            name: "frogman".into(),
            position: [7.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character {
                    swim: Some(Swim::on()),
                    ..Character::default()
                }),
                Component::Launcher(Launcher {
                    muzzle_velocity_mps: 800.0,
                    mass_kg: 0.0109,
                    ballistic_coefficient: 200.0,
                    dispersion_mrad: 1.0,
                    rate_s: 0.1,
                    magazine: 30,
                    reload_s: 2.0,
                    damage_per_joule: 0.05,
                    muzzle_height_m: 1.5,
                    max_flight_s: 60.0,
                    sound_range_m: 400.0,
                    penetrator: 1.0,
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.swimming(id), Some(true));
    sim.set_input(
        id,
        Input {
            fire: true,
            aiming: true,
            ..Input::default()
        },
    )
    .unwrap();
    let before = sim.magazine(id).unwrap().left;
    sim.step(120);
    assert!(sim.take_fired().is_empty(), "no shot while it swims");
    assert!(sim.projectiles().is_empty());
    assert_eq!(sim.magazine(id).unwrap().left, before);
    assert!(sim.input(id).unwrap().fire, "the trigger is held all along");
    // Out of the water, with the trigger still held, it fires.
    sim.set_input(
        id,
        Input {
            fire: true,
            forward: 1.0,
            yaw_deg: -90.0,
            ..Input::default()
        },
    )
    .unwrap();
    until(&mut sim, 1200, |s| s.swimming(id) == Some(false));
    until(&mut sim, 60, |s| s.body(id).unwrap().grounded);
    let mut fired = Vec::new();
    until(&mut sim, 30, |s| {
        fired = s.take_fired();
        !fired.is_empty()
    });
    assert!(
        sim.magazine(id).unwrap().left < before,
        "it fires again with the trigger held"
    );
}

#[test]
fn a_fall_into_deep_water_lands_on_the_surface_without_a_scratch() {
    // From 5 m: 4.5 m down to the surface of the 2 m pond, 9.4 m/s, a fall that hurts on the
    // ground. The swimmer lands on the surface and keeps its health.
    let mut world = pond(2.0);
    let id = faller(&mut world, [7.0, 5.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    let events = land(&mut sim, id);
    let [_, y, _] = pos(&sim, id);
    assert!((y - 0.5).abs() < 1e-9, "y {y}: on the surface");
    assert_eq!(sim.swimming(id), Some(true));
    assert_eq!(health(&sim, id), 100.0, "the water carried it");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Fall { .. })),
        "no fall: {events:?}"
    );
    // The same fall without the block lands on the bed, 5 m down, and hurts: linear over
    // the safe speed.
    let mut world = pond(2.0);
    let plain = faller(&mut world, [7.0, 5.0, 0.0], None);
    let mut sim = Sim::new(world).unwrap();
    let events = land(&mut sim, plain);
    let [_, y, _] = pos(&sim, plain);
    assert!(y.abs() < 1e-9, "y {y}: on the bed");
    assert_eq!(sim.swimming(plain), None, "no block: it never swims");
    let impact = (2.0 * GRAVITY_MPS2 * 5.0).sqrt();
    let hurt = FALL_DAMAGE_PER_MPS * (impact - FALL_SAFE_MPS);
    assert!(
        health(&sim, plain) < 100.0 - hurt * 0.9 && health(&sim, plain) > 0.0,
        "hurt {hurt}: {:?}",
        sim.world().entity(plain).unwrap().health()
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Fall { .. })),
        "a fall: {events:?}"
    );
    // Water that is not deep enough to swim in does not catch it: a 1 m pond is waded, and
    // the fall is stopped by its bed.
    let mut world = pond(1.0);
    let shallow = faller(&mut world, [7.0, 5.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    let events = land(&mut sim, shallow);
    assert!(pos(&sim, shallow)[1].abs() < 1e-9, "on the bed");
    assert_eq!(sim.swimming(shallow), Some(false));
    assert!(health(&sim, shallow) < 100.0);
    assert!(
        events
            .iter()
            .any(|e| matches!(e.kind, EventKind::Fall { .. })),
        "a fall: {events:?}"
    );
}

#[test]
fn without_the_block_or_with_it_off_deep_water_is_refused_as_before() {
    // With the block off, the walker is refused at the pond's edge and never swims.
    let mut off = pond(2.0);
    let id = swimmer_at(&mut off, [-3.0, 0.0, 0.0], Some(Swim::default()));
    let mut none = off.clone();
    none.entity_mut(id).unwrap().components = vec![Component::Character(Character::default())];
    let mut a = Sim::new(off).unwrap();
    let mut b = Sim::new(none).unwrap();
    assert_eq!(a.swimming(id), Some(false), "the block is there, off");
    assert_eq!(b.swimming(id), None, "no block");
    for s in [&mut a, &mut b] {
        s.set_input(
            id,
            Input {
                forward: 1.0,
                right: 0.2,
                yaw_deg: -80.0,
                run: true,
                ..Input::default()
            },
        )
        .unwrap();
    }
    for _ in 0..900 {
        a.step(1);
        b.step(1);
        assert_eq!(pos(&a, id), pos(&b, id), "the same, to the bit");
        assert_eq!(a.body(id), b.body(id));
        assert_eq!(a.water_depth(id), None, "it never entered the water");
    }
    let [x, y, _] = pos(&a, id);
    assert!(x < 2.0 && y.abs() < 1e-9, "x {x}, y {y}");
    // The block's presence is in the document, so it is in the hash; what it makes the
    // character do is nothing.
    assert_ne!(a.state_hash(), b.state_hash());
    // Exactly at the wading limit the water is wadeable for a swimmer too, at the slowest
    // share, as for anyone: it floats from deeper water.
    let mut world = pond(WADE_MAX_DEPTH_M);
    let id = swimmer_at(&mut world, [7.0, 0.0, 0.0], Some(Swim::on()));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.swimming(id), Some(false));
    sim.set_input(id, walk(-90.0)).unwrap();
    sim.step(300);
    let [x, y, _] = pos(&sim, id);
    let wading = walking() * WADE_SLOWEST_SHARE * 300.0 * DT;
    assert!(
        (x - 7.0 - wading).abs() < 1e-9 && y.abs() < 1e-9,
        "x {x}, y {y}"
    );
}
