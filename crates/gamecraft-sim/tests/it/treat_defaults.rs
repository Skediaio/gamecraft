//! A treatment asked for without a zone or without an item (`docs/design/ballistics.md`,
//! *Treatment by one key*): the simulation chooses them by one rule, in one place, for the
//! input, the command and an AI alike. A zone is the worst wound the kind can treat, ranked by
//! what the kind mends (a tourniquet and a dressing by what bleeds now, a splint by the limb's
//! function); an item is the carried one of the kind, a tourniquet on a limb that bleeds heavy
//! and a dressing otherwise, and where nothing bleeds a splint on the limb that works worst, a
//! broken bone included (2026-12-31); ties go to the body's zone order and to the slot order.
//! What has no default is refused with a sentence, and a treatment by default is the same
//! treatment, to the bit, as one asked for by name.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Sim, Treat, TreatKind, Treating};
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones, Item,
    Launcher, Limb, Slot, TreatSite, Treatment, TreatmentKind, World,
};

/// An M855 that goes 0.2 m through tissue, no spread, and costs no health: the round opens the
/// wound and breaks a bone it reaches, and the body keeps the health it was given.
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
        muzzle_height_m: 1.5,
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

/// A health of `max` and `current`, 5000 mL of blood, down at 0.35 of it: a loss of 1750 mL.
/// A wound that alone would lose that in [`HEAVY_MIN`] minutes bleeds 175 mL/min or more.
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

/// Most minutes a wound may take to down the body alone and still be light
/// (`gamecraft_sim::HEAVY_BLEED_DOWN_MIN`).
const HEAVY_MIN: f64 = 10.0;

/// The kinds an item can be, with their numbers as the engine's tests use them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kit {
    /// A tourniquet for limbs, in 10 s.
    Tourniquet,
    /// A tourniquet for limbs and junctions, in 10 s.
    TourniquetJ,
    /// A dressing for every site that stops nine tenths, in 4 s.
    Dressing,
    /// A dressing for limbs only.
    DressingLimb,
    /// A dressing for the trunk only.
    DressingTrunk,
    /// A dressing for every site that stops half.
    DressingHalf,
    /// A splint that raises a limb to one half, in 8 s.
    Splint,
    /// A splint that raises a limb to 0.2, in 8 s.
    SplintLow,
    /// A splint that raises a limb to 0.9, in 8 s.
    SplintHigh,
    /// A medkit: 10 health a second, in 10 s.
    Medkit,
}

impl Kit {
    fn treatment(self) -> Treatment {
        let (kind, applies_to, duration_s) = match self {
            Kit::Tourniquet => (TreatmentKind::Tourniquet, Some(vec![TreatSite::Limb]), 10.0),
            Kit::TourniquetJ => (
                TreatmentKind::Tourniquet,
                Some(vec![TreatSite::Limb, TreatSite::Junctional]),
                10.0,
            ),
            Kit::Dressing => (
                TreatmentKind::Dressing,
                Some(vec![
                    TreatSite::Limb,
                    TreatSite::Junctional,
                    TreatSite::Truncal,
                ]),
                4.0,
            ),
            Kit::DressingLimb => (TreatmentKind::Dressing, Some(vec![TreatSite::Limb]), 4.0),
            Kit::DressingTrunk => (TreatmentKind::Dressing, Some(vec![TreatSite::Truncal]), 4.0),
            Kit::DressingHalf => (
                TreatmentKind::Dressing,
                Some(vec![
                    TreatSite::Limb,
                    TreatSite::Junctional,
                    TreatSite::Truncal,
                ]),
                4.0,
            ),
            Kit::Splint => (TreatmentKind::Splint, Some(vec![TreatSite::Limb]), 8.0),
            Kit::SplintLow | Kit::SplintHigh => {
                (TreatmentKind::Splint, Some(vec![TreatSite::Limb]), 8.0)
            }
            Kit::Medkit => (TreatmentKind::Heal, None, 10.0),
        };
        Treatment {
            kind,
            applies_to,
            duration_s,
            stop_share: (kind == TreatmentKind::Dressing).then_some(if self == Kit::DressingHalf {
                0.5
            } else {
                0.9
            }),
            function_share: (kind == TreatmentKind::Splint).then_some(match self {
                Kit::SplintLow => 0.2,
                Kit::SplintHigh => 0.9,
                _ => 0.5,
            }),
            health_per_s: (kind == TreatmentKind::Heal).then_some(10.0),
            blood_ml_per_s: None,
            up_to: None,
            revive_health: None,
        }
    }
}

/// A wound of a zone: how fast it bleeds, and whether its bone breaks.
#[derive(Clone, Copy, Debug)]
struct Wound {
    zone: &'static str,
    ml_per_min: f64,
    /// The zone's bone, broken by any round that reaches it.
    bone: bool,
    /// The zone is a junction (a tourniquet for junctions goes on it).
    junctional: bool,
    /// How far the gun is beside the axis of the zone's limb, metres, outwards from the
    /// body's axis: 0 fires through the axis and costs the limb all it has; a round off the
    /// axis crosses less of it (`zones.rs`, *A wound*).
    aside: f64,
}

const fn wound(zone: &'static str, ml_per_min: f64) -> Wound {
    Wound {
        zone,
        ml_per_min,
        bone: false,
        junctional: false,
        aside: 0.0,
    }
}

/// An item the medic carries, two units, in the slot `slot` of its kit.
#[derive(Clone, Copy, Debug)]
struct Carried {
    name: &'static str,
    kit: Kit,
    slot: &'static str,
}

const fn carried(name: &'static str, kit: Kit, slot: &'static str) -> Carried {
    Carried { name, kit, slot }
}

