//! Delayed incapacitation (`docs/design/ballistics.md`, *Bodies*): a hit in a zone with
//! `down_after_s` starts a clock, the character fights on until the tick it counts to, and
//! then goes down as a hit that used up its health does; the earliest clock wins; a down by
//! any other cause drops it; a pending one is in the state hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_sim::{DT, Event, EventKind, Input, Sim, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZone, HitZones,
    Launcher, Limb, World,
};

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, no spread, going `depth` metres through tissue
/// (`None`: it stops in the first zone). It fires ten rounds a second.
fn m855(depth: Option<f64>) -> Launcher {
    Launcher {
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
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..Launcher::default()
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

/// A launcher on a post (not a character) at `at` that fires from `height`.
fn add_gun(w: &mut World, at: [f64; 3], mut launcher: Launcher, height: f64) -> EntityId {
    launcher.muzzle_height_m = height;
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, facing north, with `zones` beside the defaults, `health` health, and
/// a rifle (1 mrad of dispersion) when `armed`.
fn add_body(
    w: &mut World,
    position: [f64; 3],
    zones: Vec<HitZone>,
    health: f64,
    armed: bool,
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(Health {
            max: health,
            current: health,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        }),
        Component::HitZones(HitZones { zones }),
    ];
    if armed {
        components.push(Component::Launcher(Launcher {
            dispersion_mrad: 1.0,
            rate_s: 0.1,
            magazine: 30,
            reload_s: 2.5,
            sound_range_m: 0.0,
            ..Launcher::default()
        }));
    }
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components,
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

/// Fires `gun` level, along `yaw_deg`, between two ticks.
fn fire(sim: &mut Sim, gun: EntityId, yaw_deg: f64) {
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
}

/// Steps `ticks` and keeps every event.
fn run(sim: &mut Sim, ticks: u32, log: &mut Vec<Event>) {
    for _ in 0..ticks {
        sim.step(1);
        log.extend(sim.take_events());
    }
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// The tick of the `hit` on `target` in `zone`.
fn hit_tick(events: &[Event], target: EntityId, zone: &str) -> u64 {
    events
        .iter()
        .find(|e| matches!(&e.kind, EventKind::Hit { target: Some(t), zone: Some(z), .. } if *t == target && z == zone))
        .unwrap_or_else(|| panic!("{:?}", names(events)))
        .tick
}

/// Where the zones of a standing body of 1.8 m are, metres over the feet: each default band
/// is shorter than its zone is wide, so each is a sphere at the middle of its band. They are
/// shot from the front (a gun at the origin, the body 10 m north): from the side a round
/// meets an arm first and leaves it inside the zone behind it, which the walk does not enter.
const THORAX_M: f64 = 1.404;
/// The abdomen's sphere.
const ABDOMEN_M: f64 = 1.152;
/// The pelvis's sphere.
const PELVIS_M: f64 = 0.972;
/// The head's sphere.
const HEAD_M: f64 = 1.674;

#[test]
fn a_hit_in_a_zone_with_down_after_starts_a_clock_and_the_character_fights_on_till_it() {
    let mut w = range();
    // The thorax with a clock of ten seconds; its rule of 2500 J stays.
    let thorax = default_zone("thorax", |z| z.down_after_s = Some(10.0));
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], vec![thorax], 100.0, true);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        target,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    fire(&mut sim, gun, 0.0);
    let mut log = Vec::new();
    // The target's rounds: id and the tick each was first seen in.
    let mut shots: BTreeMap<u64, u64> = BTreeMap::new();
    let mut pending: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    let mut healths: BTreeMap<u64, f64> = BTreeMap::new();
    for _ in 0..640 {
        sim.step(1);
        let tick = sim.tick();
        log.extend(sim.take_events());
        for p in sim.projectiles() {
            if p.shooter == target {
                shots.entry(p.id).or_insert(tick);
            }
        }
        pending.insert(tick, sim.pending_down(target).map(|p| p.at_tick));
        healths.insert(tick, health(&sim, target));
    }
    let at = hit_tick(&log, target, "thorax");
    assert_eq!(at, 1);
    // The hit alone downs nobody: about 16 health left, and the zone's 2500 J not reached.
    let h = healths[&at];
    assert!((14.0..19.0).contains(&h), "{h}");
    // The clock is said at the hit, and the state shows it while it runs.
    let wounded = of_kind(&log, "wounded");
    assert_eq!(wounded.len(), 1, "{:?}", names(&log));
    assert_eq!(wounded[0].tick, at);
    assert_eq!(
        wounded[0].kind,
        EventKind::Wounded {
            who: gun,
            target,
            zone: "thorax".into(),
            down_at_tick: at + 600,
        }
    );
    for tick in at + 1..at + 600 {
        assert_eq!(pending[&tick], Some(at + 600), "tick {tick}");
        assert!(healths[&tick] > 14.0, "tick {tick}: {}", healths[&tick]);
    }
    // It fired on for the whole ten seconds, as the wound left it...
    let after = shots
        .values()
        .filter(|t| **t > at && **t < at + 600)
        .count();
    assert!(after >= 50, "{shots:?}");
    // ...and nothing once it is down: from the start of the tick the clock counted to.
    assert!(shots.values().all(|t| *t < at + 600), "{shots:?}");
    assert!(healths[&(at + 599)] > 0.0);
    assert_eq!(healths[&(at + 600)], 0.0);
    assert_eq!(pending[&(at + 600)], None);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, at + 600);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: gun,
            target,
            zone: Some("thorax".into()),
            delayed: true,
            cause: None,
        }
    );
}

