//! Incapacitation (`docs/design/ballistics.md`, *Down, revive and die*): a character whose
//! `health` carries an `incapacitation` block that is on is down and alive when its health
//! reaches 0, on a clock, and another character brings it back with a revive; without the
//! block it is dead at once, as it always was, and no hash moves. The clock, the treatments
//! on a character down and alive, a hit on it, the take-over by a command, and the events.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{
    DeathCause, DropReason, Event, EventKind, Input, Sim, TICK_HZ, Treat, TreatKind, Treating,
};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones,
    Incapacitation, Item, Launcher, Slot, TreatSite, Treatment, TreatmentKind, World,
};
use serde_json::json;

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, no spread, going `depth` metres through tissue.
fn m855(depth: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.0,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(depth),
        ..Launcher::default()
    }
}

/// A round that downs a body of 100 health at once: 1710 J at the muzzle, a tenth of a
/// health point a joule (170 at 10 m).
fn lethal() -> Launcher {
    Launcher {
        damage_per_joule: 0.1,
        ..m855(0.2)
    }
}

/// A round that costs about half the health of that body (51 at 10 m).
fn light() -> Launcher {
    Launcher {
        damage_per_joule: 0.03,
        ..m855(0.2)
    }
}

/// A round that opens the thigh's wound and costs no health.
fn harmless() -> Launcher {
    Launcher {
        damage_per_joule: 0.0,
        ..m855(0.2)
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
fn add_gun(w: &mut World, at: [f64; 3], launcher: Launcher, height: f64) -> EntityId {
    let mut launcher = launcher;
    launcher.muzzle_height_m = height;
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The block: on, a clock of `bleed_out_s`, revived with `revive_health` of the max, finished
/// by a hit above `die_above_damage` (left out: any hit that hurts).
fn block(bleed_out_s: f64, revive_health: f64, die_above_damage: Option<f64>) -> Incapacitation {
    Incapacitation {
        enabled: true,
        bleed_out_s,
        revive_health,
        die_above_damage,
    }
}

/// A health of 100, `current` now, with the block when `incapacitation` is given.
fn health(current: f64, incapacitation: Option<Incapacitation>) -> Health {
    Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation,
    }
}

/// An item called `name`, a single unit, with the treatment.
fn add_item(w: &mut World, name: &str, treatment: Treatment) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [20.0, 0.0, 20.0],
        components: vec![
            Component::Item(Item::default()),
            Component::Treatment(treatment),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, facing north, with `health`, the hit zones `zones` (none when left
/// out), and, when `items` is not empty, a container with the slot `kit` that holds them.
fn add_body(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    health: Health,
    zones: Option<Vec<HitZone>>,
    items: &[EntityId],
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(health),
    ];
    components.extend(zones.map(|zones| Component::HitZones(HitZones { zones })));
    if !items.is_empty() {
        components.push(Component::Container(Container {
            slots: vec![Slot::named("kit")],
            ..Container::default()
        }));
    }
    let id = w
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    for item in items {
        w.stow(*item, id, "kit").unwrap();
    }
    id
}

/// What brings a character that is down back, in `duration_s`, with the share of its `max`
/// health the item names (left out: the character's own).
fn reviver(duration_s: f64, revive_health: Option<f64>) -> Treatment {
    Treatment {
        kind: TreatmentKind::Revive,
        applies_to: None,
        duration_s,
        stop_share: None,
        function_share: None,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health,
    }
}

/// A medkit: `health_per_s` health and `blood_ml_per_s` millilitres of blood a second, up to
/// three quarters, in `duration_s`.
fn medkit(duration_s: f64, health_per_s: f64, blood_ml_per_s: f64) -> Treatment {
    Treatment {
        kind: TreatmentKind::Heal,
        applies_to: None,
        duration_s,
        stop_share: None,
        function_share: None,
        health_per_s: Some(health_per_s),
        blood_ml_per_s: Some(blood_ml_per_s),
        up_to: Some(0.75),
        revive_health: None,
    }
}

/// A dressing that goes on every site and stops nine tenths, in 4 s.
fn dressing() -> Treatment {
    Treatment {
        kind: TreatmentKind::Dressing,
        applies_to: Some(vec![
            TreatSite::Limb,
            TreatSite::Junctional,
            TreatSite::Truncal,
        ]),
        duration_s: 4.0,
        stop_share: Some(0.9),
        function_share: None,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A tourniquet item for the limbs that takes `duration_s` to put on.
fn tourniquet_item(duration_s: f64) -> Treatment {
    Treatment {
        kind: TreatmentKind::Tourniquet,
        applies_to: Some(vec![TreatSite::Limb]),
        duration_s,
        stop_share: None,
        function_share: None,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A thigh that bleeds 200 mL/min from a round in tick 1 (`bleed_out.rs`): down by bleeding
/// in tick 31501 without help.
fn bleeding_thigh() -> HitZone {
    let mut zone = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == "leg_right")
        .unwrap();
    zone.bleed_ml_per_min = Some(200.0);
    zone
}

/// Where the zones of a standing body of 1.8 m are, metres over the feet (`bleed_out.rs`):
/// shot from the front by guns 10 m north of the body at [0, 0, -10].
const THIGH_M: f64 = 0.4;
const THIGH_X_M: f64 = 0.105;

/// Where a medic stands from the one it treats: within the reach (2 m from its eye to the
/// body's axis) without touching it, and out of reach.
const WITHIN_REACH_M: f64 = 1.5;
const OUT_OF_REACH_M: f64 = 3.5;

/// The whole `bleed_out_s` of the tests, in ticks.
fn clock_ticks(bleed_out_s: f64) -> u64 {
    (bleed_out_s * f64::from(TICK_HZ)) as u64
}

/// The range: a lethal gun on the body's line, a harmless gun on the thigh's line, the target
/// at [0, 0, -10] with `target` health and the thigh when `bleeds`, and a medic at `medic_x`
/// of 1000 health carrying `kit`.
struct Field {
    gun: EntityId,
    wound_gun: EntityId,
    target: EntityId,
    medic: EntityId,
}

fn field(target: Health, medic_x: f64, kit: &[(&str, Treatment)], bleeds: bool) -> (World, Field) {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], lethal(), 1.0);
    let wound_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], harmless(), THIGH_M);
    let kit: Vec<EntityId> = kit
        .iter()
        .map(|(n, t)| add_item(&mut w, n, t.clone()))
        .collect();
    let target = add_body(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        target,
        bleeds.then(|| vec![bleeding_thigh()]),
        &[],
    );
    let medic = add_body(
        &mut w,
        "Medic",
        [medic_x, 0.0, -10.0],
        Health {
            max: 1000.0,
            current: 1000.0,
            ..Health::default()
        },
        None,
        &kit,
    );
    (
        w,
        Field {
            gun,
            wound_gun,
            target,
            medic,
        },
    )
}

/// Fires `gun` level, along `yaw_deg`.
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

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn health_of(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// What `who` carries, by name.
fn carried(sim: &Sim, who: EntityId) -> Vec<String> {
    let world = sim.world();
    world
        .contents(who)
        .into_iter()
        .map(|id| world.entity(id).unwrap().name.clone())
        .collect()
}

/// `treater`'s `treat` is refused with a sentence that has every one of `needles`, and
/// nothing changes: not the state, not the events waiting.
fn refused(sim: &mut Sim, treater: EntityId, treat: Treat, needles: &[&str]) {
    let before = sim.state_hash();
    let err = sim
        .treat(treater, treat.clone())
        .expect_err(&format!("{treat:?} should be refused"));
    let msg = err.to_string();
    for n in needles {
        assert!(msg.contains(n), "`{msg}` does not contain `{n}`");
    }
    assert_eq!(sim.state_hash(), before, "{msg}");
    assert!(sim.take_events().is_empty(), "{msg}");
}

/// Shoots the target down with the lethal gun: the `down` event of the tick it fell in, and
/// every event before it.
fn shoot_down(sim: &mut Sim, f: &Field, log: &mut Vec<Event>) -> Event {
    fire(sim, f.gun, 0.0);
    run(sim, 1, log);
    let downs = of_kind(log, "down");
    assert_eq!(downs.len(), 1, "{log:?}");
    assert_eq!(health_of(sim, f.target), 0.0);
    downs[0].clone()
}

/// Adds a gun of `launcher` on the line of the target's chest where it lies once it is down (on
/// its left side: 1.3 m west of its feet, 0.3 m up) to the running world.
fn add_low_gun(sim: &mut Sim, launcher: Launcher) -> EntityId {
    let mut world = sim.world().clone();
    let gun = add_gun(&mut world, [-1.3, 0.0, 0.0], launcher, 0.3);
    sim.replace_world(world).unwrap();
    assert!(sim.take_events().is_empty());
    gun
}

/// The events of `log` from the tick `from` on.
fn from_tick(log: &[Event], from: u64) -> Vec<&Event> {
    log.iter().filter(|e| e.tick >= from).collect()
}

#[test]
fn without_the_block_a_character_at_zero_is_dead_at_once_and_nothing_brings_it_back() {
    let (w, f) = field(
        health(100.0, None),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    let down = shoot_down(&mut sim, &f, &mut log);
    assert_eq!(down.tick, 1);
    assert!(sim.world().entity(f.target).unwrap().is_down());
    assert!(sim.is_dead(f.target));
    assert!(sim.downed(f.target).is_none(), "no clock: it died at once");
    // Nothing brings it back: not a revive, not a heal, not a dressing.
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Reviver"),
        &[
            "down (its health is 0) and dead",
            "died at once",
            "brings it back",
        ],
    );
    let (w, f) = field(
        health(100.0, None),
        WITHIN_REACH_M,
        &[("Kit", medkit(10.0, 10.0, 100.0)), ("Dressing", dressing())],
        true,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, f.wound_gun, 0.0);
    run(&mut sim, 1, &mut log);
    shoot_down(&mut sim, &f, &mut log);
    assert!(
        sim.bleeding(f.target).is_none(),
        "its bleeding went, as before"
    );
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Kit"),
        &["which is down (its health is 0): nothing can be applied to it any more"],
    );
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Dressing"),
        &["down (its health is 0): nothing can be applied to it any more"],
    );
    // A block that is off is as no block.
    let off = Incapacitation {
        enabled: false,
        bleed_out_s: 10.0,
        revive_health: 0.3,
        die_above_damage: None,
    };
    let (w, f) = field(health(100.0, Some(off)), WITHIN_REACH_M, &[], false);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    assert!(sim.is_dead(f.target));
    assert!(sim.downed(f.target).is_none());
}

#[test]
fn a_character_shot_to_zero_is_down_and_alive_and_dies_when_its_clock_runs_out_to_the_tick() {
    // Ten seconds: down in the tick of the hit, dead at the start of the tick 600 on.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    let down = shoot_down(&mut sim, &f, &mut log);
    assert_eq!(down.tick, 1);
    assert_eq!(
        down.kind,
        EventKind::Down {
            who: f.gun,
            target: f.target,
            zone: None,
            delayed: false,
            cause: None,
        }
    );
    assert!(sim.world().entity(f.target).unwrap().is_down());
    assert!(!sim.is_dead(f.target), "down, not dead");
    let downed = sim.downed(f.target).unwrap();
    assert_eq!(downed.since_tick, 1);
    assert_eq!(downed.who, f.gun);
    assert_eq!(downed.zone, None);
    assert_eq!(downed.dies_at_tick, Some(1 + clock_ticks(10.0)));
    assert_eq!(downed.death, None);
    assert_eq!(downed.dies_in_s(sim.tick()), Some(10.0));
    // It lies where it fell: no input moves it.
    let before = sim.world().entity(f.target).unwrap().position;
    sim.set_input(
        f.target,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 599, &mut log);
    assert_eq!(sim.tick(), 600);
    assert_eq!(sim.world().entity(f.target).unwrap().position, before);
    assert!(of_kind(&log, "died").is_empty(), "{log:?}");
    assert_eq!(
        sim.downed(f.target).unwrap().dies_in_s(600),
        Some(1.0 / f64::from(TICK_HZ))
    );
    // The clock runs out at the start of tick 601: it died, of the clock.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 601);
    let died = of_kind(&log, "died")[0].clone();
    assert_eq!(of_kind(&log, "died").len(), 1, "{log:?}");
    assert_eq!(
        died.kind,
        EventKind::Died {
            who: f.gun,
            target: f.target,
            zone: None,
            cause: DeathCause::Clock,
        }
    );
    assert_eq!(died.tick, 601);
    assert!(sim.is_dead(f.target));
    let downed = sim.downed(f.target).unwrap();
    assert_eq!(downed.death, Some((601, DeathCause::Clock)));
    assert_eq!(downed.dies_in_s(601), None);
    assert_eq!(downed.since_tick, 1);
    // The dead stays dead: nothing past it, and no second `died`.
    run(&mut sim, 600, &mut log);
    assert_eq!(of_kind(&log, "died").len(), 1);
    // What the JSON says.
    assert_eq!(
        serde_json::to_value(died).unwrap(),
        json!({"tick": 601, "event": "died", "who": f.gun, "target": f.target, "cause": "clock"})
    );
}

#[test]
fn a_revive_within_reach_stands_the_character_up_with_the_share_of_its_block() {
    // Down in tick 1 (dead in 601); the revive is asked for in tick 1, done in 6 s: up in
    // tick 361 with 30 of 100 health.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    log.extend(sim.take_events());
    assert_eq!(names(&log), ["hit", "down", "treating"], "{log:?}");
    let treating = sim.treating(f.target).unwrap();
    assert_eq!(
        treating,
        Treating {
            treater: f.medic,
            target: f.target,
            kind: TreatKind::Revive,
            zone: String::new(),
            started_tick: 1,
            out_at_tick: 1,
            done_at_tick: 361,
            remove: false,
        }
    );
    assert_eq!(sim.applying(f.medic), Some(treating));
    // Halfway nothing has changed: the health is 0, the clock runs on.
    run(&mut sim, 180, &mut log);
    assert_eq!(sim.treating(f.target).unwrap().progress(sim.tick()), 0.5);
    assert_eq!(health_of(&sim, f.target), 0.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(601));
    run(&mut sim, 179, &mut log);
    assert_eq!(sim.tick(), 360);
    assert!(of_kind(&log, "revived").is_empty());
    // Done at the start of tick 361: `treated`, then `revived`.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 361);
    let told = from_tick(&log, 361);
    assert_eq!(
        names(&told.iter().map(|e| (*e).clone()).collect::<Vec<_>>()),
        ["treated", "revived"],
        "{told:?}"
    );
    assert_eq!(
        told[0].kind,
        EventKind::Treated {
            who: f.medic,
            target: f.target,
            zone: String::new(),
            kind: TreatKind::Revive,
            down_at_tick: None,
            remove: false,
        }
    );
    assert_eq!(
        told[1].kind,
        EventKind::Revived {
            who: f.medic,
            target: f.target,
            health: 30.0,
        }
    );
    assert_eq!(
        serde_json::to_value(told[1]).unwrap(),
        json!({"tick": 361, "event": "revived", "who": f.medic, "target": f.target, "health": 30.0})
    );
    assert_eq!(health_of(&sim, f.target), 30.0);
    assert!(!sim.world().entity(f.target).unwrap().is_down());
    assert!(!sim.is_dead(f.target));
    assert!(sim.downed(f.target).is_none());
    assert!(sim.treating(f.target).is_none());
    assert!(carried(&sim, f.medic).is_empty(), "the unit is used up");
    // Up again: it takes input, and the clock is gone (it lives past 601).
    let before = sim.world().entity(f.target).unwrap().position;
    sim.set_input(
        f.target,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 300, &mut log);
    assert_ne!(sim.world().entity(f.target).unwrap().position, before);
    assert!(of_kind(&log, "died").is_empty(), "{log:?}");
    assert_eq!(health_of(&sim, f.target), 30.0);
    // The item's own share stands over the block's.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(1.0, Some(0.6)))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    run(&mut sim, 61, &mut log);
    assert_eq!(health_of(&sim, f.target), 60.0);
    assert_eq!(
        of_kind(&log, "revived")[0].kind,
        EventKind::Revived {
            who: f.medic,
            target: f.target,
            health: 60.0,
        }
    );
}

#[test]
fn an_interrupted_revive_loses_its_progress_and_starts_over() {
    // Down in tick 1 (dead in 601); asked for in tick 1, done in 361. The medic walks off in
    // tick 182: interrupted, nothing applied, the item kept. Asked for again in tick 183, done
    // in 543: up in 543, before the clock.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    run(&mut sim, 180, &mut log);
    assert_eq!(sim.tick(), 181);
    assert_eq!(sim.treating(f.target).unwrap().progress(181), 0.5);
    sim.set_input(
        f.medic,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 182);
    let interrupted = of_kind(&log, "treatment_interrupted");
    assert_eq!(interrupted.len(), 1, "{log:?}");
    assert_eq!(
        interrupted[0].kind,
        EventKind::TreatmentInterrupted {
            who: f.medic,
            target: f.target,
            zone: String::new(),
            kind: TreatKind::Revive,
            remove: false,
            reason: gamecraft_sim::InterruptReason::Moved,
        }
    );
    assert!(sim.treating(f.target).is_none());
    assert_eq!(health_of(&sim, f.target), 0.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(601));
    assert_eq!(
        carried(&sim, f.medic),
        ["Reviver"],
        "the item is not used up"
    );
    // The medic comes back and stands still: the next revive starts from the beginning.
    sim.set_input(f.medic, Input::default()).unwrap();
    run(&mut sim, 1, &mut log);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    log.extend(sim.take_events());
    let treating = sim.treating(f.target).unwrap();
    assert_eq!(treating.started_tick, 183);
    assert_eq!(treating.done_at_tick, 543);
    assert_eq!(treating.progress(183), 0.0);
    run(&mut sim, 360, &mut log);
    assert_eq!(sim.tick(), 543);
    assert_eq!(health_of(&sim, f.target), 30.0, "{log:?}");
    assert_eq!(of_kind(&log, "revived").len(), 1);
    assert!(of_kind(&log, "died").is_empty());
}

#[test]
fn a_revive_out_of_reach_is_refused_naming_the_reach_and_the_medic_is_back_in_reach() {
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        OUT_OF_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Reviver"),
        &["3.50 m from the eye", "reaches 2 m", "come within reach"],
    );
    // Within reach again: it goes.
    let mut near = sim.world().clone();
    near.entity_mut(f.medic).unwrap().position = [WITHIN_REACH_M, 0.0, -10.0];
    sim.replace_world(near).unwrap();
    assert!(sim.take_events().is_empty());
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    run(&mut sim, 361, &mut log);
    assert_eq!(health_of(&sim, f.target), 30.0, "{log:?}");
}