/// The full kit in one slot.
const FULL: &[Carried] = &[
    carried("Tourniquet", Kit::Tourniquet, "kit"),
    carried("Dressing", Kit::Dressing, "kit"),
    carried("Splint", Kit::Splint, "kit"),
    carried("Medkit", Kit::Medkit, "kit"),
];

/// Kits of one or two kinds, and two slots.
const ONLY_TOURNIQUET: &[Carried] = &[carried("Tourniquet", Kit::Tourniquet, "kit")];
const ONLY_DRESSING: &[Carried] = &[carried("Dressing", Kit::Dressing, "kit")];
const TOURNIQUET_J_AND_LIMB_DRESSING: &[Carried] = &[
    carried("Tourniquet", Kit::TourniquetJ, "kit"),
    carried("Dressing", Kit::DressingLimb, "kit"),
];
const LIMB_TOURNIQUET_AND_DRESSING: &[Carried] = &[
    carried("Tourniquet", Kit::Tourniquet, "kit"),
    carried("Dressing", Kit::Dressing, "kit"),
];
const KIT_SLOT_FIRST: &[Carried] = &[
    carried("In the kit", Kit::Tourniquet, "kit"),
    carried("In the pouch", Kit::Tourniquet, "pouch"),
];
const POUCH_SLOT_FIRST: &[Carried] = &[
    carried("In the pouch", Kit::Tourniquet, "pouch"),
    carried("In the kit", Kit::Tourniquet, "kit"),
];
/// A tourniquet and a dressing that stops half, with the dressing first in the kit.
const DRESSING_AND_TOURNIQUET: &[Carried] = &[
    carried("Dressing", Kit::DressingHalf, "kit"),
    carried("Tourniquet", Kit::Tourniquet, "kit"),
];
/// A dressing for limbs only in the first slot, and one for every site in the second.
const LIMB_DRESSING_THEN_DRESSING: &[Carried] = &[
    carried("Limb dressing", Kit::DressingLimb, "kit"),
    carried("Dressing", Kit::Dressing, "pouch"),
];
/// A tourniquet for limbs, and a dressing for the trunk only.
const TOURNIQUET_AND_TRUNK_DRESSING: &[Carried] = &[
    carried("Tourniquet", Kit::Tourniquet, "kit"),
    carried("Dressing", Kit::DressingTrunk, "kit"),
];
/// A splint that raises to 0.2 in the first slot, and one that raises to 0.9 in the second.
const LOW_THEN_HIGH_SPLINT: &[Carried] = &[
    carried("Splint", Kit::SplintLow, "kit"),
    carried("Long splint", Kit::SplintHigh, "pouch"),
];
const NOTHING: &[Carried] = &[];

/// Where a round goes to open a wound in a zone of a standing body of 1.8 m and radius 0.3 m
/// at [0, 0, -10], shot from the front by a gun 10 m north of it (`bleed_out.rs`): the gun's
/// x, beside the axis of the zone's limb by the wound's `aside`, and the height it fires
/// from.
fn aim(wound: &Wound) -> ([f64; 3], f64) {
    // The axis of the zone's limb, and which way is out; a trunk zone has no limb to be
    // beside.
    let (axis, out, height) = match wound.zone {
        "leg_right" => (0.105, 1.0, 0.4),
        "leg_left" => (-0.105, -1.0, 0.4),
        "abdomen" => (0.0, 0.0, 1.152),
        "pelvis" => (0.0, 0.0, 0.95),
        other => panic!("no gun placement for zone {other}"),
    };
    assert!(
        wound.aside == 0.0 || out != 0.0,
        "no gun placement beside the axis of {}",
        wound.zone
    );
    ([axis + out * wound.aside, 0.0, 0.0], height)
}

/// The slots of the medic's container, in the order the kit names them.
fn slots_of(kit: &[Carried]) -> Vec<&str> {
    let mut named: Vec<&str> = Vec::new();
    for item in kit {
        if !named.contains(&item.slot) {
            named.push(item.slot);
        }
    }
    named
}

