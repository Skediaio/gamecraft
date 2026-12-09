//! A landing on a body with hit zones (`docs/design/falls.md`, *Hit zones*): the loss goes to
//! the legs, each leg's zone its share of it (by what a hit there counts), and each leg loses
//! that share of its function over the health's maximum. The boots over the leg zones are the
//! one armour a landing meets, taken off once; from the fatal speed the head takes it, and
//! the `down` names the zone. A character without hit zones is hurt as it always was.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::flat_world;
use gamecraft_sim::{DT, Event, EventKind, FALL_DAMAGE_PER_MPS, GRAVITY_MPS2, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZone, HitZones, Material, Plate,
    PlateBand, PlateFacing, PlateSides, Plates, World,
};
use serde_json::Value;

/// One tick of gravity: the most the speed at the end of a tick is above the closed-form
/// speed of the drop.
const ONE_TICK_MPS: f64 = GRAVITY_MPS2 * DT;

/// The closed-form speed of a drop of `h` metres.
fn impact(h: f64) -> f64 {
    (2.0 * GRAVITY_MPS2 * h).sqrt()
}

/// Whether `speed` is the closed-form speed of a drop of `h`, within one tick.
fn is_the_speed_of(speed: f64, h: f64) -> bool {
    (speed - impact(h)).abs() <= ONE_TICK_MPS + 1e-9
}

/// The health a fall takes on the ground by its speed: linear over the safe speed.
fn line_over(speed_mps: f64) -> f64 {
    FALL_DAMAGE_PER_MPS * (speed_mps - gamecraft_sim::FALL_SAFE_MPS)
}

fn health_of(max: f64, armor: f64) -> Health {
    Health {
        max,
        current: max,
        armor,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// The default zone `name` with `change` applied to it.
fn default_zone(name: &str, change: impl FnOnce(&mut HitZone)) -> HitZone {
    let mut zone = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == name)
        .unwrap();
    change(&mut zone);
    zone
}

/// A plate of leather over `zone`, all around it, from `from` of the zone up.
fn leather_over(zone: &str, from: f64) -> Plate {
    Plate {
        zone: zone.into(),
        facing: PlateFacing::All.into(),
        material: "leather".into(),
        thickness_m: 0.005,
        from,
        ..Plate::default()
    }
}

/// Boots: leather over both leg zones, from the ankle up.
fn boots() -> Plates {
    Plates {
        plates: vec![
            leather_over("leg_left", 0.0),
            leather_over("leg_right", 0.0),
        ],
    }
}

/// A plate of leather over `zone`, on the sides `facing`, from `from` of the zone up, with a
/// band per side.
fn leather_on(
    zone: &str,
    facing: &PlateSides,
    from: f64,
    bands: &[(PlateFacing, PlateBand)],
) -> Plate {
    Plate {
        zone: zone.into(),
        facing: facing.clone(),
        material: "leather".into(),
        thickness_m: 0.005,
        from,
        bands: bands.iter().copied().collect(),
        ..Plate::default()
    }
}

/// The same plate of leather over both leg zones.
fn on_both_legs(facing: PlateSides, from: f64, bands: &[(PlateFacing, PlateBand)]) -> Plates {
    Plates {
        plates: vec![
            leather_on("leg_left", &facing, from, bands),
            leather_on("leg_right", &facing, from, bands),
        ],
    }
}

/// A vest: leather over the thorax, front and back.
fn vest() -> Plates {
    Plates {
        plates: vec![
            Plate {
                facing: PlateFacing::Front.into(),
                ..leather_over("thorax", 0.0)
            },
            Plate {
                facing: PlateFacing::Back.into(),
                ..leather_over("thorax", 0.0)
            },
        ],
    }
}

/// A flat world whose table has leather.
fn ground() -> World {
    let mut world = flat_world(0.0);
    world.materials.insert(
        "leather".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 60.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: None,
        },
    );
    world
}

