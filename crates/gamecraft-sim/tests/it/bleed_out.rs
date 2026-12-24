//! Bleeding out (`docs/design/ballistics.md`, *Bleeding*): a hit in a zone with
//! `bleed_ml_per_min` opens a wound, every tick costs blood at the rates of the wounds added
//! up, in whole microlitres, and when the character has lost `bleed_down_share` of its
//! `blood_volume_ml` it goes down through the pending slot, `delayed` and `cause: bleed`,
//! naming the zone that bled most; the earliest clock wins, a zone's or the bleeding's; a down
//! by any other cause ends it; a take-over keeps it for a character that stays.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{DT, Event, EventKind, Input, Sim, TICKS_PER_MINUTE};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZone, HitZones, Launcher, World,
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

/// Someone at `position`, facing north, with `zones` beside the defaults, `health` health.
fn add_body(w: &mut World, position: [f64; 3], zones: Vec<HitZone>, health: Health) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(health),
            Component::HitZones(HitZones { zones }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A health of `max`, with `volume_ml` of blood and a down share of `share` (left out: the
/// defaults).
fn blood(max: f64, volume_ml: Option<f64>, share: Option<f64>) -> Health {
    Health {
        max,
        current: max,
        armor: 0.0,
        blood_volume_ml: volume_ml,
        bleed_down_share: share,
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
/// is shorter than its zone is wide, so each is a sphere at the middle of its band. The body
/// is 10 m north of the guns and shot from the front (from the side a round meets an arm
/// first and is taken into the zone behind it where it leaves the arm, since the walk of
/// 2026-12-01 enters it there: `bleed_walk.rs` has the side shot through the overlap).
const THORAX_M: f64 = 1.404;
/// The thigh: the right leg's axis is 0.35 of the body's radius (0.3 m) to the right, its
/// capsule from 0.21 to 0.726 m up. A round at 0.4 m, 0.105 m to the right, goes through
/// its middle, 24 cm of tissue.
const THIGH_X_M: f64 = 0.105;
const THIGH_M: f64 = 0.4;
/// The abdomen's sphere.
const ABDOMEN_M: f64 = 1.152;

/// The whole microlitres a minute of a rate in millilitres per minute.
fn ul(ml_per_min: f64) -> u64 {
    (ml_per_min * 1000.0).round() as u64
}

/// The down tick of a bleed, from the arithmetic: a hit in `hit_tick`, after `credit_ul_ticks`
/// of the unit the simulation counts in was lost by the tick before (a tick's worth is the
/// rate in µL/min: a minute is [`TICKS_PER_MINUTE`] ticks), with the wounds adding up to
/// `rate` µL/min, and `volume_ml` of blood of which `share` downs.
fn down_tick(hit_tick: u64, credit_ul_ticks: u64, rate: u64, volume_ml: f64, share: f64) -> u64 {
    let down_at = (share * volume_ml * 1000.0).ceil() as u64 * TICKS_PER_MINUTE;
    let left = down_at - credit_ul_ticks;
    hit_tick + left.div_ceil(rate)
}

#[test]
fn a_thigh_at_200_ml_per_min_downs_after_exactly_1750_ml_and_the_character_acts_till_then() {
    // The thigh bleeds at 200 mL/min; 5000 mL of blood, down at 0.35 of it: 1750 mL, which
    // takes 1750 / 200 = 8.75 minutes = 525 s = 525 / DT = 31500 ticks.
    assert_eq!((525.0f64 / DT).ceil() as u64, 31_500);
    assert_eq!(down_tick(1, 0, ul(200.0), 5000.0, 0.35), 31_501);
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let mut w = range();
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    // It walks on (the leg is spent, so slowly) until it is down: a down character takes no
    // input and does not move.
    sim.set_input(
        target,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    fire(&mut sim, gun, 0.0);
    let mut log = Vec::new();
    let mut moved: Vec<(u64, bool)> = Vec::new();
    let mut lost: Vec<(u64, f64)> = Vec::new();
    let mut slot: Vec<(u64, Option<u64>)> = Vec::new();
    let mut before_down = f64::NAN;
    for _ in 0..31_501 {
        let before = sim.world().entity(target).unwrap().position;
        sim.step(1);
        let tick = sim.tick();
        log.extend(sim.take_events());
        let after = sim.world().entity(target).unwrap().position;
        moved.push((tick, after != before));
        lost.push((tick, sim.bleeding(target).map_or(f64::NAN, |b| b.lost_ml)));
        slot.push((tick, sim.pending_down(target).map(|p| p.at_tick)));
        if tick == 31_500 {
            // The tick before the down: the wound alone cost about 50 of its 1000.
            before_down = health(&sim, target);
        }
    }
    let at = hit_tick(&log, target, "leg_right");
    assert_eq!(at, 1);
    // The wound is said at the hit, with the tick it will down the character at.
    let bleeding = of_kind(&log, "bleeding");
    assert_eq!(bleeding.len(), 1, "{:?}", names(&log));
    assert_eq!(bleeding[0].tick, at);
    assert_eq!(
        bleeding[0].kind,
        EventKind::Bleeding {
            who: gun,
            target,
            zone: "leg_right".into(),
            ml_per_min: 200.0,
            down_at_tick: at + 31_500,
        }
    );
    // The slot counts the bleed, from the tick after the hit to the tick before the down.
    for (tick, at_tick) in &slot {
        assert_eq!(
            *at_tick,
            (at <= *tick && *tick < at + 31_500).then_some(at + 31_500),
            "tick {tick}"
        );
    }
    // The loss is whole microlitres: a tick's worth after the hit tick, a minute's after a
    // minute of ticks (the hit's tick counts as a whole one).
    assert_eq!(lost[0], (1, 55.0 / 1000.0));
    assert_eq!(lost[3600], (3601, 200.055));
    // It acted until the tick before the down, and not from it on.
    for (tick, moved) in &moved {
        assert_eq!(*moved, *tick < at + 31_500, "tick {tick}");
    }
    assert!((900.0..1000.0).contains(&before_down), "{before_down}");
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, at + 31_500);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: gun,
            target,
            zone: Some("leg_right".into()),
            delayed: true,
            cause: Some(gamecraft_sim::Cause::Bleed),
        }
    );
    // Down: health 0, no clock, nothing bleeding any more.
    assert_eq!(health(&sim, target), 0.0);
    assert!(sim.pending_down(target).is_none());
    assert!(sim.bleeding(target).is_none());
}

#[test]
fn two_wounds_add_up_and_the_down_tick_is_the_arithmetic_of_what_was_lost_before() {
    // The thigh at 200 mL/min in tick 1; the thorax at 100 more in tick 601. By the tick
    // before that hit 600 ticks of 200 mL/min were lost, 600 * 200 / 3600 = 33.33 mL; the
    // remaining 1716.67 mL at 300 mL/min takes 343.33 s = 20600 ticks: down in tick 21201.
    assert_eq!(
        down_tick(601, 600 * ul(200.0), ul(300.0), 5000.0, 0.35),
        21_201
    );
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let chest = default_zone("thorax", |z| z.bleed_ml_per_min = Some(100.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let chest_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, chest],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 600, &mut log);
    let b = sim.bleeding(target).unwrap();
    assert_eq!(
        (b.lost_ml, b.ml_per_min),
        (
            ((600 * ul(200.0)) / TICKS_PER_MINUTE) as f64 / 1000.0,
            200.0
        )
    );
    fire(&mut sim, chest_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(hit_tick(&log, target, "thorax"), 601);
    let bleeding = of_kind(&log, "bleeding");
    assert_eq!(bleeding.len(), 2, "{:?}", names(&log));
    assert_eq!(
        (bleeding[1].tick, bleeding[1].kind.clone()),
        (
            601,
            EventKind::Bleeding {
                who: chest_gun,
                target,
                zone: "thorax".into(),
                ml_per_min: 100.0,
                down_at_tick: 21_201,
            }
        )
    );
    let b = sim.bleeding(target).unwrap();
    assert_eq!((b.ml_per_min,), (300.0,));
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 21_201);
    // The thigh bled most by then: 21200 ticks of 200 against 20600 of 100.
    run(&mut sim, 20_599, &mut log);
    assert!(!of_kind(&log, "down").iter().any(|d| d.tick < 21_201));
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 1750.0);
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 21_201);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: leg_gun,
            target,
            zone: Some("leg_right".into()),
            delayed: true,
            cause: Some(gamecraft_sim::Cause::Bleed),
        }
    );
    // The other way round, the thorax's 300 from tick 1 on a second wound at 100 in the
    // thigh: the thorax bled most at the down (15900 ticks of 300 against 15300 of 100),
    // and its shooter is named.
    let down_at = down_tick(601, 600 * ul(300.0), ul(400.0), 5000.0, 0.35);
    assert_eq!(down_at, 15_901);
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(100.0));
    let chest = default_zone("thorax", |z| z.bleed_ml_per_min = Some(300.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let chest_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, chest],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest_gun, 0.0);
    run(&mut sim, 600, &mut log);
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, u32::try_from(down_at - 600).unwrap(), &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: chest_gun,
            target,
            zone: Some("thorax".into()),
            delayed: true,
            cause: Some(gamecraft_sim::Cause::Bleed),
        }
    );
}

