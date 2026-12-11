//! Ischaemia (`docs/design/ballistics.md`, *Treatment and healing*): the cost of a tourniquet
//! left on. A limb's zone says, in its `ischaemia` block, how long the limb is without blood
//! before it loses function and before it is lost for good. While a tourniquet is on a zone of
//! the limb the simulation counts the ticks, in whole numbers, and the ticks add up over the
//! tourniquets on that limb; the limb's function is a closed form of the count, and what its
//! wounds cost it is kept apart from it. Without the block nothing changes. The same inputs
//! give the same events and hashes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, Input, Sim, Stance, Treat};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones,
    Incapacitation, Ischaemia, Item, Launcher, Limb, Slot, TreatSite, Treatment, TreatmentKind,
    World,
};
use serde_json::{Value, json};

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

/// Someone at `position`, facing north, with `zones` beside the defaults, `health` health and,
/// when `items` is not empty, a container with the slot `kit` that holds them.
fn someone(
    w: &mut World,
    name: &str,
    position: [f64; 3],
    zones: Vec<HitZone>,
    health: Health,
    items: &[EntityId],
) -> EntityId {
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(health),
        Component::HitZones(HitZones { zones }),
    ];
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

/// An item called `name`, a single unit, with a `treatment`.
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

/// The default zone `name` with `change` applied to it.
fn default_zone(name: &str, change: impl FnOnce(&mut HitZone)) -> HitZone {
    let mut zone = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == name)
        .unwrap();
    change(&mut zone);
    zone
}

/// A right thigh whose limb loses function after `suffers_s` without blood and is lost after
/// `lost_s`.
fn ischaemic_thigh(suffers_s: f64, lost_s: f64) -> HitZone {
    default_zone("leg_right", |z| {
        z.ischaemia = Some(Ischaemia {
            suffers_after_s: suffers_s,
            lost_after_s: lost_s,
            reperfusion: None,
        });
    })
}