#[test]
fn a_revive_on_a_character_that_is_up_is_refused_and_a_zone_with_it_too() {
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Reviver"),
        &[
            "which is not down (its health is 100)",
            "a revive brings back",
            "a heal restores",
        ],
    );
    // Down and alive: a zone with a revive is refused, and so is self-aid (a character that
    // is down treats nobody), as any treat by a downed character is.
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, Some("head"), "Reviver"),
        &["`treat.zone` is \"head\"", "a revive is for the whole body"],
    );
    refused(
        &mut sim,
        f.target,
        Treat::with_item(f.target, None, "Reviver"),
        &["`entity` names", "which is down", "applies no treatment"],
    );
}

#[test]
fn a_hit_on_a_character_down_and_alive_finishes_it_only_above_its_threshold() {
    // Above 100: the light round (51) does nothing, the lethal one (170) finishes it.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, Some(100.0)))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    let light_gun = add_low_gun(&mut sim, light());
    fire(&mut sim, light_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "hit").len(), 2, "{log:?}");
    assert!(!sim.is_dead(f.target), "51 is not above 100");
    assert_eq!(health_of(&sim, f.target), 0.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(601));
    // A lethal round: 170 is above 100.
    let lethal_gun = add_low_gun(&mut sim, lethal());
    run(&mut sim, 5, &mut log);
    fire(&mut sim, lethal_gun, 0.0);
    run(&mut sim, 1, &mut log);
    let died = of_kind(&log, "died");
    assert_eq!(died.len(), 1, "{log:?}");
    assert_eq!(
        died[0].kind,
        EventKind::Died {
            who: lethal_gun,
            target: f.target,
            zone: None,
            cause: DeathCause::Damage,
        }
    );
    assert_eq!(died[0].tick, 8);
    assert!(sim.is_dead(f.target));
    assert_eq!(
        sim.downed(f.target).unwrap().death,
        Some((8, DeathCause::Damage))
    );
    assert_eq!(
        serde_json::to_value(died[0]).unwrap(),
        json!({"tick": 8, "event": "died", "who": lethal_gun, "target": f.target, "cause": "damage"})
    );
    assert_eq!(of_kind(&log, "down").len(), 1, "it does not go down twice");
    // Left out, the threshold is 0: any hit that hurts finishes it, and the light round does.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    let light_gun = add_low_gun(&mut sim, light());
    fire(&mut sim, light_gun, 0.0);
    run(&mut sim, 1, &mut log);
    let died = of_kind(&log, "died");
    assert_eq!(died.len(), 1, "{log:?}");
    assert_eq!(died[0].tick, 2);
    assert_eq!(
        died[0].kind,
        EventKind::Died {
            who: light_gun,
            target: f.target,
            zone: None,
            cause: DeathCause::Damage,
        }
    );
    // A revived one is refused on it, naming when and why.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    run(&mut sim, 600, &mut log);
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Reviver"),
        &["died in tick 601: its clock ran out"],
    );
}

