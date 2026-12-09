//! Diving and breath (`docs/design/water.md`, *Diving and breath*): a swimmer goes under with
//! the crouch input at a named speed, down to the bed, rises with the jump input and, with
//! neither, more slowly to the level it floats at; its eye going under starts its breath, which
//! comes back at the surface, and out of breath it loses health until it goes down by
//! drowning; the same run twice ends on the same hash; a body that is down in deep water rises
//! to float with its chest at the surface, a flow carries it along, and the living and the
//! wadeable are as they were. Since 2026-12-09 the breath is every character's whose head is
//! under water: a short one wading in water deeper than its eye drowns as a diver does, with
//! the `swim` block or without, while a tall one in the same water does not, and crouched in
//! waist-deep water a character spends its breath and standing up brings it back.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, pos, settle};
use gamecraft_sim::{
    BREATH_RECOVER_S, Cause, DIVE_BUOYANCY_MPS, DIVE_SPEED_MPS, DROWN_DAMAGE_PER_S,
    DROWNED_FLOAT_DEPTH_M, DT, Event, EventKind, Input, Sim, Stance,
};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, SWIM_BREATH_DEFAULT_S, Swim, Water, World,
    limits::SWIM_BREATH_MAX_S,
};

/// The pond of `swim.rs`: water `level` deep from x = 2 to x = 12, z from -20 to 20, over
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

/// A character with the `swim` block `swim` (and `health`, 100) at `position`: a diver.
fn diver(world: &mut World, position: [f64; 3], swim: Swim) -> EntityId {
    diver_as(world, position, swim, Character::default())
}

