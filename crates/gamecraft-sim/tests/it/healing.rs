//! Treatment as data (`docs/design/ballistics.md`, *Treatment and healing*): a pack's item
//! says what treating with it does. A dressing stops a share of a wound's bleeding, in a
//! limb's zone, a junction's or the trunk's; a tourniquet taken off lets its zone bleed again,
//! less what a dressing stops; a splint raises a limb's function to its share; a heal
//! restores health and blood at its rates, up to its cap and never beyond the character's
//! own maxima, and is done when there is nothing left. Applying takes time and is interrupted
//! by moving, firing, being hit or losing reach, and what was applied is lost. Another
//! character treats a prone, wounded one within reach. The same inputs give the same events
//! and hashes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::pos;
use gamecraft_sim::{
    Event, EventKind, Input, InterruptReason, Sim, Stance, TICKS_PER_MINUTE, Treat, TreatKind,
    TreatPhase, Treating,
};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones, Item,
    Launcher, Limb, Slot, TreatSite, Treatment, TreatmentKind, World,
};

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
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(depth),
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

/// A health of `max` and `current`, 5000 mL of blood, down at 0.35 of it.
fn blood(max: f64, current: f64) -> Health {
    Health {
        max,
        current,
        armor: 0.0,
        blood_volume_ml: Some(5000.0),
        bleed_down_share: Some(0.35),
        incapacitation: None,
    }
}

/// An item called `name`, a single unit, with what is given: a `treatment`, or nothing.
fn add_item(w: &mut World, name: &str, treatment: Option<Treatment>) -> EntityId {
    let mut components = vec![Component::Item(Item::default())];
    components.extend(treatment.map(Component::Treatment));
    w.add_entity(EntityDraft {
        name: name.into(),
        position: [20.0, 0.0, 20.0],
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, facing north, with `zones` beside the defaults, `health` health and,
/// when `items` is not empty, a container with the slot `kit` that holds them.
fn add_body(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    zones: Vec<HitZone>,
    health: Health,
    items: &[EntityId],
) -> EntityId {
    add_body_in(
        w,
        name,
        position,
        zones,
        health,
        items,
        vec![Slot::named("kit")],
    )
}

/// As [`add_body`], with the slots of the container it gets: the first, `kit`, holds `items`.
fn add_body_in(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    zones: Vec<HitZone>,
    health: Health,
    items: &[EntityId],
    slots: Vec<Slot>,
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(health),
        Component::HitZones(HitZones { zones }),
    ];
    if !items.is_empty() {
        components.push(Component::Container(Container {
            slots,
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

/// The default zone `name` with `change` applied to it.
fn default_zone(name: &str, change: impl FnOnce(&mut HitZone)) -> HitZone {
    let mut zone = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == name)
        .unwrap();
    change(&mut zone);
    zone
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

/// A splint for limbs that raises the function to one half, in 8 s.
fn splint() -> Treatment {
    Treatment {
        kind: TreatmentKind::Splint,
        applies_to: Some(vec![TreatSite::Limb]),
        duration_s: 8.0,
        stop_share: None,
        function_share: Some(0.5),
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A medkit: 10 health a second and 100 mL of blood a second, up to `up_to` of the health, in
/// 10 s.
fn medkit(up_to: Option<f64>) -> Treatment {
    Treatment {
        kind: TreatmentKind::Heal,
        applies_to: None,
        duration_s: 10.0,
        stop_share: None,
        function_share: None,
        health_per_s: Some(10.0),
        blood_ml_per_s: Some(100.0),
        up_to,
        revive_health: None,
    }
}

/// Where the zones of a standing body of 1.8 m are, metres over the feet (`bleed_out.rs`):
/// shot from the front by guns 10 m north of the body.
const THIGH_M: f64 = 0.4;
const THIGH_X_M: f64 = 0.105;
const ABDOMEN_M: f64 = 1.152;
const PELVIS_M: f64 = 0.95;

/// Where a medic stands from the one it treats, at [0, 0, -10]: within the reach (2 m from
/// its eye to the body's axis) without touching it.
const WITHIN_REACH_M: f64 = 1.5;
/// Out of reach from there.
const OUT_OF_REACH_M: f64 = 3.5;

/// The thigh's gun for a body that must keep the health it was given: the round opens the
/// wound and costs no health.
fn harmless() -> Launcher {
    Launcher {
        damage_per_joule: 0.0,
        ..m855(0.2)
    }
}

/// A thigh that bleeds 200 mL/min from a round in tick 1, which downs in tick 31501 without
/// help (`bleed_out.rs`).
fn bleeding_thigh() -> HitZone {
    default_zone("leg_right", |z| z.bleed_ml_per_min = Some(200.0))
}

/// A thigh that bleeds 200 mL/min and has a femur any round that reaches it breaks.
fn broken_bleeding_thigh() -> HitZone {
    default_zone("leg_right", |z| {
        z.bleed_ml_per_min = Some(200.0);
        z.bone_radius = Some(0.25);
        z.fracture_above_j = Some(0.0);
    })
}

/// The range with a gun for the thigh, a body at [0, 0, -10] with `zones` and `health` that
/// carries `own`, and a medic at `medic_x` carrying `kit`.
fn field(
    zones: Vec<HitZone>,
    health: Health,
    medic_x: f64,
    own: &[(&str, Option<Treatment>)],
    kit: &[(&str, Option<Treatment>)],
) -> (World, EntityId, EntityId, EntityId) {
    field_with(
        zones,
        health,
        medic_x,
        own,
        kit,
        Launcher {
            damage_per_joule: 0.05,
            ..m855(0.2)
        },
    )
}

/// As [`field`], with the gun's launcher.
fn field_with(
    zones: Vec<HitZone>,
    health: Health,
    medic_x: f64,
    own: &[(&str, Option<Treatment>)],
    kit: &[(&str, Option<Treatment>)],
    launcher: Launcher,
) -> (World, EntityId, EntityId, EntityId) {
    let mut w = range();
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], launcher, THIGH_M);
    let own: Vec<EntityId> = own
        .iter()
        .map(|(n, t)| add_item(&mut w, n, t.clone()))
        .collect();
    let kit: Vec<EntityId> = kit
        .iter()
        .map(|(n, t)| add_item(&mut w, n, t.clone()))
        .collect();
    let target = add_body(&mut w, "Target", [0.0, 0.0, -10.0], zones, health, &own);
    let medic = add_body(
        &mut w,
        "Medic",
        [medic_x, 0.0, -10.0],
        vec![],
        blood(1000.0, 1000.0),
        &kit,
    );
    (w, gun, target, medic)
}

/// The kit slot, taking `access_s` seconds to get one item out of.
fn kit_slot(access_s: f64) -> Slot {
    let mut slot = Slot::named("kit");
    slot.access_s = access_s;
    slot
}

/// The range with the harmless gun for the thigh, a body at [0, 0, -10] with `zones` and
/// `health`, and a medic within reach whose container has `slots` (the first, `kit`, holds
/// `items`): for what it takes to get an item out of a slot. Also what the medic carries.
fn field_slot(
    zones: Vec<HitZone>,
    health: Health,
    items: &[(&str, Option<Treatment>)],
    slots: Vec<Slot>,
) -> (World, EntityId, EntityId, EntityId, Vec<EntityId>) {
    let mut w = range();
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], harmless(), THIGH_M);
    let carried: Vec<EntityId> = items
        .iter()
        .map(|(n, t)| add_item(&mut w, n, t.clone()))
        .collect();
    let target = add_body(&mut w, "Target", [0.0, 0.0, -10.0], zones, health, &[]);
    let medic = add_body_in(
        &mut w,
        "Medic",
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, 1000.0),
        &carried,
        slots,
    );
    (w, gun, target, medic, carried)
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

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

/// What `target` bleeds and what will down it.
fn bleeding_of(sim: &Sim, target: EntityId) -> (Option<f64>, Option<f64>, Option<u64>) {
    (
        sim.bleeding(target).map(|b| b.lost_ml),
        sim.bleeding(target).map(|b| b.ml_per_min),
        sim.pending_down(target).map(|p| p.at_tick),
    )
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

#[test]
fn a_dressing_stops_its_share_of_the_bleeding_to_the_microlitre_and_moves_the_down_tick() {
    // The thigh bleeds 200 mL/min from tick 1. The dressing (nine tenths, 4 s) is asked for
    // at tick 601 and is done at the start of tick 841. By the tick before,
    // 840 * 200,000 = 168,000,000 (46.666 mL) were lost; at the 20 mL/min that goes on,
    // (6,300,000,000 - 168,000,000) / 20,000 = 306,600 ticks: down in tick 307,441.
    assert_eq!((6_300_000_000u64 - 168_000_000) / 20_000, 306_600);
    assert_eq!(840 * 200_000, 168_000_000);
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Dressing", Some(dressing()))],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    assert_eq!(sim.tick(), 601);
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(33.388), Some(200.0), Some(31_501))
    );
    sim.treat(
        medic,
        Treat::with_item(target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    log.extend(sim.take_events());
    assert_eq!(names(&log), ["hit", "bleeding", "treating"], "{log:?}");
    let treating = sim.treating(target).unwrap();
    assert_eq!(
        treating,
        Treating {
            treater: medic,
            target,
            kind: TreatKind::Dressing,
            zone: "leg_right".into(),
            started_tick: 601,
            out_at_tick: 601,
            done_at_tick: 841,
            remove: false,
        }
    );
    assert_eq!(treating.progress(601), 0.0);
    assert_eq!(sim.applying(medic), Some(treating));
    // Halfway (120 of the 240 ticks) the progress is one half and the wound bleeds on.
    run(&mut sim, 120, &mut log);
    assert_eq!(sim.treating(target).unwrap().progress(sim.tick()), 0.5);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
    run(&mut sim, 119, &mut log);
    assert_eq!(sim.tick(), 840);
    assert!(of_kind(&log, "treated").is_empty());
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 46.666);
    // Done at the start of 841: a tenth bleeds on, the zone is dressed, the down tick moved.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 841);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            down_at_tick: Some(307_441),
        }
    );
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
    assert_eq!(sim.tourniquets(target).count(), 0);
    assert!(sim.treating(target).is_none());
    let wounds: Vec<_> = sim
        .wounds(target)
        .map(|w| (w.zone, w.ml_per_min, w.dressed))
        .collect();
    assert_eq!(wounds, [("leg_right", 20.0, true)]);
    // The unit is used up: the medic carries nothing more.
    assert!(carried(&sim, medic).is_empty(), "the dressing is used up");
    // Sixty seconds on, by the end of tick 4441: the tick 841 bled one tick of the tenth, so
    // 168,000,000 + 3601 * 20,000 = 240,020,000, / 3600 = 66,672 µL. Without the dressing:
    // 4441 * 200,000 = 888,200,000, / 3600 = 246,722 µL. The minute after 841 cost a tenth
    // (66,672 - 46,672 = 20,000 against 246,722 - 46,722 = 200,000), to the microlitre.
    run(&mut sim, 3_600, &mut log);
    assert_eq!(sim.tick(), 4_441);
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(66.672), Some(20.0), Some(307_441))
    );
    let (w, gun, bare, _medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[],
    );
    let mut plain = Sim::new(w).unwrap();
    fire(&mut plain, gun, 0.0);
    run(&mut plain, 4_441, &mut log);
    assert_eq!(bleeding_of(&plain, bare).0, Some(246.722));
    assert_eq!(
        (
            (888_200_000u64 - 168_200_000) / TICKS_PER_MINUTE,
            (240_020_000u64 - 168_020_000) / TICKS_PER_MINUTE
        ),
        (200_000, 20_000)
    );
}

#[test]
fn a_tourniquet_taken_off_after_half_a_minute_lets_the_wound_bleed_again() {
    // The tourniquet goes on at once at tick 601 (done at the start of 602: 601 ticks of
    // 200,000 = 120,200,000 lost, 33.388 mL). It is taken off from tick 1801, in 30 s: done
    // at the start of 3601, and from then the thigh bleeds its 200 mL/min again. Nothing bled
    // in between, so the line runs from 120,200,000: (6,300,000,000 - 120,200,000) / 200,000
    // = 30,899 ticks: down in tick 34,500.
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 602);
    assert_eq!(bleeding_of(&sim, target), (Some(33.388), Some(0.0), None));
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);
    run(&mut sim, 1_199, &mut log);
    assert_eq!(sim.tick(), 1_801);
    // Taking it off takes 30 s too; the `treating` event says it is a removal.
    sim.treat(medic, Treat::tourniquet_off(target, "leg_right", 30.0))
        .unwrap();
    let started = sim.take_events();
    assert_eq!(
        started[0].kind,
        EventKind::Treating {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: true,
            done_at_tick: 3_601,
        }
    );
    assert!(sim.treating(target).unwrap().remove);
    assert_eq!(sim.treating(target).unwrap().progress(2_701), 0.5);
    run(&mut sim, 1_800, &mut log);
    assert_eq!(sim.tick(), 3_601);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 2, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 602, "the one that went on");
    let treated = &treated[1..];
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: true,
            down_at_tick: Some(34_500),
        }
    );
    assert_eq!(
        bleeding_of(&sim, target),
        // (Tick 3601 itself bled its 200,000 again: 33.444 mL by its end.)
        (Some(33.444), Some(200.0), Some(34_500))
    );
    assert_eq!(sim.tourniquets(target).count(), 0);
    assert!(sim.treating(target).is_none());
    // A new round there opens a wound again: the thigh bleeds 400 mL/min from tick 3611.
    run(&mut sim, 10, &mut log);
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "bleeding").len(), 2, "{:?}", names(&log));
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 400.0);
    // And one goes on again.
    sim.treat(medic, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_right"]);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 0.0);
}