/// The range with a thigh that bleeds 200 mL/min and the block on: the wound opens in tick 1,
/// the lethal round downs the body in tick 2 (its bleeding is kept: it goes on bleeding),
/// dead in tick 602 without help.
fn bleeding_and_down(bleed_out_s: f64, kit: &[(&str, Treatment)]) -> (World, Field) {
    field(
        health(100.0, Some(block(bleed_out_s, 0.3, None))),
        WITHIN_REACH_M,
        kit,
        true,
    )
}

fn open_and_shoot_down(sim: &mut Sim, f: &Field, log: &mut Vec<Event>) -> u64 {
    fire(sim, f.wound_gun, 0.0);
    run(sim, 1, log);
    assert_eq!(names(log), ["hit", "bleeding"], "{log:?}");
    // The lethal round is on the body's axis, a metre up: it stops in the abdomen, and that
    // is the zone the `down` names and the record keeps.
    let down = shoot_down(sim, f, log);
    assert_eq!(down.tick, 2);
    assert_eq!(
        down.kind,
        EventKind::Down {
            who: f.gun,
            target: f.target,
            zone: Some("abdomen".into()),
            delayed: false,
            cause: None,
        }
    );
    let downed = sim.downed(f.target).unwrap();
    assert_eq!((downed.since_tick, downed.dies_at_tick), (2, Some(602)));
    assert_eq!(downed.zone.as_deref(), Some("abdomen"));
    assert!(
        sim.pending_down(f.target).is_none(),
        "no clock of a wound: it is down"
    );
    down.tick
}

