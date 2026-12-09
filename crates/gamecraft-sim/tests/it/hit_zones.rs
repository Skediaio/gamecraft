//! Hit zones, plates and the tissue rule (`docs/design/ballistics.md`, *Bodies*): a round asks
//! where it hit a character that has zones and what it costs there; a plate over a zone stops
//! it, lets it through or bounces it off; a round leaves energy in tissue in proportion to its
//! path and can go through one body into the next; a character without zones takes the damage
//! it always did, bit for bit.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Input, Sim, Stance};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, HitZones, Launcher, Material, Plate,
    PlateFacing, PlateSides, Plates, World,
};

/// How far an M855 has dropped 100 m from the muzzle: its time of flight is about 0.11 s, so
/// a gun that should hit `y` metres high fires from `y` and this much higher.
const DROP_100_M: f64 = 0.06;

/// An M855: 62 gr at 922 m/s, G7 0.151 lb/in2, with a steel tip (a penetrator of 0.6), no
/// spread, going `depth` metres through tissue (`None`: it stops in the first zone).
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

fn material(
    resistance_mpa: f64,
    hard: bool,
    ricochet_deg: f64,
    deflect_mrad_per_m: f64,
) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard,
        ricochet_deg,
        deflect_mrad_per_m,
        density_kg_m3: None,
        wear: None,
    }
}

/// A big flat world (1024 m) without wind, with a steel and a ceramic plate in its table.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials
        .insert("sheet_steel".into(), material(5400.0, true, 20.0, 100.0));
    w.materials
        .insert("ceramic_plate".into(), material(5000.0, true, 25.0, 60.0));
    w
}