/// The range with a harmless gun for every wound, a body at [0, 0, -10] whose zones bleed and
/// break as the wounds say, and a medic `medic_x` metres east of it carrying `kit` in the
/// slots named. The simulation is started, every gun fires in tick 1, and 600 ticks ran.
fn field_at<'a>(
    wounds: &[Wound],
    kit: &'a [Carried],
    medic_x: f64,
) -> (Sim, EntityId, EntityId, Vec<(EntityId, &'a str)>) {
    let mut w = range();
    let mut guns = Vec::new();
    for wound in wounds {
        let (at, height) = aim(wound);
        guns.push(
            w.add_entity(EntityDraft {
                name: format!("gun {}", wound.zone),
                position: at,
                components: vec![Component::Launcher(Launcher {
                    muzzle_height_m: height,
                    ..harmless()
                })],
                ..EntityDraft::default()
            })
            .unwrap(),
        );
    }
    let zones: Vec<HitZone> = wounds
        .iter()
        .map(|wound| {
            let mut zone = HitZone::defaults()
                .into_iter()
                .find(|z| z.name == wound.zone)
                .unwrap();
            zone.bleed_ml_per_min = Some(wound.ml_per_min);
            if wound.bone {
                zone.bone_radius = Some(0.25);
                zone.fracture_above_j = Some(0.0);
            }
            zone.junctional = wound.junctional;
            zone
        })
        .collect();
    // The items are added in reverse, so the one in the first slot has the higher id: the
    // slot order decides, not the order of the ids.
    let mut items = Vec::new();
    for item in kit.iter().rev() {
        let id = w
            .add_entity(EntityDraft {
                name: item.name.to_owned(),
                position: [20.0, 0.0, 20.0],
                components: vec![
                    Component::Item(Item {
                        stack_max: 2,
                        count: 2,
                        ..Item::default()
                    }),
                    Component::Treatment(item.kit.treatment()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        items.push((id, item.name));
    }
    let target = w
        .add_entity(EntityDraft {
            name: "Target".to_owned(),
            position: [0.0, 0.0, -10.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood(1000.0, 1000.0)),
                Component::HitZones(HitZones { zones }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut components = vec![
        Component::Character(Character::default()),
        Component::Health(blood(1000.0, 1000.0)),
    ];
    let slots = slots_of(kit);
    if !slots.is_empty() {
        components.push(Component::Container(Container {
            slots: slots.iter().map(|s| Slot::named(s)).collect(),
            ..Container::default()
        }));
    }
    let medic = w
        .add_entity(EntityDraft {
            name: "Medic".to_owned(),
            position: [medic_x, 0.0, -10.0],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    for (id, _) in &items {
        let slot = kit.iter().find(|c| c.name == items_name(&w, *id)).unwrap();
        w.stow(*id, medic, slot.slot).unwrap();
    }
    let mut sim = Sim::new(w).unwrap();
    sim.step(1);
    // One round a tick, in the order of the wounds: a broken leg puts the body on the ground
    // from the tick the round lands (`zones.rs`), and a round fired in that same tick at the
    // other thigh would fly over a body that lies down. The last wound listed lands last.
    let last = guns.len();
    for (n, gun) in guns.into_iter().enumerate() {
        sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
        for _ in 0..if n + 1 < last { 3 } else { 600 } {
            sim.step(1);
            sim.take_events();
        }
    }
    (sim, target, medic, items)
}

/// The name of the entity `id`.
fn items_name(world: &World, id: EntityId) -> &str {
    &world.entity(id).unwrap().name
}

/// The field with the medic within reach (1.5 m).
fn field<'a>(
    wounds: &[Wound],
    kit: &'a [Carried],
) -> (Sim, EntityId, EntityId, Vec<(EntityId, &'a str)>) {
    field_at(wounds, kit, 1.5)
}

/// What is asked for: a kind, a zone and an item, each left out or named.
#[derive(Clone, Copy, Debug, Default)]
struct Ask {
    kind: Option<TreatKind>,
    zone: Option<&'static str>,
    item: Option<&'static str>,
}

const fn by_default() -> Ask {
    Ask {
        kind: None,
        zone: None,
        item: None,
    }
}

/// What comes of it: the treatment that starts, and the item a unit of which is used up; or a
/// refusal with every one of its words.
#[derive(Clone, Debug, PartialEq)]
enum Expect {
    Treats {
        kind: TreatKind,
        zone: &'static str,
        item: Option<&'static str>,
    },
    Refused(&'static [&'static str]),
}

/// A press that comes before the one asked for, at once, on a zone: a tourniquet by its
/// kind, a dressing by its name, or a press by the rule ([`by_rule`]), done before the next.
#[derive(Clone, Copy)]
enum Before {
    Tourniquet(&'static str),
    Dressing(&'static str),
    ByRule,
}

/// A row of the table: a name, the wounds, the kit, a press that comes before
/// ([`Before`]), what is asked for, and what comes of it.
struct Row {
    name: &'static str,
    wounds: &'static [Wound],
    kit: &'static [Carried],
    before: Option<Before>,
    ask: Ask,
    expect: Expect,
}

/// A row with a press before the one asked for (the rest as [`row`]).
const fn prepared(
    name: &'static str,
    wounds: &'static [Wound],
    kit: &'static [Carried],
    before: Before,
    ask: Ask,
    expect: Expect,
) -> Row {
    Row {
        name,
        wounds,
        kit,
        before: Some(before),
        ask,
        expect,
    }
}

const fn row(
    name: &'static str,
    wounds: &'static [Wound],
    kit: &'static [Carried],
    ask: Ask,
    expect: Expect,
) -> Row {
    Row {
        name,
        wounds,
        kit,
        before: None,
        ask,
        expect,
    }
}

/// What the treatment that starts on `target` says, as `sim.state` lists it.
fn started(sim: &Sim, target: EntityId) -> Option<Treating> {
    sim.treating(target)
}

/// How many units of each item are left, in the order [`field`] lists them (the last of the
/// kit first): 0 for an item that left the world, as its last unit does.
fn counts<'a>(sim: &Sim, items: &[(EntityId, &'a str)]) -> Vec<(&'a str, u32)> {
    items
        .iter()
        .map(|(id, name)| {
            let count = sim
                .world()
                .entity(*id)
                .and_then(|e| e.item())
                .map_or(0, |i| i.count);
            (*name, count)
        })
        .collect()
}

/// Whether a wound at `ml_per_min` alone downs this body within [`HEAVY_MIN`] minutes.
fn heavy(ml_per_min: f64) -> bool {
    ml_per_min * HEAVY_MIN >= 1750.0
}

/// Steps until the treatment on `target` is done, at most `ticks` ticks.
fn finish(sim: &mut Sim, target: EntityId, ticks: u32) {
    for _ in 0..ticks {
        sim.step(1);
        sim.take_events();
        if sim.treating(target).is_none() {
            return;
        }
    }
}

const R_THIGH_200: Wound = wound("leg_right", 200.0);
const R_THIGH_100: Wound = wound("leg_right", 100.0);
const L_THIGH_100: Wound = wound("leg_left", 100.0);
const L_THIGH_150: Wound = wound("leg_left", 150.0);
const L_THIGH_200: Wound = wound("leg_left", 200.0);
const R_THIGH_150: Wound = wound("leg_right", 150.0);
const ABDOMEN_150: Wound = wound("abdomen", 150.0);
const ABDOMEN_300: Wound = wound("abdomen", 300.0);
const ABDOMEN_100: Wound = wound("abdomen", 100.0);
const ABDOMEN_1000: Wound = wound("abdomen", 1000.0);
/// An abdomen that gushes before a dressing: dressed with one that stops half, it still
/// seeps 1000 mL/min (the most a zone may bleed is 2000).
const ABDOMEN_2000: Wound = wound("abdomen", 2000.0);
const R_THIGH_300: Wound = wound("leg_right", 300.0);
/// A left thigh shot 9.5 cm beside the axis of the leg (its zone is 12 cm wide): the round
/// crosses 14.7 cm of it, so the leg works at 0.27 where one through the axis leaves it at 0.
const L_THIGH_ASIDE_100: Wound = Wound {
    zone: "leg_left",
    ml_per_min: 100.0,
    bone: false,
    junctional: false,
    aside: 0.095,
};

/// A right thigh any round breaks, bleeding nothing.
const R_LEG_BROKEN: Wound = Wound {
    zone: "leg_right",
    ml_per_min: 0.0,
    bone: true,
    junctional: false,
    aside: 0.0,
};

/// The pelvis as a junction, bleeding 250 mL/min.
const PELVIS_J_250: Wound = Wound {
    zone: "pelvis",
    ml_per_min: 250.0,
    bone: false,
    junctional: true,
    aside: 0.0,
};

/// The table: every kind, wounds in several zones, and what is carried.
fn table() -> Vec<Row> {
    vec![
        // Nothing named: the bleeding decides the kind, the kind the zone.
        row(
            "a limb that bleeds heavy gets a tourniquet",
            &[R_THIGH_200],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        row(
            "a limb that bleeds light gets a dressing",
            &[R_THIGH_100],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_right",
                item: Some("Dressing"),
            },
        ),
        row(
            "a trunk that bleeds heavy gets a dressing: no tourniquet reaches it",
            &[ABDOMEN_300],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        row(
            "the worst wound overall decides: a trunk over a limb",
            &[R_THIGH_100, ABDOMEN_150],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        // The worst wound first, always: the worst zone where something carried, a
        // tourniquet or a dressing, has work is the zone treated. A trunk that gushes gets
        // the dressing, though the heavy thigh beside it could take the tourniquet; the
        // dressing (nine tenths) leaves the trunk at 30, and the second press goes to the
        // thigh.
        row(
            "the worst wound first: a trunk that gushes gets the dressing, though a heavy limb is there",
            &[R_THIGH_200, ABDOMEN_300],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        prepared(
            "the second press, the trunk dressed: the heavy thigh gets the tourniquet",
            &[R_THIGH_200, ABDOMEN_300],
            FULL,
            Before::ByRule,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        // A trunk 1000 open and a thigh at 300: the dressing on the trunk (which leaves it
        // at 100); the second press: the tourniquet on the thigh, heavy.
        row(
            "a trunk 1000 open and a thigh at 300: the dressing on the trunk",
            &[ABDOMEN_1000, R_THIGH_300],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        prepared(
            "a trunk 1000 open and a thigh at 300, the second press: the tourniquet on the thigh",
            &[ABDOMEN_1000, R_THIGH_300],
            FULL,
            Before::ByRule,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        // A limb that bleeds light, a trunk that bleeds light: the dressing goes on the
        // worst zone a carried dressing has work on, the trunk.
        row(
            "the worst wound overall decides among light wounds: a trunk over a limb",
            &[R_THIGH_100, ABDOMEN_150],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        row(
            "a tie goes to the body's zone order (leg_left before leg_right)",
            &[R_THIGH_150, L_THIGH_150],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_left",
                item: Some("Dressing"),
            },
        ),
        row(
            "a junction that gushes gets the tourniquet that goes on junctions",
            &[PELVIS_J_250],
            TOURNIQUET_J_AND_LIMB_DRESSING,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "pelvis",
                item: Some("Tourniquet"),
            },
        ),
        row(
            "a junction that gushes, and the carried tourniquet goes on limbs only: a dressing",
            &[PELVIS_J_250],
            LIMB_TOURNIQUET_AND_DRESSING,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "pelvis",
                item: Some("Dressing"),
            },
        ),
        // What is carried.
        row(
            "a tourniquet only, and the limb gushes: it goes on",
            &[R_THIGH_200],
            ONLY_TOURNIQUET,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        row(
            "a tourniquet only, and the limb bleeds light: refused, and the sentence says \
             kind tourniquet forces one",
            &[R_THIGH_100],
            ONLY_TOURNIQUET,
            by_default(),
            Expect::Refused(&[
                "carries no dressing",
                "light",
                "\"tourniquet\" to force one",
            ]),
        ),
        row(
            "a tourniquet only, and a trunk gushes: refused, nothing reaches it",
            &[ABDOMEN_300],
            ONLY_TOURNIQUET,
            by_default(),
            Expect::Refused(&["carries no dressing", "Tourniquet"]),
        ),
        row(
            "nothing carried: refused, saying so",
            &[R_THIGH_200],
            NOTHING,
            by_default(),
            Expect::Refused(&["carries no treatment item"]),
        ),
        row(
            "ties by slot order: the first slot's tourniquet, whatever the ids",
            &[R_THIGH_200],
            KIT_SLOT_FIRST,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("In the kit"),
            },
        ),
        row(
            "ties by slot order, the other way round: still the first slot's",
            &[R_THIGH_200],
            POUCH_SLOT_FIRST,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("In the pouch"),
            },
        ),
        // A kind named.
        row(
            "kind tourniquet on a limb that bleeds light: it asks, it goes on",
            &[R_THIGH_100],
            FULL,
            Ask {
                kind: Some(TreatKind::Tourniquet),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        row(
            "kind tourniquet and only a trunk bleeds: nothing it can treat",
            &[ABDOMEN_300],
            FULL,
            Ask {
                kind: Some(TreatKind::Tourniquet),
                zone: None,
                item: None,
            },
            // The sentence of a kind without an item: what is carried, and that none of the
            // kind goes on a zone with work.
            Expect::Refused(&[
                "`treat.kind` is tourniquet without `treat.item`",
                "none that goes on a zone with work",
            ]),
        ),
        row(
            "kind dressing on a limb that gushes: the kind wins",
            &[R_THIGH_200],
            FULL,
            Ask {
                kind: Some(TreatKind::Dressing),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_right",
                item: Some("Dressing"),
            },
        ),
        // A round through a limb costs it the share of the body's depth it crossed, whatever
        // it does to the health (`zones.rs`, *A wound*): a thigh that bleeds is a leg that
        // works below one half, so a splint has work there, ranked by the function.
        row(
            "kind splint on a thigh that bleeds: the round cost the leg, so it goes on",
            &[R_THIGH_200],
            FULL,
            Ask {
                kind: Some(TreatKind::Splint),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Splint,
                zone: "leg_right",
                item: Some("Splint"),
            },
        ),
        row(
            "kind splint on a trunk that gushes: no limb to splint",
            &[ABDOMEN_300],
            FULL,
            Ask {
                kind: Some(TreatKind::Splint),
                zone: None,
                item: None,
            },
            Expect::Refused(&[
                "`treat.kind` is splint without `treat.item`",
                "none that goes on a zone with work",
            ]),
        ),
        row(
            "kind heal: no zone, the carried medkit",
            &[R_THIGH_200],
            FULL,
            Ask {
                kind: Some(TreatKind::Heal),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Heal,
                zone: "",
                item: Some("Medkit"),
            },
        ),
        row(
            "kind splint and no splint carried: refused, listing what is",
            &[R_LEG_BROKEN],
            ONLY_DRESSING,
            Ask {
                kind: Some(TreatKind::Splint),
                zone: None,
                item: None,
            },
            Expect::Refused(&["carries no splint", "Dressing"]),
        ),
        // A splint ranks by what the limb's wounds leave it (`Limbs::wound_function`, the
        // number the named zone judges too); bleeding plays no part. A break costs the limb
        // all its function at once (`Limbs::fracture`), so the broken leg is a limb that
        // works at 0 as the gushing thigh does: a tie, and the first in the order of the
        // body's zones is the left leg. (Until 2026-12-31 the comment here said the broken
        // leg kept a wound share of 1: it never did; the tie decided.)
        row(
            "kind splint, a leg its wounds spent and a broken leg, both at 0: the body's zone \
             order decides, the left first",
            &[L_THIGH_200, R_LEG_BROKEN],
            FULL,
            Ask {
                kind: Some(TreatKind::Splint),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Splint,
                zone: "leg_left",
                item: Some("Splint"),
            },
        ),
        // Where nothing bleeds that a carried tourniquet or dressing treats, the splint goes
        // on the limb that works worst, a broken bone included (2026-12-31): a press on a
        // broken leg that bleeds nothing splints it.
        row(
            "a broken leg that bleeds nothing gets the splint by default: nothing bleeds that \
             a tourniquet or a dressing treats",
            &[R_LEG_BROKEN],
            FULL,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Splint,
                zone: "leg_right",
                item: Some("Splint"),
            },
        ),
        row(
            "a broken leg that bleeds nothing, and no splint carried: refused, saying what is",
            &[R_LEG_BROKEN],
            LIMB_TOURNIQUET_AND_DRESSING,
            by_default(),
            Expect::Refused(&[
                "`treat.kind` is dressing without `treat.item`",
                "none that goes on a zone with work",
            ]),
        ),
        // A torso dressed that still seeps 1000 is still the worst zone where something
        // carried has work: it gets the dressing again, though no tourniquet goes on it and
        // the thigh beside it bleeds heavy (a second dressing stops its share of what is
        // still open).
        prepared(
            "a torso dressed that still seeps 1000 gets the dressing again before a heavy thigh",
            &[ABDOMEN_2000, R_THIGH_300],
            DRESSING_AND_TOURNIQUET,
            Before::Dressing("abdomen"),
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        // Where only a tourniquet has work on the worst zone and it bleeds light, a dressing
        // goes on the worst zone where one has work: the trunk here, the carried dressing
        // being for trunks, though the thigh bleeds more.
        row(
            "only a tourniquet has work on the worst zone and it bleeds light: a dressing on \
             the worst zone where one has work",
            &[R_THIGH_150, ABDOMEN_100],
            TOURNIQUET_AND_TRUNK_DRESSING,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        // A splint ranks by the lowest function (`TreatRank::Function`), and the item taken
        // is the first in slot order with work on the leg that ranks first. The right thigh,
        // shot through its axis, works at 0; the left, shot beside its axis, at 0.27. The
        // splint in the first slot raises to 0.2, so it has work on the right leg only; the
        // one in the second slot raises to 0.9, work on both. The right leg ranks first, and
        // the first slot's splint is the one taken.
        row(
            "kind splint, two legs below the share: the leg that works worst gets the first \
             splint in slot order that goes on it",
            &[R_THIGH_100, L_THIGH_ASIDE_100],
            LOW_THEN_HIGH_SPLINT,
            Ask {
                kind: Some(TreatKind::Splint),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Splint,
                zone: "leg_right",
                item: Some("Splint"),
            },
        ),
        // The first item of the kind in slot order that has work on the zone judged: the
        // limb dressing in slot 1 goes on no abdomen, so the one in slot 2 is taken.
        row(
            "the first of the kind that goes on the zone, not the first of the kind",
            &[ABDOMEN_300, R_THIGH_100],
            LIMB_DRESSING_THEN_DRESSING,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        row(
            "kind given and item left out: the first of the kind with work on the zone",
            &[ABDOMEN_300, R_THIGH_100],
            LIMB_DRESSING_THEN_DRESSING,
            Ask {
                kind: Some(TreatKind::Dressing),
                zone: None,
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        // The limb wound only: the limb dressing in slot 1 is the first with work there.
        row(
            "the first of the kind with work is the first in slot order when it goes on",
            &[R_THIGH_100],
            LIMB_DRESSING_THEN_DRESSING,
            by_default(),
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_right",
                item: Some("Limb dressing"),
            },
        ),
        // A kind given, a zone given, no item: the first of the kind with work on that zone.
        row(
            "kind given and zone given and item left out: the first of the kind with work there",
            &[ABDOMEN_300, R_THIGH_100],
            LIMB_DRESSING_THEN_DRESSING,
            Ask {
                kind: Some(TreatKind::Dressing),
                zone: Some("abdomen"),
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        // A zone named, the item left out: heavy is judged on that zone.
        row(
            "zone named and it gushes: a tourniquet there",
            &[ABDOMEN_300, R_THIGH_200],
            FULL,
            Ask {
                kind: None,
                zone: Some("leg_right"),
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Tourniquet,
                zone: "leg_right",
                item: Some("Tourniquet"),
            },
        ),
        row(
            "zone named and it bleeds light: a dressing there, though another gushes",
            &[ABDOMEN_300, R_THIGH_100],
            FULL,
            Ask {
                kind: None,
                zone: Some("leg_right"),
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_right",
                item: Some("Dressing"),
            },
        ),
        row(
            "zone named on a trunk that gushes: a dressing there",
            &[ABDOMEN_300],
            FULL,
            Ask {
                kind: None,
                zone: Some("abdomen"),
                item: None,
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "abdomen",
                item: Some("Dressing"),
            },
        ),
        row(
            "zone named and it bleeds light, a tourniquet only: refused, kind forces it",
            &[R_THIGH_100],
            ONLY_TOURNIQUET,
            Ask {
                kind: None,
                zone: Some("leg_right"),
                item: None,
            },
            Expect::Refused(&["carries no dressing", "\"tourniquet\" to force one"]),
        ),
        // An item named, the zone left out: its kind decides the zone.
        // Both legs at 0 (the gushing thigh spent, the other broken): the body's zone order.
        row(
            "the splint named, two legs at 0: the body's zone order decides, the left first",
            &[L_THIGH_200, R_LEG_BROKEN],
            FULL,
            Ask {
                kind: None,
                zone: None,
                item: Some("Splint"),
            },
            Expect::Treats {
                kind: TreatKind::Splint,
                zone: "leg_left",
                item: Some("Splint"),
            },
        ),
        row(
            "the dressing named goes on the leg that gushes, not on the broken one",
            &[L_THIGH_200, R_LEG_BROKEN],
            FULL,
            Ask {
                kind: None,
                zone: None,
                item: Some("Dressing"),
            },
            Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_left",
                item: Some("Dressing"),
            },
        ),
        // A second press: the worst that still has work.
        Row {
            name: "a zone under a tourniquet is no candidate: the next wound gets the dressing",
            wounds: &[R_THIGH_200, L_THIGH_100],
            kit: FULL,
            before: Some(Before::Tourniquet("leg_right")),
            ask: by_default(),
            expect: Expect::Treats {
                kind: TreatKind::Dressing,
                zone: "leg_left",
                item: Some("Dressing"),
            },
        },
        Row {
            name: "a zone under a tourniquet, a tourniquet only, the next bleeds light: refused",
            wounds: &[R_THIGH_200, L_THIGH_100],
            kit: ONLY_TOURNIQUET,
            before: Some(Before::Tourniquet("leg_right")),
            ask: by_default(),
            expect: Expect::Refused(&["carries no dressing", "\"tourniquet\" to force one"]),
        },
        row(
            "nothing is wrong with the body: nothing to treat",
            &[],
            FULL,
            by_default(),
            Expect::Refused(&[
                "`treat.kind` is dressing without `treat.item`",
                "none that goes on a zone with work",
            ]),
        ),
    ]
}

/// A treatment of `target` with its zone, its item and its kind left out: the rule chooses.
fn by_rule(target: EntityId) -> Treat {
    Treat {
        target,
        zone: None,
        item: None,
        kind: None,
        duration_s: None,
        remove: false,
    }
}

#[test]
fn the_zone_and_the_item_are_chosen_by_what_the_kind_mends_and_what_is_carried() {
    assert!(heavy(200.0) && heavy(175.0), "a gushing limb is heavy");
    assert!(
        !heavy(174.0) && !heavy(150.0) && !heavy(100.0),
        "an ooze is light"
    );
    for row in table() {
        let (mut sim, target, medic, items) = field(row.wounds, row.kit);
        match row.before {
            None => {}
            Some(Before::Tourniquet(zone)) => {
                sim.treat(medic, Treat::tourniquet(target, zone, 0.0))
                    .unwrap();
                sim.step(1);
                sim.take_events();
                assert_eq!(
                    sim.wounds(target)
                        .find(|w| w.zone == zone)
                        .map(|w| w.tourniquet),
                    Some(true),
                    "{}",
                    row.name
                );
            }
            Some(Before::Dressing(zone)) => {
                // The dressing by name, and the ticks it takes: on, the zone seeps a tenth.
                sim.treat(medic, Treat::with_item(target, Some(zone), "Dressing"))
                    .unwrap();
                for _ in 0..300 {
                    sim.step(1);
                }
                sim.take_events();
                let wound = sim
                    .wounds(target)
                    .find(|w| w.zone == zone)
                    .unwrap_or_else(|| panic!("{}: no wound on {zone}", row.name));
                assert!(wound.dressed, "{}: {wound:?}", row.name);
            }
            Some(Before::ByRule) => {
                // A press by the rule before the one asked for, done to the end.
                sim.treat(medic, by_rule(target))
                    .unwrap_or_else(|e| panic!("{}: the press before: {e}", row.name));
                assert!(
                    started(&sim, target).is_some(),
                    "{}: the press before started nothing",
                    row.name
                );
                finish(&mut sim, target, 1200);
                assert!(sim.treating(target).is_none(), "{}", row.name);
            }
        }
        // What is carried when the press asked for comes: a unit of the item chosen is used
        // up by it, and of nothing else, whatever the press before used.
        let before_press = counts(&sim, &items);
        let treat = Treat {
            target,
            zone: row.ask.zone.map(str::to_owned),
            item: row.ask.item.map(str::to_owned),
            kind: row.ask.kind,
            duration_s: None,
            remove: false,
        };
        match &row.expect {
            Expect::Treats { kind, zone, item } => {
                sim.treat(medic, treat.clone())
                    .unwrap_or_else(|e| panic!("{}: {e}", row.name));
                let got = started(&sim, target)
                    .unwrap_or_else(|| panic!("{}: nothing started", row.name));
                assert_eq!(got.kind, *kind, "{}", row.name);
                assert_eq!(got.zone, *zone, "{}", row.name);
                let events = sim.take_events();
                let said = events.iter().find_map(|e| match &e.kind {
                    EventKind::Treating { zone, kind, .. } => Some((zone.clone(), *kind)),
                    _ => None,
                });
                assert_eq!(
                    said,
                    Some(((*zone).to_owned(), *kind)),
                    "{}: the event says the zone and the kind chosen",
                    row.name
                );
                // Done: a unit of the item chosen is used up, and of no other.
                finish(&mut sim, target, 1200);
                assert!(sim.treating(target).is_none(), "{}", row.name);
                let left = counts(&sim, &items);
                for (name, count) in &left {
                    let was = before_press
                        .iter()
                        .find(|(n, _)| *n == *name)
                        .map_or(0, |(_, c)| *c);
                    let used = u32::from(*item == Some(*name));
                    assert_eq!(
                        *count,
                        was - used,
                        "{}: {name} (the press before left {before_press:?})",
                        row.name
                    );
                }
                if let Some(item) = item {
                    assert!(
                        left.iter().any(|(n, _)| n == item),
                        "{}: the item {item} is not among {left:?}",
                        row.name
                    );
                }
            }
            Expect::Refused(needles) => {
                let before = sim.state_hash();
                let err = sim
                    .treat(medic, treat.clone())
                    .expect_err(&format!("{} should be refused", row.name));
                let msg = err.to_string();
                for needle in *needles {
                    assert!(
                        msg.contains(needle),
                        "{}: `{msg}` lacks `{needle}`",
                        row.name
                    );
                }
                assert_eq!(sim.state_hash(), before, "{}: {msg}", row.name);
                assert!(sim.take_events().is_empty(), "{}: {msg}", row.name);
            }
        }
    }
}

#[test]
fn a_treatment_by_default_is_the_one_asked_for_by_name_to_the_bit() {
    let (mut by_default, target, medic, _) = field(&[R_THIGH_200, ABDOMEN_300], FULL);
    let (mut by_name, target2, medic2, _) = field(&[R_THIGH_200, ABDOMEN_300], FULL);
    assert_eq!(by_default.state_hash(), by_name.state_hash());
    by_default.treat(medic, by_rule(target)).unwrap();
    // The dressing of the kit, by name, on the trunk that gushes: the worst wound first
    // (2026-12-30), whatever the heavy thigh beside it could take.
    by_name
        .treat(
            medic2,
            Treat::with_item(target2, Some("abdomen"), "Dressing"),
        )
        .unwrap();
    assert_eq!(
        started(&by_default, target),
        started(&by_name, target2),
        "the same treatment starts"
    );
    assert_eq!(by_default.state_hash(), by_name.state_hash());
    let mut events = Vec::new();
    let mut events2 = Vec::new();
    for _ in 0..700 {
        by_default.step(1);
        events.extend(by_default.take_events());
        by_name.step(1);
        events2.extend(by_name.take_events());
    }
    assert_eq!(by_default.state_hash(), by_name.state_hash());
    let kinds = |log: &[Event]| log.iter().map(|e| e.kind.name()).collect::<Vec<_>>();
    assert_eq!(
        kinds(&events),
        kinds(&events2),
        "{events:?} against {events2:?}"
    );
    assert_eq!(kinds(&events), ["treating", "treated"]);
}

#[test]
fn a_treatment_by_default_is_checked_before_it_runs_and_names_what_is_wrong() {
    let (mut sim, target, medic, _) = field(&[R_THIGH_100], ONLY_TOURNIQUET);
    let light = by_rule(target);
    let err = sim.check_treat(medic, &light).unwrap_err();
    assert!(
        err.to_string().contains("\"tourniquet\" to force one"),
        "{err}"
    );
    // The kind forces the tourniquet: the same check passes.
    let forced = Treat {
        kind: Some(TreatKind::Tourniquet),
        ..light.clone()
    };
    sim.check_treat(medic, &forced).unwrap();
    // By default it is refused too, changing nothing; forced, it starts.
    let before = sim.state_hash();
    let refused = sim.treat(medic, light).unwrap_err().to_string();
    assert!(refused.contains("\"tourniquet\" to force one"), "{refused}");
    assert_eq!(sim.state_hash(), before);
    sim.treat(medic, forced).unwrap();
    assert_eq!(
        started(&sim, target).map(|t| t.kind),
        Some(TreatKind::Tourniquet)
    );
    // A treater out of reach is refused as ever, by the default as by name.
    let (far, target, medic, _) = field_at(&[R_THIGH_200], ONLY_TOURNIQUET, 3.5);
    let e = far.check_treat(medic, &by_rule(target)).unwrap_err();
    assert!(e.to_string().contains("come within reach"), "{e}");
}

/// What the zone `zone` of the character `target` bleeds now, mL/min.
fn rate(sim: &Sim, target: EntityId, zone: &str) -> f64 {
    sim.wounds(target)
        .find(|w| w.zone == zone)
        .map_or(0.0, |w| w.ml_per_min)
}

#[test]
fn a_torso_dressed_that_still_seeps_is_dressed_first_and_the_thigh_gets_the_tourniquet_after() {
    let (mut sim, target, medic, items) =
        field(&[ABDOMEN_2000, R_THIGH_300], DRESSING_AND_TOURNIQUET);
    // A dressing that stops half is on the trunk: of its 2000 it still seeps 1000, more than
    // the thigh's 300.
    sim.treat(medic, Treat::with_item(target, Some("abdomen"), "Dressing"))
        .unwrap();
    finish(&mut sim, target, 1200);
    assert_eq!(rate(&sim, target, "abdomen"), 1000.0);
    assert_eq!(rate(&sim, target, "leg_right"), 300.0);
    // The first press by the rule: the trunk is the worst zone where something carried has
    // work, so it gets the dressing (the last unit), not the thigh the tourniquet.
    sim.treat(medic, by_rule(target)).unwrap();
    let got = started(&sim, target).unwrap();
    assert_eq!(got.kind, TreatKind::Dressing, "the worst wound first");
    assert_eq!(got.zone, "abdomen");
    finish(&mut sim, target, 1200);
    assert_eq!(
        counts(&sim, &items),
        vec![("Tourniquet", 2), ("Dressing", 0)]
    );
    // The second press: nothing dressed is carried, and the thigh bleeds heavy: the
    // tourniquet goes on it.
    sim.treat(medic, by_rule(target)).unwrap();
    let got = started(&sim, target).unwrap();
    assert_eq!(got.kind, TreatKind::Tourniquet);
    assert_eq!(got.zone, "leg_right");
    finish(&mut sim, target, 1200);
    assert_eq!(
        counts(&sim, &items),
        vec![("Tourniquet", 1), ("Dressing", 0)]
    );
    assert_eq!(rate(&sim, target, "leg_right"), 0.0);
    // A third press: only the trunk has work left for a dressing, and none is carried: the
    // sentence says so, naming the tourniquet it still carries as what forces one.
    let err = sim.treat(medic, by_rule(target)).unwrap_err().to_string();
    assert!(
        err.contains("carries no dressing") && err.contains("Tourniquet"),
        "{err}"
    );
}

#[test]
fn a_splint_by_kind_goes_on_the_limb_that_works_worst_and_takes_the_first_splint_that_goes_on_it() {
    let (mut sim, target, medic, items) =
        field(&[R_THIGH_100, L_THIGH_ASIDE_100], LOW_THEN_HIGH_SPLINT);
    // What the rounds left the legs: the right, through its axis, at nothing; the left,
    // 9.5 cm beside it, at 0.27: above the first slot's 0.2 and below the second's 0.9.
    let limbs = &sim.body(target).unwrap().limbs;
    let right = limbs.wound_function(Limb::LegRight);
    let left = limbs.wound_function(Limb::LegLeft);
    assert_eq!(
        right, 0.0,
        "a round through the axis costs a limb all it has"
    );
    assert!(
        (0.2..0.9).contains(&left) && left < 0.5,
        "a round beside the axis leaves the limb at {left}"
    );
    // The leg that works worst is the right one; the first splint in slot order with work
    // there is the first slot's, which raises it to 0.2 and not to 0.9.
    sim.treat(
        medic,
        Treat {
            kind: Some(TreatKind::Splint),
            ..by_rule(target)
        },
    )
    .unwrap();
    let got = started(&sim, target).unwrap();
    assert_eq!(got.kind, TreatKind::Splint);
    assert_eq!(got.zone, "leg_right");
    finish(&mut sim, target, 1200);
    assert_eq!(
        counts(&sim, &items),
        vec![("Long splint", 2), ("Splint", 1)]
    );
    let limbs = &sim.body(target).unwrap().limbs;
    assert_eq!(limbs.wound_function(Limb::LegRight), 0.2);
    assert_eq!(
        limbs.wound_function(Limb::LegLeft),
        left,
        "the other leg is as it was"
    );
    // The next press of the kind: the right leg still works worst (0.2 against 0.27), and the
    // one splint that goes on it now is the second slot's, which raises it to 0.9.
    sim.treat(
        medic,
        Treat {
            kind: Some(TreatKind::Splint),
            ..by_rule(target)
        },
    )
    .unwrap();
    let got = started(&sim, target).unwrap();
    assert_eq!(got.kind, TreatKind::Splint);
    assert_eq!(got.zone, "leg_right");
    finish(&mut sim, target, 1200);
    assert_eq!(
        counts(&sim, &items),
        vec![("Long splint", 1), ("Splint", 1)]
    );
    assert_eq!(
        sim.body(target)
            .unwrap()
            .limbs
            .wound_function(Limb::LegRight),
        0.9
    );
    // Then the left leg, with the last long splint.
    sim.treat(
        medic,
        Treat {
            kind: Some(TreatKind::Splint),
            ..by_rule(target)
        },
    )
    .unwrap();
    let got = started(&sim, target).unwrap();
    assert_eq!(got.zone, "leg_left");
    finish(&mut sim, target, 1200);
    assert_eq!(
        counts(&sim, &items),
        vec![("Long splint", 0), ("Splint", 1)]
    );
    assert_eq!(
        sim.body(target)
            .unwrap()
            .limbs
            .wound_function(Limb::LegLeft),
        0.9
    );
    // Then nothing is left to splint: the first slot's splint is still carried, and goes on
    // no limb that works below its 0.2.
    let err = sim
        .treat(
            medic,
            Treat {
                kind: Some(TreatKind::Splint),
                ..by_rule(target)
            },
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("`treat.kind` is splint without `treat.item`")
            && err.contains("none that goes on a zone with work"),
        "{err}"
    );
}