#[test]
fn a_character_down_and_alive_goes_on_bleeding_so_it_can_be_dressed() {
    let (w, f) = bleeding_and_down(10.0, &[("Dressing", dressing())]);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    open_and_shoot_down(&mut sim, &f, &mut log);
    assert_eq!(
        sim.bleeding(f.target).map(|b| (b.lost_ml, b.ml_per_min)),
        Some((0.111, 200.0)),
        "its bleeding is kept, at the rate of the thigh"
    );
    // A minute on: the loss grew (61 ticks of 200 mL/min), the health did not.
    run(&mut sim, 60, &mut log);
    assert_eq!(sim.tick(), 62);
    let lost = sim.bleeding(f.target).unwrap().lost_ml;
    assert!((lost - 62.0 * 200.0 / 3600.0).abs() < 0.002, "{lost}");
    assert_eq!(health_of(&sim, f.target), 0.0);
    // A dressing goes on the thigh as on a standing body, and buys the clock again.
    sim.treat(
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 240, &mut log);
    assert_eq!(sim.tick(), 302);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{log:?}");
    assert!(matches!(
        treated[0].kind,
        EventKind::Treated {
            kind: TreatKind::Dressing,
            down_at_tick: None,
            ..
        }
    ));
    assert_eq!(sim.bleeding(f.target).unwrap().ml_per_min, 20.0);
    // Nine tenths stopped: something still bleeds, so the clock was not stopped but bought
    // again: 302 + 600.
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(902));
    run(&mut sim, 599, &mut log);
    assert!(of_kind(&log, "died").is_empty());
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "died")[0].tick, 902);
}