/// A splint for limbs that raises the function to all of it, in no time.
fn splint() -> Treatment {
    Treatment {
        kind: TreatmentKind::Splint,
        applies_to: Some(vec![TreatSite::Limb]),
        duration_s: 0.0,
        stop_share: None,
        function_share: Some(1.0),
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A tourniquet item that goes on a limb's zone and on a junction's, in no time.
fn tourniquet_item() -> Treatment {
    Treatment {
        kind: TreatmentKind::Tourniquet,
        applies_to: Some(vec![TreatSite::Limb, TreatSite::Junctional]),
        duration_s: 0.0,
        stop_share: None,
        function_share: None,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// Health of 100 that leaves a character at 0 down and alive for an hour.
fn down_and_alive() -> Health {
    Health {
        incapacitation: Some(Incapacitation {
            enabled: true,
            bleed_out_s: 3600.0,
            revive_health: 0.5,
            die_above_damage: None,
        }),
        ..Health::default()
    }
}

/// The block of the tests of the line: nothing for 60 s (3600 ticks), a straight line to 0 at
/// 180 s (10800 ticks).
fn line_block() -> HitZone {
    ischaemic_thigh(60.0, 180.0)
}

/// The share of its function a limb has after `ticks` without blood under [`line_block`]: 1 to
/// 3600, then `1 - (ticks - 3600) / 7200` to 10800, then 0.
fn line(ticks: u64) -> f64 {
    if ticks <= 3_600 {
        1.0
    } else if ticks >= 10_800 {
        0.0
    } else {
        1.0 - (ticks - 3_600) as f64 / 7_200.0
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

/// How well the right leg of `target` works.
fn leg(sim: &Sim, target: EntityId) -> f64 {
    sim.body(target).unwrap().limbs.of(Limb::LegRight)
}

/// Every limb's function, in [`Limb::ALL`] order.
fn all_limbs(sim: &Sim, target: EntityId) -> [f64; 4] {
    let limbs = sim.body(target).unwrap().limbs;
    [
        limbs.arm_left,
        limbs.arm_right,
        limbs.leg_left,
        limbs.leg_right,
    ]
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The posture's upright share and whether the character is on the ground.
fn upright(sim: &Sim, id: EntityId) -> (f64, bool) {
    let body = sim.body(id).unwrap();
    (body.posture.upright, body.grounded)
}

/// The event as JSON.
fn json_of(event: &Event) -> Value {
    serde_json::to_value(event).unwrap()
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

/// A tourniquet by its kind on the right thigh of `target`, on in no time, asked for by
/// `target` itself.
fn tie(sim: &mut Sim, target: EntityId) {
    sim.treat(target, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
}

/// ... and taken off again.
fn untie(sim: &mut Sim, target: EntityId) {
    sim.treat(target, Treat::tourniquet_off(target, "leg_right", 0.0))
        .unwrap();
}

/// The field of the line: a body with `zones`, and the simulation started.
fn started(zones: Vec<HitZone>, health: Health, items: &[EntityId]) -> (Sim, EntityId) {
    let mut w = range();
    let target = someone(&mut w, "Target", [0.0, 0.0, -10.0], zones, health, items);
    let sim = Sim::new(w).unwrap();
    (sim, target)
}

#[test]
fn a_limb_under_a_tourniquet_loses_function_by_a_line_and_is_lost_at_its_tick() {
    // A tourniquet that takes no time, asked for before the first tick, is on from the start
    // of tick 1, and every tick from that one counts as a whole one: by the end of tick t the
    // limb has been t ticks without blood. Nothing is lost through the 3600th tick; then the
    // line falls by 1/7200 a tick; at the 10800th the limb is lost.
    let (mut sim, target) = started(vec![line_block()], Health::default(), &[]);
    tie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    assert_eq!(leg(&sim, target), 1.0);
    let mut log = Vec::new();
    run(&mut sim, 3_600, &mut log);
    assert_eq!(sim.tick(), 3_600);
    assert_eq!(leg(&sim, target), 1.0, "nothing lost at 60 s");
    run(&mut sim, 1, &mut log);
    assert!(close(leg(&sim, target), 1.0 - 1.0 / 7_200.0, 1e-12));
    assert_eq!(of_kind(&log, "treated").len(), 1);
    run(&mut sim, 3_599, &mut log);
    assert_eq!(sim.tick(), 7_200);
    assert_eq!(leg(&sim, target), 0.5, "half at two minutes");
    assert_eq!(starved(&sim, target), (7_200, 0.5, vec![]));
    run(&mut sim, 1_800, &mut log);
    assert_eq!(sim.tick(), 9_000);
    assert_eq!(leg(&sim, target), 0.25);
    // The other limbs are as they were.
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 0.25]);
    run(&mut sim, 1_799, &mut log);
    assert_eq!(sim.tick(), 10_799);
    assert!(close(leg(&sim, target), 1.0 / 7_200.0, 1e-12));
    assert!(of_kind(&log, "limb_lost").is_empty());
    // Lost at the 10800th tick: the event says whose, which limb and zone, and how long.
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 10_800);
    assert_eq!(leg(&sim, target), 0.0);
    assert_eq!(starved(&sim, target), (10_800, 0.0, vec![Limb::LegRight]));
    let lost = of_kind(&log, "limb_lost");
    assert_eq!(lost.len(), 1, "{:?}", names(&log));
    assert_eq!(
        json_of(lost[0]),
        json!({"tick": 10_800, "event": "limb_lost", "target": target, "limb": "leg_right",
               "zone": "leg_right", "without_blood_s": 180.0})
    );
    // Said once, and it does not come back: on and on the leg is at 0.
    run(&mut sim, 10_800, &mut log);
    assert_eq!(of_kind(&log, "limb_lost").len(), 1);
    assert_eq!(leg(&sim, target), 0.0);
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 0.0]);
}

#[test]
fn the_function_comes_back_when_the_tourniquet_comes_off_and_the_time_without_blood_adds_up() {
    // On from tick 1. Off at tick 7200, with the leg at one half: it has the whole of its
    // function back in the tick the tourniquet comes off (7201), and the limb keeps the 7200
    // ticks it was without blood. On again at tick 9000, the count goes on from 7200: the leg
    // is at a quarter at 10800, and lost at 12600, not at 19800.
    let (mut sim, target) = started(vec![line_block()], Health::default(), &[]);
    tie(&mut sim, target);
    let mut log = Vec::new();
    run(&mut sim, 7_200, &mut log);
    assert_eq!(leg(&sim, target), 0.5);
    untie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 7_201);
    assert_eq!(leg(&sim, target), 1.0, "back at once");
    // It remembers the 7200 ticks it was without blood.
    assert_eq!(starved(&sim, target), (7_200, 1.0, vec![]));
    assert!(sim.tourniquets(target).next().is_none());
    // Nothing starves: the leg stays whole, however long.
    run(&mut sim, 1_799, &mut log);
    assert_eq!(sim.tick(), 9_000);
    assert_eq!(leg(&sim, target), 1.0);
    // On again: the limb does not start over.
    tie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 9_001);
    assert!(close(leg(&sim, target), line(7_201), 1e-12));
    run(&mut sim, 1_799, &mut log);
    assert_eq!(sim.tick(), 10_800);
    assert!(close(leg(&sim, target), 0.25, 1e-12));
    run(&mut sim, 1_799, &mut log);
    assert_eq!(sim.tick(), 12_599);
    assert!(close(leg(&sim, target), line(10_799), 1e-12));
    assert_eq!(starved(&sim, target), (10_799, line(10_799), vec![]));
    assert!(of_kind(&log, "limb_lost").is_empty());
    run(&mut sim, 1, &mut log);
    assert_eq!(of_kind(&log, "limb_lost")[0].tick, 12_600);
    assert_eq!(leg(&sim, target), 0.0);
}

#[test]
fn the_wound_s_function_is_kept_apart_from_the_ischaemia_s() {
    // A femur in the ischaemic thigh, broken by a round in tick 11: the leg is at 0 and the
    // body on the ground. A tourniquet goes on in tick 12; by the end of tick 7211 the limb
    // has been 7200 ticks without blood, at one half of whatever its wounds leave it: of 0,
    // nothing. A splint asked for at tick 7210 and done at the start of 7211 raises what the
    // wounds leave to 1, and by the end of that tick the leg works at half of it. The
    // tourniquet off in 7212 gives it the splint's whole: the ischaemia took its share of the
    // wound's function, and no more.
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, 0.0], m855(0.2), 0.4);
    let splint = add_item(&mut w, "Splint", splint());
    let thigh = default_zone("leg_right", |z| {
        z.bone_radius = Some(0.25);
        z.fracture_above_j = Some(50.0);
        z.ischaemia = Some(Ischaemia {
            suffers_after_s: 60.0,
            lost_after_s: 180.0,
            reperfusion: None,
        });
    });
    let target = someone(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![thigh],
        Health::default(),
        &[splint],
    );
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..10 {
        sim.step(1);
    }
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    sim.step(1);
    let events = sim.take_events();
    assert_eq!(names(&events), ["fracture", "hit"], "{events:?}");
    assert_eq!(leg(&sim, target), 0.0);
    tie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    let mut log = Vec::new();
    run(&mut sim, 7_199, &mut log);
    assert_eq!(sim.tick(), 7_210);
    assert_eq!(leg(&sim, target), 0.0, "nothing of nothing");
    // The splint raises what the wounds leave; the ischaemia takes its share of that.
    sim.treat(
        target,
        Treat::with_item(target, Some("leg_right"), "Splint"),
    )
    .unwrap();
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 7_211);
    assert_eq!(leg(&sim, target), 0.5, "half of the splint's whole");
    // What is kept apart: the wound's 1 (the splint's) and the ischaemia's 0.5.
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.wound_function(Limb::LegRight), 1.0);
    assert_eq!(limbs.ischaemia_share(Limb::LegRight), 0.5);
    assert!(of_kind(&log, "limb_lost").is_empty());
    // Off: the whole the splint gives, the bone still broken.
    untie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 7_212);
    assert_eq!(leg(&sim, target), 1.0);
    assert!(sim.body(target).unwrap().limbs.is_broken(Limb::LegRight));
    assert!(sim.body(target).unwrap().limbs.is_splinted(Limb::LegRight));
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 1.0]);
}

