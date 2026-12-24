//! A tourniquet (`docs/design/ballistics.md`, *Bleeding*): a character applies one to the zone
//! of a limb as an input, over the ticks a game says it takes. From the tick it is done the
//! zone bleeds no more and a later wound there opens none; the blood already lost stays
//! lost; the down tick of what still bleeds is computed again; a zone's clock is left alone.
//! An application is dropped when the treater or the target goes down or leaves, and is
//! replaced by the treater's next one. The same inputs give the same events and hashes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{
    Cause, DropReason, Event, EventKind, Input, Sim, TICKS_PER_MINUTE, Treat, TreatKind, Treating,
};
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

/// Someone at `position`, facing north, with `zones` beside the defaults and `health` health.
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

/// A treatment of `seconds` by `treater` on `zone` of `target`.
fn tourniquet(target: EntityId, zone: &str, seconds: f64) -> Treat {
    Treat::tourniquet(target, zone, seconds)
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

/// Where the zones of a standing body of 1.8 m are, metres over the feet (`bleed_out.rs`):
/// shot from the front by guns 10 m north of the body.
const THORAX_M: f64 = 1.404;
const THIGH_M: f64 = 0.4;
const THIGH_X_M: f64 = 0.105;
const ABDOMEN_M: f64 = 1.152;
/// The head's sphere.
const HEAD_M: f64 = 1.674;

/// Where a medic stands from the one it treats, at [0, 0, -10]: within the reach (2 m from
/// its eye) without touching (a body is 0.3 m wide).
const WITHIN_REACH_M: f64 = 1.5;

/// The whole microlitres a minute of a rate in millilitres per minute.
fn ul(ml_per_min: f64) -> u64 {
    (ml_per_min * 1000.0).round() as u64
}

/// The down tick of a bleed, from the arithmetic (`bleed_out.rs`): a wound in `from_tick`,
/// after `credit_ul_ticks` of the unit the simulation counts in was lost by the tick before,
/// with the wounds adding up to `rate` µL/min, and `volume_ml` of blood of which `share`
/// downs. The tick of a hit counts as a whole one.
fn down_tick(from_tick: u64, credit_ul_ticks: u64, rate: u64, volume_ml: f64, share: f64) -> u64 {
    let down_at = (share * volume_ml * 1000.0).ceil() as u64 * TICKS_PER_MINUTE;
    let left = down_at - credit_ul_ticks;
    from_tick + left.div_ceil(rate)
}

/// What `target` bleeds and what will down it, as a sentence for the assertions.
fn bleeding_of(sim: &Sim, target: EntityId) -> (Option<f64>, Option<f64>, Option<(u64, Cause)>) {
    (
        sim.bleeding(target).map(|b| b.lost_ml),
        sim.bleeding(target).map(|b| b.ml_per_min),
        sim.pending_down(target).map(|p| (p.at_tick, p.cause)),
    )
}

#[test]
fn the_seconds_of_a_treatment_are_whole_ticks_rounded_up() {
    let target = EntityId(7);
    assert_eq!(tourniquet(target, "leg_right", 30.0).ticks(), 1_800);
    assert_eq!(tourniquet(target, "leg_right", 0.0).ticks(), 0);
    assert_eq!(tourniquet(target, "leg_right", 0.001).ticks(), 1);
    assert_eq!(tourniquet(target, "leg_right", 600.0).ticks(), 36_000);
    assert_eq!(tourniquet(target, "leg_right", 5.02).ticks(), 302);
    // 5.02 s * 60 = 301.2, rounded up.
    assert_eq!((5.02f64 * 60.0).ceil() as u64, 302);
    assert_eq!(TreatKind::parse("tourniquet"), Some(TreatKind::Tourniquet));
    assert_eq!(TreatKind::parse("bandage"), None);
    assert_eq!(TreatKind::Tourniquet.name(), "tourniquet");
    assert_eq!(gamecraft_sim::MAX_TREAT_S, 600.0);
}

#[test]
fn a_self_aided_tourniquet_stops_the_thigh_at_its_tick_and_nothing_ever_downs_the_character() {
    // The thigh at 200 mL/min from tick 1: 5000 mL of blood, down at 0.35 of it = 1750 mL,
    // which is 8.75 minutes = 31500 ticks, so down in tick 31501 (`bleed_out.rs`). The
    // tourniquet is asked for at tick 601 and takes 30 s = 1800 ticks: done at the start of
    // tick 2401. Ticks 1 to 2400 bled, 2400 of them at 200 mL/min:
    // 2400 * 200,000 = 480,000,000 (µL times ticks a minute) / 3600 = 133,333 µL, the credit:
    // 133.333 mL. From tick 2401 nothing bleeds, so 1750 mL is never reached.
    assert_eq!((30.0f64 * 60.0f64).ceil() as u64, 1_800);
    assert_eq!(601 + 1_800, 2_401);
    assert_eq!(2_400 * ul(200.0), 480_000_000);
    assert_eq!(480_000_000 / TICKS_PER_MINUTE, 133_333);
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let mut w = range();
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh],
        blood(1000.0, Some(5000.0), Some(0.35)),
    );
    let mut sim = Sim::new(w).unwrap();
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
    run(&mut sim, 601, &mut log);
    assert_eq!(hit_tick(&log, target, "leg_right"), 1);
    assert_eq!(sim.tick(), 601);
    assert_eq!(
        bleeding_of(&sim, target),
        (
            // By the end of tick 601: 601 ticks of 200,000 / 3600 = 33,388 µL.
            Some((601 * ul(200.0) / TICKS_PER_MINUTE) as f64 / 1000.0),
            Some(200.0),
            Some((31_501, Cause::Bleed))
        )
    );
    assert_eq!(601 * ul(200.0) / TICKS_PER_MINUTE, 33_388);
    // Self-aid while walking is refused: one does not tie a tourniquet on the move. The
    // input stays what it was.
    let err = sim
        .treat(target, tourniquet(target, "leg_right", 30.0))
        .expect_err("treating on the move");
    let msg = err.to_string();
    assert!(msg.contains("`entity`") && msg.contains("to move"), "{msg}");
    assert!(sim.take_events().is_empty());
    assert_eq!(sim.input(target).map(|i| i.forward), Some(1.0));
    sim.set_input(target, Input::default()).unwrap();
    // Self-aid: the application is said at once, with the tick it will be done at.
    sim.treat(target, tourniquet(target, "leg_right", 30.0))
        .unwrap();
    let started = sim.take_events();
    assert_eq!(names(&started), ["treating"], "{started:?}");
    assert_eq!(
        started[0].tick, 601,
        "said between the ticks, with the tick that just ended"
    );
    assert_eq!(
        started[0].kind,
        EventKind::Treating {
            who: target,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            done_at_tick: 2_401,
        }
    );
    assert_eq!(
        sim.treating(target),
        Some(Treating {
            treater: target,
            target,
            kind: TreatKind::Tourniquet,
            zone: "leg_right".into(),
            started_tick: 601,
            out_at_tick: 601,
            done_at_tick: 2_401,
            remove: false,
        })
    );
    assert_eq!(sim.tourniquets(target).count(), 0);
    // While it is applied nothing changes: the zone keeps bleeding, the slot stands.
    run(&mut sim, 1_799, &mut log);
    assert_eq!(sim.tick(), 2_400);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(133.333), Some(200.0), Some((31_501, Cause::Bleed)))
    );
    assert_eq!(sim.treating(target).map(|t| t.done_at_tick), Some(2_401));
    // Done at the start of tick 2401: no `down` to wait for any more, nothing bleeding, the
    // zone marked, and what was lost still said.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 2_401);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 2_401);
    assert_eq!(
        treated[0].kind,
        EventKind::Treated {
            who: target,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: None,
        }
    );
    assert_eq!(bleeding_of(&sim, target), (Some(133.333), Some(0.0), None));
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);
    assert!(sim.treating(target).is_none());
    assert_eq!(names(&log), ["hit", "bleeding", "treated"]);
    // On to tick 40000: it walks on, keeps its health, and no `down` ever comes.
    sim.set_input(
        target,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    let before = health(&sim, target);
    assert!((900.0..1000.0).contains(&before), "{before}");
    run(&mut sim, u32::try_from(40_000 - 2_401).unwrap(), &mut log);
    assert_eq!(sim.tick(), 40_000);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
    assert_eq!(health(&sim, target), before);
    assert_eq!(bleeding_of(&sim, target), (Some(133.333), Some(0.0), None));
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);
    let position = sim.world().entity(target).unwrap().position;
    assert!(position[2] < -10.0 - 1.0, "{position:?}: it walked on");
}