#[test]
fn the_earliest_clock_wins_and_a_down_by_another_cause_drops_the_pending_one() {
    let thorax = default_zone("thorax", |z| z.down_after_s = Some(10.0));
    let gut = default_zone("abdomen", |z| z.down_after_s = Some(2.0));
    let world = |head: bool| {
        let mut w = range();
        let chest = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
        let belly = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), ABDOMEN_M);
        let skull = head.then(|| add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), HEAD_M));
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thorax.clone(), gut.clone()],
            1000.0,
            false,
        );
        (w, chest, belly, skull, target)
    };
    let wounded = |log: &[Event]| -> Vec<(u64, String, u64)> {
        log.iter()
            .filter_map(|e| match &e.kind {
                EventKind::Wounded {
                    zone, down_at_tick, ..
                } => Some((e.tick, zone.clone(), *down_at_tick)),
                _ => None,
            })
            .collect()
    };

    // Ten seconds from the thorax, then two from the abdomen a second later: brought forward.
    let (w, chest, belly, _, target) = world(false);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest, 0.0);
    run(&mut sim, 30, &mut log);
    let p = sim.pending_down(target).unwrap();
    assert_eq!((p.at_tick, p.zone.as_str()), (601, "thorax"));
    fire(&mut sim, belly, 0.0);
    run(&mut sim, 60, &mut log);
    let p = sim.pending_down(target).unwrap();
    assert_eq!((p.at_tick, p.zone.as_str()), (151, "abdomen"));
    assert_eq!(
        wounded(&log),
        vec![(1, "thorax".into(), 601), (31, "abdomen".into(), 151)]
    );
    // About 84 of the thorax's hit and 76 of the abdomen's are off its 1000.
    let h = health(&sim, target);
    assert!((830.0..850.0).contains(&h), "{h}");
    run(&mut sim, 500, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 151);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: belly,
            target,
            zone: Some("abdomen".into()),
            delayed: true,
            cause: None,
        }
    );
    assert!(sim.pending_down(target).is_none());

    // The other way round: the abdomen's two seconds stand; the thorax's ten move nothing.
    let (w, chest, belly, _, target) = world(false);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, belly, 0.0);
    run(&mut sim, 30, &mut log);
    fire(&mut sim, chest, 0.0);
    run(&mut sim, 30, &mut log);
    let p = sim.pending_down(target).unwrap();
    assert_eq!((p.at_tick, p.zone.as_str()), (121, "abdomen"));
    assert_eq!(
        wounded(&log),
        vec![(1, "abdomen".into(), 121), (31, "thorax".into(), 121)]
    );
    run(&mut sim, 100, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 121);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: belly,
            target,
            zone: Some("abdomen".into()),
            delayed: true,
            cause: None,
        }
    );

    // A head hit downs at once by its rule of 80 J: the clock is dropped and gives no second
    // `down`.
    let (w, chest, _, skull, target) = world(true);
    let skull = skull.unwrap();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest, 0.0);
    run(&mut sim, 30, &mut log);
    assert!(sim.pending_down(target).is_some());
    fire(&mut sim, skull, 0.0);
    run(&mut sim, 700, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 31);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: skull,
            target,
            zone: Some("head".into()),
            delayed: false,
            cause: None,
        }
    );
    assert_eq!(health(&sim, target), 0.0);
    assert!(sim.pending_down(target).is_none());
}