#[test]
fn a_tourniquet_stabilises_a_character_down_and_alive_and_taking_it_off_starts_the_clock_again() {
    let (w, f) = bleeding_and_down(10.0, &[]);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    open_and_shoot_down(&mut sim, &f, &mut log);
    // On at once (done at the start of tick 3): nothing bleeds, the clock stops.
    sim.treat(f.medic, Treat::tourniquet(f.target, "leg_right", 0.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{log:?}");
    assert_eq!(sim.bleeding(f.target).unwrap().ml_per_min, 0.0);
    let downed = sim.downed(f.target).unwrap();
    assert_eq!(downed.dies_at_tick, None, "stabilised");
    assert_eq!(downed.dies_in_s(sim.tick()), None);
    // Long past its clock: it lives, down, as long as nothing bleeds.
    run(&mut sim, 1997, &mut log);
    assert_eq!(sim.tick(), 2000);
    assert!(of_kind(&log, "died").is_empty(), "{log:?}");
    assert!(!sim.is_dead(f.target));
    // Off again in 5 s: done at the start of tick 2300, the thigh bleeds its 200 mL/min
    // again, and the clock runs from there.
    sim.treat(f.medic, Treat::tourniquet_off(f.target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 300, &mut log);
    assert_eq!(sim.tick(), 2300);
    assert_eq!(sim.bleeding(f.target).unwrap().ml_per_min, 200.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(2900));
    run(&mut sim, 599, &mut log);
    assert!(of_kind(&log, "died").is_empty());
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "died")[0].tick, 2900);
    // A dressing on a tourniqueted zone of a stabilised character changes nothing.
    let (w, f) = bleeding_and_down(
        10.0,
        &[
            ("Dressing", dressing()),
            ("Tourniquet", tourniquet_item(2.0)),
        ],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    open_and_shoot_down(&mut sim, &f, &mut log);
    sim.treat(
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Tourniquet"),
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, None);
    sim.treat(
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    run(&mut sim, 240, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 2, "{log:?}");
    assert_eq!(sim.bleeding(f.target).unwrap().ml_per_min, 0.0);
    assert_eq!(
        sim.downed(f.target).unwrap().dies_at_tick,
        None,
        "still stabilised"
    );
}

#[test]
fn a_heal_on_a_character_down_and_alive_gives_blood_not_health_and_buys_the_clock_again() {
    // Down in tick 2 (dead in 602), the thigh bleeding. A medkit of 4 s gives the blood it
    // lost back in one tick and, the health being left at 0, has nothing more to give: done
    // at tick 3, `treated`; the clock is bought again from there: dead in 603.
    let (w, f) = bleeding_and_down(10.0, &[("Kit", medkit(4.0, 10.0, 100.0))]);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    open_and_shoot_down(&mut sim, &f, &mut log);
    assert_eq!(sim.bleeding(f.target).unwrap().lost_ml, 0.111);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Kit"))
        .unwrap();
    log.extend(sim.take_events());
    assert!(matches!(
        of_kind(&log, "treating")[0].kind,
        EventKind::Treating {
            kind: TreatKind::Heal,
            done_at_tick: 242,
            ..
        }
    ));
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 3);
    let told = from_tick(&log, 3);
    assert_eq!(
        names(&told.iter().map(|e| (*e).clone()).collect::<Vec<_>>()),
        ["treated"]
    );
    assert_eq!(
        health_of(&sim, f.target),
        0.0,
        "a heal does not stand it up"
    );
    assert_eq!(
        sim.bleeding(f.target).unwrap().lost_ml,
        0.055,
        "what the thigh lost in that tick: the rest is given back"
    );
    assert!(sim.treating(f.target).is_none());
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(603));
    assert!(carried(&sim, f.medic).is_empty());
    run(&mut sim, 599, &mut log);
    assert_eq!(sim.tick(), 602);
    assert!(of_kind(&log, "died").is_empty(), "past its first clock");
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "died")[0].tick, 603);
    // With nothing to give at all (the blood is full and nothing bleeds) it is done at the
    // next tick just the same: `treated`, no health, the clock bought again, the unit used up.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Kit", medkit(20.0, 10.0, 100.0))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    sim.treat(f.medic, Treat::with_item(f.target, None, "Kit"))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 2);
    let told = from_tick(&log, 2);
    assert_eq!(
        names(&told.iter().map(|e| (*e).clone()).collect::<Vec<_>>()),
        ["treated"]
    );
    assert_eq!(health_of(&sim, f.target), 0.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, Some(602));
    assert!(carried(&sim, f.medic).is_empty());
    run(&mut sim, 600, &mut log);
    assert_eq!(sim.tick(), 602);
    assert_eq!(of_kind(&log, "died").len(), 1, "{log:?}");
}
#[test]
fn a_revived_character_that_lost_more_blood_than_its_share_goes_down_again_at_the_next_tick() {
    // The thigh bleeds from tick 1: down by bleeding in tick 31501 (dead in 32101 with the
    // block on). A revive asked for in 31501 is done in 31861: up with 30 health, and down
    // again in 31862, by its bleeding (it lost 1750 mL, its share): a new clock from there.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        true,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, f.wound_gun, 0.0);
    run(&mut sim, 31_500, &mut log);
    assert_eq!(sim.tick(), 31_500);
    assert!(!sim.world().entity(f.target).unwrap().is_down());
    run(&mut sim, 1, &mut log);
    let down = of_kind(&log, "down");
    assert_eq!(down.len(), 1, "{log:?}");
    assert_eq!(down[0].tick, 31_501);
    assert!(matches!(
        down[0].kind,
        EventKind::Down {
            delayed: true,
            cause: Some(gamecraft_sim::Cause::Bleed),
            ..
        }
    ));
    let downed = sim.downed(f.target).unwrap();
    assert_eq!(
        (downed.since_tick, downed.dies_at_tick),
        (31_501, Some(32_101))
    );
    assert_eq!(downed.zone.as_deref(), Some("leg_right"));
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 360, &mut log);
    assert_eq!(sim.tick(), 31_861);
    assert_eq!(health_of(&sim, f.target), 30.0, "{log:?}");
    assert_eq!(of_kind(&log, "revived").len(), 1, "{log:?}");
    assert_eq!(sim.pending_down(f.target).map(|p| p.at_tick), Some(31_862));
    // The next tick: down again, alive, on a clock of its own.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 31_862);
    let again = from_tick(&log, 31_862);
    assert_eq!(
        names(&again.iter().map(|e| (*e).clone()).collect::<Vec<_>>()),
        ["down"]
    );
    assert_eq!(health_of(&sim, f.target), 0.0);
    let downed = sim.downed(f.target).unwrap();
    assert_eq!(
        (downed.since_tick, downed.dies_at_tick),
        (31_862, Some(32_462))
    );
    assert!(of_kind(&log, "died").is_empty());
}