#[test]
fn a_tourniquet_on_one_wound_moves_the_down_of_the_other_to_the_arithmetic_tick() {
    // The thigh at 200 mL/min from tick 1 and the abdomen at 250 from tick 301: by the tick
    // before that hit 300 * 200,000 = 60,000,000 were lost, and at 450 mL/min
    // (6,300,000,000 - 60,000,000) / 450,000 = 13866.67, so 13867 ticks: down in tick 14168.
    // The tourniquet on the thigh is asked for at tick 601, 30 s, done at the start of tick
    // 2401. By the tick before, 2400 * 200,000 + 2100 * 250,000 = 480,000,000 + 525,000,000
    // = 1,005,000,000 (279.166 mL) were lost. At the 250 mL/min that remain,
    // (6,300,000,000 - 1,005,000,000) / 250,000 = 21180 ticks exactly: down in tick 23581,
    // with exactly 1750 mL lost. By then the abdomen lost (23580 - 300) * 250,000 =
    // 5,820,000,000 against the thigh's 480,000,000: it is the zone the `down` names, and
    // its shooter the `who`.
    assert_eq!(
        down_tick(301, 300 * ul(200.0), ul(450.0), 5000.0, 0.35),
        14_168
    );
    assert_eq!(
        down_tick(2_401, 1_005_000_000, ul(250.0), 5000.0, 0.35),
        23_581
    );
    assert_eq!(1_005_000_000_u64 + 21_180 * 250_000, 1_750_000_u64 * 3_600);
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let gut = default_zone("abdomen", |z| z.bleed_ml_per_min = Some(250.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let gut_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), ABDOMEN_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, gut],
        blood(1000.0, Some(5000.0), Some(0.35)),
    );
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 300, &mut log);
    fire(&mut sim, gut_gun, 0.0);
    run(&mut sim, 301, &mut log);
    assert_eq!(hit_tick(&log, target, "abdomen"), 301);
    assert_eq!(
        bleeding_of(&sim, target),
        (
            // By the end of tick 601: 601 ticks of 200,000 and 301 of 250,000 is
            // 195,450,000, / 3600 = 54,291 µL.
            Some(((601 * ul(200.0) + 301 * ul(250.0)) / TICKS_PER_MINUTE) as f64 / 1000.0),
            Some(450.0),
            Some((14_168, Cause::Bleed))
        )
    );
    assert_eq!(
        (601 * ul(200.0) + 301 * ul(250.0)) / TICKS_PER_MINUTE,
        54_291
    );
    sim.treat(medic, tourniquet(target, "leg_right", 30.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 1_800, &mut log);
    assert_eq!(sim.tick(), 2_401);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: Some(23_581),
        }
    );
    assert_eq!(treated[0].tick, 2_401);
    // (By the end of tick 2401 one more tick of the abdomen's 250 was lost: 1,005,250,000
    // / 3600 = 279,236 µL. The computation used the 1,005,000,000 of the tick before.)
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(279.236), Some(250.0), Some((23_581, Cause::Bleed)))
    );
    assert_eq!(sim.pending_down(target).unwrap().zone, "abdomen");
    // The last tick before the down: exactly 1750 mL, by the whole numbers.
    run(&mut sim, u32::try_from(23_580 - 2_401).unwrap(), &mut log);
    assert_eq!(sim.tick(), 23_580);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 1750.0);
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 23_581);
    assert_eq!(
        downs[0].kind,
        EventKind::Down {
            who: gut_gun,
            target,
            zone: Some("abdomen".into()),
            delayed: true,
            cause: Some(Cause::Bleed),
        }
    );
    assert_eq!(bleeding_of(&sim, target), (None, None, None));
    assert_eq!(sim.tourniquets(target).count(), 0, "gone with the down");
    assert_eq!(health(&sim, target), 0.0);
}

