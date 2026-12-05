//! Falls: what a landing costs a character with health (`docs/design/falls.md`). Every drop
//! is closed form: a character whose feet start `h` metres above the ground, at rest, lands
//! at `sqrt(2 g h)`, within one tick of gravity (`g * DT`) of it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character_with, add_shape, flat_world, pos, settle};
use gamecraft_sim::{
    DT, Event, FALL_DAMAGE_PER_MPS, FALL_DOWN_MPS, FALL_FATAL_MPS, FALL_SAFE_MPS, GRAVITY_MPS2,
    Input, Sim,
};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Health, ShapeKind, World};
use serde_json::Value;

/// One tick of gravity: the most the speed at the end of the landing tick is above the
/// closed-form speed of the drop.
const ONE_TICK_MPS: f64 = GRAVITY_MPS2 * DT;
/// A full default health.
const FULL: f64 = 100.0;

/// The closed-form speed of a drop of `h` metres.
fn impact(h: f64) -> f64 {
    (2.0 * GRAVITY_MPS2 * h).sqrt()
}

/// The height whose closed-form impact speed is `v`.
fn drop_of(v: f64) -> f64 {
    v * v / (2.0 * GRAVITY_MPS2)
}

/// The health of a fall in `speed_mps`: linear over the safe speed, 100 at the down speed.
fn fall_damage(speed_mps: f64) -> f64 {
    FALL_DAMAGE_PER_MPS * (speed_mps - FALL_SAFE_MPS)
}

/// A flat world at height 0 with a character that has `health`, its feet `h` metres above
/// the ground at (`x`, 0).
fn dropped(h: f64, x: f64, health: Health) -> (Sim, EntityId) {
    let mut world = flat_world(0.0);
    let id = faller(&mut world, [x, h, 0.0], health);
    let sim = Sim::new(world).unwrap();
    (sim, id)
}

/// A character with `health` at `position`.
fn faller(world: &mut World, position: [f64; 3], health: Health) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "faller".into(),
            position,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(health),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

fn grounded(sim: &Sim, id: EntityId) -> bool {
    sim.body(id).unwrap().grounded
}

/// Steps until `id` lands (it was in the air): the events seen meanwhile and the tick it
/// landed in.
fn land(sim: &mut Sim, id: EntityId, ticks: u32) -> (Vec<Event>, u64) {
    assert!(!grounded(sim, id), "it starts in the air");
    let mut events = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        events.extend(sim.take_events());
        if grounded(sim, id) {
            return (events, sim.tick());
        }
    }
    panic!("never landed within {ticks} ticks");
}

/// Steps until `id` has left the ground it stood on and landed again: the events and the
/// tick it landed in.
fn reland(sim: &mut Sim, id: EntityId, ticks: u32) -> (Vec<Event>, u64) {
    assert!(grounded(sim, id), "it starts on the ground");
    let mut events = Vec::new();
    let mut left = false;
    for _ in 0..ticks {
        sim.step(1);
        events.extend(sim.take_events());
        if !grounded(sim, id) {
            left = true;
        } else if left {
            return (events, sim.tick());
        }
    }
    panic!("never left the ground and landed within {ticks} ticks");
}

fn of_kind(events: &[Event], name: &str) -> Vec<Value> {
    events
        .iter()
        .filter(|e| e.kind.name() == name)
        .map(|e| serde_json::to_value(e).unwrap())
        .collect()
}

fn field<'a>(event: &'a Value, name: &str) -> &'a Value {
    event
        .get(name)
        .unwrap_or_else(|| panic!("no `{name}` in {event}"))
}

fn number(event: &Value, name: &str) -> f64 {
    field(event, name)
        .as_f64()
        .unwrap_or_else(|| panic!("`{name}` is not a number in {event}"))
}

/// Whether `speed` is the closed-form speed of a drop of `h`, within one tick.
fn is_the_speed_of(speed: f64, h: f64) -> bool {
    (speed - impact(h)).abs() <= ONE_TICK_MPS + 1e-9
}