#[test]
fn the_earliest_of_a_zone_clock_and_the_bleeding_wins_and_there_is_one_down() {
    // 2000 mL/min downs in 52.5 s (3150 ticks).
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(2000.0));
    // A clock of ten seconds on the thorax is the earlier (its round is the first to
    // arrive): the `bleeding` says its tick, the down is the clock's (no cause), and the
    // bleeding ends with it.
    let world = |clock: f64| {
        let mut w = range();
        let chest = default_zone("thorax", |z| z.down_after_s = Some(clock));
        let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let chest_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh.clone(), chest],
            blood(1000.0, None, None),
        );
        (w, leg_gun, chest_gun, target)
    };
    let (w, leg_gun, chest_gun, target) = world(10.0);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest_gun, 0.0);
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 1, &mut log);
    let wounded = of_kind(&log, "wounded");
    let bleeding = of_kind(&log, "bleeding");
    assert_eq!((wounded.len(), bleeding.len()), (1, 1), "{:?}", names(&log));
    assert_eq!(wounded[0].tick, 1);
    assert_eq!(
        (bleeding[0].tick, bleeding[0].kind.clone()),
        (
            1,
            EventKind::Bleeding {
                who: leg_gun,
                target,
                zone: "leg_right".into(),
                ml_per_min: 2000.0,
                down_at_tick: 601,
            }
        )
    );
    assert!(sim.bleeding(target).is_some());
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 601);
    run(&mut sim, 599, &mut log);
    assert!(sim.bleeding(target).is_some());
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: chest_gun,
            target,
            zone: Some("thorax".into()),
            delayed: true,
            cause: None,
        }
    );
    assert!(sim.bleeding(target).is_none());
    // On, past where the bleed would have downs it: no second down.
    run(&mut sim, 4000, &mut log);
    assert_eq!(of_kind(&log, "down").len(), 1, "{:?}", names(&log));

    // An hour's clock on the thorax: the bleed is the earlier. The `wounded` of the clock
    // says the bleed's tick (it started first), and the down is the bleed's.
    let (w, leg_gun, chest_gun, target) = world(3600.0);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(
        of_kind(&log, "wounded")[0].kind.clone(),
        EventKind::Wounded {
            who: chest_gun,
            target,
            zone: "thorax".into(),
            down_at_tick: 1 + 216_000,
        }
    );
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 1, &mut log);
    let bleeding = of_kind(&log, "bleeding");
    assert_eq!(bleeding.len(), 1, "{:?}", names(&log));
    assert_eq!(bleeding[0].tick, 2);
    assert_eq!(
        (
            bleeding[0].kind.clone(),
            sim.pending_down(target).unwrap().at_tick
        ),
        (
            EventKind::Bleeding {
                who: leg_gun,
                target,
                zone: "leg_right".into(),
                ml_per_min: 2000.0,
                down_at_tick: 2 + 3150,
            },
            2 + 3150
        )
    );
    run(&mut sim, 3149, &mut log);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: leg_gun,
            target,
            zone: Some("leg_right".into()),
            delayed: true,
            cause: Some(gamecraft_sim::Cause::Bleed),
        }
    );
    assert!(sim.pending_down(target).is_none());
}