#[test]
fn a_tourniquet_is_refused_where_it_cannot_go_and_covers_its_zone_alone() {
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let left = default_zone("leg_left", |z| z.bleed_ml_per_min = Some(150.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let left_gun = add_gun(&mut w, [-THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let head_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), HEAD_M);
    let medic_head_gun = add_gun(&mut w, [WITHIN_REACH_M, 0.0, 0.0], m855(Some(0.2)), HEAD_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, left],
        blood(1000.0, None, None),
    );
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let second = add_body(&mut w, [4.0, 0.0, -10.0], vec![], blood(1000.0, None, None));
    let prop = add_gun(&mut w, [6.0, 0.0, -10.0], m855(Some(0.2)), 1.0);
    let bare = w
        .add_entity(EntityDraft {
            name: "Dummy".into(),
            position: [7.0, 0.0, -10.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();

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

    // Truncal zones: no limb, so no tourniquet reaches them.
    refused(
        &mut sim,
        medic,
        tourniquet(target, "abdomen", 5.0),
        &["`treat.zone`", "abdomen", "limb", "tourniquet"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(target, "thorax", 5.0),
        &["`treat.zone`", "thorax", "limb"],
    );
    // A zone the target does not have: its zones are named.
    refused(
        &mut sim,
        medic,
        tourniquet(target, "foot", 5.0),
        &["`treat.zone`", "foot", "leg_right", "head"],
    );
    // The seconds: 0 to 600.
    refused(
        &mut sim,
        medic,
        tourniquet(target, "leg_right", 601.0),
        &["`treat.duration_s`", "601", "0 to 600"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(target, "leg_right", -1.0),
        &["`treat.duration_s`", "-1"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(target, "leg_right", f64::NAN),
        &["`treat.duration_s`", "NaN"],
    );
    // A target that is no body to treat.
    refused(
        &mut sim,
        medic,
        tourniquet(prop, "leg_right", 5.0),
        &["`treat.target`", "`character`"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(bare, "leg_right", 5.0),
        &["`treat.target`", "`health`"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(EntityId(999), "leg_right", 5.0),
        &["entity 999"],
    );
    // A treater that is no character.
    refused(
        &mut sim,
        prop,
        tourniquet(target, "leg_right", 5.0),
        &["no `character`"],
    );
    // The thigh bleeds from tick 1; the tourniquet takes 5 s.
    fire(&mut sim, leg_gun, 0.0);
    let mut log = Vec::new();
    run(&mut sim, 1, &mut log);
    assert_eq!(hit_tick(&log, target, "leg_right"), 1);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    // While the medic applies it, nobody else can start one on that zone; the medic's own
    // next one replaces it.
    let medic_text = format!("entity {}", medic.0);
    refused(
        &mut sim,
        second,
        tourniquet(target, "leg_right", 5.0),
        &[
            "`treat.zone`",
            "applying",
            "tourniquet",
            medic_text.as_str(),
        ],
    );
    // Done at the start of tick 301: after that the zone has a tourniquet on.
    run(&mut sim, 300, &mut log);
    assert_eq!(sim.tick(), 301);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    refused(
        &mut sim,
        second,
        tourniquet(target, "leg_right", 5.0),
        &["`treat.zone`", "tourniquet on already"],
    );
    refused(
        &mut sim,
        medic,
        tourniquet(target, "leg_right", 5.0),
        &["`treat.zone`", "tourniquet on already"],
    );
    // A second round in the tourniqueted thigh (tick 310): the hit is said, no wound opens.
    // The tourniquet is above the wound: the thigh bled ticks 1 to 300, 300 * 200,000 /
    // 3600 = 16,666 µL, and that is all.
    assert_eq!(300 * ul(200.0) / TICKS_PER_MINUTE, 16_666);
    run(&mut sim, 9, &mut log);
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 1, &mut log);
    let thigh_hits: Vec<u64> = log
        .iter()
        .filter(|e| matches!(&e.kind, EventKind::Hit { target: Some(t), zone: Some(z), .. } if *t == target && z == "leg_right"))
        .map(|e| e.tick)
        .collect();
    assert_eq!(thigh_hits, [1, 311], "{:?}", names(&log));
    assert_eq!(of_kind(&log, "bleeding").len(), 1, "{:?}", names(&log));
    assert_eq!(bleeding_of(&sim, target), (Some(16.666), Some(0.0), None));
    // A round in the other leg (tick 321): it opens a wound. The down tick is computed from
    // what was lost by the tick before, 300 * 200,000 = 60,000,000 (the thigh bled ticks 1
    // to 300), at 150 mL/min: (6,300,000,000 - 60,000,000) / 150,000 = 41600 ticks exactly
    // after 321: tick 41921.
    assert_eq!((6_300_000_000u64 - 60_000_000).div_ceil(150_000), 41_600);
    assert_eq!(
        down_tick(321, 300 * ul(200.0), ul(150.0), 5000.0, 0.35),
        41_921
    );
    run(&mut sim, 9, &mut log);
    fire(&mut sim, left_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(hit_tick(&log, target, "leg_left"), 321);
    let bleeding = of_kind(&log, "bleeding");
    assert_eq!(bleeding.len(), 2, "{:?}", names(&log));
    assert_eq!(bleeding[1].tick, 321);
    assert_eq!(
        (
            bleeding[1].kind.clone(),
            sim.pending_down(target).unwrap().at_tick
        ),
        (
            EventKind::Bleeding {
                who: left_gun,
                target,
                zone: "leg_left".into(),
                ml_per_min: 150.0,
                down_at_tick: 41_921,
            },
            41_921
        )
    );
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(16.708), Some(150.0), Some((41_921, Cause::Bleed)))
    );
    // (60,000,000 + one tick of 150,000 = 60,150,000, / 3600 = 16,708 µL.)
    assert_eq!((60_000_000 + 150_000) / TICKS_PER_MINUTE, 16_708);
    // The thigh keeps its tourniquet, the other leg has none.
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);
    // Downed: a target that is down is not treated, and a treater that is down treats nobody.
    fire(&mut sim, medic_head_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "down").len(), 1, "{:?}", names(&log));
    assert_eq!(health(&sim, medic), 0.0);
    refused(
        &mut sim,
        medic,
        tourniquet(target, "leg_left", 5.0),
        &["`entity`", "down"],
    );
    fire(&mut sim, head_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "down").len(), 2, "{:?}", names(&log));
    assert_eq!(health(&sim, target), 0.0);
    refused(
        &mut sim,
        second,
        tourniquet(target, "leg_left", 5.0),
        &["`treat.target`", "down"],
    );
    // Only the one treatment that was accepted was ever said to start.
    assert_eq!(of_kind(&log, "treating").len(), 1, "{:?}", names(&log));
}

#[test]
fn an_application_is_dropped_when_the_treater_or_the_target_goes_down_or_leaves() {
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(2000.0));
    // 2000 mL/min downs in 52.5 s: 1750 mL in 3150 ticks, so in tick 3151 from a hit in
    // tick 1, unless the tourniquet is done first.
    let world = || {
        let mut w = range();
        let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let head_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), HEAD_M);
        let medic_head_gun = add_gun(&mut w, [WITHIN_REACH_M, 0.0, 0.0], m855(Some(0.2)), HEAD_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh.clone()],
            blood(1000.0, None, None),
        );
        let medic = add_body(
            &mut w,
            [WITHIN_REACH_M, 0.0, -10.0],
            vec![],
            blood(1000.0, None, None),
        );
        (w, leg_gun, head_gun, medic_head_gun, target, medic)
    };
    let dropped = |who: EntityId, target: EntityId, zone: &str, reason: DropReason| {
        EventKind::TreatmentDropped {
            who,
            target,
            zone: zone.into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            reason,
        }
    };

    // The treater is shot down during the application: dropped in that tick, after its
    // `down`; the bleed and its down tick are as they were, and no tourniquet ever goes on.
    let (w, leg_gun, _head_gun, medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    assert_eq!(sim.treating(target).map(|t| t.done_at_tick), Some(310));
    run(&mut sim, 10, &mut log);
    fire(&mut sim, medic_head_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 21);
    let tail: Vec<&str> = names(&log)[names(&log).len() - 3..].to_vec();
    assert_eq!(tail, ["hit", "down", "treatment_dropped"], "{log:?}");
    let last = log.last().unwrap();
    assert_eq!(last.tick, 21);
    assert_eq!(
        last.kind,
        dropped(medic, target, "leg_right", DropReason::Down)
    );
    assert!(sim.treating(target).is_none());
    assert_eq!(sim.tourniquets(target).count(), 0);
    // By the end of tick 21: 21 * 2,000,000 / 3600 = 11,666 µL.
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(11.666), Some(2000.0), Some((3_151, Cause::Bleed)))
    );
    assert_eq!(21 * ul(2000.0) / TICKS_PER_MINUTE, 11_666);
    run(&mut sim, u32::try_from(3_151 - 21).unwrap(), &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 2, "{:?}", names(&log));
    assert_eq!(downs[1].tick, 3_151);
    assert_eq!(
        downs[1].kind,
        EventKind::Down {
            who: leg_gun,
            target,
            zone: Some("leg_right".into()),
            delayed: true,
            cause: Some(Cause::Bleed),
        }
    );

    // The target is shot down during the application: dropped too, and its bleeding ends.
    let (w, leg_gun, head_gun, _medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 10, &mut log);
    fire(&mut sim, head_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 21);
    let tail: Vec<&str> = names(&log)[names(&log).len() - 2..].to_vec();
    assert_eq!(tail, ["down", "treatment_dropped"], "{log:?}");
    assert_eq!(
        log.last().unwrap().kind,
        dropped(medic, target, "leg_right", DropReason::Down)
    );
    assert!(sim.treating(target).is_none());
    assert_eq!(bleeding_of(&sim, target), (None, None, None));
    run(&mut sim, 4_000, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(of_kind(&log, "down").len(), 1, "{:?}", names(&log));

    // The treater leaves (a change of the running world): dropped at once, between the ticks.
    let (w, leg_gun, _head_gun, _medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    let mut changed = sim.world().clone();
    changed.remove_entity(medic);
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(gone[0].tick, 10);
    assert_eq!(
        gone[0].kind,
        dropped(medic, target, "leg_right", DropReason::Removed)
    );
    assert!(sim.treating(target).is_none());
    run(&mut sim, 600, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));

    // The target leaves: the same, and nothing is applied to anybody.
    let (w, leg_gun, _head_gun, _medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    let mut changed = sim.world().clone();
    changed.remove_entity(target);
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(
        gone[0].kind,
        dropped(medic, target, "leg_right", DropReason::Removed)
    );
    run(&mut sim, 600, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));

    // A change that keeps both characters keeps the application, to the tick it was given.
    let (w, leg_gun, _head_gun, _medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    let mut changed = sim.world().clone();
    changed.entity_mut(leg_gun).unwrap().name = "Post".into();
    sim.replace_world(changed).unwrap();
    assert!(sim.take_events().is_empty());
    assert_eq!(sim.treating(target).map(|t| t.done_at_tick), Some(310));
    run(&mut sim, 300, &mut log);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 310);
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);

    // A down between the ticks by a command: the application of a treater the new world
    // shows as down is dropped, not finished, even on the tick it would have been done.
    let (w, leg_gun, _head_gun, _medic_head_gun, target, medic) = world();
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 299, &mut log);
    assert_eq!(sim.tick(), 309);
    let mut changed = sim.world().clone();
    changed
        .entity_mut(medic)
        .unwrap()
        .health_mut()
        .unwrap()
        .current = 0.0;
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(gone[0].tick, 309);
    assert_eq!(
        gone[0].kind,
        dropped(medic, target, "leg_right", DropReason::Down)
    );
    run(&mut sim, 1, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(sim.tourniquets(target).count(), 0);
}

