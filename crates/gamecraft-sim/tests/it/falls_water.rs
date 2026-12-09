//! A fall into water (`docs/design/falls.md`, *In water*): water deep enough to swim in
//! softens a landing by the speed the body entered it with: nothing up to the water's safe
//! entry speed, the line over it, all of it from the water's fatal entry speed; whoever lands
//! where (a swimmer on the surface, anybody else on the bed under it). Water too shallow to
//! swim in is ground. Every drop is closed form: the speed at the surface is that of the drop
//! from the feet to it, within one tick of gravity (`g * DT`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{flat_world, pos};
use gamecraft_sim::{
    DT, Event, FALL_DAMAGE_PER_MPS, FALL_DOWN_MPS, GRAVITY_MPS2, Input, Sim, WADE_MAX_DEPTH_M,
    WATER_FATAL_ENTRY_MPS, WATER_SAFE_ENTRY_MPS,
};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Health, Swim, Water, World};
use serde_json::Value;

/// One tick of gravity: the most the speed at the end of a tick is above the closed-form
/// speed of the drop.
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

/// The health a fall takes by its speed: linear over the safe speed.
fn line_over(speed_mps: f64, safe_mps: f64) -> f64 {
    FALL_DAMAGE_PER_MPS * (speed_mps - safe_mps)
}

/// Whether `speed` is the closed-form speed of a drop of `h`, within one tick.
fn is_the_speed_of(speed: f64, h: f64) -> bool {
    (speed - impact(h)).abs() <= ONE_TICK_MPS + 1e-9
}

/// A flat world at height 0 with a pond `level` metres deep from x = 2 to x = 12, z from -20
/// to 20.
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

/// A character with `health` and the `swim` block `swim` at `position`.
fn faller(world: &mut World, position: [f64; 3], swim: Option<Swim>, health: Health) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "faller".into(),
            position,
            components: vec![
                Component::Character(Character {
                    swim,
                    ..Character::default()
                }),
                Component::Health(health),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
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

/// A character with its feet `h` metres above the bed of the pond `level` metres deep, at
/// (`7`, 0), with the `swim` block `swim`.
fn dropped_in(level: f64, h: f64, swim: Option<Swim>, health: Health) -> (Sim, EntityId) {
    let mut world = pond(level);
    let id = faller(&mut world, [7.0, h, 0.0], swim, health);
    let sim = Sim::new(world).unwrap();
    (sim, id)
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// Steps until `id` lands (it was in the air): the events seen meanwhile and the tick it
/// landed in.
fn land(sim: &mut Sim, id: EntityId, ticks: u32) -> (Vec<Event>, u64) {
    assert!(!sim.body(id).unwrap().grounded, "it starts in the air");
    let mut events = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        events.extend(sim.take_events());
        if sim.body(id).unwrap().grounded {
            return (events, sim.tick());
        }
    }
    panic!("never landed within {ticks} ticks");
}

fn of_kind(events: &[Event], name: &str) -> Vec<Value> {
    events
        .iter()
        .filter(|e| e.kind.name() == name)
        .map(|e| serde_json::to_value(e).unwrap())
        .collect()
}

fn number(event: &Value, name: &str) -> f64 {
    event
        .get(name)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("`{name}` is not a number in {event}"))
}

/// The one `fall` of `who` in `events`, in the tick it landed: it, with the tick.
fn the_fall(events: &[Event], who: EntityId, tick: u64) -> Value {
    let falls = of_kind(events, "fall");
    assert_eq!(falls.len(), 1, "one fall event, got {falls:?}");
    let fall = &falls[0];
    assert_eq!(fall["who"].as_u64(), Some(who.0));
    assert_eq!(fall["tick"].as_u64(), Some(tick));
    fall.clone()
}

/// The `down` events of `who` are as many as `n`, the first in the tick `tick`.
fn downs_are(events: &[Event], who: EntityId, tick: u64, n: usize) {
    let downs = of_kind(events, "down");
    assert_eq!(downs.len(), n, "{events:?}");
    if n > 0 {
        assert_eq!(downs[0]["who"].as_u64(), Some(who.0));
        assert_eq!(downs[0]["target"].as_u64(), Some(who.0));
        assert_eq!(downs[0]["tick"].as_u64(), Some(tick));
    }
}