/// A launcher on a post (not a character) that fires from `muzzle_height_m`.
fn add_gun(w: &mut World, at: [f64; 3], mut launcher: Launcher, muzzle_height_m: f64) -> EntityId {
    launcher.muzzle_height_m = muzzle_height_m;
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: at,
        components: vec![Component::Launcher(launcher)],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// Someone at `position`, facing north, with hit zones when `zones` or `plates` is given.
fn add_body(
    w: &mut World,
    position: [f64; 3],
    zones: Option<HitZones>,
    plates: Option<Plates>,
) -> EntityId {
    add_body_facing(w, position, 0.0, zones, plates)
}

/// Someone at `position` turned `facing_deg`, with hit zones when `zones` or `plates` is
/// given.
fn add_body_facing(
    w: &mut World,
    position: [f64; 3],
    facing_deg: f64,
    zones: Option<HitZones>,
    plates: Option<Plates>,
) -> EntityId {
    let mut components = vec![
        Component::Character(crate::common::at_rest(Character::default())),
        Component::Health(Health::default()),
    ];
    components.extend(zones.map(Component::HitZones));
    components.extend(plates.map(Component::Plates));
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        rotation_y_deg: facing_deg,
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn a_plate(zone: &str, facing: impl Into<PlateSides>, material: &str, thickness_m: f64) -> Plate {
    Plate {
        zone: zone.into(),
        facing: facing.into(),
        material: material.into(),
        thickness_m,
        ..Plate::default()
    }
}

/// A plate over a band of its zone: `from` and `to` are shares of the zone's own band, from
/// its lower end (0) to its upper end (1).
fn banded(
    zone: &str,
    facing: impl Into<PlateSides>,
    material: &str,
    thickness_m: f64,
    from: f64,
    to: f64,
) -> Plate {
    Plate {
        from,
        to,
        ..a_plate(zone, facing, material, thickness_m)
    }
}

/// A helmet of 6.35 mm of steel all around the head, from `from` to `to` of the head's band.
/// The default `head` is a sphere of 24 cm centred 1.674 m over the feet whose band runs from
/// 1.548 m (0.86 of 1.8 m) to 1.80 m, so a rim at `from` 0.45 is 1.661 m high: the openings
/// of the ears, just under the eyes, on a 1.8 m body. (The recommended helmet is
/// [`combat_helmet`]: this one tests the mechanism.)
fn helmet(from: f64, to: f64) -> Plates {
    Plates {
        plates: vec![banded(
            "head",
            PlateFacing::All,
            "sheet_steel",
            0.00635,
            from,
            to,
        )],
    }
}

/// A vest: 6.35 mm of steel front and back over the thorax.
fn vest() -> Plates {
    Plates {
        plates: vec![
            a_plate("thorax", PlateFacing::Front, "sheet_steel", 0.00635),
            a_plate("thorax", PlateFacing::Back, "sheet_steel", 0.00635),
        ],
    }
}

/// Starts, fires one round from `gun`, steps until its flight ends: every event, in order.
fn shoot(w: World, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    (sim, all)
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn one(events: &[Event], name: &str) -> EventKind {
    let found = of_kind(events, name);
    assert_eq!(found.len(), 1, "{name}: {:?}", names(events));
    found[0].kind.clone()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

fn health(sim: &Sim, id: EntityId) -> f64 {
    sim.world().entity(id).unwrap().health().unwrap().current
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

#[test]
fn a_head_hit_downs_and_an_arm_hit_does_not_and_wounds_the_arm() {
    let mut w = range();
    // The head: a sphere of 12 cm centred 1.674 m over the feet, 24 cm from face to back; a
    // round with 20 cm of depth stops in it.
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), 1.674);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target: hit,
        zone,
        plate,
        point,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(zone.as_deref(), Some("head"));
    assert_eq!(plate, None);
    // It went in at the head's front surface, 12 cm before the body's axis.
    assert!(
        close(point[2], -9.88, 0.01) && close(point[1], 1.674, 0.02),
        "{point:?}"
    );
    assert!(depth_m.is_some_and(|d| close(d, 0.2, 0.001)), "{depth_m:?}");
    let EventKind::Down {
        target: down,
        zone: down_zone,
        ..
    } = one(&events, "down")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(down, target);
    assert_eq!(down_zone.as_deref(), Some("head"));
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
    assert!(!sim.body(target).unwrap().limbs.wounded());

    // The right arm, 10.8 cm wide, hit along its axis: the round spends 43 % of a 25 cm depth
    // in it and goes on; the arm loses that much function; nobody is down.
    let mut w = range();
    let gun = add_gun(&mut w, [0.216, 0.0, 0.0], m855(Some(0.25)), 1.1);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Penetrate {
        target: through,
        zone,
        material,
        thickness_m,
        entry_energy_j,
        energy_j,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, target);
    assert_eq!(zone.as_deref(), Some("arm_right"));
    assert_eq!(material, None, "a body is not a material");
    assert!(close(thickness_m, 0.108, 0.004), "{thickness_m}");
    // At 10 m the round carries about 1670 J; 43 % of it stays in the arm.
    assert!(
        entry_energy_j > 1650.0 && entry_energy_j < 1690.0,
        "{entry_energy_j}"
    );
    let kept = energy_j / entry_energy_j;
    assert!(kept > 0.55 && kept < 0.58, "kept {kept}");
    // Out of the arm and out of the body: nothing else is in its way, and it ends in the ground.
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, None, "{:?}", names(&events));
    assert!(of_kind(&events, "down").is_empty());
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.arm_right, 1.0 - 0.108 / 0.25, 0.02),
        "{limbs:?}"
    );
    assert_eq!(limbs.arm_left, 1.0);
    let h = health(&sim, target);
    // 720 J in the arm, 0.6 of the damage: about 21.6.
    assert!(h > 76.0 && h < 80.0, "{h}");
    assert_eq!(sim.layers_crossed(), 1);

    // A round with no depth of its own stops in the first zone: in the arm, which it disables.
    let mut w = range();
    let gun = add_gun(&mut w, [0.216, 0.0, 0.0], m855(None), 1.1);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target: hit,
        zone,
        depth_m,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(zone.as_deref(), Some("arm_right"));
    assert!(
        depth_m.is_some_and(|d| close(d, 0.108, 0.004)),
        "{depth_m:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    assert_eq!(sim.body(target).unwrap().limbs.arm_right, 0.0);
    assert!(close(
        health(&sim, target),
        100.0 - 1670.0 * 0.05 * 0.6,
        2.0
    ));
}

#[test]
fn a_steel_plate_stops_a_556_at_100_m_on_the_thorax_and_the_abdomen_below_takes_the_hit() {
    {
        let mut w = range();
        // Aimed 6 cm high: at 100 m the round has dropped 6 cm.
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.46);
        let target = add_body_facing(&mut w, [0.0, 0.0, -100.0], 180.0, None, Some(vest()));
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit {
            target: hit,
            zone,
            plate,
            material,
            depth_m,
            point,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!(zone.as_deref(), Some("thorax"));
        assert_eq!(plate.as_deref(), Some("sheet_steel"));
        assert_eq!(material.as_deref(), Some("sheet_steel"));
        // 31.4 J/mm2 against 5400 MPa: it stops 5.8 mm into the 6.35 mm plate.
        assert!(
            depth_m.is_some_and(|d| d > 0.005 && d < 0.00635),
            "{depth_m:?}"
        );
        // It met the plate's front, just over 6 mm before the thorax's own surface.
        assert!(
            close(point[2], -100.0 + 0.189 + 0.00635, 0.012),
            "{point:?}"
        );
        assert!(of_kind(&events, "penetrate").is_empty());
        assert!(of_kind(&events, "down").is_empty());
        // The blow of the stopped round: a tenth of what 1335 J would have done to the thorax.
        let h = health(&sim, target);
        assert!(h > 92.0 && h < 94.5, "{h}");
    }
    // A ceramic plate 20 mm thick, the same place.
    {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.46);
        let target = add_body_facing(
            &mut w,
            [0.0, 0.0, -100.0],
            180.0,
            None,
            Some(Plates {
                plates: vec![a_plate("thorax", PlateFacing::Front, "ceramic_plate", 0.02)],
            }),
        );
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit {
            target: hit,
            zone,
            plate,
            depth_m,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!(zone.as_deref(), Some("thorax"));
        assert_eq!(plate.as_deref(), Some("ceramic_plate"));
        // 31.4 against 5000 MPa: 6.3 mm into the 20 mm.
        assert!(
            depth_m.is_some_and(|d| close(d, 0.00628, 0.0006)),
            "{depth_m:?}"
        );
        assert_eq!(names(&events), ["hit"]);
        let h = health(&sim, target);
        assert!(h > 92.0 && h < 94.5, "{h}");
    }
    // The same vest, a round below it: the abdomen takes the whole 1335 J at 0.9.
    {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.21);
        let target = add_body_facing(&mut w, [0.0, 0.0, -100.0], 180.0, None, Some(vest()));
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit {
            target: hit,
            zone,
            plate,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!(zone.as_deref(), Some("abdomen"));
        assert_eq!(plate, None);
        assert_eq!(names(&events), ["hit"]);
        let h = health(&sim, target);
        assert!(h > 38.0 && h < 41.0, "{h}");
    }
    // From behind (a target facing away from the gun) the back plate catches it too.
    {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.46);
        add_body(&mut w, [0.0, 0.0, -100.0], None, Some(vest()));
        let (_, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit { plate, zone, .. } = one(&events, "hit") else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(zone.as_deref(), Some("thorax"));
        assert_eq!(plate.as_deref(), Some("sheet_steel"));
    }
    // A helmet of steel all around the head, 6.35 mm: the round at 100 m is stopped by it,
    // and the head takes a tenth of four times its damage.
    {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.734);
        let target = add_body_facing(
            &mut w,
            [0.0, 0.0, -100.0],
            180.0,
            None,
            Some(Plates {
                plates: vec![a_plate("head", PlateFacing::All, "sheet_steel", 0.00635)],
            }),
        );
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit {
            target: hit,
            zone,
            plate,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!(zone.as_deref(), Some("head"));
        assert_eq!(plate.as_deref(), Some("sheet_steel"));
        assert!(of_kind(&events, "down").is_empty(), "{:?}", names(&events));
        let h = health(&sim, target);
        assert!(h > 71.0 && h < 75.0, "{h}");
    }
    // A thin helmet, 1.5 mm: the round goes through it, deflected, and downs as a head hit.
    {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.2)), 1.734);
        let target = add_body_facing(
            &mut w,
            [0.0, 0.0, -100.0],
            180.0,
            None,
            Some(Plates {
                plates: vec![a_plate("head", PlateFacing::All, "sheet_steel", 0.0015)],
            }),
        );
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Penetrate {
            target: through,
            zone,
            material,
            thickness_m,
            ..
        } = one(&events, "penetrate")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(through, target);
        assert_eq!(zone.as_deref(), Some("head"));
        assert_eq!(material.as_deref(), Some("sheet_steel"));
        assert!(close(thickness_m, 0.0015, 0.0002), "{thickness_m}");
        let EventKind::Hit {
            target: hit,
            zone: hit_zone,
            plate,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!(hit_zone.as_deref(), Some("head"));
        assert_eq!(plate, None);
        assert_eq!(names(&events), ["penetrate", "hit", "down"]);
        assert_eq!(health(&sim, target), 0.0);
    }
}

#[test]
fn a_round_that_meets_a_helmet_at_a_grazing_angle_skips_off() {
    let mut w = range();
    // It passes 6 mm inside the edge of a helmet 12.6 cm in radius: 3.2 degrees to its surface.
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.674 + 0.120);
    let target = add_body(
        &mut w,
        [0.0, 0.0, -10.0],
        None,
        Some(Plates {
            plates: vec![a_plate("head", PlateFacing::All, "sheet_steel", 0.00635)],
        }),
    );
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Ricochet {
        target: off,
        material,
        entry_energy_j,
        energy_j,
        ..
    } = one(&events, "ricochet")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(off, Some(target));
    assert_eq!(material.as_deref(), Some("sheet_steel"));
    // It keeps its speed along the helmet and a fifth of the little it had into it.
    assert!(
        energy_j > 0.8 * entry_energy_j && energy_j < 0.95 * entry_energy_j,
        "{energy_j}"
    );
    for e in of_kind(&events, "hit") {
        assert!(
            matches!(e.kind, EventKind::Hit { target: None, .. }),
            "{:?}",
            e.kind
        );
    }
    assert_eq!(health(&sim, target), 100.0);
    assert_eq!(sim.layers_crossed(), 0);
}