#[test]
fn below_down_after_above_j_no_clock_starts_and_no_threshold_means_any_energy_there() {
    let clock = |threshold: Option<f64>| {
        default_zone("abdomen", |z| {
            z.down_after_s = Some(10.0);
            z.down_after_above_j = threshold;
        })
    };
    // A slow round drops on its way: aimed 2 cm high, it arrives at the middle of the abdomen.
    const SLOW_AIM_M: f64 = ABDOMEN_M + 0.021;
    let play = |zone: HitZone, muzzle_velocity_mps: f64, mass_kg: f64, aim_m: f64| {
        let mut round = m855(Some(0.25));
        round.muzzle_velocity_mps = muzzle_velocity_mps;
        round.mass_kg = mass_kg;
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], round, aim_m);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], vec![zone], 1000.0, false);
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 60, &mut log);
        (sim, log, target, gun)
    };
    // Above 2000 J: a slow round of 45 J starts nothing, it only costs its damage. At 150 m/s
    // it needs four ticks for the ten metres.
    let (sim, log, target, _) = play(clock(Some(2000.0)), 150.0, 0.00402, SLOW_AIM_M);
    assert_eq!(names(&log), ["hit"], "{log:?}");
    assert_eq!(hit_tick(&log, target, "abdomen"), 4);
    assert!(sim.pending_down(target).is_none());
    let h = health(&sim, target);
    assert!((996.0..999.0).contains(&h), "{h}");
    // A heavy one (9.5 g at 838 m/s: 3337 J) starts it.
    let (sim, log, target, gun) = play(clock(Some(2000.0)), 838.0, 0.0095, ABDOMEN_M);
    assert_eq!(names(&log), ["hit", "wounded"], "{log:?}");
    let at = hit_tick(&log, target, "abdomen");
    assert_eq!(at, 1);
    assert_eq!(
        of_kind(&log, "wounded")[0].kind,
        EventKind::Wounded {
            who: gun,
            target,
            zone: "abdomen".into(),
            down_at_tick: at + 600,
        }
    );
    assert_eq!(sim.pending_down(target).unwrap().at_tick, at + 600);
    let h = health(&sim, target);
    assert!((840.0..860.0).contains(&h), "{h}");
    // Without a threshold the slow round starts it too: from the tick it arrives.
    let (sim, log, target, _) = play(clock(None), 150.0, 0.00402, SLOW_AIM_M);
    assert_eq!(names(&log), ["hit", "wounded"], "{log:?}");
    let at = hit_tick(&log, target, "abdomen");
    assert_eq!(sim.pending_down(target).unwrap().at_tick, at + 600);
}

#[test]
fn a_pending_down_is_in_the_state_hash() {
    // One world: a thorax with a clock of ten seconds, and a pelvis that costs the same and
    // has none. Both guns are 10 m from the body, so their rounds arrive with the same energy;
    // the body has health enough for both.
    let world = || {
        let mut w = range();
        let thorax = default_zone("thorax", |z| z.down_after_s = Some(10.0));
        let pelvis = default_zone("pelvis", |z| z.damage = 1.0);
        let chest = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
        let hip = add_gun(&mut w, [0.0, 0.0, -19.982], m855(Some(0.25)), PELVIS_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thorax, pelvis],
            1000.0,
            false,
        );
        (w, chest, hip, target)
    };
    let (_, chest, hip, _) = world();
    // Both guns fire once, a second apart, the other way round: the same two wounds, the same
    // health, the same launchers at the end. Only the clock differs, by when it started.
    let play = |first: EntityId, first_yaw: f64, second: EntityId, second_yaw: f64| {
        let (w, chest, hip, target) = world();
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        let mut log = Vec::new();
        fire(&mut sim, first, first_yaw);
        for i in 0..120u64 {
            if i == 60 {
                fire(&mut sim, second, second_yaw);
            }
            sim.step(1);
            hashes.push(sim.state_hash());
            log.extend(sim.take_events());
        }
        let hits = (
            hit_tick(&log, target, "thorax"),
            hit_tick(&log, target, "pelvis"),
        );
        let magazines = (*sim.magazine(chest).unwrap(), *sim.magazine(hip).unwrap());
        (
            hashes,
            health(&sim, target),
            magazines,
            sim.pending_down(target).map(|p| p.at_tick),
            hits,
        )
    };
    let (a, health_a, magazines_a, clock_a, hits_a) = play(chest, 0.0, hip, 180.0);
    let (b, health_b, magazines_b, clock_b, hits_b) = play(hip, 180.0, chest, 0.0);
    assert_eq!(hits_a, (1, 61));
    assert_eq!(hits_b, (61, 1));
    assert_eq!((health_a, magazines_a), (health_b, magazines_b));
    assert_eq!((clock_a, clock_b), (Some(601), Some(661)));
    // The same everything else, another tick to go down at: another hash, from the second
    // hit on (before it, one has a clock and the other none). A world where no clock ever
    // starts writes nothing, so it hashes as it did: the pinned hashes of the engine and of
    // `cargo xtask wasm-hash` are that proof.
    assert_ne!(a[60], b[60], "tick 61");
    assert_ne!(a[119], b[119], "tick 120");
}