#[test]
fn a_fall_into_deep_water_costs_nothing_up_to_its_safe_entry_speed() {
    // A pond 3 m deep. From 10 m the feet reach the surface after 7 m, at 11.7 m/s: a fall
    // that downs a soldier on the ground. It goes on to the bed, and nobody is hurt: no
    // `fall`, a `splash` where the feet went in.
    assert!(impact(7.0) > FALL_DOWN_MPS && impact(7.0) < WATER_SAFE_ENTRY_MPS);
    let (mut sim, id) = dropped_in(3.0, 10.0, None, Health::default());
    assert_eq!(sim.water_entry(id), None, "in the air, over the water");
    let (events, tick) = land(&mut sim, id, 200);
    assert_eq!(pos(&sim, id)[1], 0.0, "on the bed, under the surface");
    assert_eq!(sim.water_depth(id), Some(3.0));
    assert_eq!(
        health(&sim, id),
        FULL,
        "the water it fell through carried it"
    );
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    downs_are(&events, id, tick, 0);
    assert_eq!(of_kind(&events, "splash").len(), 1, "{events:?}");
    assert_eq!(sim.water_entry(id), None, "spent by the landing");
    // The same drop onto the ground next to the pond is the fall it always was.
    let mut world = flat_world(0.0);
    let dry = faller(&mut world, [30.0, 10.0, 0.0], None, Health::default());
    let mut sim = Sim::new(world).unwrap();
    let (events, tick) = land(&mut sim, dry, 200);
    let fall = the_fall(&events, dry, tick);
    assert!(is_the_speed_of(number(&fall, "speed_mps"), 10.0));
    downs_are(&events, dry, tick, 1);
    // A swimmer by the same fall lands on the surface, as it did before.
    let (mut sim, id) = dropped_in(3.0, 10.0, Some(Swim::on()), Health::default());
    let (events, tick) = land(&mut sim, id, 200);
    assert!((pos(&sim, id)[1] - 1.5).abs() < 1e-9, "on the surface");
    assert_eq!(sim.swimming(id), Some(true));
    assert_eq!(health(&sim, id), FULL);
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    downs_are(&events, id, tick, 0);
}

#[test]
fn above_the_safe_entry_speed_deep_water_costs_the_line_over_it() {
    // From 20 m: 17 m to the surface, 18.3 m/s, 2.3 m/s over the safe entry speed: 41 of a
    // soldier's 100. Said with the speed at the surface, not the faster one at the bed.
    assert!(impact(17.0) > WATER_SAFE_ENTRY_MPS && impact(17.0) < WATER_FATAL_ENTRY_MPS);
    let (mut sim, id) = dropped_in(3.0, 20.0, None, Health::default());
    let (events, tick) = land(&mut sim, id, 300);
    let fall = the_fall(&events, id, tick);
    let speed = number(&fall, "speed_mps");
    assert!(is_the_speed_of(speed, 17.0), "{speed}");
    assert!(
        !is_the_speed_of(speed, 20.0),
        "not the bed's speed: {speed}"
    );
    let damage = number(&fall, "damage");
    assert!(
        (damage - line_over(speed, WATER_SAFE_ENTRY_MPS)).abs() < 1e-9,
        "{damage}"
    );
    assert!((damage - (FULL - health(&sim, id))).abs() < 1e-9);
    assert!(damage > 38.0 && damage < 44.0, "{damage}");
    assert_eq!(pos(&sim, id)[1], 0.0, "on the bed");
    downs_are(&events, id, tick, 0);
    // A swimmer by the same fall loses the same, on the surface.
    let (mut sim, id) = dropped_in(3.0, 20.0, Some(Swim::on()), Health::default());
    let (events, tick) = land(&mut sim, id, 300);
    let fall = the_fall(&events, id, tick);
    assert!((number(&fall, "damage") - damage).abs() < 1e-9);
    assert_eq!(sim.swimming(id), Some(true));
    // On the ground the same 20 m downs at once.
    let mut world = flat_world(0.0);
    let dry = faller(&mut world, [30.0, 20.0, 0.0], None, Health::default());
    let mut sim = Sim::new(world).unwrap();
    let (events, tick) = land(&mut sim, dry, 300);
    the_fall(&events, dry, tick);
    downs_are(&events, dry, tick, 1);
    // More health stays up as long as there is some: from 30 m, 23.0 m/s at the surface, 127
    // of a tough one's 1000; a soldier is down by the same fall.
    let (mut sim, id) = dropped_in(3.0, 30.0, None, tough());
    let (events, tick) = land(&mut sim, id, 400);
    let fall = the_fall(&events, id, tick);
    assert!(is_the_speed_of(number(&fall, "speed_mps"), 27.0));
    assert!((number(&fall, "damage") - 127.0).abs() < 4.0);
    assert!((1000.0 - number(&fall, "damage") - health(&sim, id)).abs() < 1e-9);
    downs_are(&events, id, tick, 0);
    let (mut sim, id) = dropped_in(3.0, 30.0, None, Health::default());
    let (events, tick) = land(&mut sim, id, 400);
    assert_eq!(number(&the_fall(&events, id, tick), "damage"), FULL);
    downs_are(&events, id, tick, 1);
}