#[test]
fn a_new_treatment_of_the_same_treater_replaces_the_one_in_progress() {
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let left = default_zone("leg_left", |z| z.bleed_ml_per_min = Some(200.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let left_gun = add_gun(&mut w, [-THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, left],
        blood(1000.0, None, None),
    );
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    fire(&mut sim, left_gun, 0.0);
    run(&mut sim, 10, &mut log);
    assert_eq!(of_kind(&log, "bleeding").len(), 2, "{:?}", names(&log));
    // One application per treater at a time: the thigh's is given up for the other leg's,
    // and only that one goes on.
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    sim.treat(medic, tourniquet(target, "leg_left", 2.0))
        .unwrap();
    let swapped = sim.take_events();
    assert_eq!(
        names(&swapped),
        ["treatment_dropped", "treating"],
        "{swapped:?}"
    );
    assert_eq!(swapped[0].tick, 10);
    assert_eq!(
        swapped[0].kind,
        EventKind::TreatmentDropped {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            reason: DropReason::Replaced,
        }
    );
    assert_eq!(
        (swapped[1].tick, swapped[1].kind.clone()),
        (
            10,
            EventKind::Treating {
                who: medic,
                target,
                zone: "leg_left".into(),
                kind: TreatKind::Tourniquet,
                remove: false,
                done_at_tick: 130,
            }
        )
    );
    assert_eq!(
        sim.treating(target).map(|t| t.zone),
        Some("leg_left".into())
    );
    run(&mut sim, 120, &mut log);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 130);
    // The thigh still bleeds, so the `treated` says when it will down the character.
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_left".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: Some(31_372),
        }
    );
    // (2.0f64 * 60.0).ceil() = 120 ticks after tick 10: done at 130. The thigh's tourniquet
    // was never applied: the thigh still bleeds, at its 400 mL/min for both wounds until
    // tick 130, then 200.
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_left"]);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
    // The down tick computed again at 200 mL/min: by the end of tick 129, 129 * 400,000 =
    // 51,600,000 were lost; (6,300,000,000 - 51,600,000) / 200,000 = 31242 ticks: 31372.
    assert_eq!((6_300_000_000u64 - 51_600_000).div_ceil(200_000), 31_242);
    assert_eq!(sim.pending_down(target).unwrap().at_tick, 31_372);
}