#[test]
fn the_events_are_written_as_documented() {
    let down = |delayed| {
        serde_json::to_value(Event {
            tick: 601,
            kind: EventKind::Down {
                who: EntityId(2),
                target: EntityId(3),
                zone: Some("thorax".into()),
                delayed,
                cause: None,
            },
        })
        .unwrap()
    };
    // A down by the hit itself is written as it always was.
    assert_eq!(
        down(false),
        serde_json::json!({"tick": 601, "event": "down", "who": 2, "target": 3, "zone": "thorax"})
    );
    assert_eq!(
        down(true),
        serde_json::json!({"tick": 601, "event": "down", "who": 2, "target": 3, "zone": "thorax", "delayed": true})
    );
    let wounded = serde_json::to_value(Event {
        tick: 1,
        kind: EventKind::Wounded {
            who: EntityId(2),
            target: EntityId(3),
            zone: "thorax".into(),
            down_at_tick: 601,
        },
    })
    .unwrap();
    assert_eq!(
        wounded,
        serde_json::json!({"tick": 1, "event": "wounded", "who": 2, "target": 3, "zone": "thorax", "down_at_tick": 601})
    );
    // Ten seconds is six hundred ticks.
    assert_eq!((10.0f64 / DT).ceil() as u64, 600);
}

#[test]
fn a_fall_that_downs_the_character_drops_the_pending_down() {
    let thorax = default_zone("thorax", |z| z.down_after_s = Some(10.0));
    let mut w = range();
    // The body starts 20 m up and lands after two seconds, far faster than a fall that downs
    // at once.
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 20.0 + THORAX_M);
    let target = add_body(&mut w, [0.0, 20.0, -10.0], vec![thorax], 100.0, false);
    let mut sim = Sim::new(w).unwrap();
    fire(&mut sim, gun, 0.0);
    let mut log = Vec::new();
    run(&mut sim, 700, &mut log);
    assert_eq!(hit_tick(&log, target, "thorax"), 1);
    assert_eq!(of_kind(&log, "wounded").len(), 1, "{:?}", names(&log));
    let fall = of_kind(&log, "fall");
    assert_eq!(fall.len(), 1, "{:?}", names(&log));
    assert!(fall[0].tick < 150, "{:?}", fall[0]);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, fall[0].tick);
    // The body has hit zones (the defaults): a fall from the fatal speed downs it by the
    // head (`docs/design/falls.md`, *Hit zones*).
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: target,
            target,
            zone: Some("head".into()),
            delayed: false,
            cause: None,
        }
    );
    assert!(sim.pending_down(target).is_none());
}

#[test]
fn a_pending_down_survives_a_take_over_that_keeps_the_character_and_goes_with_one_that_leaves() {
    let thorax = default_zone("thorax", |z| z.down_after_s = Some(10.0));
    let world = || {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thorax.clone()],
            100.0,
            false,
        );
        (w, gun, target)
    };
    // A change that does not touch the character: its clock runs on.
    let (w, gun, target) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 601);
    let mut changed = sim.world().clone();
    changed.entity_mut(gun).unwrap().name = "Post".into();
    sim.replace_world(changed).unwrap();
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 601);
    run(&mut sim, 700, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 601);
    // A character that leaves takes its clock with it.
    let (w, gun, target) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    assert!(sim.pending_down(target).is_some());
    let mut changed = sim.world().clone();
    changed.remove_entity(target);
    sim.replace_world(changed).unwrap();
    assert!(sim.pending_down(target).is_none());
    run(&mut sim, 700, &mut log);
    assert_eq!(of_kind(&log, "down").len(), 0, "{:?}", names(&log));
}