#[test]
fn from_the_fatal_entry_speed_a_fall_into_water_downs_at_once_whatever_the_health() {
    // From 60 m: 57 m to the surface, 33.4 m/s, over the water's fatal entry speed: all of
    // it, however much there is.
    assert!(impact(57.0) - ONE_TICK_MPS > WATER_FATAL_ENTRY_MPS);
    let (mut sim, id) = dropped_in(3.0, 60.0, None, tough());
    let (events, tick) = land(&mut sim, id, 400);
    let fall = the_fall(&events, id, tick);
    assert!(is_the_speed_of(number(&fall, "speed_mps"), 57.0));
    assert_eq!(number(&fall, "damage"), 1000.0);
    assert_eq!(health(&sim, id), 0.0);
    downs_are(&events, id, tick, 1);
    // Just under it, 45.9 m to the surface (30.0 m/s): the line, 254 of 1000, and up.
    let height = 3.0 + drop_of(30.0);
    assert!(impact(height - 3.0) + ONE_TICK_MPS < WATER_FATAL_ENTRY_MPS);
    let (mut sim, id) = dropped_in(3.0, height, None, tough());
    let (events, tick) = land(&mut sim, id, 400);
    let fall = the_fall(&events, id, tick);
    let speed = number(&fall, "speed_mps");
    assert!(is_the_speed_of(speed, height - 3.0));
    let damage = number(&fall, "damage");
    assert!((damage - line_over(speed, WATER_SAFE_ENTRY_MPS)).abs() < 1e-9);
    assert!((damage - 254.5).abs() < 4.0, "{damage}");
    assert!((1000.0 - damage - health(&sim, id)).abs() < 1e-9);
    downs_are(&events, id, tick, 0);
}