/// [`diver`] with a character of its own; its `swim` is `swim`.
fn diver_as(world: &mut World, position: [f64; 3], swim: Swim, character: Character) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "diver".into(),
            position,
            components: vec![
                Component::Character(Character {
                    swim: Some(swim),
                    ..character
                }),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A character that is down (`health` 0) at `position`: a body drowned before it was placed.
fn dead(world: &mut World, position: [f64; 3], character: Character) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "dead".into(),
            position,
            components: vec![
                Component::Character(character),
                Component::Health(Health {
                    current: 0.0,
                    ..Health::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A river `level` deep over the flat ground within ±100 m of the origin, flowing at `flow`
/// metres per second on the world axes.
fn river(level: f64, flow: [f64; 2]) -> World {
    let mut world = flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            position: [0.0, level, 0.0],
            components: vec![Component::Water(
                Water::new(
                    0.0,
                    vec![
                        [-100.0, -100.0],
                        [100.0, -100.0],
                        [100.0, 100.0],
                        [-100.0, 100.0],
                    ],
                )
                .with_flow(flow),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// A character of `character` with no `swim` block and `health` (100) at `position`: a
/// wader, which never swims.
fn wader_as(world: &mut World, position: [f64; 3], character: Character) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "wader".into(),
            position,
            components: vec![
                Component::Character(Character {
                    swim: None,
                    ..character
                }),
                Component::Health(Health::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// One tick, with the events of it.
fn tick(sim: &mut Sim) -> Vec<Event> {
    sim.step(1);
    sim.take_events()
}

/// `ticks` ticks, one at a time, with the events of them.
fn run(sim: &mut Sim, ticks: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..ticks {
        events.extend(tick(sim));
    }
    events
}

/// Steps one tick at a time until `ready` holds, at most `max` ticks: the ticks it took, and
/// the events of them.
fn until(sim: &mut Sim, max: u32, mut ready: impl FnMut(&Sim) -> bool) -> (u32, Vec<Event>) {
    let mut events = Vec::new();
    for n in 0..max {
        if ready(sim) {
            return (n, events);
        }
        events.extend(tick(sim));
    }
    assert!(ready(sim), "not ready after {max} ticks");
    (max, events)
}

/// The health of a character.
fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// How many of the `events` are of a kind `is` says.
fn count(events: &[Event], is: impl Fn(&EventKind) -> bool) -> usize {
    events.iter().filter(|event| is(&event.kind)).count()
}

#[test]
fn a_swimmer_dives_with_the_crouch_to_the_bed_and_rises_with_the_jump() {
    // A pond 6 m deep. A swimmer floats with its feet 1.5 under the surface, at 4.5, its eye
    // 0.15 over it.
    let mut world = pond(6.0);
    let id = diver(&mut world, [7.0, 4.5, 0.0], Swim::on());
    // The same run twice, for the hash.
    let mut sim = Sim::new(world.clone()).unwrap();
    let mut twice = Sim::new(world).unwrap();
    for s in [&mut sim, &mut twice] {
        settle(s);
    }
    // Placed at the level it floats at, it lands on it in its first tick.
    assert!(
        sim.body(id).unwrap().grounded,
        "it lands on the surface in its first tick"
    );
    assert!((pos(&sim, id)[1] - 4.5).abs() < 1e-9);
    assert_eq!(sim.swimming(id), Some(true));
    assert!(
        sim.diving(id).is_none(),
        "no breath is kept while its eye is over the water"
    );

    // The crouch input takes it down at 1 m/s: its eye goes under after 0.15 m (nine ticks),
    // it is 3 m under the surface 3 s later, and it stops at the bed, 4.5 m down, and no
    // lower.
    let crouch = Input {
        stance: Stance::Crouch,
        ..Input::default()
    };
    for s in [&mut sim, &mut twice] {
        s.set_input(id, crouch.clone()).unwrap();
    }
    let mut events = Vec::new();
    let mut went_under = 0;
    for n in 1..=300 {
        events.extend(tick(&mut sim));
        twice.step(1);
        assert_eq!(sim.state_hash(), twice.state_hash(), "the same run twice");
        if went_under == 0 && sim.diving(id).is_some_and(|d| d.under) {
            went_under = n;
        }
        if n == 100 {
            assert!(
                (sim.body(id).unwrap().velocity[1] + DIVE_SPEED_MPS).abs() < 1e-12,
                "down at the diving speed"
            );
        }
        if n == 189 {
            let depth = sim.diving(id).unwrap().eye_depth_m;
            assert!(
                (depth - 3.0).abs() < 0.02,
                "3 m under the surface after 3.15 s of diving, to within a tick: {depth}"
            );
        }
        assert!(pos(&sim, id)[1] >= -1e-9, "never under the bed");
    }
    assert!(
        (9..=10).contains(&went_under),
        "its eye is under after 0.15 m at 1 m/s, to within a tick: {went_under}"
    );
    assert_eq!(count(&events, |k| matches!(k, EventKind::Dived { .. })), 1);
    let [_, y, _] = pos(&sim, id);
    assert_eq!(y, 0.0, "at the bed, and no lower");
    assert_eq!(sim.body(id).unwrap().velocity[1], 0.0, "it stays there");
    assert!(
        sim.body(id).unwrap().grounded,
        "the water is still ground to it"
    );
    let diving = sim.diving(id).unwrap();
    assert!(diving.under);
    assert!(
        (diving.eye_depth_m - 4.35).abs() < 1e-9,
        "{}",
        diving.eye_depth_m
    );
    // (The tick it went under in counts: 292 of the 300.)
    let spent = (301 - went_under) as f64 * DT;
    assert!(
        (diving.left_s - (SWIM_BREATH_DEFAULT_S - spent)).abs() < 1e-9,
        "the breath is spent from the tick the eye went under: {}",
        diving.left_s
    );
    assert!((diving.share - diving.left_s / diving.breath_s).abs() < 1e-12);

    // Neither input: up at 0.5 m/s, a body full of air being buoyant, and under it stays.
    for s in [&mut sim, &mut twice] {
        s.set_input(id, Input::default()).unwrap();
    }
    events.extend(run(&mut sim, 60));
    twice.step(60);
    assert!(
        (pos(&sim, id)[1] - 0.5).abs() < 0.02,
        "up at 0.5 m/s, to within a tick: {}",
        pos(&sim, id)[1]
    );
    assert!((sim.body(id).unwrap().velocity[1] - DIVE_BUOYANCY_MPS).abs() < 1e-12);
    assert!(sim.diving(id).unwrap().under, "still under water");

    // The jump input: up at 1 m/s, to the level it floats at and no higher, where it is a
    // swimmer at the surface again. Said once: under, and out.
    for s in [&mut sim, &mut twice] {
        s.set_input(
            id,
            Input {
                jump: true,
                ..Input::default()
            },
        )
        .unwrap();
    }
    events.extend(run(&mut sim, 4));
    twice.step(4);
    assert!(
        (pos(&sim, id)[1] - (0.5 + 4.0 * DT)).abs() < 0.03,
        "up at 1 m/s, to within a tick: {}",
        pos(&sim, id)[1]
    );
    assert!((sim.body(id).unwrap().velocity[1] - DIVE_SPEED_MPS).abs() < 1e-12);
    let (ticks, more) = until(&mut sim, 400, |s| pos(s, id)[1] >= 4.5 - 1e-9);
    events.extend(more);
    twice.step(ticks);
    assert!(
        (215..=240).contains(&ticks),
        "not quite 4 m to the level at 1 m/s: {ticks}"
    );
    // Out, with its breath to get back: from that tick it comes back. It was under water
    // for about 578 ticks, 9.6 s in all, so about 20.4 s are left.
    let diving = sim.diving(id).unwrap();
    assert!(!diving.under, "{}", diving.left_s);
    assert!(
        diving.left_s > 20.0 && diving.left_s < 21.0,
        "{}",
        diving.left_s
    );
    events.extend(run(&mut sim, 120));
    twice.step(120);
    assert!(
        (pos(&sim, id)[1] - 4.5).abs() < 1e-9,
        "the level it floats at, and no higher: {}",
        pos(&sim, id)[1]
    );
    assert!(sim.body(id).unwrap().grounded && sim.swimming(id) == Some(true));
    assert_eq!(count(&events, |k| matches!(k, EventKind::Dived { .. })), 1);
    assert_eq!(
        count(&events, |k| matches!(k, EventKind::Surfaced { .. })),
        1
    );
    assert_eq!(sim.state_hash(), twice.state_hash(), "the same run twice");

    // Whole again within six seconds of the surface, and then it keeps no record: nothing of
    // the dive is left in the state.
    run(&mut sim, (BREATH_RECOVER_S / DT) as u32 + 2);
    assert!(
        sim.diving(id).is_none(),
        "whole again within six seconds: {:?}",
        sim.diving(id)
    );
}

#[test]
fn out_of_breath_it_loses_health_and_goes_down_by_drowning() {
    // A pond 6 m deep, a diver with ten seconds of breath and 100 health, holding the crouch
    // at the bed.
    let mut world = pond(6.0);
    let id = diver(
        &mut world,
        [7.0, 4.5, 0.0],
        Swim {
            breath_s: Some(10.0),
            ..Swim::on()
        },
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let mut events = sim.take_events();
    sim.set_input(
        id,
        Input {
            stance: Stance::Crouch,
            ..Input::default()
        },
    )
    .unwrap();
    let (under, more) = until(&mut sim, 20, |s| s.diving(id).is_some_and(|d| d.under));
    events.extend(more);
    assert!((9..=10).contains(&under), "its eye is under: tick {under}");
    // Nine seconds more under water: its breath is nearly spent and it lost nothing. (It
    // went under in the tick `under`, 541 ticks under water by now.)
    events.extend(run(&mut sim, 540));
    assert_eq!(health(&sim, id), 100.0, "no damage while it has breath");
    let left = sim.diving(id).unwrap().left_s;
    assert!(
        ((left - (10.0 - 541.0 * DT)).abs() < 1e-9) && left > 0.9,
        "a second of breath left: {left}"
    );
    // Ten seconds under: the breath is spent, and from the next tick on it loses 10 of its
    // 100 health a second.
    let (more, spent) = until(&mut sim, 120, |s| health(s, id) < 100.0);
    events.extend(spent);
    let first = 541 + more;
    assert!(
        (i64::from(first) - 601).abs() <= 2,
        "the first tick after ten seconds of breath: {first}"
    );
    events.extend(run(&mut sim, 59));
    assert!(
        (health(&sim, id) - (100.0 - DROWN_DAMAGE_PER_S)).abs() < 0.02,
        "one second out of breath: {} of 100 lost, {}",
        DROWN_DAMAGE_PER_S,
        health(&sim, id)
    );
    // Ten seconds more: its health is used up and it goes down by drowning. The water is the
    // cause and the character its own author.
    let (ticks, spent) = until(&mut sim, 600, |s| s.world().entity(id).unwrap().is_down());
    events.extend(spent);
    assert!(
        (535..=545).contains(&ticks),
        "nine seconds of health left: {ticks}"
    );
    assert_eq!(health(&sim, id), 0.0);
    assert_eq!(count(&events, |k| matches!(k, EventKind::Down { .. })), 1);
    let EventKind::Down {
        who, target, cause, ..
    } = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::Down { .. }))
        .unwrap()
        .kind
        .clone()
    else {
        panic!("a down");
    };
    assert!(who == id && target == id);
    assert_eq!(cause, Some(Cause::Drowning));
    // Down at the bed: no input reaches it, it loses nothing more and goes down no second
    // time. It rises as any body without an input does, at the buoyancy speed and never in a
    // tick: ten seconds take it 5 m up, not yet to the surface.
    events.extend(run(&mut sim, 600));
    assert_eq!(health(&sim, id), 0.0, "dead is dead");
    assert_eq!(count(&events, |k| matches!(k, EventKind::Down { .. })), 1);
    assert!(
        (pos(&sim, id)[1] - 600.0 * DIVE_BUOYANCY_MPS * DT).abs() < 0.02,
        "a drowned body rises slowly from the bed: {}",
        pos(&sim, id)[1]
    );
    // And where it comes to rest is the surface: a body that is down floats with its chest
    // at it, not hanging at a living swimmer's depth with its head under. (The tick it
    // arrives in it still says it rises, as a diver at its bed does; the next it rests.)
    let level = 6.0 - DROWNED_FLOAT_DEPTH_M;
    let (ticks, more) = until(&mut sim, 120, |s| {
        (pos(s, id)[1] - level).abs() < 1e-9 && s.body(id).is_some_and(|b| b.velocity == [0.0; 3])
    });
    events.extend(more);
    assert!(
        (83..=90).contains(&ticks),
        "0.7 m more at 0.5 m/s, and the tick it rests in: {ticks}"
    );
    let at = pos(&sim, id);
    assert!(
        (at[1] + DROWNED_FLOAT_DEPTH_M - 6.0).abs() < 1e-9,
        "its chest at the surface: {}",
        at[1] + DROWNED_FLOAT_DEPTH_M
    );
    assert!(
        (at[1] - 4.5).abs() > 1.0,
        "not the depth a living body hangs at: {}",
        at[1]
    );
    let body = sim.body(id).unwrap();
    assert!(body.grounded && body.swimming && body.velocity == [0.0; 3]);
    assert_eq!(sim.swimming(id), Some(true));
    assert_eq!(count(&events, |k| matches!(k, EventKind::Down { .. })), 1);
}

#[test]
fn a_diver_swims_under_water_out_of_the_pond_and_is_a_walker_again() {
    // A pond 2 m deep: the level it floats at is 0.5 over the bed. A diver goes under in it
    // and swims east along the bed, out of the water.
    let mut world = pond(2.0);
    let id = diver(&mut world, [3.0, 0.5, 0.0], Swim::on());
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.swimming(id), Some(true));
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
    let mut events = Vec::new();
    let mut under = 0;
    let mut lowest = f64::MAX;
    for _ in 0..1000 {
        events.extend(tick(&mut sim));
        if sim.diving(id).is_some_and(|d| d.under) {
            under += 1;
        }
        lowest = lowest.min(pos(&sim, id)[1]);
    }
    assert_eq!(sim.swimming(id), Some(false), "out of the water");
    assert!(pos(&sim, id)[0] > 12.1, "past the pond's edge");
    assert!(lowest >= -1e-9, "never under the ground: {lowest}");
    assert!(
        under > 500 && under < 560,
        "under for most of the 9 s crossing: {under}"
    );
    assert_eq!(count(&events, |k| matches!(k, EventKind::Dived { .. })), 1);
    assert_eq!(
        count(&events, |k| matches!(k, EventKind::Surfaced { .. })),
        1
    );
    assert_eq!(health(&sim, id), 100.0);
    assert!(sim.diving(id).is_none(), "its breath came back ashore");
}

#[test]
fn a_float_depth_past_the_bed_makes_no_swimmer_and_a_head_over_the_water_keeps_no_breath() {
    // A character 6 m at the eye that hangs 5 m under the surface, in water 3 m deep: the
    // level it would float at lies under the bed, so it wades, and a crouch is a crouch. Its
    // head stays over the surface, crouched too (3.3 m): with the block on and a breath of a
    // second, twenty seconds in the water cost it nothing.
    let mut world = pond(3.0);
    let tall = diver_as(
        &mut world,
        [7.0, 0.0, 0.0],
        Swim {
            float_depth_m: 5.0,
            breath_s: Some(1.0),
            ..Swim::on()
        },
        Character {
            eye_height_m: 6.0,
            height_m: 6.5,
            ..Character::default()
        },
    );
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.swimming(tall), Some(false), "it wades");
    assert_eq!(sim.posture(tall).unwrap().stance(), Stance::Stand);
    sim.set_input(
        tall,
        Input {
            stance: Stance::Crouch,
            ..Input::default()
        },
    )
    .unwrap();
    let events = run(&mut sim, 1200);
    assert_eq!(sim.posture(tall).unwrap().stance(), Stance::Crouch);
    assert!((pos(&sim, tall)[1]).abs() < 1e-9, "on the bed, as a wader");
    assert!(
        sim.diving(tall).is_none(),
        "no breath where its head never goes under"
    );
    assert_eq!(health(&sim, tall), 100.0);
    assert!(
        events
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Dived { .. }))
    );
}

#[test]
fn a_short_character_wading_with_its_head_under_water_drowns_and_a_tall_one_does_not() {
    // Water as deep as a character wades, 1.5 m, and in it, on the bed, three characters a
    // metre at the eye and one of two metres. The short ones have their heads under water and
    // spend their breath there as a diver does: with the `swim` block on (it wades: water it
    // only wades in made no swimmer of it), with the block off (its number counts all the
    // same) and without any block (the engine's 30 s). The tall one's head is over the
    // surface: nothing is kept, nothing is said and nothing is lost.
    const LEVEL: f64 = 1.5;
    let short = || Character {
        eye_height_m: 1.0,
        height_m: 1.2,
        ..Character::default()
    };
    let tall = || Character {
        eye_height_m: 2.0,
        height_m: 2.2,
        ..Character::default()
    };
    let play = || {
        let mut world = pond(LEVEL);
        let on = diver_as(
            &mut world,
            [7.0, 0.0, 0.0],
            Swim {
                float_depth_m: 0.5,
                breath_s: Some(10.0),
                ..Swim::on()
            },
            short(),
        );
        let off = diver_as(
            &mut world,
            [7.0, 0.0, 4.0],
            Swim {
                enabled: false,
                float_depth_m: 0.5,
                breath_s: Some(5.0),
                ..Swim::on()
            },
            short(),
        );
        let bare = wader_as(&mut world, [7.0, 0.0, 8.0], short());
        let high = wader_as(&mut world, [7.0, 0.0, -4.0], tall());
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let mut events = sim.take_events();
        let mut hashes = vec![sim.state_hash()];
        for id in [on, off, bare, high] {
            assert!(pos(&sim, id)[1].abs() < 1e-9, "on the bed");
        }
        assert_ne!(sim.swimming(on), Some(true), "it wades");
        assert_ne!(sim.swimming(off), Some(true), "it wades");
        assert_eq!(sim.swimming(bare), None, "no block: it never swims");
        // The first tick under water: `dived` once each, and the breath is theirs, by its
        // block: the block's number, on or off, and the engine's without one.
        for (id, breath_s) in [(on, 10.0), (off, 5.0), (bare, SWIM_BREATH_DEFAULT_S)] {
            assert_eq!(
                count(
                    &events,
                    |k| matches!(k, EventKind::Dived { who, .. } if *who == id)
                ),
                1,
                "{events:?}"
            );
            let diving = sim.diving(id).unwrap();
            assert!(diving.under, "{diving:?}");
            assert!(
                (diving.eye_depth_m - (LEVEL - 1.0)).abs() < 1e-9,
                "{diving:?}"
            );
            assert_eq!(diving.breath_s, breath_s);
            assert!((diving.left_s - (breath_s - DT)).abs() < 1e-9, "{diving:?}");
            assert!((diving.share - (breath_s - DT) / breath_s).abs() < 1e-12);
        }
        // Five seconds of breath and ten of health: with the block off it goes down by
        // drowning after fifteen seconds under water, and loses nothing while it has breath.
        events.extend(run(&mut sim, 280));
        assert_eq!(health(&sim, off), 100.0, "no damage while it has breath");
        assert!(
            sim.diving(off).unwrap().left_s > 0.3,
            "{:?}",
            sim.diving(off)
        );
        hashes.push(sim.state_hash());
        let (ticks, more) = until(&mut sim, 1200, |s| s.world().entity(off).unwrap().is_down());
        events.extend(more);
        assert!(
            (614..=626).contains(&ticks),
            "ten seconds of health, less the five that went by: {ticks}"
        );
        hashes.push(sim.state_hash());
        // Ten seconds of breath with the block on: twenty seconds under water in all, ten of
        // breath and ten of health, so five seconds after the other one.
        let (ticks, more) = until(&mut sim, 1200, |s| s.world().entity(on).unwrap().is_down());
        events.extend(more);
        assert!((294..=306).contains(&ticks), "five seconds more: {ticks}");
        hashes.push(sim.state_hash());
        // The engine's thirty seconds without a block: forty seconds in all, twenty more.
        let (ticks, more) = until(&mut sim, 1800, |s| {
            s.world().entity(bare).unwrap().is_down()
        });
        events.extend(more);
        assert!(
            (1194..=1206).contains(&ticks),
            "twenty seconds more: {ticks}"
        );
        hashes.push(sim.state_hash());
        // Down, they stay down: no breath is spent for a body that is down, and no second
        // `down`.
        events.extend(run(&mut sim, 600));
        hashes.push(sim.state_hash());
        (sim, [on, off, bare, high], events, hashes)
    };
    let (sim, [on, off, bare, high], events, hashes) = play();
    let (_, _, events_again, hashes_again) = play();
    assert_eq!(hashes, hashes_again, "the same run twice, stage by stage");
    assert_eq!(events, events_again);
    for id in [on, off, bare] {
        assert!(sim.world().entity(id).unwrap().is_down(), "{events:?}");
        assert_eq!(health(&sim, id), 0.0, "dead is dead");
    }
    // Drowning while wading is the death of a diver: the character its own author, the water
    // the cause, and no hit that downed it. Each went under once, and never came out.
    let downs: Vec<&Event> = events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Down { .. }))
        .collect();
    assert_eq!(downs.len(), 3, "{events:?}");
    for event in downs {
        let EventKind::Down {
            who,
            target,
            zone,
            delayed,
            cause,
            ..
        } = &event.kind
        else {
            panic!("{event:?}")
        };
        assert_eq!(who, target, "its own author: {event:?}");
        assert!(zone.is_none() && *delayed, "{event:?}");
        assert_eq!(*cause, Some(Cause::Drowning), "{event:?}");
    }
    for id in [on, off, bare] {
        assert_eq!(
            count(
                &events,
                |k| matches!(k, EventKind::Dived { who, .. } if *who == id)
            ),
            1,
            "{events:?}"
        );
    }
    assert_eq!(
        count(&events, |k| matches!(k, EventKind::Surfaced { .. })),
        0
    );
    // The tall one in the same water: no breath kept, nothing said, nothing lost, on its feet.
    assert!(sim.diving(high).is_none());
    assert_eq!(health(&sim, high), 100.0);
    assert!(!sim.world().entity(high).unwrap().is_down());
    assert_eq!(
        count(
            &events,
            |k| matches!(k, EventKind::Dived { who, .. } if *who == high)
        ),
        0
    );
}

#[test]
fn crouching_in_waist_deep_water_spends_breath_and_standing_up_brings_it_back() {
    // Water 1.2 m deep, to the waist of a character of 1.65 m at the eye: standing, its head
    // is over the surface and nothing is spent; crouched, at 0.55 of its height (0.91 m at
    // the eye), its head is under, and it spends its breath; standing up brings it back, the
    // whole of it in six seconds. The same crouch on dry land keeps no breath.
    const LEVEL: f64 = 1.2;
    const EYE: f64 = 1.65;
    let play = || {
        let mut world = pond(LEVEL);
        let wet = wader_as(&mut world, [7.0, 0.0, 0.0], Character::default());
        let dry = wader_as(&mut world, [-5.0, 0.0, 0.0], Character::default());
        let mut sim = Sim::new(world).unwrap();
        settle(&mut sim);
        let mut events = sim.take_events();
        let mut hashes = vec![sim.state_hash()];
        let dived_of = |events: &[Event], who: EntityId| {
            count(
                events,
                |k| matches!(k, EventKind::Dived { who: w, .. } if *w == who),
            )
        };
        let surfaced_of = |events: &[Event], who: EntityId| {
            count(
                events,
                |k| matches!(k, EventKind::Surfaced { who: w, .. } if *w == who),
            )
        };
        // Standing in waist-deep water: its head is over the surface. A second of it: nothing.
        events.extend(run(&mut sim, 60));
        assert!(sim.diving(wet).is_none() && sim.diving(dry).is_none());
        assert_eq!(
            dived_of(&events, wet) + dived_of(&events, dry),
            0,
            "{events:?}"
        );
        hashes.push(sim.state_hash());
        // The crouch by name, its middle notch: the body sinks, and from the tick its eye is
        // under the surface it spends its breath: `dived`, once.
        let crouch = Input {
            stance: Stance::Crouch,
            stance_height: 0.5,
            ..Input::default()
        };
        for id in [wet, dry] {
            sim.set_input(id, crouch.clone()).unwrap();
        }
        let (went, more) = until(&mut sim, 120, |s| s.diving(wet).is_some_and(|d| d.under));
        events.extend(more);
        assert!(
            (6..=14).contains(&went),
            "under as the body sinks, in a quarter of a second: {went}"
        );
        assert_eq!(dived_of(&events, wet), 1, "{events:?}");
        assert!(sim.diving(dry).is_none(), "a crouch on dry land is no dive");
        // Three seconds crouched: 0.29 m under the surface, the tick it went under and the 180
        // since spent of its breath, and no health lost.
        events.extend(run(&mut sim, 180));
        let diving = sim.diving(wet).unwrap();
        assert!(diving.under, "{diving:?}");
        assert!(
            (diving.eye_depth_m - (LEVEL - 0.55 * EYE)).abs() < 1e-3,
            "{diving:?}"
        );
        assert!(
            (diving.left_s - (SWIM_BREATH_DEFAULT_S - 181.0 * DT)).abs() < 1e-9,
            "{diving:?}"
        );
        assert_eq!(diving.breath_s, SWIM_BREATH_DEFAULT_S);
        assert_eq!(sim.posture(wet).unwrap().stance(), Stance::Crouch);
        assert_eq!(health(&sim, wet), 100.0);
        hashes.push(sim.state_hash());
        // Standing up: every tick until its eye is out spends its breath, `surfaced` says the
        // tick it comes out, and from that tick the breath comes back.
        for id in [wet, dry] {
            sim.set_input(id, Input::default()).unwrap();
        }
        let spent_before = sim.diving(wet).unwrap().left_s;
        let mut came = 0;
        let out;
        loop {
            came += 1;
            events.extend(tick(&mut sim));
            let d = sim.diving(wet).unwrap();
            if !d.under {
                out = d.left_s;
                assert_eq!(d.eye_depth_m, 0.0, "{d:?}");
                break;
            }
            assert!(
                (d.left_s - (spent_before - f64::from(came) * DT)).abs() < 1e-9,
                "every tick under spends its breath: {d:?}"
            );
            assert!(came < 120, "still under after {came} ticks");
        }
        assert!(
            (13..=22).contains(&came),
            "out as the body rises, in a third of a second: {came}"
        );
        // `surfaced` says the tick it comes out; that tick spends nothing and is the first to
        // bring breath back.
        assert_eq!(surfaced_of(&events, wet), 1, "{events:?}");
        assert!(
            (out - (spent_before - f64::from(came - 1) * DT
                + SWIM_BREATH_DEFAULT_S / BREATH_RECOVER_S * DT))
                .abs()
                < 1e-9,
            "the tick it came out spent nothing and already brought some back: {out} after {came} ticks"
        );
        hashes.push(sim.state_hash());
        // The rest comes back at the same rate, the whole of it within six seconds, and then
        // nothing is kept. Nothing was lost.
        let per_tick = SWIM_BREATH_DEFAULT_S / BREATH_RECOVER_S * DT;
        let (whole, more) = until(&mut sim, 400, |s| s.diving(wet).is_none());
        events.extend(more);
        assert!(
            (f64::from(whole) - (SWIM_BREATH_DEFAULT_S - out) / per_tick).abs() <= 1.5,
            "what is left comes back at {per_tick} a tick: {whole} ticks"
        );
        assert!(
            whole <= (BREATH_RECOVER_S / DT) as u32,
            "whole again within six seconds: {whole}"
        );
        assert_eq!(health(&sim, wet), 100.0);
        assert_eq!(sim.posture(wet).unwrap().stance(), Stance::Stand);
        assert!(sim.diving(dry).is_none());
        assert_eq!(dived_of(&events, dry) + surfaced_of(&events, dry), 0);
        hashes.push(sim.state_hash());
        (sim, wet, dry, events, hashes)
    };
    let (sim, wet, dry, events, hashes) = play();
    let (_, _, _, events_again, hashes_again) = play();
    assert_eq!(hashes, hashes_again, "the same run twice, stage by stage");
    assert_eq!(events, events_again);
    assert_eq!(sim.diving(wet), None);
    assert_eq!(sim.diving(dry), None);
}

#[test]
fn a_breath_that_is_no_breath_is_refused_by_name() {
    // The document refuses a breath of no seconds, a negative one, more than an hour and one
    // that is not a number, naming the field; a world that carries one is refused by the
    // simulation the same way. (The numbers go in afterwards: an entity is checked as it is
    // added.)
    for bad in [0.0, -5.0, SWIM_BREATH_MAX_S + 1.0, f64::NAN, f64::INFINITY] {
        let mut world = pond(6.0);
        let id = diver(&mut world, [7.0, 4.5, 0.0], Swim::on());
        world.entity_mut(id).unwrap().components = vec![Component::Character(Character {
            swim: Some(Swim {
                breath_s: Some(bad),
                ..Swim::on()
            }),
            ..Character::default()
        })];
        let Err(err) = Sim::new(world) else {
            panic!("{bad} s of breath was taken");
        };
        let err = err.to_string();
        assert!(err.contains("character.swim.breath_s"), "{bad}: {err}");
    }
}

#[test]
fn a_drowned_body_floats_with_its_chest_at_the_surface_and_a_flow_carries_it() {
    // A river 3 m deep, flowing east at 2 m/s, and two bodies lying drowned on its bed 10 m
    // apart: one had the `swim` block, one never did. The dead do not swim, they are buoyant:
    // both float, block or none, and the water carries both as it carries a swimmer.
    let make = || {
        let mut world = river(3.0, [2.0, 0.0]);
        let plain = dead(&mut world, [0.0, 0.0, -5.0], Character::default());
        let swimmer = dead(
            &mut world,
            [0.0, 0.0, 5.0],
            Character {
                swim: Some(Swim::on()),
                ..Character::default()
            },
        );
        (world, plain, swimmer)
    };
    let (world, plain, swimmer) = make();
    let mut sim = Sim::new(world).unwrap();
    let both = [plain, swimmer];
    // The first tick: neither leaps to the surface. Each is afloat from it, carried by the
    // whole flow, and rises by one tick of the buoyancy.
    tick(&mut sim);
    for id in both {
        assert!(sim.body(id).unwrap().swimming, "afloat from the first tick");
        let at = pos(&sim, id);
        assert!(
            (at[1] - DIVE_BUOYANCY_MPS * DT).abs() < 1e-9,
            "one tick up: {}",
            at[1]
        );
        let v = sim.body(id).unwrap().velocity;
        assert!(
            (v[0] - 2.0).abs() < 1e-9
                && (v[1] - DIVE_BUOYANCY_MPS).abs() < 1e-9
                && v[2].abs() < 1e-9,
            "the flow and the rise: {v:?}"
        );
    }
    // Only the one with the block is said to swim, as `sim.state` says it: the other floats
    // all the same.
    assert_eq!(sim.swimming(plain), None);
    assert_eq!(sim.swimming(swimmer), Some(true));
    // 2.7 m at 0.5 m/s is 324 ticks, and there each rests: its chest at the surface, where
    // a body hanging at a living swimmer's depth kept its head a metre and a half under. (The
    // tick it arrives in it still says it rises, as a diver at its bed does; the next it
    // rests.)
    let (ticks, _) = until(&mut sim, 400, |s| {
        both.iter().all(|id| {
            (pos(s, *id)[1] - (3.0 - DROWNED_FLOAT_DEPTH_M)).abs() < 1e-9
                && s.body(*id).is_some_and(|b| b.velocity[1] == 0.0)
        })
    });
    assert!(
        (323..=328).contains(&ticks),
        "2.7 m at 0.5 m/s, and the tick it rests in: {ticks}"
    );
    let t = f64::from(ticks + 1) * DT;
    for id in both {
        let at = pos(&sim, id);
        assert!(
            (at[1] + DROWNED_FLOAT_DEPTH_M - 3.0).abs() < 1e-9,
            "its chest at the surface: {}",
            at[1] + DROWNED_FLOAT_DEPTH_M
        );
        assert!(
            (at[0] - 2.0 * t).abs() < 1e-6,
            "carried by the whole flow: {} after {t} s",
            at[0]
        );
        let v = sim.body(id).unwrap().velocity;
        assert!(
            (v[0] - 2.0).abs() < 1e-9 && v[1].abs() < 1e-9 && v[2].abs() < 1e-9,
            "at rest on the water, going with it: {v:?}"
        );
        assert!(sim.body(id).unwrap().grounded);
    }
    // Ten seconds more: still at the surface, 20 m further down the river. And the same run
    // twice is the same state.
    run(&mut sim, 600);
    for id in both {
        let at = pos(&sim, id);
        assert!(
            (at[1] - (3.0 - DROWNED_FLOAT_DEPTH_M)).abs() < 1e-9,
            "it stays: {}",
            at[1]
        );
        assert!(
            (at[0] - 2.0 * (t + 10.0)).abs() < 1e-6,
            "and goes on down the river: {}",
            at[0]
        );
    }
    let (world, ..) = make();
    let mut twice = Sim::new(world).unwrap();
    twice.step(ticks + 1 + 600);
    assert_eq!(sim.state_hash(), twice.state_hash(), "the same run twice");
}

#[test]
fn the_living_float_not_and_water_too_shallow_to_float_holds_a_body_on_its_bed() {
    assert_eq!(
        DROWNED_FLOAT_DEPTH_M,
        Character::default().radius_m,
        "a body lying on its side, the middle of it a radius over its base"
    );
    // The same river, still: beside a drowned body a living character without the block
    // stands on the bed, where it was placed. The change is the dead's.
    let mut world = river(3.0, [0.0, 0.0]);
    let wader = add_character(&mut world, [0.0, 0.0, -5.0]);
    let drowned = dead(&mut world, [0.0, 0.0, 5.0], Character::default());
    let mut sim = Sim::new(world).unwrap();
    run(&mut sim, 400);
    assert_eq!(sim.swimming(wader), None, "no block: it never swims");
    assert!(pos(&sim, wader)[1].abs() < 1e-9, "on the bed, as before");
    assert!(
        (pos(&sim, drowned)[1] - 2.7).abs() < 1e-9,
        "the dead one floats"
    );

    // A pond 1.4 m deep, less than a character wades: nothing to float in. A drowned body
    // lies on its bed.
    let mut world = pond(1.4);
    let shallow = dead(&mut world, [7.0, 0.0, 0.0], Character::default());
    let mut sim = Sim::new(world).unwrap();
    run(&mut sim, 400);
    assert_eq!(sim.swimming(shallow), None, "too shallow to float in");
    assert!(pos(&sim, shallow)[1].abs() < 1e-9, "on the bed");

    // And on dry land a body that is down lies where it was put.
    let mut world = flat_world(0.0);
    let ashore = dead(&mut world, [5.0, 0.0, 5.0], Character::default());
    let mut sim = Sim::new(world).unwrap();
    run(&mut sim, 400);
    assert_eq!(sim.swimming(ashore), None);
    assert!((pos(&sim, ashore)[1]).abs() < 1e-9, "on the ground");
    assert_eq!(pos(&sim, ashore), [5.0, 0.0, 5.0]);
}