#[test]
fn a_round_that_breaks_up_in_a_thigh_with_a_bone_breaks_it_and_starts_the_clock() {
    // Where the clock meets the bones and the rounds that break up (the same day's work,
    // merged): the right thigh with a femur (a quarter of the zone wide; any round that
    // reaches it breaks it) and a clock of two seconds from 300 J left in it; an M855 that
    // breaks up 12 cm in, along the thigh's axis, 10 m away (as the fracture tests shoot
    // it). The round breaks at the axis, inside the bone; the point goes on, breaks the
    // femur and stops; what the round left there starts the clock. The leg is gone at once
    // and the body prone; two seconds later the character is down, `delayed`.
    let mut launcher = m855(Some(0.2));
    launcher.fragmentation = Some(Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m: 0.12,
        fragments: 4,
        point_share: 0.6,
        spread_m: 0.07,
        fragment_depth_m: 0.08,
    });
    let thigh = default_zone("leg_right", |z| {
        z.bone_radius = Some(0.25);
        z.down_after_s = Some(2.0);
        z.down_after_above_j = Some(300.0);
    });
    let play = || {
        let mut w = range();
        // The thigh's axis: the body's radius times the zone's offset, 0.4 m up.
        let gun = add_gun(&mut w, [0.105, 0.0, 0.0], launcher.clone(), 0.4);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], vec![thigh.clone()], 100.0, false);
        let mut sim = Sim::new(w).unwrap();
        for _ in 0..10 {
            sim.step(1);
        }
        sim.take_events();
        fire(&mut sim, gun, 0.0);
        sim.step(1);
        let events = sim.take_events();
        (sim, events, target)
    };
    let (mut sim, events, target) = play();
    let hash_then = sim.state_hash();
    // The tick of the hit: the break, the bone, the stop, then the clock (said with the
    // wound, after the walk).
    let mut sorted = names(&events);
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        vec!["fracture", "fragment", "hit", "wounded"],
        "{events:?}"
    );
    assert_eq!(names(&events).last(), Some(&"wounded"), "{events:?}");
    let EventKind::Wounded {
        target: warded,
        zone,
        down_at_tick,
        ..
    } = of_kind(&events, "wounded")[0].kind.clone()
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!((warded, zone.as_str()), (target, "leg_right"));
    let at = hit_tick(&events, target, "leg_right");
    assert_eq!(down_at_tick, at + 120, "two seconds of ticks");
    // That same tick: the bone is broken, the body on the ground, and the clock runs.
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        (limbs.leg_right, limbs.broken()),
        (0.0, vec![Limb::LegRight])
    );
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Prone);
    assert_eq!(
        sim.pending_down(target).map(|p| p.at_tick),
        Some(down_at_tick)
    );
    assert!(
        !sim.world()
            .entity(target)
            .unwrap()
            .health()
            .unwrap()
            .is_down()
    );
    // It fights on (here: it lies still) until the tick the clock counts to.
    let mut log = Vec::new();
    run(&mut sim, 119, &mut log);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
    assert!(
        !sim.world()
            .entity(target)
            .unwrap()
            .health()
            .unwrap()
            .is_down()
    );
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, down_at_tick);
    let EventKind::Down {
        target: down,
        delayed,
        zone,
        ..
    } = &downs[0].kind
    else {
        panic!("{:?}", names(&log))
    };
    assert_eq!(
        (*down, zone.as_deref(), *delayed),
        (target, Some("leg_right"), true)
    );
    assert!(
        sim.world()
            .entity(target)
            .unwrap()
            .health()
            .unwrap()
            .is_down()
    );
    assert!(sim.pending_down(target).is_none(), "the clock is spent");
    // The same shot twice: the same events and the same hash at the tick of the hit.
    let (again, events_b, _) = play();
    assert_eq!(names(&events_b), names(&events));
    assert_eq!(again.state_hash(), hash_then);
}