#[test]
fn a_dressing_under_a_tourniquet_waits_and_the_tourniquet_off_leaves_a_tenth_bleeding() {
    // The tourniquet goes on at 601; the dressing (4 s) is done at the start of 842 and
    // changes nothing under it. Taken off at once at 842: a tenth bleeds, and the line runs
    // from the 120,200,000 of tick 601 at 20,000: 308,990 ticks after 843.
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Dressing", Some(dressing()))],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(bleeding_of(&sim, target).1, Some(0.0));
    sim.treat(
        medic,
        Treat::with_item(target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    run(&mut sim, 240, &mut log);
    assert_eq!(sim.tick(), 842);
    assert_eq!(of_kind(&log, "treated").len(), 2, "{:?}", names(&log));
    assert_eq!(bleeding_of(&sim, target), (Some(33.388), Some(0.0), None));
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
    let wounds: Vec<_> = sim
        .wounds(target)
        .map(|w| (w.ml_per_min, w.tourniquet, w.dressed))
        .collect();
    assert_eq!(wounds, [(0.0, true, true)]);
    sim.treat(medic, Treat::tourniquet_off(target, "leg_right", 0.0))
        .unwrap();
    run(&mut sim, 1, &mut log);
    // A tenth bleeds from tick 843 on, and that tick bled one of it (33.394 mL by its end);
    // the line runs from the 33.388 mL of tick 601.
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(33.394), Some(20.0), Some(843 + 308_990))
    );
    assert_eq!((6_300_000_000u64 - 120_200_000) / 20_000, 308_990);
}