/// A character with `health` whose feet are `h` metres above the ground, with the `hit_zones`
/// and `plates` components when given (without either it has no zones, as a plain soldier
/// has not).
fn dropped(
    h: f64,
    health: Health,
    zones: Option<HitZones>,
    plates: Option<Plates>,
) -> (Sim, EntityId) {
    let mut world = ground();
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(health),
    ];
    components.extend(zones.map(Component::HitZones));
    components.extend(plates.map(Component::Plates));
    let id = world
        .add_entity(EntityDraft {
            name: "faller".into(),
            position: [0.0, h, 0.0],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (Sim::new(world).unwrap(), id)
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// The function of the legs: left and right.
fn legs(sim: &Sim, id: EntityId) -> (f64, f64) {
    let limbs = sim.body(id).unwrap().limbs;
    (limbs.leg_left, limbs.leg_right)
}

/// Steps until `id` lands (it was in the air): the events seen meanwhile and the tick it
/// landed in.
fn land(sim: &mut Sim, id: EntityId) -> (Vec<Event>, u64) {
    assert!(!sim.body(id).unwrap().grounded, "it starts in the air");
    let mut events = Vec::new();
    for _ in 0..400 {
        sim.step(1);
        events.extend(sim.take_events());
        if sim.body(id).unwrap().grounded {
            return (events, sim.tick());
        }
    }
    panic!("never landed");
}

/// Steps until `id` has left the ground it stands on and landed again: the events seen
/// meanwhile.
fn reland(sim: &mut Sim, id: EntityId) -> Vec<Event> {
    let mut events = Vec::new();
    let mut left = false;
    for _ in 0..400 {
        sim.step(1);
        events.extend(sim.take_events());
        if !sim.body(id).unwrap().grounded {
            left = true;
        } else if left {
            return events;
        }
    }
    panic!("never left the ground and landed");
}

/// The one `fall` of `who`, in the tick it landed: it as JSON.
fn the_fall(events: &[Event], who: EntityId, tick: u64) -> Value {
    let falls: Vec<Value> = events
        .iter()
        .filter(|e| e.kind.name() == "fall")
        .map(|e| serde_json::to_value(e).unwrap())
        .collect();
    assert_eq!(falls.len(), 1, "one fall event, got {falls:?}");
    assert_eq!(falls[0]["who"].as_u64(), Some(who.0));
    assert_eq!(falls[0]["tick"].as_u64(), Some(tick));
    falls[0].clone()
}

fn number(event: &Value, name: &str) -> f64 {
    event
        .get(name)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("`{name}` is not a number in {event}"))
}

/// The zone the one `down` of `who` names (`None` inside: it names none), in the tick of
/// the fall; `None` when there is no `down`.
fn down_zone(events: &[Event], who: EntityId, tick: u64) -> Option<Option<String>> {
    let downs: Vec<&Event> = events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::Down { .. }))
        .collect();
    match downs.as_slice() {
        [] => None,
        [down] => {
            assert_eq!(down.tick, tick, "{down:?}");
            let EventKind::Down { who: by, zone, .. } = &down.kind else {
                panic!("a down: {down:?}");
            };
            assert_eq!(*by, who);
            Some(zone.clone())
        }
        more => panic!("one down at most, got {more:?}"),
    }
}

#[test]
fn a_landing_on_a_body_with_hit_zones_goes_to_the_legs() {
    // A 4 m drop: 8.9 m/s, 52 of a soldier's 100.
    let (mut plain, plain_id) = dropped(4.0, health_of(100.0, 0.0), None, None);
    let (plain_events, _) = land(&mut plain, plain_id);
    let plain_fall = the_fall(&plain_events, plain_id, plain.tick());
    let damage = number(&plain_fall, "damage");
    assert!(is_the_speed_of(number(&plain_fall, "speed_mps"), 4.0));
    assert!((damage - line_over(number(&plain_fall, "speed_mps"))).abs() < 1e-9);
    assert_eq!(
        legs(&plain, plain_id),
        (1.0, 1.0),
        "no zones: no limb feels it"
    );
    assert!(!plain.body(plain_id).unwrap().limbs.wounded());
    // With zones, by the component or by wearing plates: the same loss, and each leg loses
    // half of it over the health's maximum; the arms nothing.
    for (zones, plates) in [
        (Some(HitZones::default()), None),
        (None, Some(Plates::default())),
        (None, Some(vest())),
    ] {
        let (mut sim, id) = dropped(4.0, health_of(100.0, 0.0), zones, plates);
        let (events, tick) = land(&mut sim, id);
        let fall = the_fall(&events, id, tick);
        assert!(
            (number(&fall, "damage") - damage).abs() < 1e-9,
            "the same loss: {fall}"
        );
        assert!((health(&sim, id) - health(&plain, plain_id)).abs() < 1e-9);
        let expected = 1.0 - 0.5 * damage / 100.0;
        let (left, right) = legs(&sim, id);
        assert!(
            (left - expected).abs() < 1e-9 && (right - expected).abs() < 1e-9,
            "{left} {right}"
        );
        let limbs = sim.body(id).unwrap().limbs;
        assert_eq!((limbs.arm_left, limbs.arm_right), (1.0, 1.0));
        assert!(limbs.wounded());
        assert_eq!(down_zone(&events, id, tick), None, "hurt, not down");
    }
    // A plain soldier's `down` names no zone, as it always did.
    let (mut sim, id) = dropped(8.0, health_of(100.0, 0.0), None, None);
    let (events, tick) = land(&mut sim, id);
    the_fall(&events, id, tick);
    assert_eq!(down_zone(&events, id, tick), Some(None));
}