#[test]
fn a_lost_limb_stays_lost_nothing_splints_it_and_a_lost_leg_carries_no_weight() {
    // Two seconds and six. Lost at the 360th tick. A splint is refused, naming the limb;
    // the tourniquet off leaves it at 0; asked to stand, the body stays on the ground, as a
    // broken leg keeps it.
    let mut w = range();
    let splint = add_item(&mut w, "Splint", splint());
    let target = someone(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![ischaemic_thigh(2.0, 6.0)],
        Health::default(),
        &[splint],
    );
    let mut sim = Sim::new(w).unwrap();
    tie(&mut sim, target);
    let mut log = Vec::new();
    run(&mut sim, 359, &mut log);
    assert_eq!(sim.tick(), 359);
    assert!(close(leg(&sim, target), 1.0 - 239.0 / 240.0, 1e-12));
    assert_eq!(upright(&sim, target), (1.0, true));
    run(&mut sim, 1, &mut log);
    assert_eq!(sim.tick(), 360);
    assert_eq!(leg(&sim, target), 0.0);
    assert_eq!(of_kind(&log, "limb_lost").len(), 1);
    // The lost leg carries no weight from that tick: the body is on the ground.
    assert_eq!(upright(&sim, target), (0.2, true));
    assert_eq!(sim.body(target).unwrap().limbs.rise_ceiling(), Some(0.2));
    // Nothing splints a lost limb.
    refused(
        &mut sim,
        target,
        Treat::with_item(target, Some("leg_right"), "Splint"),
        &["treat.zone", "leg_right", "lost"],
    );
    // Off again: it stays at 0, and nothing more is said.
    untie(&mut sim, target);
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 600, &mut log);
    assert_eq!(leg(&sim, target), 0.0);
    assert_eq!(of_kind(&log, "limb_lost").len(), 1);
    assert_eq!(of_kind(&log, "treated").len(), 2, "the tie and the untie");
    // Asked to stand, to jump: it stays where it is.
    sim.set_input(
        target,
        Input {
            stance: Stance::Prone,
            stance_adjust: 1,
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 180, &mut log);
    assert_eq!(upright(&sim, target), (0.2, true));
    let asked = sim.input(target).unwrap();
    assert_eq!((asked.stance, asked.stance_height), (Stance::Stand, 1.0));
}