#[test]
fn a_splint_raises_a_broken_limb_to_its_share_and_the_leg_carries_weight_again() {
    // A round through the femur at tick 1: the leg's function is gone, the body prone. The
    // splint (one half, 8 s) is asked for at tick 601 and done at the start of 1081.
    let (w, gun, target, medic) = field(
        vec![broken_bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Splint", Some(splint())), ("Splint", Some(splint()))],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    assert_eq!(names(&log), ["fracture", "hit", "bleeding"], "{log:?}");
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.0);
    assert!(limbs.is_broken(Limb::LegRight));
    assert!(!limbs.is_splinted(Limb::LegRight));
    assert_eq!(limbs.rise_ceiling(), Some(0.2));
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Prone);
    // Nothing to dress with a splint on a sound leg.
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("leg_left"), "Splint"),
        &["`treat.zone`", "works at 1.00", "nothing to splint"],
    );
    sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .unwrap();
    log.extend(sim.take_events());
    run(&mut sim, 480, &mut log);
    assert_eq!(sim.tick(), 1_081);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Splint,
            remove: false,
            down_at_tick: Some(31_501),
        }
    );
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.5);
    assert!(limbs.is_broken(Limb::LegRight), "the bone is not mended");
    assert!(limbs.is_splinted(Limb::LegRight));
    assert_eq!(limbs.splinted(), vec![Limb::LegRight]);
    assert_eq!(
        limbs.rise_ceiling(),
        None,
        "a splinted broken leg carries weight"
    );
    assert_eq!(
        sim.bleeding(target).unwrap().ml_per_min,
        200.0,
        "a splint stops no blood"
    );
    assert_eq!(carried(&sim, medic), ["Splint"], "one unit is used up");
    // Asked to stand, it gets up: a splinted leg is no broken leg to the rise.
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 1_200, &mut log);
    assert_eq!(
        sim.body(target).unwrap().posture.stance(),
        Stance::Stand,
        "{:?}",
        sim.body(target).unwrap().posture
    );
    // A limb that works at the share already has nothing to splint.
    sim.set_input(target, Input::default()).unwrap();
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("leg_right"), "Splint"),
        &["`treat.zone`", "works at 0.50", "nothing to splint"],
    );
}

#[test]
fn a_heal_restores_health_and_blood_at_its_rates_up_to_its_cap_on_the_right_tick() {
    // From 40 of 100 health, 10 a second, up to three quarters: 35 health is 210 ticks, so
    // the heal is spent at the start of tick 811 (asked for at 601), before the 10 s (600
    // ticks, to 1201) it may take. The blood: 100 mL/s gives back more than the thigh bleeds, so nothing is lost
    // from the first tick on; the line after it: 6,300,000,000 / 200,000 = 31,500 ticks after
    // 811: down in tick 32,311.
    assert_eq!(40.0 + 10.0 * 210.0 / 60.0, 75.0);
    let (w, gun, target, medic) = field_with(
        vec![bleeding_thigh()],
        blood(100.0, 40.0),
        WITHIN_REACH_M,
        &[],
        &[("Medkit", Some(medkit(Some(0.75))))],
        harmless(),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    assert_eq!(health(&sim, target), 40.0);
    sim.treat(medic, Treat::with_item(target, None, "Medkit"))
        .unwrap();
    log.extend(sim.take_events());
    let treating = sim.treating(target).unwrap();
    assert_eq!(
        (treating.done_at_tick, treating.zone.clone()),
        (1_201, String::new())
    );
    assert_eq!(names(&log), ["hit", "bleeding", "treating"], "{log:?}");
    // One tick on: a tick's worth of health, and nothing lost any more.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 602);
    assert_eq!(health(&sim, target), 40.0 + 10.0 / 60.0);
    assert_eq!(sim.pending_down(target), None, "the heal outruns the bleed");
    // 601 ticks of 200,000, less the tick of 6,000,000 the heal gave back at the start of
    // 602, plus the 200,000 tick 602 itself bled: 114,400,000, / 3600 = 31,777 µL.
    assert_eq!(
        (601 * 200_000 - 6_000_000 + 200_000) / TICKS_PER_MINUTE,
        31_777
    );
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 31.777);
    // By the start of tick 811: exactly the cap, spent, `treated` there.
    run(&mut sim, 209, &mut log);
    assert_eq!(sim.tick(), 811);
    assert_eq!(health(&sim, target), 75.0);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 811);
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: String::new(),
            kind: TreatKind::Heal,
            remove: false,
            down_at_tick: Some(32_311),
        }
    );
    assert!(sim.treating(target).is_none());
    // The tick 811 itself bled its 200,000 after the last of the blood came back at its
    // start: 0.055 mL by its end.
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 0.055);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
    assert!(carried(&sim, medic).is_empty());
    // The health stays at the cap, and the bleed's line is kept.
    run(&mut sim, 600, &mut log);
    assert_eq!(health(&sim, target), 75.0);
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 33.388);
    assert_eq!(sim.pending_down(target).map(|p| p.at_tick), Some(32_311));
}

#[test]
fn a_heal_never_goes_beyond_the_character_s_own_maximum() {
    // 95 of 100, 10 a second, no cap: 5 health is 30 ticks, and the health is 100, no more.
    let (w, gun, target, medic) = field_with(
        vec![bleeding_thigh()],
        blood(100.0, 95.0),
        WITHIN_REACH_M,
        &[],
        &[("Medkit", Some(medkit(None)))],
        harmless(),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::with_item(target, None, "Medkit"))
        .unwrap();
    run(&mut sim, 30, &mut log);
    assert_eq!(sim.tick(), 631);
    assert_eq!(health(&sim, target), 100.0);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 631);
    assert_eq!(
        treated[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: String::new(),
            kind: TreatKind::Heal,
            remove: false,
            // The heal gave the last of the blood back at the start of 631: the line runs
            // from nothing lost.
            down_at_tick: Some(631 + 31_500),
        }
    );
    // The tick 631 itself bled its 200,000 again: 0.055 mL by its end.
    assert_eq!(sim.bleeding(target).unwrap().lost_ml, 0.055);
    // A heal on a character at its maximum and with nothing lost is done at once.
    let (w, _gun, target, medic) = field(
        vec![],
        blood(100.0, 100.0),
        WITHIN_REACH_M,
        &[],
        &[("Medkit", Some(medkit(None)))],
    );
    let mut sim = Sim::new(w).unwrap();
    sim.treat(medic, Treat::with_item(target, None, "Medkit"))
        .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(health(&sim, target), 100.0);
    assert_eq!(of_kind(&log, "treated").len(), 2, "{:?}", names(&log));
}