/// The events are one `fall` of `who` at the closed-form speed of a drop of `h`, then a
/// `down` of `who` by itself when `downed`; the fall's damage.
fn check_fall(events: &[Event], who: EntityId, tick: u64, h: f64, downed: bool) -> f64 {
    let falls = of_kind(events, "fall");
    assert_eq!(falls.len(), 1, "one fall event, got {falls:?}");
    let fall = &falls[0];
    assert_eq!(fall["event"], "fall");
    assert_eq!(fall["tick"].as_u64(), Some(tick));
    assert_eq!(fall["who"].as_u64(), Some(who.0));
    assert_eq!(
        fall.as_object().unwrap().len(),
        5,
        "tick, event, who, speed_mps and damage: {fall}"
    );
    let speed = number(fall, "speed_mps");
    assert!(is_the_speed_of(speed, h), "speed {speed}, a drop of {h} m");
    let downs = of_kind(events, "down");
    if downed {
        assert_eq!(downs.len(), 1, "{events:?}");
        assert_eq!(downs[0]["tick"].as_u64(), Some(tick));
        assert_eq!(downs[0]["who"].as_u64(), Some(who.0));
        assert_eq!(downs[0]["target"].as_u64(), Some(who.0));
        assert!(
            events.iter().position(|e| e.kind.name() == "fall")
                < events.iter().position(|e| e.kind.name() == "down"),
            "the fall comes before the down it causes"
        );
    } else {
        assert!(downs.is_empty(), "{events:?}");
    }
    number(fall, "damage")
}

#[test]
fn a_drop_of_1_5_m_hurts_nobody() {
    let (mut sim, id) = dropped(1.5, 0.0, Health::default());
    let (events, _) = land(&mut sim, id, 120);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(health(&sim, id), FULL);
    assert_eq!(pos(&sim, id)[1], 0.0);
    assert!(impact(1.5) < FALL_SAFE_MPS);
}

