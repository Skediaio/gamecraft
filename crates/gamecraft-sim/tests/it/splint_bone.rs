//! A splint supports a broken bone (`docs/design/ballistics.md`, *A splint*; 2026-12-31): a
//! break is a state of its own (`Limbs::broken`) that costs the limb all its function at once,
//! so a splint has work on a leg broken by a round that opened no bleeding wound, named or
//! chosen by a press with nothing named; with the splint on the limb carries weight again, up
//! to the splint's `function_share`, the bone stays broken and a later round costs the limb
//! again; and a leg with a broken bone never runs or jumps, splinted or not. A splint without
//! a `function_share` (no document accepts one, but code may build it) keeps doing nothing.
//! Bleeding still comes first when nothing is named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::zones::LEG_WOUND_SLOW;
use gamecraft_sim::{DownBy, Event, Input, Sim, Stance, Treat, TreatKind, Treating};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones, Item,
    Launcher, Limb, Slot, TreatSite, Treatment, TreatmentKind, World,
};

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, no spread, going 0.2 m through tissue and
/// costing no health: the round breaks a bone it reaches and opens no wound that costs health.
fn harmless() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.0,
        muzzle_height_m: 0.4,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.2),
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

/// A health of 1000 at 1000, 5000 mL of blood, down at 0.35 of it.
fn blood() -> Health {
    Health {
        max: 1000.0,
        current: 1000.0,
        armor: 0.0,
        blood_volume_ml: Some(5000.0),
        bleed_down_share: Some(0.35),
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

/// A thigh whose bone any round that reaches it breaks, and that bleeds nothing: a broken leg
/// without a wound that bleeds.
fn broken_thigh(name: &str) -> HitZone {
    default_zone(name, |z| {
        z.bleed_ml_per_min = None;
        z.bone_radius = Some(0.25);
        z.fracture_above_j = Some(0.0);
    })
}

/// A thigh that bleeds 200 mL/min (heavy: alone it downs this body in under ten minutes) and
/// has no bone.
fn gushing_thigh(name: &str) -> HitZone {
    default_zone(name, |z| z.bleed_ml_per_min = Some(200.0))
}

/// A splint for limbs in 8 s that raises the function to `share`.
fn splint(share: Option<f64>) -> Treatment {
    Treatment {
        kind: TreatmentKind::Splint,
        applies_to: Some(vec![TreatSite::Limb]),
        duration_s: 8.0,
        stop_share: None,
        function_share: share,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A tourniquet for limbs, in 10 s.
fn tourniquet() -> Treatment {
    Treatment {
        kind: TreatmentKind::Tourniquet,
        applies_to: Some(vec![TreatSite::Limb]),
        duration_s: 10.0,
        stop_share: None,
        function_share: None,
        health_per_s: None,
        blood_ml_per_s: None,
        up_to: None,
        revive_health: None,
    }
}

/// A dressing for every site that stops nine tenths, in 4 s.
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

/// A kit with one of each: a tourniquet, a dressing and a splint of one half.
fn full_kit() -> Vec<(&'static str, Treatment)> {
    vec![
        ("Tourniquet", tourniquet()),
        ("Dressing", dressing()),
        ("Splint", splint(Some(0.5))),
    ]
}

/// A harmless gun on a post at `x`, firing from 0.4 m up into a thigh at [0, 0, -10].
fn add_gun(w: &mut World, name: &str, x: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.to_owned(),
        position: [x, 0.0, 0.0],
        components: vec![Component::Launcher(harmless())],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Where a round goes to break or open a thigh of a standing body of 1.8 m at [0, 0, -10],
/// shot from the front by a gun 10 m north of it (`bleed_out.rs`): the gun's x, on the axis
/// of that leg.
fn thigh_x(name: &str) -> f64 {
    match name {
        "leg_right" => 0.105,
        "leg_left" => -0.105,
        other => panic!("no gun placement for zone {other}"),
    }
}

/// The range with a harmless gun for every zone given, a body at [0, 0, -10] with those zones
/// and a rifle in its hands, and a medic 1.5 m east of it carrying `kit` in the slot `kit`
/// (two units of each). Nothing is fired.
fn field(
    zones: &[HitZone],
    kit: Vec<(&str, Treatment)>,
) -> (World, Vec<EntityId>, EntityId, EntityId) {
    let mut w = range();
    let mut guns = Vec::new();
    for zone in zones {
        let x = thigh_x(&zone.name);
        guns.push(add_gun(&mut w, &format!("gun {}", zone.name), x));
    }
    let items: Vec<EntityId> = kit
        .iter()
        .map(|(name, treatment)| {
            w.add_entity(EntityDraft {
                name: (*name).to_owned(),
                position: [20.0, 0.0, 20.0],
                components: vec![
                    Component::Item(Item {
                        stack_max: 2,
                        count: 2,
                        ..Item::default()
                    }),
                    Component::Treatment(treatment.clone()),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
        })
        .collect();
    let target = w
        .add_entity(EntityDraft {
            name: "Target".to_owned(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood()),
                Component::HitZones(HitZones {
                    zones: zones.to_vec(),
                }),
                Component::Launcher(Launcher::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let medic = w
        .add_entity(EntityDraft {
            name: "Medic".to_owned(),
            position: [1.5, 0.0, -10.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood()),
                Component::Container(Container {
                    slots: vec![Slot::named("kit")],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    for item in &items {
        w.stow(*item, medic, "kit").unwrap();
    }
    (w, guns, target, medic)
}

/// Steps `ticks` and keeps every event.
fn run(sim: &mut Sim, ticks: u32, log: &mut Vec<Event>) {
    for _ in 0..ticks {
        sim.step(1);
        log.extend(sim.take_events());
    }
}

/// Starts the simulation, fires every gun one tick after the one before (a broken leg puts the
/// body on the ground from the tick its round lands, so a round at the other thigh in that
/// tick would fly over it: the last zone lands last), and steps on until `ticks` ticks ran in
/// all: the events.
fn shoot(sim: &mut Sim, guns: &[EntityId], ticks: u32) -> Vec<Event> {
    let mut log = Vec::new();
    run(sim, 1, &mut log);
    let last = guns.len();
    for (n, gun) in guns.iter().enumerate() {
        sim.fire(*gun, Some(0.0), Some(0.0)).unwrap();
        let steps = if n + 1 < last {
            3
        } else {
            ticks - 1 - 3 * n as u32
        };
        run(sim, steps, &mut log);
    }
    assert_eq!(sim.tick(), u64::from(ticks), "{ticks} ticks ran");
    log
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

/// Steps until the treatment on `target` is done, at most `ticks` ticks.
fn finish(sim: &mut Sim, target: EntityId, ticks: u32, log: &mut Vec<Event>) {
    for _ in 0..ticks {
        sim.step(1);
        log.extend(sim.take_events());
        if sim.treating(target).is_none() {
            return;
        }
    }
    panic!("the treatment is not done after {ticks} ticks");
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// The position of an entity in the running world.
fn pos(sim: &Sim, id: EntityId) -> [f64; 3] {
    sim.world().entity(id).unwrap().position
}

/// What the medic carries, by name.
fn carried(sim: &Sim, medic: EntityId) -> Vec<String> {
    let world = sim.world();
    world
        .contents(medic)
        .into_iter()
        .map(|id| world.entity(id).unwrap().name.clone())
        .collect()
}

/// How many units the medic still carries of the item called `name` (0 when it is gone).
fn units(sim: &Sim, medic: EntityId, name: &str) -> u32 {
    let world = sim.world();
    world
        .contents(medic)
        .into_iter()
        .filter_map(|id| world.entity(id))
        .filter(|e| e.name == name)
        .filter_map(|e| e.item())
        .map(|item| item.count)
        .sum()
}

/// How far `id` went in `ticks` ticks from where it was, metres along the ground.
fn gone_in(sim: &mut Sim, id: EntityId, ticks: u32, log: &mut Vec<Event>) -> f64 {
    let start = pos(sim, id);
    run(sim, ticks, log);
    let end = pos(sim, id);
    let (dx, dz) = (end[0] - start[0], end[2] - start[2]);
    (dx * dx + dz * dz).sqrt()
}

/// The walk of a leg splinted to one half: the walking speed times the share the legs give
/// (`Limbs::speed_share`: `1 - LEG_WOUND_SLOW * (1 - 0.5)`).
fn splinted_walk_mps() -> f64 {
    1.6 * (1.0 - LEG_WOUND_SLOW * 0.5)
}

/// The sentence of the one-key rule when nothing carried has work anywhere (`Sim::search`
/// finds no zone): it speaks of the dressing the rule wanted.
const NOTHING_BY_DEFAULT: &str = "carries a dressing, but none that goes on a zone with work";

/// A splinted broken leg, standing: the field with a broken right thigh that bleeds nothing,
/// the round landed at tick 1, the splint named and done at the start of tick 1081, and the
/// body asked to stand, which it is by tick 1201.
fn splinted_and_up() -> (Sim, EntityId, EntityId) {
    let (w, guns, target, medic) = field(&[broken_thigh("leg_right")], full_kit());
    let mut sim = Sim::new(w).unwrap();
    let mut log = shoot(&mut sim, &guns, 601);
    assert_eq!(names(&log), ["fracture", "hit"], "{log:?}");
    assert!(sim.bleeding(target).is_none(), "nothing bleeds");
    sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .unwrap();
    log.extend(sim.take_events());
    finish(&mut sim, target, 480, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.5);
    assert!(limbs.is_broken(Limb::LegRight) && limbs.is_splinted(Limb::LegRight));
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(
        sim.body(target).unwrap().posture.stance(),
        Stance::Stand,
        "a splinted broken leg carries weight"
    );
    (sim, target, medic)
}

#[test]
fn a_splint_named_goes_on_a_leg_broken_by_a_round_that_opened_no_bleeding_wound() {
    // A break is its own state: the round reached the femur and broke it, and the leg's
    // function is gone at once, though no wound of it bleeds. The limb works at 0 by what its
    // wounds and the break left it, below the splint's share: there is something to splint.
    let (w, guns, target, medic) = field(&[broken_thigh("leg_right")], full_kit());
    let mut sim = Sim::new(w).unwrap();
    let log = shoot(&mut sim, &guns, 601);
    assert_eq!(names(&log), ["fracture", "hit"], "{log:?}");
    assert!(sim.bleeding(target).is_none(), "nothing bleeds");
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        (limbs.leg_right, limbs.wound_function(Limb::LegRight)),
        (0.0, 0.0)
    );
    assert!(limbs.is_broken(Limb::LegRight));
    assert_eq!(limbs.broken(), vec![Limb::LegRight]);
    assert_eq!(
        limbs.rise_ceiling(),
        Some(0.2),
        "an unsplinted broken leg carries no weight"
    );
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Prone);
    // The rule reads it the same way: the splint named has work on the broken leg.
    let chosen = sim
        .default_treat(medic, &Treat::with_item(target, None, "Splint"))
        .unwrap();
    assert_eq!(
        (chosen.item.as_deref(), chosen.zone.as_deref()),
        (Some("Splint"), Some("leg_right"))
    );
    // With the splint on, the limb carries up to `function_share`: 0.5, the bone still broken,
    // and asked to stand the body rises.
    sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .unwrap();
    let treating: Treating = sim.treating(target).unwrap();
    assert_eq!(
        (
            treating.kind.name(),
            treating.zone.as_str(),
            treating.done_at_tick
        ),
        ("splint", "leg_right", 1_081)
    );
    let mut log = Vec::new();
    finish(&mut sim, target, 480, &mut log);
    assert_eq!(sim.tick(), 1_081);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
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
    assert!(sim.bleeding(target).is_none(), "a splint stops no blood");
    assert_eq!(units(&sim, medic, "Splint"), 1, "one splint is used up");
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Stand);
    // Slower: it walks at the leg-wound rule, the walk times what its legs give.
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 10, &mut log);
    let gone = gone_in(&mut sim, target, 60, &mut log);
    assert!(
        close(gone, splinted_walk_mps(), 0.02),
        "{gone} in one second"
    );
}

#[test]
fn a_press_with_nothing_named_splints_a_leg_broken_that_bleeds_nothing() {
    // The one-key rule: the worst bleeding wound comes first, and where nothing bleeds that a
    // carried tourniquet or dressing can treat, a carried splint goes on the limb that works
    // worst. A broken leg that bleeds nothing is something to treat, not nothing.
    let (w, guns, target, medic) = field(&[broken_thigh("leg_right")], full_kit());
    let mut sim = Sim::new(w).unwrap();
    let log = shoot(&mut sim, &guns, 601);
    assert_eq!(names(&log), ["fracture", "hit"], "{log:?}");
    assert!(sim.bleeding(target).is_none(), "nothing bleeds");
    let press = || Treat::by_default(target);
    let chosen = sim
        .default_treat(medic, &press())
        .unwrap_or_else(|e| panic!("a press on a broken leg: {e}"));
    assert_eq!(
        (chosen.item.as_deref(), chosen.zone.as_deref()),
        (Some("Splint"), Some("leg_right"))
    );
    sim.check_treat(medic, &press())
        .unwrap_or_else(|e| panic!("a press on a broken leg: {e}"));
    sim.treat(medic, press())
        .unwrap_or_else(|e| panic!("a press on a broken leg: {e}"));
    let mut log = sim.take_events();
    assert_eq!(names(&log), ["treating"], "{log:?}");
    let treating = sim.treating(target).unwrap();
    assert_eq!(
        (treating.kind, treating.zone.as_str()),
        (TreatKind::Splint, "leg_right")
    );
    finish(&mut sim, target, 480, &mut log);
    assert_eq!(of_kind(&log, "treated").len(), 1, "{:?}", names(&log));
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.5, "the limb carries up to the share");
    assert!(
        limbs.is_broken(Limb::LegRight),
        "what it does not mend stays"
    );
    assert!(limbs.is_splinted(Limb::LegRight));
    assert_eq!(limbs.rise_ceiling(), None);
    assert_eq!(units(&sim, medic, "Splint"), 1, "one splint is used up");
    // A second press has nothing left: the limb works at the share.
    let said = sim
        .treat(medic, press())
        .expect_err("the leg works at the share: nothing to treat")
        .to_string();
    assert!(said.contains(NOTHING_BY_DEFAULT), "{said}");
    // The same press from the same state: the same bits.
    let (w, guns, target_b, medic_b) = field(&[broken_thigh("leg_right")], full_kit());
    let mut again = Sim::new(w).unwrap();
    shoot(&mut again, &guns, 601);
    again.treat(medic_b, Treat::by_default(target_b)).unwrap();
    let mut log = Vec::new();
    run(&mut again, 480, &mut log);
    assert_eq!(again.tick(), sim.tick());
    assert_eq!(again.state_hash(), sim.state_hash(), "the same bits");
}

#[test]
fn bleeding_comes_first_and_then_the_splint_goes_on_what_is_left() {
    // A left thigh that gushes and a right leg broken, bleeding nothing: with nothing named,
    // the tourniquet goes on the thigh first (it bleeds heavy); nothing bleeding any more, the
    // next press is the splint, on the limb that works worst (both at 0: the body's zone order
    // decides), and the press after that splints the broken leg; then the body rises.
    let (w, guns, target, medic) = field(
        &[gushing_thigh("leg_left"), broken_thigh("leg_right")],
        full_kit(),
    );
    let mut sim = Sim::new(w).unwrap();
    let mut log = shoot(&mut sim, &guns, 601);
    assert_eq!(of_kind(&log, "bleeding").len(), 1, "{:?}", names(&log));
    assert_eq!(of_kind(&log, "fracture").len(), 1, "{:?}", names(&log));
    let press = || Treat::by_default(target);
    sim.treat(medic, press()).unwrap();
    assert_eq!(
        sim.treating(target).map(|t| (t.kind, t.zone)),
        Some((TreatKind::Tourniquet, "leg_left".to_owned())),
        "the bleeding comes first"
    );
    finish(&mut sim, target, 600, &mut log);
    assert_eq!(sim.tourniquets(target).collect::<Vec<_>>(), ["leg_left"]);
    sim.treat(medic, press())
        .unwrap_or_else(|e| panic!("nothing bleeds any more: {e}"));
    assert_eq!(
        sim.treating(target).map(|t| (t.kind, t.zone)),
        Some((TreatKind::Splint, "leg_left".to_owned())),
        "the lowest function first, a tie by the body's zone order"
    );
    finish(&mut sim, target, 480, &mut log);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!((limbs.leg_left, limbs.leg_right), (0.5, 0.0));
    assert_eq!(
        limbs.rise_ceiling(),
        Some(0.2),
        "the broken leg is not splinted yet"
    );
    sim.treat(medic, press())
        .unwrap_or_else(|e| panic!("the broken leg is left: {e}"));
    assert_eq!(
        sim.treating(target).map(|t| (t.kind, t.zone)),
        Some((TreatKind::Splint, "leg_right".to_owned()))
    );
    finish(&mut sim, target, 480, &mut log);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!((limbs.leg_left, limbs.leg_right), (0.5, 0.5));
    assert_eq!(limbs.rise_ceiling(), None);
    assert_eq!(
        (units(&sim, medic, "Splint"), carried(&sim, medic)),
        (0, vec!["Tourniquet".to_owned(), "Dressing".to_owned()]),
        "both splints are used up, the item is gone"
    );
    // Nothing left to treat by default: a sentence that says what is carried.
    let said = sim
        .treat(medic, press())
        .expect_err("nothing bleeds and every limb works at the share")
        .to_string();
    assert!(said.contains(NOTHING_BY_DEFAULT), "{said}");
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Stand);
}

#[test]
fn a_leg_with_a_broken_bone_does_not_run_or_jump_however_well_a_splint_holds_it() {
    // A splinted broken leg, standing, asked to run: it walks at the leg-wound rule instead,
    // the speed of its walk and not of a run, and its weapon is not lowered by a run; asked
    // to jump, it stays on the ground. The same input on sound legs runs and jumps: the
    // measurement is of the legs.
    let (mut sim, target, _medic) = splinted_and_up();
    assert!(sim.body(target).unwrap().grounded);
    let mut log = Vec::new();
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            forward: 1.0,
            run: true,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 10, &mut log);
    assert_eq!(sim.weapon_down(target), None, "no run lowers the weapon");
    let gone = gone_in(&mut sim, target, 60, &mut log);
    assert!(
        close(gone, splinted_walk_mps(), 0.02),
        "{gone} in one second: a walk ({}) not a run (3.125)",
        splinted_walk_mps()
    );
    // Asked to jump: it stays on the ground, every tick.
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            jump: true,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..30 {
        sim.step(1);
        let body = sim.body(target).unwrap();
        assert!(body.grounded, "it does not jump on a broken leg");
        assert_eq!(pos(&sim, target)[1], 0.0);
    }
    log.extend(sim.take_events());
    // The same on sound legs: a run at the running speed, and a jump that leaves the ground.
    let (w, guns, sound, _medic) = field(&[], vec![]);
    assert!(guns.is_empty());
    let mut sound_sim = Sim::new(w).unwrap();
    let mut log = Vec::new();
    run(&mut sound_sim, 2, &mut log);
    sound_sim
        .set_input(
            sound,
            Input {
                stance: Stance::Stand,
                forward: 1.0,
                run: true,
                ..Input::default()
            },
        )
        .unwrap();
    run(&mut sound_sim, 10, &mut log);
    assert_eq!(
        sound_sim.weapon_down(sound).map(|d| d.by),
        Some(DownBy::Run),
        "a run lowers the weapon"
    );
    let gone = gone_in(&mut sound_sim, sound, 60, &mut log);
    assert!(close(gone, 5.0, 0.02), "{gone} in one second: a run");
    sound_sim
        .set_input(
            sound,
            Input {
                stance: Stance::Stand,
                jump: true,
                ..Input::default()
            },
        )
        .unwrap();
    let mut left = false;
    for _ in 0..30 {
        sound_sim.step(1);
        left |= !sound_sim.body(sound).unwrap().grounded;
    }
    assert!(left, "sound legs jump");
}

#[test]
fn what_the_splint_does_not_mend_stays_and_a_later_round_costs_the_limb_again() {
    // The bone stays broken: `broken` names it under the splint, a second splint is refused at
    // the share, and a round through the splinted leg costs it its function again (the splint
    // stays on, the bone stays broken); a second unit raises it to the share once more.
    let (mut w, guns, target, medic) = field(&[broken_thigh("leg_right")], full_kit());
    let again_gun = add_gun(&mut w, "gun again", 0.105);
    let mut sim = Sim::new(w).unwrap();
    let mut log = shoot(&mut sim, &guns, 601);
    sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .unwrap();
    log.extend(sim.take_events());
    finish(&mut sim, target, 480, &mut log);
    sim.set_input(
        target,
        Input {
            stance: Stance::Stand,
            ..Input::default()
        },
    )
    .unwrap();
    run(&mut sim, 120, &mut log);
    assert_eq!(sim.body(target).unwrap().posture.stance(), Stance::Stand);
    sim.set_input(target, Input::default()).unwrap();
    let limbs = sim.body(target).unwrap().limbs;
    assert!(limbs.is_broken(Limb::LegRight), "the splint mends nothing");
    let said = sim
        .treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .expect_err("the leg works at the share")
        .to_string();
    assert!(
        said.contains("works at 0.50") && said.contains("nothing to splint"),
        "{said}"
    );
    // A round through the standing body's splinted thigh: the leg is at 0 again, the splint on.
    sim.fire(again_gun, Some(0.0), Some(0.0)).unwrap();
    let before = of_kind(&log, "fracture").len();
    run(&mut sim, 5, &mut log);
    assert_eq!(
        of_kind(&log, "fracture").len(),
        before + 1,
        "{:?}",
        names(&log)
    );
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(
        limbs.leg_right, 0.0,
        "a later round costs the limb again, splint or not"
    );
    assert!(limbs.is_broken(Limb::LegRight) && limbs.is_splinted(Limb::LegRight));
    assert_eq!(
        limbs.rise_ceiling(),
        None,
        "a splinted leg carries weight at what it has"
    );
    // A second unit of the splint raises it to the share again; the bone stays broken.
    sim.treat(medic, Treat::with_item(target, Some("leg_right"), "Splint"))
        .unwrap();
    finish(&mut sim, target, 480, &mut log);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.5);
    assert!(limbs.is_broken(Limb::LegRight), "nothing mends the bone");
    assert_eq!(
        units(&sim, medic, "Splint"),
        0,
        "the second unit is used up"
    );
}

#[test]
fn a_splint_without_a_function_share_is_no_item_and_a_splint_is_judged_by_its_share() {
    // "An item without `function_share` keeps doing what it did": no document and no world
    // accepts a splint without its share (the component is refused, naming the field), so no
    // such item exists to treat with; and a splint is judged by its share alone, never by its
    // kind.
    let mut w = range();
    let err = w
        .add_entity(EntityDraft {
            name: "Splint".to_owned(),
            position: [20.0, 0.0, 20.0],
            components: vec![
                Component::Item(Item::default()),
                Component::Treatment(splint(None)),
            ],
            ..EntityDraft::default()
        })
        .err()
        .map(|e| e.to_string());
    assert!(
        err.as_deref()
            .is_some_and(|e| e.contains("treatment.function_share")),
        "{err:?}"
    );
    // Judged by the share: on a leg at 0 both splints carried have work and the first in slot
    // order is taken; at one half the splint of one half has no work and is refused by name,
    // and the one that raises to nine tenths is what the press takes.
    let kit = vec![("Half", splint(Some(0.5))), ("Most", splint(Some(0.9)))];
    let (w, guns, target, medic) = field(&[broken_thigh("leg_right")], kit);
    let mut sim = Sim::new(w).unwrap();
    let mut log = shoot(&mut sim, &guns, 601);
    let press = || Treat::by_default(target);
    let chosen = sim.default_treat(medic, &press()).unwrap();
    assert_eq!(chosen.item.as_deref(), Some("Half"));
    sim.treat(medic, press()).unwrap();
    finish(&mut sim, target, 480, &mut log);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.5);
    assert!(!limbs.may_run(), "the bone is broken, splinted or not");
    let said = sim
        .treat(medic, Treat::with_item(target, Some("leg_right"), "Half"))
        .expect_err("at the share of one half: nothing to splint")
        .to_string();
    assert!(
        said.contains("works at 0.50") && said.contains("nothing to splint"),
        "{said}"
    );
    let chosen = sim.default_treat(medic, &press()).unwrap();
    assert_eq!(chosen.item.as_deref(), Some("Most"));
    sim.treat(medic, press()).unwrap();
    finish(&mut sim, target, 480, &mut log);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.leg_right, 0.9);
    assert!(!limbs.may_run());
    // At nine tenths nothing carried has work: the sentence says what is carried.
    let said = sim
        .default_treat(medic, &press())
        .expect_err("nothing carried has work")
        .to_string();
    assert!(
        said.contains("`treat.kind` is dressing without `treat.item`")
            && said.contains("carries no dressing; it carries Half, Most"),
        "{said}"
    );
}