#[test]
fn the_outline_of_the_capsule_alone_is_not_a_hit() {
    // Over the shoulder, 15 cm beside the head: inside the capsule, in no zone.
    let mut w = range();
    let gun = add_gun(&mut w, [0.15, 0.0, 0.0], m855(Some(0.25)), 1.72);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert!(of_kind(&events, "penetrate").is_empty());
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, None, "it goes on past the body");
    assert_eq!(health(&sim, target), 100.0);
    // The same shot at a character without zones is the hit it always was.
    let mut w = range();
    let gun = add_gun(&mut w, [0.15, 0.0, 0.0], m855(Some(0.25)), 1.72);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], None, None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit { target: hit, .. } = one(&events, "hit") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert!(health(&sim, target) < 20.0);
}

#[test]
fn a_prone_character_presents_other_zones_to_a_round_from_the_front_than_a_standing_one() {
    // Both face north; the round comes from the north, 18 cm over the ground, along the line
    // of the right leg (23 cm wide there: a round with 20 cm of depth stops in it).
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, -30.0], m855(Some(0.2)), 0.18);
    let standing = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 180.0, 0.0);
    let EventKind::Hit {
        target: hit,
        zone,
        point,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(
        hit,
        Some(standing),
        "{events:?} {:?}",
        sim.body(standing).unwrap().posture
    );
    assert_eq!(
        zone.as_deref(),
        Some("leg_right"),
        "a standing man is hit in the leg"
    );
    assert!(
        close(point[2], -10.0 - 0.12, 0.01) && close(point[1], 0.18, 0.01),
        "{point:?}"
    );

    // The same man lying face down: his head is 1.4 m ahead of his feet, and the round from
    // the north meets it first.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, -30.0], m855(Some(0.2)), 0.18);
    let lying = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        lying,
        Input {
            stance: Stance::Prone,
            ..Input::default()
        },
    )
    .unwrap();
    for _ in 0..200 {
        sim.step(1);
    }
    sim.take_events();
    sim.fire(gun, Some(180.0), Some(0.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        events.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    let EventKind::Hit {
        target: hit,
        zone,
        point,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(
        hit,
        Some(lying),
        "{events:?} {:?}",
        sim.body(lying).unwrap().posture
    );
    assert_eq!(
        zone.as_deref(),
        Some("head"),
        "a prone man is hit in the head"
    );
    // The crown: 1.38 m ahead of his feet (the body's length less the heel's radius).
    assert!(close(point[2], -10.0 - 1.38, 0.03), "{point:?}");
    assert!(close(point[1], 0.18, 0.02), "{point:?}");
    assert_eq!(names(&events), ["hit", "down"]);
}

#[test]
fn a_round_through_a_thin_first_body_hits_the_one_behind() {
    // Two in line, 2 m apart. A round with 30 cm of depth spends 24 cm in the first one's leg
    // and stops 6 cm into the second one's; each takes its share of the energy.
    let mut w = range();
    let gun = add_gun(&mut w, [0.105, 0.0, 0.0], m855(Some(0.30)), 0.4);
    let first = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let second = add_body(&mut w, [0.0, 0.0, -12.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Penetrate {
        target: through,
        zone,
        thickness_m,
        entry_energy_j,
        energy_j,
        exit,
        ..
    } = one(&events, "penetrate")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, first);
    assert_eq!(zone.as_deref(), Some("leg_right"));
    assert!(close(thickness_m, 0.24, 0.006), "{thickness_m}");
    assert!(close(exit[2], -10.0 - 0.12, 0.01), "{exit:?}");
    let kept = energy_j / entry_energy_j;
    assert!(kept > 0.19 && kept < 0.21, "kept {kept}");
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        depth_m,
        energy_j: at_second,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(second));
    assert_eq!(hit_zone.as_deref(), Some("leg_right"));
    assert!(
        depth_m.is_some_and(|d| close(d, 0.06, 0.006)),
        "{depth_m:?}"
    );
    assert!(
        at_second > 0.9 * energy_j && at_second < energy_j,
        "{at_second} {energy_j}"
    );
    assert_eq!(names(&events), ["penetrate", "hit"]);
    assert!(of_kind(&events, "down").is_empty());
    let limbs = sim.body(first).unwrap().limbs;
    assert!(close(limbs.leg_right, 1.0 - 0.24 / 0.30, 0.01), "{limbs:?}");
    assert!(close(
        sim.body(second).unwrap().limbs.leg_right,
        1.0 - 0.06 / 0.30,
        0.01
    ));
    // The first lost 80 % of the round's energy in its leg (1336 J at 0.6): 40 of health.
    let h = health(&sim, first);
    assert!(h > 58.0 && h < 62.0, "{h}");
    // The second took the last 334 J: 10.
    let h = health(&sim, second);
    assert!(h > 88.0 && h < 92.0, "{h}");
    assert_eq!(sim.layers_crossed(), 1);
}

#[test]
fn a_character_without_zones_takes_todays_damage_whatever_the_round_s_depth() {
    let run = |depth: Option<f64>| {
        let mut w = range();
        let gun = add_gun(&mut w, [0.15, 0.0, 0.0], m855(depth), 1.72);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], None, None);
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        let EventKind::Hit {
            target: hit,
            zone,
            plate,
            energy_j,
            ..
        } = one(&events, "hit")
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(hit, Some(target));
        assert_eq!((zone, plate), (None, None));
        let h = health(&sim, target);
        assert!(
            close(h, (100.0 - energy_j * 0.05).max(0.0), 1e-9),
            "{h} {energy_j}"
        );
        (
            health(&sim, target).to_bits(),
            sim.tick(),
            serde_json::to_string(&events).unwrap(),
            sim.projectiles().len(),
        )
    };
    let plain = run(None);
    let deep = run(Some(0.25));
    assert_eq!(plain, deep);
    // And the event has the keys it had: no zone, no plate.
    assert!(
        !plain.2.contains("zone") && !plain.2.contains("plate"),
        "{}",
        plain.2
    );
}