#[test]
fn below_bleed_above_j_no_wound_and_a_zone_without_a_rate_does_not_bleed() {
    const SLOW_AIM_M: f64 = ABDOMEN_M + 0.021;
    // The abdomen with a threshold of 2000 J: a slow round of 45 J opens nothing, a heavy
    // one (9.5 g at 838 m/s: 3337 J) does.
    let play = |zone: HitZone, muzzle_velocity_mps: f64, mass_kg: f64, aim_m: f64| {
        let mut round = m855(Some(0.25));
        round.muzzle_velocity_mps = muzzle_velocity_mps;
        round.mass_kg = mass_kg;
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], round, aim_m);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![zone],
            blood(1000.0, None, None),
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 60, &mut log);
        (sim, log, target, gun)
    };
    let gut = |threshold: Option<f64>| {
        default_zone("abdomen", |z| {
            z.bleed_ml_per_min = Some(200.0);
            z.bleed_above_j = threshold;
        })
    };
    let (sim, log, target, _) = play(gut(Some(2000.0)), 150.0, 0.00402, SLOW_AIM_M);
    assert_eq!(names(&log), ["hit"], "{log:?}");
    assert_eq!(hit_tick(&log, target, "abdomen"), 4);
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
    let (_sim, log, target, gun) = play(gut(Some(2000.0)), 838.0, 0.0095, 1.152);
    assert_eq!(names(&log), ["hit", "bleeding"], "{log:?}");
    let at = hit_tick(&log, target, "abdomen");
    assert_eq!(at, 1);
    assert_eq!(
        of_kind(&log, "bleeding")[0].kind.clone(),
        EventKind::Bleeding {
            who: gun,
            target,
            zone: "abdomen".into(),
            ml_per_min: 200.0,
            down_at_tick: 31_501,
        }
    );
    // Without a threshold the slow round opens it too; a rate of 0 opens nothing; a zone
    // without a rate (the default thorax) does not bleed.
    let (sim, log, target, _) = play(gut(None), 150.0, 0.00402, SLOW_AIM_M);
    assert_eq!(names(&log), ["hit", "bleeding"], "{log:?}");
    assert_eq!(
        sim.pending_down(target).unwrap().at_tick,
        hit_tick(&log, target, "abdomen") + 31_500
    );
    let (_sim, log, _target, _) = play(gut(Some(0.0)), 150.0, 0.00402, SLOW_AIM_M);
    assert_eq!(names(&log), ["hit", "bleeding"], "{log:?}");
    let (sim, log, target, _) = play(
        default_zone("abdomen", |z| z.bleed_ml_per_min = Some(0.0)),
        838.0,
        0.0095,
        ABDOMEN_M,
    );
    assert_eq!(names(&log), ["hit"], "{log:?}");
    assert!(sim.bleeding(target).is_none());
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], vec![], blood(1000.0, None, None));
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 60, &mut log);
    assert_eq!(names(&log), ["hit"], "{log:?}");
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
}