#[test]
fn water_too_shallow_to_swim_in_is_ground() {
    // A 4 m drop onto dry ground.
    let mut world = flat_world(0.0);
    let dry = faller(&mut world, [30.0, 4.0, 0.0], None, Health::default());
    let mut sim = Sim::new(world).unwrap();
    let (dry_events, _) = land(&mut sim, dry, 200);
    let dry_fall = of_kind(&dry_events, "fall")[0].clone();
    let dry_damage = number(&dry_fall, "damage");
    assert!(dry_damage > 0.0 && dry_damage < FULL);
    // Up to as deep as a character wades, the bed stops the fall as the ground does, by the
    // speed at the bed: swimmer or not.
    for level in [0.3, WADE_MAX_DEPTH_M] {
        for swim in [None, Some(Swim::on())] {
            let (mut sim, id) = dropped_in(level, 4.0, swim, Health::default());
            let (events, tick) = land(&mut sim, id, 200);
            let fall = the_fall(&events, id, tick);
            assert!(
                (number(&fall, "damage") - dry_damage).abs() < 1e-9,
                "level {level}"
            );
            assert_eq!(health(&sim, id), FULL - dry_damage);
            assert!(is_the_speed_of(number(&fall, "speed_mps"), 4.0));
            assert_eq!(pos(&sim, id)[1], 0.0, "on the bed");
            assert_eq!(sim.swimming(id), swim.as_ref().map(|_| false));
            assert_eq!(sim.water_entry(id), None);
        }
    }
    // Deeper than it wades, from 5 m (3.4 m to the surface, 8.2 m/s): nothing, and the
    // swimmer floats.
    let (mut sim, id) = dropped_in(1.6, 5.0, Some(Swim::on()), Health::default());
    let (events, tick) = land(&mut sim, id, 200);
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    assert_eq!(health(&sim, id), FULL);
    assert_eq!(sim.swimming(id), Some(true));
    let (mut sim, id) = dropped_in(1.6, 5.0, None, Health::default());
    let (events, tick) = land(&mut sim, id, 200);
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    assert_eq!(health(&sim, id), FULL);
    assert_eq!(pos(&sim, id)[1], 0.0);
}

#[test]
fn the_entry_speed_is_kept_from_the_surface_to_the_landing_and_the_run_is_the_same_twice() {
    // A lake 30 m deep. From 12 m above the surface the feet cross it at 15.3 m/s and fall on
    // under water for 1.4 s, to reach the bed at 28.7 m/s, a fall that downs on the ground.
    // The speed at the surface is what is kept over those ticks, and nobody is hurt.
    let play = || {
        let (mut sim, id) = dropped_in(30.0, 42.0, None, Health::default());
        let mut hashes = Vec::new();
        let mut entries = Vec::new();
        let mut events = Vec::new();
        for _ in 0..400 {
            sim.step(1);
            hashes.push(sim.state_hash());
            entries.push((sim.tick(), sim.water_entry(id)));
            events.extend(sim.take_events());
            if sim.body(id).unwrap().grounded {
                break;
            }
        }
        (sim, id, hashes, entries, events)
    };
    let (sim, id, hashes, entries, events) = play();
    let (_, _, hashes_again, entries_again, events_again) = play();
    assert_eq!(hashes, hashes_again);
    assert_eq!(entries, entries_again);
    assert_eq!(events, events_again);
    assert_eq!(pos(&sim, id)[1], 0.0, "on the bed, 30 m down");
    assert_eq!(health(&sim, id), FULL, "the water carried it in");
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    assert_eq!(of_kind(&events, "splash").len(), 1, "{events:?}");
    // In the air over the lake: no entry. Under the surface, falling: the speed of the 12 m
    // drop to it, the same number every tick until the landing. After it: gone.
    let kept: Vec<(u64, f64)> = entries
        .iter()
        .filter_map(|(tick, speed)| speed.map(|speed| (*tick, speed)))
        .collect();
    assert!(
        kept.len() > 60 && kept.len() < 100,
        "{} ticks under water",
        kept.len()
    );
    assert_eq!(entries.last(), Some(&(sim.tick(), None)));
    let first = kept[0];
    let last = kept[kept.len() - 1];
    assert!(
        is_the_speed_of(first.1, 12.0),
        "entry {} at tick {}",
        first.1,
        first.0
    );
    assert!(kept.iter().all(|(_, speed)| speed == first.1));
    assert_eq!(
        last.0 + 1,
        sim.tick(),
        "kept until the tick before the landing"
    );
    // That the entry itself is in the hash, on its own, the simulation's own test says
    // (`an_entry_into_water_is_hashed_only_while_anybody_is_in_such_a_fall`).
}