#[test]
fn the_legs_split_the_loss_by_what_a_hit_there_counts() {
    // The right leg counts three times the left: a quarter of the loss and three quarters,
    // and the `down` of a fall through the health names the right.
    let zones = HitZones {
        zones: vec![
            default_zone("leg_left", |z| z.damage = 0.3),
            default_zone("leg_right", |z| z.damage = 0.9),
        ],
    };
    let (mut sim, id) = dropped(8.0, health_of(100.0, 0.0), Some(zones), None);
    let (events, tick) = land(&mut sim, id);
    let fall = the_fall(&events, id, tick);
    assert_eq!(number(&fall, "damage"), 100.0, "a soldier is down from 8 m");
    assert_eq!(health(&sim, id), 0.0);
    assert_eq!(down_zone(&events, id, tick), Some(Some("leg_right".into())));
    let (left, right) = legs(&sim, id);
    assert!(
        (left - 0.75).abs() < 1e-9 && (right - 0.25).abs() < 1e-9,
        "{left} {right}"
    );
}

#[test]
fn boots_are_the_one_armour_a_landing_meets() {
    // A 4 m drop on a body with 20 of armour.
    let (mut bare, bare_id) = dropped(4.0, health_of(100.0, 0.0), Some(HitZones::default()), None);
    let (bare_events, _) = land(&mut bare, bare_id);
    let line = number(&the_fall(&bare_events, bare_id, bare.tick()), "damage");
    assert!((45.0..57.0).contains(&line), "{line}");
    // A vest, a shin guard from halfway up the zone, or nothing over the legs: the `armor`
    // of the health does not count, as it never did for a fall.
    for plates in [
        None,
        Some(vest()),
        Some(Plates {
            plates: vec![leather_over("leg_right", 0.5)],
        }),
    ] {
        let (mut sim, id) = dropped(
            4.0,
            health_of(100.0, 20.0),
            Some(HitZones::default()),
            plates,
        );
        let (events, tick) = land(&mut sim, id);
        let fall = the_fall(&events, id, tick);
        assert!(
            (number(&fall, "damage") - line).abs() < 1e-9,
            "no armour counts: {fall}"
        );
    }
    // Boots: the armour comes off, once, however many legs wear one.
    for plates in [
        boots(),
        Plates {
            plates: vec![leather_over("leg_left", 0.0)],
        },
    ] {
        let (mut sim, id) = dropped(
            4.0,
            health_of(100.0, 20.0),
            Some(HitZones::default()),
            Some(plates),
        );
        let (events, tick) = land(&mut sim, id);
        let fall = the_fall(&events, id, tick);
        assert!(
            (number(&fall, "damage") - (line - 20.0)).abs() < 1e-9,
            "off once: {fall}"
        );
        assert!((health(&sim, id) - (100.0 - (line - 20.0))).abs() < 1e-9);
        let expected = 1.0 - 0.5 * (line - 20.0) / 100.0;
        let (left, right) = legs(&sim, id);
        assert!(
            (left - expected).abs() < 1e-9 && (right - expected).abs() < 1e-9,
            "{left} {right}"
        );
    }
    // From the fatal speed on, boots are no help: all of it, whatever the armour.
    let (mut sim, id) = dropped(
        20.0,
        health_of(100.0, 20.0),
        Some(HitZones::default()),
        Some(boots()),
    );
    let (events, tick) = land(&mut sim, id);
    assert_eq!(number(&the_fall(&events, id, tick), "damage"), 100.0);
    assert_eq!(down_zone(&events, id, tick), Some(Some("head".into())));
}