#[test]
fn applying_is_interrupted_by_moving_firing_being_hit_and_losing_reach_and_the_progress_is_lost() {
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Dressing", Some(dressing()))],
    );
    // A gun that wounds the medic: a round at the thigh's height, through the whole body.
    let mut w = w;
    let medic_gun = add_gun(&mut w, [WITHIN_REACH_M, 0.0, 0.0], m855(0.2), THIGH_M);
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 10, &mut log);
    let treat = Treat::with_item(target, Some("leg_right"), "Dressing");
    // Every phase starts from a clear log: only what the phase's ticks say is looked at.
    // Moving: after 90 of the 240 ticks the medic is asked to walk: interrupted in that
    // tick, nothing applied, nothing used up.
    sim.treat(medic, treat.clone()).unwrap();
    sim.take_events();
    log.clear();
    run(&mut sim, 90, &mut log);
    assert_eq!(sim.treating(target).unwrap().progress(sim.tick()), 0.375);
    sim.set_input(
        medic,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(names(&log), ["treatment_interrupted"], "{log:?}");
    assert_eq!(
        log.last().unwrap().kind.clone(),
        EventKind::TreatmentInterrupted {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            reason: InterruptReason::Moved,
        }
    );
    assert_eq!(log.last().unwrap().tick, 101);
    assert!(sim.treating(target).is_none());
    assert!(sim.applying(medic).is_none());
    assert_eq!(sim.dressings(target).count(), 0);
    assert_eq!(carried(&sim, medic), ["Dressing"]);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
    // On the move it cannot start one either.
    refused(&mut sim, medic, treat.clone(), &["`entity`", "to move"]);
    // Stopped, it starts over: done at 101 + 240, not at 250.
    sim.set_input(medic, Input::default()).unwrap();
    sim.treat(medic, treat.clone()).unwrap();
    sim.take_events();
    log.clear();
    assert_eq!(sim.treating(target).unwrap().done_at_tick, 341);
    assert_eq!(sim.treating(target).unwrap().progress(101), 0.0);
    // Firing.
    run(&mut sim, 49, &mut log);
    assert_eq!(sim.tick(), 150);
    sim.set_input(
        medic,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(names(&log), ["treatment_interrupted"], "{log:?}");
    assert!(matches!(
        log.last().unwrap().kind,
        EventKind::TreatmentInterrupted {
            reason: InterruptReason::Fired,
            ..
        }
    ));
    refused(&mut sim, medic, treat.clone(), &["`entity`", "to fire"]);
    // Hit: a round through the medic in tick 202, after its `hit`.
    sim.set_input(medic, Input::default()).unwrap();
    sim.treat(medic, treat.clone()).unwrap();
    sim.take_events();
    log.clear();
    run(&mut sim, 50, &mut log);
    fire(&mut sim, medic_gun, 0.0);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 202);
    assert_eq!(
        names(&log),
        ["penetrate", "treatment_interrupted"],
        "{log:?}"
    );
    assert!(matches!(
        log.last().unwrap().kind,
        EventKind::TreatmentInterrupted {
            reason: InterruptReason::Hit,
            ..
        }
    ));
    assert!(health(&sim, medic) < 1000.0);
    // Reach: the treated walks off as soon as the dressing is asked for (it may move; only
    // the treater stands still): at 2 m/s its axis is out of the medic's 2 m after 1.32 m,
    // some 199 ticks, before the 240 of the application.
    sim.treat(medic, treat.clone()).unwrap();
    sim.take_events();
    log.clear();
    sim.set_input(
        target,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    let mut ended = None;
    for _ in 0..400 {
        run(&mut sim, 1, &mut log);
        if sim.treating(target).is_none() {
            ended = Some((sim.tick(), log.last().unwrap().clone()));
            break;
        }
    }
    let (tick, last) = ended.expect("the application ends when the target is out of reach");
    assert!(tick > 202 && tick < 442, "{tick}");
    assert_eq!(
        last.kind,
        EventKind::TreatmentInterrupted {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            reason: InterruptReason::Reach,
        }
    );
    assert_eq!(last.tick, tick);
    // Nothing was ever applied, and the dressing is still carried.
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(carried(&sim, medic), ["Dressing"]);
    assert_eq!(sim.dressings(target).count(), 0);
}

/// A body prone by will (no fall behind it) is reached along its length: a medic standing
/// beside its back, beyond its head end, farther from its feet than it reaches, dresses its
/// leg. Before 2026-12-28 such a body was the upright extent at its feet, and the medic was
/// told to come within reach of a body it stood by.
#[test]
fn a_medic_reaches_a_body_that_is_prone_along_its_length() {
    // The play: the target at [0, 0, -10], its thigh bleeding from a round; it lies down by
    // will, facing north, so it lies from z = -10 to z = -11.2; the medic stands at
    // (medic_x, 0, -12.1), past its head end. Returns what treating said and what happened.
    let play = |medic_x: f64| {
        let (mut w, gun, target, medic) = field(
            vec![bleeding_thigh()],
            blood(1000.0, 1000.0),
            WITHIN_REACH_M,
            &[],
            &[("Dressing", Some(dressing()))],
        );
        let mut next = w.clone();
        next.entity_mut(medic).unwrap().position = [medic_x, 0.0, -12.1];
        w = next;
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        assert_eq!(of_kind(&log, "hit").len(), 1, "{:?}", names(&log));
        assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
        assert!(!sim.world().entity(target).unwrap().is_down());
        sim.set_input(
            target,
            Input {
                stance: Stance::Prone,
                stance_height: 1.0,
                yaw_deg: 0.0,
                ..Input::default()
            },
        )
        .unwrap();
        run(&mut sim, 240, &mut log);
        assert!(sim.posture(target).unwrap().lying() > 0.999);
        assert!(!sim.world().entity(target).unwrap().is_down());
        assert_eq!(pos(&sim, target), [0.0, 0.0, -10.0], "it crept lying down");
        log.clear();
        let outcome = sim
            .treat(
                medic,
                Treat::with_item(target, Some("leg_right"), "Dressing"),
            )
            .map_err(|e| e.to_string());
        run(&mut sim, 240, &mut log);
        (
            outcome,
            of_kind(&log, "treated").len(),
            sim.dressings(target).next().map(str::to_owned),
        )
    };
    // 1.84 m from its back, 2.83 m from its feet: dressed.
    let (outcome, treated, dressings) = play(0.6);
    outcome.unwrap_or_else(|e| panic!("the medic stands by the body: {e}"));
    assert_eq!(treated, 1);
    assert_eq!(dressings.as_deref(), Some("leg_right"));
    // 2.58 m from its back too: out of reach, and it says so.
    let (outcome, treated, dressings) = play(1.9);
    let msg = outcome.expect_err("out of reach");
    assert!(
        msg.contains("m from the eye of entity") && msg.contains("come within reach"),
        "{msg}"
    );
    assert_eq!((treated, dressings), (0, None));
}

#[test]
fn another_character_treats_a_prone_wounded_target_within_reach_and_out_of_reach_it_is_refused() {
    // The round breaks the target's leg: it lies on the ground, alive (its health is not 0)
    // and bleeding.
    let play = |medic_x: f64| {
        let (w, gun, target, medic) = field(
            vec![broken_bleeding_thigh()],
            blood(1000.0, 1000.0),
            medic_x,
            &[],
            &[("Dressing", Some(dressing()))],
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Prone);
        assert!(!sim.world().entity(target).unwrap().is_down());
        let outcome = sim
            .treat(
                medic,
                Treat::with_item(target, Some("leg_right"), "Dressing"),
            )
            .map_err(|e| e.to_string());
        run(&mut sim, 240, &mut log);
        (sim, outcome, of_kind(&log, "treated").len(), target)
    };
    // Within reach: the prone target is dressed.
    let (sim, outcome, treated, target) = play(WITHIN_REACH_M);
    outcome.unwrap();
    assert_eq!(treated, 1);
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 20.0);
    // Out of reach: refused with a sentence, and nothing changes.
    let (_sim, outcome, treated, _target) = play(OUT_OF_REACH_M);
    let msg = outcome.expect_err("out of reach");
    assert!(
        msg.contains("`treat.target`")
            && msg.contains("3.50 m from the eye")
            && msg.contains("reach"),
        "{msg}"
    );
    assert_eq!(treated, 0);
    // Self-aid needs no reach: the prone target dresses its own leg out of its own kit.
    let mut w = range();
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(0.2), THIGH_M);
    let kit = add_item(&mut w, "Dressing", Some(dressing()));
    let target = add_body(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![broken_bleeding_thigh()],
        blood(1000.0, 1000.0),
        &[kit],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(
        target,
        Treat::with_item(target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    run(&mut sim, 240, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 20.0);
}

#[test]
fn a_dressing_for_a_junction_dresses_a_junctional_zone_where_a_limb_s_does_not_go() {
    // The pelvis, marked `junctional`, bleeds 300 mL/min from a round in tick 1.
    let pelvis = default_zone("pelvis", |z| {
        z.junctional = true;
        z.bleed_ml_per_min = Some(300.0);
    });
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(0.2), PELVIS_M);
    let limb_only = add_item(
        &mut w,
        "LimbDressing",
        Some(Treatment {
            applies_to: Some(vec![TreatSite::Limb]),
            ..dressing()
        }),
    );
    let truncal = add_item(
        &mut w,
        "TruncalDressing",
        Some(Treatment {
            applies_to: Some(vec![TreatSite::Truncal]),
            ..dressing()
        }),
    );
    let junctional = add_item(
        &mut w,
        "JunctionalDressing",
        Some(Treatment {
            applies_to: Some(vec![TreatSite::Junctional]),
            stop_share: Some(1.0),
            duration_s: 2.0,
            ..dressing()
        }),
    );
    let target = add_body(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![pelvis],
        blood(1000.0, 1000.0),
        &[],
    );
    let medic = add_body(
        &mut w,
        "Medic",
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, 1000.0),
        &[limb_only, truncal, junctional],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    let [hit] = of_kind(&log, "hit")[..] else {
        panic!("{log:?}")
    };
    assert!(
        matches!(&hit.kind, EventKind::Hit { zone: Some(z), .. } if z == "pelvis"),
        "{hit:?}"
    );
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(50.083), Some(300.0), Some(21_001))
    );
    assert_eq!(1 + 1_750_000u64 * 3_600 / 300_000, 21_001);
    assert_eq!(601 * 300_000 / TICKS_PER_MINUTE, 50_083);
    // A limb's dressing does not go on a junction; nor does one for the trunk.
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("pelvis"), "LimbDressing"),
        &[
            "`treat.zone`",
            "pelvis",
            "a junction's",
            "limb zones only",
            "leg_left",
        ],
    );
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("pelvis"), "TruncalDressing"),
        &[
            "`treat.zone`",
            "pelvis",
            "a junction's",
            "truncal zones only",
        ],
    );
    // A tourniquet does not reach a junction either, as it never reached the trunk.
    refused(
        &mut sim,
        medic,
        Treat::tourniquet(target, "pelvis", 5.0),
        &[
            "`treat.zone`",
            "pelvis",
            "a tourniquet goes on limb zones only",
        ],
    );
    // One for junctions does, and stops it whole: nothing bleeds, no down to wait for.
    sim.treat(
        medic,
        Treat::with_item(target, Some("pelvis"), "JunctionalDressing"),
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(
        of_kind(&log, "treated")[0].kind.clone(),
        EventKind::Treated {
            who: medic,
            target,
            zone: "pelvis".into(),
            kind: TreatKind::Dressing,
            remove: false,
            down_at_tick: None,
        }
    );
    // Done at the start of 721: ticks 1 to 720 bled, 720 * 300,000 = 216,000,000, / 3600 =
    // 60,000 µL.
    assert_eq!(sim.tick(), 721);
    assert_eq!(bleeding_of(&sim, target), (Some(60.0), Some(0.0), None));
    assert_eq!(carried(&sim, medic), ["LimbDressing", "TruncalDressing"]);
}