#[test]
fn a_zone_downs_at_once_above_its_energy_and_only_through_health_below_it() {
    // The head downs above 80 J. A slow round of 45 J: 9 of damage, nobody down.
    let mut slow = m855(Some(0.2));
    slow.muzzle_velocity_mps = 150.0;
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], slow, 1.674);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target: hit, zone, ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(zone.as_deref(), Some("head"));
    assert_eq!(names(&events), ["hit"]);
    assert!(health(&sim, target) > 89.0 && health(&sim, target) < 92.0);
    // 250 m/s: 126 J, 25 of damage, and down by the head's rule all the same.
    let mut quick = m855(Some(0.2));
    quick.muzzle_velocity_mps = 250.0;
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], quick, 1.674);
    let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    assert_eq!(names(&events), ["hit", "down"]);
    let EventKind::Down {
        target: down, zone, ..
    } = one(&events, "down")
    else {
        panic!()
    };
    assert_eq!(down, target);
    assert_eq!(zone.as_deref(), Some("head"));
    assert_eq!(health(&sim, target), 0.0);
    // The thorax downs above 2500 J: an M855 at the muzzle (1710 J) leaves 14 health.
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.25)), 1.40);
    let target = add_body(&mut w, [0.0, 0.0, -0.5], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Hit {
        target: hit, zone, ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(zone.as_deref(), Some("thorax"));
    assert_eq!(names(&events), ["hit"]);
    assert!(health(&sim, target) > 13.0 && health(&sim, target) < 16.0);
    // A heavy round (9.5 g at 838 m/s: 3337 J) downs by the rule at once.
    let mut heavy = m855(Some(0.25));
    heavy.mass_kg = 0.0095;
    heavy.muzzle_velocity_mps = 838.0;
    let mut w = range();
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], heavy, 1.40);
    let target = add_body(&mut w, [0.0, 0.0, -0.5], Some(HitZones::default()), None);
    let (sim, events) = shoot(w, gun, 0.0, 0.0);
    let EventKind::Down { zone, .. } = one(&events, "down") else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(zone.as_deref(), Some("thorax"));
    assert_eq!(health(&sim, target), 0.0);
}