#[test]
fn the_same_shots_give_the_same_hash_a_long_bleed_ends_on_the_arithmetic_tick_and_the_hash_moves() {
    // 50 mL/min, 0.3 of 5000 mL: 1500 mL in 30 minutes = 108000 ticks, to the tick.
    assert_eq!(down_tick(1, 0, ul(50.0), 5000.0, 0.3), 108_001);
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(50.0));
    let world = || {
        let mut w = range();
        let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh.clone()],
            blood(1000.0, Some(5000.0), Some(0.3)),
        );
        (w, gun, target)
    };
    let play = || {
        let (w, gun, target) = world();
        let mut sim = Sim::new(w).unwrap();
        fire(&mut sim, gun, 0.0);
        let mut log = Vec::new();
        let mut hashes = Vec::new();
        for _ in 0..108_000 {
            sim.step(1);
            log.extend(sim.take_events());
            hashes.push(sim.state_hash());
        }
        let last = sim.bleeding(target).unwrap();
        (sim, log, target, hashes, last)
    };
    let (mut sim, log, target, hashes, last) = play();
    assert_eq!(last.lost_ml, 1500.0);
    assert_eq!(last.ml_per_min, 50.0);
    assert!(of_kind(&log, "down").is_empty());
    // The hash moves every tick while it bleeds.
    assert_ne!(hashes[1000], hashes[1001]);
    sim.step(1);
    let downs = sim.take_events();
    assert_eq!(downs.len(), 1, "{downs:?}");
    assert_eq!(downs[0].tick, 108_001);
    assert!(sim.bleeding(target).is_none());
    // Twice the same.
    let (again, log_again, _, hashes_again, _) = play();
    assert_eq!(names(&log_again), names(&log));
    assert_eq!(hashes_again, hashes);
    assert_eq!(again.state_hash(), hashes[108_000 - 1]);
    // Which zone bleeds at which rate makes another history: 200 in the thigh at tick 1
    // and 100 in the thorax at 61, or the other way round. The same health, the same sum of
    // rates and so the same down tick (21021: 60 ticks of 200, then 300); another hash from
    // the first tick on, because the zones differ.
    let two = |first_thigh: bool| {
        let thigh = default_zone("leg_right", |z| {
            z.bleed_ml_per_min = Some(if first_thigh { 200.0 } else { 100.0 });
        });
        let chest = default_zone("thorax", |z| {
            z.bleed_ml_per_min = Some(if first_thigh { 100.0 } else { 200.0 });
        });
        let mut w = range();
        let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let chest_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh, chest],
            blood(1000.0, None, None),
        );
        let mut sim = Sim::new(w).unwrap();
        let (first, second) = if first_thigh {
            (leg_gun, chest_gun)
        } else {
            (chest_gun, leg_gun)
        };
        fire(&mut sim, first, 0.0);
        let mut hashes = Vec::new();
        for i in 0..120u64 {
            if i == 60 {
                fire(&mut sim, second, 0.0);
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (
            hashes,
            health(&sim, target),
            sim.pending_down(target).map(|p| p.at_tick),
        )
    };
    let (a, health_a, down_a) = two(true);
    let (b, health_b, down_b) = two(false);
    assert_eq!(health_a, health_b);
    assert_eq!((down_a, down_b), (Some(21_021), Some(21_021)));
    assert_ne!(a[0], b[0], "tick 1");
    assert_ne!(a[60], b[60], "tick 61");
    assert_ne!(a[119], b[119], "tick 120");
}