#[test]
fn a_zone_clock_s_slot_is_left_alone_by_a_tourniquet_and_its_down_comes_at_its_tick() {
    // A clock of ten seconds on the thorax from tick 1: down in tick 601. The thigh bleeds
    // at 200 mL/min from tick 1: down in tick 31501, the later, so the slot is the clock's.
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
    let chest = default_zone("thorax", |z| z.down_after_s = Some(10.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let chest_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), THORAX_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh, chest],
        blood(1000.0, None, None),
    );
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, chest_gun, 0.0);
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 10, &mut log);
    assert_eq!(of_kind(&log, "wounded")[0].tick, 1);
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(0.555), Some(200.0), Some((601, Cause::Clock)))
    );
    sim.treat(medic, tourniquet(target, "leg_right", 5.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 300, &mut log);
    assert_eq!(sim.tick(), 310);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 310);
    // The `treated` says when the character will still go down: the clock's tick.
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: Some(601),
        }
    );
    // The slot is the clock's, untouched: the same tick, the same zone, no cause.
    let slot = sim.pending_down(target).unwrap();
    assert_eq!(
        (slot.at_tick, slot.zone.as_str(), slot.cause),
        (601, "thorax", Cause::Clock)
    );
    // The thigh bled ticks 1 to 309: 309 * 200,000 / 3600 = 17,166 µL.
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(17.166), Some(0.0), Some((601, Cause::Clock)))
    );
    assert_eq!(309 * ul(200.0) / TICKS_PER_MINUTE, 17_166);
    // The down is the clock's, at its tick: delayed, no cause, the thorax named.
    run(&mut sim, 290, &mut log);
    assert_eq!(sim.tick(), 600);
    assert!(of_kind(&log, "down").is_empty(), "{:?}", names(&log));
    run(&mut sim, 1, &mut log);
    let downs = of_kind(&log, "down");
    assert_eq!(downs.len(), 1, "{:?}", names(&log));
    assert_eq!(downs[0].tick, 601);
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
    assert_eq!(bleeding_of(&sim, target), (None, None, None));
}