#[test]
fn a_truncal_dressing_goes_on_the_abdomen() {
    let gut = default_zone("abdomen", |z| z.bleed_ml_per_min = Some(250.0));
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(0.25), ABDOMEN_M);
    let item = add_item(&mut w, "Dressing", Some(dressing()));
    let target = add_body(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![gut],
        blood(1000.0, 1000.0),
        &[],
    );
    let medic = add_body(
        &mut w,
        "Medic",
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, 1000.0),
        &[item],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::with_item(target, Some("abdomen"), "Dressing"))
        .unwrap();
    run(&mut sim, 240, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 25.0);
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["abdomen"]);
}

#[test]
fn what_is_refused_names_the_field_or_the_item_and_changes_nothing() {
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Dressing", Some(dressing())), ("Rounds", None)],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 1, &mut log);
    // The forms of the treat: an item and a kind both, an item and seconds, seconds without
    // a kind, a kind without seconds, nothing at all, a removal with an item, a removal
    // without the kind.
    refused(
        &mut sim,
        medic,
        Treat {
            target,
            zone: Some("leg_right".into()),
            item: Some("Dressing".into()),
            kind: Some(TreatKind::Tourniquet),
            duration_s: Some(5.0),
            remove: false,
        },
        &["`treat` names an item", "`treat.kind`"],
    );
    refused(
        &mut sim,
        medic,
        Treat {
            duration_s: Some(5.0),
            ..Treat::with_item(target, Some("leg_right"), "Dressing")
        },
        &["`treat` names an item", "`treat.duration_s`"],
    );
    refused(
        &mut sim,
        medic,
        Treat {
            target,
            zone: Some("leg_right".into()),
            item: None,
            kind: None,
            duration_s: Some(5.0),
            remove: false,
        },
        &["`treat.duration_s`", "without `treat.kind`"],
    );
    // A kind without its seconds is the carried item of that kind (2026-12-30,
    // `docs/design/ballistics.md`, *Treatment by one key*): the medic carries no tourniquet.
    refused(
        &mut sim,
        medic,
        Treat {
            duration_s: None,
            ..Treat::tourniquet(target, "leg_right", 5.0)
        },
        &[
            "`treat.kind` is tourniquet without `treat.item`",
            "carries no tourniquet",
            "`treat.duration_s`",
        ],
    );
    // Nothing named is the rule's (2026-12-30, `docs/design/ballistics.md`, *Treatment by
    // one key*): the dressing on the thigh that bleeds. It starts a treatment, so it is
    // shown last, after the refusals that change nothing.
    let by_default = Treat {
        target,
        zone: None,
        item: None,
        kind: None,
        duration_s: None,
        remove: false,
    };
    refused(
        &mut sim,
        medic,
        Treat {
            remove: true,
            ..Treat::with_item(target, Some("leg_right"), "Dressing")
        },
        &["`treat.remove`", "`treat.item`"],
    );
    refused(
        &mut sim,
        medic,
        Treat {
            target,
            zone: Some("leg_right".into()),
            item: None,
            kind: None,
            duration_s: None,
            remove: true,
        },
        &["`treat.remove`", "`treat.kind`", "tourniquet"],
    );
    // A kind but a tourniquet: its numbers are an item's.
    refused(
        &mut sim,
        medic,
        Treat {
            kind: Some(TreatKind::Dressing),
            ..Treat::tourniquet(target, "leg_right", 5.0)
        },
        &["`treat.kind` is dressing", "`treat.item`"],
    );
    refused(
        &mut sim,
        medic,
        Treat {
            kind: Some(TreatKind::Heal),
            ..Treat::tourniquet(target, "leg_right", 5.0)
        },
        &["`treat.kind` is heal", "`treat.item`"],
    );
    // An item the medic does not carry (what it does carry is named), and one that is no
    // treatment.
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("leg_right"), "Bandage"),
        &["`treat.item` is \"Bandage\"", "Dressing"],
    );
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, Some("leg_right"), "Rounds"),
        &["`treat.item` is \"Rounds\"", "no `treatment` component"],
    );
    // A zone for a heal, none for a dressing, one the target does not have; a removal where
    // no tourniquet is on.
    let mut w = range();
    let kit = add_item(&mut w, "Medkit", Some(medkit(None)));
    let gun = add_gun(&mut w, [THIGH_X_M, 0.0, 0.0], m855(0.2), THIGH_M);
    let target = add_body(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![bleeding_thigh()],
        blood(100.0, 100.0),
        &[],
    );
    let medic = add_body(
        &mut w,
        "Medic",
        [WITHIN_REACH_M, 0.0, -10.0],
        vec![],
        blood(1000.0, 1000.0),
        &[kit],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 1, &mut log);
    refused(
        &mut sim,
        medic,
        Treat {
            zone: Some("leg_right".into()),
            ..Treat::with_item(target, None, "Medkit")
        },
        &[
            "`treat.zone` is \"leg_right\"",
            "a heal is for the whole body",
        ],
    );
    refused(
        &mut sim,
        medic,
        Treat::with_item(target, None, "Dressing"),
        &["`treat.item` is \"Dressing\"", "Medkit"],
    );
    refused(
        &mut sim,
        medic,
        Treat::tourniquet_off(target, "leg_right", 5.0),
        &["`treat.zone`", "has no tourniquet on"],
    );
    refused(
        &mut sim,
        medic,
        Treat::tourniquet(target, "foot", 5.0),
        &["`treat.zone` is \"foot\"", "leg_right"],
    );
    // And nothing named runs, on a field of its own (the rows above used the medic's
    // dressing up): the dressing goes on the thigh that bleeds.
    let (w, gun, target, medic) = field(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        WITHIN_REACH_M,
        &[],
        &[("Dressing", Some(dressing())), ("Rounds", None)],
    );
    let mut fresh = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut fresh, gun, 0.0);
    run(&mut fresh, 1, &mut log);
    fresh
        .treat(
            medic,
            Treat {
                target,
                ..by_default
            },
        )
        .unwrap();
    let treating = fresh
        .treating(target)
        .expect("the dressing is being applied");
    assert_eq!(treating.kind, TreatKind::Dressing);
    assert_eq!(treating.zone, "leg_right");
}

