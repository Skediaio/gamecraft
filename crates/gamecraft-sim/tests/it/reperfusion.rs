//! Reperfusion (`docs/design/ballistics.md`, *Reperfusion*): what it costs the body when the
//! blood comes back to a limb that was long without it. The `reperfusion` block of a limb's
//! zone's `ischaemia` says how long the limb is without blood before a release costs the body
//! anything (`above_s`), from when it costs all it can (`worst_at_s`), and the share of the
//! body's `max` health it takes then (`takes`). While a tourniquet starves the limb the
//! simulation counts, per limb, the whole ticks since the blood last came back to it (the
//! limb's own count, which the ischaemia's line goes by, adds up over the tourniquets and is
//! kept); when the last tourniquet that starves the limb comes off, the body loses a closed
//! form of that load, at once. Without the block nothing changes. The same inputs give the
//! same events and hashes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, Sim, Treat};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZone, HitZones, Incapacitation,
    Ischaemia, Limb, Reperfusion, World,
};
use serde_json::{Value, json};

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

/// Someone at `position`, facing north, with `zones` beside the defaults and `health` health.
fn someone(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    zones: Vec<HitZone>,
    health: Health,
) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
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

/// The default zone `name` with `change` applied to it.
fn default_zone(name: &str, change: impl FnOnce(&mut HitZone)) -> HitZone {
    let mut zone = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == name)
        .unwrap();
    change(&mut zone);
    zone
}

/// An `ischaemia` block of `suffers_s` and `lost_s` whose release costs the body nothing up to
/// `above_s`, a straight line to `takes` of the `max` health at `worst_s`, and no more.
fn block(suffers_s: f64, lost_s: f64, above_s: f64, worst_s: f64, takes: f64) -> Ischaemia {
    Ischaemia {
        suffers_after_s: suffers_s,
        lost_after_s: lost_s,
        reperfusion: Some(Reperfusion {
            above_s,
            worst_at_s: worst_s,
            takes,
        }),
    }
}

/// The block of most tests: the limb suffers after an hour and is lost after two (so no limb
/// suffers here); a release costs nothing for 60 s (3600 ticks), then a line to half the
/// health at 120 s (7200 ticks), and no more.
fn thigh() -> HitZone {
    default_zone("leg_right", |z| {
        z.ischaemia = Some(block(3600.0, 7200.0, 60.0, 120.0, 0.5));
    })
}

/// What a release costs after `ticks` without blood, of a body of `max` health, by [`thigh`]'s
/// block: 0 to 3600, then `0.5 * max * (ticks - 3600) / 3600`, at most half.
fn line(ticks: u64, max: f64) -> f64 {
    if ticks <= 3_600 {
        0.0
    } else {
        0.5 * max * (ticks - 3_600).min(3_600) as f64 / 3_600.0
    }
}

/// Health of 100 with `current` now.
fn health_of(current: f64) -> Health {
    Health {
        current,
        ..Health::default()
    }
}