/// What `target`'s right leg remembers of the tourniquets on it: the ticks it was without
/// blood and the share of what its wounds leave it, as [`Limbs`] keeps them apart.
fn starved(sim: &Sim, target: EntityId) -> (u64, f64, Vec<Limb>) {
    let limbs = sim.body(target).unwrap().limbs;
    (
        limbs.without_blood_ticks(Limb::LegRight),
        limbs.ischaemia_share(Limb::LegRight),
        limbs.lost(),
    )
}

#[test]
fn without_the_block_a_tied_limb_loses_nothing_and_a_block_on_a_limb_no_tourniquet_is_on_costs_nothing()
 {
    // The rule is the engine's and the numbers are a pack's: without a block on the thigh, a
    // tourniquet on it for 21000 ticks costs the leg nothing, and the limb remembers nothing.
    let (mut sim, target) = started(vec![], Health::default(), &[]);
    tie(&mut sim, target);
    let mut log = Vec::new();
    run(&mut sim, 21_000, &mut log);
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(starved(&sim, target), (0, 1.0, vec![]));
    assert!(of_kind(&log, "limb_lost").is_empty());
    // With a block on every limb's zone and a tourniquet on the right thigh only, that leg
    // and no other pays: the left leg and the arms stay whole and remember nothing.
    let block = Ischaemia {
        suffers_after_s: 60.0,
        lost_after_s: 180.0,
        reperfusion: None,
    };
    let zones: Vec<HitZone> = ["leg_right", "leg_left", "arm_right", "arm_left"]
        .into_iter()
        .map(|name| default_zone(name, |z| z.ischaemia = Some(block)))
        .collect();
    let (mut sim, target) = started(zones, Health::default(), &[]);
    tie(&mut sim, target);
    let mut log = Vec::new();
    run(&mut sim, 21_000, &mut log);
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 0.0]);
    // Lost at 10800; the count goes on while the tourniquet stays on.
    assert_eq!(starved(&sim, target), (21_000, 0.0, vec![Limb::LegRight]));
    let limbs = sim.body(target).unwrap().limbs;
    for whole in [Limb::ArmLeft, Limb::ArmRight, Limb::LegLeft] {
        assert!(!limbs.was_starved(whole), "{whole:?}");
        assert!(!limbs.is_lost(whole));
    }
    assert_eq!(of_kind(&log, "limb_lost").len(), 1);
}

#[test]
fn a_tourniquet_on_a_junction_starves_no_limb() {
    // The pelvis is a junction here: a tourniquet made for junctions goes on it, and no limb
    // is tied up in it, so nothing starves whatever its zones would say of a limb.
    let mut w = range();
    let tourniquet = add_item(&mut w, "Tourniquet", tourniquet_item());
    let pelvis = default_zone("pelvis", |z| z.junctional = true);
    let target = someone(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![pelvis, ischaemic_thigh(2.0, 6.0)],
        Health::default(),
        &[tourniquet],
    );
    let mut sim = Sim::new(w).unwrap();
    sim.treat(
        target,
        Treat::with_item(target, Some("pelvis"), "Tourniquet"),
    )
    .unwrap();
    assert_eq!(names(&sim.take_events()), ["treating"]);
    let mut log = Vec::new();
    run(&mut sim, 20_000, &mut log);
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["pelvis"]);
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 1.0]);
    assert!(of_kind(&log, "limb_lost").is_empty());
}