/// A character with a rifle (1 mrad of dispersion) and hit zones at the origin, facing north,
/// in a running simulation; two of the post's guns east of it can wound its right arm (a round
/// west along the arm, 1.1 m up) or its right leg (0.4 m up).
fn shooter() -> (Sim, EntityId, EntityId, EntityId) {
    let mut w = range();
    let id = w
        .add_entity(EntityDraft {
            name: "Shooter".into(),
            components: vec![
                Component::Character(crate::common::at_rest(Character::default())),
                Component::Health(Health::default()),
                Component::HitZones(HitZones::default()),
                Component::Launcher(Launcher {
                    dispersion_mrad: 1.0,
                    rate_s: 0.1,
                    magazine: 30,
                    sound_range_m: 0.0,
                    ..Launcher::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let arm_gun = add_gun(&mut w, [3.216, 0.0, 0.0], m855(Some(0.05)), 1.1);
    let leg_gun = add_gun(&mut w, [3.105, 0.0, 0.0], m855(Some(0.05)), 0.4);
    let mut sim = Sim::new(w).unwrap();
    for _ in 0..10 {
        sim.step(1);
    }
    sim.take_events();
    (sim, id, arm_gun, leg_gun)
}

/// Fires `gun` at the shooter and lets the round arrive.
fn wound(sim: &mut Sim, gun: EntityId) {
    sim.fire(gun, Some(90.0), Some(0.0)).unwrap();
    for _ in 0..60 {
        sim.step(1);
    }
    sim.take_events();
}

#[test]
fn a_wounded_arm_shoots_wide_and_cannot_aim_and_a_wounded_leg_slows() {
    // The same shot by a sound shooter and by one whose right arm is disabled, both holding
    // `aiming`: the same draw in a cone twelve times as wide (three times for the arm, four
    // times more for the aim the arm cannot take).
    let shot = |sim: &mut Sim, shooter: EntityId| {
        sim.set_input(
            shooter,
            Input {
                fire: true,
                aiming: true,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        sim.take_events();
        let p = sim.projectiles().first().unwrap();
        // How far its path is off the line of sight (north) in yaw, in milliradians: the
        // draw's yaw part (gravity, the same for both shots, is in the pitch).
        let [vx, _, vz] = p.velocity;
        assert!(vz < 0.0 && vx.is_finite(), "{:?}", p.velocity);
        vx / vz.abs() * 1000.0
    };
    let (mut sound, id, _, _) = shooter();
    let sound_mrad = shot(&mut sound, id);
    assert!(
        sound_mrad.abs() > 1e-3 && sound_mrad.abs() < 0.25,
        "the draw's yaw part is within a cone of 0.25 mrad: {sound_mrad}"
    );
    let (mut wounded, id, arm_gun, _) = shooter();
    wound(&mut wounded, arm_gun);
    assert_eq!(wounded.body(id).unwrap().limbs.arm_right, 0.0);
    assert!(!wounded.body(id).unwrap().limbs.may_aim());
    let wounded_mrad = shot(&mut wounded, id);
    let ratio = wounded_mrad / sound_mrad;
    assert!(
        ratio > 11.9 && ratio < 12.1,
        "{ratio} ({sound_mrad}, {wounded_mrad})"
    );
    // A disabled leg: a quarter of the walking speed; sound legs change nothing.
    let speed = |sim: &mut Sim, id: EntityId| {
        sim.set_input(
            id,
            Input {
                forward: 1.0,
                ..Input::default()
            },
        )
        .unwrap();
        sim.step(1);
        let v = sim.body(id).unwrap().velocity;
        (v[0] * v[0] + v[2] * v[2]).sqrt()
    };
    let (mut sound, id, _, leg_gun) = shooter();
    assert!(close(speed(&mut sound, id), 1.6, 1e-9));
    wound(&mut sound, leg_gun);
    let limbs = sound.body(id).unwrap().limbs;
    assert_eq!(
        (limbs.leg_right, limbs.leg_left, limbs.arm_right),
        (0.0, 1.0, 1.0)
    );
    assert!(close(speed(&mut sound, id), 0.4, 1e-9));
}

#[test]
fn the_same_shots_give_the_same_hash_at_every_tick_and_a_wounded_limb_is_hashed() {
    let play = || {
        let mut w = range();
        let gun = add_gun(&mut w, [0.216, 0.0, 0.0], m855(Some(0.25)), 1.1);
        let target = add_body(&mut w, [0.0, 0.0, -10.0], Some(HitZones::default()), None);
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        for i in 0..120u64 {
            if i == 3 {
                sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (
            hashes,
            sim.body(target).unwrap().limbs,
            health(&sim, target),
        )
    };
    let (a, limbs_a, h_a) = play();
    let (b, limbs_b, h_b) = play();
    assert_eq!(a, b);
    assert_eq!((limbs_a, h_a), (limbs_b, h_b));
    assert!(limbs_a.arm_right < 1.0 && h_a < 100.0);
    // The hash moved from the tick before the wound to the tick after it.
    assert!(a[4] != a[3]);
}

/// A gun `at` firing `yaw_deg` from `muzzle_height_m`, a round of 15 cm of depth at a soldier
/// 100 m north of the origin turned `facing_deg` who wears `plates`: the simulation, every
/// event and the soldier. A round that enters the head more than 5 cm above its lower end
/// stops in it (the head is 24 cm wide, shrunk by the plate it wears).
fn fire_at(
    at: [f64; 3],
    yaw_deg: f64,
    muzzle_height_m: f64,
    facing_deg: f64,
    plates: Plates,
) -> (Sim, Vec<Event>, EntityId) {
    let mut w = range();
    let gun = add_gun(&mut w, at, m855(Some(0.15)), muzzle_height_m);
    let target = add_body_facing(&mut w, [0.0, 0.0, -100.0], facing_deg, None, Some(plates));
    let (sim, events) = shoot(w, gun, yaw_deg, 0.0);
    (sim, events, target)
}

/// The one `hit` of `events`: who, in which zone, through which plate.
fn the_hit(events: &[Event]) -> (Option<EntityId>, Option<String>, Option<String>, [f64; 3]) {
    let EventKind::Hit {
        target,
        zone,
        plate,
        point,
        ..
    } = one(events, "hit")
    else {
        panic!("{:?}", names(events))
    };
    (target, zone, plate, point)
}

#[test]
fn a_helmet_from_0_45_of_the_head_is_met_above_its_rim_and_not_in_the_face_or_the_nape() {
    let worn = helmet(0.45, 1.0);
    // The forehead, from in front (the soldier faces the gun): the plate stops it.
    let (sim, events, target) =
        fire_at([0.0, 0.0, 0.0], 0.0, 1.72 + DROP_100_M, 180.0, worn.clone());
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!(
        (zone.as_deref(), plate.as_deref()),
        (Some("head"), Some("sheet_steel"))
    );
    assert!(
        close(point[1], 1.72, 0.015) && point[2] > -100.0 + 0.10 && point[2] < -100.0 + 0.118,
        "the front of the head: {point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    let h = health(&sim, target);
    assert!(h > 71.0 && h < 75.0, "{h}");
    // The temple, from the side: the helmet is all around.
    let (_, events, target) = fire_at(
        [100.0, 0.0, -100.0],
        90.0,
        1.72 + DROP_100_M,
        180.0,
        worn.clone(),
    );
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("sheet_steel"))
    );
    assert!(
        close(point[1], 1.72, 0.015) && point[0] > 0.10 && point[0] < 0.118,
        "the side of the head: {point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    // The face, 3 cm under the rim: the same helmet, and the round enters the head as if it
    // wore nothing. The head's rule downs at once.
    let (sim, events, target) =
        fire_at([0.0, 0.0, 0.0], 0.0, 1.63 + DROP_100_M, 180.0, worn.clone());
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!((zone.as_deref(), plate), (Some("head"), None));
    // It entered the head 10.6 cm before its axis: the zone's own capsule, 6.35 mm thinner
    // for the plate it wears, at 4 cm under the capsule's axis.
    assert!(
        close(point[1], 1.63, 0.015) && close(point[2], -100.0 + 0.106, 0.006),
        "the face: {point:?}"
    );
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
    // The nape, from behind: the band is the same all around.
    let (sim, events, target) = fire_at([0.0, 0.0, 0.0], 0.0, 1.63 + DROP_100_M, 0.0, worn);
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!((zone.as_deref(), plate), (Some("head"), None));
    assert!(
        close(point[1], 1.63, 0.015) && close(point[2], -100.0 + 0.106, 0.006),
        "the nape, where the face was, on a man turned away: {point:?}"
    );
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
    // A helmet over the whole band, as before 2026-12-01, covers the face too.
    let (sim, events, target) = fire_at(
        [0.0, 0.0, 0.0],
        0.0,
        1.63 + DROP_100_M,
        180.0,
        helmet(0.0, 1.0),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("sheet_steel"))
    );
    assert_eq!(names(&events), ["hit"]);
    assert!(health(&sim, target) > 71.0);
}

#[test]
fn a_plate_on_three_sides_stops_the_rounds_from_those_and_not_the_one_from_behind() {
    // Side plates and a front plate over the thorax, 6.35 mm of steel; no back plate. The
    // soldier faces the gun at the origin, so its left is east and its right is west.
    let worn = Plates {
        plates: vec![a_plate(
            "thorax",
            [PlateFacing::Front, PlateFacing::Left, PlateFacing::Right],
            "sheet_steel",
            0.00635,
        )],
    };
    // A round at 1.50 m: above the arms (they reach 1.44 m), beside the head (from 1.554 m),
    // with 25 cm of depth: it stops in the thorax when nothing stops it first.
    let fire = |at: [f64; 3], yaw_deg: f64| {
        let mut w = range();
        let gun = add_gun(&mut w, at, m855(Some(0.25)), 1.50 + DROP_100_M);
        let target = add_body_facing(&mut w, [0.0, 0.0, -100.0], 180.0, None, Some(worn.clone()));
        let (sim, events) = shoot(w, gun, yaw_deg, 0.0);
        (sim, events, target)
    };
    let stopped = |events: &[Event], target: EntityId, side: f64| {
        let (hit, zone, plate, point) = the_hit(events);
        assert_eq!(
            (hit, zone.as_deref(), plate.as_deref()),
            (Some(target), Some("thorax"), Some("sheet_steel"))
        );
        assert!(
            close(point[1], 1.50, 0.015) && (point[0] * side > 0.155 && point[0] * side < 0.172),
            "{point:?}"
        );
        assert_eq!(names(events), ["hit"]);
    };
    // From the east: its left side, 16 cm from its axis.
    let (_, events, target) = fire([100.0, 0.0, -100.0], 90.0);
    stopped(&events, target, 1.0);
    // From the west: its right side.
    let (_, events, target) = fire([-100.0, 0.0, -100.0], 270.0);
    stopped(&events, target, -1.0);
    // From in front.
    let (sim, events, target) = fire([0.0, 0.0, 0.0], 0.0);
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("thorax"), Some("sheet_steel"))
    );
    assert!(
        close(point[1], 1.50, 0.015) && point[2] > -100.0,
        "{point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    assert!(health(&sim, target) > 71.0);
    // From behind: no plate there, and the thorax takes the whole round.
    let (sim, events, target) = fire([0.0, 0.0, -200.0], 180.0);
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!((zone.as_deref(), plate), (Some("thorax"), None));
    assert!(
        close(point[1], 1.50, 0.015) && point[2] < -100.0,
        "{point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    let h = health(&sim, target);
    assert!(h > 31.0 && h < 35.0, "{h}");
}

#[test]
fn two_plates_over_one_zone_are_met_where_each_lies() {
    // A helmet from 0.45 of the band up, and a visor of 20 mm of ceramic on the front from
    // 0.2 to 0.45. The zone shrinks by the thicker one, as ever: by 2 cm.
    let worn = Plates {
        plates: vec![
            banded("head", PlateFacing::All, "sheet_steel", 0.00635, 0.45, 1.0),
            banded("head", PlateFacing::Front, "ceramic_plate", 0.02, 0.2, 0.45),
        ],
    };
    // The face: the visor stops it.
    let (sim, events, target) =
        fire_at([0.0, 0.0, 0.0], 0.0, 1.63 + DROP_100_M, 180.0, worn.clone());
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!(
        (zone.as_deref(), plate.as_deref()),
        (Some("head"), Some("ceramic_plate"))
    );
    assert!(
        close(point[1], 1.63, 0.015) && point[2] > -100.0 + 0.10 && point[2] < -100.0 + 0.118,
        "{point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
    let h = health(&sim, target);
    assert!(h > 71.0 && h < 75.0, "{h}");
    // Above the rim: the helmet.
    let (_, events, target) = fire_at([0.0, 0.0, 0.0], 0.0, 1.72 + DROP_100_M, 180.0, worn.clone());
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("sheet_steel"))
    );
    assert_eq!(names(&events), ["hit"]);
    // From behind, at the height of the face: the visor is on the front only.
    let (sim, events, target) = fire_at([0.0, 0.0, 0.0], 0.0, 1.63 + DROP_100_M, 0.0, worn);
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!((zone.as_deref(), plate), (Some("head"), None));
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
}

#[test]
fn the_same_shots_at_a_helmet_with_a_band_give_the_same_hash_at_every_tick() {
    let play = || {
        let mut w = range();
        let forehead = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.15)), 1.72 + DROP_100_M);
        let face = add_gun(
            &mut w,
            [0.0, 0.0, -1.0],
            m855(Some(0.15)),
            1.63 + DROP_100_M,
        );
        let target = add_body_facing(
            &mut w,
            [0.0, 0.0, -100.0],
            180.0,
            None,
            Some(helmet(0.45, 1.0)),
        );
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        for i in 0..150u64 {
            if i == 3 {
                sim.fire(forehead, Some(0.0), Some(0.0)).unwrap();
            }
            if i == 40 {
                sim.fire(face, Some(0.0), Some(0.0)).unwrap();
            }
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (hashes, health(&sim, target), sim.take_events().len())
    };
    let (a, h_a, events_a) = play();
    let (b, h_b, events_b) = play();
    assert_eq!(a, b);
    assert_eq!((h_a, events_a), (h_b, events_b));
    assert_eq!(h_a, 0.0, "the face shot downs");
    assert!(a[4] != a[3] && a[41] != a[40], "the hash moved at each hit");
}

#[test]
fn a_side_is_the_quadrant_of_the_zone_that_faces_it_most() {
    // Side plates over the thorax, 6.35 mm of steel. A round from in front at 1.50 m (above
    // the arms) and 5 cm beside the axis meets the chest: the surface's way there points
    // forward more than sideways, so it is the front, and the side plates leave it open.
    let fire = |x_m: f64| {
        let mut w = range();
        let gun = add_gun(&mut w, [x_m, 0.0, 0.0], m855(Some(0.25)), 1.50 + DROP_100_M);
        let target = add_body_facing(
            &mut w,
            [0.0, 0.0, -100.0],
            180.0,
            None,
            Some(Plates {
                plates: vec![a_plate(
                    "thorax",
                    [PlateFacing::Left, PlateFacing::Right],
                    "sheet_steel",
                    0.00635,
                )],
            }),
        );
        let (sim, events) = shoot(w, gun, 0.0, 0.0);
        (sim, events, target)
    };
    let (sim, events, target) = fire(0.05);
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate),
        (Some(target), Some("thorax"), None)
    );
    assert_eq!(names(&events), ["hit"]);
    let h = health(&sim, target);
    assert!(h > 31.0 && h < 35.0, "{h}");
    // 14 cm beside the axis, still on the chest's front (38 cm wide): the way there points
    // to the side more than forward, so the side plate stops it.
    let (_, events, target) = fire(0.14);
    let (hit, zone, plate, point) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("thorax"), Some("sheet_steel"))
    );
    assert!(
        close(point[0], 0.14, 1e-6) && close(point[1], 1.50, 0.015),
        "{point:?}"
    );
    assert_eq!(names(&events), ["hit"]);
}

/// The recommended combat helmet of `docs/design/ballistics.md` on the default `head`: its
/// front from 0.6 of the band (the rim at the brow, 1.699 m) and its sides and back from 0.45
/// (1.661 m: the openings of the ears and the occiput). Two materials, to tell which plate
/// a round met.
fn combat_helmet() -> Plates {
    Plates {
        plates: vec![
            banded("head", PlateFacing::Front, "sheet_steel", 0.00635, 0.6, 1.0),
            banded(
                "head",
                [PlateFacing::Back, PlateFacing::Left, PlateFacing::Right],
                "ceramic_plate",
                0.02,
                0.45,
                1.0,
            ),
        ],
    }
}

#[test]
fn the_recommended_helmet_leaves_the_eyes_open_and_covers_the_temples_and_the_nape() {
    // The forehead: the front plate.
    let (_, events, target) = fire_at(
        [0.0, 0.0, 0.0],
        0.0,
        1.72 + DROP_100_M,
        180.0,
        combat_helmet(),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("sheet_steel"))
    );
    assert_eq!(names(&events), ["hit"]);
    // The eyes, on the axis and 3 cm beside it, 2 cm under the front rim: the way of the
    // surface points forward there, the front plate starts above, and the side plates do not
    // reach: the face is open, and the head's rule downs at once.
    for x_m in [0.0, 0.03] {
        let (sim, events, target) = fire_at(
            [x_m, 0.0, 0.0],
            0.0,
            1.68 + DROP_100_M,
            180.0,
            combat_helmet(),
        );
        let (hit, zone, plate, point) = the_hit(&events);
        assert_eq!(
            (hit, zone.as_deref(), plate),
            (Some(target), Some("head"), None)
        );
        assert!(close(point[1], 1.68, 0.015), "{point:?}");
        assert_eq!(names(&events), ["hit", "down"], "{x_m}");
        assert_eq!(health(&sim, target), 0.0);
    }
    // The temple, 10 cm beside the axis at the height of the eyes: the way points sideways
    // more than forward, and a side plate covers it.
    let (_, events, target) = fire_at(
        [0.10, 0.0, 0.0],
        0.0,
        1.68 + DROP_100_M,
        180.0,
        combat_helmet(),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("ceramic_plate"))
    );
    assert_eq!(names(&events), ["hit"]);
    // From behind and from the side at the height of the eyes: the sides and the back reach
    // down to 0.45.
    let (_, events, target) = fire_at(
        [0.0, 0.0, 0.0],
        0.0,
        1.68 + DROP_100_M,
        0.0,
        combat_helmet(),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("ceramic_plate"))
    );
    assert_eq!(names(&events), ["hit"]);
    let (_, events, target) = fire_at(
        [100.0, 0.0, -100.0],
        90.0,
        1.68 + DROP_100_M,
        180.0,
        combat_helmet(),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate.as_deref()),
        (Some(target), Some("head"), Some("ceramic_plate"))
    );
    assert_eq!(names(&events), ["hit"]);
    // From the side, 6 cm lower: under the rim of the sides, the lobe of the ear: open.
    let (sim, events, target) = fire_at(
        [100.0, 0.0, -100.0],
        90.0,
        1.62 + DROP_100_M,
        180.0,
        combat_helmet(),
    );
    let (hit, zone, plate, _) = the_hit(&events);
    assert_eq!(
        (hit, zone.as_deref(), plate),
        (Some(target), Some("head"), None)
    );
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
}