#[test]
fn the_same_inputs_give_the_same_events_and_hashes_and_a_treated_world_hashes_apart() {
    fn world() -> (World, EntityId, EntityId, EntityId) {
        field(
            vec![broken_bleeding_thigh()],
            blood(100.0, 90.0),
            WITHIN_REACH_M,
            &[],
            &[("Splint", Some(splint())), ("Medkit", Some(medkit(None)))],
        )
    }
    // The thigh is broken and bleeds from tick 1; at tick 601 the medic splints the leg
    // (8 s) and at tick 1200 a medkit (10 s) when `treat`.
    let play = |treat: bool| {
        let (w, gun, target, medic) = world();
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        let mut hashes: Vec<u64> = Vec::new();
        fire(&mut sim, gun, 0.0);
        for i in 0..3_000u64 {
            if i == 601 && treat {
                sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
                    .unwrap();
            }
            if i == 1_200 && treat {
                sim.treat(medic, Treat::with_item(target, None, "Medkit"))
                    .unwrap();
            }
            sim.step(1);
            log.extend(sim.take_events());
            hashes.push(sim.state_hash());
        }
        (log, hashes, bleeding_of(&sim, target), health(&sim, target))
    };
    let (log, hashes, bled, h) = play(true);
    assert_eq!(
        names(&log),
        [
            "fracture", "hit", "bleeding", "treating", "treated", "treating", "treated",
        ],
        "{log:?}"
    );
    assert_eq!(h, 100.0, "the medkit filled the health");
    assert_eq!(bled.1, Some(200.0), "nothing dressed here");
    // Twice the same: the same events, the same hash at every tick.
    let (log_again, hashes_again, bled_again, h_again) = play(true);
    assert_eq!(log_again, log);
    assert_eq!(hashes_again, hashes);
    assert_eq!((bled_again, h_again), (bled, h));
    // Without the treatments the world is the same through tick 601 and another one from the
    // first tick the splint is applied in, and still another with only the marks left.
    let (log_plain, hashes_plain, _, h_plain) = play(false);
    assert_eq!(
        names(&log_plain),
        ["fracture", "hit", "bleeding"],
        "{log_plain:?}"
    );
    assert_eq!(hashes_plain[600], hashes[600], "tick 601");
    assert_ne!(hashes_plain[601], hashes[601], "tick 602: the application");
    assert_ne!(hashes_plain[1_200], hashes[1_200], "tick 1201: the splint");
    assert_ne!(hashes_plain[2_999], hashes[2_999], "tick 3000");
    assert!(h_plain < 50.0, "{h_plain}");
}

#[test]
fn a_treatment_with_an_item_takes_the_access_time_of_its_slot_first_and_then_its_own() {
    // The kit's slot takes 1.5 s to get an item out of (90 ticks) and the dressing 4 s (240
    // ticks): asked for at tick 601, the item is out of the slot at the start of tick 691 and
    // the dressing done at the start of 931. The thigh bleeds its 200 mL/min until then: by
    // the end of tick 930, 930 * 200,000 = 186,000,000 were lost, and at the 20 mL/min that
    // goes on, (6,300,000,000 - 186,000,000) / 20,000 = 305,700 ticks: down in tick 306,631.
    assert_eq!(Treat::ticks_of(1.5), 90);
    assert_eq!(90 + 240, 330);
    assert_eq!((6_300_000_000u64 - 930 * 200_000) / 20_000, 305_700);
    let play = || {
        let (w, gun, target, medic, kit) = field_slot(
            vec![bleeding_thigh()],
            blood(1000.0, 1000.0),
            &[("Dressing", Some(dressing()))],
            vec![kit_slot(1.5)],
        );
        let dressing = kit[0];
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        let mut hashes: Vec<u64> = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        sim.treat(
            medic,
            Treat::with_item(target, Some("leg_right"), "Dressing"),
        )
        .unwrap();
        log.extend(sim.take_events());
        let treating = sim.treating(target).unwrap();
        assert_eq!(treating.started_tick, 601);
        assert_eq!(
            treating.done_at_tick, 931,
            "1.5 s to get the dressing out of the kit, then its 4 s"
        );
        // Out of the kit at the start of 691; 5.5 s until it is done, the first 1.5 in the slot.
        assert_eq!(treating.out_at_tick, 691);
        assert_eq!(treating.phase(601), TreatPhase::Access);
        assert_eq!(treating.phase(690), TreatPhase::Access);
        assert_eq!(treating.phase(691), TreatPhase::Application);
        assert_eq!(treating.left_s(601), 5.5);
        assert_eq!(treating.left_s(690), 241.0 / 60.0);
        assert_eq!(treating.left_s(691), 4.0);
        assert_eq!(treating.left_s(930), 1.0 / 60.0);
        assert_eq!(treating.progress(601), 0.0);
        assert_eq!(sim.applying(medic), Some(treating));
        hashes.push(sim.state_hash());
        // The access part: 90 ticks. Nothing is applied and nothing is used.
        run(&mut sim, 89, &mut log);
        assert_eq!(sim.tick(), 690);
        hashes.push(sim.state_hash());
        let treating = sim.treating(target).unwrap();
        assert_eq!(treating.phase(sim.tick()), TreatPhase::Access);
        assert_eq!(treating.out_at_tick, 691);
        // By the end of tick 690, 89 of the 330 ticks are gone, 241 are left.
        assert_eq!(treating.progress(sim.tick()), 89.0 / 330.0);
        assert_eq!(treating.left_s(sim.tick()), 4.0 + 1.0 / 60.0);
        assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
        assert_eq!(carried(&sim, medic), ["Dressing"]);
        assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
        run(&mut sim, 1, &mut log);
        assert_eq!(sim.tick(), 691);
        hashes.push(sim.state_hash());
        // The dressing is out of the kit, and is used up when it is done, not when it is out.
        let treating = sim.treating(target).unwrap();
        assert_eq!(
            (treating.phase(sim.tick()), treating.out_at_tick),
            (TreatPhase::Application, 691)
        );
        assert_eq!(treating.left_s(sim.tick()), 4.0);
        assert_eq!(
            carried(&sim, medic),
            ["Dressing"],
            "used up when it is done, not when it is out"
        );
        assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 200.0);
        // The application: its 240 ticks from there.
        run(&mut sim, 239, &mut log);
        assert_eq!(sim.tick(), 930);
        assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
        assert_eq!(sim.bleeding(target).unwrap().lost_ml, 51.666);
        run(&mut sim, 1, &mut log);
        assert_eq!(sim.tick(), 931);
        hashes.push(sim.state_hash());
        let treated = of_kind(&log, "treated");
        assert_eq!(treated.len(), 1, "{:?}", names(&log));
        assert_eq!(treated[0].tick, 931);
        assert_eq!(
            treated[0].kind.clone(),
            EventKind::Treated {
                who: medic,
                target,
                zone: "leg_right".into(),
                kind: TreatKind::Dressing,
                remove: false,
                down_at_tick: Some(306_631),
            }
        );
        assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
        assert!(sim.treating(target).is_none());
        assert!(carried(&sim, medic).is_empty(), "one unit is used up");
        assert!(sim.world().entity(dressing).is_none());
        (log, hashes)
    };
    let (log, hashes) = play();
    assert_eq!(
        names(&log),
        ["hit", "bleeding", "treating", "treated"],
        "{log:?}"
    );
    // Twice the same: the same events, the same hash at every tick asked.
    let (log_again, hashes_again) = play();
    assert_eq!(log_again, log);
    assert_eq!(hashes_again, hashes, "the same inputs give the same hashes");
}