#[test]
fn a_drop_of_4_m_hurts() {
    let (mut sim, id) = dropped(4.0, 0.0, Health::default());
    let (events, tick) = land(&mut sim, id, 120);
    let damage = check_fall(&events, id, tick, 4.0, false);
    let left = health(&sim, id);
    assert!(
        (damage - (FULL - left)).abs() < 1e-9,
        "damage {damage}, health {left}"
    );
    let speed = number(&of_kind(&events, "fall")[0], "speed_mps");
    assert!(
        (damage - fall_damage(speed)).abs() < 1e-9,
        "linear: {damage}"
    );
    assert!(left > 0.0 && left < FULL, "hurt, not down: {left}");
    assert!(impact(4.0) > FALL_SAFE_MPS && impact(4.0) < FALL_DOWN_MPS);

    // A jump afterwards is a jump: nothing.
    sim.set_input(
        id,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut again = Vec::new();
    for _ in 0..240 {
        sim.step(1);
        again.extend(sim.take_events());
    }
    assert!(again.is_empty(), "{again:?}");
    assert_eq!(health(&sim, id), left);
}

#[test]
fn a_drop_of_8_m_downs() {
    let (mut sim, id) = dropped(8.0, 0.0, Health::default());
    let (events, tick) = land(&mut sim, id, 120);
    let damage = check_fall(&events, id, tick, 8.0, true);
    assert_eq!(damage, FULL);
    assert_eq!(health(&sim, id), 0.0);
    assert!(impact(8.0) >= FALL_DOWN_MPS && impact(8.0) < FALL_FATAL_MPS);
    // Down: no input moves it.
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    let before = pos(&sim, id);
    sim.step(120);
    assert_eq!(pos(&sim, id), before);
    assert!(sim.take_events().is_empty());
}

#[test]
fn a_drop_of_20_m_downs_at_once() {
    let (mut sim, id) = dropped(20.0, 0.0, Health::default());
    let (events, tick) = land(&mut sim, id, 240);
    let damage = check_fall(&events, id, tick, 20.0, true);
    assert_eq!(damage, FULL);
    assert_eq!(health(&sim, id), 0.0);
    assert!(impact(20.0) >= FALL_FATAL_MPS);
}

#[test]
fn more_health_survives_what_downs_a_soldier_until_the_fatal_speed() {
    // At 8 m it loses what a soldier has and more (a soldier is down), and stays up.
    let (mut sim, id) = dropped(8.0, 0.0, tough());
    let (events, tick) = land(&mut sim, id, 120);
    let damage = check_fall(&events, id, tick, 8.0, false);
    assert!((1000.0 - damage - health(&sim, id)).abs() < 1e-9);
    let speed = number(&of_kind(&events, "fall")[0], "speed_mps");
    assert!(
        (damage - fall_damage(speed)).abs() < 1e-9,
        "linear: {damage}"
    );
    assert!(damage > FULL, "more than a soldier has: {damage}");
    assert!(!sim.world().entity(id).unwrap().is_down());
    // A soldier is down by the same drop.
    let (mut sim, soldier) = dropped(8.0, 0.0, Health::default());
    let (events, tick) = land(&mut sim, soldier, 120);
    assert_eq!(check_fall(&events, soldier, tick, 8.0, true), FULL);
    // From 20 m nobody does, whatever its health: all of it.
    let (mut sim, id) = dropped(20.0, 0.0, tough());
    let (events, tick) = land(&mut sim, id, 240);
    assert_eq!(check_fall(&events, id, tick, 20.0, true), 1000.0);
    assert_eq!(health(&sim, id), 0.0);
}

/// Ten times a soldier's health.
fn tough() -> Health {
    Health {
        max: 1000.0,
        current: 1000.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

#[test]
fn armor_does_not_count_for_a_fall() {
    let armored = Health {
        max: 100.0,
        current: 100.0,
        armor: 90.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    };
    let (mut plain, plain_id) = dropped(4.0, 0.0, Health::default());
    let (mut vested, vested_id) = dropped(4.0, 0.0, armored);
    let (plain_events, _) = land(&mut plain, plain_id, 120);
    let (vested_events, _) = land(&mut vested, vested_id, 120);
    let left = health(&vested, vested_id);
    assert_eq!(health(&plain, plain_id), left);
    // Linear in the landing speed, with nothing taken off for the armor: the same 4 m drop
    // leaves about half the health, vested or not.
    for events in [&plain_events, &vested_events] {
        let speed = number(&of_kind(events, "fall")[0], "speed_mps");
        assert!((FULL - left - fall_damage(speed)).abs() < 1e-9);
    }
    assert!(
        left > FULL / 3.0 && left < FULL * 2.0 / 3.0,
        "about half: {left}"
    );
}

#[test]
fn a_jump_on_flat_ground_hurts_nobody() {
    let (mut sim, id) = dropped(0.0, 0.0, Health::default());
    settle(&mut sim);
    sim.take_events();
    assert!(Character::default().jump_speed_mps + ONE_TICK_MPS < FALL_SAFE_MPS);
    sim.set_input(
        id,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut landings = 0;
    let mut left = false;
    for _ in 0..600 {
        sim.step(1);
        assert!(sim.take_events().is_empty());
        if !grounded(&sim, id) {
            left = true;
        } else if left {
            landings += 1;
            left = false;
        }
    }
    assert!(
        landings >= 3,
        "it jumped again and again ({landings} landings)"
    );
    assert_eq!(health(&sim, id), FULL);
}

#[test]
fn walking_off_a_roof_downs_a_soldier() {
    // A flat roof 7 m up (a box 20 m by 20 m), the soldier on it running north off the edge.
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [20.0, 7.0, 20.0],
        [0.0, 0.0, 10.0],
        0.0,
        true,
    );
    let id = faller(&mut world, [0.0, 7.0, 19.8], Health::default());
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.take_events();
    assert!(grounded(&sim, id), "stands on the roof");
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        },
    )
    .unwrap();
    let (events, tick) = reland(&mut sim, id, 600);
    assert_eq!(pos(&sim, id)[1], 0.0, "on the ground");
    assert_eq!(check_fall(&events, id, tick, 7.0, true), FULL);
    assert_eq!(health(&sim, id), 0.0);
}

#[test]
fn landing_on_a_roof_counts_too() {
    // From 4 m above a roof: the same as 4 m above the ground.
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [20.0, 30.0, 20.0],
        [0.0, 0.0, 0.0],
        0.0,
        true,
    );
    let id = faller(&mut world, [0.0, 34.0, 0.0], Health::default());
    let mut sim = Sim::new(world).unwrap();
    let (events, tick) = land(&mut sim, id, 120);
    assert_eq!(pos(&sim, id)[1], 30.0);
    check_fall(&events, id, tick, 4.0, false);
}