#[test]
fn a_round_a_plate_turned_inside_a_vest_of_two_sides_meets_no_plate_from_the_tissue() {
    // A vest of 3 mm steel front and right (the body faces the gun, so its right is west),
    // met from the south-west, straight at the thorax's middle: the surface is met square
    // (3 mm), both plates cover the point met, and one lets the round through, deflected.
    // From the tissue it is not "in" the other at no thickness: it goes on into the thorax
    // and stops there.
    let mut w = range();
    let gun = add_gun(&mut w, [-3.5, 0.0, -6.5], m855(Some(0.25)), 1.404);
    let target = add_body_facing(
        &mut w,
        [0.0, 0.0, -10.0],
        180.0,
        None,
        Some(Plates {
            plates: vec![
                a_plate("thorax", PlateFacing::Front, "sheet_steel", 0.003),
                a_plate("thorax", PlateFacing::Right, "sheet_steel", 0.003),
            ],
        }),
    );
    let (sim, events) = shoot(w, gun, 315.0, 0.0);
    let passed = of_kind(&events, "penetrate");
    assert_eq!(passed.len(), 1, "{:?}", names(&events));
    let EventKind::Penetrate {
        target: through,
        material,
        zone,
        thickness_m,
        ..
    } = passed[0].kind.clone()
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(through, target);
    assert_eq!(material.as_deref(), Some("sheet_steel"));
    assert_eq!(zone.as_deref(), Some("thorax"));
    assert!(close(thickness_m, 0.003, 0.0003), "{thickness_m}");
    let EventKind::Hit {
        target: hit,
        zone: hit_zone,
        ..
    } = one(&events, "hit")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(hit, Some(target));
    assert_eq!(hit_zone.as_deref(), Some("thorax"));
    assert_eq!(names(&events), ["penetrate", "hit"]);
    // Of about 1685 J the plate took 41 %: the thorax took the rest, 49.7 of health.
    let h = health(&sim, target);
    assert!(h > 42.0 && h < 58.0, "{h}");
}

