//! Bleeding wounds through zones that overlap (`docs/design/ballistics.md`, *Bodies* and
//! *Bleeding*). The walk decides which zones a round pays (a round that leaves a zone at a
//! point another zone holds is entered in that one there: the arms hang over the trunk), and a
//! zone that bleeds opens its wound when the round leaves its threshold there. The two were
//! built on different branches and meet here: a side shot at 1.15 m goes through the right
//! arm, the abdomen under it and the left arm, and each of the three bleeds; before the walk
//! entered the zone it was taken into, the abdomen was crossed for free and opened nothing.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Cause, Event, EventKind, Sim, TICKS_PER_MINUTE};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZone, HitZones,
    Launcher, World,
};

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, no spread, going `depth` metres through tissue
/// (`None`: it stops in the first zone).
fn m855(depth: Option<f64>) -> Launcher {
    Launcher {
        barrel_m: None,
        reference_barrel_m: None,
        velocity_per_barrel_m: None,
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: depth,
        penetration_mm: None,
        penetration_ref_mps: None,
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        fire_modes: None,
        burst_shots: None,
        zeros_m: None,
        ammo: None,
        loadout: None,
        pattern: None,
        chamber: false,
        reload_empty_s: None,
        raise_s: None,
        recoil: None,
        rest: None,
        start_mode: None,
    }
}

/// An M193 (55 gr) at 900 m/s with 25 cm of depth in tissue that breaks up as `block` says.
fn m193(block: Fragmentation) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 900.0,
        mass_kg: 0.00356,
        ballistic_coefficient: 107.0,
        tissue_depth_m: Some(0.25),
        parts: None,
        ejects: None,
        drops: None,
        fragmentation: Some(block),
        ..m855(Some(0.25))
    }
}

/// A round that always breaks (at any rifle speed) after `after_depth_m` of tissue, into four
/// fragments that go 8 cm deep in a cone `spread_m` wide; the point keeps 0.6 of the energy.
fn block(after_depth_m: f64, spread_m: f64) -> Fragmentation {
    Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m,
        fragments: 4,
        point_share: 0.6,
        spread_m,
        fragment_depth_m: 0.08,
    }
}

/// A big flat world (1024 m) without wind.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A gun 10 m east of the origin that fires west, from `height`.
fn side_gun(w: &mut World, launcher: Launcher, height: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: [10.0, 0.0, 0.0],
        components: vec![Component::Launcher(Launcher {
            muzzle_height_m: height,
            ..launcher
        })],
        ..EntityDraft::default()
    })
    .unwrap()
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

/// Someone at the origin, facing north, with the default zones and a rate on the zones of
/// `rates` (mL/min, any energy left there opens the wound), and 5000 mL of blood of which it
/// goes down at 0.35.
fn add_body(w: &mut World, rates: &[(&str, f64)]) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position: [0.0, 0.0, 0.0],
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health {
                max: 1000.0,
                current: 1000.0,
                armor: 0.0,
                blood_volume_ml: Some(5000.0),
                bleed_down_share: Some(0.35),
                incapacitation: None,
            }),
            Component::HitZones(HitZones {
                zones: rates
                    .iter()
                    .map(|(name, ml_per_min)| {
                        default_zone(name, |z| z.bleed_ml_per_min = Some(*ml_per_min))
                    })
                    .collect(),
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The yaw of a round that travels west, from the body's right to its left.
const SIDE: f64 = 90.0;

/// The height of the side shot: the arms hang over the abdomen there.
const ABDOMEN_M: f64 = 1.15;

/// Starts, fires one round from `gun` west, level, and steps `ticks`: every event, in order.
/// The body is 10 m away, so the round arrives inside the first tick.
fn shoot(w: World, gun: EntityId, ticks: u32) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(SIDE), Some(0.0)).unwrap();
    let mut all = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        all.extend(sim.take_events());
    }
    (sim, all)
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

/// The tick the round struck the body: that of its first event (the body is 10 m away, so
/// the round arrives inside the first tick; one that goes on into the ground says its `hit`
/// there some ticks later, after it has fallen).
fn hit_tick(events: &[Event]) -> u64 {
    events.first().unwrap_or_else(|| panic!("no events")).tick
}

/// The down tick of a bleed that opened at `hit_tick` with nothing lost before, the wounds
/// adding up to `rate` µL/min, from `volume_ml` of blood of which `share` downs: the loss
/// counted in whole ticks, the hit's tick as a whole one.
fn down_tick(hit_tick: u64, rate: u64, volume_ml: f64, share: f64) -> u64 {
    let down_at = (share * volume_ml * 1000.0).ceil() as u64 * TICKS_PER_MINUTE;
    hit_tick + (down_at).div_ceil(rate)
}