#[test]
fn a_treatment_is_dropped_as_dead_when_the_treated_character_dies_and_not_when_it_goes_down() {
    // Down in tick 2 (dead in 602) with a tourniquet of 20 s under way (asked for in 2, done
    // in 1202): dropped in 602, after the `died`, nothing applied (the thigh bled to the
    // end), the item kept.
    let (w, f) = bleeding_and_down(
        10.0,
        &[
            ("Tourniquet", tourniquet_item(20.0)),
            ("Reviver", reviver(6.0, None)),
        ],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    open_and_shoot_down(&mut sim, &f, &mut log);
    sim.treat(
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Tourniquet"),
    )
    .unwrap();
    log.extend(sim.take_events());
    assert_eq!(
        sim.bleeding(f.target).unwrap().ml_per_min,
        200.0,
        "a tourniquet stops nothing before it is done"
    );
    run(&mut sim, 600, &mut log);
    assert_eq!(sim.tick(), 602);
    let told: Vec<&str> = from_tick(&log, 602).iter().map(|e| e.kind.name()).collect();
    assert_eq!(told, ["died", "treatment_dropped"], "{log:?}");
    let dropped = of_kind(&log, "treatment_dropped")[0];
    assert_eq!(
        dropped.kind,
        EventKind::TreatmentDropped {
            who: f.medic,
            target: f.target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            reason: DropReason::Dead,
        }
    );
    assert_eq!(
        serde_json::to_value(dropped).unwrap()["reason"],
        json!("dead")
    );
    assert!(sim.treating(f.target).is_none());
    assert_eq!(carried(&sim, f.medic), ["Tourniquet", "Reviver"]);
    assert!(sim.bleeding(f.target).is_none(), "the dead bleeds no more");
    refused(
        &mut sim,
        f.medic,
        Treat::with_item(f.target, None, "Reviver"),
        &["died in tick 602: its clock ran out"],
    );
    // A target that goes down while a treatment runs on it keeps it: a body under a
    // tourniquet of 5 s asked for in tick 1 and shot down in tick 2 is still treated, done at
    // the start of tick 301: `treated`, the thigh stopped, and down and alive it is stabilised.
    let (w, f) = bleeding_and_down(10.0, &[("Tourniquet", tourniquet_item(5.0))]);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, f.wound_gun, 0.0);
    run(&mut sim, 1, &mut log);
    sim.treat(
        f.medic,
        Treat::with_item(f.target, Some("leg_right"), "Tourniquet"),
    )
    .unwrap();
    log.extend(sim.take_events());
    let down = shoot_down(&mut sim, &f, &mut log);
    assert_eq!(down.tick, 2);
    assert_eq!(sim.treating(f.target).unwrap().done_at_tick, 301);
    run(&mut sim, 299, &mut log);
    assert_eq!(sim.tick(), 301);
    assert!(of_kind(&log, "treatment_dropped").is_empty(), "{log:?}");
    assert_eq!(of_kind(&log, "treated").len(), 1, "{log:?}");
    assert_eq!(of_kind(&log, "treated")[0].tick, 301);
    assert_eq!(sim.bleeding(f.target).unwrap().ml_per_min, 0.0);
    assert_eq!(sim.downed(f.target).unwrap().dies_at_tick, None);
    run(&mut sim, 600, &mut log);
    assert!(of_kind(&log, "died").is_empty(), "{log:?}");
}