#[test]
fn an_oblique_round_at_a_vest_of_three_plates_is_read_by_sides_and_not_from_the_tissue() {
    // Where the plate's band and side rule (plate coverage) and the walk's "not from the
    // tissue" rule (fragmentation) meet. The soldier faces the gun, so its left is east and
    // its right is west. Three plates over the thorax: 3 mm of steel on the front, listed
    // first; 3 mm of steel on the front and the left; 20 mm of ceramic on the left.
    let worn = Plates {
        plates: vec![
            a_plate("thorax", PlateFacing::Front, "sheet_steel", 0.003),
            a_plate(
                "thorax",
                [PlateFacing::Front, PlateFacing::Left],
                "sheet_steel",
                0.003,
            ),
            a_plate("thorax", PlateFacing::Left, "ceramic_plate", 0.02),
        ],
    };
    let fire = |at: [f64; 3], yaw_deg: f64| {
        let mut w = range();
        let gun = add_gun(&mut w, at, m855(Some(0.25)), 1.404);
        let target = add_body_facing(&mut w, [0.0, 0.0, -10.0], 180.0, None, Some(worn.clone()));
        let (sim, events) = shoot(w, gun, yaw_deg, 0.0);
        (sim, events, target)
    };
    // 30 degrees off its front towards its left, 7 m out, straight at the thorax's middle.
    // The surface's way there points forward more than sideways: that is the front, so the
    // two steel plates cover the point met and the ceramic one (the left quadrant alone) does
    // not. Of the two that tie the later is met, and it lets the round through, deflected.
    // From the tissue the first steel plate lies at no distance and covers that point's
    // side: it is not met again, the round is past its shell. It goes on into the thorax and
    // stops there, as if the vest were one steel plate.
    let (sim, events, target) = fire([3.5, 0.0, -3.938], 30.0);
    let passed = of_kind(&events, "penetrate");
    assert_eq!(passed.len(), 1, "{:?}", names(&events));
    let EventKind::Penetrate {
        thickness_m, zone, ..
    } = passed[0].kind.clone()
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(zone.as_deref(), Some("thorax"));
    assert!(close(thickness_m, 0.003, 0.0003), "{thickness_m}");
    let (hit, hit_zone, plate, point) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!((hit_zone.as_deref(), plate), (Some("thorax"), None));
    assert!(
        close(point[1], 1.404, 0.01) && point[0] > 0.05 && point[0] < 0.14,
        "the front-left of the thorax, under the steel: {point:?}"
    );
    assert_eq!(names(&events), ["penetrate", "hit"]);
    let h = health(&sim, target);
    assert!(h > 40.0 && h < 60.0, "{h}");
    // The same shot twice: the same events, the same hash at every tick.
    let (again, events_b, _) = fire([3.5, 0.0, -3.938], 30.0);
    assert_eq!(names(&events_b), names(&events));
    assert_eq!(again.state_hash(), sim.state_hash());
    // 60 degrees off its front (30 off its left): the way there points sideways more than
    // forward, that is the left, and only the ceramic plate covers the point. It stops the
    // round at the surface.
    let (sim, events, target) = fire([6.062, 0.0, -6.5], 60.0);
    let (hit, hit_zone, plate, _) = the_hit(&events);
    assert_eq!(hit, Some(target));
    assert_eq!(
        (hit_zone.as_deref(), plate.as_deref()),
        (Some("thorax"), Some("ceramic_plate"))
    );
    assert_eq!(names(&events), ["hit"]);
    let h = health(&sim, target);
    assert!(h > 85.0 && h < 100.0, "{h}");
}

/// The height of the default thorax's centre on a 1.8 m body: the zone is a sphere of 18.9 cm
/// centred there (0.70 to 0.86 of the body, 1.26 to 1.548 m), and a round level with it meets
/// the surface at its full width, beside the arms (they hang from 16.2 cm out).
const THORAX_CENTRE_M: f64 = 1.404;

/// One round from in front, `x_m` beside the axis at the thorax's centre, at a soldier who
/// faces the gun and wears `plates`.
fn at_the_chest(x_m: f64, plates: Plates) -> (Sim, Vec<Event>, EntityId) {
    fire_at(
        [x_m, 0.0, 0.0],
        0.0,
        THORAX_CENTRE_M + DROP_100_M,
        180.0,
        plates,
    )
}

/// A front plate of 6.35 mm of steel over the thorax, `width_m` wide (`None`: its quadrant).
fn chest_plate(width_m: Option<f64>) -> Plates {
    Plates {
        plates: vec![Plate {
            width_m,
            ..a_plate("thorax", PlateFacing::Front, "sheet_steel", 0.00635)
        }],
    }
}

/// The zone and the plate of the one `hit` of `events` on `target`.
fn met(events: &[Event], target: EntityId) -> (Option<String>, Option<String>) {
    let (hit, zone, plate, _) = the_hit(events);
    assert_eq!(hit, Some(target), "{:?}", names(events));
    (zone, plate)
}