/// Where the abdomen of a standing body of 1.8 m is, metres over the feet (`bleed_out.rs`):
/// shot from the front by a gun 10 m north of the body.
const ABDOMEN_M: f64 = 1.152;

/// The field of the downed: a gun for the abdomen, a body whose abdomen downs it at once and
/// whose right thigh is ischaemic, and a medic within reach.
fn abdomen_field(health: Health) -> (Sim, EntityId, EntityId, EntityId) {
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(0.2), ABDOMEN_M);
    let abdomen = default_zone("abdomen", |z| z.down_above_j = Some(100.0));
    let target = someone(
        &mut w,
        "Target",
        [0.0, 0.0, -10.0],
        vec![abdomen, ischaemic_thigh(2.0, 6.0)],
        health,
        &[],
    );
    let medic = someone(
        &mut w,
        "Medic",
        [1.5, 0.0, -10.0],
        vec![],
        Health::default(),
        &[],
    );
    let sim = Sim::new(w).unwrap();
    (sim, gun, target, medic)
}

#[test]
fn one_down_and_alive_goes_on_starving_and_one_that_died_at_once_is_left_alone() {
    // A round to the abdomen downs the character at once. With the block that keeps it down
    // and alive, a medic's tourniquet on its thigh in the tick after goes on starving the
    // leg: it is lost at its tick, the character lying there still. Without that block the
    // character is dead, nothing is tied on it, and nothing starves.
    // Down and alive.
    let (mut sim, gun, target, medic) = abdomen_field(down_and_alive());
    run(&mut sim, 10, &mut Vec::new());
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut log = Vec::new();
    run(&mut sim, 1, &mut log);
    assert!(sim.world().entity(target).unwrap().is_down());
    assert!(!sim.is_dead(target));
    assert_eq!(leg(&sim, target), 1.0);
    sim.treat(medic, Treat::tourniquet(target, "leg_right", 0.0))
        .unwrap();
    assert_eq!(names(&sim.take_events()), ["treating"]);
    run(&mut sim, 360, &mut log);
    // On from the start of tick 12 (the round hit in 11): lost at the end of 371.
    assert_eq!(sim.tick(), 371);
    let lost = of_kind(&log, "limb_lost");
    assert_eq!(lost.len(), 1, "{:?}", names(&log));
    assert_eq!(lost[0].tick, 371);
    assert_eq!(leg(&sim, target), 0.0);
    assert!(sim.world().entity(target).unwrap().is_down());
    // Dead at once: nothing is applied to it, and its limbs are as they were.
    let (mut sim, gun, target, medic) = abdomen_field(Health::default());
    run(&mut sim, 10, &mut Vec::new());
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut log = Vec::new();
    run(&mut sim, 1, &mut log);
    assert!(sim.world().entity(target).unwrap().is_down());
    assert!(sim.is_dead(target));
    refused(
        &mut sim,
        medic,
        Treat::tourniquet(target, "leg_right", 0.0),
        &["down", "nothing can be applied"],
    );
    run(&mut sim, 1_000, &mut log);
    assert_eq!(all_limbs(&sim, target), [1.0, 1.0, 1.0, 1.0]);
    assert!(of_kind(&log, "limb_lost").is_empty());
}

/// The play of the second test, as a script: every event's tick and name, and the last hash.
fn the_play() -> (Vec<(u64, &'static str)>, u64) {
    let (mut sim, target) = started(vec![line_block()], Health::default(), &[]);
    tie(&mut sim, target);
    let mut log = Vec::new();
    run(&mut sim, 7_200, &mut log);
    untie(&mut sim, target);
    run(&mut sim, 1_800, &mut log);
    tie(&mut sim, target);
    run(&mut sim, 3_600, &mut log);
    assert_eq!(sim.tick(), 12_600);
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
            (7_200, "treating"),
            (7_201, "treated"),
            (9_000, "treating"),
            (9_001, "treated"),
            (12_600, "limb_lost"),
        ]
    );
}