#[test]
fn a_tourniquet_due_in_the_tick_a_bleed_downs_the_character_loses_from_that_down() {
    // 2000 mL/min downs in tick 3151. A tourniquet asked for at tick 151 with 50 s (3000
    // ticks) would be done at the start of tick 3151 too: the down comes first, the
    // application is dropped, and the character is down as the bleed said.
    let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(2000.0));
    let mut w = range();
    let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![thigh],
        blood(1000.0, None, None),
    );
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, leg_gun, 0.0);
    run(&mut sim, 151, &mut log);
    sim.treat(medic, tourniquet(target, "leg_right", 50.0))
        .unwrap();
    log.extend(sim.take_events());
    assert_eq!(sim.treating(target).map(|t| t.done_at_tick), Some(3_151));
    run(&mut sim, 3_000, &mut log);
    assert_eq!(sim.tick(), 3_151);
    assert_eq!(
        names(&log),
        ["hit", "bleeding", "treating", "down", "treatment_dropped"],
        "{log:?}"
    );
    assert_eq!(of_kind(&log, "down")[0].tick, 3_151);
    assert_eq!(
        log.last().unwrap().kind,
        EventKind::TreatmentDropped {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            reason: DropReason::Down,
        }
    );
    assert_eq!(health(&sim, target), 0.0);
    assert_eq!(sim.tourniquets(target).count(), 0);
}