#[test]
fn a_plate_24_cm_wide_covers_10_cm_beside_the_axis_and_leaves_the_flank_open() {
    let thorax = Some("thorax".to_owned());
    let steel = Some("sheet_steel".to_owned());
    // 10 cm beside the axis: under a plate 24 cm wide (12 either way), and the plate stops it.
    let (_, events, target) = at_the_chest(0.10, chest_plate(Some(0.24)));
    assert_eq!(met(&events, target), (thorax.clone(), steel.clone()));
    assert_eq!(names(&events), ["hit"]);
    // 12.5 cm beside it the surface still faces forward more than sideways (the quadrant ends
    // at 13.4 cm on a sphere of 18.9): a plate without a width covers it, as it always did; a
    // plate 24 cm wide does not reach, and the round meets the zone.
    let (_, events, target) = at_the_chest(0.125, chest_plate(None));
    assert_eq!(met(&events, target), (thorax.clone(), steel.clone()));
    let (sim, events, target) = at_the_chest(0.125, chest_plate(Some(0.24)));
    assert_eq!(met(&events, target), (thorax.clone(), None));
    assert!(health(&sim, target) < 50.0);
    // 15 cm beside it: the flank, open beside a plate of 24 cm.
    let (_, events, target) = at_the_chest(0.15, chest_plate(Some(0.24)));
    assert_eq!(met(&events, target), (thorax.clone(), None));
    // ... and beside the quadrant of a plate without a width. A plate 36 cm wide reaches
    // round into it, past its quadrant: 15 cm is within its 18.
    let (_, events, target) = at_the_chest(0.15, chest_plate(None));
    assert_eq!(met(&events, target), (thorax.clone(), None));
    let (_, events, target) = at_the_chest(0.15, chest_plate(Some(0.36)));
    assert_eq!(met(&events, target), (thorax.clone(), steel.clone()));
    // The other side of the axis, 10 and 15 cm: the width is centred on the front.
    let (_, events, target) = at_the_chest(-0.10, chest_plate(Some(0.24)));
    assert_eq!(met(&events, target), (thorax.clone(), steel));
    let (_, events, target) = at_the_chest(-0.15, chest_plate(Some(0.24)));
    assert_eq!(met(&events, target), (thorax, None));
}

#[test]
fn side_plates_with_a_width_cover_the_middle_of_the_flank() {
    // Side plates 15 cm wide (an ESBI): a round from the side at 1.50 m (above the arms, where
    // the thorax's sphere is 16.3 cm across its axis) 5 cm before the axis meets the plate;
    // one 10 cm before it lies beyond its 7.5 cm and meets the zone, where a side plate
    // without a width (its quadrant: up to 11.5 cm at that height) covers it.
    let side_plates = |width_m: Option<f64>| Plates {
        plates: vec![Plate {
            width_m,
            ..a_plate(
                "thorax",
                [PlateFacing::Left, PlateFacing::Right],
                "sheet_steel",
                0.00635,
            )
        }],
    };
    // The soldier faces south (180), the round comes from the east at its side, and `z`
    // beside the axis is along its front.
    let side_on = |ahead_m: f64, plates: Plates| {
        fire_at(
            [100.0, 0.0, -100.0 + ahead_m],
            90.0,
            1.50 + DROP_100_M,
            180.0,
            plates,
        )
    };
    let thorax = Some("thorax".to_owned());
    let steel = Some("sheet_steel".to_owned());
    let (_, events, target) = side_on(0.05, side_plates(Some(0.15)));
    assert_eq!(met(&events, target), (thorax.clone(), steel.clone()));
    let (_, events, target) = side_on(0.10, side_plates(Some(0.15)));
    assert_eq!(met(&events, target), (thorax.clone(), None));
    let (_, events, target) = side_on(0.10, side_plates(None));
    assert_eq!(met(&events, target), (thorax, steel));
}

/// A high-cut helmet of 6.35 mm of steel all around the head: from 0.6 of the head's band
/// (1.699 m, the brow) and over the ears from `sides_from` (`None`: the helmet's own band).
fn high_cut(sides_from: Option<f64>) -> Plates {
    let mut helmet = banded("head", PlateFacing::All, "sheet_steel", 0.00635, 0.6, 1.0);
    if let Some(from) = sides_from {
        for side in [PlateFacing::Left, PlateFacing::Right] {
            helmet.bands.insert(
                side,
                gamecraft_world::PlateBand {
                    from: Some(from),
                    to: None,
                },
            );
        }
    }
    Plates {
        plates: vec![helmet],
    }
}

#[test]
fn a_high_cut_helmet_stops_a_round_at_the_brow_and_lets_one_to_the_temple_through() {
    let head = Some("head".to_owned());
    let steel = Some("sheet_steel".to_owned());
    // The brow, from in front at 1.72 m: 0.68 of the head's band, above the front's 0.6.
    let (sim, events, target) = fire_at(
        [0.0, 0.0, 0.0],
        0.0,
        1.72 + DROP_100_M,
        180.0,
        high_cut(Some(0.8)),
    );
    assert_eq!(met(&events, target), (head.clone(), steel.clone()));
    assert_eq!(names(&events), ["hit"]);
    assert!(health(&sim, target) > 71.0);
    // The temple, from the side at the same height: the sides start at 0.8 (1.75 m), so the
    // round enters the head as if it wore nothing there, and the head's rule downs at once.
    let temple =
        |plates: Plates| fire_at([100.0, 0.0, -100.0], 90.0, 1.72 + DROP_100_M, 180.0, plates);
    let (sim, events, target) = temple(high_cut(Some(0.8)));
    assert_eq!(met(&events, target), (head.clone(), None));
    assert_eq!(names(&events), ["hit", "down"]);
    assert_eq!(health(&sim, target), 0.0);
    // The same helmet without a band per side covers the temple.
    let (_, events, target) = temple(high_cut(None));
    assert_eq!(met(&events, target), (head.clone(), steel.clone()));
    // The back keeps the helmet's own band: from behind at 1.72 m it is covered.
    let (_, events, target) = fire_at(
        [0.0, 0.0, 0.0],
        0.0,
        1.72 + DROP_100_M,
        0.0,
        high_cut(Some(0.8)),
    );
    assert_eq!(met(&events, target), (head, steel));
}

#[test]
fn the_same_shots_at_a_plate_with_a_width_and_a_band_per_side_give_the_same_hash() {
    let play = || {
        let mut w = range();
        let chest = add_gun(
            &mut w,
            [0.125, 0.0, 0.0],
            m855(Some(0.15)),
            THORAX_CENTRE_M + DROP_100_M,
        );
        let temple = add_gun(
            &mut w,
            [100.0, 0.0, -100.0],
            m855(Some(0.15)),
            1.72 + DROP_100_M,
        );
        let mut plates = chest_plate(Some(0.24));
        plates.plates.extend(high_cut(Some(0.8)).plates);
        let target = add_body_facing(&mut w, [0.0, 0.0, -100.0], 180.0, None, Some(plates));
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        let mut events = Vec::new();
        for i in 0..150u64 {
            if i == 3 {
                sim.fire(chest, Some(0.0), Some(0.0)).unwrap();
            }
            if i == 40 {
                sim.fire(temple, Some(90.0), Some(0.0)).unwrap();
            }
            sim.step(1);
            events.extend(sim.take_events());
            hashes.push(sim.state_hash());
        }
        (hashes, health(&sim, target), events)
    };
    let (a, h_a, events_a) = play();
    let (b, h_b, events_b) = play();
    assert_eq!(a, b);
    assert_eq!(h_a, h_b);
    assert_eq!(events_a, events_b);
    let plates: Vec<_> = of_kind(&events_a, "hit")
        .iter()
        .map(|e| match &e.kind {
            EventKind::Hit { plate, .. } => plate.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(plates, [None, None], "both rounds beside the plates");
    assert_eq!(h_a, 0.0, "the temple shot downs");
}