/// The zones of the `bleeding` events, in order, with their rates and down ticks.
fn wounds(events: &[Event]) -> Vec<(String, f64, u64)> {
    of_kind(events, "bleeding")
        .iter()
        .map(|e| match &e.kind {
            EventKind::Bleeding {
                zone,
                ml_per_min,
                down_at_tick,
                ..
            } => (zone.clone(), *ml_per_min, *down_at_tick),
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn a_side_shot_through_both_arms_and_the_abdomen_between_them_opens_a_wound_in_each() {
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
    let target = add_body(
        &mut w,
        &[
            ("arm_right", 200.0),
            ("abdomen", 250.0),
            ("arm_left", 150.0),
        ],
    );
    let (mut sim, mut log) = shoot(w, gun, 1);
    let at = hit_tick(&log);
    assert_eq!(at, 1);
    // Each wound's event says the slot's tick after it opened: 1750 mL at 200 mL/min is 31500
    // ticks, at 450 it is 14000, at 600 (175 s) it is 10500.
    let down = |rate_ul_per_min: u64| down_tick(at, rate_ul_per_min, 5000.0, 0.35);
    assert_eq!(down(600_000), at + 10_500);
    let down_tick_abs = down(600_000);
    // The walk pays the right arm, the abdomen it is taken into at the arm's exit, and the
    // left arm; the wounds follow the pieces, one per zone, said in the tick of the hit (the
    // round itself flies on into the ground, which it says some ticks later).
    assert_eq!(
        names(&log),
        [
            "penetrate",
            "penetrate",
            "penetrate",
            "bleeding",
            "bleeding",
            "bleeding"
        ],
        "{:?}",
        names(&log)
    );
    assert_eq!(
        wounds(&log),
        vec![
            ("arm_right".into(), 200.0, down(200_000)),
            ("abdomen".into(), 250.0, down(450_000)),
            ("arm_left".into(), 150.0, down_tick_abs),
        ]
    );
    for e in of_kind(&log, "bleeding") {
        assert!(
            matches!(&e.kind, EventKind::Bleeding { who, target: t, .. } if *who == gun && *t == target)
        );
    }
    let blood = sim.bleeding(target).unwrap();
    assert_eq!(blood.ml_per_min, 600.0, "the three rates add up");
    assert_eq!(
        sim.pending_down(target).map(|p| p.at_tick),
        Some(down_tick_abs)
    );
    // It bleeds at 600 mL/min and goes down from the computed tick, in the zone that bled
    // most by then (the abdomen: 250 of the 600), `delayed` with `cause: bleed`.
    // Up to the tick before the down: `at` steps of 1 tick each reach tick `at`, so this is
    // `down_tick_abs - 1 - at` more.
    for _ in 0..(down_tick_abs - 1 - at) {
        sim.step(1);
        log.extend(sim.take_events());
    }
    assert_eq!(sim.tick(), down_tick_abs - 1);
    assert!(
        sim.bleeding(target).is_some(),
        "it bleeds until the down tick"
    );
    assert_eq!(
        sim.bleeding(target).unwrap().lost_ml,
        1750.0,
        "exactly, in whole µL"
    );
    sim.step(1);
    log.extend(sim.take_events());
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, down_tick_abs);
    assert_eq!(sim.tick(), down_tick_abs);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: gun,
            target,
            zone: Some("abdomen".into()),
            delayed: true,
            cause: Some(Cause::Bleed),
        }
    );
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
    // The round's own end: the ground behind the body, said once.
    let hits = of_kind(&log, "hit");
    assert_eq!(hits.len(), 1, "{:?}", names(&log));
    assert!(matches!(&hits[0].kind, EventKind::Hit { target: None, .. }));
    // The same shot twice, stepped as far, is the same history.
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
    let target = add_body(
        &mut w,
        &[
            ("arm_right", 200.0),
            ("abdomen", 250.0),
            ("arm_left", 150.0),
        ],
    );
    // As many ticks as the first run.
    let ticks = u32::try_from(down_tick_abs).unwrap();
    let (again, events) = shoot(w, gun, ticks);
    assert_eq!(hit_tick(&events), at);
    assert!(
        of_kind(&events, "bleeding")
            .iter()
            .all(|e| matches!(&e.kind, EventKind::Bleeding { target: t, .. } if *t == target))
    );
    assert_eq!(wounds(&events), wounds(&log));
    assert_eq!(of_kind(&events, "down"), of_kind(&log, "down"));
    assert_eq!(again.tick(), sim.tick());
    assert_eq!(again.state_hash(), sim.state_hash());
}

#[test]
fn a_round_that_breaks_up_in_the_arm_opens_one_wound_in_the_arm_and_one_in_the_abdomen() {
    let mut w = range();
    // It breaks 5 cm into the arm; the four fragments and the point go on out of the arm into
    // the abdomen, where they stop (`zones_overlap.rs`).
    let gun = side_gun(&mut w, m193(block(0.05, 1e-6)), ABDOMEN_M);
    let target = add_body(&mut w, &[("arm_right", 200.0), ("abdomen", 250.0)]);
    let (sim, events) = shoot(w, gun, 60);
    let at = hit_tick(&events);
    assert_eq!(
        names(&events),
        ["fragment", "penetrate", "hit", "bleeding", "bleeding"],
        "{:?}",
        names(&events)
    );
    // One wound per zone for the whole round, its fragments included: the arm once, though the
    // piece before the break, the point and four fragments all went through it; the abdomen,
    // which the fragments and the point are taken into at the arm's exit.
    assert_eq!(down_tick(at, 450_000, 5000.0, 0.35), at + 14_000);
    assert_eq!(
        wounds(&events),
        vec![
            (
                "arm_right".into(),
                200.0,
                down_tick(at, 200_000, 5000.0, 0.35)
            ),
            (
                "abdomen".into(),
                250.0,
                down_tick(at, 450_000, 5000.0, 0.35)
            ),
        ]
    );
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 450.0);
}