#[test]
fn the_same_inputs_give_the_same_events_and_hashes_and_a_treatment_is_in_the_hash() {
    /// The range, both guns, the body and the medic.
    fn world() -> (World, EntityId, EntityId, EntityId, EntityId) {
        let thigh = default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0));
        let gut = default_zone("abdomen", |z| z.bleed_ml_per_min = Some(250.0));
        let mut w = range();
        let leg_gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(Some(0.2)), THIGH_M);
        let gut_gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), ABDOMEN_M);
        let target = add_body(
            &mut w,
            [0.0, 0.0, -10.0],
            vec![thigh, gut],
            blood(1000.0, None, None),
        );
        let medic = add_body(
            &mut w,
            [WITHIN_REACH_M, 0.0, -10.0],
            vec![],
            blood(1000.0, None, None),
        );
        (w, leg_gun, gut_gun, target, medic)
    }
    // The thigh bleeds from tick 1, the abdomen from tick 301, and at tick 601 the medic
    // ties a tourniquet on the thigh (30 s) when `treat`.
    let play = |treat: bool| {
        let (w, leg_gun, gut_gun, target, medic) = world();
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        let mut hashes = Vec::new();
        fire(&mut sim, leg_gun, 0.0);
        for i in 0..3_000u64 {
            if i == 300 {
                fire(&mut sim, gut_gun, 0.0);
            }
            if i == 601 && treat {
                sim.treat(medic, tourniquet(target, "leg_right", 30.0))
                    .unwrap();
            }
            sim.step(1);
            log.extend(sim.take_events());
            hashes.push(sim.state_hash());
        }
        (log, hashes, sim.state_hash(), bleeding_of(&sim, target))
    };
    let (log, hashes, last, bled) = play(true);
    assert_eq!(
        names(&log),
        ["hit", "bleeding", "hit", "bleeding", "treating", "treated"],
        "{log:?}"
    );
    // By the end of tick 3000: 2400 * 200,000 + 2700 * 250,000 = 1,155,000,000, / 3600 =
    // 320,833 µL.
    assert_eq!(
        bled,
        (Some(320.833), Some(250.0), Some((23_581, Cause::Bleed)))
    );
    // Twice the same: the same events, the same hash at every tick.
    let (log_again, hashes_again, last_again, _) = play(true);
    assert_eq!(log_again, log);
    assert_eq!(hashes_again, hashes);
    assert_eq!(last_again, last);
    // Without the treatment the world is the same through tick 601 and another one from
    // the first tick the application is in: the application and the tourniquet are hashed. A world
    // where nobody treats writes nothing under that mark, so it hashes as it did: the
    // pinned hashes of the engine and of `cargo xtask wasm-hash` are that proof.
    let (log_plain, hashes_plain, _, bled_plain) = play(false);
    // (At loop step 601 the tick is 601: the treatment is asked for there, and the hash
    // after the step to 602 is the first with it.)
    assert_eq!(hashes_plain[600], hashes[600], "tick 601");
    assert_ne!(hashes_plain[601], hashes[601], "tick 602: the application");
    assert_ne!(log_plain, log);
    assert_ne!(bled_plain, bled);
    // By the end of tick 3000: 3000 * 200,000 + 2700 * 250,000 = 1,275,000,000, / 3600 =
    // 354,166 µL.
    assert_eq!(
        bled_plain,
        (Some(354.166), Some(450.0), Some((14_168, Cause::Bleed)))
    );
}