#[test]
fn an_item_in_a_slot_without_access_s_takes_the_time_it_always_took() {
    // A slot that does not say `access_s`, and one that says 0: the application's own time,
    // as before the access part existed (done at the start of 601 + 240).
    for slot in [Slot::named("kit"), kit_slot(0.0)] {
        let (w, gun, target, medic, _kit) = field_slot(
            vec![bleeding_thigh()],
            blood(1000.0, 1000.0),
            &[("Dressing", Some(dressing()))],
            vec![slot],
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        sim.treat(
            medic,
            Treat::with_item(target, Some("leg_right"), "Dressing"),
        )
        .unwrap();
        let treating = sim.treating(target).unwrap();
        assert_eq!(
            (
                treating.started_tick,
                treating.out_at_tick,
                treating.done_at_tick
            ),
            (601, 601, 841),
            "out of the kit at once: {treating:?}"
        );
        assert_eq!(treating.phase(601), TreatPhase::Application);
        assert_eq!(treating.left_s(601), 4.0);
        run(&mut sim, 240, &mut log);
        let treated = of_kind(&log, "treated");
        assert_eq!(treated.len(), 1, "{:?}", names(&log));
        assert_eq!(treated[0].tick, 841);
        assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 20.0);
    }
    // A tourniquet by kind has no item to get out: its seconds are all there is.
    let (w, gun, target, medic, _kit) = field_slot(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        &[],
        vec![kit_slot(2.0)],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::tourniquet(target, "leg_right", 5.0))
        .unwrap();
    let treating = sim.treating(target).unwrap();
    assert_eq!(
        (
            treating.started_tick,
            treating.out_at_tick,
            treating.done_at_tick
        ),
        (601, 601, 901),
        "{treating:?}"
    );
    assert_eq!(treating.phase(601), TreatPhase::Application);
    assert_eq!(treating.left_s(601), 5.0);
}