#[test]
fn a_character_without_health_is_never_hurt() {
    let mut world = flat_world(0.0);
    let id = add_character_with(&mut world, [0.0, 20.0, 0.0], Character::default());
    let mut sim = Sim::new(world).unwrap();
    let (events, _) = land(&mut sim, id, 240);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(pos(&sim, id)[1], 0.0);
}

#[test]
fn a_downed_character_landing_again_is_silent() {
    let (mut sim, id) = dropped(8.0, 0.0, Health::default());
    land(&mut sim, id, 120);
    sim.take_events();
    // Moved by hand, high up: it falls again, and nothing more happens.
    let mut world = sim.world().clone();
    world.entity_mut(id).unwrap().position = [5.0, 12.0, 0.0];
    sim.replace_world(world).unwrap();
    let (events, _) = reland(&mut sim, id, 240);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(health(&sim, id), 0.0);
}

#[test]
fn the_same_run_twice_gives_the_same_hash_every_tick() {
    let play = || {
        let mut world = flat_world(0.0);
        for (x, h) in [(0.0, 4.0), (10.0, 9.0), (20.0, 1.0)] {
            faller(&mut world, [x, h, 0.0], Health::default());
        }
        let mut sim = Sim::new(world).unwrap();
        let mut hashes = Vec::new();
        let mut events = Vec::new();
        for _ in 0..240 {
            sim.step(1);
            hashes.push(sim.state_hash());
            events.extend(sim.take_events());
        }
        (hashes, events)
    };
    let (a, ea) = play();
    let (b, eb) = play();
    assert_eq!(a, b);
    assert_eq!(ea, eb);
    assert_eq!(of_kind(&ea, "fall").len(), 2, "the 4 m and the 9 m drops");
    assert_eq!(of_kind(&ea, "down").len(), 1, "the 9 m drop");
    // The hash moved from the start (health was lost), and only once a landing hurt.
    assert_ne!(a[0], a[239]);
}

#[test]
fn the_fall_event_is_about_who_and_nobody_else() {
    let (mut sim, id) = dropped(5.0, 0.0, Health::default());
    let (events, _) = land(&mut sim, id, 120);
    let kind = events
        .iter()
        .find(|e| e.kind.name() == "fall")
        .map(|e| e.kind.clone())
        .unwrap();
    assert_eq!(kind.who(), Some(id));
    assert_eq!(kind.target(), None);
}

#[test]
fn the_constants_match_their_drops() {
    // Ordered, checked at compile time.
    const _: () = assert!(FALL_SAFE_MPS < FALL_DOWN_MPS && FALL_DOWN_MPS < FALL_FATAL_MPS);
    assert!(
        (drop_of(FALL_SAFE_MPS) - 1.8).abs() < 0.1,
        "{}",
        drop_of(FALL_SAFE_MPS)
    );
    assert!(
        (drop_of(FALL_DOWN_MPS) - 6.7).abs() < 0.1,
        "{}",
        drop_of(FALL_DOWN_MPS)
    );
    assert!(
        (drop_of(FALL_FATAL_MPS) - 13.0).abs() < 0.1,
        "{}",
        drop_of(FALL_FATAL_MPS)
    );
    // A full default health between the safe and the down speed.
    assert!((fall_damage(FALL_DOWN_MPS) - FULL).abs() < 1e-9);
    assert_eq!(fall_damage(FALL_SAFE_MPS), 0.0);
}