#[test]
fn a_tourniquet_on_an_unwounded_limb_is_marked_and_hashes_apart() {
    // Nobody bleeds here; a tourniquet on a sound arm goes on all the same, and from then a
    // wound there opens nothing. The mark is state: another hash from the tick it went on.
    let mut w = range();
    let target = add_body(&mut w, [0.0, 0.0, -10.0], vec![], blood(1000.0, None, None));
    let medic = add_body(
        &mut w,
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, None, None),
    );
    let play = |treat: bool| {
        let w = w.clone();
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        let mut hashes = Vec::new();
        for i in 0..400u64 {
            if i == 5 && treat {
                sim.treat(medic, tourniquet(target, "arm_left", 5.0))
                    .unwrap();
            }
            sim.step(1);
            log.extend(sim.take_events());
            hashes.push(sim.state_hash());
        }
        (log, hashes)
    };
    let (log, hashes) = play(true);
    assert_eq!(names(&log), ["treating", "treated"], "{log:?}");
    assert_eq!(of_kind(&log, "treated")[0].tick, 305);
    let (log_plain, hashes_plain) = play(false);
    assert!(log_plain.is_empty());
    assert_eq!(hashes_plain[4], hashes[4], "tick 5");
    assert_ne!(hashes_plain[5], hashes[5], "tick 6: the application");
    assert_ne!(hashes_plain[399], hashes[399], "tick 400: the mark");
}

#[test]
fn the_events_are_written_as_documented() {
    let json = |kind: EventKind| serde_json::to_value(Event { tick: 1, kind }).unwrap();
    assert_eq!(
        json(EventKind::Treating {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            done_at_tick: 2_401,
        }),
        serde_json::json!({"tick": 1, "event": "treating", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "done_at_tick": 2401})
    );
    assert_eq!(
        json(EventKind::Treated {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: None,
        }),
        serde_json::json!({"tick": 1, "event": "treated", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "down_at_tick": null})
    );
    assert_eq!(
        json(EventKind::Treated {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: false,
            down_at_tick: Some(23_581),
        }),
        serde_json::json!({"tick": 1, "event": "treated", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "down_at_tick": 23581})
    );
    for (reason, text) in [
        (DropReason::Down, "down"),
        (DropReason::Removed, "removed"),
        (DropReason::Replaced, "replaced"),
    ] {
        assert_eq!(
            json(EventKind::TreatmentDropped {
                who: EntityId(5),
                target: EntityId(7),
                zone: "leg_right".into(),
                kind: TreatKind::Tourniquet,
                remove: false,
                reason,
            }),
            serde_json::json!({"tick": 1, "event": "treatment_dropped", "who": 5, "target": 7,
                "zone": "leg_right", "kind": "tourniquet", "reason": text})
        );
    }
    // A `treated` trigger reads as the others.
    let when: gamecraft_world::When =
        serde_json::from_value(serde_json::json!({"event": "treated", "who": "Medic"})).unwrap();
    assert_eq!(when.event(), "treated");
    assert!(when.has_who() && when.has_target());
}