#[test]
fn the_events_are_written_as_documented() {
    let bleeding = serde_json::to_value(Event {
        tick: 1,
        kind: EventKind::Bleeding {
            who: EntityId(3),
            target: EntityId(7),
            zone: "leg_right".into(),
            ml_per_min: 200.0,
            down_at_tick: 31_501,
        },
    })
    .unwrap();
    assert_eq!(
        bleeding,
        serde_json::json!({"tick": 1, "event": "bleeding", "who": 3, "target": 7,
            "zone": "leg_right", "ml_per_min": 200.0, "down_at_tick": 31501})
    );
    let down = |cause| {
        serde_json::to_value(Event {
            tick: 31_501,
            kind: EventKind::Down {
                who: EntityId(3),
                target: EntityId(7),
                zone: Some("leg_right".into()),
                delayed: true,
                cause,
            },
        })
        .unwrap()
    };
    // A clock's down is written as it was.
    assert_eq!(
        down(None),
        serde_json::json!({"tick": 31501, "event": "down", "who": 3, "target": 7,
            "zone": "leg_right", "delayed": true})
    );
    assert_eq!(
        down(Some(gamecraft_sim::Cause::Bleed)),
        serde_json::json!({"tick": 31501, "event": "down", "who": 3, "target": 7,
            "zone": "leg_right", "delayed": true, "cause": "bleed"})
    );
}

#[test]
fn a_down_by_another_cause_ends_the_bleeding_and_a_take_over_keeps_it_with_the_character() {
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    // A fatal fall: down by the fall, not by bleeding, and nothing bleeds on.
    let mut w = range();
    let gun = add_gun(
        &mut w,
        [THIGH_X_M, 0.0, 0.0],
        m855(Some(0.2)),
        20.0 + THIGH_M,
    );
    let target = add_body(
        &mut w,
        [0.0, 20.0, -10.0],
        vec![thigh.clone()],
        blood(100.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    fire(&mut sim, gun, 0.0);
    let mut log = Vec::new();
    run(&mut sim, 700, &mut log);
    assert_eq!(of_kind(&log, "bleeding").len(), 1, "{:?}", names(&log));
    assert!(sim.bleeding(target).is_none());
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert!(matches!(
        &downs[0].kind,
        EventKind::Down { cause: None, .. }
    ));
    // A head hit downs at once and ends it.
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let head_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), 1.674);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh.clone()],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 30, &mut log);
    assert!(sim.bleeding(target).is_some());
    fire(&mut sim, head_gun, 0.0);
    run(&mut sim, 700, &mut log);
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
    assert_eq!(of_kind(&log, "down").len(), 1, "{:?}", names(&log));
    // A change that does not touch the character: it bleeds on.
    let world = || {
        let mut w = range();
        let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh.clone()],
            blood(1000.0, None, None),
        );
        (w, gun, target)
    };
    let (w, gun, target) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    let ten = ((10 * ul(200.0)) / TICKS_PER_MINUTE) as f64 / 1000.0;
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, ten);
    let mut changed = sim.world().clone();
    changed.entity_mut(gun).unwrap().name = "Post".into();
    sim.replace_world(changed).unwrap();
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, ten);
    run(&mut sim, 10, &mut log);
    assert_eq!(
        sim.bleeding(target).unwrap().lost_ml,
        ((20 * ul(200.0)) / TICKS_PER_MINUTE) as f64 / 1000.0
    );
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 31_501);
    // A character that leaves takes its bleeding with it; one the new world shows as down
    // loses it.
    let (w, gun, target) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    let mut changed = sim.world().clone();
    changed.remove_entity(target);
    sim.replace_world(changed).unwrap();
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
    let (w, gun, target) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    let mut changed = sim.world().clone();
    changed
        .entity_mut(target)
        .unwrap()
        .health_mut()
        .unwrap()
        .current = 0.0;
    sim.replace_world(changed).unwrap();
    assert!(sim.bleeding(target).is_none());
    assert!(sim.pending_down(target).is_none());
    run(&mut sim, 700, &mut log);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
}