#[test]
fn a_character_moved_by_hand_under_the_surface_starts_another_fall() {
    // The lake again, a tough one: under way under the surface, a change that does not
    // touch the character keeps the speed of its entry, and one that moves it by hand
    // drops it, so the bed hurts as the ground would.
    let (mut sim, id) = dropped_in(30.0, 42.0, None, tough());
    let mut events = Vec::new();
    let kept = loop {
        sim.step(1);
        events.extend(sim.take_events());
        if let Some(speed) = sim.water_entry(id) {
            break speed;
        }
    };
    let pond = sim
        .world()
        .entities()
        .find(|e| e.name == "Pond")
        .map(|e| e.id)
        .unwrap();
    let mut world = sim.world().clone();
    world.entity_mut(pond).unwrap().name = "Lake".into();
    sim.replace_world(world).unwrap();
    assert_eq!(sim.water_entry(id), Some(kept), "not touched: kept");
    let [x, y, z] = pos(&sim, id);
    let mut world = sim.world().clone();
    world.entity_mut(id).unwrap().position = [x + 1.0, y, z];
    sim.replace_world(world).unwrap();
    assert_eq!(sim.water_entry(id), None, "moved by hand: dropped");
    while !sim.body(id).unwrap().grounded {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let falls = of_kind(&events, "fall");
    assert_eq!(falls.len(), 1, "{events:?}");
    assert_eq!(number(&falls[0], "damage"), 1000.0, "the bed, at 28 m/s");
    assert!(health(&sim, id) == 0.0);
}

#[test]
fn a_jump_in_shallow_water_crosses_the_surface_and_lands_as_a_jump() {
    // Half a metre of water over the bed: a jump takes the feet above the surface, and they
    // come back through it. The entry is noted and spent, and the landing is the jump it is.
    let mut world = pond(0.5);
    let id = faller(&mut world, [7.0, 0.0, 0.0], None, Health::default());
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..30 {
        sim.step(1);
    }
    sim.take_events();
    assert!(sim.body(id).unwrap().grounded);
    sim.set_input(
        id,
        Input {
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut crossed = false;
    let mut left = false;
    let mut landings = 0;
    let mut events = Vec::new();
    for _ in 0..120 {
        sim.step(1);
        events.extend(sim.take_events());
        if !sim.body(id).unwrap().grounded {
            left = true;
        } else if left {
            landings += 1;
            left = false;
        }
        if sim.water_entry(id).is_some() {
            crossed = true;
            assert!(
                !sim.body(id).unwrap().grounded,
                "only while it falls under the surface"
            );
        }
    }
    assert!(
        crossed,
        "the feet went above the surface and came back through it"
    );
    assert!(landings >= 1, "{landings} landings");
    // The splashes are the water's; no landing of the jump costs anything.
    assert!(of_kind(&events, "fall").is_empty(), "{events:?}");
    assert!(of_kind(&events, "down").is_empty(), "{events:?}");
    assert_eq!(sim.water_entry(id), None);
    assert_eq!(health(&sim, id), FULL);
}

#[test]
fn a_fall_onto_the_edge_of_a_water_area_lands_by_the_side_it_is_on() {
    // The outline's edges are at x = 2 and x = 12, z = -20 and 20. A body dropped from 20 m
    // exactly over an edge or a corner lands without a complaint: in the water, by the speed
    // of its entry (41 of 100, up), or past it, on the ground (down at once).
    for at in [[2.0, 20.0, 0.0], [12.0, 20.0, 0.0], [2.0, 20.0, -20.0]] {
        let mut world = pond(3.0);
        let id = faller(&mut world, at, None, Health::default());
        let mut sim = Sim::new(world).unwrap();
        let (events, tick) = land(&mut sim, id, 300);
        let fall = the_fall(&events, id, tick);
        let hurt = number(&fall, "damage");
        let speed = number(&fall, "speed_mps");
        // In the water: 17 m to the surface, the line over the safe entry speed. On the
        // ground: 20 m, down at once.
        let in_water = is_the_speed_of(speed, 17.0)
            && (hurt - line_over(speed, WATER_SAFE_ENTRY_MPS)).abs() < 1e-9;
        let on_ground = is_the_speed_of(speed, 20.0) && hurt == FULL;
        assert!(in_water || on_ground, "at {at:?}: {fall}");
        assert_eq!(
            health(&sim, id),
            FULL - hurt,
            "what the event says is what it lost"
        );
        // The next tick runs, standing in the water or beside it.
        sim.step(1);
        assert_eq!(sim.water_entry(id), None, "spent by the landing");
    }
}