/// Health of 100 with 30 left that leaves a character at 0 down and alive for an hour,
/// finished by a hit above `die_above` (any hit that hurts when left out).
fn down_and_alive(die_above: Option<f64>) -> Health {
    Health {
        current: 30.0,
        incapacitation: Some(Incapacitation {
            enabled: true,
            bleed_out_s: 3600.0,
            revive_health: 0.5,
            die_above_damage: die_above,
        }),
        ..Health::default()
    }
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

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The event as JSON.
fn json_of(event: &Event) -> Value {
    serde_json::to_value(event).unwrap()
}

/// The character `id`'s health now.
fn current(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// What `target`'s right leg remembers: the limb's own count and the body's load for it.
fn counts(sim: &Sim, target: EntityId) -> (u64, u64) {
    let limbs = sim.body(target).unwrap().limbs;
    (
        limbs.without_blood_ticks(Limb::LegRight),
        limbs.load_ticks(Limb::LegRight),
    )
}

/// A tourniquet by its kind on `zone` of `target`, in no time, asked for by `target` itself.
fn tie_zone(sim: &mut Sim, target: EntityId, zone: &str) {
    sim.treat(target, Treat::tourniquet(target, zone, 0.0))
        .unwrap();
}

/// ... and taken off again.
fn untie_zone(sim: &mut Sim, target: EntityId, zone: &str) {
    sim.treat(target, Treat::tourniquet_off(target, zone, 0.0))
        .unwrap();
}

/// A body with `zones` and `health`, and the simulation started.
fn started(zones: Vec<HitZone>, health: Health) -> (Sim, EntityId) {
    let mut w = range();
    let target = someone(&mut w, "Target", [0.0, 0.0, -10.0], zones, health);
    let sim = Sim::new(w).unwrap();
    (sim, target)
}

/// ... with a medic within reach beside it.
fn with_a_medic(zones: Vec<HitZone>, health: Health) -> (Sim, EntityId, EntityId) {
    let mut w = range();
    let target = someone(&mut w, "Target", [0.0, 0.0, -10.0], zones, health);
    let medic = someone(
        &mut w,
        "Medic",
        [1.5, 0.0, -10.0],
        vec![],
        Health::default(),
    );
    let sim = Sim::new(w).unwrap();
    (sim, target, medic)
}

/// The tourniquet goes on the right thigh of `target`, the limb is `ticks` ticks without
/// blood, and the tourniquet comes off: done at the start of the tick after. Asked for by
/// `treater` (the target itself for self-aid). The tick the release falls in.
fn release_by(
    sim: &mut Sim,
    treater: EntityId,
    target: EntityId,
    ticks: u32,
    log: &mut Vec<Event>,
) -> u64 {
    sim.treat(treater, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    run(sim, ticks, log);
    sim.treat(treater, Treat::tourniquet_off(target, "leg_right", 0.0))
        .unwrap();
    run(sim, 1, log);
    sim.tick()
}

/// ... asked for by the target itself.
fn release(sim: &mut Sim, target: EntityId, ticks: u32, log: &mut Vec<Event>) -> u64 {
    release_by(sim, target, target, ticks, log)
}

#[test]
fn a_release_costs_nothing_up_to_its_time_then_a_line_to_its_worst_and_no_more() {
    // The tourniquet goes on before the first tick and is on from the start of tick 1: after
    // `ticks` ticks the limb was `ticks` ticks without blood, and the release of that tick
    // costs what the line says.
    let (mut sim, target) = started(vec![thigh()], Health::default());
    let mut log = Vec::new();
    // Exactly `above_s`: nothing, and nothing is said.
    let at = release(&mut sim, target, 3_600, &mut log);
    assert_eq!(at, 3_601);
    assert_eq!(current(&sim, target), 100.0);
    assert!(of_kind(&log, "reperfused").is_empty(), "{:?}", names(&log));
    // One tick past it: the line's first step, said: 1/7200 of the health.
    release(&mut sim, target, 3_601, &mut log);
    let said = of_kind(&log, "reperfused");
    assert_eq!(said.len(), 1, "{:?}", names(&log));
    assert_eq!(json_of(said[0])["tick"], json!(7_203));
    assert_eq!(json_of(said[0])["without_blood_s"], json!(3_601.0 / 60.0));
    assert!(
        close(
            json_of(said[0])["damage"].as_f64().unwrap(),
            line(3_601, 100.0),
            1e-15
        ),
        "{}",
        json_of(said[0])
    );
    assert!(close(
        current(&sim, target),
        100.0 - line(3_601, 100.0),
        1e-12
    ));
    // A quarter of the way to the worst: an eighth of the health.
    let at = release(&mut sim, target, 4_500, &mut log);
    assert_eq!(at, 11_704);
    let said = of_kind(&log, "reperfused");
    assert_eq!(said.len(), 2, "{:?}", names(&log));
    assert_eq!(
        json_of(said[1]),
        json!({"tick": 11_704, "event": "reperfused", "who": target, "target": target,
               "limb": "leg_right", "zone": "leg_right", "without_blood_s": 75.0,
               "damage": 12.5})
    );
    assert!(close(
        current(&sim, target),
        100.0 - line(3_601, 100.0) - 12.5,
        1e-12
    ));
    // At `worst_at_s`: half the health, and no more beyond it.
    let at = release(&mut sim, target, 7_200, &mut log);
    assert_eq!(at, 18_905);
    assert_eq!(
        json_of(of_kind(&log, "reperfused")[2])["damage"],
        json!(50.0)
    );
    assert!(close(
        current(&sim, target),
        37.5 - line(3_601, 100.0),
        1e-12
    ));
    let (mut sim, target) = started(vec![thigh()], Health::default());
    release(&mut sim, target, 10_800, &mut Vec::new());
    assert_eq!(current(&sim, target), 50.0, "no more than the worst");
    // The limb itself: sound the while, its count kept (7200 + 10800 ticks).
    assert_eq!(counts(&sim, target), (10_800, 0));
    assert_eq!(sim.body(target).unwrap().limbs.of(Limb::LegRight), 1.0);
    assert!(
        !sim.body(target)
            .unwrap()
            .limbs
            .carries_a_load(Limb::LegRight)
    );
}

#[test]
fn the_body_pays_for_the_time_since_the_blood_last_came_back_and_the_limb_keeps_its_own_count() {
    // Two minutes: half the health. Ten seconds on again: the limb's own count goes on from
    // where it was, but the body's load starts over at the release, and there is nothing to
    // pay for ten seconds.
    let (mut sim, target) = started(vec![thigh()], Health::default());
    let mut log = Vec::new();
    release(&mut sim, target, 7_200, &mut log);
    assert_eq!(current(&sim, target), 50.0);
    assert_eq!(counts(&sim, target), (7_200, 0));
    // On again: the load grows from 0, the limb's count from 7200.
    sim.treat(target, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    run(&mut sim, 600, &mut log);
    assert_eq!(counts(&sim, target), (7_800, 600));
    assert!(
        sim.body(target)
            .unwrap()
            .limbs
            .carries_a_load(Limb::LegRight)
    );
    untie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(current(&sim, target), 50.0, "nothing for ten seconds");
    assert_eq!(counts(&sim, target), (7_800, 0));
    assert_eq!(of_kind(&log, "reperfused").len(), 1, "{:?}", names(&log));
    // An hour after that: half again.
    release(&mut sim, target, 7_200, &mut log);
    assert_eq!(current(&sim, target), 0.0);
    assert_eq!(of_kind(&log, "reperfused").len(), 2);
}

#[test]
fn a_limb_another_tourniquet_still_starves_is_not_released() {
    // A thigh and a shin of the right leg, each with a block. Both tied: the block of the
    // first tied (the thigh) counts. The thigh's tourniquet comes off first: the shin still
    // starves the limb, so the blood is not back, nothing is paid and the load stays. The
    // shin's comes off a tick later: that is the release, and the shin's block says its price.
    let thigh = default_zone("leg_right", |z| {
        z.from = 0.26;
        z.ischaemia = Some(block(3600.0, 7200.0, 60.0, 120.0, 0.5));
    });
    let shin = default_zone("leg_right", |z| {
        z.name = "shin_right".to_owned();
        z.to = 0.26;
        z.ischaemia = Some(block(3600.0, 7200.0, 60.0, 120.0, 0.25));
    });
    let (mut sim, target) = started(vec![thigh, shin], Health::default());
    let mut log = Vec::new();
    tie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    tie_zone(&mut sim, target, "shin_right");
    run(&mut sim, 7_199, &mut log);
    assert_eq!(sim.tick(), 7_200);
    assert_eq!(counts(&sim, target), (7_200, 7_200));
    untie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 7_201);
    assert_eq!(
        current(&sim, target),
        100.0,
        "still without blood: no release"
    );
    assert!(of_kind(&log, "reperfused").is_empty(), "{:?}", names(&log));
    assert_eq!(counts(&sim, target), (7_201, 7_201));
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["shin_right"]);
    untie_zone(&mut sim, target, "shin_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 7_202);
    let said = of_kind(&log, "reperfused");
    assert_eq!(said.len(), 1, "{:?}", names(&log));
    assert_eq!(
        json_of(said[0]),
        json!({"tick": 7_202, "event": "reperfused", "who": target, "target": target,
               "limb": "leg_right", "zone": "shin_right", "without_blood_s": 7201.0 / 60.0,
               "damage": 25.0})
    );
    assert_eq!(
        current(&sim, target),
        75.0,
        "the shin's block says the price"
    );
    assert_eq!(counts(&sim, target), (7_201, 0));

    // The thigh's block says nothing of a release and the shin's does: the load is counted
    // while the block that counts has a `reperfusion`, so it starts when the thigh's
    // tourniquet comes off and the shin's block takes over: nothing after a tick.
    let thigh = default_zone("leg_right", |z| {
        z.from = 0.26;
        z.ischaemia = Some(Ischaemia {
            suffers_after_s: 3600.0,
            lost_after_s: 7200.0,
            reperfusion: None,
        });
    });
    let shin = default_zone("leg_right", |z| {
        z.name = "shin_right".to_owned();
        z.to = 0.26;
        z.ischaemia = Some(block(3600.0, 7200.0, 60.0, 120.0, 0.5));
    });
    let (mut sim, target) = started(vec![thigh, shin], Health::default());
    let mut log = Vec::new();
    tie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    tie_zone(&mut sim, target, "shin_right");
    run(&mut sim, 7_199, &mut log);
    assert_eq!(counts(&sim, target), (7_200, 0));
    untie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(counts(&sim, target), (7_201, 1));
    untie_zone(&mut sim, target, "shin_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(current(&sim, target), 100.0);
    assert!(of_kind(&log, "reperfused").is_empty(), "{:?}", names(&log));

    // A shin without any block: the thigh's tourniquet is the last that starves the limb, so
    // its coming off is the release, whatever is still tied on the shin.
    let thigh = default_zone("leg_right", |z| {
        z.from = 0.26;
        z.ischaemia = Some(block(3600.0, 7200.0, 60.0, 120.0, 0.5));
    });
    let shin = default_zone("leg_right", |z| {
        z.name = "shin_right".to_owned();
        z.to = 0.26;
    });
    let (mut sim, target) = started(vec![thigh, shin], Health::default());
    let mut log = Vec::new();
    tie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    tie_zone(&mut sim, target, "shin_right");
    run(&mut sim, 7_199, &mut log);
    untie_zone(&mut sim, target, "leg_right");
    run(&mut sim, 1, &mut log);
    assert_eq!(current(&sim, target), 50.0);
    assert_eq!(of_kind(&log, "reperfused").len(), 1, "{:?}", names(&log));
    assert_eq!(
        json_of(of_kind(&log, "reperfused")[0])["zone"],
        json!("leg_right")
    );
}

#[test]
fn a_release_that_uses_up_the_health_downs_the_character_as_one_that_bled_out() {
    // 30 of 100 left, and a release that takes 50: down in the tick of the release, `delayed`,
    // with the cause `reperfusion`, the character its own `who`, and the zone of the
    // tourniquet; dead at once without the block that keeps it down and alive. The `treated`
    // of the removal comes first and says it will not go down later. The event says the hit
    // the line worked out, not what was left.
    let (mut sim, target) = started(vec![thigh()], health_of(30.0));
    let mut log = Vec::new();
    let at = release(&mut sim, target, 7_200, &mut log);
    assert_eq!(at, 7_201);
    assert_eq!(current(&sim, target), 0.0);
    assert!(sim.is_dead(target));
    let of_the_tick: Vec<&'static str> = log
        .iter()
        .filter(|e| e.tick == at)
        .map(|e| e.kind.name())
        .collect();
    assert_eq!(of_the_tick, ["treated", "reperfused", "down"], "{log:?}");
    assert_eq!(
        json_of(of_kind(&log, "reperfused")[0])["damage"],
        json!(50.0)
    );
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 2, "the tie and the untie");
    assert_eq!(json_of(treated[1])["remove"], json!(true));
    assert_eq!(json_of(treated[1])["down_at_tick"], Value::Null);
    let down = of_kind(&log, "down");
    assert_eq!(
        json_of(down[0]),
        json!({"tick": 7_201, "event": "down", "who": target, "target": target,
               "zone": "leg_right", "delayed": true, "cause": "reperfusion"})
    );
    assert!(sim.tourniquets(target).next().is_none());

    // With the block that keeps a character at 0 down and alive: on its clock, downed by
    // itself, the zone named.
    let (mut sim, target) = started(vec![thigh()], down_and_alive(None));
    let mut log = Vec::new();
    let at = release(&mut sim, target, 7_200, &mut log);
    assert!(!sim.is_dead(target));
    assert!(sim.world().entity(target).unwrap().is_down());
    let downed = sim.downed(target).unwrap();
    assert_eq!(
        (downed.since_tick, downed.who, downed.zone.clone()),
        (at, target, Some("leg_right".to_owned()))
    );
    assert_eq!(downed.dies_at_tick, Some(at + 3600 * 60));
    assert_eq!(of_kind(&log, "down").len(), 1);
    assert!(of_kind(&log, "died").is_empty());
}

#[test]
fn one_down_and_alive_is_finished_by_a_release_above_what_its_block_bears_and_no_lighter_one() {
    // Down and alive by a first release. A medic ties the thigh again and takes it off after
    // exactly `above_s`: nothing, and the casualty lies on. One tick longer: the line's first
    // step is above `die_above_damage` left out (0), and that finishes it, `cause:
    // "reperfusion"`, itself its `who`. With `die_above_damage` 10 that light a release
    // finishes nothing, and one of 50 does.
    let (mut sim, target, medic) = with_a_medic(vec![thigh()], down_and_alive(None));
    let mut log = Vec::new();
    let down_at = release(&mut sim, target, 7_200, &mut log);
    assert!(!sim.is_dead(target));
    release_by(&mut sim, medic, target, 3_600, &mut log);
    assert!(!sim.is_dead(target), "{:?}", names(&log));
    assert!(of_kind(&log, "reperfused").len() == 1);
    assert_eq!(sim.downed(target).unwrap().since_tick, down_at);
    let at = release_by(&mut sim, medic, target, 3_601, &mut log);
    assert!(sim.is_dead(target));
    assert_eq!(
        json_of(of_kind(&log, "died")[0]),
        json!({"tick": at, "event": "died", "who": target, "target": target,
               "zone": "leg_right", "cause": "reperfusion"})
    );
    // The refusal of a treatment on it says when and of what it died.
    let err = sim
        .treat(medic, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains(&format!(
            " (it died in tick {at}: the blood coming back to a limb finished it)"
        )),
        "{err}"
    );

    let (mut sim, target, medic) = with_a_medic(vec![thigh()], down_and_alive(Some(10.0)));
    let mut log = Vec::new();
    release(&mut sim, target, 7_200, &mut log);
    release_by(&mut sim, medic, target, 3_601, &mut log);
    assert!(
        !sim.is_dead(target),
        "a light release finishes nothing above 10"
    );
    assert!(sim.world().entity(target).unwrap().is_down());
    release_by(&mut sim, medic, target, 7_200, &mut log);
    assert!(sim.is_dead(target));
    assert_eq!(
        sim.downed(target).unwrap().death.map(|d| d.1),
        Some(gamecraft_sim::DeathCause::Reperfusion)
    );
}

#[test]
fn a_lost_limb_costs_the_body_when_it_is_released() {
    // Two seconds and six: the limb is lost at the 360th tick, and the load goes on growing
    // while the tourniquet stays on. Released at the 600th: ten seconds, the worst of a block
    // of two and four seconds: half the health.
    let (mut sim, target) = started(
        vec![default_zone("leg_right", |z| {
            z.ischaemia = Some(block(2.0, 6.0, 2.0, 4.0, 0.5));
        })],
        Health::default(),
    );
    let mut log = Vec::new();
    let at = release(&mut sim, target, 600, &mut log);
    assert_eq!(at, 601);
    assert_eq!(sim.body(target).unwrap().limbs.of(Limb::LegRight), 0.0);
    assert_eq!(of_kind(&log, "limb_lost").len(), 1);
    assert_eq!(of_kind(&log, "reperfused").len(), 1, "{:?}", names(&log));
    assert_eq!(
        json_of(of_kind(&log, "reperfused")[0])["without_blood_s"],
        json!(10.0)
    );
    assert_eq!(current(&sim, target), 50.0);
}

#[test]
fn a_block_that_says_nothing_of_a_release_costs_nothing_and_no_limb_carries_a_load() {
    // The rule is the engine's and the numbers are a pack's: an `ischaemia` block without
    // `reperfusion`, and a zone without any block, cost the body nothing, however long the
    // limb was tied, and nothing is counted.
    for zone in [
        default_zone("leg_right", |z| {
            z.ischaemia = Some(Ischaemia {
                suffers_after_s: 60.0,
                lost_after_s: 180.0,
                reperfusion: None,
            });
        }),
        default_zone("leg_right", |_| {}),
    ] {
        let (mut sim, target) = started(vec![zone], Health::default());
        let mut log = Vec::new();
        sim.treat(target, Treat::tourniquet(target, "leg_right", 0.0))
            .unwrap();
        run(&mut sim, 7_200, &mut log);
        assert_eq!(counts(&sim, target).1, 0);
        assert!(
            !sim.body(target)
                .unwrap()
                .limbs
                .carries_a_load(Limb::LegRight)
        );
        untie_zone(&mut sim, target, "leg_right");
        run(&mut sim, 1, &mut log);
        assert_eq!(current(&sim, target), 100.0);
        assert!(of_kind(&log, "reperfused").is_empty(), "{:?}", names(&log));
        assert_eq!(sim.body(target).unwrap().limbs.of(Limb::LegRight), 1.0);
    }
}

/// The play of the second test with a down at the end, as a script: every event's tick and
/// name, and the last hash.
fn the_play() -> (Vec<(u64, &'static str)>, u64) {
    let (mut sim, target) = started(vec![thigh()], health_of(60.0));
    let mut log = Vec::new();
    release(&mut sim, target, 5_400, &mut log);
    release(&mut sim, target, 600, &mut log);
    release(&mut sim, target, 7_200, &mut log);
    (
        log.iter().map(|e| (e.tick, e.kind.name())).collect(),
        sim.state_hash(),
    )
}

#[test]
fn the_same_inputs_give_the_same_events_and_hashes() {
    let (first, hash) = the_play();
    let (again, again_hash) = the_play();
    assert_eq!(first, again);
    assert_eq!(hash, again_hash);
    assert_eq!(
        first,
        vec![
            (0, "treating"),
            (1, "treated"),
            (5_400, "treating"),
            (5_401, "treated"),
            (5_401, "reperfused"),
            (5_401, "treating"),
            (5_402, "treated"),
            (6_001, "treating"),
            (6_002, "treated"),
            (6_002, "treating"),
            (6_003, "treated"),
            (13_202, "treating"),
            (13_203, "treated"),
            (13_203, "reperfused"),
            (13_203, "down"),
        ]
    );
}