#[test]
fn a_boot_is_judged_by_the_band_of_every_side_a_landing_loads() {
    // A 4 m drop on a body with 20 of armour: what the fall takes with none of it counted.
    let (mut bare, bare_id) = dropped(4.0, health_of(100.0, 0.0), Some(HitZones::default()), None);
    let (bare_events, _) = land(&mut bare, bare_id);
    let line = number(&the_fall(&bare_events, bare_id, bare.tick()), "damage");
    assert!((45.0..57.0).contains(&line), "{line}");
    let lower_end = PlateBand {
        from: Some(0.0),
        to: None,
    };
    let cut_away = PlateBand {
        from: Some(0.4),
        to: None,
    };
    let front_and_back = PlateSides::new([PlateFacing::Front, PlateFacing::Back]);
    let every_side = PlateFacing::SIDES.map(|side| (side, lower_end));
    for (plates, boots) in [
        // Without a band per side, as it always was: from the ankle up, and not from 0.4 of
        // the zone up.
        (boots(), true),
        (on_both_legs(PlateFacing::All.into(), 0.4, &[]), false),
        // A band that says what the plate says changes nothing.
        (
            on_both_legs(
                PlateFacing::All.into(),
                0.0,
                &[(PlateFacing::Front, lower_end)],
            ),
            true,
        ),
        // Cut away over the lower 40 % of the zone at the front: not worn from the ankle
        // all round the zone, though it is everywhere else.
        (
            on_both_legs(
                PlateFacing::All.into(),
                0.0,
                &[(PlateFacing::Front, cut_away)],
            ),
            false,
        ),
        // Lower at the top on the front: worn from the ankle all the same.
        (
            on_both_legs(
                PlateFacing::All.into(),
                0.0,
                &[(
                    PlateFacing::Front,
                    PlateBand {
                        from: None,
                        to: Some(0.8),
                    },
                )],
            ),
            true,
        ),
        // On the front and the back, from 0.4 of the zone up: brought down to the ankle on
        // both sides by their bands, a boot; on the front alone, no.
        (
            on_both_legs(
                front_and_back.clone(),
                0.4,
                &[
                    (PlateFacing::Front, lower_end),
                    (PlateFacing::Back, lower_end),
                ],
            ),
            true,
        ),
        (
            on_both_legs(front_and_back, 0.4, &[(PlateFacing::Front, lower_end)]),
            false,
        ),
        // All round from 0.4 of the zone up, though every side is brought down: the sole it
        // lands on is bare.
        (
            on_both_legs(PlateFacing::All.into(), 0.4, &every_side),
            false,
        ),
    ] {
        let (mut sim, id) = dropped(
            4.0,
            health_of(100.0, 20.0),
            Some(HitZones::default()),
            Some(plates),
        );
        let (events, tick) = land(&mut sim, id);
        let fall = the_fall(&events, id, tick);
        let expected = if boots { line - 20.0 } else { line };
        assert!(
            (number(&fall, "damage") - expected).abs() < 1e-9,
            "boots {boots}: {fall}"
        );
        assert!(
            (health(&sim, id) - (100.0 - expected)).abs() < 1e-9,
            "boots {boots}"
        );
    }
}

#[test]
fn from_the_fatal_speed_the_head_takes_it() {
    // 20 m: over the fatal speed on the ground. Down at once, by the head; the legs lose
    // half each of the health's maximum.
    assert!(impact(20.0) - ONE_TICK_MPS >= gamecraft_sim::FALL_FATAL_MPS);
    let (mut sim, id) = dropped(
        20.0,
        health_of(1000.0, 0.0),
        Some(HitZones::default()),
        None,
    );
    let (events, tick) = land(&mut sim, id);
    assert_eq!(number(&the_fall(&events, id, tick), "damage"), 1000.0);
    assert_eq!(health(&sim, id), 0.0);
    assert_eq!(down_zone(&events, id, tick), Some(Some("head".into())));
    assert_eq!(legs(&sim, id), (0.5, 0.5));
}

#[test]
fn a_second_landing_takes_more_off_the_legs() {
    // Two drops of 3 m (7.7 m/s, 30 of 100 each): the legs lose over both, and the second
    // fall is the first again.
    let (mut sim, id) = dropped(3.0, health_of(100.0, 0.0), Some(HitZones::default()), None);
    let (events, tick) = land(&mut sim, id);
    let first = number(&the_fall(&events, id, tick), "damage");
    let after_first = legs(&sim, id).0;
    assert!((after_first - (1.0 - 0.5 * first / 100.0)).abs() < 1e-9);
    // Moved by hand, 3 m up: it falls again.
    let mut world = sim.world().clone();
    world.entity_mut(id).unwrap().position = [0.0, 3.0, 0.0];
    sim.replace_world(world).unwrap();
    let events = reland(&mut sim, id);
    let fall = the_fall(&events, id, sim.tick());
    let second = number(&fall, "damage");
    assert!((second - first).abs() < 1e-9, "the same fall: {second}");
    assert!((health(&sim, id) - (100.0 - first - second)).abs() < 1e-9);
    assert_eq!(
        down_zone(&events, id, sim.tick()),
        None,
        "hurt twice, still up"
    );
    let (left, right) = legs(&sim, id);
    let expected = 1.0 - 0.5 * (first + second) / 100.0;
    assert!(
        (left - expected).abs() < 1e-9 && (right - expected).abs() < 1e-9,
        "{left} {right}"
    );
}