#[test]
fn an_application_interrupted_while_the_item_is_in_its_slot_uses_nothing_and_leaves_the_wound() {
    // The kit's slot takes 2 s (120 ticks). After 60 of them the medic is asked to walk:
    // interrupted in that tick, as ever; the dressing is still in the kit, the wound is as it
    // was and the down tick has not moved.
    let (w, gun, target, medic, _kit) = field_slot(
        vec![bleeding_thigh()],
        blood(1000.0, 1000.0),
        &[("Dressing", Some(dressing()))],
        vec![kit_slot(2.0)],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    fire(&mut sim, gun, 0.0);
    run(&mut sim, 601, &mut log);
    sim.treat(
        medic,
        Treat::with_item(target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    sim.take_events();
    log.clear();
    run(&mut sim, 60, &mut log);
    assert_eq!(sim.tick(), 661);
    // The access part: 60 of its 120 ticks gone, 60 of the 420 of the whole (2 s + 4 s).
    let treating = sim.treating(target).unwrap();
    assert_eq!(
        (treating.out_at_tick, treating.done_at_tick),
        (721, 961),
        "{treating:?}"
    );
    assert_eq!(treating.phase(sim.tick()), TreatPhase::Access);
    assert_eq!(treating.progress(sim.tick()), 60.0 / 360.0);
    sim.set_input(
        medic,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(names(&log), ["treatment_interrupted"], "{log:?}");
    assert_eq!(
        log.last().unwrap().kind.clone(),
        EventKind::TreatmentInterrupted {
            who: medic,
            target,
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            reason: InterruptReason::Moved,
        }
    );
    assert_eq!(log.last().unwrap().tick, 662);
    assert!(sim.treating(target).is_none() && sim.applying(medic).is_none());
    assert_eq!(carried(&sim, medic), ["Dressing"], "nothing is used up");
    assert_eq!(sim.dressings(target).count(), 0);
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(36.777), Some(200.0), Some(31_501))
    );
    assert_eq!(662 * 200_000 / TICKS_PER_MINUTE, 36_777);
    // Stopped, it starts over from the beginning: the access part too.
    sim.set_input(medic, Input::default()).unwrap();
    sim.treat(
        medic,
        Treat::with_item(target, Some("leg_right"), "Dressing"),
    )
    .unwrap();
    assert_eq!(sim.treating(target).unwrap().done_at_tick, 662 + 120 + 240);
    assert_eq!(
        sim.treating(target).unwrap().phase(662),
        TreatPhase::Access,
        "from the beginning: the access part too"
    );
    run(&mut sim, 359, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(carried(&sim, medic), ["Dressing"]);
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    assert!(carried(&sim, medic).is_empty());
    assert_eq!(sim.bleeding(target).unwrap().ml_per_min, 20.0);
}

#[test]
fn the_item_gone_before_the_treater_got_it_out_ends_the_application_and_nothing_is_used() {
    // The kit's slot takes 2 s (120 ticks) to get an item out of. Halfway, a change of the
    // running world does something with the dressing.
    let start = || {
        let (w, gun, target, medic, kit) = field_slot(
            vec![bleeding_thigh()],
            blood(1000.0, 1000.0),
            &[("Dressing", Some(dressing()))],
            vec![kit_slot(2.0), Slot::named("pocket")],
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        sim.treat(
            medic,
            Treat::with_item(target, Some("leg_right"), "Dressing"),
        )
        .unwrap();
        sim.take_events();
        log.clear();
        (sim, target, medic, kit[0], log)
    };
    let dropped = |tick: u64, target: EntityId, medic: EntityId| {
        serde_json::json!({"tick": tick, "event": "treatment_dropped", "who": medic.0,
            "target": target.0, "zone": "leg_right", "kind": "dressing",
            "reason": "item"})
    };
    // Taken out of the kit, to the ground: dropped at once, between the ticks, and nothing is
    // used: the change is kept and the wound is as it was.
    let (mut sim, target, medic, dressing, mut log) = start();
    run(&mut sim, 60, &mut log);
    assert_eq!(sim.tick(), 661);
    let mut changed = sim.world().clone();
    changed.unstow(dressing);
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(
        serde_json::to_value(&gone[0]).unwrap(),
        dropped(661, target, medic),
        "{gone:?}"
    );
    assert!(sim.treating(target).is_none() && sim.applying(medic).is_none());
    assert!(
        sim.world().inside(dressing).is_none(),
        "the change is kept: the dressing is out of the kit"
    );
    assert_eq!(
        sim.world().entity(dressing).unwrap().item().unwrap().count,
        1
    );
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    run(&mut sim, 400, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(sim.dressings(target).count(), 0);
    assert_eq!(
        bleeding_of(&sim, target),
        (Some(58.944), Some(200.0), Some(31_501))
    );
    assert_eq!(1_061 * 200_000 / TICKS_PER_MINUTE, 58_944);

    // Removed from the running world: the same.
    let (mut sim, target, medic, dressing, mut log) = start();
    run(&mut sim, 30, &mut log);
    let mut changed = sim.world().clone();
    changed.remove_entity(dressing);
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(
        serde_json::to_value(&gone[0]).unwrap(),
        dropped(631, target, medic),
        "{gone:?}"
    );
    assert!(sim.treating(target).is_none());
    assert!(sim.world().entity(dressing).is_none());
    run(&mut sim, 400, &mut log);
    assert!(of_kind(&log, "treated").is_empty(), "{:?}", names(&log));
    assert_eq!(sim.dressings(target).count(), 0);

    // Put in another slot of what the treater carries meanwhile: it reaches into the slot the
    // dressing was found in, and finds nothing there.
    let (mut sim, target, medic, dressing, _log) = start();
    let mut changed = sim.world().clone();
    changed.unstow(dressing);
    changed.stow(dressing, medic, "pocket").unwrap();
    sim.replace_world(changed).unwrap();
    let gone = sim.take_events();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert_eq!(
        serde_json::to_value(&gone[0]).unwrap(),
        dropped(601, target, medic),
        "{gone:?}"
    );
    assert!(sim.treating(target).is_none());
    assert_eq!(carried(&sim, medic), ["Dressing"], "nothing is used up");

    // Out of the kit (the start of tick 721), the application goes on whatever the document
    // does with the item: removed in tick 722, the dressing is none the less done at 961.
    let (mut sim, target, _medic, dressing, mut log) = start();
    run(&mut sim, 121, &mut log);
    assert_eq!(sim.tick(), 722);
    let mut changed = sim.world().clone();
    changed.remove_entity(dressing);
    sim.replace_world(changed).unwrap();
    assert!(sim.take_events().is_empty());
    run(&mut sim, 239, &mut log);
    assert_eq!(sim.tick(), 961);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 961);
    assert_eq!(sim.dressings(target).collect::<Vec<_>>(), ["leg_right"]);
}

#[test]
fn a_heal_with_an_item_restores_nothing_until_the_item_is_out_of_its_slot() {
    // From 40 of 100 health, a medkit of 10 a second (no cap) in a slot that takes 1.5 s (90
    // ticks) to get it out of: nothing moves for 90 ticks, then 6 s of it (360 ticks) bring
    // the health to 100 at the start of tick 601 + 90 + 360 = 1051, where the heal is done,
    // before the 10 s (to 1291) it may take.
    let (w, _gun, target, medic, _kit) = field_slot(
        vec![],
        blood(100.0, 40.0),
        &[("Medkit", Some(medkit(None)))],
        vec![kit_slot(1.5)],
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::with_item(target, None, "Medkit"))
        .unwrap();
    log.extend(sim.take_events());
    assert_eq!(
        sim.treating(target).unwrap().done_at_tick,
        1_291,
        "1.5 s to get the medkit out, then its 10 s"
    );
    run(&mut sim, 45, &mut log);
    assert_eq!(
        health(&sim, target),
        40.0,
        "the medkit is not out of its slot yet"
    );
    run(&mut sim, 45, &mut log);
    assert_eq!(sim.tick(), 691);
    assert_eq!(
        health(&sim, target),
        40.0,
        "out at the start of this tick: its first tick of healing is the next"
    );
    run(&mut sim, 360, &mut log);
    assert_eq!(sim.tick(), 1_051);
    assert_eq!(health(&sim, target), 100.0);
    let treated = of_kind(&log, "treated");
    assert_eq!(treated.len(), 1, "{:?}", names(&log));
    assert_eq!(treated[0].tick, 1_051);
    assert!(carried(&sim, medic).is_empty());
    // Without the access part, as ever: the first tick's worth at the start of 602.
    let (w, _gun, target, medic, _kit) = field_slot(
        vec![],
        blood(100.0, 40.0),
        &[("Medkit", Some(medkit(None)))],
        vec![Slot::named("kit")],
    );
    let mut sim = Sim::new(w).unwrap();
    run(&mut sim, 601, &mut log);
    sim.treat(medic, Treat::with_item(target, None, "Medkit"))
        .unwrap();
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 602);
    assert_eq!(health(&sim, target), 40.0 + 10.0 / 60.0);
}

#[test]
fn a_world_whose_slot_has_no_access_s_hashes_as_it_did() {
    // The hash of a dressing asked for at tick 601 out of a slot without `access_s`, right
    // after (the application in progress is in the hash) and at tick 700, 99 ticks into it:
    // pinned on 2026-12-09 on the code before the access part was built (run 48286627750,
    // which printed them failing), so that part is in the hash only where a slot says
    // `access_s`: a slot that says 0 hashes the same, one that says 1.5 hashes apart.
    let play = |slot: Slot| {
        let (w, gun, target, medic, _kit) = field_slot(
            vec![bleeding_thigh()],
            blood(1000.0, 1000.0),
            &[("Dressing", Some(dressing()))],
            vec![slot],
        );
        let mut sim = Sim::new(w).unwrap();
        let mut log = Vec::new();
        fire(&mut sim, gun, 0.0);
        run(&mut sim, 601, &mut log);
        sim.treat(
            medic,
            Treat::with_item(target, Some("leg_right"), "Dressing"),
        )
        .unwrap();
        sim.take_events();
        let at_601 = sim.state_hash();
        run(&mut sim, 99, &mut log);
        (at_601, sim.state_hash())
    };
    let pinned = (7_262_865_719_823_275_662, 7_118_408_031_084_794_927);
    assert_eq!(
        play(Slot::named("kit")),
        pinned,
        "a slot without `access_s`, at tick 601 and at tick 700"
    );
    assert_eq!(play(kit_slot(0.0)), pinned, "a slot that says `access_s` 0");
    let with_access = play(kit_slot(1.5));
    assert_ne!(with_access, pinned, "the access part is in the hash");
}

#[test]
fn the_events_are_written_as_documented() {
    let json = |kind: EventKind| serde_json::to_value(Event { tick: 1, kind }).unwrap();
    assert_eq!(
        json(EventKind::Treating {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            done_at_tick: 241,
        }),
        serde_json::json!({"tick": 1, "event": "treating", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "dressing", "done_at_tick": 241})
    );
    assert_eq!(
        json(EventKind::Treating {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: true,
            done_at_tick: 1_801,
        }),
        serde_json::json!({"tick": 1, "event": "treating", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "done_at_tick": 1801, "remove": true})
    );
    assert_eq!(
        json(EventKind::Treated {
            who: EntityId(5),
            target: EntityId(7),
            zone: String::new(),
            kind: TreatKind::Heal,
            remove: false,
            down_at_tick: Some(811),
        }),
        serde_json::json!({"tick": 1, "event": "treated", "who": 5, "target": 7,
            "zone": "", "kind": "heal", "down_at_tick": 811})
    );
    assert_eq!(
        json(EventKind::Treated {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: true,
            down_at_tick: Some(34_500),
        }),
        serde_json::json!({"tick": 1, "event": "treated", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "down_at_tick": 34500, "remove": true})
    );
    for (reason, text) in [
        (InterruptReason::Moved, "moved"),
        (InterruptReason::Fired, "fired"),
        (InterruptReason::Hit, "hit"),
        (InterruptReason::Reach, "reach"),
    ] {
        assert_eq!(
            json(EventKind::TreatmentInterrupted {
                who: EntityId(5),
                target: EntityId(7),
                zone: "leg_right".into(),
                kind: TreatKind::Dressing,
                remove: false,
                reason,
            }),
            serde_json::json!({"tick": 1, "event": "treatment_interrupted", "who": 5,
                "target": 7, "zone": "leg_right", "kind": "dressing", "reason": text})
        );
    }
    assert_eq!(
        json(EventKind::TreatmentDropped {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Tourniquet,
            remove: true,
            reason: gamecraft_sim::DropReason::Replaced,
        }),
        serde_json::json!({"tick": 1, "event": "treatment_dropped", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "tourniquet", "reason": "replaced", "remove": true})
    );
    // The item gone from its slot before the treater got it out (since 2026-12-09).
    assert_eq!(
        json(EventKind::TreatmentDropped {
            who: EntityId(5),
            target: EntityId(7),
            zone: "leg_right".into(),
            kind: TreatKind::Dressing,
            remove: false,
            reason: gamecraft_sim::DropReason::Item,
        }),
        serde_json::json!({"tick": 1, "event": "treatment_dropped", "who": 5, "target": 7,
            "zone": "leg_right", "kind": "dressing", "reason": "item"})
    );
}