#[test]
fn a_command_that_takes_or_gives_the_health_starts_or_ends_the_clock_without_an_event() {
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    assert!(sim.downed(f.target).is_none());
    run(&mut sim, 10, &mut Vec::new());
    // A command takes its health: down and alive from here, no `down` event.
    let mut hurt = sim.world().clone();
    hurt.entity_mut(f.target)
        .unwrap()
        .set_component(Component::Health(health(0.0, Some(block(10.0, 0.3, None)))));
    sim.replace_world(hurt).unwrap();
    let downed = sim.downed(f.target).unwrap();
    assert_eq!((downed.since_tick, downed.dies_at_tick), (10, Some(610)));
    assert_eq!(downed.who, f.target);
    assert!(sim.take_events().is_empty());
    assert!(!sim.is_dead(f.target));
    // It dies of that clock too.
    run(&mut sim, 600, &mut Vec::new());
    assert!(sim.is_dead(f.target));
    assert_eq!(
        sim.downed(f.target).unwrap().death,
        Some((610, DeathCause::Clock))
    );
    // A command gives a downed one its health: up again, the record goes, no event.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    let mut raised = sim.world().clone();
    raised
        .entity_mut(f.target)
        .unwrap()
        .set_component(Component::Health(health(
            50.0,
            Some(block(10.0, 0.3, None)),
        )));
    sim.replace_world(raised).unwrap();
    assert!(sim.downed(f.target).is_none());
    assert!(!sim.is_dead(f.target));
    assert!(sim.take_events().is_empty());
    // Up with 50 of its health: it lives past the tick its first clock named.
    run(&mut sim, 600, &mut log);
    assert_eq!(sim.tick(), 601);
    assert!(!sim.is_dead(f.target));
    assert!(of_kind(&log, "died").is_empty(), "{log:?}");
    // Down again by a round, left to die of its clock, and then raised by a command: the dead
    // too is up again, the document's word is followed.
    log.clear();
    shoot_down(&mut sim, &f, &mut log);
    let downed = sim.downed(f.target).unwrap();
    // (asked for in 601, the round lands in 602)
    assert_eq!((downed.since_tick, downed.dies_at_tick), (602, Some(1202)));
    run(&mut sim, 600, &mut log);
    assert!(sim.is_dead(f.target), "{}", sim.tick());
    let mut raised = sim.world().clone();
    raised
        .entity_mut(f.target)
        .unwrap()
        .set_component(Component::Health(health(
            50.0,
            Some(block(10.0, 0.3, None)),
        )));
    sim.replace_world(raised).unwrap();
    assert!(sim.downed(f.target).is_none());
    assert_eq!(health_of(&sim, f.target), 50.0);
    // A world that begins with a character at 0 and the block on starts its clock at once.
    let (w, f) = field(
        health(0.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let sim = Sim::new(w).unwrap();
    let downed = sim.downed(f.target).unwrap();
    assert_eq!((downed.since_tick, downed.dies_at_tick), (0, Some(600)));
}

#[test]
fn with_the_block_off_or_unused_no_hash_moves() {
    // (The document is part of the state hash, so a world with a block, on or off, is not
    // the same world as one without: what does not move is every world without one, which
    // `cargo xtask wasm-hash` pins. Here: a block that is off plays as no block, event for
    // event, through a shot that downs and the ticks after; and the same inputs give the same
    // hashes and events with the block on.)
    let play = |target: Health| {
        let (w, f) = field(target, WITHIN_REACH_M, &[], false);
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, f.gun, 0.0);
        run(&mut sim, 120, &mut log);
        assert!(sim.is_dead(f.target));
        log.iter()
            .map(|e| serde_json::to_value(e).unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let none = play(health(100.0, None));
    let off = Incapacitation {
        enabled: false,
        bleed_out_s: 10.0,
        revive_health: 0.3,
        die_above_damage: Some(50.0),
    };
    assert_eq!(play(health(100.0, Some(off))), none);
    // And on, with somebody down: the hash moves, and the same inputs give the same hashes
    // and events.
    let story = || {
        let (w, f) = bleeding_and_down(
            10.0,
            &[
                ("Kit", medkit(4.0, 10.0, 100.0)),
                ("Reviver", reviver(6.0, None)),
            ],
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        let mut hashes = Vec::new();
        open_and_shoot_down(&mut sim, &f, &mut log);
        sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
            .unwrap();
        run(&mut sim, 361, &mut log);
        hashes.push(sim.state_hash());
        sim.treat(f.medic, Treat::with_item(f.target, None, "Kit"))
            .unwrap();
        run(&mut sim, 120, &mut log);
        hashes.push(sim.state_hash());
        run(&mut sim, 120, &mut log);
        hashes.push(sim.state_hash());
        (
            hashes,
            log.iter()
                .map(|e| serde_json::to_value(e).unwrap().to_string())
                .collect::<Vec<_>>(),
            log,
        )
    };

    let (hashes, events, log) = story();
    let (again, events_again, _) = story();
    assert_eq!(hashes, again);
    assert_eq!(events, events_again);
    assert_ne!(hashes[0], hashes[1]);
    assert_eq!(of_kind(&log, "revived").len(), 1, "{log:?}");
    assert_eq!(of_kind(&log, "died").len(), 0, "{log:?}");
}

#[test]
fn the_tick_a_character_came_back_up_in_is_kept_half_a_minute_for_a_picture() {
    // Down in tick 1, revived in tick 361: the tick it came up in is said from there, for
    // half a minute, then it goes. For a picture that blends its getting up from it
    // (`docs/design/animation.md`, *Down and alive, and getting up*); the hash is
    // `incapacity`'s own test's, which may look inside.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[("Reviver", reviver(6.0, None))],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    assert_eq!(sim.up_since_tick(f.target), None);
    assert_eq!(sim.up_since_tick(f.medic), None);
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    assert_eq!(
        sim.up_since_tick(f.target),
        None,
        "down, it has not come up"
    );
    sim.treat(f.medic, Treat::with_item(f.target, None, "Reviver"))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 359, &mut log);
    assert_eq!(sim.tick(), 360);
    assert_eq!(sim.up_since_tick(f.target), None);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 361);
    assert_eq!(of_kind(&log, "revived").len(), 1, "{log:?}");
    assert_eq!(sim.up_since_tick(f.target), Some(361));
    assert_eq!(sim.up_since_tick(f.medic), None);
    // Kept half a minute: still there 1800 ticks after it came up, gone the tick after.
    run(&mut sim, 1800, &mut log);
    assert_eq!(sim.tick(), 2161);
    assert_eq!(sim.up_since_tick(f.target), Some(361));
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 2162);
    assert_eq!(sim.up_since_tick(f.target), None);

    // A command that gives a character down and alive its health again: up from that tick,
    // with no event.
    let (w, f) = field(
        health(100.0, Some(block(10.0, 0.3, None))),
        WITHIN_REACH_M,
        &[],
        false,
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    shoot_down(&mut sim, &f, &mut log);
    run(&mut sim, 9, &mut log);
    let mut raised = sim.world().clone();
    raised
        .entity_mut(f.target)
        .unwrap()
        .set_component(Component::Health(health(
            50.0,
            Some(block(10.0, 0.3, None)),
        )));
    sim.replace_world(raised).unwrap();
    assert_eq!(sim.up_since_tick(f.target), Some(10));
    assert!(sim.take_events().is_empty());
    // Down again by a round: it is no longer one that came back up. Left to die of its
    // clock and raised by a command: the dead did not get up from lying alive, and keeps no
    // tick.
    log.clear();
    shoot_down(&mut sim, &f, &mut log);
    assert_eq!(sim.up_since_tick(f.target), None);
    run(&mut sim, 600, &mut log);
    assert!(sim.is_dead(f.target), "{}", sim.tick());
    let mut raised = sim.world().clone();
    raised
        .entity_mut(f.target)
        .unwrap()
        .set_component(Component::Health(health(
            50.0,
            Some(block(10.0, 0.3, None)),
        )));
    sim.replace_world(raised).unwrap();
    assert_eq!(health_of(&sim, f.target), 50.0);
    assert_eq!(
        sim.up_since_tick(f.target),
        None,
        "the dead raised by a command did not get up from lying alive"
    );
    // One that never went down keeps no tick.
    assert_eq!(sim.up_since_tick(f.medic), None);
}
